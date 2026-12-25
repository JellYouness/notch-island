//! Reading and writing text on the clipboard.

use std::sync::OnceLock;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::core::{Result, w};

/// Copies larger than this are not worth keeping in memory.
const MAX_BYTES: usize = 128 * 1024;

struct Open;

impl Open {
    fn new(hwnd: HWND) -> Result<Self> {
        // SAFETY: closed again in `drop`.
        unsafe { OpenClipboard(Some(hwnd))? };
        Ok(Self)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: only made after a successful open.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// Password managers mark what they copy with these formats.
fn is_private() -> bool {
    static FORMATS: OnceLock<[u32; 3]> = OnceLock::new();
    // SAFETY: plain calls, with the clipboard open.
    unsafe {
        let [ignore, exclude, history] = *FORMATS.get_or_init(|| {
            [
                RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
                RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
                RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            ]
        });
        if IsClipboardFormatAvailable(ignore).is_ok() || IsClipboardFormatAvailable(exclude).is_ok() {
            return true;
        }
        let Ok(allowed) = GetClipboardData(history) else {
            return false;
        };
        let memory = HGLOBAL(allowed.0);
        let value = GlobalLock(memory) as *const u32;
        let private = !value.is_null() && GlobalSize(memory) >= 4 && value.read_unaligned() == 0;
        let _ = GlobalUnlock(memory);
        private
    }
}

/// The text on the clipboard. `Err` means another program is using it right now.
pub fn read(hwnd: HWND, include_private: bool) -> Result<Option<String>> {
    let _open = Open::new(hwnd)?;
    if !include_private && is_private() {
        return Ok(None);
    }
    // SAFETY: the memory belongs to the clipboard, which stays open while we copy it.
    unsafe {
        let Ok(data) = GetClipboardData(CF_UNICODETEXT.0 as u32) else {
            return Ok(None);
        };
        let memory = HGLOBAL(data.0);
        let bytes = GlobalSize(memory);
        if bytes > MAX_BYTES {
            return Ok(None);
        }
        let start = GlobalLock(memory) as *const u16;
        if start.is_null() {
            return Ok(None);
        }
        let all = std::slice::from_raw_parts(start, bytes / 2);
        let text = all.split(|c| *c == 0).next().unwrap_or_default();
        let text = String::from_utf16_lossy(text);
        let _ = GlobalUnlock(memory);
        Ok(Some(text))
    }
}

pub fn write(hwnd: HWND, text: &str) -> Result<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let _open = Open::new(hwnd)?;
    // SAFETY: the block is large enough for the text, and the clipboard owns it
    // once `SetClipboardData` succeeds.
    unsafe {
        EmptyClipboard()?;
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2)?;
        let target = GlobalLock(memory) as *mut u16;
        if target.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
        let _ = GlobalUnlock(memory);
        SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0)))?;
    }
    Ok(())
}
