//! アプリ状態・UI ハンドル・メニュー/コントロール ID 定数。

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::HFONT;
use windows_sys::Win32::UI::WindowsAndMessaging::{HICON, HMENU};

use quickcard::config::AppConfig;
use quickcard::crypto::EncryptionPassword;
use quickcard::history::UndoHistory;
use quickcard::model::{AddressBook, MissingFieldFilter};

pub(crate) const PORTAL_URL: &str = "https://nro256.github.io/portal/";
pub(crate) const RELEASES_URL: &str = "https://github.com/NRO256/QuickCard/releases";
pub(crate) const APP_NAME: &str = "QuickCard";
pub(crate) const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const APP_AUTHOR: &str = "NRO / Antigravity";
pub(crate) const APP_LICENSE: &str = "MIT License";

// メイン画面コントロール ID
pub(crate) const IDC_CAT_LABEL: usize = 2001;
pub(crate) const IDC_CAT_COMBO: usize = 2002;
pub(crate) const IDC_SEARCH_LABEL: usize = 2003;
pub(crate) const IDC_SEARCH_EDIT: usize = 2004;
pub(crate) const IDC_LIST: usize = 2005;
pub(crate) const IDC_STATUS: usize = 2006;
pub(crate) const IDC_SELECT_ALL_CHECK: usize = 2007;

// タイマー ID
pub(crate) const IDT_SEARCH_DEBOUNCE: usize = 3001;
pub(crate) const SEARCH_DEBOUNCE_MS: u32 = 120;

// メニューコマンド ID
pub(crate) const IDM_FILE_NEW: u16 = 1001;
pub(crate) const IDM_FILE_EXPORT_VCARD: u16 = 1002;
pub(crate) const IDM_FILE_EXPORT_ML: u16 = 1003;
pub(crate) const IDM_FILE_EXPORT_CSV: u16 = 1004;
pub(crate) const IDM_FILE_IMPORT_VCARD: u16 = 1005;
pub(crate) const IDM_FILE_ENCRYPTION: u16 = 1006;
pub(crate) const IDM_FILE_EXIT: u16 = 1009;

pub(crate) const IDM_EDIT_EDIT: u16 = 1101;
pub(crate) const IDM_EDIT_DELETE: u16 = 1102;
pub(crate) const IDM_EDIT_BULK_DELETE: u16 = 1103;
pub(crate) const IDM_EDIT_CHECK_ALL_VISIBLE: u16 = 1104;
pub(crate) const IDM_EDIT_UNCHECK_ALL: u16 = 1105;
pub(crate) const IDM_EDIT_FOCUS_SEARCH: u16 = 1106;
pub(crate) const IDM_EDIT_UNDO: u16 = 1107;
pub(crate) const IDM_EDIT_REDO: u16 = 1108;
pub(crate) const IDM_EDIT_COPY_SUMMARY: u16 = 1109;
pub(crate) const IDM_EDIT_COPY_EMAIL: u16 = 1110;
pub(crate) const IDM_EDIT_COPY_PHONE: u16 = 1111;
pub(crate) const IDM_EDIT_COPY_ADDRESS: u16 = 1112;
pub(crate) const IDM_EDIT_DUPLICATE: u16 = 1113;

pub(crate) const IDM_VIEW_SORT_KANA_ASC: u16 = 1201;
pub(crate) const IDM_VIEW_SORT_KANA_DESC: u16 = 1202;
pub(crate) const IDM_VIEW_SORT_NAME_ASC: u16 = 1203;
pub(crate) const IDM_VIEW_SORT_NAME_DESC: u16 = 1204;
pub(crate) const IDM_VIEW_SORT_CREATED_ASC: u16 = 1205;
pub(crate) const IDM_VIEW_SORT_CREATED_DESC: u16 = 1206;
pub(crate) const IDM_VIEW_SHOW_QR: u16 = 1210;
pub(crate) const IDM_VIEW_RESET_COLUMNS: u16 = 1211;
pub(crate) const IDM_ACTION_SEND_MAIL: u16 = 1220;
pub(crate) const IDM_ACTION_OPEN_MAP: u16 = 1221;

