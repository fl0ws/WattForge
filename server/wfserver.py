#!/usr/bin/env python3
"""WattForge server: the workout website (../editor) plus the API WattForge talks to.
Standard library only (SQLite for accounts, workouts and rides). Meant to run in Docker on the
owner's server behind a reverse proxy that does HTTPS (e.g. wattforge.bricksandbytes.dk).

Accounts are by invite: `python3 wfserver.py invite` prints a link (the first person to join is the
admin, who can make more invites on the website). The website signs in with a name + password
(cookie); WattForge (the app) gets its own key by pairing: the website shows a 6-digit code, the app
sends it once (POST /api/pair/claim) and gets a device key (Bearer) back.

  GET    /api/info                        {"app": "wattforge", "version": 2, "accounts": true}
  POST   /api/join      {code,name,password}   make an account from an invite (signs in)
  POST   /api/login     {name,password}        sign in (cookie)
  POST   /api/logout
  GET    /api/me                          {name, display, admin}  (name = sign-in name)
  POST   /api/me        {display}         the name other riders see (empty = the sign-in name)
  POST   /api/password  {old,new}
  GET    /api/workouts                    yours + public ones: [{..., owner, mine, fav, public}]
  POST   /api/workouts                    new workout (body = workout), returns it with its id
  PUT    /api/workouts/<id>               change one of yours
  DELETE /api/workouts/<id>               yours only; kept in the database as deleted
  POST   /api/workouts/<id>/copy          your own copy of one you can see
  PUT    /api/favs/<id> / DELETE          star / unstar
  POST   /api/pair                        (website) a pairing code for WattForge, valid 10 minutes
  POST   /api/pair/claim {code,device}    (app) -> {key, name}
  GET    /api/devices / DELETE /api/devices/<id>   paired apps
  GET    /api/rides                       your rides; PUT /api/rides/<id> {ride, fit (base64)} (app)
  GET    /api/rides/<id>.json             one ride; /api/rides/<id>.fit download; DELETE /api/rides/<id>
         (a ride = the app's summary: totals, NP, TSS, bests, HR zones, trace / hrTrace = averages
         over ~120 equal parts of the moving time)
  GET    /api/invites / POST /api/invites (admin)
  GET    /api/plan?from=YYYY-MM-DD&days=N  your training plan: [{id, day, workout, name, total}]
  POST   /api/plan {day, workout}         put a workout on a day; DELETE /api/plan/<id>

Riding together (buddies see each other's live effort; only buddies can invite you):
  GET    /api/buddies                     {buddies, incoming, outgoing, riders}: [{id, name}]
  POST   /api/buddies {user}              ask a rider (if they asked you already: you're buddies)
  POST   /api/buddies/<id>/accept         DELETE /api/buddies/<id>  (decline / cancel / remove)
  GET    /api/events                      planned rides you host or are asked to
  POST   /api/events {workout, start, invite: [user ids]}   DELETE /api/events/<id> (host)
  GET    /api/together                    (app, ~every 5 s when idle) {invites, events, session}
  POST   /api/together {workout, invite}  start a ride together (workout = the full workout + id)
  POST   /api/together/<id>/join {diff}   /decline  /leave  /go (host: don't wait for the rest)
  POST   /api/together/<id>/state {status, eff, ceff, zone, diff, dist, eased}   (~every 2 s while
         riding) -> the session: the shared clock {pos, running, count, held} + every rider's line
  Sessions live in memory and are saved to the `live` table on every real change (live numbers at
  most every 10 s), so a restart/deploy picks them up again; for 20 s after start everyone counts as
  still pedalling (their apps couldn't post while it was down). The workout clock runs only while
  every rider who started is pedalling; when they all are again: 3 s count, then on.

Data: $WF_DATA (default ./data): wattforge.db + rides/<user id>/<ride id>.fit. Workouts from the
first version (files in data/workouts/) go to the first account that joins.
"""
import base64
import hashlib
import hmac
import json
import os
import re
import secrets
import sqlite3
import sys
import threading
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import unquote, urlsplit

HERE = os.path.dirname(os.path.abspath(__file__))
EDITOR = os.environ.get("WF_EDITOR", os.path.join(HERE, "..", "editor"))
DATA = os.environ.get("WF_DATA", os.path.join(HERE, "data"))
PORT = int(os.environ.get("WF_PORT", "8080"))
PUBLIC_URL = os.environ.get("WF_URL", "").rstrip("/")  # for invite links printed on the command line
ID = re.compile(r"^[a-z0-9][a-z0-9-]{0,79}$")
NAME = re.compile(r"^[A-Za-z0-9._-]{2,32}$")
MAX_BODY = 512 * 1024
MAX_RIDE = 16 * 1024 * 1024
SESSION_DAYS = 60
PAIR_SECS = 600
COOKIE = "wf_session"
DAY = re.compile(r"\d{4}-\d{2}-\d{2}")


def log(*a):
    print("[wfserver]", *a, file=sys.stderr, flush=True)


def now():
    return int(time.time())


def iso(t=None):
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(t))


# ---------- rides ----------

def _num(v, lo=0, hi=1e9):
    return v if isinstance(v, (int, float)) and not isinstance(v, bool) and lo <= v <= hi else None


def _series(v, n=400, hi=5000):
    """A trace from the app: a list of numbers or nulls (gaps), at most n long."""
    if not isinstance(v, list):
        return None
    return [round(x) if _num(x, 0, hi) is not None else None for x in v[:n]]


def clean_ride(r):
    """The ride summary the app sends, keeping only known fields of the right type."""
    out = {"name": str(r.get("name") or "Ride")[:80]}
    start = r.get("start")
    out["start"] = start if isinstance(start, str) and re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ", start) else None
    for k, hi in (("movingS", 1e6), ("elapsedS", 1e6), ("kj", 1e5), ("avgPower", 5000), ("maxPower", 5000),
                  ("avgHr", 255), ("maxHr", 255), ("avgCadence", 255), ("distanceKm", 5000), ("np", 5000),
                  ("tss", 5000), ("intensity", 5), ("ftp", 2000), ("ftpSuggest", 2000)):
        out[k] = _num(r.get(k), 0, hi)
    out["recovered"] = r.get("recovered") is True
    out["test"] = r.get("ftpWhy") == "ramp" or r.get("test") == "ramp"
    best = r.get("best") if isinstance(r.get("best"), list) else []
    out["best"] = [{"secs": int(x["secs"]), "watts": int(x["watts"])} for x in best[:12]
                   if isinstance(x, dict) and _num(x.get("secs"), 1, 1e5) and _num(x.get("watts"), 0, 5000) is not None]
    zones = r.get("hrZones") if isinstance(r.get("hrZones"), list) else []
    out["hrZones"] = [int(z) if _num(z, 0, 1e6) is not None else 0 for z in zones[:5]]
    out["trace"] = _series(r.get("trace")) or []
    out["hrTrace"] = _series(r.get("hrTrace"), hi=255) or []
    return out


