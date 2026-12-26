//! What the island needs from the screen it is on. There are two of these: X11, and
//! Wayland where the desktop has a place for programs like this one.

use island_core::canvas::{Image, Rect};
use island_core::notes::Edit;
use std::os::fd::BorrowedFd;
use std::time::Instant;

/// The number of one of our windows.
pub type Id = u32;

/// A place in the display's own units, which are pixels on X11.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        let (x, y) = (x - self.x as f32, y - self.y as f32);
        x >= 0.0 && y >= 0.0 && x < self.w as f32 && y < self.h as f32
    }

    /// What two of them share.
    pub fn common(&self, other: &Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.w).min(other.x + other.w);
        let bottom = (self.y + self.h).min(other.y + other.h);
        Self {
            x,
            y,
            w: (right - x).max(0),
            h: (bottom - y).max(0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Screen {
    pub name: String,
    /// All of it.
    pub area: Area,
    /// The part that the desktop's own panels leave free.
    pub free: Area,
    /// Pixels in a logical unit.
    pub scale: f32,
    /// The display's units in a logical one: the scale, or 1 on Wayland.
    pub unit: f32,
    pub main: bool,
    /// Frames in a second.
    pub hz: f32,
}

/// Where a window goes.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// Its middle and its top, in the display's units.
    pub middle: f32,
    pub top: f32,
    /// The part of it that the pointer can touch, in logical units.
    pub hit: Rect,
}

/// The picture to draw a frame into.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub w: usize,
    pub h: usize,
    /// It does not hold the last frame.
    pub fresh: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Text(String),
    Edit(Edit),
    Enter { shift: bool },
    Escape,
    Paste,
}

#[derive(Debug)]
pub enum Input {
    /// `at` is in logical units from the window's top left corner, `global` in the
    /// display's units.
    Move {
        id: Id,
        at: (f32, f32),
        global: (f32, f32),
    },
    Leave(Id),
    Down(Id),
    Up(Id),
    /// The other button.
    Menu(Id),
    /// Rows, downward.
    Wheel(Id, i32),
    Key(Key),
    /// Another window has the keyboard now.
    Unfocused,
    /// Files are held over the window, or no longer.
    Dragged(Id, bool),
    Dropped(Id, Vec<String>),
    /// What was in the clipboard, and whether `paste` asked for it.
    Clipboard(String, bool),
    /// One of `state::KEYS`.
    Shortcut(usize),
    /// The window can take a frame again after `begin` had no sheet for it.
    Ready(Id),
    /// Screens came, went or changed.
    Screens,
    /// The areas that windows cover completely.
    Covered(Vec<Area>),
    /// The display is gone.
    Closed,
}

pub trait Display {
    fn fd(&self) -> BorrowedFd<'_>;
    /// What happened since the last call. Never waits. Also sends what was not sent
    /// yet, so call it before waiting.
    fn poll(&mut self) -> Vec<Input>;
    /// When `poll` has something to do even if nothing arrives.
    fn due(&self) -> Option<Instant> {
        None
    }
    /// From left to right.
    fn screens(&mut self) -> Vec<Screen>;

    /// `above` puts it before the others.
    fn open(&mut self, screen: &Screen, above: bool) -> Option<Id>;
    fn close(&mut self, id: Id);
    fn show(&mut self, id: Id, visible: bool);
    /// Gets ready for a frame of this logical size. Nothing if the window cannot take
    /// one now, in which case it says so later.
    fn begin(&mut self, id: Id, size: (f32, f32)) -> Option<Sheet>;
    /// The sheet of the frame, or of the last one.
    fn pixels(&mut self, id: Id) -> &mut [u32];
    /// Shows the frame. `changed` is left, top, right and bottom in pixels, if only a
    /// part is new.
    fn end(&mut self, id: Id, place: Place, changed: Option<[usize; 4]>);
    /// The window says when the next frame is due, so no clock is needed.
    fn paced(&self) -> bool;

    /// Gives this window the keyboard, or gives it back.
    fn keyboard(&mut self, id: Option<Id>);
    /// Whether the desktop ever gives keys to a window that is not written in.
    fn shares_keys(&self) -> bool;
    /// Asks the desktop for the keys with these bits, and returns those it gave.
    fn hold_keys(&mut self, wanted: u16) -> u16;

    fn copy(&mut self, text: &str);
    fn paste(&mut self);
    /// Follows what is copied, or stops doing so.
    fn watch_clipboard(&mut self, on: bool);
    /// Lets the person drag this file out of the window. Call it while the button is
    /// down, after which there are no more events of this press.
    fn drag_out(&mut self, id: Id, path: &str);

    /// What is on the screen behind our windows, if the display tells.
    fn behind(&mut self, area: Area) -> Option<Image>;
}
