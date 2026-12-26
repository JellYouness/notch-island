//! The island itself: what happens on it, its timers, and the right-click menu.

use crate::calendar::{self, now, utc_offset_minutes};
use crate::event::UiEvent;
use crate::keys::{self, Held};
use crate::music::{Player, Press};
use crate::screens::{self, Screen};
use crate::settings::Settings;
use crate::text::CoreText;
use crate::update::{self, Offer};
use crate::window::{Glass, View, Window};
use crate::{bluetooth, camera, claude, clipboard, power, sound, startup, thumbs};
use block2::RcBlock;
use island_core::calendar::Fetched;
use island_core::canvas::{Canvas, Image};
use island_core::claude::Agent;
use island_core::feature::{Feature, Features};
use island_core::look::{Choice, Style};
use island_core::notes::Edit;
use island_core::pane::{Pane, Part, shows_files};
use island_core::state::{Action, Effect, KEYS, Level, Page, Profile, Shape, State, Updates};
use island_core::view::{BACKDROP, Notch, THUMB, fit, has_wave, lay_out};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::*;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::ptr::NonNull;
use std::time::Instant;

/// The wave needs far fewer frames than a movement does.
const WAVE: f64 = 0.042;
/// Passing over the island on the way to a menu must not open it.
const HOVER_DELAY: f64 = 0.13;
const HOVER_CHECK: f64 = 0.12;
const CALENDAR: f64 = 10.0 * 60.0;
const UPDATE: f64 = 24.0 * 60.0 * 60.0;
/// Often enough that what was copied is there when somebody looks for it.
const CLIPBOARD: f64 = 0.7;
/// How long to go on listening to the player after the last sound.
const QUIET: f64 = 20.0;
/// How long after the last use memory goes back to the system.
const TIDY: f64 = 3.0;
/// Large enough for the longest side of a backdrop on a sharp screen.
const PICTURE_SIDE: u32 = 1020;

const MENU_CALENDAR: isize = 1;
const MENU_CLEAR: isize = 2;
const MENU_UPDATE: isize = 3;
const MENU_SETTINGS: isize = 4;
const MENU_QUIT: isize = 5;

/// What the island does at a later time. Each happens once unless it is set again.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Alarm {
    /// Something on the island changes by itself.
    Change,
    Calendar,
    Clipboard,
    Update,
    Quiet,
    /// Nobody is using the island any more.
    Tidy,
    /// For the window with this key.
    Hover(usize),
    Wave(usize),
}

/// The island on one screen.
struct Place {
    window: Window,
    pane: Pane<CoreText>,
    /// The number of its screen.
    screen: usize,
    notch: Notch,
    /// The pointer is on this one.
    hovered: bool,
    /// Files are being dragged over this one.
    filing: bool,
    /// What is on show, and how many pixels wide it is.
    px: Vec<u32>,
    w: usize,
    /// Frames are being drawn one after the other, since the last one.
    running: Option<Instant>,
    hover_pending: bool,
    /// Where the button went down.
    from: (f32, f32),
}

struct Island {
    mtm: MainThreadMarker,
    places: Vec<Place>,
    /// The one being worked on. What differs from screen to screen in `state` is its.
    at: usize,
    state: State,
    /// From left to right, never empty.
    screens: Vec<Screen>,
    /// The names of the chosen ones. They may not be connected right now.
    chosen: Vec<String>,
    /// Settings files of assistants that the person pointed to.
    profiles: Vec<String>,
    picture: Option<String>,
    alarms: HashMap<Alarm, Retained<NSTimer>>,
    /// The features that are at work.
    running: Features,
    sound: Option<sound::Watch>,
    camera: Option<camera::Watch>,
    player: Option<Player>,
    /// A button that was pressed before the player was there.
    press: Option<Press>,
    volume: Option<(u8, bool)>,
    headphones: Vec<String>,
    /// The keys that were asked for, one bit for each, and those we got.
    keys: (u16, Vec<(usize, Held)>),
    copies: isize,
    /// The hooks that wait for an answer.
    hooks: HashMap<u64, UnixStream>,
    last_hook: u64,
    /// The person has not turned animation off.
    animate: bool,
    /// A menu, message or drag of our own is open, so the pointer may wander.
    busy: bool,
    dragging_out: bool,
    /// Shelf files whose picture was asked for, and for which scale.
    pictured: (Vec<String>, f32),
    /// The person holds the island itself: where that began, and whether it has moved.
    dragging: Option<(CGPoint, bool)>,
    /// A newer version that was found.
    offer: Option<Offer>,
    /// A new version is being downloaded.
    updating: bool,
}

/// Work that opens windows or calls into other programs, and so must wait until the
/// island is no longer borrowed.
enum Later {
    Do(Effect),
    DragOut(String),
    Message(String),
    /// Offer the newer version that was found.
    Offer,
    Restart,
}

thread_local! {
    static ISLAND: RefCell<Option<Island>> = const { RefCell::new(None) };
}

/// Runs `f` on the island. Returns `None` if it does not exist or is in use.
fn with<T>(f: impl FnOnce(&mut Island) -> T) -> Option<T> {
    ISLAND.with(|i| i.try_borrow_mut().ok()?.as_mut().map(f))
}

/// The same for what happens to one window, and then what it leads to.
fn at(key: usize, f: impl FnOnce(&mut Island) -> Option<Later>) {
    run_later(with(|i| i.turn_to(key).then(|| f(i))).flatten().flatten());
}

fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("windows are only used on the main thread")
}

/// `updated` is true when the previous version started this one.
pub fn run(updated: bool) {
    let mtm = main_thread();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    if claude::is_running() {
        return;
    }
    // Only an app that is up can take the keyboard for a question.
    dispatch2::DispatchQueue::main().exec_async(move || {
        if move_to_applications() {
            quit();
        } else {
            begin(updated);
        }
    });
    app.run();
}

fn begin(updated: bool) {
    let mtm = main_thread();
    let settings = Settings::load();
    let mut state = State::default();
    state.utc_offset_minutes = utc_offset_minutes();
    state.see_through = true;
    state.shelf = settings.shelf;
    state.look = settings.look;
    state.has_picture = settings.picture.is_some();
    state.features = settings.features;
    state.notes.all = settings.notes;
    state.calendars = settings.calendars;
    ISLAND.set(Some(Island {
        mtm,
        places: Vec::new(),
        at: 0,
        state,
        screens: screens::all(mtm),
        chosen: settings.screens,
        profiles: settings.profiles,
        picture: settings.picture,
        alarms: HashMap::new(),
        running: Features::NONE,
        sound: None,
        camera: None,
        player: None,
        press: None,
        volume: None,
        headphones: Vec::new(),
        keys: (0, Vec::new()),
        copies: clipboard::changes(),
        hooks: HashMap::new(),
        last_hook: 0,
        animate: animations_on(),
        busy: false,
        dragging_out: false,
        pictured: (Vec::new(), 0.0),
        dragging: None,
        offer: None,
        updating: false,
    }));
    if let Err(e) = claude::listen() {
        eprintln!("Claude cannot reach the island: {e}");
    }
    keys::start();
    power::follow();
    observe();
    with(|i| {
        i.find_screens();
        i.switch_features();
        if updated {
            i.state.updated(update::CURRENT, now());
        }
        i.update();
        i.alarm(Alarm::Update, UPDATE);
        i.alarm(Alarm::Tidy, TIDY);
        claude::refresh(&i.profiles);
    });
    update::look(false);
}

