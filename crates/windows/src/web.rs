//! Downloads, for the short-lived child processes only.

use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::Foundation::Uri;
use windows::Storage::Streams::{DataReader, UnicodeEncoding};
use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior};
use windows::Web::Http::{HttpClient, HttpStringContent};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::{Error, HSTRING, Result, init_mta};

fn client() -> Result<HttpClient> {
    init_mta()?;
    let filter = HttpBaseProtocolFilter::new()?;
    filter
        .CacheControl()?
        .SetReadBehavior(HttpCacheReadBehavior::MostRecent)?;
    HttpClient::Create(&filter)
}

fn reason(e: Error) -> String {
    e.message().trim().to_string()
}

pub fn text(link: &str) -> std::result::Result<String, String> {
    let get = || {
        client()?
            .GetStringAsync(&Uri::CreateUri(&HSTRING::from(link))?)?
            .join()
    };
    Ok(get().map_err(reason)?.to_string_lossy())
}

/// Sends a form and returns the answer. Only for answers that are no errors.
pub fn post(link: &str, form: &[(&str, &str)]) -> std::result::Result<String, String> {
    let send = || {
        let plain = |s: &str| Uri::EscapeComponent(&HSTRING::from(s)).map(|s| s.to_string_lossy());
        let mut body = String::new();
        for (key, value) in form {
            body += &format!("{key}={}&", plain(value)?);
        }
        let form = HttpStringContent::CreateFromStringWithEncodingAndMediaType(
            &HSTRING::from(body.trim_end_matches('&')),
            UnicodeEncoding::Utf8,
            &HSTRING::from("application/x-www-form-urlencoded"),
        )?;
        let answer = client()?
            .PostAsync(&Uri::CreateUri(&HSTRING::from(link))?, &form)?
            .join()?;
        let text = answer.Content()?.ReadAsStringAsync()?.join()?.to_string_lossy();
        Ok((answer.IsSuccessStatusCode()?, text))
    };
    match send().map_err(reason)? {
        (true, text) => Ok(text),
        (false, text) => Err(text),
    }
}

pub fn bytes(link: &str) -> std::result::Result<Vec<u8>, String> {
    let get = || {
        let buffer = client()?
            .GetBufferAsync(&Uri::CreateUri(&HSTRING::from(link))?)?
            .join()?;
        let mut bytes = vec![0; buffer.Length()? as usize];
        DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
        Ok(bytes)
    };
    get().map_err(reason)
}

/// Runs one of this program's other jobs and returns what it printed. Waits for it,
/// so call it on a thread of its own.
pub fn child(args: &[&str]) -> std::result::Result<String, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let out = Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// The child's side of `child`: prints the result and gives the exit code.
pub fn answer(result: std::result::Result<String, String>) -> i32 {
    use std::io::Write;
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
