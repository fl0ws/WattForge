// WattForge workout editor. Plain JS, no build step. Saves to the WattForge server when the page
// is served by one (server/), otherwise to this browser (localStorage).
import { ZONES, zoneOf, flatten, totalSecs, validate, slug, toZwo, importFile } from './formats.js';
import { dashboard } from './dashboard.js';
import { together } from './together.js';

const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const clone = (x) => JSON.parse(JSON.stringify(x));
const pct = (f) => Math.round(f * 100);

// ---------- time ----------
function fmt(s) {
  s = Math.round(s);
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), x = s % 60;
  return h ? `${h}:${String(m).padStart(2, '0')}:${String(x).padStart(2, '0')}` : `${m}:${String(x).padStart(2, '0')}`;
}
/** "5" = 5 min, "4:30", "1:05:00". */
function parseTime(v) {
  const p = String(v).trim().split(':').map(Number);
  if (!p.length || p.some((n) => !Number.isFinite(n) || n < 0)) return NaN;
  if (p.length === 1) return Math.round(p[0] * 60);
  if (p.length === 2) return p[0] * 60 + p[1];
  return p[0] * 3600 + p[1] * 60 + p[2];
}

// ---------- storage ----------
// With a server: your account (cookie). Without one (opened as a file): this browser's localStorage.
const store = {
  mode: 'local',
  me: null, // {name, admin}
  async init() {
    try {
      const r = await fetch('api/info', { cache: 'no-store' });
      if (r.ok && (await r.json()).app === 'wattforge') this.mode = 'server';
    } catch { /* opened as a file or without a server */ }
    if (this.mode !== 'server') return;
    const join = new URLSearchParams(location.hash.slice(1)).get('join');
    if (join) {
      this.me = await signIn(join);
      history.replaceState(null, '', location.pathname);
    } else {
      try { this.me = await this.req('GET', 'api/me'); } catch { /* signed out: req asked, or offline */ }
    }
  },
  async req(method, path, body) {
    for (;;) {
      const r = await fetch(path, {
        method, cache: 'no-store',
        headers: body === undefined && method === 'GET' ? {} : { 'Content-Type': 'application/json' },
        body: body === undefined ? (method === 'GET' ? undefined : '{}') : JSON.stringify(body),
      });
      if (r.status === 401 && !path.startsWith('api/login')) {
        this.me = await signIn();
        if (!this.me) { this.mode = 'local'; throw new Error('offline'); }
        continue;
      }
      if (!r.ok) {
        let e = `${r.status}`;
        try { e = (await r.json()).error || e; } catch { /* not JSON */ }
        throw new Error(e);
      }
      return r.status === 204 ? null : r.json();
    }
  },
  local() { try { return JSON.parse(localStorage.getItem('wf.workouts') || '[]').map((w) => ({ ...w, mine: true })); } catch { return []; } },
  async list() {
    if (this.mode === 'server') return this.req('GET', 'api/workouts');
    return this.local();
  },
  /** Saves and returns the stored workout (a new one gets its id from the server). */
  async save(w) {
    const body = { name: w.name, description: w.description, blocks: w.blocks, public: !!w.public };
    if (this.mode === 'server') {
      return w.id ? this.req('PUT', `api/workouts/${encodeURIComponent(w.id)}`, body) : this.req('POST', 'api/workouts', body);
    }
    const id = w.id || uniqueId(w.name);
    const saved = { ...body, id, mine: true, updated: new Date().toISOString() };
    localStorage.setItem('wf.workouts', JSON.stringify(this.local().filter((x) => x.id !== id).concat([saved])));
    return saved;
  },
  async remove(id) {
    if (this.mode === 'server') return this.req('DELETE', `api/workouts/${encodeURIComponent(id)}`);
    localStorage.setItem('wf.workouts', JSON.stringify(this.local().filter((x) => x.id !== id)));
  },
  fav(id, on) { return this.req(on ? 'PUT' : 'DELETE', `api/favs/${encodeURIComponent(id)}`); },
  copy(id) { return this.req('POST', `api/workouts/${encodeURIComponent(id)}/copy`); },
};

function uniqueId(name) {
  const base = slug(name);
  let id = base, n = 2;
  while (all.some((w) => w.id === id)) id = `${base}-${n++}`;
  return id;
}

/** Sign-in (or, with an invite code, make an account). Resolves to {name, admin}, or null = offline. */
function signIn(invite) {
  return new Promise((resolve) => {
    const joining = !!invite;
    $('authtitle').textContent = joining ? 'Make your account' : 'Sign in';
    $('authtext').textContent = joining
      ? 'You were invited to this WattForge server. Pick a name (letters, digits, . _ -) and a password of at least 8 characters.'
      : 'Your workouts and rides live in your own account on this server.';
    $('apw').autocomplete = joining ? 'new-password' : 'current-password';
    $('apw2wrap').hidden = !joining;
    $('authok').textContent = joining ? 'Make my account' : 'Sign in';
    $('autherr').textContent = '';
    $('authdlg').hidden = false;
    $('aname').focus();
    $('authoff').onclick = () => { $('authdlg').hidden = true; resolve(null); };
    $('authform').onsubmit = async (e) => {
      e.preventDefault();
      const name = $('aname').value.trim(), password = $('apw').value;
      if (joining && password !== $('apw2').value) { $('autherr').textContent = "The two passwords aren't the same."; return; }
      const r = await fetch(joining ? 'api/join' : 'api/login', {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(joining ? { code: invite, name, password } : { name, password }),
      });
      const j = await r.json().catch(() => ({}));
      if (!r.ok) { $('autherr').textContent = j.error || `Didn't work (${r.status}).`; return; }
      $('apw').value = $('apw2').value = '';
      $('authdlg').hidden = true;
      resolve(j);
    };
  });
}

function setSync(text, cls = '') {
  $('sync').textContent = text;
  $('sync').className = `sync ${cls}`;
}

// ---------- state ----------
let all = [];          // saved workouts
let cur = null;        // the one being edited (a copy)
let sel = null;        // selected block: path of indices into cur.blocks (repeats: [i, j, ...])
let selN = 1;          // how many neighbours are selected, from sel on (same level): repeat several at once
let dirty = false;
let msg = { text: '', err: false };
let undo = [], redo = [];
let ftp = Number(localStorage.getItem('wf.ftp')) || 200;

