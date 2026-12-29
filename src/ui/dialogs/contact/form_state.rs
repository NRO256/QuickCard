//! 登録・編集ダイアログのフォーム状態取得・復元およびカテゴリー排他制御。

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::Controls::LVITEMW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetParent, GetWindowTextLengthW, SendMessageW};

use quickcard::model::{Category, PREFECTURES, UNCATEGORIZED_ID};
use quickcard::validation::RawContactInput;

use super::super::super::ffi_ext::*;
use super::super::super::helpers::{get_window_text, set_window_text};
use super::ContactDialogState;

/// カテゴリーチェック変更時の排他制御（「未分類」とユーザーカテゴリーの排他・最低 1 件維持）を算出する純粋関数。
pub(super) fn resolve_category_check_toggle(
    categories: &[Category],
    current_checked: &[bool],
    toggled_idx: usize,
    is_now_checked: bool,
) -> Vec<bool> {
    let mut next = current_checked.to_vec();
    if toggled_idx >= categories.len() || toggled_idx >= next.len() {
        return next;
    }
    next[toggled_idx] = is_now_checked;
    let is_uncat = categories[toggled_idx].id == UNCATEGORIZED_ID;
    let uncat_idx = categories.iter().position(|c| c.id == UNCATEGORIZED_ID);

    if is_uncat {
        if is_now_checked {
            for (i, flag) in next.iter_mut().enumerate() {
                if i != toggled_idx {
                    *flag = false;
                }
            }
        } else {
            let any_other = next
                .iter()
                .enumerate()
                .any(|(i, &checked)| i != toggled_idx && checked);
            if !any_other {
                next[toggled_idx] = true;
            }
        }
    } else if is_now_checked {
        if let Some(u) = uncat_idx {
            next[u] = false;
        }
    } else {
        let any_user = categories
            .iter()
            .enumerate()
            .any(|(i, c)| c.id != UNCATEGORIZED_ID && next.get(i).copied().unwrap_or(false));
        if !any_user && let Some(u) = uncat_idx {
            next[u] = true;
        }
    }
    next
}

pub(super) fn has_unsaved_changes(
    initial_snapshot: &RawContactInput,
    current: &RawContactInput,
) -> bool {
    current != initial_snapshot
}

pub(super) unsafe fn is_cat_row_checked(hwnd_list: HWND, idx: usize) -> bool {
    let state = unsafe {
        SendMessageW(
            hwnd_list,
            LVM_GETITEMSTATE,
            idx,
            LVIS_STATEIMAGEMASK as LPARAM,
        )
    } as u32;
    state_to_checked(state)
}

pub(super) unsafe fn set_cat_row_checked(hwnd_list: HWND, idx: usize, checked: bool) {
    let mut item: LVITEMW = unsafe { core::mem::zeroed() };
    item.stateMask = LVIS_STATEIMAGEMASK;
    item.state = checked_to_state(checked);
    unsafe {
        SendMessageW(
            hwnd_list,
            LVM_SETITEMSTATE,
            idx,
            (&raw const item) as LPARAM,
        );
    }
}

pub(super) unsafe fn apply_cat_checks(st: &mut ContactDialogState, category_ids: &[String]) {
    st.suppress_cat_notify = true;
    let has_user = st
        .categories
        .iter()
        .any(|c| c.id != UNCATEGORIZED_ID && category_ids.contains(&c.id));
    for (i, cat) in st.categories.iter().enumerate() {
        let checked = if cat.id == UNCATEGORIZED_ID {
            !has_user
        } else {
            category_ids.contains(&cat.id)
        };
        unsafe { set_cat_row_checked(st.hwnd_cat, i, checked) };
    }
    st.suppress_cat_notify = false;
}

/// `CBS_DROPDOWN` の `CBN_SELCHANGE` 発火時点では内部 EDIT のテキストがまだ旧値のままのため、
/// `CB_GETCURSEL` + `CB_GETLBTEXT` で新しい選択文字列を直接取得する。
pub(super) unsafe fn get_combobox_selected_text(hwnd_combo: HWND) -> Option<String> {
    let sel = unsafe { SendMessageW(hwnd_combo, CB_GETCURSEL, 0, 0) };
    if sel < 0 {
        return None;
    }
    let len = unsafe { SendMessageW(hwnd_combo, CB_GETLBTEXTLEN, sel as usize, 0) };
    if len < 0 {
        return None;
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let copied = unsafe {
        SendMessageW(
            hwnd_combo,
            CB_GETLBTEXT,
            sel as usize,
            buf.as_mut_ptr() as LPARAM,
        )
    };
    if copied < 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..copied as usize]))
}

