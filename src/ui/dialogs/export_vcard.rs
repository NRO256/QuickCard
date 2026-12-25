//! vCard 3.0 エクスポート対象選択ダイアログ。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetWindowLongPtrW, WM_CLOSE, WM_COMMAND, WM_CREATE,
};

use super::super::ffi_ext::*;
use super::super::helpers::{
    create_push_button, create_static, escape_menu_ampersand, get_window_dpi, scale_dpi,
    send_set_font,
};
use super::super::theme::get_paint_theme;
use super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, register_modal_class, run_modal_loop,
};

const CLASS_NAME: &str = "QuickCardVCardTargetDlg";
const ID_CHECKED: u16 = 10;
const ID_FOCUSED: u16 = 11;
const ID_CANCEL: u16 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VCardExportTarget {
    CheckedAll,
    FocusedOne,
}

struct TargetState {
    summary: String,
    checked_label: String,
    focused_label: String,
    has_focused: bool,
    choice: Option<VCardExportTarget>,
    done: Cell<bool>,
}

unsafe extern "system" fn target_wnd_proc(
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
                let cs = &*(l_param
                    as *const windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
                let Some(st_ptr) = get_modal_data::<TargetState>(hwnd) else {
                    return -1;
                };
                let st = &*st_ptr;
                let dpi = get_window_dpi(hwnd);
                let font = get_paint_theme().font;
                let m = scale_dpi(16, dpi);
                let w = scale_dpi(360, dpi);

                let lbl = create_static(hwnd, &st.summary, (m, m, w, scale_dpi(38, dpi)), 701);
                send_set_font(lbl, font);

                let btn_h = scale_dpi(32, dpi);
                let btn_checked = create_push_button(
                    hwnd,
                    &st.checked_label,
                    (m, m + scale_dpi(46, dpi), w, btn_h),
                    ID_CHECKED as usize,
                    true,
                );

                let btn_focused = create_push_button(
                    hwnd,
                    &st.focused_label,
                    (m, m + scale_dpi(86, dpi), w, btn_h),
                    ID_FOCUSED as usize,
                    false,
                );
                if !st.has_focused {
                    EnableWindow(btn_focused, 0);
                }

                let _btn_cancel = create_push_button(
                    hwnd,
                    "キャンセル",
                    (
                        m + w - scale_dpi(104, dpi),
                        m + scale_dpi(130, dpi),
                        scale_dpi(104, dpi),
                        scale_dpi(30, dpi),
                    ),
                    ID_CANCEL as usize,
                    false,
                );
                SetFocus(btn_checked);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (ID_CHECKED as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                if code == BN_CLICKED
                    && let Some(st_ptr) = get_modal_data::<TargetState>(hwnd)
                {
                    let st = &mut *st_ptr;
                    if id == ID_CHECKED {
                        st.choice = Some(VCardExportTarget::CheckedAll);
                        st.done.set(true);
                    } else if id == ID_FOCUSED && st.has_focused {
                        st.choice = Some(VCardExportTarget::FocusedOne);
                        st.done.set(true);
                    } else if id == ID_CANCEL {
                        st.done.set(true);
                    }
                }
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<TargetState>(hwnd) {
                    (*st_ptr).done.set(true);
                }
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

pub(crate) fn show_vcard_target_dialog(
    parent: HWND,
    total_checked: usize,
    hidden_checked: usize,
    focused_name: Option<&str>,
) -> Option<VCardExportTarget> {
    register_modal_class(CLASS_NAME, target_wnd_proc);
    let summary = if hidden_checked > 0 {
        format!(
            "vCard（.vcf）へ出力する対象を選んでください。\r\n※表示外のチェック済み項目が {hidden_checked} 件含まれます。"
        )
    } else {
        "vCard（.vcf）へ出力する対象を選んでください。".to_string()
    };
    let checked_label = format!("チェック済み {total_checked} 件をまとめて出力(&A)");
    let focused_label = match focused_name {
        Some(n) => format!("選択中の 1 件（{}）のみ出力(&O)", escape_menu_ampersand(n)),
        None => "選択中の 1 件のみ出力（なし）".to_string(),
    };
    let mut state = TargetState {
        summary,
        checked_label,
        focused_label,
        has_focused: focused_name.is_some(),
        choice: None,
        done: Cell::new(false),
    };
    let dlg = create_modal_window(
        CLASS_NAME,
        "vCard エクスポート対象の選択",
        parent,
        (392, 196),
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
            on_default_enter: Some(ID_CHECKED),
            on_cancel_esc: Some(ID_CANCEL),
            ..Default::default()
        },
    );
    state.choice
}
