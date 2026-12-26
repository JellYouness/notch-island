//! A small D-Bus client. Every call is answered later through `read`, so a program
//! that hangs never holds up the island.
//! Reference: https://dbus.freedesktop.org/doc/dbus-specification.html

use std::collections::VecDeque;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::time::Duration;

/// The specification's limit is larger, but nothing the island listens to comes close.
const MAX_MESSAGE: usize = 32 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    /// Any whole number. Written as the type that the signature asks for.
    Int(i64),
    /// The same for the largest numbers without a sign.
    Uint(u64),
    Double(f64),
    Str(String),
    /// An array of bytes, which can be a whole picture.
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Struct(Vec<Value>),
    Dict(Vec<(Value, Value)>),
    /// A value with its signature.
    Variant(String, Box<Value>),
}

impl Value {
    pub fn str(text: &str) -> Self {
        Value::Str(text.into())
    }

    pub fn variant(signature: &str, value: Value) -> Self {
        Value::Variant(signature.into(), Box::new(value))
    }

    /// What is inside, without any variants around it.
    pub fn inner(&self) -> &Value {
        match self {
            Value::Variant(_, v) => v.inner(),
            other => other,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self.inner() {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn int(&self) -> Option<i64> {
        match self.inner() {
            Value::Int(v) => Some(*v),
            Value::Uint(v) => i64::try_from(*v).ok(),
            Value::Byte(v) => Some((*v).into()),
            Value::Double(v) => Some(*v as i64),
            _ => None,
        }
    }

    pub fn bool(&self) -> Option<bool> {
        match self.inner() {
            Value::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Value] {
        match self.inner() {
            Value::List(v) | Value::Struct(v) => v,
            _ => &[],
        }
    }

    pub fn entries(&self) -> &[(Value, Value)] {
        match self.inner() {
            Value::Dict(v) => v,
            _ => &[],
        }
    }

    /// The value under a name.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let entry = self.entries().iter().find(|e| e.0.text() == Some(key));
        entry.map(|e| e.1.inner())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Call,
    Answer,
    Failure,
    Signal,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub kind: Kind,
    pub serial: u32,
    /// The call this answers.
    pub answers: u32,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub sender: String,
    pub body: Vec<Value>,
}

impl Message {
    pub fn is(&self, interface: &str, member: &str) -> bool {
        self.interface == interface && self.member == member
    }

    pub fn arg(&self, i: usize) -> Option<&Value> {
        self.body.get(i)
    }

    pub fn text(&self, i: usize) -> &str {
        self.arg(i).and_then(Value::text).unwrap_or_default()
    }
}

pub struct Bus {
    stream: UnixStream,
    input: Vec<u8>,
    output: VecDeque<u8>,
    serial: u32,
    /// Our own name on the bus, once it is known.
    pub name: String,
}

impl Bus {
    pub fn session() -> Result<Self> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().or_else(|| {
            let folder = std::env::var("XDG_RUNTIME_DIR").ok()?;
            Some(format!("unix:path={folder}/bus"))
        });
        Self::connect(&address.unwrap_or_default())
    }

    pub fn system() -> Result<Self> {
        let address = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").ok();
        Self::connect(&address.unwrap_or("unix:path=/run/dbus/system_bus_socket".into()))
    }

    fn connect(addresses: &str) -> Result<Self> {
        let mut stream = None;
        for (key, value) in addresses.split(';').filter_map(socket) {
            let address = match key {
                "path" => SocketAddr::from_pathname(value),
                _ => SocketAddr::from_abstract_name(value),
            };
            stream = address.and_then(|a| UnixStream::connect_addr(&a)).ok();
            if stream.is_some() {
                break;
            }
        }
        let mut stream = stream.ok_or(Error::from(ErrorKind::NotFound))?;
        stream.set_read_timeout(Some(PATIENCE))?;
        let user = rustix::process::getuid().as_raw().to_string();
        let user: String = user.bytes().map(|b| format!("{b:02x}")).collect();
        stream.write_all(format!("\0AUTH EXTERNAL {user}\r\n").as_bytes())?;
        let mut line = Vec::new();
        let mut byte = [0];
        while !line.ends_with(b"\r\n") {
            stream.read_exact(&mut byte)?;
            line.push(byte[0]);
            if line.len() > 512 {
                return Err(ErrorKind::InvalidData.into());
            }
        }
        if !line.starts_with(b"OK ") {
            return Err(ErrorKind::PermissionDenied.into());
        }
        stream.write_all(b"BEGIN\r\n")?;
        stream.set_nonblocking(true)?;
        let mut bus = Self {
            stream,
            input: Vec::new(),
            output: VecDeque::new(),
            serial: 0,
            name: String::new(),
        };
        // The first message has to be this one. Its answer has the number 1.
        bus.daemon("Hello", "", &[]);
        Ok(bus)
    }

    /// Calls the bus itself.
    pub fn daemon(&mut self, member: &str, signature: &str, args: &[Value]) -> u32 {
        const NAME: &str = "org.freedesktop.DBus";
        self.call(NAME, "/org/freedesktop/DBus", NAME, member, signature, args)
    }

    /// Asks for signals.
    pub fn listen(&mut self, rule: &str) {
        self.daemon("AddMatch", "s", &[Value::str(rule)]);
    }

    /// Calls another program and returns the number that its answer will have.
    pub fn call(
        &mut self,
        to: &str,
        path: &str,
        interface: &str,
        member: &str,
        signature: &str,
        args: &[Value],
    ) -> u32 {
        self.serial += 1;
        let message = encode(self.serial, to, path, interface, member, signature, args);
        self.output.extend(message);
        self.flush();
        self.serial
    }

    /// Asks for all properties of an interface.
    pub fn properties(&mut self, to: &str, path: &str, interface: &str) -> u32 {
        let args = [Value::str(interface)];
        self.call(to, path, "org.freedesktop.DBus.Properties", "GetAll", "s", &args)
    }

    /// Whether something could not be sent yet.
    pub fn waiting(&self) -> bool {
        !self.output.is_empty()
    }

    pub fn flush(&mut self) {
        while !self.output.is_empty() {
            match self.stream.write(self.output.as_slices().0) {
                // A connection that is gone shows when reading.
                Ok(0) | Err(_) => return,
                Ok(n) => drop(self.output.drain(..n)),
            }
        }
        self.output = VecDeque::new();
    }

    /// Everything that has arrived. An error means that the connection is gone.
    pub fn read(&mut self) -> Result<Vec<Message>> {
        self.flush();
        let mut chunk = [0; 8192];
        let mut out = Vec::new();
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(ErrorKind::ConnectionAborted.into()),
                Ok(n) => self.input.extend(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let mut start = 0;
        while let Some(length) = length(&self.input[start..])? {
            if self.input.len() - start < length {
                break;
            }
            // One that makes no sense is left out. The next begins where it ends.
            if let Some(message) = decode(&self.input[start..start + length]) {
                if message.answers == 1 && message.kind == Kind::Answer {
                    self.name = message.text(0).into();
                }
                out.push(message);
            }
            start += length;
        }
        self.input.drain(..start);
        if self.input.is_empty() {
            self.input = Vec::new();
        }
        Ok(out)
    }

    /// Waits for the answer to a call. Only for the short-lived child processes.
    pub fn wait(&mut self, serial: u32) -> Option<Message> {
        let end = std::time::Instant::now() + PATIENCE;
        while std::time::Instant::now() < end {
            let mut all = self.read().ok()?.into_iter();
            if let Some(answer) = all.find(|m| m.answers == serial) {
                return Some(answer).filter(|m| m.kind == Kind::Answer);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

impl AsFd for Bus {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

/// The kind of socket that an address names, and where it is.
fn socket(address: &str) -> Option<(&str, &str)> {
    let parts = address.strip_prefix("unix:")?.split(',');
    let mut parts = parts.filter_map(|p| p.split_once('='));
    parts.find(|(key, _)| matches!(*key, "path" | "abstract"))
}

// Writing. Numbers are always little endian, whatever the computer uses.

fn align(out: &mut Vec<u8>, to: usize) {
    out.resize(out.len().next_multiple_of(to), 0);
}

fn alignment(kind: u8) -> usize {
    match kind {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

/// The first complete type of a signature, and the rest.
fn split(signature: &str) -> Option<(&str, &str)> {
    fn end(s: &[u8], depth: usize) -> Option<usize> {
        if depth > 32 {
            return None;
        }
        let close = match s.first()? {
            b'a' => return Some(1 + end(&s[1..], depth + 1)?),
            b'(' => b')',
            b'{' => b'}',
            _ => return Some(1),
        };
        let mut at = 1;
        while *s.get(at)? != close {
            at += end(&s[at..], depth + 1)?;
        }
        Some(at + 1)
    }
    signature.split_at_checked(end(signature.as_bytes(), 0)?)
}

fn write_text(out: &mut Vec<u8>, text: &str) {
    align(out, 4);
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
    out.push(0);
}

fn write_signature(out: &mut Vec<u8>, signature: &str) {
    out.push(signature.len() as u8);
    out.extend(signature.as_bytes());
    out.push(0);
}

fn write(out: &mut Vec<u8>, signature: &str, value: &Value) {
    let kind = signature.as_bytes()[0];
    align(out, alignment(kind));
    let number = match value {
        Value::Uint(v) => *v,
        Value::Byte(v) => (*v).into(),
        Value::Bool(v) => (*v).into(),
        Value::Int(v) => *v as u64,
        _ => 0,
    };
    match (kind, value) {
        (b'y', _) => out.push(number as u8),
        (b'n' | b'q', _) => out.extend((number as u16).to_le_bytes()),
        (b'b' | b'i' | b'u', _) => out.extend((number as u32).to_le_bytes()),
        (b'x' | b't', _) => out.extend(number.to_le_bytes()),
        (b'd', Value::Double(v)) => out.extend(v.to_le_bytes()),
        (b's' | b'o', Value::Str(s)) => write_text(out, s),
        (b'g', Value::Str(s)) => write_signature(out, s),
        (b'v', Value::Variant(inner, v)) => {
            write_signature(out, inner);
            write(out, inner, v);
        }
        (b'(', Value::Struct(all)) => {
            let mut rest = &signature[1..signature.len() - 1];
            for v in all {
                let Some((one, others)) = split(rest) else { break };
                write(out, one, v);
                rest = others;
            }
        }
        (b'a', _) => {
            let of = &signature[1..];
            let length_at = out.len();
            out.extend([0; 4]);
            align(out, alignment(of.as_bytes()[0]));
            let start = out.len();
            match value {
                Value::Bytes(bytes) => out.extend(bytes),
                Value::List(all) => all.iter().for_each(|v| write(out, of, v)),
                Value::Dict(all) => {
                    let types = split(&of[1..of.len() - 1]);
                    for ((key, value), (k, v)) in all.iter().zip(std::iter::repeat(types).flatten()) {
                        align(out, 8);
                        write(out, k, key);
                        write(out, v, value);
                    }
                }
                _ => {}
            }
            let length = (out.len() - start) as u32;
            out[length_at..length_at + 4].copy_from_slice(&length.to_le_bytes());
        }
        _ => debug_assert!(false, "{value:?} does not fit {signature}"),
    }
}

fn encode(
    serial: u32,
    to: &str,
    path: &str,
    interface: &str,
    member: &str,
    signature: &str,
    args: &[Value],
) -> Vec<u8> {
    let mut body = Vec::new();
    let mut rest = signature;
    for value in args {
        let Some((one, others)) = split(rest) else { break };
        write(&mut body, one, value);
        rest = others;
    }
    // Little endian, a call, no flags, version 1.
    let mut out = vec![b'l', 1, 0, 1];
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(serial.to_le_bytes());
    let field = |code, kind: &str, text: &str| {
        Value::Struct(vec![Value::Byte(code), Value::variant(kind, Value::str(text))])
    };
    let mut fields = vec![
        field(1, "o", path),
        field(2, "s", interface),
        field(3, "s", member),
        field(6, "s", to),
    ];
    if !signature.is_empty() {
        fields.push(field(8, "g", signature));
    }
    write(&mut out, "a(yv)", &Value::List(fields));
    align(&mut out, 8);
    out.extend(body);
    out
}

// Reading.

/// The length of the message that begins here, or nothing if that is not known yet.
fn length(bytes: &[u8]) -> Result<Option<usize>> {
    if bytes.len() < 16 {
        return Ok(None);
    }
    let mut r = Reader {
        bytes,
        at: 4,
        big: bytes[0] == b'B',
    };
    let body = r.u32().unwrap_or(0) as usize;
    r.at = 12;
    let fields = r.u32().unwrap_or(0) as usize;
    let length = (16 + fields).next_multiple_of(8) + body;
    if length > MAX_MESSAGE {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(Some(length))
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    big: bool,
}

impl Reader<'_> {
    fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.align(N);
        let bytes = self.bytes.get(self.at..self.at + N)?;
        self.at += N;
        let mut out: [u8; N] = bytes.try_into().ok()?;
        if self.big {
            out.reverse();
        }
        Some(out)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn text(&mut self, length: usize) -> Option<String> {
        let end = self.at.checked_add(length)?;
        let text = String::from_utf8_lossy(self.bytes.get(self.at..end)?).into_owned();
        self.at = end + 1;
        Some(text)
    }

    fn value(&mut self, signature: &str, depth: usize) -> Option<Value> {
        if depth > 32 {
            return None;
        }
        let kind = *signature.as_bytes().first()?;
        self.align(alignment(kind));
        Some(match kind {
            b'y' => Value::Byte(self.take::<1>()?[0]),
            b'b' => Value::Bool(self.u32()? != 0),
            b'n' => Value::Int(i16::from_le_bytes(self.take()?).into()),
            b'q' => Value::Int(u16::from_le_bytes(self.take()?).into()),
            b'i' => Value::Int(i32::from_le_bytes(self.take()?).into()),
            b'u' | b'h' => Value::Int(self.u32()?.into()),
            b'x' => Value::Int(i64::from_le_bytes(self.take()?)),
            b't' => Value::Uint(u64::from_le_bytes(self.take()?)),
            b'd' => Value::Double(f64::from_le_bytes(self.take()?)),
            b's' | b'o' => {
                let length = self.u32()? as usize;
                Value::Str(self.text(length)?)
            }
            b'g' => {
                let length = self.take::<1>()?[0] as usize;
                Value::Str(self.text(length)?)
            }
            b'v' => {
                let length = self.take::<1>()?[0] as usize;
                let inner = self.text(length)?;
                let value = self.value(&inner, depth + 1)?;
                Value::Variant(inner, Box::new(value))
            }
            b'(' => {
                let mut rest = &signature[1..signature.len() - 1];
                let mut all = Vec::new();
                while let Some((one, others)) = split(rest) {
                    all.push(self.value(one, depth + 1)?);
                    rest = others;
                }
                Value::Struct(all)
            }
            b'a' => {
                let of = split(&signature[1..])?.0;
                let length = self.u32()? as usize;
                self.align(alignment(of.as_bytes()[0]));
                let end = self.at.checked_add(length).filter(|e| *e <= self.bytes.len())?;
                if of == "y" {
                    let bytes = self.bytes[self.at..end].to_vec();
                    self.at = end;
                    return Some(Value::Bytes(bytes));
                }
                if of.starts_with('{') {
                    let (k, v) = split(&of[1..of.len() - 1])?;
                    let mut all = Vec::new();
                    while self.at < end {
                        self.align(8);
                        all.push((self.value(k, depth + 1)?, self.value(v, depth + 1)?));
                    }
                    return Some(Value::Dict(all));
                }
                let mut all = Vec::new();
                while self.at < end {
                    all.push(self.value(of, depth + 1)?);
                }
                Value::List(all)
            }
            _ => return None,
        })
    }
}

fn decode(bytes: &[u8]) -> Option<Message> {
    let mut r = Reader {
        bytes,
        at: 8,
        big: bytes[0] == b'B',
    };
    let mut m = Message {
        kind: match bytes[1] {
            1 => Kind::Call,
            2 => Kind::Answer,
            3 => Kind::Failure,
            4 => Kind::Signal,
            _ => return None,
        },
        serial: r.u32()?,
        ..Default::default()
    };
    let mut signature = String::new();
    for field in r.value("a(yv)", 0)?.list() {
        let [Value::Byte(code), value] = field.list() else {
            return None;
        };
        let text = value.text().unwrap_or_default().to_string();
        match code {
            1 => m.path = text,
            2 => m.interface = text,
            3 => m.member = text,
            5 => m.answers = value.int()? as u32,
            7 => m.sender = text,
            8 => signature = text,
            _ => {}
        }
    }
    r.align(8);
    // Numbers in the body are aligned from its beginning, which is a multiple of 8.
    let mut rest = signature.as_str();
    while let Some((one, others)) = split(rest) {
        m.body.push(r.value(one, 0)?);
        rest = others;
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_survives_the_wire() {
        let args = [
            Value::str("Grüße"),
            Value::Int(-7),
            Value::Bool(true),
            Value::Dict(vec![
                (Value::str("a"), Value::variant("t", Value::Uint(u64::MAX))),
                (
                    Value::str("picture"),
                    Value::variant(
                        "(iay)",
                        Value::Struct(vec![Value::Int(3), Value::Bytes(vec![1, 2, 3])]),
                    ),
                ),
            ]),
            Value::List(vec![Value::str("x"), Value::str("")]),
            Value::Double(1.5),
        ];
        let bytes = encode(9, "a.b", "/c", "d.e", "F", "siba{sv}asd", &args);
        assert_eq!(length(&bytes).unwrap(), Some(bytes.len()));
        assert_eq!(length(&bytes[..10]).unwrap(), None);
        let m = decode(&bytes).unwrap();
        assert_eq!((m.kind, m.serial, m.path.as_str()), (Kind::Call, 9, "/c"));
        assert!(m.is("d.e", "F"));
        assert_eq!(m.body, args);
        let dict = m.arg(3).unwrap();
        assert_eq!(dict.get("picture").unwrap().list()[0].int(), Some(3));
        assert_eq!(dict.get("nothing"), None);
    }

    #[test]
    fn damaged_messages_are_refused() {
        let args = [Value::List(vec![Value::str("x"); 4])];
        let bytes = encode(1, "a.b", "/c", "d.e", "F", "as", &args);
        for end in 16..bytes.len() {
            let _ = decode(&bytes[..end]);
        }
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] = 0xff;
            let _ = decode(&bad);
        }
        assert_eq!(split("a{s"), None);
        assert_eq!(split("(ii)s"), Some(("(ii)", "s")));
        assert_eq!(split(""), None);
    }

    #[test]
    fn addresses_name_a_socket() {
        assert_eq!(socket("unix:path=/run/bus,guid=1"), Some(("path", "/run/bus")));
        assert_eq!(socket("unix:abstract=/tmp/x"), Some(("abstract", "/tmp/x")));
        assert_eq!(socket("tcp:host=x"), None);
    }
}
