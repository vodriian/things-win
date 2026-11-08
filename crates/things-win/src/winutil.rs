//! Small Win32 helpers GPUI doesn't provide: hiding a window to the tray,
//! restoring it, and keeping a single running instance.

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The main window's title; the second instance finds the first by it.
pub const WINDOW_TITLE: &str = "Things for Windows";

/// Raw HWND of a GPUI window.
pub fn hwnd_of(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND},
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{
            FindWindowW, IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
        },
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn hwnd(raw: isize) -> HWND {
        raw as HWND
    }

    pub fn hide(raw: isize) {
        unsafe { ShowWindow(hwnd(raw), SW_HIDE) };
    }

    pub fn show(raw: isize) {
        unsafe {
            let h = hwnd(raw);
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            } else {
                ShowWindow(h, SW_SHOW);
            }
            SetForegroundWindow(h);
        }
    }

    /// Returns false if another instance already holds the lock; in that
    /// case its window is brought to the front.
    pub fn acquire_single_instance() -> bool {
        let name = wide("Local\\ThingsWin.SingleInstance");
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if handle.is_null() {
                return true;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let title = wide(super::WINDOW_TITLE);
                let existing = FindWindowW(std::ptr::null(), title.as_ptr());
                if !existing.is_null() {
                    show(existing as isize);
                }
                return false;
            }
            // The handle is intentionally leaked: the mutex lives as long as the process.
            true
        }
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
mod imp {
    pub fn hide(_: isize) {}
    pub fn show(_: isize) {}
    pub fn acquire_single_instance() -> bool {
        true
    }
}

#[cfg(not(windows))]
pub use imp::*;
