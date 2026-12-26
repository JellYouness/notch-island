//! The side of Claude Code and Codex: the hook process, which lives until its
//! question is answered, its line to the island, and adding the hooks to their
//! settings when the person asks for it.

use crate::event::{UiEvent, send};
use crate::settings::{folder, home, write_file};
use island_core::ask::{Answer, decision};
use island_core::claude::{
    Agent, CODEX_ARG, Event, Kind, connect, connected_program, disconnect, hooks_beside, is_connected,
    is_outdated, parse_hook, profile_name,
};
use island_core::state::Profile;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long Codex waits when it is not known which app it is in. It shows its own
/// question only after that.
const BLIND_WAIT: Duration = Duration::from_secs(45);
const MAX_BYTES: usize = 64 * 1024;

/// How waiting for an answer ends.
enum End {
    Answered(Answer),
    /// Nobody will answer: the question was put away or settled elsewhere, or the
    /// island or the assistant is gone.
    Released,
    /// The assistant has to ask by itself now.
    Over,
}

fn socket() -> Option<PathBuf> {
    folder().map(|f| f.join("socket"))
}

fn write_text(to: &mut UnixStream, text: &str) -> std::io::Result<()> {
    let mut bytes = (text.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(text.as_bytes());
    to.write_all(&bytes)
}

fn read_text(from: &mut UnixStream) -> Option<String> {
    let mut length = [0; 4];
    from.read_exact(&mut length).ok()?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_BYTES {
        return None;
    }
    let mut bytes = vec![0; length];
    from.read_exact(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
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
    let Ok(input) = serde_json::from_slice(&input) else {
        return;
    };
    let Some(mut event) = parse_hook(&input, agent) else {
        return;
    };
    if !matches!(event.kind, Kind::ToolRan { .. } | Kind::Cleared) {
        event.window = app_above().unwrap_or(0);
    }
    // The island puts a number of its own here.
    event.reply = event.ask.is_some() as u64;
    let Some(mut line) = tell(&event) else { return };
    if event.reply == 0 {
        return;
    }
    let blind = agent == Agent::Codex && event.window == 0;
    match wait(&mut line, blind.then(|| Instant::now() + BLIND_WAIT)) {
        End::Answered(answer) => {
            if let Some(text) = decision(&input, &answer) {
                let _ = writeln!(std::io::stdout(), "{text}");
            }
        }
        // Its own question is in an app that was not found, so say so.
        End::Over => {
            drop(line);
            event.reply = 0;
            tell(&event);
        }
        End::Released => {}
    }
}

/// Gives the event to the island. Returns the line to it if it was taken.
fn tell(event: &Event) -> Option<UnixStream> {
    let mut line = UnixStream::connect(socket()?).ok()?;
    line.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    write_text(&mut line, &event.encode()).ok()?;
    let mut taken = [0];
    line.read_exact(&mut taken).ok()?;
    (taken == [1]).then_some(line)
}

fn wait(line: &mut UnixStream, deadline: Option<Instant>) -> End {
    // SAFETY: plain calls.
    let parent = || unsafe { libc::getppid() };
    let started_by = parent();
    let _ = line.set_read_timeout(Some(Duration::from_millis(400)));
    let mut first = [0];
    loop {
        match line.read(&mut first) {
            Ok(0) => return End::Released,
            Ok(_) => break,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return End::Released,
        }
        // When whoever started this process ends, nobody wants the answer.
        if parent() != started_by {
            return End::Released;
        }
        if deadline.is_some_and(|d| Instant::now() > d) {
            return End::Over;
        }
    }
    let answer = read_text(line).as_deref().and_then(Answer::decode);
    answer.map_or(End::Released, End::Answered)
}

/// Sends the answer to a waiting hook.
pub fn answer(line: &mut UnixStream, answer: &Answer) -> bool {
    // One byte ahead, for the hook to wait on.
    line.write_all(&[1]).is_ok() && write_text(line, &answer.encode()).is_ok()
}

/// Whether another island is running for this account.
pub fn is_running() -> bool {
    socket().is_some_and(|path| UnixStream::connect(path).is_ok())
}

/// Listens for hooks from now on.
pub fn listen() -> std::io::Result<()> {
    let path = socket().ok_or_else(|| std::io::Error::other("its folder could not be made"))?;
    // One that is left over from a crash. Nobody listens there, see `is_running`.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(path)?;
    std::thread::spawn(move || {
        for line in listener.incoming().flatten() {
            std::thread::spawn(move || receive(line));
        }
    });
    Ok(())
}

fn receive(mut line: UnixStream) -> Option<()> {
    line.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    line.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
    let event = Event::decode(&read_text(&mut line)?)?;
    send(UiEvent::Hook(Box::new(event), line));
    Some(())
}

/// Tells the hook whether its event is on show.
pub fn take(line: &mut UnixStream, taken: bool) {
    let _ = line.write_all(&[taken as u8]);
}

/// Notices when a waiting hook has ended.
pub fn watch(line: &UnixStream, hook: u64) {
    let Ok(mut line) = line.try_clone() else { return };
    let _ = line.set_read_timeout(None);
    std::thread::spawn(move || {
        // A hook says nothing more, so this returns when its end is closed.
        let _ = line.read(&mut [0]);
        send(UiEvent::HookGone(hook));
    });
}

fn parent_of(process: i32) -> Option<i32> {
    // SAFETY: fills in a local of the size that is given.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        let got = libc::proc_pidinfo(process, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size);
        (got == size).then_some(info.pbi_ppid as i32)
    }
}

fn path_of(process: i32) -> String {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: fills in a local of the size that is given.
    let length = unsafe { libc::proc_pidpath(process, path.as_mut_ptr().cast(), path.len() as u32) };
    String::from_utf8_lossy(&path[..length.max(0) as usize]).into_owned()
}

/// The name of the app that a process belongs to.
pub fn app_name(process: i32) -> String {
    let path = path_of(process);
    let app = path.split('/').find_map(|part| part.strip_suffix(".app"));
    let name = app.or(path.rsplit('/').next()).filter(|n| !n.is_empty());
    name.unwrap_or("Microphone").into()
}

/// The terminal, editor or other app that this process was started from: the highest
/// one of its parents that is an app.
fn app_above() -> Option<u64> {
    // SAFETY: plain call.
    let mut process = unsafe { libc::getppid() };
    let mut found = None;
    for _ in 0..32 {
        // Everything descends from the first process.
        if process <= 1 {
            break;
        }
        if path_of(process).contains(".app/Contents/MacOS/") {
            found = Some(process as u64);
        }
        match parent_of(process) {
            Some(parent) => process = parent,
            // For example "login" in a terminal, which belongs to the system.
            None => process = parent_by_table(process)?,
        }
    }
    found
}

/// The same for processes of other accounts, which only the system's table tells.
fn parent_by_table(process: i32) -> Option<i32> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "ppid=", "-p", &process.to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// The profiles on this Mac, with the files the person pointed to first.
fn files(added: &[String]) -> Vec<(Agent, PathBuf)> {
    let added = added
        .iter()
        .map(PathBuf::from)
        .filter(|f| f.parent().is_some_and(Path::is_dir));
    let mut all: Vec<(Agent, PathBuf)> = added.filter_map(|f| hooks_file(&f)).collect();
    all.extend(claude_files().into_iter().map(|f| (Agent::Claude, f)));
    all.extend(codex_file().map(|f| (Agent::Codex, f)));
    let mut seen = std::collections::HashSet::new();
    all.retain(|(_, f)| seen.insert(f.to_string_lossy().to_lowercase()));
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
        let (name, folder) = names(&file, home.as_deref());
        let connected = connected(&file);
        let file = file.to_string_lossy().into_owned();
        Profile {
            agent,
            name,
            folder,
            connected,
            added: added.iter().any(|a| a.eq_ignore_ascii_case(&file)),
            file,
        }
    };
    files(added).into_iter().map(profile).collect()
}

