import test from 'node:test';
import assert from 'node:assert/strict';
import {UserLibrary} from '../src/user-library.mjs';
import {interfaceLocalization, loadLocales} from '../src/localization.mjs';
await loadLocales();

const asset = (id, name, category = 'props') => ({id, name, category, kind: 'figure', author: 'Kim', tags: ['paper'], description: 'Folded artwork', sha256: id});
const owner = overrides => Object.assign(Object.create(UserLibrary.prototype), {
  source: 'mine', entries: [], publicCatalog: null, publicState: 'idle', publicGeneration: 0,
  input: {value: ''}, filterValue: 'all', render() {},
}, overrides);

test('public records keep identity across filtering and indexed actions without changing the catalogue', () => {
  const raw = asset('fan', 'Folding fan'), catalog = {categories: [{id: 'props', name: 'Props'}], items: [raw]};
  const library = owner({source: 'public', publicCatalog: catalog});
  const items = library.publicItems, item = items[0];
  assert.strictEqual(library.publicItems, items);
  assert.strictEqual(library.itemFor('fan'), item);
  for (const query of ['folding', 'props', 'kim', 'paper', 'artwork']) {
    library.input.value = query;
    assert.deepEqual(library.visibleItems(), [item]);
    assert.strictEqual(library.visibleItems()[0], item);
  }
  assert.equal(item.source, 'public'); assert.equal(item.categoryName, 'Props');
  assert.equal(Object.hasOwn(raw, 'source'), false); assert.equal(Object.hasOwn(raw, 'categoryName'), false);
  assert.equal(library.itemFor('missing'), null); assert.equal(library.itemFor(null), null);
});

test('replacing a public catalogue invalidates records, category names, searches and removed IDs', () => {
  const library = owner({source: 'public', publicCatalog: {categories: [{id: 'props', name: 'Props'}], items: [asset('fan', 'Folding fan'), asset('old', 'Removed')]}});
  const original = library.itemFor('fan'); library.input.value = 'folding'; assert.equal(library.visibleItems().length, 1);
  library.publicCatalog = {categories: [{id: 'props', name: 'Objects'}], items: [asset('fan', 'Paper crane')]};
  assert.notStrictEqual(library.itemFor('fan'), original);
  assert.equal(library.itemFor('fan').categoryName, 'Objects'); assert.equal(library.itemFor('old'), null);
  assert.equal(library.visibleItems().length, 0);
  library.input.value = 'objects'; assert.deepEqual(library.visibleItems().map(item => item.name), ['Paper crane']);
  library.publicCatalog = null;
  assert.deepEqual(library.publicItems, []); assert.equal(library.itemFor('fan'), null);
});

test('a successful public refresh rebuilds derived data even when an API reuses its snapshot object', async () => {
  const catalog = {categories: [{id: 'props', name: 'Props'}], items: [asset('fan', 'Folding fan')]};
  const library = owner({source: 'public', publicCatalog: catalog, desktop: {listPublicLibrary: async () => catalog}});
  const previous = library.itemFor('fan'); library.input.value = 'folding'; library.visibleItems();
  catalog.items[0].name = 'Paper crane'; catalog.categories[0].name = 'Objects';
  await library.loadPublic({refresh: true});
  assert.notStrictEqual(library.itemFor('fan'), previous); assert.equal(library.itemFor('fan').name, 'Paper crane');
  assert.equal(library.visibleItems().length, 0);
  library.input.value = 'objects'; assert.equal(library.visibleItems().length, 1);
});

test('obsolete public responses and refresh failures preserve the current indexed catalogue', async () => {
  const catalog = name => ({categories: [{id: 'props', name: 'Props'}], items: [asset('fan', name)]});
  const pending = [], library = owner({source: 'public', publicCatalog: catalog('Original'), desktop: {listPublicLibrary: () => new Promise(resolve => pending.push(resolve))}, say() {}});
  const first = library.loadPublic({refresh: true}), second = library.loadPublic({refresh: true});
  pending[1](catalog('Current')); await second;
  const current = library.itemFor('fan'); pending[0](catalog('Obsolete')); await first;
  assert.strictEqual(library.itemFor('fan'), current); assert.equal(current.name, 'Current');
  library.desktop.listPublicLibrary = async () => {throw new Error('Offline');};
  await library.loadPublic({refresh: true});
  assert.strictEqual(library.itemFor('fan'), current); assert.equal(library.publicState, 'ready'); assert.equal(library.publicError, 'Offline');
});

