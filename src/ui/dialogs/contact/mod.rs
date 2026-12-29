//! 登録・編集モーダルダイアログ（13 項目・重複なしアクセスキー・47 都道府県・強制ブロック検証）。

mod form_state;
mod layout;

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{NMHDR, NMLISTVIEW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SendMessageW, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_NOTIFY, WM_PAINT,
};

use quickcard::history::UndoHistory;
use quickcard::model::{Category, Contact, UNCATEGORIZED_ID};
use quickcard::validation::{
    RawContactInput, ValidatedContactInput, ValidationError, validate_contact_fields,
};

use super::super::ffi_ext::*;
use super::super::helpers::{confirm_yes_no_default_no, draw_horizontal_divider, show_error};
use super::super::uia;
use super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, init_modal_data, register_modal_class, run_modal_loop,
};
use form_state::{
    apply_raw_input, capture_raw_input, capture_raw_input_with_pref, get_combobox_selected_text,
    has_unsaved_changes, is_cat_row_checked, resolve_category_check_toggle, set_cat_row_checked,
};
use layout::init_contact_controls;

const CLASS_NAME: &str = "QuickCardContactDlg";
pub(super) const ID_SAVE: u16 = 1;
pub(super) const ID_CANCEL: u16 = 2;
const ID_UNDO: u16 = 101;
const ID_REDO: u16 = 102;

pub(super) const IDC_CAT: usize = 301;
pub(super) const IDC_LAST: usize = 302;
pub(super) const IDC_FIRST: usize = 303;
pub(super) const IDC_KANA_LAST: usize = 304;
pub(super) const IDC_KANA_FIRST: usize = 305;
pub(super) const IDC_EMAIL: usize = 306;
pub(super) const IDC_PHONE: usize = 307;
pub(super) const IDC_POSTAL: usize = 308;
pub(super) const IDC_PREF: usize = 309;
pub(super) const IDC_CITY: usize = 310;
pub(super) const IDC_STREET: usize = 311;
pub(super) const IDC_BUILDING: usize = 312;
pub(super) const IDC_MEMO: usize = 313;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContactInitialFocus {
    LastName,
    FirstName,
}

pub(super) struct ContactDialogState {
    pub(super) categories: Vec<Category>,
    pub(super) initial: RawContactInput,
    pub(super) initial_focus: ContactInitialFocus,
    pub(super) hwnd_cat: HWND,
    pub(super) hwnd_last: HWND,
    pub(super) hwnd_first: HWND,
    pub(super) hwnd_kana_last: HWND,
    pub(super) hwnd_kana_first: HWND,
    pub(super) hwnd_email: HWND,
    pub(super) hwnd_phone: HWND,
    pub(super) hwnd_postal: HWND,
    pub(super) hwnd_pref: HWND,
    pub(super) hwnd_city: HWND,
    pub(super) hwnd_street: HWND,
    pub(super) hwnd_building: HWND,
    pub(super) hwnd_memo: HWND,
    pub(super) divider_ys: [i32; 4],
    pub(super) divider_left: i32,
    pub(super) divider_right: i32,
    pub(super) history: UndoHistory<RawContactInput>,
    pub(super) initial_snapshot: RawContactInput,
    pub(super) last_snapshot: RawContactInput,
    pub(super) suppress_history: bool,
    pub(super) suppress_cat_notify: bool,
    pub(super) result: Option<ValidatedContactInput>,
    pub(super) done: Cell<bool>,
}

unsafe fn try_close_contact_dialog(hwnd: HWND, st: &mut ContactDialogState) {
    let current = unsafe { capture_raw_input(st) };
    if has_unsaved_changes(&st.initial_snapshot, &current) {
        let prev_focus = unsafe { GetFocus() };
        let discard = confirm_yes_no_default_no(
            hwnd,
            "変更破棄の確認",
            "入力中の内容が破棄されます。保存せずに閉じますか？",
        );
        if !discard {
            if !prev_focus.is_null() {
                unsafe {
                    SetFocus(prev_focus);
                }
            }
            return;
        }
    }
    st.done.set(true);
}

