//! カテゴリー管理ダイアログ・一括カテゴリー変更ダイアログ。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, LBS_NOTIFY, SendMessageW, WM_CLOSE, WM_COMMAND, WM_CREATE, WS_CHILD,
    WS_CLIPSIBLINGS, WS_GROUP, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use quickcard::model::{Category, Contact, UNCATEGORIZED_ID, new_uuid_v4};
use quickcard::validation::trim_and_sanitize;

use super::super::ffi_ext::*;
use super::super::helpers::{
    confirm_yes_no_default_no, create_combobox, create_label, create_push_button,
    create_single_line_edit, create_static, get_window_dpi, get_window_text, scale_dpi,
    send_set_font, set_edit_cue_banner, set_window_text, show_error, with_wide,
};
use super::super::theme::{apply_standard_control_theme, get_paint_theme};
use super::super::uia;
use super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, init_modal_data, register_modal_class, run_modal_loop,
};

const CAT_MGR_CLASS: &str = "QuickCardCatMgrDlg";
const BULK_MOVE_CLASS: &str = "QuickCardBulkMoveDlg";

const IDC_LISTBOX: u16 = 401;
const IDC_NAME_EDIT: u16 = 402;
const IDC_BTN_ADD: u16 = 403;
const IDC_BTN_RENAME: u16 = 404;
const IDC_BTN_UP: u16 = 405;
const IDC_BTN_DOWN: u16 = 406;
const IDC_BTN_DELETE: u16 = 407;
const ID_CLOSE: u16 = 2;
const ID_OK: u16 = 1;

struct CatMgrState {
    categories: Vec<Category>,
    contacts_snapshot: Vec<Vec<String>>, // 各連絡先の category_ids
    changed: bool,
    hwnd_list: HWND,
    hwnd_name: HWND,
    hwnd_btn_rename: HWND,
    hwnd_btn_up: HWND,
    hwnd_btn_down: HWND,
    hwnd_btn_del: HWND,
    done: Cell<bool>,
}

fn repopulate_cat_listbox(st: &CatMgrState, select_idx: usize, clear_name_edit: bool) {
    unsafe {
        SendMessageW(st.hwnd_list, LB_RESETCONTENT, 0, 0);
        for cat in &st.categories {
            let count = st
                .contacts_snapshot
                .iter()
                .filter(|cids| cids.iter().any(|id| id == &cat.id))
                .count();
            let label = if cat.id == UNCATEGORIZED_ID {
                format!("{}（{count} 件・固定）", cat.name)
            } else {
                format!("{}（{count} 件）", cat.name)
            };
            with_wide(&label, |p| {
                SendMessageW(st.hwnd_list, LB_ADDSTRING, 0, p as LPARAM);
            });
        }
        let target = select_idx.min(st.categories.len().saturating_sub(1));
        SendMessageW(st.hwnd_list, LB_SETCURSEL, target, 0);
    }
    if clear_name_edit {
        set_window_text(st.hwnd_name, "");
    } else {
        sync_name_edit_to_selection(st);
    }
    sync_cat_buttons(st);
}

fn sync_name_edit_to_selection(st: &CatMgrState) {
    let sel = unsafe { SendMessageW(st.hwnd_list, LB_GETCURSEL, 0, 0) };
    if sel >= 0
        && let Some(cat) = st.categories.get(sel as usize)
    {
        if cat.id == UNCATEGORIZED_ID {
            set_window_text(st.hwnd_name, "");
        } else {
            set_window_text(st.hwnd_name, &cat.name);
        }
    } else {
        set_window_text(st.hwnd_name, "");
    }
}

fn safe_enable(hwnd: HWND, enable: bool, fallback_focus: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if !enable && GetFocus() == hwnd && !fallback_focus.is_null() {
            SetFocus(fallback_focus);
        }
        EnableWindow(hwnd, i32::from(enable));
    }
}

