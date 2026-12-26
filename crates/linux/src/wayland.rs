//! The island on Wayland desktops that have a place for bars and the like: KDE, Sway,
//! Hyprland, COSMIC and others, though not GNOME.
//!
//! Every window here is a see-through sheet over the free part of a screen, on which a
//! smaller one with the island moves. So the island changes its size and place in one
//! step, and the pointer always knows where it is on the screen. The large sheet costs
//! nothing, since it is a single pixel that the desktop stretches.

use crate::display::{Area, Display, Id, Input, Place, Screen, Sheet};
use crate::event::{Event as News, Notify};
use crate::files;
use crate::keys::{Keys, layout};
use crate::shared::Shared;
use crate::x11::files_in;
use island_core::canvas::{Image, Rect};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use wayland_client::backend::{ObjectId, WaylandError};
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{DndAction, WlDataDeviceManager},
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_keyboard::{self, WlKeyboard},
    wl_output::{self, WlOutput},
    wl_pointer::{self, WlPointer},
    wl_region::WlRegion,
    wl_registry::{self, WlRegistry},
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface,
    wl_surface::WlSurface,
    wl_touch::{self, WlTouch},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::ext::data_control::v1::client as ext;
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1::ZxdgOutputManagerV1,
    zxdg_output_v1::{self, ZxdgOutputV1},
};
use wayland_protocols_wlr::data_control::v1::client as wlr;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

const FILES: &str = "text/uri-list";
const TEXTS: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
/// A password manager marks what nobody should remember.
const SECRET: &str = "x-kde-passwordManagerHint";
/// Marks what we have copied ourselves.
const OURS: &str = "application/x-jazeera-notch";
const MAX_TEXT: u64 = 4 * 1024 * 1024;
const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
/// How far a touchpad scrolls for one row.
const ROW: f64 = 15.0;

struct Buffer {
    memory: Shared,
    pool: WlShmPool,
    buffer: WlBuffer,
    w: usize,
    h: usize,
    /// The desktop still reads it.
    used: bool,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}

struct Window {
    id: Id,
    /// The number of its screen in the registry.
    screen: u32,
    back: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    back_view: WpViewport,
    front: WlSurface,
    sub: WlSubsurface,
    view: WpViewport,
    fraction: Option<WpFractionalScaleV1>,
    /// The size of the large sheet, once it is known.
    free: Option<(i32, i32)>,
    /// The large sheet has its pixel.
    filled: bool,
    buffers: Vec<Buffer>,
    /// The one drawn last.
    last: usize,
    /// Logical size of the frame.
    size: (i32, i32),
    /// Where the island's own sheet is on the large one.
    at: (i32, i32),
    hit: [i32; 4],
    /// The desktop has not shown the last frame yet.
    waiting: bool,
}

#[derive(Default)]
struct Output {
    output: Option<WlOutput>,
    name: String,
    place: (i32, i32),
    /// In pixels.
    size: (i32, i32),
    hz: f32,
    whole_scale: i32,
    /// The exact one, once a window on it has heard of it.
    scale: Option<f32>,
    free: Option<(i32, i32)>,
}

/// Something that is copied or dragged, from another program.
enum Offer {
    Plain(WlDataOffer),
    Wlr(wlr::zwlr_data_control_offer_v1::ZwlrDataControlOfferV1),
    Ext(ext::ext_data_control_offer_v1::ExtDataControlOfferV1),
}

impl Offer {
    fn receive(&self, kind: &str, to: BorrowedFd) {
        match self {
            Self::Plain(o) => o.receive(kind.into(), to),
            Self::Wlr(o) => o.receive(kind.into(), to),
            Self::Ext(o) => o.receive(kind.into(), to),
        }
    }

    fn destroy(&self) {
        match self {
            Self::Plain(o) => o.destroy(),
            Self::Wlr(o) => o.destroy(),
            Self::Ext(o) => o.destroy(),
        }
    }
}

/// The two forms of the protocol that lets a program follow the clipboard.
enum Clipboard {
    Wlr(
        wlr::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
        Option<wlr::zwlr_data_control_device_v1::ZwlrDataControlDeviceV1>,
    ),
    Ext(
        ext::ext_data_control_manager_v1::ExtDataControlManagerV1,
        Option<ext::ext_data_control_device_v1::ExtDataControlDeviceV1>,
    ),
}

#[derive(Default)]
struct Globals {
    compositor: Option<WlCompositor>,
    subcompositor: Option<WlSubcompositor>,
    shm: Option<WlShm>,
    viewporter: Option<WpViewporter>,
    shell: Option<ZwlrLayerShellV1>,
    fractions: Option<WpFractionalScaleManagerV1>,
    shapes: Option<WpCursorShapeManagerV1>,
    drags: Option<WlDataDeviceManager>,
    seat: Option<WlSeat>,
    places: Option<ZxdgOutputManagerV1>,
}

struct Desk {
    notify: Notify,
    globals: Globals,
    outputs: Vec<(u32, Output)>,
    windows: Vec<Window>,
    /// One see-through pixel.
    pixel: Option<Buffer>,
    last: Id,
    out: Vec<Input>,

    pointer: Option<WlPointer>,
    cursor: Option<WpCursorShapeDeviceV1>,
    touch: Option<WlTouch>,
    keyboard: Option<WlKeyboard>,
    /// The window under the pointer, and where on its large sheet.
    under: Option<(Id, (f32, f32))>,
    finger: Option<i32>,
    /// Of the last click, which the desktop wants to know for a drag.
    serial: u32,
    wheel: (i32, f64),

