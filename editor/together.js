// WattForge website: riding together (#together). Riding buddies (ask, accept, remove) and planned
// rides (a workout at a time with buddies: from 15 minutes before, WattForge offers Join; at the
// time everyone who joined gets a 3-2-1). Invites for right now are sent from the app itself.
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const LOC = 'en-GB';
const mins = (s) => `${Math.round((s || 0) / 60)} min`;

function when(unix) {
  const d = new Date(unix * 1000);
  const t = d.toLocaleTimeString(LOC, { hour: '2-digit', minute: '2-digit' });
  const day = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const today = new Date(); today.setHours(0, 0, 0, 0);
  const days = Math.round((day - today) / 86400000);
  if (days === 0) return `Today at ${t}`;
  if (days === 1) return `Tomorrow at ${t}`;
  return `${d.toLocaleDateString(LOC, { weekday: 'long', day: 'numeric', month: 'long' })} at ${t}`;
}

// Planned rides for the dashboard's right column ('' when there are none).
export function eventsCard(events, myName) {
  const soon = (events || []).filter((e) => e.start * 1000 > Date.now() - 3 * 3600e3);
  if (!soon.length) return '';
  return `<section class="card"><div class="label">Riding together</div>${soon.map((e) => `<a class="rec" href="#together">
    <span>${esc(e.name)}<small class="with">with ${esc([e.mine ? null : e.host, ...e.riders.map((r) => r.name).filter((n) => n !== myName)].filter(Boolean).join(', ') || '…')}</small></span>
    <small>${esc(when(e.start))}</small></a>`).join('')}</section>`;
}

export async function together(el, { req, me }) {
  const myName = me?.display || me?.name || '';
  el.innerHTML = '<p class="fine dashload">Loading…</p>';
  let pals, events, workouts;
  try {
    [pals, events, workouts] = await Promise.all([req('GET', 'api/buddies'), req('GET', 'api/events'), req('GET', 'api/workouts')]);
  } catch (e) {
    el.innerHTML = `<p class="fine">Couldn't load this page (${esc(e.message)}).</p>`;
    return;
  }
  const row = (r, buttons) => `<div class="rowx"><div class="av sm">${esc((r.name || '?')[0].toUpperCase())}</div><div class="tx">${esc(r.name)}</div>${buttons}</div>`;
  const opts = workouts.filter((w) => w.mine || w.fav).concat(workouts.filter((w) => !w.mine && !w.fav));
  const now = new Date(Date.now() + 3600e3);
  now.setMinutes(0, 0, 0);
  const pad = (n) => String(n).padStart(2, '0');
  const dayVal = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
  const timeVal = `${pad(now.getHours())}:00`;

  el.innerHTML = `<div class="tgg">
    <section class="card">
      <h2>Riding buddies</h2>
      <p class="fine">Buddies can ask you to ride along, and only they see how you're doing while you ride together:
        your effort as a share of your own base watt, your heart-rate zone and difficulty. Never your watts or bpm.</p>
      ${pals.incoming.length ? `<div class="label">Asking you</div>${pals.incoming.map((r) => row(r, `<button class="btn sm primary" data-accept="${r.id}">Accept</button><button class="btn sm" data-drop="${r.id}">No thanks</button>`)).join('')}` : ''}
      <div class="label">Your buddies</div>
      ${pals.buddies.map((r) => row(r, `<button class="btn sm danger" data-drop="${r.id}" data-ask="Stop riding together with ${esc(r.name)}?">Remove</button>`)).join('') || '<p class="fine">None yet: ask a rider below.</p>'}
      ${pals.outgoing.length ? `<div class="label">Waiting for an answer</div>${pals.outgoing.map((r) => row(r, `<button class="btn sm" data-drop="${r.id}">Cancel</button>`)).join('')}` : ''}
      <div class="label">Other riders here</div>
      ${pals.riders.map((r) => row(r, `<button class="btn sm" data-add="${r.id}">Ask to ride together</button>`)).join('') || '<p class="fine">Nobody else yet.</p>'}
    </section>
    <section class="card">
      <h2>Planned rides</h2>
      <p class="fine">Pick a workout, a time and who comes along. From 15 minutes before, WattForge shows the ride with
        <b>Join</b>; at the time, everyone who joined starts together with a 3-2-1. Late? You drop in where the others are.
        Each rider rides at their own base watt and difficulty. To ride together right now, start it in WattForge:
        a workout → Ride together.</p>
      ${events.map((e) => `<div class="rowx ev"><div class="tx"><b>${esc(e.name)}</b> · ${mins(e.total)}
          <small>${esc(when(e.start))} · ${e.mine ? 'with ' + esc(e.riders.map((r) => r.name).join(', ')) : `asked by ${esc(e.host)}${e.riders.length > 1 ? ', with ' + esc(e.riders.map((r) => r.name).filter((n) => n !== myName).join(', ')) : ''}`}</small></div>
          <button class="btn sm danger" data-event="${e.id}">${e.mine ? 'Cancel' : "Can't come"}</button></div>`).join('') || '<p class="fine">Nothing planned.</p>'}
      ${!opts.length ? '<p class="fine">To plan a ride you need a workout here: make one under <a href="#workouts">Workouts</a>, or star one another rider shares.</p>'
        : pals.buddies.length ? `<form id="plan" class="planf">
        <div class="label">Plan a ride</div>
        <label class="lab">Workout<select id="pw">${opts.map((w) => `<option value="${esc(w.id)}">${esc(w.name)}${w.mine ? '' : w.owner ? ' · ' + esc(w.owner) : ''}</option>`).join('')}</select></label>
        <div class="two"><label class="lab">Day<input id="pd" type="date" value="${dayVal}" required></label>
          <label class="lab">Time<input id="pt" type="time" value="${timeVal}" required></label></div>
        <div class="lab">With</div>
        <div class="pals">${pals.buddies.map((r) => `<label class="chk"><input type="checkbox" value="${r.id}"${pals.buddies.length === 1 ? ' checked' : ''}> ${esc(r.name)}</label>`).join('')}</div>
        <p class="err" id="perr"></p>
        <button class="btn primary">Plan it</button>
      </form>` : '<p class="fine">Add a riding buddy first.</p>'}
    </section></div>`;

  const again = () => together(el, { req, me });
  const act = (sel, fn) => el.querySelectorAll(sel).forEach((b) => { b.onclick = async () => {
    if (b.dataset.ask && !confirm(b.dataset.ask)) return;
    b.disabled = true;
    try { await fn(b); } catch (e) { alert(e.message); }
    again();
  }; });
  act('[data-add]', (b) => req('POST', 'api/buddies', { user: +b.dataset.add }));
  act('[data-accept]', (b) => req('POST', `api/buddies/${b.dataset.accept}/accept`));
  act('[data-drop]', (b) => req('DELETE', `api/buddies/${b.dataset.drop}`));
  act('[data-event]', (b) => req('DELETE', `api/events/${b.dataset.event}`));
  const form = el.querySelector('#plan');
  if (form) form.onsubmit = async (e) => {
    e.preventDefault();
    const start = Math.round(new Date(`${el.querySelector('#pd').value}T${el.querySelector('#pt').value}`).getTime() / 1000);
    const invite = [...el.querySelectorAll('.pals input:checked')].map((x) => +x.value);
    try {
      await req('POST', 'api/events', { workout: el.querySelector('#pw').value, start, invite });
      again();
    } catch (err) {
      el.querySelector('#perr').textContent = err.message;
    }
  };
}
