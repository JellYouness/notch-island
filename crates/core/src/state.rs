//! What the island knows, and which of its shapes that calls for.
//! Every time is Unix time in milliseconds and is passed in.

use crate::ask::{Answer, Ask, Question};
use crate::calendar::{CALENDARS, Calendar, Feed, Meeting, day_name, name_of};
use crate::canvas::Image;
use crate::claude::{Agent, Event, Kind};
use crate::feature::{Feature, Features};
use crate::look::{Choice, Look, Style};
use crate::notes::{Edit, Field, Notes};
use std::rc::Rc;

const SECOND: u64 = 1_000;
const MINUTE: u64 = 60 * SECOND;
/// How long a new alert stays open before it shrinks to a reminder.
const OPEN_FOR: u64 = 6 * SECOND;
/// Longer for one that can be answered right here, since it has to be read.
const ANSWER_FOR: u64 = 15 * SECOND;
/// A card that has only just appeared under the pointer takes no answer yet, so
/// that a click meant for something else cannot allow anything.
const SETTLE: u64 = 500;
/// How long an alert stays open for a session whose window is already in front. Several sessions can
/// share one window, so it still opens.
const GLANCE_FOR: u64 = 3 * SECOND;
/// How long before a meeting the island opens.
const REMIND_BEFORE: u64 = 5 * MINUTE;
/// How long before a meeting the closed island mentions it.
const MENTION_BEFORE: u64 = 15 * MINUTE;
/// How long the "join" reminders stay useful after a meeting has started.
const JOIN_AFTER: u64 = 2 * MINUTE;
/// How far ahead the next meeting is mentioned outside the agenda.
const NEXT_WITHIN: u64 = 36 * 60 * MINUTE;
const BREAK_MINUTES: u64 = 5;
/// How long the volume stays on show after it changed.
const LEVEL_FOR: u64 = 1_600;

/// Clipboard history limits. Together they bound the memory it can take.
const APP_COUNT: usize = 60;
/// How many notifications are kept, for how long, and how many apps' pictures.
const NOTICE_COUNT: usize = 50;
const NOTICE_AGE: u64 = 7 * 24 * 60 * MINUTE;
const ICON_COUNT: usize = 12;
/// How much longer a notification stays while the pointer is on it.
const HOLD: u64 = 20 * SECOND;
/// How long Claude waits for a message when it has finished. Until then its session
/// looks busy, so it cannot be long.
const REPLY_FOR: u64 = 2 * MINUTE;
/// Claude Code ends the turn itself when it has been sent on more often than this.
const REPLIES: usize = 8;
const NOTE_ROWS: usize = 6;
const CLIP_COUNT: usize = 20;
const CLIP_BYTES: usize = 64 * 1024;
const CLIP_TOTAL_BYTES: usize = 256 * 1024;
const SHELF_COUNT: usize = 40;

pub const SHELF_ROWS: usize = 2;
pub const SHELF_COLUMNS: usize = 4;
pub const CLIP_ROWS: usize = 5;
pub const EVENT_ROWS: usize = 5;
pub const NOTICE_ROWS: usize = 5;
/// Lines of one notification that are visible at once.
pub const NOTICE_LINES: usize = 13;
/// The same for a message of Claude's.
pub const MESSAGE_LINES: usize = 10;
/// Profiles of an assistant that are visible at once.
pub const PROFILE_ROWS: usize = 5;
/// How many screens there is room to show.
pub const SCREEN_COUNT: usize = 4;

/// What is playing, for when it has no cover.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Media {
    Song,
    Video,
    /// A web page or a player that does not say.
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub media: Media,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_previous: bool,
    pub can_next: bool,
    /// Length in milliseconds, or 0 when the player does not say.
    pub duration: u64,
    /// Where the song was at `as_of`.
    pub position: u64,
    pub as_of: u64,
}

impl Track {
    pub fn position_at(&self, now: u64) -> u64 {
        let moved = if self.playing {
            now.saturating_sub(self.as_of)
        } else {
            0
        };
        (self.position + moved).min(self.duration)
    }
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
    /// A newer version of the island.
    Update,
    /// A profile of this assistant was connected.
    Connection(Agent),
    /// A calendar was added.
    Calendar,
    /// A notification of the app with this name in Windows.
    App(String),
    /// A program began to use one of these.
    Privacy(Sensor),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sensor {
    Microphone,
    Camera,
}

/// Something that goes from nothing to full.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    /// In percent, and whether it is muted.
    Volume(u8, bool),
    Brightness(u8),
}

/// A key that answers the card in front, together with Alt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub action: Action,
    pub label: &'static str,
    /// Its number in Windows, which on every keyboard is that of the letter or digit.
    pub code: u16,
}

const fn key(action: Action, label: &'static str, code: u16) -> Key {
    Key { action, label, code }
}

pub const KEYS: [Key; 10] = [
    key(Action::Allow, "Alt+Y", b'Y' as u16),
    key(Action::Deny, "Alt+N", b'N' as u16),
    key(Action::Always, "Alt+A", b'A' as u16),
    key(Action::Continue, "Alt+Enter", 13),
    key(Action::Pick(0), "Alt+1", b'1' as u16),
    key(Action::Pick(1), "Alt+2", b'2' as u16),
    key(Action::Pick(2), "Alt+3", b'3' as u16),
    key(Action::Pick(3), "Alt+4", b'4' as u16),
    key(Action::Pick(4), "Alt+5", b'5' as u16),
    key(Action::Reply, "Alt+R", b'R' as u16),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub source: Source,
    pub title: String,
    pub detail: String,
    pub tone: Tone,
    /// Removed on its own at this time.
    pub expires: Option<u64>,
    /// How far an answer from here has come, if one is possible.
    pub reply: Option<Reply>,
    /// All of the text, until it is laid out. Only if all of it should show.
    pub text: Option<String>,
    pub laid: Laid,
}

/// Text broken into lines, of which the first ones are its title.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    pub heads: usize,
    pub lines: Vec<String>,
}

/// A notification that has been here.
#[derive(Clone, Debug, Default, Hash, PartialEq)]
pub struct Notice {
    /// The app's name in Windows, and the one for people.
    pub app: String,
    pub name: String,
    pub title: String,
    pub text: String,
    pub at: u64,
}

/// An answer in the making.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    /// The question on show.
    pub step: usize,
    /// What is chosen in each question.
    pub picked: Vec<Vec<usize>>,
    /// What was written for each question.
    said: Vec<String>,
    /// What is being written for the one on show, or in place of a button.
    pub field: Field,
    /// The keyboard writes there.
    pub writing: bool,
    /// The text on show, broken into lines. Empty until it is laid out.
    pub lines: Vec<String>,
    /// The first visible one of them.
    pub top: usize,
}

impl Reply {
    fn go_to(&mut self, step: usize) {
        self.said[self.step] = std::mem::take(&mut self.field).text;
        self.step = step;
        self.field = Field::new(std::mem::take(&mut self.said[step]));
        self.writing = false;
        self.lines.clear();
    }

    /// Something other than spaces is written.
    pub fn is_written(&self) -> bool {
        !self.field.text.trim().is_empty()
    }
}

/// What a card has to say, by how it is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Command,
    Question,
    Message,
}

impl Alert {
    /// Higher is shown first. A finished session must not cover a request that
    /// still needs an answer, while short notices may.
    fn priority(&self) -> u8 {
        match &self.source {
            Source::Claude(e) if e.kind == Kind::Finished => 0,
            Source::Claude(_) if self.reply.is_none() => 1,
            Source::App(_) => 1,
            Source::Claude(_) => 2,
            _ => 3,
        }
    }

    /// What can be answered here.
    pub fn ask(&self) -> Option<(&Ask, &Reply)> {
        self.session()?.ask.as_ref().zip(self.reply.as_ref())
    }

    /// The question on show, unless this asks for a permission.
    pub fn question(&self) -> Option<&Question> {
        match self.ask()? {
            (Ask::Questions(all), reply) => all.get(reply.step),
            _ => None,
        }
    }

    /// Claude has finished, and this may be followed by a message.
    pub fn is_message(&self) -> bool {
        matches!(self.ask(), Some((Ask::Next(_), _)))
    }

    fn card(&self) -> Card {
        let field = |reply: &Reply| reply.field.lines.len().max(1);
        match self.ask() {
            None if self.laid.lines.len() > 2 => Card::Text {
                heads: self.laid.heads,
                lines: self.laid.lines.len() - self.laid.heads,
            },
            None => Card::Plain,
            Some((Ask::Permit { always, .. }, reply)) => Card::Permit {
                lines: reply.lines.len(),
                always: always.is_some(),
                field: field(reply),
            },
            Some((Ask::Next(_), reply)) => Card::Next {
                lines: reply.lines.len().min(MESSAGE_LINES),
                field: field(reply),
            },
            Some((Ask::Questions(all), reply)) => {
                let question = &all[reply.step];
                Card::Question {
                    lines: reply.lines.len(),
                    options: question.options.len(),
                    multi: question.multi,
                    back: reply.step > 0,
                    field: field(reply),
                }
            }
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
    Calendar,
    Shelf,
    Clipboard,
    Notes,
    Focus,
    Settings,
    /// The notifications that came before.
    Notices,
}

impl Page {
    /// Its name in the settings file.
    pub fn name(self) -> &'static str {
        match self {
            Page::Home => "Music",
            Page::Calendar => "Calendar",
            Page::Shelf => "Shelf",
            Page::Clipboard => "Clipboard",
            Page::Notes => "Notes",
            Page::Focus => "Focus",
            Page::Settings => "Settings",
            Page::Notices => "Notifications",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        let all = [
            Page::Home,
            Page::Calendar,
            Page::Shelf,
            Page::Clipboard,
            Page::Notes,
            Page::Focus,
            Page::Settings,
            Page::Notices,
        ];
        all.into_iter().find(|p| p.name() == name)
    }
}

/// A part of the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tab {
    #[default]
    Look,
    Place,
    Features,
    Claude,
    App,
}

/// The settings that belong to one page, which are shown in its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum List {
    Music,
    Calendars,
    /// The notifications, with the apps that send them.
    Apps,
    Clips,
}

impl List {
    pub fn page(self) -> Page {
        match self {
            List::Music => Page::Home,
            List::Calendars => Page::Calendar,
            List::Apps => Page::Notices,
            List::Clips => Page::Clipboard,
        }
    }

    /// The settings of a page, if it has any.
    pub fn of(page: Page) -> Option<Self> {
        let all = [List::Music, List::Calendars, List::Apps, List::Clips];
        all.into_iter().find(|l| l.page() == page)
    }
}

/// What the settings say about things outside the island.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Links {
    pub profiles: Vec<Profile>,
    pub updates: Updates,
    /// The island starts with Windows.
    pub startup: bool,
}

/// An app that has sent notifications.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// Its name in Windows, which never changes.
    pub id: String,
    pub name: String,
    /// Its notifications stay off the island.
    pub muted: bool,
}

