// One page, three widgets: the window label (power | step | workout) picks which one this is.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const LABEL = window.__TAURI__.window.getCurrentWindow().label;
const $ = (id) => document.getElementById(id);
const el = $(LABEL);

// Full repaints are only needed on some desktops (KDE, see overlay::full_repaint in Rust).
let FULL_REPAINT = true;
invoke('paint_mode').then((v) => { FULL_REPAINT = v; }).catch(() => {});
// Change the page only when a value really changes: every change costs a repaint and a new state
// arrives four times a second. txt('id', v), sty('id', 'width', v), att('id', 'x1', v).
const CACHE = new Map();
let dirty = true;  // something visible changed since the last full repaint
const same = (k, v) => { if (CACHE.get(k) === v) return true; CACHE.set(k, v); dirty = true; return false; };
const txt = (id, v) => { v = String(v); if (!same(id + '#t', v)) $(id).textContent = v; };
const sty = (id, prop, v) => { v = String(v); if (!same(id + '#s' + prop, v)) $(id).style[prop] = v; };
const att = (id, name, v) => { v = String(v); if (!same(id + '#a' + name, v)) $(id).setAttribute(name, v); };
const vis = (id, hidden) => { if (!same(id + '#h', hidden)) $(id).hidden = hidden; };
el.hidden = false;

// ---------- helpers ----------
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

// ---------- window size follows content ----------
function fit() {
  const r = el.getBoundingClientRect();
  invoke('fit', { width: r.width, height: r.height });
}
new ResizeObserver(fit).observe(el);

// ---------- drag (we move the window ourselves: no window manager owns it) ----------
let drag = null, target = null, raf = 0;
el.addEventListener('pointerdown', async (e) => {
  if (e.button !== 0 || e.target.closest('button')) return;
  const [x, y] = await invoke('widget_pos');
  drag = { x, y, sx: e.screenX, sy: e.screenY };
  el.setPointerCapture(e.pointerId);
  el.classList.add('dragging');
});
el.addEventListener('pointermove', (e) => {
  if (!drag) return;
  const r = window.devicePixelRatio || 1;
  target = { x: Math.round(drag.x + (e.screenX - drag.sx) * r), y: Math.round(drag.y + (e.screenY - drag.sy) * r) };
  if (!raf) raf = requestAnimationFrame(() => { raf = 0; if (target) { invoke('drag_move', target); target = null; } });
});
const endDrag = (e) => {
  if (!drag) return;
  drag = null;
  el.releasePointerCapture(e.pointerId);
  el.classList.remove('dragging');
  invoke('drag_end');
};
el.addEventListener('pointerup', endDrag);
el.addEventListener('pointercancel', endDrag);

// ---------- +/- : tap = 1 press, hold = 5 presses, repeating ----------
for (const b of document.querySelectorAll('[data-adj]')) {
  const dir = +b.dataset.adj;
  let hold = 0, rep = 0, held = false;
  b.addEventListener('pointerdown', (e) => {
    e.stopPropagation();
    held = false;
    hold = setTimeout(() => {
      held = true;
      invoke('adjust', { presses: 5 * dir });
      rep = setInterval(() => invoke('adjust', { presses: 5 * dir }), 500);
    }, 450);
  });
  const release = () => {
    clearTimeout(hold); clearInterval(rep);
    if (hold && !held) invoke('adjust', { presses: dir });
    hold = 0;
  };
  b.addEventListener('pointerup', release);
  b.addEventListener('pointerleave', () => { clearTimeout(hold); clearInterval(rep); hold = 0; });
}

