//! 二次元コード（QR コード）表示モーダルダイアログ。
//! - リサイズ対応（最小 420×520 DIP）
//! - 整数ピクセル倍率描画・白背景 #FFFFFF / 黒ドット #000000 / クワイエットゾーン 4 モジュール以上
//! - ダークモード時も QR 領域は白背景・黒ドット固定
//! - 「住所を含めない」「誤り訂正レベル M/L」のリアルタイム切替・UIA 通知
//! - 読み取り専用複数行 EDIT（Tab/Shift+Tab 脱出・Ctrl+A 全選択・EM_SETLIMITTEXT 先行）

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect,
    InvalidateRect, PAINTSTRUCT, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, GetClientRect, MINMAXINFO,
    MoveWindow, SendMessageW, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_GETMINMAXINFO, WM_PAINT, WM_SIZE,
    WS_CHILD, WS_CLIPSIBLINGS, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use quickcard::model::{Contact, QrEccLevel};
use quickcard::qr::{
    QrError, QrMatrix, build_qr_vcard_payload, encode_contact_qr, format_qr_info_text,
    qr_overflow_guidance,
};

use super::super::ffi_ext::*;
use super::super::helpers::{
    copy_text_to_clipboard, create_checkbox, create_combobox, create_label, create_push_button,
    get_window_dpi, scale_dpi, send_set_font, set_edit_limit_max, set_window_text, show_error,
    with_wide,
};
use super::super::theme::{apply_standard_control_theme, get_paint_theme};
use super::super::uia;
use super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, init_modal_data, register_modal_class, run_modal_loop,
};

const CLASS_NAME: &str = "QuickCardQrDlg";
const IDC_EXCLUDE_ADDR: u16 = 901;
const IDC_ECC_LABEL: u16 = 902;
const IDC_ECC_COMBO: u16 = 903;
const IDC_INFO_LABEL: u16 = 904;
const IDC_INFO_EDIT: u16 = 905;
const ID_COPY_VCARD: u16 = 10;
const ID_CLOSE: u16 = 2;

const MIN_QR_W_DIP: i32 = 420;
const MIN_QR_H_DIP: i32 = 520;
const QUIET_ZONE: i32 = 4;

pub(crate) struct QrDialogResult {
    pub(crate) include_address: bool,
    pub(crate) ecc: QrEccLevel,
}

struct QrDialogState<'a> {
    contact: &'a Contact,
    include_address: bool,
    ecc: QrEccLevel,
    qr_result: Result<QrMatrix, QrError>,
    canvas_rect: RECT,
    hwnd_exclude_addr: HWND,
    hwnd_ecc_label: HWND,
    hwnd_ecc_combo: HWND,
    hwnd_info_label: HWND,
    hwnd_info_edit: HWND,
    hwnd_copy_vcard: HWND,
    hwnd_close: HWND,
    done: Cell<bool>,
}

fn regenerate_qr(hwnd: HWND, st: &mut QrDialogState<'_>, notify: bool) {
    st.qr_result = encode_contact_qr(st.contact, st.include_address, st.ecc);
    let info = format_qr_info_text(st.contact, st.include_address, st.ecc, &st.qr_result);
    set_window_text(st.hwnd_info_edit, &info);
    unsafe {
        InvalidateRect(hwnd, &raw const st.canvas_rect, 0);
    }
    if notify {
        let msg = match &st.qr_result {
            Ok(mat) => format!(
                "二次元コードを更新しました。バージョン {}、{} バイト。",
                mat.version, mat.payload_bytes
            ),
            Err(_) => {
                qr_overflow_guidance(st.include_address, st.contact.has_any_address(), st.ecc)
                    .to_string()
            }
        };
        uia::announce(hwnd, &msg);
    }
}

