//! 起動時パスワードロック解除モーダルダイアログ。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, SendMessageW, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY,
};

use quickcard::crypto::EncryptionPassword;
use quickcard::storage::{StorageError, load_contacts_with_password};

use super::super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, init_modal_data, register_modal_class, run_modal_loop,
};
use super::{UnlockOutcome, clear_edit_text};
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{
    create_checkbox, create_label, create_password_edit, create_push_button, create_static,
    get_window_dpi, get_window_text_zeroizing, scale_dpi, set_password_masked, show_error,
};
use crate::ui::uia;

const UNLOCK_CLASS_NAME: &str = "QuickCardUnlockDlg";

const ID_OK: u16 = 1;
const ID_CANCEL: u16 = 2;

const IDC_UNLOCK_PWD: usize = 901;
const IDC_UNLOCK_SHOW: u16 = 902;

struct UnlockState<'a> {
    contacts_path: &'a Path,
    hwnd_pwd: HWND,
    hwnd_show: HWND,
    outcome: UnlockOutcome,
    done: Cell<bool>,
}

unsafe fn init_unlock_controls(hwnd: HWND, st: &mut UnlockState<'_>) {
    let dpi = get_window_dpi(hwnd);

    let margin = scale_dpi(16, dpi);
    let content_w = scale_dpi(428, dpi);
    let mut y = margin;

    let _ = create_static(
        hwnd,
        "住所録データはパスワードで保護されています。\r\nパスワードを入力してロックを解除してください。",
        (margin, y, content_w, scale_dpi(38, dpi)),
        201,
    );
    y += scale_dpi(48, dpi);

    let lbl_w = scale_dpi(110, dpi);
    let ctrl_h = scale_dpi(24, dpi);
    let _ = create_label(hwnd, "パスワード(&P):", (margin, y, lbl_w, ctrl_h), 202);
    let field_x = margin + lbl_w + scale_dpi(8, dpi);
    let field_w = content_w - lbl_w - scale_dpi(8, dpi);
    st.hwnd_pwd = create_password_edit(hwnd, (field_x, y, field_w, ctrl_h), IDC_UNLOCK_PWD);
    y += scale_dpi(32, dpi);

    st.hwnd_show = create_checkbox(
        hwnd,
        "パスワードを表示(&V)",
        (field_x, y, field_w, scale_dpi(24, dpi)),
        IDC_UNLOCK_SHOW as usize,
        0,
        false,
    );
    y += scale_dpi(38, dpi);

    let btn_w = scale_dpi(124, dpi);
    let btn_h = scale_dpi(30, dpi);
    let right = margin + content_w;
    let cancel_x = right - btn_w;
    let ok_x = cancel_x - scale_dpi(10, dpi) - btn_w;
    let _btn_ok = create_push_button(
        hwnd,
        "ロック解除(&U)",
        (ok_x, y, btn_w, btn_h),
        ID_OK as usize,
        true,
    );
    let _btn_cancel = create_push_button(
        hwnd,
        "終了",
        (cancel_x, y, btn_w, btn_h),
        ID_CANCEL as usize,
        false,
    );

    unsafe {
        SetFocus(st.hwnd_pwd);
    }
}

unsafe fn handle_unlock_submit(hwnd: HWND, st: &mut UnlockState<'_>) {
    let raw = get_window_text_zeroizing(st.hwnd_pwd);
    let pw = match EncryptionPassword::from_zeroizing(raw) {
        Ok(p) => p,
        Err(e) => {
            show_error(hwnd, "入力エラー", &e.to_string());
            unsafe {
                SetFocus(st.hwnd_pwd);
                SendMessageW(st.hwnd_pwd, EM_SETSEL, 0, -1);
            }
            return;
        }
    };
    match load_contacts_with_password(st.contacts_path, Some(&pw)) {
        Ok((book, _)) => {
            clear_edit_text(st.hwnd_pwd);
            st.outcome = UnlockOutcome::Unlocked(book, pw);
            st.done.set(true);
        }
        Err(StorageError::DecryptionFailed) => {
            clear_edit_text(st.hwnd_pwd);
            let msg = "パスワードが正しくないか、暗号化データが破損・改ざんされています。\r\n正しいパスワードをもう一度入力してください。";
            show_error(hwnd, "ロック解除エラー", msg);
            uia::announce(hwnd, "パスワードが一致しません。再入力してください。");
            unsafe {
                SetFocus(st.hwnd_pwd);
            }
        }
        Err(e) => {
            clear_edit_text(st.hwnd_pwd);
            st.outcome = UnlockOutcome::FatalError(e.to_string());
            st.done.set(true);
        }
    }
}

unsafe extern "system" fn unlock_wnd_proc(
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
                let Some(st_ptr) = init_modal_data::<UnlockState<'_>>(hwnd, l_param) else {
                    return -1;
                };
                init_unlock_controls(hwnd, &mut *st_ptr);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (ID_OK as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                let Some(st_ptr) = get_modal_data::<UnlockState<'_>>(hwnd) else {
                    return 0;
                };
                let st = &mut *st_ptr;
                if id == IDC_UNLOCK_SHOW && code == BN_CLICKED {
                    let show =
                        SendMessageW(st.hwnd_show, BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
                    set_password_masked(st.hwnd_pwd, !show);
                } else if id == ID_OK && code == BN_CLICKED {
                    handle_unlock_submit(hwnd, st);
                } else if id == ID_CANCEL && code == BN_CLICKED {
                    clear_edit_text(st.hwnd_pwd);
                    st.outcome = UnlockOutcome::Cancelled;
                    st.done.set(true);
                }
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<UnlockState<'_>>(hwnd) {
                    let st = &mut *st_ptr;
                    clear_edit_text(st.hwnd_pwd);
                    st.outcome = UnlockOutcome::Cancelled;
                    st.done.set(true);
                }
                0
            }
            WM_DESTROY => {
                // run_modal_loop が DestroyWindow 前に GWLP_USERDATA を 0 クリアするため GetDlgItem で直接取得する
                clear_edit_text(GetDlgItem(hwnd, IDC_UNLOCK_PWD as i32));
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

/// 起動時のパスワードロック解除モーダルを表示する。
pub(crate) fn show_unlock_dialog(contacts_path: &Path) -> UnlockOutcome {
    register_modal_class(UNLOCK_CLASS_NAME, unlock_wnd_proc);
    let mut state = UnlockState {
        contacts_path,
        hwnd_pwd: null_mut(),
        hwnd_show: null_mut(),
        outcome: UnlockOutcome::Cancelled,
        done: Cell::new(false),
    };
    let dlg = create_modal_window(
        UNLOCK_CLASS_NAME,
        "QuickCard - パスワード入力",
        null_mut(),
        (460, 186),
        false,
        (&raw mut state).cast(),
    );
    if dlg.is_null() {
        return UnlockOutcome::Cancelled;
    }
    run_modal_loop(
        dlg,
        null_mut(),
        || state.done.get(),
        &ModalLoopConfig {
            on_default_enter: Some(ID_OK),
            on_cancel_esc: Some(ID_CANCEL),
            ..Default::default()
        },
    );
    state.outcome
}
