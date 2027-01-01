//! What Discord's app tells other programs on the same computer about a call, and what
//! they can ask of it. The platform carries the messages; this only reads and writes them.

use serde_json::{Value, json};

/// What the person agrees to in Discord's own window.
const SCOPES: [&str; 3] = ["rpc", "rpc.voice.read", "rpc.voice.write"];
const EVENTS: [&str; 5] = [
    "VOICE_STATE_CREATE",
    "VOICE_STATE_UPDATE",
    "VOICE_STATE_DELETE",
    "SPEAKING_START",
    "SPEAKING_STOP",
];

/// The kind of a message, which is a number in front of it, and its text.
pub const HELLO: u32 = 0;
pub const FRAME: u32 = 1;
pub const CLOSE: u32 = 2;
pub const PING: u32 = 3;
pub const PONG: u32 = 4;
/// Nothing Discord says is longer.
pub const LONGEST: usize = 4 << 20;

pub fn packet(kind: u32, text: &str) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
    out
}

/// Something else answers at the other end.
#[derive(Debug)]
pub struct NotDiscord;

/// The first whole message that has arrived, taken out of `bytes`. An error means that
/// this is not Discord.
pub fn take(bytes: &mut Vec<u8>) -> Result<Option<(u32, String)>, NotDiscord> {
    let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let (Some(kind), Some(length)) = (number(0), number(4)) else {
        return Ok(None);
    };
    let end = 8 + length as usize;
    if length as usize > LONGEST {
        return Err(NotDiscord);
    }
    if bytes.len() < end {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&bytes[8..end]).into_owned();
    bytes.drain(..end);
    Ok(Some((kind, text)))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
    /// Where the picture is, if the person has chosen one.
    pub picture: Option<String>,
    pub speaks: bool,
}

/// The call as Discord sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Room {
    pub members: Vec<Member>,
    pub muted: bool,
    pub deaf: bool,
}

/// What to do after a message.
#[derive(Debug, PartialEq)]
pub enum Step {
    Send(Value),
    /// The person has agreed. This code gets a token.
    Exchange(String),
    /// The token is no longer good.
    Expired,
    /// The person said no, or Discord did not let them choose.
    Refused(String),
    Changed,
}

/// One conversation with Discord.
#[derive(Default)]
pub struct Client {
    channel: Option<String>,
    room: Room,
}

fn command(name: &str, args: Value) -> Value {
    json!({"cmd": name, "args": args, "nonce": name})
}

fn event(name: &str, on: bool, args: Value) -> Value {
    let command = if on { "SUBSCRIBE" } else { "UNSUBSCRIBE" };
    json!({"cmd": command, "evt": name, "args": args, "nonce": name})
}

pub fn hello(app: &str) -> String {
    json!({"v": 1, "client_id": app}).to_string()
}

/// Opens Discord's window that asks the person.
pub fn authorize(app: &str, challenge: &str) -> Value {
    let args = json!({
        "client_id": app,
        "scopes": SCOPES,
        "code_challenge": challenge,
        "code_challenge_method": "S256",
    });
    command("AUTHORIZE", args)
}

pub fn authenticate(token: &str) -> Value {
    command("AUTHENTICATE", json!({"access_token": token}))
}

pub fn mute(on: bool) -> Value {
    command("SET_VOICE_SETTINGS", json!({"mute": on}))
}

pub fn deafen(on: bool) -> Value {
    command("SET_VOICE_SETTINGS", json!({"deaf": on}))
}

pub fn leave() -> Value {
    command("SELECT_VOICE_CHANNEL", json!({"channel_id": null}))
}

fn member(v: &Value) -> Option<Member> {
    let user = &v["user"];
    let id = user["id"].as_str()?;
    let name = [&v["nick"], &user["global_name"], &user["username"]];
    let name = name
        .into_iter()
        .filter_map(Value::as_str)
        .find(|n| !n.trim().is_empty());
    // Both become part of an address.
    let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let avatar = user["avatar"].as_str().filter(|a| plain(a) && plain(id));
    Some(Member {
        id: id.into(),
        name: name.unwrap_or("Somebody").into(),
        picture: avatar.map(|a| format!("https://cdn.discordapp.com/avatars/{id}/{a}.png?size=128")),
        speaks: false,
    })
}

impl Client {
    /// The call, while there is one.
    pub fn room(&self) -> Option<&Room> {
        self.channel.as_ref().map(|_| &self.room)
    }

