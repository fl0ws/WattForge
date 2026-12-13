// Riding together: the partners' widget. Big with the full widgets (with friends on there's rarely a
// film), one line with the small widget. Data: the `together` event (together.rs `view`).
const el = $('w');
const ZC = ['var(--z1)', 'var(--z2)', 'var(--z3)', 'var(--z4)', 'var(--z5)'];
const HEART = (c) => `<svg class="ht" viewBox="0 0 24 24" style="fill:${c}"><path d="M12 20.5s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.6a4.3 4.3 0 0 1 7.5 2.7c0 5.6-7.5 10.2-7.5 10.2z"/></svg>`;
const PAUSE_I = (px) => `<svg viewBox="0 0 24 24" style="width:${px}px;height:${px}px;vertical-align:-2px;fill:#fff"><rect x="6" y="5" width="4" height="14"/><rect x="14" y="5" width="4" height="14"/></svg>`;
const STATUS = { paused: ['Paused', 'Back in a moment'], waiting: ['Getting going', 'Not pedalling yet'], lost: ['Trainer lost', 'Reconnecting…'], gone: ['Connection lost', 'Riding on without them in a bit'] };

let T = null, view = { out: true }, ride = null;
const repaint = repainter(el, 'rgba(0, 0, 0, 0.004)', 'rgba(0, 0, 0, 0.008)');
autoFit(el);

function spark(trail) {
  const bars = [];
  const pad = 40 - trail.length;
  for (let i = 0; i < 40; i++) {
    const f = i < pad ? 0 : trail[i - pad];
    bars.push(`<i style="height:${Math.max(4, Math.min(1, f / 1.2) * 100)}%;background:${f ? zc(f) : 'rgba(255,255,255,.25)'}"></i>`);
  }
  return `<div class="spark">${bars.join('')}</div>`;
}

// The course: 100 m either side of you (the gap is capped at ~200 m and slowly closes).
function course(list, me, small) {
  const span = small ? 120 : 100;
  const pos = (gap) => 50 + Math.max(-1, Math.min(1, gap / span)) * 44;
  const others = list.filter((r) => !r.me).map((r) => ({ ...r, gap: r.dist - me.dist })).sort((a, b) => a.gap - b.gap);
  const dots = others.map((r, i) => `${small ? '' : `<span class="tag ink ${i % 2 ? 'below' : ''}" style="left:${pos(r.gap)}%">${esc(r.name)}</span>`}
      <span class="dot other ink ${r.status !== 'riding' ? 'held' : ''}" style="left:${pos(r.gap)}%">${esc((r.name || '?')[0].toUpperCase())}</span>`).join('');
  return `<div class="course"><div class="road"></div>${dots}
    ${small ? '' : '<span class="tag ink below" style="left:50%">You</span>'}<span class="dot me" style="left:50%">${esc((me.name || '?')[0].toUpperCase())}</span></div>`;
}

function card(r) {
  const head = `<div class="nm ink">${esc(r.name)}${r.me ? '<span class="you">YOU</span>' : ''}</div>`;
  const st = r.status === 'riding' ? null : STATUS[r.status];
  if (st && !r.me) return `<div class="card">${head}<div class="paused ink">${r.status === 'paused' ? PAUSE_I(30) + ' ' : ''}${st[0]}<small>${st[1]}</small></div>${spark(r.trail || [])}</div>`;
  const z = (r.zone || 0) - 1;
  return `<div class="card">${head}
    <div class="eff ink num" style="color:${zc(r.eff || 0)}">${Math.round((r.eff || 0) * 100)}<small>% of own base</small></div>
    ${spark(r.trail || [])}
    <div class="row2 ink">${HEART(z >= 0 ? ZC[z] : 'rgba(255,255,255,.5)')}<span class="zb">${ZC.map((c, i) => `<i style="${i <= z ? `background:${c}` : ''}"></i>`).join('')}</span>
      <span>· at <b class="num">${Math.round((r.diff || 1) * 100)} %</b></span></div>
    ${r.eased ? '<div class="eased ink">Easing off: heart rate over the limit</div>' : ''}</div>`;
}