/// Follows what the system announces.
fn observe() {
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    let center = NSNotificationCenter::defaultCenter();
    let on = |center: &NSNotificationCenter, name: &NSNotificationName, f: fn()| {
        let block = RcBlock::new(move |_: NonNull<NSNotification>| f());
        // SAFETY: the block needs nothing. The observer lives as long as the program.
        let kept =
            unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) };
        std::mem::forget(kept);
    };
    // SAFETY: constants of the system.
    unsafe {
        on(
            &center,
            NSApplicationDidChangeScreenParametersNotification,
            || {
                with(|i| {
                    i.find_screens();
                    i.update();
                });
            },
        );
        on(&center, NSSystemClockDidChangeNotification, time_changed);
        on(&workspace, NSWorkspaceDidWakeNotification, time_changed);
        on(&workspace, NSWorkspaceDidActivateApplicationNotification, || {
            with(Island::leave_to_codex);
        });
        on(
            &workspace,
            NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
            || {
                with(|i| i.animate = animations_on());
            },
        );
    }
}

/// The system's allocator keeps what was freed, in case it is needed again soon.
fn give_back_memory() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
    }
    // SAFETY: a plain call. No zone stands for all of them, and no goal for all there is.
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}

fn time_changed() {
    with(|i| {
        i.state.utc_offset_minutes = utc_offset_minutes();
        i.update();
    });
}

fn animations_on() -> bool {
    !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// The process of the app in front.
fn front() -> u64 {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication();
    app.map_or(0, |a| a.processIdentifier() as u64)
}

fn alert(text: &str, accept: &str, cancel: Option<&str>) -> bool {
    let mtm = main_thread();
    let (title, rest) = text.split_once("\n\n").unwrap_or((text, ""));
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(rest));
    alert.addButtonWithTitle(&NSString::from_str(accept));
    if let Some(cancel) = cancel {
        alert.addButtonWithTitle(&NSString::from_str(cancel));
    }
    // The system may not have looked at an app that was just unpacked.
    let icon = update::bundle().map(|app| app.join("Contents/Resources/icon.icns"));
    let icon = icon.and_then(|path| {
        let path = NSString::from_str(&path.to_string_lossy());
        NSImage::initWithContentsOfFile(NSImage::alloc(), &path)
    });
    // SAFETY: a picture or nothing.
    unsafe { alert.setIcon(icon.as_deref()) };
    // Nobody could click on it below the windows of the app in front.
    alert.window().setLevel(NSModalPanelWindowLevel);
    // The polite way is refused while somebody works in another app, but this is an answer
    // to something they just did.
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    alert.runModal() == NSAlertFirstButtonReturn
}

/// An app that was just downloaded runs from a hidden copy, which cannot be updated and
/// which hooks cannot find. Returns whether another copy takes over.
fn move_to_applications() -> bool {
    let Some(app) = update::bundle() else { return false };
    let own = crate::settings::home().map(|h| h.join("Applications"));
    let places = [Some("/Applications".into()), own];
    let settled = places.iter().flatten().any(|p| app.starts_with(p));
    if settled || std::env::var_os("JAZEERA_NOTCH_FOLDER").is_some() {
        return false;
    }
    let question = "Move Jazeera Notch to your Applications folder?\n\nIt can only update itself and \
                    answer Claude from there.";
    if !alert(question, "Move", Some("Not now")) {
        return false;
    }
    let run = |tool: &str, args: &[&Path]| {
        let status = std::process::Command::new(tool).args(args).status();
        status.is_ok_and(|s| s.success())
    };
    for place in places.iter().flatten() {
        let _ = std::fs::create_dir(place);
        let to = place.join("Jazeera Notch.app");
        if to.exists() && run("/bin/mv", &[Path::new("-f"), &to, &trash(&to)]) {
            // An older copy went to the bin.
        }
        if !to.exists() && run("/usr/bin/ditto", &[&app, &to]) {
            // The person has already agreed to open it.
            let mark = Path::new("com.apple.quarantine");
            run("/usr/bin/xattr", &[Path::new("-dr"), mark, &to]);
            return update::restart(&to).is_ok();
        }
    }
    alert(
        "It could not be moved.\n\nPlease drag it to Applications yourself.",
        "OK",
        None,
    );
    false
}

/// A free place in the bin.
fn trash(app: &Path) -> std::path::PathBuf {
    let bin = crate::settings::home().unwrap_or_default().join(".Trash");
    let name = app.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    bin.join(format!("{name} {}.app", now()))
}

impl Place {
    fn key(&self) -> usize {
        self.window.view.key()
    }

    /// How much further down than the shape's own coordinates its parts are.
    fn down(&self) -> f32 {
        match (self.pane.shape, self.notch) {
            (Shape::Open { .. }, Some((_, h))) => h,
            _ => 0.0,
        }
    }

    /// From the window's top left corner to the island's.
    fn to_island(&self, (x, y): (f32, f32), top: f32) -> (f32, f32) {
        let width = self.w as f32 / self.pane.scale;
        (x - (width - fit(self.pane.shape, self.notch).0) / 2.0, y - top)
    }

    fn action_at(&self, p: (f32, f32), top: f32) -> Option<Action> {
        let (x, y) = self.to_island(p, top);
        self.pane.action_at((x, y - self.down()))
    }
}

impl Island {
    fn place(&mut self) -> &mut Place {
        &mut self.places[self.at]
    }

    /// Takes up this place.
    fn turn(&mut self, n: usize) {
        if n == self.at {
            return;
        }
        if let Some(place) = self.places.get_mut(self.at) {
            (place.hovered, place.filing) = (self.state.hovered, self.state.dragging);
        }
        self.at = n;
        let place = &self.places[n];
        (self.state.hovered, self.state.dragging) = (place.hovered, place.filing);
    }

    /// Takes up the place with this window. Returns whether there is one.
    fn turn_to(&mut self, key: usize) -> bool {
        let n = self.places.iter().position(|p| p.key() == key);
        n.map(|n| self.turn(n)).is_some()
    }

    /// Does something for every place and returns to the one it was working on.
    fn each(&mut self, mut f: impl FnMut(&mut Self)) {
        let first = self.at;
        for n in 0..self.places.len() {
            self.turn(n);
            f(self);
        }
        self.turn(first);
    }

    fn alarm(&mut self, what: Alarm, seconds: f64) {
        let block = RcBlock::new(move |_: NonNull<NSTimer>| ring(what));
        // SAFETY: the timer runs on this thread.
        unsafe {
            let timer = NSTimer::timerWithTimeInterval_repeats_block(seconds, false, &block);
            // Lets the system wake up for several things at once.
            timer.setTolerance(if seconds > 0.5 { seconds * 0.2 } else { 0.0 });
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            if let Some(before) = self.alarms.insert(what, timer) {
                before.invalidate();
            }
        }
    }

