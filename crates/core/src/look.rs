//! How the island looks, as chosen on its settings page.

use crate::canvas::{Image, SHADOW};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Style {
    Black,
    /// What is behind the island, blurred and darkened.
    #[default]
    Glass,
    Frosted,
    Clear,
    Graphite,
    Midnight,
    Plum,
    Forest,
    Ember,
    /// A picture the person chose.
    Picture,
}

pub const STYLES: [Style; 10] = [
    Style::Black,
    Style::Glass,
    Style::Frosted,
    Style::Clear,
    Style::Graphite,
    Style::Midnight,
    Style::Plum,
    Style::Forest,
    Style::Ember,
    Style::Picture,
];

impl Style {
    /// Shown to the person, and the name it is saved under.
    pub fn name(self) -> &'static str {
        match self {
            Style::Black => "Black",
            Style::Glass => "Dark glass",
            Style::Frosted => "Frosted glass",
            Style::Clear => "Clear glass",
            Style::Graphite => "Graphite",
            Style::Midnight => "Midnight",
            Style::Plum => "Plum",
            Style::Forest => "Forest",
            Style::Ember => "Ember",
            Style::Picture => "Your picture",
        }
    }

    pub fn is_glass(self) -> bool {
        matches!(self, Style::Glass | Style::Frosted | Style::Clear)
    }

    /// The colours at the top and the bottom. For glass and pictures, what to show
    /// while there is no picture.
    pub fn colors(self) -> (u32, u32) {
        match self {
            Style::Black => (0xff00_0000, 0xff00_0000),
            Style::Glass | Style::Clear | Style::Picture => (0xff16_1618, 0xff16_1618),
            Style::Frosted => (0xff3a_3a3e, 0xff3a_3a3e),
            Style::Graphite => (0xff1b_1b1e, 0xff2f_2f34),
            Style::Midnight => (0xff0a_0e24, 0xff1b_2756),
            Style::Plum => (0xff1b_0a24, 0xff43_1b52),
            Style::Forest => (0xff07_170e, 0xff14_3d25),
            Style::Ember => (0xff1f_0a05, 0xff52_1d0c),
        }
    }

    /// Turns a copy of the screen into this kind of glass. The result is much smaller
    /// than the copy, since a blurred picture holds little detail.
    pub fn glaze(self, screen: &Image, scale: f32) -> Image {
        let (block, spread) = if self == Style::Clear { (2.0, 1) } else { (4.0, 3) };
        // More of the edge pixels all around, or black would bleed in from outside.
        let pad = spread * 2;
        let mut image = screen.shrink((block * scale).round() as usize).padded(pad);
        // Twice, which comes close to a real lens.
        image.blur(spread);
        image.blur(spread);
        let mut image = image.inset(pad);
        self.tone(&mut image);
        image
    }

    /// Tones a picture down so that white text reads on it, even over a white page.
    pub fn tone(self, image: &mut Image) {
        let (tint, share) = match self {
            Style::Frosted => (0x50 as f32, 0.55),
            Style::Clear => (0.0, 0.32),
            Style::Picture => (0.0, 0.30),
            _ => (0.0, 0.58),
        };
        let table: Vec<u32> = (0..256)
            .map(|v| {
                let v = v as f32;
                // Bright parts give way more than dark ones.
                let v = v * (1.0 - 0.36 * v / 255.0);
                (v * (1.0 - share) + tint * share) as u32
            })
            .collect();
        for p in &mut image.px {
            let c = |s: u32| table[(*p >> s & 255) as usize] << s;
            *p = 0xff00_0000 | c(16) | c(8) | c(0);
        }
    }
}

/// The settings with a few fixed answers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Shape,
    Place,
    Music,
    Alerts,
    /// What the island shows each time it opens.
    Opens,
    /// Whether the clipboard history outlives a restart.
    Clips,
}

/// The answer to `Choice::Place` that leaves it to dragging.
const MANUAL: usize = 3;

pub const CHOICES: [Choice; 6] = [
    Choice::Shape,
    Choice::Place,
    Choice::Music,
    Choice::Alerts,
    Choice::Opens,
    Choice::Clips,
];

/// So many of them are saved before the spot, and the later ones after it. That way
/// older versions can read it too.
const BEFORE_SPOT: usize = 4;