// ---------- power ----------
const HR_ZONE = ['', '#c9d0d8', '#6cb6ff', '#2fd380', '#ffa628', '#ff4f63'];
function renderPower(s) {
  const p = Math.max(0, Math.round(s.power)), goal = s.stepTarget;
  txt('pw', s.trainerOk ? p : '--');
  const off = goal > 0 ? Math.abs(p - goal) / goal : 0;
  sty('pw', 'color', s.pause === 'none' && off > 0.12 ? (p < goal ? 'var(--z2)' : 'var(--z5)') : '#fff');
  const scale = Math.max(goal * 1.5, 1);
  sty('gfill', 'width', `${Math.min(100, p / scale * 100).toFixed(1)}%`);
  sty('gfill', 'background', zc(p / s.ftp));
  const lo = goal * 0.95 / scale * 100, hi = goal * 1.05 / scale * 100;
  sty('gband', 'left', `${lo.toFixed(1)}%`); sty('gband', 'width', `${(hi - lo).toFixed(1)}%`);
  txt('tgt', Math.round(goal));
  txt('pct', s.mode === 'workout' ? `${Math.round(s.diff * 100)} %` : '');
  txt('cad', s.trainerOk ? Math.round(s.cadence) : '--');
  txt('hr', s.hrOk ? Math.round(s.hr) : '--');
  sty('hr', 'color', HR_ZONE[s.hrZone] || '');
}

// ---------- step ----------
const BADGES = { manual: 'PAUSED', auto: 'AUTO-PAUSED', waiting: 'START PEDALLING', lost: 'TRAINER LOST' };
function renderStep(s) {
  const st = s.steps[s.stepIndex], nb = s.steps[s.stepIndex + 1];
  // Notices that only matter while riding: ERG off for this block, low-cadence protection.
  const soft = s.pause === 'none' && !s.finished && (s.easing ? 'SPIN FASTER · EASING OFF'
    : s.hrEasing ? `HEART RATE OVER ${s.hrLimit} · EASING OFF` : st && st.free ? 'ERG OFF · SHIFT YOURSELF' : '');
  // Riding together: the shared clock is stopped (someone paused) or counting down.
  const group = s.groupHold && s.pause === 'none' && !s.finished ? (window.GROUP_BADGE || 'ON HOLD · TOGETHER') : '';
  const badge = s.finished ? 'DONE' : BADGES[s.pause] || group || soft;
  vis('badge', !badge);
  txt('badge', badge || '');
  if (!same('badge#done', s.finished)) $('badge').classList.toggle('done', s.finished);
  if (!same('badge#soft', !!soft && badge === soft)) $('badge').classList.toggle('soft', !!soft && badge === soft);
  // The workout's own messages: 12 s each, from `at` seconds into the block.
  const into = st ? s.t - st.t0 : 0;
  const m = st && st.text && st.text.find((x) => into >= x.at && into < x.at + 12);
  vis('msg', !m);
  txt('msg', m ? m.msg : '');
  if (!st) return;
  const level = s.stepTarget / s.ftp;
  const col = zc(level);
  sty('ring', 'background', col);
  sty('now', 'color', col);

  if (s.mode === 'free') {
    sty('ring', 'width', '100%');
    txt('count', `Free ride · ${mmss(s.t)}`);
    txt('cd', Math.round(s.stepTarget));
    txt('cds', 'W');
    txt('now', '± 5 W');
    txt('nowsub', 'per press');
    txt('nextl', 'Hold for');
    txt('next', '± 25 W');
    sty('next', 'color', '#fff');
    txt('nextsub', '');
    if (!same('el#alert', false)) el.classList.remove('alert');
    return;
  }
  const left = s.finished ? 0 : st.t0 + st.dur - s.t;
  // The bar shrinks in 0.5 % steps: smaller steps are invisible but still cost a repaint.
  sty('ring', 'width', `${(Math.round(200 * left / st.dur) / 2).toFixed(1)}%`);
  txt('cd', mmss(left));
  txt('cds', '');
  txt('now', stepWatts(st, s));
  txt('nowsub', `for ${mmss(st.dur)}${st.cadence ? ` · ${st.cadence} rpm` : ''}`);
  if (nb) {
    txt('nextl', 'Next');
    sty('next', 'color', zc(nb.from * s.diff));
    txt('next', nb.free ? 'Free effort' : stepWatts(nb, s));
    txt('nextsub', `for ${mmss(nb.dur)}${nb.cadence ? ` · ${nb.cadence} rpm` : ''}`);
  } else {
    txt('nextl', s.finished ? 'Workout complete' : 'Last step');
    txt('next', '');
    txt('nextsub', '');
  }
  txt('count', `Step ${s.stepIndex + 1} of ${s.steps.length}`);
  const alert = !!(nb && left <= 5 && s.pause === 'none' && !s.finished);
  if (!same('el#alert', alert)) el.classList.toggle('alert', alert);
  if (alert && !same('el#alertcol', nb.from * s.diff)) el.style.setProperty('--alert', zc(nb.from * s.diff));
}

