/**
 * The Library's Blocks source without a page (docs/BLOCKS.md, "In the Library"): what a card of each kind does (the
 * registry), what the source lists and in what order, what Show and Search keep, where each card sits and where the
 * arrow keys go, which cards show their figure and in what view, the bounded set of figure pictures the cards draw from, the
 * order of packs in Settings, and the one connection's words, hand-off and ways forward.
 * Entries here are made up; nothing of the game is used.
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import {loadLocales} from '../src/localization.mjs';
import {activateCard, canActivate, cardKind, cardMenu, dragCard, onCardKindsChanged, registerCardKind} from '../src/blocks/card-kinds.mjs';
import {CARD_VIEWS, CHARACTER_CARDS, cardFacing, characterCards, figureCard, filterEntries, groupOf, kindsIn, layoutRows, libraryEntries, neighbourKey, searchIndex} from '../src/blocks/library-list.mjs';
import {boxPictures} from '../src/blocks/box-pictures.mjs';
import {Connection, progressWords, wayForward} from '../src/blocks/connection.mjs';
import {moveInOrder, placeInOrder, normalizeTurnSteps} from '../src/blocks/blocks-settings.mjs';
import {normalizeEditorSettings, DEFAULT_EDITOR_SETTINGS} from '../src/settings.mjs';
import {displayName} from '../src/game-art/catalog.mjs';
await loadLocales();

const entry = (kind, id, category, extra = {}) => ({key: `${kind}/${id}`, kind, id, name: id.split('_').map(word => word[0].toUpperCase() + word.slice(1)).join(' '), category, pack: 'p1', ...extra});
// A merged catalogue as the service gives it: blocks, then items, sprites and effects, each by category then name.
const catalogue = {
  entries: [
    entry('block', 'glimmer_stone', 'Stone', {atlas: 0}), entry('block', 'amber_log', 'Wood', {atlas: 1}), entry('block', 'amber_planks', 'Wood', {atlas: 2}),
    entry('item', 'ruby_sword', 'Weapons', {atlas: 3}), entry('item', 'berry_pie', 'Food', {atlas: 4}),
    entry('ui', 'heart_full', 'Interface'), entry('effect', 'destroy_stage_0', 'Effects'),
  ],
  shapes: [{id: 'wanderer', pack: 'p2'}],
};

test('a kind nobody registered is quiet; a registered kind activates, drags and fills its menu', async () => {
  const stone = catalogue.entries[0];
  assert.equal(cardKind('block').registered, false);
  assert.equal(canActivate(stone), false);
  assert.deepEqual(cardMenu(stone), []);
  assert.equal(dragCard(stone), null);
  assert.equal(await activateCard(stone), false);

  const calls = [];
  let changes = 0;
  const stopListening = onCardKindsChanged(() => changes++);
  const unregister = registerCardKind('block', {
    activate: (card, context) => calls.push(['activate', card.key, context.tag]),
    drag: card => ({insert: point => calls.push(['insert', card.key, point])}),
    // A row that does nothing is never offered.
    menu: card => [{label: 'Paint with it', run: () => calls.push(['menu', card.key])}, {label: 'Broken'}],
  });
  assert.equal(changes, 1);
  assert.equal(canActivate(stone), true);
  assert.equal(await activateCard(stone, {tag: 'ctx'}), true);
  assert.deepEqual(calls.at(-1), ['activate', 'block/glimmer_stone', 'ctx']);
  const menu = cardMenu(stone);
  assert.deepEqual(menu.map(item => item.label), ['Paint with it']);
  const asset = dragCard(stone);
  assert.equal(asset.source, 'blocks'); assert.equal(asset.name, 'Glimmer Stone');
  asset.insert({x: 1, y: 2});
  assert.deepEqual(calls.at(-1), ['insert', 'block/glimmer_stone', {x: 1, y: 2}]);
  // Another kind stays quiet.
  assert.equal(canActivate(catalogue.entries[3]), false);

  unregister();
  assert.equal(changes, 2);
  assert.equal(cardKind('block').registered, false);
  stopListening();
});

test('the source lists characters, mobs, items, blocks and interface pictures, never the crack pictures', () => {
  assert.deepEqual(characterCards({registered: false, can: {skinByName: true}}), [], 'no character cards until the characters register');
  assert.deepEqual(characterCards({registered: true, can: {skinByName: false}}).map(card => card.id), ['skin'], 'a player by name only where the build can');
  const cards = characterCards({registered: true, can: {skinByName: true}});
  assert.deepEqual(cards, CHARACTER_CARDS);
  const listed = libraryEntries(catalogue, {cards, nameOf: displayName});
  assert.deepEqual(listed.map(item => item.key), [
    'character/skin', 'character/player-name', 'mob/wanderer', 'item/ruby_sword', 'item/berry_pie',
    'block/glimmer_stone', 'block/amber_log', 'block/amber_planks', 'ui/heart_full',
  ]);
  assert.equal(listed[2].name, 'Wanderer');
  assert.deepEqual(kindsIn(listed), ['character', 'mob', 'item', 'block', 'ui'], 'Show offers the kinds that exist, in its order');
  assert.deepEqual(kindsIn(libraryEntries({entries: catalogue.entries.slice(0, 3)})), ['block']);
});

test('Show keeps one kind and Search every word of the query, in any order, by name, group or id', () => {
  const listed = libraryEntries(catalogue);
  const words = item => `${item.name} ${item.category}`;
  const index = searchIndex(listed, {words, locale: 'en'});
  const keys = options => filterEntries(listed, index, {locale: 'en', ...options}).map(item => item.key);
  assert.deepEqual(keys({}), listed.map(item => item.key));
  assert.deepEqual(keys({kind: 'item'}), ['item/ruby_sword', 'item/berry_pie']);
  assert.deepEqual(keys({query: 'planks amber'}), ['block/amber_planks']);
  assert.deepEqual(keys({query: 'WOOD'}), ['block/amber_log', 'block/amber_planks'], 'the group words match, in any case');
  assert.deepEqual(keys({query: 'ruby_sword'}), ['item/ruby_sword'], 'the id matches');
  assert.deepEqual(keys({query: 'amber', kind: 'item'}), []);
  assert.deepEqual(keys({query: '   '}), listed.map(item => item.key), 'blank words keep everything');
});

test('the layout puts a label over each group and rows of cards under it, and the arrow keys follow it', () => {
  const blocks = [...'abcdefg'].map(letter => entry('block', `${letter}_stone`, 'Stone')).concat([...'hij'].map(letter => entry('block', `${letter}_log`, 'Wood')));
  const layout = layoutRows(blocks, {columns: 3, cardHeight: 100, labelHeight: 30, rowGap: 10, groupGap: 4});
  assert.deepEqual(layout.rows.map(row => row.type === 'label' ? `label ${row.group.category} ${row.count}` : row.entries.map(item => item.id[0]).join('')),
    ['label Stone 7', 'abc', 'def', 'g', 'label Wood 3', 'hij']);
  assert.deepEqual(layout.tops, [0, 30, 140, 250, 354, 384]);
  assert.equal(layout.height, 484);
  assert.deepEqual(layout.place.get('block/e_stone'), {row: 2, column: 1, index: 4});
  assert.deepEqual(groupOf(blocks[0]), {kind: 'block', category: 'Stone'});

  const go = (from, move, options) => neighbourKey(layout, `block/${from}`, move, options)?.split('/')[1][0];
  assert.equal(go('e_stone', 'ArrowUp'), 'b');
  assert.equal(go('e_stone', 'ArrowDown'), 'g', 'down to a shorter row lands on its last card');
  assert.equal(go('g_stone', 'ArrowDown'), 'h', 'down crosses into the next group');
  assert.equal(go('j_log', 'ArrowUp'), 'g', 'up crosses back, to the last card of a shorter row');
  assert.equal(go('c_stone', 'ArrowRight'), 'd', 'right follows the reading order');
  assert.equal(go('a_stone', 'ArrowLeft'), 'a');
  assert.equal(go('a_stone', 'ArrowUp'), 'a', 'the first row has nothing above it');
  assert.equal(go('d_stone', 'End'), 'j'); assert.equal(go('j_log', 'Home'), 'a');
  assert.equal(go('a_stone', 'PageDown', {page: 2}), 'g');
  assert.equal(go('h_log', 'PageDown', {page: 2}), 'j', 'a page past the end goes to the last card');
  assert.equal(neighbourKey(layout, 'block/missing', 'ArrowDown'), 'block/a_stone', 'from nothing selected, the first card');
  assert.equal(neighbourKey(layoutRows([], {columns: 3, cardHeight: 1, labelHeight: 1}), null, 'ArrowDown'), null);
});

test('packs move a place with the keys and land where they are dropped; the turn step is 8 or 16 views', () => {
  assert.deepEqual(moveInOrder(['a', 'b', 'c'], 'b', -1), ['b', 'a', 'c']);
  assert.deepEqual(moveInOrder(['a', 'b', 'c'], 'c', 1), ['a', 'b', 'c']);
  assert.deepEqual(moveInOrder(['a', 'b', 'c'], 'x', 1), ['a', 'b', 'c']);
  assert.deepEqual(placeInOrder(['a', 'b', 'c'], 'a', 2), ['b', 'c', 'a']);
  assert.deepEqual(placeInOrder(['a', 'b', 'c'], 'c', 0), ['c', 'a', 'b']);
  assert.equal(DEFAULT_EDITOR_SETTINGS.blocksTurnSteps, 8);
  assert.equal(normalizeTurnSteps('16'), 16); assert.equal(normalizeTurnSteps(22.5), 8); assert.equal(normalizeTurnSteps(undefined), 8);
  assert.equal(normalizeEditorSettings({blocksTurnSteps: '16'}).blocksTurnSteps, 16);
  assert.equal(normalizeEditorSettings({blocksTurnSteps: 12}).blocksTurnSteps, 8);
  // The posing hint counts the times it was shown, and stops at three.
  assert.equal(DEFAULT_EDITOR_SETTINGS.blocksPosingHints, 0);
  assert.equal(normalizeEditorSettings({blocksPosingHints: 2}).blocksPosingHints, 2);
  assert.equal(normalizeEditorSettings({blocksPosingHints: 9}).blocksPosingHints, 3);
  assert.equal(normalizeEditorSettings({blocksPosingHints: 'many'}).blocksPosingHints, 0);
});

test('progress reads as plain words with one bar from the choice to the stored pack', () => {
  const download = progressWords({phase: 'source', download: true, done: 10 * 1024 * 1024, total: 40 * 1024 * 1024});
  assert.equal(download.key, 'blocks.progress.downloadOf');
  assert.equal(download.params.done.value, 10); assert.equal(download.params.total.value, 40);
  assert.equal(Math.round(download.fraction * 1000), 75);
  assert.equal(progressWords({phase: 'source', download: true}).key, 'blocks.progress.download');
  assert.deepEqual(progressWords({phase: 'blocks', done: 3, total: 6}).params.done.value, 3);
  assert.equal(progressWords({phase: 'blocks', done: 3, total: 6}).fraction, 0.575);
  assert.equal(progressWords({phase: 'storing'}).key, 'blocks.progress.saving');
  assert.equal(progressWords({phase: 'done'}).fraction, 1);
  assert.equal(progressWords({}).key, 'blocks.progress.starting');
  const fractions = ['source', 'base', 'reading', 'blocks', 'items', 'interface', 'atlas', 'storing', 'done'].map(phase => progressWords({phase, done: 1, total: 1}).fraction);
  assert.deepEqual(fractions, [...fractions].sort((a, b) => a - b), 'the bar only moves forward');
  // One connection brings the game and its mobs: the bar is the service's whole fraction, and the mobs' part says so.
  const game = progressWords({phase: 'storing', done: 9, total: 10, part: 'game', fraction: 0.14});
  assert.equal(game.fraction, 0.14, 'the fraction the service gives of the whole connection');
  const mobs = progressWords({phase: 'source', download: true, done: 1.5 * 1024 * 1024, total: 4 * 1024 * 1024, part: 'mobs', fraction: 0.5});
  assert.deepEqual([mobs.key, mobs.params.done.value, mobs.params.total.value, mobs.fraction], ['blocks.progress.mobsDownloadOf', 1.5, 4, 0.5]);
  assert.equal(progressWords({phase: 'shapes', part: 'mobs', fraction: 0.8}).key, 'blocks.progress.mobs');
  assert.equal(progressWords({phase: 'storing', part: 'mobs', fraction: 0.95}).key, 'blocks.progress.mobsSaving');
});

test('a failure has one way forward; a cancellation or a running connection has none', () => {
  const error = (code, messageKey) => Object.assign(new Error(''), {code, messageKey});
  assert.equal(wayForward(error('not-a-game-archive'), {type: 'file'}), 'choose-file');
  assert.equal(wayForward(error('not-a-game-archive'), {type: 'installed'}), 'retry');
  assert.equal(wayForward(error('failed', 'desktop.gameArtStore.errors.gameArtIsLimitedTo')), 'settings');
  assert.equal(wayForward(error('failed', 'desktop.gameArtSources.errors.couldNotReach')), 'retry');
  assert.equal(wayForward(error('cancelled')), null);
  assert.equal(wayForward(error('busy')), null);
  assert.equal(wayForward(null), null);
});

/** A service whose connect waits for the test, and the app's message kit as a recorder. */
function harness() {
  const events = [];
  let finish, fail, progress;
  const service = {
    cancelled: 0,
    connect: (source, {onProgress, signal}) => new Promise((resolve, reject) => {
      progress = onProgress; finish = resolve; fail = reject;
      signal.addEventListener('abort', () => reject(Object.assign(new Error(''), {code: 'cancelled'})));
    }),
    cancel() { this.cancelled++; },
  };
  const toasts = {
    task: options => { events.push(['task', options.titleKey, options.metaKey]); return {update: next => events.push(['update', next.metaKey]), progress: value => events.push(['progress', value]), done: message => events.push(['done', message?.messageKey ?? null])}; },
    show: message => events.push(['show', message.messageKey, message.actions?.map(action => action.labelKey)]),
    fail: (error, options) => events.push(['fail', error.code, options.actions.map(action => action.labelKey)]),
  };
  const connection = new Connection({service: async () => service, ui: () => ({toasts})});
  return {connection, service, events, finish: value => finish(value), fail: value => fail(value), progress: value => progress(value)};
}
const tick = () => new Promise(resolve => setTimeout(resolve, 0));

