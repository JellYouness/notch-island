//! The island as a whole: what happens after input, news and time, and what is drawn.

use crate::bus::Bus;
use crate::calendar::{self, now, utc_offset_minutes};
use crate::devices::{self, Devices};
use crate::dialog::{Dialog, Kind, Then};
use crate::display::{Area, Display, Id, Input, Key, Place, Screen};
use crate::event::{Event, Inbox, Notify, channel_with_wake};
use crate::music::Music;
use crate::notices::{self, Notices};
use crate::portal::{self, For};
use crate::sensors::{Brightness, Cameras, camera_user};
use crate::sessions::Sessions;
use crate::settings::Settings;
use crate::sound::{self, Sound};
use crate::text::Text;
use crate::update::{self, Offer};
use crate::wayland::Wayland;
use crate::x11::X11;
use crate::{claude, files, startup};
use island_core::calendar::Fetched;
use island_core::canvas::{Canvas, Image, Rect};
use island_core::claude::Agent;
use island_core::feature::{Feature, Features};
use island_core::look::Style;
use island_core::pane::{self, Part, shows_files};
use island_core::state::{Action, Effect, Level, Page, Profile, Shape, State, Updates};
use island_core::view::{BACKDROP, THUMB, has_wave, lay_out, size};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::collections::VecDeque;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The wave needs far fewer frames than a movement does.
const WAVE: Duration = ms(42);
/// Passing over the island on the way to something else must not open it.
const OPEN_DELAY: Duration = ms(130);
const CLOSE_DELAY: Duration = ms(120);
/// How long the island keeps the keyboard after the pointer has left and the last key.
/// Some Wayland desktops do not let a click elsewhere take it away.
const WRITING: Duration = ms(6000);
/// The pointer is on its way back after it has dropped a file.
const AFTER_DROP: Duration = ms(1500);
/// How long a menu stays after the pointer has left it.
const MENU_DELAY: Duration = ms(700);
const CALENDARS: Duration = ms(10 * 60 * 1000);
const UPDATES: Duration = ms(24 * 60 * 60 * 1000);
/// How often glass follows what is behind it, while there is any on show.
const GLASS: Duration = ms(1000);
/// How old a picture of the wallpaper may be when the island opens.
const WALLPAPER: Duration = ms(10 * 60 * 1000);
/// A program shows in the list of open files a moment after it has opened a camera.
const CAMERA_DELAY: Duration = ms(300);
/// Time stands still for a sleeping computer, so what has an hour is looked at this often.
const LONGEST_WAIT: Duration = ms(60 * 1000);
/// Closer to the edge than this, the pointer can hardly hit the island.
const LEAST_HIT: f32 = 10.0;
/// The system's own name for a program, as the island's core says it.
const APP: &str = "shell:AppsFolder\\";

/// The island on one screen.
struct Pane {
    id: Id,
    screen: Screen,
    core: pane::Pane<Text>,
    /// What `State` holds for the pane being worked on.
    hovered: bool,
    filing: bool,
    backdrop: Option<Rc<Image>>,
    /// The size of the last frame in pixels.
    sheet: (usize, usize),
    /// Frames are being drawn one after the other.
    running: bool,
    last: Instant,
    /// When the next one is due, if the display does not say so.
    next: Option<Instant>,
    /// The display could not take a frame that is needed.
    stale: bool,
    /// The pointer is on the window.
    over: bool,
    opens: Option<Instant>,
    closes: Option<Instant>,
    /// Where the button went down, relative to the island.
    down: Option<(f32, f32)>,
    /// A window fills the screen.
    covered: bool,
    glazing: bool,
    glazed: Option<Instant>,
    glass: Option<Instant>,
    wave: Option<Instant>,
    /// The hour at which something changes by itself.
    change: Option<u64>,
}

struct App {
    display: Box<dyn Display>,
    notify: Notify,
    state: State,
    /// Input that nobody has looked at yet.
    waiting: Vec<Input>,
    panes: Vec<Pane>,
    /// The one being worked on, whose hovering and so on is in `state`.
    at: usize,
    screens: Vec<Screen>,
    /// The names of the chosen ones. They may not be connected right now.
    chosen: Vec<String>,
    /// Settings files of assistants that the person pointed to.
    profiles: Vec<String>,
    picture: Option<String>,
    /// The features that are at work.
    running: Features,
    animate: bool,

    session: Option<Bus>,
    system: Option<Bus>,
    music: Option<Music>,
    devices: Option<Devices>,
    notices: Option<Notices>,
    sound: Option<(Sound, sound::Wanted)>,
    brightness: Option<(Brightness, Option<u8>)>,
    cameras: Option<Cameras>,
    /// When to look who uses the camera.
    camera: Option<Instant>,
    microphone: Option<String>,
    hooks: Option<claude::Hooks>,
    /// Where the cover on show came from.
    art: String,

    calendars_due: Option<Instant>,
    updates_due: Instant,
    /// Shelf files whose picture was asked for, and for which scale.
    pictured: (Vec<String>, f32),
    /// Where the pointer was last: relative to the island in logical units, and in the
    /// display's units.
    pointer: ((f32, f32), (f32, f32)),
    /// The last key, while somebody writes.
    typed: Option<Instant>,
    /// The person holds the island itself: where that began, and whether it has moved.
    dragging: Option<((f32, f32), bool)>,
    dialog: Option<Dialog>,
    /// Waits until the one on show is closed.
    dialogs: VecDeque<Kind>,
    offer: Option<Offer>,
    /// A new version is being downloaded.
    updating: bool,
    end: Option<End>,
    /// The clipboard was asked for to get a calendar's link out of it.
    linking: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Quit,
    /// Make way for the new version.
    Restart,
}

pub fn say(text: &str) {
    eprintln!("Jazeera Notch: {text}");
}

/// Shows the island until the person quits. `updated` is true when the previous
/// version started this one. Returns the exit code.
pub fn run(updated: bool) -> i32 {
    let hooks = match claude::Hooks::listen() {
        Ok(None) => {
            say("it is already running.");
            return 0;
        }
        Ok(hooks) => hooks,
        Err(e) => {
            say(&format!("Claude Code and Codex cannot reach the island: {e}"));
            None
        }
    };
    let (notify, inbox) = match channel_with_wake() {
        Ok(pair) => pair,
        Err(e) => {
            say(&format!("could not start: {e}"));
            return 1;
        }
    };
    let wayland = Wayland::connect(notify.clone()).map(|w| Box::new(w) as Box<dyn Display>);
    let display = wayland.map_or_else(|| X11::connect().map(|x| Box::new(x) as Box<dyn Display>), Ok);
    let display = match display {
        Ok(display) => display,
        Err(e) => {
            say(&format!("no desktop to show it on ({e})."));
            return 1;
        }
    };
    let mut app = App::new(display, notify, hooks);
    app.start(updated);
    let code = app.work(&inbox);
    if let Some(hooks) = app.hooks.take() {
        hooks.close();
    }
    if app.end == Some(End::Restart) {
        use std::os::unix::process::CommandExt;
        // Only returns if it did not work.
        let program = update::program().unwrap_or_default();
        say(&Command::new(program).arg(update::UPDATED_ARG).exec().to_string());
        return 1;
    }
    code
}

