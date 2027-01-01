//! Draws every shape of the island with sample content into one picture,
//! to check the design without waiting for music or meetings:
//! cargo run -p island-core --example preview -- regular.ttf bold.ttf preview.ppm
//!
//! The apps draw text with the system's own tools, so letters look a little different there.

use fontdue::Font;
use island_core::call::Person;
use island_core::canvas::{Canvas, Image, Mask};
use island_core::claude::{Agent, Event, Kind, parse_hook};
use island_core::feature::Feature;
use island_core::look::{Choice, Look, Style};
use island_core::motion::{Feel, Spring};
use island_core::notes::Edit;
use island_core::state::{
    Action, Level, List, Media, Page, Pictures, Profile, Shape, State, Tab, Track, Updates,
};
use island_core::view::{
    BACKDROP, Frame, Lines, Rasterize, Transition, Weight, art_spot, draw, lay_out, size,
};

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
        state.keys = state.wanted_keys();
        lay_out(&mut state, &mut lines);
        state.backdrop = sheet.behind(&state.look).map(Into::into);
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
    let mut canvas = Canvas::new(old.w, old.h, &mut old.px);
    draw(
        &state,
        &frame(from, None, Page::Home),
        None,
        &mut lines,
        &mut canvas,
    );
    let mut t = Transition::new(old, from, to, art_spot(from), 0.0, SCALE);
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
        let mut canvas = Canvas::new(CELL.0, CELL.1, &mut px);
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
const CELL: (usize, usize) = (610, 790);

fn frame(shape: Shape, pointer: Option<Action>, page: Page) -> Frame {
    let features = match shape {
        Shape::Open { body: Some(body), .. } => body.features,
        _ => Default::default(),
    };
    let tab = State::pages(features, page == Page::Call).position(|p| p == page);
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
        only: None,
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

    /// What the next picture stands on: a browser's tabs over a page.
    fn page(&self, x: usize, y: usize) -> u32 {
        let (back, tab, ink) = [
            (0x00ff_ffff, 0x00dd_e3ea, 0x0033_3333),
            (0x007b_93ad, 0x00c6_5b3a, 0x0020_3a55),
            (0x0026_282c, 0x0045_4a52, 0x00d0_d0d0),
        ][self.count % self.columns % 3];
        match (x, y) {
            (x, 0..54) if x % 210 > 12 && y > 9 => tab,
            (_, 0..54) => (tab >> 1) & 0x007f_7f7f,
            (x, y) if y % 36 < 9 && x % 290 > 40 => ink,
            _ => back,
        }
    }

    fn behind(&self, look: &Look) -> Option<Image> {
        let (w, h) = ((BACKDROP.0 * SCALE) as usize, (BACKDROP.1 * SCALE) as usize);
        let left = (CELL.0 - w) / 2;
        let px = (0..w * h).map(|i| self.page(left + i % w, i / w)).collect();
        look.is_glass().then(|| look.glaze(&Image { w, h, px }, SCALE))
    }

    fn draw(&mut self, f: impl FnOnce(&mut Canvas)) {
        let mut px = vec![0; CELL.0 * CELL.1];
        f(&mut Canvas::new(CELL.0, CELL.1, &mut px));
        self.add(&px);
    }

    fn next_row(&mut self) {
        self.count = self.count.next_multiple_of(self.columns);
    }

    fn add(&mut self, px: &[u32]) {
        let (column, row) = (self.count % self.columns, self.count / self.columns);
        for (i, p) in px.iter().enumerate() {
            let at = (row * CELL.1 + i / CELL.0) * CELL.0 * self.columns + column * CELL.0 + i % CELL.0;
            let back = self.page(i % CELL.0, i / CELL.0);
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
        media: Media::Song,
        title: "Midnight City".into(),
        artist: "M83".into(),
        playing: true,
        can_previous: true,
        can_next: true,
        duration: 243_000,
        position: 95_000,
        as_of: NOW,
    };
    s.track = Some(track);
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
            ..Default::default()
        },
        at,
        false,
    );
}

