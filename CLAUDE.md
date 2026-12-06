# WattForge — handover

An ERG workout app for indoor cycling (first trainer: Elite Direto XR) whose stats and workout
panels **float semi-transparent on top of whatever the rider is watching** (Netflix in a browser,
VLC, a DVD, a friend's camera feed: the app never knows or cares which player). No 3D world, no map.
First users: the owner and their brother; designed so other people can use it too.

History: until 2026-11-23 this folder was a 3D ride world for a Raspberry Pi 4. That concept was
dropped (the Pi can't get near Zwift/MyWhoosh and copying them was pointless). The old code, maps
and VM are in `/home/thomas/WattForge-3d-archive/` (not in git). Nothing from it is reused.

## Product rules (decided 2026-11-26)
- **Start riding fast** is the headline feature: open app -> devices reconnect by themselves ->
  one tap: Free ride / a favourite / last workout / Random. Target: pedalling within 10 s, <= 2 taps.
- **ERG drives everything** (the app sets target watts on the trainer).
  - Free ride: flat, starts at a default; +/- = 5 W per press, 25 W on long press. The timeline
    draws the changes as you make them.
  - Workout: +/- scales the *whole* workout (difficulty %, ~2 % steps); the app remembers the
    difficulty per workout and starts there next time.
  - Random: pick a duration, a workout is generated (from a seed) when you press start.
- **Base watt = FTP**, one number per rider (roughly the hardest power you could hold for an hour;
  users may not know the term, so say it plainly). Blocks are stored as fractions of base; the
  screen only ever shows watts. Same workout, different riders -> same block at the same time,
  different watts.
- **Effort colours** grey / blue / green / orange / red = easy -> very hard. Bands (fraction of base):
  grey < 0.60, blue 0.60-0.75, green 0.76-0.90, orange 0.91-1.05, red > 1.05.
  Editor: tap a colour to get its default (0.50 / 0.65 / 0.85 / 1.00 / 1.20), then drag to fine-tune;
  the colour follows the value.
- **Blocks**: steady (duration, level), ramp (duration, from -> to), repeat (N x [blocks]).
  Import `.zwo` (Zwift XML, % FTP), `.erg` (minutes vs watts), `.mrc` (minutes vs % FTP); export `.zwo`.
- **Pause**: manual pause (button/key) always; auto-pause after a grace period without pedalling
  (default 10 s, adjustable, can be off). On resume the ERG target ramps back up over a few seconds
  (a full target at ~0 rpm stalls the rider).
- **Input**: touch and mouse on the panels; keyboard binds are user-configurable *global* hotkeys
  (the video player has keyboard focus, so ordinary key events never reach us). Bluetooth button later
  (read directly by the app, not as a fake keyboard, which avoids the focus problem).
- **Panels**: merge MyWhoosh's interval list and bottom profile into one timeline (whole workout,
  "now" marker, countdown on the current block, next block preview). Plus a "now" panel (power vs
  target, cadence, HR) and totals (elapsed, kJ). Panels are movable; positions are saved. Interval
  changes must grab attention (3-2-1 beep + pulse): with a movie on, nobody watches the panels.
  Visual design is to be prototyped later.
- **Ride data**: written to disk every second during the ride (a crash or power cut loses seconds,
  not the ride) -> synced to the owner's server when online -> "Send to Strava" (API upload) and
  "Send to Garmin" (= save FIT + open Garmin Connect's import page; Garmin's API is closed to small
  apps). FIT export always available.
- **Server**: optional and self-hostable, Docker on the owner's Proxmox VM (Ubuntu Server + Docker).
  Other people's heart-rate data is health data (GDPR) -> they run their own or opt in.
- **Platforms**: Linux and Windows first. The owner's machine is KDE Plasma on **Wayland**.
- **Power on screen** is a 3 s average refreshed 4x a second (raw power jumps with every pedal
  stroke); recording and kJ use the raw values.
- **Small widget** (watts, HR, next step) vs full widgets, toggled from WattForge's corner button.
  "Pop up at step changes" (setting, default on): the full widgets fly out of the small one for the
  last 5 s of a step and the first 10 s of the next. Dropped devices reconnect by themselves; a
  lost trainer pauses the ride, a lost HR strap only blanks HR.
- **Kiosk ("WattForge OS", secondary project)**: Raspberry Pi 4 + 24" touchscreen, landscape
  1920x1080, Chromium kiosk (Widevine for Netflix) with its own launcher; WattForge floats on top.
  The two stay separate: the kiosk does streaming tiles, sound, brightness, headset, power and its
  own settings (bottom-left corner: Home + quick controls that pop up over the film); WattForge owns
  the bottom-right corner and never knows what plays. Home keeps the streaming tab open, so
  "Continue" resumes the film. Mockup: `design/kiosk.html`.
- **Later** (don't design against it): multiplayer = same workout + same start time (+ same seed),
  each rider's difficulty visible to the others; pausing in multiplayer is an open question.
  Bluetooth bar button. More sync targets (intervals.icu, TrainingPeaks via FIT).

## Planned architecture
Tauri 2: Rust core + web UI (system webview: WebKitGTK on Linux, WebView2 on Windows).
- Rust: BLE (btleplug) for FTMS trainer (0x1826: Indoor Bike Data, Control Point -> Set Target
  Power), heart rate (0x180D), cadence (0x1816 CSC, or from the trainer); workout engine; recorder;
  FIT writer; sync client; global hotkeys; overlay window management.
- Web UI: overlay panels (transparent always-on-top window(s)), start screen, workout editor, settings.
- Server (later in v1): small HTTP API + storage in Docker; stores rides and workouts per rider.

## The app (`app/`, Tauri 2, no Node: the UI is plain HTML/JS in `app/ui/`)
```
cd app && cargo run                         # corner button bottom-right; first start opens the setup
cargo run -- --start free                   # dev: start right away (free | workout:<id> | random:<min>)
WF_SPEED=6 cargo run -- --start workout:over-unders   # dev: ride clock 6x faster
XDG_CONFIG_HOME=/tmp/x XDG_DATA_HOME=/tmp/x cargo run # dev: fresh settings + rides (clean first start)
cargo test                                  # engine, gear, recorder, FIT, Strava connect page
```
Windows (all override-redirect on Linux, `WF_MANAGED=1` = normal windows for debugging; each page
resizes its window to its content via `fit`):
- **corner** (`ui/corner.*`, fixed bottom-right): bike button (not riding: start panel; riding: full
  <-> small widgets), ride menu button, the small widget, and a red warning when gear drops out.
- **panel** (`ui/panel.*`, opens above the corner): views setup (gear + base watt), start, workouts,
  ride menu (pause, size, +/-, gear, settings, finish, sim controls), settings, gear, summary, rides.
  Rust owns which view is open (`panel` command, `view` event).
- **power / step / workout** (`ui/overlay.*`): the full widgets; draggable, positions saved. They fly
  out of / back into the corner (Rust moves the windows + GTK opacity, `overlay::set_widgets`).
- `ui/common.js` shared helpers (fit, repaint nudge, zone colours).

Rust (`src/`):
- `engine.rs` ride state: ERG target, clock, pause (manual / auto / "waiting" for the first stroke /
  "lost" trainer), 5 s ease-in, free-ride history, kJ, 3 s power average for the screen,
  `around_step_change()` for the pop-up. Ticked at 4 Hz by `tick()` in `main.rs`.
- `gear.rs` trainer / HR / cadence: search, auto-connect the first found, switch, retry, drops come
  back by themselves, cadence from the trainer. Only a simulated radio so far (`sim_drop` to test).
- `trainer.rs` `Trainer` trait + `SimTrainer` (virtual rider). Bluetooth FTMS comes later.
- `recorder.rs` one CSV line per second while riding (fsync every 5 s) in the data dir
  (Linux `~/.local/share/net.wattforge.app/rides/`); at Finish -> `.fit` + `.json` (totals, Strava
  state). A CSV without `.json` at startup = crashed ride, finished then.
- `fit.rs` minimal FIT activity writer (records, pause events, lap, session cycling/indoor, activity);
  checked against the `fitparser` crate in tests.
- `strava.rs` connect: local page on 127.0.0.1 (paste the rider's own API app Client ID/Secret, then
  Strava OAuth, scope `activity:write`); upload `.fit` + poll until processed; refresh tokens.
  Auto-upload after Finish (setting, default on); stuck/offline uploads retried at startup.
  Strava API apps start with room for 1 athlete: each rider uses their own API app.
- `config.rs` JSON in the config dir (`~/.config/net.wattforge.app/config.json`, mode 0600): FTP,
  auto-pause, pop-up, full/small, gear, widget positions, difficulty per workout, Strava, hotkeys
  (ctrl+shift+Up/Down/Space/W).
- `workout.rs` blocks -> steps, built-in workouts, seeded random generator.
- Design: `design/overlay.html` (widgets), `design/kiosk.html` (kiosk + WattForge mockup).
  Harnesses with a fake Tauri API (serve the repo: `python3 -m http.server 8765`):
  `design/widget-harness.html?w=power|step|workout`, `design/panel-harness.html[?page=corner]`.

**Painting gotcha (Linux):** the widget windows are cleared on every frame and WebKitGTK only redraws
what changed, so any partial update (one number, a CSS transition, a hover) wipes the rest of the
widget (seen on KDE and on sway). Hence: no transitions/hover in the pages, and every page nudges its
background alpha (`repaintAll` / `repainter`) on pointer events and on ride updates *that changed
something on screen* (the pages cache what they last wrote: `txt`/`sty` in overlay.js, `put` in
common.js; numbers are rounded so tiny changes don't count). Rust queues a full GTK redraw each tick
only on KDE (`WF_TICK_REDRAW=1/0` forces it; `WF_FULL_REPAINT=0` turns the alpha nudge off, test only).
The DMABUF renderer fails on NVIDIA (`Failed to create GBM buffer`), so it stays disabled.

## Pi test kiosk (`kiosk/pi/`)
Raspberry Pi 4 (4 GB), Raspberry Pi OS Lite (Trixie) on a USB SSD, host `wattforge` (Wi-Fi + Ethernet,
SSH key login as `thomas`, no password). greetd logs straight into sway (`sway.conf`), which runs
Chromium (the "player", plain browser for now, not the WattForge OS launcher) and WattForge on top
(XWayland override-redirect, drawn above fullscreen too). Bottom-left: the kiosk's power button (`power.py`, Python GTK +
layer-shell on the overlay layer, no keyboard focus; tap -> "Shut down?" -> `systemctl poweroff`, which
logind allows the seat session without a password), a stand-in until the WattForge OS launcher exists. Install/refresh:
```
rsync -rlp --delete --exclude target --exclude app/out --exclude .git ./ thomas@<pi>:WattForge/
ssh thomas@<pi> 'cd WattForge/app && cargo build --release && ~/WattForge/kiosk/pi/install.sh && sudo systemctl restart greetd'
```
Touch: Atmel maXTouch on the GPIO I2C bus, needs `maxtouch-overlay.dts` (custom, not in Pi OS) +
`maxtouch-ensure` (re-probes a flaky driver). A horizontal strip that ignores touch (2026-12-06: the keyboard's top
row) was a loose ribbon cable on the touch controller, not software: log the raw events
(python-evdev on `/dev/input/event2`, the controller reports screen pixels) to tell the two apart. On-screen keyboard: squeekboard, pops up on text-field
focus (Chromium `--enable-wayland-ime --wayland-text-input-version=3`); layouts dk + us. It only works
because WattForge's windows never take keyboard focus (NOTIFICATION type, `accept_focus(false)` in
`overlay::make_unmanaged`): sway focuses any other override-redirect window when it maps or is tapped.
Touch drag of the widgets is done in Rust (`touch_drag` in main.rs, a GTK drag gesture): WebKitGTK
turns touch into a click or a scroll and never gives the page pointer events for a finger. Use the
gesture *offset*: sway reports a touch relative to where the window was when it began, so screen
coordinates count each move twice (the widget runs away from the finger).
(`-rlp`, not `-a`: keeping the old timestamps makes cargo skip the rebuild after a revert.)
Seen once, cause unknown: after many restarts/virtual touches, every touch tap on a WattForge window
left an X pointer grab behind (XWayland "passive grab type 4", implicit), so the panel ignored taps;
restarting the session (`sudo systemctl restart greetd`) cleared it. Check: grab the pointer with
python3-xlib from another client -> AlreadyGrabbed. Dump grabs: `setxkbmap -option grab:debug;
xdotool key XF86LogGrabInfo` (into /tmp/sway.log). Injected X clicks (xdotool) prove nothing here:
rootless XWayland routes the pointer by Wayland focus; test with a uinput touchscreen instead.
Performance (2026-12-06, YouTube fullscreen, frames dropped in a 30 s window): Chromium decodes H.264 in
hardware (V4L2VideoDecoder) but the rest of the path is CPU-heavy. 24 fps film: 1080p 3 %, 720p 2 %
dropped, with or without a WattForge ride. 60 fps video: 720p ~50 %, 1080p ~67 % dropped even without
WattForge. A ride cost ~44 % of one core (wattforge + WebKit + XWayland); repainting only on change
and no per-tick GTK redraw brought it to ~17 % (`wfbench`-style: 20 s of a free ride, no video).
Fixed: stacked WattForge copies after session restarts (start.sh), Pi OS's forced renderer
accessibility (`chromium-kiosk.flags`, -30 % for the page process). Chromium's debug port is on
127.0.0.1:9222 for measuring (CDP: Media.enable -> kVideoDecoderName, getVideoPlaybackQuality).
Logs on the Pi: `/tmp/sway.log`, `/tmp/chromium.log`, `/tmp/wattforge.log`. First release build ~17 min.
Gotchas: Pi OS keeps Wi-Fi *and* Bluetooth soft-blocked until a country is set (`raspi-config nonint
do_wifi_country DK`). Startup: power-on -> sway ~12 s, WattForge's corner ~1.5 s after launch
(Chromium ~5 s after the session starts). It used to take 30-50 s: our sway.conf skips sway's stock
`config.d` (which imports DISPLAY/WAYLAND_DISPLAY into the systemd user session), so the
xdg-desktop-portal GTK backend couldn't start and every GTK app hung on the portal's 25 s D-Bus timeout.
start.sh now imports them itself. With a working portal, Chromium asked it for the camera at startup
("Allow app to Use the Camera?" over the kiosk): start.sh passes `--disable-features=WebRtcPipeWireCamera`. Timing script idea: poll `xwininfo -name "WattForge corner"` for
IsViewable; `strace -f -tt` finds such waits (a 25 s gap = D-Bus timeout). The old kitchen-panel setup is backed up in `~/kitchen-panel-backup/`.

## Biggest technical risk: staying on top of fullscreen video
- KDE Wayland: apps can't force "always on top" via plain Wayland (GTK's keep-above is X11-only).
  KWin puts an *active fullscreen* window above keep-above windows. Candidates: wlr-layer-shell
  "overlay" layer (gtk-layer-shell; KWin supports it, GNOME doesn't), or XWayland with a window type
  KWin stacks above fullscreen (on-screen display / override-redirect).
- Global hotkeys on Wayland: the `global-hotkey` crate is X11-only; Wayland needs the
  xdg-desktop-portal GlobalShortcuts portal (KDE supports it; the user confirms the binding once).
- Windows: topmost layered windows sit above browser/VLC fullscreen (not exclusive-mode games).
  Not yet tested.
- The throwaway test for this lives in `spikes/overlay/`.

## Status
- [x] 2026-11-26 concept settled, old 3D project archived, git initialised.
- [~] Overlay spike (`spikes/overlay/README.md`): on KDE Wayland only an XWayland override-redirect
  window stays above an active fullscreen video (keep-above doesn't); owner tested it over their
  real player: works. No window manager for that window -> the app drags it itself (confirmed). Open:
  layer-shell variant, Windows.
- [ ] BLE: FTMS ERG on the Direto XR, HR strap, cadence.
- [x] 2026-11-26 overlay design approved (`design/overlay.html`).
- [x] Workout engine + widgets + start screen (free ride, random, built-ins, "again") on a simulated
  trainer; widgets verified over fullscreen mpv on KDE. Not yet: favourites, Windows build.
- [x] 2026-12-06 corner + panel replace the start window; small widget + step-change pop-up (fly
  animation); first-start setup, gear panel and lost-device handling on simulated gear; 3 s power.
  Corner pop-up verified on KDE; panel views checked in the harness only (not clicked in the app).
- [x] 2026-12-06 recorder + FIT export + crash recovery; Strava connect + upload (tested up to the
  OAuth redirect; a real upload is not tried yet: needs the owner's Strava API app).
- [x] 2026-12-06 runs on the Pi 4 kiosk (sway + Chromium); setup panel shows over Chromium.
  Touch + on-screen keyboard work (tested with a virtual touchscreen). Not yet: over a fullscreen
  video on the Pi. Startup fixed (corner 1.5 s after launch, ~15 s from power-on).
- [ ] Server in Docker; Garmin FIT flow; more sync targets.
- [ ] Workout editor + .zwo/.erg/.mrc import.