// ---------- workout timeline ----------
const VB_W = 1000, VB_H = 100, TOP = 1.35;
let trace = [], profileKey = '';
function renderWorkout(s) {
  const free = s.mode === 'free';
  // Free ride: the axis grows in 10-minute steps, at least 20 minutes.
  const total = free ? Math.max(1200, Math.ceil((s.t + 60) / 600) * 600) : s.total;
  const xOf = (t) => (t / total) * VB_W;
  const yOf = (f) => VB_H - Math.min(f, TOP) / TOP * (VB_H - 4);
  const lv = (f) => f * s.diff;  // colour/height follow the scaled effort
  const path = (t0, d, f0, f1, ov = 0) =>
    `M${xOf(t0)},${VB_H} L${xOf(t0)},${yOf(lv(f0))} L${xOf(t0 + d) + ov},${yOf(lv(f1))} L${xOf(t0 + d) + ov},${VB_H} Z`;

  txt('wkname', s.name);
  txt('el', mmss(s.t));
  vis('remwrap', free);
  txt('rem', mmss(s.total - s.t));
  txt('kj', Math.round(s.kj));

  const key = `${s.id}|${s.steps.length}|${s.diff}|${total}|${free ? s.steps.at(-1)?.dur | 0 : ''}`;
  if (key !== profileKey) {
    profileKey = key;
    for (const k of [...CACHE.keys()]) if (k.startsWith('wk:')) CACHE.delete(k);  // new SVG nodes
    let shapes = '';
    for (const st of s.steps) {
      if (st.from !== st.to) {  // ramps in 10 s slices so the colour follows the effort
        for (let t = st.t0; t < st.t0 + st.dur; t += 10) {
          const d = Math.min(10, st.t0 + st.dur - t), k0 = (t - st.t0) / st.dur, k1 = (t + d - st.t0) / st.dur;
          const f0 = st.from + (st.to - st.from) * k0, f1 = st.from + (st.to - st.from) * k1;
          shapes += `<path d="${path(t, d, f0, f1, 0.8)}" fill="${zc(lv((f0 + f1) / 2))}"/>`;
        }
      } else shapes += `<path d="${path(st.t0, st.dur, st.from, st.to)}" fill="${zc(lv(st.from))}"/>`;
    }
    $('profile').setAttribute('viewBox', `0 0 ${VB_W} ${VB_H}`);
    $('profile').innerHTML = `
      <defs><clipPath id="past"><rect id="pastRect" x="0" y="0" width="0" height="${VB_H}"/></clipPath></defs>
      <line x1="0" x2="${VB_W}" y1="${yOf(1)}" y2="${yOf(1)}" stroke="rgba(255,255,255,.35)" stroke-dasharray="4 5" vector-effect="non-scaling-stroke"/>
      <g stroke="rgba(0,0,0,.55)" stroke-width="2" fill="none">${shapes.replace(/ fill="[^"]*"/g, '').replaceAll('<path ', '<path vector-effect="non-scaling-stroke" ')}</g>
      <g opacity="0.42">${shapes}</g>
      <g clip-path="url(#past)">${shapes}</g>
      <path id="cur" fill="none" stroke="#fff" stroke-width="2" vector-effect="non-scaling-stroke"/>
      <polyline id="trace" fill="none" stroke="rgba(255,255,255,.85)" stroke-width="1.5" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>
      <line id="head" y1="0" y2="${VB_H}" stroke="#fff" stroke-width="2" vector-effect="non-scaling-stroke"/>`;
    const n = total >= 3600 ? 6 : 5;
    $('ticks').innerHTML = Array.from({ length: n + 1 }, (_, k) => `<span>${Math.round(total / 60 * k / n)}′</span>`).join('');
  }
  // The "now" line crawls (well under a pixel a second): move it, and redraw the timeline under
  // it, only when it has moved a whole viewBox unit (~1 px); the trace only when it grew (every 5 s).
  const hx = Math.round(xOf(s.t));
  if (!same('wk:hx', hx)) {
    $('pastRect').setAttribute('width', hx);
    $('head').setAttribute('x1', hx); $('head').setAttribute('x2', hx);
  }
  const st = s.steps[s.stepIndex];
  const cur = st && !free ? path(st.t0, st.dur, st.from, st.to) : '';
  if (!same('wk:cur', cur)) $('cur').setAttribute('d', cur);
  if (!same('wk:trace', `${trace.length}|${total}|${s.ftp}`)) {
    $('trace').setAttribute('points', trace.map(([t, p]) => `${xOf(t).toFixed(1)},${yOf(p / s.ftp).toFixed(1)}`).join(' '));
  }
}

