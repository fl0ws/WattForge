// WattForge's corner: the bike button (start panel / ride menu), the size button (full <-> small
// widgets while riding), the small widget, and a warning when gear drops out during a ride.
const root = $('root');
const repaint = repainter(root, 'rgba(0, 0, 0, 0.004)', 'rgba(0, 0, 0, 0.008)');
// "Strong shadow" setting (for bright films).
const look = (l) => { document.body.classList.toggle('strong', !!l.strongShadow); for (const c of String(l.dev || '').split(/\s+/).filter(Boolean)) document.body.classList.add(c); repaint(); };
listen('look', ({ payload }) => look(payload));
invoke('look').then(look).catch(() => {});
autoFit(root);

let view = { panel: null, out: false, riding: false };
let gear = null;
let ride = null;

let moving = false;
$('bike').onclick = () => { if (!moving) invoke('bike'); };
$('done').onclick = () => invoke('corner_move', { on: false });

// ---------- where the bike button is (Settings -> Move the button) ----------
function layout(l) {
  root.classList.toggle('fx', !!l.flipX);
  root.classList.toggle('fy', !!l.flipY);
  repaint();
}
listen('corner_layout', ({ payload }) => layout(payload));
listen('corner_moving', ({ payload }) => { moving = !!payload; render(); });
// Mouse drag (a finger is handled in Rust: WebKitGTK gives the page no pointer events for touch).
let drag = null, target = null, raf = 0;
// On Linux Rust follows the pointer itself (WebKitGTK stops sending moves once the pointer leaves
// this small window, so a quick drag lost the button); elsewhere the page does it.
const RUST_DRAG = /Linux/.test(navigator.userAgent);
$('bike').addEventListener('pointerdown', async (e) => {
  if (!moving || e.button !== 0) return;
  if (RUST_DRAG) { invoke('corner_drag_start'); return; }
  const st = await invoke('corner_state');
  drag = { x: st.x, y: st.y, sx: e.screenX, sy: e.screenY };
  $('bike').setPointerCapture(e.pointerId);
});
$('bike').addEventListener('pointermove', (e) => {
  if (!drag) return;
  const r = window.devicePixelRatio || 1;
  target = { x: Math.round(drag.x + (e.screenX - drag.sx) * r), y: Math.round(drag.y + (e.screenY - drag.sy) * r) };
  if (!raf) raf = requestAnimationFrame(() => { raf = 0; if (target) { invoke('corner_drag', target); target = null; } });
});
const endDrag = (e) => { if (drag) { drag = null; $('bike').releasePointerCapture(e.pointerId); } };
$('bike').addEventListener('pointerup', endDrag);
$('bike').addEventListener('pointercancel', endDrag);
$('mini').onclick = () => { if (!moving) invoke('toggle_widgets'); };
$('size').onclick = () => { if (!moving) invoke('toggle_widgets'); };
$('alertb').onclick = () => invoke('panel', { view: 'gear' });

function linkOf(slot) { return slot && slot.chosen ? slot.link : null; }

function render() {
  const riding = view.riding;
  root.classList.toggle('moving', moving);
  $('hint').hidden = $('done').hidden = !moving;
  if (moving) { // show what goes beside the button, so the flip can be seen
    $('size').hidden = false; $('mini').hidden = false; $('alert').hidden = true; $('pip').hidden = true;
    $('bike').classList.remove('on');
    repaint();
    return;
  }
  // The bike button opens the menu; this one switches between the full and the small widgets.
  $('size').hidden = !riding;
  // (SVG elements have no .hidden property: set the attribute.)
  $('ishrink').toggleAttribute('hidden', !view.out); $('igrow').toggleAttribute('hidden', !!view.out);
  $('size').setAttribute('aria-label', view.out ? 'Small widget' : 'Full widgets');
  $('bike').classList.toggle('on', !!view.panel && view.panel !== 'connect');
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
  put($('mpw'), 'textContent', String(s.trainerOk ? Math.round(s.power) : '--'));
  put($('mhr'), 'textContent', String(s.hrOk ? Math.round(s.hr) : '--'));
  const st = s.steps[s.stepIndex], nb = s.steps[s.stepIndex + 1];
  const col = zc(s.stepTarget / s.ftp);
  const paused = { manual: 'Paused', auto: 'Auto-paused', waiting: 'Start pedalling', lost: 'Trainer lost' }[s.pause];
  if (s.mode === 'free' || !st) {
    put($('mnext').style, 'color', paused ? '#fff' : String(col));
    put($('mnext'), 'textContent', String(paused || `Free ride · ${Math.round(s.stepTarget)} W`));
    put($('mcd'), 'textContent', String(mmss(s.t)));
    put($('mbar').style, 'width', String('0'));
    if (put.changed('mini#alert', false)) $('mini').classList.remove('alert');
    return;
  }
  const left = s.finished ? 0 : st.t0 + st.dur - s.t;
  if (nb) {
    put($('mnext').style, 'color', paused ? '#fff' : String(zc(nb.from * s.diff)));
    put($('mnext'), 'textContent', String(paused || `Next ${stepWatts(nb, s)}`));
    put($('mcd'), 'textContent', String(`in ${mmss(left)} · now ${stepWatts(st, s)}`));
  } else {
    put($('mnext').style, 'color', '#fff');
    put($('mnext'), 'textContent', String(s.finished ? 'Workout done' : paused || 'Last step'));
    put($('mcd'), 'textContent', String(s.finished ? 'Finish from the menu' : `${mmss(left)} left`));
  }
  put($('mbar').style, 'width', `${Math.round(left / st.dur * 200) / 2}%`);
  put($('mbar').style, 'background', String(col));
  const alert = nb && left <= 5 && s.pause === 'none' && !s.finished;
  if (put.changed('mini#alert', !!alert)) $('mini').classList.toggle('alert', !!alert);
  if (alert && put.changed('mini#alertcol', nb.from * s.diff)) $('mini').style.setProperty('--alert', zc(nb.from * s.diff));
}

listen('view', ({ payload }) => { view = payload; render(); if (ride) renderMini(ride); });
listen('gear', ({ payload }) => { gear = payload; render(); });
listen('ride', ({ payload }) => {
  ride = payload;
  if ((payload.mode !== 'idle') !== view.riding) { view.riding = payload.mode !== 'idle'; render(); }
  renderMini(payload);
  if (DIRTY) repaint();
});
ready().then(async () => {
  const st = await invoke('corner_state');
  moving = st.moving; layout(st);
  gear = await invoke('gear'); render(); invoke('view');
});
