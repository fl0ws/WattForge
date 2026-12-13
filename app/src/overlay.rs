//! The floating windows: three ride widgets (power, step, workout), the corner (WattForge's
//! button, ride menu button and the small widget) and the panel that opens above the corner
//! (start, ride menu, settings, gear, ride summary).
//!
//! Linux (KDE Wayland): an ordinary "keep above" window is pushed under an active fullscreen
//! video, so each one is an XWayland override-redirect window that no window manager stacks
//! or moves (see spikes/overlay/README.md). The app moves them itself.
//! Windows: normal topmost windows.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const WIDGETS: [&str; 3] = ["power", "step", "workout"];
pub const CORNER: &str = "corner";
pub const PANEL: &str = "panel";
/// Riding together: the partners' widget (shown in both full and small mode).
pub const TOGETHER: &str = "together";
pub const ALL: [&str; 6] = ["power", "step", "workout", TOGETHER, CORNER, PANEL];

/// Distance from the screen edges (logical px).
const MARGIN: f64 = 24.0;
/// Between the corner and the panel above it.
const GAP: f64 = 12.0;
/// Width kept free for the corner's two buttons when placing the workout widget.
const CORNER_BUTTONS: f64 = 2.0 * 72.0 + 10.0;
/// Full <-> small widget animation.
const FLY_FRAMES: u32 = 14;
const FLY_FRAME: Duration = Duration::from_millis(16);

/// Latest content size per window (logical px), from `fit`.
static SIZES: Mutex<Option<HashMap<String, (f64, f64)>>> = Mutex::new(None);
static FLY: AtomicU64 = AtomicU64::new(0);

fn size_of(label: &str) -> (f64, f64) {
    SIZES.lock().unwrap().as_ref().and_then(|m| m.get(label).copied()).unwrap_or_else(|| estimate(label))
}

/// Size estimates until the page reports its real size (logical px).
fn estimate(label: &str) -> (f64, f64) {
    match label {
        "power" => (430.0, 200.0),
        "step" => (400.0, 150.0),
        CORNER => (72.0, 72.0),
        PANEL => (460.0, 400.0),
        TOGETHER => (1060.0, 470.0),
        _ => (900.0, 180.0),
    }
}

/// Primary monitor: position, size (physical px) and scale.
fn monitor(app: &AppHandle) -> (i32, i32, i32, i32, f64) {
    match app.primary_monitor().ok().flatten() {
        Some(m) => (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32, m.scale_factor()),
        None => (0, 0, 1920, 1080, 1.0),
    }
}

/// Default widget positions (physical px): power top-left, step top-right, workout at the
/// bottom, just left of the corner.
pub fn default_position(app: &AppHandle, label: &str) -> (i32, i32) {
    let (mx, my, mw, mh, s) = monitor(app);
    let px = |v: f64| (v * s).round() as i32;
    let (w, h) = estimate(label);
    match label {
        "power" => (mx + px(MARGIN), my + px(MARGIN)),
        "step" => (mx + mw - px(w + MARGIN), my + px(MARGIN)),
        // Right side, under the step widget.
        TOGETHER => (mx + mw - px(w + MARGIN), my + (mh as f64 * 0.30) as i32),
        _ => (mx + mw - px(MARGIN + CORNER_BUTTONS + 16.0 + w), my + mh - px(h + MARGIN)),
    }
}

pub fn create(app: &AppHandle, label: &str, pos: (i32, i32)) -> tauri::Result<WebviewWindow> {
    let scale = monitor(app).4;
    let (w, h) = estimate(label);
    let page = match label {
        CORNER => "corner.html",
        PANEL => "panel.html",
        TOGETHER => "together.html",
        _ => "overlay.html",
    };
    let win = WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title(format!("WattForge {label}"))
        .inner_size(w, h)
        .position(pos.0 as f64 / scale, pos.1 as f64 / scale)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        // GTK ignores size changes on a non-resizable window, and `fit` needs them. Nobody can
        // grab an edge anyway: the window has no decorations and no window manager.
        .resizable(cfg!(target_os = "linux"))
        .focused(false)
        .visible(false)
        .build()?;
    // WF_MANAGED=1 (debugging): keep them as ordinary window-manager windows.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WF_MANAGED").is_none() {
        make_unmanaged(&win)?;
    }
    Ok(win)
}

