//! QuickCard メインウィンドウ・イベント処理・レイアウト・ショートカット。

mod actions;
mod menu;
mod view;

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, DeleteObject, DrawTextW, FillRect, GetMonitorInfoW, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ICC_BAR_CLASSES, ICC_LISTVIEW_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx, LVCOLUMNW, LVHITTESTINFO, NMHDR, NMITEMACTIVATE, NMLISTVIEW,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_F2, VK_MENU,
    VK_RETURN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, DrawMenuBar, GetClientRect,
    GetCursorPos, GetLastActivePopup, GetMessageW, GetWindowPlacement, GetWindowRect, IDC_ARROW,
    IsDialogMessageW, IsIconic, KillTimer, LoadCursorW, MINMAXINFO, MSG, MoveWindow,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetForegroundWindow, SetMenu, SetTimer,
    ShowWindow, TranslateMessage, WINDOWPLACEMENT, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU,
    WM_CREATE, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_DPICHANGED, WM_DRAWITEM, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_NCDESTROY,
    WM_NOTIFY, WM_SETICON, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOLORCHANGE, WM_TIMER, WNDCLASSEXW,
    WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE,
};

use quickcard::config::{
    COLUMN_COUNT, DEFAULT_COLUMN_WIDTHS_DIP, MIN_WINDOW_HEIGHT_DIP, MIN_WINDOW_WIDTH_DIP,
    WindowConfig, clamp_rect_to_work_area, save_config,
};
use quickcard::filter::ALL_CATEGORIES_ID;
use quickcard::model::{SortKey, SortOrder};

use self::actions::{
    action_check_all_visible, action_edit_contact, action_set_sort, persist_config_if_writable,
};
use self::menu::{build_menu_bar, dispatch_command, show_context_menu, sync_menu_states};
use self::view::{
    empty_list_message, focused_list_row, format_main_title, refresh_category_combo,
    refresh_list_and_status, refresh_status_only, update_main_title,
};
use super::dialogs::modal::is_focused_combobox_dropped;
use super::ffi_ext::*;
use super::helpers::{
    create_combobox, create_label, create_single_line_edit, get_window_dpi, get_window_text,
    scale_dpi, send_set_font, set_edit_cue_banner, set_window_text, unscale_dpi, with_wide,
};
use super::listview::{
    apply_listview_theme, handle_listview_custom_draw, install_listview_subclass, is_repopulating,
};
use super::state::*;
use super::theme::{
    apply_control_theme, apply_dwm_dark_mode, apply_standard_control_theme,
    clear_paint_theme_and_destroy, create_ui_font, destroy_icons, extract_app_icons,
    get_paint_theme, rebuild_paint_theme,
};

const SUBCLASS_ID_SEARCH: usize = 0x51C0_0002;
const LVS_REPORT_STYLE: u32 = 0x0001;
const LVS_SINGLESEL_STYLE: u32 = 0x0004;
const LVS_SHOWSELALWAYS_STYLE: u32 = 0x0008;
const SBARS_SIZEGRIP: u32 = 0x0100;
const ICON_SMALL_TYPE: usize = 0;
const ICON_BIG_TYPE: usize = 1;

thread_local! {
    static SUPPRESS_SEARCH_CHANGE: Cell<bool> = const { Cell::new(false) };
    static LAST_DPI: Cell<u32> = const { Cell::new(96) };
}

const COLUMN_HEADERS: [&str; COLUMN_COUNT] = [
    "名前",
    "フリガナ",
    "メールアドレス",
    "電話番号",
    "郵便番号",
    "住所",
    "カテゴリー",
];

