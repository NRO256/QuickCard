#![windows_subsystem = "windows"]

//! QuickCard - スクリーンリーダー・キーボード操作に最適化されたポータブル住所録ソフト。

mod instance;
mod ui;

use std::collections::HashSet;
use std::path::PathBuf;
use std::ptr::null_mut;

use quickcard::config::{CONFIG_FILE_NAME, load_config};
use quickcard::filter::ALL_CATEGORIES_ID;
use quickcard::history::UndoHistory;
use quickcard::model::MissingFieldFilter;
use quickcard::storage::{
    CONTACTS_BAK_NAME, CONTACTS_FILE_NAME, check_dir_writable, load_contacts,
};

use instance::{SingleInstanceGuard, main_window_class_name};
use ui::helpers::{show_error, show_warning};
use ui::state::{APP_NAME, AppState};
use ui::window::run_main_window;

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn main() {
    let data_dir = exe_dir();

    // 同一フォルダ配置の多重起動防止・既存ウィンドウ前面化
    let Some(guard) = SingleInstanceGuard::acquire_or_activate(&data_dir) else {
        return;
    };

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

    // 住所録読み込み（破損・未対応バージョン時は既存ファイルを一切触らず即終了）
    let book = match load_contacts(&contacts_path) {
        Ok(b) => b,
        Err(e) => {
            let body = format!(
                "{e}\r\n\r\nデータ保護のため QuickCard を終了します（既存ファイルは上書きしません）。\r\n直前のバックアップ（{CONTACTS_BAK_NAME}）がある場合は、手動でバックアップを複製して復旧してください。"
            );
            show_error(null_mut(), APP_NAME, &body);
            std::process::exit(1);
        }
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

    let state = AppState {
        book,
        config,
        contacts_path,
        config_path,
        read_only,
        activate_msg: guard.activate_msg,
        current_category_id,
        search_query: String::new(),
        missing_filter: MissingFieldFilter::None,
        visible_indices: Vec::new(),
        checked_ids: HashSet::new(),
        status_parts: [String::new(), String::new(), String::new(), String::new()],
        status_message: if read_only {
            "読み取り専用モードで起動しました。".to_string()
        } else {
            "準備完了".to_string()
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
