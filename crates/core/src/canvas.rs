//! A small software painter. Pixels are premultiplied 0xAARRGGBB, which is what
//! a layered window on Windows and a CGImage on macOS both accept.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// The smallest rectangle around both.
    pub fn join(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let right = (self.x + self.w).max(other.x + other.w);
        let bottom = (self.y + self.h).max(other.y + other.h);
        Self::new(x, y, right - x, bottom - y)
    }

    pub fn scaled(&self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.w * s, self.h * s)
    }

    /// The rectangle part of the way from this one to another.
    pub fn toward(&self, to: Rect, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self::new(
            mix(self.x, to.x),
            mix(self.y, to.y),
            mix(self.w, to.w),
            mix(self.h, to.h),
        )
    }
}

/// A picture, premultiplied like the canvas.
#[derive(Default)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Image {
    /// Takes pixels as a system's file browser hands them out. Pictures without
    /// transparency often come with an alpha of zero throughout.
    pub fn from_shell(w: usize, h: usize, mut px: Vec<u32>) -> Self {
        if px.iter().all(|p| p >> 24 == 0) {
            px.iter_mut().for_each(|p| *p |= 0xff00_0000);
        }
        for p in &mut px {
            // More colour than alpha would overflow when it is blended.
            let a = *p >> 24;
            let limit = |s: u32| (*p >> s & 255).min(a) << s;
            *p = a << 24 | limit(16) | limit(8) | limit(0);
        }
        Self { w, h, px }
    }

    /// The picture without the empty space around it, as a square. Apps often come with
    /// a small icon in the middle of a large nothing.
    pub fn trimmed(self) -> Self {
        let solid = |x: usize, y: usize| self.px[y * self.w + x] >> 24 > 24;
        let rows: Vec<usize> = (0..self.h)
            .filter(|y| (0..self.w).any(|x| solid(x, *y)))
            .collect();
        let columns: Vec<usize> = (0..self.w)
            .filter(|x| (0..self.h).any(|y| solid(*x, y)))
            .collect();
        let (Some((top, bottom)), Some((left, right))) = (ends(&rows), ends(&columns)) else {
            return self;
        };
        let (w, h) = (right - left + 1, bottom - top + 1);
        let side = w.max(h);
        let (dx, dy) = ((side - w) / 2, (side - h) / 2);
        let mut px = vec![0; side * side];
        for y in 0..h {
            let from = (top + y) * self.w + left;
            let to = (dy + y) * side + dx;
            px[to..to + w].copy_from_slice(&self.px[from..from + w]);
        }
        Self { w: side, h: side, px }
    }

    /// Whether it is filled up to all corners and sides.
    pub fn is_square(&self) -> bool {
        let (w, h) = (self.w, self.h);
        let at = |side: usize| [side / 24, side / 2, side - 1 - side / 24];
        let solid = |x: usize, y: usize| self.px[y * w + x] >> 24 > 200;
        w > 0 && h > 0 && at(w).iter().all(|x| at(h).iter().all(|y| solid(*x, *y)))
    }

    /// The picture without the plain square that some apps put behind their logo. Only
    /// white, grey and black go, because a colored square mostly is the logo. What is
    /// enclosed by the logo stays. So does everything if the rest would be hard to see
    /// on the island.
    pub fn bare(mut self) -> Self {
        const NEAR: u32 = 10;
        const FAR: u32 = 90;
        let (w, h) = (self.w, self.h);
        if w < 8 || h < 8 {
            return self;
        }
        let parts = |p: u32| [p >> 16 & 255, p >> 8 & 255, p & 255];
        // Its corners may be round, so look at the middle of each side.
        let sides = [w / 2, (h - 1) * w + w / 2, h / 2 * w, h / 2 * w + w - 1];
        let ground = self.px[sides[0]];
        let off = |p: u32| {
            let (a, b) = (parts(p), parts(ground));
            (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
        };
        let [red, green, blue] = parts(ground);
        let plain = red.max(green).max(blue) - red.min(green).min(blue) <= 12;
        let solid = |p: u32| p >> 24 > 250;
        if !plain
            || !sides
                .iter()
                .all(|i| solid(self.px[*i]) && off(self.px[*i]) <= NEAR)
        {
            return self;
        }
        // From the edges inwards, as far as it goes on.
        let edge = |i: &usize| [0, w - 1].contains(&(i % w)) || [0, h - 1].contains(&(i / w));
        let mut open: Vec<usize> = (0..w * h).filter(edge).collect();
        let mut gone = vec![false; w * h];
        while let Some(i) = open.pop() {
            if gone[i] || (solid(self.px[i]) && off(self.px[i]) > NEAR) {
                continue;
            }
            gone[i] = true;
            let (x, y) = (i % w, i / w);
            open.extend((x > 0).then(|| i - 1));
            open.extend((x + 1 < w).then_some(i + 1));
            open.extend((y > 0).then(|| i - w));
            open.extend((y + 1 < h).then_some(i + w));
        }
        let mut px = vec![0; w * h];
        let (mut left, mut bright) = (0, 0);
        for i in (0..w * h).filter(|i| !gone[*i]) {
            let (x, y) = (i % w, i / w);
            let near = [
                x > 0 && gone[i - 1],
                x + 1 < w && gone[i + 1],
                y > 0 && gone[i - w],
                y + 1 < h && gone[i + w],
            ];
            px[i] = self.px[i];
            if near.contains(&true) && off(px[i]) < FAR {
                // A mix of the logo and what was behind it.
                let a = 255 * off(px[i]) / FAR;
                let own = |at: usize| {
                    let behind = parts(ground)[at] * (255 - a) / 255;
                    parts(px[i])[at].saturating_sub(behind).min(a)
                };
                px[i] = a << 24 | own(0) << 16 | own(1) << 8 | own(2);
            }
            left += 1;
            let [red, green, blue] = parts(self.px[i]);
            bright += usize::from(red.max(green).max(blue) > 110);
        }
        if left * 20 > w * h && bright * 3 > left {
            self.px = px;
        }
        self
    }

    /// The middle of the picture as a square of at most this size.
    pub fn shrunk(self, side: usize) -> Self {
        let short = self.w.min(self.h);
        if short == 0 || (short <= side && self.w == self.h) {
            return self;
        }
        let side = side.min(short);
        let (left, top) = ((self.w - short) / 2, (self.h - short) / 2);
        let part = |i: usize| i * short / side..((i + 1) * short).div_ceil(side);
        let average = |i: usize| {
            let (columns, rows) = (part(i % side), part(i / side));
            let count = (columns.len() * rows.len()) as u32;
            let mut sum = [count / 2; 4];
            for y in rows {
                for x in columns.clone() {
                    let p = self.px[(top + y) * self.w + left + x];
                    sum.iter_mut()
                        .zip(p.to_le_bytes())
                        .for_each(|(s, b)| *s += b as u32);
                }
            }
            u32::from_le_bytes(sum.map(|s| (s / count) as u8))
        };
        let px = (0..side * side).map(average).collect();
        Self { w: side, h: side, px }
    }

    /// Cuts a square picture to a circle.
    pub fn round(mut self) -> Self {
        let r = Rect::new(0.0, 0.0, self.w as f32, self.h as f32);
        for (i, p) in self.px.iter_mut().enumerate() {
            let (x, y) = ((i % self.w) as f32 + 0.5, (i / self.w) as f32 + 0.5);
            let cover = coverage(rounded_distance(r, r.w / 2.0, x, y));
            *p = mul(*p, byte(cover));
        }
        self
    }

    /// The same for equal pictures.
    pub fn number(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self.w, &self.px).hash(&mut hasher);
        hasher.finish()
    }

    pub fn opaque(&self) -> bool {
        self.px.iter().all(|p| p >> 24 == 255)
    }
}

