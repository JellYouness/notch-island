//! Quick notes and things to do, and the line they are written in.

/// Together these bound the memory that notes can take.
const COUNT: usize = 200;
const LENGTH: usize = 2_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub text: String,
    /// For something to do: whether it is done.
    pub done: Option<bool>,
}

/// Keys that do more than write a letter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    Left,
    Right,
    Home,
    End,
    Back,
    BackWord,
    Delete,
}

/// Text that is being written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub text: String,
    /// Where the next letter goes, in bytes.
    pub caret: usize,
}

impl Field {
    pub fn new(text: String) -> Self {
        Self {
            caret: text.len(),
            text,
        }
    }

    pub fn insert(&mut self, text: &str) {
        let room = LENGTH.saturating_sub(self.text.chars().count());
        let fits = |c: &char| !c.is_control() || *c == '\n';
        let text: String = text.replace("\r\n", "\n").replace('\t', " ");
        let text: String = text.chars().filter(fits).take(room).collect();
        self.text.insert_str(self.caret, &text);
        self.caret += text.len();
    }

    pub fn edit(&mut self, edit: Edit) {
        let (before, after) = self.text.split_at(self.caret);
        let last = before.chars().next_back().map_or(0, char::len_utf8);
        let next = after.chars().next().map_or(0, char::len_utf8);
        match edit {
            Edit::Left => self.caret -= last,
            Edit::Right => self.caret += next,
            Edit::Home => self.caret = before.rfind('\n').map_or(0, |i| i + 1),
            Edit::End => self.caret += after.find('\n').unwrap_or(after.len()),
            Edit::Back => self.cut(self.caret - last),
            Edit::BackWord => {
                let word = before.trim_end().rfind(char::is_whitespace);
                self.cut(word.map_or(0, |i| i + before[i..].chars().next().map_or(0, char::len_utf8)));
            }
            Edit::Delete => drop(self.text.drain(self.caret..self.caret + next)),
        }
    }

    /// Takes out what is between here and the caret.
    fn cut(&mut self, from: usize) {
        self.text.drain(from..self.caret);
        self.caret = from;
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes {
    pub all: Vec<Note>,
    /// The notes are on show, not the things to do.
    pub plain: bool,
    pub field: Field,
    /// The keyboard writes here.
    pub writing: bool,
    /// The note that is being changed, by its place in `all`.
    pub editing: Option<usize>,
    /// The visible lines of the field, and the line and place of the caret in them.
    /// Empty when they have to be measured again.
    pub lines: Vec<String>,
    pub caret: (usize, f32),
}

impl Notes {
    /// The places in `all` of what is on show: what is left to do comes first.
    pub fn listed(&self) -> impl Iterator<Item = usize> {
        let place = |done: Option<bool>| {
            let all = self.all.iter().enumerate();
            all.filter(move |(_, n)| n.done == done).map(|(i, _)| i)
        };
        let (first, then) = if self.plain {
            (None, None)
        } else {
            (Some(false), Some(true))
        };
        place(first).chain(place(then).filter(move |_| then.is_some()))
    }

    /// Something in the field has changed.
    fn changed(&mut self) {
        self.lines.clear();
    }

    pub fn write(&mut self, text: &str) {
        if self.plain {
            self.field.insert(text);
        } else {
            self.field.insert(&text.replace(['\r', '\n'], " "));
        }
        self.changed();
    }

    pub fn edit(&mut self, edit: Edit) {
        self.field.edit(edit);
        self.changed();
    }

    /// Opens a note to change it.
    pub fn open(&mut self, i: usize) {
        if let Some(note) = self.all.get(i) {
            self.field = Field::new(note.text.clone());
            self.editing = Some(i);
            self.writing = true;
            self.changed();
        }
    }

    /// Keeps what is in the field and empties it. Returns whether anything is different.
    pub fn keep(&mut self) -> bool {
        let text = std::mem::take(&mut self.field).text.trim().to_string();
        self.changed();
        match self.editing.take() {
            // A note without text is not worth keeping.
            Some(i) if text.is_empty() => self.remove(i),
            Some(i) => {
                let note = &mut self.all[i];
                let before = std::mem::replace(&mut note.text, text);
                before != note.text
            }
            None if text.is_empty() => false,
            None => {
                let done = (!self.plain).then_some(false);
                self.all.insert(0, Note { text, done });
                self.all.truncate(COUNT);
                true
            }
        }
    }

    /// Leaves the field without keeping what is in it.
    pub fn cancel(&mut self) {
        (self.field, self.editing, self.writing) = (Field::default(), None, false);
        self.changed();
    }

    pub fn toggle(&mut self, i: usize) {
        if let Some(note) = self.all.get_mut(i) {
            note.done = note.done.map(|d| !d);
            // To the top of the others.
            let note = self.all.remove(i);
            self.all.insert(0, note);
        }
    }

    pub fn remove(&mut self, i: usize) -> bool {
        let there = i < self.all.len();
        if there {
            self.all.remove(i);
        }
        there
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_edits_whole_letters_and_words() {
        let mut f = Field::default();
        f.insert("café été");
        for _ in 0..3 {
            f.edit(Edit::Left);
        }
        f.edit(Edit::Left);
        f.edit(Edit::Back);
        assert_eq!((f.text.as_str(), f.caret), ("caf été", 3));
        f.edit(Edit::Delete);
        assert_eq!(f.text, "cafété");
        f.edit(Edit::End);
        f.insert(" one two ");
        f.edit(Edit::BackWord);
        assert_eq!(f.text, "cafété one ");
        f.insert("\r\nx\u{7}");
        f.edit(Edit::Home);
        assert_eq!(&f.text[f.caret..], "x");
        f.edit(Edit::Home);
        for _ in 0..30 {
            f.edit(Edit::Back);
        }
        assert_eq!(f.text, "x");
        f.insert(&"é".repeat(LENGTH * 2));
        assert_eq!(f.text.chars().count(), LENGTH);
    }

    #[test]
    fn what_is_done_goes_below() {
        let mut n = Notes::default();
        for text in ["one", " two\nlines ", "  "] {
            n.write(text);
            n.keep();
        }
        assert_eq!(n.all[0].text, "two lines");
        n.toggle(0);
        let shown = |n: &Notes| -> Vec<String> { n.listed().map(|i| n.all[i].text.clone()).collect() };
        assert_eq!(shown(&n), ["one", "two lines"]);
        n.plain = true;
        assert!(shown(&n).is_empty());
        n.write("a\nb");
        assert!(n.keep());
        assert_eq!(shown(&n), ["a\nb"]);
        n.open(0);
        assert!(!n.keep(), "nothing was changed");
        n.open(0);
        n.edit(Edit::BackWord);
        n.edit(Edit::BackWord);
        assert!(n.keep(), "an empty note goes away");
        assert_eq!(n.all.len(), 2);
    }
}
