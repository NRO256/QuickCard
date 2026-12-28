//! メインウィンドウの入力制御（検索欄サブクラス・ショートカット・WM_NOTIFY・WM_DRAWITEM）。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect, PAINTSTRUCT,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{LVHITTESTINFO, NMHDR, NMITEMACTIVATE, NMLISTVIEW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, IsWindowEnabled, SetFocus, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN,
    VK_ESCAPE, VK_F2, VK_MENU, VK_RETURN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetParent, GetWindowTextLengthW, GetWindowTextW, IsZoomed, KillTimer, MSG,
    SendMessageW, WM_CHAR, WM_ERASEBKGND, WM_KEYDOWN, WM_NCDESTROY, WM_PAINT,
};

use quickcard::model::{MissingFieldFilter, SortKey, SortOrder};

use super::actions::{
    action_check_all_visible, action_edit_contact, action_set_missing_filter, action_set_sort,
};
use super::menu::{dispatch_command, sync_menu_states};
use super::view::{empty_list_message, refresh_list_and_status, refresh_status_only};
use crate::ui::dialogs::modal::is_focused_combobox_dropped;
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{get_window_text, set_window_text};
use crate::ui::listview::{handle_listview_custom_draw, is_repopulating};
use crate::ui::state::*;
use crate::ui::theme::get_paint_theme;
use crate::ui::uia;

const SUBCLASS_ID_SEARCH: usize = 0x51C0_0002;
const SUBCLASS_ID_STATUS: usize = 0x51C0_0003;

