// Desktop check of a character from a player's name (docs/BLOCKS.md, "Box figures"; docs/GAME-ART.md, "A skin by player
// name") in a real window, through Library › Blocks › Player name…:
//
//   1. Against the loopback stand-in of tests/support/game-art-services.mjs (a made-up game connected first, so the card is
//      listed): a name typed in other letter case, looked up and added; a name added with Enter alone; then an unknown
//      name, no network, a service that changed and a rate limit, each said in the dialog, which stays open with the name
//      still typed. Nothing leaves the machine.
//   2. Against the game's real services, when this machine reaches them (it skips, and says so, when it does not): a name
//      nobody has is answered "No player has this name." in the dialog. With STYK_PLAYER_NAME set, that player is looked up
//      and added too. Only the typed name is sent.
//
//   npm run test:player-name:desktop
import { _electron as electron } from '../tests/support/playwright.mjs';
import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { startGameArtServices } from '../tests/support/game-art-services.mjs';
import { buildZip } from '../tests/support/zip-fixture.mjs';
import { javaGameFiles } from '../tests/support/game-art-fixture.mjs';

const root = process.cwd();
const run = path.join(root, 'artifacts', `player-name-${Date.now()}`);
const checks = [], errors = [], check = (name, value = true) => { assert.ok(value, name); checks.push(name); console.log('PASS', name); };
const services = await startGameArtServices({ client: buildZip(javaGameFiles()) });

/** One app on scratch folders (and the stand-in when `stand` is set); `body(page)` runs in it, and the app is closed whatever happens. */
async function withApp(name, { stand }, body) {
  const folder = path.join(run, name), profile = path.join(folder, 'profile');
  await mkdir(profile, { recursive: true });
  // Statistics off (docs/STATISTICS.md): a script's runs are not counted and nothing waits to be sent.
  await writeFile(path.join(profile, 'stats-state.json'), JSON.stringify({ v: 1, enabled: false, noticeSeen: true }));
  let app, page;
  try {
    app = await electron.launch({ args: [root], cwd: root, timeout: 45000, env: { ...process.env, STYK_BACKGROUND_WINDOW: '1', STYK_USER_DATA_DIR: profile,
      STYK_LIBRARY_DIR: path.join(folder, 'library'), STYK_GAME_ART_DIR: path.join(folder, 'game-art'), ...(stand ? { STYK_GAME_ART_SERVICES: services.origin } : { STYK_GAME_ART_SERVICES: '' }) } });
    page = await app.firstWindow(); page.on('pageerror', error => errors.push(error.message));
    // Startup can take over 20 s on a busy machine; that is not what this script checks.
    await page.waitForFunction(() => window.styk?.ready, undefined, { timeout: 90000 });
    await page.evaluate(() => window.styk.settingsUI.commit({ uiScaleMode: 'manual', uiScale: 100 }));
    await page.keyboard.press('Escape');
    await body(page);
  } catch (error) { await page?.screenshot({ path: path.join(folder, 'failure.png') }).catch(() => {}); throw error; }
  finally { if (app) await app.evaluate(({ app }) => app.exit(0)).catch(() => {}); }
}

const names = page => page.evaluate(() => { const e = window.styk.editor; return e.evaluatedFrame.objects.map(o => e.report.figure_types.find(f => f.figure_type_id === o.figure_type_id)?.name); });
/** Opens Player name… as a person does: Library › Blocks › its card. Answers the dialog. */
async function openPlayerName(page) {
  await page.getByRole('option', { name: /^Player name…/ }).dblclick();
  const dialog = page.locator('#blocks-skin');
  await dialog.waitFor();
  return dialog;
}
const shown = dialog => dialog.locator('.ui-dialog-error:not([hidden])').textContent();

