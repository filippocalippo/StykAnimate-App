/**
 * The Library's Blocks source as data (docs/BLOCKS.md, "In the Library"), without a page: which entries it lists and
 * in what order, what Show and Search keep, and where each card sits in a grid of groups, so the view draws only the
 * rows in sight. Pure functions; the view (library-source.mjs) keeps their results while the catalogue, the filter
 * and the panel's width stay the same.
 */
/** The kinds in the Show select's order (after All), which is also the order of the groups. */
export const SHOW_KINDS = Object.freeze(['character', 'mob', 'item', 'block', 'ui']);
const KIND_RANK = Object.freeze(Object.fromEntries(SHOW_KINDS.map((kind, rank) => [kind, rank])));

/**
 * The two cards that need no game art. They open the Characters kind and are listed only while the characters have
 * registered what they do (card-kinds.mjs); a player by name only where the build can look one up.
 */
export const CHARACTER_CARDS = Object.freeze([
  Object.freeze({key: 'character/skin', kind: 'character', id: 'skin', card: true, nameKey: 'blocks.card.yourSkin', glyph: 'person', category: 'Characters'}),
  Object.freeze({key: 'character/player-name', kind: 'character', id: 'player-name', card: true, nameKey: 'blocks.card.playerName', glyph: 'search', category: 'Characters', needs: 'skinByName'}),
]);

/**
 * Whether a card shows its figure drawn as the stage draws it (box-pictures.mjs) rather than a flat picture: a mob, and Your
 * skin…, which shows the player a new character is (the game's default skin when the game is connected). Items, blocks and
 * interface pictures are flat and show their picture; Player name… names nobody yet.
 */
export const figureCard = entry => entry?.kind === 'mob' || entry?.key === CHARACTER_CARDS[0].key;

/**
 * The view a figure card shows its figure in, as a facing in degrees: an upright figure a quarter turn from the front, so
 * its face and a side read; a long animal (whose model says it is first seen from its side, `facing`) its side turned a
 * little toward the viewer, so its head, body and legs read and it fits the card's square.
 */
export const cardFacing = model => model?.facing ? CARD_VIEWS.long : CARD_VIEWS.upright;
export const CARD_VIEWS = Object.freeze({upright: 45, long: 45});

/** The character cards to list: none until the characters are registered; Player name… only where `can.skinByName`. */
export const characterCards = ({registered = false, can = {}} = {}) => registered ? CHARACTER_CARDS.filter(card => !card.needs || can[card.needs]) : [];

/**
 * Everything the source lists, in its order: the character cards, the mobs (the merged view's shapes), then the
 * catalogue's items, blocks and interface pictures, each kind in the catalogue's own order (category, then name).
 * The crack pictures (`effect`) are not listed: the Break effect uses them. `nameOf(id)` names a mob (the
 * catalogue's `displayName`, which the caller loads with the service, so the Library starts without it).
 */
export function libraryEntries({entries = [], shapes = []} = {}, {cards = [], nameOf = id => id} = {}) {
  const listed = [...cards];
  for (const shape of shapes) listed.push({key: `mob/${shape.id}`, kind: 'mob', id: shape.id, name: nameOf(shape.id), category: 'Mobs', pack: shape.pack});
  for (const entry of entries) if (entry.kind in KIND_RANK && entry.kind !== 'mob' && entry.kind !== 'character') listed.push(entry);
  // A stable sort keeps the catalogue's order within a kind.
  return listed.map((entry, index) => [entry, index]).sort(([a, i], [b, j]) => (KIND_RANK[a.kind] - KIND_RANK[b.kind]) || i - j).map(([entry]) => entry);
}

/** The kinds `entries` hold, in the Show select's order: Show offers only these. */
export function kindsIn(entries) {
  const present = new Set(entries.map(entry => entry.kind));
  return SHOW_KINDS.filter(kind => present.has(kind));
}

/**
 * What Search reads of each entry, lower-cased in `locale`: `words(entry)` gives the words a person sees (its name,
 * its group), and the id is added so `oak_planks` finds Oak Planks. One string per entry, in the entries' order.
 */
