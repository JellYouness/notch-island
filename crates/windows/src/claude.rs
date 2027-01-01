//! The side of Claude Code and Codex: the hook process, which lives until its
//! question is answered, and adding the hooks to their settings when the person
//! asks for it.

use crate::island::{CLASS, find_island};
use crate::settings::write_file;
use island_core::ask::{Answer, Ask, decision};
use island_core::claude::{
    Agent, CODEX_ARG, Kind, connect, connected_program, disconnect, hooks_beside, is_connected, is_outdated,
    parse_hook, profile_name,
};
use island_core::state::Profile;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::GetShortPathNameW;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

/// Marks our own WM_COPYDATA messages.
pub const COPY_ID: usize = 0x4e49_0001;
/// The program of Claude's own app.
const CLAUDE_APP: &str = "claude.exe";
/// The window in which a hook waits for the island's answer.
const REPLY_CLASS: PCWSTR = w!("JazeeraNotchReply");
/// How long Codex waits when it is not known which window it is in. It shows its
/// own question only after that.
const BLIND_WAIT: Duration = Duration::from_secs(45);

thread_local! {
    static REPLY: RefCell<Option<End>> = const { RefCell::new(None) };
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
    let Some(island) = find_island() else { return };
    let Ok(input) = serde_json::from_slice(&input) else {
        return;
    };
    let Some(mut event) = parse_hook(&input, agent) else {
        return;
    };
    let processes = Processes::list();
    if !matches!(event.kind, Kind::ToolRan { .. } | Kind::Cleared) {
        event.window = processes
            .window(&event.project)
            .map_or(0, |w| w.0 as usize as u64);
    }
    let session = HWND(event.window as usize as *mut _);
    // The session looks busy for as long as Claude waits for the next message, so that
    // is only for one that somebody can write in, and it must be noticed when they do.
    let next = matches!(event.ask, Some(Ask::Next(_)));
    let own = processes.is_desktop_app();
    if next && !(is_attended() && (own || event.window != 0)) {
        event.ask = None;
    }
    // Codex hides its own question until the hook is done, so it must be done at
    // once when somebody is there to see it.
    let looking = || agent == Agent::Codex && session != HWND::default() && front() == session;
    if event.ask.is_some() && !looking() {
        event.reply = reply_window().map_or(0, |w| w.0 as usize as u64);
    }
    // The next message goes either way, until the person begins to use the session.
    let hands = RefCell::new(Hands::new());
    let used = || {
        let there =
            || front() == session && session != HWND::default() || own && processes.is_claude(front());
        next && hands.borrow_mut().at_work(there)
    };
    if send(island, &event.encode()) && event.reply != 0 {
        let blind = agent == Agent::Codex && event.window == 0;
        let deadline = blind.then(|| Instant::now() + BLIND_WAIT);
        let over = || looking() || used() || deadline.is_some_and(|d| Instant::now() > d);
        match wait(island, processes.parent(), over) {
            End::Answered(answer) => {
                if let Some(text) = decision(&input, &answer) {
                    let _ = writeln!(std::io::stdout(), "{text}");
                }
            }
            // Its own question is in a window that was not found, so say so.
            End::Over if !next && !looking() => {
                event.reply = 0;
                send(island, &event.encode());
            }
            End::Over | End::Released => {}
        }
    }
}

/// Notices that somebody types or clicks, without seeing what: there was input, but the
/// pointer has not moved.
struct Hands {
    input: u32,
    pointer: POINT,
    since: Option<Instant>,
}

impl Hands {
    fn new() -> Self {
        let (input, pointer) = Self::now();
        Self {
            input,
            pointer,
            since: None,
        }
    }

    fn now() -> (u32, POINT) {
        let mut last = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        let mut pointer = POINT::default();
        // SAFETY: both fill in a local.
        unsafe {
            let _ = GetLastInputInfo(&mut last);
            let _ = GetCursorPos(&mut pointer);
        }
        (last.dwTime, pointer)
    }

    /// Whether they are busy in the window that `there` says is in front. The island's
    /// own keys and clicks look the same at first, but then it comes to the front.
    fn at_work(&mut self, there: impl Fn() -> bool) -> bool {
        const SETTLES: Duration = Duration::from_secs(1);
        let (input, pointer) = Self::now();
        let pressed = input != self.input && pointer == self.pointer && !on_island(pointer);
        (self.input, self.pointer) = (input, pointer);
        if self.since.is_none() && !pressed {
            return false;
        }
        if !there() {
            self.since = None;
            return false;
        }
        self.since.get_or_insert_with(Instant::now).elapsed() >= SETTLES
    }
}

