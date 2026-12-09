//! Trainer abstraction. `SimTrainer` stands in until Bluetooth (FTMS) is wired up; the engine only
//! talks to the trait, so the real Direto XR replaces it without touching anything else.

#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub power: f64,
    pub cadence: f64,
    pub hr: f64,
}

pub trait Trainer: Send {
    fn name(&self) -> &str;
    /// ERG target in watts (0 = no resistance target).
    fn set_target(&mut self, watts: f64);
    /// Advance by `dt` seconds and return the latest readings.
    fn tick(&mut self, dt: f64) -> Sample;
    /// ERG on (the trainer holds the target) or off (a flat road: the rider shifts).
    fn set_erg(&mut self, _on: bool) {}
    /// Simulation only: whether the virtual rider pedals.
    fn set_pedaling(&mut self, _on: bool) {}
    fn pedaling(&self) -> Option<bool> {
        None
    }
}

/// A virtual rider on an ERG trainer: power follows the target with a little lag and noise,
/// heart rate follows power slowly, cadence drops to zero when the rider stops.
pub struct SimTrainer {
    target: f64,
    s: Sample,
    pedaling: bool,
    rng: u64,
}

impl SimTrainer {
    pub fn new() -> Self {
        Self { target: 0.0, s: Sample { power: 0.0, cadence: 0.0, hr: 72.0 }, pedaling: true, rng: 0x9E37_79B9_7F4A_7C15 }
    }

    /// Uniform noise in [-1, 1].
    fn noise(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

impl Trainer for SimTrainer {
    fn name(&self) -> &str {
        "Simulated trainer"
    }

    fn set_target(&mut self, watts: f64) {
        self.target = watts.max(0.0);
    }

    fn tick(&mut self, dt: f64) -> Sample {
        let k = |tau: f64| (dt / tau).min(1.0);
        if self.pedaling {
            let want_cad = 82.0 + self.target.min(400.0) / 40.0;
            self.s.cadence += (want_cad - self.s.cadence) * k(1.5) + self.noise() * 0.6;
            self.s.power += (self.target - self.s.power) * k(1.2) + self.noise() * (2.0 + self.target * 0.025);
        } else {
            self.s.cadence *= (-dt * 1.6).exp();
            if self.s.cadence < 3.0 {
                self.s.cadence = 0.0;
            }
            self.s.power *= (-dt * 3.0).exp();
        }
        self.s.power = self.s.power.max(0.0);
        self.s.cadence = self.s.cadence.max(0.0);
        let want_hr = 72.0 + self.s.power * 0.42;
        self.s.hr += (want_hr - self.s.hr) * k(25.0);
        self.s
    }

    fn set_pedaling(&mut self, on: bool) {
        self.pedaling = on;
    }

    fn pedaling(&self) -> Option<bool> {
        Some(self.pedaling)
    }
}