pub(crate) const IDM_CAT_MANAGE: u16 = 1301;
pub(crate) const IDM_CAT_BULK_MOVE: u16 = 1302;

pub(crate) const IDM_HELP_PORTAL: u16 = 1401;
pub(crate) const IDM_HELP_RELEASES: u16 = 1402;
pub(crate) const IDM_HELP_ABOUT: u16 = 1409;

pub(crate) const IDM_MISSING_NONE: u16 = 1500;
pub(crate) const IDM_MISSING_ANY_ADDRESS: u16 = 1501;
pub(crate) const IDM_MISSING_POSTAL_CODE: u16 = 1502;
pub(crate) const IDM_MISSING_PREFECTURE: u16 = 1503;
pub(crate) const IDM_MISSING_CITY: u16 = 1504;
pub(crate) const IDM_MISSING_STREET: u16 = 1505;
pub(crate) const IDM_MISSING_BUILDING: u16 = 1506;
pub(crate) const IDM_MISSING_EMAIL: u16 = 1507;
pub(crate) const IDM_MISSING_PHONE: u16 = 1508;
pub(crate) const IDM_MISSING_KANA: u16 = 1509;
pub(crate) const IDM_MISSING_FIRST_NAME: u16 = 1510;

pub(crate) struct UiHandles {
    pub(crate) hwnd_main: HWND,
    pub(crate) hwnd_cat_label: HWND,
    pub(crate) hwnd_cat_combo: HWND,
    pub(crate) hwnd_search_label: HWND,
    pub(crate) hwnd_search_edit: HWND,
    pub(crate) hwnd_select_all: HWND,
    pub(crate) hwnd_list: HWND,
    pub(crate) hwnd_status: HWND,
    pub(crate) hmenu: HMENU,
    pub(crate) font: HFONT,
    pub(crate) icon_large: HICON,
    pub(crate) icon_small: HICON,
}

pub(crate) struct AppState {
    pub(crate) book: AddressBook,
    pub(crate) config: AppConfig,
    pub(crate) contacts_path: PathBuf,
    pub(crate) config_path: PathBuf,
    pub(crate) encryption_password: Option<EncryptionPassword>,
    pub(crate) read_only: bool,
    pub(crate) activate_msg: u32,
    pub(crate) current_category_id: String,
    pub(crate) search_query: String,
    pub(crate) missing_filter: MissingFieldFilter,
    pub(crate) visible_indices: Vec<usize>,
    pub(crate) checked_ids: HashSet<String>,
    pub(crate) status_parts: [String; 4],
    pub(crate) status_message: String,
    pub(crate) history: UndoHistory<AddressBook>,
    pub(crate) modal_open: bool,
}

thread_local! {
    pub(crate) static UI: RefCell<Option<UiHandles>> = const { RefCell::new(None) };
    pub(crate) static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

pub(crate) fn with_ui<R>(f: impl FnOnce(&UiHandles) -> R) -> Option<R> {
    UI.with(|cell| {
        let borrowed = cell.try_borrow().ok()?;
        borrowed.as_ref().map(f)
    })
}

pub(crate) fn with_ui_mut<R>(f: impl FnOnce(&mut UiHandles) -> R) -> Option<R> {
    UI.with(|cell| {
        let mut borrowed = cell.try_borrow_mut().ok()?;
        borrowed.as_mut().map(f)
    })
}

pub(crate) fn with_state<R>(f: impl FnOnce(&AppState) -> R) -> Option<R> {
    STATE.with(|cell| {
        let borrowed = cell.try_borrow().ok()?;
        borrowed.as_ref().map(f)
    })
}

pub(crate) fn with_state_mut<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|cell| {
        let mut borrowed = cell.try_borrow_mut().ok()?;
        borrowed.as_mut().map(f)
    })
}

pub(crate) struct ModalGuard;

impl ModalGuard {
    pub(crate) fn try_enter() -> Option<Self> {
        let entered = with_state_mut(|s| {
            if s.modal_open {
                false
            } else {
                s.modal_open = true;
                true
            }
        })
        .unwrap_or(false);
        if entered { Some(Self) } else { None }
    }
}

impl Drop for ModalGuard {
    fn drop(&mut self) {
        let _ = with_state_mut(|s| s.modal_open = false);
    }
}
