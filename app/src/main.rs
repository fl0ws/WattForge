//! WattForge: ERG workouts whose widgets float on top of whatever you're watching.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod engine;
mod fit;
mod gear;
mod overlay;
mod recorder;
mod strava;
mod trainer;
mod workout;

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Mutex;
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
    gear: Mutex<Gear>,
    recorder: Mutex<Option<Recorder>>,
    view: Mutex<View>,
    /// Parsed global shortcuts and what they do.
    keys: Mutex<Vec<(Shortcut, Key)>>,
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
    st.gear.lock().unwrap().search(matches!(view, Some("setup" | "gear")));
    overlay::show(app, overlay::PANEL, view.is_some());
    emit_view(app);
    emit_gear(app);
}

// ---------- commands: panel ----------

fn default_free_watts(ftp: f64) -> f64 {
    (ftp * 0.6 / 5.0).round() * 5.0
}

/// Everything the panel shows that isn't live ride data.
#[tauri::command]
fn panel_data(st: State<AppState>) -> Value {
    let c = st.config.lock().unwrap();
    let workouts: Vec<Value> = workout::builtins()
        .iter()
        .map(|w| {
            let steps = w.steps();
            json!({
                "id": w.id,
                "name": w.name,
                "total": steps.iter().map(|s| s.dur).sum::<f64>(),
                "steps": steps,
                "difficulty": c.difficulty.get(&w.id).copied().unwrap_or(1.0),
            })
        })
        .collect();
    let rides: Vec<Ride> = recorder::list(&st.rides_dir).into_iter().take(12).collect();
    json!({
        "ftp": c.ftp,
        "autoPause": c.auto_pause_s,
        "freeWatts": c.free_watts.unwrap_or_else(|| default_free_watts(c.ftp)),
        "last": c.last,
        "workouts": workouts,
        "hotkeys": c.hotkeys,
        "setupDone": c.setup_done,
        "full": c.full,
        "peek": c.peek,
        "strava": { "connected": c.strava.connected(), "athlete": c.strava.athlete, "autoUpload": c.strava.auto_upload },
        "rides": rides,
    })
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

/// The corner's main button: not riding -> the start panel; riding -> full / small widgets.
#[tauri::command]
fn bike(app: AppHandle, st: State<AppState>) {
    let riding = st.engine.lock().unwrap().mode() != Mode::Idle;
    if !riding {
        let setup = !st.config.lock().unwrap().setup_done;
        return panel(app.clone(), st, Some(if setup { "setup" } else { "start" }.into()));
    }
    toggle_size(&app);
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
    finish_recording(&app);
    let name = {
        let mut c = st.config.lock().unwrap();
        let mut e = st.engine.lock().unwrap();
        e.ftp = c.ftp;
        e.auto_pause_s = c.auto_pause_s;
        match kind.as_str() {
            "free" => {
                e.start_free(c.free_watts.unwrap_or_else(|| default_free_watts(c.ftp)));
                c.last = Some("free".into());
            }
            "workout" => {
                let id = id.ok_or("missing workout id")?;
                let w = workout::builtins().into_iter().find(|w| w.id == id).ok_or("unknown workout")?;
                let diff = c.difficulty.get(&id).copied().unwrap_or(1.0);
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
        save_config(&st, &c);
        e.snapshot().name
    };
    match Recorder::start(&st.rides_dir, &name, now_unix()) {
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

/// Finish button: stop, save, show the summary (and send it to Strava if that's on).
#[tauri::command]
fn finish(app: AppHandle, st: State<AppState>) {
    st.engine.lock().unwrap().stop();
    sync_widgets(&app, false);
    let ride = finish_recording(&app);
    emit_ride(&app);
    match ride {
        Some(r) => {
            st.view.lock().unwrap().summary = Some(r.id.clone());
            let auto = {
                let c = st.config.lock().unwrap();
                c.strava.connected() && c.strava.auto_upload
            };
            if auto {
                send_to_strava(&app, &r.id);
            }
            emit_rides(&app);
            open_panel(&app, Some("summary"));
        }
        None => open_panel(&app, None),
    }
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
fn set_settings(app: AppHandle, st: State<AppState>, ftp: Option<f64>, auto_pause: Option<f64>, peek: Option<bool>, auto_upload: Option<bool>) {
    {
        let mut c = st.config.lock().unwrap();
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
        let mut e = st.engine.lock().unwrap();
        e.auto_pause_s = c.auto_pause_s;
        if e.mode() == Mode::Idle {
            e.ftp = c.ftp;
        }
        save_config(&st, &c);
    }
    sync_widgets(&app, true);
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
        let (start, moving, w) = (start.clone(), moving.clone(), win.clone());
        gesture.connect_drag_begin(move |_, _, _| {
            start.set(w.outer_position().map(|p| (p.x, p.y)).ok());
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
                let c = st.config.lock().unwrap();
                save_config(&st, &c);
            }
        });
    }
    // GTK3 widgets don't own their gestures: keep it alive for the window's lifetime (= the app's).
    std::mem::forget(gesture);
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
    for label in overlay::WIDGETS {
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
        e.tick(dt);
        (e.snapshot(), e.sample(), e.pause())
    };
    let riding = snap.mode != Mode::Idle;
    if riding && pause != Pause::Waiting {
        if let Some(r) = st.recorder.lock().unwrap().as_mut() {
            r.sample(now_unix(), sample.0, sample.1, sample.2, pause != Pause::None);
        }
    }
    if riding {
        sync_widgets(app, true);
    }
    let _ = app.emit("ride", snap);
    overlay::redraw_all(app);
}

/// Rides cut off by a crash get finished; uploads that didn't get through are tried again.
fn startup_housekeeping(app: &AppHandle) {
    let st = app.state::<AppState>();
    let recovered = recorder::recover(&st.rides_dir);
    let (connected, auto) = {
        let c = st.config.lock().unwrap();
        (c.strava.connected(), c.strava.auto_upload)
    };
    if !connected {
        return;
    }
    let week_ago = now_unix() - 7 * 86_400;
    for r in recorder::list(&st.rides_dir) {
        let stuck = r.strava.status == "uploading";
        let offline = r.strava.status == "error" && r.strava.error.as_deref().is_some_and(|e| e.starts_with("can't reach"));
        let new_recovered = auto && r.strava.status.is_empty() && recovered.iter().any(|x| x.id == r.id);
        if r.start > week_ago && (stuck || offline || new_recovered) {
            if stuck {
                // An upload cut off by closing the app: clear it so it can go again.
                let mut r2 = r.clone();
                r2.strava.status = String::new();
                let _ = recorder::save(&st.rides_dir, &r2);
            }
            send_to_strava(app, &r.id);
        }
    }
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

    tauri::Builder::default()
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
            panel_data, panel, bike, start, finish, toggle_pause, adjust, set_settings, setup_done, sim_pedal, quit,
            gear, gear_choose, gear_retry, gear_cadence, sim_drop,
            ride, strava_upload, strava_connect, strava_disconnect, open_activity, open_rides_folder,
            log, snapshot, view, trace, paint_mode, widget_pos, drag_move, drag_end, fit, reset_layout
        ])
        .setup(|app| {
            let config_path = app.path().app_config_dir()?.join("config.json");
            let rides_dir = app.path().app_data_dir()?.join("rides");
            let cfg = config::load(&config_path);
            let engine = Engine::new(Box::new(trainer::SimTrainer::new()), cfg.ftp, cfg.auto_pause_s);
            let gear = Gear::new(&cfg.gear);
            let setup = !cfg.setup_done;
            app.manage(AppState {
                engine: Mutex::new(engine),
                config: Mutex::new(cfg),
                config_path,
                rides_dir,
                gear: Mutex::new(gear),
                recorder: Mutex::new(None),
                view: Mutex::new(View::default()),
                keys: Mutex::new(Vec::new()),
            });
            let handle = app.handle().clone();
            register_hotkeys(&handle);

            for label in overlay::ALL {
                let pos = {
                    let c = app.state::<AppState>().config.lock().unwrap().layout.get(label).copied();
                    c.unwrap_or_else(|| overlay::default_position(&handle, label))
                };
                let win = overlay::create(&handle, label, pos)?;
                #[cfg(target_os = "linux")]
                if overlay::WIDGETS.contains(&label) {
                    touch_drag(&handle, &win);
                }
            }
            overlay::place_fixed(&handle);
            overlay::show(&handle, overlay::CORNER, true);
            if setup {
                open_panel(&handle, Some("setup"));
            }
            {
                let h = handle.clone();
                std::thread::spawn(move || startup_housekeeping(&h));
            }

            // Dev/test: `--start free | workout:<id> | random:<minutes>` starts a ride right away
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
                    let r = start(h.clone(), h.state(), kind, Some(rest.clone()), rest.parse().ok());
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