function at(path, blocks = cur.blocks) {
  let b = { blocks };
  for (const i of path) b = b.blocks[i];
  return b;
}
function parentOf(path) {
  return [path.length > 1 ? at(path.slice(0, -1)).blocks : cur.blocks, path.at(-1)];
}
/** The selected blocks' paths (one, or a run of neighbours). */
function selPaths() {
  if (!sel) return [];
  const [arr, i] = parentOf(sel);
  const n = Math.max(1, Math.min(selN, arr.length - i));
  return Array.from({ length: n }, (_, k) => [...sel.slice(0, -1), i + k]);
}
const many = () => selPaths().length > 1;
const canMore = () => { const [arr, i] = parentOf(sel); return i + selPaths().length < arr.length; };
/** Shift-click: select from the current block to this one (same level only); on a selected
 *  block it deselects it (the first or last of a run; one in the middle ends the run there). */
function extendTo(path) {
  if (!sel || path.length !== sel.length || path.slice(0, -1).join('.') !== sel.slice(0, -1).join('.')) return false;
  const s0 = sel.at(-1), s1 = s0 + selPaths().length - 1, p = path.at(-1);
  if (p >= s0 && p <= s1) { // already selected: take it out again (the run stays one piece)
    if (s0 === s1) { sel = null; selN = 1; }
    else if (p === s0) { sel = [...sel.slice(0, -1), s0 + 1]; selN = s1 - s0; }
    else selN = p - s0; // the last one, or one in the middle: the run ends before it
    return true;
  }
  const a = Math.min(s0, p), b = Math.max(s1, p);
  const lo = Math.min(a, sel.at(-1));
  sel = [...sel.slice(0, -1), lo];
  selN = b - lo + 1;
  return true;
}
/** Record the state before a change (for undo), then mark unsaved. */
function change() {
  undo.push(JSON.stringify({ blocks: cur.blocks, sel, selN, name: cur.name, description: cur.description }));
  if (undo.length > 200) undo.shift();
  redo = [];
  dirty = true;
  msg = { text: '', err: false };
}
function restore(from, to) {
  if (!from.length) return;
  to.push(JSON.stringify({ blocks: cur.blocks, sel, selN, name: cur.name, description: cur.description }));
  const s = JSON.parse(from.pop());
  Object.assign(cur, { blocks: s.blocks, name: s.name, description: s.description });
  sel = s.sel; selN = s.selN || 1;
  dirty = true;
  render();
}

// ---------- list ----------
function mini(blocks, h = 26) {
  const steps = flatten(blocks), total = totalSecs(blocks) || 1;
  const top = Math.max(1.3, ...steps.map((s) => Math.max(s.from, s.to)));
  return `<svg viewBox="0 0 300 ${h}" preserveAspectRatio="none">${steps.map((s) => {
    const x0 = (s.t0 / total) * 300, x1 = ((s.t0 + s.dur) / total) * 300;
    const y = (f) => h - (f / top) * h;
    return `<polygon points="${x0},${h} ${x0},${y(s.from)} ${x1},${y(s.to)} ${x1},${h}" fill="${zoneOf((s.from + s.to) / 2).color}"/>`;
  }).join('')}</svg>`;
}

// ---------- training plan (server only): a workout per day; the app offers today's first ----------
let plan = [];
const today = () => new Date(Date.now() - new Date().getTimezoneOffset() * 60000).toISOString().slice(0, 10);
async function loadPlan() {
  if (store.mode !== 'server') return;
  try { plan = await store.req('GET', `api/plan?from=${today()}&days=28`) || []; } catch { plan = []; }
  renderList();
}
function planHtml() {
  if (!plan.length) return '';
  const day = (d) => d === today() ? 'Today' : new Date(d + 'T12:00').toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' });
  return `<div class="group">Coming up</div>${plan.map((p) => `<div class="planrow"><span class="d">${day(p.day)}</span>
    <button class="pn" data-id="${esc(p.workout)}">${esc(p.name)}</button><button class="x" data-unplan="${p.id}" title="Take it out of the plan">×</button></div>`).join('')}`;
}
const planBtn = () => (store.mode === 'server' && cur.id && all.some((w) => w.id === cur.id)
  ? `<span class="planit"><input type="date" id="pday" value="${today()}" min="${today()}"><button class="btn" id="plan">Add to plan</button></span>` : '');
function wirePlan() {
  if (!$('plan')) return;
  $('plan').onclick = async () => {
    try {
      await store.req('POST', 'api/plan', { day: $('pday').value, workout: cur.id });
      msg = { text: `In your plan for ${$('pday').value}. WattForge offers it first that day.`, err: false };
    } catch (e) { msg = { text: e.message, err: true }; }
    await loadPlan();
    render();
  };
}

function renderList() {
  const byName = (a, b) => a.name.localeCompare(b.name);
  const item = (w) => `
    <button class="item ${cur && cur.id === w.id ? 'on' : ''}" data-id="${esc(w.id)}">
      ${store.mode === 'server' ? `<span class="star ${w.fav ? 'on' : ''}" aria-label="${w.fav ? 'Favourite' : ''}">${w.fav ? '★' : '☆'}</span>` : ''}
      <div class="n">${esc(w.name)}${w.public && w.mine ? '<span class="tag">PUBLIC</span>' : ''}</div>
      <div class="m">${fmt(totalSecs(w.blocks))}${w.mine ? '' : ` · <span class="by">by ${esc(w.owner)}</span>`}</div>${mini(w.blocks)}
    </button>`;
  const group = (title, list) => list.length ? `<div class="group">${title}</div>${list.sort(byName).map(item).join('')}` : '';
  const unsaved = cur && !all.some((w) => w.id === cur.id)
    ? `<button class="item on"><div class="n">${esc(cur.name || 'New workout')}<span class="tag">NOT SAVED</span></div><div class="m">${fmt(totalSecs(cur.blocks))}</div>${mini(cur.blocks)}</button>` : '';
  const html = store.mode === 'server'
    ? group('Favourites', all.filter((w) => w.fav)) + group('Yours', all.filter((w) => w.mine && !w.fav))
      + group('From other riders', all.filter((w) => !w.mine && !w.fav))
    : [...all].sort(byName).map(item).join('');
  $('list').innerHTML = planHtml() + (unsaved + html || '<div class="item"><div class="m">No workouts yet.</div></div>');
  document.querySelectorAll('.item[data-id], .pn[data-id]').forEach((b) => { b.onclick = () => open(b.dataset.id); });
  document.querySelectorAll('[data-unplan]').forEach((b) => { b.onclick = async () => { await store.req('DELETE', `api/plan/${b.dataset.unplan}`); loadPlan(); }; });
}

