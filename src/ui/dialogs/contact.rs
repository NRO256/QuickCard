//! 登録・編集モーダルダイアログ（13 項目・重複なしアクセスキー・47 都道府県・強制ブロック検証）。

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    LVCF_WIDTH, LVCOLUMNW, LVITEMW, LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL, NMHDR, NMLISTVIEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetClientRect, GetParent, GetWindowTextLengthW, SendMessageW, WM_CLOSE,
    WM_COMMAND, WM_CREATE, WM_NOTIFY, WM_PAINT, WS_CHILD, WS_CLIPSIBLINGS, WS_TABSTOP, WS_VISIBLE,
};

use quickcard::history::UndoHistory;
use quickcard::model::{Category, Contact, PREFECTURES, UNCATEGORIZED_ID};
use quickcard::validation::{
    RawContactInput, ValidatedContactInput, ValidationError, validate_contact_fields,
};

use super::super::ffi_ext::*;
use super::super::helpers::{
    confirm_yes_no_default_no, create_combobox, create_push_button, create_right_label,
    create_single_line_edit, draw_horizontal_divider, get_window_dpi, get_window_text, scale_dpi,
    send_set_font, set_edit_cue_banner, set_window_text, show_error, with_wide,
};
use super::super::listview::apply_listview_theme;
use super::super::theme::get_paint_theme;
use super::super::uia;
use super::modal::{
    ModalLoopConfig, create_modal_window, default_modal_def_proc, get_modal_data,
    handle_modal_theme_message, init_modal_data, register_modal_class, run_modal_loop,
};

const CLASS_NAME: &str = "QuickCardContactDlg";
const ID_SAVE: u16 = 1;
const ID_CANCEL: u16 = 2;
const ID_UNDO: u16 = 101;
const ID_REDO: u16 = 102;

const IDC_CAT: usize = 301;
const IDC_LAST: usize = 302;
const IDC_FIRST: usize = 303;
const IDC_KANA_LAST: usize = 304;
const IDC_KANA_FIRST: usize = 305;
const IDC_EMAIL: usize = 306;
const IDC_PHONE: usize = 307;
const IDC_POSTAL: usize = 308;
const IDC_PREF: usize = 309;
const IDC_CITY: usize = 310;
const IDC_STREET: usize = 311;
const IDC_BUILDING: usize = 312;
const IDC_MEMO: usize = 313;

struct FieldLayout {
    margin: i32,
    label_w: i32,
    field_x: i32,
    field_w: i32,
    ctrl_h: i32,
    row_h: i32,
}

struct TextFieldSpec<'a> {
    label_id: usize,
    label_text: &'a str,
    edit_id: usize,
    initial: &'a str,
    cue_banner: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContactInitialFocus {
    LastName,
    FirstName,
}

impl FieldLayout {
    fn add_text_field(&self, parent: HWND, y: &mut i32, spec: TextFieldSpec<'_>) -> HWND {
        let _ = create_right_label(
            parent,
            spec.label_text,
            (self.margin, *y, self.label_w, self.ctrl_h),
            spec.label_id,
        );
        let edit = create_single_line_edit(
            parent,
            (self.field_x, *y, self.field_w, self.ctrl_h),
            spec.edit_id,
            spec.initial,
        );
        if let Some(hint) = spec.cue_banner {
            set_edit_cue_banner(edit, hint);
        }
        *y += self.row_h;
        edit
    }
}

struct ContactDialogState {
    categories: Vec<Category>,
    initial: RawContactInput,
    initial_focus: ContactInitialFocus,
    hwnd_cat: HWND,
    hwnd_last: HWND,
    hwnd_first: HWND,
    hwnd_kana_last: HWND,
    hwnd_kana_first: HWND,
    hwnd_email: HWND,
    hwnd_phone: HWND,
    hwnd_postal: HWND,
    hwnd_pref: HWND,
    hwnd_city: HWND,
    hwnd_street: HWND,
    hwnd_building: HWND,
    hwnd_memo: HWND,
    divider_ys: [i32; 4],
    divider_left: i32,
    divider_right: i32,
    history: UndoHistory<RawContactInput>,
    initial_snapshot: RawContactInput,
    last_snapshot: RawContactInput,
    suppress_history: bool,
    suppress_cat_notify: bool,
    result: Option<ValidatedContactInput>,
    done: Cell<bool>,
}

