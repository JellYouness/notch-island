//! The notifications of other programs. The bus lets a connection listen to what others
//! say, and a notification is a call to the desktop.

use crate::bus::{Bus, Message, Value};
use crate::event::Heard;
use crate::files::{entry, entry_value};
use island_core::canvas::Image;

const DESKTOP: &str = "org.freedesktop.Notifications";
/// How GNOME's own apps and sandboxed ones do it.
const GTK: &str = "org.gtk.Notifications";
/// Icons are kept at this size, enough for the island at 200% scaling.
pub const ICON: u32 = 72;

pub struct Notices {
    pub bus: Bus,
}

impl Notices {
    /// A connection of its own, because one that listens cannot do anything else.
    pub fn start() -> std::io::Result<Self> {
        let mut bus = Bus::session()?;
        let rules = [
            format!("type='method_call',interface='{DESKTOP}',member='Notify'"),
            format!("type='method_call',interface='{GTK}',member='AddNotification'"),
        ];
        let rules = Value::List(rules.iter().map(|r| Value::str(r)).collect());
        bus.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus.Monitoring",
            "BecomeMonitor",
            "asu",
            &[rules, Value::Int(0)],
        );
        Ok(Self { bus })
    }
}

/// What a message announces, and the name of its icon if it brings no picture.
pub fn read(m: &Message) -> Option<(Heard, String)> {
    let heard = if m.is(DESKTOP, "Notify") {
        desktop(m)
    } else if m.is(GTK, "AddNotification") {
        gtk(m)
    } else {
        None
    };
    heard.filter(|(h, _)| !h.title.is_empty() || !h.text.is_empty())
}

fn desktop(m: &Message) -> Option<(Heard, String)> {
    let hints = m.arg(6)?;
    let hint = |key| hints.get(key).and_then(Value::text).unwrap_or_default();
    // Volume keys and the like, which the island shows in its own way.
    let level = hints.get("value").is_some()
        || !hint("x-canonical-private-synchronous").is_empty()
        || !hint("x-dunst-stack-tag").is_empty();
    if level {
        return None;
    }
    let (app, named, icon) = (hint("desktop-entry"), m.text(0), m.text(2));
    let id = if app.is_empty() { named } else { app };
    let picture = ["image-data", "image_data", "icon_data"];
    let picture = picture.iter().find_map(|k| hints.get(k)).and_then(raw_image);
    let path = [hint("image-path"), hint("image_path"), icon]
        .into_iter()
        .find(|p| !p.is_empty());
    let icon = match path {
        Some(path) => path.into(),
        None => app_icon(id),
    };
    let heard = Heard {
        app: id.into(),
        name: app_name(app, named),
        title: plain(m.text(3)),
        text: plain(m.text(4)),
        icon: picture,
    };
    Some((heard, icon))
}

fn gtk(m: &Message) -> Option<(Heard, String)> {
    let (app, v) = (m.text(0), m.arg(2)?);
    let text = |key| v.get(key).and_then(Value::text).unwrap_or_default();
    // An icon is its kind and what that needs, here one or several names.
    let icon = v.get("icon").map(Value::list).unwrap_or_default();
    let icon = match icon {
        [kind, name] if kind.text() == Some("themed") => name
            .list()
            .first()
            .and_then(Value::text)
            .or(name.text())
            .map(String::from),
        [kind, file] if kind.text() == Some("file") => file.text().map(String::from),
        _ => None,
    };
    let heard = Heard {
        app: app.into(),
        name: app_name(app, ""),
        title: text("title").into(),
        text: text("body").into(),
        icon: None,
    };
    Some((heard, icon.unwrap_or_else(|| app_icon(app))))
}

fn app_icon(app: &str) -> String {
    let entry = entry(app);
    let icon = entry.as_deref().and_then(|e| entry_value(e, "Icon"));
    icon.unwrap_or(app).into()
}

fn app_name(app: &str, named: &str) -> String {
    let entry = entry(app);
    let name = entry.as_deref().and_then(|e| entry_value(e, "Name"));
    let name = name.or(Some(named).filter(|n| !n.is_empty())).unwrap_or(app);
    if name.is_empty() {
        "An app".into()
    } else {
        name.into()
    }
}

