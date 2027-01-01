//! パスワード暗号化設定モーダルダイアログ（有効化・パスワード変更・暗号化解除）。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, SendMessageW, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WS_GROUP,
};

use quickcard::crypto::EncryptionPassword;

use super::super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, init_modal_data, register_modal_class, run_modal_loop,
};
use super::{EncryptionAction, clear_edit_text};
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{
    add_window_style, confirm_yes_no_default_no, create_checkbox, create_label,
    create_password_edit, create_push_button, create_radio_button, create_static, get_window_dpi,
    get_window_text_zeroizing, scale_dpi, set_password_masked, show_error,
};

const SETTINGS_CLASS_NAME: &str = "QuickCardEncryptionSettingsDlg";

const ID_OK: u16 = 1;
const ID_CANCEL: u16 = 2;

const IDC_MODE_CHANGE: u16 = 911;
const IDC_MODE_DISABLE: u16 = 912;
const IDC_CUR_PWD: usize = 913;
const IDC_NEW_PWD: usize = 914;
const IDC_CONFIRM_PWD: usize = 915;
const IDC_SETTINGS_SHOW: u16 = 916;

struct SettingsState<'a> {
    current_password: Option<&'a EncryptionPassword>,
    hwnd_radio_change: HWND,
    hwnd_radio_disable: HWND,
    hwnd_cur_pwd: HWND,
    hwnd_new_pwd: HWND,
    hwnd_confirm_pwd: HWND,
    hwnd_show: HWND,
    result: Option<EncryptionAction>,
    done: Cell<bool>,
}

unsafe fn sync_settings_field_enabled(st: &SettingsState<'_>) {
    if st.current_password.is_none() {
        return;
    }
    let disable_mode =
        unsafe { SendMessageW(st.hwnd_radio_disable, BM_GETCHECK, 0, 0) } == BST_CHECKED as isize;
    let enable_new = i32::from(!disable_mode);
    unsafe {
        if disable_mode {
            let focus = GetFocus();
            if focus == st.hwnd_new_pwd || focus == st.hwnd_confirm_pwd {
                SetFocus(st.hwnd_cur_pwd);
            }
        }
        EnableWindow(st.hwnd_new_pwd, enable_new);
        EnableWindow(st.hwnd_confirm_pwd, enable_new);
    }
}

fn clear_all_settings_edits(st: &SettingsState<'_>) {
    clear_edit_text(st.hwnd_cur_pwd);
    clear_edit_text(st.hwnd_new_pwd);
    clear_edit_text(st.hwnd_confirm_pwd);
}

