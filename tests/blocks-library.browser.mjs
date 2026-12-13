/**
 * The Library's Blocks source, Connect game art and Settings › Blocks in the browser build (docs/BLOCKS.md, "In the
 * Library"): the empty state, the dialog (the tick it needs, a failure with its way forward, a made-up game's file
 * connected), the cards (one listbox, the arrow keys, Show, Search, what a registered kind adds), a list of 2,000
 * entries that keeps only the rows in sight, and in Settings a pack added, reordered with the keys and by dragging,
 * the turn step, and a pack removed after its confirmation. Then a made-up game with its own player skins and a made-up
 * mob: the mob's card and Your skin… show the figure itself (read from the card's pixels), cards far down a long list get
 * theirs once scrolled to, and the skin dialog offers the made-up game's default skin. The archives are made by the tests
 * (tests/support/game-art-fixture.mjs): nothing of the game is used.
 *
 *   npm run test:blocks-library            (starts its own server)
 *   npm run test:browser -- blocks-library
 */
import {chromium} from './support/playwright.mjs';
import path from 'node:path';
import assert from 'node:assert/strict';
import backendService from '../desktop/web-host.cjs';
import {MOB_COLORS, SKIN_COLORS, javaGame, javaPack, mobShapes} from './support/game-art-fixture.mjs';
import {buildZip} from './support/zip-fixture.mjs';

