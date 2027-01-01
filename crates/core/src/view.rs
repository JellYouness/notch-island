//! Turns the state into pixels. Sizes are in logical units and multiplied by the
//! screen's scale when drawn.

use crate::ask::{Ask, Question};
use crate::call::{Person, dots};
use crate::canvas::{Canvas, Ground, Image, Mask, Panel, Rect, SHADOW};
use crate::claude::{Agent, Event};
use crate::feature::{FEATURES, Feature};
use crate::look::{Choice, HUES, STYLES, Style, hue};
use crate::motion::smooth;
use crate::notes::Field;
use crate::state::{
    Action, Alert, Body, Card, KEYS, Laid, Level, List, Media, NOTICE_LINES, Page, Part, Reply, SCREEN_COUNT,
    SHELF_COLUMNS, Sensor, Shape, Source, State, Tab, Talk, Tone, Updates, clock,
};

const OPEN_W: f32 = 360.0;
const ALERT_H: f32 = 72.0;
/// A card to answer: its text, then the choices.
const TEXT_H: f32 = 17.0;
const TEXT_PX: f32 = 12.0;
const TEXT_LINES: usize = 7;
const QUESTION_H: f32 = 19.0;
const QUESTION_PX: f32 = 14.0;
const QUESTION_LINES: usize = 3;
const OPTION_H: f32 = 48.0;
const BUTTON_H: f32 = 36.0;
const GAP: f32 = 8.0;
const TABS_H: f32 = 44.0;
const PLAYER_H: f32 = 142.0;
const SILENCE_H: f32 = 72.0;
const CALL_H: f32 = 130.0;
/// The room of each person in a call, and the size of the picture.
const PERSON_W: f32 = 58.0;
const PERSON: f32 = 42.0;
/// Between the dots of its timer.
const DOT: f32 = 2.5;
const EMPTY_H: f32 = 104.0;
/// The past notifications: a line above the list, and its rows.
const HEAD_H: f32 = 36.0;
const NOTICE_H: f32 = 52.0;
/// The lines of one that shows all of its text.
const READ_H: f32 = 18.0;
const READ_PX: f32 = 13.0;
const READ_X: f32 = 70.0;
const READ_W: f32 = 236.0;
const ROW_H: f32 = 34.0;
/// A shelf tile. A row of them fills the width.
const TILE_W: f32 = 83.0;
const TILE_H: f32 = 88.0;
const TILES_X: f32 = (OPEN_W - TILE_W * SHELF_COLUMNS as f32) / 2.0;
/// The most room a file's picture gets.
pub const THUMB: (f32, f32) = (62.0, 50.0);
const LIST_PAD: f32 = 10.0;
/// The field for notes, without its lines.
const FIELD_PAD: f32 = 16.0;
const FIELD_X: f32 = 42.0;
const FIELD_W: f32 = OPEN_W - FIELD_X - 24.0;
const FIELD_LINES: usize = 5;
/// The field of a card, where its text stands, and the button that sends it.
const REPLY_LINES: usize = 3;
const REPLY_X: f32 = PAD + 12.0;
const REPLY_W: f32 = OPEN_W - REPLY_X - PAD - 40.0;
const SEND_W: f32 = 24.0;
/// What an empty list says.
const HINT_H: f32 = 40.0;
const PAD: f32 = 18.0;
/// Closed, the island is lower than the tabs of a browser are tall.
const CHIP_H: f32 = 22.0;
/// The bar that chooses between things to do and notes.
const BAR_H: f32 = 42.0;
/// The lines stand in groups, each on a ground of its own.
const GROUP_X: f32 = 10.0;
const GROUP_R: f32 = 14.0;
/// Where the text in a group begins and, from the other side, ends.
const EDGE: f32 = 23.0;
const ICON_W: f32 = 26.0;
const LABEL_X: f32 = EDGE + ICON_W + 10.0;
const AGENT_H: f32 = 46.0;
const UPDATES_H: f32 = 50.0;
const PROFILE_H: f32 = 38.0;
const BACK_H: f32 = 34.0;
const NOTE_H: f32 = 40.0;
const BUTTON_W: f32 = 94.0;
const STYLES_H: f32 = 108.0;
const STYLES_ROW: usize = STYLES.len() / 2;
const HUE_H: f32 = 40.0;
const CHOICE_H: f32 = 40.0;
/// The buttons of a choice, all answers together.
const ANSWERS_W: f32 = 216.0;
/// The row with a small picture of each screen.
const SCREENS_H: f32 = 62.0;

const BLACK: u32 = 0xff00_0000;
const WHITE: u32 = 0xffff_ffff;
/// Apple's dark greys, from text down to surfaces.
/// The greys are see-through white, so they suit every ground.
const GREY: u32 = 0xb0a7_a7af;
/// For longer texts, which have to be easy to read.
const SOFT: u32 = 0xdcd8_d8dc;
const DIM: u32 = 0x4b48_484a;
const RAISED: u32 = 0x2f2c_2c2e;
const TILE: u32 = 0x1f1c_1c1e;
const CLAUDE: u32 = 0xffe5_8461;
/// Codex, which has no colour of its own.
const CODEX: u32 = 0xff9d_b2ff;
/// The same, dark enough for a white sign.
const CODEX_TILE: u32 = 0xff5b_74e6;
const ORANGE: u32 = 0xffff_9f0a;
const GREEN: u32 = 0xff30_d158;
const BLUE: u32 = 0xff40_a0ff;
const RED: u32 = 0xffff_453a;

const TAB_W: f32 = 33.0;
/// For apps without an icon.
const APP_COLORS: [u32; 6] = [BLUE, ORANGE, GREEN, 0xffbf_5af2, 0xffff_6482, 0xff64_d2ff];

fn feature_color(feature: Feature) -> u32 {
    match feature {
        Feature::Music => 0xffff_375f,
        Feature::Shelf | Feature::Levels => BLUE,
        Feature::Clipboard => ORANGE,
        Feature::Notes => 0xffff_cc00,
        Feature::Devices | Feature::Calls => GREEN,
        Feature::Assistants => CLAUDE,
        Feature::Shortcuts => CODEX_TILE,
        Feature::Privacy => 0xffbf_5af2,
        Feature::Notifications => RED,
    }
}

/// The colours that phones use for this.
fn sensor_color(sensor: Sensor) -> u32 {
    match sensor {
        Sensor::Microphone => ORANGE,
        Sensor::Camera => GREEN,
    }
}

