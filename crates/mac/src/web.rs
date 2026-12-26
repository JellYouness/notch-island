//! Downloads, and running this program's other jobs. The system's own curl does the
//! work, so that nothing of it ever stays in the island's memory.

use std::io::Write;
use std::process::{Command, Stdio};

/// Larger than anything we ask for.
const MAX_BYTES: &str = "33554432";

pub fn bytes(link: &str) -> Result<Vec<u8>, String> {
    let mut curl = Command::new("/usr/bin/curl")
        .args(["--fail", "--silent", "--show-error", "--location", "--compressed"])
        .args([
            "--proto",
            "=https",
            "--max-time",
            "120",
            "--max-filesize",
            MAX_BYTES,
        ])
        // Links can be secrets, and everybody can read the arguments of a program.
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let link = link.replace('\\', "\\\\").replace('"', "\\\"");
    if let Some(mut to) = curl.stdin.take() {
        let _ = writeln!(to, "url = \"{link}\"");
    }
    let out = curl.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let reason = String::from_utf8_lossy(&out.stderr);
    // "curl: (6) Could not resolve host: ..."
    let reason = reason.trim().rsplit_once(") ").map_or(reason.trim(), |r| r.1);
    Err(reason.into())
}

pub fn text(link: &str) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&bytes(link)?).into_owned())
}

/// Runs one of this program's other jobs and returns what it printed. Waits for it,
/// so call it on a thread of its own.
pub fn child(args: &[&str]) -> Result<String, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// The child's side of `child`: prints the result and gives the exit code.
pub fn answer(result: Result<String, String>) -> i32 {
    match result {
        Ok(text) => {
            let _ = std::io::stdout().write_all(text.as_bytes());
            0
        }
        Err(reason) => {
            let _ = std::io::stderr().write_all(reason.as_bytes());
            1
        }
    }
}
