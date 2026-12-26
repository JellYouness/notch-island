#![cfg(target_os = "linux")]

mod app;
mod bus;
mod calendar;
mod claude;
mod devices;
mod dialog;
mod display;
mod event;
mod files;
mod keys;
mod music;
mod notices;
mod portal;
mod sensors;
mod sessions;
mod settings;
mod shared;
mod sound;
mod startup;
mod text;
mod update;
mod wayland;
mod web;
mod x11;

/// The same program has several jobs. Hooks, calendar downloads, pictures and updates
/// run as separate processes that end when they are done, so that what they need never
/// stays in the island's memory.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let code = match args.first().map(String::as_str) {
        Some(island_core::claude::HOOK_ARG) => {
            claude::run_hook(rest.first().map(String::as_str));
            0
        }
        Some(calendar::ARG) => calendar::run(),
        Some(files::ARG) => files::run(rest),
        Some(update::ARG) => update::run(rest),
        Some("--version") => {
            println!("Jazeera Notch {}", update::CURRENT);
            0
        }
        first => app::run(first == Some(update::UPDATED_ARG)),
    };
    std::process::exit(code);
}
