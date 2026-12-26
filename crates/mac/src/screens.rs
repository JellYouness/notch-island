//! The screens on this Mac.

use island_core::view::Notch;
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{NSNumber, ns_string};

#[derive(Clone, PartialEq)]
pub struct Screen {
    /// Stays the same while the screen is connected.
    pub name: String,
    /// In points, with y going up.
    pub area: CGRect,
    /// Pixels to a point.
    pub scale: f32,
    pub main: bool,
    /// The camera housing in the middle of its top edge.
    pub notch: Notch,
}

impl Screen {
    pub fn width(&self) -> f64 {
        self.area.size.width
    }

    pub fn height(&self) -> f64 {
        self.area.size.height
    }

    pub fn top(&self) -> f64 {
        self.area.origin.y + self.area.size.height
    }

    pub fn contains(&self, p: CGPoint) -> bool {
        let (x, y) = (p.x - self.area.origin.x, p.y - self.area.origin.y);
        x >= 0.0 && x < self.width() && y >= 0.0 && y <= self.height()
    }
}

fn notch(screen: &NSScreen) -> Notch {
    // For trying it on a Mac without one: "185x32".
    if let Ok(pretend) = std::env::var("JAZEERA_NOTCH_HOUSING") {
        let (w, h) = pretend.split_once('x')?;
        return Some((w.parse().ok()?, h.parse().ok()?));
    }
    let height = screen.safeAreaInsets().top;
    let (left, right) = (screen.auxiliaryTopLeftArea(), screen.auxiliaryTopRightArea());
    let width = right.origin.x - left.origin.x - left.size.width;
    (height > 0.0 && width > 0.0 && left.size.width > 0.0).then_some((width as f32, height as f32))
}

/// Every screen, from left to right. Never empty.
pub fn all(mtm: MainThreadMarker) -> Vec<Screen> {
    let screens = NSScreen::screens(mtm);
    let mut list: Vec<Screen> = screens
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let number = s.deviceDescription().objectForKey(ns_string!("NSScreenNumber"));
            let number = number.and_then(|n| n.downcast::<NSNumber>().ok());
            Screen {
                name: format!("{} {}", s.localizedName(), number.map_or(0, |n| n.as_u32())),
                area: s.frame(),
                scale: s.backingScaleFactor() as f32,
                // The first one has the menu bar.
                main: i == 0,
                notch: notch(&s),
            }
        })
        .collect();
    list.sort_by(|a, b| {
        let place = |s: &Screen| (s.area.origin.x, -s.area.origin.y);
        place(a)
            .partial_cmp(&place(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if list.is_empty() {
        // Between two arrangements there can be none for a moment.
        list.push(Screen {
            name: String::new(),
            area: CGRect::new(CGPoint::ZERO, objc2_core_foundation::CGSize::new(1440.0, 900.0)),
            scale: 2.0,
            main: true,
            notch: None,
        });
    }
    list
}
