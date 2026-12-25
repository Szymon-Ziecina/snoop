//! Time-based value animation, independent of the frame rate.

/// A cubic Bézier easing curve with a duration. The values match the Caelestia shell.
#[derive(Clone, Copy, Debug)]
pub struct Curve {
    points: [f64; 4],
    /// Duration in microseconds.
    duration: i64,
}

/// For position and size. Overshoots slightly on purpose.
pub const SPATIAL: Curve = Curve { points: [0.38, 1.21, 0.22, 1.00], duration: 500_000 };
/// For opacity.
pub const FADE: Curve = Curve { points: [0.20, 0.00, 0.00, 1.00], duration: 600_000 };
/// For the overlay after a selection.
pub const QUICK_FADE: Curve = Curve { points: [0.31, 0.94, 0.34, 1.00], duration: 150_000 };

impl Curve {
    fn axis(a: f64, b: f64, s: f64) -> f64 {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    }

    /// Progress at the relative time `t` (0 to 1). The result may overshoot 1.
    fn progress(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        // x(s) is monotonic, so it can be inverted by bisection.
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..40 {
            let middle = (low + high) / 2.0;
            if Self::axis(self.points[0], self.points[2], middle) < t { low = middle } else { high = middle }
        }
        Self::axis(self.points[1], self.points[3], (low + high) / 2.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct Run {
    from: f64,
    /// Monotonic time in microseconds.
    start: i64,
    curve: Curve,
}

/// An animated number.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimatedValue {
    target: f64,
    run: Option<Run>,
}

impl AnimatedValue {
    /// Changes the value without animating.
    pub fn set(&mut self, value: f64) {
        *self = Self { target: value, run: None };
    }

    /// Animates from the current value to a new target.
    pub fn animate_to(&mut self, target: f64, curve: Curve, now: i64) {
        if target != self.target {
            *self = Self { target, run: Some(Run { from: self.value_at(now), start: now, curve }) };
        }
    }

    pub fn value_at(&self, now: i64) -> f64 {
        match self.run {
            Some(run) => {
                let progress = run.curve.progress((now - run.start) as f64 / run.curve.duration as f64);
                run.from + (self.target - run.from) * progress
            }
            None => self.target,
        }
    }

    pub fn is_animating(&self, now: i64) -> bool {
        self.run.is_some_and(|run| now - run.start < run.curve.duration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for curve in [SPATIAL, FADE, QUICK_FADE] {
            assert_eq!(curve.progress(0.0), 0.0);
            assert_eq!(curve.progress(1.0), 1.0);
            assert!(curve.progress(0.0001).abs() < 0.01 && (curve.progress(0.9999) - 1.0).abs() < 0.01);
        }
    }

    #[test]
    fn only_the_spatial_curve_overshoots() {
        let peak = |curve: Curve| (0..1000).map(|i| curve.progress(i as f64 / 1000.0)).fold(0.0, f64::max);
        assert!(peak(SPATIAL) > 1.0 && peak(SPATIAL) < 1.1);
        assert!(peak(FADE) <= 1.0001);
    }

    #[test]
    fn a_new_target_continues_from_the_current_value() {
        let mut value = AnimatedValue::default();
        value.animate_to(100.0, SPATIAL, 0);
        let before = value.value_at(80_000);
        value.animate_to(40.0, SPATIAL, 80_000);
        assert_eq!(value.value_at(80_000), before);
        assert!(value.is_animating(579_999));
        assert!(!value.is_animating(580_000));
        assert_eq!(value.value_at(580_000), 40.0);
    }
}
