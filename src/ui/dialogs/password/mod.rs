//! 起動時パスワードロック解除ダイアログおよびパスワード暗号化設定ダイアログ。

mod settings;
mod unlock;

use windows_sys::Win32::Foundation::HWND;

use quickcard::crypto::EncryptionPassword;
use quickcard::model::AddressBook;

use crate::ui::helpers::set_window_text;

pub(crate) use settings::show_encryption_settings_dialog;
pub(crate) use unlock::show_unlock_dialog;

/// 起動時パスワードロック解除の結果。
pub(crate) enum UnlockOutcome {
    Unlocked(AddressBook, EncryptionPassword),
    Cancelled,
    FatalError(String),
}

/// パスワード暗号化設定ダイアログで確定した操作。
pub(crate) enum EncryptionAction {
    Enable(EncryptionPassword),
    Change(EncryptionPassword),
    Disable,
}

pub(super) fn clear_edit_text(hwnd_edit: HWND) {
    if !hwnd_edit.is_null() {
        set_window_text(hwnd_edit, "");
    }
}
