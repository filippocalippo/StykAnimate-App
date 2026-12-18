import test from 'node:test';
import assert from 'node:assert/strict';
import {EASTER_EGG_SEQUENCE, EASTER_EGG_LETTER, stepEasterEgg} from '../src/easter-egg.mjs';

test('the S‑P‑D sequence advances one key at a time and resets on a wrong key', () => {
  // S then P then D completes the three‑code sequence.
  let step = stepEasterEgg('KeyS');
  assert.equal(step, 1);
  step = stepEasterEgg('KeyP', step);
  assert.equal(step, 2);
  step = stepEasterEgg('KeyD', step);
  assert.equal(step, 3, 'the third key completes the sequence');

  // A wrong key resets the run.
  assert.equal(stepEasterEgg('KeyS'), 1);
  assert.equal(stepEasterEgg('KeyQ', 1), 0, 'a wrong second key resets');
  assert.equal(stepEasterEgg('KeyX', 2), 0, 'a wrong final key resets');

  // The sequence is exactly S, P, D and the mark is D.
  assert.deepEqual([...EASTER_EGG_SEQUENCE], ['KeyS', 'KeyP', 'KeyD']);
  assert.equal(EASTER_EGG_LETTER, 'D');
});
