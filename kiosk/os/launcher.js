// WattForge OS home screen. Talks to wfos.py (same origin). Opened from a plain file server
// (no API), it runs on demo data so the design can be looked at anywhere.
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const host = (u) => { try { return new URL(u.includes('://') ? u : `https://${u}`).hostname.replace(/^www\./, ''); } catch { return ''; } };
const COLORS = ['#e50914', '#ff0033', '#1a3fb5', '#00a8e1', '#5b2cf0', '#16a34a', '#e8590c', '#64748b'];
const ICON = {
  x: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>',
};

// Demo data only when the page isn't served by wfos.py (design previews), never on the kiosk.
let demo = location.port !== '8770';
let st = { front: 'home', stream: null, services: [], volume: null, brightness: null, headset: null };
const DEMO = {
  front: 'home',
  stream: { name: 'Netflix', color: '#e50914', title: 'The Gentlemen: Episode 4 · 31:12 left', url: 'https://www.netflix.com/watch/1' },
  services: [
    { name: 'Netflix', url: 'https://www.netflix.com', color: '#e50914', on: true },
    { name: 'YouTube', url: 'https://www.youtube.com', color: '#ff0033', on: true },
    { name: 'Disney+', url: 'https://www.disneyplus.com', color: '#1a3fb5', on: true },
    { name: 'Prime Video', url: 'https://www.primevideo.com', color: '#00a8e1', on: true },
    { name: 'DRTV', url: 'https://www.dr.dk/drtv', color: '#64748b', on: true },
    { name: 'TV 2 Play', url: 'https://play.tv2.dk', color: '#e8590c', on: false },
  ],
  volume: { value: 42, muted: false, sink: 'Screen (HDMI)' }, brightness: 60, headset: null,
  sinks: [{ id: 1, name: 'Screen (HDMI)', default: true }, { id: 2, name: 'Headphone jack', default: false }],
};

async function api(path, body) {
  if (demo) return demoApi(path, body);
  const r = await fetch(path, body === undefined ? {} : { method: 'POST', body: JSON.stringify(body) });
  if (!r.ok) throw new Error(`${path}: ${r.status}`);
  return r.json();
}
function demoApi(path, body) {
  if (path === '/api/state') return structuredClone(st);
  if (path === '/api/bt/devices') return { scanning: true, devices: [
    { mac: '1', name: 'Jabra Elite 8', kind: 'Headphones', paired: true, connected: false, near: true, rssi: -55 },
    { mac: '2', name: 'Living room speaker', kind: 'Speaker', paired: false, connected: false, near: true, rssi: -78 }] };
  if (path === '/api/close') st.stream = null;
  if (path === '/api/services') st.services = body.services;
  if (path === '/api/theme') st.theme = body.theme;
  return { ok: true };
}

async function refresh() {
  if (demo && !st.services.length) st = structuredClone(DEMO);
  try {
    st = await api('/api/state');
  } catch { /* the service is restarting: keep showing the last state */ }
  document.documentElement.dataset.theme = st.theme === 'dark' ? 'dark' : 'light';
  if (st.page) openSettings(st.page); // asked for from the corner ("Headsets…")
  render();
}

// ---------- home ----------
function clock() {
  const d = new Date();
  $('clock').textContent = d.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
  $('date').textContent = d.toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long' });
}

function render() {
  const s = st.stream;
  $('cont').hidden = !s;
  if (s) {
    $('cont').style.setProperty('--c', s.color);
    $('cont-n').textContent = s.name;
    $('cont-t').textContent = s.title && s.title !== s.name ? `Paused · ${s.title}` : 'Paused';
  }
  const on = st.services.filter((x) => x.on);
  $('grid').innerHTML = on.map((x, i) => `
    <button class="tile ${s && host(s.url) && host(s.url).endsWith(host(x.url)) ? 'live' : ''}" style="--c:${esc(x.color)}" data-i="${i}">
      <div class="n">${esc(x.name)}</div><div class="h">${s && host(s.url).endsWith(host(x.url)) ? 'paused · tap to continue' : esc(host(x.url))}</div>
    </button>`).join('') + '<button class="tile add" id="addtile"><div class="n">+ Add a site</div></button>';
  document.querySelectorAll('.tile[data-i]').forEach((b) => { b.onclick = () => api('/api/play', { url: on[+b.dataset.i].url }).then(refresh); });
  $('addtile').onclick = openAdd;
  $('hsname').textContent = st.headset ? st.headset.name : 'Speakers';
  $('hsbtn').classList.toggle('on', !!st.headset);
  if (!$('settings').hidden) renderPage();
}

