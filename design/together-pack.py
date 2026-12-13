#!/usr/bin/env python3
"""Bake the app/ui files the ride-together mockup uses (pages, scripts, stylesheet, fonts) into
design/together.html, so it also opens straight from disk or in a file preview (no server).

Run again after changing app/ui:   python3 design/together-pack.py
The pack is the <script id="pack"> block at the end of together.html; the rest of the page is
left as it is.
"""
import base64
import json
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
UI = os.path.join(HERE, "..", "app", "ui")
PAGE = os.path.join(HERE, "together.html")
FILES = ["corner.html", "overlay.html", "corner.js", "overlay.js", "common.js", "style.css"]
START, END = "<!-- pack: built by together-pack.py -->", "<!-- /pack -->"


def read(name):
    with open(os.path.join(UI, name), encoding="utf-8") as f:
        return f.read()


def font(m):
    with open(os.path.join(UI, m.group(1)), "rb") as f:
        return "url(data:font/ttf;base64," + base64.b64encode(f.read()).decode() + ")"


pack = {name: read(name) for name in FILES}
pack["style.css"] = re.sub(r"url\((fonts/[^)]+\.ttf)\)", font, pack["style.css"])
# "</" can't appear inside a <script> block; "<\/" is the same string to JSON.
blob = json.dumps(pack, ensure_ascii=False).replace("</", "<\\/")
block = f'{START}\n<script id="pack" type="application/json">{blob}</script>\n{END}\n'

with open(PAGE, encoding="utf-8") as f:
    page = f.read()
page = re.sub(re.escape(START) + r".*?" + re.escape(END) + r"\n?", "", page, flags=re.S)
# The pack has to come before the page's own script, which reads it at load.
i = page.index("<script>", page.index("<body"))
page = page[:i] + block + page[i:]
with open(PAGE, "w", encoding="utf-8") as f:
    f.write(page)
print(f"together.html: pack {len(block) // 1024} KB")
