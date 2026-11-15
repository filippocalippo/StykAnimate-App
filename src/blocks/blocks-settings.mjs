/**
 * Settings › Blocks (docs/BLOCKS.md, "In the Library"): the connected game art, in priority order (the top pack wins
 * where packs share a picture), reordered by dragging a row's handle or with the arrow keys on it, each removed with
 * the app's confirmation; Add pack…, Update from game and Show in folder where the build can; how far a new character
 * turns in one step (the editor setting `blocksTurnSteps`, which the character packages read); the storage used; and
 * the not-official line.
 *
 * Built with Settings' own row builders (src/settings.mjs), as the Privacy section is: Settings calls `sectionHTML`
 * for the tab and routes its clicks to `handle`; `install` gives this section the dialog's pointer and keys for the
 * handles. The packs come from the game-art service; a change anywhere (a connection, another tab) draws the tab again.
 */
import {icon} from '../icons.mjs';
import {escapeHTML} from '../inspector-kit.mjs';
import {messageAttributes} from '../localization-bindings.mjs';
import {t as interfaceText} from '../localization.mjs';
import {confirm} from '../ui/ui-dialog.mjs';
import {appUI, attachSettings, gameArt} from './app-context.mjs';
import {connection} from './connection.mjs';
import {openConnectDialog} from './game-art-dialog.mjs';

const MB = 1024 * 1024;
/** The turn steps a person can choose: 8 views (45°) or 16 (22.5°); BLOCKS.md stores the same `steps`. */
export const TURN_STEPS = Object.freeze([8, 16]);
export const normalizeTurnSteps = value => Number(value) === 16 ? 16 : 8;
/** How many times the posing hint has been shown, 0 to POSING_HINTS (src/blocks/characters.mjs). */
export const POSING_HINTS = 3;
export const normalizePosingHints = value => Math.max(0, Math.min(POSING_HINTS, Math.floor(Number(value)) || 0));
// Sizes in MB, with a decimal under 10 MB; a pack of a few kilobytes reads 0.1 MB, never 0.
const megabytes = bytes => ({format: 'number', value: bytes > 0 ? Math.max(0.1, bytes / MB) : 0, options: {maximumFractionDigits: bytes < 10 * MB ? 1 : 0}});

/** `order` with `id` moved `step` places (−1 up, +1 down), kept within the list; the same order when it cannot move. */
export function moveInOrder(order, id, step) {
  const from = order.indexOf(id), to = Math.max(0, Math.min(order.length - 1, from + step));
  if (from < 0 || from === to) return [...order];
  const next = [...order];
  next.splice(from, 1);
  next.splice(to, 0, id);
  return next;
}

/** `order` with `id` put at `index` (counted in the list without it). */
export function placeInOrder(order, id, index) {
  const next = order.filter(other => other !== id);
  next.splice(Math.max(0, Math.min(next.length, index)), 0, id);
  return next;
}

