//! What the system knows about sound: how loud it is, whether any is playing, who
//! listens to the microphone, and which headphones are connected. The system calls us
//! when something changes, so nothing here runs while nothing happens.

use crate::event::{UiEvent, send};
use objc2_core_audio::*;
use objc2_core_foundation::{CFRetained, CFString};
use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;

const fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

/// How the system names a property, for sound and for cameras alike.
#[repr(C)]
pub struct Address {
    what: u32,
    scope: u32,
    element: u32,
}

impl Address {
    pub const fn new(what: &[u8; 4], scope: &[u8; 4]) -> Self {
        Self {
            what: code(what),
            scope: code(scope),
            element: 0,
        }
    }
}

const DEFAULT_OUTPUT: u32 = code(b"dOut");
const DEVICES: u32 = code(b"dev#");
const PROCESSES: u32 = code(b"prs#");
const RUNNING: u32 = code(b"gone");
/// The volume that the keys change, on every kind of device.
const VOLUME: u32 = code(b"vmvc");
const MUTE: u32 = code(b"mute");
const STREAMS: u32 = code(b"stm#");
const TRANSPORT: u32 = code(b"tran");
const NAME: u32 = code(b"lnam");
/// Of a process: whether it listens, and which one it is.
const LISTENS: u32 = code(b"piri");
const PROCESS: u32 = code(b"ppid");

const ANY: u32 = code(b"glob");
const OUTPUT: u32 = code(b"outp");
const INPUT: u32 = code(b"inpt");

fn address(what: u32, scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: what,
        mScope: scope,
        mElement: 0,
    }
}

/// One value of a type that is valid for every pattern of bits.
fn get<T: Copy + Default>(of: AudioObjectID, what: u32, scope: u32) -> Option<T> {
    let (mut address, mut size, mut out) = (address(what, scope), size_of::<T>() as u32, T::default());
    // SAFETY: fills in a local of the size that is given.
    let status = unsafe {
        AudioObjectGetPropertyData(
            of,
            NonNull::from(&mut address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut out).cast(),
        )
    };
    (status == 0 && size as usize == size_of::<T>()).then_some(out)
}

fn list(of: AudioObjectID, what: u32, scope: u32) -> Vec<AudioObjectID> {
    let (mut address, mut size) = (address(what, scope), 0);
    let at = NonNull::from(&mut address);
    // SAFETY: the list has room for as many bytes as the second call is told.
    unsafe {
        if AudioObjectGetPropertyDataSize(of, at, 0, null(), NonNull::from(&mut size)) != 0 {
            return Vec::new();
        }
        let mut all = vec![0; size as usize / size_of::<AudioObjectID>()];
        let Some(out) = NonNull::new(all.as_mut_ptr()).filter(|_| !all.is_empty()) else {
            return all;
        };
        let status = AudioObjectGetPropertyData(of, at, 0, null(), NonNull::from(&mut size), out.cast());
        all.truncate(if status == 0 {
            size as usize / size_of::<AudioObjectID>()
        } else {
            0
        });
        all
    }
}

fn name(of: AudioObjectID) -> Option<String> {
    let text: usize = get(of, NAME, ANY)?;
    // SAFETY: the caller of this property owns the text it gets.
    let text = unsafe { CFRetained::from_raw(NonNull::new(text as *mut CFString)?) };
    Some(text.to_string())
}

unsafe extern "C-unwind" fn changed(
    _: AudioObjectID,
    count: u32,
    what: NonNull<AudioObjectPropertyAddress>,
    _: *mut c_void,
) -> i32 {
    // SAFETY: the system passes that many addresses.
    let all = unsafe { std::slice::from_raw_parts(what.as_ptr(), count as usize) };
    let devices = all.iter().any(|a| a.mSelector == DEVICES);
    send(if devices { UiEvent::Outputs } else { UiEvent::Sound });
    0
}

/// Tells the island about changes for as long as it lives.
struct Listener(AudioObjectID, AudioObjectPropertyAddress);

impl Listener {
    fn new(of: AudioObjectID, what: u32, scope: u32) -> Self {
        let mut address = address(what, scope);
        // SAFETY: the callback needs no context. A property that does not exist makes this
        // fail, nothing more.
        unsafe { AudioObjectAddPropertyListener(of, NonNull::from(&mut address), Some(changed), null_mut()) };
        Self(of, address)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe {
            AudioObjectRemovePropertyListener(self.0, NonNull::from(&mut self.1), Some(changed), null_mut())
        };
    }
}