fn sync_cat_buttons(st: &CatMgrState) {
    let sel = unsafe { SendMessageW(st.hwnd_list, LB_GETCURSEL, 0, 0) };
    let idx = if sel >= 0 { sel as usize } else { 0 };
    let is_fixed = st
        .categories
        .get(idx)
        .map(|c| c.id == UNCATEGORIZED_ID)
        .unwrap_or(true);
    let can_up = !is_fixed && idx > 1;
    let can_down = !is_fixed && idx + 1 < st.categories.len();
    safe_enable(st.hwnd_btn_rename, !is_fixed, st.hwnd_list);
    safe_enable(st.hwnd_btn_del, !is_fixed, st.hwnd_list);
    safe_enable(st.hwnd_btn_up, can_up, st.hwnd_list);
    safe_enable(st.hwnd_btn_down, can_down, st.hwnd_list);
}

unsafe fn init_cat_mgr_controls(hwnd: HWND, st: &mut CatMgrState) {
    let dpi = get_window_dpi(hwnd);
    let font = get_paint_theme().font;
    let m = scale_dpi(16, dpi);
    let list_w = scale_dpi(260, dpi);
    let list_h = scale_dpi(210, dpi);

    let lbl_list = create_label(
        hwnd,
        "カテゴリー一覧(&L):",
        (m, m, list_w, scale_dpi(20, dpi)),
        501,
    );
    send_set_font(lbl_list, font);
    let list_y = m + scale_dpi(24, dpi);
    st.hwnd_list = with_wide("LISTBOX", |cls| unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            cls,
            null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | WS_VSCROLL | LBS_NOTIFY as u32,
            m,
            list_y,
            list_w,
            list_h,
            hwnd,
            IDC_LISTBOX as _,
            GetModuleHandleW(null()),
            null(),
        )
    });
    send_set_font(st.hwnd_list, font);
    apply_standard_control_theme(st.hwnd_list, false);

    let rx = m + list_w + scale_dpi(14, dpi);
    let rw = scale_dpi(148, dpi);
    let btn_h = scale_dpi(28, dpi);
    let mut by = list_y;

    st.hwnd_btn_up = create_push_button(
        hwnd,
        "上へ(&U)",
        (rx, by, rw, btn_h),
        IDC_BTN_UP as usize,
        false,
    );
    by += scale_dpi(34, dpi);
    st.hwnd_btn_down = create_push_button(
        hwnd,
        "下へ(&D)",
        (rx, by, rw, btn_h),
        IDC_BTN_DOWN as usize,
        false,
    );
    by += scale_dpi(40, dpi);
    st.hwnd_btn_rename = create_push_button(
        hwnd,
        "名前変更(&R)",
        (rx, by, rw, btn_h),
        IDC_BTN_RENAME as usize,
        false,
    );
    by += scale_dpi(34, dpi);
    st.hwnd_btn_del = create_push_button(
        hwnd,
        "削除(&X)",
        (rx, by, rw, btn_h),
        IDC_BTN_DELETE as usize,
        false,
    );

    let name_y = list_y + list_h + scale_dpi(12, dpi);
    let lbl_name = create_label(
        hwnd,
        "カテゴリー名(&N):",
        (m, name_y, scale_dpi(110, dpi), scale_dpi(24, dpi)),
        502,
    );
    send_set_font(lbl_name, font);
    st.hwnd_name = create_single_line_edit(
        hwnd,
        (
            m + scale_dpi(116, dpi),
            name_y,
            scale_dpi(196, dpi),
            scale_dpi(24, dpi),
        ),
        IDC_NAME_EDIT as usize,
        "",
    );
    set_edit_cue_banner(st.hwnd_name, "新しいカテゴリー名を入力");

    let _btn_add = create_push_button(
        hwnd,
        "追加(&A)",
        (
            m + scale_dpi(322, dpi),
            name_y - scale_dpi(2, dpi),
            scale_dpi(100, dpi),
            btn_h,
        ),
        IDC_BTN_ADD as usize,
        false,
    );

    let close_y = name_y + scale_dpi(38, dpi);
    let _btn_close = create_push_button(
        hwnd,
        "閉じる",
        (
            m + scale_dpi(322, dpi),
            close_y,
            scale_dpi(100, dpi),
            scale_dpi(30, dpi),
        ),
        ID_CLOSE as usize,
        false,
    );

    repopulate_cat_listbox(st, 0, false);
    unsafe {
        SetFocus(st.hwnd_list);
    }
}