fn ends(all: &[usize]) -> Option<(usize, usize)> {
    Some((*all.first()?, *all.last()?))
}

/// How much of each pixel a piece of text covers.
#[derive(Default)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub a: Vec<u8>,
}

pub struct Canvas<'a> {
    pub w: usize,
    pub h: usize,
    pub px: &'a mut [u32],
    /// The columns and rows that may change. Everything else stays as it is.
    clip: (Range<usize>, Range<usize>),
}

/// Multiplies all four channels by a/255, two at a time.
fn mul(c: u32, a: u32) -> u32 {
    let rb = (c & 0x00ff_00ff) * a + 0x0080_0080;
    let ag = ((c >> 8) & 0x00ff_00ff) * a + 0x0080_0080;
    let rb = ((rb + ((rb >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff;
    let ag = (ag + ((ag >> 8) & 0x00ff_00ff)) & 0xff00_ff00;
    rb | ag
}

fn add(a: u32, b: u32) -> u32 {
    let mut out = 0;
    for shift in [0, 8, 16, 24] {
        out |= (((a >> shift) & 255) + ((b >> shift) & 255)).min(255) << shift;
    }
    out
}

fn byte(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32
}

fn coverage(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}

/// Signed distance to a rounded rectangle. Corners are "continuous": they start
/// to bend earlier and more gently than a circle, unless the whole side is round.
fn rounded_distance(r: Rect, radius: f32, x: f32, y: f32) -> f32 {
    let half = r.w.min(r.h) / 2.0;
    let round = radius >= half * 0.9;
    let radius = if round {
        radius.min(half)
    } else {
        (radius * 1.25).min(half)
    };
    let qx = (x - (r.x + r.w / 2.0)).abs() - r.w / 2.0 + radius;
    let qy = (y - (r.y + r.h / 2.0)).abs() - r.h / 2.0 + radius;
    if qx <= 0.0 || qy <= 0.0 {
        return qx.max(qy) - radius;
    }
    let corner = if round {
        qx.hypot(qy)
    } else {
        (qx.powf(2.6) + qy.powf(2.6)).powf(1.0 / 2.6)
    };
    corner - radius
}

fn segment_distance(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let along = ((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6);
    let along = along.clamp(0.0, 1.0);
    (x - a.0 - dx * along).hypot(y - a.1 - dy * along)
}

/// The island's outline: flat against the top of the screen, which it flows into
/// with a small inward curve on both sides. Or, floating, round all the way.
#[derive(Clone, Copy)]
pub struct Panel {
    pub floating: bool,
    pub body: Rect,
    pub radius: f32,
    pub flare: f32,
}

impl Panel {
    fn distance(&self, x: f32, y: f32) -> f32 {
        let b = self.body;
        if self.floating {
            return rounded_distance(b, self.radius, x, y);
        }
        // The body reaches above the screen, so its top corners never show.
        let up = b.h + self.radius * 3.0;
        let body = rounded_distance(Rect::new(b.x, b.y - up, b.w, b.h + up), self.radius, x, y);
        // How far outside the nearest side the point is.
        let side = (b.x - x).max(x - b.x - b.w);
        if side <= -1.0 || y >= self.flare {
            return body;
        }
        body.min(if side < self.flare {
            self.flare - (self.flare - side).hypot(self.flare - y)
        } else {
            (side - self.flare).hypot(y.max(0.0))
        })
    }
}

impl<'a> Canvas<'a> {
    pub fn new(w: usize, h: usize, px: &'a mut [u32]) -> Self {
        let clip = (0..w, 0..h);
        Self { w, h, px, clip }
    }

    /// Limits all drawing to the pixels that `r` touches.
    pub fn limit(&mut self, r: Rect) {
        let part = |from: f32, length: f32, end: usize| {
            let clamp = |v: f32| (v.max(0.0) as usize).min(end);
            clamp(from.floor())..clamp((from + length).ceil())
        };
        self.clip = (part(r.x, r.w, self.w), part(r.y, r.h, self.h));
    }

    /// Left, top, right and bottom of the pixels that may change.
    pub fn limits(&self) -> [usize; 4] {
        let (x, y) = &self.clip;
        [x.start, y.start, x.end, y.end]
    }

    pub fn clear(&mut self) {
        for y in self.clip.1.clone() {
            self.px[y * self.w..][self.clip.0.clone()].fill(0);
        }
    }

    fn blend(&mut self, x: usize, y: usize, color: u32, cover: f32) {
        let a = byte(cover);
        if a == 0 {
            return;
        }
        let src = mul(color, a);
        let dst = &mut self.px[y * self.w + x];
        *dst = src + mul(*dst, 255 - (src >> 24));
    }

    /// Calls `color` with the centre of every pixel the rectangle touches.
    fn paint(&mut self, r: Rect, color: impl Fn(f32, f32) -> (u32, f32)) {
        let (columns, rows) = self.clip.clone();
        let x0 = ((r.x - 1.0).max(0.0) as usize).max(columns.start);
        let y0 = ((r.y - 1.0).max(0.0) as usize).max(rows.start);
        let x1 = ((r.x + r.w + 1.0).ceil().max(0.0) as usize).min(columns.end);
        let y1 = ((r.y + r.h + 1.0).ceil().max(0.0) as usize).min(rows.end);
        for y in y0..y1 {
            for x in x0..x1 {
                let (c, cover) = color(x as f32 + 0.5, y as f32 + 0.5);
                self.blend(x, y, c, cover);
            }
        }
    }

    pub fn fill(&mut self, r: Rect, radius: f32, color: u32, alpha: f32) {
        self.paint(r, |x, y| {
            (color, alpha * coverage(rounded_distance(r, radius, x, y)))
        });
    }

    /// The outline of a rounded rectangle, drawn inside its edge.
    pub fn outline(&mut self, r: Rect, radius: f32, width: f32, color: u32, alpha: f32) {
        self.paint(r, |x, y| {
            let d = rounded_distance(r, radius, x, y);
            (color, alpha * coverage((d + width / 2.0).abs() - width / 2.0))
        });
    }

    /// A line with round ends.
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: u32, alpha: f32) {
        let r = width / 2.0;
        let (x, y) = (a.0.min(b.0) - r, a.1.min(b.1) - r);
        let bounds = Rect::new(x, y, a.0.max(b.0) + r - x, a.1.max(b.1) + r - y);
        self.paint(bounds, |x, y| {
            (color, alpha * coverage(segment_distance(x, y, a, b) - r))
        });
    }

    /// Part of a ring, clockwise from the top. `share` is 0 to 1.
    pub fn arc(&mut self, center: (f32, f32), radius: f32, width: f32, share: f32, color: u32, alpha: f32) {
        let r = radius + width;
        self.paint(Rect::new(center.0 - r, center.1 - r, r * 2.0, r * 2.0), |x, y| {
            let (dx, dy) = (x - center.0, y - center.1);
            let ring = (dx.hypot(dy) - radius).abs() - width / 2.0;
            let turn = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
            let past = if share >= 1.0 {
                -1.0
            } else {
                (turn - share * std::f32::consts::TAU) * radius
            };
            (color, alpha * coverage(ring.max(past)))
        });
    }

    /// Fills a convex polygon given clockwise (with y pointing down), grown by
    /// `round` so that its corners are round.
    pub fn polygon(&mut self, points: &[(f32, f32)], round: f32, color: u32, alpha: f32) {
        let mut bounds = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in points {
            bounds = (
                bounds.0.min(p.0),
                bounds.1.min(p.1),
                bounds.2.max(p.0),
                bounds.3.max(p.1),
            );
        }
        let (x, y) = (bounds.0 - round, bounds.1 - round);
        self.paint(
            Rect::new(x, y, bounds.2 + round - x, bounds.3 + round - y),
            |x, y| {
                let (mut inside, mut nearest) = (true, f32::MAX);
                for (i, a) in points.iter().enumerate() {
                    let b = points[(i + 1) % points.len()];
                    inside &= (x - a.0) * (b.1 - a.1) <= (y - a.1) * (b.0 - a.0);
                    nearest = nearest.min(segment_distance(x, y, *a, b));
                }
                (
                    color,
                    alpha * coverage(if inside { -nearest } else { nearest } - round),
                )
            },
        );
    }

    /// Draws the picture to cover `r`, cropping whichever side is too long.
    pub fn image(&mut self, img: &Image, r: Rect, radius: f32, alpha: f32) {
        if img.w == 0 || img.h == 0 {
            return;
        }
        let step = (img.w as f32 / r.w).min(img.h as f32 / r.h);
        let ox = (img.w as f32 - r.w * step) / 2.0;
        let oy = (img.h as f32 - r.h * step) / 2.0;
        self.paint(r, |x, y| {
            let cover = coverage(rounded_distance(r, radius, x, y));
            if cover == 0.0 {
                return (0, 0.0);
            }
            // Nine samples a pixel keep small covers smooth.
            let mut sum = [0u32; 4];
            for j in 0..3 {
                for i in 0..3 {
                    let sx = ox + (x - r.x + (i as f32 - 1.0) / 3.0) * step;
                    let sy = oy + (y - r.y + (j as f32 - 1.0) / 3.0) * step;
                    let sx = (sx.max(0.0) as usize).min(img.w - 1);
                    let sy = (sy.max(0.0) as usize).min(img.h - 1);
                    for (total, byte) in sum.iter_mut().zip(img.px[sy * img.w + sx].to_le_bytes()) {
                        *total += byte as u32;
                    }
                }
            }
            (u32::from_le_bytes(sum.map(|v| (v / 9) as u8)), alpha * cover)
        });
    }

    pub fn mask(&mut self, m: &Mask, x: f32, y: f32, color: u32, alpha: f32) {
        // Half a pixel always goes the same way, whatever the last bits of `x` are.
        // Otherwise a line of text would jump between two frames.
        let whole = |v: f32| (v - 0.01).round() as i32;
        let (x, y) = (whole(x), whole(y));
        let (columns, rows) = self.clip.clone();
        // The part of the mask that lands inside the clip.
        let part = |at: i32, length: usize, clip: Range<usize>| {
            let from = (clip.start as i32 - at).max(0) as usize;
            let to = (clip.end as i32 - at).clamp(0, length as i32) as usize;
            from..to
        };
        for my in part(y, m.h, rows) {
            for mx in part(x, m.w, columns.clone()) {
                let cover = m.a[my * m.w + mx] as f32 / 255.0;
                let at = ((x + mx as i32) as usize, (y + my as i32) as usize);
                self.blend(at.0, at.1, color, alpha * cover);
            }
        }
    }

    /// Adds a layer, scaled about the middle of the top edge. Two layers whose shares
    /// add up to one cross over without the parts they have in common ever dimming.
    pub fn add_layer(&mut self, layer: &Image, zoom: f32, share: f32) {
        let share = byte(share);
        if share == 0 || layer.w == 0 {
            return;
        }
        let exact = (zoom - 1.0).abs() < 1e-3;
        let (mid, layer_mid) = (self.w as f32 / 2.0, layer.w as f32 / 2.0);
        let at = |x: i32, y: i32| {
            let inside = x >= 0 && y >= 0 && (x as usize) < layer.w && (y as usize) < layer.h;
            if inside {
                layer.px[y as usize * layer.w + x as usize]
            } else {
                0
            }
        };
        for y in 0..self.h {
            let sy = (y as f32 + 0.5) / zoom - 0.5;
            if sy >= layer.h as f32 {
                break;
            }
            let (y0, fy) = (sy.floor(), ((sy - sy.floor()) * 255.0) as u32);
            for x in 0..self.w {
                let sx = (x as f32 + 0.5 - mid) / zoom + layer_mid - 0.5;
                let x0 = sx.floor();
                let (ix, iy) = (x0 as i32, y0 as i32);
                let c = if exact {
                    at(sx.round() as i32, y as i32)
                } else {
                    let four = [at(ix, iy), at(ix + 1, iy), at(ix, iy + 1), at(ix + 1, iy + 1)];
                    if four == [four[0]; 4] {
                        four[0]
                    } else {
                        let fx = ((sx - x0) * 255.0) as u32;
                        let mix = |a, b, f| mul(a, 255 - f) + mul(b, f);
                        mix(mix(four[0], four[1], fx), mix(four[2], four[3], fx), fy)
                    }
                };
                if c != 0 {
                    let out = &mut self.px[y * self.w + x];
                    *out = add(*out, mul(c, share));
                }
            }
        }
    }

    /// Puts the ground behind what is drawn, cuts both to the panel, and adds a
    /// hairline so that the edge reads on dark windows, and a soft shadow for light
    /// ones. `lift`, for the shadow, and `line` are 0 to 1.
    pub fn cut(&mut self, p: Panel, ground: &Ground, scale: f32, lift: f32, line: f32) {
        let reach = SHADOW * scale;
        let drop = 5.0 * scale;
        let (left, right, bottom) = (p.body.x, p.body.x + p.body.w, p.body.y + p.body.h);
        let below = Panel {
            body: Rect {
                y: p.body.y + drop,
                ..p.body
            },
            flare: 0.0,
            ..p
        };
        let calm = p.radius * 1.3 + 2.0;
        // Where the sides are straight, and where a row can be inside at all.
        let straight = if p.floating {
            p.body.y + calm..bottom - calm
        } else {
            p.flare..bottom - calm
        };
        let inner = if p.floating { p.body.y + 3.0 } else { 0.0 }..bottom - 3.0;
        let (columns, rows) = self.clip.clone();
        let mut ground = GroundRow::new(ground, columns.clone());
        for y in rows {
            let fy = y as f32 + 0.5;
            // Beside the corners the edge zone is wide, elsewhere it is thin.
            let zone = if straight.contains(&fy) { 3.0 } else { calm };
            let deep = if inner.contains(&fy) {
                left + zone..right - zone
            } else {
                0.0..0.0
            };
            ground.move_to(fy, &p.body);
            for x in columns.clone() {
                let fx = x as f32 + 0.5;
                let out = &mut self.px[y * self.w + x];
                let fill = |c: u32| match c >> 24 {
                    255 => c,
                    a => c + mul(ground.at(x), 255 - a),
                };
                if deep.contains(&fx) {
                    *out = fill(*out);
                    continue;
                }
                if fx < left - p.flare - reach || fx > right + p.flare + reach || fy > bottom + drop + reach {
                    *out = 0;
                    continue;
                }
                let d = p.distance(fx, fy);
                if d < -2.0 {
                    *out = fill(*out);
                    continue;
                }
                let mut inside = 0;
                if d < 0.5 {
                    let line = line * coverage((d + 0.5).abs() - 0.5);
                    inside = mul(add(fill(*out), mul(0x00ff_ffff, byte(line))), byte(coverage(d)));
                }
                let far = (1.0 - below.distance(fx, fy).max(0.0) / reach).clamp(0.0, 1.0);
                let shade = byte(0.28 * lift * far * far) << 24;
                *out = inside + mul(shade, 255 - (inside >> 24));
            }
        }
    }
}

/// What the island is made of: a colour that may change toward the bottom, or a
/// picture stretched over a part of the canvas.
pub struct Ground<'a> {
    pub top: u32,
    pub bottom: u32,
    pub image: Option<(&'a Image, Rect)>,
}

/// One row of the ground, prepared so that a pixel costs little.
struct GroundRow<'a> {
    ground: &'a Ground<'a>,
    color: u32,
    /// The picture's pixels at this height.
    line: Vec<u32>,
    /// For each column of the canvas from `first` on: the picture's column to its
    /// left, and the share of the one after it.
    columns: Vec<(u16, u8)>,
    first: usize,
}

impl<'a> GroundRow<'a> {
    fn new(ground: &'a Ground<'a>, columns: Range<usize>) -> Self {
        let first = columns.start;
        let columns = ground.image.map_or(Vec::new(), |(image, r)| {
            let last = image.w.saturating_sub(1) as f32;
            let place = |x: usize| {
                let at = ((x as f32 + 0.5 - r.x) / r.w * image.w as f32 - 0.5).clamp(0.0, last);
                (at as u16, byte(at.fract()) as u8)
            };
            columns.map(place).collect()
        });
        Self {
            ground,
            color: 0,
            line: Vec::new(),
            columns,
            first,
        }
    }

    fn move_to(&mut self, y: f32, body: &Rect) {
        let Ground { top, bottom, image } = self.ground;
        self.color = mix(*top, *bottom, byte((y - body.y) / body.h));
        self.line.clear();
        if let Some((image, r)) = image.filter(|(i, _)| i.w > 0 && i.h > 0) {
            let at = ((y - r.y) / r.h * image.h as f32 - 0.5).clamp(0.0, image.h as f32 - 1.0);
            let row = |i: usize| &image.px[i.min(image.h - 1) * image.w..][..image.w];
            let (a, b, down) = (row(at as usize), row(at as usize + 1), byte(at.fract()));
            self.line.extend(a.iter().zip(b).map(|(a, b)| mix(*a, *b, down)));
            // So that the last pixel has one after it.
            self.line.extend_from_within(image.w - 1..);
        }
    }

    fn at(&self, x: usize) -> u32 {
        if self.line.is_empty() {
            return self.color;
        }
        let (column, share) = self.columns[x - self.first];
        let column = column as usize;
        mix(self.line[column], self.line[column + 1], share as u32)
    }
}

/// From `a` to `b` as `t` goes from 0 to 255.
fn mix(a: u32, b: u32, t: u32) -> u32 {
    if a == b {
        a
    } else {
        // Never overflows: both parts are largest when a and b are 255, and then exact.
        mul(a, 255 - t) + mul(b, t)
    }
}

/// How far the shadow reaches, in logical units.
pub const SHADOW: f32 = 18.0;

impl Image {
    /// The average of each block of `n` by `n` pixels, for blurring cheaply.
    pub fn shrink(&self, n: usize) -> Self {
        let n = n.max(1);
        let (w, h) = (self.w / n, self.h / n);
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0u32; 3];
                for row in self.px[y * n * self.w..].chunks(self.w).take(n) {
                    for p in &row[x * n..][..n] {
                        sum[0] += p >> 16 & 255;
                        sum[1] += p >> 8 & 255;
                        sum[2] += p & 255;
                    }
                }
                let c = sum.map(|v| v / (n * n) as u32);
                px.push(0xff00_0000 | c[0] << 16 | c[1] << 8 | c[2]);
            }
        }
        Self { w, h, px }
    }

    /// The middle of the picture, cut to the proportions of `size`.
    pub fn covering(&self, size: (f32, f32)) -> Self {
        let scale = (self.w as f32 / size.0).min(self.h as f32 / size.1);
        let (w, h) = ((size.0 * scale) as usize, (size.1 * scale) as usize);
        let (x, y) = ((self.w - w) / 2, (self.h - h) / 2);
        let rows = (y..y + h).flat_map(|row| &self.px[row * self.w + x..][..w]);
        Self {
            w,
            h,
            px: rows.copied().collect(),
        }
    }

    /// The picture with `n` more pixels on every side, repeating its edge.
    pub fn padded(&self, n: usize) -> Self {
        if self.px.is_empty() {
            return Self::default();
        }
        let (w, h) = (self.w + n * 2, self.h + n * 2);
        let inner = |v: usize, size: usize| v.saturating_sub(n).min(size - 1);
        let at = |i: usize| self.px[inner(i / w, self.h) * self.w + inner(i % w, self.w)];
        let px = (0..w * h).map(at).collect();
        Self { w, h, px }
    }

    /// The picture without `n` pixels on every side.
    pub fn inset(&self, n: usize) -> Self {
        let (w, h) = (self.w.saturating_sub(n * 2), self.h.saturating_sub(n * 2));
        let px = (0..w * h).map(|i| self.px[(i / w + n) * self.w + i % w + n]);
        Self {
            w,
            h,
            px: px.collect(),
        }
    }

    /// Averages every pixel with its neighbours up to `r` away, in both directions.
    pub fn blur(&mut self, r: usize) {
        if r == 0 || self.w == 0 {
            return;
        }
        let (w, h) = (self.w, self.h);
        let mut line = Vec::with_capacity(w);
        for row in self.px.chunks_exact_mut(w) {
            // Much of a layer is empty.
            if row.iter().any(|p| *p != row[0]) {
                line.clear();
                line.extend_from_slice(row);
                blur_row(row, &line, r);
            }
        }
        // Down the columns, but a whole row at a time, which is how memory is read
        // fastest. All four channels share one sum, since none can overflow the next.
        let share = 65536 / (2 * r as u32 + 1);
        let split = |p: u32| (p & 0x00ff_00ff) as u64 | ((p >> 8 & 0x00ff_00ff) as u64) << 32;
        let mut sums = vec![0u64; w];
        // The last r + 1 rows as they were before blurring.
        let mut past = vec![0u32; w * (r + 1)];
        for y in 0..r.min(h) {
            for (sum, p) in sums.iter_mut().zip(&self.px[y * w..][..w]) {
                *sum += split(*p);
            }
        }
        for y in 0..h {
            if y + r < h {
                for (sum, p) in sums.iter_mut().zip(&self.px[(y + r) * w..][..w]) {
                    *sum += split(*p);
                }
            }
            let slot = &mut past[y % (r + 1) * w..][..w];
            if y > r {
                for (sum, p) in sums.iter_mut().zip(slot.iter()) {
                    *sum -= split(*p);
                }
            }
            let row = &mut self.px[y * w..][..w];
            slot.copy_from_slice(row);
            for (p, sum) in row.iter_mut().zip(&sums) {
                let part = |v: u64| ((v as u32 & 0xffff) * share + 0x8000) >> 16;
                *p = part(sum >> 48) << 24 | part(sum >> 16) << 16 | part(sum >> 32) << 8 | part(*sum);
            }
        }
    }

    /// A colour that stands for the picture, bright enough to read on black.
    pub fn accent(&self) -> u32 {
        let mut sum = [0.0f32; 3];
        let mut total = 0.0;
        for p in self.px.iter().step_by(7) {
            let c = [16, 8, 0].map(|s| ((p >> s) & 255) as f32);
            let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
            // Colourful pixels say more than grey ones.
            let weight = 1.0 + (max - min) * (max - min) / 200.0;
            total += weight;
            for i in 0..3 {
                sum[i] += c[i] * weight;
            }
        }
        let c = sum.map(|v| v / total.max(1.0));
        let max = c[0].max(c[1]).max(c[2]).max(1.0);
        let lift = |v: f32| {
            let v = v * 235.0 / max;
            // Deep blues and reds stay legible with a little white.
            (v + (255.0 - v) * 0.22) as u32
        };
        0xff00_0000 | lift(c[0]) << 16 | lift(c[1]) << 8 | lift(c[2])
    }
}