fn alert_color(alert: &Alert) -> u32 {
    match (&alert.source, alert.tone) {
        (Source::Claude(e), Tone::Ask) if e.agent == Agent::Codex => CODEX,
        (Source::Claude(_), Tone::Ask) => CLAUDE,
        (Source::Privacy(sensor), _) => sensor_color(*sensor),
        (_, Tone::Ask) => ORANGE,
        (_, Tone::Good) => GREEN,
        (_, Tone::Info) => BLUE,
        (_, Tone::Bad) => RED,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    Regular,
    Bold,
}

/// Supplied by the platform: draws one line of text, shortened to fit `max_width` pixels.
pub trait Rasterize {
    fn line(&mut self, text: &str, px: f32, weight: Weight, max_width: f32) -> Mask;

    /// How wide a line of text is, in pixels.
    fn width(&mut self, text: &str, px: f32, weight: Weight) -> f32 {
        self.line(text, px, weight, f32::MAX).w as f32
    }
}

struct Line {
    text: String,
    px: f32,
    weight: Weight,
    max_width: f32,
    mask: Mask,
}

/// Remembers drawn lines so that animating does not draw them again.
pub struct Lines<R> {
    raster: R,
    cache: Vec<Line>,
}

impl<R: Rasterize> Lines<R> {
    pub fn new(raster: R) -> Self {
        Self {
            raster,
            cache: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.cache = Vec::new();
    }

    fn get(&mut self, text: &str, px: f32, weight: Weight, max_width: f32) -> &Mask {
        let same = |l: &Line| l.text == text && l.px == px && l.weight == weight && l.max_width == max_width;
        let index = self.cache.iter().position(same).unwrap_or_else(|| {
            if self.cache.len() == 32 {
                self.cache.remove(0);
            }
            let mask = self.raster.line(text, px, weight, max_width);
            self.cache.push(Line {
                text: text.into(),
                px,
                weight,
                max_width,
                mask,
            });
            self.cache.len() - 1
        });
        &self.cache[index].mask
    }

    /// Breaks text into at most `count` lines that fit `width`. The last one says
    /// so if there is more.
    fn wrap(&mut self, text: &str, px: f32, weight: Weight, width: f32, count: usize) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for line in text.trim_end().lines() {
            let mut rest = line.trim_end();
            loop {
                if out.len() == count {
                    out[count - 1] = MORE.into();
                    return out;
                }
                let end = self.fit(rest, px, weight, width);
                out.push(rest[..end].trim_end().into());
                rest = rest[end..].trim_start();
                if rest.is_empty() {
                    break;
                }
            }
        }
        if out.is_empty() {
            out.push(String::new());
        }
        out
    }

    /// How much of a line fits, in bytes: whole words if possible.
    fn fit(&mut self, s: &str, px: f32, weight: Weight, width: f32) -> usize {
        // No line has room for more letters than this, and measuring takes time.
        let ends: Vec<usize> = s
            .char_indices()
            .skip(1)
            .map(|c| c.0)
            .chain([s.len()])
            .take(120)
            .collect();
        let fits = |n: &usize| self.raster.width(&s[..*n], px, weight) <= width;
        let count = ends.partition_point(fits).max(1).min(ends.len());
        let end = ends.get(count - 1).copied().unwrap_or(0);
        if end == s.len() {
            return end;
        }
        match s[..end].rfind(' ') {
            // A long path or link is cut where the line ends.
            Some(at) if at > end / 2 => at + 1,
            _ => end,
        }
    }
}

const MORE: &str = "… there is more. Click here to read it all.";

/// Breaks the text of the card in front into lines, which decide its height.
pub fn lay_out<R: Rasterize>(state: &mut State, lines: &mut Lines<R>) {
    if state.page == Page::Notes && state.notes.field.lines.is_empty() {
        lay_out_field(&mut state.notes.field, lines, FIELD_W, FIELD_LINES);
    }
    if let Some(field) = state.unmeasured() {
        lay_out_field(field, lines, REPLY_W, REPLY_LINES);
    }
    if let Some((title, text, card, laid)) = state.unread_notice() {
        let (width, count) = if card {
            (READ_W, NOTICE_LINES)
        } else {
            (OPEN_W - PAD * 2.0, usize::MAX)
        };
        *laid = lay_out_notice(lines, &title, &text, width * 0.98, count);
    }
    let Some((text, part, out)) = state.unread() else {
        return;
    };
    // Measured large, so that rounding does not add up. A little room is left
    // because letters are spaced differently at every size.
    const K: f32 = 2.0;
    let width = (OPEN_W - PAD * 2.0) * 0.98 * K;
    *out = match part {
        Part::Question => lines.wrap(&text, QUESTION_PX * K, Weight::Bold, width, QUESTION_LINES),
        Part::Message => lines.wrap(&text, READ_PX * K, Weight::Regular, width, 400),
        Part::Command => {
            let width = (OPEN_W - PAD * 2.0 - 24.0) * 0.98 * K;
            lines.wrap(&text, TEXT_PX * K, Weight::Regular, width, TEXT_LINES)
        }
    };
}

/// Breaks a notification into lines: up to two for its title, then the text.
fn lay_out_notice<R: Rasterize>(
    lines: &mut Lines<R>,
    title: &str,
    text: &str,
    width: f32,
    count: usize,
) -> Laid {
    const K: f32 = 2.0;
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = lines.fit(&title, 14.0 * K, Weight::Bold, width * K);
    let (first, second) = title.split_at(end);
    // Whatever does not fit the second line is cut there.
    let mut all = vec![first.trim_end().to_string()];
    all.extend((!second.is_empty()).then(|| second.to_string()));
    let heads = all.len();
    if !text.trim().is_empty() {
        all.extend(lines.wrap(text.trim(), READ_PX * K, Weight::Regular, width * K, count));
    }
    Laid { heads, lines: all }
}

/// Breaks the text in the field into lines, and finds the place of the caret.
fn lay_out_field<R: Rasterize>(field: &mut Field, lines: &mut Lines<R>, width: f32, count: usize) {
    const K: f32 = 2.0;
    let mut out: Vec<String> = Vec::new();
    let mut caret = (0, 0.0);
    let mut start = 0;
    for line in field.text.split('\n') {
        let mut rest = line;
        loop {
            let end = lines.fit(rest, 13.0 * K, Weight::Regular, width * 0.97 * K);
            // The later line wins when the caret is between two.
            if let Some(at) = field.caret.checked_sub(start).filter(|at| *at <= end) {
                // Spaces at the end have no width of their own.
                let mut width = |s: &str| lines.raster.width(s, 13.0 * K, Weight::Regular) / K;
                let x = if at == 0 {
                    0.0
                } else {
                    width(&format!("{}|", &rest[..at])) - width("|")
                };
                caret = (out.len(), x);
            }
            out.push(rest[..end].into());
            (rest, start) = (&rest[end..], start + end);
            if rest.is_empty() {
                break;
            }
        }
        start += 1;
    }
    // The last lines up to the caret, if there are more than fit.
    let first = (caret.0 + 1).saturating_sub(count);
    let last = out.len().min(first + count);
    field.at = (caret.0 - first, caret.1);
    field.lines = out.drain(first..last).collect();
}

fn field_height(lines: usize) -> f32 {
    lines as f32 * TEXT_H + FIELD_PAD
}

/// The field of a card, with everything around it but its place.
fn reply_height(lines: usize) -> f32 {
    lines as f32 * TEXT_H + FIELD_PAD + 2.0
}

fn card_height(card: Card) -> f32 {
    ALERT_H
        + match card {
            Card::Plain => 0.0,
            Card::Text { heads, lines } => READ_H * (heads + lines.max(1) - 2) as f32,
            Card::Permit { lines, always, field } => {
                let rows = if always { 2.0 } else { 1.0 };
                text_box(lines) + rows * (GAP + BUTTON_H) + GAP + reply_height(field) + PAD - 4.0
            }
            Card::Next { lines, field } => {
                lines as f32 * READ_H + GAP + 4.0 + reply_height(field) + PAD - 4.0
            }
            Card::Question {
                lines,
                options,
                field,
                ..
            } => {
                let last = if has_footer(card) { GAP + BUTTON_H } else { 0.0 };
                let all = lines as f32 * QUESTION_H + GAP + options as f32 * OPTION_H;
                all + reply_height(field) + last + PAD - 4.0
            }
        }
}

/// The height of the tile that shows a command.
fn text_box(lines: usize) -> f32 {
    lines as f32 * TEXT_H + 16.0
}

fn has_footer(card: Card) -> bool {
    matches!(card, Card::Question { multi, back, .. } if multi || back)
}

/// The buttons of a card.
fn buttons(card: Card) -> Vec<(Rect, Action)> {
    let full = OPEN_W - PAD * 2.0;
    let half = (full - GAP) / 2.0;
    let mut out = Vec::new();
    match card {
        Card::Plain | Card::Text { .. } => {}
        Card::Next { lines, field } => {
            let y = ALERT_H + lines as f32 * READ_H + GAP + 4.0;
            out.extend(reply_buttons(y, field));
        }
        Card::Permit { lines, always, field } => {
            let y = ALERT_H + text_box(lines) + GAP;
            out.push((Rect::new(PAD, y, half, BUTTON_H), Action::Deny));
            out.push((Rect::new(PAD + half + GAP, y, half, BUTTON_H), Action::Allow));
            if always {
                out.push((Rect::new(PAD, y + BUTTON_H + GAP, full, BUTTON_H), Action::Always));
            }
            let rows = if always { 2.0 } else { 1.0 };
            out.extend(reply_buttons(y + rows * (BUTTON_H + GAP), field));
        }
        Card::Question {
            lines,
            options,
            multi,
            back,
            field,
        } => {
            let mut y = ALERT_H + lines as f32 * QUESTION_H + GAP;
            for i in 0..options {
                out.push((Rect::new(PAD, y, full, OPTION_H - 6.0), Action::Pick(i)));
                y += OPTION_H;
            }
            out.extend(reply_buttons(y, field));
            y += reply_height(field) + GAP;
            if back {
                out.push((Rect::new(PAD, y, half, BUTTON_H), Action::Back));
            }
            if multi {
                let (x, w) = if back {
                    (PAD + half + GAP, half)
                } else {
                    (PAD, full)
                };
                out.push((Rect::new(x, y, w, BUTTON_H), Action::Continue));
            }
        }
    }
    out
}

/// The field of a card, and in it the button that sends what is written.
fn reply_buttons(y: f32, lines: usize) -> [(Rect, Action); 2] {
    let r = Rect::new(PAD, y, OPEN_W - PAD * 2.0, reply_height(lines));
    let side = SEND_W + 6.0;
    let send = Rect::new(r.x + r.w - side - 2.0, y + r.h - side - 2.5, side, side);
    [(send, Action::Send), (r, Action::Reply)]
}

/// The button for the settings of a page.
fn page_settings(body: Body) -> Option<(Rect, Action)> {
    let list = List::of(body.page).filter(|_| body.list.is_none() && body.opened.is_none())?;
    let y = match body.page {
        // Beside the buttons of the player.
        Page::Home if body.track => 98.0,
        Page::Home => 17.0,
        _ => 2.0,
    };
    let r = Rect::new(OPEN_W - PAD - 22.0, y, 26.0, 26.0);
    Some((r, Action::List(Some(list))))
}

fn body_height(body: Body) -> f32 {
    TABS_H
        + match body.page {
            _ if body.list.is_some() => settings_rows(body).1 + 13.0,
            Page::Home => {
                if body.track {
                    PLAYER_H
                } else {
                    SILENCE_H
                }
            }
            Page::Call => CALL_H,
            Page::Settings if body.tab.is_none() => {
                let rows = TABS.len().div_ceil(TAB_COLUMNS) as f32;
                rows * (TAB_TILE_H + GAP) - GAP + 13.0
            }
            Page::Settings => settings_rows(body).1 + 13.0,
            Page::Notes => {
                let list = if body.items == 0 {
                    HINT_H
                } else {
                    body.items as f32 * ROW_H + 4.0
                };
                BAR_H + field_height(body.lines) + list + LIST_PAD
            }
            Page::Notices if let Some(opened) = body.opened => {
                notice_buttons(opened).y + BUTTON_H + PAD - 4.0
            }
            _ if body.items == 0 => EMPTY_H,
            Page::Notices => HEAD_H + body.items as f32 * NOTICE_H + LIST_PAD,
            Page::Shelf => body.items.div_ceil(SHELF_COLUMNS) as f32 * TILE_H + LIST_PAD,
            Page::Clipboard => HEAD_H + body.items as f32 * ROW_H + LIST_PAD,
        }
}

/// The buttons in a call, side by side.
fn call_buttons(talk: Talk) -> Vec<(Rect, Action)> {
    let all = [
        (true, Action::Mute),
        (talk.deafens, Action::Deafen),
        (talk.leaves, Action::Leave),
        (talk.asks, Action::ShowPeople),
    ];
    let all: Vec<Action> = all.into_iter().filter(|a| a.0).map(|a| a.1).collect();
    let w = (OPEN_W - PAD * 2.0 + GAP) / all.len() as f32;
    let place = |i: usize| Rect::new(PAD + w * i as f32, 78.0, w - GAP, BUTTON_H);
    all.into_iter().enumerate().map(|(i, a)| (place(i), a)).collect()
}

/// Where the buttons below a past notification are, all together.
fn notice_buttons((heads, lines): (usize, usize)) -> Rect {
    let gap = if lines == 0 { 0.0 } else { 4.0 };
    let y = HEAD_H + (heads + lines) as f32 * READ_H + gap + 12.0;
    Rect::new(PAD, y, OPEN_W - PAD * 2.0, BUTTON_H)
}

const NOTICE_ACTIONS: [(Action, &str); 3] = [
    (Action::NoticeOpen, "Open app"),
    (Action::NoticeCopy, "Copy"),
    (Action::NoticeRemove, "Delete"),
];

fn notice_button(i: usize, opened: (usize, usize)) -> Rect {
    let r = notice_buttons(opened);
    let w = (r.w - GAP * 2.0) / 3.0;
    Rect::new(r.x + (w + GAP) * i as f32, r.y, w, r.h)
}

/// The button that empties the list.
fn clear_button() -> Rect {
    Rect::new(OPEN_W - PAD - 58.0 - 32.0, 2.0, 62.0, 26.0)
}

pub fn size(shape: Shape) -> (f32, f32) {
    match shape {
        Shape::Rest => (60.0, 4.0),
        Shape::Grip => (56.0, 10.0),
        Shape::MusicChip => (56.0, CHIP_H),
        Shape::AlertChip => (34.0, CHIP_H),
        Shape::Notice => (100.0, CHIP_H),
        Shape::Level => (164.0, 26.0),
        Shape::Privacy { both } => (if both { 50.0 } else { 34.0 }, CHIP_H),
        Shape::Call { camera } => (if camera { 92.0 } else { 74.0 }, CHIP_H),
        Shape::Open { alert, body } => (
            OPEN_W,
            alert.map_or(0.0, card_height) + body.map_or(0.0, body_height),
        ),
    }
}

/// How far the drawing reaches past the island's own size: on each side, and below.
pub fn margin(shape: Shape) -> (f32, f32) {
    match shape {
        Shape::Open { .. } => (SHADOW + 4.0, SHADOW + 6.0),
        _ => (flare(size(shape).1), 0.0),
    }
}

fn flare(height: f32) -> f32 {
    (height * 0.3).min(12.0)
}

/// The left edge, middle, number of bars and height of the wave.
type Wave = (f32, f32, usize, f32);
const CHIP_WAVE: Wave = (33.0, CHIP_H / 2.0, 4, 11.0);
const PLAYER_WAVE: Wave = (OPEN_W - PAD - 22.4, 33.0, 6, 20.0);

/// Whether the shape has a wave that moves with the music.
pub fn has_wave(shape: Shape) -> bool {
    let home = |b: Body| b.page == Page::Home && b.track;
    match shape {
        Shape::MusicChip => true,
        Shape::Open { body, .. } => body.is_some_and(home),
        _ => false,
    }
}

/// Whether a pointer that is no longer on the island was left behind by it: the island
/// was at `before` when the pointer was last on it, and is at `now`. The way from one
/// to the other counts too, so that there is time to follow.
pub fn slipped(before: Option<Rect>, now: Rect, (x, y): (f32, f32)) -> bool {
    before.is_some_and(|before| before != now && before.join(now).contains(x, y))
}

/// The clickable parts, relative to the island's top left corner. Earlier ones win.
pub fn targets(shape: Shape) -> Vec<(Rect, Action)> {
    let Shape::Open { alert, body } = shape else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut top = 0.0;
    if let Some(card) = alert {
        out.push((Rect::new(OPEN_W - 48.0, 14.0, 44.0, 44.0), Action::DismissAlert));
        out.extend(buttons(card));
        // The text belongs to it too, because clicking it shows the rest.
        let text = match card {
            Card::Permit { lines, .. } => text_box(lines),
            Card::Next { lines, .. } => lines as f32 * READ_H,
            Card::Text { .. } => card_height(card) - ALERT_H,
            _ => 0.0,
        };
        out.push((Rect::new(0.0, 0.0, OPEN_W, ALERT_H + text), Action::OpenAlert));
        top = card_height(card);
    }
    let Some(body) = body else { return out };
    for (i, page) in State::pages(body.features, body.call.is_some()).enumerate() {
        out.push((
            Rect::new(12.0 + TAB_W * i as f32, top + 6.0, TAB_W, 34.0),
            Action::Show(page),
        ));
    }
    top += TABS_H;
    if let Some((r, action)) = page_settings(body) {
        out.push((Rect { y: r.y + top, ..r }, action));
    }
    match body.page {
        _ if body.list.is_some() => row_targets(body, top, &mut out),
        Page::Home => {
            if body.track {
                for (action, x) in MEDIA {
                    out.push((Rect::new(x - 28.0, top + 88.0, 56.0, 46.0), action));
                }
            }
        }
        Page::Call => {
            for (r, action) in body.call.map(call_buttons).unwrap_or_default() {
                out.push((Rect { y: r.y + top, ..r }, action));
            }
        }
        Page::Settings => {
            if body.tab.is_none() {
                for (i, (tab, ..)) in TABS.into_iter().enumerate() {
                    let r = tab_tile(i);
                    out.push((Rect { y: r.y + top, ..r }, Action::Tab(Some(tab))));
                }
            }
            row_targets(body, top, &mut out);
        }
        Page::Shelf => {
            for i in 0..body.items {
                let (x, y) = tile(i);
                out.push((
                    Rect::new(x + TILE_W - 26.0, top + y, 26.0, 26.0),
                    Action::ShelfRemove(i),
                ));
                out.push((Rect::new(x, top + y, TILE_W, TILE_H), Action::ShelfOpen(i)));
            }
        }
        Page::Notices if let Some(opened) = body.opened => {
            out.push((Rect::new(GROUP_X, top, 200.0, HEAD_H - 4.0), Action::NoticeBack));
            for (i, (action, _)) in NOTICE_ACTIONS.into_iter().enumerate() {
                let r = notice_button(i, opened);
                out.push((Rect { y: r.y + top, ..r }, action));
            }
        }
        Page::Notices => {
            if body.items > 0 {
                let r = clear_button();
                out.push((Rect { y: r.y + top, ..r }, Action::ForgetNotices));
            }
            for i in 0..body.items {
                let y = top + HEAD_H + NOTICE_H * i as f32;
                out.push((Rect::new(10.0, y, OPEN_W - 20.0, NOTICE_H), Action::Notice(i)));
            }
        }
        Page::Clipboard => {
            if body.items > 0 {
                let r = clear_button();
                out.push((Rect { y: r.y + top, ..r }, Action::ForgetClips));
            }
            for i in 0..body.items {
                let y = top + HEAD_H + ROW_H * i as f32;
                let row = Rect::new(10.0, y, OPEN_W - 20.0, ROW_H);
                out.push((row, Action::ClipCopy(i)));
            }
        }
        Page::Notes => {
            for plain in [false, true] {
                let r = note_tab(plain);
                out.push((Rect { y: r.y + top, ..r }, Action::PlainNotes(plain)));
            }
            top += BAR_H;
            let height = field_height(body.lines);
            out.push((
                Rect::new(GROUP_X, top, OPEN_W - GROUP_X * 2.0, height),
                Action::Write,
            ));
            top += height + 4.0;
            for i in 0..body.items {
                let y = top + ROW_H * i as f32;
                out.push((Rect::new(OPEN_W - 42.0, y, 32.0, ROW_H), Action::NoteRemove(i)));
                out.push((Rect::new(10.0, y, OPEN_W - 20.0, ROW_H), Action::NoteOpen(i)));
            }
        }
    }
    out
}

/// The clickable parts in the lines of the settings.
fn row_targets(body: Body, top: f32, out: &mut Vec<(Rect, Action)>) {
    for (row, y) in settings_rows(body).0 {
        let mut add = |r: Rect, action| {
            let y = r.y + top + y;
            out.push((Rect { y, ..r }, action));
        };
        match row {
            Row::Styles => {
                for (i, style) in STYLES.into_iter().enumerate() {
                    let (x, y) = swatch(i);
                    add(Rect::new(x - 20.0, y - 17.0, 40.0, 34.0), Action::Style(style));
                }
            }
            Row::Hue => {
                let w = (OPEN_W - EDGE * 2.0) / HUES as f32;
                for i in 0..HUES {
                    // At the ends there is no need to be exact.
                    let (from, to) = (
                        if i == 0 { -8.0 } else { 0.0 },
                        if i == HUES - 1 { 8.0 } else { 0.0 },
                    );
                    let x = EDGE + w * i as f32;
                    add(Rect::new(x + from, 0.0, w - from + to, HUE_H), Action::Hue(i));
                }
            }
            Row::Choice(choice) => {
                let of = choice.answers().len();
                (0..of).for_each(|i| add(answer(i, of), Action::Choose(choice, i)));
            }
            Row::Screens => {
                (0..body.screens).for_each(|i| add(screen(i, body.screens), Action::Screen(i)));
            }
            Row::Agent(agent) => add(line(AGENT_H), Action::Assistant(Some(agent))),
            Row::Back(_) => add(line(BACK_H), Action::Assistant(None)),
            Row::Profile(i) => {
                if body.added >> i & 1 == 1 {
                    add(
                        Rect::new(OPEN_W - EDGE - 18.0, 3.0, 28.0, PROFILE_H - 6.0),
                        Action::ForgetProfile(i),
                    );
                }
                add(line(PROFILE_H), Action::Connect(i));
            }
            Row::Find => add(line(PROFILE_H), Action::FindProfile),
            Row::Updates => add(row_button(), Action::CheckUpdate),
            Row::Startup => add(line(AGENT_H), Action::Startup),
            Row::Switch(choice) => add(line(CHOICE_H), Action::Switch(choice)),
            Row::Feature(feature) => add(line(ROW_H), Action::Feature(feature)),
            Row::BackTo(_) => add(line(BACK_H), Action::Tab(None)),
            Row::BackFrom(_) => add(line(BACK_H), Action::List(None)),
            Row::App(i) => add(line(PROFILE_H), Action::App(i)),
            Row::Note(_) | Row::ListNote(_) | Row::Gap => {}
        }
    }
}

fn note_tab(plain: bool) -> Rect {
    let w = (OPEN_W - GROUP_X * 2.0) / 2.0;
    Rect::new(GROUP_X + if plain { w } else { 0.0 }, 0.0, w, 30.0)
}

/// The middle of a style's swatch.
fn swatch(i: usize) -> (f32, f32) {
    let step = (OPEN_W - EDGE * 2.0 - 24.0) / (STYLES_ROW - 1) as f32;
    let (row, column) = (i / STYLES_ROW, i % STYLES_ROW);
    (EDGE + 12.0 + step * column as f32, 46.0 + 38.0 * row as f32)
}

/// The parts of the settings, with the colours of their signs.
const TABS: [(Tab, &str, u32); 6] = [
    (Tab::Look, "Look", 0xffbf_5af2),
    (Tab::Place, "Place", BLUE),
    (Tab::Features, "Features", ORANGE),
    (Tab::Claude, "Claude", CLAUDE),
    (Tab::General, "General", 0xff8e_8e93),
    (Tab::Updates, "Updates", GREEN),
];
const TAB_COLUMNS: usize = 3;
const TAB_TILE_H: f32 = 86.0;

/// A line of the settings.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Styles,
    Choice(Choice),
    Screens,
    /// Leads to the profiles of an assistant.
    Agent(Agent),
    /// Leads back from them.
    Back(Agent),
    /// Whether this one of the visible profiles is connected.
    Profile(usize),
    /// Leads to a file that is not in the list.
    Find,
    /// The version, with a button to look for a newer one.
    Updates,
    /// Whether the island starts with Windows.
    Startup,
    /// Whether to do something.
    Switch(Choice),
    /// The person's own colour.
    Hue,
    /// Whether this feature is on.
    Feature(Feature),
    Note(Agent),
    /// Leads back from one part of the settings to all of them.
    BackTo(Tab),
    /// Leads back to the page that the settings belong to.
    BackFrom(List),
    App(usize),
    ListNote(List),
    /// Between two groups.
    Gap,
}

impl Row {
    fn height(self) -> f32 {
        match self {
            Row::Styles => STYLES_H,
            Row::Choice(_) | Row::Switch(_) => CHOICE_H,
            Row::Hue => HUE_H,
            Row::Screens => SCREENS_H,
            Row::Agent(_) | Row::Startup => AGENT_H,
            Row::Feature(_) => ROW_H,
            Row::Back(_) | Row::BackTo(_) | Row::BackFrom(_) => BACK_H,
            Row::Profile(_) | Row::Find | Row::App(_) => PROFILE_H,
            Row::Updates => UPDATES_H,
            Row::Note(_) | Row::ListNote(_) => NOTE_H,
            Row::Gap => GAP,
        }
    }

    /// Whether it stands on the ground of a group.
    fn grouped(self) -> bool {
        !matches!(
            self,
            Row::Back(_) | Row::BackTo(_) | Row::BackFrom(_) | Row::Note(_) | Row::ListNote(_) | Row::Gap
        )
    }

    /// Where the text begins, and with it the line that separates it from the row above.
    fn indent(self) -> f32 {
        match self {
            Row::Agent(_) | Row::Updates | Row::Startup | Row::Feature(_) => LABEL_X,
            Row::Profile(_) | Row::Find | Row::App(_) => PROFILE_X,
            _ => EDGE,
        }
    }
}

/// The lines below the bar, each with its top, and the height of all.
fn settings_rows(body: Body) -> (Vec<(Row, f32)>, f32) {
    let mut rows = match (body.tab, body.assistant) {
        _ if let Some(list) = body.list => {
            let mut rows = vec![Row::BackFrom(list)];
            match list {
                List::Music => rows.push(Row::Choice(Choice::Music)),
                List::Clips => rows.push(Row::Switch(Choice::Clips)),
                List::Apps => {
                    rows.push(Row::Switch(Choice::Text));
                    rows.push(Row::Switch(Choice::Notices));
                    rows.push(Row::Gap);
                    rows.extend((0..body.items).map(Row::App));
                }
            }
            rows.push(Row::ListNote(list));
            rows
        }
        (None, _) => Vec::new(),
        (Some(Tab::Look), _) => vec![
            Row::Styles,
            Row::Gap,
            Row::Choice(Choice::Size),
            Row::Choice(Choice::Shape),
        ],
        (Some(Tab::Place), _) if body.screens > 0 => vec![Row::Choice(Choice::Place), Row::Screens],
        (Some(Tab::Place), _) => vec![Row::Choice(Choice::Place)],
        (Some(Tab::Claude), None) => vec![
            Row::Agent(Agent::Claude),
            Row::Agent(Agent::Codex),
            Row::Gap,
            Row::Choice(Choice::Alerts),
            Row::Switch(Choice::Replies),
        ],
        (Some(Tab::Claude), Some(agent)) => {
            let mut rows = vec![Row::Back(agent)];
            rows.extend((0..body.items).map(Row::Profile));
            rows.extend([Row::Find, Row::Note(agent)]);
            rows
        }
        (Some(Tab::Features), _) => FEATURES.map(Row::Feature).to_vec(),
        (Some(Tab::General), _) => vec![Row::Startup, Row::Choice(Choice::Opens)],
        (Some(Tab::Updates), _) => vec![Row::Updates],
    };
    if body.tab == Some(Tab::Look) && body.own && body.list.is_none() {
        rows.splice(1..1, [Row::Hue, Row::Choice(Choice::Finish)]);
    }
    // The profiles of an assistant lead back to the part they belong to.
    if let (Some(tab), None, None) = (body.tab, body.assistant, body.list) {
        rows.insert(0, Row::BackTo(tab));
    }
    let mut y = 0.0;
    let placed = rows.into_iter().map(|row| {
        let top = y;
        y += row.height();
        (row, top)
    });
    (placed.collect(), y)
}

const PROFILE_X: f32 = EDGE + 28.0;

/// All of a line that is one large button.
fn line(height: f32) -> Rect {
    Rect::new(GROUP_X, 0.0, OPEN_W - GROUP_X * 2.0, height)
}

/// The button for one part of the settings.
fn tab_tile(i: usize) -> Rect {
    let w = (OPEN_W - GROUP_X * 2.0 + GAP) / TAB_COLUMNS as f32;
    let (row, column) = (i / TAB_COLUMNS, i % TAB_COLUMNS);
    let (x, y) = (w * column as f32, (TAB_TILE_H + GAP) * row as f32);
    Rect::new(GROUP_X + x, y, w - GAP, TAB_TILE_H)
}

/// The button for one answer, within its line.
fn answer(i: usize, of: usize) -> Rect {
    let w = ANSWERS_W / of as f32;
    let x = OPEN_W - EDGE + 7.0 - ANSWERS_W + w * i as f32;
    Rect::new(x, 6.0, w, 28.0)
}

fn row_button() -> Rect {
    Rect::new(OPEN_W - EDGE + 5.0 - BUTTON_W, 10.0, BUTTON_W, 30.0)
}

/// The place of one screen's picture, within its line.
fn screen(i: usize, of: usize) -> Rect {
    let w = ANSWERS_W / SCREEN_COUNT as f32;
    let x = OPEN_W - EDGE + 7.0 - w * (of - i) as f32;
    Rect::new(x, 4.0, w, SCREENS_H - 8.0)
}