function open(id) {
  if (dirty && !confirm('Leave without saving your changes?')) return;
  const w = all.find((x) => x.id === id);
  if (!w) return;
  cur = clone(w);
  sel = null; dirty = false; undo = []; redo = [];
  msg = { text: '', err: false };
  render();
}

function newWorkout(from) {
  if (dirty && !confirm('Leave without saving your changes?')) return;
  cur = from || {
    id: '', name: 'New workout', description: '', mine: true, public: false,
    blocks: [{ type: 'ramp', dur: 300, from: 0.45, to: 0.7 }, { type: 'steady', dur: 600, level: 0.85 }, { type: 'ramp', dur: 300, from: 0.65, to: 0.45 }],
  };
  sel = null; dirty = true; undo = []; redo = [];
  render();
  const t = document.querySelector('.title input');
  if (t && !from) { t.focus(); t.select(); }
}

// ---------- the profile chart ----------
const VW = 1000, VH = 300;
let geo = null; // {total, top, steps} of the last render

function chartShell() {
  return `<div class="chart" id="chart"><svg id="svg" viewBox="0 0 ${VW} ${VH}" preserveAspectRatio="none"></svg><div id="overlay"></div></div>
    <div class="tl" id="tl"></div>`;
}

/** Redraw the profile inside the existing chart (keeps the svg, so a drag keeps its pointer). */
function drawChart() {
  const steps = flatten(cur.blocks), total = Math.max(totalSecs(cur.blocks), 1);
  const top = Math.max(1.4, ...steps.map((s) => Math.max(s.from, s.to)) ) * 1.08;
  geo = { total, top, steps };
  const x = (t) => (t / total) * VW, y = (f) => VH - (f / top) * VH;
  const selKeys = selPaths().map((p) => p.join('.'));
  const selKey = selKeys.length ? selKeys[0] : null;
  const tmpl = (p) => p.filter((v, i) => p[i - 1] !== 'r' && v !== 'r').join('.'); // drop the repeat round
  let defs = '', body = '';
  steps.forEach((s, i) => {
    const key = tmpl(s.path);
    const on = selKeys.some((k) => key === k || key.startsWith(k + '.'));
    let fill = zoneOf(s.from).color;
    if (s.from !== s.to) {
      defs += `<linearGradient id="g${i}"><stop offset="0" stop-color="${zoneOf(s.from).color}"/><stop offset="1" stop-color="${zoneOf(s.to).color}"/></linearGradient>`;
      fill = `url(#g${i})`;
    }
    const x0 = x(s.t0), x1 = x(s.t0 + s.dur);
    body += `<polygon points="${x0},${VH} ${x0},${y(s.from)} ${x1},${y(s.to)} ${x1},${VH}" fill="${fill}" opacity="${selKey === null || on ? 1 : 0.45}"
      ${on ? 'style="stroke:var(--sel)" stroke-width="2" vector-effect="non-scaling-stroke"' : ''}/>`;
    body += `<line x1="${x1}" x2="${x1}" y1="0" y2="${VH}" style="stroke:var(--s1)" stroke-width="1" vector-effect="non-scaling-stroke"/>`;
  });
  const grid = [0.5, 0.75, 1, 1.25, 1.5, 2].filter((f) => f < top).map((f) =>
    `<line x1="0" x2="${VW}" y1="${y(f)}" y2="${y(f)}" style="stroke:var(${f === 1 ? '--grid2' : '--grid'})" stroke-dasharray="${f === 1 ? '' : '4 6'}" vector-effect="non-scaling-stroke"/>`).join('');
  const axis = [0.5, 1, 1.5, 2].filter((f) => f < top).map((f) =>
    `<div class="axis" style="top:calc(${(y(f) / VH) * 100}% - 15px)">${pct(f)} % · ${Math.round(f * ftp)} W</div>`).join('');
  // repeat brackets (top level and nested), as HTML labels so the text isn't stretched
  const brackets = [];
  const walk = (blocks, t0, path) => {
    let t = t0;
    blocks.forEach((b, i) => {
      const p = [...path, i];
      if (b.type === 'repeat') {
        const len = totalSecs(b.blocks) * b.count;
        brackets.push({ t0: t, t1: t + len, label: `${b.count}×`, key: p.join('.'), depth: path.length });
        walk(b.blocks, t, p);
        t += len;
      } else t += b.dur;
    });
  };
  walk(cur.blocks, 0, []);
  const labels = brackets.map((b) => `<button class="rep" data-path="${b.key}" style="position:absolute;left:${(b.t0 / total) * 100}%;width:${((b.t1 - b.t0) / total) * 100}%;
    top:${4 + b.depth * 24}px;height:22px;border-top:2px solid ${selKeys.includes(b.key) ? 'var(--accent)' : 'var(--grid2)'};
    font:600 13px PlexMono;color:${selKeys.includes(b.key) ? 'var(--accent)' : 'var(--text)'};text-align:left;padding-left:4px">${b.label}</button>`).join('');
  $('svg').innerHTML = `<defs>${defs}</defs>${grid}${body}`;
  $('overlay').innerHTML = `${axis}${labels}<div class="hint">${many() ? 'Shift-click (or "Select the next one too") to add blocks' : sel ? 'Drag up/down: level · drag the right edge: length · Shift-click: select several' : 'Tap a block to change it'}</div>`;
  $('tl').innerHTML = `<span>0:00</span><span>${fmt(total / 2)}</span><span>${fmt(total)}</span>`;
  $('overlay').querySelectorAll('.rep').forEach((b) => {
    b.onpointerdown = (e) => e.stopPropagation();
    b.onclick = (e) => { const p = b.dataset.path.split('.').map(Number); if (!(e.shiftKey && extendTo(p))) { sel = p; selN = 1; } render(); };
  });
}

