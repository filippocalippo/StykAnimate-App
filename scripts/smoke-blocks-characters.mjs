// Desktop check of block characters (docs/BLOCKS.md, "Box figures" and "Items") in a real window, where a file is chosen or
// dropped: the game art connected from the loopback stand-in of tests/support/game-art-services.mjs (a made-up client archive
// and a made-up release tree of mob shapes, read into a scratch store), then a skin dropped on the stage and offered as a
// character, a skin chosen in Your skin… with the window's file chooser, a mob added from its Library card and an item dragged
// from the Library onto the player's hand. The skin is drawn by the script: nothing of the game is used and nothing leaves the
// machine.
//
//   npm run test:blocks-characters:desktop
import { _electron as electron } from '../tests/support/playwright.mjs';
import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { startGameArtServices } from '../tests/support/game-art-services.mjs';
import { buildZip, rgbaPNG } from '../tests/support/zip-fixture.mjs';
import { javaGameFiles, mobShapes, mobShapesFiles } from '../tests/support/game-art-fixture.mjs';

const root = process.cwd();
const run = path.join(root, 'artifacts', `blocks-characters-${Date.now()}`);
const profile = path.join(run, 'profile'), library = path.join(run, 'library'), store = path.join(run, 'game-art');
await mkdir(profile, { recursive: true });
// Statistics off (docs/STATISTICS.md): a script's runs are not counted and nothing waits to be sent.
await writeFile(path.join(profile, 'stats-state.json'), JSON.stringify({ v: 1, enabled: false, noticeSeen: true }));
const skin = Buffer.from(rgbaPNG(64, 64, (x, y) => [x * 4 % 256, y * 4 % 256, 128, 255]));
const repository = mobShapesFiles().map(({ name, data }) => ({ path: name.replace(/^pack\//, 'resource_pack/'), bytes: typeof data === 'string' ? Buffer.from(data) : data }));
const services = await startGameArtServices({ client: buildZip(javaGameFiles()), shapes: mobShapes(), repository });
const checks = [], errors = [], check = (name, value = true) => { assert.ok(value, name); checks.push(name); console.log('PASS', name); };
let app, page;
try {
  app = await electron.launch({ args: [root], cwd: root, timeout: 45000, env: { ...process.env, STYK_BACKGROUND_WINDOW: '1', STYK_USER_DATA_DIR: profile, STYK_LIBRARY_DIR: library,
    STYK_GAME_ART_DIR: store, STYK_GAME_ART_SERVICES: services.origin } });
  page = await app.firstWindow(); page.on('pageerror', error => errors.push(error.message));
  // Startup can take over 20 s on a busy machine; that is not what this script checks.
  await page.waitForFunction(() => window.styk?.ready, undefined, { timeout: 90000 });
  await page.evaluate(() => window.styk.settingsUI.commit({ uiScaleMode: 'manual', uiScale: 100 }));
  await page.keyboard.press('Escape');
  const connected = await page.evaluate(async () => {
    // A service made for the script over the bridge: what it connects is kept by the main process, where the app's own
    // service, first used after this, reads it.
    const [{ createGameArtService }, { desktopPlatform }] = await Promise.all([import('/src/game-art/service.mjs'), import('/src/game-art/platforms.mjs')]);
    const pack = await createGameArtService({ platform: desktopPlatform(window.stykDesktop) }).connect({ type: 'download', what: 'client' });
    const editor = window.styk.editor;
    editor.select(editor.evaluatedFrame.objects[0].unique_id, -1);
    return { kind: pack.kind, mobs: Boolean(pack.mobs?.connected) };
  });
  check('the game and its mobs connect through the bridge', connected.kind === 'game' && connected.mobs);
  await page.keyboard.press('Delete');
  const names = () => page.evaluate(() => { const e = window.styk.editor; return e.evaluatedFrame.objects.map(o => e.report.figure_types.find(f => f.figure_type_id === o.figure_type_id)?.name); });

  // A skin dropped on the stage: the dialog offers the character, Add character adds it.
  const transfer = await page.evaluateHandle(bytes => {
    const data = new DataTransfer();
    data.items.add(new File([Uint8Array.from(atob(bytes), c => c.charCodeAt(0))], 'Dropped.png', { type: 'image/png' }));
    return data;
  }, skin.toString('base64'));
  for (const type of ['dragenter', 'dragover', 'drop']) await page.locator('#viewport').dispatchEvent(type, { dataTransfer: transfer });
  const dialog = page.locator('#blocks-skin');
  await dialog.waitFor();
  check('a skin dropped on the window\'s stage opens the skin dialog with it', await dialog.getByText('Dropped', { exact: true }).isVisible());
  await dialog.locator('#blocks-skin-add').click();
  await dialog.waitFor({ state: 'detached' });
  check('Add character puts the player on the stage', (await names()).includes('Dropped'));

  // Your skin… with the window's file chooser.
  await page.locator('#library-tab').click();
  await page.getByRole('button', { name: 'Blocks', exact: true }).click();
  await page.getByRole('option', { name: /^Your skin…/ }).dblclick();
  await dialog.waitFor();
  const chooser = page.waitForEvent('filechooser');
  await dialog.getByRole('button', { name: 'Choose skin file…' }).click();
  await (await chooser).setFiles({ name: 'Chosen.png', mimeType: 'image/png', buffer: skin });
  await dialog.getByText('Chosen', { exact: true }).waitFor();
  await dialog.locator('#blocks-skin-add').click();
  await dialog.waitFor({ state: 'detached' });
  check('a skin chosen with the file chooser adds its player', (await names()).includes('Chosen'));
  const player = await page.evaluate(() => { const e = window.styk.editor; e.updateObject({ root_x: 300 }); return e.selectedUid; });

  // A mob from its card.
  await page.getByRole('option', { name: /^Beast, / }).dblclick();
  await page.waitForFunction(() => window.styk.editor.evaluatedFrame.objects.length === 3);
  check('a mob\'s card adds the mob', (await names()).includes('Beast'));

  // An item dragged from the Library onto the player's hand.
  const hand = await page.evaluate(uid => {
    const e = window.styk.editor, slot = e.evaluatedFrame.objects.findIndex(o => o.unique_id === uid), pose = e.getBoxPose({ object: uid });
    const segment = pose.parts.find(p => p.node && p.name === 'Right hand').segment, at = e.geometry.objects.get(slot).joints.get(segment);
    const view = window.styk.state.view, rect = document.getElementById('viewport').getBoundingClientRect();
    return { x: rect.left + view.x + at.x * view.scale, y: rect.top + view.y + at.y * view.scale, segment };
  }, player);
  const card = page.getByRole('option', { name: /^Ruby Sword, / });
  await card.scrollIntoViewIfNeeded();
  const box = await card.boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  for (let step = 1; step <= 12; step++) { await page.mouse.move(box.x + (hand.x - box.x) * step / 12, box.y + (hand.y - box.y) * step / 12); await page.waitForTimeout(25); }
  await page.mouse.up();
  await page.waitForFunction(() => window.styk.editor.evaluatedFrame.objects.length === 4, undefined, { timeout: 10000 });
  check('an item dropped on the hand is held there', await page.evaluate(({ uid, segment }) => {
    const e = window.styk.editor, frame = e.evaluatedFrame, item = frame.objects.at(-1);
    return item.join?.target_handle_id === segment && frame.objects[item.join.target_object_slot].unique_id === uid;
  }, { uid: player, segment: hand.segment }));
  assert.deepEqual(errors, []); check('no browser errors');
  await writeFile(path.join(run, 'evidence.json'), JSON.stringify({ checks, errors }, null, 2));
  console.log(JSON.stringify({ run, checks: checks.length }, null, 2));
} catch (error) { await page?.screenshot({ path: path.join(run, 'failure.png') }).catch(() => {}); throw error; }
finally { if (app) await app.evaluate(({ app }) => app.exit(0)).catch(() => {}); await services.close(); }