    fn no_alarm(&mut self, what: Alarm) {
        if let Some(timer) = self.alarms.remove(&what) {
            timer.invalidate();
        }
    }

    /// Sets it unless it is set.
    fn keep_alarm(&mut self, what: Alarm, seconds: f64) {
        if !self.alarms.contains_key(&what) {
            self.alarm(what, seconds);
        }
    }

    fn pointer_inside(&self) -> bool {
        let place = &self.places[self.at];
        let top = self.state.look.top();
        let (w, h) = fit(place.pane.shape, place.notch);
        // The top edge of the screen counts as inside.
        let edge = if self.state.look.detached() {
            0.0
        } else {
            top + 1.0
        };
        let (x, y) = place.to_island(place.window.pointer(), top);
        x >= 0.0 && x < w && y > -edge && y < h
    }

    /// Brings the windows in line with the state. Call it after every change.
    fn update(&mut self) {
        self.state.tick(now());
        self.release_hooks();
        self.hold_keys();
        self.state.links.updates = match &self.offer {
            _ if self.updating => Updates::Installing,
            Some(offer) => Updates::Found(offer.version.clone()),
            None => Updates::None,
        };
        self.each(Self::update_place);
        let now = now();
        match self.state.next_change(now) {
            Some(at) => {
                let wait = at.saturating_sub(now).clamp(10, 60 * 60 * 1000);
                self.alarm(Alarm::Change, wait as f64 / 1000.0);
            }
            None => self.no_alarm(Alarm::Change),
        }
    }

    fn update_place(&mut self) {
        let now = now();
        let place = &mut self.places[self.at];
        lay_out(&mut self.state, &mut place.pane.lines);
        let animate = self.animate && place.w > 0;
        let (px, w) = (&place.px, place.w);
        let on_show = || {
            animate.then(|| Image {
                w,
                h: px.len() / w,
                px: px.clone(),
            })
        };
        let changed = place.pane.follow(&self.state, now, on_show);
        if changed {
            let pointer = self.state.hovered.then(|| place.window.pointer());
            let action = pointer.and_then(|p| place.action_at(p, self.state.look.top()));
            place.pane.point(action);
        }
        if shows_files(place.pane.shape) {
            self.load_pictures();
        }
        self.refresh();
        let place = &self.places[self.at];
        let wave = Alarm::Wave(place.key());
        let playing = self.state.track.as_ref().is_some_and(|t| t.playing);
        if playing && self.animate && has_wave(place.pane.shape) {
            self.keep_alarm(wave, WAVE);
        } else {
            self.no_alarm(wave);
        }
    }

    /// Draws now if everything stands still, or keeps the frames coming.
    fn refresh(&mut self) {
        let animate = self.animate;
        let place = self.place();
        place.pane.dirty = true;
        if !animate {
            place.pane.finish();
        }
        if !place.pane.moving() {
            return self.paint(Part::Whole);
        }
        if place.running.is_none() {
            place.running = Some(Instant::now());
            place.window.start_frames();
        }
    }

    fn next_frame(&mut self) {
        let place = self.place();
        let Some(last) = place.running.replace(Instant::now()) else {
            return;
        };
        let part = place.pane.step(last.elapsed().as_secs_f32());
        if !place.pane.moving() {
            place.running = None;
            place.window.stop_frames();
        }
        self.paint(part);
    }

    /// Where the middle of an island of this size is, and the top edge of its window
    /// below that of the screen.
    fn position(&self, (w, h): (f64, f64)) -> (f64, f64) {
        let (look, place) = (&self.state.look, &self.places[self.at]);
        let screen = &self.screens[place.screen];
        // An island near the side or the bottom moves inward as it grows.
        let room = (w / 2.0 + 10.0).min(screen.width() / 2.0);
        let x = (screen.width() * look.place() as f64).clamp(room, screen.width() - room);
        let top = look.top() as f64;
        let y = if look.detached() {
            let lowest = (screen.height() - h - 10.0).max(0.0);
            (screen.height() * look.spot.1 as f64).min(lowest) - top
        } else {
            match screen.notch {
                // One that floats goes below the housing.
                Some((width, height)) if place.notch.is_none() => {
                    let beside = (x - screen.width() / 2.0).abs() > (width as f64 + w) / 2.0;
                    if beside { 0.0 } else { height as f64 }
                }
                _ => 0.0,
            }
        };
        (x, y)
    }

    fn paint(&mut self, part: Part) {
        let size = self.places[self.at].pane.size();
        let (middle, y) = self.position((size.0 as f64, size.1 as f64));
        let place = &mut self.places[self.at];
        let screen = &self.screens[place.screen];
        let scale = place.pane.scale;
        let (w, h) = place.pane.picture(&self.state);
        let (mut w, h) = ((w as f64).ceil(), (h as f64).ceil());
        // Whole points on both sides of the middle keep the edges sharp.
        let middle = (middle * 2.0).round() / 2.0;
        if (middle - w / 2.0).fract() != 0.0 {
            w += 1.0;
        }
        let (columns, rows) = ((w * scale as f64) as usize, (h * scale as f64) as usize);
        if place.w != columns || place.px.len() != columns * rows {
            place.px = vec![0; columns * rows];
            place.w = columns;
            place.pane.dirty = true;
        }
        let mut canvas = Canvas::new(columns, rows, &mut place.px);
        place
            .pane
            .draw(&self.state, &mut canvas, part, now(), self.animate);
        let frame = CGRect::new(
            CGPoint::new(screen.area.origin.x + middle - w / 2.0, screen.top() - y - h),
            CGSize::new(w, h),
        );
        // The size may have moved on since it was asked.
        let (iw, ih) = place.pane.size();
        // Beside a housing the island is black, however the rest looks.
        let black = place.notch.is_some_and(|n| ih <= n.1 + 1.0);
        let glass = (self.state.look.style.is_glass() && !black).then(|| Glass {
            area: [
                (w - iw as f64) / 2.0,
                self.state.look.top() as f64,
                iw as f64,
                ih as f64,
            ],
            radius: (ih / 2.0).min(30.0) as f64,
            hanging: !self.state.look.floating(),
        });
        place.window.present(frame, columns, &place.px, glass);
    }

    /// Starts and stops what the features need from the system.
    fn switch_features(&mut self) {
        let now = self.state.features;
        let before = std::mem::replace(&mut self.running, now);
        // Some(true) for one to start, Some(false) for one to stop.
        let change = |f| (now.on(f) != before.on(f)).then_some(now.on(f));
        let wanted = sound::Wanted {
            music: now.on(Feature::Music),
            volume: now.on(Feature::Levels),
            microphone: now.on(Feature::Privacy),
            headphones: now.on(Feature::Devices),
        };
        let all = [
            Feature::Music,
            Feature::Levels,
            Feature::Privacy,
            Feature::Devices,
        ];
        if all.into_iter().any(|f| change(f).is_some()) {
            // The old one goes first.
            self.sound = None;
            self.sound = sound::Watch::new(wanted);
            self.volume = self.sound.as_ref().and_then(sound::Watch::volume);
        }
        match change(Feature::Privacy) {
            Some(true) => self.camera = camera::Watch::new(),
            Some(false) => self.camera = None,
            None => {}
        }
        match change(Feature::Music) {
            // Something may have been paused before we started.
            Some(true) => self.listen_to_player(),
            Some(false) => {
                if let Some(player) = &mut self.player {
                    player.close();
                }
            }
            None => {}
        }
        match change(Feature::Clipboard) {
            Some(true) => {
                self.copies = clipboard::changes();
                self.alarm(Alarm::Clipboard, CLIPBOARD);
            }
            Some(false) => self.no_alarm(Alarm::Clipboard),
            None => {}
        }
        match change(Feature::Meetings) {
            Some(true) if !self.state.calendars.is_empty() => {
                calendar::refresh(None);
                self.alarm(Alarm::Calendar, CALENDAR);
            }
            Some(false) => self.no_alarm(Alarm::Calendar),
            _ => {}
        }
        if change(Feature::Devices) == Some(true) {
            self.headphones = sound::headphones();
            self.state.set_power(power::now(), calendar::now());
        }
        if !now.on(Feature::Shelf) {
            self.pictured = (Vec::new(), 0.0);
        }
        self.look_at_sound();
    }

