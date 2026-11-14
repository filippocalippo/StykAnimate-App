import {crc32} from '../zip-reader.mjs';
import {gameArtError, parseLooseJSON} from './catalog.mjs';
import {Downloader, fail} from './web-download.mjs';

/** The mob shapes, read from the files of the release's tree (docs/GAME-ART.md, "Browser" and "Downloads"). GitHub
 * serves the release archives from a host that no page may read, but its API and its raw files of a tagged tree answer
 * any origin. So the release's tree is listed through the API, every listing checked against the git hashes that link
 * it to a pinned root, only the files the mobs need are read from raw.githubusercontent.com (each checked against its
 * git blob hash), and they are packed into one archive laid out as the release's own, which the shapes job reads as
 * it reads the release archive. The browser runs it in its download worker; the desktop's main process runs the same
 * code with its own `Downloader` (desktop/game-art-sources.cjs), so the two read the same files the same way.
 *
 * Requests: about ten to the API (GitHub allows 60 an hour without signing in), and one per file read, about 1,400
 * for release v1.26.60.5 (2 MB of entity, shape, controller and animation files and 4 MB of mob pictures). */

export const SHAPES_HOSTS = Object.freeze({api: 'api.github.com', raw: 'raw.githubusercontent.com'});
const REPOSITORY = 'Mojang/bedrock-samples';
/** The release read when the API cannot say which is latest, and its root tree, which every listing of that release
 * is checked against (measured on 2026-11-14). */
export const PINNED_SHAPES_TREE = Object.freeze({tag: 'v1.26.60.5', tree: 'cb14a32d735fa0b0e28b1d287d06aaedd7eb6bc6'});
const MiB = 1024 * 1024;
export const SHAPES_LIMITS = Object.freeze({release: 512 * 1024, tree: 8 * MiB, file: 4 * MiB, files: 4000, total: 64 * MiB, parallel: 12});
/** The folders of the resource pack the shapes job reads, all of them (a mob's files name each other by id, not by
 * path); pictures are read only where a mob's entity file names them. */
const FOLDERS = Object.freeze(['entity', 'models', 'render_controllers', 'animations', 'animation_controllers']);
const SHA1 = /^[a-f0-9]{40}$/, TAG = /^v\d{1,4}(\.\d{1,6}){1,4}$/;

const text = new TextEncoder();
const hex = buffer => [...new Uint8Array(buffer)].map(byte => byte.toString(16).padStart(2, '0')).join('');
const sha1 = async bytes => hex(await crypto.subtle.digest('SHA-1', bytes));
const join = parts => { const out = new Uint8Array(parts.reduce((n, part) => n + part.length, 0)); let at = 0; for (const part of parts) { out.set(part, at); at += part.length; } return out; };
const fromHex = value => Uint8Array.from(value.match(/../g), pair => parseInt(pair, 16));

/** A git object's name: the SHA-1 of its kind, size and content. */
export const gitHash = (kind, content) => sha1(join([text.encode(`${kind} ${content.length}\0`), content]));

/** The content of a git tree object from its entries in order (`{mode, name, sha}`); trees are written with the mode
 * `40000`, as git writes them. */
export function treeObject(entries) {
  return join(entries.flatMap(({mode, name, sha}) => [text.encode(`${mode.replace(/^0+(?=\d)/, '')} ${name}\0`), fromHex(sha)]));
}

/**
 * A listing of a tree (with `recursive`, its whole subtree), checked: each tree in it, the top one included, is
 * rebuilt from its entries and must hash to the name its parent gives it. `ref` is the tree's SHA-1, or a tag, whose
 * root tree must hash to `sha` (the API is trusted for it when `sha` is null: a release newer than the pinned one,
 * whose root nothing in the app records). Resolves to the blobs and trees by path
 * relative to the tree: `Map(path -> {type, sha, size?})`.
 */
