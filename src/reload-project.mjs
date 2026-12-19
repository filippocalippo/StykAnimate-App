/**
 * Reload from disk (desktop only): rereads the current saved project from its
 * file in the same tab when an external tool updates it. Keeps the engine's
 * ownership of the document (every edit is a session call), preserves the save
 * destination and the other open projects, and keeps the live document if
 * reading, decoding or applying the reload fails. Lives in its own module so
 * src/app.mjs stays within its size budget.
 */
export function createReloadProject(ctx) {
  const {
    editor, state, desktop, dialogs, images, projects,
    chooseSticknodesFile, fit, scheduleProjectPicture, warmPlayback, queueUI,
    status, fail, pause, trace,
    getLastSave, setLastSave, getRecoveredEpoch, setRecoveredEpoch,
    resetRecoveryState,
  } = ctx;

  /** Reloads the current saved project from its file on disk, in the same tab (desktop only). */
  async function reloadProject() {
    if (!desktop || !state.documentToken || !state.hasSaveTarget) return false;
    // Confirms before discarding unsaved edits: Save, Don't save, or Cancel.
    if (!(await dialogs.confirmReplace())) return false;
    const started = performance.now(), token = state.documentToken;
    pause();
    const tracing = Boolean(trace);
    try {
      status({messageKey: "app.reloadingProject", messageParams: {}}, false, true);
      const result = await desktop.reloadCurrentFile(token);
      if (!result || token !== state.documentToken) return false;
      const decoded = result.bytes
        ? await chooseSticknodesFile(/\.(piv|styk|json)$/i.test(result.filename) ? {name: result.filename, size: result.bytes.byteLength, arrayBuffer: async () => result.bytes} : new File([result.bytes], result.filename))
        : result;
      if (!decoded || token !== state.documentToken) return false;
      decoded.timings = { ...decoded.timings, ...result.timings };
      return await acceptReload(decoded, result.filename, token);
    } catch (error) {
      // The current document stays exactly as it was when the reload failed.
      fail(error);
      return false;
    } finally { if (tracing) trace.complete('reload', started, performance.now() - started, {}, 'tasks'); }
  }

  /** Applies a freshly read project in place, keeping the current tab and save destination. */
  async function acceptReload(result, name, token) {
    let report = result.document ?? result.report ?? result;
    if (report.format === "stykanimate") report = report.document;
    const projectName = (name || result.filename || "Untitled").replace(/\.(piv|stk|styk|stkz|stykmov|json|nodes|nodemc|stknds)$/i, "");
    await editor.loadAsync(report, projectName, {});
    if (token !== state.documentToken) return false;
    // Like opening a file: reset the view, playhead, history and recovery state,
    // but keep the same save destination and the other open projects.
    state.hidden.clear(); state.locked.clear(); images.clear();
    setLastSave(null); setRecoveredEpoch(-1); resetRecoveryState();
    state.lastImportWarnings = [...(result.warnings || report._styk?.sticknodes?.warnings || []), ...(report.import_warnings || [])];    if (state.lastImportWarnings.length) dialogs.showImportNotes(state.lastImportWarnings, {pivot: Boolean(report.import_warnings?.length), report});
    state.lastImport = result.timings || null; state.lastMade = [result.kind, result.version];
    fit();
    scheduleProjectPicture();
    const ms = result.timings?.total_ms ?? result.timings?.decode_ms;
    status({messageKey: "app.reloadedProject", messageParams: {value: result.filename || projectName || editor.name,
      value2: ms !== undefined ? ` · ${Math.round(ms)} ms` : ""}});
    warmPlayback({immediate: true});
    queueUI();
    return true;
  }

  return { reloadProject, acceptReload };
}
