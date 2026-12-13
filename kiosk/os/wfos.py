#!/usr/bin/env python3
"""WattForge OS: the kiosk's own service. Serves the home screen (launcher.html) on
http://127.0.0.1:8770/ and does what it asks for:

- streaming: Chromium (kiosk mode, debug port 9222) keeps two kinds of tab: the home screen and at
  most one streaming site. Home pauses the film and shows the home screen; Continue goes back and
  plays it again. Tabs are switched and the film paused over the DevTools protocol (CDP).
- sound (PipeWire, wpctl), brightness (DDC/CI over HDMI, ddcutil), Bluetooth headsets
  (bluetoothctl), power off (systemctl).

The bottom-left corner (oscorner.py) uses the same API. Everything listens on localhost only.
Settings: ~/.config/wattforge-os/settings.json.
"""
import json
import os
import re
import subprocess
import sys
import threading
import time
import urllib.parse
import urllib.request
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

import websocket  # python3-websocket

PORT = 8770
HOME_URL = f"http://127.0.0.1:{PORT}/"
CDP = "http://127.0.0.1:9222"
HERE = os.path.dirname(os.path.abspath(__file__))
CONF_DIR = os.path.join(os.environ.get("XDG_CONFIG_HOME", os.path.expanduser("~/.config")), "wattforge-os")
CONF = os.path.join(CONF_DIR, "settings.json")

# The screen's DDC/CI bus and its quirks (found on the kitchen panel, same board): brightness 0 is
# ignored and can wedge the board, so 1 is the lowest; never touch VCP D6 (power mode).
DDC_BUS = os.environ.get("WFOS_DDC_BUS", "20")
DDC_MIN = 1

DEFAULT_SERVICES = [
    {"name": "Netflix", "url": "https://www.netflix.com", "color": "#e50914", "on": True},
    {"name": "YouTube", "url": "https://www.youtube.com", "color": "#ff0033", "on": True},
    {"name": "Disney+", "url": "https://www.disneyplus.com", "color": "#1a3fb5", "on": True},
    {"name": "Prime Video", "url": "https://www.primevideo.com", "color": "#00a8e1", "on": True},
    {"name": "DRTV", "url": "https://www.dr.dk/drtv", "color": "#64748b", "on": True},
    {"name": "TV 2 Play", "url": "https://play.tv2.dk", "color": "#e8590c", "on": False},
    {"name": "Max", "url": "https://play.max.com", "color": "#5b2cf0", "on": False},
    {"name": "Viaplay", "url": "https://viaplay.dk", "color": "#16a34a", "on": False},
]


def log(*a):
    print("[wfos]", *a, file=sys.stderr, flush=True)


# ---------- settings ----------

_lock = threading.Lock()


def load():
    try:
        with open(CONF) as f:
            s = json.load(f)
    except (OSError, ValueError):
        s = {}
    s.setdefault("services", [dict(x) for x in DEFAULT_SERVICES])
    s.setdefault("theme", "light")
    return s


def save(s):
    os.makedirs(CONF_DIR, exist_ok=True)
    tmp = CONF + ".tmp"
    with open(tmp, "w") as f:
        json.dump(s, f, indent=2)
    os.replace(tmp, CONF)


settings = load()

# ---------- Chromium over CDP ----------


def cdp(path, method="GET"):
    req = urllib.request.Request(CDP + path, method=method)
    with urllib.request.urlopen(req, timeout=3) as r:
        body = r.read()
    try:
        return json.loads(body)
    except ValueError:
        return body.decode(errors="replace")


def tabs():
    try:
        return [t for t in cdp("/json/list") if t.get("type") == "page"]
    except OSError:
        return []


def is_home(t):
    return t.get("url", "").startswith(HOME_URL)


def home_tab():
    return next((t for t in tabs() if is_home(t)), None)


def is_local_page(t):
    """WattForge's own pages on this computer (connect your account / Strava): never the film."""
    host = urllib.parse.urlsplit(t.get("url", "")).hostname or ""
    return not is_home(t) and host in ("127.0.0.1", "localhost", "::1")


def shown():
    """What the screen shows: "home", "stream", or "page" (a WattForge connect page, which the app
    opens itself, so `front` doesn't know about it; Home closes it)."""
    return "page" if any(is_local_page(t) for t in tabs()) else front


def stream_tabs():
    return [t for t in tabs() if not is_home(t) and not is_local_page(t)
            and not t.get("url", "").startswith(("devtools://", "chrome://"))]


def evaluate(tab, js):
    """Run JavaScript in a tab (the film's page): pause / play the video."""
    try:
        ws = websocket.create_connection(tab["webSocketDebuggerUrl"], timeout=3, suppress_origin=True)
        try:
            ws.send(json.dumps({"id": 1, "method": "Runtime.evaluate", "params": {"expression": js, "awaitPromise": False}}))
            ws.recv()
        finally:
            ws.close()
    except Exception as e:  # noqa: BLE001 - a page that doesn't answer must not break Home
        log("evaluate:", e)


