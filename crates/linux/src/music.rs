//! What is playing, from every player that speaks MPRIS: browsers, Spotify, VLC and
//! nearly all others. They report changes, so nothing here polls.
//! Reference: https://specifications.freedesktop.org/mpris-spec/latest/

use crate::bus::{Bus, Kind, Message, Value};
use crate::calendar::now;
use island_core::state::{Media, Track};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

struct Player {
    /// Its name on the bus.
    name: String,
    /// The name its signals come from.
    owner: String,
    /// The calls that are not answered yet.
    asked_owner: u32,
    asked: u32,
    track: Option<Track>,
    /// Where the cover is.
    art: String,
    /// When it last began to play.
    since: u64,
}

#[derive(Default)]
pub struct Music {
    players: Vec<Player>,
    /// The call that lists the names on the bus.
    listed: u32,
}

impl Music {
    pub fn start(bus: &mut Bus) -> Self {
        bus.listen(&format!(
            "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='{PATH}'"
        ));
        bus.listen(&format!("type='signal',interface='{PLAYER}',member='Seeked'"));
        bus.listen(
            "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',\
             arg0namespace='org.mpris.MediaPlayer2'",
        );
        Self {
            players: Vec::new(),
            listed: bus.daemon("ListNames", "", &[]),
        }
    }

    fn add(&mut self, bus: &mut Bus, name: &str) {
        // This one only repeats the others.
        if !name.starts_with(PREFIX) || name == "org.mpris.MediaPlayer2.playerctld" {
            return;
        }
        self.players.retain(|p| p.name != name);
        self.players.push(Player {
            name: name.into(),
            owner: String::new(),
            asked_owner: bus.daemon("GetNameOwner", "s", &[Value::str(name)]),
            asked: bus.properties(name, PATH, PLAYER),
            track: None,
            art: String::new(),
            since: 0,
        });
    }

    /// Takes a message. Returns whether something changed.
    pub fn take(&mut self, bus: &mut Bus, m: &Message) -> bool {
        if m.kind == Kind::Signal {
            if m.is("org.freedesktop.DBus", "NameOwnerChanged") {
                let (name, owner) = (m.text(0).to_string(), m.text(2));
                let before = self.players.len();
                self.players.retain(|p| p.name != name);
                if !owner.is_empty() {
                    self.add(bus, &name);
                }
                return self.players.len() < before;
            }
            let Some(player) = self.players.iter_mut().find(|p| p.owner == m.sender) else {
                return false;
            };
            if m.is(PLAYER, "Seeked") {
                let Some(track) = &mut player.track else {
                    return false;
                };
                track.position = m.arg(0).and_then(Value::int).unwrap_or(0).max(0) as u64 / 1000;
                track.as_of = now();
                return true;
            }
            if m.member == "PropertiesChanged" && m.text(0) == PLAYER {
                // Ask for everything, since the position is never part of the news.
                player.asked = bus.properties(&player.name, PATH, PLAYER);
            }
            return false;
        }
        if m.answers == self.listed {
            for name in m.arg(0).map(Value::list).unwrap_or_default() {
                self.add(bus, name.text().unwrap_or_default());
            }
            return false;
        }
        if let Some(player) = self.players.iter_mut().find(|p| p.asked_owner == m.answers) {
            player.owner = m.text(0).into();
        } else if let Some(player) = self.players.iter_mut().find(|p| p.asked == m.answers) {
            let was = player.track.as_ref().is_some_and(|t| t.playing);
            let read = m.arg(0).filter(|_| m.kind == Kind::Answer);
            let (track, art) = read.and_then(|v| track(&player.name, v)).unzip();
            (player.track, player.art) = (track, art.unwrap_or_default());
            if !was && player.track.as_ref().is_some_and(|t| t.playing) {
                player.since = now();
            }
            return true;
        }
        false
    }

    /// The one that plays, or that was paused last.
    fn current(&self) -> Option<&Player> {
        let playing = |p: &Player| p.track.as_ref().is_some_and(|t| t.playing);
        let all = self.players.iter().filter(|p| p.track.is_some());
        all.max_by_key(|p| (playing(p), p.since))
    }

    /// The track to show, and where its cover is.
    pub fn track(&self) -> (Option<Track>, &str) {
        let current = self.current();
        (
            current.and_then(|p| p.track.clone()),
            current.map_or("", |p| p.art.as_str()),
        )
    }