    fn join(&mut self, channel: Option<&str>) -> Vec<Step> {
        let mut steps = Vec::new();
        if self.channel.as_deref() == channel {
            return steps;
        }
        let listen = |id: &str, on| {
            let args = json!({"channel_id": id});
            EVENTS.map(|e| Step::Send(event(e, on, args.clone())))
        };
        if let Some(old) = self.channel.take() {
            steps.extend(listen(&old, false));
        }
        if let Some(new) = channel {
            steps.extend(listen(new, true));
            self.channel = Some(new.into());
        }
        self.room.members.clear();
        steps.push(Step::Changed);
        steps
    }

    fn settle(&mut self, data: &Value) {
        let was = |now: &Value, before| now.as_bool().unwrap_or(before);
        self.room.muted = was(&data["mute"], self.room.muted);
        self.room.deaf = was(&data["deaf"], self.room.deaf);
    }

    /// Takes one message of Discord's.
    pub fn hear(&mut self, v: &Value) -> Vec<Step> {
        let (data, failed) = (&v["data"], v["evt"] == "ERROR");
        let members = &mut self.room.members;
        let speaker = |v: &Value| v["user_id"].as_str().map(String::from);
        match (
            v["cmd"].as_str().unwrap_or_default(),
            v["evt"].as_str().unwrap_or_default(),
        ) {
            ("AUTHORIZE", _) => {
                let why = data["message"].as_str().unwrap_or("Discord did not agree");
                match data["code"].as_str() {
                    Some(code) if !failed => vec![Step::Exchange(code.into())],
                    _ => vec![Step::Refused(why.into())],
                }
            }
            ("AUTHENTICATE", _) if failed => vec![Step::Expired],
            ("AUTHENTICATE", _) => vec![
                Step::Send(event("VOICE_CHANNEL_SELECT", true, json!({}))),
                Step::Send(event("VOICE_SETTINGS_UPDATE", true, json!({}))),
                Step::Send(command("GET_VOICE_SETTINGS", json!({}))),
                Step::Send(command("GET_SELECTED_VOICE_CHANNEL", json!({}))),
            ],
            _ if failed => Vec::new(),
            ("GET_SELECTED_VOICE_CHANNEL", _) => {
                let mut steps = self.join(data["id"].as_str());
                let all = data["voice_states"].as_array().into_iter().flatten();
                self.room.members = all.filter_map(member).collect();
                steps.push(Step::Changed);
                steps
            }
            ("GET_VOICE_SETTINGS" | "SET_VOICE_SETTINGS", _) | ("DISPATCH", "VOICE_SETTINGS_UPDATE") => {
                let before = self.room.clone();
                self.settle(data);
                let changed = before != self.room;
                changed.then_some(Step::Changed).into_iter().collect()
            }
            ("DISPATCH", "VOICE_CHANNEL_SELECT") => {
                let mut steps = self.join(data["channel_id"].as_str());
                if self.channel.is_some() {
                    steps.push(Step::Send(command("GET_SELECTED_VOICE_CHANNEL", json!({}))));
                }
                steps
            }
            ("DISPATCH", "VOICE_STATE_CREATE" | "VOICE_STATE_UPDATE") => {
                let Some(mut new) = member(data) else {
                    return Vec::new();
                };
                match members.iter_mut().find(|m| m.id == new.id) {
                    Some(known) => {
                        new.speaks = known.speaks;
                        if *known == new {
                            return Vec::new();
                        }
                        *known = new;
                    }
                    None => members.push(new),
                }
                vec![Step::Changed]
            }
            ("DISPATCH", "VOICE_STATE_DELETE") => {
                let id = data["user"]["id"].as_str().unwrap_or_default();
                members.retain(|m| m.id != id);
                vec![Step::Changed]
            }
            ("DISPATCH", now @ ("SPEAKING_START" | "SPEAKING_STOP")) => {
                let who = speaker(data);
                let found = members.iter_mut().find(|m| Some(&m.id) == who.as_ref());
                let speaks = now == "SPEAKING_START";
                match found.filter(|m| m.speaks != speaks) {
                    Some(m) => {
                        m.speaks = speaks;
                        vec![Step::Changed]
                    }
                    None => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }
}

/// Bytes as Discord wants them in an address.
pub fn base64url(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let n = three
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..=three.len() {
            out.push(LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str, nick: &str) -> Value {
        json!({"nick": nick, "user": {"id": id, "username": "u", "avatar": "a_1f"}, "voice_state": {}})
    }

    fn said(event: &str, data: Value) -> Value {
        json!({"cmd": "DISPATCH", "evt": event, "data": data})
    }

    #[test]
    fn messages_come_in_pieces() {
        let whole = [packet(FRAME, "{}"), packet(PING, "é")].concat();
        let mut bytes = Vec::new();
        let mut got = Vec::new();
        for b in whole {
            bytes.push(b);
            got.extend(take(&mut bytes).unwrap());
        }
        assert_eq!(got, [(FRAME, "{}".into()), (PING, "é".into())]);
        assert!(take(&mut vec![1, 0, 0, 0, 255, 255, 255, 255]).is_err());
    }

    #[test]
    fn a_call_from_beginning_to_end() {
        let mut c = Client::default();
        let steps = c.hear(&json!({"cmd": "AUTHENTICATE", "evt": null, "data": {"user": {"id": "1"}}}));
        assert_eq!(steps.len(), 4);
        assert!(c.room().is_none());
        let room =
            json!({"id": "7", "name": "Lounge", "voice_states": [person("1", "mia"), person("2", "")]});
        let steps = c.hear(&json!({"cmd": "GET_SELECTED_VOICE_CHANNEL", "data": room}));
        let asks = |v: &Value| v["cmd"] == "SUBSCRIBE" && v["args"]["channel_id"] == "7";
        assert_eq!(
            steps
                .iter()
                .filter(|s| matches!(s, Step::Send(v) if asks(v)))
                .count(),
            5
        );
        let names = |c: &Client| -> Vec<String> {
            let room = c.room().unwrap();
            room.members
                .iter()
                .map(|m| format!("{}{}", m.name, if m.speaks { "!" } else { "" }))
                .collect()
        };
        assert_eq!(names(&c), ["mia", "u"]);
        let link = "https://cdn.discordapp.com/avatars/1/a_1f.png?size=128";
        assert_eq!(c.room().unwrap().members[0].picture.as_deref(), Some(link));

        let talks = said("SPEAKING_START", json!({"user_id": "1"}));
        assert_eq!(c.hear(&talks), [Step::Changed]);
        assert_eq!(c.hear(&talks), [], "nothing new");
        c.hear(&said("VOICE_STATE_UPDATE", person("1", "Mia")));
        c.hear(&said("VOICE_STATE_CREATE", person("3", "leo")));
        c.hear(&said("VOICE_STATE_DELETE", person("2", "")));
        assert_eq!(names(&c), ["Mia!", "leo"]);
        c.hear(&json!({"cmd": "SET_VOICE_SETTINGS", "data": {"mute": true}}));
        assert!(c.room().unwrap().muted && !c.room().unwrap().deaf);

        let steps = c.hear(&said("VOICE_CHANNEL_SELECT", json!({"channel_id": null})));
        assert_eq!(steps.len(), 6, "five to stop listening, and the news");
        assert!(c.room().is_none());
    }

    #[test]
    fn a_person_can_say_no() {
        let mut c = Client::default();
        let no = json!({"cmd": "AUTHORIZE", "evt": "ERROR", "data": {"message": "OAuth2 Error"}});
        assert_eq!(c.hear(&no), [Step::Refused("OAuth2 Error".into())]);
        let yes = json!({"cmd": "AUTHORIZE", "data": {"code": "abc"}});
        assert_eq!(c.hear(&yes), [Step::Exchange("abc".into())]);
        let old = json!({"cmd": "AUTHENTICATE", "evt": "ERROR", "data": {"code": 4009}});
        assert_eq!(c.hear(&old), [Step::Expired]);
    }

    #[test]
    fn pictures_only_come_from_discord() {
        let mut odd = person("1", "x");
        odd["user"]["avatar"] = "../../evil?".into();
        assert_eq!(member(&odd).unwrap().picture, None);
    }

    #[test]
    fn base64_without_its_end() {
        for (from, to) in [
            (&b""[..], ""),
            (b"f", "Zg"),
            (b"fo", "Zm8"),
            (b"foo", "Zm9v"),
            (b"\xfb\xff\xfe", "-__-"),
        ] {
            assert_eq!(base64url(from), to);
        }
    }
}