# ---------- storage ----------

SCHEMA = """
CREATE TABLE IF NOT EXISTS users (id INTEGER PRIMARY KEY, name TEXT UNIQUE COLLATE NOCASE NOT NULL,
  pw TEXT NOT NULL, admin INTEGER NOT NULL DEFAULT 0, created INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS invites (code TEXT PRIMARY KEY, by_user INTEGER, created INTEGER NOT NULL,
  used_by INTEGER);
CREATE TABLE IF NOT EXISTS keys (id INTEGER PRIMARY KEY, hash TEXT UNIQUE NOT NULL, user_id INTEGER NOT NULL,
  kind TEXT NOT NULL, label TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL, used INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS pair_codes (code TEXT PRIMARY KEY, user_id INTEGER NOT NULL, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS workouts (id TEXT PRIMARY KEY, owner INTEGER, name TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '', blocks TEXT NOT NULL, public INTEGER NOT NULL DEFAULT 0,
  updated INTEGER NOT NULL, deleted INTEGER);
CREATE TABLE IF NOT EXISTS favs (user_id INTEGER NOT NULL, workout_id TEXT NOT NULL, PRIMARY KEY (user_id, workout_id));
CREATE TABLE IF NOT EXISTS plan (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, day TEXT NOT NULL,
  workout_id TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS rides (user_id INTEGER NOT NULL, id TEXT NOT NULL, meta TEXT NOT NULL,
  uploaded INTEGER NOT NULL, PRIMARY KEY (user_id, id));
CREATE TABLE IF NOT EXISTS buddies (a INTEGER NOT NULL, b INTEGER NOT NULL, created INTEGER NOT NULL,
  accepted INTEGER, PRIMARY KEY (a, b));
CREATE TABLE IF NOT EXISTS events (id INTEGER PRIMARY KEY, host INTEGER NOT NULL, workout_id TEXT NOT NULL,
  start INTEGER NOT NULL, created INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS event_riders (event_id INTEGER NOT NULL, user_id INTEGER NOT NULL,
  PRIMARY KEY (event_id, user_id));
CREATE TABLE IF NOT EXISTS live (id TEXT PRIMARY KEY, data TEXT NOT NULL, saved REAL NOT NULL);
"""

_db_lock = threading.Lock()
_db = None


def db():
    global _db
    if _db is None:
        os.makedirs(DATA, exist_ok=True)
        _db = sqlite3.connect(os.path.join(DATA, "wattforge.db"), check_same_thread=False, isolation_level=None)
        _db.row_factory = sqlite3.Row
        _db.execute("PRAGMA journal_mode=WAL")
        _db.executescript(SCHEMA)
        # Added 2026-12-13: the name other riders see (the sign-in name stays private).
        if "display" not in [r[1] for r in _db.execute("PRAGMA table_info(users)")]:
            _db.execute("ALTER TABLE users ADD COLUMN display TEXT NOT NULL DEFAULT ''")
    return _db


def shown(u):
    """The name other riders see: the display name, or the sign-in name until one is set."""
    return (u["display"] if "display" in u.keys() else "") or u["name"]


def clean_display(v):
    v = re.sub(r"\s+", " ", str(v or "")).strip()
    if any(ord(ch) < 32 for ch in v) or len(v) > 40:
        raise ValueError("the name can be at most 40 characters")
    return v


def q(sql, *args):
    with _db_lock:
        return db().execute(sql, args).fetchall()


def q1(sql, *args):
    r = q(sql, *args)
    return r[0] if r else None


def tx(fn):
    """Run fn(conn) in one transaction."""
    with _db_lock:
        c = db()
        c.execute("BEGIN IMMEDIATE")
        try:
            out = fn(c)
            c.execute("COMMIT")
            return out
        except BaseException:
            c.execute("ROLLBACK")
            raise


def import_old_workouts():
    """Version 1 kept workouts as files; they become unowned rows the first account takes over."""
    old = os.path.join(DATA, "workouts")
    if not os.path.isdir(old) or q1("SELECT 1 FROM workouts LIMIT 1"):
        return
    n = 0
    for f in sorted(os.listdir(old)):
        if not f.endswith(".json"):
            continue
        try:
            with open(os.path.join(old, f)) as fh:
                w = json.load(fh)
            w = clean(w)
            wid = f[:-5] if ID.match(f[:-5]) else new_id(w["name"])
            q("INSERT OR IGNORE INTO workouts (id, owner, name, description, blocks, updated) VALUES (?, NULL, ?, ?, ?, ?)",
              wid, w["name"], w["description"], json.dumps(w["blocks"]), now())
            n += 1
        except (OSError, ValueError) as e:
            log(f"skipping old workout {f}: {e}")
    if n:
        log(f"imported {n} workouts from version 1; the first account to join gets them")


# ---------- passwords and keys ----------

def hash_pw(pw, salt=None, n=240_000):
    salt = salt or secrets.token_bytes(16)
    d = hashlib.pbkdf2_hmac("sha256", pw.encode(), salt, n)
    return f"pbkdf2${n}${salt.hex()}${d.hex()}"


def check_pw(pw, stored):
    try:
        _, n, salt, d = stored.split("$")
        got = hashlib.pbkdf2_hmac("sha256", pw.encode(), bytes.fromhex(salt), int(n))
        return hmac.compare_digest(got.hex(), d)
    except (ValueError, TypeError):
        return False


DUMMY_PW = hash_pw("x")  # same work for unknown names, so timing doesn't tell which names exist


def key_hash(k):
    return hashlib.sha256(k.encode()).hexdigest()


def new_key(user_id, kind, label=""):
    k = secrets.token_urlsafe(32)
    q("INSERT INTO keys (hash, user_id, kind, label, created, used) VALUES (?, ?, ?, ?, ?, ?)",
      key_hash(k), user_id, kind, label[:60], now(), now())
    return k


def check_password_rules(pw):
    if not isinstance(pw, str) or len(pw) < 8:
        raise ValueError("the password needs at least 8 characters")
    if len(pw) > 200:
        raise ValueError("that password is too long")


# Failed sign-ins / codes per address: at most 10 per 10 minutes.
_fails = {}
_fails_lock = threading.Lock()