/// A request to answer, as a hook receives it.
fn asks(s: &mut State, agent: Agent, tool: &str, input: serde_json::Value, more: serde_json::Value) {
    let event = serde_json::json!({
        "hook_event_name": if tool == "request_user_input" { "PreToolUse" } else { "PermissionRequest" },
        "session_id": "a", "cwd": "C:\\code\\goodprint", "tool_name": tool, "tool_input": input,
        "permission_suggestions": more,
    });
    let event = parse_hook(&event, agent).expect("a request");
    s.claude(Event { reply: 1, ..event }, NOW - 1_000, false);
    s.tick(NOW - 1_000);
    s.hovered = true;
}

/// What Claude says when it has finished.
fn finished(s: &mut State, message: &str) {
    let event = serde_json::json!({"hook_event_name": "Stop", "session_id": "a",
        "cwd": "C:\\code\\goodprint", "last_assistant_message": message});
    let event = parse_hook(&event, Agent::Claude).expect("an event");
    s.claude(Event { reply: 1, ..event }, NOW - 1_000, false);
    s.tick(NOW - 1_000);
    s.hovered = true;
}

const SHORT: &str = "The checkout now adds the delivery fee, and all **48 tests** pass.\n\n\
    - `checkout.ts` works out the fee\n- The receipt shows it on a line of its own\n\n\
    I have not pushed anything yet. Shall I push it to main?";

fn question(multi: bool) -> serde_json::Value {
    serde_json::json!({"question": "Which payment provider should the checkout use for the first release?",
        "header": "Payments", "multiSelect": multi, "options": [
            {"label": "Stripe (Recommended)", "description": "Cards and wallets, quickest to add"},
            {"label": "PayPal", "description": "Familiar to buyers, higher fees"},
            {"label": "Cash on delivery", "description": "No online payment at first"},
    ]})
}

/// Something like an app's icon.
fn sign() -> Image {
    let px = (0..72 * 72).map(|_| 0xff25_d366).collect();
    Image { w: 72, h: 72, px }
}

/// Something like a photo, cut to a circle.
fn face() -> Image {
    let px = (0..72 * 72u32).map(|i| 0xff80_5040 + (i / 72) * 0x01_0101 + (i % 72));
    Image {
        w: 72,
        h: 72,
        px: px.collect(),
    }
    .round()
}

fn open(s: &mut State, page: Page) {
    s.show(page);
    s.hovered = true;
}

/// A call with these people, of whom the first one talks.
fn call(s: &mut State, app: &str, names: &[&str]) {
    s.set_call(Some(app.into()), NOW - 5_000);
    let call = s.call.as_mut().unwrap();
    let person = |(i, name): (usize, &&str)| Person {
        name: name.to_string(),
        picture: (i % 2 == 0).then(|| face().into()),
        speaks: i == 0,
    };
    call.people = names.iter().enumerate().map(person).collect();
    (call.deaf, call.leaves) = (Some(false), true);
    open(s, Page::Call);
}

type Scene = fn(&mut State) -> Option<Action>;

fn profiles() -> Vec<Profile> {
    [
        (Agent::Claude, "Default", ".claude", false),
        (Agent::Claude, "Work", ".claude-work-be5f86", true),
        (Agent::Claude, "Goodprint", "goodprint\\.claude", false),
        (Agent::Claude, "Personal", ".claude-personal", false),
        (Agent::Codex, "Default", ".codex", false),
    ]
    .map(|(agent, name, folder, connected)| Profile {
        agent,
        file: String::new(),
        name: name.into(),
        folder: folder.into(),
        connected,
        added: name == "Goodprint",
    })
    .to_vec()
}

