#!/usr/bin/env python3
"""WattForge OS corner (bottom-left; WattForge owns the bottom-right): Home + quick controls.

- Home (shown while a streaming site or a WattForge connect page is in front): pauses the film and shows the home screen.
- Quick (sliders icon): a panel above the film with volume, brightness, the headset and power off.

A native Wayland layer-shell surface on the overlay layer: sway draws it above fullscreen video and
it never takes keyboard focus. Talks to wfos.py (http://127.0.0.1:8770).
Needs python3-gi, python3-gi-cairo and gir1.2-gtklayershell-0.1.
"""
import json
import math
import sys
import threading
import urllib.request

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("GtkLayerShell", "0.1")
from gi.repository import GLib, Gtk, GtkLayerShell  # noqa: E402

API = "http://127.0.0.1:8770"
MARGIN = 24      # same distance from the edges as WattForge's corner
SIZE = 72        # same size as WattForge's corner buttons
CLOSE_AFTER_S = 8

CSS_DARK = b"""
window { background: transparent; }
* { font-family: "IBM Plex Sans", sans-serif; }
.cbtn { min-width: 72px; min-height: 72px; padding: 0; border-radius: 6px; border: 1px solid rgba(255,255,255,0.16);
  background: rgba(11, 11, 12, 0.78); box-shadow: none; }
.cbtn.on { background: #ff8a1f; border-color: #ff8a1f; }
.panel { padding: 26px 28px 22px; border-radius: 8px; background: #141416; border: 1px solid rgba(255,255,255,0.16); }
.lbl { color: #9a9993; font-size: 15px; font-family: "IBM Plex Mono", monospace; letter-spacing: 2px; }
.val { color: #edece8; font-size: 22px; font-family: "IBM Plex Mono", monospace; }
.name { color: #edece8; font-size: 22px; font-weight: 600; }
.sub { color: #9a9993; font-size: 16px; }
.q { color: #edece8; font-size: 28px; font-weight: 600; }
.btn { min-height: 60px; padding: 0 24px; border-radius: 6px; border: 1px solid rgba(255,255,255,0.16); box-shadow: none;
  font-size: 19px; font-weight: 600; color: #edece8; background: transparent; }
.btn.primary { background: #ff8a1f; border-color: #ff8a1f; color: #140a00; }
.btn.off { color: #ff4f5e; }
.sep { background: rgba(255,255,255,0.09); min-height: 1px; }
scale trough { min-height: 6px; background: rgba(255,255,255,0.16); border: 0; border-radius: 0; }
scale highlight { background: #edece8; border: 0; border-radius: 0; }
scale slider { min-width: 40px; min-height: 40px; margin: -17px 0; border-radius: 4px; background: #edece8; border: 0; box-shadow: none; }
"""

CSS_LIGHT = b"""
window { background: transparent; }
* { font-family: "IBM Plex Sans", sans-serif; }
.cbtn { min-width: 72px; min-height: 72px; padding: 0; border-radius: 6px; border: 1px solid rgba(0,0,0,0.14);
  background: rgba(250, 250, 248, 0.85); box-shadow: none; }
.cbtn.on { background: #f07a12; border-color: #f07a12; }
.panel { padding: 26px 28px 22px; border-radius: 8px; background: #ffffff; border: 1px solid rgba(0,0,0,0.16); }
.lbl { color: #5d5c58; font-size: 15px; font-family: "IBM Plex Mono", monospace; letter-spacing: 2px; }
.val { color: #1c1c1e; font-size: 22px; font-family: "IBM Plex Mono", monospace; }
.name { color: #1c1c1e; font-size: 22px; font-weight: 600; }
.sub { color: #5d5c58; font-size: 16px; }
.q { color: #1c1c1e; font-size: 28px; font-weight: 600; }
.btn { min-height: 60px; padding: 0 24px; border-radius: 6px; border: 1px solid rgba(0,0,0,0.18); box-shadow: none;
  font-size: 19px; font-weight: 600; color: #1c1c1e; background: transparent; }
.btn.primary { background: #f07a12; border-color: #f07a12; color: #140a00; }
.btn.off { color: #df3447; }
.sep { background: rgba(0,0,0,0.09); min-height: 1px; }
scale trough { min-height: 6px; background: rgba(0,0,0,0.18); border: 0; border-radius: 0; }
scale highlight { background: #1c1c1e; border: 0; border-radius: 0; }
scale slider { min-width: 40px; min-height: 40px; margin: -17px 0; border-radius: 4px; background: #1c1c1e; border: 0; box-shadow: none; }
"""

