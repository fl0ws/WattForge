// WattForge's corner: the bike button (start panel / full <-> small widgets), the ride menu
// button, the small widget, and a warning when gear drops out during a ride.
const root = $('root');
const repaint = repainter(root, 'rgba(0, 0, 0, 0.004)', 'rgba(0, 0, 0, 0.008)');
autoFit(root);

let view = { panel: null, out: false, riding: false };
let gear = null;
let ride = null;

$('bike').onclick = () => invoke('bike');
$('mini').onclick = () => invoke('bike');
$('menu').onclick = () => invoke('panel', { view: 'ride' });
$('alertb').onclick = () => invoke('panel', { view: 'gear' });

function linkOf(slot) { return slot && slot.chosen ? slot.link : null; }

function render() {
  const riding = view.riding;
  $('menu').hidden = !riding;
  $('menu').classList.toggle('on', view.panel === 'ride');
  $('bike').classList.toggle('on', riding ? view.out : ['start', 'setup', 'workouts', 'settings', 'rides', 'summary'].includes(view.panel));
  $('mini').hidden = !riding || view.out;

  const links = gear ? [linkOf(gear.trainer), linkOf(gear.hr)].filter(Boolean) : [];
  $('pip').hidden = !links.length;
  $('pip').className = 'pip ' + (links.includes('lost') ? 'lost' : links.some((l) => l !== 'ok') ? 'wait' : '');

  const trLost = linkOf(gear?.trainer) === 'lost', hrLost = linkOf(gear?.hr) === 'lost';
  $('alert').hidden = !riding || !(trLost || hrLost) || ['gear', 'ride'].includes(view.panel);
  $('alertt').innerHTML = trLost
    ? 'Trainer lost: reconnecting…<small>Ride paused. It picks up again, easing back in, when the trainer is back.</small>'
    : 'Heart rate lost: reconnecting…<small>Keep riding; heart rate shows "--" until it\'s back.</small>';
  repaint();
}

function renderMini(s) {
  if (s.mode === 'idle' || $('mini').hidden) return;
  $('mpw').textContent = s.trainerOk ? Math.round(s.power) : '--';
  $('mhr').textContent = s.hrOk ? Math.round(s.hr) : '--';
  const st = s.steps[s.stepIndex], nb = s.steps[s.stepIndex + 1];
  const col = zc(s.stepTarget / s.ftp);
  const paused = { manual: 'Paused', auto: 'Auto-paused', waiting: 'Start pedalling', lost: 'Trainer lost' }[s.pause];
  if (s.mode === 'free' || !st) {
    $('mdot').style.background = col;
    $('mnext').textContent = paused || `Free ride · ${Math.round(s.stepTarget)} W`;
    $('mcd').textContent = mmss(s.t);
    $('mbar').style.width = '0';
    $('mini').classList.remove('alert');
    return;
  }
  const left = s.finished ? 0 : st.t0 + st.dur - s.t;
  if (nb) {
    $('mdot').style.background = zc(nb.from * s.diff);
    $('mnext').textContent = paused || `Next ${stepWatts(nb, s)}`;
    $('mcd').textContent = `in ${mmss(left)} · now ${stepWatts(st, s)}`;
  } else {
    $('mdot').style.background = col;
    $('mnext').textContent = s.finished ? 'Workout done' : paused || 'Last step';
    $('mcd').textContent = s.finished ? 'Finish from the menu' : `${mmss(left)} left`;
  }
  $('mbar').style.width = `${(1 - left / st.dur) * 100}%`;
  $('mbar').style.background = col;
  const alert = nb && left <= 5 && s.pause === 'none' && !s.finished;
  $('mini').classList.toggle('alert', !!alert);
  if (alert) $('mini').style.setProperty('--alert', zc(nb.from * s.diff));
}

listen('view', ({ payload }) => { view = payload; render(); if (ride) renderMini(ride); });
listen('gear', ({ payload }) => { gear = payload; render(); });
listen('ride', ({ payload }) => {
  ride = payload;
  if ((payload.mode !== 'idle') !== view.riding) { view.riding = payload.mode !== 'idle'; render(); }
  renderMini(payload);
  repaint();
});
invoke('gear').then((g) => { gear = g; render(); });
invoke('view');
