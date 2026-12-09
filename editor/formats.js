// Workout files in and out. Pure functions (no DOM except DOMParser for .zwo), shared by the editor
// and its tests. The block model is WattForge's (app/src/workout.rs):
//   { type: 'steady', dur, level } · { type: 'ramp', dur, from, to } · { type: 'repeat', count, blocks }
// dur in whole seconds, levels as fractions of base watts (FTP).

const round3 = (x) => Math.round(x * 1000) / 1000;
const secs = (x) => Math.max(1, Math.round(Number(x) || 0));

export function slug(name) {
  const s = String(name || 'workout').toLowerCase().replace(/æ/g, 'ae').replace(/ø/g, 'oe').replace(/å/g, 'aa').normalize('NFKD').replace(/[̀-ͯ]/g, '')
    .replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
  return s || 'workout';
}

// ---------- .zwo (Zwift) ----------

/** Parse Zwift XML. `parseXml` turns text into a Document (DOMParser in the browser). */
export function fromZwo(text, parseXml) {
  const doc = parseXml(text);
  if (doc.getElementsByTagName('parsererror').length) throw new Error('This .zwo file is not valid XML.');
  const root = doc.getElementsByTagName('workout_file')[0];
  if (!root) throw new Error('Not a Zwift workout (.zwo): no <workout_file>.');
  const name = root.getElementsByTagName('name')[0]?.textContent.trim() || 'Imported workout';
  const desc = root.getElementsByTagName('description')[0]?.textContent.trim() || '';
  const wk = root.getElementsByTagName('workout')[0];
  if (!wk) throw new Error('This .zwo file has no <workout>.');
  const num = (el, ...keys) => {
    for (const k of keys) {
      const v = el.getAttribute(k) ?? el.getAttribute(k.toLowerCase());
      if (v != null && v !== '') return Number(v);
    }
    return NaN;
  };
  const blocks = [];
  const notes = new Set();
  // Cadence target and on-screen messages of a part (only set when the file has them).
  const extra = (el, cadKeys = ['Cadence']) => {
    const x = {};
    const c = num(el, ...cadKeys);
    const lo = num(el, 'CadenceLow'), hi = num(el, 'CadenceHigh');
    const cad = Number.isFinite(c) ? c : Number.isFinite(lo) && Number.isFinite(hi) ? (lo + hi) / 2 : NaN;
    if (Number.isFinite(cad) && cad > 0) x.cadence = Math.round(cad);
    const text = Array.from(el.children).filter((t) => /^text(event|notification)$/i.test(t.tagName))
      .map((t) => ({ at: Math.max(0, Math.round(num(t, 'timeoffset', 'TimeOffset') || 0)), msg: (t.getAttribute('message') || t.getAttribute('Message') || '').trim() }))
      .filter((t) => t.msg);
    if (text.length) x.text = text;
    return x;
  };
  const loose = []; // messages at the top level, with times from the start of the workout
  let t = 0;
  for (const el of Array.from(wk.children)) {
    const tag = el.tagName.toLowerCase();
    const dur = secs(num(el, 'Duration'));
    const n = blocks.length;
    if (tag === 'steadystate') {
      blocks.push({ type: 'steady', dur, level: round3(num(el, 'Power', 'PowerLow')), ...extra(el) });
    } else if (tag === 'warmup' || tag === 'cooldown' || tag === 'ramp') {
      let from = num(el, 'PowerLow'), to = num(el, 'PowerHigh');
      // Zwift writes cooldowns high -> low in PowerLow/PowerHigh order; keep the file's order.
      blocks.push({ type: 'ramp', dur, from: round3(from), to: round3(to), ...extra(el) });
    } else if (tag === 'intervalst') {
      const count = Math.max(1, Math.round(num(el, 'Repeat')) || 1);
      const { text, ...onX } = extra(el);
      const offX = extra(el, ['CadenceResting']);
      delete offX.text;
      if (text) { onX.text = text; notes.add('Messages inside repeated intervals show on every repeat.'); }
      blocks.push({ type: 'repeat', count, blocks: [
        { type: 'steady', dur: secs(num(el, 'OnDuration')), level: round3(num(el, 'OnPower', 'PowerOnHigh', 'PowerOnLow')), ...onX },
        { type: 'steady', dur: secs(num(el, 'OffDuration')), level: round3(num(el, 'OffPower', 'PowerOffLow', 'PowerOffHigh')), ...offX },
      ] });
    } else if (tag === 'freeride') {
      blocks.push({ type: 'steady', dur, level: 0.6, free: true, ...extra(el) });
      notes.add('Free-ride parts have ERG off: the rider sets the effort (60 % is shown as a guide).');
    } else if (tag === 'maxeffort') {
      blocks.push({ type: 'steady', dur, level: 1.5, free: true, ...extra(el) });
      notes.add('Max-effort parts have ERG off (150 % is shown as a guide).');
    } else if (tag === 'textevent' || tag === 'textnotification') {
      const msg = (el.getAttribute('message') || el.getAttribute('Message') || '').trim();
      if (msg) loose.push({ at: num(el, 'timeoffset', 'TimeOffset') || 0, msg });
      continue;
    } else {
      notes.add(`Skipped unknown part <${el.tagName}>.`);
    }
    if (blocks.length > n) t += totalSecs([blocks[n]]);
  }
  // Top-level messages go to the top-level part they fall in.
  for (const m of loose) {
    let t0 = 0;
    for (const b of blocks) {
      const d = totalSecs([b]);
      if (m.at < t0 + d && b.type !== 'repeat') { (b.text ||= []).push({ at: Math.round(m.at - t0), msg: m.msg }); break; }
      t0 += d;
    }
  }
  const bad = blocks.some((b) => (b.type === 'repeat' ? b.blocks : [b]).some((x) => [x.level, x.from, x.to].some((v) => v !== undefined && !Number.isFinite(v))));
  if (bad) throw new Error('This .zwo file has parts without a power value.');
  if (!blocks.length) throw new Error('This .zwo file has no workout parts.');
  return { name, description: desc, blocks, notes: [...notes] };
}