fn layout_qr_dialog(hwnd: HWND, st: &mut QrDialogState<'_>) {
    let mut rc: RECT = unsafe { core::mem::zeroed() };
    unsafe {
        GetClientRect(hwnd, &raw mut rc);
    }
    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    let dpi = get_window_dpi(hwnd);
    let m = scale_dpi(16, dpi);
    let close_h = scale_dpi(30, dpi);
    let close_w = scale_dpi(96, dpi);
    let info_h = scale_dpi(92, dpi);
    let opt_row_h = scale_dpi(26, dpi);
    let gap = scale_dpi(6, dpi);

    // 下から積み上げる（オプション 2 段構成で最小幅でも重なりゼロ）
    let close_y = (ch - m - close_h).max(m);
    let info_y = (close_y - scale_dpi(8, dpi) - info_h).max(m);
    let info_lbl_y = (info_y - scale_dpi(20, dpi)).max(m);
    let ecc_y = (info_lbl_y - scale_dpi(8, dpi) - opt_row_h).max(m);
    let chk_y = (ecc_y - gap - opt_row_h).max(m);

    // 上部の QR キャンバス領域
    let canvas_bottom = (chk_y - scale_dpi(10, dpi)).max(m + 20);
    st.canvas_rect = RECT {
        left: m,
        top: m,
        right: (cw - m).max(m + 20),
        bottom: canvas_bottom,
    };

    let full_w = (cw - m * 2).max(40);
    unsafe {
        MoveWindow(st.hwnd_exclude_addr, m, chk_y, full_w, opt_row_h, 1);

        let ecc_lbl_w = scale_dpi(132, dpi);
        let ecc_combo_w = scale_dpi(168, dpi).min((full_w - ecc_lbl_w - scale_dpi(8, dpi)).max(80));
        MoveWindow(st.hwnd_ecc_label, m, ecc_y, ecc_lbl_w, opt_row_h, 1);
        MoveWindow(
            st.hwnd_ecc_combo,
            m + ecc_lbl_w + scale_dpi(8, dpi),
            ecc_y,
            ecc_combo_w,
            scale_dpi(120, dpi),
            1,
        );

        MoveWindow(
            st.hwnd_info_label,
            m,
            info_lbl_y,
            full_w,
            scale_dpi(18, dpi),
            1,
        );
        MoveWindow(st.hwnd_info_edit, m, info_y, full_w, info_h, 1);
        let copy_w = scale_dpi(148, dpi);
        let close_x = (cw - m - close_w).max(m);
        let copy_x = (close_x - scale_dpi(8, dpi) - copy_w).max(m);
        MoveWindow(st.hwnd_copy_vcard, copy_x, close_y, copy_w, close_h, 1);
        MoveWindow(st.hwnd_close, close_x, close_y, close_w, close_h, 1);
        InvalidateRect(hwnd, null(), 1);
    }
}

fn draw_qr_canvas(hdc: windows_sys::Win32::Graphics::Gdi::HDC, st: &QrDialogState<'_>) {
    let area = st.canvas_rect;
    let avail_w = area.right - area.left;
    let avail_h = area.bottom - area.top;
    if avail_w <= 0 || avail_h <= 0 {
        return;
    }

    // ダークモードでも常に白背景・黒ドット固定でカメラ読み取り精度を保証する
    let theme = get_paint_theme();
    let border_clr = if theme.dark {
        rgb(78, 84, 96)
    } else {
        rgb(208, 215, 224)
    };
    unsafe {
        let white_brush = CreateSolidBrush(rgb(255, 255, 255));
        let black_brush = CreateSolidBrush(rgb(0, 0, 0));
        let border_brush = CreateSolidBrush(border_clr);
        FillRect(hdc, &raw const area, white_brush);
        FrameRect(hdc, &raw const area, border_brush);

        match &st.qr_result {
            Ok(mat) => {
                let total_modules = (mat.size as i32) + QUIET_ZONE * 2;
                let cell_px = (avail_w.min(avail_h)) / total_modules;
                if cell_px < 1 {
                    draw_canvas_message(
                        hdc,
                        area,
                        "表示領域が小さいため二次元コードを描画できません。ウィンドウを広げてください。",
                    );
                } else {
                    let draw_size = total_modules * cell_px;
                    let ox = area.left + (avail_w - draw_size) / 2 + QUIET_ZONE * cell_px;
                    let oy = area.top + (avail_h - draw_size) / 2 + QUIET_ZONE * cell_px;
                    for y in 0..mat.size {
                        let top = oy + (y as i32) * cell_px;
                        let bottom = top + cell_px;
                        let mut x = 0;
                        while x < mat.size {
                            if !mat.is_dark(x, y) {
                                x += 1;
                                continue;
                            }
                            let run_start = x;
                            while x < mat.size && mat.is_dark(x, y) {
                                x += 1;
                            }
                            let r = RECT {
                                left: ox + (run_start as i32) * cell_px,
                                top,
                                right: ox + (x as i32) * cell_px,
                                bottom,
                            };
                            FillRect(hdc, &raw const r, black_brush);
                        }
                    }
                }
            }
            Err(_) => {
                draw_canvas_message(
                    hdc,
                    area,
                    qr_overflow_guidance(st.include_address, st.contact.has_any_address(), st.ecc),
                );
            }
        }

        DeleteObject(white_brush.cast());
        DeleteObject(black_brush.cast());
        DeleteObject(border_brush.cast());
    }
}

