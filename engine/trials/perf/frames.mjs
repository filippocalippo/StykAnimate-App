// Rune's per-frame log (RUNE_FRAME_LOG, a build with the frame-profile feature) of headless runs of the scenario
// (scenario.mjs): per phase, each run's interface-thread CPU per frame at p50/p95/p99, the mean of Rune's phases and the
// view runs per frame; prints the median across the runs given.
// node frames.mjs <scenario>.phases.json <run1.jsonl> [<run2.jsonl> ...]
import fs from 'node:fs';
const [phasesFile, ...logs] = process.argv.slice(2);
const phases = JSON.parse(fs.readFileSync(phasesFile, 'utf8')).phases;
const q = (v, p) => { const s = [...v].sort((a, b) => a - b); return s.length ? s[Math.min(s.length - 1, Math.round((s.length - 1) * p))] : NaN; };
const med = (v) => q(v, 0.5);
const runs = logs.map(l => fs.readFileSync(l, 'utf8').trim().split('\n').map(x => JSON.parse(x)).filter(r => !r.end));
const f = (x) => Number.isFinite(x) ? x.toFixed(2) : '—';
console.log('phase'.padEnd(12), 'cpu p50', '  p95', '  p99', '| view layout paint apply encode | commits');
for (const ph of phases) {
  const per = runs.map(rows => {
    const sel = rows.filter(r => r.k / 60 >= ph.from && r.k / 60 < ph.to);
    const cpu = sel.map(r => r.cpu_ms ?? r.ms);
    const mean = (k) => sel.reduce((a, r) => a + (r[k] ?? 0), 0) / Math.max(1, sel.length);
    return { p50: q(cpu, .5), p95: q(cpu, .95), p99: q(cpu, .99), view: mean('view_cpu'), layout: mean('layout_cpu'), paint: mean('paint_cpu'), apply: mean('apply_cpu'), encode: mean('encode_ms'), commits: mean('commits') };
  });
  const m = (k) => f(med(per.map(p => p[k])));
  console.log(ph.name.padEnd(12), m('p50').padStart(7), m('p95').padStart(5), m('p99').padStart(5), '|', m('view'), m('layout'), m('paint'), m('apply'), m('encode'), '|', m('commits'));
}