/// One set of settings of an assistant, which can be connected on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub agent: Agent,
    /// The file that holds its hooks.
    pub file: String,
    pub name: String,
    /// Its folder.
    pub folder: String,
    pub connected: bool,
    /// The person pointed to it, so it can also be taken off the list.
    pub added: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Updates {
    #[default]
    None,
    /// The newer version that was found.
    Found(String),
    Installing,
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
    /// Rows and tiles are counted from the first visible one.
    ShelfOpen(usize),
    ShelfRemove(usize),
    ClipCopy(usize),
    FocusToggle,
    FocusReset,
    FocusShorter,
    FocusLonger,
    Style(Style),
    /// The number of the answer.
    Choose(Choice, usize),
    /// Counted from the left.
    Screen(usize),
    Tab(Tab),
    /// Show the profiles of an assistant, or nothing to go back.
    Assistant(Option<Agent>),
    /// Connect or disconnect this one of the visible profiles.
    Connect(usize),
    /// Take a profile off the list that the person had added.
    ForgetProfile(usize),
    /// Look for a profile that is not in the list.
    FindProfile,
    AddCalendar,
    /// Shows or hides the events of one, counted from the first.
    ShowCalendar(usize),
    ForgetCalendar(usize),
    /// Joins the meeting on this row.
    Event(usize),
    ForgetClips,
    /// Shows the notes, or the things to do.
    PlainNotes(bool),
    /// Puts the keyboard into the field.
    Write,
    NoteOpen(usize),
    NoteRemove(usize),
    CheckUpdate,
    Startup,
    /// The other answer to a choice between yes and no.
    Switch(Choice),
    /// The person's own colour.
    Hue(usize),
    /// Shows the past notification on this row.
    Notice(usize),
    /// What to do with the one on show.
    NoticeBack,
    NoticeOpen,
    NoticeCopy,
    NoticeRemove,
    ForgetNotices,
    Feature(Feature),
    /// Opens the settings of a page, or leaves them.
    List(Option<List>),
    /// Turns the notifications of the app on this row on or off.
    App(usize),
    /// Answers to a permission request.
    Allow,
    Always,
    Deny,
    /// An option of the question on show.
    Pick(usize),
    /// Done with a question that takes several options.
    Continue,
    /// Puts the keyboard into the field of the card.
    Reply,
    /// Sends what is written there.
    Send,
    /// To the question before.
    Back,
}

/// Somebody is writing on this card.
fn is_answered(alert: &Alert) -> bool {
    alert.reply.as_ref().is_some_and(|r| r.writing)
}

/// How long to show so many letters. People read about a thousand in a minute, and
/// they have to look up first.
fn reading_time(letters: usize) -> u64 {
    (3 * SECOND + 60 * letters as u64).clamp(5 * SECOND, 40 * SECOND)
}

fn open_app(id: &str) -> Effect {
    Effect::OpenUrl(format!("shell:AppsFolder\\{id}"))
}

/// Things only the platform can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Previous,
    PlayPause,
    Next,
    ShowWindow(u64),
    /// Tell the waiting hook the answer.
    Answer {
        hook: u64,
        answer: Answer,
        /// The session's window, in case the hook cannot be reached.
        window: u64,
    },
    OpenUrl(String),
    OpenFile(String),
    Copy(String),
    /// Keep the shelf and the look for next time.
    Save,
    PickPicture,
    Update,
    CheckUpdate,
    /// Connect or disconnect the profile with this file.
    Connect(Agent, String),
    /// Disconnect it and take it off the list.
    ForgetProfile(Agent, String),
    FindProfile,
    /// Start with Windows, or no longer.
    Startup,
    /// Use the copied link.
    AddCalendar,
    /// The one with this id.
    ForgetCalendar(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub page: Page,
    /// List rows or shelf tiles shown, or 0 when the page has none.
    pub items: usize,
    pub meeting: bool,
    /// Something is playing or paused.
    pub track: bool,
    /// The focus timer's length can be changed.
    pub adjust: bool,
    /// Screens to choose from, or 0 when there is only one.
    pub screens: usize,
    /// The part of the settings on show.
    pub tab: Tab,
    /// The settings show the profiles of this assistant.
    pub assistant: Option<Agent>,
    /// Which of the visible profiles can be taken off the list, one bit for each.
    pub added: u8,
    /// Lines of the field for notes, and whether notes or things to do are on show.
    pub lines: usize,
    pub plain: bool,
    /// The settings show this list.
    pub list: Option<List>,
    /// On the pages that show them, how many there are.
    pub calendars: usize,
    /// The title's and the text's visible lines of the past notification on show.
    pub opened: Option<(usize, usize)>,
    /// The person's own colour can be chosen.
    pub own: bool,
    pub features: Features,
}