const root = path.resolve(import.meta.dirname, '..');
const backend = process.env.STYK_URL ? null : await backendService.startDesktopHost({appRoot: root});
const origin = process.env.STYK_URL ?? backend.origin;
let browser;
const checks = [];
const check = (name, value, seen = '') => { assert.ok(value, `${name} ${seen}`); checks.push(name); console.log('PASS', name); };
try {
  browser = await chromium.launch({channel: 'chrome', headless: true});
  const page = await browser.newPage({viewport: {width: 1440, height: 900}});
  // The browser build fetches the mob shapes from the samples' repository when a game is connected: this test's game is its own
  // made-up one, so nothing of the real game is fetched and the packs it counts are only the ones it connects.
  await page.route(/^https:\/\/(api\.github\.com|raw\.githubusercontent\.com)\//, route => route.abort());
  const errors = []; page.on('pageerror', error => errors.push(error.stack));
  await page.goto(origin);
  await page.waitForFunction(() => window.styk?.ready);
  await page.keyboard.press('Escape');
  await page.locator('#library-tab').click();
  const library = page.locator('#user-library');
  /** Until the Blocks source has read the store as it is now: no read under way and no change reported since the last (a card on show
   * is not that: the source shows a read while the store reports the change that makes the next one). */
  const settled = () => page.waitForFunction(() => { const blocks = styk.library.blocks; return Boolean(blocks.status) && !blocks.loading && !blocks.stale; });

  // ---- Nothing connected ----
  await page.getByRole('button', {name: 'Blocks', exact: true}).click();
  await page.getByText('Characters, mobs, items and blocks from the game you own.').waitFor();
  check('nothing connected: one calm card says what Blocks is, with Connect game art… and the not-official line',
    await page.getByRole('button', {name: 'Connect game art…'}).isVisible() && await library.locator('.blocks-state').getByText('Not an official Minecraft product.', {exact: false}).isVisible() && await library.locator('.blocks-notice').isHidden());
  check('nothing connected: no search and no count',
    !(await page.getByLabel('Search library').isVisible()) && !(await page.locator('.library-count').isVisible()));

  // The characters register their kind when the app starts (src/blocks/characters.mjs), so the card offers Use your skin…
  // from the start, and it opens their skin dialog.
  await page.getByRole('button', {name: 'Use your skin…'}).click();
  const skinDialog = page.locator('#blocks-skin');
  await skinDialog.waitFor();
  check('Use your skin… is offered from the start and opens the skin dialog', await skinDialog.isVisible());
  check("with no game connected the dialog wears the app's plain skin and says in one line that connecting the game brings its skins",
    await skinDialog.getByText("The app's plain skin").isVisible() && await skinDialog.getByText('Connect the game to use its own skins.').isVisible()
    && await skinDialog.getByRole('button', {name: 'Connect game art…'}).isVisible() && await skinDialog.locator('[data-skin-game]').count() === 0);
  await skinDialog.getByRole('button', {name: 'Cancel', exact: true}).click();
  await skinDialog.waitFor({state: 'detached'});
  // It asks whoever registered the kind, and leaves with the registration (the app's is put back after).
  await page.evaluate(async () => {
    const {registerCardKind, cardKind} = await import('/src/blocks/card-kinds.mjs');
    const app = cardKind('character');
    window.__skin = [];
    const unregister = registerCardKind('character', {activate: entry => window.__skin.push(entry.id)});
    window.__unregisterSkin = () => { unregister(); window.__restoreSkin = () => registerCardKind('character', app); };
  });
  await page.getByRole('button', {name: 'Use your skin…'}).click();
  check("Use your skin… asks the kind's registration for the skin", JSON.stringify(await page.evaluate(() => window.__skin)) === '["skin"]');
  await page.evaluate(() => window.__unregisterSkin());
  check('and leaves with their registration', await page.getByRole('button', {name: 'Use your skin…'}).count() === 0);
  await page.evaluate(() => window.__restoreSkin());

  // ---- Connect game art ----
  await page.getByRole('button', {name: 'Connect game art…'}).click();
  const dialog = page.locator('#blocks-connect');
  await dialog.waitFor();
  const connect = dialog.locator('#blocks-connect-go');
  check('the dialog explains what travels with a project before connecting', await dialog.getByText('Projects include the pictures you use.', {exact: false}).isVisible());
  check('the dialog offers the three sources, the browser\'s first as the game\'s own file', await dialog.getByRole('radio').count() === 3
    && await dialog.getByText('Choose the version\'s .jar file in the launcher\'s versions folder.').isVisible());
  check('Connect waits for the tick', await connect.isDisabled());
  await dialog.getByText('The game on this computer').click();
  await dialog.getByLabel('I own Minecraft and want StykAnimate to use its art on this computer.').check();
  check('the tick enables Connect, beside the not-official line', await connect.isEnabled() && await dialog.getByText('Not approved by or associated with Mojang or Microsoft.', {exact: false}).isVisible());
  let chooser = page.waitForEvent('filechooser');
  await connect.click();
  await (await chooser).setFiles({name: 'notes.jar', mimeType: 'application/java-archive', buffer: Buffer.from(buildZip([{name: 'readme.txt', data: 'not a game'}]))});
  await dialog.locator('.ui-dialog-error:not([hidden])').waitFor();
  check('a file that is not the game says why, and Connect becomes the way forward',
    /not a copy of the game/.test(await dialog.locator('.ui-dialog-error').textContent()) && (await connect.textContent()).trim() === 'Choose another file…');
  chooser = page.waitForEvent('filechooser');
  await connect.click();
  await (await chooser).setFiles({name: 'test-1.jar', mimeType: 'application/java-archive', buffer: Buffer.from(javaGame())});
  // The dialog closes when the connection ends: on a machine busy with other work that took longer than Playwright's 30 s.
  await dialog.waitFor({state: 'detached', timeout: 120000});
  await page.locator('.blocks-card').first().waitFor();
  await settled();
  check('connected: the dialog closes and the message slot says so', await page.locator('#toast').getByText('test-1 is connected').waitFor({timeout: 5000}).then(() => true, () => false));

  // A change another tab reports while the source reads the store (as a worker that writes a pack reports it before the connection
  // ends) is read too: the source does not stay on the read that began before it.
  const reads = await page.evaluate(async () => {
    const blocks = styk.library.blocks, before = blocks.timings.load;
    const reading = blocks.load({force: true});
    new BroadcastChannel('stykanimate-game-art').postMessage({type: 'changed'});
    await reading;
    return {before, during: Boolean(blocks.loading) || blocks.stale};
  });
  await settled();
  check('a change reported while the Blocks source reads the store is read too, not left stale', await page.evaluate(() => !styk.library.blocks.stale), JSON.stringify(reads));

  // ---- Browsing ----
  const expected = await page.evaluate(async () => {
    const [{gameArt}, {characterCards}] = await Promise.all([import('/src/blocks/app-context.mjs'), import('/src/blocks/library-list.mjs')]);
    const service = await gameArt(), view = await service.catalogue();
    // The characters' own cards (Your skin…, a player by name) lead the list: the app registers their kind at launch.
    const cards = characterCards({registered: true, can: (await service.status()).can ?? {}}).length;
    return {cards, listed: view.entries.filter(entry => entry.kind !== 'effect').length + cards, items: view.entries.filter(entry => entry.kind === 'item').length,
      amber: view.entries.filter(entry => /amber/.test(entry.key)).length, packs: view.packs.length};
  });
  const count = () => page.locator('.library-count').textContent();
  // The cards drawn now: only the rows in sight (and a margin) exist, the rest of the pool waits out of sight.
  const drawn = () => page.evaluate(() => [...document.querySelectorAll('.blocks-card')].filter(card => card.style.display !== 'none').map(card => card.dataset.blocksKey));
  check('the not-official line ends the list', await library.locator('.blocks-view > .blocks-notice').isVisible());
  const listed = {count: await count(), drawn: (await drawn()).length, origin: await library.locator('.blocks-origin').textContent(), expected};
  check('every block, item and interface picture is listed, with the count and the pack in use',
    listed.count === `${expected.listed} items` && listed.drawn > 0 && listed.origin === 'test-1', JSON.stringify(listed));
  check('the cards are one listbox with one tab stop', await page.locator('.blocks-grid[role="listbox"][tabindex="0"]').count() === 1
    && await page.locator('.blocks-card[tabindex="0"]').count() === 0);
  check('each card draws its picture from its pack\'s atlas, never smoothed', await page.evaluate(() => {
    const picture = document.querySelector('.blocks-card:not([data-blocks-key^="character/"]) .blocks-picture');
    return /^url\("?blob:/.test(picture.style.backgroundImage) && getComputedStyle(picture).imageRendering === 'pixelated';
  }));
  const options = await page.getByLabel('Show', {exact: true}).locator('option').allTextContents();
  check('Show offers All and the kinds that exist', JSON.stringify(options) === JSON.stringify(['All', 'Characters', 'Items', 'Blocks', 'Interface']));
  await page.getByLabel('Show', {exact: true}).selectOption('item');
  check('Show: Items keeps the items', await count() === `${expected.items} items` && (await drawn()).length === expected.items && (await drawn()).every(key => key.startsWith('item/')));
  await page.getByLabel('Show', {exact: true}).selectOption('all');
  await page.getByLabel('Search library').fill('amber');
  check('Search keeps what holds its words', await count() === `${expected.amber === 1 ? '1 item' : `${expected.amber} items`}` && (await drawn()).every(key => /amber/.test(key)));
  await page.getByLabel('Search library').fill('zzzz');
  check('a search without matches says so, with Clear search', await page.getByText('No matches').isVisible());
  await page.getByRole('button', {name: 'Clear search', exact: true}).click();
  check('Clear search shows everything again', await count() === `${expected.listed} items`);

  // The app registers every kind (the characters character, mob, item and ui; the palette block): for the quiet check none is
  // registered, and the app's own registrations come back after the next one.
  await page.evaluate(async () => {
    const {registerCardKind, cardKind} = await import('/src/blocks/card-kinds.mjs');
    window.__appKinds = Object.fromEntries(['character', 'mob', 'item', 'block', 'ui'].map(kind => [kind, cardKind(kind)]));
    for (const kind of Object.keys(window.__appKinds)) registerCardKind(kind, {})();
  });
  const first = page.locator('.blocks-card:visible').first();
  await first.scrollIntoViewIfNeeded();
  await first.click();
  const selected = () => page.evaluate(() => styk.library.blocks.selected);
  const before = await selected();
  await page.keyboard.press('ArrowRight');
  const active = await page.locator('.blocks-grid').getAttribute('aria-activedescendant');
  check('a click selects a card, and the arrow keys move the selection the listbox names', before && await selected() !== before
    && await page.locator(`#${active}`).getAttribute('data-blocks-key') === await selected() && await page.locator(`#${active}`).getAttribute('aria-selected') === 'true');
  await page.keyboard.press('Enter');
  check('a kind nobody registered is quiet: no ⋯, and Enter does nothing', await page.locator('.blocks-card.selected .library-more').isHidden() && errors.length === 0);

  // What a kind registers is what its cards do.
  await page.evaluate(async () => {
    const {registerCardKind} = await import('/src/blocks/card-kinds.mjs');
    window.__blocksCalls = [];
    window.__unregister = registerCardKind('item', {activate: entry => window.__blocksCalls.push(['activate', entry.key]),
      menu: entry => [{label: 'Hold it', run: () => window.__blocksCalls.push(['menu', entry.key])}]});
    styk.library.render();
  });
  await page.getByLabel('Show', {exact: true}).selectOption('item');
  const item = page.locator('.blocks-card:visible').first();
  await item.dblclick();
  await item.locator('.library-more').click();
  await page.getByRole('menuitem', {name: 'Hold it'}).click();
  const calls = await page.evaluate(() => { window.__unregister(); return window.__blocksCalls; });
  check('a registered kind activates on a double-click and fills the card\'s menu', calls.length === 2 && calls[0][0] === 'activate' && calls[1][0] === 'menu' && calls[0][1] === calls[1][1]);
  await page.getByLabel('Show', {exact: true}).selectOption('all');
  await page.evaluate(async () => {
    const {registerCardKind} = await import('/src/blocks/card-kinds.mjs');
    for (const [kind, handler] of Object.entries(window.__appKinds)) if (handler.registered) registerCardKind(kind, handler);
  });

  // ---- 2,000 entries: only the rows in sight exist ----
  const large = await page.evaluate(async () => {
    const blocks = styk.library.blocks, real = blocks.catalogue;
    const entries = Array.from({length: 2000}, (_, i) => ({key: `block/made_${i}`, kind: 'block', id: `made_${i}`, name: `Made ${String(i).padStart(4, '0')}`, category: ['Building', 'Natural', 'Stone'][i % 3], pack: real.packs[0].id, atlas: i % 4}));
    blocks.catalogue = {...real, entries}; blocks.rebuild();
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const content = document.querySelector('#user-library .library-content'), cards = () => document.querySelectorAll('.blocks-card').length;
    const atTop = cards();
    content.scrollTop = content.scrollHeight;
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const keys = [...document.querySelectorAll('.blocks-card')].filter(card => card.style.display !== 'none').map(card => card.dataset.blocksKey);
    const ids = [...document.querySelectorAll('.blocks-card[id]')].map(card => card.id);
    const result = {atTop, atEnd: cards(), last: keys.includes('block/made_1999'), unique: new Set(ids).size === ids.length && ids.length === keys.length, count: document.querySelector('.library-count').textContent};
    blocks.catalogue = real; blocks.rebuild(); content.scrollTop = 0;
    return result;
  });
  check('2,000 entries keep a few dozen cards, and the last is reached by scrolling', large.count === `${(2000 + expected.cards).toLocaleString('en')} items` && large.atTop < 80 && large.atEnd < 80 && large.last);
  check('only the cards on show carry an id, each its own', large.unique);

  // ---- Settings › Blocks ----
  await page.getByRole('button', {name: 'Library options', exact: true}).click();
  await page.getByRole('menuitem', {name: 'Game art…'}).click();
  const settings = page.locator('.styk-settings');
  await settings.locator('.blocks-pack').first().waitFor();
  check('Game art… opens Settings › Blocks with the pack, its source and size, and the storage used',
    await settings.locator('#styk-settings-tab-blocks').getAttribute('aria-selected') === 'true' && await settings.locator('.blocks-pack').count() === 1
    && /Game · from a file · [\d.]+ MB/.test(await settings.locator('.blocks-pack').textContent()) && /MB of 512 MB used/.test(await settings.locator('.blocks-storage').textContent()));
  await settings.getByRole('button', {name: 'Add pack…', exact: true}).click();
  await dialog.waitFor();
  check('Add pack… opens the dialog on a resource pack', await dialog.locator('input[value="file"]').isChecked());
  await dialog.getByLabel('I own Minecraft and want StykAnimate to use its art on this computer.').check();
  chooser = page.waitForEvent('filechooser');
  await connect.click();
  await (await chooser).setFiles({name: 'Bright Pack.zip', mimeType: 'application/zip', buffer: Buffer.from(javaPack())});
  await dialog.waitFor({state: 'detached'});
  await settings.locator('.blocks-pack').nth(1).waitFor();
  const order = () => settings.locator('.blocks-pack .styk-settings-label').allTextContents();
  check('the new pack goes to the top of the order, each row with its handle', JSON.stringify(await order()) === JSON.stringify(['Bright Pack', 'test-1'])
    && await settings.locator('.blocks-pack-grip').count() === 2);
  await settings.getByRole('button', {name: 'Move Bright Pack', exact: true}).focus();
  await page.keyboard.press('ArrowDown');
  await page.waitForFunction(() => document.querySelector('.styk-settings .blocks-pack .styk-settings-label')?.textContent === 'test-1');
  check('Down on a handle moves its pack a place and keeps the handle focused', JSON.stringify(await order()) === JSON.stringify(['test-1', 'Bright Pack'])
    && await page.evaluate(() => document.activeElement?.getAttribute('aria-label')) === 'Move Bright Pack');
  const servicesOrder = async () => page.evaluate(async () => { const {gameArt} = await import('/src/blocks/app-context.mjs'); return (await (await gameArt()).status()).packs.map(pack => pack.label); });
  check('the order is the store\'s', JSON.stringify(await servicesOrder()) === JSON.stringify(['test-1', 'Bright Pack']));
  const grip = settings.getByRole('button', {name: 'Move Bright Pack', exact: true}), target = settings.locator('.blocks-pack').first();
  const from = await grip.boundingBox(), to = await target.boundingBox();
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(from.x + from.width / 2, to.y + 6, {steps: 8});
  await page.mouse.up();
  await page.waitForFunction(() => document.querySelector('.styk-settings .blocks-pack .styk-settings-label')?.textContent === 'Bright Pack');
  check('dragging a handle reorders the packs', JSON.stringify(await servicesOrder()) === JSON.stringify(['Bright Pack', 'test-1']));
  await settings.locator('[data-setting="blocksTurnSteps"]').selectOption('16');
  check('the turn step is an editor setting', await page.evaluate(() => styk.settingsUI.value.blocksTurnSteps) === 16);
  await settings.getByRole('button', {name: 'Remove Bright Pack', exact: true}).click();
  const confirmation = page.getByRole('dialog', {name: 'Remove Bright Pack?'});
  await confirmation.waitFor();
  await confirmation.getByRole('button', {name: 'Remove', exact: true}).click();
  await page.waitForFunction(() => document.querySelectorAll('.styk-settings .blocks-pack').length === 1);
  check('Remove asks first, then the pack goes', JSON.stringify(await servicesOrder()) === JSON.stringify(['test-1']) && await settings.locator('.blocks-pack-grip').count() === 0);
  check('the browser says once that it may clear what it keeps', await settings.getByText('This browser may clear what it keeps.', {exact: false}).isVisible());
  await settings.locator('.styk-settings-close').click();

  // ---- Reloaded with the art connected: it is still there, and the loading cards leave once it is shown ----
  await page.reload();
  await page.waitForFunction(() => window.styk?.ready);
  await page.keyboard.press('Escape');
  await page.locator('#library-tab').click();
  await page.getByRole('button', {name: 'Blocks', exact: true}).click();
  await page.locator('.blocks-card:visible').first().waitFor();
  await settled();
  check('after a reload the art is still connected, and no loading card is left among the cards',
    await count() === `${expected.listed} items` && await page.locator('.blocks-rows .is-skeleton').count() === 0);

  // ---- Mobs and players drawn as themselves ----
  // A made-up game with its own skins and a made-up mob, through a service on a store in memory (as the characters' test does).
  await page.evaluate(async ([game, shapes]) => {
    const bytes = text => Uint8Array.from(atob(text), c => c.charCodeAt(0));
    const [{createGameArtService}, {webPlatform}, {MemoryBackend, WebGameArtStore}, {gameArt}, {sha256Hex}] = await Promise.all([
      import('/src/game-art/service.mjs'), import('/src/game-art/platforms.mjs'), import('/src/game-art/web-store.mjs'), import('/src/blocks/app-context.mjs'), import('/src/game-art/sha256.mjs')]);
    const archives = {client: bytes(game), shapes: bytes(shapes)};
    const download = async request => {
      const archive = archives[request.what === 'shapes' ? 'shapes' : 'client'];
      return {bytes: archive.slice().buffer, size: archive.length, sha256: await sha256Hex(archive), version: request.what === 'shapes' ? 'v-test' : 'test-2', type: 'release'};
    };
    const service = createGameArtService({platform: webPlatform({store: new WebGameArtStore({backend: new MemoryBackend(), channel: null, storage: null}), download})});
    await service.connect({type: 'download', what: 'client'}, {mobs: false});
    await service.connect({type: 'download', what: 'shapes'});
    gameArt({use: service});
    const blocks = styk.library.blocks;
    blocks.service = null; blocks.stale = true;
    await blocks.load({force: true});
  }, [Buffer.from(javaGame({skins: true})).toString('base64'), Buffer.from(mobShapes()).toString('base64')]);
  await settled();
  /** The colours the canvas of the card for `key` shows (its figure), once drawn: "r,g,b" of each opaque pixel colour. */
  const colours = key => page.waitForFunction(key => {
    const card = [...document.querySelectorAll('.blocks-card')].find(other => other.dataset.blocksKey === key && other.style.display !== 'none');
    const canvas = card?.querySelector('.blocks-figure');
    if (!canvas || canvas.style.display === 'none' || canvas.width < 8) return null;
    const {data} = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height), seen = new Set();
    for (let at = 0; at < data.length; at += 4) if (data[at + 3] === 255) seen.add(`${data[at]},${data[at + 1]},${data[at + 2]}`);
    return seen.size ? [...seen] : null;
  }, key, {timeout: 20000}).then(handle => handle.jsonValue());
  const holds = (seen, colour) => seen.some(found => found.split(',').map(Number).every((value, i) => Math.abs(value - colour[i]) <= 2));
  const mob = await page.evaluate(() => styk.library.blocks.entries.find(entry => entry.kind === 'mob').key);
  check("a mob's card shows the mob itself: its picture has the mob's colours", holds(await colours(mob), MOB_COLORS.grey));
  check("Your skin… shows the player a new character is: the made-up game's default skin", holds(await colours('character/skin'), SKIN_COLORS.steve));

  // A long list of mobs: the cards far down get their pictures once scrolled to, and nothing is started while the list moves.
  const far = await page.evaluate(async () => {
    const blocks = styk.library.blocks, real = blocks.catalogue, beast = real.shapes[0];
    const shapes = Array.from({length: 240}, (_, i) => ({id: `beast_${String(i).padStart(3, '0')}`, pack: beast.pack}));
    blocks.catalogue = {...real, shapes, get: key => key.startsWith('mob/beast_') ? {...real.get(`mob/${beast.id}`), key} : real.get(key)};
    blocks.rebuild(); styk.library.setFilter('mob');
    const content = document.querySelector('#user-library .library-content'), before = blocks.figures.counts.drawn;
    for (let step = 0; step < 80 && content.scrollTop + content.clientHeight < content.scrollHeight - 1; step++) {
      content.scrollTop += 240;
      await new Promise(resolve => requestAnimationFrame(resolve));
    }
    const whileMoving = blocks.figures.counts.drawn - before;
    window.__restore = () => { blocks.catalogue = real; styk.library.setFilter('all'); blocks.rebuild(); content.scrollTop = 0; };
    const keys = [...document.querySelectorAll('.blocks-card')].filter(card => card.style.display !== 'none' && card.dataset.blocksKey?.startsWith('mob/beast_')).map(card => card.dataset.blocksKey);
    return {whileMoving, last: keys.sort().at(-1)};
  });
  check('a fling through a long list starts no picture while it moves', far.whileMoving <= 2, JSON.stringify(far));
  check('a card far down the list gets its picture once the list rests there', far.last === 'mob/beast_239' && holds(await colours(far.last), MOB_COLORS.grey), far.last);
  const counts = await page.evaluate(() => ({...styk.library.blocks.figures.counts, kept: styk.library.blocks.figures.size}));
  check('only the cards in sight were drawn, within the bound', counts.drawn < 80 && counts.kept <= 96, JSON.stringify(counts));
  await page.evaluate(() => window.__restore());

  // The skin dialog: the made-up game's default skin, chosen, among its skins.
  await page.getByRole('option', {name: /^Your skin…/}).dblclick();
  await skinDialog.waitFor();
  await skinDialog.locator('[data-skin-game][aria-pressed="true"]').waitFor();
  const offered = await skinDialog.evaluate(dialog => ({names: [...dialog.querySelectorAll('[data-skin-game]')].map(button => button.title),
    chosen: dialog.querySelector('[data-skin-game][aria-pressed="true"]')?.title, shown: dialog.querySelector('.blocks-skin-file')?.textContent}));
  check("the skin dialog offers the game's skins, the default first and chosen", JSON.stringify(offered) === JSON.stringify({names: ['Steve', 'Kit', 'Rowan'], chosen: 'Steve', shown: 'Steve'}), JSON.stringify(offered));
  await skinDialog.getByRole('button', {name: 'Rowan'}).click();
  await page.waitForFunction(() => document.querySelector('#blocks-skin [data-skin-game][aria-pressed="true"]')?.title === 'Rowan');
  check("another of the game's skins can be chosen", await skinDialog.locator('.blocks-skin-file').textContent() === 'Rowan');
  await skinDialog.getByRole('button', {name: 'Cancel', exact: true}).click();
  await skinDialog.waitFor({state: 'detached'});

  assert.deepEqual(errors, []);
  console.log(`blocks library: ${checks.length} checks`);
} finally {
  await browser?.close();
  await backend?.stop();
}