THEME = {"theme": "light"}  # from wfos (Settings -> Screen & sound -> Look)


def log(msg):
    print(f"oscorner: {msg}", file=sys.stderr, flush=True)


def call(path, body=None, done=None):
    """HTTP to wfos on a worker thread; `done(result)` runs back on the GTK thread."""
    def work():
        try:
            data = None if body is None else json.dumps(body).encode()
            with urllib.request.urlopen(urllib.request.Request(API + path, data=data, method="GET" if data is None else "POST"), timeout=25) as r:
                res = json.loads(r.read())
        except Exception as e:  # noqa: BLE001 - wfos restarting etc.
            res = None
            if body is not None:
                log(f"{path}: {e}")
        if done:
            GLib.idle_add(lambda: done(res) and False)
    threading.Thread(target=work, daemon=True).start()


def icon(draw):
    area = Gtk.DrawingArea()
    area.set_size_request(SIZE, SIZE)

    def on_draw(_a, cr):
        if THEME["theme"] == "dark":
            cr.set_source_rgba(0.93, 0.93, 0.91, 1)
        else:
            cr.set_source_rgba(0.11, 0.11, 0.12, 1)
        cr.set_line_width(3.0)
        cr.set_line_cap(1)
        cr.set_line_join(1)
        draw(cr, SIZE / 2)
    area.connect("draw", on_draw)
    return area


def draw_home(cr, c):
    cr.move_to(c - 15, c + 1); cr.line_to(c, c - 13); cr.line_to(c + 15, c + 1); cr.stroke()
    cr.move_to(c - 11, c - 3); cr.line_to(c - 11, c + 14); cr.line_to(c + 11, c + 14); cr.line_to(c + 11, c - 3); cr.stroke()


def draw_sliders(cr, c):
    for y, k in ((c - 8, 6), (c + 8, -6)):
        cr.move_to(c - 15, y); cr.line_to(c + 15, y); cr.stroke()
        cr.arc(c + k, y, 4.5, 0, 2 * math.pi); cr.fill()


