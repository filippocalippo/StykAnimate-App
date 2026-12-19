import assert from 'node:assert/strict';
import {chromium} from './support/playwright.mjs';

// Issue #56: a click on the canvas when the renderer is transiently absent
// (the gap between a lost device being destroyed and the new stage starting,
// or a click before the stage is ready) must not throw
// "Cannot read properties of null (reading 'pickArtwork')". The artwork
// picker reads `state.renderer.pickArtwork`, so a null renderer must be
// guarded like every other renderer access in app.mjs. A throw here is caught
// by `guarded()` and reported as a console error/toast, not a pageerror, so
// both surfaces are asserted.
const browser = await chromium.launch({channel: 'chrome', headless: true});
const page = await browser.newPage({viewport: {width: 1440, height: 1000}});
const errors = [];
page.on('pageerror', e => errors.push(`pageerror: ${e.message}`));
page.on('console', m => { if (m.type() === 'error') errors.push(`console: ${m.text()}`); });
const settle = () => page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
try {
  await page.goto(process.env.STYK_URL ?? 'http://127.0.0.1:47831');
  await page.waitForFunction(() => window.styk?.ready);
  await page.evaluate(async () => {
    const {emptyDocument, createFrame, createObject} = await import('/src/demo.mjs');
    const r = emptyDocument(), f = r.figure_types[0];
    r.keyframes = [createFrame([createObject(f, 1, 200, 200)], 10)];
    styk.editor.load(r);
    styk.editor.select(null);
    styk.state.handles = true;
    styk.state.tool = 'select';
    styk.fit();
  });
  await settle();
  // Take the renderer away, as a lost device does while the new stage starts,
  // then press on empty canvas as if starting a marquee/select.
  await page.evaluate(() => { styk.state.renderer = null; });
  await page.mouse.move(700, 560);
  await page.mouse.down();
  await page.mouse.up();
  await settle();
  assert.deepEqual(errors, [], `a canvas click with no renderer must not error`);
  await page.evaluate(() => { styk.state.renderer = null; });
  await page.mouse.click(120, 620);
  await settle();
  assert.deepEqual(errors, [], `a second canvas click with no renderer must not error`);
  console.log('PASS canvas clicks with a null renderer raise no error');
} finally {
  await browser.close();
}
