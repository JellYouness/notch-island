//! Keys that work in every app, for as long as we hold them. They need no permission.

use std::ffi::c_void;
use std::ptr::null_mut;

type Status = i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct Id {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct Kind {
    class: u32,
    kind: u32,
}

type Handler = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> Status;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        count: usize,
        kinds: *const Kind,
        data: *mut c_void,
        out: *mut *mut c_void,
    ) -> Status;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: Id,
        target: *mut c_void,
        options: u32,
        out: *mut *mut c_void,
    ) -> Status;
    fn UnregisterEventHotKey(key: *mut c_void) -> Status;
    fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        kind: u32,
        out_kind: *mut u32,
        size: usize,
        out_size: *mut usize,
        out: *mut c_void,
    ) -> Status;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *mut c_void;
    fn TISGetInputSourceProperty(source: *mut c_void, key: *const c_void) -> *const c_void;
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn UCKeyTranslate(
        layout: *const c_void,
        code: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead: *mut u32,
        room: usize,
        length: *mut usize,
        out: *mut u16,
    ) -> Status;
    fn LMGetKbdType() -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(object: *const c_void);
}

const OURS: u32 = u32::from_be_bytes(*b"JzNt");
const OPTION: u32 = 1 << 11;
const CONTROL: u32 = 1 << 12;
/// The keys 1 to 5 of the row above the letters, whatever they write without shift.
const DIGITS: [u32; 5] = [18, 19, 20, 21, 23];
const RETURN: u32 = 36;

/// A key we hold. It is given back when this goes.
pub struct Held(*mut c_void);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: made by `hold`, and given back once.
        unsafe { UnregisterEventHotKey(self.0) };
    }
}

unsafe extern "C" fn pressed(_: *mut c_void, event: *mut c_void, _: *mut c_void) -> Status {
    let mut id = Id { signature: 0, id: 0 };
    // SAFETY: the event is alive for the length of the call, and `id` has the size given.
    let status = unsafe {
        GetEventParameter(
            event,
            u32::from_be_bytes(*b"----"),
            u32::from_be_bytes(*b"hkid"),
            null_mut(),
            size_of::<Id>(),
            null_mut(),
            (&raw mut id).cast(),
        )
    };
    if status == 0 && id.signature == OURS {
        crate::island::key_pressed(id.id as usize);
    }
    0
}

/// Once, before the first key is held.
pub fn start() {
    let kind = Kind {
        class: u32::from_be_bytes(*b"keyb"),
        kind: 5,
    };
    // SAFETY: the handler lives as long as the program.
    unsafe {
        InstallEventHandler(
            GetApplicationEventTarget(),
            pressed,
            1,
            &kind,
            null_mut(),
            null_mut(),
        )
    };
}

/// The key that writes this letter on the keyboard in use, which on a French one is not
/// where it is on an American one.
fn letter(wanted: u8) -> Option<u32> {
    // SAFETY: the layout belongs to its source, which is released after the last use.
    unsafe {
        let source = TISCopyCurrentKeyboardLayoutInputSource();
        if source.is_null() {
            return None;
        }
        let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
        let writes = |code: u32| {
            let (mut dead, mut length, mut out) = (0, 0, [0u16; 4]);
            let layout = CFDataGetBytePtr(data).cast();
            // 3: what the key says on it. 1: without waiting for a second key.
            let kind = LMGetKbdType() as u32;
            UCKeyTranslate(
                layout,
                code as u16,
                3,
                0,
                kind,
                1,
                &mut dead,
                4,
                &mut length,
                out.as_mut_ptr(),
            );
            length == 1 && out[0] == wanted.to_ascii_lowercase() as u16
        };
        let found = (!data.is_null()).then(|| (0..51).find(|c| writes(*c))).flatten();
        CFRelease(source);
        found
    }
}

/// Holds a key together with control and option. `code` is that of `state::KEYS`. Fails
/// if another program has it.
pub fn hold(id: usize, code: u16) -> Option<Held> {
    let code = match code as u8 {
        13 => RETURN,
        digit @ b'1'..=b'5' => DIGITS[(digit - b'1') as usize],
        // A keyboard for another script has no such letter, but still the place for it.
        wanted => letter(wanted).or(match wanted {
            b'Y' => Some(16),
            b'N' => Some(45),
            b'A' => Some(0),
            _ => None,
        })?,
    };
    let id = Id {
        signature: OURS,
        id: id as u32,
    };
    let mut key = null_mut();
    // SAFETY: fills in a local.
    let status = unsafe {
        RegisterEventHotKey(
            code,
            CONTROL | OPTION,
            id,
            GetApplicationEventTarget(),
            0,
            &mut key,
        )
    };
    (status == 0).then_some(Held(key))
}