impl Pane {
    fn new(id: Id, screen: Screen) -> Self {
        Self {
            id,
            core: pane::Pane::new(Text::new(), screen.scale),
            screen,
            hovered: false,
            filing: false,
            backdrop: None,
            sheet: (0, 0),
            running: false,
            last: Instant::now(),
            next: None,
            stale: false,
            over: false,
            opens: None,
            closes: None,
            down: None,
            covered: false,
            glazing: false,
            glazed: None,
            glass: None,
            wave: None,
            change: None,
        }
    }

    /// Of the island in its window, in logical units.
    fn left(&self) -> f32 {
        (self.sheet.0 as f32 / self.core.scale - size(self.core.shape).0) / 2.0
    }
}

/// The part of the settings of a desktop that asks for less movement.
fn animations_on() -> bool {
    files::setting("org.gnome.desktop.interface", "enable-animations").as_deref() != Some("false")
}

/// Starts another program, and forgets about it.
fn start(program: &str, args: &[&str]) -> bool {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    // Otherwise it would stay in the list of processes after it has ended.
    let wait = move || drop(child.wait());
    let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(wait);
    true
}

/// Brings up the program that sent a notification.
fn open_app(id: &str) {
    let name = id.trim_end_matches(".desktop");
    if start("gtk-launch", &[name]) {
        return;
    }
    let entry = files::entry(id);
    let line = entry.as_deref().and_then(|e| files::entry_value(e, "Exec"));
    // Without the places where files would go.
    let words = line
        .unwrap_or_default()
        .split_whitespace()
        .filter(|w| !w.starts_with('%'));
    let words: Vec<&str> = words.map(|w| w.trim_matches('"')).collect();
    if let [program, args @ ..] = &words[..] {
        start(program, args);
    }
}

impl App {
    fn new(display: Box<dyn Display>, notify: Notify, hooks: Option<claude::Hooks>) -> Self {
        let settings = Settings::load();
        let mut state = State::default();
        state.utc_offset_minutes = utc_offset_minutes();
        state.shelf = settings.shelf;
        state.look = settings.look;
        state.has_picture = settings.picture.is_some();
        state.features = settings.features;
        state.keyless = !display.shares_keys();
        state.notes.all = settings.notes;
        state.apps = settings.apps;
        state.calendars = settings.calendars;
        Self {
            display,
            notify,
            state,
            waiting: Vec::new(),
            panes: Vec::new(),
            at: 0,
            screens: Vec::new(),
            chosen: settings.screens,
            profiles: settings.profiles,
            picture: settings.picture,
            running: Features::NONE,
            animate: true,
            session: None,
            system: None,
            music: None,
            devices: None,
            notices: None,
            sound: None,
            brightness: None,
            cameras: None,
            camera: None,
            microphone: None,
            hooks,
            art: String::new(),
            calendars_due: None,
            updates_due: Instant::now(),
            pictured: (Vec::new(), 0.0),
            pointer: Default::default(),
            typed: None,
            dragging: None,
            dialog: None,
            dialogs: VecDeque::new(),
            offer: None,
            updating: false,
            end: None,
            linking: false,
        }
    }

    fn start(&mut self, updated: bool) {
        self.animate = animations_on();
        self.find_screens();
        self.switch_features();
        if updated {
            self.state.updated(update::CURRENT, now());
        }
        self.update();
        startup::register();
        claude::refresh(&self.profiles);
    }

    // Waiting.

    fn work(&mut self, inbox: &Inbox) -> i32 {
        loop {
            let mut input = std::mem::take(&mut self.waiting);
            input.extend(self.display.poll());
            for input in input {
                if matches!(input, Input::Closed) {
                    return 0;
                }
                self.input(input);
            }
            self.tick();
            self.settle_hover();
            self.move_keyboard();
            self.next_dialog();
            if self.end.is_some() {
                return 0;
            }
            // Sends what was drawn. Answers to our own questions can bring input along,
            // so there may be some without anything new to read.
            self.waiting = self.display.poll();
            if self.waiting.is_empty() {
                self.wait(inbox);
            }
        }
    }

    /// Waits until something happens, and takes what has arrived.
    fn wait(&mut self, inbox: &Inbox) {
        #[derive(Clone, Copy, PartialEq)]
        enum From {
            Display,
            Inbox,
            Session,
            System,
            Notices,
            Hooks,
            Brightness,
            Cameras,
        }
        let mut from = vec![From::Display, From::Inbox];
        let mut fds = vec![
            PollFd::from_borrowed_fd(self.display.fd(), PollFlags::IN),
            PollFd::new(inbox, PollFlags::IN),
        ];
        let notices = self.notices.as_ref().map(|n| &n.bus);
        for (bus, name) in [
            (self.session.as_ref(), From::Session),
            (self.system.as_ref(), From::System),
            (notices, From::Notices),
        ] {
            if let Some(bus) = bus {
                let sends = if bus.waiting() {
                    PollFlags::OUT
                } else {
                    PollFlags::empty()
                };
                fds.push(PollFd::new(bus, PollFlags::IN | sends));
                from.push(name);
            }
        }
        for fd in self.hooks.iter().flat_map(|h| h.fds()) {
            fds.push(PollFd::from_borrowed_fd(fd, PollFlags::IN));
            from.push(From::Hooks);
        }
        if let Some((brightness, _)) = &self.brightness {
            fds.push(PollFd::new(brightness, PollFlags::PRI));
            from.push(From::Brightness);
        }
        if let Some(cameras) = &self.cameras {
            fds.push(PollFd::new(cameras, PollFlags::IN));
            from.push(From::Cameras);
        }
        let wait = self.due().map(|d| Timespec {
            tv_sec: d.as_secs() as i64,
            // Never a moment too early, which would mean another turn.
            tv_nsec: d.subsec_nanos().into(),
        });
        if poll(&mut fds, wait.as_ref()).is_err() {
            return;
        }
        let ready = |i: &usize| !fds[*i].revents().is_empty();
        let mut woken: Vec<From> = (0..fds.len()).filter(ready).map(|i| from[i]).collect();
        woken.dedup();
        drop(fds);
        for from in woken {
            match from {
                // The next turn begins with it.
                From::Display => {}
                From::Inbox => {
                    inbox.clear();
                    while let Some(event) = inbox.next() {
                        self.event(event);
                    }
                }
                From::Session => self.read_session(),
                From::System => self.read_system(),
                From::Notices => self.read_notices(),
                From::Hooks => self.read_hooks(),
                From::Brightness => self.read_brightness(),
                From::Cameras => {
                    if self.cameras.as_ref().is_some_and(Cameras::read) {
                        self.camera = Some(Instant::now() + CAMERA_DELAY);
                    }
                }
            }
        }
    }

    /// How long until there is something to do.
    fn due(&self) -> Option<Duration> {
        let busy = self.dialog.is_some();
        let panes = self.panes.iter().flat_map(|p| {
            let closes = p.closes.filter(|_| !busy);
            [p.next, p.opens, closes, p.glass, p.wave]
        });
        let all = panes.chain([
            self.display.due(),
            self.calendars_due,
            Some(self.updates_due),
            self.camera,
            self.writing_ends(),
            self.devices.as_ref().and_then(Devices::due),
            self.dialog.as_ref().and_then(|d| d.closes),
        ]);
        let from_now = |at: Instant| at.saturating_duration_since(Instant::now());
        let next = all.flatten().min().map(from_now);
        let change = self.panes.iter().filter_map(|p| p.change).min();
        let change = change.map(|at| ms(at.saturating_sub(now()).max(1)).min(LONGEST_WAIT));
        next.into_iter().chain(change).min()
    }