    /// The keyboard's layout, as a file and its length.
    layout: Option<(OwnedFd, u32)>,
    keys: Option<Keys>,
    writer: Option<Id>,
    /// How many times in a second a held key repeats, and after how long.
    repeat: (u32, u32),
    /// The held key, and when it repeats next.
    repeating: Option<(u32, Instant)>,

    clipboard: Option<Clipboard>,
    drags: Option<WlDataDevice>,
    /// The kinds of everything that is on offer.
    kinds: HashMap<ObjectId, Vec<String>>,
    /// What is in the clipboard.
    selection: Option<(Offer, Vec<String>)>,
    /// What was there from the start is no news.
    listed: bool,
    watching: bool,
    copied: Option<Arc<str>>,
    /// Something is held over a window, whose number is here if it takes that.
    visit: Option<(Option<Id>, WlDataOffer)>,
    /// Files that are being read, and whether that is done.
    taking: Option<(WlDataOffer, Arc<AtomicBool>)>,
    /// The addresses of the files on their way out.
    dragged: Option<Arc<str>>,
}

pub struct Wayland {
    connection: Connection,
    queue: EventQueue<Desk>,
    desk: Desk,
}

type Q = QueueHandle<Desk>;

impl Wayland {
    /// Nothing if this desktop has no place for the island.
    pub fn connect(notify: Notify) -> Option<Self> {
        let connection = Connection::connect_to_env().ok()?;
        let mut queue = connection.new_event_queue();
        let mut desk = Desk {
            notify,
            globals: Globals::default(),
            outputs: Vec::new(),
            windows: Vec::new(),
            pixel: None,
            last: 0,
            out: Vec::new(),
            pointer: None,
            cursor: None,
            touch: None,
            keyboard: None,
            under: None,
            finger: None,
            serial: 0,
            wheel: (0, 0.0),
            layout: None,
            keys: None,
            writer: None,
            repeat: (25, 500),
            repeating: None,
            clipboard: None,
            drags: None,
            kinds: HashMap::new(),
            selection: None,
            listed: false,
            watching: false,
            copied: None,
            visit: None,
            taking: None,
            dragged: None,
        };
        let q = queue.handle();
        connection.display().get_registry(&q, ());
        queue.roundtrip(&mut desk).ok()?;
        let g = &desk.globals;
        g.shell.as_ref().and(g.viewporter.as_ref())?;
        g.compositor.as_ref().and(g.subcompositor.as_ref())?;
        desk.pixel = Some(desk.buffer(&q, 1, 1)?);
        desk.follow_seat(&q);
        // What the screens and the seat are like.
        queue.roundtrip(&mut desk).ok()?;
        queue.roundtrip(&mut desk).ok()?;
        desk.out.clear();
        Some(Self {
            connection,
            queue,
            desk,
        })
    }
}

impl Desk {
    fn window(&mut self, id: Id) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    fn output(&mut self, number: u32) -> Option<&mut Output> {
        self.outputs.iter_mut().find(|o| o.0 == number).map(|o| &mut o.1)
    }

    /// The window a surface belongs to.
    fn owner(&self, surface: &WlSurface) -> Option<Id> {
        let is = |w: &&Window| w.back == *surface || w.front == *surface;
        self.windows.iter().find(is).map(|w| w.id)
    }

    fn follow_seat(&mut self, q: &Q) {
        let Some(seat) = &self.globals.seat else { return };
        if self.drags.is_none() {
            self.drags = self
                .globals
                .drags
                .as_ref()
                .map(|d| d.get_data_device(seat, q, ()));
        }
        match &mut self.clipboard {
            Some(Clipboard::Wlr(m, d @ None)) => *d = Some(m.get_data_device(seat, q, ())),
            Some(Clipboard::Ext(m, d @ None)) => *d = Some(m.get_data_device(seat, q, ())),
            _ => {}
        }
    }

    fn buffer(&self, q: &Q, w: usize, h: usize) -> Option<Buffer> {
        let memory = Shared::new(w * h).ok()?;
        let shm = self.globals.shm.as_ref()?;
        let pool = shm.create_pool(memory.as_fd(), memory.length() as i32 * 4, q, ());
        let buffer = cut(&pool, w, h, q);
        Some(Buffer {
            memory,
            pool,
            buffer,
            w,
            h,
            used: false,
        })
    }

    fn scale(&self, screen: u32) -> f32 {
        let output = self.outputs.iter().find(|o| o.0 == screen);
        output.map_or(1.0, |(_, o)| o.scale.unwrap_or(o.whole_scale.max(1) as f32))
    }

    /// The pointer is at this place of a large sheet.
    fn moved(&mut self, id: Id, global: (f32, f32)) {
        self.under = Some((id, global));
        let Some(at) = self.window(id).map(|w| w.at) else {
            return;
        };
        if matches!(self.out.last(), Some(Input::Move { id: same, .. }) if *same == id) {
            self.out.pop();
        }
        self.out.push(Input::Move {
            id,
            at: (global.0 - at.0 as f32, global.1 - at.1 as f32),
            global,
        });
    }

    // The keyboard.

    fn load_keys(&mut self) {
        let read = |(file, length): &(OwnedFd, u32)| {
            let file = std::fs::File::from(file.try_clone().ok()?);
            let mut text = vec![0; *length as usize];
            file.read_exact_at(&mut text, 0).ok()?;
            while text.last() == Some(&0) {
                text.pop();
            }
            layout(&text)
        };
        self.keys = self.layout.as_ref().and_then(read).map(|l| Keys::new(&l));
    }

    fn press(&mut self, code: u32) {
        let key = self.keys.as_mut().and_then(|k| k.press(code + 8));
        self.out.extend(key.map(Input::Key));
    }

    // What is copied and dragged.

