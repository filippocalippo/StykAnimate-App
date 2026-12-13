/**
 * What the Blocks interface reaches of the app around it, in one place:
 *
 *   gameArt()            the game-art service (src/game-art/service.mjs, docs/GAME-ART.md), loaded the first time it
 *                        is needed, so the app starts without its modules
 *   appUI()              the app's message kit and overlay manager (`window.styk.ui`, set by src/app.mjs before the
 *                        panels are made); null on a page without the app, where the Library's own status line speaks
 *   attachSettings(s)    Settings (src/settings.mjs) registers itself, so the Library's Game art… can open its tab
 *   openBlocksSettings() Settings › Blocks
 *   commitSettings(p)    a change of the person's settings through Settings' own commit (false without one)
 *
 * src/app.mjs is held to its size, so the Blocks modules are wired through the Library and Settings, which the app
 * already makes, and through these.
 */

/** One Editor fronts all tabs. A pack read must never land in a different project.
 * Replacements and Undo also belong to a particular revision; additive work can finish
 * in the same project even if another card has arrived in the meantime. */
export function blockEditGuard(editor, {unchanged = false} = {}) {
  const token = editor._documentToken, revision = editor.revision;
  return () => editor._documentToken === token && (!unchanged || editor.revision === revision);
}

let service = null;
/** The game-art service; `use` replaces it (a test page's own). */
export function gameArt({use} = {}) {
  if (use) service = Promise.resolve(use);
  service ??= import('../game-art/service.mjs').then(module => module.gameArtService());
  return service;
}

export const appUI = () => globalThis.window?.styk?.ui ?? null;

let settings = null;
export function attachSettings(instance) { settings = instance; }
/** Commits `patch` to the person's settings as Settings does; false when no Settings is attached (a page without the app). */
export function commitSettings(patch) {
  if (!settings) return false;
  settings.commit(patch);
  return true;
}
/** Opens Settings › Blocks; false when no Settings is attached (a page without the app). */
export function openBlocksSettings() {
  if (!settings) return false;
  settings.open('blocks');
  return true;
}
