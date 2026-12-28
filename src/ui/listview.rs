//! ListView 補助（再構築再入ガード・テーマ・ダークモードヘッダー描画・ゼブラ・空状態描画）。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DrawTextW, FillRect, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{HDITEMW, NMCUSTOMDRAW, NMHDR, NMLVCUSTOMDRAW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, SendMessageW, WM_NCDESTROY, WM_NOTIFY,
};

use quickcard::model::{SortKey, SortOrder};

use super::ffi_ext::*;
use super::helpers::with_wide;
use super::theme::{apply_control_theme, get_paint_theme};

const SUBCLASS_ID_LISTVIEW: usize = 0x51C0_0001;

thread_local! {
    static REPOPULATING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) struct RepopulatingGuard;

impl RepopulatingGuard {
    pub(crate) fn enter() -> Self {
        REPOPULATING.with(|c| c.set(true));
        Self
    }
}

impl Drop for RepopulatingGuard {
    fn drop(&mut self) {
        REPOPULATING.with(|c| c.set(false));
    }
}

pub(crate) fn is_repopulating() -> bool {
    REPOPULATING.with(Cell::get)
}

pub(crate) fn install_listview_subclass(hwnd_list: HWND) {
    if hwnd_list.is_null() {
        return;
    }
    unsafe {
        let _ = SetWindowSubclass(
            hwnd_list,
            Some(listview_subclass_proc),
            SUBCLASS_ID_LISTVIEW,
            0,
        );
    }
}

pub(crate) fn apply_listview_theme(hwnd_list: HWND) {
    if hwnd_list.is_null() {
        return;
    }
    let theme = get_paint_theme();
    let hwnd_header = unsafe { SendMessageW(hwnd_list, LVM_GETHEADER, 0, 0) } as HWND;
    if theme.high_contrast {
        apply_control_theme(hwnd_list, None);
        apply_control_theme(hwnd_header, None);
    } else if theme.dark {
        apply_control_theme(hwnd_list, Some("DarkMode_Explorer"));
        apply_control_theme(hwnd_header, Some("DarkMode_ItemsView"));
    } else {
        apply_control_theme(hwnd_list, Some("Explorer"));
        apply_control_theme(hwnd_header, Some("Explorer"));
    }
    unsafe {
        SendMessageW(hwnd_list, LVM_SETBKCOLOR, 0, theme.input_bg_color as LPARAM);
        SendMessageW(
            hwnd_list,
            LVM_SETTEXTBKCOLOR,
            0,
            theme.input_bg_color as LPARAM,
        );
        SendMessageW(hwnd_list, LVM_SETTEXTCOLOR, 0, theme.text_color as LPARAM);
    }
}

pub(crate) fn set_listview_empty_text(hwnd_list: HWND, text: &str) {
    if hwnd_list.is_null() {
        return;
    }
    with_wide(text, |ptr| unsafe {
        SendMessageW(hwnd_list, LVM_SETEMPTYTEXT, 0, ptr as LPARAM);
    });
}

/// リストヘッダーのソート矢印を更新する（登録順時は全列クリア）。
pub(crate) fn update_header_sort_arrows(
    hwnd_list: HWND,
    sort_key: SortKey,
    sort_order: SortOrder,
    column_count: usize,
) {
    if hwnd_list.is_null() {
        return;
    }
    let hwnd_header = unsafe { SendMessageW(hwnd_list, LVM_GETHEADER, 0, 0) } as HWND;
    if hwnd_header.is_null() {
        return;
    }
    let target_col = match sort_key {
        SortKey::Name => Some(0usize),
        SortKey::Kana => Some(1usize),
        SortKey::CreatedAt => None,
    };
    for col in 0..column_count {
        let mut hdi: HDITEMW = unsafe { core::mem::zeroed() };
        hdi.mask = HDI_FORMAT;
        let ok = unsafe { SendMessageW(hwnd_header, HDM_GETITEMW, col, (&raw mut hdi) as LPARAM) };
        if ok != 0 {
            hdi.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
            if target_col == Some(col) {
                hdi.fmt |= match sort_order {
                    SortOrder::Asc => HDF_SORTUP,
                    SortOrder::Desc => HDF_SORTDOWN,
                };
            }
            unsafe {
                SendMessageW(hwnd_header, HDM_SETITEMW, col, (&raw const hdi) as LPARAM);
            }
        }
    }
}

/// ListView の `NM_CUSTOMDRAW`（ゼブラ背景＋空状態案内描画）を処理する。
pub(crate) fn handle_listview_custom_draw(
    hwnd_list: HWND,
    l_param: LPARAM,
    empty_message: &str,
) -> isize {
    let theme = get_paint_theme();
    let lvcd = unsafe { &mut *(l_param as *mut NMLVCUSTOMDRAW) };
    match lvcd.nmcd.dwDrawStage {
        CDDS_PREPAINT => CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT,
        CDDS_ITEMPREPAINT => {
            if !theme.high_contrast && (lvcd.nmcd.uItemState & CDIS_SELECTED) == 0 {
                let row = lvcd.nmcd.dwItemSpec;
                let bg = if row.is_multiple_of(2) {
                    theme.row_even_color
                } else {
                    theme.row_odd_color
                };
                lvcd.clrText = theme.text_color;
                lvcd.clrTextBk = bg;
            }
            CDRF_DODEFAULT
        }
        CDDS_POSTPAINT => {
            let count = unsafe { SendMessageW(hwnd_list, LVM_GETITEMCOUNT, 0, 0) };
            if count == 0 && !empty_message.is_empty() {
                draw_empty_overlay(hwnd_list, lvcd.nmcd.hdc, empty_message);
            }
            CDRF_DODEFAULT
        }
        _ => CDRF_DODEFAULT,
    }
}