fn on_island(pointer: POINT) -> bool {
    let mut name = [0; 64];
    // SAFETY: plain calls, which fill in a local.
    let length = unsafe { GetClassNameW(WindowFromPoint(pointer), &mut name) } as usize;
    // SAFETY: a constant string.
    name[..length] == *unsafe { CLASS.as_wide() }
}

/// Whether the session has a window to write in. Scripts start Claude without one, and
/// must not wait for anybody.
fn is_attended() -> bool {
    std::env::var("CLAUDE_CODE_ENTRYPOINT").is_ok_and(|e| !e.starts_with("sdk"))
}

fn front() -> HWND {
    // SAFETY: plain call.
    unsafe { GetForegroundWindow() }
}

/// Sends text to one of our windows, in whichever process. Returns whether it was taken.
pub fn send(to: HWND, text: &str) -> bool {
    let data = COPYDATASTRUCT {
        dwData: COPY_ID,
        cbData: text.len() as u32,
        lpData: text.as_ptr().cast_mut().cast(),
    };
    let mut taken = 0;
    // SAFETY: `data` and `text` live until the call returns.
    unsafe {
        let data = LPARAM(&raw const data as isize);
        let sent = SendMessageTimeoutW(
            to,
            WM_COPYDATA,
            WPARAM(0),
            data,
            SMTO_ABORTIFHUNG,
            500,
            Some(&mut taken),
        );
        sent.0 != 0 && taken == 1
    }
}

/// The text that came with a WM_COPYDATA message, if it is one of ours.
///
/// # Safety
/// `lp` must be that of a WM_COPYDATA message that is being handled.
pub unsafe fn received(lp: LPARAM) -> Option<String> {
    // SAFETY: Windows copied the sender's data into our process for the length of
    // this message. It is checked before it is used.
    unsafe {
        let data = &*(lp.0 as *const COPYDATASTRUCT);
        if data.dwData != COPY_ID || data.lpData.is_null() || data.cbData >= 64 * 1024 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize);
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// A window nobody sees, only for receiving the answer.
fn reply_window() -> Option<HWND> {
    // SAFETY: the usual setup of a window on this thread.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(reply_proc),
            hInstance: instance,
            lpszClassName: REPLY_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let (style, parent) = (Default::default(), Some(HWND_MESSAGE));
        let none = Default::default();
        CreateWindowExW(
            style,
            REPLY_CLASS,
            None,
            none,
            0,
            0,
            0,
            0,
            parent,
            None,
            Some(instance),
            None,
        )
        .ok()
    }
}

