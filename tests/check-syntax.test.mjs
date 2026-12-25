// The syntax pass of `npm run check` parses every file in a few threads instead of one `node --check` process per file:
// it has to refuse what `node --check` refuses, in both module kinds, and nothing else.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtemp, rm, writeFile} from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {checkSyntax} from '../scripts/check-syntax.mjs';

const files = {
  // Fine.
  'module.mjs': 'import {readFile} from "node:fs/promises";\nawait readFile(import.meta.filename);\nexport default class { #own = 1; get own() { return this.#own; } }\n',
  'script.cjs': '#!/usr/bin/env node\nconst path = require("node:path");\nif (!path) return;\nmodule.exports = {path, load: () => import("./module.mjs")};\n',
  'plain.js': 'export const answer = 42;\n',
  'mark.mjs': '\ufeffexport const marked = true;\n',
  'unresolved.mjs': 'import nothing from "./not-there.mjs";\nexport {nothing};\n',
  'empty.mjs': '',
  // Broken.
  'open.mjs': 'export function f() {\n  return [1, 2;\n}\n',
  'twice.mjs': 'export function f() { let a = 1; let a = 2; return a; }\n',
  'inner-await.mjs': 'export function f() { return await 1; }\n',
  'undeclared-export.mjs': 'export {missing};\n',
  'private-name.mjs': 'export class A { read() { return this.#missing; } }\n',
  'return.mjs': 'return 1;\n',
  'strict.mjs': 'with (Math) max(1, 2);\n',
  'import.cjs': 'import fs from "node:fs";\n',
  'meta.cjs': 'module.exports = import.meta.url;\n',
  'await.cjs': 'await 1;\n',
  'open.js': 'export const text = `never closed;\n',
};

/** Node's warnings name the process that printed them. */
const unnumbered = message => message.replace(/\(node:\d+\)/g, '(node)');

test('the syntax pass refuses exactly the files `node --check` refuses, in their order and with its message', async t => {
  const root = await mkdtemp(path.join(os.tmpdir(), 'styk-syntax-'));
  t.after(() => rm(root, {recursive: true, force: true}));
  await writeFile(path.join(root, 'package.json'), '{"type": "module"}');
  const names = Object.keys(files);
  await Promise.all(names.map(name => writeFile(path.join(root, name), files[name])));
  const wanted = names.map(name => spawnSync(process.execPath, ['--check', name], {cwd: root, encoding: 'utf8'})).filter(({status}) => status !== 0).map(({stderr}) => unnumbered(stderr));
  assert.equal(wanted.length, 11, 'node refuses the broken files of this test');
  assert.deepEqual((await checkSyntax(root, names, 3)).map(unnumbered), wanted);
  assert.deepEqual(await checkSyntax(root, ['module.mjs'], 4), []);
});