    fn writing_ends(&self) -> Option<Instant> {
        let leaves = self.display.paced() && self.panes.iter().all(|p| !p.over);
        self.typed.filter(|_| leaves).map(|at| at + WRITING)
    }

    /// Does what is due.
    fn tick(&mut self) {
        let time = Instant::now();
        let due = |at: &mut Option<Instant>| at.take_if(|at| *at <= time).is_some();
        let hour = now();
        if self.panes.iter().any(|p| p.change.is_some_and(|at| at <= hour)) {
            self.update();
        }
        self.each(|app| {
            let p = &mut app.panes[app.at];
            if due(&mut p.next) && p.running {
                app.next_frame();
            }
            let p = &mut app.panes[app.at];
            if due(&mut p.wave) {
                p.wave = Some(time + WAVE);
                // The movement draws it too.
                if !p.running && !p.stale {
                    app.paint(Part::Wave);
                }
            }
            if due(&mut app.panes[app.at].opens) {
                app.set_hovered(true);
            }
            if due(&mut app.panes[app.at].glass) {
                app.panes[app.at].glass = Some(time + GLASS);
                app.load_backdrop();
            }
        });
        if self.writing_ends().is_some_and(|at| at <= time) {
            self.stop_writing();
        }
        if due(&mut self.camera) {
            self.look_at_sensors();
        }
        if due(&mut self.calendars_due) {
            self.calendars_due = Some(time + CALENDARS);
            self.state.utc_offset_minutes = utc_offset_minutes();
            calendar::refresh(&self.notify, None);
        }
        if self.updates_due <= time {
            self.updates_due = time + UPDATES;
            update::look(&self.notify, false);
        }
        if self
            .devices
            .as_ref()
            .and_then(Devices::due)
            .is_some_and(|d| d <= time)
        {
            let news = self.devices.as_mut().map(Devices::connected);
            self.device_news(news.unwrap_or_default());
        }
        if self
            .dialog
            .as_ref()
            .and_then(|d| d.closes)
            .is_some_and(|c| c <= time)
        {
            self.close_dialog();
        }
    }

    /// Closes the island a moment after the pointer has left it, unless somebody is
    /// still at work in it.
    fn settle_hover(&mut self) {
        let time = Instant::now();
        let stays = self.dialog.is_some() || self.dragging.is_some() || self.state.notes.writing;
        self.each(|app| {
            let p = &mut app.panes[app.at];
            if p.over || stays || !app.state.hovered || p.down.is_some() {
                p.closes = None;
            } else if *p.closes.get_or_insert(time + CLOSE_DELAY) <= time {
                app.set_hovered(false);
            }
        });
    }

    // The panes.

    /// Takes up another pane.
    fn turn_to(&mut self, i: usize) {
        if i == self.at || i >= self.panes.len() {
            return;
        }
        if let Some(p) = self.panes.get_mut(self.at) {
            p.hovered = self.state.hovered;
            p.filing = self.state.dragging;
            p.backdrop = self.state.backdrop.take();
        }
        self.at = i;
        self.take_up();
    }

    fn take_up(&mut self) {
        if let Some(p) = self.panes.get_mut(self.at) {
            self.state.hovered = p.hovered;
            self.state.dragging = p.filing;
            self.state.backdrop = p.backdrop.take();
        }
    }

    fn turn_to_window(&mut self, id: Id) -> bool {
        let found = self.panes.iter().position(|p| p.id == id);
        found.inspect(|i| self.turn_to(*i)).is_some()
    }

    /// Does something for every pane and returns to the one it was working on.
    fn each(&mut self, mut f: impl FnMut(&mut Self)) {
        let first = self.at;
        for i in 0..self.panes.len() {
            self.turn_to(i);
            f(self);
        }
        self.turn_to(first);
    }

    fn pane(&mut self) -> &mut Pane {
        &mut self.panes[self.at]
    }

    /// Brings everything in line with the state. Call it after every change.
    fn update(&mut self) {
        self.state.tick(now());
        if let Some(hooks) = &mut self.hooks {
            let asked: Vec<u64> = self.state.hooks().collect();
            hooks.keep(&asked);
        }
        let seen = self.panes.iter().any(|p| !p.covered);
        let wanted = if seen { self.state.wanted_keys() } else { 0 };
        self.state.keys = self.display.hold_keys(wanted);
        self.state.links.updates = match &self.offer {
            _ if self.updating => Updates::Installing,
            Some(offer) => Updates::Found(offer.version.clone()),
            None => Updates::None,
        };
        self.each(Self::update_pane);
    }

    fn update_pane(&mut self) {
        let hour = now();
        let p = &mut self.panes[self.at];
        lay_out(&mut self.state, &mut p.core.lines);
        let (id, sheet, animate) = (p.id, p.sheet, self.animate && !p.covered);
        let display = &mut self.display;
        let old = || {
            let px = display.pixels(id);
            // Nothing was drawn yet, or into other memory.
            let whole = animate && !px.is_empty() && px.len() == sheet.0 * sheet.1;
            whole.then(|| Image {
                w: sheet.0,
                h: sheet.1,
                px: px.to_vec(),
            })
        };
        if p.core.follow(&self.state, hour, old) {
            // The old size is gone, so nobody knows what the pointer is on until it moves.
            p.core.point(None);
        }
        let shape = p.core.shape;
        p.change = self.state.next_change(hour);
        let time = Instant::now();
        let playing = self.state.track.as_ref().is_some_and(|t| t.playing);
        let waves = playing && animate && has_wave(shape);
        p.wave = waves.then(|| p.wave.unwrap_or(time + WAVE));
        let open = !matches!(shape, Shape::Rest | Shape::Grip) && !p.covered;
        let glass = self.state.look.style.is_glass() && open;
        p.glass = glass.then(|| p.glass.unwrap_or(time + GLASS));
        if shows_files(shape) {
            self.load_pictures();
        }
        self.refresh();
    }

    /// Draws now if everything stands still, or keeps the frames coming.
    fn refresh(&mut self) {
        let animate = self.animate;
        let p = self.pane();
        if !animate {
            p.core.finish();
        }
        if !p.core.moving() {
            return self.paint(Part::Whole);
        }
        if !p.running {
            p.running = true;
            p.last = Instant::now();
            self.next_frame();
        }
    }

    fn next_frame(&mut self) {
        let paced = self.display.paced();
        let p = self.pane();
        let time = Instant::now();
        let part = p.core.step((time - p.last).as_secs_f32());
        p.last = time;
        p.running = p.core.moving();
        let period = Duration::from_secs_f32(1.0 / p.screen.hz.max(20.0));
        p.next = (p.running && !paced).then_some(time + period);
        self.paint(part);
    }

