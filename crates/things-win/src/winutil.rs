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
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, WAIT_OBJECT_0},
        System::Threading::{
            CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
            WaitForSingleObject,
        },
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

    const QUIT_EVENT: &str = "Local\\ThingsWin.Quit";

    /// Asks a running instance to quit (`things-win --quit`, used by the
    /// installer before replacing the exe). Returns false if none is running.
    pub fn request_quit() -> bool {
        let name = wide(QUIT_EVENT);
        unsafe {
            let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
            if event.is_null() {
                return false;
            }
            SetEvent(event);
            CloseHandle(event);
            true
        }
    }

    /// Fires once when another process calls [`request_quit`].
    pub fn quit_requests() -> async_channel::Receiver<()> {
        let (tx, rx) = async_channel::bounded(1);
        let name = wide(QUIT_EVENT);
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) };
        if event.is_null() {
            return rx;
        }
        // HANDLE is a raw pointer; pass it to the thread as an integer.
        let event = event as usize;
        std::thread::Builder::new()
            .name("quit-listener".into())
            .spawn(move || {
                if unsafe { WaitForSingleObject(event as HANDLE, INFINITE) } == WAIT_OBJECT_0 {
                    let _ = tx.send_blocking(());
                }
            })
            .ok();
        rx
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
    pub fn request_quit() -> bool {
        false
    }
    pub fn quit_requests() -> async_channel::Receiver<()> {
        async_channel::bounded(1).1
    }
}

#[cfg(not(windows))]
pub use imp::*;
