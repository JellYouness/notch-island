//! Springs, described the way Apple does: how long they take to respond and how
//! much they are damped. They keep their speed when the target changes, so an
//! interrupted movement bends instead of jumping.

#[derive(Clone, Copy, Debug)]
pub struct Feel {
    /// Roughly how long the movement takes, in seconds.
    pub response: f32,
    /// 1 stops without overshoot. Lower is bouncier.
    pub damping: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    speed: f32,
}

impl Spring {
    pub fn at(value: f32) -> Self {
        Self {
            value,
            target: value,
            speed: 0.0,
        }
    }

    /// Starts still at one value, on its way to another.
    pub fn between(value: f32, target: f32) -> Self {
        Self {
            target,
            ..Self::at(value)
        }
    }

    pub fn step(&mut self, feel: Feel, dt: f32) {
        let pull = (std::f32::consts::TAU / feel.response).powi(2);
        let drag = 2.0 * feel.damping * std::f32::consts::TAU / feel.response;
        // Small fixed steps give the same movement at every refresh rate.
        let steps = (dt * 480.0).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            self.speed += (pull * (self.target - self.value) - drag * self.speed) * h;
            self.value += self.speed * h;
        }
    }

    /// Whether what is left of the movement is too small to see.
    pub fn settled(&self, tolerance: f32) -> bool {
        (self.target - self.value).abs() < tolerance && self.speed.abs() < tolerance * 20.0
    }

    pub fn finish(&mut self) {
        *self = Self::at(self.target);
    }
}

/// Eases in and out between 0 and 1.
pub fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNCY: Feel = Feel {
        response: 0.4,
        damping: 0.78,
    };

    fn run(fps: f32, seconds: f32) -> (f32, f32) {
        let mut s = Spring::between(0.0, 100.0);
        let mut peak = 0.0f32;
        for _ in 0..(fps * seconds) as u32 {
            s.step(BOUNCY, 1.0 / fps);
            peak = peak.max(s.value);
        }
        (s.value, peak)
    }

    #[test]
    fn it_arrives_with_a_small_overshoot() {
        let (end, peak) = run(60.0, 1.0);
        assert!((end - 100.0).abs() < 0.1);
        assert!(peak > 100.5 && peak < 104.0, "{peak}");
    }

    #[test]
    fn it_moves_the_same_at_every_refresh_rate() {
        assert!((run(60.0, 0.2).0 - run(144.0, 0.2).0).abs() < 3.0);
    }
}
