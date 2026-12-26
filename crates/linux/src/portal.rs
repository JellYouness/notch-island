//! Lets the person choose a file in the desktop's own window for that.

use crate::bus::{Bus, Kind, Value};
use crate::event::{Event, Notify};
use crate::files;
use rustix::event::{PollFd, PollFlags, poll};

const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";

/// What the file is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum For {
    Picture,
    Profile,
}

/// Opens the window and sends what was chosen, or nothing if the person changed
/// their mind.
pub fn choose(notify: &Notify, what: For) {
    notify.later(move || Event::Chosen(what, ask(what)));
}

fn ask(what: For) -> Result<Option<String>, String> {
    let missing = || "Your desktop has no window to choose a file (xdg-desktop-portal).".to_string();
    let mut bus = Bus::session().map_err(|_| missing())?;
    bus.listen(&format!("type='signal',interface='{REQUEST}',member='Response'"));
    let (title, options) = match what {
        For::Picture => {
            let images = Value::Struct(vec![Value::Uint(1), Value::str("image/*")]);
            let filter = Value::Struct(vec![Value::str("Pictures"), Value::List(vec![images])]);
            let filters = Value::variant("a(sa(us))", Value::List(vec![filter]));
            ("Choose a picture", vec![(Value::str("filters"), filters)])
        }
        For::Profile => ("Choose the settings file of Claude Code or Codex", Vec::new()),
    };
    let args = [Value::str(""), Value::str(title), Value::Dict(options)];
    let call = bus.call(NAME, PATH, CHOOSER, "OpenFile", "ssa{sv}", &args);
    loop {
        for m in bus.read().map_err(|_| missing())? {
            if m.answers == call && m.kind != Kind::Answer {
                return Err(missing());
            }
            if m.is(REQUEST, "Response") {
                let files = m.arg(1).and_then(|v| v.get("uris")).map(Value::list);
                let first = files.unwrap_or_default().first().and_then(Value::text);
                let path = first.and_then(files::path_of);
                return Ok(path.map(|p| p.to_string_lossy().into_owned()));
            }
        }
        // For as long as the person takes.
        let _ = poll(&mut [PollFd::new(&bus, PollFlags::IN)], None);
    }
}