def too_many(ip):
    with _fails_lock:
        t = now()
        _fails[ip] = [x for x in _fails.get(ip, []) if t - x < 600]
        return len(_fails[ip]) >= 10


def failed(ip):
    with _fails_lock:
        _fails.setdefault(ip, []).append(now())


# ---------- workouts ----------

def check_block(b, depth=0):
    if not isinstance(b, dict) or depth > 4:
        raise ValueError("bad block")
    t = b.get("type")
    num = lambda k, lo, hi: isinstance(b.get(k), (int, float)) and not isinstance(b.get(k), bool) and lo <= b[k] <= hi
    if t == "steady":
        ok = num("dur", 1, 86400) and num("level", 0, 3)
    elif t == "ramp":
        ok = num("dur", 1, 86400) and num("from", 0, 3) and num("to", 0, 3)
    elif t == "repeat":
        ok = num("count", 1, 99) and isinstance(b.get("blocks"), list) and 0 < len(b["blocks"]) <= 200
        if ok:
            for c in b["blocks"]:
                check_block(c, depth + 1)
    else:
        ok = False
    if ok and t in ("steady", "ramp"):
        # Extras: cadence target, ERG off, on-screen messages.
        if "cadence" in b:
            ok = num("cadence", 30, 200)
        if "free" in b:
            ok = ok and isinstance(b["free"], bool)
        if "text" in b:
            tx = b["text"]
            ok = ok and isinstance(tx, list) and len(tx) <= 20 and all(
                isinstance(x, dict) and isinstance(x.get("msg"), str) and 0 < len(x["msg"]) <= 200
                and isinstance(x.get("at"), int) and not isinstance(x.get("at"), bool) and 0 <= x["at"] <= 86400 for x in tx)
    if not ok:
        raise ValueError(f"bad {t or 'unknown'} block")


def clean(w):
    """Keep only what WattForge uses, after checking it."""
    if not isinstance(w, dict):
        raise ValueError("not a workout")
    name = str(w.get("name", "")).strip()[:60]
    if not name:
        raise ValueError("the workout needs a name")
    blocks = w.get("blocks")
    if not isinstance(blocks, list) or not 0 < len(blocks) <= 500:
        raise ValueError("the workout needs blocks")
    for b in blocks:
        check_block(b)
    return {"name": name, "description": str(w.get("description", ""))[:2000], "blocks": blocks,
            "public": bool(w.get("public", False))}


def new_id(name):
    base = re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")[:60] or "workout"
    if not base[0].isalnum():
        base = "w-" + base
    wid = base
    while q1("SELECT 1 FROM workouts WHERE id = ?", wid):
        wid = f"{base}-{secrets.token_hex(2)}"
    return wid


def workout_json(r, uid):
    return {"id": r["id"], "name": r["name"], "description": r["description"], "blocks": json.loads(r["blocks"]),
            "public": bool(r["public"]), "updated": iso(r["updated"]), "owner": r["owner_name"] or "",
            "mine": r["owner"] == uid, "fav": bool(r["fav"])}


WORKOUT_SELECT = """SELECT w.*, COALESCE(NULLIF(u.display, ''), u.name) AS owner_name, (f.user_id IS NOT NULL) AS fav FROM workouts w
  LEFT JOIN users u ON u.id = w.owner LEFT JOIN favs f ON f.workout_id = w.id AND f.user_id = ?"""


def visible(uid):
    return [workout_json(r, uid) for r in
            q(WORKOUT_SELECT + " WHERE w.deleted IS NULL AND (w.owner = ? OR w.public = 1) ORDER BY w.name COLLATE NOCASE", uid, uid)]


def one(uid, wid):
    r = q1(WORKOUT_SELECT + " WHERE w.id = ? AND w.deleted IS NULL AND (w.owner = ? OR w.public = 1)", uid, wid, uid)
    return workout_json(r, uid) if r else None


# ---------- riding together ----------

def buddy_ids(uid):
    return {r["o"] for r in q("SELECT CASE WHEN a = ? THEN b ELSE a END AS o FROM buddies WHERE (a = ? OR b = ?) AND accepted IS NOT NULL",
                              uid, uid, uid)}


def user_name(uid):
    u = q1("SELECT * FROM users WHERE id = ?", uid)
    return shown(u) if u else "?"


def buddies_json(uid):
    rows = q("SELECT * FROM buddies WHERE a = ? OR b = ?", uid, uid)
    out = {"buddies": [], "incoming": [], "outgoing": [], "riders": []}
    known = {uid}
    for r in rows:
        other = r["b"] if r["a"] == uid else r["a"]
        known.add(other)
        kind = "buddies" if r["accepted"] else ("outgoing" if r["a"] == uid else "incoming")
        out[kind].append({"id": other, "name": user_name(other)})
    for u in q("SELECT * FROM users ORDER BY created"):
        if u["id"] not in known:
            out["riders"].append({"id": u["id"], "name": shown(u)})
    for v in out.values():
        v.sort(key=lambda x: x["name"].lower())
    return out


def block_secs(b):
    if b.get("type") == "repeat":
        return b["count"] * sum(block_secs(c) for c in b["blocks"])
    return b["dur"]


def clean_session_workout(w):
    c = clean(w)
    wid = str(w.get("id") or "workout")[:80]
    total = sum(block_secs(b) for b in c["blocks"])
    if total > 6 * 3600:
        raise ValueError("that workout is too long to ride together")
    out = {"id": wid, "name": c["name"], "description": c["description"], "blocks": c["blocks"], "total": total}
    if w.get("test"):
        raise ValueError("the ramp test is ridden alone")
    return out


COUNT_S = 3.0      # the 3-2-1 before the clock (re)starts
STALE_S = 15.0     # no state for this long: counts as not pedalling
GONE_S = 120.0     # ... and for this long: out of the ride (the others go on)
INVITE_S = 600.0   # an invite nobody answered stops holding the start after this
LOBBY_S = 900      # events show (and can be joined) from 15 minutes before
STATUSES = ("waiting", "riding", "paused", "lost")

GRACE_S = 20.0     # after a (re)start every rider counts as pedalling this long
SAVE_S = 10.0      # live numbers (effort, distance, last seen) are saved at most this often

_sess = {}
_sess_lock = threading.Lock()
_saved = {}        # session id -> (what was saved, minus the live numbers; when)
LIVE_KEYS = ("last", "eff", "ceff", "zone", "dist", "eased")