$('cont-go').onclick = () => api('/api/continue', {}).then(refresh);
$('cont-x').onclick = () => api('/api/close', {}).then(refresh);
$('setbtn').onclick = () => openSettings('services');
$('hsbtn').onclick = () => openSettings('headset');
$('pwrbtn').onclick = () => { $('sh-power').hidden = false; };
$('pwryes').onclick = () => { api('/api/poweroff', {}); $('sh-power').querySelector('h2').textContent = 'Turning off…'; };
document.querySelectorAll('[data-close]').forEach((b) => { b.onclick = () => { b.closest('.scrim').hidden = true; }; });

// ---------- settings ----------
let page = 'services', btTimer = null, bt = { scanning: false, devices: [] }, busy = '';

function openSettings(p) {
  $('home').hidden = true;
  $('settings').hidden = false;
  showPage(p);
}
$('setback').onclick = () => {
  $('settings').hidden = true;
  $('home').hidden = false;
  stopBt();
};
document.querySelectorAll('.nav .item').forEach((b) => { b.onclick = () => showPage(b.dataset.page); });

function showPage(p) {
  page = p;
  document.querySelectorAll('.nav .item').forEach((b) => b.classList.toggle('on', b.dataset.page === p));
  stopBt();
  if (p === 'headset') startBt();
  renderPage();
}

function renderPage() {
  const P = {
    services: () => `<h1>Streaming</h1><div class="lead">Turned-on services get a tile on the home screen.</div>
      <div class="rows">${st.services.map((x, i) => `
        <div class="row"><span class="sw" style="--c:${esc(x.color)}"></span>
          <div class="tx"><b>${esc(x.name)}</b><span>${esc(host(x.url))}</span></div>
          <button class="del" data-del="${i}" aria-label="Remove">${ICON.x}</button>
          <button class="toggle ${x.on ? 'on' : ''}" data-tog="${i}" aria-label="Show ${esc(x.name)}"></button></div>`).join('')}</div>
      <div style="margin-top:28px"><button class="act" id="addrow">+ Add a site</button></div>`,
    headset: () => `<h1>Headset</h1><div class="lead">Put the headset in pairing mode (usually: hold its power button until the light flashes), then tap Connect. It reconnects by itself next time.</div>
      <div class="rows">${bt.devices.map((d) => `
        <div class="row"><div class="tx"><b>${esc(d.name)}</b><span>${esc(d.kind)}${d.paired ? ' · known' : ''}</span></div>
          ${busy === d.mac ? '<span class="spin"></span>' : d.connected
            ? `<span class="state ok">Connected</span><button class="act" data-bt="off" data-mac="${esc(d.mac)}">Disconnect</button>`
            : `<button class="act primary" data-bt="on" data-mac="${esc(d.mac)}">Connect</button>`}</div>`).join('')
        || '<div class="row"><div class="tx"><span>No headsets found yet.</span></div></div>'}</div>
      <div class="scan">${bt.scanning ? '<span class="spin"></span>Looking for headsets…' : '<button class="act" id="rescan">Look again</button>'}</div>`,
    screen: () => {
      const v = st.volume;
      const outs = st.sinks || [];
      const look = st.theme === 'dark' ? 'dark' : 'light';
      return `<h1>Screen &amp; sound</h1><div class="lead">${v ? 'Volume and brightness are also in the corner, bottom-left, while a film plays.' : 'No sound output found.'}</div>
      <div class="rows" style="margin-bottom:24px"><div class="row"><div class="tx"><b>Look</b><span>Home screen and the corner buttons</span></div>
        ${['light', 'dark'].map((t) => `<button class="act${look === t ? ' primary' : ''}" data-look="${t}">${t === 'light' ? 'Light' : 'Dark'}</button>`).join('')}</div></div>
      ${slider('Volume', 'vol', v ? v.value : 0, 0, 100, !v)}
      ${slider('Brightness', 'bri', st.brightness ?? 50, 1, 100, st.brightness == null)}
      ${outs.length > 1 ? `<div class="label" style="margin:44px 0 12px">Sound comes out of</div><div class="rows">${outs.map((o) => `
        <div class="row"><div class="tx"><b>${esc(o.name)}</b></div>${o.default ? '<span class="state ok">In use</span>'
          : `<button class="act" data-sink="${o.id}">Use this</button>`}</div>`).join('')}</div>` : ''}`;
    },
    about: () => `<h1>About</h1><div class="lead">WattForge OS runs the screen; WattForge (bottom-right corner) runs your rides.</div>
      <dl class="about"><dt>Address</dt><dd>${esc(location.host)}</dd><dt>Time</dt><dd>${new Date().toISOString().slice(0, 16).replace('T', ' ')}</dd></dl>`,
  };
  // Don't rebuild a slider that a finger is dragging.
  if (page === 'screen' && document.activeElement && document.activeElement.type === 'range') return;
  $('pane').innerHTML = P[page]();
  wire();
}