unsafe fn handle_contact_save(hwnd: HWND, st: &mut ContactDialogState) {
    let raw = unsafe { capture_raw_input(st) };
    match validate_contact_fields(&raw) {
        Ok(valid) => {
            st.result = Some(valid);
            st.done.set(true);
        }
        Err(err) => {
            show_error(hwnd, "入力エラー", &err.to_string());
            let target = match err {
                ValidationError::EmptyLastName => st.hwnd_last,
                ValidationError::InvalidEmail => st.hwnd_email,
            };
            unsafe {
                SetFocus(target);
                SendMessageW(target, EM_SETSEL, 0, -1);
            }
        }
    }
}

unsafe fn handle_contact_command(hwnd: HWND, st: &mut ContactDialogState, id: u16, code: u32) {
    if id == ID_UNDO {
        let current = unsafe { capture_raw_input(st) };
        if let Some((_, prev)) = st.history.commit_undo(current) {
            unsafe { apply_raw_input(st, &prev) };
            uia::announce(hwnd, "入力を元に戻しました。");
        } else {
            uia::announce(hwnd, "元に戻す入力履歴がありません。");
        }
        return;
    }
    if id == ID_REDO {
        let current = unsafe { capture_raw_input(st) };
        if let Some((_, next)) = st.history.commit_redo(current) {
            unsafe { apply_raw_input(st, &next) };
            uia::announce(hwnd, "入力をやり直しました。");
        } else {
            uia::announce(hwnd, "やり直す入力履歴がありません。");
        }
        return;
    }
    if (id as usize >= IDC_CAT && id as usize <= IDC_MEMO)
        && (code == EN_CHANGE || code == CBN_SELCHANGE || code == CBN_EDITCHANGE)
    {
        if !st.suppress_history {
            let pref_override = if id as usize == IDC_PREF && code == CBN_SELCHANGE {
                unsafe { get_combobox_selected_text(st.hwnd_pref) }
            } else {
                None
            };
            let current = unsafe { capture_raw_input_with_pref(st, pref_override) };
            if current != st.last_snapshot {
                let prev = core::mem::replace(&mut st.last_snapshot, current);
                st.history.push("入力変更", prev);
            }
        }
        return;
    }
    if id == ID_SAVE && code == BN_CLICKED {
        unsafe { handle_contact_save(hwnd, st) };
    } else if id == ID_CANCEL && code == BN_CLICKED {
        unsafe { try_close_contact_dialog(hwnd, st) };
    }
}

unsafe fn handle_contact_notify(st: &mut ContactDialogState, l_param: LPARAM) {
    if l_param == 0 || st.suppress_cat_notify {
        return;
    }
    let nmhdr = unsafe { &*(l_param as *const NMHDR) };
    if nmhdr.idFrom != IDC_CAT || nmhdr.code != LVN_ITEMCHANGED {
        return;
    }
    let nmlv = unsafe { &*(l_param as *const NMLISTVIEW) };
    if ((nmlv.uOldState ^ nmlv.uNewState) & LVIS_STATEIMAGEMASK) == 0 {
        return;
    }
    let idx = nmlv.iItem;
    if idx < 0 || (idx as usize) >= st.categories.len() {
        return;
    }
    let idx = idx as usize;
    let is_now_checked = state_to_checked(nmlv.uNewState);
    let current_checked: Vec<bool> = (0..st.categories.len())
        .map(|i| unsafe { is_cat_row_checked(st.hwnd_cat, i) })
        .collect();
    let next_checked =
        resolve_category_check_toggle(&st.categories, &current_checked, idx, is_now_checked);

    st.suppress_cat_notify = true;
    for (i, (&before, &after)) in current_checked.iter().zip(next_checked.iter()).enumerate() {
        if before != after {
            unsafe { set_cat_row_checked(st.hwnd_cat, i, after) };
        }
    }
    st.suppress_cat_notify = false;

    if !st.suppress_history {
        let current = unsafe { capture_raw_input(st) };
        if current != st.last_snapshot {
            let prev = core::mem::replace(&mut st.last_snapshot, current);
            st.history.push("入力変更", prev);
        }
    }
}

