//! メインウィンドウのレイアウト・テーマ適用・DPI 追従・位置サイズ保存復元。

use std::cell::Cell;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromRect,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowPlacement, GetWindowRect, MoveWindow, SendMessageW, WINDOWPLACEMENT,
    WM_SETICON,
};

use quickcard::config::{
    COLUMN_COUNT, MIN_WINDOW_HEIGHT_DIP, MIN_WINDOW_WIDTH_DIP, WindowConfig,
    clamp_rect_to_work_area, save_config,
};

use super::view::refresh_status_only;
use crate::ui::ffi_ext::*;
use crate::ui::helpers::{get_system_dpi, get_window_dpi, scale_dpi, send_set_font, unscale_dpi};
use crate::ui::listview::apply_listview_theme;
use crate::ui::state::{with_state, with_ui, with_ui_mut};
use crate::ui::theme::{
    apply_combobox_theme, apply_control_theme, apply_dwm_dark_mode, apply_standard_control_theme,
    create_ui_font, destroy_icons, extract_app_icons, rebuild_paint_theme,
};

pub(super) const ICON_SMALL_TYPE: usize = 0;
pub(super) const ICON_BIG_TYPE: usize = 1;

thread_local! {
    static LAST_DPI: Cell<u32> = const { Cell::new(96) };
}

pub(super) fn init_last_dpi(dpi: u32) {
    LAST_DPI.with(|c| c.set(dpi));
}

const TOOLBAR_PAD_DIP: i32 = 10;
const TOOLBAR_BAR_H_DIP: i32 = 26;
const TOOLBAR_LABEL_GAP_DIP: i32 = 6;
const TOOLBAR_GROUP_GAP_DIP: i32 = 12;
const SEARCH_LABEL_W_DIP: i32 = 54;
const SEARCH_EDIT_MIN_W_DIP: i32 = 120;
const SEARCH_EDIT_MAX_W_DIP: i32 = 280;
const CAT_LABEL_W_DIP: i32 = 118;
const CAT_COMBO_W_DIP: i32 = 148;
const SELECT_ALL_W_DIP: i32 = 116;

