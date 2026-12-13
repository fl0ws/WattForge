//! WattForge: ERG workouts whose widgets float on top of whatever you're watching.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod engine;
mod fit;
mod gear;
mod library;
mod overlay;
mod recorder;
mod strava;
mod together;
mod trainer;
mod update;
mod ble;
mod workout;

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use config::Config;
use engine::{Engine, Mode, Pause};
use gear::{Gear, Kind};
use recorder::{Recorder, Ride};

/// Engine tick / UI update rate.
const TICK: Duration = Duration::from_millis(250);

struct AppState {
    engine: Mutex<Engine>,
    config: Mutex<Config>,
    config_path: PathBuf,
    rides_dir: PathBuf,
    /// App data dir (synced workouts live here).
    data_dir: PathBuf,
    gear: Mutex<Gear>,
    recorder: Mutex<Option<Recorder>>,
    view: Mutex<View>,
    /// Parsed global shortcuts and what they do.
    keys: Mutex<Vec<(Shortcut, Key)>>,
    /// Riding together (together.rs).
    together: Mutex<together::Together>,
}

/// What's on screen besides the ride itself.
#[derive(Default)]
struct View {
    /// Open panel: "setup" | "start" | "workouts" | "ride" | "settings" | "gear" | "summary" | "rides"
    panel: Option<String>,
    /// Full widgets are out (vs the small widget in the corner).
    widgets_out: bool,
    /// The small widget was asked for during a step-change pop-up: don't pop up again until
    /// this step change is over.
    hold_small: bool,
    /// The ride the summary panel shows.
    summary: Option<String>,
    /// The workout the "Ride together" view asks buddies along to.
    together_pick: Option<String>,
}

#[derive(Clone, Copy)]
enum Key {
    Harder,
    Easier,
    Pause,
    Size,
}

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn save_config(st: &AppState, c: &Config) {
    config::save(&st.config_path, c);
}

/// Remember an adjustment (free-ride watts or a workout's difficulty) for next time.
fn remember(st: &AppState, what: Option<(String, f64)>) {
    let Some((key, value)) = what else { return };
    let mut c = st.config.lock().unwrap();
    if key == "free" {
        c.free_watts = Some(value);
    } else {
        c.difficulty.insert(key, value);
    }
    save_config(st, &c);
}

fn emit_ride(app: &AppHandle) {
    let snap = app.state::<AppState>().engine.lock().unwrap().snapshot();
    let _ = app.emit("ride", snap);
}

fn emit_view(app: &AppHandle) {
    let st = app.state::<AppState>();
    let riding = st.engine.lock().unwrap().mode() != Mode::Idle;
    let full = st.config.lock().unwrap().full;
    let v = st.view.lock().unwrap();
    let _ = app.emit("view", json!({ "panel": v.panel, "full": full, "out": v.widgets_out, "riding": riding, "summary": v.summary }));
}

fn emit_gear(app: &AppHandle) {
    let g = app.state::<AppState>().gear.lock().unwrap().snapshot();
    let _ = app.emit("gear", g);
}

fn emit_rides(app: &AppHandle) {
    let _ = app.emit("rides", Value::Null);
}

/// Bring the full widgets out or put them away (animated when it changes).
fn sync_widgets(app: &AppHandle, animate: bool) {
    let st = app.state::<AppState>();
    let snap = st.engine.lock().unwrap().snapshot();
    let riding = snap.mode != Mode::Idle;
    let around = snap.around_step_change();
    let (full, peek, places) = {
        let c = st.config.lock().unwrap();
        (c.full, c.peek, c.layout.clone())
    };
    let changed = {
        let mut v = st.view.lock().unwrap();
        if !around {
            v.hold_small = false;
        }
        let want = riding && (full || (peek && around && !v.hold_small));
        let changed = v.widgets_out != want;
        v.widgets_out = want;
        changed.then_some(want)
    };
    if let Some(want) = changed {
        overlay::set_widgets(app, want, animate, places);
        emit_view(app);
    }
}

/// Open a panel view (or close the panel with `None`). Searching for devices runs while the
/// setup or gear view is open.
fn open_panel(app: &AppHandle, view: Option<&str>) {
    let st = app.state::<AppState>();
    st.view.lock().unwrap().panel = view.map(str::to_string);
    st.gear.lock().unwrap().search(matches!(view, Some("setup" | "gear" | "connect")));
    // Opening: the page draws the view and sizes the window first, then shows it (`panel_ready`),
    // so it never flashes an empty or old-sized box. A fallback shows it anyway after 0.6 s.
    let open = app.get_webview_window(overlay::PANEL).is_some_and(|w| w.is_visible().unwrap_or(false));
    if view.is_none() {
        overlay::show(app, overlay::PANEL, false);
    } else if !open {
        let (h, want) = (app.clone(), view.map(str::to_string));
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            if h.state::<AppState>().view.lock().unwrap().panel == want {
                overlay::show(&h, overlay::PANEL, true);
            }
        });
    }
    emit_view(app);
    emit_gear(app);
    if matches!(view, Some("start" | "workouts" | "connect")) {
        sync_workouts(app, true);
    }
}

// ---------- commands: panel ----------

fn default_free_watts(ftp: f64) -> f64 {
    (ftp * 0.6 / 5.0).round() * 5.0
}

/// Everything the panel shows that isn't live ride data.
#[tauri::command]
fn panel_data(st: State<AppState>) -> Value {
    let c = st.config.lock().unwrap();
    let mine = library::load(&st.data_dir);
    let favs = library::favs(&st.data_dir);
    let workouts: Vec<Value> = mine
        .iter()
        .map(|w| (w, true))
        .chain(workout::builtins().iter().filter(|b| !mine.iter().any(|m| m.id == b.id)).map(|w| (w, false)).collect::<Vec<_>>())
        .map(|(w, own)| {
            let steps = w.steps();
            json!({
                "id": w.id,
                "name": w.name,
                "description": w.description,
                "total": steps.iter().map(|s| s.dur).sum::<f64>(),
                "steps": steps,
                "difficulty": c.difficulty.get(&w.id).copied().unwrap_or(1.0),
                "own": own,
                "fav": own && favs.contains(&w.id),
            })
        })
        .collect();
    let all = recorder::list(&st.rides_dir);
    let week = week_totals(&all, now_unix());
    let rides: Vec<Ride> = all.into_iter().take(12).collect();
    json!({
        "week": week,
        "plan": library::plan(&st.data_dir),
        "cadenceGuard": c.cadence_guard,
        "maxHr": c.max_hr,
        "hrLimit": c.hr_limit,
        "ftp": c.ftp,
        "autoPause": c.auto_pause_s,
        "freeWatts": c.free_watts.unwrap_or_else(|| default_free_watts(c.ftp)),
        "last": c.last,
        "workouts": workouts,
        "hotkeys": c.hotkeys,
        "setupDone": c.setup_done,
        "full": c.full,
        "peek": c.peek,
        "strongShadow": c.strong_shadow,
        "theme": c.theme,
        "cornerMoved": c.corner.is_some(),
        "update": update::status(),
        "together": st.together.lock().unwrap().view(&st.engine.lock().unwrap().snapshot()),
        "togetherPick": st.view.lock().unwrap().together_pick.clone(),
        "strava": { "connected": c.strava.connected(), "athlete": c.strava.athlete, "autoUpload": c.strava.auto_upload },
        "rides": rides,
        "server": { "url": c.workout_server.url, "name": c.workout_server.name, "connected": !c.workout_server.key.is_empty(), "count": c.workout_server.count, "syncedAt": c.workout_server.synced_at, "error": c.workout_server.error },
    })
}

