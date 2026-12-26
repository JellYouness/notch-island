//! Whether any program uses a camera. The system does not say which one.

use crate::event::{UiEvent, send};
use crate::sound::Address;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};

type Object = u32;
type Listener = unsafe extern "C" fn(Object, u32, *const Address, *mut c_void) -> i32;
type GetSize = unsafe extern "C" fn(Object, *const Address, u32, *const c_void, *mut u32) -> i32;
type GetData =
    unsafe extern "C" fn(Object, *const Address, u32, *const c_void, u32, *mut u32, *mut c_void) -> i32;
type Listen = unsafe extern "C" fn(Object, *const Address, Listener, *mut c_void) -> i32;

const LIBRARY: &CStr = c"/System/Library/Frameworks/CoreMediaIO.framework/CoreMediaIO";
const SYSTEM: Object = 1;
const DEVICES: Address = Address::new(b"dev#", b"glob");
const RUNNING: Address = Address::new(b"gone", b"glob");

/// The library is loaded only while somebody wants to know.
struct Library {
    size: GetSize,
    data: GetData,
    add: Listen,
    remove: Listen,
}

impl Library {
    fn load() -> Option<Self> {
        // SAFETY: the functions have had these types since macOS 10.7.
        unsafe {
            let library = libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_LAZY as c_int);
            let find = |name: &CStr| {
                let found = libc::dlsym(library, name.as_ptr().cast::<c_char>());
                (!library.is_null() && !found.is_null()).then_some(found)
            };
            Some(Self {
                size: std::mem::transmute::<*mut c_void, GetSize>(find(c"CMIOObjectGetPropertyDataSize")?),
                data: std::mem::transmute::<*mut c_void, GetData>(find(c"CMIOObjectGetPropertyData")?),
                add: std::mem::transmute::<*mut c_void, Listen>(find(c"CMIOObjectAddPropertyListener")?),
                remove: std::mem::transmute::<*mut c_void, Listen>(find(
                    c"CMIOObjectRemovePropertyListener",
                )?),
            })
        }
    }

    /// A list of numbers, or a single one.
    fn numbers(&self, of: Object, what: &Address) -> Vec<u32> {
        let mut size = 0;
        // SAFETY: the list has room for as many bytes as the second call is told.
        unsafe {
            if (self.size)(of, what, 0, null(), &mut size) != 0 || size == 0 {
                return Vec::new();
            }
            let mut all = vec![0u32; size as usize / 4];
            let status = (self.data)(of, what, 0, null(), size, &mut size, all.as_mut_ptr().cast());
            all.truncate(if status == 0 { size as usize / 4 } else { 0 });
            all
        }
    }
}

unsafe extern "C" fn changed(_: Object, _: u32, _: *const Address, _: *mut c_void) -> i32 {
    send(UiEvent::Sound);
    0
}

/// Tells the island about changes for as long as it lives.
pub struct Watch {
    library: Library,
    cameras: Vec<Object>,
}

impl Watch {
    pub fn new() -> Option<Self> {
        let library = Library::load()?;
        // SAFETY: the callback needs no context.
        unsafe { (library.add)(SYSTEM, &DEVICES, changed, null_mut()) };
        let mut watch = Self {
            library,
            cameras: Vec::new(),
        };
        watch.in_use();
        Some(watch)
    }

    pub fn in_use(&mut self) -> bool {
        let cameras = self.library.numbers(SYSTEM, &DEVICES);
        if cameras != self.cameras {
            self.listen(false);
            self.cameras = cameras;
            self.listen(true);
        }
        let runs = |c: &Object| {
            self.library
                .numbers(*c, &RUNNING)
                .first()
                .is_some_and(|v| *v != 0)
        };
        self.cameras.iter().any(runs)
    }

    fn listen(&self, on: bool) {
        let change = if on { self.library.add } else { self.library.remove };
        for camera in &self.cameras {
            // SAFETY: a camera that is gone makes this fail, nothing more.
            unsafe { change(*camera, &RUNNING, changed, null_mut()) };
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.listen(false);
        // SAFETY: undoes what `new` did.
        unsafe { (self.library.remove)(SYSTEM, &DEVICES, changed, null_mut()) };
    }
}