    /// Makes sure that the player is followed for a while.
    fn listen_to_player(&mut self) {
        if self.player.is_none() {
            self.player = Player::start();
        }
        self.alarm(Alarm::Quiet, QUIET);
    }

    fn press_player(&mut self, press: Press) {
        self.listen_to_player();
        match &mut self.player {
            Some(player) if player.is_open() => player.press(press),
            // It is just ending. The next one gets it.
            _ => self.press = Some(press),
        }
    }

    /// Something about the sound or the camera has changed.
    fn look_at_sound(&mut self) {
        let features = self.state.features;
        if let Some(sound) = &mut self.sound {
            let moved = sound.settle();
            if features.on(Feature::Levels) {
                let volume = sound.volume();
                // Other headphones have another volume, which is not news.
                if let Some((percent, muted)) = volume.filter(|_| !moved && volume != self.volume) {
                    self.state.set_level(Level::Volume(percent, muted), now());
                }
                self.volume = volume;
            }
        }
        if features.on(Feature::Music) && self.sound.as_ref().is_some_and(sound::Watch::playing) {
            self.listen_to_player();
        }
        if features.on(Feature::Privacy) {
            let microphone = self.sound.as_ref().and_then(sound::Watch::listener);
            let camera = self.camera.as_mut().is_some_and(camera::Watch::in_use);
            let sensors = [microphone.map(claude::app_name), camera.then(|| "Camera".into())];
            if sensors != self.state.sensors {
                self.state.set_sensors(sensors, now());
            }
        }
    }

    fn look_at_headphones(&mut self) {
        if !self.state.features.on(Feature::Devices) {
            return;
        }
        let there = sound::headphones();
        let before = std::mem::replace(&mut self.headphones, there);
        for name in before.iter().filter(|n| !self.headphones.contains(n)) {
            self.state.device_disconnected(name, now());
        }
        for name in self.headphones.iter().filter(|n| !before.contains(n)) {
            self.state.device_connected(name, None, now());
            bluetooth::look(name.clone());
        }
    }

    /// Looks up which assistants are connected and whether the island opens at login,
    /// for the settings to show.
    fn find_connections(&mut self) {
        self.state.links.startup = startup::on();
        self.state.links.profiles = claude::profiles(&self.profiles);
    }

    /// Lets go of the hooks whose question is no longer on the island.
    fn release_hooks(&mut self) {
        let asking: Vec<u64> = self.state.hooks().collect();
        // Dropping its line tells the hook. The copy that watches it needs telling too.
        self.hooks.retain(|hook, line| {
            let stays = asking.contains(hook);
            if !stays {
                let _ = line.shutdown(std::net::Shutdown::Both);
            }
            stays
        });
    }

    /// Codex hides its own question until its hook is done, so that must be done at once
    /// when somebody is there to see it.
    fn leave_to_codex(&mut self) {
        let front = front();
        let seen = |a: &&island_core::state::Alert| {
            let session = a.session();
            session.is_some_and(|e| e.reply != 0 && e.agent == Agent::Codex && e.window == front)
        };
        let seen: Vec<u64> = self
            .state
            .alerts
            .iter()
            .filter(seen)
            .filter_map(|a| Some(a.session()?.reply))
            .collect();
        if !seen.is_empty() {
            seen.into_iter().for_each(|h| self.state.hook_gone(h));
            self.update();
        }
    }

    /// Holds the keys that do something now, and gives back the others. A key that we
    /// hold does not reach other programs.
    fn hold_keys(&mut self) {
        let wanted = self.state.wanted_keys();
        let (asked, held) = &mut self.keys;
        held.retain(|(i, _)| wanted >> i & 1 == 1);
        for i in (0..KEYS.len()).filter(|i| (wanted & !*asked) >> i & 1 == 1) {
            held.extend(keys::hold(i, KEYS[i].code).map(|key| (i, key)));
        }
        *asked = wanted;
        // Another program may have a key already. Then it is not on the button.
        self.state.keys = held.iter().fold(0, |all, (i, _)| all | 1 << i);
    }

    /// Looks up the screens again and goes to the chosen ones, or to the main one
    /// while none of them is connected.
    fn find_screens(&mut self) {
        self.screens = screens::all(self.mtm);
        let shape = |s: &Screen| (s.width() / s.height().max(1.0)) as f32;
        self.state.screens = self.screens.iter().map(shape).collect();
        let named = |s: &Screen| self.chosen.contains(&s.name);
        let any = self.screens.iter().any(named);
        let chosen = |s: &Screen| if any { named(s) } else { s.main };
        self.state.chosen = self.screens.iter().map(chosen).collect();
        self.settle();
    }

    /// Remembers which screens are chosen. Those that are not connected stay so.
    fn keep_screens(&mut self) {
        let here = |name: &String| self.screens.iter().any(|s| s.name == *name);
        let mut names: Vec<String> = self.chosen.iter().filter(|n| !here(n)).cloned().collect();
        let chosen = self.screens.iter().zip(&self.state.chosen).filter(|s| *s.1);
        names.extend(chosen.map(|s| s.0.name.clone()));
        self.chosen = names;
    }

    /// Gives every chosen screen its place, and takes away the others.
    fn settle(&mut self) {
        let wanted: Vec<usize> = (0..self.screens.len())
            .filter(|i| self.state.chosen[*i])
            .collect();
        self.turn(0);
        let mut free = std::mem::take(&mut self.places);
        for screen in &wanted {
            // Whoever is in the right place already stays there.
            let own = free.iter().position(|p| p.screen == *screen);
            let place = match own.or(free.len().checked_sub(1).filter(|_| free.len() >= wanted.len())) {
                Some(n) => free.remove(n),
                None => self.new_place(),
            };
            self.places.push(Place {
                screen: *screen,
                ..place
            });
        }
        for mut place in free {
            self.no_alarm(Alarm::Hover(place.key()));
            self.no_alarm(Alarm::Wave(place.key()));
            place.window.close();
        }
        self.at = 0;
        (self.state.hovered, self.state.dragging) = (self.places[0].hovered, self.places[0].filing);
        self.follow_screens();
        for place in &self.places {
            place.window.show();
        }
        self.load_backdrop();
    }

