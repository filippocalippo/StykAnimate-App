'use strict';
const { messageError } = require('./localization.cjs');


const fs = require('node:fs/promises');
const path = require('node:path');
const { atomicWrite } = require('./recovery.cjs');
const { serialQueue } = require('./fs-utils.cjs');

function validateJSON(value, depth = 0) {
  if (depth > 16) throw messageError(new Error(''), 'desktop.preferences.errors.workspacePreferencesAreTooDeeplyNested', {});
  if (value === null || typeof value === 'string' || typeof value === 'boolean') return;
  if (typeof value === 'number' && Number.isFinite(value)) return;
  if (typeof value !== 'object') throw messageError(new Error(''), 'desktop.preferences.errors.workspacePreferencesMustContainValidJSONValues', {});
  if (Array.isArray(value)) { for (const item of value) validateJSON(item, depth + 1); return; }
  const prototype = Object.getPrototypeOf(value);
  if (prototype !== Object.prototype && prototype !== null) throw messageError(new Error(''), 'desktop.preferences.errors.workspacePreferencesMustContainPlainJSONObjects', {});
  for (const item of Object.values(value)) validateJSON(item, depth + 1);
}

class WorkspacePreferences {
  constructor(directory, { maxBytes = 16 * 1024, filename = 'workspace-preferences.json' } = {}) {
    if (typeof filename !== 'string' || !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,119}\.json$/.test(filename) ||
        /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])\.json$/i.test(filename)) {
      throw messageError(new Error(''), 'desktop.preferences.errors.preferencesFilenameMustBeASafeJSONBasename', {});
    }
    this.directory = directory;
    this.file = path.join(directory, filename);
    this.maxBytes = maxBytes;
    this.enqueue = serialQueue();
  }

  serialize(value) {
    if (!value || typeof value !== 'object' || Array.isArray(value)) throw messageError(new Error(''), 'desktop.preferences.errors.workspacePreferencesMustBeAJSONObject', {});
    validateJSON(value);
    const text = JSON.stringify(value);
    if (Buffer.byteLength(text, 'utf8') > this.maxBytes) throw messageError(new Error(''), 'desktop.preferences.errors.workspacePreferencesExceedTheValueKBLimit', {value: Math.round(this.maxBytes / 1024)});
    return text;
  }

  set(value) {
    let encoded;
    try { encoded = this.serialize(value); }
    catch (error) { return Promise.reject(error); }
    return this.enqueue(async () => {
      await fs.mkdir(this.directory, { recursive: true });
      await atomicWrite(this.file, encoded);
      return { saved: true };
    });
  }

  get() {
    return this.enqueue(async () => {
      try {
        const stat = await fs.stat(this.file);
        if (!stat.isFile() || stat.size > this.maxBytes) return {};
        const value = JSON.parse(await fs.readFile(this.file, 'utf8'));
        this.serialize(value);
        return value;
      } catch (error) {
        if (error.code === 'ENOENT' || error instanceof SyntaxError || !error.code) return {};
        throw error;
      }
    });
  }
}

module.exports = { WorkspacePreferences };
