//! メイン画面ユーザーアクション（CRUD・一括操作・カテゴリー管理・各種出力・QR・設定保存）。

use std::ptr::null;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use quickcard::config::save_config;
use quickcard::export::csv::{default_csv_filename, format_contacts_csv, write_csv_file};
use quickcard::export::vcard::{
    VCardOptions, default_vcard_filename, format_contacts_vcard, write_vcard_file,
};
use quickcard::filter::{
    ALL_CATEGORIES_ID, all_contacts_sorted, checked_contacts_sorted, count_hidden_checked,
};
use quickcard::model::{
    Contact, MissingFieldFilter, QrEccLevel, SortKey, SortOrder, new_uuid_v4, now_iso8601_local,
    today_yyyymmdd_local,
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
use crate::ui::dialogs::mailing_list::show_mailing_list_dialog;
use crate::ui::dialogs::qr_dialog::show_qr_dialog;
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{
    confirm_yes_no_default_no, save_file_dialog, show_error, show_info, with_wide,
};
use crate::ui::listview::RepopulatingGuard;
use crate::ui::state::*;
use crate::ui::uia;

fn notify_read_only_blocked() {
    refresh_status_only(Some("読み取り専用モードのため編集できません。"), true);
}

/// 変更後の候補 `AddressBook` を先に `contacts.json` へ原子的保存し、
/// 成功した場合のみメモリ上の状態へ確定する（保存失敗時のメモリ不整合・サイレント消失を防止）。
fn try_commit_book_change(
    hwnd: HWND,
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
    mutate(&mut candidate);
    match save_contacts(&path, &candidate) {
        Ok(()) => {
            let _ = with_state_mut(|s| {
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
        if try_commit_book_change(hwnd, |book| {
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
        if try_commit_book_change(hwnd, |book| {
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
    if try_commit_book_change(hwnd, |book| {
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
    if try_commit_book_change(hwnd, |book| {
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
        && try_commit_book_change(hwnd, |book| {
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
        if try_commit_book_change(hwnd, |book| {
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
}
