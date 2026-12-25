//! Draws every shape of the island with sample content into one picture,
//! to check the design without waiting for music or meetings:
//! cargo run -p island-core --example preview -- regular.ttf bold.ttf preview.ppm
//!
//! The apps draw text with the system's own tools, so letters look a little different there.

use fontdue::Font;
use island_core::canvas::Mask;
use island_core::view::{Rasterize, Weight};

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

    use island_core::calendar::Meeting;
    use island_core::canvas::{Canvas, Image};
    use island_core::claude::{Event, Kind};
    use island_core::state::{Action, Page, State, Track};
    use island_core::view::{Frame, Lines, draw, size};

    const SCALE: f32 = 1.5;
    const MINUTE: u64 = 60_000;
    let now = 1_000 * MINUTE;

    let base = || {
        let mut s = State::default();
        let art = (0..112 * 112).map(|i| {
            let (x, y) = (i % 112, i / 112);
            0xff00_0000 | (90 + x) << 16 | (40 + y / 2) << 8 | (200 - y)
        });
        s.art = Some(Image {
            w: 112,
            h: 112,
            px: art.collect(),
        });
        s.track = Some(Track {
            title: "Midnight City and a long subtitle".into(),
            artist: "M83".into(),
            playing: true,
            can_previous: false,
            can_next: true,
        });
        s.power = Some((78, true));
        s
    };
    let claude = |s: &mut State| {
        let kind = Kind::Permission {
            tool: "Bash".into(),
            key: 1,
        };
        let detail = "Run: npm install && npm run build".into();
        s.claude(
            Event {
                session: "a".into(),
                project: "goodprint".into(),
                detail,
                kind,
                window: 0,
            },
            now,
            false,
        );
    };
    let meeting = |s: &mut State, minutes: u64| {
        let start = now + minutes * MINUTE;
        let link = Some("https://meet.google.com/abc".into());
        s.set_meetings(vec![Meeting {
            start,
            end: start + 30 * MINUTE,
            title: "Weekly design review".into(),
            link,
        }]);
    };

    type Setup<'a> = Box<dyn Fn(&mut State) -> Option<Action> + 'a>;
    let open = |s: &mut State, page| {
        s.show(page);
        s.hovered = true;
    };
    let scenes: Vec<Setup> = vec![
        Box::new(|s| {
            s.track = None;
            None
        }),
        Box::new(|_| None),
        Box::new(|s| {
            claude(s);
            None
        }),
        Box::new(|s| {
            claude(s);
            s.claude(
                Event {
                    session: "b".into(),
                    project: "x".into(),
                    detail: String::new(),
                    kind: Kind::Waiting,
                    window: 0,
                },
                0,
                true,
            );
            None
        }),
        Box::new(|s| {
            meeting(s, 12);
            None
        }),
        Box::new(|s| {
            s.act(Action::FocusToggle, now);
            None
        }),
        Box::new(|s| {
            meeting(s, 200);
            open(s, Page::Home);
            Some(Action::PlayPause)
        }),
        Box::new(|s| {
            claude(s);
            open(s, Page::Home);
            Some(Action::DismissAlert)
        }),
        Box::new(|s| {
            open(s, Page::Shelf);
            None
        }),
        Box::new(|s| {
            s.add_files(
                [
                    "C:\\a\\Invoice December.pdf",
                    "C:\\b\\logo-final.png",
                    "C:\\c\\صورة.jpg",
                    "x\\4",
                    "x\\5",
                ]
                .map(String::from)
                .to_vec(),
            );
            open(s, Page::Shelf);
            Some(Action::ShelfOpen(1))
        }),
        Box::new(|s| {
            for c in [
                "https://example.com/a/very/long/link/that/does/not/fit/on/one/line/at/all",
                "npm run dev",
                "مرحبا بالعالم",
                "Two\n  lines",
            ] {
                s.add_clip(c.into());
            }
            open(s, Page::Clipboard);
            Some(Action::ClipCopy(0))
        }),
        Box::new(|s| {
            open(s, Page::Focus);
            None
        }),
        Box::new(|s| {
            s.act(Action::FocusToggle, now - 7 * MINUTE - 12_000);
            open(s, Page::Focus);
            Some(Action::FocusReset)
        }),
        Box::new(|s| {
            s.device_connected("WH-1000XM5", Some(60), now);
            None
        }),
    ];

    let (cell_w, cell_h) = (580usize, 330usize);
    let (w, h) = (cell_w * 3, cell_h * scenes.len().div_ceil(3));
    let mut sheet = vec![0x0058_7a96u32; w * h];
    let mut lines = Lines::new(fonts);
    for (n, scene) in scenes.iter().enumerate() {
        let mut state = base();
        let pointer = scene(&mut state);
        // Chips are what an alert shrinks to.
        let at = if n == 3 { now + 60_000 } else { now };
        let shape = state.shape(at);
        let mut px = vec![0; cell_w * cell_h];
        let mut canvas = Canvas {
            w: cell_w,
            h: cell_h,
            px: &mut px,
        };
        let frame = Frame {
            shape,
            size: size(shape),
            fade: 1.0,
            scale: SCALE,
            pointer,
            now: at,
        };
        draw(&state, &frame, &mut lines, &mut canvas);
        for (i, p) in px.iter().enumerate() {
            let out = &mut sheet[(n / 3 * cell_h + i / cell_w) * w + n % 3 * cell_w + i % cell_w];
            let keep = 255 - (p >> 24);
            let mix =
                |shift: u32| ((p >> shift & 255) + (*out >> shift & 255) * keep / 255).min(255) << shift;
            *out = mix(16) | mix(8) | mix(0);
        }
    }
    let mut file = format!("P6 {w} {h} 255\n").into_bytes();
    file.extend(
        sheet
            .iter()
            .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]),
    );
    std::fs::write(args.next().unwrap_or("preview.ppm".into()), file)
}
