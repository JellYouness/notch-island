//! The side of Claude Code and Codex: the hook process, which lives until its
//! question is answered, the island's end of the line to it, and adding the hooks to
//! their settings when the person asks for it.

use crate::sessions::Sessions;
use crate::settings::{home, write_file};
use crate::update::program;
use island_core::ask::{Answer, decision};
use island_core::claude::{
    Agent, CODEX_ARG, Event, Kind, connect, connected_program, disconnect, hooks_beside, is_connected,
    is_outdated, parse_hook, profile_name,
};
use island_core::state::Profile;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long Codex waits when it is not known which window it is in. It shows its
/// own question only after that.
const BLIND_WAIT: Duration = Duration::from_secs(45);
const PATIENCE: Duration = Duration::from_millis(500);
/// The island says this when it has shown an event.
const TAKEN: &str = "ok";
const MAX_LINE: usize = 64 * 1024;

/// Where the island listens. Only this person can reach the folder.
fn socket() -> Option<PathBuf> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let folder = folder.filter(|f| f.is_absolute())?;
    Some(folder.join("jazeera-notch.sock"))
}

/// How waiting for an answer ends.
enum End {
    Answered(Answer),
    /// Nobody will answer: the question was put away or settled elsewhere, or the
    /// island or the assistant is gone.
    Released,
    /// The assistant has to ask by itself now.
    Over,
}

/// The hook's end of the line.
struct Line {
    stream: UnixStream,
    text: Vec<u8>,
}

impl Line {
    /// Tells the island what happened. Returns nothing if it did not show it.
    fn open(event: &Event) -> Option<Self> {
        let mut stream = UnixStream::connect(socket()?).ok()?;
        stream.set_write_timeout(Some(PATIENCE)).ok()?;
        stream.set_read_timeout(Some(PATIENCE)).ok()?;
        stream
            .write_all(format!("{}\n", event.encode()).as_bytes())
            .ok()?;
        let mut line = Self {
            stream,
            text: Vec::new(),
        };
        (line.next().ok()? == TAKEN).then_some(line)
    }

    /// The next line. Gives up for now after half a second.
    fn next(&mut self) -> std::io::Result<String> {
        loop {
            if let Some(end) = self.text.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.text.drain(..=end).collect();
                return Ok(String::from_utf8_lossy(&line[..end]).into_owned());
            }
            let mut chunk = [0; 1024];
            match self.stream.read(&mut chunk)? {
                0 => return Err(ErrorKind::UnexpectedEof.into()),
                n => self.text.extend(&chunk[..n]),
            }
        }
    }
}

/// Runs inside Claude Code or Codex: passes the event on, and if it is a question,
/// waits for the answer. Without one it prints nothing, which leaves the question
/// to the assistant's own prompt.
pub fn run_hook(agent: Option<&str>) {
    let agent = match agent {
        Some(CODEX_ARG) => Agent::Codex,
        _ => Agent::Claude,
    };
    let mut input = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut input);
    if !socket().is_some_and(|s| s.exists()) {
        return;
    }
    let Ok(input) = serde_json::from_slice(&input) else {
        return;
    };
    let Some(mut event) = parse_hook(&input, agent) else {
        return;
    };
    let sessions = Sessions::connect();
    if !matches!(event.kind, Kind::ToolRan { .. } | Kind::Cleared)
        && let Some(sessions) = &sessions
    {
        event.window = sessions.find(&event.project).unwrap_or(0).into();
    }
    let session = event.window;
    // Codex hides its own question until the hook is done, so it must be done at
    // once when somebody is there to see it.
    let looking = || {
        let front = || sessions.as_ref().and_then(Sessions::front).map(u64::from);
        agent == Agent::Codex && session != 0 && front() == Some(session)
    };
    if event.ask.is_some() && !looking() {
        // The island puts its own number for this hook here.
        event.reply = 1;
    }
    let Some(line) = Line::open(&event).filter(|_| event.reply != 0) else {
        return;
    };
    let blind = agent == Agent::Codex && session == 0;
    let deadline = blind.then(|| Instant::now() + BLIND_WAIT);
    let over = || looking() || deadline.is_some_and(|d| Instant::now() > d);
    match wait(line, over) {
        End::Answered(answer) => {
            if let Some(text) = decision(&input, &answer) {
                let _ = writeln!(std::io::stdout(), "{text}");
            }
        }
        // Its own question is in a window that was not found, so say so.
        End::Over if !looking() => {
            event.reply = 0;
            Line::open(&event);
        }
        End::Over | End::Released => {}
    }
}

