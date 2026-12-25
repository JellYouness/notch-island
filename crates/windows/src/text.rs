//! Draws text with GDI, which is already loaded in every Windows program.
//! Letters are drawn four times too large and averaged down, so they are smooth
//! and evenly spaced at any size.

use island_core::canvas::Mask;
use island_core::view::{Rasterize, Weight};
use std::sync::OnceLock;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::core::{PCWSTR, w};

const OVERSAMPLE: usize = 4;
/// Nothing on the island has room for more characters than this.
const MAX_CHARS: usize = 200;

pub struct Gdi;

/// Windows 11's own interface font, or the older one where it is missing. The
/// small and large cuts have different spacing.
fn family(px: f32) -> PCWSTR {
    static NEW: OnceLock<bool> = OnceLock::new();
    // SAFETY: the font and device context are freed again.
    let new = *NEW.get_or_init(|| unsafe {
        let dc = CreateCompatibleDC(None);
        let font = make_font(20, FW_NORMAL.0, w!("Segoe UI Variable Text"));
        let old = SelectObject(dc, font.into());
        let mut name = [0; 64];
        let length = GetTextFaceW(dc, Some(&mut name)).max(0) as usize;
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        String::from_utf16_lossy(&name[..length.min(64)]).contains("Variable")
    });
    match new {
        true if px >= 28.0 => w!("Segoe UI Variable Display"),
        true => w!("Segoe UI Variable Text"),
        false => w!("Segoe UI"),
    }
}

unsafe fn make_font(height: i32, weight: u32, family: PCWSTR) -> HFONT {
    // SAFETY: plain call. The caller frees the font.
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            family,
        )
    }
}

impl Rasterize for Gdi {
    fn width(&mut self, text: &str, px: f32, weight: Weight) -> f32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        let weight = if weight == Weight::Bold {
            FW_SEMIBOLD
        } else {
            FW_NORMAL
        };
        // SAFETY: every object is created, used and freed here.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let font = make_font((px * OVERSAMPLE as f32).round() as i32, weight.0, family(px));
            let old = SelectObject(dc, font.into());
            let mut size = Default::default();
            let _ = GetTextExtentPoint32W(dc, &text, &mut size);
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            let _ = DeleteDC(dc);
            size.cx as f32 / OVERSAMPLE as f32
        }
    }

    fn line(&mut self, text: &str, px: f32, weight: Weight, max_width: f32) -> Mask {
        // Arabic and Hebrew begin on the right, so a long one is cut on the left.
        let backwards = |c: char| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fefc}');
        let first = text.chars().find(|c| c.is_alphabetic());
        let reading = if first.is_some_and(backwards) {
            DT_RTLREADING
        } else {
            Default::default()
        };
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
            let font = make_font((px * over as f32).round() as i32, weight.0, family(px));
            let old_font = SelectObject(dc, font.into());
            let mut r = RECT::default();
            let flags = DT_SINGLELINE | DT_NOPREFIX | reading;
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