    fn new_place(&self) -> Place {
        Place {
            window: Window::new(self.mtm),
            pane: Pane::new(CoreText { scale: 1.0 }, 1.0),
            screen: 0,
            notch: None,
            hovered: false,
            filing: false,
            px: Vec::new(),
            w: 0,
            running: None,
            hover_pending: false,
            from: (0.0, 0.0),
        }
    }

    /// Takes over the scaling and the camera housing of the screens.
    fn follow_screens(&mut self) {
        let look = &self.state.look;
        let grows = look.place() == 0.5 && !look.floating();
        for place in &mut self.places {
            let screen = &self.screens[place.screen];
            if screen.scale != place.pane.scale {
                place.pane.scale = screen.scale;
                place.pane.lines = island_core::view::Lines::new(CoreText { scale: screen.scale });
                place.pane.finish();
            }
            place.notch = screen.notch.filter(|_| grows);
            place.pane.grow_from(place.notch);
            place.pane.dirty = true;
        }
    }

    /// Moves the island to the pointer. Close to the top edge it attaches itself.
    fn drag_to(&mut self, p: CGPoint) {
        let under = self.screens.iter().position(|s| s.contains(p));
        // A screen with an island of its own does not need this one.
        if let Some(i) = under.filter(|i| !self.state.chosen[*i]) {
            let from = std::mem::replace(&mut self.place().screen, i);
            self.state.chosen.swap(i, from);
            self.keep_screens();
        }
        let screen = &self.screens[self.places[self.at].screen];
        let x = (p.x - screen.area.origin.x) / screen.width();
        // Held by its middle.
        let y = screen.top() - p.y - 11.0;
        let y = if y < 14.0 { 0.0 } else { y / screen.height() };
        self.state.look.spot = (x.clamp(0.0, 1.0) as f32, y.clamp(0.0, 1.0) as f32);
        self.follow_screens();
        self.update();
    }

    /// Gets the picture the island is filled with, if the person chose that.
    fn load_backdrop(&mut self) {
        if let (Style::Picture, Some(path)) = (self.state.look.style, &self.picture) {
            let side = (PICTURE_SIDE, PICTURE_SIDE);
            thumbs::load(vec![path.clone()], side, |_, image| UiEvent::Picture(image));
        }
    }

    /// Asks for the pictures that are missing. Only while the shelf is on show, so
    /// that a shelf nobody looks at costs nothing.
    fn load_pictures(&mut self) {
        let scale = self.places[self.at].pane.scale;
        if self.pictured.1 != scale {
            // At another scale the pictures need another size.
            self.pictured = (Vec::new(), scale);
        }
        let asked = &mut self.pictured.0;
        asked.retain(|p| self.state.shelf.contains(p));
        let missing = |p: &&String| !asked.contains(p);
        let paths: Vec<String> = self.state.shelf.iter().filter(missing).cloned().collect();
        if !paths.is_empty() {
            asked.extend(paths.iter().cloned());
            let side = |v: f32| (v * scale).round() as u32;
            let event = |path, image| UiEvent::Thumb { path, image };
            thumbs::load(paths, (side(THUMB.0), side(THUMB.1)), event);
        }
    }

    fn set_hovered(&mut self, hovered: bool) {
        self.state.hovered = hovered;
        let place = self.place();
        place.hover_pending = false;
        let check = Alarm::Hover(place.key());
        if hovered {
            self.alarm(check, HOVER_CHECK);
        } else {
            place.pane.point(None);
            place.pane.pressed = None;
            self.no_alarm(check);
            self.alarm(Alarm::Tidy, TIDY);
        }
        self.update();
    }

    fn mouse_move(&mut self, p: (f32, f32), left_down: bool) -> Option<Later> {
        if let Some((from, moved)) = self.dragging.filter(|_| left_down) {
            let at = NSEvent::mouseLocation();
            if !moved && (at.x - from.x).abs().max((at.y - from.y).abs()) < 5.0 {
                return None;
            }
            if !moved {
                // Small while it is carried, so that its place is easy to see.
                self.dragging = Some((from, true));
                self.set_hovered(false);
            }
            self.drag_to(at);
            return None;
        }
        let (hovered, busy, top) = (self.state.hovered, self.busy, self.state.look.top());
        let place = self.place();
        if !hovered && !place.hover_pending && !busy {
            place.hover_pending = true;
            let check = Alarm::Hover(place.key());
            self.alarm(check, HOVER_DELAY);
        }
        let place = self.place();
        let far = (p.0 - place.from.0).abs().max((p.1 - place.from.1).abs()) > 4.0;
        if let (Some(Action::ShelfOpen(row)), true) = (place.pane.pressed, left_down && far) {
            place.pane.pressed = None;
            return self.state.file(row).cloned().map(Later::DragOut);
        }
        let action = place.action_at(p, top).filter(|_| hovered);
        if place.pane.point(action) {
            self.refresh();
        }
        None
    }

    fn mouse_down(&mut self, p: (f32, f32)) {
        let top = self.state.look.top();
        let place = self.place();
        place.from = p;
        let action = place.action_at(p, top);
        place.pane.point(action);
        place.pane.press();
        if action.is_none() && self.state.look.manual() {
            self.dragging = Some((NSEvent::mouseLocation(), false));
        }
        self.refresh();
    }

    fn click(&mut self, p: (f32, f32)) -> Option<Later> {
        if let Some((_, true)) = self.dragging.take() {
            return self.save();
        }
        let top = self.state.look.top();
        let place = self.place();
        let action = place.action_at(p, top);
        place.pane.point(action);
        let clicked = place.pane.release();
        self.refresh();
        let clicked = clicked?;
        let style = self.state.look.style;
        let effect = self.state.act(clicked, now());
        match clicked {
            Action::Feature(_) => self.switch_features(),
            Action::Show(Page::Settings) | Action::Tab(_) => self.find_connections(),
            Action::Screen(_) => {
                self.keep_screens();
                self.settle();
            }
            Action::Choose(Choice::Shape | Choice::Place, _) => self.follow_screens(),
            // The player may have ended, or play something else by now.
            Action::Show(Page::Home) if self.state.features.on(Feature::Music) => self.listen_to_player(),
            _ => {}
        }
        if style != self.state.look.style {
            self.state.backdrop = None;
            self.load_backdrop();
        }
        // An answer has to be sent before `update` lets go of its hook.
        let later = effect.and_then(|e| self.follow_up(e));
        self.update();
        later
    }

    /// Does what an action asks for, or says what is left to do.
    fn follow_up(&mut self, effect: Effect) -> Option<Later> {
        match effect {
            Effect::Previous => self.press_player(Press::Previous),
            Effect::PlayPause => self.press_player(Press::PlayPause),
            Effect::Next => self.press_player(Press::Next),
            Effect::Save => return self.save(),
            Effect::Startup => {
                let result = startup::set(!self.state.links.startup);
                self.state.links.startup = startup::on();
                self.update();
                return result
                    .err()
                    .map(|e| Later::Message(format!("macOS did not accept this change.\n\n{e}")));
            }
            Effect::Answer { hook, answer, window } => {
                // It was taken off the island already, so `release_hooks` must not come first.
                let line = self.hooks.remove(&hook);
                if !line.is_some_and(|mut line| claude::answer(&mut line, &answer)) {
                    if window != 0 {
                        bring_up(window);
                    }
                    return Some(Later::Message(
                        "Your answer did not arrive.\n\nPlease answer in the session's own window.".into(),
                    ));
                }
            }
            other => return Some(Later::Do(other)),
        }
        None
    }

