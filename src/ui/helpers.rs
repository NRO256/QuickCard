//! Win32 共通ヘルパー（ワイド文字列・DPI 変換・コントロール作成・クリップボード・保存ダイアログ）。

use std::path::{Path, PathBuf};
use std::ptr::null;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{BOOL, GlobalFree, HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OPENFILENAMEW,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON, BS_DEFPUSHBUTTON, CBS_AUTOHSCROLL, CBS_DROPDOWN,
    CBS_DROPDOWNLIST, CreateWindowExW, ES_AUTOHSCROLL, GWL_STYLE, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK,
    MessageBoxW, SendMessageW, SetWindowLongPtrW, SetWindowTextW, WS_CHILD, WS_CLIPSIBLINGS,
    WS_GROUP, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use super::ffi_ext::{
    BM_SETCHECK, BS_3STATE_U32, BST_CHECKED, CF_UNICODETEXT, EM_SETCUEBANNER, EM_SETLIMITTEXT,
    EM_SETPASSWORDCHAR, ES_PASSWORD_U32, GMEM_MOVEABLE, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, PASSWORD_MASK_CHAR, SS_CENTERIMAGE, SS_LEFT,
    SS_NOPREFIX, SS_RIGHT, WS_EX_CLIENTEDGE,
};
use super::theme::{apply_combobox_theme, apply_standard_control_theme, get_paint_theme};

pub(crate) fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

pub(crate) fn with_wide<R>(s: &str, f: impl FnOnce(*const u16) -> R) -> R {
    let w = to_wide(s);
    f(w.as_ptr())
}

pub(crate) fn scale_dpi(px_at_96: i32, dpi: u32) -> i32 {
    let safe_dpi = if dpi == 0 { 96 } else { dpi } as i64;
    (((px_at_96 as i64) * safe_dpi + 48) / 96) as i32
}

pub(crate) fn unscale_dpi(physical_px: i32, dpi: u32) -> i32 {
    let safe_dpi = if dpi == 0 { 96 } else { dpi } as i64;
    (((physical_px as i64) * 96 + (safe_dpi / 2)) / safe_dpi) as i32
}

pub(crate) fn get_system_dpi() -> u32 {
    let dpi = unsafe { GetDpiForSystem() };
    if dpi == 0 { 96 } else { dpi }
}

pub(crate) fn get_window_dpi(hwnd: HWND) -> u32 {
    if hwnd.is_null() {
        return get_system_dpi();
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { get_system_dpi() } else { dpi }
}

pub(crate) fn add_window_style(hwnd: HWND, style_bits: u32) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let cur = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_STYLE, (cur | style_bits) as isize);
    }
}

pub(crate) fn set_window_text(hwnd: HWND, text: &str) -> BOOL {
    if hwnd.is_null() {
        return 0;
    }
    with_wide(text, |p| unsafe { SetWindowTextW(hwnd, p) })
}

pub(crate) fn get_window_text(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let copied = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

/// パスワード入力欄からテキストを取得し、一時 UTF-16 バッファを含め `Zeroizing` で保護する。
pub(crate) fn get_window_text_zeroizing(hwnd: HWND) -> zeroize::Zeroizing<String> {
    if hwnd.is_null() {
        return zeroize::Zeroizing::new(String::new());
    }
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return zeroize::Zeroizing::new(String::new());
    }
    let mut buf = zeroize::Zeroizing::new(vec![0u16; (len as usize) + 1]);
    let copied = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if copied <= 0 {
        return zeroize::Zeroizing::new(String::new());
    }
    zeroize::Zeroizing::new(String::from_utf16_lossy(&buf[..copied as usize]))
}

/// パスワード入力欄のマスク表示（●）と平文表示を切り替える。
pub(crate) fn set_password_masked(hwnd_edit: HWND, masked: bool) {
    if !hwnd_edit.is_null() {
        let ch = if masked { PASSWORD_MASK_CHAR } else { 0 };
        unsafe {
            SendMessageW(hwnd_edit, EM_SETPASSWORDCHAR, ch, 0);
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd_edit, null(), 1);
        }
    }
}

pub(crate) fn set_edit_limit_max(hwnd_edit: HWND) {
    if !hwnd_edit.is_null() {
        unsafe {
            SendMessageW(hwnd_edit, EM_SETLIMITTEXT, 0x7FFF_FFFE, 0);
        }
    }
}

/// 単一行 `EDIT` に入力ヒント（キューバナー）を設定する。
pub(crate) fn set_edit_cue_banner(hwnd_edit: HWND, hint: &str) {
    if !hwnd_edit.is_null() {
        with_wide(hint, |p| unsafe {
            SendMessageW(hwnd_edit, EM_SETCUEBANNER, 1, p as LPARAM);
        });
    }
}