    fn paint(&mut self, part: Part) {
        let p = &mut self.panes[self.at];
        if p.covered {
            return;
        }
        let Some(sheet) = self.display.begin(p.id, p.core.picture(&self.state)) else {
            // Everything again, once it can.
            (p.stale, p.core.dirty) = (true, true);
            return;
        };
        p.stale = false;
        p.core.dirty |= sheet.fresh;
        p.sheet = (sheet.w, sheet.h);
        let mut canvas = Canvas::new(sheet.w, sheet.h, self.display.pixels(p.id));
        p.core.draw(&self.state, &mut canvas, part, now(), self.animate);
        let limits = canvas.limits();
        let changed = Some(limits).filter(|l| *l != [0, 0, sheet.w, sheet.h]);
        let place = self.place();
        self.display.end(self.panes[self.at].id, place, changed);
    }

    /// Where the window goes with what it shows now.
    fn place(&self) -> Place {
        let p = &self.panes[self.at];
        let (look, free, unit) = (&self.state.look, &p.screen.free, p.screen.unit);
        let (w, h) = p.core.size();
        let (wide, high) = (free.w as f32, free.h as f32);
        // An island near the side or the bottom moves inward as it grows.
        let room = ((w / 2.0 + 10.0) * unit).min(wide / 2.0);
        let middle = (wide * look.place()).clamp(room, wide - room);
        let mut top = 0.0;
        if look.detached() {
            let lowest = (high - (h + 10.0) * unit).max(0.0);
            top = (high * look.spot.1).min(lowest) - look.top() * unit;
        }
        let shape = size(p.core.shape);
        // The top edge of the screen counts as part of the island.
        let y = if look.detached() { look.top() } else { 0.0 };
        let hit = Rect::new(p.left(), y, shape.0, (look.top() + shape.1 - y).max(LEAST_HIT));
        Place {
            middle: free.x as f32 + middle,
            top: free.y as f32 + top,
            hit,
        }
    }

    // Screens.

    /// Looks up the screens again and goes to the chosen ones, or to the main one
    /// while none of them is connected.
    fn find_screens(&mut self) {
        self.screens = self.display.screens();
        let shape = |s: &Screen| s.area.w as f32 / s.area.h.max(1) as f32;
        self.state.screens = self.screens.iter().map(shape).collect();
        let named = |s: &Screen| self.chosen.contains(&s.name);
        let any = self.screens.iter().any(named);
        let main = self.screens.iter().position(|s| s.main).unwrap_or(0);
        let chosen = |(i, s)| if any { named(s) } else { i == main };
        self.state.chosen = self.screens.iter().enumerate().map(chosen).collect();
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

    /// Gives every chosen screen its pane, and takes away the others.
    fn settle(&mut self) {
        let chosen = self.screens.iter().zip(&self.state.chosen);
        let wanted: Vec<Screen> = chosen.filter(|s| *s.1).map(|s| s.0.clone()).collect();
        let worked_on = self.panes.get(self.at).map(|p| p.id);
        // Everything goes back to its pane, before the panes change places.
        if let Some(p) = self.panes.get_mut(self.at) {
            p.hovered = std::mem::take(&mut self.state.hovered);
            p.filing = std::mem::take(&mut self.state.dragging);
            p.backdrop = self.state.backdrop.take();
        }
        let mut gone = Vec::new();
        self.panes.retain(|p| {
            let stays = wanted.iter().any(|s| s.name == p.screen.name);
            if !stays {
                gone.push(p.id);
            }
            stays
        });
        gone.into_iter().for_each(|id| self.display.close(id));
        for screen in wanted {
            match self.panes.iter_mut().find(|p| p.screen.name == screen.name) {
                Some(p) => {
                    if p.core.scale != screen.scale {
                        p.core.scale = screen.scale;
                        p.core.lines.clear();
                        p.core.finish();
                    }
                    if p.screen.free != screen.free {
                        p.glazed = None;
                    }
                    p.core.dirty = true;
                    p.screen = screen;
                }
                None => {
                    if let Some(id) = self.display.open(&screen, false) {
                        self.panes.push(Pane::new(id, screen));
                    }
                }
            }
        }
        let before = self.panes.iter().position(|p| Some(p.id) == worked_on);
        self.at = before.unwrap_or(0);
        self.take_up();
        self.each(Self::load_backdrop);
    }

    /// Moves the island to the pointer. Close to the top edge it attaches itself.
    fn drag_to(&mut self, to: (f32, f32)) {
        // On Wayland every screen has its own coordinates, so it stays on this one.
        let screens = if self.panes[self.at].screen.unit == 1.0 && self.display.paced() {
            None
        } else {
            self.screens.iter().position(|s| s.area.contains(to))
        };
        // A screen with an island of its own does not need this one.
        if let Some(i) = screens.filter(|i| !self.state.chosen[*i]) {
            let name = self.pane().screen.name.clone();
            if let Some(from) = self.screens.iter().position(|s| s.name == name) {
                self.state.chosen.swap(i, from);
                // The window itself moves there, since the button is held down on it.
                let screen = self.screens[i].clone();
                let p = self.pane();
                p.core.scale = screen.scale;
                p.screen = screen;
                self.keep_screens();
            }
        }
        let Screen { free, unit, .. } = &self.panes[self.at].screen;
        let x = (to.0 - free.x as f32) / free.w as f32;
        // Held by its middle.
        let y = to.1 - free.y as f32 - 11.0 * unit;
        let y = if y < 14.0 * unit { 0.0 } else { y / free.h as f32 };
        self.state.look.spot = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        self.update();
    }

    // What the island is filled with.

    /// Gets what the chosen style is filled with, if that is more than a colour.
    fn load_backdrop(&mut self) {
        let style = self.state.look.style;
        let p = &mut self.panes[self.at];
        if let (Style::Picture, Some(path)) = (style, &self.picture) {
            if self.state.backdrop.is_none() {
                files::load_picture(&self.notify, path.clone());
            }
            return;
        }
        if !style.is_glass() || p.glazing || p.covered {
            return;
        }
        let (unit, scale) = (p.screen.unit, p.screen.scale);
        let (area, free) = (p.screen.area, p.screen.free);
        let name = p.screen.name.clone();
        let old = p.glazed.is_none_or(|at| at.elapsed() > WALLPAPER);
        let place = self.place();
        let (w, h) = (BACKDROP.0 * unit, BACKDROP.1 * unit);
        let behind = Area {
            x: (place.middle - w / 2.0) as i32,
            y: place.top as i32,
            w: w as i32,
            h: h as i32,
        };
        if let Some(image) = self.display.behind(behind) {
            self.pane().glazing = true;
            let work = move || Event::Backdrop(name, Some(style.glaze(&image, scale)));
            self.notify.later(work);
        } else if old {
            // Where this display does not tell what is behind, the wallpaper stands in.
            let p = self.pane();
            (p.glazing, p.glazed) = (true, Some(Instant::now()));
            let (wide, high) = (area.w as f32, area.h as f32);
            let spot = files::Spot {
                x: (behind.x - area.x.min(free.x)) as f32 / wide,
                y: (behind.y - area.y.min(free.y)) as f32 / high,
                w: w / wide,
                h: h / high,
                shape: wide / high,
            };
            files::load_wallpaper(&self.notify, name, spot, style);
        }
    }

    fn set_backdrop(&mut self, image: Image) {
        // Most of the time nothing behind the island has moved.
        if self.state.backdrop.as_ref().is_none_or(|old| old.px != image.px) {
            self.state.backdrop = Some(image.into());
            let p = self.pane();
            p.core.dirty = true;
            if !p.running {
                self.paint(Part::Whole);
            }
        }
    }

    /// Asks for the pictures that are missing. Only while the shelf is on show, so
    /// that a shelf nobody looks at costs nothing.
    fn load_pictures(&mut self) {
        let scale = self.panes[self.at].core.scale;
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
            files::load_thumbs(&self.notify, paths, (side(THUMB.0), side(THUMB.1)));
        }
    }

