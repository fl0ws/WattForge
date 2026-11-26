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
- [ ] Workout engine + timeline panel + start screen (free ride, random, favourites, last).
- [ ] Recorder + FIT export; server in Docker; Strava upload; Garmin FIT flow.
- [ ] Workout editor + .zwo/.erg/.mrc import.
