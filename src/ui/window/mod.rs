//! QuickCard メインウィンドウ生成・イベント配送・メッセージループ。

mod actions;
mod input;
mod layout;
mod menu;
mod view;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, DeleteObject, EndPaint, FillRect, PAINTSTRUCT, SetBkColor,
    SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::LVCOLUMNW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    IsWindowEnabled, SetFocus, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, DrawMenuBar, GetClientRect,
    GetCursorPos, GetLastActivePopup, GetMessageW, GetWindowRect, IDC_ARROW, IsDialogMessageW,
    IsIconic, KillTimer, LoadCursorW, MINMAXINFO, MSG, PostQuitMessage, RegisterClassExW,
    SPI_SETHIGHCONTRAST, SendMessageW, SetForegroundWindow, SetMenu, SetTimer, ShowWindow,
    TranslateMessage, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_CREATE, WM_CTLCOLORBTN,
    WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_NOTIFY, WM_PAINT, WM_SETICON, WM_SETTINGCHANGE,
    WM_SIZE, WM_SYSCOLORCHANGE, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE,
};

use quickcard::config::{
    COLUMN_COUNT, DEFAULT_COLUMN_WIDTHS_DIP, MIN_WINDOW_HEIGHT_DIP, MIN_WINDOW_WIDTH_DIP,
};
use quickcard::filter::ALL_CATEGORIES_ID;

use self::actions::{action_toggle_select_all, persist_config_if_writable};
use self::input::{
    handle_global_shortcuts, handle_wm_notify, install_search_edit_subclass,
    install_status_subclass, is_search_change_suppressed,
};
use self::layout::{
    ICON_BIG_TYPE, ICON_SMALL_TYPE, apply_all_themes, compute_initial_window_rect,
    handle_wm_dpi_changed, init_last_dpi, relayout_main_window, save_window_config_on_close,
    toolbar_divider_y,
};
use self::menu::{build_menu_bar, dispatch_command, show_context_menu};
use self::view::{
    focused_list_row, format_main_title, refresh_category_combo, refresh_list_and_status,
    update_main_title,
};
use super::dialogs::modal::is_focused_combobox_dropped;
use super::ffi_ext::*;
use super::helpers::{
    create_combobox, create_right_label, create_single_line_edit, create_tristate_checkbox,
    draw_horizontal_divider, get_window_dpi, get_window_text, scale_dpi, send_set_font,
    set_edit_cue_banner, with_wide,
};
use super::listview::install_listview_subclass;
use super::state::*;
use super::theme::{
    clear_paint_theme_and_destroy, create_ui_font, destroy_icons, extract_app_icons,
    get_paint_theme, rebuild_paint_theme,
};

const LVS_REPORT_STYLE: u32 = 0x0001;
const LVS_SINGLESEL_STYLE: u32 = 0x0004;
const LVS_SHOWSELALWAYS_STYLE: u32 = 0x0008;
const SBARS_SIZEGRIP: u32 = 0x0100;

const COLUMN_HEADERS: [&str; COLUMN_COUNT] = [
    "名前",
    "フリガナ",
    "メールアドレス",
    "電話番号",
    "郵便番号",
    "住所",
    "カテゴリー",
];

const SETTING_CHANGE_AREA_MAX_LEN: usize = 256;

fn read_setting_change_area(l_param: LPARAM) -> Option<String> {
    if l_param == 0 {
        return None;
    }
    let ptr = l_param as *const u16;
    let mut len = 0usize;
    unsafe {
        while len < SETTING_CHANGE_AREA_MAX_LEN && *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = core::slice::from_raw_parts(ptr, len);
        Some(String::from_utf16_lossy(slice))
    }
}

pub(crate) fn should_refresh_theme_on_setting_change(w_param: WPARAM, area: Option<&str>) -> bool {
    if w_param == SPI_SETHIGHCONTRAST as WPARAM {
        return true;
    }
    match area {
        None => true,
        Some(s) => {
            s.eq_ignore_ascii_case("ImmersiveColorSet")
                || s.eq_ignore_ascii_case("WindowsThemeElement")
                || s.eq_ignore_ascii_case("HighContrast")
        }
    }
}

