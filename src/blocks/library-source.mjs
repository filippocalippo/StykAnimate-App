/**
 * The Library's third source, Blocks (docs/BLOCKS.md, "In the Library"; docs/asset-library.md): the characters, mobs,
 * items, blocks and interface pictures of the game art a person connected, listed from the game-art service's merged
 * catalogue (src/game-art/service.mjs) without opening a picture but each pack's one atlas.
 *
 * The Library panel (src/user-library.mjs) keeps the head (the source switch, Search, Show and its ⋯), the location
 * row and the foot; this view owns what is under them while Blocks is chosen:
 *
 *   - one listbox with one tab stop (aria-activedescendant), cards grouped under their category's label;
 *   - only the rows in sight exist (src/ui/virtual-window.mjs), so 2,000 entries cost a few dozen elements;
 *   - a card's picture is its cell of its pack's atlas, as a background at a whole number of device pixels per texel,
 *     never smoothed; a mob's, and the player's of Your skin…, is the figure itself as the stage draws it, made by the
 *     engine's preview worker for the cards in the window only and kept (box-pictures.mjs);
 *   - what a card does is its kind's (card-kinds.mjs); a kind nobody registered is selectable and quiet;
 *   - with nothing connected, one calm card says what this is and offers Connect game art… (game-art-dialog.mjs).
 */
import {icon} from '../icons.mjs';
import {localizedAttribute, localizedMarkup, localizedText, messageHTML} from '../localization-bindings.mjs';
import {interfaceLocalization, t as interfaceText} from '../localization.mjs';
import {setAttr, setFlag, setHidden, setText} from '../ui/dom-write.mjs';
import {openMenu} from '../ui/ui-menu.mjs';
import {rowsWindow, scrollToShow} from '../ui/virtual-window.mjs';
import {gameArt, openBlocksSettings} from './app-context.mjs';
import {boxPictures, madeDocument, picturePixels} from './box-pictures.mjs';
import {activateCard, canActivate, cardKind, cardMenu, dragCard, onCardKindsChanged} from './card-kinds.mjs';
import {connection} from './connection.mjs';
import {openConnectDialog} from './game-art-dialog.mjs';
import {CHARACTER_CARDS, cardFacing, characterCards, figureCard, filterEntries, groupOf, kindsIn, layoutRows, libraryEntries, neighbourKey, searchIndex} from './library-list.mjs';

const MIN_CARD = 64, GAP_X = 8, GAP_Y = 12, NAME = 34, LABEL = 32, GROUP_GAP = 4, OVERSCAN = 320, SKELETONS = 6, SPRITES = 64;
/**
 * The figure pictures of mob and character cards: the last 96 kept as bitmaps (more than a window of cards holds; at most
 * some 13 MB on a screen of two pixels a point), two made at a time; each fills the thumbnail with a tenth of it as margin
 * all round. A card draws a kept bitmap into a canvas of its own: turning it into an image address would read it back from
 * the graphics card and encode it, 30 to 140 ms on the interface thread each (measured in the desktop app, 2026-11-15). None
 * is started while the list scrolls, and for `rest` ms after.
 */
