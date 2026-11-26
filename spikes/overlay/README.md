# Overlay spike (throwaway)

Question: can a small transparent panel stay **on top of fullscreen video** and take clicks and
global hotkeys while the video player has focus? Answering this before building the real app.

The app shows one panel (top-left, 480x170): a watt number with - / + buttons, a clock, and the
state of the global hotkeys Ctrl+Shift+Up / Ctrl+Shift+Down (each press counts as a "hit").

## Run

```
cargo run -- --mode <mode>
```

| mode           | what it tries                                                                 |
|----------------|-------------------------------------------------------------------------------|
| `native`       | default window + "always on top" (on Wayland GTK can't request that)           |
| `x11`          | same, but through XWayland (`GDK_BACKEND=x11`), where keep-above works         |
| `x11-tooltip`  | XWayland, window type "tooltip": KWin stacks popups above active fullscreen    |
| `x11-override` | XWayland, unmanaged (override-redirect) window: KWin doesn't stack it at all   |
| `layer`        | Wayland layer-shell "overlay" layer. Build with `--features layer`; needs the  |
|                | system library (`sudo pacman -S gtk-layer-shell`)                              |

On Windows only `native` applies (topmost window). Needs Rust (rustup, MSVC toolchain) and the
WebView2 runtime (already on Windows 10/11).

`./test-kde.sh <mode>` (KDE Plasma) automates the check: overlay + fullscreen mpv test pattern,
mpv made the active window, screenshot to `out/<mode>.png`.

## Manual check (the real thing)
1. `cargo run -- --mode <mode>`
2. Start your normal player fullscreen: Netflix/YouTube in Firefox and Chrome (F11 and the
   player's own fullscreen button), VLC, mpv.
3. Is the panel visible? Does clicking - / + work, and does the video stay fullscreen afterwards?
4. Do Ctrl+Shift+Up / Down change the watts (hits counter goes up) while the video has focus?

## Results

KDE Plasma 6.8.2 on Wayland, NVIDIA, mpv fullscreen + active (`test-kde.sh`), 2026-11-26:

| mode           | on top of active fullscreen video? | notes                                          |
|----------------|------------------------------------|------------------------------------------------|
| `native`       | no                                  | expected: Wayland ignores keep-above            |
| `x11`          | no                                  | keep-above works, but KWin lifts the active fullscreen window above it |
| `x11-tooltip`  | no                                  | KWin still saw a normal window (type hint didn't take) |
| `x11-override` | **yes**                             | translucent background works, live updates work |
| `layer`        | not tested yet                      | needs `sudo pacman -S gtk-layer-shell`          |

User test, same day, `x11-override` over their normal fullscreen player: "works fine".

**Dragging**: KWin can't move a window it doesn't manage, so in `x11-override` the UI moves the
window itself (pointer screen coordinates -> `drag_move` command -> `set_position`, at most once per
frame; position tracked in Rust). Other modes use the window manager (`startDragging`). A
programmatic move (`--selftest-move x,y`) over active fullscreen mpv works, and the owner confirmed
the mouse drag works (2026-11-26).

Open: layer-shell variant, Windows. Cosmetic: the panel's rounded corners/padding render clipped in
`x11-override` (design comes later). Stop the app with Ctrl+C in its terminal: an override-redirect
window has no taskbar entry.
