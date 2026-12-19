// Reload from disk (desktop): rereads the current saved project from its file in the
// same tab, keeps the save destination and the other open projects, and keeps the live
// document when a reload cannot be applied. Run with a real window (STYK_BACKGROUND_WINDOW=1
// opens it off-screen; STYK_USER_DATA_DIR and STYK_LIBRARY_DIR name scratch folders).
import { _electron as electron } from '../tests/support/playwright.mjs';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const appRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const output = path.join(appRoot, 'artifacts');
const runDirectory = path.join(output, `project-reload-${Date.now()}`);
const profile = path.join(runDirectory, 'profile');
await mkdir(runDirectory, { recursive: true });
const paths = { project: path.join(runDirectory, 'Reloaded.styk'), second: path.join(runDirectory, 'Other.styk') };
const launch = () => electron.launch({ args: [appRoot], cwd: appRoot, timeout: 45000, env: { ...process.env, STYK_USER_DATA_DIR: profile } });
const applications = [];
const checks = [];
try {
  const app = await launch(); applications.push(app);
  const page = await app.firstWindow();
  await page.waitForFunction(() => window.styk?.ready, undefined, { timeout: 30000 });
  const rendererErrors = [];
  page.on('pageerror', (error) => rendererErrors.push(error.message));

  // The decoded form of a valid native STYK project, to write .styk files the app can open.
  const base = await page.evaluate(async () => {
    const response = await (async (path, init) => {
      const [{ codecJob }, { codecRequest }] = await Promise.all([import('/src/codec-job.mjs'), import('/src/codec-request.mjs')]);
      const job = codecJob();
      try { return await codecRequest(job.link().fields, path, init); } finally { job.finish(); }
    })('/api/export', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ document: window.styk.editor.serialize(), format: 'styk' }) });
    if (!response.ok) throw new Error('Could not create a valid native project fixture.');
    const { ImportClient } = await import('/src/import-client.mjs');
    const importer = new ImportClient();
    try { return (await importer.importFile(new File([await response.blob()], 'fixture.styk'))).document; }
    finally { importer.dispose(); }
  });
  await writeFile(paths.project, JSON.stringify(base));

  // Open the project through the app's real File > Open path, which binds a save destination.
  await app.evaluate(({ dialog }, filename) => { dialog.showOpenDialog = async () => ({ canceled: false, filePaths: [filename] }); }, paths.project);
  await page.evaluate(() => window.styk.actions['open']());
  await page.waitForFunction(() => window.styk.state.hasSaveTarget === true, undefined, { timeout: 15000 });
  const before = await page.evaluate(() => ({
    report: window.styk.editor.report, documentToken: window.styk.state.documentToken, hasSaveTarget: window.styk.state.hasSaveTarget,
  }));
  assert.equal(before.hasSaveTarget, true);

  // An external tool rewrites the file; reload should bring the change in the same tab.
  const external = { ...base, smokeMarker: 'external', note: 'written by an external tool' };
  await writeFile(paths.project, JSON.stringify(external));
  const reloaded = await page.evaluate(async () => {
    const result = await window.styk.actions['reload-project']();
    return { result, report: window.styk.editor.report, documentToken: window.styk.state.documentToken,
      hasSaveTarget: window.styk.state.hasSaveTarget, dirty: window.styk.editor.dirty };
  });
  assert.equal(reloaded.result, true);
  assert.equal(reloaded.report.smokeMarker, 'external');
  assert.equal(reloaded.documentToken, before.documentToken);
  assert.equal(reloaded.hasSaveTarget, true);
  assert.equal(reloaded.dirty, false);
  checks.push('Reload rereads the external change in the same tab and keeps the save destination.');

  // An invalid file on disk keeps the live project and its destination.
  await writeFile(paths.project, 'this is not a valid project {{{{');
  const failed = await page.evaluate(async () => {
    const result = await window.styk.actions['reload-project']();
    return { result, report: window.styk.editor.report, documentToken: window.styk.state.documentToken, hasSaveTarget: window.styk.state.hasSaveTarget };
  });
  assert.equal(failed.result, false);
  assert.equal(failed.report.smokeMarker, 'external');
  assert.equal(failed.documentToken, before.documentToken);
  assert.equal(failed.hasSaveTarget, true);
  checks.push('An invalid file on disk keeps the live project and its save destination.');

  // Other open projects are preserved: open a second project, then return to the first.
  await writeFile(paths.second, JSON.stringify(base));
  await app.evaluate(({ dialog }, filename) => { dialog.showOpenDialog = async () => ({ canceled: false, filePaths: [filename] }); }, paths.second);
  await page.evaluate(() => window.styk.actions['open']());
  await page.waitForFunction(() => window.styk.projects.tabs.size === 2, undefined, { timeout: 15000 });
  const secondToken = await page.evaluate(() => window.styk.state.documentToken);
  // Reload the second project, then bring the first back; it still holds the external reload.
  await page.evaluate(() => window.styk.actions['reload-project']());
  await page.evaluate(() => window.styk.actions['recent-project']());
  await page.waitForFunction((token) => window.styk.state.documentToken !== token, secondToken, { timeout: 15000 });
  const restored = await page.evaluate(() => ({ report: window.styk.editor.report, documentToken: window.styk.state.documentToken }));
  assert.equal(restored.report.smokeMarker, 'external');
  checks.push('Reloading one project preserves the other open projects.');

  assert.deepEqual(rendererErrors, []);
  const evidence = { passed: true, checks, rendererErrors, checkedAt: new Date().toISOString() };
  await writeFile(path.join(output, 'desktop-project-reload-smoke.json'), JSON.stringify(evidence, null, 2));
  console.log(JSON.stringify(evidence, null, 2));
} finally {
  for (const app of applications) await app.evaluate(({ app }) => app.exit(0)).catch(() => {});
}