const FIGURES = Object.freeze({kept: 96, lanes: 2, margin: 0.1, rest: 150});
const SHOW_KEYS = Object.freeze({character: 'blocks.show.characters', mob: 'blocks.show.mobs', item: 'blocks.show.items', block: 'blocks.show.blocks', ui: 'blocks.show.interface'});
const CATEGORY_KEYS = Object.freeze({
  Building: 'building', Natural: 'natural', Wood: 'wood', Stone: 'stone', Ores: 'ores', Plants: 'plants', Coloured: 'coloured', Light: 'light',
  Redstone: 'redstone', Liquids: 'liquids', Tools: 'tools', Weapons: 'weapons', Food: 'food', Materials: 'materials', Other: 'otherItems',
});
const KIND_GROUP_KEYS = Object.freeze({ui: 'blocks.category.interface', mob: 'blocks.category.mobs', character: 'blocks.category.characters'});
const esc = value => String(value ?? '').replace(/[&<>"']/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'}[c]));

/** The words of a group's label: its category for blocks and items, its kind for the rest. */
export function groupLabel(group) {
  if (KIND_GROUP_KEYS[group.kind]) return interfaceText(KIND_GROUP_KEYS[group.kind]);
  const key = CATEGORY_KEYS[group.category];
  return key ? interfaceText(`blocks.category.${key}`) : group.category;
}
const entryName = entry => entry.card ? interfaceText(entry.nameKey) : entry.name;
/**
 * Draws `bitmap` into a card's canvas, `pixels` square (the size its pictures are made at), or clears it when there is none.
 * The canvas keeps its size from card to card: a new size reallocates it.
 */
function paintFigure(canvas, bitmap, pixels) {
  if (canvas.width !== pixels || canvas.height !== pixels) { canvas.width = pixels; canvas.height = pixels; }
  const context = canvas.getContext('2d');
  context.imageSmoothingEnabled = false;
  context.clearRect(0, 0, pixels, pixels);
  if (bitmap) context.drawImage(bitmap, 0, 0, pixels, pixels);
}
/** Shows or hides an element, writing only a change. */
const show = (element, visible) => { const display = visible ? '' : 'none'; if (element.style.display !== display) element.style.display = display; };

export class BlocksLibrarySource {
  constructor(library) {
    this.library = library;
    const doc = library.container.ownerDocument;
    this.view = doc.createElement('div');
    this.view.className = 'blocks-view';
    localizedMarkup(this.view, `<div class="blocks-grid" role="listbox" tabindex="0"><div class="blocks-rows"></div></div><div class="blocks-state ui-empty" hidden></div>`);
    library.content.append(this.view);
    this.grid = this.view.querySelector('.blocks-grid'); this.rows = this.view.querySelector('.blocks-rows'); this.stateBox = this.view.querySelector('.blocks-state');
    localizedAttribute(this.grid, 'aria-label', 'blocks.listLabel');
    // Where you are: the packs in use (the top one, and how many more), beside the count. The not-official line ends the
    // list: it is with the art, and costs the short panel no room at rest.
    this.origin = doc.createElement('span'); this.origin.className = 'blocks-origin';
    localizedMarkup(this.origin, `${icon('tiles')}<span></span>`);
    library.container.querySelector('.library-count')?.before(this.origin);
    this.notice = doc.createElement('p'); this.notice.className = 'blocks-notice';
    localizedText(this.notice, 'blocks.notOfficial');
    this.view.append(this.notice);

    this.active = false; this.service = null; this.status = null; this.catalogue = null; this.loading = null; this.stale = true; this.failure = null;
    this.entries = []; this.byKey = new Map(); this.index = null; this.indexLocale = null; this.filtered = []; this.layout = null;
    this.kind = 'all'; this.otherKind = 'all'; this.otherOptions = null; this.selected = null; this.ids = new Map();
    this.cards = []; this.labels = []; this.span = '';
    // The grid's width, the view's height and the grid's top in the scrolled content, kept by a ResizeObserver so a
    // keystroke or a scroll never makes the page lay out before it is drawn.
    this.geometry = {width: 0, viewHeight: 0, offset: 0};
    this.card = 0; this.frame = 0; this.atlases = new Map(); this.sprites = new Map(); this.revision = 0;
    this.figures = boxPictures({kept: FIGURES.kept, lanes: FIGURES.lanes, pixels: true}); this.defaultSkin = 'plain';
    this.timings = {};

    // While the list moves, no figure picture is started (box-pictures.mjs, pause): those in sight are made once it rests.
    library.content.addEventListener('scroll', () => { this.figures.pause(FIGURES.rest); this.schedule(); }, {passive: true});
    const sizes = new ResizeObserver(() => {
      const width = this.geometry.width;
      this.measure();
      if (!this.active) return;
      if (this.geometry.width !== width) this.render(); else this.schedule();
    });
    sizes.observe(this.grid); sizes.observe(library.content);
    this.grid.addEventListener('click', event => this.click(event));
    this.grid.addEventListener('dblclick', event => { const entry = this.entryAt(event.target); if (entry && !event.target.closest('button')) void this.activate(entry); });
    this.grid.addEventListener('keydown', event => this.key(event));
    this.stateBox.addEventListener('click', event => this.stateAction(event));
    interfaceLocalization.subscribe?.(() => { this.index = null; if (this.active) this.render(); });
    onCardKindsChanged(() => { if (this.catalogue || this.status) this.rebuild(); });
    connection.showLibrary = () => { library.showView('library'); void library.run(() => library.setSource('blocks')); };
    connection.showsLibrary = () => Boolean(library.visible && this.active);
  }

  // ---- The source ----
  /** The Library chose Blocks (true) or another source. Show keeps its own choice for each. */
  setActive(active) {
    if (active === this.active) return;
    this.active = active;
    const select = this.library.kindSelect;
    if (active) {
      this.otherKind = this.library.filterValue; this.otherOptions = [...select.options];
      this.library.filterValue = this.kind;
      this.kindOptions();
    } else {
      this.kind = this.library.filterValue;
      select.replaceChildren(...this.otherOptions); this.library.filterValue = this.otherKind; select.value = this.otherKind;
      this.view.hidden = true;
    }
  }
  /** Reads the store's packs and the merged catalogue (once, then again only after the store changed). */
  load({force = false} = {}) {
    if (!this.active) return Promise.resolve();
    if (this.loading) return this.loading;
    if (!this.stale && !force) { this.render(); return Promise.resolve(); }
    const started = performance.now(), first = !this.status;
    if (first) this.show('loading');
    this.loading = (async () => {
      try {
        const service = this.service ??= await gameArt();
        // Names made from ids, as the catalogue makes them; loaded with the service, after the app has started.
        this.nameOf ??= (await import('../game-art/catalog.mjs')).displayName;
        if (!this.listening) { this.listening = true; service.on('changed', () => { this.stale = true; if (this.active) void this.load(); }); }
        this.stale = false;
        const status = await service.status();
        const catalogue = status.packs.length ? await service.catalogue() : null;
        await this.prepareAtlases(service, catalogue);
        // The figure pictures go with the game art they were made from: a pack added, moved or removed may change any of them.
        if (catalogue !== this.catalogue) this.figures.forget();
        this.defaultSkin = catalogue ? (await service.skins?.().catch(() => []))?.find(skin => skin.default)?.picture ?? 'plain' : 'plain';
        this.status = status; this.catalogue = catalogue; this.failure = null;
        this.timings.load = Math.round(performance.now() - started);
      } catch (error) {
        // Shown with Game art…; the next time the panel shows, it is read again.
        this.failure = error; this.stale = true;
      } finally {
        this.loading = null;
      }
      this.rebuild();
      if (first) this.timings.firstPaint = Math.round(performance.now() - started);
      // A change the store reported while this read was under way (a worker that writes a pack announces it before the connection
      // ends) is read now: this read may have seen the store before it, and the change's own call found a read running.
      if (this.stale && this.active && !this.failure) void this.load();
    })();
    return this.loading;
  }
  /** Each pack's atlas as a URL the cards draw from: made once while the pack is in the store, released with it (all of
   * them, and the interface pictures, when no pack is left: `catalogue` null). */
  async prepareAtlases(service, catalogue) {
    const keep = new Set();
    for (const pack of catalogue?.packs ?? []) {
      if (!pack.atlas) continue;
      const id = `${pack.id}/${pack.atlas.picture}`;
      keep.add(id);
      if (this.atlases.has(id)) continue;
      const {description, bytes} = await service.atlas(pack.id, {as: 'bytes'});
      this.atlases.set(id, {pack: pack.id, description, url: URL.createObjectURL(new Blob([bytes], {type: 'image/png'}))});
    }
    for (const [id, atlas] of this.atlases) if (!keep.has(id)) { URL.revokeObjectURL(atlas.url); this.atlases.delete(id); }
    for (const [key, sprite] of this.sprites) if (!catalogue?.get(key)) { URL.revokeObjectURL(sprite.url); this.sprites.delete(key); }
  }
  atlasOf(packId) { for (const atlas of this.atlases.values()) if (atlas.pack === packId) return atlas; return null; }
  /** The entries, the Show choices and the location after a load or a new registration of a kind. */
  rebuild() {
    const cards = characterCards({registered: cardKind('character').registered, can: this.status?.can ?? {}});
    this.entries = this.catalogue ? libraryEntries(this.catalogue, {cards, nameOf: this.nameOf ?? undefined}) : [];
    this.byKey = new Map(this.entries.map(entry => [entry.key, entry]));
    this.index = null; this.revision++;
    if (this.selected && !this.byKey.has(this.selected)) this.selected = null;
    if (this.active) { this.kindOptions(); this.render(); }
  }
  kindOptions() {
    const select = this.library.kindSelect, kinds = kindsIn(this.entries), doc = select.ownerDocument;
    if (this.library.filterValue !== 'all' && !kinds.includes(this.library.filterValue)) this.library.filterValue = 'all';
    const options = [['all', 'userLibrary.all'], ...kinds.map(kind => [kind, SHOW_KEYS[kind]])].map(([value, key]) => {
      const option = doc.createElement('option'); option.value = value; localizedText(option, key); return option;
    });
    select.replaceChildren(...options);
    select.value = this.library.filterValue;
  }

  // ---- Showing ----
  /** One of the states that are not cards: 'loading', 'empty' (nothing connected), 'failed', 'none' (no matches), or 'cards'. */
  show(state) {
    // Written only when they change: typing in Search shows 'cards' again and again.
    setHidden(this.view, false);
    setAttr(this.library.container, 'data-blocks-state', state);
    setHidden(this.stateBox, state === 'cards' || state === 'loading');
    if (state === 'loading') {
      setHidden(this.grid, false); this.grid.setAttribute('aria-busy', 'true'); this.forget(); this.layout = null;
      const skeleton = '<div class="library-card is-skeleton" aria-hidden="true"><div class="library-thumbnail"></div><div class="library-card-info"><span class="library-name"></span></div></div>';
      this.rows.style.blockSize = ''; this.rows.className = 'blocks-rows blocks-skeletons';
      this.rows.innerHTML = skeleton.repeat(SKELETONS);
      this.library.renderLocation(0);
      return;
    }
    // The loading cards leave with the loading state, whatever comes next.
    if (this.rows.classList.contains('blocks-skeletons')) { this.forget(); setAttr(this.rows, 'class', 'blocks-rows'); }
    setAttr(this.grid, 'aria-busy', null);
    setHidden(this.grid, state !== 'cards');
    if (state === 'cards') return;
    // A search without matches keeps the pool for the next keystroke; nothing connected, or a failure, lets it go.
    if (state !== 'none') this.forget();
    const button = (key, data, variant = 'outline') => `<button type="button" class="ui-button" data-variant="${variant}" data-size="sm" ${data}>${messageHTML(key)}</button>`;
    if (state === 'empty') {
      const skin = cardKind('character').registered ? button('blocks.empty.skin', 'data-blocks-skin', 'ghost') : '';
      localizedMarkup(this.stateBox, `<span class="blocks-empty-art" aria-hidden="true">${icon('tiles')}</span><p class="ui-empty-text">${messageHTML('blocks.empty.line')}</p><div class="ui-empty-actions">${button('blocks.empty.connect', 'data-blocks-connect')}${skin}</div><p class="blocks-fineprint">${messageHTML('blocks.notOfficial')}</p>`);
    } else if (state === 'failed') {
      const reason = this.failure?.messageKey ? messageHTML(this.failure.messageKey, this.failure.messageParams ?? {}) : esc(this.failure?.message ?? '');
      localizedMarkup(this.stateBox, `<h3 class="ui-empty-title">${messageHTML('blocks.unreadable')}</h3><p class="ui-empty-text">${reason}</p><div class="ui-empty-actions">${button('blocks.gameArt', 'data-blocks-settings')}</div>`);
    } else {
      localizedMarkup(this.stateBox, `<h3 class="ui-empty-title">${messageHTML('blocks.noMatches')}</h3><div class="ui-empty-actions">${button('userLibrary.clearSearch', 'data-blocks-clear', 'ghost')}</div>`);
    }
  }
  /** The Library's render while Blocks is chosen: Search and Show changed, or the panel's width, or the entries. */
  render() {
    if (!this.active) return;
    if (!this.status && !this.failure) return this.show('loading');
    this.renderOrigin();
    if (this.failure) { this.library.renderLocation(0); return this.show('failed'); }
    if (!this.status.packs.length) { this.library.renderLocation(0); return this.show('empty'); }
    // Everything this reads of the page is read before anything is written: no layout is forced.
    const started = performance.now(), locale = interfaceLocalization.locale, scrollTop = this.library.content.scrollTop;
    if (!this.geometry.width) this.measure();
    if (!this.index || this.indexLocale !== locale) {
      this.index = searchIndex(this.entries, {words: entry => `${entryName(entry)} ${groupLabel(groupOf(entry))}`, locale});
      this.indexLocale = locale;
    }
    this.filtered = filterEntries(this.entries, this.index, {kind: this.library.filterValue, query: this.library.input.value, locale});
    this.library.renderLocation(this.filtered.length);
    if (!this.filtered.length) return this.show(this.entries.length ? 'none' : 'empty');
    this.show('cards');
    // A panel that is not laid out yet (another tab is in front) is drawn when it is: the grid's size changes then.
    const width = this.geometry.width;
    if (width < MIN_CARD * 2) { this.layout = null; this.forget(); return; }
    const columns = Math.max(2, Math.floor((width + GAP_X) / (MIN_CARD + GAP_X)));
    this.card = Math.floor((width - GAP_X * (columns - 1)) / columns);
    this.layout = layoutRows(this.filtered, {columns, cardHeight: this.card + NAME, labelHeight: LABEL, rowGap: GAP_Y, groupGap: GROUP_GAP});
    this.rows.style.blockSize = `${this.layout.height}px`;
    this.rows.style.setProperty('--blocks-card', `${this.card}px`);
    this.rtl = this.library.container.ownerDocument.documentElement.dir === 'rtl';
    this.revision++;
    this.paint(scrollTop);
    this.timings.render = Math.round((performance.now() - started) * 10) / 10;
  }
  /** Reads the sizes; in the ResizeObserver's callback the page is laid out already, so this costs nothing there. */
  measure() {
    const content = this.library.content;
    this.geometry.width = this.grid.clientWidth;
    this.geometry.viewHeight = content.clientHeight;
    this.geometry.offset = this.grid.getBoundingClientRect().top - content.getBoundingClientRect().top + content.scrollTop;
  }
  /** Drops every drawn card: the next paint makes them again (after the loading state, which uses the same box). */
  forget() { this.rows.replaceChildren(); this.cards = []; this.labels = []; this.span = ''; }
  renderOrigin() {
    const packs = this.status?.packs ?? [];
    setHidden(this.origin, !packs.length);
    if (!packs.length) return;
    const label = this.origin.querySelector('span');
    if (packs.length > 1) localizedText(label, 'blocks.origin.more', {label: packs[0].label, count: packs.length - 1}); else setText(label, packs[0].label);
  }
  schedule() {
    if (!this.active || !this.layout || this.frame) return;
    this.frame = requestAnimationFrame(() => { this.frame = 0; this.paint(this.library.content.scrollTop); });
  }
  /**
   * Draws the rows in sight and a margin around them, into a pool of cards and labels that only grows: a card that
   * scrolls out is given the entry that scrolls in, by rewriting its attributes, its text and its picture. Scrolling
   * and typing therefore insert no element. (An insertion makes the browser re-check every :has() rule of the app's
   * stylesheets and restyle much of the window, a few milliseconds a time; see docs/BLOCKS.md.) Each option says its
   * place in the whole list (aria-posinset), since the pool's order is not the reading order.
   * `scrollTop` is read by the caller before it wrote anything.
   */
  paint(scrollTop = this.library.content.scrollTop) {
    if (!this.layout) return;
    const {start, end} = rowsWindow({...this.layout, scrollTop: scrollTop - this.geometry.offset, viewHeight: this.geometry.viewHeight || 600, overscan: OVERSCAN});
    const span = `${this.revision}:${start}:${end}`;
    if (span === this.span) return;
    this.span = span;
    const started = performance.now();
    // A card keeps its entry while the entry stays in the window, so a scroll step rewrites only the row that came in.
    const wanted = new Set();
    for (let i = start; i < end; i++) if (this.layout.rows[i].type === 'cards') for (const entry of this.layout.rows[i].entries) wanted.add(entry.key);
    const held = new Map(), free = [];
    for (const card of this.cards) {
      const key = card.dataset.blocksKey;
      if (key && wanted.has(key) && card.dataset.revision === String(this.revision) && !held.has(key)) held.set(key, card); else free.push(card);
    }
    let labels = 0;
    for (let i = start; i < end; i++) {
      const row = this.layout.rows[i];
      if (row.type === 'label') this.placeLabel(this.labels[labels] ?? this.make('label'), labels++, row);
      else row.entries.forEach((entry, column) => this.placeCard(held.get(entry.key) ?? free.pop() ?? this.make('card'), entry, row.top, column));
    }
    for (const card of free) this.park(card);
    for (let i = labels; i < this.labels.length; i++) this.park(this.labels[i]);
    this.markSelection();
    this.timings.paint = Math.round((performance.now() - started) * 10) / 10;
  }
  /** A new card or label for the pool, in the shape every one keeps. */
  make(kind) {
    const doc = this.rows.ownerDocument, element = doc.createElement('div');
    if (kind === 'label') {
      element.className = 'blocks-label'; element.setAttribute('role', 'presentation');
      element.innerHTML = '<span> </span><span class="blocks-label-count"> </span>';
      this.labels.push(element);
    } else {
      element.className = 'library-card blocks-card'; element.setAttribute('role', 'option');
      element.innerHTML = `<div class="library-thumbnail blocks-thumbnail"><span class="blocks-picture"></span><canvas class="blocks-picture blocks-figure" width="1" height="1" style="display: none"></canvas><span class="blocks-glyph"></span></div><div class="library-card-info"><span class="library-name"> </span></div><button type="button" class="library-more" tabindex="-1" aria-haspopup="menu">${icon('more')}</button>`;
      this.cards.push(element);
    }
    this.rows.append(element);
    return element;
  }
  /** Out of sight and out of the list: a parked card names nothing, so no id is ever held twice. */
  park(element) {
    if (element.style.display !== 'none') element.style.display = 'none';
    if (element.dataset.blocksKey) { delete element.dataset.blocksKey; element.removeAttribute('id'); element.removeAttribute('aria-posinset'); }
  }
  place(element, x, y) {
    // Right-to-left languages read the grid from the right: the cards start at the inline start and move toward the end.
    const translate = `${this.rtl ? -x : x}px ${y}px`;
    if (element.style.translate !== translate) element.style.translate = translate;
    if (element.style.display) element.style.display = '';
  }
  placeLabel(element, n, row) {
    this.place(element, 0, row.top);
    setText(element.firstChild, groupLabel(row.group));
    setText(element.lastChild, row.count.toLocaleString(interfaceLocalization.locale));
  }
  idOf(key) { if (!this.ids.has(key)) this.ids.set(key, `blocks-card-${this.ids.size + 1}`); return this.ids.get(key); }
  /** Gives a pooled card `entry`: its place, words and picture; what it already shows is not written again. */
  placeCard(card, entry, top, column) {
    this.place(card, column * (this.card + GAP_X), top);
    if (card.dataset.blocksKey === entry.key && card.dataset.revision === String(this.revision)) return;
    const name = entryName(entry), group = groupLabel(groupOf(entry)), at = this.layout.place.get(entry.key);
    setAttr(card, 'data-blocks-key', entry.key);
    card.dataset.revision = String(this.revision);
    setAttr(card, 'id', this.idOf(entry.key));
    setAttr(card, 'aria-label', interfaceText('blocks.cardLabel', {name, group}));
    setAttr(card, 'aria-posinset', String(at.index + 1));
    setAttr(card, 'aria-setsize', String(this.layout.order.length));
    setAttr(card, 'title', entry.card ? name : `${name} · ${group}`);
    setFlag(card, 'is-live', canActivate(entry) || typeof cardKind(entry.kind).drag === 'function');
    setText(card.querySelector('.library-name'), name);
    const more = card.querySelector('.library-more'), offers = cardMenu(entry, this.context()).length > 0;
    more.style.display = offers ? '' : 'none';
    if (offers) setAttr(more, 'aria-label', interfaceText('userLibrary.actionsFor', {name}));
    this.picture(card, entry);
  }
  /** The card's picture: the figure itself for a mob or a player; its atlas cell at a whole number of device pixels per
   * texel; a sprite read on its own; else a glyph. */
  picture(card, entry) {
    const picture = card.querySelector('.blocks-picture'), glyph = card.querySelector('.blocks-glyph');
    const ratio = globalThis.devicePixelRatio || 1, room = this.card * 0.74;
    const atlas = entry.atlas !== undefined ? this.atlasOf(entry.pack) : null;
    picture.removeAttribute('data-smooth');
    const figure = figureCard(entry);
    show(card.querySelector('.blocks-figure'), figure);
    if (figure) { show(picture, false); this.figure(card, entry); }
    else if (atlas) {
      const {cell, columns, width, height} = atlas.description;
      const texel = Math.max(1, Math.floor(room * ratio / cell)) / ratio, size = cell * texel;
      const x = (entry.atlas % columns) * cell * texel, y = Math.floor(entry.atlas / columns) * cell * texel;
      Object.assign(picture.style, {inlineSize: `${size}px`, blockSize: `${size}px`, backgroundImage: `url(${atlas.url})`, backgroundSize: `${width * texel}px ${height * texel}px`, backgroundPosition: `${-x}px ${-y}px`});
      show(picture, true); show(glyph, false);
    } else if (entry.picture && entry.width && entry.height) {
      const fit = Math.min(room / entry.width, room / entry.height) * ratio, texel = (fit >= 1 ? Math.floor(fit) : fit) / ratio;
      if (fit < 1) picture.setAttribute('data-smooth', '');
      Object.assign(picture.style, {inlineSize: `${entry.width * texel}px`, blockSize: `${entry.height * texel}px`, backgroundImage: '', backgroundSize: '100% 100%', backgroundPosition: '0 0'});
      show(picture, true); show(glyph, false);
      void this.sprite(card, entry);
    } else {
      this.glyph(glyph, entry);
      show(picture, false); show(glyph, true);
    }
  }
  /**
   * A figure's picture (a mob, or the player Your skin… adds): kept, it shows at once; else the thumbnail stays empty (the card
   * keeps its size and its name) until the engine has drawn it, asked only while the card shows the entry. Where the engine
   * draws no picture, the kind's glyph.
   */
  figure(card, entry) {
    const canvas = card.querySelector('.blocks-figure'), glyph = card.querySelector('.blocks-glyph'), size = this.card, key = this.figureKey(entry, size);
    show(glyph, false);
    const size2d = `${size}px`;
    if (canvas.style.inlineSize !== size2d) Object.assign(canvas.style, {inlineSize: size2d, blockSize: size2d});
    const kept = this.figures.kept(key);
    const pixels = picturePixels(size);
    paintFigure(canvas, kept, pixels);
    if (kept) return;
    const revision = card.dataset.revision, shows = () => card.dataset.blocksKey === entry.key && card.dataset.revision === revision;
    void this.figures.picture(key, () => this.figureDocument(entry), {size, margin: Math.round(size * FIGURES.margin), wanted: shows}).then(made => {
      if (!shows()) return;
      if (made) { paintFigure(canvas, made, pixels); return; }
      this.glyph(glyph, entry); show(canvas, false); show(glyph, true);
    });
  }
  /** What a figure's picture shows, as a key: the entry, the picture it wears (its pack's, or the default skin) and its size. */
  figureKey(entry, size) {
    if (entry.kind !== 'mob') return `${entry.key}|${this.defaultSkin}|${size}`;
    const full = this.catalogue?.get(entry.key);
    return `${entry.key}|${full?.pack ?? entry.pack}|${full?.picture ?? ''}|${size}`;
  }
  /** The document a figure card shows: the mob in its default look, or the player a new character is, as the stage adds them. */
  async figureDocument(entry) {
    const service = this.service, editor = this.library.editor;
    if (!service || typeof editor?.boxFigureRecord !== 'function') return null;
    const made = entry.kind === 'mob' ? await service.character(this.catalogue?.get(entry.key) ?? entry) : await service.playerCharacter('default');
    return madeDocument(editor, made, {facing: cardFacing(made.model)});
  }
  glyph(glyph, entry) {
    const name = entry.glyph ?? (entry.kind === 'mob' ? 'person' : 'tiles');
    if (glyph.dataset.glyph !== name) { glyph.dataset.glyph = name; glyph.innerHTML = icon(name); }
  }
  /** A picture that is not in an atlas (the interface's): read once, kept for the 64 seen last. */
  async sprite(card, entry) {
    const key = entry.key;
    let sprite = this.sprites.get(key);
    if (!sprite) {
      if (!this.service) return;
      try { sprite = {url: URL.createObjectURL(new Blob([await this.service.picture(entry)], {type: 'image/png'}))}; } catch { return; }
      if (this.sprites.has(key)) URL.revokeObjectURL(sprite.url); else this.sprites.set(key, sprite);
      sprite = this.sprites.get(key);
      while (this.sprites.size > SPRITES) { const [oldest, old] = this.sprites.entries().next().value; URL.revokeObjectURL(old.url); this.sprites.delete(oldest); }
    }
    // The card may show another entry by now.
    if (card.dataset.blocksKey === key) card.querySelector('.blocks-picture').style.backgroundImage = `url(${sprite.url})`;
  }

  // ---- Choosing ----
  context() { return {service: this.service, library: this.library}; }
  entryAt(target) { const card = target?.closest?.('[data-blocks-key]'); return card && this.grid.contains(card) ? this.byKey.get(card.dataset.blocksKey) ?? null : null; }
  cardFor(key) { return key ? this.cards.find(card => card.dataset.blocksKey === key && card.style.display !== 'none') ?? null : null; }
  select(key, {reveal = false} = {}) {
    this.selected = key;
    if (reveal) this.reveal(key);
    this.markSelection();
  }
  markSelection() {
    for (const other of this.cards) { const on = other.dataset.blocksKey === this.selected && other.style.display !== 'none'; setFlag(other, 'selected', on); setAttr(other, 'aria-selected', String(on)); }
    const card = this.cardFor(this.selected);
    if (card) setAttr(this.grid, 'aria-activedescendant', card.id);
    else this.grid.removeAttribute('aria-activedescendant');
  }
  /** Scrolls the row of `key` into view, then draws it. */
  reveal(key) {
    const at = this.layout?.place.get(key);
    if (!at) return;
    const row = this.layout.rows[at.row], content = this.library.content, offset = this.geometry.offset;
    // A card at the top of its group brings its label along.
    const top = at.row > 0 && this.layout.rows[at.row - 1].type === 'label' ? this.layout.rows[at.row - 1].top : row.top;
    const next = scrollToShow({top: top + offset, height: row.top + row.height - top, scrollTop: content.scrollTop, viewHeight: this.geometry.viewHeight, margin: 4});
    if (next !== null) content.scrollTop = next;
    this.paint(next ?? content.scrollTop);
  }
  click(event) {
    const entry = this.entryAt(event.target);
    if (!entry) return;
    this.select(entry.key);
    this.grid.focus({preventScroll: true});
    const more = event.target.closest('.library-more');
    if (more) this.showMenu({anchor: more});
  }
  key(event) {
    const moves = ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'];
    if (moves.includes(event.key) && this.layout) {
      event.preventDefault();
      const page = Math.max(1, Math.floor(this.geometry.viewHeight / (this.card + NAME + GAP_Y)) - 1);
      const next = neighbourKey(this.layout, this.selected, event.key, {page});
      if (next) this.select(next, {reveal: true});
      return;
    }
    const entry = this.byKey.get(this.selected);
    if (event.key === 'Enter' && entry) { event.preventDefault(); if (!event.repeat) void this.activate(entry); return; }
    if (event.key === 'ContextMenu' || event.key === 'F10' && event.shiftKey) {
      event.preventDefault();
      const card = this.cardFor(this.selected), rect = (card ?? this.grid).getBoundingClientRect();
      this.showMenu({point: {x: rect.left, y: rect.bottom}});
    }
  }
  async activate(entry) {
    try { await activateCard(entry, this.context()); } catch (error) { this.library.say(error, true); }
  }
  /** What a drag of `card` carries (library-drag.mjs): its kind's asset, or null. */
  assetFor(card) { const entry = this.byKey.get(card?.dataset.blocksKey); return entry ? dragCard(entry, this.context()) : null; }
  stateAction(event) {
    const target = event.target.closest('button');
    if (!target) return;
    if (target.hasAttribute('data-blocks-connect')) void openConnectDialog().catch(error => this.library.say(error, true));
    else if (target.hasAttribute('data-blocks-skin')) void this.activate(CHARACTER_CARDS[0]);
    else if (target.hasAttribute('data-blocks-settings')) openBlocksSettings();
    else if (target.hasAttribute('data-blocks-clear')) { this.library.input.value = ''; this.library.setFilter('all'); this.library.input.focus(); }
  }

  // ---- Menus ----
  /**
   * The Library's ⋯ (`options`), a right-click (`target` and `point`) or Shift+F10: a card's menu when there is a card
   * whose kind offers rows, else the source's own: Game art… and the preview background.
   */
  showMenu({anchor = null, point = null, options = false, target = null} = {}) {
    this.library.closeMenu();
    // The ⋯ button and a right-click on empty space give the source's menu; a card gives its kind's rows, or nothing.
    const entry = options ? null : target ? this.entryAt(target) : this.byKey.get(this.selected) ?? null;
    if (entry) this.select(entry.key);
    if (!options && !target && !entry) return;
    const rows = entry ? cardMenu(entry, this.context()) : [];
    let label = 'userLibrary.libraryActions', items = rows;
    if (entry && !rows.length) return;
    if (!entry) {
      label = 'userLibrary.libraryOptions';
      items = [{label: interfaceText('blocks.gameArt'), labelKey: 'blocks.gameArt', icon: 'settings', run: () => openBlocksSettings()}, null, this.library.backgroundMenu()];
    }
    const invoker = entry ? this.grid : anchor ?? this.library.container.querySelector('[data-library-menu]');
    const menu = this.library.menu = openMenu({items, ...(anchor ? {anchor} : {point}), icon: name => icon(name), label: interfaceText(label), labelKey: label, invoker,
      onClose: () => { if (this.library.menu === menu) this.library.menu = null; }});
  }
}