PAUSE = "document.querySelectorAll('video').forEach(v => v.pause())"
PLAY = "document.querySelectorAll('video').forEach(v => { if (v.currentTime > 0) v.play().catch(() => {}); })"

front = "home"  # what the screen shows: "home" or "stream"
pending_page = None  # a settings page the home screen should open (asked for from the corner)


def activate(tab):
    cdp("/json/activate/" + tab["id"])


def go_home():
    global front
    for t in stream_tabs():
        evaluate(t, PAUSE)
    # A WattForge connect page is done (or given up) once the rider goes Home: there are no tabs to
    # close it with on the kiosk.
    for t in tabs():
        if is_local_page(t):
            cdp("/json/close/" + t["id"])
    h = home_tab()
    if h:
        activate(h)
    else:
        cdp("/json/new?" + urllib.parse.quote(HOME_URL, safe=""), "PUT")
    front = "home"


def go_stream():
    global front
    st = stream_tabs()
    if not st:
        return False
    activate(st[0])
    evaluate(st[0], PLAY)
    front = "stream"
    return True


def play(url):
    """Open a streaming site; the one already open is closed first (one film at a time),
    unless it's the same site: then it simply continues."""
    global front
    host = urllib.parse.urlsplit(url).hostname or ""
    st = stream_tabs()
    if st and (urllib.parse.urlsplit(st[0].get("url", "")).hostname or "") == host:
        return go_stream()
    for t in st:
        cdp("/json/close/" + t["id"])
    cdp("/json/new?" + urllib.parse.quote(url, safe=""), "PUT")
    front = "stream"
    return True


def close_stream():
    global front
    for t in stream_tabs():
        cdp("/json/close/" + t["id"])
    h = home_tab()
    if h:
        activate(h)
    front = "home"


def stream_info():
    st = stream_tabs()
    if not st:
        return None
    t = st[0]
    host = urllib.parse.urlsplit(t.get("url", "")).hostname or ""
    svc = next((s for s in settings["services"] if (urllib.parse.urlsplit(s["url"]).hostname or "").removeprefix("www.")
                in host), None)
    return {"name": svc["name"] if svc else host.removeprefix("www."), "color": svc["color"] if svc else "#64748b",
            "title": t.get("title", ""), "url": t.get("url", "")}


# ---------- sound ----------


def volume():
    try:
        out = subprocess.run(["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"], capture_output=True, text=True, timeout=2).stdout
    except (OSError, subprocess.TimeoutExpired):
        return None
    m = re.search(r"Volume:\s*([\d.]+)", out)
    if not m:
        return None
    return {"value": round(float(m.group(1)) * 100), "muted": "MUTED" in out, "sink": sink_name()}


def nice_sink(name):
    """wpctl's names are technical: say where the sound comes out."""
    if "HDMI" in name:
        return "Screen (HDMI)"
    if name.startswith("Built-in Audio"):
        return "Headphone jack"
    return name


def sinks():
    """Sound outputs: [{id, name, default}] from `wpctl status`."""
    try:
        out = subprocess.run(["wpctl", "status"], capture_output=True, text=True, timeout=2).stdout
    except (OSError, subprocess.TimeoutExpired):
        return []
    res, on = [], False
    for line in out.splitlines():
        if "Sinks:" in line:
            on = True
            continue
        if on and ("Sources:" in line or "Filters:" in line):
            break
        m = re.search(r"(\*)?\s+(\d+)\. (.+?)\s+\[vol", line) if on else None
        if m:
            res.append({"id": int(m.group(2)), "name": nice_sink(m.group(3).strip()), "default": bool(m.group(1))})
    return res


def sink_name():
    try:
        out = subprocess.run(["wpctl", "inspect", "@DEFAULT_AUDIO_SINK@"], capture_output=True, text=True, timeout=2).stdout
    except (OSError, subprocess.TimeoutExpired):
        return ""
    m = re.search(r'node\.description = "([^"]*)"', out) or re.search(r'node\.nick = "([^"]*)"', out)
    return nice_sink(m.group(1)) if m else ""


