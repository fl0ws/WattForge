// node --test editor/   (dev only: the editor itself needs no Node)
import test from 'node:test';
import assert from 'node:assert/strict';
import { fromZwo, toZwo, fromErgMrc, importFile, totalSecs, flatten, zoneOf, validate, slug } from './formats.js';

// A tiny XML reader with just what fromZwo uses (the browser has DOMParser).
const unent = (s) => s.replace(/&(amp|lt|gt|quot);/g, (_, e) => ({ amp: '&', lt: '<', gt: '>', quot: '"' }[e]));
function parseXml(text) {
  text = text.replace(/<\?[^>]*\?>/g, '').replace(/<!--[\s\S]*?-->/g, '');
  const root = { tagName: '#doc', children: [], attrs: {}, text: '' };
  const stack = [root];
  const re = /<\/?([A-Za-z_][\w.-]*)([^>]*?)(\/?)>|([^<]+)/g;
  let m;
  while ((m = re.exec(text))) {
    if (m[4] !== undefined) { stack.at(-1).text += unent(m[4]); continue; }
    if (m[0].startsWith('</')) { stack.pop(); continue; }
    const attrs = {};
    for (const a of m[2].matchAll(/([\w:-]+)\s*=\s*"([^"]*)"/g)) attrs[a[1]] = unent(a[2]);
    const el = { tagName: m[1], children: [], attrs, text: '' };
    stack.at(-1).children.push(el);
    if (!m[3]) stack.push(el);
  }
  const wrap = (n) => ({
    tagName: n.tagName,
    get children() { return n.children.map(wrap); },
    getAttribute: (k) => (k in n.attrs ? n.attrs[k] : null),
    get textContent() { const all = (x) => x.text + x.children.map(all).join(''); return all(n); },
    getElementsByTagName(tag) {
      const out = [];
      const walk = (x) => x.children.forEach((c) => { if (c.tagName === tag) out.push(wrap(c)); walk(c); });
      walk(n);
      return out;
    },
  });
  return wrap(root);
}

const ZWO = `<?xml version="1.0"?>
<workout_file>
  <author>Someone</author>
  <name>Sweet spot 3x10</name>
  <description>Three blocks &amp; a cooldown</description>
  <sportType>bike</sportType>
  <workout>
    <Warmup Duration="600" PowerLow="0.40" PowerHigh="0.75"/>
    <SteadyState Duration="120" Power="0.6"><textevent timeoffset="10" message="Ready?"/></SteadyState>
    <IntervalsT Repeat="3" OnDuration="600" OffDuration="300" OnPower="0.9" OffPower="0.55" Cadence="95" CadenceResting="85"/>
    <FreeRide Duration="300" FlatRoad="1"/>
    <Cooldown Duration="300" PowerLow="0.65" PowerHigh="0.4"/>
  </workout>
</workout_file>`;

test('zwo import', () => {
  const w = fromZwo(ZWO, parseXml);
  assert.equal(w.name, 'Sweet spot 3x10');
  assert.equal(w.description, 'Three blocks & a cooldown');
  assert.deepEqual(w.blocks, [
    { type: 'ramp', dur: 600, from: 0.4, to: 0.75 },
    { type: 'steady', dur: 120, level: 0.6, text: [{ at: 10, msg: 'Ready?' }] },
    { type: 'repeat', count: 3, blocks: [{ type: 'steady', dur: 600, level: 0.9, cadence: 95 }, { type: 'steady', dur: 300, level: 0.55, cadence: 85 }] },
    { type: 'steady', dur: 300, level: 0.6, free: true },
    { type: 'ramp', dur: 300, from: 0.65, to: 0.4 },
  ]);
  assert.equal(w.notes.length, 1, 'mentions the free ride');
  assert.equal(totalSecs(w.blocks), 600 + 120 + 3 * 900 + 300 + 300);
});

test('zwo round trip', () => {
  const w = fromZwo(ZWO, parseXml);
  const again = fromZwo(toZwo(w), parseXml);
  assert.equal(again.name, w.name);
  assert.deepEqual(again.blocks, w.blocks);
});

