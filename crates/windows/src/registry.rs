//! The few things the island reads and writes in the registry.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PWSTR, Result};

/// A key of this account that is open, and closes by itself.
pub struct Key(pub HKEY);

impl Key {
    pub fn open(parent: HKEY, path: &str, access: REG_SAM_FLAGS) -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: the string outlives the call, which fills in a local.
        let result = unsafe { RegOpenKeyExW(parent, &HSTRING::from(path), None, access, &mut key) };
        (result == ERROR_SUCCESS).then_some(Self(key))
    }

    /// The first bytes of a value.
    pub fn read<const N: usize>(&self, name: &str) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        let mut size = N as u32;
        let out = Some(bytes.as_mut_ptr());
        // SAFETY: the buffer has the given size.
        let result =
            unsafe { RegQueryValueExW(self.0, &HSTRING::from(name), None, None, out, Some(&mut size)) };
        (result == ERROR_SUCCESS && size as usize == N).then_some(bytes)
    }

    pub fn has(&self, name: &str) -> bool {
        // SAFETY: asks only whether it is there.
        unsafe { RegQueryValueExW(self.0, &HSTRING::from(name), None, None, None, None) == ERROR_SUCCESS }
    }

    pub fn write(&self, name: &str, text: &str) -> Result<()> {
        let bytes: Vec<u8> = text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        // SAFETY: the bytes outlive the call.
        unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, REG_SZ, Some(&bytes)).ok() }
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        // SAFETY: plain call.
        unsafe { RegDeleteValueW(self.0, &HSTRING::from(name)).ok() }
    }

    /// The names of the keys inside.
    pub fn names(&self) -> impl Iterator<Item = String> {
        (0..).map_while(|i| {
            // The longest name a key can have.
            let mut name = [0; 256];
            let mut length = name.len() as u32;
            let out = Some(PWSTR(name.as_mut_ptr()));
            // SAFETY: the buffer has the given length.
            let result = unsafe { RegEnumKeyExW(self.0, i, out, &mut length, None, None, None, None) };
            (result == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..length as usize]))
        })
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: we opened it.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}
