//! "A new version is out": the latest GitHub release is checked at startup (then every 6 h), the
//! panel asks, and only the rider's tap installs it (never during a ride).
//! - Windows: Tauri's updater (signed NSIS installer; it closes the app, installs, starts it again).
//! - Pi kiosk: a signed package (binary + kiosk files) unpacked here, then `kiosk/pi/apply-update.sh`
//!   (from the new package) swaps it in, runs install.sh and restarts the session.
//! - Anything else (Linux desktop, dev builds elsewhere): no updates; the panel says so.
//!
//! Releases: `.github/workflows/release.yml` (push a tag `vX.Y.Z`) builds both and writes
//! `latest.json`. Both are signed with the key in `~/.tauri/wattforge.key` (GitHub secret
//! TAURI_SIGNING_PRIVATE_KEY); PUBKEY below and `plugins.updater.pubkey` in tauri.conf.json are its
//! public half. `WF_UPDATE=0` turns updates off, `WF_UPDATE_URL=<latest.json>` points at a test release.

use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

pub const LATEST: &str = "https://github.com/fl0ws/WattForge/releases/latest/download/latest.json";
/// minisign public key, base64 (same as tauri.conf.json -> plugins.updater.pubkey).
pub const PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEZCNzdDMjA2Njc3NDNGQzYKUldUR1AzUm5Cc0ozKzVudXU1Y0h0MWRZTGRDZXFNa3JjZ2liUnI2MnVkNitlZStTWlg1YjBJSWQK";
/// The Pi package's entry in latest.json's `platforms`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const PI_TARGET: &str = "linux-aarch64-pi";

#[derive(Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub current: String,
    /// This install can update itself (Windows installer or the Pi kiosk).
    pub supported: bool,
    /// "" (not checked yet) | "checking" | "none" (up to date) | "available" | "installing" | "error"
    pub state: String,
    pub latest: String,
    pub notes: String,
    pub error: String,
    /// Download progress 0..1 while installing.
    pub progress: f64,
    pub checked_at: i64,
    /// "Later" tapped: the start screens stop asking until the next start (Settings still shows it).
    pub later: bool,
}

static STATUS: Mutex<Option<Status>> = Mutex::new(None);

fn initial() -> Status {
    Status { current: env!("CARGO_PKG_VERSION").into(), supported: kind() != Kind::None, ..Default::default() }
}

pub fn status() -> Status {
    STATUS.lock().unwrap().get_or_insert_with(initial).clone()
}

fn set(app: &AppHandle, f: impl FnOnce(&mut Status)) {
    let s = {
        let mut g = STATUS.lock().unwrap();
        let s = g.get_or_insert_with(initial);
        f(s);
        s.clone()
    };
    let _ = app.emit("update", s);
}

#[derive(PartialEq, Clone, Copy)]
pub enum Kind {
    None,
    Windows,
    Pi,
}

pub fn kind() -> Kind {
    if std::env::var("WF_UPDATE").as_deref() == Ok("0") {
        return Kind::None;
    }
    if cfg!(windows) {
        return Kind::Windows;
    }
    #[cfg(target_os = "linux")]
    if pi::installed() {
        return Kind::Pi;
    }
    Kind::None
}

fn url() -> String {
    std::env::var("WF_UPDATE_URL").unwrap_or_else(|_| LATEST.into())
}

/// "1.2.3" -> (1, 2, 3); a leading "v" and anything after "-" / "+" are ignored.
fn parse(v: &str) -> (u64, u64, u64) {
    let v = v.trim().trim_start_matches('v');
    let v = v.split(['-', '+']).next().unwrap_or("");
    let mut it = v.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

pub fn newer(latest: &str, current: &str) -> bool {
    parse(latest) > parse(current)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Look for a newer release (blocking; call from a thread).
pub fn check(app: &AppHandle) {
    let k = kind();
    if k == Kind::None || matches!(status().state.as_str(), "checking" | "installing") {
        return;
    }
    set(app, |s| s.state = "checking".into());
    let r = match k {
        #[cfg(windows)]
        Kind::Windows => win::check(app),
        #[cfg(target_os = "linux")]
        Kind::Pi => pi::check(),
        _ => Ok(None),
    };
    if let Err(e) = &r {
        eprintln!("[update] check failed: {e}");
    }
    set(app, |s| {
        s.checked_at = now();
        s.error.clear();
        match r {
            Ok(Some((v, notes))) => {
                if s.latest != v {
                    s.later = false;
                }
                s.state = "available".into();
                s.latest = v;
                s.notes = notes;
            }
            Ok(None) => s.state = "none".into(),
            Err(e) => {
                s.state = "error".into();
                s.error = e;
            }
        }
    });
}

/// At startup (after a few seconds, so it doesn't slow the start) and then every 6 h; a failed
/// check (no network yet) is tried again after 5 min.
pub fn background(app: AppHandle) {
    if kind() == Kind::None {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(8));
        loop {
            check(&app);
            let wait = if status().state == "error" { 300 } else { 6 * 3600 };
            std::thread::sleep(Duration::from_secs(wait));
        }
    });
}