    // Input.

    fn input(&mut self, input: Input) {
        let id = match input {
            Input::Move { id, .. }
            | Input::Leave(id)
            | Input::Down(id)
            | Input::Up(id)
            | Input::Menu(id)
            | Input::Wheel(id, _)
            | Input::Dragged(id, _)
            | Input::Dropped(id, _)
            | Input::Ready(id) => Some(id),
            _ => None,
        };
        if let Some(id) = id {
            if self.dialog.as_ref().is_some_and(|d| d.id == id) {
                return self.dialog_input(input);
            }
            // It may have gone meanwhile.
            if !self.turn_to_window(id) {
                return;
            }
        }
        match input {
            Input::Move { at, global, .. } => self.moved(at, global),
            Input::Leave(_) => {
                let p = self.pane();
                (p.over, p.opens) = (false, None);
                if p.down.is_none() && p.core.point(None) {
                    self.refresh();
                }
            }
            Input::Down(_) => self.press(),
            Input::Up(_) => self.click(),
            Input::Menu(_) => self.menu(),
            Input::Wheel(_, rows) => {
                self.state.scroll_by(rows);
                self.update();
            }
            Input::Key(key) => self.typed(key),
            Input::Unfocused => self.stop_writing(),
            Input::Dragged(_, inside) => {
                // A file from the shelf is already here.
                let accept = inside && self.dialog.is_none() && self.state.features.on(Feature::Shelf);
                self.state.dragging = accept;
                if accept {
                    self.state.show(Page::Shelf);
                }
                self.update();
            }
            Input::Dropped(_, paths) => self.dropped(paths),
            Input::Clipboard(text, asked) => self.clipboard(text, asked),
            Input::Shortcut(i) => {
                let effect = self.state.press_key(i, now());
                self.after(effect);
            }
            Input::Ready(_) => {
                let p = self.pane();
                if p.running {
                    self.next_frame();
                } else if p.stale {
                    self.paint(Part::Whole);
                }
            }
            Input::Screens => {
                self.find_screens();
                self.update();
            }
            Input::Covered(areas) => {
                self.each(|app| {
                    let p = app.pane();
                    let covers = |a: &Area| a.common(&p.screen.area) == p.screen.area;
                    p.covered = areas.iter().any(covers);
                    let (id, covered) = (p.id, p.covered);
                    app.display.show(id, !covered);
                });
                self.update();
            }
            Input::Closed => {}
        }
    }

    fn moved(&mut self, at: (f32, f32), global: (f32, f32)) {
        self.pane().over = true;
        if let Some((from, moved)) = self.dragging {
            let unit = self.pane().screen.unit;
            let far = (global.0 - from.0).abs().max((global.1 - from.1).abs());
            if !moved && far < 5.0 * unit {
                return;
            }
            if !moved {
                // Small while it is carried, so that its place is easy to see.
                self.dragging = Some((from, true));
                self.set_hovered(false);
            }
            return self.drag_to(global);
        }
        let place = (at.0 - self.pane().left(), at.1 - self.state.look.top());
        self.pointer = (place, global);
        if !self.state.hovered && self.pane().opens.is_none() && self.dialog.is_none() {
            self.pane().opens = Some(Instant::now() + OPEN_DELAY);
            // Just in time for when it opens.
            self.load_backdrop();
        }
        let p = self.pane();
        if let (Some(Action::ShelfOpen(row)), Some(from)) = (p.core.pressed, p.down)
            && (place.0 - from.0).abs().max((place.1 - from.1).abs()) > 5.0
        {
            (p.core.pressed, p.down) = (None, None);
            p.core.release();
            let id = p.id;
            if let Some(path) = self.state.file(row).cloned() {
                self.display.drag_out(id, &path);
            }
            return self.refresh();
        }
        let action = p.core.action_at(place);
        if p.core.point(action) {
            self.refresh();
        }
    }

    fn press(&mut self) {
        let (place, global) = self.pointer;
        let manual = self.state.look.manual();
        // A menu closes with a click elsewhere.
        if self.dialog.as_ref().is_some_and(Dialog::is_menu) {
            self.close_dialog();
        }
        let p = self.pane();
        p.down = Some(place);
        p.core.press();
        if p.core.pressed.is_none() && manual {
            self.dragging = Some((global, false));
        }
        self.refresh();
    }

    fn click(&mut self) {
        let p = self.pane();
        if p.down.take().is_none() {
            return;
        }
        if let Some((_, true)) = self.dragging.take() {
            self.pane().core.pressed = None;
            self.each(Self::load_backdrop);
            return self.save();
        }
        let clicked = self.pane().core.release();
        self.refresh();
        // Behind a message, nothing happens until it was read.
        let Some(action) = clicked.filter(|_| self.dialog.is_none()) else {
            return;
        };
        let style = self.state.look.style;
        let effect = self.state.act(action, now());
        if let Action::Feature(_) = action {
            self.switch_features();
        }
        if let Action::Show(Page::Settings) | Action::Tab(_) = action {
            self.find_connections();
        }
        if let Action::Screen(_) = action {
            self.keep_screens();
            self.settle();
        }
        if style != self.state.look.style || matches!(action, Action::Choose(..)) {
            self.each(|app| {
                if app.state.look.style != style {
                    app.state.backdrop = None;
                }
                app.pane().glazed = None;
                app.load_backdrop();
            });
        }
        self.after(effect);
    }

    fn set_hovered(&mut self, hovered: bool) {
        self.state.hovered = hovered;
        let p = self.pane();
        (p.opens, p.closes) = (None, None);
        if !hovered {
            p.core.point(None);
            p.core.pressed = None;
        } else {
            self.state.utc_offset_minutes = utc_offset_minutes();
        }
        self.update();
    }

    fn dropped(&mut self, paths: Vec<String>) {
        self.state.dragging = false;
        if !paths.is_empty() {
            self.state.add_files(paths);
            self.set_hovered(true);
            self.pane().closes = Some(Instant::now() + AFTER_DROP);
            self.save();
        }
        self.update();
    }

    fn typed(&mut self, key: Key) {
        if !self.state.notes.writing {
            return;
        }
        self.typed = Some(Instant::now());
        let mut effect = None;
        match key {
            Key::Text(text) => self.state.write(&text),
            Key::Edit(edit) => self.state.edit(edit),
            Key::Enter { shift: true } if self.state.notes.plain => self.state.write("\n"),
            Key::Enter { .. } => effect = self.state.keep_note(),
            Key::Escape => self.state.notes.cancel(),
            Key::Paste => self.display.paste(),
        }
        self.after(effect);
    }

    /// The person clicked somewhere else. What they wrote is kept.
    fn stop_writing(&mut self) {
        if self.state.notes.writing {
            let effect = self.state.stop_writing();
            self.after(effect);
        }
    }

