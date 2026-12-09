//! The Bluetooth LE radio: finds and connects the trainer (FTMS), heart-rate strap and cadence
//! sensor, keeps them connected, reads their data and sends the ERG target to the trainer.
//!
//! It runs on a thread of its own (btleplug is async; the rest of the app is not). `Gear` tells it
//! what it wants (`Want`: one device id per kind, and whether to search) and drains its `Event`s on
//! every tick; `BleTrainer` reads the live values and sets the target through `Shared`.
//!
//! Device ids are Bluetooth addresses ("AA:BB:CC:DD:EE:FF"), so they stay the same between runs.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use btleplug::api::{
    bleuuid::uuid_from_u16, Central, CentralEvent, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Adapter, Manager, Peripheral, PeripheralId};
use futures::StreamExt;
use tokio::sync::mpsc as tmpsc;
use uuid::Uuid;

use crate::gear::{Found, Kind};
use crate::trainer::{Sample, Trainer};

const FTMS: Uuid = uuid_from_u16(0x1826);
const BIKE_DATA: Uuid = uuid_from_u16(0x2AD2);
const POWER_RANGE: Uuid = uuid_from_u16(0x2AD8);
const CONTROL_POINT: Uuid = uuid_from_u16(0x2AD9);
const MACHINE_STATUS: Uuid = uuid_from_u16(0x2ADA);
const HR: Uuid = uuid_from_u16(0x180D);
const HR_MEASUREMENT: Uuid = uuid_from_u16(0x2A37);
const CSC: Uuid = uuid_from_u16(0x1816);
const CSC_MEASUREMENT: Uuid = uuid_from_u16(0x2A5B);
const CP: Uuid = uuid_from_u16(0x1818);
const CP_MEASUREMENT: Uuid = uuid_from_u16(0x2A63);

/// FTMS control point op codes.
const OP_REQUEST_CONTROL: u8 = 0x00;
const OP_SET_TARGET_POWER: u8 = 0x05;
const OP_START: u8 = 0x07;
const OP_SIM_PARAMS: u8 = 0x11;
const OP_SPIN_DOWN: u8 = 0x13;
const OP_RESPONSE: u8 = 0x80;
const RESULT_NOT_PERMITTED: u8 = 0x05;

/// Don't send the trainer a new target more often than this.
const TARGET_EVERY: Duration = Duration::from_millis(500);
/// After a failed or dropped connection, wait this long before trying the device again.
const BACKOFF: Duration = Duration::from_secs(3);
/// Give up on a connection attempt after this long (the device may be off or out of range).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// No new crank event from a cadence sensor for this long = not pedalling.
const CADENCE_STALE: Duration = Duration::from_secs(3);

/// Latest readings from the connected devices.
#[derive(Clone, Copy, Debug, Default)]
pub struct Live {
    pub power: f64,
    pub trainer_cadence: f64,
    pub sensor_cadence: f64,
    pub hr: f64,
    /// A separate power meter's watts while one is connected; it replaces the trainer's reading.
    pub meter: Option<f64>,
    /// Trainer's wheel speed, km/h (for the spin-down).
    pub speed: f64,
}

/// Spin-down calibration, as the gear screen shows it.
#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cal {
    /// "" | "asking" | "speedup" (pedal above `high` km/h) | "stop" (stop pedalling) | "done" | "failed"
    pub state: String,
    pub low: f64,
    pub high: f64,
    pub speed: f64,
    pub error: String,
}

pub struct Shared {
    live: Mutex<Live>,
    /// ERG target in watts as f64 bits; NaN until the first ride asks for one (until then the
    /// trainer is left alone).
    target: AtomicU64,
    /// Cadence from a separate sensor instead of the trainer.
    sensor_cadence: AtomicBool,
    /// False = a block with ERG off: the trainer rides like a flat road and the rider shifts.
    erg: AtomicBool,
    cal_request: AtomicBool,
    cal: Mutex<Cal>,
}

impl Shared {
    fn target(&self) -> f64 {
        f64::from_bits(self.target.load(Ordering::Relaxed))
    }
    fn live(&self, f: impl FnOnce(&mut Live)) {
        f(&mut self.live.lock().unwrap());
    }
}

/// What the gear wants from the radio. `ids` is indexed by `Kind`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Want {
    pub search: bool,
    pub ids: [Option<String>; 4],
    /// Bumped by "retry now": skip the wait before the next attempt.
    pub retry: u32,
}