test('closing what shows a running connection moves its progress to the message slot, and the result is said there', async () => {
  const {connection, events, finish, progress} = harness();
  const dialog = {}, release = connection.attach(dialog);
  const running = connection.start({type: 'download', what: 'client'});
  await tick();
  assert.equal(connection.running, true);
  progress({phase: 'blocks', done: 1, total: 2});
  assert.deepEqual(events, [], 'nothing in the message slot while the dialog shows the progress');
  release();
  assert.deepEqual(events[0], ['task', 'blocks.connect.task', 'blocks.progress.blocks']);
  progress({phase: 'items', done: 1, total: 2});
  assert.ok(events.some(([kind, key]) => kind === 'update' && key === 'blocks.progress.items'), 'the task message follows the progress');
  finish({id: 'p1', label: '1.21.5'});
  assert.deepEqual(await running, {id: 'p1', label: '1.21.5'});
  assert.deepEqual(events.at(-1), ['done', 'blocks.connect.done']);
  assert.equal(connection.running, false);
});

test('a failure nobody shows is said with its way forward; Cancel stops the connection quietly', async () => {
  {
    const {connection, events, fail} = harness();
    const running = connection.start({type: 'file', file: {}});
    await tick();
    fail(Object.assign(new Error('not a pack'), {code: 'not-a-resource-pack', messageKey: 'errors.gameArt.thisFileIsNotAResourcePack'}));
    await assert.rejects(running, {code: 'not-a-resource-pack'});
    assert.deepEqual(events.at(-1), ['fail', 'not-a-resource-pack', ['blocks.connect.chooseFile']]);
    assert.equal(connection.state.error.code, 'not-a-resource-pack');
  }
  {
    const {connection, service, events} = harness();
    const shown = connection.attach({});
    const running = connection.start({type: 'download', what: 'client'});
    await tick();
    assert.equal(await connection.start({type: 'download', what: 'client'}), null, 'one connection at a time');
    connection.cancel();
    assert.equal(await running, null);
    assert.equal(service.cancelled, 1);
    assert.equal(connection.running, false);
    assert.equal(connection.state.error, null);
    shown();
    assert.deepEqual(events, [], 'a cancellation says nothing');
  }
});