unsafe fn handle_cat_add(hwnd: HWND, st: &mut CatMgrState) {
    let name = trim_and_sanitize(&get_window_text(st.hwnd_name));
    if name.is_empty() {
        show_error(
            hwnd,
            "入力エラー",
            "追加するカテゴリー名を入力してください。",
        );
        unsafe { SetFocus(st.hwnd_name) };
    } else if st.categories.iter().any(|c| c.name == name) {
        show_error(hwnd, "重複エラー", "同じ名前のカテゴリーが既に存在します。");
        unsafe {
            SetFocus(st.hwnd_name);
            SendMessageW(st.hwnd_name, EM_SETSEL, 0, -1);
        }
    } else {
        let order = st.categories.len() as i32;
        let added_name = name.clone();
        st.categories.push(Category {
            id: new_uuid_v4(),
            name,
            order,
        });
        st.changed = true;
        let new_idx = st.categories.len() - 1;
        repopulate_cat_listbox(st, new_idx, true);
        uia::announce(hwnd, &format!("カテゴリー「{added_name}」を追加しました。"));
    }
}

unsafe fn handle_cat_rename(hwnd: HWND, st: &mut CatMgrState) {
    let sel = unsafe { SendMessageW(st.hwnd_list, LB_GETCURSEL, 0, 0) };
    if sel < 0 {
        return;
    }
    let idx = sel as usize;
    if st
        .categories
        .get(idx)
        .is_none_or(|c| c.id == UNCATEGORIZED_ID)
    {
        return;
    }
    let name = trim_and_sanitize(&get_window_text(st.hwnd_name));
    if name.is_empty() {
        show_error(hwnd, "入力エラー", "新しいカテゴリー名を入力してください。");
        unsafe { SetFocus(st.hwnd_name) };
    } else if st.categories[idx].name == name {
        uia::announce(hwnd, "カテゴリー名は変更されていません。");
    } else if st
        .categories
        .iter()
        .enumerate()
        .any(|(i, c)| i != idx && c.name == name)
    {
        show_error(hwnd, "重複エラー", "同じ名前のカテゴリーが既に存在します。");
        unsafe {
            SetFocus(st.hwnd_name);
            SendMessageW(st.hwnd_name, EM_SETSEL, 0, -1);
        }
    } else {
        let renamed = name.clone();
        st.categories[idx].name = name;
        st.changed = true;
        repopulate_cat_listbox(st, idx, false);
        uia::announce(
            hwnd,
            &format!("カテゴリー名を「{renamed}」へ変更しました。"),
        );
    }
}

unsafe fn handle_cat_move(hwnd: HWND, st: &mut CatMgrState, move_up: bool) {
    let sel = unsafe { SendMessageW(st.hwnd_list, LB_GETCURSEL, 0, 0) };
    if move_up && sel > 1 {
        let idx = sel as usize;
        let moved = st.categories[idx].name.clone();
        st.categories.swap(idx, idx - 1);
        st.changed = true;
        repopulate_cat_listbox(st, idx - 1, false);
        uia::announce(hwnd, &format!("「{moved}」を上に移動しました。"));
    } else if !move_up && sel >= 1 && (sel as usize) + 1 < st.categories.len() {
        let idx = sel as usize;
        let moved = st.categories[idx].name.clone();
        st.categories.swap(idx, idx + 1);
        st.changed = true;
        repopulate_cat_listbox(st, idx + 1, false);
        uia::announce(hwnd, &format!("「{moved}」を下に移動しました。"));
    }
}

