//! バージョン情報ダイアログ（4 項目＋OK ボタンのみのシンプル構成）。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetWindowLongPtrW, WM_CLOSE, WM_COMMAND, WM_CREATE,
};

use super::super::ffi_ext::*;
use super::super::helpers::{
    create_push_button, create_static, get_window_dpi, scale_dpi, send_set_font,
};
use super::super::state::{APP_AUTHOR, APP_LICENSE, APP_NAME, APP_VERSION};
use super::super::theme::get_paint_theme;
use super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, register_modal_class, run_modal_loop,
};

const CLASS_NAME: &str = "QuickCardAboutDlg";
const IDOK: u16 = 1;
const IDCANCEL: u16 = 2;

struct AboutState {
    done: Cell<bool>,
}

unsafe extern "system" fn about_wnd_proc(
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
                let dpi = get_window_dpi(hwnd);
                let font = get_paint_theme().font;
                let lines = [
                    format!("ソフトウェア名: {APP_NAME}"),
                    format!("作成者: {APP_AUTHOR}"),
                    format!("バージョン: {APP_VERSION}"),
                    format!("ライセンス: {APP_LICENSE}"),
                ];
                let margin = scale_dpi(20, dpi);
                let w = scale_dpi(300, dpi);
                for (i, line) in lines.iter().enumerate() {
                    let y = margin + scale_dpi((i as i32) * 26, dpi);
                    let lbl =
                        create_static(hwnd, line, (margin, y, w, scale_dpi(22, dpi)), 100 + i);
                    send_set_font(lbl, font);
                }
                let btn_w = scale_dpi(96, dpi);
                let btn_h = scale_dpi(30, dpi);
                let btn_x = (scale_dpi(340, dpi) - btn_w) / 2;
                let btn_y = margin + scale_dpi(118, dpi);
                let btn_ok = create_push_button(
                    hwnd,
                    "OK",
                    (btn_x, btn_y, btn_w, btn_h),
                    IDOK as usize,
                    true,
                );
                SetFocus(btn_ok);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (IDOK as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                if code == BN_CLICKED
                    && (id == IDOK || id == IDCANCEL)
                    && let Some(st) = get_modal_data::<AboutState>(hwnd)
                {
                    (*st).done.set(true);
                }
                0
            }
            WM_CLOSE => {
                if let Some(st) = get_modal_data::<AboutState>(hwnd) {
                    (*st).done.set(true);
                }
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

pub(crate) fn show_about_dialog(parent: HWND) {
    register_modal_class(CLASS_NAME, about_wnd_proc);
    let state = AboutState {
        done: Cell::new(false),
    };
    let dlg = create_modal_window(
        CLASS_NAME,
        "バージョン情報",
        parent,
        (340, 184),
        false,
        (&raw const state).cast(),
    );
    if dlg.is_null() {
        return;
    }
    run_modal_loop(
        dlg,
        parent,
        || state.done.get(),
        &ModalLoopConfig {
            on_default_enter: Some(IDOK),
            on_cancel_esc: Some(IDCANCEL),
            ..Default::default()
        },
    );
}
