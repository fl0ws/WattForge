#!/usr/bin/env python3
"""Build design/hud-check.html: the real widgets (app/ui) with a fake ride, over dark, bright and
busy stand-in frames, to judge the Bare HUD contrast. Everything (pages, scripts, fonts) is baked
into the one file, so it opens straight from disk (file://), no server needed.

Run again after changing app/ui:   python3 design/hud-check.py
Keys in the page: 1-5 background, S stronger shadow.
"""
import base64
import io
import json
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
UI = os.path.join(HERE, "..", "app", "ui")
OUT = os.path.join(HERE, "hud-check.html")


def read(name):
    with open(os.path.join(UI, name), encoding="utf-8") as f:
        return f.read()


def page_parts(name):
    """(styles, body class, body markup without scripts) of an app/ui page."""
    html = read(name)
    styles = "\n".join(re.findall(r"<style>(.*?)</style>", html, re.S))
    m = re.search(r"<body([^>]*)>(.*)</body>", html, re.S)
    cls = re.search(r'class="([^"]*)"', m.group(1))
    body = re.sub(r"<script[^>]*>.*?</script>", "", m.group(2), flags=re.S)
    return styles, cls.group(1) if cls else "", body


def _has_brotli():
    try:
        import brotli  # noqa: F401
        return True
    except ImportError:
        return False


# Fonts as data: URIs (browsers refuse font files from file:// pages).
css = read("style.css")
faces = []
for m in re.finditer(r"@font-face \{[^}]*url\(fonts/([^)]+)\)[^}]*\}", css):
    # Only the characters the widgets use (keeps the file small enough for any viewer).
    from fontTools import subset
    import logging
    logging.getLogger("fontTools.subset").setLevel(logging.ERROR)
    font = subset.load_font(os.path.join(UI, "fonts", m.group(1)), subset.Options())
    opts = subset.Options()
    opts.flavor = "woff2" if _has_brotli() else None
    sub = subset.Subsetter(opts)
    sub.populate(unicodes=list(range(0x20, 0x7F)) + [0xB7, 0xB1, 0xD7, 0x2032, 0x2192, 0x2212, 0x2013, 0x2026, 0xE6, 0xF8, 0xE5, 0xC6, 0xD8, 0xC5])
    sub.subset(font)
    buf = io.BytesIO()
    subset.save_font(font, buf, opts)
    data = base64.b64encode(buf.getvalue()).decode()
    faces.append(re.sub(r"src: [^;]*;", f"src: url(data:font/{'woff2' if _has_brotli() else 'ttf'};base64,{data});", m.group(0)))
css = re.sub(r"@font-face \{[^}]*\}\n?", "", css)
fonts = "\n".join(faces)

# A fake Tauri API + a ride: warm-up, 5 x (1 min over, 3 min under), cool-down; it starts just before
# a step change so the 3-2-1 pulse shows within seconds.
FAKE = r"""(() => {
const LABEL = __LABEL__, STRONG = __STRONG__;
const handlers = {};
const emit = (n, payload) => (handlers[n] || []).forEach((h) => h({ payload }));
const steps = []; let t0 = 0;
const add = (dur, from, to = from) => { steps.push({ t0, dur, from, to }); t0 += dur; };
add(600, 0.45, 0.7); for (let i = 0; i < 5; i++) { add(60, 1.05); add(180, 0.88); } add(300, 0.6, 0.45);
let t = 600 + 240 + 60 + 170, kj = 92;
const snap = () => {
  const i = steps.findIndex((s) => t < s.t0 + s.dur), st = steps[i];
  const f = st.from + (st.to - st.from) * (t - st.t0) / st.dur;
  const target = Math.round(f * 200 * 1.02);
  return { mode: 'workout', id: 'over-unders', name: 'Over-unders 5×4', t, total: t0, pause: 'none', finished: false,
    diff: 1.02, ftp: 200, target, stepTarget: target, power: target - 4 + Math.round(Math.random() * 8), cadence: 88 + Math.round(Math.random() * 3),
    hr: 142, kj: Math.round(kj), stepIndex: i, steps, traceLen: 0, traceLast: null, trainer: 'sim', pedaling: true, trainerOk: true, hrOk: true };
};
window.__TAURI__ = {
  core: { invoke: async (cmd) => {
    if (cmd === 'snapshot') return snap();
    if (cmd === 'trace') return [];
    if (cmd === 'look') return { strongShadow: STRONG };
    if (cmd === 'widget_pos') return [0, 0];
    if (cmd === 'paint_mode') return false;
    if (cmd === 'view') { setTimeout(() => emit('view', { panel: null, out: false, riding: true })); return null; }
    if (cmd === 'gear') return { trainer: { chosen: { id: 'x' }, link: 'ok' }, hr: { chosen: { id: 'y' }, link: 'ok' }, cad: { chosen: null, link: 'ok' } };
    return null;
  } },
  event: { listen: async (n, cb) => (handlers[n] ||= []).push(cb) },
  window: { getCurrentWindow: () => ({ label: LABEL }) },
};
setInterval(() => { t = t + 0.25 >= t0 ? 600 : t + 0.25; kj += 0.05; emit('ride', snap()); }, 250);
})();
"""