function wireChart() {
  const svg = $('svg');
  if (!svg) return;
  svg.onpointerdown = (e) => {
    const r = svg.getBoundingClientRect();
    const t = ((e.clientX - r.left) / r.width) * geo.total;
    const s = geo.steps.find((st) => t >= st.t0 && t < st.t0 + st.dur) || geo.steps.at(-1);
    if (!s) return;
    const path = s.path.filter((v, i) => v !== 'r' && s.path[i - 1] !== 'r');
    const b = at(path);
    const xEnd = r.left + ((s.t0 + s.dur) / geo.total) * r.width;
    if (e.shiftKey && extendTo(path)) return render();
    const mode = Math.abs(e.clientX - xEnd) < 14 ? 'dur'
      : b.type === 'ramp' ? (t < s.t0 + s.dur / 2 ? 'from' : 'to') : 'level';
    sel = path; selN = 1;
    const start = { x: e.clientX, y: e.clientY, b: clone(b), secPerPx: geo.total / r.width, fPerPx: geo.top / r.height };
    let moved = false;
    svg.setPointerCapture(e.pointerId);
    svg.onpointermove = (ev) => {
      const dx = ev.clientX - start.x, dy = ev.clientY - start.y;
      if (!moved && Math.hypot(dx, dy) < 4) return;
      if (!moved) { change(); moved = true; }
      const blk = at(path);
      if (mode === 'dur') {
        const snap = start.b.dur + dx * start.secPerPx > 300 ? 15 : 5;
        blk.dur = Math.max(5, Math.round((start.b.dur + dx * start.secPerPx) / snap) * snap);
      } else {
        const v = (f) => Math.min(2.5, Math.max(0.1, Math.round((f - dy * start.fPerPx) * 100) / 100));
        if (mode === 'level') blk.level = v(start.b.level);
        else blk[mode] = v(start.b[mode]);
      }
      render(true);
    };
    svg.onpointerup = svg.onpointercancel = () => { svg.onpointermove = null; render(); };
    render(true);
  };
}

// ---------- inspector ----------
function wattHint(f) { return `${Math.round(f * ftp)} W`; }

function renderInspector() {
  if (!sel) return `<div class="msg">Tap a block in the profile to change it, or add one.</div>`;
  if (many()) {
    const bs = selPaths().map((p) => at(p));
    return `<div class="insp">
      <span class="label">Selected</span><div class="vals"><span class="u">${bs.length} blocks · ${fmt(totalSecs(bs))}</span></div>
      <span class="label">Repeat</span><div class="vals"><button class="btn sm" data-act="repeat">Repeat these ${bs.length}</button><span class="u">They go round together: ${bs.map((x) => x.type === 'repeat' ? 'a repeat' : x.type).join(', ')}, then again.</span></div>
    </div>`;
  }
  const b = at(sel);
  const timeField = (key, label) => `<div class="field"><span class="label">${label}</span>
      <button class="step" data-nudge="${key}" data-d="-15">−</button><input data-time="${key}" value="${fmt(b[key])}"><button class="step" data-nudge="${key}" data-d="15">+</button></div>`;
  const lvl = (key, label) => `<div class="field"><span class="label">${label}</span><input data-level="${key}" value="${pct(b[key])}" inputmode="numeric"><span class="u">%</span><span class="w">${wattHint(b[key])}</span></div>`;
  const zones = (key) => `<div class="zones">${ZONES.map((z) => `<button style="--c:${z.color}" class="${zoneOf(b[key]).key === z.key ? 'on' : ''}" data-zone="${z.key}" data-key="${key}"><i></i>${z.name}</button>`).join('')}</div>`;
  if (b.type === 'repeat') {
    return `<div class="insp">
      <span class="label">Repeat</span><div class="vals"><div class="field"><button class="step" data-count="-1">−</button><input data-countv value="${b.count}" inputmode="numeric"><button class="step" data-count="1">+</button><span class="u">times</span></div>
        <span class="u">${fmt(totalSecs(b.blocks))} each · ${fmt(totalSecs(b.blocks) * b.count)} in all</span></div>
      <span class="label">Blocks</span><div class="vals"><button class="btn sm" data-act="pull">Take in the next block</button><button class="btn sm" data-act="push" ${b.blocks.length < 2 ? 'disabled' : ''}>Put the last block out</button><button class="btn sm" data-act="unwrap">Undo the repeat</button></div>
    </div>`;
  }
  const first = (b.text || [])[0];
  const extras = `<span class="label">Extras</span><div class="vals">
      <div class="field"><span class="label">Cadence</span><input data-cad value="${b.cadence || ''}" placeholder="any" inputmode="numeric" style="width:4em"><span class="u">rpm</span></div>
      <label class="field"><input type="checkbox" data-free ${b.free ? 'checked' : ''}> <span class="u">ERG off: the rider sets the effort (sprints)</span></label></div>
    <span class="label">Message</span><div class="vals"><div class="field" style="flex:1"><input data-msg value="${esc(first ? first.msg : '')}" placeholder="Shown on screen during this block, e.g. “Stay seated”" style="flex:1;min-width:260px;text-align:left"></div>
      <div class="field"><span class="u">after</span><input data-msgat value="${first ? first.at : 0}" inputmode="numeric" style="width:3.5em"><span class="u">s</span></div>
      ${(b.text || []).length > 1 ? `<span class="u">+ ${b.text.length - 1} more from the imported file</span>` : ''}</div>`;
  if (b.type === 'ramp') {
    return `<div class="insp">
      <span class="label">Ramp</span><div class="vals">${timeField('dur', 'Length')}${lvl('from', 'From')}${lvl('to', 'To')}</div>
      <span class="label">End colour</span>${zones('to')}
      <span class="label">Make it</span><div class="vals"><button class="btn sm" data-act="tosteady">Steady instead</button></div>
      ${extras}
    </div>`;
  }
  return `<div class="insp">
    <span class="label">Effort</span>${zones('level')}
    <span class="label">Steady</span><div class="vals">${timeField('dur', 'Length')}${lvl('level', 'Level')}</div>
    <span class="label">Make it</span><div class="vals"><button class="btn sm" data-act="toramp">A ramp instead</button></div>
    ${extras}
  </div>`;
}

