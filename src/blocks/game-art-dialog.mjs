/**
 * Connect game art (docs/BLOCKS.md, "In the Library"): one medium dialog from the app's dialog kit. The sources the
 * service offers, one chosen (the game installed on this computer where there is one), the one tick a person must
 * give, the not-official line, and Connect. The progress shows in the foot with Cancel; closing the dialog while it
 * runs moves the progress to the message slot (connection.mjs). A failure says its cause and turns Connect into its
 * one way forward. What this build cannot do is not offered: the browser cannot find the installed game, so that
 * choice asks for the game's file and says where it is.
 */
import {createDialog} from '../ui/ui-dialog.mjs';
import {icon} from '../icons.mjs';
import {localizedAttribute, localizedText, appendLocalized} from '../localization-bindings.mjs';
import {t as interfaceText} from '../localization.mjs';
import {appUI, gameArt, openBlocksSettings} from './app-context.mjs';
import {connection, failureMessage, WAY_LABELS, wayForward} from './connection.mjs';

let open = null;

const element = (doc, tag, className, key = null, params = {}) => {
  const node = doc.createElement(tag);
  if (className) node.className = className;
  if (key) localizedText(node, key, params);
  return node;
};

/**
 * Opens the dialog, or brings the open one forward. `choice` ('installed', 'download' or 'file') is chosen instead of
 * the default. Resolves when it closes: 'connected' when a pack was connected from it, else null.
 */
