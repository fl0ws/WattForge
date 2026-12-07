// The panel above the corner: first start, start, workouts, ride menu, settings, gear, summary,
// rides. Rust says which view is open ("view" event); this page draws it.
const root = $('root');
const repaint = repainter(root, 'rgb(23, 18, 12)', 'rgba(23, 18, 12, 0.996)');
autoFit(root);

let view = { panel: null, riding: false, out: false };
let data = null;      // panel_data
let gear = null;      // gear snapshot
let ride = null;      // latest ride snapshot
let stopArmed = false, stopTimer = null;  // Finish waits for a second tap
let discardArmed = false, discardTimer = null;  // so does Discard on the summary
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

function gearRows() {
  if (!gear) return '';
  const row = (kind, title, tag, wake) => {
    const s = gear[kind];
    const fromTrainer = kind === 'cad' && s.fromTrainer;
    const cls = s.link === 'ok' && (s.chosen || fromTrainer) ? 'ok' : s.link === 'lost' ? 'bad' : '';
    let hint, found = '';
    if (fromTrainer) {
      hint = s.link === 'ok' ? 'Your trainer measures it: nothing to do.' : 'Comes from the trainer: back when the trainer is.';
      found = btn('cad', 'Use a separate sensor instead', 'link', 'data-arg="sensor"');
    } else {
      if (!s.chosen) hint = gear.searching ? `<span class="spin"></span>${wake}` : 'Not set up';
      else if (s.link === 'ok') hint = s.found.length > 1 ? 'Connected. Not yours? Tap the right one.' : 'Connected.';
      else if (s.link === 'lost') hint = '<span class="spin"></span>Lost the connection, trying again… Is it awake? Tap it to retry now.';
      else hint = '<span class="spin"></span>Connecting…';
      found = s.found.map((f) => {
        const sel = s.chosen && s.chosen.id === f.id;
        const st = !sel ? '' : s.link === 'ok' ? '✓ Connected' : s.link === 'lost' ? 'Reconnecting…' : 'Connecting…';
        const bars = `<span class="bars">${[1, 2, 3].map((k) => `<i class="${k <= f.bars ? 'on' : ''}"></i>`).join('')}</span>`;
        return `<button class="chip ${sel ? 'sel ' + (s.link || '') : ''}" data-act="${sel && s.link === 'lost' ? 'retry' : 'choose'}" data-kind="${kind}" data-arg="${esc(f.id)}">${bars}${esc(f.name)}<span class="st">${st}</span></button>`;
      }).join('');
      if (kind === 'cad' && gear.trainer.link === 'ok') found += btn('cad', 'Use the trainer’s cadence', 'link', 'data-arg="trainer"');
    }
    return `<div class="gear ${cls}"><div class="gi">${ICON[kind]}</div>
      <div class="gn">${title} <span class="tag">${tag}</span></div><div class="gh">${hint}</div>
      <div class="found">${found}</div></div>`;
  };
  return row('trainer', 'Smart trainer', 'needed', 'Pedal a few strokes to wake it')
    + row('hr', 'Heart rate', 'optional', 'Put the strap on (wet the pads) or start HR broadcast on your watch')
    + row('cad', 'Cadence', 'optional', 'Spin the crank to wake the sensor');
}

function ftpPicker(value) {
  const presets = [[120, 'Just starting'], [180, 'Ride sometimes'], [240, 'Ride a lot'], [300, 'Racing']];
  return `<div class="ftpbox">${btn('ftp', '−', 'adj', 'data-arg="-5"')}<span class="v num">${value}<small>W</small></span>${btn('ftp', '+', 'adj', 'data-arg="5"')}</div>
    <div class="presets">${presets.map(([w, l]) => btn('ftpset', `${l}<small>${w} W</small>`, value === w ? 'on' : '', `data-arg="${w}"`)).join('')}</div>`;
}

