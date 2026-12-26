//! The island on X11, which is also how it gets onto GNOME's Wayland: that desktop has
//! no place for a program like this, but shows X11 windows that manage themselves above
//! everything else.

use crate::display::{Area, Display, Id, Input, Place, Screen, Sheet};
use crate::files;
use crate::keys::Keys;
use crate::shared::Shared;
use island_core::canvas::Image;
use island_core::state::KEYS;
use kbvm::xkb::x11::KbvmX11Ext;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::composite::ConnectionExt as _;
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::render::{self, ConnectionExt as _, PictOp};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xfixes::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_FROM_PARENT, CURRENT_TIME, NONE};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        INCR,
        TARGETS,
        UTF8_STRING,
        TEXT_PLAIN: b"text/plain;charset=utf-8",
        URI_LIST: b"text/uri-list",
        SECRET: b"x-kde-passwordManagerHint",
        XdndActionCopy,
        XdndAware,
        XdndDrop,
        XdndEnter,
        XdndFinished,
        XdndLeave,
        XdndPosition,
        XdndProxy,
        XdndSelection,
        XdndStatus,
        XdndTypeList,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        _COMPTON_SHADOW,
        _GTK_WORKAREAS: b"_GTK_WORKAREAS_D0",
        _MOTIF_WM_HINTS,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST_STACKING,
        _NET_CURRENT_DESKTOP,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_WINDOW_OPACITY,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_NOTIFICATION,
        _NET_WM_WINDOW_TYPE_UTILITY,
        _NET_WORKAREA,
        _XROOTPMAP_ID,
        // Where other programs put what we ask them for.
        _JAZEERA_KINDS,
        _JAZEERA_TEXT,
        _JAZEERA_PASTE,
        _JAZEERA_FILES,
    }
}

const TITLE: &[u8] = b"Jazeera Notch";
/// Longer text is not kept.
const MAX_TEXT: u32 = 1024 * 1024;
/// How long to wait for the program that a file was dropped on.
const PATIENCE: Duration = Duration::from_secs(3);

/// Where the pixels of a window are.
enum Store {
    Shared(Shared, shm::Seg),
    /// Sent along with every frame, for a display on another computer.
    Own(Vec<u32>),
}

struct Island {
    id: Window,
    gc: Gcontext,
    scale: f32,
    store: Store,
    /// Of the sheet, in pixels.
    w: usize,
    h: usize,
    /// Where the window is now.
    area: Area,
    hit: Rectangle,
    visible: bool,
    mapped: bool,
    /// The display may still be reading the last frame until it answers this.
    busy: Option<u64>,
}

/// A file on its way out of the island.
struct Drag {
    list: String,
    /// The window under the pointer, where its messages go, and its version.
    over: Option<(Window, Window, u32)>,
    accepted: bool,
    /// It has not answered the last message yet.
    waiting: bool,
    /// Where the pointer went meanwhile.
    next: Option<(i16, i16)>,
    /// The button is up, and the drag is over at this time at the latest.
    dropped: Option<Instant>,
}

pub struct X11 {
    c: RustConnection,
    root: Window,
    number: usize,
    atoms: Atoms,
    visual: Visualid,
    colormap: Colormap,
    /// This is all of the desktop, not only the X11 programs on a Wayland one.
    whole: bool,
    /// The desktop can show see-through windows.
    composited: bool,
    shared: bool,
    all: Vec<Island>,
    /// Never visible. Owns and asks for what is copied and dragged.
    helper: Window,
    out: Vec<Input>,
    copied: Option<String>,
    watching: bool,
    /// The window that has the keyboard while somebody writes.
    writer: Option<Window>,
    keys: Option<Keys>,
    /// The keys of `state::KEYS` that are asked for, that we got, and their codes.
    held: (u16, u16, Vec<(usize, Keycode)>),
    /// Files held over a window of ours: that window, who holds them, and whether there are any.
    visit: Option<(Window, Window, bool)>,
    /// The same for files that were let go, until we have read which.
    landing: Option<(Window, Window)>,
    drag: Option<Drag>,
    front: Window,
    /// Windows that fill a screen.
    full: Vec<Window>,
    covered: Vec<Area>,
}

type Failure = Box<dyn std::error::Error>;

