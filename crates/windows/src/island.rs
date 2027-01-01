//! The island's window: input, timers, animation and the right-click menu.

use crate::clock::{now, utc_offset_minutes};
use crate::screens::{self, Screen};
use crate::settings::{self, Settings};
use crate::surface::Surface;
use crate::system::{self, Notify, Request, UiEvent, WM_UI_EVENT};
use crate::text::Gdi;
use crate::update::{self, Offer};
use crate::{claude, clipboard, discord, drag, glass, levels, notices, privacy, startup, thumbs};
use island_core::call::is_call_app;
use island_core::canvas::{Image, Rect};
use island_core::claude::{Agent, Event};
use island_core::discord::Room;
use island_core::feature::{Feature, Features};
use island_core::look::{Choice, Style};
use island_core::motion::{Feel, Spring};
use island_core::notes::Edit;
use island_core::state::{Action, Effect, KEYS, Level, Page, Profile, Shape, State, Updates};
use island_core::view::{
    ArtSpot, BACKDROP, Frame, Lines, THUMB, Transition, draw, has_wave, lay_out, margin, reach, size,
    slipped, tab_bar, targets, wave_spot,
};
use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, OleInitialize, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
    SYSTEM_POWER_STATUS, UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, HSTRING, PCWSTR, Result, w};

pub const CLASS: PCWSTR = w!("NotchIslandWindow");
const TITLE: PCWSTR = w!("Jazeera Notch");

const WM_APPBAR: u32 = WM_APP + 2;
/// The window's screen is no longer chosen.
const WM_RETIRE: u32 = WM_APP + 3;
/// The window may have lost the keyboard.
const WM_UNFOCUSED: u32 = WM_APP + 6;

const TIMER_ANIMATE: usize = 1;
const TIMER_HOVER: usize = 2;
const TIMER_CHANGE: usize = 3;
const TIMER_CLIPBOARD: usize = 5;
const TIMER_WAVE: usize = 6;
const TIMER_UPDATE: usize = 7;
const TIMER_GLASS: usize = 8;
const TIMER_HOOKS: usize = 9;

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
/// The wave needs far fewer frames than a movement does.
const WAVE_MS: u32 = 42;
/// Drives animation while a menu or drag runs its own message loop.
const FALLBACK_MS: u32 = 15;
/// Passing over the island on the way to a window's title bar must not open it.
const HOVER_DELAY_MS: u32 = 130;
const HOVER_CHECK_MS: u32 = 120;
/// Discord's name among the call programs, and how many pictures are fetched for a call.
const DISCORD: &str = "Discord";
const FACES: usize = 24;
/// How often glass follows what is behind it, while there is any on show.
const GLASS_MS: u32 = 1000;
/// How soon a question leaves the island after it was answered elsewhere.
const HOOKS_MS: u32 = 700;
/// Large enough for the longest side of a backdrop at 200% scaling.
const PICTURE_SIDE: u32 = 1020;
const UPDATE_MS: u32 = 24 * 60 * 60 * 1000;

/// The keys for the volume, which follow the ones that answer.
const VOLUME_KEYS: [(VIRTUAL_KEY, levels::Turn); 3] = [
    (VK_VOLUME_MUTE, levels::Turn::Mute),
    (VK_VOLUME_DOWN, levels::Turn::Down),
    (VK_VOLUME_UP, levels::Turn::Up),
];

const MENU_CLEAR: usize = 4;
const MENU_QUIT: usize = 5;
const MENU_UPDATE: usize = 6;

/// Everything that moves. Values are logical units, or 0 to 1.
struct Motion {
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
    last: Instant,
}

impl Motion {
    fn moving(&self) -> bool {
        let still = self.tab.settled(0.005) && self.glow.settled(0.01) && self.sink.settled(0.01);
        !still || self.reshaping()
    }

    /// The outline or the whole content is changing, not only a highlight.
    fn reshaping(&self) -> bool {
        let still = self.width.settled(0.05) && self.height.settled(0.05) && self.travel.settled(0.002);
        !still || self.transition.is_some()
    }

    /// Moves on to the present.
    fn step(&mut self) {
        // After a pause, continue rather than jump.
        let dt = self.last.elapsed().as_secs_f32().min(0.034);
        self.last = Instant::now();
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
        if !self.moving() {
            self.finish();
        }
    }

    fn finish(&mut self) {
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
}

/// The island on one screen: its window and how that looks right now.
struct Pane {
    hwnd: HWND,
    /// The number of its screen.
    screen: usize,
    /// The pointer is on this one.
    hovered: bool,
    /// Files are being dragged over this one.
    filing: bool,
    backdrop: Option<Rc<Image>>,
    lines: Lines<Gdi>,
    surface: Option<Surface>,
    shape: Shape,
    motion: Motion,
    /// Frames are being drawn one after the other.
    running: bool,
    /// More changed than the part a highlight touches.
    dirty: bool,
    /// Where the cover was drawn last.
    art: Option<ArtSpot>,
    scale: f32,
    pointer: Option<Action>,
    /// What the left button went down on, and where.
    pressed: Option<(Action, POINT)>,
    /// The part that is drawn sinking in or coming back up.
    sinking: Option<Action>,
    hover_pending: bool,
    /// Where the open page was when the pointer was last on it.
    ground: Option<Rect>,
    fullscreen: bool,
    /// The screen is being copied for the glass.
    glazing: bool,
}

impl Pane {
    fn new(hwnd: HWND, screen: usize) -> Self {
        Self {
            hwnd,
            screen,
            hovered: false,
            filing: false,
            backdrop: None,
            lines: Lines::new(Gdi),
            surface: None,
            shape: Shape::Rest,
            motion: Motion {
                width: Spring::at(size(Shape::Rest).0),
                height: Spring::at(size(Shape::Rest).1),
                travel: Spring::at(1.0),
                tab: Spring::at(0.0),
                glow: Spring::at(0.0),
                sink: Spring::at(0.0),
                feel: CLOSING,
                transition: None,
                room: (0.0, 0.0, 0.0),
                last: Instant::now(),
            },
            running: false,
            dirty: true,
            art: None,
            scale: 1.0,
            pointer: None,
            pressed: None,
            sinking: None,
            hover_pending: false,
            ground: None,
            fullscreen: false,
            glazing: false,
        }
    }
}

struct Island {
    /// The first window. It gets every event that is not about one screen, and
    /// lives as long as the program.
    root: HWND,
    /// What is on show everywhere. Its parts that differ from screen to screen are
    /// those of `pane`.
    state: State,
    /// The one being worked on.
    pane: Pane,
    /// Those on other screens.
    others: Vec<Pane>,
    /// Settings files of assistants that the person pointed to.
    profiles: Vec<String>,
    system: Option<Sender<Request>>,
    following: system::Wanted,
    /// The features that are at work.
    running: Features,
    /// The keys asked of Windows, one bit for each, and those it gave us.
    keys: (u16, u16),
    /// What Windows tells us about the battery and the brightness.
    power: Vec<HPOWERNOTIFY>,
    dimmer: Vec<HPOWERNOTIFY>,
    brightness: Option<u8>,
    privacy: Option<privacy::Watch>,
    /// The conversation with Discord during a call there, and what it says.
    discord: Option<discord::Line>,
    room: Option<Room>,
    /// Whose pictures were asked for, and those that have come.
    faces: Vec<String>,
    pictures_of_people: Vec<(String, Rc<Image>)>,
    /// The microphone was silenced from here.
    silenced: bool,
    notices: Option<notices::Watch>,
    /// The notifications are being read, and whether another one came meanwhile.
    listening: Option<bool>,
    /// Those that were on the island, by their number.
    heard: Vec<u32>,
    /// The first half of a letter that arrives in two parts.
    half: Option<u16>,
    /// The person has not turned animation off in Windows.
    animate: bool,
    /// A menu, message or drag of our own is open, so the pointer may wander.
    busy: bool,
    /// Which clipboard history and which notifications are in their files.
    kept: (u64, u64),
    /// The page in the settings file.
    left_on: Page,
    clipboard_tries: u32,
    /// Shelf files whose picture was asked for, and for which scale. Not every file
    /// has one.
    pictured: (Vec<String>, f32),
    picture: Option<String>,
    /// From left to right, never empty.
    screens: Vec<Screen>,
    /// The names of the chosen ones. They may not be connected right now.
    chosen: Vec<String>,
    /// The person holds the island itself: where that began, and whether it has moved.
    dragging: Option<(POINT, bool)>,
    /// A newer version that was found.
    offer: Option<Offer>,
    /// A new version is being downloaded.
    updating: bool,
    /// The window is closing to make way for the new version.
    restart: bool,
    /// The hooks that wait for an answer.
    hooks: Vec<u64>,
}

/// Work that runs its own message loop or calls into other programs, and so must
/// wait until the island is no longer borrowed.
enum Later {
    Do(Effect),
    DragOut(String),
    Menu,
    Message(String),
    AppBar(bool),
    /// Offer the newer version that was found.
    Offer,
    Restart,
}

thread_local! {
    static ISLAND: RefCell<Option<Island>> = const { RefCell::new(None) };
    /// The first window's handle, also while the island is in use.
    static ROOT: Cell<isize> = const { Cell::new(0) };
}

fn root() -> HWND {
    HWND(ROOT.get() as *mut _)
}

/// Runs `f` on the island. Returns `None` if it does not exist or is in use.
fn with<T>(f: impl FnOnce(&mut Island) -> T) -> Option<T> {
    ISLAND.with(|i| i.try_borrow_mut().ok()?.as_mut().map(f))
}

/// The same for what happens to one window.
fn at<T>(hwnd: HWND, f: impl FnOnce(&mut Island) -> T) -> Option<T> {
    with(|i| i.turn_to(hwnd).then(|| f(i))).flatten()
}

pub fn find_island() -> Option<HWND> {
    // SAFETY: plain call.
    unsafe { FindWindowW(CLASS, None).ok() }
}

/// `updated` is true when the previous version started this one.
pub fn run(updated: bool) {
    if find_island().is_some() {
        return;
    }
    if let Err(e) = start(updated) {
        message(
            None,
            &format!("Jazeera Notch could not start.\n\n{}", e.message()),
        );
    }
    if with(|i| i.restart) == Some(true) {
        let start = |program| {
            std::process::Command::new(program)
                .arg(update::UPDATED_ARG)
                .spawn()
        };
        if std::env::current_exe().and_then(start).is_err() {
            message(
                None,
                "The new version is installed. Start Jazeera Notch again to use it.",
            );
        }
    }
}

fn start(updated: bool) -> Result<()> {
    // SAFETY: the usual setup of a window and its message loop, on one thread.
    unsafe {
        OleInitialize(None)?;
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // The number it has in build.rs.
            hIcon: LoadIconW(Some(instance), PCWSTR(1 as _))?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let hwnd = make_window()?;
        ROOT.set(hwnd.0 as isize);

        let settings = Settings::load();
        let notify = Notify::new(hwnd);
        let mut state = State::default();
        state.utc_offset_minutes = utc_offset_minutes();
        state.shelf = settings.shelf;
        state.look = settings.look;
        state.has_picture = settings.picture.is_some();
        state.features = settings.features;
        state.notes.all = settings.notes;
        state.notes.plain = settings.plain;
        if state.look.reopens() {
            state.page = settings.page;
        }
        if state.look.keeps_clips() {
            state.clips = settings::load_clips();
        }
        if state.look.yes(Choice::Notices) {
            settings::load_notices(&mut state);
        }
        state.clear_features();
        let kept = (fingerprint(&state.clips), fingerprint(&state.notices));
        state.apps = settings.apps;
        let island = Island {
            root: hwnd,
            state,
            pane: Pane::new(hwnd, 0),
            others: Vec::new(),
            system: None,
            following: Default::default(),
            running: Features::NONE,
            keys: (0, 0),
            power: Vec::new(),
            dimmer: Vec::new(),
            brightness: None,
            privacy: None,
            discord: None,
            room: None,
            faces: Vec::new(),
            pictures_of_people: Vec::new(),
            silenced: false,
            notices: None,
            listening: None,
            heard: Vec::new(),
            half: None,
            animate: animations_on(),
            screens: screens::all(),
            chosen: settings.screens,
            profiles: settings.profiles,
            dragging: None,
            busy: false,
            clipboard_tries: 0,
            kept,
            left_on: settings.page,
            pictured: (Vec::new(), 0.0),
            picture: settings.picture,
            offer: None,
            updating: false,
            restart: false,
            hooks: Vec::new(),
        };
        ISLAND.set(Some(island));

        app_bar(hwnd, true);
        with(|i| {
            i.find_screens();
            i.switch_features();
            if updated {
                i.state.updated(update::CURRENT, now());
            }
            i.update();
        });
        with(|i| claude::refresh(&i.profiles));
        startup::follow();
        update::look(notify, false);
        SetTimer(Some(hwnd), TIMER_UPDATE, UPDATE_MS, None);

        let mut msg = MSG::default();
        loop {
            // Input first, then one frame, in step with the screen.
            if with(|i| i.panes().any(|p| p.running)) == Some(true) {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        return Ok(());
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                // Returns when the screen has shown the previous frame.
                if DwmFlush().is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
                with(|i| {
                    i.each(|i| {
                        if i.pane.running {
                            i.next_frame();
                        }
                    })
                });
            } else if GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                break;
            }
        }
    }
    Ok(())
}

