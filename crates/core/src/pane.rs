//! The island on one screen, without the window it is in: what it looks like right
//! now, how it moves to its next shape, and which part of it has to be drawn again.
//! A platform asks for the size of the next frame, draws it and shows it.

use crate::canvas::{Canvas, Image, Rect};
use crate::motion::{Feel, Spring};
use crate::state::{Action, Page, Shape, State};
use crate::view::{
    ArtSpot, Frame, Lines, Rasterize, Transition, draw, margin, reach, size, tab_bar, targets, wave_spot,
};

/// Opening has a little life in it. Closing just gets out of the way.
const OPENING: Feel = Feel {
    response: 0.42,
    damping: 0.8,
};
const CLOSING: Feel = Feel {
    response: 0.34,
    damping: 1.0,
};
/// For what follows the pointer: highlights, presses and the tab marker.
const TOUCH: Feel = Feel {
    response: 0.22,
    damping: 1.0,
};
const SLIDE: Feel = Feel {
    response: 0.32,
    damping: 0.86,
};
const CROSS_SECONDS: f32 = 0.42;
/// After a pause, a movement continues rather than jumps.
const LONGEST_STEP: f32 = 0.034;

/// Which part of the island to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Whole,
    /// Only where highlights move.
    Touched,
    /// Only the wave of the music.
    Wave,
}

pub struct Pane<R> {
    pub shape: Shape,
    pub lines: Lines<R>,
    pub scale: f32,
    /// What the pointer is on.
    pub pointer: Option<Action>,
    /// What the button went down on.
    pub pressed: Option<Action>,
    /// More changed than the part a highlight touches.
    pub dirty: bool,
    /// The part that is drawn sinking in or coming back up.
    sinking: Option<Action>,
    /// Where the cover was drawn last.
    art: Option<ArtSpot>,
    width: Spring,
    height: Spring,
    /// The cover's way from one shape to the next.
    travel: Spring,
    tab: Spring,
    glow: Spring,
    sink: Spring,
    feel: Feel,
    transition: Option<Transition>,
    /// Room for the largest size on the way, so the bitmap is made only once.
    room: (f32, f32, f32),
}

impl<R: Rasterize> Pane<R> {
    pub fn new(raster: R, scale: f32) -> Self {
        let (width, height) = size(Shape::Rest);
        Self {
            shape: Shape::Rest,
            lines: Lines::new(raster),
            scale,
            pointer: None,
            pressed: None,
            dirty: true,
            sinking: None,
            art: None,
            width: Spring::at(width),
            height: Spring::at(height),
            travel: Spring::at(1.0),
            tab: Spring::at(0.0),
            glow: Spring::at(0.0),
            sink: Spring::at(0.0),
            feel: CLOSING,
            transition: None,
            room: (0.0, 0.0, 0.0),
        }
    }

    /// Something still moves, so more frames are needed.
    pub fn moving(&self) -> bool {
        let still = self.tab.settled(0.005) && self.glow.settled(0.01) && self.sink.settled(0.01);
        !still || self.reshaping()
    }

    /// The outline or the whole content is changing, not only a highlight.
    pub fn reshaping(&self) -> bool {
        let still = self.width.settled(0.05) && self.height.settled(0.05) && self.travel.settled(0.002);
        !still || self.transition.is_some()
    }

    /// Ends every movement where it was going.
    pub fn finish(&mut self) {
        self.transition = None;
        for spring in [
            &mut self.width,
            &mut self.height,
            &mut self.travel,
            &mut self.tab,
            &mut self.glow,
            &mut self.sink,
        ] {
            spring.finish();
        }
    }

    /// Moves on by this many seconds. Returns what has to be drawn.
    pub fn step(&mut self, seconds: f32) -> Part {
        // Asked before moving on too, because the last frame of a change is a whole one.
        let mut whole = self.reshaping();
        let dt = seconds.min(LONGEST_STEP);
        for spring in [&mut self.width, &mut self.height, &mut self.travel] {
            spring.step(self.feel, dt);
        }
        self.tab.step(SLIDE, dt);
        self.glow.step(TOUCH, dt);
        self.sink.step(TOUCH, dt);
        if let Some(t) = &mut self.transition {
            t.progress += dt / CROSS_SECONDS;
            if t.progress >= 1.0 && self.travel.settled(0.002) {
                self.transition = None;
            }
        }
        whole |= self.reshaping();
        if !self.moving() {
            self.finish();
        }
        if whole { Part::Whole } else { Part::Touched }
    }

