#!/usr/bin/env python3
"""Kiosk power button: a small round button in the bottom-left corner (the kiosk's corner;
WattForge owns the bottom-right). Tap -> "Shut down?" with Cancel / Shut down -> systemctl poweroff.

A native Wayland layer-shell surface on the overlay layer: sway draws it above fullscreen video,
and it never takes keyboard focus (so Chromium's text fields keep the on-screen keyboard).
Needs python3-gi, python3-gi-cairo and gir1.2-gtklayershell-0.1. Stand-in until the WattForge OS launcher exists.
"""
import math
import sys
import subprocess

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("GtkLayerShell", "0.1")
from gi.repository import GLib, Gtk, Gdk, GtkLayerShell  # noqa: E402

MARGIN = 24      # same distance from the edges as WattForge's corner
SIZE = 72        # same size as WattForge's corner button
CONFIRM_S = 8    # the question closes by itself after this many seconds

CSS = b"""
window { background: transparent; }
.round { min-width: 72px; min-height: 72px; padding: 0; border-radius: 22px; border: 0;
  background: rgba(23, 18, 12, 0.72); box-shadow: none; }
.card { padding: 18px 20px; border-radius: 22px; background: rgb(23, 18, 12);
  border: 1px solid rgba(255, 166, 40, 0.30); }
.q { color: #fff; font: 800 22px system-ui, sans-serif; }
.sub { color: rgba(255, 255, 255, 0.6); font: 500 14px system-ui, sans-serif; }
.btn { min-height: 56px; padding: 0 22px; border-radius: 16px; border: 0; box-shadow: none;
  font: 800 18px system-ui, sans-serif; color: #fff; background: rgba(255, 255, 255, 0.10); }
.btn.off { background: rgb(255, 79, 99); }
"""


def log(msg):
    print(f"power: {msg}", file=sys.stderr, flush=True)


def power_icon(_area, cr, size=SIZE):
    """The usual power symbol: an open ring with a bar through the gap."""
    cr.set_source_rgba(1, 1, 1, 0.92)
    cr.set_line_width(3.2)
    cr.set_line_cap(1)  # round
    c, r = size / 2, size * 0.2
    gap = math.radians(40)
    cr.arc(c, c + 1.5, r, -math.pi / 2 + gap, -math.pi / 2 - gap + 2 * math.pi)
    cr.stroke()
    cr.move_to(c, c - r - 3)
    cr.line_to(c, c + 1)
    cr.stroke()


class Power(Gtk.Window):
    def __init__(self):
        super().__init__()
        screen = self.get_screen()
        visual = screen.get_rgba_visual()
        if visual:
            self.set_visual(visual)
        self.set_app_paintable(True)
        GtkLayerShell.init_for_window(self)
        GtkLayerShell.set_namespace(self, "wattforge-kiosk-power")
        GtkLayerShell.set_layer(self, GtkLayerShell.Layer.OVERLAY)
        GtkLayerShell.set_keyboard_mode(self, GtkLayerShell.KeyboardMode.NONE)
        for edge in (GtkLayerShell.Edge.BOTTOM, GtkLayerShell.Edge.LEFT):
            GtkLayerShell.set_anchor(self, edge, True)
            GtkLayerShell.set_margin(self, edge, MARGIN)
        GtkLayerShell.set_exclusive_zone(self, 0)

        prov = Gtk.CssProvider()
        prov.load_from_data(CSS)
        Gtk.StyleContext.add_provider_for_screen(screen, prov, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)

        # Closed: the round button.
        self.round = Gtk.Button()
        self.round.get_style_context().add_class("round")
        icon = Gtk.DrawingArea()
        icon.set_size_request(SIZE, SIZE)
        icon.connect("draw", power_icon)
        self.round.add(icon)
        self.round.connect("clicked", lambda _b: self.ask())

        # Open: the question.
        self.card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        self.card.get_style_context().add_class("card")
        self.q = Gtk.Label(label="Shut down?", xalign=0)
        self.q.get_style_context().add_class("q")
        self.sub = Gtk.Label(label="Turns the screen computer off.", xalign=0)
        self.sub.get_style_context().add_class("sub")
        row = Gtk.Box(spacing=8, margin_top=10)
        cancel = Gtk.Button(label="Cancel")
        off = Gtk.Button(label="Shut down")
        for b, cls in ((cancel, "btn"), (off, "btn")):
            b.get_style_context().add_class(cls)
        off.get_style_context().add_class("off")
        cancel.connect("clicked", lambda _b: self.close_card())
        off.connect("clicked", lambda _b: self.shut_down())
        row.pack_start(cancel, False, False, 0)
        row.pack_start(off, False, False, 0)
        self.row = row
        for w in (self.q, self.sub, row):
            self.card.pack_start(w, False, False, 0)

        self.stack = Gtk.Stack()
        self.stack.add_named(self.round, "round")
        self.stack.add_named(self.card, "card")
        self.stack.set_homogeneous(False)
        self.stack.set_transition_type(Gtk.StackTransitionType.NONE)
        self.add(self.stack)
        self.timer = None
        self.show_all()
        self.close_card()

    def ask(self):
        log("ask")
        self.stack.set_visible_child_name("card")
        self.resize(1, 1)  # shrink-wrap to the visible child
        self.timer = GLib.timeout_add_seconds(CONFIRM_S, self.close_card)

    def close_card(self):
        log("close")
        if self.timer:
            GLib.source_remove(self.timer)
            self.timer = None
        self.stack.set_visible_child_name("round")
        self.resize(1, 1)
        return False

    def shut_down(self):
        log("shut down")
        if self.timer:
            GLib.source_remove(self.timer)
            self.timer = None
        self.q.set_text("Shutting down…")
        self.sub.set_text("Wait until the screen goes dark before unplugging.")
        self.row.hide()
        # logind lets the active seat session power off without a password.
        GLib.timeout_add(300, lambda: subprocess.Popen(["systemctl", "poweroff"]) and False)


if __name__ == "__main__":
    win = Power()
    win.connect("destroy", Gtk.main_quit)
    Gtk.main()