/// The top left corner of a shelf tile, below the tabs.
fn tile(i: usize) -> (f32, f32) {
    let (row, column) = (i / SHELF_COLUMNS, i % SHELF_COLUMNS);
    (TILES_X + TILE_W * column as f32, TILE_H * row as f32)
}

const MEDIA: [(Action, f32); 3] = [
    (Action::Previous, OPEN_W / 2.0 - 68.0),
    (Action::PlayPause, OPEN_W / 2.0),
    (Action::Next, OPEN_W / 2.0 + 68.0),
];

/// Where the cover is, with its corner radius. The rectangle is relative to the
/// middle of the island's top edge, so it can travel from one shape to another.
pub type ArtSpot = (Rect, f32);

pub fn art_spot(shape: Shape) -> Option<ArtSpot> {
    let half = size(shape).0 / 2.0;
    match shape {
        Shape::MusicChip => Some((Rect::new(6.0 - half, 4.0, 14.0, 14.0), 4.0)),
        Shape::Open {
            alert,
            body: Some(body),
        } if body.page == Page::Home && body.track => {
            let top = TABS_H + alert.map_or(0.0, card_height);
            Some((Rect::new(PAD - half, top + 6.0, 54.0, 54.0), 11.0))
        }
        _ => None,
    }
}

/// The change from one shape to the next.
pub struct Transition {
    /// What was on screen when it began.
    pub old: Image,
    /// Between two open shapes the content just crosses over. Otherwise it melts:
    /// the old blurs away while the new comes into focus.
    pub melt: bool,
    /// The island is getting bigger.
    pub grows: bool,
    /// From 0 to 1.
    pub progress: f32,
    /// Where the new content is drawn first. Kept, because frames come quickly.
    layer: Image,
    /// Where the cover travels from.
    pub art: Option<ArtSpot>,
}

impl Transition {
    /// Starts from the pixels on screen. The cover is taken out of them, because
    /// it travels to its new place by itself.
    pub fn new(mut old: Image, from: Shape, to: Shape, art: Option<ArtSpot>, top: f32, scale: f32) -> Self {
        let art = art.filter(|_| art_spot(to).is_some());
        if let Some((spot, _)) = art {
            let (w, h) = (old.w, old.h);
            let r = Rect {
                x: spot.x + w as f32 / scale / 2.0,
                y: spot.y + top,
                ..spot
            }
            .scaled(scale);
            let part = |from: f32, length: f32, end: usize| {
                let clamp = |v: f32| (v.max(0.0) as usize).min(end);
                clamp(from.floor() - 1.0)..clamp((from + length).ceil() + 1.0)
            };
            for y in part(r.y, r.h, h) {
                old.px[y * w..][part(r.x, r.w, w)].fill(0);
            }
        }
        let is_open = |s| matches!(s, Shape::Open { .. });
        let melt = !(is_open(from) && is_open(to));
        Self {
            old,
            melt,
            grows: size(to).1 + size(to).0 > size(from).1 + size(from).0,
            progress: 0.0,
            layer: Image::default(),
            art,
        }
    }
}

/// The part of the screen a backdrop covers, from the middle of its top edge.
/// The largest island fits inside.
pub const BACKDROP: (f32, f32) = (400.0, 510.0);

/// How one frame should look.
pub struct Frame {
    pub shape: Shape,
    /// Current size in logical units, which differs from the shape's own size
    /// during a transition.
    pub size: (f32, f32),
    pub scale: f32,
    pub now: u64,
    /// What the pointer is on, and how far its highlight has faded in.
    pub pointer: Option<Action>,
    pub glow: f32,
    /// What is held down, and how far it has sunk in.
    pub pressed: Option<Action>,
    pub sink: f32,
    /// The position of the tab highlight, counted in tabs.
    pub tab: f32,
    /// How far the cover has travelled, following the same spring as the size.
    pub travel: f32,
    /// Whether the wave moves.
    pub lively: bool,
    /// The only part that changed since the last frame, relative to the island's top
    /// left corner. The canvas must still hold that frame.
    pub only: Option<Rect>,
}

/// The part of the island that changes while `action` lights up or is pressed.
pub fn reach(shape: Shape, action: Action) -> Option<Rect> {
    let action = match action {
        // Its whole tile lights up.
        Action::ShelfRemove(i) => Action::ShelfOpen(i),
        other => other,
    };
    targets(shape).into_iter().find(|t| t.1 == action).map(|t| t.0)
}

/// Where the tab marker slides.
pub fn tab_bar(shape: Shape) -> Option<Rect> {
    let Shape::Open { alert, body: Some(_) } = shape else {
        return None;
    };
    let top = alert.map_or(0.0, card_height);
    Some(Rect::new(0.0, top, OPEN_W, TABS_H))
}

/// Where the wave moves.
pub fn wave_spot(shape: Shape) -> Option<Rect> {
    if !has_wave(shape) {
        return None;
    }
    let (x, middle, bars, height) = if shape == Shape::MusicChip {
        CHIP_WAVE
    } else {
        PLAYER_WAVE
    };
    let top = tab_bar(shape).map_or(0.0, |r| r.y + r.h);
    let y = top + middle - height / 2.0;
    Some(Rect::new(x, y, 4.0 * bars as f32, height))
}

/// Draws the island centred at the top of the canvas. Returns where the cover is.
pub fn draw<R: Rasterize>(
    state: &State,
    f: &Frame,
    transition: Option<&mut Transition>,
    lines: &mut Lines<R>,
    canvas: &mut Canvas,
) -> Option<ArtSpot> {
    let top = state.look.top();
    if let Some(r) = f.only {
        let left = canvas.w as f32 / f.scale / 2.0 - size(f.shape).0 / 2.0;
        let r = Rect::new(r.x + left - 1.0, r.y + top - 1.0, r.w + 2.0, r.h + 2.0);
        canvas.limit(r.scaled(f.scale));
    }
    canvas.clear();
    let mut spot = art_spot(f.shape);
    let middle = canvas.w as f32 / f.scale / 2.0;
    if let Some(t) = transition {
        let p = t.progress;
        // The new content has not begun to show yet.
        let hidden = t.melt && p <= 0.12;
        let mut layer = std::mem::take(&mut t.layer);
        (layer.w, layer.h) = (canvas.w, canvas.h);
        layer.px.clear();
        layer.px.resize(canvas.w * canvas.h, 0);
        let mut on_layer = Canvas::new(canvas.w, canvas.h, &mut layer.px);
        if !hidden {
            content(state, f, lines, &mut on_layer, middle, None);
        }
        if t.melt {
            if p < 0.45 {
                t.old.blur((f.scale * 0.9).round() as usize);
            }
            let blur = if hidden {
                0.0
            } else {
                (1.0 - smooth(p / 0.75)) * 7.0 * f.scale
            };
            layer.blur(blur as usize);
            let (from, to) = if t.grows { (0.9, 1.12) } else { (1.08, 0.88) };
            canvas.add_layer(&t.old, 1.0 + (to - 1.0) * smooth(p / 0.5), 1.0 - smooth(p / 0.4));
            canvas.add_layer(&layer, from + (1.0 - from) * smooth(p), smooth((p - 0.12) / 0.6));
        } else {
            let share = smooth(p / 0.6);
            canvas.add_layer(&t.old, 1.0, 1.0 - share);
            canvas.add_layer(&layer, 1.0, share);
        }
        t.layer = layer;
        let mut alpha = 1.0;
        if let (Some(to), Some(from)) = (spot, t.art) {
            spot = Some((from.0.toward(to.0, f.travel), from.1 + (to.1 - from.1) * f.travel));
        } else {
            alpha = smooth((p - 0.12) / 0.6);
        }
        if let Some(spot) = spot {
            draw_art(state, canvas, f.scale, middle, spot, alpha);
        }
    } else {
        content(state, f, lines, canvas, middle, spot);
    }

    let (w, h) = (f.size.0 * f.scale, f.size.1 * f.scale);
    let panel = Panel {
        floating: state.look.floating(),
        body: Rect::new((canvas.w as f32 - w) / 2.0, top * f.scale, w, h),
        radius: (f.size.1 * 0.5).min(30.0) * f.scale,
        flare: if state.look.floating() {
            0.0
        } else {
            flare(f.size.1) * f.scale
        },
    };
    let look = &state.look;
    let behind = Rect::new(middle - BACKDROP.0 / 2.0, 0.0, BACKDROP.0, BACKDROP.1).scaled(f.scale);
    let ground = Ground {
        top: look.colors().0,
        bottom: look.colors().1,
        image: state.backdrop.as_deref().map(|i| (i, behind)),
    };
    let lift = smooth((f.size.1 - 34.0) / 36.0);
    // Glass has a bright rim at every size.
    let line = if look.is_glass() { 0.24 } else { 0.13 * lift };
    canvas.cut(panel, &ground, f.scale, lift, line);
    spot
}

fn draw_art(state: &State, canvas: &mut Canvas, scale: f32, middle: f32, spot: ArtSpot, alpha: f32) {
    let (rect, radius) = (
        Rect {
            x: spot.0.x + middle,
            y: spot.0.y + state.look.top(),
            ..spot.0
        }
        .scaled(scale),
        spot.1 * scale,
    );
    canvas.fill(rect, radius, TILE, alpha);
    if let Some(art) = &state.art {
        return canvas.image(art, rect, radius, alpha);
    }
    // Without a cover, a sign for what it is.
    let u = rect.w / 20.0;
    let at = |x: f32, y: f32| (rect.x + x * u, rect.y + y * u);
    let part = |x, y, w, h| {
        let (x, y) = at(x, y);
        Rect::new(x, y, w * u, h * u)
    };
    match state.track.as_ref().map(|t| t.media) {
        Some(Media::Song) => {}
        Some(Media::Video) => {
            // A camera.
            canvas.fill(part(3.8, 6.4, 8.4, 7.2), 1.9 * u, GREY, alpha);
            let lens = [at(13.6, 9.6), at(16.0, 7.8), at(16.0, 12.2), at(13.6, 10.4)];
            return canvas.polygon(&lens, 0.5 * u, GREY, alpha);
        }
        _ => {
            canvas.outline(part(4.0, 4.0, 12.0, 12.0), 6.0 * u, 1.2 * u, GREY, alpha);
            let play = [at(8.7, 7.8), at(12.4, 10.0), at(8.7, 12.2)];
            return canvas.polygon(&play, 0.5 * u, GREY, alpha);
        }
    }
    canvas.line(at(8.5, 13.5), at(8.5, 6.2), 1.3 * u, GREY, alpha);
    canvas.line(at(8.5, 6.2), at(13.0, 5.4), 1.8 * u, GREY, alpha);
    canvas.line(at(13.0, 5.4), at(13.0, 12.5), 1.3 * u, GREY, alpha);
    canvas.line(at(7.2, 13.7), at(7.4, 13.7), 3.2 * u, GREY, alpha);
    canvas.line(at(11.7, 12.7), at(11.9, 12.7), 3.2 * u, GREY, alpha);
}

fn content<R: Rasterize>(
    state: &State,
    f: &Frame,
    lines: &mut Lines<R>,
    canvas: &mut Canvas,
    middle: f32,
    art: Option<ArtSpot>,
) {
    if let Some(spot) = art {
        draw_art(state, canvas, f.scale, middle, spot, 1.0);
    }
    // Content keeps its final layout and the panel uncovers it.
    let mut p = Pen {
        x: middle - size(f.shape).0 / 2.0,
        y: state.look.top(),
        frame: f,
        state,
        lines,
        canvas,
    };
    match f.shape {
        Shape::Rest => {}
        Shape::Grip => p.fill(18.0, 4.0, 20.0, 2.0, 1.0, GREY),
        Shape::MusicChip => p.music_chip(),
        Shape::AlertChip => p.alert_chip(),
        Shape::Notice => p.notice(),
        Shape::Level => p.level(),
        Shape::Privacy { .. } => p.privacy(),
        Shape::Call { camera } => p.call_chip(camera),
        Shape::Open { alert, body } => {
            if let Some(card) = alert {
                p.alert(body.is_some());
                p.card(card);
                p.y += card_height(card);
            }
            if let Some(body) = body {
                p.tabs(body);
                p.y += TABS_H;
                p.page_settings(body);
                match body.page {
                    _ if body.list.is_some() => p.settings_lines(body),
                    Page::Home => p.home(body),
                    Page::Call => p.call(body),
                    Page::Shelf => p.shelf(body.items),
                    Page::Clipboard => p.clipboard(body.items),
                    Page::Notes => p.notes(body),
                    Page::Notices => p.notices(body),
                    Page::Settings => p.settings(body),
                }
            }
        }
    }
}

struct Pen<'a, 'b, R> {
    x: f32,
    y: f32,
    frame: &'a Frame,
    state: &'a State,
    lines: &'a mut Lines<R>,
    canvas: &'a mut Canvas<'b>,
}

type Point = (f32, f32);