pub(crate) fn escape_menu_ampersand(s: &str) -> String {
    s.replace('&', "&&")
}

fn create_static_with_style(
    parent: HWND,
    text: &str,
    rect: (i32, i32, i32, i32),
    id: usize,
    extra_style: u32,
) -> HWND {
    let (x, y, w, h) = rect;
    let hwnd = with_wide("STATIC", |cls| {
        with_wide(text, |t| unsafe {
            CreateWindowExW(
                0,
                cls,
                t,
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | SS_LEFT | extra_style,
                x,
                y,
                w,
                h,
                parent,
                id as _,
                GetModuleHandleW(null()),
                null(),
            )
        })
    });
    send_set_font(hwnd, get_paint_theme().font);
    hwnd
}

/// アクセスキー（`&`）を有効にする入力ラベルを作成する（左揃え・垂直中央揃え）。
pub(crate) fn create_label(
    parent: HWND,
    text: &str,
    rect: (i32, i32, i32, i32),
    id: usize,
) -> HWND {
    create_static_with_style(parent, text, rect, id, SS_CENTERIMAGE)
}

/// アクセスキー（`&`）を有効にする右揃え入力ラベルを作成する（垂直中央揃え）。
pub(crate) fn create_right_label(
    parent: HWND,
    text: &str,
    rect: (i32, i32, i32, i32),
    id: usize,
) -> HWND {
    create_static_with_style(parent, text, rect, id, SS_RIGHT | SS_CENTERIMAGE)
}

/// テーマの境界線色で 1px の水平区切り線を描画する。
pub(crate) fn draw_horizontal_divider(
    hdc: windows_sys::Win32::Graphics::Gdi::HDC,
    left: i32,
    y: i32,
    right: i32,
) {
    let theme = get_paint_theme();
    if theme.border_brush.is_null() || right <= left {
        return;
    }
    let rc = windows_sys::Win32::Foundation::RECT {
        left,
        top: y,
        right,
        bottom: y + 1,
    };
    unsafe {
        windows_sys::Win32::Graphics::Gdi::FillRect(hdc, &raw const rc, theme.border_brush);
    }
}

/// 動的表示用 `STATIC` を作成する（`SS_NOPREFIX` ありで `&` をそのまま表示）。
pub(crate) fn create_static(
    parent: HWND,
    text: &str,
    rect: (i32, i32, i32, i32),
    id: usize,
) -> HWND {
    create_static_with_style(parent, text, rect, id, SS_NOPREFIX)
}

pub(crate) fn show_info(owner: HWND, title: &str, body: &str) {
    with_wide(body, |b| {
        with_wide(title, |t| unsafe {
            MessageBoxW(owner, b, t, MB_OK | MB_ICONINFORMATION);
        });
    });
}

pub(crate) fn show_warning(owner: HWND, title: &str, body: &str) {
    with_wide(body, |b| {
        with_wide(title, |t| unsafe {
            MessageBoxW(owner, b, t, MB_OK | MB_ICONWARNING);
        });
    });
}

pub(crate) fn show_error(owner: HWND, title: &str, body: &str) {
    with_wide(body, |b| {
        with_wide(title, |t| unsafe {
            MessageBoxW(owner, b, t, MB_OK | MB_ICONERROR);
        });
    });
}

pub(crate) fn confirm_yes_no_default_no(owner: HWND, title: &str, body: &str) -> bool {
    const MB_YESNO: u32 = 0x0000_0004;
    const MB_DEFBUTTON2: u32 = 0x0000_0100;
    const IDYES: i32 = 6;
    with_wide(body, |b| {
        with_wide(title, |t| unsafe {
            MessageBoxW(owner, b, t, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES
        })
    })
}

/// UTF-16 テキストをクリップボードへコピーする（`OpenClipboard` 15ms×3 回リトライ）。
pub(crate) fn copy_text_to_clipboard(owner: HWND, text: &str) -> Result<(), String> {
    let wide = to_wide(text);
    let byte_len = wide.len() * core::mem::size_of::<u16>();
    unsafe {
        let mut opened = false;
        for attempt in 0..3 {
            if OpenClipboard(owner) != 0 {
                opened = true;
                break;
            }
            if attempt < 2 {
                thread::sleep(Duration::from_millis(15));
            }
        }
        if !opened {
            return Err("クリップボードを開けませんでした。他のアプリが使用中です。".to_string());
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            CloseClipboard();
            return Err("クリップボード用メモリの確保に失敗しました。".to_string());
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(hmem);
            CloseClipboard();
            return Err("クリップボード用メモリのロックに失敗しました。".to_string());
        }
        core::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
            CloseClipboard();
            return Err("クリップボードへの設定に失敗しました。".to_string());
        }
        CloseClipboard();
    }
    Ok(())
}

