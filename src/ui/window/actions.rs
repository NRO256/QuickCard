//! メイン画面ユーザーアクション（CRUD・一括操作・カテゴリー管理・各種出力・QR・設定保存）。

use std::ptr::null;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use quickcard::config::save_config;
use quickcard::direct_action::{build_google_maps_url, build_mailto_url};
use quickcard::export::csv::{default_csv_filename, format_contacts_csv, write_csv_file};
use quickcard::export::vcard::{
    VCardOptions, default_vcard_filename, format_contacts_vcard, write_vcard_file,
};
use quickcard::filter::{
    ALL_CATEGORIES_ID, all_contacts_sorted, checked_contacts_sorted, count_hidden_checked,
};
use quickcard::import::vcard::{analyze_duplicates, parse_vcard_file};
use quickcard::model::{
    Contact, MissingFieldFilter, QrEccLevel, SortKey, SortOrder, UNCATEGORIZED_ID, new_uuid_v4,
    now_iso8601_local, today_yyyymmdd_local,
};
use quickcard::storage::save_contacts;

use super::view::{
    focused_contact_clone, focused_list_row, refresh_category_combo, refresh_list_and_status,
    refresh_status_only, restore_list_focus, set_listview_row_checked,
};
use crate::ui::dialogs::about::show_about_dialog;
use crate::ui::dialogs::category::{show_bulk_move_dialog, show_category_manager_dialog};
use crate::ui::dialogs::contact::show_contact_dialog;
use crate::ui::dialogs::export_vcard::{VCardExportTarget, show_vcard_target_dialog};
use crate::ui::dialogs::import_vcard::{VCardImportSummary, show_vcard_import_dialog};
use crate::ui::dialogs::mailing_list::show_mailing_list_dialog;
use crate::ui::dialogs::qr_dialog::show_qr_dialog;
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{
    confirm_yes_no_default_no, open_file_dialog, save_file_dialog, show_error, show_info, with_wide,
};
use crate::ui::listview::RepopulatingGuard;
use crate::ui::state::*;
use crate::ui::uia;

fn notify_read_only_blocked() {
    refresh_status_only(Some("読み取り専用モードのため編集できません。"), true);
}

/// 変更後の候補 `AddressBook` を先に `contacts.json` へ原子的保存し、
/// 成功した場合のみメモリ上の状態へ確定し、変更前状態を Undo 履歴へ積む。
fn try_commit_book_change(
    hwnd: HWND,
    history_label: &str,
    mutate: impl FnOnce(&mut quickcard::model::AddressBook),
) -> bool {
    let prep = with_state(|s| {
        if s.read_only {
            return None;
        }
        Some((s.contacts_path.clone(), s.book.clone()))
    })
    .flatten();
    let Some((path, mut candidate)) = prep else {
        return false;
    };
    let before = candidate.clone();
    mutate(&mut candidate);
    match save_contacts(&path, &candidate) {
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
        ))
    });
    let Some(prep) = prep else {
        return;
    };
    let (path, label, restored_book) = match prep {
        Ok(v) => v,
        Err(msg) => {
            refresh_status_only(Some(msg), true);
            return;
        }
    };

    if let Err(e) = save_contacts(&path, &restored_book) {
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
    uia::announce(hwnd, &msg);
}

pub(super) fn action_undo(hwnd: HWND) {
    apply_history_transition(hwnd, true);
}

pub(super) fn action_redo(hwnd: HWND) {
    apply_history_transition(hwnd, false);
}

pub(super) fn action_send_mail(hwnd: HWND) {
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
    action_open_url(hwnd, &url);
    let msg = format!(
        "「{}」宛のメール作成画面を開きました。",
        contact.display_name()
    );
    refresh_status_only(Some(&msg), true);
}