/// The text without its markup, which some programs use for bold words and links.
fn plain(text: &str) -> String {
    const MARKS: [&str; 6] = ["b", "i", "u", "a", "img", "br"];
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name = rest[1..].trim_start_matches('/');
        let name = &name[..name
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(name.len())];
        match rest
            .find('>')
            .filter(|_| MARKS.contains(&name.to_ascii_lowercase().as_str()))
        {
            Some(end) => rest = &rest[end + 1..],
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    for (code, c) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        out = out.replace(code, c);
    }
    out.trim().into()
}

/// A picture that is part of the message: width, height, bytes in a row, whether it is
/// see-through, bits in a sample, samples in a pixel, and the pixels.
fn raw_image(v: &Value) -> Option<Image> {
    let [w, h, row, _, bits, samples, Value::Bytes(data)] = v.list() else {
        return None;
    };
    let side = |v: &Value| {
        v.int()
            .and_then(|v| usize::try_from(v).ok())
            .filter(|v| (1..=8192).contains(v))
    };
    let (w, h, row, samples) = (
        side(w)?,
        side(h)?,
        side(row).or(row.int().map(|r| r as usize))?,
        side(samples)?,
    );
    if bits.int() != Some(8) || !(3..=4).contains(&samples) || row < w * samples {
        return None;
    }
    // Averages the pixels that become one, and never makes a picture larger.
    let scale = (ICON as f32 / w.max(h) as f32).min(1.0);
    let small = |v: usize| ((v as f32 * scale).round() as usize).max(1);
    let (out_w, out_h) = (small(w), small(h));
    let mut px = Vec::with_capacity(out_w * out_h);
    for y in 0..out_h {
        for x in 0..out_w {
            let mut sum = [0u32; 4];
            let mut count = 0;
            for from_y in y * h / out_h..((y + 1) * h / out_h).max(y * h / out_h + 1) {
                for from_x in x * w / out_w..((x + 1) * w / out_w).max(x * w / out_w + 1) {
                    let p = data.get(from_y * row + from_x * samples..)?.get(..samples)?;
                    let a = p.get(3).map_or(255, |a| *a as u32);
                    for (s, v) in sum.iter_mut().zip([p[0], p[1], p[2]]) {
                        *s += v as u32 * a / 255;
                    }
                    sum[3] += a;
                    count += 1;
                }
            }
            let [r, g, b, a] = sum.map(|s| s / count);
            px.push(a << 24 | r << 16 | g << 8 | b);
        }
    }
    Some(Image {
        w: out_w,
        h: out_h,
        px,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_goes_and_text_stays() {
        assert_eq!(plain("<b>Hi</b> <a href=\"x\">you</a> &amp; me"), "Hi you & me");
        assert_eq!(plain("1 < 2 > 1 <3"), "1 < 2 > 1 <3");
        assert_eq!(plain("a &amp;lt; b"), "a &lt; b");
        assert_eq!(plain("<"), "<");
    }

    #[test]
    fn reads_a_notification() {
        let hints = |all: Vec<(&str, Value)>| {
            let entry = |(k, v): (&str, Value)| (Value::str(k), Value::variant("v", v));
            Value::Dict(all.into_iter().map(entry).collect())
        };
        let picture = Value::Struct(vec![
            Value::Int(1),
            Value::Int(1),
            Value::Int(4),
            Value::Bool(true),
            Value::Int(8),
            Value::Int(4),
            Value::Bytes(vec![255, 0, 0, 255]),
        ]);
        let message = |hints| Message {
            interface: DESKTOP.into(),
            member: "Notify".into(),
            body: vec![
                Value::str("Mail"),
                Value::Int(0),
                Value::str("mail-icon"),
                Value::str("New"),
                Value::str("<i>Hello</i>"),
                Value::List(vec![]),
                hints,
                Value::Int(-1),
            ],
            ..Default::default()
        };
        let (heard, icon) = read(&message(hints(vec![("image-data", picture)]))).unwrap();
        assert_eq!((heard.app.as_str(), heard.name.as_str()), ("Mail", "Mail"));
        assert_eq!((heard.title.as_str(), heard.text.as_str()), ("New", "Hello"));
        assert_eq!(heard.icon.unwrap().px, [0xffff_0000]);
        assert_eq!(icon, "mail-icon");
        assert!(read(&message(hints(vec![("value", Value::Int(3))]))).is_none());
        assert!(read(&Message::default()).is_none());
    }
}
