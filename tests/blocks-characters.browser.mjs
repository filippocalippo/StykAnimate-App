/**
 * Block characters in the browser build (docs/BLOCKS.md, "Box figures" and "Items"), with real pointer and key events: a mob
 * added from its Library card, a player from Your skin… (a file chosen, the preview drawn, Add character), a click on a part
 * selecting that part, the depth key held while a part is dragged (the point held follows the pointer: sideways turns a head,
 * up tilts every part in the pose and in the picture whatever the tool and the joints shown, right then up does both in one
 * undo, seen from the side up at the face and at the back of the head tilt opposite ways; the body leans; over the origin or no
 * figure the selection turns; nothing is drawn on the stage for it), an arm's handles as large as the head's, Q and E, the dial in
 * Properties dragged and stepped with the arrow keys, a part's Angle (its swing: 0 at rest facing right, typed, one undo), a mob's look changed, an item dragged from the Library onto a hand (the
 * message slot says where it will be held; one undo takes it away), a press on an arm's end swinging the arm with no handle drawn
 * at its hand, IK on both feet keeping them on their pins while the figure is dragged down by its origin and a pinned foot dragged up, and a skin dropped on the stage
 * offered as a character with Add as picture for an ordinary image. The game and the mobs are the made-up archives of tests/support/game-art-fixture.mjs and
 * the skin is drawn by the test: nothing of the game is used.
 *
 *   npm run test:blocks-characters            (starts its own server)
 *   npm run test:browser -- blocks-characters
 */
import {chromium} from './support/playwright.mjs';
import path from 'node:path';
import assert from 'node:assert/strict';
import backendService from '../desktop/web-host.cjs';
import {javaGame, mobShapes} from './support/game-art-fixture.mjs';
import {rgbaPNG} from './support/zip-fixture.mjs';

