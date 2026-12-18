/**
 * The S‑P‑D easter egg (src/easter-egg.mjs, issue #23): a press in the blank
 * area of the stage header (the window's top‑right corner) arms it, then typing
 * S, P, D shows a "D" pinned to the window's top‑right corner in a monospace
 * font and the current text colour. A second armed S‑P‑D hides it again.
 *
 *   - ordinary keys before the blank press do nothing (no mark appears);
 *   - a blank press on the header, then S‑P‑D, shows the mark at the top‑right;
 *   - a second armed S‑P‑D hides the mark again.
 *
 * Serve the repository (STYK_URL or http://127.0.0.1:47831) and run
 * `node tests/easter-egg.browser.mjs`.
 */
import assert from 'node:assert/strict';
import {chromium} from './support/playwright.mjs';

const URL = process.env.STYK_URL || 'http://127.0.0.1:47831';
const browser = await chromium.launch({channel: 'chrome', headless: true});
const page = await browser.newPage({viewport: {width: 1440, height: 960}});
const errors = [];
page.on('pageerror', error => errors.push(error.message));
const check = (name, value = true) => { assert.ok(value, name); console.log('PASS', name); };
const mark = () => page.evaluate(() => {
  const el = document.querySelector('.easter-egg-d');
  return el && !el.hidden ? el.textContent : null;
});
const blankPress = () => page.evaluate(() => {
  const head = document.querySelector('.stage-head');
  const box = head.getBoundingClientRect();
  // A point at the header's far right, inside the head but off every control
  // (the view cluster and zoom are left of it in a 1440px window).
  head.dispatchEvent(new PointerEvent('pointerdown', {
    bubbles: true, cancelable: true, clientX: box.right - 2, clientY: box.top + 2, pointerId: 1,
  }));
});
try {
  await page.goto(URL);
  await page.waitForFunction(() => window.styk?.ready);

  check('no mark before the sequence', await mark() === null);
  await page.keyboard.press('KeyP');
  check('a P with no blank press shows nothing', await mark() === null);

  await blankPress();
  await page.keyboard.press('KeyS');
  await page.keyboard.press('KeyP');
  await page.keyboard.press('KeyD');
  check('S‑P‑D after a blank press shows D', await mark() === 'D');

  await blankPress();
  await page.keyboard.press('KeyS');
  await page.keyboard.press('KeyP');
  await page.keyboard.press('KeyD');
  check('a second armed S‑P‑D hides the mark', await mark() === null);

  if (errors.length) throw new Error(`page errors: ${errors.join(' | ')}`);
  console.log('ok easter-egg.browser.mjs');
} finally {
  await browser.close();
}
