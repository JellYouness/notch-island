//! Draws every shape of the island with sample content into one picture,
//! to check the design without waiting for music or meetings:
//! cargo run -p island-core --example preview -- regular.ttf bold.ttf preview.ppm
//!
//! The apps draw text with the system's own tools, so letters look a little different there.

use fontdue::Font;
use island_core::calendar::Meeting;
use island_core::canvas::{Canvas, Image, Mask};
use island_core::claude::{Event, Kind};
use island_core::motion::{Feel, Spring};
use island_core::state::{Action, Page, Shape, State, Track};
use island_core::view::{Frame, Lines, Rasterize, Transition, Weight, art_spot, draw, size};

struct Fonts {
    regular: Font,
    bold: Font,
}

impl Rasterize for Fonts {
    fn line(&mut self, text: &str, px: f32, weight: Weight, max_width: f32) -> Mask {
        let font = if weight == Weight::Bold {
            &self.bold
        } else {
            &self.regular
        };
        let metrics = font.horizontal_line_metrics(px).expect("a horizontal font");
        let width = |s: &str| s.chars().map(|c| font.metrics(c, px).advance_width).sum::<f32>();
        let mut text = text.to_string();
        if width(&text) > max_width {
            while width(&text) + width("…") > max_width && text.pop().is_some() {}
            text.push('…');
        }
        let (w, h) = (
            width(&text).ceil() as usize,
            metrics.new_line_size.ceil() as usize,
        );
        let mut mask = Mask {
            w,
            h,
            a: vec![0; w * h],
        };
        let mut pen = 0.0;
        for c in text.chars() {
            let (m, pixels) = font.rasterize(c, px);
            let left = (pen + m.xmin as f32).round() as i32;
            let top = metrics.ascent.round() as i32 - m.ymin - m.height as i32;
            for (i, a) in pixels.iter().enumerate() {
                let (x, y) = (left + (i % m.width) as i32, top + (i / m.width) as i32);
                if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                    let out = &mut mask.a[y as usize * w + x as usize];
                    *out = (*out).max(*a);
                }
            }
            pen += m.advance_width;
        }
        mask
    }
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut font = || {
        let path = args.next().expect("a font file");
        let bytes = std::fs::read(path).expect("a readable font file");
        Font::from_bytes(bytes, Default::default()).expect("a TrueType font")
    };
    let fonts = Fonts {
        regular: font(),
        bold: font(),
    };

    let mut sheet = Sheet::new(3, scenes().len().next_multiple_of(3) + 12);
    let mut lines = Lines::new(fonts);
    for scene in scenes() {
        let mut state = base();
        let pointer = scene(&mut state);
        let frame = frame(state.shape(NOW), pointer, state.page);
        sheet.draw(|canvas| {
            draw(&state, &frame, None, &mut lines, canvas);
        });
    }
    sheet.next_row();

    // The way from the music pill to the open player, a frame every 40 ms.
    let mut state = base();
    let from = state.shape(NOW);
    state.hovered = true;
    let to = state.shape(NOW);
    let mut size_now = (
        Spring::at(size(from).0),
        Spring::at(size(from).1),
        Spring::at(0.0),
    );
    (size_now.0.target, size_now.1.target, size_now.2.target) = (size(to).0, size(to).1, 1.0);
    let mut old = Image {
        w: CELL.0,
        h: CELL.1,
        px: vec![0xff00_0000; CELL.0 * CELL.1],
    };
    let mut canvas = Canvas {
        w: old.w,
        h: old.h,
        px: &mut old.px,
    };
    draw(
        &state,
        &frame(from, None, Page::Home),
        None,
        &mut lines,
        &mut canvas,
    );
    let mut t = Transition::new(old, from, to, art_spot(from), SCALE);
    let mut took = Vec::new();
    for i in 1..=36 {
        for s in [&mut size_now.0, &mut size_now.1, &mut size_now.2] {
            s.step(
                Feel {
                    response: 0.42,
                    damping: 0.8,
                },
                1.0 / 75.0,
            );
        }
        t.progress = i as f32 / 75.0 / 0.42;
        let mut f = frame(to, None, Page::Home);
        f.size = (size_now.0.value, size_now.1.value);
        f.travel = size_now.2.value;
        let mut px = vec![0; CELL.0 * CELL.1];
        let mut canvas = Canvas {
            w: CELL.0,
            h: CELL.1,
            px: &mut px,
        };
        let started = std::time::Instant::now();
        draw(
            &state,
            &f,
            (t.progress < 1.0).then_some(&mut t),
            &mut lines,
            &mut canvas,
        );
        took.push(started.elapsed().as_micros());
        if i % 3 == 0 {
            sheet.add(&px);
        }
    }
    println!("microseconds per frame: {took:?}");
    sheet.save(&args.next().unwrap_or("preview.ppm".into()))
}

const SCALE: f32 = 1.5;
const MINUTE: u64 = 60_000;
const NOW: u64 = 1_000 * MINUTE;
const CELL: (usize, usize) = (610, 440);

fn frame(shape: Shape, pointer: Option<Action>, page: Page) -> Frame {
    let tab = [Page::Home, Page::Shelf, Page::Clipboard, Page::Focus]
        .iter()
        .position(|p| *p == page);
    Frame {
        shape,
        size: size(shape),
        scale: SCALE,
        now: NOW,
        pointer,
        glow: 1.0,
        pressed: None,
        sink: 0.0,
        tab: tab.unwrap_or(0) as f32,
        travel: 1.0,
        lively: true,
    }
}

