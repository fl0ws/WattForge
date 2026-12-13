"""Tests for wfserver.py: python3 server/test_wfserver.py  (runs a server on a free port in a temp dir)."""
import base64
import http.client
import json
import os
import sys
import tempfile
import threading
import unittest

TMP = tempfile.mkdtemp(prefix="wfserver-test-")
os.environ["WF_DATA"] = TMP
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wfserver  # noqa: E402

# A version-1 workout file, to check it goes to the first account.
os.makedirs(os.path.join(TMP, "workouts"))
with open(os.path.join(TMP, "workouts", "old-one.json"), "w") as f:
    json.dump({"id": "old-one", "name": "Old one", "blocks": [{"type": "steady", "dur": 60, "level": 0.5}]}, f)

STEADY = [{"type": "steady", "dur": 300, "level": 0.8}]


class Client:
    def __init__(self, port):
        self.port, self.cookie, self.key = port, None, None

    def __call__(self, method, path, body=None, headers=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port)
        h = {"Content-Type": "application/json"} if body is not None or method != "GET" else {}
        if self.cookie:
            h["Cookie"] = self.cookie
        if self.key:
            h["Authorization"] = f"Bearer {self.key}"
        h.update(headers or {})
        c.request(method, path, None if body is None else json.dumps(body), h)
        r = c.getresponse()
        data = r.read()
        sc = r.getheader("Set-Cookie")
        if sc:
            self.cookie = sc.split(";")[0]
        try:
            data = json.loads(data) if data and r.getheader("Content-Type") == "application/json" else data
        except ValueError:
            pass
        return r.status, data


class ServerTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        wfserver.db()
        wfserver.import_old_workouts()
        cls.srv = wfserver.ThreadingHTTPServer(("127.0.0.1", 0), wfserver.Handler)
        threading.Thread(target=cls.srv.serve_forever, daemon=True).start()
        cls.port = cls.srv.server_address[1]

    def client(self):
        return Client(self.port)

    def join(self, name):
        c = self.client()
        code = wfserver.make_invite()
        st, me = c("POST", "/api/join", {"code": code, "name": name, "password": "longenough"})
        self.assertEqual(st, 200, me)
        return c, me

    def test_plan(self):
        c, _ = self.join("planner")
        w = c("POST", "/api/workouts", {"name": "Plan me", "blocks": [{"type": "steady", "dur": 60, "level": 0.6}]})[1]
        st, r = c("POST", "/api/plan", {"day": "2026-12-10", "workout": w["id"]})
        self.assertEqual(st, 200)
        self.assertEqual(c("POST", "/api/plan", {"day": "tomorrow", "workout": w["id"]})[0], 400)
        self.assertEqual(c("POST", "/api/plan", {"day": "2026-12-10", "workout": "nope"})[0], 404)
        st, plan = c("GET", "/api/plan?from=2026-12-09&days=7")
        self.assertEqual([(p["day"], p["name"]) for p in plan], [("2026-12-10", "Plan me")])
        self.assertEqual(c("GET", "/api/plan?from=2026-12-11&days=7")[1], [])
        self.assertEqual(c("DELETE", f"/api/plan/{r['id']}")[0], 204)
        self.assertEqual(c("GET", "/api/plan?from=2026-12-09&days=7")[1], [])

    def test_names_display(self):  # after test_flow (its first account must be the admin)
        c, me = self.join("dn_login")
        self.assertEqual(me["display"], "dn_login")  # the sign-in name until one is set
        st, me = c("POST", "/api/me", {"display": "  Dina   N. "})
        self.assertEqual((st, me["display"], me["name"]), (200, "Dina N.", "dn_login"))
        self.assertEqual(c("GET", "/api/me")[1]["display"], "Dina N.")
        self.assertEqual(c("POST", "/api/me", {"display": "x" * 41})[0], 400)
        # others see the display name on shared workouts, never the sign-in name
        c("POST", "/api/workouts", {"name": "Dina's", "public": True, "blocks": STEADY})
        o, _ = self.join("dn_other")
        w = [w for w in o("GET", "/api/workouts")[1] if w["name"] == "Dina's"][0]
        self.assertEqual(w["owner"], "Dina N.")
        # the app gets the display name when it pairs
        code = c("POST", "/api/pair")[1]["code"]
        self.assertEqual(self.client()("POST", "/api/pair/claim", {"code": code, "device": "t"})[1]["name"], "Dina N.")
        # empty = back to the sign-in name
        self.assertEqual(c("POST", "/api/me", {"display": ""})[1]["display"], "dn_login")

    def test_together(self):  # after test_flow (its first account must be the admin)
        a, _ = self.join("tg_a")
        b, _ = self.join("tg_b")
        c, _ = self.join("tg_c")
        a("POST", "/api/me", {"display": "Thomas"})
        ida = [r for r in b("GET", "/api/buddies")[1]["riders"] if r["name"] == "Thomas"][0]["id"]
        idb = [r for r in a("GET", "/api/buddies")[1]["riders"] if r["name"] == "tg_b"][0]["id"]
        idc = [r for r in a("GET", "/api/buddies")[1]["riders"] if r["name"] == "tg_c"][0]["id"]
        # buddies: ask + accept; only buddies can be invited
        self.assertEqual(a("POST", "/api/buddies", {"user": idb})[1]["outgoing"][0]["name"], "tg_b")
        self.assertEqual(b("GET", "/api/buddies")[1]["incoming"][0]["name"], "Thomas")
        self.assertEqual(b("POST", f"/api/buddies/{ida}/accept")[1]["buddies"][0]["name"], "Thomas")
        w = {"id": "steady5", "name": "Steady", "blocks": STEADY}
        self.assertEqual(a("POST", "/api/together", {"workout": w, "invite": [idc]})[0], 400)

        T = [1000.0]
        real = wfserver.time.time
        wfserver.time.time = lambda: T[0]
        try:
            st, s = a("POST", "/api/together", {"workout": w, "invite": [idb]})
            self.assertEqual((st, s["pending"], s["workout"]["total"]), (200, ["tg_b"], 300))
            sid = s["id"]
            inv = b("GET", "/api/together")[1]["invites"]
            self.assertEqual((inv[0]["id"], inv[0]["host"]), (sid, "Thomas"))
            self.assertEqual(c("POST", f"/api/together/{sid}/state", {"status": "riding"})[0], 404)
            # Thomas pedals alone: the clock waits for the invite
            st_ = lambda cl, status, **kw: cl("POST", f"/api/together/{sid}/state", dict(status=status, **kw))[1]
            self.assertFalse(st_(a, "riding")["clock"]["count"])
            b("POST", f"/api/together/{sid}/join", {"diff": 0.9})
            T[0] += 1
            self.assertEqual(st_(a, "riding")["clock"]["held"], ["tg_b"])  # joined, not pedalling yet
            s = st_(b, "riding", eff=0.7, zone=2, dist=5)
            self.assertEqual(s["clock"]["count"], 3)  # everyone pedals: 3-2-1
            T[0] += 3.5
            s = st_(a, "riding", eff=0.8)
            self.assertTrue(s["clock"]["running"])
            self.assertAlmostEqual(s["clock"]["pos"], 0.5, places=2)
            line = [r for r in s["riders"] if r["name"] == "tg_b"][0]
            self.assertEqual((line["diff"], line["zone"], line["status"]), (0.9, 2, "riding"))
            # b pauses: the clock stops for everyone
            T[0] += 10
            st_(b, "riding")
            s = st_(b, "paused")
            self.assertFalse(s["clock"]["running"])
            self.assertEqual(s["clock"]["held"], ["tg_b"])
            T[0] += 30
            st_(a, "riding")
            self.assertAlmostEqual(st_(b, "paused")["clock"]["pos"], 10.5, places=2)
            s = st_(b, "riding")  # back: 3-2-1, then on
            self.assertEqual((s["clock"]["running"], s["clock"]["count"]), (False, 3))
            T[0] += 4
            st_(b, "riding")
            s = st_(a, "riding")
            self.assertTrue(s["clock"]["running"])
            self.assertAlmostEqual(s["clock"]["pos"], 11.5, places=2)
            # a rider who goes silent stops the clock, and after 2 minutes is left behind
            T[0] += 20
            self.assertFalse(st_(a, "riding")["clock"]["running"])
            T[0] += 120
            st_(a, "riding")
            T[0] += 3.5
            self.assertTrue(st_(a, "riding")["clock"]["running"])
            b("POST", f"/api/together/{sid}/leave")
            self.assertIsNone(b("GET", "/api/together")[1]["session"])
            self.assertEqual(a("GET", "/api/together")[1]["session"]["id"], sid)

            # planned ride: shows from 15 min before, starts at its time for whoever joined
            wid = a("POST", "/api/workouts", {"name": "Planned", "blocks": STEADY})[1]["id"]
            start = int(T[0]) + 3600
            self.assertEqual(a("POST", "/api/events", {"workout": wid, "start": start, "invite": [idc]})[0], 400)
            ev = a("POST", "/api/events", {"workout": wid, "start": start, "invite": [idb]})[1]
            self.assertEqual((ev[0]["name"], ev[0]["riders"][0]["name"]), ("Planned", "tg_b"))
            self.assertEqual(b("GET", "/api/events")[1][0]["host"], "Thomas")
            self.assertEqual(b("GET", "/api/together")[1]["events"], [])  # too early
            T[0] = start - 600
            evs = b("GET", "/api/together")[1]["events"]
            self.assertEqual(evs[0]["name"], "Planned")
            esid = evs[0]["id"]
            b("POST", f"/api/together/{esid}/join", {})
            self.assertEqual(b("GET", "/api/together")[1]["session"]["id"], esid)
            self.assertFalse(b("POST", f"/api/together/{esid}/state", {"status": "riding"})[1]["clock"]["count"])  # not yet
            T[0] = start
            self.assertEqual(b("POST", f"/api/together/{esid}/state", {"status": "riding"})[1]["clock"]["count"], 3)
            # the host drops in late, at the current point, without stopping b
            T[0] = start + 60
            b("POST", f"/api/together/{esid}/state", {"status": "riding"})
            a("POST", f"/api/together/{esid}/join", {})
            s = a("POST", f"/api/together/{esid}/state", {"status": "waiting"})[1]
            self.assertTrue(s["clock"]["running"])
            self.assertAlmostEqual(s["clock"]["pos"], 57, places=1)
            self.assertEqual(a("DELETE", f"/api/events/{ev[0]['id']}")[1], [])
        finally:
            wfserver.time.time = real

    def test_together_restart(self):  # a restart/deploy mid-ride: the ride goes on
        a, _ = self.join("tr_a")
        b, _ = self.join("tr_b")
        idb = [r for r in a("GET", "/api/buddies")[1]["riders"] if r["name"] == "tr_b"][0]["id"]
        ida = [r for r in b("GET", "/api/buddies")[1]["riders"] if r["name"] == "tr_a"][0]["id"]
        a("POST", "/api/buddies", {"user": idb})
        b("POST", f"/api/buddies/{ida}/accept")
        T = [5000.0]
        real = wfserver.time.time
        wfserver.time.time = lambda: T[0]
        try:
            sid = a("POST", "/api/together", {"workout": {"id": "st", "name": "Steady", "blocks": STEADY}, "invite": [idb]})[1]["id"]
            b("POST", f"/api/together/{sid}/join", {"diff": 0.9})
            st_ = lambda cl, status, **kw: cl("POST", f"/api/together/{sid}/state", dict(status=status, **kw))[1]
            st_(a, "riding")
            st_(b, "riding", dist=40)
            T[0] += 3.5
            self.assertTrue(st_(a, "riding")["clock"]["running"])
            T[0] += 10
            st_(a, "riding")
            # the server goes away for 30 s (the riders keep pedalling at home) and comes back
            T[0] += 30
            with wfserver._sess_lock:
                wfserver._sess.clear()
                wfserver._saved.clear()
            self.assertGreaterEqual(wfserver.sess_load(T[0]), 1)
            self.assertIn(sid, wfserver._sess)
            s = a("GET", "/api/together")[1]["session"]
            self.assertEqual(s["id"], sid)
            self.assertTrue(s["clock"]["running"])  # nobody's app has posted yet: the grace period
            self.assertAlmostEqual(s["clock"]["pos"], 40.5, places=1)
            line = [r for r in s["riders"] if r["name"] == "tr_b"][0]
            self.assertEqual((line["diff"], line["status"]), (0.9, "riding"))
            T[0] += 2
            st_(a, "riding")
            self.assertTrue(st_(b, "riding")["clock"]["running"])
            # a rider whose app never comes back stops the clock once the grace period is over
            T[0] += 25
            self.assertFalse(st_(a, "riding")["clock"]["running"])
            # a pause made before the restart is still a pause after it
            st_(b, "paused")
            with wfserver._sess_lock:
                wfserver._sess.clear()
                wfserver._saved.clear()
            wfserver.sess_load(T[0])
            s = st_(a, "riding")["clock"]
            self.assertEqual((s["running"], s["held"]), (False, ["tr_b"]))
        finally:
            wfserver.time.time = real

    def test_block_extras(self):
        ok = {"type": "steady", "dur": 60, "level": 1.5, "cadence": 95, "free": True, "text": [{"at": 5, "msg": "Go!"}]}
        wfserver.check_block(ok)
        for bad in ({"cadence": 5}, {"free": "yes"}, {"text": [{"at": -1, "msg": "x"}]}, {"text": [{"at": 1, "msg": ""}]}, {"text": "hi"}):
            with self.assertRaises(ValueError):
                wfserver.check_block({**ok, **bad})

    def test_flow(self):
        anon = self.client()
        self.assertEqual(anon("GET", "/api/info")[1]["version"], 2)
        self.assertEqual(anon("GET", "/api/workouts")[0], 401)
        self.assertEqual(anon("POST", "/api/join", {"code": "nope", "name": "x1", "password": "longenough"})[0], 403)

        a, me = self.join("anna")
        self.assertTrue(me["admin"])  # the first account
        names = [w["name"] for w in a("GET", "/api/workouts")[1]]
        self.assertIn("Old one", names)  # version-1 workouts went to the first account
        b, me = self.join("Bo")
        self.assertFalse(me["admin"])
        self.assertEqual(self.client()("POST", "/api/join", {"code": wfserver.make_invite(), "name": "ANNA", "password": "longenough"})[0], 400)

        # workouts: private by default, public ones visible and starrable, only the author changes them
        st, w = a("POST", "/api/workouts", {"name": "Sweet spot", "blocks": STEADY})
        self.assertEqual(st, 200)
        self.assertTrue(w["mine"] and not w["public"])
        self.assertNotIn(w["id"], [x["id"] for x in b("GET", "/api/workouts")[1]])
        self.assertEqual(b("PUT", f"/api/favs/{w['id']}")[0], 404)
        w["public"] = True
        self.assertTrue(a("PUT", f"/api/workouts/{w['id']}", w)[1]["public"])
        seen = {x["id"]: x for x in b("GET", "/api/workouts")[1]}
        self.assertEqual(seen[w["id"]]["owner"], "anna")
        self.assertFalse(seen[w["id"]]["mine"])
        self.assertEqual(b("PUT", f"/api/workouts/{w['id']}", w)[0], 403)
        self.assertEqual(b("DELETE", f"/api/workouts/{w['id']}")[0], 403)
        self.assertEqual(b("PUT", f"/api/favs/{w['id']}")[0], 204)
        self.assertTrue({x["id"]: x for x in b("GET", "/api/workouts")[1]}[w["id"]]["fav"])
        st, cp = b("POST", f"/api/workouts/{w['id']}/copy")
        self.assertTrue(cp["mine"] and not cp["public"] and cp["id"] != w["id"])
        self.assertEqual(b("POST", "/api/workouts", {"name": "Bad", "blocks": [{"type": "steady", "dur": 0, "level": 1}]})[0], 400)

        # same name -> different ids
        st, w2 = b("POST", "/api/workouts", {"name": "Sweet spot", "blocks": STEADY})
        self.assertNotEqual(w2["id"], w["id"])

        # pairing: code from the website, the app claims it once
        st, p = b("POST", "/api/pair", {})
        self.assertEqual(len(p["code"]), 6)
        app = self.client()
        st, got = app("POST", "/api/pair/claim", {"code": p["code"][:3] + " " + p["code"][3:], "device": "Pi kiosk"})
        self.assertEqual((st, got["name"]), (200, "Bo"))
        self.assertEqual(app("POST", "/api/pair/claim", {"code": p["code"]})[0], 403)  # used
        app.key = got["key"]
        self.assertEqual(app("GET", "/api/me")[1]["name"], "Bo")
        self.assertEqual(app("POST", "/api/pair", {})[0], 403)  # devices can't make pairing codes
        dev = b("GET", "/api/devices")[1]
        self.assertEqual(dev[0]["label"], "Pi kiosk")

        # rides
        fit = base64.b64encode(b"\x0e\x10\x00\x00\x00\x00\x00\x00.FIT" + b"\x00" * 10).decode()
        self.assertEqual(app("PUT", "/api/rides/20261207-101500", {"ride": {"name": "Free ride", "kj": 300}, "fit": fit})[0], 204)
        self.assertEqual(app("PUT", "/api/rides/x", {"ride": {}, "fit": base64.b64encode(b"nope").decode()})[0], 400)
        rides = b("GET", "/api/rides")[1]
        self.assertEqual((rides[0]["id"], rides[0]["kj"]), ("20261207-101500", 300))
        full = {"name": "Over-unders", "start": "2026-12-07T10:15:00Z", "movingS": 3600, "kj": 700, "distanceKm": 31.2,
                "np": 210, "tss": 80.5, "best": [{"secs": 60, "watts": 300, "pb": True}, {"secs": "x"}], "hrZones": [60, 1200],
                "trace": [100, None, 250.4, "bad", -5], "hrTrace": [120, 300], "ftpWhy": "ramp", "evil": "<script>"}
        self.assertEqual(app("PUT", "/api/rides/20261208-090000", {"ride": full, "fit": fit})[0], 204)
        one = b("GET", "/api/rides/20261208-090000.json")[1]
        self.assertEqual(one["best"], [{"secs": 60, "watts": 300}])
        self.assertEqual(one["trace"], [100, None, 250, None, None])
        self.assertEqual(one["hrTrace"], [120, None])
        self.assertEqual((one["distanceKm"], one["test"], one["start"]), (31.2, True, "2026-12-07T10:15:00Z"))
        self.assertNotIn("evil", one)
        self.assertEqual(a("GET", "/api/rides/20261208-090000.json")[0], 404)
        self.assertEqual(b("DELETE", "/api/rides/20261208-090000")[0], 204)
        self.assertEqual(a("GET", "/api/rides")[1], [])  # someone else's
        st, data = b("GET", "/api/rides/20261207-101500.fit")
        self.assertEqual(data[8:12], b".FIT")
        self.assertEqual(a("GET", "/api/rides/20261207-101500.fit")[0], 404)

        # unpairing kills the key
        self.assertEqual(b("DELETE", f"/api/devices/{dev[0]['id']}")[0], 204)
        self.assertEqual(app("GET", "/api/me")[0], 401)

        # invites: admin only
        self.assertEqual(b("POST", "/api/invites", {})[0], 404)
        self.assertEqual(a("POST", "/api/invites", {})[0], 200)

        # login / logout / wrong password / password change
        c = self.client()
        self.assertEqual(c("POST", "/api/login", {"name": "bo", "password": "wrong"})[0], 401)
        self.assertEqual(c("POST", "/api/login", {"name": "bo", "password": "longenough"})[0], 200)
        self.assertEqual(c("POST", "/api/password", {"old": "longenough", "new": "short"})[0], 400)
        self.assertEqual(c("POST", "/api/password", {"old": "longenough", "new": "evenlonger1"})[0], 204)
        self.assertEqual(b("GET", "/api/me")[0], 401)  # other website sessions end
        self.assertEqual(c("POST", "/api/logout", {})[0], 204)
        self.assertEqual(c("GET", "/api/me")[0], 401)

        # a form post from another site (no JSON) is refused
        self.assertEqual(a("POST", "/api/workouts", None, {"Content-Type": "text/plain"})[0], 415)

        # deleting hides it and unstars it
        self.assertEqual(a("DELETE", f"/api/workouts/{w['id']}")[0], 204)
        self.assertEqual(a("GET", "/api/workouts")[1].__len__(), 1)


if __name__ == "__main__":
    unittest.main()
