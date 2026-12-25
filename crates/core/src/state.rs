//! What the island knows, and which of its shapes that calls for.
//! Every time is Unix time in milliseconds and is passed in.

use crate::calendar::Meeting;
use crate::canvas::Image;
use crate::claude::{Event, Kind};

const SECOND: u64 = 1_000;
const MINUTE: u64 = 60 * SECOND;
/// How long a new alert stays open before it shrinks to a reminder.
const OPEN_FOR: u64 = 8 * SECOND;
/// How long before a meeting the island opens.
const REMIND_BEFORE: u64 = 5 * MINUTE;
/// How long before a meeting the closed island mentions it.
const MENTION_BEFORE: u64 = 15 * MINUTE;
/// How long the "join" reminders stay useful after a meeting has started.
const JOIN_AFTER: u64 = 2 * MINUTE;
const BREAK_MINUTES: u64 = 5;

/// Clipboard history limits. Together they bound the memory it can take.
const CLIP_COUNT: usize = 20;
const CLIP_BYTES: usize = 64 * 1024;
const CLIP_TOTAL_BYTES: usize = 256 * 1024;
const SHELF_COUNT: usize = 40;

pub const SHELF_ROWS: usize = 4;
pub const CLIP_ROWS: usize = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_previous: bool,
    pub can_next: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    /// Somebody has to do something.
    Ask,
    Good,
    Info,
    Bad,
}

/// What an alert is about, which decides what clicking it does.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Claude(Event),
    Meeting(Option<String>),
    Focus,
    Power,
    Device(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub source: Source,
    pub title: String,
    pub detail: String,
    pub tone: Tone,
    /// Removed on its own at this time.
    pub expires: Option<u64>,
}

impl Alert {
    /// Higher is shown first. A finished session must not cover a request that
    /// still needs an answer, while short notices may.
    fn priority(&self) -> u8 {
        match &self.source {
            Source::Claude(e) if e.kind == Kind::Finished => 0,
            Source::Claude(_) => 1,
            _ => 2,
        }
    }