pages = {}
for label, page, scripts in [("power", "overlay.html", ["overlay.js"]), ("step", "overlay.html", ["overlay.js"]),
                             ("workout", "overlay.html", ["overlay.js"]), ("corner", "corner.html", ["common.js", "corner.js"])]:
    styles, cls, body = page_parts(page)
    pages[label] = {
        "head": f"<style>{css}\nhtml,body{{background:transparent}}</style><style>{styles}</style>",
        "cls": cls,
        "body": body,
        "scripts": [read(s) for s in scripts],
    }

HTML = r"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>WattForge – HUD contrast check</title>
<!-- Generated by design/hud-check.py from app/ui: edit the app, then run the script again. -->
<style>
  html, body { margin: 0; height: 100%; background: #000; overflow: hidden; font: 500 14px system-ui, sans-serif; }
  .bar { position: fixed; inset: 0 0 auto 0; height: 48px; display: flex; gap: 8px; align-items: center; padding: 0 14px; background: #111; color: #aaa; z-index: 9; border-bottom: 1px solid #222; }
  .bar button { white-space: nowrap; font: 600 13px system-ui; color: #ddd; background: #222; border: 1px solid #333; padding: 7px 12px; border-radius: 4px; cursor: pointer; }
  .bar button.on { background: #fff; color: #000; }
  .bar .sp { flex: 1; }
  #stage { position: absolute; left: 50%; top: calc(50% + 24px); width: 1920px; height: 1080px; transform-origin: 0 0; overflow: hidden; }
  .bg { position: absolute; inset: 0; }
  .night { background: radial-gradient(ellipse 60% 40% at 68% 38%, rgba(255,196,140,.45), transparent 70%), linear-gradient(#141a26, #3b2f39 45%, #0c0a0c 46%, #000); }
  .snow { background: radial-gradient(ellipse 50% 30% at 30% 20%, #fff, transparent), linear-gradient(#e8eef4, #f7f9fb 40%, #ffffff 41%, #eef2f5); }
  .beach { background: linear-gradient(#bfe0ff, #e9f5ff 45%, #f6e7c4 46%, #fff4dc 80%, #e8d3a8); }
  .busy { background: repeating-linear-gradient(115deg, #fff 0 34px, #c9c2b4 34px 52px, #2a2a2a 52px 60px, #f2efe8 60px 110px); }
  .white { background: #fff; }
  iframe { position: absolute; border: 0; background: transparent; color-scheme: normal; }
</style>
</head>
<body>
<div class="bar">
  <button data-bg="night">1 Night</button><button data-bg="snow">2 Snow</button><button data-bg="beach">3 Beach</button>
  <button data-bg="busy">4 Busy</button><button data-bg="white">5 White</button>
  <span class="sp"></span><button id="strong">S Stronger shadow</button>
</div>
<div id="stage"><div class="bg night" id="bg"></div></div>
<script>
const FONTS = __FONTS__;
const FAKE = __FAKE__;
const PAGES = __PAGES__;
const stage = document.getElementById('stage');
const fit = () => { const s = Math.min(innerWidth / 1920, (innerHeight - 48) / 1080); stage.style.transform = `scale(${s}) translate(-50%, -50%)`; };
addEventListener('resize', fit); fit();
let strong = false;
// Where each widget sits on the 1920x1080 screen (the corner is right-aligned at the bottom).
const FRAMES = [['power', 40, 30, 520, 380], ['step', 1920 - 420, 30, 420, 300], ['workout', 40, 1080 - 220, 1000, 210], ['corner', 1920 - 640, 1080 - 110, 640, 100]];
const end = '</' + 'script>';
function doc(label) {
  const p = PAGES[label];
  const fake = FAKE.replace('__LABEL__', JSON.stringify(label === 'corner' ? 'corner' : label)).replace('__STRONG__', String(strong));
  return `<!doctype html><html><head><meta charset="utf-8"><style>${FONTS}</style>${p.head}<script>${fake}${end}</head>` +
    `<body class="${p.cls}">${p.body}${p.scripts.map((s) => `<script>${s}${end}`).join('')}` +
    (label === 'corner' ? `<style>#root{left:auto!important;right:0}</style>` : '') + `</body></html>`;
}
function load() {
  stage.querySelectorAll('iframe').forEach((f) => f.remove());
  for (const [label, x, y, w, h] of FRAMES) {
    const f = document.createElement('iframe');
    Object.assign(f.style, { left: x + 'px', top: y + 'px', width: w + 'px', height: h + 'px' });
    f.srcdoc = doc(label);
    stage.append(f);
  }
}
function bg(name) {
  document.getElementById('bg').className = 'bg ' + name;
  document.querySelectorAll('[data-bg]').forEach((b) => b.classList.toggle('on', b.dataset.bg === name));
}
document.querySelectorAll('[data-bg]').forEach((b) => { b.onclick = () => bg(b.dataset.bg); });
const toggle = () => { strong = !strong; document.getElementById('strong').classList.toggle('on', strong); load(); };
document.getElementById('strong').onclick = toggle;
addEventListener('keydown', (e) => {
  const n = ['night', 'snow', 'beach', 'busy', 'white'][+e.key - 1];
  if (n) bg(n);
  if (e.key === 's' || e.key === 'S') toggle();
});
bg('night'); load();
</script>
</body>
</html>
"""

js = lambda v: json.dumps(v).replace("</", "<\\/")
out = HTML.replace("__FONTS__", js(fonts)).replace("__FAKE__", js(FAKE)).replace("__PAGES__", js(pages))
with open(OUT, "w", encoding="utf-8") as f:
    f.write(out)
print(f"wrote {os.path.relpath(OUT)} ({len(out) // 1024} KB)")