impl Choice {
    pub fn label(self) -> &'static str {
        match self {
            Choice::Shape => "Shape",
            Choice::Place => "Position",
            Choice::Music => "Music pill",
            Choice::Alerts => "Alerts",
            Choice::Opens => "Opens on",
            Choice::Clips => "Keep after a restart",
        }
    }

    pub fn answers(self) -> &'static [&'static str] {
        match self {
            Choice::Shape => &["Notch", "Floating"],
            Choice::Place => &["Left", "Middle", "Right", "Manual"],
            Choice::Music => &["Show", "Hide"],
            Choice::Alerts => &["Card", "Icon"],
            Choice::Opens => &["Music", "Last used"],
            Choice::Clips => &["Yes", "No"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub style: Style,
    /// The number of the answer to each choice.
    answers: [usize; CHOICES.len()],
    /// Where the person dragged the island: its middle and its top edge, as shares
    /// of the screen.
    pub spot: (f32, f32),
}

impl Default for Look {
    fn default() -> Self {
        Self {
            style: Style::default(),
            answers: [0, 1, 0, 0, 0, 0],
            spot: (0.5, 0.0),
        }
    }
}

impl Look {
    pub fn answer(&self, choice: Choice) -> usize {
        self.answers[choice as usize]
    }

    pub fn choose(&mut self, choice: Choice, answer: usize) {
        if choice == Choice::Place && answer == MANUAL && !self.manual() {
            // It starts where it already is.
            self.spot = (self.place(), 0.0);
        }
        if answer < choice.answers().len() {
            self.answers[choice as usize] = answer;
        }
    }

    /// The person drags the island where they want it.
    pub fn manual(&self) -> bool {
        self.answer(Choice::Place) == MANUAL
    }

    /// Away from the top edge of the screen.
    pub fn detached(&self) -> bool {
        self.manual() && self.spot.1 > 0.0
    }

    pub fn floating(&self) -> bool {
        self.answer(Choice::Shape) == 1 || self.detached()
    }

    /// The space above the island in its window, in logical units.
    pub fn top(&self) -> f32 {
        match (self.detached(), self.floating()) {
            // Room for the shadow.
            (true, _) => SHADOW,
            (_, true) => 6.0,
            _ => 0.0,
        }
    }

    /// Where the middle of the island is, as a share of the screen's width.
    pub fn place(&self) -> f32 {
        let fixed = [0.25, 0.5, 0.75].get(self.answer(Choice::Place));
        *fixed.unwrap_or(&self.spot.0)
    }

    pub fn music_pill(&self) -> bool {
        self.answer(Choice::Music) == 0
    }

    /// Whether what needs an answer opens a card, rather than only an icon.
    pub fn cards(&self) -> bool {
        self.answer(Choice::Alerts) == 0
    }

    /// Whether the island opens where it was left, rather than on the music.
    pub fn reopens(&self) -> bool {
        self.answer(Choice::Opens) == 1
    }

    pub fn keeps_clips(&self) -> bool {
        self.answer(Choice::Clips) == 0
    }

    pub fn encode(&self) -> String {
        let answers = CHOICES.map(|c| c.answers()[self.answer(c)]);
        let (before, after) = answers.split_at(BEFORE_SPOT);
        let (x, y) = self.spot;
        let style = self.style.name();
        format!("{style}, {}, {x}, {y}, {}", before.join(", "), after.join(", "))
    }

    /// Reads what `encode` wrote. What it does not know keeps its default.
    pub fn decode(text: &str) -> Self {
        let mut look = Self::default();
        let mut parts = text.split(", ");
        let style = parts.next();
        if let Some(style) = STYLES.into_iter().find(|s| Some(s.name()) == style) {
            look.style = style;
        }
        let mut choose = |choice: Choice, answer: &str| {
            if let Some(i) = choice.answers().iter().position(|a| *a == answer) {
                look.choose(choice, i);
            }
        };
        let (before, after) = CHOICES.split_at(BEFORE_SPOT);
        for choice in before {
            choose(*choice, parts.next().unwrap_or_default());
        }
        let (x, y) = (parts.next(), parts.next());
        for choice in after {
            choose(*choice, parts.next().unwrap_or_default());
        }
        let share = |v: Option<&str>| v?.parse().ok().filter(|v| (0.0..=1.0).contains(v));
        if let (Some(x), Some(y)) = (share(x), share(y)) {
            look.spot = (x, y);
        }
        look
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_survives_saving() {
        let mut look = Look::default();
        assert_eq!(Look::decode(""), look);
        assert_eq!(Look::decode("Marble, Notch, Nowhere"), look);
        look.style = Style::Plum;
        look.choose(Choice::Place, 2);
        look.choose(Choice::Alerts, 1);
        look.choose(Choice::Music, 9);
        assert_eq!(Look::decode(&look.encode()), look);
        // The versions before it did not save a spot.
        assert_eq!(Look::decode("Plum, Notch, Right, Show, Icon"), look);
        // Those up to 0.8 did not know the last two choices.
        assert_eq!(Look::decode("Plum, Notch, Right, Show, Icon, 0.5, 0"), look);
        look.choose(Choice::Opens, 1);
        look.choose(Choice::Clips, 1);
        assert!(look.reopens() && !look.keeps_clips());
        assert_eq!(Look::decode(&look.encode()), look);
        look.choose(Choice::Place, MANUAL);
        assert_eq!((look.spot, look.detached()), ((0.75, 0.0), false));
        look.spot = (0.123, 0.456);
        assert_eq!(Look::decode(&look.encode()), look);
        assert!(look.detached() && look.floating() && look.place() == 0.123);
        look.choose(Choice::Place, 2);
        assert!(!look.floating());
        assert!(!look.cards() && look.music_pill() && look.place() == 0.75);
    }

    #[test]
    fn white_text_reads_on_every_style() {
        for style in STYLES {
            let mut page = Image {
                w: 1,
                h: 1,
                px: vec![0xffff_ffff],
            };
            style.tone(&mut page);
            let (top, bottom) = style.colors();
            for color in [page.px[0], top, bottom] {
                let part = |s: u32| {
                    let v = (color >> s & 255) as f32 / 255.0;
                    if v <= 0.04045 {
                        v / 12.92
                    } else {
                        ((v + 0.055) / 1.055).powf(2.4)
                    }
                };
                let light = 0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0);
                assert!(1.05 / (light + 0.05) >= 3.5, "{style:?} {color:08x}");
            }
        }
    }
}
