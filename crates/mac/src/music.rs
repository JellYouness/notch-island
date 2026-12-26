//! What is playing, in whichever app. Since macOS 15.4 only programs of the system may
//! ask that, so a small library of ours runs inside the Perl that comes with macOS. It
//! runs only while there is sound, or shortly after.

use crate::event::{UiEvent, send};
use crate::thumbs::read_image;
use island_core::state::{Media, Track};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

const LOADER: &str = "use DynaLoader; \
    my $l = DynaLoader::dl_load_file($ARGV[0], 0) or die DynaLoader::dl_error(); \
    my $s = DynaLoader::dl_find_symbol($l, 'jazeera_notch_music') or die; \
    DynaLoader::dl_install_xsub('main::run', $s); main::run();";

/// What the library does when it reads these letters.
#[derive(Clone, Copy)]
pub enum Press {
    PlayPause = b'p' as isize,
    Next = b'n' as isize,
    Previous = b'b' as isize,
}

/// The running program. Without its line it ends.
pub struct Player {
    line: Option<ChildStdin>,
}

fn library() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let beside = program.with_file_name("libmusic.dylib");
    let packed = program
        .parent()?
        .with_file_name("Frameworks")
        .join("libmusic.dylib");
    [packed, beside].into_iter().find(|p| p.exists())
}

impl Player {
    pub fn start() -> Option<Self> {
        let mut child = Command::new("/usr/bin/perl")
            .args(["-e", LOADER])
            .arg(library()?)
            .env_remove("PERL5LIB")
            .env_remove("PERL5OPT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let line = child.stdin.take();
        std::thread::spawn(move || {
            follow(&mut child);
            let _ = child.kill();
            let _ = child.wait();
            send(UiEvent::MusicGone);
        });
        Some(Self { line })
    }

    pub fn press(&mut self, what: Press) {
        if let Some(line) = &mut self.line {
            let _ = line.write_all(&[what as isize as u8]).and_then(|_| line.flush());
        }
    }

    pub fn is_open(&self) -> bool {
        self.line.is_some()
    }

    /// Lets it end. `MusicGone` says when it has.
    pub fn close(&mut self) {
        self.line = None;
    }
}

/// Passes on everything the program says, until it ends.
fn follow(child: &mut Child) -> Option<()> {
    let mut from = child.stdout.take()?;
    loop {
        let mut head = [0; 5];
        from.read_exact(&mut head).ok()?;
        let length = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
        match head[0] {
            b't' if length <= 64 * 1024 => {
                let mut text = vec![0; length];
                from.read_exact(&mut text).ok()?;
                let track = serde_json::from_slice(&text).ok().and_then(|v| track(&v));
                send(UiEvent::Track(track));
            }
            b'a' => {
                let art = read_image(&mut from)?;
                send(UiEvent::Art((art.w > 0).then_some(art)));
            }
            _ => return None,
        }
    }
}

fn track(v: &Value) -> Option<Track> {
    let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
    let number = |key: &str| v[key].as_u64().unwrap_or(0);
    let kind = text("kind");
    Some(Track {
        media: match kind.as_str() {
            _ if kind.contains("Video") => Media::Video,
            _ if kind.contains("Music") => Media::Song,
            _ => Media::Other,
        },
        title: v["title"].as_str()?.into(),
        artist: text("artist"),
        playing: v["playing"].as_bool()?,
        can_previous: true,
        can_next: true,
        duration: number("duration"),
        position: number("position"),
        as_of: number("as_of"),
    })
}