fn relayout_main_window(hwnd: HWND) {
    let Some(handles) = with_ui(|u| {
        (
            u.hwnd_cat_label,
            u.hwnd_cat_combo,
            u.hwnd_search_label,
            u.hwnd_search_edit,
            u.hwnd_list,
            u.hwnd_status,
        )
    }) else {
        return;
    };
    let (h_cat_lbl, h_cat_cb, h_srch_lbl, h_srch_edit, h_list, h_status) = handles;
    let mut rc: RECT = unsafe { core::mem::zeroed() };
    unsafe {
        GetClientRect(hwnd, &raw mut rc);
    }
    let cw = (rc.right - rc.left).max(100);
    let ch = (rc.bottom - rc.top).max(100);
    let dpi = get_window_dpi(hwnd);

    let pad = scale_dpi(10, dpi);
    let bar_h = scale_dpi(26, dpi);
    let ctrl_h = scale_dpi(24, dpi);
    let status_h = scale_dpi(24, dpi);

    let cat_lbl_w = scale_dpi(128, dpi);
    let cat_cb_w = scale_dpi(164, dpi);
    let srch_lbl_w = scale_dpi(64, dpi);
    let mut x = pad;
    let top_y = pad;

    unsafe {
        MoveWindow(h_cat_lbl, x, top_y, cat_lbl_w, ctrl_h, 1);
        x += cat_lbl_w + scale_dpi(4, dpi);
        MoveWindow(h_cat_cb, x, top_y, cat_cb_w, scale_dpi(220, dpi), 1);
        x += cat_cb_w + scale_dpi(16, dpi);
        MoveWindow(h_srch_lbl, x, top_y, srch_lbl_w, ctrl_h, 1);
        x += srch_lbl_w + scale_dpi(4, dpi);
        let edit_w = (cw - x - pad).max(80);
        MoveWindow(h_srch_edit, x, top_y, edit_w, ctrl_h, 1);

        let list_y = top_y + bar_h + pad;
        let list_h = (ch - list_y - status_h).max(40);
        MoveWindow(h_list, 0, list_y, cw, list_h, 1);

        MoveWindow(h_status, 0, ch - status_h, cw, status_h, 1);
        let w1 = (cw * 17 / 100).clamp(scale_dpi(110, dpi), scale_dpi(190, dpi));
        let w2 = (cw * 30 / 100).clamp(scale_dpi(170, dpi), scale_dpi(360, dpi));
        let w3 = (cw * 23 / 100).clamp(scale_dpi(140, dpi), scale_dpi(270, dpi));
        let p1 = w1.min(cw / 4);
        let p2 = (p1 + w2).min(cw * 62 / 100);
        let p3 = (p2 + w3).min(cw * 82 / 100);
        let parts: [i32; 4] = [p1, p2, p3, -1];
        SendMessageW(h_status, SB_SETPARTS, 4, parts.as_ptr() as LPARAM);
    }
}

fn apply_all_themes(hwnd: HWND) {
    let font = with_ui(|u| u.font).unwrap_or(null_mut());
    let dpi = get_window_dpi(hwnd);
    let theme = rebuild_paint_theme(font, dpi);
    apply_dwm_dark_mode(hwnd, theme.dark);
    if let Some((h_cat_cb, h_srch_edit, h_list, h_status)) = with_ui(|u| {
        (
            u.hwnd_cat_combo,
            u.hwnd_search_edit,
            u.hwnd_list,
            u.hwnd_status,
        )
    }) {
        apply_standard_control_theme(h_cat_cb, false);
        apply_standard_control_theme(h_srch_edit, false);
        apply_listview_theme(h_list);
        if theme.high_contrast {
            apply_control_theme(h_status, None);
            unsafe {
                SendMessageW(h_status, SB_SETBKCOLOR, 0, CLR_NONE as LPARAM);
            }
        } else if theme.dark {
            apply_control_theme(h_status, Some(""));
            unsafe {
                SendMessageW(h_status, SB_SETBKCOLOR, 0, theme.header_bg_color as LPARAM);
            }
        } else {
            apply_control_theme(h_status, Some("Explorer"));
            unsafe {
                SendMessageW(h_status, SB_SETBKCOLOR, 0, CLR_NONE as LPARAM);
            }
        }
        unsafe {
            InvalidateRect(hwnd, null(), 1);
            InvalidateRect(h_list, null(), 1);
            InvalidateRect(h_status, null(), 1);
        }
    }
    refresh_status_only(None, false);
}

