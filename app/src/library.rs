//! The rider's account on a WattForge server (`server/`, with the workout website in `editor/`).
//! Connecting: a local page in the browser (WattForge's windows never take keyboard focus) asks for
//! the server address and the 6-digit code the website shows; the server trades the code for a key
//! for this device. Workouts (favourites first, then the rider's own) are fetched into one file in
//! the data dir, so they work offline too. Rides go up when the rider taps Save after a ride.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::config::WorkoutServer;
use crate::strava::{html, parse_query, PAGE_STYLE};
use crate::workout::{Block, Workout};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const FILE: &str = "server-workouts.json";
const FAVS: &str = "server-favs.json";
const PLAN: &str = "server-plan.json";

/// A workout on a day of the rider's training plan (from the website).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Planned {
    pub id: i64,
    pub day: String,
    pub workout: String,
    pub name: String,
}

/// The WattForge server riders connect to. Self-hosters (and tests against a local server) set
/// `WF_SERVER`; the connect page never asks for an address.
pub const DEFAULT_SERVER: &str = "https://wattforge.bricksandbytes.dk";

pub fn server_url() -> String {
    match std::env::var("WF_SERVER") {
        Ok(s) if !s.trim().is_empty() => normalize_url(&s),
        _ => DEFAULT_SERVER.to_string(),
    }
}

/// "wattforge.example.dk" -> "https://wattforge.example.dk"; no trailing slash.
pub fn normalize_url(s: &str) -> String {
    let s = s.trim().trim_end_matches('/');
    if s.is_empty() || s.starts_with("http://") || s.starts_with("https://") {
        s.to_string()
    } else {
        format!("https://{s}")
    }
}

fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder().timeout(Duration::from_secs(15)).build().expect("http client")
}

/// What the server answers about a problem, said plainly for the panel.
fn status_error(code: u16) -> String {
    match code {
        401 => "this device was disconnected on the website: connect again".into(),
        404 => "that address isn't a WattForge server".into(),
        c => format!("the server answered {c}"),
    }
}

/// Fetch the workouts for the start list: favourites first, then the rider's own (checked + cleaned
/// up), and which of them are favourites. Errors are said plainly for the panel.
pub fn fetch(s: &WorkoutServer) -> Result<(Vec<Workout>, Vec<String>), String> {
    fetch_with(s, &[])
}

fn fetch_with(s: &WorkoutServer, planned: &[String]) -> Result<(Vec<Workout>, Vec<String>), String> {
    if s.url.is_empty() || s.key.is_empty() {
        return Err("not connected".into());
    }
    let resp = client().get(format!("{}/api/workouts", s.url)).bearer_auth(&s.key).send()
        .map_err(|e| format!("can't reach the server ({})", short(&e)))?;
    if resp.status().as_u16() != 200 {
        return Err(status_error(resp.status().as_u16()));
    }
    let raw: Vec<serde_json::Value> = resp.json().map_err(|_| "that address isn't a WattForge server".to_string())?;
    Ok(pick(raw, planned))
}

/// The plan from yesterday (UTC; the page picks the rider's local today) for two weeks. An older
/// server without plans gives an empty one.
fn fetch_plan(s: &WorkoutServer) -> Vec<Planned> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let st = crate::recorder::stamp(now - 86_400);
    let day = format!("{}-{}-{}", &st[0..4], &st[4..6], &st[6..8]);
    client().get(format!("{}/api/plan?from={day}&days=16", s.url)).bearer_auth(&s.key).send().ok()
        .filter(|r| r.status().as_u16() == 200)
        .and_then(|r| r.json::<Vec<Planned>>().ok())
        .unwrap_or_default()
}