pub(super) fn toolbar_divider_y(hwnd: HWND) -> i32 {
    let dpi = get_window_dpi(hwnd);
    scale_dpi(TOOLBAR_PAD_DIP, dpi) * 2 + scale_dpi(TOOLBAR_BAR_H_DIP, dpi) - 1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ToolbarLayoutDip {
    search_lbl_x: i32,
    search_lbl_w: i32,
    search_edit_x: i32,
    search_edit_w: i32,
    cat_lbl_x: i32,
    cat_lbl_w: i32,
    cat_combo_x: i32,
    cat_combo_w: i32,
    select_all_x: i32,
    select_all_w: i32,
}

fn compute_toolbar_layout_dip(client_w_dip: i32) -> ToolbarLayoutDip {
    let fixed_w = TOOLBAR_PAD_DIP * 2
        + SEARCH_LABEL_W_DIP
        + TOOLBAR_LABEL_GAP_DIP
        + TOOLBAR_GROUP_GAP_DIP
        + CAT_LABEL_W_DIP
        + TOOLBAR_LABEL_GAP_DIP
        + CAT_COMBO_W_DIP
        + TOOLBAR_GROUP_GAP_DIP
        + SELECT_ALL_W_DIP;
    let search_edit_w =
        (client_w_dip - fixed_w).clamp(SEARCH_EDIT_MIN_W_DIP, SEARCH_EDIT_MAX_W_DIP);
    let search_lbl_x = TOOLBAR_PAD_DIP;
    let search_edit_x = search_lbl_x + SEARCH_LABEL_W_DIP + TOOLBAR_LABEL_GAP_DIP;
    let cat_lbl_x = search_edit_x + search_edit_w + TOOLBAR_GROUP_GAP_DIP;
    let cat_combo_x = cat_lbl_x + CAT_LABEL_W_DIP + TOOLBAR_LABEL_GAP_DIP;
    let select_all_x = cat_combo_x + CAT_COMBO_W_DIP + TOOLBAR_GROUP_GAP_DIP;
    ToolbarLayoutDip {
        search_lbl_x,
        search_lbl_w: SEARCH_LABEL_W_DIP,
        search_edit_x,
        search_edit_w,
        cat_lbl_x,
        cat_lbl_w: CAT_LABEL_W_DIP,
        cat_combo_x,
        cat_combo_w: CAT_COMBO_W_DIP,
        select_all_x,
        select_all_w: SELECT_ALL_W_DIP,
    }
}

pub(super) fn relayout_main_window(hwnd: HWND) {
    let Some(handles) = with_ui(|u| {
        (
            u.hwnd_search_label,
            u.hwnd_search_edit,
            u.hwnd_cat_label,
            u.hwnd_cat_combo,
            u.hwnd_select_all,
            u.hwnd_list,
            u.hwnd_status,
        )
    }) else {
        return;
    };
    let (h_srch_lbl, h_srch_edit, h_cat_lbl, h_cat_cb, h_select_all, h_list, h_status) = handles;
    let mut rc: RECT = unsafe { core::mem::zeroed() };
    unsafe {
        GetClientRect(hwnd, &raw mut rc);
    }
    let cw = (rc.right - rc.left).max(100);
    let ch = (rc.bottom - rc.top).max(100);
    let dpi = get_window_dpi(hwnd);

    let pad = scale_dpi(TOOLBAR_PAD_DIP, dpi);
    let bar_h = scale_dpi(TOOLBAR_BAR_H_DIP, dpi);
    let ctrl_h = scale_dpi(24, dpi);
    let status_h = scale_dpi(24, dpi);
    let top_y = pad;

    let tb = compute_toolbar_layout_dip(unscale_dpi(cw, dpi));

    unsafe {
        MoveWindow(
            h_srch_lbl,
            scale_dpi(tb.search_lbl_x, dpi),
            top_y,
            scale_dpi(tb.search_lbl_w, dpi),
            ctrl_h,
            1,
        );
        MoveWindow(
            h_srch_edit,
            scale_dpi(tb.search_edit_x, dpi),
            top_y,
            scale_dpi(tb.search_edit_w, dpi),
            ctrl_h,
            1,
        );
        MoveWindow(
            h_cat_lbl,
            scale_dpi(tb.cat_lbl_x, dpi),
            top_y,
            scale_dpi(tb.cat_lbl_w, dpi),
            ctrl_h,
            1,
        );
        MoveWindow(
            h_cat_cb,
            scale_dpi(tb.cat_combo_x, dpi),
            top_y,
            scale_dpi(tb.cat_combo_w, dpi),
            scale_dpi(220, dpi),
            1,
        );
        MoveWindow(
            h_select_all,
            scale_dpi(tb.select_all_x, dpi),
            top_y,
            scale_dpi(tb.select_all_w, dpi),
            ctrl_h,
            1,
        );

        let list_y = top_y + bar_h + pad;
        let list_h = (ch - list_y - status_h).max(40);
        MoveWindow(h_list, 0, list_y, cw, list_h, 1);

        let tb_rc = RECT {
            left: 0,
            top: 0,
            right: cw,
            bottom: list_y,
        };
        InvalidateRect(hwnd, &raw const tb_rc, 1);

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

pub(super) fn apply_all_themes(hwnd: HWND) {
    let font = with_ui(|u| u.font).unwrap_or(null_mut());
    let dpi = get_window_dpi(hwnd);
    let theme = rebuild_paint_theme(font, dpi);
    apply_dwm_dark_mode(hwnd, theme.dark);
    if let Some((h_cat_cb, h_srch_edit, h_select_all, h_list, h_status)) = with_ui(|u| {
        (
            u.hwnd_cat_combo,
            u.hwnd_search_edit,
            u.hwnd_select_all,
            u.hwnd_list,
            u.hwnd_status,
        )
    }) {
        apply_combobox_theme(h_cat_cb);
        apply_standard_control_theme(h_srch_edit, false);
        apply_standard_control_theme(h_select_all, true);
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
            InvalidateRect(h_cat_cb, null(), 1);
            InvalidateRect(h_select_all, null(), 1);
            InvalidateRect(h_list, null(), 1);
            InvalidateRect(h_status, null(), 1);
        }
    }
    refresh_status_only(None, false);
}

pub(super) fn save_window_config_on_close(hwnd: HWND) {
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

pub(super) unsafe fn handle_wm_dpi_changed(
    hwnd: HWND,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    unsafe {
        let new_dpi = (hiword(w_param) as u32).max(96);
        let old_dpi = LAST_DPI.with(|c| c.replace(new_dpi)).max(96);
        let new_font = create_ui_font(new_dpi);
        let (new_large, new_small) = extract_app_icons(new_dpi);
        let old = with_ui_mut(|u| {
            let old_f = if !new_font.is_null() {
                let prev = u.font;
                u.font = new_font;
                for h in [
                    u.hwnd_search_label,
                    u.hwnd_search_edit,
                    u.hwnd_cat_label,
                    u.hwnd_cat_combo,
                    u.hwnd_select_all,
                    u.hwnd_list,
                    u.hwnd_status,
                ] {
                    send_set_font(h, new_font);
                }
                prev
            } else {
                null_mut()
            };
            let old_l = if !new_large.is_null() {
                let prev = u.icon_large;
                u.icon_large = new_large;
                prev
            } else {
                null_mut()
            };
            let old_s = if !new_small.is_null() {
                let prev = u.icon_small;
                u.icon_small = new_small;
                prev
            } else {
                null_mut()
            };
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

pub(super) fn compute_initial_window_rect(win: &WindowConfig) -> (i32, i32, i32, i32) {
    let sys_dpi = get_system_dpi();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_toolbar_layout_fits_min_window_and_caps_search_width() {
        // 最小ウィンドウ幅 640 DIP 相当（非クライアント枠を除いたクライアント幅 624 DIP）
        let narrow = compute_toolbar_layout_dip(624);
        assert!(narrow.search_edit_w >= SEARCH_EDIT_MIN_W_DIP);
        assert!(narrow.search_edit_w <= SEARCH_EDIT_MAX_W_DIP);
        assert!(narrow.search_edit_x + narrow.search_edit_w < narrow.cat_lbl_x);
        assert!(narrow.cat_combo_x + narrow.cat_combo_w < narrow.select_all_x);
        assert!(narrow.select_all_x + narrow.select_all_w + TOOLBAR_PAD_DIP <= 624);

        // 既定ウィンドウ幅 960 DIP 相当（クライアント幅 944 DIP）および広幅（1900 DIP）
        let default_tb = compute_toolbar_layout_dip(944);
        assert_eq!(default_tb.search_edit_w, SEARCH_EDIT_MAX_W_DIP);
        let wide_tb = compute_toolbar_layout_dip(1900);
        assert_eq!(wide_tb.search_edit_w, SEARCH_EDIT_MAX_W_DIP);
        assert_eq!(wide_tb, default_tb);
    }
}