    /// Reads one kind of an offer on a thread of its own, because the program that has
    /// it may take its time.
    fn receive(&self, offer: &Offer, kind: &str, then: impl FnOnce(String) + Send + 'static) {
        let Ok((from, to)) = std::io::pipe() else { return };
        offer.receive(kind, to.as_fd());
        let read = move || {
            let mut bytes = Vec::new();
            let _ = from.take(MAX_TEXT).read_to_end(&mut bytes);
            then(String::from_utf8_lossy(&bytes).into_owned());
        };
        let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(read);
    }

    fn read_selection(&self, asked: bool) {
        let Some((offer, kinds)) = &self.selection else {
            return;
        };
        let Some(kind) = TEXTS.iter().find(|t| kinds.iter().any(|k| k == *t)) else {
            return;
        };
        let notify = self.notify.clone();
        self.receive(offer, kind, move |text| notify.send(News::Clipboard(text, asked)));
    }

    fn selected(&mut self, offer: Option<(Offer, ObjectId)>) {
        let first = !std::mem::replace(&mut self.listed, true);
        if let Some((old, _)) = self.selection.take() {
            old.destroy();
        }
        let Some((offer, id)) = offer else { return };
        let kinds = self.kinds.remove(&id).unwrap_or_default();
        let skip = first || kinds.iter().any(|k| k == SECRET || k == OURS);
        self.selection = Some((offer, kinds));
        if self.watching && !skip {
            self.read_selection(false);
        }
    }

    fn give(&self, text: &Option<Arc<str>>, to: OwnedFd) {
        let Some(text) = text.clone() else { return };
        // The program that asked may read slowly.
        let write = move || drop(std::fs::File::from(to).write_all(text.as_bytes()));
        let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(write);
    }
}

/// The closest place that is a whole number of pixels, or everything would look soft.
/// With some scales there is none.
fn sharp(at: i32, scale: f32) -> i32 {
    let whole = |v: &i32| (*v as f32 * scale).fract() == 0.0;
    [0, 1, -1, 2, -2]
        .map(|by| at + by)
        .into_iter()
        .find(whole)
        .unwrap_or(at)
}

fn cut(pool: &WlShmPool, w: usize, h: usize, q: &Q) -> WlBuffer {
    pool.create_buffer(
        0,
        w as i32,
        h as i32,
        w as i32 * 4,
        wl_shm::Format::Argb8888,
        q,
        (),
    )
}