pub enum Event {
    Found(Kind, Found),
    Up(Kind, String),
    Down(Kind, String),
}

pub struct Ble {
    cmd: tmpsc::UnboundedSender<Want>,
    events: mpsc::Receiver<Event>,
    shared: Arc<Shared>,
}

impl Ble {
    /// Start the radio thread. Fails when there's no usable Bluetooth adapter.
    pub fn start() -> Result<Ble, String> {
        let shared = Arc::new(Shared {
            live: Mutex::new(Live::default()),
            target: AtomicU64::new(f64::NAN.to_bits()),
            sensor_cadence: AtomicBool::new(false),
            erg: AtomicBool::new(true),
            cal_request: AtomicBool::new(false),
            cal: Mutex::new(Cal::default()),
        });
        let (cmd, cmd_rx) = tmpsc::unbounded_channel();
        let (ev_tx, events) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("bluetooth".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
                    Ok(rt) => rt,
                    Err(e) => return drop(ready_tx.send(Err(e.to_string()))),
                };
                rt.block_on(async move {
                    // Without a Bluetooth service a D-Bus call can hang for 25 s: don't wait that long.
                    let adapter = match tokio::time::timeout(Duration::from_secs(4), first_adapter()).await {
                        Ok(Ok(a)) => a,
                        Ok(Err(e)) => return drop(ready_tx.send(Err(e))),
                        Err(_) => return drop(ready_tx.send(Err("Bluetooth didn't answer".into()))),
                    };
                    let _ = ready_tx.send(Ok(()));
                    radio(adapter, cmd_rx, ev_tx, sh).await;
                });
            })
            .map_err(|e| e.to_string())?;
        ready_rx.recv_timeout(Duration::from_secs(6)).map_err(|_| "Bluetooth didn't answer".to_string())??;
        Ok(Ble { cmd, events, shared })
    }

    pub fn want(&self, w: Want) {
        self.shared.sensor_cadence.store(w.ids[Kind::Cad as usize].is_some(), Ordering::Relaxed);
        let _ = self.cmd.send(w);
    }

    /// Start a spin-down calibration on the trainer.
    pub fn calibrate(&self) {
        *self.shared.cal.lock().unwrap() = Cal { state: "asking".into(), ..Default::default() };
        self.shared.cal_request.store(true, Ordering::Relaxed);
    }

    pub fn cal(&self) -> Cal {
        let mut c = self.shared.cal.lock().unwrap().clone();
        c.speed = self.live().speed;
        c
    }

    pub fn live(&self) -> Live {
        *self.shared.live.lock().unwrap()
    }

    pub fn events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    pub fn trainer(&self) -> BleTrainer {
        BleTrainer { shared: self.shared.clone() }
    }
}

async fn first_adapter() -> Result<Adapter, String> {
    let manager = Manager::new().await.map_err(|e| e.to_string())?;
    let adapters = manager.adapters().await.map_err(|e| e.to_string())?;
    adapters.into_iter().next().ok_or_else(|| "no Bluetooth adapter".to_string())
}

/// The trainer as the engine sees it: live values from the radio, target to the radio.
pub struct BleTrainer {
    shared: Arc<Shared>,
}

impl Trainer for BleTrainer {
    fn name(&self) -> &str {
        "Bluetooth trainer"
    }

    fn set_target(&mut self, watts: f64) {
        self.shared.target.store(watts.max(0.0).to_bits(), Ordering::Relaxed);
    }

    fn set_erg(&mut self, on: bool) {
        self.shared.erg.store(on, Ordering::Relaxed);
    }

    fn tick(&mut self, _dt: f64) -> Sample {
        let l = *self.shared.live.lock().unwrap();
        let cadence = if self.shared.sensor_cadence.load(Ordering::Relaxed) { l.sensor_cadence } else { l.trainer_cadence };
        Sample { power: l.meter.unwrap_or(l.power), cadence, hr: l.hr }
    }
}

// ---------- the radio loop ----------

struct Conn {
    id: String,
    pid: PeripheralId,
    peripheral: Peripheral,
    task: tokio::task::JoinHandle<()>,
}

fn bars(rssi: i16) -> u8 {
    match rssi {
        r if r >= -65 => 3,
        r if r >= -80 => 2,
        _ => 1,
    }
}

