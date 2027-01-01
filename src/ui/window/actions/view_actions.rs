//! 表示・フィルタ・並び替え・直接アクション（メール/マップ/QR/URL/バージョン情報）。

use std::ptr::null;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use quickcard::config::{COLUMN_COUNT, DEFAULT_COLUMN_WIDTHS_DIP};
use quickcard::direct_action::{build_google_maps_url, build_mailto_url};
use quickcard::model::{Contact, MissingFieldFilter, QrEccLevel, SortKey, SortOrder};

use super::persist_config_if_writable;
use crate::ui::dialogs::about::show_about_dialog;
use crate::ui::dialogs::qr_dialog::show_qr_dialog;
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{
    copy_text_to_clipboard, get_window_dpi, scale_dpi, show_error, with_wide,
};
use crate::ui::state::*;
use crate::ui::uia;
use crate::ui::window::view::{
    focused_contact_clone, refresh_list_and_status, refresh_status_only, restore_list_focus,
};

pub(in crate::ui::window) fn action_send_mail(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let Some(contact) = focused_contact_clone() else {
        refresh_status_only(Some("メールを作成する連絡先を選択してください。"), true);
        return;
    };
    let Some(url) = build_mailto_url(&contact) else {
        refresh_status_only(
            Some("選択中の連絡先に有効なメールアドレスが登録されていません。"),
            true,
        );
        return;
    };
    if action_open_url(hwnd, &url) {
        let msg = format!(
            "「{}」宛のメール作成画面を開きました。",
            contact.display_name()
        );
        refresh_status_only(Some(&msg), true);
    } else {
        let err_msg = "既定のメールアプリを起動できませんでした。Windows の既定のアプリ設定を確認してください。";
        show_error(hwnd, "メール作成エラー", err_msg);
        refresh_status_only(Some(err_msg), true);
    }
}

pub(in crate::ui::window) fn action_open_map(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let Some(contact) = focused_contact_clone() else {
        refresh_status_only(Some("住所を開く連絡先を選択してください。"), true);
        return;
    };
    let Some(url) = build_google_maps_url(&contact) else {
        refresh_status_only(Some("選択中の連絡先に住所が登録されていません。"), true);
        return;
    };
    if action_open_url(hwnd, &url) {
        let msg = format!(
            "「{}」の住所を Google マップで開きました。",
            contact.display_name()
        );
        refresh_status_only(Some(&msg), true);
    } else {
        let err_msg = "既定のブラウザーで Google マップを開けませんでした。";
        show_error(hwnd, "Google マップ起動エラー", err_msg);
        refresh_status_only(Some(err_msg), true);
    }
}

pub(in crate::ui::window) fn action_set_missing_filter(filter: MissingFieldFilter) {
    let preserve = focused_contact_clone().map(|c| c.id);
    let _ = with_state_mut(|s| {
        s.missing_filter = filter;
    });
    refresh_list_and_status(preserve.as_deref(), true);
}

pub(in crate::ui::window) fn action_show_qr(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let Some(contact) = focused_contact_clone() else {
        refresh_status_only(Some("二次元コードを表示する連絡先がありません。"), true);
        return;
    };
    let (inc_addr, ecc) = with_state(|s| {
        (
            s.config.qr_code.include_address,
            s.config.qr_code.error_correction,
        )
    })
    .unwrap_or((true, QrEccLevel::M));
    let res = show_qr_dialog(hwnd, &contact, inc_addr, ecc);
    let changed = res.include_address != inc_addr || res.ecc != ecc;
    let _ = with_state_mut(|s| {
        s.config.qr_code.include_address = res.include_address;
        s.config.qr_code.error_correction = res.ecc;
    });
    if changed {
        persist_config_if_writable();
    }
    restore_list_focus();
}

fn sort_order_label(key: SortKey, order: SortOrder) -> &'static str {
    match (key, order) {
        (SortKey::Kana, SortOrder::Asc) => "フリガナ昇順",
        (SortKey::Kana, SortOrder::Desc) => "フリガナ降順",
        (SortKey::Name, SortOrder::Asc) => "名前昇順",
        (SortKey::Name, SortOrder::Desc) => "名前降順",
        (SortKey::CreatedAt, SortOrder::Asc) => "登録順昇順",
        (SortKey::CreatedAt, SortOrder::Desc) => "登録順降順",
    }
}