function html() {
  const s = T && T.session;
  if (!s) return '';
  const list = s.riders || [];
  const me = list.find((r) => r.me) || { name: '?', dist: 0 };
  const others = list.filter((r) => !r.me);
  const c = s.clock || {};
  const names = (a) => a.length > 1 ? `${a.slice(0, -1).join(', ')} and ${a[a.length - 1]}` : a[0] || '';
  // Not started yet: waiting for buddies to join, or for everyone to pedal.
  const waitJoin = !c.ran && s.pending && s.pending.length;
  if (!view.out) {
    const r = others[0];
    if (waitJoin || !r) return `<div class="mini ink"><span class="nm">Together</span><span class="gap2">Waiting for ${esc(names(s.pending || []) || 'your buddies')}…</span></div>`;
    if (c.count) return `<div class="mini ink"><span class="nm">Together in</span><span class="eff num">${Math.ceil(c.count)}</span></div>`;
    return `<div class="mini ink"><span class="nm">${esc(r.name)}</span>
      ${r.status !== 'riding' ? `<span class="gap2">${PAUSE_I(15)} ${STATUS[r.status] ? STATUS[r.status][0] : ''} · on hold</span>`
        : `<span class="eff num" style="color:${zc(r.eff || 0)}">${Math.round((r.eff || 0) * 100)}%</span>${course(list, me, true)}`}</div>`;
  }
  let mid;
  const held = (c.held || []).filter((n) => n !== me.name);
  if (waitJoin) {
    mid = `<div class="banner ink">Waiting for ${esc(names(s.pending))} to join<small>Warm up meanwhile: the workout starts with a 3-2-1 once everyone's in and pedalling.</small>
      ${s.hostMe ? '<button class="go" id="go">Start without them</button>' : ''}</div>`;
  } else if (!c.ran && !c.count) {
    mid = `<div class="banner ink">${me.status === 'riding' ? `Waiting for ${esc(names(held) || 'the others')} to pedal` : 'Start pedalling'}<small>The workout starts with a 3-2-1 once everyone's pedalling${s.startsAt && Date.now() / 1000 < s.startsAt ? ` (at ${new Date(s.startsAt * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })})` : ''}.</small></div>`;
  } else if (!c.running && !c.count && !c.done) {
    const target = ride ? Math.round(ride.target) : null;
    mid = held.length
      ? `<div class="banner ink">Workout on hold<small>${esc(names(held))} ${held.length > 1 ? 'are' : 'is'} taking a break. ${target ? `Keep spinning at ${target} W` : 'Keep spinning'} or take a breather: you go on together.</small></div>`
      : `<div class="banner ink">You're on a break<small>The others wait for you. Pedal to go on together.</small></div>`;
  } else {
    mid = others.length ? `<div class="gap ink">You're ${others.map((r) => { const g = r.dist - me.dist; return `<b class="num">${Math.round(Math.abs(g))} m</b> ${g <= 0 ? 'ahead of' : 'behind'} ${esc(r.name)}`; }).join(' · ')}</div>`
      : '<div class="gap ink">The others have left: you ride on alone.</div>';
  }
  const count = c.count ? `<div class="count ink">${c.ran ? 'Everyone\'s pedalling: together again in' : 'Here we go in'}<b class="num">${Math.ceil(c.count)}</b></div>` : '';
  const km = s.courseLen ? `<span class="km ink num">${(me.dist / 1000).toFixed(1)}<small>of ${(s.courseLen / 1000).toFixed(0)} km</small></span>` : '';
  return `<div class="tg"><div class="hd"><span class="lbl ink">Riding together · ${esc(s.workout && s.workout.name)}</span><span class="grow"></span>${km}</div>
    <div style="position:relative">${c.count ? '<div class="course"></div>' : course(list, me, false)}${count}</div>
    ${mid}<div class="cards">${list.map(card).join('')}</div></div>`;
}

let last = '';
function render() {
  const h = html();
  if (h === last) return;
  last = h;
  el.innerHTML = h;
  const go = $('go');
  if (go) go.onclick = () => invoke('together_go').catch((e) => invoke('log', { msg: `together_go: ${e}` }));
  repaint();
}

// ---------- drag (no window manager owns this window) ----------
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
  repaint();
  invoke('drag_end');
};
el.addEventListener('pointerup', endDrag);
el.addEventListener('pointercancel', endDrag);

listen('together', ({ payload }) => { T = payload; render(); });
listen('view', ({ payload }) => { view = payload; render(); });
listen('ride', ({ payload }) => { ride = payload; });
const look = (l) => { document.body.classList.toggle('strong', !!l.strongShadow); repaint(); };
listen('look', ({ payload }) => look(payload));
ready().then(async () => {
  T = await invoke('together_state');
  invoke('look').then(look).catch(() => {});
  invoke('view');
  render();
});