/// The synced plan.
pub fn plan(dir: &Path) -> Vec<Planned> {
    std::fs::read(dir.join(PLAN)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Favourites (in the server's order, by name), then the rider's own that aren't favourites.
/// Planned workouts (maybe someone else's public one) come along with the rider's own.
fn pick(raw: Vec<serde_json::Value>, planned: &[String]) -> (Vec<Workout>, Vec<String>) {
    let flag = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    let (mut favs, mut own) = (Vec::new(), Vec::new());
    for v in raw {
        let (fav, mine) = (flag(&v, "fav"), flag(&v, "mine"));
        let in_plan = v.get("id").and_then(|x| x.as_str()).is_some_and(|id| planned.iter().any(|p| p == id));
        if !fav && !mine && !in_plan {
            continue;
        }
        if let Some(w) = serde_json::from_value::<Workout>(v).ok().and_then(clean) {
            if fav { favs.push(w) } else { own.push(w) }
        }
    }
    let ids = favs.iter().map(|w| w.id.clone()).collect();
    favs.extend(own);
    (favs, ids)
}

fn short(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timed out".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        "network error".into()
    }
}

/// Fetch and keep them on disk. Returns how many.
pub fn sync(dir: &Path, s: &WorkoutServer) -> Result<usize, String> {
    let plan = fetch_plan(s);
    let (list, favs) = fetch_with(s, &plan.iter().map(|p| p.workout.clone()).collect::<Vec<_>>())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let put = |name: &str, bytes: Vec<u8>| -> Result<(), String> {
        let tmp = dir.join(format!("{name}.tmp"));
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, dir.join(name)).map_err(|e| e.to_string())
    };
    put(FAVS, serde_json::to_vec(&favs).map_err(|e| e.to_string())?)?;
    put(PLAN, serde_json::to_vec(&plan).map_err(|e| e.to_string())?)?;
    put(FILE, serde_json::to_vec(&list).map_err(|e| e.to_string())?)?;
    Ok(list.len())
}

/// The name other riders see (it can change on the website any time); None if the server doesn't say.
pub fn display_name(s: &WorkoutServer) -> Option<String> {
    let r = client().get(format!("{}/api/me", s.url)).bearer_auth(&s.key).send().ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    let j: serde_json::Value = r.json().ok()?;
    j["display"].as_str().or(j["name"].as_str()).map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
}

/// Ids of the starred workouts from the last sync.
pub fn favs(dir: &Path) -> Vec<String> {
    std::fs::read(dir.join(FAVS)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Send a finished ride (its summary + the .fit) to the rider's account.
pub fn upload_ride(s: &WorkoutServer, id: &str, ride: &serde_json::Value, fit: &Path) -> Result<(), String> {
    if s.url.is_empty() || s.key.is_empty() {
        return Err("not connected to a server".into());
    }
    let bytes = std::fs::read(fit).map_err(|e| format!("can't read the .fit file ({e})"))?;
    let body = serde_json::json!({ "ride": ride, "fit": base64(&bytes) });
    let resp = reqwest::blocking::Client::builder().timeout(Duration::from_secs(60)).build().expect("http client")
        .put(format!("{}/api/rides/{id}", s.url)).bearer_auth(&s.key).json(&body).send()
        .map_err(|e| format!("can't reach the server ({})", short(&e)))?;
    match resp.status().as_u16() {
        200 | 204 => Ok(()),
        c => Err(status_error(c)),
    }
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// This computer's name, for the website's list of connected apps.
fn device_name() -> String {
    let host = std::fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string())
        .or_else(|| std::env::var("COMPUTERNAME").ok()).filter(|h| !h.is_empty());
    match host {
        Some(h) => format!("WattForge on {h}"),
        None => "WattForge".into(),
    }
}

/// Trade the website's pairing code for this device's key. Returns (key, account name).
fn pair(url: &str, code: &str) -> Result<(String, String), String> {
    let info: serde_json::Value = client().get(format!("{url}/api/info")).send()
        .map_err(|e| format!("can't reach the server ({})", short(&e)))?
        .json().map_err(|_| "that address isn't a WattForge server".to_string())?;
    if info.get("app").and_then(|v| v.as_str()) != Some("wattforge") {
        return Err("that address isn't a WattForge server".into());
    }
    if info.get("version").and_then(|v| v.as_u64()).unwrap_or(1) < 2 {
        return Err("that server is too old for accounts: update it".into());
    }
    let resp = client().post(format!("{url}/api/pair/claim"))
        .json(&serde_json::json!({ "code": code, "device": device_name() })).send()
        .map_err(|e| format!("can't reach the server ({})", short(&e)))?;
    let code = resp.status().as_u16();
    let j: serde_json::Value = resp.json().unwrap_or_default();
    if code != 200 {
        return Err(j.get("error").and_then(|v| v.as_str()).map(str::to_string).unwrap_or_else(|| status_error(code)));
    }
    let key = j.get("key").and_then(|v| v.as_str()).ok_or("the server sent no key")?.to_string();
    Ok((key, j.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string()))
}

/// The workouts from the last sync (empty if none).
pub fn load(dir: &Path) -> Vec<Workout> {
    std::fs::read(dir.join(FILE)).ok().and_then(|b| serde_json::from_slice::<Vec<Workout>>(&b).ok()).unwrap_or_default()
        .into_iter().filter_map(clean).collect()
}

/// Forget the synced workouts (server disconnected).
pub fn clear(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(FILE));
    let _ = std::fs::remove_file(dir.join(FAVS));
    let _ = std::fs::remove_file(dir.join(PLAN));
}

/// Keep the engine safe from odd files: sane levels and lengths, nothing empty.
fn clean(mut w: Workout) -> Option<Workout> {
    fn fix(b: &mut Block, depth: u32) -> bool {
        let lvl = |x: &mut f64| {
            *x = if x.is_finite() { x.clamp(0.0, 3.0) } else { 0.5 };
        };
        match b {
            Block::Steady { dur, level, x } => {
                x.cadence = x.cadence.map(|c| c.clamp(30, 200));
                x.text.retain(|t| !t.msg.trim().is_empty());
                x.text.iter_mut().for_each(|t| t.msg = t.msg.chars().take(200).collect());
                lvl(level);
                *dur = (*dur).clamp(1, 86_400);
                true
            }
            Block::Ramp { dur, from, to, x } => {
                x.cadence = x.cadence.map(|c| c.clamp(30, 200));
                x.text.retain(|t| !t.msg.trim().is_empty());
                lvl(from);
                lvl(to);
                *dur = (*dur).clamp(1, 86_400);
                true
            }
            Block::Repeat { count, blocks } => {
                *count = (*count).clamp(1, 99);
                depth < 4 && !blocks.is_empty() && blocks.iter_mut().all(|c| fix(c, depth + 1))
            }
        }
    }
    let ok = !w.id.is_empty() && !w.blocks.is_empty() && w.blocks.iter_mut().all(|b| fix(b, 0));
    w.name = w.name.trim().chars().take(60).collect();
    if w.name.is_empty() {
        w.name = "Workout".into();
    }
    ok.then_some(w)
}

/// Where the connect page keeps what it learns, and how it reports back.
pub trait Store: Send + 'static {
    fn load(&self) -> WorkoutServer;
    /// Server works: save it (and the workouts were synced: `count`).
    fn connected(&self, s: WorkoutServer, count: usize);
    fn done(&self, result: Result<usize, String>);
}

/// Start the connect page for the account on `server`; returns its address (open it in the browser).
pub fn connect(store: impl Store, data_dir: std::path::PathBuf, server: String) -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    listener.set_nonblocking(true)?;
    std::thread::spawn(move || {
        let deadline = Instant::now() + CONNECT_TIMEOUT;
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    if let Some(result) = handle(stream, &store, &data_dir, &server) {
                        store.done(result);
                        return;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        store.done(Err("timed out".into()));
    });
    Ok(url)
}

fn handle(mut stream: TcpStream, store: &impl Store, data_dir: &Path, server: &str) -> Option<Result<usize, String>> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).ok()? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next()?.to_string(), parts.next()?.to_string());
    let path = target.split('?').next().unwrap_or("");
    let mut reply = |body: &str| {
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    };
    match (method.as_str(), path) {
        ("GET", "/") => {
            reply(&form_page(""));
            None
        }
        ("POST", "/save") => {
            let mut body = vec![0; len.min(64 * 1024)];
            reader.read_exact(&mut body).ok()?;
            let form = parse_query(&String::from_utf8_lossy(&body));
            let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
            let mut s = store.load();
            s.url = server.to_string();
            let code: String = get("code").chars().filter(|c| c.is_ascii_digit()).collect();
            if code.len() != 6 {
                reply(&form_page("Type the 6-digit code from the website."));
                return None;
            }
            match pair(&s.url, &code).and_then(|(key, name)| {
                s.key = key;
                s.name = name;
                sync(data_dir, &s)
            }) {
                Ok(n) => {
                    store.connected(s.clone(), n);
                    reply(&done_page(&format!(
                        "WattForge is connected to <b>{}</b>'s account and has <b>{n}</b> workout{} from it (your favourites and your own). Star workouts on the website to have them at the top. You can close this tab.",
                        html(&s.name),
                        if n == 1 { "" } else { "s" },
                    )));
                    Some(Ok(n))
                }
                Err(e) => {
                    reply(&form_page(&format!("That didn't work: {e}.")));
                    None
                }
            }
        }
        _ => {
            let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            None
        }
    }
}

