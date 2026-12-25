//! The island's pixels, and handing them to Windows with real transparency.

use crate::text::bitmap_info;
use island_core::canvas::Canvas;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::Result;

pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Result<Self> {
        // SAFETY: the bitmap stays selected and alive until `drop`.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            match CreateDIBSection(Some(dc), &bitmap_info(w, h), DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) => {
                    let old = SelectObject(dc, bitmap.into());
                    Ok(Self {
                        dc,
                        bitmap,
                        old,
                        bits: bits.cast(),
                        w,
                        h,
                    })
                }
                Err(e) => {
                    let _ = DeleteDC(dc);
                    Err(e)
                }
            }
        }
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        let (w, h) = (self.w as usize, self.h as usize);
        // SAFETY: the bitmap holds exactly w * h 32-bit pixels, and `self` is
        // borrowed for as long as the canvas is used.
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, w * h) };
        Canvas { w, h, px }
    }

    /// Shows the pixels with the window's top left corner at `x`, 0.
    pub fn present(&self, hwnd: HWND, x: i32) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        // SAFETY: the pointers are to locals that outlive the call.
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT { x, y: 0 }),
                Some(&SIZE {
                    cx: self.w,
                    cy: self.h,
                }),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: these are the objects made in `new`.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
