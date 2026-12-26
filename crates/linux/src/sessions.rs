//! The windows that Claude and Codex run in. Only X11 tells a program which window
//! belongs to which process, so with Wayland this finds the windows of programs that
//! still use X11, and nothing for the others.

use std::collections::HashMap;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

pub struct Sessions {
    x: RustConnection,
    root: Window,
}

/// A process's parent and name.
fn process(id: u32) -> Option<(u32, String)> {
    let stat = std::fs::read_to_string(format!("/proc/{id}/stat")).ok()?;
    // The name is in brackets and may hold anything, even brackets.
    let (start, end) = (stat.find('(')?, stat.rfind(')')?);
    let parent = stat[end + 1..].split_whitespace().nth(1)?;
    Some((parent.parse().ok()?, stat[start + 1..end].into()))
}

impl Sessions {
    pub fn connect() -> Option<Self> {
        std::env::var_os("DISPLAY")?;
        let (x, screen) = x11rb::connect(None).ok()?;
        let root = x.setup().roots.get(screen)?.root;
        Some(Self { x, root })
    }

    fn atom(&self, name: &str) -> Option<Atom> {
        Some(self.x.intern_atom(true, name.as_bytes()).ok()?.reply().ok()?.atom)
    }

    fn numbers(&self, window: Window, name: &str) -> Option<Vec<u32>> {
        let cookie = self
            .x
            .get_property(false, window, self.atom(name)?, AtomEnum::ANY, 0, 4096);
        Some(cookie.ok()?.reply().ok()?.value32()?.collect())
    }

    /// The window in front.
    pub fn front(&self) -> Option<Window> {
        let window = *self.numbers(self.root, "_NET_ACTIVE_WINDOW")?.first()?;
        (window != 0).then_some(window)
    }

    fn title(&self, window: Window) -> String {
        let read = || {
            let name = self.atom("_NET_WM_NAME")?;
            let cookie = self.x.get_property(false, window, name, AtomEnum::ANY, 0, 1024);
            Some(cookie.ok()?.reply().ok()?.value)
        };
        String::from_utf8_lossy(&read().unwrap_or_default()).into_owned()
    }

    /// The terminal or editor window this process was started from, found by walking
    /// up through the parent processes.
    pub fn find(&self, project: &str) -> Option<Window> {
        // The one in front is last.
        let windows = self.numbers(self.root, "_NET_CLIENT_LIST_STACKING")?;
        let mut owners: HashMap<u32, Vec<Window>> = HashMap::new();
        for window in windows.into_iter().rev() {
            if let Some(owner) = self
                .numbers(window, "_NET_WM_PID")
                .and_then(|n| n.first().copied())
            {
                owners.entry(owner).or_default().push(window);
            }
        }
        let mut id = std::process::id();
        for _ in 0..32 {
            let (parent, _) = process(id)?;
            if let Some(mine) = owners.get(&id) {
                // An editor has one process for many windows, so prefer the project's own.
                let named = |w: &&Window| !project.is_empty() && self.title(**w).contains(project);
                return mine.iter().find(named).or(mine.first()).copied();
            }
            if parent <= 1 {
                return None;
            }
            id = parent;
        }
        None
    }

    pub fn raise(&self, window: Window) -> Option<()> {
        let kind = self.atom("_NET_ACTIVE_WINDOW")?;
        // 2 stands for a pager, whose wish window managers always follow.
        let event = ClientMessageEvent::new(32, window, kind, [2, 0, 0, 0, 0]);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.x.send_event(false, self.root, mask, event).ok()?;
        self.x.flush().ok()
    }
}