/// What a device is, from the services it advertises. A trainer often also advertises cadence or
/// power services; it only counts as a trainer. Power meters often advertise cadence too.
fn kind_of(services: &[Uuid]) -> Option<Kind> {
    if services.contains(&FTMS) {
        Some(Kind::Trainer)
    } else if services.contains(&HR) {
        Some(Kind::Hr)
    } else if services.contains(&CP) {
        Some(Kind::Power)
    } else if services.contains(&CSC) {
        Some(Kind::Cad)
    } else {
        None
    }
}

const KINDS: [Kind; 4] = [Kind::Trainer, Kind::Hr, Kind::Cad, Kind::Power];

async fn radio(adapter: Adapter, mut cmds: tmpsc::UnboundedReceiver<Want>, ev: mpsc::Sender<Event>, shared: Arc<Shared>) {
    let mut central = match adapter.events().await {
        Ok(s) => s,
        Err(e) => return eprintln!("[bluetooth] no events: {e}"),
    };
    let mut want = Want::default();
    let mut conns: [Option<Conn>; 4] = Default::default();
    // Devices seen in range this session: address -> peripheral id.
    let mut seen: HashMap<String, PeripheralId> = HashMap::new();
    let mut addr_of: HashMap<PeripheralId, String> = HashMap::new();
    let mut announced: HashSet<String> = HashSet::new();
    let mut not_before: HashMap<String, Instant> = HashMap::new();
    let mut scanning = false;
    let (done_tx, mut done_rx) = tmpsc::unbounded_channel::<(Kind, String)>();
    let mut tick = tokio::time::interval(Duration::from_secs(1));

    loop {
        tokio::select! {
            w = cmds.recv() => {
                let Some(w) = w else { break };
                if w.retry != want.retry {
                    not_before.clear();
                }
                if w.search && !want.search {
                    announced.clear();
                }
                want = w;
            }
            e = central.next() => {
                let Some(e) = e else { break };
                match e {
                    CentralEvent::DeviceDiscovered(pid)
                    | CentralEvent::DeviceUpdated(pid)
                    | CentralEvent::ServicesAdvertisement { id: pid, .. }
                    | CentralEvent::RssiUpdate { id: pid, .. } => {
                        // One properties lookup per device and search, not one per advert.
                        if let Some(a) = addr_of.get(&pid) {
                            if !want.search || announced.contains(a) {
                                continue;
                            }
                        }
                        let Ok(p) = adapter.peripheral(&pid).await else { continue };
                        let Ok(Some(props)) = p.properties().await else { continue };
                        let Some(rssi) = props.rssi else { continue }; // cached by BlueZ, not in range
                        let addr = props.address.to_string();
                        addr_of.insert(pid.clone(), addr.clone());
                        seen.insert(addr.clone(), pid);
                        if want.search && !announced.contains(&addr) {
                            if let Some(kind) = kind_of(&props.services) {
                                let name = props.local_name.or(props.advertisement_name).unwrap_or_else(|| addr.clone());
                                announced.insert(addr.clone());
                                eprintln!("[bluetooth] found {kind:?} {name:?} {addr} ({rssi} dBm)");
                                let _ = ev.send(Event::Found(kind, Found { id: addr, name, bars: bars(rssi) }));
                            }
                        }
                    }
                    CentralEvent::DeviceDisconnected(pid) => {
                        for k in KINDS {
                            if conns[k as usize].as_ref().is_some_and(|c| c.pid == pid) {
                                let c = conns[k as usize].take().unwrap();
                                c.task.abort();
                                ended(k, &c.id, &shared, &ev, &mut not_before);
                            }
                        }
                    }
                    _ => {}
                }
            }
            d = done_rx.recv() => {
                let Some((k, id)) = d else { break };
                if conns[k as usize].as_ref().is_some_and(|c| c.id == id) {
                    conns[k as usize] = None;
                    ended(k, &id, &shared, &ev, &mut not_before);
                }
            }
            _ = tick.tick() => {
                // A device BlueZ still holds connected (WattForge crashed or was restarted) doesn't
                // advertise, so a scan never finds it: take it from BlueZ's own list instead.
                let missing = want.search || KINDS.iter().any(|&k| want.ids[k as usize].is_some() && conns[k as usize].is_none());
                if missing {
                    for p in adapter.peripherals().await.unwrap_or_default() {
                        if conns.iter().flatten().any(|c| c.pid == p.id()) || !p.is_connected().await.unwrap_or(false) {
                            continue;
                        }
                        let Ok(Some(props)) = p.properties().await else { continue };
                        let Some(kind) = kind_of(&props.services) else { continue };
                        let addr = props.address.to_string();
                        addr_of.insert(p.id(), addr.clone());
                        seen.insert(addr.clone(), p.id());
                        if want.search && !announced.contains(&addr) {
                            let name = props.local_name.or(props.advertisement_name).unwrap_or_else(|| addr.clone());
                            announced.insert(addr.clone());
                            eprintln!("[bluetooth] found {kind:?} {name:?} {addr} (already connected)");
                            let _ = ev.send(Event::Found(kind, Found { id: addr, name, bars: 3 }));
                        }
                    }
                }
            }
        }

        // Reconcile: drop what's no longer wanted, connect what is wanted and in range.
        for k in KINDS {
            let i = k as usize;
            if let Some(c) = &conns[i] {
                if want.ids[i].as_deref() != Some(c.id.as_str()) {
                    let c = conns[i].take().unwrap();
                    c.task.abort();
                    let p = c.peripheral.clone();
                    tokio::spawn(async move { let _ = p.disconnect().await; });
                    clear_live(k, &shared);
                }
            }
            if conns[i].is_some() {
                continue;
            }
            let Some(id) = want.ids[i].clone() else { continue };
            if not_before.get(&id).is_some_and(|t| Instant::now() < *t) {
                continue;
            }
            let Some(pid) = seen.get(&id).cloned() else { continue };
            let Ok(p) = adapter.peripheral(&pid).await else { continue };
            let (sh, tx, done, p2, id2) = (shared.clone(), ev.clone(), done_tx.clone(), p.clone(), id.clone());
            let task = tokio::spawn(async move {
                if let Err(e) = run_device(k, &p2, &id2, &sh, &tx).await {
                    eprintln!("[bluetooth] {k:?} {id2}: {e}");
                }
                let _ = p2.disconnect().await;
                let _ = done.send((k, id2));
            });
            conns[i] = Some(Conn { id, pid, peripheral: p, task });
        }

        let need = want.search || KINDS.iter().any(|&k| want.ids[k as usize].is_some() && conns[k as usize].is_none());
        if need != scanning {
            let r = if need {
                adapter.start_scan(ScanFilter { services: vec![FTMS, HR, CSC, CP] }).await
            } else {
                adapter.stop_scan().await
            };
            match r {
                Ok(()) => scanning = need,
                Err(e) => eprintln!("[bluetooth] scan {}: {e}", if need { "start" } else { "stop" }),
            }
        }
    }
}