try {
  await withApp('stand-in', { stand: true }, async page => {
    // A made-up game, so the Library lists its character cards.
    await page.evaluate(async () => {
      const [{ createGameArtService }, { desktopPlatform }] = await Promise.all([import('/src/game-art/service.mjs'), import('/src/game-art/platforms.mjs')]);
      await createGameArtService({ platform: desktopPlatform(window.stykDesktop) }).connect({ type: 'download', what: 'client' }, { mobs: false });
    });
    await page.locator('#library-tab').click();
    await page.getByRole('button', { name: 'Blocks', exact: true }).click();
    const before = (await names(page)).length;

    // The owner's report: a name typed in other letter case than the profile's, looked up, then Add character.
    let dialog = await openPlayerName(page);
    check('Player name… says that the typed name is sent', await dialog.getByText("The name you type is sent to the game's service", { exact: false }).isVisible());
    await dialog.getByLabel('Name').fill('blockbuilder');
    await dialog.getByRole('button', { name: 'Look up' }).click();
    await page.waitForFunction(() => !document.querySelector('#blocks-skin')?.getAttribute('aria-busy') && !document.querySelector('#blocks-skin-add')?.disabled);
    await dialog.locator('#blocks-skin-add').click();
    await dialog.waitFor({ state: 'detached', timeout: 10000 });
    check('a name typed in other letter case, looked up and added, puts the player on the stage under the profile\'s name',
      (await names(page)).length === before + 1 && (await names(page)).at(-1) === 'BlockBuilder');

    // A name and Enter: looked up and added in one go.
    dialog = await openPlayerName(page);
    await dialog.getByLabel('Name').fill('SlimOne');
    await dialog.getByLabel('Name').press('Enter');
    await dialog.waitFor({ state: 'detached', timeout: 10000 });
    check('a name and Enter add that player', (await names(page)).at(-1) === 'SlimOne');

    // Each failure says what happened and leaves the dialog open with the name typed.
    dialog = await openPlayerName(page);
    const failure = async (typed, mode, words) => {
      services.state.profiles = mode;
      await dialog.getByLabel('Name').fill(typed);
      await dialog.locator('#blocks-skin-add').click();
      await dialog.locator('.ui-dialog-error:not([hidden])').waitFor();
      await page.waitForFunction(() => !document.querySelector('#blocks-skin')?.getAttribute('aria-busy'));
      const said = await shown(dialog);
      check(`${mode === 'ok' ? 'an unknown name' : mode}: "${said}", the dialog open with the name typed`,
        words.test(said) && await dialog.isVisible() && await dialog.getByLabel('Name').inputValue() === typed);
    };
    await failure('NoSuchPlayer', 'ok', /^No player has this name\.$/);
    await failure('PlainOne', 'offline', /^Could not reach api\.minecraftservices\.com\. Check your connection/);
    await failure('PlainOne', 'changed', /player service answered in a way this version does not understand/);
    await failure('PlainOne', 'limited', /^Too many player lookups\. Wait a minute/);
    services.state.profiles = 'ok';
    await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
    await dialog.waitFor({ state: 'detached' });
    check('nothing was added by the failures', (await names(page)).length === before + 2);
  });

  // The real services, when this machine reaches them.
  const online = await fetch('https://api.minecraftservices.com/', { method: 'HEAD', signal: AbortSignal.timeout(8000), headers: { 'user-agent': 'StykAnimate' } }).then(() => true, () => false);
  if (!online) console.log('SKIP the game\'s real player services: this machine does not reach api.minecraftservices.com (no network).');
  else await withApp('live', { stand: false }, async page => {
    await page.evaluate(async () => {
      const { activateCard } = await import('/src/blocks/card-kinds.mjs');
      void activateCard({ key: 'character/player-name', kind: 'character', id: 'player-name', card: true }, {});
    });
    const dialog = page.locator('#blocks-skin');
    await dialog.waitFor();
    // A name nobody has: letters and digits made up for this run.
    const nobody = `zq${Math.random().toString(36).slice(2, 10)}x9`.slice(0, 16);
    await dialog.getByLabel('Name').fill(nobody);
    await dialog.locator('#blocks-skin-add').click();
    await dialog.locator('.ui-dialog-error:not([hidden])').waitFor({ timeout: 30000 });
    check('the real services answer a name nobody has with "No player has this name."', /^No player has this name\.$/.test(await shown(dialog)));
    const player = process.env.STYK_PLAYER_NAME;
    if (!player) { console.log('SKIP a real player: set STYK_PLAYER_NAME to look one up and add them.'); return; }
    await dialog.getByLabel('Name').fill(player);
    await dialog.locator('#blocks-skin-add').click();
    await dialog.waitFor({ state: 'detached', timeout: 30000 });
    const added = (await names(page)).at(-1);
    check(`the real services bring ${player}'s skin onto the stage (as "${added}")`, added?.toLowerCase() === player.toLowerCase());
  });
  assert.deepEqual(errors, []); check('no browser errors');
  await writeFile(path.join(run, 'evidence.json'), JSON.stringify({ checks, errors }, null, 2));
  console.log(JSON.stringify({ run, checks: checks.length }, null, 2));
} finally { await services.close(); }