    /// Takes the keyboard when somebody begins to write, and gives it back afterwards.
    fn move_keyboard(&mut self) {
        let writes = self.state.notes.writing;
        if !writes {
            self.typed = None;
        } else if self.typed.is_none() || self.panes.iter().any(|p| p.over) {
            self.typed = Some(Instant::now());
        }
        let id = self.panes.get(self.at).map(|p| p.id);
        self.display.keyboard(id.filter(|_| writes));
    }

    fn clipboard(&mut self, text: String, asked: bool) {
        let link = calendar::clean_link(&text);
        if asked && std::mem::take(&mut self.linking) {
            return self.use_calendar(link);
        }
        if asked {
            if self.state.notes.writing {
                self.state.write(&text);
                self.update();
            }
            return;
        }
        let known = link.is_some_and(|link| self.state.calendars.iter().any(|c| c.link == link));
        if self.state.features.on(Feature::Clipboard) && !known {
            self.state.add_clip(text);
            self.update();
        }
    }

    // What the features need.

    fn switch_features(&mut self) {
        let on = self.state.features;
        let before = std::mem::replace(&mut self.running, on);
        // Some(true) for one to start, Some(false) for one to stop.
        let change = |f| (on.on(f) != before.on(f)).then_some(on.on(f));

        match change(Feature::Music) {
            Some(true) => {
                self.session = Bus::session().ok();
                self.music = self.session.as_mut().map(Music::start);
            }
            Some(false) => (self.session, self.music) = (None, None),
            None => {}
        }
        match change(Feature::Devices) {
            Some(true) => {
                self.system = Bus::system().ok();
                self.devices = self.system.as_mut().map(Devices::start);
            }
            Some(false) => (self.system, self.devices) = (None, None),
            None => {}
        }
        if let Some(on) = change(Feature::Clipboard) {
            self.display.watch_clipboard(on);
        }
        match change(Feature::Levels) {
            Some(true) => {
                self.brightness = Brightness::find().map(|b| {
                    let now = b.percent();
                    (b, now)
                });
            }
            Some(false) => self.brightness = None,
            None => {}
        }
        let wanted = sound::Wanted {
            volume: on.on(Feature::Levels),
            microphone: on.on(Feature::Privacy),
        };
        if self.sound.as_ref().map_or(sound::Wanted::default(), |s| s.1) != wanted {
            self.microphone = None;
            // The old one ends first.
            self.sound = None;
            if wanted != Default::default() {
                self.sound = Sound::start(&self.notify, wanted).map(|s| (s, wanted));
            }
        }
        match change(Feature::Privacy) {
            Some(true) => {
                self.cameras = Cameras::watch();
                self.look_at_sensors();
            }
            Some(false) => (self.cameras, self.camera) = (None, None),
            None => {}
        }
        match change(Feature::Meetings) {
            Some(true) if !self.state.calendars.is_empty() => self.calendars_due = Some(Instant::now()),
            Some(false) => self.calendars_due = None,
            _ => {}
        }
        match change(Feature::Notifications) {
            Some(true) => {
                self.notices = Notices::start().ok();
                // Somebody who turns this on should know if it cannot work.
                if self.notices.is_none() && before != Features::NONE {
                    self.tell("Jazeera Notch could not listen for notifications on this desktop.");
                }
            }
            Some(false) => self.notices = None,
            None => {}
        }
        if !on.on(Feature::Shelf) {
            self.pictured = (Vec::new(), 0.0);
        }
    }

    fn look_at_sensors(&mut self) {
        if self.state.features.on(Feature::Privacy) {
            let camera = self.cameras.as_ref().and_then(|_| camera_user());
            self.state.set_sensors([self.microphone.clone(), camera], now());
            self.update();
        }
    }

    fn read_brightness(&mut self) {
        let Some((brightness, before)) = &mut self.brightness else {
            return;
        };
        let percent = brightness.percent();
        if std::mem::replace(before, percent) != percent
            && let Some(percent) = percent
        {
            self.state.set_level(Level::Brightness(percent), now());
            self.update();
        }
    }

    fn read_session(&mut self) {
        let Some(bus) = &mut self.session else { return };
        let Ok(messages) = bus.read() else {
            (self.session, self.music) = (None, None);
            return;
        };
        let Some(music) = &mut self.music else { return };
        let mut changed = false;
        for message in &messages {
            changed |= music.take(bus, message);
        }
        if !changed {
            return;
        }
        let (track, art) = music.track();
        let art = art.to_string();
        self.state.track = track;
        if art != self.art {
            // The old cover stays until the new one is there.
            if art.is_empty() {
                self.state.set_art(None);
            } else {
                files::load_art(&self.notify, art.clone());
            }
            self.art = art;
        }
        self.update();
    }

    fn read_system(&mut self) {
        let Some(bus) = &mut self.system else { return };
        let Ok(messages) = bus.read() else {
            (self.system, self.devices) = (None, None);
            return;
        };
        let Some(devices) = &mut self.devices else { return };
        let mut news = Vec::new();
        for message in &messages {
            news.extend(devices.take(bus, message));
        }
        self.device_news(news);
    }

    fn device_news(&mut self, all: Vec<devices::News>) {
        use devices::News;
        if all.is_empty() {
            return;
        }
        for news in all {
            match news {
                News::Power(power) => self.state.set_power(power, now()),
                News::Connected(name, battery) => self.state.device_connected(&name, battery, now()),
                News::Disconnected(name) => self.state.device_disconnected(&name, now()),
                News::Low(name, battery) => self.state.device_low(&name, battery, now()),
            }
        }
        self.update();
    }

    fn read_notices(&mut self) {
        let Some(notices) = &mut self.notices else { return };
        let Ok(messages) = notices.bus.read() else {
            self.notices = None;
            return;
        };
        let scale = self.panes.iter().map(|p| p.core.scale).fold(1.0, f32::max);
        let side = (36.0 * scale).round() as u32;
        for (heard, icon) in messages.iter().filter_map(notices::read) {
            files::load_notice(&self.notify, heard, icon, side.min(notices::ICON));
        }
    }

    fn read_hooks(&mut self) {
        let news = self.hooks.as_mut().map(claude::Hooks::read).unwrap_or_default();
        for news in news {
            match news {
                claude::News::Gone(hook) => self.state.hook_gone(hook),
                claude::News::Event(event, id) => {
                    let shown = self.state.features.on(Feature::Assistants);
                    let stays = event.reply != 0;
                    if shown {
                        let front = || Sessions::connect().and_then(|s| s.front()).map(u64::from);
                        let in_view = event.window != 0 && front() == Some(event.window);
                        self.state.claude(event, now(), in_view);
                    }
                    if let Some(hooks) = &mut self.hooks {
                        hooks.taken(id, shown, stays);
                    }
                }
            }
        }
        self.update();
    }

