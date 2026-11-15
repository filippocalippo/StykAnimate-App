/**
 * Connecting game art from the interface (docs/BLOCKS.md, "In the Library"): one connection at a time for the whole
 * app, whoever started it (the Connect dialog, Settings › Blocks), and wherever its progress shows. A place that shows
 * the progress attaches itself while it is on screen; when the last one goes while the connection still runs, the
 * progress moves to the stage header's message slot as a task message with Cancel, and the result is said there.
 *
 * The connection itself is the game-art service's (`connect`, src/game-art/service.mjs); this module adds the words a
 * person reads: the phase in plain words, and for a failure its cause (the service's message) and one way forward.
 */
import {appUI, gameArt, openBlocksSettings} from './app-context.mjs';
import {t as interfaceText} from '../localization.mjs';

const MB = 1024 * 1024;
const number = (value, digits = 0) => ({format: 'number', value, options: {maximumFractionDigits: digits}});
// How far through the whole connection each phase starts and ends, for one bar from the choice to the stored pack.
const SPANS = Object.freeze({source: [0, 0.3], base: [0.3, 0.4], reading: [0.4, 0.45], blocks: [0.45, 0.7], items: [0.7, 0.82],
  interface: [0.82, 0.85], atlas: [0.85, 0.88], shapes: [0.85, 0.88], storing: [0.88, 1], done: [1, 1]});

/**
 * A progress event of the service ({phase, done, total, download, part, fraction}) as words and a fraction of the whole:
 * {key, params, fraction}. A phase without counts, or one whose total is not known yet, has no numbers in its words. The
 * service's own `fraction` (the whole connection, the game and its mobs, which never goes back) is the bar where it says
 * one; the mobs' part (`part: 'mobs'`) is said as the mobs.
 */
export function progressWords({phase, done = 0, total = 0, download = false, part: piece = 'game', fraction: whole} = {}) {
  const [from, to] = SPANS[phase] ?? [0, 0];
  const part = total > 0 ? Math.min(1, Math.max(0, done / total)) : 0;
  const fraction = Number.isFinite(whole) ? Math.min(1, Math.max(0, whole)) : from + (to - from) * part;
  if (piece === 'mobs') {
    if (phase === 'source' && download && total > 0) return {key: 'blocks.progress.mobsDownloadOf', params: {done: number(done / MB, 1), total: number(total / MB, 1)}, fraction};
    if (phase === 'storing' || phase === 'done') return {key: 'blocks.progress.mobsSaving', params: {}, fraction};
    return {key: phase === 'source' && download ? 'blocks.progress.mobsDownload' : 'blocks.progress.mobs', params: {}, fraction};
  }
  if (phase === 'source' && download)
    return total > 0 ? {key: 'blocks.progress.downloadOf', params: {done: number(done / MB), total: number(total / MB)}, fraction} : {key: 'blocks.progress.download', params: {}, fraction};
  if ((phase === 'blocks' || phase === 'items' || phase === 'storing') && total > 0)
    return {key: `blocks.progress.${phase}`, params: {done: number(done), total: number(total)}, fraction};
  const key = {source: 'source', base: 'base', reading: 'reading', blocks: 'reading', items: 'reading', interface: 'interface', atlas: 'atlas', shapes: 'shapes', storing: 'saving'}[phase] ?? 'starting';
  return {key: `blocks.progress.${key}`, params: {}, fraction};
}