impl<R: Rasterize> Pen<'_, '_, R> {
    fn at(&self, p: Point) -> Point {
        (
            (self.x + p.0) * self.frame.scale,
            (self.y + p.1) * self.frame.scale,
        )
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.x + x, self.y + y, w, h).scaled(self.frame.scale)
    }

    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        self.tint(x, y, w, h, radius, color, 1.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn tint(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32, alpha: f32) {
        let r = self.rect(x, y, w, h);
        self.canvas.fill(r, radius * self.frame.scale, color, alpha);
    }

    fn circle(&mut self, x: f32, y: f32, radius: f32, color: u32, alpha: f32) {
        self.tint(
            x - radius,
            y - radius,
            radius * 2.0,
            radius * 2.0,
            radius,
            color,
            alpha,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, width: f32, color: u32) {
        let (r, s) = (self.rect(x, y, w, h), self.frame.scale);
        self.canvas.outline(r, radius * s, width * s, color, 1.0);
    }

    fn line(&mut self, a: Point, b: Point, width: f32, color: u32) {
        let (a, b) = (self.at(a), self.at(b));
        self.canvas.line(a, b, width * self.frame.scale, color, 1.0);
    }

    fn polygon(&mut self, points: &[Point], round: f32, color: u32) {
        let points: Vec<_> = points.iter().map(|p| self.at(*p)).collect();
        self.canvas.polygon(&points, round * self.frame.scale, color, 1.0);
    }

    /// Text centred vertically on `middle`, starting at `x`.
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, s: &str, x: f32, middle: f32, px: f32, weight: Weight, color: u32, max: f32) {
        self.aligned(s, x, middle, px, weight, color, max, 0.0);
    }

    /// `align` is the share of the text's width that lies left of `x`.
    #[allow(clippy::too_many_arguments)]
    fn aligned(
        &mut self,
        s: &str,
        x: f32,
        middle: f32,
        px: f32,
        weight: Weight,
        color: u32,
        max: f32,
        align: f32,
    ) {
        let scale = self.frame.scale;
        let (x, y) = self.at((x, middle));
        let mask = self.lines.get(s, px * scale, weight, (max * scale).floor());
        self.canvas.mask(
            mask,
            x - mask.w as f32 * align,
            y - mask.h as f32 / 2.0,
            color,
            1.0,
        );
    }

    /// How strongly the pointer lights this part up, 0 to 1.
    fn glow(&self, action: Action) -> f32 {
        if self.frame.pointer == Some(action) {
            self.frame.glow
        } else {
            0.0
        }
    }

    /// How large to draw a part while it is held down.
    fn press(&self, action: Action) -> f32 {
        if self.frame.pressed == Some(action) {
            1.0 - 0.12 * self.frame.sink
        } else {
            1.0
        }
    }

    /// A colour part of the way to white.
    fn lit(&self, color: u32, action: Action) -> u32 {
        let t = self.glow(action);
        let mix = |s: u32| {
            let c = ((color >> s) & 255) as f32;
            ((c + (255.0 - c) * t) as u32) << s
        };
        // Lit up, see-through greys become more solid too.
        let a = (color >> 24) as f32;
        ((a + (255.0 - a) * t) as u32) << 24 | mix(16) | mix(8) | mix(0)
    }

    // Icons. Each is drawn around its centre, `u` being its size against a 16 unit grid.

    fn spark(&mut self, x: f32, y: f32, u: f32, color: u32) {
        for i in 0..4 {
            let (sin, cos) = (std::f32::consts::FRAC_PI_4 * i as f32 + 0.2).sin_cos();
            let r = u * if i % 2 == 0 { 6.6 } else { 5.6 };
            self.line(
                (x - cos * r, y - sin * r),
                (x + cos * r, y + sin * r),
                1.9 * u,
                color,
            );
        }
    }

    fn cross(&mut self, x: f32, y: f32, r: f32, width: f32, color: u32) {
        self.line((x - r, y - r), (x + r, y + r), width, color);
        self.line((x + r, y - r), (x - r, y + r), width, color);
    }

    fn battery(&mut self, x: f32, y: f32, percent: u8, plugged: bool) {
        let color = match percent {
            _ if plugged => GREEN,
            0..=20 => RED,
            _ => WHITE,
        };
        self.outline(x - 11.0, y - 5.5, 21.0, 11.0, 3.4, 1.0, 0xff6e_6e73);
        self.fill(x + 11.0, y - 2.0, 1.4, 4.0, 0.7, 0xff6e_6e73);
        let level = 17.0 * f32::from(percent.min(100)) / 100.0;
        self.fill(x - 9.0, y - 3.5, level.max(2.0), 7.0, 1.8, color);
    }

    fn bluetooth(&mut self, x: f32, y: f32, u: f32, color: u32) {
        let w = 1.5 * u;
        self.line((x, y - 6.0 * u), (x, y + 6.0 * u), w, color);
        for s in [-1.0, 1.0] {
            self.line((x, y + 6.0 * s * u), (x + 3.4 * u, y + 2.9 * s * u), w, color);
            self.line(
                (x + 3.4 * u, y + 2.9 * s * u),
                (x - 3.4 * u, y - 2.9 * s * u),
                w,
                color,
            );
        }
    }

    fn tray(&mut self, x: f32, y: f32, u: f32, color: u32) {
        let w = 1.5 * u;
        let path = [(-6.2, 0.6), (-6.2, 5.4), (6.2, 5.4), (6.2, 0.6)];
        for pair in path.windows(2) {
            let place = |p: (f32, f32)| (x + p.0 * u, y + p.1 * u);
            self.line(place(pair[0]), place(pair[1]), w, color);
        }
        self.line((x, y - 6.0 * u), (x, y + 1.4 * u), w, color);
        self.line((x - 2.8 * u, y - 1.2 * u), (x, y + 1.6 * u), w, color);
        self.line((x + 2.8 * u, y - 1.2 * u), (x, y + 1.6 * u), w, color);
    }

    fn folder(&mut self, x: f32, y: f32, u: f32, color: u32) {
        let (left, right, top, bottom) = (x - 6.6 * u, x + 6.6 * u, y - 5.2 * u, y + 5.2 * u);
        let (w, c) = (1.5 * u, 1.8 * u);
        // Its front begins lower than its tab.
        let front = top + 2.2 * u;
        let path = [
            (left, bottom - c),
            (left, top + c),
            (left + 0.5 * u, top + 0.5 * u),
            (left + c, top),
            (x - 2.2 * u, top),
            (x - 0.2 * u, front),
            (right - c, front),
            (right - 0.5 * u, front + 0.5 * u),
            (right, front + c),
            (right, bottom - c),
            (right - 0.5 * u, bottom - 0.5 * u),
            (right - c, bottom),
            (left + c, bottom),
            (left + 0.5 * u, bottom - 0.5 * u),
            (left, bottom - c),
        ];
        for pair in path.windows(2) {
            self.line(pair[0], pair[1], w, color);
        }
    }

    /// A clipboard with a sheet in front of it.
    fn clipboard_icon(&mut self, x: f32, y: f32, u: f32, color: u32) {
        let w = 1.35 * u;
        let at = |p: (f32, f32)| (x + p.0 * u, y + p.1 * u);
        self.outline(x - 3.6 * u, y - 7.5 * u, 5.6 * u, 2.7 * u, 1.2 * u, w, color);
        let board = [
            (-3.6, -6.2),
            (-5.2, -6.2),
            (-6.0, -5.4),
            (-6.0, 6.0),
            (-5.2, 6.8),
            (-2.6, 6.8),
        ];
        let corner = [(2.0, -6.2), (3.6, -6.2), (4.4, -5.4), (4.4, -4.4)];
        for path in [&board[..], &corner] {
            for pair in path.windows(2) {
                self.line(at(pair[0]), at(pair[1]), w, color);
            }
        }
        self.outline(x - 1.0 * u, y - 2.9 * u, 7.6 * u, 10.3 * u, 1.5 * u, w, color);
    }

    fn sliders(&mut self, x: f32, y: f32, u: f32, color: u32) {
        for (dy, knob) in [(-3.6, 2.6), (3.6, -2.6)] {
            let (y, w) = (y + dy * u, 1.5 * u);
            // The line stops short of the knob on both sides.
            self.line((x - 6.4 * u, y), (x + (knob - 3.4) * u, y), w, color);
            self.line((x + (knob + 3.4) * u, y), (x + 6.4 * u, y), w, color);
            let r = 2.7 * u;
            self.outline(x + knob * u - r, y - r, r * 2.0, r * 2.0, r, w, color);
        }
    }

    fn agent_icon(&mut self, agent: Agent, x: f32, y: f32, u: f32, color: u32) {
        if agent == Agent::Claude {
            return self.spark(x, y, u, color);
        }
        // A prompt that waits for input.
        self.line((x - 5.2 * u, y - 4.2 * u), (x - 1.0 * u, y), 1.9 * u, color);
        self.line((x - 1.0 * u, y), (x - 5.2 * u, y + 4.2 * u), 1.9 * u, color);
        let y = y + 4.4 * u;
        self.line((x + 0.8 * u, y), (x + 5.4 * u, y), 1.9 * u, color);
    }

    fn source_icon(&mut self, source: &Source, x: f32, y: f32, u: f32, color: u32) {
        match source {
            Source::Claude(Event { agent, .. }) | Source::Connection(agent) => {
                self.agent_icon(*agent, x, y, u, color)
            }
            Source::Privacy(sensor) => self.sensor(*sensor, x, y, u, color),
            Source::App(_) => self.bell(x, y, u, color),
            Source::Device(_) => self.bluetooth(x, y, u, color),
            Source::Update => self.tray(x, y, u, color),
            Source::Power => {
                self.polygon(
                    &[
                        (x + 1.6 * u, y - 6.0 * u),
                        (x + 0.4 * u, y + 0.8 * u),
                        (x - 3.8 * u, y + 0.8 * u),
                    ],
                    0.5 * u,
                    color,
                );
                self.polygon(
                    &[
                        (x - 0.4 * u, y - 0.8 * u),
                        (x + 3.8 * u, y - 0.8 * u),
                        (x - 1.6 * u, y + 6.0 * u),
                    ],
                    0.5 * u,
                    color,
                );
            }
        }
    }

    /// Whoever wrote a notification with the app's icon in the corner, or that icon alone.
    fn sender(&mut self, app: &str, name: &str, portrait: Option<u64>, x: f32, y: f32, side: f32) {
        let state = self.state;
        let Some(portrait) = state.portrait(portrait) else {
            return self.app_icon(app, name, x, y, side);
        };
        self.square(portrait, x, y, side);
        if state.icon(app).is_some() {
            let (small, at) = (side * 0.46, side * 0.34);
            self.app_icon(app, name, x + at, y + at, small);
        }
    }

    /// An app's picture around a point, or its first letter while there is none.
    fn app_icon(&mut self, id: &str, name: &str, x: f32, y: f32, side: f32) {
        let state = self.state;
        let Some(icon) = state.icon(id) else {
            let color = id.bytes().fold(0, |n, b| (n * 31 + b as usize) % 997);
            let color = APP_COLORS[color % APP_COLORS.len()];
            let corner = side * 0.24;
            self.fill(x - side / 2.0, y - side / 2.0, side, side, corner, color);
            let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
            return self.aligned(&letter, x, y, side * 0.5, Weight::Bold, WHITE, side, 0.5);
        };
        self.square(icon, x, y, side);
    }

    /// A square picture around a point, on whole pixels.
    fn square(&mut self, image: &Image, x: f32, y: f32, side: f32) {
        let scale = self.frame.scale;
        let at = self.at((x, y));
        let side = (side * scale).round();
        let r = Rect::new(
            (at.0 - side / 2.0).round(),
            (at.1 - side / 2.0).round(),
            side,
            side,
        );
        self.canvas
            .image(image, r, if image.opaque() { side * 0.22 } else { 0.0 }, 1.0);
    }

    fn bell(&mut self, x: f32, y: f32, u: f32, color: u32) {
        // In one piece, because overlaps would show through a see-through colour.
        let dome = (0..=10).map(|i| {
            let (sin, cos) = (std::f32::consts::PI * i as f32 / 10.0).sin_cos();
            (-4.0 * cos, -2.1 - 4.0 * sin)
        });
        let all: Vec<Point> = dome.chain([(5.7, 3.0), (-5.7, 3.0)]).collect();
        let all: Vec<Point> = all.iter().map(|p| (x + p.0 * u, y + p.1 * u)).collect();
        self.polygon(&all, 0.6 * u, color);
        self.fill(x - 2.0 * u, y + 4.9 * u, 4.0 * u, 2.0 * u, 1.0 * u, color);
    }

    /// Bars that rise and fall with the music, in the cover's colour.
    fn wave(&mut self, (x, middle, bars, height): Wave) {
        let playing = self.state.track.as_ref().is_some_and(|t| t.playing);
        let color = self.state.accent.unwrap_or(WHITE);
        let t = if self.frame.lively {
            (self.frame.now % 3_600_000) as f32 / 1000.0
        } else {
            0.4
        };
        for i in 0..bars {
            let n = i as f32;
            // Two waves of unrelated speed never repeat visibly.
            let beat =
                (t * (5.1 + n * 0.83) + n * 1.9).sin() * 0.5 + (t * (8.3 - n * 0.57) + n * 0.7).sin() * 0.5;
            let hill = 1.0 - ((n + 0.5) / bars as f32 - 0.5).abs() * 0.9;
            let h = if playing {
                height * hill * (0.5 + 0.5 * beat)
            } else {
                0.0
            };
            let h = h.max(2.4);
            self.fill(x + 4.0 * n, middle - h / 2.0, 2.4, h, 1.2, color);
        }
    }

    // Closed shapes.

    fn music_chip(&mut self) {
        self.wave(CHIP_WAVE);
    }

    fn alert_chip(&mut self) {
        let Some(alert) = self.state.alert() else { return };
        let color = alert_color(alert);
        self.source_icon(&alert.source, 17.0, 11.0, 0.8, color);
        let waiting = self.state.sessions_waiting();
        if waiting > 1 {
            // A count on the icon, like an app's badge.
            self.circle(24.0, 6.5, 4.6, color, 1.0);
            let count = waiting.to_string();
            self.aligned(&count, 24.0, 6.5, 7.5, Weight::Bold, BLACK, 10.0, 0.5);
        }
    }

    fn level(&mut self) {
        let Some((level, _)) = self.state.level else {
            return;
        };
        let (w, h) = size(Shape::Level);
        let middle = h / 2.0;
        let (percent, muted) = match level {
            Level::Volume(percent, muted) => (percent, muted),
            Level::Brightness(percent) => (percent, false),
        };
        let color = if muted { GREY } else { WHITE };
        match level {
            Level::Volume(..) => self.speaker(17.0, middle, percent, muted, color),
            Level::Brightness(_) => self.sun(17.0, middle, 0.85, color),
        }
        let (x, bar) = (32.0, w - 32.0 - 36.0);
        self.fill(x, middle - 2.5, bar, 5.0, 2.5, DIM);
        let filled = bar * percent.min(100) as f32 / 100.0;
        if filled > 0.0 {
            self.fill(x, middle - 2.5, filled.max(5.0), 5.0, 2.5, color);
        }
        let label = percent.to_string();
        self.aligned(&label, w - 11.0, middle, 11.5, Weight::Bold, color, 26.0, 1.0);
    }

    fn privacy(&mut self) {
        let mut x = 17.0;
        for sensor in [Sensor::Microphone, Sensor::Camera] {
            if self.state.sensors[sensor as usize].is_some() {
                self.sensor(sensor, x, 11.0, 0.75, sensor_color(sensor));
                x += 16.0;
            }
        }
    }

    fn sensor(&mut self, sensor: Sensor, x: f32, y: f32, u: f32, color: u32) {
        match sensor {
            Sensor::Microphone => {
                self.fill(x - 2.4 * u, y - 6.6 * u, 4.8 * u, 8.4 * u, 2.4 * u, color);
                let w = 1.5 * u;
                for (a, b) in [
                    ((-4.6, -1.0), (-4.2, 1.2)),
                    ((-4.2, 1.2), (-2.4, 3.2)),
                    ((-2.4, 3.2), (0.0, 3.9)),
                    ((0.0, 3.9), (2.4, 3.2)),
                    ((2.4, 3.2), (4.2, 1.2)),
                    ((4.2, 1.2), (4.6, -1.0)),
                    ((0.0, 3.9), (0.0, 6.4)),
                ] {
                    self.line((x + a.0 * u, y + a.1 * u), (x + b.0 * u, y + b.1 * u), w, color);
                }
            }
            Sensor::Camera => {
                self.fill(x - 7.0 * u, y - 4.6 * u, 9.4 * u, 9.2 * u, 2.4 * u, color);
                let lens = [
                    (x + 3.8 * u, y - 0.9 * u),
                    (x + 7.0 * u, y - 3.6 * u),
                    (x + 7.0 * u, y + 3.6 * u),
                    (x + 3.8 * u, y + 0.9 * u),
                ];
                self.polygon(&lens, 0.5 * u, color);
            }
        }
    }

    fn speaker(&mut self, x: f32, y: f32, percent: u8, muted: bool, color: u32) {
        let body = [
            (x - 7.0, y - 2.0),
            (x - 4.4, y - 2.0),
            (x - 1.2, y - 4.8),
            (x - 1.2, y + 4.8),
            (x - 4.4, y + 2.0),
            (x - 7.0, y + 2.0),
        ];
        self.polygon(&body, 0.6, color);
        if muted {
            return self.cross(x + 4.0, y, 2.4, 1.5, color);
        }
        for (r, from) in [(3.0, 1), (6.0, 50)] {
            if percent >= from {
                // An arc in three strokes.
                let p = |t: f32| (x + 0.6 + r * t.cos(), y + r * t.sin());
                for t in [-0.75_f32, -0.25, 0.25] {
                    self.line(p(t), p(t + 0.5), 1.4, color);
                }
            }
        }
    }

    fn sun(&mut self, x: f32, y: f32, u: f32, color: u32) {
        self.circle(x, y, 3.1 * u, color, 1.0);
        for i in 0..8 {
            let (sin, cos) = (std::f32::consts::FRAC_PI_4 * i as f32).sin_cos();
            let (a, b) = (5.0 * u, 6.8 * u);
            self.line(
                (x + cos * a, y + sin * a),
                (x + cos * b, y + sin * b),
                1.4 * u,
                color,
            );
        }
    }

    fn notice(&mut self) {
        let Some(alert) = self.state.alert() else { return };
        let (color, w) = (alert_color(alert), size(self.frame.shape).0);
        let mut right = w - 11.0;
        if let (Source::Power, Some((percent, plugged))) = (&alert.source, self.state.power) {
            self.battery(right - 11.0, 11.0, percent, plugged);
            right -= 28.0;
        }
        self.source_icon(&alert.source, 16.0, 11.0, 0.75, color);
        self.aligned(&alert.detail, right, 11.0, 11.5, Weight::Bold, color, 66.0, 1.0);
    }

    // The open island.

    fn alert(&mut self, divided: bool) {
        let Some(alert) = self.state.alert() else { return };
        let color = alert_color(alert);
        match &alert.source {
            Source::App(id)
                if self.state.icon(id).is_some() || self.state.portrait(alert.portrait).is_some() =>
            {
                self.sender(id, "", alert.portrait, 38.0, 36.0, 44.0);
            }
            _ => {
                self.circle(38.0, 36.0, 20.0, color, 0.2);
                self.source_icon(&alert.source, 38.0, 36.0, 1.25, color);
            }
        }
        // With only one line each, both look as they always do.
        let laid = &alert.laid;
        let tall = laid.lines.len() > 2;
        if tall {
            self.read(laid, 0..laid.lines.len(), READ_X, 27.0, READ_W, 2.0);
        } else {
            self.text(&alert.title, READ_X, 27.0, 14.0, Weight::Bold, WHITE, READ_W);
        }
        let detail = match alert.ask() {
            None => alert.detail.clone(),
            Some((Ask::Permit { about, .. }, _)) => about.clone(),
            Some((Ask::Next(_), _)) => "Ready for your next message".into(),
            Some((Ask::Questions(all), reply)) => {
                let how = if all[reply.step].multi {
                    "Choose any"
                } else {
                    "Choose one"
                };
                match all.len() {
                    1 => how.into(),
                    n => format!("{how} · question {} of {n}", reply.step + 1),
                }
            }
        };
        if !tall {
            self.text(&detail, READ_X, 47.0, 12.5, Weight::Regular, GREY, READ_W);
        }
        let k = self.press(Action::DismissAlert);
        self.circle(
            OPEN_W - 29.0,
            36.0,
            12.0 * k,
            self.lit(RAISED, Action::DismissAlert),
            1.0,
        );
        let ink = if self.glow(Action::DismissAlert) > 0.5 {
            BLACK
        } else {
            GREY
        };
        self.cross(OPEN_W - 29.0, 36.0, 3.4 * k, 1.7, ink);
        if divided {
            self.fill(PAD, ALERT_H - 0.5, OPEN_W - PAD * 2.0, 0.8, 0.0, RAISED);
        }
    }

    /// Lines of a notification from `y` down, with some room below the title.
    fn read(&mut self, laid: &Laid, shown: std::ops::Range<usize>, x: f32, y: f32, room: f32, gap: f32) {
        for (n, i) in (0..laid.heads)
            .chain(shown.start.max(laid.heads)..shown.end)
            .enumerate()
        {
            let y = y + READ_H * n as f32;
            let line = &laid.lines[i];
            if i < laid.heads {
                self.text(line, x, y, 14.0, Weight::Bold, WHITE, room);
            } else {
                let color = if line == MORE { BLUE } else { SOFT };
                self.text(line, x, y + gap, READ_PX, Weight::Regular, color, room);
            }
        }
    }

    /// What there is to answer, below the alert's title.
    fn card(&mut self, card: Card) {
        let Some(alert) = self.state.alert() else { return };
        let Some((ask, reply)) = alert.ask() else { return };
        let accent = alert_color(alert);
        if let (Ask::Next(_), Card::Next { lines, .. }) = (ask, card) {
            for (i, line) in reply.lines.iter().skip(reply.top).take(lines).enumerate() {
                let y = ALERT_H + READ_H * (i as f32 + 0.5);
                let color = if line == MORE { accent } else { SOFT };
                self.text(line, PAD, y, READ_PX, Weight::Regular, color, OPEN_W - PAD * 2.0);
            }
            if reply.lines.len() > lines {
                let track = lines as f32 * READ_H - 4.0;
                let share = |n: usize| track * n as f32 / reply.lines.len() as f32;
                self.fill(
                    OPEN_W - 8.0,
                    ALERT_H + 2.0 + share(reply.top),
                    2.5,
                    share(lines),
                    1.25,
                    DIM,
                );
            }
            return self.reply(card, reply, "Write to Claude", accent);
        }
        if let Ask::Permit { always, .. } = ask {
            let h = text_box(reply.lines.len());
            self.fill(PAD, ALERT_H, OPEN_W - PAD * 2.0, h, 11.0, TILE);
            for (i, line) in reply.lines.iter().enumerate() {
                let y = ALERT_H + 8.0 + TEXT_H * (i as f32 + 0.5);
                let color = if line == MORE { accent } else { WHITE };
                let room = OPEN_W - PAD * 2.0 - 24.0;
                self.text(line, PAD + 12.0, y, TEXT_PX, Weight::Regular, color, room);
            }
            for (r, action) in buttons(card) {
                match (action, always) {
                    (Action::Allow, _) => self.button(r, action, "Allow", true),
                    (Action::Always, Some(rule)) => {
                        self.button(r, action, &format!("Always allow {rule}"), false);
                    }
                    (Action::Deny, _) => self.button(r, action, "Deny", false),
                    _ => {}
                }
            }
            return self.reply(card, reply, "Or say what to do instead", accent);
        }
        let Some(question) = alert.question() else { return };
        for (i, line) in reply.lines.iter().enumerate() {
            let y = ALERT_H + QUESTION_H * (i as f32 + 0.5) - 2.0;
            let color = if line == MORE { accent } else { WHITE };
            self.text(line, PAD, y, QUESTION_PX, Weight::Bold, color, OPEN_W - PAD * 2.0);
        }
        let picked = &reply.picked[reply.step];
        for (r, action) in buttons(card) {
            match action {
                Action::Pick(i) => self.option(r, i, question, picked.contains(&i), accent),
                Action::Back => self.button(r, action, "Back", false),
                Action::Reply | Action::Send => {}
                _ => {
                    let last = reply.step + 1 == reply.picked.len();
                    let label = if last { "Send" } else { "Next" };
                    self.button(r, action, label, !picked.is_empty() || reply.is_written());
                }
            }
        }
        self.reply(card, reply, "Or write your own answer", accent);
    }

    /// The field at the end of a card, for an answer in the person's own words.
    fn reply(&mut self, card: Card, reply: &Reply, hint: &str, accent: u32) {
        let place = |action| buttons(card).into_iter().find(|b| b.1 == action).map(|b| b.0);
        let (Some(r), Some(send)) = (place(Action::Reply), place(Action::Send)) else {
            return;
        };
        self.fill(r.x, r.y, r.w, r.h, 12.0, TILE);
        let light = if reply.writing {
            0.09
        } else {
            0.06 * self.glow(Action::Reply)
        };
        self.tint(r.x, r.y, r.w, r.h, 12.0, WHITE, light);
        if reply.writing {
            self.outline(r.x + 0.6, r.y + 0.6, r.w - 1.2, r.h - 1.2, 11.4, 1.2, accent);
        }
        let first = r.y + (r.h - TEXT_H * reply.field.lines.len().max(1) as f32) / 2.0;
        let middle = first + TEXT_H / 2.0;
        if reply.field.text.is_empty() {
            self.text(hint, REPLY_X, middle, 13.0, Weight::Regular, GREY, REPLY_W);
            if !reply.writing {
                self.hint(Action::Reply, r.x + r.w - 10.0, middle, GREY);
            }
        }
        for (i, line) in reply.field.lines.iter().enumerate() {
            let y = middle + TEXT_H * i as f32;
            self.text(line, REPLY_X, y, 13.0, Weight::Regular, WHITE, REPLY_W + 8.0);
        }
        if reply.writing {
            let (line, x) = reply.field.at;
            let y = first + TEXT_H * line as f32 + 0.5;
            self.fill(REPLY_X + x, y, 1.6, 16.0, 0.8, accent);
        }
        if reply.is_written() {
            // An arrow that points up, as in every chat.
            let (x, y) = (send.x + send.w / 2.0, send.y + send.h / 2.0);
            let k = self.press(Action::Send);
            self.circle(x, y, SEND_W / 2.0 * k, self.lit(accent, Action::Send), 1.0);
            self.line((x, y + 4.6 * k), (x, y - 4.4 * k), 1.9, BLACK);
            self.line((x - 3.8 * k, y - 0.8 * k), (x, y - 4.6 * k), 1.9, BLACK);
            self.line((x + 3.8 * k, y - 0.8 * k), (x, y - 4.6 * k), 1.9, BLACK);
        }
    }

    /// A wide button. The main one of a card stands out.
    fn button(&mut self, r: Rect, action: Action, label: &str, main: bool) {
        let shrink = (1.0 - self.press(action)) * 14.0;
        let glow = self.glow(action);
        let (color, ink) = if main { (WHITE, BLACK) } else { (RAISED, WHITE) };
        let (x, y) = (r.x + shrink, r.y + shrink / 2.0);
        let (w, h) = (r.w - shrink * 2.0, r.h - shrink);
        self.tint(
            x,
            y,
            w,
            h,
            11.0,
            color,
            if main { 0.88 + 0.12 * glow } else { 1.0 },
        );
        if !main {
            self.tint(x, y, w, h, 11.0, WHITE, 0.10 * glow);
        }
        let middle = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let hint = self.hint(
            action,
            r.x + r.w - 10.0,
            middle.1,
            if main { 0xd9_3c3c43 } else { GREY },
        );
        // The label stays in the middle for as long as both fit.
        let room = r.w - 20.0 - 2.0 * hint;
        self.aligned(label, middle.0, middle.1, 13.0, Weight::Bold, ink, room, 0.5);
    }

    /// Writes the key for an action, ending at `right`, and returns the room it takes.
    fn hint(&mut self, action: Action, right: f32, middle: f32, color: u32) -> f32 {
        let key = KEYS.into_iter().enumerate().find(|(_, k)| k.action == action);
        let Some((i, key)) = key.filter(|(i, _)| self.state.keys >> i & 1 == 1) else {
            return 0.0;
        };
        self.aligned(key.label, right, middle, 10.5, Weight::Regular, color, 60.0, 1.0);
        // Alt+Enter is the only long one.
        if i == 3 { 50.0 } else { 34.0 }
    }

    /// One possible answer to a question.
    fn option(&mut self, r: Rect, i: usize, question: &Question, picked: bool, accent: u32) {
        let action = Action::Pick(i);
        let Some((label, detail)) = question.options.get(i) else {
            return;
        };
        let shrink = (1.0 - self.press(action)) * 14.0;
        let (x, y) = (r.x + shrink, r.y + shrink / 2.0);
        let (w, h) = (r.w - shrink * 2.0, r.h - shrink);
        self.fill(x, y, w, h, 11.0, TILE);
        self.tint(x, y, w, h, 11.0, WHITE, 0.12 * self.glow(action));
        let mut room = r.w - 24.0;
        let right = r.x + r.w - if question.multi { 40.0 } else { 12.0 };
        room -= self.hint(action, right, r.y + r.h / 2.0, GREY);
        if question.multi {
            let (cx, cy) = (r.x + r.w - 22.0, r.y + r.h / 2.0);
            room -= 28.0;
            if picked {
                self.fill(cx - 9.0, cy - 9.0, 18.0, 18.0, 6.0, accent);
                self.line((cx - 3.8, cy + 0.2), (cx - 1.0, cy + 3.0), 1.9, BLACK);
                self.line((cx - 1.0, cy + 3.0), (cx + 4.0, cy - 3.2), 1.9, BLACK);
            } else {
                self.outline(cx - 8.5, cy - 8.5, 17.0, 17.0, 5.5, 1.4, GREY);
            }
        } else if picked {
            self.outline(x + 0.7, y + 0.7, w - 1.4, h - 1.4, 10.3, 1.4, accent);
        }
        let middle = r.y + r.h / 2.0;
        let x = r.x + 12.0;
        if detail.is_empty() {
            return self.text(label, x, middle, 13.0, Weight::Bold, WHITE, room);
        }
        self.text(label, x, middle - 8.0, 13.0, Weight::Bold, WHITE, room);
        self.text(detail, x, middle + 9.0, 11.5, Weight::Regular, GREY, room);
    }

    fn tabs(&mut self, body: Body) {
        let current = body.page;
        self.fill(
            14.0 + TAB_W * self.frame.tab,
            9.0,
            TAB_W - 4.0,
            28.0,
            14.0,
            RAISED,
        );
        for (i, page) in State::pages(body.features, body.call.is_some()).enumerate() {
            let x = 12.0 + TAB_W * (i as f32 + 0.5);
            let color = if page == current {
                WHITE
            } else {
                self.lit(GREY, Action::Show(page))
            };
            match page {
                Page::Home => {
                    for (n, h) in [5.0, 12.0, 8.0, 3.6].into_iter().enumerate() {
                        self.fill(x - 6.6 + 3.8 * n as f32, 23.0 - h / 2.0, 1.9, h, 0.95, color);
                    }
                }
                Page::Call => self.phone(x, 23.0, 0.95, 0.0, color),
                Page::Shelf => self.folder(x, 23.0, 0.95, color),
                Page::Clipboard => self.clipboard_icon(x, 23.0, 0.95, color),
                Page::Notes => self.note_icon(x, 23.0, 0.95, color),
                Page::Settings => self.sliders(x, 23.0, 0.95, color),
                Page::Notices => {
                    self.bell(x, 23.0, 0.95, color);
                    if self.state.unseen > 0 && page != current {
                        self.circle(x + 5.6, 17.6, 3.0, RED, 1.0);
                    }
                }
            }
        }
        if let Some((percent, plugged)) = self.state.power {
            self.battery(OPEN_W - PAD - 12.0, 23.0, percent, plugged);
            let label = format!("{percent}%");
            self.aligned(
                &label,
                OPEN_W - PAD - 30.0,
                23.0,
                12.0,
                Weight::Regular,
                GREY,
                60.0,
                1.0,
            );
        }
    }

    fn call(&mut self, body: Body) {
        let Some(call) = &self.state.call else { return };
        let (people, more) = call.shown();
        if people.is_empty() {
            let app = self.state.apps.iter().find(|a| a.name.contains(&call.app));
            let id = app.map_or(&call.app, |a| &a.id);
            self.app_icon(id, &call.app, PAD + 22.0, 32.0, 44.0);
            self.text(&call.app, 76.0, 23.0, 15.0, Weight::Bold, WHITE, 160.0);
            let (state, color) = match (call.muted, call.deaf) {
                (_, Some(true)) => ("You are deafened", RED),
                (true, _) => ("You are muted", RED),
                _ if call.waits => ("Allow it in Discord now", SOFT),
                _ => ("On a call", GREY),
            };
            self.text(state, 76.0, 43.0, 13.0, Weight::Regular, color, 160.0);
        }
        for (i, person) in people.iter().enumerate() {
            self.person(person, PAD + PERSON_W * (i as f32 + 0.5) - 4.0);
        }
        if more > 0 {
            let x = PAD + PERSON_W * (people.len() as f32 + 0.5) - 4.0;
            self.circle(x, 26.0, PERSON / 2.0, TILE, 1.0);
            let label = format!("+{more}");
            self.aligned(&label, x, 26.0, 13.0, Weight::Bold, GREY, PERSON, 0.5);
        }
        let time = clock(call.lasts(self.frame.now));
        self.dotted(&format!("{time:0>5}"), OPEN_W - PAD, 27.0);
        for (r, action) in body.call.map(call_buttons).unwrap_or_default() {
            let (label, on) = match action {
                Action::Mute if call.muted => ("Unmute", true),
                Action::Mute => ("Mute", false),
                Action::Deafen if call.deaf == Some(true) => ("Undeafen", true),
                Action::Deafen => ("Deafen", false),
                Action::ShowPeople => ("Show people", false),
                _ => ("Leave", false),
            };
            let leaves = action == Action::Leave;
            let (ground, ink) = match (leaves, on) {
                (true, _) => (RED, WHITE),
                // What is switched off stands out, so that nobody talks to themselves.
                (_, true) => (WHITE, BLACK),
                _ => (RAISED, WHITE),
            };
            let shrink = (1.0 - self.press(action)) * 14.0;
            let (x, y) = (r.x + shrink, r.y + shrink / 2.0);
            let (w, h) = (r.w - shrink * 2.0, r.h - shrink);
            self.fill(x, y, w, h, h / 2.0, ground);
            self.tint(x, y, w, h, h / 2.0, WHITE, 0.12 * self.glow(action));
            let width = self.lines.raster.width(label, 13.0, Weight::Bold);
            let (x, y) = (r.x + (r.w - width - 20.0) / 2.0, r.y + r.h / 2.0);
            match action {
                Action::Mute => {
                    self.sensor(Sensor::Microphone, x + 6.0, y, 0.95, ink);
                    if on {
                        self.line((x, y - 6.0), (x + 12.0, y + 6.0), 1.6, RED);
                    }
                }
                Action::Deafen => self.headphones(x + 6.0, y, 0.95, ink),
                Action::ShowPeople => {
                    self.circle(x + 6.0, y - 3.0, 2.9, ink, 1.0);
                    self.fill(x + 0.8, y + 1.2, 10.4, 5.0, 2.5, ink);
                }
                _ => self.phone(x + 6.0, y, 0.95, 1.0, ink),
            }
            let room = r.x + r.w - x - 26.0;
            self.text(label, x + 20.0, y, 13.0, Weight::Bold, ink, room);
        }
    }

    /// Somebody in a call, with a ring while they talk.
    fn person(&mut self, person: &Person, x: f32) {
        let (y, side) = (26.0, PERSON);
        match &person.picture {
            Some(picture) => {
                let (at, scale) = (self.at((x, y)), self.frame.scale);
                let r = (side / 2.0 * scale).round();
                let r = Rect::new((at.0 - r).round(), (at.1 - r).round(), r * 2.0, r * 2.0);
                let alpha = if person.speaks { 1.0 } else { 0.55 };
                self.canvas.image(picture, r, r.w / 2.0, alpha);
            }
            None => {
                let color = person.name.bytes().fold(0, |n, b| (n * 31 + b as usize) % 997);
                let alpha = if person.speaks { 1.0 } else { 0.55 };
                self.circle(x, y, side / 2.0, APP_COLORS[color % APP_COLORS.len()], alpha);
                let letter: String = person.name.chars().take(1).flat_map(char::to_uppercase).collect();
                self.aligned(&letter, x, y, 18.0, Weight::Bold, WHITE, side, 0.5);
            }
        }
        if person.speaks {
            let r = side / 2.0 + 3.0;
            self.outline(x - r, y - r, r * 2.0, r * 2.0, r, 2.2, GREEN);
        }
        let (weight, color) = if person.speaks {
            (Weight::Bold, WHITE)
        } else {
            (Weight::Regular, GREY)
        };
        self.aligned(&person.name, x, 61.0, 12.0, weight, color, PERSON_W - 6.0, 0.5);
    }

    /// A time in dots, ending at `right`.
    fn dotted(&mut self, time: &str, right: f32, middle: f32) {
        let width = |c: char| if c == ':' { 2.0 } else { 6.0 } * DOT;
        let mut x = right - time.chars().map(width).sum::<f32>() + DOT * 1.5;
        for c in time.chars() {
            let rows = match c.to_digit(10) {
                Some(digit) => dots(digit as u8),
                None => [0, 0, 0x10, 0, 0x10, 0, 0],
            };
            for (j, row) in rows.into_iter().enumerate() {
                for i in (0..5).filter(|i| row >> (4 - i) & 1 == 1) {
                    let y = middle + DOT * (j as f32 - 3.0);
                    self.circle(x + DOT * i as f32, y, 1.0, WHITE, 1.0);
                }
            }
            x += width(c);
        }
    }

    fn call_chip(&mut self, camera: bool) {
        let Some(call) = &self.state.call else { return };
        if call.muted {
            self.sensor(Sensor::Microphone, 16.0, 11.0, 0.75, RED);
            self.line((11.0, 6.5), (21.0, 15.5), 1.4, RED);
        } else {
            self.phone(16.0, 11.0, 0.75, 0.0, GREEN);
        }
        let time = clock(call.lasts(self.frame.now));
        self.text(&time, 28.0, 11.0, 11.5, Weight::Bold, WHITE, 40.0);
        if camera {
            self.sensor(Sensor::Camera, 78.0, 11.0, 0.7, GREEN);
        }
    }

    /// A telephone's receiver, held upright, or put down with `down` as 1.
    fn phone(&mut self, x: f32, y: f32, u: f32, down: f32, color: u32) {
        // A quarter circle with thick ends, turned to where it points.
        let turn = std::f32::consts::PI * -0.75 * (1.0 - down);
        let (sin, cos) = turn.sin_cos();
        let at = |px: f32, py: f32| (x + (px * cos - py * sin) * u, y + (px * sin + py * cos) * u);
        let mut all: Vec<Point> = Vec::new();
        for (px, py) in [
            (-7.0, 0.6),
            (-6.0, -2.0),
            (-3.4, -3.8),
            (0.0, -4.4),
            (3.4, -3.8),
            (6.0, -2.0),
            (7.0, 0.6),
            (6.4, 2.6),
            (3.2, 1.8),
            (2.6, -0.6),
            (0.0, -1.1),
            (-2.6, -0.6),
            (-3.2, 1.8),
            (-6.4, 2.6),
        ] {
            all.push(at(px, py));
        }
        self.polygon(&all, 0.9 * u, color);
    }

    fn headphones(&mut self, x: f32, y: f32, u: f32, color: u32) {
        let band: Vec<Point> = (0..=12)
            .map(|i| {
                let (sin, cos) = (std::f32::consts::PI * i as f32 / 12.0).sin_cos();
                (x - 5.6 * cos * u, y + (0.6 - 6.0 * sin) * u)
            })
            .collect();
        for pair in band.windows(2) {
            self.line(pair[0], pair[1], 1.5 * u, color);
        }
        for side in [-5.0, 5.0] {
            self.fill(
                x + (side - 1.7) * u,
                y + 0.6 * u,
                3.4 * u,
                5.6 * u,
                1.5 * u,
                color,
            );
        }
    }

    fn home(&mut self, body: Body) {
        if body.track {
            self.player();
        } else {
            self.fill(PAD, 6.0, 48.0, 48.0, 11.0, TILE);
            for (n, h) in [8.0, 18.0, 12.0].into_iter().enumerate() {
                self.fill(PAD + 16.5 + 6.0 * n as f32, 30.0 - h / 2.0, 3.0, h, 1.5, DIM);
            }
            self.text("Nothing playing", 80.0, 21.0, 14.0, Weight::Bold, WHITE, 250.0);
            self.text(
                "Music and videos show up here",
                80.0,
                41.0,
                12.5,
                Weight::Regular,
                GREY,
                250.0,
            );
        }
    }

    /// The name of a list, with a button that empties it.
    fn heading(&mut self, title: &str, clear: Action) {
        self.text(title, PAD, 15.0, 13.5, Weight::Bold, WHITE, 180.0);
        let r = clear_button();
        self.fill(r.x, r.y, r.w, r.h, r.h / 2.0, TILE);
        self.tint(r.x, r.y, r.w, r.h, r.h / 2.0, WHITE, 0.12 * self.glow(clear));
        let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        self.aligned("Clear", x, y, 12.0, Weight::Regular, WHITE, r.w, 0.5);
        self.y += HEAD_H;
    }

    /// The button for the settings of the page on show.
    fn page_settings(&mut self, body: Body) {
        let Some((r, action)) = page_settings(body) else {
            return;
        };
        let (x, y, k) = (r.x + r.w / 2.0, r.y + r.h / 2.0, self.press(action));
        self.circle(x, y, 13.0 * k, TILE, 1.0);
        self.circle(x, y, 13.0 * k, WHITE, 0.12 * self.glow(action));
        self.sliders(x, y, 0.8 * k, self.lit(GREY, action));
    }

    fn notices(&mut self, body: Body) {
        let (state, now) = (self.state, self.frame.now);
        if let (Some(opened), Some(notice)) = (body.opened, state.opened.and_then(|i| state.notices.get(i))) {
            return self.opened(opened, &notice.name, &state.came_exactly(notice.at, now));
        }
        if body.items == 0 {
            let hint = "What your apps tell you is kept here for a week";
            return self.empty(Page::Notices, "No notifications yet", hint, GREY);
        }
        self.heading("Notifications", Action::ForgetNotices);
        for i in 0..body.items {
            let Some(notice) = state.notice_at(i) else { break };
            let (y, action) = (NOTICE_H * i as f32, Action::Notice(i));
            let glow = self.glow(action);
            self.tint(10.0, y + 1.0, OPEN_W - 20.0, NOTICE_H - 2.0, 10.0, RAISED, glow);
            let side = 36.0 * self.press(action);
            let middle = y + NOTICE_H / 2.0;
            self.sender(&notice.app, &notice.name, notice.portrait, 34.0, middle, side);
            let came = state.came(notice.at, now);
            let edge = OPEN_W - PAD;
            self.aligned(&came, edge, y + 17.0, 11.5, Weight::Regular, GREY, 80.0, 1.0);
            let (x, room) = (62.0, edge - 62.0);
            self.text(&notice.title, x, y + 17.0, 13.0, Weight::Bold, WHITE, room - 78.0);
            // Only the start is visible.
            let start: String = notice.text.chars().take(90).collect();
            let line = start.split_whitespace().collect::<Vec<_>>().join(" ");
            let line = if line.is_empty() { &notice.name } else { &line };
            self.text(line, x, y + 35.0, 12.5, Weight::Regular, SOFT, room);
        }
        self.scrollbar(body.items, state.notices.len(), body.items as f32 * NOTICE_H);
    }

    /// All of one past notification.
    fn opened(&mut self, opened: (usize, usize), name: &str, came: &str) {
        let (state, back) = (self.state, Action::NoticeBack);
        let color = self.lit(GREY, back);
        self.chevron(PAD + 2.0, 14.0, -1.0, color);
        self.text(name, PAD + 13.0, 14.0, 13.0, Weight::Regular, color, 180.0);
        self.aligned(came, OPEN_W - PAD, 14.0, 12.0, Weight::Regular, GREY, 120.0, 1.0);
        let (heads, lines) = opened;
        let from = heads + state.first_row();
        let shown = from..(from + lines).min(state.laid.lines.len());
        self.read(
            &state.laid,
            shown,
            PAD,
            HEAD_H + READ_H / 2.0,
            OPEN_W - PAD * 2.0,
            4.0,
        );
        for (i, (action, label)) in NOTICE_ACTIONS.into_iter().enumerate() {
            self.button(notice_button(i, opened), action, label, false);
        }
        self.y += HEAD_H + heads as f32 * READ_H;
        self.scrollbar(lines, state.laid.lines.len() - heads, lines as f32 * READ_H);
    }

    fn player(&mut self) {
        let Some(t) = &self.state.track else { return };
        let (title, artist) = if t.artist.is_empty() {
            (33.0, 0.0)
        } else {
            (24.0, 44.0)
        };
        self.text(&t.title, 86.0, title, 15.0, Weight::Bold, WHITE, 214.0);
        if artist > 0.0 {
            self.text(&t.artist, 86.0, artist, 13.0, Weight::Regular, GREY, 214.0);
        }
        self.wave(PLAYER_WAVE);

        let (x, w, y) = (62.0, OPEN_W - 124.0, 76.0);
        self.fill(x, y - 2.5, w, 5.0, 2.5, RAISED);
        if t.duration > 0 {
            let done = t.position_at(self.frame.now);
            let share = done as f32 / t.duration as f32;
            self.fill(x, y - 2.5, (w * share).max(5.0), 5.0, 2.5, 0xffd1_d1d6);
            // Both labels change at the same moment.
            let (passed, total) = (done / 1000, t.duration / 1000);
            let left = format!("-{}", clock(total.saturating_sub(passed)));
            self.text(&clock(passed), PAD, y, 11.0, Weight::Regular, GREY, 44.0);
            self.aligned(&left, OPEN_W - PAD, y, 11.0, Weight::Regular, GREY, 44.0, 1.0);
        }
        let (playing, previous, next) = (t.playing, t.can_previous, t.can_next);
        for (action, x) in MEDIA {
            let y = 111.0;
            let enabled = match action {
                Action::Previous => previous,
                Action::Next => next,
                _ => true,
            };
            let k = self.press(action);
            if enabled {
                self.circle(x, y, 21.0 * k, RAISED, self.glow(action));
            }
            let color = if enabled { WHITE } else { DIM };
            match action {
                Action::PlayPause if playing => {
                    for side in [-5.6, 5.6] {
                        self.fill(
                            x + (side - 2.8) * k,
                            y - 10.5 * k,
                            5.6 * k,
                            21.0 * k,
                            1.8 * k,
                            color,
                        );
                    }
                }
                Action::PlayPause => {
                    let points = [(-6.4, -9.2), (9.6, 0.0), (-6.4, 9.2)];
                    self.polygon(&points.map(|p| (x + p.0 * k, y + p.1 * k)), 1.6 * k, color);
                }
                _ => {
                    let d = if action == Action::Next { 1.0 } else { -1.0 };
                    for start in [-10.6, 0.6] {
                        let mut points = [(start, -6.2), (start + 9.4, 0.0), (start, 6.2)];
                        if d < 0.0 {
                            points.swap(0, 2);
                        }
                        self.polygon(&points.map(|p| (x + p.0 * d * k, y + p.1 * k)), 1.2 * k, color);
                    }
                }
            }
        }
    }

    fn empty(&mut self, page: Page, title: &str, detail: &str, color: u32) {
        self.circle(OPEN_W / 2.0, 24.0, 19.0, TILE, 1.0);
        match page {
            Page::Shelf => self.folder(OPEN_W / 2.0, 24.0, 1.15, color),
            Page::Notices => self.bell(OPEN_W / 2.0, 24.0, 1.15, color),
            _ => self.clipboard_icon(OPEN_W / 2.0, 24.0, 1.15, color),
        }
        self.aligned(title, OPEN_W / 2.0, 57.0, 14.0, Weight::Bold, WHITE, 320.0, 0.5);
        self.aligned(
            detail,
            OPEN_W / 2.0,
            77.0,
            12.5,
            Weight::Regular,
            GREY,
            320.0,
            0.5,
        );
    }

    fn row(&mut self, i: usize, label: &str, x: f32, glow: f32, room: f32) {
        let y = ROW_H * i as f32;
        self.tint(10.0, y + 1.0, OPEN_W - 20.0, ROW_H - 2.0, 10.0, RAISED, glow);
        self.text(label, x, y + ROW_H / 2.0, 13.0, Weight::Regular, WHITE, room);
    }

    /// Shows where the visible rows are in a longer list.
    fn scrollbar(&mut self, rows: usize, total: usize, height: f32) {
        if total > rows {
            let track = height - 8.0;
            let h = track * rows as f32 / total as f32;
            let y = 4.0 + track * self.state.first_row() as f32 / total as f32;
            self.fill(OPEN_W - 7.0, y, 3.0, h, 1.5, DIM);
        }
    }

    /// A file's picture around a point, whole and never larger than it is.
    fn picture(&mut self, image: &Image, x: f32, y: f32, k: f32) {
        let s = self.frame.scale;
        let (w, h) = (image.w as f32, image.h as f32);
        let fit = (THUMB.0 * s / w).min(THUMB.1 * s / h).min(1.0) * k;
        let (w, h, at) = (w * fit, h * fit, self.at((x, y)));
        // On whole pixels it stays as sharp as it came.
        let r = Rect::new((at.0 - w / 2.0).round(), (at.1 - h / 2.0).round(), w, h);
        // Previews get soft corners. Icons bring their own outline.
        let radius = if image.opaque() { 5.0 * s } else { 0.0 };
        self.canvas.image(image, r, radius, 1.0);
    }

    /// A sheet of paper in the colour of its kind, until the picture is ready.
    fn sheet(&mut self, name: &str, x: f32, y: f32, k: f32) {
        let (w, h) = (36.0 * k, 46.0 * k);
        self.fill(x - w / 2.0, y - h / 2.0, w, h, 6.0, file_color(name));
        for (line, end) in [(-2.0, 9.0), (6.0, 9.0), (14.0, 3.0)] {
            let y = y + line * k;
            self.line((x - 9.0 * k, y), (x + end * k, y), 2.4 * k, 0xb300_0000);
        }
    }

    fn shelf(&mut self, items: usize) {
        if items == 0 {
            return if self.state.dragging {
                self.empty(
                    Page::Shelf,
                    "Drop to keep it here",
                    "The file itself stays where it is",
                    GREEN,
                )
            } else {
                self.empty(
                    Page::Shelf,
                    "Drop files here",
                    "Then drag them out wherever you need them",
                    GREY,
                )
            };
        }
        for i in 0..items {
            let Some(path) = self.state.file(i) else { break };
            let name = path
                .trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(path);
            let remove = self.glow(Action::ShelfRemove(i));
            let glow = remove.max(self.glow(Action::ShelfOpen(i)));
            let (x, y) = tile(i);
            self.tint(x + 1.0, y, TILE_W - 2.0, TILE_H - 2.0, 12.0, RAISED, glow);
            let (middle, center) = (x + TILE_W / 2.0, y + 35.0);
            let k = self.press(Action::ShelfOpen(i));
            match self.state.thumb(path) {
                Some(image) => self.picture(image, middle, center, k),
                None => self.sheet(name, middle, center, k),
            }
            self.aligned(
                name,
                middle,
                y + 73.0,
                11.0,
                Weight::Regular,
                WHITE,
                TILE_W - 10.0,
                0.5,
            );
            if glow > 0.0 {
                let (x, y) = (x + TILE_W - 12.0, y + 11.0);
                let color = if remove > 0.0 { RED } else { DIM };
                self.circle(x, y, 8.0, color, 1.0);
                self.cross(x, y, 2.8, 1.5, WHITE);
            }
        }
        let shown = items.div_ceil(SHELF_COLUMNS);
        let total = self.state.shelf.len().div_ceil(SHELF_COLUMNS);
        self.scrollbar(shown, total, shown as f32 * TILE_H);
    }

    fn clipboard(&mut self, rows: usize) {
        if rows == 0 {
            return self.empty(
                Page::Clipboard,
                "Nothing copied yet",
                "Text you copy shows up here",
                GREY,
            );
        }
        self.heading("Clipboard", Action::ForgetClips);
        for i in 0..rows {
            let Some(clip) = self.state.clips.get(self.state.first_row() + i) else {
                break;
            };
            // Only the start is visible, so do not lay out a whole document.
            let start: String = clip.trim_start().chars().take(80).collect();
            let line = start.split_whitespace().collect::<Vec<_>>().join(" ");
            self.row(i, &line, 22.0, self.glow(Action::ClipCopy(i)), 312.0);
        }
        self.scrollbar(rows, self.state.clips.len(), rows as f32 * ROW_H);
    }

    /// A sheet with a pen.
    /// Three lines, each ticked off.
    fn note_icon(&mut self, x: f32, y: f32, u: f32, color: u32) {
        let w = 1.4 * u;
        for n in [-1.0, 0.0, 1.0] {
            let y = y + 4.7 * n * u;
            self.line((x - 7.4 * u, y + 0.2 * u), (x - 5.8 * u, y + 1.5 * u), w, color);
            self.line((x - 5.8 * u, y + 1.5 * u), (x - 3.0 * u, y - 1.7 * u), w, color);
            self.line((x - 0.4 * u, y), (x + 7.4 * u, y), w, color);
        }
    }

    fn notes(&mut self, body: Body) {
        let notes = &self.state.notes;
        self.fill(GROUP_X, 0.0, OPEN_W - GROUP_X * 2.0, 30.0, 10.0, TILE);
        for (plain, label) in [(false, "To-do"), (true, "Notes")] {
            self.segment(
                note_tab(plain),
                label,
                Action::PlainNotes(plain),
                body.plain == plain,
            );
        }
        self.y += BAR_H;

        let height = field_height(body.lines);
        self.fill(GROUP_X, 0.0, OPEN_W - GROUP_X * 2.0, height, 12.0, TILE);
        let light = if notes.writing {
            0.09
        } else {
            0.06 * self.glow(Action::Write)
        };
        self.tint(GROUP_X, 0.0, OPEN_W - GROUP_X * 2.0, height, 12.0, WHITE, light);
        let middle = FIELD_PAD / 2.0 + TEXT_H / 2.0;
        let color = if notes.writing { BLUE } else { GREY };
        self.line((21.5, middle), (32.5, middle), 1.8, color);
        self.line((27.0, middle - 5.5), (27.0, middle + 5.5), 1.8, color);
        if notes.field.text.is_empty() {
            let hint = if body.plain {
                "Write a note"
            } else {
                "Add something to do"
            };
            self.text(hint, FIELD_X, middle, 13.0, Weight::Regular, GREY, FIELD_W);
        }
        for (i, line) in notes.field.lines.iter().enumerate() {
            let y = middle + TEXT_H * i as f32;
            self.text(line, FIELD_X, y, 13.0, Weight::Regular, WHITE, FIELD_W + 8.0);
        }
        if notes.writing {
            let (line, x) = notes.field.at;
            self.fill(
                FIELD_X + x,
                FIELD_PAD / 2.0 + TEXT_H * line as f32 + 0.5,
                1.6,
                16.0,
                0.8,
                BLUE,
            );
        }
        self.y += height + 4.0;

        if body.items == 0 {
            let hint = if body.plain {
                "Your notes show up here"
            } else {
                "Nothing to do"
            };
            self.aligned(
                hint,
                OPEN_W / 2.0,
                HINT_H / 2.0,
                12.5,
                Weight::Regular,
                GREY,
                320.0,
                0.5,
            );
            return;
        }
        for i in 0..body.items {
            let Some(note) = self.state.note(i).and_then(|n| notes.all.get(n)) else {
                break;
            };
            let (open, remove) = (Action::NoteOpen(i), Action::NoteRemove(i));
            let done = note.done == Some(true);
            let glow = self.glow(open).max(self.glow(remove));
            let start: String = note.text.chars().take(80).collect();
            let line = start.split_whitespace().collect::<Vec<_>>().join(" ");
            let x = if body.plain { 22.0 } else { FIELD_X };
            let y = ROW_H * i as f32;
            let middle = y + ROW_H / 2.0;
            self.tint(10.0, y + 1.0, OPEN_W - 20.0, ROW_H - 2.0, 10.0, RAISED, glow);
            let color = if done { GREY } else { WHITE };
            self.text(&line, x, middle, 13.0, Weight::Regular, color, OPEN_W - 48.0 - x);
            if let Some(done) = note.done {
                self.tick(27.0, middle, done, open);
            }
            if glow > 0.0 {
                self.cross(OPEN_W - 26.0, middle, 3.6, 1.6, self.lit(GREY, remove));
            }
        }
        self.scrollbar(body.items, notes.listed().count(), body.items as f32 * ROW_H);
    }

    /// One screen in its own proportions, on a stand.
    fn screen(&mut self, i: usize, of: usize) {
        let Some(&shape) = self.state.screens.get(i) else {
            return;
        };
        let (r, k) = (screen(i, of), self.press(Action::Screen(i)));
        let (x, y) = (r.x + r.w / 2.0, r.y + 21.0);
        // As large as fits, whether it stands or lies.
        let h = (46.0 / shape).min(30.0) * k;
        let w = h * shape;
        let chosen = self.state.chosen.get(i) == Some(&true);
        let (ink, light) = if chosen {
            (WHITE, 0.3)
        } else {
            (self.lit(GREY, Action::Screen(i)), 0.08)
        };
        self.tint(x - w / 2.0, y - h / 2.0, w, h, 3.5, WHITE, light);
        self.outline(x - w / 2.0, y - h / 2.0, w, h, 3.5, 1.5, ink);
        let foot = y + h / 2.0 + 4.0 * k;
        self.line((x, y + h / 2.0), (x, foot), 1.5, ink);
        self.line((x - 5.0 * k, foot), (x + 5.0 * k, foot), 1.5, ink);
        let number = (i + 1).to_string();
        self.aligned(&number, x, y, 12.0, Weight::Bold, ink, 20.0, 0.5);
    }

    fn settings(&mut self, body: Body) {
        if body.tab.is_none() {
            for (i, (tab, label, color)) in TABS.into_iter().enumerate() {
                self.tab_tile(tab_tile(i), tab, label, color);
            }
        }
        self.settings_lines(body);
    }

    /// One part of the settings among all of them.
    fn tab_tile(&mut self, r: Rect, tab: Tab, label: &str, color: u32) {
        let action = Action::Tab(Some(tab));
        let shrink = (1.0 - self.press(action)) * 20.0;
        let (w, h) = (r.w - shrink * 2.0, r.h - shrink * 2.0);
        self.fill(r.x + shrink, r.y + shrink, w, h, GROUP_R, TILE);
        let glow = 0.09 * self.glow(action);
        self.tint(r.x + shrink, r.y + shrink, w, h, GROUP_R, WHITE, glow);
        let (x, y) = (r.x + r.w / 2.0, r.y + 34.0);
        let side = 38.0 * self.press(action);
        self.fill(x - side / 2.0, y - side / 2.0, side, side, side * 0.29, color);
        self.tab_icon(tab, x, y, 1.35);
        if tab == Tab::Updates && matches!(self.state.links.updates, Updates::Found(_)) {
            self.circle(x + 18.0, y - 18.0, 5.0, RED, 1.0);
        }
        let y = r.y + 68.0;
        self.aligned(label, x, y, 12.5, Weight::Regular, WHITE, r.w - 8.0, 0.5);
    }

    fn tab_icon(&mut self, tab: Tab, x: f32, y: f32, u: f32) {
        match tab {
            // A drop of paint.
            Tab::Look => {
                self.circle(x, y + 1.8 * u, 4.6 * u, WHITE, 1.0);
                let tip = [(x - 4.2 * u, y), (x, y - 6.6 * u), (x + 4.2 * u, y)];
                self.polygon(&tip, 0.4 * u, WHITE);
            }
            // A screen with the island on it.
            Tab::Place => {
                let (w, h) = (14.0 * u, 10.6 * u);
                self.outline(x - w / 2.0, y - h / 2.0, w, h, 2.4 * u, 1.5 * u, WHITE);
                self.fill(x - 2.8 * u, y - h / 2.0, 5.6 * u, 3.6 * u, 1.4 * u, WHITE);
            }
            Tab::Features => self.sliders(x, y, u, WHITE),
            Tab::Claude => self.spark(x, y, u, WHITE),
            // A gear wheel.
            Tab::General => {
                self.outline(
                    x - 4.4 * u,
                    y - 4.4 * u,
                    8.8 * u,
                    8.8 * u,
                    4.4 * u,
                    2.2 * u,
                    WHITE,
                );
                for i in 0..8 {
                    let (sin, cos) = (std::f32::consts::FRAC_PI_4 * i as f32).sin_cos();
                    let (a, b) = (4.4 * u, 6.0 * u);
                    let (from, to) = ((x + cos * a, y + sin * a), (x + cos * b, y + sin * b));
                    self.line(from, to, 2.0 * u, WHITE);
                }
            }
            Tab::Updates => self.tray(x, y, u, WHITE),
        }
    }

    /// The lines of the settings, or of those that belong to one page.
    fn settings_lines(&mut self, body: Body) {
        let (rows, _) = settings_rows(body);
        for group in rows.split(|(row, _)| !row.grouped()).filter(|g| !g.is_empty()) {
            let h = group.iter().map(|(row, _)| row.height()).sum();
            let (x, y) = (GROUP_X, group[0].1);
            self.fill(x, y, OPEN_W - x * 2.0, h, GROUP_R, TILE);
            for (row, y) in &group[1..] {
                let (x, s) = (row.indent(), self.frame.scale);
                // One pixel, however large the screen shows things.
                self.tint(x, *y, OPEN_W - GROUP_X - x, 1.0 / s, 0.0, WHITE, 0.09);
            }
        }
        let top = self.y;
        for (row, y) in rows {
            self.y = top + y;
            match row {
                Row::Styles => self.styles(),
                Row::Choice(choice) => self.choice(choice),
                Row::Screens => {
                    self.text("Screens", EDGE, 27.0, 13.0, Weight::Regular, WHITE, 100.0);
                    for i in 0..body.screens {
                        self.screen(i, body.screens);
                    }
                }
                Row::Agent(agent) => self.assistant(agent),
                Row::Back(agent) => self.back(agent.product(), Action::Assistant(None)),
                Row::BackTo(tab) => {
                    let title = TABS.into_iter().find(|t| t.0 == tab).map_or("", |t| t.1);
                    self.back(title, Action::Tab(None));
                }
                Row::BackFrom(list) => {
                    let title = match list {
                        List::Music => "Music settings",
                        List::Apps => "Notification settings",
                        List::Clips => "Clipboard settings",
                    };
                    self.back(title, Action::List(None));
                }
                Row::App(i) => self.app(i),
                Row::ListNote(List::Apps) => {
                    let empty = self.state.apps.is_empty();
                    self.explain(if empty {
                        ["Apps show up here with their first notification.", ""]
                    } else {
                        [
                            "Click an app to keep it off the island. Windows still",
                            "shows its own pop-ups unless you turn those off there.",
                        ]
                    });
                }
                Row::ListNote(List::Music) => self.explain([
                    "The pill is the small cover at the top of the screen",
                    "while something plays.",
                ]),
                Row::ListNote(List::Clips) => self.explain([
                    "The texts are kept encrypted on this computer and are",
                    "never sent anywhere.",
                ]),
                Row::Profile(i) => self.profile(i),
                Row::Find => self.add("Add a profile...", Action::FindProfile),
                Row::Updates => self.updates(),
                Row::Startup => self.startup(),
                Row::Switch(choice) => self.yes_or_no(choice),
                Row::Hue => self.hues(),
                Row::Feature(feature) => self.feature(feature, body.features.on(feature)),
                Row::Note(agent) => self.note(agent),
                Row::Gap => {}
            }
        }
        if let Some(agent) = body.assistant {
            self.y = top + BACK_H;
            let total = self.state.profiles(agent).count();
            self.scrollbar(body.items, total, body.items as f32 * PROFILE_H);
        }
        if body.list == Some(List::Apps) {
            self.y = top + BACK_H + CHOICE_H * 2.0 + GAP;
            let total = self.state.apps.len();
            self.scrollbar(body.items, total, body.items as f32 * PROFILE_H);
        }
        self.y = top;
    }

    /// Lights up a line that is one large button.
    fn highlight(&mut self, height: f32, action: Action) {
        let (r, glow) = (line(height), self.glow(action));
        self.tint(
            r.x + 3.0,
            3.0,
            r.w - 6.0,
            r.h - 6.0,
            GROUP_R - 3.0,
            WHITE,
            0.09 * glow,
        );
    }

    /// A white sign on a coloured tile.
    fn badge(&mut self, middle: f32, color: u32) -> (f32, f32) {
        self.fill(EDGE, middle - ICON_W / 2.0, ICON_W, ICON_W, 7.5, color);
        (EDGE + ICON_W / 2.0, middle)
    }

    /// The app's own icon, in place of a badge.
    fn logo(&mut self, middle: f32) {
        // Its drawing is 1024 wide: left, top, width, height, corner and colour.
        let k = ICON_W / 1024.0;
        for (x, y, w, h, r, color) in [
            (0.0, 0.0, 1024.0, 1024.0, 295.0, 0xff0b_4d9e),
            (142.0, 190.0, 740.0, 644.0, 206.0, 0xff2a_a0f8),
            (230.0, 252.0, 564.0, 408.0, 160.0, 0xff7e_d8f6),
            (318.0, 314.0, 388.0, 164.0, 82.0, WHITE),
        ] {
            let top = middle - ICON_W / 2.0;
            self.fill(EDGE + x * k, top + y * k, w * k, h * k, r * k, color);
        }
    }

    fn chevron(&mut self, x: f32, y: f32, way: f32, color: u32) {
        self.line((x - 2.2 * way, y - 4.4), (x + 2.2 * way, y), 1.8, color);
        self.line((x + 2.2 * way, y), (x - 2.2 * way, y + 4.4), 1.8, color);
    }

    fn assistant(&mut self, agent: Agent) {
        let action = Action::Assistant(Some(agent));
        self.highlight(AGENT_H, action);
        let middle = AGENT_H / 2.0;
        let (x, y) = self.badge(
            middle,
            if agent == Agent::Claude {
                CLAUDE
            } else {
                CODEX_TILE
            },
        );
        self.agent_icon(agent, x, y, 1.05, WHITE);
        self.text(
            agent.product(),
            LABEL_X,
            middle,
            13.0,
            Weight::Regular,
            WHITE,
            120.0,
        );
        let mut on = self.state.profiles(agent).filter(|p| p.connected);
        let status = match (on.next(), on.count()) {
            (None, _) => "Off".into(),
            (Some(one), 0) => one.name.clone(),
            (Some(_), more) => format!("{} profiles", more + 1),
        };
        let edge = OPEN_W - EDGE;
        self.aligned(
            &status,
            edge - 13.0,
            middle,
            13.0,
            Weight::Regular,
            GREY,
            130.0,
            1.0,
        );
        let color = self.lit(GREY, action);
        self.chevron(edge - 2.0, middle, 1.0, color);
    }

    /// Leads back to the page before.
    fn back(&mut self, title: &str, action: Action) {
        let color = self.lit(GREY, action);
        let y = BACK_H / 2.0 - 3.0;
        self.chevron(EDGE - 3.0, y, -1.0, color);
        self.text(title, EDGE + 8.0, y, 13.5, Weight::Bold, WHITE, 200.0);
    }

    fn app(&mut self, i: usize) {
        let Some(app) = self.state.app(i) else { return };
        self.highlight(PROFILE_H, Action::App(i));
        let y = PROFILE_H / 2.0;
        self.tick(EDGE + 9.0, y, !app.muted, Action::App(i));
        let color = if app.muted { GREY } else { WHITE };
        self.text(&app.name, PROFILE_X, y, 13.0, Weight::Regular, color, 270.0);
    }

    /// A round mark that is filled when something is chosen.
    fn tick(&mut self, x: f32, y: f32, on: bool, action: Action) {
        let k = self.press(action);
        if on {
            self.circle(x, y, 9.0 * k, GREEN, 1.0);
            self.line((x - 3.8, y + 0.2), (x - 1.0, y + 3.0), 1.9, WHITE);
            self.line((x - 1.0, y + 3.0), (x + 4.0, y - 3.2), 1.9, WHITE);
        } else {
            let (r, color) = (8.3 * k, self.lit(GREY, action));
            self.outline(x - r, y - r, r * 2.0, r * 2.0, r, 1.4, color);
        }
    }

    fn profile(&mut self, i: usize) {
        let Some(profile) = self.state.profile(i) else {
            return;
        };
        let action = Action::Connect(i);
        self.highlight(PROFILE_H, action);
        let y = PROFILE_H / 2.0;
        self.tick(EDGE + 9.0, y, profile.connected, action);
        self.text(&profile.name, PROFILE_X, y, 13.0, Weight::Regular, WHITE, 120.0);
        let mut edge = OPEN_W - EDGE;
        if profile.added {
            let action = Action::ForgetProfile(i);
            let color = self.lit(GREY, action);
            self.cross(edge - 4.0, y, 3.6 * self.press(action), 1.5, color);
            edge -= 18.0;
        }
        let room = edge - PROFILE_X - 128.0;
        self.aligned(&profile.folder, edge, y, 11.5, Weight::Regular, GREY, room, 1.0);
    }

    /// The last row of a list, which makes it longer.
    fn add(&mut self, label: &str, action: Action) {
        self.highlight(PROFILE_H, action);
        let (x, y) = (EDGE + 9.0, PROFILE_H / 2.0);
        let r = 5.0 * self.press(action);
        self.line((x - r, y), (x + r, y), 1.7, BLUE);
        self.line((x, y - r), (x, y + r), 1.7, BLUE);
        self.text(label, PROFILE_X, y, 13.0, Weight::Regular, BLUE, 200.0);
    }

    fn note(&mut self, agent: Agent) {
        let second = match agent {
            Agent::Claude => "Restart sessions that are already open.",
            Agent::Codex => "Codex asks once if you trust the island.",
        };
        let first = "Click a profile to connect it. A copy of its settings is kept.";
        self.explain([first, second]);
    }

    fn explain(&mut self, [first, second]: [&str; 2]) {
        for (text, y) in [(first, 15.0), (second, 30.0)] {
            self.text(text, EDGE, y, 11.0, Weight::Regular, GREY, OPEN_W - EDGE * 2.0);
        }
    }

    /// One of several answers side by side.
    fn segment(&mut self, r: Rect, label: &str, action: Action, chosen: bool) {
        if chosen {
            self.fill(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0, 7.5, DIM);
        }
        let color = if chosen { WHITE } else { self.lit(GREY, action) };
        let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        self.aligned(label, x, y, 12.5, Weight::Regular, color, r.w - 8.0, 0.5);
    }

    fn styles(&mut self) {
        let look = self.state.look;
        self.text("Look", EDGE, 16.0, 13.0, Weight::Regular, WHITE, 120.0);
        // The name follows the pointer, since a swatch alone does not say it.
        let named = match self.frame.pointer {
            Some(Action::Style(style)) => style,
            _ => look.style,
        };
        let edge = OPEN_W - EDGE;
        self.aligned(named.name(), edge, 16.0, 12.5, Weight::Regular, GREY, 180.0, 1.0);
        for (i, style) in STYLES.into_iter().enumerate() {
            let (x, y) = swatch(i);
            let k = self.press(Action::Style(style));
            self.swatch(style, x, y, 10.5 * k);
            let ring = if style == look.style {
                1.0
            } else {
                0.4 * self.glow(Action::Style(style))
            };
            if ring > 0.0 {
                let (r, s) = (self.rect(x - 14.0, y - 14.0, 28.0, 28.0), self.frame.scale);
                self.canvas.outline(r, 14.0 * s, 1.8 * s, WHITE, ring);
            }
        }
    }

    fn choice(&mut self, choice: Choice) {
        let look = self.state.look;
        let all = answer(0, 1);
        let middle = all.y + all.h / 2.0;
        let hint = choice == Choice::Place && look.manual();
        let y = middle - if hint { 7.0 } else { 0.0 };
        self.text(choice.label(), EDGE, y, 13.0, Weight::Regular, WHITE, 100.0);
        if hint {
            let y = middle + 8.0;
            self.text("Drag the island", EDGE, y, 11.0, Weight::Regular, GREY, 100.0);
        }
        self.fill(all.x, all.y, all.w, all.h, 9.0, TILE);
        let answers = choice.answers();
        for (i, label) in answers.iter().enumerate() {
            let action = Action::Choose(choice, i);
            self.segment(answer(i, answers.len()), label, action, look.answer(choice) == i);
        }
    }

    fn startup(&mut self) {
        let (action, on) = (Action::Startup, self.state.links.startup);
        self.highlight(AGENT_H, action);
        let middle = AGENT_H / 2.0;
        let (x, y) = self.badge(middle, GREEN);
        // The sign for power.
        let p = |t: f32| (x + 5.4 * t.sin(), y + 0.6 - 5.4 * t.cos());
        for n in 0..10 {
            let t = 0.65 + 0.4983 * n as f32;
            self.line(p(t), p(t + 0.4983), 1.7, WHITE);
        }
        self.line((x, y - 6.4), (x, y - 0.6), 1.7, WHITE);
        let label = "Start with Windows";
        self.text(label, LABEL_X, middle, 13.0, Weight::Regular, WHITE, 200.0);
        self.switch(middle, on, action);
    }

    fn yes_or_no(&mut self, choice: Choice) {
        let (action, on) = (Action::Switch(choice), self.state.look.yes(choice));
        self.highlight(CHOICE_H, action);
        let (x, middle) = (Row::Switch(choice).indent(), CHOICE_H / 2.0);
        self.text(choice.label(), x, middle, 13.0, Weight::Regular, WHITE, 220.0);
        self.switch(middle, on, action);
    }

    /// All colours side by side, to click or to drag along.
    fn hues(&mut self) {
        const FINE: usize = 4;
        let (w, h, y) = (OPEN_W - EDGE * 2.0, 14.0, HUE_H / 2.0);
        let (left, right) = (EDGE + h / 2.0, OPEN_W - EDGE - h / 2.0);
        for x in [left, right] {
            self.circle(x, y, h / 2.0, hue(0.0, 0.72, 0.95), 1.0);
        }
        let step = (right - left) / (HUES * FINE) as f32;
        for i in 0..HUES * FINE {
            let x = left + step * i as f32;
            // Each reaches under the next, so that no gap shows.
            let end = (x + step + 0.7).min(right);
            let color = hue(((x - EDGE) / w) * HUES as f32, 0.72, 0.95);
            self.fill(x, y - h / 2.0, end - x, h, 0.0, color);
        }
        let w = w / HUES as f32;
        let chosen = self.state.look.hue as f32;
        let x = EDGE + w * (chosen + 0.5);
        let x = x.clamp(EDGE + h / 2.0, OPEN_W - EDGE - h / 2.0);
        self.circle(x, y, 10.5, WHITE, 1.0);
        self.circle(x, y, 8.0, hue(chosen, 0.72, 0.95), 1.0);
    }

    /// At the end of a row.
    fn switch(&mut self, middle: f32, on: bool, action: Action) {
        let (x, y) = (OPEN_W - EDGE - 37.0, middle - 11.0);
        self.fill(x, y, 38.0, 22.0, 11.0, if on { GREEN } else { DIM });
        let knob = if on { x + 27.0 } else { x + 11.0 };
        self.circle(knob, middle, 9.0 * self.press(action), WHITE, 1.0);
    }

    fn feature(&mut self, feature: Feature, on: bool) {
        let action = Action::Feature(feature);
        self.highlight(ROW_H, action);
        let middle = ROW_H / 2.0;
        let (x, y) = self.badge(middle, feature_color(feature));
        self.feature_icon(feature, x, y, WHITE);
        self.text(
            feature.label(),
            LABEL_X,
            middle,
            13.0,
            Weight::Regular,
            WHITE,
            220.0,
        );
        self.switch(middle, on, action);
    }

    fn feature_icon(&mut self, feature: Feature, x: f32, y: f32, color: u32) {
        match feature {
            Feature::Music => {
                for (n, h) in [5.0, 12.0, 8.0, 3.6].into_iter().enumerate() {
                    self.fill(x - 6.6 + 3.8 * n as f32, y - h / 2.0, 1.9, h, 0.95, color);
                }
            }
            Feature::Shelf => self.folder(x, y, 0.95, color),
            Feature::Calls => self.phone(x, y, 0.95, 0.0, color),
            Feature::Clipboard => self.clipboard_icon(x, y, 0.95, color),
            Feature::Notes => self.note_icon(x, y, 0.95, color),
            Feature::Devices => self.source_icon(&Source::Power, x, y, 0.95, color),
            Feature::Assistants => self.spark(x, y, 0.95, color),
            Feature::Shortcuts => {
                self.outline(x - 7.5, y - 5.0, 15.0, 10.0, 2.4, 1.4, color);
                for n in 0..3 {
                    self.circle(x - 3.8 + 3.8 * n as f32, y - 1.6, 0.9, color, 1.0);
                }
                self.line((x - 3.0, y + 2.0), (x + 3.0, y + 2.0), 1.4, color);
            }
            Feature::Levels => self.speaker(x, y, 100, false, color),
            Feature::Notifications => self.bell(x, y, 0.95, color),
            Feature::Privacy => self.sensor(Sensor::Microphone, x, y, 0.95, color),
        }
    }

    fn updates(&mut self) {
        let links = &self.state.links;
        let title = concat!("Version ", env!("CARGO_PKG_VERSION"));
        let (detail, label) = match &links.updates {
            Updates::None => ("Looks for a new one every day".into(), "Check now"),
            Updates::Found(new) => (format!("Version {new} is ready"), "Update"),
            Updates::Installing => ("Installing the new version".into(), "Wait..."),
        };
        let middle = UPDATES_H / 2.0;
        self.logo(middle);
        let room = row_button().x - LABEL_X - 6.0;
        self.text(title, LABEL_X, middle - 8.5, 13.0, Weight::Regular, WHITE, room);
        self.text(&detail, LABEL_X, middle + 8.5, 11.5, Weight::Regular, GREY, room);
        self.button(row_button(), Action::CheckUpdate, label, false);
    }

    /// A small round sample of a style.
    fn swatch(&mut self, style: Style, x: f32, y: f32, r: f32) {
        let (top, bottom) = style.colors();
        match style {
            Style::Glass | Style::Frosted | Style::Clear => {
                // Something bright and something dark, seen through it.
                let share = match style {
                    Style::Glass => 0.22,
                    Style::Frosted => 0.45,
                    _ => 0.12,
                };
                self.circle(x, y, r, WHITE, share);
                self.line(
                    (x - r * 0.45, y + r * 0.2),
                    (x + r * 0.2, y - r * 0.45),
                    1.6,
                    WHITE,
                );
                if style == Style::Clear {
                    self.line((x - r * 0.1, y + r * 0.5), (x + r * 0.5, y - r * 0.1), 1.6, WHITE);
                }
            }
            Style::Own => {
                // The whole wheel, and in it the colour as it is now.
                for i in (0..HUES).step_by(2) {
                    let at = |i: usize| {
                        let (sin, cos) = (std::f32::consts::TAU * i as f32 / HUES as f32).sin_cos();
                        (x + sin * (r - 1.6), y - cos * (r - 1.6))
                    };
                    self.line(at(i), at(i + 2), 3.2, hue(i as f32, 0.72, 0.95));
                }
                let color = self.state.look.hue as f32;
                self.circle(x, y, r - 3.6, hue(color, 0.76, 0.60), 1.0);
            }
            Style::Picture => {
                self.circle(x, y, r, 0xff5e_8fd8, 1.0);
                let hill = [
                    (x - r * 0.72, y + r * 0.55),
                    (x - r * 0.1, y - r * 0.2),
                    (x + r * 0.72, y + r * 0.55),
                ];
                self.polygon(&hill, 1.0, 0xff2c_4a7a);
                self.circle(x + r * 0.35, y - r * 0.38, r * 0.2, WHITE, 1.0);
            }
            _ => {
                self.circle(x, y, r, bottom, 1.0);
                self.circle(x, y - r * 0.25, r * 0.6, top, 0.55);
            }
        }
        let (at, s) = (self.rect(x - r, y - r, r * 2.0, r * 2.0), self.frame.scale);
        self.canvas.outline(at, r * s, s, WHITE, 0.22);
    }
}

