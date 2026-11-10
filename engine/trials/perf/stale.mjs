// The stale check's lines (STYK_STALE_CHECK) beside Rune's frame log (RUNE_FRAME_LOG) of the same headless run: each
// frame whose elements changed although neither `poll` nor an input handler would have run the view, i.e. something the
// normal app shows late. Prints them (time, what changed) and a count; nothing printed but the count is a clean run.
// node stale.mjs <stale.jsonl> <frames.jsonl> [fps, 60]
import fs from 'node:fs';
const [staleFile, framesFile, fpsArg] = process.argv.slice(2);
const fps = Number(fpsArg ?? 60);
const read = (f) => fs.readFileSync(f, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l));
const why = new Map(read(framesFile).filter((r) => !r.end).map((r) => [r.k, r.why ?? []]));
// A handler's commit (input), a layout callback's or a rect the view read: Rune runs the view for those in the normal app.
const committed = (k) => (why.get(k) ?? []).some((w) => ['input', 'layout', 'read', 'relayout', 'route', 'settle', 'virtual'].includes(w));
let late = 0;
for (const line of read(staleFile)) {
  if (line.would || committed(line.k)) continue;
  late++;
  console.log(`${(line.k / fps).toFixed(2)} s (frame ${line.k}): ${line.count} changed: ${line.diff.map((d) => d.replace('rune-frame/root/', '')).join('  ')}`);
}
console.log(`${late} late frames`);
