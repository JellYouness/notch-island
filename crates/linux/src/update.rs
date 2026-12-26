//! Looks for a newer version and installs it. Both run in a separate process, so
//! updating costs the island no memory while it waits.

use crate::event::{Event, Notify};
use crate::settings::write_file;
use crate::web;
use island_core::update::{MAX_BYTES, Release, Version};
use std::path::{Path, PathBuf};

pub const ARG: &str = "update";
/// Given to the new version when the old one starts it.
pub const UPDATED_ARG: &str = "updated";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// The folder that holds the list and the program it names. A test build can point
/// elsewhere; a running program cannot be redirected.
const FOLDER: &str = match option_env!("NOTCH_ISLAND_FEED") {
    Some(feed) => feed,
    None => "https://raw.githubusercontent.com/JellYouness/notch-island/updates",
};
const LIST: &str = if cfg!(target_arch = "aarch64") {
    "latest-linux-aarch64.json"
} else {
    "latest-linux.json"
};

/// A newer version than this one.
#[derive(Clone)]
pub struct Offer {
    pub version: String,
    pub notes: String,
}

fn newer() -> Result<Option<Release>, String> {
    let feed = web::text(&format!("{FOLDER}/{LIST}"))?;
    let release = Release::parse(&feed).ok_or("the update list was not readable")?;
    let current = Version::parse(CURRENT).ok_or("this version is not known")?;
    Ok(Some(release).filter(|r| r.version > current))
}

fn check() -> Result<String, String> {
    let offer = newer()?.map(|r| format!("{}\n{}", r.version, r.notes));
    Ok(offer.unwrap_or_default())
}

/// Where this program is. After an update the running one has no name of its own any more.
pub fn program() -> Result<PathBuf, String> {
    let path = std::env::current_exe().map_err(|e| e.to_string())?;
    let name = path.to_string_lossy();
    Ok(name
        .strip_suffix(" (deleted)")
        .map_or(path.clone(), PathBuf::from))
}

fn install(program: &Path) -> Result<String, String> {
    let release = newer()?.ok_or("there is no newer version any more")?;
    let bytes = web::bytes(&format!("{FOLDER}/{}", release.file), MAX_BYTES)?;
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    let digest = digest.as_ref().try_into().map_err(|_| "no digest")?;
    release.check(&bytes, digest)?;
    // A running program can be replaced in one step, and keeps its permissions.
    write_file(program, &bytes, 0o755).map_err(|e| e.to_string())?;
    Ok(String::new())
}

/// The child process.
pub fn run(args: &[String]) -> i32 {
    let result = match args {
        [job] if job == "check" => check(),
        [job, program] if job == "install" => install(Path::new(program)),
        _ => Err("unknown job".into()),
    };
    web::answer(result.map(String::into_bytes))
}

/// Looks for a newer version. `asked` marks a check the person is waiting for.
pub fn look(notify: &Notify, asked: bool) {
    notify.later(move || {
        let result = web::child_text(&[ARG, "check"]).map(|text| {
            let (version, notes) = text.split_once('\n')?;
            Some(Offer {
                version: version.into(),
                notes: notes.into(),
            })
        });
        Event::Update { result, asked }
    });
}

pub fn fetch(notify: &Notify) {
    notify.later(move || {
        let result = program().and_then(|p| web::child(&[ARG, "install", &p.to_string_lossy()]));
        Event::Installed(result.map(drop))
    });
}