const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));

/** Write Zwift XML. Repeats of exactly two steady blocks become IntervalsT; other repeats are
 *  written out in full (Zwift has nothing else for them). */
export function toZwo(w) {
  const out = [];
  const cad = (b, key = 'Cadence') => (b.cadence ? ` ${key}="${b.cadence}"` : '');
  const part = (open, b) => (b.text && b.text.length
    ? `    <${open}>\n${b.text.map((x) => `      <textevent timeoffset="${x.at}" message="${esc(x.msg)}"/>`).join('\n')}\n    </${open.split(' ')[0]}>`
    : `    <${open}/>`);
  const emit = (b) => {
    if (b.type === 'steady' && b.free) out.push(part(`FreeRide Duration="${b.dur}"${cad(b)}`, b));
    else if (b.type === 'steady') out.push(part(`SteadyState Duration="${b.dur}" Power="${round3(b.level)}"${cad(b)}`, b));
    else if (b.type === 'ramp') out.push(part(`Ramp Duration="${b.dur}" PowerLow="${round3(b.from)}" PowerHigh="${round3(b.to)}"${cad(b)}`, b));
    else if (b.type === 'repeat') {
      const [a, c] = b.blocks;
      if (b.blocks.length === 2 && a.type === 'steady' && c.type === 'steady' && !a.free && !c.free && !(c.text && c.text.length)) {
        out.push(part(`IntervalsT Repeat="${b.count}" OnDuration="${a.dur}" OffDuration="${c.dur}" OnPower="${round3(a.level)}" OffPower="${round3(c.level)}"${cad(a)}${cad(c, 'CadenceResting')}`, a));
      } else {
        for (let i = 0; i < b.count; i++) b.blocks.forEach(emit);
      }
    }
  };
  w.blocks.forEach(emit);
  return `<workout_file>
  <author>WattForge</author>
  <name>${esc(w.name)}</name>
  <description>${esc(w.description || '')}</description>
  <sportType>bike</sportType>
  <tags/>
  <workout>
${out.join('\n')}
  </workout>
</workout_file>
`;
}

// ---------- .erg / .mrc (minutes vs watts / percent) ----------