/// カテゴリーチェック変更時の排他制御（「未分類」とユーザーカテゴリーの排他・最低 1 件維持）を算出する純粋関数。
fn resolve_category_check_toggle(
    categories: &[Category],
    current_checked: &[bool],
    toggled_idx: usize,
    is_now_checked: bool,
) -> Vec<bool> {
    let mut next = current_checked.to_vec();
    if toggled_idx >= categories.len() || toggled_idx >= next.len() {
        return next;
    }
    next[toggled_idx] = is_now_checked;
    let is_uncat = categories[toggled_idx].id == UNCATEGORIZED_ID;
    let uncat_idx = categories.iter().position(|c| c.id == UNCATEGORIZED_ID);

    if is_uncat {
        if is_now_checked {
            // 「未分類」をオンにしたら他のカテゴリーをすべてオフにする
            for (i, flag) in next.iter_mut().enumerate() {
                if i != toggled_idx {
                    *flag = false;
                }
            }
        } else {
            // 他のカテゴリーが 1 つも選ばれていなければ「未分類」を維持する
            let any_other = next
                .iter()
                .enumerate()
                .any(|(i, &checked)| i != toggled_idx && checked);
            if !any_other {
                next[toggled_idx] = true;
            }
        }
    } else if is_now_checked {
        // ユーザーカテゴリーをオンにしたら「未分類」をオフにする
        if let Some(u) = uncat_idx {
            next[u] = false;
        }
    } else {
        // すべてのユーザーカテゴリーがオフになったら「未分類」を自動オンにする
        let any_user = categories
            .iter()
            .enumerate()
            .any(|(i, c)| c.id != UNCATEGORIZED_ID && next.get(i).copied().unwrap_or(false));
        if !any_user && let Some(u) = uncat_idx {
            next[u] = true;
        }
    }
    next
}

unsafe fn is_cat_row_checked(hwnd_list: HWND, idx: usize) -> bool {
    let state = unsafe {
        SendMessageW(
            hwnd_list,
            LVM_GETITEMSTATE,
            idx,
            LVIS_STATEIMAGEMASK as LPARAM,
        )
    } as u32;
    state_to_checked(state)
}

unsafe fn set_cat_row_checked(hwnd_list: HWND, idx: usize, checked: bool) {
    let mut item: LVITEMW = unsafe { core::mem::zeroed() };
    item.stateMask = LVIS_STATEIMAGEMASK;
    item.state = checked_to_state(checked);
    unsafe {
        SendMessageW(
            hwnd_list,
            LVM_SETITEMSTATE,
            idx,
            (&raw const item) as LPARAM,
        );
    }
}

unsafe fn apply_cat_checks(st: &mut ContactDialogState, category_ids: &[String]) {
    st.suppress_cat_notify = true;
    let has_user = st
        .categories
        .iter()
        .any(|c| c.id != UNCATEGORIZED_ID && category_ids.contains(&c.id));
    for (i, cat) in st.categories.iter().enumerate() {
        let checked = if cat.id == UNCATEGORIZED_ID {
            !has_user
        } else {
            category_ids.contains(&cat.id)
        };
        unsafe { set_cat_row_checked(st.hwnd_cat, i, checked) };
    }
    st.suppress_cat_notify = false;
}

/// `CBS_DROPDOWN` の `CBN_SELCHANGE` 発火時点では内部 EDIT のテキストがまだ旧値のままのため、
/// `CB_GETCURSEL` + `CB_GETLBTEXT` で新しい選択文字列を直接取得する。
unsafe fn get_combobox_selected_text(hwnd_combo: HWND) -> Option<String> {
    let sel = unsafe { SendMessageW(hwnd_combo, CB_GETCURSEL, 0, 0) };
    if sel < 0 {
        return None;
    }
    let len = unsafe { SendMessageW(hwnd_combo, CB_GETLBTEXTLEN, sel as usize, 0) };
    if len < 0 {
        return None;
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let copied = unsafe {
        SendMessageW(
            hwnd_combo,
            CB_GETLBTEXT,
            sel as usize,
            buf.as_mut_ptr() as LPARAM,
        )
    };
    if copied < 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..copied as usize]))
}

