//! Turns the state into pixels. Sizes are in logical units and multiplied by the
//! screen's scale when drawn.

use crate::canvas::{Canvas, Mask, Rect};
use crate::state::{Action, Body, Page, Run, Shape, State, Tone, countdown};

const OPEN_W: f32 = 360.0;
const ALERT_H: f32 = 66.0;
const TABS_H: f32 = 38.0;
const PLAYER_H: f32 = 74.0;
const MEETING_H: f32 = 48.0;
const FOCUS_H: f32 = 74.0;
const EMPTY_H: f32 = 64.0;
const ROW_H: f32 = 30.0;
const LIST_PAD: f32 = 8.0;
const PAD: f32 = 14.0;

const BACKGROUND: u32 = 0xff0b_0b0d;
const WHITE: u32 = 0xffff_ffff;
const GREY: u32 = 0xff9a_9aa2;
const DIM: u32 = 0xff4a_4a50;
const TILE: u32 = 0xff26_262b;
const ORANGE: u32 = 0xffe0_8a5c;
const GREEN: u32 = 0xff5f_cf8a;
const BLUE: u32 = 0xff6a_a8f7;
const RED: u32 = 0xffee_6a62;

const PAGES: [Page; 4] = [Page::Home, Page::Shelf, Page::Clipboard, Page::Focus];

