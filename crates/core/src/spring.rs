/// A damped spring, copied from Islet's `Spring.cs`. It keeps its speed when its target changes,
/// so interrupted animations stay smooth.
pub struct Spring {
    stiffness: f64,
    damping: f64,
    pub value: f64,
    pub velocity: f64,
    pub target: f64,
}

impl Spring {
    pub fn new(value: f64, response: f64, damping: f64) -> Self {
        let mut spring = Self { stiffness: 0.0, damping: 0.0, value, velocity: 0.0, target: value };
        spring.configure(response, damping);
        spring
    }

    pub fn configure(&mut self, response: f64, damping: f64) {
        let omega = std::f64::consts::TAU / response;
        self.stiffness = omega * omega;
        self.damping = 2.0 * damping * omega;
    }

    pub fn settled(&self) -> bool {
        (self.value - self.target).abs() < 0.01 && self.velocity.abs() < 0.01
    }

    pub fn step(&mut self, mut dt: f64) {
        if self.settled() {
            self.snap(self.target);
            return;
        }
        // Small fixed steps keep it stable on slow frames.
        while dt > 0.0 {
            let h = dt.min(1.0 / 240.0);
            let force = -self.stiffness * (self.value - self.target) - self.damping * self.velocity;
            self.velocity += force * h;
            self.value += self.velocity * h;
            dt -= h;
        }
    }

    pub fn snap(&mut self, value: f64) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::Spring;

    /// Every eighth frame, as (value, velocity).
    fn trace(from: f64, to: f64, response: f64, damping: f64, dt: f64, back: Option<f64>) -> Vec<(f64, f64)> {
        let mut spring = Spring::new(from, response, damping);
        spring.target = to;
        let mut seen = vec![];
        for frame in 1..=40 {
            if let (9, Some(back)) = (frame, back) {
                spring.target = back;
            }
            spring.step(dt);
            if frame % 8 == 0 {
                seen.push((spring.value, spring.velocity));
            }
        }
        seen
    }

    fn assert_close(seen: &[(f64, f64)], expected: &[(f64, f64)]) {
        assert_eq!(seen.len(), expected.len());
        for (s, e) in seen.iter().zip(expected) {
            assert!((s.0 - e.0).abs() < 1e-6 && (s.1 - e.1).abs() < 1e-6, "{s:?} is not {e:?}");
        }
    }

    // The expected numbers were printed by Islet's own Spring.cs.
    #[test]
    fn opening_matches_islet() {
        assert_close(
            &trace(210.0, 400.0, 0.42 * 0.85, 0.78, 1.0 / 60.0, None),
            &[
                (361.70902715211656, 822.3585436787607),
                (402.4593094236616, 30.805543516073417),
                (400.87682642721575, -15.698700129524564),
                (399.9824470370728, -1.2193742333001572),
                (399.9813735749019, 0.2760372770636241),
            ],
        );
    }

    #[test]
    fn turning_back_midway_matches_islet() {
        assert_close(
            &trace(210.0, 400.0, 0.42 * 0.85, 0.78, 1.0 / 60.0, Some(210.0)),
            &[
                (361.70902715211656, 822.3585436787607),
                (250.75028227154516, -791.5530001626885),
                (208.41751700355422, -46.50424364559939),
                (209.10562060985708, 14.47932589622482),
                (209.99892653782908, 1.495411510363987),
            ],
        );
    }

    #[test]
    fn slow_frames_match_islet_and_settle_exactly() {
        assert_close(
            &trace(38.0, 150.0, 0.33 * 0.85, 0.9, 0.05, None),
            &[(150.01745431167313, -0.027499642016531472), (150.0, 0.0), (150.0, 0.0), (150.0, 0.0), (150.0, 0.0)],
        );
    }
}
