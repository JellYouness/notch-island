//! The conversation with Discord's own app, through the pipe it opens for other
//! programs. It lasts only as long as a call, on a thread that waits for news.

use crate::system::{Notify, UiEvent, decode_bytes};
use crate::update::sha256;
use crate::{settings, web};
use island_core::canvas::Image;
use island_core::discord::{self as talk, Client, Room, Step};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::{HSTRING, Owned, Result};

/// Discord's number for this app. It is public. Without one there is nothing to talk to.
pub const APP: &str = "";

/// The child processes that get a token and a picture.
pub const TOKEN_ARG: &str = "discord-token";
pub const FACE_ARG: &str = "discord-face";
const FACE_SIDE: usize = 96;
/// Where Discord would send a browser. Nothing listens there, but it has to match.
const RETURNS: [&str; 2] = ["http://127.0.0.1", "http://127.0.0.1/callback"];

pub enum News {
    Room(Option<Room>),
    /// The person has not allowed it yet, or no longer.
    Asks,
    Refused(String),
    /// Discord has closed, or does not answer.
    Gone,
}

pub enum Ask {
    Mute(bool),
    Deafen(bool),
    Leave,
}

/// Ends the conversation when it is dropped.
pub struct Line {
    asks: Option<Sender<Ask>>,
    wake: Arc<Event>,
}

struct Event(Owned<HANDLE>);

// SAFETY: an event may be used from every thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    fn new() -> Result<Self> {
        // SAFETY: a new event that nobody else owns.
        unsafe { Ok(Self(Owned::new(CreateEventW(None, false, false, None)?))) }
    }

    fn set(&self) {
        // SAFETY: the event is open.
        let _ = unsafe { SetEvent(*self.0) };
    }
}

impl Line {
    /// `consent` means that the person has just asked for it, so Discord may ask them.
    pub fn open(notify: Notify, consent: bool) -> Option<Self> {
        let (asks, receiver) = channel();
        let wake = Arc::new(Event::new().ok()?);
        let ours = wake.clone();
        std::thread::spawn(move || {
            if let Err(news) = converse(notify, consent, &receiver, &ours) {
                notify.send(UiEvent::Discord(news));
            }
        });
        Some(Self {
            asks: Some(asks),
            wake,
        })
    }

    pub fn ask(&self, ask: Ask) {
        if let Some(asks) = &self.asks {
            let _ = asks.send(ask);
            self.wake.set();
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.asks = None;
        self.wake.set();
    }
}

struct Pipe(Owned<HANDLE>);

impl Pipe {
    fn open() -> Option<Self> {
        let access = (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0;
        // Whoever holds the other end must not act in the person's name.
        let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
        (0..10).find_map(|i| {
            let name = HSTRING::from(format!(r"\\.\pipe\discord-ipc-{i}"));
            // SAFETY: a new handle that nobody else owns.
            unsafe {
                let pipe = CreateFileW(&name, access, FILE_SHARE_NONE, None, OPEN_EXISTING, flags, None);
                pipe.ok().map(|p| Self(Owned::new(p)))
            }
        })
    }

    fn write(&self, bytes: &[u8]) -> Result<()> {
        let done = Event::new()?;
        let mut work = OVERLAPPED {
            hEvent: *done.0,
            ..Default::default()
        };
        let mut n = 0;
        // SAFETY: waits for the end, so everything outlives the writing.
        unsafe {
            if let Err(e) = WriteFile(*self.0, Some(bytes), None, Some(&mut work))
                && e.code() != ERROR_IO_PENDING.to_hresult()
            {
                return Err(e);
            }
            GetOverlappedResult(*self.0, &work, &mut n, true)
        }
    }

    fn say(&self, v: &Value) -> Result<()> {
        self.write(&talk::packet(talk::FRAME, &v.to_string()))
    }

    /// Waits for what comes next, or for `wake`. Nothing means that it was the latter.
    fn read<'a>(&self, buffer: &'a mut [u8], wake: &Event) -> Result<Option<&'a [u8]>> {
        let done = Event::new()?;
        let mut work = OVERLAPPED {
            hEvent: *done.0,
            ..Default::default()
        };
        let mut n = 0;
        // SAFETY: the buffer outlives the reading, which has ended in every case when
        // this returns.
        unsafe {
            if let Err(e) = ReadFile(*self.0, Some(buffer), None, Some(&mut work))
                && e.code() != ERROR_IO_PENDING.to_hresult()
            {
                return Err(e);
            }
            WaitForMultipleObjects(&[*done.0, *wake.0], false, INFINITE);
            // Whatever has arrived by now still counts.
            let _ = CancelIoEx(*self.0, Some(&work));
            match GetOverlappedResult(*self.0, &work, &mut n, true) {
                Err(e) if e.code() == ERROR_OPERATION_ABORTED.to_hresult() => Ok(None),
                result => result.map(|()| Some(&buffer[..n as usize])),
            }
        }
    }
}