    fn save(&self) -> Option<Later> {
        let settings = Settings {
            shelf: self.state.shelf.clone(),
            calendars: self.state.calendars.clone(),
            look: self.state.look,
            picture: self.picture.clone(),
            screens: self.chosen.clone(),
            profiles: self.profiles.clone(),
            features: self.state.features,
            notes: self.state.notes.all.clone(),
        };
        let error = settings.save().err()?;
        Some(Later::Message(format!(
            "The settings could not be saved.\n\n{error}"
        )))
    }

    fn ring(&mut self, what: Alarm) {
        self.alarms.remove(&what);
        match what {
            Alarm::Change => self.update(),
            Alarm::Calendar => {
                self.state.utc_offset_minutes = utc_offset_minutes();
                calendar::refresh(None);
                self.alarm(what, CALENDAR);
            }
            Alarm::Update => {
                update::look(false);
                self.alarm(what, UPDATE);
            }
            Alarm::Clipboard => {
                self.alarm(what, CLIPBOARD);
                let copies = clipboard::changes();
                if std::mem::replace(&mut self.copies, copies) != copies {
                    self.read_clipboard();
                }
            }
            Alarm::Tidy => give_back_memory(),
            Alarm::Quiet => {
                if self.sound.as_ref().is_some_and(sound::Watch::playing) {
                    self.alarm(what, QUIET);
                } else if let Some(player) = &mut self.player {
                    player.close();
                }
            }
            Alarm::Wave(key) if self.turn_to(key) => {
                self.alarm(what, WAVE);
                if !self.place().pane.reshaping() {
                    self.paint(Part::Wave);
                }
            }
            Alarm::Hover(key) if self.turn_to(key) => {
                let inside = self.pointer_inside();
                if self.busy || self.dragging.is_some() || self.dragging_out {
                    self.alarm(what, HOVER_CHECK);
                } else if inside && self.place().hover_pending {
                    self.set_hovered(true);
                } else if inside || self.state.notes.writing {
                    self.alarm(what, HOVER_CHECK);
                } else {
                    self.set_hovered(false);
                }
            }
            Alarm::Wave(_) | Alarm::Hover(_) => {}
        }
    }

    fn read_clipboard(&mut self) {
        let is_calendar = |text: &str| {
            let link = calendar::clean_link(text);
            link.is_some_and(|link| self.state.calendars.iter().any(|c| c.link == link))
        };
        if let Some(text) = clipboard::read(false).filter(|t| !is_calendar(t)) {
            self.state.add_clip(text);
            self.update();
        }
    }

    fn receive(&mut self, event: UiEvent) -> Option<Later> {
        let mut later = None;
        // Something that was still on its way when its feature went off.
        let needs = match &event {
            UiEvent::Track(_) | UiEvent::Art(_) => Some(Feature::Music),
            UiEvent::Battery { .. } => Some(Feature::Devices),
            UiEvent::Meetings { .. } => Some(Feature::Meetings),
            UiEvent::Thumb { .. } => Some(Feature::Shelf),
            _ => None,
        };
        if needs.is_some_and(|f| !self.state.features.on(f)) {
            return None;
        }
        match event {
            UiEvent::Track(track) => self.state.track = track,
            UiEvent::Art(art) => self.state.set_art(art),
            UiEvent::MusicGone => {
                self.player = None;
                if let Some(press) = self.press.take() {
                    self.press_player(press);
                }
                return None;
            }
            UiEvent::Sound => self.look_at_sound(),
            UiEvent::Outputs => {
                self.look_at_headphones();
                self.look_at_sound();
            }
            UiEvent::Thumb { path, image } => self.state.set_thumb(path, image),
            UiEvent::PictureChosen(path) => {
                self.picture = Some(path);
                self.state.has_picture = true;
                self.load_backdrop();
                return self.save();
            }
            UiEvent::Picture(mut image) => {
                if self.state.look.style == Style::Picture {
                    self.state.look.style.tone(&mut image);
                    self.state.backdrop = Some(image.covering(BACKDROP).into());
                }
            }
            UiEvent::ProfileChosen(path) => later = self.add_profile(&path),
            UiEvent::Battery { name, battery } => {
                if self.headphones.contains(&name) {
                    match battery {
                        Some(b @ 0..=20) => self.state.device_low(&name, b, now()),
                        Some(b) => self.state.device_connected(&name, Some(b), now()),
                        None => {}
                    }
                }
            }
            UiEvent::Hook(mut event, mut line) => {
                let taken = self.state.features.on(Feature::Assistants);
                let front = front();
                let in_view = event.window != 0 && event.window == front;
                if event.agent == Agent::Codex && in_view {
                    event.reply = 0;
                }
                claude::take(&mut line, taken);
                if !taken {
                    return None;
                }
                if event.reply != 0 {
                    self.last_hook += 1;
                    event.reply = self.last_hook;
                    claude::watch(&line, event.reply);
                    self.hooks.insert(event.reply, line);
                }
                self.state.claude(*event, now(), in_view);
            }
            UiEvent::HookGone(hook) => {
                self.hooks.remove(&hook);
                self.state.hook_gone(hook);
            }
            UiEvent::Meetings {
                result: Ok(all),
                asked,
            } => later = self.take_calendars(all, asked),
            UiEvent::Meetings {
                result: Err(reason),
                asked: Some(id),
            } => {
                later = self.take_calendars(vec![(id, Err(reason))], Some(id));
            }
            UiEvent::Meetings { .. } => {}
            UiEvent::Update {
                result: Ok(Some(offer)),
                asked,
            } => {
                if asked {
                    later = Some(Later::Offer);
                } else if !self.updating {
                    self.state.update_ready(&offer.version, now());
                }
                self.offer = Some(offer);
            }
            UiEvent::Update { result, asked: true } => {
                later = Some(Later::Message(match result {
                    Ok(_) => format!("You have the newest version, {}.", update::CURRENT),
                    Err(reason) => format!("Could not look for updates.\n\n{reason}"),
                }));
            }
            // Tomorrow's check will do.
            UiEvent::Update { .. } => {}
            UiEvent::Installed(Ok(())) => later = Some(Later::Restart),
            UiEvent::Installed(Err(reason)) => {
                self.updating = false;
                later = Some(Later::Message(format!(
                    "The update could not be installed.\n\n{reason}\n\nYou still have version {}.",
                    update::CURRENT
                )));
            }
        }
        self.update();
        later
    }