unsafe fn init_settings_controls(hwnd: HWND, st: &mut SettingsState<'_>) {
    let dpi = get_window_dpi(hwnd);

    let margin = scale_dpi(16, dpi);
    let content_w = scale_dpi(468, dpi);
    let lbl_w = scale_dpi(168, dpi);
    let field_x = margin + lbl_w + scale_dpi(8, dpi);
    let field_w = content_w - lbl_w - scale_dpi(8, dpi);
    let ctrl_h = scale_dpi(24, dpi);
    let row_h = scale_dpi(32, dpi);
    let mut y = margin;

    let is_encrypted = st.current_password.is_some();
    let status_text = if is_encrypted {
        "現在の状態: パスワードで暗号化されています"
    } else {
        "現在の状態: 暗号化されていません（平文保存）"
    };
    let _ = create_static(
        hwnd,
        status_text,
        (margin, y, content_w, scale_dpi(22, dpi)),
        201,
    );
    y += scale_dpi(26, dpi);

    let warn_text = if is_encrypted {
        "※パスワードを忘れるとデータを二度と開けません。忘れないよう大切に管理してください。\r\n※パスワードを変更すると、旧パスワードのバックアップファイル（contacts.json.bak）は削除されます。"
    } else {
        "※パスワードは保存されません。忘れるとデータを二度と復旧できなくなります。\r\n※暗号化を有効にすると、平文のバックアップファイル（contacts.json.bak）は削除されます。"
    };
    let warn_h = scale_dpi(58, dpi);
    let _ = create_static(hwnd, warn_text, (margin, y, content_w, warn_h), 202);
    y += warn_h + scale_dpi(8, dpi);

    if is_encrypted {
        st.hwnd_radio_change = create_radio_button(
            hwnd,
            "パスワードを変更する(&M)",
            (margin, y, content_w, scale_dpi(24, dpi)),
            IDC_MODE_CHANGE as usize,
            true,
            true,
        );
        y += scale_dpi(26, dpi);
        st.hwnd_radio_disable = create_radio_button(
            hwnd,
            "暗号化を解除する（平文保存に戻す）(&D)",
            (margin, y, content_w, scale_dpi(24, dpi)),
            IDC_MODE_DISABLE as usize,
            false,
            false,
        );
        y += scale_dpi(34, dpi);

        let l_cur = create_label(
            hwnd,
            "現在のパスワード(&O):",
            (margin, y, lbl_w, ctrl_h),
            203,
        );
        add_window_style(l_cur, WS_GROUP);
        st.hwnd_cur_pwd = create_password_edit(hwnd, (field_x, y, field_w, ctrl_h), IDC_CUR_PWD);
        y += row_h;
    }

    let _ = create_label(
        hwnd,
        "新しいパスワード(&P):",
        (margin, y, lbl_w, ctrl_h),
        204,
    );
    st.hwnd_new_pwd = create_password_edit(hwnd, (field_x, y, field_w, ctrl_h), IDC_NEW_PWD);
    y += row_h;

    let _ = create_label(
        hwnd,
        "新しいパスワード（確認）(&C):",
        (margin, y, lbl_w, ctrl_h),
        205,
    );
    st.hwnd_confirm_pwd =
        create_password_edit(hwnd, (field_x, y, field_w, ctrl_h), IDC_CONFIRM_PWD);
    y += row_h;

    st.hwnd_show = create_checkbox(
        hwnd,
        "パスワードを表示(&V)",
        (field_x, y, field_w, scale_dpi(24, dpi)),
        IDC_SETTINGS_SHOW as usize,
        0,
        false,
    );
    y += scale_dpi(38, dpi);

    let btn_w = if is_encrypted {
        scale_dpi(116, dpi)
    } else {
        scale_dpi(164, dpi)
    };
    let cancel_w = scale_dpi(112, dpi);
    let btn_h = scale_dpi(30, dpi);
    let right = margin + content_w;
    let cancel_x = right - cancel_w;
    let ok_x = cancel_x - scale_dpi(10, dpi) - btn_w;
    let ok_label = if is_encrypted {
        "適用(&A)"
    } else {
        "暗号化を有効にする(&E)"
    };
    let _btn_ok = create_push_button(
        hwnd,
        ok_label,
        (ok_x, y, btn_w, btn_h),
        ID_OK as usize,
        true,
    );
    let _btn_cancel = create_push_button(
        hwnd,
        "キャンセル",
        (cancel_x, y, cancel_w, btn_h),
        ID_CANCEL as usize,
        false,
    );

    unsafe {
        if is_encrypted {
            SetFocus(st.hwnd_cur_pwd);
        } else {
            SetFocus(st.hwnd_new_pwd);
        }
    }
}

