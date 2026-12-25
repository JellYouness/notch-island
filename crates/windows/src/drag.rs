//! Files dragged onto the island and back out of it.

use crate::island;
use windows::Win32::Foundation::{HWND, POINTL, S_OK};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Ref, Result, implement};

const FILES: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

#[implement(IDropTarget)]
pub struct Target(pub isize);

impl Target {
    /// The window it belongs to.
    fn window(&self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

/// Asks for a copy, because a "move" would make the source delete its file.
/// The shelf only remembers where the file is.
fn effect(allowed: DROPEFFECT) -> DROPEFFECT {
    if allowed.contains(DROPEFFECT_COPY) {
        DROPEFFECT_COPY
    } else {
        allowed & DROPEFFECT_LINK
    }
}

fn paths(data: &IDataObject) -> Result<Vec<String>> {
    // SAFETY: the medium is released after its handle was last used.
    unsafe {
        let mut medium = data.GetData(&FILES)?;
        let drop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(drop, u32::MAX, None);
        let paths = (0..count).map(|i| {
            let length = DragQueryFileW(drop, i, None) as usize;
            let mut path = vec![0; length + 1];
            DragQueryFileW(drop, i, Some(&mut path));
            String::from_utf16_lossy(&path[..length])
        });
        let paths = paths.collect();
        ReleaseStgMedium(&mut medium);
        Ok(paths)
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        out: *mut DROPEFFECT,
    ) -> Result<()> {
        // SAFETY: OLE passes a valid pointer and object for the length of the call.
        unsafe {
            // "No" is S_FALSE, which also counts as success, so compare exactly.
            let has_files = data.as_ref().is_some_and(|d| d.QueryGetData(&FILES) == S_OK);
            let accept = has_files && island::drag_over(self.window(), true);
            *out = if accept { effect(*out) } else { DROPEFFECT_NONE };
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            *out = if island::is_dragging(self.window()) {
                effect(*out)
            } else {
                DROPEFFECT_NONE
            }
        };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        island::drag_over(self.window(), false);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        out: *mut DROPEFFECT,
    ) -> Result<()> {
        let accept = island::is_dragging(self.window());
        island::drag_over(self.window(), false);
        // SAFETY: as above.
        unsafe { *out = if accept { effect(*out) } else { DROPEFFECT_NONE } };
        if let (true, Some(data)) = (accept, data.as_ref()) {
            island::dropped(self.window(), paths(data)?);
        }
        Ok(())
    }
}

/// Lets the person drop a shelf file somewhere else. Returns when they let go.
pub fn drag_out(hwnd: HWND, path: &str) -> Result<()> {
    // SAFETY: plain COM calls on the window's own thread.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
        // Never "move": the original belongs where the person left it.
        SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK)?;
    }
    Ok(())
}
