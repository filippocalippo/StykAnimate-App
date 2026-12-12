'use strict';

const fs = require('node:fs/promises');
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { renameWithRetry } = require('./rename-retry.cjs');

/** True when `target` is inside (or equal to) `root`, without path traversal. */
function inside(root, target) {
  const relative = path.relative(root, target);
  return !path.isAbsolute(relative) && relative !== '..' && !relative.startsWith(`..${path.sep}`);
}

/** Zero-copy ArrayBuffer view when `buf` spans its entire backing store; slice otherwise. */
function toArrayBuffer(buf) {
  if (buf.byteOffset === 0 && buf.byteLength === buf.buffer.byteLength) return buf.buffer;
  return buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength);
}

/** Converts an ArrayBuffer or TypedArray (excluding DataView) to a Node Buffer view without copying. */
function fromBinary(value) {
  if (value instanceof ArrayBuffer) return Buffer.from(value);
  if (ArrayBuffer.isView(value) && !(value instanceof DataView)) {
    return Buffer.from(value.buffer, value.byteOffset, value.byteLength);
  }
  return null;
}

/** Removes `filename`, ignoring ENOENT. */
function removeFile(filename) {
  return fs.unlink(filename).catch((error) => {
    if (error.code !== 'ENOENT') throw error;
  });
}

/** Atomically moves `source` to `destination`, retrying Windows AV locks and falling back to staged copy across volumes. */
async function moveFile(source, destination) {
  try {
    await renameWithRetry(source, destination);
  } catch (error) {
    if (error.code !== 'EXDEV') throw error;
    const staged = path.join(path.dirname(destination), `.${path.basename(destination)}.${randomUUID()}.tmp`);
    try {
      await fs.copyFile(source, staged);
      await renameWithRetry(staged, destination);
    } finally {
      await removeFile(staged);
    }
    await removeFile(source);
  }
}

/** Creates an async FIFO serial queue where every operation runs after the previous one settles. */
function serialQueue() {
  let chain = Promise.resolve();
  return (operation) => {
    const task = chain.catch(() => {}).then(operation);
    chain = task;
    return task;
  };
}

module.exports = { inside, toArrayBuffer, fromBinary, removeFile, moveFile, serialQueue };
