// WattForge website: the dashboard (start page when signed in). An activity log of the rider's
// rides (sent from WattForge with Save), totals, personal records and milestones. Everything is
// worked out here from GET api/rides, so weeks and days follow the browser's own clock.
import { ZONES, zoneOf } from './formats.js';
import { eventsCard } from './together.js';

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const LOC = 'en-GB';
const DAY = 86400000;

// ---------- formatting ----------
function hm(s) {
  s = Math.round(s || 0);
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60);
  return h ? `${h}h ${m}m` : m >= 10 ? `${m}m` : `${m}m ${s % 60}s`;
}
const hours = (s) => (s / 3600 >= 100 ? Math.round(s / 3600) : (s / 3600).toFixed(1));
const km = (v) => (v >= 100 ? Math.round(v).toLocaleString(LOC) : (v || 0).toFixed(1));
const int = (v) => Math.round(v || 0).toLocaleString(LOC);
const dur = (secs) => (secs < 60 ? `${secs} s` : `${secs / 60} min`);
const shortDate = (d) => d.toLocaleDateString(LOC, { day: 'numeric', month: 'short', year: d.getFullYear() === new Date().getFullYear() ? undefined : 'numeric' });
function longWhen(d) {
  const t = d.toLocaleTimeString(LOC, { hour: '2-digit', minute: '2-digit' });
  const days = Math.round((dayStart(new Date()) - dayStart(d)) / DAY);
  if (days === 0) return `Today at ${t}`;
  if (days === 1) return `Yesterday at ${t}`;
  return `${d.toLocaleDateString(LOC, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' })} at ${t}`;
}
const dayStart = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate());
function weekStart(d) {
  const s = dayStart(d);
  s.setDate(s.getDate() - ((s.getDay() + 6) % 7)); // Monday
  return s;
}
const weekKey = (d) => weekStart(d).getTime();

// ---------- icons (inline, currentColor) ----------
const I = {
  bike: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="5.5" cy="16" r="3.5"/><circle cx="18.5" cy="16" r="3.5"/><path d="M5.5 16 9 8.5h6.5L18.5 16M9 8.5 12 16h-1M14 6h2.5"/></svg>',
  flame: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M12 2c1 4 5 5.5 5 11a5 5 0 0 1-10 0c0-2.6 1.4-4.2 2.5-5.3.2 1.6.9 2.8 2 3.3C11 8 11 5 12 2z"/></svg>',
  medal: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"><path d="M7 2h10l-3 7h-4zM8.5 2 12 9l3.5-7"/><circle cx="12" cy="15" r="6"/><path d="M12 12v6"/></svg>',
  flag: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><path d="M5 21V4M5 4h11l-2 4 2 4H5"/></svg>',
  heart: '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M12 20.5s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.6a4.3 4.3 0 0 1 7.5 2.7c0 5.6-7.5 10.2-7.5 10.2z"/></svg>',
};

// ---------- the numbers ----------
const MILESTONES = [
  { key: 'km', unit: 'km', steps: [100, 250, 500, 1000, 2500, 5000, 10000, 25000, 50000], text: (n) => `${int(n)} km ridden in total` },
  { key: 'rides', unit: 'rides', steps: [1, 10, 25, 50, 100, 250, 500, 1000], text: (n) => (n === 1 ? 'Your first WattForge ride' : `${int(n)} rides`) },
  { key: 'hours', unit: 'h', steps: [10, 25, 50, 100, 250, 500, 1000], text: (n) => `${int(n)} hours in the saddle` },
  { key: 'streak', unit: 'weeks', steps: [4, 8, 12, 26, 52, 104], text: (n) => `${n} weeks in a row` },
];
const LONG = [[3600, 'Your first 1-hour ride'], [7200, 'Your first 2-hour ride'], [10800, 'Your first 3-hour ride']];

