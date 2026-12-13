//! Riding together: invites, planned rides, the shared workout clock and the partners' lines.
//!
//! The server (`/api/together`, see server/wfserver.py) keeps the shared clock: it runs only while
//! every rider who started is pedalling, with a 3 s count before it (re)starts. Each app posts its
//! state every ~2 s and gets the whole session back; between posts it runs its own clock and only
//! follows the server's. Riders never see each other's watts or bpm: effort as a share of the
//! rider's own base watt, heart-rate zone, difficulty and status.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::config::WorkoutServer;
use crate::engine::{Pause, Snapshot};
use crate::workout::Step;

/// Seconds between state posts while riding together.
pub const POST_S: f64 = 2.0;
/// The effort history in each rider's card: one bar every `TRAIL_S`, `TRAIL_N` of them (2 min).
const TRAIL_S: f64 = 3.0;
const TRAIL_N: usize = 40;
/// Rubber band: the gap to the others closes by this share a second, and never gets bigger than `GAP_MAX`.
const PULL: f64 = 1.0 / 90.0;
const GAP_MAX: f64 = 200.0;

/// Virtual speed on the course strip (m/s) at an effort (share of the rider's own base watt):
/// 36 km/h at the base watt, roughly following the cube root like real riding does.
pub fn speed(eff: f64) -> f64 {
    if eff <= 0.0 { 0.0 } else { 10.0 * eff.min(2.0).cbrt() }
}

/// The course length of a workout at difficulty `diff` (metres).
pub fn course_len(steps: &[Step], diff: f64) -> f64 {
    steps.iter().map(|s| s.dur * speed((s.from + s.to) / 2.0 * diff)).sum()
}

#[derive(Default)]
pub struct Together {
    /// The ride together we're in (session id) and the server's last word on it.
    pub sid: Option<String>,
    pub session: Option<Value>,
    received: Option<Instant>,
    /// Round trip of the last post (s): the server's clock is half of it ahead of its answer.
    rtt: f64,
    /// Invites and planned rides (from the idle poll).
    pub invites: Vec<Value>,
    pub events: Vec<Value>,
    /// Invites the rider said "Not now" to.
    pub dismissed: HashSet<String>,
    /// Invites already announced (the panel opens once for each).
    pub seen: HashSet<String>,
    /// Our place on the course (m) and each rider's effort history (by user id; ours under our id).
    pub dist: f64,
    trails: HashMap<i64, VecDeque<f32>>,
    trail_t: f64,
    pub error: String,
    pub last_post: Option<Instant>,
    pub last_poll: Option<Instant>,
}

impl Together {
    pub fn active(&self) -> bool {
        self.sid.is_some()
    }

    /// Joined a ride together (the server's answer to create / join).
    pub fn enter(&mut self, session: Value) {
        self.sid = session["id"].as_str().map(str::to_string);
        self.dist = 0.0;
        self.trails.clear();
        self.trail_t = 0.0;
        self.error.clear();
        self.got(session, 0.0);
    }

    pub fn leave(&mut self) {
        self.sid = None;
        self.session = None;
        self.received = None;
    }

    /// A session view from the server; `rtt` = how long the request took.
    pub fn got(&mut self, session: Value, rtt: f64) {
        self.session = Some(session);
        self.received = Some(Instant::now());
        self.rtt = rtt;
    }

    fn clock(&self) -> Option<(&Value, f64)> {
        let c = self.session.as_ref().map(|s| &s["clock"])?;
        Some((c, self.received.map_or(0.0, |r| r.elapsed().as_secs_f64())))
    }

    /// Seconds left of the 3-2-1 (0 = none), counted on from the server's answer.
    pub fn count_left(&self) -> f64 {
        let Some((c, age)) = self.clock() else { return 0.0 };
        let n = c["count"].as_f64().unwrap_or(0.0);
        if n > 0.0 { (n - age - self.rtt / 2.0).max(0.0) } else { 0.0 }
    }

