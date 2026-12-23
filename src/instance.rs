//! 多重起動防止（正規化パス SHA-256 Named Mutex）と既存ウィンドウ前面化。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetFinalPathNameByHandleW, GetFullPathNameW, OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
    RegisterWindowMessageW,
};

fn to_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(core::iter::once(0)).collect()
}

fn to_wide_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// ディレクトリパスを正規化（`GetFinalPathNameByHandleW` → 失敗時 `GetFullPathNameW` → 小文字統一）し、
/// SHA-256 先頭 16 桁（小文字 16 進）を返す。
pub(crate) fn compute_dir_hash16(dir: &Path) -> String {
    let normalized = normalize_dir_path(dir).to_ascii_lowercase();
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

fn normalize_dir_path(dir: &Path) -> String {
    let wpath = to_wide(dir.as_os_str());
    unsafe {
        let handle = CreateFileW(
            wpath.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        );
        if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
            let needed = GetFinalPathNameByHandleW(handle, null_mut(), 0, 0);
            if needed > 0 {
                let mut buf = vec![0u16; needed as usize + 1];
                let written =
                    GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), buf.len() as u32, 0);
                CloseHandle(handle);
                if written > 0 && (written as usize) < buf.len() {
                    return String::from_utf16_lossy(&buf[..written as usize]);
                }
            } else {
                CloseHandle(handle);
            }
        }

        let needed = GetFullPathNameW(wpath.as_ptr(), 0, null_mut(), null_mut());
        if needed > 0 {
            let mut buf = vec![0u16; needed as usize + 1];
            let written = GetFullPathNameW(
                wpath.as_ptr(),
                buf.len() as u32,
                buf.as_mut_ptr(),
                null_mut(),
            );
            if written > 0 && (written as usize) < buf.len() {
                return String::from_utf16_lossy(&buf[..written as usize]);
            }
        }
    }
    dir.to_string_lossy().into_owned()
}

pub(crate) fn main_window_class_name(hash16: &str) -> String {
    format!("QuickCardMain_{hash16}")
}

pub(crate) fn register_activate_message(hash16: &str) -> u32 {
    let name = to_wide_str(&format!("QuickCard_Activate_{hash16}"));
    unsafe { RegisterWindowMessageW(name.as_ptr()) }
}

pub(crate) struct SingleInstanceGuard {
    mutex: HANDLE,
    pub(crate) hash16: String,
    pub(crate) activate_msg: u32,
}

impl SingleInstanceGuard {
    /// 同一ディレクトリ配置の単一起動ミューテックスを取得する。
    /// 既存インスタンスが稼働中なら前面化メッセージを送信して `None` を返す。
    pub(crate) fn acquire_or_activate(dir: &Path) -> Option<Self> {
        let hash16 = compute_dir_hash16(dir);
        let mutex_name = to_wide_str(&format!("Local\\QuickCard_{hash16}"));
        let activate_msg = register_activate_message(&hash16);
        let mutex = unsafe { CreateMutexW(null(), 0, mutex_name.as_ptr()) };
        if mutex.is_null() {
            // 万一 Mutex 作成に失敗した場合は起動継続を妨げない
            return Some(Self {
                mutex: null_mut(),
                hash16,
                activate_msg,
            });
        }
        let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already {
            activate_existing_window(&hash16, activate_msg);
            unsafe {
                CloseHandle(mutex);
            }
            return None;
        }
        Some(Self {
            mutex,
            hash16,
            activate_msg,
        })
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.mutex.is_null() {
            unsafe {
                CloseHandle(self.mutex);
            }
        }
    }
}

fn activate_existing_window(hash16: &str, activate_msg: u32) {
    let cls = to_wide_str(&main_window_class_name(hash16));
    unsafe {
        let hwnd = FindWindowW(cls.as_ptr(), null());
        if !hwnd.is_null() {
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &raw mut pid);
            if pid != 0 {
                let _ = AllowSetForegroundWindow(pid);
            }
            if activate_msg != 0 {
                let _ = PostMessageW(hwnd, activate_msg, 0, 0);
            }
        }
    }
}
