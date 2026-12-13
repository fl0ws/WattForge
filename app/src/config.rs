//! Per-user settings, remembered between runs (JSON in the OS config dir).

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::gear::Remembered;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    /// Base watts (FTP): workouts are stored as fractions of this.
    pub ftp: f64,
    /// Seconds without pedalling before auto-pause (0 = off).
    pub auto_pause_s: f64,
    /// Last free-ride watts, so free ride starts where you left it.
    pub free_watts: Option<f64>,
    /// Difficulty per workout id (1.0 = 100 %).
    pub difficulty: HashMap<String, f64>,
    /// Widget positions in physical pixels, by window label.
    pub layout: HashMap<String, (i32, i32)>,
    /// Where the bike button sits: its centre as a fraction of the screen (x, y). None = bottom right.
    pub corner: Option<(f64, f64)>,
    /// What was started last: "free", "workout:<id>" or "random:<minutes>".
    pub last: Option<String>,
    pub hotkeys: Hotkeys,
    /// First start done (gear connected, base watt set).
    pub setup_done: bool,
    /// Full widgets (true) or the small widget in the corner (false) while riding.
    pub full: bool,
    /// With the small widget showing, bring out the full widgets around each step change.
    pub peek: bool,
    /// Bright films: more shadow behind the widgets' text and a soft dark halo.
    pub strong_shadow: bool,
    /// The panel's colours: "light" (default) or "dark". The widgets over the film don't change.
    pub theme: String,
    /// Low-cadence protection: ease the ERG target off while the rider grinds.
    pub cadence_guard: bool,
    /// For heart-rate zones (Z1..Z5 = <60/70/80/90 % / above).
    pub max_hr: Option<u8>,
    /// Heart-rate limit: above it the ERG target eases off until the heart rate is back under.
    pub hr_limit: Option<u8>,
    pub gear: Remembered,
    pub strava: Strava,
    /// The rider's own WattForge server (workouts made in the editor).
    pub workout_server: WorkoutServer,
}

/// Where the editor's workouts come from. `url` empty = not connected.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WorkoutServer {
    pub url: String,
    /// This device's key from pairing (the website shows a code, the app trades it for this).
    pub key: String,
    /// The account it belongs to.
    pub name: String,
    /// Unix time of the last good sync, and how many workouts it brought.
    pub synced_at: i64,
    pub count: usize,
    /// Last sync problem (empty = fine).
    pub error: String,
}

/// Strava API access. The rider makes their own API app on strava.com (client id + secret);
/// tokens come from the OAuth flow in `strava.rs`. Stays on this computer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Strava {
    pub client_id: String,
    pub client_secret: String,
    pub access_token: String,
    pub refresh_token: String,
    /// Unix time the access token stops working.
    pub expires_at: i64,
    /// Who is connected ("Firstname L."), empty if not connected.
    pub athlete: String,
    /// Upload each ride when it's finished.
    pub auto_upload: bool,
}

impl Strava {
    pub fn connected(&self) -> bool {
        !self.refresh_token.is_empty()
    }
}

/// Global shortcuts (they must work while the video player has keyboard focus).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub harder: String,
    pub easier: String,
    pub pause: String,
    /// Full widgets <-> small widget.
    pub size: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self { harder: "ctrl+shift+ArrowUp".into(), easier: "ctrl+shift+ArrowDown".into(), pause: "ctrl+shift+Space".into(), size: "ctrl+shift+KeyW".into() }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            ftp: 200.0,
            auto_pause_s: 10.0,
            free_watts: None,
            difficulty: HashMap::new(),
            layout: HashMap::new(),
            corner: None,
            last: None,
            hotkeys: Hotkeys::default(),
            setup_done: false,
            full: true,
            peek: true,
            strong_shadow: false,
            theme: "light".into(),
            cadence_guard: true,
            max_hr: None,
            hr_limit: None,
            gear: Remembered::default(),
            strava: Strava { auto_upload: true, ..Default::default() },
            workout_server: WorkoutServer::default(),
        }
    }
}

pub fn load(path: &Path) -> Config {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(path: &Path, c: &Config) {
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Write then rename, so a crash never leaves a half-written config.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(c)?)?;
        // Holds Strava tokens: only for this user.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, path)
    };
    if let Err(e) = write() {
        eprintln!("[wattforge] saving {} failed: {e}", path.display());
    }
}
