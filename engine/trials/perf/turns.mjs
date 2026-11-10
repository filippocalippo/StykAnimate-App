// Per phase of a headless scenario: the mean ms per frame of each part in a STYK_TURN_LOG file, largest first.
// node turns.mjs <turns.jsonl> <scenario>.phases.json
import fs from 'node:fs';
const [log, phasesFile, fpsArg] = process.argv.slice(2);
const fps = Number(fpsArg ?? 60);
const rows = fs.readFileSync(log, 'utf8').trim().split('\n').map(l => JSON.parse(l));
const phases = JSON.parse(fs.readFileSync(phasesFile, 'utf8')).phases;
for (const ph of phases) {
  const sel = rows.filter(r => r.k / fps >= ph.from && r.k / fps < ph.to);
  const sums = {};
  for (const r of sel) for (const [k, v] of Object.entries(r)) if (k !== 'k') sums[k] = (sums[k] ?? 0) + v;
  const parts = Object.entries(sums).map(([k, v]) => [k, v / sel.length]).sort((a, b) => b[1] - a[1]).filter(([, v]) => v >= 0.01);
  console.log(ph.name.padEnd(11), parts.map(([k, v]) => `${k} ${v.toFixed(2)}`).join('  '));
}
