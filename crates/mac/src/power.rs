//! The battery of this Mac.

use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRunLoop, CFString, CFType, kCFRunLoopDefaultMode,
};
use objc2_io_kit::{
    IOPSCopyPowerSourcesInfo, IOPSCopyPowerSourcesList, IOPSGetPowerSourceDescription,
    IOPSGetProvidingPowerSourceType, IOPSNotificationCreateRunLoopSource,
};
use std::ffi::c_void;

/// The charge in percent and whether it is plugged in, on a Mac with a battery.
pub fn now() -> Option<(u8, bool)> {
    let info = IOPSCopyPowerSourcesInfo()?;
    // SAFETY: the list and the descriptions belong to `info`, which outlives them, and
    // every value is checked for its type.
    unsafe {
        let list = IOPSCopyPowerSourcesList(Some(&info))?;
        let list: &CFArray<CFType> = list.cast_unchecked();
        let plugged = IOPSGetProvidingPowerSourceType(Some(&info))?.to_string() == "AC Power";
        list.iter().find_map(|source| {
            let about = IOPSGetPowerSourceDescription(Some(&info), Some(&source))?;
            let about: &CFDictionary<CFString, CFType> = about.cast_unchecked();
            let get = |key| about.get(&CFString::from_static_str(key));
            let kind = get("Type")?.downcast::<CFString>().ok()?.to_string();
            let there = get("Is Present").and_then(|v| v.downcast::<CFBoolean>().ok());
            if kind != "InternalBattery" || there.is_some_and(|t| !t.as_bool()) {
                return None;
            }
            let number = |key| get(key)?.downcast::<CFNumber>().ok()?.as_i64();
            let (charge, full) = (number("Current Capacity")?, number("Max Capacity")?.max(1));
            Some(((charge * 100 / full).clamp(0, 100) as u8, plugged))
        })
    }
}

unsafe extern "C-unwind" fn changed(_: *mut c_void) {
    crate::island::power_changed();
}

/// Tells the island about every change, on its own thread.
pub fn follow() {
    // SAFETY: the callback needs no context.
    unsafe {
        let source = IOPSNotificationCreateRunLoopSource(Some(changed), std::ptr::null_mut());
        if let (Some(source), Some(main)) = (source, CFRunLoop::main()) {
            main.add_source(Some(&source), kCFRunLoopDefaultMode);
        }
    }
}
