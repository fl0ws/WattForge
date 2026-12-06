//! Per-user settings, remembered between runs (JSON in the OS config dir).

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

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
    /// What was started last: "free", "workout:<id>" or "random:<minutes>".
    pub last: Option<String>,
    pub hotkeys: Hotkeys,
}

/// Global shortcuts (they must work while the video player has keyboard focus).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub harder: String,
    pub easier: String,
    pub pause: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self { harder: "ctrl+shift+ArrowUp".into(), easier: "ctrl+shift+ArrowDown".into(), pause: "ctrl+shift+Space".into() }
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
            last: None,
            hotkeys: Hotkeys::default(),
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
        std::fs::rename(&tmp, path)
    };
    if let Err(e) = write() {
        eprintln!("[wattforge] saving {} failed: {e}", path.display());
    }
}