function wireInspector() {
  const main = $('main');
  main.querySelectorAll('[data-zone]').forEach((btn) => {
    btn.onclick = () => { change(); at(sel)[btn.dataset.key] = ZONES.find((z) => z.key === btn.dataset.zone).def; render(); };
  });
  main.querySelectorAll('[data-time]').forEach((inp) => {
    inp.onchange = () => {
      const v = parseTime(inp.value);
      if (v >= 1) { change(); at(sel)[inp.dataset.time] = v; }
      render();
    };
  });
  main.querySelectorAll('[data-nudge]').forEach((btn) => {
    btn.onclick = () => { change(); const b = at(sel); b[btn.dataset.nudge] = Math.max(5, b[btn.dataset.nudge] + Number(btn.dataset.d)); render(); };
  });
  main.querySelectorAll('[data-level]').forEach((inp) => {
    inp.onchange = () => {
      const v = Number(inp.value);
      if (v > 0 && v <= 300) { change(); at(sel)[inp.dataset.level] = Math.round(v) / 100; }
      render();
    };
  });
  main.querySelectorAll('[data-count]').forEach((btn) => {
    btn.onclick = () => { change(); const b = at(sel); b.count = Math.max(1, Math.min(99, b.count + Number(btn.dataset.count))); render(); };
  });
  const cad = main.querySelector('[data-cad]');
  if (cad) cad.onchange = () => {
    const v = Math.round(Number(cad.value));
    change();
    if (v >= 30 && v <= 200) at(sel).cadence = v; else delete at(sel).cadence;
    render();
  };
  const fr = main.querySelector('[data-free]');
  if (fr) fr.onchange = () => { change(); if (fr.checked) at(sel).free = true; else delete at(sel).free; render(); };
  const msg = main.querySelector('[data-msg]'), msgAt = main.querySelector('[data-msgat]');
  const setMsg = () => {
    const b = at(sel), text = msg.value.trim(), t = Math.max(0, Math.round(Number(msgAt.value) || 0));
    change();
    const rest = (b.text || []).slice(1);
    b.text = text ? [{ at: t, msg: text }, ...rest] : rest;
    if (!b.text.length) delete b.text;
    render();
  };
  if (msg) { msg.onchange = setMsg; msgAt.onchange = setMsg; }
  const cv = main.querySelector('[data-countv]');
  if (cv) cv.onchange = () => { const n = Math.round(Number(cv.value)); if (n >= 1 && n <= 99) { change(); at(sel).count = n; } render(); };
  main.querySelectorAll('[data-act]').forEach((btn) => { btn.onclick = () => ACT[btn.dataset.act](); });
}

// ---------- block actions ----------
function insert(block) {
  change();
  if (!sel) { cur.blocks.push(block); sel = [cur.blocks.length - 1]; }
  else {
    const target = at(sel);
    if (target.type === 'repeat' && !many()) { target.blocks.push(block); sel = [...sel, target.blocks.length - 1]; }
    else { const [arr] = parentOf(sel); const i = selPaths().at(-1).at(-1); arr.splice(i + 1, 0, block); sel = [...sel.slice(0, -1), i + 1]; }
  }
  selN = 1;
  render();
}

const ACT = {
  addSteady: () => insert({ type: 'steady', dur: 300, level: sel && at(sel).type === 'steady' ? at(sel).level : 0.65 }),
  addRamp: () => insert({ type: 'ramp', dur: 300, from: 0.5, to: 0.8 }),
  repeat: () => { // the selected block(s) go round together
    if (!sel) return;
    change();
    const [arr, i] = parentOf(sel);
    const n = selPaths().length;
    arr.splice(i, n, { type: 'repeat', count: 3, blocks: arr.slice(i, i + n) });
    selN = 1;
    render();
  },
  more: () => { // touch: select the next block too
    if (!sel) return;
    const [arr, i] = parentOf(sel);
    if (i + selPaths().length < arr.length) { selN = selPaths().length + 1; render(); }
  },
  pull: () => { // repeat selected: take the block after it in
    const [arr, i] = parentOf(sel);
    if (i + 1 >= arr.length) return;
    change();
    arr[i].blocks.push(arr.splice(i + 1, 1)[0]);
    render();
  },
  push: () => {
    const [arr, i] = parentOf(sel);
    if (arr[i].blocks.length < 2) return;
    change();
    arr.splice(i + 1, 0, arr[i].blocks.pop());
    render();
  },
  unwrap: () => {
    change();
    const [arr, i] = parentOf(sel);
    arr.splice(i, 1, ...arr[i].blocks);
    render();
  },
  toramp: () => { change(); const b = at(sel); const { dur, level } = b; delete b.level; Object.assign(b, { type: 'ramp', dur, from: Math.max(0.3, level - 0.15), to: level }); render(); },
  duplicate: () => { // the copy goes right after (several: as a run, selected)
    if (!sel) return;
    change();
    const [arr, i] = parentOf(sel);
    const n = selPaths().length;
    arr.splice(i + n, 0, ...clone(arr.slice(i, i + n)));
    sel = [...sel.slice(0, -1), i + n];
    render();
  },
  left: () => move(-1),
  right: () => move(1),
  remove: () => {
    if (!sel) return;
    change();
    const [arr, i] = parentOf(sel);
    arr.splice(i, selPaths().length);
    selN = 1;
    // an emptied repeat goes too
    if (sel.length > 1 && !arr.length) { const [pa, pi] = parentOf(sel.slice(0, -1)); pa.splice(pi, 1); sel = null; }
    else sel = arr.length ? [...sel.slice(0, -1), Math.min(i, arr.length - 1)] : null;
    render();
  },
};
ACT.tosteady = () => { // ramp -> steady at its average
 change(); const b = at(sel); const dur = b.dur, lv = Math.round(((b.from + b.to) / 2) * 100) / 100; delete b.from; delete b.to; Object.assign(b, { type: 'steady', dur, level: lv }); render(); };

