//! The ride: what the trainer should do right now, the ride clock, pausing, totals.

use std::collections::VecDeque;

use serde::Serialize;

use crate::trainer::{Sample, Trainer};
use crate::workout::{Step, Workout};

/// How long the ERG target eases back in after a start or a pause (seconds).
const EASE_IN_S: f64 = 5.0;
/// Below this cadence the rider counts as not pedalling.
const PEDALING_RPM: f64 = 10.0;
/// Free-ride taps closer together than this edit the same step instead of adding new ones.
const MERGE_TAPS_S: f64 = 3.0;
/// The watt number on screen is the average over this many seconds: raw trainer power jumps
/// with every pedal stroke and is unreadable. Recording and kJ use the raw values.
const SMOOTH_S: f64 = 3.0;
/// Low-cadence protection: pedalling slower than this for `LOW_CAD_S` eases the ERG target off
/// (down to `LOW_CAD_MIN` of it) until the cadence is back above `LOW_CAD_OK`. A full ERG target
/// at a grinding cadence only gets heavier until the rider stalls.
const LOW_CAD_RPM: f64 = 55.0;
const LOW_CAD_OK: f64 = 65.0;
const LOW_CAD_S: f64 = 3.0;
const LOW_CAD_MIN: f64 = 0.6;
/// Ramp test: it's over when the cadence stays below this for `TEST_FAIL_S`.
const TEST_FAIL_RPM: f64 = 55.0;
const TEST_FAIL_S: f64 = 5.0;
/// Heart-rate limit: above it the ERG target eases off by this much a second (down to
/// `HR_MIN` of it), and comes back by `HR_BACK` a second once the heart rate is under it again.
const HR_EASE: f64 = 0.01;
const HR_BACK: f64 = 0.02;
const HR_MIN: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Idle,
    Free,
    Workout,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pause {
    None,
    /// Ride chosen, clock starts at the first pedal stroke.
    Waiting,
    Manual,
    /// Stopped pedalling for longer than the grace period.
    Auto,
    /// The trainer stopped answering; picks up again (easing in) when it's back.
    Lost,
}

pub struct Engine {
    pub trainer: Box<dyn Trainer>,
    pub ftp: f64,
    /// Auto-pause grace period in seconds (0 = off).
    pub auto_pause_s: f64,
    mode: Mode,
    workout: Option<Workout>,
    steps: Vec<Step>,
    total: f64,
    t: f64,
    pause: Pause,
    still_for: f64,
    ease: f64,
    diff: f64,
    free_watts: f64,
    finished: bool,
    last: Sample,
    target: f64,
    kj: f64,
    trace: Vec<(f64, f64)>,
    /// Recent (dt, power) samples for the on-screen average.
    recent: VecDeque<(f64, f64)>,
    trainer_ok: bool,
    hr_ok: bool,
    /// Low-cadence protection on (setting).
    pub guard: bool,
    /// For heart-rate zone colours (setting).
    pub max_hr: Option<u8>,
    low_for: f64,
    guard_k: f64,
    /// Ramp test: the rider couldn't hold it any more (cool-down now).
    test_done: bool,
    /// Riding together: the shared workout clock is stopped (someone paused, or the 3-2-1).
    /// The rider keeps their current target and may pedal on, but the workout doesn't move.
    pub group_hold: bool,
    /// Heart-rate limit (setting; None = off).
    pub hr_limit: Option<u8>,
    hr_k: f64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub mode: Mode,
    pub id: Option<String>,
    pub name: String,
    pub t: f64,
    /// Workout length in seconds; 0 for free ride.
    pub total: f64,
    pub pause: Pause,
    pub finished: bool,
    /// Whole-workout difficulty (1.0 = 100 %).
    pub diff: f64,
    pub ftp: f64,
    /// Watts the trainer is asked for right now (includes easing in).
    pub target: f64,
    /// Watts the current step asks for (what the rider should aim at).
    pub step_target: f64,
    /// Power averaged over the last few seconds (what the screen shows).
    pub power: f64,
    pub cadence: f64,
    pub hr: f64,
    pub kj: f64,
    pub step_index: i64,
    /// Workout steps, or the free-ride history, as fractions of FTP.
    pub steps: Vec<Step>,
    pub trace_len: usize,
    pub trace_last: Option<(f64, f64)>,
    pub trainer: String,
    pub pedaling: Option<bool>,
    /// False while the trainer / heart-rate strap is not connected (the screen shows "--").
    pub trainer_ok: bool,
    pub hr_ok: bool,
    /// Low-cadence protection is easing the target off right now.
    pub easing: bool,
    /// "ramp" during the ramp test.
    pub test: String,
    pub test_done: bool,
    /// Heart-rate zone 1..5 (0 = no max HR set or no heart rate).
    pub hr_zone: u8,
    /// The heart-rate limit is easing the target off right now.
    pub hr_easing: bool,
    pub hr_limit: Option<u8>,
    /// Riding together: the shared clock is stopped.
    pub group_hold: bool,
    /// Turning the pedals right now (a few seconds' grace).
    pub pedalling: bool,
    /// Effort for the course strip when riding together: what the plan asks of this rider (with
    /// their difficulty, before low-cadence / heart-rate easing, so those count as riding the plan);
    /// the 3 s power in ERG-off blocks. A fraction of the rider's own base watt.
    pub course_eff: f64,
}