pub(super) fn action_open_map(hwnd: HWND) {
    let Some(contact) = focused_contact_clone() else {
        refresh_status_only(Some("住所を開く連絡先を選択してください。"), true);
        return;
    };
    let Some(url) = build_google_maps_url(&contact) else {
        refresh_status_only(Some("選択中の連絡先に住所が登録されていません。"), true);
        return;
    };
    action_open_url(hwnd, &url);
    let msg = format!(
        "「{}」の住所を Google マップで開きました。",
        contact.display_name()
    );
    refresh_status_only(Some(&msg), true);
}

fn persist_config_if_writable() {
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

pub(super) fn action_new_contact(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let prep = with_state(|s| {
        (
            s.read_only,
            s.book.categories.clone(),
            s.current_category_id.clone(),
        )
    });
    let Some((read_only, cats, cur_cat)) = prep else {
        return;
    };
    if read_only {
        notify_read_only_blocked();
        return;
    }
    let result = show_contact_dialog(hwnd, &cats, &cur_cat, None);
    if let Some(valid) = result {
        let now = now_iso8601_local();
        let new_id = new_uuid_v4();
        let target_cat = valid.category_id.clone();
        let contact = Contact {
            id: new_id.clone(),
            category_id: valid.category_id,
            last_name: valid.last_name,
            first_name: valid.first_name,
            last_name_kana: valid.last_name_kana,
            first_name_kana: valid.first_name_kana,
            email: valid.email,
            phone: valid.phone,
            postal_code: valid.postal_code,
            prefecture: valid.prefecture,
            city: valid.city,
            street: valid.street,
            building: valid.building,
            created_at: now.clone(),
            updated_at: now,
        };
        let name_for_msg = contact.display_name();
        if try_commit_book_change(hwnd, "連絡先の登録", |book| {
            book.contacts.push(contact);
        }) {
            let hidden_by_cat = cur_cat != ALL_CATEGORIES_ID && cur_cat != target_cat;
            let msg = if hidden_by_cat {
                format!(
                    "「{name_for_msg}」を登録しました（現在表示中のカテゴリー外のため一覧には表示されません）。"
                )
            } else {
                format!("「{name_for_msg}」を登録しました。")
            };
            let _ = with_state_mut(|s| s.status_message = msg.clone());
            refresh_list_and_status(Some(&new_id), false);
            uia::announce(hwnd, &msg);
        }
    }
    restore_list_focus();
}

pub(super) fn action_edit_contact(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let ro = with_state(|s| s.read_only).unwrap_or(true);
    if ro {
        notify_read_only_blocked();
        return;
    }
    let Some(existing) = focused_contact_clone() else {
        refresh_status_only(Some("編集する連絡先を選択してください。"), true);
        return;
    };
    let (cats, cur_cat) =
        with_state(|s| (s.book.categories.clone(), s.current_category_id.clone()))
            .unwrap_or_default();
    let result = show_contact_dialog(hwnd, &cats, &existing.category_id, Some(&existing));
    if let Some(valid) = result {
        let target_id = existing.id.clone();
        let target_cat = valid.category_id.clone();
        let now = now_iso8601_local();
        let mut display = String::new();
        if try_commit_book_change(hwnd, "連絡先の編集", |book| {
            if let Some(c) = book.contacts.iter_mut().find(|c| c.id == target_id) {
                c.category_id = valid.category_id;
                c.last_name = valid.last_name;
                c.first_name = valid.first_name;
                c.last_name_kana = valid.last_name_kana;
                c.first_name_kana = valid.first_name_kana;
                c.email = valid.email;
                c.phone = valid.phone;
                c.postal_code = valid.postal_code;
                c.prefecture = valid.prefecture;
                c.city = valid.city;
                c.street = valid.street;
                c.building = valid.building;
                c.updated_at = now;
                display = c.display_name();
            }
        }) {
            let hidden_by_cat = cur_cat != ALL_CATEGORIES_ID && cur_cat != target_cat;
            let msg = if hidden_by_cat {
                format!("「{display}」を更新しました（現在表示中のカテゴリー外へ移動しました）。")
            } else {
                format!("「{display}」を更新しました。")
            };
            let _ = with_state_mut(|s| s.status_message = msg.clone());
            refresh_list_and_status(Some(&target_id), false);
            uia::announce(hwnd, &msg);
        }
    }
    restore_list_focus();
}

pub(super) fn action_delete_contact(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let ro = with_state(|s| s.read_only).unwrap_or(true);
    if ro {
        notify_read_only_blocked();
        return;
    }
    let Some(hwnd_list) = with_ui(|u| u.hwnd_list) else {
        return;
    };
    let Some(row) = focused_list_row(hwnd_list) else {
        refresh_status_only(Some("削除する連絡先がありません。"), true);
        return;
    };
    let prep = with_state(|s| {
        let &idx = s.visible_indices.get(row)?;
        let target = s.book.contacts.get(idx)?.clone();
        // 削除後は隣接行（次行、末尾削除時は前行）へフォーカスを復帰させる
        let neighbor_id = s
            .visible_indices
            .get(row + 1)
            .or_else(|| row.checked_sub(1).and_then(|p| s.visible_indices.get(p)))
            .and_then(|&nidx| s.book.contacts.get(nidx))
            .map(|c| c.id.clone());
        Some((target, neighbor_id))
    })
    .flatten();
    let Some((target, neighbor_id)) = prep else {
        refresh_status_only(Some("削除する連絡先がありません。"), true);
        return;
    };
    let name = target.display_name();
    let msg = format!("連絡先「{name}」を削除しますか？\r\nこの操作は元に戻せません。");
    if !confirm_yes_no_default_no(hwnd, "削除の確認", &msg) {
        restore_list_focus();
        return;
    }
    if try_commit_book_change(hwnd, "連絡先の削除", |book| {
        book.contacts.retain(|c| c.id != target.id);
    }) {
        let done_msg = format!("「{name}」を削除しました。");
        let _ = with_state_mut(|s| {
            s.checked_ids.remove(&target.id);
            s.status_message = done_msg.clone();
        });
        refresh_list_and_status(neighbor_id.as_deref(), false);
        uia::announce(hwnd, &done_msg);
    }
    restore_list_focus();
}

pub(super) fn action_bulk_delete(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let prep = with_state(|s| {
        let selected = checked_contacts_sorted(
            &s.book,
            &s.checked_ids,
            s.config.view.sort_key,
            s.config.view.sort_order,
        );
        let hidden = count_hidden_checked(&s.book, &s.visible_indices, &s.checked_ids);
        let names: Vec<String> = selected.iter().take(5).map(|c| c.display_name()).collect();
        let ids: std::collections::HashSet<String> = s.checked_ids.clone();
        (s.read_only, selected.len(), hidden, names, ids)
    });
    let Some((read_only, total, hidden, names, ids_to_delete)) = prep else {
        return;
    };
    if read_only {
        notify_read_only_blocked();
        return;
    }
    if total == 0 {
        show_info(
            hwnd,
            "一括削除",
            "チェック済みの連絡先がありません。削除する項目をチェックしてください。",
        );
        restore_list_focus();
        return;
    }
    let mut body = format!("チェック済みの {total} 件の連絡先を削除しますか？");
    if hidden > 0 {
        body.push_str(&format!(
            "\r\n※表示外のチェック済み項目が {hidden} 件含まれます。"
        ));
    }
    body.push_str("\r\n\r\n対象（先頭最大 5 件）:\r\n・");
    body.push_str(&names.join("\r\n・"));
    if total > 5 {
        body.push_str(&format!("\r\n...ほか {} 件", total - 5));
    }
    if !confirm_yes_no_default_no(hwnd, "一括削除の確認", &body) {
        restore_list_focus();
        return;
    }
    if try_commit_book_change(hwnd, "一括削除", |book| {
        book.contacts.retain(|c| !ids_to_delete.contains(&c.id));
    }) {
        let done_msg = format!("{total} 件の連絡先を削除しました。");
        let _ = with_state_mut(|s| {
            s.checked_ids.clear();
            s.status_message = done_msg.clone();
        });
        refresh_list_and_status(None, false);
        uia::announce(hwnd, &done_msg);
    }
    restore_list_focus();
}

pub(super) fn action_manage_categories(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let prep = with_state(|s| {
        (
            s.read_only,
            s.book.categories.clone(),
            s.book.contacts.clone(),
        )
    });
    let Some((read_only, cats, contacts)) = prep else {
        return;
    };
    if read_only {
        notify_read_only_blocked();
        return;
    }
    if let Some(new_cats) = show_category_manager_dialog(hwnd, &cats, &contacts)
        && try_commit_book_change(hwnd, "カテゴリー管理", |book| {
            book.categories = new_cats;
            book.normalize_integrity();
        })
    {
        let category_reset = with_state_mut(|s| {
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
            s.status_message = "カテゴリーを更新しました。".to_string();
            reset
        })
        .unwrap_or(false);
        if category_reset {
            persist_config_if_writable();
        }
        refresh_category_combo();
        refresh_list_and_status(None, false);
        uia::announce(hwnd, "カテゴリーを更新しました。");
    }
    restore_list_focus();
}

pub(super) fn action_bulk_move_category(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let prep = with_state(|s| {
        let total = s
            .book
            .contacts
            .iter()
            .filter(|c| s.checked_ids.contains(&c.id))
            .count();
        let hidden = count_hidden_checked(&s.book, &s.visible_indices, &s.checked_ids);
        (
            s.read_only,
            s.book.categories.clone(),
            total,
            hidden,
            s.checked_ids.clone(),
        )
    });
    let Some((read_only, cats, total, hidden, ids_to_move)) = prep else {
        return;
    };
    if read_only {
        notify_read_only_blocked();
        return;
    }
    if total == 0 {
        show_info(
            hwnd,
            "カテゴリーの一括変更",
            "チェック済みの連絡先がありません。変更する項目をチェックしてください。",
        );
        restore_list_focus();
        return;
    }
    if let Some(dest_id) = show_bulk_move_dialog(hwnd, &cats, total, hidden) {
        let now = now_iso8601_local();
        if try_commit_book_change(hwnd, "カテゴリーの一括変更", |book| {
            for c in &mut book.contacts {
                if ids_to_move.contains(&c.id) {
                    c.category_id = dest_id.clone();
                    c.updated_at = now.clone();
                }
            }
        }) {
            let msg = with_state_mut(|s| {
                let dest_name = s.book.category_name(&dest_id).to_string();
                let m = format!("{total} 件のカテゴリーを「{dest_name}」へ変更しました。");
                s.status_message = m.clone();
                m
            })
            .unwrap_or_default();
            refresh_list_and_status(None, false);
            uia::announce(hwnd, &msg);
        }
    }
    restore_list_focus();
}

pub(super) fn action_check_all_visible() {
    let (visible_len, added) = with_state_mut(|s| {
        let mut count = 0usize;
        for &idx in &s.visible_indices {
            if s.checked_ids.insert(s.book.contacts[idx].id.clone()) {
                count += 1;
            }
        }
        (s.visible_indices.len(), count)
    })
    .unwrap_or((0, 0));
    if visible_len == 0 {
        refresh_status_only(Some("チェック対象の連絡先がありません。"), true);
        return;
    }
    if let Some(hwnd_list) = with_ui(|u| u.hwnd_list) {
        let _guard = RepopulatingGuard::enter();
        let n = unsafe { SendMessageW(hwnd_list, LVM_GETITEMCOUNT, 0, 0) } as usize;
        for i in 0..n {
            set_listview_row_checked(hwnd_list, i, true);
        }
    }
    let msg = if added == 0 {
        "表示中の連絡先はすでにすべてチェック済みです。".to_string()
    } else {
        format!("表示中の連絡先をチェックしました（新規 {added} 件）。")
    };
    refresh_status_only(Some(&msg), true);
}

pub(super) fn action_uncheck_all() {
    let removed = with_state_mut(|s| {
        let n = s.checked_ids.len();
        s.checked_ids.clear();
        n
    })
    .unwrap_or(0);
    if let Some(hwnd_list) = with_ui(|u| u.hwnd_list) {
        let _guard = RepopulatingGuard::enter();
        let n = unsafe { SendMessageW(hwnd_list, LVM_GETITEMCOUNT, 0, 0) } as usize;
        for i in 0..n {
            set_listview_row_checked(hwnd_list, i, false);
        }
    }
    let msg = format!("すべてのチェックを解除しました（{removed} 件）。");
    refresh_status_only(Some(&msg), true);
}

pub(super) fn action_import_vcard(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let ro = with_state(|s| s.read_only).unwrap_or(true);
    if ro {
        notify_read_only_blocked();
        return;
    }

    let Some(path) = open_file_dialog(
        hwnd,
        "vCard インポート",
        &[
            ("vCard ファイル (*.vcf)", "*.vcf"),
            ("すべてのファイル (*.*)", "*.*"),
        ],
    ) else {
        restore_list_focus();
        return;
    };

    let report = match parse_vcard_file(&path) {
        Ok(r) => r,
        Err(e) => {
            show_error(hwnd, "インポートエラー", &e.to_string());
            restore_list_focus();
            return;
        }
    };

    if report.entries.is_empty() {
        let msg = if report.total_cards == 0 {
            "選択されたファイルから vCard データ（BEGIN:VCARD）が見つかりませんでした。".to_string()
        } else {
            format!(
                "読み込み可能な連絡先がありませんでした（氏名・組織名が未入力のレコード {} 件をスキップ）。",
                report.skipped_empty_name
            )
        };
        show_info(hwnd, "vCard インポート", &msg);
        restore_list_focus();
        return;
    }

    let prep = with_state(|s| {
        let dup = analyze_duplicates(&s.book.contacts, &report.entries);
        (
            s.book.categories.clone(),
            s.current_category_id.clone(),
            dup,
        )
    });
    let Some((cats, cur_cat, dup)) = prep else {
        restore_list_focus();
        return;
    };

    let default_cat = if cur_cat == ALL_CATEGORIES_ID {
        UNCATEGORIZED_ID
    } else {
        cur_cat.as_str()
    };
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let summary = VCardImportSummary {
        file_name,
        valid_count: report.entries.len(),
        duplicate_count: dup.duplicate_count,
        skipped_empty_name: report.skipped_empty_name,
        invalid_email_cleared: report.invalid_email_cleared,
    };

    let Some(choice) = show_vcard_import_dialog(hwnd, &summary, &cats, default_cat) else {
        restore_list_focus();
        return;
    };

    let now = now_iso8601_local();
    let mut to_add: Vec<Contact> = Vec::new();
    let mut skipped_dup = 0usize;
    for (draft, is_dup) in report.entries.into_iter().zip(dup.is_duplicate) {
        if choice.skip_duplicates && is_dup {
            skipped_dup += 1;
            continue;
        }
        to_add.push(draft.into_contact(&choice.category_id, &now));
    }

    if to_add.is_empty() {
        let msg = format!(
            "すべての連絡先（{skipped_dup} 件）が既存データと重複しているため、新規登録はありませんでした。"
        );
        refresh_status_only(Some(&msg), true);
        restore_list_focus();
        return;
    }

    let added_count = to_add.len();
    let first_id = to_add.first().map(|c| c.id.clone());
    let target_cat = choice.category_id.clone();

    if try_commit_book_change(hwnd, "vCard インポート", |book| {
        book.contacts.extend(to_add);
    }) {
        let hidden_by_cat = cur_cat != ALL_CATEGORIES_ID && cur_cat != target_cat;
        let msg = format_import_result_message(added_count, skipped_dup, hidden_by_cat);
        let _ = with_state_mut(|s| s.status_message = msg.clone());
        refresh_list_and_status(first_id.as_deref(), false);
        uia::announce(hwnd, &msg);
    }
    restore_list_focus();
}

fn format_import_result_message(
    added_count: usize,
    skipped_dup: usize,
    hidden_by_cat: bool,
) -> String {
    let mut msg = if skipped_dup > 0 {
        format!(
            "vCard から {added_count} 件をインポートしました（重複スキップ {skipped_dup} 件）。"
        )
    } else {
        format!("vCard から {added_count} 件をインポートしました。")
    };
    if hidden_by_cat {
        msg.push_str("（現在表示中のカテゴリー外のため一覧には表示されません）");
    }
    msg
}

pub(super) fn action_export_vcard(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let focused = focused_contact_clone();
    let prep = with_state(|s| {
        let checked = checked_contacts_sorted(
            &s.book,
            &s.checked_ids,
            s.config.view.sort_key,
            s.config.view.sort_order,
        )
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
        let hidden = count_hidden_checked(&s.book, &s.visible_indices, &s.checked_ids);
        (checked, hidden)
    });
    let Some((checked_vec, hidden)) = prep else {
        return;
    };

    let targets: Vec<Contact> = if !checked_vec.is_empty() {
        let fname = focused.as_ref().map(|c| c.display_name());
        match show_vcard_target_dialog(hwnd, checked_vec.len(), hidden, fname.as_deref()) {
            Some(VCardExportTarget::CheckedAll) => checked_vec,
            Some(VCardExportTarget::FocusedOne) => {
                if let Some(c) = focused {
                    vec![c]
                } else {
                    restore_list_focus();
                    return;
                }
            }
            None => {
                restore_list_focus();
                return;
            }
        }
    } else if let Some(c) = focused {
        vec![c]
    } else {
        refresh_status_only(Some("エクスポートする連絡先がありません。"), true);
        return;
    };

    let refs: Vec<&Contact> = targets.iter().collect();
    let def_name = default_vcard_filename(&refs, &today_yyyymmdd_local());
    let Some(path) = save_file_dialog(
        hwnd,
        "vCard 3.0 エクスポート",
        &[
            ("vCard ファイル (*.vcf)", "*.vcf"),
            ("すべてのファイル (*.*)", "*.*"),
        ],
        "vcf",
        &def_name,
    ) else {
        restore_list_focus();
        return;
    };
    let content = format_contacts_vcard(&refs, VCardOptions::default());
    match write_vcard_file(&path, &content) {
        Ok(()) => {
            let msg = format!("vCard（{} 件）をエクスポートしました。", refs.len());
            refresh_status_only(Some(&msg), true);
        }
        Err(e) => {
            show_error(
                hwnd,
                "エクスポートエラー",
                &format!("ファイルを書き出せませんでした:\r\n{e}"),
            );
        }
    }
    restore_list_focus();
}

pub(super) fn action_export_mailing_list(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let prep = with_state(|s| {
        let checked = checked_contacts_sorted(
            &s.book,
            &s.checked_ids,
            s.config.view.sort_key,
            s.config.view.sort_order,
        )
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
        let hidden = count_hidden_checked(&s.book, &s.visible_indices, &s.checked_ids);
        (
            checked,
            hidden,
            s.config.mailing_list.format,
            s.config.mailing_list.utf8_bom,
        )
    });
    let Some((checked_vec, hidden, fmt, bom)) = prep else {
        return;
    };
    if checked_vec.is_empty() {
        show_error(
            hwnd,
            "メーリングリスト出力",
            "チェック済みの連絡先が 0 件です。出力する相手をチェックしてください。",
        );
        restore_list_focus();
        return;
    }
    let refs: Vec<&Contact> = checked_vec.iter().collect();
    let res = show_mailing_list_dialog(hwnd, refs, hidden, fmt, bom);
    let changed = res.format != fmt || res.utf8_bom != bom;
    let _ = with_state_mut(|s| {
        s.config.mailing_list.format = res.format;
        s.config.mailing_list.utf8_bom = res.utf8_bom;
    });
    if changed {
        persist_config_if_writable();
    }
    if let Some(msg) = res.status_message {
        refresh_status_only(Some(&msg), true);
    }
    restore_list_focus();
}

pub(super) fn action_export_csv(hwnd: HWND) {
    let Some(_mg) = ModalGuard::try_enter() else {
        return;
    };
    let prep = with_state(|s| {
        (
            s.book.clone(),
            s.config.view.sort_key,
            s.config.view.sort_order,
        )
    });
    let Some((book, sort_key, sort_order)) = prep else {
        return;
    };
    if book.contacts.is_empty() {
        refresh_status_only(Some("エクスポートする連絡先がありません。"), true);
        restore_list_focus();
        return;
    }

    let sorted = all_contacts_sorted(&book, sort_key, sort_order);
    let def_name = default_csv_filename(&today_yyyymmdd_local());
    let Some(path) = save_file_dialog(
        hwnd,
        "全件カンマ区切りエクスポート",
        &[
            ("テキストファイル (*.txt)", "*.txt"),
            ("CSV ファイル (*.csv)", "*.csv"),
            ("すべてのファイル (*.*)", "*.*"),
        ],
        "txt",
        &def_name,
    ) else {
        restore_list_focus();
        return;
    };

    let content = format_contacts_csv(&book, &sorted);
    match write_csv_file(&path, &content) {
        Ok(()) => {
            let msg = format!(
                "全件カンマ区切り（{} 件）をエクスポートしました。",
                sorted.len()
            );
            refresh_status_only(Some(&msg), true);
        }
        Err(e) => {
            show_error(
                hwnd,
                "エクスポートエラー",
                &format!("ファイルを書き出せませんでした:\r\n{e}"),
            );
        }
    }
    restore_list_focus();
}

pub(super) fn action_set_missing_filter(filter: MissingFieldFilter) {
    let preserve = focused_contact_clone().map(|c| c.id);
    let _ = with_state_mut(|s| {
        s.missing_filter = filter;
    });
    refresh_list_and_status(preserve.as_deref(), true);
}

pub(super) fn action_show_qr(hwnd: HWND) {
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

pub(super) fn action_set_sort(key: SortKey, order: SortOrder) {
    let preserve = focused_contact_clone().map(|c| c.id);
    let msg = format!("{}で並び替えました。", sort_order_label(key, order));
    let _ = with_state_mut(|s| {
        s.config.view.sort_key = key;
        s.config.view.sort_order = order;
        s.status_message = msg.clone();
    });
    refresh_list_and_status(preserve.as_deref(), false);
    if let Some(hwnd_main) = with_ui(|u| u.hwnd_main) {
        uia::announce(hwnd_main, &msg);
    }
}

pub(super) fn action_open_url(hwnd: HWND, url: &str) {
    with_wide("open", |op| {
        with_wide(url, |u| unsafe {
            ShellExecuteW(hwnd, op, u, null(), null(), SW_SHOWNORMAL);
        });
    });
}

pub(super) fn action_about(hwnd: HWND) {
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
    fn test_format_import_result_message_variants() {
        assert_eq!(
            format_import_result_message(3, 0, false),
            "vCard から 3 件をインポートしました。"
        );
        assert_eq!(
            format_import_result_message(2, 1, false),
            "vCard から 2 件をインポートしました（重複スキップ 1 件）。"
        );
        let hidden = format_import_result_message(1, 0, true);
        assert!(hidden.contains("1 件をインポートしました"));
        assert!(hidden.contains("現在表示中のカテゴリー外"));
    }
}
