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
  not the ride) -> after the ride the summary asks: Save (to the rider's account on the server) / "Send to Strava" (API upload) and
  "Send to Garmin" (= save FIT + open Garmin Connect's import page; Garmin's API is closed to small
  apps). FIT export always available.
- **Server**: optional and self-hostable, Docker on the owner's Proxmox VM (Ubuntu Server + Docker).
  Other people's heart-rate data is health data (GDPR) -> they run their own or opt in.
- **Platforms**: Linux and Windows first. The owner's machine is KDE Plasma on **Wayland**.
- **Power on screen** is a 3 s average refreshed 2x a second (raw power jumps with every pedal
  stroke); recording and kJ use the raw values. (Was 4x; 2x saves ~1/3 of the Pi's ride CPU, 2026-12-07.)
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
- **Ride together (decided 2026-12-13, built 2026-12-13; not yet ridden by two real riders)**: mockup `design/together.html` (opens straight from disk: `python3 design/together-pack.py`
  bakes the app/ui files into it, run it again after changing app/ui; states: riding, paused, 3-2-1, 3 riders, invite, small). riding *together*, never a race (riders differ a lot
  in fitness; the owner's brother has sarcoidosis). Voice stays on a phone call; no leaderboard, no winner.
  - Buddies: riders add each other on the website (request + accept); only buddies can invite you and only
    they get your live data.
  - Starting: invite from the app (pick workout -> Ride together -> pick a buddy; their app asks Join / Not now)
    *and* planned events on the website (workout + time + invited buddies): from 15 min before, the start
    screen shows the event with Join; at the time everyone joined gets a 3-2-1; late riders drop in at the
    current point. Same workout (+ seed for random), synced clock, each rider at their own difficulty.
  - Riders are called by their display name. The Together widget is big (with friends on there's rarely a
    film): road with initials, a card per rider incl. you: effort, last 2 min of effort, HR zone bar, difficulty.
  - Partner line in the widget: name, effort as % of *their own* base watt, heart-rate zone colour (no bpm),
    difficulty %, status (pedalling / paused / lost trainer). No raw watts or bpm.
  - Pause: one rider pauses -> the workout clock stops for everyone; the others hold their current ERG
    target and may keep pedalling or rest, but nobody progresses. When all are pedalling again: 3-2-1 for
    everyone, the returning rider gets the usual ease-in.
  - Course strip (timed workouts): a dot per rider, speed = watts / own base watt, so dots only drift with
    difficulty +/-; the gap is capped (~200 m) and slowly closes (rubber band); being eased down by the
    heart-rate limit counts as riding the plan. A distance mode ("ride 20 km together") maybe later.
  - Heart-rate limit (personal setting, every ride): above it the ERG target eases down until HR is back
    under; the widget says so. (No watt cap.)
  - Transport: both apps post their state to the server every ~2 s and read the partners' (polling is fine
    for 2-4 riders).
  - How it's built: server `/api/buddies`, `/api/events`, `/api/together` (docstring in wfserver.py; live
    sessions in memory, saved to the `live` table on every real change (`sess_save`; effort/distance at most
    every 10 s) and loaded at start (`sess_load`), so a restart/deploy doesn't end them: the apps retry
    through the gap, and for 20 s after start everyone counts as still pedalling, so the clock doesn't stop
    for a needless 3-2-1. A session the server doesn't know (404) still means: ride on alone). The server owns
    the shared clock (`sess_tick`): it runs while every rider who has started is pedalling (status
    `riding`; silent > 15 s counts as not, > 2 min = left behind), 3 s count before it (re)starts; invite
    rides wait for unanswered invites (10 min, or the host's "Start without them" = `/go`), planned rides
    for their time. App: `together.rs` (follows the shared clock: jump if > 2 s off, else drift; course
    distance at 10 m/s × effort^(1/3) with a rubber band to the others' mean, capped ±200 m; effort bars
    every 3 s) + `together_loop` in main.rs (post every 2 s while riding together, else poll every 5 s with
    the panel open / 15 s closed; a new invite opens the `invite` view unless riding). Engine:
    `group_hold` (clock stopped, target kept), `set_clock`, `course_eff`, `hr_limit` (eases 1 %/s down to
    50 %). Widget window `together` (`ui/together.*`, draggable, big with full widgets, one line with
    the small one). Panel: workout details -> Ride together -> pick buddies (`together` view); invite and
    planned-ride cards on connect/start/`invite`; ride menu: who you ride with, no Skip/+1 min. Finish (or
    starting another ride) leaves. Website: Together tab (`editor/together.js`: buddies, planned rides
    from the rider's server workouts; the dashboard lists upcoming ones). Dev: `--start
    together:<workout>:<buddy user id>` asks a buddy and starts; `WF_TOGETHER_JOIN=1` joins the first invite.
- **Later** (don't design against it): Bluetooth bar button. More sync targets (intervals.icu, TrainingPeaks via FIT).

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
cargo run -- --start free                   # dev: start right away (free | workout:<id> | random:<min> | together:<workout>:<buddy id>)
WF_SPEED=6 cargo run -- --start workout:over-unders   # dev: ride clock 6x faster
XDG_CONFIG_HOME=/tmp/x XDG_DATA_HOME=/tmp/x cargo run # dev: fresh settings + rides (clean first start)
cargo test                                  # engine, gear, BLE parsing, recorder, FIT, Strava connect page
WF_SIM=1 cargo run                          # dev: simulated gear even with a Bluetooth adapter
WF_UI_HZ=4 cargo run                        # dev: screen updates per second (default 2)
```
Windows (all override-redirect on Linux, `WF_MANAGED=1` = normal windows for debugging; each page
resizes its window to its content via `fit`):
- **corner** (`ui/corner.*`, bottom-right unless moved: Settings -> Button position -> Move = drag the bike button
  (mouse in corner.js, touch in `touch_drag`), Done saves config `corner` = its centre as a fraction of the screen;
  near the left edge the menu button + small widget flip to its right, near the top the warning goes below, the
  panel opens below when there's no room above; `overlay::bike_center`/`place_fixed`): bike button (always the menu: start
  panel, or the ride menu while riding), the size button (riding only: full <-> small widgets, arrows in/out; tapping
  the small widget also expands it), the small widget, and a red warning when gear drops out.
- **Connection screen first (2026-12-09)**: every start (after the first-start setup) opens the panel on
  `connect`: one tile per device kind (trainer / heart rate / cadence / power meter; green = connected, amber =
  connecting, dashed = not connected, tap to find) with live readings (`live` event, 2 Hz while the
  connect/gear/setup view is open), a picker under the tiles for the tapped kind, and Ride -> start.
  The gear view and setup step 1 use the same tiles; the start view (main menu) ends with 4 small status
  tiles (tap one -> gear view with that kind's picker open; Gear is no longer in Settings). Pages ask Rust for the view only after their
  listeners are in (`ready()` in common.js), or the panel could open empty at startup.
- **panel** (`ui/panel.*`, opens above the corner): views setup (gear + base watt), start, workouts,
  ride menu (pause, size, +/-, gear, settings, finish, sim controls), settings, gear, summary, rides.
  Rust owns which view is open (`panel` command, `view` event). The panel window is shown only after the page
  has rendered and fitted the new view (`panel_ready`, fallback 600 ms), so it never flashes empty or at the old size. Workouts list -> a workout's details
  (`workout` view, wide panel 760 px): profile at your watts, length/average/hardest/kJ, time per
  effort colour, the author's notes, difficulty +/- (`set_difficulty`, remembered), Start.
- **power / step / workout** (`ui/overlay.*`): the full widgets; draggable, positions saved. They fly
  out of / back into the corner (Rust moves the windows + GTK opacity, `overlay::set_widgets`); on KDE they
  fade in/out in place instead (moving windows left flickering trails under KWin; owner prefers the fade;
  `WF_FLY=1/0` forces either).
- **Updates + releases (2026-12-13)** (`update.rs`): the repo is public; a release = bump the version in
  `app/Cargo.toml` + `app/tauri.conf.json`, commit, `git tag -a vX.Y.Z -m "what's new"` + push the tag.
  `.github/workflows/release.yml` builds the Windows installer (NSIS, per-user) and the Pi package (arm64 runner:
  binary + `kiosk/` + VERSION), signs both with the minisign key `~/.tauri/wattforge.key` (password next to it;
  GitHub secrets TAURI_SIGNING_PRIVATE_KEY(_PASSWORD); lose it = installed apps can't update any more) and
  publishes a release with `latest.json`. The app checks it 8 s after start, then every 6 h (5 min after a
  failure); "WattForge X is out: Later / Update" on the connect + start views, Settings -> Updates (version, Look now).
  Never during a ride. Windows: Tauri's updater plugin (passive installer, restarts the app). Pi kiosk (aarch64,
  binary = `~/WattForge/app/target/release/wattforge`): download, minisign check, unpack, then the package's own
  `kiosk/pi/apply-update.sh` swaps kiosk files + binary, runs install.sh, restarts greetd (log `/tmp/wf-update.log`).
  Other installs (Linux desktop, dev) don't update. `WF_UPDATE=0` off, `WF_UPDATE_URL=<latest.json>` for a test.
- `ui/common.js` shared helpers (fit, repaint nudge, zone colours).

Rust (`src/`):
- `engine.rs` ride state: ERG target, clock, pause (manual / auto / "waiting" for the first stroke /
  "lost" trainer), 5 s ease-in, free-ride history, kJ, 3 s power average for the screen,
  `around_step_change()` for the pop-up. Ticked at 4 Hz by `tick()` in `main.rs`.
- `gear.rs` trainer / HR / cadence: search, auto-connect the first found, switch, retry, drops come
  back by themselves, cadence from the trainer. Bluetooth when there's an adapter, otherwise (or with
  `WF_SIM=1`) a simulated radio (`sim_drop` to test); the start log says which (`[gear] ...`).
- `ble.rs` Bluetooth LE on its own thread (btleplug + tokio). Gear sends a `Want` (device id per kind
  = Bluetooth address, search on/off), the radio scans while something is missing, connects what's
  in range, retries after 3 s, and reports found / up / down. Devices BlueZ still holds connected (WattForge
  crashed or restarted) don't advertise; the radio takes them from BlueZ's list instead. Trainer = FTMS 0x1826: Indoor Bike Data
  (power, cadence), Control Point: request control + start, then Set Target Power (only on change,
  at most every 0.5 s; nothing is sent before the first ride asks for a target). HR 0x180D,
  cadence sensor CSC 0x1816 (crank revs), power meter CP 0x1818 (optional, connects only when
  tapped; while connected its watts replace the trainer's for screen and recording, ERG unchanged). A device advertising FTMS counts only as a trainer.
- `trainer.rs` `Trainer` trait + `SimTrainer` (virtual rider); `ble::BleTrainer` is the real one.
- `recorder.rs` one CSV line per second while riding (fsync every 5 s) in the data dir
  (Linux `~/.local/share/net.wattforge.app/rides/`); at Finish -> `.fit` + `.json` (totals, Strava
  and server upload state). A CSV without `.json` at startup = crashed ride, finished then.
  **After a ride (decided 2026-12-07: ask every time)** the summary shows the stats, a power graph
  (`ride_trace`, from the CSV), Send to Strava, and Delete (two taps; files move to
  `rides/.discarded/`, emptied after 30 days) / Save (to the rider's server account when connected,
  else it just stays on the device). Every ride gets a summary, partial or never pedalled (the wait
  for the first stroke is recorded as paused; 2026-12-07). Rides list: tap a ride -> its summary
  (`ride_view`), Back / Delete return to the list. Nothing leaves the device
  until the rider taps; a ride left alone stays on the device. Uploads the rider asked for that
  didn't get through (offline, app closed) are retried at startup.
- `fit.rs` minimal FIT activity writer (records, pause events, lap, session cycling/indoor, activity);
  checked against the `fitparser` crate in tests.
- `strava.rs` connect: local page on 127.0.0.1 (paste the rider's own API app Client ID/Secret, then
  Strava OAuth, scope `activity:write`); upload `.fit` + poll until processed; refresh tokens.
  Only when the rider taps Send (the old auto-upload setting is no longer used).
  Strava API apps start with room for 1 athlete: each rider uses their own API app.
- `library.rs` the rider's account on their WattForge server (`server/`): Settings -> "Your account"
  -> Connect opens a local page (only the 6-digit code from the website's account menu; the server
  is always https://wattforge.bricksandbytes.dk, `WF_SERVER=<url>` overrides it for self-hosting or a
  local test server; the server trades the code for a device key, no password on the Pi). Workouts = favourites (★) then the
  rider's own, fetched into `<data dir>/server-workouts.json` (+ `server-favs.json`) at startup and
  when the connect/start/workouts view opens (at most once a minute); a failed fetch (e.g. at boot before the
  Wi-Fi is up) is retried every 30 s until it works (`startup_housekeeping`), cleaned up (levels 0-3, no empty
  repeats), listed before the built-ins. `upload_ride` sends the ride (summary + .fit, base64) on Save.
  Live test against a running server: `WF_TEST_URL=... WF_TEST_CODE=... cargo test live_server -- --ignored`.
- `config.rs` JSON in the config dir (`~/.config/net.wattforge.app/config.json`, mode 0600): FTP,
  auto-pause, pop-up, full/small, gear, widget positions, difficulty per workout, Strava, hotkeys
  (ctrl+shift+Up/Down/Space/W).
- `workout.rs` blocks -> steps, built-in workouts (incl. the ramp test), seeded random generator.
  Steady/ramp blocks have optional extras (`Extra`, flattened in the JSON): `cadence` target,
  `free` (ERG off: the trainer gets FTMS flat-road sim params and the rider shifts; .zwo FreeRide /
  MaxEffort) and `text` messages (`{at, msg}`, shown 12 s in the step widget).
- Training features (2026-12-09): **ramp test** (`test: "ramp"`: 1-min steps +8 % of base watt; ends
  when cadence < 55 for 5 s or on "End the test"; summary offers 75 % of the best minute as base
  watt, `use_ftp`). **Skip block / +1 min** in the ride menu (`skip_block`, `extend_block`).
  **Low-cadence protection** (setting, on): < 55 rpm for 3 s eases the ERG target down to 60 %
  until > 65 rpm; the step widget says "SPIN FASTER". **Virtual speed/distance** (flat road,
  83 kg, CdA 0.32) in the FIT records + totals. Ride analysis at finish (`recorder::analyse`): NP,
  TSS/intensity, best 5 s/1/5/20 min with personal bests vs earlier rides, base-watt suggestion
  (ramp test, or 95 % of a 20 min above the current one), heart-rate zones (setting "Max heart
  rate"; also colours the widget's HR). **Spin-down** (gear view, FTMS op 0x13 + Fitness Machine
  Status 0x2ADA; untested on the Direto). **Power match**: with a power meter, the ERG target is
  scaled (±15 %) so the meter reads the target. Start view: this week's totals + streak, and
  **today's plan** first (website: "Add to plan" on a workout, "Coming up" list; `GET/POST
  /api/plan`, synced to `server-plan.json` with the workouts). The csv header carries `# ftp=`,
  `# test=`, `# maxhr=`.
- **Light / dark (2026-12-13, light is the default)**: website (sun/moon button in the header, kept in
  localStorage `wf.theme`), WattForge OS (Settings -> Screen & sound -> Look; wfos `theme` setting, the corner
  `oscorner.py` follows it via `/api/quick`) and the app's panel (Settings -> Look, config `theme`). Colours
  are CSS variables with `:root[data-theme="dark"]` overrides (panel: `--ink` = the RGB of fills/lines).
  The widgets over the film and the corner buttons stay Bare HUD (white) in both.
- Look (2026-12-07): **Bare HUD** (direction C of `design/restyle.html`): no panels, white text and
  thin lines straight on the film, IBM Plex (OFL; bundled in `app/ui/fonts/`, installed on the Pi).
  Readability comes from a thin dark outline under the glyphs (`-webkit-text-stroke` +
  `paint-order: stroke fill`) plus a soft shadow (`.hud`/`.ink` in `style.css`). Setting "Stronger
  shadow" (`strongShadow`, `look` command/event) thickens it and adds a translucent dark patch behind each
  widget for bright films; whether the default is enough is still to be seen on real films.
  `python3 design/hud-check.py` builds `design/hud-check.html` (git-ignored, opens straight from
  disk): the real widgets with a fake ride over dark / snow / beach / busy / white frames (keys 1-5,
  S = stronger). Run it again after changing `app/ui`. The small widget shows a bolt (watts) and a heart. The panel still has the old look (not restyled yet).

## Workout editor + server (`editor/`, `server/`)
- `editor/` plain HTML/JS (ES modules, no build): list with mini profiles, drag the profile (up/down =
  level, right edge = length), effort-colour buttons, repeats, undo/redo, totals, import
  `.zwo/.erg/.mrc`, export `.zwo` (`formats.js`, tests: `node editor/formats.test.mjs`). Without a
  server it keeps workouts in localStorage.
- **Accounts (decided 2026-12-07)**: by invite + password. Each rider also has a **display name** (2026-12-13: website account
  dialog -> Your name; empty = the sign-in name), shown on shared workouts and to riding buddies; the sign-in name
  stays private. The app picks it up at pairing and on every sync (`library::display_name`). Each rider's workouts are private unless
  they tick "Other riders can use it"; others then see it (with the author) and can star it or make
  their own copy; only the author changes the original. The app lists favourites, then the rider's
  own. Rides saved from the app go to the rider's account (list + .fit download on the website).
- **Dashboard (2026-12-13)**: the website's start page when signed in (`editor/dashboard.js`; `#` = log,
  `#ride=<id>` = one ride, `#workouts[=<id>]` = the editor). Activity log of saved rides (stats, power trace
  coloured by effort, achievements), streak + week strip, last 12 weeks, totals (week/month/year/all),
  personal records, milestones (decided: records + milestones, no badges/levels). All worked out in the
  browser from `GET /api/rides`; the app sends the full summary + `trace`/`hrTrace` (120 averages) on
  Save, the server keeps only known fields (`clean_ride`). Rides saved before this have no graph.
- `editor/` with a server: sign-in / make-account dialog (`#join=<invite>` links), list grouped as
  Favourites / Yours / From other riders, star, share toggle, read-only view + "Make my own copy" for
  others' workouts, account dialog (pairing code for the app, connected apps, rides, invites for the
  admin, password, sign out).
- `server/wfserver.py` stdlib only (SQLite `$WF_DATA/wattforge.db`, ride .fit files in
  `$WF_DATA/rides/<user>/`): serves the editor + the API listed in its docstring. Website = cookie
  session (HttpOnly, SameSite=Strict, writes must be JSON); app = Bearer device key from pairing.
  Passwords PBKDF2; 10 failed sign-ins/codes per address per 10 min. `python3 wfserver.py invite`
  prints an invite link (the first account to join is the admin and gets version-1 workout files).
  Tests: `python3 server/test_wfserver.py`. Docker: `mkdir -p server/data && docker compose -f
  server/compose.yaml up -d --build`, then `docker compose -f server/compose.yaml exec wattforge python3
  /app/server/wfserver.py invite` (port 8080; build context is the repo root; `WF_URL` = the public
  address for invite links), reverse proxy with HTTPS in front passing X-Forwarded-For/-Proto
  Local test: `WF_PORT=8781 WF_DATA=/tmp/wf python3 server/wfserver.py` (+ the same with `invite`).
- **Live since 2026-12-07: https://wattforge.bricksandbytes.dk** on the owner's home Docker host. Deploy an
  update: `server/deploy.sh` (runs the server tests, copies, rebuilds; data untouched). Host details (paths,
  tunnel, invites) are in `CLAUDE.local.md` (git-ignored, the repo is public). Behind Cloudflare the client
  address is `CF-Connecting-IP` and HTTPS is read from `CF-Visitor` (Secure cookies).

## WattForge OS (`kiosk/os/`, runs on the Pi)
- `wfos.py` service on 127.0.0.1:8770: serves the launcher and an API (`/api/state`, play/home/
  continue/close a streaming tab through Chromium's debug port, services list, volume + output via
  `wpctl` (PipeWire), brightness over DDC/CI (`ddcutil --bus 20 setvcp 10 N`, never 0, never VCP D6; the screen drops
  ~1 in 3 writes without an error, so wfos reads it back and writes again),
  Bluetooth headsets via `bluetoothctl`, power off). Settings: `~/.config/wattforge-os/settings.json`.
- `launcher.html/.css/.js` the home screen (Settings = gear; the corner's Quick = sliders) Chromium opens (`--kiosk http://127.0.0.1:8770/`): clock,
  Continue strip, streaming tiles, settings (streaming sites, headset, screen & sound, about).
  Served from another port it runs in demo mode (fake data) for design work.
- `oscorner.py` the kiosk's bottom-left corner (GTK layer-shell, overlay layer, no keyboard focus):
  Home (shown while a stream is in front; pauses it) and Quick (volume, brightness, headset, turn off).
  Replaces the old `power.py`.
- Installed to `~/wfos` by `kiosk/pi/install.sh`; logs `/tmp/wfos.log`, `/tmp/oscorner.log`.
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
No native scrollbars in the pages: WebKitGTK's overlay scrollbar fades in/out by itself and each fade
frame repaints only its strip, which wiped the rest of the panel (Pi, 2026-12-07: Settings, Rides
and Workouts opened as a thin sliver until touched; page nudges, GTK redraws, hide/show and
`WEBKIT_DISABLE_COMPOSITING_MODE` didn't help). `.scroll` hides it (`scrollbar-width: none` +
`::-webkit-scrollbar`).

## Pi test kiosk (`kiosk/pi/`)
Raspberry Pi 4 (4 GB), Raspberry Pi OS Lite (Trixie) on a USB SSD, host `wattforge` (Wi-Fi + Ethernet,
SSH key login as `thomas`, no password). greetd logs straight into sway (`sway.conf`), which runs
Chromium (the "player", plain browser for now, not the WattForge OS launcher) and WattForge on top
(XWayland override-redirect, drawn above fullscreen too). Chromium opens the WattForge OS launcher (see above); bottom-left is
WattForge OS's corner (`oscorner.py`; "Turn off" -> `systemctl poweroff`, which logind allows the seat
session without a password). Install/refresh:
```
rsync -rlp --delete --exclude target --exclude app/out --exclude .git ./ thomas@<pi>:WattForge/
ssh thomas@<pi> 'cd WattForge/app && cargo build --release && ~/WattForge/kiosk/pi/install.sh && sudo systemctl restart greetd'
```
Touch: Atmel maXTouch on the GPIO I2C bus, needs `maxtouch-overlay.dts` (custom, not in Pi OS) +
`maxtouch-ensure` (re-probes a flaky driver). Touch accuracy (2026-12-07): in two cross-tapping checks
left-right was right, up-down mid-screen taps landed ~15 px high, but the bottom row disagreed
between the checks (+19 vs -4 px). A uinput corrector built from that made things worse in use
and was removed: the error isn't a fixed panel distortion (likely parallax / how one stands). A horizontal strip that ignores touch (2026-12-06: the keyboard's top
row) was a loose ribbon cable on the touch controller, not software: log the raw events
(python-evdev on `/dev/input/event2`, the controller reports screen pixels) to tell the two apart. On-screen keyboard: squeekboard, pops up on text-field
focus (Chromium `--enable-wayland-ime --wayland-text-input-version=3`); layouts dk + us.
Chromium's kiosk is a *fullscreen* window, and sway hides the layer-shell "top" layer (squeekboard's)
under fullscreen windows: the keyboard "showed" (space reserved, nothing drawn). `osk-overlay.so`
(`kiosk/pi/osk-overlay.c`, built by install.sh, LD_PRELOADed by start.sh) rewrites squeekboard's
layer request to "overlay" (2026-12-07). It only works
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
2026-12-07, after a real ride + Finish (owner): the corner ignored taps again. This time XWayland got no
touch at all (XI2 raw events: none) and held no pointer grab, while Chromium still took taps; restarting
WattForge didn't help, restarting XWayland did. Suspect: sway left half-way in a touch sequence
(`seatop_down` only returns to normal once every touch point is up). Not reproduced with virtual
touches (start -> Finish -> bike works). Recovery without a session restart: WattForge OS quick panel ->
"WattForge: Restart" (`POST /api/wattforge/restart`: saves the grab list to `~/wf-stuck/`, waits 1 s,
`pkill -x Xwayland`; sway respawns it, start.sh restarts WattForge in ~2 s, Chromium keeps playing).
Pi helpers in `~/wftest/`: `sudo -n python3 seq.py x,y,wait ...` (taps from one virtual touchscreen;
needs sudo since the touch corrector's uinput rule went), `probe.sh` (do bike
taps still toggle the panel?), `fresh.sh` (restart greetd, wait for the corner), `xiraw.py` (XI2 raw
events), screenshots with `grim` (WAYLAND_DISPLAY=wayland-1 XDG_RUNTIME_DIR=/run/user/1000).
start.sh runs from `~/kiosk/start.sh` (installed copy). `wfloop.sh` survives a greetd restart (sway comes back
before its `pgrep -x sway` check): stop test copies with `~/wftest/wfstop.sh`, then kill an orphaned one by its
environment. `fwd.py` relays 127.0.0.1:8899 to the server (Cloudflare 403s Python's default user agent).
More helpers: `wfrestart.sh [VAR=value ...]` (restart WattForge under `wfloop.sh`, a copy of
start.sh's loop, e.g. `WF_SIM=1`), `panelshot.sh NAME X,Y` (open the panel, tap a start-view row,
screenshot to /tmp/NAME.png), `unpair.py` (forget the server account; WattForge stopped). Never
`pkill -f`/`pgrep -f` a pattern that also appears in the ssh command itself: it kills the ssh session
(and everything after it in the command) -- put such steps in a script file.
WattForge's local pages (account / Strava connect) open in the kiosk's Chromium; WattForge OS never
counts a 127.0.0.1/localhost tab as the film and closes them on Home (`is_local_page` in wfos.py);
while one is open the corner shows Home (`front` = "page", `shown()`), since WattForge opens them itself.
With `WF_SIM=1` on the Pi the simulated rider didn't start a ride (gear chosen = the real Bluetooth
devices?); not looked into.
Performance (2026-12-06, YouTube fullscreen, frames dropped in a 30 s window): Chromium decodes H.264 in
hardware (V4L2VideoDecoder) but the rest of the path is CPU-heavy. 24 fps film: 1080p 3 %, 720p 2 %
dropped, with or without a WattForge ride. 60 fps video: 720p ~50 %, 1080p ~67 % dropped even without
WattForge. A ride cost ~44 % of one core (wattforge + WebKit + XWayland); repainting only on change
and no per-tick GTK redraw brought it to ~17 % (`wfbench`-style: 20 s of a free ride, no video).
Screen updates at 2 Hz (`WF_UI_HZ`, default 2; the engine/recorder tick stays 4 Hz; pause, step,
target, link and mode changes go out at once): 15-16 % vs 23-29 % at 4 Hz (same sitting).
Bare HUD vs the old look, same session (2026-12-07): both ~24-28 % at 4 Hz, i.e. no extra cost. Runs vary
by several % and between sessions (17 % on 12-06), so only compare runs from one sitting.
Expensive in WebKitGTK's software path: blurred shadows and CSS `filter` on anything that repaints
(the profile's drop-shadow ~7 %, a blurred patch behind each widget ~12 %) and `isolation`
(off-screen buffer). Text outlines (`-webkit-text-stroke`) and small shadows are ~free. Bench:
`~/wftest/wfbench.sh WF_SIM=1 XDG_CONFIG_HOME=/tmp/wfb XDG_DATA_HOME=/tmp/wfb [WF_LOOK=strong|plain|hard]`
(`WF_LOOK` adds classes to the widget pages). It stops start.sh and any other WattForge loop and
leaves nothing running: restart the loop or greetd afterwards.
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
- [~] 2026-12-06 BLE: FTMS trainer (ERG), HR strap, CSC cadence written (`ble.rs`), parsers tested;
  not yet tried with real devices (the PC has no Bluetooth; test on the Pi).
- [x] 2026-11-26 overlay design approved (`design/overlay.html`).
- [x] Workout engine + widgets + start screen (free ride, random, built-ins, "again") on a simulated
  trainer; widgets verified over fullscreen mpv on KDE. Not yet: favourites. Windows: installer built by the release workflow, not tried on a real PC yet.
- [x] 2026-12-06 corner + panel replace the start window; small widget + step-change pop-up (fly
  animation); first-start setup, gear panel and lost-device handling on simulated gear; 3 s power.
  Corner pop-up verified on KDE; panel views checked in the harness only (not clicked in the app).
- [x] 2026-12-06 recorder + FIT export + crash recovery; Strava connect + upload (tested up to the
  OAuth redirect; a real upload is not tried yet: needs the owner's Strava API app).
- [x] 2026-12-06 runs on the Pi 4 kiosk (sway + Chromium); setup panel shows over Chromium.
  Touch + on-screen keyboard work (tested with a virtual touchscreen). Not yet: over a fullscreen
  video on the Pi. Startup fixed (corner 1.5 s after launch, ~15 s from power-on).
- [x] 2026-12-07 WattForge OS on the Pi: launcher, streaming tabs, Home/Continue, volume/output,
  DDC brightness, headset pairing page, power off. Headset pairing not tried with a real headset.
- [x] 2026-12-07 workout editor + server (Docker files written, run locally only; not deployed yet) +
  app sync (tested against a local server).
- [x] 2026-12-07 accounts (invite + password), favourites, public workouts + copies, pairing the app
  with a code, ride summary with Save / Strava / Discard, rides on the server. Tested locally (server
  tests, website in the browser, app <-> server live test), then deployed.
- [x] 2026-12-07 server deployed: https://wattforge.bricksandbytes.dk (first invite made for the owner).
- [ ] Garmin FIT flow; more sync targets.
- [x] 2026-12-07 widgets + corner restyled as Bare HUD. Not yet: the panel, real-film check.
- [x] 2026-12-13 ride together: buddies, invites, planned rides, shared clock + pause, Together widget,
  course strip, heart-rate limit. Tested: server tests, the app against a local server with a scripted
  second rider (both directions, pause/3-2-1), website + panel views in the browser. Not yet: two real
  apps on two machines, the Pi.
