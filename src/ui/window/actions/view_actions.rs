//! 表示・フィルタ・並び替え・直接アクション（メール/マップ/QR/URL/バージョン情報）。

use std::ptr::null;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::ShellExecuteW;

use quickcard::direct_action::{build_google_maps_url, build_mailto_url};
use quickcard::model::{MissingFieldFilter, QrEccLevel, SortKey, SortOrder};

use super::persist_config_if_writable;
use crate::ui::dialogs::about::show_about_dialog;
use crate::ui::dialogs::qr_dialog::show_qr_dialog;
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{show_error, with_wide};
use crate::ui::state::*;
use crate::ui::uia;
use crate::ui::window::view::{
    focused_contact_clone, refresh_list_and_status, refresh_status_only, restore_list_focus,
};

pub(in crate::ui::window) fn action_send_mail(hwnd: HWND) {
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
    }
}
