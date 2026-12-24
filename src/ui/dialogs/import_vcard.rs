//! vCard インポート確認ダイアログ（インポート先カテゴリー・重複スキップ選択）。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, CreateWindowExW, SendMessageW, SetWindowLongPtrW, WM_CLOSE, WM_COMMAND,
    WM_CREATE, WS_CHILD, WS_CLIPSIBLINGS, WS_TABSTOP, WS_VISIBLE,
};

use quickcard::model::{Category, UNCATEGORIZED_ID};

use super::super::ffi_ext::*;
use super::super::helpers::{
    create_combobox, create_label, create_push_button, create_static, get_window_dpi, scale_dpi,
    send_set_font, with_wide,
};
use super::super::theme::{apply_standard_control_theme, get_paint_theme};
use super::modal::{
    create_modal_window, default_modal_def_proc, get_modal_data, handle_modal_theme_message,
    register_modal_class, run_modal_loop,
};

const CLASS_NAME: &str = "QuickCardVCardImportDlg";
const ID_CAT_COMBO: usize = 810;
const ID_SKIP_DUP_CHK: usize = 811;
const ID_IMPORT: u16 = 1;
const ID_CANCEL: u16 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VCardImportChoice {
    pub(crate) category_id: String,
    pub(crate) skip_duplicates: bool,
}

pub(crate) struct VCardImportSummary {
    pub(crate) file_name: String,
    pub(crate) valid_count: usize,
    pub(crate) duplicate_count: usize,
    pub(crate) skipped_empty_name: usize,
    pub(crate) invalid_email_cleared: usize,
}

struct ImportDialogState {
    summary_text: String,
    skip_label: String,
    categories: Vec<Category>,
    initial_cat_idx: usize,
    hwnd_cat_combo: HWND,
    hwnd_skip_chk: HWND,
    result: Option<VCardImportChoice>,
    done: Cell<bool>,
}

fn truncate_for_display(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = s.chars().take(keep).collect();
    format!("{prefix}...")
}

fn build_summary_text(summary: &VCardImportSummary) -> String {
    let display_name = truncate_for_display(&summary.file_name, 42);
    let mut lines = vec![
        format!("ファイル: {display_name}"),
        format!("読み込み可能な連絡先: {} 件", summary.valid_count),
    ];
    if summary.duplicate_count > 0 {
        lines.push(format!(
            "既存の連絡先との重複候補: {} 件",
            summary.duplicate_count
        ));
    }
    if summary.skipped_empty_name > 0 {
        lines.push(format!(
            "※氏名・組織名が空のため対象外: {} 件",
            summary.skipped_empty_name
        ));
    }
    if summary.invalid_email_cleared > 0 {
        lines.push(format!(
            "※形式不正のメールアドレスを空欄として取り込み: {} 件",
            summary.invalid_email_cleared
        ));
    }
    lines.join("\r\n")
}