    pub fn control(&self, bus: &mut Bus, member: &str) {
        if let Some(player) = self.current() {
            bus.call(&player.name, PATH, PLAYER, member, "", &[]);
        }
    }
}

fn track(player: &str, v: &Value) -> Option<(Track, String)> {
    let state = v.get("PlaybackStatus").and_then(Value::text)?;
    if state == "Stopped" {
        return None;
    }
    let data = v.get("Metadata")?;
    let text = |key| data.get(key).and_then(Value::text).unwrap_or_default();
    let can = |key| v.get(key).and_then(Value::bool).unwrap_or(false);
    // In millionths of a second.
    let time = |v: Option<&Value>| v.and_then(Value::int).unwrap_or(0).max(0) as u64 / 1000;
    let artists = data.get("xesam:artist");
    let names: Vec<&str> = artists
        .map(Value::list)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::text)
        .collect();
    let artist = if names.is_empty() {
        artists.and_then(Value::text).unwrap_or_default().into()
    } else {
        names.join(", ")
    };
    let mut title = text("xesam:title").to_string();
    if title.is_empty() {
        let file = crate::files::path_of(text("xesam:url"));
        title = file
            .and_then(|f| Some(f.file_stem()?.to_string_lossy().into_owned()))
            .unwrap_or_default();
    }
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    let track = Track {
        media: media(player, text("xesam:url")),
        title,
        artist,
        playing: state == "Playing",
        can_previous: can("CanGoPrevious"),
        can_next: can("CanGoNext"),
        duration: time(data.get("mpris:length")),
        position: time(v.get("Position")),
        as_of: now(),
    };
    Some((track, text("mpris:artUrl").into()))
}

/// Players do not say what they play, but their name and the file do.
fn media(player: &str, address: &str) -> Media {
    let name = player.trim_start_matches(PREFIX).to_ascii_lowercase();
    let is = |all: &[&str]| all.iter().any(|n| name.starts_with(n));
    let ending = address
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    const VIDEO: [&str; 8] = ["mp4", "mkv", "webm", "avi", "mov", "m4v", "ogv", "mpg"];
    if VIDEO.contains(&ending.as_str()) {
        return Media::Video;
    }
    if is(&[
        "chrom",
        "firefox",
        "brave",
        "opera",
        "vivaldi",
        "microsoft-edge",
        "epiphany",
        "plasma-browser",
        "zen",
    ]) {
        return Media::Other;
    }
    if is(&["totem", "celluloid", "haruna", "dragonplayer", "showtime"]) {
        return Media::Video;
    }
    if is(&["vlc", "mpv", "smplayer", "kodi"]) && address.is_empty() {
        return Media::Other;
    }
    Media::Song
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_players_say() {
        let v = |kind: &str, value| Value::variant(kind, value);
        let data = Value::Dict(vec![
            (Value::str("xesam:title"), v("s", Value::str("Song"))),
            (
                Value::str("xesam:artist"),
                v("as", Value::List(vec![Value::str("A"), Value::str("B")])),
            ),
            (Value::str("mpris:length"), v("t", Value::Uint(180_000_000))),
            (Value::str("mpris:artUrl"), v("s", Value::str("file:///a.png"))),
        ]);
        let all = |state: &str| {
            Value::Dict(vec![
                (Value::str("PlaybackStatus"), v("s", Value::str(state))),
                (Value::str("Metadata"), v("a{sv}", data.clone())),
                (Value::str("CanGoNext"), v("b", Value::Bool(true))),
                (Value::str("Position"), v("x", Value::Int(2_500_000))),
            ])
        };
        let (track, art) = track("org.mpris.MediaPlayer2.spotify", &all("Playing")).unwrap();
        assert_eq!((track.title.as_str(), track.artist.as_str()), ("Song", "A, B"));
        assert_eq!((track.duration, track.position), (180_000, 2_500));
        assert!(track.playing && track.can_next && !track.can_previous);
        assert_eq!((track.media, art.as_str()), (Media::Song, "file:///a.png"));
        assert!(super::track("x", &all("Stopped")).is_none());
        assert_eq!(
            media("org.mpris.MediaPlayer2.firefox.instance1", ""),
            Media::Other
        );
        assert_eq!(media("org.mpris.MediaPlayer2.vlc", "file:///a.MKV"), Media::Video);
    }
}
