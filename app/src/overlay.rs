//! The floating widget windows.
//!
//! Linux (KDE Wayland): an ordinary "keep above" window is pushed under an active fullscreen
//! video, so each widget is an XWayland override-redirect window that no window manager stacks
//! or moves (see spikes/overlay/README.md). The app moves it itself (`drag_move`).
//! Windows: a normal topmost window.

use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const WIDGETS: [&str; 3] = ["power", "step", "workout"];

/// Size estimates for the default layout (logical px); each widget resizes to fit its content.
fn estimate(label: &str) -> (f64, f64) {
    match label {
        "power" => (430.0, 200.0),
        "step" => (400.0, 150.0),
        _ => (900.0, 180.0),
    }
}

/// Default positions in physical pixels: power top-left, step top-right, workout bottom-centre
/// of the primary monitor.
pub fn default_position(app: &AppHandle, label: &str) -> (i32, i32) {
    let (mx, my, mw, mh, s) = match app.primary_monitor().ok().flatten() {
        Some(m) => (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32, m.scale_factor()),
        None => (0, 0, 1920, 1080, 1.0),
    };
    let px = |v: f64| (v * s).round() as i32;
    let (w, h) = estimate(label);
    match label {
        "power" => (mx + px(24.0), my + px(24.0)),
        "step" => (mx + mw - px(w + 24.0), my + px(24.0)),
        _ => (mx + (mw - px(w)) / 2, my + mh - px(h + 56.0)),
    }
}

pub fn create(app: &AppHandle, label: &str, pos: (i32, i32)) -> tauri::Result<WebviewWindow> {
    let scale = app.primary_monitor().ok().flatten().map_or(1.0, |m| m.scale_factor());
    let (w, h) = estimate(label);
    let win = WebviewWindowBuilder::new(app, label, WebviewUrl::App("overlay.html".into()))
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
    // WF_MANAGED=1 (debugging): keep widgets as ordinary window-manager windows.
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
    if !gw.is_realized() {
        gw.realize();
    }
    if let Some(gdk_win) = gw.window() {
        gdk_win.set_override_redirect(true);
    }
    Ok(())
}

pub fn show_all(app: &AppHandle, visible: bool) {
    for label in WIDGETS {
        if let Some(w) = app.get_webview_window(label) {
            let _ = if visible { w.show() } else { w.hide() };
        }
    }
}

/// Redraw every widget window in full. With a transparent window, WebKitGTK only repaints
/// damaged areas and the X server keeps nothing for the rest, so static parts (backgrounds,
/// padding, labels) would stay see-through. Called after each state update.
pub fn redraw_all(app: &AppHandle) {
    #[cfg(target_os = "linux")]
    {
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            use gtk::prelude::*;
            for label in WIDGETS {
                if let Some(Ok(gw)) = h.get_webview_window(label).map(|w| w.gtk_window()) {
                    gw.queue_draw();
                }
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

pub fn move_to(win: &WebviewWindow, x: i32, y: i32) {
    let _ = win.set_position(PhysicalPosition::new(x, y));
}
