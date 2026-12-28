//! テーマ・配色・DPI フォント・アイコン・再入安全テーマキャッシュ。

use std::cell::Cell;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{BOOL, HWND};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, CreateFontIndirectW, CreateFontW,
    CreateSolidBrush, DeleteObject, GetSysColor, HBRUSH, HFONT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, HICON, IMAGE_ICON, LoadImageW, NONCLIENTMETRICSW, SPI_GETHIGHCONTRAST,
    SPI_GETNONCLIENTMETRICS, SystemParametersInfoW,
};

use super::ffi_ext::*;
use super::helpers::{scale_dpi, with_wide};

/// ライトモード配色（WCAG 2.2 AA 4.5:1 以上）。
pub(crate) const CLR_LIGHT_BG: u32 = rgb(245, 246, 248);
pub(crate) const CLR_LIGHT_INPUT_BG: u32 = rgb(255, 255, 255);
pub(crate) const CLR_LIGHT_TEXT: u32 = rgb(24, 28, 34);
pub(crate) const CLR_LIGHT_MUTED: u32 = rgb(88, 96, 108);
pub(crate) const CLR_LIGHT_ROW_EVEN: u32 = rgb(255, 255, 255);
pub(crate) const CLR_LIGHT_ROW_ODD: u32 = rgb(246, 249, 252);
pub(crate) const CLR_LIGHT_HEADER_BG: u32 = rgb(238, 241, 245);
pub(crate) const CLR_LIGHT_BORDER: u32 = rgb(214, 220, 228);

/// ダークモード配色（WCAG 2.2 AA 4.5:1 以上）。
pub(crate) const CLR_DARK_BG: u32 = rgb(32, 32, 32);
pub(crate) const CLR_DARK_INPUT_BG: u32 = rgb(24, 26, 30);
pub(crate) const CLR_DARK_TEXT: u32 = rgb(240, 242, 245);
pub(crate) const CLR_DARK_MUTED: u32 = rgb(172, 180, 192);
pub(crate) const CLR_DARK_ROW_EVEN: u32 = rgb(26, 28, 32);
pub(crate) const CLR_DARK_ROW_ODD: u32 = rgb(35, 38, 44);
pub(crate) const CLR_DARK_HEADER_BG: u32 = rgb(44, 47, 54);
pub(crate) const CLR_DARK_BORDER: u32 = rgb(58, 63, 72);

#[derive(Clone, Copy)]
pub(crate) struct PaintThemeSnapshot {
    pub(crate) dark: bool,
    pub(crate) high_contrast: bool,
    pub(crate) bg_color: u32,
    pub(crate) input_bg_color: u32,
    pub(crate) text_color: u32,
    pub(crate) muted_color: u32,
    pub(crate) header_bg_color: u32,
    pub(crate) row_even_color: u32,
    pub(crate) row_odd_color: u32,
    pub(crate) bg_brush: HBRUSH,
    pub(crate) input_bg_brush: HBRUSH,
    pub(crate) header_bg_brush: HBRUSH,
    pub(crate) border_brush: HBRUSH,
    pub(crate) font: HFONT,
}

impl PaintThemeSnapshot {
    pub(crate) fn empty() -> Self {
        Self {
            dark: false,
            high_contrast: false,
            bg_color: CLR_LIGHT_BG,
            input_bg_color: CLR_LIGHT_INPUT_BG,
            text_color: CLR_LIGHT_TEXT,
            muted_color: CLR_LIGHT_MUTED,
            header_bg_color: CLR_LIGHT_HEADER_BG,
            row_even_color: CLR_LIGHT_ROW_EVEN,
            row_odd_color: CLR_LIGHT_ROW_ODD,
            bg_brush: null_mut(),
            input_bg_brush: null_mut(),
            header_bg_brush: null_mut(),
            border_brush: null_mut(),
            font: null_mut(),
        }
    }
}

thread_local! {
    static THEME_CACHE: Cell<PaintThemeSnapshot> = Cell::new(PaintThemeSnapshot::empty());
}

pub(crate) fn get_paint_theme() -> PaintThemeSnapshot {
    THEME_CACHE.with(Cell::get)
}

pub(crate) fn set_paint_theme(snap: PaintThemeSnapshot) {
    THEME_CACHE.with(|c| c.set(snap));
}

pub(crate) fn clear_paint_theme_and_destroy() {
    let old = get_paint_theme();
    set_paint_theme(PaintThemeSnapshot::empty());
    unsafe {
        if !old.bg_brush.is_null() {
            DeleteObject(old.bg_brush.cast());
        }
        if !old.input_bg_brush.is_null() {
            DeleteObject(old.input_bg_brush.cast());
        }
        if !old.header_bg_brush.is_null() {
            DeleteObject(old.header_bg_brush.cast());
        }
        if !old.border_brush.is_null() {
            DeleteObject(old.border_brush.cast());
        }
    }
}