unsafe fn capture_raw_input_with_pref(
    st: &ContactDialogState,
    pref_override: Option<String>,
) -> RawContactInput {
    let mut category_ids = Vec::new();
    for (i, cat) in st.categories.iter().enumerate() {
        if cat.id != UNCATEGORIZED_ID && unsafe { is_cat_row_checked(st.hwnd_cat, i) } {
            category_ids.push(cat.id.clone());
        }
    }
    if category_ids.is_empty() {
        category_ids.push(UNCATEGORIZED_ID.to_string());
    }
    RawContactInput {
        category_ids,
        last_name: get_window_text(st.hwnd_last),
        first_name: get_window_text(st.hwnd_first),
        last_name_kana: get_window_text(st.hwnd_kana_last),
        first_name_kana: get_window_text(st.hwnd_kana_first),
        email: get_window_text(st.hwnd_email),
        phone: get_window_text(st.hwnd_phone),
        postal_code: get_window_text(st.hwnd_postal),
        prefecture: pref_override.unwrap_or_else(|| get_window_text(st.hwnd_pref)),
        city: get_window_text(st.hwnd_city),
        street: get_window_text(st.hwnd_street),
        building: get_window_text(st.hwnd_building),
        memo: get_window_text(st.hwnd_memo),
    }
}

unsafe fn capture_raw_input(st: &ContactDialogState) -> RawContactInput {
    unsafe { capture_raw_input_with_pref(st, None) }
}

unsafe fn apply_raw_input(st: &mut ContactDialogState, snap: &RawContactInput) {
    st.suppress_history = true;
    unsafe { apply_cat_checks(st, &snap.category_ids) };
    set_window_text(st.hwnd_last, &snap.last_name);
    set_window_text(st.hwnd_first, &snap.first_name);
    set_window_text(st.hwnd_kana_last, &snap.last_name_kana);
    set_window_text(st.hwnd_kana_first, &snap.first_name_kana);
    set_window_text(st.hwnd_email, &snap.email);
    set_window_text(st.hwnd_phone, &snap.phone);
    set_window_text(st.hwnd_postal, &snap.postal_code);
    // 都道府県コンボの選択状態とエディット表示を同期
    let pref_sel = if snap.prefecture.is_empty() {
        Some(0usize)
    } else {
        PREFECTURES
            .iter()
            .position(|&p| p == snap.prefecture)
            .map(|i| i + 1)
    };
    unsafe {
        SendMessageW(
            st.hwnd_pref,
            CB_SETCURSEL,
            pref_sel.unwrap_or(usize::MAX),
            0,
        );
    }
    set_window_text(st.hwnd_pref, &snap.prefecture);
    set_window_text(st.hwnd_city, &snap.city);
    set_window_text(st.hwnd_street, &snap.street);
    set_window_text(st.hwnd_building, &snap.building);
    set_window_text(st.hwnd_memo, &snap.memo);
    st.last_snapshot = snap.clone();
    st.suppress_history = false;

    // フォーカス中の入力欄がある場合、キャレットをテキスト末尾へ配置して続けて入力しやすくする
    let focus = unsafe { GetFocus() };
    let edits = [
        st.hwnd_last,
        st.hwnd_first,
        st.hwnd_kana_last,
        st.hwnd_kana_first,
        st.hwnd_email,
        st.hwnd_phone,
        st.hwnd_postal,
        st.hwnd_city,
        st.hwnd_street,
        st.hwnd_building,
        st.hwnd_memo,
    ];
    if edits.contains(&focus) {
        let len = unsafe { GetWindowTextLengthW(focus) }.max(0) as usize;
        unsafe {
            SendMessageW(focus, EM_SETSEL, len, len as LPARAM);
        }
    } else if focus == st.hwnd_pref || unsafe { GetParent(focus) } == st.hwnd_pref {
        let len = snap
            .prefecture
            .encode_utf16()
            .count()
            .min(u16::MAX as usize) as u32;
        let sel = ((len << 16) | len) as LPARAM;
        unsafe {
            SendMessageW(st.hwnd_pref, CB_SETEDITSEL, 0, sel);
        }
    }
}