const root = path.resolve(import.meta.dirname, '..');
const backend = process.env.STYK_URL ? null : await backendService.startDesktopHost({appRoot: root});
const origin = process.env.STYK_URL ?? backend.origin;
const skin = Buffer.from(rgbaPNG(64, 64, (x, y) => [x * 4 % 256, y * 4 % 256, 128, 255]));
let browser;
const checks = [];
const check = (name, value, seen = '') => { assert.ok(value, `${name} ${seen}`); checks.push(name); console.log('PASS', name); };
// The panels and the message slot follow an edit a moment after it: what the screen shows is read until it shows it.
const eventually = async (read, timeout = 5000) => {
  for (const until = Date.now() + timeout; ;) {
    if (await read()) return true;
    if (Date.now() > until) return false;
    await new Promise(resolve => setTimeout(resolve, 25));
  }
};
try {
  browser = await chromium.launch({channel: 'chrome', headless: true});
  const page = await browser.newPage({viewport: {width: 1440, height: 900}});
  const errors = []; page.on('pageerror', error => errors.push(error.stack));
  await page.goto(origin);
  await page.waitForFunction(() => window.styk?.ready);
  await page.keyboard.press('Escape');

  // The made-up game and its mobs, connected through a service on a store in memory (the Library's own reads).
  await page.evaluate(async ([game, shapes]) => {
    const bytes = text => Uint8Array.from(atob(text), c => c.charCodeAt(0));
    const [{createGameArtService}, {webPlatform}, {MemoryBackend, WebGameArtStore}, {gameArt}, {sha256Hex}] = await Promise.all([
      import('/src/game-art/service.mjs'), import('/src/game-art/platforms.mjs'), import('/src/game-art/web-store.mjs'), import('/src/blocks/app-context.mjs'), import('/src/game-art/sha256.mjs')]);
    const archives = {client: bytes(game), shapes: bytes(shapes)};
    const download = async request => {
      const archive = archives[request.what === 'shapes' ? 'shapes' : 'client'];
      return {bytes: archive.slice().buffer, size: archive.length, sha256: await sha256Hex(archive), version: request.what === 'shapes' ? 'v-test' : 'test-1', type: 'release'};
    };
    const service = createGameArtService({platform: webPlatform({store: new WebGameArtStore({backend: new MemoryBackend(), channel: null, storage: null}), download})});
    await service.connect({type: 'download', what: 'client'}, {mobs: false});
    await service.connect({type: 'download', what: 'shapes'});
    gameArt({use: service});
    const editor = window.styk.editor;
    editor.select(editor.evaluatedFrame.objects[0].unique_id, -1);
  }, [Buffer.from(javaGame()).toString('base64'), Buffer.from(mobShapes()).toString('base64')]);
  await page.keyboard.press('Delete');
  const figures = () => page.evaluate(() => window.styk.editor.evaluatedFrame.objects.map(object => object.unique_id));
  const pose = () => page.evaluate(() => window.styk.editor.getBoxPose());
  const toPage = point => page.evaluate(({x, y}) => {
    const view = window.styk.state.view, rect = document.getElementById('viewport').getBoundingClientRect();
    return {x: rect.left + view.x + x * view.scale, y: rect.top + view.y + y * view.scale};
  }, point);

  // ---- A mob from its card ----
  await page.locator('#library-tab').click();
  await page.getByRole('button', {name: 'Blocks', exact: true}).click();
  await page.getByRole('option', {name: /^Beast, /}).dblclick();
  await page.waitForFunction(() => window.styk.editor.getBoxPose()?.parts.length > 0);
  check('a double-click on a mob\'s card adds it, selected, at the stage\'s centre', (await page.evaluate(() => {
    const e = window.styk.editor, object = e.object;
    return e.report.figure_types.find(f => f.figure_type_id === object.figure_type_id).name === 'Beast' && object.root_x === e.report.canvas_width / 2;
  })));
  const beast = await page.evaluate(() => window.styk.editor.selectedUid);

  // ---- A player from Your skin… ----
  await page.getByRole('option', {name: /^Your skin…/}).dblclick();
  const dialog = page.locator('#blocks-skin');
  await dialog.waitFor();
  check('the skin dialog shows the app\'s plain skin until a file is chosen, and can add it', await eventually(async () => await dialog.getByText('The app\'s plain skin').isVisible() && await dialog.locator('#blocks-skin-add').isEnabled()));
  const chooser = page.waitForEvent('filechooser');
  await dialog.getByRole('button', {name: 'Choose skin file…'}).click();
  await (await chooser).setFiles({name: 'Alex.png', mimeType: 'image/png', buffer: skin});
  await dialog.getByText('Alex', {exact: true}).waitFor();
  check('the chosen file names the character and its arms are preselected from it', await eventually(async () => await dialog.getByRole('button', {name: 'Classic'}).getAttribute('aria-pressed') === 'true'));
  await page.waitForFunction(() => {
    const canvas = document.querySelector('#blocks-skin-dial canvas');
    if (!canvas?.width) return false;
    const data = canvas.getContext('2d').getImageData(canvas.width / 2 - 4, canvas.height / 2 - 4, 8, 8).data;
    return data.some((value, i) => i % 4 === 3 && value === 255) && new Set([...data].filter((_, i) => i % 4 === 0)).size > 1;
  }, null, {timeout: 15000});
  check('the preview draws the character in the dial\'s middle (the engine\'s preview)', true);
  await page.locator('#blocks-skin-dial').press('ArrowRight');
  check('the preview turns with the arrow keys', await eventually(async () => await page.locator('#blocks-skin-dial').getAttribute('aria-valuetext') === 'Turned right, 45°'));
  await dialog.locator('#blocks-skin-add').click();
  await dialog.waitFor({state: 'detached'});
  const player = await page.evaluate(() => window.styk.editor.selectedUid);
  check('Add character adds the player, named after its file', await page.evaluate(uid => {
    const e = window.styk.editor, object = e.evaluatedFrame.objects.find(o => o.unique_id === uid);
    return e.report.figure_types.find(f => f.figure_type_id === object.figure_type_id).name === 'Alex';
  }, player));
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, -1); e.updateObject({root_x: 640}); }, player);
  await page.locator('#properties-tab').click();

  // ---- A click on a part selects it ----
  // The player stands at its hips (the origin, at the stage's middle height); the middle of its head is 16 texels above, 4 units each.
  const head = await toPage({x: 640, y: 270 - 16 * 4});
  await page.mouse.click(head.x, head.y);
  check('a click on the head\'s face selects the head', await page.evaluate(() => window.styk.editor.figure.segments[window.styk.editor.selectedJoint]?.name) === 'Head');

  // ---- The depth key held: a drag sideways across the face turns the head as far as the face can follow, as one step of history ----
  const before = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize()));
  await page.keyboard.down('d');
  check('while D is held the message slot names what turns and its view', await eventually(async () => /Head\s*· front · 0°/.test(await page.locator('#toast').innerText())));
  await page.mouse.move(head.x, head.y);
  await page.mouse.down();
  for (let step = 1; step <= 10; step++) { await page.mouse.move(head.x + step * 5, head.y); await page.waitForTimeout(25); }
  check('the message slot follows the drag', await eventually(async () => /Head\s*· facing right · 90°/.test(await page.locator('#toast').innerText())));
  await page.mouse.up();
  await page.keyboard.up('d');
  const turned = await pose();
  check('a 50 px drag turned the head to its side, two views', turned.parts.find(p => p.name === 'Head').view.turnDegrees === 90);
  await page.keyboard.press('Control+z');
  check('one undo takes the whole drag back', await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === before);
  await page.keyboard.press('Control+y');

  // ---- Q and E on the selection, Shift tilts ----
  await page.locator('#viewport').focus();
  await page.keyboard.press('e');
  await page.keyboard.press('Shift+E');
  const keyed = (await pose()).parts.find(p => p.name === 'Head').view;
  check('E turns the head a view and Shift+E tilts it up', keyed.turnDegrees === 135 && keyed.tiltDegrees === 45);

  // ---- The dial in Properties ----
  const dial = page.locator('#box-dial');
  await dial.waitFor();
  check("Properties shows the head's Pose, a slider a screen reader names", await eventually(async () => await page.locator('[data-section="box-turn"]').getByText('Pose', {exact: true}).isVisible() && await dial.getAttribute('role') === 'slider' && await dial.getAttribute('aria-valuetext') === 'Turned away, right, 135°'));
  const box = await dial.boundingBox(), centre = {x: box.x + box.width / 2, y: box.y + box.height / 2}, r = box.width / 2 - 6;
  const beforeDial = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize()));
  // From the bottom notch (the front) around to the left (a turn to the viewer's left, -90°).
  await page.mouse.move(centre.x, centre.y + r);
  await page.mouse.down();
  for (const angle of [20, 45, 70, 90]) { const a = angle * Math.PI / 180; await page.mouse.move(centre.x - r * Math.sin(a), centre.y + r * Math.cos(a)); await page.waitForTimeout(30); }
  await page.mouse.up();
  check('dragging around the dial turns through its notches', (await pose()).parts.find(p => p.name === 'Head').view.turnDegrees === 270);
  await page.keyboard.press('Control+z');
  check('a dial drag is one undo', await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === beforeDial);
  await dial.focus();
  await page.keyboard.press('Home');
  check('the dial\'s keys step it (Home: the front)', await eventually(async () => (await pose()).parts.find(p => p.name === 'Head').view.turnDegrees === 0 && await dial.getAttribute('aria-valuenow') === '0'));

  // ---- Turned sideways, a part shows the view it is seen in ----
  // The figure faces right and its head is at rest: the head is seen from its right, and its dial and words say so (they once
  // said front, the head's own turn). The test's skin has a colour per texel (red is 4 × its column): the head's right side is
  // columns 0-7 of the skin's face row and its front 8-15, its hat's 32-39 and 40-47, so the middle of the dial's picture says
  // which face it shows.
  await page.evaluate(uid => {
    const e = window.styk.editor;
    e.select(uid, -1); e.setBoxFacing({facing: 90});
    e.setBoxPart({segment: e.getBoxPose().parts.find(p => p.name === 'Head').segment, turn: 0, tilt: 0});
    e.select(uid, e.figure.segments.findIndex(s => s.name === 'Head'));
  }, player);
  const poseWords = () => page.locator('#inspector .box-turn-view').innerText();
  const dialFace = () => page.evaluate(() => {
    const canvas = document.querySelector('#box-dial canvas');
    if (!canvas?.width) return null;
    const [r, , b, a] = canvas.getContext('2d').getImageData(Math.floor(canvas.width / 2), Math.floor(canvas.height / 2), 1, 1).data;
    if (a !== 255 || b !== 128) return null;
    return r <= 28 || (r >= 128 && r <= 156) ? 'right' : (r >= 32 && r <= 60) || (r >= 160 && r <= 188) ? 'front' : 'other';
  });
  check('facing right, the head\'s dial and the Pose words say it is seen from its right', await eventually(async () =>
    await dial.getAttribute('aria-valuetext') === 'Facing right, 90°' && await poseWords() === 'Facing right'));
  check('and the dial\'s picture shows the head\'s right side', await eventually(async () => await dialFace() === 'right', 10000));
  const beforeFront = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize()));
  const front = await dial.boundingBox();
  await page.mouse.click(front.x + front.width / 2, front.y + front.height - 6);
  const headNow = async () => (await pose()).parts.find(p => p.name === 'Head');
  check('the front notch chosen, the head is seen from the front and the words say front', await eventually(async () =>
    (await headNow()).seen.turnDegrees === 0 && await dial.getAttribute('aria-valuetext') === 'Front, 0°' && await poseWords() === 'Front'));
  check('and the dial\'s picture shows the head\'s front', await eventually(async () => await dialFace() === 'front', 10000));
  await page.keyboard.press('Control+z');
  check('one undo turns the head back', await eventually(async () => await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === beforeFront));

  // ---- A part's Angle is its swing ----
  // Facing right, the head at rest is stored pointing up the picture (the direction its bone is drawn in), and its Angle reads 0;
  // typed 30 it swings 30 degrees clockwise in the picture about its base, reads 30, and one undo puts it back.
  const angleField = page.locator('#inspector input[data-property="box_swing"]');
  await angleField.scrollIntoViewIfNeeded();
  const headBone = () => page.evaluate(uid => {
    const part = window.styk.editor.getBoxPose({object: uid}).parts.find(p => p.name === 'Head');
    return Math.atan2(part.end.y - part.base.y, part.end.x - part.base.x) * 180 / Math.PI;
  }, player);
  check('facing right, the head at rest reads Angle 0', await eventually(async () => Number(await angleField.inputValue()) === 0 && (await headNow()).swing === 0));
  const [beforeAngle, restBone] = [await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())), await headBone()];
  await angleField.fill('30');
  await angleField.press('Enter');
  check('typing 30 swings the head 30 degrees in the picture and reads 30', await eventually(async () => {
    const turned = ((await headBone()) - restBone + 540) % 360 - 180;
    return Math.abs(turned - 30) < 0.01 && Number(await angleField.inputValue()) === 30 && Math.abs((await headNow()).swing - 30) < 1e-9;
  }));
  await angleField.evaluate(input => input.blur());
  await page.keyboard.press('Control+z');
  check('one undo swings it back, Angle 0', await eventually(async () => await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === beforeAngle && Number(await angleField.inputValue()) === 0));
  // Its label dragged 20 px to the right swings it 20 degrees, as one undo.
  const angleLabel = page.locator('#inspector [data-property-row="box_swing"] [data-property-scrub]');
  await angleLabel.scrollIntoViewIfNeeded();
  const grip = await angleLabel.boundingBox();
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
  await page.mouse.down();
  for (const dx of [5, 10, 15, 20]) { await page.mouse.move(grip.x + grip.width / 2 + dx, grip.y + grip.height / 2); await page.waitForTimeout(30); }
  await page.mouse.up();
  check('the Angle label dragged 20 px swings the head 20 degrees', await eventually(async () => Math.abs((await headNow()).swing - 20) < 1e-6 && Number(await angleField.inputValue()) === 20));
  await page.keyboard.press('Control+z');
  check('and one undo takes the drag back', await eventually(async () => await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === beforeAngle));
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, -1); e.setBoxFacing({facing: 0}); }, player);

  // ---- A mob's look ----
  await page.evaluate(uid => window.styk.editor.select(uid, -1), beast);
  const looks = page.locator('[data-section="box-looks"]');
  await looks.waitFor({timeout: 5000});
  if (!(await looks.locator('select').first().isVisible())) await looks.locator('.inspector-title, summary, button').first().click();
  const coat = looks.locator('select').first();
  await coat.waitFor();
  const lookBefore = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize()));
  await coat.selectOption({index: 1});
  await page.waitForFunction(uid => {
    const e = window.styk.editor, object = e.evaluatedFrame.objects.find(o => o.unique_id === uid);
    return Object.keys(e.report.figure_types.find(f => f.figure_type_id === object.figure_type_id)._styk.box.source.look ?? {}).length > 0;
  }, beast, {timeout: 10000});
  check('a look chosen re-skins the mob', true);
  await page.keyboard.press('Control+z');
  check('as one undo', await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === lookBefore);

  // ---- An item dragged onto a hand ----
  await page.locator('#library-tab').click();
  const hand = await page.evaluate(uid => {
    const e = window.styk.editor, slot = e.evaluatedFrame.objects.findIndex(o => o.unique_id === uid), pose = e.getBoxPose({object: uid});
    const segment = pose.parts.find(p => p.node && p.name === 'Right hand').segment;
    const at = e.geometry.objects.get(slot).joints.get(segment);
    return {x: at.x, y: at.y, segment};
  }, player);
  const handOnPage = await toPage(hand);
  const card = page.getByRole('option', {name: /^Ruby Sword, /});
  await card.scrollIntoViewIfNeeded();
  const cardBox = await card.boundingBox();
  const beforeItem = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize()));
  await page.mouse.move(cardBox.x + cardBox.width / 2, cardBox.y + cardBox.height / 2);
  await page.mouse.down();
  for (let step = 1; step <= 12; step++) {
    await page.mouse.move(cardBox.x + (handOnPage.x - cardBox.x) * step / 12, cardBox.y + (handOnPage.y - cardBox.y) * step / 12);
    await page.waitForTimeout(25);
  }
  await page.waitForTimeout(100);
  check('over the hand, the message slot says where the item will be held', await eventually(async () => /Drop to hold in Alex · Right hand/.test(await page.locator('#toast').innerText())));
  check('and the cursor carries its picture', await page.locator('.library-drag-ghost .blocks-picture').count() === 1);
  check('and the stage does not also say it would be added to the scene', await page.locator('.library-drop-target').evaluate(element => getComputedStyle(element, '::after').content) === 'none');
  await page.mouse.up();
  await page.waitForFunction(() => window.styk.editor.evaluatedFrame.objects.some(o => o.join?.target_handle_id && window.styk.editor.report.figure_types.find(f => f.figure_type_id === o.figure_type_id)?._styk?.box?.item), null, {timeout: 10000});
  check('dropped, the item is inserted and held in that hand', await page.evaluate(({uid, segment}) => {
    const e = window.styk.editor, frame = e.evaluatedFrame, item = frame.objects.find(o => e.report.figure_types.find(f => f.figure_type_id === o.figure_type_id)?._styk?.box?.item);
    return item.join.target_handle_id === segment && frame.objects[item.join.target_object_slot].unique_id === uid;
  }, {uid: player, segment: hand.segment}));
  // The Library keeps the keys while it has focus: the message's own Undo takes the step back.
  check('the message slot says what was held where, with Undo', await eventually(async () => /Ruby Sword held in Alex · Right hand/.test(await page.locator('#toast').innerText())));
  await page.locator('#toast').getByRole('button', {name: 'Undo'}).click();
  const afterUndo = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize()));
  check('one undo takes the item and its hold away', afterUndo === beforeItem);

  // ---- Parts that overlap: a click takes the nearest, a click again the one behind ----
  await page.locator('#properties-tab').click();
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, -1); e.resetPose(); e.setBoxFacing({facing: 90}); e.select(null); }, player);
  const side = await page.evaluate(uid => {
    const e = window.styk.editor, slot = e.evaluatedFrame.objects.findIndex(o => o.unique_id === uid), g = e.geometry.objects.get(slot);
    const arm = g.segments.find(s => s.seg?.name === 'Right arm') ?? g.segments.find(s => s.seg?.name === 'Left arm');
    // Below the middle of the arm: its base handle, a handle-width down from the shoulder once it is selected, is clear of it.
    return {x: (arm.start.x + arm.end.x) / 2, y: (arm.start.y + arm.end.y) / 2 + 6};
  }, player);
  const sidePoint = await toPage(side), partName = () => page.evaluate(() => window.styk.editor.figure?.segments?.[window.styk.editor.selectedJoint]?.name ?? null);
  // A click finds a part in the picture the stage drew last: a pose set from here is clicked once the stage shows it.
  const shown = (point, name) => page.waitForFunction(({uid, point, name}) => {
    const {editor, state} = window.styk, hit = state.renderer.pickArtwork?.(point, {scale: state.view.scale});
    return hit?.uid === uid && new RegExp(name, 'i').test(editor.geometry.objects.get(hit.slot)?.segments?.[hit.part]?.seg?.name ?? '');
  }, {uid: player, point, name});
  await shown(side, 'arm');
  await page.mouse.click(sidePoint.x, sidePoint.y);
  const nearest = await partName();
  check('seen from the side, a click on the arm over the body takes the arm, and the message slot says a click again reaches behind', await eventually(async () => /arm/i.test(nearest ?? '') && /click again for the part behind/.test(await page.locator('#toast').innerText())));
  await page.mouse.click(sidePoint.x, sidePoint.y);
  check('a click again takes the part behind it', (await partName()) === 'Body');

  // ---- A part moved as a whole by its base handle, and put back ----
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, -1); e.setBoxFacing({facing: 0}); }, player);
  const armPart = () => page.evaluate(uid => window.styk.editor.getBoxPose({object: uid}).parts.find(p => p.name === 'Right arm'), player);
  let arm = await armPart();
  const armCentre = {x: (arm.base.x + arm.end.x) / 2, y: (arm.base.y + arm.end.y) / 2}, armMiddle = await toPage(armCentre);
  await shown(armCentre, 'Right arm');
  await page.mouse.click(armMiddle.x, armMiddle.y);
  const basePoint = await toPage(arm.base);
  await page.mouse.move(basePoint.x + 1, basePoint.y + 1);
  await page.mouse.move(basePoint.x, basePoint.y);
  check('over the selected arm\'s base the message slot says it moves the arm', await eventually(async () => /Right arm\s*· drag to move it as a whole/.test(await page.locator('#toast').innerText())));
  check('and the cursor says it moves', await page.evaluate(() => document.getElementById('overlay').style.cursor) === 'move');
  const beforeMove = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())), scale = await page.evaluate(() => window.styk.state.view.scale);
  const history = () => page.evaluate(() => ({undo: window.styk.editor.undoLabel, document: JSON.stringify(window.styk.editor.serialize())}));
  const untouched = await history();
  await page.mouse.down(); await page.mouse.up();
  check('a click on the base without a move changes nothing', JSON.stringify(await history()) === JSON.stringify(untouched));
  await page.waitForTimeout(600); // past the double-click interval
  await page.mouse.down();
  for (let step = 1; step <= 4; step++) { await page.mouse.move(basePoint.x + step * 6, basePoint.y); await page.waitForTimeout(20); }
  await page.keyboard.press('Escape');
  await page.mouse.up();
  check('Esc during the drag puts the arm back, with no step of history', JSON.stringify(await history()) === JSON.stringify(untouched));
  await page.mouse.move(basePoint.x, basePoint.y);
  await page.mouse.down();
  for (let step = 1; step <= 6; step++) { await page.mouse.move(basePoint.x + step * 5, basePoint.y + step * 4); await page.waitForTimeout(20); }
  await page.mouse.up();
  const moved = await armPart();
  check('a drag on the base moves the arm under the pointer, its end with it', Math.abs(moved.base.x - arm.base.x - 30 / scale) < .5 && Math.abs(moved.base.y - arm.base.y - 24 / scale) < .5
    && Math.abs(moved.end.x - arm.end.x - 30 / scale) < .5 && moved.offset.some(value => value !== 0));
  check('the part\'s Pose shows its Position, with Put back', await eventually(async () => await page.locator('#inspector input[data-property="box_offset_x"]').inputValue() !== '0' && await page.locator('#inspector [data-action="box-part-put-back"]').isEnabled()));
  await page.keyboard.press('Control+z');
  check('one undo takes the whole move back', await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === beforeMove);
  await page.keyboard.press('Control+y');
  const movedBase = await toPage((await armPart()).base);
  await page.mouse.click(movedBase.x, movedBase.y, {button: 'right'});
  check('the stage menu offers to put the part back', await eventually(async () => await page.getByRole('menuitem', {name: 'Put back in place'}).isVisible()));
  await page.keyboard.press('Escape');
  await page.mouse.dblclick(movedBase.x, movedBase.y);
  arm = await armPart();
  check('a double-click on the base puts the arm back where it hangs', arm.offset[0] === 0 && arm.offset[1] === 0);

  // ---- Holding D: a part follows the hand that holds it, whatever the tool and joints shown; nothing is drawn on the stage ----
  await page.evaluate(([uid, mob]) => {
    const e = window.styk.editor;
    e.select(mob, -1); e.updateObject({root_x: 360});
    e.select(uid, -1); e.resetPose(); e.setBoxFacing({facing: 0});
    for (const part of e.getBoxPose().parts) e.setBoxPart({segment: part.segment, turn: 0, tilt: 0});
    e.select(null);
  }, [player, beast]);
  /** A point (scene units) where the stage's pick finds part `name` of figure `uid` on top, once the stage shows it: `t` of the way
   * from its base to its end, moved `along` scene units across its bone (to its right as the bone points), or the nearest such. */
  const partPoint = async (uid, name, {t = 0.5, across = 0} = {}) => (await page.waitForFunction(({uid, name, t, across}) => {
    const {editor, state} = window.styk, pose = editor.getBoxPose({object: uid}), part = pose?.parts.find(p => p.name === name);
    const slot = editor.evaluatedFrame.objects.findIndex(o => o.unique_id === uid), g = editor.geometry.objects.get(slot);
    if (!part?.base || !part.end) return null;
    const dx = part.end.x - part.base.x, dy = part.end.y - part.base.y, length = Math.hypot(dx, dy) || 1;
    const cx = part.base.x + dx * t - dy / length * across, cy = part.base.y + dy * t + dx / length * across;
    for (let r = 0; r < 30; r++) for (let a = 0; a < 16; a++) {
      const p = {x: cx + r * Math.cos(a * Math.PI / 8), y: cy + r * Math.sin(a * Math.PI / 8)}, hit = state.renderer.pickArtwork?.(p, {scale: state.view.scale});
      if (hit?.uid === uid && g.segments[hit.part]?.seg?.name === name) return p;
    }
    return null;
  }, {uid, name, t, across})).jsonValue();
  /** A clip of the page around figure `uid`, and the stage's picture in it (the overlay of joints hidden). */
  const clipOf = async uid => {
    const b = await page.evaluate(uid => { const e = window.styk.editor; return e.geometry.objects.get(e.evaluatedFrame.objects.findIndex(o => o.unique_id === uid)).bounds; }, uid);
    const a = await toPage({x: b.minX - 30, y: b.minY - 30}), c = await toPage({x: b.maxX + 30, y: b.maxY + 30});
    return {x: a.x, y: a.y, width: c.x - a.x, height: c.y - a.y};
  };
  const picture = async clip => {
    await page.evaluate(() => { document.getElementById('overlay').style.visibility = 'hidden'; });
    try { return await page.screenshot({clip}); } finally { await page.evaluate(() => { document.getElementById('overlay').style.visibility = ''; }); }
  };
  const viewOf = (uid, name) => page.evaluate(({uid, name}) => {
    const view = window.styk.editor.getBoxPose({object: uid}).parts.find(p => p.name === name).view, signed = d => (((d % 360) + 540) % 360) - 180;
    return {turn: signed(view.turnDegrees), tilt: signed(view.tiltDegrees)};
  }, {uid, name});
  const tiltOf = async (uid, name) => (await viewOf(uid, name)).tilt;
  const facingOf = uid => page.evaluate(uid => window.styk.editor.getBoxPose({object: uid}).view.turnDegrees, uid);
  // Drags are measured in the head's width on the page (8 texels), so they ask the same of the part at any zoom.
  const headWidth = await page.evaluate(() => 32 * window.styk.state.view.scale);
  const line = (dx, dy, steps = 12) => Array.from({length: steps}, (_, i) => [dx * (i + 1) / steps, dy * (i + 1) / steps]);
  const up = line(0, -2 * headWidth);
  /** Holding D, a drag from `at` (page pixels) through `moves` (offsets from it), and D let go. */
  const dragWithD = async (at, moves) => {
    await page.locator('#viewport').focus();
    await page.keyboard.down('d');
    await page.mouse.move(at.x, at.y);
    await page.mouse.down();
    for (const [dx, dy] of moves) { await page.mouse.move(at.x + dx, at.y + dy); await page.waitForTimeout(20); }
    await page.mouse.up();
    await page.keyboard.up('d');
  };
  /** A D-drag up over part `name` of `uid` tilts that part a view or more and changes the picture; one undo takes it back. */
  const tiltsUp = async (uid, name, moves = up, where = {}) => {
    const at = await toPage(await partPoint(uid, name, where)), clip = await clipOf(uid), before = await tiltOf(uid, name), shot = await picture(clip);
    await dragWithD(at, moves);
    const pose = Math.abs((await tiltOf(uid, name)) - before) >= 45, drawn = await eventually(async () => !(await picture(clip)).equals(shot));
    await page.keyboard.press('Control+z');
    return pose && drawn && (await tiltOf(uid, name)) === before;
  };
  await page.locator('#viewport').focus();
  // Joints of unselected figures hidden (Ctrl+H) and the figure not selected: the press still finds the head by its faces.
  await page.keyboard.press('Control+h');
  check('with D held a drag up over the face of a figure that is not selected tilts its head, in the pose and in the picture', await tiltsUp(player, 'Head'));
  check('and over a leg', await tiltsUp(player, 'Right leg'));
  await page.keyboard.press('Control+h');
  // Joints hidden altogether (Shift+J): over the body, up leans it and sideways turns the whole figure.
  await page.keyboard.press('Shift+J');
  check('with joints hidden, a drag up over the body leans the body', await tiltsUp(player, 'Body'));
  const body = await toPage(await partPoint(player, 'Body'));
  await dragWithD(body, line(headWidth, 0));
  check('and a drag sideways over the body turns the whole figure that way', (await facingOf(player)) > 0 && (await tiltOf(player, 'Body')) === 0);
  await page.keyboard.press('Control+z');
  await page.keyboard.press('Shift+J');
  // Another tool (Pan, H, whose drag pans): a D-drag up over an arm tilts the arm.
  await page.keyboard.press('h');
  check('with the Pan tool, a drag up over an arm tilts the arm', await tiltsUp(player, 'Right arm'));
  await page.locator('#viewport').focus();
  await page.keyboard.press('v');
  check('a drag that starts 5 px sideways and then goes up tilts', await tiltsUp(player, 'Head', [[5, 0], ...up.map(([, dy]) => [5, dy])]));
  check('a mob\'s head tilts the same way', await tiltsUp(beast, 'Head'));

  // Across the middle of a head seen from the front: sideways turns it as far as its face can follow, and never tilts it.
  const face = await toPage(await partPoint(player, 'Head'));
  await dragWithD(face, line(2.5 * headWidth, 0, 20));
  check('a purely sideways drag of several views across the middle of a head seen from the front turns it and does not tilt it',
    JSON.stringify(await viewOf(player, 'Head')) === JSON.stringify({turn: 90, tilt: 0}), JSON.stringify(await viewOf(player, 'Head')));
  await page.keyboard.press('Control+z');
  // One drag, right then up: the head turns and tilts, in the pose and in the picture, as one step of history.
  const beforeBoth = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())), headClip = await clipOf(player), headShot = await picture(headClip);
  await dragWithD(face, [...line(headWidth / 2, 0, 6), ...line(0, -1.5 * headWidth, 12).map(([, dy]) => [headWidth / 2, dy])]);
  const both = await viewOf(player, 'Head');
  check('one drag with D held, right then up, turns and tilts the head', both.turn > 0 && both.tilt > 0, JSON.stringify(both));
  check('and the picture shows it', await eventually(async () => !(await picture(headClip)).equals(headShot)));
  await page.keyboard.press('Control+z');
  check('one undo takes the whole drag back', await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === beforeBoth);
  // Seen from the side, the same drag up tilts the head opposite ways at its face and at the back of its head.
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, -1); e.setBoxFacing({facing: 90}); e.select(null); }, player);
  const tiltFrom = async across => {
    const at = await toPage(await partPoint(player, 'Head', {across}));
    await dragWithD(at, line(0, -2 * headWidth));
    const tilt = await tiltOf(player, 'Head');
    await page.keyboard.press('Control+z');
    return tilt;
  };
  // Facing right, the head's bone points up the screen: its face is to the bone's right (+), its back to the left.
  const atFace = await tiltFrom(12), atBack = await tiltFrom(-12);
  check('seen from the side, a drag up at the face tilts the head up and the same drag at the back of the head tilts it down', atFace > 0 && atBack < 0, JSON.stringify({atFace, atBack}));
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, -1); e.setBoxFacing({facing: 0}); }, player);
  // Over the figure's origin, and over no figure while it is selected: the whole figure, as Q and E.
  const root = await toPage(await page.evaluate(uid => { const e = window.styk.editor; return e.geometry.objects.get(e.evaluatedFrame.objects.findIndex(o => o.unique_id === uid)).root; }, player));
  await dragWithD(root, line(headWidth, 0));
  check('over the origin a drag to the right turns the whole figure right', (await facingOf(player)) > 0 && (await facingOf(player)) <= 90);
  await page.keyboard.press('Control+z');
  // A place on the stage (not under a panel or the stage header) with no figure under it, nor anything above it for 60 px.
  const empty = await page.evaluate(() => {
    const {state} = window.styk, rect = document.getElementById('viewport').getBoundingClientRect(), view = state.view;
    const clear = (x, y) => document.elementFromPoint(x, y)?.id === 'overlay' && !state.renderer.pickArtwork({x: (x - rect.left - view.x) / view.scale, y: (y - rect.top - view.y) / view.scale}, {scale: view.scale});
    for (let y = rect.bottom - 40; y > rect.top + 100; y -= 20) for (let x = rect.left + 80; x < rect.right - 80; x += 20)
      if ([0, 30, 60].every(dy => clear(x, y - dy))) return {x, y};
    return null;
  });
  const lean = await tiltOf(player, 'Body');
  await dragWithD(empty, line(0, -headWidth));
  check('over no figure, a drag up leans the selected figure\'s body', (await tiltOf(player, 'Body')) !== lean);
  await page.keyboard.press('Control+z');
  // While D is held, nothing is drawn on the stage for it: the overlay is the same with D down as with it up; the message slot alone
  // says what a drag would turn.
  const headOnPage = await toPage(await partPoint(player, 'Head'));
  const overlayPixels = () => page.evaluate(() => { const canvas = document.getElementById('overlay'); return canvas.toDataURL(); });
  await page.mouse.move(headOnPage.x + 1, headOnPage.y);
  await page.mouse.move(headOnPage.x, headOnPage.y);
  await page.waitForTimeout(300);
  const withoutD = await overlayPixels();
  await page.keyboard.down('d');
  check('while D is held the message slot says what a drag turns, in words that fit the rule', await eventually(async () => /Head\s*· front · 0° · drag to turn it/.test(await page.locator('#toast').innerText())));
  await page.waitForTimeout(300);
  check('and nothing is drawn on the stage for it', (await overlayPixels()) === withoutD);
  await page.keyboard.up('d');

  // ---- The handles of a box figure are a person's size: an arm's end and its base as large as the head's end ----
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, -1); e.select(uid, e.figure.segments.findIndex(s => s.name === 'Right arm')); window.styk.requestRender(); }, player);
  /** How many of the overlay's pixels within `radius` page pixels of `point` are `color` (a handle as drawn). */
  const inked = (point, color, radius = 12) => page.evaluate(({point, color, radius}) => {
    const canvas = document.getElementById('overlay'), rect = canvas.getBoundingClientRect(), k = canvas.width / rect.width;
    const x0 = Math.round((point.x - rect.left - radius) * k), y0 = Math.round((point.y - rect.top - radius) * k), side = Math.round(2 * radius * k);
    const data = canvas.getContext('2d').getImageData(x0, y0, side, side).data;
    let n = 0;
    for (let i = 0; i < data.length; i += 4) if (Math.abs(data[i] - color[0]) <= 6 && Math.abs(data[i + 1] - color[1]) <= 6 && Math.abs(data[i + 2] - color[2]) <= 6 && data[i + 3] >= 250) n++;
    return n / (k * k);
  }, {point, color, radius});
  const handlePoints = await page.evaluate(uid => {
    const parts = window.styk.editor.getBoxPose({object: uid}).parts, of = name => parts.find(p => p.name === name);
    return {arm: of('Right arm').end, head: of('Head').end};
  }, player);
  await page.waitForTimeout(300);
  const [armSize, headSize] = [await inked(await toPage(handlePoints.arm), [0xff, 0x66, 0x66]), await inked(await toPage(handlePoints.head), [0xff, 0x00, 0x00])];
  const baseAt = await page.evaluate(uid => {
    const {editor} = window.styk;
    return editor.getBoxPose({object: uid}).parts.find(p => p.name === 'Right arm').base;
  }, player);
  // The base is drawn at the shoulder or a handle-width along the arm: the orange within reach of either.
  const baseSize = await inked(await toPage(baseAt), [0xff, 0x88, 0x00], 16);
  check('the right arm\'s end handle and its base handle are at least as large on screen as the head\'s end handle', headSize > 20 && armSize >= headSize * 0.9 && baseSize >= headSize * 0.9,
    JSON.stringify({armSize, baseSize, headSize}));
  await page.evaluate(() => window.styk.editor.select(null));

  // ---- The trunk has no base; a head's base keeps off the body's end ----
  // The app's player stands as the rigs stand every figure (docs/BLOCKS.md, "A model made for posing"): its origin at the hips, where
  // its body hangs.
  const hips = await page.evaluate(async () => {
    const [{gameArt}, {placeFigure}] = await Promise.all([import('/src/blocks/app-context.mjs'), import('/src/blocks/characters.mjs')]);
    const made = await (await gameArt()).playerCharacter('default'), body = made.model.parts.find(part => part.id === 'body');
    if (body.parent != null || body.pivot.some(value => value !== 0)) throw new Error('the player does not stand at its hips');
    const e = window.styk.editor, object = placeFigure(e, made, {at: {x: 1040, y: 420}, name: 'Hips'});
    e.select(object.unique_id, -1);
    return object.unique_id;
  });
  const hipsPart = name => page.evaluate(({uid, name}) => window.styk.editor.getBoxPose({object: uid}).parts.find(p => p.name === name), {uid: hips, name});
  const selectPart = async name => {
    await page.evaluate(({uid, name}) => { const e = window.styk.editor; e.select(uid, e.figure.segments.findIndex(s => s.name === name)); window.styk.requestRender(); }, {uid: hips, name});
    await page.waitForTimeout(150);
  };
  const toast = () => page.locator('#toast').innerText();
  // The body: over where it hangs (the origin) nothing offers to move the body, a drag there moves the whole figure, and neither the
  // stage menu nor Properties offer to put it back.
  await selectPart('Body');
  const trunk = await hipsPart('Body'), atOrigin = await toPage(trunk.base);
  await page.mouse.move(atOrigin.x + 2, atOrigin.y + 2); await page.mouse.move(atOrigin.x, atOrigin.y);
  await page.waitForTimeout(300);
  check('the body shows no base: nothing over the origin offers to move it', !/Body\s*· drag to move it as a whole/.test(await toast()));
  const rootOf = () => page.evaluate(uid => { const o = window.styk.editor.evaluatedFrame.objects.find(object => object.unique_id === uid); return [o.root_x, o.root_y]; }, hips);
  const rooted = await rootOf();
  await page.mouse.down();
  for (let step = 1; step <= 4; step++) { await page.mouse.move(atOrigin.x + step * 8, atOrigin.y); await page.waitForTimeout(20); }
  await page.mouse.up();
  check('a drag where the body hangs moves the whole figure, as its origin does', (await rootOf())[0] > rooted[0] && (await hipsPart('Body')).offset.every(value => value === 0));
  await page.keyboard.press('Control+z');
  await selectPart('Body');
  const bodyFace = await toPage({x: (trunk.base.x + trunk.end.x) / 2, y: (trunk.base.y + trunk.end.y) / 2});
  await page.mouse.click(bodyFace.x, bodyFace.y, {button: 'right'});
  check('the body\'s stage menu offers Reset part but not Put back in place', await eventually(async () => await page.getByRole('menuitem', {name: 'Reset part'}).isVisible())
    && !(await page.getByRole('menuitem', {name: 'Put back in place'}).count()));
  await page.keyboard.press('Escape');
  check('and its Pose has no Position', await eventually(async () => await page.locator('#inspector [data-section="box-turn-control"]').count() > 0 && !(await page.locator('#inspector input[data-property="box_offset_x"]').count())));

  /** The centre of the overlay's pixels in `color` within `radius` page pixels of `point` (the handles as drawn), or null. */
  const drawnAt = (point, color, radius) => page.evaluate(({point, color, radius}) => {
    const canvas = document.getElementById('overlay'), rect = canvas.getBoundingClientRect(), k = canvas.width / rect.width;
    const x0 = Math.round((point.x - rect.left - radius) * k), y0 = Math.round((point.y - rect.top - radius) * k), side = Math.round(2 * radius * k);
    const data = canvas.getContext('2d').getImageData(x0, y0, side, side).data;
    let x = 0, y = 0, n = 0;
    for (let i = 0; i < data.length; i += 4) {
      if (Math.abs(data[i] - color[0]) > 6 || Math.abs(data[i + 1] - color[1]) > 6 || Math.abs(data[i + 2] - color[2]) > 6 || data[i + 3] < 250) continue;
      const at = i / 4;
      x += at % side; y += Math.floor(at / side); n++;
    }
    // Zoomed out a handle is four pixels across: a few of its pixels are its colour exactly.
    return n < 2 ? null : {x: rect.left + (x0 + x / n) / k, y: rect.top + (y0 + y / n) / k};
  }, {point, color, radius});
  const ORANGE = [0xff, 0x88, 0x00], RED = [0xff, 0x00, 0x00];
  const bodyAngle = () => page.evaluate(uid => { const e = window.styk.editor, o = e.evaluatedFrame.objects.find(object => object.unique_id === uid);
    const figure = e.report.figure_types.find(f => f.figure_type_id === o.figure_type_id);
    return o.angles[figure.segments.findIndex(s => s.name === 'Body')]; }, hips);
  /** A press at `at` dragged 24 px up and to the right, then released. */
  const dragFrom = async at => {
    await page.mouse.move(at.x, at.y); await page.waitForTimeout(50);
    await page.mouse.down();
    for (let step = 1; step <= 6; step++) { await page.mouse.move(at.x + step * 4, at.y - step * 4); await page.waitForTimeout(20); }
    await page.mouse.up();
  };
  for (const zoom of ['as the stage opened', 'zoomed out']) {
    if (zoom === 'zoomed out') await page.evaluate(() => { window.styk.state.view.scale *= .45; window.styk.requestRender(); });
    await selectPart('Head');
    await page.waitForTimeout(250);
    const neck = await toPage((await hipsPart('Head')).base), hipsAt = await toPage(trunk.base), hipsToNeck = Math.hypot(neck.x - hipsAt.x, neck.y - hipsAt.y);
    // Only the handles beside the neck: the figure's origin, orange too, is at the hips.
    const near = await toPage(trunk.end), reach = Math.min(24, hipsToNeck * .6);
    const base = await drawnAt(neck, ORANGE, reach), end = await drawnAt(near, RED, reach);
    check(`${zoom}, the head's base and the body's end are drawn apart beside the neck`, base && end && Math.hypot(base.x - end.x, base.y - end.y) >= 3
      && Math.hypot(end.x - neck.x, end.y - neck.y) < 2 && Math.hypot(base.x - neck.x, base.y - neck.y) < hipsToNeck / 2);
    const angle = await bodyAngle();
    await dragFrom(base);
    const lifted = await hipsPart('Head');
    check(`${zoom}, a press where the head's base is drawn moves the head`, lifted.offset.some(value => value !== 0) && await bodyAngle() === angle);
    await page.keyboard.press('Control+z');
    await selectPart('Head');
    await dragFrom(end);
    check(`${zoom}, a press where the body's end is drawn swings the body`, await bodyAngle() !== angle && (await hipsPart('Head')).offset.every(value => value === 0));
    await page.keyboard.press('Control+z');
  }
  await page.evaluate(() => { window.styk.state.view.scale /= .45; window.styk.requestRender(); });

  // ---- A base drag costs what a joint drag costs ----
  // The owner found moving a part by its base laggy where swinging it was smooth: every pointer move refreshed the whole interface,
  // five times the cost of the edit. This step holds the two to one budget on the same part: the main thread's work for a pointer
  // move of a drag of the head's base at most twice a move of a swing of the head by its end (Chrome's own count of task time).
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Performance.enable');
  const busy = async () => (await cdp.send('Performance.getMetrics')).metrics.find(metric => metric.name === 'TaskDuration').value * 1000;
  const perMove = async at => {
    await selectPart('Head');
    await page.mouse.move(at.x, at.y); await page.waitForTimeout(150);
    await page.mouse.down();
    const started = await busy();
    for (let step = 1; step <= 40; step++) { await page.mouse.move(at.x + Math.sin(step / 6) * 30, at.y - step); await page.waitForTimeout(16); }
    const spent = await busy() - started;
    await page.mouse.up();
    await page.keyboard.press('Control+z');
    return spent / 40;
  };
  await selectPart('Head');
  const headBase = await drawnAt(await toPage((await hipsPart('Head')).base), ORANGE, 24), headEnd = await toPage((await hipsPart('Head')).end);
  await perMove(headBase); await perMove(headEnd); // the first of each pays for compiling
  const baseMove = await perMove(headBase), swingMove = await perMove(headEnd);
  console.log(`a move of the base ${baseMove.toFixed(2)} ms, of a swing ${swingMove.toFixed(2)} ms`);
  check('a step of a base drag costs at most twice a step of a swing of the same part', baseMove <= 2 * swingMove);

  // ---- A hand is a place to hold: a press on the arm's end swings the arm, and no handle is drawn at the hand ----
  // The hand is a node at the arm's end. It reads as static: while posing it has no handle of its own (the Join tool and a Library
  // drop still offer it), so a press there takes the arm.
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, -1); e.resetPose(); e.setBoxFacing({facing: 0}); window.styk.requestRender(); }, player);
  const playerPart = name => page.evaluate(({uid, name}) => window.styk.editor.getBoxPose({object: uid}).parts.find(p => p.name === name), {uid: player, name});
  const handAt = (await playerPart('Right hand')).base, armEnd = (await playerPart('Right arm')).end;
  check('the right hand is where the right arm ends', Math.hypot(handAt.x - armEnd.x, handAt.y - armEnd.y) < 1e-6);
  const handlesAtHand = () => page.evaluate(async uid => {
    const {getPivotHandles} = await import('/src/canvas-interactions.mjs'), e = window.styk.editor;
    const hand = e.figure.segments.findIndex(s => s.name === 'Right hand');
    return getPivotHandles(e.geometry, {frame: e.evaluatedFrame, selectedUid: uid, selectedJoint: e.selectedJoint}).filter(h => h.uid === uid && h.joint === hand).length;
  }, player);
  const GREY = [0x80, 0x80, 0x80];
  const armEndOnPage = await toPage(armEnd);
  check('with the player selected, no handle is listed or drawn at its hand while posing', await eventually(async () => await handlesAtHand() === 0 && !(await drawnAt(armEndOnPage, GREY, 6))));
  const armAngle = () => page.evaluate(uid => { const e = window.styk.editor, o = e.evaluatedFrame.objects.find(object => object.unique_id === uid);
    const figure = e.report.figure_types.find(f => f.figure_type_id === o.figure_type_id);
    return o.angles[figure.segments.findIndex(s => s.name === 'Right arm')]; }, player);
  const swungFrom = await armAngle(), beforeArmSwing = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize()));
  await page.mouse.move(armEndOnPage.x, armEndOnPage.y); await page.waitForTimeout(50);
  await page.mouse.down();
  for (let step = 1; step <= 6; step++) { await page.mouse.move(armEndOnPage.x + step * 5, armEndOnPage.y - step * 3); await page.waitForTimeout(20); }
  await page.mouse.up();
  check('a press on the right arm\'s end selects the Right arm, not the Right hand', await eventually(async () => (await partName()) === 'Right arm'));
  check('and the drag swings the arm, the hand going with it', await armAngle() !== swungFrom && await eventually(async () => {
    const [hand, arm] = [await playerPart('Right hand'), await playerPart('Right arm')];
    return Math.hypot(hand.base.x - arm.end.x, hand.base.y - arm.end.y) < 1e-3;
  }));
  check('with the arm selected, still no handle at the hand', await handlesAtHand() === 0);
  await page.keyboard.press('Control+z');
  check('one undo puts the arm back', await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === beforeArmSwing);

  // ---- IK on both feet: pinned where they are drawn, and they stay on their pins while the figure is dragged down by its origin ----
  // A leg is one rigid part: pinned, it swings about its hip and slides along itself, up into the body as the hips go down, so the
  // foot's handle stays exactly on its pin. A pinned foot dragged up goes up under the pointer, the leg sliding into the body.
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, -1); e.resetPose(); window.styk.requestRender(); }, player);
  const beforeIK = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize()));
  const useIK = page.locator('#node-is-ik');
  const ikOn = async name => {
    const leg = await playerPart(name), centre = {x: (leg.base.x + leg.end.x) / 2, y: (leg.base.y + leg.end.y) / 2};
    await shown(centre, name);
    const onPage = await toPage(centre);
    await page.mouse.click(onPage.x, onPage.y);
    check(`a click on the ${name.toLowerCase()} selects it`, await eventually(async () => (await partName()) === name));
    await page.locator('#properties-tab').click();
    await useIK.waitFor({timeout: 5000});
    await useIK.scrollIntoViewIfNeeded();
    await useIK.click();
    check(`Use IK pins the ${name.toLowerCase()}'s foot where it is drawn: nothing moves`, await eventually(async () => {
      const object = await page.evaluate(uid => window.styk.editor.evaluatedFrame.objects.find(o => o.unique_id === uid), player), target = object._stykIK?.[leg.segment]?.target;
      const now = await playerPart(name);
      return target && Math.hypot(target.x - leg.end.x, target.y - leg.end.y) < 1e-3 && Math.hypot(now.end.x - leg.end.x, now.end.y - leg.end.y) < 1e-3;
    }));
    return leg;
  };
  const right = await ikOn('Right leg');
  check('IK on a leg offers Reach (a quarter of the leg) in place of Stretch, and no Direction', await eventually(async () => await page.locator('#node-ik-pinned').isVisible()
    && await page.locator('#node-ik-reach').inputValue() === '25' && await page.locator('#node-ik-stretch').count() === 0 && await page.locator('[name="node-ik-bend"]').count() === 0));
  const left = await ikOn('Left leg');
  const pins = {'Right leg': right.end, 'Left leg': left.end};
  // The foot's handle as the stage draws it (the segment's joint) and as the read gives it, both on the pin.
  const footOn = (name, pin) => page.evaluate(({uid, name, pin}) => {
    const e = window.styk.editor, slot = e.evaluatedFrame.objects.findIndex(o => o.unique_id === uid);
    const part = e.getBoxPose({object: uid}).parts.find(p => p.name === name), joint = e.geometry.objects.get(slot)?.joints?.get(part.segment);
    return Math.hypot(part.end.x - pin.x, part.end.y - pin.y) < 1e-3 && joint && Math.hypot(joint.x - pin.x, joint.y - pin.y) < 1e-3;
  }, {uid: player, name, pin});
  const legLength = Math.hypot(right.end.x - right.base.x, right.end.y - right.base.y);
  const rootAt = await page.evaluate(uid => { const o = window.styk.editor.evaluatedFrame.objects.find(object => object.unique_id === uid); return {x: o.root_x, y: o.root_y}; }, player);
  await page.evaluate(uid => { window.styk.editor.select(uid, -1); window.styk.requestRender(); }, player);
  await page.waitForTimeout(150);
  const from = await toPage(rootAt), to = await toPage({x: rootAt.x, y: rootAt.y + legLength / 2});
  await page.mouse.move(from.x, from.y); await page.waitForTimeout(50);
  await page.mouse.down();
  for (let step = 1; step <= 8; step++) { await page.mouse.move(from.x + (to.x - from.x) * step / 8, from.y + (to.y - from.y) * step / 8); await page.waitForTimeout(20); }
  await page.mouse.up();
  const dragged = await page.evaluate(uid => { const o = window.styk.editor.evaluatedFrame.objects.find(object => object.unique_id === uid); return {x: o.root_x, y: o.root_y}; }, player);
  check('the figure is dragged down by its origin, half a leg', Math.hypot(dragged.x - rootAt.x, dragged.y - rootAt.y - legLength / 2) < 1);
  check("both feet's handles are where they were, the legs slid up into the body", await eventually(async () => await footOn('Right leg', pins['Right leg']) && await footOn('Left leg', pins['Left leg'])
    && Math.hypot((await playerPart('Right leg')).base.x - right.base.x, (await playerPart('Right leg')).base.y - right.base.y) < 1));
  // The right foot's handle dragged straight up by a third of a leg: the foot goes up under the pointer.
  await page.evaluate(({uid, segment}) => { const e = window.styk.editor; e.select(uid, e.figure.segments.findIndex(s => s.segment_id === segment)); window.styk.requestRender(); }, {uid: player, segment: right.segment});
  await page.waitForTimeout(150);
  const foot = await toPage(pins['Right leg']), raised = await toPage({x: pins['Right leg'].x, y: pins['Right leg'].y - legLength / 3});
  await page.mouse.move(foot.x, foot.y); await page.waitForTimeout(50);
  await page.mouse.down();
  for (let step = 1; step <= 8; step++) { await page.mouse.move(foot.x, foot.y + (raised.y - foot.y) * step / 8); await page.waitForTimeout(20); }
  await page.mouse.up();
  const pointer = await page.evaluate(({x, y}) => {
    const view = window.styk.state.view, rect = document.getElementById('viewport').getBoundingClientRect();
    return {x: (x - rect.left - view.x) / view.scale, y: (y - rect.top - view.y) / view.scale};
  }, raised);
  check('a pinned foot dragged up is under the pointer, on its moved pin', await eventually(async () => {
    const object = await page.evaluate(uid => window.styk.editor.evaluatedFrame.objects.find(o => o.unique_id === uid), player), target = object._stykIK?.[right.segment]?.target;
    return target && Math.hypot(target.x - pointer.x, target.y - pointer.y) < 1.5 && await footOn('Right leg', target) && await footOn('Left leg', pins['Left leg']);
  }));
  for (let undo = 0; undo < 4; undo++) await page.keyboard.press('Control+z');
  check("four undos take back the foot's drag, the origin's and both pins", await eventually(async () => await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === beforeIK));

  // ---- A four-legged animal through the reader: one trunk that carries the rest, and handles only on its boxes ----
  // Made up here and laid out as the game keeps such shapes: a root without boxes that everything hangs beside, a body turning about a
  // point on the ground, the head and four legs beside the body. The rig makes the body the trunk at the origin and hangs the head
  // and the legs from it, and the animal starts seen from its side.
  const animalTexture = Buffer.from(rgbaPNG(64, 32, (x, y) => [60 + x * 3, 90 + y * 4, 140, 255])).toString('base64');
  const animal = await page.evaluate(async texture => {
    const [{collectGeometries, convertGeometry}, {placeFigure}] = await Promise.all([import('/src/game-art/shapes.mjs'), import('/src/blocks/characters.mjs')]);
    const leg = (name, x, z) => ({name, parent: 'root', pivot: [x, 6, z], cubes: [{origin: [x - 1.5, 0, z - 1.5], size: [3, 6, 3], uv: [0, 16]}]});
    const file = {format_version: '1.12.0', 'minecraft:geometry': [{description: {identifier: 'geometry.test_animal', texture_width: 64, texture_height: 32}, bones: [
      {name: 'root', pivot: [0, 0, 0]},
      {name: 'body', parent: 'root', pivot: [0, 0, 0], cubes: [{origin: [-4, 6, -7], size: [8, 6, 14], uv: [20, 0]}]},
      {name: 'head', parent: 'root', pivot: [0, 12, -7], cubes: [{origin: [-3, 9, -12], size: [6, 6, 5], uv: [0, 0]}]},
      leg('leg0', -2.5, 5), leg('leg1', 2.5, 5), leg('leg2', -2.5, -5), leg('leg3', 2.5, -5)]}]};
    const {model} = convertGeometry(collectGeometries([file]).geometries, 'geometry.test_animal');
    const bytes = Uint8Array.from(atob(texture), c => c.charCodeAt(0)), e = window.styk.editor;
    const object = placeFigure(e, {model, picture: {bytes}, name: 'Test animal'}, {at: {x: 300, y: 380}});
    e.select(object.unique_id, -1); window.styk.requestRender();
    return {uid: object.unique_id, facing: model.facing, roots: model.parts.filter(part => !part.parent).map(part => part.id)};
  }, animalTexture);
  const animalPose = () => page.evaluate(uid => window.styk.editor.getBoxPose({object: uid}), animal.uid);
  let critter = await animalPose();
  const byName = (pose, name) => pose.parts.find(part => part.name === name), trunkOf = pose => byName(pose, 'Body');
  check('the made-up animal is one trunk with everything hanging from it, first seen from its side',
    JSON.stringify(animal.roots) === '["body"]' && animal.facing === 90 && critter.facing === 90
    && critter.parts.filter(part => part.name !== 'Body').every(part => part.parent === trunkOf(critter).segment), JSON.stringify({animal, parts: critter.parts.map(p => [p.name, p.parent])}));
  // Every handle lies on a box: where the figure's picture is, never in the air beside it (as the game's root turned about the ground).
  await page.waitForFunction(uid => window.styk.state.renderer.pickArtwork?.(window.styk.editor.getBoxPose({object: uid}).parts[0].end, {scale: window.styk.state.view.scale})?.uid === uid, animal.uid, {timeout: 5000});
  const onPicture = await page.evaluate(uid => {
    const {editor, state} = window.styk, pose = editor.getBoxPose({object: uid});
    return pose.parts.flatMap(part => [['base', part.base], ['end', part.end]].map(([kind, point]) => ({name: `${part.name} ${kind}`, hit: state.renderer.pickArtwork?.(point, {scale: state.view.scale})?.uid === uid})));
  }, animal.uid);
  check('every base and end of the animal lies on its picture', onPicture.length === 12 && onPicture.every(entry => entry.hit), JSON.stringify(onPicture.filter(entry => !entry.hit)));
  // The body's end, dragged, swings the body about the origin, and the head and all four legs go with it.
  const swingFrom = await toPage(trunkOf(critter).end), beforeSwing = critter;
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, e.figure.segments.findIndex(s => s.name === 'Body')); window.styk.requestRender(); }, animal.uid);
  await page.waitForTimeout(150);
  await page.mouse.move(swingFrom.x, swingFrom.y); await page.waitForTimeout(50);
  await page.mouse.down();
  for (let step = 1; step <= 6; step++) { await page.mouse.move(swingFrom.x - step * 2, swingFrom.y - step * 6); await page.waitForTimeout(20); }
  await page.mouse.up();
  critter = await animalPose();
  const hub = trunkOf(critter).base, gap = (name, pose) => Math.hypot(byName(pose, name).base.x - trunkOf(pose).base.x, byName(pose, name).base.y - trunkOf(pose).base.y);
  const carried = ['Head', 'Back right leg', 'Back left leg', 'Front right leg', 'Front left leg'].map(name => ({name,
    moved: Math.hypot(byName(critter, name).base.x - byName(beforeSwing, name).base.x, byName(critter, name).base.y - byName(beforeSwing, name).base.y),
    kept: Math.abs(gap(name, critter) - gap(name, beforeSwing)), offset: byName(critter, name).offset}));
  check('a drag of the body\'s end swings the body about the origin and carries the head and all four legs',
    Math.hypot(hub.x - trunkOf(beforeSwing).base.x, hub.y - trunkOf(beforeSwing).base.y) < 1e-6
    && carried.every(part => part.moved > 1 && part.kept < 0.01 && part.offset.every(value => value === 0)), JSON.stringify(carried));
  await page.keyboard.press('Control+z');
  // Seen from its side from the first moment, each of its parts says so in Properties: its head's dial and words read "Facing right",
  // and the front chosen on that dial turns the head to show its front.
  const seenParts = await page.evaluate(async uid => {
    const {seenView} = await import('/src/blocks/box-turn.mjs'), pose = window.styk.editor.getBoxPose({object: uid});
    return pose.parts.map(part => ({name: part.name, shown: seenView(pose, part.segment).turnDegrees, engine: part.seen.upright ? part.seen.turnDegrees : 90}));
  }, animal.uid);
  check('every part of the animal reads as seen from its right, as the engine sees it', seenParts.every(part => part.shown === 90 && part.engine === 90), JSON.stringify(seenParts));
  await page.evaluate(uid => { const e = window.styk.editor; e.select(uid, e.figure.segments.findIndex(s => s.name === 'Head')); }, animal.uid);
  check("its head's dial and the Pose words say it is seen from its right", await eventually(async () =>
    await dial.getAttribute('aria-valuetext') === 'Facing right, 90°' && await poseWords() === 'Facing right'));
  // Properties keeps its scroll from the steps before: the dial is brought to the middle of the panel, clear of its header.
  await dial.evaluate(element => element.scrollIntoView({block: 'center'}));
  const animalDial = await dial.boundingBox(), beforeAnimalFront = await page.evaluate(() => JSON.stringify(window.styk.editor.serialize()));
  await page.mouse.click(animalDial.x + animalDial.width / 2, animalDial.y + animalDial.height - 6);
  check("the front chosen on it, the animal's head is seen from the front", await eventually(async () =>
    byName(await animalPose(), 'Head').seen.turnDegrees === 0 && await poseWords() === 'Front'));
  await page.keyboard.press('Control+z');
  check('and one undo turns it back', await eventually(async () => await page.evaluate(() => JSON.stringify(window.styk.editor.serialize())) === beforeAnimalFront));

  // ---- A skin dropped on the stage ----
  const count = (await figures()).length;
  const drop = async () => {
    const transfer = await page.evaluateHandle(bytes => {
      const data = new DataTransfer();
      data.items.add(new File([Uint8Array.from(atob(bytes), c => c.charCodeAt(0))], 'Dropped skin.png', {type: 'image/png'}));
      return data;
    }, skin.toString('base64'));
    for (const type of ['dragenter', 'dragover', 'drop']) await page.locator('#viewport').dispatchEvent(type, {dataTransfer: transfer});
  };
  await drop();
  await dialog.waitFor();
  check('a skin dropped on the stage is offered as a character, with Add as picture beside it', await eventually(async () => await dialog.getByText('Dropped skin', {exact: true}).isVisible() && await dialog.getByRole('button', {name: 'Add as picture'}).isVisible()));
  await dialog.getByRole('button', {name: 'Add as picture'}).click();
  await page.waitForFunction(count => window.styk.editor.evaluatedFrame.objects.length === count + 1, count, {timeout: 10000});
  check('Add as picture brings it in as an ordinary picture', await page.evaluate(() => {
    const e = window.styk.editor, object = e.evaluatedFrame.objects.at(-1);
    return !e.report.figure_types.find(f => f.figure_type_id === object.figure_type_id)?._styk?.box;
  }));

  // A Library drop and a request for a new block layer can both wait for a pack to load.
  // A tab switch reuses the same Editor; the result must not land in whichever project replaced this one.
  const afterSwitch = await page.evaluate(async () => {
    const {gameArt} = await import('/src/blocks/app-context.mjs');
    const {activateCard} = await import('/src/blocks/card-kinds.mjs');
    const {newBlockLayer} = await import('/src/blocks/block-layers.mjs');
    const original = await gameArt(), editor = window.styk.editor;
    const pending = Promise.withResolvers(), reading = Promise.withResolvers(), palette = Promise.withResolvers();
    const made = await original.playerCharacter('default');
    try {
      gameArt({use: {catalogue: async () => new Map(), character: async () => { reading.resolve(); await pending.promise; return made; }}});
      const add = activateCard({kind: 'mob', key: 'test:late', name: 'Late'});
      const layer = newBlockLayer({editor, app: {drawing: {active: true, blocks: {ensureSet: () => palette.promise}}}});
      await reading.promise;
      editor.newDocument();
      const before = editor.revision;
      pending.resolve();
      await add;
      palette.resolve();
      await layer;
      return {untouched: before === editor.revision, blocks: editor.layers.filter(l => l.blocks).length,
        mobs: editor.report.figure_types.filter(f => f._styk?.box).length};
    } finally { gameArt({use: original}); }
  });
  check('a delayed Library card and layer creation never edit a different project', afterSwitch.untouched && !afterSwitch.blocks && !afterSwitch.mobs, JSON.stringify(afterSwitch));

  assert.deepEqual(errors, [], 'no page errors');
  console.log(`blocks characters: ${checks.length} checks`);
} finally {
  await browser?.close();
  await backend?.stop();
}