    fn event(&mut self, event: Event) {
        // Something that was still on its way when its feature went off.
        let needs = match &event {
            Event::Art(..) => Some(Feature::Music),
            Event::Meetings { .. } => Some(Feature::Meetings),
            Event::Thumb { .. } => Some(Feature::Shelf),
            Event::Heard(_) => Some(Feature::Notifications),
            Event::Volume(..) => Some(Feature::Levels),
            Event::Microphone(_) => Some(Feature::Privacy),
            _ => None,
        };
        if needs.is_some_and(|f| !self.state.features.on(f)) {
            return;
        }
        match event {
            Event::Art(address, image) => {
                if address == self.art {
                    self.state.set_art(image);
                }
            }
            Event::Thumb { path, image } => {
                if image.w > 0 {
                    self.state.set_thumb(path, image);
                }
            }
            Event::Backdrop(screen, image) => {
                let Some(i) = self.panes.iter().position(|p| p.screen.name == screen) else {
                    return;
                };
                let before = self.at;
                self.turn_to(i);
                self.pane().glazing = false;
                // The person may have chosen something else meanwhile.
                if let Some(image) = image.filter(|_| self.state.look.style.is_glass()) {
                    self.set_backdrop(image);
                }
                return self.turn_to(before);
            }
            Event::Picture(image) => {
                if let Some(image) = image.filter(|_| self.state.look.style == Style::Picture) {
                    let image = Rc::new(image);
                    self.each(|app| {
                        app.state.backdrop = Some(image.clone());
                        app.pane().core.dirty = true;
                    });
                }
            }
            Event::Chosen(_, Err(reason)) => self.tell(&reason),
            Event::Chosen(_, Ok(None)) => {}
            Event::Chosen(For::Picture, Ok(Some(path))) => {
                self.picture = Some(path);
                self.state.has_picture = true;
                self.each(|app| {
                    app.state.backdrop = None;
                    app.load_backdrop();
                });
                self.save();
            }
            Event::Chosen(For::Profile, Ok(Some(path))) => self.add_profile(&path),
            Event::Heard(heard) => {
                let new = self.state.meet(&heard.app, &heard.name);
                self.state
                    .notify(&heard.app, &heard.title, &heard.text, heard.icon, now());
                if new {
                    self.save();
                }
            }
            Event::Volume(percent, muted, first) => {
                if !first {
                    self.state.set_level(Level::Volume(percent, muted), now());
                }
            }
            Event::Microphone(user) => {
                self.microphone = user;
                return self.look_at_sensors();
            }
            Event::Clipboard(text, asked) => return self.clipboard(text, asked),
            Event::Dropped(id, paths) => {
                if self.turn_to_window(id) {
                    self.dropped(paths);
                }
            }
            Event::Meetings {
                result: Ok(all),
                asked,
            } => self.take_calendars(all, asked),
            Event::Meetings {
                result: Err(reason),
                asked: Some(id),
            } => self.take_calendars(vec![(id, Err(reason))], Some(id)),
            Event::Meetings { .. } => {}
            Event::Update {
                result: Ok(Some(offer)),
                asked,
            } => {
                if !asked && !self.updating {
                    self.state.update_ready(&offer.version, now());
                }
                self.offer = Some(offer);
                if asked {
                    self.offer_update();
                }
            }
            Event::Update { result, asked: true } => self.tell(&match result {
                Ok(_) => format!("You have the newest version, {}.", update::CURRENT),
                Err(reason) => format!("Could not look for updates: {reason}"),
            }),
            // Tomorrow's check will do.
            Event::Update { .. } => {}
            Event::Installed(Ok(())) => self.end = Some(End::Restart),
            Event::Installed(Err(reason)) => {
                self.updating = false;
                self.tell(&format!(
                    "The update could not be installed: {reason}\n\nYou still have version {}.",
                    update::CURRENT
                ));
            }
        }
        self.update();
    }

    // What a click or a key leads to.

    fn after(&mut self, effect: Option<Effect>) {
        let mut then = None;
        match effect {
            None => {}
            // Before `update` lets go of it.
            Some(Effect::Answer { hook, answer, window }) => {
                let sent = self.hooks.as_mut().is_some_and(|h| h.answer(hook, &answer));
                if !sent {
                    raise(window);
                    self.tell("Your answer did not arrive. Please answer in the session's own window.");
                }
            }
            other => then = other,
        }
        self.update();
        if let Some(effect) = then {
            self.do_effect(effect);
        }
    }

    fn do_effect(&mut self, effect: Effect) {
        match effect {
            Effect::Previous => self.control("Previous"),
            Effect::PlayPause => self.control("PlayPause"),
            Effect::Next => self.control("Next"),
            Effect::ShowWindow(window) => raise(window),
            Effect::OpenUrl(target) => match target.strip_prefix(APP) {
                Some(app) => open_app(app),
                None => self.open(&target),
            },
            Effect::OpenFile(path) => {
                if Path::new(&path).exists() {
                    self.open(&path);
                } else {
                    self.tell(&format!("This file is no longer there:\n{path}"));
                }
            }
            Effect::Copy(text) => self.display.copy(&text),
            Effect::Save => self.save(),
            Effect::PickPicture => {
                self.save();
                portal::choose(&self.notify, For::Picture);
            }
            Effect::FindProfile => portal::choose(&self.notify, For::Profile),
            Effect::Update => self.offer_update(),
            Effect::CheckUpdate => update::look(&self.notify, true),
            Effect::Connect(agent, file) => {
                let file = Path::new(&file);
                self.connect(agent, file, !claude::connected(file));
            }
            Effect::ForgetProfile(agent, file) => {
                if self.connect(agent, Path::new(&file), false) {
                    self.profiles.retain(|p| *p != file);
                    self.find_connections();
                    self.update();
                    self.save();
                }
            }
            Effect::Startup => {
                let result = startup::set(!self.state.links.startup);
                self.state.links.startup = startup::on();
                self.update();
                if let Err(reason) = result {
                    self.tell(&format!("This could not be changed.\n\n{reason}"));
                }
            }
            Effect::AddCalendar => self.ask_for_link(),
            Effect::ForgetCalendar(id) => {
                if let Some(name) = self.state.calendar(id).map(|c| c.name.clone()) {
                    let question = format!("Remove \"{name}\" from the island?");
                    self.ask(question, "Remove", Then::RemoveCalendar(id));
                }
            }
            // Done already.
            Effect::Answer { .. } => {}
        }
    }

    fn control(&mut self, member: &str) {
        if let (Some(music), Some(bus)) = (&self.music, &mut self.session) {
            music.control(bus, member);
        }
    }

    fn open(&mut self, target: &str) {
        if !start("xdg-open", &[target]) {
            self.tell("Your desktop has no xdg-open, which opens files and links.");
        }
    }

    fn save(&mut self) {
        let settings = Settings {
            shelf: self.state.shelf.clone(),
            calendars: self.state.calendars.clone(),
            look: self.state.look,
            picture: self.picture.clone(),
            screens: self.chosen.clone(),
            profiles: self.profiles.clone(),
            features: self.state.features,
            notes: self.state.notes.all.clone(),
            apps: self.state.apps.clone(),
        };
        if let Err(e) = settings.save() {
            self.tell(&format!("The settings could not be saved.\n\n{e}"));
        }
    }

    // Assistants and calendars.

    /// Looks up which assistants are connected and whether the island starts by
    /// itself, for the settings to show.
    fn find_connections(&mut self) {
        self.state.links.startup = startup::on();
        self.state.links.profiles = claude::profiles(&self.profiles);
    }

    fn left_alone(&mut self, file: &Path, reason: &str) {
        self.tell(&format!(
            "This file was left as it was:\n\n{}\n\n{reason}",
            file.display()
        ));
    }

    /// Connects or disconnects a profile. The settings show the result, so there is
    /// only something to say if it did not work.
    fn connect(&mut self, agent: Agent, file: &Path, add: bool) -> bool {
        let result = claude::change(file, agent, add);
        self.find_connections();
        self.update();
        if let Err(reason) = &result {
            self.left_alone(file, reason);
        }
        result.is_ok()
    }

