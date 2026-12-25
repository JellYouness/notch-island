//! The Claude Code side: the short-lived hook process, and adding the hooks to
//! Claude Code's settings when the person asks for it.

use crate::island::find_island;
use crate::settings::write_file;
use island_core::claude::{Kind, connect, disconnect, is_connected, parse_hook};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

/// Marks our own WM_COPYDATA messages.
pub const COPY_ID: usize = 0x4e49_0001;

/// Runs inside Claude Code: passes the event on and prints nothing, so it can
/// never change what Claude does.
pub fn run_hook() {
    let mut input = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut input);
    let Some(island) = find_island() else { return };
    let Some(mut event) = parse_hook(&String::from_utf8_lossy(&input)) else {
        return;
    };
    if !matches!(event.kind, Kind::ToolRan { .. } | Kind::Cleared) {
        event.window = session_window(&event.project).map_or(0, |w| w.0 as usize as u64);
    }
    let text = event.encode();
    let data = COPYDATASTRUCT {
        dwData: COPY_ID,
        cbData: text.len() as u32,
        lpData: text.as_ptr().cast_mut().cast(),
    };
    // SAFETY: `data` and `text` live until the call returns.
    unsafe {
        let data = LPARAM(&raw const data as isize);
        SendMessageTimeoutW(island, WM_COPYDATA, WPARAM(0), data, SMTO_ABORTIFHUNG, 500, None);
    }
}

struct Windows {
    /// Process, window and title of every ordinary window, front to back.
    found: Vec<(u32, HWND, String)>,
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the `Windows` passed by `session_window`, which waits for us.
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

/// The terminal or editor window this process was started from, found by walking
/// up through the parent processes.
fn session_window(project: &str) -> Option<HWND> {
    let mut parents = HashMap::new();
    let mut list = Windows { found: Vec::new() };
    // SAFETY: the snapshot is closed after use and the callback only runs during the call.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
            parents.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut list as isize));
    }
    let mut process = std::process::id();
    for _ in 0..32 {
        let (parent, name) = parents.get(&process)?;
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

/// Claude Code's settings files on this PC: the usual one, the one named by
/// CLAUDE_CONFIG_DIR, and any extra profile folders beside the usual one.
pub fn settings_files() -> Vec<PathBuf> {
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

pub fn connected(files: &[PathBuf]) -> bool {
    files
        .iter()
        .any(|f| std::fs::read_to_string(f).is_ok_and(|s| is_connected(&s)))
}

/// Adds or removes our hooks in one file, keeping a copy of the original beside it.
pub fn change(file: &PathBuf, add: bool) -> Result<(), String> {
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
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        connect(&before, &program.to_string_lossy())?
    } else {
        disconnect(&before)?
    };
    if !ours && !before.is_empty() {
        let backup = file.with_extension("json.before-notch-island");
        std::fs::write(backup, &before).map_err(|e| e.to_string())?;
    }
    write_file(file, &after).map_err(|e| e.to_string())
}