unsafe fn init_contact_controls(hwnd: HWND, st: &mut ContactDialogState) {
    let dpi = get_window_dpi(hwnd);
    let font = get_paint_theme().font;

    let lay = FieldLayout {
        margin: scale_dpi(16, dpi),
        label_w: scale_dpi(144, dpi),
        field_x: scale_dpi(16, dpi) + scale_dpi(144, dpi) + scale_dpi(8, dpi),
        field_w: scale_dpi(314, dpi),
        ctrl_h: scale_dpi(24, dpi),
        row_h: scale_dpi(27, dpi),
    };
    let group_gap = scale_dpi(10, dpi);
    st.divider_left = lay.margin;
    st.divider_right = lay.field_x + lay.field_w;
    let mut y = lay.margin;

    // グループ 1: 基本情報（カテゴリー・姓・名・セイ・メイ）
    let _ = create_right_label(
        hwnd,
        "カテゴリー(&C):",
        (lay.margin, y, lay.label_w, lay.ctrl_h),
        201,
    );
    let cat_list_h = scale_dpi(68, dpi);
    st.hwnd_cat = with_wide("SysListView32", |cls| unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            cls,
            null(),
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_CLIPSIBLINGS
                | LVS_REPORT
                | LVS_NOCOLUMNHEADER
                | LVS_SINGLESEL
                | LVS_SHOWSELALWAYS,
            lay.field_x,
            y,
            lay.field_w,
            cat_list_h,
            hwnd,
            IDC_CAT as _,
            GetModuleHandleW(null()),
            null(),
        )
    });
    send_set_font(st.hwnd_cat, font);
    unsafe {
        let ex = LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER;
        SendMessageW(
            st.hwnd_cat,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            ex as WPARAM,
            ex as LPARAM,
        );
        let mut col: LVCOLUMNW = core::mem::zeroed();
        col.mask = LVCF_WIDTH;
        col.cx = (lay.field_w - scale_dpi(24, dpi)).max(scale_dpi(120, dpi));
        SendMessageW(
            st.hwnd_cat,
            LVM_INSERTCOLUMNW,
            0,
            (&raw const col) as LPARAM,
        );
    }
    apply_listview_theme(st.hwnd_cat);
    st.suppress_cat_notify = true;
    for (i, cat) in st.categories.iter().enumerate() {
        with_wide(&cat.name, |p| unsafe {
            let mut item: LVITEMW = core::mem::zeroed();
            item.mask = LVIF_TEXT;
            item.iItem = i as i32;
            item.pszText = p.cast_mut();
            SendMessageW(st.hwnd_cat, LVM_INSERTITEMW, 0, (&raw const item) as LPARAM);
        });
    }
    unsafe {
        // アイテム挿入後に実測クライアント幅（スクロールバー考慮済み）へ列幅を合わせ、横スクロールを防止
        let mut cat_rc: RECT = core::mem::zeroed();
        if GetClientRect(st.hwnd_cat, &raw mut cat_rc) != 0 {
            let inner_w = (cat_rc.right - cat_rc.left - scale_dpi(4, dpi)).max(scale_dpi(120, dpi));
            SendMessageW(st.hwnd_cat, LVM_SETCOLUMNWIDTH, 0, inner_w as LPARAM);
        }
        apply_cat_checks(st, &st.initial.category_ids.clone());
    }
    if !st.categories.is_empty() {
        unsafe {
            let mut item: LVITEMW = core::mem::zeroed();
            item.stateMask = LVIS_FOCUSED | LVIS_SELECTED;
            item.state = LVIS_FOCUSED | LVIS_SELECTED;
            SendMessageW(
                st.hwnd_cat,
                LVM_SETITEMSTATE,
                0,
                (&raw const item) as LPARAM,
            );
        }
    }
    y += cat_list_h + scale_dpi(6, dpi);

    // 2〜8. 名前・フリガナ・連絡先・郵便番号
    st.hwnd_last = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 202,
            label_text: "姓(&L) [必須]:",
            edit_id: IDC_LAST,
            initial: &st.initial.last_name,
            cue_banner: None,
        },
    );
    st.hwnd_first = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 203,
            label_text: "名(&F):",
            edit_id: IDC_FIRST,
            initial: &st.initial.first_name,
            cue_banner: None,
        },
    );
    st.hwnd_kana_last = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 204,
            label_text: "セイ(&K):",
            edit_id: IDC_KANA_LAST,
            initial: &st.initial.last_name_kana,
            cue_banner: Some("例: ヤマダ"),
        },
    );
    st.hwnd_kana_first = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 205,
            label_text: "メイ(&M):",
            edit_id: IDC_KANA_FIRST,
            initial: &st.initial.first_name_kana,
            cue_banner: Some("例: タロウ"),
        },
    );

    // グループ 2: 連絡先（メールアドレス・電話番号）
    st.divider_ys[0] = y + group_gap / 2 - 1;
    y += group_gap;
    st.hwnd_email = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 206,
            label_text: "メールアドレス(&E):",
            edit_id: IDC_EMAIL,
            initial: &st.initial.email,
            cue_banner: Some("例: example@example.com"),
        },
    );
    st.hwnd_phone = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 207,
            label_text: "電話番号(&T):",
            edit_id: IDC_PHONE,
            initial: &st.initial.phone,
            cue_banner: Some("例: 090-1234-5678"),
        },
    );

    // グループ 3: 住所（郵便番号・都道府県・市区町村・番地・建物名）
    st.divider_ys[1] = y + group_gap / 2 - 1;
    y += group_gap;
    st.hwnd_postal = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 208,
            label_text: "郵便番号(&Z):",
            edit_id: IDC_POSTAL,
            initial: &st.initial.postal_code,
            cue_banner: Some("例: 123-4567"),
        },
    );

    // 9. 都道府県（CBS_DROPDOWN・47候補＋手入力可）
    let _ = create_right_label(
        hwnd,
        "都道府県(&P):",
        (lay.margin, y, lay.label_w, lay.ctrl_h),
        209,
    );
    st.hwnd_pref = create_combobox(
        hwnd,
        (lay.field_x, y, lay.field_w, scale_dpi(240, dpi)),
        IDC_PREF,
        true,
    );
    with_wide("", |p| unsafe {
        SendMessageW(st.hwnd_pref, CB_ADDSTRING, 0, p as LPARAM);
    });
    for pref in PREFECTURES {
        with_wide(pref, |p| unsafe {
            SendMessageW(st.hwnd_pref, CB_ADDSTRING, 0, p as LPARAM);
        });
    }
    set_window_text(st.hwnd_pref, &st.initial.prefecture);
    y += lay.row_h;

    // 10〜12. 市区町村・番地・建物名
    st.hwnd_city = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 210,
            label_text: "市区町村(&I):",
            edit_id: IDC_CITY,
            initial: &st.initial.city,
            cue_banner: None,
        },
    );
    st.hwnd_street = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 211,
            label_text: "番地(&R):",
            edit_id: IDC_STREET,
            initial: &st.initial.street,
            cue_banner: None,
        },
    );
    st.hwnd_building = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 212,
            label_text: "建物名(&B):",
            edit_id: IDC_BUILDING,
            initial: &st.initial.building,
            cue_banner: None,
        },
    );

    // グループ 4: メモ
    st.divider_ys[2] = y + group_gap / 2 - 1;
    y += group_gap;
    st.hwnd_memo = lay.add_text_field(
        hwnd,
        &mut y,
        TextFieldSpec {
            label_id: 213,
            label_text: "メモ(&N):",
            edit_id: IDC_MEMO,
            initial: &st.initial.memo,
            cue_banner: Some("例: 紹介者・勤務先・備考など（vCard/QRには含まれません）"),
        },
    );

    // ボタン行上部区切り線
    st.divider_ys[3] = y + scale_dpi(4, dpi);
    y += scale_dpi(12, dpi);

    // ボタン
    let btn_w = scale_dpi(108, dpi);
    let btn_h = scale_dpi(30, dpi);
    let right_edge = lay.field_x + lay.field_w;
    let cancel_x = right_edge - btn_w;
    let save_x = cancel_x - scale_dpi(8, dpi) - btn_w;

    let _btn_save = create_push_button(
        hwnd,
        "保存(&S)",
        (save_x, y, btn_w, btn_h),
        ID_SAVE as usize,
        true,
    );
    let _btn_cancel = create_push_button(
        hwnd,
        "キャンセル",
        (cancel_x, y, btn_w, btn_h),
        ID_CANCEL as usize,
        false,
    );

    unsafe {
        let snap = capture_raw_input(st);
        st.initial_snapshot = snap.clone();
        st.last_snapshot = snap;
        st.suppress_history = false;
        let focus_target = match st.initial_focus {
            ContactInitialFocus::LastName => st.hwnd_last,
            ContactInitialFocus::FirstName => st.hwnd_first,
        };
        SetFocus(focus_target);
    }
}