/// The alert at the top of the open island.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Card {
    Plain,
    /// A notification with all of its text.
    Text {
        heads: usize,
        lines: usize,
    },
    Permit {
        lines: usize,
        always: bool,
        /// The lines of the field to write in.
        field: usize,
    },
    /// What Claude said when it finished.
    Next {
        lines: usize,
        field: usize,
    },
    Question {
        lines: usize,
        options: usize,
        multi: bool,
        back: bool,
        field: usize,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shape {
    /// A thin handle on the edge of the screen.
    #[default]
    Rest,
    /// The same away from the edge, where it has to be easier to point at.
    Grip,
    /// The cover and a moving wave.
    MusicChip,
    AlertChip,
    MeetingChip,
    FocusChip,
    /// The volume or brightness just changed.
    Level,
    /// The microphone, the camera or both are in use.
    Privacy {
        both: bool,
    },
    /// Small news, such as the battery's charge after plugging in.
    Notice,
    Open {
        alert: Option<Card>,
        body: Option<Body>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Run {
    Stopped,
    Running { ends: u64 },
    Paused { left: u64 },
}

#[derive(Clone, Debug, PartialEq)]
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
    pub fn length(&self) -> u64 {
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

    /// How it goes on after a restart. The time went on meanwhile, and if it ran out
    /// there is nobody left to tell.
    pub fn resume(self, now: u64) -> Self {
        let minutes = self.minutes.clamp(5, 120);
        let longest = MINUTE * minutes.max(BREAK_MINUTES);
        match self.run {
            Run::Running { ends } if ends <= now || ends > now + longest => Self {
                minutes,
                ..Default::default()
            },
            Run::Paused { left } => Self {
                minutes,
                run: Run::Paused {
                    left: left.min(longest),
                },
                ..self
            },
            _ => Self { minutes, ..self },
        }
    }

    fn adjustable(&self) -> bool {
        self.run == Run::Stopped && !self.on_break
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
    pub look: Look,
    /// What the island is filled with, toned already: what is behind glass, or a picture.
    pub backdrop: Option<Rc<Image>>,
    /// The width of each screen for a height of 1, from left to right.
    pub screens: Vec<f32>,
    /// Which of them have an island. At least one does.
    pub chosen: Vec<bool>,
    /// The person has chosen a picture before.
    pub has_picture: bool,
    pub track: Option<Track>,
    pub art: Option<Image>,
    /// The cover's colour.
    pub accent: Option<u32>,
    pub alerts: Vec<Alert>,
    pub page: Page,
    pub tab: Tab,
    /// The assistant whose profiles the settings show.
    pub assistant: Option<Agent>,
    pub links: Links,
    /// The pointer is on the island.
    pub hovered: bool,
    /// Files are being dragged over the island.
    pub dragging: bool,
    pub shelf: Vec<String>,
    /// Pictures of files on the shelf, by path, once they are ready.
    thumbs: Vec<(String, Image)>,
    pub clips: Vec<String>,
    pub notes: Notes,
    /// The apps that have sent notifications, the latest first.
    pub apps: Vec<App>,
    /// The pictures of the apps that sent some lately, by their names in Windows.
    pub icons: Vec<(String, Image)>,
    /// What came before, the latest first.
    pub notices: Vec<Notice>,
    /// How many of those nobody has seen in the list.
    pub unseen: usize,
    /// The one that is on show, by its place, and its text.
    pub opened: Option<usize>,
    pub laid: Laid,
    pub list: Option<List>,
    pub focus: Focus,
    pub features: Features,
    /// Which of `KEYS` work right now, one bit for each.
    pub keys: u16,
    /// What changed last, and until when it is on show.
    pub level: Option<(Level, u64)>,
    /// The programs that use the microphone and the camera.
    pub sensors: [Option<String>; 2],
    /// Battery charge in percent and whether it is plugged in, on a computer with a battery.
    pub power: Option<(u8, bool)>,
    /// This computer's offset from UTC, for showing times.
    pub utc_offset_minutes: i64,
    pub calendars: Vec<Calendar>,
    /// What each calendar holds, by its id.
    fetched: Vec<(u64, Vec<Meeting>)>,
    /// What is still to come in those on show, soonest first.
    pub agenda: Vec<Meeting>,
    /// Meetings already announced, by start time and title.
    announced: Vec<(u64, String)>,
    scroll: usize,
    open_until: u64,
    /// A key has opened the card, even if cards should stay closed.
    called_until: u64,
    /// The hook whose card is in front, its question, and since when.
    facing: (u64, usize, u64),
    /// Sessions whose card was put away unanswered. Their own reminder that they
    /// still wait is not news.
    set_aside: Vec<String>,
    /// A session for every message it got from here since the person last wrote in its
    /// own window.
    sent_on: Vec<String>,
}

impl State {
    /// The alert on show.
    pub fn alert(&self) -> Option<&Alert> {
        self.front().map(|i| &self.alerts[i])
    }

    fn front(&self) -> Option<usize> {
        if let Some(i) = self.alerts.iter().position(is_answered) {
            return Some(i);
        }
        // While somebody may be answering, nothing gets in the way of that.
        let asks = self.alerts.iter().rposition(|a| a.reply.is_some());
        asks.filter(|_| self.hovered).or(self.alerts.len().checked_sub(1))
    }

    /// Something is being written, so the keyboard belongs to the island.
    pub fn writing(&self) -> bool {
        self.notes.writing || self.alerts.iter().any(is_answered)
    }

    /// The field of the card in front, if it has to be measured.
    pub fn unmeasured(&mut self) -> Option<&mut Field> {
        let front = self.front()?;
        let reply = self.alerts[front].reply.as_mut()?;
        reply.field.lines.is_empty().then_some(&mut reply.field)
    }

    /// The text to break into lines for the card in front, if that is still to do.
    pub fn unread(&mut self) -> Option<(String, Part, &mut Vec<String>)> {
        let front = self.front()?;
        let alert = &mut self.alerts[front];
        let (text, question) = match (alert.question(), alert.ask()?) {
            (Some(q), _) => (q.text.clone(), Part::Question),
            (None, (Ask::Permit { text, .. }, _)) => (text.clone(), Part::Command),
            (None, (Ask::Next(message), _)) => (message.clone(), Part::Message),
            _ => return None,
        };
        let lines = &mut alert.reply.as_mut()?.lines;
        lines.is_empty().then_some((text, question, lines))
    }

    /// The title and the text to lay out for the notification in front, or for the past
    /// one on show, if that is still to do.
    pub fn unread_notice(&mut self) -> Option<(String, String, bool, &mut Laid)> {
        if let Some(front) = self.front().filter(|i| self.alerts[*i].text.is_some()) {
            let alert = &mut self.alerts[front];
            return Some((alert.title.clone(), alert.text.take()?, true, &mut alert.laid));
        }
        let notice = self.notices.get(self.opened?)?;
        let empty = self.laid.lines.is_empty();
        empty.then(|| (notice.title.clone(), notice.text.clone(), false, &mut self.laid))
    }

    /// The hooks that wait for an answer.
    pub fn hooks(&self) -> impl Iterator<Item = u64> {
        let asking = self.alerts.iter().filter(|a| a.reply.is_some());
        asking.filter_map(|a| a.session().map(|e| e.reply))
    }

    /// The hook is gone, because the question was answered elsewhere.
    pub fn hook_gone(&mut self, hook: u64) {
        self.alerts
            .retain(|a| a.reply.is_none() || a.session().is_none_or(|e| e.reply != hook));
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
        let current = |m: &&Meeting| {
            !m.all_day && now < m.end && now < m.start + 15 * MINUTE && m.start < now + NEXT_WITHIN
        };
        self.agenda.iter().find(current)
    }

    pub fn shape(&self, now: u64) -> Shape {
        let alert = self.alert().map(Alert::card);
        let tall = alert.is_some_and(|c| c != Card::Plain);
        let asks = tall && !matches!(alert, Some(Card::Text { .. }));
        let answering = self.alerts.iter().any(is_answered);
        if (self.hovered || answering) && tall && !self.dragging && !self.notes.writing {
            // The card needs the room, and the full attention.
            return Shape::Open { alert, body: None };
        }
        if self.hovered || self.dragging {
            let alert = alert.map(|_| Card::Plain);
            let assistant = self.assistant().filter(|_| self.page == Page::Settings);
            let list = self.open_list();
            let items = match self.page {
                _ if list.is_some() => self.length().0.min(PROFILE_ROWS),
                Page::Shelf => self.shelf.len().min(SHELF_ROWS * SHELF_COLUMNS),
                Page::Clipboard => self.clips.len().min(CLIP_ROWS),
                Page::Notes => self.notes.listed().count().min(NOTE_ROWS),
                Page::Settings => self.length().0.min(PROFILE_ROWS),
                Page::Calendar => self.agenda.len().min(EVENT_ROWS),
                Page::Notices => self.notices.len().min(NOTICE_ROWS),
                _ => 0,
            };
            let meeting = self.page == Page::Home && list.is_none() && self.meeting(now).is_some();
            let features = self.features;
            let body = Some(Body {
                page: self.page,
                items,
                meeting,
                track: self.track.is_some() && list.is_none(),
                adjust: self.focus.adjustable(),
                screens: match self.screens.len() {
                    2.. if self.page == Page::Settings => self.screens.len().min(SCREEN_COUNT),
                    _ => 0,
                },
                tab: self.tab,
                assistant,
                added: (0..items).fold(0, |bits, i| {
                    let added = assistant.is_some() && self.profile(i).is_some_and(|p| p.added);
                    bits | (added as u8) << i
                }),
                lines: match self.page {
                    Page::Notes => self.notes.field.lines.len().max(1),
                    _ => 0,
                },
                plain: self.page == Page::Notes && self.notes.plain,
                list,
                calendars: match self.page {
                    Page::Calendar => self.calendars.len(),
                    _ => 0,
                },
                opened: self.opened.filter(|_| self.page == Page::Notices).map(|_| {
                    let lines = self.laid.lines.len() - self.laid.heads;
                    (self.laid.heads, lines.min(NOTICE_LINES))
                }),
                own: self.page == Page::Settings && self.look.style == Style::Own,
                features,
            });
            return Shape::Open { alert, body };
        }
        let level = self.level.is_some_and(|(_, until)| now < until);
        let open = now < self.called_until || (now < self.open_until && self.look.cards());
        if level && !(asks && open) {
            return Shape::Level;
        }
        if let Some(top) = self.alert() {
            let brief = matches!(
                top.source,
                Source::Power
                    | Source::Device(_)
                    | Source::Update
                    | Source::Connection(_)
                    | Source::Calendar
                    | Source::Privacy(_)
            );
            return match open {
                _ if brief => Shape::Notice,
                true => Shape::Open { alert, body: None },
                false => Shape::AlertChip,
            };
        }
        if matches!(self.focus.run, Run::Running { .. }) {
            return Shape::FocusChip;
        }
        let soon = |m: &Meeting| now + MENTION_BEFORE >= m.start && now < m.start + JOIN_AFTER;
        if self.meeting(now).is_some_and(soon) {
            return Shape::MeetingChip;
        }
        match &self.sensors {
            [None, None] => {}
            both => {
                return Shape::Privacy {
                    both: both.iter().all(Option::is_some),
                };
            }
        }
        if self.look.music_pill() && self.track.as_ref().is_some_and(|t| t.playing) {
            return Shape::MusicChip;
        }
        if self.look.detached() {
            Shape::Grip
        } else {
            Shape::Rest
        }
    }

    pub fn set_art(&mut self, art: Option<Image>) {
        self.accent = art.as_ref().map(Image::accent);
        self.art = art;
    }

    fn push(&mut self, alert: Alert, now: u64, open_for: u64) {
        // Of several requests the first stays in front, or it would change while
        // somebody reads it.
        let at = self.alerts.iter().position(|a| a.reply.is_some());
        let at = at.filter(|_| alert.reply.is_some()).unwrap_or(self.alerts.len());
        self.alerts.insert(at, alert);
        self.alerts.sort_by_key(Alert::priority);
        self.open_until = self.open_until.max(now + open_for);
    }

    /// Applies a Claude event. `in_view` means the person is already looking at
    /// that session's window, so the alert is brief.
    pub fn claude(&mut self, event: Event, now: u64, in_view: bool) {
        let same = |a: &Alert| a.session().is_some_and(|e| e.session == event.session);
        let asks = |a: &Alert| {
            a.session()
                .is_some_and(|e| matches!(e.kind, Kind::Permission { .. }))
        };
        let name = event.agent.name();
        let (mut title, mut tone, mut fallback) = ("needs you", Tone::Ask, "Waiting for your answer");
        let mut expires = None;
        let ended = event.kind == Kind::Finished;
        let said = self.sent_on.iter().filter(|s| **s == event.session).count();
        let may_reply = !ended || (self.look.yes(Choice::Replies) && !in_view && said < REPLIES);
        if event.kind != Kind::Waiting {
            self.set_aside.retain(|s| *s != event.session);
        } else if self.set_aside.contains(&event.session) {
            return;
        }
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
                self.sent_on.retain(|s| *s != event.session);
                return;
            }
            Kind::Finished => {
                self.alerts.retain(|a| !same(a));
                (title, tone, fallback) = ("finished", Tone::Good, "Ready for your next message");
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
                // Two that wait for an answer each get their own.
                let repeated = |a: &Alert| {
                    a.session()
                        .is_some_and(|e| e.kind == event.kind && (e.reply == 0 || event.reply == 0))
                };
                self.alerts.retain(|a| !same(a) || (asks(a) && !repeated(a)));
            }
        }
        let ask = event.ask.as_ref().filter(|_| event.reply != 0 && may_reply);
        let reply = ask.map(|ask| {
            let steps = match ask {
                Ask::Questions(all) => all.len(),
                Ask::Permit { .. } | Ask::Next(_) => 1,
            };
            Reply {
                picked: vec![Vec::new(); steps],
                said: vec![String::new(); steps],
                ..Default::default()
            }
        });
        if reply.is_some() && ended {
            expires = Some(now + REPLY_FOR);
        } else if reply.is_some() {
            title = "asks";
        }
        let open_for = match (in_view, &reply) {
            (true, _) => GLANCE_FOR,
            (_, Some(_)) if ended => match ask {
                Some(Ask::Next(message)) => reading_time(message.chars().count()).min(20 * SECOND),
                _ => OPEN_FOR,
            },
            (_, Some(_)) => ANSWER_FOR,
            _ => OPEN_FOR,
        };
        let alert = Alert {
            title: match event.project.as_str() {
                "" => format!("{name} {title}"),
                project => format!("{name} {title} · {project}"),
            },
            detail: if event.detail.is_empty() {
                fallback.into()
            } else {
                event.detail.clone()
            },
            tone,
            expires,
            reply,
            text: None,
            laid: Laid::default(),
            source: Source::Claude(event),
        };
        self.push(alert, now, open_for);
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
            reply: None,
            text: None,
            laid: Laid::default(),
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
        let left = format!("{percent}%");
        if plugged != was_plugged {
            let title = if plugged { "Charging" } else { "On battery" };
            let tone = if plugged { Tone::Good } else { Tone::Info };
            self.notice(Source::Power, title.into(), &left, tone, now, 4 * SECOND);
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
        let detail = battery.map_or("Connected".into(), |b| format!("{b}%"));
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
        let detail = format!("{battery}% left");
        self.notice(
            Source::Device(name.into()),
            name.into(),
            &detail,
            Tone::Bad,
            now,
            8 * SECOND,
        );
    }

    pub fn set_level(&mut self, level: Level, now: u64) {
        self.level = Some((level, now + LEVEL_FOR));
    }

    /// Takes the names of the programs that use the microphone and the camera.
    pub fn set_sensors(&mut self, sensors: [Option<String>; 2], now: u64) {
        let before = std::mem::replace(&mut self.sensors, sensors);
        // The camera last, so that it is in front.
        for (sensor, before) in [Sensor::Microphone, Sensor::Camera].into_iter().zip(before) {
            let program = self.sensors[sensor as usize].clone();
            match program {
                Some(program) if Some(&program) != before.as_ref() => {
                    let title = "In use".into();
                    let source = Source::Privacy(sensor);
                    self.notice(source, title, &program, Tone::Info, now, 4 * SECOND);
                }
                Some(_) => {}
                None => self.alerts.retain(|a| a.source != Source::Privacy(sensor)),
            }
        }
    }

    /// The pages there are, in their order.
    pub fn pages(features: Features) -> impl Iterator<Item = Page> {
        let on = move |f| features.on(f);
        let all = [
            (Page::Home, on(Feature::Music)),
            (Page::Calendar, on(Feature::Meetings)),
            (Page::Notices, on(Feature::Notifications)),
            (Page::Shelf, on(Feature::Shelf)),
            (Page::Clipboard, on(Feature::Clipboard)),
            (Page::Notes, on(Feature::Notes)),
            (Page::Focus, on(Feature::Focus)),
            (Page::Settings, true),
        ];
        all.into_iter().filter(|p| p.1).map(|p| p.0)
    }

    /// Forgets everything that belongs to a feature that is off.
    pub fn clear_features(&mut self) {
        let off = |f| !self.features.on(f);
        if off(Feature::Music) {
            (self.track, self.art, self.accent) = (None, None, None);
        }
        if off(Feature::Clipboard) {
            self.clips = Vec::new();
        }
        if off(Feature::Meetings) {
            (self.fetched, self.agenda) = (Vec::new(), Vec::new());
            self.alerts.retain(|a| !matches!(a.source, Source::Meeting(_)));
        }
        if off(Feature::Focus) {
            self.focus = Focus {
                minutes: self.focus.minutes,
                ..Default::default()
            };
            self.alerts.retain(|a| a.source != Source::Focus);
        }
        if off(Feature::Devices) {
            self.power = None;
        }
        if off(Feature::Assistants) {
            self.alerts.retain(|a| a.session().is_none());
            self.set_aside = Vec::new();
        }
        if off(Feature::Levels) {
            self.level = None;
        }
        if off(Feature::Privacy) {
            self.sensors = [None, None];
            self.alerts.retain(|a| !matches!(a.source, Source::Privacy(_)));
        }
        if off(Feature::Shelf) {
            self.thumbs = Vec::new();
        }
        if off(Feature::Notifications) {
            (self.icons, self.notices) = (Vec::new(), Vec::new());
            self.alerts.retain(|a| !matches!(a.source, Source::App(_)));
        }
        if off(Feature::Notes) {
            // What was written stays, for when they come back.
            self.notes.cancel();
        }
    }

    /// Which of `KEYS` would do something now, one bit for each.
    pub fn wanted_keys(&self) -> u16 {
        let Some(card) = self.alert().map(Alert::card) else {
            return 0;
        };
        let on = self.features.on(Feature::Shortcuts);
        let fits = |action| match (card, action) {
            (Card::Permit { always, .. }, Action::Always) => always,
            (Card::Permit { .. }, Action::Allow | Action::Deny) => true,
            (Card::Question { options, .. }, Action::Pick(i)) => i < options,
            (Card::Question { multi, .. }, Action::Continue) => multi,
            (Card::Permit { .. } | Card::Question { .. } | Card::Next { .. }, Action::Reply) => true,
            _ => false,
        };
        let bit = |(i, key): (usize, Key)| ((on && fits(key.action)) as u16) << i;
        KEYS.into_iter().enumerate().map(bit).sum()
    }

    /// Somebody pressed one of `KEYS`. The first press only opens a card that has
    /// closed again, so that nobody answers what they cannot see.
    pub fn press_key(&mut self, i: usize, now: u64) -> Option<Effect> {
        let key = KEYS.get(i).filter(|_| self.wanted_keys() >> i & 1 == 1)?;
        let seen = matches!(self.shape(now), Shape::Open { alert: Some(card), .. } if card != Card::Plain);
        // Time to read the next question, too.
        self.called_until = now + ANSWER_FOR;
        if !seen {
            self.facing = (0, 0, now);
            self.face(now);
            let effect = self.stop_writing();
            if key.action == Action::Reply {
                self.act(Action::Reply, now);
            }
            return effect;
        }
        let effect = self.act(key.action, now);
        if self.wanted_keys() == 0 {
            self.called_until = 0;
        }
        effect
    }

    pub fn update_ready(&mut self, version: &str, now: u64) {
        let title = "Update ready".into();
        self.notice(Source::Update, title, version, Tone::Info, now, 12 * SECOND);
    }

    pub fn calendar_added(&mut self, id: u64, now: u64) {
        if let Some(name) = self.calendar(id).map(|c| c.name.clone()) {
            let title = "Calendar added".into();
            self.notice(Source::Calendar, title, &name, Tone::Good, now, 4 * SECOND);
        }
    }

    pub fn connected(&mut self, agent: Agent, profile: &str, now: u64) {
        let title = format!("{} connected", agent.product());
        self.notice(
            Source::Connection(agent),
            title,
            profile,
            Tone::Good,
            now,
            4 * SECOND,
        );
    }

    /// Remembers an app, so that its notifications can be turned off. Returns whether
    /// it is new.
    pub fn meet(&mut self, id: &str, name: &str) -> bool {
        let known = self.apps.iter().any(|a| a.id == id);
        if !known {
            self.apps.insert(
                0,
                App {
                    id: id.into(),
                    name: name.into(),
                    muted: false,
                },
            );
            self.apps.truncate(APP_COUNT);
        }
        !known
    }

    /// Keeps a notification for later, unless its app is turned off. Returns whether
    /// it was kept.
    pub fn remember(&mut self, id: &str, title: &str, text: &str, icon: Option<Image>, now: u64) -> bool {
        let Some(app) = self.apps.iter().find(|a| a.id == id && !a.muted) else {
            return false;
        };
        let notice = Notice {
            app: id.into(),
            name: app.name.clone(),
            title: if title.is_empty() { &app.name } else { title }.into(),
            text: text.into(),
            at: now,
        };
        if let Some(icon) = icon {
            self.icons.retain(|i| i.0 != id);
            self.icons.insert(0, (id.into(), icon));
            self.icons.truncate(ICON_COUNT);
        }
        self.notices.insert(0, notice);
        self.notices.truncate(NOTICE_COUNT);
        // The others have moved down.
        self.opened = self.opened.map(|i| i + 1);
        self.unseen += 1;
        true
    }

    /// The picture of an app, if it has sent something lately.
    pub fn icon(&self, id: &str) -> Option<&Image> {
        self.icons.iter().find(|i| i.0 == id).map(|i| &i.1)
    }

    /// The past notification on a visible row.
    pub fn notice_at(&self, row: usize) -> Option<&Notice> {
        self.notices.get(self.first_item() + row)
    }

    /// When a notification came, as short as possible.
    pub fn came(&self, at: u64, now: u64) -> String {
        let day = |t: u64| (t as i64 / MINUTE as i64 + self.utc_offset_minutes).div_euclid(1440);
        match day(now) - day(at) {
            ..=0 => time_of_day(at, self.utc_offset_minutes),
            1 => "Yesterday".into(),
            n => format!("{n} days ago"),
        }
    }

    /// The same with the time in any case.
    pub fn came_exactly(&self, at: u64, now: u64) -> String {
        let (day, time) = (self.came(at, now), time_of_day(at, self.utc_offset_minutes));
        if day == time {
            time
        } else {
            format!("{day}, {time}")
        }
    }

    /// Keeps and shows a notification, unless its app is turned off.
    pub fn notify(&mut self, id: &str, title: &str, text: &str, icon: Option<Image>, now: u64) {
        if !self.remember(id, title, text, icon, now) {
            return;
        }
        let Notice { name, title, .. } = self.notices[0].clone();
        let text = if self.icon(id).is_none() && title != name {
            // Without its picture, nobody would know which app it is.
            format!("{name} · {text}")
        } else {
            text.into()
        };
        // It must not push away what somebody is using right now.
        let full = self.look.yes(Choice::Text) && !self.hovered && !self.dragging;
        let detail = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let shown = title.chars().count() + detail.chars().count().min(if full { 600 } else { 45 });
        self.alerts.retain(|a| a.source != Source::App(id.into()));
        let lasts = reading_time(shown);
        let alert = Alert {
            source: Source::App(id.into()),
            title,
            detail,
            tone: Tone::Info,
            expires: Some(now + lasts),
            reply: None,
            text: full.then_some(text),
            laid: Laid::default(),
        };
        self.push(alert, now, lasts);
    }

    pub fn updated(&mut self, version: &str, now: u64) {
        let title = "Jazeera Notch updated".into();
        self.notice(Source::Update, title, version, Tone::Good, now, 6 * SECOND);
    }

    /// Adds a calendar and returns its id, which has to be new.
    pub fn add_calendar(&mut self, link: String, id: u64) -> Result<u64, String> {
        if let Some(known) = self.calendars.iter().find(|c| c.link == link) {
            return Err(format!("\"{}\" is already here.", known.name));
        }
        let free = |n: &usize| self.calendars.iter().all(|c| c.color != *n);
        let Some(color) = (0..CALENDARS).find(free) else {
            return Err(format!(
                "There is room for {CALENDARS} calendars. Remove one first."
            ));
        };
        self.calendars.push(Calendar {
            id,
            name: name_of(&link).into(),
            link,
            color,
            ..Default::default()
        });
        Ok(id)
    }

    pub fn forget_calendar(&mut self, id: u64) {
        self.calendars.retain(|c| c.id != id);
        self.fetched.retain(|f| f.0 != id);
        self.arrange();
    }

    /// Takes what a calendar holds now. Returns whether its name changed.
    pub fn set_feed(&mut self, id: u64, mut feed: Feed) -> bool {
        // It may have been removed meanwhile.
        let Some(calendar) = self.calendars.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        calendar.stale = false;
        let renamed = !feed.name.is_empty() && calendar.name != feed.name;
        if renamed {
            calendar.name = feed.name;
        }
        self.fetched.retain(|f| f.0 != id);
        feed.meetings.iter_mut().for_each(|m| m.calendar = id);
        self.fetched.push((id, feed.meetings));
        let known = |a: &(u64, String)| {
            let mut all = self.fetched.iter().flat_map(|f| &f.1);
            all.any(|m| m.start == a.0 && m.title == a.1)
        };
        self.announced.retain(known);
        self.arrange();
        renamed
    }

    /// A calendar could not be read. What it held last stays.
    pub fn feed_failed(&mut self, id: u64) {
        if let Some(calendar) = self.calendars.iter_mut().find(|c| c.id == id) {
            calendar.stale = true;
        }
    }

    /// Whether an event may be missing because its calendar has not been read.
    pub fn incomplete(&self) -> bool {
        let read = |c: &Calendar| !c.stale && self.fetched.iter().any(|f| f.0 == c.id);
        self.calendars.iter().any(|c| !c.hidden && !read(c))
    }

    pub fn calendar(&self, id: u64) -> Option<&Calendar> {
        self.calendars.iter().find(|c| c.id == id)
    }

    /// Puts the calendars on show together.
    fn arrange(&mut self) {
        let shown = |id| self.calendar(id).is_some_and(|c| !c.hidden);
        let all = self.fetched.iter().filter(|f| shown(f.0));
        let mut agenda: Vec<Meeting> = all.flat_map(|f| f.1.iter().cloned()).collect();
        // Of the same meeting in two calendars, the one with a link is kept.
        let order = |m: &Meeting| (m.start, !m.all_day, m.end, m.title.clone(), m.link.is_none());
        agenda.sort_by_cached_key(order);
        agenda.dedup_by(|a, b| (a.start, a.end, &a.title) == (b.start, b.end, &b.title));
        self.agenda = agenda;
    }

    /// The event on a visible row.
    pub fn event(&self, row: usize) -> Option<&Meeting> {
        self.agenda.get(self.first_item() + row)
    }

    /// The day of the event on a visible row, if the row above does not say it already.
    pub fn day(&self, row: usize, now: u64) -> Option<String> {
        let today = (now as i64 / MINUTE as i64 + self.utc_offset_minutes).div_euclid(1440);
        let day = |row| self.event(row).map(|m| m.day().max(today));
        let this = day(row)?;
        if row > 0 && day(row - 1) == Some(this) {
            return None;
        }
        Some(match this - today {
            0 => "Today".into(),
            1 => "Tomorrow".into(),
            _ => day_name(this),
        })
    }

    /// When an event is, as short as possible.
    pub fn hours(&self, m: &Meeting, now: u64) -> String {
        match m {
            Meeting { all_day: true, .. } => "All day".into(),
            _ if m.start <= now => format!("Now, until {}", time_of_day(m.end, m.offset)),
            _ if m.end == m.start => time_of_day(m.start, m.offset),
            _ => format!(
                "{} – {}",
                time_of_day(m.start, m.offset),
                time_of_day(m.end, m.offset)
            ),
        }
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
        self.drop_thumbs();
    }

    pub fn thumb(&self, path: &str) -> Option<&Image> {
        self.thumbs.iter().find(|t| t.0 == path).map(|t| &t.1)
    }

    pub fn set_thumb(&mut self, path: String, image: Image) {
        self.thumbs.retain(|t| t.0 != path);
        self.thumbs.push((path, image));
        self.drop_thumbs();
    }

    /// Forgets the pictures of files that have left the shelf.
    fn drop_thumbs(&mut self) {
        self.thumbs.retain(|t| self.shelf.contains(&t.0));
    }

    pub fn show(&mut self, page: Page) {
        self.page = page;
        self.assistant = None;
        self.list = None;
        self.close_notice();
    }

    fn close_notice(&mut self) {
        (self.opened, self.laid) = (None, Laid::default());
        self.scroll = 0;
    }

    /// The pointer has left, and the island closes. Next time it opens on the music,
    /// unless the person wants it back as it was.
    pub fn leave(&mut self) {
        if !self.look.reopens() {
            self.show(Page::Home);
        }
    }

    /// Length, visible rows and items in a row.
    fn length(&self) -> (usize, usize, usize) {
        match self.page {
            _ if self.open_list() == Some(List::Apps) => (self.apps.len(), PROFILE_ROWS, 1),
            _ if self.open_list().is_some() => (0, 0, 1),
            Page::Shelf => (self.shelf.len(), SHELF_ROWS, SHELF_COLUMNS),
            Page::Clipboard => (self.clips.len(), CLIP_ROWS, 1),
            Page::Calendar => (self.agenda.len(), EVENT_ROWS, 1),
            Page::Notes => (self.notes.listed().count(), NOTE_ROWS, 1),
            Page::Notices if self.opened.is_some() => {
                (self.laid.lines.len() - self.laid.heads, NOTICE_LINES, 1)
            }
            Page::Notices => (self.notices.len(), NOTICE_ROWS, 1),
            Page::Settings => match self.assistant() {
                Some(agent) => (self.profiles(agent).count(), PROFILE_ROWS, 1),
                None => (0, 0, 1),
            },
            _ => (0, 0, 1),
        }
    }

    /// The assistant whose profiles are on show.
    fn assistant(&self) -> Option<Agent> {
        self.assistant.filter(|_| self.tab == Tab::Claude)
    }

    fn open_list(&self) -> Option<List> {
        self.list.filter(|l| l.page() == self.page)
    }

    /// The app on a visible row.
    pub fn app(&self, row: usize) -> Option<&App> {
        self.apps.get(self.first_item() + row)
    }

    pub fn profiles(&self, agent: Agent) -> impl Iterator<Item = &Profile> {
        self.links.profiles.iter().filter(move |p| p.agent == agent)
    }

    /// One of the visible profiles.
    pub fn profile(&self, row: usize) -> Option<&Profile> {
        self.profiles(self.assistant()?).nth(self.first_item() + row)
    }

    /// The first visible row.
    pub fn first_row(&self) -> usize {
        let (len, rows, columns) = self.length();
        self.scroll.min(len.div_ceil(columns).saturating_sub(rows))
    }

    /// The index of the first visible item.
    pub fn first_item(&self) -> usize {
        self.first_row() * self.length().2
    }

    pub fn scroll_by(&mut self, rows: i32) {
        let front = self
            .front()
            .filter(|i| self.alerts[*i].is_message() && !self.notes.writing);
        if let Some(reply) = front.and_then(|i| self.alerts[i].reply.as_mut()) {
            let last = reply.lines.len().saturating_sub(MESSAGE_LINES);
            reply.top = reply.top.saturating_add_signed(rows as isize).min(last);
            return;
        }
        self.scroll = self.first_row().saturating_add_signed(rows as isize);
        self.scroll = self.first_row();
    }

    /// The place of the note on a visible row.
    pub fn note(&self, row: usize) -> Option<usize> {
        self.notes.listed().nth(self.first_item() + row)
    }

    /// Text from the keyboard or the clipboard.
    pub fn write(&mut self, text: &str) {
        if self.notes.writing {
            self.notes.write(text);
        } else if let Some(reply) = self.written_reply() {
            reply.field.insert(text);
        }
    }

    fn written_reply(&mut self) -> Option<&mut Reply> {
        self.alerts.iter_mut().find(|a| is_answered(a))?.reply.as_mut()
    }

    pub fn edit(&mut self, edit: Edit) {
        if self.notes.writing {
            self.notes.edit(edit);
        } else if let Some(reply) = self.written_reply() {
            reply.field.edit(edit);
        }
    }

    /// Whether what is being written can have several lines.
    pub fn takes_lines(&self) -> bool {
        self.notes.plain || !self.notes.writing
    }

    /// The Enter key: done with what is written.
    pub fn enter(&mut self, now: u64) -> Option<Effect> {
        if self.notes.writing {
            self.keep_note()
        } else {
            self.act(Action::Send, now)
        }
    }

    /// The Escape key: forgets what is written.
    pub fn escape(&mut self) {
        if self.notes.writing {
            self.notes.cancel();
        } else if let Some(reply) = self.written_reply() {
            (reply.field, reply.writing) = (Field::default(), false);
        }
    }

    /// Keeps what was written. The field stays open for the next thing to do.
    pub fn keep_note(&mut self) -> Option<Effect> {
        let more = self.notes.editing.is_none() && !self.notes.field.text.trim().is_empty();
        self.scroll = 0;
        let kept = self.notes.keep();
        self.notes.writing = more;
        kept.then_some(Effect::Save)
    }

    /// The keyboard goes elsewhere, and what was written stays.
    pub fn stop_writing(&mut self) -> Option<Effect> {
        if let Some(reply) = self.written_reply() {
            reply.writing = false;
        }
        let effect = self.keep_note();
        self.notes.writing = false;
        effect
    }

    /// The file on a visible shelf tile.
    pub fn file(&self, tile: usize) -> Option<&String> {
        self.shelf.get(self.first_item() + tile)
    }

    pub fn act(&mut self, action: Action, now: u64) -> Option<Effect> {
        match action {
            Action::Previous => return Some(Effect::Previous),
            Action::PlayPause => return Some(Effect::PlayPause),
            Action::Next => return Some(Effect::Next),
            Action::DismissAlert => {
                self.put_away();
            }
            Action::Allow
            | Action::Always
            | Action::Deny
            | Action::Pick(_)
            | Action::Continue
            | Action::Send
            | Action::Back => {
                let effect = self.answer(action, now);
                self.face(now);
                return effect;
            }
            Action::Reply => {
                let effect = self.stop_writing();
                let front = self.front()?;
                self.alerts[front].reply.as_mut()?.writing = true;
                return effect;
            }
            Action::OpenAlert => {
                let Alert { source, tone, .. } = self.put_away()?;
                match source {
                    Source::Claude(e) if e.window != 0 => return Some(Effect::ShowWindow(e.window)),
                    Source::Meeting(link) => return link.map(Effect::OpenUrl),
                    Source::App(id) => return Some(open_app(&id)),
                    Source::Focus => {
                        self.focus.toggle(now);
                        return Some(Effect::Save);
                    }
                    Source::Update if tone == Tone::Info => return Some(Effect::Update),
                    _ => {}
                }
            }
            Action::Join => return self.meeting(now)?.link.clone().map(Effect::OpenUrl),
            Action::Show(page) => {
                let effect = self.stop_writing();
                self.show(page);
                return effect;
            }
            Action::PlainNotes(plain) => {
                self.stop_writing();
                self.notes.plain = plain;
                self.scroll = 0;
                return Some(Effect::Save);
            }
            Action::Write => self.notes.writing = true,
            Action::NoteOpen(row) => {
                // Anything unfinished first, which can move the others.
                let note = self.note(row).map(|i| self.notes.all[i].clone())?;
                let effect = self.stop_writing();
                let i = self.notes.all.iter().position(|n| *n == note)?;
                if !self.notes.plain {
                    self.notes.toggle(i);
                    return Some(Effect::Save);
                }
                self.notes.open(i);
                return effect;
            }
            Action::NoteRemove(row) => {
                let i = self.note(row)?;
                if self.notes.editing.is_some() {
                    self.notes.cancel();
                }
                self.notes.remove(i);
                return Some(Effect::Save);
            }
            Action::Tab(tab) => {
                self.tab = tab;
                self.assistant = None;
                self.scroll = 0;
            }
            Action::Assistant(assistant) => {
                self.assistant = assistant;
                self.scroll = 0;
            }
            Action::Connect(i) => {
                let profile = self.profile(i)?;
                return Some(Effect::Connect(profile.agent, profile.file.clone()));
            }
            Action::ForgetProfile(i) => {
                let profile = self.profile(i)?;
                return Some(Effect::ForgetProfile(profile.agent, profile.file.clone()));
            }
            Action::FindProfile => return Some(Effect::FindProfile),
            Action::AddCalendar => return Some(Effect::AddCalendar),
            Action::ShowCalendar(i) => {
                let calendar = self.calendars.get_mut(i)?;
                calendar.hidden = !calendar.hidden;
                self.arrange();
                return Some(Effect::Save);
            }
            Action::ForgetCalendar(i) => {
                return self.calendars.get(i).map(|c| Effect::ForgetCalendar(c.id));
            }
            Action::Event(row) => return self.event(row)?.link.clone().map(Effect::OpenUrl),
            Action::ForgetClips => {
                self.clear_clips();
                return Some(Effect::Save);
            }
            Action::Startup => return Some(Effect::Startup),
            Action::Switch(choice) => {
                self.look.choose(choice, self.look.yes(choice) as usize);
                return Some(Effect::Save);
            }
            Action::Hue(hue) => {
                self.look.hue = hue;
                return Some(Effect::Save);
            }
            Action::Notice(row) => {
                let i = self.first_item() + row;
                if i < self.notices.len() {
                    self.close_notice();
                    self.opened = Some(i);
                }
            }
            Action::NoticeBack => self.close_notice(),
            Action::NoticeOpen => return Some(open_app(&self.notices.get(self.opened?)?.app)),
            Action::NoticeCopy => {
                let Notice { title, text, .. } = self.notices.get(self.opened?)?;
                return Some(Effect::Copy(format!("{title}\n{text}").trim().into()));
            }
            Action::NoticeRemove => {
                let i = self.opened.filter(|i| *i < self.notices.len())?;
                self.notices.remove(i);
                self.close_notice();
                return Some(Effect::Save);
            }
            Action::ForgetNotices => {
                self.notices = Vec::new();
                self.close_notice();
                return Some(Effect::Save);
            }
            Action::List(list) => {
                if let Some(page) = list.map(List::page).filter(|p| *p != self.page) {
                    self.show(page);
                }
                self.list = list;
                self.scroll = 0;
            }
            Action::App(row) => {
                let i = self.first_item() + row;
                let app = self.apps.get_mut(i)?;
                app.muted = !app.muted;
                return Some(Effect::Save);
            }
            Action::Feature(feature) => {
                self.features.toggle(feature);
                self.clear_features();
                return Some(Effect::Save);
            }
            Action::CheckUpdate => {
                return match self.links.updates {
                    Updates::None => Some(Effect::CheckUpdate),
                    Updates::Found(_) => Some(Effect::Update),
                    Updates::Installing => None,
                };
            }
            Action::ShelfOpen(tile) => return self.file(tile).cloned().map(Effect::OpenFile),
            Action::ShelfRemove(tile) => {
                let index = self.first_item() + tile;
                if index < self.shelf.len() {
                    self.shelf.remove(index);
                    self.drop_thumbs();
                    return Some(Effect::Save);
                }
            }
            Action::ClipCopy(row) => {
                let text = self.clips.get(self.first_item() + row)?.clone();
                self.scroll = 0;
                self.add_clip(text.clone());
                return Some(Effect::Copy(text));
            }
            Action::Style(style) => {
                let again = self.look.style == style;
                if !again {
                    self.look.style = style;
                    self.backdrop = None;
                }
                // Choosing it again is how to change the picture.
                return Some(if style == Style::Picture && (again || !self.has_picture) {
                    Effect::PickPicture
                } else {
                    Effect::Save
                });
            }
            Action::Choose(choice, answer) => {
                self.look.choose(choice, answer);
                return Some(Effect::Save);
            }
            Action::Screen(i) => {
                let others = (0..self.chosen.len()).any(|n| n != i && self.chosen[n]);
                let chosen = self.chosen.get_mut(i)?;
                if *chosen && !others {
                    return None;
                }
                *chosen = !*chosen;
                return Some(Effect::Save);
            }
            Action::FocusToggle => {
                self.focus.toggle(now);
                return Some(Effect::Save);
            }
            Action::FocusReset => {
                self.focus = Focus {
                    minutes: self.focus.minutes,
                    ..Default::default()
                };
                return Some(Effect::Save);
            }
            // The length can only be set while its buttons are on show.
            Action::FocusShorter | Action::FocusLonger if !self.focus.adjustable() => {}
            Action::FocusShorter => {
                self.focus.minutes = self.focus.minutes.saturating_sub(5).max(5);
                return Some(Effect::Save);
            }
            Action::FocusLonger => {
                self.focus.minutes = (self.focus.minutes + 5).min(120);
                return Some(Effect::Save);
            }
        }
        None
    }

    /// Takes the alert in front off the island.
    fn put_away(&mut self) -> Option<Alert> {
        let alert = self.alerts.remove(self.front()?);
        if let Some(e) = alert.session().filter(|_| alert.reply.is_some()) {
            self.set_aside.push(e.session.clone());
        }
        Some(alert)
    }

    /// Moves the card in front along, and hands the answer over once it is complete.
    fn answer(&mut self, action: Action, now: u64) -> Option<Effect> {
        self.face(now);
        if now < self.facing.2 + SETTLE {
            return None;
        }
        let front = self.front()?;
        let alert = &mut self.alerts[front];
        let question = alert.question().map(|q| (q.options.len(), q.multi));
        let is_message = alert.is_message();
        let reply = alert.reply.as_mut()?;
        let answer = match (action, question) {
            (Action::Allow, None) if !is_message => Answer::Allow,
            (Action::Always, None) if !is_message => Answer::Always,
            (Action::Deny, None) if !is_message => Answer::Deny,
            (Action::Send, None) if reply.is_written() => Answer::Said(reply.field.text.trim().into()),
            (Action::Pick(i), Some((options, multi))) if i < options => {
                let picked = &mut reply.picked[reply.step];
                if multi {
                    match picked.iter().position(|p| *p == i) {
                        Some(at) => {
                            picked.remove(at);
                        }
                        None => picked.push(i),
                    }
                    picked.sort_unstable();
                    return None;
                }
                // One of the two, and this came last.
                *picked = vec![i];
                reply.field = Field::default();
                self.next_question(front)?
            }
            (Action::Send, Some((_, false))) if reply.is_written() => {
                reply.picked[reply.step].clear();
                self.next_question(front)?
            }
            (Action::Continue | Action::Send, Some((_, true)))
                if reply.is_written() || !reply.picked[reply.step].is_empty() =>
            {
                self.next_question(front)?
            }
            (Action::Back, Some(_)) => {
                reply.go_to(reply.step.saturating_sub(1));
                return None;
            }
            _ => return None,
        };
        let alert = self.alerts.remove(front);
        let event = alert.session()?;
        if is_message {
            self.sent_on.push(event.session.clone());
        }
        Some(Effect::Answer {
            hook: event.reply,
            answer,
            window: event.window,
        })
    }

    /// Goes to the next question. After the last one, returns the whole answer.
    fn next_question(&mut self, front: usize) -> Option<Answer> {
        let reply = self.alerts[front].reply.as_mut()?;
        if reply.step + 1 == reply.picked.len() {
            reply.said[reply.step] = std::mem::take(&mut reply.field).text;
            let said = reply.said.iter().map(|s| s.trim().to_string());
            let picked = std::mem::take(&mut reply.picked);
            return Some(Answer::Picked(picked.into_iter().zip(said).collect()));
        }
        reply.go_to(reply.step + 1);
        None
    }

    /// Notices when another card or question has come to the front.
    fn face(&mut self, now: u64) {
        let front = self
            .alert()
            .and_then(|a| Some((a.session()?.reply, a.reply.as_ref()?.step)));
        // A short notice in front does not make the card behind it new.
        let Some((hook, step)) = front else { return };
        if (hook, step) != (self.facing.0, self.facing.1) {
            self.facing = (hook, step, now);
        }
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
        self.agenda.retain(|m| now < m.end.max(m.start + MINUTE));
        let due = |m: &&Meeting| !m.all_day && now + REMIND_BEFORE >= m.start && now < m.start + JOIN_AFTER;
        let new = |m: &&Meeting| !self.announced.iter().any(|a| a.0 == m.start && a.1 == m.title);
        if let Some(m) = self.agenda.iter().filter(due).find(new).cloned() {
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
        let hovered = self.hovered;
        // Nobody should have it taken away while they read.
        let hold = |a: &Alert| match a.source {
            Source::App(_) if hovered => HOLD,
            _ => 0,
        };
        for a in &mut self.alerts {
            if is_answered(a) || (hovered && a.is_message()) {
                a.expires = a.expires.map(|_| now + REPLY_FOR);
            }
        }
        self.alerts
            .retain(|a| a.expires.is_none_or(|t| now < t + hold(a)));
        self.notices.retain(|n| now < n.at + NOTICE_AGE);
        if self.hovered && self.page == Page::Notices {
            self.unseen = 0;
        }
        self.unseen = self.unseen.min(self.notices.len());
        if self.opened.is_some_and(|i| i >= self.notices.len()) {
            self.close_notice();
        }
        self.level = self.level.filter(|(_, until)| now < *until);
        if !Self::pages(self.features).any(|p| p == self.page) {
            let first = Self::pages(self.features).next();
            self.show(first.unwrap_or(Page::Settings));
        }
        self.face(now);
    }

    /// When the island next changes by itself. Nothing polls, so this has to
    /// cover every label that counts down.
    pub fn next_change(&self, now: u64) -> Option<u64> {
        let mut times: Vec<u64> = self.alerts.iter().filter_map(|a| a.expires).collect();
        if self.hovered {
            times.extend_from_within(..);
            let held = times.len() / 2;
            times[held..].iter_mut().for_each(|t| *t += HOLD);
        }
        if !self.alerts.is_empty() {
            times.extend([self.open_until, self.called_until]);
        }
        times.extend(self.level.map(|l| l.1));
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
            times.push(ends);
            if focus_page || shape == Shape::FocusChip {
                let left = ends.saturating_sub(now);
                times.push(ends - (left.max(1) - 1) / SECOND * SECOND);
            }
        }
        if let Some(track) = self.track.as_ref().filter(|t| t.playing) {
            let shown = matches!(
                shape,
                Shape::Open {
                    body: Some(Body { page: Page::Home, .. }),
                    ..
                }
            );
            if shown && track.duration > 0 {
                times.push(now + SECOND - track.position_at(now) % SECOND);
            }
        }
        for m in &self.agenda {
            times.push(m.end.max(m.start + MINUTE));
            if m.all_day {
                continue;
            }
            let marks = [MENTION_BEFORE, REMIND_BEFORE, 0].map(|before| m.start.saturating_sub(before));
            times.extend(marks);
            times.extend([m.start + JOIN_AFTER, m.start + 15 * MINUTE]);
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
    pub fn when(&self, m: &Meeting, now: u64) -> String {
        if m.start > now + 60 * MINUTE {
            let today = (now as i64 / MINUTE as i64 + self.utc_offset_minutes).div_euclid(1440);
            let day = if m.day() > today { "tomorrow at" } else { "at" };
            return format!("{day} {}", time_of_day(m.start, m.offset));
        }
        starts_in(m.start, now)
    }
}

fn time_of_day(at: u64, offset: i64) -> String {
    let minutes = (at as i64 / MINUTE as i64 + offset).rem_euclid(1440);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn starts_in(start: u64, now: u64) -> String {
    match start.saturating_sub(now).div_ceil(MINUTE) {
        0 => "now".into(),
        n => format!("in {n} min"),
    }
}

/// "24:59", rounded up, so that a timer ends when it reads zero.
pub fn countdown(left: u64) -> String {
    clock(left.div_ceil(SECOND))
}

/// "3:07" or "1:02:03"
pub fn clock(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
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
            ..Default::default()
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
        alert: Some(Card::Plain),
        body: None,
    };

    fn asking(hook: u64, ask: Ask) -> Event {
        Event {
            reply: hook,
            ask: Some(ask),
            ..event("a", permission(1))
        }
    }

    fn permit() -> Ask {
        Ask::Permit {
            about: "List files".into(),
            text: "ls".into(),
            always: None,
        }
    }

    #[test]
    fn a_permission_is_answered_from_the_card() {
        let mut s = State::default();
        s.claude(asking(5, permit()), 0, false);
        s.claude(asking(6, permit()), 0, false);
        s.tick(0);
        assert_eq!(s.hooks().count(), 2, "the same request twice needs two answers");
        assert_eq!(s.act(Action::Allow, SETTLE - 1), None, "too soon to be meant");
        s.device_connected("Buds", None, 100);
        assert_eq!(s.shape(200), Shape::Notice);
        s.hovered = true;
        assert!(matches!(
            s.shape(200),
            Shape::Open {
                alert: Some(Card::Permit { .. }),
                body: None
            }
        ));
        s.tick(200);
        let answer = |hook, answer| {
            Some(Effect::Answer {
                hook,
                answer,
                window: 7,
            })
        };
        assert_eq!(s.act(Action::Allow, 1_000), answer(5, Answer::Allow));
        s.tick(1_000);
        assert_eq!(
            s.act(Action::Deny, 1_100),
            None,
            "the next card has just appeared"
        );
        assert_eq!(s.act(Action::Deny, 1_600), answer(6, Answer::Deny));
        assert_eq!(s.hooks().count(), 0);
    }

    #[test]
    fn questions_come_one_after_the_other() {
        let question = |multi| Question {
            text: "Which?".into(),
            options: vec![("A".into(), String::new()), ("B".into(), String::new())],
            multi,
        };
        let mut s = State::default();
        s.claude(
            asking(5, Ask::Questions(vec![question(false), question(true)])),
            0,
            false,
        );
        s.tick(0);
        assert_eq!(s.act(Action::Pick(7), 1_000), None);
        assert_eq!(s.act(Action::Pick(0), 1_000), None);
        s.tick(1_000);
        assert_eq!(s.act(Action::Pick(0), 1_050), None, "a double click is one click");
        assert_eq!(s.act(Action::Continue, 2_000), None, "nothing is chosen yet");
        s.act(Action::Back, 2_000);
        s.act(Action::Pick(1), 3_000);
        for (i, t) in [(1, 4_000), (0, 4_100), (1, 4_200)] {
            assert_eq!(s.act(Action::Pick(i), t), None);
        }
        let Some(Effect::Answer { answer, .. }) = s.act(Action::Continue, 5_000) else {
            panic!("no answer");
        };
        assert_eq!(
            answer,
            Answer::Picked(vec![(vec![1], "".into()), (vec![0], "".into())])
        );
        assert!(s.alerts.is_empty());
    }

    #[test]
    fn a_question_takes_words_of_ones_own() {
        let mut s = State::default();
        let question = |multi| Question {
            text: "?".into(),
            options: vec![("a".into(), String::new()), ("b".into(), String::new())],
            multi,
        };
        s.claude(
            asking(5, Ask::Questions(vec![question(false), question(true)])),
            0,
            false,
        );
        s.tick(0);
        assert_eq!(s.act(Action::Send, 1_000), None, "nothing is written");
        s.act(Action::Reply, 1_000);
        assert!(s.writing() && matches!(s.shape(MINUTE), Shape::Open { body: None, .. }));
        s.write("mine");
        s.write("\nand more ");
        assert_eq!(s.enter(1_000), None, "there is another question");
        assert!(!s.writing());
        s.act(Action::Reply, 2_000);
        s.write("c");
        s.stop_writing();
        s.act(Action::Pick(1), 2_000);
        // Back and forth, everything is still there.
        s.act(Action::Back, 3_000);
        assert_eq!(
            s.alert().unwrap().reply.as_ref().unwrap().field.text,
            "mine\nand more "
        );
        s.act(Action::Send, 4_000);
        let Some(Effect::Answer { answer, .. }) = s.act(Action::Continue, 5_000) else {
            panic!("no answer");
        };
        let all = vec![(vec![], "mine\nand more".into()), (vec![1], "c".into())];
        assert_eq!(answer, Answer::Picked(all));
    }

    #[test]
    fn claude_gets_its_next_message_from_here() {
        let next = |s: &mut State, now, in_view| {
            let mut e = asking(5, Ask::Next("Done. Push?".into()));
            e.kind = Kind::Finished;
            s.claude(e, now, in_view);
        };
        let mut s = State::default();
        next(&mut s, 0, true);
        assert_eq!(s.hooks().count(), 0, "whoever looks at it can write there");
        next(&mut s, 0, false);
        s.tick(0);
        assert_eq!(s.hooks().count(), 1);
        assert_eq!(s.act(Action::Allow, 1_000), None);
        s.act(Action::Reply, 1_000);
        s.write("yes");
        // Nothing takes the card away from under the letters.
        s.tick(REPLY_FOR * 3);
        let mut other = asking(6, permit());
        other.session = "other".into();
        s.claude(other, REPLY_FOR * 3, false);
        assert!(s.alert().unwrap().is_message());
        let Some(Effect::Answer { hook: 5, answer, .. }) = s.enter(REPLY_FOR * 3 + SECOND) else {
            panic!("not sent");
        };
        assert_eq!(answer, Answer::Said("yes".into()));
        assert!(
            !s.writing() && s.alert().unwrap().reply.is_some(),
            "the request is next"
        );

        let mut s = State::default();
        next(&mut s, 0, false);
        s.tick(REPLY_FOR);
        assert!(s.alerts.is_empty(), "Claude does not wait forever");
        for i in 0..=REPLIES as u64 {
            next(&mut s, i * MINUTE, false);
            s.tick(i * MINUTE);
            let may = s.hooks().count() == 1;
            assert_eq!(may, i < REPLIES as u64);
            s.write("not in the field");
            s.act(Action::Reply, i * MINUTE);
            s.write("on");
            assert_eq!(s.enter(i * MINUTE + SECOND).is_some(), may);
        }
        let mut written = asking(0, permit());
        (written.kind, written.ask) = (Kind::Cleared, None);
        s.claude(written, 0, false);
        next(&mut s, 0, false);
        assert_eq!(s.hooks().count(), 1);
        s.look.choose(Choice::Replies, 1);
        next(&mut s, 0, false);
        assert_eq!(s.hooks().count(), 0);
    }

    #[test]
    fn one_screen_always_keeps_its_island() {
        let mut s = State {
            chosen: vec![true, false],
            ..Default::default()
        };
        assert_eq!(s.act(Action::Screen(0), 0), None, "the last one stays");
        assert_eq!(s.act(Action::Screen(1), 0), Some(Effect::Save));
        assert_eq!(s.chosen, [true, true]);
        s.act(Action::Screen(0), 0);
        assert_eq!(s.chosen, [false, true]);
        assert_eq!(s.act(Action::Screen(5), 0), None);
    }

    #[test]
    fn a_card_put_away_stays_away() {
        let mut s = State::default();
        s.claude(asking(5, permit()), 0, false);
        s.act(Action::DismissAlert, 1);
        s.claude(event("a", Kind::Waiting), 6_000, false);
        assert!(s.alerts.is_empty(), "the session's own reminder is not news");
        s.claude(event("a", ran(1)), 7_000, false);
        s.claude(event("a", Kind::Waiting), 90_000, false);
        assert_eq!(s.alerts.len(), 1);
        s.claude(asking(5, permit()), 91_000, false);
        s.hook_gone(5);
        assert!(s.alerts.is_empty(), "it was answered in the terminal");
    }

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
    fn an_alert_for_the_window_in_front_is_brief() {
        let mut s = State::default();
        s.claude(event("a", permission(1)), 50, true);
        assert_eq!(s.shape(51), ALERT_ONLY);
        assert_eq!(s.shape(50 + GLANCE_FOR), Shape::AlertChip);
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
            ..Default::default()
        };
        let feed = Feed {
            meetings: vec![m],
            ..Default::default()
        };
        let mut s = State::default();
        s.add_calendar("https://a/".into(), 1).unwrap();
        s.set_feed(1, feed.clone());
        assert_eq!(s.next_change(0), Some(85 * MINUTE));
        assert_eq!(s.shape(85 * MINUTE), Shape::MeetingChip);
        assert_eq!(s.next_change(85 * MINUTE), Some(86 * MINUTE));

        s.tick(95 * MINUTE);
        assert_eq!(s.alert().unwrap().detail, "Starts in 5 min · click to join");
        assert_eq!(s.act(Action::OpenAlert, 95 * MINUTE), link.map(Effect::OpenUrl));
        s.set_feed(1, feed);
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
        let when = |start| {
            let m = Meeting {
                start,
                offset: 60,
                ..Default::default()
            };
            s.when(&m, 8 * hour)
        };
        assert_eq!(when(14 * hour + 30 * MINUTE), "at 15:30");
        assert_eq!(when(23 * hour + 5 * MINUTE), "tomorrow at 00:05");
        assert_eq!(when(8 * hour), "now");
    }

    #[test]
    fn calendars_make_one_agenda_and_can_be_hidden() {
        let hour = 60 * MINUTE;
        let event = |start: u64, title: &str, link: Option<&str>| Meeting {
            start: start * hour,
            end: (start + 1) * hour,
            title: title.into(),
            link: link.map(String::from),
            ..Default::default()
        };
        let feed = |name: &str, meetings| Feed {
            name: name.into(),
            meetings,
        };
        let mut s = State::default();
        s.show(Page::Calendar);
        s.add_calendar("https://calendar.google.com/a".into(), 1).unwrap();
        s.add_calendar("https://outlook.live.com/b".into(), 2).unwrap();
        assert!(s.add_calendar("https://outlook.live.com/b".into(), 3).is_err());
        assert_eq!(
            (s.calendars[1].name.as_str(), s.calendars[1].color),
            ("Outlook", 1)
        );
        let holiday = Meeting {
            end: 48 * hour,
            all_day: true,
            ..event(24, "Holiday", None)
        };
        let private = vec![event(10, "Sync", None), event(30, "Dentist", None), holiday];
        assert!(s.set_feed(1, feed("Me", private)));
        assert!(!s.set_feed(2, feed("", vec![event(10, "Sync", Some("https://zoom.us/j/1"))])));
        assert!(!s.incomplete());
        s.feed_failed(2);
        assert!(
            s.incomplete() && s.agenda.len() == 3,
            "the last known events stay"
        );
        assert!(!s.set_feed(9, feed("Gone", vec![event(11, "No", None)])));
        s.tick(8 * hour);
        let titles = |s: &State| s.agenda.iter().map(|m| m.title.clone()).collect::<Vec<_>>();
        assert_eq!(
            titles(&s),
            ["Sync", "Holiday", "Dentist"],
            "the same one shows once"
        );
        assert!(s.act(Action::Event(0), 0).is_some(), "with the link");
        let days: Vec<_> = (0..4).map(|i| s.day(i, 8 * hour)).collect();
        assert_eq!(days, [Some("Today".into()), Some("Tomorrow".into()), None, None]);
        assert_eq!(s.hours(&s.agenda[0], 8 * hour), "10:00 – 11:00");
        assert_eq!(s.hours(&s.agenda[1], 8 * hour), "All day");

        assert_eq!(s.act(Action::ShowCalendar(0), 0), Some(Effect::Save));
        assert_eq!(titles(&s), ["Sync"]);
        s.act(Action::ShowCalendar(0), 0);
        s.tick(23 * hour + 59 * MINUTE);
        assert_eq!(titles(&s), ["Holiday", "Dentist"]);
        assert!(s.alert().is_none(), "a whole day is not announced");
        assert_eq!(s.meeting(24 * hour).unwrap().title, "Dentist");
        assert_eq!(
            s.act(Action::ForgetCalendar(0), 0),
            Some(Effect::ForgetCalendar(1))
        );
        s.forget_calendar(1);
        s.tick(24 * hour);
        assert!(s.agenda.is_empty());
        s.add_calendar("https://c/".into(), 4).unwrap();
        assert_eq!(s.calendars[1].color, 0, "a colour comes free again");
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
        assert_eq!(s.next_change(0), Some(SECOND));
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
        assert_eq!(countdown(61 * SECOND), "1:01");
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
    fn tiles_follow_the_scroll_position() {
        let mut s = State::default();
        s.add_files((0..13).map(|i| format!("f{i}")).collect());
        s.show(Page::Shelf);
        s.scroll_by(99);
        assert_eq!((s.first_row(), s.first_item()), (2, 8));
        assert_eq!(
            s.act(Action::ShelfOpen(4), 0),
            Some(Effect::OpenFile("f0".into()))
        );
        assert_eq!(
            s.act(Action::ShelfOpen(5), 0),
            None,
            "an empty place in the last row"
        );
        assert_eq!(s.act(Action::ShelfRemove(4), 0), Some(Effect::Save));
        assert_eq!(s.first_row(), 1, "no empty rows after a removal");
        s.scroll_by(-99);
        assert_eq!(s.file(0).unwrap(), "f12");
    }

    #[test]
    fn pictures_leave_with_their_files() {
        let mut s = State::default();
        s.add_files(vec!["a".into(), "b".into()]);
        s.show(Page::Shelf);
        for path in ["a", "b", "never added"] {
            s.set_thumb(path.into(), Image::default());
        }
        assert_eq!(s.thumbs.len(), 2);
        // "b" is first.
        s.act(Action::ShelfRemove(0), 0);
        assert!(s.thumb("b").is_none() && s.thumb("a").is_some());
    }

    #[test]
    fn music_shows_only_while_playing() {
        let song = |playing| {
            let title = "a".into();
            Some(Track {
                title,
                playing,
                duration: 60_000,
                position: 10_000,
                as_of: 0,
                ..Default::default()
            })
        };
        let mut s = State {
            track: song(true),
            ..Default::default()
        };
        s.track = song(true);
        assert_eq!(s.shape(5_000), Shape::MusicChip);
        assert_eq!(s.track.as_ref().unwrap().position_at(5_000), 15_000);
        assert_eq!(s.track.as_ref().unwrap().position_at(90_000), 60_000);
        s.track = song(false);
        assert_eq!(s.shape(6_000), Shape::Rest);
        assert_eq!(s.track.as_ref().unwrap().position_at(9_000), 10_000);
    }

    #[test]
    fn small_news_takes_one_line() {
        let mut s = State::default();
        s.device_connected("Buds", Some(60), 0);
        assert_eq!(s.shape(1), Shape::Notice);
        assert_eq!(s.alert().unwrap().detail, "60%");
        s.tick(4_000);
        assert_eq!(s.shape(4_000), Shape::Rest);
        assert_eq!(clock(3_723), "1:02:03");
    }

    #[test]
    fn an_update_shows_briefly_and_a_click_asks_for_it() {
        let mut s = State::default();
        s.update_ready("0.3.0", 0);
        assert_eq!(s.shape(1), Shape::Notice);
        assert_eq!(s.act(Action::OpenAlert, 1), Some(Effect::Update));
        s.update_ready("0.3.0", 0);
        s.tick(12_000);
        assert_eq!(s.shape(12_000), Shape::Rest);
        // "Updated" is news, not an offer.
        s.updated("0.3.0", 0);
        assert_eq!(s.act(Action::OpenAlert, 1), None);
    }

    #[test]
    fn keys_answer_only_what_is_on_show() {
        let mut s = State::default();
        assert_eq!(s.wanted_keys(), 0);
        s.claude(asking(5, permit()), 0, false);
        assert_eq!(s.wanted_keys(), 0b10_0000_0011, "allow, deny and reply");
        assert_eq!(s.press_key(4, 1_000), None, "there is nothing to pick");
        // Long after the card has closed, the first press opens it again.
        s.tick(20_000);
        assert_eq!(s.shape(20_000), Shape::AlertChip);
        assert_eq!(s.press_key(0, 20_000), None);
        assert!(matches!(s.shape(20_000), Shape::Open { .. }));
        assert_eq!(s.press_key(0, 20_100), None, "nobody reads that fast");
        assert!(matches!(
            s.press_key(0, 21_000),
            Some(Effect::Answer {
                hook: 5,
                answer: Answer::Allow,
                ..
            })
        ));
        assert_eq!(s.wanted_keys(), 0);
        s.claude(asking(6, permit()), 30_000, false);
        s.act(Action::Feature(Feature::Shortcuts), 30_000);
        assert_eq!(s.wanted_keys(), 0);
    }

    #[test]
    fn a_feature_that_is_off_leaves_nothing_behind() {
        let mut s = State::default();
        s.add_clip("a".into());
        s.set_sensors([Some("Zoom".into()), None], 0);
        assert_eq!(s.shape(0), Shape::Notice);
        s.tick(5_000);
        assert_eq!(s.shape(5_000), Shape::Privacy { both: false });
        for f in [
            Feature::Clipboard,
            Feature::Privacy,
            Feature::Music,
            Feature::Meetings,
        ] {
            s.act(Action::Feature(f), 5_000);
        }
        s.tick(5_000);
        assert!(s.clips.is_empty());
        assert_eq!(s.shape(5_000), Shape::Rest);
        assert_eq!(s.page, Page::Notices, "the first page that is left");
    }

    #[test]
    fn only_chosen_apps_may_speak() {
        let mut s = State::default();
        s.notify("wa", "Sara", "Hello", None, 0);
        assert!(s.alert().is_none(), "nobody knows this app");
        assert!(s.meet("wa", "WhatsApp") && !s.meet("wa", "WhatsApp"));
        s.notify("wa", "Sara", "Hello", None, 0);
        assert_eq!(s.alert().unwrap().detail, "WhatsApp · Hello");
        assert!(matches!(s.shape(100), Shape::Open { .. }));
        let open = s.act(Action::OpenAlert, 200);
        assert_eq!(open, Some(Effect::OpenUrl("shell:AppsFolder\\wa".into())));
        s.act(Action::List(Some(List::Apps)), 0);
        assert_eq!(s.page, Page::Notices, "they open in place of their own page");
        assert_eq!(s.act(Action::App(0), 0), Some(Effect::Save));
        s.notify("wa", "Sara", "Hello", None, 300);
        assert!(s.alert().is_none());
        s.claude(asking(5, permit()), 400, false);
        s.meet("mail", "Mail");
        s.notify("mail", "Karim", "Hi", None, 500);
        assert!(s.alert().unwrap().reply.is_some(), "a question stays in front");
    }

    #[test]
    fn a_page_opens_its_own_settings() {
        let mut s = State {
            track: Some(Track::default()),
            hovered: true,
            ..State::default()
        };
        let body = |s: &State| match s.shape(0) {
            Shape::Open { body: Some(b), .. } => b,
            other => panic!("{other:?}"),
        };
        for page in State::pages(s.features).filter(|p| List::of(*p).is_some()) {
            s.act(Action::Show(page), 0);
            assert_eq!(body(&s).list, None);
            s.act(Action::List(List::of(page)), 0);
            assert_eq!((body(&s).page, body(&s).list), (page, List::of(page)));
            assert!(!body(&s).track, "the cover does not belong there");
            s.act(Action::List(None), 0);
            assert_eq!((body(&s).page, body(&s).list), (page, None));
        }
        s.act(Action::List(Some(List::Music)), 0);
        s.leave();
        assert_eq!((s.page, body(&s).list), (Page::Home, None), "closed again");
        assert_eq!(List::of(Page::Focus), None);
    }

    #[test]
    fn past_notifications_can_be_read_again() {
        let day = 24 * 60 * MINUTE;
        let mut s = State::default();
        s.meet("wa", "WhatsApp");
        s.notify("wa", "Sara", "one\ntwo", None, day);
        s.notify("wa", "", "three", None, day + MINUTE);
        assert_eq!((s.notices.len(), s.unseen), (2, 2));
        assert_eq!(s.alerts.len(), 1, "the newer one takes the place of the older");
        s.act(Action::DismissAlert, day + MINUTE);
        s.hovered = true;
        s.act(Action::Show(Page::Notices), day + MINUTE);
        s.tick(day + MINUTE);
        assert_eq!(s.unseen, 0);
        s.act(Action::Notice(1), 2 * day);
        assert!(
            s.unread_notice()
                .is_some_and(|n| n.0 == "Sara" && n.1 == "one\ntwo" && !n.2)
        );
        // Another one arrives, and this one stays open.
        assert!(s.remember("wa", "Ali", "four", None, 2 * day));
        let copied = s.act(Action::NoticeCopy, 2 * day);
        assert_eq!(copied, Some(Effect::Copy("Sara\none\ntwo".into())));
        assert_eq!(s.came_exactly(day, 2 * day), "Yesterday, 00:00");
        assert_eq!(s.act(Action::NoticeRemove, 2 * day), Some(Effect::Save));
        let left: Vec<_> = s.notices.iter().map(|n| &n.title[..]).collect();
        assert_eq!(left, ["Ali", "WhatsApp"]);
        s.tick(8 * day + 2 * MINUTE);
        assert_eq!(s.notices.len(), 1, "after a week they go");
    }

    #[test]
    fn a_long_notification_stays_longer() {
        let stays = |text: &str, full: bool| {
            let mut s = State::default();
            s.look.choose(Choice::Text, !full as usize);
            s.meet("wa", "WhatsApp");
            s.notify("wa", "Sara", text, None, 0);
            s.alerts[0].expires.unwrap()
        };
        let long = "word ".repeat(40);
        assert_eq!(stays("Hi", true), 5 * SECOND);
        assert_eq!(stays(&long, true), 3 * SECOND + 60 * (4 + 210));
        assert!(stays(&long, false) < 7 * SECOND, "only what can be seen counts");
        assert_eq!(stays(&"word ".repeat(400), true), 39_240);
        // While somebody reads it, it stays.
        let mut s = State::default();
        s.meet("wa", "WhatsApp");
        s.notify("wa", "Sara", "Hi", None, 0);
        s.hovered = true;
        s.tick(10 * SECOND);
        assert_eq!(s.next_change(10 * SECOND), Some(25 * SECOND));
        s.hovered = false;
        s.tick(10 * SECOND);
        assert!(s.alerts.is_empty());
    }

    #[test]
    fn writing_keeps_a_card_away_until_it_is_called() {
        let mut s = State {
            hovered: true,
            page: Page::Notes,
            ..Default::default()
        };
        s.act(Action::Write, 0);
        s.write("milk");
        s.claude(asking(5, permit()), 0, false);
        assert!(matches!(s.shape(100), Shape::Open { body: Some(_), .. }));
        assert_eq!(s.press_key(0, 9_000), Some(Effect::Save), "the note is safe");
        assert!(matches!(s.shape(9_000), Shape::Open { body: None, .. }));
        assert!(matches!(s.press_key(0, 10_000), Some(Effect::Answer { .. })));
        assert_eq!(s.notes.all[0].text, "milk");
        s.act(Action::NoteOpen(0), 0);
        assert_eq!(s.notes.all[0].done, Some(true));
        s.act(Action::NoteRemove(0), 0);
        assert!(s.notes.all.is_empty());
    }

    #[test]
    fn the_volume_shows_for_a_moment() {
        let mut s = State::default();
        s.set_level(Level::Volume(40, false), 0);
        assert_eq!(s.shape(100), Shape::Level);
        assert_eq!(s.next_change(100), Some(LEVEL_FOR));
        s.tick(LEVEL_FOR);
        assert_eq!(s.shape(LEVEL_FOR), Shape::Rest);
        s.claude(asking(5, permit()), 9_000, false);
        s.set_level(Level::Volume(42, false), 9_000);
        assert!(
            matches!(s.shape(9_100), Shape::Open { .. }),
            "a question matters more"
        );
    }

    #[test]
    fn it_opens_on_the_music_or_where_it_was_left() {
        let mut s = State::default();
        s.show(Page::Notes);
        s.leave();
        assert_eq!(s.page, Page::Home);
        s.act(Action::Choose(Choice::Opens, 1), 0);
        s.show(Page::Focus);
        s.leave();
        assert_eq!(s.page, Page::Focus);
        for page in State::pages(Features::default()) {
            assert_eq!(Page::named(page.name()), Some(page));
        }
    }

    #[test]
    fn a_timer_goes_on_after_a_restart() {
        let mut focus = Focus {
            minutes: 50,
            ..Default::default()
        };
        focus.toggle(MINUTE);
        assert_eq!(focus.clone().resume(11 * MINUTE).left(11 * MINUTE), 40 * MINUTE);
        // It ran out while the computer was off.
        let over = focus.clone().resume(60 * MINUTE);
        assert_eq!((over.run, over.minutes), (Run::Stopped, 50));
        focus.toggle(11 * MINUTE);
        assert_eq!(focus.clone().resume(900 * MINUTE), focus);
    }
}
