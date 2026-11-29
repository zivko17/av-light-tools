//! The Windows clipboard, text only.

use crate::Result;

/// How many times opening the clipboard is tried: another program may hold it for a
/// moment (clipboard managers, remote desktop).
#[cfg(any(windows, test))]
const OPEN_ATTEMPTS: u32 = 5;

/// The pause between two attempts.
#[cfg(any(windows, test))]
const OPEN_PAUSE: std::time::Duration = std::time::Duration::from_millis(15);

/// Replaces the clipboard contents with `text` (`CF_UNICODETEXT`, NUL-terminated). The
/// clipboard is always closed again. Opening it is retried [`OPEN_ATTEMPTS`] times,
/// [`OPEN_PAUSE`] apart, while another program holds it. `Error::Unsupported` outside
/// Windows.
pub fn set_text(text: &str) -> Result<()> {
    imp::set_text(text)
}

/// Calls `f` up to `attempts` times (at least once), sleeping `pause` between failures;
/// the first success, else the last error.
#[cfg(any(windows, test))]
fn retry<T, E>(
    attempts: u32,
    pause: std::time::Duration,
    mut f: impl FnMut() -> std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    let mut left = attempts.max(1);
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) => {
                left -= 1;
                if left == 0 {
                    return Err(e);
                }
                std::thread::sleep(pause);
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use crate::{Error, Result};
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    /// Closes the clipboard when dropped, on every exit path.
    struct ClipboardGuard;

    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            // SAFETY: only constructed after a successful OpenClipboard on this thread.
            let _ = unsafe { CloseClipboard() };
        }
    }

    fn err(what: &str, e: windows::core::Error) -> Error {
        Error::Other(format!("clipboard: {what} failed: {e}"))
    }

    pub fn set_text(text: &str) -> Result<()> {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        let bytes = wide.len() * std::mem::size_of::<u16>();

        // SAFETY: a null owner window is allowed; success is paired with the guard's close.
        super::retry(super::OPEN_ATTEMPTS, super::OPEN_PAUSE, || unsafe {
            OpenClipboard(None)
        })
        .map_err(|e| err("open", e))?;
        let _guard = ClipboardGuard;

        // SAFETY: the clipboard is open and owned by this thread.
        unsafe { EmptyClipboard() }.map_err(|e| err("empty", e))?;

        // SAFETY: plain allocation of `bytes` bytes of movable global memory.
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) }.map_err(|e| err("alloc", e))?;

        // SAFETY: `hmem` is a valid movable block of `bytes` bytes; the locked pointer is
        // valid for `wide.len()` u16 writes until GlobalUnlock, and `wide` does not overlap it.
        let copied = unsafe {
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                false
            } else {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                // Unlock reports an error when the lock count reaches zero; that is expected.
                let _ = GlobalUnlock(hmem);
                true
            }
        };
        if !copied {
            // SAFETY: ownership was never handed to the clipboard, so we free the block.
            let _ = unsafe { GlobalFree(Some(hmem)) };
            return Err(Error::Other("clipboard: lock failed".into()));
        }

        // SAFETY: `hmem` holds NUL-terminated UTF-16 as CF_UNICODETEXT requires. On success
        // the system owns the memory.
        let set = unsafe { SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(hmem.0))) };
        if let Err(e) = set {
            // SAFETY: SetClipboardData failed, so we still own the block.
            let _ = unsafe { GlobalFree(Some(HGLOBAL(hmem.0))) };
            return Err(err("set data", e));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::{Error, Result};

    pub fn set_text(_text: &str) -> Result<()> {
        Err(Error::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    // Not on Windows: there it would overwrite the real clipboard of the machine.
    #[cfg(not(windows))]
    #[test]
    fn set_text_unsupported_off_windows() {
        assert!(matches!(set_text("hello"), Err(crate::Error::Unsupported)));
    }

    #[test]
    fn retry_stops_at_the_first_success() {
        let mut calls = 0;
        let r: std::result::Result<u32, &str> = retry(OPEN_ATTEMPTS, Duration::ZERO, || {
            calls += 1;
            if calls < 3 { Err("busy") } else { Ok(calls) }
        });
        assert_eq!(r, Ok(3));
        assert_eq!(calls, 3);
    }

    #[test]
    fn retry_gives_up_with_the_last_error() {
        let mut calls = 0;
        let start = Instant::now();
        let r: std::result::Result<(), u32> = retry(OPEN_ATTEMPTS, OPEN_PAUSE, || {
            calls += 1;
            Err(calls)
        });
        assert_eq!(r, Err(5));
        assert_eq!(calls, 5);
        // Four pauses between five attempts.
        assert!(start.elapsed() >= OPEN_PAUSE * 4);
        let mut once = 0;
        let _: std::result::Result<(), ()> = retry(0, Duration::ZERO, || {
            once += 1;
            Err(())
        });
        assert_eq!(once, 1, "at least one attempt");
    }
}