/// Turn the (not yet mapped) X11 window into an override-redirect window.
#[cfg(target_os = "linux")]
fn make_unmanaged(win: &WebviewWindow) -> tauri::Result<()> {
    use gtk::prelude::*;
    let gw = win.gtk_window()?;
    // Never take keyboard focus: the player keeps it, so its text fields keep working (and the
    // on-screen keyboard on the Pi, which follows the focused text field, still pops up).
    // wlroots compositors (sway) focus every override-redirect window when it maps or is
    // tapped, unless its type says otherwise; NOTIFICATION is one of the "don't focus" types.
    // We need no keys ourselves: the shortcuts are global.
    gw.set_accept_focus(false);
    gw.set_focus_on_map(false);
    gw.set_type_hint(gtk::gdk::WindowTypeHint::Notification);
    if !gw.is_realized() {
        gw.realize();
    }
    if let Some(gdk_win) = gw.window() {
        gdk_win.set_override_redirect(true);
    }
    Ok(())
}

pub fn show(app: &AppHandle, label: &str, visible: bool) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = if visible { w.show() } else { w.hide() };
    }
}

// ---------- the corner: where the bike button is ----------
// The rider can move the bike button (Settings -> Move the button): its centre is kept as a
// fraction of the screen. The corner window is laid out around it: the menu button and the small
// widget on its left, or on its right when it's close to the left edge (`flip_x`); the gear warning
// above it, or below when it's close to the top (`flip_y`). The panel opens above the corner, or
// below when there's no room.

/// From the corner window's edge to the bike button's centre (row padding 8 + half the 64 px button).
const BTN_C: f64 = 40.0;
/// Room the menu button + small widget need beside the bike button (logical px).
const ROW_ROOM: f64 = 640.0;
/// Room the gear warning needs above the bike button.
const ALERT_ROOM: f64 = 200.0;

static ANCHOR: Mutex<Option<(f64, f64)>> = Mutex::new(None);
static LAYOUT: Mutex<(bool, bool)> = Mutex::new((false, false));

/// The saved bike button spot (fractions of the screen; None = bottom right).
pub fn set_anchor(a: Option<(f64, f64)>) {
    *ANCHOR.lock().unwrap() = a.map(|(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)));
}

pub fn anchor() -> Option<(f64, f64)> {
    *ANCHOR.lock().unwrap()
}

/// The bike button's centre (physical px).
pub fn bike_center(app: &AppHandle) -> (i32, i32) {
    let (mx, my, mw, mh, s) = monitor(app);
    let half = ((BTN_C - 8.0) * s).round() as i32;
    let edge = ((MARGIN + BTN_C) * s).round() as i32;
    let (x, y) = match anchor() {
        Some((fx, fy)) => (mx + (fx * mw as f64).round() as i32, my + (fy * mh as f64).round() as i32),
        None => (mx + mw - edge, my + mh - edge),
    };
    // keep the whole button on the screen
    (x.clamp(mx + half, mx + mw - half), y.clamp(my + half, my + mh - half))
}

/// Move the bike button so its centre is at (x, y) (physical px; while dragging).
pub fn move_bike(app: &AppHandle, x: i32, y: i32) {
    let (mx, my, mw, mh, _) = monitor(app);
    set_anchor(Some(((x - mx) as f64 / mw as f64, (y - my) as f64 / mh as f64)));
    place_fixed(app);
}