fn has_unsaved_changes(initial_snapshot: &RawContactInput, current: &RawContactInput) -> bool {
    current != initial_snapshot
}

unsafe fn try_close_contact_dialog(hwnd: HWND, st: &mut ContactDialogState) {
    let current = unsafe { capture_raw_input(st) };
    if has_unsaved_changes(&st.initial_snapshot, &current) {
        let prev_focus = unsafe { GetFocus() };
        let discard = confirm_yes_no_default_no(
            hwnd,
            "変更破棄の確認",
            "入力中の内容が破棄されます。保存せずに閉じますか？",
        );
        if !discard {
            if !prev_focus.is_null() {
                unsafe {
                    SetFocus(prev_focus);
                }
            }
            return;
        }
    }
    st.done.set(true);
}

unsafe fn handle_contact_save(hwnd: HWND, st: &mut ContactDialogState) {
    let raw = unsafe { capture_raw_input(st) };
    match validate_contact_fields(&raw) {
        Ok(valid) => {
            st.result = Some(valid);
            st.done.set(true);
        }
        Err(err) => {
            show_error(hwnd, "入力エラー", &err.to_string());
            let target = match err {
                ValidationError::EmptyLastName => st.hwnd_last,
                ValidationError::InvalidEmail => st.hwnd_email,
            };
            unsafe {
                SetFocus(target);
                SendMessageW(target, EM_SETSEL, 0, -1);
            }
        }
    }
}

