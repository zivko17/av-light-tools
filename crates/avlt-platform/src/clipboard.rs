//! The Windows clipboard, text only.

use crate::Result;

/// Replaces the clipboard contents with `text` (`CF_UNICODETEXT`, NUL-terminated). The
/// clipboard is always closed again. `Error::Unsupported` outside Windows.
pub fn set_text(text: &str) -> Result<()> {
    imp::set_text(text)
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
        unsafe { OpenClipboard(None) }.map_err(|e| err("open", e))?;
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

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::Error;

    #[test]
    fn set_text_unsupported_off_windows() {
        assert!(matches!(set_text("hello"), Err(Error::Unsupported)));
    }
}
