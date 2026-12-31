//! The volume of whatever plays the sound right now.

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications, eMultimedia, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{GUID, Result};

#[derive(Clone, Copy)]
pub enum Turn {
    Mute,
    Down,
    Up,
}

/// Does what the volume key does in Windows. Returns the volume in percent, and
/// whether it is muted.
pub fn turn(turn: Turn) -> Result<(u8, bool)> {
    let who = GUID::zeroed();
    // SAFETY: COM calls on the window's own thread, which has COM.
    unsafe {
        // Asked anew each time, because headphones come and go.
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        // Windows moves in steps of two percent.
        let step = match turn {
            Turn::Mute => {
                volume.SetMute(!volume.GetMute()?.as_bool(), &who)?;
                0.0
            }
            Turn::Down => -1.0,
            Turn::Up => {
                volume.SetMute(false, &who)?;
                1.0
            }
        };
        let mut level = volume.GetMasterVolumeLevelScalar()?;
        if step != 0.0 {
            level = (((level * 50.0).round() + step) / 50.0).clamp(0.0, 1.0);
            volume.SetMasterVolumeLevelScalar(level, &who)?;
        }
        Ok(((level * 100.0).round() as u8, volume.GetMute()?.as_bool()))
    }
}

/// The microphone that calls use.
fn microphone() -> Result<IAudioEndpointVolume> {
    // SAFETY: COM calls on the window's own thread, which has COM.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eCapture, eCommunications)?;
        device.Activate(CLSCTX_ALL, None)
    }
}

/// Whether Windows lets nothing through from the microphone.
pub fn is_silenced() -> Result<bool> {
    // SAFETY: plain COM call.
    unsafe { Ok(microphone()?.GetMute()?.as_bool()) }
}

/// Silences the microphone for every program, or no longer.
pub fn silence(on: bool) -> Result<()> {
    let who = GUID::zeroed();
    // SAFETY: the GUID outlives the call.
    unsafe { microphone()?.SetMute(on, &who) }
}