thread_local! {
    static SUPPRESS_SEARCH_CHANGE: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn is_search_change_suppressed() -> bool {
    SUPPRESS_SEARCH_CHANGE.with(Cell::get)
}

pub(super) unsafe fn install_search_edit_subclass(hwnd_edit: HWND) {
    unsafe {
        let _ = SetWindowSubclass(
            hwnd_edit,
            Some(search_edit_subclass_proc),
            SUBCLASS_ID_SEARCH,
            0,
        );
    }
}

fn clear_search_box_and_refresh(hwnd_edit: HWND) -> bool {
    let cur_text = get_window_text(hwnd_edit);
    let had_query = with_state(|s| !s.search_query.is_empty()).unwrap_or(false);
    if cur_text.is_empty() && !had_query {
        return false;
    }
    if let Some(main) = with_ui(|u| u.hwnd_main) {
        unsafe {
            KillTimer(main, IDT_SEARCH_DEBOUNCE);
        }
    }
    SUPPRESS_SEARCH_CHANGE.with(|c| c.set(true));
    set_window_text(hwnd_edit, "");
    SUPPRESS_SEARCH_CHANGE.with(|c| c.set(false));
    let _ = with_state_mut(|s| s.search_query.clear());
    refresh_list_and_status(None, true);
    true
}

fn is_word_separator_u16(u: u16) -> bool {
    matches!(
        u,
        0x0009 | 0x0020 | 0x3000 | 0x002C | 0x002E | 0x002D | 0x002F | 0x0040 | 0x005F
    )
}

/// UTF-16 コードユニット配列上で `Ctrl+Backspace` による直前語句の削除開始位置を算出する。
/// サロゲートペア（上位 0xD800..=0xDBFF / 下位 0xDC00..=0xDFFF）の境界を壊さない。
pub(crate) fn compute_ctrl_backspace_start(units: &[u16], caret: usize) -> usize {
    let mut pos = caret.min(units.len());
    if pos == 0 {
        return 0;
    }
    let step_back = |p: usize| -> usize {
        if p >= 2
            && (0xDC00..=0xDFFF).contains(&units[p - 1])
            && (0xD800..=0xDBFF).contains(&units[p - 2])
        {
            p - 2
        } else {
            p - 1
        }
    };
    while pos > 0 && is_word_separator_u16(units[pos - 1]) {
        pos = step_back(pos);
    }
    while pos > 0 && !is_word_separator_u16(units[pos - 1]) {
        pos = step_back(pos);
    }
    pos
}

unsafe fn perform_ctrl_backspace(hwnd_edit: HWND) {
    let mut sel_start: u32 = 0;
    let mut sel_end: u32 = 0;
    unsafe {
        SendMessageW(
            hwnd_edit,
            EM_GETSEL,
            (&raw mut sel_start) as WPARAM,
            (&raw mut sel_end) as LPARAM,
        );
    }
    let start = sel_start as usize;
    let end = sel_end as usize;
    if start != end {
        let empty = [0u16];
        unsafe {
            SendMessageW(hwnd_edit, EM_REPLACESEL, 1, empty.as_ptr() as LPARAM);
        }
        return;
    }
    if start == 0 {
        return;
    }
    let len = unsafe { GetWindowTextLengthW(hwnd_edit) }.max(0) as usize;
    if len == 0 {
        return;
    }
    let mut buf = vec![0u16; len + 1];
    let copied = unsafe { GetWindowTextW(hwnd_edit, buf.as_mut_ptr(), buf.len() as i32) }.max(0);
    let units = &buf[..(copied as usize)];
    let new_start = compute_ctrl_backspace_start(units, start);
    if new_start < start {
        let empty = [0u16];
        unsafe {
            SendMessageW(hwnd_edit, EM_SETSEL, new_start, start as LPARAM);
            SendMessageW(hwnd_edit, EM_REPLACESEL, 1, empty.as_ptr() as LPARAM);
        }
    }
}

unsafe extern "system" fn search_edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
    id_subclass: usize,
    _ref_data: usize,
) -> isize {
    let res = catch_unwind(AssertUnwindSafe(|| unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(search_edit_subclass_proc), id_subclass);
            return DefSubclassProc(hwnd, msg, w_param, l_param);
        }
        if msg == WM_GETDLGCODE && l_param != 0 {
            let m = &*(l_param as *const MSG);
            let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
            if m.message == WM_KEYDOWN
                && !shift
                && (m.wParam == VK_RETURN as usize
                    || m.wParam == VK_ESCAPE as usize
                    || m.wParam == VK_DOWN as usize)
            {
                return DefSubclassProc(hwnd, msg, w_param, l_param) | DLGC_WANTMESSAGE;
            }
        }
        if msg == WM_CHAR
            && (w_param == 0x01 || w_param == 0x0D || w_param == 0x1B || w_param == 0x7F)
        {
            // Ctrl+A / Enter / Esc のビープ音および Ctrl+Backspace(0x7F) の豆腐文字入力を抑止
            return 0;
        }
        if msg == WM_KEYDOWN {
            let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
            let alt = (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
            let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
            if ctrl && !alt && !shift && w_param == b'A' as usize {
                SendMessageW(hwnd, EM_SETSEL, 0, -1);
                return 0;
            }
            if ctrl && !alt && !shift && w_param == VK_BACK as usize {
                perform_ctrl_backspace(hwnd);
                return 0;
            }
            if !ctrl && !alt && !shift && w_param == VK_ESCAPE as usize {
                let _ = clear_search_box_and_refresh(hwnd);
                return 0;
            }
            if !ctrl
                && !alt
                && !shift
                && (w_param == VK_RETURN as usize || w_param == VK_DOWN as usize)
            {
                // デバウンス未反映の入力があれば先に確定させてからリストへ移動する
                let cur_text = get_window_text(hwnd);
                let needs_flush = with_state(|s| s.search_query != cur_text).unwrap_or(false);
                if needs_flush {
                    if let Some(main) = with_ui(|u| u.hwnd_main) {
                        KillTimer(main, IDT_SEARCH_DEBOUNCE);
                    }
                    let _ = with_state_mut(|s| s.search_query = cur_text);
                    refresh_list_and_status(None, true);
                }
                let has_rows = with_state(|s| !s.visible_indices.is_empty()).unwrap_or(false);
                if has_rows {
                    if let Some(list) = with_ui(|u| u.hwnd_list) {
                        SetFocus(list);
                    }
                } else if !needs_flush && let Some(main) = with_ui(|u| u.hwnd_main) {
                    let msg = with_state(|s| {
                        empty_list_message(
                            s.book.contacts.len(),
                            !s.search_query.trim().is_empty(),
                            s.missing_filter,
                        )
                    })
                    .unwrap_or("検索条件に一致する連絡先がありません。");
                    uia::announce(main, msg);
                }
                return 0;
            }
        }
        DefSubclassProc(hwnd, msg, w_param, l_param)
    }));
    res.unwrap_or_else(|_| unsafe { DefSubclassProc(hwnd, msg, w_param, l_param) })
}

