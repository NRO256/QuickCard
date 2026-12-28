#![windows_subsystem = "windows"]

//! QuickCard - スクリーンリーダー・キーボード操作に最適化されたポータブル住所録ソフト。

mod instance;
mod ui;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows_sys::Win32::Graphics::Gdi::DeleteObject;
use windows_sys::Win32::UI::Controls::{
    ICC_BAR_CLASSES, ICC_LISTVIEW_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
};

use quickcard::config::{CONFIG_FILE_NAME, load_config};
use quickcard::crypto::EncryptionPassword;
use quickcard::filter::ALL_CATEGORIES_ID;
use quickcard::history::UndoHistory;
use quickcard::model::{AddressBook, MissingFieldFilter};
use quickcard::storage::{
    CONTACTS_BAK_NAME, CONTACTS_FILE_NAME, ContactsFileKind, check_dir_writable,
    inspect_contacts_file, load_contacts,
};

use instance::{SingleInstanceGuard, main_window_class_name};
use ui::dialogs::password::{UnlockOutcome, show_unlock_dialog};
use ui::helpers::{get_system_dpi, show_error, show_warning};
use ui::state::{APP_NAME, AppState};
use ui::theme::{clear_paint_theme_and_destroy, create_ui_font, rebuild_paint_theme};
use ui::window::run_main_window;

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn show_fatal_load_error_and_exit(err_text: &str) -> ! {
    let body = format!(
        "{err_text}\r\n\r\nデータ保護のため QuickCard を終了します（既存ファイルは上書きしません）。\r\n直前のバックアップ（{CONTACTS_BAK_NAME}）がある場合は、手動でバックアップを複製して復旧してください。"
    );
    show_error(null_mut(), APP_NAME, &body);
    std::process::exit(1);
}

/// 起動時のデータ読み込み（平文は直接読み込み、暗号化時はパスワード入力ダイアログで復号）。
/// ユーザーがパスワード入力をキャンセルした場合は `None` を返す。
fn load_startup_book(contacts_path: &Path) -> Option<(AddressBook, Option<EncryptionPassword>)> {
    let kind = match inspect_contacts_file(contacts_path) {
        Ok(k) => k,
        Err(e) => show_fatal_load_error_and_exit(&e.to_string()),
    };

    match kind {
        ContactsFileKind::Missing | ContactsFileKind::Plain => match load_contacts(contacts_path) {
            Ok(book) => Some((book, None)),
            Err(e) => show_fatal_load_error_and_exit(&e.to_string()),
        },
        ContactsFileKind::Encrypted => {
            let sys_dpi = get_system_dpi();
            let font = create_ui_font(sys_dpi);
            let _ = rebuild_paint_theme(font, sys_dpi);
            let outcome = show_unlock_dialog(contacts_path);
            clear_paint_theme_and_destroy();
            if !font.is_null() {
                unsafe {
                    DeleteObject(font.cast());
                }
            }
            match outcome {
                UnlockOutcome::Unlocked(book, pw) => Some((book, Some(pw))),
                UnlockOutcome::Cancelled => None,
                UnlockOutcome::FatalError(err_text) => show_fatal_load_error_and_exit(&err_text),
            }
        }
        ContactsFileKind::UnsupportedEncrypted => {
            show_fatal_load_error_and_exit(
                "未対応または破損した暗号化データ形式です。新しい版の QuickCard をご使用ください。",
            );
        }
    }
}

fn main() {
    let data_dir = exe_dir();

    // 同一フォルダ配置の多重起動防止・既存ウィンドウ前面化
    let Some(guard) = SingleInstanceGuard::acquire_or_activate(&data_dir) else {
        return;
    };

    // 起動時パスワード解除ダイアログを含む全 UI 表示前に ComCtl32 を初期化する
    let icc = INITCOMMONCONTROLSEX {
        dwSize: core::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES | ICC_BAR_CLASSES,
    };
    unsafe {
        InitCommonControlsEx(&raw const icc);
    }

    let contacts_path = data_dir.join(CONTACTS_FILE_NAME);
    let config_path = data_dir.join(CONFIG_FILE_NAME);

    // 書き込み権限チェック（不可時は読み取り専用モードで起動）
    let writable = check_dir_writable(&data_dir);
    let read_only = !writable;
    if read_only {
        show_warning(
            null_mut(),
            APP_NAME,
            "設定・住所録を保存できません。読み取り専用モードで起動します。\r\n編集する場合は書き込み可能なフォルダ（デスクトップやドキュメント配下など）へ移動して実行してください。",
        );
    }

    // 住所録読み込み（暗号化時はパスワード入力、キャンセル時は無改変終了）
    let Some((book, encryption_password)) = load_startup_book(&contacts_path) else {
        return;
    };

    let config = load_config(&config_path);
    let current_category_id = if config.view.last_category_id == ALL_CATEGORIES_ID
        || book
            .categories
            .iter()
            .any(|c| c.id == config.view.last_category_id)
    {
        config.view.last_category_id.clone()
    } else {
        ALL_CATEGORIES_ID.to_string()
    };

    let is_encrypted = encryption_password.is_some();
    let state = AppState {
        book,
        config,
        contacts_path,
        config_path,
        encryption_password,
        read_only,
        activate_msg: guard.activate_msg,
        current_category_id,
        search_query: String::new(),
        missing_filter: MissingFieldFilter::None,
        visible_indices: Vec::new(),
        checked_ids: HashSet::new(),
        status_parts: [String::new(), String::new(), String::new(), String::new()],
        status_message: match (is_encrypted, read_only) {
            (true, true) => "暗号化データを開きました（読み取り専用モード）。".to_string(),
            (true, false) => "暗号化データのロックを解除しました。".to_string(),
            (false, true) => "読み取り専用モードで起動しました。".to_string(),
            (false, false) => "準備完了".to_string(),
        },
        history: UndoHistory::default(),
        modal_open: false,
    };

    let class_name = main_window_class_name(&guard.hash16);
    let exit_code = run_main_window(&class_name, state);
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}