/** Rides oldest first, with what each one achieved; plus records, totals and milestones. */
export function analyse(list) {
  const rides = list.filter((r) => r.start).map((r) => ({ ...r, date: new Date(r.start), ach: [] }))
    .sort((a, b) => a.date - b.date);
  const best = {}; // secs -> {watts, ride}
  const rec = { long: null, far: null, kj: null };
  const sum = { km: 0, rides: 0, hours: 0, streak: 0 };
  const reached = [];
  let lastWeek = null, streak = 0;
  for (const r of rides) {
    // personal bests (only once there's something to beat)
    for (const b of r.best || []) {
      const prev = best[b.secs];
      if (prev && b.watts > prev.watts) r.ach.push({ kind: 'pb', text: `Best ${dur(b.secs)} power ever: ${b.watts} W`, short: `${dur(b.secs)} ${b.watts} W` });
      if (!prev || b.watts > prev.watts) best[b.secs] = { watts: b.watts, ride: r };
    }
    const n = rides.indexOf(r);
    const beat = (k, v, text) => {
      if (v == null || v <= 0) return;
      if (rec[k] && v > rec[k].v && n >= 3) r.ach.push({ kind: 'pb', text });
      if (!rec[k] || v > rec[k].v) rec[k] = { v, ride: r };
    };
    beat('long', r.movingS, `Your longest ride yet: ${hm(r.movingS)}`);
    beat('far', r.distanceKm, `Your furthest ride yet: ${km(r.distanceKm)} km`);
    beat('kj', r.kj, `Most energy in one ride: ${int(r.kj)} kJ`);
    for (const [secs, text] of LONG) {
      if (r.movingS >= secs && !rides.slice(0, n).some((x) => x.movingS >= secs)) r.ach.push({ kind: 'ms', text });
    }
    // milestones: totals crossing a step on this ride
    const wk = weekKey(r.date);
    if (wk !== lastWeek) { streak = lastWeek != null && wk - lastWeek <= 7 * DAY + 3600000 ? streak + 1 : 1; lastWeek = wk; }
    const before = { ...sum };
    sum.km += r.distanceKm || 0; sum.rides += 1; sum.hours += (r.movingS || 0) / 3600; sum.streak = streak;
    for (const m of MILESTONES) {
      for (const step of m.steps) {
        if (before[m.key] < step && sum[m.key] >= step) {
          const a = { kind: 'ms', text: m.text(step) };
          r.ach.push(a);
          reached.push({ ...a, ride: r });
        }
      }
    }
  }
  // the current streak: weeks in a row up to this week (or last week, while this one is still open)
  const weeks = new Set(rides.map((r) => weekKey(r.date)));
  let cur = 0, w = weekStart(new Date());
  if (!weeks.has(w.getTime())) w = new Date(w.getTime() - 7 * DAY);
  while (weeks.has(weekStart(w).getTime())) { cur++; w = new Date(weekStart(w).getTime() - 3 * DAY); }
  const next = MILESTONES.filter((m) => m.key !== 'streak').map((m) => {
    const have = sum[m.key], step = m.steps.find((s) => s > have);
    return step && { text: m.text(step), have, step, unit: m.unit, from: [0, ...m.steps].filter((s) => s <= have).pop() };
  }).filter(Boolean);
  return { rides, best, rec, reached: reached.reverse(), streak: cur, next };
}

function totals(rides, from) {
  const t = { rides: 0, secs: 0, km: 0, kj: 0, tss: 0 };
  for (const r of rides) {
    if (from && r.date < from) continue;
    t.rides++; t.secs += r.movingS || 0; t.km += r.distanceKm || 0; t.kj += r.kj || 0; t.tss += r.tss || 0;
  }
  return t;
}

// ---------- pieces ----------
/** A ride's power as bars coloured by effort (watts / the base watt of that ride). */
function traceSvg(r, ftp, h = 64) {
  const tr = (r.trace || []).filter((v) => v != null);
  if (!tr.length) return '';
  const base = r.ftp || ftp, all = r.trace, top = Math.max(base * 1.4, ...tr) * 1.05, w = 1000 / all.length;
  const bars = all.map((v, i) => (v == null ? '' : `<rect x="${(i * w).toFixed(1)}" y="${(h - (v / top) * h).toFixed(1)}" width="${(w + 0.6).toFixed(1)}" height="${((v / top) * h).toFixed(1)}" fill="${zoneOf(v / base).color}"/>`)).join('');
  return `<svg class="trace" viewBox="0 0 1000 ${h}" preserveAspectRatio="none" aria-hidden="true">${bars}</svg>`;
}

