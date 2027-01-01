#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod claude;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod clock;
#[cfg(windows)]
mod discord;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
mod glass;
#[cfg(windows)]
mod island;
#[cfg(windows)]
mod levels;
#[cfg(windows)]
mod notices;
#[cfg(windows)]
mod portraits;
#[cfg(windows)]
mod privacy;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod screens;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod startup;
#[cfg(windows)]
mod surface;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod text;
#[cfg(windows)]
mod thumbs;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod web;

/// The same program has several jobs. Hooks, notifications, file pictures and updates run as separate
/// processes that end when they are done, so that what they need never stays in the island's memory.
#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some(island_core::claude::HOOK_ARG) => claude::run_hook(args.get(1).map(String::as_str)),
        Some(thumbs::ARG) => thumbs::run(args.get(1).map(String::as_str)),
        Some(thumbs::PICK_ARG) => std::process::exit(thumbs::pick(args.get(1).map(String::as_str))),
        Some(discord::TOKEN_ARG) => {
            let arg = |i: usize| args.get(i).map(String::as_str);
            std::process::exit(discord::run_token(arg(1), arg(2)))
        }
        Some(discord::FACE_ARG) => {
            std::process::exit(discord::run_face(args.get(1).map(String::as_str)));
        }
        Some(notices::ARG) => std::process::exit(notices::run(args.len() > 1)),
        Some(update::ARG) => std::process::exit(update::run(args.get(1).map(String::as_str))),
        first => island::run(first == Some(update::UPDATED_ARG)),
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This is the Windows app. Build it with --target x86_64-pc-windows-gnu or on Windows.");
}
