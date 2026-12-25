//! Draws text with GDI, which is already loaded in every Windows program.
//! Letters are drawn four times too large and averaged down, so they are smooth
//! and evenly spaced at any size.

use island_core::canvas::Mask;
use island_core::view::{Rasterize, Weight};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::core::w;

const OVERSAMPLE: usize = 4;
/// Nothing on the island has room for more characters than this.
const MAX_CHARS: usize = 200;

pub struct Gdi;

impl Rasterize for Gdi {
    fn line(&mut self, text: &str, px: f32, weight: Weight, max_width: f32) -> Mask {
        let mut text: Vec<u16> = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(MAX_CHARS)
            .collect::<String>()
            .encode_utf16()
            .collect();
        if text.is_empty() || max_width < 1.0 {
            return Mask::default();
        }
        let weight = if weight == Weight::Bold {
            FW_SEMIBOLD
        } else {
            FW_NORMAL
        };
        let over = OVERSAMPLE as i32;
        // SAFETY: every object is created, used and freed here, and the pixels are
        // read only while the bitmap that owns them exists.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let font = CreateFontW(
                -(px * over as f32).round() as i32,
                0,
                0,
                0,
                weight.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_TT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let old_font = SelectObject(dc, font.into());
            let mut r = RECT::default();
            let flags = DT_SINGLELINE | DT_NOPREFIX;
            DrawTextW(dc, &mut text, &mut r, flags | DT_CALCRECT);
            r.right = r.right.min(max_width as i32 * over);
            let w = (r.right + over - 1) / over;
            let h = (r.bottom + over - 1) / over;
            let mut mask = Mask {
                w: w as usize,
                h: h as usize,
                a: vec![0; (w * h) as usize],
            };

            let info = bitmap_info(w * over, h * over);
            let mut bits = std::ptr::null_mut();
            if let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                let old_bitmap = SelectObject(dc, bitmap.into());
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00ff_ffff));
                DrawTextW(dc, &mut text, &mut r, flags | DT_END_ELLIPSIS);
                let _ = GdiFlush();
                let stride = mask.w * OVERSAMPLE;
                let pixels = std::slice::from_raw_parts(bits as *const u32, stride * mask.h * OVERSAMPLE);
                for (i, out) in mask.a.iter_mut().enumerate() {
                    let (x, y) = (i % mask.w * OVERSAMPLE, i / mask.w * OVERSAMPLE);
                    let rows = (y..y + OVERSAMPLE).map(|y| &pixels[y * stride + x..][..OVERSAMPLE]);
                    let sum: u32 = rows.flatten().map(|p| (p >> 8) & 0xff).sum();
                    *out = (sum / (OVERSAMPLE * OVERSAMPLE) as u32) as u8;
                }
                SelectObject(dc, old_bitmap);
                let _ = DeleteObject(bitmap.into());
            } else {
                mask = Mask::default();
            }
            SelectObject(dc, old_font);
            let _ = DeleteObject(font.into());
            let _ = DeleteDC(dc);
            mask
        }
    }
}

/// A 32-bit bitmap whose first row is the top one.
pub fn bitmap_info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    }
}