export function searchIndex(entries, {words, locale}) {
  return entries.map(entry => `${words(entry)} ${entry.id ?? ''}`.toLocaleLowerCase(locale));
}

/**
 * The entries Show and Search keep: those of `kind` ('all' for every kind) whose words hold every word of `query`, in
 * any order ("planks oak" finds Oak Planks). `index` is searchIndex's answer for the same entries and locale.
 */
export function filterEntries(entries, index, {kind = 'all', query = '', locale} = {}) {
  const needles = String(query).trim().toLocaleLowerCase(locale).split(/\s+/).filter(Boolean);
  const kept = [];
  for (let i = 0; i < entries.length; i++) {
    const entry = entries[i];
    if (kind !== 'all' && entry.kind !== kind) continue;
    if (needles.length && !needles.every(needle => index[i].includes(needle))) continue;
    kept.push(entry);
  }
  return kept;
}

/** The group an entry is listed under: its kind and its category (blocks and items have several). */
export const groupOf = entry => ({kind: entry.kind, category: entry.kind === 'block' || entry.kind === 'item' ? entry.category ?? '' : ''});
const groupId = entry => { const group = groupOf(entry); return `${group.kind}:${group.category}`; };

/**
 * Where everything sits: a label row over each group, then rows of `columns` cards. Rows are `{type: 'label', top,
 * height, group, count}` or `{type: 'cards', top, height, entries}`; `tops` are their tops in order and `height` the
 * whole list's. `place` maps an entry's key to its row, column and index, for the arrow keys and the options' places;
 * `order` is `entries`.
 */
export function layoutRows(entries, {columns, cardHeight, labelHeight, rowGap = 0, groupGap = 0}) {
  const rows = [], place = new Map();
  let y = 0, current = null, label = null, cards = null;
  for (const [index, entry] of entries.entries()) {
    const id = groupId(entry);
    if (id !== current) {
      if (rows.length) y += groupGap;
      label = {type: 'label', top: y, height: labelHeight, group: groupOf(entry), count: 0};
      rows.push(label); y += labelHeight;
      current = id; cards = null;
    }
    if (!cards || cards.entries.length === columns) {
      if (cards) y += rowGap;
      cards = {type: 'cards', top: y, height: cardHeight, entries: []};
      rows.push(cards); y += cardHeight;
    }
    place.set(entry.key, {row: rows.length - 1, column: cards.entries.length, index});
    cards.entries.push(entry);
    label.count++;
  }
  return {rows, tops: rows.map(row => row.top), height: y, place, columns, order: entries};
}

/** The rows of cards nearest `row` going `step` (+1 down, -1 up), skipping labels; null at an end. */
function cardRow(rows, row, step) {
  for (let i = row + step; i >= 0 && i < rows.length; i += step) if (rows[i].type === 'cards') return i;
  return null;
}

/**
 * The key an arrow key, Home, End, Page Up or Page Down moves to from `key` in `layout`. Left and right go along the
 * reading order (over a group's edge too); up and down to the same column of the row above or below, or the last
 * card of a shorter row; a page is `page` rows of cards. The first card when `key` is not listed.
 */
export function neighbourKey(layout, key, move, {page = 4} = {}) {
  const order = layout.order;
  if (!order.length) return null;
  const at = layout.place.get(key);
  if (!at) return order[0].key;
  const index = order.findIndex(entry => entry.key === key);
  if (move === 'Home') return order[0].key;
  if (move === 'End') return order.at(-1).key;
  if (move === 'ArrowLeft') return order[Math.max(0, index - 1)].key;
  if (move === 'ArrowRight') return order[Math.min(order.length - 1, index + 1)].key;
  const step = move === 'ArrowUp' || move === 'PageUp' ? -1 : move === 'ArrowDown' || move === 'PageDown' ? 1 : 0;
  if (!step) return key;
  let row = at.row;
  for (let n = move.startsWith('Page') ? page : 1; n > 0; n--) {
    const next = cardRow(layout.rows, row, step);
    if (next === null) break;
    row = next;
  }
  if (row === at.row) return move.startsWith('Page') ? (step < 0 ? order[0].key : order.at(-1).key) : key;
  const target = layout.rows[row].entries;
  return target[Math.min(at.column, target.length - 1)].key;
}