/// Bring the full widgets out with the small widget showing: the last 5 s of a step and the
/// first 10 s of the next one ("Pop up at step changes").
pub const PEEK_BEFORE_S: f64 = 5.0;
pub const PEEK_AFTER_S: f64 = 10.0;

impl Snapshot {
    pub fn around_step_change(&self) -> bool {
        if self.mode != Mode::Workout || self.pause != Pause::None || self.finished || self.step_index < 0 {
            return false;
        }
        let i = self.step_index as usize;
        let st = &self.steps[i];
        let left = st.t0 + st.dur - self.t;
        (left <= PEEK_BEFORE_S && i + 1 < self.steps.len()) || (i > 0 && self.t - st.t0 < PEEK_AFTER_S)
    }
}

impl Engine {
    pub fn new(trainer: Box<dyn Trainer>, ftp: f64, auto_pause_s: f64) -> Self {
        Self {
            trainer,
            ftp,
            auto_pause_s,
            mode: Mode::Idle,
            workout: None,
            steps: Vec::new(),
            total: 0.0,
            t: 0.0,
            pause: Pause::None,
            still_for: 0.0,
            ease: 0.0,
            diff: 1.0,
            free_watts: 0.0,
            finished: false,
            last: Sample::default(),
            target: 0.0,
            kj: 0.0,
            trace: Vec::new(),
            recent: VecDeque::new(),
            trainer_ok: true,
            hr_ok: true,
            guard: true,
            max_hr: None,
            low_for: 0.0,
            guard_k: 1.0,
            test_done: false,
            group_hold: false,
            hr_limit: None,
            hr_k: 1.0,
        }
    }

    fn reset(&mut self, mode: Mode) {
        self.mode = mode;
        self.t = 0.0;
        self.pause = Pause::Waiting;
        self.still_for = 0.0;
        self.ease = 0.0;
        self.finished = false;
        self.kj = 0.0;
        self.trace.clear();
        self.steps.clear();
        self.workout = None;
        self.total = 0.0;
        self.diff = 1.0;
        self.low_for = 0.0;
        self.guard_k = 1.0;
        self.test_done = false;
        self.group_hold = false;
        self.hr_k = 1.0;
    }

    /// Riding together: put the workout clock where the shared one is.
    pub fn set_clock(&mut self, t: f64) {
        if self.mode != Mode::Workout {
            return;
        }
        self.t = t.clamp(0.0, self.total);
        self.finished = self.t >= self.total;
    }

    pub fn clock(&self) -> f64 {
        self.t
    }

    fn test(&self) -> &str {
        self.workout.as_ref().map_or("", |w| w.test.as_str())
    }

    /// Workout: jump to the next block. In the ramp test: the test is over (cool-down).
    pub fn skip(&mut self) {
        if self.mode != Mode::Workout || self.finished {
            return;
        }
        let Some(i) = self.step_index() else { return };
        if self.test() == "ramp" && i + 1 < self.steps.len() {
            self.test_done = true;
            self.t = self.steps.last().unwrap().t0;
        } else if i + 1 < self.steps.len() {
            self.t = self.steps[i + 1].t0;
        } else {
            self.t = self.total;
            self.finished = true;
        }
        self.ease = self.ease.min(0.5);
    }

