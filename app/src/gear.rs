//! Gear: which trainer, heart-rate strap and cadence sensor we use, and whether each one is
//! connected right now.
//!
//! Two radios: Bluetooth LE (`ble.rs`: FTMS trainer, HR strap, CSC cadence sensor) and a
//! simulated one, used when there's no Bluetooth adapter (or with `WF_SIM=1`): simulated devices
//! "show up" a moment after a search starts and can be dropped on purpose. Both feed the same
//! found / connected / lost changes into the slots below.
//!
//! Rules (same as the kiosk mockup):
//! - searching finds devices; the first one of a kind connects by itself;
//! - tapping another one switches to it;
//! - a dropped device is retried on its own until it's back ("retry now" skips the wait);
//! - cadence comes from the trainer unless the rider picks a separate sensor;
//! - a power meter is optional and only connects when tapped (it could be a neighbour's pedals);
//!   while connected its watts replace the trainer's (the trainer still does ERG).

use serde::{Deserialize, Serialize};

use crate::ble::{self, Ble};
pub use crate::ble::Cal as CalView;
use crate::trainer::{SimTrainer, Trainer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Trainer,
    Hr,
    Cad,
    Power,
}

impl Kind {
    pub fn i(self) -> usize {
        self as usize
    }
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "trainer" => Some(Kind::Trainer),
            "hr" => Some(Kind::Hr),
            "cad" => Some(Kind::Cad),
            "power" => Some(Kind::Power),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Link {
    Connecting,
    Ok,
    Lost,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Found {
    pub id: String,
    pub name: String,
    /// Signal strength in bars, 1..=3.
    pub bars: u8,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub found: Vec<Found>,
    pub chosen: Option<Device>,
    pub link: Option<Link>,
    /// Cadence only: taken from the trainer instead of a sensor of its own.
    pub from_trainer: bool,
}

/// What to remember between runs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Remembered {
    pub trainer: Option<Device>,
    pub hr: Option<Device>,
    pub cad: Option<Device>,
    pub cad_from_trainer: bool,
    pub power: Option<Device>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GearSnapshot {
    pub searching: bool,
    /// No Bluetooth: simulated devices.
    pub simulated: bool,
    pub trainer: Slot,
    pub hr: Slot,
    pub cad: Slot,
    pub power: Slot,
}

enum Event {
    Found(Kind, Found),
    Connected(Kind, String),
    Lost(Kind, String),
}

/// How long the simulated radio takes for things (seconds).
const CONNECT_S: f64 = 0.9;
/// A dropped simulated device comes back after this long.
const SIM_BACK_S: f64 = 6.0;

pub struct Gear {
    /// None = simulated radio.
    ble: Option<Ble>,
    retry: u32,
    slots: [Slot; 4],
    searching: bool,
    clock: f64,
    pending: Vec<(f64, Event)>,
    changed: bool,
}

impl Gear {
    /// Start with the devices used last time; they reconnect by themselves. Uses Bluetooth when
    /// there's an adapter (and `WF_SIM=1` isn't set), the simulated radio otherwise.
    pub fn new(r: &Remembered) -> Self {
        if std::env::var("WF_SIM").is_ok_and(|v| v == "1") {
            eprintln!("[gear] simulated devices (WF_SIM=1)");
            return Self::simulated(r);
        }
        match Ble::start() {
            Ok(ble) => {
                eprintln!("[gear] Bluetooth");
                // Devices remembered from the simulated radio can't be found over Bluetooth.
                let real = |d: &Option<Device>| d.clone().filter(|d| !d.id.starts_with("sim-"));
                let r = Remembered { trainer: real(&r.trainer), hr: real(&r.hr), cad: real(&r.cad), power: real(&r.power), ..r.clone() };
                let mut g = Self::with_radio(Some(ble), &r);
                g.sync();
                g
            }
            Err(e) => {
                eprintln!("[gear] no Bluetooth ({e}): simulated devices");
                Self::simulated(r)
            }
        }
    }

    pub fn simulated(r: &Remembered) -> Self {
        Self::with_radio(None, r)
    }

    fn with_radio(ble: Option<Ble>, r: &Remembered) -> Self {
        let sim = ble.is_none();
        let mut g = Gear { ble, retry: 0, slots: Default::default(), searching: false, clock: 0.0, pending: Vec::new(), changed: true };
        for (kind, dev, delay) in [(Kind::Trainer, &r.trainer, 1.2), (Kind::Hr, &r.hr, 2.0), (Kind::Cad, &r.cad, 2.4), (Kind::Power, &r.power, 2.8)] {
            if let Some(d) = dev {
                let s = &mut g.slots[kind.i()];
                s.found.push(Found { id: d.id.clone(), name: d.name.clone(), bars: 3 });
                s.chosen = Some(d.clone());
                s.link = Some(Link::Connecting);
                if sim {
                    g.pending.push((delay, Event::Connected(kind, d.id.clone())));
                }
            }
        }
        g.slots[Kind::Cad.i()].from_trainer = r.cad_from_trainer && r.cad.is_none();
        g
    }

    /// The trainer the engine drives: the Bluetooth one, or a virtual rider.
    pub fn trainer(&self) -> Box<dyn Trainer> {
        match &self.ble {
            Some(b) => Box::new(b.trainer()),
            None => Box::new(SimTrainer::new()),
        }
    }

    /// Tell the Bluetooth radio what we want now (no-op for the simulated one).
    fn sync(&mut self) {
        let Some(b) = &self.ble else { return };
        let id = |k: Kind| {
            let s = &self.slots[k.i()];
            if k == Kind::Cad && s.from_trainer { None } else { s.chosen.as_ref().map(|d| d.id.clone()) }
        };
        b.want(ble::Want { search: self.searching, ids: [id(Kind::Trainer), id(Kind::Hr), id(Kind::Cad), id(Kind::Power)], retry: self.retry });
    }

    pub fn remembered(&self) -> Remembered {
        let dev = |k: Kind| self.slots[k.i()].chosen.clone();
        Remembered {
            trainer: dev(Kind::Trainer),
            hr: dev(Kind::Hr),
            cad: if self.slots[Kind::Cad.i()].from_trainer { None } else { dev(Kind::Cad) },
            cad_from_trainer: self.slots[Kind::Cad.i()].from_trainer,
            power: dev(Kind::Power),
        }
    }

    fn link(&self, k: Kind) -> Option<Link> {
        let s = &self.slots[k.i()];
        if k == Kind::Cad && s.from_trainer {
            return self.slots[Kind::Trainer.i()].link;
        }
        s.link
    }

    /// Bluetooth readings per device (the trainer's own watts and a power meter's, apart).
    pub fn live(&self) -> Option<ble::Live> {
        self.ble.as_ref().map(|b| b.live())
    }

    /// Spin-down calibration (Bluetooth trainers only).
    pub fn calibrate(&self) -> bool {
        self.ble.as_ref().map(|b| b.calibrate()).is_some()
    }

    pub fn cal(&self) -> Option<CalView> {
        self.ble.as_ref().map(|b| b.cal())
    }

    pub fn trainer_ok(&self) -> bool {
        self.link(Kind::Trainer) == Some(Link::Ok)
    }

    pub fn hr_ok(&self) -> bool {
        self.link(Kind::Hr) == Some(Link::Ok)
    }

    /// Any chosen device that is not connected right now.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn lost(&self) -> Vec<Kind> {
        [Kind::Trainer, Kind::Hr, Kind::Cad, Kind::Power].into_iter().filter(|&k| self.link(k) == Some(Link::Lost)).collect()
    }

    fn after(&mut self, s: f64, e: Event) {
        self.pending.push((self.clock + s, e));
    }

    /// Look for devices (while the setup or gear panel is open).
    pub fn search(&mut self, on: bool) {
        if on == self.searching {
            return;
        }
        self.searching = on;
        self.changed = true;
        if self.ble.is_some() {
            return self.sync();
        }
        if !on {
            self.pending.retain(|(_, e)| !matches!(e, Event::Found(..)));
            return;
        }
        // Simulated radio: what a search would turn up in the pain cave.
        self.after(1.4, Event::Found(Kind::Trainer, Found { id: "sim-trainer".into(), name: "Simulated trainer".into(), bars: 3 }));
        self.after(2.6, Event::Found(Kind::Hr, Found { id: "sim-hr".into(), name: "Simulated HR strap".into(), bars: 3 }));
        self.after(4.2, Event::Found(Kind::Hr, Found { id: "sim-hr-2".into(), name: "Someone else's strap".into(), bars: 1 }));
        if !self.slots[Kind::Cad.i()].from_trainer {
            self.after(3.0, Event::Found(Kind::Cad, Found { id: "sim-cad".into(), name: "Simulated cadence sensor".into(), bars: 2 }));
        }
        self.after(3.6, Event::Found(Kind::Power, Found { id: "sim-power".into(), name: "Simulated power pedals".into(), bars: 2 }));
    }

    /// Stop using a device of this kind (only optional ones: heart rate, power meter).
    pub fn forget(&mut self, kind: Kind) {
        if !matches!(kind, Kind::Hr | Kind::Power) {
            return;
        }
        let s = &mut self.slots[kind.i()];
        s.chosen = None;
        s.link = None;
        self.changed = true;
        self.pending.retain(|(_, e)| !matches!(e, Event::Connected(k, _) if *k == kind));
        self.sync();
    }

    /// Use this device (switching from another one if needed).
    pub fn choose(&mut self, kind: Kind, id: &str) {
        let s = &mut self.slots[kind.i()];
        let Some(f) = s.found.iter().find(|f| f.id == id) else { return };
        s.chosen = Some(Device { id: f.id.clone(), name: f.name.clone() });
        s.link = Some(Link::Connecting);
        if kind == Kind::Cad {
            s.from_trainer = false;
        }
        self.changed = true;
        if self.ble.is_some() {
            return self.sync();
        }
        self.after(CONNECT_S, Event::Connected(kind, id.to_string()));
    }

    /// Cadence: back to using the trainer's own, or look for a separate sensor.
    pub fn cadence_from_trainer(&mut self, on: bool) {
        let s = &mut self.slots[Kind::Cad.i()];
        s.from_trainer = on;
        s.chosen = None;
        s.link = None;
        self.changed = true;
        if self.ble.is_some() {
            return self.sync();
        }
        if !on && self.searching {
            self.after(1.6, Event::Found(Kind::Cad, Found { id: "sim-cad".into(), name: "Simulated cadence sensor".into(), bars: 2 }));
        }
    }

    /// Try a lost device again right now instead of waiting for the next automatic attempt.
    pub fn retry(&mut self, kind: Kind) {
        let s = &mut self.slots[kind.i()];
        if s.link != Some(Link::Lost) {
            return;
        }
        let Some(d) = s.chosen.clone() else { return };
        s.link = Some(Link::Connecting);
        self.changed = true;
        if self.ble.is_some() {
            self.retry += 1;
            return self.sync();
        }
        self.after(CONNECT_S, Event::Connected(kind, d.id));
    }

    /// Simulation: the device stops answering (battery, out of range...). It comes back later.
    pub fn sim_drop(&mut self, kind: Kind) {
        if self.ble.is_some() {
            return;
        }
        let kind = if kind == Kind::Cad && self.slots[Kind::Cad.i()].from_trainer { Kind::Trainer } else { kind };
        let s = &mut self.slots[kind.i()];
        if s.link != Some(Link::Ok) {
            return;
        }
        let Some(d) = s.chosen.clone() else { return };
        s.link = Some(Link::Lost);
        self.changed = true;
        // A real backend keeps retrying; the simulated device simply answers again later.
        self.after(SIM_BACK_S, Event::Connected(kind, d.id));
    }

    /// Advance the (simulated) radio. Returns true when anything visible changed.
    pub fn tick(&mut self, dt: f64) -> bool {
        self.clock += dt;
        let now = self.clock;
        let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending).into_iter().partition(|(t, _)| *t <= now);
        self.pending = rest;
        let mut events: Vec<Event> = due.into_iter().map(|(_, e)| e).collect();
        if let Some(b) = &self.ble {
            for e in b.events() {
                match e {
                    ble::Event::Found(k, f) => events.push(Event::Found(k, f)),
                    ble::Event::Up(k, id) => events.push(Event::Connected(k, id)),
                    ble::Event::Down(k, id) => events.push(Event::Lost(k, id)),
                }
            }
        }
        for e in events {
            match e {
                Event::Found(kind, f) => {
                    let s = &mut self.slots[kind.i()];
                    if kind == Kind::Cad && s.from_trainer {
                        continue;
                    }
                    if s.found.iter().any(|x| x.id == f.id) {
                        continue;
                    }
                    let id = f.id.clone();
                    s.found.push(f);
                    self.changed = true;
                    // The first one found connects by itself (it's usually the only one around).
                    // Not a power meter: it changes the recorded watts, so the rider picks it.
                    if s.chosen.is_none() && kind != Kind::Power {
                        self.choose(kind, &id);
                    }
                }
                Event::Connected(kind, id) => {
                    let s = &mut self.slots[kind.i()];
                    let ours = s.chosen.as_ref().is_some_and(|d| d.id == id);
                    if ours && matches!(s.link, Some(Link::Connecting | Link::Lost)) {
                        s.link = Some(Link::Ok);
                        self.changed = true;
                        // A trainer measures cadence too: use that unless a sensor was picked.
                        if kind == Kind::Trainer {
                            let c = &mut self.slots[Kind::Cad.i()];
                            if c.chosen.is_none() && !c.from_trainer {
                                c.from_trainer = true;
                                self.sync();
                            }
                        }
                    }
                }
                Event::Lost(kind, id) => {
                    // A connection we had dropped. (A failed attempt while connecting stays
                    // "connecting": the radio keeps trying.)
                    let s = &mut self.slots[kind.i()];
                    if s.chosen.as_ref().is_some_and(|d| d.id == id) && s.link == Some(Link::Ok) {
                        s.link = Some(Link::Lost);
                        self.changed = true;
                    }
                }
            }
        }
        std::mem::take(&mut self.changed)
    }

