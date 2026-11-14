// Desktop check of the game art bridge (desktop/game-art-sources.cjs, desktop/game-art-store.cjs, the game art calls of
// desktop/preload.cjs; docs/GAME-ART.md, "Desktop") in a real window, against a stand-in for the game's services on loopback
// (tests/support/game-art-services.mjs), an installed game made by the script and a scratch store. The page finds the
// game, reads it, downloads the client and the shapes, opens a resource pack, looks up a skin, and writes, orders,
// reads and removes packs, all through window.stykDesktop; the window itself still cannot reach the network. Then the
// page's game art service (src/game-art/service.mjs) connects the downloaded client from start to finish, and its mobs
// with it: the stand-in serves a made-up client archive and a made-up release tree of mob shapes, which the main process
// reads file by file and hands over as one archive, the worker unpacks them,
// the packs land in the scratch store, and a mob and a player come out as characters.
// Nothing of the game is used and nothing leaves the machine.
import { _electron as electron } from '../tests/support/playwright.mjs';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdir, readdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { madeBytes, startGameArtServices } from '../tests/support/game-art-services.mjs';
import { buildZip } from '../tests/support/zip-fixture.mjs';
import { COLORS, MOB_COLORS, javaGameFiles, mobShapes, mobShapesFiles } from '../tests/support/game-art-fixture.mjs';

const root = process.cwd();
const run = path.join(root, 'artifacts', `game-art-${Date.now()}`);
const profile = path.join(run, 'profile'), library = path.join(run, 'library'), store = path.join(run, 'game-art'), game = path.join(run, 'game');
await mkdir(profile, { recursive: true });
// Statistics off (docs/STATISTICS.md): a script's runs are not counted and nothing waits to be sent.
await writeFile(path.join(profile, 'stats-state.json'), JSON.stringify({ v: 1, enabled: false, noticeSeen: true }));

// An installed game: one version whose archive is the size and SHA-1 its description states.
const archive = madeBytes(600 * 1024, 31), sha = (algorithm, bytes) => createHash(algorithm).update(bytes).digest('hex');
await mkdir(path.join(game, 'versions', '4.5.6'), { recursive: true });
await writeFile(path.join(game, 'versions', '4.5.6', '4.5.6.jar'), archive);
await writeFile(path.join(game, 'versions', '4.5.6', '4.5.6.json'), JSON.stringify({ id: '4.5.6', type: 'release', mainClass: 'net.minecraft.client.main.Main',
  releaseTime: '2031-01-01T00:00:00+00:00', downloads: { client: { sha1: sha('sha1', archive), size: archive.length, url: 'https://piston-data.mojang.com/v1/objects/x/client.jar' } } }));
const packFile = path.join(run, 'Bright Pack.zip'), packBytes = madeBytes(90 * 1024, 41);
await writeFile(packFile, packBytes);