function move(d) {
  if (!sel || many()) return;
  const [arr, i] = parentOf(sel);
  const j = i + d;
  if (j < 0 || j >= arr.length) return;
  change();
  [arr[i], arr[j]] = [arr[j], arr[i]];
  sel = [...sel.slice(0, -1), j];
  render();
}

// ---------- save / export / delete ----------
async function save() {
  const errs = validate(cur);
  if (errs.length) { msg = { text: errs.join(' '), err: true }; return render(); }
  try {
    setSync('Saving…');
    const saved = await store.save(cur);
    all = all.filter((w) => w.id !== saved.id).concat([clone(saved)]);
    cur = { ...cur, ...clone(saved) };
    dirty = false;
    msg = { text: store.mode === 'server' ? `Saved.${cur.fav ? '' : ' Star it (☆) to have it at the top of WattForge\'s list.'}` : 'Saved in this browser.', err: false };
    showSync();
  } catch (e) {
    msg = { text: `Couldn't save: ${e.message}`, err: true };
    setSync('Not saved', 'err');
  }
  render();
}

async function toggleFav() {
  if (!cur.id) return;
  const on = !cur.fav;
  try {
    await store.fav(cur.id, on);
    cur.fav = on;
    const w = all.find((x) => x.id === cur.id);
    if (w) w.fav = on;
    showSync();
    msg = { text: on ? 'Starred: it shows at the top of WattForge\'s list.' : 'Not a favourite any more.', err: false };
  } catch (e) { msg = { text: `Couldn't change the star: ${e.message}`, err: true }; }
  render();
}

async function copyIt() {
  if (dirty && !confirm('Leave without saving your changes?')) return;
  try {
    const w = await store.copy(cur.id);
    all.push(clone(w));
    cur = clone(w); sel = null; dirty = false; undo = []; redo = [];
    showSync();
    msg = { text: 'This is your own copy: change it as you like.', err: false };
  } catch (e) { msg = { text: `Couldn't copy: ${e.message}`, err: true }; }
  render();
}

function exportZwo() {
  const blob = new Blob([toZwo(cur)], { type: 'application/xml' });
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = `${slug(cur.name)}.zwo`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 2000);
}

async function del() {
  if (!cur.id || !all.some((w) => w.id === cur.id)) { cur = null; dirty = false; return render(); }
  if (!confirm(`Delete "${cur.name}"? This can't be undone.`)) return;
  try {
    await store.remove(cur.id);
    all = all.filter((w) => w.id !== cur.id);
    cur = null; sel = null; dirty = false;
  } catch (e) { msg = { text: `Couldn't delete: ${e.message}`, err: true }; }
  render();
}

// ---------- main view ----------
function totals() {
  const steps = flatten(cur.blocks);
  const dur = steps.reduce((a, s) => a + s.dur, 0) || 1;
  const avg = steps.reduce((a, s) => a + ((s.from + s.to) / 2) * s.dur, 0) / dur;
  // ramps: mean of the square over the ramp
  const sq = steps.reduce((a, s) => a + ((s.from ** 2 + s.from * s.to + s.to ** 2) / 3) * s.dur, 0);
  return { dur, avg, kj: (avg * ftp * dur) / 1000, load: (sq / 3600) * 100 };
}

function render(chartOnly = false) {
  if (document.querySelector('.app').classList.contains('dash')) return renderList(); // the dashboard owns <main>
  if (!cur) {
    $('main').innerHTML = `<div class="empty"><h2>Workouts</h2>
      Pick a workout on the left, make a new one, or import a <span class="mono">.zwo</span>, <span class="mono">.erg</span> or <span class="mono">.mrc</span> file.
      ${store.mode === 'server' ? 'Everything here syncs to WattForge.' : 'This page is running without a server, so workouts are kept in this browser only. Export them as .zwo to move them.'}</div>`;
    renderList();
    return;
  }
  if (chartOnly && $('svg')) { // during a drag: no rebuild of the chart element itself
    drawChart();
    $('insp').innerHTML = renderInspector();
    wireInspector();
    $('tot').innerHTML = totalsHtml();
    wireTotals();
    return;
  }
  if (cur.mine === false) return renderReadOnly();
  $('main').innerHTML = `
    <div class="title"><input value="${esc(cur.name)}" aria-label="Name" maxlength="60">
      <button class="btn" id="undo" ${undo.length ? '' : 'disabled'} aria-label="Undo">↶</button><button class="btn" id="redo" ${redo.length ? '' : 'disabled'} aria-label="Redo">↷</button></div>
    <textarea class="desc" rows="1" placeholder="Notes (optional)">${esc(cur.description || '')}</textarea>
    <div id="chartwrap">${chartShell()}</div>
    <div class="tools">
      <button class="btn sm" data-act="addSteady">+ Steady</button><button class="btn sm" data-act="addRamp">+ Ramp</button>
      <button class="btn sm" data-act="more" ${sel && canMore() ? '' : 'disabled'}>Select the next one too</button>
      <button class="btn sm" data-act="repeat" ${sel && (many() || at(sel).type !== 'repeat') ? '' : 'disabled'}>${many() ? `Repeat these ${selPaths().length}` : 'Repeat it'}</button>
      <button class="btn sm" data-act="duplicate" ${sel ? '' : 'disabled'}>Duplicate</button>
      <button class="btn sm" data-act="left" ${sel && !many() ? '' : 'disabled'} aria-label="Move left">←</button><button class="btn sm" data-act="right" ${sel && !many() ? '' : 'disabled'} aria-label="Move right">→</button>
      <span class="sp"></span><button class="btn sm danger" data-act="remove" ${sel ? '' : 'disabled'}>${many() ? `Remove these ${selPaths().length}` : 'Remove block'}</button>
    </div>
    <div id="insp">${renderInspector()}</div>
    <div class="totals" id="tot">${totalsHtml()}</div>
    <div class="msg ${msg.err ? 'err' : ''}">${esc(msg.text)}</div>`;
  const name = $('main').querySelector('.title input');
  name.oninput = () => { if (!dirty) change(); cur.name = name.value; dirty = true; renderList(); };
  const desc = $('main').querySelector('.desc');
  desc.oninput = () => { cur.description = desc.value; dirty = true; };
  $('undo').onclick = () => restore(undo, redo);
  $('redo').onclick = () => restore(redo, undo);
  $('main').querySelectorAll('.tools [data-act]').forEach((b) => { b.onclick = () => ACT[b.dataset.act](); });
  drawChart();
  wireInspector();
  wireChart();
  wireTotals();
  renderList();
}