pub fn later(app: &AppHandle) {
    set(app, |s| s.later = true);
}

/// Download, check and install the update found by `check` (blocking; call from a thread).
pub fn install(app: &AppHandle, data_dir: &std::path::Path) {
    if status().state != "available" {
        return;
    }
    set(app, |s| {
        s.state = "installing".into();
        s.progress = 0.0;
        s.error.clear();
    });
    let progress = |p: f64| set(app, |s| s.progress = p);
    let r = match kind() {
        #[cfg(windows)]
        Kind::Windows => win::install(progress),
        #[cfg(target_os = "linux")]
        Kind::Pi => pi::install(data_dir, progress),
        _ => Err("updates aren't supported here".to_string()),
    };
    let _ = data_dir;
    match r {
        // Windows: the installer has taken over and closes the app. Pi: the session restarts in a moment.
        Ok(()) => set(app, |s| s.progress = 1.0),
        Err(e) => {
            eprintln!("[update] install failed: {e}");
            set(app, |s| {
                s.state = "error".into();
                s.error = e;
            })
        }
    }
}

/// Calls `progress` with whole percents only (each call repaints the panel).
#[allow(dead_code)]
fn stepper(progress: impl Fn(f64)) -> impl FnMut(u64, Option<u64>) {
    let mut last = -1i64;
    move |got, total| {
        if let Some(t) = total.filter(|t| *t > 0) {
            let pct = (got * 100 / t) as i64;
            if pct != last {
                last = pct;
                progress(pct as f64 / 100.0);
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use tauri_plugin_updater::{Update, UpdaterExt};

    static PENDING: Mutex<Option<Update>> = Mutex::new(None);

    pub fn check(app: &AppHandle) -> Result<Option<(String, String)>, String> {
        let url = tauri::Url::parse(&url()).map_err(|e| e.to_string())?;
        let updater = app
            .updater_builder()
            .pubkey(PUBKEY)
            .endpoints(vec![url])
            .map_err(|e| e.to_string())?
            .build()
            .map_err(|e| e.to_string())?;
        let found = tauri::async_runtime::block_on(updater.check()).map_err(|e| e.to_string())?;
        let r = found.as_ref().map(|u| (u.version.clone(), u.body.clone().unwrap_or_default()));
        *PENDING.lock().unwrap() = found;
        Ok(r)
    }

    pub fn install(progress: impl Fn(f64)) -> Result<(), String> {
        let up = PENDING.lock().unwrap().clone().ok_or("look for updates first")?;
        let mut step = stepper(progress);
        let mut got = 0u64;
        tauri::async_runtime::block_on(up.download_and_install(
            |n, total| {
                got += n as u64;
                step(got, total);
            },
            || {},
        ))
        .map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "linux")]
mod pi {
    use super::*;
    use std::io::Read;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    /// What the newest release offers for the Pi: (version, package url, signature).
    static PENDING: Mutex<Option<(String, String, String)>> = Mutex::new(None);

    fn home() -> PathBuf {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
    }

    /// The kiosk install: ~/WattForge with the kiosk scripts, this binary in its release dir.
    pub fn installed() -> bool {
        if std::env::var("WF_UPDATE").as_deref() == Ok("pi") {
            return true;
        }
        let repo = home().join("WattForge");
        cfg!(target_arch = "aarch64")
            && repo.join("kiosk/pi/install.sh").is_file()
            && std::env::current_exe().ok().is_some_and(|e| e == repo.join("app/target/release/wattforge"))
    }

    fn client() -> Result<reqwest::blocking::Client, String> {
        reqwest::blocking::Client::builder()
            .user_agent(concat!("WattForge/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())
    }

    pub fn check() -> Result<Option<(String, String)>, String> {
        let resp = client()?
            .get(url())
            .timeout(Duration::from_secs(30))
            .send()
            .map_err(|e| format!("can't reach GitHub ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("GitHub said {}", resp.status()));
        }
        let j: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
        let version = j["version"].as_str().unwrap_or("").trim_start_matches('v').to_string();
        let p = &j["platforms"][PI_TARGET];
        let (Some(pkg), Some(sig)) = (p["url"].as_str(), p["signature"].as_str()) else {
            return Ok(None);
        };
        if !newer(&version, env!("CARGO_PKG_VERSION")) {
            return Ok(None);
        }
        *PENDING.lock().unwrap() = Some((version.clone(), pkg.into(), sig.into()));
        Ok(Some((version, j["notes"].as_str().unwrap_or("").into())))
    }

    /// minisign check, as Tauri's updater does it: key and signature are base64 of minisign's text form.
    pub fn verify(data: &[u8], sig_b64: &str, key_b64: &str) -> Result<(), String> {
        use base64::Engine;
        let b64 = |s: &str| {
            base64::engine::general_purpose::STANDARD
                .decode(s.trim())
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .ok_or_else(|| "bad base64".to_string())
        };
        let key = minisign_verify::PublicKey::decode(&b64(key_b64)?).map_err(|e| format!("key: {e}"))?;
        let sig = minisign_verify::Signature::decode(&b64(sig_b64)?).map_err(|e| format!("signature: {e}"))?;
        key.verify(data, &sig, true).map_err(|_| "the package's signature doesn't match: not installed".to_string())
    }

    pub fn install(data_dir: &Path, progress: impl Fn(f64)) -> Result<(), String> {
        let (version, pkg_url, sig) = PENDING.lock().unwrap().clone().ok_or("look for updates first")?;
        let mut resp = client()?
            .get(&pkg_url)
            .timeout(Duration::from_secs(600))
            .send()
            .map_err(|e| format!("can't download ({e})"))?;
        if !resp.status().is_success() {
            return Err(format!("download: GitHub said {}", resp.status()));
        }
        let total = resp.content_length();
        let mut step = stepper(progress);
        let mut bytes = Vec::with_capacity(total.unwrap_or(0) as usize);
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = resp.read(&mut buf).map_err(|e| format!("download: {e}"))?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..n]);
            step(bytes.len() as u64, total);
        }
        verify(&bytes, &sig, PUBKEY)?;

        let dir = data_dir.join("update");
        let _ = std::fs::remove_dir_all(&dir);
        let unpacked = dir.join("pkg");
        std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
        let file = dir.join("wattforge-pi.tar.gz");
        std::fs::write(&file, &bytes).map_err(|e| e.to_string())?;
        let ok = Command::new("tar").arg("-xzf").arg(&file).arg("-C").arg(&unpacked).status().map_err(|e| e.to_string())?;
        if !ok.success() {
            return Err("couldn't unpack the update".into());
        }
        // The signed package says which version it is (so an older signed package can't be passed off as new).
        let inside = std::fs::read_to_string(unpacked.join("VERSION")).unwrap_or_default();
        if inside.trim() != version || !newer(inside.trim(), env!("CARGO_PKG_VERSION")) {
            return Err(format!("the package is version {:?}, expected {version}", inside.trim()));
        }
        let script = unpacked.join("kiosk/pi/apply-update.sh");
        let log = std::fs::File::create("/tmp/wf-update.log").map_err(|e| e.to_string())?;
        eprintln!("[update] installing {version}: {}", script.display());
        // Its own session: it outlives this process (the session restart at its end stops WattForge).
        Command::new("setsid")
            .arg("sh")
            .arg(&script)
            .arg(&unpacked)
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log)
            .spawn()
            .map_err(|e| format!("couldn't start the installer: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare() {
        assert!(newer("0.2.0", "0.1.9"));
        assert!(newer("v1.0.0", "0.9.12"));
        assert!(newer("0.10.0", "0.9.0"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.1.0", "0.2.0"));
        assert!(!newer("garbage", "0.1.0"));
    }

    /// A package signed with `cargo tauri signer sign` (test key, password "test") checks out, and a
    /// changed byte doesn't.
    #[cfg(target_os = "linux")]
    #[test]
    fn pi_signature() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/update");
        let data = std::fs::read(dir.join("pkg.txt")).unwrap();
        let sig = std::fs::read_to_string(dir.join("pkg.txt.sig")).unwrap();
        let key = std::fs::read_to_string(dir.join("test.key.pub")).unwrap();
        assert!(pi::verify(&data, &sig, &key).is_ok());
        let mut bad = data.clone();
        bad[0] ^= 1;
        assert!(pi::verify(&bad, &sig, &key).is_err());
    }
}
