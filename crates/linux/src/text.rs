//! Draws text in the desktop's own font. Font files are mapped, not loaded, so they
//! hardly count towards the island's memory. Which file to use is asked once from
//! `fc-match`, the program that every desktop has for this, and never kept running.

use ab_glyph_rasterizer::{Rasterizer, point};
use island_core::canvas::Mask;
use island_core::view::{Rasterize, Weight};
use rustix::mm::{MapFlags, ProtFlags, mmap};
use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder, Tag};
use rustybuzz::{Direction, Face, UnicodeBuffer};
use std::cell::RefCell;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use unicode_bidi::BidiInfo;

/// Nothing on the island has room for more characters than this.
const MAX_CHARS: usize = 200;
/// Fonts for other scripts that are remembered.
const MAX_FONTS: usize = 12;

struct Font {
    face: Face<'static>,
    /// Where it came from, so that it is not opened twice.
    file: (String, u32),
}

/// One weight of the interface font, and the fonts that fill its gaps.
#[derive(Default)]
struct Family {
    /// Empty only if this computer has no fonts at all.
    fonts: Vec<Font>,
    /// Characters that no font has.
    missing: Vec<char>,
}

pub struct Fonts([Family; 2]);

/// The fonts, shared by all windows.
#[derive(Clone)]
pub struct Text(Rc<RefCell<Fonts>>);

/// Maps a whole file for as long as the program runs.
fn map(path: &str) -> Option<&'static [u8]> {
    let file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len() as usize;
    if length == 0 {
        return None;
    }
    // SAFETY: a new private mapping that is never taken away. Font packages are updated
    // by replacing the file, which leaves this one as it is.
    unsafe {
        let start = mmap(
            std::ptr::null_mut(),
            length,
            ProtFlags::READ,
            MapFlags::PRIVATE,
            &file,
            0,
        );
        Some(std::slice::from_raw_parts(start.ok()?.cast::<u8>(), length))
    }
}

/// Asks for the best font: its file, and its number within it.
fn find(pattern: &str) -> Option<(String, u32)> {
    let out = Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", pattern])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let out = String::from_utf8(out.stdout).ok()?;
    let (file, index) = out.split_once('\n')?;
    // The upper half counts the named variants of a variable font.
    Some((file.into(), index.trim().parse::<u32>().unwrap_or(0) & 0xffff))
}

/// Any font, for a computer without `fc-match`.
fn any_font(folder: &Path, depth: usize) -> Option<(String, u32)> {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if path.is_dir() {
            folders.push(path);
        } else if name.contains("sans") && (name.ends_with("regular.ttf") || name == "dejavusans.ttf") {
            return Some((path.to_string_lossy().into(), 0));
        }
    }
    let deeper = |f: std::path::PathBuf| (depth > 0).then(|| any_font(&f, depth - 1)).flatten();
    folders.into_iter().find_map(deeper)
}

/// The font that the desktop uses for its own windows.
fn interface_font() -> String {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let schema = match desktop.to_ascii_lowercase() {
        d if d.contains("cinnamon") => "org.cinnamon.desktop.interface",
        d if d.contains("mate") => "org.mate.interface",
        d if d.contains("kde") => return kde_font().unwrap_or("sans-serif".into()),
        _ => "org.gnome.desktop.interface",
    };
    let font = crate::files::setting(schema, "font-name");
    font.and_then(|f| family(&f)).unwrap_or("sans-serif".into())
}

/// "Ubuntu Sans Medium 11" names a family, a style and a size. `fc-match` wants the
/// family alone.
fn family(font: &str) -> Option<String> {
    const STYLES: [&str; 9] = [
        "thin",
        "light",
        "regular",
        "book",
        "medium",
        "semi-bold",
        "semibold",
        "bold",
        "italic",
    ];
    let mut words: Vec<&str> = font.split_whitespace().collect();
    let size = |w: &str| w.parse::<f32>().is_ok();
    let style = |w: &str| STYLES.contains(&w.to_ascii_lowercase().as_str());
    while words.len() > 1 && words.last().is_some_and(|w| size(w) || style(w)) {
        words.pop();
    }
    let name = words.join(" ");
    (!name.is_empty()).then(|| name.trim_end_matches(',').into())
}

fn kde_font() -> Option<String> {
    let file = crate::settings::folder("XDG_CONFIG_HOME", ".config").join("kdeglobals");
    let text = std::fs::read_to_string(file).ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("font="))?;
    line.split(',').next().filter(|f| !f.is_empty()).map(String::from)
}

impl Font {
    fn open(file: (String, u32), weight: Weight) -> Option<Self> {
        let mut face = Face::from_slice(map(&file.0)?, file.1)?;
        let weight = if weight == Weight::Bold { 600.0 } else { 400.0 };
        // Does nothing for a font that has only one weight.
        face.set_variation(Tag::from_bytes(b"wght"), weight);
        Some(Self { face, file })
    }

