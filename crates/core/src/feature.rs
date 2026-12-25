//! The parts of the island that can be turned off. One that is off does no work
//! and keeps nothing in memory.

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
}

pub const FEATURES: [Feature; 10] = [
    Feature::Music,
    Feature::Shelf,
    Feature::Clipboard,
    Feature::Meetings,
    Feature::Focus,
    Feature::Assistants,
    Feature::Shortcuts,
    Feature::Levels,
    Feature::Privacy,
    Feature::Devices,
];

impl Feature {
    pub fn label(self) -> &'static str {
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
        }
    }

    /// What it does, for when somebody points at it.
    pub fn detail(self) -> &'static str {
        match self {
            Feature::Music => "What is playing, with its controls",
            Feature::Shelf => "Drop files on the island to keep them close",
            Feature::Clipboard => "The texts you copied last",
            Feature::Meetings => "Your next meeting from your calendar",
            Feature::Focus => "Focus and break times",
            Feature::Devices => "Charging, low battery and Bluetooth devices",
            Feature::Assistants => "Answer Claude Code and Codex",
            Feature::Shortcuts => "Answer Claude with Alt and a letter",
            Feature::Levels => "Volume and brightness when they change",
            Feature::Privacy => "When a program uses the mic or camera",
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
        off.map(Feature::label).collect()
    }

    pub fn decode<S: AsRef<str>>(off: &[S]) -> Self {
        let mut all = Self::default();
        for f in FEATURES {
            if off.iter().any(|name| name.as_ref() == f.label()) {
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
        assert_eq!(all.encode(), ["File shelf", "Mic & camera"]);
        assert_eq!(Features::decode(&all.encode()), all);
        assert_eq!(Features::decode(&["Something new"]), Features::default());
    }
}
