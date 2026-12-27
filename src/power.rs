use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{HWND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Power::{
    HPOWERNOTIFY, POWER_REQUEST_TYPE, PowerClearRequest, PowerCreateRequest,
    PowerRequestDisplayRequired, PowerRequestSystemRequired, PowerSetRequest,
    RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification,
};
use windows_sys::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows_sys::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows_sys::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;

pub struct SuspendResumeNotifications(HPOWERNOTIFY);

impl SuspendResumeNotifications {
    pub fn register(hwnd: HWND) -> io::Result<Self> {
        let handle =
            unsafe { RegisterSuspendResumeNotification(hwnd, DEVICE_NOTIFY_WINDOW_HANDLE) };
        if handle == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }
}

impl Drop for SuspendResumeNotifications {
    fn drop(&mut self) {
        unsafe { UnregisterSuspendResumeNotification(self.0) };
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub sleep: bool,
    pub display: bool,
}

impl Options {
    pub fn any(self) -> bool {
        self.sleep || self.display
    }
}

pub struct Request {
    handle: OwnedHandle,
    applied: Options,
}

impl Request {
    pub fn new(options: Options, reason: &str) -> io::Result<Self> {
        let mut reason = reason.encode_utf16().chain([0]).collect::<Vec<_>>();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: reason.as_mut_ptr(),
            },
        };
        // The context and its UTF-16 string are valid for the duration of the call.
        let handle = unsafe { PowerCreateRequest(&context) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }

        let mut request = Self {
            // PowerCreateRequest transfers ownership of a CloseHandle-compatible handle.
            handle: unsafe { OwnedHandle::from_raw_handle(handle) },
            applied: Options {
                sleep: false,
                display: false,
            },
        };
        if options.sleep {
            request.set(PowerRequestSystemRequired)?;
            request.applied.sleep = true;
        }
        if options.display {
            request.set(PowerRequestDisplayRequired)?;
            request.applied.display = true;
        }
        Ok(request)
    }

    fn set(&self, kind: POWER_REQUEST_TYPE) -> io::Result<()> {
        if unsafe { PowerSetRequest(self.handle.as_raw_handle(), kind) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // Clear each successful request, including after a partial activation.
        // Closing the handle releases the object even if Windows already cleared a request.
        unsafe {
            if self.applied.display {
                PowerClearRequest(self.handle.as_raw_handle(), PowerRequestDisplayRequired);
            }
            if self.applied.sleep {
                PowerClearRequest(self.handle.as_raw_handle(), PowerRequestSystemRequired);
            }
        }
    }
}
