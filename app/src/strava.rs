//! Strava: connect (OAuth in the rider's own browser) and upload rides as .fit files.
//!
//! Strava has no shared app for small projects: each rider makes an API app on
//! https://www.strava.com/settings/api and pastes its Client ID + Client Secret into a page this
//! module serves on 127.0.0.1 (the widgets can't take keyboard input). Strava then sends the
//! browser back to that local page with a code, which we trade for tokens. localhost/127.0.0.1
//! are always allowed as callback addresses, so no other setup is needed.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::config;

const API: &str = "https://www.strava.com/api/v3";
const TOKEN_URL: &str = "https://www.strava.com/oauth/token";
const AUTH_URL: &str = "https://www.strava.com/oauth/authorize";
/// The connect page stays up this long.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15 * 60);

fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("WattForge")
        .build()
        .expect("http client")
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: String,
    expires_at: i64,
    athlete: Option<Athlete>,
}

#[derive(Deserialize)]
struct Athlete {
    firstname: Option<String>,
    lastname: Option<String>,
}

fn token_request(form: &[(&str, &str)]) -> Result<TokenReply, String> {
    let r = client().post(TOKEN_URL).form(form).send().map_err(|e| format!("can't reach Strava ({e})"))?;
    let status = r.status();
    let body = r.text().unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Strava said {status}: {}", short(&body)));
    }
    serde_json::from_str(&body).map_err(|e| format!("unexpected answer from Strava ({e})"))
}

fn short(s: &str) -> String {
    s.chars().take(200).collect()
}

/// A working access token, refreshed if it's (nearly) expired. Updates `s` when refreshed.
pub fn access_token(s: &mut config::Strava) -> Result<String, String> {
    if !s.connected() {
        return Err("Strava isn't connected".into());
    }
    if s.expires_at > now() + 120 {
        return Ok(s.access_token.clone());
    }
    let t = token_request(&[
        ("client_id", &s.client_id),
        ("client_secret", &s.client_secret),
        ("grant_type", "refresh_token"),
        ("refresh_token", &s.refresh_token),
    ])?;
    s.access_token = t.access_token;
    s.refresh_token = t.refresh_token;
    s.expires_at = t.expires_at;
    Ok(s.access_token.clone())
}

#[derive(Deserialize)]
struct UploadReply {
    id: Option<u64>,
    error: Option<String>,
    activity_id: Option<u64>,
}

/// Upload a .fit and wait until Strava has made an activity of it. Returns the activity id.
pub fn upload(token: &str, fit: &Path, name: &str, external_id: &str) -> Result<u64, String> {
    let file = reqwest::blocking::multipart::Part::file(fit)
        .map_err(|e| format!("can't read {} ({e})", fit.display()))?
        .file_name(format!("{external_id}.fit"));
    let form = reqwest::blocking::multipart::Form::new()
        .part("file", file)
        .text("data_type", "fit")
        .text("name", name.to_string())
        .text("description", "Ridden with WattForge")
        .text("trainer", "1")
        .text("external_id", external_id.to_string());
    let r = client()
        .post(format!("{API}/uploads"))
        .bearer_auth(token)
        .multipart(form)
        .send()
        .map_err(|e| format!("can't reach Strava ({e})"))?;
    let status = r.status();
    let body = r.text().unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Strava said {status}: {}", short(&body)));
    }
    let mut up: UploadReply = serde_json::from_str(&body).map_err(|e| format!("unexpected answer from Strava ({e})"))?;
    let id = up.id.ok_or("Strava gave no upload id")?;
    // Strava processes uploads in the background: ask until it's done (usually a few seconds).
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(e) = up.error.filter(|e| !e.is_empty()) {
            return Err(e);
        }
        if let Some(a) = up.activity_id {
            return Ok(a);
        }
        if Instant::now() > deadline {
            return Err("Strava is still processing it; try again in a minute".into());
        }
        std::thread::sleep(Duration::from_secs(2));
        let r = client()
            .get(format!("{API}/uploads/{id}"))
            .bearer_auth(token)
            .send()
            .map_err(|e| format!("can't reach Strava ({e})"))?;
        up = r.json().map_err(|e| format!("unexpected answer from Strava ({e})"))?;
    }
}

/// Strava's "duplicate of activity 123" error: the ride is already there.
pub fn duplicate_of(error: &str) -> Option<u64> {
    let i = error.find("/activities/")? + "/activities/".len();
    error[i..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
}

// ---------- connecting (a tiny local web server) ----------

/// What the connect flow needs from the app.
pub trait Store: Send + 'static {
    fn load(&self) -> config::Strava;
    fn save(&self, s: config::Strava);
    /// Connected, failed or gave up: tell the UI.
    fn done(&self, result: Result<String, String>);
}