unsafe fn handle_cat_delete(hwnd: HWND, st: &mut CatMgrState) {
    let sel = unsafe { SendMessageW(st.hwnd_list, LB_GETCURSEL, 0, 0) };
    if sel < 1 {
        return;
    }
    let idx = sel as usize;
    let Some(target) = st.categories.get(idx).cloned() else {
        return;
    };
    if target.id == UNCATEGORIZED_ID {
        return;
    }
    let affected = st
        .contacts_snapshot
        .iter()
        .filter(|cids| cids.iter().any(|id| id == &target.id))
        .count();
    let msg = if affected > 0 {
        format!(
            "カテゴリー「{}」を削除しますか？\r\n所属する {affected} 件の連絡先からこのカテゴリーを解除します（他のカテゴリーにも所属している場合は他の所属を維持し、所属なしになる連絡先のみ「未分類」へ移動します）。",
            target.name
        )
    } else {
        format!("カテゴリー「{}」を削除しますか？", target.name)
    };
    if confirm_yes_no_default_no(hwnd, "カテゴリー削除の確認", &msg) {
        let deleted_name = target.name.clone();
        st.categories.remove(idx);
        for cids in &mut st.contacts_snapshot {
            cids.retain(|id| id != &target.id);
            if cids.is_empty() {
                cids.push(UNCATEGORIZED_ID.to_string());
            }
        }
        st.changed = true;
        repopulate_cat_listbox(st, idx.saturating_sub(1), false);
        uia::announce(
            hwnd,
            &format!("カテゴリー「{deleted_name}」を削除しました。"),
        );
    }
}

unsafe extern "system" fn cat_mgr_wnd_proc(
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
                let Some(st_ptr) = init_modal_data::<CatMgrState>(hwnd, l_param) else {
                    return -1;
                };
                init_cat_mgr_controls(hwnd, &mut *st_ptr);
                0
            }
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                let Some(st_ptr) = get_modal_data::<CatMgrState>(hwnd) else {
                    return 0;
                };
                let st = &mut *st_ptr;
                if id == IDC_LISTBOX && code == LBN_SELCHANGE {
                    sync_name_edit_to_selection(st);
                    sync_cat_buttons(st);
                } else if id == IDC_BTN_ADD && code == BN_CLICKED {
                    handle_cat_add(hwnd, st);
                } else if id == IDC_BTN_RENAME && code == BN_CLICKED {
                    handle_cat_rename(hwnd, st);
                } else if id == IDC_BTN_UP && code == BN_CLICKED {
                    handle_cat_move(hwnd, st, true);
                } else if id == IDC_BTN_DOWN && code == BN_CLICKED {
                    handle_cat_move(hwnd, st, false);
                } else if id == IDC_BTN_DELETE && code == BN_CLICKED {
                    handle_cat_delete(hwnd, st);
                } else if id == ID_CLOSE && code == BN_CLICKED {
                    st.done.set(true);
                }
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<CatMgrState>(hwnd) {
                    (*st_ptr).done.set(true);
                }
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