test('local listings retain folders in kind filters and update key and name lookups after replacement', () => {
  const entries = [{path: 'Characters', name: 'Characters', kind: 'folder'}, {path: 'Crowd.stkz', name: 'Crowd', kind: 'set'}, {path: 'Walk.stykmov', name: 'Walk', kind: 'movieclip'}];
  const library = owner({entries, filterValue: 'figure'});
  assert.deepEqual(library.visibleItems(), entries.slice(0, 2)); assert.strictEqual(library.itemFor('Crowd.stkz'), entries[1]);
  library.input.value = 'crowd'; assert.deepEqual(library.visibleItems(), [entries[1]]);
  const renamed = {path: 'People.stkz', name: 'People', kind: 'set'}; library.entries = [renamed];
  assert.equal(library.itemFor('Crowd.stkz'), null); assert.strictEqual(library.itemFor('People.stkz'), renamed);
  assert.deepEqual(library.visibleItems(), []); library.input.value = 'people'; assert.deepEqual(library.visibleItems(), [renamed]);
});

test('search uses the interface language and refreshes cached case folding after a language change', async () => {
  const previous = interfaceLocalization.locale;
  const local = owner({entries: [{path: 'Istanbul.stkz', name: 'Istanbul', kind: 'figure'}], input: {value: 'ıstanbul'}});
  const community = owner({source: 'public', publicCatalog: {categories: [], items: [asset('city', 'Istanbul')]}, input: {value: 'ıstanbul'}});
  try {
    await interfaceLocalization.setLocale('en');
    assert.equal(local.visibleItems().length, 0); assert.equal(community.visibleItems().length, 0);
    await interfaceLocalization.setLocale('tr');
    assert.equal(local.visibleItems().length, 1); assert.equal(community.visibleItems().length, 1);
    await interfaceLocalization.setLocale('en');
    assert.equal(local.visibleItems().length, 0); assert.equal(community.visibleItems().length, 0);
  } finally { await interfaceLocalization.setLocale(previous); }
});

test('playback ticks do not sync the selection state of the panel (it reads the frame on show); other changes do at once', async () => {
  let syncs = 0;
  const library = owner({syncSelection: () => { syncs++; }});
  for (let tick = 0; tick < 5; tick++) library.editorChanged({detail: {kind: 'seek', tick}});
  assert.equal(syncs, 0, 'a tick waits for the playhead to rest');
  library.editorChanged({detail: {kind: 'edit'}});
  assert.equal(syncs, 1, 'an edit is shown at once');
  await new Promise(resolve => setTimeout(resolve, 400));
  assert.equal(syncs, 2, 'the playhead at rest syncs once');
});

test('a Pivot animation is handed to the app as the file it is, and nothing is placed in the scene', async () => {
  const opened = [], placed = [], said = [], file = new File([new Uint8Array([1])], 'Fight.piv');
  const library = owner({
    busy: false, hoverPreview: {stop() {}}, syncSelection() {}, say: text => said.push(text), pause() {}, finishEdit() {}, setTool() {},
    editor: {report: {}, tick: 0, activeLayerId: 'layer', importFigure: document => placed.push(document), getLayer: () => ({})},
    readAsset: async () => file, openProject: async (...values) => opened.push(values),
    // Decoded here, the project would lose the original file that opening it keeps (docs/asset-library.md).
    importer: {importFile: async () => assert.fail('the library decoded the animation itself')},
  });
  await library.insert({source: 'mine', path: 'Fight.piv', name: 'Fight', kind: 'animation'});
  assert.deepEqual(opened, [[file]]); assert.strictEqual(opened[0][0], file);
  assert.deepEqual(placed, []);
  assert.equal(said.at(-1), '', 'the "Inserting…" status does not linger once the tab is open');
  assert.equal(library.busy, false);
});

test('the Movieclips filter shows Pivot animations, and the Figures filter leaves them out', () => {
  const kinds = ['folder', 'figure', 'set', 'movieclip', 'animation'];
  const library = owner({entries: kinds.map(kind => ({kind, name: kind, path: kind}))});
  const shown = filter => { library.filterValue = filter; return library.visibleItems().map(item => item.kind); };
  assert.deepEqual(shown('all'), kinds);
  assert.deepEqual(shown('movieclip'), ['folder', 'movieclip', 'animation']);
  assert.deepEqual(shown('figure'), ['folder', 'figure', 'set']);
});