function slider(label, id, v, min, max, disabled) {
  return `<label class="slider"><span class="tx">${label}</span><input type="range" id="${id}" min="${min}" max="${max}" value="${v}" ${disabled ? 'disabled' : ''}><span class="v" id="${id}v">${v}</span></label>`;
}

function wire() {
  const saveServices = () => api('/api/services', { services: st.services }).then(refresh);
  document.querySelectorAll('[data-tog]').forEach((b) => { b.onclick = () => { const x = st.services[+b.dataset.tog]; x.on = !x.on; saveServices(); }; });
  document.querySelectorAll('[data-del]').forEach((b) => { b.onclick = () => { st.services.splice(+b.dataset.del, 1); saveServices(); }; });
  if ($('addrow')) $('addrow').onclick = openAdd;
  document.querySelectorAll('[data-look]').forEach((b) => { b.onclick = () => { st.theme = b.dataset.look; api('/api/theme', { theme: b.dataset.look }).then(refresh); }; });
  document.querySelectorAll('[data-sink]').forEach((b) => { b.onclick = () => api('/api/sink', { id: +b.dataset.sink }).then(refresh); });
  if ($('rescan')) $('rescan').onclick = startBt;
  document.querySelectorAll('[data-bt]').forEach((b) => {
    b.onclick = async () => {
      busy = b.dataset.mac; renderPage();
      await api(b.dataset.bt === 'on' ? '/api/bt/connect' : '/api/bt/disconnect', { mac: b.dataset.mac }).catch(() => {});
      busy = ''; await pollBt(); refresh();
    };
  });
  for (const [id, path] of [['vol', '/api/volume'], ['bri', '/api/brightness']]) {
    const el = $(id);
    if (!el) continue;
    let t = null;
    el.oninput = () => {
      $(`${id}v`).textContent = el.value;
      clearTimeout(t);
      t = setTimeout(() => api(path, { value: +el.value }), 60);
    };
  }
}

async function pollBt() {
  try { bt = await api('/api/bt/devices'); } catch { /* keep the last list */ }
  if (page === 'headset' && !$('settings').hidden) renderPage();
}
function startBt() {
  api('/api/bt/scan', { on: true });
  pollBt();
  clearInterval(btTimer);
  btTimer = setInterval(pollBt, 2500);
}
function stopBt() {
  if (btTimer) { clearInterval(btTimer); btTimer = null; api('/api/bt/scan', { on: false }).catch(() => {}); }
}

// ---------- add a site ----------
let addColor = COLORS[4];
function guessName(u) {
  const h = host(u);
  if (!h) return '';
  const parts = h.replace(/^(app|tv|play|watch)\./, '').split('.');
  const main = parts.length > 2 && /^(home|lan|local)$/.test(parts.at(-1)) ? parts[0] : parts.at(-2) || parts[0];
  return main.charAt(0).toUpperCase() + main.slice(1);
}
function openAdd() {
  $('sh-add').hidden = false;
  $('addurl').value = '';
  $('addname').value = '';
  updateAdd();
  $('addurl').focus();
}
function updateAdd() {
  const g = guessName($('addurl').value);
  $('addname').placeholder = g;
  $('namehint').textContent = !$('addname').value && g ? `Leave empty to use "${g}"` : '';
  $('swatches').innerHTML = COLORS.map((c) => `<button style="--c:${c}" class="${c === addColor ? 'on' : ''}" data-c="${c}" aria-label="Colour"></button>`).join('');
  document.querySelectorAll('[data-c]').forEach((b) => { b.onclick = () => { addColor = b.dataset.c; updateAdd(); }; });
}
$('addurl').oninput = updateAdd;
$('addname').oninput = updateAdd;
$('addyes').onclick = () => {
  let url = $('addurl').value.trim();
  if (!url) return $('addurl').focus();
  if (!url.includes('://')) url = `https://${url}`;
  const name = $('addname').value.trim() || guessName(url) || host(url);
  st.services.push({ name, url, color: addColor, on: true });
  $('sh-add').hidden = true;
  api('/api/services', { services: st.services }).then(refresh);
};

// ---------- go ----------
clock();
setInterval(clock, 5000);
refresh();
setInterval(() => { if (document.visibilityState === 'visible') refresh(); }, 2000);
document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible') refresh(); });