unsafe fn draw_canvas_message(
    hdc: windows_sys::Win32::Graphics::Gdi::HDC,
    mut area: RECT,
    msg: &str,
) {
    let font = get_paint_theme().font;
    unsafe {
        let old_font = if !font.is_null() {
            SelectObject(hdc, font.cast())
        } else {
            null_mut()
        };
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, rgb(24, 28, 34));
        area.left += 16;
        area.right -= 16;
        with_wide(msg, |p| {
            let mut calc_rc = area;
            let text_h = DrawTextW(
                hdc,
                p,
                -1,
                &raw mut calc_rc,
                DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT,
            );
            let avail_h = (area.bottom - area.top).max(0);
            if text_h > 0 && text_h < avail_h {
                area.top += (avail_h - text_h) / 2;
                area.bottom = area.top + text_h;
            }
            DrawTextW(
                hdc,
                p,
                -1,
                &raw mut area,
                DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
            );
        });
        if !old_font.is_null() {
            SelectObject(hdc, old_font);
        }
    }
}

unsafe extern "system" fn qr_wnd_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    let res = catch_unwind(AssertUnwindSafe(|| unsafe {
        let ro_list: [HWND; 1] = get_modal_data::<QrDialogState<'_>>(hwnd)
            .map(|p| [(*p).hwnd_info_edit])
            .unwrap_or([null_mut()]);
        if let Some(handled) = handle_modal_theme_message(hwnd, msg, w_param, l_param, &ro_list) {
            return handled;
        }
        match msg {
            WM_CREATE => {
                let Some(st_ptr) = init_modal_data::<QrDialogState<'_>>(hwnd, l_param) else {
                    return -1;
                };
                let st = &mut *st_ptr;
                let font = get_paint_theme().font;

                st.hwnd_exclude_addr = create_checkbox(
                    hwnd,
                    "住所を含めない(&A)（読み取りやすくする）",
                    (0, 0, 10, 10),
                    IDC_EXCLUDE_ADDR as usize,
                    0,
                    !st.include_address,
                );

                st.hwnd_ecc_label = create_label(
                    hwnd,
                    "誤り訂正レベル(&E):",
                    (0, 0, 10, 10),
                    IDC_ECC_LABEL as usize,
                );
                st.hwnd_ecc_combo =
                    create_combobox(hwnd, (0, 0, 10, 10), IDC_ECC_COMBO as usize, false);
                for label in ["M（15%・標準）", "L（7%・容量優先）"] {
                    with_wide(label, |p| {
                        SendMessageW(st.hwnd_ecc_combo, CB_ADDSTRING, 0, p as LPARAM);
                    });
                }
                SendMessageW(
                    st.hwnd_ecc_combo,
                    CB_SETCURSEL,
                    usize::from(st.ecc == QrEccLevel::L),
                    0,
                );

                // 読み取り専用複数行 EDIT（STATIC ラベル直後 Z オーダー）
                st.hwnd_info_label = create_label(
                    hwnd,
                    "埋め込み情報(&I):",
                    (0, 0, 10, 10),
                    IDC_INFO_LABEL as usize,
                );
                st.hwnd_info_edit = with_wide("EDIT", |cls| {
                    CreateWindowExW(
                        WS_EX_CLIENTEDGE,
                        cls,
                        null(),
                        WS_CHILD
                            | WS_VISIBLE
                            | WS_TABSTOP
                            | WS_CLIPSIBLINGS
                            | WS_VSCROLL
                            | ES_MULTILINE as u32
                            | ES_READONLY as u32
                            | ES_AUTOVSCROLL as u32,
                        0,
                        0,
                        10,
                        10,
                        hwnd,
                        IDC_INFO_EDIT as _,
                        GetModuleHandleW(null()),
                        null(),
                    )
                });
                set_edit_limit_max(st.hwnd_info_edit);
                send_set_font(st.hwnd_info_edit, font);
                apply_standard_control_theme(st.hwnd_info_edit, false);

                st.hwnd_copy_vcard = create_push_button(
                    hwnd,
                    "vCard をコピー(&C)",
                    (0, 0, 10, 10),
                    ID_COPY_VCARD as usize,
                    false,
                );
                st.hwnd_close =
                    create_push_button(hwnd, "閉じる", (0, 0, 10, 10), ID_CLOSE as usize, true);

                layout_qr_dialog(hwnd, st);
                regenerate_qr(hwnd, st, false);
                SetFocus(st.hwnd_close);
                0
            }
            WM_GETMINMAXINFO => {
                if l_param != 0 {
                    let dpi = get_window_dpi(hwnd);
                    let mmi = &mut *(l_param as *mut MINMAXINFO);
                    mmi.ptMinTrackSize.x = scale_dpi(MIN_QR_W_DIP, dpi);
                    mmi.ptMinTrackSize.y = scale_dpi(MIN_QR_H_DIP, dpi);
                }
                0
            }
            WM_SIZE => {
                if let Some(st_ptr) = get_modal_data::<QrDialogState<'_>>(hwnd) {
                    layout_qr_dialog(hwnd, &mut *st_ptr);
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = core::mem::zeroed();
                let hdc = BeginPaint(hwnd, &raw mut ps);
                if let Some(st_ptr) = get_modal_data::<QrDialogState<'_>>(hwnd) {
                    draw_qr_canvas(hdc, &*st_ptr);
                }
                EndPaint(hwnd, &raw mut ps);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (ID_CLOSE as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                let Some(st_ptr) = get_modal_data::<QrDialogState<'_>>(hwnd) else {
                    return 0;
                };
                let st = &mut *st_ptr;
                if id == IDC_EXCLUDE_ADDR && code == BN_CLICKED {
                    let excluded = SendMessageW(st.hwnd_exclude_addr, BM_GETCHECK, 0, 0)
                        == BST_CHECKED as isize;
                    st.include_address = !excluded;
                    regenerate_qr(hwnd, st, true);
                } else if id == IDC_ECC_COMBO && code == CBN_SELCHANGE {
                    let sel = SendMessageW(st.hwnd_ecc_combo, CB_GETCURSEL, 0, 0);
                    st.ecc = if sel == 1 {
                        QrEccLevel::L
                    } else {
                        QrEccLevel::M
                    };
                    regenerate_qr(hwnd, st, true);
                } else if id == ID_COPY_VCARD && code == BN_CLICKED {
                    let payload = build_qr_vcard_payload(st.contact, st.include_address);
                    match copy_text_to_clipboard(hwnd, &payload) {
                        Ok(()) => {
                            uia::announce(hwnd, "vCard テキストをクリップボードにコピーしました。");
                        }
                        Err(e) => show_error(hwnd, "コピーエラー", &e),
                    }
                } else if id == ID_CLOSE && code == BN_CLICKED {
                    st.done.set(true);
                }
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<QrDialogState<'_>>(hwnd) {
                    (*st_ptr).done.set(true);
                }
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

pub(crate) fn show_qr_dialog(
    parent: HWND,
    contact: &Contact,
    include_address: bool,
    ecc: QrEccLevel,
) -> QrDialogResult {
    register_modal_class(CLASS_NAME, qr_wnd_proc);
    let mut state = QrDialogState {
        contact,
        include_address,
        ecc,
        qr_result: Err(QrError::DataTooLong { payload_bytes: 0 }),
        canvas_rect: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        hwnd_exclude_addr: null_mut(),
        hwnd_ecc_label: null_mut(),
        hwnd_ecc_combo: null_mut(),
        hwnd_info_label: null_mut(),
        hwnd_info_edit: null_mut(),
        hwnd_copy_vcard: null_mut(),
        hwnd_close: null_mut(),
        done: Cell::new(false),
    };
    let title = format!("二次元コード表示 - {}", contact.display_name());
    let dlg = create_modal_window(
        CLASS_NAME,
        &title,
        parent,
        (460, 560),
        true,
        (&raw mut state).cast(),
    );
    if !dlg.is_null() {
        run_modal_loop(
            dlg,
            parent,
            || state.done.get(),
            &ModalLoopConfig {
                on_default_enter: Some(ID_CLOSE),
                on_cancel_esc: Some(ID_CLOSE),
                multiline_ro_edits: &[state.hwnd_info_edit],
                ..Default::default()
            },
        );
    }
    QrDialogResult {
        include_address: state.include_address,
        ecc: state.ecc,
    }
}
