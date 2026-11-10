// A scene several times heavier than a given one: every figure of every keyframe copied `copies` times, spread over
// the canvas, with fresh slots and ids, its joins and the draw orders remapped. Input: the JSON `styk container json`
// writes; output: a .json document the app opens. node heavier.mjs <in.json> <out.json> [copies, 8]
import fs from 'node:fs';
const [input, output, copiesArg] = process.argv.slice(2);
const copies = Number(copiesArg ?? 8);
const doc = JSON.parse(fs.readFileSync(input, 'utf8'));
const SLOT = 1000, UID = 100000;
const w = doc.canvas_width ?? 700, h = doc.canvas_height ?? 400;
const shift = (c) => [((c % 3) - 1) * w * 0.33 + (c * 17) % 23, ((Math.floor(c / 3) % 3) - 1) * h * 0.33 + (c * 29) % 19];
let most = 0;
for (const kf of doc.keyframes) {
  const originals = kf.objects;
  const out = [...originals];
  const order = [...kf.object_draw_order], uids = [...kf.object_draw_order_unique_ids];
  for (let c = 1; c <= copies; c++) {
    const [dx, dy] = shift(c);
    for (const o of originals) {
      const copy = structuredClone(o);
      copy.object_slot = o.object_slot + c * SLOT;
      copy.unique_id = o.unique_id + c * UID;
      copy.root_x = o.root_x + dx;
      copy.root_y = o.root_y + dy;
      if (copy.join) { copy.join.target_object_slot += c * SLOT; copy.join.target_unique_id += c * UID; }
      delete copy.record_offset; delete copy.record_end;
      out.push(copy);
    }
    order.push(...kf.object_draw_order.map((index) => index + c * originals.length));
    uids.push(...kf.object_draw_order_unique_ids.map((u) => u + c * UID));
  }
  kf.objects = out; kf.object_draw_order = order; kf.object_draw_order_unique_ids = uids;
  most = Math.max(most, out.length);
}
doc.figure_slots = Math.max(doc.figure_slots ?? 0, (copies + 1) * SLOT);
delete doc._stykSource;
doc._styk.name = `${doc._styk.name ?? 'scene'} x${copies + 1}`;
fs.writeFileSync(output, JSON.stringify(doc));
console.log(`${doc.keyframes.length} keyframes, up to ${most} figures a frame`);