fn build_file_filter_wide(filter_pairs: &[(&str, &str)]) -> Vec<u16> {
    let mut filter_w = Vec::new();
    for (desc, pat) in filter_pairs {
        filter_w.extend(desc.encode_utf16());
        filter_w.push(0);
        filter_w.extend(pat.encode_utf16());
        filter_w.push(0);
    }
    filter_w.push(0);
    filter_w
}

fn path_from_wide_buf(file_buf: &[u16]) -> Option<PathBuf> {
    let nul_pos = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    let path_str = String::from_utf16_lossy(&file_buf[..nul_pos]);
    let p = Path::new(&path_str);
    if p.as_os_str().is_empty() {
        None
    } else {
        Some(p.to_path_buf())
    }
}

/// 名前を付けて保存ダイアログを表示する（`OFN_NOCHANGEDIR` 付き）。
pub(crate) fn save_file_dialog(
    owner: HWND,
    title: &str,
    filter_pairs: &[(&str, &str)],
    default_ext: &str,
    default_name: &str,
) -> Option<PathBuf> {
    let filter_w = build_file_filter_wide(filter_pairs);
    let mut file_buf = vec![0u16; 4096];
    for (i, u) in default_name
        .encode_utf16()
        .take(file_buf.len() - 1)
        .enumerate()
    {
        file_buf[i] = u;
    }

    let title_w = to_wide(title);
    let ext_w = to_wide(default_ext);

    let mut ofn: OPENFILENAMEW = unsafe { core::mem::zeroed() };
    ofn.lStructSize = core::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.lpstrDefExt = ext_w.as_ptr();
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    if unsafe { GetSaveFileNameW(&raw mut ofn) } == 0 {
        return None;
    }
    path_from_wide_buf(&file_buf)
}

/// ファイルを開くダイアログを表示する（`OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR` 付き）。
pub(crate) fn open_file_dialog(
    owner: HWND,
    title: &str,
    filter_pairs: &[(&str, &str)],
) -> Option<PathBuf> {
    let filter_w = build_file_filter_wide(filter_pairs);
    let mut file_buf = vec![0u16; 4096];
    let title_w = to_wide(title);

    let mut ofn: OPENFILENAMEW = unsafe { core::mem::zeroed() };
    ofn.lStructSize = core::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    if unsafe { GetOpenFileNameW(&raw mut ofn) } == 0 {
        return None;
    }
    path_from_wide_buf(&file_buf)
}

pub(crate) fn send_set_font(hwnd: HWND, font: windows_sys::Win32::Graphics::Gdi::HFONT) {
    if !hwnd.is_null() {
        unsafe {
            SendMessageW(
                hwnd,
                windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT,
                font as WPARAM,
                1 as LPARAM,
            );
        }
    }
}

/// 標準テーマ・現在フォント適用済みのプッシュボタンを作成する。
pub(crate) fn create_push_button(
    parent: HWND,
    text: &str,
    rect: (i32, i32, i32, i32),
    id: usize,
    is_default: bool,
) -> HWND {
    let (x, y, w, h) = rect;
    let style = WS_CHILD
        | WS_VISIBLE
        | WS_TABSTOP
        | WS_CLIPSIBLINGS
        | if is_default {
            BS_DEFPUSHBUTTON as u32
        } else {
            0
        };
    let hwnd = with_wide("BUTTON", |cls| {
        with_wide(text, |t| unsafe {
            CreateWindowExW(
                0,
                cls,
                t,
                style,
                x,
                y,
                w,
                h,
                parent,
                id as _,
                GetModuleHandleW(null()),
                null(),
            )
        })
    });
    send_set_font(hwnd, get_paint_theme().font);
    apply_standard_control_theme(hwnd, false);
    hwnd
}

/// 標準テーマ・現在フォント適用済みの単一行 `EDIT` を作成する。
pub(crate) fn create_single_line_edit(
    parent: HWND,
    rect: (i32, i32, i32, i32),
    id: usize,
    initial: &str,
) -> HWND {
    let (x, y, w, h) = rect;
    let hwnd = with_wide("EDIT", |cls| unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            cls,
            null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | ES_AUTOHSCROLL as u32,
            x,
            y,
            w,
            h,
            parent,
            id as _,
            GetModuleHandleW(null()),
            null(),
        )
    });
    if !initial.is_empty() {
        set_window_text(hwnd, initial);
    }
    send_set_font(hwnd, get_paint_theme().font);
    apply_standard_control_theme(hwnd, false);
    hwnd
}

