//! Workouts: blocks stored as fractions of the rider's base watts (FTP), flattened into steps.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Block {
    /// Hold one level for `dur` seconds.
    Steady {
        dur: u32,
        level: f64,
        #[serde(flatten)]
        x: Extra,
    },
    /// Change linearly from `from` to `to` over `dur` seconds.
    Ramp {
        dur: u32,
        from: f64,
        to: f64,
        #[serde(flatten)]
        x: Extra,
    },
    /// `count` x the inner blocks.
    Repeat { count: u32, blocks: Vec<Block> },
}

/// Optional extras of a block (from .zwo files or the editor).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Extra {
    /// Cadence to aim at, rpm.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cadence: Option<u32>,
    /// ERG off: the trainer rides like a flat road and the rider sets the effort (sprints).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    /// Messages shown during the block, `at` seconds into it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<Text>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Text {
    pub at: u32,
    pub msg: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workout {
    pub id: String,
    pub name: String,
    /// The author's notes (from the website); shown on the workout's details.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// "ramp" = the ramp test (ends when the rider can't hold it; suggests a base watt).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub test: String,
    pub blocks: Vec<Block>,
}

/// One flattened step on the timeline. `from`/`to` are fractions of base watts.
#[derive(Clone, Debug, Serialize)]
pub struct Step {
    pub t0: f64,
    pub dur: f64,
    pub from: f64,
    pub to: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cadence: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<Text>,
}

impl Step {
    pub fn flat(t0: f64, dur: f64, level: f64) -> Step {
        Step { t0, dur, from: level, to: level, cadence: None, free: false, text: Vec::new() }
    }
}

impl Step {
    pub fn level_at(&self, t: f64) -> f64 {
        let k = ((t - self.t0) / self.dur.max(1e-9)).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * k
    }
}

