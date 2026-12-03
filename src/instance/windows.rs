use anyhow::{Context, Result};
use std::{
    fs::File,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WAIT_OBJECT_0},
    Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle},
    System::Threading::{CreateEventW, SetEvent, WaitForSingleObject},
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetPropW, GetWindowThreadProcessId, PostMessageW,
        RegisterWindowMessageW, SetForegroundWindow, SetPropW,
    },
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

#[derive(Debug)]
pub(crate) struct Activation {
    event: OwnedHandle,
    name: Vec<u16>,
    pub(crate) message: u32,
}

impl Activation {
    pub(crate) fn new(lock: &File) -> Result<Self> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: The lock handle is open and info is writable.
        if unsafe { GetFileInformationByHandle(lock.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error())
                .context("Could not identify the application lock");
        }
        let identity = format!(
            "AppUninstaller.Activate.{:08x}.{:08x}{:08x}",
            info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
        );
        let name: Vec<_> = identity.encode_utf16().chain([0]).collect();
        let event_name: Vec<_> = format!("Local\\{identity}")
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: Both names are terminated and live across the native calls.
        let message = unsafe { RegisterWindowMessageW(windows_sys::w!("AppUninstaller.Activate")) };
        if message == 0 {
            return Err(io::Error::last_os_error())
                .context("Could not register the activation message");
        }
        let event = unsafe { CreateEventW(ptr::null(), 0, 0, event_name.as_ptr()) };
        if event.is_null() {
            return Err(io::Error::last_os_error())
                .context("Could not open the application activation signal");
        }
        // SAFETY: This non-null handle is owned by the caller of CreateEventW.
        let event = unsafe { OwnedHandle::from_raw_handle(event) };
        Ok(Self {
            event,
            name,
            message,
        })
    }

    pub(crate) fn publish_window(&self, window: &Window) -> Result<()> {
        let hwnd = window_handle(window).context("The application window has no Win32 handle")?;
        // SAFETY: The live window owns this marker until its handle is destroyed.
        if unsafe { SetPropW(hwnd, self.name.as_ptr(), hwnd) } == 0 {
            return Err(io::Error::last_os_error())
                .context("Could not publish the application window");
        }
        Ok(())
    }

    pub(crate) fn unpublish_window(&self, window: &Window) {
        use windows_sys::Win32::UI::WindowsAndMessaging::RemovePropW;

        if let Some(hwnd) = window_handle(window) {
            // SAFETY: Remove the marker while the window and property name are live.
            unsafe { RemovePropW(hwnd, self.name.as_ptr()) };
        }
    }

    pub(crate) fn request(&self) -> Result<()> {
        // Signal first, then look for the published window. The primary checks
        // the signal after publication, so it cannot miss a concurrent request.
        // SAFETY: The owned event handle remains valid throughout the call.
        if unsafe { SetEvent(self.event.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error())
                .context("Could not signal the running application");
        }
        let mut search = WindowSearch {
            name: self.name.as_ptr(),
            window: ptr::null_mut(),
        };
        // SAFETY: EnumWindows runs the callback synchronously with a pointer to search.
        unsafe {
            EnumWindows(
                Some(find_window),
                (&mut search as *mut WindowSearch) as LPARAM,
            );
        }
        if !search.window.is_null() {
            let mut pid = 0;
            // SAFETY: Win32 validates the possibly closing HWND. pid is writable.
            unsafe {
                GetWindowThreadProcessId(search.window, &mut pid);
                if pid != 0 {
                    // This is advisory. Windows only grants permission if the launcher owns it.
                    AllowSetForegroundWindow(pid);
                    PostMessageW(search.window, self.message, 0, 0);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn take_request(&self) -> bool {
        // SAFETY: The owned auto-reset event is valid. A zero timeout never blocks the UI.
        unsafe { WaitForSingleObject(self.event.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }
}

pub(crate) fn request_foreground(window: &Window) {
    if let Some(hwnd) = window_handle(window) {
        // SAFETY: The window lives through the call. Win32 enforces its foreground policy.
        unsafe { SetForegroundWindow(hwnd) };
    }
}

pub(crate) fn window_handle(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

struct WindowSearch {
    name: *const u16,
    window: HWND,
}

unsafe extern "system" fn find_window(hwnd: HWND, parameter: LPARAM) -> i32 {
    // SAFETY: Activation::request supplies a live, exclusively borrowed WindowSearch.
    let search = unsafe { &mut *(parameter as *mut WindowSearch) };
    if unsafe { GetPropW(hwnd, search.name) } == hwnd {
        search.window = hwnd;
        return 0;
    }
    1
}
