//! Throwaway test: can a small transparent Tauri panel stay on top of fullscreen video?
//! Run with `--mode <m>` (see README.md). Not part of the real app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

struct State {
    mode: String,
    watts: i32,
    hotkey_hits: u32,
    hotkeys: String,
    started: Instant,
    /// Window position in physical pixels. Tracked here because the window manager doesn't
    /// manage (or report on) an override-redirect window.
    pos: (i32, i32),
}

type Shared = Mutex<State>;

/// Our own drag: the window manager can't move a window it doesn't manage (x11-override).
fn own_drag(mode: &str) -> bool {
    mode == "x11-override"
}

fn push(app: &AppHandle) {
    let view = {
        let st = app.state::<Shared>();
        let s = st.lock().unwrap();
        json!({
            "mode": s.mode,
            "watts": s.watts,
            "elapsed": s.started.elapsed().as_secs(),
            "hotkeyHits": s.hotkey_hits,
            "hotkeys": s.hotkeys,
            "x": s.pos.0,
            "y": s.pos.1,
            "ownDrag": own_drag(&s.mode),
        })
    };
    let _ = app.emit("state", view);
}

fn bump_watts(app: &AppHandle, delta: i32, from_hotkey: bool) {
    {
        let st = app.state::<Shared>();
        let mut s = st.lock().unwrap();
        s.watts = (s.watts + delta).clamp(0, 2000);
        if from_hotkey {
            s.hotkey_hits += 1;
        }
    }
    push(app);
}

#[tauri::command]
fn bump(app: AppHandle, delta: i32) {
    bump_watts(&app, delta, false);
}

#[tauri::command]
fn ready(app: AppHandle) {
    push(&app);
}

/// Move the panel to (x, y) physical pixels (used by the UI's own drag handling).
#[tauri::command]
fn drag_move(app: AppHandle, x: i32, y: i32) -> Result<(), String> {
    move_panel(&app, x, y)
}

fn move_panel(app: &AppHandle, x: i32, y: i32) -> Result<(), String> {
    app.state::<Shared>().lock().unwrap().pos = (x, y);
    let win = app.get_webview_window("overlay").ok_or("no overlay window")?;
    win.set_position(tauri::PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())
}

fn parse_xy(s: &str) -> Option<(f64, f64)> {
    let (x, y) = s.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

fn arg(name: &str) -> Option<String> {
    let mut it = std::env::args();
    while let Some(a) = it.next() {
        if a == name {
            return it.next();
        }
    }
    None
}

const HOTKEY_MODS: Modifiers = Modifiers::CONTROL.union(Modifiers::SHIFT);

fn main() {
    let mode = arg("--mode").unwrap_or_else(|| "native".into());
    let (pos_x, pos_y) = arg("--pos").and_then(|p| parse_xy(&p)).unwrap_or((40.0, 40.0));
    // Test hook: move the panel there 2 s after start (checks that moving works at all).
    let selftest_move = arg("--selftest-move").and_then(|p| parse_xy(&p));

    // Both must be set before GTK initialises inside tauri::Builder::run().
    if mode.starts_with("x11") {
        std::env::set_var("GDK_BACKEND", "x11");
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // WebKitGTK's DMABUF renderer draws blank/black transparent windows on NVIDIA.
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }

    tauri::Builder::default()
        .manage(Mutex::new(State {
            mode: mode.clone(),
            watts: 150,
            hotkey_hits: 0,
            hotkeys: String::new(),
            started: Instant::now(),
            pos: (0, 0),
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    if shortcut.matches(HOTKEY_MODS, Code::ArrowUp) {
                        bump_watts(app, 5, true);
                    } else if shortcut.matches(HOTKEY_MODS, Code::ArrowDown) {
                        bump_watts(app, -5, true);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![bump, ready, drag_move])
        .setup(move |app| {
            let win = WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("index.html".into()))
                .title("WattForge overlay test")
                .inner_size(480.0, 170.0)
                .position(pos_x, pos_y)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .focused(false)
                .visible(false)
                .build()?;

            #[cfg(target_os = "linux")]
            linux::apply(&win, &mode)?;
            win.show()?;
            let scale = win.scale_factor().unwrap_or(1.0);
            app.state::<Shared>().lock().unwrap().pos =
                ((pos_x * scale).round() as i32, (pos_y * scale).round() as i32);

            if let Some((x, y)) = selftest_move {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(2));
                    let r = move_panel(&handle, x as i32, y as i32);
                    eprintln!("[overlay-spike] selftest move to {x},{y}: {r:?}");
                });
            }

            let up = Shortcut::new(Some(HOTKEY_MODS), Code::ArrowUp);
            let down = Shortcut::new(Some(HOTKEY_MODS), Code::ArrowDown);
            let hotkeys = match app.global_shortcut().register_multiple([up, down]) {
                Ok(()) => "Ctrl+Shift+Up/Down registered".to_string(),
                Err(e) => format!("hotkeys failed: {e}"),
            };
            eprintln!("[overlay-spike] mode={mode} {hotkeys}");
            app.state::<Shared>().lock().unwrap().hotkeys = hotkeys;

            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(500));
                push(&handle);
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the overlay spike");
}

#[cfg(target_os = "linux")]
mod linux {
    use gtk::prelude::*;

    type R = Result<(), Box<dyn std::error::Error>>;

    /// Linux-only window tweaks per test mode. Called before the window is first shown.
    pub fn apply(win: &tauri::WebviewWindow, mode: &str) -> R {
        let gw = win.gtk_window()?;
        match mode {
            // Plain keep-above (already requested via always_on_top): "native" and "x11".
            "native" | "x11" => {}
            // X11 window type tooltip: KWin stacks popups above active fullscreen windows.
            "x11-tooltip" => gw.set_type_hint(gtk::gdk::WindowTypeHint::Tooltip),
            // Unmanaged X11 window: the window manager doesn't stack it at all (top of everything).
            "x11-override" => {
                if !gw.is_realized() {
                    gw.realize();
                }
                if let Some(gdk_win) = gw.window() {
                    gdk_win.set_override_redirect(true);
                }
            }
            "layer" => layer(&gw)?,
            other => return Err(format!("unknown --mode {other}").into()),
        }
        Ok(())
    }

    #[cfg(feature = "layer")]
    fn layer(gw: &gtk::ApplicationWindow) -> R {
        use gtk_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
        // layer-shell has to be set up before the GTK window is realized.
        if gw.is_realized() {
            gw.unrealize();
        }
        gw.init_layer_shell();
        gw.set_layer(Layer::Overlay);
        gw.set_namespace("wattforge-overlay");
        gw.set_anchor(Edge::Top, true);
        gw.set_anchor(Edge::Left, true);
        gw.set_layer_shell_margin(Edge::Top, 40);
        gw.set_layer_shell_margin(Edge::Left, 40);
        gw.set_keyboard_mode(KeyboardMode::None);
        Ok(())
    }

    #[cfg(not(feature = "layer"))]
    fn layer(_gw: &gtk::ApplicationWindow) -> R {
        Err("built without the `layer` feature (needs the gtk-layer-shell system library)".into())
    }
}