/// Start the connect page; returns its address (open it in the browser).
pub fn connect(store: impl Store) -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    listener.set_nonblocking(true)?;
    let url = base.clone();
    std::thread::spawn(move || {
        let deadline = Instant::now() + CONNECT_TIMEOUT;
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    match handle(stream, &base, &store) {
                        Some(result) => {
                            store.done(result);
                            return;
                        }
                        None => continue,
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        store.done(Err("timed out".into()));
    });
    Ok(url)
}

fn authorize_url(client_id: &str, base: &str) -> String {
    format!(
        "{AUTH_URL}?client_id={}&response_type=code&redirect_uri={}&approval_prompt=auto&scope=activity:write",
        enc(client_id),
        enc(&format!("{base}/callback"))
    )
}

/// Serve one request. `Some(result)` when the flow is over.
fn handle(mut stream: TcpStream, base: &str, store: &impl Store) -> Option<Result<String, String>> {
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
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));

    let reply = |stream: &mut TcpStream, status: &str, extra: &str, body: &str| {
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
            body.len()
        );
    };
    let redirect = |stream: &mut TcpStream, to: &str| reply(stream, "302 Found", &format!("Location: {to}\r\n"), "");

    match (method.as_str(), path) {
        ("GET", "/") => {
            let s = store.load();
            if !s.client_id.is_empty() && !s.client_secret.is_empty() {
                redirect(&mut stream, &authorize_url(&s.client_id, base));
            } else {
                reply(&mut stream, "200 OK", "", &form_page(""));
            }
            None
        }
        ("GET", "/change") => {
            reply(&mut stream, "200 OK", "", &form_page(""));
            None
        }
        ("POST", "/save") => {
            let mut body = vec![0; len.min(64 * 1024)];
            reader.read_exact(&mut body).ok()?;
            let form = parse_query(&String::from_utf8_lossy(&body));
            let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
            let (id, secret) = (get("client_id"), get("client_secret"));
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) || secret.len() < 20 {
                reply(&mut stream, "200 OK", "", &form_page("That doesn't look right: the Client ID is a number and the Client Secret is a long code."));
                return None;
            }
            let mut s = store.load();
            s.client_id = id;
            s.client_secret = secret;
            store.save(s.clone());
            redirect(&mut stream, &authorize_url(&s.client_id, base));
            None
        }
        ("GET", "/callback") => {
            let q = parse_query(query);
            let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
            if !get("error").is_empty() {
                reply(&mut stream, "200 OK", "", &done_page(false, "You said no on Strava, so nothing changed. You can close this tab."));
                return Some(Err("not allowed on Strava".into()));
            }
            if !get("scope").split(',').any(|s| s == "activity:write") {
                reply(&mut stream, "200 OK", "", &done_page(false,
                    "WattForge needs permission to <b>upload your activities</b>. Please start again and leave that box ticked."));
                return Some(Err("upload permission not given".into()));
            }
            let mut s = store.load();
            let result = token_request(&[
                ("client_id", &s.client_id),
                ("client_secret", &s.client_secret),
                ("code", &get("code")),
                ("grant_type", "authorization_code"),
            ]);
            match result {
                Ok(t) => {
                    s.access_token = t.access_token;
                    s.refresh_token = t.refresh_token;
                    s.expires_at = t.expires_at;
                    s.athlete = t
                        .athlete
                        .map(|a| {
                            let last = a.lastname.unwrap_or_default();
                            format!("{} {}", a.firstname.unwrap_or_default(), last.chars().next().map(|c| format!("{c}.")).unwrap_or_default())
                                .trim()
                                .to_string()
                        })
                        .unwrap_or_else(|| "Strava".into());
                    let who = s.athlete.clone();
                    store.save(s);
                    reply(&mut stream, "200 OK", "", &done_page(true, &format!("Connected as <b>{}</b>. Rides can go to Strava now. You can close this tab.", html(&who))));
                    Some(Ok(who))
                }
                Err(e) => {
                    reply(&mut stream, "200 OK", "", &done_page(false, &format!(
                        "Strava didn't accept it: {}<br><br>If the Client Secret was mistyped, <a href=\"/change\">enter it again</a>.", html(&e))));
                    None
                }
            }
        }
        _ => {
            reply(&mut stream, "404 Not Found", "", "");
            None
        }
    }
}