pub(crate) fn rebuild_paint_theme(font: HFONT, _dpi: u32) -> PaintThemeSnapshot {
    let high_contrast = is_high_contrast();
    let dark = !high_contrast && is_system_dark_mode();
    let (
        bg_color,
        input_bg_color,
        text_color,
        muted_color,
        header_bg_color,
        border_color,
        row_even,
        row_odd,
    ) = if high_contrast {
        let win_bg = unsafe { GetSysColor(COLOR_WINDOW) };
        let win_fg = unsafe { GetSysColor(COLOR_WINDOWTEXT) };
        let btn_bg = unsafe { GetSysColor(COLOR_BTNFACE) };
        let btn_fg = unsafe { GetSysColor(COLOR_BTNTEXT) };
        (
            btn_bg, win_bg, win_fg, btn_fg, btn_bg, btn_fg, win_bg, win_bg,
        )
    } else if dark {
        (
            CLR_DARK_BG,
            CLR_DARK_INPUT_BG,
            CLR_DARK_TEXT,
            CLR_DARK_MUTED,
            CLR_DARK_HEADER_BG,
            CLR_DARK_BORDER,
            CLR_DARK_ROW_EVEN,
            CLR_DARK_ROW_ODD,
        )
    } else {
        (
            CLR_LIGHT_BG,
            CLR_LIGHT_INPUT_BG,
            CLR_LIGHT_TEXT,
            CLR_LIGHT_MUTED,
            CLR_LIGHT_HEADER_BG,
            CLR_LIGHT_BORDER,
            CLR_LIGHT_ROW_EVEN,
            CLR_LIGHT_ROW_ODD,
        )
    };

    let old = get_paint_theme();
    let snap = PaintThemeSnapshot {
        dark,
        high_contrast,
        bg_color,
        input_bg_color,
        text_color,
        muted_color,
        header_bg_color,
        row_even_color: row_even,
        row_odd_color: row_odd,
        bg_brush: unsafe { CreateSolidBrush(bg_color) },
        input_bg_brush: unsafe { CreateSolidBrush(input_bg_color) },
        header_bg_brush: unsafe { CreateSolidBrush(header_bg_color) },
        border_brush: unsafe { CreateSolidBrush(border_color) },
        font,
    };
    set_paint_theme(snap);
    unsafe {
        if !old.bg_brush.is_null() {
            DeleteObject(old.bg_brush.cast());
        }
        if !old.input_bg_brush.is_null() {
            DeleteObject(old.input_bg_brush.cast());
        }
        if !old.header_bg_brush.is_null() {
            DeleteObject(old.header_bg_brush.cast());
        }
        if !old.border_brush.is_null() {
            DeleteObject(old.border_brush.cast());
        }
    }
    snap
}

pub(crate) fn is_high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: core::mem::size_of::<HIGHCONTRASTW>() as u32,
        dwFlags: 0,
        lpszDefaultScheme: null_mut(),
    };
    let ok =
        unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0) };
    ok != 0 && (hc.dwFlags & HCF_HIGHCONTRASTON) != 0
}

pub(crate) fn is_system_dark_mode() -> bool {
    if is_high_contrast() {
        return false;
    }
    let mut val: u32 = 1;
    let mut size: u32 = core::mem::size_of::<u32>() as u32;
    let status = with_wide(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        |subkey| {
            with_wide("AppsUseLightTheme", |val_name| unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    subkey,
                    val_name,
                    RRF_RT_REG_DWORD,
                    null_mut(),
                    (&raw mut val).cast(),
                    &raw mut size,
                )
            })
        },
    );
    status == 0 && val == 0
}

pub(crate) fn apply_dwm_dark_mode(hwnd: HWND, dark: bool) {
    if hwnd.is_null() {
        return;
    }
    let val: BOOL = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const val).cast(),
            core::mem::size_of::<BOOL>() as u32,
        );
    }
}

pub(crate) fn apply_control_theme(hwnd: HWND, theme_name: Option<&str>) {
    if hwnd.is_null() {
        return;
    }
    match theme_name {
        Some("") => {
            with_wide("", |empty_ptr| unsafe {
                let _ = SetWindowTheme(hwnd, empty_ptr, empty_ptr);
            });
        }
        Some(name) => {
            with_wide(name, |theme_ptr| unsafe {
                let _ = SetWindowTheme(hwnd, theme_ptr, null());
            });
        }
        None => unsafe {
            let _ = SetWindowTheme(hwnd, null(), null());
        },
    }
}

/// テーマに応じた一般的な子コントロール（ボタン・エディット等）のテーマ設定。
pub(crate) fn apply_standard_control_theme(hwnd: HWND, is_checkbox_or_radio: bool) {
    let theme = get_paint_theme();
    if theme.high_contrast {
        apply_control_theme(hwnd, None);
    } else if theme.dark {
        if is_checkbox_or_radio {
            apply_control_theme(hwnd, Some(""));
        } else {
            apply_control_theme(hwnd, Some("DarkMode_Explorer"));
        }
    } else {
        apply_control_theme(hwnd, Some("Explorer"));
    }
}

