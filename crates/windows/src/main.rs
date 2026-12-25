#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod calendar;
#[cfg(windows)]
mod claude;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
mod island;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod surface;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod text;

/// The same program has three jobs. Hooks and calendar downloads run as separate,
/// short-lived processes so that what they need never stays in the island's memory.
#[cfg(windows)]
fn main() {
    match std::env::args().nth(1).as_deref() {
        Some(island_core::claude::HOOK_ARG) => claude::run_hook(),
        Some(calendar::ARG) => std::process::exit(calendar::run()),
        _ => island::run(),
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This is the Windows app. Build it with --target x86_64-pc-windows-gnu or on Windows.");
}