function statsHtml() {
  const t = totals();
  return `<div><b>${fmt(t.dur)}</b><span>long</span></div><div><b>${pct(t.avg)} %</b><span>average</span></div>
    <div><b>${Math.round(t.kj)}</b><span>kJ at ${ftp} W</span></div><div><b>${Math.round(t.load)}</b><span>load</span></div>`;
}
const starBtn = () => (store.mode === 'server' && cur.id
  ? `<button class="btn starbtn ${cur.fav ? 'on' : ''}" id="fav">${cur.fav ? '★ Favourite' : '☆ Star'}</button>` : '');
function totalsHtml() {
  return `${statsHtml()}<span class="sp"></span>
    ${store.mode === 'server' ? `<label class="share"><input type="checkbox" id="pub" ${cur.public ? 'checked' : ''}> Other riders can use it</label>` : ''}
    ${starBtn()}${planBtn()}<button class="btn" id="exp">Export .zwo</button><button class="btn danger" id="del">Delete</button>
    <button class="btn primary" id="save" ${dirty ? '' : 'disabled'}>${dirty ? 'Save' : 'Saved'}</button>`;
}
function wireTotals() {
  $('exp').onclick = exportZwo;
  wirePlan();
  $('del').onclick = del;
  $('save').onclick = save;
  if ($('fav')) $('fav').onclick = toggleFav;
  if ($('pub')) $('pub').onchange = () => { change(); cur.public = $('pub').checked; render(); };
}

/** Someone else's public workout: look, star, copy, export; only the author changes it. */
function renderReadOnly() {
  sel = null;
  $('main').innerHTML = `
    <div class="title"><h2>${esc(cur.name)}</h2></div>
    <p class="ro">By ${esc(cur.owner)}${cur.description ? ` · ${esc(cur.description)}` : ''}</p>
    <div id="chartwrap">${chartShell()}</div>
    <div class="totals" id="tot">${statsHtml()}<span class="sp"></span>${starBtn()}${planBtn()}
      <button class="btn" id="exp">Export .zwo</button><button class="btn primary" id="copy">Make my own copy</button></div>
    <div class="msg ${msg.err ? 'err' : ''}">${esc(msg.text) || 'Only its author can change it; a copy is yours to edit.'}</div>`;
  drawChart();
  $('overlay').querySelector('.hint')?.remove();
  $('exp').onclick = exportZwo;
  $('copy').onclick = copyIt;
  wirePlan();
  if ($('fav')) $('fav').onclick = toggleFav;
  renderList();
}

// ---------- import ----------
$('import').onclick = () => $('file').click();
$('file').onchange = async () => {
  const notes = [];
  let last = null;
  for (const f of $('file').files) {
    try {
      const w = importFile(f.name, await f.text(), { ftp, parseXml: (t) => new DOMParser().parseFromString(t, 'application/xml') });
      last = await store.save({ id: '', name: w.name, description: w.description, blocks: w.blocks, public: false });
      all.push(clone(last));
      notes.push(`Imported "${w.name}".`, ...w.notes);
    } catch (e) {
      notes.push(`${f.name}: ${e.message}`);
    }
  }
  $('file').value = '';
  if (last) { cur = clone(last); sel = null; dirty = false; undo = []; redo = []; }
  msg = { text: notes.join(' '), err: !last };
  render();
};

// ---------- keys ----------
addEventListener('keydown', (e) => {
  const typing = /INPUT|TEXTAREA/.test(document.activeElement?.tagName);
  if ((e.ctrlKey || e.metaKey) && e.key === 's') { e.preventDefault(); if (cur && dirty) save(); return; }
  if (typing || !cur) return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); e.shiftKey ? restore(redo, undo) : restore(undo, redo); }
  else if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); ACT.remove(); }
  else if (e.key === 'Escape') { sel = null; render(); }
});
addEventListener('beforeunload', (e) => { if (dirty) e.preventDefault(); });

// ---------- go ----------
$('ftp').value = ftp;
$('ftp').onchange = () => {
  const v = Math.round(Number($('ftp').value));
  if (v >= 50 && v <= 600) { ftp = v; localStorage.setItem('wf.ftp', String(v)); }
  $('ftp').value = ftp;
  render();
};
$('new').onclick = () => newWorkout();

function showSync() {
  if (store.mode === 'server' && !showSync.planned) { showSync.planned = true; loadPlan(); }
  setSync(store.mode === 'server' ? `${all.filter((w) => w.mine).length} yours · ${all.filter((w) => w.fav).length} starred` : 'This browser only', store.mode === 'server' ? 'ok' : '');
  $('me').hidden = !store.me;
  if (store.me) $('me').textContent = `${store.me.display || store.me.name} ▾`;
}
$('me').onclick = () => account();
// light / dark (the choice is kept in this browser; light by default)
const SUN = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2.2M12 19.3v2.2M2.5 12h2.2M19.3 12h2.2M5.3 5.3l1.6 1.6M17.1 17.1l1.6 1.6M5.3 18.7l1.6-1.6M17.1 6.9l1.6-1.6"/></svg>';
const MOON = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"><path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/></svg>';
function showTheme() {
  const dark = document.documentElement.dataset.theme === 'dark';
  $('theme').innerHTML = dark ? SUN : MOON;
  $('theme').title = dark ? 'Light theme' : 'Dark theme';
}
$('theme').onclick = () => {
  const dark = document.documentElement.dataset.theme !== 'dark';
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
  localStorage.setItem('wf.theme', dark ? 'dark' : 'light');
  showTheme();
};
showTheme();
// An invite link opened in a tab that already shows this page: start over with it.
addEventListener('hashchange', () => { if (location.hash.includes('join=')) location.reload(); else route(); });