def sess_save(s, t):
    """Write the session to the database if it changed (call with _sess_lock held). The clock is
    stored as pos at time `at`, so a running clock needs no saving while it runs."""
    key = json.dumps({k: v for k, v in s.items() if k not in ("pos", "at", "members")}, sort_keys=True) + \
        json.dumps({u: {k: v for k, v in m.items() if k not in LIVE_KEYS} for u, m in s["members"].items()}, sort_keys=True)
    old = _saved.get(s["id"])
    if old and old[0] == key and t - old[1] < SAVE_S:
        return
    data = dict(s, members=list(s["members"].values()))
    q("INSERT OR REPLACE INTO live (id, data, saved) VALUES (?, ?, ?)", s["id"], json.dumps(data), t)
    _saved[s["id"]] = (key, t)


def sess_load(t):
    """At startup: the rides together that were going on before the restart."""
    with _sess_lock:
        for r in q("SELECT data FROM live"):
            s = json.loads(r["data"])
            s["members"] = {m["id"]: m for m in s["members"]}
            for m in s["members"].values():
                # Seen shortly before the restart: give their app GRACE_S to post again.
                if m["joined"] and not m["left"] and s["at"] - m["last"] < GONE_S:
                    m["last"] = max(m["last"], t + GRACE_S - STALE_S)
            _sess[s["id"]] = s
            _saved[s["id"]] = ("", t)
    return len(_sess)


def _f(v, lo, hi, default=0.0):
    return float(v) if isinstance(v, (int, float)) and not isinstance(v, bool) and lo <= v <= hi else default


def sess_tick(s, t):
    """Bring the shared clock up to time t (call with _sess_lock held)."""
    if s["done"]:
        return
    if s["running"]:
        s["pos"] += t - s["at"]
    elif s["count_until"] and t >= s["count_until"]:
        s["pos"] += t - s["count_until"]
        s["running"], s["count_until"], s["ran"] = True, 0.0, True
    s["at"] = t
    if s["pos"] >= s["workout"]["total"]:
        s["pos"], s["running"], s["done"] = s["workout"]["total"], False, True
        return
    live = [m for m in s["members"].values() if m["joined"] and not m["left"] and t - m["last"] < GONE_S]
    # Before the first start everybody who joined counts; later, only those who have ridden
    # (someone dropping in late doesn't stop the others while they get going).
    gate_riders = [m for m in live if m["started"] or not s["ran"]]
    pending = [m for m in s["members"].values() if not m["joined"] and not m["declined"]
               and t - m["invited"] < INVITE_S] if not s["event"] and not s["ran"] else []
    pedalling = lambda m: m["status"] == "riding" and t - m["last"] < STALE_S
    go = bool(gate_riders) and all(pedalling(m) for m in gate_riders) and not pending and t >= s["not_before"]
    s["held"] = [m["name"] for m in gate_riders if not pedalling(m)]
    if s["running"] and not go:
        s["running"] = False
    elif not s["running"] and not s["count_until"] and go:
        s["count_until"] = t + COUNT_S
    elif s["count_until"] and not go:
        s["count_until"] = 0.0


def sess_view(s, uid, t):
    me = s["members"].get(uid)
    riders = []
    for m in s["members"].values():
        if not m["joined"] or m["left"]:
            continue
        status = m["status"] if t - m["last"] < STALE_S else ("lost" if t - m["last"] < GONE_S else "gone")
        riders.append({"id": m["id"], "name": m["name"], "me": m["id"] == uid, "status": status,
                       "eff": m["eff"], "ceff": m["ceff"], "zone": m["zone"], "diff": m["diff"], "dist": m["dist"],
                       "eased": m["eased"], "started": m["started"]})
    pending = [m["name"] for m in s["members"].values() if not m["joined"] and not m["declined"]
               and t - m["invited"] < INVITE_S]
    return {"id": s["id"], "host": user_name(s["host"]), "hostMe": s["host"] == uid, "event": s["event"],
            "workout": s["workout"], "startsAt": s["not_before"] or None,
            "clock": {"pos": round(s["pos"], 2), "running": s["running"], "done": s["done"], "ran": s["ran"],
                      "count": round(max(0.0, s["count_until"] - t), 2) if s["count_until"] else 0, "held": s["held"]},
            "riders": riders, "pending": pending, "joined": bool(me and me["joined"] and not me["left"])}


def new_member(uid, t):
    return {"id": uid, "name": user_name(uid), "joined": False, "declined": False, "left": False, "invited": t,
            "started": False, "status": "waiting", "last": 0.0, "eff": 0.0, "ceff": 0.0, "zone": 0, "diff": 1.0,
            "dist": 0.0, "eased": False}


def new_session(host, workout, t, event=None, not_before=0.0):
    sid = secrets.token_urlsafe(9)
    s = {"id": sid, "host": host, "workout": workout, "event": event, "not_before": not_before, "created": t,
         "pos": 0.0, "at": t, "running": False, "count_until": 0.0, "ran": False, "done": False, "held": [],
         "members": {}}
    _sess[sid] = s
    return s


def sess_cleanup(t):
    for sid in [k for k, s in _sess.items() if t - max([s["created"]] + [m["last"] for m in s["members"].values()]) > 3 * 3600]:
        del _sess[sid]
        _saved.pop(sid, None)
        q("DELETE FROM live WHERE id = ?", sid)


def event_sessions(uid, t):
    """Planned rides of yours starting within 15 minutes (or running): make their session if needed."""
    out = []
    for e in q("""SELECT e.* FROM events e WHERE e.start - ? <= ? AND e.start > ? - 6 * 3600 AND
                 (e.host = ? OR EXISTS (SELECT 1 FROM event_riders r WHERE r.event_id = e.id AND r.user_id = ?))""",
               LOBBY_S, int(t), int(t), uid, uid):
        s = next((x for x in _sess.values() if x["event"] == e["id"]), None)
        if s is None:
            w = q1("SELECT * FROM workouts WHERE id = ?", e["workout_id"])
            if not w:
                continue
            try:
                wk = clean_session_workout({"id": w["id"], "name": w["name"], "description": w["description"],
                                            "blocks": json.loads(w["blocks"])})
            except ValueError:
                continue
            if t > e["start"] + wk["total"]:
                continue
            s = new_session(e["host"], wk, t, event=e["id"], not_before=float(e["start"]))
            for r in [e["host"]] + [x["user_id"] for x in q("SELECT user_id FROM event_riders WHERE event_id = ?", e["id"])]:
                s["members"].setdefault(r, new_member(r, t))
        if not s["done"]:
            out.append(s)
    return out


