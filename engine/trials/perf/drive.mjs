// The self-driven window's turn log (STYK_DRIVE=1, STYK_TURN_LOG): per phase, frames drawn and their pacing (gaps
// between encodings; over 1.5 refreshes is a missed refresh), the interface thread's turn (wall), Rune's and the
// app's parts, and input to picture on show (picture_ms: from the input to the frame that shows its picture).
// node drive.mjs <turns.jsonl> [refresh Hz, 144]
import fs from 'node:fs';
const [log, hzArg] = process.argv.slice(2);
const hz = Number(hzArg ?? 144), refresh = 1000 / hz;
const names = ['open', 'devtools', 'seek', 'scrub', 'pan', 'drag', 'play', 'rest'];
const rows = fs.readFileSync(log, 'utf8').trim().split('\n').map(l => JSON.parse(l));
const q = (v, p) => { const s = [...v].sort((a, b) => a - b); return s.length ? s[Math.min(s.length - 1, Math.round((s.length - 1) * p))] : NaN; };
const f = (x) => Number.isFinite(x) ? x.toFixed(2) : '—';
console.log('phase'.padEnd(9), 'frames', '  fps', '| gap p50   p95   max missed | turn p50  p95  p99 | picture p50   p95   max    n');
for (let i = 0; i < names.length; i++) {
  const sel = rows.filter(r => r.phase === i);
  if (sel.length < 2) continue;
  const gaps = sel.slice(1).map((r, j) => r.t - sel[j].t);
  const missed = gaps.filter(g => g > 1.5 * refresh).length;
  const turns = sel.map(r => r.turn).filter(Number.isFinite);
  const pics = sel.map(r => r.picture_ms).filter(Number.isFinite);
  const secs = (sel[sel.length - 1].t - sel[0].t) / 1000;
  console.log(names[i].padEnd(9), String(sel.length).padStart(6), (sel.length / secs).toFixed(0).padStart(5), '|', f(q(gaps, .5)).padStart(8), f(q(gaps, .95)).padStart(5), f(Math.max(...gaps)).padStart(6), String(missed).padStart(6),
    '|', f(q(turns, .5)).padStart(8), f(q(turns, .95)).padStart(5), f(q(turns, .99)).padStart(5), '|', f(q(pics, .5)).padStart(11), f(q(pics, .95)).padStart(6), f(Math.max(...pics)).padStart(6), String(pics.length).padStart(5));
}
