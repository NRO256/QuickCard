//! 独自モーダルダイアログ共通基盤。
//! - `WS_CLIPCHILDREN` + ダーク/ハイコントラスト配色（`PaintThemeSnapshot`）
//! - `MonitorFromWindow` + `rcWork` による負座標サブモニター対応中央配置
//! - `CB_GETDROPPEDSTATE` 展開中の `Enter`/`Esc` 保護（`CBS_DROPDOWN` 内部 EDIT 含む）
//! - 読み取り専用複数行 `EDIT` の `Tab`/`Shift+Tab` 脱出と `WM_CHAR(0x09)` 抑止
//! - 終了順序保証（親有効化 → `GWLP_USERDATA = 0` → `DestroyWindow` → 親前面化）＋ `WM_QUIT` 再送

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    FillRect, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    SetBkColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, IsWindowEnabled, SetFocus, VK_CONTROL, VK_ESCAPE, VK_MENU,
    VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_STYLE,
    GetClassNameW, GetClientRect, GetDlgCtrlID, GetMessageW, GetNextDlgTabItem, GetParent,
    GetWindowLongPtrW, GetWindowRect, IsChild, IsDialogMessageW, MSG, PostQuitMessage,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
    TranslateMessage, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC,
    WM_ERASEBKGND, WM_KEYDOWN, WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN, WS_POPUP, WS_SYSMENU,
    WS_THICKFRAME,
};

use super::super::ffi_ext::*;
use super::super::helpers::{get_window_dpi, scale_dpi, with_wide};
use super::super::theme::{apply_dwm_dark_mode, get_paint_theme};

/// モーダルウィンドウクラスを登録する（既に登録済みの場合は無害）。
pub(crate) fn register_modal_class(
    class_name: &str,
    wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
) {
    let h_inst = unsafe { GetModuleHandleW(null()) };
    with_wide(class_name, |cls| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: h_inst,
            hIcon: null_mut(),
            hCursor: windows_sys::Win32::UI::WindowsAndMessaging::LoadCursorW(
                null_mut(),
                windows_sys::Win32::UI::WindowsAndMessaging::IDC_ARROW,
            ),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls,
            hIconSm: null_mut(),
        };
        RegisterClassExW(&raw const wc);
    });
}

/// 親ウィンドウを基準にモニターワークエリア内へ収めてモーダルウィンドウを作成する。
pub(crate) fn create_modal_window(
    class_name: &str,
    title: &str,
    parent: HWND,
    client_size_dip: (i32, i32),
    resizable: bool,
    init_param: *const core::ffi::c_void,
) -> HWND {
    let dpi = get_window_dpi(parent);
    let mut style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    if resizable {
        style |= WS_THICKFRAME | WS_MAXIMIZEBOX_U32;
    }
    let mut wr = RECT {
        left: 0,
        top: 0,
        right: scale_dpi(client_size_dip.0, dpi),
        bottom: scale_dpi(client_size_dip.1, dpi),
    };
    unsafe {
        AdjustWindowRectExForDpi(&raw mut wr, style, 0, WS_EX_DLGMODALFRAME, dpi);
    }
    let win_w = wr.right - wr.left;
    let win_h = wr.bottom - wr.top;
    let (x, y) = center_on_parent_work_area(parent, win_w, win_h);

    let h_inst = unsafe { GetModuleHandleW(null()) };
    let hwnd = with_wide(class_name, |cls| {
        with_wide(title, |t| unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME,
                cls,
                t,
                style,
                x,
                y,
                win_w,
                win_h,
                parent,
                null_mut(),
                h_inst,
                init_param,
            )
        })
    });
    if !hwnd.is_null() {
        let theme = get_paint_theme();
        apply_dwm_dark_mode(hwnd, theme.dark);
    }
    hwnd
}

