//! What the update feed says, and swapping the program's file for a newer one.

use crate::platform::DOWNLOAD;
use serde_json::Value;
use std::fmt;
use std::path::{Path, PathBuf};

/// A download larger than this is not one of ours.
pub const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().split('.').map(|p| {
            // `parse` alone would also accept "+1".
            let digits = p.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| p.parse().ok()).flatten()
        });
        let version = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self(version))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// The newest published version.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    /// The program's name beside the feed.
    pub file: String,
    pub sha256: [u8; 32],
    /// What is new, for the person to read. May be empty.
    pub notes: String,
}

impl Release {
    pub fn parse(json: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(json).ok()?;
        let file = v["file"].as_str()?;
        // Only a plain name, so the feed cannot point the download elsewhere.
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        if !file.ends_with(DOWNLOAD.0) || !file.chars().all(plain) {
            return None;
        }
        let notes = v["notes"].as_str().unwrap_or_default().trim();
        Some(Self {
            version: Version::parse(v["version"].as_str()?)?,
            file: file.into(),
            sha256: digest(v["sha256"].as_str()?)?,
            notes: notes.chars().take(600).collect(),
        })
    }

    /// Whether `bytes`, whose SHA-256 is `sha256`, is the program this release names.
    pub fn check(&self, bytes: &[u8], sha256: [u8; 32]) -> Result<(), String> {
        if bytes.starts_with(DOWNLOAD.1) && sha256 == self.sha256 {
            Ok(())
        } else {
            Err("the download was damaged".into())
        }
    }
}

fn digest(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn beside(program: &Path, ending: &str) -> PathBuf {
    let mut name = program.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

/// Puts `bytes` in the program's place. Windows does not let a running program be
/// overwritten but does let it be renamed, so the old one is moved aside and stays
/// there until the new one has started.
pub fn replace(program: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let (new, old) = (beside(program, ".new"), beside(program, ".old"));
    let swap = || {
        std::fs::write(&new, bytes)?;
        std::fs::rename(program, &old)?;
        std::fs::rename(&new, program).inspect_err(|_| {
            let _ = std::fs::rename(&old, program);
        })
    };
    swap().inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

/// Removes the previous version, which is only possible once it has ended.
pub fn clean_up(program: &Path) {
    let _ = std::fs::remove_file(beside(program, ".old"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(version: &str, file: &str, sha256: &str) -> String {
        serde_json::json!({"version": version, "file": file, "sha256": sha256, "notes": " Faster. "})
            .to_string()
    }

    #[test]
    fn versions_compare_as_numbers() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert_eq!(v("0.2.0\n").to_string(), "0.2.0");
        for bad in ["", "1.2", "1.2.3.4", "1.+2.3", "v1.2.3", "1..3"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert!(Version::parse(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[test]
    fn reads_only_a_sound_feed() {
        let hash = "0f".repeat(32);
        let end = DOWNLOAD.0;
        let release = Release::parse(&feed("0.3.0", &format!("notch-island-0.3.0{end}"), &hash)).unwrap();
        assert_eq!(release.sha256, [15; 32]);
        assert_eq!(release.notes, "Faster.");
        for name in ["../a", "https://x.test/a", "a?b", "a\\b"] {
            let file = format!("{name}{end}");
            assert_eq!(Release::parse(&feed("0.3.0", &file, &hash)), None, "{file}");
        }
        assert_eq!(Release::parse(&feed("0.3.0", "a.txt", &hash)), None);
        let file = format!("a{end}");
        assert_eq!(Release::parse(&feed("0.3.0", &file, "0f")), None);
        assert_eq!(Release::parse(&feed("0.3.0", &file, &"é".repeat(32))), None);
        assert_eq!(Release::parse("404: Not Found"), None);
    }

    #[test]
    fn refuses_a_damaged_download() {
        let release = Release::parse(&feed("0.3.0", &format!("a{}", DOWNLOAD.0), &"0f".repeat(32))).unwrap();
        let ours = [DOWNLOAD.1, b"..."].concat();
        assert!(release.check(&ours, [15; 32]).is_ok());
        assert!(release.check(&ours, [14; 32]).is_err());
        assert!(release.check(b"<html>", [15; 32]).is_err());
    }

    #[test]
    fn swaps_the_file_and_cleans_up() {
        let folder = std::env::temp_dir().join(format!("island-update-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("notch-island.exe");
        std::fs::write(&program, "one").unwrap();
        replace(&program, b"two").unwrap();
        assert_eq!(std::fs::read(&program).unwrap(), b"two");
        assert_eq!(std::fs::read(beside(&program, ".old")).unwrap(), b"one");
        // A leftover from last time is not in the way.
        replace(&program, b"three").unwrap();
        assert_eq!(std::fs::read(beside(&program, ".old")).unwrap(), b"two");
        clean_up(&program);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);

        // With no program to replace, nothing is left behind.
        let missing = folder.join("missing.exe");
        assert!(replace(&missing, b"x").is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
