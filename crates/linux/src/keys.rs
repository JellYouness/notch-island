//! Turns keys into text, with the person's own keyboard layout and dead keys. It is
//! only loaded while somebody writes, because the table of dead keys is large.

use crate::display::Key;
use island_core::notes::Edit;
use kbvm::lookup::LookupTable;
use kbvm::xkb::compose::{ComposeTable, FeedResult, State};
use kbvm::xkb::diagnostic::{Diagnostic, DiagnosticHandler};
use kbvm::xkb::{Context, Keymap};
use kbvm::{GroupIndex, Keycode, ModifierMask, syms};

/// What is odd about the desktop's own files is not ours to report.
struct Silent;

impl DiagnosticHandler for Silent {
    fn handle(&mut self, _: Diagnostic) {}
}

pub struct Keys {
    table: LookupTable,
    compose: Option<(ComposeTable, State)>,
    mods: ModifierMask,
    group: GroupIndex,
}

/// Reads a layout in the form that Wayland sends it.
pub fn layout(text: &[u8]) -> Option<Keymap> {
    Context::default().keymap_from_bytes(Silent, None, text).ok()
}

impl Keys {
    pub fn new(layout: &Keymap) -> Self {
        let compose = Context::default().compose_table_builder().build(Silent);
        Self {
            table: layout.to_builder().build_lookup_table(),
            compose: compose.map(|table| {
                let state = table.create_state();
                (table, state)
            }),
            mods: ModifierMask::default(),
            group: GroupIndex::default(),
        }
    }

    pub fn modify(&mut self, mods: u32, group: u32) {
        self.mods = ModifierMask(mods);
        self.group = GroupIndex(group);
    }

    pub fn repeats(&self, code: u32) -> bool {
        self.table.repeats(Keycode::from_x11(code))
    }

    /// What pressing the key with this number of X11's means.
    pub fn press(&mut self, code: u32) -> Option<Key> {
        let held = |m| self.mods.contains(m);
        let (control, shift) = (held(ModifierMask::CONTROL), held(ModifierMask::SHIFT));
        let command = control || held(ModifierMask::ALT) || held(ModifierMask::SUPER);
        let lookup = self.table.lookup(self.group, self.mods, Keycode::from_x11(code));
        let mut lookup = lookup.with_ctrl_transform(false);
        // In a layout without Latin letters, Ctrl and V is still where it is in others.
        lookup.set_ctrl_fallback(control);
        let found = lookup.into_iter().next()?;
        let sym = found.keysym();
        let edit = match sym {
            syms::Left | syms::KP_Left => Edit::Left,
            syms::Right | syms::KP_Right => Edit::Right,
            syms::Home | syms::KP_Home => Edit::Home,
            syms::End | syms::KP_End => Edit::End,
            syms::Delete | syms::KP_Delete => Edit::Delete,
            syms::BackSpace if control => Edit::BackWord,
            syms::BackSpace => Edit::Back,
            syms::Return | syms::KP_Enter => return Some(Key::Enter { shift }),
            syms::Escape => return Some(Key::Escape),
            syms::Insert if shift => return Some(Key::Paste),
            syms::v | syms::V if control => return Some(Key::Paste),
            _ if command => return None,
            _ => {
                let own = found.char().filter(|c| !c.is_control()).map(String::from);
                let Some((table, state)) = &mut self.compose else {
                    return own.map(Key::Text);
                };
                return match table.feed(state, sym) {
                    None => own.map(Key::Text),
                    Some(FeedResult::Pending) => None,
                    // The key that did not fit still counts, as elsewhere.
                    Some(FeedResult::Aborted) => own.map(Key::Text),
                    Some(FeedResult::Composed { string, keysym }) => {
                        let made = string.map(String::from);
                        made.or_else(|| Some(keysym?.char()?.into())).map(Key::Text)
                    }
                };
            }
        };
        Some(Key::Edit(edit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_french_keyboard_writes_french() {
        // As X11's and Wayland's desktops describe such a keyboard.
        let layout = r#"xkb_keymap {
            xkb_keycodes { <AD01> = 24; <AE02> = 11; <AD11> = 34; <AC11> = 48; <AB04> = 55; <BKSP> = 22; <AD03> = 26; };
            xkb_types { type "ONE_LEVEL" { modifiers = none; };
                type "ALPHABETIC" { modifiers = Shift+Lock; map[Shift] = Level2; map[Lock] = Level2; };
                type "TWO_LEVEL" { modifiers = Shift; map[Shift] = Level2; }; };
            xkb_compat { };
            xkb_symbols {
                key <AD01> { [ a, A ] }; key <AE02> { [ eacute, 2 ] }; key <AD11> { [ dead_circumflex, dead_diaeresis ] };
                key <AB04> { [ v, V ] }; key <BKSP> { [ BackSpace ] }; key <AD03> { [ e, E ] };
            };
        };"#;
        let mut keys = Keys::new(&super::layout(layout.as_bytes()).unwrap());
        let text = |t: &str| Some(Key::Text(t.into()));
        assert_eq!(keys.press(24), text("a"));
        assert_eq!(keys.press(11), text("é"));
        // Only a computer with X11's files knows dead keys.
        if keys.compose.is_some() {
            assert_eq!(keys.press(34), None);
            assert_eq!(keys.press(26), text("ê"));
        }
        keys.modify(1, 0);
        assert_eq!(keys.press(24), text("A"));
        assert_eq!(keys.press(11), text("2"));
        keys.modify(4, 0);
        assert_eq!(keys.press(55), Some(Key::Paste));
        assert_eq!(keys.press(22), Some(Key::Edit(Edit::BackWord)));
        assert_eq!(keys.press(24), None);
    }
}