fn save_window_config_on_close(hwnd: HWND) {
    let prep = with_state(|s| {
        if s.read_only {
            None
        } else {
            Some((s.config_path.clone(), s.config.clone()))
        }
    })
    .flatten();
    let Some((cfg_path, mut cfg)) = prep else {
        return;
    };
    let dpi = get_window_dpi(hwnd);
    unsafe {
        let mut wp: WINDOWPLACEMENT = core::mem::zeroed();
        wp.length = core::mem::size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(hwnd, &raw mut wp) != 0 {
            let maximized =
                wp.showCmd == SW_SHOWMAXIMIZED as u32 || (wp.flags & WPF_RESTORETOMAXIMIZED) != 0;
            cfg.window.maximized = maximized;
            let mut rc = wp.rcNormalPosition;
            if wp.showCmd == SW_SHOWNORMAL as u32 {
                // 通常表示時はスクリーン座標をそのまま保存し、上/左タスクバー環境でのドリフトを防ぐ
                let mut wr: RECT = core::mem::zeroed();
                if GetWindowRect(hwnd, &raw mut wr) != 0 {
                    rc = wr;
                }
            } else {
                // 最小化・最大化時の rcNormalPosition はワークスペース座標のため、
                // モニターのワークエリア原点オフセットを加算してスクリーン座標へ補正する
                let hmon = MonitorFromRect(&raw const rc, MONITOR_DEFAULTTONEAREST);
                let mut mi: MONITORINFO = core::mem::zeroed();
                mi.cbSize = core::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(hmon, &raw mut mi) != 0 {
                    let dx = mi.rcWork.left - mi.rcMonitor.left;
                    let dy = mi.rcWork.top - mi.rcMonitor.top;
                    rc.left += dx;
                    rc.right += dx;
                    rc.top += dy;
                    rc.bottom += dy;
                }
            }
            cfg.window.x = Some(rc.left);
            cfg.window.y = Some(rc.top);
            cfg.window.width_dip = unscale_dpi(rc.right - rc.left, dpi);
            cfg.window.height_dip = unscale_dpi(rc.bottom - rc.top, dpi);
        }
    }
    if let Some(hwnd_list) = with_ui(|u| u.hwnd_list) {
        let mut widths = Vec::with_capacity(COLUMN_COUNT);
        for col in 0..COLUMN_COUNT {
            let px = unsafe { SendMessageW(hwnd_list, LVM_GETCOLUMNWIDTH, col, 0) } as i32;
            widths.push(unscale_dpi(px, dpi));
        }
        cfg.view.column_widths_dip = widths;
    }
    let _ = save_config(&cfg_path, &cfg);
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
                    super::uia::announce(main, msg);
                }
                return 0;
            }
        }
        DefSubclassProc(hwnd, msg, w_param, l_param)
    }));
    res.unwrap_or_else(|_| unsafe { DefSubclassProc(hwnd, msg, w_param, l_param) })
}