pub(crate) const PAGE_STYLE: &str = "body{font:17px/1.5 system-ui,sans-serif;background:#0b0e13;color:#f4f6fa;max-width:640px;margin:48px auto;padding:0 20px}
h1{font-size:28px;margin:0 0 6px}h1 span{color:#ffa628}ol{padding-left:22px}li{margin:8px 0}code{background:#1c222c;padding:2px 6px;border-radius:5px}
a{color:#ffa628}label{display:block;font-weight:700;margin:18px 0 6px}input{width:100%;font:inherit;padding:12px;border-radius:10px;border:1px solid #333b48;background:#151a22;color:inherit}
button{margin-top:22px;font:inherit;font-weight:800;padding:14px 22px;border:0;border-radius:12px;background:#fc5200;color:#fff;cursor:pointer}
.err{background:#3a1018;border:1px solid #ff4f63;padding:12px;border-radius:10px}.dim{color:#9aa3b2;font-size:15px}";

fn form_page(error: &str) -> String {
    let err = if error.is_empty() { String::new() } else { format!("<p class=err>{}</p>", html(error)) };
    format!(
        "<!doctype html><meta charset=utf-8><title>Connect Strava</title><style>{PAGE_STYLE}</style>
<h1>Watt<span>Forge</span> → Strava</h1>
<p>Strava wants every app to have its own key. Making one takes a minute:</p>
<ol>
<li>Open <a href=\"https://www.strava.com/settings/api\" target=_blank>strava.com/settings/api</a> (log in if asked).</li>
<li>Create an app: any name and icon, <b>Website</b> <code>http://localhost</code>, <b>Authorization Callback Domain</b> <code>localhost</code>.</li>
<li>Copy the <b>Client ID</b> and <b>Client Secret</b> into the boxes below.</li>
</ol>
{err}
<form method=post action=/save>
<label for=id>Client ID</label><input id=id name=client_id inputmode=numeric autocomplete=off required>
<label for=secret>Client Secret</label><input id=secret name=client_secret autocomplete=off required>
<button>Continue to Strava</button>
</form>
<p class=dim>These stay on this computer, in WattForge's settings file. Next, Strava asks you to allow uploads.</p>"
    )
}

fn done_page(ok: bool, msg: &str) -> String {
    format!(
        "<!doctype html><meta charset=utf-8><title>Strava</title><style>{PAGE_STYLE}</style><h1>{}</h1><p>{msg}</p>",
        if ok { "Strava connected ✓" } else { "Not connected" }
    )
}

pub(crate) fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub(crate) fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| {
        let (k, v) = p.split_once('=').unwrap_or((p, ""));
        (dec(k), dec(v))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn query_and_duplicates() {
        assert_eq!(parse_query("a=1&b=x%2By+z&scope=read,activity:write"), vec![
            ("a".into(), "1".into()), ("b".into(), "x+y z".into()), ("scope".into(), "read,activity:write".into())]);
        assert_eq!(dec("100%"), "100%");
        assert_eq!(enc("http://127.0.0.1:5/callback"), "http%3A%2F%2F127.0.0.1%3A5%2Fcallback");
        assert_eq!(duplicate_of("x.fit duplicate of <a href='/activities/1234567' target='_blank'>Ride</a>"), Some(1234567));
        assert_eq!(duplicate_of("Improperly formatted data."), None);
    }

    #[derive(Clone, Default)]
    struct Mem(Arc<Mutex<(config::Strava, Option<Result<String, String>>)>>);
    impl Store for Mem {
        fn load(&self) -> config::Strava {
            self.0.lock().unwrap().0.clone()
        }
        fn save(&self, s: config::Strava) {
            self.0.lock().unwrap().0 = s;
        }
        fn done(&self, r: Result<String, String>) {
            self.0.lock().unwrap().1 = Some(r);
        }
    }

    fn http(base: &str, req: &str) -> String {
        let mut s = TcpStream::connect(base.trim_start_matches("http://")).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn connect_page_takes_the_key_and_sends_you_to_strava() {
        let store = Mem::default();
        let base = connect(store.clone()).unwrap();
        let page = http(&base, "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("Client Secret"));

        let bad = "client_id=abc&client_secret=x";
        let r = http(&base, &format!("POST /save HTTP/1.1\r\nContent-Length: {}\r\n\r\n{bad}", bad.len()));
        assert!(r.contains("doesn't look right"));

        let good = "client_id=12345&client_secret=0123456789abcdef0123456789abcdef01234567";
        let r = http(&base, &format!("POST /save HTTP/1.1\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{good}", good.len()));
        assert!(r.starts_with("HTTP/1.1 302"), "{r}");
        assert!(r.contains("Location: https://www.strava.com/oauth/authorize?client_id=12345&"));
        assert!(r.contains(&enc(&format!("{base}/callback"))));
        assert_eq!(store.load().client_id, "12345");

        // Declined on Strava: the flow ends without tokens.
        let r = http(&base, "GET /callback?state=&error=access_denied HTTP/1.1\r\n\r\n");
        assert!(r.contains("You said no"));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(store.0.lock().unwrap().1, Some(Err("not allowed on Strava".into())));
        assert!(!store.load().connected());
    }
}
