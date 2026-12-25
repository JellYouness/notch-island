//! A small software painter. Pixels are premultiplied 0xAARRGGBB, which is what
//! a layered window on Windows and a CGImage on macOS both accept.

#[derive(Clone, Copy, Debug, PartialEq)]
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

    pub fn scaled(&self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.w * s, self.h * s)
    }
}

/// An opaque-or-transparent picture, premultiplied like the canvas.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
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
}

fn mul(c: u32, a: u32) -> u32 {
    // Multiplies all four channels by a/255, two at a time.
    let rb = (c & 0x00ff_00ff) * a + 0x0080_0080;
    let ag = ((c >> 8) & 0x00ff_00ff) * a + 0x0080_0080;
    let rb = ((rb + ((rb >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff;
    let ag = (ag + ((ag >> 8) & 0x00ff_00ff)) & 0xff00_ff00;
    rb | ag
}

fn coverage(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}

fn rounded_distance(r: Rect, radius: f32, x: f32, y: f32) -> f32 {
    let radius = radius.min(r.w / 2.0).min(r.h / 2.0);
    let qx = (x - (r.x + r.w / 2.0)).abs() - r.w / 2.0 + radius;
    let qy = (y - (r.y + r.h / 2.0)).abs() - r.h / 2.0 + radius;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

impl Canvas<'_> {
    pub fn clear(&mut self) {
        self.px.fill(0);
    }

    fn blend(&mut self, x: usize, y: usize, color: u32, cover: f32) {
        let a = (cover * 255.0 + 0.5) as u32;
        if a == 0 {
            return;
        }
        let src = mul(color, a);
        let dst = &mut self.px[y * self.w + x];
        *dst = src + mul(*dst, 255 - (src >> 24));
    }

    /// Calls `f` with the centre of every pixel the rectangle touches.
    fn paint(&mut self, r: Rect, color: impl Fn(f32, f32) -> (u32, f32)) {
        let x0 = (r.x - 1.0).max(0.0) as usize;
        let y0 = (r.y - 1.0).max(0.0) as usize;
        let x1 = ((r.x + r.w + 1.0).ceil().max(0.0) as usize).min(self.w);
        let y1 = ((r.y + r.h + 1.0).ceil().max(0.0) as usize).min(self.h);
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

    /// Fills a convex polygon given clockwise (with y pointing down).
    pub fn polygon(&mut self, points: &[(f32, f32)], color: u32, alpha: f32) {
        let min = |f: fn(&(f32, f32)) -> f32| points.iter().map(f).fold(f32::MAX, f32::min);
        let max = |f: fn(&(f32, f32)) -> f32| points.iter().map(f).fold(f32::MIN, f32::max);
        let (x0, y0) = (min(|p| p.0), min(|p| p.1));
        let bounds = Rect::new(x0, y0, max(|p| p.0) - x0, max(|p| p.1) - y0);
        self.paint(bounds, |x, y| {
            let mut distance = f32::MIN;
            for (i, a) in points.iter().enumerate() {
                let b = points[(i + 1) % points.len()];
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                distance = distance.max(((x - a.0) * dy - (y - a.1) * dx) / dx.hypot(dy));
            }
            (color, alpha * coverage(distance))
        });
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
        let (x, y) = (x.round() as i32, y.round() as i32);
        for my in 0..m.h {
            for mx in 0..m.w {
                let (px, py) = (x + mx as i32, y + my as i32);
                if px >= 0 && py >= 0 && (px as usize) < self.w && (py as usize) < self.h {
                    let cover = m.a[my * m.w + mx] as f32 / 255.0;
                    self.blend(px as usize, py as usize, color, alpha * cover);
                }
            }
        }
    }

    /// Erases everything outside the shape, so content can be drawn without clipping.
    pub fn keep_inside(&mut self, r: Rect, radius: f32) {
        for y in 0..self.h {
            for x in 0..self.w {
                let i = y * self.w + x;
                if self.px[i] != 0 {
                    let d = rounded_distance(r, radius, x as f32 + 0.5, y as f32 + 0.5);
                    self.px[i] = mul(self.px[i], (coverage(d) * 255.0 + 0.5) as u32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiplying_is_exact_at_the_ends() {
        assert_eq!(mul(0xff12_34ab, 255), 0xff12_34ab);
        assert_eq!(mul(0xff12_34ab, 0), 0);
        assert_eq!(mul(0xffff_ffff, 128), 0x8080_8080);
    }

    #[test]
    fn shapes_fill_inside_and_leave_outside_alone() {
        let mut px = vec![0; 400];
        let mut c = Canvas {
            w: 20,
            h: 20,
            px: &mut px,
        };
        c.fill(Rect::new(5.0, 5.0, 10.0, 10.0), 3.0, 0xffff_ffff, 1.0);
        c.polygon(&[(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)], 0xffff_0000, 1.0);
        assert_eq!(px[10 * 20 + 10], 0xffff_ffff);
        assert_eq!(px[0], 0xffff_0000);
        assert_eq!(px[19 * 20 + 19], 0);
        assert!(px[5 * 20 + 5] >> 24 < 200, "the corner is rounded");
    }
}
