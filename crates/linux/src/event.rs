//! What the rest of the program tells the island, from whichever thread.

use crate::portal::For;
use crate::update::Offer;
use island_core::calendar::Fetched;
use island_core::canvas::Image;
use rustix::event::{EventfdFlags, eventfd};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Event {
    /// The cover of the song with this address.
    Art(String, Option<Image>),
    /// The picture of a file.
    Thumb {
        path: String,
        image: Image,
    },
    /// What the island is filled with, for the screen with this name.
    Backdrop(String, Option<Image>),
    /// The picture behind the island, toned already.
    Picture(Option<Image>),
    Meetings {
        result: Result<Vec<Fetched>, String>,
        /// The calendar that was just added.
        asked: Option<u64>,
    },
    /// Another program's notification.
    Heard(Heard),
    Update {
        result: Result<Option<Offer>, String>,
        asked: bool,
    },
    /// The file that the person chose, if any.
    Chosen(For, Result<Option<String>, String>),
    /// The new version is in place, or the reason it is not.
    Installed(Result<(), String>),
    /// Volume in percent and whether it is muted, or nothing if it is only known now.
    Volume(u8, bool, bool),
    /// The program that records sound.
    Microphone(Option<String>),
    /// Text from the clipboard, and whether the person asked to paste it.
    Clipboard(String, bool),
    /// Files that were dropped on the island.
    Dropped(u32, Vec<String>),
}

/// A notification that may be shown.
pub struct Heard {
    pub app: String,
    pub name: String,
    pub title: String,
    pub text: String,
    pub icon: Option<Image>,
}

#[derive(Clone)]
pub struct Notify {
    sender: Sender<Event>,
    wake: Arc<OwnedFd>,
}

pub struct Inbox {
    events: Receiver<Event>,
    wake: Arc<OwnedFd>,
}

pub fn channel_with_wake() -> rustix::io::Result<(Notify, Inbox)> {
    let wake = Arc::new(eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC)?);
    let (sender, events) = channel();
    let notify = Notify {
        sender,
        wake: wake.clone(),
    };
    Ok((notify, Inbox { events, wake }))
}

impl Notify {
    pub fn send(&self, event: Event) {
        let _ = self.sender.send(event);
        let _ = rustix::io::write(&self.wake, &1u64.to_ne_bytes());
    }

    /// Does something slow on a thread of its own, and sends what comes of it.
    pub fn later(&self, work: impl FnOnce() -> Event + Send + 'static) {
        let notify = self.clone();
        let _ = std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(move || notify.send(work()));
    }
}

impl Inbox {
    pub fn next(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// Call it before `next`, so that nothing is missed.
    pub fn clear(&self) {
        let _ = rustix::io::read(&self.wake, &mut [0; 8]);
    }
}

impl AsFd for Inbox {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }
}