test('zwo export writes other repeats out in full', () => {
  const w = { name: 'R & D <test>', blocks: [{ type: 'repeat', count: 2, blocks: [{ type: 'ramp', dur: 60, from: 0.5, to: 1 }, { type: 'steady', dur: 30, level: 0.5 }, { type: 'steady', dur: 30, level: 1.2 }] }] };
  const x = toZwo(w);
  assert.match(x, /<name>R &amp; D &lt;test&gt;<\/name>/);
  assert.equal((x.match(/<Ramp /g) || []).length, 2);
  assert.equal((x.match(/<SteadyState /g) || []).length, 4);
  assert.equal(totalSecs(fromZwo(x, parseXml).blocks), totalSecs(w.blocks));
});

test('zwo errors', () => {
  assert.throws(() => fromZwo('<html></html>', parseXml), /no <workout_file>/);
  assert.throws(() => fromZwo('<workout_file><workout><SteadyState Duration="60"/></workout></workout_file>', parseXml), /without a power/);
});

const ERG = `[COURSE HEADER]
VERSION = 2
UNITS = ENGLISH
DESCRIPTION = Two steps
FILE NAME = steps.erg
FTP = 250
MINUTES WATTS
[END COURSE HEADER]
[COURSE DATA]
0.00\t125
5.00\t200
5.00\t250
10.00\t250
10.00\t125
12.00\t125
[END COURSE DATA]`;

test('erg import: ramps, jumps and steadies, watts over the file FTP', () => {
  const w = fromErgMrc(ERG, 999);
  assert.equal(w.name, 'steps');
  assert.deepEqual(w.blocks, [
    { type: 'ramp', dur: 300, from: 0.5, to: 0.8 },
    { type: 'steady', dur: 300, level: 1 },
    { type: 'steady', dur: 120, level: 0.5 },
  ]);
});

test('erg without FTP uses the rider\'s base watts, or says so', () => {
  const noFtp = ERG.replace('FTP = 250\n', '');
  assert.equal(fromErgMrc(noFtp, 200).blocks[1].level, 1.25);
  assert.throws(() => fromErgMrc(noFtp, NaN), /no FTP/);
});

test('mrc import (percent) merges equal steadies', () => {
  const mrc = `[COURSE HEADER]\nMINUTES PERCENT\n[END COURSE HEADER]\n[COURSE DATA]\n0 60\n2 60\n2 60\n4 60\n4 110\n5 110\n[END COURSE DATA]\n`;
  assert.deepEqual(fromErgMrc(mrc).blocks, [{ type: 'steady', dur: 240, level: 0.6 }, { type: 'steady', dur: 60, level: 1.1 }]);
});

test('importFile picks the parser and names the workout after the file', () => {
  const mrc = `[COURSE HEADER]\nMINUTES PERCENT\n[END COURSE HEADER]\n[COURSE DATA]\n0 60\n1 60\n[END COURSE DATA]\n`;
  assert.equal(importFile('Tuesday easy.mrc', mrc, {}).name, 'Tuesday easy');
  assert.throws(() => importFile('x.fit', 'x', {}), /reads .zwo, .erg and .mrc/);
});

test('flatten keeps paths back into repeats', () => {
  const bs = [{ type: 'steady', dur: 10, level: 0.5 }, { type: 'repeat', count: 2, blocks: [{ type: 'steady', dur: 5, level: 1 }] }];
  const f = flatten(bs);
  assert.deepEqual(f.map((s) => [s.t0, s.path.join('.')]), [[0, '0'], [10, '1.r.0.0'], [15, '1.r.1.0']]);
});

test('zones follow the CLAUDE.md bands', () => {
  assert.deepEqual([0.5, 0.6, 0.75, 0.76, 0.9, 0.91, 1.05, 1.06].map((f) => zoneOf(f).key),
    ['grey', 'blue', 'blue', 'green', 'green', 'orange', 'orange', 'red']);
});

test('validate and slug', () => {
  assert.deepEqual(validate({ name: 'x', blocks: [{ type: 'steady', dur: 60, level: 0.5 }] }), []);
  assert.equal(validate({ name: ' ', blocks: [] }).length, 2);
  assert.equal(slug('Øvelse: 5×4 over-unders!'), 'oevelse-5-4-over-unders');
});