fn scenes() -> [Scene; 73] {
    use serde_json::json;
    [
        |s| {
            messages(s);
            open(s, Page::Notices);
            None
        },
        |s| {
            messages(s);
            let (icon, portrait) = (Some(sign()), Some(face()));
            let text = "Are we still on for tomorrow? I can bring the plans.";
            s.notify("WhatsApp", "Sara", text, Pictures { icon, portrait }, NOW);
            None
        },
        |s| {
            messages(s);
            let icon = Some(sign());
            s.notify("WhatsApp", "Sara", "Hi", Pictures { icon, portrait: None }, NOW);
            None
        },
        |s| {
            open(s, Page::Settings);
            s.links.updates = Updates::Found("0.13.0".into());
            Some(Action::Tab(Some(Tab::Place)))
        },
        |s| {
            open(s, Page::Settings);
            s.act(Action::Tab(Some(Tab::Updates)), NOW);
            Some(Action::Tab(None))
        },
        |s| {
            open(s, Page::Settings);
            s.act(Action::Tab(Some(Tab::Features)), NOW);
            None
        },
        |s| {
            open(s, Page::Shelf);
            None
        },
        |s| {
            finished(s, SHORT);
            None
        },
        |s| {
            finished(s, SHORT);
            s.act(Action::Reply, NOW);
            s.write(
                "Yes, push it. Then update the changelog and tell me what is left to do before the release",
            );
            Some(Action::Send)
        },
        |s| {
            finished(s, &format!("{SHORT}\n\n{SHORT}"));
            s.scroll_by(3);
            Some(Action::Reply)
        },
        |s| {
            let input =
                json!({"command": "npm install && npm run build", "description": "Install and build"});
            asks(s, Agent::Claude, "Bash", input, json!(null));
            s.act(Action::Reply, NOW);
            s.write("Use pnpm instead");
            None
        },
        |s| {
            asks(
                s,
                Agent::Claude,
                "AskUserQuestion",
                json!({"questions": [question(false)]}),
                json!(null),
            );
            s.act(Action::Reply, NOW);
            None
        },
        |s| {
            s.links.profiles = profiles();
            open(s, Page::Settings);
            s.tab = Some(Tab::Claude);
            None
        },
        |s| {
            open(s, Page::Notes);
            for (text, done) in [
                ("Call the bank", true),
                ("Book the train", false),
                ("Send the invoice to Sara", false),
            ] {
                s.act(Action::Write, NOW);
                s.write(text);
                s.keep_note();
                if done {
                    s.act(Action::NoteOpen(0), NOW);
                }
            }
            s.act(Action::Write, NOW);
            s.write("Buy milk");
            Some(Action::NoteOpen(1))
        },
        |s| {
            open(s, Page::Notes);
            s.act(Action::PlainNotes(true), NOW);
            for text in ["Wifi at the office: ask Karim", "Ideas for the shop\n- stickers"] {
                s.act(Action::Write, NOW);
                s.write(text);
                s.keep_note();
            }
            s.act(Action::Write, NOW);
            s.write("The meeting went well. They want the first version in March, and a price before the end of this week.\nAsk Lina about the photos");
            (0..7).for_each(|_| s.edit(Edit::Left));
            Some(Action::NoteRemove(0))
        },
        |s| {
            open(s, Page::Notes);
            None
        },
        |s| {
            s.meet("wa", "WhatsApp");
            s.notify(
                "wa",
                "Sara",
                "Are you coming tonight? We start at eight.",
                Pictures::default(),
                NOW,
            );
            None
        },
        |s| {
            messages(s);
            None
        },
        |s| {
            messages(s);
            s.alerts.clear();
            open(s, Page::Notices);
            Some(Action::Notice(1))
        },
        |s| {
            messages(s);
            s.alerts.clear();
            open(s, Page::Notices);
            s.act(Action::Notice(0), NOW);
            Some(Action::NoticeCopy)
        },
        |s| {
            messages(s);
            s.alerts.clear();
            open(s, Page::Home);
            None
        },
        |s| {
            s.look.style = Style::Own;
            open(s, Page::Settings);
            s.tab = Some(Tab::Look);
            None
        },
        |s| {
            s.look.style = Style::Own;
            s.look.hue = 42;
            s.look.choose(Choice::Finish, 1);
            open(s, Page::Settings);
            s.tab = Some(Tab::Look);
            None
        },
        |s| {
            s.look.style = Style::Own;
            s.look.hue = 20;
            s.look.choose(Choice::Finish, 2);
            open(s, Page::Home);
            None
        },
        |s| {
            s.look.style = Style::Aurora;
            messages(s);
            open(s, Page::Notices);
            None
        },
        |s| {
            s.look.style = Style::Ocean;
            messages(s);
            open(s, Page::Notices);
            None
        },
        |s| {
            s.look.style = Style::Rose;
            messages(s);
            open(s, Page::Notices);
            None
        },
        |s| {
            s.meet("mail", "Mail");
            let icon = s.art.take();
            s.notify(
                "mail",
                "Karim",
                "The contract is signed",
                Pictures { icon, portrait: None },
                NOW,
            );
            None
        },
        |s| {
            for name in ["Teams", "Outlook", "WhatsApp", "Slack"] {
                s.meet(name, name);
            }
            open(s, Page::Notices);
            s.act(Action::List(Some(List::Apps)), NOW);
            s.act(Action::App(1), NOW);
            Some(Action::App(2))
        },
        |s| {
            open(s, Page::Settings);
            s.act(Action::Tab(Some(Tab::Features)), NOW);
            for f in [Feature::Clipboard, Feature::Devices] {
                s.act(Action::Feature(f), NOW);
            }
            Some(Action::Feature(Feature::Privacy))
        },
        |s| {
            open(s, Page::Settings);
            s.links.startup = true;
            s.act(Action::Tab(Some(Tab::General)), NOW);
            None
        },
        |s| {
            s.set_level(Level::Volume(64, false), NOW);
            None
        },
        |s| {
            s.set_level(Level::Brightness(35), NOW);
            None
        },
        |s| {
            s.sensors = [Some("Zoom".into()), Some("Zoom".into())];
            None
        },
        |s| {
            s.set_sensors([Some("Chrome".into()), None], NOW);
            None
        },
        |s| {
            s.links.profiles = profiles();
            open(s, Page::Settings);
            s.tab = Some(Tab::Claude);
            Some(Action::Assistant(Some(Agent::Claude)))
        },
        |s| {
            s.links.profiles = profiles();
            open(s, Page::Settings);
            s.act(Action::Tab(Some(Tab::Claude)), NOW);
            s.act(Action::Assistant(Some(Agent::Claude)), NOW);
            Some(Action::Connect(1))
        },
        |s| {
            s.links.profiles = profiles();
            open(s, Page::Settings);
            s.act(Action::Tab(Some(Tab::Claude)), NOW);
            s.act(Action::Assistant(Some(Agent::Codex)), NOW);
            None
        },
        |s| {
            s.links.updates = Updates::Found("0.6.1".into());
            s.add_clip("npm run dev".into());
            open(s, Page::Settings);
            s.tab = Some(Tab::General);
            None
        },
        |s| {
            let rule = json!([{"type": "addRules", "behavior": "allow", "destination": "localSettings",
                "rules": [{"toolName": "Bash", "ruleContent": "npm run build *"}]}]);
            let input =
                json!({"command": "npm install && npm run build", "description": "Install and build"});
            asks(s, Agent::Claude, "Bash", input, rule);
            Some(Action::Allow)
        },
        |s| {
            asks(
                s,
                Agent::Claude,
                "AskUserQuestion",
                json!({"questions": [question(false)]}),
                json!(null),
            );
            Some(Action::Pick(1))
        },
        |s| {
            let both = json!({"questions": [question(false), question(true)]});
            asks(s, Agent::Claude, "AskUserQuestion", both, json!(null));
            s.act(Action::Pick(0), NOW - 400);
            s.act(Action::Pick(0), NOW + 700);
            s.act(Action::Pick(2), NOW + 700);
            None
        },
        |s| {
            let input = json!({"file_path": "C:\\code\\goodprint\\src\\checkout.ts",
                "old_string": "const fee = 0;\nreturn total;", "new_string": (0..9).map(|i|
                format!("const line{i} = total * {i};\n")).collect::<String>()});
            asks(s, Agent::Claude, "Edit", input, json!(null));
            None
        },
        |s| {
            s.look.style = Style::Frosted;
            let input = json!({"command": "git push origin main", "description": "May I push the fix?"});
            asks(s, Agent::Codex, "Bash", input, json!(null));
            Some(Action::Deny)
        },
        |s| {
            s.look.style = Style::Plum;
            asks(
                s,
                Agent::Codex,
                "request_user_input",
                json!({"questions": [question(false)]}),
                json!(null),
            );
            None
        },
        |s| {
            s.track = None;
            None
        },
        |_| None,
        |s| {
            let next = Track {
                media: Media::Video,
                ..s.track.clone().unwrap()
            };
            s.track = Some(next);
            s.set_art(None);
            None
        },
        |s| {
            claude(s, "a", 0);
            claude(s, "b", 0);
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
                "C:\notes.md",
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
            open(s, Page::Clipboard);
            s.act(Action::List(Some(List::Clips)), NOW);
            Some(Action::List(None))
        },
        |s| {
            open(s, Page::Home);
            Some(Action::List(Some(List::Music)))
        },
        |s| {
            open(s, Page::Home);
            s.act(Action::List(Some(List::Music)), NOW);
            Some(Action::Choose(Choice::Music, 1))
        },
        |s| {
            s.set_art(None);
            open(s, Page::Home);
            None
        },
        |s| {
            open(s, Page::Settings);
            None
        },
        |s| {
            s.look.style = Style::Frosted;
            open(s, Page::Settings);
            s.tab = Some(Tab::Look);
            Some(Action::Style(Style::Plum))
        },
        |s| {
            s.look.style = Style::Clear;
            open(s, Page::Home);
            None
        },
        |s| {
            s.look.style = Style::Plum;
            s.screens = vec![16.0 / 9.0, 1.6, 0.5625];
            s.chosen = vec![true, true, false];
            s.look.choose(Choice::Place, 3);
            s.look.choose(Choice::Shape, 1);
            open(s, Page::Settings);
            s.tab = Some(Tab::Place);
            None
        },
        |s| {
            s.look.style = Style::Frosted;
            s.look.choose(Choice::Shape, 1);
            None
        },
        |s| {
            call(s, "Discord", &["mia", "yuki", "leo", "sam"]);
            Some(Action::Mute)
        },
        |s| {
            call(s, "WhatsApp", &[]);
            let call = s.call.as_mut().unwrap();
            (call.deaf, call.leaves, call.asks) = (None, false, true);
            call.since = NOW - 3_725_000;
            None
        },
        |s| {
            call(s, "Discord", &["mia", "yuki", "leo", "sam", "ann", "bo"]);
            s.call.as_mut().unwrap().muted = true;
            None
        },
        |s| {
            call(s, "Zoom", &[]);
            s.hovered = false;
            None
        },
        |s| {
            call(s, "Zoom", &[]);
            s.hovered = false;
            s.sensors[1] = Some("Zoom".into());
            s.call.as_mut().unwrap().muted = true;
            None
        },
        |s| {
            s.look.style = Style::Black;
            open(s, Page::Home);
            None
        },
    ]
}

fn messages(s: &mut State) {
    let icon = s.art.as_ref().map(|a| Image {
        w: a.w,
        h: a.h,
        px: a.px.clone(),
    });
    for app in ["WhatsApp", "Outlook", "Slack", "Bank"] {
        s.meet(app, app);
    }
    let code = "Your sign-in code is 482 913. It works for ten minutes. Never share it with anybody.";
    s.notify(
        "Bank",
        "Atlas Bank",
        code,
        Pictures::default(),
        NOW - 700 * MINUTE,
    );
    let build = "The build on main has finished";
    s.notify("Slack", "deploys", build, Pictures::default(), NOW - 90 * MINUTE);
    let long = "Good morning everyone, a short summary of yesterday:\nThe client liked the second design and wants the first version in March. They also asked for a price before the end of this week, so please send me your hours today.\nThank you!";
    s.notify(
        "Outlook",
        "Karim Bennani: Notes from the meeting with the client in Casablanca",
        long,
        Pictures { icon, portrait: None },
        NOW,
    );
}
