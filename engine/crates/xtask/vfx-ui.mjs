// Prints styk-eval's effect presentation metadata (engine/crates/styk-eval/src/vfx/ui.json) as the interface's own
// descriptors give it: each effect's icon, labels and its parameters' presentation fields (step, unit, options, when,
// advanced, sceneOnly, hidden, applies), the presets' labels, icons and categories, and the category order. Ranges,
// defaults, types and availability stay in styk-eval's registry and are not repeated here. `cargo xtask vfx` writes
// the file (generate) or compares it (check).
import path from 'node:path';
import {pathToFileURL} from 'node:url';

const root = process.argv[2];
const load = async file => import(pathToFileURL(path.join(root, 'src', file)).href);
const {VFX_REGISTRY} = await load('vfx-registry.mjs');
const {VFX_PRESETS, PRESET_CATEGORIES} = await load('vfx-presets.mjs');
const {effectMessages, presetMessages, categoryMessages} = await load('vfx-localization.mjs');

const fields = ['step', 'unit', 'options', 'when', 'advanced', 'sceneOnly', 'hidden', 'applies'];
const effects = Object.fromEntries(Object.entries(VFX_REGISTRY).map(([name, effect]) => [name, {
  icon: effect.icon, ...effectMessages[name],
  params: Object.fromEntries(Object.entries(effect.params).map(([key, descriptor]) => [key, {
    ...effectMessages[name]?.params?.[key],
    ...Object.fromEntries(fields.filter(field => field in descriptor).map(field => [field, descriptor[field]])),
  }])),
}]));
const presets = Object.fromEntries(Object.entries(presetMessages).map(([id, messages]) => [id, {...messages, icon: VFX_PRESETS[id].icon, category: VFX_PRESETS[id].category}]));
process.stdout.write(`${JSON.stringify({effects, presets, categories: categoryMessages, categoryOrder: ['Generate', ...PRESET_CATEGORIES]}, null, 2)}\n`);