test('mobs and Your skin… show their figure, a long animal from its side turned to the viewer; flat things show their picture', () => {
  const listed = libraryEntries(catalogue, {cards: characterCards({registered: true, can: {skinByName: true}})});
  assert.deepEqual(listed.filter(figureCard).map(entry => entry.key), ['character/skin', 'mob/wanderer'], 'Player name… names nobody yet');
  assert.equal(cardFacing({facing: 90}), CARD_VIEWS.long);
  assert.equal(cardFacing({}), CARD_VIEWS.upright);
  // Both are views the stage itself shows (whole steps of 45°), chosen by eye on every mob of the game.
  for (const view of Object.values(CARD_VIEWS)) assert.equal(view % 45, 0);
});

/** A stand-in for the engine's preview worker: a "bitmap" per document, counting what is drawn and closed. */
function fakeEngine() {
  const drawn = [], closed = [], gates = [];
  const draw = async (report, options) => {
    drawn.push(report.id);
    await new Promise(resolve => gates.push(resolve));
    return {artwork: true, bitmap: {id: report.id, width: options.width, close: () => closed.push(report.id)}};
  };
  // Lets every draw asked so far start (each awaits its document first), then lets them all finish.
  const open = async () => { await new Promise(resolve => setTimeout(resolve, 0)); while (gates.length) { gates.shift()(); await new Promise(resolve => setTimeout(resolve, 0)); } };
  return {drawn, closed, draw, open};
}
const doc = id => () => ({id});

