// Preloaded by `npm test` in mcp/ (node --import): the engine opens and edits
// every document, exactly as `tests/support/register-engine.mjs` does for the
// app's unit tests. No worker threads in Node: the engine's background work runs
// in slices on this thread.
import {existsSync} from 'node:fs';
import {loadEngine} from '../../src/engine/engine.mjs';
import {useEngine} from '../../src/engine/engine-open.mjs';

if (existsSync(new URL('../../src/engine/pkg/styk_engine_bg.wasm', import.meta.url)))
  useEngine(await loadEngine({workers: 0}));
