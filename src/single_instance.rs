use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::thread;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE,
};

const MUTEX_NAME: &str = "Local\\UmbraNoiseApp_SingleInstance_v1";
const WAKE_EVENT_NAME: &str = "Local\\UmbraNoiseApp_WakeWindow_v1";

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub struct SingleInstanceGuard {
    mutex_handle: HANDLE,
    wake_event: HANDLE,
}

unsafe impl Send for SingleInstanceGuard {}

impl SingleInstanceGuard {
    pub fn acquire_or_signal_existing() -> Option<Self> {
        let mutex_w = to_wide(MUTEX_NAME);
        let event_w = to_wide(WAKE_EVENT_NAME);

        unsafe {
            let mutex = CreateMutexW(std::ptr::null(), 1, mutex_w.as_ptr());
            if mutex.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let ev = OpenEventW(EVENT_MODIFY_STATE, 0, event_w.as_ptr());
                if !ev.is_null() {
                    SetEvent(ev);
                    CloseHandle(ev);
                }
                CloseHandle(mutex);
                return None;
            }

            let wake_event = CreateEventW(std::ptr::null(), 0, 0, event_w.as_ptr());
            Some(Self {
                mutex_handle: mutex,
                wake_event,
            })
        }
    }

    pub fn spawn_wake_listener<F>(&self, on_wake: F)
    where
        F: Fn() + Send + 'static,
    {
        if self.wake_event.is_null() {
            return;
        }
        let raw_handle = self.wake_event as usize;
        thread::Builder::new()
            .name("umbra-wake-listener".to_string())
            .spawn(move || unsafe {
                let handle = raw_handle as HANDLE;
                loop {
                    let res = WaitForSingleObject(handle, INFINITE);
                    if res != 0 {
                        break;
                    }
                    on_wake();
                }
            })
            .ok();
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.wake_event.is_null() {
                CloseHandle(self.wake_event);
            }
            if !self.mutex_handle.is_null() {
                CloseHandle(self.mutex_handle);
            }
        }
    }
}