unsafe fn handle_wm_create(hwnd: HWND) -> LRESULT {
    unsafe {
        let dpi = get_window_dpi(hwnd);
        LAST_DPI.with(|c| c.set(dpi));
        let font = create_ui_font(dpi);
        let _ = rebuild_paint_theme(font, dpi);
        let (icon_large, icon_small) = extract_app_icons(dpi);
        if !icon_large.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG_TYPE, icon_large as LPARAM);
        }
        if !icon_small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL_TYPE, icon_small as LPARAM);
        }
        let h_inst = GetModuleHandleW(null());

        let h_cat_lbl = create_label(hwnd, "表示カテゴリー(&G):", (0, 0, 10, 10), IDC_CAT_LABEL);
        send_set_font(h_cat_lbl, font);
        let h_cat_cb = create_combobox(hwnd, (0, 0, 10, 10), IDC_CAT_COMBO, false);

        let h_srch_lbl = create_label(hwnd, "検索(&S):", (0, 0, 10, 10), IDC_SEARCH_LABEL);
        send_set_font(h_srch_lbl, font);
        let h_srch_edit = create_single_line_edit(hwnd, (0, 0, 10, 10), IDC_SEARCH_EDIT, "");
        set_edit_cue_banner(h_srch_edit, "名前・フリガナ・メール・住所で検索");
        let _ = SetWindowSubclass(
            h_srch_edit,
            Some(search_edit_subclass_proc),
            SUBCLASS_ID_SEARCH,
            0,
        );

        let h_list = with_wide("SysListView32", |cls| {
            CreateWindowExW(
                WS_EX_CLIENTEDGE,
                cls,
                null(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_TABSTOP
                    | WS_CLIPSIBLINGS
                    | LVS_REPORT_STYLE
                    | LVS_SINGLESEL_STYLE
                    | LVS_SHOWSELALWAYS_STYLE,
                0,
                0,
                10,
                10,
                hwnd,
                IDC_LIST as _,
                h_inst,
                null(),
            )
        });
        SendMessageW(
            h_list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as LPARAM,
        );
        send_set_font(h_list, font);

        let widths = with_state(|s| s.config.view.column_widths_dip.clone())
            .unwrap_or_else(|| DEFAULT_COLUMN_WIDTHS_DIP.to_vec());
        for (idx, title) in COLUMN_HEADERS.iter().enumerate() {
            let w_dip = widths.get(idx).copied().unwrap_or(140);
            with_wide(title, |p| {
                let mut col: LVCOLUMNW = core::mem::zeroed();
                col.mask = LVCF_FMT | LVCF_WIDTH | LVCF_TEXT | LVCF_SUBITEM;
                col.fmt = LVCFMT_LEFT;
                col.cx = scale_dpi(w_dip, dpi);
                col.pszText = p.cast_mut();
                col.iSubItem = idx as i32;
                SendMessageW(h_list, LVM_INSERTCOLUMNW, idx, (&raw const col) as LPARAM);
            });
        }
        install_listview_subclass(h_list);

        let h_status = with_wide("msctls_statusbar32", |cls| {
            CreateWindowExW(
                0,
                cls,
                null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | SBARS_SIZEGRIP,
                0,
                0,
                10,
                10,
                hwnd,
                IDC_STATUS as _,
                h_inst,
                null(),
            )
        });
        send_set_font(h_status, font);

        let hmenu = build_menu_bar();
        UI.with(|u| {
            *u.borrow_mut() = Some(UiHandles {
                hwnd_main: hwnd,
                hwnd_cat_label: h_cat_lbl,
                hwnd_cat_combo: h_cat_cb,
                hwnd_search_label: h_srch_lbl,
                hwnd_search_edit: h_srch_edit,
                hwnd_list: h_list,
                hwnd_status: h_status,
                hmenu,
                font,
                icon_large,
                icon_small,
            });
        });
        0
    }
}