unsafe fn handle_contact_command(hwnd: HWND, st: &mut ContactDialogState, id: u16, code: u32) {
    if id == ID_UNDO {
        let current = unsafe { capture_raw_input(st) };
        if let Some((_, prev)) = st.history.commit_undo(current) {
            unsafe { apply_raw_input(st, &prev) };
            uia::announce(hwnd, "入力を元に戻しました。");
        } else {
            uia::announce(hwnd, "元に戻す入力履歴がありません。");
        }
        return;
    }
    if id == ID_REDO {
        let current = unsafe { capture_raw_input(st) };
        if let Some((_, next)) = st.history.commit_redo(current) {
            unsafe { apply_raw_input(st, &next) };
            uia::announce(hwnd, "入力をやり直しました。");
        } else {
            uia::announce(hwnd, "やり直す入力履歴がありません。");
        }
        return;
    }
    if (id as usize >= IDC_CAT && id as usize <= IDC_MEMO)
        && (code == EN_CHANGE || code == CBN_SELCHANGE || code == CBN_EDITCHANGE)
    {
        if !st.suppress_history {
            let pref_override = if id as usize == IDC_PREF && code == CBN_SELCHANGE {
                unsafe { get_combobox_selected_text(st.hwnd_pref) }
            } else {
                None
            };
            let current = unsafe { capture_raw_input_with_pref(st, pref_override) };
            if current != st.last_snapshot {
                let prev = core::mem::replace(&mut st.last_snapshot, current);
                st.history.push("入力変更", prev);
            }
        }
        return;
    }
    if id == ID_SAVE && code == BN_CLICKED {
        unsafe { handle_contact_save(hwnd, st) };
    } else if id == ID_CANCEL && code == BN_CLICKED {
        unsafe { try_close_contact_dialog(hwnd, st) };
    }
}

