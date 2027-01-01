//! メニューバー・右クリックコンテキストメニュー・メニュー状態同期・コマンドディスパッチ。

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuItem, CreateMenu, CreatePopupMenu, DestroyMenu, EnableMenuItem, HMENU,
    SendMessageW, TrackPopupMenu, WM_CLOSE,
};

use quickcard::direct_action::{build_google_maps_url, build_mailto_url};
use quickcard::model::{MissingFieldFilter, SortKey, SortOrder};

use super::actions::*;
use super::view::focused_contact_clone;
use crate::ui::ffi_ext::*;
use crate::ui::helpers::with_wide;
use crate::ui::state::*;

pub(super) fn build_menu_bar() -> HMENU {
    unsafe {
        let menu = CreateMenu();

        let file_menu = CreatePopupMenu();
        append_str(file_menu, IDM_FILE_NEW, "新規登録(&N)...\tCtrl+N");
        append_str(
            file_menu,
            IDM_FILE_IMPORT_VCARD,
            "vCard インポート(&I)...\tCtrl+Shift+I",
        );
        append_str(
            file_menu,
            IDM_FILE_EXPORT_VCARD,
            "vCard エクスポート(&V)...\tCtrl+Shift+V",
        );
        append_str(
            file_menu,
            IDM_FILE_EXPORT_ML,
            "メーリングリスト出力(&M)...\tCtrl+E",
        );
        append_str(
            file_menu,
            IDM_FILE_EXPORT_CSV,
            "全件カンマ区切りエクスポート(&C)...\tCtrl+Shift+E",
        );
        AppendMenuW(file_menu, MF_SEPARATOR, 0, null());
        append_str(
            file_menu,
            IDM_FILE_ENCRYPTION,
            "パスワード暗号化の設定(&P)...",
        );
        AppendMenuW(file_menu, MF_SEPARATOR, 0, null());
        append_str(file_menu, IDM_FILE_EXIT, "終了(&X)\tAlt+F4");
        append_popup(menu, file_menu, "ファイル(&F)");

        let edit_menu = CreatePopupMenu();
        append_str(edit_menu, IDM_EDIT_UNDO, "元に戻す(&Z)\tCtrl+Z");
        append_str(edit_menu, IDM_EDIT_REDO, "やり直し(&Y)\tCtrl+Y");
        AppendMenuW(edit_menu, MF_SEPARATOR, 0, null());
        append_str(edit_menu, IDM_EDIT_EDIT, "編集(&E)...\tEnter / F2");
        append_str(
            edit_menu,
            IDM_EDIT_DUPLICATE,
            "複製して新規登録(&K)...\tCtrl+D",
        );
        append_str(edit_menu, IDM_EDIT_DELETE, "削除(&D)\tDelete");
        append_str(
            edit_menu,
            IDM_EDIT_BULK_DELETE,
            "チェック済み項目を一括削除(&R)...",
        );
        AppendMenuW(edit_menu, MF_SEPARATOR, 0, null());
        let copy_menu = CreatePopupMenu();
        append_str(
            copy_menu,
            IDM_EDIT_COPY_SUMMARY,
            "連絡先情報をコピー(&S)\tCtrl+C",
        );
        append_str(copy_menu, IDM_EDIT_COPY_EMAIL, "メールアドレスをコピー(&E)");
        append_str(copy_menu, IDM_EDIT_COPY_PHONE, "電話番号をコピー(&T)");
        append_str(copy_menu, IDM_EDIT_COPY_ADDRESS, "住所をコピー(&A)");
        append_popup(edit_menu, copy_menu, "コピー(&C)");
        AppendMenuW(edit_menu, MF_SEPARATOR, 0, null());
        append_str(
            edit_menu,
            IDM_EDIT_CHECK_ALL_VISIBLE,
            "表示中をすべてチェック(&A)\tCtrl+A",
        );
        append_str(
            edit_menu,
            IDM_EDIT_UNCHECK_ALL,
            "すべてチェック解除(&U)\tCtrl+Shift+A",
        );
        AppendMenuW(edit_menu, MF_SEPARATOR, 0, null());
        append_str(edit_menu, IDM_EDIT_FOCUS_SEARCH, "検索欄へ移動(&F)\tCtrl+F");
        append_popup(menu, edit_menu, "編集(&E)");

        let view_menu = CreatePopupMenu();
        let sort_menu = CreatePopupMenu();
        append_str(sort_menu, IDM_VIEW_SORT_KANA_ASC, "フリガナ昇順(&1)");
        append_str(sort_menu, IDM_VIEW_SORT_KANA_DESC, "フリガナ降順(&2)");
        append_str(sort_menu, IDM_VIEW_SORT_NAME_ASC, "名前昇順(&3)");
        append_str(sort_menu, IDM_VIEW_SORT_NAME_DESC, "名前降順(&4)");
        append_str(sort_menu, IDM_VIEW_SORT_CREATED_ASC, "登録順昇順(&5)");
        append_str(sort_menu, IDM_VIEW_SORT_CREATED_DESC, "登録順降順(&6)");
        append_popup(view_menu, sort_menu, "並び替え(&S)");
        append_str(
            view_menu,
            IDM_VIEW_RESET_COLUMNS,
            "列幅を初期状態に戻す(&W)",
        );
        append_str(
            view_menu,
            IDM_VIEW_SHOW_QR,
            "二次元コードを表示(&Q)...\tCtrl+Q",
        );
        AppendMenuW(view_menu, MF_SEPARATOR, 0, null());
        append_str(view_menu, IDM_ACTION_SEND_MAIL, "メールを作成(&M)");
        append_str(
            view_menu,
            IDM_ACTION_OPEN_MAP,
            "Google マップで住所を開く(&P)",
        );
        append_popup(menu, view_menu, "表示(&V)");

        let cat_menu = CreatePopupMenu();
        append_str(cat_menu, IDM_CAT_MANAGE, "カテゴリー管理(&M)...");
        append_str(
            cat_menu,
            IDM_CAT_BULK_MOVE,
            "チェック済み項目のカテゴリーを一括変更(&G)...",
        );
        append_popup(menu, cat_menu, "カテゴリー(&C)");

        let missing_menu = CreatePopupMenu();
        append_str(missing_menu, IDM_MISSING_NONE, "すべて（フィルタなし）(&0)");
        AppendMenuW(missing_menu, MF_SEPARATOR, 0, null());
        append_str(
            missing_menu,
            IDM_MISSING_ANY_ADDRESS,
            "住所いずれか未入力（都道府県・市区町村・番地）(&A)",
        );
        append_str(
            missing_menu,
            IDM_MISSING_POSTAL_CODE,
            "郵便番号が未入力(&Z)",
        );
        append_str(missing_menu, IDM_MISSING_PREFECTURE, "都道府県が未入力(&P)");
        append_str(missing_menu, IDM_MISSING_CITY, "市区町村が未入力(&I)");
        append_str(missing_menu, IDM_MISSING_STREET, "番地が未入力(&R)");
        append_str(missing_menu, IDM_MISSING_BUILDING, "建物名が未入力(&B)");
        AppendMenuW(missing_menu, MF_SEPARATOR, 0, null());
        append_str(
            missing_menu,
            IDM_MISSING_EMAIL,
            "メールアドレスが未入力(&E)",
        );
        append_str(missing_menu, IDM_MISSING_PHONE, "電話番号が未入力(&T)");
        append_str(missing_menu, IDM_MISSING_KANA, "フリガナが未入力(&K)");
        append_str(missing_menu, IDM_MISSING_FIRST_NAME, "名が未入力(&F)");
        append_popup(menu, missing_menu, "欠損値(&M)");

        let help_menu = CreatePopupMenu();
        append_str(help_menu, IDM_HELP_PORTAL, "公開ポータルサイトを開く(&P)");
        append_str(
            help_menu,
            IDM_HELP_RELEASES,
            "ダウンロード・リリースページを開く(&R)",
        );
        AppendMenuW(help_menu, MF_SEPARATOR, 0, null());
        append_str(help_menu, IDM_HELP_ABOUT, "バージョン情報(&A)...");
        append_popup(menu, help_menu, "ヘルプ(&H)");

        menu
    }
}