/** A failure's words: the service's message key, or the plain text of an error from elsewhere. */
export function failureMessage(error) {
  if (error?.messageKey) return {key: error.messageKey, params: error.messageParams ?? {}};
  // Electron prefixes what the main process throws; the person only needs the sentence.
  return {text: String(error?.message ?? error ?? '').replace(/^Error invoking remote method '[^']*': (?:Error: )?/, '')};
}

const FILE_CODES = new Set(['not-a-game-archive', 'not-a-resource-pack', 'too-large', 'unknown-source']);
const STORE_LIMITS = /^desktop\.gameArtStore\.errors\.(gameArtIsLimitedTo|tooManyPacks|thePackIsLargerThanTheLimit)$/;
/**
 * The one way forward after `error` for `source`: 'choose-file' when the file was not what it should be, 'settings'
 * when the store is full (Settings is where packs are removed), 'retry' otherwise; null after a cancellation, or when
 * waiting is the only answer (another connection runs).
 */
export function wayForward(error, source = null) {
  if (!error || error.code === 'cancelled' || error.name === 'AbortError' || error.code === 'busy') return null;
  if (FILE_CODES.has(error.code) && source?.type === 'file') return 'choose-file';
  if (STORE_LIMITS.test(error.messageKey ?? '')) return 'settings';
  return 'retry';
}
export const WAY_LABELS = Object.freeze({'choose-file': 'blocks.connect.chooseFile', settings: 'blocks.connect.settings', retry: 'blocks.connect.tryAgain'});

export class Connection {
  constructor({service = () => gameArt(), ui = appUI} = {}) {
    this.service = service; this.ui = ui;
    this.state = {running: false, words: null, error: null, source: null, pack: null};
    this.listeners = new Set(); this.surfaces = new Set();
    this.controller = null; this.task = null; this.showLibrary = null; this.showsLibrary = null; this.reopen = null;
  }
  get running() { return this.state.running; }
  /** Calls `listener(state)` whenever the connection moves on; returns the unsubscribe. */
  subscribe(listener) { this.listeners.add(listener); return () => this.listeners.delete(listener); }
  set(patch) {
    this.state = {...this.state, ...patch};
    for (const listener of this.listeners) { try { listener(this.state); } catch (error) { queueMicrotask(() => { throw error; }); } }
    if (this.task && this.state.words) {
      this.task.update({title: interfaceText('blocks.connect.task'), titleKey: 'blocks.connect.task', meta: interfaceText(this.state.words.key, this.state.words.params), metaKey: this.state.words.key, metaParams: this.state.words.params});
      this.task.progress(this.state.words.fraction);
    }
  }
  /** A place that shows the progress (the dialog, Settings) holds it while on screen; letting go while the connection
   * runs and nothing else shows it moves the progress to the message slot. Returns the release. */
  attach(surface) {
    this.surfaces.add(surface);
    return () => { if (this.surfaces.delete(surface) && !this.surfaces.size && this.running) this.handOff(); };
  }
  handOff() {
    const toasts = this.ui()?.toasts;
    if (!toasts || this.task) return;
    const words = this.state.words ?? progressWords({});
    this.task = toasts.task({title: interfaceText('blocks.connect.task'), titleKey: 'blocks.connect.task', meta: interfaceText(words.key, words.params),
      metaKey: words.key, metaParams: words.params, delay: 0, onCancel: () => this.cancel()});
    this.task.progress(words.fraction);
  }
  /**
   * Connects `source` (a service source). Resolves with the new pack, or null when the person closed a file dialog or
   * cancelled; a failure is kept in the state (and said in the message slot when nothing shows it) and rethrown.
   */
  async start(source) {
    if (this.running) return null;
    const controller = this.controller = new AbortController();
    this.set({running: true, error: null, pack: null, source, words: progressWords({})});
    try {
      const service = await this.service();
      const pack = await service.connect(source, {signal: controller.signal, onProgress: event => this.set({words: progressWords(event)})});
      this.finish({pack});
      return pack;
    } catch (error) {
      const cancelled = controller.signal.aborted || error?.code === 'cancelled';
      this.finish({error: cancelled ? null : error});
      if (!cancelled) throw error;
      return null;
    } finally {
      if (this.controller === controller) this.controller = null;
    }
  }
  finish({pack = null, error = null}) {
    const task = this.task, toasts = this.ui()?.toasts, source = this.state.source;
    this.task = null;
    this.set({running: false, words: null, error, pack});
    if (pack) {
      // Show opens the Library on Blocks, unless it shows them already.
      const show = this.showLibrary && !this.showsLibrary?.();
      const message = {message: interfaceText('blocks.connect.done', {label: pack.label}), messageKey: 'blocks.connect.done', messageParams: {label: pack.label}, tone: 'success',
        actions: show ? [{label: interfaceText('blocks.connect.show'), labelKey: 'blocks.connect.show', run: () => this.showLibrary()}] : []};
      // Said once the dialog that showed the progress has closed, so the message takes its place in the stage header.
      if (task) task.done(message); else if (toasts) setTimeout(() => toasts.show(message), 0);
      return;
    }
    task?.done();
    // A failure nobody shows is said in the message slot, with its one way forward.
    if (error && !this.surfaces.size && toasts) {
      const way = wayForward(error, source);
      const run = {retry: () => void this.start(source).catch(() => {}), settings: () => openBlocksSettings(), 'choose-file': () => this.reopen?.(source)}[way];
      toasts.fail(error, {actions: run ? [{label: interfaceText(WAY_LABELS[way]), labelKey: WAY_LABELS[way], run}] : [], dismissible: true});
    }
  }
  cancel() {
    this.controller?.abort();
    void this.service().then(service => service.cancel()).catch(() => {});
  }
}

/** The app's one connection. */
export const connection = new Connection();
