//! The few words and rules that differ from one system to the next.

#[cfg(target_os = "macos")]
mod system {
    pub const NOTIFICATIONS: &str = "Notifications";
    pub const STARTUP: &str = "Open at login";
    pub const POPUPS: [&str; 2] = ["Click an app to keep it off the island.", ""];
    /// The app itself, packed.
    pub const DOWNLOAD: (&str, &[u8]) = (".zip", b"PK");
    pub const LABELS: [&str; 9] = ["⌃⌥Y", "⌃⌥N", "⌃⌥A", "⌃⌥↩", "⌃⌥1", "⌃⌥2", "⌃⌥3", "⌃⌥4", "⌃⌥5"];
}

#[cfg(target_os = "linux")]
mod system {
    pub const NOTIFICATIONS: &str = "Notifications";
    pub const STARTUP: &str = "Start when you log in";
    pub const POPUPS: [&str; 2] = [
        "Click an app to keep it off the island. Your desktop",
        "still shows its own unless you turn those off there.",
    ];
    const PROGRAM: &str = if cfg!(target_arch = "aarch64") {
        "-linux-aarch64"
    } else {
        "-linux-x86_64"
    };
    pub const DOWNLOAD: (&str, &[u8]) = (PROGRAM, b"\x7fELF");
    pub const LABELS: [&str; 9] = [
        "Alt+Y",
        "Alt+N",
        "Alt+A",
        "Alt+Enter",
        "Alt+1",
        "Alt+2",
        "Alt+3",
        "Alt+4",
        "Alt+5",
    ];
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod system {
    pub const NOTIFICATIONS: &str = "Windows notifications";
    pub const STARTUP: &str = "Start with Windows";
    pub const POPUPS: [&str; 2] = [
        "Click an app to keep it off the island. Windows still",
        "shows its own pop-ups unless you turn those off there.",
    ];
    pub const DOWNLOAD: (&str, &[u8]) = (".exe", b"MZ");
    pub const LABELS: [&str; 9] = [
        "Alt+Y",
        "Alt+N",
        "Alt+A",
        "Alt+Enter",
        "Alt+1",
        "Alt+2",
        "Alt+3",
        "Alt+4",
        "Alt+5",
    ];
}

/// `DOWNLOAD` is how the name of an update ends, and how the file begins. `LABELS` are
/// the names of `state::KEYS`, together with the keys that are held with them.
pub use system::{DOWNLOAD, LABELS, NOTIFICATIONS, POPUPS, STARTUP};

/// What the feature shows. A Mac changes its brightness by itself all day, so there it is
/// only the volume.
pub const LEVELS: &str = if cfg!(target_os = "macos") {
    "Volume"
} else {
    "Volume and brightness"
};

/// Whether the system lets a program read the notifications of others.
pub const READS_NOTIFICATIONS: bool = !cfg!(target_os = "macos");
