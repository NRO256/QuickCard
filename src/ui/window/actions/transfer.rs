//! 外部データ入出力アクション（vCard インポート・vCard エクスポート・メーリングリスト・全件 CSV）。

use windows_sys::Win32::Foundation::HWND;

use quickcard::export::csv::{default_csv_filename, format_contacts_csv, write_csv_file};
use quickcard::export::vcard::{
    VCardOptions, default_vcard_filename, format_contacts_vcard, write_vcard_file,
};
use quickcard::filter::{
    ALL_CATEGORIES_ID, all_contacts_sorted, checked_contacts_sorted, count_hidden_checked,
};
use quickcard::import::vcard::{analyze_duplicates, parse_vcard_file};
use quickcard::model::{Contact, UNCATEGORIZED_ID, now_iso8601_local, today_yyyymmdd_local};

use super::{notify_read_only_blocked, persist_config_if_writable, try_commit_book_change};
use crate::ui::dialogs::export_vcard::{VCardExportTarget, show_vcard_target_dialog};
use crate::ui::dialogs::import_vcard::{VCardImportSummary, show_vcard_import_dialog};
use crate::ui::dialogs::mailing_list::show_mailing_list_dialog;
use crate::ui::helpers::{open_file_dialog, save_file_dialog, show_error, show_info};
use crate::ui::state::*;
use crate::ui::uia;
use crate::ui::window::view::{
    focused_contact_clone, refresh_list_and_status, refresh_status_only, restore_list_focus,
};

pub(in crate::ui::window) fn action_import_vcard(hwnd: HWND) {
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

pub(in crate::ui::window) fn action_export_vcard(hwnd: HWND) {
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

pub(in crate::ui::window) fn action_export_mailing_list(hwnd: HWND) {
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

pub(in crate::ui::window) fn action_export_csv(hwnd: HWND) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