/// This week's riding (the last 7 days) and the streak: weeks in a row with at least one ride.
fn week_totals(rides: &[Ride], now: i64) -> Value {
    const WEEK: i64 = 7 * 86_400;
    let this: Vec<&Ride> = rides.iter().filter(|r| r.start > now - WEEK && r.moving_s >= 60).collect();
    let mut streak = 0;
    loop {
        let (a, b) = (now - WEEK * (streak + 1), now - WEEK * streak);
        if rides.iter().any(|r| r.start > a && r.start <= b && r.moving_s >= 60) {
            streak += 1;
        } else {
            break;
        }
    }
    json!({
        "rides": this.len(),
        "secs": this.iter().map(|r| r.moving_s).sum::<u32>(),
        "kj": this.iter().map(|r| r.kj).sum::<f64>().round(),
        "km": (this.iter().map(|r| r.distance_km).sum::<f64>() * 10.0).round() / 10.0,
        "tss": this.iter().filter_map(|r| r.tss).sum::<f64>().round(),
        "streak": streak,
    })
}

/// The panel page has drawn `view` and sized its window: show it (if that view is still wanted).
#[tauri::command]
fn panel_ready(app: AppHandle, st: State<AppState>, view: String) {
    if st.view.lock().unwrap().panel.as_deref() == Some(view.as_str()) {
        overlay::show(&app, overlay::PANEL, true);
        overlay::redraw_all(&app);
    }
}

/// Open/close a panel view; the same view again closes it.
#[tauri::command]
fn panel(app: AppHandle, st: State<AppState>, view: Option<String>) {
    let same = st.view.lock().unwrap().panel == view;
    let target = if same { None } else { view };
    if target.is_none() && !st.config.lock().unwrap().setup_done {
        // First start isn't done: closing just goes back to the setup.
        return open_panel(&app, Some("setup"));
    }
    open_panel(&app, target.as_deref());
}

/// The corner's button always opens (or closes) the menu: the start panel, or the ride menu while
/// riding. Full <-> small widgets: tap the small widget, the ride menu's first button, or the hotkey.
#[tauri::command]
fn bike(app: AppHandle, st: State<AppState>) {
    let riding = st.engine.lock().unwrap().mode() != Mode::Idle;
    let setup = !st.config.lock().unwrap().setup_done;
    let view = if riding { "ride" } else if setup { "setup" } else { "start" };
    panel(app.clone(), st, Some(view.into()));
}

/// Small widget tapped, or the ride menu's "Small widget / Full widgets" (`close`: and close the menu).
#[tauri::command]
fn toggle_widgets(app: AppHandle, close: Option<bool>) {
    toggle_size(&app);
    if close == Some(true) {
        open_panel(&app, None);
    }
}

/// Full <-> small widgets. While a step-change pop-up is out, "small" puts it away for now.
fn toggle_size(app: &AppHandle) {
    let st = app.state::<AppState>();
    let out = st.view.lock().unwrap().widgets_out;
    {
        let mut c = st.config.lock().unwrap();
        c.full = !out;
        save_config(&st, &c);
    }
    if out {
        st.view.lock().unwrap().hold_small = true;
    }
    sync_widgets(app, true);
    emit_view(app);
}

#[tauri::command]
fn start(app: AppHandle, st: State<AppState>, kind: String, id: Option<String>, minutes: Option<u32>) -> Result<(), String> {
    // Starting something else ends a ride together.
    leave_together(&app);
    start_ride(&app, &st, &kind, id, minutes, None)
}

/// Start a ride. `given`: a workout that isn't in the library (riding together).
fn start_ride(app: &AppHandle, st: &AppState, kind: &str, id: Option<String>, minutes: Option<u32>, given: Option<workout::Workout>) -> Result<(), String> {
    let app = app.clone();
    finish_recording(&app);
    let name = {
        let mut c = st.config.lock().unwrap();
        let mut e = st.engine.lock().unwrap();
        e.ftp = c.ftp;
        e.auto_pause_s = c.auto_pause_s;
        e.guard = c.cadence_guard;
        e.max_hr = c.max_hr;
        e.hr_limit = c.hr_limit;
        match kind {
            "given" => {
                let w = given.ok_or("missing workout")?;
                let diff = c.difficulty.get(&w.id).copied().unwrap_or(1.0);
                e.start_workout(w, diff);
            }
            "free" => {
                e.start_free(c.free_watts.unwrap_or_else(|| default_free_watts(c.ftp)));
                c.last = Some("free".into());
            }
            "workout" => {
                let id = id.ok_or("missing workout id")?;
                let w = find_workout(&st.data_dir, &id).ok_or("unknown workout")?;
                // The test always runs as written: it measures you.
                let diff = if w.test.is_empty() { c.difficulty.get(&id).copied().unwrap_or(1.0) } else { 1.0 };
                e.start_workout(w, diff);
                c.last = Some(format!("workout:{id}"));
            }
            "random" => {
                let m = minutes.unwrap_or(45).clamp(15, 240);
                let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
                let diff = c.difficulty.get("random").copied().unwrap_or(1.0);
                e.start_workout(workout::random(m, seed), diff);
                c.last = Some(format!("random:{m}"));
            }
            other => return Err(format!("unknown ride kind {other}")),
        }
        save_config(st, &c);
        let s = e.snapshot();
        (s.name, recorder::Meta { ftp: c.ftp, test: s.test, max_hr: c.max_hr })
    };
    let (name, meta) = name;
    match Recorder::start(&st.rides_dir, &name, now_unix(), &meta) {
        Ok(r) => *st.recorder.lock().unwrap() = Some(r),
        Err(e) => eprintln!("[wattforge] can't record this ride: {e}"),
    }
    open_panel(&app, None);
    sync_widgets(&app, true);
    emit_ride(&app);
    emit_view(&app);
    Ok(())
}

/// Close the recording; returns the finished ride, if anything was ridden.
fn finish_recording(app: &AppHandle) -> Option<Ride> {
    let st = app.state::<AppState>();
    let rec = st.recorder.lock().unwrap().take()?;
    match rec.finish() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[wattforge] finishing the recording failed: {e}");
            None
        }
    }
}

/// Finish button: stop, save on this device, show the summary. Nothing leaves the device until
/// the rider taps Save (their server account) or Send to Strava there; Discard puts it aside.
#[tauri::command]
fn finish(app: AppHandle, st: State<AppState>) {
    leave_together(&app);
    st.engine.lock().unwrap().stop();
    sync_widgets(&app, false);
    let ride = finish_recording(&app);
    emit_ride(&app);
    match ride {
        Some(r) => {
            st.view.lock().unwrap().summary = Some(r.id.clone());
            emit_rides(&app);
            open_panel(&app, Some("summary"));
        }
        // Nothing recorded at all (finished within a second): say so instead of just closing.
        None => {
            st.view.lock().unwrap().summary = None;
            open_panel(&app, Some("summary"));
        }
    }
}

#[tauri::command]
fn skip_block(app: AppHandle, st: State<AppState>) {
    if st.together.lock().unwrap().active() {
        return; // the workout is shared
    }
    st.engine.lock().unwrap().skip();
    emit_ride(&app);
}

#[tauri::command]
fn extend_block(app: AppHandle, st: State<AppState>, secs: Option<f64>) {
    if st.together.lock().unwrap().active() {
        return;
    }
    st.engine.lock().unwrap().extend(secs.unwrap_or(60.0).clamp(10.0, 600.0));
    emit_ride(&app);
}

/// The summary's "Use it": a new base watt from a test or a strong ride.
#[tauri::command]
fn use_ftp(app: AppHandle, st: State<AppState>, id: String, watts: f64) {
    {
        let mut c = st.config.lock().unwrap();
        c.ftp = watts.clamp(50.0, 600.0).round();
        let mut e = st.engine.lock().unwrap();
        if e.mode() == Mode::Idle {
            e.ftp = c.ftp;
        }
        save_config(&st, &c);
    }
    // Remember on the ride that it was used (the summary then says so).
    if let Some(mut r) = recorder::load(&st.rides_dir, &id) {
        r.ftp_why = format!("{}:used", r.ftp_why.trim_end_matches(":used"));
        let _ = recorder::save(&st.rides_dir, &r);
    }
    emit_rides(&app);
}

