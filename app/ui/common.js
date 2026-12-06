// Shared by the corner, panel and widget pages.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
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
function repainter(el, a, b) {
  let flip = false;
  const repaint = () => { flip = !flip; el.style.backgroundColor = flip ? a : b; };
  for (const ev of ['pointerdown', 'pointerup', 'pointerleave', 'wheel', 'scroll']) {
    el.addEventListener(ev, () => requestAnimationFrame(repaint), true);
  }
  return repaint;
}

// These windows have no devtools handy: send page errors to the terminal.
window.addEventListener('error', (e) => invoke('log', { msg: `JS error: ${e.message} @${e.lineno}` }));
