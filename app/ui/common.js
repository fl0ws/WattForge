// Shared by the corner, panel and widget pages.
const { invoke } = window.__TAURI__.core;
// listen() registers asynchronously: ask Rust for the current state only once every listener is
// in (`ready`), or a reply that comes back first is lost (the panel once opened empty at startup).
const LISTENING = [];
const listen = (name, cb) => { const p = window.__TAURI__.event.listen(name, cb); LISTENING.push(p); return p; };
const ready = () => Promise.all(LISTENING);
const $ = (id) => document.getElementById(id);

const ZONES = ['--z1', '--z2', '--z3', '--z4', '--z5'];
const zoneOf = (f) => f < 0.60 ? 0 : f <= 0.75 ? 1 : f <= 0.90 ? 2 : f <= 1.05 ? 3 : 4;
const zc = (f) => `var(${ZONES[zoneOf(f)]})`;
const mmss = (s) => {
  s = Math.max(0, Math.round(s));
  const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, ss = String(s % 60).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
};
const stepWatts = (st, s) => {
  const w = (f) => Math.round(f * s.ftp * s.diff);
  return st.from === st.to ? `${w(st.from)} W` : `${w(st.from)}→${w(st.to)} W`;
};
const esc = (t) => String(t ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

// The window's size follows `el` (Rust places the corner and panel from that size).
function autoFit(el) {
  const fit = () => {
    const r = el.getBoundingClientRect();
    invoke('fit', { width: r.width, height: r.height });
  };
  new ResizeObserver(fit).observe(el);
  fit();
}

// These windows are cleared on every frame and WebKitGTK only redraws what changed, so a
// partial update (one number, a pressed button) would wipe the rest. Nudging `el`'s background
// by 1/255 alpha marks the whole of it changed; the difference is invisible.
// Full repaints are only needed on some desktops (KDE, see overlay::full_repaint in Rust).
let FULL_REPAINT = true;
invoke('paint_mode').then((v) => { FULL_REPAINT = v; }).catch(() => {});

// Change the page only when a value really changes: every change costs a repaint, and the
// widgets get a new state four times a second. `put($('x'), 'textContent', v)`,
// `put($('x').style, 'width', v)`, `attr($('x'), 'width', v)`.
const PUT = new WeakMap();
let DIRTY = true;  // something visible changed since the last full repaint
function put(obj, key, value) {
  let m = PUT.get(obj);
  if (!m) PUT.set(obj, (m = new Map()));
  if (m.has(key) && m.get(key) === value) return;
  m.set(key, value);
  obj[key] = value;
  DIRTY = true;
}
// put.changed(key, v): true (and remembers v) when v differs from the last value for key.
const CHANGED = new Map();
put.changed = (key, v) => { if (CHANGED.get(key) === v) return false; CHANGED.set(key, v); DIRTY = true; return true; };
function attr(el, name, value) {
  value = String(value);
  if (el.getAttribute(name) !== value) el.setAttribute(name, value);
}

function repainter(el, a, b) {
  let flip = false;
  // a / b: two colours (or functions giving them) that look the same; swapping them forces a full redraw.
  const repaint = () => { DIRTY = false; if (!FULL_REPAINT) return; flip = !flip; const c = flip ? a : b; el.style.backgroundColor = typeof c === 'function' ? c() : c; };
  for (const ev of ['pointerdown', 'pointerup', 'pointerleave', 'wheel', 'scroll']) {
    el.addEventListener(ev, () => requestAnimationFrame(repaint), true);
  }
  return repaint;
}

// These windows have no devtools handy: send page errors to the terminal.
window.addEventListener('error', (e) => invoke('log', { msg: `JS error: ${e.message} @${e.lineno}` }));
window.addEventListener('unhandledrejection', (e) => invoke('log', { msg: `JS rejection: ${e.reason && (e.reason.stack || e.reason.message) || e.reason}` }));

// No pinch zoom (WebKitGTK zooms a page on a two-finger pinch unless the page takes the touch):
// mid-ride, nobody wants to fix a zoomed widget. Single taps and drags are untouched.
for (const ev of ['touchstart', 'touchmove']) {
  addEventListener(ev, (e) => { if (e.touches.length > 1) e.preventDefault(); }, { passive: false, capture: true });
}
addEventListener('gesturestart', (e) => e.preventDefault());
