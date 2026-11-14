import {messageError} from '../localized-error.mjs';
/** Stick Nodes -> authoritative StykAnimate document, decoded by the engine.
 *
 * The decoder is the Rust crate styk-sticknodes in the codec module (engine/crates/styk-codec-wasm), whose instance this
 * thread shares with native-file-codec.mjs; the import worker calls `importStickNodes` (docs/sticknodes-import.md). The
 * module returns the document's JSON. Texts are the one thing it asks this side for: their figures are compiled here,
 * from the bundled Noto Sans, as the text tool compiles them. Cancellation reaches a running decode through `signal`
 * and, inside one call, through `cancel`, a shared flag the page sets. */
import {codecModule, trimCodecModule} from '../native-file-codec.mjs';
import {compileTextFigure, loadTextFont, parseTextFont, textOptionsWithDefaults} from '../text-authoring.mjs';

/** A file the decoder refuses: its code (`TRUNCATED`, `ZIP_INTEGRITY`, ...), message, byte offset and field path. */
export class DecodeError extends Error {
  constructor(code, message, offset = 0, path = '') {
    super(message); this.name = 'DecodeError'; Object.assign(this, {code, offset, path});
  }
}

const decoder = new TextDecoder();
/** Thrown by the host while the font is not loaded yet: the decode stops, the font loads, and the decode runs again. */
const NEEDS_FONT = Symbol('needs the font');

let fontPromise;
/** The bundled Noto Sans Regular, loaded once per thread when a text first needs it. */
function defaultFont() {
  fontPromise ??= (typeof process !== 'undefined' && process.versions?.node
    ? import('node:fs/promises').then(async fs => parseTextFont(await fs.readFile(new URL('../../vendor/text/NotoSans-Regular.ttf', import.meta.url))).font)
    : loadTextFont());
  return fontPromise.catch(error => { fontPromise = undefined; throw error; });
}

const aborted = signal => { signal?.throwIfAborted(); return new DOMException('This operation was aborted', 'AbortError'); };

/** The JavaScript error a refusal of the module stands for; a trap leaves the instance unusable, so it is replaced. */
function refusal(bindings, failure, signal) {
  if (!(failure instanceof bindings.StickNodesFailure)) {
    try { bindings.__wbg_reset_state(); } catch { /* the next call reports its own failure */ }
    return failure;
  }
  const {name, message, code, offset, path, messageKey} = failure, params = failure.messageParams;
  failure.free();
  if (name === 'DecodeError') return new DecodeError(code, message, offset, path);
  if (name === 'AbortError') return aborted(signal);
  if (messageKey) return messageError(new Error(''), messageKey, JSON.parse(params));
  if (name === 'RangeError') return new RangeError(message);
  return Object.assign(new Error(message), {name});
}

/** Returns the same {kind,document,warnings,timings} contract as the existing import worker; an archive lists its
 * entries ({kind: 'sticknodes-archive', entries}) until `entryIndex` chooses one. */
export async function importStickNodes(input, {filename = 'project.stknds', signal, onProgress = () => {}, textFont, entryIndex, cancel} = {}) {
  const started = performance.now();
  signal?.throwIfAborted();
  const bytes = input instanceof Uint8Array ? input : ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : new Uint8Array(input);
  const entry = entryIndex == null ? undefined : Number.isInteger(entryIndex) && entryIndex >= 0 && entryIndex < 2 ** 32 ? entryIndex : 2 ** 32 - 1;
  const bindings = await codecModule();
  let font = textFont ?? null, needsFont = false, hostError = null;
  const host = {
    cancelled: () => Boolean(signal?.aborted) || Boolean(cancel && Atomics.load(cancel, 0) !== 0),
    progress: (phase, progress) => onProgress({phase, progress}),
    hasGlyph: code => {
      if (!font) { needsFont = true; throw NEEDS_FONT; }
      return Boolean(font.charToGlyphIndex(String.fromCharCode(code)));
    },
    figure: (text, name, figureTypeId) => {
      if (!font) { needsFont = true; throw NEEDS_FONT; }
      try { return JSON.stringify(compileTextFigure(textOptionsWithDefaults({text, fontSize: 48, color: [0, 0, 0], name, figureTypeId}), font)); }
      catch (error) { hostError = error; throw error; }
    },
  };
  let result;
  for (;;) {
    needsFont = false; hostError = null;
    try { result = bindings.importStickNodes(bytes, filename, entry, host); break; }
    catch (failure) {
      const error = refusal(bindings, failure, signal);
      if (needsFont && !font) { font = await defaultFont(); signal?.throwIfAborted(); continue; }
      throw hostError ?? error;
    }
  }
  let kind, name, documentBytes, json;
  try { ({kind, filename: name, documentBytes} = result); json = result.takeJson(); }
  finally { result.free(); }
  trimCodecModule(bindings);
  const parsed = JSON.parse(decoder.decode(json));
  json = null;
  signal?.throwIfAborted();
  const elapsed = performance.now() - started;
  if (kind === 'sticknodes-archive') return {kind, filename: name, entries: parsed, timings: {decode_ms: elapsed}};
  return {ok: true, kind, filename: name, document: parsed, warnings: parsed._styk.sticknodes.warnings,
    timings: {decode_ms: elapsed, total_ms: elapsed, document_bytes: documentBytes}};
}