pub(super) unsafe fn install_status_subclass(hwnd_status: HWND) {
    if hwnd_status.is_null() {
        return;
    }
    unsafe {
        let _ = SetWindowSubclass(
            hwnd_status,
            Some(status_subclass_proc),
            SUBCLASS_ID_STATUS,
            0,
        );
    }
}

unsafe extern "system" fn status_subclass_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
    id_subclass: usize,
    _ref_data: usize,
) -> isize {
    let res = catch_unwind(AssertUnwindSafe(|| unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(status_subclass_proc), id_subclass);
            return DefSubclassProc(hwnd, msg, w_param, l_param);
        }
        let theme = get_paint_theme();
        if !theme.dark || theme.high_contrast {
            return DefSubclassProc(hwnd, msg, w_param, l_param);
        }
        if msg == WM_ERASEBKGND {
            if !theme.header_bg_brush.is_null() {
                let mut rc: RECT = core::mem::zeroed();
                GetClientRect(hwnd, &raw mut rc);
                FillRect(w_param as _, &raw const rc, theme.header_bg_brush);
                return 1;
            }
            return 1;
        }
        if msg == WM_PAINT {
            let mut ps: PAINTSTRUCT = core::mem::zeroed();
            let hdc = BeginPaint(hwnd, &raw mut ps);
            let mut crc: RECT = core::mem::zeroed();
            GetClientRect(hwnd, &raw mut crc);
            if !theme.header_bg_brush.is_null() {
                FillRect(hdc, &raw const crc, theme.header_bg_brush);
            }
            if !theme.border_brush.is_null() {
                let top_line = RECT {
                    left: crc.left,
                    top: crc.top,
                    right: crc.right,
                    bottom: crc.top + 1,
                };
                FillRect(hdc, &raw const top_line, theme.border_brush);
            }

            let old_font = if !theme.font.is_null() {
                SelectObject(hdc, theme.font.cast())
            } else {
                null_mut()
            };
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, theme.text_color);

            let part_count = (SendMessageW(hwnd, SB_GETPARTS, 0, 0) as usize).min(16);
            let parent = GetParent(hwnd);
            let show_grip = !parent.is_null() && IsZoomed(parent) == 0;
            let grip_reserve = if show_grip { 16 } else { 0 };

            for idx in 0..part_count {
                let mut prc: RECT = core::mem::zeroed();
                if SendMessageW(hwnd, SB_GETRECT, idx, (&raw mut prc) as LPARAM) == 0 {
                    continue;
                }
                if idx + 1 == part_count {
                    prc.right = crc.right;
                }
                if idx > 0 && !theme.border_brush.is_null() {
                    let sep = RECT {
                        left: prc.left,
                        top: prc.top + 4,
                        right: prc.left + 1,
                        bottom: (prc.bottom - 4).max(prc.top + 4),
                    };
                    FillRect(hdc, &raw const sep, theme.border_brush);
                }
                let raw_len = SendMessageW(hwnd, SB_GETTEXTLENGTHW, idx, 0) as usize;
                let char_len = raw_len & 0xFFFF;
                if char_len > 0 {
                    let mut buf = vec![0u16; char_len + 1];
                    let got = SendMessageW(hwnd, SB_GETTEXTW, idx, buf.as_mut_ptr() as LPARAM);
                    let actual = (got as usize) & 0xFFFF;
                    let text_len = actual.min(char_len);
                    let mut trc = RECT {
                        left: prc.left + 8,
                        top: prc.top + 1,
                        right: (prc.right
                            - 6
                            - if idx + 1 == part_count {
                                grip_reserve
                            } else {
                                0
                            })
                        .max(prc.left + 8),
                        bottom: prc.bottom,
                    };
                    DrawTextW(
                        hdc,
                        buf.as_ptr(),
                        text_len as i32,
                        &raw mut trc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                }
            }

            if show_grip {
                let dot_brush = CreateSolidBrush(theme.muted_color);
                if !dot_brush.is_null() {
                    let base_x = crc.right - 4;
                    let base_y = crc.bottom - 4;
                    for row in 0..3 {
                        for col in 0..=row {
                            let dx = base_x - col * 4;
                            let dy = base_y - (2 - row) * 4;
                            let dot = RECT {
                                left: dx - 1,
                                top: dy - 1,
                                right: dx + 1,
                                bottom: dy + 1,
                            };
                            FillRect(hdc, &raw const dot, dot_brush);
                        }
                    }
                    DeleteObject(dot_brush.cast());
                }
            }

            if !old_font.is_null() {
                SelectObject(hdc, old_font);
            }
            EndPaint(hwnd, &raw mut ps);
            return 0;
        }
        DefSubclassProc(hwnd, msg, w_param, l_param)
    }));
    res.unwrap_or_else(|_| unsafe { DefSubclassProc(hwnd, msg, w_param, l_param) })
}

