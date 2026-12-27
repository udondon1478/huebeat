//! Scheduling for the dedicated 20 ms producer, never the UI or model thread.
use windows_sys::Win32::{Foundation::HANDLE, System::Threading::*};

/// Register the current thread with the Windows multimedia scheduler.
/// Keep the guard on this thread until capture stops. Failure is non-fatal.
#[must_use]
pub struct AudioThread(HANDLE);
impl AudioThread {
    pub fn register() -> std::io::Result<Self> {
        let mut index = 0;
        // SAFETY: static UTF-16 task name and a live writable task index.
        let handle =
            unsafe { AvSetMmThreadCharacteristicsW(windows_sys::core::w!("Audio"), &mut index) };
        if handle.is_null() {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for AudioThread {
    fn drop(&mut self) {
        // SAFETY: the raw handle makes this guard !Send and !Sync.
        unsafe {
            AvRevertMmThreadCharacteristics(self.0);
        }
    }
}
pub(crate) fn background() {
    // SAFETY: only affects the current short-lived inference worker.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}
