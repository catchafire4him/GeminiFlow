//! Single-instance enforcement via a per-session Windows named mutex.
//!
//! Launching a second copy of GeminiFlow would otherwise open a second tray
//! icon, install a second keyboard hook, and compete over the SQLite database.
//! Instead, a second launch brings the existing window forward and exits.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
};

const MUTEX_NAME: &str = "Local\\GeminiFlow_SingleInstance_Mutex";
const MAIN_WINDOW_TITLE: &str = "GeminiFlow";

/// Holds the named mutex for the lifetime of the process.
pub struct Guard(HANDLE);

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Acquires the single-instance lock for the app.
///
/// Returns `Some(Guard)` if this is the first instance, or `None` if another
/// instance is already running (after attempting to focus its main window).
pub fn acquire() -> Option<Guard> {
    match acquire_named(MUTEX_NAME) {
        Some(guard) => Some(guard),
        None => {
            focus_existing_window();
            None
        }
    }
}

/// Acquires a named Win32 mutex. Returns `None` if it already exists.
pub fn acquire_named(name: &str) -> Option<Guard> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let handle = match CreateMutexW(None, false, PCWSTR(wide.as_ptr())) {
            Ok(h) => h,
            Err(_) => return None,
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(Guard(handle))
    }
}

/// Finds an existing GeminiFlow window (even if hidden to the tray) and brings
/// it to the foreground.
fn focus_existing_window() {
    let title: Vec<u16> = MAIN_WINDOW_TITLE
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        if let Ok(hwnd) = FindWindowW(None, PCWSTR(title.as_ptr())) {
            if !hwnd.is_invalid() {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_acquire_fails_until_first_is_dropped() {
        let name = format!("Local\\GeminiFlow_Test_SingleInstance_{}", std::process::id());
        let first = acquire_named(&name).expect("first acquire should succeed");
        assert!(
            acquire_named(&name).is_none(),
            "second acquire must fail while first guard is held"
        );
        drop(first);
        let third = acquire_named(&name);
        assert!(
            third.is_some(),
            "acquire should succeed again after guard is dropped"
        );
    }
}