pub(super) unsafe fn handle_wm_notify(hwnd: HWND, l_param: LPARAM) -> Option<LRESULT> {
    if l_param == 0 {
        return None;
    }
    unsafe {
        let nm = &*(l_param as *const NMHDR);
        let hwnd_list = with_ui(|u| u.hwnd_list).unwrap_or(null_mut());
        if nm.hwndFrom != hwnd_list {
            return None;
        }
        if nm.code == NM_CUSTOMDRAW {
            let empty_msg = with_state(|s| {
                empty_list_message(
                    s.book.contacts.len(),
                    !s.search_query.trim().is_empty(),
                    s.missing_filter,
                )
            })
            .unwrap_or("");
            return Some(handle_listview_custom_draw(hwnd_list, l_param, empty_msg));
        }
        if nm.code == LVN_ITEMCHANGED && !is_repopulating() {
            let lv = &*(l_param as *const NMLISTVIEW);
            let old_chk = lv.uOldState & LVIS_STATEIMAGEMASK;
            let new_chk = lv.uNewState & LVIS_STATEIMAGEMASK;
            if (lv.uChanged & LVIF_STATE) != 0 && old_chk != new_chk && lv.iItem >= 0 {
                let checked = state_to_checked(new_chk);
                let _ = with_state_mut(|s| {
                    if let Some(&idx) = s.visible_indices.get(lv.iItem as usize)
                        && let Some(contact) = s.book.contacts.get(idx)
                    {
                        let id = contact.id.clone();
                        if checked {
                            s.checked_ids.insert(id);
                        } else {
                            s.checked_ids.remove(&id);
                        }
                    }
                });
                refresh_status_only(None, false);
            } else if (lv.uChanged & LVIF_STATE) != 0
                && (lv.uOldState & (LVIS_FOCUSED | LVIS_SELECTED))
                    != (lv.uNewState & (LVIS_FOCUSED | LVIS_SELECTED))
            {
                sync_menu_states();
            }
        } else if nm.code == LVN_COLUMNCLICK {
            let lv = &*(l_param as *const NMLISTVIEW);
            let target_key = match lv.iSubItem {
                0 => Some(SortKey::Name),
                1 => Some(SortKey::Kana),
                _ => None,
            };
            if let Some(key) = target_key {
                let next_order = with_state(|s| {
                    if s.config.view.sort_key == key && s.config.view.sort_order == SortOrder::Asc {
                        SortOrder::Desc
                    } else {
                        SortOrder::Asc
                    }
                })
                .unwrap_or(SortOrder::Asc);
                action_set_sort(key, next_order);
            }
        } else if nm.code == NM_DBLCLK {
            let nmia = &*(l_param as *const NMITEMACTIVATE);
            if nmia.iItem >= 0 {
                // チェックボックスの連続クリックで編集ダイアログが誤爆しないようヒットテストで除外する
                let mut hti: LVHITTESTINFO = core::mem::zeroed();
                hti.pt = nmia.ptAction;
                let hit_row = SendMessageW(hwnd_list, LVM_HITTEST, 0, (&raw mut hti) as LPARAM);
                if hit_row >= 0 && (hti.flags & LVHT_ONITEMSTATEICON) == 0 {
                    action_edit_contact(hwnd);
                }
            }
        } else if nm.code == NM_RETURN {
            action_edit_contact(hwnd);
        }
        None
    }
}