unsafe extern "system" fn import_wnd_proc(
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
                let Some(st_ptr) = get_modal_data::<ImportDialogState>(hwnd) else {
                    return -1;
                };
                let st = &mut *st_ptr;
                let dpi = get_window_dpi(hwnd);
                let font = get_paint_theme().font;
                let m = scale_dpi(16, dpi);
                let w = scale_dpi(408, dpi);

                let lbl_sum =
                    create_static(hwnd, &st.summary_text, (m, m, w, scale_dpi(104, dpi)), 801);
                send_set_font(lbl_sum, font);

                let cat_y = m + scale_dpi(112, dpi);
                let lbl_cat = create_label(
                    hwnd,
                    "インポート先カテゴリー(&C):",
                    (m, cat_y, scale_dpi(176, dpi), scale_dpi(24, dpi)),
                    802,
                );
                send_set_font(lbl_cat, font);

                let cb_x = m + scale_dpi(180, dpi);
                let cb_w = w - scale_dpi(180, dpi);
                let h_cb = create_combobox(
                    hwnd,
                    (cb_x, cat_y, cb_w, scale_dpi(200, dpi)),
                    ID_CAT_COMBO,
                    false,
                );
                for cat in &st.categories {
                    with_wide(&cat.name, |p| {
                        SendMessageW(h_cb, CB_ADDSTRING, 0, p as LPARAM);
                    });
                }
                SendMessageW(h_cb, CB_SETCURSEL, st.initial_cat_idx, 0);
                st.hwnd_cat_combo = h_cb;

                let chk_y = cat_y + scale_dpi(38, dpi);
                let h_chk = with_wide("BUTTON", |cls| {
                    with_wide(&st.skip_label, |t| {
                        CreateWindowExW(
                            0,
                            cls,
                            t,
                            WS_CHILD
                                | WS_VISIBLE
                                | WS_TABSTOP
                                | WS_CLIPSIBLINGS
                                | BS_AUTOCHECKBOX as u32,
                            m,
                            chk_y,
                            w,
                            scale_dpi(24, dpi),
                            hwnd,
                            ID_SKIP_DUP_CHK as _,
                            GetModuleHandleW(null()),
                            null(),
                        )
                    })
                });
                send_set_font(h_chk, font);
                apply_standard_control_theme(h_chk, false);
                SendMessageW(h_chk, BM_SETCHECK, BST_CHECKED, 0);
                st.hwnd_skip_chk = h_chk;

                let btn_y = chk_y + scale_dpi(40, dpi);
                let btn_w = scale_dpi(120, dpi);
                let btn_h = scale_dpi(30, dpi);
                let _btn_import = create_push_button(
                    hwnd,
                    "インポート(&I)",
                    (m + w - btn_w * 2 - scale_dpi(8, dpi), btn_y, btn_w, btn_h),
                    ID_IMPORT as usize,
                    true,
                );
                let _btn_cancel = create_push_button(
                    hwnd,
                    "キャンセル",
                    (m + w - btn_w, btn_y, btn_w, btn_h),
                    ID_CANCEL as usize,
                    false,
                );

                SetFocus(h_cb);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (ID_IMPORT as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                if let Some(st_ptr) = get_modal_data::<ImportDialogState>(hwnd) {
                    let st = &mut *st_ptr;
                    if id == ID_IMPORT {
                        let sel = SendMessageW(st.hwnd_cat_combo, CB_GETCURSEL, 0, 0);
                        let cat_id = if sel >= 0 {
                            st.categories
                                .get(sel as usize)
                                .map(|c| c.id.clone())
                                .unwrap_or_else(|| UNCATEGORIZED_ID.to_string())
                        } else {
                            UNCATEGORIZED_ID.to_string()
                        };
                        let skip_duplicates = SendMessageW(st.hwnd_skip_chk, BM_GETCHECK, 0, 0)
                            as usize
                            == BST_CHECKED;
                        st.result = Some(VCardImportChoice {
                            category_id: cat_id,
                            skip_duplicates,
                        });
                        st.done.set(true);
                    } else if id == ID_CANCEL {
                        st.done.set(true);
                    }
                }
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<ImportDialogState>(hwnd) {
                    (*st_ptr).done.set(true);
                }
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

pub(crate) fn show_vcard_import_dialog(
    parent: HWND,
    summary: &VCardImportSummary,
    categories: &[Category],
    default_category_id: &str,
) -> Option<VCardImportChoice> {
    register_modal_class(CLASS_NAME, import_wnd_proc);
    let initial_cat_idx = categories
        .iter()
        .position(|c| c.id == default_category_id)
        .unwrap_or(0);
    let skip_label = if summary.duplicate_count > 0 {
        format!(
            "既存の連絡先と重複する項目をスキップする(&K)（{} 件）",
            summary.duplicate_count
        )
    } else {
        "既存の連絡先と重複する項目をスキップする(&K)".to_string()
    };

    let mut state = ImportDialogState {
        summary_text: build_summary_text(summary),
        skip_label,
        categories: categories.to_vec(),
        initial_cat_idx,
        hwnd_cat_combo: null_mut(),
        hwnd_skip_chk: null_mut(),
        result: None,
        done: Cell::new(false),
    };
    let dlg = create_modal_window(
        CLASS_NAME,
        "vCard インポートの確認",
        parent,
        (440, 252),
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
        Some(ID_IMPORT),
        Some(ID_CANCEL),
        None,
        &[],
    );
    state.result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_summary_text_includes_optional_warnings() {
        let s = VCardImportSummary {
            file_name: "sample.vcf".into(),
            valid_count: 5,
            duplicate_count: 2,
            skipped_empty_name: 1,
            invalid_email_cleared: 1,
        };
        let text = build_summary_text(&s);
        assert!(text.contains("sample.vcf"));
        assert!(text.contains("5 件"));
        assert!(text.contains("重複候補: 2 件"));
        assert!(text.contains("対象外: 1 件"));
        assert!(text.contains("空欄として取り込み: 1 件"));
    }

    #[test]
    fn test_truncate_for_display_multibyte_safe() {
        let short = "contacts.vcf";
        assert_eq!(truncate_for_display(short, 42), short);
        let long_jp =
            "とても長い日本語の住所録バックアップファイル名テストデータサンプル20261224.vcf";
        let truncated = truncate_for_display(long_jp, 20);
        assert!(truncated.ends_with("..."));
        assert_eq!(truncated.chars().count(), 20);
    }
}
