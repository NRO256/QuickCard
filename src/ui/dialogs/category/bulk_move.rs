//! 一括カテゴリー変更モーダルダイアログ（追加・解除・置換）。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SendMessageW, WM_CLOSE, WM_COMMAND, WM_CREATE, WS_GROUP,
};

use quickcard::model::{BulkCategoryMode, Category, UNCATEGORIZED_ID};

use super::super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, init_modal_data, register_modal_class, run_modal_loop,
};
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{
    add_window_style, create_combobox, create_label, create_push_button, create_radio_button,
    create_static, get_window_dpi, scale_dpi, with_wide,
};

const BULK_MOVE_CLASS: &str = "QuickCardBulkMoveDlg";

const IDC_BULK_RADIO_ADD: u16 = 611;
const IDC_BULK_RADIO_REMOVE: u16 = 612;
const IDC_BULK_RADIO_REPLACE: u16 = 613;
const ID_OK: u16 = 1;
const ID_CLOSE: u16 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BulkCategoryAction {
    pub(crate) mode: BulkCategoryMode,
    pub(crate) category_id: String,
}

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
                let m = scale_dpi(16, dpi);
                let w = scale_dpi(356, dpi);

                let _ = create_static(hwnd, &st.summary, (m, m, w, scale_dpi(38, dpi)), 601);

                let has_user_cats = st.categories.iter().any(|c| c.id != UNCATEGORIZED_ID);
                let mut y = m + scale_dpi(44, dpi);
                let rh = scale_dpi(24, dpi);
                st.hwnd_radio_add = create_radio_button(
                    hwnd,
                    "カテゴリーを追加(&A)（既存の所属を維持して追加）",
                    (m, y, w, rh),
                    IDC_BULK_RADIO_ADD as usize,
                    true,
                    has_user_cats,
                );
                y += scale_dpi(26, dpi);
                st.hwnd_radio_remove = create_radio_button(
                    hwnd,
                    "カテゴリーから解除(&R)（指定カテゴリーのみ外す）",
                    (m, y, w, rh),
                    IDC_BULK_RADIO_REMOVE as usize,
                    false,
                    false,
                );
                y += scale_dpi(26, dpi);
                st.hwnd_radio_replace = create_radio_button(
                    hwnd,
                    "カテゴリーを置換(&P)（指定カテゴリーのみへ変更）",
                    (m, y, w, rh),
                    IDC_BULK_RADIO_REPLACE as usize,
                    false,
                    !has_user_cats,
                );

                if has_user_cats {
                    st.mode = BulkCategoryMode::Add;
                } else {
                    st.mode = BulkCategoryMode::Replace;
                    EnableWindow(st.hwnd_radio_add, 0);
                    EnableWindow(st.hwnd_radio_remove, 0);
                }

                y += scale_dpi(34, dpi);
                let lbl_c = create_label(
                    hwnd,
                    "対象カテゴリー(&C):",
                    (m, y, w, scale_dpi(20, dpi)),
                    602,
                );
                add_window_style(lbl_c, WS_GROUP);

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
