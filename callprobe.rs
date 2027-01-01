//! Looks, for a few minutes, which buttons the windows of call programs have. Presses nothing,
//! and prints no window titles or texts other than the names of buttons.
use std::{collections::HashMap, time::{Duration, Instant}};
use windows::{core::*, Win32::{Foundation::*, System::{Com::*, Threading::*, Variant::VARIANT}, UI::{Accessibility::*, WindowsAndMessaging::*}}};

unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL { unsafe { (*(l.0 as *mut Vec<HWND>)).push(h); } TRUE }
fn program(h: HWND) -> String { unsafe {
    let mut pid = 0; GetWindowThreadProcessId(h, Some(&mut pid));
    let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
    let mut b = [0u16; 400]; let mut n = 400; let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n); let _ = CloseHandle(p);
    if r.is_err() { return String::new() } String::from_utf16_lossy(&b[..n as usize]).rsplit('\\').next().unwrap_or("").to_string()
} }
fn main() -> Result<()> { unsafe {
    let minutes: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(5);
    CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
    let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let button = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
    let start = Instant::now(); let mut before: HashMap<isize, String> = HashMap::new();
    println!("watching for {minutes} minutes");
    while start.elapsed() < Duration::from_secs(minutes * 60) {
        let mut all: Vec<HWND> = vec![]; let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
        let mut now = HashMap::new();
        for h in all {
            if !IsWindowVisible(h).as_bool() { continue }
            let exe = program(h); let low = exe.to_lowercase();
            if !["whatsapp", "teams", "discord", "shellexperiencehost", "msedgewebview2", "applicationframehost"].iter().any(|n| low.contains(n)) { continue }
            let mut c = [0u16; 100]; let n = GetClassNameW(h, &mut c); let class = String::from_utf16_lossy(&c[..n as usize]);
            let mut r = RECT::default(); let _ = GetWindowRect(h, &mut r);
            let took = Instant::now(); let mut names = vec![];
            if let Ok(e) = ui.ElementFromHandle(h) { if let Ok(found) = e.FindAll(TreeScope_Descendants, &button) {
                for i in 0..found.Length().unwrap_or(0).min(60) { if let Ok(b) = found.GetElement(i) {
                    let id = b.CurrentAutomationId().map(|s| String::from_utf16_lossy(&s)).unwrap_or_default();
                    let name = b.CurrentName().map(|s| String::from_utf16_lossy(&s)).unwrap_or_default();
                    // Others can hold a person's name or message.
                    let low = name.to_lowercase();
                    let call = ["mute", "muet", "micro", "sourdine", "accept", "répondre", "answer", "declin", "refuser", "décroch", "raccroch", "termin", "end", "quitter", "leave", "hang", "appel", "call", "cam", "vid", "parleur", "speaker", "activer", "rejoindre", "join", "ignor"].iter().any(|k| low.contains(k));
                    let name = if !call { "(other)".into() } else if name.chars().count() > 40 { "(long)".into() } else { name };
                    let press = b.GetCurrentPattern(UIA_InvokePatternId).is_ok();
                    names.push(format!("{name:?}/{id}/{}", if press { "press" } else { "-" }));
                } }
            } }
            now.insert(h.0 as isize, format!("{exe} {class} {}x{} {}ms top {}: {}", r.right - r.left, r.bottom - r.top, took.elapsed().as_millis() / 200 * 200, GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0, names.join(", ")));
        }
        let t = start.elapsed().as_secs();
        for (h, line) in &now { if before.get(h) != Some(line) { println!("[{t}s] {h:x} {line}"); } }
        for h in before.keys() { if !now.contains_key(h) { println!("[{t}s] {h:x} gone"); } }
        before = now; std::thread::sleep(Duration::from_millis(700));
    }
    Ok(())
} }