    /// Brings the pane in line with the state. `pixels` is what is on show, from which
    /// it changes into another shape, or nothing to do so at once.
    pub fn follow(&mut self, state: &State, now: u64, pixels: impl FnOnce() -> Option<Image>) -> bool {
        let shape = state.shape(now);
        let changed = shape != self.shape;
        if changed {
            self.change_shape(shape, state.look.top(), pixels());
        }
        let page = State::pages(state.features).position(|p| p == state.page);
        self.tab.target = page.unwrap_or(0) as f32;
        if !matches!(shape, Shape::Open { body: Some(_), .. }) {
            self.tab.finish();
        }
        self.dirty = true;
        changed
    }

    /// Starts moving toward a new shape from wherever the island is now.
    fn change_shape(&mut self, shape: Shape, top: f32, old: Option<Image>) {
        let (from, to) = (self.shape, size(shape));
        let now = (self.width.value, self.height.value);
        // A new turn on the way may still have the old shadow to show.
        let edge = if self.moving() { self.room.2 } else { 0.0 };
        self.shape = shape;
        // The text of the old shape is not needed again soon.
        self.lines.clear();
        (self.width.target, self.height.target) = to;
        self.feel = if to.1 > now.1 { OPENING } else { CLOSING };
        let (a, b) = (margin(from), margin(shape));
        let edge = edge.max(a.0).max(b.0).max(a.1).max(b.1);
        // A little more for the overshoot.
        self.room = (now.0.max(to.0) * 1.03, now.1.max(to.1) * 1.04, edge);
        let Some(mut old) = old else {
            return self.finish();
        };
        // Without the see-through edge, which would look like a frame inside.
        for p in old.px.iter_mut().filter(|p| **p >> 24 != 255) {
            *p = 0;
        }
        self.transition = Some(Transition::new(old, from, shape, self.art, top, self.scale));
        self.travel = Spring::between(0.0, 1.0);
    }

    /// The part at a place relative to the island's top left corner.
    pub fn action_at(&self, (x, y): (f32, f32)) -> Option<Action> {
        let mut all = targets(self.shape).into_iter();
        all.find(|(r, _)| r.contains(x, y)).map(|(_, a)| a)
    }

    /// Returns whether the pointer is on another part than before.
    pub fn point(&mut self, pointer: Option<Action>) -> bool {
        if pointer == self.pointer {
            return false;
        }
        if pointer.is_some() {
            // Each part lights up from dark. Rows follow the pointer at once.
            let row = |a| {
                matches!(
                    a,
                    Some(Action::ShelfOpen(_) | Action::ClipCopy(_) | Action::ShelfRemove(_))
                )
            };
            let from = (row(pointer) && row(self.pointer)) as u8 as f32;
            self.glow = Spring::between(from, 1.0);
        }
        self.pointer = pointer;
        self.dirty = true;
        true
    }

    pub fn press(&mut self) {
        self.pressed = self.pointer;
        self.sinking = self.pointer;
        self.sink = Spring::between(0.0, 1.0);
        self.dirty = true;
    }

    /// Returns what was clicked, if the button went up where it had gone down.
    pub fn release(&mut self) -> Option<Action> {
        // Even a quick tap goes all the way down before it springs back.
        self.sink = Spring::between(1.0, 0.0);
        self.dirty = true;
        self.pressed.take().filter(|a| self.pointer == Some(*a))
    }

    /// The island's size right now, in logical units.
    pub fn size(&self) -> (f32, f32) {
        (self.width.value.max(1.0), self.height.value.max(1.0))
    }