/** A failure as Settings shows it: in the interface's language when it has a message key. */
const failure = error => ({message: error?.messageKey ? interfaceText(error.messageKey, error.messageParams ?? {}) : String(error?.message ?? error).replace(/^Error invoking remote method '[^']*': (?:Error: )?/, '')});

export function createBlocksSettings({service = () => gameArt()} = {}) {
  let status = null, failed = null, reading = null, owner = null, listening = false, release = null, frame = 0;
  const visible = () => Boolean(owner?.dialog.open && owner.tab === 'blocks' && !owner.query.trim());
  const redraw = () => { if (visible()) owner.render({retain: true}); };
  async function refresh() {
    reading ??= (async () => {
      try {
        const art = await service();
        if (!listening) { listening = true; art.on('changed', () => void refresh()); }
        status = await art.status(); failed = null;
      } catch (error) { failed = error; }
      finally { reading = null; }
      redraw();
    })();
    return reading;
  }
  /** While a connection runs and this tab shows it, it holds the progress; leaving the tab or Settings lets it go. */
  function follow() {
    if (connection.running && visible()) release ??= connection.attach(api);
    else if (release) { const free = release; release = null; free(); }
  }
  connection.subscribe(() => {
    follow();
    if (!frame) frame = requestAnimationFrame(() => { frame = 0; redraw(); });
  });

  const kindLine = pack => {
    const size = {size: megabytes(pack.bytes?.total ?? 0)};
    const key = pack.kind === 'game' ? `blocks.settings.kind.game.${['installed', 'download', 'file'].includes(pack.origin) ? pack.origin : 'file'}` : pack.kind === 'shapes' ? 'blocks.settings.kind.shapes' : 'blocks.settings.kind.pack';
    return {key, size};
  };
  const say = (key, params = {}) => `<span ${messageAttributes(key, params)}>${escapeHTML(interfaceText(key, params))}</span>`;
  const button = (key, data, {variant = 'outline', label = null} = {}) => `<button type="button" class="ui-button" data-size="sm" data-variant="${variant}" ${data}${label ? ` aria-label="${escapeHTML(label)}"` : ''}>${say(key)}</button>`;

  function packsHTML(settings) {
    if (failed) return `<div class="styk-settings-row">${settings.text(failure(failed).message)}</div>`;
    if (!status) return `<div class="styk-settings-row blocks-packs-loading" aria-busy="true"><span class="ui-spinner" aria-hidden="true"></span></div>`;
    const packs = status.packs, several = packs.length > 1;
    const rows = packs.map(pack => {
      const {key, size} = kindLine(pack);
      const grip = several ? `<button type="button" class="blocks-pack-grip" data-blocks-grip="${escapeHTML(pack.id)}" aria-label="${escapeHTML(interfaceText('blocks.settings.move', {name: pack.label}))}" aria-describedby="blocks-order-note" title="${escapeHTML(interfaceText('blocks.settings.move', {name: pack.label}))}">${icon('grip')}</button>` : '';
      return `<div class="styk-settings-row blocks-pack" role="listitem" data-blocks-pack="${escapeHTML(pack.id)}">${grip}<span class="styk-settings-text"><span class="styk-settings-label">${escapeHTML(pack.label)}</span><small class="styk-settings-hint" ${messageAttributes(key, size)}>${escapeHTML(interfaceText(key, size))}</small></span>${button('blocks.settings.remove', `data-blocks-remove="${escapeHTML(pack.id)}"`, {variant: 'ghost', label: interfaceText('blocks.settings.removeName', {name: pack.label})})}</div>`;
    }).join('');
    const list = packs.length
      ? `<div class="blocks-packs" role="list" aria-label="${escapeHTML(interfaceText('blocks.settings.packsLabel'))}">${rows}</div>`
      : `<div class="styk-settings-row">${settings.text(interfaceText('blocks.settings.nothing'))}</div>`;
    let actions;
    if (connection.running) {
      const words = connection.state.words, percent = Math.round((words?.fraction ?? 0) * 100);
      actions = `<div class="styk-settings-row blocks-progress" role="status"><span class="styk-settings-text"><span class="styk-settings-hint">${words ? say(words.key, words.params) : ''}</span><span class="ui-progress" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${percent}" style="--_p:${percent}%"></span></span>${button('common.cancel', 'data-blocks-cancel', {variant: 'ghost'})}</div>`;
    } else {
      const game = packs.some(pack => pack.kind === 'game');
      actions = `<div class="styk-settings-row blocks-pack-actions">${packs.length ? button('blocks.settings.addPack', 'data-blocks-add') : button('blocks.empty.connect', 'data-blocks-connect')}${game ? button('blocks.settings.update', 'data-blocks-update', {variant: 'ghost'}) : ''}${status.can.reveal && packs.length ? button('blocks.settings.showInFolder', 'data-blocks-reveal', {variant: 'ghost'}) : ''}</div>`;
    }
    const used = {used: megabytes(status.bytes ?? 0), total: megabytes(status.limits?.total ?? 0)};
    const browser = status.platform === 'web' ? `<small class="styk-settings-hint" ${messageAttributes('blocks.settings.browserStorage')}>${escapeHTML(interfaceText('blocks.settings.browserStorage'))}</small>` : '';
    const note = several ? `<small class="styk-settings-hint" id="blocks-order-note" ${messageAttributes('blocks.settings.order')}>${escapeHTML(interfaceText('blocks.settings.order'))}</small>` : '';
    const storage = `<div class="styk-settings-row blocks-storage"><span class="styk-settings-text">${note}<small class="styk-settings-hint" ${messageAttributes('blocks.settings.storage', used)}>${escapeHTML(interfaceText('blocks.settings.storage', used))}</small>${browser}</span></div>`;
    return list + actions + storage;
  }

  /** The tab's sections, from Settings' row builders. */
  function sectionHTML(settings) {
    if (!status && !reading) void refresh();
    queueMicrotask(follow);
    const turn = settings.select(interfaceText('blocks.settings.turnStep'), 'blocksTurnSteps',
      TURN_STEPS.map(steps => [steps, interfaceText(`blocks.settings.turn${steps}`)]), interfaceText('blocks.settings.turnStepNote'));
    return settings.group(interfaceText('blocks.settings.packs'), packsHTML(settings), 'blocks-settings-packs')
      + settings.group(interfaceText('blocks.settings.characters'), turn)
      + `<p class="blocks-fineprint blocks-settings-fineprint" ${messageAttributes('blocks.notOfficial')}>${escapeHTML(interfaceText('blocks.notOfficial'))}</p>`;
  }

  const ui = () => ({overlays: appUI()?.overlays ?? null, icon: name => icon(name), t: interfaceText});
  async function setOrder(order, focus) {
    const art = await service();
    await art.setOrder(order);
    await refresh();
    if (focus) owner?.content.querySelector(`[data-blocks-grip="${CSS.escape(focus)}"]`)?.focus();
  }
  async function remove(id) {
    const pack = status?.packs.find(other => other.id === id);
    if (!pack) return;
    const yes = await confirm({...ui(), title: interfaceText('blocks.settings.removeTitle', {name: pack.label}), titleKey: 'blocks.settings.removeTitle', titleParams: {name: pack.label},
      body: interfaceText('blocks.settings.removeBody'), bodyKey: 'blocks.settings.removeBody', confirmLabel: interfaceText('blocks.settings.remove'), confirmLabelKey: 'blocks.settings.remove', danger: true});
    if (!yes) return;
    await (await service()).remove(id);
    await refresh();
  }
  /** The game again from where it is: the newest installed version, else the latest download; a game that came from a
   * file is chosen again in the dialog. */
  async function update() {
    const art = await service(), sources = await art.sources();
    const installed = sources.find(source => source.type === 'installed');
    if (installed) return connection.start({type: 'installed', version: installed.version, choice: 'installed'});
    if (sources.some(source => source.type === 'download' && source.what === 'client') && status.packs.some(pack => pack.kind === 'game' && pack.origin === 'download'))
      return connection.start({type: 'download', what: 'client', choice: 'download'});
    return openConnectDialog({choice: 'installed'});
  }

  /** A click in the tab; true when it was one of this section's controls. Failures go to `fail`. */
  function handle(event, fail) {
    if (event.type !== 'click') return false;
    const target = event.target.closest?.('button');
    if (!target) return false;
    const run = work => { Promise.resolve().then(work).catch(error => fail(failure(error))); return true; };
    if (target.hasAttribute('data-blocks-remove')) return run(() => remove(target.dataset.blocksRemove));
    if (target.hasAttribute('data-blocks-add')) return run(() => openConnectDialog({choice: 'file'}));
    if (target.hasAttribute('data-blocks-connect')) return run(() => openConnectDialog());
    if (target.hasAttribute('data-blocks-update')) return run(update);
    if (target.hasAttribute('data-blocks-reveal')) return run(async () => (await service()).reveal());
    if (target.hasAttribute('data-blocks-cancel')) return run(() => connection.cancel());
    return false;
  }

  /** Dragging a handle reorders: the row follows the pointer, a line shows where it lands, Escape puts it back. */
  function dragFrom(event, fail) {
    const grip = event.target.closest?.('[data-blocks-grip]');
    if (!grip || event.button !== 0 || !status) return;
    const list = grip.closest('.blocks-packs'), row = grip.closest('.blocks-pack');
    const rows = [...list.querySelectorAll('.blocks-pack')], id = grip.dataset.blocksGrip;
    const rects = rows.map(other => other.getBoundingClientRect()), start = event.clientY;
    let moved = false, index = rows.indexOf(row);
    event.preventDefault();
    grip.setPointerCapture(event.pointerId);
    const line = document.createElement('div'); line.className = 'blocks-pack-drop'; line.hidden = true; list.append(line);
    const end = commit => {
      grip.removeEventListener('pointermove', move); grip.removeEventListener('pointerup', up); grip.removeEventListener('pointercancel', cancel);
      window.removeEventListener('keydown', key, true);
      row.classList.remove('is-dragging'); row.style.translate = ''; line.remove();
      const order = status.packs.map(pack => pack.id);
      if (commit && moved) {
        const next = placeInOrder(order, id, index);
        if (next.join() !== order.join()) void setOrder(next, id).catch(error => fail(failure(error)));
      }
    };
    const move = moving => {
      const dy = moving.clientY - start;
      if (!moved && Math.abs(dy) < 4) return;
      moved = true; row.classList.add('is-dragging'); row.style.translate = `0 ${dy}px`;
      // Where the row's middle is now, among the other rows' middles.
      const middle = rects[rows.indexOf(row)].top + rects[rows.indexOf(row)].height / 2 + dy;
      index = rects.filter((rect, i) => rows[i] !== row && rect.top + rect.height / 2 < middle).length;
      const others = rects.filter((rect, i) => rows[i] !== row), listTop = list.getBoundingClientRect().top;
      const y = index < others.length ? others[index].top : others.at(-1).bottom;
      line.hidden = false; line.style.top = `${y - listTop - 1}px`;
    };
    const up = () => end(true), cancel = () => end(false);
    const key = keyEvent => { if (keyEvent.key === 'Escape') { keyEvent.preventDefault(); keyEvent.stopPropagation(); end(false); } };
    grip.addEventListener('pointermove', move); grip.addEventListener('pointerup', up); grip.addEventListener('pointercancel', cancel);
    window.addEventListener('keydown', key, true);
  }
  /** Up and Down on a handle move its pack a place. */
  function keyOn(event, fail) {
    const grip = event.target.closest?.('[data-blocks-grip]');
    if (!grip || !status || !['ArrowUp', 'ArrowDown'].includes(event.key)) return;
    event.preventDefault();
    const order = status.packs.map(pack => pack.id), next = moveInOrder(order, grip.dataset.blocksGrip, event.key === 'ArrowUp' ? -1 : 1);
    if (next.join() !== order.join()) void setOrder(next, grip.dataset.blocksGrip).catch(error => fail(failure(error)));
  }

  /** Settings registers itself (the Library's Game art… opens this tab) and gives the section its pointer and keys. */
  function install(settings) {
    owner = settings;
    attachSettings(settings);
    const fail = error => settings.showError(error);
    settings.content.addEventListener('pointerdown', event => dragFrom(event, fail));
    settings.content.addEventListener('keydown', event => keyOn(event, fail));
    settings.dialog.addEventListener('close', follow);
    settings.dialog.addEventListener('click', () => queueMicrotask(follow));
  }

  const api = {install, sectionHTML, handle, refresh, get status() { return status; }};
  return api;
}