/// Pictures side by side on a backdrop that is light on the left and dark on the right.
struct Sheet {
    columns: usize,
    count: usize,
    px: Vec<u32>,
}

impl Sheet {
    fn new(columns: usize, cells: usize) -> Self {
        Self {
            columns,
            count: 0,
            px: vec![0; columns * CELL.0 * CELL.1 * cells.div_ceil(columns)],
        }
    }

    fn draw(&mut self, f: impl FnOnce(&mut Canvas)) {
        let mut px = vec![0; CELL.0 * CELL.1];
        f(&mut Canvas {
            w: CELL.0,
            h: CELL.1,
            px: &mut px,
        });
        self.add(&px);
    }

    fn next_row(&mut self) {
        self.count = self.count.next_multiple_of(self.columns);
    }

    fn add(&mut self, px: &[u32]) {
        let (column, row) = (self.count % self.columns, self.count / self.columns);
        let back = [0x00e9_ebee, 0x007b_93ad, 0x0026_282c][column % 3];
        for (i, p) in px.iter().enumerate() {
            let at = (row * CELL.1 + i / CELL.0) * CELL.0 * self.columns + column * CELL.0 + i % CELL.0;
            let mix = |s: u32| ((p >> s & 255) + (back >> s & 255) * (255 - (p >> 24)) / 255).min(255) << s;
            self.px[at] = mix(16) | mix(8) | mix(0);
        }
        self.count += 1;
    }

    fn save(&self, path: &str) -> std::io::Result<()> {
        let w = self.columns * CELL.0;
        let mut file = format!("P6 {w} {} 255\n", self.px.len() / w).into_bytes();
        file.extend(
            self.px
                .iter()
                .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]),
        );
        std::fs::write(path, file)
    }
}

fn base() -> State {
    let mut s = State::default();
    let art = (0..112 * 112).map(|i| {
        let (x, y) = (i % 112, i / 112);
        0xff00_0000 | (90 + x) << 16 | (40 + y / 2) << 8 | (200 - y)
    });
    s.set_art(Some(Image {
        w: 112,
        h: 112,
        px: art.collect(),
    }));
    let track = Track {
        title: "Midnight City".into(),
        artist: "M83".into(),
        playing: true,
        can_previous: true,
        can_next: true,
        duration: 243_000,
        position: 95_000,
        as_of: NOW,
    };
    s.set_track(Some(track), 0);
    s.power = Some((78, false));
    s
}

fn claude(s: &mut State, session: &str, at: u64) {
    let kind = Kind::Permission {
        tool: "Bash".into(),
        key: 1,
    };
    let detail = "Run: npm install && npm run build".into();
    s.claude(
        Event {
            session: session.into(),
            project: "goodprint".into(),
            detail,
            kind,
            window: 0,
        },
        at,
        false,
    );
}

fn meeting(s: &mut State, minutes: u64) {
    let start = NOW + minutes * MINUTE;
    let link = Some("https://meet.google.com/abc".into());
    s.set_meetings(vec![Meeting {
        start,
        end: start + 30 * MINUTE,
        title: "Weekly design review".into(),
        link,
    }]);
}

fn open(s: &mut State, page: Page) {
    s.show(page);
    s.hovered = true;
}

type Scene = fn(&mut State) -> Option<Action>;

fn scenes() -> [Scene; 19] {
    [
        |s| {
            s.track = None;
            None
        },
        |_| None,
        |s| {
            let next = Track {
                title: "Wait and see what happens".into(),
                ..s.track.clone().unwrap()
            };
            s.set_track(Some(next), NOW);
            None
        },
        |s| {
            claude(s, "a", 0);
            claude(s, "b", 0);
            None
        },
        |s| {
            meeting(s, 12);
            None
        },
        |s| {
            s.act(Action::FocusToggle, NOW - 7 * MINUTE);
            None
        },
        |s| {
            s.set_power(Some((54, true)), NOW);
            None
        },
        |s| {
            s.update_ready("0.3.0", NOW);
            None
        },
        |s| {
            s.device_connected("WH-1000XM5", Some(60), NOW);
            None
        },
        |s| {
            claude(s, "a", NOW);
            None
        },
        |s| {
            meeting(s, 200);
            open(s, Page::Home);
            Some(Action::PlayPause)
        },
        |s| {
            claude(s, "a", NOW);
            open(s, Page::Home);
            s.track.as_mut().unwrap().playing = false;
            Some(Action::DismissAlert)
        },
        |s| {
            s.track = None;
            open(s, Page::Home);
            None
        },
        |s| {
            open(s, Page::Shelf);
            None
        },
        |s| {
            let files = [
                "C:\\Invoice December.pdf",
                "C:\\logo-final.png",
                "C:\\notes.md",
                "C:\\intro.mp4",
                "C:\\Budget.xlsx",
            ];
            s.add_files(files.map(String::from).to_vec());
            open(s, Page::Shelf);
            Some(Action::ShelfOpen(1))
        },
        |s| {
            for c in [
                "https://example.com/a/very/long/link/that/does/not/fit/on/one/line/at/all",
                "npm run dev",
                "Two\n  lines",
            ] {
                s.add_clip(c.into());
            }
            open(s, Page::Clipboard);
            Some(Action::ClipCopy(0))
        },
        |s| {
            open(s, Page::Focus);
            None
        },
        |s| {
            s.act(Action::FocusToggle, NOW - 7 * MINUTE - 12_000);
            open(s, Page::Focus);
            Some(Action::FocusReset)
        },
        |s| {
            s.set_art(None);
            open(s, Page::Home);
            None
        },
    ]
}