    fn session(&self) -> Option<&Event> {
        match &self.source {
            Source::Claude(e) => Some(e),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Page {
    #[default]
    Home,
    Shelf,
    Clipboard,
    Focus,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Previous,
    PlayPause,
    Next,
    OpenAlert,
    DismissAlert,
    Join,
    Show(Page),
    /// Rows are counted from the top of the visible list.
    ShelfOpen(usize),
    ShelfRemove(usize),
    ClipCopy(usize),
    FocusToggle,
    FocusReset,
    FocusShorter,
    FocusLonger,
}

/// Things only the platform can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Previous,
    PlayPause,
    Next,
    ShowWindow(u64),
    OpenUrl(String),
    OpenFile(String),
    Copy(String),
    SaveShelf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub page: Page,
    /// List rows shown, or 0 when the page has no list or an empty one.
    pub rows: usize,
    pub meeting: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shape {
    /// A thin handle on the edge of the screen.
    #[default]
    Rest,
    MusicChip,
    AlertChip,
    MeetingChip,
    FocusChip,
    Open {
        alert: bool,
        body: Option<Body>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Run {
    Stopped,
    Running { ends: u64 },
    Paused { left: u64 },
}

pub struct Focus {
    pub on_break: bool,
    pub minutes: u64,
    pub run: Run,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            on_break: false,
            minutes: 25,
            run: Run::Stopped,
        }
    }
}

impl Focus {
    fn length(&self) -> u64 {
        MINUTE
            * if self.on_break {
                BREAK_MINUTES
            } else {
                self.minutes
            }
    }

    pub fn left(&self, now: u64) -> u64 {
        match self.run {
            Run::Stopped => self.length(),
            Run::Running { ends } => ends.saturating_sub(now),
            Run::Paused { left } => left,
        }
    }

    fn toggle(&mut self, now: u64) {
        self.run = match self.run {
            Run::Running { ends } => Run::Paused {
                left: ends.saturating_sub(now),
            },
            _ => Run::Running {
                ends: now + self.left(now),
            },
        };
    }
}

#[derive(Default)]
pub struct State {
    pub track: Option<Track>,
    pub art: Option<Image>,
    pub alerts: Vec<Alert>,
    pub page: Page,
    /// The pointer is on the island.
    pub hovered: bool,
    /// Files are being dragged over the island.
    pub dragging: bool,
    pub shelf: Vec<String>,
    pub clips: Vec<String>,
    pub focus: Focus,
    /// Battery charge in percent and whether it is plugged in, on a computer with a battery.
    pub power: Option<(u8, bool)>,
    /// This computer's offset from UTC, for showing times.
    pub utc_offset_minutes: i64,
    meetings: Vec<Meeting>,
    /// Meetings already announced, by start time and title.
    announced: Vec<(u64, String)>,
    scroll: usize,
    open_until: u64,
}

impl State {
    /// The alert on show.
    pub fn alert(&self) -> Option<&Alert> {
        self.alerts.last()
    }

    /// How many Claude sessions are waiting for somebody.
    pub fn sessions_waiting(&self) -> usize {
        let mut sessions: Vec<_> = self
            .alerts
            .iter()
            .filter(|a| a.tone == Tone::Ask)
            .filter_map(|a| a.session().map(|e| &e.session))
            .collect();
        sessions.sort_unstable();
        sessions.dedup();
        sessions.len()
    }

    /// The next meeting that is still worth showing.
    pub fn meeting(&self, now: u64) -> Option<&Meeting> {
        // Someone in a long meeting cares about the one after it.
        let current = |m: &&Meeting| now < m.end && now < m.start + 15 * MINUTE;
        self.meetings.iter().find(current)
    }

    pub fn shape(&self, now: u64) -> Shape {
        let alert = !self.alerts.is_empty();
        if self.hovered || self.dragging {
            let rows = match self.page {
                Page::Shelf => self.shelf.len().min(SHELF_ROWS),
                Page::Clipboard => self.clips.len().min(CLIP_ROWS),
                _ => 0,
            };
            let meeting = self.page == Page::Home && self.meeting(now).is_some();
            let body = Some(Body {
                page: self.page,
                rows,
                meeting,
            });
            return Shape::Open { alert, body };
        }
        if alert && now < self.open_until {
            return Shape::Open { alert, body: None };
        }
        if alert {
            return Shape::AlertChip;
        }
        if matches!(self.focus.run, Run::Running { .. }) {
            return Shape::FocusChip;
        }
        let soon = |m: &Meeting| now + MENTION_BEFORE >= m.start && now < m.start + JOIN_AFTER;
        if self.meeting(now).is_some_and(soon) {
            return Shape::MeetingChip;
        }
        if self.track.as_ref().is_some_and(|t| t.playing) {
            return Shape::MusicChip;
        }
        Shape::Rest
    }

    fn push(&mut self, alert: Alert, now: u64, open_for: u64) {
        self.alerts.push(alert);
        self.alerts.sort_by_key(Alert::priority);
        self.open_until = self.open_until.max(now + open_for);
    }

    /// Applies a Claude event. `in_view` means the person is already looking at
    /// that session's window, so the alert starts small.
    pub fn claude(&mut self, event: Event, now: u64, in_view: bool) {
        let same = |a: &Alert| a.session().is_some_and(|e| e.session == event.session);
        let asks = |a: &Alert| {
            a.session()
                .is_some_and(|e| matches!(e.kind, Kind::Permission { .. }))
        };
        let (mut title, mut tone, mut fallback) = ("Claude needs you", Tone::Ask, "Waiting for your answer");
        let mut expires = None;
        match &event.kind {
            Kind::ToolRan { tool, key } => {
                let over = |e: &Event| match &e.kind {
                    Kind::Permission { tool: t, key: k } => t == tool && k == key,
                    // A general "waiting" alert is out of date once the session moves on.
                    kind => *kind == Kind::Waiting,
                };
                self.alerts
                    .retain(|a| !(same(a) && a.session().is_some_and(over)));
                return;
            }
            Kind::Cleared => {
                self.alerts.retain(|a| !same(a));
                return;
            }
            Kind::Finished => {
                self.alerts.retain(|a| !same(a));
                (title, tone, fallback) = ("Claude finished", Tone::Good, "Ready for your next message");
                expires = Some(now + OPEN_FOR);
            }
            Kind::Waiting => {
                // The permission request already on show says more.
                if self.alerts.iter().any(|a| same(a) && asks(a)) {
                    return;
                }
                self.alerts.retain(|a| !same(a));
            }
            Kind::Permission { .. } => {
                let repeated = |a: &Alert| a.session().is_some_and(|e| e.kind == event.kind);
                self.alerts.retain(|a| !same(a) || (asks(a) && !repeated(a)));
            }
        }
        let alert = Alert {
            title: match event.project.as_str() {
                "" => title.into(),
                project => format!("{title} · {project}"),
            },
            detail: if event.detail.is_empty() {
                fallback.into()
            } else {
                event.detail.clone()
            },
            tone,
            expires,
            source: Source::Claude(event),
        };
        self.push(alert, now, if in_view { 0 } else { OPEN_FOR });
    }

    fn notice(&mut self, source: Source, title: String, detail: &str, tone: Tone, now: u64, lasts: u64) {
        // A newer notice about the same thing replaces the older one.
        self.alerts.retain(|a| a.source != source);
        let alert = Alert {
            source,
            title,
            detail: detail.into(),
            tone,
            expires: Some(now + lasts),
        };
        self.push(alert, now, lasts.min(OPEN_FOR));
    }

    /// Takes a battery reading. Only changes that matter raise an alert.
    pub fn set_power(&mut self, power: Option<(u8, bool)>, now: u64) {
        let before = std::mem::replace(&mut self.power, power);
        let (Some((old, was_plugged)), Some((percent, plugged))) = (before, power) else {
            return;
        };
        let crossed = |limit: u8| old > limit && percent <= limit;
        let left = format!("{percent}% left");
        if plugged != was_plugged {
            let title = if plugged { "Charging" } else { "On battery" };
            let detail = if plugged {
                format!("{percent}% charged")
            } else {
                left
            };
            self.notice(Source::Power, title.into(), &detail, Tone::Info, now, 4 * SECOND);
        } else if !plugged && (crossed(20) || crossed(10)) {
            self.notice(
                Source::Power,
                "Battery low".into(),
                &left,
                Tone::Bad,
                now,
                12 * SECOND,
            );
        }
    }

    pub fn device_connected(&mut self, name: &str, battery: Option<u8>, now: u64) {
        let detail = battery.map_or("Connected".into(), |b| format!("Connected · {b}% battery"));
        self.notice(
            Source::Device(name.into()),
            name.into(),
            &detail,
            Tone::Good,
            now,
            4 * SECOND,
        );
    }

    pub fn device_disconnected(&mut self, name: &str, now: u64) {
        self.notice(
            Source::Device(name.into()),
            name.into(),
            "Disconnected",
            Tone::Info,
            now,
            4 * SECOND,
        );
    }

    pub fn device_low(&mut self, name: &str, battery: u8, now: u64) {
        let detail = format!("Battery low · {battery}% left");
        self.notice(
            Source::Device(name.into()),
            name.into(),
            &detail,
            Tone::Bad,
            now,
            8 * SECOND,
        );
    }

    pub fn set_meetings(&mut self, meetings: Vec<Meeting>) {
        self.meetings = meetings;
        let known = |a: &(u64, String)| self.meetings.iter().any(|m| m.start == a.0 && m.title == a.1);
        self.announced.retain(known);
    }

    pub fn add_clip(&mut self, text: String) {
        if text.trim().is_empty() || text.len() > CLIP_BYTES {
            return;
        }
        self.clips.retain(|c| *c != text);
        self.clips.insert(0, text);
        self.clips.truncate(CLIP_COUNT);
        while self.clips.iter().map(String::len).sum::<usize>() > CLIP_TOTAL_BYTES {
            self.clips.pop();
        }
    }

    pub fn clear_clips(&mut self) {
        self.clips = Vec::new();
        self.scroll = 0;
    }

    pub fn add_files(&mut self, paths: Vec<String>) {
        for path in paths {
            self.shelf.retain(|p| *p != path);
            self.shelf.insert(0, path);
        }
        self.shelf.truncate(SHELF_COUNT);
        self.scroll = 0;
    }

    pub fn show(&mut self, page: Page) {
        self.page = page;
        self.scroll = 0;
    }

    fn list(&self) -> (usize, usize) {
        match self.page {
            Page::Shelf => (self.shelf.len(), SHELF_ROWS),
            Page::Clipboard => (self.clips.len(), CLIP_ROWS),
            _ => (0, 0),
        }
    }

    /// The index in the full list of the first visible row.
    pub fn first_row(&self) -> usize {
        let (len, rows) = self.list();
        self.scroll.min(len.saturating_sub(rows))
    }

    pub fn scroll_by(&mut self, rows: i32) {
        self.scroll = self.first_row().saturating_add_signed(rows as isize);
        self.scroll = self.first_row();
    }

    /// The file on a visible shelf row.
    pub fn file(&self, row: usize) -> Option<&String> {
        self.shelf.get(self.first_row() + row)
    }

    pub fn act(&mut self, action: Action, now: u64) -> Option<Effect> {
        match action {
            Action::Previous => return Some(Effect::Previous),
            Action::PlayPause => return Some(Effect::PlayPause),
            Action::Next => return Some(Effect::Next),
            Action::DismissAlert => {
                self.alerts.pop();
            }
            Action::OpenAlert => match self.alerts.pop()?.source {
                Source::Claude(e) if e.window != 0 => return Some(Effect::ShowWindow(e.window)),
                Source::Meeting(link) => return link.map(Effect::OpenUrl),
                Source::Focus => self.focus.toggle(now),
                _ => {}
            },
            Action::Join => return self.meeting(now)?.link.clone().map(Effect::OpenUrl),
            Action::Show(page) => self.show(page),
            Action::ShelfOpen(row) => return self.file(row).cloned().map(Effect::OpenFile),
            Action::ShelfRemove(row) => {
                let index = self.first_row() + row;
                if index < self.shelf.len() {
                    self.shelf.remove(index);
                    return Some(Effect::SaveShelf);
                }
            }
            Action::ClipCopy(row) => {
                let text = self.clips.get(self.first_row() + row)?.clone();
                self.scroll = 0;
                self.add_clip(text.clone());
                return Some(Effect::Copy(text));
            }
            Action::FocusToggle => self.focus.toggle(now),
            Action::FocusReset => {
                self.focus = Focus {
                    minutes: self.focus.minutes,
                    ..Default::default()
                };
            }
            // The length can only be set while its buttons are on show.
            Action::FocusShorter | Action::FocusLonger
                if self.focus.run != Run::Stopped || self.focus.on_break => {}
            Action::FocusShorter => self.focus.minutes = self.focus.minutes.saturating_sub(5).max(5),
            Action::FocusLonger => self.focus.minutes = (self.focus.minutes + 5).min(120),
        }
        None
    }

    /// Applies everything that is due. Call it before drawing.
    pub fn tick(&mut self, now: u64) {
        if matches!(self.focus.run, Run::Running { ends } if ends <= now) {
            self.focus.run = Run::Stopped;
            self.focus.on_break = !self.focus.on_break;
            let (title, detail) = if self.focus.on_break {
                ("Focus time is up", "Click to start a 5 minute break")
            } else {
                ("Break is over", "Click to start focusing again")
            };
            self.notice(Source::Focus, title.into(), detail, Tone::Good, now, 30 * SECOND);
        }
        let due = |m: &&Meeting| now + REMIND_BEFORE >= m.start && now < m.start + JOIN_AFTER;
        let new = |m: &&Meeting| !self.announced.iter().any(|a| a.0 == m.start && a.1 == m.title);
        if let Some(m) = self.meetings.iter().filter(due).find(new).cloned() {
            self.announced.push((m.start, m.title.clone()));
            let detail = match m.link {
                Some(_) => format!("Starts {} · click to join", starts_in(m.start, now)),
                None => format!("Starts {}", starts_in(m.start, now)),
            };
            self.notice(
                Source::Meeting(m.link),
                m.title,
                &detail,
                Tone::Info,
                now,
                20 * SECOND,
            );
        }
        self.alerts.retain(|a| a.expires.is_none_or(|t| now < t));
    }

    /// When the island next changes by itself. Nothing polls, so this has to
    /// cover every label that counts down.
    pub fn next_change(&self, now: u64) -> Option<u64> {
        let mut times: Vec<u64> = self.alerts.iter().filter_map(|a| a.expires).collect();
        if !self.alerts.is_empty() {
            times.push(self.open_until);
        }
        let shape = self.shape(now);
        let focus_page = matches!(
            shape,
            Shape::Open {
                body: Some(Body {
                    page: Page::Focus,
                    ..
                }),
                ..
            }
        );
        if let Run::Running { ends } = self.focus.run {
            let left = ends.saturating_sub(now);
            // Count down by the second only where seconds are shown.
            let seconds = focus_page || (shape == Shape::FocusChip && left <= MINUTE);
            let unit = if seconds { SECOND } else { MINUTE };
            times.push(ends);
            times.push(ends.saturating_sub((left.max(1) - 1) / unit * unit));
        }
        for m in &self.meetings {
            let marks = [MENTION_BEFORE, REMIND_BEFORE, 0].map(|before| m.start.saturating_sub(before));
            times.extend(marks);
            times.extend([m.start + JOIN_AFTER, m.start + 15 * MINUTE, m.end]);
        }
        let shows_meeting = shape == Shape::MeetingChip
            || matches!(
                shape,
                Shape::Open {
                    body: Some(Body { meeting: true, .. }),
                    ..
                }
            );
        if let Some(m) = self.meeting(now).filter(|m| shows_meeting && m.start > now) {
            times.push(m.start - (m.start - now - 1) / MINUTE * MINUTE);
        }
        times.into_iter().filter(|t| *t > now).min()
    }

    /// "in 12 min", or the time of day when it is further away.
    pub fn when(&self, start: u64, now: u64) -> String {
        if start > now + 60 * MINUTE {
            let minutes = start as i64 / MINUTE as i64 + self.utc_offset_minutes;
            let day = minutes.div_euclid(1440)
                - (now as i64 / MINUTE as i64 + self.utc_offset_minutes).div_euclid(1440);
            let (h, m) = (minutes.rem_euclid(1440) / 60, minutes.rem_euclid(60));
            let day = if day > 0 { "tomorrow at" } else { "at" };
            return format!("{day} {h:02}:{m:02}");
        }
        starts_in(start, now)
    }
}

fn starts_in(start: u64, now: u64) -> String {
    match start.saturating_sub(now).div_ceil(MINUTE) {
        0 => "now".into(),
        n => format!("in {n} min"),
    }
}

/// "24:59", or whole minutes for the closed island.
pub fn countdown(left: u64, short: bool) -> String {
    let seconds = left.div_ceil(SECOND);
    if short && left > MINUTE {
        return format!("{} min", left.div_ceil(MINUTE));
    }
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(session: &str, kind: Kind) -> Event {
        Event {
            session: session.into(),
            project: "app".into(),
            detail: String::new(),
            kind,
            window: 7,
        }
    }

    fn permission(key: u64) -> Kind {
        Kind::Permission {
            tool: "Bash".into(),
            key,
        }
    }

    fn ran(key: u64) -> Kind {
        Kind::ToolRan {
            tool: "Bash".into(),
            key,
        }
    }

    const ALERT_ONLY: Shape = Shape::Open {
        alert: true,
        body: None,
    };

    #[test]
    fn a_request_opens_then_shrinks_then_clears_when_the_tool_runs() {
        let mut s = State::default();
        s.claude(event("a", permission(1)), 0, false);
        assert_eq!(s.shape(10), ALERT_ONLY);
        assert_eq!(s.next_change(10), Some(OPEN_FOR));
        assert_eq!(s.shape(OPEN_FOR), Shape::AlertChip);
        assert_eq!(s.next_change(OPEN_FOR), None, "a waiting alert costs nothing");

        s.claude(event("a", Kind::Waiting), 9_000, false);
        assert_eq!(
            s.shape(9_001),
            Shape::AlertChip,
            "the later reminder does not reopen it"
        );
        s.claude(event("a", ran(2)), 9_000, false);
        assert_eq!(s.alerts.len(), 1, "another call finishing changes nothing");
        s.claude(event("a", ran(1)), 9_000, false);
        assert_eq!(s.shape(9_001), Shape::Rest);
    }

    #[test]
    fn finished_never_hides_a_request() {
        let mut s = State::default();
        s.claude(event("a", permission(1)), 0, false);
        s.claude(event("b", Kind::Finished), 100, false);
        assert_eq!(s.sessions_waiting(), 1);
        assert_eq!(s.alert().unwrap().tone, Tone::Ask);
        s.tick(100 + OPEN_FOR);
        assert_eq!(s.alerts.len(), 1);
        assert_eq!(s.act(Action::OpenAlert, 0), Some(Effect::ShowWindow(7)));
        assert!(s.alerts.is_empty());
    }

    #[test]
    fn an_alert_for_the_window_in_front_starts_small() {
        let mut s = State::default();
        s.claude(event("a", permission(1)), 50, true);
        assert_eq!(s.shape(51), Shape::AlertChip);
    }

    #[test]
    fn meetings_are_mentioned_announced_once_and_joined() {
        let start = 100 * MINUTE;
        let link = Some("https://meet.google.com/a".to_string());
        let m = Meeting {
            start,
            end: start + 30 * MINUTE,
            title: "Sync".into(),
            link: link.clone(),
        };
        let mut s = State::default();
        s.set_meetings(vec![m.clone()]);
        assert_eq!(s.next_change(0), Some(85 * MINUTE));
        assert_eq!(s.shape(85 * MINUTE), Shape::MeetingChip);
        assert_eq!(s.next_change(85 * MINUTE), Some(86 * MINUTE));

        s.tick(95 * MINUTE);
        assert_eq!(s.alert().unwrap().detail, "Starts in 5 min · click to join");
        assert_eq!(s.act(Action::OpenAlert, 95 * MINUTE), link.map(Effect::OpenUrl));
        s.set_meetings(vec![m]);
        s.tick(96 * MINUTE);
        assert!(s.alerts.is_empty(), "a refresh does not announce it again");
        assert!(s.meeting(start + 16 * MINUTE).is_none());
    }

    #[test]
    fn times_of_day_use_the_local_offset() {
        let s = State {
            utc_offset_minutes: 60,
            ..Default::default()
        };
        let hour = 60 * MINUTE;
        assert_eq!(s.when(14 * hour + 30 * MINUTE, 8 * hour), "at 15:30");
        assert_eq!(s.when(23 * hour + 5 * MINUTE, 8 * hour), "tomorrow at 00:05");
        assert_eq!(s.when(8 * hour, 8 * hour), "now");
    }

    #[test]
    fn the_battery_speaks_only_when_something_changed() {
        let mut s = State::default();
        s.set_power(Some((21, false)), 0);
        assert!(s.alerts.is_empty(), "the first reading is not news");
        s.set_power(Some((20, false)), 0);
        assert_eq!(s.alert().unwrap().title, "Battery low");
        s.set_power(Some((19, false)), 0);
        assert_eq!(s.alerts.len(), 1);
        s.set_power(Some((19, true)), 0);
        assert_eq!(s.alerts.len(), 1, "charging replaces the warning");
        assert_eq!(s.alert().unwrap().title, "Charging");
    }

    #[test]
    fn the_timer_runs_pauses_and_offers_a_break() {
        let mut s = State::default();
        s.act(Action::FocusShorter, 0);
        s.act(Action::FocusToggle, 0);
        assert_eq!(s.shape(1), Shape::FocusChip);
        assert_eq!(s.next_change(0), Some(MINUTE), "the chip changes once a minute");
        s.act(Action::FocusToggle, MINUTE);
        assert_eq!(s.focus.run, Run::Paused { left: 19 * MINUTE });
        s.act(Action::FocusToggle, 5 * MINUTE);
        s.show(Page::Focus);
        s.hovered = true;
        assert_eq!(
            s.next_change(5 * MINUTE),
            Some(5 * MINUTE + SECOND),
            "the page counts seconds"
        );

        s.tick(24 * MINUTE);
        assert_eq!(s.alert().unwrap().title, "Focus time is up");
        s.act(Action::OpenAlert, 24 * MINUTE);
        assert_eq!(s.focus.run, Run::Running { ends: 29 * MINUTE });
        assert_eq!(countdown(MINUTE + 1, true), "2 min");
        assert_eq!(countdown(61 * SECOND, false), "1:01");
    }

    #[test]
    fn clipboard_history_is_bounded_and_has_no_repeats() {
        let mut s = State::default();
        for i in 0..30 {
            s.add_clip(format!("clip {i}"));
        }
        assert_eq!(s.clips.len(), CLIP_COUNT);
        s.add_clip("x".repeat(CLIP_BYTES + 1));
        s.add_clip("  \n".into());
        assert_eq!(s.clips[0], "clip 29");
        for c in 'a'..='h' {
            s.add_clip(c.to_string().repeat(CLIP_BYTES));
        }
        assert_eq!(s.clips.len(), 4);
    }

    #[test]
    fn rows_follow_the_scroll_position() {
        let mut s = State::default();
        s.add_files((0..6).map(|i| format!("f{i}")).collect());
        s.show(Page::Shelf);
        s.scroll_by(99);
        assert_eq!(s.first_row(), 2);
        assert_eq!(
            s.act(Action::ShelfOpen(3), 0),
            Some(Effect::OpenFile("f0".into()))
        );
        assert_eq!(s.act(Action::ShelfRemove(3), 0), Some(Effect::SaveShelf));
        assert_eq!(s.first_row(), 1, "the list stays full after a removal");
        s.scroll_by(-99);
        assert_eq!(s.file(0).unwrap(), "f5");
    }

    #[test]
    fn music_shows_only_while_playing() {
        let mut s = State {
            track: Some(Track {
                playing: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(s.shape(0), Shape::MusicChip);
        s.track.as_mut().unwrap().playing = false;
        assert_eq!(s.shape(0), Shape::Rest);
    }
}
