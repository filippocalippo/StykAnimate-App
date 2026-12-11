/** Shared pure helpers for workspace layout models, schemas and solvers. */

export const SHELL_MODES = Object.freeze(['animate', 'draw', 'rig']);
export const MAX_LAYOUT_EXTENT = 8192;
export const MAX_LAYOUT_NAME = 48;

export const isObject = value => value !== null && typeof value === 'object' && !Array.isArray(value);
export const safeKey = key => key !== '__proto__' && key !== 'constructor' && key !== 'prototype';
export const clampInt = (value, min, max) => (typeof value === 'number' && Number.isFinite(value) ? Math.min(max, Math.max(min, Math.round(value))) : null);

export function deepFreeze(value) {
  if (value && typeof value === 'object' && !Object.isFrozen(value)) {
    Object.freeze(value);
    for (const item of Object.values(value)) deepFreeze(item);
  }
  return value;
}

/** Deep copy retaining only finite JSON values up to `maxDepth` levels. */
export function cloneJSON(value, depth = 0, maxDepth = 40) {
  if (value === null || typeof value === 'string' || typeof value === 'boolean') return value;
  if (typeof value === 'number') return Number.isFinite(value) ? value : undefined;
  if (typeof value !== 'object' || depth >= maxDepth) return undefined;
  if (Array.isArray(value)) return value.map(item => cloneJSON(item, depth + 1, maxDepth)).filter(item => item !== undefined);
  const prototype = Object.getPrototypeOf(value);
  if (prototype !== Object.prototype && prototype !== null) return undefined;
  const copy = {};
  for (const [key, item] of Object.entries(value)) {
    if (!safeKey(key)) continue;
    const kept = cloneJSON(item, depth + 1, maxDepth);
    if (kept !== undefined) copy[key] = kept;
  }
  return copy;
}

/** 'build' is Build's user-facing name; the workspace id is 'rig'. Anything else is Animate. */
export function normalizeMode(mode) {
  if (mode === 'build') return 'rig';
  return SHELL_MODES.includes(mode) ? mode : 'animate';
}

export function normalizeRect(rect, maxExtent = MAX_LAYOUT_EXTENT) {
  if (!isObject(rect)) return null;
  const x = clampInt(rect.x, -maxExtent, maxExtent), y = clampInt(rect.y, -maxExtent, maxExtent);
  const w = clampInt(rect.w ?? rect.width, 1, maxExtent), h = clampInt(rect.h ?? rect.height, 1, maxExtent);
  return x === null || y === null || w === null || h === null ? null : {x, y, w, h};
}

const graphemes = typeof Intl?.Segmenter === 'function' ? new Intl.Segmenter(undefined, {granularity: 'grapheme'}) : null;
const splitGraphemes = text => (graphemes ? [...graphemes.segment(text)].map(part => part.segment) : [...text]);
const EMOJI = /\p{Extended_Pictographic}|\p{Regional_Indicator}/u;

/** A layout name: one line, at most `maxLen` code points, never cut inside a grapheme cluster. */
export function cleanLayoutName(value, maxLen = MAX_LAYOUT_NAME) {
  if (typeof value !== 'string') return '';
  const line = value.replace(/[\p{Cc}\p{Zl}\p{Zp}]/gu, ' ').replace(/\p{Cs}/gu, '');
  const parts = splitGraphemes(line).map(part => (EMOJI.test(part) ? part : part.replace(/[^\P{Cf}\u200C\u200D]/gu, '')));
  const text = parts.join('').replace(/\s+/g, ' ').trim();
  if (!/[^\p{Cf}\p{M}\p{Z}\s]/u.test(text)) return '';
  let kept = '', length = 0;
  for (const part of splitGraphemes(text)) {
    length += [...part].length;
    if (length > maxLen) break;
    kept += part;
  }
  return kept.trim();
}
