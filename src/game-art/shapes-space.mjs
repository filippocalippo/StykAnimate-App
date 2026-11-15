/** The box model's space (docs/BLOCKS.md): +Y up, +Z the character's front, +X its left, angles in degrees with
 * a rotation `[rx, ry, rz]` meaning `Rz(rz) · Ry(ry) · Rx(rx)` (X applied first), each positive angle
 * counter-clockwise seen from the positive end of its axis. Matrices are 3×3, row-major. */

export const FACE_NAMES = Object.freeze(['front', 'back', 'right', 'left', 'top', 'bottom']);
const RADIANS = Math.PI / 180;

/** Stored numbers keep six decimals: enough for any texel position, and no −0 or float noise in the output. */
export const roundTexel = value => Math.round(value * 1e6) / 1e6 + 0;

export function composeRotation([rx, ry, rz]) {
  const [cx, sx, cy, sy, cz, sz] = [rx, ry, rz].flatMap(angle => [Math.cos(angle * RADIANS), Math.sin(angle * RADIANS)]);
  return [
    cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx,
    sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx,
    -sy, cy * sx, cy * cx,
  ];
}

/** The angles of a rotation matrix, the inverse of composeRotation (Y kept within ±90°). */
export function decomposeRotation(m) {
  const sy = Math.max(-1, Math.min(1, -m[6]));
  const ry = Math.asin(sy);
  if (Math.abs(sy) < 1 - 1e-9) return [Math.atan2(m[7], m[8]), ry, Math.atan2(m[3], m[0])].map(angle => angle / RADIANS);
  return [Math.atan2(-m[5], m[4]) / RADIANS, ry / RADIANS, 0];
}

export const applyRotation = (m, [x, y, z]) => [m[0] * x + m[1] * y + m[2] * z, m[3] * x + m[4] * y + m[5] * z, m[6] * x + m[7] * y + m[8] * z];
export const IDENTITY_ROTATION = Object.freeze([1, 0, 0, 0, 1, 0, 0, 0, 1]);
/** `a · b`: `b` applied first. */
export function multiplyRotation(a, b) {
  const out = new Array(9);
  for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) out[i * 3 + j] = a[i * 3] * b[j] + a[i * 3 + 1] * b[3 + j] + a[i * 3 + 2] * b[6 + j];
  return out;
}
/** The inverse of a rotation, its transpose. */
export const invertRotation = m => [m[0], m[3], m[6], m[1], m[4], m[7], m[2], m[5], m[8]];

// ---- cubes

export const centreOf = cube => cube.origin.map((n, i) => n + cube.size[i] / 2);
/** Corners of a cube in its part's space (its own rotation applied about its pivot, not the part's). */
export function cornersOf(cube) {
  const out = [], matrix = cube.rotation ? composeRotation(cube.rotation) : null;
  for (let i = 0; i < 8; i++) {
    const point = [0, 1, 2].map(axis => cube.origin[axis] + (i >> axis & 1 ? cube.size[axis] : 0));
    out.push(matrix ? applyRotation(matrix, point.map((n, a) => n - cube.pivot[a])).map((n, a) => n + cube.pivot[a]) : point);
  }
  return out;
}
const volume = cube => cube.size[0] * cube.size[1] * cube.size[2];
const area = ([w, h, d]) => w * h + h * d + w * d;
/** A part's main box among `cubes`: the largest by volume (then by surface), first on a tie; second layers do not count. */
export function mainCube(cubes) {
  let best = null;
  for (const cube of cubes) if (!cube.layer && !cube.layerOf && (!best || volume(cube) > volume(best) + 1e-9 || (Math.abs(volume(cube) - volume(best)) <= 1e-9 && area(cube.size) > area(best.size) + 1e-9))) best = cube;
  return best;
}

/** The box layout of a cube `[w, h, d]` from `[u, v]`, as `[u, v, w, h]` per face (whole texels: W = floor(w)…).
 * `mirror` swaps the left and right pictures and flips every face left to right (a negative width). */
export function boxFaceRects([u, v], size, mirror = false) {
  const [w, h, d] = size.map(n => Math.floor(n));
  const rects = {
    top: [u + d, v, w, d], bottom: [u + d + w, v, w, d],
    right: [u, v + d, d, h], front: [u + d, v + d, w, h], left: [u + d + w, v + d, d, h], back: [u + 2 * d + w, v + d, w, h],
  };
  if (!mirror) return rects;
  [rects.right, rects.left] = [rects.left, rects.right];
  for (const face of FACE_NAMES) { const [fu, fv, fw, fh] = rects[face]; rects[face] = [fu + fw, fv, -fw, fh]; }
  return rects;
}
