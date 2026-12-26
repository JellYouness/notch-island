//! The island's own small window for a menu, a message or a question, in its style.

use crate::display::{Display, Id, Place, Screen};
use crate::text::Text;
use island_core::canvas::{Canvas, Rect};
use island_core::view::{Rasterize, Weight};
use std::time::Instant;

const WHITE: u32 = 0xffff_ffff;
const GROUND: u32 = 0xff1f_1f22;
const BLUE: u32 = 0xff0a_84ff;
const RADIUS: f32 = 13.0;
/// Room for the shadow, on all sides but the top one.
const EDGE: f32 = 14.0;
const TEXT_PX: f32 = 13.0;
const LINE: f32 = 19.0;
const PAD: f32 = 18.0;
const ROW: f32 = 30.0;
const BUTTON: (f32, f32) = (96.0, 30.0);

/// What happens when somebody chooses something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    Nothing,
    UseCalendar,
    ClearClips,
    LookForUpdate,
    OfferUpdate,
    Install,
    RemoveCalendar(u64),
    Quit,
}

pub enum Kind {
    Menu(Vec<(String, Then)>),
    Message(String),
    /// With what to do if the person agrees, and how that button is called.
    Question(String, &'static str, Then),
}

pub struct Dialog {
    pub id: Id,
    menu: bool,
    lines: Vec<String>,
    /// Without what they do, if they do nothing right now.
    buttons: Vec<(String, Rect, Option<Then>)>,
    /// The button under the pointer, and the one that was pressed.
    lit: Option<usize>,
    pressed: Option<usize>,
    /// Of the panel, without its shadow.
    size: (f32, f32),
    place: (f32, f32),
    scale: f32,
    /// The display could not take it yet, and says when it can.
    pub stale: bool,
    /// When a menu that the pointer has left closes.
    pub closes: Option<Instant>,
}

/// Breaks text into lines that fit, at spaces where there are any.
fn wrap(text: &str, raster: &mut Text, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut fits = |s: &str| raster.width(s, TEXT_PX, Weight::Regular) <= width;
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_inclusive(' ') {
            if !line.is_empty() && !fits(&format!("{line}{}", word.trim_end())) {
                out.push(std::mem::take(&mut line));
            }
            // A path can be longer than a line.
            for c in word.chars() {
                line.push(c);
                if line.len() > 8 && !line.contains(' ') && !fits(&line) {
                    line.pop();
                    out.push(std::mem::replace(&mut line, c.into()));
                }
            }
        }
        out.push(line);
    }
    out
}

impl Dialog {
    /// `at` is where its top goes, and its middle for messages or its left edge for a
    /// menu, in the display's units.
    pub fn open(display: &mut dyn Display, screen: &Screen, kind: Kind, at: (f32, f32)) -> Option<Self> {
        let mut raster = Text::new();
        let menu = matches!(kind, Kind::Menu(_));
        let (mut lines, mut buttons) = (Vec::new(), Vec::new());
        let mut size = (330.0, 0.0);
        match kind {
            Kind::Menu(rows) => {
                let mut wide = |t: &String| raster.width(t, TEXT_PX, Weight::Regular);
                size.0 = rows.iter().map(|r| wide(&r.0)).fold(180.0, f32::max).ceil() + 36.0;
                let count = rows.len() as f32;
                for (i, (text, then)) in rows.into_iter().enumerate() {
                    let row = Rect::new(6.0, 6.0 + i as f32 * ROW, size.0 - 12.0, ROW);
                    buttons.push((text, row, Some(then).filter(|t| *t != Then::Nothing)));
                }
                size.1 = count * ROW + 12.0;
            }
            Kind::Message(text) | Kind::Question(text, ..) if text.is_empty() => return None,
            Kind::Message(ref text) | Kind::Question(ref text, ..) => {
                lines = wrap(text, &mut raster, size.0 - PAD * 2.0);
                let y = PAD + lines.len() as f32 * LINE + 12.0;
                let button = |n: f32| {
                    let x = size.0 - PAD - BUTTON.0 - n * (BUTTON.0 + 8.0);
                    Rect::new(x, y, BUTTON.0, BUTTON.1)
                };
                if let Kind::Question(_, yes, then) = kind {
                    buttons.push(("Cancel".into(), button(1.0), Some(Then::Nothing)));
                    buttons.push((yes.into(), button(0.0), Some(then)));
                } else {
                    buttons.push(("OK".into(), button(0.0), Some(Then::Nothing)));
                }
                size.1 = y + BUTTON.1 + PAD - 4.0;
            }
        }
        let id = display.open(screen, true)?;
        let (unit, free) = (screen.unit, &screen.free);
        let half = size.0 * unit / 2.0;
        let (left, right) = (free.x as f32 + half, (free.x + free.w) as f32 - half);
        let middle = if menu { at.0 + half } else { at.0 };
        let lowest = (free.y + free.h) as f32 - (size.1 + EDGE) * unit;
        let place = (
            middle.max(left).min(right.max(left)),
            at.1.min(lowest).max(free.y as f32),
        );
        Some(Self {
            id,
            menu,
            lines,
            buttons,
            lit: None,
            pressed: None,
            size,
            place,
            scale: screen.scale,
            stale: false,
            closes: None,
        })
    }