const VIEWS = {
  setup() {
    if (setupStep === 1) {
      const ok = gear && gear.trainer.link === 'ok';
      return `${header(LOGO, null, true)}<h3>Connect your gear</h3>
        <p class="sub">Already looking. Wake each device and it pops up here; if it's the only one around, it connects by itself.</p>
        ${gearRows()}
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
      <p class="sub">Connected gear reconnects by itself whenever it drops. Tap a device to retry right now, or wake a different one and tap it to switch.</p>
      ${gearRows()}${btn('close', 'Done', 'opt primary go')}`;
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
    return `${header(LOGO)}
      ${btn('start', `<span>Free ride<small>Starts at ${Math.round(d.freeWatts)} W · + / − as you go</small></span><span class="arrow">→</span>`, 'opt primary', 'data-kind="free"')}
      ${again ? `<div style="margin-top:8px">${again}</div>` : ''}
      <div class="label">Random workout</div>
      <div class="minutes">${[30, 45, 60, 90].map((m) => btn('start', `${m}<small>min</small>`, '', `data-kind="random" data-arg="${m}"`)).join('')}</div>
      <div style="margin-top:10px">
        ${btn('go', '<span>All workouts</span><span class="arrow">→</span>', 'opt', 'data-arg="workouts"')}
        ${btn('go', '<span>Rides</span><span class="arrow">→</span>', 'opt', 'data-arg="rides"')}
        ${btn('go', '<span>Settings</span><span class="arrow">→</span>', 'opt', 'data-arg="settings"')}
      </div>`;
  },

  workouts() {
    const prof = (w) => {
      const x = (t) => (t / w.total) * 300, y = (f) => 30 - Math.min(f * w.difficulty, 1.4) / 1.4 * 28;
      return `<svg viewBox="0 0 300 30" preserveAspectRatio="none">${w.steps.map((s) =>
        `<path d="M${x(s.t0)},30 L${x(s.t0)},${y(s.from)} L${x(s.t0 + s.dur) + 0.4},${y(s.to)} L${x(s.t0 + s.dur) + 0.4},30 Z" fill="${zc((s.from + s.to) / 2 * w.difficulty)}"/>`).join('')}</svg>`;
    };
    return `${header('Workouts', 'start')}<div class="scroll">${data.workouts.map((w) =>
      btn('start', `<span class="name">${esc(w.name)}${w.fav ? ' <span class="own fav">★</span>' : w.own ? ' <span class="own">yours</span>' : ''}</span><span class="meta">${Math.round(w.total / 60)} min${w.difficulty !== 1 ? ` · ${Math.round(w.difficulty * 100)} %` : ''}</span>${prof(w)}`,
        'card', `data-kind="workout" data-arg="${w.id}"`)).join('')}</div>`;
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
      ${btn('size', `<span id="rsize"></span>`, 'opt')}
      <div class="row" style="margin-top:8px"><div class="tx" id="radjl"></div>
        ${btn('adj', '−', 'adj', 'data-arg="-1"')}<span class="val num" id="radj"></span>${btn('adj', '+', 'adj', 'data-arg="1"')}</div>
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
      <div class="row"><div class="tx">Pop up at step changes<small>With the small widget showing, the full widgets come out for the last 5 s of a step and the first 10 s of the next.</small></div>
        ${btn('peek', '', 'toggle' + (d.peek ? ' on' : ''))}</div>
      <div class="row"><div class="tx">Stronger shadow<small>For bright films: darker shadow and a soft dark patch behind the widgets' numbers.</small></div>
        ${btn('shadow', '', 'toggle' + (d.strongShadow ? ' on' : ''))}</div>
      <div class="row"><div class="tx">Auto-pause<small>When you stop pedalling for…</small></div>
        <div class="seg">${ap.map(([v, l]) => btn('autopause', l, d.autoPause === v ? 'on' : '', `data-arg="${v}"`)).join('')}</div></div>
      <div class="row"><div class="tx">Base watt<small>About the hardest you could hold for an hour</small></div>
        ${btn('setftp', '−', 'adj', 'data-arg="-5"')}<span class="val num">${d.ftp}</span>${btn('setftp', '+', 'adj', 'data-arg="5"')}</div>
      ${note ? `<p class="status ${note.startsWith('✓') ? 'ok' : note.startsWith('…') ? '' : 'err'}">${note.startsWith('…') ? `<span class="spin"></span>${esc(note.slice(1))}` : esc(note)}</p>` : ''}
      ${strava}
      ${server}
      <div style="margin-top:8px">
        ${btn('go', '<span>Gear</span><span class="arrow">→</span>', 'opt', 'data-arg="gear"')}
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
    return `${header('Nice ride!')}
      <p class="sub">${esc(r.name)} · ${when(r.start)}</p>
      <div class="stats">${stat(mmss(r.movingS), 'Time')}${stat(r.avgPower != null ? r.avgPower + ' W' : null, 'Avg power')}${stat(Math.round(r.kj), 'kJ')}
        ${stat(r.maxPower != null ? r.maxPower + ' W' : null, 'Max power')}${stat(r.avgHr, 'Avg HR')}${stat(r.avgCadence, 'Avg rpm')}</div>
      <div class="trace" id="trace">${traceSvg(r.id)}</div>
      ${serverBlock(r)}
      ${stravaBlock(r)}
      <div class="twobtn">${btn('discard', discardArmed ? 'Tap again' : 'Discard', `opt danger${discardArmed ? ' armed' : ''}`, `data-arg="${r.id}"`)}
        ${btn('close', 'Done', 'opt')}</div>
      <p class="note">${r.server.status === 'done' || r.strava.status === 'done' ? 'Discard only removes it from this device.' : 'Not saved anywhere else yet: it stays on this device until you Save, send or discard it.'}</p>`;
  },

  rides() {
    const rows = data.rides.map((r) => {
      const st = r.strava.status;
      const right = st === 'done' ? btn('open-activity', 'On Strava ↗', 'small-btn', `data-arg="${r.strava.activityId}"`)
        : st === 'uploading' ? '<span class="status"><span class="spin"></span>Sending…</span>'
        : data.strava.connected ? btn('upload', st === 'error' ? 'Try again' : 'Send to Strava', 'small-btn strava-btn', `data-arg="${r.id}"`)
        : data.server.connected && r.server.status !== 'done' ? btn('save', r.server.status === 'uploading' ? 'Saving…' : 'Save', 'small-btn', `data-arg="${r.id}"`) : '';
      return `<div class="rideRow"><div class="tx">${esc(r.name)}<small>${when(r.start)} · ${mmss(r.movingS)}${r.avgPower != null ? ` · ${r.avgPower} W avg` : ''}${r.recovered ? ' · saved after a crash' : ''}${r.server.status === 'done' ? ' · in your account' : ''}${st === 'error' ? ` · ${esc(r.strava.error)}` : ''}</small></div>${right}</div>`;
    }).join('');
    return `${header('Rides', view.riding ? 'ride' : 'start')}<div class="scroll">${rows || '<p class="empty">No rides yet.</p>'}</div>
      ${data.strava.connected ? '' : `<p class="note">Connect Strava in Settings to send rides there.</p>`}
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
  if (v !== shownView) {
    if (v === 'setup') { setupStep = 1; ftpDraft = data.ftp; }
    if (v !== 'settings') note = '';
  }
  shownView = v;
  const scroll = document.querySelector('.scroll')?.scrollTop || 0;
  $('body').innerHTML = (VIEWS[v] || VIEWS.start)();
  const sc = document.querySelector('.scroll');
  if (sc) sc.scrollTop = scroll;
  if (v === 'ride' && ride) updateRide(ride);
  repaint();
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
  $('rsize').textContent = view.out ? 'Show the small widget' : 'Show the full widgets';
  $('radjl').innerHTML = s.mode === 'free' ? 'Watts<small>5 W per press</small>' : 'Difficulty<small>2 % of the whole workout per press</small>';
  $('radj').textContent = s.mode === 'free' ? Math.round(s.stepTarget) : `${Math.round(s.diff * 100)}%`;
  const lost = gear && ['trainer', 'hr'].filter((k) => gear[k].chosen && gear[k].link === 'lost');
  $('rgear').textContent = lost && lost.length ? `${lost.map((k) => k === 'hr' ? 'Heart rate' : 'Trainer').join(', ')}: reconnecting…` : 'All connected';
  if ($('rpedal')) { $('rpedal').classList.toggle('on', !!s.pedaling); $('rpedal').textContent = s.pedaling ? 'Pedalling' : 'Stopped'; }
}

// ---------- actions ----------

const ACT = {
  close: () => invoke('panel', { view: null }),
  go: (a) => invoke('panel', { view: a }),
  start: (a, kind) => invoke('start', kind === 'free' ? { kind } : kind === 'random' ? { kind, minutes: +a } : { kind, id: a }),
  choose: (a, kind) => invoke('gear_choose', { kind, id: a }),
  retry: (a, kind) => invoke('gear_retry', { kind }),
  cad: (a) => invoke('gear_cadence', { fromTrainer: a === 'trainer' }),
  'setup-next': () => { setupStep = 2; render(); },
  ftp: (a) => { ftpDraft = Math.max(50, Math.min(600, ftpDraft + +a)); render(); },
  ftpset: (a) => { ftpDraft = +a; render(); },
  'setup-done': async () => { await invoke('set_settings', { ftp: ftpDraft }); invoke('setup_done'); },
  pause: () => invoke('toggle_pause'),
  size: () => invoke('bike'),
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
  shadow: async () => { await invoke('set_settings', { strongShadow: !data.strongShadow }); render(true); },
  peek: async () => { await invoke('set_settings', { peek: !data.peek }); render(true); },
  autopause: async (a) => { await invoke('set_settings', { autoPause: +a }); render(true); },
  setftp: async (a) => { await invoke('set_settings', { ftp: data.ftp + +a }); render(true); },
  'strava-on': () => openConnect('strava_connect'),
  'strava-off': async () => { await invoke('strava_disconnect'); render(true); },
  'server-on': () => openConnect('server_connect'),
  'server-off': async () => { await invoke('server_disconnect'); render(true); },
  'server-sync': () => invoke('server_sync'),
  upload: (a) => invoke('strava_upload', { id: a }),
  save: (a) => invoke('server_upload', { id: a }),
  // Discard needs a second tap within 3 s too.
  discard: (a) => {
    if (discardArmed) { discardArmed = false; clearTimeout(discardTimer); return invoke('ride_discard', { id: a }); }
    discardArmed = true;
    render();
    discardTimer = setTimeout(() => { discardArmed = false; if (view.panel === 'summary') render(); }, 3000);
  },
  'open-activity': (a) => invoke('open_activity', { id: +a }),
  folder: () => invoke('open_rides_folder'),
  'reset-layout': () => invoke('reset_layout'),
  quit: () => invoke('quit'),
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

root.addEventListener('click', (e) => {
  const b = e.target.closest('[data-act]');
  if (!b || b.disabled) return;
  const f = ACT[b.dataset.act];
  if (f) f(b.dataset.arg, b.dataset.kind);
});

// ---------- events ----------

listen('view', ({ payload }) => {
  const changed = payload.panel !== view.panel || payload.summary !== view.summary;
  const outChanged = payload.out !== view.out;
  view = payload;
  if (changed) render();
  else if (outChanged && ride) updateRide(ride);
});
listen('gear', ({ payload }) => {
  gear = payload;
  if (['setup', 'gear', 'start'].includes(view.panel)) render();
  else if (view.panel === 'ride' && ride) updateRide(ride);
});
listen('ride', ({ payload }) => {
  const nameChanged = ride && ride.name !== payload.name;
  ride = payload;
  if (view.panel === 'ride') { if (nameChanged) render(); else updateRide(payload); repaint(); }
});
listen('rides', () => { if (['summary', 'rides', 'start'].includes(view.panel)) render(true); });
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
invoke('gear').then((g) => { gear = g; });
invoke('view');
