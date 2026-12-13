// The panel above the corner: first start, start, workouts, ride menu, settings, gear, summary,
// rides. Rust says which view is open ("view" event); this page draws it.
const root = $('root');
const dark = () => document.documentElement.dataset.theme === 'dark';
const repaint = repainter(root, () => (dark() ? 'rgb(23, 18, 12)' : 'rgb(251, 250, 247)'), () => (dark() ? 'rgba(23, 18, 12, 0.996)' : 'rgba(251, 250, 247, 0.996)'));
autoFit(root);

let view = { panel: null, riding: false, out: false };
let data = null;      // panel_data
let gear = null;      // gear snapshot
let ride = null;      // latest ride snapshot
let stopArmed = false, stopTimer = null;  // Finish waits for a second tap
let discardArmed = false, discardTimer = null;  // so does Delete on the summary
let detailId = null;     // the workout shown in the details view
let summaryFrom = null;  // 'rides' when the summary was opened from the rides list (Back / after Delete)
let closeWhenSaved = null;  // ride id: Save was tapped, close the summary once it's in the account
let trace = { id: null, pts: null };  // the summary's power graph

const TRANSPORT = {
  play: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M8 5.5v13a1 1 0 0 0 1.5.86l10.5-6.5a1 1 0 0 0 0-1.72L9.5 4.64A1 1 0 0 0 8 5.5z"/></svg>',
  pause: '<svg viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="5" width="4.5" height="14" rx="1.2"/><rect x="13.5" y="5" width="4.5" height="14" rx="1.2"/></svg>',
  stop: '<svg viewBox="0 0 24 24" fill="currentColor"><rect x="5.5" y="5.5" width="13" height="13" rx="2"/></svg>',
};
let setupStep = 1;
let ftpDraft = 200;
let note = '';        // one-off message (e.g. from the Strava connect flow)
let opening = 0;      // when a connect page was last asked for (repeat taps open no extra tabs)

const ICON = {
  trainer: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="16" r="4"/><circle cx="18" cy="16" r="4"/><path d="M6 16l4-8h5l3 8M10 8l2 8M9 5h3"/></svg>',
  hr: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M12 20.5s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.6a4.3 4.3 0 0 1 7.5 2.7c0 5.6-7.5 10.2-7.5 10.2z"/></svg>',
  cad: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><circle cx="12" cy="12" r="8.5"/><path d="M12 12 L16.5 8"/></svg>',
  power: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M13.5 2 5 13.5h6L10 22l9-12h-6.2z"/></svg>',
};
const pretty = (k) => k.replace(/ctrl/i, 'Ctrl').replace(/shift/i, 'Shift').replace(/Arrow|Key/, '').split('+')
  .map((p) => `<kbd>${esc(p[0].toUpperCase() + p.slice(1))}</kbd>`).join('+');
