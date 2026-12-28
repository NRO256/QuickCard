//! メインウィンドウの入力制御（検索欄サブクラス・ショートカット・WM_NOTIFY・WM_DRAWITEM）。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DrawTextW, FillRect, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, LVHITTESTINFO, NMHDR, NMITEMACTIVATE, NMLISTVIEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, IsWindowEnabled, SetFocus, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE,
    VK_F2, VK_MENU, VK_RETURN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    KillTimer, MSG, SendMessageW, WM_CHAR, WM_KEYDOWN, WM_NCDESTROY,
};

use quickcard::model::{SortKey, SortOrder};

use super::actions::{action_check_all_visible, action_edit_contact, action_set_sort};
use super::menu::{dispatch_command, sync_menu_states};
use super::view::{empty_list_message, refresh_list_and_status, refresh_status_only};
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{get_window_text, set_window_text, with_wide};
use crate::ui::listview::{handle_listview_custom_draw, is_repopulating};
use crate::ui::state::*;
use crate::ui::theme::get_paint_theme;
use crate::ui::uia;

const SUBCLASS_ID_SEARCH: usize = 0x51C0_0002;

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
        if msg == WM_CHAR && (w_param == 0x01 || w_param == 0x0D || w_param == 0x1B) {
            // Ctrl+A / Enter / Esc の単一行 EDIT ビープ音抑止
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
            if !ctrl && !alt && !shift && w_param == VK_ESCAPE as usize {
                let cur_text = get_window_text(hwnd);
                let had_query = with_state(|s| !s.search_query.is_empty()).unwrap_or(false);
                if cur_text.is_empty() && !had_query {
                    return 0;
                }
                if let Some(main) = with_ui(|u| u.hwnd_main) {
                    KillTimer(main, IDT_SEARCH_DEBOUNCE);
                }
                SUPPRESS_SEARCH_CHANGE.with(|c| c.set(true));
                set_window_text(hwnd, "");
                SUPPRESS_SEARCH_CHANGE.with(|c| c.set(false));
                let _ = with_state_mut(|s| s.search_query.clear());
                refresh_list_and_status(None, true);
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

pub(super) unsafe fn handle_wm_drawitem(l_param: LPARAM) -> Option<LRESULT> {
    if l_param == 0 {
        return None;
    }
    unsafe {
        let dis = &*(l_param as *const DRAWITEMSTRUCT);
        if dis.CtlID != IDC_STATUS as u32 {
            return None;
        }
        let theme = get_paint_theme();
        let mut rc = dis.rcItem;
        FillRect(dis.hDC, &raw const rc, theme.header_bg_brush);
        SetBkMode(dis.hDC, TRANSPARENT as i32);
        SetTextColor(dis.hDC, theme.text_color);
        let old_font = if !theme.font.is_null() {
            SelectObject(dis.hDC, theme.font.cast())
        } else {
            null_mut()
        };
        rc.left += 6;
        rc.right -= 4;
        let part_text = with_state(|s| {
            s.status_parts
                .get(dis.itemID as usize)
                .cloned()
                .unwrap_or_default()
        })
        .unwrap_or_default();
        with_wide(&part_text, |p| {
            DrawTextW(
                dis.hDC,
                p,
                -1,
                &raw mut rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        });
        if !old_font.is_null() {
            SelectObject(dis.hDC, old_font);
        }
        Some(1)
    }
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
    if unsafe { IsWindowEnabled(hwnd_main) == 0 } || with_state(|s| s.modal_open).unwrap_or(false) {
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
                _ => {}
            }
        }
    }
    false
}