unsafe fn append_str(menu: HMENU, id: u16, text: &str) {
    with_wide(text, |p| unsafe {
        AppendMenuW(menu, MF_STRING, id as usize, p);
    });
}

unsafe fn append_popup(menu: HMENU, sub: HMENU, text: &str) {
    with_wide(text, |p| unsafe {
        AppendMenuW(menu, MF_POPUP, sub as usize, p);
    });
}

fn set_menu_enabled(menu: HMENU, id: u16, enabled: bool) {
    unsafe {
        EnableMenuItem(
            menu,
            id as u32,
            MF_BYCOMMAND | if enabled { MF_ENABLED } else { MF_GRAYED },
        );
    }
}

pub(super) fn sync_menu_states() {
    let focused = focused_contact_clone();
    let has_focused = focused.is_some();
    let has_focused_email = focused.as_ref().is_some_and(|c| !c.email.trim().is_empty());
    let has_focused_phone = focused.as_ref().is_some_and(|c| !c.phone.trim().is_empty());
    let has_focused_address = focused.as_ref().is_some_and(|c| c.has_any_address());
    let has_focused_mail = focused
        .as_ref()
        .is_some_and(|c| build_mailto_url(c).is_some());
    let has_focused_map = focused
        .as_ref()
        .is_some_and(|c| build_google_maps_url(c).is_some());

    let snap = with_state(|s| {
        (
            s.read_only,
            s.config.view.sort_key,
            s.config.view.sort_order,
            s.missing_filter,
            !s.book.contacts.is_empty(),
            !s.checked_ids.is_empty(),
            !s.visible_indices.is_empty(),
            s.history.can_undo(),
            s.history.can_redo(),
        )
    });
    let hmenu = with_ui(|u| u.hmenu).unwrap_or(null_mut());
    let Some((
        read_only,
        sort_key,
        sort_order,
        missing_filter,
        has_any_contacts,
        has_checked,
        has_visible,
        can_undo,
        can_redo,
    )) = snap
    else {
        return;
    };
    if hmenu.is_null() {
        return;
    }

    set_menu_enabled(hmenu, IDM_FILE_NEW, !read_only);
    set_menu_enabled(hmenu, IDM_FILE_IMPORT_VCARD, !read_only);
    set_menu_enabled(hmenu, IDM_FILE_ENCRYPTION, !read_only);
    set_menu_enabled(hmenu, IDM_EDIT_UNDO, !read_only && can_undo);
    set_menu_enabled(hmenu, IDM_EDIT_REDO, !read_only && can_redo);
    set_menu_enabled(hmenu, IDM_EDIT_EDIT, !read_only && has_visible);
    set_menu_enabled(hmenu, IDM_EDIT_DUPLICATE, !read_only && has_focused);
    set_menu_enabled(hmenu, IDM_EDIT_DELETE, !read_only && has_visible);
    set_menu_enabled(hmenu, IDM_EDIT_BULK_DELETE, !read_only && has_checked);
    set_menu_enabled(hmenu, IDM_EDIT_COPY_SUMMARY, has_focused);
    set_menu_enabled(hmenu, IDM_EDIT_COPY_EMAIL, has_focused_email);
    set_menu_enabled(hmenu, IDM_EDIT_COPY_PHONE, has_focused_phone);
    set_menu_enabled(hmenu, IDM_EDIT_COPY_ADDRESS, has_focused_address);
    set_menu_enabled(hmenu, IDM_CAT_MANAGE, !read_only);
    set_menu_enabled(hmenu, IDM_CAT_BULK_MOVE, !read_only && has_checked);
    set_menu_enabled(hmenu, IDM_VIEW_SHOW_QR, has_visible);
    set_menu_enabled(hmenu, IDM_ACTION_SEND_MAIL, has_focused_mail);
    set_menu_enabled(hmenu, IDM_ACTION_OPEN_MAP, has_focused_map);
    set_menu_enabled(hmenu, IDM_FILE_EXPORT_VCARD, has_visible || has_checked);
    set_menu_enabled(hmenu, IDM_FILE_EXPORT_ML, has_checked);
    set_menu_enabled(hmenu, IDM_FILE_EXPORT_CSV, has_any_contacts);
    set_menu_enabled(hmenu, IDM_EDIT_CHECK_ALL_VISIBLE, has_visible);
    set_menu_enabled(hmenu, IDM_EDIT_UNCHECK_ALL, has_checked);

    let active_missing = match missing_filter {
        MissingFieldFilter::None => IDM_MISSING_NONE,
        MissingFieldFilter::AnyAddressCore => IDM_MISSING_ANY_ADDRESS,
        MissingFieldFilter::PostalCode => IDM_MISSING_POSTAL_CODE,
        MissingFieldFilter::Prefecture => IDM_MISSING_PREFECTURE,
        MissingFieldFilter::City => IDM_MISSING_CITY,
        MissingFieldFilter::Street => IDM_MISSING_STREET,
        MissingFieldFilter::Building => IDM_MISSING_BUILDING,
        MissingFieldFilter::Email => IDM_MISSING_EMAIL,
        MissingFieldFilter::Phone => IDM_MISSING_PHONE,
        MissingFieldFilter::Kana => IDM_MISSING_KANA,
        MissingFieldFilter::FirstName => IDM_MISSING_FIRST_NAME,
    };
    for id in [
        IDM_MISSING_NONE,
        IDM_MISSING_ANY_ADDRESS,
        IDM_MISSING_POSTAL_CODE,
        IDM_MISSING_PREFECTURE,
        IDM_MISSING_CITY,
        IDM_MISSING_STREET,
        IDM_MISSING_BUILDING,
        IDM_MISSING_EMAIL,
        IDM_MISSING_PHONE,
        IDM_MISSING_KANA,
        IDM_MISSING_FIRST_NAME,
    ] {
        unsafe {
            CheckMenuItem(
                hmenu,
                id as u32,
                MF_BYCOMMAND
                    | if id == active_missing {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
            );
        }
    }

    let active_sort = match (sort_key, sort_order) {
        (SortKey::Kana, SortOrder::Asc) => IDM_VIEW_SORT_KANA_ASC,
        (SortKey::Kana, SortOrder::Desc) => IDM_VIEW_SORT_KANA_DESC,
        (SortKey::Name, SortOrder::Asc) => IDM_VIEW_SORT_NAME_ASC,
        (SortKey::Name, SortOrder::Desc) => IDM_VIEW_SORT_NAME_DESC,
        (SortKey::CreatedAt, SortOrder::Asc) => IDM_VIEW_SORT_CREATED_ASC,
        (SortKey::CreatedAt, SortOrder::Desc) => IDM_VIEW_SORT_CREATED_DESC,
    };
    for id in [
        IDM_VIEW_SORT_KANA_ASC,
        IDM_VIEW_SORT_KANA_DESC,
        IDM_VIEW_SORT_NAME_ASC,
        IDM_VIEW_SORT_NAME_DESC,
        IDM_VIEW_SORT_CREATED_ASC,
        IDM_VIEW_SORT_CREATED_DESC,
    ] {
        unsafe {
            CheckMenuItem(
                hmenu,
                id as u32,
                MF_BYCOMMAND
                    | if id == active_sort {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
            );
        }
    }
}

pub(super) fn show_context_menu(hwnd: HWND, screen_pt: POINT) {
    let focused = focused_contact_clone();
    let has_focused = focused.is_some();
    let has_focused_email = focused.as_ref().is_some_and(|c| !c.email.trim().is_empty());
    let has_focused_phone = focused.as_ref().is_some_and(|c| !c.phone.trim().is_empty());
    let has_focused_address = focused.as_ref().is_some_and(|c| c.has_any_address());
    let has_focused_mail = focused
        .as_ref()
        .is_some_and(|c| build_mailto_url(c).is_some());
    let has_focused_map = focused
        .as_ref()
        .is_some_and(|c| build_google_maps_url(c).is_some());
    let prep = with_state(|s| {
        (
            s.read_only,
            !s.visible_indices.is_empty(),
            !s.checked_ids.is_empty(),
        )
    });
    let Some((read_only, has_visible, has_checked)) = prep else {
        return;
    };
    unsafe {
        let menu = CreatePopupMenu();
        append_str(menu, IDM_EDIT_EDIT, "編集(&E)...");
        append_str(menu, IDM_EDIT_DUPLICATE, "複製して新規登録(&K)...");
        append_str(menu, IDM_EDIT_DELETE, "削除(&D)");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let copy_menu = CreatePopupMenu();
        append_str(copy_menu, IDM_EDIT_COPY_SUMMARY, "連絡先情報をコピー(&S)");
        append_str(copy_menu, IDM_EDIT_COPY_EMAIL, "メールアドレスをコピー(&E)");
        append_str(copy_menu, IDM_EDIT_COPY_PHONE, "電話番号をコピー(&T)");
        append_str(copy_menu, IDM_EDIT_COPY_ADDRESS, "住所をコピー(&A)");
        append_popup(menu, copy_menu, "コピー(&C)");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        append_str(menu, IDM_ACTION_SEND_MAIL, "メールを作成(&M)");
        append_str(menu, IDM_ACTION_OPEN_MAP, "Google マップで住所を開く(&P)");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        append_str(menu, IDM_VIEW_SHOW_QR, "二次元コードを表示(&Q)...");
        append_str(menu, IDM_FILE_EXPORT_VCARD, "vCard エクスポート(&V)...");
        append_str(menu, IDM_FILE_EXPORT_ML, "メーリングリスト出力(&L)...");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        append_str(menu, IDM_CAT_BULK_MOVE, "カテゴリーを一括変更(&G)...");
        append_str(
            menu,
            IDM_EDIT_BULK_DELETE,
            "チェック済み項目を一括削除(&R)...",
        );

        set_menu_enabled(menu, IDM_EDIT_EDIT, !read_only && has_visible);
        set_menu_enabled(menu, IDM_EDIT_DUPLICATE, !read_only && has_focused);
        set_menu_enabled(menu, IDM_EDIT_DELETE, !read_only && has_visible);
        set_menu_enabled(menu, IDM_EDIT_COPY_SUMMARY, has_focused);
        set_menu_enabled(menu, IDM_EDIT_COPY_EMAIL, has_focused_email);
        set_menu_enabled(menu, IDM_EDIT_COPY_PHONE, has_focused_phone);
        set_menu_enabled(menu, IDM_EDIT_COPY_ADDRESS, has_focused_address);
        set_menu_enabled(menu, IDM_ACTION_SEND_MAIL, has_focused_mail);
        set_menu_enabled(menu, IDM_ACTION_OPEN_MAP, has_focused_map);
        set_menu_enabled(menu, IDM_VIEW_SHOW_QR, has_visible);
        set_menu_enabled(menu, IDM_FILE_EXPORT_VCARD, has_visible || has_checked);
        set_menu_enabled(menu, IDM_FILE_EXPORT_ML, has_checked);
        set_menu_enabled(menu, IDM_CAT_BULK_MOVE, !read_only && has_checked);
        set_menu_enabled(menu, IDM_EDIT_BULK_DELETE, !read_only && has_checked);

        let cmd = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD,
            screen_pt.x,
            screen_pt.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        if cmd > 0 {
            dispatch_command(hwnd, cmd as u16);
        }
    }
}

pub(super) fn dispatch_command(hwnd: HWND, id: u16) {
    match id {
        IDM_FILE_NEW => action_new_contact(hwnd),
        IDM_FILE_IMPORT_VCARD => action_import_vcard(hwnd),
        IDM_FILE_EXPORT_VCARD => action_export_vcard(hwnd),
        IDM_FILE_EXPORT_ML => action_export_mailing_list(hwnd),
        IDM_FILE_EXPORT_CSV => action_export_csv(hwnd),
        IDM_FILE_ENCRYPTION => action_configure_encryption(hwnd),
        IDM_FILE_EXIT => unsafe {
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
        },
        IDM_EDIT_UNDO => action_undo(hwnd),
        IDM_EDIT_REDO => action_redo(hwnd),
        IDM_EDIT_EDIT => action_edit_contact(hwnd),
        IDM_EDIT_DUPLICATE => action_duplicate_contact(hwnd),
        IDM_EDIT_DELETE => action_delete_contact(hwnd),
        IDM_EDIT_BULK_DELETE => action_bulk_delete(hwnd),
        IDM_EDIT_COPY_SUMMARY => action_copy_contact_summary(hwnd),
        IDM_EDIT_COPY_EMAIL => action_copy_email(hwnd),
        IDM_EDIT_COPY_PHONE => action_copy_phone(hwnd),
        IDM_EDIT_COPY_ADDRESS => action_copy_address(hwnd),
        IDM_EDIT_CHECK_ALL_VISIBLE => action_check_all_visible(),
        IDM_EDIT_UNCHECK_ALL => action_uncheck_all(),
        IDM_EDIT_FOCUS_SEARCH => {
            if let Some(h) = with_ui(|u| u.hwnd_search_edit) {
                unsafe {
                    SetFocus(h);
                    SendMessageW(h, EM_SETSEL, 0, -1);
                }
            }
        }
        IDM_VIEW_SORT_KANA_ASC => action_set_sort(SortKey::Kana, SortOrder::Asc),
        IDM_VIEW_SORT_KANA_DESC => action_set_sort(SortKey::Kana, SortOrder::Desc),
        IDM_VIEW_SORT_NAME_ASC => action_set_sort(SortKey::Name, SortOrder::Asc),
        IDM_VIEW_SORT_NAME_DESC => action_set_sort(SortKey::Name, SortOrder::Desc),
        IDM_VIEW_SORT_CREATED_ASC => action_set_sort(SortKey::CreatedAt, SortOrder::Asc),
        IDM_VIEW_SORT_CREATED_DESC => action_set_sort(SortKey::CreatedAt, SortOrder::Desc),
        IDM_VIEW_SHOW_QR => action_show_qr(hwnd),
        IDM_VIEW_RESET_COLUMNS => action_reset_column_widths(hwnd),
        IDM_ACTION_SEND_MAIL => action_send_mail(hwnd),
        IDM_ACTION_OPEN_MAP => action_open_map(hwnd),
        IDM_CAT_MANAGE => action_manage_categories(hwnd),
        IDM_CAT_BULK_MOVE => action_bulk_move_category(hwnd),
        IDM_MISSING_NONE => action_set_missing_filter(MissingFieldFilter::None),
        IDM_MISSING_ANY_ADDRESS => action_set_missing_filter(MissingFieldFilter::AnyAddressCore),
        IDM_MISSING_POSTAL_CODE => action_set_missing_filter(MissingFieldFilter::PostalCode),
        IDM_MISSING_PREFECTURE => action_set_missing_filter(MissingFieldFilter::Prefecture),
        IDM_MISSING_CITY => action_set_missing_filter(MissingFieldFilter::City),
        IDM_MISSING_STREET => action_set_missing_filter(MissingFieldFilter::Street),
        IDM_MISSING_BUILDING => action_set_missing_filter(MissingFieldFilter::Building),
        IDM_MISSING_EMAIL => action_set_missing_filter(MissingFieldFilter::Email),
        IDM_MISSING_PHONE => action_set_missing_filter(MissingFieldFilter::Phone),
        IDM_MISSING_KANA => action_set_missing_filter(MissingFieldFilter::Kana),
        IDM_MISSING_FIRST_NAME => action_set_missing_filter(MissingFieldFilter::FirstName),
        IDM_HELP_PORTAL => {
            let Some(_mg) = ModalGuard::try_enter() else {
                return;
            };
            if !action_open_url(hwnd, PORTAL_URL) {
                crate::ui::helpers::show_error(
                    hwnd,
                    "起動エラー",
                    "既定のブラウザーで公開ポータルサイトを開けませんでした。",
                );
            }
        }
        IDM_HELP_RELEASES => {
            let Some(_mg) = ModalGuard::try_enter() else {
                return;
            };
            if !action_open_url(hwnd, RELEASES_URL) {
                crate::ui::helpers::show_error(
                    hwnd,
                    "起動エラー",
                    "既定のブラウザーでダウンロード・リリースページを開けませんでした。",
                );
            }
        }
        IDM_HELP_ABOUT => action_about(hwnd),
        _ => {}
    }
}