test('figure pictures: at most so many drawn at a time, the newest first, none for a card that left, none while the list moves', async () => {
  const engine = fakeEngine(), set = boxPictures({kept: 2, lanes: 1, draw: engine.draw});
  const shown = new Set(['a', 'b', 'c']);
  const asks = ['a', 'b', 'c'].map(key => set.picture(key, doc(key), {size: 10, wanted: () => shown.has(key)}));
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.deepEqual(engine.drawn, ['a'], 'one lane: the first ask starts, the rest wait');
  shown.delete('b');
  await engine.open();
  assert.deepEqual(engine.drawn, ['a', 'c'], 'the newest waiting ask next; one whose card left is dropped');
  const [a, b, c] = await Promise.all(asks);
  assert.deepEqual([a.id, b, c.id], ['a', null, 'c']);
  assert.equal(set.kept('a'), a, 'a kept picture answers at once');
  assert.deepEqual(set.counts, {drawn: 2, dropped: 1});

  // A third picture passes the bound: the least recently used is closed.
  const d = set.picture('d', doc('d'), {size: 10});
  await engine.open();
  assert.equal((await d).id, 'd');
  assert.deepEqual([engine.closed, set.size, set.kept('c')], [['c'], 2, null]);

  // While the list moves nothing new starts; once it rests, what is still wanted is drawn.
  set.pause(40);
  const e = set.picture('e', doc('e'), {size: 10});
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.deepEqual(engine.drawn.slice(-1), ['d'], 'paused: not started');
  await new Promise(resolve => setTimeout(resolve, 80));
  await engine.open();
  assert.equal((await e).id, 'e');

  // Forgetting closes every picture kept and answers what was waiting with null.
  set.pause(1000);
  const f = set.picture('f', doc('f'), {size: 10});
  set.forget();
  assert.equal(await f, null);
  assert.deepEqual([set.size, set.pending, engine.closed.sort()], [0, 0, ['a', 'c', 'd', 'e']]);
});