def set_volume(v):
    v = max(0, min(100, int(v)))
    subprocess.run(["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "0"], timeout=2)
    subprocess.run(["wpctl", "set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", f"{v / 100:.2f}"], timeout=2)


# ---------- brightness (DDC/CI is slow: the latest value wins, one write at a time) ----------

brightness = {"value": None, "want": None}
_bright_cv = threading.Condition()
DDC = ["ddcutil", "--bus", DDC_BUS, "--noverify", "--sleep-multiplier", ".3"]


def ddc_brightness():
    """The screen's brightness now, or None."""
    try:
        out = subprocess.run(DDC + ["getvcp", "10"], capture_output=True, text=True, timeout=8).stdout
        m = re.search(r"current value =\s*(\d+)", out)
        return int(m.group(1)) if m else None
    except (OSError, subprocess.TimeoutExpired) as e:
        log("brightness read:", e)
        return None


def read_brightness():
    v = ddc_brightness()
    if v is not None:
        brightness["value"] = v


def brightness_worker():
    read_brightness()
    while True:
        with _bright_cv:
            while brightness["want"] is None:
                # The screen may not answer yet at startup (or after it was off): until it has
                # given a value the slider stays disabled, so keep asking.
                if not _bright_cv.wait(timeout=10) and brightness["value"] is None and brightness["want"] is None:
                    _bright_cv.release()
                    try:
                        read_brightness()
                    finally:
                        _bright_cv.acquire()
            v = brightness["want"]
            brightness["want"] = None
        # The screen drops some writes without an error (2026-12-07: ~1 in 3, at any speed), so
        # read it back and write again until it sticks; a newer slider value takes over.
        for attempt in range(6):
            try:
                subprocess.run(DDC + ["setvcp", "10", str(v)], capture_output=True, timeout=8)
            except (OSError, subprocess.TimeoutExpired) as e:
                log("brightness write:", e)
            time.sleep(0.25)
            if brightness["want"] is not None or ddc_brightness() == v:
                break
        else:
            log("brightness: the screen didn't take", v)
        brightness["value"] = v


def set_brightness(v):
    with _bright_cv:
        brightness["want"] = max(DDC_MIN, min(100, int(v)))
        brightness["value"] = brightness["want"]
        _bright_cv.notify()


# ---------- Bluetooth headsets ----------

_scan = {"until": 0.0, "proc": None}


def btctl(*args, timeout=10):
    try:
        return subprocess.run(["bluetoothctl", *args], capture_output=True, text=True, timeout=timeout).stdout
    except (OSError, subprocess.TimeoutExpired):
        return ""


def bt_scan(on):
    if on and time.time() > _scan["until"]:
        if _scan["proc"] and _scan["proc"].poll() is None:
            _scan["proc"].terminate()
        # Classic (BR/EDR) discovery finds headphones; it stops by itself after the timeout.
        _scan["proc"] = subprocess.Popen(["bluetoothctl", "--timeout", "30", "scan", "on"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        _scan["until"] = time.time() + 30
    elif not on and _scan["proc"]:
        _scan["proc"].terminate()
        _scan["until"] = 0.0


def bt_devices():
    """Audio devices BlueZ knows: paired ones and ones seen in the current scan."""
    out = []
    for line in btctl("devices").splitlines():
        m = re.match(r"Device ([0-9A-F:]{17}) (.*)", line.strip())
        if not m:
            continue
        mac, name = m.groups()
        info = btctl("info", mac, timeout=4)
        icon = re.search(r"Icon: (\S+)", info)
        if not icon or not icon.group(1).startswith("audio"):
            continue
        rssi = re.search(r"RSSI: .*?\((-?\d+)\)", info) or re.search(r"RSSI: (-?\d+)", info)
        out.append({
            "mac": mac, "name": name,
            "kind": "Speaker" if "speaker" in icon.group(1) or "card" in icon.group(1) else "Headphones",
            "paired": "Paired: yes" in info, "connected": "Connected: yes" in info,
            "near": bool(rssi), "rssi": int(rssi.group(1)) if rssi else None,
        })
    out.sort(key=lambda d: (not d["connected"], not d["paired"], -(d["rssi"] or -999)))
    return out


def bt_connect(mac):
    """Pair (if needed), trust (so it reconnects by itself) and connect."""
    info = btctl("info", mac, timeout=4)
    if "Paired: yes" not in info:
        btctl("pair", mac, timeout=25)
    btctl("trust", mac)
    out = btctl("connect", mac, timeout=20)
    return "successful" in out.lower() or "Connected: yes" in btctl("info", mac, timeout=4)


def bt_disconnect(mac):
    btctl("disconnect", mac)


def headset():
    for d in bt_devices():
        if d["connected"]:
            return {"name": d["name"], "mac": d["mac"]}
    return None


# ---------- HTTP ----------


def restart_wattforge():
    """WattForge's windows sometimes stop taking touch until XWayland restarts (cause not found yet,
    2026-12-07: a leftover XWayland touch/pointer grab). Save XWayland's grab list for later, then
    restart XWayland only: sway starts it again on demand and start.sh's loop restarts WattForge
    (~2 s). Chromium is a Wayland app, so the film keeps playing. A ride in progress ends
    (WattForge saves it as a crashed ride at the next start)."""
    env = dict(os.environ, DISPLAY=":0")
    stamp = time.strftime("%Y%m%d-%H%M%S")
    try:
        subprocess.run(["setxkbmap", "-option", "grab:debug"], env=env, timeout=3)
        subprocess.run(["xdotool", "key", "XF86LogGrabInfo"], env=env, timeout=3)
        time.sleep(0.5)
        with open("/tmp/sway.log", errors="replace") as f:
            tail = f.readlines()[-300:]
        os.makedirs(os.path.expanduser("~/wf-stuck"), exist_ok=True)
        with open(os.path.expanduser(f"~/wf-stuck/{stamp}.log"), "w") as f:
            f.writelines(tail)
    except (OSError, subprocess.SubprocessError) as e:
        log("grab dump failed:", e)
    # Wait until the finger that tapped "Restart" is surely up: killing XWayland mid-touch could
    # leave sway's touch state half-done (its own stuck-touch path, see CLAUDE.md).
    time.sleep(1.0)
    log("restarting XWayland (WattForge restart)")
    subprocess.run(["pkill", "-x", "Xwayland"], timeout=3)


class Handler(SimpleHTTPRequestHandler):
    def __init__(self, *a, **kw):
        super().__init__(*a, directory=HERE, **kw)

    def log_message(self, fmt, *args):  # quiet
        pass

    def send_json(self, obj, code=200):
        body = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def end_headers(self):
        if not self.path.startswith("/api/"):
            self.send_header("Cache-Control", "no-cache")
        super().end_headers()

    def do_GET(self):
        path = urllib.parse.urlsplit(self.path).path
        if path == "/api/state":
            global pending_page
            page, pending_page = pending_page, None
            return self.send_json({
                "page": page, "front": shown(), "stream": stream_info(), "services": settings["services"],
                "volume": volume(), "sinks": sinks(), "brightness": brightness["value"], "headset": headset(),
                "theme": settings["theme"],
            })
        if path == "/api/quick":  # small and cheap: polled by the corner
            return self.send_json({"front": shown(), "stream": bool(stream_tabs()), "theme": settings["theme"]})
        if path == "/api/bt/devices":
            return self.send_json({"scanning": time.time() < _scan["until"], "devices": bt_devices()})
        if path.startswith("/api/"):
            return self.send_json({"error": "unknown"}, 404)
        if path == "/":
            self.path = "/launcher.html"
        return super().do_GET()

    def do_POST(self):
        global settings
        path = urllib.parse.urlsplit(self.path).path
        n = int(self.headers.get("Content-Length") or 0)
        try:
            body = json.loads(self.rfile.read(n) or b"{}")
        except ValueError:
            return self.send_json({"error": "bad json"}, 400)
        try:
            if path == "/api/play":
                ok = play(body["url"])
            elif path == "/api/home":
                global pending_page
                pending_page = body.get("page")
                go_home()
                ok = True
            elif path == "/api/continue":
                ok = go_stream()
            elif path == "/api/close":
                close_stream()
                ok = True
            elif path == "/api/services":
                with _lock:
                    settings["services"] = [
                        {"name": str(s["name"])[:40], "url": str(s["url"]), "color": str(s.get("color", "#64748b")),
                         "on": bool(s.get("on", True))} for s in body["services"]]
                    save(settings)
                ok = True
            elif path == "/api/theme":
                if body.get("theme") in ("light", "dark"):
                    with _lock:
                        settings["theme"] = body["theme"]
                        save(settings)
                ok = True
            elif path == "/api/volume":
                set_volume(body["value"])
                ok = True
            elif path == "/api/sink":
                subprocess.run(["wpctl", "set-default", str(int(body["id"]))], timeout=2)
                ok = True
            elif path == "/api/brightness":
                set_brightness(body["value"])
                ok = True
            elif path == "/api/bt/scan":
                bt_scan(bool(body.get("on", True)))
                ok = True
            elif path == "/api/bt/connect":
                ok = bt_connect(body["mac"])
            elif path == "/api/bt/disconnect":
                bt_disconnect(body["mac"])
                ok = True
            elif path == "/api/wattforge/restart":
                restart_wattforge()
                ok = True
            elif path == "/api/poweroff":
                subprocess.Popen(["systemctl", "poweroff"])
                ok = True
            else:
                return self.send_json({"error": "unknown"}, 404)
        except (KeyError, TypeError, ValueError, OSError) as e:
            log(path, e)
            return self.send_json({"ok": False, "error": str(e)}, 400)
        return self.send_json({"ok": bool(ok)})


def main():
    threading.Thread(target=brightness_worker, daemon=True).start()
    srv = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    log(f"listening on {HOME_URL}")
    srv.serve_forever()


if __name__ == "__main__":
    main()