fn blur_row(out: &mut [u32], row: &[u32], r: usize) {
    let share = 65536 / (2 * r as u32 + 1);
    let split = |p: u32| [p >> 24, (p >> 16) & 255, (p >> 8) & 255, p & 255];
    let mut sum = [0u32; 4];
    for p in &row[..r.min(row.len())] {
        let c = split(*p);
        (0..4).for_each(|k| sum[k] += c[k]);
    }
    for (i, out) in out.iter_mut().enumerate() {
        if let Some(p) = row.get(i + r) {
            let c = split(*p);
            (0..4).for_each(|k| sum[k] += c[k]);
        }
        if i > r {
            let c = split(row[i - r - 1]);
            (0..4).for_each(|k| sum[k] -= c[k]);
        }
        let c = sum.map(|v| (v * share + 0x8000) >> 16);
        *out = c[0] << 24 | c[1] << 16 | c[2] << 8 | c[3];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_canvas(w: usize, h: usize, f: impl FnOnce(&mut Canvas)) -> Vec<u32> {
        let mut px = vec![0; w * h];
        f(&mut Canvas::new(w, h, &mut px));
        px
    }

    #[test]
    fn a_logo_loses_the_square_behind_it() {
        let logo = |ground: u32, ink: u32| {
            let mut px = vec![ground; 40 * 40];
            (10..30).for_each(|y| px[y * 40 + 10..y * 40 + 30].fill(ink));
            (16..24).for_each(|y| px[y * 40 + 16..y * 40 + 24].fill(ground));
            Image { w: 40, h: 40, px }.bare().px
        };
        let square = |ground| logo(ground, 0xff20_c060);
        let full = |px| Image { w: 40, h: 40, px }.is_square();
        assert!(full(square(0xffaa_0000)) && !full(square(0xffff_ffff)));
        let at = |x: usize, y: usize| y * 40 + x;
        let (white, green) = (0xffff_ffff, 0xff20_c060);
        let px = logo(white, green);
        assert_eq!(
            [px[0], px[at(12, 12)], px[at(20, 20)]],
            [0, green, white],
            "not what is inside"
        );
        assert_eq!(logo(0xff00_0000, green)[0], 0);
        assert_eq!(logo(green, white)[0], green, "a colored square is the logo");
        assert_eq!(logo(white, 0xff10_1010)[0], white, "black would not be seen");
    }

    #[test]
    fn an_icon_loses_its_empty_edge_and_a_photo_its_corners() {
        let mut px = vec![0; 40 * 40];
        (12..20).for_each(|y| px[y * 40 + 10..y * 40 + 26].fill(0xffff_0000));
        let icon = Image { w: 40, h: 40, px }.trimmed();
        assert_eq!((icon.w, icon.h), (16, 16), "as wide as what is in it");
        assert_eq!(
            [icon.px[0], icon.px[4 * 16]],
            [0, 0xffff_0000],
            "and in the middle"
        );
        let icon = icon.shrunk(8);
        assert_eq!((icon.w, icon.px[0], icon.px[3 * 8 + 3]), (8, 0, 0xffff_0000));
        let empty = Image {
            w: 3,
            h: 3,
            px: vec![0; 9],
        }
        .trimmed();
        assert_eq!(empty.w, 3);

        let photo = Image {
            w: 30,
            h: 20,
            px: vec![0xff11_2233; 600],
        };
        let photo = photo.shrunk(72);
        assert_eq!((photo.w, photo.h), (20, 20), "never larger than it came");
        let photo = photo.round();
        assert_eq!((photo.px[0], photo.px[10 * 20 + 10]), (0, 0xff11_2233));
    }

    #[test]
    fn multiplying_is_exact_at_the_ends() {
        assert_eq!(mul(0xff12_34ab, 255), 0xff12_34ab);
        assert_eq!(mul(0xff12_34ab, 0), 0);
        assert_eq!(mul(0xffff_ffff, 128), 0x8080_8080);
        assert_eq!(add(0xff80_0010, 0xff90_0010), 0xffff_0020);
    }

    #[test]
    fn shapes_fill_inside_and_leave_outside_alone() {
        let px = on_canvas(20, 20, |c| {
            c.fill(Rect::new(5.0, 5.0, 10.0, 10.0), 3.0, 0xffff_ffff, 1.0);
            c.polygon(&[(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)], 0.0, 0xffff_0000, 1.0);
        });
        assert_eq!(px[10 * 20 + 10], 0xffff_ffff);
        assert_eq!(px[20], 0xffff_0000);
        assert_eq!(px[19 * 20 + 19], 0);
        assert!(px[5 * 20 + 5] >> 24 < 200, "the corner is rounded");
    }

    #[test]
    fn crossing_over_identical_layers_changes_nothing() {
        let layer = Image {
            w: 8,
            h: 4,
            px: (0..32).map(|i| 0xff00_0000 | (i * 0x0007_0503)).collect(),
        };
        for share in [0.0, 0.3, 0.5, 1.0] {
            let px = on_canvas(8, 4, |c| {
                c.px.fill(0xff00_0000);
                c.add_layer(&layer, 1.0, share);
                c.add_layer(&layer, 1.0, 1.0 - share);
            });
            for (a, b) in px.iter().zip(&layer.px) {
                for s in [0, 8, 16, 24] {
                    assert!((a >> s & 255).abs_diff(b >> s & 255) <= 1);
                }
            }
        }
    }

    #[test]
    fn the_panel_flares_at_the_top_and_rounds_at_the_bottom() {
        let p = Panel {
            floating: false,
            body: Rect::new(20.0, 0.0, 60.0, 30.0),
            radius: 12.0,
            flare: 10.0,
        };
        assert!(p.distance(50.0, 10.0) < -2.0);
        assert!(p.distance(18.0, 0.5) < 0.0, "the flare reaches past the side");
        assert!(p.distance(12.0, 8.0) > 0.0);
        assert!(p.distance(21.0, 29.0) > 0.0);
        assert!(p.distance(50.0, 31.0) > 0.0);
    }

    #[test]
    fn shrinking_averages_and_padding_comes_off_again() {
        let img = Image {
            w: 5,
            h: 4,
            px: (0..20)
                .map(|i| if i % 5 < 2 { 0xff00_0010 } else { 0xff20_0000 })
                .collect(),
        };
        let small = img.shrink(2);
        assert_eq!((small.w, small.h), (2, 2));
        assert_eq!(small.px, [0xff00_0010, 0xff20_0000, 0xff00_0010, 0xff20_0000]);
        let wide = small.padded(3);
        assert_eq!((wide.w, wide.px[0], wide.px[7]), (8, small.px[0], small.px[1]));
        assert_eq!(wide.inset(3).px, small.px);
    }

    #[test]
    fn blurring_keeps_flat_areas() {
        let mut img = Image {
            w: 40,
            h: 40,
            px: vec![0xff00_0000; 1600],
        };
        img.px[20 * 40 + 20] = 0xffff_ffff;
        img.blur(2);
        assert_eq!(img.px[5 * 40 + 5], 0xff00_0000);
        for at in [20 * 40 + 20, 18 * 40 + 18, 22 * 40 + 22] {
            let c = img.px[at];
            assert!(
                [c >> 16 & 255, c >> 8 & 255, c & 255]
                    .iter()
                    .all(|v| (9..=10).contains(v))
            );
        }
        assert_eq!(img.px[23 * 40 + 20], 0xff00_0000);
    }
}