fn tone_color(tone: Tone) -> u32 {
    match tone {
        Tone::Ask => ORANGE,
        Tone::Good => GREEN,
        Tone::Info => BLUE,
        Tone::Bad => RED,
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
            if self.cache.len() == 16 {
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
}

fn body_height(body: Body) -> f32 {
    TABS_H
        + match body.page {
            Page::Home => PLAYER_H + if body.meeting { MEETING_H } else { 0.0 },
            Page::Focus => FOCUS_H,
            _ if body.rows == 0 => EMPTY_H,
            _ => body.rows as f32 * ROW_H + LIST_PAD,
        }
}

pub fn size(shape: Shape) -> (f32, f32) {
    match shape {
        Shape::Rest => (72.0, 6.0),
        Shape::MusicChip => (190.0, 28.0),
        Shape::FocusChip => (92.0, 28.0),
        Shape::AlertChip | Shape::MeetingChip => (216.0, 28.0),
        Shape::Open { alert, body } => (
            OPEN_W,
            if alert { ALERT_H } else { 0.0 } + body.map_or(0.0, body_height),
        ),
    }
}

/// The clickable parts, relative to the island's top left corner. Earlier ones win.
pub fn targets(shape: Shape) -> Vec<(Rect, Action)> {
    let Shape::Open { alert, body } = shape else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut top = 0.0;
    if alert {
        out.push((Rect::new(OPEN_W - 40.0, 14.0, 32.0, 40.0), Action::DismissAlert));
        out.push((Rect::new(0.0, 0.0, OPEN_W, ALERT_H), Action::OpenAlert));
        top = ALERT_H;
    }
    let Some(body) = body else { return out };
    for (i, page) in PAGES.into_iter().enumerate() {
        out.push((
            Rect::new(PAD - 6.0 + 36.0 * i as f32, top + 5.0, 36.0, 30.0),
            Action::Show(page),
        ));
    }
    top += TABS_H;
    match body.page {
        Page::Home => {
            for (i, action) in [Action::Previous, Action::PlayPause, Action::Next]
                .into_iter()
                .enumerate()
            {
                out.push((Rect::new(232.0 + 38.0 * i as f32, top + 14.0, 38.0, 38.0), action));
            }
            if body.meeting {
                out.push((
                    Rect::new(OPEN_W - 70.0, top + PLAYER_H + 6.0, 56.0, 28.0),
                    Action::Join,
                ));
            }
        }
        Page::Focus => {
            out.push((Rect::new(118.0, top + 14.0, 34.0, 38.0), Action::FocusShorter));
            out.push((Rect::new(152.0, top + 14.0, 34.0, 38.0), Action::FocusLonger));
            out.push((Rect::new(196.0, top + 19.0, 72.0, 28.0), Action::FocusToggle));
            out.push((Rect::new(274.0, top + 19.0, 72.0, 28.0), Action::FocusReset));
        }
        Page::Shelf | Page::Clipboard => {
            for i in 0..body.rows {
                let row = Rect::new(8.0, top + ROW_H * i as f32, OPEN_W - 16.0, ROW_H);
                if body.page == Page::Shelf {
                    out.push((
                        Rect {
                            x: OPEN_W - 40.0,
                            w: 32.0,
                            ..row
                        },
                        Action::ShelfRemove(i),
                    ));
                    out.push((row, Action::ShelfOpen(i)));
                } else {
                    out.push((row, Action::ClipCopy(i)));
                }
            }
        }
    }
    out
}

/// How one frame should look.
pub struct Frame {
    pub shape: Shape,
    /// Current size in logical units, which differs from the shape's own size
    /// during an animation.
    pub size: (f32, f32),
    /// How visible the content is.
    pub fade: f32,
    pub scale: f32,
    /// What the pointer is on.
    pub pointer: Option<Action>,
    pub now: u64,
}

/// Draws the island centred at the top of the canvas and returns its rectangle in pixels.
pub fn draw<R: Rasterize>(state: &State, f: &Frame, lines: &mut Lines<R>, canvas: &mut Canvas) -> Rect {
    canvas.clear();
    let (w, h) = (f.size.0 * f.scale, f.size.1 * f.scale);
    let panel = Rect::new((canvas.w as f32 - w) / 2.0, 0.0, w, h);
    canvas.fill(panel, 0.0, BACKGROUND, 1.0);

    // Content keeps its final layout and the panel uncovers it.
    let x = (canvas.w as f32 / f.scale - size(f.shape).0) / 2.0;
    let mut p = Pen {
        x,
        y: 0.0,
        frame: f,
        state,
        lines,
        canvas,
    };
    match f.shape {
        Shape::Rest => {}
        Shape::MusicChip => p.music_chip(),
        Shape::AlertChip => p.alert_chip(),
        Shape::MeetingChip => p.meeting_chip(),
        Shape::FocusChip => p.focus_chip(),
        Shape::Open { alert, body } => {
            if alert {
                p.alert();
                p.y += ALERT_H;
            }
            if let Some(body) = body {
                p.tabs(body.page);
                p.y += TABS_H;
                match body.page {
                    Page::Home => p.home(body.meeting),
                    Page::Shelf => p.shelf(body.rows),
                    Page::Clipboard => p.clipboard(body.rows),
                    Page::Focus => p.focus(),
                }
            }
        }
    }

    // The top edge is square because it touches the edge of the screen.
    let radius = (f.size.1 * 0.5).min(20.0) * f.scale;
    let outline = Rect::new(panel.x, -radius * 2.0, w, h + radius * 2.0);
    canvas.keep_inside(outline, radius);
    panel
}

struct Pen<'a, 'b, R> {
    x: f32,
    y: f32,
    frame: &'a Frame,
    state: &'a State,
    lines: &'a mut Lines<R>,
    canvas: &'a mut Canvas<'b>,
}

impl<R: Rasterize> Pen<'_, '_, R> {
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.x + x, self.y + y, w, h).scaled(self.frame.scale)
    }

    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        let r = self.rect(x, y, w, h);
        self.canvas
            .fill(r, radius * self.frame.scale, color, self.frame.fade);
    }

    fn polygon(&mut self, points: &[(f32, f32)], color: u32) {
        let s = self.frame.scale;
        let points: Vec<_> = points
            .iter()
            .map(|p| ((self.x + p.0) * s, (self.y + p.1) * s))
            .collect();
        self.canvas.polygon(&points, color, self.frame.fade);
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
        let mask = self.lines.get(s, px * scale, weight, (max * scale).floor());
        let left = (self.x + x) * scale - mask.w as f32 * align;
        let top = (self.y + middle) * scale - mask.h as f32 / 2.0;
        self.canvas.mask(mask, left, top, color, self.frame.fade);
    }

    fn pointed(&self, action: Action) -> bool {
        self.frame.pointer == Some(action)
    }

    fn button(&mut self, label: &str, x: f32, y: f32, w: f32, action: Action, main: bool) {
        let (back, front) = match (main, self.pointed(action)) {
            (true, false) => (WHITE, BACKGROUND),
            (true, true) => (0xffd8_d8dc, BACKGROUND),
            (false, false) => (TILE, WHITE),
            (false, true) => (0xff38_383f, WHITE),
        };
        self.fill(x, y, w, 28.0, 14.0, back);
        self.aligned(
            label,
            x + w / 2.0,
            y + 14.0,
            12.0,
            Weight::Bold,
            front,
            w - 8.0,
            0.5,
        );
    }

    fn cross(&mut self, x: f32, y: f32, color: u32) {
        let (r, t) = (4.0, 0.75);
        self.polygon(
            &[
                (x - r + t, y - r - t),
                (x + r + t, y + r - t),
                (x + r - t, y + r + t),
                (x - r - t, y - r + t),
            ],
            color,
        );
        self.polygon(
            &[
                (x + r + t, y - r + t),
                (x - r + t, y + r + t),
                (x - r - t, y + r - t),
                (x + r - t, y - r - t),
            ],
            color,
        );
    }

    fn art(&mut self, x: f32, y: f32, side: f32, radius: f32) {
        self.fill(x, y, side, side, radius, TILE);
        let r = self.rect(x, y, side, side);
        match &self.state.art {
            Some(art) => self
                .canvas
                .image(art, r, radius * self.frame.scale, self.frame.fade),
            None => self.bars(x + side * 0.3, y + side * 0.5, side * 0.4, GREY),
        }
    }

    /// Three bars, the sign for sound, in a square of the given side.
    fn bars(&mut self, x: f32, middle: f32, side: f32, color: u32) {
        let w = side / 5.0;
        for (i, tall) in [0.55, 1.0, 0.7].into_iter().enumerate() {
            let h = side * tall;
            self.fill(x + w * 2.0 * i as f32, middle - h / 2.0, w, h, w / 2.0, color);
        }
    }

    fn chip(&mut self, color: u32, label: &str) {
        self.fill(14.0, 10.0, 8.0, 8.0, 4.0, color);
        let room = size(self.frame.shape).0 - 44.0;
        self.text(label, 30.0, 14.0, 12.0, Weight::Regular, WHITE, room);
    }

    fn music_chip(&mut self) {
        let title = self.state.track.as_ref().map_or("", |t| t.title.as_str());
        self.art(8.0, 4.0, 20.0, 5.0);
        self.text(title, 36.0, 14.0, 12.0, Weight::Regular, WHITE, 122.0);
        self.bars(166.0, 14.0, 12.0, GREEN);
    }

    fn alert_chip(&mut self) {
        let Some(alert) = self.state.alert() else { return };
        match self.state.sessions_waiting() {
            n if n > 1 && alert.tone == Tone::Ask => {
                self.chip(ORANGE, &format!("Claude needs you in {n} sessions"));
            }
            _ => self.chip(tone_color(alert.tone), &alert.title),
        }
    }

    fn meeting_chip(&mut self) {
        let Some(m) = self.state.meeting(self.frame.now) else {
            return;
        };
        let when = self.state.when(m.start, self.frame.now);
        // The time is the part that must not be cut off.
        self.fill(14.0, 10.0, 8.0, 8.0, 4.0, BLUE);
        self.text(&m.title, 30.0, 14.0, 12.0, Weight::Regular, WHITE, 116.0);
        self.aligned(&when, 202.0, 14.0, 12.0, Weight::Regular, GREY, 60.0, 1.0);
    }

    fn focus_chip(&mut self) {
        let focus = &self.state.focus;
        let color = if focus.on_break { GREEN } else { ORANGE };
        self.chip(color, &countdown(focus.left(self.frame.now), true));
    }

    fn alert(&mut self) {
        let Some(alert) = self.state.alert() else { return };
        self.fill(PAD, 15.0, 36.0, 36.0, 10.0, TILE);
        self.fill(PAD + 13.0, 28.0, 10.0, 10.0, 5.0, tone_color(alert.tone));
        self.text(&alert.title, 62.0, 24.0, 13.0, Weight::Bold, WHITE, 250.0);
        self.text(&alert.detail, 62.0, 43.0, 12.0, Weight::Regular, GREY, 250.0);
        let color = if self.pointed(Action::DismissAlert) {
            WHITE
        } else {
            GREY
        };
        self.cross(OPEN_W - 24.0, 33.0, color);
    }

    fn tabs(&mut self, current: Page) {
        for (i, page) in PAGES.into_iter().enumerate() {
            let x = PAD - 6.0 + 36.0 * i as f32;
            let back = if page == current { TILE } else { BACKGROUND };
            if page == current {
                self.fill(x + 2.0, 7.0, 32.0, 26.0, 13.0, back);
            }
            let color = if page == current || self.pointed(Action::Show(page)) {
                WHITE
            } else {
                GREY
            };
            self.tab_icon(page, x + 18.0, 20.0, color, back);
        }
        if let Some((percent, plugged)) = self.state.power {
            let color = if !plugged && percent <= 20 { RED } else { GREY };
            let label = format!("{percent}%");
            self.aligned(
                &label,
                OPEN_W - PAD - 2.0,
                20.0,
                12.0,
                Weight::Regular,
                color,
                60.0,
                1.0,
            );
            if plugged {
                let (x, y) = (OPEN_W - PAD - 40.0, 20.0);
                self.polygon(
                    &[(x + 1.5, y - 6.0), (x + 0.5, y + 1.0), (x - 4.0, y + 1.0)],
                    GREEN,
                );
                self.polygon(
                    &[(x - 0.5, y - 1.0), (x + 4.0, y - 1.0), (x - 1.5, y + 6.0)],
                    GREEN,
                );
            }
        }
    }

    fn tab_icon(&mut self, page: Page, x: f32, y: f32, color: u32, back: u32) {
        match page {
            Page::Home => self.bars(x - 6.0, y, 12.0, color),
            Page::Shelf => {
                // An open tray.
                self.fill(x - 7.0, y - 5.0, 14.0, 11.0, 3.0, color);
                self.fill(x - 5.5, y - 5.5, 11.0, 10.0, 2.0, back);
                self.fill(x - 3.5, y - 1.0, 7.0, 3.0, 1.0, color);
            }
            Page::Clipboard => {
                self.fill(x - 5.5, y - 6.0, 11.0, 13.0, 2.5, color);
                self.fill(x - 4.0, y - 4.5, 8.0, 10.0, 1.5, back);
                self.fill(x - 3.0, y - 7.5, 6.0, 4.0, 1.5, color);
                self.fill(x - 2.5, y - 1.0, 5.0, 1.5, 0.5, color);
                self.fill(x - 2.5, y + 2.0, 5.0, 1.5, 0.5, color);
            }
            Page::Focus => {
                self.fill(x - 6.5, y - 6.5, 13.0, 13.0, 6.5, color);
                self.fill(x - 5.0, y - 5.0, 10.0, 10.0, 5.0, back);
                self.fill(x - 0.75, y - 3.5, 1.5, 4.25, 0.5, color);
                self.fill(x - 0.75, y - 0.75, 3.75, 1.5, 0.5, color);
            }
        }
    }

    fn home(&mut self, meeting: bool) {
        self.art(PAD, 5.0, 56.0, 10.0);
        match &self.state.track {
            None => self.text("Nothing playing", 84.0, 33.0, 13.0, Weight::Regular, GREY, 260.0),
            Some(t) if t.artist.is_empty() => {
                self.text(&t.title, 84.0, 33.0, 14.0, Weight::Bold, WHITE, 140.0);
            }
            Some(t) => {
                self.text(&t.title, 84.0, 24.0, 14.0, Weight::Bold, WHITE, 140.0);
                self.text(&t.artist, 84.0, 44.0, 12.0, Weight::Regular, GREY, 140.0);
            }
        }
        if self.state.track.is_some() {
            for (i, action) in [Action::Previous, Action::PlayPause, Action::Next]
                .into_iter()
                .enumerate()
            {
                self.media_button(action, 251.0 + 38.0 * i as f32, 33.0);
            }
        }
        let Some(m) = self.state.meeting(self.frame.now).filter(|_| meeting) else {
            return;
        };
        let y = PLAYER_H;
        self.fill(PAD, y, OPEN_W - PAD * 2.0, 1.0, 0.0, TILE);
        self.fill(PAD, y + 9.0, 3.0, 22.0, 1.5, BLUE);
        let room = if m.link.is_some() { 170.0 } else { 220.0 };
        let when = self.state.when(m.start, self.frame.now);
        self.text(&m.title, 26.0, y + 13.0, 12.0, Weight::Bold, WHITE, room + 80.0);
        self.text(&when, 26.0, y + 28.0, 11.0, Weight::Regular, GREY, room);
        if m.link.is_some() {
            self.button("Join", OPEN_W - 70.0, y + 6.0, 56.0, Action::Join, true);
        }
    }

    fn media_button(&mut self, action: Action, x: f32, y: f32) {
        let Some(track) = &self.state.track else { return };
        let playing = track.playing;
        let enabled = match action {
            Action::Previous => track.can_previous,
            Action::Next => track.can_next,
            _ => true,
        };
        if enabled && self.pointed(action) {
            self.fill(x - 17.0, y - 17.0, 34.0, 34.0, 17.0, TILE);
        }
        let color = if enabled { WHITE } else { DIM };
        match action {
            Action::PlayPause if playing => {
                self.fill(x - 6.0, y - 7.5, 4.0, 15.0, 1.0, color);
                self.fill(x + 2.0, y - 7.5, 4.0, 15.0, 1.0, color);
            }
            Action::PlayPause => {
                self.polygon(&[(x - 5.0, y - 8.0), (x + 8.0, y), (x - 5.0, y + 8.0)], color);
            }
            Action::Previous => {
                self.polygon(&[(x + 5.5, y - 6.0), (x + 5.5, y + 6.0), (x - 4.0, y)], color);
                self.fill(x - 6.5, y - 6.0, 2.0, 12.0, 1.0, color);
            }
            _ => {
                self.polygon(&[(x - 5.5, y - 6.0), (x + 4.0, y), (x - 5.5, y + 6.0)], color);
                self.fill(x + 4.5, y - 6.0, 2.0, 12.0, 1.0, color);
            }
        }
    }

    fn empty(&mut self, title: &str, detail: &str) {
        self.aligned(title, OPEN_W / 2.0, 18.0, 13.0, Weight::Bold, WHITE, 320.0, 0.5);
        self.aligned(
            detail,
            OPEN_W / 2.0,
            37.0,
            12.0,
            Weight::Regular,
            GREY,
            320.0,
            0.5,
        );
    }

    fn row(&mut self, i: usize, label: &str, pointed: bool, room: f32) {
        let y = ROW_H * i as f32;
        if pointed {
            self.fill(8.0, y + 1.0, OPEN_W - 16.0, ROW_H - 2.0, 8.0, TILE);
        }
        self.text(label, 18.0, y + ROW_H / 2.0, 12.0, Weight::Regular, WHITE, room);
    }

    /// Shows where the visible rows are in a longer list.
    fn scrollbar(&mut self, rows: usize, total: usize) {
        if total > rows {
            let track = rows as f32 * ROW_H - 4.0;
            let h = track * rows as f32 / total as f32;
            let y = 2.0 + track * self.state.first_row() as f32 / total as f32;
            self.fill(OPEN_W - 6.0, y, 3.0, h, 1.5, DIM);
        }
    }

    fn shelf(&mut self, rows: usize) {
        if self.state.dragging && rows == 0 {
            return self.empty("Drop to keep it here", "The file itself stays where it is");
        }
        if rows == 0 {
            return self.empty("Drop files here", "Then drag them out wherever you need them");
        }
        for i in 0..rows {
            let Some(path) = self.state.file(i) else { break };
            let name = path
                .trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(path);
            let remove = self.pointed(Action::ShelfRemove(i));
            let pointed = remove || self.pointed(Action::ShelfOpen(i));
            self.row(i, name, pointed, 290.0);
            if pointed {
                self.cross(
                    OPEN_W - 24.0,
                    ROW_H * (i as f32 + 0.5),
                    if remove { WHITE } else { GREY },
                );
            }
        }
        self.scrollbar(rows, self.state.shelf.len());
    }

    fn clipboard(&mut self, rows: usize) {
        if rows == 0 {
            return self.empty("Nothing copied yet", "Text you copy will show up here");
        }
        for i in 0..rows {
            let Some(clip) = self.state.clips.get(self.state.first_row() + i) else {
                break;
            };
            // Only the start is visible, so do not lay out a whole document.
            let start: String = clip.trim_start().chars().take(80).collect();
            let line = start.split_whitespace().collect::<Vec<_>>().join(" ");
            self.row(i, &line, self.pointed(Action::ClipCopy(i)), 318.0);
        }
        self.scrollbar(rows, self.state.clips.len());
    }

    fn focus(&mut self) {
        let focus = &self.state.focus;
        let (run, on_break) = (focus.run, focus.on_break);
        let time = countdown(focus.left(self.frame.now), false);
        let label = if on_break { "Break" } else { "Focus" };
        self.text(&time, PAD + 2.0, 25.0, 26.0, Weight::Bold, WHITE, 100.0);
        self.text(label, PAD + 2.0, 49.0, 12.0, Weight::Regular, GREY, 100.0);
        if run == Run::Stopped && !on_break {
            for (action, x) in [(Action::FocusShorter, 135.0), (Action::FocusLonger, 169.0)] {
                let color = if self.pointed(action) { WHITE } else { GREY };
                self.fill(x - 5.0, 32.25, 10.0, 1.5, 0.5, color);
                if action == Action::FocusLonger {
                    self.fill(x - 0.75, 28.0, 1.5, 10.0, 0.5, color);
                }
            }
        }
        let start = match run {
            Run::Running { .. } => "Pause",
            Run::Paused { .. } => "Resume",
            Run::Stopped => "Start",
        };
        self.button(start, 196.0, 19.0, 72.0, Action::FocusToggle, true);
        if run != Run::Stopped || on_break {
            self.button("Reset", 274.0, 19.0, 72.0, Action::FocusReset, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn open(alert: bool, page: Page, rows: usize) -> Shape {
        Shape::Open {
            alert,
            body: Some(Body {
                page,
                rows,
                meeting: page == Page::Home,
            }),
        }
    }

    #[test]
    fn every_shape_stays_in_its_outline() {
        let mut state = State::default();
        state.add_files(vec!["C:\\a\\file.txt".into()]);
        state.add_clip("hello".into());
        for shape in [
            Shape::Rest,
            Shape::MusicChip,
            Shape::AlertChip,
            Shape::MeetingChip,
            Shape::FocusChip,
            open(true, Page::Home, 0),
            open(true, Page::Clipboard, 5),
            open(false, Page::Shelf, 1),
            open(false, Page::Focus, 0),
        ] {
            let full = size(shape);
            let (w, h) = (600, 420);
            let mut px = vec![0; w * h];
            let mut canvas = Canvas { w, h, px: &mut px };
            let frame = Frame {
                shape,
                size: full,
                fade: 1.0,
                scale: 1.5,
                pointer: None,
                now: 0,
            };
            let r = draw(&state, &frame, &mut Lines::new(Blocks), &mut canvas);
            for (i, p) in px.iter().enumerate() {
                let inside = r.contains((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                assert!(inside || *p >> 24 < 130, "{shape:?} drew outside at {i}");
            }
            assert_eq!(px[w / 2] >> 24, 255);
        }
    }

    #[test]
    fn targets_are_inside_and_smaller_ones_win() {
        for shape in [
            open(true, Page::Home, 0),
            open(true, Page::Shelf, 4),
            open(false, Page::Focus, 0),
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
        assert_eq!(hit(60.0, ALERT_H + 20.0), Some(Action::Show(Page::Shelf)));
        assert_eq!(hit(336.0, ALERT_H + TABS_H + 40.0), Some(Action::ShelfRemove(1)));
        assert_eq!(hit(100.0, ALERT_H + TABS_H + 40.0), Some(Action::ShelfOpen(1)));
    }
}