const stat = (label, value, unit = '') => (value == null || value === '' ? '' : `<div class="st"><span>${label}</span><b>${value}${unit ? `<small>${unit}</small>` : ''}</b></div>`);

function rideStats(r) {
  return stat('Distance', r.distanceKm ? km(r.distanceKm) : null, 'km') + stat('Time', hm(r.movingS))
    + stat('Avg power', r.avgPower, 'W') + stat('Energy', r.kj != null ? int(r.kj) : null, 'kJ')
    + stat('Avg heart rate', r.avgHr, 'bpm');
}

function achList(r, compact = true) {
  if (!r.ach.length) return '';
  let list = r.ach;
  const pbs = list.filter((a) => a.short);
  if (compact && pbs.length > 1) { // several power bests on one ride: one line
    list = [{ kind: 'pb', text: `${pbs.length} power bests: ${pbs.map((a) => a.short).join(' · ')}` }, ...list.filter((a) => !a.short)];
  }
  return `<ul class="ach">${list.map((a) => `<li class="${a.kind}">${a.kind === 'pb' ? I.medal : I.flag}<span>${esc(a.text)}</span></li>`).join('')}</ul>`;
}

function card(r, ftp) {
  const tags = [r.test && 'Ramp test', r.recovered && 'Recovered after a crash'].filter(Boolean);
  return `<article class="ride" data-ride="${esc(r.id)}" tabindex="0">
    <div class="rh"><span class="ic">${I.bike}</span><div class="rt"><div class="when">${esc(longWhen(r.date))}</div>
      <h3>${esc(r.name)}</h3></div>${tags.map((t) => `<span class="tag">${t}</span>`).join('')}</div>
    <div class="nums">${rideStats(r)}</div>
    ${traceSvg(r, ftp)}
    ${achList(r)}</article>`;
}

function weekStrip(a) {
  const mon = weekStart(new Date()), today = dayStart(new Date()).getTime();
  const days = new Set(a.rides.map((r) => dayStart(r.date).getTime()));
  const cells = [...Array(7)].map((_, i) => {
    const d = new Date(mon); d.setDate(mon.getDate() + i);
    const t = d.getTime();
    return `<div class="dc"><span>${'MTWTFSS'[i]}</span><i class="${days.has(t) ? 'on' : ''}${t === today ? ' today' : ''}">${days.has(t) ? I.bike : d.getDate()}</i></div>`;
  }).join('');
  return `<div class="streak"><div class="fl ${a.streak ? 'on' : ''}">${I.flame}<b>${a.streak}</b><small>week${a.streak === 1 ? '' : 's'}</small></div><div class="days">${cells}</div></div>`;
}

function weeksChart(a) {
  const n = 12, now = weekStart(new Date());
  const weeks = [...Array(n)].map((_, i) => {
    const s = new Date(now); s.setDate(now.getDate() - 7 * (n - 1 - i));
    const e = new Date(s); e.setDate(s.getDate() + 7);
    const rs = a.rides.filter((r) => r.date >= s && r.date < e);
    return { s, secs: rs.reduce((x, r) => x + (r.movingS || 0), 0), km: rs.reduce((x, r) => x + (r.distanceKm || 0), 0), n: rs.length };
  });
  const top = Math.max(3600, ...weeks.map((w) => w.secs));
  const bw = 100 / n;
  const bars = weeks.map((w, i) => `<rect x="${i * bw + bw * 0.18}" y="${60 - (w.secs / top) * 56}" width="${bw * 0.64}" height="${Math.max(w.secs ? 1.5 : 0.6, (w.secs / top) * 56)}" rx="0.8" class="${i === n - 1 ? 'now' : ''}${w.secs ? '' : ' none'}"><title>Week of ${shortDate(w.s)}: ${w.n} ride${w.n === 1 ? '' : 's'}, ${hm(w.secs)}, ${km(w.km)} km</title></rect>`).join('');
  const avg = weeks.reduce((x, w) => x + w.secs, 0) / n;
  return `<svg class="weeks" viewBox="0 0 100 60" preserveAspectRatio="none">${bars}</svg>
    <div class="wl"><span>${shortDate(weeks[0].s)}</span><span>This week</span></div>
    <p class="fine">Average ${hm(avg)} a week over the last 12 weeks.</p>`;
}

