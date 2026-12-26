#[cfg(target_os = "macos")]
mod bluetooth;
#[cfg(target_os = "macos")]
mod calendar;
#[cfg(target_os = "macos")]
mod camera;
#[cfg(target_os = "macos")]
mod claude;
#[cfg(target_os = "macos")]
mod clipboard;
#[cfg(target_os = "macos")]
mod event;
#[cfg(target_os = "macos")]
mod island;
#[cfg(target_os = "macos")]
mod keys;
#[cfg(target_os = "macos")]
mod music;
#[cfg(target_os = "macos")]
mod power;
#[cfg(target_os = "macos")]
mod screens;
#[cfg(target_os = "macos")]
mod settings;
#[cfg(target_os = "macos")]
mod sound;
#[cfg(target_os = "macos")]
mod startup;
#[cfg(target_os = "macos")]
mod text;
#[cfg(target_os = "macos")]
mod thumbs;
#[cfg(target_os = "macos")]
mod update;
#[cfg(target_os = "macos")]
mod web;
#[cfg(target_os = "macos")]
mod window;

/// Loads a framework that only one part needs, so that the island does without it until then. The program does not
/// name these to the linker: their classes are looked up by name, and a missing one ends the program.
#[cfg(target_os = "macos")]
fn load(framework: &str) -> *mut libc::c_void {
    let path = format!("/System/Library/Frameworks/{framework}.framework/{framework}");
    let path = std::ffi::CString::new(path).unwrap_or_default();
    // SAFETY: plain call. The system's own frameworks may be loaded at any time.
    unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) }
}

/// The same program has several jobs. Hooks, calendar downloads, file pictures and updates run as separate
/// processes that end when they are done, so that what they need never stays in the island's memory.
#[cfg(target_os = "macos")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some(island_core::claude::HOOK_ARG) => claude::run_hook(args.get(1).map(String::as_str)),
        Some(calendar::ARG) => std::process::exit(calendar::run()),
        Some(thumbs::ARG) => thumbs::run(args.get(1).map(String::as_str)),
        Some(thumbs::PICK_ARG) => std::process::exit(thumbs::pick(args.get(1).map(String::as_str))),
        Some(update::ARG) => std::process::exit(update::run(args.get(1).map(String::as_str))),
        first => island::run(first == Some(update::UPDATED_ARG)),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This is the Mac app. Build it on a Mac with crates/mac/bundle.sh.");
}