async function verifiedTree(download, ref, {sha = ref, recursive = false} = {}) {
  const url = new URL(`https://${SHAPES_HOSTS.api}/repos/${REPOSITORY}/git/trees/${encodeURIComponent(ref)}${recursive ? '?recursive=1' : ''}`);
  const {value} = await download.json(url, SHAPES_LIMITS.tree);
  if (!Array.isArray(value?.tree) || value.truncated) throw fail('theDownloadDidNotMatchGitHub');
  const items = new Map(), children = new Map([['', []]]);
  for (const item of value.tree) {
    if (typeof item?.path !== 'string' || !item.path || item.path.split('/').some(part => !part || part === '.' || part === '..') || !SHA1.test(item.sha ?? '')
      || typeof item.mode !== 'string' || !/^[0-7]{5,6}$/.test(item.mode) || !['blob', 'tree', 'commit'].includes(item.type)) throw fail('theDownloadDidNotMatchGitHub');
    if (items.has(item.path)) throw fail('theDownloadDidNotMatchGitHub');
    const at = item.path.lastIndexOf('/'), parent = at < 0 ? '' : item.path.slice(0, at);
    if (!children.has(parent)) throw fail('theDownloadDidNotMatchGitHub'); // a parent is listed before its children
    children.get(parent).push({mode: item.mode, name: item.path.slice(at + 1), sha: item.sha});
    items.set(item.path, {type: item.type, sha: item.sha, size: Number.isSafeInteger(item.size) ? item.size : null});
    if (item.type === 'tree' && recursive) children.set(item.path, []);
  }
  for (const [path, entries] of children) {
    const expected = path ? items.get(path).sha : sha, actual = await gitHash('tree', treeObject(entries));
    if (expected !== null && actual !== expected) throw fail('theDownloadDidNotMatchGitHub');
  }
  return items;
}

/** The texture paths (without extension) the mobs' entity files name. */
function mobPictures(entityFiles) {
  const paths = new Set();
  for (const bytes of entityFiles) {
    const description = parseLooseJSON(new TextDecoder().decode(bytes).replace(/^﻿/, ''))?.['minecraft:client_entity']?.description;
    if (!description || description.spawn_egg == null || !description.textures || typeof description.textures !== 'object') continue;
    for (const path of Object.values(description.textures)) if (typeof path === 'string' && /^textures\/[\w./-]+$/.test(path) && !path.includes('..')) paths.add(path);
  }
  return paths;
}

/** One ZIP of stored files, in the given order with fixed dates, so the same files are always the same bytes. */
export function storedZip(files) {
  const locals = [], centrals = [];
  let offset = 0;
  for (const {name, bytes} of files) {
    const encoded = text.encode(name), crc = crc32(bytes);
    const local = new Uint8Array(30 + encoded.length), lv = new DataView(local.buffer);
    lv.setUint32(0, 0x04034b50, true); lv.setUint16(4, 20, true); lv.setUint16(6, 0x800, true); lv.setUint16(12, 33, true);
    lv.setUint32(14, crc, true); lv.setUint32(18, bytes.length, true); lv.setUint32(22, bytes.length, true); lv.setUint16(26, encoded.length, true);
    local.set(encoded, 30);
    const central = new Uint8Array(46 + encoded.length), cv = new DataView(central.buffer);
    cv.setUint32(0, 0x02014b50, true); cv.setUint16(4, 20, true); cv.setUint16(6, 20, true); cv.setUint16(8, 0x800, true); cv.setUint16(14, 33, true);
    cv.setUint32(16, crc, true); cv.setUint32(20, bytes.length, true); cv.setUint32(24, bytes.length, true); cv.setUint16(28, encoded.length, true);
    cv.setUint32(42, offset, true);
    central.set(encoded, 46);
    locals.push(local, bytes); centrals.push(central);
    offset += local.length + bytes.length;
  }
  const directory = join(centrals), end = new Uint8Array(22), ev = new DataView(end.buffer);
  ev.setUint32(0, 0x06054b50, true); ev.setUint16(8, files.length, true); ev.setUint16(10, files.length, true);
  ev.setUint32(12, directory.length, true); ev.setUint32(16, offset, true);
  return join([...locals, directory, end]);
}

/**
 * Reads the mob shapes of the latest release (the pinned one when the API cannot say) into one archive. With
 * `have`, the release the store already has, nothing more is read when it is still the latest:
 * `{skipped: true, version}`. Otherwise `{bytes: ArrayBuffer, size, sha256, version, files}`.
 */
export async function downloadShapes({have = null, ...options} = {}) {
  try { return await fetchShapes(have, options); }
  catch (error) { throw options.signal?.aborted ? gameArtError('cancelled') : error; }
}

async function fetchShapes(have, options) {
  const download = new Downloader({...options, limits: {}});
  download.onProgress({phase: 'downloading', done: 0, total: 0});
  const tag = await latestShapesTag(download, {signal: options.signal});
  if (have && have === tag) return {skipped: true, version: tag};
  return assembleShapes(download, tag);
}

/** The tag of the latest release as GitHub's API names it, or the pinned release's when the API cannot say; a
 * refusal to answer for now ("wait") is thrown, since every later request would be refused too. One request. */
