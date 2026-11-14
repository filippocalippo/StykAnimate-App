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