/// Spin-down calibration: start it / read how it's going (None without Bluetooth).
#[tauri::command]
fn calibrate(st: State<AppState>) -> bool {
    st.gear.lock().unwrap().calibrate()
}

#[tauri::command]
fn calibration(st: State<AppState>) -> Option<gear::CalView> {
    st.gear.lock().unwrap().cal()
}

#[tauri::command]
fn toggle_pause(app: AppHandle, st: State<AppState>) {
    st.engine.lock().unwrap().toggle_pause();
    emit_ride(&app);
}

/// +/- from buttons: `presses` = +1/-1, or +/-5 for a long press.
#[tauri::command]
fn adjust(app: AppHandle, st: State<AppState>, presses: i32) {
    let what = st.engine.lock().unwrap().adjust(presses);
    remember(&st, what);
    emit_ride(&app);
}

#[tauri::command]
fn set_settings(
    app: AppHandle,
    st: State<AppState>,
    ftp: Option<f64>,
    auto_pause: Option<f64>,
    peek: Option<bool>,
    auto_upload: Option<bool>,
    strong_shadow: Option<bool>,
    cadence_guard: Option<bool>,
    max_hr: Option<u32>,
    hr_limit: Option<u32>,
    theme: Option<String>,
) {
    {
        let mut c = st.config.lock().unwrap();
        if let Some(t) = theme {
            c.theme = if t == "dark" { "dark".into() } else { "light".into() };
        }
        if let Some(g) = cadence_guard {
            c.cadence_guard = g;
        }
        if let Some(m) = max_hr {
            c.max_hr = (m >= 100).then(|| m.min(230) as u8);
        }
        if let Some(m) = hr_limit {
            c.hr_limit = (m >= 100).then(|| m.min(220) as u8);
        }
        if let Some(f) = ftp {
            c.ftp = f.clamp(50.0, 600.0).round();
        }
        if let Some(a) = auto_pause {
            c.auto_pause_s = a.clamp(0.0, 120.0);
        }
        if let Some(p) = peek {
            c.peek = p;
        }
        if let Some(u) = auto_upload {
            c.strava.auto_upload = u;
        }
        if let Some(v) = strong_shadow {
            c.strong_shadow = v;
            let _ = app.emit("look", json!({ "strongShadow": v }));
        }
        let mut e = st.engine.lock().unwrap();
        e.auto_pause_s = c.auto_pause_s;
        e.guard = c.cadence_guard;
        e.max_hr = c.max_hr;
        e.hr_limit = c.hr_limit;
        if e.mode() == Mode::Idle {
            e.ftp = c.ftp;
        }
        save_config(&st, &c);
    }
    sync_widgets(&app, true);
}

/// How the widgets look (they ask at load; changes come as the "look" event).
#[tauri::command]
fn look(st: State<AppState>) -> Value {
    // Dev/test: WF_LOOK="a b" adds classes to the widget pages (style variants for benchmarks).
    json!({ "strongShadow": st.config.lock().unwrap().strong_shadow, "dev": std::env::var("WF_LOOK").unwrap_or_default() })
}

/// First start is done: from now on the bike button opens the start panel.
#[tauri::command]
fn setup_done(app: AppHandle, st: State<AppState>) {
    {
        let mut c = st.config.lock().unwrap();
        c.setup_done = true;
        save_config(&st, &c);
    }
    open_panel(&app, Some("start"));
}

#[tauri::command]
fn sim_pedal(st: State<AppState>, on: bool) {
    st.engine.lock().unwrap().trainer.set_pedaling(on);
}

#[tauri::command]
fn quit(app: AppHandle) {
    finish_recording(&app);
    app.exit(0);
}

// ---------- commands: gear ----------

#[tauri::command]
fn gear(st: State<AppState>) -> gear::GearSnapshot {
    st.gear.lock().unwrap().snapshot()
}

#[tauri::command]
fn gear_choose(app: AppHandle, st: State<AppState>, kind: String, id: String) {
    if let Some(k) = Kind::parse(&kind) {
        st.gear.lock().unwrap().choose(k, &id);
    }
    emit_gear(&app);
}

#[tauri::command]
fn gear_retry(app: AppHandle, st: State<AppState>, kind: String) {
    if let Some(k) = Kind::parse(&kind) {
        st.gear.lock().unwrap().retry(k);
    }
    emit_gear(&app);
}

#[tauri::command]
fn gear_forget(app: AppHandle, st: State<AppState>, kind: String) {
    if let Some(k) = Kind::parse(&kind) {
        st.gear.lock().unwrap().forget(k);
    }
    emit_gear(&app);
}

#[tauri::command]
fn gear_cadence(app: AppHandle, st: State<AppState>, from_trainer: bool) {
    st.gear.lock().unwrap().cadence_from_trainer(from_trainer);
    emit_gear(&app);
}

/// Simulation: make a device drop out (it comes back by itself).
#[tauri::command]
fn sim_drop(app: AppHandle, st: State<AppState>, kind: String) {
    if let Some(k) = Kind::parse(&kind) {
        st.gear.lock().unwrap().sim_drop(k);
    }
    emit_gear(&app);
    emit_view(&app);
}

// ---------- commands: rides + Strava ----------

#[tauri::command]
fn ride(st: State<AppState>, id: String) -> Option<Ride> {
    recorder::load(&st.rides_dir, &id)
}

/// Upload in the background; the ride's .json keeps the state ("uploading", "done", "error").
fn send_to_strava(app: &AppHandle, id: &str) {
    let st = app.state::<AppState>();
    let dir = st.rides_dir.clone();
    let Some(mut ride) = recorder::load(&dir, id) else { return };
    if ride.strava.status == "uploading" {
        return;
    }
    ride.strava = recorder::Upload { status: "uploading".into(), ..Default::default() };
    let _ = recorder::save(&dir, &ride);
    emit_rides(app);
    let app = app.clone();
    std::thread::spawn(move || {
        let st = app.state::<AppState>();
        let token = {
            let mut c = st.config.lock().unwrap();
            let before = c.strava.access_token.clone();
            let t = strava::access_token(&mut c.strava);
            if c.strava.access_token != before {
                save_config(&st, &c);
            }
            t
        };
        let result = token.and_then(|t| {
            strava::upload(&t, &recorder::fit_path(&dir, &ride.id), &ride.name, &format!("wattforge-{}", ride.id))
        });
        ride.strava = match result {
            Ok(a) => recorder::Upload { status: "done".into(), activity_id: Some(a), error: None },
            Err(e) => match strava::duplicate_of(&e) {
                Some(a) => recorder::Upload { status: "done".into(), activity_id: Some(a), error: None },
                None => recorder::Upload { status: "error".into(), activity_id: None, error: Some(e) },
            },
        };
        let _ = recorder::save(&dir, &ride);
        emit_rides(&app);
    });
}

#[tauri::command]
fn strava_upload(app: AppHandle, id: String) {
    send_to_strava(&app, &id);
}

