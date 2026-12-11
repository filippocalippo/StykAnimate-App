/**
 * Pages (64 KiB) of the memory a WebAssembly module imports, read from its import
 * section: the least a memory handed to it may start with.
 */
export function declaredMemoryPages(bytes) {
  const result = tryDeclaredMemoryPages(bytes);
  if (typeof result !== 'number') throw new Error('The engine module does not import its memory.');
  return result;
}

/**
 * Parses the declared memory pages from a (possibly partial) prefix of a WASM module.
 * Returns the page count once found, `undefined` if more bytes are needed, or `null` if
 * the module reached past the import section (section id 2) without importing memory.
 */
function tryDeclaredMemoryPages(bytes) {
  const data = new Uint8Array(bytes.buffer ?? bytes, bytes.byteOffset ?? 0, bytes.byteLength);
  if (data.length < 8) return undefined;
  let at = 8; // magic and version
  const number = () => {
    let value = 0, scale = 1, byte;
    do {
      if (at >= data.length) return undefined;
      byte = data[at++];
      value += (byte & 127) * scale;
      scale *= 128;
    } while (byte & 128);
    return value;
  };
  const limits = () => {
    const flags = number(), minimum = number();
    if (flags === undefined || minimum === undefined) return undefined;
    if (flags & 1) { if (number() === undefined) return undefined; }
    return minimum;
  };
  const name = () => {
    const length = number();
    if (length === undefined || at + length > data.length) return false;
    at += length;
    return true;
  };
  while (at < data.length) {
    const id = data[at++], size = number();
    if (size === undefined) return undefined;
    const end = at + size;
    if (id === 2) {
      if (end > data.length) return undefined;
      let count = number();
      if (count === undefined) return undefined;
      for (; count > 0; count--) {
        if (!name() || !name() || at >= data.length) return undefined;
        const kind = data[at++];
        if (kind === 2) return limits();
        if (kind === 0) { if (number() === undefined) return undefined; }
        else if (kind === 1) { if (at++ >= data.length || limits() === undefined) return undefined; }
        else if (kind === 3) { at += 2; if (at > data.length) return undefined; }
        else if (kind === 4) { if (at++ >= data.length || number() === undefined) return undefined; }
        else break;
      }
      return null;
    }
    if (id > 2 && id !== 0) return null;
    if (end > data.length) return undefined;
    at = end;
  }
  return undefined;
}

/**
 * Reads only the leading chunks of a WASM response stream until section 2 (the import
 * section) supplies the declared initial memory pages, then cancels the reader immediately
 * so the browser never buffers a second multi-megabyte copy of the WASM binary in RAM.
 */
export async function declaredMemoryPagesFromStream(stream) {
  const reader = stream.getReader();
  let buf = new Uint8Array(0);
  try {
    for (;;) {
      const {done, value} = await reader.read();
      if (done) break;
      if (value?.byteLength) {
        if (buf.length === 0) buf = value;
        else {
          const next = new Uint8Array(buf.length + value.byteLength);
          next.set(buf);
          next.set(value, buf.length);
          buf = next;
        }
        const pages = tryDeclaredMemoryPages(buf);
        if (typeof pages === 'number') return pages;
        if (pages === null) break;
      }
    }
    throw new Error('The engine module does not import its memory.');
  } finally {
    reader.cancel().catch(() => {});
  }
}