// The client is a made-up archive of the game's layout, stored with a few MB of padding so it arrives in several chunks.
const clientArchive = buildZip([...javaGameFiles(), { name: 'padding.bin', data: madeBytes(5 * 1024 * 1024 + 123, 7), method: 'store' }]);
// The mob shapes: the same made-up files as a release's tree, and as its archive (read only when GitHub's API asks to wait).
const repository = mobShapesFiles().map(({ name, data }) => ({ path: name.replace(/^pack\//, 'resource_pack/'), bytes: typeof data === 'string' ? Buffer.from(data) : data }));
const services = await startGameArtServices({ client: clientArchive, shapes: mobShapes(), repository });
const checks = [], errors = [], check = (name, value = true) => { assert.ok(value, name); checks.push(name); console.log('PASS', name); };
let app, page;
try {
  app = await electron.launch({ args: [root], cwd: root, timeout: 45000, env: { ...process.env, STYK_BACKGROUND_WINDOW: '1', STYK_USER_DATA_DIR: profile, STYK_LIBRARY_DIR: library,
    STYK_GAME_ART_DIR: store, STYK_GAME_INSTALL_DIR: game, STYK_GAME_ART_SERVICES: services.origin } });
  page = await app.firstWindow(); page.on('pageerror', error => errors.push(error.message));
  // Startup can take over 20 s on a busy machine; that is not what this script checks.
  await page.waitForFunction(() => window.styk?.ready, undefined, { timeout: 90000 });
  // The page's side of a read, as the unpacking worker will do it: chunks until done, then the bytes' SHA-256.
  await page.evaluate(() => {
    window.__gameArtRead = async (token, total) => {
      const parts = [], progress = [];
      for (;;) {
        const reply = await window.stykDesktop.readSourceChunk(token);
        parts.push(new Uint8Array(reply.bytes)); progress.push(reply.received);
        if (reply.done) {
          const bytes = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
          let offset = 0; for (const part of parts) { bytes.set(part, offset); offset += part.length; }
          const hex = [...new Uint8Array(await crypto.subtle.digest('SHA-256', bytes))].map(byte => byte.toString(16).padStart(2, '0')).join('');
          return { size: bytes.length, hex, reported: reply.sha256, chunks: parts.length, total, progress };
        }
      }
    };
    window.__failure = promise => promise.then(() => null, error => String(error?.message ?? error));
  });

  const empty = await page.evaluate(() => window.stykDesktop.gameArtStatus());
  check('an empty store reports no packs and its limits', empty.packs.length === 0 && empty.limits.total === 512 * 1024 * 1024 && empty.limits.pack === 200 * 1024 * 1024);

  const installed = await page.evaluate(() => window.stykDesktop.findInstalledGame());
  check('the installed game is found by version, without a path', installed.length === 1 && installed[0].id === '4.5.6' && installed[0].size === archive.length
    && !JSON.stringify(installed).includes(run.split(path.sep).join('/')) && !JSON.stringify(installed).includes(run.replaceAll('\\', '\\\\')));
  const gameRead = await page.evaluate(async () => { const read = await window.stykDesktop.beginGameRead('4.5.6'); return window.__gameArtRead(read.token, read.size); });
  check('the installed archive reaches the page whole, in chunks, with its hash', gameRead.size === archive.length && gameRead.hex === sha('sha256', archive) && gameRead.reported === gameRead.hex);
  check('a version that is not installed cannot be read', /no longer installed/.test(await page.evaluate(() => window.__failure(window.stykDesktop.beginGameRead('../4.5.6')))));

  const client = await page.evaluate(async () => { const read = await window.stykDesktop.beginDownload({ kind: 'client' }); return { version: read.version, ...await window.__gameArtRead(read.token, read.size) }; });
  check('the client downloads through the main process and arrives whole', client.version === '9.1' && client.size === services.client.length && client.hex === services.clientSha256 && client.chunks > 1);
  check('each chunk says how much has arrived', client.progress.every((received, i) => received >= Math.min(client.size, (i + 1) * 4 * 1024 * 1024)));
  const shapes = await page.evaluate(async () => { const read = await window.stykDesktop.beginDownload({ kind: 'shapes' }); return { version: read.version, ...await window.__gameArtRead(read.token, read.size) }; });
  check('the shapes are read from the release\'s tree in the main process and arrive as one archive with its hash', shapes.version === services.tag && shapes.size > 0 && shapes.hex === shapes.reported);
  check('while the archive is assembled the page is told how far it is', shapes.chunks > 1);
  check('the shapes came from GitHub\'s API and raw files only', services.requests.filter(request => /github/.test(request.host)).every(request => ['api.github.com', 'raw.githubusercontent.com'].includes(request.host)));
  check('the page asked only the stand-in hosts it is allowed', services.requests.every(request => ['piston-meta.mojang.com', 'piston-data.mojang.com', 'api.github.com', 'raw.githubusercontent.com', 'github.com', 'release-assets.githubusercontent.com'].includes(request.host)));
  const skippedShapes = await page.evaluate(tag => window.stykDesktop.beginDownload({ kind: 'shapes', have: tag }), services.tag);
  check('the release the store has is not read again', skippedShapes.skipped === true && skippedShapes.token === null);
  const wrong = await page.evaluate(async () => { const read = await window.stykDesktop.beginDownload({ kind: 'client', version: '9.0-wrong' }); return window.__failure(window.__gameArtRead(read.token, read.size)); });
  check('a download that does not match its hash is refused with a message', /did not match/.test(wrong));

  await app.evaluate(({ dialog }) => { dialog.showOpenDialog = async () => ({ canceled: true, filePaths: [] }); });
  check('a cancelled pack choice returns nothing', await page.evaluate(() => window.stykDesktop.pickPack()) === null);
  await app.evaluate(({ dialog }, file) => { dialog.showOpenDialog = async () => ({ canceled: false, filePaths: [file] }); }, packFile);
  const picked = await page.evaluate(async () => { const read = await window.stykDesktop.pickPack(); return { name: read.name, keys: Object.keys(read).sort(), ...await window.__gameArtRead(read.token, read.size) }; });
  check('a chosen pack is read with its display name and no path', picked.name === 'Bright Pack' && picked.hex === sha('sha256', packBytes) && !picked.keys.some(name => /path|file/i.test(name)));

  const skin = await page.evaluate(async () => { const skin = await window.stykDesktop.skinByName('BlockBuilder'); return { name: skin.name, slim: skin.slim, size: skin.bytes.byteLength, width: skin.width }; });
  check('a skin is found by player name', skin.name === 'BlockBuilder' && skin.slim === false && skin.size === services.skin.length && skin.width === 64);
  check('a name that is not a player name is refused', /letters, digits or underscores/.test(await page.evaluate(() => window.__failure(window.stykDesktop.skinByName('../x')))));

  // The window's own security policy is unchanged: the page cannot reach any of these hosts itself.
  check('the window still cannot reach the network', await page.evaluate(async origin => {
    try { await fetch(`${origin}/piston-meta.mojang.com/mc/game/version_manifest_v2.json`); return false; } catch { return true; }
  }, services.origin));

  // Writing packs, as the unpacking worker will: pictures named by their SHA-256, a catalogue, a shape.
  const written = await page.evaluate(async () => {
    const desktop = window.stykDesktop, hex = async bytes => [...new Uint8Array(await crypto.subtle.digest('SHA-256', bytes))].map(byte => byte.toString(16).padStart(2, '0')).join('');
    const canvas = new OffscreenCanvas(16, 16), context = canvas.getContext('2d');
    const pictures = [];
    for (const colour of ['#c33', '#3c3', '#33c']) {
      context.fillStyle = colour; context.fillRect(0, 0, 16, 16);
      const bytes = new Uint8Array(await (await canvas.convertToBlob({ type: 'image/png' })).arrayBuffer());
      pictures.push({ name: `t/${await hex(bytes)}.png`, bytes });
    }
    const json = value => new TextEncoder().encode(JSON.stringify(value));
    const addPack = async (label, sourceHash, kind) => {
      const { token } = await desktop.beginPackWrite({ kind, origin: 'download', label, version: '9.1', sourceHash });
      await desktop.writePackEntry(token, 'catalog.json', json({ entries: pictures.map((picture, i) => ({ key: `block/test_${i}`, file: picture.name })) }));
      await desktop.writePackEntries(token, pictures.map(picture => ({ name: picture.name, bytes: picture.bytes })));
      await desktop.writePackEntry(token, 'geo/test_box.json', json({ bones: [] }));
      return desktop.finishPackWrite(token);
    };
    const first = await addPack('Game art', 'a'.repeat(64), 'game'), second = await addPack('Shapes', 'b'.repeat(64), 'shapes');
    const back = new Uint8Array(await desktop.readGameArt(first.id, pictures[1].name));
    const cancelled = await desktop.beginPackWrite({ kind: 'pack', origin: 'file', label: 'Left unfinished', sourceHash: 'c'.repeat(64) });
    await desktop.writePackEntry(cancelled.token, pictures[0].name, pictures[0].bytes);
    await desktop.cancelPackWrite(cancelled.token);
    return {
      first, second, order: (await desktop.gameArtStatus()).packs.map(pack => pack.id),
      readBack: back.length === pictures[1].bytes.length && back.every((byte, i) => byte === pictures[1].bytes[i]),
      catalog: JSON.parse(new TextDecoder().decode(await desktop.readGameArt(second.id, 'catalog.json'))).entries.length,
      refusals: await Promise.all([
        window.__failure(desktop.readGameArt(first.id, '../index.json')), window.__failure(desktop.readGameArt('../packs', 'catalog.json')),
        window.__failure(desktop.writePackEntry(cancelled.token, pictures[0].name, pictures[0].bytes)),
        window.__failure((async () => { const { token } = await desktop.beginPackWrite({ kind: 'pack', origin: 'file', label: 'Named badly', sourceHash: 'd'.repeat(64) });
          try { return await desktop.writePackEntry(token, `t/${'0'.repeat(64)}.png`, pictures[0].bytes); } finally { await desktop.cancelPackWrite(token); } })()),
        window.__failure(desktop.beginPackWrite({ kind: 'pack', origin: 'file', label: 'x', sourceHash: '../../' })),
        window.__failure((async () => { const { token } = await desktop.beginPackWrite({ kind: 'pack', origin: 'file', label: 'Batched badly', sourceHash: 'e'.repeat(64) });
          try { return await desktop.writePackEntries(token, [{ name: 'catalog.json' }]); } finally { await desktop.cancelPackWrite(token); } })()),
      ]),
      pictures: pictures.map(picture => picture.name),
    };
  });
  check('finished packs are listed newest on top', JSON.stringify(written.order) === JSON.stringify([written.second.id, written.first.id]));
  check('a picture and a catalogue read back as written', written.readBack && written.catalog === 3);
  check('names outside the store and wrong hashes are refused with messages', /not a name the game art store uses/.test(written.refusals[0]) && /not in the game art store/.test(written.refusals[1])
    && /no longer being stored/.test(written.refusals[2]) && /named by its SHA-256/.test(written.refusals[3]) && /description of this game art is not valid/.test(written.refusals[4])
    && /stored up to 256 at a time/.test(written.refusals[5]));
  const onDisk = async () => ({ packs: (await readdir(path.join(store, 'packs'))).sort(), staging: await readdir(path.join(store, 'staging')),
    index: JSON.parse(await readFile(path.join(store, 'index.json'), 'utf8')).order });
  const disk = await onDisk();
  check('the store on disk holds the two finished packs and nothing of the cancelled one', JSON.stringify(disk.packs) === JSON.stringify([written.first.id, written.second.id].sort()) && disk.staging.length === 0
    && JSON.stringify((await readdir(path.join(store, 'packs', written.first.id, 't'))).sort()) === JSON.stringify(written.pictures.map(name => name.slice(2)).sort()));

  const reordered = await page.evaluate(ids => window.stykDesktop.setPackOrder(ids), [written.first.id, written.second.id]);
  check('the pack order can be changed', reordered.packs.map(pack => pack.id).join() === [written.first.id, written.second.id].join() && (await onDisk()).index.join() === [written.first.id, written.second.id].join());
  check('an order that leaves a pack out is refused', /name every pack once/.test(await page.evaluate(id => window.__failure(window.stykDesktop.setPackOrder([id])), written.first.id)));
  const removed = await page.evaluate(id => window.stykDesktop.removePack(id), written.second.id);
  check('removing a pack deletes its folder', removed.packs.length === 1 && JSON.stringify((await onDisk()).packs) === JSON.stringify([written.first.id]));
  check('nothing of the downloads is left behind once read', (await readdir(path.join(store, 'downloads'))).length === 0);

  // One whole connection through the service, as the interface will make it: download, unpack, store.
  const connected = await page.evaluate(async () => {
    // A service made for the script over the bridge: what it connects is kept by the main process, not by the page.
    const [{ createGameArtService }, { desktopPlatform }] = await Promise.all([import('/src/game-art/service.mjs'), import('/src/game-art/platforms.mjs')]);
    const service = createGameArtService({ platform: desktopPlatform(window.stykDesktop) }), phases = new Set();
    const pack = await service.connect({ type: 'download', what: 'client' }, { onProgress: ({ phase }) => phases.add(phase) });
    const status = await service.status(), view = await service.catalogue(), stone = view.get('block/glimmer_stone');
    const pixel = async (bytes, x, y) => {
      const bitmap = bytes instanceof ImageBitmap ? bytes : await createImageBitmap(new Blob([bytes], { type: 'image/png' }), { premultiplyAlpha: 'none', colorSpaceConversion: 'none' });
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height), context = canvas.getContext('2d');
      context.drawImage(bitmap, 0, 0);
      return [...context.getImageData(x, y, 1, 1).data];
    };
    // A mob in a look made in the page when it is picked, and a player from the app's own skin.
    const beast = view.get('mob/beast'), brown = await service.character(beast, { 'query.variant': 1, 'query.is_saddled': 1 }), player = await service.playerCharacter();
    return { pack, phases: [...phases], platform: status.platform, can: status.can, mobs: status.mobs, top: status.packs.slice(0, 2).map(other => other.id), sources: (await service.sources()).map(source => source.type),
      entries: view.entries.length, stonePack: stone.pack, stone: await pixel(await service.picture(stone, { as: 'bitmap' }), 1, 1),
      character: { parts: brown.model.parts.map(part => part.id), look: brown.source.look, coat: await pixel(brown.picture.bytes, 0, 10) },
      player: { kind: player.source.kind, width: player.picture.width, parts: player.model.parts.length } };
  });
  check('the service connects the downloaded game from start to finish', connected.platform === 'desktop' && connected.pack.kind === 'game' && connected.pack.origin === 'download'
    && connected.pack.label === '9.1' && connected.pack.sourceHash === services.clientSha256 && connected.top.join() === [connected.pack.mobs?.pack?.id, connected.pack.id].join());
  check('it reported reading, unpacking and storing', ['source', 'blocks', 'atlas', 'storing', 'done'].every(phase => connected.phases.includes(phase)));
  check("the merged catalogue lists the new pack's entries and its pictures read back", connected.entries > 0 && connected.stonePack === connected.pack.id && JSON.stringify(connected.stone) === JSON.stringify(COLORS.stone));
  check('on the desktop the service offers the installed game, the downloads and a pack', connected.sources.join() === 'installed,download,download,file' && connected.can.installed && connected.can.skinByName && connected.can.reveal && connected.can.shapes);
  check('the game brought its mobs in the same connection', connected.pack.mobs.added && connected.pack.mobs.pack.kind === 'shapes' && connected.mobs.connected && connected.mobs.count === 1);
  check('a mob comes out as a character in a look picked in the page', connected.character.parts.join() === 'body,head,leg,saddle' && JSON.stringify(connected.character.look) === JSON.stringify({ 'query.is_saddled': 1, 'query.variant': 1 })
    && JSON.stringify(connected.character.coat) === JSON.stringify(MOB_COLORS.brown));
  check("a player comes out as a character from the app's own skin", connected.player.kind === 'own-skin' && connected.player.width === 64 && connected.player.parts === 8);
  const packFolder = path.join(store, 'packs', connected.pack.id);
  check('the pack is on disk: its catalogue and one file per picture', (await readdir(packFolder)).includes('catalog.json')
    && (await readdir(path.join(packFolder, 't'))).length === connected.pack.counts.pictures && (await readdir(path.join(store, 'staging'))).length === 0);
  check('the download is gone once unpacked', (await readdir(path.join(store, 'downloads'))).length === 0);
  await app.evaluate(({ shell }) => { shell.openPath = async target => { globalThis.__gameArtRevealed = target; return ''; }; });
  await page.evaluate(() => window.stykDesktop.revealGameArt());
  check('"Show in folder" opens the folder of the store in the main process', path.resolve(await app.evaluate(() => globalThis.__gameArtRevealed)) === path.resolve(store));
  assert.deepEqual(errors, []); check('no browser errors');
  await writeFile(path.join(run, 'evidence.json'), JSON.stringify({ checks, requests: services.requests.length, errors }, null, 2));
  console.log(JSON.stringify({ run, checks: checks.length }, null, 2));
} catch (error) { await page?.screenshot({ path: path.join(run, 'failure.png') }).catch(() => {}); throw error; }
finally { if (app) await app.evaluate(({ app }) => app.exit(0)).catch(() => {}); await services.close(); }