/// (flip_x, flip_y) for the current spot.
fn flips(app: &AppHandle) -> (bool, bool) {
    let (mx, my, _, _, s) = monitor(app);
    let (cx, cy) = bike_center(app);
    (((cx - mx) as f64) < ROW_ROOM * s, ((cy - my) as f64) < ALERT_ROOM * s)
}

fn corner_rect(app: &AppHandle) -> (i32, i32, i32, i32) {
    let s = monitor(app).4;
    let (w, h) = size_of(CORNER);
    let (w, h) = ((w * s).round() as i32, (h * s).round() as i32);
    let (cx, cy) = bike_center(app);
    let (fx, fy) = flips(app);
    let c = (BTN_C * s).round() as i32;
    let x = if fx { cx - c } else { cx + c - w };
    let y = if fy { cy - c } else { cy + c - h };
    (x, y, w, h)
}

pub fn place_fixed(app: &AppHandle) {
    let s = monitor(app).4;
    let (cx, cy, cw, ch) = corner_rect(app);
    if let Some(w) = app.get_webview_window(CORNER) {
        let _ = w.set_position(PhysicalPosition::new(cx, cy));
    }
    let (fx, fy) = flips(app);
    if std::mem::replace(&mut *LAYOUT.lock().unwrap(), (fx, fy)) != (fx, fy) {
        use tauri::Emitter;
        let _ = app.emit("corner_layout", serde_json::json!({ "flipX": fx, "flipY": fy }));
    }
    let (pw, ph) = size_of(PANEL);
    let (pw, ph) = ((pw * s).round() as i32, (ph * s).round() as i32);
    let gap = (GAP * s).round() as i32;
    if let Some(w) = app.get_webview_window(PANEL) {
        let (_, my, _, _, _) = monitor(app);
        let x = if fx { cx } else { cx + cw - pw };
        let y = if cy - gap - ph >= my { cy - gap - ph } else { cy + ch + gap };
        let (x, y) = clamp_on_screen(app, x, y, pw, ph);
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
}

/// The corner page asks how to lay itself out (then gets `corner_layout` on changes).
pub fn layout() -> (bool, bool) {
    *LAYOUT.lock().unwrap()
}

/// A page reports its content size (logical px).
pub fn fit(app: &AppHandle, win: &WebviewWindow, width: f64, height: f64) {
    let (w, h) = (width.ceil(), height.ceil());
    SIZES.lock().unwrap().get_or_insert_with(HashMap::new).insert(win.label().to_string(), (w, h));
    let _ = win.set_size(tauri::LogicalSize::new(w, h));
    if matches!(win.label(), CORNER | PANEL) {
        place_fixed(app);
    }
}

/// Redraw every visible window in full. With a transparent window, WebKitGTK only repaints
/// damaged areas and the X server keeps nothing for the rest, so static parts (backgrounds,
/// padding, labels) would stay see-through. Called on every tick.
/// Our windows are cleared every frame and WebKitGTK only redraws what changed, so a partial update
/// (one number) wipes the rest of a widget. Seen on KDE (KWin + XWayland, NVIDIA) and on the Pi
/// (sway + XWayland). So every update that changes something repaints the whole page (the pages
/// nudge their background, common.js `repainter`). `WF_FULL_REPAINT=0` turns that off (to test
/// whether a desktop needs it).
pub fn full_repaint() -> bool {
    static FULL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FULL.get_or_init(|| std::env::var("WF_FULL_REPAINT").as_deref() != Ok("0"))
}

/// On top of that, Rust can queue a GTK redraw of every visible window on each tick (4 Hz), changed
/// or not. Added for KDE; on the Pi (sway) the pages' own repaints are enough and the tick redraw
/// cost ~7 % of a core for nothing. Default: on under KDE only; `WF_TICK_REDRAW=1/0` overrides.
fn tick_redraw() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        full_repaint()
            && match std::env::var("WF_TICK_REDRAW").as_deref() {
                Ok("1") => true,
                Ok("0") => false,
                _ => is_kde(),
            }
    })
}

fn is_kde() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").map_or(false, |d| d.to_uppercase().contains("KDE"))
}

