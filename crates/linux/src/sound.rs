//! The volume and who records, from PulseAudio or PipeWire, which speaks the same
//! language. A thread waits for changes, so nothing here polls.

use crate::event::{Event, Notify};
use pulseaudio::protocol::{self, Command, SubscriptionMask as Mask};
use std::ffi::{CStr, CString};
use std::io::{Cursor, Read};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// What to follow.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Wanted {
    pub volume: bool,
    pub microphone: bool,
}

/// Follows the sound until it is dropped.
pub struct Sound(UnixStream);

impl Drop for Sound {
    fn drop(&mut self) {
        // The thread then ends by itself.
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

type Failure = Box<dyn std::error::Error>;

/// The number of a message that says that something changed.
const NEWS: u32 = 66;

struct Line {
    stream: UnixStream,
    version: u16,
    serial: u32,
    /// Something changed since the last look.
    news: bool,
}

impl Sound {
    pub fn start(notify: &Notify, wanted: Wanted) -> Option<Self> {
        let stream = UnixStream::connect(pulseaudio::socket_path_from_env()?).ok()?;
        let ours = stream.try_clone().ok()?;
        let notify = notify.clone();
        let work = move || {
            let _ = follow(stream, wanted, &notify);
        };
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(work)
            .ok()?;
        Some(Self(ours))
    }
}

impl Line {
    /// One whole message, and the number of its kind.
    fn message(&mut self) -> Result<(u32, Vec<u8>), Failure> {
        let mut message = vec![0; protocol::DESCRIPTOR_SIZE];
        self.stream.read_exact(&mut message)?;
        let length = u32::from_be_bytes([message[0], message[1], message[2], message[3]]) as usize;
        if !(5..4 * 1024 * 1024).contains(&length) {
            return Err("a message of an impossible length".into());
        }
        message.resize(protocol::DESCRIPTOR_SIZE + length, 0);
        self.stream
            .read_exact(&mut message[protocol::DESCRIPTOR_SIZE..])?;
        // It begins with a letter for the type of what follows.
        let kind = &message[protocol::DESCRIPTOR_SIZE + 1..][..4];
        Ok((u32::from_be_bytes(kind.try_into()?), message))
    }

    fn send(&mut self, command: &Command) -> Result<(), Failure> {
        self.serial += 1;
        protocol::write_command_message(&mut self.stream, self.serial, command, self.version)?;
        Ok(())
    }

    /// The answer to what was sent last. News can come before it.
    fn answer(&mut self) -> Result<Cursor<Vec<u8>>, Failure> {
        loop {
            let (kind, message) = self.message()?;
            if kind != NEWS {
                return Ok(Cursor::new(message));
            }
            self.news = true;
        }
    }

    fn ask<T: protocol::CommandReply>(&mut self, command: &Command) -> Result<T, Failure> {
        self.send(command)?;
        let version = self.version;
        Ok(protocol::read_reply_message::<T>(&mut self.answer()?, version)?.1)
    }

    /// Volume in percent and whether it is muted, of whatever plays the sound now.
    fn volume(&mut self) -> Result<(u8, bool), Failure> {
        let server: protocol::ServerInfo = self.ask(&Command::GetServerInfo)?;
        let name = server.default_sink_name;
        let sink: protocol::SinkInfo =
            self.ask(&Command::GetSinkInfo(protocol::GetSinkInfo { index: None, name }))?;
        let all = sink.cvolume.channels();
        let loudest = all.iter().map(|v| v.as_u32()).max().unwrap_or(0) as f32;
        // 0x10000 is full volume, and it can go beyond.
        let percent = (loudest / 65536.0 * 100.0).round().min(150.0);
        Ok((percent as u8, sink.muted))
    }

    /// The program that records, if any does.
    fn microphone(&mut self) -> Result<Option<String>, Failure> {
        let all: protocol::SourceOutputInfoList = self.ask(&Command::GetSourceOutputInfoList)?;
        for info in all {
            let meter = info.resample_method.as_deref() == Some(c"peaks");
            if info.corked || meter {
                continue;
            }
            let index = Some(info.source_index);
            let source = Command::GetSourceInfo(protocol::GetSourceInfo { index, name: None });
            let source = self.ask::<protocol::SourceInfo>(&source);
            // What records the computer's own sound does not listen to anybody.
            if source.is_ok_and(|s| s.monitor_of_sink_index.is_some() || s.monitor_of_sink_name.is_some()) {
                continue;
            }
            let text = |v: Option<&[u8]>| {
                let v = v.map(|v| CStr::from_bytes_until_nul(v).map_or(v, CStr::to_bytes));
                v.map(|v| String::from_utf8_lossy(v).into_owned())
                    .filter(|v| !v.is_empty())
            };
            let name = text(info.props.get(protocol::Prop::ApplicationName));
            let name = name.or_else(|| text(info.props.get(protocol::Prop::ApplicationProcessBinary)));
            return Ok(Some(name.unwrap_or("An app".into())));
        }
        Ok(None)
    }
}

fn follow(stream: UnixStream, wanted: Wanted, notify: &Notify) -> Result<(), Failure> {
    let mut line = Line {
        stream,
        version: protocol::MAX_VERSION,
        serial: 0,
        news: false,
    };
    let cookie = pulseaudio::cookie_path_from_env().and_then(|p| std::fs::read(p).ok());
    let auth: protocol::AuthReply = line.ask(&Command::Auth(protocol::AuthParams {
        version: protocol::MAX_VERSION,
        supports_shm: false,
        supports_memfd: false,
        cookie: cookie.unwrap_or_default(),
    }))?;
    line.version = protocol::MAX_VERSION.min(auth.version);
    let mut props = protocol::Props::new();
    props.set(protocol::Prop::ApplicationName, CString::new("Jazeera Notch")?);
    let _: protocol::SetClientNameReply = line.ask(&Command::SetClientName(props))?;
    let mut mask = Mask::empty();
    if wanted.volume {
        mask |= Mask::SINK | Mask::SERVER;
    }
    if wanted.microphone {
        mask |= Mask::SOURCE_OUTPUT;
    }

    line.send(&Command::Subscribe(mask))?;
    line.answer()?;
    let (mut volume, mut recording) = (None, None);
    loop {
        line.news = false;
        // While a program starts or the output changes, a question can fail.
        if wanted.volume
            && let Ok(now) = line.volume()
            && volume != Some(now)
        {
            // How loud it was from the start is no news.
            notify.send(Event::Volume(now.0, now.1, volume.is_none()));
            volume = Some(now);
        }
        if wanted.microphone
            && let Ok(now) = line.microphone()
            && recording.as_ref() != Some(&now)
        {
            notify.send(Event::Microphone(now.clone()));
            recording = Some(now);
        }
        while !line.news {
            line.news = line.message()?.0 == NEWS;
        }
        // Changes come in bursts.
        std::thread::sleep(Duration::from_millis(30));
    }
}