/// A window for one more screen.
fn make_window() -> Result<HWND> {
    let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    // SAFETY: plain calls. The class is registered first.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let hwnd = CreateWindowExW(
            style,
            CLASS,
            TITLE,
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )?;
        RegisterDragDrop(hwnd, &IDropTarget::from(drag::Target(hwnd.0 as isize)))?;
        Ok(hwnd)
    }
}

/// Registers as an app bar without reserving space. That is how Windows tells a
/// window that another one has gone full screen.
fn app_bar(hwnd: HWND, add: bool) {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: WM_APPBAR,
        ..Default::default()
    };
    // SAFETY: `data` is a valid local.
    unsafe { SHAppBarMessage(if add { ABM_NEW } else { ABM_REMOVE }, &mut data) };
}

fn animations_on() -> bool {
    let mut on = BOOL(1);
    let out = Some((&raw mut on).cast());
    // SAFETY: fills in a local of the size this setting has.
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, out, Default::default());
    }
    on.as_bool()
}

fn message(hwnd: Option<HWND>, text: &str) {
    // SAFETY: the strings live until the call returns.
    unsafe {
        MessageBoxW(
            hwnd,
            &HSTRING::from(text),
            TITLE,
            MB_OK | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
}

fn confirm(hwnd: HWND, text: &str) -> bool {
    let style = MB_OKCANCEL | MB_SETFOREGROUND | MB_TOPMOST;
    // SAFETY: as in `message`.
    unsafe { MessageBoxW(Some(hwnd), &HSTRING::from(text), TITLE, style) == IDOK }
}

impl Island {
    fn panes(&self) -> impl Iterator<Item = &Pane> {
        std::iter::once(&self.pane).chain(&self.others)
    }

    /// Takes up the pane of this window. Returns whether there is one.
    fn turn_to(&mut self, hwnd: HWND) -> bool {
        if self.pane.hwnd == hwnd {
            return true;
        }
        let Some(n) = self.others.iter().position(|p| p.hwnd == hwnd) else {
            return false;
        };
        self.pane.hovered = self.state.hovered;
        self.pane.filing = self.state.dragging;
        self.pane.backdrop = self.state.backdrop.take();
        std::mem::swap(&mut self.pane, &mut self.others[n]);
        self.state.hovered = self.pane.hovered;
        self.state.dragging = self.pane.filing;
        self.state.backdrop = self.pane.backdrop.take();
        true
    }

    /// Does something for every pane and returns to the one it was working on.
    fn each(&mut self, mut f: impl FnMut(&mut Self)) {
        let first = self.pane.hwnd;
        let rest: Vec<HWND> = self.others.iter().map(|p| p.hwnd).collect();
        f(self);
        for hwnd in rest {
            if self.turn_to(hwnd) {
                f(self);
            }
        }
        self.turn_to(first);
    }

    fn timer(&self, id: usize, ms: u32) {
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(self.timed(id)), id, ms, None) };
    }

    /// The window that has this timer.
    fn timed(&self, id: usize) -> HWND {
        match id {
            TIMER_CLIPBOARD | TIMER_UPDATE | TIMER_HOOKS => self.root,
            _ => self.pane.hwnd,
        }
    }

    fn stop_timer(&self, id: usize) {
        // SAFETY: as above. Stopping a timer that is not running does nothing.
        unsafe {
            let _ = KillTimer(Some(self.timed(id)), id);
        }
    }

    /// The pointer relative to the island's top left corner, in logical units.
    fn pointer_position(&self) -> Option<(f32, f32)> {
        let mut p = cursor()?;
        // SAFETY: changes a local.
        unsafe {
            if !ScreenToClient(self.pane.hwnd, &mut p).as_bool() {
                return None;
            }
        }
        Some(self.to_logical(p))
    }

    fn to_logical(&self, p: POINT) -> (f32, f32) {
        let width = self.pane.surface.as_ref().map_or(0, |s| s.w) as f32 / self.pane.scale;
        (
            p.x as f32 / self.pane.scale - (width - size(self.pane.shape).0) / 2.0,
            p.y as f32 / self.pane.scale - self.state.look.top(),
        )
    }

    /// The island's place on the screens, in pixels.
    fn ground(&self) -> Rect {
        let (w, h) = size(self.pane.shape);
        let top = self.state.look.top();
        // The top edge of the screen counts as part of it.
        let edge = if self.state.look.detached() {
            0.0
        } else {
            top + 1.0
        };
        let mut corner = POINT::default();
        // SAFETY: fills in a local.
        unsafe {
            let _ = ClientToScreen(self.pane.hwnd, &mut corner);
        }
        let width = self.pane.surface.as_ref().map_or(0, |s| s.w) as f32;
        let r = Rect::new(0.0, top - edge, w, h + edge).scaled(self.pane.scale);
        Rect {
            x: corner.x as f32 + (width - r.w) / 2.0,
            y: corner.y as f32 + r.y,
            ..r
        }
    }

    /// Whether the pointer keeps the island open. A page that turns out smaller, or an
    /// island that moves, must not slip away from under it.
    fn is_held(&mut self) -> bool {
        let Some(p) = cursor() else { return false };
        let (ground, clicked) = (self.ground(), has_clicked());
        if ground.contains(p.x as f32, p.y as f32) {
            self.remember_ground();
            return true;
        }
        let open = matches!(self.pane.shape, Shape::Open { body: Some(_), .. });
        // A click there is meant for the window below.
        open && !clicked && slipped(self.pane.ground, ground, (p.x as f32, p.y as f32))
    }

    /// Notes where a page is while the pointer is on it. A card closes by itself
    /// once it is answered.
    fn remember_ground(&mut self) {
        let open = matches!(self.pane.shape, Shape::Open { body: Some(_), .. });
        self.pane.ground = open.then(|| self.ground());
    }

    fn action_at(&self, (x, y): (f32, f32)) -> Option<Action> {
        targets(self.pane.shape)
            .into_iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, a)| a)
    }

    /// Brings the window in line with the state. Call it after every change.
    fn update(&mut self) {
        self.state.tick(now());
        self.release_hooks();
        self.hold_keys();
        self.state.links.updates = match &self.offer {
            _ if self.updating => Updates::Installing,
            Some(offer) => Updates::Found(offer.version.clone()),
            None => Updates::None,
        };
        self.each(Self::update_pane);
    }

    /// Starts and stops what the features need from Windows.
    fn switch_features(&mut self) {
        let now = self.state.features;
        let before = std::mem::replace(&mut self.running, now);
        // Some(true) for one to start, Some(false) for one to stop.
        let change = |f| (now.on(f) != before.on(f)).then_some(now.on(f));
        let (hwnd, notify) = (self.root, Notify::new(self.root));

        let following = system::Wanted {
            music: now.on(Feature::Music),
            bluetooth: now.on(Feature::Devices),
        };
        if following != self.following {
            self.request(Request::Quit);
            self.following = following;
            self.system = (following != Default::default()).then(|| system::start(notify, following));
        }
        // SAFETY: undone the same way when the feature goes off, or by Windows when the window goes.
        unsafe {
            match change(Feature::Clipboard) {
                Some(true) => drop(AddClipboardFormatListener(hwnd)),
                Some(false) => drop(RemoveClipboardFormatListener(hwnd)),
                None => {}
            }
            let follow = |setting: &GUID| {
                RegisterPowerSettingNotification(HANDLE(hwnd.0), setting, DEVICE_NOTIFY_WINDOW_HANDLE).ok()
            };
            let battery = [&GUID_BATTERY_PERCENTAGE_REMAINING, &GUID_ACDC_POWER_SOURCE];
            let screen = [&GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS];
            for (feature, settings, held) in [
                (Feature::Devices, &battery[..], &mut self.power),
                (Feature::Levels, &screen[..], &mut self.dimmer),
            ] {
                if let Some(on) = change(feature) {
                    for handle in held.drain(..) {
                        let _ = UnregisterPowerSettingNotification(handle);
                    }
                    if on {
                        held.extend(settings.iter().filter_map(|s| follow(s)));
                    }
                }
            }
        }
        if change(Feature::Privacy).or(change(Feature::Calls)).is_some() {
            if !now.on(Feature::Privacy) && !now.on(Feature::Calls) {
                self.privacy = None;
            } else if self.privacy.is_none() {
                self.privacy = Some(privacy::Watch::new(hwnd));
            }
            self.look_at_sensors(None);
        }
        match change(Feature::Notifications) {
            Some(true) => {
                self.notices = notices::Watch::new(hwnd);
                self.listening = Some(false);
                // Somebody who turns this on should know if Windows does not allow it.
                notices::look(notify, true, before != Features::NONE);
            }
            Some(false) => self.notices = None,
            None => {}
        }
        if !now.on(Feature::Shelf) {
            self.pictured = (Vec::new(), 0.0);
        }
        if !now.on(Feature::Levels) {
            self.brightness = None;
        }
    }

    /// Looks who uses the microphone and camera, after a change of one of them.
    fn look_at_sensors(&mut self, changed: Option<usize>) {
        if let (Some(sensor), Some(watch)) = (changed, &self.privacy) {
            watch.again(sensor);
        }
        let users = self
            .privacy
            .as_ref()
            .map(privacy::Watch::users)
            .unwrap_or_default();
        let call = users[0].iter().find(|name| is_call_app(name)).cloned();
        // Somebody who is muted may use no microphone.
        let call = call.or_else(|| self.room.as_ref().map(|_| DISCORD.into()));
        if self.state.features.on(Feature::Privacy) {
            self.state
                .set_sensors(users.map(|all| all.into_iter().next()), now());
        }
        let app = |i: &Self| i.state.call.as_ref().map(|c| c.app.clone());
        let before = app(self);
        self.state.set_call(call, now());
        if app(self) != before {
            self.talk_to_discord(false);
        }
        self.look_at_microphone();
    }

    /// Looks whether the microphone is silenced during a call. After one that was
    /// silenced from here, it is let through again, or the next one begins in silence.
    fn look_at_microphone(&mut self) {
        match &mut self.state.call {
            Some(call) => {
                let silenced = levels::is_silenced().unwrap_or(call.muted);
                call.muted = silenced || self.room.as_ref().is_some_and(|r| r.muted || r.deaf);
            }
            None => {
                if std::mem::take(&mut self.silenced) {
                    let _ = levels::silence(false);
                }
            }
        }
    }

    fn mute(&mut self) {
        let Some(call) = &mut self.state.call else { return };
        let muted = !call.muted;
        if let (Some(line), Some(_)) = (&self.discord, &self.room) {
            // Discord shows it to the others, too. The news comes back from there.
            line.ask(discord::Ask::Mute(muted));
            if muted || !levels::is_silenced().unwrap_or(false) {
                return;
            }
        }
        if levels::silence(muted).is_ok() {
            call.muted = muted;
            self.silenced = muted;
        }
        self.update();
    }

    fn ask_discord(&self, ask: discord::Ask) {
        if let Some(line) = &self.discord {
            line.ask(ask);
        }
    }

    /// Begins or ends the conversation with Discord, which lasts as long as its call.
    fn talk_to_discord(&mut self, consent: bool) {
        (self.discord, self.room) = (None, None);
        (self.faces, self.pictures_of_people) = (Vec::new(), Vec::new());
        let Some(call) = &mut self.state.call else { return };
        if call.app == DISCORD && !discord::APP.is_empty() {
            (call.asks, call.waits) = (consent, consent);
            self.discord = discord::Line::open(Notify::new(self.root), consent);
        }
    }

    fn hear_discord(&mut self, news: discord::News) -> Option<Later> {
        let mut later = None;
        match news {
            discord::News::Room(room) => {
                let notify = Notify::new(self.root);
                for link in room
                    .iter()
                    .flat_map(|r| &r.members)
                    .filter_map(|m| m.picture.as_ref())
                {
                    // A large server can have hundreds of people in one call.
                    if self.faces.len() < FACES && !self.faces.contains(link) {
                        self.faces.push(link.clone());
                        discord::look_at_face(notify, link.clone());
                    }
                }
                let ended = self.room.is_some() && room.is_none();
                self.room = room;
                if ended {
                    self.look_at_sensors(None);
                }
            }
            discord::News::Asks => {
                if let Some(call) = &mut self.state.call {
                    (call.asks, call.waits) = (true, false);
                }
            }
            discord::News::Refused(why) => {
                if let Some(call) = &mut self.state.call {
                    call.waits = false;
                }
                later = Some(Later::Message(format!("Discord did not allow it.\n\n{why}")));
            }
            discord::News::Gone => {
                let was = self.room.take().is_some();
                if let Some(call) = self.state.call.as_mut().filter(|_| was) {
                    (call.people, call.deaf, call.leaves) = (Vec::new(), None, false);
                }
                if let Some(call) = &mut self.state.call {
                    call.waits = false;
                }
                self.look_at_sensors(None);
            }
        }
        self.show_room();
        later
    }

    fn show_room(&mut self) {
        if let (Some(call), Some(room)) = (&mut self.state.call, &self.room) {
            call.fill(room, &self.pictures_of_people);
        }
    }

    /// Reads the notifications, or once more after the reading that is under way.
    fn listen(&mut self) {
        match &mut self.listening {
            Some(again) => *again = true,
            None if self.notices.is_some() => {
                self.listening = Some(false);
                notices::look(Notify::new(self.root), false, false);
            }
            None => {}
        }
    }

    fn hear(&mut self, all: Vec<notices::Heard>) -> Option<Later> {
        // The clocks may have changed since the start.
        self.state.utc_offset_minutes = utc_offset_minutes();
        let mut new = false;
        let ids: Vec<u32> = all.iter().map(|h| h.id).collect();
        for h in all {
            new |= self.state.meet(&h.app, &h.name);
            if h.fresh && !self.heard.contains(&h.id) {
                if h.quiet {
                    self.state.remember(&h.app, &h.title, &h.text, h.pictures, now());
                } else {
                    self.state.notify(&h.app, &h.title, &h.text, h.pictures, now());
                }
            }
        }
        self.heard = ids;
        self.keep_notices();
        new.then(|| self.save()).flatten()
    }

    /// A letter or another key that Windows turned into one.
    fn typed(&mut self, unit: u16) -> Option<Later> {
        if !self.state.writing() {
            return None;
        }
        let mut effect = None;
        match unit {
            8 => self.state.edit(Edit::Back),
            // Ctrl and backspace.
            0x7f => self.state.edit(Edit::BackWord),
            // SAFETY: plain call.
            13 if self.state.takes_lines() && unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 => {
                self.state.write("\n");
            }
            13 => effect = self.state.enter(now()),
            27 => self.state.escape(),
            // Ctrl and V.
            0x16 => {
                if let Ok(Some(text)) = clipboard::read(self.pane.hwnd, true) {
                    self.state.write(&text);
                }
            }
            0..32 => {}
            0xd800..0xdc00 => self.half = Some(unit),
            _ => {
                let units = self.half.take().into_iter().chain([unit]);
                let text: String = char::decode_utf16(units).flatten().collect();
                self.state.write(&text);
            }
        }
        self.keep_answered(&effect);
        self.update();
        match effect? {
            Effect::Save => self.save(),
            effect => Some(Later::Do(effect)),
        }
    }

    /// The person clicked somewhere else. What they wrote is kept.
    fn stop_writing(&mut self) -> Option<Later> {
        if !self.state.writing() {
            return None;
        }
        let effect = self.state.stop_writing();
        self.update();
        effect.and_then(|_| self.save())
    }

    /// Holds the keys that do something now, and gives back the others. A key that we
    /// hold does not reach other programs.
    fn hold_keys(&mut self) {
        let mut wanted = 0;
        if self.panes().any(|p| !p.fullscreen) {
            wanted = self.state.wanted_keys();
            if self.state.features.on(Feature::Levels) {
                wanted |= 0b111 << KEYS.len();
            }
        }
        let (asked, mut held) = self.keys;
        for i in (0..u16::BITS as usize).filter(|i| (wanted ^ asked) >> i & 1 == 1) {
            let (modifiers, code) = match KEYS.get(i) {
                Some(key) => (MOD_ALT | MOD_NOREPEAT, key.code),
                None => (HOT_KEY_MODIFIERS(0), VOLUME_KEYS[i - KEYS.len()].0.0),
            };
            // SAFETY: plain calls on our own window.
            unsafe {
                if wanted >> i & 1 == 0 {
                    let _ = UnregisterHotKey(Some(self.root), i as i32);
                    held &= !(1 << i);
                } else if RegisterHotKey(Some(self.root), i as i32, modifiers, code as u32).is_ok() {
                    held |= 1 << i;
                }
            }
        }
        self.keys = (wanted, held);
        // Another program may have a key already. Then it is not on the button.
        self.state.keys = held & ((1 << KEYS.len()) - 1);
    }

    fn key_pressed(&mut self, i: usize) -> Option<Later> {
        let mut effect = None;
        match i.checked_sub(KEYS.len()) {
            None => effect = self.state.press_key(i, now()),
            Some(i) => {
                if let Ok((percent, muted)) = levels::turn(VOLUME_KEYS.get(i)?.1) {
                    self.state.set_level(Level::Volume(percent, muted), now());
                }
            }
        }
        self.keep_answered(&effect);
        self.update();
        match effect? {
            Effect::Save => self.save(),
            effect => Some(Later::Do(effect)),
        }
    }

    /// The hook gets its answer, so it must not be sent away.
    fn keep_answered(&mut self, effect: &Option<Effect>) {
        if let Some(Effect::Answer { hook, .. }) = effect {
            self.hooks.retain(|h| h != hook);
        }
    }

    fn set_brightness(&mut self, percent: u8) {
        // Windows begins by telling how it is now.
        let before = self.brightness.replace(percent);
        if before.is_some_and(|b| b != percent) {
            self.state.set_level(Level::Brightness(percent), now());
            self.update();
        }
    }

    /// Looks up which assistants are connected and whether the island starts with
    /// Windows, for the settings to show.
    fn find_connections(&mut self) {
        self.state.links.startup = startup::on();
        self.state.links.profiles = claude::profiles(&self.profiles);
    }

    fn update_pane(&mut self) {
        let now = now();
        lay_out(&mut self.state, &mut self.pane.lines);
        let shape = self.state.shape(now);
        if shape != self.pane.shape {
            self.change_shape(shape);
            self.set_pointer(self.pointer_position().and_then(|p| self.action_at(p)));
        }
        self.pane.motion.tab.target = State::pages(self.state.features, self.state.call.is_some())
            .position(|p| p == self.state.page)
            .unwrap_or(0) as f32;
        if !matches!(shape, Shape::Open { body: Some(_), .. }) {
            self.pane.motion.tab.finish();
        }
        if matches!(shape, Shape::Open { body: Some(b), .. } if b.page == Page::Shelf) {
            self.load_pictures();
        }
        if self.state.look.is_glass() && !matches!(shape, Shape::Rest | Shape::Grip) && !self.pane.fullscreen
        {
            self.timer(TIMER_GLASS, GLASS_MS);
        } else {
            self.stop_timer(TIMER_GLASS);
        }
        match self.state.next_change(now) {
            // Counting from the wall clock, so a minute late at most after sleep.
            Some(at) => self.timer(TIMER_CHANGE, (at - now).clamp(10, 60 * 60 * 1000) as u32),
            None => self.stop_timer(TIMER_CHANGE),
        }
        let playing = self.state.track.as_ref().is_some_and(|t| t.playing);
        if playing && self.animate && !self.pane.fullscreen && has_wave(shape) {
            self.timer(TIMER_WAVE, WAVE_MS);
        } else {
            self.stop_timer(TIMER_WAVE);
        }
        self.refresh();
    }

    /// Lets go of the hooks whose question is no longer on the island.
    fn release_hooks(&mut self) {
        let now: Vec<u64> = self.state.hooks().collect();
        for hook in self.hooks.iter().filter(|h| !now.contains(h)) {
            // SAFETY: a stale handle makes this call fail, nothing more.
            unsafe {
                let _ = PostMessageW(Some(window(*hook)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if now.is_empty() {
            self.stop_timer(TIMER_HOOKS);
        } else if self.hooks.is_empty() {
            self.timer(TIMER_HOOKS, HOOKS_MS);
        }
        self.hooks = now;
    }

    /// Notices questions that were answered elsewhere, because their hook has ended.
    fn check_hooks(&mut self) {
        // SAFETY: plain call.
        let gone = |h: &&u64| !unsafe { IsWindow(Some(window(**h))) }.as_bool();
        let gone: Vec<u64> = self.hooks.iter().filter(gone).copied().collect();
        if !gone.is_empty() {
            gone.into_iter().for_each(|h| self.state.hook_gone(h));
            self.update();
        }
    }

    /// The screen of the pane being worked on.
    fn screen(&self) -> &Screen {
        &self.screens[self.pane.screen.min(self.screens.len() - 1)]
    }

    /// Looks up the screens again and goes to the chosen ones, or to the main one
    /// while none of them is connected.
    fn find_screens(&mut self) {
        self.screens = screens::all();
        let shape = |s: &Screen| s.width() as f32 / s.height().max(1) as f32;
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
        let worked_on = self.pane.hwnd;
        self.turn_to(self.root);
        let mut free: Vec<usize> = (0..self.screens.len())
            .filter(|i| self.state.chosen[*i])
            .collect();
        // Whoever is in the right place already stays there. The first window always stays.
        let stays = |p: &Pane, free: &mut Vec<usize>| {
            let place = free.iter().position(|i| *i == p.screen);
            place.map(|n| free.remove(n)).is_some()
        };
        let root_stays = stays(&self.pane, &mut free);
        let mut left = Vec::new();
        for pane in std::mem::take(&mut self.others) {
            if stays(&pane, &mut free) {
                self.others.push(pane);
            } else {
                left.push(pane.hwnd);
            }
        }
        if !root_stays {
            // Its screen went away. If no other screen is free, it takes over the place
            // of a window that can go.
            self.pane.screen = free.pop().unwrap_or_else(|| {
                let pane = self.others.pop().expect("one screen is always chosen");
                left.push(pane.hwnd);
                pane.screen
            });
        }
        for screen in free {
            if let Ok(hwnd) = make_window() {
                self.others.push(Pane::new(hwnd, screen));
            }
        }
        for hwnd in left {
            // Not at once, because this may be an event of that very window.
            // SAFETY: our own window.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_RETIRE, WPARAM(0), LPARAM(0));
            }
        }
        self.each(|i| {
            i.follow_screen();
            i.load_backdrop();
            // SAFETY: our own window.
            unsafe {
                let _ = ShowWindow(
                    i.pane.hwnd,
                    if i.pane.fullscreen {
                        SW_HIDE
                    } else {
                        SW_SHOWNOACTIVATE
                    },
                );
            }
        });
        self.turn_to(worked_on);
    }

    /// Takes over the scaling of the screen the island is on now.
    fn follow_screen(&mut self) {
        let scale = self.screen().scale * self.state.look.size();
        if scale != self.pane.scale {
            self.pane.scale = scale;
            self.pane.lines.clear();
            self.pane.motion.finish();
        }
        self.pane.dirty = true;
    }

    /// Where an island of this size goes: its middle, and the top of its window.
    fn position(&self, (w, h): (f32, f32)) -> (i32, i32) {
        let (look, screen, scale) = (&self.state.look, self.screen(), self.pane.scale);
        let area = &screen.area;
        // An island near the side or the bottom moves inward as it grows.
        let room = ((w / 2.0 + 10.0) * scale).min(screen.width() as f32 / 2.0);
        let x = (screen.width() as f32 * look.place()).clamp(room, screen.width() as f32 - room);
        let mut y = 0.0;
        if look.detached() {
            let lowest = (screen.height() as f32 - (h + 10.0) * scale).max(0.0);
            y = (screen.height() as f32 * look.spot.1).min(lowest) - look.top() * scale;
        }
        (area.left + x as i32, area.top + y as i32)
    }

    /// Moves the island to the pointer. Close to the top edge it attaches itself.
    fn drag_to(&mut self, p: POINT) {
        let under = self.screens.iter().position(|s| s.contains(p));
        // A screen with an island of its own does not need this one.
        if let Some(i) = under.filter(|i| !self.state.chosen[*i]) {
            self.state.chosen.swap(i, self.pane.screen);
            self.pane.screen = i;
            self.keep_screens();
            self.follow_screen();
        }
        let screen = self.screen();
        let x = (p.x - screen.area.left) as f32 / screen.width() as f32;
        // Held by its middle.
        let y = (p.y - screen.area.top) as f32 - 11.0 * self.pane.scale;
        let y = if y < 14.0 * self.pane.scale {
            0.0
        } else {
            y / screen.height() as f32
        };
        self.state.look.spot = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        self.update();
        if self.state.look.is_glass() {
            self.load_backdrop();
        }
    }

    /// Gets what the chosen style is filled with, if that is more than a colour.
    fn load_backdrop(&mut self) {
        let look = self.state.look;
        if look.is_glass() {
            if self.pane.glazing || self.pane.fullscreen {
                return;
            }
            self.pane.glazing = true;
            let (w, h) = (BACKDROP.0 * self.pane.scale, BACKDROP.1 * self.pane.scale);
            let (x, y) = self.position(size(self.pane.shape));
            let area = glass::Area {
                x: x - (w / 2.0) as i32,
                y,
                w: w as i32,
                h: h as i32,
            };
            glass::look(
                Notify::new(self.pane.hwnd),
                self.pane.hwnd,
                area,
                look,
                self.pane.scale,
            );
        } else if let (Style::Picture, Some(path)) = (look.style, &self.picture) {
            let side = (PICTURE_SIDE, PICTURE_SIDE);
            thumbs::load(
                Notify::new(self.pane.hwnd),
                vec![path.clone()],
                side,
                |_, image| UiEvent::Picture(image),
            );
        }
    }

    fn set_backdrop(&mut self, image: Image) {
        // Most of the time nothing behind the island has moved.
        if self.state.backdrop.as_ref().is_none_or(|old| old.px != image.px) {
            self.state.backdrop = Some(image.into());
            self.pane.dirty = true;
            if !self.pane.running {
                self.paint(None);
            }
        }
    }

    /// Asks for the pictures that are missing. Only while the shelf is on show, so
    /// that a shelf nobody looks at costs nothing.
    fn load_pictures(&mut self) {
        if self.pictured.1 != self.pane.scale {
            // At another scale the pictures need another size.
            self.pictured = (Vec::new(), self.pane.scale);
        }
        let asked = &mut self.pictured.0;
        asked.retain(|p| self.state.shelf.contains(p));
        let missing = |p: &&String| !asked.contains(p);
        let paths: Vec<String> = self.state.shelf.iter().filter(missing).cloned().collect();
        if !paths.is_empty() {
            asked.extend(paths.iter().cloned());
            let side = |v: f32| (v * self.pane.scale).round() as u32;
            thumbs::load(
                Notify::new(self.pane.hwnd),
                paths,
                (side(THUMB.0), side(THUMB.1)),
                |path, image| UiEvent::Thumb { path, image },
            );
        }
    }

    /// Starts moving toward a new shape from wherever the island is now.
    fn change_shape(&mut self, shape: Shape) {
        let (from, to) = (self.pane.shape, size(shape));
        let now = (self.pane.motion.width.value, self.pane.motion.height.value);
        self.pane.shape = shape;
        // The text of the old shape is not needed again soon.
        self.pane.lines.clear();
        let m = &mut self.pane.motion;
        // A new turn on the way may still have the old shadow to show.
        let edge = if m.moving() { m.room.2 } else { 0.0 };
        (m.width.target, m.height.target) = to;
        m.feel = if to.1 > now.1 { OPENING } else { CLOSING };
        let (a, b) = (margin(from), margin(shape));
        // A little more for the overshoot.
        let edge = edge.max(a.0).max(b.0).max(a.1).max(b.1);
        m.room = (now.0.max(to.0) * 1.03, now.1.max(to.1) * 1.04, edge);
        if let Some(surface) = self.pane.surface.as_mut().filter(|_| self.animate) {
            let canvas = surface.canvas();
            // Without the see-through edge, which would look like a frame inside.
            let px = canvas
                .px
                .iter()
                .map(|p| if p >> 24 == 255 { *p } else { 0 })
                .collect();
            let old = Image {
                w: canvas.w,
                h: canvas.h,
                px,
            };
            m.transition = Some(Transition::new(
                old,
                from,
                shape,
                self.pane.art,
                self.state.look.top(),
                self.pane.scale,
            ));
            m.travel = Spring::between(0.0, 1.0);
        }
    }

    fn set_pointer(&mut self, pointer: Option<Action>) {
        if pointer == self.pane.pointer {
            return;
        }
        if pointer.is_some() {
            // Each part lights up from dark. Rows follow the pointer at once.
            let row = |a| {
                matches!(
                    a,
                    Some(Action::ShelfOpen(_) | Action::ClipCopy(_) | Action::ShelfRemove(_))
                )
            };
            let glow = if row(pointer) && row(self.pane.pointer) {
                1.0
            } else {
                0.0
            };
            self.pane.motion.glow = Spring::between(glow, 1.0);
        }
        self.pane.pointer = pointer;
        self.pane.dirty = true;
    }

    /// Draws now if everything stands still, or keeps the frames coming.
    fn refresh(&mut self) {
        self.pane.dirty = true;
        if !self.animate {
            self.pane.motion.finish();
        }
        if !self.pane.motion.moving() {
            return self.paint(None);
        }
        if !self.pane.running {
            self.pane.running = true;
            self.pane.motion.last = Instant::now();
            self.timer(TIMER_ANIMATE, FALLBACK_MS);
            self.next_frame();
        }
    }

    fn next_frame(&mut self) {
        // Asked before moving on too, because the last frame of a change is a whole one.
        let mut whole = self.pane.motion.reshaping();
        let tab = !self.pane.motion.tab.settled(0.005);
        self.pane.motion.step();
        whole |= self.pane.motion.reshaping();
        if !self.pane.motion.moving() {
            self.pane.running = false;
            self.stop_timer(TIMER_ANIMATE);
        }
        self.paint(if whole { None } else { self.touched(tab) });
    }

    /// The part that changes while only highlights move.
    fn touched(&self, tab: bool) -> Option<Rect> {
        let lit = [self.pane.pointer, self.pane.sinking].into_iter().flatten();
        let parts = lit.filter_map(|a| reach(self.pane.shape, a));
        let parts = parts.chain(tab_bar(self.pane.shape).filter(|_| tab));
        parts.reduce(|a, b| a.join(b))
    }

    /// Draws the island, or only a part of it if nothing else has changed.
    fn paint(&mut self, only: Option<Rect>) {
        if self.pane.fullscreen {
            return;
        }
        let (middle, y) = self.position((self.pane.motion.width.value, self.pane.motion.height.value));
        let screen = self.screen().width();
        let m = &mut self.pane.motion;
        let (side, below) = margin(self.pane.shape);
        let top = self.state.look.top();
        let (w, h) = if m.reshaping() {
            (m.room.0 + m.room.2 * 2.0, m.room.1 + m.room.2 + top)
        } else {
            (m.width.value + side * 2.0, m.height.value + below + top)
        };
        // The bitmap is only ever as large as the current shape needs.
        let mut w = (w * self.pane.scale).ceil() as i32;
        w += (w ^ screen) & 1; // An exact middle keeps the edges sharp.
        let h = (h * self.pane.scale).ceil() as i32;
        if self.pane.surface.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
            self.pane.surface = Surface::new(w, h).ok();
            self.pane.dirty = true;
        }
        let Some(surface) = &mut self.pane.surface else {
            return;
        };
        let frame = Frame {
            shape: self.pane.shape,
            size: (m.width.value.max(1.0), m.height.value.max(1.0)),
            scale: self.pane.scale,
            now: now(),
            pointer: self.pane.pointer,
            glow: m.glow.value,
            pressed: self.pane.sinking,
            sink: m.sink.value,
            tab: m.tab.value,
            travel: m.travel.value,
            lively: self.animate,
            only: only.filter(|_| !self.pane.dirty),
        };
        let mut canvas = surface.canvas();
        self.pane.art = draw(
            &self.state,
            &frame,
            m.transition.as_mut(),
            &mut self.pane.lines,
            &mut canvas,
        );
        let [left, top, right, bottom] = canvas.limits().map(|v| v as i32);
        let changed = frame.only.map(|_| RECT {
            left,
            top,
            right,
            bottom,
        });
        self.pane.dirty = false;
        let _ = surface.present(self.pane.hwnd, POINT { x: middle - w / 2, y }, changed);
    }

    fn set_hovered(&mut self, hovered: bool) {
        self.pane.hover_pending = false;
        self.state.hovered = hovered;
        if hovered {
            self.timer(TIMER_HOVER, HOVER_CHECK_MS);
            self.look_at_microphone();
        } else {
            self.stop_timer(TIMER_HOVER);
            self.pane.pointer = None;
            self.pane.pressed = None;
        }
        self.update();
    }

    fn mouse_move(&mut self, p: POINT, left_down: bool) -> Option<Later> {
        if let Some((from, moved)) = self.dragging.filter(|_| left_down) {
            let mut at = p;
            // SAFETY: fills in a local.
            unsafe {
                let _ = GetCursorPos(&mut at);
            }
            if !moved && (at.x - from.x).abs().max((at.y - from.y).abs()) < 5 {
                return None;
            }
            if !moved {
                // Small while it is carried, so that its place is easy to see.
                self.dragging = Some((from, true));
                // Back to the same page once it is there.
                self.set_hovered(false);
            }
            self.drag_to(at);
            return None;
        }
        if !self.state.hovered && !self.pane.hover_pending && !self.busy {
            self.pane.hover_pending = true;
            self.timer(TIMER_HOVER, HOVER_DELAY_MS);
            // Just in time for when it opens.
            if self.state.look.is_glass() {
                self.load_backdrop();
            }
        }
        if let (Some((Action::ShelfOpen(row), from)), true) = (self.pane.pressed, left_down) {
            // SAFETY: plain calls.
            let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
            if (p.x - from.x).abs() > dx || (p.y - from.y).abs() > dy {
                self.pane.pressed = None;
                return self.state.file(row).cloned().map(Later::DragOut);
            }
        }
        let action = self.action_at(self.to_logical(p));
        if let (Some((Action::Hue(_), from)), Some(Action::Hue(hue)), true) =
            (self.pane.pressed, action, left_down)
        {
            // The colour follows the pointer. It is saved when the button comes up.
            self.pane.pressed = Some((Action::Hue(hue), from));
            if self.state.look.hue != hue {
                self.state.act(Action::Hue(hue), now());
                self.each(|i| {
                    i.pane.dirty = true;
                    i.load_backdrop();
                });
                self.update();
                self.refresh();
            }
        }
        if action != self.pane.pointer {
            self.set_pointer(action);
            self.refresh();
        }
        None
    }

    fn press(&mut self, p: POINT) {
        self.pane.pressed = self.action_at(self.to_logical(p)).map(|a| (a, p));
        if self.pane.pressed.is_none() && self.state.look.manual() {
            let mut at = POINT::default();
            // SAFETY: fills in a local.
            let known = unsafe { GetCursorPos(&mut at) }.is_ok();
            self.dragging = known.then_some((at, false));
        }
        self.pane.sinking = self.pane.pressed.map(|p| p.0);
        self.pane.motion.sink = Spring::between(0.0, 1.0);
        self.refresh();
    }

    fn click(&mut self, p: POINT) -> Option<Later> {
        if let Some((_, true)) = self.dragging.take() {
            return self.save();
        }
        // Even a quick tap goes all the way down before it springs back.
        self.pane.motion.sink = Spring::between(1.0, 0.0);
        self.refresh();
        let (pressed, _) = self.pane.pressed.take()?;
        if self.action_at(self.to_logical(p)) != Some(pressed) {
            return match pressed {
                Action::Hue(_) => self.save(),
                _ => None,
            };
        }
        // The pointer may have come and clicked since the last look. That click is done.
        self.remember_ground();
        has_clicked();
        let style = self.state.look.style;
        let effect = self.state.act(pressed, now());
        self.keep_answered(&effect);
        if let Action::ClipCopy(_) = pressed {
            self.keep_clips();
        }
        if let Action::Feature(_) = pressed {
            self.switch_features();
        }
        if let Action::Show(Page::Settings) | Action::Tab(_) = pressed {
            self.find_connections();
        }
        if let Action::Screen(_) = pressed {
            self.keep_screens();
            self.settle();
        }
        if style != self.state.look.style || matches!(pressed, Action::Choose(..) | Action::Hue(_)) {
            self.each(|i| {
                i.follow_screen();
                let look = &i.state.look;
                if look.style != style || !look.is_glass() && look.style != Style::Picture {
                    i.state.backdrop = None;
                }
                i.load_backdrop();
            });
        }
        self.update();
        match effect? {
            Effect::Previous => self.request(Request::Previous),
            Effect::PlayPause => self.request(Request::PlayPause),
            Effect::Next => self.request(Request::Next),
            Effect::Save => return self.save(),
            Effect::Mute => self.mute(),
            Effect::Deafen => {
                let deaf = self.room.as_ref().is_some_and(|r| r.deaf);
                self.ask_discord(discord::Ask::Deafen(!deaf));
            }
            Effect::Leave => self.ask_discord(discord::Ask::Leave),
            Effect::ShowPeople => {
                self.talk_to_discord(true);
                self.update();
            }
            Effect::Startup => {
                let result = startup::set(!self.state.links.startup);
                self.state.links.startup = startup::on();
                self.update();
                return result.err().map(|e| {
                    Later::Message(format!("Windows did not accept this change.\n\n{}", e.message()))
                });
            }
            other => return Some(Later::Do(other)),
        }
        None
    }

    fn request(&self, request: Request) {
        if let Some(system) = &self.system {
            let _ = system.send(request);
        }
    }

    /// Brings the file with the clipboard history up to date.
    fn keep_clips(&mut self) -> Option<Later> {
        let clips = match self.state.look.keeps_clips() {
            true => &self.state.clips[..],
            false => &[],
        };
        let kept = fingerprint(clips);
        if kept == self.kept.0 {
            return None;
        }
        match settings::save_clips(clips) {
            Ok(()) => self.kept.0 = kept,
            // Whoever clears the history has to know that it is still there.
            Err(error) if clips.is_empty() => {
                return Some(Later::Message(format!(
                    "The saved clipboard history could not be deleted.\n\n{error}"
                )));
            }
            // The next copy tries again.
            Err(_) => {}
        }
        None
    }

    /// The same for the past notifications.
    fn keep_notices(&mut self) -> Option<Later> {
        let notices = match self.state.look.yes(Choice::Notices) {
            true => &self.state.notices[..],
            false => &[],
        };
        let kept = fingerprint(notices);
        if kept == self.kept.1 {
            return None;
        }
        match settings::save_notices(notices, &self.state) {
            Ok(()) => self.kept.1 = kept,
            Err(error) if notices.is_empty() => {
                return Some(Later::Message(format!(
                    "The saved notifications could not be deleted.\n\n{error}"
                )));
            }
            Err(_) => {}
        }
        None
    }

    /// Before the program ends: keeps what is not saved yet.
    fn finish(&mut self) {
        let written = self.state.stop_writing().is_some();
        if written || self.moved_on() {
            self.save();
        }
        if std::mem::take(&mut self.silenced) {
            let _ = levels::silence(false);
        }
    }

    /// The island was left on another page than the settings say.
    fn moved_on(&self) -> bool {
        self.state.look.reopens() && self.state.page != self.left_on
    }

    fn save(&mut self) -> Option<Later> {
        self.left_on = self.state.page;
        let settings = Settings {
            shelf: self.state.shelf.clone(),
            look: self.state.look,
            picture: self.picture.clone(),
            screens: self.chosen.clone(),
            profiles: self.profiles.clone(),
            features: self.state.features,
            notes: self.state.notes.all.clone(),
            plain: self.state.notes.plain,
            page: self.state.page,
            apps: self.state.apps.clone(),
        };
        let failed = self.keep_clips();
        let failed = self.keep_notices().or(failed);
        let Err(error) = settings.save() else {
            return failed;
        };
        Some(Later::Message(format!(
            "The settings could not be saved.\n\n{error}"
        )))
    }

    fn timer_fired(&mut self, id: usize) -> Option<Later> {
        match id {
            // The message loop does this better, unless another loop is running.
            TIMER_ANIMATE if self.pane.running && self.pane.motion.last.elapsed().as_millis() > 25 => {
                self.next_frame()
            }
            TIMER_WAVE if !self.pane.motion.reshaping() => self.paint(wave_spot(self.pane.shape)),
            TIMER_CHANGE => self.update(),
            TIMER_GLASS => self.load_backdrop(),
            TIMER_HOOKS => self.check_hooks(),
            TIMER_CLIPBOARD => {
                self.stop_timer(TIMER_CLIPBOARD);
                self.read_clipboard();
            }
            TIMER_UPDATE => update::look(Notify::new(self.root), false),
            TIMER_HOVER if self.busy || self.dragging.is_some() => {}
            TIMER_HOVER => {
                let inside = self.is_held();
                if inside && self.pane.hover_pending {
                    self.set_hovered(true);
                } else if !inside && !self.state.writing() {
                    self.state.leave();
                    self.set_hovered(false);
                    if self.moved_on() {
                        return self.save();
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn read_clipboard(&mut self) {
        match clipboard::read(self.pane.hwnd, false) {
            Ok(Some(text)) => {
                self.state.add_clip(text);
                self.keep_clips();
                self.update();
            }
            Ok(_) => {}
            // The program that copied may still hold the clipboard.
            Err(_) if self.clipboard_tries < 5 => {
                self.clipboard_tries += 1;
                self.timer(TIMER_CLIPBOARD, 50);
            }
            Err(_) => {}
        }
    }

    fn read_power(&mut self) {
        let mut s = SYSTEM_POWER_STATUS::default();
        // SAFETY: fills in a local.
        let known = unsafe { GetSystemPowerStatus(&mut s) }.is_ok();
        // 128 means no battery, and 255 means not known.
        let has_battery = known && s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100;
        let power = has_battery.then_some((s.BatteryLifePercent, s.ACLineStatus == 1));
        self.state.set_power(power, now());
        self.update();
    }

    fn ui_event(&mut self, event: UiEvent) -> Option<Later> {
        let mut later = None;
        let mut again = false;
        // Something that was still on its way when its feature went off.
        let needs = match &event {
            UiEvent::Track(_) | UiEvent::Art(_) => Some(Feature::Music),
            UiEvent::DeviceConnected { .. }
            | UiEvent::DeviceDisconnected { .. }
            | UiEvent::DeviceLow { .. } => Some(Feature::Devices),
            UiEvent::Thumb { .. } => Some(Feature::Shelf),
            UiEvent::Heard { .. } => {
                again = self.listening.take() == Some(true);
                Some(Feature::Notifications)
            }
            _ => None,
        };
        if needs.is_some_and(|f| !self.state.features.on(f)) {
            return None;
        }
        match event {
            UiEvent::Track(track) => self.state.track = track,
            UiEvent::Thumb { path, image } => self.state.set_thumb(path, image),
            UiEvent::Glass(image) => {
                self.pane.glazing = false;
                // The person may have chosen something else meanwhile.
                if let Some(image) = image.filter(|_| self.state.look.is_glass()) {
                    self.set_backdrop(image);
                }
                return None;
            }
            UiEvent::PictureChosen(path) => {
                self.picture = Some(path);
                self.state.has_picture = true;
                self.each(Self::load_backdrop);
                return self.save();
            }
            UiEvent::ProfileChosen(path) => {
                let Some((agent, file)) = claude::hooks_file(Path::new(&path)) else {
                    return Some(Later::Message(
                        "Choose Claude Code's settings.json, or Codex's config.toml or hooks.json.".into(),
                    ));
                };
                let name = file.to_string_lossy().into_owned();
                if !self.profiles.iter().any(|p| p.eq_ignore_ascii_case(&name)) {
                    self.profiles.push(name.clone());
                }
                // It was chosen to be connected.
                let result = claude::change(&file, agent, true);
                self.find_connections();
                let is_it = |p: &&Profile| p.file.eq_ignore_ascii_case(&name);
                match (&result, self.state.links.profiles.iter().find(is_it)) {
                    (Ok(()), Some(profile)) => {
                        let profile = profile.name.clone();
                        self.state.connected(agent, &profile, now());
                    }
                    (Err(error), _) => {
                        later = Some(Later::Message(format!(
                            "This file was left as it was:\n\n{name}\n\n{error}"
                        )));
                    }
                    _ => {}
                }
                later = self.save().or(later);
            }
            UiEvent::Picture(mut image) => {
                if self.state.look.style == Style::Picture {
                    self.state.look.style.tone(&mut image);
                    self.set_backdrop(image.covering(BACKDROP));
                }
                return None;
            }
            UiEvent::Heard { result: Ok(all), .. } => {
                later = self.hear(all);
                if again {
                    self.listen();
                }
            }
            UiEvent::Heard { asked: true, .. } => {
                later = Some(Later::Message(
                    "Windows does not let Jazeera Notch read notifications.\n\nYou can allow it in Windows' \
                     Settings, under Privacy & security, Notifications."
                        .into(),
                ));
            }
            UiEvent::Heard { .. } => {}
            UiEvent::Art(art) => self.state.set_art(art),
            UiEvent::Discord(news) => later = self.hear_discord(news),
            UiEvent::Face { link, image } => {
                if self.faces.contains(&link) {
                    self.pictures_of_people.push((link, image.into()));
                    self.show_room();
                }
            }
            UiEvent::DeviceConnected { name, battery } => self.state.device_connected(&name, battery, now()),
            UiEvent::DeviceDisconnected { name } => self.state.device_disconnected(&name, now()),
            UiEvent::DeviceLow { name, battery } => self.state.device_low(&name, battery, now()),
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
                    Err(reason) => format!("Could not look for updates: {reason}"),
                }));
            }
            // Tomorrow's check will do.
            UiEvent::Update { .. } => {}
            UiEvent::Installed(Ok(())) => {
                self.restart = true;
                later = Some(Later::Restart);
            }
            UiEvent::Installed(Err(reason)) => {
                self.updating = false;
                later = Some(Later::Message(format!(
                    "The update could not be installed: {reason}\n\nYou still have version {}.",
                    update::CURRENT
                )));
            }
        }
        self.update();
        later
    }

    /// Another window has gone full screen, or no longer is.
    fn set_fullscreen(&mut self, fullscreen: bool) {
        let covered = fullscreen.then(covered_area).flatten();
        self.each(|i| {
            // Without knowing where, it is safer to be gone everywhere.
            let here = covered.is_none_or(|a| a == i.screen().area);
            i.pane.fullscreen = fullscreen && here;
            // SAFETY: our own window.
            unsafe {
                let _ = ShowWindow(
                    i.pane.hwnd,
                    if i.pane.fullscreen {
                        SW_HIDE
                    } else {
                        SW_SHOWNOACTIVATE
                    },
                );
            }
        });
        self.update();
    }
}

/// Tells whether a history has changed, without a second copy of it.
fn fingerprint(all: &[impl Hash]) -> u64 {
    let mut hasher = DefaultHasher::new();
    all.hash(&mut hasher);
    hasher.finish()
}

/// The screen that the window in front covers completely.
fn covered_area() -> Option<RECT> {
    let mut r = RECT::default();
    // SAFETY: fills in a local.
    unsafe { GetWindowRect(GetForegroundWindow(), &mut r).ok()? };
    let covers = |a: &RECT| r.left <= a.left && r.top <= a.top && r.right >= a.right && r.bottom >= a.bottom;
    screens::all().into_iter().map(|s| s.area).find(covers)
}

// What the drop target needs. It runs on the window's thread.

/// Returns whether the island accepts the drag.
pub fn drag_over(hwnd: HWND, inside: bool) -> bool {
    at(hwnd, |i| {
        // A file from the shelf is already here.
        let accept = inside && !i.busy && i.state.features.on(Feature::Shelf);
        i.state.dragging = accept;
        if accept {
            i.state.show(Page::Shelf);
        } else if !i.state.hovered {
            i.state.leave();
        }
        i.update();
        accept
    })
    .unwrap_or(false)
}

pub fn is_dragging(hwnd: HWND) -> bool {
    at(hwnd, |i| i.state.dragging).unwrap_or(false)
}

pub fn dropped(hwnd: HWND, paths: Vec<String>) {
    let later = at(hwnd, |i| {
        i.state.add_files(paths);
        i.state.show(Page::Shelf);
        i.set_hovered(true);
        i.save()
    });
    if let Some(later) = later.flatten() {
        run_later(hwnd, later);
    }
}

fn run_later(hwnd: HWND, later: Later) {
    with(|i| i.busy = true);
    let mut next = None;
    match later {
        Later::Do(Effect::Connect(agent, file)) => {
            let file = Path::new(&file);
            next = connect(agent, file, !claude::connected(file));
        }
        Later::Do(Effect::ForgetProfile(agent, file)) => {
            next = connect(agent, Path::new(&file), false);
            if next.is_none() {
                next = with(|i| {
                    i.profiles.retain(|p| !p.eq_ignore_ascii_case(&file));
                    i.find_connections();
                    i.update();
                    i.save()
                })
                .flatten();
            }
        }
        Later::Do(effect) => do_effect(hwnd, effect),
        Later::DragOut(path) => {
            // SAFETY: gives the mouse back before the drag takes it.
            unsafe {
                let _ = ReleaseCapture();
            }
            if drag::drag_out(hwnd, &path).is_err() {
                message(Some(hwnd), &format!("This file is no longer there:\n{path}"));
            }
        }
        Later::Menu => next = menu(hwnd),
        Later::Message(text) => message(Some(hwnd), &text),
        Later::AppBar(add) => app_bar(hwnd, add),
        Later::Offer => offer_update(hwnd),
        // SAFETY: our own window. The message loop ends, and `run` starts the new version.
        Later::Restart => unsafe {
            let _ = DestroyWindow(root());
        },
    }
    with(|i| i.busy = false);
    if let Some(next) = next {
        run_later(hwnd, next);
    }
}

fn offer_update(hwnd: HWND) {
    let Some(offer) = with(|i| i.offer.clone().filter(|_| !i.updating)).flatten() else {
        return;
    };
    let question = format!(
        "Install version {}?\n\n{}\n\nJazeera Notch restarts by itself. Everything you set \
         and saved stays.",
        offer.version, offer.notes
    );
    // The answer can take a while, so look again before starting.
    if confirm(hwnd, &question) && with(|i| !std::mem::replace(&mut i.updating, true)) == Some(true) {
        update::fetch(Notify::new(root()));
    }
}

fn do_effect(hwnd: HWND, effect: Effect) {
    match effect {
        Effect::Copy(text) => {
            let _ = clipboard::write(hwnd, &text);
        }
        Effect::OpenUrl(target) => open(hwnd, &target),
        Effect::OpenFile(target) => {
            if Path::new(&target).exists() {
                open(hwnd, &target);
            } else {
                message(Some(hwnd), &format!("This file is no longer there:\n{target}"));
            }
        }
        Effect::ShowWindow(target) => bring_up(window(target)),
        Effect::Answer {
            hook,
            answer,
            window: session,
        } => {
            // For example because the session runs as administrator.
            if !claude::send(window(hook), &answer.encode()) {
                if session != 0 {
                    bring_up(window(session));
                }
                message(
                    Some(hwnd),
                    "Your answer did not arrive. Please answer in the session's own window.",
                );
            }
        }
        Effect::Update => offer_update(hwnd),
        Effect::FindProfile => thumbs::choose_profile(Notify::new(root())),
        Effect::CheckUpdate => update::look(Notify::new(root()), true),
        Effect::PickPicture => {
            if let Some(Later::Message(text)) = with(|i| i.save()).flatten() {
                message(Some(hwnd), &text);
            }
            thumbs::choose_picture(Notify::new(root()));
        }
        // Handled before it gets here.
        Effect::Connect(..) | Effect::ForgetProfile(..) => {}
        Effect::Previous | Effect::PlayPause | Effect::Next | Effect::Save | Effect::Startup => {}
        Effect::Mute | Effect::Deafen | Effect::Leave | Effect::ShowPeople => {}
    }
}

fn window(handle: u64) -> HWND {
    HWND(handle as usize as *mut _)
}

fn bring_up(target: HWND) {
    // SAFETY: a stale handle makes these calls fail, nothing more.
    unsafe {
        if IsIconic(target).as_bool() {
            let _ = ShowWindow(target, SW_RESTORE);
        }
        let _ = SetForegroundWindow(target);
    }
}

fn open(hwnd: HWND, target: &str) {
    // SAFETY: the string lives until the call returns.
    unsafe {
        ShellExecuteW(
            Some(hwnd),
            w!("open"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

fn menu(hwnd: HWND) -> Option<Later> {
    let updating = with(|i| i.updating)?;
    let offered = with(|i| i.offer.as_ref().map(|o| o.version.clone())).flatten();
    let update_text = HSTRING::from(match &offered {
        _ if updating => "Updating...".into(),
        Some(version) => format!("Update to {version}..."),
        None => format!("Check for updates (this is {})", update::CURRENT),
    });
    // SAFETY: the menu is ours and destroyed after use.
    let chosen = unsafe {
        let menu = CreatePopupMenu().ok()?;
        let add = |id: usize, text: PCWSTR| {
            let _ = AppendMenuW(menu, MF_STRING, id, text);
        };
        add(MENU_CLEAR, w!("Clear clipboard history"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let state = if updating { MF_GRAYED } else { MF_ENABLED };
        let _ = AppendMenuW(menu, MF_STRING | state, MENU_UPDATE, &update_text);
        add(MENU_QUIT, w!("Quit Jazeera Notch"));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this the menu would not close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        chosen.0 as usize
    };
    match chosen {
        MENU_CLEAR => with(|i| {
            i.state.clear_clips();
            i.update();
            i.save()
        })
        .flatten(),
        MENU_UPDATE if offered.is_some() => Some(Later::Offer),
        MENU_UPDATE => {
            update::look(Notify::new(root()), true);
            None
        }
        MENU_QUIT => {
            // SAFETY: our own window.
            unsafe {
                let _ = DestroyWindow(root());
            }
            None
        }
        _ => None,
    }
}

/// Connects or disconnects a profile. The settings show the result, so there is only
/// something to say if it did not work.
fn connect(agent: Agent, file: &Path, add: bool) -> Option<Later> {
    let result = claude::change(file, agent, add);
    with(|i| {
        i.find_connections();
        i.update();
    });
    let error = result.err()?;
    Some(Later::Message(format!(
        "This file was left as it was:\n\n{}\n\n{error}",
        file.display()
    )))
}

/// Takes the keyboard when somebody begins to write, and gives it back afterwards.
fn move_keyboard(hwnd: HWND) {
    thread_local! {
        /// Who had the keyboard, for as long as we have it.
        static BEFORE: Cell<Option<isize>> = const { Cell::new(None) };
    }
    let writing = at(hwnd, |i| i.state.writing()) == Some(true);
    if writing == BEFORE.get().is_some() {
        return;
    }
    // SAFETY: plain calls. They send messages to our window, so it is not borrowed now.
    unsafe {
        let front = GetForegroundWindow();
        if writing {
            BEFORE.set(Some(front.0 as isize));
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        } else if let Some(before) = BEFORE.take().filter(|_| front == hwnd) {
            let _ = SetForegroundWindow(HWND(before as *mut _));
        }
    }
}

/// Where the pointer is on the screens.
fn cursor() -> Option<POINT> {
    let mut p = POINT::default();
    // SAFETY: fills in a local.
    unsafe { GetCursorPos(&mut p) }.ok().map(|_| p)
}

/// Whether the left button has gone down since the last time somebody asked.
fn has_clicked() -> bool {
    // SAFETY: plain call.
    unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) != 0 }
}

fn point(l: LPARAM) -> POINT {
    POINT {
        x: (l.0 & 0xffff) as i16 as i32,
        y: ((l.0 >> 16) & 0xffff) as i16 as i32,
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut handled = LRESULT(0);
    let later = match msg {
        WM_TIMER => {
            let later = at(hwnd, |i| i.timer_fired(wp.0)).flatten();
            // The card with the field may have gone.
            move_keyboard(hwnd);
            later
        }
        WM_MOUSEMOVE => at(hwnd, |i| i.mouse_move(point(lp), wp.0 & 1 != 0)).flatten(),
        WM_LBUTTONDOWN => {
            at(hwnd, |i| {
                let p = point(lp);
                i.press(p);
            });
            // SAFETY: our own window.
            unsafe { SetCapture(hwnd) };
            None
        }
        WM_LBUTTONUP => {
            // Before the capture ends, because that ends a drag too.
            let later = at(hwnd, |i| i.click(point(lp))).flatten();
            // SAFETY: undoes the capture above.
            unsafe {
                let _ = ReleaseCapture();
            }
            move_keyboard(hwnd);
            later
        }
        WM_CHAR => {
            let later = at(hwnd, |i| i.typed(wp.0 as u16)).flatten();
            move_keyboard(hwnd);
            later
        }
        WM_KEYDOWN => {
            let edit = match VIRTUAL_KEY(wp.0 as u16) {
                VK_LEFT => Some(Edit::Left),
                VK_RIGHT => Some(Edit::Right),
                VK_HOME => Some(Edit::Home),
                VK_END => Some(Edit::End),
                VK_DELETE => Some(Edit::Delete),
                _ => None,
            };
            if let Some(edit) = edit {
                at(hwnd, |i| {
                    i.state.edit(edit);
                    i.update();
                });
            }
            None
        }
        WM_KILLFOCUS => {
            // Windows may take the focus for a moment while it gives it to us.
            // SAFETY: our own window.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_UNFOCUSED, WPARAM(0), LPARAM(0));
            }
            None
        }
        // SAFETY: plain call.
        WM_UNFOCUSED if unsafe { GetFocus() } != hwnd => {
            let later = at(hwnd, Island::stop_writing).flatten();
            move_keyboard(hwnd);
            later
        }
        notices::WM_NOTICE => {
            at(hwnd, Island::listen);
            None
        }
        WM_RBUTTONUP => Some(Later::Menu),
        WM_MOUSEWHEEL => {
            at(hwnd, |i| {
                let notches = ((wp.0 >> 16) as i16).signum() as i32;
                i.state.scroll_by(-notches);
                i.update();
            });
            None
        }
        WM_MOUSEACTIVATE => {
            handled = LRESULT(MA_NOACTIVATE as isize);
            None
        }
        WM_CLIPBOARDUPDATE => {
            at(hwnd, |i| {
                i.clipboard_tries = 0;
                i.read_clipboard();
            });
            None
        }
        WM_POWERBROADCAST => {
            handled = LRESULT(1);
            let mut setting = None;
            if wp.0 as u32 == PBT_POWERSETTINGCHANGE {
                // SAFETY: with this event the pointer is to such a setting, or null.
                setting = unsafe { (lp.0 as *const POWERBROADCAST_SETTING).as_ref() };
            }
            at(hwnd, |i| match setting {
                Some(s) if s.PowerSetting == GUID_DEVICE_POWER_POLICY_VIDEO_BRIGHTNESS => {
                    i.set_brightness(s.Data[0]);
                }
                _ if i.state.features.on(Feature::Devices) => i.read_power(),
                _ => {}
            });
            None
        }
        WM_HOTKEY => {
            let later = at(hwnd, |i| i.key_pressed(wp.0)).flatten();
            move_keyboard(hwnd);
            later
        }
        privacy::WM_SENSOR => {
            at(hwnd, |i| {
                i.look_at_sensors(Some(wp.0));
                i.update();
            });
            None
        }
        WM_TIMECHANGE => {
            at(hwnd, |i| {
                i.state.utc_offset_minutes = utc_offset_minutes();
                i.update();
            });
            None
        }
        WM_SETTINGCHANGE => {
            at(hwnd, |i| {
                i.animate = animations_on();
                i.update();
            });
            None
        }
        WM_CAPTURECHANGED => {
            at(hwnd, |i| i.dragging = None);
            None
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            at(hwnd, |i| {
                i.find_screens();
                i.update();
            });
            None
        }
        WM_APPBAR if wp.0 as u32 == ABN_FULLSCREENAPP => {
            at(hwnd, |i| i.set_fullscreen(lp.0 != 0));
            None
        }
        WM_COPYDATA => {
            // SAFETY: this is such a message.
            let text = unsafe { claude::received(lp) };
            if let Some(event) = text.as_deref().and_then(Event::decode) {
                let shown = at(hwnd, |i| {
                    if !i.state.features.on(Feature::Assistants) {
                        return false;
                    }
                    // SAFETY: plain call.
                    let front = unsafe { GetForegroundWindow() }.0 as usize as u64;
                    let in_view = event.window != 0 && event.window == front;
                    let hook = event.reply;
                    i.state.claude(event, now(), in_view);
                    i.update();
                    if hook != 0 && !i.hooks.contains(&hook) {
                        // Nobody is going to answer it.
                        // SAFETY: a stale handle makes this call fail, nothing more.
                        unsafe {
                            let _ = PostMessageW(Some(window(hook)), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    true
                });
                handled = LRESULT((shown == Some(true)) as isize);
            }
            None
        }
        WM_UI_EVENT => {
            // SAFETY: `Notify::send` made this box and gave it away.
            let event = unsafe { Box::from_raw(lp.0 as *mut UiEvent) };
            at(hwnd, |i| i.ui_event(*event)).flatten()
        }
        WM_RETIRE => {
            // SAFETY: undoes what `make_window` did.
            unsafe {
                let _ = RevokeDragDrop(hwnd);
                let _ = DestroyWindow(hwnd);
            }
            None
        }
        WM_ENDSESSION if hwnd == root() && wp.0 != 0 => {
            with(Island::finish);
            None
        }
        WM_DESTROY if hwnd == root() => {
            with(Island::finish);
            // SAFETY: undoes what `start` registered.
            unsafe {
                let _ = RevokeDragDrop(hwnd);
                PostQuitMessage(0);
            }
            Some(Later::AppBar(false))
        }
        // SAFETY: everything else is Windows' business.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    };
    if let Some(later) = later {
        run_later(hwnd, later);
    }
    handled
}