/// カテゴリー管理ダイアログを表示する。変更があった場合は新しいカテゴリー配列を返す。
pub(crate) fn show_category_manager_dialog(
    parent: HWND,
    categories: &[Category],
    contacts: &[Contact],
) -> Option<Vec<Category>> {
    register_modal_class(CAT_MGR_CLASS, cat_mgr_wnd_proc);
    let mut state = CatMgrState {
        categories: categories.to_vec(),
        contacts_snapshot: contacts.iter().map(|c| c.category_ids.clone()).collect(),
        changed: false,
        hwnd_list: null_mut(),
        hwnd_name: null_mut(),
        hwnd_btn_rename: null_mut(),
        hwnd_btn_up: null_mut(),
        hwnd_btn_down: null_mut(),
        hwnd_btn_del: null_mut(),
        done: Cell::new(false),
    };
    let dlg = create_modal_window(
        CAT_MGR_CLASS,
        "カテゴリー管理",
        parent,
        (454, 344),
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
            on_cancel_esc: Some(ID_CLOSE),
            ..Default::default()
        },
    );
    if state.changed {
        for (i, c) in state.categories.iter_mut().enumerate() {
            c.order = i as i32;
        }
        if state.categories != categories {
            Some(state.categories)
        } else {
            None
        }
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BulkCategoryMode {
    Add,
    Remove,
    Replace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BulkCategoryAction {
    pub(crate) mode: BulkCategoryMode,
    pub(crate) category_id: String,
}

const IDC_BULK_RADIO_ADD: u16 = 611;
const IDC_BULK_RADIO_REMOVE: u16 = 612;
const IDC_BULK_RADIO_REPLACE: u16 = 613;
const BS_AUTORADIOBUTTON: u32 = 0x0009;

struct BulkMoveState {
    categories: Vec<Category>,
    combo_cat_ids: Vec<String>,
    summary: String,
    mode: BulkCategoryMode,
    hwnd_radio_add: HWND,
    hwnd_radio_remove: HWND,
    hwnd_radio_replace: HWND,
    hwnd_combo: HWND,
    result: Option<BulkCategoryAction>,
    done: Cell<bool>,
}

fn create_radio(
    parent: HWND,
    text: &str,
    rect: (i32, i32, i32, i32),
    id: u16,
    is_group_start: bool,
) -> HWND {
    let mut style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_AUTORADIOBUTTON;
    if is_group_start {
        style |= WS_GROUP;
    }
    let hwnd = with_wide("BUTTON", |cls| {
        with_wide(text, |txt| unsafe {
            CreateWindowExW(
                0,
                cls,
                txt,
                style,
                rect.0,
                rect.1,
                rect.2,
                rect.3,
                parent,
                id as usize as _,
                GetModuleHandleW(null()),
                null(),
            )
        })
    });
    send_set_font(hwnd, get_paint_theme().font);
    apply_standard_control_theme(hwnd, false);
    hwnd
}

unsafe fn populate_bulk_combo(st: &mut BulkMoveState) {
    let include_uncat = st.mode == BulkCategoryMode::Replace;
    st.combo_cat_ids.clear();
    unsafe {
        SendMessageW(st.hwnd_combo, CB_RESETCONTENT, 0, 0);
        for cat in &st.categories {
            if !include_uncat && cat.id == UNCATEGORIZED_ID {
                continue;
            }
            st.combo_cat_ids.push(cat.id.clone());
            with_wide(&cat.name, |p| {
                SendMessageW(st.hwnd_combo, CB_ADDSTRING, 0, p as LPARAM);
            });
        }
        if !st.combo_cat_ids.is_empty() {
            SendMessageW(st.hwnd_combo, CB_SETCURSEL, 0, 0);
        }
    }
}

unsafe extern "system" fn bulk_move_wnd_proc(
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
                let Some(st_ptr) = init_modal_data::<BulkMoveState>(hwnd, l_param) else {
                    return -1;
                };
                let st = &mut *st_ptr;
                let dpi = get_window_dpi(hwnd);
                let font = get_paint_theme().font;
                let m = scale_dpi(16, dpi);
                let w = scale_dpi(356, dpi);

                let lbl_sum = create_static(hwnd, &st.summary, (m, m, w, scale_dpi(38, dpi)), 601);
                send_set_font(lbl_sum, font);

                let has_user_cats = st.categories.iter().any(|c| c.id != UNCATEGORIZED_ID);
                let mut y = m + scale_dpi(44, dpi);
                let rh = scale_dpi(24, dpi);
                st.hwnd_radio_add = create_radio(
                    hwnd,
                    "カテゴリーを追加(&A)（既存の所属を維持して追加）",
                    (m, y, w, rh),
                    IDC_BULK_RADIO_ADD,
                    true,
                );
                y += scale_dpi(26, dpi);
                st.hwnd_radio_remove = create_radio(
                    hwnd,
                    "カテゴリーから解除(&R)（指定カテゴリーのみ外す）",
                    (m, y, w, rh),
                    IDC_BULK_RADIO_REMOVE,
                    false,
                );
                y += scale_dpi(26, dpi);
                st.hwnd_radio_replace = create_radio(
                    hwnd,
                    "カテゴリーを置換(&P)（指定カテゴリーのみへ変更）",
                    (m, y, w, rh),
                    IDC_BULK_RADIO_REPLACE,
                    false,
                );

                if has_user_cats {
                    st.mode = BulkCategoryMode::Add;
                    SendMessageW(st.hwnd_radio_add, BM_SETCHECK, BST_CHECKED, 0);
                } else {
                    st.mode = BulkCategoryMode::Replace;
                    EnableWindow(st.hwnd_radio_add, 0);
                    EnableWindow(st.hwnd_radio_remove, 0);
                    SendMessageW(st.hwnd_radio_replace, BM_SETCHECK, BST_CHECKED, 0);
                }

                y += scale_dpi(34, dpi);
                let lbl_c = create_label(
                    hwnd,
                    "対象カテゴリー(&C):",
                    (m, y, w, scale_dpi(20, dpi)),
                    602,
                );
                send_set_font(lbl_c, font);

                y += scale_dpi(24, dpi);
                st.hwnd_combo = create_combobox(hwnd, (m, y, w, scale_dpi(200, dpi)), 603, false);
                populate_bulk_combo(st);

                let by = y + scale_dpi(40, dpi);
                let bw = scale_dpi(104, dpi);
                let _ = create_push_button(
                    hwnd,
                    "実行(&E)",
                    (
                        m + w - bw * 2 - scale_dpi(10, dpi),
                        by,
                        bw,
                        scale_dpi(30, dpi),
                    ),
                    ID_OK as usize,
                    true,
                );
                let _ = create_push_button(
                    hwnd,
                    "キャンセル",
                    (m + w - bw, by, bw, scale_dpi(30, dpi)),
                    ID_CLOSE as usize,
                    false,
                );
                SetFocus(st.hwnd_combo);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (ID_OK as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                if code == BN_CLICKED
                    && let Some(st_ptr) = get_modal_data::<BulkMoveState>(hwnd)
                {
                    let st = &mut *st_ptr;
                    if id == IDC_BULK_RADIO_ADD {
                        if st.mode != BulkCategoryMode::Add {
                            st.mode = BulkCategoryMode::Add;
                            populate_bulk_combo(st);
                        }
                    } else if id == IDC_BULK_RADIO_REMOVE {
                        if st.mode != BulkCategoryMode::Remove {
                            st.mode = BulkCategoryMode::Remove;
                            populate_bulk_combo(st);
                        }
                    } else if id == IDC_BULK_RADIO_REPLACE {
                        if st.mode != BulkCategoryMode::Replace {
                            st.mode = BulkCategoryMode::Replace;
                            populate_bulk_combo(st);
                        }
                    } else if id == ID_OK {
                        let sel = SendMessageW(st.hwnd_combo, CB_GETCURSEL, 0, 0);
                        if sel >= 0
                            && let Some(cat_id) = st.combo_cat_ids.get(sel as usize)
                        {
                            st.result = Some(BulkCategoryAction {
                                mode: st.mode,
                                category_id: cat_id.clone(),
                            });
                        }
                        st.done.set(true);
                    } else if id == ID_CLOSE {
                        st.done.set(true);
                    }
                }
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<BulkMoveState>(hwnd) {
                    (*st_ptr).done.set(true);
                }
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

/// 一括カテゴリー変更ダイアログを表示する。
pub(crate) fn show_bulk_move_dialog(
    parent: HWND,
    categories: &[Category],
    total_checked: usize,
    hidden_checked: usize,
) -> Option<BulkCategoryAction> {
    register_modal_class(BULK_MOVE_CLASS, bulk_move_wnd_proc);
    let summary = if hidden_checked > 0 {
        format!(
            "チェック済みの {total_checked} 件のカテゴリーを一括変更します。\r\n※表示外のチェック済み項目が {hidden_checked} 件含まれます。"
        )
    } else {
        format!("チェック済みの {total_checked} 件のカテゴリーを一括変更します。")
    };
    let mut state = BulkMoveState {
        categories: categories.to_vec(),
        combo_cat_ids: Vec::new(),
        summary,
        mode: BulkCategoryMode::Add,
        hwnd_radio_add: null_mut(),
        hwnd_radio_remove: null_mut(),
        hwnd_radio_replace: null_mut(),
        hwnd_combo: null_mut(),
        result: None,
        done: Cell::new(false),
    };
    let dlg = create_modal_window(
        BULK_MOVE_CLASS,
        "カテゴリーの一括変更",
        parent,
        (388, 256),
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
            on_default_enter: Some(ID_OK),
            on_cancel_esc: Some(ID_CLOSE),
            ..Default::default()
        },
    );
    state.result
}
