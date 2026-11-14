/**
 * What the Blocks interface reaches of the app around it, in one place:
 *
 *   gameArt()            the game-art service (src/game-art/service.mjs, docs/GAME-ART.md), loaded the first time it
 *                        is needed, so the app starts without its modules
 *   appUI()              the app's message kit and overlay manager (`window.styk.ui`, set by src/app.mjs before the
 *                        panels are made); null on a page without the app, where the Library's own status line speaks
 *   attachSettings(s)    Settings (src/settings.mjs) registers itself, so the Library's Game art… can open its tab
 *   openBlocksSettings() Settings › Blocks
 *
 * src/app.mjs is held to its size, so the Blocks modules are wired through the Library and Settings, which the app
 * already makes, and through these.
 */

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
/** Opens Settings › Blocks; false when no Settings is attached (a page without the app). */
export function openBlocksSettings() {
  if (!settings) return false;
  settings.open('blocks');
  return true;
}