impl Display for Wayland {
    fn fd(&self) -> BorrowedFd<'_> {
        self.queue.as_fd()
    }

    fn poll(&mut self) -> Vec<Input> {
        let mut read = || -> Result<(), WaylandError> {
            let broken = |_| WaylandError::Io(std::io::ErrorKind::BrokenPipe.into());
            self.queue.dispatch_pending(&mut self.desk).map_err(broken)?;
            if let Some(guard) = self.queue.prepare_read() {
                match guard.read() {
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    other => drop(other?),
                }
            }
            self.queue.dispatch_pending(&mut self.desk).map_err(broken)?;
            Ok(())
        };
        if read().is_err() {
            self.desk.out.push(Input::Closed);
        }
        let desk = &mut self.desk;
        if let Some((code, at)) = desk.repeating
            && at <= Instant::now()
        {
            let pause = Duration::from_millis(1000 / u64::from(desk.repeat.0.max(1)));
            desk.repeating = Some((code, Instant::now() + pause));
            desk.press(code);
        }
        if let Some((offer, _)) = desk.taking.take_if(|t| t.1.load(Ordering::Acquire)) {
            offer.finish();
            offer.destroy();
        }
        let _ = self.connection.flush();
        std::mem::take(&mut desk.out)
    }

    fn due(&self) -> Option<Instant> {
        self.desk.repeating.map(|r| r.1)
    }

    fn screens(&mut self) -> Vec<Screen> {
        let mut all: Vec<Screen> = Vec::new();
        let mut places = Vec::new();
        for (number, o) in &self.desk.outputs {
            let scale = self.desk.scale(*number);
            let whole = |v: i32| (v as f32 / scale).round() as i32;
            let (w, h) = o.free.unwrap_or((whole(o.size.0), whole(o.size.1)));
            if w <= 0 || h <= 0 {
                continue;
            }
            // Every screen has its own coordinates here, which begin where it is free.
            let area = Area { x: 0, y: 0, w, h };
            places.push((o.place, all.len()));
            all.push(Screen {
                name: o.name.clone(),
                area,
                free: area,
                scale,
                unit: 1.0,
                main: false,
                hz: o.hz,
            });
        }
        places.sort();
        let mut all: Vec<Screen> = places.into_iter().map(|p| all[p.1].clone()).collect();
        // Wayland has no main screen.
        if let Some(first) = all.first_mut() {
            first.main = true;
        }
        all
    }

    fn open(&mut self, screen: &Screen, above: bool) -> Option<Id> {
        let q = self.queue.handle();
        let desk = &mut self.desk;
        let (number, output) = desk.outputs.iter().find(|o| o.1.name == screen.name)?;
        let (screen, g) = (*number, &desk.globals);
        let compositor = g.compositor.as_ref()?;
        let (back, front) = (
            compositor.create_surface(&q, ()),
            compositor.create_surface(&q, ()),
        );
        let viewporter = g.viewporter.as_ref()?;
        let nothing = compositor.create_region(&q, ());
        front.set_input_region(Some(&nothing));
        back.set_input_region(Some(&nothing));
        nothing.destroy();
        let sub = g.subcompositor.as_ref()?.get_subsurface(&front, &back, &q, ());
        let (shell, name) = (g.shell.as_ref()?, "jazeera-notch".to_string());
        // Windows that fill the screen are above the one layer and below the other.
        let height = if above { Layer::Overlay } else { Layer::Top };
        let layer = shell.get_layer_surface(&back, output.output.as_ref(), height, name, &q, ());
        layer.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
        desk.last += 1;
        let id = desk.last;
        let fraction = g
            .fractions
            .as_ref()
            .map(|f| f.get_fractional_scale(&front, &q, screen));
        desk.windows.push(Window {
            id,
            screen,
            back_view: viewporter.get_viewport(&back, &q, ()),
            view: viewporter.get_viewport(&front, &q, ()),
            fraction,
            layer,
            sub,
            free: None,
            filled: false,
            buffers: Vec::new(),
            last: 0,
            size: (0, 0),
            at: (0, 0),
            hit: [0; 4],
            waiting: false,
            back: back.clone(),
            front,
        });
        back.commit();
        // The desktop answers with the size, before which nothing can be shown.
        for _ in 0..3 {
            self.queue.roundtrip(&mut self.desk).ok()?;
            if self.desk.window(id)?.free.is_some() {
                break;
            }
        }
        Some(id)
    }

    fn close(&mut self, id: Id) {
        let desk = &mut self.desk;
        let Some(i) = desk.windows.iter().position(|w| w.id == id) else {
            return;
        };
        desk.under.take_if(|u| u.0 == id);
        desk.writer.take_if(|w| *w == id);
        let w = desk.windows.remove(i);
        if let Some(fraction) = &w.fraction {
            fraction.destroy();
        }
        w.view.destroy();
        w.back_view.destroy();
        w.sub.destroy();
        w.front.destroy();
        w.layer.destroy();
        w.back.destroy();
    }

    fn show(&mut self, id: Id, visible: bool) {
        let Some(w) = self.desk.window(id) else { return };
        // The next frame brings it back.
        if !visible {
            w.front.attach(None, 0, 0);
            w.front.commit();
            w.back.commit();
        }
    }

    fn begin(&mut self, id: Id, size: (f32, f32)) -> Option<Sheet> {
        let q = self.queue.handle();
        let screen = self.desk.window(id)?.screen;
        let scale = self.desk.scale(screen);
        let w = self.desk.window(id)?;
        if w.waiting || w.free.is_none() {
            return None;
        }
        // An exact middle keeps the edges sharp, in units as well as in pixels.
        let pixels = |v: i32| (v as f32 * scale).round() as usize;
        let mut wide = size.0.ceil() as i32;
        wide += wide & 1;
        let exact = |v: i32| pixels(v) & 1 == 0 && (v as f32 * scale).fract() == 0.0;
        wide = (0..8).map(|i| wide + i * 2).find(|v| exact(*v)).unwrap_or(wide);
        let high = size.1.ceil() as i32;
        w.size = (wide, high);
        let (pw, ph) = (pixels(wide), pixels(high));
        let last = w.last;
        let free = |b: &Buffer| !b.used && b.memory.suits(pw * ph);
        let mut order = std::iter::once(last).chain(0..w.buffers.len());
        let found = order.find(|i| w.buffers.get(*i).is_some_and(free));
        // Those that no longer fit are not needed again.
        let i = found.unwrap_or_else(|| {
            w.buffers.retain(|b| b.used || b.memory.suits(pw * ph));
            w.buffers.len()
        });
        if found.is_none() {
            let new = self.desk.buffer(&q, pw, ph)?;
            let w = self.desk.window(id)?;
            // More than this only happens if the desktop never gives them back.
            if w.buffers.len() >= 4 {
                w.buffers.clear();
            }
            let i = w.buffers.len();
            w.buffers.push(new);
            w.last = i;
            return Some(Sheet {
                w: pw,
                h: ph,
                fresh: true,
            });
        }
        let mut fresh = i != last;
        w.last = i;
        if (w.buffers[i].w, w.buffers[i].h) != (pw, ph) {
            let b = &mut w.buffers[i];
            b.buffer.destroy();
            b.buffer = cut(&b.pool, pw, ph, &q);
            (b.w, b.h) = (pw, ph);
            fresh = true;
        } else if fresh
            && let Ok([from, to]) = w.buffers.get_disjoint_mut([last, i])
            && (from.w, from.h) == (pw, ph)
        {
            to.memory.pixels()[..pw * ph].copy_from_slice(&from.memory.pixels()[..pw * ph]);
            fresh = false;
        }
        Some(Sheet { w: pw, h: ph, fresh })
    }

    fn pixels(&mut self, id: Id) -> &mut [u32] {
        let Some(w) = self.desk.window(id) else {
            return &mut [];
        };
        match w.buffers.get_mut(w.last) {
            Some(b) => &mut b.memory.pixels()[..b.w * b.h],
            None => &mut [],
        }
    }

    fn end(&mut self, id: Id, place: Place, changed: Option<[usize; 4]>) {
        let q = self.queue.handle();
        let compositor = self.desk.globals.compositor.clone();
        let pixel = self.desk.pixel.as_ref().map(|p| p.buffer.clone());
        let scale = self
            .desk
            .window(id)
            .map(|w| w.screen)
            .map_or(1.0, |s| self.desk.scale(s));
        let Some(w) = self.desk.window(id) else { return };
        let Some(b) = w.buffers.get_mut(w.last) else {
            return;
        };
        b.used = true;
        w.front.attach(Some(&b.buffer), 0, 0);
        let [left, top, right, bottom] = changed.unwrap_or([0, 0, b.w, b.h]).map(|v| v as i32);
        w.front.damage_buffer(left, top, right - left, bottom - top);
        w.view.set_destination(w.size.0, w.size.1);
        w.front.frame(&q, id);
        w.waiting = true;
        w.front.commit();
        w.at = (
            sharp((place.middle - w.size.0 as f32 / 2.0).round() as i32, scale),
            sharp(place.top.round() as i32, scale),
        );
        w.sub.set_position(w.at.0, w.at.1);
        let Rect {
            x,
            y,
            w: wide,
            h: high,
        } = place.hit;
        let hit = [
            w.at.0 + x.floor() as i32,
            w.at.1 + y.floor() as i32,
            wide.ceil() as i32,
            high.ceil() as i32,
        ];
        if hit != w.hit
            && let Some(compositor) = compositor
        {
            w.hit = hit;
            let region = compositor.create_region(&q, ());
            region.add(hit[0], hit[1], hit[2], hit[3]);
            w.back.set_input_region(Some(&region));
            region.destroy();
        }
        if !w.filled
            && let (Some(pixel), Some(free)) = (pixel, w.free)
        {
            w.filled = true;
            w.back_view.set_destination(free.0, free.1);
            w.back.attach(Some(&pixel), 0, 0);
            w.back.damage_buffer(0, 0, 1, 1);
        }
        w.back.commit();
    }

    fn paced(&self) -> bool {
        true
    }

    fn keyboard(&mut self, id: Option<Id>) {
        let desk = &mut self.desk;
        if id == desk.writer {
            return;
        }
        let before = std::mem::replace(&mut desk.writer, id);
        for (id, wish) in [
            (before, KeyboardInteractivity::None),
            (id, KeyboardInteractivity::Exclusive),
        ] {
            if let Some(w) = id.and_then(|id| desk.window(id)) {
                w.layer.set_keyboard_interactivity(wish);
                w.back.commit();
            }
        }
        if id.is_some() {
            desk.load_keys();
        } else {
            (desk.keys, desk.repeating) = (None, None);
        }
    }

    fn shares_keys(&self) -> bool {
        false
    }

    fn hold_keys(&mut self, _: u16) -> u16 {
        0
    }

    fn copy(&mut self, text: &str) {
        let q = self.queue.handle();
        let desk = &mut self.desk;
        desk.copied = Some(text.into());
        let kinds = TEXTS.into_iter().chain([OURS]).map(String::from);
        match &desk.clipboard {
            Some(Clipboard::Wlr(manager, Some(device))) => {
                let source = manager.create_data_source(&q, ());
                kinds.for_each(|k| source.offer(k));
                device.set_selection(Some(&source));
            }
            Some(Clipboard::Ext(manager, Some(device))) => {
                let source = manager.create_data_source(&q, ());
                kinds.for_each(|k| source.offer(k));
                device.set_selection(Some(&source));
            }
            _ => {
                if let (Some(manager), Some(device)) = (&desk.globals.drags, &desk.drags) {
                    let source = manager.create_data_source(&q, false);
                    kinds.for_each(|k| source.offer(k));
                    device.set_selection(Some(&source), desk.serial);
                }
            }
        }
    }

    fn paste(&mut self) {
        self.desk.read_selection(true);
    }

    fn watch_clipboard(&mut self, on: bool) {
        self.desk.watching = on;
    }

    fn drag_out(&mut self, id: Id, path: &str) {
        let q = self.queue.handle();
        let desk = &mut self.desk;
        let (Some(manager), Some(device)) = (&desk.globals.drags, &desk.drags) else {
            return;
        };
        let Some(w) = desk.windows.iter().find(|w| w.id == id) else {
            return;
        };
        let source = manager.create_data_source(&q, true);
        source.offer(FILES.into());
        if source.version() >= 3 {
            source.set_actions(DndAction::Copy);
        }
        device.start_drag(Some(&source), &w.back, None, desk.serial);
        desk.dragged = Some(format!("{}\r\n", files::address_of(path)).into());
    }

    fn behind(&mut self, _: Area) -> Option<Image> {
        None
    }
}

