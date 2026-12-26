//! Downloads, for the short-lived child processes only, and starting those.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

fn get(link: &str, limit: u64) -> Result<ureq::Body, String> {
    // Only fails if there is one already.
    // The newer one needs a C library that is larger than this whole program.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent("JazeeraNotch")
        .build()
        .into();
    let answer = agent.get(link).header("Cache-Control", "no-cache").call();
    let body = answer.map_err(|e| e.to_string())?.into_body();
    match body.content_length() {
        Some(length) if length > limit => Err("the download was too large".into()),
        _ => Ok(body),
    }
}

pub fn text(link: &str) -> Result<String, String> {
    const LIMIT: u64 = 32 * 1024 * 1024;
    let mut body = get(link, LIMIT)?;
    let text = body.with_config().limit(LIMIT).lossy_utf8(true).read_to_string();
    text.map_err(|e| e.to_string())
}

pub fn bytes(link: &str, limit: usize) -> Result<Vec<u8>, String> {
    let mut body = get(link, limit as u64)?;
    let bytes = body.with_config().limit(limit as u64).read_to_vec();
    bytes.map_err(|e| e.to_string())
}

/// Runs one of this program's other jobs and returns what it printed. Waits for it,
/// so call it on a thread of its own.
pub fn child(args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("/proc/self/exe")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().into())
    }
}

pub fn child_text(args: &[&str]) -> Result<String, String> {
    child(args).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// The child's side of `child`: prints the result and gives the exit code.
pub fn answer(result: Result<Vec<u8>, String>) -> i32 {
    match result {
        Ok(bytes) => std::io::stdout().write_all(&bytes).is_err() as i32,
        Err(reason) => {
            let _ = std::io::stderr().write_all(reason.as_bytes());
            1
        }
    }
}
