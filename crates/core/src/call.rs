//! A call that is under way, whichever program it is in.

use crate::canvas::Image;
use crate::discord::Room;
use std::rc::Rc;

/// How many people there is room for.
pub const PEOPLE: usize = 4;
/// A program that lets go of the microphone for less than this is still in the
/// same call, in milliseconds.
const PAUSE: u64 = 10_000;

#[derive(Default)]
pub struct Call {
    /// The program's name for people.
    pub app: String,
    pub since: u64,
    /// Nobody hears the person.
    pub muted: bool,
    /// The person hears nobody, or nothing if that cannot be changed from here.
    pub deaf: Option<bool>,
    /// The call can be ended from here.
    pub leaves: bool,
    /// The program could say who is in it, if the person lets it.
    pub asks: bool,
    /// The person has to allow that there now.
    pub waits: bool,
    /// Everybody in it, if the program says.
    pub people: Vec<Person>,
}

#[derive(Default)]
pub struct Person {
    pub name: String,
    pub picture: Option<Rc<Image>>,
    pub speaks: bool,
}

/// The call that ended last, in case it goes on.
#[derive(Default)]
pub struct Ended {
    app: String,
    since: u64,
    at: u64,
}

impl Call {
    /// A call seems to begin, or one goes on that paused.
    pub fn begin(app: String, before: &Ended, now: u64) -> Self {
        let goes_on = before.app == app && now < before.at + PAUSE;
        Self {
            since: if goes_on { before.since } else { now },
            app,
            ..Default::default()
        }
    }

    pub fn end(self, now: u64) -> Ended {
        Ended {
            app: self.app,
            since: self.since,
            at: now,
        }
    }

    /// Takes what Discord says about the call. Those who talk come first if there are
    /// more than fit.
    pub fn fill(&mut self, room: &Room, faces: &[(String, Rc<Image>)]) {
        let person = |m: &crate::discord::Member| Person {
            name: m.name.clone(),
            picture: faces
                .iter()
                .find(|f| Some(&f.0) == m.picture.as_ref())
                .map(|f| f.1.clone()),
            speaks: m.speaks,
        };
        self.people = room.members.iter().map(person).collect();
        if self.people.len() > PEOPLE {
            self.people.sort_by_key(|p| !p.speaks);
        }
        (self.muted, self.deaf, self.leaves) = (room.muted || room.deaf, Some(room.deaf), true);
        (self.asks, self.waits) = (false, false);
    }

    /// How long it has lasted, in seconds.
    pub fn lasts(&self, now: u64) -> u64 {
        now.saturating_sub(self.since) / 1000
    }

    /// The people there is room for, and how many more there are.
    pub fn shown(&self) -> (&[Person], usize) {
        let room = if self.people.len() > PEOPLE {
            PEOPLE - 1
        } else {
            self.people.len()
        };
        (&self.people[..room], self.people.len() - room)
    }
}

/// Whether a program, by its name for people, uses the microphone for calls. A
/// browser may as well be taking dictation, so it does not count.
pub fn is_call_app(name: &str) -> bool {
    const APPS: [&str; 12] = [
        "WhatsApp",
        "Teams",
        "Discord",
        "Zoom",
        "Skype",
        "Slack",
        "Telegram",
        "Signal",
        "Viber",
        "Webex",
        "Messenger",
        "Phone Link",
    ];
    APPS.contains(&name)
}

/// The digits of the timer as dots, five in a row and seven rows, from the top.
pub fn dots(digit: u8) -> [u8; 7] {
    match digit {
        0 => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        1 => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        2 => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        3 => [0x0e, 0x11, 0x01, 0x06, 0x01, 0x11, 0x0e],
        4 => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        5 => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
        6 => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        7 => [0x1f, 0x01, 0x02, 0x04, 0x04, 0x08, 0x08],
        8 => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        _ => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
    }
}