// ---------- pages: the dashboard (#, #ride=<id>) and the workouts (#workouts, #workouts=<id>) ----------
function route() {
  const h = location.hash.slice(1);
  const dash = store.mode === 'server' && !!store.me && !h.startsWith('workouts');
  const tog = dash && h === 'together';
  document.querySelector('.app').classList.toggle('dash', dash);
  $('nav').hidden = store.mode !== 'server' || !store.me;
  $('nav').querySelectorAll('a').forEach((a) => a.classList.toggle('on', a.dataset.v === (tog ? 'together' : dash ? 'dash' : 'workouts')));
  if (tog) return together($('main'), { req: store.req.bind(store), me: store.me });
  if (dash) return dashboard($('main'), { req: store.req.bind(store), me: store.me, ftp, rideId: new URLSearchParams(h).get('ride') });
  const id = h.startsWith('workouts=') ? decodeURIComponent(h.slice(9)) : null;
  if (id && all.some((w) => w.id === id) && (!cur || cur.id !== id)) return open(id);
  render();
}
$('acctdlg').onclick = (e) => { if (e.target === $('acctdlg')) $('acctdlg').hidden = true; };

// ---------- account dialog ----------
const when = (iso) => new Date(iso).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
const hms = (s) => (s == null ? '--' : fmt(s));
async function account(note = '') {
  const [devices, rides, invites] = await Promise.all([
    store.req('GET', 'api/devices'), store.req('GET', 'api/rides'),
    store.me.admin ? store.req('GET', 'api/invites') : Promise.resolve(null),
  ]).catch((e) => { alert(e.message); return [[], [], null]; });
  const link = (code) => `${location.origin}${location.pathname}#join=${code}`;
  $('acct').innerHTML = `
    <div class="title"><h2>${esc(store.me.display || store.me.name)}</h2><button class="btn sm" id="aclose">Close</button></div>
    ${note}
    <section><h4>Your name</h4>
      <p>What other riders see: on workouts you share, and when you ride together. You still sign in as <b>${esc(store.me.name)}</b>.</p>
      <form id="dnform" class="rowx"><input id="dname" maxlength="40" placeholder="${esc(store.me.name)}" value="${esc(store.me.display && store.me.display !== store.me.name ? store.me.display : '')}">
        <button class="btn sm">Save</button></form></section>
    <section><h4>Connect WattForge</h4>
      <p>In WattForge: Settings → Your workouts → Connect. Type this server's address, then the code below.</p>
      <div id="pairbox"><button class="btn primary" id="pair">Show a code</button></div></section>
    <section><h4>Connected apps</h4>${devices.map((d) => `<div class="rowx"><div class="tx">${esc(d.label)}<small>connected ${when(d.created)} · last seen ${when(d.used)}</small></div>
      <button class="btn sm danger" data-unpair="${d.id}">Disconnect</button></div>`).join('') || '<p>None yet.</p>'}</section>
    <section><h4>Rides</h4>${rides.map((r) => `<div class="rowx"><div class="tx">${esc(r.name)}<small>${r.start ? when(r.start) : r.id} · ${hms(r.movingS)}${r.avgPower != null ? ` · ${r.avgPower} W avg` : ''}${r.kj != null ? ` · ${Math.round(r.kj)} kJ` : ''}</small></div>
      <a class="btn sm" href="api/rides/${encodeURIComponent(r.id)}.fit" download>.fit</a><button class="btn sm danger" data-ride="${esc(r.id)}">Delete</button></div>`).join('') || '<p>No rides here yet: after a ride, tap Save in WattForge.</p>'}</section>
    ${invites ? `<section><h4>Invites</h4><p>Send a link to someone to give them an account here. Each link works once.</p>
      <button class="btn" id="invite">New invite link</button>
      ${invites.map((i) => `<div class="rowx"><div class="tx">${i.usedBy ? `Used by ${esc(i.usedBy)}` : `<input class="linkbox" readonly value="${esc(link(i.code))}">`}<small>made ${when(i.created)}</small></div></div>`).join('')}</section>` : ''}
    <section><h4>Password</h4><form id="pwform" class="rowx"><input id="pwold" type="password" placeholder="Current" autocomplete="current-password">
      <input id="pwnew" type="password" placeholder="New (8+ characters)" autocomplete="new-password"><button class="btn sm">Change</button></form></section>
    <section><button class="btn" id="logout">Sign out</button></section>`;
  $('acctdlg').hidden = false;
  $('aclose').onclick = () => { $('acctdlg').hidden = true; };
  $('pair').onclick = async () => {
    const p = await store.req('POST', 'api/pair');
    $('pairbox').innerHTML = `<div class="code">${p.code.slice(0, 3)} ${p.code.slice(3)}</div><p>Works once, for the next ${Math.round(p.expires / 60)} minutes.</p>`;
  };
  $('acct').querySelectorAll('[data-unpair]').forEach((b) => { b.onclick = async () => {
    if (!confirm('Disconnect this app? It stops getting your workouts until you connect it again.')) return;
    await store.req('DELETE', `api/devices/${b.dataset.unpair}`); account();
  }; });
  $('acct').querySelectorAll('[data-ride]').forEach((b) => { b.onclick = async () => {
    if (!confirm("Delete this ride from the server? The copy on the WattForge device stays.")) return;
    await store.req('DELETE', `api/rides/${encodeURIComponent(b.dataset.ride)}`); account();
  }; });
  if ($('invite')) $('invite').onclick = async () => { await store.req('POST', 'api/invites'); account(); };
  $('dnform').onsubmit = async (e) => {
    e.preventDefault();
    try {
      store.me = { ...store.me, ...(await store.req('POST', 'api/me', { display: $('dname').value })) };
      $('me').textContent = `${store.me.display || store.me.name} ▾`;
      account('<p class="ok">Name saved.</p>');
    } catch (err) { account(`<p class="err">${esc(err.message)}</p>`); }
  };
  $('pwform').onsubmit = async (e) => {
    e.preventDefault();
    try { await store.req('POST', 'api/password', { old: $('pwold').value, new: $('pwnew').value }); account('<p class="ok">Password changed.</p>'); }
    catch (err) { account(`<p class="err">${esc(err.message)}</p>`); }
  };
  $('logout').onclick = async () => { await store.req('POST', 'api/logout'); location.reload(); };
}

await store.init();
try { all = await store.list(); } catch { all = store.local(); }
showSync();
route();