unsafe extern "system" fn contact_wnd_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    let res = catch_unwind(AssertUnwindSafe(|| unsafe {
        if let Some(handled) = handle_modal_theme_message(hwnd, msg, w_param, l_param, &[]) {
            return handled;
        }
        match msg {
            WM_CREATE => {
                let Some(st_ptr) = init_modal_data::<ContactDialogState>(hwnd, l_param) else {
                    return -1;
                };
                init_contact_controls(hwnd, &mut *st_ptr);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (ID_SAVE as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                let Some(st_ptr) = get_modal_data::<ContactDialogState>(hwnd) else {
                    return 0;
                };
                handle_contact_command(hwnd, &mut *st_ptr, id, code);
                0
            }
            WM_NOTIFY => {
                if let Some(st_ptr) = get_modal_data::<ContactDialogState>(hwnd) {
                    handle_contact_notify(&mut *st_ptr, l_param);
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = core::mem::zeroed();
                let hdc = BeginPaint(hwnd, &raw mut ps);
                if let Some(st_ptr) = get_modal_data::<ContactDialogState>(hwnd) {
                    let st = &*st_ptr;
                    for &dy in &st.divider_ys {
                        draw_horizontal_divider(hdc, st.divider_left, dy, st.divider_right);
                    }
                }
                EndPaint(hwnd, &raw mut ps);
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<ContactDialogState>(hwnd) {
                    try_close_contact_dialog(hwnd, &mut *st_ptr);
                }
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

/// 登録・編集ダイアログを表示する。保存時は検証済み入力値を返す。
pub(crate) fn show_contact_dialog(
    parent: HWND,
    categories: &[Category],
    initial_category_id: &str,
    existing: Option<&Contact>,
) -> Option<ValidatedContactInput> {
    let is_edit = existing.is_some();
    let initial = match existing {
        Some(c) => RawContactInput::from_contact(c),
        None => RawContactInput {
            category_ids: vec![
                if initial_category_id == "all" || initial_category_id.is_empty() {
                    UNCATEGORIZED_ID.to_string()
                } else {
                    initial_category_id.to_string()
                },
            ],
            ..Default::default()
        },
    };
    show_contact_dialog_with_draft(
        parent,
        categories,
        initial,
        is_edit,
        ContactInitialFocus::LastName,
    )
}

/// 初期下書き・初期フォーカスを指定して登録・編集ダイアログを表示する（複製登録対応）。
pub(crate) fn show_contact_dialog_with_draft(
    parent: HWND,
    categories: &[Category],
    initial: RawContactInput,
    is_edit: bool,
    initial_focus: ContactInitialFocus,
) -> Option<ValidatedContactInput> {
    register_modal_class(CLASS_NAME, contact_wnd_proc);
    let mut state = ContactDialogState {
        categories: categories.to_vec(),
        initial_snapshot: initial.clone(),
        last_snapshot: initial.clone(),
        initial,
        initial_focus,
        hwnd_cat: null_mut(),
        hwnd_last: null_mut(),
        hwnd_first: null_mut(),
        hwnd_kana_last: null_mut(),
        hwnd_kana_first: null_mut(),
        hwnd_email: null_mut(),
        hwnd_phone: null_mut(),
        hwnd_postal: null_mut(),
        hwnd_pref: null_mut(),
        hwnd_city: null_mut(),
        hwnd_street: null_mut(),
        hwnd_building: null_mut(),
        hwnd_memo: null_mut(),
        divider_ys: [0; 4],
        divider_left: 0,
        divider_right: 0,
        history: UndoHistory::default(),
        suppress_history: true,
        suppress_cat_notify: false,
        result: None,
        done: Cell::new(false),
    };
    let title = if is_edit {
        "連絡先の編集"
    } else {
        "連絡先の新規登録"
    };
    let dlg = create_modal_window(
        CLASS_NAME,
        title,
        parent,
        (498, 504),
        false,
        (&raw mut state).cast(),
    );
    if dlg.is_null() {
        return None;
    }
    run_modal_loop(
        dlg,
        parent,
        || state.done.get(),
        &ModalLoopConfig {
            on_default_enter: Some(ID_SAVE),
            on_cancel_esc: Some(ID_CANCEL),
            on_ctrl_s: Some(ID_SAVE),
            on_undo: Some(ID_UNDO),
            on_redo: Some(ID_REDO),
            ..Default::default()
        },
    );
    state.result
}
