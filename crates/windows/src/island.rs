//! The island's window: input, timers, animation and the right-click menu.

use crate::calendar::{self, now, utc_offset_minutes};
use crate::settings::Settings;
use crate::surface::Surface;
use crate::system::{self, Notify, Request, UiEvent, WM_UI_EVENT};
use crate::text::Gdi;
use crate::{claude, clipboard, drag};
use island_core::claude::Event;
use island_core::state::{Action, Effect, Page, Shape, State};
use island_core::view::{Frame, Lines, draw, size, targets};
use std::cell::RefCell;
use std::sync::mpsc::Sender;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, COPYDATASTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, OleInitialize, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, RegisterPowerSettingNotification, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

pub const CLASS: PCWSTR = w!("NotchIslandWindow");
const TITLE: PCWSTR = w!("Notch Island");

const WM_APPBAR: u32 = WM_APP + 2;

const TIMER_ANIMATE: usize = 1;
const TIMER_HOVER: usize = 2;
const TIMER_CHANGE: usize = 3;
const TIMER_CALENDAR: usize = 4;
const TIMER_CLIPBOARD: usize = 5;

const ANIMATION_SECONDS: f32 = 0.22;
/// Passing over the island on the way to a window's title bar must not open it.
const HOVER_DELAY_MS: u32 = 130;
const HOVER_CHECK_MS: u32 = 120;
const CALENDAR_MS: u32 = 10 * 60 * 1000;

const MENU_CLAUDE: usize = 1;
const MENU_CALENDAR: usize = 2;
const MENU_CALENDAR_OFF: usize = 3;
const MENU_CLEAR: usize = 4;
const MENU_QUIT: usize = 5;

struct Animation {
    from: (f32, f32),
    started: Instant,
}

struct Island {
    hwnd: HWND,
    state: State,
    calendar: Option<String>,
    system: Sender<Request>,
    lines: Lines<Gdi>,
    surface: Option<Surface>,
    shape: Shape,
    animation: Option<Animation>,
    /// The size on screen now, in logical units.
    size: (f32, f32),
    scale: f32,
    pointer: Option<Action>,
    /// What the left button went down on, and where.
    pressed: Option<(Action, POINT)>,
    hover_pending: bool,
    /// A menu, message or drag of our own is open, so the pointer may wander.
    busy: bool,
    fullscreen: bool,
    clipboard_tries: u32,
}

/// Work that runs its own message loop or calls into other programs, and so must
/// wait until the island is no longer borrowed.
enum Later {
    Do(Effect),
    DragOut(String),
    Menu,
    Message(String),
    AppBar(bool),
}

thread_local! {
    static ISLAND: RefCell<Option<Island>> = const { RefCell::new(None) };
}