pub(in crate::ui::window) fn action_set_sort(key: SortKey, order: SortOrder) {
    let preserve = focused_contact_clone().map(|c| c.id);
    let msg = format!("{}で並び替えました。", sort_order_label(key, order));
    let _ = with_state_mut(|s| {
        s.config.view.sort_key = key;
        s.config.view.sort_order = order;
        s.status_message = msg.clone();
    });
    refresh_list_and_status(preserve.as_deref(), false);
    persist_config_if_writable();
    if let Some(hwnd_main) = with_ui(|u| u.hwnd_main) {
        uia::announce(hwnd_main, &msg);
    }
}

pub(in crate::ui::window) fn is_allowed_external_url(url: &str) -> bool {
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    url.starts_with("https://") || url.starts_with("mailto:")
}

pub(in crate::ui::window) fn action_open_url(hwnd: HWND, url: &str) -> bool {
    if !is_allowed_external_url(url) {
        return false;
    }
    let ret = with_wide("open", |op| {
        with_wide(url, |u| unsafe {
            ShellExecuteW(hwnd, op, u, null(), null(), SW_SHOWNORMAL)
        })
    });
    (ret as isize) > 32
}

pub(in crate::ui::window) fn format_contact_summary(contact: &Contact) -> String {
    let mut lines = Vec::new();
    let name = contact.display_name();
    let kana = contact.display_kana();
    if !kana.is_empty() {
        lines.push(format!("{name}（{kana}）"));
    } else if !name.is_empty() {
        lines.push(name);
    }
    if !contact.email.trim().is_empty() {
        lines.push(format!("メール: {}", contact.email.trim()));
    }
    if !contact.phone.trim().is_empty() {
        lines.push(format!("電話: {}", contact.phone.trim()));
    }
    let addr = contact.display_address();
    let postal = contact.postal_code.trim();
    match (!postal.is_empty(), !addr.is_empty()) {
        (true, true) => lines.push(format!("住所: 〒{postal} {addr}")),
        (true, false) => lines.push(format!("郵便番号: 〒{postal}")),
        (false, true) => lines.push(format!("住所: {addr}")),
        (false, false) => {}
    }
    lines.join("\r\n")
}

fn format_copy_address(contact: &Contact) -> String {
    let addr = contact.display_address();
    let postal = contact.postal_code.trim();
    match (!postal.is_empty(), !addr.is_empty()) {
        (true, true) => format!("〒{postal} {addr}"),
        (true, false) => format!("〒{postal}"),
        (false, true) => addr,
        (false, false) => String::new(),
    }
}

pub(in crate::ui::window) fn action_copy_contact_summary(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let Some(contact) = focused_contact_clone() else {
        refresh_status_only(Some("コピーする連絡先を選択してください。"), true);
        return;
    };
    let text = format_contact_summary(&contact);
    match copy_text_to_clipboard(hwnd, &text) {
        Ok(()) => {
            let msg = format!(
                "「{}」の連絡先情報をクリップボードにコピーしました。",
                contact.display_name()
            );
            refresh_status_only(Some(&msg), true);
        }
        Err(e) => {
            show_error(hwnd, "コピーエラー", &e);
        }
    }
}

pub(in crate::ui::window) fn action_copy_email(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let Some(contact) = focused_contact_clone() else {
        refresh_status_only(Some("コピーする連絡先を選択してください。"), true);
        return;
    };
    let email = contact.email.trim();
    if email.is_empty() {
        refresh_status_only(
            Some("選択中の連絡先にメールアドレスが登録されていません。"),
            true,
        );
        return;
    }
    match copy_text_to_clipboard(hwnd, email) {
        Ok(()) => {
            let msg = format!(
                "「{}」のメールアドレスをクリップボードにコピーしました。",
                contact.display_name()
            );
            refresh_status_only(Some(&msg), true);
        }
        Err(e) => show_error(hwnd, "コピーエラー", &e),
    }
}

pub(in crate::ui::window) fn action_copy_phone(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let Some(contact) = focused_contact_clone() else {
        refresh_status_only(Some("コピーする連絡先を選択してください。"), true);
        return;
    };
    let phone = contact.phone.trim();
    if phone.is_empty() {
        refresh_status_only(Some("選択中の連絡先に電話番号が登録されていません。"), true);
        return;
    }
    match copy_text_to_clipboard(hwnd, phone) {
        Ok(()) => {
            let msg = format!(
                "「{}」の電話番号をクリップボードにコピーしました。",
                contact.display_name()
            );
            refresh_status_only(Some(&msg), true);
        }
        Err(e) => show_error(hwnd, "コピーエラー", &e),
    }
}

