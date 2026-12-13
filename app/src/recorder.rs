//! Ride recording: one line per second, appended and flushed as we go, so a crash or power cut
//! loses seconds, not the ride. At the end the lines become a .fit file plus a small .json with
//! the totals and the upload state. A ride found without its .json at startup was interrupted:
//! it's finished then.
//!
//! Files in the rides folder, per ride: `<id>.csv` (the raw seconds), `<id>.fit`, `<id>.json`.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fit::{self, Rec};

/// fsync every this many lines (a power cut loses at most this many seconds).
const SYNC_EVERY: u32 = 5;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Upload {
    /// "" (not sent), "uploading", "done", "error"
    pub status: String,
    pub activity_id: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Ride {
    pub id: String,
    pub name: String,
    pub start: i64,
    pub elapsed_s: u32,
    pub moving_s: u32,
    pub avg_power: Option<u16>,
    pub max_power: Option<u16>,
    pub avg_hr: Option<u8>,
    pub max_hr: Option<u8>,
    pub avg_cadence: Option<u8>,
    pub kj: f64,
    /// Finished after a crash instead of with the Finish button.
    pub recovered: bool,
    pub strava: Upload,
    /// Sent to the rider's account on their WattForge server (`activity_id` unused).
    pub server: Upload,
    /// Virtual distance (flat road at the ridden power), km.
    pub distance_km: f64,
    pub np: Option<u16>,
    /// Training load (TSS: an hour at base watt = 100) and intensity (NP / base watt).
    pub tss: Option<f64>,
    pub intensity: Option<f64>,
    /// Best average power over 5 s, 1, 5 and 20 min; `pb` = better than any earlier ride.
    pub best: Vec<Best>,
    /// Base watt during the ride.
    pub ftp: Option<f64>,
    /// A new base watt this ride points to (ramp test result, or a strong 20 min).
    pub ftp_suggest: Option<u16>,
    /// "ramp" | "20min"
    pub ftp_why: String,
    /// Seconds in each heart-rate zone (Z1..Z5) when the rider set a max heart rate.
    pub hr_zones: Vec<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Best {
    pub secs: u32,
    pub watts: u16,
    pub pb: bool,
}

/// What the recorder needs to know about the ride besides the seconds.
#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub ftp: f64,
    /// "ramp" for the ramp test.
    pub test: String,
    pub max_hr: Option<u8>,
}

pub const BEST_SECS: [u32; 4] = [5, 60, 300, 1200];

/// Heart-rate zones as fractions of max HR: Z1 < 60 %, Z2 < 70 %, Z3 < 80 %, Z4 < 90 %, Z5 above.
pub fn hr_zone(hr: u8, max: u8) -> usize {
    let f = hr as f64 / max.max(1) as f64;
    [0.6, 0.7, 0.8, 0.9].iter().position(|&z| f < z).unwrap_or(4)
}

pub struct Recorder {
    dir: PathBuf,
    id: String,
    file: File,
    last_unix: i64,
    unsynced: u32,
}

/// 2026-12-06 18:42:05 UTC -> "20261206-184205"
pub(crate) fn stamp(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

impl Recorder {
    pub fn start(dir: &Path, name: &str, unix: i64, meta: &Meta) -> std::io::Result<Recorder> {
        fs::create_dir_all(dir)?;
        let id = stamp(unix);
        let mut file = OpenOptions::new().create(true).append(true).open(dir.join(format!("{id}.csv")))?;
        writeln!(file, "# wattforge ride v1")?;
        writeln!(file, "# name={}", name.replace('\n', " "))?;
        writeln!(file, "# ftp={}", meta.ftp)?;
        if !meta.test.is_empty() {
            writeln!(file, "# test={}", meta.test)?;
        }
        if let Some(m) = meta.max_hr {
            writeln!(file, "# maxhr={m}")?;
        }
        writeln!(file, "unix,power,cadence,hr,paused")?;
        file.flush()?;
        Ok(Recorder { dir: dir.to_path_buf(), id, file, last_unix: 0, unsynced: 0 })
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Called every tick; writes at most one line per wall-clock second.
    pub fn sample(&mut self, unix: i64, power: Option<f64>, cadence: Option<f64>, hr: Option<f64>, paused: bool) {
        if unix <= self.last_unix {
            return;
        }
        self.last_unix = unix;
        let n = |v: Option<f64>| v.map(|v| format!("{}", v.round().max(0.0) as u32)).unwrap_or_default();
        let line = format!("{unix},{},{},{},{}\n", n(power), n(cadence), n(hr), u8::from(paused));
        if let Err(e) = self.file.write_all(line.as_bytes()) {
            eprintln!("[wattforge] recording failed: {e}");
            return;
        }
        self.unsynced += 1;
        if self.unsynced >= SYNC_EVERY {
            self.unsynced = 0;
            let _ = self.file.sync_data();
        }
    }

    /// End of the ride: write the .fit and .json. `None` if nothing was ridden (the files go).
    pub fn finish(self) -> std::io::Result<Option<Ride>> {
        let _ = self.file.sync_all();
        drop(self.file);
        finalize(&self.dir, &self.id, false)
    }
}

fn read_csv(path: &Path) -> std::io::Result<(String, Vec<Rec>)> {
    read_csv_meta(path).map(|(n, r, _)| (n, r))
}

fn read_csv_meta(path: &Path) -> std::io::Result<(String, Vec<Rec>, Meta)> {
    let mut name = String::from("Ride");
    let mut meta = Meta::default();
    let mut recs = Vec::new();
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        if let Some(n) = line.strip_prefix("# name=") {
            name = n.to_string();
            continue;
        }
        if let Some(v) = line.strip_prefix("# ftp=") {
            meta.ftp = v.trim().parse().unwrap_or(0.0);
            continue;
        }
        if let Some(v) = line.strip_prefix("# test=") {
            meta.test = v.trim().to_string();
            continue;
        }
        if let Some(v) = line.strip_prefix("# maxhr=") {
            meta.max_hr = v.trim().parse().ok();
            continue;
        }
        let f: Vec<&str> = line.split(',').collect();
        let Some(unix) = f.first().and_then(|s| s.parse::<i64>().ok()) else { continue };
        if f.len() < 5 {
            continue; // a line cut off by a crash
        }
        recs.push(Rec {
            unix,
            power: f[1].parse::<u32>().ok().map(|v| v.min(u16::MAX as u32 - 1) as u16),
            cadence: f[2].parse::<u32>().ok().map(|v| v.min(254) as u8),
            hr: f[3].parse::<u32>().ok().map(|v| v.min(254) as u8),
            paused: f[4].trim() == "1",
        });
    }
    Ok((name, recs, meta))
}

fn finalize(dir: &Path, id: &str, recovered: bool) -> std::io::Result<Option<Ride>> {
    let csv = dir.join(format!("{id}.csv"));
    let (name, recs, meta) = read_csv_meta(&csv)?;
    if recs.is_empty() { // nothing at all; a ride never pedalled (all paused) still gets a summary
        fs::remove_file(&csv)?;
        return Ok(None);
    }
    fs::write(dir.join(format!("{id}.fit")), fit::activity(&recs))?;
    let t = fit::totals(&recs);
    let ride = Ride {
        id: id.to_string(),
        name,
        start: recs[0].unix,
        elapsed_s: t.elapsed_s,
        moving_s: t.moving_s,
        avg_power: t.avg_power,
        max_power: t.max_power,
        avg_hr: t.avg_hr,
        max_hr: t.max_hr,
        avg_cadence: t.avg_cadence,
        kj: (t.kj * 10.0).round() / 10.0,
        recovered,
        strava: Upload::default(),
        server: Upload::default(),
        ..Default::default()
    };
    let ride = analyse(dir, ride, &recs, &meta);
    save(dir, &ride)?;
    Ok(Some(ride))
}

/// Distance, load, best efforts (+ personal bests against earlier rides), a base-watt suggestion
/// and heart-rate zones.
fn analyse(dir: &Path, mut ride: Ride, recs: &[Rec], meta: &Meta) -> Ride {
    ride.distance_km = (fit::distance_m(recs) / 10.0).round() / 100.0;
    ride.np = fit::normalized_power(recs);
    let ftp = (meta.ftp > 0.0).then_some(meta.ftp);
    ride.ftp = ftp;
    if let (Some(np), Some(ftp)) = (ride.np, ftp) {
        let i = np as f64 / ftp;
        ride.intensity = Some((i * 100.0).round() / 100.0);
        ride.tss = Some((ride.moving_s as f64 * i * i / 36.0).round());
    }
    let earlier: Vec<Ride> = list(dir).into_iter().filter(|r| r.id != ride.id).collect();
    ride.best = BEST_SECS
        .iter()
        .filter_map(|&secs| {
            let watts = fit::best_power(recs, secs as usize)?;
            let before = earlier.iter().filter_map(|r| r.best.iter().find(|b| b.secs == secs)).map(|b| b.watts).max();
            Some(Best { secs, watts, pb: watts > 0 && before.is_some_and(|b| watts > b) })
        })
        .collect();
    let best = |s: usize| fit::best_power(recs, s).map(f64::from);
    if meta.test == "ramp" {
        // Ramp test: 75 % of the best minute.
        if let Some(m) = best(60).filter(|&m| m > 50.0) {
            ride.ftp_suggest = Some((m * 0.75).round() as u16);
            ride.ftp_why = "ramp".into();
        }
    } else if let (Some(b20), Some(ftp)) = (best(1200), ftp) {
        // A strong 20 minutes: 95 % of it is above the current base watt.
        if b20 * 0.95 >= ftp + 3.0 {
            ride.ftp_suggest = Some((b20 * 0.95).round() as u16);
            ride.ftp_why = "20min".into();
        }
    }
    if let Some(max) = meta.max_hr {
        let mut z = vec![0u32; 5];
        for r in recs.iter().filter(|r| !r.paused) {
            if let Some(hr) = r.hr.filter(|&h| h > 0) {
                z[hr_zone(hr, max)] += 1;
            }
        }
        if z.iter().any(|&s| s > 0) {
            ride.hr_zones = z;
        }
    }
    ride
}

pub fn save(dir: &Path, ride: &Ride) -> std::io::Result<()> {
    let tmp = dir.join(format!("{}.json.tmp", ride.id));
    fs::write(&tmp, serde_json::to_vec_pretty(ride)?)?;
    fs::rename(tmp, dir.join(format!("{}.json", ride.id)))
}

pub fn fit_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.fit"))
}

/// Finish rides that were cut off (crash, power cut). Call before a new ride starts.
pub fn recover(dir: &Path) -> Vec<Ride> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "csv") && !p.with_extension("json").exists() {
            let id = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
            match finalize(dir, &id, true) {
                Ok(Some(r)) => out.push(r),
                Ok(None) => {}
                Err(e) => eprintln!("[wattforge] recovering ride {id}: {e}"),
            }
        }
    }
    out
}

