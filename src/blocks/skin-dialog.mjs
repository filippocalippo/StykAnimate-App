/**
 * A player from a skin (docs/BLOCKS.md, "Box figures"; docs/GAME-ART.md, "Player shapes and skins"): one small dialog from
 * the kit, opened by the Library's **Your skin…** and **Player name…** cards, the Add menu's **Character from skin…** and
 * a skin dropped on the stage.
 *
 * Choose a skin file or drop one (without one the preview shows the app's own plain skin, which Add character adds); the
 * arms (Classic │ Slim) are what the file shows until the person chooses; the preview is the character as the engine
 * draws it, and turns with the same dial Properties has. **Player name…** (where the build can look one up) asks for the
 * name and says that the typed name is sent to the game's service. A dropped picture that only looks like a skin can be
 * added as an ordinary picture instead (Add as picture).
 */
import {createDialog} from '../ui/ui-dialog.mjs';
import {icon} from '../icons.mjs';
import {localizedAttribute, localizedText, appendLocalized} from '../localization-bindings.mjs';
import {t as interfaceText} from '../localization.mjs';
import {appUI, blockEditGuard, gameArt} from './app-context.mjs';
import {dialMarkup, dialValueText, installDials, paintDial, viewDegrees} from './box-dial.mjs';
import {boxPicture, keptPicture, madeDocument} from './box-pictures.mjs';
import {failureMessage} from './connection.mjs';
import {openConnectDialog} from './game-art-dialog.mjs';

/** The preview's picture, in CSS pixels (its dial is larger). */
const PREVIEW = 112;
const SKIN_WIDTHS = new Set([64, 128, 192, 256, 320, 384, 448, 512, 576, 640, 704, 768, 832, 896, 960, 1024]);

/** Whether `file` is a PNG of a skin's size (64 × 64, the old 64 × 32, or a whole multiple), read from its header alone. */
export async function looksLikeSkin(file) {
  if (!file || !/\.png$/i.test(file.name ?? '') && file.type !== 'image/png') return false;
  const head = new Uint8Array(await file.slice(0, 24).arrayBuffer());
  const png = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a].every((byte, i) => head[i] === byte);
  if (!png || head.length < 24) return false;
  const view = new DataView(head.buffer), width = view.getUint32(16), height = view.getUint32(20);
  return SKIN_WIDTHS.has(width) && (height === width || height * 2 === width);
}

/** Asks for a skin file with the page's own chooser: the File, or null when the person closed it. */
export function chooseSkinFile() {
  const doc = globalThis.document, input = doc.createElement('input');
  input.type = 'file'; input.accept = '.png,image/png'; input.hidden = true;
  doc.body.append(input);
  return new Promise(resolve => {
    const done = () => { input.remove(); resolve(input.files?.[0] ?? null); };
    input.addEventListener('change', done, {once: true});
    input.addEventListener('cancel', done, {once: true});
    input.click();
  });
}

/** Whether a player model has slim arms. */
const slim = model => Math.abs(model.parts.find(part => part.id === 'rightArm')?.cubes?.[0]?.size?.[0] ?? 4) === 3;
/** A file's name without its extension: what the figure is called. */
const stem = name => String(name ?? '').replace(/\.[^.]+$/, '').trim().slice(0, 160);

let open = null;

/**
 * Opens the dialog (or brings the open one forward). `mode` 'file' or 'name'; `file` a skin to start from; `offerPicture`
 * adds Add as picture. `place(made, {name})` inserts the character (characters.mjs). Resolves 'character' when one was
 * added, 'picture' for Add as picture, 'cancel' otherwise.
 */