fn form_page(error: &str) -> String {
    let err = if error.is_empty() { String::new() } else { format!("<p class=err>{}</p>", html(error)) };
    format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Workout server</title><style>{PAGE_STYLE}</style>
<h1>Watt<span>Forge</span> · your account</h1>
<p>Your workouts and rides live in your WattForge account. On the website (phone or computer), sign in, open the menu with your name and tap <b>Show a code</b>. Then type it here:</p>
{err}
<form method=post action=/save>
<label for=code>Code from the website</label><input id=code name=code inputmode=numeric pattern=\"[0-9 ]*\" maxlength=7 autocomplete=one-time-code placeholder=\"123 456\" autofocus required>
<button>Connect</button>
</form>
<p class=dim>No password is typed here: the code works once, and WattForge gets its own key, which you can take away again on the website.</p>"
    )
}

fn done_page(msg: &str) -> String {
    format!("<!doctype html><meta charset=utf-8><title>Workout server</title><style>{PAGE_STYLE}</style><h1>Connected ✓</h1><p>{msg}</p>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(normalize_url(" wattforge.example.dk/ "), "https://wattforge.example.dk");
        assert_eq!(normalize_url("http://192.168.1.5:8080"), "http://192.168.1.5:8080");
        assert_eq!(normalize_url(""), "");
    }

    #[test]
    fn cleans_odd_workouts() {
        let raw = r#"[
          {"id":"a","name":" A ","description":"x","updated":"t","blocks":[{"type":"steady","dur":0,"level":9}]},
          {"id":"b","name":"B","blocks":[]},
          {"id":"c","name":"C","blocks":[{"type":"repeat","count":0,"blocks":[{"type":"ramp","dur":60,"from":0.5,"to":1.0}]}]},
          {"id":"d","name":"D","blocks":[{"type":"bogus"}]}
        ]"#;
        let list: Vec<Workout> = serde_json::from_str::<Vec<serde_json::Value>>(raw).unwrap().into_iter()
            .filter_map(|v| serde_json::from_value(v).ok()).filter_map(clean).collect();
        assert_eq!(list.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert_eq!(list[0].name, "A");
        match &list[0].blocks[0] {
            Block::Steady { dur, level, .. } => assert_eq!((*dur, *level), (1, 3.0)),
            _ => panic!(),
        }
        match &list[1].blocks[0] {
            Block::Repeat { count, .. } => assert_eq!(*count, 1),
            _ => panic!(),
        }
    }

    #[test]
    fn favourites_first_then_own() {
        let w = |id: &str, fav: bool, mine: bool| serde_json::json!({"id": id, "name": id, "fav": fav, "mine": mine,
            "blocks": [{"type": "steady", "dur": 60, "level": 0.7}]});
        let (list, favs) = pick(vec![w("a-own", false, true), w("b-public", false, false), w("c-fav", true, false), w("d-both", true, true)], &[]);
        assert_eq!(list.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["c-fav", "d-both", "a-own"]);
        assert_eq!(favs, ["c-fav", "d-both"]);        let (list, _) = pick(vec![w("a-own", false, true), w("b-public", false, false)], &["b-public".to_string()]);
        assert_eq!(list.len(), 2, "a planned public workout comes along");
    }

    #[test]
    fn base64_matches() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0x00, 0x10]), "//4AEA==");
    }

    /// The connect page, against a stand-in server: a wrong code first, then the right one.
    #[test]
    fn connect_page_flow() {
        use std::sync::{Arc, Mutex};
        // Stand-in WattForge server: code "123456" gives key "k"; the key sees one workout.
        let api = TcpListener::bind("127.0.0.1:0").unwrap();
        let api_url = format!("http://127.0.0.1:{}", api.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for s in api.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let (mut auth, mut len) = (false, 0usize);
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() { break; }
                    auth |= h.trim().eq_ignore_ascii_case("authorization: bearer k");
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap(); }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                let (code, out) = match first.split_whitespace().nth(1).unwrap() {
                    "/api/info" => (200, r#"{"app":"wattforge","version":2,"accounts":true}"#.to_string()),
                    "/api/pair/claim" if body.contains("\"123456\"") && body.contains("WattForge") => (200, r#"{"key":"k","name":"bo"}"#.into()),
                    "/api/pair/claim" => (403, r#"{"error":"that code doesn't work"}"#.into()),
                    "/api/workouts" if auth => (200, r#"[{"id":"w1","name":"W1","mine":true,"fav":false,"blocks":[{"type":"steady","dur":60,"level":0.7}]},
                        {"id":"w2","name":"W2","mine":false,"fav":false,"blocks":[{"type":"steady","dur":60,"level":0.7}]}]"#.into()),
                    _ => (401, "{}".into()),
                };
                let mut s = s;
                let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
            }
        });

        #[derive(Clone, Default)]
        struct Mem(Arc<Mutex<(WorkoutServer, Option<Result<usize, String>>)>>);
        impl Store for Mem {
            fn load(&self) -> WorkoutServer { self.0.lock().unwrap().0.clone() }
            fn connected(&self, s: WorkoutServer, _: usize) { self.0.lock().unwrap().0 = s; }
            fn done(&self, r: Result<usize, String>) { self.0.lock().unwrap().1 = Some(r); }
        }
        let dir = std::env::temp_dir().join(format!("wf-lib-{}", std::process::id()));
        let mem = Mem::default();
        let page = connect(mem.clone(), dir.clone(), api_url.clone()).unwrap();
        let post = |code: &str| {
            let body = format!("code={code}");
            let mut s = TcpStream::connect(page.trim_start_matches("http://")).unwrap();
            write!(s, "POST /save HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        assert!(post("12").contains("6-digit code"));
        assert!(post("999999").contains("that code doesn&#39;t work") || post("999999").contains("that code doesn"));
        assert!(mem.0.lock().unwrap().1.is_none());
        assert!(post("123+456").contains("<b>1</b> workout from"));
        assert_eq!(mem.0.lock().unwrap().1, Some(Ok(1)));
        assert_eq!((mem.load().key.as_str(), mem.load().name.as_str()), ("k", "bo"));
        assert_eq!(load(&dir).iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["w1"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Against a real server (`server/wfserver.py`): WF_TEST_URL=http://127.0.0.1:8781
    /// WF_TEST_CODE=<code from the website> cargo test live_server -- --ignored
    #[test]
    #[ignore]
    fn live_server() {
        let url = std::env::var("WF_TEST_URL").expect("WF_TEST_URL");
        let code = std::env::var("WF_TEST_CODE").expect("WF_TEST_CODE");
        let (key, name) = pair(&url, &code).expect("pair");
        let s = WorkoutServer { url, key, name, ..Default::default() };
        let (list, favs) = fetch(&s).expect("fetch");
        eprintln!("account {}: {} workouts, favourites {favs:?}", s.name, list.len());
        let dir = std::env::temp_dir().join(format!("wf-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fit = dir.join("x.fit");
        let recs: Vec<crate::fit::Rec> = (0..60).map(|i| crate::fit::Rec { unix: 1_796_582_525 + i, power: Some(200), cadence: Some(90), hr: None, paused: false }).collect();
        std::fs::write(&fit, crate::fit::activity(&recs)).unwrap();
        let ride = serde_json::json!({"name": "Live test", "start": "2026-12-07T10:00:00Z", "movingS": 60, "kj": 12.0, "avgPower": 200});
        upload_ride(&s, "20261207-100000", &ride, &fit).expect("upload");
        let _ = std::fs::remove_dir_all(dir);
    }
}
