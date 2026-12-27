//! メイン画面ビュー同期（タイトル・カテゴリーコンボ・リスト再構築・ステータスバー・フォーカス行）。

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::Controls::LVITEMW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use quickcard::config::COLUMN_COUNT;
use quickcard::filter::{
    ALL_CATEGORIES_ID, count_hidden_checked, filter_and_sort_indices_with_missing,
};
use quickcard::model::{Contact, MissingFieldFilter};

use super::menu::sync_menu_states;
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{set_window_text, with_wide};
use crate::ui::listview::{RepopulatingGuard, set_listview_empty_text, update_header_sort_arrows};
use crate::ui::state::*;
use crate::ui::theme::get_paint_theme;
use crate::ui::uia;

pub(super) fn empty_list_message(
    total_contacts: usize,
    has_search: bool,
    missing_filter: MissingFieldFilter,
) -> &'static str {
    if total_contacts == 0 {
        "連絡先が登録されていません。Ctrl+N または「ファイル → 新規登録」から追加できます。"
    } else if missing_filter != MissingFieldFilter::None && has_search {
        "検索条件と欠損値フィルタに一致する連絡先がありません。"
    } else if missing_filter != MissingFieldFilter::None {
        "選択中の欠損値フィルタに一致する連絡先がありません。"
    } else if has_search {
        "検索条件に一致する連絡先がありません。Esc で検索をクリアできます。"
    } else {
        "このカテゴリーには連絡先がありません。"
    }
}

/// 現在の `AppState` からステータスバー 4 区画を構築し、`s.status_parts` を更新する。
/// 戻り値は `(status_parts, count_text)`。
fn rebuild_status_parts(s: &mut AppState) -> ([String; 4], String) {
    let total_contacts = s.book.contacts.len();
    let visible_count = s.visible_indices.len();
    let hidden_checked = count_hidden_checked(&s.book, &s.visible_indices, &s.checked_ids);
    let total_checked = s
        .book
        .contacts
        .iter()
        .filter(|c| s.checked_ids.contains(&c.id))
        .count();
    let cat_name = if s.current_category_id == ALL_CATEGORIES_ID {
        "すべて".to_string()
    } else {
        s.book.category_name(&s.current_category_id).to_string()
    };
    let is_search = !s.search_query.trim().is_empty();
    let has_missing = s.missing_filter != MissingFieldFilter::None;
    let count_text = match (is_search, has_missing) {
        (true, true) => format!(
            "表示: {visible_count} 件（絞り込み中・{}・全 {total_contacts} 件）",
            s.missing_filter.label()
        ),
        (false, true) => format!(
            "表示: {visible_count} 件（{}・全 {total_contacts} 件）",
            s.missing_filter.label()
        ),
        (true, false) => {
            format!("表示: {visible_count} 件（絞り込み中・全 {total_contacts} 件）")
        }
        (false, false) => format!("表示: {visible_count} 件（全 {total_contacts} 件）"),
    };
    let checked_text = if hidden_checked > 0 {
        format!("チェック済み: {total_checked} 件（表示外 {hidden_checked} 件）")
    } else {
        format!("チェック済み: {total_checked} 件")
    };
    s.status_parts = [
        format!("カテゴリー: {cat_name}"),
        count_text.clone(),
        checked_text,
        s.status_message.clone(),
    ];
    (s.status_parts.clone(), count_text)
}

pub(super) fn format_main_title(read_only: bool, encrypted: bool) -> String {
    match (encrypted, read_only) {
        (true, true) => format!("{APP_NAME} [暗号化][読み取り専用]"),
        (true, false) => format!("{APP_NAME} [暗号化]"),
        (false, true) => format!("{APP_NAME} [読み取り専用]"),
        (false, false) => APP_NAME.to_string(),
    }
}