    /// The size of the picture for the next frame, in logical units. The island is in
    /// the middle of its top edge.
    pub fn picture(&self, state: &State) -> (f32, f32) {
        let top = state.look.top();
        if self.reshaping() {
            return (self.room.0 + self.room.2 * 2.0, self.room.1 + self.room.2 + top);
        }
        let (side, below) = margin(self.shape);
        (self.width.value + side * 2.0, self.height.value + below + top)
    }

    /// The part that changes while only highlights move.
    fn touched(&self) -> Option<Rect> {
        let lit = [self.pointer, self.sinking].into_iter().flatten();
        let parts = lit.filter_map(|a| reach(self.shape, a));
        let tabs =
            tab_bar(self.shape).filter(|_| !self.tab.settled(0.005) || self.tab.value != self.tab.target);
        parts.chain(tabs).reduce(|a, b| a.join(b))
    }

    /// Draws one frame. A canvas that does not hold the frame before needs `dirty`.
    pub fn draw(&mut self, state: &State, canvas: &mut Canvas, part: Part, now: u64, lively: bool) {
        let only = match part {
            Part::Whole => None,
            Part::Touched => self.touched(),
            Part::Wave => wave_spot(self.shape),
        };
        let frame = Frame {
            shape: self.shape,
            size: self.size(),
            scale: self.scale,
            now,
            pointer: self.pointer,
            glow: self.glow.value,
            pressed: self.sinking,
            sink: self.sink.value,
            tab: self.tab.value,
            travel: self.travel.value,
            lively,
            only: only.filter(|_| !self.dirty && !self.reshaping()),
        };
        self.art = draw(state, &frame, self.transition.as_mut(), &mut self.lines, canvas);
        self.dirty = false;
    }
}

/// Whether the page has pictures of files to show.
pub fn shows_files(shape: Shape) -> bool {
    matches!(shape, Shape::Open { body: Some(b), .. } if b.page == Page::Shelf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Mask;
    use crate::view::Weight;

    struct Blank;

    impl Rasterize for Blank {
        fn line(&mut self, _: &str, _: f32, _: Weight, _: f32) -> Mask {
            Mask::default()
        }
    }

    fn render(pane: &mut Pane<Blank>, state: &State, part: Part) -> Image {
        let (w, h) = pane.picture(state);
        let (w, h) = (w.ceil() as usize, h.ceil() as usize);
        let mut px = vec![0; w * h];
        pane.draw(state, &mut Canvas::new(w, h, &mut px), part, 0, true);
        Image { w, h, px }
    }

    #[test]
    fn it_opens_and_comes_to_rest() {
        let mut state = State::default();
        let mut pane = Pane::new(Blank, 1.0);
        let mut last = render(&mut pane, &state, Part::Whole);
        state.hovered = true;
        assert!(pane.follow(&state, 0, || Some(last)));
        let room = pane.picture(&state);
        let mut frames = 0;
        loop {
            let part = pane.step(1.0 / 60.0);
            last = render(&mut pane, &state, part);
            if !pane.moving() {
                break;
            }
            assert_eq!(pane.picture(&state), room);
            frames += 1;
            assert!(frames < 180, "it never comes to rest");
        }
        assert_eq!(pane.size(), size(pane.shape));
        assert!(last.px.iter().any(|p| p >> 24 == 255));
        assert!(!pane.follow(&state, 0, || None));
    }

    #[test]
    fn without_animation_it_changes_at_once() {
        let mut state = State::default();
        let mut pane = Pane::new(Blank, 1.0);
        state.hovered = true;
        pane.follow(&state, 0, || None);
        assert!(!pane.moving());
        assert_eq!(pane.size(), size(pane.shape));
    }

    #[test]
    fn a_click_counts_only_where_it_began() {
        let mut state = State::default();
        let mut pane = Pane::new(Blank, 1.0);
        state.hovered = true;
        pane.follow(&state, 0, || None);
        let (r, action) = targets(pane.shape)[0];
        let there = pane.action_at((r.x + r.w / 2.0, r.y + r.h / 2.0));
        assert_eq!(there, Some(action));
        assert!(pane.point(there));
        pane.press();
        assert_eq!(pane.release(), Some(action));
        pane.press();
        pane.point(None);
        assert_eq!(pane.release(), None);
    }
}