/// A connection ended (dropped, failed or the device went away): tell the gear, try again later.
fn ended(k: Kind, id: &str, shared: &Shared, ev: &mpsc::Sender<Event>, not_before: &mut HashMap<String, Instant>) {
    clear_live(k, shared);
    not_before.insert(id.to_string(), Instant::now() + BACKOFF);
    let _ = ev.send(Event::Down(k, id.to_string()));
}

fn clear_live(k: Kind, shared: &Shared) {
    shared.live(|l| match k {
        Kind::Trainer => {
            l.power = 0.0;
            l.trainer_cadence = 0.0;
        }
        Kind::Hr => l.hr = 0.0,
        Kind::Cad => l.sensor_cadence = 0.0,
        Kind::Power => l.meter = None,
    });
}

async fn timed<T, E: std::fmt::Display>(what: &str, f: impl std::future::Future<Output = Result<T, E>>) -> Result<T, String> {
    match tokio::time::timeout(CONNECT_TIMEOUT, f).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(format!("{what}: {e}")),
        Err(_) => Err(format!("{what}: timed out")),
    }
}

/// Connect one device and serve it until it drops.
async fn run_device(kind: Kind, p: &Peripheral, id: &str, shared: &Shared, ev: &mpsc::Sender<Event>) -> Result<(), String> {
    timed("connect", p.connect()).await?;
    timed("discover services", p.discover_services()).await?;
    let chars = p.characteristics();
    let find = |u: Uuid| -> Result<Characteristic, String> {
        chars.iter().find(|c| c.uuid == u).cloned().ok_or_else(|| format!("missing characteristic {u}"))
    };
    let mut notes = timed("notifications", p.notifications()).await?;
    let mut check = tokio::time::interval(Duration::from_millis(250));
    let mut last_check = Instant::now();

    match kind {
        Kind::Trainer => {
            let data = find(BIKE_DATA)?;
            let cp = find(CONTROL_POINT)?;
            let (min_w, max_w) = match find(POWER_RANGE) {
                Ok(r) => p.read(&r).await.ok().and_then(|v| power_range(&v)).unwrap_or((0, 2000)),
                Err(_) => (0, 2000),
            };
            timed("subscribe bike data", p.subscribe(&data)).await?;
            timed("subscribe control point", p.subscribe(&cp)).await?;
            if let Ok(ms) = find(MACHINE_STATUS) {
                let _ = timed("subscribe status", p.subscribe(&ms)).await;
            }
            timed("request control", p.write(&cp, &[OP_REQUEST_CONTROL], WriteType::WithResponse)).await?;
            timed("start", p.write(&cp, &[OP_START], WriteType::WithResponse)).await?;
            let _ = ev.send(Event::Up(kind, id.to_string()));
            eprintln!("[bluetooth] trainer {id} connected (power range {min_w}..{max_w} W)");
            let mut sent: Option<i16> = None;
            let mut sent_at = Instant::now() - TARGET_EVERY;
            let mut sim_sent = false;
            // Power match: with a power meter, steer the trainer so the meter reads the target.
            let mut ratio = 1.0f64;
            loop {
                tokio::select! {
                    n = notes.next() => {
                        let Some(n) = n else { return Ok(()) };
                        if n.uuid == MACHINE_STATUS {
                            // 0x14 = spin-down status: 2 success, 3 error, 4 stop pedalling
                            if let [0x14, st, ..] = n.value[..] {
                                let mut c = shared.cal.lock().unwrap();
                                match st {
                                    0x02 => c.state = "done".into(),
                                    0x03 => { c.state = "failed".into(); c.error = "The trainer said the spin-down failed: try again.".into(); }
                                    0x04 => c.state = "stop".into(),
                                    _ => {}
                                }
                            }
                        } else if n.uuid == BIKE_DATA {
                            let b = bike_data(&n.value);
                            shared.live(|l| {
                                if let Some(w) = b.power { l.power = w.max(0.0); }
                                if let Some(c) = b.cadence { l.trainer_cadence = c; }
                                if let Some(s) = b.speed { l.speed = s; }
                            });
                        } else if n.uuid == CONTROL_POINT {
                            if let [OP_RESPONSE, OP_SPIN_DOWN, result, ..] = n.value[..] {
                                let mut c = shared.cal.lock().unwrap();
                                if result == 0x01 {
                                    c.low = u16_at(&n.value, 3).map_or(0.0, |v| v as f64 / 100.0);
                                    c.high = u16_at(&n.value, 5).map_or(0.0, |v| v as f64 / 100.0);
                                    c.state = "speedup".into();
                                } else {
                                    c.state = "failed".into();
                                    c.error = "This trainer doesn't take a spin-down from apps (many calibrate by themselves).".into();
                                }
                                sent = None;
                            } else if let [OP_RESPONSE, op, result, ..] = n.value[..] {
                                if result != 0x01 {
                                    eprintln!("[bluetooth] trainer said {result:#04x} to op {op:#04x}");
                                }
                                if result == RESULT_NOT_PERMITTED {
                                    // Lost control (another app?): ask again, then resend the target.
                                    let _ = p.write(&cp, &[OP_REQUEST_CONTROL], WriteType::WithResponse).await;
                                    sent = None;
                                }
                            }
                        }
                    }
                    _ = check.tick() => {
                        if last_check.elapsed() >= Duration::from_secs(2) {
                            last_check = Instant::now();
                            if !p.is_connected().await.unwrap_or(false) {
                                return Ok(());
                            }
                        }
                        if shared.cal_request.swap(false, Ordering::Relaxed) {
                            let _ = p.write(&cp, &[OP_REQUEST_CONTROL], WriteType::WithResponse).await;
                            if let Err(e) = timed("spin-down", p.write(&cp, &[OP_SPIN_DOWN, 0x01], WriteType::WithResponse)).await {
                                let mut c = shared.cal.lock().unwrap();
                                c.state = "failed".into();
                                c.error = e;
                            }
                        }
                        if matches!(shared.cal.lock().unwrap().state.as_str(), "asking" | "speedup" | "stop") {
                            continue; // the trainer runs the spin-down: no targets meanwhile
                        }
                        let t = shared.target();
                        if t.is_nan() {
                            continue; // no ride has asked for a target yet: leave the trainer alone
                        }
                        if !shared.erg.load(Ordering::Relaxed) {
                            // ERG off: a flat road (wind 0, grade 0 %, Crr 0.004, CdA 0.51); the rider shifts.
                            if !sim_sent {
                                let _ = timed("flat road", p.write(&cp, &[OP_SIM_PARAMS, 0, 0, 0, 0, 40, 51], WriteType::WithResponse)).await;
                                sim_sent = true;
                                sent = None;
                            }
                            continue;
                        }
                        sim_sent = false;
                        let l = *shared.live.lock().unwrap();
                        if let Some(m) = l.meter {
                            if t > 50.0 && m > 30.0 && l.power > 30.0 {
                                ratio = (ratio * 0.98 + 0.02 * (l.power / m)).clamp(0.85, 1.15);
                            }
                        } else {
                            ratio = 1.0;
                        }
                        let w = ((t * ratio).round() as i64).clamp(min_w as i64, max_w as i64) as i16;
                        if sent != Some(w) && sent_at.elapsed() >= TARGET_EVERY {
                            let [lo, hi] = w.to_le_bytes();
                            timed("set target", p.write(&cp, &[OP_SET_TARGET_POWER, lo, hi], WriteType::WithResponse)).await?;
                            sent = Some(w);
                            sent_at = Instant::now();
                        }
                    }
                }
            }
        }
        Kind::Hr => {
            timed("subscribe heart rate", p.subscribe(&find(HR_MEASUREMENT)?)).await?;
            let _ = ev.send(Event::Up(kind, id.to_string()));
            loop {
                tokio::select! {
                    n = notes.next() => {
                        let Some(n) = n else { return Ok(()) };
                        if n.uuid == HR_MEASUREMENT {
                            if let Some(bpm) = heart_rate(&n.value) {
                                shared.live(|l| l.hr = bpm);
                            }
                        }
                    }
                    _ = check.tick() => {
                        if last_check.elapsed() >= Duration::from_secs(2) {
                            last_check = Instant::now();
                            if !p.is_connected().await.unwrap_or(false) {
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }
        Kind::Cad => {
            timed("subscribe cadence", p.subscribe(&find(CSC_MEASUREMENT)?)).await?;
            let _ = ev.send(Event::Up(kind, id.to_string()));
            let mut crank = CrankCadence::default();
            loop {
                tokio::select! {
                    n = notes.next() => {
                        let Some(n) = n else { return Ok(()) };
                        if n.uuid == CSC_MEASUREMENT {
                            if let Some((revs, time)) = csc_crank(&n.value) {
                                if let Some(rpm) = crank.update(revs, time, Instant::now()) {
                                    shared.live(|l| l.sensor_cadence = rpm);
                                }
                            }
                        }
                    }
                    _ = check.tick() => {
                        if crank.stale(Instant::now()) {
                            shared.live(|l| l.sensor_cadence = 0.0);
                        }
                        if last_check.elapsed() >= Duration::from_secs(2) {
                            last_check = Instant::now();
                            if !p.is_connected().await.unwrap_or(false) {
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }
        Kind::Power => {
            timed("subscribe power", p.subscribe(&find(CP_MEASUREMENT)?)).await?;
            shared.live(|l| l.meter = Some(0.0));
            let _ = ev.send(Event::Up(kind, id.to_string()));
            loop {
                tokio::select! {
                    n = notes.next() => {
                        let Some(n) = n else { return Ok(()) };
                        if n.uuid == CP_MEASUREMENT {
                            if let Some(w) = cycling_power(&n.value) {
                                shared.live(|l| l.meter = Some(w));
                            }
                        }
                    }
                    _ = check.tick() => {
                        if last_check.elapsed() >= Duration::from_secs(2) {
                            last_check = Instant::now();
                            if !p.is_connected().await.unwrap_or(false) {
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---------- parsing (GATT payloads, little endian) ----------

fn u16_at(v: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*v.get(i)?, *v.get(i + 1)?]))
}

fn i16_at(v: &[u8], i: usize) -> Option<i16> {
    u16_at(v, i).map(|x| x as i16)
}

#[derive(Debug, Default, PartialEq)]
pub struct BikeData {
    pub speed: Option<f64>,
    pub power: Option<f64>,
    pub cadence: Option<f64>,
}

/// FTMS Indoor Bike Data (0x2AD2). The flags say which fields follow; a trainer may split its data
/// over several notifications, so only the fields present are returned.
pub fn bike_data(v: &[u8]) -> BikeData {
    let mut out = BikeData::default();
    let Some(flags) = u16_at(v, 0) else { return out };
    let mut i = 2;
    if flags & 0x0001 == 0 {
        out.speed = u16_at(v, i).map(|s| s as f64 / 100.0); // km/h (present when "more data" is 0)
        i += 2;
    }
    if flags & 0x0002 != 0 {
        i += 2; // average speed
    }
    if flags & 0x0004 != 0 {
        out.cadence = u16_at(v, i).map(|c| c as f64 * 0.5);
        i += 2;
    }
    if flags & 0x0008 != 0 {
        i += 2; // average cadence
    }
    if flags & 0x0010 != 0 {
        i += 3; // total distance
    }
    if flags & 0x0020 != 0 {
        i += 2; // resistance level
    }
    if flags & 0x0040 != 0 {
        out.power = i16_at(v, i).map(|p| p as f64);
    }
    out
}

/// FTMS Supported Power Range (0x2AD8): minimum and maximum watts.
fn power_range(v: &[u8]) -> Option<(i16, i16)> {
    Some((i16_at(v, 0)?, i16_at(v, 2)?))
}

/// Heart Rate Measurement (0x2A37): beats per minute.
pub fn heart_rate(v: &[u8]) -> Option<f64> {
    let flags = *v.first()?;
    let bpm = if flags & 0x01 != 0 { u16_at(v, 1)? } else { *v.get(1)? as u16 };
    Some(bpm as f64)
}

/// Cycling Power Measurement (0x2A63): flags (u16), then instantaneous power (i16, watts).
pub fn cycling_power(v: &[u8]) -> Option<f64> {
    Some(i16_at(v, 2)?.max(0) as f64)
}

/// CSC Measurement (0x2A5B): cumulative crank revolutions and the time of the last one (1/1024 s).
pub fn csc_crank(v: &[u8]) -> Option<(u16, u16)> {
    let flags = *v.first()?;
    let mut i = 1;
    if flags & 0x01 != 0 {
        i += 6; // wheel revolutions (u32) + last wheel event time (u16)
    }
    if flags & 0x02 == 0 {
        return None;
    }
    Some((u16_at(v, i)?, u16_at(v, i + 2)?))
}

/// Cadence from a CSC sensor's crank counter: revolutions over time between crank events.
#[derive(Default)]
pub struct CrankCadence {
    last: Option<(u16, u16)>,
    changed: Option<Instant>,
}

impl CrankCadence {
    pub fn update(&mut self, revs: u16, time: u16, now: Instant) -> Option<f64> {
        let prev = self.last.replace((revs, time));
        let (pr, pt) = prev?;
        let dr = revs.wrapping_sub(pr);
        let dt = time.wrapping_sub(pt);
        if dr == 0 || dt == 0 {
            return None; // no new crank event in this notification
        }
        self.changed = Some(now);
        Some(dr as f64 * 60.0 * 1024.0 / dt as f64)
    }

    pub fn stale(&self, now: Instant) -> bool {
        self.changed.is_some_and(|t| now.duration_since(t) > CADENCE_STALE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bike_data_with_speed_cadence_and_power() {
        // flags: cadence (0x04) + power (0x40); speed present (more data = 0)
        // speed 30.00 km/h = 3000, cadence 90 rpm = 180, power 250 W
        let v = [0x44, 0x00, 0xB8, 0x0B, 0xB4, 0x00, 0xFA, 0x00];
        assert_eq!(bike_data(&v), BikeData { speed: bike_data(&v).speed, power: Some(250.0), cadence: Some(90.0) });
    }

    #[test]
    fn bike_data_with_more_fields_and_no_speed() {
        // more data (no speed), avg speed, cadence, distance, resistance, power
        let flags: u16 = 0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020 | 0x0040;
        let mut v = flags.to_le_bytes().to_vec();
        v.extend([0x10, 0x00]); // avg speed
        v.extend([0xA0, 0x00]); // cadence 80 rpm
        v.extend([0x01, 0x02, 0x03]); // distance
        v.extend([0x05, 0x00]); // resistance
        v.extend((-3i16).to_le_bytes()); // power (signed)
        assert_eq!(bike_data(&v), BikeData { speed: bike_data(&v).speed, power: Some(-3.0), cadence: Some(80.0) });
    }

    #[test]
    fn bike_data_split_and_short_packets() {
        assert_eq!(bike_data(&[0x00, 0x00, 0x10, 0x00]), BikeData { speed: Some(0.16), ..Default::default() }, "speed only");
        assert_eq!(bike_data(&[0x44]), BikeData::default(), "too short");
        assert_eq!(bike_data(&[0x44, 0x00, 0xB8, 0x0B, 0xB4]).power, None, "cut off");
    }

    #[test]
    fn heart_rate_8_and_16_bit() {
        assert_eq!(heart_rate(&[0x00, 142]), Some(142.0));
        assert_eq!(heart_rate(&[0x01, 0x2C, 0x01]), Some(300.0));
        assert_eq!(heart_rate(&[0x16, 72, 0x00, 0x03]), Some(72.0), "with RR intervals");
        assert_eq!(heart_rate(&[]), None);
    }

    #[test]
    fn crank_cadence_from_csc() {
        // crank only: revs 10 at t=0, then 11 at t=0.666 s (682/1024) -> 90 rpm
        let a = [0x02, 10, 0, 0, 0];
        let b = [0x02, 11, 0, 0xAA, 0x02];
        let with_wheel = [0x03, 1, 0, 0, 0, 5, 0, 12, 0, 0x55, 0x05];
        assert_eq!(csc_crank(&a), Some((10, 0)));
        assert_eq!(csc_crank(&with_wheel), Some((12, 0x0555)));
        assert_eq!(csc_crank(&[0x01, 1, 0, 0, 0, 5, 0]), None, "wheel only");

        let t0 = Instant::now();
        let mut c = CrankCadence::default();
        assert_eq!(c.update(10, 0, t0), None, "needs two events");
        let rpm = c.update(11, 0x02AA, t0).unwrap();
        assert!((rpm - 90.0).abs() < 0.2, "{rpm}");
        assert_eq!(c.update(11, 0x02AA, t0), None, "repeat of the same event");
        // counters wrap around
        c.update(65535, 65000, t0);
        let rpm = c.update(0, 65000u16.wrapping_add(1024), t0).unwrap();
        assert!((rpm - 60.0).abs() < 0.01);
        assert!(!c.stale(t0) && c.stale(t0 + Duration::from_secs(4)));
    }

    #[test]
    fn power_meter_watts() {
        assert_eq!(cycling_power(&[0x20, 0x00, 0xFA, 0x00, 1, 2, 3, 4]), Some(250.0));
        assert_eq!(cycling_power(&[0x00, 0x00, 0x2C, 0x01]), Some(300.0));
        assert_eq!(cycling_power(&[0x00, 0x00, 0xFF, 0xFF]), Some(0.0), "never negative");
        assert_eq!(cycling_power(&[0x00, 0x00, 0x05]), None);
    }

    #[test]
    fn device_kinds() {
        assert_eq!(kind_of(&[CSC, FTMS, uuid_from_u16(0x1818)]), Some(Kind::Trainer));
        assert_eq!(kind_of(&[HR]), Some(Kind::Hr));
        assert_eq!(kind_of(&[CSC]), Some(Kind::Cad));
        assert_eq!(kind_of(&[CSC, CP]), Some(Kind::Power));
        assert_eq!(kind_of(&[uuid_from_u16(0x180F)]), None);
    }
}

#[cfg(test)]
mod radio_tests {
    /// Manual: `cargo test -- --ignored --nocapture start_reports` shows whether this machine has
    /// a usable adapter and how long finding out takes.
    #[test]
    #[ignore]
    fn start_reports_quickly() {
        let t = std::time::Instant::now();
        let r = super::Ble::start().map(|_| ());
        eprintln!("Ble::start -> {r:?} after {:?}", t.elapsed());
        assert!(t.elapsed() < std::time::Duration::from_secs(7));
    }
}