// ---------- state ----------
const RENDER = { power: renderPower, step: renderStep, workout: renderWorkout };
let rideKey = '';
async function onState(s) {
  if (s.mode === 'idle') return;
  const key = `${s.mode}|${s.id}|${s.name}`;
  if (key !== rideKey || s.traceLen < trace.length) {  // a new ride
    rideKey = key;
    trace = LABEL === 'workout' ? await invoke('trace') : [];
    profileKey = '';
  } else if (s.traceLast && s.traceLen > trace.length) {
    trace.push(s.traceLast);
  }
  RENDER[LABEL](s);
  if (dirty) repaintAll();
}

// These windows are cleared on every frame and WebKitGTK only redraws what changed, so a
// partial update (one number) would wipe the rest of the widget. Nudging the background by
// 1/255 alpha marks the whole widget changed; the difference is invisible.
let flip = false;
function repaintAll() {
  dirty = false;
  if (!FULL_REPAINT) return;
  flip = !flip;
  el.style.backgroundColor = flip ? 'rgba(0, 0, 0, 0.004)' : 'rgba(0, 0, 0, 0.008)';
}
for (const ev of ['pointerdown', 'pointerup', 'pointerleave']) el.addEventListener(ev, () => requestAnimationFrame(repaintAll), true);
// Widgets have no devtools handy: send page errors to the terminal.
window.addEventListener('error', (e) => invoke('log', { msg: `JS error: ${e.message} @${e.lineno}` }));
listen('ride', ({ payload }) => onState(payload));
// Riding together: who the shared clock waits for (the step widget's badge says so).
listen('together', ({ payload }) => {
  const c = payload && payload.session && payload.session.clock;
  window.GROUP_BADGE = !c ? '' : c.count ? `TOGETHER IN ${Math.ceil(c.count)}` : c.held && c.held.length
    ? `ON HOLD · ${c.held.join(', ').toUpperCase()}` : payload.session.pending && payload.session.pending.length ? 'WAITING FOR ' + payload.session.pending.join(', ').toUpperCase() : '';
});
// "Stronger shadow" setting (bright films): thicker outline + a soft dark patch behind the widget.
const look = (l) => { document.body.classList.toggle('strong', !!l.strongShadow); for (const c of String(l.dev || '').split(/\s+/).filter(Boolean)) document.body.classList.add(c); fit(); repaintAll(); };
listen('look', ({ payload }) => look(payload));
invoke('look').then(look).catch(() => {});
invoke('snapshot').then(onState);
fit();

// No pinch zoom (WebKitGTK zooms a page on a two-finger pinch unless the page takes the touch):
// mid-ride, nobody wants to fix a zoomed widget. Single taps and drags are untouched.
for (const ev of ['touchstart', 'touchmove']) {
  addEventListener(ev, (e) => { if (e.touches.length > 1) e.preventDefault(); }, { passive: false, capture: true });
}
addEventListener('gesturestart', (e) => e.preventDefault());
