//! メーリングリスト出力ダイアログ（2 書式・UTF-8 BOM 切替・保存・クリップボードコピー・空メール警告）。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, SendMessageW, WM_CLOSE, WM_COMMAND, WM_CREATE, WS_GROUP,
};

use quickcard::export::mailing_list::{
    build_mailing_list, default_mailing_list_filename, write_utf8_text,
};
use quickcard::model::{Contact, MailingListFormat, today_yyyymmdd_local};
use quickcard::validation::{is_valid_email_or_empty, trim_and_sanitize};

use super::super::ffi_ext::*;
use super::super::helpers::{
    copy_text_to_clipboard, create_checkbox, create_push_button, create_radio_button,
    create_static, get_window_dpi, save_file_dialog, scale_dpi, show_error, with_wide,
};
use super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, init_modal_data, register_modal_class, run_modal_loop,
};

const CLASS_NAME: &str = "QuickCardMailingListDlg";
const IDC_FMT_COMMA: u16 = 801;
const IDC_FMT_ANGLE: u16 = 802;
const IDC_BOM: u16 = 803;
const ID_SAVE: u16 = 1;
const ID_COPY: u16 = 10;
const ID_CLOSE: u16 = 2;

pub(crate) struct MailingListResult {
    pub(crate) format: MailingListFormat,
    pub(crate) utf8_bom: bool,
    pub(crate) status_message: Option<String>,
}

struct MailingListState<'a> {
    contacts: Vec<&'a Contact>,
    hidden_checked: usize,
    format: MailingListFormat,
    utf8_bom: bool,
    status_message: Option<String>,
    hwnd_comma: HWND,
    hwnd_angle: HWND,
    hwnd_bom: HWND,
    done: Cell<bool>,
}

fn confirm_skip_empty_emails(owner: HWND, skipped: &[String]) -> bool {
    const MB_YESNO: u32 = 0x0000_0004;
    const MB_ICONWARNING: u32 = 0x0000_0030;
    const IDYES: i32 = 6;
    let preview: Vec<&str> = skipped.iter().take(10).map(|s| s.as_str()).collect();
    let mut names = preview.join("\r\n・");
    if skipped.len() > 10 {
        names.push_str(&format!("\r\n...ほか {} 件", skipped.len() - 10));
    }
    let body = format!(
        "以下の {} 件はメールアドレスが空欄または形式不正です:\r\n・{names}\r\n\r\nこれらをスキップして出力しますか？",
        skipped.len()
    );
    with_wide(&body, |b| {
        with_wide("メールアドレス確認", |t| unsafe {
            MessageBoxW(owner, b, t, MB_YESNO | MB_ICONWARNING) == IDYES
        })
    })
}

fn sync_options_from_controls(st: &mut MailingListState<'_>) {
    st.format = if unsafe { SendMessageW(st.hwnd_angle, BM_GETCHECK, 0, 0) } == BST_CHECKED as isize
    {
        MailingListFormat::NameAngleEmail
    } else {
        MailingListFormat::NameCommaEmail
    };
    st.utf8_bom = unsafe { SendMessageW(st.hwnd_bom, BM_GETCHECK, 0, 0) } == BST_CHECKED as isize;
}

fn execute_output(hwnd: HWND, st: &mut MailingListState<'_>, to_clipboard: bool) -> bool {
    sync_options_from_controls(st);

    let out = build_mailing_list(&st.contacts, st.format);
    if out.included_count == 0 {
        show_error(
            hwnd,
            "出力エラー",
            "チェック済みの連絡先はいずれもメールアドレスが空欄または形式不正のため、出力対象が 0 件です。",
        );
        return false;
    }
    if !out.skipped_names.is_empty() && !confirm_skip_empty_emails(hwnd, &out.skipped_names) {
        return false;
    }

    if to_clipboard {
        match copy_text_to_clipboard(hwnd, &out.text) {
            Ok(()) => {
                let msg = if out.skipped_names.is_empty() {
                    format!(
                        "メーリングリスト（{} 件）をクリップボードにコピーしました。",
                        out.included_count
                    )
                } else {
                    format!(
                        "メーリングリスト（{} 件・{} 件スキップ）をクリップボードにコピーしました。",
                        out.included_count,
                        out.skipped_names.len()
                    )
                };
                st.status_message = Some(msg);
                true
            }
            Err(e) => {
                show_error(hwnd, "コピーエラー", &e);
                false
            }
        }
    } else {
        let def_name = default_mailing_list_filename(&today_yyyymmdd_local());
        let Some(path) = save_file_dialog(
            hwnd,
            "メーリングリストをファイルに保存",
            &[
                ("テキストファイル (*.txt)", "*.txt"),
                ("すべてのファイル (*.*)", "*.*"),
            ],
            "txt",
            &def_name,
        ) else {
            return false;
        };
        match write_utf8_text(&path, &out.text, st.utf8_bom) {
            Ok(()) => {
                let msg = if out.skipped_names.is_empty() {
                    format!(
                        "メーリングリスト（{} 件）を保存しました。",
                        out.included_count
                    )
                } else {
                    format!(
                        "メーリングリスト（{} 件・{} 件スキップ）を保存しました。",
                        out.included_count,
                        out.skipped_names.len()
                    )
                };
                st.status_message = Some(msg);
                true
            }
            Err(e) => {
                show_error(
                    hwnd,
                    "保存エラー",
                    &format!("ファイルを保存できませんでした:\r\n{e}"),
                );
                false
            }
        }
    }
}