/** Parse .erg (watts; needs FTP: from the file's header, else `ftp`) or .mrc (percent of FTP). */
export function fromErgMrc(text, ftp) {
  const lines = text.replace(/\r/g, '').split('\n');
  let mode = null, fileFtp = NaN, name = '', desc = '', inData = false, unit = null;
  const pts = [];
  for (const raw of lines) {
    const line = raw.trim();
    if (!line || line.startsWith(';')) continue;
    const up = line.toUpperCase();
    if (up.startsWith('[COURSE DATA]')) { inData = true; continue; }
    if (up.startsWith('[END COURSE DATA]')) { inData = false; continue; }
    if (up.startsWith('[')) { inData = false; continue; }
    if (!inData) {
      const kv = line.match(/^([A-Za-z ]+?)\s*=\s*(.*)$/);
      if (kv) {
        const k = kv[1].trim().toUpperCase(), v = kv[2].trim();
        if (k === 'FTP') fileFtp = Number(v);
        else if (k === 'FILE NAME' || k === 'DESCRIPTION') { if (k === 'DESCRIPTION') desc = v; else name = v.replace(/\.(erg|mrc)$/i, ''); }
        continue;
      }
      const hdr = up.match(/^MINUTES\s+(WATTS|PERCENT)/);
      if (hdr) { unit = hdr[1]; mode = unit; continue; }
      continue;
    }
    const nums = line.split(/[\s,]+/).map(Number);
    if (nums.length >= 2 && nums.every((n) => Number.isFinite(n))) pts.push([nums[0], nums[1]]);
  }
  if (!unit) throw new Error('Not an .erg/.mrc file: no "MINUTES WATTS" or "MINUTES PERCENT" line.');
  if (pts.length < 2) throw new Error('The file has no course data.');
  let base = 1;
  if (mode === 'WATTS') {
    base = Number.isFinite(fileFtp) && fileFtp > 0 ? fileFtp : ftp;
    if (!(base > 0)) throw new Error('This .erg file is in watts and has no FTP: enter your base watts first.');
  } else base = 100;
  const blocks = [];
  for (let i = 0; i + 1 < pts.length; i++) {
    const [t0, v0] = pts[i], [t1, v1] = pts[i + 1];
    const dur = Math.round((t1 - t0) * 60);
    if (dur <= 0) continue; // a jump: two points at the same minute
    const from = round3(v0 / base), to = round3(v1 / base);
    const last = blocks.at(-1);
    if (Math.abs(from - to) < 0.0005) {
      if (last && last.type === 'steady' && Math.abs(last.level - from) < 0.0005) last.dur += dur;
      else blocks.push({ type: 'steady', dur, level: from });
    } else blocks.push({ type: 'ramp', dur, from, to });
  }
  if (!blocks.length) throw new Error('The file has no course data.');
  return { name: name || 'Imported workout', description: desc, blocks, notes: mode === 'WATTS' ? [`Watts were divided by ${base} W (${Number.isFinite(fileFtp) && fileFtp > 0 ? 'the FTP in the file' : 'your base watts'}).`] : [] };
}

/** Pick the parser from the file name. */
export function importFile(fileName, text, { ftp, parseXml }) {
  const ext = (fileName.match(/\.([a-z0-9]+)$/i) || [])[1]?.toLowerCase();
  let w;
  if (ext === 'zwo' || (!ext && text.includes('<workout_file'))) w = fromZwo(text, parseXml);
  else if (ext === 'erg' || ext === 'mrc') w = fromErgMrc(text, ftp);
  else throw new Error('WattForge reads .zwo, .erg and .mrc files.');
  if (w.name === 'Imported workout') w.name = fileName.replace(/\.[^.]+$/, '');
  return w;
}

// ---------- helpers used by the editor ----------

export function totalSecs(blocks) {
  return blocks.reduce((a, b) => a + (b.type === 'repeat' ? b.count * totalSecs(b.blocks) : b.dur), 0);
}

/** Flatten to timeline steps [{t0, dur, from, to, path}]; `path` points back into the tree. */
export function flatten(blocks, out = [], t = { v: 0 }, path = []) {
  blocks.forEach((b, i) => {
    const p = [...path, i];
    if (b.type === 'repeat') {
      for (let r = 0; r < b.count; r++) flatten(b.blocks, out, t, [...p, 'r', r]);
    } else {
      const from = b.type === 'steady' ? b.level : b.from, to = b.type === 'steady' ? b.level : b.to;
      out.push({ t0: t.v, dur: b.dur, from, to, path: p });
      t.v += b.dur;
    }
  });
  return out;
}

/** Effort colours (CLAUDE.md): bands of the fraction of base watts. */
export const ZONES = [
  { key: 'grey', name: 'Easy', def: 0.5, max: 0.595, color: '#9aa3b2' },
  { key: 'blue', name: 'Steady', def: 0.65, max: 0.755, color: '#3f9dff' },
  { key: 'green', name: 'Tempo', def: 0.85, max: 0.905, color: '#2fd380' },
  { key: 'orange', name: 'Threshold', def: 1.0, max: 1.055, color: '#ffa628' },
  { key: 'red', name: 'Very hard', def: 1.2, max: Infinity, color: '#ff4f63' },
];
export const zoneOf = (f) => ZONES.find((z) => f < z.max) || ZONES[4];

/** Check a workout before saving; returns a list of problems (empty = fine). */
export function validate(w) {
  const errs = [];
  if (!String(w.name || '').trim()) errs.push('Give the workout a name.');
  const check = (bs, depth) => {
    if (!bs.length) errs.push(depth ? 'A repeat has nothing in it.' : 'Add at least one block.');
    for (const b of bs) {
      if (b.type === 'repeat') {
        if (!(b.count >= 1)) errs.push('A repeat needs at least 1 round.');
        check(b.blocks, depth + 1);
      } else {
        if (!(b.dur >= 1)) errs.push('Every block needs a duration.');
        for (const v of b.type === 'steady' ? [b.level] : [b.from, b.to]) if (!(v >= 0 && v <= 3)) errs.push('Levels go from 0 to 300 %.');
      }
    }
  };
  check(w.blocks || [], 0);
  return [...new Set(errs)];
}