// What the desktop tells us.

impl Dispatch<WlRegistry, ()> for Desk {
    fn event(desk: &mut Self, r: &WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, q: &Q) {
        match e {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                let g = &mut desk.globals;
                match interface.as_str() {
                    "wl_compositor" => g.compositor = Some(r.bind(name, version.min(4), q, ())),
                    "wl_subcompositor" => g.subcompositor = Some(r.bind(name, 1, q, ())),
                    "wl_shm" => g.shm = Some(r.bind(name, 1, q, ())),
                    "wp_viewporter" => g.viewporter = Some(r.bind(name, 1, q, ())),
                    "zwlr_layer_shell_v1" => g.shell = Some(r.bind(name, version.min(4), q, ())),
                    "wp_fractional_scale_manager_v1" => g.fractions = Some(r.bind(name, 1, q, ())),
                    "wp_cursor_shape_manager_v1" => g.shapes = Some(r.bind(name, 1, q, ())),
                    "wl_data_device_manager" => g.drags = Some(r.bind(name, version.min(3), q, ())),
                    // From version 8 on, wheels count in another way.
                    "wl_seat" if g.seat.is_none() => g.seat = Some(r.bind(name, version.min(7), q, ())),
                    "zwlr_data_control_manager_v1" if desk.clipboard.is_none() => {
                        desk.clipboard = Some(Clipboard::Wlr(r.bind(name, 1, q, ()), None));
                    }
                    "ext_data_control_manager_v1" => {
                        desk.clipboard = Some(Clipboard::Ext(r.bind(name, 1, q, ()), None));
                    }
                    "zxdg_output_manager_v1" => {
                        // Some desktops only tell this way which screen is on the left.
                        let places: ZxdgOutputManagerV1 = r.bind(name, version.min(3), q, ());
                        for (number, o) in &desk.outputs {
                            if let Some(output) = &o.output {
                                places.get_xdg_output(output, q, *number);
                            }
                        }
                        g.places = Some(places);
                    }
                    "wl_output" => {
                        let output = Output {
                            output: Some(r.bind(name, version.min(4), q, name)),
                            name: format!("screen {name}"),
                            hz: 60.0,
                            ..Default::default()
                        };
                        if let (Some(places), Some(output)) = (&g.places, &output.output) {
                            places.get_xdg_output(output, q, name);
                        }
                        desk.outputs.push((name, output));
                    }
                    _ => {}
                }
            }
            wl_registry::Event::GlobalRemove { name } => {
                let before = desk.outputs.len();
                desk.outputs.retain(|o| o.0 != name);
                if desk.outputs.len() < before {
                    desk.out.push(Input::Screens);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for Desk {
    fn event(desk: &mut Self, _: &WlOutput, e: wl_output::Event, number: &u32, _: &Connection, _: &Q) {
        use wl_output::{Event, Mode, Transform};
        let told = desk.globals.places.is_some();
        let Some(o) = desk.output(*number) else { return };
        match e {
            Event::Geometry { x, y, transform, .. } => {
                if !told {
                    o.place = (x, y);
                }
                let turned = [
                    Transform::_90,
                    Transform::_270,
                    Transform::Flipped90,
                    Transform::Flipped270,
                ];
                if matches!(transform, WEnum::Value(t) if turned.contains(&t)) {
                    // The size follows, and is that of the screen itself.
                    o.size = (-1, -1);
                }
            }
            Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                refresh,
            } if flags.contains(Mode::Current) => {
                let turned = o.size == (-1, -1);
                o.size = if turned { (height, width) } else { (width, height) };
                if refresh > 0 {
                    o.hz = refresh as f32 / 1000.0;
                }
            }
            Event::Scale { factor } => o.whole_scale = factor,
            Event::Name { name } => o.name = name,
            Event::Done => desk.out.push(Input::Screens),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for Desk {
    fn event(
        desk: &mut Self,
        _: &ZxdgOutputV1,
        e: zxdg_output_v1::Event,
        number: &u32,
        _: &Connection,
        _: &Q,
    ) {
        if let zxdg_output_v1::Event::LogicalPosition { x, y } = e
            && let Some(o) = desk.output(*number).filter(|o| o.place != (x, y))
        {
            o.place = (x, y);
            desk.out.push(Input::Screens);
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for Desk {
    fn event(
        desk: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        e: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &Q,
    ) {
        let Some(i) = desk.windows.iter().position(|w| w.layer == *layer) else {
            return;
        };
        match e {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer.ack_configure(serial);
                let w = &mut desk.windows[i];
                let free = (width as i32, height as i32);
                if width > 0 && height > 0 && w.free != Some(free) {
                    w.free = Some(free);
                    // The large sheet gets its new size with the next frame.
                    w.filled = false;
                    let (id, screen) = (w.id, w.screen);
                    if let Some(o) = desk.output(screen) {
                        o.free = Some(free);
                    }
                    desk.out.push(Input::Screens);
                    desk.out.push(Input::Ready(id));
                }
            }
            zwlr_layer_surface_v1::Event::Closed => desk.out.push(Input::Screens),
            _ => {}
        }
    }
}

impl Dispatch<WpFractionalScaleV1, u32> for Desk {
    fn event(
        desk: &mut Self,
        _: &WpFractionalScaleV1,
        e: wp_fractional_scale_v1::Event,
        number: &u32,
        _: &Connection,
        _: &Q,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = e {
            let scale = Some(scale as f32 / 120.0);
            if let Some(o) = desk.output(*number).filter(|o| o.scale != scale) {
                o.scale = scale;
                desk.out.push(Input::Screens);
            }
        }
    }
}

impl Dispatch<WlCallback, Id> for Desk {
    fn event(desk: &mut Self, _: &WlCallback, e: wl_callback::Event, id: &Id, _: &Connection, _: &Q) {
        if let (wl_callback::Event::Done { .. }, Some(w)) = (e, desk.window(*id)) {
            w.waiting = false;
            desk.out.push(Input::Ready(*id));
        }
    }
}

impl Dispatch<WlBuffer, ()> for Desk {
    fn event(desk: &mut Self, buffer: &WlBuffer, _: wl_buffer::Event, _: &(), _: &Connection, _: &Q) {
        let mut all = desk.windows.iter_mut().flat_map(|w| &mut w.buffers);
        if let Some(b) = all.find(|b| b.buffer == *buffer) {
            b.used = false;
        }
    }
}

impl Dispatch<WlSeat, ()> for Desk {
    fn event(desk: &mut Self, seat: &WlSeat, e: wl_seat::Event, _: &(), _: &Connection, q: &Q) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = e
        else {
            return;
        };
        if has.contains(wl_seat::Capability::Pointer) != desk.pointer.is_some() {
            desk.pointer = match desk.pointer.take() {
                Some(_) => None,
                None => Some(seat.get_pointer(q, ())),
            };
            let shapes = desk.globals.shapes.as_ref();
            desk.cursor = shapes
                .zip(desk.pointer.as_ref())
                .map(|(s, p)| s.get_pointer(p, q, ()));
        }
        if has.contains(wl_seat::Capability::Keyboard) != desk.keyboard.is_some() {
            desk.keyboard = match desk.keyboard.take() {
                Some(_) => None,
                None => Some(seat.get_keyboard(q, ())),
            };
        }
        if has.contains(wl_seat::Capability::Touch) != desk.touch.is_some() {
            desk.touch = match desk.touch.take() {
                Some(_) => None,
                None => Some(seat.get_touch(q, ())),
            };
        }
    }
}

impl Dispatch<WlPointer, ()> for Desk {
    fn event(desk: &mut Self, _: &WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &Q) {
        use wl_pointer::{Axis, ButtonState, Event};
        match e {
            Event::Enter {
                serial,
                surface,
                surface_x: x,
                surface_y: y,
            } => {
                if let Some(cursor) = &desk.cursor {
                    cursor.set_shape(serial, Shape::Default);
                }
                if let Some(id) = desk.owner(&surface) {
                    desk.moved(id, (x as f32, y as f32));
                }
            }
            Event::Motion {
                surface_x: x,
                surface_y: y,
                ..
            } => {
                if let Some((id, _)) = desk.under {
                    desk.moved(id, (x as f32, y as f32));
                }
            }
            Event::Leave { .. } => {
                if let Some((id, _)) = desk.under.take() {
                    desk.out.push(Input::Leave(id));
                }
            }
            Event::Button {
                serial,
                button,
                state,
                ..
            } => {
                let Some((id, _)) = desk.under else { return };
                desk.serial = serial;
                desk.out.extend(match (button, state) {
                    (LEFT, WEnum::Value(ButtonState::Pressed)) => Some(Input::Down(id)),
                    (LEFT, WEnum::Value(ButtonState::Released)) => Some(Input::Up(id)),
                    (RIGHT, WEnum::Value(ButtonState::Pressed)) => Some(Input::Menu(id)),
                    _ => None,
                });
            }
            Event::AxisDiscrete {
                axis: WEnum::Value(Axis::VerticalScroll),
                discrete,
            } => {
                desk.wheel.0 += discrete;
            }
            Event::Axis {
                axis: WEnum::Value(Axis::VerticalScroll),
                value,
                ..
            } => desk.wheel.1 += value,
            Event::AxisStop { .. } => desk.wheel = (0, 0.0),
            Event::Frame => {
                let rows = match desk.wheel.0 {
                    // A touchpad has no steps.
                    0 => (desk.wheel.1 / ROW).trunc(),
                    steps => {
                        desk.wheel = (0, 0.0);
                        steps.into()
                    }
                };
                if let (Some((id, _)), true) = (desk.under, rows != 0.0) {
                    if desk.wheel.1 != 0.0 {
                        desk.wheel.1 -= rows * ROW;
                    }
                    desk.out.push(Input::Wheel(id, rows as i32));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlTouch, ()> for Desk {
    fn event(desk: &mut Self, _: &WlTouch, e: wl_touch::Event, _: &(), _: &Connection, _: &Q) {
        use wl_touch::Event;
        match e {
            Event::Down {
                serial,
                surface,
                id: finger,
                x,
                y,
                ..
            } if desk.finger.is_none() => {
                let Some(id) = desk.owner(&surface) else { return };
                (desk.finger, desk.serial) = (Some(finger), serial);
                desk.moved(id, (x as f32, y as f32));
                desk.out.push(Input::Down(id));
            }
            Event::Motion { id: finger, x, y, .. } if desk.finger == Some(finger) => {
                if let Some((id, _)) = desk.under {
                    desk.moved(id, (x as f32, y as f32));
                }
            }
            Event::Up { id: finger, .. } if desk.finger == Some(finger) => {
                desk.finger = None;
                if let Some((id, _)) = desk.under.take() {
                    desk.out.extend([Input::Up(id), Input::Leave(id)]);
                }
            }
            Event::Cancel => {
                desk.finger = None;
                desk.out.extend(desk.under.take().map(|u| Input::Leave(u.0)));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Desk {
    fn event(desk: &mut Self, _: &WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, _: &Q) {
        use wl_keyboard::{Event, KeyState};
        match e {
            Event::Keymap { fd, size, .. } => {
                desk.layout = Some((fd, size));
                if desk.keys.is_some() {
                    desk.load_keys();
                }
            }
            Event::Leave { .. } => {
                desk.repeating = None;
                if desk.writer.is_some() {
                    desk.out.push(Input::Unfocused);
                }
            }
            Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(keys) = &mut desk.keys {
                    keys.modify(mods_depressed | mods_latched | mods_locked, group);
                }
            }
            Event::Key {
                key,
                state: WEnum::Value(state),
                ..
            } => {
                if state == KeyState::Pressed {
                    let repeats = desk.keys.as_ref().is_some_and(|k| k.repeats(key + 8));
                    let first = Instant::now() + Duration::from_millis(desk.repeat.1.into());
                    desk.repeating = (repeats && desk.repeat.0 > 0).then_some((key, first));
                    desk.press(key);
                } else {
                    desk.repeating.take_if(|r| r.0 == key);
                }
            }
            Event::RepeatInfo { rate, delay } => desk.repeat = (rate.max(0) as u32, delay.max(0) as u32),
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Desk {
    fn event(desk: &mut Self, _: &WlDataDevice, e: wl_data_device::Event, _: &(), _: &Connection, _: &Q) {
        use wl_data_device::Event;
        match e {
            Event::DataOffer { id } => drop(desk.kinds.insert(id.id(), Vec::new())),
            Event::Enter {
                serial,
                surface,
                id: Some(offer),
                ..
            } => {
                let kinds = desk.kinds.remove(&offer.id()).unwrap_or_default();
                let window = desk.owner(&surface).filter(|_| kinds.iter().any(|k| k == FILES));
                // A file from the shelf is already here.
                let window = window.filter(|_| desk.dragged.is_none());
                if let Some(id) = window {
                    offer.accept(serial, Some(FILES.into()));
                    if offer.version() >= 3 {
                        offer.set_actions(DndAction::Copy, DndAction::Copy);
                    }
                    desk.out.push(Input::Dragged(id, true));
                }
                // One that is not wanted stays until the drag has left, because to
                // let go of it sooner would end the drag.
                desk.visit = Some((window, offer));
            }
            Event::Leave => {
                if let Some((id, offer)) = desk.visit.take() {
                    offer.destroy();
                    desk.out.extend(id.map(|id| Input::Dragged(id, false)));
                }
            }
            Event::Drop => {
                let Some((id, offer)) = desk.visit.take() else {
                    return;
                };
                let Some(id) = id else { return offer.destroy() };
                let (notify, done) = (desk.notify.clone(), Arc::new(AtomicBool::new(false)));
                let read = done.clone();
                desk.receive(&Offer::Plain(offer.clone()), FILES, move |list| {
                    read.store(true, Ordering::Release);
                    notify.send(News::Dropped(id, files_in(&list)));
                });
                desk.taking = (offer.version() >= 3).then_some((offer, done));
            }
            // The clipboard protocol tells this too, and without needing the keyboard.
            Event::Selection { id } if desk.clipboard.is_none() => {
                desk.selected(id.map(|o| (o.id(), Offer::Plain(o))).map(|(id, o)| (o, id)));
            }
            Event::Selection { id: Some(offer) } => {
                desk.kinds.remove(&offer.id());
                offer.destroy();
            }
            _ => {}
        }
    }

    event_created_child!(Desk, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for Desk {
    fn event(desk: &mut Self, offer: &WlDataOffer, e: wl_data_offer::Event, _: &(), _: &Connection, _: &Q) {
        if let wl_data_offer::Event::Offer { mime_type } = e
            && let Some(kinds) = desk.kinds.get_mut(&offer.id())
        {
            kinds.push(mime_type);
        }
    }
}

/// The data is whether it is being dragged, rather than copied.
impl Dispatch<WlDataSource, bool> for Desk {
    fn event(
        desk: &mut Self,
        source: &WlDataSource,
        e: wl_data_source::Event,
        dragged: &bool,
        _: &Connection,
        _: &Q,
    ) {
        use wl_data_source::Event;
        match e {
            Event::Send { fd, .. } => desk.give(if *dragged { &desk.dragged } else { &desk.copied }, fd),
            Event::Cancelled | Event::DndFinished => {
                if *dragged {
                    desk.dragged = None;
                }
                source.destroy();
            }
            _ => {}
        }
    }
}

/// The two forms of the clipboard protocol are the same except for their names.
macro_rules! clipboard {
    ($kind:ident, $manager:ty, $devices:ident $device:ident, $offers:ident $offer:ident, $sources:ident $source:ident) => {
        delegate_noop!(Desk: ignore $manager);

        impl Dispatch<$devices::$device, ()> for Desk {
            fn event(
                desk: &mut Self,
                _: &$devices::$device,
                e: <$devices::$device as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &Q,
            ) {
                use $devices::Event;
                match e {
                    Event::DataOffer { id } => drop(desk.kinds.insert(id.id(), Vec::new())),
                    Event::Selection { id } => {
                        desk.selected(id.map(|o| (o.id(), Offer::$kind(o))).map(|(id, o)| (o, id)));
                    }
                    Event::PrimarySelection { id: Some(offer) } => {
                        desk.kinds.remove(&offer.id());
                        offer.destroy();
                    }
                    _ => {}
                }
            }

            event_created_child!(Desk, $devices::$device, [
                $devices::EVT_DATA_OFFER_OPCODE => ($offers::$offer, ()),
            ]);
        }

        impl Dispatch<$offers::$offer, ()> for Desk {
            fn event(
                desk: &mut Self,
                offer: &$offers::$offer,
                e: <$offers::$offer as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &Q,
            ) {
                use $offers::Event;
                if let Event::Offer { mime_type } = e
                    && let Some(kinds) = desk.kinds.get_mut(&offer.id())
                {
                    kinds.push(mime_type);
                }
            }
        }

        impl Dispatch<$sources::$source, ()> for Desk {
            fn event(
                desk: &mut Self,
                source: &$sources::$source,
                e: <$sources::$source as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &Q,
            ) {
                use $sources::Event;
                match e {
                    Event::Send { fd, .. } => desk.give(&desk.copied, fd),
                    Event::Cancelled => source.destroy(),
                    _ => {}
                }
            }
        }
    };
}

use ext::{ext_data_control_device_v1, ext_data_control_offer_v1, ext_data_control_source_v1};
use wlr::{zwlr_data_control_device_v1, zwlr_data_control_offer_v1, zwlr_data_control_source_v1};

clipboard!(
    Wlr,
    wlr::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_device_v1 ZwlrDataControlDeviceV1,
    zwlr_data_control_offer_v1 ZwlrDataControlOfferV1,
    zwlr_data_control_source_v1 ZwlrDataControlSourceV1
);
clipboard!(
    Ext,
    ext::ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_device_v1 ExtDataControlDeviceV1,
    ext_data_control_offer_v1 ExtDataControlOfferV1,
    ext_data_control_source_v1 ExtDataControlSourceV1
);

delegate_noop!(Desk: ignore WlCompositor);
delegate_noop!(Desk: ignore WlSubcompositor);
delegate_noop!(Desk: ignore WlSubsurface);
delegate_noop!(Desk: ignore WlSurface);
delegate_noop!(Desk: ignore WlRegion);
delegate_noop!(Desk: ignore WlShm);
delegate_noop!(Desk: ignore WlShmPool);
delegate_noop!(Desk: ignore WlDataDeviceManager);
delegate_noop!(Desk: ignore WpViewporter);
delegate_noop!(Desk: ignore WpViewport);
delegate_noop!(Desk: ignore WpFractionalScaleManagerV1);
delegate_noop!(Desk: ignore WpCursorShapeManagerV1);
delegate_noop!(Desk: ignore WpCursorShapeDeviceV1);
delegate_noop!(Desk: ignore ZwlrLayerShellV1);
delegate_noop!(Desk: ignore ZxdgOutputManagerV1);