const PERIODS = [['week', 'This week'], ['month', 'This month'], ['year', 'This year'], ['all', 'All time']];
function periodFrom(p) {
  const now = new Date();
  return p === 'week' ? weekStart(now) : p === 'month' ? new Date(now.getFullYear(), now.getMonth(), 1)
    : p === 'year' ? new Date(now.getFullYear(), 0, 1) : null;
}
function totalsCard(a, period) {
  const t = totals(a.rides, periodFrom(period));
  return `<div class="seg">${PERIODS.map(([k, l]) => `<button data-period="${k}" class="${k === period ? 'on' : ''}">${l}</button>`).join('')}</div>
    <div class="tot">${stat('Rides', int(t.rides))}${stat('Time', hm(t.secs))}${stat('Distance', km(t.km), 'km')}${stat('Energy', int(t.kj), 'kJ')}${t.tss ? stat('Training load', int(t.tss)) : ''}</div>`;
}

function recordsCard(a) {
  const row = (label, v, r) => (r ? `<button class="rec" data-ride="${esc(r.id)}"><span>${label}</span><b>${v}</b><small>${shortDate(r.date)}</small></button>` : '');
  const bests = [5, 60, 300, 1200].map((s) => a.best[s] && row(`Best ${dur(s)}`, `${a.best[s].watts} W`, a.best[s].ride)).join('');
  const other = row('Longest ride', a.rec.long && hm(a.rec.long.v), a.rec.long?.ride) + row('Furthest', a.rec.far && `${km(a.rec.far.v)} km`, a.rec.far?.ride)
    + row('Most energy', a.rec.kj && `${int(a.rec.kj.v)} kJ`, a.rec.kj?.ride);
  return bests + other || '<p class="fine">Your best efforts show up here after a few rides.</p>';
}

function milestonesCard(a) {
  const next = a.next.map((m) => `<div class="next"><div class="nt"><span>${esc(m.text)}</span><small>${m.unit === 'rides' ? int(m.step - m.have) : km(m.step - m.have)} ${m.unit} to go</small></div>
    <div class="bar"><i style="width:${Math.max(2, ((m.have - m.from) / (m.step - m.from)) * 100).toFixed(1)}%"></i></div></div>`).join('');
  const got = a.reached.slice(0, 5).map((m) => `<button class="rec" data-ride="${esc(m.ride.id)}">${I.flag}<span>${esc(m.text)}</span><small>${shortDate(m.ride.date)}</small></button>`).join('');
  return `${next}${got ? `<div class="label sub">Reached</div>${got}` : ''}`;
}