fn wait(mut line: Line, over: impl Fn() -> bool) -> End {
    // When the assistant ends, this process gets another parent.
    let parent = rustix::process::getppid();
    loop {
        match line.next() {
            Ok(text) => return Answer::decode(&text).map_or(End::Released, End::Answered),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return End::Released,
        }
        if rustix::process::getppid() != parent {
            return End::Released;
        }
        if over() {
            return End::Over;
        }
    }
}

// The island's end.

struct Hook {
    id: u64,
    stream: UnixStream,
    text: Vec<u8>,
    /// Its event has been taken, and it stays for the answer.
    waits: bool,
}

pub struct Hooks {
    listener: UnixListener,
    all: Vec<Hook>,
    last: u64,
}

/// What came from the hooks.
#[allow(clippy::large_enum_variant)] // There is never more than one at a time.
pub enum News {
    /// Say with `taken` whether it was shown.
    Event(Event, u64),
    /// This one has ended, because its question was answered elsewhere.
    Gone(u64),
}

impl Hooks {
    /// Returns nothing if an island is running already.
    pub fn listen() -> std::io::Result<Option<Self>> {
        let path = socket().ok_or(std::io::Error::other("XDG_RUNTIME_DIR is not set"))?;
        if UnixStream::connect(&path).is_ok() {
            return Ok(None);
        }
        // Left behind by one that did not end by itself.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        Ok(Some(Self {
            listener,
            all: Vec::new(),
            last: 0,
        }))
    }

    pub fn close(&self) {
        if let Some(path) = socket() {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn fds(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        std::iter::once(self.listener.as_fd()).chain(self.all.iter().map(|h| h.stream.as_fd()))
    }

    pub fn read(&mut self) -> Vec<News> {
        while let Ok((stream, _)) = self.listener.accept() {
            if stream.set_nonblocking(true).is_ok() && self.all.len() < 64 {
                self.last += 1;
                self.all.push(Hook {
                    id: self.last,
                    stream,
                    text: Vec::new(),
                    waits: false,
                });
            }
        }
        let mut news = Vec::new();
        self.all.retain_mut(|hook| {
            let mut chunk = [0; 4096];
            loop {
                match hook.stream.read(&mut chunk) {
                    Ok(n) if n > 0 && !hook.waits && hook.text.len() < MAX_LINE => {
                        hook.text.extend(&chunk[..n]);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    // It has ended, or says more than it should.
                    _ => {
                        if hook.waits {
                            news.push(News::Gone(hook.id));
                        }
                        return false;
                    }
                }
            }
            if !hook.waits && hook.text.ends_with(b"\n") {
                let text = String::from_utf8_lossy(&std::mem::take(&mut hook.text)).into_owned();
                let Some(mut event) = Event::decode(text.trim()) else {
                    return false;
                };
                hook.waits = true;
                if event.reply != 0 {
                    event.reply = hook.id;
                }
                news.push(News::Event(event, hook.id));
            }
            true
        });
        news
    }

    /// Answers an event at once. Only one that asked something stays.
    pub fn taken(&mut self, id: u64, shown: bool, stays: bool) {
        if shown {
            self.say(id, TAKEN);
        }
        if !shown || !stays {
            self.release(id);
        }
    }

    fn say(&mut self, id: u64, text: &str) -> bool {
        let hook = self.all.iter_mut().find(|h| h.id == id);
        hook.is_some_and(|h| h.stream.write_all(format!("{text}\n").as_bytes()).is_ok())
    }

    pub fn answer(&mut self, id: u64, answer: &Answer) -> bool {
        let sent = self.say(id, &answer.encode());
        self.release(id);
        sent
    }

    pub fn release(&mut self, id: u64) {
        self.all.retain(|h| h.id != id);
    }

    /// Lets go of all whose question is no longer on the island.
    pub fn keep(&mut self, ids: &[u64]) {
        self.all.retain(|h| !h.waits || ids.contains(&h.id));
    }
}

// The settings of the assistants.

/// The profiles on this computer, with the files the person pointed to first.
fn files(added: &[String]) -> Vec<(Agent, PathBuf)> {
    let added = added
        .iter()
        .map(PathBuf::from)
        .filter(|f| f.parent().is_some_and(Path::is_dir));
    let mut all: Vec<(Agent, PathBuf)> = added.filter_map(|f| hooks_file(&f)).collect();
    all.extend(claude_files().into_iter().map(|f| (Agent::Claude, f)));
    all.push((Agent::Codex, codex_file()));
    let mut seen = std::collections::HashSet::new();
    all.retain(|(_, f)| seen.insert(f.clone()));
    // Claude first. Within each, the order stays.
    all.sort_by_key(|(agent, _)| *agent == Agent::Codex);
    all
}

/// The file with the hooks for a settings file the person pointed to.
pub fn hooks_file(chosen: &Path) -> Option<(Agent, PathBuf)> {
    let (agent, name) = hooks_beside(chosen.file_name()?.to_str()?)?;
    Some((agent, chosen.with_file_name(name)))
}

pub fn profiles(added: &[String]) -> Vec<Profile> {
    let home = home();
    let profile = |(agent, file): (Agent, PathBuf)| {
        let (name, folder) = names(&file, &home);
        let connected = connected(&file);
        let file = file.to_string_lossy().into_owned();
        Profile {
            agent,
            name,
            folder,
            connected,
            added: added.contains(&file),
            file,
        }
    };
    files(added).into_iter().map(profile).collect()
}

/// What to call a profile, and its folder, short enough to tell it from the others.
fn names(file: &Path, home: &Path) -> (String, String) {
    let folder = file.parent().unwrap_or(Path::new(""));
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let own = name(folder).unwrap_or_else(|| folder.display().to_string());
    match folder.parent().filter(|p| *p != home).and_then(name) {
        // For example a project's own settings.
        Some(above) if own.starts_with('.') => (profile_name(&above), format!("{above}/{own}")),
        _ => (profile_name(&own), own),
    }
}

/// Codex's hooks, whether or not it has been used here.
fn codex_file() -> PathBuf {
    let folder = std::env::var_os("CODEX_HOME").map(PathBuf::from);
    folder.unwrap_or_else(|| home().join(".codex")).join("hooks.json")
}

/// Claude Code's settings files on this computer: the usual one, the one named by
/// CLAUDE_CONFIG_DIR, and any extra profile folders beside the usual one.
fn claude_files() -> Vec<PathBuf> {
    let set = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    let mut folders: Vec<PathBuf> = set.into_iter().collect();
    let home = home();
    folders.push(home.join(".claude"));
    for entry in std::fs::read_dir(&home).into_iter().flatten().flatten() {
        let path = entry.path();
        let extra = entry.file_name().to_string_lossy().starts_with(".claude-");
        if extra && (path.join("settings.json").is_file() || path.join("projects").is_dir()) {
            folders.push(path);
        }
    }
    folders.sort();
    folders.dedup();
    folders.into_iter().map(|f| f.join("settings.json")).collect()
}

pub fn connected(file: &Path) -> bool {
    std::fs::read_to_string(file).is_ok_and(|s| is_connected(&s))
}

/// This program as a hook has to name it.
fn command(agent: Agent) -> Result<String, String> {
    let path = program()?.to_string_lossy().into_owned();
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    if agent == Agent::Claude || path.chars().all(plain) {
        return Ok(path);
    }
    // Codex hands the line to a shell.
    if path.contains(['"', '$', '`', '\\']) {
        return Err("Codex cannot start a program from this folder. Move Jazeera Notch first.".into());
    }
    Ok(format!("\"{path}\""))
}

/// Brings hooks up to date that an earlier version of this program wrote, or one
/// that has been moved here since.
pub fn refresh(added: &[String]) {
    for (agent, file) in files(added) {
        let (Ok(program), Ok(text)) = (command(agent), std::fs::read_to_string(&file)) else {
            continue;
        };
        let Some(before) = connected_program(&text) else {
            continue;
        };
        let ours = before == program.trim_matches('"') || !Path::new(&before).exists();
        if ours && is_outdated(&text, agent, &program) {
            let _ = change(&file, agent, true);
        }
    }
}

/// Adds or removes our hooks in one file, keeping a copy of the original beside it.
pub fn change(file: &Path, agent: Agent, add: bool) -> Result<(), String> {
    let before = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound && add => String::new(),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let ours = is_connected(&before);
    if !add && !ours {
        return Ok(());
    }
    let after = if add {
        connect(&before, agent, &command(agent)?)?
    } else {
        disconnect(&before)?
    };
    if !ours && !before.is_empty() {
        let backup = file.with_extension("json.before-jazeera-notch");
        // With the original's permissions, because it can hold secrets.
        std::fs::copy(file, backup).map_err(|e| e.to_string())?;
    }
    write_file(file, after.as_bytes(), 0o600).map_err(|e| e.to_string())
}
