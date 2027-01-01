//! メイン画面ユーザーアクション（共通コミット・履歴操作・各ドメインアクション再エクスポート）。

mod crud;
mod transfer;
mod view_actions;

use windows_sys::Win32::Foundation::HWND;

use quickcard::config::save_config;
use quickcard::filter::ALL_CATEGORIES_ID;
use quickcard::storage::{CONTACTS_BAK_NAME, StorageError, save_contacts_with_password};

use super::view::{
    refresh_category_combo, refresh_list_and_status, refresh_status_only, restore_list_focus,
    update_main_title,
};
use crate::ui::dialogs::password::{EncryptionAction, show_encryption_settings_dialog};
use crate::ui::helpers::{show_error, show_warning};
use crate::ui::state::*;
use crate::ui::uia;

pub(in crate::ui::window) use crud::{
    action_bulk_delete, action_bulk_move_category, action_check_all_visible, action_delete_contact,
    action_duplicate_contact, action_edit_contact, action_manage_categories, action_new_contact,
    action_toggle_select_all, action_uncheck_all,
};
pub(in crate::ui::window) use transfer::{
    action_export_csv, action_export_mailing_list, action_export_vcard, action_import_vcard,
};
pub(in crate::ui::window) use view_actions::{
    action_about, action_copy_address, action_copy_contact_summary, action_copy_email,
    action_copy_phone, action_open_map, action_open_url, action_reset_column_widths,
    action_send_mail, action_set_missing_filter, action_set_sort, action_show_qr,
};

pub(super) fn notify_read_only_blocked() {
    refresh_status_only(Some("読み取り専用モードのため編集できません。"), true);
}

/// 変更後の候補 `AddressBook` を先に `contacts.json` へ原子的保存し、
/// 成功した場合のみメモリ上の状態へ確定し、変更前状態を Undo 履歴へ積む。
pub(super) fn try_commit_book_change(
    hwnd: HWND,
    history_label: &str,
    mutate: impl FnOnce(&mut quickcard::model::AddressBook),
) -> bool {
    let prep = with_state(|s| {
        if s.read_only {
            return None;
        }
        Some((
            s.contacts_path.clone(),
            s.book.clone(),
            s.encryption_password.clone(),
        ))
    })
    .flatten();
    let Some((path, mut candidate, password)) = prep else {
        return false;
    };
    let before = candidate.clone();
    mutate(&mut candidate);
    match save_contacts_with_password(&path, &candidate, password.as_ref(), false) {
        Ok(()) => {
            let _ = with_state_mut(|s| {
                s.history.push(history_label, before);
                s.book = candidate;
            });
            true
        }
        Err(e) => {
            show_error(
                hwnd,
                "保存エラー",
                &format!("住所録を保存できませんでした:\r\n{e}"),
            );
            false
        }
    }
}

pub(in crate::ui::window) fn persist_config_if_writable() {
    let prep = with_state(|s| {
        if s.read_only {
            None
        } else {
            Some((s.config_path.clone(), s.config.clone()))
        }
    })
    .flatten();
    if let Some((path, cfg)) = prep {
        let _ = save_config(&path, &cfg);
    }
}