    pub fn paint(&mut self, display: &mut dyn Display) {
        let (w, h) = self.size;
        let sheet = display.begin(self.id, (w + EDGE * 2.0, h + EDGE));
        self.stale = sheet.is_none();
        let Some(sheet) = sheet else { return };
        let s = self.scale;
        let mut raster = Text::new();
        let mut canvas = Canvas::new(sheet.w, sheet.h, display.pixels(self.id));
        canvas.clear();
        let left = (sheet.w as f32 / s - w) / 2.0;
        // A soft shadow, out of a few layers.
        for i in 0..7 {
            let out = EDGE - 2.0 - i as f32 * 2.0;
            let r = Rect::new(left - out, 3.0 - out * 0.2, w + out * 2.0, h + out * 0.9);
            canvas.fill(r.scaled(s), (RADIUS + out) * s, 0xff00_0000, 0.045);
        }
        let panel = Rect::new(left, 0.0, w, h).scaled(s);
        canvas.fill(panel, RADIUS * s, GROUND, 1.0);
        canvas.outline(panel, RADIUS * s, s.max(1.0), WHITE, 0.14);
        for (i, line) in self.lines.iter().enumerate() {
            let mask = raster.line(line, TEXT_PX * s, Weight::Regular, (w - PAD) * s);
            let y = PAD + (i as f32 + 0.5) * LINE;
            canvas.mask(&mask, (left + PAD) * s, y * s - mask.h as f32 / 2.0, WHITE, 0.92);
        }
        let last = self.buttons.len() - 1;
        for (i, (text, r, then)) in self.buttons.iter().enumerate() {
            let lit = self.lit == Some(i) && then.is_some();
            let r = Rect { x: r.x + left, ..*r };
            let main = !self.menu && i == last;
            let (color, alpha) = match (main || (self.menu && lit), lit) {
                (true, true) => (BLUE, 1.0),
                (true, false) => (BLUE, 0.86),
                (_, true) => (WHITE, 0.2),
                _ => (WHITE, if self.menu { 0.0 } else { 0.12 }),
            };
            canvas.fill(r.scaled(s), 8.0 * s, color, alpha);
            let mask = raster.line(text, TEXT_PX * s, Weight::Regular, (r.w - 16.0) * s);
            let x = if self.menu {
                (r.x + 12.0) * s
            } else {
                (r.x + r.w / 2.0) * s - mask.w as f32 / 2.0
            };
            let y = (r.y + r.h / 2.0) * s - mask.h as f32 / 2.0;
            canvas.mask(&mask, x, y, WHITE, if then.is_some() { 1.0 } else { 0.4 });
        }
        let place = Place {
            middle: self.place.0,
            top: self.place.1,
            hit: Rect::new(left, 0.0, w, h),
        };
        display.end(self.id, place, None);
    }

    /// Returns whether something has to be drawn again.
    pub fn point(&mut self, at: Option<(f32, f32)>) -> bool {
        let on = |(x, y): (f32, f32)| self.buttons.iter().position(|b| b.1.contains(x - EDGE, y));
        let lit = at.and_then(on);
        std::mem::replace(&mut self.lit, lit) != lit
    }

    pub fn press(&mut self) {
        self.pressed = self.lit;
    }

    /// What was chosen, if anything.
    pub fn release(&mut self) -> Option<Then> {
        let pressed = self.pressed.take().filter(|p| self.lit == Some(*p))?;
        self.buttons[pressed].2
    }

    pub fn is_menu(&self) -> bool {
        self.menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_breaks_at_spaces_and_long_paths_anywhere() {
        let mut raster = Text::new();
        let text = format!("Some words that go on and on\n\n/{}", "folder/".repeat(20));
        let lines = wrap(&text, &mut raster, 120.0);
        assert!(lines.len() > 5 && lines.contains(&String::new()));
        assert_eq!(lines.concat().replace(' ', ""), text.replace([' ', '\n'], ""));
        assert!(
            lines
                .iter()
                .all(|l| raster.width(l.trim_end(), TEXT_PX, Weight::Regular) <= 121.0)
        );
    }
}
