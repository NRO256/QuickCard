//! UI Automation ライブ通知モジュール（System32 限定動的ロード・RAII 管理・重複抑止）。

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HMODULE, HWND};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW};

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocString(psz: *const u16) -> *mut u16;
    fn SysFreeString(bstr_string: *mut u16);
}

use super::ffi_ext::LOAD_LIBRARY_SEARCH_SYSTEM32;
use super::helpers::to_wide;

const NOTIFICATION_KIND_ACTION_COMPLETED: i32 = 4;
const NOTIFICATION_PROCESSING_MOST_RECENT: i32 = 3;
const MAX_ANNOUNCE_CHARS: usize = 300;
const ALERT_MIN_INTERVAL_MS: u64 = 250;
const ALERT_DEDUP_INTERVAL_MS: u64 = 2_500;

pub(crate) struct UiaAlertLimiter {
    min_interval: Duration,
    dedup_interval: Duration,
    last_announced_at: Option<Instant>,
    last_text: String,
}

impl UiaAlertLimiter {
    pub(crate) fn new() -> Self {
        Self {
            min_interval: Duration::from_millis(ALERT_MIN_INTERVAL_MS),
            dedup_interval: Duration::from_millis(ALERT_DEDUP_INTERVAL_MS),
            last_announced_at: None,
            last_text: String::new(),
        }
    }

    pub(crate) fn should_announce(&mut self, text: &str, now: Instant) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        if let Some(prev) = self.last_announced_at {
            let elapsed = now.saturating_duration_since(prev);
            if elapsed < self.min_interval {
                return false;
            }
            if self.last_text == trimmed && elapsed < self.dedup_interval {
                return false;
            }
        }
        self.last_announced_at = Some(now);
        self.last_text.clear();
        self.last_text.push_str(trimmed);
        true
    }
}

type UiaClientsAreListeningFn = unsafe extern "system" fn() -> i32;
type UiaHostProviderFromHwndFn =
    unsafe extern "system" fn(hwnd: HWND, pp_provider: *mut *mut c_void) -> i32;
type UiaRaiseNotificationEventFn = unsafe extern "system" fn(
    provider: *mut c_void,
    notification_kind: i32,
    notification_processing: i32,
    display_string: *const u16,
    activity_id: *const u16,
) -> i32;

struct UiaApi {
    clients_are_listening: UiaClientsAreListeningFn,
    host_provider_from_hwnd: UiaHostProviderFromHwndFn,
    raise_notification_event: UiaRaiseNotificationEventFn,
}

static UIA_API: OnceLock<Option<UiaApi>> = OnceLock::new();

fn load_uia_api() -> Option<&'static UiaApi> {
    UIA_API
        .get_or_init(|| {
            let dll_w = to_wide("UIAutomationCore.dll");
            let hmod: HMODULE =
                unsafe { LoadLibraryExW(dll_w.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
            if hmod.is_null() {
                return None;
            }
            unsafe {
                let p_listening = GetProcAddress(hmod, c"UiaClientsAreListening".as_ptr().cast());
                let p_host = GetProcAddress(hmod, c"UiaHostProviderFromHwnd".as_ptr().cast());
                let p_raise = GetProcAddress(hmod, c"UiaRaiseNotificationEvent".as_ptr().cast());
                let (Some(f_listen), Some(f_host), Some(f_raise)) = (p_listening, p_host, p_raise)
                else {
                    return None;
                };
                Some(UiaApi {
                    clients_are_listening: core::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        UiaClientsAreListeningFn,
                    >(f_listen),
                    host_provider_from_hwnd: core::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        UiaHostProviderFromHwndFn,
                    >(f_host),
                    raise_notification_event: core::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        UiaRaiseNotificationEventFn,
                    >(f_raise),
                })
            }
        })
        .as_ref()
}

#[repr(C)]
struct ComUnknown {
    vtbl: *const *const c_void,
}

struct ProviderGuard(*mut c_void);

impl Drop for ProviderGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let unk = self.0.cast::<ComUnknown>();
                let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    core::mem::transmute(*(*unk).vtbl.add(2));
                release(self.0);
            }
        }
    }
}

struct BstrGuard(*mut u16);

impl BstrGuard {
    fn new(s: &str) -> Self {
        let wide = to_wide(s);
        let ptr = unsafe { SysAllocString(wide.as_ptr()) };
        Self(ptr)
    }

    fn as_ptr(&self) -> *const u16 {
        if self.0.is_null() {
            null()
        } else {
            self.0.cast_const()
        }
    }
}

impl Drop for BstrGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                SysFreeString(self.0);
            }
        }
    }
}

thread_local! {
    static LIMITER: RefCell<UiaAlertLimiter> = RefCell::new(UiaAlertLimiter::new());
}

/// スクリーンリーダー等へ UI Automation 通知イベントを発行する（重複・短時間連投抑止）。
pub(crate) fn announce(hwnd: HWND, text: &str) {
    if hwnd.is_null() {
        return;
    }
    let truncated: String = text.chars().take(MAX_ANNOUNCE_CHARS).collect();
    let allowed = LIMITER.with(|lim| lim.borrow_mut().should_announce(&truncated, Instant::now()));
    if !allowed {
        return;
    }
    let Some(api) = load_uia_api() else {
        return;
    };
    unsafe {
        if (api.clients_are_listening)() == 0 {
            return;
        }
        let mut provider: *mut c_void = null_mut();
        if (api.host_provider_from_hwnd)(hwnd, &raw mut provider) != 0 || provider.is_null() {
            return;
        }
        let _guard = ProviderGuard(provider);
        let msg_bstr = BstrGuard::new(&truncated);
        let id_bstr = BstrGuard::new("QuickCardStatus");
        if !msg_bstr.as_ptr().is_null() && !id_bstr.as_ptr().is_null() {
            let _ = (api.raise_notification_event)(
                provider,
                NOTIFICATION_KIND_ACTION_COMPLETED,
                NOTIFICATION_PROCESSING_MOST_RECENT,
                msg_bstr.as_ptr(),
                id_bstr.as_ptr(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_uia_alert_limiter() {
        let mut lim = UiaAlertLimiter::new();
        let t0 = Instant::now();
        assert!(lim.should_announce("保存しました", t0));
        // 短時間連投抑止
        assert!(!lim.should_announce("別の通知", t0 + Duration::from_millis(100)));
        // 同一文言の重複抑止
        assert!(!lim.should_announce("保存しました", t0 + Duration::from_millis(500)));
        // 別文言かつ間隔経過後は許可
        assert!(lim.should_announce("削除しました", t0 + Duration::from_millis(500)));
    }
}