impl X11 {
    pub fn connect() -> Result<Self, Failure> {
        let (c, number) = x11rb::connect(None)?;
        let screen = &c.setup().roots[number];
        let root = screen.root;
        let deep = screen.allowed_depths.iter().find(|d| d.depth == 32);
        let visual = deep.and_then(|d| d.visuals.iter().find(|v| v.class == VisualClass::TRUE_COLOR));
        let visual = visual.ok_or("this display has no see-through windows")?.visual_id;
        let atoms = Atoms::new(&c)?.reply()?;
        c.xfixes_query_version(5, 0)?.reply()?;
        c.randr_query_version(1, 5)?.reply()?;
        let shared = c.shm_query_version().ok().and_then(|v| v.reply().ok());
        let shared = shared.is_some_and(|v| (v.major_version, v.minor_version) >= (1, 2));
        let colormap = c.generate_id()?;
        c.create_colormap(ColormapAlloc::NONE, colormap, root, visual)?;
        let helper = c.generate_id()?;
        let events = CreateWindowAux::new()
            .override_redirect(1)
            .event_mask(EventMask::PROPERTY_CHANGE);
        c.create_window(
            COPY_FROM_PARENT as u8,
            helper,
            root,
            -10,
            -10,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            COPY_FROM_PARENT,
            &events,
        )?;
        let events = EventMask::PROPERTY_CHANGE;
        c.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(events))?;
        c.randr_select_input(root, randr::NotifyMask::SCREEN_CHANGE)?;
        let manager = c
            .intern_atom(false, format!("_NET_WM_CM_S{number}").as_bytes())?
            .reply()?
            .atom;
        let changes = xfixes::SelectionEventMask::SET_SELECTION_OWNER
            | xfixes::SelectionEventMask::SELECTION_WINDOW_DESTROY
            | xfixes::SelectionEventMask::SELECTION_CLIENT_CLOSE;
        c.xfixes_select_selection_input(helper, manager, changes)?;
        let whole = std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty());
        // The Wayland desktop always blends windows, whether or not it says so here.
        let composited = !whole || c.get_selection_owner(manager)?.reply()?.owner != NONE;
        let mut x = Self {
            c,
            root,
            number,
            atoms,
            visual,
            colormap,
            whole,
            composited,
            shared,
            all: Vec::new(),
            helper,
            out: Vec::new(),
            copied: None,
            watching: false,
            writer: None,
            keys: None,
            held: (0, 0, Vec::new()),
            visit: None,
            landing: None,
            drag: None,
            front: NONE,
            full: Vec::new(),
            covered: Vec::new(),
        };
        x.look_in_front();
        Ok(x)
    }

    fn numbers(&self, window: Window, name: Atom) -> Vec<u32> {
        let read = || {
            let answer = self.c.get_property(false, window, name, AtomEnum::ANY, 0, 4096);
            Some(answer.ok()?.reply().ok()?.value32()?.collect())
        };
        read().unwrap_or_default()
    }

    fn set(&self, window: Window, name: Atom, kind: impl Into<Atom>, value: &[u32]) {
        let _ = self
            .c
            .change_property32(PropMode::REPLACE, window, name, kind, value);
    }

    fn at(&self, id: Id) -> Option<usize> {
        self.all.iter().position(|w| w.id == id)
    }

    fn area_of(&self, window: Window) -> Option<Area> {
        let size = self.c.get_geometry(window).ok()?;
        let place = self.c.translate_coordinates(window, self.root, 0, 0).ok()?;
        let (size, place) = (size.reply().ok()?, place.reply().ok()?);
        Some(Area {
            x: place.dst_x.into(),
            y: place.dst_y.into(),
            w: size.width.into(),
            h: size.height.into(),
        })
    }

    /// Whether the desktop's settings ask for larger windows. All screens share this.
    fn scale(&self) -> f32 {
        let read = || {
            let resources = AtomEnum::RESOURCE_MANAGER;
            let text = self
                .c
                .get_property(false, self.root, resources, AtomEnum::STRING, 0, 1 << 16);
            let text = String::from_utf8(text.ok()?.reply().ok()?.value).ok()?;
            let line = text.lines().find_map(|l| l.strip_prefix("Xft.dpi:"))?;
            line.trim().parse::<f32>().ok()
        };
        read().map_or(1.0, |dpi| (dpi / 96.0).clamp(1.0, 4.0))
    }

    /// Follows which window is in front and which ones fill a screen.
    fn look_in_front(&mut self) {
        let front = self.numbers(self.root, self.atoms._NET_ACTIVE_WINDOW);
        let front = front.first().copied().unwrap_or(NONE);
        let before = std::mem::replace(&mut self.front, front);
        let ours = |x: &Self, w| w == NONE || Some(w) == x.writer;
        if front != before && !ours(self, front) {
            let listen = |w, mask| {
                let _ = self
                    .c
                    .change_window_attributes(w, &ChangeWindowAttributesAux::new().event_mask(mask));
            };
            // To hear when it fills the screen or stops doing so.
            listen(front, EventMask::PROPERTY_CHANGE);
            if !ours(self, before) && !self.full.contains(&before) {
                listen(before, EventMask::NO_EVENT);
            }
        }
        if !ours(self, front) && !self.full.contains(&front) {
            self.full.push(front);
        }
        let mut full = std::mem::take(&mut self.full);
        full.retain(|w| {
            self.numbers(*w, self.atoms._NET_WM_STATE)
                .contains(&self.atoms._NET_WM_STATE_FULLSCREEN)
        });
        let in_front = Some(front).filter(|w| *w != NONE).and_then(|w| self.area_of(w));
        let shown = |w: &Window| {
            let state = self.c.get_window_attributes(*w).ok()?.reply().ok()?.map_state;
            let area = self.area_of(*w).filter(|_| state == MapState::VIEWABLE)?;
            // Another window on the same screen is in front of it.
            let hidden =
                *w != front && in_front.is_some_and(|f| f.common(&area).w > 0 && f.common(&area).h > 0);
            (!hidden).then_some(area)
        };
        let covered: Vec<Area> = full.iter().filter_map(shown).collect();
        self.full = full;
        if covered != self.covered {
            self.covered = covered.clone();
            self.out.push(Input::Covered(covered));
        }
    }

    /// Some desktops put other windows above ours when they come to the front.
    fn raise(&self) {
        for w in self.all.iter().filter(|w| w.mapped) {
            let above = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
            let _ = self.c.configure_window(w.id, &above);
        }
    }

    /// Which part of a window the pointer can touch.
    fn set_hit(&mut self, i: usize, hit: Rectangle) {
        let numbers = |r: &Rectangle| (r.x, r.y, r.width, r.height);
        if numbers(&self.all[i].hit) != numbers(&hit) {
            self.all[i].hit = hit;
            let id = self.all[i].id;
            let (set, input, order) = (shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED);
            let _ = self.c.shape_rectangles(set, input, order, id, 0, 0, &[hit]);
        }
    }

    /// Without see-through windows, cuts the window to the island's outline.
    fn cut_out(&mut self, i: usize) {
        let w = &mut self.all[i];
        let (width, id) = (w.w, w.id);
        let px = match &mut w.store {
            Store::Shared(memory, _) => memory.pixels(),
            Store::Own(px) => px,
        };
        let mut parts: Vec<Rectangle> = Vec::new();
        for (y, row) in px[..width * w.h].chunks(width).enumerate() {
            let solid = |p: &u32| p >> 24 >= 128;
            let (Some(from), Some(to)) = (row.iter().position(solid), row.iter().rposition(solid)) else {
                continue;
            };
            let part = Rectangle {
                x: from as i16,
                y: y as i16,
                width: (to + 1 - from) as u16,
                height: 1,
            };
            match parts.last_mut() {
                Some(last) if (last.x, last.width) == (part.x, part.width) => last.height += 1,
                _ => parts.push(part),
            }
        }
        let (set, bounding, order) = (shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::YX_BANDED);
        let _ = self.c.shape_rectangles(set, bounding, order, id, 0, 0, &parts);
    }

    /// Sends a part of the sheet to the window.
    fn put(&mut self, i: usize, [left, top, right, bottom]: [usize; 4]) {
        let w = &mut self.all[i];
        let (right, bottom) = (right.min(w.w), bottom.min(w.h));
        if left >= right || top >= bottom {
            return;
        }
        let (width, height) = (right - left, bottom - top);
        match &mut w.store {
            Store::Shared(_, segment) => {
                let _ = self.c.shm_put_image(
                    w.id,
                    w.gc,
                    w.w as u16,
                    w.h as u16,
                    left as u16,
                    top as u16,
                    width as u16,
                    height as u16,
                    left as i16,
                    top as i16,
                    32,
                    ImageFormat::Z_PIXMAP.into(),
                    false,
                    *segment,
                    0,
                );
            }
            Store::Own(px) => {
                let rows = (self.c.maximum_request_bytes() - 64) / (width * 4);
                for y in (top..bottom).step_by(rows.max(1)) {
                    let count = rows.max(1).min(bottom - y);
                    let part = (y..y + count).flat_map(|y| &px[y * w.w + left..y * w.w + right]);
                    let bytes: Vec<u8> = part.flat_map(|p| p.to_ne_bytes()).collect();
                    let (kind, x, y) = (ImageFormat::Z_PIXMAP, left as i16, y as i16);
                    let _ =
                        self.c
                            .put_image(kind, w.id, w.gc, width as u16, count as u16, x, y, 0, 32, &bytes);
                }
            }
        }
    }

    fn handle(&mut self, event: Event) {
        let known = |w| self.at(w).map(|i| self.all[i].scale);
        match event {
            Event::MotionNotify(e) if self.drag.is_some() && e.event == self.root => {
                if let Some(drag) = self.drag.as_mut().filter(|d| d.dropped.is_none()) {
                    drag.next = Some((e.root_x, e.root_y));
                    self.drag_on();
                }
            }
            Event::ButtonRelease(e) if self.drag.is_some() && e.event == self.root => {
                if let Some(drag) = &mut self.drag {
                    drag.dropped = Some(Instant::now() + PATIENCE);
                }
                let _ = self.c.ungrab_pointer(CURRENT_TIME);
                self.drop_now();
            }
            Event::MotionNotify(e) => {
                if let Some(scale) = known(e.event) {
                    self.moved(e.event, scale, (e.event_x, e.event_y), (e.root_x, e.root_y));
                }
            }
            Event::EnterNotify(e) => {
                if let Some(scale) = known(e.event).filter(|_| e.mode != NotifyMode::GRAB) {
                    self.moved(e.event, scale, (e.event_x, e.event_y), (e.root_x, e.root_y));
                }
            }
            Event::LeaveNotify(e) if e.mode != NotifyMode::GRAB && known(e.event).is_some() => {
                self.out.push(Input::Leave(e.event));
            }
            Event::ButtonPress(e) => {
                if let Some(scale) = known(e.event) {
                    self.moved(e.event, scale, (e.event_x, e.event_y), (e.root_x, e.root_y));
                    match e.detail {
                        1 => self.out.push(Input::Down(e.event)),
                        3 => self.out.push(Input::Menu(e.event)),
                        4 => self.out.push(Input::Wheel(e.event, -1)),
                        5 => self.out.push(Input::Wheel(e.event, 1)),
                        _ => {}
                    }
                }
            }
            Event::ButtonRelease(e) if e.detail == 1 => {
                if let Some(scale) = known(e.event) {
                    self.moved(e.event, scale, (e.event_x, e.event_y), (e.root_x, e.root_y));
                    self.out.push(Input::Up(e.event));
                }
            }
            Event::KeyPress(e) if e.event == self.root => {
                if let Some(key) = self.held.2.iter().find(|k| k.1 == e.detail) {
                    self.out.push(Input::Shortcut(key.0));
                }
            }
            Event::KeyPress(e) => {
                let state = u32::from(u16::from(e.state));
                if let Some(keys) = &mut self.keys {
                    keys.modify(state & 0xff, state >> 13 & 3);
                    if let Some(key) = keys.press(e.detail.into()) {
                        self.out.push(Input::Key(key));
                    }
                }
            }
            Event::MapNotify(e) if Some(e.window) == self.writer => self.bring_writer(),
            Event::FocusOut(e) if Some(e.event) == self.writer && e.mode == NotifyMode::NORMAL => {
                self.out.push(Input::Unfocused);
            }
            Event::Expose(e) => {
                if let Some(i) = self.at(e.window).filter(|_| e.count == 0) {
                    let all = [0, 0, self.all[i].w, self.all[i].h];
                    self.put(i, all);
                }
            }
            Event::RandrScreenChangeNotify(_) => self.out.push(Input::Screens),
            Event::PropertyNotify(e) if e.window == self.root => {
                let a = &self.atoms;
                if e.atom == a._NET_ACTIVE_WINDOW {
                    self.look_in_front();
                    self.raise();
                } else if e.atom == a._NET_CLIENT_LIST_STACKING {
                    // The last window can close without another one coming to the front.
                    if !self.full.is_empty() {
                        self.look_in_front();
                    }
                    self.raise();
                } else if [
                    a._NET_WORKAREA,
                    a._GTK_WORKAREAS,
                    AtomEnum::RESOURCE_MANAGER.into(),
                ]
                .contains(&e.atom)
                {
                    self.out.push(Input::Screens);
                }
            }
            Event::PropertyNotify(e) if e.atom == self.atoms._NET_WM_STATE => self.look_in_front(),
            Event::XfixesSelectionNotify(e) if e.selection == self.atoms.CLIPBOARD => {
                if e.owner != NONE && e.owner != self.helper && self.watching {
                    self.ask(e.selection, self.atoms.TARGETS, self.atoms._JAZEERA_KINDS);
                }
            }
            Event::XfixesSelectionNotify(e) => {
                self.composited = !self.whole || e.owner != NONE;
                self.out.push(Input::Screens);
            }
            Event::SelectionClear(e) if e.selection == self.atoms.CLIPBOARD => self.copied = None,
            Event::SelectionNotify(e) => self.received(&e),
            Event::SelectionRequest(e) => self.serve(&e),
            Event::ClientMessage(e) => self.message(&e),
            _ => {}
        }
    }

    fn moved(&mut self, id: Id, scale: f32, at: (i16, i16), global: (i16, i16)) {
        let new = Input::Move {
            id,
            at: (at.0 as f32 / scale, at.1 as f32 / scale),
            global: (global.0.into(), global.1.into()),
        };
        // Only the latest place counts.
        if matches!(self.out.last(), Some(Input::Move { id: same, .. }) if *same == id) {
            self.out.pop();
        }
        self.out.push(new);
    }

    // What is copied.

    fn ask(&self, selection: Atom, kind: Atom, to: Atom) {
        let _ = self
            .c
            .convert_selection(self.helper, selection, kind, to, CURRENT_TIME);
    }

    /// Another program has put what we asked for on our helper window.
    fn received(&mut self, e: &SelectionNotifyEvent) {
        let a = self.atoms;
        let read = || {
            let property = Some(e.property).filter(|p| *p != NONE)?;
            let answer = self
                .c
                .get_property(true, self.helper, property, AtomEnum::ANY, 0, MAX_TEXT / 4);
            answer
                .ok()?
                .reply()
                .ok()
                .filter(|r| r.type_ != a.INCR && r.bytes_after == 0)
        };
        let answer = read();
        let text = |r: &GetPropertyReply| {
            String::from_utf8_lossy(&r.value)
                .trim_end_matches('\0')
                .to_string()
        };
        if e.selection == a.XdndSelection {
            let Some((window, source)) = self.landing.take() else {
                return;
            };
            let files = answer.map(|r| files_in(&text(&r))).unwrap_or_default();
            let done = [window, (!files.is_empty()) as u32, a.XdndActionCopy, 0, 0];
            self.tell(source, source, a.XdndFinished, done);
            self.out.push(match files.is_empty() {
                true => Input::Dragged(window, false),
                false => Input::Dropped(window, files),
            });
        } else if e.target == a.TARGETS {
            let kinds: Vec<Atom> = answer
                .and_then(|r| Some(r.value32()?.collect()))
                .unwrap_or_default();
            // A password manager marks what nobody should remember.
            if self.watching && !kinds.contains(&a.SECRET) && kinds.contains(&a.UTF8_STRING) {
                self.ask(a.CLIPBOARD, a.UTF8_STRING, a._JAZEERA_TEXT);
            }
        } else if let Some(answer) = answer {
            self.out
                .push(Input::Clipboard(text(&answer), e.property == a._JAZEERA_PASTE));
        }
    }

    /// Another program asks for what we copied or what is being dragged.
    fn serve(&self, e: &SelectionRequestEvent) {
        let a = self.atoms;
        let dragged = self.drag.as_ref().map(|d| d.list.as_str());
        let (text, kinds) = if e.selection == a.XdndSelection {
            (dragged, vec![a.TARGETS, a.URI_LIST])
        } else {
            let text = vec![a.TARGETS, a.UTF8_STRING, a.TEXT_PLAIN, AtomEnum::STRING.into()];
            (self.copied.as_deref(), text)
        };
        // Old programs name no property.
        let to = if e.property == NONE { e.target } else { e.property };
        let known = text.filter(|_| kinds.contains(&e.target));
        if let Some(text) = known {
            if e.target == a.TARGETS {
                self.set(e.requestor, to, AtomEnum::ATOM, &kinds);
            } else {
                let _ =
                    self.c
                        .change_property8(PropMode::REPLACE, e.requestor, to, e.target, text.as_bytes());
            }
        }
        let answer = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: e.time,
            requestor: e.requestor,
            selection: e.selection,
            target: e.target,
            property: if known.is_some() { to } else { NONE },
        };
        let _ = self.c.send_event(false, e.requestor, EventMask::NO_EVENT, answer);
    }

    // Dragging files in and out, as all X11 programs do it.

    fn tell(&self, to: Window, about: Window, kind: Atom, data: [u32; 5]) {
        let message = ClientMessageEvent::new(32, about, kind, data);
        let _ = self.c.send_event(false, to, EventMask::NO_EVENT, message);
    }

    fn message(&mut self, e: &ClientMessageEvent) {
        let (a, data) = (self.atoms, e.data.as_data32());
        let source = data[0];
        if e.type_ == a.XdndEnter {
            let mut kinds = data[2..].to_vec();
            if data[1] & 1 == 1 {
                kinds = self.numbers(source, a.XdndTypeList);
            }
            self.visit = Some((e.window, source, kinds.contains(&a.URI_LIST)));
            if self.visit.is_some_and(|v| v.2) {
                self.out.push(Input::Dragged(e.window, true));
            }
        } else if e.type_ == a.XdndPosition {
            let welcome = self.visit.is_some_and(|v| v.0 == e.window && v.2) && self.drag.is_none();
            // 2 asks to hear about every movement, because the island changes its size.
            let answer = [e.window, welcome as u32 | 2, 0, 0, a.XdndActionCopy];
            self.tell(source, source, a.XdndStatus, answer);
        } else if e.type_ == a.XdndLeave {
            if self.visit.take().is_some() {
                self.out.push(Input::Dragged(e.window, false));
            }
        } else if e.type_ == a.XdndDrop {
            // GNOME says that the drag has left right after the drop.
            self.landing = self.visit.take().map(|v| (v.0, v.1));
            let to = a._JAZEERA_FILES;
            let _ = self
                .c
                .convert_selection(self.helper, a.XdndSelection, a.URI_LIST, to, data[2]);
        } else if e.type_ == a.XdndStatus {
            let Some(drag) = self
                .drag
                .as_mut()
                .filter(|d| d.over.is_some_and(|o| o.0 == source))
            else {
                return;
            };
            drag.waiting = false;
            drag.accepted = data[1] & 1 == 1;
            if drag.dropped.is_some() {
                self.drop_now();
            } else {
                self.drag_on();
            }
        } else if e.type_ == a.XdndFinished {
            self.drag = None;
        }
    }

    /// The window at this place that takes files.
    fn taker(&self, (x, y): (i16, i16)) -> Option<(Window, Window, u32)> {
        let a = self.atoms;
        let mut window = self.root;
        loop {
            let place = self.c.translate_coordinates(self.root, window, x, y).ok()?;
            window = Some(place.reply().ok()?.child).filter(|w| *w != NONE)?;
            let proxy = self
                .numbers(window, a.XdndProxy)
                .first()
                .copied()
                .unwrap_or(window);
            if let Some(version) = self.numbers(proxy, a.XdndAware).first() {
                return Some((window, proxy, (*version).min(5)));
            }
        }
    }

    /// Tells the window under the pointer about the file.
    fn drag_on(&mut self) {
        let a = self.atoms;
        let Some(place) = self
            .drag
            .as_mut()
            .filter(|d| !d.waiting)
            .and_then(|d| d.next.take())
        else {
            return;
        };
        // The island has this file already.
        let over = self.taker(place).filter(|o| self.at(o.0).is_none());
        let before = self.drag.as_ref().and_then(|d| d.over);
        if over != before {
            if let Some((window, to, _)) = before {
                self.tell(to, window, a.XdndLeave, [self.helper, 0, 0, 0, 0]);
            }
            if let Some((window, to, version)) = over {
                let data = [self.helper, version << 24, a.URI_LIST, 0, 0];
                self.tell(to, window, a.XdndEnter, data);
            }
        }
        if let Some((window, to, _)) = over {
            let at = (place.0 as u16 as u32) << 16 | place.1 as u16 as u32;
            let data = [self.helper, 0, at, CURRENT_TIME, a.XdndActionCopy];
            self.tell(to, window, a.XdndPosition, data);
        }
        if let Some(drag) = &mut self.drag {
            drag.accepted &= over == before;
            drag.waiting = over.is_some();
            drag.over = over;
        }
    }

    /// The button is up.
    fn drop_now(&mut self) {
        let a = self.atoms;
        // Its answer decides.
        let Some(drag) = self.drag.as_ref().filter(|d| !d.waiting) else {
            return;
        };
        match drag.over {
            Some((window, to, _)) if drag.accepted => {
                self.tell(to, window, a.XdndDrop, [self.helper, 0, CURRENT_TIME, 0, 0]);
            }
            Some((window, to, _)) => {
                self.tell(to, window, a.XdndLeave, [self.helper, 0, 0, 0, 0]);
                self.drag = None;
            }
            None => self.drag = None,
        }
    }

    // The keyboard.

    /// Asks the desktop to give the keyboard to the small window made for that. A
    /// window like the island's, which manages itself, never gets it.
    fn bring_writer(&self) {
        let Some(writer) = self.writer else { return };
        // 2 stands for a pager, whose wish window managers always follow.
        let data = [2, CURRENT_TIME, self.front, 0, 0];
        let message = ClientMessageEvent::new(32, writer, self.atoms._NET_ACTIVE_WINDOW, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        let _ = self.c.send_event(false, self.root, mask, message);
        // For a desktop without a window manager that knows this message.
        let supported = self.numbers(self.root, self.atoms._NET_CLIENT_LIST_STACKING);
        if supported.is_empty() && self.whole {
            let _ = self.c.set_input_focus(InputFocus::PARENT, writer, CURRENT_TIME);
        }
    }

    fn make_writer(&self, id: Id) -> Option<Window> {
        let near = &self.all[self.at(id)?].area;
        let a = self.atoms;
        let window = self.c.generate_id().ok()?;
        let look = CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .colormap(self.colormap)
            .event_mask(EventMask::KEY_PRESS | EventMask::FOCUS_CHANGE | EventMask::STRUCTURE_NOTIFY);
        let (x, y) = ((near.x + near.w / 2) as i16, near.y as i16);
        let class = WindowClass::INPUT_OUTPUT;
        let made = self
            .c
            .create_window(32, window, self.root, x, y, 1, 1, 0, class, self.visual, &look);
        made.ok()?;
        self.set(
            window,
            a._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[a._NET_WM_WINDOW_TYPE_UTILITY],
        );
        let state = [
            a._NET_WM_STATE_ABOVE,
            a._NET_WM_STATE_SKIP_TASKBAR,
            a._NET_WM_STATE_SKIP_PAGER,
        ];
        self.set(window, a._NET_WM_STATE, AtomEnum::ATOM, &state);
        // No frame, please.
        self.set(window, a._MOTIF_WM_HINTS, a._MOTIF_WM_HINTS, &[2, 0, 0, 0, 0]);
        self.set(window, a._NET_WM_WINDOW_OPACITY, AtomEnum::CARDINAL, &[0]);
        self.set(window, a.WM_PROTOCOLS, AtomEnum::ATOM, &[a.WM_DELETE_WINDOW]);
        // Where it goes is up to us, for window managers that arrange windows: at a
        // place we chose, and never larger.
        let hints = [
            1 | 4 | 16 | 32,
            x as u32,
            y as u32,
            1,
            1,
            1,
            1,
            1,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        self.set(
            window,
            AtomEnum::WM_NORMAL_HINTS.into(),
            AtomEnum::WM_SIZE_HINTS,
            &hints,
        );
        self.name(window);
        self.c.map_window(window).ok()?;
        Some(window)
    }

    fn name(&self, window: Window) {
        let class = b"jazeera-notch\0Jazeera-notch\0";
        for (name, kind, value) in [
            (AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), &class[..]),
            (AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), TITLE),
            (self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING, TITLE),
        ] {
            let _ = self
                .c
                .change_property8(PropMode::REPLACE, window, name, kind, value);
        }
    }

    /// The codes of `state::KEYS` on this keyboard.
    fn codes(&self) -> Vec<(usize, Keycode)> {
        let setup = self.c.setup();
        let (first, count) = (setup.min_keycode, setup.max_keycode - setup.min_keycode + 1);
        let map = self
            .c
            .get_keyboard_mapping(first, count)
            .ok()
            .and_then(|m| m.reply().ok());
        let Some(map) = map else { return Vec::new() };
        let rows = || map.keysyms.chunks(map.keysyms_per_keycode.max(1).into());
        let code = |(i, key): (usize, &island_core::state::Key)| {
            // Letters and digits have the number of their character, and Enter its own.
            let sym = match key.code {
                13 => 0xff0d,
                code => u32::from(code).to_owned() | if code >= 65 { 32 } else { 0 },
            };
            let at = rows().position(|row| row.contains(&sym))?;
            Some((i, first + at as u8))
        };
        KEYS.iter().enumerate().filter_map(code).collect()
    }

    /// Draws what is behind the island into a picture of our own.
    fn screen_copy(&self, area: Area) -> Option<Image> {
        let c = &self.c;
        c.composite_query_version(0, 4).ok()?.reply().ok()?;
        let formats = c.render_query_pict_formats().ok()?.reply().ok()?;
        let visuals = || {
            formats.screens[self.number]
                .depths
                .iter()
                .flat_map(|d| &d.visuals)
        };
        let format_of = |visual| visuals().find(|v| v.visual == visual).map(|v| v.format);
        let (w, h) = (area.w as u16, area.h as u16);
        let pixmap = PixmapWrapper::create_pixmap(c, 32, self.root, w, h).ok()?;
        let to = c.generate_id().ok()?;
        let plain = render::CreatePictureAux::new();
        c.render_create_picture(to, pixmap.pixmap(), format_of(self.visual)?, &plain)
            .ok()?;
        let black = render::Color {
            red: 0,
            green: 0,
            blue: 0,
            alpha: 0xffff,
        };
        let all = Rectangle {
            x: 0,
            y: 0,
            width: w,
            height: h,
        };
        c.render_fill_rectangles(PictOp::SRC, to, black, &[all]).ok()?;
        let add = |from: Drawable, visual, op, at: (i32, i32), size: (i32, i32)| {
            let picture = c.generate_id().ok()?;
            c.render_create_picture(picture, from, format_of(visual)?, &plain)
                .ok()?;
            let part = area.common(&Area {
                x: at.0,
                y: at.1,
                w: size.0,
                h: size.1,
            });
            let (from_x, from_y) = ((part.x - at.0) as i16, (part.y - at.1) as i16);
            let (to_x, to_y) = ((part.x - area.x) as i16, (part.y - area.y) as i16);
            let (w, h) = (part.w as u16, part.h as u16);
            c.render_composite(op, picture, NONE, to, from_x, from_y, 0, 0, to_x, to_y, w, h)
                .ok()?;
            c.render_free_picture(picture).ok()
        };
        let screen = &c.setup().roots[self.number];
        if let Some(wallpaper) = self.numbers(self.root, self.atoms._XROOTPMAP_ID).first() {
            let size = (screen.width_in_pixels.into(), screen.height_in_pixels.into());
            add(*wallpaper, screen.root_visual, PictOp::SRC, (0, 0), size);
        }
        let windows = c.query_tree(self.root).ok()?.reply().ok()?.children;
        let ours = |w: &Window| self.all.iter().any(|i| i.id == *w) || Some(*w) == self.writer;
        for window in windows.into_iter().filter(|w| !ours(w)) {
            let look = (
                c.get_window_attributes(window).ok()?,
                c.get_geometry(window).ok()?,
            );
            let (Ok(look), Ok(size)) = (look.0.reply(), look.1.reply()) else {
                continue;
            };
            let border = i32::from(size.border_width);
            let place = Area {
                x: size.x.into(),
                y: size.y.into(),
                w: i32::from(size.width) + border * 2,
                h: i32::from(size.height) + border * 2,
            };
            let seen = look.map_state == MapState::VIEWABLE && look.class == WindowClass::INPUT_OUTPUT;
            let common = place.common(&area);
            if !seen || common.w == 0 || common.h == 0 {
                continue;
            }
            let picture = c.generate_id().ok()?;
            if c.composite_name_window_pixmap(window, picture)
                .ok()?
                .check()
                .is_ok()
            {
                let op = if size.depth == 32 {
                    PictOp::OVER
                } else {
                    PictOp::SRC
                };
                add(picture, look.visual, op, (place.x, place.y), (place.w, place.h));
                c.free_pixmap(picture).ok()?;
            }
        }
        c.render_free_picture(to).ok()?;
        let copy = c
            .get_image(ImageFormat::Z_PIXMAP, pixmap.pixmap(), 0, 0, w, h, !0)
            .ok()?;
        let px = copy.reply().ok()?.data;
        let px = px
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u32::from_ne_bytes(*p) | 0xff00_0000);
        Some(Image {
            w: area.w as usize,
            h: area.h as usize,
            px: px.collect(),
        })
    }
}

