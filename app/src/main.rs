//! WattForge: ERG workouts whose widgets float on top of whatever you're watching.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod engine;
mod overlay;
mod trainer;
mod workout;

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use config::Config;
use engine::{Engine, Mode};

/// Engine tick / UI update rate.
const TICK: Duration = Duration::from_millis(250);

struct AppState {
    engine: Mutex<Engine>,
    config: Mutex<Config>,
    config_path: PathBuf,
    /// Parsed global shortcuts and what they do.
    keys: Mutex<Vec<(Shortcut, Key)>>,
}

#[derive(Clone, Copy)]
enum Key {
    Harder,
    Easier,
    Pause,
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

fn emit_now(app: &AppHandle) {
    let snap = app.state::<AppState>().engine.lock().unwrap().snapshot();
    let _ = app.emit("ride", snap);
}

// ---------- commands: start screen ----------

#[tauri::command]
fn home(st: State<AppState>) -> Value {
    let c = st.config.lock().unwrap();
    let e = st.engine.lock().unwrap();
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
    json!({
        "ftp": c.ftp,
        "autoPause": c.auto_pause_s,
        "freeWatts": c.free_watts.unwrap_or_else(|| default_free_watts(c.ftp)),
        "last": c.last,
        "trainer": e.trainer.name(),
        "workouts": workouts,
        "hotkeys": c.hotkeys,
    })
}

fn default_free_watts(ftp: f64) -> f64 {
    (ftp * 0.6 / 5.0).round() * 5.0
}

#[tauri::command]
fn start(app: AppHandle, st: State<AppState>, kind: String, id: Option<String>, minutes: Option<u32>) -> Result<(), String> {
    {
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
    }
    overlay::show_all(&app, true);
    emit_now(&app);
    Ok(())
}

#[tauri::command]
fn stop(app: AppHandle, st: State<AppState>) {
    st.engine.lock().unwrap().stop();
    overlay::show_all(&app, false);
    emit_now(&app);
}

#[tauri::command]
fn toggle_pause(app: AppHandle, st: State<AppState>) {
    st.engine.lock().unwrap().toggle_pause();
    emit_now(&app);
}

/// +/- from buttons: `presses` = +1/-1, or +/-5 for a long press.
#[tauri::command]
fn adjust(app: AppHandle, st: State<AppState>, presses: i32) {
    let what = st.engine.lock().unwrap().adjust(presses);
    remember(&st, what);
    emit_now(&app);
}

#[tauri::command]
fn set_settings(st: State<AppState>, ftp: Option<f64>, auto_pause: Option<f64>) {
    let mut c = st.config.lock().unwrap();
    if let Some(f) = ftp {
        c.ftp = f.clamp(50.0, 600.0).round();
    }
    if let Some(a) = auto_pause {
        c.auto_pause_s = a.clamp(0.0, 120.0);
    }
    let mut e = st.engine.lock().unwrap();
    e.auto_pause_s = c.auto_pause_s;
    if e.mode() == Mode::Idle {
        e.ftp = c.ftp;
    }
    save_config(&st, &c);
}

#[tauri::command]
fn sim_pedal(st: State<AppState>, on: bool) {
    st.engine.lock().unwrap().trainer.set_pedaling(on);
}

/// Debug output from a page (shows in the terminal).
#[tauri::command]
fn log(window: WebviewWindow, msg: String) {
    eprintln!("[{}] {msg}", window.label());
}

#[tauri::command]
fn snapshot(st: State<AppState>) -> engine::Snapshot {
    st.engine.lock().unwrap().snapshot()
}

#[tauri::command]
fn trace(st: State<AppState>) -> Vec<(f64, f64)> {
    st.engine.lock().unwrap().trace().to_vec()
}

// ---------- commands: widget windows ----------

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

#[tauri::command]
fn drag_end(st: State<AppState>) {
    let c = st.config.lock().unwrap();
    save_config(&st, &c);
}

/// Resize the calling widget window to its content (logical px).
#[tauri::command]
fn fit(window: WebviewWindow, width: f64, height: f64) {
    let _ = window.set_size(tauri::LogicalSize::new(width.ceil(), height.ceil()));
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
    let what = {
        let mut e = st.engine.lock().unwrap();
        match key {
            Key::Harder => e.adjust(1),
            Key::Easier => e.adjust(-1),
            Key::Pause => {
                e.toggle_pause();
                None
            }
        }
    };
    remember(&st, what);
    emit_now(app);
}

fn register_hotkeys(app: &AppHandle) {
    let st = app.state::<AppState>();
    let hk = st.config.lock().unwrap().hotkeys.clone();
    let mut keys = Vec::new();
    for (text, key) in [(&hk.harder, Key::Harder), (&hk.easier, Key::Easier), (&hk.pause, Key::Pause)] {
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
            home, start, stop, toggle_pause, adjust, set_settings, sim_pedal, snapshot, trace, log,
            widget_pos, drag_move, drag_end, fit, reset_layout
        ])
        .setup(|app| {
            let config_path = app.path().app_config_dir()?.join("config.json");
            let cfg = config::load(&config_path);
            let engine = Engine::new(Box::new(trainer::SimTrainer::new()), cfg.ftp, cfg.auto_pause_s);
            app.manage(AppState {
                engine: Mutex::new(engine),
                config: Mutex::new(cfg),
                config_path,
                keys: Mutex::new(Vec::new()),
            });
            let handle = app.handle().clone();
            register_hotkeys(&handle);

            WebviewWindowBuilder::new(app, "home", WebviewUrl::App("home.html".into()))
                .title("WattForge")
                .inner_size(560.0, 760.0)
                .min_inner_size(420.0, 560.0)
                .build()?;

            for label in overlay::WIDGETS {
                let pos = {
                    let c = app.state::<AppState>().config.lock().unwrap().layout.get(label).copied();
                    c.unwrap_or_else(|| overlay::default_position(&handle, label))
                };
                overlay::create(&handle, label, pos)?;
            }

            // Dev/test: `--start free | workout:<id> | random:<minutes>` starts a ride right away.
            if let Some(what) = std::env::args().skip_while(|a| a != "--start").nth(1) {
                let h = handle.clone();
                let (kind, rest) = what.split_once(':').unwrap_or((what.as_str(), ""));
                let (kind, rest) = (kind.to_string(), rest.to_string());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(800));
                    let r = start(h.clone(), h.state(), kind, Some(rest.clone()), rest.parse().ok());
                    eprintln!("[wattforge] --start: {r:?}");
                });
            }

            // The ride clock: tick the engine and push the state to every window.
            std::thread::spawn(move || {
                let mut prev = Instant::now();
                loop {
                    std::thread::sleep(TICK);
                    let now = Instant::now();
                    let dt = (now - prev).as_secs_f64().min(1.0);
                    prev = now;
                    let snap = {
                        let st = handle.state::<AppState>();
                        let mut e = st.engine.lock().unwrap();
                        e.tick(dt);
                        e.snapshot()
                    };
                    let riding = snap.mode != Mode::Idle;
                    let _ = handle.emit("ride", snap);
                    if riding {
                        overlay::redraw_all(&handle);
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the start screen quits the app (widgets have no close button).
            if window.label() == "home" {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
                    window.app_handle().exit(0);
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running WattForge");
}
