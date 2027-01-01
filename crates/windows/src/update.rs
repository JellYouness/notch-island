//! Looks for a newer version and installs it. Both run in a separate process, so
//! updating costs the island no memory while it waits.

use crate::system::{Notify, UiEvent};
use crate::web;
use island_core::update::{MAX_BYTES, Release, Version, clean_up, replace};
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

pub const ARG: &str = "update";
/// Given to the new version when the old one starts it.
pub const UPDATED_ARG: &str = "updated";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// The folder that holds `latest.json` and the program it names. A test build can
/// point elsewhere; a running program cannot be redirected.
const FEED: &str = match option_env!("NOTCH_ISLAND_FEED") {
    Some(feed) => feed,
    None => "https://raw.githubusercontent.com/JellYouness/notch-island/updates",
};

/// A newer version than this one.
#[derive(Clone)]
pub struct Offer {
    pub version: String,
    pub notes: String,
}

pub fn sha256(bytes: &[u8]) -> Result<[u8; 32], String> {
    let mut out = [0; 32];
    // SAFETY: both buffers live until the call returns, and the output has SHA-256's size.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out) };
    if status.is_ok() {
        Ok(out)
    } else {
        Err("the download could not be checked".into())
    }
}

fn newer() -> Result<Option<Release>, String> {
    let feed = web::text(&format!("{FEED}/latest.json"))?;
    let release = Release::parse(&feed).ok_or("the update list was not readable")?;
    let current = Version::parse(CURRENT).ok_or("this version is not known")?;
    Ok(Some(release).filter(|r| r.version > current))
}

fn check() -> Result<String, String> {
    if let Ok(program) = std::env::current_exe() {
        clean_up(&program);
    }
    let offer = newer()?.map(|r| format!("{}\n{}", r.version, r.notes));
    Ok(offer.unwrap_or_default())
}

fn install() -> Result<String, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let release = newer()?.ok_or("there is no newer version any more")?;
    let bytes = web::bytes(&format!("{FEED}/{}", release.file))?;
    if bytes.len() > MAX_BYTES {
        return Err("the download was too large".into());
    }
    release.check(&bytes, sha256(&bytes)?)?;
    replace(&program, &bytes).map_err(|e| e.to_string())?;
    Ok(String::new())
}

/// The child process.
pub fn run(job: Option<&str>) -> i32 {
    web::answer(match job {
        Some("check") => check(),
        Some("install") => install(),
        _ => Err("unknown job".into()),
    })
}

/// Looks for a newer version. `asked` marks a check the person is waiting for.
pub fn look(notify: Notify, asked: bool) {
    std::thread::spawn(move || {
        let result = web::child(&[ARG, "check"]).map(|text| {
            let (version, notes) = text.split_once('\n')?;
            Some(Offer {
                version: version.into(),
                notes: notes.into(),
            })
        });
        notify.send(UiEvent::Update { result, asked });
    });
}

pub fn fetch(notify: Notify) {
    std::thread::spawn(move || {
        let result = web::child(&[ARG, "install"]).map(|_| ());
        notify.send(UiEvent::Installed(result));
    });
}