pub(super) unsafe fn capture_raw_input_with_pref(
    st: &ContactDialogState,
    pref_override: Option<String>,
) -> RawContactInput {
    let mut category_ids = Vec::new();
    for (i, cat) in st.categories.iter().enumerate() {
        if cat.id != UNCATEGORIZED_ID && unsafe { is_cat_row_checked(st.hwnd_cat, i) } {
            category_ids.push(cat.id.clone());
        }
    }
    if category_ids.is_empty() {
        category_ids.push(UNCATEGORIZED_ID.to_string());
    }
    RawContactInput {
        category_ids,
        last_name: get_window_text(st.hwnd_last),
        first_name: get_window_text(st.hwnd_first),
        last_name_kana: get_window_text(st.hwnd_kana_last),
        first_name_kana: get_window_text(st.hwnd_kana_first),
        email: get_window_text(st.hwnd_email),
        phone: get_window_text(st.hwnd_phone),
        postal_code: get_window_text(st.hwnd_postal),
        prefecture: pref_override.unwrap_or_else(|| get_window_text(st.hwnd_pref)),
        city: get_window_text(st.hwnd_city),
        street: get_window_text(st.hwnd_street),
        building: get_window_text(st.hwnd_building),
        memo: get_window_text(st.hwnd_memo),
    }
}

pub(super) unsafe fn capture_raw_input(st: &ContactDialogState) -> RawContactInput {
    unsafe { capture_raw_input_with_pref(st, None) }
}

pub(super) unsafe fn apply_raw_input(st: &mut ContactDialogState, snap: &RawContactInput) {
    st.suppress_history = true;
    unsafe { apply_cat_checks(st, &snap.category_ids) };
    set_window_text(st.hwnd_last, &snap.last_name);
    set_window_text(st.hwnd_first, &snap.first_name);
    set_window_text(st.hwnd_kana_last, &snap.last_name_kana);
    set_window_text(st.hwnd_kana_first, &snap.first_name_kana);
    set_window_text(st.hwnd_email, &snap.email);
    set_window_text(st.hwnd_phone, &snap.phone);
    set_window_text(st.hwnd_postal, &snap.postal_code);
    let pref_sel = if snap.prefecture.is_empty() {
        Some(0usize)
    } else {
        PREFECTURES
            .iter()
            .position(|&p| p == snap.prefecture)
            .map(|i| i + 1)
    };
    unsafe {
        SendMessageW(
            st.hwnd_pref,
            CB_SETCURSEL,
            pref_sel.unwrap_or(usize::MAX),
            0,
        );
    }
    set_window_text(st.hwnd_pref, &snap.prefecture);
    set_window_text(st.hwnd_city, &snap.city);
    set_window_text(st.hwnd_street, &snap.street);
    set_window_text(st.hwnd_building, &snap.building);
    set_window_text(st.hwnd_memo, &snap.memo);
    st.last_snapshot = snap.clone();
    st.suppress_history = false;

    let focus = unsafe { GetFocus() };
    let edits = [
        st.hwnd_last,
        st.hwnd_first,
        st.hwnd_kana_last,
        st.hwnd_kana_first,
        st.hwnd_email,
        st.hwnd_phone,
        st.hwnd_postal,
        st.hwnd_city,
        st.hwnd_street,
        st.hwnd_building,
        st.hwnd_memo,
    ];
    if edits.contains(&focus) {
        let len = unsafe { GetWindowTextLengthW(focus) }.max(0) as usize;
        unsafe {
            SendMessageW(focus, EM_SETSEL, len, len as LPARAM);
        }
    } else if focus == st.hwnd_pref || unsafe { GetParent(focus) } == st.hwnd_pref {
        let len = snap
            .prefecture
            .encode_utf16()
            .count()
            .min(u16::MAX as usize) as u32;
        let sel = ((len << 16) | len) as LPARAM;
        unsafe {
            SendMessageW(st.hwnd_pref, CB_SETEDITSEL, 0, sel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_categories() -> Vec<Category> {
        vec![
            Category {
                id: UNCATEGORIZED_ID.into(),
                name: "未分類".into(),
                order: 0,
            },
            Category {
                id: "work".into(),
                name: "仕事".into(),
                order: 1,
            },
            Category {
                id: "club".into(),
                name: "役員会".into(),
                order: 2,
            },
        ]
    }

    #[test]
    fn test_resolve_category_check_toggle_exclusivity() {
        let cats = sample_categories();
        assert_eq!(
            resolve_category_check_toggle(&cats, &[true, false, false], 1, true),
            vec![false, true, false]
        );
        assert_eq!(
            resolve_category_check_toggle(&cats, &[false, true, false], 2, true),
            vec![false, true, true]
        );
        assert_eq!(
            resolve_category_check_toggle(&cats, &[false, true, true], 0, true),
            vec![true, false, false]
        );
        assert_eq!(
            resolve_category_check_toggle(&cats, &[true, false, false], 0, false),
            vec![true, false, false]
        );
        assert_eq!(
            resolve_category_check_toggle(&cats, &[false, true, false], 1, false),
            vec![true, false, false]
        );
        assert_eq!(
            resolve_category_check_toggle(&cats, &[true, false, false], 99, true),
            vec![true, false, false]
        );
    }

    #[test]
    fn test_has_unsaved_changes_detects_diff() {
        let base = RawContactInput {
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: "山田".into(),
            ..Default::default()
        };
        assert!(!has_unsaved_changes(&base, &base));
        let mut edited = base.clone();
        edited.first_name = "太郎".into();
        assert!(has_unsaved_changes(&base, &edited));
    }
}