unsafe fn handle_wm_create(hwnd: HWND) -> LRESULT {
    unsafe {
        let dpi = get_window_dpi(hwnd);
        init_last_dpi(dpi);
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

        let h_srch_lbl = create_right_label(hwnd, "検索(&S):", (0, 0, 10, 10), IDC_SEARCH_LABEL);
        let h_srch_edit = create_single_line_edit(hwnd, (0, 0, 10, 10), IDC_SEARCH_EDIT, "");
        set_edit_cue_banner(h_srch_edit, "名前・フリガナ・メール・住所で検索");
        install_search_edit_subclass(h_srch_edit);

        let h_cat_lbl =
            create_right_label(hwnd, "表示カテゴリー(&G):", (0, 0, 10, 10), IDC_CAT_LABEL);
        let h_cat_cb = create_combobox(hwnd, (0, 0, 10, 10), IDC_CAT_COMBO, false);

        let h_select_all =
            create_tristate_checkbox(hwnd, "すべて選択(&A)", (0, 0, 10, 10), IDC_SELECT_ALL_CHECK);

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
            (LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | LVS_EX_LABELTIP | LVS_EX_DOUBLEBUFFER)
                as LPARAM,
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
        install_status_subclass(h_status);

        let hmenu = build_menu_bar();
        UI.with(|u| {
            *u.borrow_mut() = Some(UiHandles {
                hwnd_main: hwnd,
                hwnd_cat_label: h_cat_lbl,
                hwnd_cat_combo: h_cat_cb,
                hwnd_search_label: h_srch_lbl,
                hwnd_search_edit: h_srch_edit,
                hwnd_select_all: h_select_all,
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

unsafe fn handle_wm_contextmenu(hwnd: HWND, w_param: WPARAM, l_param: LPARAM) -> Option<LRESULT> {
    let target = w_param as HWND;
    let hwnd_list = with_ui(|u| u.hwnd_list).unwrap_or(null_mut());
    if target != hwnd_list {
        return None;
    }
    unsafe {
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
                if SendMessageW(hwnd_list, LVM_GETITEMRECT, row, (&raw mut irc) as LPARAM) != 0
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
    }
    Some(0)
}

unsafe fn handle_wm_command(hwnd: HWND, w_param: WPARAM) -> LRESULT {
    let id = loword(w_param);
    let code = hiword(w_param) as u32;
    if id == IDC_CAT_COMBO as u16 && code == CBN_SELCHANGE {
        if let Some(h_cb) = with_ui(|u| u.hwnd_cat_combo) {
            let sel = unsafe { SendMessageW(h_cb, CB_GETCURSEL, 0, 0) };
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
        if code == EN_CHANGE && !is_search_change_suppressed() {
            unsafe {
                SetTimer(hwnd, IDT_SEARCH_DEBOUNCE, SEARCH_DEBOUNCE_MS, None);
            }
        }
        return 0;
    }
    if id == IDC_CAT_COMBO as u16 {
        return 0;
    }
    if id == IDC_SELECT_ALL_CHECK as u16 {
        if code == BN_CLICKED {
            action_toggle_select_all();
        }
        return 0;
    }
    dispatch_command(hwnd, id);
    0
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
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = core::mem::zeroed();
                let hdc = BeginPaint(hwnd, &raw mut ps);
                let mut rc: RECT = core::mem::zeroed();
                GetClientRect(hwnd, &raw mut rc);
                let div_y = toolbar_divider_y(hwnd);
                draw_horizontal_divider(hdc, rc.left, div_y, rc.right);
                EndPaint(hwnd, &raw mut ps);
                0
            }
            WM_COMMAND => handle_wm_command(hwnd, w_param),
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
            WM_CONTEXTMENU => handle_wm_contextmenu(hwnd, w_param, l_param)
                .unwrap_or_else(|| DefWindowProcW(hwnd, msg, w_param, l_param)),
            WM_SETTINGCHANGE => {
                let area = read_setting_change_area(l_param);
                if should_refresh_theme_on_setting_change(w_param, area.as_deref()) {
                    apply_all_themes(hwnd);
                }
                0
            }
            WM_SYSCOLORCHANGE => {
                apply_all_themes(hwnd);
                0
            }
            WM_DPICHANGED => handle_wm_dpi_changed(hwnd, w_param, l_param),
            WM_CLOSE => {
                if with_state(|s| s.modal_open).unwrap_or(false) || IsWindowEnabled(hwnd) == 0 {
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

pub(crate) fn run_main_window(class_name: &str, init_state: AppState) -> i32 {
    let initial_win = init_state.config.window.clone();
    let initial_ro = init_state.read_only;
    let initial_enc = init_state.encryption_password.is_some();
    STATE.with(|s| *s.borrow_mut() = Some(init_state));

    unsafe {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_refresh_theme_on_setting_change() {
        assert!(should_refresh_theme_on_setting_change(
            SPI_SETHIGHCONTRAST as WPARAM,
            Some("Environment")
        ));
        assert!(should_refresh_theme_on_setting_change(0, None));
        assert!(should_refresh_theme_on_setting_change(
            0,
            Some("ImmersiveColorSet")
        ));
        assert!(should_refresh_theme_on_setting_change(
            0,
            Some("immersivecolorset")
        ));
        assert!(should_refresh_theme_on_setting_change(
            0,
            Some("WindowsThemeElement")
        ));
        assert!(should_refresh_theme_on_setting_change(
            0,
            Some("HighContrast")
        ));
        assert!(!should_refresh_theme_on_setting_change(
            0,
            Some("Environment")
        ));
        assert!(!should_refresh_theme_on_setting_change(0, Some("intl")));
    }
}