def events_json(uid):
    out = []
    for e in q("""SELECT e.*, w.name AS wname, w.blocks AS wblocks FROM events e LEFT JOIN workouts w ON w.id = e.workout_id
                 WHERE e.start > ? - 6 * 3600 AND (e.host = ? OR EXISTS
                 (SELECT 1 FROM event_riders r WHERE r.event_id = e.id AND r.user_id = ?)) ORDER BY e.start""", now(), uid, uid):
        riders = [{"id": r["user_id"], "name": user_name(r["user_id"])}
                  for r in q("SELECT user_id FROM event_riders WHERE event_id = ?", e["id"])]
        try:
            total = sum(block_secs(b) for b in json.loads(e["wblocks"] or "[]"))
        except (ValueError, KeyError, TypeError):
            total = 0
        out.append({"id": e["id"], "workout": e["workout_id"], "name": e["wname"] or "(workout deleted)", "total": total,
                    "start": e["start"], "host": user_name(e["host"]), "mine": e["host"] == uid, "riders": riders})
    return out


# ---------- HTTP ----------

class Handler(SimpleHTTPRequestHandler):
    server_version = "wattforge"

    def __init__(self, *a, **kw):
        super().__init__(*a, directory=EDITOR, **kw)

    def log_message(self, fmt, *args):
        # The live ride together polls every few seconds: only its errors are worth a line.
        if not self.path.startswith("/api/") or (self.path.startswith("/api/together") and str(args[1:2]) in ("('200',)", "('204',)")):
            return
        log(f"{self.ip()} {fmt % args}")

    def ip(self):
        # Behind the reverse proxy every request comes from the proxy; it passes the real address
        # (Cloudflare: CF-Connecting-IP; others: the last X-Forwarded-For entry, which the proxy added).
        cf = self.headers.get("CF-Connecting-IP", "").strip()
        fwd = self.headers.get("X-Forwarded-For", "")
        return cf or (fwd.split(",")[-1].strip() if fwd else self.client_address[0])

    def https(self):
        return self.headers.get("X-Forwarded-Proto") == "https" or '"https"' in self.headers.get("CF-Visitor", "")

    def end_headers(self):
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("X-Frame-Options", "DENY")
        if not self.path.startswith("/api/"):
            self.send_header("Cache-Control", "no-cache")
        super().end_headers()

    def reply(self, code, obj=None, cookie=None):
        body = b"" if obj is None else json.dumps(obj).encode()
        self.send_response(code)
        if obj is not None:
            self.send_header("Content-Type", "application/json")
        if cookie is not None:
            secure = "; Secure" if self.https() else ""
            age = SESSION_DAYS * 86400 if cookie else 0
            self.send_header("Set-Cookie", f"{COOKIE}={cookie}; Path=/; HttpOnly; SameSite=Strict; Max-Age={age}{secure}")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def body(self, limit=MAX_BODY):
        n = int(self.headers.get("Content-Length") or 0)
        if n > limit:
            raise ValueError("too big")
        try:
            return json.loads(self.rfile.read(n) or b"null")
        except ValueError:
            raise ValueError("not JSON")

    def who(self):
        """(user row, key row) from the Bearer key (app) or the session cookie (website)."""
        auth = self.headers.get("Authorization", "")
        k = auth[7:] if auth.startswith("Bearer ") else None
        if k is None:
            for part in self.headers.get("Cookie", "").split(";"):
                name, _, val = part.strip().partition("=")
                if name == COOKIE:
                    k = val
        if not k:
            return None, None
        row = q1("SELECT * FROM keys WHERE hash = ?", key_hash(k))
        if not row:
            return None, None
        if row["kind"] == "web" and now() - row["used"] > SESSION_DAYS * 86400:
            q("DELETE FROM keys WHERE id = ?", row["id"])
            return None, None
        if now() - row["used"] > 300:
            q("UPDATE keys SET used = ? WHERE id = ?", now(), row["id"])
        return q1("SELECT * FROM users WHERE id = ?", row["user_id"]), row

    def route(self, method):
        path = urlsplit(self.path).path
        if not path.startswith("/api/"):
            if method != "GET":
                return self.reply(405, {"error": "method not allowed"})
            return super().do_GET()
        # The website's writes must be JSON from our own page (cookies are SameSite=Strict too).
        if method in ("POST", "PUT", "DELETE") and "Authorization" not in self.headers \
                and not self.headers.get("Content-Type", "").startswith("application/json"):
            return self.reply(415, {"error": "send JSON"})
        try:
            return self.api(method, path)
        except ValueError as e:
            return self.reply(400, {"error": str(e)})

    def api(self, method, path):
        ip = self.ip()
        if path == "/api/info" and method == "GET":
            return self.reply(200, {"app": "wattforge", "version": 2, "accounts": True})

        if path == "/api/login" and method == "POST":
            if too_many(ip):
                return self.reply(429, {"error": "too many tries, wait 10 minutes"})
            b = self.body() or {}
            u = q1("SELECT * FROM users WHERE name = ?", str(b.get("name", "")).strip())
            ok = check_pw(str(b.get("password", "")), u["pw"] if u else DUMMY_PW) and u is not None
            if not ok:
                failed(ip)
                return self.reply(401, {"error": "wrong name or password"})
            return self.reply(200, {"name": u["name"], "display": shown(u), "admin": bool(u["admin"])}, cookie=new_key(u["id"], "web"))

        if path == "/api/join" and method == "POST":
            if too_many(ip):
                return self.reply(429, {"error": "too many tries, wait 10 minutes"})
            b = self.body() or {}
            code, name, pw = str(b.get("code", "")), str(b.get("name", "")).strip(), b.get("password")
            if not NAME.match(name):
                return self.reply(400, {"error": "the name needs 2-32 letters, digits, '.', '_' or '-'"})
            check_password_rules(pw)

            def join(c):
                inv = c.execute("SELECT * FROM invites WHERE code = ? AND used_by IS NULL", (code,)).fetchone()
                if not inv:
                    return None
                if c.execute("SELECT 1 FROM users WHERE name = ?", (name,)).fetchone():
                    raise ValueError("that name is taken")
                first = c.execute("SELECT COUNT(*) FROM users").fetchone()[0] == 0
                uid = c.execute("INSERT INTO users (name, pw, admin, created) VALUES (?, ?, ?, ?)",
                                (name, hash_pw(pw), int(first), now())).lastrowid
                c.execute("UPDATE invites SET used_by = ? WHERE code = ?", (uid, code))
                if first:
                    c.execute("UPDATE workouts SET owner = ? WHERE owner IS NULL", (uid,))
                return uid, first

            r = tx(join)
            if not r:
                failed(ip)
                return self.reply(403, {"error": "this invite doesn't work (used already, or mistyped)"})
            log(f"new account {name}{' (admin)' if r[1] else ''}")
            return self.reply(200, {"name": name, "display": name, "admin": r[1]}, cookie=new_key(r[0], "web"))

        if path == "/api/pair/claim" and method == "POST":
            if too_many(ip):
                return self.reply(429, {"error": "too many tries, wait 10 minutes"})
            b = self.body() or {}
            code = re.sub(r"\D", "", str(b.get("code", "")))
            device = str(b.get("device", "WattForge")).strip()[:60] or "WattForge"

            def claim(c):
                r = c.execute("SELECT * FROM pair_codes WHERE code = ? AND expires > ?", (code, now())).fetchone()
                if r:
                    c.execute("DELETE FROM pair_codes WHERE code = ?", (code,))
                return r

            r = tx(claim)
            if not r:
                failed(ip)
                return self.reply(403, {"error": "that code doesn't work (mistyped, used, or older than 10 minutes)"})
            u = q1("SELECT * FROM users WHERE id = ?", r["user_id"])
            log(f"paired {device!r} with {u['name']}")
            return self.reply(200, {"key": new_key(u["id"], "device", device), "name": shown(u)})

        user, key = self.who()
        if not user:
            return self.reply(401, {"error": "sign in first"})
        uid = user["id"]

        if path == "/api/logout" and method == "POST":
            q("DELETE FROM keys WHERE id = ?", key["id"])
            return self.reply(204, cookie="")
        if path == "/api/me" and method == "GET":
            return self.reply(200, {"name": user["name"], "display": shown(user), "admin": bool(user["admin"]),
                                    "device": key["kind"] == "device"})
        if path == "/api/me" and method == "POST":
            d = clean_display((self.body() or {}).get("display"))
            q("UPDATE users SET display = ? WHERE id = ?", d, uid)
            return self.reply(200, {"name": user["name"], "display": d or user["name"], "admin": bool(user["admin"])})
        if path == "/api/password" and method == "POST":
            b = self.body() or {}
            if not check_pw(str(b.get("old", "")), user["pw"]):
                failed(ip)
                return self.reply(403, {"error": "the current password is wrong"})
            check_password_rules(b.get("new"))
            q("UPDATE users SET pw = ? WHERE id = ?", hash_pw(b["new"]), uid)
            q("DELETE FROM keys WHERE user_id = ? AND kind = 'web' AND id != ?", uid, key["id"])
            return self.reply(204)

        # -- workouts
        if path == "/api/workouts":
            if method == "GET":
                return self.reply(200, visible(uid))
            if method == "POST":
                w = clean(self.body())
                wid = new_id(w["name"])
                q("INSERT INTO workouts (id, owner, name, description, blocks, public, updated) VALUES (?, ?, ?, ?, ?, ?, ?)",
                  wid, uid, w["name"], w["description"], json.dumps(w["blocks"]), int(w["public"]), now())
                return self.reply(200, one(uid, wid))
        m = re.fullmatch(r"/api/workouts/([^/]+)(/copy)?", path)
        if m:
            wid = unquote(m.group(1))
            if not ID.match(wid):
                return self.reply(400, {"error": "bad id"})
            row = q1("SELECT * FROM workouts WHERE id = ? AND deleted IS NULL", wid)
            if m.group(2):
                if method != "POST":
                    return self.reply(405, {"error": "method not allowed"})
                src = one(uid, wid)
                if not src:
                    return self.reply(404, {"error": "no such workout"})
                name = (src["name"] + " (copy)")[:60] if src["mine"] else src["name"]
                nid = new_id(name)
                q("INSERT INTO workouts (id, owner, name, description, blocks, public, updated) VALUES (?, ?, ?, ?, ?, 0, ?)",
                  nid, uid, name, src["description"], json.dumps(src["blocks"]), now())
                return self.reply(200, one(uid, nid))
            if not row or row["owner"] != uid:
                return self.reply(404 if not row or not row["public"] else 403,
                                  {"error": "no such workout" if not row else "only its author can change it"})
            if method == "PUT":
                w = clean(self.body())
                q("UPDATE workouts SET name = ?, description = ?, blocks = ?, public = ?, updated = ? WHERE id = ?",
                  w["name"], w["description"], json.dumps(w["blocks"]), int(w["public"]), now(), wid)
                return self.reply(200, one(uid, wid))
            if method == "DELETE":
                q("UPDATE workouts SET deleted = ? WHERE id = ?", now(), wid)
                q("DELETE FROM favs WHERE workout_id = ?", wid)
                return self.reply(204)
            return self.reply(405, {"error": "method not allowed"})
        m = re.fullmatch(r"/api/favs/([^/]+)", path)
        if m:
            wid = unquote(m.group(1))
            if method == "PUT":
                if not one(uid, wid):
                    return self.reply(404, {"error": "no such workout"})
                q("INSERT OR IGNORE INTO favs (user_id, workout_id) VALUES (?, ?)", uid, wid)
                return self.reply(204)
            if method == "DELETE":
                q("DELETE FROM favs WHERE user_id = ? AND workout_id = ?", uid, wid)
                return self.reply(204)

        # -- training plan (a workout per day; the app offers today's first)
        if path == "/api/plan" and method == "GET":
            qs = dict(x.split("=", 1) for x in urlsplit(self.path).query.split("&") if "=" in x)
            start = qs.get("from") or time.strftime("%Y-%m-%d")
            if not DAY.fullmatch(start):
                raise ValueError("from: YYYY-MM-DD")
            days = max(1, min(366, int(qs.get("days", "31")) if qs.get("days", "31").isdigit() else 31))
            end = time.strftime("%Y-%m-%d", time.gmtime(time.mktime(time.strptime(start, "%Y-%m-%d")) + days * 86400 + 43200))
            out = []
            for r_ in q("SELECT * FROM plan WHERE user_id = ? AND day >= ? AND day < ? ORDER BY day, id", uid, start, end):
                w = one(uid, r_["workout_id"])
                if w:
                    out.append({"id": r_["id"], "day": r_["day"], "workout": w["id"], "name": w["name"]})
            return self.reply(200, out)
        if path == "/api/plan" and method == "POST":
            b = self.body() or {}
            day, wid = str(b.get("day", "")), str(b.get("workout", ""))
            if not DAY.fullmatch(day):
                raise ValueError("day: YYYY-MM-DD")
            if not one(uid, wid):
                return self.reply(404, {"error": "no such workout"})
            if (q1("SELECT COUNT(*) AS n FROM plan WHERE user_id = ?", uid)["n"] or 0) >= 2000:
                raise ValueError("the plan is full")
            q("INSERT INTO plan (user_id, day, workout_id) VALUES (?, ?, ?)", uid, day, wid)
            return self.reply(200, {"id": q1("SELECT MAX(id) AS id FROM plan WHERE user_id = ?", uid)["id"]})
        m = re.fullmatch(r"/api/plan/(\d+)", path)
        if m and method == "DELETE":
            q("DELETE FROM plan WHERE id = ? AND user_id = ?", int(m.group(1)), uid)
            return self.reply(204)

        # -- pairing and devices
        if path == "/api/pair" and method == "POST":
            if key["kind"] != "web":
                return self.reply(403, {"error": "pair from the website"})
            q("DELETE FROM pair_codes WHERE expires < ? OR user_id = ?", now(), uid)
            for _ in range(20):
                code = f"{secrets.randbelow(10**6):06d}"
                if not q1("SELECT 1 FROM pair_codes WHERE code = ?", code):
                    break
            q("INSERT INTO pair_codes (code, user_id, expires) VALUES (?, ?, ?)", code, uid, now() + PAIR_SECS)
            return self.reply(200, {"code": code, "expires": PAIR_SECS})
        if path == "/api/devices" and method == "GET":
            return self.reply(200, [{"id": r["id"], "label": r["label"], "created": iso(r["created"]), "used": iso(r["used"])}
                                    for r in q("SELECT * FROM keys WHERE user_id = ? AND kind = 'device' ORDER BY created", uid)])
        m = re.fullmatch(r"/api/devices/(\d+)", path)
        if m and method == "DELETE":
            q("DELETE FROM keys WHERE id = ? AND user_id = ? AND kind = 'device'", int(m.group(1)), uid)
            return self.reply(204)

        # -- rides
        m = re.fullmatch(r"/api/rides/([A-Za-z0-9_-]{1,80})\.json", path)
        if m and method == "GET":
            r = q("SELECT * FROM rides WHERE user_id = ? AND id = ?", uid, m.group(1))
            if not r:
                return self.reply(404, {"error": "no such ride"})
            return self.reply(200, dict(json.loads(r[0]["meta"]), id=r[0]["id"], uploaded=iso(r[0]["uploaded"])))
        if path == "/api/rides" and method == "GET":
            return self.reply(200, [dict(json.loads(r["meta"]), id=r["id"], uploaded=iso(r["uploaded"]))
                                    for r in q("SELECT * FROM rides WHERE user_id = ? ORDER BY id DESC", uid)])
        m = re.fullmatch(r"/api/rides/([A-Za-z0-9_-]{1,80})(\.fit)?", path)
        if m:
            rid = m.group(1)
            fit = os.path.join(DATA, "rides", str(uid), rid + ".fit")
            if m.group(2):
                if method != "GET" or not os.path.exists(fit):
                    return self.reply(404, {"error": "no such ride"})
                with open(fit, "rb") as fh:
                    data = fh.read()
                self.send_response(200)
                self.send_header("Content-Type", "application/vnd.ant.fit")
                self.send_header("Content-Disposition", f'attachment; filename="wattforge-{rid}.fit"')
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)
                return
            if method == "PUT":
                b = self.body(MAX_RIDE)
                if not isinstance(b, dict) or not isinstance(b.get("ride"), dict):
                    raise ValueError("needs ride")
                meta = clean_ride(b["ride"])
                if b.get("fit"):
                    data = base64.b64decode(b["fit"], validate=True)
                    if data[8:12] != b".FIT":
                        raise ValueError("not a FIT file")
                    os.makedirs(os.path.dirname(fit), exist_ok=True)
                    with open(fit + ".tmp", "wb") as fh:
                        fh.write(data)
                    os.replace(fit + ".tmp", fit)
                q("INSERT OR REPLACE INTO rides (user_id, id, meta, uploaded) VALUES (?, ?, ?, ?)", uid, rid, json.dumps(meta), now())
                return self.reply(204)
            if method == "DELETE":
                q("DELETE FROM rides WHERE user_id = ? AND id = ?", uid, rid)
                if os.path.exists(fit):
                    os.remove(fit)
                return self.reply(204)

        # -- riding together: buddies
        if path == "/api/buddies" and method == "GET":
            return self.reply(200, buddies_json(uid))
        if path == "/api/buddies" and method == "POST":
            other = (self.body() or {}).get("user")
            if not isinstance(other, int) or other == uid or not q1("SELECT 1 FROM users WHERE id = ?", other):
                return self.reply(404, {"error": "no such rider"})
            if q1("SELECT 1 FROM buddies WHERE a = ? AND b = ?", other, uid):
                q("UPDATE buddies SET accepted = ? WHERE a = ? AND b = ?", now(), other, uid)
            else:
                q("INSERT OR IGNORE INTO buddies (a, b, created) VALUES (?, ?, ?)", uid, other, now())
            return self.reply(200, buddies_json(uid))
        m = re.fullmatch(r"/api/buddies/(\d+)(/accept)?", path)
        if m:
            other = int(m.group(1))
            if m.group(2) and method == "POST":
                q("UPDATE buddies SET accepted = ? WHERE a = ? AND b = ? AND accepted IS NULL", now(), other, uid)
                return self.reply(200, buddies_json(uid))
            if not m.group(2) and method == "DELETE":
                q("DELETE FROM buddies WHERE (a = ? AND b = ?) OR (a = ? AND b = ?)", uid, other, other, uid)
                return self.reply(200, buddies_json(uid))

        # -- riding together: planned rides
        if path == "/api/events" and method == "GET":
            return self.reply(200, events_json(uid))
        if path == "/api/events" and method == "POST":
            b = self.body() or {}
            wid, start, invite = str(b.get("workout", "")), b.get("start"), b.get("invite") or []
            if not one(uid, wid):
                return self.reply(404, {"error": "no such workout"})
            if not isinstance(start, int) or isinstance(start, bool) or not now() - 60 < start < now() + 366 * 86400:
                raise ValueError("pick a time in the future")
            pals = buddy_ids(uid)
            if not isinstance(invite, list) or not invite or not all(isinstance(x, int) and x in pals for x in invite):
                raise ValueError("ask at least one riding buddy")
            if (q1("SELECT COUNT(*) AS n FROM events WHERE host = ? AND start > ?", uid, now())["n"] or 0) >= 100:
                raise ValueError("too many planned rides")

            def add(c):
                eid = c.execute("INSERT INTO events (host, workout_id, start, created) VALUES (?, ?, ?, ?)",
                                (uid, wid, start, now())).lastrowid
                for x in set(invite):
                    c.execute("INSERT INTO event_riders (event_id, user_id) VALUES (?, ?)", (eid, x))
                return eid
            tx(add)
            return self.reply(200, events_json(uid))
        m = re.fullmatch(r"/api/events/(\d+)", path)
        if m and method == "DELETE":
            eid = int(m.group(1))
            if q1("SELECT 1 FROM events WHERE id = ? AND host = ?", eid, uid):
                q("DELETE FROM events WHERE id = ?", eid)
                q("DELETE FROM event_riders WHERE event_id = ?", eid)
            else:  # an invited rider takes themselves off
                q("DELETE FROM event_riders WHERE event_id = ? AND user_id = ?", eid, uid)
            return self.reply(200, events_json(uid))

        # -- riding together: the live ride
        if path == "/api/together" and method == "GET":
            t = time.time()
            with _sess_lock:
                sess_cleanup(t)
                events = event_sessions(uid, t)
                invites, current = [], None
                for s in list(_sess.values()):
                    m_ = s["members"].get(uid)
                    if not m_ or s["done"]:
                        continue
                    sess_tick(s, t)
                    if m_["joined"] and not m_["left"]:
                        current = s
                    elif not s["event"] and not m_["joined"] and not m_["declined"] and t - m_["invited"] < INVITE_S:
                        invites.append(s)
                for s in events:
                    sess_save(s, t)
                if current:
                    sess_save(current, t)
                lite = lambda s: {"id": s["id"], "host": user_name(s["host"]), "name": s["workout"]["name"], "workoutId": s["workout"]["id"],
                                  "total": s["workout"]["total"], "startsAt": s["not_before"] or None,
                                  "riders": [m["name"] for m in s["members"].values() if m["joined"] and not m["left"] and m["id"] != uid]}
                return self.reply(200, {"invites": [lite(s) for s in invites],
                                        "events": [lite(s) for s in events if s is not current],
                                        "session": sess_view(current, uid, t) if current else None})
        if path == "/api/together" and method == "POST":
            b = self.body() or {}
            w = clean_session_workout(b.get("workout") or {})
            invite = b.get("invite") or []
            pals = buddy_ids(uid)
            if not isinstance(invite, list) or not invite or not all(isinstance(x, int) and x in pals for x in invite):
                raise ValueError("pick a riding buddy")
            t = time.time()
            with _sess_lock:
                for o in _sess.values():  # one ride together at a time
                    m_ = o["members"].get(uid)
                    if m_ and m_["joined"] and not m_["left"]:
                        m_["left"] = True
                        sess_save(o, t)
                s = new_session(uid, w, t)
                s["members"][uid] = dict(new_member(uid, t), joined=True, last=t)
                for x in set(invite):
                    s["members"][x] = new_member(x, t)
                sess_tick(s, t)
                sess_save(s, t)
                return self.reply(200, sess_view(s, uid, t))
        m = re.fullmatch(r"/api/together/([A-Za-z0-9_-]{6,20})/(join|decline|leave|go|state)", path)
        if m and method == "POST":
            b = self.body() or {}
            t = time.time()
            with _sess_lock:
                s = _sess.get(m.group(1))
                m_ = s and s["members"].get(uid)
                if not m_:
                    return self.reply(404, {"error": "that ride together is over"})
                act = m.group(2)
                if act == "join":
                    for o in _sess.values():
                        om = o["members"].get(uid)
                        if o is not s and om and om["joined"] and not om["left"]:
                            om["left"] = True
                            sess_save(o, t)
                    m_.update(joined=True, left=False, declined=False, last=t, status="waiting",
                              diff=_f(b.get("diff"), 0.5, 1.5, 1.0))
                elif act == "decline":
                    m_["declined"] = True
                elif act == "leave":
                    m_["left"] = True
                elif act == "go":
                    if s["host"] != uid:
                        return self.reply(403, {"error": "only the one who asked can start"})
                    for o in s["members"].values():
                        if not o["joined"]:
                            o["declined"] = True
                elif act == "state":
                    if not m_["joined"] or m_["left"]:
                        return self.reply(409, {"error": "you're not in this ride"})
                    st = b.get("status")
                    m_.update(status=st if st in STATUSES else "paused", last=t,
                              eff=_f(b.get("eff"), 0, 5), ceff=_f(b.get("ceff"), 0, 5), zone=int(_f(b.get("zone"), 0, 5)),
                              diff=_f(b.get("diff"), 0.5, 1.5, m_["diff"]), dist=_f(b.get("dist"), 0, 1e6), eased=b.get("eased") is True)
                    if st == "riding":
                        m_["started"] = True
                sess_tick(s, t)
                sess_save(s, t)
                return self.reply(200, sess_view(s, uid, t))

        # -- invites (admin)
        if path == "/api/invites" and user["admin"]:
            if method == "GET":
                return self.reply(200, [{"code": r["code"], "created": iso(r["created"]), "usedBy": r["used_name"]}
                                        for r in q("SELECT i.*, COALESCE(NULLIF(u.display, ''), u.name) AS used_name FROM invites i LEFT JOIN users u ON u.id = i.used_by ORDER BY i.created DESC")])
            if method == "POST":
                return self.reply(200, {"code": make_invite(uid)})
        return self.reply(404, {"error": "unknown"})

    def do_GET(self):
        self.route("GET")

    def do_PUT(self):
        self.route("PUT")

    def do_DELETE(self):
        self.route("DELETE")

    def do_POST(self):
        self.route("POST")