/// Returns when the island no longer wants to know.
fn converse(
    notify: Notify,
    consent: bool,
    asks: &Receiver<Ask>,
    wake: &Event,
) -> std::result::Result<(), News> {
    let gone = |_| News::Gone;
    let mut token = settings::discord_token();
    if token.is_none() && !consent {
        return Err(News::Asks);
    }
    let pipe = Pipe::open().ok_or(News::Gone)?;
    pipe.write(&talk::packet(talk::HELLO, &talk::hello(APP)))
        .map_err(gone)?;
    let verifier = verifier().ok_or(News::Gone)?;
    let challenge = talk::base64url(&sha256(verifier.as_bytes()).map_err(|_| News::Gone)?);
    let (mut client, mut bytes, mut buffer) = (Client::default(), Vec::new(), vec![0; 16 << 10]);
    let mut renewed = false;
    loop {
        loop {
            let (muted, deaf) = client.room().map_or((false, false), |r| (r.muted, r.deaf));
            let message = match asks.try_recv() {
                Ok(Ask::Mute(on)) if on != muted => talk::mute(on),
                Ok(Ask::Deafen(on)) if on != deaf => talk::deafen(on),
                Ok(Ask::Leave) => talk::leave(),
                Ok(_) => continue,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            };
            pipe.say(&message).map_err(gone)?;
        }
        if let Some(new) = pipe.read(&mut buffer, wake).map_err(gone)? {
            bytes.extend_from_slice(new);
        }
        while let Some((kind, text)) = talk::take(&mut bytes).map_err(|_| News::Gone)? {
            match kind {
                talk::PING => {
                    pipe.write(&talk::packet(talk::PONG, &text)).map_err(gone)?;
                    continue;
                }
                talk::CLOSE => return Err(News::Gone),
                _ => {}
            }
            let message: Value = serde_json::from_str(&text).unwrap_or_default();
            if message["evt"] == "READY" {
                let first = match &token {
                    Some(token) => talk::authenticate(token),
                    None => talk::authorize(APP, &challenge),
                };
                pipe.say(&first).map_err(gone)?;
                continue;
            }
            for step in client.hear(&message) {
                match step {
                    Step::Send(v) => pipe.say(&v).map_err(gone)?,
                    Step::Changed => notify.send(UiEvent::Discord(News::Room(client.room().cloned()))),
                    Step::Refused(why) => return Err(News::Refused(why)),
                    Step::Exchange(code) => {
                        web::child(&[TOKEN_ARG, &code, &verifier]).map_err(News::Refused)?;
                        token = settings::discord_token();
                        let token = token.as_ref().ok_or(News::Asks)?;
                        pipe.say(&talk::authenticate(token)).map_err(gone)?;
                    }
                    Step::Expired => {
                        // Once with a fresh one, and then the person has to decide again.
                        if renewed || web::child(&[TOKEN_ARG]).is_err() {
                            settings::forget_discord();
                            return Err(News::Asks);
                        }
                        renewed = true;
                        token = settings::discord_token();
                        let token = token.as_ref().ok_or(News::Asks)?;
                        pipe.say(&talk::authenticate(token)).map_err(gone)?;
                    }
                }
            }
        }
    }
}

/// A secret that proves, when the code is exchanged, that we are the ones who asked.
fn verifier() -> Option<String> {
    let mut random = [0; 32];
    // SAFETY: fills in a local.
    let status = unsafe { BCryptGenRandom(None, &mut random, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    status.is_ok().then(|| talk::base64url(&random))
}

/// The child process: gets a token for a code, or a new one for the one we have.
pub fn run_token(code: Option<&str>, verifier: Option<&str>) -> i32 {
    web::answer(get_token(code.zip(verifier)).map(|()| String::new()))
}

fn get_token(new: Option<(&str, &str)>) -> std::result::Result<(), String> {
    const LINK: &str = "https://discord.com/api/oauth2/token";
    let ask = |form: &[(&str, &str)]| -> std::result::Result<Value, String> {
        serde_json::from_str(&web::post(LINK, form)?).map_err(|e| e.to_string())
    };
    let answer = match new {
        Some((code, verifier)) => {
            let with = |back: &str| {
                ask(&[
                    ("client_id", APP),
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("code_verifier", verifier),
                    ("redirect_uri", back),
                ])
            };
            with(RETURNS[0]).or_else(|_| with(RETURNS[1]))?
        }
        None => {
            let old = settings::discord_refresh().ok_or("There is no token to renew.")?;
            ask(&[
                ("client_id", APP),
                ("grant_type", "refresh_token"),
                ("refresh_token", &old),
            ])?
        }
    };
    let (Some(token), Some(refresh)) = (answer["access_token"].as_str(), answer["refresh_token"].as_str())
    else {
        return Err("Discord gave no token.".into());
    };
    settings::save_discord(token, refresh).map_err(|e| e.to_string())
}

/// Gets somebody's picture on a thread of its own.
pub fn look_at_face(notify: Notify, link: String) {
    std::thread::spawn(move || {
        let Ok(text) = web::child(&[FACE_ARG, &link]) else {
            return;
        };
        let v: Value = serde_json::from_str(&text).unwrap_or_default();
        if let Some(image) = settings::read_image(&v) {
            notify.send(UiEvent::Face { link, image });
        }
    });
}

/// The child process that downloads it.
pub fn run_face(link: Option<&str>) -> i32 {
    web::answer(face(link.unwrap_or_default()))
}

fn face(link: &str) -> std::result::Result<String, String> {
    let bytes = web::bytes(link)?;
    let image: Image = decode_bytes(&bytes, FACE_SIDE as u32).map_err(|e| e.message())?;
    let mut v = json!({});
    settings::write_image(&mut v, &image.shrunk(FACE_SIDE));
    Ok(v.to_string())
}