// ---------- one ride ----------
function bigChart(r, ftp) {
  const p = r.trace || [], hr = r.hrTrace || [];
  if (!p.some((v) => v != null)) return '<p class="fine">No power graph for this ride (sent from an older WattForge).</p>';
  const base = r.ftp || ftp, W = 1000, H = 220;
  const top = Math.max(base * 1.4, ...p.filter((v) => v != null)) * 1.05, w = W / p.length;
  const bars = p.map((v, i) => (v == null ? '' : `<rect x="${(i * w).toFixed(1)}" y="${(H - (v / top) * H).toFixed(1)}" width="${(w + 0.6).toFixed(1)}" height="${((v / top) * H).toFixed(1)}" fill="${zoneOf(v / base).color}" opacity="0.9"/>`)).join('');
  const hv = hr.filter((v) => v != null), lo = Math.min(...hv) - 10, hi = Math.max(...hv) + 5;
  const line = hv.length ? `<polyline fill="none" stroke="var(--red)" stroke-width="2" vector-effect="non-scaling-stroke" points="${hr.map((v, i) => (v == null ? '' : `${((i + 0.5) * W / hr.length).toFixed(1)},${(H - ((v - lo) / (hi - lo)) * H * 0.9).toFixed(1)}`)).filter(Boolean).join(' ')}"/>` : '';
  const y = H - (base / top) * H;
  return `<div class="bigc"><svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none">
      <line x1="0" x2="${W}" y1="${y}" y2="${y}" style="stroke:var(--grid2)" stroke-dasharray="6 6" vector-effect="non-scaling-stroke"/>${bars}${line}</svg>
    <span class="lbl" style="top:calc(${(y / H) * 100}% - 17px)">${Math.round(base)} W base</span></div>
    <div class="wl"><span>0:00</span>${hv.length ? `<span class="hrkey">${I.heart} heart rate</span>` : ''}<span>${hm(r.movingS)}</span></div>`;
}

function rideView(a, r, ftp) {
  const n = a.rides.indexOf(r);
  const earlier = a.rides.slice(0, n);
  const bests = (r.best || []).map((b) => {
    const prev = Math.max(0, ...earlier.flatMap((x) => (x.best || []).filter((y) => y.secs === b.secs).map((y) => y.watts)));
    const pb = earlier.length && b.watts > prev;
    return `<div class="bst${pb ? ' pb' : ''}"><span>${dur(b.secs)}</span><b>${b.watts}<small>W</small></b>${pb ? `<em>${I.medal} best ever</em>` : prev ? `<small>best ${prev} W</small>` : ''}</div>`;
  }).join('');
  const zt = (r.hrZones || []).reduce((x, s) => x + s, 0);
  const NAMES = ['Easy', 'Steady', 'Tempo', 'Threshold', 'Very hard'];
  const zones = zt ? r.hrZones.map((s, i) => `<div class="zr"><span>Z${i + 1} ${NAMES[i]}</span><div class="bar"><i style="width:${(s / zt) * 100}%;background:${ZONES[i].color}"></i></div><b>${hm(s)}</b></div>`).join('') : '';
  return `<div class="one">
    <a class="backl" href="#">← All rides</a>
    <div class="rh"><span class="ic">${I.bike}</span><div class="rt"><div class="when">${esc(longWhen(r.date))}</div><h2>${esc(r.name)}</h2></div>
      ${r.test ? '<span class="tag">Ramp test</span>' : ''}</div>
    <div class="nums big">${rideStats(r)}${stat('Normalized power', r.np, 'W')}${stat('Training load', r.tss != null ? Math.round(r.tss) : null)}
      ${stat('Intensity', r.intensity != null ? Math.round(r.intensity * 100) : null, '%')}${stat('Max power', r.maxPower, 'W')}${stat('Avg cadence', r.avgCadence, 'rpm')}${stat('Max heart rate', r.maxHr, 'bpm')}</div>
    ${achList(r, false)}
    ${bigChart(r, ftp)}
    ${bests ? `<div class="label sub">Best efforts</div><div class="bests">${bests}</div>` : ''}
    ${zones ? `<div class="label sub">Heart-rate zones</div><div class="zones2">${zones}</div>` : ''}
    ${r.ftpSuggest ? `<p class="fine">This ride points to a base watt of <b>${r.ftpSuggest} W</b>${r.ftp ? ` (it was ${Math.round(r.ftp)} W)` : ''}.</p>` : ''}
    <div class="acts2"><a class="btn" href="api/rides/${encodeURIComponent(r.id)}.fit" download>Download .fit</a>
      <button class="btn danger" id="rdel">Delete from the website</button></div></div>`;
}

// ---------- the page ----------
let period = 'month';