fn center_on_parent_work_area(parent: HWND, win_w: i32, win_h: i32) -> (i32, i32) {
    unsafe {
        let hmon = MonitorFromWindow(parent, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = core::mem::zeroed();
        mi.cbSize = core::mem::size_of::<MONITORINFO>() as u32;
        let has_mi = GetMonitorInfoW(hmon, &raw mut mi) != 0;
        let mut prc: RECT = core::mem::zeroed();
        let has_prc = !parent.is_null() && GetWindowRect(parent, &raw mut prc) != 0;
        let (raw_x, raw_y) = if has_prc {
            (
                prc.left + ((prc.right - prc.left) - win_w) / 2,
                prc.top + ((prc.bottom - prc.top) - win_h) / 2,
            )
        } else if has_mi {
            (
                mi.rcWork.left + ((mi.rcWork.right - mi.rcWork.left) - win_w) / 2,
                mi.rcWork.top + ((mi.rcWork.bottom - mi.rcWork.top) - win_h) / 2,
            )
        } else {
            (100, 100)
        };
        if has_mi {
            let (cx, cy, _, _) = quickcard::config::clamp_rect_to_work_area(
                (raw_x, raw_y, win_w, win_h),
                (
                    mi.rcWork.left,
                    mi.rcWork.top,
                    mi.rcWork.right,
                    mi.rcWork.bottom,
                ),
            );
            (cx, cy)
        } else {
            (raw_x, raw_y)
        }
    }
}

/// 共通の背景・文字色メッセージ処理（ダーク/ライト/ハイコントラスト対応）。
/// `readonly_edit_hwnds` に含まれる読み取り専用 EDIT は `WM_CTLCOLORSTATIC` で入力欄背景色にする。
pub(crate) fn handle_modal_theme_message(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
    readonly_edit_hwnds: &[HWND],
) -> Option<LRESULT> {
    let theme = get_paint_theme();
    match msg {
        WM_ERASEBKGND => {
            if !theme.bg_brush.is_null() {
                let mut rc: RECT = unsafe { core::mem::zeroed() };
                unsafe {
                    GetClientRect(hwnd, &raw mut rc);
                    FillRect(w_param as _, &raw const rc, theme.bg_brush);
                }
                return Some(1);
            }
            None
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            if theme.high_contrast {
                return None;
            }
            let target = l_param as HWND;
            let hdc = w_param as _;
            let is_ro_edit = readonly_edit_hwnds.contains(&target);
            let is_disabled_edit = msg == WM_CTLCOLORSTATIC
                && unsafe { IsWindowEnabled(target) == 0 }
                && is_class_edit(target);
            unsafe {
                if is_disabled_edit {
                    SetTextColor(hdc, theme.muted_color);
                    SetBkColor(hdc, theme.header_bg_color);
                    Some(theme.header_bg_brush as LRESULT)
                } else if is_ro_edit {
                    SetTextColor(hdc, theme.text_color);
                    SetBkColor(hdc, theme.input_bg_color);
                    Some(theme.input_bg_brush as LRESULT)
                } else {
                    SetTextColor(hdc, theme.text_color);
                    SetBkColor(hdc, theme.bg_color);
                    Some(theme.bg_brush as LRESULT)
                }
            }
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            if theme.high_contrast {
                return None;
            }
            let hdc = w_param as _;
            unsafe {
                SetTextColor(hdc, theme.text_color);
                SetBkColor(hdc, theme.input_bg_color);
                Some(theme.input_bg_brush as LRESULT)
            }
        }
        _ => None,
    }
}

/// フォーカス中コントロール（または `CBS_DROPDOWN` 内部 EDIT の親）が展開中 ComboBox か判定する。
pub(crate) fn is_focused_combobox_dropped() -> bool {
    unsafe {
        let focus = GetFocus();
        if focus.is_null() {
            return false;
        }
        if is_class_combobox(focus) && SendMessageW(focus, CB_GETDROPPEDSTATE, 0, 0) != 0 {
            return true;
        }
        let parent = GetParent(focus);
        !parent.is_null()
            && is_class_combobox(parent)
            && SendMessageW(parent, CB_GETDROPPEDSTATE, 0, 0) != 0
    }
}

fn is_class_combobox(hwnd: HWND) -> bool {
    let mut buf = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return false;
    }
    String::from_utf16_lossy(&buf[..len as usize]).eq_ignore_ascii_case("ComboBox")
}