    fn has(&self, c: char) -> bool {
        let Some(glyph) = self.face.glyph_index(c) else {
            return false;
        };
        // Fonts with coloured pictures have no outlines to draw.
        c.is_whitespace() || self.face.glyph_bounding_box(glyph).is_some()
    }
}

/// A weight as `fc-match` counts it.
fn number(weight: Weight) -> u32 {
    if weight == Weight::Bold { 180 } else { 80 }
}

/// Characters that only change how others are shown.
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ad}')
}

impl Family {
    fn new(name: &str, weight: Weight) -> Self {
        let mut pattern = String::new();
        for c in name.chars() {
            if matches!(c, '-' | ':' | ',' | '\\') {
                pattern.push('\\');
            }
            pattern.push(c);
        }
        let file = find(&format!("{pattern}:weight={}", number(weight)));
        let file = file.or_else(|| any_font(Path::new("/usr/share/fonts"), 4));
        let font = file.and_then(|f| Font::open(f, weight));
        Self {
            fonts: font.into_iter().collect(),
            missing: Vec::new(),
        }
    }

    /// The number of the font that has this character.
    fn font_for(&mut self, c: char, weight: Weight) -> usize {
        if let Some(i) = self.fonts.iter().position(|f| f.has(c)) {
            return i;
        }
        if self.fonts.is_empty() || self.missing.contains(&c) {
            return 0;
        }
        if self.fonts.len() < MAX_FONTS {
            let file = find(&format!(
                "sans-serif:charset={:x}:weight={}:color=false",
                c as u32,
                number(weight)
            ));
            let new = file.filter(|f| self.fonts.iter().all(|known| known.file != *f));
            if let Some(font) = new.and_then(|f| Font::open(f, weight)).filter(|f| f.has(c)) {
                self.fonts.push(font);
                return self.fonts.len() - 1;
            }
        }
        if self.missing.len() < 256 {
            self.missing.push(c);
        }
        0
    }
}

struct Glyph {
    font: usize,
    id: GlyphId,
    x: f32,
    y: f32,
}

impl Fonts {
    /// Places the letters of a line, from left to right. Returns its width.
    fn shape(&mut self, text: &str, px: f32, weight: Weight) -> (Vec<Glyph>, f32) {
        let family = &mut self.0[weight as usize];
        let mut glyphs = Vec::new();
        let mut pen = 0.0;
        let bidi = BidiInfo::new(text, None);
        for paragraph in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
            for run in runs {
                let backwards = levels[run.start].is_rtl();
                // Parts of the run in one font each.
                let mut parts: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
                for (at, c) in text[run.clone()].char_indices() {
                    let at = run.start + at;
                    let end = at + c.len_utf8();
                    let last = parts.last_mut();
                    let font = match &last {
                        // Marks and spaces stay with what they belong to.
                        Some(l)
                            if invisible(c) || (family.fonts[l.0].has(c) && !c.is_ascii_alphanumeric()) =>
                        {
                            l.0
                        }
                        _ if invisible(c) => 0,
                        _ => family.font_for(c, weight),
                    };
                    match last {
                        Some(l) if l.0 == font => l.1.end = end,
                        _ => parts.push((font, at..end)),
                    }
                }
                if backwards {
                    parts.reverse();
                }
                for (font, range) in parts {
                    let face = &family.fonts[font].face;
                    let scale = px / face.units_per_em() as f32;
                    let mut buffer = UnicodeBuffer::new();
                    buffer.push_str(&text[range.clone()]);
                    buffer.guess_segment_properties();
                    buffer.set_direction(if backwards {
                        Direction::RightToLeft
                    } else {
                        Direction::LeftToRight
                    });
                    let shaped = rustybuzz::shape(face, &[], buffer);
                    let all = shaped.glyph_infos().iter().zip(shaped.glyph_positions());
                    for (info, position) in all {
                        // The box for a character that is missing says nothing.
                        if info.glyph_id == 0 {
                            continue;
                        }
                        glyphs.push(Glyph {
                            font,
                            id: GlyphId(info.glyph_id as u16),
                            x: pen + position.x_offset as f32 * scale,
                            y: position.y_offset as f32 * scale,
                        });
                        pen += position.x_advance as f32 * scale;
                    }
                }
            }
        }
        (glyphs, pen)
    }

    fn line(&mut self, text: &str, px: f32, weight: Weight, max_width: f32) -> Mask {
        let text: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(MAX_CHARS)
            .collect();
        if text.is_empty() || max_width < 1.0 || self.0[weight as usize].fonts.is_empty() {
            return Mask::default();
        }
        let (mut glyphs, mut width) = self.shape(&text, px, weight);
        if width > max_width {
            let ends: Vec<usize> = text.char_indices().map(|c| c.0).collect();
            // How many letters fit in front of the dots.
            let mut fitting = (0, ends.len());
            (glyphs, width) = (Vec::new(), 0.0);
            while fitting.0 < fitting.1 {
                let middle = (fitting.0 + fitting.1) / 2;
                let cut = format!("{}…", text[..ends[middle]].trim_end());
                let line = self.shape(&cut, px, weight);
                if line.1 <= max_width {
                    (glyphs, width) = line;
                    fitting.0 = middle + 1;
                } else {
                    fitting.1 = middle;
                }
            }
        }
        let fonts = &self.0[weight as usize].fonts;
        let main = &fonts[0].face;
        let scale = px / main.units_per_em() as f32;
        let ascent = (main.ascender() as f32 * scale).round();
        let descent = (-main.descender() as f32 * scale).ceil();
        let (w, h) = (
            width.ceil().max(1.0) as usize,
            (ascent + descent).max(1.0) as usize,
        );
        let mut raster = Rasterizer::new(w, h);
        for glyph in glyphs {
            let face = &fonts[glyph.font].face;
            let mut pen = Pen {
                raster: &mut raster,
                scale: px / face.units_per_em() as f32,
                at: (glyph.x, ascent - glyph.y),
                size: (w as f32, h as f32),
                start: (0.0, 0.0),
                last: (0.0, 0.0),
            };
            face.outline_glyph(glyph.id, &mut pen);
        }
        let mut mask = Mask {
            w,
            h,
            a: vec![0; w * h],
        };
        raster.for_each_pixel(|i, cover| mask.a[i] = (cover.min(1.0) * 255.0 + 0.5) as u8);
        mask
    }
}