/// Send a ride to the rider's account on their WattForge server, in the background; the ride's
/// .json keeps the state like Strava's.
fn send_to_server(app: &AppHandle, id: &str) {
    let st = app.state::<AppState>();
    let dir = st.rides_dir.clone();
    let Some(mut ride) = recorder::load(&dir, id) else { return };
    if ride.server.status == "uploading" {
        return;
    }
    ride.server = recorder::Upload { status: "uploading".into(), ..Default::default() };
    let _ = recorder::save(&dir, &ride);
    emit_rides(app);
    let app = app.clone();
    std::thread::spawn(move || {
        let st = app.state::<AppState>();
        let server = st.config.lock().unwrap().workout_server.clone();
        let meta = serde_json::to_value(&ride).unwrap_or_default();
        let start = chrono_free_iso(ride.start);
        let mut meta = meta;
        meta["start"] = json!(start);
        meta["trace"] = json!(recorder::power_trace(&dir, &ride.id, 120));
        let hr = recorder::hr_trace(&dir, &ride.id, 120);
        if hr.iter().any(Option::is_some) {
            meta["hrTrace"] = json!(hr);
        }
        ride.server = match library::upload_ride(&server, &ride.id, &meta, &recorder::fit_path(&dir, &ride.id)) {
            Ok(()) => recorder::Upload { status: "done".into(), ..Default::default() },
            Err(e) => recorder::Upload { status: "error".into(), activity_id: None, error: Some(e) },
        };
        let _ = recorder::save(&dir, &ride);
        emit_rides(&app);
    });
}

/// Unix seconds -> "2026-12-07T10:15:00Z" (for the website).
fn chrono_free_iso(t: i64) -> String {
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

#[tauri::command]
fn server_upload(app: AppHandle, id: String) {
    send_to_server(&app, &id);
}

/// Summary -> Delete: the ride leaves the lists (its files go to `rides/.discarded/`, emptied
/// after 30 days). `back`: the view to show next (the rides list when it was opened from there).
#[tauri::command]
fn ride_discard(app: AppHandle, st: State<AppState>, id: String, back: Option<String>) -> Result<(), String> {
    recorder::discard(&st.rides_dir, &id).map_err(|e| e.to_string())?;
    emit_rides(&app);
    open_panel(&app, back.as_deref());
    Ok(())
}

/// Workout details: the difficulty to start at next time (the same number +/- changes in a ride).
#[tauri::command]
fn set_difficulty(st: State<AppState>, id: String, value: f64) {
    remember(&st, Some((id, (value.clamp(0.5, 1.5) * 100.0).round() / 100.0)));
}

/// Rides list -> a ride: its summary.
#[tauri::command]
fn ride_view(app: AppHandle, st: State<AppState>, id: String) {
    st.view.lock().unwrap().summary = Some(id);
    open_panel(&app, Some("summary"));
}

/// The summary's power graph.
#[tauri::command]
fn ride_trace(st: State<AppState>, id: String) -> Vec<Option<u16>> {
    recorder::power_trace(&st.rides_dir, &id, 120)
}

struct StravaStore(AppHandle);

impl strava::Store for StravaStore {
    fn load(&self) -> config::Strava {
        self.0.state::<AppState>().config.lock().unwrap().strava.clone()
    }
    fn save(&self, s: config::Strava) {
        let st = self.0.state::<AppState>();
        let mut c = st.config.lock().unwrap();
        c.strava = s;
        save_config(&st, &c);
    }
    fn done(&self, result: Result<String, String>) {
        let _ = self.0.emit("strava", json!({ "ok": result.is_ok(), "athlete": result.as_ref().ok(), "error": result.as_ref().err() }));
    }
}

/// Connect Strava: opens the connect page in the browser (keys + Strava's own login).
#[tauri::command]
fn strava_connect(app: AppHandle) -> Result<(), String> {
    let url = strava::connect(StravaStore(app.clone())).map_err(|e| e.to_string())?;
    open_external(&url)
}

// ---------- the rider's workout server (editor/ + server/) ----------

/// A workout by id: the rider's own (from the server) first, then the built-ins.
fn find_workout(data_dir: &std::path::Path, id: &str) -> Option<workout::Workout> {
    library::load(data_dir).into_iter().chain(workout::builtins()).find(|w| w.id == id)
}

/// Fetch the workouts in the background (if a server is set). `quiet`: skip if synced < 1 min ago.
fn sync_workouts(app: &AppHandle, quiet: bool) {
    let st = app.state::<AppState>();
    let server = st.config.lock().unwrap().workout_server.clone();
    if server.url.is_empty() || (quiet && now_unix() - server.synced_at < 60) {
        return;
    }
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::SeqCst) {
        return; // one fetch at a time
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let st = app.state::<AppState>();
        let result = library::sync(&st.data_dir, &server);
        let shown = result.as_ref().ok().and_then(|_| library::display_name(&server));
        BUSY.store(false, Ordering::SeqCst);
        {
            let mut c = st.config.lock().unwrap();
            if c.workout_server.url != server.url {
                return; // changed meanwhile
            }
            match &result {
                Ok(n) => {
                    c.workout_server.count = *n;
                    c.workout_server.synced_at = now_unix();
                    c.workout_server.error.clear();
                    if let Some(n) = shown {
                        c.workout_server.name = n;
                    }
                }
                Err(e) => c.workout_server.error = e.clone(),
            }
            save_config(&st, &c);
        }
        if let Err(e) = &result {
            eprintln!("[wattforge] workout sync: {e}");
        }
        let _ = app.emit("workouts", ());
    });
}

struct ServerStore(AppHandle);

impl library::Store for ServerStore {
    fn load(&self) -> config::WorkoutServer {
        self.0.state::<AppState>().config.lock().unwrap().workout_server.clone()
    }
    fn connected(&self, mut s: config::WorkoutServer, count: usize) {
        let st = self.0.state::<AppState>();
        let mut c = st.config.lock().unwrap();
        s.count = count;
        s.synced_at = now_unix();
        s.error.clear();
        c.workout_server = s;
        save_config(&st, &c);
    }
    fn done(&self, result: Result<usize, String>) {
        let _ = self.0.emit("server", json!({ "ok": result.is_ok(), "count": result.as_ref().ok(), "error": result.as_ref().err() }));
        let _ = self.0.emit("workouts", ());
    }
}

/// Connect the rider's account: opens a page in the browser to type the pairing code.
#[tauri::command]
fn server_connect(app: AppHandle, st: State<AppState>) -> Result<(), String> {
    let url = library::connect(ServerStore(app.clone()), st.data_dir.clone(), library::server_url()).map_err(|e| e.to_string())?;
    open_external(&url)
}

#[tauri::command]
fn server_disconnect(st: State<AppState>) {
    let mut c = st.config.lock().unwrap();
    c.workout_server = config::WorkoutServer::default();
    save_config(&st, &c);
    library::clear(&st.data_dir);
}

/// Fetch now (Settings "Sync now"; the start/workouts views ask quietly).
#[tauri::command]
fn server_sync(app: AppHandle, quiet: Option<bool>) {
    sync_workouts(&app, quiet.unwrap_or(false));
}

/// Forget the tokens (the API key stays, so connecting again is one click).
#[tauri::command]
fn strava_disconnect(st: State<AppState>) {
    let mut c = st.config.lock().unwrap();
    c.strava = config::Strava {
        client_id: c.strava.client_id.clone(),
        client_secret: c.strava.client_secret.clone(),
        auto_upload: c.strava.auto_upload,
        ..Default::default()
    };
    save_config(&st, &c);
}

#[tauri::command]
fn open_activity(id: u64) -> Result<(), String> {
    open_external(&format!("https://www.strava.com/activities/{id}"))
}

/// Show the rides folder (where the .fit files are).
#[tauri::command]
fn open_rides_folder(st: State<AppState>) -> Result<(), String> {
    let _ = std::fs::create_dir_all(&st.rides_dir);
    open_external(&st.rides_dir.to_string_lossy())
}

/// Open a web page or folder with the desktop's default app.
fn open_external(target: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        // Our own GTK/WebKit workarounds must not leak into the browser we start.
        c.env_remove("GDK_BACKEND").env_remove("WEBKIT_DISABLE_DMABUF_RENDERER");
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", target]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(target);
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| format!("couldn't open {target}: {e}"))
}

// ---------- commands: windows ----------

/// Debug output from a page (shows in the terminal).
#[tauri::command]
fn log(window: WebviewWindow, msg: String) {
    eprintln!("[{}] {msg}", window.label());
}