/// The widgets fly out of the corner, or (KDE, `WF_FLY=0`) just fade in place: KWin left
/// flickering trails on the screen where the moving windows had been (2026-12-13).
fn fly() -> bool {
    match std::env::var("WF_FLY").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => !is_kde(),
    }
}

pub fn redraw_all(app: &AppHandle) {
    if !tick_redraw() {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            use gtk::prelude::*;
            for label in ALL {
                if let Some(Ok(gw)) = h.get_webview_window(label).map(|w| w.gtk_window()) {
                    if gw.is_visible() {
                        gw.queue_draw();
                    }
                }
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

/// Keep a window of physical size (w, h) whole on the primary monitor.
pub fn clamp_on_screen(app: &AppHandle, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let (mx, my, mw, mh, _) = monitor(app);
    (x.clamp(mx, (mx + mw - w).max(mx)), y.clamp(my, (my + mh - h).max(my)))
}

pub fn move_to(win: &WebviewWindow, x: i32, y: i32) {
    let _ = win.set_position(PhysicalPosition::new(x, y));
}

fn set_opacity(app: &AppHandle, label: &'static str, v: f64) {
    #[cfg(target_os = "linux")]
    {
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            use gtk::prelude::*;
            if let Some(Ok(gw)) = h.get_webview_window(label).map(|w| w.gtk_window()) {
                gw.set_opacity(v);
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (app, label, v);
}

/// Show or hide the three ride widgets. Animated: they fly out of the corner to their places
/// (and back in), fading as they go. `places` = where each widget lives (physical px).
pub fn set_widgets(app: &AppHandle, show: bool, animate: bool, places: HashMap<String, (i32, i32)>) {
    let token = FLY.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        let (cx, cy, cw, ch) = corner_rect(&app);
        let (ox, oy) = (cx + cw / 2, cy + ch / 2);
        let s = monitor(&app).4;
        let wins: Vec<(&'static str, WebviewWindow, (i32, i32), (i32, i32))> = WIDGETS
            .iter()
            .filter_map(|&l| {
                let w = app.get_webview_window(l)?;
                let (sw, sh) = size_of(l);
                let place = places.get(l).copied().unwrap_or_else(|| default_position(&app, l));
                let start = if fly() { (ox - (sw * s / 2.0) as i32, oy - (sh * s / 2.0) as i32) } else { place };
                Some((l, w, place, start))
            })
            .collect();
        if !animate {
            for (l, w, place, _) in &wins {
                move_to(w, place.0, place.1);
                set_opacity(&app, l, 1.0);
                let _ = if show { w.show() } else { w.hide() };
            }
            return;
        }
        let lerp = |a: (i32, i32), b: (i32, i32), k: f64| {
            ((a.0 as f64 + (b.0 - a.0) as f64 * k).round() as i32, (a.1 as f64 + (b.1 - a.1) as f64 * k).round() as i32)
        };
        if show {
            for (l, w, _, start) in &wins {
                set_opacity(&app, l, 0.0);
                move_to(w, start.0, start.1);
                let _ = w.show();
            }
        }
        for f in 1..=FLY_FRAMES {
            if FLY.load(Ordering::SeqCst) != token {
                return; // a newer switch took over
            }
            let k = f as f64 / FLY_FRAMES as f64;
            let ease = 1.0 - (1.0 - k).powi(3);
            for (l, w, place, start) in &wins {
                let p = if show { lerp(*start, *place, ease) } else { lerp(*place, *start, ease) };
                move_to(w, p.0, p.1);
                set_opacity(&app, l, if show { ease } else { 1.0 - ease });
            }
            std::thread::sleep(FLY_FRAME);
        }
        if !show && FLY.load(Ordering::SeqCst) == token {
            for (l, w, place, _) in &wins {
                let _ = w.hide();
                move_to(w, place.0, place.1);
                set_opacity(&app, l, 1.0);
            }
        }
    });
}