    /// Where the shared clock is now, and whether it's running.
    pub fn shared_clock(&self) -> Option<(f64, bool)> {
        let (c, age) = self.clock()?;
        let pos = c["pos"].as_f64().unwrap_or(0.0);
        let ahead = age + self.rtt / 2.0;
        if c["done"].as_bool() == Some(true) {
            return Some((pos, true));
        }
        if c["running"].as_bool() == Some(true) {
            return Some((pos + ahead, true));
        }
        let n = c["count"].as_f64().unwrap_or(0.0);
        if n > 0.0 && ahead >= n {
            return Some((pos + ahead - n, true));
        }
        Some((pos, false))
    }

    /// Before each engine tick: follow the shared clock. Returns (hold, clock to jump to).
    pub fn follow(&self, engine_t: f64) -> Option<(bool, Option<f64>)> {
        if !self.active() {
            return None;
        }
        let (pos, running) = self.shared_clock()?;
        let off = pos - engine_t;
        let jump = if off.abs() > 2.0 {
            Some(pos)
        } else if running && off.abs() > 0.05 {
            Some(engine_t + off * 0.1) // drift back gently
        } else {
            None
        };
        Some((!running, jump))
    }

    fn me(&self) -> Option<i64> {
        self.riders().iter().find(|r| r["me"].as_bool() == Some(true)).and_then(|r| r["id"].as_i64())
    }

    fn riders(&self) -> Vec<Value> {
        self.session.as_ref().and_then(|s| s["riders"].as_array().cloned()).unwrap_or_default()
    }

    /// After each engine tick: our place on the course (rubber band to the others) and the effort bars.
    pub fn step(&mut self, dt: f64, s: &Snapshot) {
        if !self.active() {
            return;
        }
        let running = !s.group_hold && s.pause == Pause::None && !s.finished;
        if running {
            self.dist += speed(s.course_eff) * dt;
            let others: Vec<f64> = self
                .riders()
                .iter()
                .filter(|r| r["me"].as_bool() != Some(true) && r["started"].as_bool() == Some(true) && r["status"] != "gone")
                .filter_map(|r| r["dist"].as_f64())
                .collect();
            if !others.is_empty() {
                let mean = others.iter().sum::<f64>() / others.len() as f64;
                let gap = self.dist - mean;
                self.dist -= gap * PULL * dt;
                self.dist = self.dist.clamp(mean - GAP_MAX, mean + GAP_MAX);
            }
        }
        self.trail_t += dt;
        if self.trail_t >= TRAIL_S {
            self.trail_t = 0.0;
            let mine = if s.pause == Pause::None && s.ftp > 0.0 { s.power / s.ftp } else { 0.0 };
            let mut add = vec![(self.me().unwrap_or(0), mine)];
            for r in self.riders().iter().filter(|r| r["me"].as_bool() != Some(true)) {
                let eff = if r["status"] == "riding" { r["eff"].as_f64().unwrap_or(0.0) } else { 0.0 };
                add.push((r["id"].as_i64().unwrap_or(-1), eff));
            }
            for (id, eff) in add {
                let t = self.trails.entry(id).or_default();
                t.push_back(eff as f32);
                while t.len() > TRAIL_N {
                    t.pop_front();
                }
            }
        }
    }

    /// What this app posts every couple of seconds.
    pub fn state_body(&self, s: &Snapshot) -> Value {
        let status = match s.pause {
            Pause::Waiting => "waiting",
            Pause::Manual | Pause::Auto => "paused",
            Pause::Lost => "lost",
            Pause::None => "riding",
        };
        json!({
            "status": status,
            "eff": if s.ftp > 0.0 { (s.power / s.ftp * 100.0).round() / 100.0 } else { 0.0 },
            "ceff": (s.course_eff * 1000.0).round() / 1000.0,
            "zone": s.hr_zone,
            "diff": s.diff,
            "dist": (self.dist * 10.0).round() / 10.0,
            "eased": s.hr_easing,
        })
    }