/// What to call a profile, and its folder, short enough to tell it from the others.
fn names(file: &Path, home: Option<&Path>) -> (String, String) {
    let folder = file.parent().unwrap_or(Path::new(""));
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let own = name(folder).unwrap_or_else(|| folder.display().to_string());
    match folder.parent().filter(|p| Some(*p) != home).and_then(name) {
        // For example a project's own settings.
        Some(above) if own.starts_with('.') => (profile_name(&above), format!("{above}/{own}")),
        _ => (profile_name(&own), own),
    }
}

/// Codex's hooks, whether or not it has been used here.
fn codex_file() -> Option<PathBuf> {
    let usual = || Some(home()?.join(".codex"));
    let folder = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(usual)?;
    Some(folder.join("hooks.json"))
}

/// Claude Code's settings files on this Mac: the usual one, the one named by
/// CLAUDE_CONFIG_DIR, and any extra profile folders beside the usual one.
fn claude_files() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(home) = home() {
        folders.push(home.join(".claude"));
        for entry in std::fs::read_dir(&home).into_iter().flatten().flatten() {
            let path = entry.path();
            let extra = entry.file_name().to_string_lossy().starts_with(".claude-");
            if extra && (path.join("settings.json").is_file() || path.join("projects").is_dir()) {
                folders.push(path);
            }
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
fn program(agent: Agent) -> Result<String, String> {
    let path = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = path.to_string_lossy();
    // Codex hands the line to a shell, and the app has a space in its name.
    Ok(match agent {
        Agent::Claude => path.into_owned(),
        Agent::Codex => format!("\"{path}\""),
    })
}

/// Brings hooks up to date that an earlier version of this program wrote, or one
/// that has been moved here since.
pub fn refresh(added: &[String]) {
    for (agent, file) in files(added) {
        let (Ok(program), Ok(text)) = (program(agent), std::fs::read_to_string(&file)) else {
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
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && add => String::new(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let ours = is_connected(&before);
    if !add && !ours {
        return Ok(());
    }
    let after = if add {
        connect(&before, agent, &program(agent)?)?
    } else {
        disconnect(&before)?
    };
    if !ours && !before.is_empty() {
        let backup = file.with_extension("json.before-jazeera-notch");
        std::fs::write(backup, &before).map_err(|e| e.to_string())?;
    }
    write_file(file, &after, 0o600).map_err(|e| e.to_string())
}