/// What to follow.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Wanted {
    /// Whether anything plays, to know when to ask what.
    pub music: bool,
    pub volume: bool,
    pub microphone: bool,
    pub headphones: bool,
}

pub struct Watch {
    wanted: Wanted,
    /// Those that stay.
    _system: Vec<Listener>,
    output: AudioObjectID,
    _output: Vec<Listener>,
    inputs: Vec<AudioObjectID>,
    _inputs: Vec<Listener>,
}

impl Watch {
    pub fn new(wanted: Wanted) -> Option<Self> {
        if wanted == Default::default() {
            return None;
        }
        let mut system = Vec::new();
        if wanted.music || wanted.volume {
            system.push(Listener::new(SYSTEM, DEFAULT_OUTPUT, ANY));
        }
        if wanted.headphones || wanted.microphone {
            system.push(Listener::new(SYSTEM, DEVICES, ANY));
        }
        if wanted.microphone {
            system.push(Listener::new(SYSTEM, PROCESSES, ANY));
        }
        let mut watch = Self {
            wanted,
            _system: system,
            output: 0,
            _output: Vec::new(),
            inputs: Vec::new(),
            _inputs: Vec::new(),
        };
        watch.settle();
        Some(watch)
    }

    /// Follows the devices there are now. Returns whether the sound comes from another
    /// one than before.
    pub fn settle(&mut self) -> bool {
        if self.wanted.microphone {
            let inputs = list(SYSTEM, DEVICES, ANY);
            let inputs: Vec<_> = inputs
                .into_iter()
                .filter(|d| !list(*d, STREAMS, INPUT).is_empty())
                .collect();
            if inputs != self.inputs {
                self._inputs = inputs.iter().map(|d| Listener::new(*d, RUNNING, ANY)).collect();
                self.inputs = inputs;
            }
        }
        if !self.wanted.music && !self.wanted.volume {
            return false;
        }
        let output = get(SYSTEM, DEFAULT_OUTPUT, ANY).unwrap_or(0);
        let moved = output != self.output;
        if moved {
            self.output = output;
            self._output.clear();
            if self.wanted.music {
                self._output.push(Listener::new(output, RUNNING, ANY));
            }
            if self.wanted.volume {
                self._output.push(Listener::new(output, VOLUME, OUTPUT));
                self._output.push(Listener::new(output, MUTE, OUTPUT));
            }
        }
        moved
    }

    /// Whether any program plays sound.
    pub fn playing(&self) -> bool {
        get::<u32>(self.output, RUNNING, ANY).is_some_and(|v| v != 0)
    }

    /// In percent, and whether it is muted. Some devices have no volume.
    pub fn volume(&self) -> Option<(u8, bool)> {
        let volume: f32 = get(self.output, VOLUME, OUTPUT)?;
        let muted = get::<u32>(self.output, MUTE, OUTPUT).is_some_and(|v| v != 0);
        Some(((volume.clamp(0.0, 1.0) * 100.0).round() as u8, muted))
    }

    /// The process that listens to a microphone, or 0 if it is not known which one does.
    pub fn listener(&self) -> Option<i32> {
        let runs = |d: &AudioObjectID| get::<u32>(*d, RUNNING, ANY).is_some_and(|v| v != 0);
        // Headphones with a microphone run when they only play, so ask the processes too.
        let listens = |p: &AudioObjectID| get::<u32>(*p, LISTENS, ANY).is_some_and(|v| v != 0);
        if !self.inputs.iter().any(runs) {
            return None;
        }
        let who = list(SYSTEM, PROCESSES, ANY).into_iter().find(listens)?;
        Some(get(who, PROCESS, ANY).unwrap_or(0))
    }
}

/// The names of the wireless devices that play sound.
pub fn headphones() -> Vec<String> {
    let wireless = |d: &AudioObjectID| {
        let how: Option<u32> = get(*d, TRANSPORT, ANY);
        how.is_some_and(|t| t == code(b"blue") || t == code(b"blea")) && !list(*d, STREAMS, OUTPUT).is_empty()
    };
    let all = list(SYSTEM, DEVICES, ANY);
    all.into_iter().filter(wireless).filter_map(name).collect()
}