    /// For the widget and the panel: the session with our own live numbers and the effort bars.
    pub fn view(&self, s: &Snapshot) -> Value {
        let session = self.session.as_ref().map(|sess| {
            let mut v = sess.clone();
            let me = self.me();
            if let Some(rs) = v["riders"].as_array_mut() {
                for r in rs.iter_mut() {
                    let id = r["id"].as_i64().unwrap_or(-1);
                    if Some(id) == me {
                        // Our own line from this app, not two seconds old.
                        r["dist"] = json!(self.dist);
                        r["eff"] = json!(if s.ftp > 0.0 { s.power / s.ftp } else { 0.0 });
                        r["zone"] = json!(s.hr_zone);
                        r["diff"] = json!(s.diff);
                        r["eased"] = json!(s.hr_easing);
                    }
                    r["trail"] = json!(self.trails.get(&id).map(|t| t.iter().copied().collect::<Vec<_>>()).unwrap_or_default());
                }
            }
            v["clock"]["count"] = json!(self.count_left());
            v["courseLen"] = json!(course_len(&s.steps, s.diff));
            v
        });
        json!({
            "session": session,
            "invites": self.invites.iter().filter(|i| !self.dismissed.contains(i["id"].as_str().unwrap_or(""))).collect::<Vec<_>>(),
            "events": self.events,
            "error": self.error,
        })
    }
}

// ---------- the server ----------

fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder().timeout(Duration::from_secs(8)).build().expect("http client")
}

fn answer(r: reqwest::Result<reqwest::blocking::Response>) -> Result<Value, (u16, String)> {
    let r = r.map_err(|e| (0, if e.is_timeout() { "the server didn't answer".into() } else { "can't reach the server".into() }))?;
    let code = r.status().as_u16();
    let v: Value = r.json().unwrap_or(Value::Null);
    if code >= 300 {
        return Err((code, v["error"].as_str().unwrap_or("the server said no").to_string()));
    }
    Ok(v)
}

pub fn poll(s: &WorkoutServer) -> Result<Value, (u16, String)> {
    answer(client().get(format!("{}/api/together", s.url)).bearer_auth(&s.key).send())
}

pub fn buddies(s: &WorkoutServer) -> Result<Value, (u16, String)> {
    answer(client().get(format!("{}/api/buddies", s.url)).bearer_auth(&s.key).send())
}

pub fn create(s: &WorkoutServer, workout: &Value, invite: &[i64]) -> Result<Value, (u16, String)> {
    answer(client().post(format!("{}/api/together", s.url)).bearer_auth(&s.key).json(&json!({ "workout": workout, "invite": invite })).send())
}

/// join | decline | leave | go | state
pub fn act(s: &WorkoutServer, sid: &str, what: &str, body: &Value) -> Result<Value, (u16, String)> {
    answer(client().post(format!("{}/api/together/{sid}/{what}", s.url)).bearer_auth(&s.key).json(body).send())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_shared_clock() {
        let mut t = Together::default();
        t.enter(json!({ "id": "abc", "clock": { "pos": 100.0, "running": true, "count": 0 }, "riders": [] }));
        let (hold, jump) = t.follow(10.0).unwrap();
        assert!(!hold);
        assert!((jump.unwrap() - 100.0).abs() < 0.1, "far off: jump");
        let (_, jump) = t.follow(99.5).unwrap();
        assert!(jump.unwrap() > 99.5 && jump.unwrap() < 100.0, "close: drift back gently");
        t.got(json!({ "id": "abc", "clock": { "pos": 50.0, "running": false, "count": 3.0 }, "riders": [] }), 0.0);
        let (hold, _) = t.follow(50.0).unwrap();
        assert!(hold, "counting down: still held");
        assert!(t.count_left() > 2.9);
        t.leave();
        assert!(t.follow(0.0).is_none());
    }

    #[test]
    fn course_speed() {
        assert_eq!(speed(0.0), 0.0);
        assert!((speed(1.0) - 10.0).abs() < 1e-9);
        assert!(speed(0.5) > 7.0 && speed(0.5) < 8.5);
        let steps = vec![Step::flat(0.0, 100.0, 1.0)];
        assert!((course_len(&steps, 1.0) - 1000.0).abs() < 1e-6);
    }
}
