//! Smooth, frame-rate independent animations (critically damped springs & easing).

/// Critically damped spring scalar for jitter-free UI transitions.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    pub const fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness,
            damping,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Advances the spring using semi-implicit Euler integration with clamped dt.
    /// Returns `true` if the spring is still animating.
    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0, 0.05);
        let diff = self.value - self.target;
        if diff.abs() < 0.001 && self.velocity.abs() < 0.001 {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }

        // Sub-step large deltas for rock-solid numerical stability on any refresh rate.
        let substeps = if dt > 0.016 { 2 } else { 1 };
        let h = dt / substeps as f32;
        for _ in 0..substeps {
            let accel = -self.stiffness * (self.value - self.target) - self.damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }

        if (self.value - self.target).abs() < 0.001 && self.velocity.abs() < 0.001 {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

/// Smooth exponential approach for hover/focus fades (never overshoots).
#[derive(Debug, Clone, Copy)]
pub struct SmoothValue {
    pub value: f32,
    pub target: f32,
    pub speed: f32,
}

impl SmoothValue {
    pub const fn new(initial: f32, speed: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            speed,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Returns `true` if still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0, 0.05);
        if (self.value - self.target).abs() < 0.002 {
            self.value = self.target;
            return false;
        }
        let factor = 1.0 - (-self.speed * dt).exp();
        self.value += (self.target - self.value) * factor;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_cleanly() {
        let mut s = Spring::new(0.0, 260.0, 32.0);
        s.set_target(1.0);
        let mut active = true;
        for _ in 0..240 {
            active = s.step(1.0 / 60.0);
            assert!(s.value.is_finite());
        }
        assert!(!active);
        assert!((s.value - 1.0).abs() < 0.002);
    }

    #[test]
    fn spring_handles_large_dt() {
        let mut s = Spring::new(0.0, 300.0, 34.0);
        s.set_target(200.0);
        for _ in 0..100 {
            s.step(0.05);
            assert!(s.value.is_finite());
        }
        assert!((s.value - 200.0).abs() < 0.5);
    }

    #[test]
    fn smooth_value_never_overshoots() {
        let mut v = SmoothValue::new(0.0, 14.0);
        v.set_target(1.0);
        for _ in 0..120 {
            v.step(1.0 / 120.0);
            assert!(v.value >= 0.0 && v.value <= 1.0);
        }
        assert!((v.value - 1.0).abs() < 0.01);
    }
}