pub(super) fn handle_global_shortcuts(hwnd_main: HWND, msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN {
        return false;
    }
    if unsafe { IsWindowEnabled(hwnd_main) == 0 }
        || with_state(|s| s.modal_open).unwrap_or(false)
        || is_focused_combobox_dropped()
    {
        return false;
    }
    let ctrl = unsafe { (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 };
    let shift = unsafe { (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
    let alt = unsafe { (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 };
    if alt {
        return false;
    }

    // グローバルショートカット
    let focus = unsafe { GetFocus() };
    let hwnd_search = with_ui(|u| u.hwnd_search_edit).unwrap_or(null_mut());
    if ctrl && !shift {
        match msg.wParam as u8 {
            b'N' => {
                dispatch_command(hwnd_main, IDM_FILE_NEW);
                return true;
            }
            b'D' if focus != hwnd_search => {
                dispatch_command(hwnd_main, IDM_EDIT_DUPLICATE);
                return true;
            }
            b'F' => {
                dispatch_command(hwnd_main, IDM_EDIT_FOCUS_SEARCH);
                return true;
            }
            b'Q' => {
                dispatch_command(hwnd_main, IDM_VIEW_SHOW_QR);
                return true;
            }
            b'E' => {
                dispatch_command(hwnd_main, IDM_FILE_EXPORT_ML);
                return true;
            }
            b'Z' if focus != hwnd_search => {
                dispatch_command(hwnd_main, IDM_EDIT_UNDO);
                return true;
            }
            b'Y' if focus != hwnd_search => {
                dispatch_command(hwnd_main, IDM_EDIT_REDO);
                return true;
            }
            _ => {}
        }
    } else if ctrl && shift {
        match msg.wParam as u8 {
            b'I' => {
                dispatch_command(hwnd_main, IDM_FILE_IMPORT_VCARD);
                return true;
            }
            b'V' => {
                dispatch_command(hwnd_main, IDM_FILE_EXPORT_VCARD);
                return true;
            }
            b'E' => {
                dispatch_command(hwnd_main, IDM_FILE_EXPORT_CSV);
                return true;
            }
            b'A' => {
                dispatch_command(hwnd_main, IDM_EDIT_UNCHECK_ALL);
                return true;
            }
            b'Z' if focus != hwnd_search => {
                dispatch_command(hwnd_main, IDM_EDIT_REDO);
                return true;
            }
            _ => {}
        }
    }

    // リストビューフォーカス時限定ショートカット（Space は OS 標準に委譲）
    let hwnd_list = with_ui(|u| u.hwnd_list).unwrap_or(null_mut());
    if focus == hwnd_list {
        if ctrl && !shift && msg.wParam == b'A' as usize {
            action_check_all_visible();
            return true;
        }
        if ctrl && !shift && msg.wParam == b'C' as usize {
            dispatch_command(hwnd_main, IDM_EDIT_COPY_SUMMARY);
            return true;
        }
        if !ctrl && !shift {
            match msg.wParam as u16 {
                VK_RETURN | VK_F2 => {
                    dispatch_command(hwnd_main, IDM_EDIT_EDIT);
                    return true;
                }
                VK_DELETE => {
                    dispatch_command(hwnd_main, IDM_EDIT_DELETE);
                    return true;
                }
                VK_ESCAPE => {
                    if !hwnd_search.is_null() && clear_search_box_and_refresh(hwnd_search) {
                        return true;
                    }
                    let has_missing = with_state(|s| s.missing_filter != MissingFieldFilter::None)
                        .unwrap_or(false);
                    if has_missing {
                        action_set_missing_filter(MissingFieldFilter::None);
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_ctrl_backspace_start_ascii_japanese_and_surrogate() {
        let u1: Vec<u16> = "yamada taro".encode_utf16().collect();
        assert_eq!(compute_ctrl_backspace_start(&u1, u1.len()), 7);
        assert_eq!(compute_ctrl_backspace_start(&u1, 7), 0);

        let u2: Vec<u16> = "山田 太郎".encode_utf16().collect();
        assert_eq!(compute_ctrl_backspace_start(&u2, u2.len()), 3);

        // サロゲートペア（𠮟 = U+20B9F）の途中へ戻らないこと
        let u3: Vec<u16> = "山田 𠮟".encode_utf16().collect();
        assert_eq!(u3.len(), 5);
        assert_eq!(compute_ctrl_backspace_start(&u3, u3.len()), 3);
    }
}