pub(super) fn update_main_title() {
    let info = with_state(|s| (s.read_only, s.encryption_password.is_some()));
    let hwnd = with_ui(|u| u.hwnd_main).unwrap_or(null_mut());
    if let Some((ro, enc)) = info
        && !hwnd.is_null()
    {
        let title = format_main_title(ro, enc);
        set_window_text(hwnd, &title);
    }
}

pub(super) fn refresh_category_combo() {
    let data = with_state(|s| {
        let items: Vec<(String, String)> = s
            .book
            .categories
            .iter()
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect();
        (items, s.current_category_id.clone())
    });
    let hwnd_combo = with_ui(|u| u.hwnd_cat_combo).unwrap_or(null_mut());
    let Some((items, current_id)) = data else {
        return;
    };
    if hwnd_combo.is_null() {
        return;
    }
    unsafe {
        SendMessageW(hwnd_combo, CB_RESETCONTENT, 0, 0);
        with_wide("すべて", |p| {
            SendMessageW(hwnd_combo, CB_ADDSTRING, 0, p as LPARAM);
        });
        let mut sel = 0usize;
        for (i, (id, name)) in items.iter().enumerate() {
            with_wide(name, |p| {
                SendMessageW(hwnd_combo, CB_ADDSTRING, 0, p as LPARAM);
            });
            if *id == current_id {
                sel = i + 1;
            }
        }
        SendMessageW(hwnd_combo, CB_SETCURSEL, sel, 0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectAllState {
    Unchecked,
    Checked,
    Indeterminate,
}

pub(super) fn compute_select_all_state(
    visible_count: usize,
    visible_checked_count: usize,
    total_checked_count: usize,
) -> (SelectAllState, bool) {
    if visible_count == 0 {
        if total_checked_count == 0 {
            (SelectAllState::Unchecked, false)
        } else {
            (SelectAllState::Indeterminate, true)
        }
    } else if visible_checked_count == visible_count {
        (SelectAllState::Checked, true)
    } else if visible_checked_count == 0 && total_checked_count == 0 {
        (SelectAllState::Unchecked, true)
    } else {
        (SelectAllState::Indeterminate, true)
    }
}

pub(super) fn select_all_counts() -> Option<(usize, usize, usize)> {
    with_state(|s| {
        let visible_count = s.visible_indices.len();
        let visible_checked_count = s
            .visible_indices
            .iter()
            .filter(|&&idx| {
                s.book
                    .contacts
                    .get(idx)
                    .is_some_and(|c| s.checked_ids.contains(&c.id))
            })
            .count();
        let total_checked_count = s
            .book
            .contacts
            .iter()
            .filter(|c| s.checked_ids.contains(&c.id))
            .count();
        (visible_count, visible_checked_count, total_checked_count)
    })
}

pub(super) fn sync_select_all_checkbox() {
    let counts = select_all_counts();
    let hwnd_chk = with_ui(|u| u.hwnd_select_all).unwrap_or(null_mut());
    let Some((visible_count, visible_checked_count, total_checked_count)) = counts else {
        return;
    };
    if hwnd_chk.is_null() {
        return;
    }
    let (state, enabled) =
        compute_select_all_state(visible_count, visible_checked_count, total_checked_count);
    let bst = match state {
        SelectAllState::Unchecked => BST_UNCHECKED,
        SelectAllState::Checked => BST_CHECKED,
        SelectAllState::Indeterminate => BST_INDETERMINATE,
    };
    unsafe {
        SendMessageW(hwnd_chk, BM_SETCHECK, bst, 0);
        if !enabled && GetFocus() == hwnd_chk {
            restore_list_focus();
        }
        EnableWindow(hwnd_chk, i32::from(enabled));
    }
}

pub(super) fn refresh_list_and_status(preserve_focus_id: Option<&str>, announce_filter: bool) {
    let prep = with_state_mut(|s| {
        let indices = filter_and_sort_indices_with_missing(
            &s.book,
            &s.current_category_id,
            &s.search_query,
            s.missing_filter,
            s.config.view.sort_key,
            s.config.view.sort_order,
        );
        s.visible_indices = indices.clone();
        let rows: Vec<(String, [String; COLUMN_COUNT], bool)> = indices
            .iter()
            .map(|&idx| {
                let c = &s.book.contacts[idx];
                let checked = s.checked_ids.contains(&c.id);
                let cols = [
                    c.display_name(),
                    c.display_kana(),
                    c.email.clone(),
                    c.phone.clone(),
                    c.postal_code.clone(),
                    c.display_address(),
                    s.book.category_names_joined(&c.category_ids),
                ];
                (c.id.clone(), cols, checked)
            })
            .collect();

        let (status_parts, count_text) = rebuild_status_parts(s);
        let empty_msg = empty_list_message(
            s.book.contacts.len(),
            !s.search_query.trim().is_empty(),
            s.missing_filter,
        );
        (
            rows,
            s.config.view.sort_key,
            s.config.view.sort_order,
            empty_msg,
            count_text,
            status_parts,
        )
    });

    let Some((hwnd_list, hwnd_status, hwnd_main)) =
        with_ui(|u| (u.hwnd_list, u.hwnd_status, u.hwnd_main))
    else {
        return;
    };
    let Some((rows, sort_key, sort_order, empty_msg, count_text, status_parts)) = prep else {
        return;
    };

    let mut sel_row: Option<usize> = None;
    {
        let _guard = RepopulatingGuard::enter();
        unsafe {
            SendMessageW(hwnd_list, WM_SETREDRAW, 0, 0);
            SendMessageW(hwnd_list, LVM_DELETEALLITEMS, 0, 0);
        }
        for (i, (id, cols, checked)) in rows.iter().enumerate() {
            if preserve_focus_id == Some(id.as_str()) {
                sel_row = Some(i);
            }
            with_wide(&cols[0], |ptr| {
                let mut item: LVITEMW = unsafe { core::mem::zeroed() };
                item.mask = LVIF_TEXT;
                item.iItem = i as i32;
                item.iSubItem = 0;
                item.pszText = ptr.cast_mut();
                unsafe {
                    SendMessageW(hwnd_list, LVM_INSERTITEMW, 0, (&raw const item) as LPARAM);
                }
            });
            for (sub, val) in cols.iter().enumerate().skip(1) {
                if !val.is_empty() {
                    with_wide(val, |ptr| {
                        let mut item: LVITEMW = unsafe { core::mem::zeroed() };
                        item.iSubItem = sub as i32;
                        item.pszText = ptr.cast_mut();
                        unsafe {
                            SendMessageW(
                                hwnd_list,
                                LVM_SETITEMTEXTW,
                                i,
                                (&raw const item) as LPARAM,
                            );
                        }
                    });
                }
            }
            if *checked {
                set_listview_row_checked(hwnd_list, i, true);
            }
        }
        if !rows.is_empty() {
            let target = sel_row.unwrap_or(0);
            set_listview_row_selected(hwnd_list, target);
            unsafe {
                SendMessageW(hwnd_list, LVM_ENSUREVISIBLE, target, 0);
            }
        }
        unsafe {
            SendMessageW(hwnd_list, WM_SETREDRAW, 1, 0);
            InvalidateRect(hwnd_list, null(), 1);
        }
    }

    set_listview_empty_text(hwnd_list, empty_msg);
    update_header_sort_arrows(hwnd_list, sort_key, sort_order, COLUMN_COUNT);
    update_statusbar_texts(hwnd_status, &status_parts);
    sync_select_all_checkbox();
    sync_menu_states();

    if announce_filter {
        uia::announce(hwnd_main, &count_text);
    }
}

pub(super) fn set_listview_row_checked(hwnd_list: HWND, row: usize, checked: bool) {
    let mut item: LVITEMW = unsafe { core::mem::zeroed() };
    item.stateMask = LVIS_STATEIMAGEMASK;
    item.state = checked_to_state(checked);
    unsafe {
        SendMessageW(
            hwnd_list,
            LVM_SETITEMSTATE,
            row,
            (&raw const item) as LPARAM,
        );
    }
}

fn set_listview_row_selected(hwnd_list: HWND, row: usize) {
    let mut item: LVITEMW = unsafe { core::mem::zeroed() };
    item.stateMask = LVIS_FOCUSED | LVIS_SELECTED;
    item.state = LVIS_FOCUSED | LVIS_SELECTED;
    unsafe {
        SendMessageW(
            hwnd_list,
            LVM_SETITEMSTATE,
            row,
            (&raw const item) as LPARAM,
        );
    }
}

pub(super) fn focused_list_row(hwnd_list: HWND) -> Option<usize> {
    let idx = unsafe {
        SendMessageW(
            hwnd_list,
            LVM_GETNEXTITEM,
            usize::MAX,
            LVNI_FOCUSED as LPARAM,
        )
    };
    if idx >= 0 {
        Some(idx as usize)
    } else {
        let sel = unsafe {
            SendMessageW(
                hwnd_list,
                LVM_GETNEXTITEM,
                usize::MAX,
                LVNI_SELECTED as LPARAM,
            )
        };
        if sel >= 0 { Some(sel as usize) } else { None }
    }
}

pub(super) fn focused_contact_clone() -> Option<Contact> {
    let hwnd_list = with_ui(|u| u.hwnd_list)?;
    let row = focused_list_row(hwnd_list)?;
    with_state(|s| {
        let &idx = s.visible_indices.get(row)?;
        s.book.contacts.get(idx).cloned()
    })
    .flatten()
}

pub(super) fn update_statusbar_texts(hwnd_status: HWND, parts: &[String; 4]) {
    if hwnd_status.is_null() {
        return;
    }
    let theme = get_paint_theme();
    let owner_draw = theme.dark && !theme.high_contrast;
    for (i, text) in parts.iter().enumerate() {
        if owner_draw {
            // SBT_OWNERDRAW では lParam が文字列コピーされず itemData として保持されるため、
            // 一時スタックポインタを渡さず 0 を指定し、描画時に status_parts を参照する。
            let flags = (i as u32) | SBT_OWNERDRAW;
            unsafe {
                SendMessageW(hwnd_status, SB_SETTEXTW, flags as WPARAM, 0);
            }
        } else {
            with_wide(text, |p| unsafe {
                SendMessageW(hwnd_status, SB_SETTEXTW, i as WPARAM, p as LPARAM);
            });
        }
    }
}

pub(super) fn refresh_status_only(new_msg: Option<&str>, announce: bool) {
    let prep = with_state_mut(|s| {
        if let Some(m) = new_msg {
            s.status_message = m.to_string();
        }
        rebuild_status_parts(s).0
    });
    if let (Some(parts), Some((hwnd_status, hwnd_main))) =
        (prep, with_ui(|u| (u.hwnd_status, u.hwnd_main)))
    {
        update_statusbar_texts(hwnd_status, &parts);
        sync_select_all_checkbox();
        sync_menu_states();
        if announce && let Some(m) = new_msg {
            uia::announce(hwnd_main, m);
        }
    }
}

pub(super) fn restore_list_focus() {
    if let Some(hwnd_list) = with_ui(|u| u.hwnd_list) {
        unsafe {
            SetFocus(hwnd_list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::path::PathBuf;

    use quickcard::config::AppConfig;
    use quickcard::model::{AddressBook, Category, UNCATEGORIZED_ID};

    fn make_state() -> AppState {
        let mut book = AddressBook::new_default();
        book.categories.push(Category {
            id: "work".into(),
            name: "仕事".into(),
            order: 1,
        });
        book.contacts.push(Contact {
            id: "c1".into(),
            category_ids: vec!["work".into()],
            last_name: "山田".into(),
            ..Default::default()
        });
        book.contacts.push(Contact {
            id: "c2".into(),
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: "鈴木".into(),
            ..Default::default()
        });
        AppState {
            book,
            config: AppConfig::default(),
            contacts_path: PathBuf::new(),
            config_path: PathBuf::new(),
            encryption_password: None,
            read_only: false,
            activate_msg: 0,
            current_category_id: "work".into(),
            search_query: "山田".into(),
            missing_filter: MissingFieldFilter::None,
            visible_indices: vec![0],
            checked_ids: HashSet::from(["c1".to_string(), "c2".to_string()]),
            status_parts: Default::default(),
            status_message: "完了".into(),
            history: quickcard::history::UndoHistory::default(),
            modal_open: false,
        }
    }

    #[test]
    fn test_empty_list_message_variants() {
        assert!(empty_list_message(0, false, MissingFieldFilter::None).contains("Ctrl+N"));
        assert!(empty_list_message(5, true, MissingFieldFilter::None).contains("Esc"));
        assert!(empty_list_message(5, false, MissingFieldFilter::Email).contains("欠損値フィルタ"));
        assert!(
            empty_list_message(5, true, MissingFieldFilter::Email)
                .contains("検索条件と欠損値フィルタ")
        );
        assert!(
            empty_list_message(5, false, MissingFieldFilter::None).contains("このカテゴリーには")
        );
    }

    #[test]
    fn test_rebuild_status_parts_with_filter_and_hidden_checked() {
        let mut state = make_state();
        let (parts, count_text) = rebuild_status_parts(&mut state);
        assert_eq!(parts[0], "カテゴリー: 仕事");
        assert_eq!(count_text, "表示: 1 件（絞り込み中・全 2 件）");
        assert_eq!(parts[1], count_text);
        assert_eq!(parts[2], "チェック済み: 2 件（表示外 1 件）");
        assert_eq!(parts[3], "完了");

        state.missing_filter = MissingFieldFilter::Prefecture;
        let (_, count_both) = rebuild_status_parts(&mut state);
        assert_eq!(
            count_both,
            "表示: 1 件（絞り込み中・都道府県が未入力・全 2 件）"
        );

        state.search_query.clear();
        let (_, count_missing_only) = rebuild_status_parts(&mut state);
        assert_eq!(
            count_missing_only,
            "表示: 1 件（都道府県が未入力・全 2 件）"
        );
    }

    #[test]
    fn test_format_main_title_variants() {
        assert_eq!(format_main_title(false, false), "QuickCard");
        assert_eq!(format_main_title(false, true), "QuickCard [暗号化]");
        assert_eq!(format_main_title(true, false), "QuickCard [読み取り専用]");
        assert_eq!(
            format_main_title(true, true),
            "QuickCard [暗号化][読み取り専用]"
        );
    }

    #[test]
    fn test_compute_select_all_state_all_cases() {
        // 表示 0 件・チェック 0 件 → オフ・無効
        assert_eq!(
            compute_select_all_state(0, 0, 0),
            (SelectAllState::Unchecked, false)
        );
        // 表示 0 件・表示外チェックあり → 不定・有効（全解除可能）
        assert_eq!(
            compute_select_all_state(0, 0, 2),
            (SelectAllState::Indeterminate, true)
        );
        // 表示あり・チェック 0 件 → オフ・有効
        assert_eq!(
            compute_select_all_state(3, 0, 0),
            (SelectAllState::Unchecked, true)
        );
        // 表示あり・表示中 0 件だが表示外チェックあり → 不定・有効
        assert_eq!(
            compute_select_all_state(3, 0, 1),
            (SelectAllState::Indeterminate, true)
        );
        // 表示あり・一部選択 → 不定・有効
        assert_eq!(
            compute_select_all_state(3, 2, 2),
            (SelectAllState::Indeterminate, true)
        );
        // 表示あり・全選択（表示外チェックの有無を問わず） → オン・有効
        assert_eq!(
            compute_select_all_state(3, 3, 3),
            (SelectAllState::Checked, true)
        );
        assert_eq!(
            compute_select_all_state(3, 3, 5),
            (SelectAllState::Checked, true)
        );
    }
}