    fn add_profile(&mut self, path: &str) -> Option<Later> {
        let Some((agent, file)) = claude::hooks_file(Path::new(path)) else {
            return Some(Later::Message(
                "This file does not belong to Claude Code or Codex.\n\nChoose Claude Code's settings.json, or \
                 Codex's config.toml or hooks.json."
                    .into(),
            ));
        };
        let name = file.to_string_lossy().into_owned();
        if !self.profiles.contains(&name) {
            self.profiles.push(name.clone());
        }
        // It was chosen to be connected.
        let result = claude::change(&file, agent, true);
        self.find_connections();
        let is_it = |p: &&Profile| p.file == name;
        let mut later = None;
        match (&result, self.state.links.profiles.iter().find(is_it)) {
            (Ok(()), Some(profile)) => {
                let profile = profile.name.clone();
                self.state.connected(agent, &profile, now());
            }
            (Err(error), _) => later = Some(left_alone(&file, error)),
            _ => {}
        }
        self.save().or(later)
    }

    /// Connects or disconnects a profile. The settings show the result, so there is only
    /// something to say if it did not work.
    fn connect(&mut self, agent: Agent, file: &Path, add: bool) -> Option<Later> {
        let result = claude::change(file, agent, add);
        self.find_connections();
        self.update();
        result.err().map(|error| left_alone(file, &error))
    }

    fn add_calendar(&mut self, link: String) -> Option<Later> {
        // The link is a secret, so it does not belong in the history.
        self.state
            .clips
            .retain(|c| calendar::clean_link(c).as_ref() != Some(&link));
        let id = match self.state.add_calendar(link, now()) {
            Ok(id) => id,
            Err(reason) => return Some(Later::Message(reason)),
        };
        // Somebody who adds a calendar wants to see it.
        if !self.state.features.on(Feature::Meetings) {
            self.state.features.toggle(Feature::Meetings);
            self.running.toggle(Feature::Meetings);
        }
        self.alarm(Alarm::Calendar, CALENDAR);
        // The download reads the link from the settings.
        let failed = self.save();
        if failed.is_none() {
            calendar::refresh(Some(id));
        }
        self.update();
        failed
    }

    fn forget_calendar(&mut self, id: u64) -> Option<Later> {
        self.state.forget_calendar(id);
        if self.state.calendars.is_empty() {
            self.no_alarm(Alarm::Calendar);
        }
        self.update();
        self.save()
    }

    /// Takes what was downloaded. `asked` is a calendar that was just added.
    fn take_calendars(&mut self, all: Vec<Fetched>, asked: Option<u64>) -> Option<Later> {
        let mut later = None;
        let mut renamed = false;
        for (id, result) in all {
            match result {
                Ok(feed) => {
                    renamed |= self.state.set_feed(id, feed);
                    if asked == Some(id) {
                        self.state.calendar_added(id, now());
                    }
                }
                Err(reason) if asked == Some(id) => {
                    later = self.forget_calendar(id);
                    later = later.or(Some(Later::Message(format!(
                        "The calendar could not be read.\n\n{reason}\n\nThe link was not kept."
                    ))));
                }
                // Without a network the last known events are still the best guess.
                Err(_) => self.state.feed_failed(id),
            }
        }
        if renamed { self.save().or(later) } else { later }
    }
}

fn left_alone(file: &Path, error: &str) -> Later {
    Later::Message(format!(
        "This file was left as it was.\n\n{}\n\n{error}",
        file.display()
    ))
}

// What windows, timers and other threads call.

fn ring(what: Alarm) {
    with(|i| i.ring(what));
}

pub fn receive(event: UiEvent) {
    run_later(with(|i| i.receive(event)).flatten());
}

pub fn power_changed() {
    with(|i| {
        if i.state.features.on(Feature::Devices) {
            i.state.set_power(power::now(), now());
            i.update();
        }
    });
}

pub fn key_pressed(i: usize) {
    let later = with(|island| {
        let effect = island.state.press_key(i, now());
        let later = effect.and_then(|e| island.follow_up(e));
        island.update();
        later
    });
    run_later(later.flatten());
}

pub fn next_frame(view: &View) {
    with(|i| {
        if i.turn_to(view.key()) {
            i.next_frame();
        }
    });
}

pub fn mouse_move(view: &View, p: (f32, f32), left_down: bool) {
    at(view.key(), |i| i.mouse_move(p, left_down));
}

pub fn mouse_left(view: &View) {
    at(view.key(), |i| {
        if !i.state.hovered {
            // Somebody who only passed by.
            let place = i.place();
            place.hover_pending = false;
            let check = Alarm::Hover(place.key());
            i.no_alarm(check);
        }
        None
    });
}

pub fn mouse_down(view: &View, p: (f32, f32)) {
    at(view.key(), |i| {
        i.mouse_down(p);
        None
    });
}

pub fn mouse_up(view: &View, p: (f32, f32)) {
    at(view.key(), |i| i.click(p));
    move_keyboard();
}

pub fn scroll(view: &View, by: f64, precise: bool) {
    thread_local! {
        /// What is left of a movement that was too short for a row.
        static REST: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    }
    let all = REST.get() + if precise { by / 24.0 } else { by.signum() };
    REST.set(all.fract());
    let rows = all.trunc() as i32;
    if rows != 0 {
        at(view.key(), |i| {
            i.state.scroll_by(-rows);
            i.update();
            None
        });
    }
}

pub fn write(view: &View, text: &str) {
    at(view.key(), |i| {
        if i.state.notes.writing {
            i.state.write(text);
            i.update();
        }
        None
    });
}

pub fn edit(view: &View, edit: Edit) {
    at(view.key(), |i| {
        if i.state.notes.writing {
            i.state.edit(edit);
            i.update();
        }
        None
    });
}

pub fn enter(view: &View, shift: bool) {
    at(view.key(), |i| {
        if !i.state.notes.writing {
            return None;
        }
        let mut effect = None;
        if shift && i.state.notes.plain {
            i.state.write("\n");
        } else {
            effect = i.state.keep_note();
        }
        i.update();
        effect.and_then(|_| i.save())
    });
    move_keyboard();
}

pub fn escape(view: &View) {
    at(view.key(), |i| {
        i.state.notes.cancel();
        i.update();
        None
    });
    move_keyboard();
}

/// The person clicked somewhere else. What they wrote is kept.
pub fn unfocused() {
    let later = with(|i| {
        if !i.state.notes.writing {
            return None;
        }
        let effect = i.state.stop_writing();
        i.update();
        effect.and_then(|_| i.save())
    });
    run_later(later.flatten());
    move_keyboard();
}

/// Takes the keyboard when somebody begins to write, and gives it back afterwards.
fn move_keyboard() {
    // Taking it makes the window call us, so the island is not borrowed then.
    let who = with(|i| (i.places[i.at].window.handle(), i.state.notes.writing));
    if let Some((window, writing)) = who {
        window.set_writing(writing);
    }
}

/// Returns whether the island accepts the drag.
pub fn drag_over(view: &View, inside: bool) -> bool {
    let mut accept = false;
    at(view.key(), |i| {
        // A file from the shelf is already here.
        accept = inside && !i.busy && !i.dragging_out && i.state.features.on(Feature::Shelf);
        i.state.dragging = accept;
        if accept {
            i.state.show(Page::Shelf);
        }
        i.update();
        None
    });
    accept
}

pub fn is_dragging(view: &View) -> bool {
    let mut dragging = false;
    at(view.key(), |i| {
        dragging = i.state.dragging;
        None
    });
    dragging
}