class Corner(Gtk.Window):
    def __init__(self):
        super().__init__()
        screen = self.get_screen()
        if screen.get_rgba_visual():
            self.set_visual(screen.get_rgba_visual())
        self.set_app_paintable(True)
        GtkLayerShell.init_for_window(self)
        GtkLayerShell.set_namespace(self, "wattforge-os-corner")
        GtkLayerShell.set_layer(self, GtkLayerShell.Layer.OVERLAY)
        GtkLayerShell.set_keyboard_mode(self, GtkLayerShell.KeyboardMode.NONE)
        for edge in (GtkLayerShell.Edge.BOTTOM, GtkLayerShell.Edge.LEFT):
            GtkLayerShell.set_anchor(self, edge, True)
            GtkLayerShell.set_margin(self, edge, MARGIN)
        GtkLayerShell.set_exclusive_zone(self, 0)
        self.css = Gtk.CssProvider()
        self.css.load_from_data(CSS_LIGHT)
        Gtk.StyleContext.add_provider_for_screen(screen, self.css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)

        outer = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        self.add(outer)

        # ---- the quick panel (above the buttons) ----
        self.panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
        self.panel.get_style_context().add_class("panel")
        self.panel.set_size_request(520, -1)
        self.gestures = []
        self.vol, self.volv = self.slider("VOLUME", 0, 100, "/api/volume")
        self.bri, self.briv = self.slider("BRIGHTNESS", 1, 100, "/api/brightness")
        self.panel.pack_start(self.sep(), False, False, 4)
        hs = Gtk.Box(spacing=14)
        hst = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.hsname = self.label("Speakers", "name")
        self.hssub = self.label("No headset connected", "sub")
        hst.pack_start(self.hsname, False, False, 0)
        hst.pack_start(self.hssub, False, False, 0)
        hs.pack_start(hst, True, True, 0)
        hsb = self.button("Headsets…", "btn", lambda: self.home(page="headset"))
        hs.pack_start(hsb, False, False, 0)
        self.panel.pack_start(hs, False, False, 0)
        self.panel.pack_start(self.sep(), False, False, 4)
        # WattForge stopped answering taps? Restart it (see wfos.restart_wattforge).
        self.wf = Gtk.Stack()
        wfrow = Gtk.Box(spacing=14)
        wft = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        wft.pack_start(self.label("WattForge", "name"), False, False, 0)
        wft.pack_start(self.label("Not reacting to taps? Restart it.", "sub"), False, False, 0)
        wfrow.pack_start(wft, True, True, 0)
        wfrow.pack_start(self.button("Restart", "btn", self.restart_wf), False, False, 0)
        self.wf.add_named(wfrow, "btn")
        self.wf.add_named(self.label("Restarting WattForge… back in a few seconds.", "sub"), "busy")
        self.wf.set_homogeneous(False)
        self.panel.pack_start(self.wf, False, False, 0)
        self.panel.pack_start(self.sep(), False, False, 4)
        # power, with its own confirm step
        self.pw = Gtk.Stack()
        self.pw.add_named(self.button("Turn off", "btn off", lambda: self.pw.set_visible_child_name("ask")), "btn")
        ask = Gtk.Box(spacing=10)
        ask.pack_start(self.label("Turn off?", "q"), True, True, 0)
        ask.pack_start(self.button("Cancel", "btn", lambda: self.pw.set_visible_child_name("btn")), False, False, 0)
        ask.pack_start(self.button("Turn off", "btn primary", self.power_off), False, False, 0)
        self.pw.add_named(ask, "ask")
        self.pw.add_named(self.label("Turning off… wait until the screen goes dark.", "sub"), "bye")
        self.pw.set_homogeneous(False)
        self.panel.pack_start(self.pw, False, False, 0)
        outer.pack_start(self.panel, False, False, 0)

        # ---- the buttons ----
        row = Gtk.Box(spacing=10)
        self.homebtn = Gtk.Button()
        self.homebtn.get_style_context().add_class("cbtn")
        self.homebtn.add(icon(draw_home))
        self.homebtn.connect("clicked", lambda _b: self.home())
        self.quickbtn = Gtk.Button()
        self.quickbtn.get_style_context().add_class("cbtn")
        self.quickbtn.add(icon(draw_sliders))
        self.quickbtn.connect("clicked", lambda _b: self.toggle())
        row.pack_start(self.homebtn, False, False, 0)
        row.pack_start(self.quickbtn, False, False, 0)
        outer.pack_end(row, False, False, 0)

        self.timer = None
        self.show_all()
        self.panel.hide()
        self.homebtn.hide()
        self.poll()
        GLib.timeout_add(1000, self.poll)

    # -- building blocks --
    def label(self, text, cls):
        lab = Gtk.Label(label=text, xalign=0)
        lab.get_style_context().add_class(cls)
        lab.set_line_wrap(True)
        return lab

    def button(self, text, cls, fn):
        b = Gtk.Button(label=text)
        for c in cls.split():
            b.get_style_context().add_class(c)
        b.connect("clicked", lambda _b: fn())
        return b

    def sep(self):
        s = Gtk.Box()
        s.get_style_context().add_class("sep")
        return s

    def slider(self, name, lo, hi, path):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        top = Gtk.Box()
        top.pack_start(self.label(name, "lbl"), True, True, 0)
        val = self.label("--", "val")
        top.pack_end(val, False, False, 0)
        sc = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, lo, hi, 1)
        sc.set_draw_value(False)
        sc.set_size_request(-1, 56)
        state = {"t": None}

        def changed(_s):
            v = int(sc.get_value())
            val.set_text(str(v))
            self.keep_open()
            if state["t"]:
                GLib.source_remove(state["t"])
            state["t"] = GLib.timeout_add(80, lambda: (call(path, {"value": v}), state.update(t=None)) and False)
        sc.connect("value-changed", changed)
        sc.handler = changed
        box.pack_start(top, False, False, 0)
        box.pack_start(sc, False, False, 0)
        # A finger anywhere on the row (name, value, track, a bit above or below) drags the value:
        # GtkScale itself only reacts on its thin track and knob, and a finger lands ~20 px off
        # (2026-12-07: every brightness drag started just below the knob and did nothing).
        row = Gtk.EventBox()
        row.add(box)
        knob = 40  # scale slider min-width (CSS): the value runs from its centre at either end

        def follow(x):
            a = sc.get_allocation()
            x0, _ = sc.translate_coordinates(row, 0, 0)
            f = (x - x0 - knob / 2) / max(1, a.width - knob)
            sc.set_value(round(lo + max(0.0, min(1.0, f)) * (hi - lo)))

        drag = Gtk.GestureDrag.new(row)
        drag.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)

        def begin(g, x, _y):
            g.set_state(Gtk.EventSequenceState.CLAIMED)
            if sc.get_sensitive():
                follow(x)

        def update(g, dx, _dy):
            ok, x, _y = g.get_start_point()
            if ok and sc.get_sensitive():
                follow(x + dx)
        drag.connect("drag-begin", begin)
        drag.connect("drag-update", update)
        self.gestures.append(drag)  # a gesture lives only as long as a Python reference to it
        self.panel.pack_start(row, False, False, 0)
        return sc, val

    def set_slider(self, sc, val, v):
        sc.handler_block_by_func(sc.handler)
        sc.set_value(v)
        sc.handler_unblock_by_func(sc.handler)
        val.set_text(str(int(v)))

    # -- behaviour --
    def poll(self):
        def got(r):
            if r:
                # Home only makes sense while the film (or a WattForge connect page) is in front.
                self.homebtn.set_visible(r.get("front") in ("stream", "page"))
                self.resize(1, 1)
                t = "dark" if r.get("theme") == "dark" else "light"
                if t != THEME["theme"]:
                    THEME["theme"] = t
                    self.css.load_from_data(CSS_DARK if t == "dark" else CSS_LIGHT)
                    self.queue_draw()
        call("/api/quick", done=got)
        return True

    def home(self, page=None):
        log("home")
        self.close_panel()
        call("/api/home", {"page": page} if page else {}, done=lambda r: self.poll())

    def toggle(self):
        if self.panel.get_visible():
            return self.close_panel()
        log("quick")
        self.pw.set_visible_child_name("btn")
        self.panel.show()
        self.quickbtn.get_style_context().add_class("on")
        self.resize(1, 1)
        self.keep_open()

        def got(r):
            if not r:
                return
            v = r.get("volume")
            self.vol.set_sensitive(bool(v))
            if v:
                self.set_slider(self.vol, self.volv, v["value"])
            b = r.get("brightness")
            self.bri.set_sensitive(b is not None)
            if b is not None:
                self.set_slider(self.bri, self.briv, b)
            h = r.get("headset")
            self.hsname.set_text(h["name"] if h else (v or {}).get("sink") or "Speakers")
            self.hssub.set_text("Headset connected" if h else "No headset connected")
        call("/api/state", done=got)

    def keep_open(self):
        if self.timer:
            GLib.source_remove(self.timer)
        self.timer = GLib.timeout_add_seconds(CLOSE_AFTER_S, self.close_panel)

    def close_panel(self):
        if self.timer:
            GLib.source_remove(self.timer)
            self.timer = None
        self.panel.hide()
        self.quickbtn.get_style_context().remove_class("on")
        self.resize(1, 1)
        return False

    def restart_wf(self):
        log("restart WattForge")
        self.keep_open()
        self.wf.set_visible_child_name("busy")
        call("/api/wattforge/restart", {})
        GLib.timeout_add_seconds(4, lambda: self.wf.set_visible_child_name("btn") or False)

    def power_off(self):
        log("power off")
        if self.timer:
            GLib.source_remove(self.timer)
            self.timer = None
        self.pw.set_visible_child_name("bye")
        call("/api/poweroff", {})


if __name__ == "__main__":
    win = Corner()
    win.connect("destroy", Gtk.main_quit)
    Gtk.main()
