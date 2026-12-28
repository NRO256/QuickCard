//! 連絡先 CRUD・一括操作・カテゴリー管理・チェック操作アクション。

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use quickcard::filter::{ALL_CATEGORIES_ID, checked_contacts_sorted, count_hidden_checked};
use quickcard::model::{
    BulkCategoryMode, Contact, compute_bulk_next_categories, new_uuid_v4, now_iso8601_local,
};
use quickcard::validation::RawContactInput;

use super::{notify_read_only_blocked, persist_config_if_writable, try_commit_book_change};
use crate::ui::dialogs::category::{show_bulk_move_dialog, show_category_manager_dialog};
use crate::ui::dialogs::contact::{
    ContactInitialFocus, show_contact_dialog, show_contact_dialog_with_draft,
};
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{confirm_yes_no_default_no, show_info};
use crate::ui::listview::RepopulatingGuard;
use crate::ui::state::*;
use crate::ui::uia;
use crate::ui::window::view::{
    focused_contact_clone, focused_list_row, refresh_category_combo, refresh_list_and_status,
    refresh_status_only, restore_list_focus, set_listview_row_checked,
};

pub(in crate::ui::window) fn action_new_contact(hwnd: HWND) {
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
        let normalized_cats =
            with_state(|s| s.book.normalize_contact_categories(&valid.category_ids))
                .unwrap_or_else(|| valid.category_ids.clone());
        let contact = Contact::from_validated(new_id.clone(), normalized_cats.clone(), valid, now);
        let name_for_msg = contact.display_name();
        if try_commit_book_change(hwnd, "連絡先の登録", |book| {
            book.contacts.push(contact);
        }) {
            let hidden_by_cat =
                cur_cat != ALL_CATEGORIES_ID && !normalized_cats.iter().any(|id| id == &cur_cat);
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

pub(in crate::ui::window) fn build_duplicate_draft(source: &Contact) -> RawContactInput {
    RawContactInput {
        category_ids: source.category_ids.clone(),
        last_name: source.last_name.clone(),
        first_name: String::new(),
        last_name_kana: source.last_name_kana.clone(),
        first_name_kana: String::new(),
        email: String::new(),
        phone: source.phone.clone(),
        postal_code: source.postal_code.clone(),
        prefecture: source.prefecture.clone(),
        city: source.city.clone(),
        street: source.street.clone(),
        building: source.building.clone(),
        memo: String::new(),
    }
}

pub(in crate::ui::window) fn action_duplicate_contact(hwnd: HWND) {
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
    let Some(source) = focused_contact_clone() else {
        refresh_status_only(Some("複製する連絡先を選択してください。"), true);
        return;
    };
    let draft = build_duplicate_draft(&source);
    let result =
        show_contact_dialog_with_draft(hwnd, &cats, draft, false, ContactInitialFocus::FirstName);
    if let Some(valid) = result {
        let now = now_iso8601_local();
        let new_id = new_uuid_v4();
        let normalized_cats =
            with_state(|s| s.book.normalize_contact_categories(&valid.category_ids))
                .unwrap_or_else(|| valid.category_ids.clone());
        let contact = Contact::from_validated(new_id.clone(), normalized_cats.clone(), valid, now);
        let name_for_msg = contact.display_name();
        if try_commit_book_change(hwnd, "連絡先の複製登録", |book| {
            book.contacts.push(contact);
        }) {
            let hidden_by_cat =
                cur_cat != ALL_CATEGORIES_ID && !normalized_cats.iter().any(|id| id == &cur_cat);
            let msg = if hidden_by_cat {
                format!(
                    "「{name_for_msg}」を複製して登録しました（現在表示中のカテゴリー外のため一覧には表示されません）。"
                )
            } else {
                format!("「{name_for_msg}」を複製して登録しました。")
            };
            let _ = with_state_mut(|s| s.status_message = msg.clone());
            refresh_list_and_status(Some(&new_id), false);
            uia::announce(hwnd, &msg);
        }
    }
    restore_list_focus();
}

pub(in crate::ui::window) fn action_edit_contact(hwnd: HWND) {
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
    let result = show_contact_dialog(hwnd, &cats, &cur_cat, Some(&existing));
    if let Some(valid) = result {
        let normalized_cats =
            with_state(|s| s.book.normalize_contact_categories(&valid.category_ids))
                .unwrap_or_else(|| valid.category_ids.clone());
        let existing_norm =
            with_state(|s| s.book.normalize_contact_categories(&existing.category_ids))
                .unwrap_or_else(|| existing.category_ids.clone());
        if valid.matches_fields(&existing, &existing_norm, &normalized_cats) {
            refresh_status_only(Some("変更はありませんでした。"), true);
            restore_list_focus();
            return;
        }
        let target_id = existing.id.clone();
        let now = now_iso8601_local();
        let mut display = String::new();
        if try_commit_book_change(hwnd, "連絡先の編集", |book| {
            if let Some(c) = book.contacts.iter_mut().find(|c| c.id == target_id) {
                c.apply_validated(normalized_cats.clone(), valid, now);
                display = c.display_name();
            }
        }) {
            let hidden_by_cat =
                cur_cat != ALL_CATEGORIES_ID && !normalized_cats.iter().any(|id| id == &cur_cat);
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

pub(in crate::ui::window) fn action_delete_contact(hwnd: HWND) {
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
    let msg = format!(
        "連絡先「{name}」を削除しますか？\r\n（削除後も「編集 → 元に戻す」で復元できます）"
    );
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

pub(in crate::ui::window) fn action_bulk_delete(hwnd: HWND) {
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

pub(in crate::ui::window) fn action_manage_categories(hwnd: HWND) {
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

pub(in crate::ui::window) fn action_bulk_move_category(hwnd: HWND) {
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
    if let Some(action) = show_bulk_move_dialog(hwnd, &cats, total, hidden) {
        let dest_id = action.category_id;
        let mode = action.mode;
        let preview = with_state(|s| {
            let dest_name = s.book.category_name(&dest_id).to_string();
            let mut changed_count = 0usize;
            for c in s
                .book
                .contacts
                .iter()
                .filter(|c| ids_to_move.contains(&c.id))
            {
                let next = compute_bulk_next_categories(&s.book, &c.category_ids, mode, &dest_id);
                if next != c.category_ids {
                    changed_count += 1;
                }
            }
            (changed_count, dest_name)
        });
        let Some((changed_count, dest_name)) = preview else {
            restore_list_focus();
            return;
        };
        if changed_count == 0 {
            let msg = match mode {
                BulkCategoryMode::Add => {
                    format!("チェック済みの連絡先はすでに「{dest_name}」に所属しています。")
                }
                BulkCategoryMode::Remove => {
                    format!("チェック済みの連絡先に「{dest_name}」に所属する項目はありません。")
                }
                BulkCategoryMode::Replace => {
                    format!("チェック済みの連絡先はすでに「{dest_name}」のみに所属しています。")
                }
            };
            refresh_status_only(Some(&msg), true);
            restore_list_focus();
            return;
        }
        let now = now_iso8601_local();
        let mut actual_changed = 0usize;
        if try_commit_book_change(hwnd, "カテゴリーの一括変更", |book| {
            let next_map: Vec<(usize, Vec<String>)> = book
                .contacts
                .iter()
                .enumerate()
                .filter(|(_, c)| ids_to_move.contains(&c.id))
                .filter_map(|(i, c)| {
                    let next = compute_bulk_next_categories(book, &c.category_ids, mode, &dest_id);
                    if next != c.category_ids {
                        Some((i, next))
                    } else {
                        None
                    }
                })
                .collect();
            actual_changed = next_map.len();
            for (i, next) in next_map {
                book.contacts[i].category_ids = next;
                book.contacts[i].updated_at = now.clone();
            }
        }) {
            let msg = with_state_mut(|s| {
                let m = match mode {
                    BulkCategoryMode::Add => {
                        format!("{actual_changed} 件の連絡先に「{dest_name}」を追加しました。")
                    }
                    BulkCategoryMode::Remove => {
                        format!("{actual_changed} 件の連絡先から「{dest_name}」を解除しました。")
                    }
                    BulkCategoryMode::Replace => {
                        format!("{actual_changed} 件のカテゴリーを「{dest_name}」へ置換しました。")
                    }
                };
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

pub(in crate::ui::window) fn action_check_all_visible() {
    let (visible_len, added) = with_state_mut(|s| {
        let mut count = 0usize;
        for &idx in &s.visible_indices {
            if let Some(contact) = s.book.contacts.get(idx)
                && s.checked_ids.insert(contact.id.clone())
            {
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

pub(in crate::ui::window) fn action_uncheck_all() {
    let removed = with_state_mut(|s| {
        let n = s.checked_ids.len();
        s.checked_ids.clear();
        n
    })
    .unwrap_or(0);
    if removed == 0 {
        refresh_status_only(Some("チェック済みの連絡先はありません。"), true);
        return;
    }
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

pub(crate) fn should_uncheck_on_select_all_click(
    visible_count: usize,
    visible_checked_count: usize,
    total_checked_count: usize,
) -> bool {
    (visible_count > 0 && visible_checked_count == visible_count)
        || (visible_count == 0 && total_checked_count > 0)
}

pub(in crate::ui::window) fn action_toggle_select_all() {
    let Some((visible_count, visible_checked_count, total_checked_count)) =
        crate::ui::window::view::select_all_counts()
    else {
        return;
    };
    if should_uncheck_on_select_all_click(visible_count, visible_checked_count, total_checked_count)
    {
        action_uncheck_all();
    } else {
        action_check_all_visible();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_uncheck_on_select_all_click() {
        // 未選択・一部選択・表示外のみチェック（表示あり） → 表示中を全選択（false）
        assert!(!should_uncheck_on_select_all_click(3, 0, 0));
        assert!(!should_uncheck_on_select_all_click(3, 1, 1));
        assert!(!should_uncheck_on_select_all_click(3, 0, 2));
        // 表示中すべて選択済み → 表示外含め全解除（true）
        assert!(should_uncheck_on_select_all_click(3, 3, 3));
        assert!(should_uncheck_on_select_all_click(3, 3, 5));
        // 表示 0 件・表示外チェックあり → 全解除（true）
        assert!(should_uncheck_on_select_all_click(0, 0, 2));
        // 表示 0 件・チェック 0 件 → false（通常は無効化されている）
        assert!(!should_uncheck_on_select_all_click(0, 0, 0));
    }

    #[test]
    fn test_build_duplicate_draft_preserves_shared_fields() {
        let src = Contact {
            id: "c1".into(),
            category_ids: vec!["work".into()],
            last_name: "山田".into(),
            first_name: "太郎".into(),
            last_name_kana: "ヤマダ".into(),
            first_name_kana: "タロウ".into(),
            email: "taro@example.com".into(),
            phone: "083-222-3333".into(),
            postal_code: "750-0001".into(),
            prefecture: "山口県".into(),
            city: "下関市".into(),
            street: "幸町1-2-3".into(),
            building: "ビル4F".into(),
            memo: "既存メモ".into(),
            ..Default::default()
        };
        let draft = build_duplicate_draft(&src);
        assert_eq!(draft.category_ids, vec!["work"]);
        assert_eq!(draft.last_name, "山田");
        assert_eq!(draft.last_name_kana, "ヤマダ");
        assert_eq!(draft.phone, "083-222-3333");
        assert_eq!(draft.postal_code, "750-0001");
        assert_eq!(draft.prefecture, "山口県");
        assert_eq!(draft.city, "下関市");
        assert_eq!(draft.street, "幸町1-2-3");
        assert_eq!(draft.building, "ビル4F");
        assert!(draft.first_name.is_empty());
        assert!(draft.first_name_kana.is_empty());
        assert!(draft.email.is_empty());
        assert!(draft.memo.is_empty());
    }
}