export async function openConnectDialog({choice = null} = {}) {
  if (open) { open.focus(); return open.result; }
  const service = await gameArt();
  const [status, sources] = await Promise.all([service.status(), service.sources()]);
  const doc = globalThis.document, ui = appUI();
  const installed = sources.filter(source => source.type === 'installed');
  const download = sources.some(source => source.type === 'download' && source.what === 'client');
  const packTypes = (sources.find(source => source.type === 'file')?.accept ?? ['.zip', '.mcpack']).filter(type => type !== '.jar');
  // The desktop finds the installed game; without it (and always in the browser) that choice is the game's own file.
  const findsGame = status.can.installed && installed.length > 0;

  const body = element(doc, 'div', 'blocks-connect');
  const group = element(doc, 'div', 'blocks-connect-sources');
  group.setAttribute('role', 'radiogroup');
  localizedAttribute(group, 'aria-label', 'blocks.connect.sources');
  const option = (value, titleKey, noteKey, noteParams = {}) => {
    const row = element(doc, 'label', 'blocks-connect-source');
    const radio = element(doc, 'input', 'ui-radio');
    radio.type = 'radio'; radio.name = 'blocks-source'; radio.value = value;
    const text = element(doc, 'span', 'blocks-connect-source-text');
    appendLocalized(text, element(doc, 'b', '', titleKey), element(doc, 'small', '', noteKey, noteParams));
    appendLocalized(row, radio, text);
    appendLocalized(group, row);
    return {row, radio, note: text.querySelector('small')};
  };
  const game = findsGame
    ? option('installed', 'blocks.connect.installed', 'blocks.connect.installedVersion', {version: installed[0].version})
    : option('installed', 'blocks.connect.installed', status.can.installed ? 'blocks.connect.installedMissing' : 'blocks.connect.installedPick');
  let versions = null;
  if (findsGame && installed.length > 1) {
    // Several versions: the line under the choice becomes the version's select.
    const select = element(doc, 'select');
    localizedAttribute(select, 'aria-label', 'blocks.connect.version');
    for (const version of installed) { const item = element(doc, 'option'); item.value = item.textContent = version.version; appendLocalized(select, item); }
    const holder = element(doc, 'span', 'ui-select blocks-connect-version');
    holder.dataset.size = 'sm';
    appendLocalized(holder, select);
    holder.insertAdjacentHTML('beforeend', icon('chevronDown'));
    game.note.replaceWith(holder);
    versions = select;
  }
  const fetchGame = download ? option('download', 'blocks.connect.download', 'blocks.connect.downloadNote') : null;
  const pack = option('file', 'blocks.connect.pack', 'blocks.connect.packNote');
  const consentRow = element(doc, 'label', 'ui-check-row blocks-connect-consent');
  const consent = element(doc, 'input', 'ui-checkbox');
  consent.type = 'checkbox'; consent.name = 'consent';
  appendLocalized(consentRow, consent, element(doc, 'span', '', 'blocks.connect.consent'));
  const sharing = element(doc, 'p', 'blocks-fineprint', 'blocks.connect.sharing');
  const notice = element(doc, 'p', 'blocks-fineprint', 'blocks.notOfficial');
  // One connection of the game brings every mob too, where this build can get them and the store does not hold them yet
  // (docs/GAME-ART.md, "One consent"); a resource pack brings none, so the line goes with the game's two choices.
  const mobsToCome = status.can.shapes && !(status.mobs?.connected && status.mobs.current);
  const mobs = mobsToCome ? element(doc, 'p', 'blocks-connect-mobs', 'blocks.connect.withMobs') : null;
  // The page's own file choosers: the game's .jar, and in the browser a pack (the desktop shows its native dialog).
  const chooser = accept => { const input = element(doc, 'input'); input.type = 'file'; input.accept = accept; input.hidden = true; input.tabIndex = -1; return input; };
  const gameFile = chooser('.jar'), packFile = chooser(packTypes.join(','));
  appendLocalized(body, group, ...(mobs ? [mobs] : []), sharing, consentRow, notice, gameFile, packFile);

  const initial = choice ?? (findsGame ? 'installed' : download ? 'download' : 'installed');
  ({installed: game, download: fetchGame, file: pack}[initial] ?? game).radio.checked = true;

  let release = null, stop = null, way = null, last = null;
  const dialog = createDialog({
    size: 'md', id: 'blocks-connect', className: 'blocks-connect-dialog', overlays: ui?.overlays ?? null, icon: name => icon(name), t: interfaceText,
    title: interfaceText('blocks.connect.title'), titleKey: 'blocks.connect.title', body,
    actions: [
      {label: interfaceText('common.cancel'), labelKey: 'common.cancel', cancel: true, variant: 'ghost', id: 'blocks-connect-cancel'},
      {label: interfaceText('blocks.connect.connect'), labelKey: 'blocks.connect.connect', value: 'connect', variant: 'primary', id: 'blocks-connect-go'},
    ],
    // Cancel stops a connection that runs and keeps the dialog; × and Escape close it and the progress moves on.
    beforeClose: reason => {
      if (connection.running && reason === 'cancel') { connection.cancel(); return false; }
      return true;
    },
    onSubmit: () => { void go(); return false; },
  });
  const primary = dialog.element.querySelector('#blocks-connect-go');
  const meta = dialog.element.querySelector('.ui-dialog-meta');
  const words = element(doc, 'span', 'blocks-connect-words'), bar = element(doc, 'span', 'ui-progress blocks-connect-bar');
  bar.setAttribute('role', 'progressbar'); bar.setAttribute('aria-valuemin', '0'); bar.setAttribute('aria-valuemax', '100');
  meta.setAttribute('role', 'status');
  appendLocalized(meta, words, bar);

  const chosen = () => group.querySelector('input:checked')?.value ?? 'installed';
  const sync = () => {
    if (mobs) mobs.hidden = chosen() === 'file';
    const running = connection.running;
    for (const input of [...group.querySelectorAll('input, select'), consent]) input.disabled = running;
    dialog.setBusy(running);
    primary.disabled = running || !consent.checked;
    meta.dataset.running = String(running);
  };
  const resetWay = () => { way = null; dialog.setError(''); localizedText(primary, 'blocks.connect.connect'); sync(); };
  const paint = state => {
    if (state.running && state.words) {
      localizedText(words, state.words.key, state.words.params);
      const percent = Math.round(state.words.fraction * 100);
      bar.style.setProperty('--_p', `${percent}%`); bar.setAttribute('aria-valuenow', String(percent));
      localizedAttribute(bar, 'aria-label', state.words.key, state.words.params);
    }
    sync();
  };
  const pick = input => new Promise(resolve => {
    const done = () => { input.removeEventListener('change', done); input.removeEventListener('cancel', done); resolve(input.files?.[0] ?? null); input.value = ''; };
    input.addEventListener('change', done); input.addEventListener('cancel', done);
    input.click();
  });
  /** The source the person chose, asking for a file where it is one; null when they closed the file chooser. */
  const source = async () => {
    const value = chosen();
    if (value === 'download') return {type: 'download', what: 'client', choice: value};
    if (value === 'installed' && findsGame) return {type: 'installed', version: versions?.value ?? installed[0].version, choice: value};
    if (value === 'installed') { const file = await pick(gameFile); return file && {type: 'file', file, choice: value}; }
    // The desktop asks for a pack with its native dialog; a page with its own chooser.
    if (status.platform === 'desktop') return {type: 'file', choice: value};
    const file = await pick(packFile);
    return file && {type: 'file', file, choice: value};
  };
  async function go() {
    if (connection.running || !consent.checked) return;
    if (way === 'settings') { dialog.close(null); openBlocksSettings(); return; }
    // Choose another file… asks for the file of the choice that failed; Try again runs the same choice again.
    const next = way === 'retry' && last ? last : await source();
    if (!next) return;
    last = next;
    resetWay();
    try {
      const connected = await connection.start(next);
      if (connected) dialog.close('connected');
    } catch (error) {
      way = wayForward(error, next);
      const message = failureMessage(error);
      dialog.setError(message.key ? {messageKey: message.key, messageParams: message.params} : message.text);
      if (way) localizedText(primary, WAY_LABELS[way]);
      sync();
    }
  }
  group.addEventListener('change', () => { last = null; resetWay(); });
  consent.addEventListener('change', () => { if (!way) dialog.setError(''); sync(); });

  stop = connection.subscribe(paint);
  release = connection.attach(dialog);
  paint(connection.state);
  const shown = dialog.showModal();
  open = {focus: () => dialog.element.focus(), result: shown};
  try { return await shown; }
  finally { open = null; stop?.(); release?.(); }
}

// A failure said in the message slot offers Choose another file…: it opens the dialog on the choice that failed.
connection.reopen = source => void openConnectDialog({choice: source?.choice ?? null}).catch(error => appUI()?.toasts?.fail(error));