const when = (unix) => new Date(unix * 1000).toLocaleString(undefined, { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
const btn = (act, inner, cls = 'opt', extra = '') => `<button class="${cls}" data-act="${act}" ${extra}>${inner}</button>`;
const back = (to) => `<button class="back" data-act="go" data-arg="${to}">← Back</button>`;

// ---------- views ----------

function header(title, backTo, bare = false) {
  if (bare) return `<div class="hd"><div class="t">${title}</div></div>`;
  const chips = gear && [['trainer', 'Trainer'], ['hr', 'HR']].filter(([k]) => gear[k].chosen).map(([k, label]) => {
    const l = gear[k].link;
    return `<span><i class="${l === 'ok' ? '' : l === 'lost' ? 'lost' : 'wait'}"></i>${label}</span>`;
  }).join('');
  return `<div class="hd">${backTo ? back(backTo) : ''}<div class="t">${title}</div>
    <div class="right">${chips ? `<button class="chips" data-act="go" data-arg="gear">${chips}</button>` : ''}
    ${btn('close', '✕', 'small-btn', 'aria-label="Close"')}</div></div>`;
}
const LOGO = 'Watt<span>Forge</span>';

// ---------- gear: the connection screen (tiles + a picker for the tapped one) ----------

const KINDS = {
  trainer: { title: 'Trainer', unit: 'W', key: 'power', wake: 'Pedal a few strokes to wake it' },
  hr: { title: 'Heart rate', unit: 'bpm', key: 'hr', wake: 'Put the strap on (wet the pads) or start HR broadcast on your watch' },
  cad: { title: 'Cadence', unit: 'rpm', key: 'cadence', wake: 'Spin the crank to wake the sensor' },
  power: { title: 'Power meter', unit: 'W', key: 'meter', wake: 'Spin the cranks to wake it' },
};
const TILES = ['trainer', 'hr', 'cad', 'power'];
const OPTIONAL = { hr: 'heart-rate strap', power: 'power meter' };
let nextPick = null; // a start-view tile tapped: show its devices when the gear view opens
let pick = null; // the tile whose devices are listed below the tiles
let live = {};

// 'ok' | 'wait' (connecting / lost) | 'off' (nothing chosen)
function gearState(kind) {
  const s = gear[kind];
  if (kind === 'cad' && s.fromTrainer) return gear.trainer.link === 'ok' ? 'ok' : gear.trainer.chosen ? 'wait' : 'off';
  if (!s.chosen) return 'off';
  return s.link === 'ok' ? 'ok' : 'wait';
}

function liveText(kind) {
  const v = live[KINDS[kind].key];
  return gearState(kind) === 'ok' && v != null ? String(Math.round(v)) : '–';
}

function gearTile(kind) {
  const s = gear[kind], k = KINDS[kind], state = gearState(kind);
  const fromTrainer = kind === 'cad' && s.fromTrainer;
  let name, status;
  if (state === 'ok') { name = fromTrainer ? 'From the trainer' : s.chosen.name; status = '✓ Connected'; }
  else if (state === 'wait') {
    name = fromTrainer ? 'From the trainer' : s.chosen.name;
    status = `<span class="spin"></span>${s.link === 'lost' || (fromTrainer && gear.trainer.link === 'lost') ? 'Reconnecting…' : 'Connecting…'}`;
  } else {
    name = s.found.length ? `${s.found.length} found` : kind === 'trainer' ? 'Not connected' : 'Optional';
    status = s.found.length ? 'Tap to pick yours' : 'Tap to find';
  }
  return `<button class="tile ${state}${pick === kind ? ' picked' : ''}" data-act="pick" data-arg="${kind}">
    <div class="tt"><span class="ti">${ICON[kind]}</span>${k.title}</div>
    <div class="tv num"><span id="lv-${kind}">${liveText(kind)}</span><small>${k.unit}</small></div>
    <div class="tn">${esc(name)}</div><div class="ts">${status}</div></button>`;
}

function gearPicker(kind) {
  const s = gear[kind], k = KINDS[kind];
  const fromTrainer = kind === 'cad' && s.fromTrainer;
  let hint, found = '';
  if (fromTrainer) {
    hint = gear.trainer.link === 'ok' ? 'Your trainer measures cadence: nothing to do.' : 'Comes from the trainer: back when the trainer is.';
    found = btn('cad', 'Use a separate sensor instead', 'link', 'data-arg="sensor"');
  } else {
    if (!s.chosen) hint = gear.searching ? `<span class="spin"></span>${k.wake}. Tap it when it shows up.` : 'Not set up';
    else if (s.link === 'ok') hint = s.found.length > 1 ? 'Connected. Not yours? Tap the right one.' : 'Connected.';
    else if (s.link === 'lost') hint = '<span class="spin"></span>Lost the connection, trying again… Is it awake? Tap it to retry now.';
    else hint = `<span class="spin"></span>Connecting… ${k.wake}.`;
    found = s.found.map((f) => {
      const sel = s.chosen && s.chosen.id === f.id;
      const st = !sel ? '' : s.link === 'ok' ? '✓ Connected' : s.link === 'lost' ? 'Reconnecting…' : 'Connecting…';
      const bars = `<span class="bars">${[1, 2, 3].map((n) => `<i class="${n <= f.bars ? 'on' : ''}"></i>`).join('')}</span>`;
      return `<button class="chip ${sel ? 'sel ' + (s.link || '') : ''}" data-act="${sel && s.link === 'lost' ? 'retry' : 'choose'}" data-kind="${kind}" data-arg="${esc(f.id)}">${bars}${esc(f.name)}<span class="st">${st}</span></button>`;
    }).join('');
    if (kind === 'cad' && gear.trainer.link === 'ok') found += btn('cad', 'Use the trainer’s cadence', 'link', 'data-arg="trainer"');
    if (OPTIONAL[kind] && s.chosen) found += btn('forget', kind === 'power' ? 'Use the trainer’s power instead' : `Don’t use a ${OPTIONAL[kind]}`, 'link', `data-arg="${kind}"`);
  }
  const about = kind === 'power' ? '<div class="about">Optional: pedals or a crank that measure power. While one is connected, its watts are shown and recorded instead of the trainer’s (the trainer still sets the resistance).</div>' : '';
  return `<div class="picker"><div class="gn">${k.title}</div>${about}<div class="gh">${hint}</div><div class="found">${found}</div></div>`;
}

function gearTiles() {
  if (!gear) return '';
  if (!pick) pick = ['trainer', 'hr', 'cad'].find((k) => gearState(k) !== 'ok') || 'trainer';
  return `<div class="tiles">${TILES.map(gearTile).join('')}</div>${gearPicker(pick)}`;
}

/** Small status tiles for the start view: see at a glance what's connected, tap one to fix it. */
function miniTiles() {
  if (!gear) return '';
  return `<div class="minitiles">${TILES.map((kind) => {
    const s = gear[kind], state = gearState(kind);
    const lost = s.link === 'lost' || (kind === 'cad' && s.fromTrainer && gear.trainer.link === 'lost');
    const status = state === 'ok' ? '✓ Connected' : state === 'wait' ? `<span class="spin"></span>${lost ? 'Reconnecting…' : 'Connecting…'}`
      : kind === 'trainer' || kind === 'cad' ? 'Tap to connect' : 'Optional';
    const opt = state === 'off' && OPTIONAL[kind] ? ' opt' : '';
    return `<button class="mtile ${state}${opt}" data-act="gearpick" data-arg="${kind}"><span class="ti">${ICON[kind]}</span>
      <span class="mt"><b>${KINDS[kind].title}</b><small>${status}</small></span></button>`;
  }).join('')}</div>`;
}

function updateLive() {
  let any = false;
  for (const kind of Object.keys(KINDS)) {
    const el = $(`lv-${kind}`);
    if (el) { put(el, 'textContent', liveText(kind)); any = true; }
  }
  if (any && DIRTY) repaint();
}

// ---------- spin-down calibration ----------

let cal = null, calTimer = 0;
async function pollCal() {
  clearTimeout(calTimer);
  const c = await invoke('calibration');
  if (c && cal) { const changed = JSON.stringify(c) !== JSON.stringify(cal); cal = c; if (changed) render(); }
  if (cal && ['asking', 'speedup', 'stop'].includes(cal.state)) calTimer = setTimeout(pollCal, 500);
}

function calBlock() {
  if (!gear || gear.trainer.link !== 'ok') return '';
  if (!cal || !cal.state) {
    return `<div class="row" style="margin-top:12px"><div class="tx">Calibrate the trainer<small>Spin-down: makes the watts more accurate. Every few weeks, or after moving the trainer. Takes a minute.</small></div>${btn('calibrate', 'Start', 'small-btn')}</div>`;
  }
  const msg = {
    asking: '<span class="spin"></span>Asking the trainer…',
    speedup: `Pedal hard: get above <b>${Math.round(cal.high)} km/h</b> (now ${Math.round(cal.speed || 0)} km/h).`,
    stop: '<b>Stop pedalling</b> and let the wheel run down by itself.',
    done: '✓ Calibrated.',
    failed: `Didn't work: ${esc(cal.error || '')}`,
  }[cal.state] || '';
  const end = ['done', 'failed'].includes(cal.state) ? btn('cal-close', 'OK', 'small-btn') : '';
  return `<div class="row cal" style="margin-top:12px"><div class="tx">Calibrating<small>${msg}</small></div>${end}</div>`;
}

// ---------- summary blocks ----------

const LEN = { 5: '5 s', 60: '1 min', 300: '5 min', 1200: '20 min' };
function bestsBlock(r) {
  if (!r.best || !r.best.length) return '';
  return `<div class="label">Best efforts</div><div class="stats wide tight">${r.best.map((b) =>
    `<div class="stat${b.pb ? ' pb' : ''}"><b class="num">${b.watts} W</b><span>${LEN[b.secs] || b.secs + ' s'}${b.pb ? ' · Best ever' : ''}</span></div>`).join('')}</div>`;
}

function ftpBlock(r) {
  if (!r.ftpSuggest) return '';
  const used = (r.ftpWhy || '').endsWith(':used');
  const why = r.ftpWhy.startsWith('ramp') ? `Ramp test: your best minute was ${Math.round(r.ftpSuggest / 0.75)} W, so your base watt is about` : 'You held a strong 20 minutes: your base watt looks more like';
  if (used) return `<p class="status ok">✓ Your base watt is now ${r.ftpSuggest} W</p>`;
  return `<div class="row suggest"><div class="tx">${why} <b>${r.ftpSuggest} W</b><small>Now ${Math.round(data.ftp)} W. Every workout follows your base watt.</small></div>${btn('useftp', `Use ${r.ftpSuggest} W`, 'small-btn primary-btn', `data-arg="${r.id}" data-kind="${r.ftpSuggest}"`)}</div>`;
}

const HRZ = ['#9aa3ad', '#4aa3ff', '#2fd380', '#ffa628', '#ff4f63'];
function zonesBlock(r) {
  const z = r.hrZones || [];
  const sum = z.reduce((a, b) => a + b, 0);
  if (!sum) return '';
  return `<div class="label">Heart-rate zones</div><div class="zones">${z.map((s, i) => `<div class="zt"><span>Zone ${i + 1}</span>
    <div class="bar"><i style="width:${(s / sum * 100).toFixed(1)}%;background:${HRZ[i]}"></i></div><b>${mmss(s)}</b></div>`).join('')}</div>`;
}

function hm(s) {
  s = Math.round(s || 0);
  return `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, '0')} h`;
}

function ftpPicker(value) {
  const presets = [[120, 'Just starting'], [180, 'Ride sometimes'], [240, 'Ride a lot'], [300, 'Racing']];
  return `<div class="ftpbox">${btn('ftp', '−', 'adj', 'data-arg="-5"')}<span class="v num">${value}<small>W</small></span>${btn('ftp', '+', 'adj', 'data-arg="5"')}</div>
    <div class="presets">${presets.map(([w, l]) => btn('ftpset', `${l}<small>${w} W</small>`, value === w ? 'on' : '', `data-arg="${w}"`)).join('')}</div>`;
}

// ---------- riding together (together.rs) ----------

let buddies = null;            // the picker's list (together_buddies), null = loading
let chosen = new Set();        // buddies ticked in the picker
let tgBusy = '', tgErr = '';   // a join / invite on its way, and what went wrong
const mins = (s) => `${Math.round((s || 0) / 60)} min`;
const clock = (unix) => new Date(unix * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

/** Invites and planned rides (from 15 minutes before), on the start screens and the invite view. */
function togetherCards() {
  const t = data && data.together;
  if (!t || view.riding) return '';
  const card = (i, title, sub, no) => `<div class="upd tg"><div class="tx">${title}<small>${sub}</small></div>
    ${no ? btn('tg-no', 'Not now', 'small-btn', `data-arg="${esc(i.id)}"`) : ''}${btn('tg-join', tgBusy === i.id ? '<span class="spin"></span>Joining' : 'Join', 'small-btn primary', `data-arg="${esc(i.id)}"${tgBusy ? ' disabled' : ''}`)}</div>`;
  const inv = (t.invites || []).map((i) => card(i, `${esc(i.host)} wants to ride with you`, `${esc(i.name)} · ${mins(i.total)} · at your own base watt and difficulty`, true));
  const ev = (t.events || []).map((e) => e.back
    ? card(e, 'Back to your ride together', `${esc(e.name)} with ${esc(e.host)}`, false)
    : card(e, `Planned: ${esc(e.name)}`, `${e.startsAt && e.startsAt > Date.now() / 1000 ? `Starts at ${clock(e.startsAt)}` : 'Started: drop in where the others are'} · ${mins(e.total)} · with ${esc([e.host, ...(e.riders || [])].filter((n, k, a) => a.indexOf(n) === k).join(', '))}`, false));
  return inv.concat(ev).join('') + (tgErr ? `<p class="note err">${esc(tgErr)}</p>` : '');
}

/** One line in the ride menu while riding together. */
function togetherRide() {
  const s = data && data.together && data.together.session;
  if (!s) return '';
  const others = (s.riders || []).filter((r) => !r.me).map((r) => r.name);
  const waiting = !s.clock.ran && s.pending && s.pending.length;
  return `<div class="row tgrow"><div class="tx">Riding together<small>${others.length ? 'with ' + esc(others.join(', ')) : 'Nobody else here yet'}${waiting ? ` · waiting for ${esc(s.pending.join(', '))}` : ''}. Finish leaves the ride together; the others go on.</small></div>
    ${waiting && s.hostMe ? btn('tg-go', 'Start without them', 'small-btn primary') : ''}</div>`;
}
const togetherKey = () => { const s = data && data.together && data.together.session; return s ? `${s.id}|${(s.riders || []).map((r) => r.name).join()}|${(s.pending || []).join()}|${s.clock.ran}` : ''; };

// ---------- updates (update.rs): asked on the start screens, also in Settings ----------

function updateBanner() {
  const u = data && data.update;
  if (!u || view.riding) return '';
  if (u.state === 'installing') {
    const pct = u.progress > 0 && u.progress < 1 ? ` ${Math.round(u.progress * 100)} %` : '';
    return `<div class="upd"><div class="tx"><span class="spin"></span>Updating to ${esc(u.latest)}…${pct}<small>WattForge restarts by itself when it's done.</small></div></div>`;
  }
  if (u.state !== 'available' || u.later) return '';
  return `<div class="upd"><div class="tx">WattForge ${esc(u.latest)} is out<small>You have ${esc(u.current)}. Takes about a minute; WattForge restarts by itself.</small></div>
    ${btn('update-later', 'Later', 'small-btn')}${btn('update-now', 'Update', 'small-btn primary')}</div>`;
}

function updateRow() {
  const u = data.update;
  if (!u.supported) return `<div class="row"><div class="tx">Updates<small>Version ${esc(u.current)}. This copy doesn't update itself (only the Windows app and the WattForge kiosk do).</small></div></div>`;
  const say = {
    '': 'Not looked yet',
    checking: '<span class="spin"></span>Looking…',
    none: 'Up to date',
    available: `<b>${esc(u.latest)} is out</b>`,
    installing: `<span class="spin"></span>Updating to ${esc(u.latest)}…`,
    error: `Couldn't update: ${esc(u.error)}`,
  }[u.state] || '';
  const act = u.state === 'available' ? btn('update-now', 'Update', 'small-btn primary')
    : ['checking', 'installing'].includes(u.state) ? '' : btn('update-check', 'Look now', 'small-btn');
  return `<div class="row"><div class="tx">Updates<small class="updsay">Version ${esc(u.current)} · ${say}</small></div>${act}</div>`;
}

const VIEWS = {
  connect() {
    const ok = gear && gearState('trainer') === 'ok';
    return `${header(LOGO)}${updateBanner()}${togetherCards()}<h3>Your gear</h3>
      ${gearTiles()}
      <div class="ready ${ok ? 'ok' : ''}"><span>${ok ? 'You’re ready to ride!' : gear && gear.trainer.chosen ? '<span class="spin"></span>Waiting for the trainer…' : 'Connect your trainer to ride'}</span>
      ${btn('go', 'Ride →', 'opt primary go', `data-arg="start"${ok ? '' : ' disabled'}`)}</div>
      ${gear && gear.simulated ? '<p class="note">No Bluetooth on this computer: these are simulated devices</p>' : ''}`;
  },

  setup() {
    if (setupStep === 1) {
      const ok = gear && gear.trainer.link === 'ok';
      return `${header(LOGO, null, true)}<h3>Connect your gear</h3>
        <p class="sub">Already looking. Wake each device and it pops up here; if it's the only one around, it connects by itself.</p>
        ${gearTiles()}
        ${btn('setup-next', ok ? 'Continue →' : 'Waiting for the trainer…', 'opt primary go', ok ? '' : 'disabled')}
        <p class="note">Step 1 of 2${gear && gear.simulated ? ' · no Bluetooth on this computer: these are simulated devices' : ''}</p>`;
    }
    return `${header(LOGO, null, true)}<h3>Your base watt</h3>
      <p class="sub">Roughly the hardest power you could hold for an hour. Every workout is built from it, so it feels right for you.
      A guess is fine: + / − during a ride fixes the rest, and you can change it any time.</p>
      ${ftpPicker(ftpDraft)}
      ${btn('setup-done', 'Done, let’s ride →', 'opt primary go')}
      <p class="note">Next time your gear reconnects by itself: tap the bike, pick a ride, go.</p>`;
  },

  gear() {
    return `${header('Your gear', view.riding ? 'ride' : 'start')}
      <p class="sub">Connected gear reconnects by itself whenever it drops. Tap a tile to see its devices: retry right now, or wake a different one and tap it to switch.</p>
      ${gearTiles()}${calBlock()}${btn('close', 'Done', 'opt primary go')}`;
  },

  start() {
    const d = data;
    let again = '';
    const last = d.last || '';
    if (last.startsWith('workout:')) {
      const w = d.workouts.find((w) => w.id === last.slice(8));
      if (w) again = btn('start', `<span>Again: ${esc(w.name)}<small>${Math.round(w.total / 60)} min · at ${Math.round(w.difficulty * 100)} %, like last time</small></span><span class="arrow">→</span>`, 'opt', `data-kind="workout" data-arg="${w.id}"`);
    } else if (last.startsWith('random:')) {
      again = btn('start', `<span>Again: a new random ${+last.slice(7)} min<small>Same length, new workout</small></span><span class="arrow">→</span>`, 'opt', `data-kind="random" data-arg="${+last.slice(7)}"`);
    }
    const wk = d.week || {};
    const week = wk.rides ? `<p class="week">This week: <b>${wk.rides} ride${wk.rides === 1 ? '' : 's'}</b> · ${hm(wk.secs)} · ${wk.km} km · ${wk.kj} kJ${wk.tss ? ` · load ${wk.tss}` : ''}${wk.streak > 1 ? ` · <b class="streak">${wk.streak} weeks in a row</b>` : ''}</p>` : '';
    const localDay = new Date(Date.now() - new Date().getTimezoneOffset() * 60000).toISOString().slice(0, 10);
    const planned = (d.plan || []).filter((p) => p.day === localDay).map((p) => d.workouts.find((w) => w.id === p.workout)).filter(Boolean);
    const plan = planned.map((w) => btn('start', `<span>Today's plan: ${esc(w.name)}<small>${Math.round(w.total / 60)} min · at ${Math.round(w.difficulty * 100)} %</small></span><span class="arrow">→</span>`, 'opt primary', `data-kind="workout" data-arg="${w.id}"`)).join('');
    return `${header(LOGO)}${updateBanner()}${togetherCards()}${week}${plan ? `<div style="margin-bottom:8px">${plan}</div>` : ''}
      ${btn('start', `<span>Free ride<small>Starts at ${Math.round(d.freeWatts)} W · + / − as you go</small></span><span class="arrow">→</span>`, 'opt primary', 'data-kind="free"')}
      ${again ? `<div style="margin-top:8px">${again}</div>` : ''}
      <div class="label">Random workout</div>
      <div class="minutes">${[30, 45, 60, 90].map((m) => btn('start', `${m}<small>min</small>`, '', `data-kind="random" data-arg="${m}"`)).join('')}</div>
      <div style="margin-top:10px">
        ${btn('go', '<span>All workouts</span><span class="arrow">→</span>', 'opt', 'data-arg="workouts"')}
        ${btn('go', '<span>Rides</span><span class="arrow">→</span>', 'opt', 'data-arg="rides"')}
        ${btn('go', '<span>Settings</span><span class="arrow">→</span>', 'opt', 'data-arg="settings"')}
      </div>
      <div class="label">Your gear</div>${miniTiles()}`;
  },

  workouts() {
    const prof = (w) => {
      const x = (t) => (t / w.total) * 300, y = (f) => 30 - Math.min(f * w.difficulty, 1.4) / 1.4 * 28;
      return `<svg viewBox="0 0 300 30" preserveAspectRatio="none">${w.steps.map((s) =>
        `<path d="M${x(s.t0)},30 L${x(s.t0)},${y(s.from)} L${x(s.t0 + s.dur) + 0.4},${y(s.to)} L${x(s.t0 + s.dur) + 0.4},30 Z" fill="${zc((s.from + s.to) / 2 * w.difficulty)}"/>`).join('')}</svg>`;
    };
    return `${header('Workouts', 'start')}<div class="scroll">${data.workouts.map((w) =>
      btn('detail', `<span class="name">${esc(w.name)}${w.fav ? ' <span class="own fav">★</span>' : w.own ? ' <span class="own">yours</span>' : ''}</span><span class="meta">${Math.round(w.total / 60)} min${w.difficulty !== 1 ? ` · ${Math.round(w.difficulty * 100)} %` : ''}</span>${prof(w)}`,
        'card', `data-arg="${w.id}"`)).join('')}</div>`;
  },

  /** A workout's details (wide panel): the profile at your watts, stats, difficulty, Start. */
  workout() {
    const w = data.workouts.find((x) => x.id === detailId);
    if (!w) return VIEWS.workouts();
    const d = w.difficulty, ftp = data.ftp;
    const mean = (s) => (s.from + s.to) / 2 * d;
    const work = w.steps.reduce((a, s) => a + mean(s) * s.dur, 0);
    const top = Math.max(1.3, ...w.steps.map((s) => Math.max(s.from, s.to) * d)) * 1.08;
    const W = 700, H = 150, x = (t) => (t / w.total) * W, y = (f) => H - (f / top) * H;
    const path = w.steps.map((s) => `<path d="M${x(s.t0)},${H} L${x(s.t0)},${y(s.from * d)} L${x(s.t0 + s.dur) + 0.4},${y(s.to * d)} L${x(s.t0 + s.dur) + 0.4},${H} Z" fill="${zc(mean(s))}"/>`).join('');
    const zoneT = [0, 0, 0, 0, 0];
    w.steps.forEach((s) => { zoneT[zoneOf(mean(s))] += s.dur; });
    const NAMES = ['Easy', 'Steady', 'Tempo', 'Threshold', 'Very hard'];
    const zones = zoneT.map((t, i) => t ? `<div class="zt"><span>${NAMES[i]}</span><div class="bar"><i style="background:var(${ZONES[i]});width:${Math.max(2, t / w.total * 100)}%"></i></div><b class="num">${mmss(t)}</b></div>` : '').join('');
    const stat = (v, l) => `<div class="stat"><b class="num">${v}</b><span>${l}</span></div>`;
    const maxW = Math.round(Math.max(...w.steps.map((s) => Math.max(s.from, s.to))) * d * ftp);
    return `${header(`${esc(w.name)}${w.fav ? ' <span class="own fav">★</span>' : ''}`, 'workouts')}
      ${w.description ? `<p class="sub desc">${esc(w.description)}</p>` : ''}
      <div class="bigprof"><svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none">
        <line x1="0" x2="${W}" y1="${y(1)}" y2="${y(1)}" style="stroke:rgba(var(--ink),0.35)" stroke-dasharray="5 6" vector-effect="non-scaling-stroke"/>${path}</svg>
        <span class="lbl" style="top:calc(${y(1) / H * 100}% - 18px)">${Math.round(ftp)} W (base)</span>
        <div class="tl"><span>0:00</span><span>${mmss(w.total / 2)}</span><span>${mmss(w.total)}</span></div></div>
      <div class="stats wide">${stat(mmss(w.total), 'Length')}${stat(Math.round(work / w.total * ftp) + ' W', 'Average')}${stat(maxW + ' W', 'Hardest')}${stat(Math.round(work * ftp / 1000), 'kJ')}</div>
      <div class="zones">${zones}</div>
      <div class="row"><div class="tx">Difficulty<small>Scales every block; remembered for this workout</small></div>
        ${btn('diff', '−', 'adj', 'data-arg="-1"')}<span class="val num">${Math.round(d * 100)} %</span>${btn('diff', '+', 'adj', 'data-arg="1"')}</div>
      ${btn('start', '<span>Start</span><span class="arrow">→</span>', 'opt primary go', `data-kind="workout" data-arg="${w.id}"`)}
      ${data.server.connected && w.id !== 'ramp-test' ? btn('tg-pick', '<span>Ride together<small>Ask a riding buddy along: same workout, same time, each at their own watts</small></span><span class="arrow">→</span>', 'opt', `data-arg="${w.id}"`) : ''}`;
  },

  /** Ride together: pick who comes along. */
  together() {
    const w = data.workouts.find((x) => x.id === data.togetherPick);
    if (!w) return VIEWS.start();
    if (buddies === null) {
      invoke('together_buddies').then((b) => { buddies = b || { buddies: [] }; render(); }).catch((e) => { buddies = { error: String(e) }; render(); });
    }
    const list = buddies && buddies.buddies;
    const body = buddies === null ? '<p class="sub"><span class="spin"></span>Looking up your riding buddies…</p>'
      : buddies.error ? `<p class="note err">${esc(buddies.error)}</p>`
        : !list.length ? '<p class="sub">No riding buddies yet. On the WattForge website, open <b>Together</b> and ask a rider: once they accept, you can ride together.</p>'
          : list.map((b) => btn('tg-tick', `<span>${esc(b.name)}</span><span class="tick">${chosen.has(b.id) ? '✓' : ''}</span>`, 'opt' + (chosen.has(b.id) ? ' on' : ''), `data-arg="${b.id}"`)).join('');
    return `${header('Ride together', 'workout')}
      <p class="sub"><b>${esc(w.name)}</b> · ${mins(w.total)}. Everyone rides the same workout at the same time, each at their own base watt and difficulty.
        If someone pauses, the workout waits for them.</p>
      ${body}${tgErr ? `<p class="note err">${esc(tgErr)}</p>` : ''}
      ${list && list.length ? btn('tg-ask', tgBusy ? '<span class="spin"></span>Asking…' : '<span>Ask and start</span><span class="arrow">→</span>', 'opt primary go', chosen.size && !tgBusy ? '' : 'disabled') : ''}
      <p class="note">Warm up while you wait: the workout starts with a 3-2-1 once everyone has joined and is pedalling.</p>`;
  },

  /** A buddy asks you along (opens by itself when the invite comes in). */
  invite() {
    const cards = togetherCards();
    return `${header('Ride together')}${cards || '<p class="sub">Nothing waiting.</p>'}`;
  },

  ride() {
    const s = ride || {};
    const sim = s.pedaling != null;
    return `${header(`<span id="rname" style="color:inherit">${esc(s.name || 'Ride')}</span>`)}
      <p class="sub num" id="rtime"></p>
      <div class="transport">
        ${btn('pause', `<span id="rpicon">${TRANSPORT.pause}</span><span id="rpause">Pause</span>`, 'play')}
        ${btn('finish', `${TRANSPORT.stop}<span id="rstop">Finish ride</span>`, 'stop' + (stopArmed ? ' armed' : ''), 'id="rstopb"')}
      </div>
      <div class="row" style="margin-top:8px"><div class="tx" id="radjl"></div>
        ${btn('adj', '−', 'adj', 'data-arg="-1"')}<span class="val num" id="radj"></span>${btn('adj', '+', 'adj', 'data-arg="1"')}</div>
      ${togetherRide()}
      ${s.mode === 'workout' && !(data && data.together && data.together.session) ? `<div class="twobtn">${btn('skip', '<span id="rskip">Skip block</span>', 'opt')}${btn('extend', '+1 min', 'opt', 'id="rext"')}</div>` : ''}
      <div style="margin-top:8px">
        ${btn('go', '<span>Gear<small id="rgear"></small></span><span class="arrow">→</span>', 'opt', 'data-arg="gear"')}
        ${btn('go', '<span>Settings<small>Pop-ups, auto-pause, base watt, Strava</small></span><span class="arrow">→</span>', 'opt', 'data-arg="settings"')}
      </div>
      ${sim ? `<div class="sim"><div class="label">Simulation (no Bluetooth on this computer)</div><div class="btns">
        ${btn('pedal', 'Pedalling', 'small-btn', 'id="rpedal"')}${btn('drop', 'Drop trainer', 'small-btn', 'data-kind="trainer"')}${btn('drop', 'Drop HR', 'small-btn', 'data-kind="hr"')}</div></div>` : ''}`;
  },

  settings() {
    const d = data, s = d.strava;
    const ap = [[0, 'Off'], [5, '5 s'], [10, '10 s'], [20, '20 s']];
    const k = d.hotkeys;
    const strava = s.connected
      ? `<div class="row"><div class="tx">Strava<small>Connected as ${esc(s.athlete)}</small></div>${btn('strava-off', 'Disconnect', 'small-btn')}</div>
`
      : `<div class="row"><div class="tx">Strava<small>Upload your rides. Opens your browser to connect.</small></div>${btn('strava-on', 'Connect', 'small-btn strava-btn')}</div>`;
    const sv = d.server;
    const server = sv.connected
      ? `<div class="row"><div class="tx">Your account<small>${esc(sv.name)} · ${sv.error ? esc(sv.error) : `${sv.count} workout${sv.count === 1 ? '' : 's'}${sv.syncedAt ? ', ' + when(sv.syncedAt) : ''}`}</small></div>${btn('server-sync', 'Sync now', 'small-btn')}</div>
         <div class="row"><div class="tx">Disconnect this device<small>Your workouts leave this list; rides on this device stay</small></div>${btn('server-off', 'Disconnect', 'small-btn')}</div>`
      : `<div class="row"><div class="tx">Your account<small>Your workouts and favourites from the WattForge website, and a place for your rides. Opens your browser to connect.</small></div>${btn('server-on', 'Connect', 'small-btn')}</div>`;
    return `${header('Settings', view.riding ? 'ride' : 'start')}<div class="scroll">
      <div class="row"><div class="tx">Look<small>This panel's colours. The widgets over the film stay white.</small></div>
        <div class="seg">${btn('theme', 'Light', d.theme !== 'dark' ? 'on' : '', 'data-arg="light"')}${btn('theme', 'Dark', d.theme === 'dark' ? 'on' : '', 'data-arg="dark"')}</div></div>
      <div class="row"><div class="tx">Button position<small>Move WattForge's button (and the small widget) away from your player's own buttons, e.g. its fullscreen button.</small></div>
        ${btn('corner-move', 'Move', 'small-btn')}${data.cornerMoved ? btn('corner-reset', 'Reset', 'small-btn') : ''}</div>
      ${updateRow()}
      <div class="row"><div class="tx">Pop up at step changes<small>With the small widget showing, the full widgets come out for the last 5 s of a step and the first 10 s of the next.</small></div>
        ${btn('peek', '', 'toggle' + (d.peek ? ' on' : ''))}</div>
      <div class="row"><div class="tx">Stronger shadow<small>For bright films: darker shadow and a soft dark patch behind the widgets' numbers.</small></div>
        ${btn('shadow', '', 'toggle' + (d.strongShadow ? ' on' : ''))}</div>
      <div class="row"><div class="tx">Ease off at low cadence<small>Pedalling below 55 rpm for a few seconds lowers the target until you spin faster again, so ERG doesn't grind you to a stop.</small></div>
        ${btn('guard', '', 'toggle' + (d.cadenceGuard ? ' on' : ''))}</div>
      <div class="row"><div class="tx">Max heart rate<small>For heart-rate zones in the widget and ride summary. ${d.maxHr ? '' : 'Off: tap + to set it.'}</small></div>
        ${btn('maxhr', '−', 'adj', 'data-arg="-1"')}<span class="val num">${d.maxHr || 'Off'}</span>${btn('maxhr', '+', 'adj', 'data-arg="1"')}</div>
      <div class="row"><div class="tx">Heart-rate limit<small>${d.hrLimit ? `Above ${d.hrLimit} bpm the watts ease down until your heart rate is back under. Every ride.` : 'Off: tap + to set one. Above it the watts ease down until your heart rate is back under.'}</small></div>
        ${btn('hrlimit', '−', 'adj', 'data-arg="-1"')}<span class="val num">${d.hrLimit || 'Off'}</span>${btn('hrlimit', '+', 'adj', 'data-arg="1"')}</div>
      <div class="row"><div class="tx">Auto-pause<small>When you stop pedalling for…</small></div>
        <div class="seg">${ap.map(([v, l]) => btn('autopause', l, d.autoPause === v ? 'on' : '', `data-arg="${v}"`)).join('')}</div></div>
      <div class="row"><div class="tx">Base watt<small>About the hardest you could hold for an hour</small></div>
        ${btn('setftp', '−', 'adj', 'data-arg="-5"')}<span class="val num">${d.ftp}</span>${btn('setftp', '+', 'adj', 'data-arg="5"')}</div>
      ${note ? `<p class="status ${note.startsWith('✓') ? 'ok' : note.startsWith('…') ? '' : 'err'}">${note.startsWith('…') ? `<span class="spin"></span>${esc(note.slice(1))}` : esc(note)}</p>` : ''}
      ${strava}
      ${server}
      <div style="margin-top:8px">
        ${btn('go', '<span>Rides</span><span class="arrow">→</span>', 'opt', 'data-arg="rides"')}
        ${btn('reset-layout', '<span>Put the widgets back in their places</span>', 'opt')}
        ${btn('quit', '<span>Quit WattForge</span>', 'opt danger')}
      </div>
      <div class="keys">Works while your video has focus:<br>${pretty(k.harder)} harder · ${pretty(k.easier)} easier ·
        ${pretty(k.pause)} pause · ${pretty(k.size)} full / small widgets</div></div>`;
  },

  summary() {
    const r = data.rides.find((x) => x.id === view.summary);
    if (!r) return `${header('Ride over')}<p class="sub">Nothing was recorded.</p>${btn('close', 'Done', 'opt primary go')}`;
    const stat = (v, l) => `<div class="stat"><b class="num">${v ?? '--'}</b><span>${l}</span></div>`;
    const sv = data.server, u = r.server;
    const save = !sv.connected ? btn('keep', 'Save', 'opt primary', `data-arg="${r.id}"`)
      : u.status === 'done' ? btn('keep', '✓ Saved · Close', 'opt', `data-arg="${r.id}"`)
      : u.status === 'uploading' ? btn('keep', '<span class="spin"></span>Saving…', 'opt primary', 'disabled')
      : btn('save', u.status === 'error' ? 'Try again' : 'Save', 'opt primary', `data-arg="${r.id}"`);
    const where = !sv.connected ? 'Save keeps it on this device. Connect your account in Settings to keep rides there.'
      : u.status === 'done' ? `In ${esc(sv.name)}'s account. Delete only removes it from this device.`
      : u.status === 'error' ? `Didn't save to your account: ${esc(u.error)}`
      : `Save puts it in ${esc(sv.name)}'s account.`;
    return `${header(r.movingS ? 'Nice ride!' : 'Ride over', summaryFrom)}
      <p class="sub">${esc(r.name)} · ${when(r.start)}</p>
      <div class="stats wide tight">${stat(mmss(r.movingS), 'Time')}${stat(r.distanceKm ? r.distanceKm.toFixed(1) + ' km' : null, 'Distance')}
        ${stat(r.avgPower != null ? r.avgPower + ' W' : null, 'Avg power')}${stat(r.np != null ? r.np + ' W' : null, 'Normalized')}
        ${stat(Math.round(r.kj), 'kJ')}${stat(r.tss != null ? `${Math.round(r.tss)}<small> · ${Math.round(r.intensity * 100)} %</small>` : null, 'Load · intensity')}
        ${stat(r.avgHr != null ? `${r.avgHr}<small> / ${r.maxHr}</small>` : null, 'Avg / max HR')}${stat(r.avgCadence, 'Avg rpm')}</div>
      ${bestsBlock(r)}${ftpBlock(r)}${zonesBlock(r)}
      <div class="trace" id="trace">${traceSvg(r.id)}</div>
      ${stravaBlock(r)}
      <div class="twobtn">${btn('discard', discardArmed ? 'Tap again to delete' : 'Delete', `opt danger${discardArmed ? ' armed' : ''}`, `data-arg="${r.id}"`)}
        ${save}</div>
      <p class="note">${where}</p>`;
  },

  rides() {
    const rows = data.rides.map((r) => {
      const where = [r.server.status === 'done' ? 'in your account' : '', r.strava.status === 'done' ? 'on Strava' : '',
        r.recovered ? 'saved after a crash' : ''].filter(Boolean).join(' · ');
      return btn('view', `<span class="tx">${esc(r.name)}<small>${when(r.start)} · ${mmss(r.movingS)}${r.avgPower != null ? ` · ${r.avgPower} W avg` : ''}${where ? ` · ${where}` : ''}</small></span><span class="arrow">→</span>`,
        'opt rideRow', `data-arg="${r.id}"`);
    }).join('');
    return `${header('Rides', view.riding ? 'ride' : 'start')}<div class="scroll">${rows || '<p class="empty">No rides yet.</p>'}</div>
      ${btn('folder', '<span>Open the rides folder (.fit files)</span><span class="arrow">→</span>', 'opt', 'style="margin-top:10px"')}`;
  },
};

/** The ride's power as a small filled line (fetched once per ride). */
function traceSvg(id) {
  if (trace.id !== id) {
    trace = { id, pts: null };
    invoke('ride_trace', { id }).then((pts) => { trace = { id, pts }; if (view.panel === 'summary') render(); });
  }
  const p = trace.pts;
  if (!p || p.length < 2) return '';
  const top = Math.max(100, ...p.map((v) => v || 0)) * 1.1, W = 400, H = 70;
  const x = (i) => (i / (p.length - 1)) * W, y = (v) => H - ((v || 0) / top) * H;
  const line = p.map((v, i) => `${x(i).toFixed(1)},${y(v).toFixed(1)}`).join(' ');
  return `<svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none"><polygon points="0,${H} ${line} ${W},${H}" fill="rgba(255,138,31,0.28)"/>
    <polyline points="${line}" fill="none" stroke="var(--accent, #ff8a1f)" stroke-width="2" vector-effect="non-scaling-stroke"/></svg>`;
}

function serverBlock(r) {
  const sv = data.server;
  if (!sv.connected) {
    return `<div class="row"><div class="tx">Your account<small>Connect your WattForge account to keep your rides there</small></div>${btn('server-on', 'Connect', 'small-btn')}</div>`;
  }
  const u = r.server;
  if (u.status === 'uploading') return '<p class="status"><span class="spin"></span>Saving to your account…</p>';
  if (u.status === 'done') return `<div class="row"><div class="tx" style="color:var(--z3)">✓ Saved to ${esc(sv.name)}'s account</div></div>`;
  if (u.status === 'error') return `<p class="status err">Didn't save: ${esc(u.error)}</p>${btn('save', 'Try again', 'opt', `data-arg="${r.id}"`)}`;
  return btn('save', `<span>Save to ${esc(sv.name)}'s account</span><span class="arrow">→</span>`, 'opt primary', `data-arg="${r.id}"`);
}

function stravaBlock(r) {
  if (!data.strava.connected) {
    return `<div class="row"><div class="tx">Strava<small>Connect once, then rides go there with one tap (or by themselves)</small></div>${btn('strava-on', 'Connect', 'small-btn strava-btn')}</div>`;
  }
  const u = r.strava;
  if (u.status === 'uploading') return '<p class="status"><span class="spin"></span>Sending to Strava…</p>';
  if (u.status === 'done') return `<div class="row"><div class="tx" style="color:var(--z3)">✓ On Strava</div>${btn('open-activity', 'Open ↗', 'small-btn', `data-arg="${u.activityId}"`)}</div>`;
  if (u.status === 'error') return `<p class="status err">Didn't go through: ${esc(u.error)}</p>${btn('upload', 'Try again', 'opt', `data-arg="${r.id}"`)}`;
  return btn('upload', '<span>Send to Strava</span><span class="arrow">→</span>', 'opt strava-btn', `data-arg="${r.id}"`);
}

// ---------- drawing ----------

let shownView = null;
async function render(reload = false) {
  const v = view.panel;
  if (!v) { shownView = null; return; }
  if (!data || reload || v !== shownView) data = await invoke('panel_data');
  if (!gear) gear = await invoke('gear');
  document.documentElement.dataset.theme = data.theme === 'dark' ? 'dark' : 'light';
  if (v !== shownView) {
    if (v === 'setup') { setupStep = 1; ftpDraft = data.ftp; }
    if (v !== 'settings') note = '';
    pick = nextPick; nextPick = null;
  }
  shownView = v;
  const scroll = document.querySelector('.scroll')?.scrollTop || 0;
  $('root').classList.toggle('wide', ['workout', 'connect', 'gear', 'summary'].includes(v) || (v === 'setup' && setupStep === 1));
  $('body').innerHTML = (VIEWS[v] || VIEWS.start)();
  const sc = document.querySelector('.scroll');
  if (sc) sc.scrollTop = scroll;
  if (v === 'ride' && ride) updateRide(ride);
  repaint();
  // Size the window to the new view, then let Rust show it (no empty or old-sized box first), and
  // paint it in full once it's on screen (a window shown or resized repaints only in parts).
  const r = root.getBoundingClientRect();
  await invoke('fit', { width: r.width, height: r.height });
  if (view.panel !== v) return;
  await invoke('panel_ready', { view: v });
  requestAnimationFrame(() => { repaint(); requestAnimationFrame(repaint); });
  setTimeout(repaint, 120);
}

function updateRide(s) {
  if (!$('rtime')) return;
  $('rname').textContent = s.name;
  const state = s.finished ? 'Workout done: finish when you like' : { manual: 'Paused', auto: 'Auto-paused', waiting: 'Start pedalling to begin', lost: 'Paused: trainer lost' }[s.pause] || '';
  $('rtime').textContent = `${mmss(s.t)}${s.total ? ` of ${mmss(s.total)}` : ''}${state ? ` · ${state}` : ''}`;
  const running = s.pause === 'none';
  if ($('rpause').textContent !== (running ? 'Pause' : 'Resume')) {
    $('rpause').textContent = running ? 'Pause' : 'Resume';
    $('rpicon').innerHTML = running ? TRANSPORT.pause : TRANSPORT.play;
  }
  $('rstop').textContent = stopArmed ? 'Tap again to finish' : 'Finish ride';
  $('rstopb').classList.toggle('armed', stopArmed);
  $('radjl').innerHTML = s.mode === 'free' ? 'Watts<small>5 W per press</small>' : 'Difficulty<small>2 % of the whole workout per press</small>';
  $('radj').textContent = s.mode === 'free' ? Math.round(s.stepTarget) : `${Math.round(s.diff * 100)}%`;
  const lost = gear && ['trainer', 'hr'].filter((k) => gear[k].chosen && gear[k].link === 'lost');
  $('rgear').textContent = lost && lost.length ? `${lost.map((k) => k === 'hr' ? 'Heart rate' : 'Trainer').join(', ')}: reconnecting…` : 'All connected';
  if ($('rskip')) {
    const testing = s.test === 'ramp' && !s.testDone;
    put($('rskip'), 'textContent', testing ? 'End the test' : 'Skip block');
    $('rext').style.display = testing ? 'none' : '';
  }
  if ($('rpedal')) { $('rpedal').classList.toggle('on', !!s.pedaling); $('rpedal').textContent = s.pedaling ? 'Pedalling' : 'Stopped'; }
}

// ---------- actions ----------

const ACT = {
  close: () => invoke('panel', { view: null }),
  go: (a) => invoke('panel', { view: a }),
  detail: (a) => { detailId = a; return invoke('panel', { view: 'workout' }); },
  diff: async (a) => {
    const w = data.workouts.find((x) => x.id === detailId);
    if (!w) return;
    w.difficulty = Math.min(1.5, Math.max(0.5, Math.round((w.difficulty + 0.02 * +a) * 100) / 100));
    render();
    await invoke('set_difficulty', { id: w.id, value: w.difficulty });
  },
  start: (a, kind) => invoke('start', kind === 'free' ? { kind } : kind === 'random' ? { kind, minutes: +a } : { kind, id: a }),
  choose: (a, kind) => invoke('gear_choose', { kind, id: a }),
  retry: (a, kind) => invoke('gear_retry', { kind }),
  cad: (a) => invoke('gear_cadence', { fromTrainer: a === 'trainer' }),
  pick: (a) => { pick = a; render(); },
  gearpick: (a) => { nextPick = a; invoke('panel', { view: 'gear' }); },
  forget: (a) => invoke('gear_forget', { kind: a }),
  'setup-next': () => { setupStep = 2; render(); },
  ftp: (a) => { ftpDraft = Math.max(50, Math.min(600, ftpDraft + +a)); render(); },
  ftpset: (a) => { ftpDraft = +a; render(); },
  'setup-done': async () => { await invoke('set_settings', { ftp: ftpDraft }); invoke('setup_done'); },
  pause: () => invoke('toggle_pause'),
  adj: (a) => invoke('adjust', { presses: +a }),
  // Stop needs a second tap within 3 s: a stray tap shouldn't end the ride.
  finish: () => {
    if (stopArmed) { stopArmed = false; clearTimeout(stopTimer); return invoke('finish'); }
    stopArmed = true;
    if (ride) updateRide(ride); repaint();
    stopTimer = setTimeout(() => { stopArmed = false; if (view.panel === 'ride' && ride) updateRide(ride); repaint(); }, 3000);
  },
  pedal: () => invoke('sim_pedal', { on: !(ride && ride.pedaling) }),
  drop: (a, kind) => invoke('sim_drop', { kind }),
  'corner-move': () => invoke('corner_move', { on: true }),
  'update-now': () => invoke('update_install').catch((e) => { note = String(e); render(); }),
  'update-later': () => invoke('update_later'),
  'update-check': () => invoke('update_check'),
  'corner-reset': async () => { await invoke('corner_reset'); render(true); },
  theme: async (a) => { await invoke('set_settings', { theme: a }); render(true); },
  shadow: async () => { await invoke('set_settings', { strongShadow: !data.strongShadow }); render(true); },
  guard: async () => { await invoke('set_settings', { cadenceGuard: !data.cadenceGuard }); render(true); },
  hrlimit: async (a) => { const v = data.hrLimit ? data.hrLimit + 2 * a : 160; await invoke('set_settings', { hrLimit: v < 100 ? 0 : v }); render(true); },
  maxhr: async (a) => { const v = data.maxHr ? data.maxHr + +a : 185; await invoke('set_settings', { maxHr: v < 100 ? 0 : v }); render(true); },
  skip: () => invoke('skip_block'),
  extend: () => invoke('extend_block', { secs: 60 }),
  useftp: async (a, kind) => { await invoke('use_ftp', { id: a, watts: +kind }); render(true); },
  calibrate: async () => { cal = { state: 'asking' }; render(); if (!(await invoke('calibrate'))) { cal = { state: 'failed', error: 'Needs a Bluetooth trainer.' }; render(); return; } pollCal(); },
  'cal-close': () => { cal = null; render(); },
  peek: async () => { await invoke('set_settings', { peek: !data.peek }); render(true); },
  autopause: async (a) => { await invoke('set_settings', { autoPause: +a }); render(true); },
  setftp: async (a) => { await invoke('set_settings', { ftp: data.ftp + +a }); render(true); },
  'strava-on': () => openConnect('strava_connect'),
  'strava-off': async () => { await invoke('strava_disconnect'); render(true); },
  'server-on': () => openConnect('server_connect'),
  'server-off': async () => { await invoke('server_disconnect'); render(true); },
  'server-sync': () => invoke('server_sync'),
  upload: (a) => invoke('strava_upload', { id: a }),
  save: (a) => { closeWhenSaved = a; return invoke('server_upload', { id: a }); },
  keep: () => leaveSummary(),
  view: (a) => { summaryFrom = 'rides'; discardArmed = false; return invoke('ride_view', { id: a }); },
  // Discard needs a second tap within 3 s too.
  discard: (a) => {
    if (discardArmed) { discardArmed = false; clearTimeout(discardTimer); const back = summaryFrom; summaryFrom = null; return invoke('ride_discard', { id: a, back }); }
    discardArmed = true;
    render();
    discardTimer = setTimeout(() => { discardArmed = false; if (view.panel === 'summary') render(); }, 3000);
  },
  'open-activity': (a) => invoke('open_activity', { id: +a }),
  folder: () => invoke('open_rides_folder'),
  'reset-layout': () => invoke('reset_layout'),
  quit: () => invoke('quit'),
  'tg-pick': (a) => { buddies = null; chosen = new Set(); tgErr = ''; return invoke('together_pick', { id: a }); },
  'tg-tick': (a) => { const id = +a; if (chosen.has(id)) chosen.delete(id); else chosen.add(id); render(); },
  'tg-ask': async () => {
    tgBusy = 'ask'; tgErr = ''; render();
    try { await invoke('together_invite', { id: data.togetherPick, buddies: [...chosen] }); }
    catch (e) { tgErr = String(e); }
    tgBusy = ''; render();
  },
  'tg-join': async (a) => {
    tgBusy = a; tgErr = ''; render();
    try { await invoke('together_join', { id: a }); }
    catch (e) { tgErr = String(e); }
    tgBusy = ''; render();
  },
  'tg-no': (a) => invoke('together_decline', { id: a }),
  'tg-go': () => invoke('together_go').catch((e) => { tgErr = String(e); render(); }),
};

// Connect Strava / the account: the browser can take a few seconds to come up on the Pi, so say so at
// once and ignore repeat taps for a while (each one used to open another connect tab).
async function openConnect(cmd) {
  if (Date.now() - opening < 15000) return;
  opening = Date.now();
  note = '…Opening the connect page in your browser';
  render();
  try { await invoke(cmd); note = '…Finish connecting in your browser'; }
  catch (e) { note = `Couldn't open the browser: ${e}`; opening = 0; }
  render(true);
}

/** Summary done with: back to the rides list if it came from there, else close. */
function leaveSummary() {
  closeWhenSaved = null;
  const back = summaryFrom;
  summaryFrom = null;
  return invoke('panel', { view: back });
}

root.addEventListener('click', (e) => {
  const b = e.target.closest('[data-act]');
  if (!b || b.disabled) return;
  const f = ACT[b.dataset.act];
  if (f) f(b.dataset.arg, b.dataset.kind);
});

// ---------- events ----------

listen('view', ({ payload }) => {
  const changed = payload.panel !== view.panel || payload.summary !== view.summary;
  if (payload.panel !== 'summary') { summaryFrom = null; closeWhenSaved = null; }
  const outChanged = payload.out !== view.out;
  view = payload;
  if (changed) render();
  else if (outChanged && ride) updateRide(ride);
});
listen('gear', ({ payload }) => {
  gear = payload;
  if (['setup', 'gear', 'start', 'connect'].includes(view.panel)) render();
  else if (view.panel === 'ride' && ride) updateRide(ride);
});
listen('live', ({ payload }) => { live = payload; updateLive(); });
listen('ride', ({ payload }) => {
  const nameChanged = ride && (ride.name !== payload.name || ride.mode !== payload.mode);
  ride = payload;
  if (view.panel === 'ride') { if (nameChanged) render(); else updateRide(payload); repaint(); }
});
listen('rides', async () => {
  if (!['summary', 'rides', 'start'].includes(view.panel)) return;
  await render(true);
  // Save tapped on the summary: close it once the ride is in the account (an error stays shown)
  const r = closeWhenSaved && data.rides.find((x) => x.id === closeWhenSaved);
  if (view.panel === 'summary' && r && r.server.status === 'done') setTimeout(() => { if (closeWhenSaved === r.id) leaveSummary(); }, 900);
});
listen('update', ({ payload }) => {
  if (!data) return;
  data.update = payload;
  if (['connect', 'start', 'settings'].includes(view.panel)) render();
});
listen('together', ({ payload }) => {
  if (!data) return;
  const before = togetherKey(), cards = JSON.stringify([data.together && data.together.invites, data.together && data.together.events, data.together && data.together.error]);
  data.together = payload;
  const after = togetherKey(), cards2 = JSON.stringify([payload.invites, payload.events, payload.error]);
  if (['connect', 'start', 'invite'].includes(view.panel) && cards !== cards2) render();
  else if (view.panel === 'ride' && before !== after) render();
});
listen('workouts', () => { if (['start', 'workouts', 'settings'].includes(view.panel)) render(true); });
listen('server', ({ payload }) => {
  opening = 0;
  note = payload.ok ? `✓ ${payload.count} workouts from your server` : `Workout server not connected: ${payload.error}`;
  render(true);
});
listen('strava', ({ payload }) => {
  opening = 0;
  note = payload.ok ? `✓ Strava connected as ${payload.athlete}` : `Strava not connected: ${payload.error}`;
  render(true);
});
ready().then(() => invoke('view'));