unsafe extern "system" fn reply_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COPYDATA => {
            // SAFETY: this is such a message.
            let answer = unsafe { received(lp) }.as_deref().and_then(Answer::decode);
            let taken = answer.is_some();
            if let Some(answer) = answer {
                REPLY.set(Some(End::Answered(answer)));
            }
            LRESULT(taken as isize)
        }
        // The island put the question away.
        WM_CLOSE => {
            REPLY.with_borrow_mut(|r| {
                r.get_or_insert(End::Released);
            });
            LRESULT(0)
        }
        // SAFETY: everything else is Windows' business.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn wait(island: HWND, parent: Option<HANDLE>, over: impl Fn() -> bool) -> End {
    let handles: Vec<HANDLE> = parent.into_iter().collect();
    loop {
        if let Some(reply) = REPLY.take() {
            return reply;
        }
        // SAFETY: the usual message loop. The handle stays open until the process ends.
        unsafe {
            if over() {
                return End::Over;
            }
            if !IsWindow(Some(island)).as_bool() {
                return End::Released;
            }
            let woken = MsgWaitForMultipleObjects(Some(&handles), false, 400, QS_ALLINPUT);
            if !handles.is_empty() && woken == WAIT_OBJECT_0 {
                return End::Released;
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
    }
}

/// Every process with its parent and name.
struct Processes(HashMap<u32, (u32, String)>);

struct Windows {
    /// Process, window and title of every ordinary window, front to back.
    found: Vec<(u32, HWND, String)>,
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the `Windows` passed by `Processes::window`, which waits for us.
    unsafe {
        let list = &mut *(list.0 as *mut Windows);
        let mut title = [0u16; 256];
        let length = GetWindowTextW(hwnd, &mut title) as usize;
        if length > 0 && IsWindowVisible(hwnd).as_bool() && GetWindow(hwnd, GW_OWNER).is_err() {
            let mut process = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            list.found
                .push((process, hwnd, String::from_utf16_lossy(&title[..length])));
        }
    }
    true.into()
}

impl Processes {
    fn list() -> Self {
        let mut all = HashMap::new();
        // SAFETY: the snapshot is closed after use.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return Self(all);
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                all.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        Self(all)
    }

    /// Whoever started this process. When that ends, nobody wants the answer.
    fn parent(&self) -> Option<HANDLE> {
        let (parent, _) = self.0.get(&std::process::id())?;
        // SAFETY: plain call. The handle is needed until this process ends.
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, *parent).ok() }
    }

    /// Whether Claude's own app runs this session, and no terminal or editor.
    fn is_desktop_app(&self) -> bool {
        let (mut process, mut outermost) = (std::process::id(), "");
        for _ in 0..32 {
            let Some((parent, name)) = self.0.get(&process) else {
                break;
            };
            // One of these starts every app.
            if ["explorer.exe", "svchost.exe", "sihost.exe"].contains(&name.as_str()) {
                break;
            }
            outermost = name;
            process = *parent;
        }
        outermost == CLAUDE_APP
    }

    /// Whether this is a window of Claude's own app. It may have been opened since.
    fn is_claude(&self, window: HWND) -> bool {
        let mut process = 0;
        // SAFETY: fills in a local.
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        self.0.get(&process).is_some_and(|p| p.1 == CLAUDE_APP)
    }

    /// The terminal or editor window this process was started from, found by walking
    /// up through the parent processes.
    fn window(&self, project: &str) -> Option<HWND> {
        let mut list = Windows { found: Vec::new() };
        // SAFETY: the callback only runs during the call.
        unsafe {
            let _ = EnumWindows(Some(collect), LPARAM(&raw mut list as isize));
        }
        let mut process = std::process::id();
        for _ in 0..32 {
            let (parent, name) = self.0.get(&process)?;
            // Everything started from the desktop descends from Explorer.
            if name == "explorer.exe" {
                return None;
            }
            let mine: Vec<_> = list.found.iter().filter(|w| w.0 == process).collect();
            // An editor has one process for many windows, so prefer the project's own.
            let named = mine.iter().find(|w| !project.is_empty() && w.2.contains(project));
            if let Some(w) = named.or(mine.first()) {
                return Some(w.1);
            }
            process = *parent;
        }
        None
    }
}

/// The profiles on this PC, with the files the person pointed to first.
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
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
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
        Some(above) if own.starts_with('.') => (profile_name(&above), format!("{above}\\{own}")),
        _ => (profile_name(&own), own),
    }
}

/// Codex's hooks, whether or not it has been used here.
fn codex_file() -> Option<PathBuf> {
    let home = || Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".codex"));
    let folder = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(home)?;
    Some(folder.join("hooks.json"))
}

/// Claude Code's settings files on this PC: the usual one, the one named by
/// CLAUDE_CONFIG_DIR, and any extra profile folders beside the usual one.
fn claude_files() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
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
    let plain = |p: &str| !p.contains([' ', '&', '(', ')', '^', '%', '\'']);
    let full = path.to_string_lossy().into_owned();
    if agent == Agent::Claude || plain(&full) {
        return Ok(full);
    }
    // Codex hands the line to a shell, where a path without spaces is the only one
    // that needs no quotes. Windows has a second, short name for most folders.
    let folder = path.parent().unwrap_or(Path::new(""));
    let mut short = [0; 512];
    // SAFETY: the strings live until the call returns.
    let length = unsafe { GetShortPathNameW(&HSTRING::from(folder), Some(&mut short)) } as usize;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let short = format!("{}\\{name}", String::from_utf16_lossy(&short[..length.min(512)]));
    if length > 0 && plain(&short) {
        Ok(short)
    } else {
        Ok(format!("\"{full}\""))
    }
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
    write_file(file, &after).map_err(|e| e.to_string())
}