fn apply_history_transition(hwnd: HWND, is_undo: bool) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let prep = with_state(|s| {
        if s.read_only {
            return Err("読み取り専用モードのため編集できません。");
        }
        let peeked = if is_undo {
            s.history.peek_undo()
        } else {
            s.history.peek_redo()
        };
        let Some((label, target_book)) = peeked else {
            return Err(if is_undo {
                "元に戻す操作がありません。"
            } else {
                "やり直す操作がありません。"
            });
        };
        Ok((
            s.contacts_path.clone(),
            label.to_string(),
            target_book.clone(),
            s.encryption_password.clone(),
        ))
    });
    let Some(prep) = prep else {
        return;
    };
    let (path, label, restored_book, password) = match prep {
        Ok(v) => v,
        Err(msg) => {
            refresh_status_only(Some(msg), true);
            return;
        }
    };

    if let Err(e) = save_contacts_with_password(&path, &restored_book, password.as_ref(), false) {
        show_error(
            hwnd,
            "保存エラー",
            &format!("履歴の復元内容を保存できませんでした:\r\n{e}"),
        );
        return;
    }

    let msg = if is_undo {
        format!("元に戻しました（{label}）。")
    } else {
        format!("やり直しました（{label}）。")
    };
    let category_reset = with_state_mut(|s| {
        let current = s.book.clone();
        let committed = if is_undo {
            s.history.commit_undo(current)
        } else {
            s.history.commit_redo(current)
        };
        if let Some((_, next_book)) = committed {
            s.book = next_book;
        }
        let valid_contact_ids: std::collections::HashSet<&str> =
            s.book.contacts.iter().map(|c| c.id.as_str()).collect();
        s.checked_ids
            .retain(|id| valid_contact_ids.contains(id.as_str()));

        let mut reset = false;
        if s.current_category_id != ALL_CATEGORIES_ID
            && !s
                .book
                .categories
                .iter()
                .any(|c| c.id == s.current_category_id)
        {
            s.current_category_id = ALL_CATEGORIES_ID.to_string();
            s.config.view.last_category_id = ALL_CATEGORIES_ID.to_string();
            reset = true;
        }
        s.status_message = msg.clone();
        reset
    })
    .unwrap_or(false);

    if category_reset {
        persist_config_if_writable();
    }
    refresh_category_combo();
    refresh_list_and_status(None, false);
    restore_list_focus();
    uia::announce(hwnd, &msg);
}

pub(in crate::ui::window) fn action_undo(hwnd: HWND) {
    apply_history_transition(hwnd, true);
}

pub(in crate::ui::window) fn action_redo(hwnd: HWND) {
    apply_history_transition(hwnd, false);
}

pub(in crate::ui::window) fn action_configure_encryption(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let prep = with_state(|s| {
        (
            s.read_only,
            s.contacts_path.clone(),
            s.book.clone(),
            s.encryption_password.clone(),
        )
    });
    let Some((read_only, path, book, current_pw)) = prep else {
        return;
    };
    if read_only {
        notify_read_only_blocked();
        return;
    }

    let Some(action) = show_encryption_settings_dialog(hwnd, current_pw.as_ref()) else {
        restore_list_focus();
        return;
    };

    let (save_res, new_pw, done_msg) = match action {
        EncryptionAction::Enable(pw) => (
            save_contacts_with_password(&path, &book, Some(&pw), true),
            Some(pw),
            "パスワードによるデータの暗号化を有効にしました。",
        ),
        EncryptionAction::Change(pw) => (
            save_contacts_with_password(&path, &book, Some(&pw), true),
            Some(pw),
            "暗号化パスワードを変更しました。",
        ),
        EncryptionAction::Disable => (
            save_contacts_with_password(&path, &book, None, false),
            None,
            "パスワードによる暗号化を解除し、平文保存へ戻しました。",
        ),
    };

    match save_res {
        Ok(()) => {
            let _ = with_state_mut(|s| {
                s.encryption_password = new_pw;
                s.status_message = done_msg.to_string();
            });
            update_main_title();
            refresh_status_only(Some(done_msg), true);
        }
        Err(StorageError::BackupPurgeFailed(err_detail)) => {
            // ディスク上の contacts.json は新パスワードで更新済みのため、メモリ状態も必ず同期する
            let _ = with_state_mut(|s| {
                s.encryption_password = new_pw;
                s.status_message = done_msg.to_string();
            });
            update_main_title();
            refresh_status_only(Some(done_msg), true);
            show_warning(
                hwnd,
                "バックアップ削除の警告",
                &format!(
                    "{done_msg}\r\n\r\nただし、旧バックアップファイル（{CONTACTS_BAK_NAME}）の自動削除に失敗しました。\r\nセキュリティ保護のため、エクスプローラー等から手動で削除してください。\r\n詳細: {err_detail}"
                ),
            );
        }
        Err(e) => {
            show_error(
                hwnd,
                "暗号化設定エラー",
                &format!("暗号化設定を保存できませんでした:\r\n{e}"),
            );
        }
    }
    restore_list_focus();
}