/// All finished rides, newest first.
pub fn list(dir: &Path) -> Vec<Ride> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut rides: Vec<Ride> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| serde_json::from_slice(&fs::read(p).ok()?).ok())
        .collect();
    rides.sort_by(|a, b| b.start.cmp(&a.start));
    rides
}

pub fn load(dir: &Path, id: &str) -> Option<Ride> {
    serde_json::from_slice(&fs::read(dir.join(format!("{id}.json"))).ok()?).ok()
}

/// Discard a ride: its files move to `<rides>/.discarded/` (gone from the lists; emptied after
/// 30 days), so a wrong tap can still be undone by hand.
pub fn discard(dir: &Path, id: &str) -> std::io::Result<()> {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return Err(std::io::Error::other("bad ride id"));
    }
    let bin = dir.join(".discarded");
    fs::create_dir_all(&bin)?;
    for ext in ["json", "fit", "csv"] {
        let f = dir.join(format!("{id}.{ext}"));
        if f.exists() {
            fs::rename(&f, bin.join(format!("{id}.{ext}")))?;
        }
    }
    let month = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400);
    for e in fs::read_dir(&bin)?.flatten() {
        if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t < month) {
            let _ = fs::remove_file(e.path());
        }
    }
    Ok(())
}

/// The ride's power in `n` slices (average of each, pauses left out; None = no power then).
pub fn power_trace(dir: &Path, id: &str, n: usize) -> Vec<Option<u16>> {
    trace(dir, id, n, |r| r.power.map(u32::from))
}