    pub fn snapshot(&self) -> GearSnapshot {
        let mut cad = self.slots[Kind::Cad.i()].clone();
        if cad.from_trainer {
            cad.link = self.link(Kind::Cad);
        }
        GearSnapshot {
            searching: self.searching,
            simulated: self.ble.is_none(),
            trainer: self.slots[Kind::Trainer.i()].clone(),
            hr: self.slots[Kind::Hr.i()].clone(),
            cad,
            power: self.slots[Kind::Power.i()].clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(g: &mut Gear, secs: f64) {
        for _ in 0..(secs * 4.0) as usize {
            g.tick(0.25);
        }
    }

    #[test]
    fn first_start_finds_and_connects_by_itself() {
        let mut g = Gear::simulated(&Remembered::default());
        assert!(!g.trainer_ok());
        g.search(true);
        run(&mut g, 5.0);
        assert!(g.trainer_ok() && g.hr_ok());
        let s = g.snapshot();
        assert_eq!(s.hr.found.len(), 2, "the neighbour's strap shows up too");
        assert_eq!(s.hr.chosen.unwrap().id, "sim-hr", "but the first one found is used");
        assert!(s.cad.from_trainer, "cadence comes from the trainer");
        assert!(!s.power.found.is_empty() && s.power.chosen.is_none(), "a power meter waits for a tap");
        g.choose(Kind::Power, "sim-power");
        run(&mut g, 2.0);
        assert_eq!(g.snapshot().power.link, Some(Link::Ok));
        g.forget(Kind::Power);
        assert!(g.snapshot().power.chosen.is_none() && g.remembered().power.is_none());
        assert_eq!(s.cad.link, Some(Link::Ok));
    }

    #[test]
    fn remembered_gear_reconnects_and_drops_come_back() {
        let r = Remembered {
            trainer: Some(Device { id: "sim-trainer".into(), name: "T".into() }),
            hr: Some(Device { id: "sim-hr".into(), name: "H".into() }),
            cad: None,
            cad_from_trainer: true,
            power: None,
        };
        let mut g = Gear::simulated(&r);
        run(&mut g, 3.0);
        assert!(g.trainer_ok() && g.hr_ok());

        g.sim_drop(Kind::Trainer);
        assert!(!g.trainer_ok());
        assert_eq!(g.lost(), vec![Kind::Trainer, Kind::Cad], "cadence goes with the trainer");
        run(&mut g, 1.0);
        g.retry(Kind::Trainer);
        run(&mut g, 1.5);
        assert!(g.trainer_ok(), "retry now");

        g.sim_drop(Kind::Hr);
        run(&mut g, SIM_BACK_S + 0.5);
        assert!(g.hr_ok(), "comes back by itself");
        assert_eq!(g.remembered().hr.unwrap().id, "sim-hr");
    }
}