export async function latestShapesTag(download, {signal} = {}) {
  try {
    const {value} = await download.json(new URL(`https://${SHAPES_HOSTS.api}/repos/${REPOSITORY}/releases/latest`), SHAPES_LIMITS.release);
    if (typeof value?.tag_name === 'string' && TAG.test(value.tag_name)) return value.tag_name;
  } catch (error) { if (signal?.aborted || error?.messageKey === 'desktop.gameArtSources.errors.gitHubAsksToWait') throw error; }
  return PINNED_SHAPES_TREE.tag;
}

/**
 * The files the mobs of release `tag` need, read through `download` (a `Downloader`) and packed into one archive:
 * `{bytes: ArrayBuffer, size, sha256, version, files}`. Progress goes to the downloader's `onProgress` as files read of
 * files known (`{phase: 'downloading', done, total}`).
 */
export async function assembleShapes(download, tag) {
  const progress = download.onProgress;
  // The release's root (the pinned release's must be its recorded tree), then down to the folders: every listing
  // checked against the hash that names it.
  const top = await verifiedTree(download, tag, {sha: tag === PINNED_SHAPES_TREE.tag ? PINNED_SHAPES_TREE.tree : null});
  const pack = top.get('resource_pack');
  if (pack?.type !== 'tree') throw gameArtError('not-a-shapes-archive');
  const packTree = await verifiedTree(download, pack.sha);
  const wanted = [];
  for (const folder of FOLDERS) {
    const item = packTree.get(folder);
    if (item?.type !== 'tree') continue;
    for (const [path, entry] of await verifiedTree(download, item.sha, {recursive: true}))
      if (entry.type === 'blob' && /\.json$/i.test(path)) wanted.push({path: `${folder}/${path}`, ...entry});
  }
  const files = new Map();
  let bytesRead = 0;
  // Each list is bounded before a byte of it is read: the listings state every file's size.
  const read = async list => {
    const adding = list.reduce((n, item) => n + (item.size ?? 0), 0);
    if (files.size + list.length > SHAPES_LIMITS.files || bytesRead + adding > SHAPES_LIMITS.total || list.some(item => item.size === null || item.size > SHAPES_LIMITS.file))
      throw gameArtError('too-large');
    bytesRead += adding;
    let next = 0, done = files.size;
    const lane = async () => {
      while (next < list.length) {
        const item = list[next++];
        const url = new URL(`https://${SHAPES_HOSTS.raw}/${REPOSITORY}/${encodeURIComponent(tag)}/resource_pack/${item.path.split('/').map(encodeURIComponent).join('/')}`);
        const bytes = await download.get(url, SHAPES_LIMITS.file, {size: item.size});
        if (await gitHash('blob', bytes) !== item.sha) throw fail('theDownloadDidNotMatchGitHub');
        files.set(item.path, bytes);
        progress({phase: 'downloading', done: ++done, total: expected});
      }
    };
    await Promise.all(Array.from({length: Math.min(SHAPES_LIMITS.parallel, list.length)}, lane));
  };
  // The total is known once the pictures are: until then, the files read so far and the JSON still to read.
  let expected = wanted.length;
  await read(wanted);

  // The pictures the mobs name, from the listings of the texture folders they lie in.
  const pictures = mobPictures(wanted.filter(item => item.path.startsWith('entity/')).map(item => files.get(item.path)));
  const textures = packTree.get('textures');
  const listings = new Map();
  if (textures?.type === 'tree') {
    const textureTree = await verifiedTree(download, textures.sha);
    for (const folder of new Set([...pictures].map(path => path.split('/')[1]))) {
      const item = textureTree.get(folder);
      if (item?.type === 'tree') listings.set(folder, await verifiedTree(download, item.sha, {recursive: true}));
    }
  }
  const needed = [];
  for (const path of [...pictures].sort()) {
    const [, folder, ...rest] = path.split('/'), listing = listings.get(folder);
    for (const extension of ['.png', '.tga']) {
      const entry = listing?.get(rest.join('/') + extension);
      if (entry?.type === 'blob') { needed.push({path: path + extension, ...entry}); break; }
    }
  }
  expected = wanted.length + needed.length;
  await read(needed);

  const archive = storedZip([...files.keys()].sort().map(path => ({name: `resource_pack/${path}`, bytes: files.get(path)})));
  const sha256 = hex(await crypto.subtle.digest('SHA-256', archive));
  return {bytes: archive.buffer, size: archive.length, sha256, version: tag, files: files.size};
}