/// Heart rate the same way (empty-ish without a strap).
pub fn hr_trace(dir: &Path, id: &str, n: usize) -> Vec<Option<u16>> {
    trace(dir, id, n, |r| r.hr.map(u32::from))
}

fn trace(dir: &Path, id: &str, n: usize, value: impl Fn(&Rec) -> Option<u32>) -> Vec<Option<u16>> {
    let Ok((_, recs)) = read_csv(&dir.join(format!("{id}.csv"))) else { return Vec::new() };
    let moving: Vec<&Rec> = recs.iter().filter(|r| !r.paused).collect();
    if moving.is_empty() || n == 0 {
        return Vec::new();
    }
    let n = n.min(moving.len());
    (0..n)
        .map(|i| {
            let part = &moving[i * moving.len() / n..(i + 1) * moving.len() / n];
            let p: Vec<u32> = part.iter().filter_map(|r| value(r)).collect();
            (!p.is_empty()).then(|| (p.iter().sum::<u32>() / p.len() as u32) as u16)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wattforge-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn stamps_dates() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_796_582_525), "20261206-184205");
        assert_eq!(stamp(951_782_400), "20000229-000000");
    }

    #[test]
    fn records_finishes_and_recovers() {
        let dir = tmpdir("rec");
        let t0 = 1_796_582_525;
        let mut r = Recorder::start(&dir, "Free ride", t0, &Meta { ftp: 200.0, ..Default::default() }).unwrap();
        for i in 0..120 {
            r.sample(t0 + i, Some(200.0), Some(90.0), if i < 60 { Some(130.0) } else { None }, i >= 100);
            r.sample(t0 + i, Some(999.0), None, None, false); // same second: ignored
        }
        let ride = r.finish().unwrap().unwrap();
        assert_eq!((ride.moving_s, ride.avg_power, ride.max_power), (100, Some(200), Some(200)));
        assert!(fit_path(&dir, &ride.id).exists());
        assert_eq!(list(&dir), vec![ride.clone()]);

        // A ride cut off mid-line by a crash.
        let mut r = Recorder::start(&dir, "Crashed", t0 + 3600, &Meta { ftp: 200.0, ..Default::default() }).unwrap();
        for i in 0..30 {
            r.sample(t0 + 3600 + i, Some(150.0), Some(85.0), None, false);
        }
        let id = r.id().to_string();
        drop(r);
        let mut f = OpenOptions::new().append(true).open(dir.join(format!("{id}.csv"))).unwrap();
        f.write_all(b"1796586155,15").unwrap();
        let rec = recover(&dir);
        assert_eq!(rec.len(), 1);
        assert!(rec[0].recovered && rec[0].moving_s == 30 && rec[0].name == "Crashed");
        assert_eq!(list(&dir)[0].id, id, "newest first");

        // Never pedalled: nothing kept.
        let r = Recorder::start(&dir, "Nothing", t0 + 7200, &Meta { ftp: 200.0, ..Default::default() }).unwrap();
        assert_eq!(r.finish().unwrap(), None);
        assert_eq!(list(&dir).len(), 2);

        // The summary's power trace: pauses left out, averaged per slice.
        let trace = power_trace(&dir, &ride.id, 4);
        assert_eq!(trace, vec![Some(200); 4]);
        assert_eq!(power_trace(&dir, &ride.id, 1000).len(), 100);

        // Discard: out of the list, files kept aside.
        discard(&dir, &ride.id).unwrap();
        assert_eq!(list(&dir).len(), 1);
        assert!(dir.join(".discarded").join(format!("{}.fit", ride.id)).exists());
        assert!(discard(&dir, "../x").is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