unsafe fn handle_wm_drawitem(l_param: LPARAM) -> Option<LRESULT> {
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

unsafe fn handle_wm_notify(hwnd: HWND, l_param: LPARAM) -> Option<LRESULT> {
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
                    if let Some(&idx) = s.visible_indices.get(lv.iItem as usize) {
                        let id = s.book.contacts[idx].id.clone();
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

unsafe fn handle_wm_dpi_changed(hwnd: HWND, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    unsafe {
        let new_dpi = (hiword(w_param) as u32).max(96);
        let old_dpi = LAST_DPI.with(|c| c.replace(new_dpi)).max(96);
        let new_font = create_ui_font(new_dpi);
        let (new_large, new_small) = extract_app_icons(new_dpi);
        let old = with_ui_mut(|u| {
            let old_f = u.font;
            let old_l = u.icon_large;
            let old_s = u.icon_small;
            u.font = new_font;
            u.icon_large = new_large;
            u.icon_small = new_small;
            for h in [
                u.hwnd_cat_label,
                u.hwnd_cat_combo,
                u.hwnd_search_label,
                u.hwnd_search_edit,
                u.hwnd_list,
                u.hwnd_status,
            ] {
                send_set_font(h, new_font);
            }
            (old_f, old_l, old_s, u.hwnd_list)
        });
        if !new_large.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG_TYPE, new_large as LPARAM);
        }
        if !new_small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL_TYPE, new_small as LPARAM);
        }
        apply_all_themes(hwnd);
        if let Some((old_f, old_l, old_s, hwnd_list)) = old {
            if !hwnd_list.is_null() && old_dpi != new_dpi {
                for col in 0..COLUMN_COUNT {
                    let old_px = SendMessageW(hwnd_list, LVM_GETCOLUMNWIDTH, col, 0) as i32;
                    let dip = unscale_dpi(old_px, old_dpi);
                    let new_px = scale_dpi(dip, new_dpi);
                    SendMessageW(hwnd_list, LVM_SETCOLUMNWIDTH, col, new_px as LPARAM);
                }
            }
            if !old_f.is_null() {
                DeleteObject(old_f.cast());
            }
            destroy_icons(old_l, old_s);
        }
        if l_param != 0 {
            let rc = &*(l_param as *const RECT);
            MoveWindow(
                hwnd,
                rc.left,
                rc.top,
                rc.right - rc.left,
                rc.bottom - rc.top,
                1,
            );
        }
        relayout_main_window(hwnd);
        0
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    let res = catch_unwind(AssertUnwindSafe(|| unsafe {
        let activate_msg = with_state(|s| s.activate_msg).unwrap_or(0);
        if activate_msg != 0 && msg == activate_msg {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            let target = GetLastActivePopup(hwnd);
            SetForegroundWindow(if !target.is_null() { target } else { hwnd });
            return 0;
        }

        match msg {
            WM_CREATE => handle_wm_create(hwnd),
            WM_GETMINMAXINFO => {
                if l_param != 0 {
                    let dpi = get_window_dpi(hwnd);
                    let mmi = &mut *(l_param as *mut MINMAXINFO);
                    mmi.ptMinTrackSize.x = scale_dpi(MIN_WINDOW_WIDTH_DIP, dpi);
                    mmi.ptMinTrackSize.y = scale_dpi(MIN_WINDOW_HEIGHT_DIP, dpi);
                }
                0
            }
            WM_SIZE => {
                relayout_main_window(hwnd);
                0
            }
            WM_ERASEBKGND => {
                let theme = get_paint_theme();
                if !theme.bg_brush.is_null() {
                    let mut rc: RECT = core::mem::zeroed();
                    GetClientRect(hwnd, &raw mut rc);
                    FillRect(w_param as _, &raw const rc, theme.bg_brush);
                    return 1;
                }
                DefWindowProcW(hwnd, msg, w_param, l_param)
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let theme = get_paint_theme();
                if theme.high_contrast {
                    return DefWindowProcW(hwnd, msg, w_param, l_param);
                }
                SetTextColor(w_param as _, theme.text_color);
                SetBkColor(w_param as _, theme.bg_color);
                theme.bg_brush as LRESULT
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let theme = get_paint_theme();
                if theme.high_contrast {
                    return DefWindowProcW(hwnd, msg, w_param, l_param);
                }
                SetTextColor(w_param as _, theme.text_color);
                SetBkColor(w_param as _, theme.input_bg_color);
                theme.input_bg_brush as LRESULT
            }
            WM_DRAWITEM => handle_wm_drawitem(l_param)
                .unwrap_or_else(|| DefWindowProcW(hwnd, msg, w_param, l_param)),
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                if id == IDC_CAT_COMBO as u16 && code == CBN_SELCHANGE {
                    if let Some(h_cb) = with_ui(|u| u.hwnd_cat_combo) {
                        let sel = SendMessageW(h_cb, CB_GETCURSEL, 0, 0);
                        let _ = with_state_mut(|s| {
                            let new_cat = if sel <= 0 {
                                ALL_CATEGORIES_ID.to_string()
                            } else {
                                s.book
                                    .categories
                                    .get((sel - 1) as usize)
                                    .map(|c| c.id.clone())
                                    .unwrap_or_else(|| ALL_CATEGORIES_ID.to_string())
                            };
                            s.current_category_id = new_cat.clone();
                            s.config.view.last_category_id = new_cat;
                        });
                        refresh_list_and_status(None, true);
                        persist_config_if_writable();
                    }
                    return 0;
                }
                if id == IDC_SEARCH_EDIT as u16 {
                    if code == EN_CHANGE && !SUPPRESS_SEARCH_CHANGE.with(Cell::get) {
                        SetTimer(hwnd, IDT_SEARCH_DEBOUNCE, SEARCH_DEBOUNCE_MS, None);
                    }
                    return 0;
                }
                if id == IDC_CAT_COMBO as u16 {
                    return 0;
                }
                dispatch_command(hwnd, id);
                0
            }
            WM_TIMER => {
                if w_param == IDT_SEARCH_DEBOUNCE {
                    KillTimer(hwnd, IDT_SEARCH_DEBOUNCE);
                    let q = with_ui(|u| get_window_text(u.hwnd_search_edit)).unwrap_or_default();
                    let _ = with_state_mut(|s| s.search_query = q);
                    refresh_list_and_status(None, true);
                    return 0;
                }
                DefWindowProcW(hwnd, msg, w_param, l_param)
            }
            WM_NOTIFY => handle_wm_notify(hwnd, l_param)
                .unwrap_or_else(|| DefWindowProcW(hwnd, msg, w_param, l_param)),
            WM_CONTEXTMENU => {
                let target = w_param as HWND;
                let hwnd_list = with_ui(|u| u.hwnd_list).unwrap_or(null_mut());
                if target == hwnd_list {
                    let mut pt = POINT {
                        x: lparam_x(l_param),
                        y: lparam_y(l_param),
                    };
                    if pt.x == -1 && pt.y == -1 {
                        // キーボード（Shift+F10 / Apps）: 選択行を可視化したうえでクライアント内座標にクランプ表示
                        let mut positioned = false;
                        if let Some(row) = focused_list_row(hwnd_list) {
                            SendMessageW(hwnd_list, LVM_ENSUREVISIBLE, row, 0);
                            let mut irc = RECT {
                                left: LVIR_BOUNDS,
                                top: 0,
                                right: 0,
                                bottom: 0,
                            };
                            let mut crc: RECT = core::mem::zeroed();
                            if SendMessageW(
                                hwnd_list,
                                LVM_GETITEMRECT,
                                row,
                                (&raw mut irc) as LPARAM,
                            ) != 0
                                && GetClientRect(hwnd_list, &raw mut crc) != 0
                            {
                                let max_x = (crc.right - 8).max(crc.left);
                                let max_y = (crc.bottom - 8).max(crc.top);
                                let mut anchor = POINT {
                                    x: (irc.left + 32).clamp(crc.left, max_x),
                                    y: irc.bottom.clamp(crc.top, max_y),
                                };
                                if ClientToScreen(hwnd_list, &raw mut anchor) != 0 {
                                    pt = anchor;
                                    positioned = true;
                                }
                            }
                        }
                        if !positioned {
                            let mut rc: RECT = core::mem::zeroed();
                            if GetWindowRect(hwnd_list, &raw mut rc) != 0 {
                                pt.x = rc.left + 40;
                                pt.y = rc.top + 40;
                            } else {
                                GetCursorPos(&raw mut pt);
                            }
                        }
                    }
                    show_context_menu(hwnd, pt);
                    return 0;
                }
                DefWindowProcW(hwnd, msg, w_param, l_param)
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
                apply_all_themes(hwnd);
                0
            }
            WM_DPICHANGED => handle_wm_dpi_changed(hwnd, w_param, l_param),
            WM_CLOSE => {
                if with_state(|s| s.modal_open).unwrap_or(false) {
                    return 0;
                }
                KillTimer(hwnd, IDT_SEARCH_DEBOUNCE);
                save_window_config_on_close(hwnd);
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                let handles = UI.with(|u| u.borrow_mut().take());
                // パスワード等の機密情報を終了時に即座に Drop・ゼロ消去する
                let _ = STATE.with(|s| s.borrow_mut().take());
                clear_paint_theme_and_destroy();
                if let Some(h) = handles {
                    if !h.font.is_null() {
                        DeleteObject(h.font.cast());
                    }
                    destroy_icons(h.icon_large, h.icon_small);
                }
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

fn handle_global_shortcuts(hwnd_main: HWND, msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN {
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

pub(crate) fn run_main_window(class_name: &str, init_state: AppState) -> i32 {
    let initial_win = init_state.config.window.clone();
    let initial_ro = init_state.read_only;
    let initial_enc = init_state.encryption_password.is_some();
    STATE.with(|s| *s.borrow_mut() = Some(init_state));

    let icc = INITCOMMONCONTROLSEX {
        dwSize: core::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES | ICC_BAR_CLASSES,
    };
    unsafe {
        InitCommonControlsEx(&raw const icc);
        let h_inst = GetModuleHandleW(null());
        let (x, y, w, h) = compute_initial_window_rect(&initial_win);
        let title = format_main_title(initial_ro, initial_enc);

        let hwnd = with_wide(class_name, |cls| {
            let wc = WNDCLASSEXW {
                cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(main_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: h_inst,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: cls,
                hIconSm: null_mut(),
            };
            RegisterClassExW(&raw const wc);
            with_wide(&title, |t| {
                CreateWindowExW(
                    0,
                    cls,
                    t,
                    WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                    x,
                    y,
                    w,
                    h,
                    null_mut(),
                    null_mut(),
                    h_inst,
                    null(),
                )
            })
        });
        if hwnd.is_null() {
            return 1;
        }

        // SetMenu / DrawMenuBar は借用外で実行し、直後に再レイアウトを明示実行
        if let Some(hmenu) = with_ui(|u| u.hmenu)
            && !hmenu.is_null()
        {
            SetMenu(hwnd, hmenu);
            DrawMenuBar(hwnd);
        }
        apply_all_themes(hwnd);
        relayout_main_window(hwnd);
        update_main_title();
        refresh_category_combo();
        refresh_list_and_status(None, false);

        ShowWindow(
            hwnd,
            if initial_win.maximized {
                SW_SHOWMAXIMIZED
            } else {
                SW_SHOWNORMAL
            },
        );
        if let Some(hwnd_list) = with_ui(|u| u.hwnd_list) {
            SetFocus(hwnd_list);
        }

        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&raw mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN
                && (msg.wParam == VK_RETURN as usize || msg.wParam == VK_ESCAPE as usize)
                && is_focused_combobox_dropped()
            {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
                continue;
            }
            if handle_global_shortcuts(hwnd, &msg) {
                continue;
            }
            if IsDialogMessageW(hwnd, &raw mut msg) == 0 {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
        msg.wParam as i32
    }
}

fn compute_initial_window_rect(win: &WindowConfig) -> (i32, i32, i32, i32) {
    let sys_dpi = unsafe {
        let d = GetDpiForSystem();
        if d == 0 { 96 } else { d }
    };
    let w = scale_dpi(win.width_dip.max(MIN_WINDOW_WIDTH_DIP), sys_dpi);
    let h = scale_dpi(win.height_dip.max(MIN_WINDOW_HEIGHT_DIP), sys_dpi);
    let (raw_x, raw_y) = match (win.x, win.y) {
        (Some(x), Some(y)) => (x, y),
        _ => (120, 80),
    };
    let probe = RECT {
        left: raw_x,
        top: raw_y,
        right: raw_x + w,
        bottom: raw_y + h,
    };
    unsafe {
        let hmon = MonitorFromRect(&raw const probe, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = core::mem::zeroed();
        mi.cbSize = core::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &raw mut mi) != 0 {
            clamp_rect_to_work_area(
                (raw_x, raw_y, w, h),
                (
                    mi.rcWork.left,
                    mi.rcWork.top,
                    mi.rcWork.right,
                    mi.rcWork.bottom,
                ),
            )
        } else {
            (raw_x, raw_y, w, h)
        }
    }
}