unsafe fn handle_contact_notify(st: &mut ContactDialogState, l_param: LPARAM) {
    if l_param == 0 || st.suppress_cat_notify {
        return;
    }
    let nmhdr = unsafe { &*(l_param as *const NMHDR) };
    if nmhdr.idFrom != IDC_CAT || nmhdr.code != LVN_ITEMCHANGED {
        return;
    }
    let nmlv = unsafe { &*(l_param as *const NMLISTVIEW) };
    if ((nmlv.uOldState ^ nmlv.uNewState) & LVIS_STATEIMAGEMASK) == 0 {
        return;
    }
    let idx = nmlv.iItem;
    if idx < 0 || (idx as usize) >= st.categories.len() {
        return;
    }
    let idx = idx as usize;
    let is_now_checked = state_to_checked(nmlv.uNewState);
    let current_checked: Vec<bool> = (0..st.categories.len())
        .map(|i| unsafe { is_cat_row_checked(st.hwnd_cat, i) })
        .collect();
    let next_checked =
        resolve_category_check_toggle(&st.categories, &current_checked, idx, is_now_checked);

    st.suppress_cat_notify = true;
    for (i, (&before, &after)) in current_checked.iter().zip(next_checked.iter()).enumerate() {
        if before != after {
            unsafe { set_cat_row_checked(st.hwnd_cat, i, after) };
        }
    }
    st.suppress_cat_notify = false;

    if !st.suppress_history {
        let current = unsafe { capture_raw_input(st) };
        if current != st.last_snapshot {
            let prev = core::mem::replace(&mut st.last_snapshot, current);
            st.history.push("入力変更", prev);
        }
    }
}