pub(in crate::ui::window) fn action_copy_address(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let Some(contact) = focused_contact_clone() else {
        refresh_status_only(Some("コピーする連絡先を選択してください。"), true);
        return;
    };
    let addr = format_copy_address(&contact);
    if addr.is_empty() {
        refresh_status_only(Some("選択中の連絡先に住所が登録されていません。"), true);
        return;
    }
    match copy_text_to_clipboard(hwnd, &addr) {
        Ok(()) => {
            let msg = format!(
                "「{}」の住所をクリップボードにコピーしました。",
                contact.display_name()
            );
            refresh_status_only(Some(&msg), true);
        }
        Err(e) => show_error(hwnd, "コピーエラー", &e),
    }
}

pub(in crate::ui::window) fn action_reset_column_widths(hwnd: HWND) {
    let dpi = get_window_dpi(hwnd);
    if let Some(hwnd_list) = with_ui(|u| u.hwnd_list) {
        for (col, &w_dip) in DEFAULT_COLUMN_WIDTHS_DIP
            .iter()
            .enumerate()
            .take(COLUMN_COUNT)
        {
            let px = scale_dpi(w_dip, dpi);
            unsafe {
                SendMessageW(hwnd_list, LVM_SETCOLUMNWIDTH, col, px as LPARAM);
            }
        }
    }
    let _ = with_state_mut(|s| {
        s.config.view.column_widths_dip = DEFAULT_COLUMN_WIDTHS_DIP.to_vec();
    });
    persist_config_if_writable();
    refresh_status_only(Some("列幅を初期状態に戻しました。"), true);
}

pub(in crate::ui::window) fn action_about(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    show_about_dialog(hwnd);
    restore_list_focus();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sort_order_label_all_variants() {
        assert_eq!(
            sort_order_label(SortKey::Kana, SortOrder::Asc),
            "フリガナ昇順"
        );
        assert_eq!(
            sort_order_label(SortKey::Kana, SortOrder::Desc),
            "フリガナ降順"
        );
        assert_eq!(sort_order_label(SortKey::Name, SortOrder::Asc), "名前昇順");
        assert_eq!(sort_order_label(SortKey::Name, SortOrder::Desc), "名前降順");
        assert_eq!(
            sort_order_label(SortKey::CreatedAt, SortOrder::Asc),
            "登録順昇順"
        );
        assert_eq!(
            sort_order_label(SortKey::CreatedAt, SortOrder::Desc),
            "登録順降順"
        );
    }

    #[test]
    fn test_is_allowed_external_url() {
        assert!(is_allowed_external_url("https://nro256.github.io/portal/"));
        assert!(is_allowed_external_url("mailto:user@example.com"));
        assert!(!is_allowed_external_url("http://example.com"));
        assert!(!is_allowed_external_url("file:///C:/Windows/win.ini"));
        assert!(!is_allowed_external_url("cmd.exe"));
        // 制御文字・空白文字を含む URL は拒否
        assert!(!is_allowed_external_url("https://example.com/\r\nevil"));
        assert!(!is_allowed_external_url("https://example.com/\n"));
        assert!(!is_allowed_external_url("https://example.com/\0"));
        assert!(!is_allowed_external_url("https://example.com/\t"));
        assert!(!is_allowed_external_url("https://example.com/a b"));
        assert!(!is_allowed_external_url("https://example.com/a\u{3000}b"));
        assert!(!is_allowed_external_url(
            "mailto:user@example.com\r\nbcc:a@b.com"
        ));
        assert!(!is_allowed_external_url("mailto:user @example.com"));
    }

    #[test]
    fn test_format_contact_summary_and_address() {
        let c = Contact {
            last_name: "山田".into(),
            first_name: "太郎".into(),
            last_name_kana: "ヤマダ".into(),
            first_name_kana: "タロウ".into(),
            email: "taro@example.com".into(),
            phone: "090-1234-5678".into(),
            postal_code: "750-0001".into(),
            prefecture: "山口県".into(),
            city: "下関市".into(),
            street: "幸町1-2-3".into(),
            ..Default::default()
        };
        let summary = format_contact_summary(&c);
        assert!(summary.contains("山田 太郎（ヤマダ タロウ）"));
        assert!(summary.contains("メール: taro@example.com"));
        assert!(summary.contains("電話: 090-1234-5678"));
        assert!(summary.contains("住所: 〒750-0001 山口県下関市幸町1-2-3"));
        assert_eq!(format_copy_address(&c), "〒750-0001 山口県下関市幸町1-2-3");
    }
}
