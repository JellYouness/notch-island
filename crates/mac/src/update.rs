//! Looks for a newer version and installs it. Both run in a separate process, so
//! updating costs the island no memory while it waits.

use crate::event::{UiEvent, send};
use crate::web;
use island_core::update::{MAX_BYTES, Release, Version};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const ARG: &str = "update";
/// Given to the new version when the old one starts it.
pub const UPDATED_ARG: &str = "updated";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// The folder that holds `latest-mac.json` and the app it names. A test build can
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

/// The app this program is in, if it is in one.
pub fn bundle() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let app = program.ancestors().nth(3)?;
    (app.extension()? == "app").then(|| app.to_path_buf())
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    unsafe extern "C" {
        fn CC_SHA256(data: *const u8, length: u32, out: *mut u8) -> *mut u8;
    }
    let mut out = [0; 32];
    // SAFETY: both buffers live until the call returns, and the output has SHA-256's size.
    unsafe { CC_SHA256(bytes.as_ptr(), bytes.len() as u32, out.as_mut_ptr()) };
    out
}

fn newer() -> Result<Option<Release>, String> {
    let feed = web::text(&format!("{FEED}/latest-mac.json"))?;
    let release = Release::parse(&feed).ok_or("the update list was not readable")?;
    let current = Version::parse(CURRENT).ok_or("this version is not known")?;
    Ok(Some(release).filter(|r| r.version > current))
}

fn check() -> Result<String, String> {
    let offer = newer()?.map(|r| format!("{}\n{}", r.version, r.notes));
    Ok(offer.unwrap_or_default())
}

fn run_tool(program: &str, args: &[&Path]) -> Result<(), String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().into())
    }
}

fn install() -> Result<String, String> {
    let app = bundle().ok_or("this copy is not an app")?;
    let release = newer()?.ok_or("there is no newer version any more")?;
    let bytes = web::bytes(&format!("{FEED}/{}", release.file))?;
    if bytes.len() > MAX_BYTES {
        return Err("the download was too large".into());
    }
    release.check(&bytes, sha256(&bytes))?;
    // Beside the app, because only within one disk can a folder be moved in one step.
    let beside = app.with_extension("new");
    let _ = std::fs::remove_dir_all(&beside);
    std::fs::create_dir(&beside).map_err(|e| e.to_string())?;
    let result = unpack(&bytes, &beside, &app);
    let _ = std::fs::remove_dir_all(&beside);
    result.map(|_| String::new())
}

/// Unpacks the new app in `beside` and puts it in the place of `app`.
fn unpack(bytes: &[u8], beside: &Path, app: &Path) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    let packed = beside.join("app.zip");
    std::fs::write(&packed, bytes).map_err(text)?;
    let out = beside.join("out");
    run_tool("/usr/bin/ditto", &[Path::new("-xk"), &packed, &out])?;
    let entries = std::fs::read_dir(&out).map_err(text)?;
    let is_app = |p: &PathBuf| p.extension().is_some_and(|e| e == "app");
    let new = entries.flatten().map(|e| e.path()).find(is_app);
    let new = new.ok_or("the download holds no app")?;
    run_tool(
        "/usr/bin/codesign",
        &[Path::new("--verify"), Path::new("--deep"), &new],
    )?;
    let old = beside.join("old.app");
    std::fs::rename(app, &old).map_err(text)?;
    std::fs::rename(&new, app).map_err(|e| {
        let _ = std::fs::rename(&old, app);
        e.to_string()
    })
}

/// Starts the app again as soon as this process has ended.
pub fn restart(app: &Path) -> std::io::Result<()> {
    let wait =
        "while /bin/kill -0 $0 2>/dev/null; do /bin/sleep 0.1; done; exec /usr/bin/open -n \"$1\" --args $2";
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", wait, &std::process::id().to_string()]);
    shell.arg(app).arg(UPDATED_ARG).spawn().map(|_| ())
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
pub fn look(asked: bool) {
    std::thread::spawn(move || {
        let result = web::child(&[ARG, "check"]).map(|text| {
            let (version, notes) = text.split_once('\n')?;
            Some(Offer {
                version: version.into(),
                notes: notes.into(),
            })
        });
        send(UiEvent::Update { result, asked });
    });
}

pub fn fetch() {
    std::thread::spawn(move || {
        let result = web::child(&[ARG, "install"]).map(|_| ());
        send(UiEvent::Installed(result));
    });
}