unsafe extern "system" fn contact_wnd_proc(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    let res = catch_unwind(AssertUnwindSafe(|| unsafe {
        if let Some(handled) = handle_modal_theme_message(hwnd, msg, w_param, l_param, &[]) {
            return handled;
        }
        match msg {
            WM_CREATE => {
                let Some(st_ptr) = init_modal_data::<ContactDialogState>(hwnd, l_param) else {
                    return -1;
                };
                init_contact_controls(hwnd, &mut *st_ptr);
                0
            }
            DM_GETDEFID => ((DC_HASDEFID as usize) << 16 | (ID_SAVE as usize)) as LRESULT,
            WM_COMMAND => {
                let id = loword(w_param);
                let code = hiword(w_param) as u32;
                let Some(st_ptr) = get_modal_data::<ContactDialogState>(hwnd) else {
                    return 0;
                };
                handle_contact_command(hwnd, &mut *st_ptr, id, code);
                0
            }
            WM_NOTIFY => {
                if let Some(st_ptr) = get_modal_data::<ContactDialogState>(hwnd) {
                    handle_contact_notify(&mut *st_ptr, l_param);
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = core::mem::zeroed();
                let hdc = BeginPaint(hwnd, &raw mut ps);
                if let Some(st_ptr) = get_modal_data::<ContactDialogState>(hwnd) {
                    let st = &*st_ptr;
                    for &dy in &st.divider_ys {
                        draw_horizontal_divider(hdc, st.divider_left, dy, st.divider_right);
                    }
                }
                EndPaint(hwnd, &raw mut ps);
                0
            }
            WM_CLOSE => {
                if let Some(st_ptr) = get_modal_data::<ContactDialogState>(hwnd) {
                    try_close_contact_dialog(hwnd, &mut *st_ptr);
                }
                0
            }
            _ => default_modal_def_proc(hwnd, msg, w_param, l_param),
        }
    }));
    res.unwrap_or(0)
}

/// 登録・編集ダイアログを表示する。保存時は検証済み入力値を返す。
pub(crate) fn show_contact_dialog(
    parent: HWND,
    categories: &[Category],
    initial_category_id: &str,
    existing: Option<&Contact>,
) -> Option<ValidatedContactInput> {
    let is_edit = existing.is_some();
    let initial = match existing {
        Some(c) => RawContactInput::from_contact(c),
        None => RawContactInput {
            category_ids: vec![
                if initial_category_id == "all" || initial_category_id.is_empty() {
                    UNCATEGORIZED_ID.to_string()
                } else {
                    initial_category_id.to_string()
                },
            ],
            ..Default::default()
        },
    };
    show_contact_dialog_with_draft(
        parent,
        categories,
        initial,
        is_edit,
        ContactInitialFocus::LastName,
    )
}

/// 初期下書き・初期フォーカスを指定して登録・編集ダイアログを表示する（複製登録対応）。
pub(crate) fn show_contact_dialog_with_draft(
    parent: HWND,
    categories: &[Category],
    initial: RawContactInput,
    is_edit: bool,
    initial_focus: ContactInitialFocus,
) -> Option<ValidatedContactInput> {
    register_modal_class(CLASS_NAME, contact_wnd_proc);
    let mut state = ContactDialogState {
        categories: categories.to_vec(),
        initial_snapshot: initial.clone(),
        last_snapshot: initial.clone(),
        initial,
        initial_focus,
        hwnd_cat: null_mut(),
        hwnd_last: null_mut(),
        hwnd_first: null_mut(),
        hwnd_kana_last: null_mut(),
        hwnd_kana_first: null_mut(),
        hwnd_email: null_mut(),
        hwnd_phone: null_mut(),
        hwnd_postal: null_mut(),
        hwnd_pref: null_mut(),
        hwnd_city: null_mut(),
        hwnd_street: null_mut(),
        hwnd_building: null_mut(),
        hwnd_memo: null_mut(),
        divider_ys: [0; 4],
        divider_left: 0,
        divider_right: 0,
        history: UndoHistory::default(),
        suppress_history: true,
        suppress_cat_notify: false,
        result: None,
        done: Cell::new(false),
    };
    let title = if is_edit {
        "連絡先の編集"
    } else {
        "連絡先の新規登録"
    };
    let dlg = create_modal_window(
        CLASS_NAME,
        title,
        parent,
        (498, 504),
        false,
        (&raw mut state).cast(),
    );
    if dlg.is_null() {
        return None;
    }
    run_modal_loop(
        dlg,
        parent,
        || state.done.get(),
        &ModalLoopConfig {
            on_default_enter: Some(ID_SAVE),
            on_cancel_esc: Some(ID_CANCEL),
            on_ctrl_s: Some(ID_SAVE),
            on_undo: Some(ID_UNDO),
            on_redo: Some(ID_REDO),
            ..Default::default()
        },
    );
    state.result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_categories() -> Vec<Category> {
        vec![
            Category {
                id: UNCATEGORIZED_ID.into(),
                name: "未分類".into(),
                order: 0,
            },
            Category {
                id: "work".into(),
                name: "仕事".into(),
                order: 1,
            },
            Category {
                id: "club".into(),
                name: "役員会".into(),
                order: 2,
            },
        ]
    }

    #[test]
    fn test_resolve_category_check_toggle_exclusivity() {
        let cats = sample_categories();
        // 未分類のみオン → 仕事をオンにすると未分類が自動オフになる
        assert_eq!(
            resolve_category_check_toggle(&cats, &[true, false, false], 1, true),
            vec![false, true, false]
        );
        // 仕事がオン → 役員会もオンにすると複数所属になる
        assert_eq!(
            resolve_category_check_toggle(&cats, &[false, true, false], 2, true),
            vec![false, true, true]
        );
        // 仕事・役員会がオン → 未分類をオンにすると他がすべてオフになる
        assert_eq!(
            resolve_category_check_toggle(&cats, &[false, true, true], 0, true),
            vec![true, false, false]
        );
        // 未分類のみオン → 未分類をオフにしようとしても維持される
        assert_eq!(
            resolve_category_check_toggle(&cats, &[true, false, false], 0, false),
            vec![true, false, false]
        );
        // 仕事のみオン → 仕事をオフにすると未分類が自動オンになる
        assert_eq!(
            resolve_category_check_toggle(&cats, &[false, true, false], 1, false),
            vec![true, false, false]
        );
        // 範囲外インデックスは元の状態をそのまま返す
        assert_eq!(
            resolve_category_check_toggle(&cats, &[true, false, false], 99, true),
            vec![true, false, false]
        );
    }

    #[test]
    fn test_has_unsaved_changes_detects_diff() {
        let base = RawContactInput {
            category_ids: vec![UNCATEGORIZED_ID.into()],
            last_name: "山田".into(),
            ..Default::default()
        };
        assert!(!has_unsaved_changes(&base, &base));
        let mut edited = base.clone();
        edited.first_name = "太郎".into();
        assert!(has_unsaved_changes(&base, &edited));
    }
}