/// The files in a list of addresses.
pub fn files_in(list: &str) -> Vec<String> {
    let lines = list
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let paths = lines.filter_map(files::path_of);
    paths.map(|p| p.to_string_lossy().into_owned()).collect()
}

impl Display for X11 {
    fn fd(&self) -> BorrowedFd<'_> {
        self.c.stream().as_fd()
    }

    fn poll(&mut self) -> Vec<Input> {
        loop {
            match self.c.poll_for_event() {
                Ok(Some(event)) => self.handle(event),
                Ok(None) => break,
                Err(_) => {
                    self.out.push(Input::Closed);
                    break;
                }
            }
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|d| d.dropped.is_some_and(|t| t <= Instant::now()))
        {
            self.drag = None;
        }
        let _ = self.c.flush();
        std::mem::take(&mut self.out)
    }

    fn due(&self) -> Option<Instant> {
        self.drag.as_ref()?.dropped
    }

    fn screens(&mut self) -> Vec<Screen> {
        let scale = self.scale();
        let monitors = self
            .c
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|m| m.reply().ok());
        let resources = self.c.randr_get_screen_resources_current(self.root).ok();
        let resources = resources.and_then(|r| r.reply().ok());
        // The first four numbers are the first desktop's. GNOME also tells it for each
        // screen, because its bar is only on one of them.
        let areas = |name| {
            let all = self.numbers(self.root, name);
            let area = |v: &[u32; 4]| Area {
                x: v[0] as i32,
                y: v[1] as i32,
                w: v[2] as i32,
                h: v[3] as i32,
            };
            all.as_chunks::<4>().0.iter().map(area).collect::<Vec<_>>()
        };
        let (each, whole) = (areas(self.atoms._GTK_WORKAREAS), areas(self.atoms._NET_WORKAREA));
        let desktop = self.numbers(self.root, self.atoms._NET_CURRENT_DESKTOP);
        let whole = whole
            .get(desktop.first().map_or(0, |d| *d as usize))
            .or(whole.first());
        let hz = |output: u32| {
            let resources = resources.as_ref()?;
            let time = resources.config_timestamp;
            let output = self.c.randr_get_output_info(output, time).ok()?.reply().ok()?;
            let crtc = self.c.randr_get_crtc_info(output.crtc, time).ok()?.reply().ok()?;
            let mode = resources.modes.iter().find(|m| m.id == crtc.mode)?;
            let dots = f32::from(mode.htotal) * f32::from(mode.vtotal);
            Some(mode.dot_clock as f32 / dots).filter(|hz| (20.0..1000.0).contains(hz))
        };
        let mut all: Vec<Screen> = Vec::new();
        for m in monitors.map(|m| m.monitors).unwrap_or_default() {
            let area = Area {
                x: m.x.into(),
                y: m.y.into(),
                w: m.width.into(),
                h: m.height.into(),
            };
            let own = each.iter().map(|a| a.common(&area)).find(|a| a.w > 0 && a.h > 0);
            let free = own.or(whole.map(|a| a.common(&area)));
            let name = self.c.get_atom_name(m.name).ok().and_then(|n| n.reply().ok());
            all.push(Screen {
                name: name
                    .map(|n| String::from_utf8_lossy(&n.name).into_owned())
                    .unwrap_or_default(),
                area,
                free: free
                    .filter(|f| f.w > area.w / 2 && f.h > area.h / 2)
                    .unwrap_or(area),
                scale,
                unit: scale,
                main: m.primary,
                hz: m.outputs.first().and_then(|o| hz(*o)).unwrap_or(60.0),
            });
        }
        if all.is_empty() {
            let screen = &self.c.setup().roots[self.number];
            let area = Area {
                x: 0,
                y: 0,
                w: screen.width_in_pixels.into(),
                h: screen.height_in_pixels.into(),
            };
            all.push(Screen {
                name: "screen".into(),
                area,
                free: whole.map_or(area, |w| w.common(&area)),
                scale,
                unit: scale,
                main: true,
                hz: 60.0,
            });
        }
        all.sort_by_key(|s| (s.area.x, s.area.y));
        all
    }

    fn open(&mut self, screen: &Screen, _: bool) -> Option<Id> {
        let (id, gc) = (self.c.generate_id().ok()?, self.c.generate_id().ok()?);
        let events = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::ENTER_WINDOW
            | EventMask::LEAVE_WINDOW;
        let look = CreateWindowAux::new()
            .background_pixmap(NONE)
            .border_pixel(0)
            .colormap(self.colormap)
            .override_redirect(1)
            // What is on show stays in the middle when the size changes.
            .bit_gravity(Gravity::NORTH)
            .event_mask(events);
        let class = WindowClass::INPUT_OUTPUT;
        let made = self
            .c
            .create_window(32, id, self.root, 0, 0, 1, 1, 0, class, self.visual, &look);
        made.ok()?.check().ok()?;
        self.c
            .create_gc(gc, id, &CreateGCAux::new().graphics_exposures(0))
            .ok()?;
        let a = self.atoms;
        self.name(id);
        self.set(
            id,
            a._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[a._NET_WM_WINDOW_TYPE_NOTIFICATION],
        );
        self.set(id, a._COMPTON_SHADOW, AtomEnum::CARDINAL, &[0]);
        self.set(id, a.XdndAware, AtomEnum::ATOM, &[5]);
        self.all.push(Island {
            id,
            gc,
            scale: screen.scale,
            store: Store::Own(Vec::new()),
            w: 0,
            h: 0,
            area: Area::default(),
            hit: Rectangle::default(),
            visible: true,
            mapped: false,
            busy: None,
        });
        Some(id)
    }

    fn close(&mut self, id: Id) {
        if let Some(i) = self.at(id) {
            let w = self.all.remove(i);
            if let Store::Shared(_, segment) = w.store {
                let _ = self.c.shm_detach(segment);
            }
            let _ = self.c.free_gc(w.gc);
            let _ = self.c.destroy_window(w.id);
        }
    }

    fn show(&mut self, id: Id, visible: bool) {
        let Some(i) = self.at(id) else { return };
        let w = &mut self.all[i];
        w.visible = visible;
        if !visible && w.mapped {
            w.mapped = false;
            let _ = self.c.unmap_window(id);
        } else if visible && !w.mapped && w.w > 0 {
            w.mapped = true;
            let _ = self.c.map_window(id);
        }
    }

    fn begin(&mut self, id: Id, size: (f32, f32)) -> Option<Sheet> {
        let i = self.at(id)?;
        if let Some(last) = self.all[i].busy.take() {
            // By now this has been answered, except when the computer is very busy.
            let _ = self.c.flush();
            let _ = self.c.wait_for_reply(last);
        }
        let w = &mut self.all[i];
        let mut width = (size.0 * w.scale).ceil() as usize;
        // Screens have an even width, and an exact middle keeps the edges sharp.
        width += width & 1;
        let height = (size.1 * w.scale).ceil() as usize;
        let mut fresh = (w.w, w.h) != (width, height);
        (w.w, w.h) = (width, height);
        let pixels = width * height;
        let suits = match &w.store {
            Store::Shared(memory, _) => memory.suits(pixels),
            Store::Own(px) => !self.shared && px.len() == pixels,
        };
        if !suits {
            fresh = true;
            if let Store::Shared(_, segment) = &w.store {
                let _ = self.c.shm_detach(*segment);
            }
            w.store = Store::Own(Vec::new());
            let attach = || {
                let memory = Shared::new(pixels).ok()?;
                let segment = self.c.generate_id().ok()?;
                let file = memory.as_fd().try_clone_to_owned().ok()?;
                self.c.shm_attach_fd(segment, file, true).ok()?.check().ok()?;
                Some(Store::Shared(memory, segment))
            };
            match attach().filter(|_| self.shared) {
                Some(store) => w.store = store,
                None => {
                    self.shared = false;
                    w.store = Store::Own(vec![0; pixels]);
                }
            }
        }
        Some(Sheet {
            w: width,
            h: height,
            fresh,
        })
    }

    fn pixels(&mut self, id: Id) -> &mut [u32] {
        let Some(i) = self.at(id) else { return &mut [] };
        let w = &mut self.all[i];
        let length = w.w * w.h;
        match &mut w.store {
            Store::Shared(memory, _) => &mut memory.pixels()[..length],
            Store::Own(px) => px,
        }
    }

    fn end(&mut self, id: Id, place: Place, changed: Option<[usize; 4]>) {
        let Some(i) = self.at(id) else { return };
        if !self.composited && changed.is_none() {
            self.cut_out(i);
        }
        let w = &mut self.all[i];
        let area = Area {
            x: (place.middle - w.w as f32 / 2.0).round() as i32,
            y: place.top.round() as i32,
            w: w.w as i32,
            h: w.h as i32,
        };
        if area != w.area {
            w.area = area;
            let to = ConfigureWindowAux::new().x(area.x).y(area.y);
            let _ = self
                .c
                .configure_window(id, &to.width(area.w as u32).height(area.h as u32));
        }
        let (w, scale) = ((w.w, w.h), w.scale);
        self.put(i, changed.unwrap_or([0, 0, w.0, w.1]));
        let hit = place.hit.scaled(scale);
        self.set_hit(
            i,
            Rectangle {
                x: hit.x.floor() as i16,
                y: hit.y.floor() as i16,
                width: hit.w.ceil() as u16,
                height: hit.h.ceil() as u16,
            },
        );
        self.show(id, self.all[i].visible);
        if let Ok(question) = self.c.get_input_focus() {
            self.all[i].busy = Some(question.sequence_number());
            // Its answer is asked for by number, before the next frame.
            std::mem::forget(question);
        }
    }

    fn paced(&self) -> bool {
        false
    }

    fn keyboard(&mut self, id: Option<Id>) {
        if id.is_some() == self.writer.is_some() {
            return;
        }
        if let Some(writer) = self.writer.take() {
            self.keys = None;
            let _ = self.c.destroy_window(writer);
        }
        let Some(id) = id else { return };
        self.writer = self.make_writer(id);
        let layout = || {
            self.c.setup_xkb_extension().ok()?;
            self.c.get_xkb_keymap(self.c.get_xkb_core_device_id().ok()?).ok()
        };
        self.keys = layout().map(|l| Keys::new(&l));
    }

    fn shares_keys(&self) -> bool {
        self.whole
    }

    fn hold_keys(&mut self, wanted: u16) -> u16 {
        // On a Wayland desktop only X11 programs would leave us the keys.
        if !self.whole || wanted == self.held.0 {
            return self.held.1;
        }
        // Caps Lock and Num Lock make no difference.
        let locks = [0, 2, 16, 18].map(|m| ModMask::from(m | 8u16));
        for (_, code) in std::mem::take(&mut self.held.2) {
            for mods in locks {
                let _ = self.c.ungrab_key(code, self.root, mods);
            }
        }
        let mut got = 0;
        let codes = if wanted == 0 { Vec::new() } else { self.codes() };
        for (i, code) in codes.into_iter().filter(|(i, _)| wanted >> i & 1 == 1) {
            let grab = |mods| {
                let mode = GrabMode::ASYNC;
                let grab = self.c.grab_key(false, self.root, mods, code, mode, mode).ok()?;
                grab.check().ok()
            };
            // Another program may have it already.
            if locks.into_iter().all(|m| grab(m).is_some()) {
                got |= 1 << i;
                self.held.2.push((i, code));
            }
        }
        (self.held.0, self.held.1) = (wanted, got);
        got
    }

    fn copy(&mut self, text: &str) {
        self.copied = Some(text.into());
        let _ = self
            .c
            .set_selection_owner(self.helper, self.atoms.CLIPBOARD, CURRENT_TIME);
    }

    fn paste(&mut self) {
        match &self.copied {
            Some(text) => self.out.push(Input::Clipboard(text.clone(), true)),
            None => self.ask(
                self.atoms.CLIPBOARD,
                self.atoms.UTF8_STRING,
                self.atoms._JAZEERA_PASTE,
            ),
        }
    }

    fn watch_clipboard(&mut self, on: bool) {
        self.watching = on;
        let mask = match on {
            true => xfixes::SelectionEventMask::SET_SELECTION_OWNER,
            false => xfixes::SelectionEventMask::from(0u32),
        };
        let _ = self
            .c
            .xfixes_select_selection_input(self.helper, self.atoms.CLIPBOARD, mask);
    }

    fn drag_out(&mut self, _: Id, path: &str) {
        let events = EventMask::POINTER_MOTION | EventMask::BUTTON_RELEASE;
        let mode = GrabMode::ASYNC;
        let grab = self
            .c
            .grab_pointer(false, self.root, events, mode, mode, NONE, NONE, CURRENT_TIME);
        let grabbed = grab
            .ok()
            .and_then(|g| g.reply().ok())
            .is_some_and(|g| g.status == GrabStatus::SUCCESS);
        if !grabbed {
            return;
        }
        let _ = self
            .c
            .set_selection_owner(self.helper, self.atoms.XdndSelection, CURRENT_TIME);
        self.drag = Some(Drag {
            list: format!("{}\r\n", files::address_of(path)),
            over: None,
            accepted: false,
            waiting: false,
            next: None,
            dropped: None,
        });
    }

    fn behind(&mut self, area: Area) -> Option<Image> {
        if !self.whole || !self.composited || area.w <= 0 || area.h <= 0 {
            return None;
        }
        self.screen_copy(area)
    }
}
