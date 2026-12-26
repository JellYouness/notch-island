//! Draws text with Core Text, in the font of the system itself.

use island_core::canvas::Mask;
use island_core::view::{Rasterize, Weight};
use objc2_app_kit::{NSFont, NSFontWeightRegular, NSFontWeightSemibold};
use objc2_core_foundation::{
    CFAttributedString, CFDictionary, CFRetained, CFString, CFType, CGFloat, kCFBooleanTrue,
};
use objc2_core_graphics::{CGBitmapContextCreate, CGContext, CGImageAlphaInfo};
use objc2_core_text::{
    CTFont, CTLine, CTLineTruncationType, kCTFontAttributeName, kCTForegroundColorFromContextAttributeName,
};

/// Nothing on the island has room for more characters than this.
const MAX_CHARS: usize = 200;

pub struct CoreText {
    /// Pixels to a point. The font spaces its letters by their size in points.
    pub scale: f32,
}

struct Shaped {
    line: CFRetained<CTLine>,
    width: f64,
    ascent: f64,
    descent: f64,
}

impl CoreText {
    fn shape(&self, text: &str, px: f32, weight: Weight) -> Shaped {
        // SAFETY: the attributes have the types that Core Text asks for.
        unsafe {
            let weight = match weight {
                Weight::Regular => NSFontWeightRegular,
                Weight::Bold => NSFontWeightSemibold,
            };
            let font = NSFont::systemFontOfSize_weight((px / self.scale) as CGFloat, weight);
            // NSFont and CTFont are the same object by two names.
            let font: &CTFont = &*(&raw const *font).cast();
            let yes = kCFBooleanTrue.expect("a constant of the system");
            let attributes = CFDictionary::<CFString, CFType>::from_slices(
                &[kCTFontAttributeName, kCTForegroundColorFromContextAttributeName],
                &[font.as_ref(), yes.as_ref()],
            );
            let text = CFString::from_str(text);
            let text = CFAttributedString::new(None, Some(&text), Some(attributes.as_opaque()));
            measure(CTLine::with_attributed_string(&text.expect("plain text")))
        }
    }
}

fn measure(line: CFRetained<CTLine>) -> Shaped {
    let (mut ascent, mut descent, mut leading) = (0.0, 0.0, 0.0);
    // SAFETY: fills in locals.
    let width = unsafe { line.typographic_bounds(&mut ascent, &mut descent, &mut leading) };
    Shaped {
        line,
        width,
        ascent,
        descent,
    }
}

impl Rasterize for CoreText {
    fn width(&mut self, text: &str, px: f32, weight: Weight) -> f32 {
        self.shape(text, px, weight).width as f32 * self.scale
    }

    fn line(&mut self, text: &str, px: f32, weight: Weight, max_width: f32) -> Mask {
        let plain = |c: char| if c.is_control() { ' ' } else { c };
        let text: String = text.chars().map(plain).take(MAX_CHARS).collect();
        if text.is_empty() || max_width < 1.0 {
            return Mask::default();
        }
        let scale = self.scale as f64;
        let room = max_width as f64 / scale;
        let mut shaped = self.shape(&text, px, weight);
        if shaped.width > room {
            let more = self.shape("…", px, weight);
            // SAFETY: both lines are alive.
            let short = unsafe {
                let end = CTLineTruncationType::End;
                shaped.line.truncated_line(room, end, Some(&more.line))
            };
            shaped = short.map_or(more, measure);
        }
        let w = ((shaped.width * scale).ceil() as usize)
            .min(max_width as usize)
            .max(1);
        let above = (shaped.ascent * scale).ceil();
        let below = (shaped.descent * scale).ceil();
        let h = (above + below) as usize;
        let mut mask = Mask {
            w,
            h,
            a: vec![0; w * h],
        };
        // SAFETY: the context draws into `mask`, which outlives it, with one byte a pixel.
        unsafe {
            let out = mask.a.as_mut_ptr().cast();
            let Some(context) = CGBitmapContextCreate(out, w, h, 8, w, None, CGImageAlphaInfo::Only.0) else {
                return Mask::default();
            };
            let line = &shaped.line;
            let (page, context) = (&*context, Some(&*context));
            CGContext::set_should_smooth_fonts(context, false);
            CGContext::scale_ctm(context, scale, scale);
            CGContext::set_text_position(context, 0.0, below / scale);
            line.draw(page);
        }
        mask
    }
}