unsafe fn init_ml_controls(hwnd: HWND, st: &mut MailingListState<'_>) {
    let dpi = get_window_dpi(hwnd);
    let m = scale_dpi(16, dpi);
    let w = scale_dpi(400, dpi);

    let skipped_cnt = st
        .contacts
        .iter()
        .filter(|c| {
            let e = trim_and_sanitize(&c.email);
            e.is_empty() || !is_valid_email_or_empty(&e)
        })
        .count();
    let mut sum_lines = vec![format!(
        "対象: チェック済み {} 件（うち空欄・形式不正: {skipped_cnt} 件）",
        st.contacts.len()
    )];
    if st.hidden_checked > 0 {
        sum_lines.push(format!(
            "※表示外のチェック済み項目が {} 件含まれます。",
            st.hidden_checked
        ));
    }
    let _ = create_static(
        hwnd,
        &sum_lines.join("\r\n"),
        (m, m, w, scale_dpi(40, dpi)),
        810,
    );

    let y0 = m + scale_dpi(48, dpi);
    st.hwnd_comma = create_radio_button(
        hwnd,
        "名前, メールアドレス,（1行1件・末尾カンマ）(&1)",
        (m, y0, w, scale_dpi(24, dpi)),
        IDC_FMT_COMMA as usize,
        true,
        st.format == MailingListFormat::NameCommaEmail,
    );
    st.hwnd_angle = create_radio_button(
        hwnd,
        "名前 <メールアドレス>,（メーラー貼り付け用）(&2)",
        (m, y0 + scale_dpi(28, dpi), w, scale_dpi(24, dpi)),
        IDC_FMT_ANGLE as usize,
        false,
        st.format == MailingListFormat::NameAngleEmail,
    );

    st.hwnd_bom = create_checkbox(
        hwnd,
        "UTF-8（BOM 付き）で保存する(&B)",
        (m, y0 + scale_dpi(66, dpi), w, scale_dpi(24, dpi)),
        IDC_BOM as usize,
        WS_GROUP,
        st.utf8_bom,
    );

    let by = y0 + scale_dpi(104, dpi);
    let bw_save = scale_dpi(134, dpi);
    let bw_copy = scale_dpi(158, dpi);
    let bw_close = scale_dpi(88, dpi);

    let btn_save = create_push_button(
        hwnd,
        "ファイルに保存(&S)...",
        (m, by, bw_save, scale_dpi(30, dpi)),
        ID_SAVE as usize,
        true,
    );
    let _btn_copy = create_push_button(
        hwnd,
        "クリップボードにコピー(&C)",
        (
            m + bw_save + scale_dpi(10, dpi),
            by,
            bw_copy,
            scale_dpi(30, dpi),
        ),
        ID_COPY as usize,
        false,
    );
    let _btn_close = create_push_button(
        hwnd,
        "閉じる",
        (
            m + bw_save + bw_copy + scale_dpi(20, dpi),
            by,
            bw_close,
            scale_dpi(30, dpi),
        ),
        ID_CLOSE as usize,
        false,
    );

    unsafe {
        SetFocus(btn_save);
    }
}

unsafe extern "system" fn ml_wnd_proc(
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
                let Some(st_ptr) = init_modal_data::<MailingListState<'_>>(hwnd, l_param) else {
                    return -1;
                };
                init_ml_controls(hwnd, &mut *st_ptr);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (ID_SAVE as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                if code == BN_CLICKED
                    && let Some(st_ptr) = get_modal_data::<MailingListState<'_>>(hwnd)
                {
                    let st = &mut *st_ptr;
                    if id == ID_SAVE {
                        if execute_output(hwnd, st, false) {
                            st.done.set(true);
                        }
                    } else if id == ID_COPY {
                        if execute_output(hwnd, st, true) {
                            st.done.set(true);
                        }
                    } else if id == ID_CLOSE {
                        sync_options_from_controls(st);
                        st.done.set(true);
                    }
                }
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<MailingListState<'_>>(hwnd) {
                    let st = &mut *st_ptr;
                    sync_options_from_controls(st);
                    st.done.set(true);
                }
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

pub(crate) fn show_mailing_list_dialog(
    parent: HWND,
    contacts: Vec<&Contact>,
    hidden_checked: usize,
    initial_format: MailingListFormat,
    initial_bom: bool,
) -> MailingListResult {
    register_modal_class(CLASS_NAME, ml_wnd_proc);
    let mut state = MailingListState {
        contacts,
        hidden_checked,
        format: initial_format,
        utf8_bom: initial_bom,
        status_message: None,
        hwnd_comma: null_mut(),
        hwnd_angle: null_mut(),
        hwnd_bom: null_mut(),
        done: Cell::new(false),
    };
    let dlg = create_modal_window(
        CLASS_NAME,
        "メーリングリスト出力",
        parent,
        (434, 214),
        false,
        (&raw mut state).cast(),
    );
    if !dlg.is_null() {
        run_modal_loop(
            dlg,
            parent,
            || state.done.get(),
            &ModalLoopConfig {
                on_default_enter: Some(ID_SAVE),
                on_cancel_esc: Some(ID_CLOSE),
                ..Default::default()
            },
        );
    }
    MailingListResult {
        format: state.format,
        utf8_bom: state.utf8_bom,
        status_message: state.status_message,
    }
}