    /// Workout: make the current block `secs` longer (a ramp gets a steady part at its end level).
    pub fn extend(&mut self, secs: f64) {
        if self.mode != Mode::Workout || self.finished {
            return;
        }
        let Some(i) = self.step_index() else { return };
        let s = &self.steps[i];
        if s.from == s.to {
            self.steps[i].dur += secs;
        } else {
            let mut add = Step::flat(s.t0 + s.dur, secs, s.to);
            add.cadence = s.cadence;
            add.free = s.free;
            self.steps.insert(i + 1, add);
        }
        let from = if self.steps[i].from == self.steps[i].to { i + 1 } else { i + 2 };
        for st in &mut self.steps[from..] {
            st.t0 += secs;
        }
        self.total += secs;
    }

    pub fn start_free(&mut self, watts: f64) {
        self.reset(Mode::Free);
        self.free_watts = watts.max(0.0);
        self.steps.push(Step::flat(0.0, 0.0, self.free_watts / self.ftp));
    }

    pub fn start_workout(&mut self, w: Workout, diff: f64) {
        self.reset(Mode::Workout);
        self.steps = w.steps();
        self.total = self.steps.iter().map(|s| s.dur).sum();
        self.workout = Some(w);
        self.diff = diff;
    }

    pub fn stop(&mut self) {
        self.mode = Mode::Idle;
        self.workout = None;
        self.pause = Pause::None;
        self.trainer.set_target(0.0);
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Which devices are connected (from the gear). Without a trainer the ride pauses.
    pub fn set_links(&mut self, trainer_ok: bool, hr_ok: bool) {
        self.trainer_ok = trainer_ok;
        self.hr_ok = hr_ok;
    }

    /// The latest raw readings (what gets recorded); `None` for a device that isn't connected.
    pub fn sample(&self) -> (Option<f64>, Option<f64>, Option<f64>) {
        let t = self.trainer_ok.then_some(());
        (t.map(|_| self.last.power), t.map(|_| self.last.cadence), self.hr_ok.then_some(self.last.hr))
    }

    pub fn pause(&self) -> Pause {
        self.pause
    }

    pub fn toggle_pause(&mut self) {
        self.pause = match self.pause {
            Pause::Lost => Pause::Lost,
            Pause::None => Pause::Manual,
            _ => {
                self.ease = 0.0;
                Pause::None
            }
        };
    }

    /// +/- presses. Free ride: 5 W per press. Workout: 2 % of the whole workout per press.
    /// Returns what to remember: ("free", watts) or (workout id, difficulty).
    pub fn adjust(&mut self, presses: i32) -> Option<(String, f64)> {
        match self.mode {
            Mode::Idle => None,
            Mode::Free => {
                self.free_watts = (self.free_watts + 5.0 * presses as f64).clamp(0.0, 1500.0);
                let level = self.free_watts / self.ftp;
                let t = self.t;
                let open = self.steps.last_mut().expect("free ride has a step");
                if t - open.t0 < MERGE_TAPS_S {
                    open.from = level;
                    open.to = level;
                } else {
                    open.dur = t - open.t0;
                    self.steps.push(Step::flat(t, 0.0, level));
                }
                Some(("free".into(), self.free_watts))
            }
            Mode::Workout => {
                self.diff = ((self.diff + 0.02 * presses as f64) * 100.0).round() / 100.0;
                self.diff = self.diff.clamp(0.5, 1.5);
                self.workout.as_ref().map(|w| (w.id.clone(), self.diff))
            }
        }
    }

    fn step_index(&self) -> Option<usize> {
        if self.steps.is_empty() {
            return None;
        }
        let t = self.t.min(self.total.max(self.t) - 1e-6).max(0.0);
        Some(self.steps.iter().position(|s| t < s.t0 + s.dur).unwrap_or(self.steps.len() - 1))
    }

    /// What the current step asks for, in watts.
    fn step_target(&self) -> f64 {
        match self.mode {
            Mode::Idle => 0.0,
            Mode::Free => self.free_watts,
            Mode::Workout => match self.step_index() {
                Some(i) => self.steps[i].level_at(self.t) * self.ftp * self.diff,
                None => 0.0,
            },
        }
    }

    pub fn tick(&mut self, dt: f64) {
        let mut s = self.trainer.tick(dt);
        if !self.trainer_ok {
            s.power = 0.0;
            s.cadence = 0.0;
        }
        self.last = s;
        self.recent.push_back((dt, s.power));
        let mut span: f64 = self.recent.iter().map(|&(d, _)| d).sum();
        while self.recent.len() > 1 && span - self.recent[0].0 >= SMOOTH_S {
            span -= self.recent.pop_front().map_or(0.0, |(d, _)| d);
        }
        if self.mode == Mode::Idle {
            self.target = 0.0;
            self.trainer.set_target(0.0);
            return;
        }

        let pedaling = s.cadence >= PEDALING_RPM;
        self.still_for = if pedaling { 0.0 } else { self.still_for + dt };
        match self.pause {
            Pause::Lost if self.trainer_ok => {
                self.pause = Pause::None;
                self.ease = 0.0;
                self.still_for = 0.0;
            }
            Pause::None | Pause::Auto if !self.trainer_ok && !self.finished => self.pause = Pause::Lost,
            Pause::Waiting | Pause::Auto if pedaling => {
                self.pause = Pause::None;
                self.ease = 0.0;
            }
            Pause::None if self.auto_pause_s > 0.0 && self.still_for >= self.auto_pause_s && !self.finished => {
                self.pause = Pause::Auto;
            }
            _ => {}
        }

        if self.pause == Pause::None && !self.finished && !self.group_hold {
            self.t += dt;
            self.kj += s.power * dt / 1000.0;
            self.ease = (self.ease + dt / EASE_IN_S).min(1.0);
            if self.trace.last().map_or(true, |&(t, _)| self.t - t >= 5.0) {
                self.trace.push((self.t, s.power));
            }
            if self.mode == Mode::Workout && self.t >= self.total {
                self.t = self.total;
                self.finished = true;
            }
        }
        if self.mode == Mode::Free {
            let t = self.t;
            if let Some(open) = self.steps.last_mut() {
                open.dur = t - open.t0;
            }
        }

        // Ramp test: it ends when the rider can't keep the pedals turning.
        let i = self.step_index();
        let in_test = self.test() == "ramp" && !self.test_done && i.is_some_and(|i| i > 0 && i + 1 < self.steps.len());
        if in_test && self.pause == Pause::None {
            self.low_for = if s.cadence < TEST_FAIL_RPM { self.low_for + dt } else { 0.0 };
            if self.low_for >= TEST_FAIL_S {
                self.skip();
                self.low_for = 0.0;
            }
        }
        // Low-cadence protection (not in the test, which is meant to end that way).
        let free = i.is_some_and(|i| self.steps[i].free);
        if self.guard && self.test().is_empty() && self.pause == Pause::None && !self.finished && !free {
            self.low_for = if pedaling && s.cadence < LOW_CAD_RPM { self.low_for + dt } else { 0.0 };
            if self.low_for >= LOW_CAD_S {
                self.guard_k = (self.guard_k - 0.08 * dt).max(LOW_CAD_MIN);
            } else if s.cadence >= LOW_CAD_OK || !pedaling {
                self.guard_k = (self.guard_k + 0.15 * dt).min(1.0);
            }
        } else if !in_test {
            self.guard_k = 1.0;
            self.low_for = 0.0;
        }
        self.trainer.set_erg(!free);
        // Heart-rate limit: above it the target eases off until the heart rate is back under.
        match self.hr_limit {
            Some(lim) if self.hr_ok && self.last.hr > 0.0 && self.pause == Pause::None && !self.finished && !free => {
                if self.last.hr > lim as f64 {
                    self.hr_k = (self.hr_k - HR_EASE * dt).max(HR_MIN);
                } else if self.last.hr < lim as f64 - 2.0 {
                    self.hr_k = (self.hr_k + HR_BACK * dt).min(1.0);
                }
            }
            Some(_) if self.pause == Pause::None => {}
            _ => self.hr_k = 1.0,
        }

        let goal = self.step_target();
        self.target = if self.finished {
            goal.min(self.ftp * 0.5)
        } else if self.pause != Pause::None {
            goal * 0.4
        } else {
            goal * (0.4 + 0.6 * self.ease) * self.guard_k * self.hr_k
        };
        self.trainer.set_target(self.target);
    }

    fn smoothed_power(&self) -> f64 {
        let span: f64 = self.recent.iter().map(|&(d, _)| d).sum();
        if span <= 0.0 {
            return self.last.power;
        }
        self.recent.iter().map(|&(d, p)| d * p).sum::<f64>() / span
    }

    pub fn trace(&self) -> &[(f64, f64)] {
        &self.trace
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            mode: self.mode,
            id: self.workout.as_ref().map(|w| w.id.clone()),
            name: match (&self.mode, &self.workout) {
                (Mode::Free, _) => "Free ride".into(),
                (_, Some(w)) => w.name.clone(),
                _ => String::new(),
            },
            t: self.t,
            total: self.total,
            pause: self.pause,
            finished: self.finished,
            diff: self.diff,
            ftp: self.ftp,
            target: self.target,
            step_target: self.step_target(),
            power: self.smoothed_power(),
            cadence: self.last.cadence,
            hr: self.last.hr,
            kj: self.kj,
            step_index: self.step_index().map_or(-1, |i| i as i64),
            steps: self.steps.clone(),
            trace_len: self.trace.len(),
            trace_last: self.trace.last().copied(),
            trainer: self.trainer.name().to_string(),
            pedaling: self.trainer.pedaling(),
            trainer_ok: self.trainer_ok,
            hr_ok: self.hr_ok,
            easing: self.guard_k < 0.99,
            test: self.test().to_string(),
            test_done: self.test_done,
            hr_zone: match self.max_hr {
                Some(m) if self.hr_ok && self.last.hr > 0.0 => crate::recorder::hr_zone(self.last.hr.round() as u8, m) as u8 + 1,
                _ => 0,
            },
            hr_easing: self.hr_k < 0.99,
            hr_limit: self.hr_limit,
            group_hold: self.group_hold,
            pedalling: self.mode != Mode::Idle && self.still_for < 2.0 && self.last.cadence >= PEDALING_RPM * 0.5,
            course_eff: {
                let free = self.step_index().is_some_and(|i| self.steps[i].free);
                if self.pause != Pause::None || self.ftp <= 0.0 {
                    0.0
                } else if free || self.mode == Mode::Free {
                    self.smoothed_power() / self.ftp
                } else {
                    self.step_target() / self.ftp
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trainer::SimTrainer;
    use crate::workout::builtins;

    fn run(e: &mut Engine, secs: f64) {
        for _ in 0..(secs * 4.0) as usize {
            e.tick(0.25);
        }
    }

    #[test]
    fn workout_runs_to_the_end_and_finishes() {
        let mut e = Engine::new(Box::new(SimTrainer::new()), 200.0, 10.0);
        let w = builtins().into_iter().find(|w| w.id == "over-unders").unwrap();
        e.start_workout(w, 1.0);
        run(&mut e, 3000.0);
        let s = e.snapshot();
        assert!(s.finished);
        assert_eq!(s.t, s.total);
        assert!(s.kj > 100.0);
    }

    #[test]
    fn auto_pause_after_grace_and_resume_on_pedalling() {
        let mut e = Engine::new(Box::new(SimTrainer::new()), 200.0, 10.0);
        e.start_free(150.0);
        run(&mut e, 30.0);
        assert_eq!(e.snapshot().pause, Pause::None);
        e.trainer.set_pedaling(false);
        run(&mut e, 5.0);
        assert_eq!(e.snapshot().pause, Pause::None, "still inside the grace period");
        run(&mut e, 10.0);
        let paused_at = e.snapshot().t;
        assert_eq!(e.snapshot().pause, Pause::Auto);
        run(&mut e, 20.0);
        assert_eq!(e.snapshot().t, paused_at, "clock stops while auto-paused");
        e.trainer.set_pedaling(true);
        run(&mut e, 3.0);
        assert_eq!(e.snapshot().pause, Pause::None);
        assert!(e.snapshot().target < 150.0, "target eases back in");
    }

    /// Power that jumps with every pedal stroke, like a real trainer: 150, 250, 180, 220 W...
    struct Jittery(usize);
    impl Trainer for Jittery {
        fn name(&self) -> &str {
            "jittery"
        }
        fn set_target(&mut self, _watts: f64) {}
        fn tick(&mut self, _dt: f64) -> Sample {
            self.0 += 1;
            Sample { power: [150.0, 250.0, 180.0, 220.0][self.0 % 4], cadence: 90.0, hr: 120.0 }
        }
    }

    #[test]
    fn shown_power_is_a_short_average() {
        let mut e = Engine::new(Box::new(Jittery(0)), 200.0, 0.0);
        e.start_free(200.0);
        run(&mut e, 5.0);
        for _ in 0..40 {
            e.tick(0.25);
            let p = e.snapshot().power;
            assert!((p - 200.0).abs() < 5.0, "shown {p:.0} W, raw swings 150..250 W");
        }
    }

    #[test]
    fn lost_trainer_pauses_and_eases_back_in() {
        let mut e = Engine::new(Box::new(SimTrainer::new()), 200.0, 10.0);
        e.start_free(150.0);
        run(&mut e, 20.0);
        e.set_links(false, true);
        run(&mut e, 1.0);
        let at = e.snapshot().t;
        assert_eq!(e.snapshot().pause, Pause::Lost);
        run(&mut e, 30.0);
        assert_eq!(e.snapshot().t, at, "clock stops");
        assert_eq!(e.sample().0, None, "nothing to record");
        e.toggle_pause();
        assert_eq!(e.snapshot().pause, Pause::Lost, "can't resume without a trainer");
        e.set_links(true, true);
        run(&mut e, 1.0);
        assert_eq!(e.snapshot().pause, Pause::None);
        assert!(e.snapshot().target < 150.0, "eases back in");
    }

    #[test]
    fn pops_up_around_step_changes_only() {
        let mut e = Engine::new(Box::new(SimTrainer::new()), 200.0, 0.0);
        let w = builtins().into_iter().find(|w| w.id == "over-unders").unwrap();
        e.start_workout(w, 1.0);
        let first = e.snapshot().steps[0].dur;
        let mut seen = Vec::new();
        for _ in 0..((first + 30.0) * 4.0) as usize {
            e.tick(0.25);
            let s = e.snapshot();
            seen.push((s.t, s.around_step_change()));
        }
        let on: Vec<f64> = seen.iter().filter(|(_, p)| *p).map(|(t, _)| *t).collect();
        let (lo, hi) = (on[0], *on.last().unwrap());
        assert!((lo - (first - PEEK_BEFORE_S)).abs() <= 0.5, "starts 5 s before: {lo}");
        assert!((hi - (first + PEEK_AFTER_S)).abs() <= 0.5, "ends 10 s after: {hi}");
        assert_eq!(on.len() as f64, (hi - lo) * 4.0 + 1.0, "one stretch");
        e.start_free(150.0);
        run(&mut e, 30.0);
        assert!(!e.snapshot().around_step_change(), "free ride has no steps to announce");
    }

    /// A rider who can only hold `limit` watts: cadence collapses above it.
    struct Limited(f64, f64);
    impl Trainer for Limited {
        fn name(&self) -> &str {
            "limited"
        }
        fn set_target(&mut self, w: f64) {
            self.1 = w;
        }
        fn tick(&mut self, _dt: f64) -> Sample {
            let cad = if self.1 > self.0 { 40.0 } else { 90.0 };
            Sample { power: self.1, cadence: cad, hr: 150.0 }
        }
    }

    #[test]
    fn ramp_test_ends_when_the_rider_cant_hold_it() {
        let mut e = Engine::new(Box::new(Limited(300.0, 0.0)), 200.0, 10.0);
        e.start_workout(crate::workout::ramp_test(), 1.0);
        run(&mut e, 3000.0);
        let s = e.snapshot();
        assert!(s.test_done && s.finished);
        // 300 W ~ level 1.5 at 200 W: reached around minute 13 of the ramp, plus warm-up + cool-down.
        assert!(s.total > s.t - 1.0);
        assert!(s.kj > 0.0);
    }

    #[test]
    fn skip_and_extend_blocks() {
        let mut e = Engine::new(Box::new(SimTrainer::new()), 200.0, 0.0);
        e.start_workout(builtins().into_iter().find(|w| w.id == "over-unders").unwrap(), 1.0);
        run(&mut e, 10.0);
        let total = e.snapshot().total;
        e.extend(60.0); // the warm-up is a ramp: a steady minute at its end level is added
        let s = e.snapshot();
        assert_eq!(s.total, total + 60.0);
        assert_eq!(s.steps[1].dur, 60.0);
        assert_eq!(s.steps[1].from, s.steps[0].to);
        e.skip();
        assert_eq!(e.snapshot().step_index, 1);
        e.skip();
        assert_eq!(e.snapshot().step_index, 2);
        e.extend(60.0);
        assert_eq!(e.snapshot().steps[2].dur, 300.0, "a steady block just gets longer");
    }

    #[test]
    fn low_cadence_eases_the_target_off() {
        let mut e = Engine::new(Box::new(Limited(100.0, 0.0)), 200.0, 0.0);
        e.start_free(200.0);
        run(&mut e, 20.0);
        assert!(e.snapshot().easing);
        assert!(e.snapshot().target < 200.0 * 0.75);
        e.guard = false;
        run(&mut e, 2.0);
        assert!(!e.snapshot().easing && e.snapshot().target == 200.0);
    }

    #[test]
    fn group_hold_stops_the_clock_but_not_the_target() {
        let mut e = Engine::new(Box::new(SimTrainer::new()), 200.0, 10.0);
        let w = builtins().into_iter().find(|w| w.id == "over-unders").unwrap();
        e.start_workout(w, 1.0);
        run(&mut e, 20.0);
        let t = e.snapshot().t;
        let target = e.snapshot().target;
        e.group_hold = true;
        run(&mut e, 10.0);
        let s = e.snapshot();
        assert_eq!(s.t, t, "the shared clock is stopped");
        assert_eq!(s.pause, Pause::None);
        assert!((s.target - target).abs() < 1.0, "the rider keeps their target");
        e.group_hold = false;
        e.set_clock(100.0);
        run(&mut e, 1.0);
        assert!((e.snapshot().t - 101.0).abs() < 0.01);
    }

    #[test]
    fn heart_rate_limit_eases_the_target_off() {
        struct Hr(f64);
        impl Trainer for Hr {
            fn name(&self) -> &str {
                "hr"
            }
            fn set_target(&mut self, _w: f64) {}
            fn tick(&mut self, _dt: f64) -> Sample {
                Sample { power: 200.0, cadence: 90.0, hr: self.0 }
            }
        }
        let mut e = Engine::new(Box::new(Hr(170.0)), 200.0, 10.0);
        e.hr_limit = Some(160);
        e.start_free(200.0);
        run(&mut e, 20.0);
        let s = e.snapshot();
        assert!(s.hr_easing);
        assert!(s.target < 200.0 * 0.9 && s.target >= 200.0 * HR_MIN - 1.0, "{}", s.target);
        assert!((s.course_eff - 1.0).abs() < 0.01, "easing for heart rate still counts as riding the plan");
        e.hr_limit = None;
        run(&mut e, 1.0);
        assert!(!e.snapshot().hr_easing);
    }

    #[test]
    fn free_ride_taps_merge_and_difficulty_scales() {
        let mut e = Engine::new(Box::new(SimTrainer::new()), 200.0, 0.0);
        e.start_free(120.0);
        run(&mut e, 20.0);
        e.adjust(1);
        e.adjust(1);
        assert_eq!(e.snapshot().steps.len(), 2, "quick taps edit one step");
        assert_eq!(e.snapshot().step_target, 130.0);

        e.start_workout(builtins().into_iter().find(|w| w.id == "threshold-builder").unwrap(), 1.0);
        assert_eq!(e.adjust(-2), Some(("threshold-builder".into(), 0.96)));
    }
}