fn draw_empty_overlay(hwnd_list: HWND, hdc: windows_sys::Win32::Graphics::Gdi::HDC, message: &str) {
    let theme = get_paint_theme();
    let mut rc: RECT = unsafe { core::mem::zeroed() };
    unsafe {
        GetClientRect(hwnd_list, &raw mut rc);
    }
    let hwnd_header = unsafe { SendMessageW(hwnd_list, LVM_GETHEADER, 0, 0) } as HWND;
    if !hwnd_header.is_null() {
        let mut hrc: RECT = unsafe { core::mem::zeroed() };
        unsafe {
            GetWindowRect(hwnd_header, &raw mut hrc);
        }
        let header_h = (hrc.bottom - hrc.top).max(0);
        rc.top = (rc.top + header_h).min(rc.bottom);
    }
    unsafe {
        FillRect(hdc, &raw const rc, theme.input_bg_brush);
        let old_font = if !theme.font.is_null() {
            SelectObject(hdc, theme.font.cast())
        } else {
            null_mut()
        };
        SetBkMode(hdc, TRANSPARENT as i32);
        let pad_x = 24;
        let base_rc = RECT {
            left: (rc.left + pad_x).min(rc.right),
            top: rc.top,
            right: (rc.right - pad_x).max(rc.left),
            bottom: rc.bottom,
        };
        let (title, guide) = match message.split_once('\n') {
            Some((t, g)) => (t, Some(g)),
            None => (message, None),
        };
        let gap = 8;
        let title_h = with_wide(title, |ptr| {
            let mut calc = base_rc;
            DrawTextW(
                hdc,
                ptr,
                -1,
                &raw mut calc,
                DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT,
            )
            .max(0)
        });
        let guide_h = guide.map_or(0, |g| {
            with_wide(g, |ptr| {
                let mut calc = base_rc;
                DrawTextW(
                    hdc,
                    ptr,
                    -1,
                    &raw mut calc,
                    DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT,
                )
                .max(0)
            })
        });
        let total_h = title_h + if guide.is_some() { gap + guide_h } else { 0 };
        let avail_h = (base_rc.bottom - base_rc.top).max(0);
        let start_y = if total_h > 0 && total_h < avail_h {
            base_rc.top + (avail_h - total_h) / 2
        } else {
            base_rc.top
        };

        SetTextColor(hdc, theme.text_color);
        let mut title_rc = RECT {
            left: base_rc.left,
            top: start_y,
            right: base_rc.right,
            bottom: (start_y + title_h).min(base_rc.bottom),
        };
        with_wide(title, |ptr| {
            DrawTextW(
                hdc,
                ptr,
                -1,
                &raw mut title_rc,
                DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
            );
        });
        if let Some(g) = guide {
            SetTextColor(hdc, theme.muted_color);
            let guide_top = (start_y + title_h + gap).min(base_rc.bottom);
            let mut guide_rc = RECT {
                left: base_rc.left,
                top: guide_top,
                right: base_rc.right,
                bottom: (guide_top + guide_h).min(base_rc.bottom),
            };
            with_wide(g, |ptr| {
                DrawTextW(
                    hdc,
                    ptr,
                    -1,
                    &raw mut guide_rc,
                    DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
                );
            });
        }
        if !old_font.is_null() {
            SelectObject(hdc, old_font);
        }
    }
}

unsafe extern "system" fn listview_subclass_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
    id_subclass: usize,
    _ref_data: usize,
) -> isize {
    let result = catch_unwind(AssertUnwindSafe(|| unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(listview_subclass_proc), id_subclass);
            return DefSubclassProc(hwnd, msg, w_param, l_param);
        }
        if msg == WM_NOTIFY && l_param != 0 {
            let nm = &*(l_param as *const NMHDR);
            if nm.code == NM_CUSTOMDRAW {
                let theme = get_paint_theme();
                if theme.dark && !theme.high_contrast {
                    let cd = &*(l_param as *const NMCUSTOMDRAW);
                    match cd.dwDrawStage {
                        CDDS_PREPAINT => {
                            return CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT;
                        }
                        CDDS_ITEMPREPAINT => {
                            SetTextColor(cd.hdc, theme.text_color);
                            SetBkColor(cd.hdc, theme.header_bg_color);
                            return CDRF_NOTIFYPOSTPAINT;
                        }
                        CDDS_ITEMPOSTPAINT => {
                            if !theme.border_brush.is_null() {
                                let rc = cd.rc;
                                if rc.right > rc.left {
                                    let right_line = RECT {
                                        left: rc.right - 1,
                                        top: rc.top + 3,
                                        right: rc.right,
                                        bottom: (rc.bottom - 3).max(rc.top + 3),
                                    };
                                    FillRect(cd.hdc, &raw const right_line, theme.border_brush);
                                }
                            }
                            return CDRF_DODEFAULT;
                        }
                        CDDS_POSTPAINT => {
                            if !theme.border_brush.is_null() {
                                let mut hrc: RECT = core::mem::zeroed();
                                GetClientRect(nm.hwndFrom, &raw mut hrc);
                                if hrc.bottom > hrc.top {
                                    let bottom_line = RECT {
                                        left: hrc.left,
                                        top: hrc.bottom - 1,
                                        right: hrc.right,
                                        bottom: hrc.bottom,
                                    };
                                    FillRect(cd.hdc, &raw const bottom_line, theme.border_brush);
                                }
                            }
                            return CDRF_DODEFAULT;
                        }
                        _ => {}
                    }
                }
            }
        }
        DefSubclassProc(hwnd, msg, w_param, l_param)
    }));
    result.unwrap_or_else(|_| unsafe { DefSubclassProc(hwnd, msg, w_param, l_param) })
}