unsafe fn handle_settings_submit(hwnd: HWND, st: &mut SettingsState<'_>) {
    if let Some(cur_pw) = st.current_password {
        let entered_cur = get_window_text_zeroizing(st.hwnd_cur_pwd);
        if !cur_pw.matches_str(&entered_cur) {
            clear_edit_text(st.hwnd_cur_pwd);
            show_error(
                hwnd,
                "パスワード不一致",
                "現在のパスワードが正しくありません。",
            );
            unsafe {
                SetFocus(st.hwnd_cur_pwd);
            }
            return;
        }
        let disable_mode = unsafe { SendMessageW(st.hwnd_radio_disable, BM_GETCHECK, 0, 0) }
            == BST_CHECKED as isize;
        if disable_mode {
            if !confirm_yes_no_default_no(
                hwnd,
                "暗号化解除の確認",
                "パスワードによる暗号化を解除し、住所録データを平文で保存しますか？",
            ) {
                return;
            }
            clear_all_settings_edits(st);
            st.result = Some(EncryptionAction::Disable);
            st.done.set(true);
            return;
        }
    }

    let new_raw = get_window_text_zeroizing(st.hwnd_new_pwd);
    let confirm_raw = get_window_text_zeroizing(st.hwnd_confirm_pwd);
    let new_pw = match EncryptionPassword::from_zeroizing(new_raw) {
        Ok(p) => p,
        Err(e) => {
            show_error(hwnd, "入力エラー", &e.to_string());
            unsafe {
                SetFocus(st.hwnd_new_pwd);
                SendMessageW(st.hwnd_new_pwd, EM_SETSEL, 0, -1);
            }
            return;
        }
    };
    if !new_pw.matches_str(&confirm_raw) {
        clear_edit_text(st.hwnd_confirm_pwd);
        show_error(
            hwnd,
            "入力エラー",
            "新しいパスワードと確認用パスワードが一致しません。",
        );
        unsafe {
            SetFocus(st.hwnd_confirm_pwd);
        }
        return;
    }

    clear_all_settings_edits(st);
    st.result = Some(if st.current_password.is_some() {
        EncryptionAction::Change(new_pw)
    } else {
        EncryptionAction::Enable(new_pw)
    });
    st.done.set(true);
}

unsafe extern "system" fn settings_wnd_proc(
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
                let Some(st_ptr) = init_modal_data::<SettingsState<'_>>(hwnd, l_param) else {
                    return -1;
                };
                init_settings_controls(hwnd, &mut *st_ptr);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (ID_OK as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                let Some(st_ptr) = get_modal_data::<SettingsState<'_>>(hwnd) else {
                    return 0;
                };
                let st = &mut *st_ptr;
                if (id == IDC_MODE_CHANGE || id == IDC_MODE_DISABLE) && code == BN_CLICKED {
                    sync_settings_field_enabled(st);
                } else if id == IDC_SETTINGS_SHOW && code == BN_CLICKED {
                    let show =
                        SendMessageW(st.hwnd_show, BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
                    set_password_masked(st.hwnd_cur_pwd, !show);
                    set_password_masked(st.hwnd_new_pwd, !show);
                    set_password_masked(st.hwnd_confirm_pwd, !show);
                } else if id == ID_OK && code == BN_CLICKED {
                    handle_settings_submit(hwnd, st);
                } else if id == ID_CANCEL && code == BN_CLICKED {
                    clear_all_settings_edits(st);
                    st.result = None;
                    st.done.set(true);
                }
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<SettingsState<'_>>(hwnd) {
                    let st = &mut *st_ptr;
                    clear_all_settings_edits(st);
                    st.result = None;
                    st.done.set(true);
                }
                0
            }
            WM_DESTROY => {
                // run_modal_loop が DestroyWindow 前に GWLP_USERDATA を 0 クリアするため GetDlgItem で直接取得する
                clear_edit_text(GetDlgItem(hwnd, IDC_CUR_PWD as i32));
                clear_edit_text(GetDlgItem(hwnd, IDC_NEW_PWD as i32));
                clear_edit_text(GetDlgItem(hwnd, IDC_CONFIRM_PWD as i32));
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

/// パスワード暗号化設定モーダルを表示する。
pub(crate) fn show_encryption_settings_dialog(
    parent: HWND,
    current_password: Option<&EncryptionPassword>,
) -> Option<EncryptionAction> {
    register_modal_class(SETTINGS_CLASS_NAME, settings_wnd_proc);
    let mut state = SettingsState {
        current_password,
        hwnd_radio_change: null_mut(),
        hwnd_radio_disable: null_mut(),
        hwnd_cur_pwd: null_mut(),
        hwnd_new_pwd: null_mut(),
        hwnd_confirm_pwd: null_mut(),
        hwnd_show: null_mut(),
        result: None,
        done: Cell::new(false),
    };
    let height_dip = if current_password.is_some() { 362 } else { 270 };
    let dlg = create_modal_window(
        SETTINGS_CLASS_NAME,
        "パスワード暗号化の設定",
        parent,
        (500, height_dip),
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
            on_cancel_esc: Some(ID_CANCEL),
            ..Default::default()
        },
    );
    state.result
}