/// コンボボックス本体とドロップダウン一覧（`hwndList`）へダーク/ライト/ハイコントラストテーマを適用する。
pub(crate) fn apply_combobox_theme(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    let theme = get_paint_theme();
    let mut cbi: ComboBoxInfo = unsafe { core::mem::zeroed() };
    cbi.cb_size = core::mem::size_of::<ComboBoxInfo>() as u32;
    let has_cbi = unsafe { GetComboBoxInfo(hwnd, &raw mut cbi) } != 0;

    if theme.high_contrast {
        apply_control_theme(hwnd, None);
        if has_cbi && !cbi.hwnd_list.is_null() {
            apply_control_theme(cbi.hwnd_list, None);
        }
    } else if theme.dark {
        apply_control_theme(hwnd, Some("DarkMode_CFD"));
        if has_cbi && !cbi.hwnd_list.is_null() {
            apply_control_theme(cbi.hwnd_list, Some("DarkMode_Explorer"));
        }
    } else {
        apply_control_theme(hwnd, Some("Explorer"));
        if has_cbi && !cbi.hwnd_list.is_null() {
            apply_control_theme(cbi.hwnd_list, Some("Explorer"));
        }
    }
}

pub(crate) fn create_ui_font(dpi: u32) -> HFONT {
    let safe_dpi = if dpi == 0 { 96 } else { dpi };
    let height = -((100 * (safe_dpi as i32) + 360) / 720).max(12);

    let mut ncm: NONCLIENTMETRICSW = unsafe { core::mem::zeroed() };
    ncm.cbSize = core::mem::size_of::<NONCLIENTMETRICSW>() as u32;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            ncm.cbSize,
            (&raw mut ncm).cast(),
            0,
        )
    };
    if ok != 0 && ncm.lfMessageFont.lfFaceName[0] != 0 {
        ncm.lfMessageFont.lfHeight = height;
        ncm.lfMessageFont.lfQuality = 5;
        let hfont = unsafe { CreateFontIndirectW(&raw const ncm.lfMessageFont) };
        if !hfont.is_null() {
            return hfont;
        }
    }

    with_wide("BIZ UDPゴシック", |font_ptr| unsafe {
        CreateFontW(height, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, font_ptr)
    })
}

pub(crate) fn extract_app_icons(dpi: u32) -> (HICON, HICON) {
    let safe_dpi = dpi.max(96);
    let large_px = scale_dpi(32, safe_dpi);
    let small_px = scale_dpi(16, safe_dpi);
    let h_inst = unsafe { GetModuleHandleW(null()) };
    if h_inst.is_null() {
        return (null_mut(), null_mut());
    }
    let res_id = make_int_resource(1);
    let h_large = unsafe { LoadImageW(h_inst, res_id, IMAGE_ICON, large_px, large_px, 0) } as HICON;
    let h_small = unsafe { LoadImageW(h_inst, res_id, IMAGE_ICON, small_px, small_px, 0) } as HICON;
    let final_large = if !h_large.is_null() { h_large } else { h_small };
    let final_small = if !h_small.is_null() { h_small } else { h_large };
    (final_large, final_small)
}

pub(crate) fn destroy_icons(large: HICON, small: HICON) {
    unsafe {
        if !large.is_null() {
            DestroyIcon(large);
        }
        if !small.is_null() && small != large {
            DestroyIcon(small);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(clr: u32) -> f64 {
        let to_lin = |c: u8| {
            let s = (c as f64) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        let r = to_lin((clr & 0xFF) as u8);
        let g = to_lin(((clr >> 8) & 0xFF) as u8);
        let b = to_lin(((clr >> 16) & 0xFF) as u8);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast_ratio(fg: u32, bg: u32) -> f64 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn test_palettes_meet_wcag_aa() {
        let pairs = [
            (CLR_LIGHT_TEXT, CLR_LIGHT_BG),
            (CLR_LIGHT_TEXT, CLR_LIGHT_INPUT_BG),
            (CLR_LIGHT_TEXT, CLR_LIGHT_ROW_EVEN),
            (CLR_LIGHT_TEXT, CLR_LIGHT_ROW_ODD),
            (CLR_LIGHT_TEXT, CLR_LIGHT_HEADER_BG),
            (CLR_LIGHT_MUTED, CLR_LIGHT_INPUT_BG),
            (CLR_LIGHT_MUTED, CLR_LIGHT_HEADER_BG),
            (CLR_DARK_TEXT, CLR_DARK_BG),
            (CLR_DARK_TEXT, CLR_DARK_INPUT_BG),
            (CLR_DARK_TEXT, CLR_DARK_ROW_EVEN),
            (CLR_DARK_TEXT, CLR_DARK_ROW_ODD),
            (CLR_DARK_TEXT, CLR_DARK_HEADER_BG),
            (CLR_DARK_MUTED, CLR_DARK_INPUT_BG),
            (CLR_DARK_MUTED, CLR_DARK_HEADER_BG),
        ];
        for (idx, &(fg, bg)) in pairs.iter().enumerate() {
            let ratio = contrast_ratio(fg, bg);
            assert!(ratio >= 4.5, "pair {idx} contrast {ratio:.2} < 4.5");
        }
    }
}