/** Draws the dashboard into `el`. `rideId`: show that ride instead of the log. */
export async function dashboard(el, { req, me, ftp, rideId }) {
  const myName = me?.display || me?.name || '';
  el.innerHTML = '<p class="fine dashload">Loading your rides…</p>';
  let list, plan, events;
  try {
    const today = new Date(Date.now() - new Date().getTimezoneOffset() * 60000).toISOString().slice(0, 10);
    [list, plan, events] = await Promise.all([req('GET', 'api/rides'), req('GET', `api/plan?from=${today}&days=7`).catch(() => []), req('GET', 'api/events').catch(() => [])]);
  } catch (e) {
    el.innerHTML = `<p class="fine">Couldn't load your rides (${esc(e.message)}).</p>`;
    return;
  }
  const a = analyse(list);
  const ride = rideId && a.rides.find((r) => r.id === rideId);
  const feed = [...a.rides].reverse();
  const all = totals(a.rides);
  const latest = feed[0];
  const center = ride ? rideView(a, ride, ftp)
    : feed.length ? feed.map((r) => card(r, ftp)).join('')
      : `<div class="card emptyd"><h3>No rides here yet</h3><p>Ride with WattForge, then tap <b>Save</b> on the summary: the ride shows up here with its power graph, best efforts and totals.</p>
        <p>Not connected yet? Open <b>${esc(myName || 'your name')} ▾</b> (top right) → Show a code, and type it in WattForge under Settings → Your account.</p></div>`;
  el.innerHTML = `<div class="dashg">
    <div class="col l">
      <section class="card me"><div class="av">${esc((myName || '?')[0].toUpperCase())}</div><h2>${esc(myName)}</h2>
        <div class="trio">${stat('Rides', int(all.rides))}${stat('Hours', hours(all.secs))}${stat('km', km(all.km))}</div>
        ${latest ? `<div class="latest"><span class="label">Latest ride</span><button class="lk" data-ride="${esc(latest.id)}"><b>${esc(latest.name)}</b> · ${shortDate(latest.date)}</button></div>` : ''}
        <div class="label">Your streak</div>${weekStrip(a)}</section>
      <section class="card"><div class="label">Last 12 weeks</div>${weeksChart(a)}</section>
    </div>
    <div class="col c">${center}</div>
    <div class="col r">
      ${eventsCard(events, myName)}
      ${plan.length ? `<section class="card"><div class="label">Coming up</div>${plan.map((p) => `<a class="rec" href="#workouts=${encodeURIComponent(p.workout)}"><span>${esc(p.name)}</span><small>${new Date(p.day + 'T12:00').toLocaleDateString(LOC, { weekday: 'short', day: 'numeric', month: 'short' })}</small></a>`).join('')}</section>` : ''}
      <section class="card"><div class="label">Totals</div><div id="tots">${totalsCard(a, period)}</div></section>
      <section class="card"><div class="label">Personal records</div>${recordsCard(a)}</section>
      <section class="card"><div class="label">Milestones</div>${milestonesCard(a)}</section>
    </div></div>`;
  const go = (id) => { location.hash = `ride=${encodeURIComponent(id)}`; };
  el.querySelectorAll('[data-ride]').forEach((x) => {
    x.onclick = (e) => { if (!e.target.closest('a')) go(x.dataset.ride); };
    x.onkeydown = (e) => { if (e.key === 'Enter') go(x.dataset.ride); };
  });
  const wireTots = () => el.querySelectorAll('[data-period]').forEach((b) => { b.onclick = () => { period = b.dataset.period; el.querySelector('#tots').innerHTML = totalsCard(a, period); wireTots(); }; });
  wireTots();
  if (ride) {
    el.querySelector('#rdel').onclick = async () => {
      if (!confirm('Delete this ride from the website? The copy on the WattForge device stays.')) return;
      await req('DELETE', `api/rides/${encodeURIComponent(ride.id)}`);
      location.hash = '';
    };
  }
  if (rideId && !ride) location.hash = '';
  el.scrollTop = 0;
}
