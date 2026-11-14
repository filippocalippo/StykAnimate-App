// Today's paint bucket and fill pick (`src/builder-fill.mjs`) on outlines made here, for the engine's port
// (`styk_eval::picking`, `tests/build_fill.rs`): an independent oracle, never an input to the native build or runtime. Each
// case is the geometry rows the bucket reads, the closed regions it finds, the region under each probe and the fill a press
// there picks. Numbers cross as JSON, which keeps every double exactly.
const {enclosedRegions, bucketRegion, pickFigureFill} = await import('../../../../../src/builder-fill.mjs');

let seed = 7;
const random = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
const point = (x, y) => ({x, y});
let id = 1;
const row = (start, end, points, {parent, visible = true, code = 0, joints} = {}) => {
  const segment = joints ? joints[1] : id++;
  if (joints) parent = joints[0];
  return {seg: {visible, primitive_code: code, parent_id: parent ?? segment - 1, segment_id: segment}, start, end, ...(points ? {points} : {})};
};

/** A polyline of rows through `points`, each one's parent the previous one (the first's `parent`). */
function chain(points, parent = 0) {
  const rows = [];
  for (let i = 1; i < points.length; i++) rows.push(row(points[i - 1], points[i], null, {parent: i === 1 ? parent : id - 1}));
  return rows;
}

const cases = [];
function add(name, segments, polys = []) {
  const xs = segments.flatMap(s => [s.start.x, s.end.x]), ys = segments.flatMap(s => [s.start.y, s.end.y]);
  const [minX, maxX, minY, maxY] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const probes = [];
  for (let i = 0; i <= 8; i++) for (let j = 0; j <= 8; j++) probes.push(point(minX + (maxX - minX) * (i + 0.37) / 9, minY + (maxY - minY) * (j + 0.61) / 9));
  const geometry = {segments, polys};
  const regions = enclosedRegions(geometry);
  cases.push({
    name,
    segments: segments.map(s => ({start: [s.start.x, s.start.y], end: [s.end.x, s.end.y], points: (s.points ?? [s.start, s.end]).map(p => [p.x, p.y]),
      startId: s.seg.parent_id, endId: s.seg.segment_id, visible: s.seg.visible !== false, code: s.seg.primitive_code ?? 0})),
    polys: polys.map(p => ({index: p.index, points: p.points.map(q => [q.x, q.y]), z: p.z, alpha: p.alpha, culled: Boolean(p.culled)})),
    probes: probes.map(p => [p.x, p.y]),
    regions: regions.map(r => ({ids: r.ids, points: r.points.map(p => [p.x, p.y]), area: r.area})),
    buckets: probes.map(p => regions.indexOf(bucketRegion(geometry, p))),
    picks: probes.map(p => pickFigureFill(geometry, p)?.index ?? -1),
  });
}

// A square whose last part comes back to the origin.
id = 1;
add('square', chain([point(0, 0), point(100, 0), point(100, 100), point(0, 100), point(0, 0)]));
// Two squares sharing a side, and a stroke hanging off one corner.
id = 1;
add('window', [...chain([point(0, 0), point(100, 0), point(100, 100), point(0, 100), point(0, 0)]), ...chain([point(100, 0), point(200, 0), point(200, 100), point(100, 100)], 2), ...chain([point(200, 100), point(260, 160)], 7)]);
// A triangle, a loose stroke, a hidden part and a circle that bound nothing.
id = 1;
add('triangle', [...chain([point(10, 10), point(90, 30), point(40, 80), point(10, 10)]), row(point(200, 200), point(250, 210), null, {parent: 0}),
  row(point(10, 10), point(-40, 60), null, {parent: 0, visible: false}), row(point(90, 30), point(40, 80), null, {parent: 2, code: 3})]);
// A curved side drawn through its points, closed by two straight ones.
id = 1;
{
  const arc = []; for (let i = 0; i <= 12; i++) { const a = Math.PI * i / 12; arc.push(point(100 + 60 * Math.cos(a), 50 - 60 * Math.sin(a))); }
  add('curve', [row(arc[0], arc.at(-1), arc, {parent: 0}), ...chain([point(40, 50), point(100, 140), point(160, 50)], 1)]);
}
// Ends that miss each other by less than a thousandth meet; by more they do not.
id = 1;
add('near', [...chain([point(0, 0), point(50, 0.0004), point(50.0003, 50), point(0, 50), point(0.0002, -0.0003)]), ...chain([point(300, 0), point(350, 0), point(350, 50), point(300, 50), point(300.01, 0)])]);
// A jittered lattice: many faces, smallest first. Each lattice point is a joint of its own, as a figure's joints are.
id = 1;
{
  const n = 4, at = [];
  for (let i = 0; i <= n; i++) { at.push([]); for (let j = 0; j <= n; j++) at[i].push(point(i * 40 + random() * 12, j * 40 + random() * 12)); }
  const rows = [];
  for (let i = 0; i <= n; i++) for (let j = 0; j <= n; j++) {
    const joint = (a, b) => a * (n + 1) + b + 1;
    if (i < n) rows.push(row(at[i][j], at[i + 1][j], null, {joints: [joint(i, j), joint(i + 1, j)]}));
    if (j < n) rows.push(row(at[i][j], at[i][j + 1], null, {joints: [joint(i, j), joint(i, j + 1)]}));
  }
  add('lattice', rows);
}
// Random edges between random points: crossings make no vertex, faces still close.
id = 1;
{
  const points = Array.from({length: 9}, () => point(Math.round(random() * 300), Math.round(random() * 300)));
  const rows = [];
  for (let k = 0; k < 16; k++) { const a = Math.floor(random() * 9), b = Math.floor(random() * 9); rows.push(row(points[a], points[b], null, {joints: [a + 1, b + 1]})); }
  add('graph', rows);
}
// Fills to pick: the topmost of equal depth wins, a culled or transparent one never does.
id = 1;
{
  const square = (x, y, s) => [point(x, y), point(x + s, y), point(x + s, y + s), point(x, y + s)];
  add('fills', chain([point(0, 0), point(300, 0), point(300, 300)]), [
    {index: 0, points: square(0, 0, 200), z: 1, alpha: 1},
    {index: 1, points: square(50, 50, 200), z: 1, alpha: 0.5},
    {index: 2, points: square(100, 100, 100), z: 3, alpha: 0},
    {index: 3, points: square(0, 150, 150), z: 5, alpha: 1, culled: true},
    {index: 4, points: [point(150, 0), point(300, 0), point(225, 120)], z: 0.5, alpha: 1},
  ]);
}

process.stdout.write(JSON.stringify(cases));