pub fn dropped(view: &View, paths: Vec<String>) {
    at(view.key(), |i| {
        i.state.add_files(paths);
        i.set_hovered(true);
        i.save()
    });
}

pub fn drag_out_ended() {
    with(|i| i.dragging_out = false);
}

// What needs the island to be free.

fn run_later(later: Option<Later>) {
    let Some(later) = later else { return };
    with(|i| i.busy = true);
    let next = match later {
        Later::Do(effect) => do_effect(effect),
        Later::DragOut(path) => drag_out(&path),
        Later::Message(text) => {
            alert(&text, "OK", None);
            None
        }
        Later::Offer => offer_update(),
        Later::Restart => {
            if let Some(app) = update::bundle() {
                let _ = update::restart(&app);
            }
            quit();
            None
        }
    };
    with(|i| i.busy = false);
    run_later(next);
}

fn quit() {
    NSApplication::sharedApplication(main_thread()).terminate(None);
}

fn drag_out(path: &str) -> Option<Later> {
    if !Path::new(path).exists() {
        return Some(Later::Message(format!("This file is no longer there.\n\n{path}")));
    }
    let window = with(|i| {
        i.dragging_out = true;
        i.places[i.at].window.handle()
    })?;
    if !window.drag_out(path) {
        drag_out_ended();
    }
    None
}

fn offer_update() -> Option<Later> {
    let offer = with(|i| i.offer.clone().filter(|_| !i.updating)).flatten()?;
    let question = format!(
        "Install version {}?\n\n{}\n\nJazeera Notch restarts by itself. Your shelf, calendars and \
         connections stay. Clipboard history and a running focus timer start over.",
        offer.version, offer.notes
    );
    // The answer can take a while, so look again before starting.
    let install = alert(&question, "Install", Some("Later"));
    if install && with(|i| !std::mem::replace(&mut i.updating, true)) == Some(true) {
        with(Island::update);
        update::fetch();
    }
    None
}

fn do_effect(effect: Effect) -> Option<Later> {
    match effect {
        Effect::Copy(text) => clipboard::write(&text),
        Effect::OpenUrl(target) => {
            if let Some(url) = NSURL::URLWithString(&NSString::from_str(&target)) {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
        }
        Effect::OpenFile(target) => {
            if !Path::new(&target).exists() {
                return Some(Later::Message(format!(
                    "This file is no longer there.\n\n{target}"
                )));
            }
            let url = NSURL::fileURLWithPath(&NSString::from_str(&target));
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
        Effect::ShowWindow(target) => bring_up(target),
        Effect::Update => return offer_update(),
        Effect::FindProfile => thumbs::choose_profile(),
        Effect::CheckUpdate => update::look(true),
        Effect::PickPicture => {
            thumbs::choose_picture();
            return with(|i| i.save()).flatten();
        }
        Effect::Connect(agent, file) => {
            let file = Path::new(&file);
            return with(|i| i.connect(agent, file, !claude::connected(file))).flatten();
        }
        Effect::ForgetProfile(agent, file) => {
            return with(|i| {
                let failed = i.connect(agent, Path::new(&file), false);
                if failed.is_some() {
                    return failed;
                }
                i.profiles.retain(|p| *p != file);
                i.find_connections();
                i.update();
                i.save()
            })
            .flatten();
        }
        Effect::AddCalendar => return use_calendar(),
        Effect::ForgetCalendar(id) => {
            let name = with(|i| i.state.calendar(id).map(|c| c.name.clone())).flatten()?;
            let sure = alert(
                &format!("Remove \"{name}\" from the island?"),
                "Remove",
                Some("Cancel"),
            );
            return sure.then(|| with(|i| i.forget_calendar(id)).flatten()).flatten();
        }
        // `follow_up` has done these.
        Effect::Previous
        | Effect::PlayPause
        | Effect::Next
        | Effect::Save
        | Effect::Startup
        | Effect::Answer { .. } => {}
    }
    None
}

/// Shows the app that this process belongs to.
fn bring_up(process: u64) {
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(process as i32) {
        app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    }
}

/// Adds the calendar whose link was copied.
fn use_calendar() -> Option<Later> {
    let link = clipboard::read(true);
    let Some(link) = link.as_deref().and_then(calendar::clean_link) else {
        return Some(Later::Message(
            "Copy your calendar's private iCal link first, then come back and add it here.\n\n\
             Google Calendar: Settings, your calendar, \"Secret address in iCal format\".\n\
             Outlook: Settings, Shared calendars, Publish a calendar, the ICS link.\n\
             iCloud: share the calendar as a public calendar, then copy its link."
                .into(),
        ));
    };
    with(|i| i.add_calendar(link)).flatten()
}

/// Opens the right-click menu. What is chosen comes to `picked`.
pub fn menu(view: &View) {
    let mtm = view.mtm();
    let Some((updating, offered)) = with(|i| {
        i.busy = true;
        (i.updating, i.offer.as_ref().map(|o| o.version.clone()))
    }) else {
        return;
    };
    let update_text = match offered {
        _ if updating => "Updating...".into(),
        Some(version) => format!("Update to {version}..."),
        None => format!("Check for Updates (this is {})", update::CURRENT),
    };
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for (id, text) in [
        (MENU_CALENDAR, "Add the Calendar Link I Copied"),
        (MENU_CLEAR, "Clear Clipboard History"),
        (0, ""),
        (MENU_SETTINGS, "Settings"),
        (MENU_UPDATE, &update_text),
        (0, ""),
        (MENU_QUIT, "Quit Jazeera Notch"),
    ] {
        if id == 0 {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            continue;
        }
        // SAFETY: the view has this method, and outlives the menu.
        unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(text),
                Some(sel!(picked:)),
                ns_string!(""),
            );
            let target: &AnyObject = view;
            item.setTarget(Some(target));
            item.setTag(id);
            item.setEnabled(id != MENU_UPDATE || !updating);
            menu.addItem(&item);
        }
    }
    let mut place = NSEvent::mouseLocation();
    if let Some(screen) = view.window().and_then(|w| w.screen()) {
        // Below the menu bar, or its first lines would be cut off.
        let room = screen.visibleFrame();
        place.y = place.y.min(room.origin.y + room.size.height - 4.0);
    }
    // Returns when the menu has closed.
    menu.popUpMenuPositioningItem_atLocation_inView(None, place, None);
    with(|i| {
        i.busy = false;
        i.alarm(Alarm::Tidy, TIDY);
    });
}

pub fn picked(view: &View, item: isize) {
    match item {
        MENU_CALENDAR => run_later(Some(Later::Do(Effect::AddCalendar))),
        MENU_CLEAR => {
            with(|i| {
                i.state.clear_clips();
                i.update();
            });
        }
        MENU_SETTINGS => at(view.key(), |i| {
            i.find_connections();
            i.state.show(Page::Settings);
            i.set_hovered(true);
            None
        }),
        MENU_UPDATE => {
            let known = with(|i| i.offer.is_some()) == Some(true);
            run_later(Some(if known {
                Later::Offer
            } else {
                Later::Do(Effect::CheckUpdate)
            }));
        }
        MENU_QUIT => quit(),
        _ => {}
    }
}