    fn add_profile(&mut self, path: &str) {
        let Some((agent, file)) = claude::hooks_file(Path::new(path)) else {
            return self.tell("Choose Claude Code's settings.json, or Codex's config.toml or hooks.json.");
        };
        let name = file.to_string_lossy().into_owned();
        if !self.profiles.contains(&name) {
            self.profiles.push(name.clone());
        }
        // It was chosen to be connected.
        if self.connect(agent, &file, true) {
            let is_it = |p: &&Profile| p.file == name;
            if let Some(profile) = self.state.links.profiles.iter().find(is_it) {
                let profile = profile.name.clone();
                self.state.connected(agent, &profile, now());
            }
        }
        self.save();
    }

    /// Gets the link that the person has copied.
    fn ask_for_link(&mut self) {
        self.linking = true;
        self.display.paste();
        // An empty clipboard gives no answer.
        let notify = self.notify.clone();
        let late = move || {
            std::thread::sleep(ms(600));
            Event::Clipboard(String::new(), true)
        };
        notify.later(late);
    }

    fn use_calendar(&mut self, link: Option<String>) {
        let Some(link) = link else {
            return self.tell(
                "Copy your calendar's private iCal link first, then come back and add it here.\n\n\
                 Google Calendar: Settings, your calendar, \"Secret address in iCal format\".\n\
                 Outlook: Settings, Shared calendars, Publish a calendar, the ICS link.\n\
                 iCloud: share the calendar as a public calendar, then copy its link.",
            );
        };
        // The link is a secret, so it does not belong in the history.
        self.state
            .clips
            .retain(|c| calendar::clean_link(c).as_ref() != Some(&link));
        let id = match self.state.add_calendar(link, now()) {
            Ok(id) => id,
            Err(reason) => return self.tell(&reason),
        };
        // Somebody who adds a calendar wants to see it.
        if !self.state.features.on(Feature::Meetings) {
            self.state.features.toggle(Feature::Meetings);
            self.running.toggle(Feature::Meetings);
        }
        self.calendars_due = Some(Instant::now() + CALENDARS);
        // The download reads the link from the settings.
        self.save();
        calendar::refresh(&self.notify, Some(id));
        self.update();
    }

    fn forget_calendar(&mut self, id: u64) {
        self.state.forget_calendar(id);
        if self.state.calendars.is_empty() {
            self.calendars_due = None;
        }
        self.update();
        self.save();
    }

    /// Takes what was downloaded. `asked` is a calendar that was just added.
    fn take_calendars(&mut self, all: Vec<Fetched>, asked: Option<u64>) {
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
                    self.forget_calendar(id);
                    self.tell(&format!(
                        "The calendar could not be read: {reason}\n\nThe link was not kept."
                    ));
                }
                // Without a network the last known events are still the best guess.
                Err(_) => self.state.feed_failed(id),
            }
        }
        if renamed {
            self.save();
        }
    }

    // Menu, messages and questions.

    fn tell(&mut self, text: &str) {
        self.dialogs.push_back(Kind::Message(text.into()));
    }

    fn ask(&mut self, text: String, yes: &'static str, then: Then) {
        self.dialogs.push_back(Kind::Question(text, yes, then));
    }

    fn offer_update(&mut self) {
        let Some(offer) = self.offer.as_ref().filter(|_| !self.updating) else {
            return;
        };
        let question = format!(
            "Install version {}?\n\n{}\n\nJazeera Notch restarts by itself. Your shelf, calendars and \
             connections stay. Clipboard history and a running focus timer start over.",
            offer.version, offer.notes
        );
        self.ask(question, "Install", Then::Install);
    }

    fn menu(&mut self) {
        let update = match &self.offer {
            _ if self.updating => ("Updating…".into(), Then::Nothing),
            Some(offer) => (format!("Update to {}…", offer.version), Then::OfferUpdate),
            None => (
                format!("Check for updates (this is {})", update::CURRENT),
                Then::LookForUpdate,
            ),
        };
        let rows = vec![
            ("Add the calendar link I copied".into(), Then::UseCalendar),
            ("Clear clipboard history".into(), Then::ClearClips),
            update,
            ("Quit Jazeera Notch".into(), Then::Quit),
        ];
        if self.dialog.is_none() && self.dialogs.is_empty() {
            self.dialogs.push_back(Kind::Menu(rows));
        }
    }

    /// Opens the next one that waits, if none is open.
    fn next_dialog(&mut self) {
        if self.dialog.is_some() || self.dialogs.is_empty() || self.panes.is_empty() {
            return;
        }
        let Some(kind) = self.dialogs.pop_front() else {
            return;
        };
        let p = &self.panes[self.at];
        let (screen, unit) = (p.screen.clone(), p.screen.unit);
        let at = if let Kind::Menu(_) = kind {
            let (_, global) = self.pointer;
            // Just under the pointer.
            (global.0 - 10.0 * unit, global.1 - 4.0 * unit)
        } else {
            let place = self.place();
            let below = self.state.look.top() + size(p.core.shape).1 + 10.0;
            (place.middle, place.top + below * unit)
        };
        self.dialog = Dialog::open(self.display.as_mut(), &screen, kind, at);
        match &mut self.dialog {
            Some(dialog) => {
                dialog.closes = dialog.is_menu().then(|| Instant::now() + MENU_DELAY * 3);
                dialog.paint(self.display.as_mut());
            }
            None => say("a message could not be shown."),
        }
    }

    fn dialog_input(&mut self, input: Input) {
        let Some(dialog) = &mut self.dialog else { return };
        let mut again = false;
        match input {
            Input::Move { at, .. } => {
                dialog.closes = None;
                again = dialog.point(Some(at));
            }
            Input::Leave(_) => {
                dialog.closes = dialog.is_menu().then(|| Instant::now() + MENU_DELAY);
                again = dialog.point(None);
            }
            Input::Down(_) => dialog.press(),
            Input::Up(_) => {
                if let Some(then) = dialog.release() {
                    self.close_dialog();
                    self.agreed(then);
                }
                return;
            }
            Input::Ready(_) => again = dialog.stale,
            _ => {}
        }
        if again {
            dialog.paint(self.display.as_mut());
        }
    }

    fn close_dialog(&mut self) {
        if let Some(dialog) = self.dialog.take() {
            self.display.close(dialog.id);
        }
    }

    fn agreed(&mut self, then: Then) {
        match then {
            Then::Nothing => {}
            Then::UseCalendar => self.ask_for_link(),
            Then::ClearClips => {
                self.state.clear_clips();
                self.update();
            }
            Then::LookForUpdate => update::look(&self.notify, true),
            Then::OfferUpdate => self.offer_update(),
            Then::Install => {
                if !std::mem::replace(&mut self.updating, true) {
                    update::fetch(&self.notify);
                    self.update();
                }
            }
            Then::RemoveCalendar(id) => self.forget_calendar(id),
            Then::Quit => self.end = Some(End::Quit),
        }
    }
}

/// Brings up the window that a session runs in.
fn raise(window: u64) {
    if window != 0
        && let Some(sessions) = Sessions::connect()
    {
        sessions.raise(window as u32);
    }
}