/// Runs `f` on the island. Returns `None` if it does not exist or is in use.
fn with<T>(f: impl FnOnce(&mut Island) -> T) -> Option<T> {
    ISLAND.with(|i| i.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn find_island() -> Option<HWND> {
    // SAFETY: plain call.
    unsafe { FindWindowW(CLASS, None).ok() }
}

pub fn run() {
    if find_island().is_some() {
        return;
    }
    if let Err(e) = start() {
        message(None, &format!("The island could not start.\n\n{}", e.message()));
    }
}

fn start() -> Result<()> {
    // SAFETY: the usual setup of a window and its message loop, on one thread.
    unsafe {
        OleInitialize(None)?;
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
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

        let settings = Settings::load();
        let notify = Notify::new(hwnd);
        let mut state = State::default();
        state.utc_offset_minutes = utc_offset_minutes();
        state.shelf = settings.shelf;
        let island = Island {
            hwnd,
            state,
            calendar: settings.calendar,
            system: system::start(notify),
            lines: Lines::new(Gdi),
            surface: None,
            shape: Shape::Rest,
            animation: None,
            size: size(Shape::Rest),
            scale: GetDpiForWindow(hwnd) as f32 / 96.0,
            pointer: None,
            pressed: None,
            hover_pending: false,
            busy: false,
            fullscreen: false,
            clipboard_tries: 0,
        };
        let has_calendar = island.calendar.is_some();
        ISLAND.set(Some(island));

        RegisterDragDrop(hwnd, &IDropTarget::from(drag::Target))?;
        AddClipboardFormatListener(hwnd)?;
        for setting in [GUID_BATTERY_PERCENTAGE_REMAINING, GUID_ACDC_POWER_SOURCE] {
            let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), &setting, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
        app_bar(hwnd, true);
        with(Island::update);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if has_calendar {
            calendar::refresh(notify, false);
            SetTimer(Some(hwnd), TIMER_CALENDAR, CALENDAR_MS, None);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    Ok(())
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
    fn timer(&self, id: usize, ms: u32) {
        // SAFETY: a timer on our own window.
        unsafe { SetTimer(Some(self.hwnd), id, ms, None) };
    }

    fn stop_timer(&self, id: usize) {
        // SAFETY: as above. Stopping a timer that is not running does nothing.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
    }

    /// The pointer relative to the island's top left corner, in logical units.
    fn pointer_position(&self) -> Option<(f32, f32)> {
        let mut p = POINT::default();
        // SAFETY: both calls fill in a local.
        unsafe {
            GetCursorPos(&mut p).ok()?;
            if !ScreenToClient(self.hwnd, &mut p).as_bool() {
                return None;
            }
        }
        Some(self.to_logical(p))
    }

    fn to_logical(&self, p: POINT) -> (f32, f32) {
        let width = self.surface.as_ref().map_or(0, |s| s.w) as f32 / self.scale;
        (
            p.x as f32 / self.scale - (width - size(self.shape).0) / 2.0,
            p.y as f32 / self.scale,
        )
    }

    fn pointer_inside(&self) -> bool {
        let (w, h) = size(self.shape);
        // The top edge of the screen counts as inside.
        self.pointer_position()
            .is_some_and(|(x, y)| x >= 0.0 && x < w && y > -1.0 && y < h)
    }

    fn action_at(&self, (x, y): (f32, f32)) -> Option<Action> {
        targets(self.shape)
            .into_iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, a)| a)
    }

    /// Brings the window in line with the state. Call it after every change.
    fn update(&mut self) {
        let now = now();
        self.state.tick(now);
        let shape = self.state.shape(now);
        if shape != self.shape {
            self.shape = shape;
            self.animation = Some(Animation {
                from: self.size,
                started: Instant::now(),
            });
            self.timer(TIMER_ANIMATE, 10);
            // The text of the old shape is not needed again soon.
            self.lines.clear();
            self.pointer = self.pointer_position().and_then(|p| self.action_at(p));
        }
        match self.state.next_change(now) {
            // Counting from the wall clock, so a minute late at most after sleep.
            Some(at) => self.timer(TIMER_CHANGE, (at - now).clamp(10, 60 * 60 * 1000) as u32),
            None => self.stop_timer(TIMER_CHANGE),
        }
        self.paint(now);
    }

    fn paint(&mut self, now: u64) {
        let full = size(self.shape);
        let mut fade = 1.0;
        let mut room = full;
        if let Some(a) = &self.animation {
            let t = (a.started.elapsed().as_secs_f32() / ANIMATION_SECONDS).min(1.0);
            let eased = 1.0 - (1.0 - t).powi(3);
            let mix = |from: f32, to: f32| from + (to - from) * eased;
            self.size = (mix(a.from.0, full.0), mix(a.from.1, full.1));
            room = (full.0.max(a.from.0), full.1.max(a.from.1));
            fade = t;
            if t >= 1.0 {
                self.animation = None;
                self.size = full;
                room = full;
                self.stop_timer(TIMER_ANIMATE);
            }
        }

        // The bitmap is only ever as large as the current shape needs.
        // SAFETY: plain call.
        let screen = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let mut w = (room.0 * self.scale).ceil() as i32;
        w += (w ^ screen) & 1; // An exact middle keeps the edges sharp.
        let h = (room.1 * self.scale).ceil() as i32;
        if self.surface.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
            self.surface = Surface::new(w, h).ok();
        }
        let Some(surface) = &mut self.surface else { return };
        let frame = Frame {
            shape: self.shape,
            size: self.size,
            fade,
            scale: self.scale,
            pointer: self.pointer,
            now,
        };
        draw(&self.state, &frame, &mut self.lines, &mut surface.canvas());
        let _ = surface.present(self.hwnd, (screen - w) / 2);
    }

    fn set_hovered(&mut self, hovered: bool) {
        self.hover_pending = false;
        self.state.hovered = hovered;
        if hovered {
            self.timer(TIMER_HOVER, HOVER_CHECK_MS);
        } else {
            self.stop_timer(TIMER_HOVER);
            self.pointer = None;
            self.pressed = None;
        }
        self.update();
    }

    fn mouse_move(&mut self, p: POINT, left_down: bool) -> Option<Later> {
        if !self.state.hovered && !self.hover_pending && !self.busy {
            self.hover_pending = true;
            self.timer(TIMER_HOVER, HOVER_DELAY_MS);
        }
        if let (Some((Action::ShelfOpen(row), from)), true) = (self.pressed, left_down) {
            // SAFETY: plain calls.
            let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
            if (p.x - from.x).abs() > dx || (p.y - from.y).abs() > dy {
                self.pressed = None;
                return self.state.file(row).cloned().map(Later::DragOut);
            }
        }
        let action = self.action_at(self.to_logical(p));
        if action != self.pointer {
            self.pointer = action;
            self.paint(now());
        }
        None
    }

    fn click(&mut self, p: POINT) -> Option<Later> {
        let (pressed, _) = self.pressed.take()?;
        if self.action_at(self.to_logical(p)) != Some(pressed) {
            return None;
        }
        let effect = self.state.act(pressed, now());
        self.update();
        match effect? {
            Effect::Previous => self.request(Request::Previous),
            Effect::PlayPause => self.request(Request::PlayPause),
            Effect::Next => self.request(Request::Next),
            Effect::SaveShelf => return self.save(),
            other => return Some(Later::Do(other)),
        }
        None
    }

    fn request(&self, request: Request) {
        let _ = self.system.send(request);
    }

    fn save(&self) -> Option<Later> {
        let settings = Settings {
            shelf: self.state.shelf.clone(),
            calendar: self.calendar.clone(),
        };
        let error = settings.save().err()?;
        Some(Later::Message(format!(
            "The settings could not be saved.\n\n{error}"
        )))
    }

    fn timer_fired(&mut self, id: usize) -> Option<Later> {
        match id {
            TIMER_ANIMATE => self.paint(now()),
            TIMER_CHANGE => self.update(),
            TIMER_CLIPBOARD => {
                self.stop_timer(TIMER_CLIPBOARD);
                self.read_clipboard();
            }
            TIMER_CALENDAR => {
                self.state.utc_offset_minutes = utc_offset_minutes();
                calendar::refresh(Notify::new(self.hwnd), false);
            }
            TIMER_HOVER if self.busy => {}
            TIMER_HOVER => {
                let inside = self.pointer_inside();
                if inside && self.hover_pending {
                    self.set_hovered(true);
                } else if !inside {
                    self.set_hovered(false);
                }
            }
            _ => {}
        }
        None
    }

    fn read_clipboard(&mut self) {
        let is_calendar = |text: &str| self.calendar.is_some() && calendar::clean_link(text) == self.calendar;
        match clipboard::read(self.hwnd, false) {
            Ok(Some(text)) if !is_calendar(&text) => {
                self.state.add_clip(text);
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
        match event {
            UiEvent::Track(track) => self.state.track = track,
            UiEvent::Art(art) => self.state.art = art,
            UiEvent::DeviceConnected { name, battery } => self.state.device_connected(&name, battery, now()),
            UiEvent::DeviceDisconnected { name } => self.state.device_disconnected(&name, now()),
            UiEvent::DeviceLow { name, battery } => self.state.device_low(&name, battery, now()),
            UiEvent::Meetings { result: Ok(_), .. } if self.calendar.is_none() => {}
            UiEvent::Meetings {
                result: Ok(meetings),
                asked,
            } => {
                if asked {
                    let next = match meetings.first() {
                        Some(m) => format!("Next: {}, {}.", m.title, self.state.when(m.start, now())),
                        None => "Nothing is planned in the next day and a half.".into(),
                    };
                    later = Some(Later::Message(format!("Your calendar is connected.\n\n{next}")));
                }
                self.state.set_meetings(meetings);
            }
            // Without a network the last known meetings are still the best guess.
            UiEvent::Meetings {
                result: Err(reason),
                asked: true,
            } => {
                self.calendar = None;
                self.stop_timer(TIMER_CALENDAR);
                self.save();
                later = Some(Later::Message(format!(
                    "The calendar could not be read: {reason}\n\nThe link was not kept."
                )));
            }
            UiEvent::Meetings { .. } => {}
        }
        self.update();
        later
    }

    fn set_calendar(&mut self, link: Option<String>) -> Option<Later> {
        self.calendar = link;
        self.state.set_meetings(Vec::new());
        match &self.calendar {
            Some(link) => {
                // The link is a secret, so it does not belong in the history.
                self.state
                    .clips
                    .retain(|c| calendar::clean_link(c).as_ref() != Some(link));
                self.timer(TIMER_CALENDAR, CALENDAR_MS);
            }
            None => self.stop_timer(TIMER_CALENDAR),
        }
        let failed = self.save();
        if failed.is_none() && self.calendar.is_some() {
            calendar::refresh(Notify::new(self.hwnd), true);
        }
        self.update();
        failed
    }

    fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
        // SAFETY: our own window.
        unsafe {
            let _ = ShowWindow(self.hwnd, if fullscreen { SW_HIDE } else { SW_SHOWNOACTIVATE });
        }
    }
}

// What the drop target needs. It runs on the window's thread.

/// Returns whether the island accepts the drag.
pub fn drag_over(inside: bool) -> bool {
    with(|i| {
        // A file from the shelf is already here.
        let accept = inside && !i.busy;
        i.state.dragging = accept;
        if accept {
            i.state.show(Page::Shelf);
        }
        i.update();
        accept
    })
    .unwrap_or(false)
}

pub fn is_dragging() -> bool {
    with(|i| i.state.dragging).unwrap_or(false)
}

pub fn dropped(paths: Vec<String>) {
    let later = with(|i| {
        i.state.add_files(paths);
        i.set_hovered(true);
        i.save()
    });
    if let Some((hwnd, later)) = with(|i| i.hwnd).zip(later.flatten()) {
        run_later(hwnd, later);
    }
}

fn run_later(hwnd: HWND, later: Later) {
    with(|i| i.busy = true);
    let mut next = None;
    match later {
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
    }
    with(|i| i.busy = false);
    if let Some(next) = next {
        run_later(hwnd, next);
    }
}

fn do_effect(hwnd: HWND, effect: Effect) {
    match effect {
        Effect::Copy(text) => {
            let _ = clipboard::write(hwnd, &text);
        }
        Effect::OpenUrl(target) => open(hwnd, &target),
        Effect::OpenFile(target) => {
            if std::path::Path::new(&target).exists() {
                open(hwnd, &target);
            } else {
                message(Some(hwnd), &format!("This file is no longer there:\n{target}"));
            }
        }
        Effect::ShowWindow(target) => {
            let target = HWND(target as usize as *mut _);
            // SAFETY: a stale handle makes these calls fail, nothing more.
            unsafe {
                if IsIconic(target).as_bool() {
                    let _ = ShowWindow(target, SW_RESTORE);
                }
                let _ = SetForegroundWindow(target);
            }
        }
        // Handled where the click was.
        Effect::Previous | Effect::PlayPause | Effect::Next | Effect::SaveShelf => {}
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
    let files = claude::settings_files();
    let connected = claude::connected(&files);
    let has_calendar = with(|i| i.calendar.is_some())?;
    // SAFETY: the menu is ours and destroyed after use.
    let chosen = unsafe {
        let menu = CreatePopupMenu().ok()?;
        let add = |id: usize, text: PCWSTR| {
            let _ = AppendMenuW(menu, MF_STRING, id, text);
        };
        if connected {
            add(MENU_CLAUDE, w!("Disconnect Claude Code"));
        } else {
            add(MENU_CLAUDE, w!("Connect Claude Code..."));
        }
        add(MENU_CALENDAR, w!("Use the calendar link I copied"));
        if has_calendar {
            add(MENU_CALENDAR_OFF, w!("Remove calendar"));
        }
        add(MENU_CLEAR, w!("Clear clipboard history"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        add(MENU_QUIT, w!("Quit"));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this the menu would not close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        chosen.0 as usize
    };
    match chosen {
        MENU_CLAUDE => connect_claude(hwnd, &files, !connected),
        MENU_CALENDAR => {
            let link = clipboard::read(hwnd, true).ok().flatten();
            let Some(link) = link.as_deref().and_then(calendar::clean_link) else {
                return Some(Later::Message(
                    "Copy your calendar's private iCal link first, then choose this again.\n\n\
                     Google Calendar: Settings, your calendar, \"Secret address in iCal format\".\n\
                     Outlook: Settings, Shared calendars, Publish a calendar, the ICS link."
                        .into(),
                ));
            };
            with(|i| i.set_calendar(Some(link))).flatten()
        }
        MENU_CALENDAR_OFF => with(|i| i.set_calendar(None)).flatten(),
        MENU_CLEAR => {
            with(|i| {
                i.state.clear_clips();
                i.update();
            });
            None
        }
        MENU_QUIT => {
            // SAFETY: our own window.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            None
        }
        _ => None,
    }
}

fn connect_claude(hwnd: HWND, files: &[std::path::PathBuf], add: bool) -> Option<Later> {
    let list: String = files.iter().map(|f| format!("\n{}", f.display())).collect();
    let question = format!(
        "This adds the island to Claude Code's hooks, so it can tell you when Claude needs you. \
         It changes these files and keeps a copy of each one:\n{list}\n\n\
         Sessions that are already open may need a restart."
    );
    if add && !confirm(hwnd, &question) {
        return None;
    }
    let errors: String = files
        .iter()
        .filter_map(|f| {
            claude::change(f, add)
                .err()
                .map(|e| format!("\n{}: {e}", f.display()))
        })
        .collect();
    let text = match (errors.is_empty(), add) {
        (false, _) => format!("These files were left as they were:\n{errors}"),
        (true, true) => "Claude Code is connected.".into(),
        (true, false) => "Claude Code is disconnected.".into(),
    };
    Some(Later::Message(text))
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
        WM_TIMER => with(|i| i.timer_fired(wp.0)).flatten(),
        WM_MOUSEMOVE => with(|i| i.mouse_move(point(lp), wp.0 & 1 != 0)).flatten(),
        WM_LBUTTONDOWN => {
            with(|i| {
                let p = point(lp);
                i.pressed = i.action_at(i.to_logical(p)).map(|a| (a, p));
            });
            // SAFETY: our own window.
            unsafe { SetCapture(hwnd) };
            None
        }
        WM_LBUTTONUP => {
            // SAFETY: undoes the capture above.
            unsafe {
                let _ = ReleaseCapture();
            }
            with(|i| i.click(point(lp))).flatten()
        }
        WM_RBUTTONUP => Some(Later::Menu),
        WM_MOUSEWHEEL => {
            with(|i| {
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
            with(|i| {
                i.clipboard_tries = 0;
                i.read_clipboard();
            });
            None
        }
        WM_POWERBROADCAST => {
            handled = LRESULT(1);
            with(Island::read_power);
            None
        }
        WM_TIMECHANGE => {
            with(|i| {
                i.state.utc_offset_minutes = utc_offset_minutes();
                i.update();
            });
            None
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with(|i| {
                // SAFETY: our own window.
                i.scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
                i.lines.clear();
                i.update();
            });
            None
        }
        WM_APPBAR if wp.0 as u32 == ABN_FULLSCREENAPP => {
            with(|i| i.set_fullscreen(lp.0 != 0));
            None
        }
        WM_COPYDATA => {
            // SAFETY: Windows copied the sender's data into our process for the
            // length of this message. It is checked before it is used.
            let text = unsafe {
                let data = &*(lp.0 as *const COPYDATASTRUCT);
                (data.dwData == claude::COPY_ID && !data.lpData.is_null() && data.cbData < 64 * 1024).then(
                    || {
                        let bytes =
                            std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize);
                        String::from_utf8_lossy(bytes).into_owned()
                    },
                )
            };
            if let Some(event) = text.as_deref().and_then(Event::decode) {
                with(|i| {
                    // SAFETY: plain call.
                    let front = unsafe { GetForegroundWindow() }.0 as usize as u64;
                    let in_view = event.window != 0 && event.window == front;
                    i.state.claude(event, now(), in_view);
                    i.update();
                });
                handled = LRESULT(1);
            }
            None
        }
        WM_UI_EVENT => {
            // SAFETY: `Notify::send` made this box and gave it away.
            let event = unsafe { Box::from_raw(lp.0 as *mut UiEvent) };
            with(|i| i.ui_event(*event)).flatten()
        }
        WM_DESTROY => {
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
