// Start screen: get riding in one tap; while riding, the big controls.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

const ZONES = ['--z1', '--z2', '--z3', '--z4', '--z5'];
const zc = (f) => `var(${ZONES[f < 0.60 ? 0 : f <= 0.75 ? 1 : f <= 0.90 ? 2 : f <= 1.05 ? 3 : 4]})`;
const mmss = (s) => {
  s = Math.max(0, Math.round(s));
  const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, ss = String(s % 60).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
};
const pretty = (k) => k.replace(/ctrl/i, 'Ctrl').replace(/shift/i, 'Shift').replace(/Arrow/, '').split('+')
  .map((p) => `<kbd>${p[0].toUpperCase() + p.slice(1)}</kbd>`).join('+');

let home = null;

function miniProfile(steps, total, diff) {
  const x = (t) => (t / total) * 300, y = (f) => 34 - Math.min(f * diff, 1.4) / 1.4 * 32;
  return `<svg viewBox="0 0 300 34" preserveAspectRatio="none" aria-hidden="true">${steps.map((s) =>
    `<path d="M${x(s.t0)},34 L${x(s.t0)},${y(s.from)} L${x(s.t0 + s.dur) + 0.4},${y(s.to)} L${x(s.t0 + s.dur) + 0.4},34 Z" fill="${zc((s.from + s.to) / 2 * diff)}"/>`).join('')}</svg>`;
}

async function loadHome() {
  home = await invoke('home');
  $('trainer').textContent = home.trainer;
  $('freesub').textContent = `Starts at ${Math.round(home.freeWatts)} W · change it with + / − as you go`;
  $('ftp').value = home.ftp;
  $('autopause').value = String(home.autoPause);
  if (!$('autopause').value) $('autopause').value = '10';

  $('workouts').innerHTML = home.workouts.map((w) => `
    <button class="card" data-id="${w.id}">
      <span class="name">${w.name}</span>
      <span class="meta">${Math.round(w.total / 60)} min${w.difficulty !== 1 ? ` · ${Math.round(w.difficulty * 100)}%` : ''}</span>
      ${miniProfile(w.steps, w.total, w.difficulty)}
    </button>`).join('');
  for (const c of document.querySelectorAll('.card')) c.onclick = () => start('workout', { id: c.dataset.id });

  // "Again": repeat whatever was started last (unless that was free ride, which is already one tap).
  const last = home.last || '';
  const again = $('again');
  if (last.startsWith('workout:')) {
    const w = home.workouts.find((w) => w.id === last.slice(8));
    if (w) { again.innerHTML = `Again: <b>${w.name}</b> · ${Math.round(w.difficulty * 100)}%`; again.onclick = () => start('workout', { id: w.id }); }
  } else if (last.startsWith('random:')) {
    const m = +last.slice(7);
    again.innerHTML = `Again: <b>a new random ${m} min</b>`; again.onclick = () => start('random', { minutes: m });
  }
  again.hidden = !again.onclick;

  const k = home.hotkeys;
  const keys = `Works while your video has focus: ${pretty(k.harder)} harder · ${pretty(k.easier)} easier · ${pretty(k.pause)} pause`;
  $('keys').innerHTML = keys; $('keys2').innerHTML = keys;
}

function start(kind, extra = {}) {
  invoke('start', { kind, ...extra });
}

$('free').onclick = () => start('free');
for (const b of document.querySelectorAll('#random button')) b.onclick = () => start('random', { minutes: +b.dataset.min });
$('ftp').onchange = () => invoke('set_settings', { ftp: +$('ftp').value }).then(loadHome);
$('autopause').onchange = () => invoke('set_settings', { autoPause: +$('autopause').value });

// ---------- riding ----------
$('pause').onclick = () => invoke('toggle_pause');
$('stop').onclick = () => invoke('stop').then(loadHome);
$('resetlayout').onclick = () => invoke('reset_layout');
for (const b of document.querySelectorAll('[data-adj]')) b.onclick = () => invoke('adjust', { presses: +b.dataset.adj });
let pedaling = true;
$('pedal').onclick = () => {
  pedaling = !pedaling;
  invoke('sim_pedal', { on: pedaling });
};

let shown = '';
function onState(s) {
  const riding = s.mode !== 'idle';
  const view = riding ? 'riding' : 'idle';
  if (view !== shown) { shown = view; $('idle').hidden = riding; $('riding').hidden = !riding; }
  if (!riding) return;
  $('ridename').textContent = s.name;
  const state = s.finished ? 'Done!' : { manual: 'Paused', auto: 'Auto-paused', waiting: 'Start pedalling to begin' }[s.pause] || '';
  $('ridetime').textContent = `${mmss(s.t)}${s.total ? ` of ${mmss(s.total)}` : ''}${state ? ` · ${state}` : ''}`;
  $('pause').textContent = s.pause === 'none' ? 'Pause' : 'Resume';
  $('adjval').textContent = s.mode === 'free' ? `${Math.round(s.stepTarget)} W` : `${Math.round(s.diff * 100)}%`;
  $('adjhelp').textContent = s.mode === 'free' ? '5 W per press' : '2 % of the whole workout per press';
  $('sim').hidden = s.pedaling == null;
  if (s.pedaling != null) { pedaling = s.pedaling; $('pedal').classList.toggle('on', pedaling); $('pedal').textContent = pedaling ? 'Pedalling' : 'Stopped'; }
}

listen('ride', ({ payload }) => onState(payload));
loadHome().then(() => invoke('snapshot').then(onState));
