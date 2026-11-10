// Writes the measurement script (Rune's --script format) and its phases for frames.mjs:
// node scenario.mjs <out> [1|0]  ->  <out>.json, <out>.phases.json (1: with the developer tools, the default).
// One scenario on the heavy scene at 1440x900: open, seek to frame 30, developer tools on (F12: overlay and four docked
// panels), then scrub the ruler, pan the stage with the wheel, drag a figure by its handle, play 3 s, and rest.
// The positions are those of the layout with the developer tools docked, at 1440x900.
import fs from 'node:fs';
const [out, devtools = '1'] = process.argv.slice(2);
const ev = [];
const phases = [];
const at = (t, e) => ev.push({ t: +t.toFixed(4), ...e });
at(5.0, { type: 'tap', x: 641, y: 668 });                       // seek to frame 30 on the ruler
if (devtools === '1') at(5.5, { type: 'key', name: 'F12' });     // the developer tools: overlay and panels
phases.push({ name: 'rest-open', from: 6.2, to: 6.9 });
// Scrub: the ruler dragged across 50 frames in 2 s.
at(7.0, { type: 'drag', x: 300, y: 668, dx: 650, dy: 0, dur: 2.0 });
phases.push({ name: 'scrub', from: 7.1, to: 9.0 });
// Pan: a wheel step on the stage every frame for 2 s.
for (let i = 0; i < 120; i++) at(9.5 + i / 60, { type: 'wheel', x: 520, y: 250, dx: i % 40 < 20 ? 6 : -6, dy: 0 });
phases.push({ name: 'pan', from: 9.5, to: 11.5 });
// Back to frame 30, then drag a figure by its handle for 2 s.
at(11.6, { type: 'tap', x: 641, y: 668 });
at(12.0, { type: 'drag', x: 360, y: 525, dx: 160, dy: -60, dur: 2.0 });
phases.push({ name: 'drag', from: 12.1, to: 14.0 });
// Play 3 s.
at(14.5, { type: 'tap', key: 'play' });
phases.push({ name: 'play', from: 14.7, to: 17.5 });
at(17.5, { type: 'tap', key: 'play' });
phases.push({ name: 'rest', from: 18.5, to: 20.0 });
at(20.0, { type: 'mark', name: 'end' });
fs.writeFileSync(out + '.json', JSON.stringify({ events: ev }));
fs.writeFileSync(out + '.phases.json', JSON.stringify({ phases }));