#[tauri::command]
fn snapshot(st: State<AppState>) -> engine::Snapshot {
    st.engine.lock().unwrap().snapshot()
}

/// Ask for a fresh "view" event (pages call this when they load).
#[tauri::command]
fn view(app: AppHandle) {
    emit_view(&app);
}

/// Whether the pages must force full repaints (see `overlay::full_repaint`).
#[tauri::command]
fn paint_mode() -> bool {
    overlay::full_repaint()
}

#[tauri::command]
fn trace(st: State<AppState>) -> Vec<(f64, f64)> {
    st.engine.lock().unwrap().trace().to_vec()
}

/// Current position of the calling widget window (physical px).
#[tauri::command]
fn widget_pos(app: AppHandle, window: WebviewWindow, st: State<AppState>) -> (i32, i32) {
    let label = window.label().to_string();
    let c = st.config.lock().unwrap();
    c.layout.get(&label).copied().unwrap_or_else(|| overlay::default_position(&app, &label))
}

#[tauri::command]
fn drag_move(window: WebviewWindow, st: State<AppState>, x: i32, y: i32) {
    overlay::move_to(&window, x, y);
    st.config.lock().unwrap().layout.insert(window.label().to_string(), (x, y));
}

/// Dragging a widget by touch. WebKitGTK turns touch into its own gestures (a tap becomes a
/// mouse click, a drag a scroll) and never hands the page pointer events for it, so the page's
/// drag code (overlay.js, mouse only in practice) can't see a finger. This GTK gesture watches
/// touches on the window before WebKit does: once a finger moves more than a few pixels it takes
/// the touch over (WebKit gets a cancel, so no click) and moves the window. Taps stay WebKit's.
#[cfg(target_os = "linux")]
fn touch_drag(app: &AppHandle, win: &WebviewWindow) {
    use gtk::prelude::*;
    use std::cell::Cell;
    use std::rc::Rc;
    const SLOP: f64 = 12.0;
    let Ok(gw) = win.gtk_window() else { return };
    let gesture = gtk::GestureDrag::new(&gw);
    gesture.set_touch_only(true);
    gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
    // Where the window was when the finger went down (physical px).
    let start: Rc<Cell<Option<(i32, i32)>>> = Rc::new(Cell::new(None));
    let moving = Rc::new(Cell::new(false));
    {
        let (start, moving, w, app) = (start.clone(), moving.clone(), win.clone(), app.clone());
        gesture.connect_drag_begin(move |_, _, _| {
            // The corner moves by its bike button (only in "Move the button" mode).
            start.set(if w.label() == overlay::CORNER {
                MOVING_CORNER.load(Ordering::SeqCst).then(|| overlay::bike_center(&app))
            } else {
                w.outer_position().map(|p| (p.x, p.y)).ok()
            });
            moving.set(false);
        });
    }
    {
        let (start, moving, w, app) = (start.clone(), moving.clone(), win.clone(), app.clone());
        gesture.connect_drag_update(move |g, ox, oy| {
            let Some((wx, wy)) = start.get() else { return };
            // The finger's movement is the gesture offset: sway keeps reporting a touch relative
            // to where the window was when it began, however we move it. (The root/screen
            // coordinates add the window's *current* position on top, so every move would count
            // twice and the widget would run away from the finger.) XWayland also ends a touch
            // with a bogus event at root (0, 0), offset ~0: skip it, or the widget jumps back.
            let ev = g.last_event(g.current_sequence().as_ref());
            if ev.and_then(|e| e.root_coords()) == Some((0.0, 0.0)) {
                return;
            }
            if !moving.get() {
                if ox.hypot(oy) < SLOP {
                    return;
                }
                moving.set(true);
                g.set_state(gtk::EventSequenceState::Claimed);
            }
            let scale = g.widget().map_or(1, |w| w.scale_factor()) as f64;
            if w.label() == overlay::CORNER {
                overlay::move_bike(&app, wx + (ox * scale).round() as i32, wy + (oy * scale).round() as i32);
                overlay::redraw_all(&app);
                return;
            }
            let size = w.outer_size().map(|s| (s.width as i32, s.height as i32)).unwrap_or((0, 0));
            let (nx, ny) = overlay::clamp_on_screen(&app, wx + (ox * scale).round() as i32, wy + (oy * scale).round() as i32, size.0, size.1);
            overlay::move_to(&w, nx, ny);
            let st = app.state::<AppState>();
            st.config.lock().unwrap().layout.insert(w.label().to_string(), (nx, ny));
            overlay::redraw_all(&app);
        });
    }
    {
        let (moving, app) = (moving.clone(), app.clone());
        gesture.connect_drag_end(move |_, _, _| {
            if moving.replace(false) {
                let st = app.state::<AppState>();
                let mut c = st.config.lock().unwrap();
                if MOVING_CORNER.load(Ordering::SeqCst) {
                    c.corner = overlay::anchor();
                }
                save_config(&st, &c);
            }
        });
    }
    // GTK3 widgets don't own their gestures: keep it alive for the window's lifetime (= the app's).
    std::mem::forget(gesture);
}

// ---------- moving the bike button (Settings -> Move the button) ----------

/// While on, the bike button can be dragged (mouse in corner.js, touch in `touch_drag`) and taps
/// don't open anything; Done (or Settings again) turns it off and saves the spot.
static MOVING_CORNER: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn corner_move(app: AppHandle, st: State<AppState>, on: bool) {
    MOVING_CORNER.store(on, Ordering::SeqCst);
    if on {
        open_panel(&app, None);
    } else {
        let mut c = st.config.lock().unwrap();
        c.corner = overlay::anchor();
        save_config(&st, &c);
    }
    let _ = app.emit("corner_moving", on);
}

/// Back to the bottom-right corner.
#[tauri::command]
fn corner_reset(app: AppHandle, st: State<AppState>) {
    overlay::set_anchor(None);
    overlay::place_fixed(&app);
    let mut c = st.config.lock().unwrap();
    c.corner = None;
    save_config(&st, &c);
}

/// The corner page: its layout, whether it's being moved, and where the bike button is (physical px).
#[tauri::command]
fn corner_state(app: AppHandle) -> Value {
    let (fx, fy) = overlay::layout();
    let (x, y) = overlay::bike_center(&app);
    json!({ "flipX": fx, "flipY": fy, "moving": MOVING_CORNER.load(Ordering::SeqCst), "x": x, "y": y })
}

/// Mouse drag of the bike button (corner.js): its new centre (physical px).
#[tauri::command]
fn corner_drag(app: AppHandle, x: i32, y: i32) {
    if MOVING_CORNER.load(Ordering::SeqCst) {
        overlay::move_bike(&app, x, y);
    }
}

