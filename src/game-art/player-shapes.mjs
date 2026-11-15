/** The two player shapes, classic arms and slim arms, as box models (docs/BLOCKS.md, docs/GAME-ART.md, Shapes):
 * the app's own data, so a person's skin works with no game art connected. Written here from the skin layout every
 * player skin follows (a 64 × 64 picture: head, body, two arms, two legs, and a second layer over each). A posing rig
 * (docs/BLOCKS.md, "A model made for posing"): the origin is the hips, the centre of weight, where the body turns and
 * from where the legs hang; the body carries the head and arms; a hand at the end of each arm is a place to join an
 * item, turned so that an item joined there lies as a held tool does (`HAND_REST`). The feet stand 12 texels below the
 * origin, the top of the head 20 above it. */

import {BOX_MODEL_VERSION, HAND_REST} from './shapes.mjs';

export const PLAYER_ARMS = Object.freeze(['classic', 'slim']);

const box = (origin, size, uv, second) => [{origin, size, uv}, {origin, size, uv: second, layer: 1}];

/** A player shape: `arms` is 'classic' (four texels wide) or 'slim' (three, and half a texel lower). */
export function playerShape(arms = 'classic') {
  if (!PLAYER_ARMS.includes(arms)) throw new RangeError(`Unknown arms ${arms}`);
  const slim = arms === 'slim', width = slim ? 3 : 4, top = slim ? 11.5 : 12, shoulder = top - 2;
  const hand = side => [side * (4 + width / 2), top - 12, 0];
  return {
    version: BOX_MODEL_VERSION, name: 'Player', texture: {w: 64, h: 64}, steps: 8,
    parts: [
      {id: 'body', name: 'Body', parent: null, pivot: [0, 0, 0], end: [0, 12, 0], cubes: box([-4, 0, -2], [8, 12, 4], [16, 16], [16, 32])},
      {id: 'head', name: 'Head', parent: 'body', pivot: [0, 12, 0], end: [0, 20, 0], cubes: box([-4, 12, -4], [8, 8, 8], [0, 0], [32, 0])},
      {id: 'rightArm', name: 'Right arm', parent: 'body', pivot: [-5, shoulder, 0], end: hand(-1), cubes: box([-4 - width, top - 12, -2], [width, 12, 4], [40, 16], [40, 32])},
      {id: 'rightHand', name: 'Right hand', parent: 'rightArm', node: true, pivot: hand(-1), end: hand(-1), rest: [...HAND_REST], cubes: []},
      {id: 'leftArm', name: 'Left arm', parent: 'body', pivot: [5, shoulder, 0], end: hand(1), cubes: box([4, top - 12, -2], [width, 12, 4], [32, 48], [48, 48])},
      {id: 'leftHand', name: 'Left hand', parent: 'leftArm', node: true, pivot: hand(1), end: hand(1), rest: [...HAND_REST], cubes: []},
      {id: 'rightLeg', name: 'Right leg', parent: null, pivot: [-2, 0, 0], end: [-2, -12, 0], cubes: box([-4, -12, -2], [4, 12, 4], [0, 16], [0, 32])},
      {id: 'leftLeg', name: 'Left leg', parent: null, pivot: [2, 0, 0], end: [2, -12, 0], cubes: box([0, -12, -2], [4, 12, 4], [16, 48], [0, 48])},
    ],
  };
}
