//! What other threads and processes tell the island.

use crate::update::Offer;
use island_core::calendar::Fetched;
use island_core::canvas::Image;
use island_core::claude::Event;
use island_core::state::Track;
use std::os::unix::net::UnixStream;

pub enum UiEvent {
    Track(Option<Track>),
    Art(Option<Image>),
    /// The program that reads what is playing has ended.
    MusicGone,
    /// Something about the sound has changed.
    Sound,
    /// The devices that play sound may have changed.
    Outputs,
    /// The picture Finder shows for a file.
    Thumb {
        path: String,
        image: Image,
    },
    /// The picture the person chose to fill the island with, once by name and then drawn.
    PictureChosen(String),
    Picture(Image),
    /// A settings file of an assistant that the person pointed to.
    ProfileChosen(String),
    Meetings {
        result: Result<Vec<Fetched>, String>,
        /// The calendar that was just added.
        asked: Option<u64>,
    },
    /// The charge of a device that has just connected.
    Battery {
        name: String,
        battery: Option<u8>,
    },
    /// A hook of an assistant, with its line to us.
    Hook(Box<Event>, UnixStream),
    /// A hook has ended.
    HookGone(u64),
    Update {
        result: Result<Option<Offer>, String>,
        asked: bool,
    },
    /// The new version is in place, or the reason it is not.
    Installed(Result<(), String>),
}

/// Hands an event to the island, on the thread that draws it.
pub fn send(event: UiEvent) {
    dispatch2::DispatchQueue::main().exec_async(move || crate::island::receive(event));
}