/// Draws the outline of a letter. The rasterizer has no room outside the picture, so
/// what would be there is moved to its edge.
struct Pen<'a> {
    raster: &'a mut Rasterizer,
    scale: f32,
    at: (f32, f32),
    size: (f32, f32),
    start: (f32, f32),
    last: (f32, f32),
}

impl Pen<'_> {
    fn place(&self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = (self.at.0 + x * self.scale, self.at.1 - y * self.scale);
        (x.clamp(0.0, self.size.0), y.clamp(0.0, self.size.1))
    }
}

impl OutlineBuilder for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.place(x, y);
        self.last = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.place(x, y);
        self.raster
            .draw_line(point(self.last.0, self.last.1), point(to.0, to.1));
        self.last = to;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, to) = (self.place(x1, y1), self.place(x, y));
        self.raster.draw_quad(
            point(self.last.0, self.last.1),
            point(a.0, a.1),
            point(to.0, to.1),
        );
        self.last = to;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, to) = (self.place(x1, y1), self.place(x2, y2), self.place(x, y));
        self.raster.draw_cubic(
            point(self.last.0, self.last.1),
            point(a.0, a.1),
            point(b.0, b.1),
            point(to.0, to.1),
        );
        self.last = to;
    }

    fn close(&mut self) {
        let (from, to) = (self.last, self.start);
        self.raster.draw_line(point(from.0, from.1), point(to.0, to.1));
        self.last = to;
    }
}

impl Text {
    pub fn new() -> Self {
        let name = interface_font();
        let families = [Weight::Regular, Weight::Bold].map(|w| Family::new(&name, w));
        Self(Rc::new(RefCell::new(Fonts(families))))
    }
}

impl Rasterize for Text {
    fn line(&mut self, text: &str, px: f32, weight: Weight, max_width: f32) -> Mask {
        self.0.borrow_mut().line(text, px, weight, max_width)
    }

    fn width(&mut self, text: &str, px: f32, weight: Weight) -> f32 {
        let mut fonts = self.0.borrow_mut();
        if fonts.0[weight as usize].fonts.is_empty() {
            return 0.0;
        }
        fonts.shape(text, px, weight).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_is_split_from_its_style_and_size() {
        assert_eq!(family("Ubuntu Sans Medium 11").as_deref(), Some("Ubuntu Sans"));
        assert_eq!(family("Cantarell 11").as_deref(), Some("Cantarell"));
        assert_eq!(family("Inter Variable, 10.5").as_deref(), Some("Inter Variable"));
        assert_eq!(family(""), None);
    }

    #[test]
    fn long_lines_are_cut_and_every_script_is_drawn() {
        let mut text = Text::new();
        if text.0.borrow().0[0].fonts.is_empty() {
            return; // A computer without fonts.
        }
        let all = text.line("A long line of text", 20.0, Weight::Regular, 1000.0);
        let cut = text.line("A long line of text", 20.0, Weight::Regular, 90.0);
        assert!(all.w > 90 && cut.w <= 90 && cut.w > 60, "{} {}", all.w, cut.w);
        assert_eq!(cut.a.len(), cut.w * cut.h);
        for s in ["جزيرة", "Ünï", "שלום abc", "a\u{200d}b", "😀 x"] {
            let mask = text.line(s, 20.0, Weight::Bold, 300.0);
            assert!(mask.a.iter().any(|a| *a > 128), "{s}");
        }
        assert_eq!(text.line("", 20.0, Weight::Bold, 300.0).w, 0);
    }
}
