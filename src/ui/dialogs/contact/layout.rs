//! 登録・編集ダイアログのコントロール生成とグループ配置レイアウト。

use std::ptr::null;

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    LVCF_WIDTH, LVCOLUMNW, LVITEMW, LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetClientRect, SendMessageW, WS_CHILD, WS_CLIPSIBLINGS, WS_TABSTOP, WS_VISIBLE,
};

use quickcard::model::PREFECTURES;

use super::super::super::ffi_ext::*;
use super::super::super::helpers::{
    create_combobox, create_push_button, create_right_label, create_single_line_edit,
    get_window_dpi, scale_dpi, send_set_font, set_edit_cue_banner, set_window_text, with_wide,
};
use super::super::super::listview::apply_listview_theme;
use super::super::super::theme::get_paint_theme;
use super::form_state::{apply_cat_checks, capture_raw_input};
use super::{
    ContactDialogState, ContactInitialFocus, ID_CANCEL, ID_SAVE, IDC_BUILDING, IDC_CAT, IDC_CITY,
    IDC_EMAIL, IDC_FIRST, IDC_KANA_FIRST, IDC_KANA_LAST, IDC_LAST, IDC_MEMO, IDC_PHONE, IDC_POSTAL,
    IDC_PREF, IDC_STREET,
};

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

pub(super) unsafe fn init_contact_controls(hwnd: HWND, st: &mut ContactDialogState) {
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

    // 2〜5. 名前・フリガナ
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