/// モーダルループのショートカット・複数行読取専用 EDIT 設定。
#[derive(Default)]
pub(crate) struct ModalLoopConfig<'a> {
    pub(crate) on_default_enter: Option<u16>,
    pub(crate) on_cancel_esc: Option<u16>,
    pub(crate) on_ctrl_s: Option<u16>,
    pub(crate) on_undo: Option<u16>,
    pub(crate) on_redo: Option<u16>,
    pub(crate) multiline_ro_edits: &'a [HWND],
}

/// モーダルループを実行し、安全な順序で破棄する。
pub(crate) fn run_modal_loop(
    dlg: HWND,
    parent: HWND,
    done_check: impl Fn() -> bool,
    cfg: &ModalLoopConfig<'_>,
) {
    let on_default_enter = cfg.on_default_enter;
    let on_cancel_esc = cfg.on_cancel_esc;
    let on_ctrl_s = cfg.on_ctrl_s;
    let on_undo = cfg.on_undo;
    let on_redo = cfg.on_redo;
    let multiline_ro_edits = cfg.multiline_ro_edits;
    unsafe {
        if !parent.is_null() {
            EnableWindow(parent, 0);
        }
        ShowWindow(dlg, SW_SHOW);
        let mut msg: MSG = core::mem::zeroed();
        let mut quit_code: Option<i32> = None;

        while !done_check() {
            let ret = GetMessageW(&raw mut msg, null_mut(), 0, 0);
            if ret <= 0 {
                if ret == 0 {
                    quit_code = Some(msg.wParam as i32);
                }
                break;
            }

            // ComboBox 展開中の Enter / Esc 保護（最優先でコンボボックス既定処理へ委譲）
            if msg.message == WM_KEYDOWN
                && (msg.wParam == VK_RETURN as usize || msg.wParam == VK_ESCAPE as usize)
                && is_focused_combobox_dropped()
            {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
                continue;
            }

            if (on_undo.is_some() || on_redo.is_some())
                && msg.message == WM_KEYDOWN
                && (msg.wParam == b'Z' as usize || msg.wParam == b'Y' as usize)
                && !is_focused_combobox_dropped()
            {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
                let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
                if ctrl && !alt {
                    if msg.wParam == b'Z' as usize
                        && !shift
                        && let Some(undo_id) = on_undo
                    {
                        SendMessageW(
                            dlg,
                            windows_sys::Win32::UI::WindowsAndMessaging::WM_COMMAND,
                            undo_id as WPARAM,
                            0,
                        );
                        continue;
                    } else if ((msg.wParam == b'Y' as usize && !shift)
                        || (msg.wParam == b'Z' as usize && shift))
                        && let Some(redo_id) = on_redo
                    {
                        SendMessageW(
                            dlg,
                            windows_sys::Win32::UI::WindowsAndMessaging::WM_COMMAND,
                            redo_id as WPARAM,
                            0,
                        );
                        continue;
                    }
                }
            }
            // 全 EDIT（単一行・複数行読取専用含む）の Ctrl+A 全選択
            if msg.message == WM_KEYDOWN && msg.wParam == b'A' as usize {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
                let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
                let focus = GetFocus();
                if ctrl
                    && !alt
                    && !shift
                    && (multiline_ro_edits.contains(&focus) || is_class_edit(focus))
                {
                    SendMessageW(focus, EM_SETSEL, 0, -1);
                    continue;
                }
            }
            // 複数行読取専用 EDIT からの Tab / Shift+Tab 脱出
            if msg.message == WM_KEYDOWN && msg.wParam == VK_TAB as usize {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
                let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
                let focus = GetFocus();
                if !ctrl && !alt && multiline_ro_edits.contains(&focus) {
                    let next = GetNextDlgTabItem(dlg, focus, i32::from(shift));
                    if !next.is_null() {
                        SetFocus(next);
                        continue;
                    }
                }
            }

            // Ctrl+S 保存ショートカット
            if let Some(save_id) = on_ctrl_s
                && msg.message == WM_KEYDOWN
                && msg.wParam == b'S' as usize
                && !is_focused_combobox_dropped()
            {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
                let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
                if ctrl && !alt && !shift {
                    SendMessageW(
                        dlg,
                        windows_sys::Win32::UI::WindowsAndMessaging::WM_COMMAND,
                        save_id as WPARAM,
                        0,
                    );
                    continue;
                }
            }

            // Esc キャンセル
            if let Some(cancel_id) = on_cancel_esc
                && msg.message == WM_KEYDOWN
                && msg.wParam == VK_ESCAPE as usize
            {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
                if !ctrl && !alt {
                    SendMessageW(
                        dlg,
                        windows_sys::Win32::UI::WindowsAndMessaging::WM_COMMAND,
                        cancel_id as WPARAM,
                        0,
                    );
                    continue;
                }
            }

            // Enter キー処理:
            // プッシュボタン上にフォーカスがある場合は、DM_GETDEFID に吸い込まれないよう
            // 必ずフォーカス中ボタン自身を実行する（キャンセル押下時の保存誤爆を防止）。
            if msg.message == WM_KEYDOWN && msg.wParam == VK_RETURN as usize {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
                if !ctrl && !alt {
                    if let Some(btn_id) = focused_push_button_id(dlg) {
                        SendMessageW(
                            dlg,
                            windows_sys::Win32::UI::WindowsAndMessaging::WM_COMMAND,
                            btn_id as WPARAM,
                            0,
                        );
                        continue;
                    }
                    if let Some(def_id) = on_default_enter {
                        SendMessageW(
                            dlg,
                            windows_sys::Win32::UI::WindowsAndMessaging::WM_COMMAND,
                            def_id as WPARAM,
                            0,
                        );
                        continue;
                    }
                }
            }

            if IsDialogMessageW(dlg, &raw mut msg) == 0 {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }

        // 安全な終了順序（背面落ち・ダングリングポインタ防止）
        if !parent.is_null() {
            EnableWindow(parent, 1);
        }
        SetWindowLongPtrW(dlg, GWLP_USERDATA, 0);
        DestroyWindow(dlg);
        if !parent.is_null() {
            SetForegroundWindow(parent);
        }
        if let Some(code) = quit_code {
            PostQuitMessage(code);
        }
    }
}

fn is_class_edit(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let mut buf = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    len > 0 && String::from_utf16_lossy(&buf[..len as usize]).eq_ignore_ascii_case("Edit")
}

fn focused_push_button_id(dlg: HWND) -> Option<u16> {
    let focus = unsafe { GetFocus() };
    if focus.is_null() {
        return None;
    }
    unsafe {
        if IsChild(dlg, focus) == 0 || IsWindowEnabled(focus) == 0 {
            return None;
        }
    }
    let mut buf = [0u16; 32];
    let len = unsafe { GetClassNameW(focus, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 || !String::from_utf16_lossy(&buf[..len as usize]).eq_ignore_ascii_case("Button") {
        return None;
    }
    let style = unsafe { GetWindowLongPtrW(focus, GWL_STYLE) } as u32;
    let btn_type = style & BS_TYPEMASK_U32;
    if btn_type != BS_PUSHBUTTON_U32 && btn_type != BS_DEFPUSHBUTTON_U32 {
        return None;
    }
    let id = unsafe { GetDlgCtrlID(focus) };
    if id > 0 && id <= u16::MAX as i32 {
        Some(id as u16)
    } else {
        None
    }
}

/// `WM_CREATE` の `l_param`（`CREATESTRUCTW`）から状態ポインタを `GWLP_USERDATA` に登録し返す。
pub(crate) unsafe fn init_modal_data<T>(hwnd: HWND, l_param: LPARAM) -> Option<*mut T> {
    if l_param == 0 {
        return None;
    }
    let cs = unsafe { &*(l_param as *const CREATESTRUCTW) };
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        get_modal_data::<T>(hwnd)
    }
}

pub(crate) unsafe fn get_modal_data<T>(hwnd: HWND) -> Option<*mut T> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut T;
    if ptr.is_null() { None } else { Some(ptr) }
}

pub(crate) unsafe fn default_modal_def_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
}
