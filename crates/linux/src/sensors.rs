//! The screen's brightness, and who uses the camera. The kernel reports both.

use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

pub struct Brightness {
    now: File,
    max: u32,
}

fn number(file: &File) -> Option<u32> {
    let mut text = [0; 16];
    let length = file.read_at(&mut text, 0).ok()?;
    std::str::from_utf8(&text[..length]).ok()?.trim().parse().ok()
}

impl Brightness {
    /// Nothing on a computer whose screen has no such setting.
    pub fn find() -> Option<Self> {
        let mut all: Vec<PathBuf> = std::fs::read_dir("/sys/class/backlight")
            .ok()?
            .flatten()
            .map(|e| e.path())
            .collect();
        // The one closest to the hardware is the one that the desktop does not use.
        let raw = |p: &PathBuf| std::fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "raw");
        all.sort_by_key(|p| (raw(p), p.clone()));
        all.iter().find_map(|p| {
            Some(Self {
                now: File::open(p.join("actual_brightness")).ok()?,
                max: number(&File::open(p.join("max_brightness")).ok()?).filter(|m| *m > 0)?,
            })
        })
    }

    /// In percent. Reading also gets ready for the next change.
    pub fn percent(&self) -> Option<u8> {
        let now = number(&self.now)?;
        Some((now as f32 / self.max as f32 * 100.0).round().min(100.0) as u8)
    }
}

impl AsFd for Brightness {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.now.as_fd()
    }
}

/// Notices when a program opens or closes a camera.
pub struct Cameras(OwnedFd);

impl Cameras {
    pub fn watch() -> Option<Self> {
        let watch = Self(inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).ok()?);
        // For cameras that are plugged in later.
        inotify::add_watch(&watch.0, "/dev", WatchFlags::CREATE | WatchFlags::ATTRIB).ok()?;
        watch.add();
        Some(watch)
    }

    fn add(&self) {
        for camera in cameras() {
            let _ = inotify::add_watch(&self.0, &camera, WatchFlags::OPEN | WatchFlags::CLOSE);
        }
    }

    /// Whether something happened to a camera.
    pub fn read(&self) -> bool {
        let mut buffer = [std::mem::MaybeUninit::uninit(); 4096];
        let mut events = inotify::Reader::new(&self.0, &mut buffer);
        let (mut used, mut added) = (false, false);
        while let Ok(event) = events.next() {
            match event.file_name() {
                Some(name) => added |= name.to_bytes().starts_with(b"video"),
                None => used = true,
            }
        }
        if added {
            self.add();
        }
        used || added
    }
}

impl AsFd for Cameras {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

fn cameras() -> Vec<PathBuf> {
    let all = std::fs::read_dir("/dev").into_iter().flatten().flatten();
    let all = all.filter(|e| e.file_name().to_string_lossy().starts_with("video"));
    all.map(|e| e.path()).collect()
}

/// The program that has a camera open. Only those of this person can be seen.
pub fn camera_user() -> Option<String> {
    let cameras = cameras();
    if cameras.is_empty() {
        return None;
    }
    let holds = |process: &Path| {
        let files = std::fs::read_dir(process.join("fd"))
            .into_iter()
            .flatten()
            .flatten();
        files
            .into_iter()
            .any(|f| std::fs::read_link(f.path()).is_ok_and(|to| cameras.contains(&to)))
    };
    let all = std::fs::read_dir("/proc").ok()?.flatten().map(|e| e.path());
    let process = all
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.as_encoded_bytes()[0].is_ascii_digit())
        })
        .find(|p| holds(p))?;
    let name = std::fs::read_to_string(process.join("comm")).unwrap_or_default();
    Some(match name.trim() {
        // It passes the camera on and does not say to whom.
        "pipewire" | "wireplumber" | "" => "An app".into(),
        // The part that a Windows program's name has in its path.
        name => island_core::privacy::program(&format!("#{name}")),
    })
}