def make_invite(by=None):
    code = secrets.token_urlsafe(12)
    q("INSERT INTO invites (code, by_user, created) VALUES (?, ?, ?)", code, by, now())
    return code


def main():
    db()
    import_old_workouts()
    if len(sys.argv) > 1 and sys.argv[1] == "invite":
        code = make_invite()
        print(f"{PUBLIC_URL or 'https://<your server>'}/#join={code}")
        if not q1("SELECT 1 FROM users"):
            print("(nobody has joined yet: whoever uses this first becomes the admin)")
        return
    if os.environ.get("WF_TOKEN"):
        log("WF_TOKEN is no longer used: people sign in with their own account (`wfserver.py invite`)")
    if not q1("SELECT 1 FROM users"):
        log("no accounts yet: run `python3 wfserver.py invite` (in Docker: docker compose exec wattforge "
            "python3 /app/server/wfserver.py invite) and open the link")
    n = sess_load(time.time())
    if n:
        log(f"picked up {n} ride(s) together from before the restart")
    srv = ThreadingHTTPServer(("0.0.0.0", PORT), Handler)
    log(f"serving the website from {os.path.abspath(EDITOR)} and data in {os.path.abspath(DATA)} on :{PORT}")
    srv.serve_forever()


if __name__ == "__main__":
    main()