impl Workout {
    pub fn steps(&self) -> Vec<Step> {
        fn flatten(blocks: &[Block], out: &mut Vec<Step>, t: &mut f64) {
            for b in blocks {
                match b {
                    Block::Steady { dur, level, x } => {
                        out.push(Step { t0: *t, dur: *dur as f64, from: *level, to: *level, cadence: x.cadence, free: x.free, text: x.text.clone() });
                        *t += *dur as f64;
                    }
                    Block::Ramp { dur, from, to, x } => {
                        out.push(Step { t0: *t, dur: *dur as f64, from: *from, to: *to, cadence: x.cadence, free: x.free, text: x.text.clone() });
                        *t += *dur as f64;
                    }
                    Block::Repeat { count, blocks } => {
                        for _ in 0..*count {
                            flatten(blocks, out, t);
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        flatten(&self.blocks, &mut out, &mut 0.0);
        out
    }
}

fn steady(dur: u32, level: f64) -> Block {
    Block::Steady { dur, level, x: Extra::default() }
}
fn ramp(dur: u32, from: f64, to: f64) -> Block {
    Block::Ramp { dur, from, to, x: Extra::default() }
}
fn repeat(count: u32, blocks: Vec<Block>) -> Block {
    Block::Repeat { count, blocks }
}

/// Built-in starter workouts (until the editor and imports exist).
pub fn builtins() -> Vec<Workout> {
    vec![
        ramp_test(),
        Workout {
            id: "threshold-builder".into(),
            name: "Threshold builder".into(),
            description: String::new(),
            test: String::new(),
            blocks: vec![
                ramp(300, 0.45, 0.75),
                steady(180, 0.82),
                repeat(4, vec![steady(240, 0.95), steady(90, 0.55)]),
                steady(120, 0.68),
                repeat(3, vec![steady(45, 1.20), steady(75, 0.50)]),
                ramp(240, 0.70, 0.40),
            ],
        },
        Workout {
            id: "over-unders".into(),
            name: "Over-unders 5×4".into(),
            description: String::new(),
            test: String::new(),
            blocks: vec![
                ramp(360, 0.45, 0.72),
                repeat(5, vec![steady(240, 0.94), steady(90, 0.585)]),
                ramp(300, 0.70, 0.42),
            ],
        },
        Workout {
            id: "rolling-hills".into(),
            name: "Rolling hills".into(),
            description: String::new(),
            test: String::new(),
            blocks: vec![
                ramp(300, 0.45, 0.68),
                repeat(
                    4,
                    vec![ramp(90, 0.65, 0.92), steady(150, 0.92), ramp(60, 0.92, 0.60), steady(180, 0.62)],
                ),
                ramp(240, 0.65, 0.40),
            ],
        },
        Workout {
            id: "endurance-60".into(),
            name: "Easy endurance 60′".into(),
            description: String::new(),
            test: String::new(),
            blocks: vec![ramp(300, 0.45, 0.65), steady(3000, 0.68), ramp(300, 0.65, 0.42)],
        },
        Workout {
            id: "sprint-sharpener".into(),
            name: "Sprint sharpener".into(),
            description: String::new(),
            test: String::new(),
            blocks: vec![
                ramp(420, 0.45, 0.75),
                repeat(6, vec![steady(20, 1.50), steady(160, 0.55)]),
                steady(300, 0.80),
                ramp(300, 0.65, 0.40),
            ],
        },
    ]
}

/// The ramp test: 5 min warm-up, then one minute steps, each ~20 W (for a 250 W rider) harder,
/// until you can't hold it. 75 % of your best minute is your base watt.
pub fn ramp_test() -> Workout {
    let mut blocks = vec![steady(300, 0.45)];
    let mut lvl = 0.5;
    for i in 0..26 {
        let mut b = steady(60, (lvl * 1000.0f64).round() / 1000.0);
        if i == 0 {
            if let Block::Steady { x, .. } = &mut b {
                x.text.push(Text { at: 0, msg: "Ramp test: each minute gets harder. Keep going until you can't hold it.".into() });
            }
        }
        blocks.push(b);
        lvl += 0.08;
    }
    blocks.push(ramp(300, 0.5, 0.35));
    Workout {
        id: "ramp-test".into(),
        name: "Ramp test (finds your base watt)".into(),
        description: "Warm up for 5 minutes, then every minute gets a bit harder. Ride until you really can't keep the pedals turning: the test ends by itself when your cadence drops (or tap Skip block). Your base watt is 75 % of your best minute; the summary offers to use it.".into(),
        test: "ramp".into(),
        blocks,
    }
}

/// Small deterministic PRNG (xorshift64*): the same seed gives the same workout, which is what
/// multiplayer will need later.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
    /// Seconds, rounded to 15 s so the step list reads cleanly.
    fn secs(&mut self, lo: f64, hi: f64) -> u32 {
        ((self.range(lo, hi) / 15.0).round() * 15.0) as u32
    }
}

/// "Random": pick a length, get warm-up, a mix of hills, tempo and short efforts, cool-down.
pub fn random(minutes: u32, seed: u64) -> Workout {
    let mut rng = Rng(seed | 1);
    let total = minutes.max(15) * 60;
    let warm = (total / 8).clamp(180, 420);
    let cool = (total / 10).clamp(180, 300);
    let mut blocks = vec![ramp(warm, 0.45, 0.68)];
    let mut left = total - warm - cool;

    while left > 0 {
        let mut part: Vec<Block> = match (rng.next() * 4.0) as u32 {
            0 => {
                // A hill: climb up, hold, roll over the top.
                let top = rng.range(0.85, 1.08);
                vec![ramp(rng.secs(60.0, 120.0), 0.65, top), steady(rng.secs(60.0, 240.0), top), ramp(60, top, 0.62)]
            }
            1 => vec![steady(rng.secs(180.0, 420.0), rng.range(0.76, 0.88))],
            2 => {
                let n = 3 + (rng.next() * 3.0) as u32;
                let on = rng.secs(30.0, 60.0);
                let off = rng.secs(60.0, 90.0);
                vec![repeat(n, vec![steady(on, rng.range(1.10, 1.25)), steady(off, 0.50)])]
            }
            _ => vec![steady(rng.secs(90.0, 240.0), rng.range(0.66, 0.74))],
        };
        // Always recover a little after something hard.
        part.push(steady(rng.secs(60.0, 150.0), rng.range(0.52, 0.62)));
        let dur: u32 = Workout { id: String::new(), name: String::new(), description: String::new(), test: String::new(), blocks: part.clone() }
            .steps()
            .iter()
            .map(|s| s.dur as u32)
            .sum();
        if dur > left {
            // Doesn't fit: fill the rest with easy riding.
            blocks.push(steady(left, 0.62));
            break;
        }
        left -= dur;
        blocks.extend(part);
    }
    blocks.push(ramp(cool, 0.65, 0.40));
    Workout { id: "random".into(), name: format!("Random {minutes}′"), description: String::new(), test: String::new(), blocks }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(w: &Workout) -> f64 {
        w.steps().iter().map(|s| s.dur).sum()
    }

    #[test]
    fn random_has_exact_length_and_is_repeatable() {
        for m in [15, 30, 45, 60, 90] {
            for seed in 1..50 {
                let w = random(m, seed);
                assert_eq!(total(&w), (m * 60) as f64, "{m} min seed {seed}");
                assert_eq!(format!("{:?}", w.blocks), format!("{:?}", random(m, seed).blocks));
            }
        }
    }

    #[test]
    fn steps_are_contiguous() {
        for w in builtins() {
            let mut t = 0.0;
            for s in w.steps() {
                assert_eq!(s.t0, t, "{}", w.id);
                t += s.dur;
            }
        }
    }
}
