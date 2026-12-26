//! The parts of the island that can be turned off. One that is off does no work
//! and keeps nothing in memory.

use crate::platform::{NOTIFICATIONS, READS_NOTIFICATIONS};

/// A part of the island.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Feature {
    Music,
    Shelf,
    Clipboard,
    Meetings,
    Focus,
    /// The computer's battery and Bluetooth devices.
    Devices,
    Assistants,
    /// Keys that answer an assistant.
    Shortcuts,
    /// Volume and brightness.
    Levels,
    /// Whether something uses the microphone or camera.
    Privacy,
    Notes,
    /// The notifications of other programs.
    Notifications,
}

/// In the order of the settings.
pub const FEATURES: [Feature; 11 + READS_NOTIFICATIONS as usize] = [
    Feature::Music,
    Feature::Notes,
    #[cfg(not(target_os = "macos"))]
    Feature::Notifications,
    Feature::Assistants,
    Feature::Shortcuts,
    Feature::Levels,
    Feature::Privacy,
    Feature::Clipboard,
    Feature::Shelf,
    Feature::Meetings,
    Feature::Focus,
    Feature::Devices,
];

impl Feature {
    /// The name in the settings file, which must stay the same.
    fn name(self) -> &'static str {
        match self {
            Feature::Music => "Music",
            Feature::Shelf => "File shelf",
            Feature::Clipboard => "Clipboard",
            Feature::Meetings => "Meetings",
            Feature::Focus => "Focus timer",
            Feature::Devices => "Batteries",
            Feature::Assistants => "Claude",
            Feature::Shortcuts => "Shortcuts",
            Feature::Levels => "Volume",
            Feature::Privacy => "Mic & camera",
            Feature::Notes => "Notes",
            Feature::Notifications => "Notifications",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Feature::Shelf => "File shelf",
            Feature::Clipboard => "Clipboard history",
            Feature::Notes => "Notes and to-do",
            Feature::Notifications => NOTIFICATIONS,
            Feature::Assistants => "Claude and Codex",
            Feature::Shortcuts => "Keys to answer Claude",
            Feature::Levels => "Volume and brightness",
            Feature::Privacy => "Microphone and camera",
            Feature::Devices => "Battery and Bluetooth",
            Feature::Meetings => "Calendar",
            Feature::Music | Feature::Focus => self.name(),
        }
    }

    fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// Which features are off. New ones start out on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Features {
    off: u16,
}

impl Features {
    /// Before anything has started.
    pub const NONE: Self = Self { off: u16::MAX };

    pub fn on(self, feature: Feature) -> bool {
        self.off & feature.bit() == 0
    }

    pub fn toggle(&mut self, feature: Feature) {
        self.off ^= feature.bit();
    }

    /// The names of those that are off, for saving.
    pub fn encode(self) -> Vec<&'static str> {
        let off = FEATURES.into_iter().filter(|f| !self.on(*f));
        off.map(Feature::name).collect()
    }

    pub fn decode<S: AsRef<str>>(off: &[S]) -> Self {
        let mut all = Self::default();
        for f in FEATURES {
            if off.iter().any(|name| name.as_ref() == f.name()) {
                all.toggle(f);
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_off_survives_saving() {
        let mut all = Features::default();
        assert!(FEATURES.into_iter().all(|f| all.on(f)));
        all.toggle(Feature::Shelf);
        all.toggle(Feature::Privacy);
        assert_eq!(all.encode(), ["Mic & camera", "File shelf"]);
        assert_eq!(Features::decode(&all.encode()), all);
        assert_eq!(Features::decode(&["Something new"]), Features::default());
    }
}