fn file_color(name: &str) -> u32 {
    let kind = name.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
    match kind.as_str() {
        "pdf" => RED,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "heic" => BLUE,
        "mp4" | "mov" | "mkv" | "mp3" | "wav" | "m4a" => 0xffbf_5af2,
        "xls" | "xlsx" | "csv" => GREEN,
        "zip" | "rar" | "7z" | "exe" | "msi" => ORANGE,
        _ => 0xffc7_c7cc,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::Features;
    use crate::state::{NOTICE_ROWS, PROFILE_ROWS};

    struct Blocks;
    impl Rasterize for Blocks {
        fn line(&mut self, text: &str, px: f32, _: Weight, max: f32) -> Mask {
            let w = (text.chars().count() as f32 * px / 2.0).min(max) as usize;
            let h = px as usize;
            Mask {
                w,
                h,
                a: vec![255; w * h],
            }
        }
    }

    fn open(alert: bool, page: Page, items: usize) -> Shape {
        let home = page == Page::Home;
        let body = Body {
            page,
            items,
            track: home,
            screens: if page == Page::Settings { 2 } else { 0 },
            tab: Some(Tab::Look),
            assistant: None,
            added: 0,
            lines: if page == Page::Notes { 2 } else { 0 },
            plain: false,
            list: None,
            opened: None,
            own: false,
            call: (page == Page::Call).then_some(Talk {
                asks: false,
                deafens: true,
                leaves: true,
            }),
            features: Features::default(),
        };
        Shape::Open {
            alert: alert.then_some(Card::Plain),
            body: Some(body),
        }
    }

    /// A state with a card in front, laid out.
    fn asking(ask: Ask) -> (State, Shape) {
        let mut state = State::default();
        let event = crate::claude::Event {
            kind: crate::claude::Kind::Permission {
                tool: String::new(),
                key: 0,
            },
            ask: Some(ask),
            reply: 1,
            ..Default::default()
        };
        state.claude(event, 0, false);
        state.tick(0);
        lay_out(&mut state, &mut Lines::new(Blocks));
        let shape = state.shape(1);
        (state, shape)
    }

    fn largest_question() -> Ask {
        let question = Question {
            text: "word ".repeat(99),
            options: vec![("Label".into(), "Detail".into()); 4],
            multi: true,
        };
        Ask::Questions(vec![question; 2])
    }

    fn message() -> Ask {
        Ask::Next("word ".repeat(900))
    }

    fn largest_permit() -> Ask {
        Ask::Permit {
            about: "Do it".into(),
            text: "word ".repeat(300),
            always: Some("word *".into()),
        }
    }

    #[test]
    fn cards_fit_and_can_be_clicked() {
        let (mut state, shape) = asking(largest_question());
        state.act(Action::Pick(0), 1_000);
        state.act(Action::Continue, 1_000);
        lay_out(&mut state, &mut Lines::new(Blocks));
        let second = state.shape(1);
        assert!(matches!(
            second,
            Shape::Open {
                alert: Some(Card::Question { back: true, .. }),
                ..
            }
        ));
        let permit = asking(largest_permit()).1;
        let mut tall = Vec::new();
        for (ask, field) in [(largest_question(), 3), (largest_permit(), 3), (message(), 3)] {
            let (mut state, _) = asking(ask);
            state.act(Action::Reply, 1_000);
            state.write(&"word\n".repeat(field));
            lay_out(&mut state, &mut Lines::new(Blocks));
            tall.push(state.shape(1));
        }
        for shape in [shape, second, permit].into_iter().chain(tall) {
            let (w, h) = size(shape);
            // With the room above a floating island.
            assert!(h + 12.0 <= BACKDROP.1, "{h} is higher than a backdrop");
            let all = targets(shape);
            for (i, (r, action)) in all.iter().enumerate() {
                assert!(r.x >= 0.0 && r.x + r.w <= w && r.y + r.h <= h, "{action:?}");
                for (other, b) in &all[..i] {
                    let apart = r.y >= other.y + other.h || other.y >= r.y + r.h;
                    let beside = r.x >= other.x + other.w || other.x >= r.x + r.w;
                    let close = matches!(b, Action::DismissAlert | Action::Send);
                    assert!(apart || beside || close, "{action:?} covers {b:?}");
                }
            }
        }
    }

    #[test]
    fn text_is_broken_between_words_and_says_when_it_is_cut() {
        let mut lines = Lines::new(Blocks);
        // Every letter is 5 wide.
        let mut wrap = |s: &str, count| lines.wrap(s, 10.0, Weight::Regular, 50.0, count);
        assert_eq!(wrap("one two three four", 9), ["one two", "three four"]);
        assert_eq!(wrap("a\n\n  b\n", 9), ["a", "", "  b"]);
        assert_eq!(wrap("ééééééééééxx", 9), ["éééééééééé", "xx"]);
        assert_eq!(wrap("a\nb\nc", 2), ["a", MORE]);
        assert_eq!(wrap("", 9), [""]);
    }

    fn settings(tab: impl Into<Option<Tab>>) -> Shape {
        let Shape::Open { alert, body } = open(true, Page::Settings, 0) else {
            unreachable!()
        };
        let tab = tab.into();
        let body = body.map(|b| Body { tab, ..b });
        Shape::Open { alert, body }
    }

    fn profiles(items: usize) -> Shape {
        let Shape::Open { alert, body } = settings(Tab::Claude) else {
            unreachable!()
        };
        let body = body.map(|b| Body {
            items,
            assistant: Some(Agent::Claude),
            added: 1,
            ..b
        });
        Shape::Open { alert, body }
    }

    fn list(list: List, items: usize) -> Shape {
        let mut shape = open(true, list.page(), items);
        if let Shape::Open { body: Some(body), .. } = &mut shape {
            body.track = false;
            (body.list, body.items) = (Some(list), items);
        }
        shape
    }

    fn opened(heads: usize, lines: usize) -> Shape {
        let mut shape = open(true, Page::Notices, NOTICE_ROWS);
        if let Shape::Open { body: Some(body), .. } = &mut shape {
            body.opened = Some((heads, lines));
        }
        shape
    }

    fn own() -> Shape {
        let mut shape = settings(Tab::Look);
        if let Shape::Open { body: Some(body), .. } = &mut shape {
            body.own = true;
        }
        shape
    }

    fn frame(shape: Shape) -> Frame {
        Frame {
            shape,
            size: size(shape),
            scale: 1.5,
            now: 0,
            pointer: None,
            glow: 0.0,
            pressed: None,
            sink: 0.0,
            tab: 0.0,
            travel: 1.0,
            lively: true,
            only: None,
        }
    }

    #[test]
    fn every_shape_fits_its_margins() {
        let mut state = State::default();
        state.add_files(vec!["C:\\a\\file.txt".into()]);
        state.add_clip("hello".into());
        for shape in [
            Shape::Rest,
            Shape::Grip,
            Shape::MusicChip,
            Shape::AlertChip,
            Shape::Notice,
            open(true, Page::Home, 0),
            open(true, Page::Clipboard, 5),
            open(true, Page::Notes, 6),
            open(true, Page::Notes, 0),
            open(false, Page::Shelf, 1),
            open(false, Page::Notes, 0),
            Shape::Level,
            Shape::Privacy { both: true },
            Shape::Call { camera: true },
            open(true, Page::Call, 0),
            settings(Tab::Features),
            settings(Tab::Look),
            settings(Tab::Place),
            settings(Tab::Claude),
            settings(Tab::General),
            settings(Tab::Updates),
            settings(None),
            profiles(PROFILE_ROWS),
            open(true, Page::Notices, NOTICE_ROWS),
            open(true, Page::Notices, 0),
            opened(2, NOTICE_LINES),
            opened(1, 0),
            own(),
            Shape::Open {
                alert: Some(Card::Text {
                    heads: 2,
                    lines: NOTICE_LINES,
                }),
                body: None,
            },
            list(List::Apps, PROFILE_ROWS),
            list(List::Apps, 0),
            list(List::Music, 0),
            list(List::Clips, 0),
        ] {
            let (full, room) = (size(shape), margin(shape));
            // One pixel of slack around what the platform would allocate.
            let w = ((full.0 + room.0 * 2.0) * 1.5).ceil() as usize + 2;
            let h = ((full.1 + room.1) * 1.5).ceil() as usize + 1;
            let mut px = vec![0; w * h];
            let mut canvas = Canvas::new(w, h, &mut px);
            draw(&state, &frame(shape), None, &mut Lines::new(Blocks), &mut canvas);
            for y in 0..h {
                assert!(
                    px[y * w] >> 24 < 12 && px[y * w + w - 1] >> 24 < 12,
                    "{shape:?} is cut at a side"
                );
            }
            assert!(
                px[(h - 1) * w..].iter().all(|p| p >> 24 < 12),
                "{shape:?} is cut below"
            );
            assert_eq!(px[w / 2] >> 24, 255);
        }
    }

    #[test]
    fn a_transition_ends_exactly_at_the_new_shape() {
        let state = State::default();
        let shape = open(false, Page::Notes, 0);
        let render = |transition: Option<&mut Transition>| {
            let (w, h) = (620, 260);
            let mut px = vec![0; w * h];
            let mut canvas = Canvas::new(w, h, &mut px);
            draw(
                &state,
                &frame(shape),
                transition,
                &mut Lines::new(Blocks),
                &mut canvas,
            );
            px
        };
        for melt in [true, false] {
            let old = Image {
                w: 200,
                h: 40,
                px: vec![0xffff_ffff; 8000],
            };
            let mut t = Transition {
                melt,
                progress: 1.0,
                ..Transition::new(old, Shape::Rest, shape, None, 0.0, 1.5)
            };
            let (a, b) = (render(None), render(Some(&mut t)));
            let near =
                |a: &u32, b: &u32| (0..4).all(|i| (a >> (i * 8) & 255).abs_diff(b >> (i * 8) & 255) <= 1);
            assert!(a.iter().zip(&b).all(|(a, b)| near(a, b)));
        }
    }

    #[test]
    fn targets_are_inside_and_smaller_ones_win() {
        for shape in [
            open(true, Page::Home, 0),
            open(true, Page::Shelf, 8),
            open(false, Page::Notes, 0),
            Shape::Level,
            Shape::Privacy { both: true },
            Shape::Call { camera: true },
            open(true, Page::Call, 0),
            settings(Tab::Features),
            settings(Tab::Look),
            settings(Tab::Place),
            settings(Tab::Claude),
            settings(Tab::General),
            settings(Tab::Updates),
            settings(None),
            profiles(PROFILE_ROWS),
            open(true, Page::Notices, NOTICE_ROWS),
            open(true, Page::Notices, 0),
            opened(2, NOTICE_LINES),
            opened(1, 0),
            own(),
            Shape::Open {
                alert: Some(Card::Text {
                    heads: 2,
                    lines: NOTICE_LINES,
                }),
                body: None,
            },
            list(List::Apps, PROFILE_ROWS),
            list(List::Apps, 0),
            list(List::Music, 0),
            list(List::Clips, 0),
        ] {
            let (w, h) = size(shape);
            for (r, action) in targets(shape) {
                assert!(
                    r.x >= 0.0 && r.x + r.w <= w && r.y + r.h <= h,
                    "{action:?} in {shape:?}"
                );
            }
        }
        let hit = |x, y| {
            let all = targets(open(true, Page::Shelf, 4));
            all.into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a)
        };
        assert_eq!(hit(336.0, 34.0), Some(Action::DismissAlert));
        assert_eq!(hit(100.0, 34.0), Some(Action::OpenAlert));
        assert_eq!(hit(94.0, ALERT_H + 20.0), Some(Action::Show(Page::Shelf)));
        assert_eq!(hit(170.0, ALERT_H + TABS_H + 10.0), Some(Action::ShelfRemove(1)));
        assert_eq!(hit(140.0, ALERT_H + TABS_H + 40.0), Some(Action::ShelfOpen(1)));
    }

    /// Draws a change whole and in part, and compares.
    fn check(state: &State, shape: Shape, pointer: Action, only: Option<Rect>) {
        let (w, h) = (620, 560);
        let mut px = vec![0; w * h];
        let mut lines = Lines::new(Blocks);
        let mut render = |px: &mut [u32], glow, now, only| {
            let f = Frame {
                pointer: Some(pointer),
                glow,
                now,
                only,
                ..frame(shape)
            };
            draw(state, &f, None, &mut lines, &mut Canvas::new(w, h, px));
        };
        // Only one of the two changes: the light under the pointer, or the wave.
        let (glow, now) = if only.is_none() { (1.0, 0) } else { (0.0, 700) };
        render(&mut px, 0.0, 0, None);
        let before = px.clone();
        render(&mut px, glow, now, only.or(reach(shape, pointer)));
        let mut whole = vec![0; w * h];
        render(&mut whole, glow, now, None);
        assert!(px == whole, "{pointer:?} in {shape:?}");
        assert!(px != before, "{pointer:?} in {shape:?} changed nothing");
    }

    #[test]
    fn a_smaller_page_waits_for_the_pointer() {
        let all = Rect::new(500.0, 0.0, 360.0, 230.0);
        let small = Rect::new(500.0, 0.0, 360.0, 110.0);
        let tile = (800.0, 180.0);
        assert!(slipped(Some(all), small, tile));
        assert!(
            !slipped(Some(all), small, (800.0, 260.0)),
            "further away it closes"
        );
        assert!(
            !slipped(Some(small), small, (800.0, 111.0)),
            "the pointer left by itself"
        );
        assert!(!slipped(None, small, tile));
        let moved = Rect::new(1_000.0, 0.0, 360.0, 230.0);
        assert!(slipped(Some(all), moved, (900.0, 50.0)), "on the way to it");
    }

    #[test]
    fn a_partial_frame_matches_a_whole_one() {
        let mut state = State::default();
        state.track = Some(crate::state::Track {
            playing: true,
            ..Default::default()
        });
        let image = Image {
            w: 7,
            h: 5,
            px: (0..35).map(|i| 0xff00_0000 | (i * 0x03_0507)).collect(),
        };
        state.backdrop = Some(image.into());
        let (home, look) = (open(true, Page::Home, 0), open(false, Page::Settings, 0));
        (state.screens, state.chosen) = (vec![1.6, 1.8], vec![true, false]);
        let profile = |agent| crate::state::Profile {
            agent,
            file: "f".into(),
            name: "n".into(),
            folder: "d".into(),
            connected: true,
            added: true,
        };
        state.links.profiles = [Agent::Claude; 3].map(profile).to_vec();
        (state.tab, state.assistant) = (Some(Tab::Claude), Some(Agent::Claude));
        let (question, first) = asking(largest_question());
        let (permit, second) = asking(largest_permit());
        let (mut next, third) = asking(message());
        next.act(Action::Reply, 1_000);
        next.write("Go on");
        lay_out(&mut next, &mut Lines::new(Blocks));
        for (state, shape, pointer) in [
            (&question, first, Action::Pick(1)),
            (&permit, second, Action::Allow),
            (&permit, second, Action::Always),
            (&permit, second, Action::Reply),
            (&next, third, Action::Send),
        ] {
            check(state, shape, pointer, None);
        }
        for (shape, pointer, only) in [
            (look, Action::Style(Style::Plum), None),
            (settings(Tab::Place), Action::Screen(1), None),
            (settings(Tab::Claude), Action::Assistant(Some(Agent::Codex)), None),
            (profiles(3), Action::Connect(2), None),
            (profiles(3), Action::ForgetProfile(0), None),
            (profiles(3), Action::FindProfile, None),
            (settings(Tab::Updates), Action::CheckUpdate, None),
            (settings(None), Action::Tab(Some(Tab::Updates)), None),
            (settings(Tab::General), Action::Startup, None),
            (home, Action::PlayPause, None),
            (home, Action::List(Some(List::Music)), None),
            (home, Action::PlayPause, wave_spot(home)),
            (Shape::MusicChip, Action::Next, wave_spot(Shape::MusicChip)),
        ] {
            check(&state, shape, pointer, only);
        }
    }
}