/// Mouse drag of the bike button on Linux: WebKitGTK stops sending the page pointer moves once the
/// pointer leaves the (small) window, so a quick flick lost the button. Instead Rust follows the
/// pointer on the screen (X11, works during the button-held grab) until the button is released.
#[tauri::command]
fn corner_drag_start(app: AppHandle) {
    if !MOVING_CORNER.load(Ordering::SeqCst) {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            use gtk::gdk;
            use gtk::gdk::prelude::*;
            use gtk::glib;
            let Some(display) = gdk::Display::default() else { return };
            let Some(pointer) = display.default_seat().and_then(|s| s.pointer()) else { return };
            let Some(root) = display.default_screen().root_window() else { return };
            let scale = root.scale_factor().max(1);
            let at = move || {
                let (_, x, y, mask) = root.device_position(&pointer);
                (x * scale, y * scale, mask.contains(gdk::ModifierType::BUTTON1_MASK))
            };
            let (px, py, _) = at();
            let (bx, by) = overlay::bike_center(&h);
            let (dx, dy) = (bx - px, by - py);
            glib::timeout_add_local(Duration::from_millis(16), move || {
                let (x, y, down) = at();
                if !down || !MOVING_CORNER.load(Ordering::SeqCst) {
                    let st = h.state::<AppState>();
                    let mut c = st.config.lock().unwrap();
                    c.corner = overlay::anchor();
                    save_config(&st, &c);
                    return glib::ControlFlow::Break;
                }
                overlay::move_bike(&h, x + dx, y + dy);
                overlay::redraw_all(&h);
                glib::ControlFlow::Continue
            });
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

#[tauri::command]
fn drag_end(st: State<AppState>) {
    let c = st.config.lock().unwrap();
    save_config(&st, &c);
}

/// Resize the calling window to its content (logical px).
#[tauri::command]
fn fit(app: AppHandle, window: WebviewWindow, width: f64, height: f64) {
    overlay::fit(&app, &window, width, height);
}

#[tauri::command]
fn reset_layout(app: AppHandle, st: State<AppState>) {
    let mut c = st.config.lock().unwrap();
    c.layout.clear();
    save_config(&st, &c);
    for label in overlay::WIDGETS.into_iter().chain([overlay::TOGETHER]) {
        if let Some(w) = app.get_webview_window(label) {
            let (x, y) = overlay::default_position(&app, label);
            overlay::move_to(&w, x, y);
        }
    }
}

// ---------- global hotkeys ----------

fn on_hotkey(app: &AppHandle, shortcut: &Shortcut) {
    let st = app.state::<AppState>();
    let key = st.keys.lock().unwrap().iter().find(|(s, _)| s == shortcut).map(|(_, k)| *k);
    let Some(key) = key else { return };
    if let Key::Size = key {
        if st.engine.lock().unwrap().mode() != Mode::Idle {
            toggle_size(app);
        }
        return;
    }
    let what = {
        let mut e = st.engine.lock().unwrap();
        match key {
            Key::Harder => e.adjust(1),
            Key::Easier => e.adjust(-1),
            _ => {
                e.toggle_pause();
                None
            }
        }
    };
    remember(&st, what);
    emit_ride(app);
}

fn register_hotkeys(app: &AppHandle) {
    let st = app.state::<AppState>();
    let hk = st.config.lock().unwrap().hotkeys.clone();
    let mut keys = Vec::new();
    for (text, key) in [(&hk.harder, Key::Harder), (&hk.easier, Key::Easier), (&hk.pause, Key::Pause), (&hk.size, Key::Size)] {
        match Shortcut::from_str(text) {
            Ok(s) => match app.global_shortcut().register(s) {
                Ok(()) => keys.push((s, key)),
                Err(e) => eprintln!("[wattforge] hotkey {text}: {e}"),
            },
            Err(e) => eprintln!("[wattforge] hotkey {text} not understood: {e}"),
        }
    }
    *st.keys.lock().unwrap() = keys;
}

// ---------- the clock ----------

fn tick(app: &AppHandle, dt: f64) {
    let st = app.state::<AppState>();
    // Gear first: the engine needs to know what's connected.
    let (gear_changed, trainer_ok, hr_ok, remembered) = {
        let mut g = st.gear.lock().unwrap();
        let changed = g.tick(dt);
        (changed, g.trainer_ok(), g.hr_ok(), g.remembered())
    };
    if gear_changed {
        {
            let mut c = st.config.lock().unwrap();
            if serde_json::to_value(&c.gear).ok() != serde_json::to_value(&remembered).ok() {
                c.gear = remembered;
                save_config(&st, &c);
            }
        }
        emit_gear(app);
        emit_view(app);
    }

    let (snap, sample, pause) = {
        let mut e = st.engine.lock().unwrap();
        e.set_links(trainer_ok, hr_ok);
        // Riding together: the workout clock follows the shared one.
        match st.together.lock().unwrap().follow(e.clock()) {
            Some((hold, jump)) => {
                e.group_hold = hold;
                if let Some(t) = jump {
                    e.set_clock(t);
                }
            }
            None => e.group_hold = false,
        }
        e.tick(dt);
        (e.snapshot(), e.sample(), e.pause())
    };
    let together_on = {
        let mut t = st.together.lock().unwrap();
        t.step(dt, &snap);
        t.active()
    };
    if together_on {
        static TN: AtomicU32 = AtomicU32::new(0);
        if TN.fetch_add(1, Ordering::Relaxed) % 2 == 0 {
            emit_together(app);
        }
    }
    let riding = snap.mode != Mode::Idle;
    // The connection screen shows live readings twice a second, so you can see the gear works.
    {
        static L: AtomicU32 = AtomicU32::new(0);
        let open = matches!(st.view.lock().unwrap().panel.as_deref(), Some("connect" | "gear" | "setup"));
        if open && L.fetch_add(1, Ordering::Relaxed) % 2 == 0 {
            let (p, c, h) = sample;
            // With a power meter the sample's watts are the meter's: show each device its own.
            let (trainer, meter) = match st.gear.lock().unwrap().live() {
                Some(l) => (p.map(|_| l.power), l.meter),
                None => (p, p),
            };
            let _ = app.emit("live", json!({ "power": trainer, "meter": meter, "cadence": c, "hr": h }));
        }
    }
    // Waiting for the first stroke counts as paused: every ride, even one never pedalled, ends
    // with a summary the rider can save or delete.
    if riding {
        if let Some(r) = st.recorder.lock().unwrap().as_mut() {
            r.sample(now_unix(), sample.0, sample.1, sample.2, pause != Pause::None);
        }
    }
    if riding {
        sync_widgets(app, true);
    }
    // The screen gets a new state UI_HZ times a second (the engine and recorder still tick at 4 Hz):
    // every update repaints whole widget windows, the biggest CPU cost on the Pi. Changes that
    // matter right away (pause, step, target, links, mode) go out at once.
    static N: AtomicU32 = AtomicU32::new(0);
    static LAST: Mutex<String> = Mutex::new(String::new());
    let key = format!("{:?}|{:?}|{}|{}|{}|{}|{}", snap.mode, snap.pause, snap.step_index, snap.step_target.round(), snap.finished, snap.trainer_ok, snap.hr_ok);
    let changed = *LAST.lock().unwrap() != key;
    let n = N.fetch_add(1, Ordering::Relaxed);
    if changed || n % ui_every() == 0 {
        *LAST.lock().unwrap() = key;
        let _ = app.emit("ride", snap);
        overlay::redraw_all(app);
    }
}

/// Engine ticks per screen update. `WF_UI_HZ` = screen updates a second (1, 2 or 4; default 2).
fn ui_every() -> u32 {
    static EVERY: OnceLock<u32> = OnceLock::new();
    *EVERY.get_or_init(|| {
        let hz: u32 = std::env::var("WF_UI_HZ").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
        4 / hz.clamp(1, 4)
    })
}

/// Rides cut off by a crash get finished; uploads that didn't get through are tried again.
fn startup_housekeeping(app: &AppHandle) {
    let st = app.state::<AppState>();
    sync_workouts(app, false);
    recorder::recover(&st.rides_dir);
    let (strava, server) = {
        let c = st.config.lock().unwrap();
        (c.strava.connected(), !c.workout_server.key.is_empty())
    };
    // Uploads the rider asked for that didn't get through (app closed, offline) go again.
    let again = |u: &recorder::Upload| {
        u.status == "uploading" || (u.status == "error" && u.error.as_deref().is_some_and(|e| e.starts_with("can't reach")))
    };
    let week_ago = now_unix() - 7 * 86_400;
    for r in recorder::list(&st.rides_dir).into_iter().filter(|r| r.start > week_ago) {
        let (s, v) = (strava && again(&r.strava), server && again(&r.server));
        if !s && !v {
            continue;
        }
        let mut r2 = r.clone();
        if s {
            r2.strava.status = String::new();
        }
        if v {
            r2.server.status = String::new();
        }
        let _ = recorder::save(&st.rides_dir, &r2);
        if s {
            send_to_strava(app, &r.id);
        }
        if v {
            send_to_server(app, &r.id);
        }
    }
    // A fetch that failed (e.g. at boot, before the Wi-Fi is up) is tried again every 30 s until it works,
    // so new workouts from the website arrive without opening the menu.
    loop {
        std::thread::sleep(Duration::from_secs(30));
        let failed = {
            let c = st.config.lock().unwrap();
            !c.workout_server.key.is_empty() && !c.workout_server.error.is_empty()
        };
        if failed {
            sync_workouts(app, false);
        }
    }
}

// ---------- riding together (together.rs) ----------

fn emit_together(app: &AppHandle) {
    let st = app.state::<AppState>();
    let snap = st.engine.lock().unwrap().snapshot();
    let v = st.together.lock().unwrap().view(&snap);
    let _ = app.emit("together", v);
}

fn server(st: &AppState) -> Result<config::WorkoutServer, String> {
    let s = st.config.lock().unwrap().workout_server.clone();
    if s.key.is_empty() {
        return Err("Connect your account first (Settings → Your account)".into());
    }
    Ok(s)
}

/// Out of the ride together (Finish, or starting something else): tell the server, ride on alone.
fn leave_together(app: &AppHandle) {
    let st = app.state::<AppState>();
    let sid = {
        let mut t = st.together.lock().unwrap();
        let sid = t.sid.clone();
        t.leave();
        sid
    };
    st.engine.lock().unwrap().group_hold = false;
    if let (Some(sid), Ok(s)) = (sid, server(&st)) {
        std::thread::spawn(move || {
            let _ = together::act(&s, &sid, "leave", &json!({}));
        });
    }
    overlay::show(app, overlay::TOGETHER, false);
    emit_together(app);
}

/// Into a ride together: remember the session and start the workout it rides.
fn enter_together(app: &AppHandle, session: Value) -> Result<(), String> {
    let st = app.state::<AppState>();
    let w: workout::Workout = serde_json::from_value(session["workout"].clone()).map_err(|e| format!("odd workout from the server: {e}"))?;
    finish_recording(app);
    start_ride(app, &st, "given", None, None, Some(w))?;
    st.together.lock().unwrap().enter(session);
    st.view.lock().unwrap().together_pick = None;
    overlay::show(app, overlay::TOGETHER, true);
    emit_together(app);
    emit_view(app);
    Ok(())
}

/// The workout details' "Ride together": pick buddies for it.
#[tauri::command]
fn together_pick(app: AppHandle, st: State<AppState>, id: String) {
    st.view.lock().unwrap().together_pick = Some(id);
    open_panel(&app, Some("together"));
}

#[tauri::command(async)]
fn together_buddies(st: State<AppState>) -> Result<Value, String> {
    together::buddies(&server(&st)?).map_err(|e| e.1)
}

/// Ask buddies along and start: the ride waits (pedal away) until they've joined and everyone pedals.
#[tauri::command(async)]
fn together_invite(app: AppHandle, st: State<AppState>, id: String, buddies: Vec<i64>) -> Result<(), String> {
    let s = server(&st)?;
    let w = find_workout(&st.data_dir, &id).ok_or("unknown workout")?;
    if !w.test.is_empty() {
        return Err("The ramp test is ridden alone".into());
    }
    let session = together::create(&s, &serde_json::to_value(&w).map_err(|e| e.to_string())?, &buddies).map_err(|e| e.1)?;
    leave_together(&app);
    enter_together(&app, session)
}

/// Join an invite or a planned ride (or get back into the one we were in).
#[tauri::command(async)]
fn together_join(app: AppHandle, st: State<AppState>, id: String) -> Result<(), String> {
    let s = server(&st)?;
    if st.engine.lock().unwrap().mode() != Mode::Idle && !st.together.lock().unwrap().active() {
        finish(app.clone(), st.clone());
    }
    let wid = {
        let t = st.together.lock().unwrap();
        t.invites.iter().chain(t.events.iter()).find(|i| i["id"] == id.as_str()).and_then(|i| i["workoutId"].as_str().map(str::to_string))
    };
    let diff = wid.and_then(|w| st.config.lock().unwrap().difficulty.get(&w).copied()).unwrap_or(1.0);
    let session = together::act(&s, &id, "join", &json!({ "diff": diff })).map_err(|e| e.1)?;
    leave_together(&app);
    enter_together(&app, session)
}

#[tauri::command]
fn together_decline(app: AppHandle, st: State<AppState>, id: String) {
    {
        let mut t = st.together.lock().unwrap();
        t.dismissed.insert(id.clone());
    }
    if let Ok(s) = server(&st) {
        std::thread::spawn(move || {
            let _ = together::act(&s, &id, "decline", &json!({}));
        });
    }
    emit_together(&app);
    let pending = {
        let t = st.together.lock().unwrap();
        t.invites.iter().any(|i| !t.dismissed.contains(i["id"].as_str().unwrap_or("")))
    };
    if !pending && st.view.lock().unwrap().panel.as_deref() == Some("invite") {
        open_panel(&app, None);
    }
}

/// The one who asked: start without the buddies who haven't answered.
#[tauri::command(async)]
fn together_go(app: AppHandle, st: State<AppState>) -> Result<(), String> {
    let s = server(&st)?;
    let sid = st.together.lock().unwrap().sid.clone().ok_or("not riding together")?;
    let v = together::act(&s, &sid, "go", &json!({})).map_err(|e| e.1)?;
    st.together.lock().unwrap().got(v, 0.0);
    emit_together(&app);
    Ok(())
}

#[tauri::command]
fn together_state(st: State<AppState>) -> Value {
    let snap = st.engine.lock().unwrap().snapshot();
    st.together.lock().unwrap().view(&snap)
}

/// Talks to the server: every 2 s while riding together (our state out, the session back), and
/// every 5 s otherwise (invites and planned rides; 15 s while the panel is closed).
fn together_loop(app: AppHandle) {
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let st = app.state::<AppState>();
        let Ok(s) = server(&st) else { continue };
        let snap = st.engine.lock().unwrap().snapshot();
        let riding = snap.mode != Mode::Idle;
        let (sid, body, due_post, due_poll) = {
            let t = st.together.lock().unwrap();
            let open = st.view.lock().unwrap().panel.is_some();
            let every = if open { 5.0 } else { 15.0 };
            (t.sid.clone(), t.state_body(&snap), t.last_post.map_or(true, |p| p.elapsed().as_secs_f64() >= together::POST_S),
             t.last_poll.map_or(true, |p| p.elapsed().as_secs_f64() >= every))
        };
        if let (Some(sid), true) = (sid.clone(), riding) {
            if !due_post {
                continue;
            }
            st.together.lock().unwrap().last_post = Some(Instant::now());
            let t0 = Instant::now();
            match together::act(&s, &sid, "state", &body) {
                Ok(v) => {
                    let mut t = st.together.lock().unwrap();
                    if t.sid.as_deref() == Some(sid.as_str()) {
                        t.got(v, t0.elapsed().as_secs_f64());
                        t.error.clear();
                    }
                }
                // The ride together is over on the server (restarted, or we were left behind): ride on alone.
                Err((404 | 409, e)) => {
                    eprintln!("[together] {e}: riding on alone");
                    let mut t = st.together.lock().unwrap();
                    t.leave();
                    t.error = "The ride together ended: you ride on alone".into();
                    drop(t);
                    st.engine.lock().unwrap().group_hold = false;
                    overlay::show(&app, overlay::TOGETHER, false);
                }
                Err((_, e)) => st.together.lock().unwrap().error = e,
            }
            emit_together(&app);
            continue;
        }
        if !due_poll {
            continue;
        }
        st.together.lock().unwrap().last_poll = Some(Instant::now());
        match together::poll(&s) {
            Ok(v) => {
                let fresh = {
                    let mut t = st.together.lock().unwrap();
                    t.invites = v["invites"].as_array().cloned().unwrap_or_default();
                    t.events = v["events"].as_array().cloned().unwrap_or_default();
                    // Still in a ride together on the server (the app restarted mid-ride): offer to go back.
                    if let (Some(sess), false) = (v["session"].as_object(), t.active()) {
                        let back = json!({ "id": sess["id"], "host": sess["host"], "name": sess["workout"]["name"], "workoutId": sess["workout"]["id"],
                                           "total": sess["workout"]["total"], "back": true, "riders": [] });
                        t.events.insert(0, back);
                    }
                    t.error.clear();
                    let new: Vec<String> = t.invites.iter().filter_map(|i| i["id"].as_str().map(str::to_string))
                        .filter(|id| !t.seen.contains(id) && !t.dismissed.contains(id)).collect();
                    t.seen.extend(new.iter().cloned());
                    !new.is_empty()
                };
                // A new invite: show it (not during a ride: that waits until the ride is done).
                if fresh && !riding {
                    // Dev/test: WF_TOGETHER_JOIN=1 joins it right away.
                    let first = st.together.lock().unwrap().invites.first().and_then(|i| i["id"].as_str().map(str::to_string));
                    match first {
                        Some(id) if std::env::var("WF_TOGETHER_JOIN").as_deref() == Ok("1") => {
                            let r = together_join(app.clone(), app.state(), id);
                            eprintln!("[together] joined by WF_TOGETHER_JOIN: {r:?}");
                        }
                        _ => open_panel(&app, Some("invite")),
                    }
                }
            }
            Err((_, e)) => st.together.lock().unwrap().error = e,
        }
        emit_together(&app);
    }
}

// ---------- updates (update.rs) ----------

#[tauri::command]
fn update_status() -> update::Status {
    update::status()
}

#[tauri::command]
fn update_check(app: AppHandle) {
    std::thread::spawn(move || update::check(&app));
}

/// Never during a ride: the Windows installer closes the app, the Pi restarts its session.
#[tauri::command]
fn update_install(app: AppHandle, st: State<AppState>) -> Result<(), String> {
    if st.engine.lock().unwrap().mode() != Mode::Idle {
        return Err("Finish the ride first".into());
    }
    let dir = st.data_dir.clone();
    std::thread::spawn(move || update::install(&app, &dir));
    Ok(())
}

#[tauri::command]
fn update_later(app: AppHandle) {
    update::later(&app);
}

// ---------- main ----------

fn main() {
    #[cfg(target_os = "linux")]
    {
        // Widgets are XWayland override-redirect windows (see overlay.rs). Must be set before GTK starts.
        std::env::set_var("GDK_BACKEND", "x11");
        if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
            // WebKitGTK's DMABUF renderer draws blank/black transparent windows on NVIDIA.
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }

    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    builder
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        on_hotkey(app, shortcut);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            panel_data, panel, bike, start, finish, toggle_pause, adjust, set_settings, look, setup_done, sim_pedal, quit,
            gear, gear_choose, gear_retry, gear_cadence, gear_forget, skip_block, extend_block, use_ftp, calibrate, calibration, sim_drop,
            ride, strava_upload, server_upload, ride_discard,
            ride_view, set_difficulty, ride_trace, strava_connect, strava_disconnect, server_connect, server_disconnect, server_sync, open_activity, open_rides_folder,
            log, snapshot, view, trace, paint_mode, widget_pos, drag_move, drag_end, fit, reset_layout,
            corner_move, corner_reset, corner_state, corner_drag, corner_drag_start, panel_ready, toggle_widgets,
            update_status, update_check, update_install, update_later,
            together_pick, together_buddies, together_invite, together_join, together_decline, together_go, together_state
        ])
        .setup(|app| {
            let config_path = app.path().app_config_dir()?.join("config.json");
            let data_dir = app.path().app_data_dir()?;
            let rides_dir = data_dir.join("rides");
            let cfg = config::load(&config_path);
            let gear = Gear::new(&cfg.gear);
            let engine = Engine::new(gear.trainer(), cfg.ftp, cfg.auto_pause_s);
            let setup = !cfg.setup_done;
            app.manage(AppState {
                engine: Mutex::new(engine),
                config: Mutex::new(cfg),
                config_path,
                rides_dir,
                data_dir,
                gear: Mutex::new(gear),
                recorder: Mutex::new(None),
                view: Mutex::new(View::default()),
                keys: Mutex::new(Vec::new()),
                together: Mutex::new(together::Together::default()),
            });
            let handle = app.handle().clone();
            register_hotkeys(&handle);

            overlay::set_anchor(app.state::<AppState>().config.lock().unwrap().corner);
            for label in overlay::ALL {
                let pos = {
                    let c = app.state::<AppState>().config.lock().unwrap().layout.get(label).copied();
                    c.unwrap_or_else(|| overlay::default_position(&handle, label))
                };
                let win = overlay::create(&handle, label, pos)?;
                #[cfg(target_os = "linux")]
                if overlay::WIDGETS.contains(&label) || label == overlay::CORNER || label == overlay::TOGETHER {
                    touch_drag(&handle, &win);
                }
            }
            overlay::place_fixed(&handle);
            overlay::show(&handle, overlay::CORNER, true);
            // Every start opens on the connection screen: what's connected and what isn't (known
            // gear reconnects by itself meanwhile); Ride goes on to the start panel.
            open_panel(&handle, Some(if setup { "setup" } else { "connect" }));
            {
                let h = handle.clone();
                std::thread::spawn(move || startup_housekeeping(&h));
            }
            update::background(handle.clone());
            {
                let h = handle.clone();
                std::thread::spawn(move || together_loop(h));
            }

            // Dev/test: `--start free | workout:<id> | random:<minutes> | together:<workout id>:<buddy id>` starts a ride right away
            // (with the simulated gear connected).
            if let Some(what) = std::env::args().skip_while(|a| a != "--start").nth(1) {
                let h = handle.clone();
                let (kind, rest) = what.split_once(':').unwrap_or((what.as_str(), ""));
                let (kind, rest) = (kind.to_string(), rest.to_string());
                std::thread::spawn(move || {
                    let st = h.state::<AppState>();
                    if !st.gear.lock().unwrap().trainer_ok() {
                        st.gear.lock().unwrap().search(true);
                        std::thread::sleep(Duration::from_millis(5000));
                        st.gear.lock().unwrap().search(false);
                    }
                    std::thread::sleep(Duration::from_millis(800));
                    // `together:<workout id>:<buddy user id>` asks a buddy along (riding together, dev/test).
                    let r = if kind == "together" {
                        let (wid, who) = rest.split_once(':').unwrap_or((rest.as_str(), ""));
                        together_invite(h.clone(), h.state(), wid.to_string(), who.split(',').filter_map(|x| x.parse().ok()).collect())
                    } else {
                        start(h.clone(), h.state(), kind, Some(rest.clone()), rest.parse().ok())
                    };
                    eprintln!("[wattforge] --start: {r:?}");
                });
            }

            // The ride clock: tick gear + engine, record, and push the state to every window.
            // Dev/test: WF_SPEED=10 runs the ride clock 10x faster.
            let speed: f64 = std::env::var("WF_SPEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
            std::thread::spawn(move || {
                let mut prev = Instant::now();
                loop {
                    std::thread::sleep(TICK);
                    let now = Instant::now();
                    let dt = (now - prev).as_secs_f64().min(1.0) * speed;
                    prev = now;
                    tick(&handle, dt);
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running WattForge");
}

#[cfg(test)]
mod tests {
    #[test]
    fn iso_dates() {
        assert_eq!(super::chrono_free_iso(1_796_582_525), "2026-12-06T18:42:05Z");
        assert_eq!(super::chrono_free_iso(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(super::chrono_free_iso(0), "1970-01-01T00:00:00Z");
    }
}