/// 標準テーマ・現在フォント適用済みのパスワード入力用単一行 `EDIT` を作成する。
pub(crate) fn create_password_edit(parent: HWND, rect: (i32, i32, i32, i32), id: usize) -> HWND {
    let (x, y, w, h) = rect;
    let hwnd = with_wide("EDIT", |cls| unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            cls,
            null(),
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_CLIPSIBLINGS
                | ES_AUTOHSCROLL as u32
                | ES_PASSWORD_U32,
            x,
            y,
            w,
            h,
            parent,
            id as _,
            GetModuleHandleW(null()),
            null(),
        )
    });
    send_set_font(hwnd, get_paint_theme().font);
    apply_standard_control_theme(hwnd, false);
    set_password_masked(hwnd, true);
    hwnd
}

/// 標準テーマ・現在フォント適用済みの `COMBOBOX` を作成する。
/// `editable` が `true` の場合は `CBS_DROPDOWN | CBS_AUTOHSCROLL`、`false` の場合は `CBS_DROPDOWNLIST`。
pub(crate) fn create_combobox(
    parent: HWND,
    rect: (i32, i32, i32, i32),
    id: usize,
    editable: bool,
) -> HWND {
    let (x, y, w, h) = rect;
    let combo_style = if editable {
        CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32
    } else {
        CBS_DROPDOWNLIST as u32
    };
    let hwnd = with_wide("COMBOBOX", |cls| unsafe {
        CreateWindowExW(
            0,
            cls,
            null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | WS_VSCROLL | combo_style,
            x,
            y,
            w,
            h,
            parent,
            id as _,
            GetModuleHandleW(null()),
            null(),
        )
    });
    send_set_font(hwnd, get_paint_theme().font);
    apply_combobox_theme(hwnd);
    hwnd
}

/// 標準テーマ・現在フォント適用済みのチェックボックス（`BS_AUTOCHECKBOX`）を作成する。
pub(crate) fn create_checkbox(
    parent: HWND,
    text: &str,
    rect: (i32, i32, i32, i32),
    id: usize,
    extra_style: u32,
    checked: bool,
) -> HWND {
    let (x, y, w, h) = rect;
    let hwnd = with_wide("BUTTON", |cls| {
        with_wide(text, |t| unsafe {
            CreateWindowExW(
                0,
                cls,
                t,
                WS_CHILD
                    | WS_VISIBLE
                    | WS_TABSTOP
                    | WS_CLIPSIBLINGS
                    | extra_style
                    | BS_AUTOCHECKBOX as u32,
                x,
                y,
                w,
                h,
                parent,
                id as _,
                GetModuleHandleW(null()),
                null(),
            )
        })
    });
    send_set_font(hwnd, get_paint_theme().font);
    apply_standard_control_theme(hwnd, true);
    if checked {
        unsafe {
            SendMessageW(hwnd, BM_SETCHECK, BST_CHECKED, 0);
        }
    }
    hwnd
}

/// 標準テーマ・現在フォント適用済みの 3 状態チェックボックス（`BS_3STATE`・手動状態制御）を作成する。
pub(crate) fn create_tristate_checkbox(
    parent: HWND,
    text: &str,
    rect: (i32, i32, i32, i32),
    id: usize,
) -> HWND {
    let (x, y, w, h) = rect;
    let hwnd = with_wide("BUTTON", |cls| {
        with_wide(text, |t| unsafe {
            CreateWindowExW(
                0,
                cls,
                t,
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_3STATE_U32,
                x,
                y,
                w,
                h,
                parent,
                id as _,
                GetModuleHandleW(null()),
                null(),
            )
        })
    });
    send_set_font(hwnd, get_paint_theme().font);
    apply_standard_control_theme(hwnd, true);
    hwnd
}

/// 標準テーマ・現在フォント適用済みのラジオボタン（`BS_AUTORADIOBUTTON`）を作成する。
pub(crate) fn create_radio_button(
    parent: HWND,
    text: &str,
    rect: (i32, i32, i32, i32),
    id: usize,
    is_group_start: bool,
    checked: bool,
) -> HWND {
    let (x, y, w, h) = rect;
    let extra = if is_group_start { WS_GROUP } else { 0 };
    let hwnd = with_wide("BUTTON", |cls| {
        with_wide(text, |t| unsafe {
            CreateWindowExW(
                0,
                cls,
                t,
                WS_CHILD
                    | WS_VISIBLE
                    | WS_TABSTOP
                    | WS_CLIPSIBLINGS
                    | extra
                    | BS_AUTORADIOBUTTON as u32,
                x,
                y,
                w,
                h,
                parent,
                id as _,
                GetModuleHandleW(null()),
                null(),
            )
        })
    });
    send_set_font(hwnd, get_paint_theme().font);
    apply_standard_control_theme(hwnd, true);
    if checked {
        unsafe {
            SendMessageW(hwnd, BM_SETCHECK, BST_CHECKED, 0);
        }
    }
    hwnd
}