export async function openSkinDialog({app, place, mode = 'file', file = null, offerPicture = false}) {
  if (open) { open.focus(); return open.result; }
  const {editor} = app, current = blockEditGuard(editor), service = await gameArt(), doc = globalThis.document, ui = appUI();
  const byName = mode === 'name' && (await service.status()).can?.skinByName;
  if (!current()) return 'cancel';
  const element = (tag, className, key = null, params = {}) => {
    const node = doc.createElement(tag);
    if (className) node.className = className;
    if (key) localizedText(node, key, params);
    return node;
  };
  const button = (key, data, variant = 'outline') => {
    const node = element('button', 'ui-button', key);
    node.type = 'button'; node.dataset.variant = variant; node.dataset.size = 'sm'; node.setAttribute(data, '');
    return node;
  };

  // State: the skin file's bytes (or the player looked up), else one of the game's skins chosen (null: what a new player
  // wears, the game's default or the app's own), its name, the arms chosen, the character made of them and the view shown.
  let skin = null, game = null, name = interfaceText('blocksCharacters.player'), arms = null, made = null, index = 0, sequence = 0;

  const content = element('div', 'blocks-skin-body');
  const body = element('div', 'blocks-skin');
  const preview = element('div', 'blocks-skin-preview');
  preview.innerHTML = dialMarkup({id: 'blocks-skin-dial', name: interfaceText('blocksCharacters.previewTurn'), nameKey: 'blocksCharacters.previewTurn', index: 0, steps: 8, size: 'lg'});
  const dial = preview.firstElementChild;
  const side = element('div', 'blocks-skin-side');
  const status = element('span', 'blocks-skin-file');
  let nameInput = null, lookUp = null, lookedUp = null;
  const typedName = () => nameInput?.value.trim() ?? '';
  /** Whether the player shown is the one the field names. */
  const lookedUpNow = () => Boolean(skin) && lookedUp === typedName().toLowerCase();
  if (byName) {
    const field = element('label', 'ui-field blocks-skin-name');
    const label = element('span', 'ui-field-label', 'blocksCharacters.playerNameLabel');
    nameInput = element('input', 'ui-field-input');
    nameInput.maxLength = 16; nameInput.spellcheck = false; nameInput.autocomplete = 'off'; nameInput.autofocus = true;
    localizedAttribute(nameInput, 'aria-label', 'blocksCharacters.playerNameLabel');
    nameInput.addEventListener('input', () => sync());
    appendLocalized(field, label, nameInput);
    lookUp = button('blocksCharacters.lookUp', 'data-skin-look-up');
    const row = element('div', 'blocks-skin-row');
    appendLocalized(row, field, lookUp);
    appendLocalized(side, row, element('p', 'blocks-fineprint', 'blocksCharacters.nameIsSent'));
  } else {
    const choose = button('blocksCharacters.chooseSkinFile', 'data-skin-choose');
    appendLocalized(side, status, choose, element('p', 'blocks-fineprint', 'blocksCharacters.orDropASkin'));
  }
  const armsGroup = element('div', 'ui-segmented blocks-skin-arms');
  armsGroup.setAttribute('role', 'group'); armsGroup.dataset.size = 'sm';
  localizedAttribute(armsGroup, 'aria-label', 'blocksCharacters.arms');
  const armButtons = ['classic', 'slim'].map(value => {
    const item = element('button', 'ui-segmented-item');
    item.type = 'button'; item.dataset.skinArms = value;
    appendLocalized(item, element('span', 'ui-label', value === 'slim' ? 'blocksCharacters.slim' : 'blocksCharacters.classic'));
    appendLocalized(armsGroup, item);
    return item;
  });
  const armsRow = element('div', 'ui-row');
  appendLocalized(armsRow, element('span', 'ui-row-label', 'blocksCharacters.arms'), armsGroup);
  appendLocalized(side, armsRow);
  appendLocalized(body, preview, side);
  // The game's own skins under the rest (Your skin… only): a row of their faces, or, with no game connected, one line and
  // the Library's way to connect it.
  const games = element('div', 'blocks-skin-games');
  appendLocalized(content, body, ...(byName ? [] : [games]));

  const actions = [
    {label: interfaceText('common.cancel'), labelKey: 'common.cancel', cancel: true, variant: 'ghost', id: 'blocks-skin-cancel'},
    ...(offerPicture ? [{label: interfaceText('blocksCharacters.addAsPicture'), labelKey: 'blocksCharacters.addAsPicture', value: 'picture', variant: 'outline', id: 'blocks-skin-picture'}] : []),
    {label: interfaceText('blocksCharacters.addCharacter'), labelKey: 'blocksCharacters.addCharacter', value: 'character', variant: 'primary', id: 'blocks-skin-add'},
  ];
  const dialog = createDialog({
    size: 'sm', id: 'blocks-skin', className: 'blocks-skin-dialog', overlays: ui?.overlays ?? null, icon: glyph => icon(glyph), t: interfaceText,
    title: interfaceText(byName ? 'blocksCharacters.playerNameTitle' : 'blocksCharacters.yourSkinTitle'), titleKey: byName ? 'blocksCharacters.playerNameTitle' : 'blocksCharacters.yourSkinTitle',
    body: content, actions, typing: Boolean(byName),
    onSubmit: value => {
      if (value === 'picture') return undefined;
      // A name not looked up yet (Enter or Add character after typing one) is looked up, and the player added once found.
      if (byName && !lookedUpNow()) { if (typedName()) void lookUpName({add: true}); return false; }
      return add() ? undefined : false;
    },
  });
  const primary = dialog.element.querySelector('#blocks-skin-add');

  // ---- the character and its preview

  /** Says why something failed: the cause's own words, without what Electron puts before an error of the main process. */
  const say = error => { const words = failureMessage(error); dialog.setError(words.key ? {messageKey: words.key, messageParams: words.params} : words.text); };
  /** Places the character made; false (and the cause said) when it cannot be placed. */
  function add() {
    if (!made) return false;
    if (!current()) { dialog.close('cancel'); return false; }
    try { place(made, {name}); return true; }
    catch (error) { say(error); return false; }
  }
  const sync = () => {
    // A name can be added before it is looked up: Add character looks it up first.
    primary.disabled = byName ? !typedName() && !made : !made;
    for (const item of armButtons) item.setAttribute('aria-pressed', String(item.dataset.skinArms === (arms ?? (made && slim(made.model) ? 'slim' : 'classic'))));
    if (byName) return;
    localizedText(status, skin || made?.source.skin ? 'blocksCharacters.skinFile' : 'blocksCharacters.plainSkin', {name});
    for (const choice of games.querySelectorAll('[data-skin-game]')) choice.setAttribute('aria-pressed', String(!skin && made?.source.skin === choice.dataset.skinGame));
  };
  /**
   * The game's own skins, read again when the game art changes: a button a skin showing its face (the front of its head
   * and hat, cut from the game's picture by CSS at three pixels a texel), named after its file; the one a new player wears
   * first. With none, one line says that connecting the game brings them, with the Library's Connect game art….
   */
  const faces = [];
  let choices = [];
  async function showGameSkins() {
    const listed = await service.skins().catch(() => []);
    const urls = await Promise.all(listed.map(item => service.picture({pack: item.pack, picture: item.picture})
      .then(bytes => URL.createObjectURL(new Blob([bytes], {type: 'image/png'})), () => null)));
    for (const url of faces.splice(0)) URL.revokeObjectURL(url);
    faces.push(...urls.filter(Boolean));
    games.replaceChildren();
    if (!listed.length) {
      appendLocalized(games, element('p', 'blocks-fineprint', 'blocksCharacters.connectForSkins'), button('blocks.empty.connect', 'data-skin-connect', 'ghost'));
      return;
    }
    const group = element('div', 'blocks-skin-choices');
    group.setAttribute('role', 'group');
    localizedAttribute(group, 'aria-label', 'blocksCharacters.gameSkins');
    listed.forEach((item, at) => {
      const choice = element('button', 'blocks-skin-choice');
      choice.type = 'button'; choice.dataset.skinGame = item.key; choice.title = item.name; choice.setAttribute('aria-label', item.name);
      const face = element('span', 'blocks-skin-face');
      if (urls[at]) face.style.backgroundImage = `url(${urls[at]}), url(${urls[at]})`;
      appendLocalized(choice, face);
      appendLocalized(group, choice);
    });
    appendLocalized(games, element('span', 'ui-row-label', 'blocksCharacters.gameSkins'), group);
    choices = listed;
  }
  const pictureKey = () => made && `skin|${made.source.sha256}|${slim(made.model) ? 'slim' : 'classic'}|${index}`;
  function paint(extra = {}) {
    const key = pictureKey(), picture = key && keptPicture(key);
    paintDial(dial, {picture, ...extra});
    if (!key || picture) return;
    const shown = made;
    void boxPicture(key, () => madeDocument(editor, shown, {name, facing: viewDegrees(index, 8)}), {size: PREVIEW}).then(bitmap => { if (bitmap && pictureKey() === key) paintDial(dial, {picture: bitmap}); });
  }
  /** Makes the character of the skin and arms chosen; the newest call wins. */
  async function remake() {
    const ticket = ++sequence;
    dialog.setError('');
    try {
      const next = await service.playerCharacter(skin ?? game ?? 'default', {arms});
      if (ticket !== sequence) return;
      made = next;
      // Without a file, the player is named after the game's skin it wears (Steve), else "Player".
      if (!skin) name = next.source.skin ? next.name : interfaceText('blocksCharacters.player');
    } catch (error) {
      if (ticket !== sequence) return;
      made = null;
      say(error);
    }
    sync(); paint();
  }
  async function useFile(chosen) {
    if (!chosen) return;
    skin = new Uint8Array(await chosen.arrayBuffer());
    name = stem(chosen.name) || interfaceText('blocksCharacters.player');
    arms = null;
    await remake();
  }
  /**
   * Looks the typed name up and shows that player; with `add`, adds them once found and closes the dialog. A failure says
   * why and leaves the dialog open with the name as typed. The service answers a player's name in its own letter case
   * ("notch" is Notch), so what was looked up is remembered as typed, without case.
   */
  async function lookUpName({add: then = false} = {}) {
    const typed = typedName();
    if (!typed || dialog.element.getAttribute('aria-busy')) return;
    lookUp.disabled = true; dialog.setBusy(true); dialog.setError('');
    try {
      const found = await service.skinByName(typed);
      skin = new Uint8Array(found.bytes); name = found.name ?? typed; arms = found.slim ? 'slim' : 'classic'; lookedUp = typed.toLowerCase();
      await remake();
    } catch (error) {
      say(error);
    } finally { lookUp.disabled = false; dialog.setBusy(false); sync(); }
    if (then && made && lookedUpNow() && add()) dialog.close('character');
  }

  const stopDials = installDials(dialog.element, {
    paint: (_element, extra) => paint(extra),
    onBegin: () => {}, onEnd: () => {},
    onStep: (_element, next) => { index = next; dial.dataset.index = String(next); dial.setAttribute('aria-valuenow', String(next)); dial.setAttribute('aria-valuetext', dialValueText(next, 8)); paint(); },
  });
  dialog.element.addEventListener('click', event => {
    if (event.target.closest('[data-skin-choose]')) void chooseSkinFile().then(useFile).catch(app.fail);
    else if (event.target.closest('[data-skin-look-up]')) void lookUpName();
    else if (event.target.closest('[data-skin-connect]')) void openConnectDialog().catch(app.fail);
    const worn = event.target.closest('[data-skin-game]');
    if (worn) { skin = null; game = choices.find(item => item.key === worn.dataset.skinGame) ?? null; arms = null; void remake(); }
    const choice = event.target.closest('[data-skin-arms]');
    if (choice && made) { arms = choice.dataset.skinArms; void remake(); }
  });
  // Game art connected (or removed) while the dialog is open: its skins are offered, and a player not chosen yet wears the new default.
  const stopListening = byName ? () => {} : service.on?.('changed', () => { void showGameSkins().then(() => { if (!skin && !game) void remake(); }); }) ?? (() => {});
  // A skin dropped on the dialog is used; nothing else reaches the page's own drop handling.
  dialog.element.addEventListener('dragover', event => { if ([...(event.dataTransfer?.types ?? [])].includes('Files')) { event.preventDefault(); event.stopPropagation(); } });
  dialog.element.addEventListener('drop', event => {
    const dropped = event.dataTransfer?.files?.[0];
    if (!dropped) return;
    event.preventDefault(); event.stopPropagation();
    void useFile(dropped).catch(app.fail);
  });

  // The row is filled before the dialog shows, so it does not grow under the pointer.
  if (!byName) await showGameSkins();
  sync();
  const shown = dialog.showModal();
  open = {focus: () => dialog.element.focus(), result: shown.then(value => value ?? 'cancel')};
  requestAnimationFrame(() => paint());
  if (file) await useFile(file).catch(app.fail);
  else if (!byName) await remake();
  try { return await open.result; }
  finally { open = null; stopDials(); stopListening(); for (const url of faces.splice(0)) URL.revokeObjectURL(url); }
}
