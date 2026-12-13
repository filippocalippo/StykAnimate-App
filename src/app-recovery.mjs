import {messageError} from './localized-error.mjs';
import {t as interfaceText} from './localization.mjs';
import {readBrowserRecovery} from './browser-recovery.mjs';
import {documentCheckpoint, matchesDocumentCheckpoint} from './document-save.mjs';
import {readNativeRecovery, writeNativeBlob} from './native-files.mjs';

/**
 * Autosave scheduling and crash-recovery restore flow for the main editor.
 * Keeps checkpoints aligned with `saveMutationEpoch` and never overwrites a
 * newer edit or competes with active playback/drag/save/export work.
 */
export function createAppRecovery(ctx) {
  const {
    editor, state, desktop, stats, toasts, exportJobs, manualSave, recoveryDeadline,
    browserRecovery, dialogs, importer, projects,
    editingGestureActive, runDocumentExport, acceptImport,
    status, guarded, fit, updateUI,
    getSaveMutationEpoch, setRecoveredEpoch,
    setTimer = globalThis.setTimeout, clearTimer = globalThis.clearTimeout,
  } = ctx;

  function scheduleRecovery(delay = state.settings.autosaveSeconds * 1000 * (state.recoveryBackoff || 1)) {
    clearTimer(state.recoveryTimer);
    state.recoveryTimer = null;
    if (ctx.course?.owns()) { ctx.course.schedule(); return; }
    const interval = state.settings.autosaveSeconds * 1000;
    if (!interval || !editor.dirty) {
      recoveryDeadline.reset();
      return;
    }
    const project = editor._movieclipScopes?.[0]?.parent.report ?? editor.report;
    const wait = recoveryDeadline.delay(project, interval, delay);
    state.recoveryTimer = setTimer(async () => {
      state.recoveryTimer = null;
      if (
        state.playing ||
        editingGestureActive() ||
        state.scrubbing ||
        manualSave.active ||
        exportJobs.size
      ) {
        // An overdue checkpoint waits for a stable boundary without polling in a
        // zero-delay loop or letting the next edit restart its entire deadline.
        recoveryDeadline.retryAfter(1000);
        scheduleRecovery();
        return;
      }
      if (ctx.course?.owns()) { ctx.course.schedule(); return; }
      if (!editor.dirty) return;
      const epoch = getSaveMutationEpoch();
      const checkpoint = documentCheckpoint(editor, state.documentToken, epoch),
        name = editor._movieclipScopes?.[0]?.parent.name ?? editor.name;
      recoveryDeadline.retryAfter(Math.min(30000, Math.max(1000, interval * (state.recoveryBackoff || 1))));
      try {
        const saved = await runDocumentExport(
          "styk",
          async (blob, signal) => {
            if (
              !matchesDocumentCheckpoint(checkpoint, editor, state.documentToken, {epoch: getSaveMutationEpoch()}) ||
              !editor.dirty ||
              state.drag ||
              state.playing ||
              signal.aborted
            )
              return;
            if (desktop) {
              return await writeNativeBlob(desktop, blob, {
                recovery: true,
                name,
                signal,
                documentToken: state.documentToken,
              });
            }
            return browserRecovery.write(blob, name, signal, projects.tabs.activeId);
          },
          { recovery: true },
        );
        if (saved && matchesDocumentCheckpoint(checkpoint, editor, state.documentToken, {epoch: getSaveMutationEpoch()})) {
          setRecoveredEpoch(getSaveMutationEpoch());
          recoveryDeadline.reset();
          state.recoveryBackoff = 1;
          state.recoveryFailed = false;
        }
      } catch (error) {
        if (error.name !== "AbortError") {
          // A full or blocked store fails on every edit: say so once, then retry less often.
          state.recoveryBackoff = Math.min(12, (state.recoveryBackoff || 1) * 2);
          recoveryDeadline.retryAfter(Math.min(60000, interval * state.recoveryBackoff));
          if (!state.recoveryFailed) status({messageKey: "app.recoveryCopyCouldNotBeWritten", messageParams: {message: error.message}}, true);
          state.recoveryFailed = true;
        }
      } finally {
        // A cancelled snapshot still owes a checkpoint. The live document remains
        // revision-checked and mutations continue to abort its current snapshot.
        if (editor.dirty) scheduleRecovery();
      }
    }, wait);
  }

  function offerRecovery() {
    // Every copy no open project owns: one per project that had unsaved changes when the app last stopped.
    const copies = desktop?.listRecoveries
      ? desktop.listRecoveries().then(records => records.map(record => ({...record, native: true, savedAt: Date.parse(record.savedAt)})))
      : desktop ? Promise.resolve([]) : browserRecovery.list();
    void copies.then(records => {
      if (records.length) stats.recovery('offered');
      if (records.length === 1) showRecovery(records[0]);
      else if (records.length > 1) showRecovery(null, records);
    }).catch(error => status({messageKey: "app.recoveryCouldNotBeRead", messageParams: {message: error.message}}, true));
  }

  /** The recovery offer: the stage header's recovery message (experience.md §4.3), with the snapshot's file name and time. */
  function showRecovery(record, records = [record]) {
    if (!records.length || !records[0]) return;
    const time = Number.isFinite(record?.savedAt) ? {format: "date", value: record.savedAt, options: {hour: "2-digit", minute: "2-digit"}} : "";
    const messageKey = record ? "app.recoveryOffer" : "app.recoveryCopies";
    const messageParams = record ? {name: record.name || editor.name, time} : {count: records.length};
    const offer = toasts.show({
      slot: "recovery", icon: "clock", title: interfaceText("app.restoreUnsavedWork"), titleKey: "app.restoreUnsavedWork", key: "recovery",
      message: interfaceText(messageKey, messageParams), messageKey, messageParams,
      timeout: 0, dismissible: false,
      actions: [
        { label: interfaceText("app.notNow"), labelKey: "app.notNow", id: "dismiss-recovery" },
        ...(browserRecovery || records.length > 1 ? [{ label: interfaceText("app.manageCopies"), labelKey: "app.manageCopies", id: "manage-recovery", dismiss: false, run: guarded(() => restore({choose: true})) }] : []),
        { label: interfaceText("app.restore"), labelKey: "app.restore", id: "restore-recovery", variant: "outline", dismiss: false, run: guarded(() => restore()) },
      ],
    });
    const discard = copy => copy.native ? desktop.deleteRecovery({id: copy.id}).then(result => Boolean(result?.deleted)) : browserRecovery.discard(copy);
    // A copy opens as a project of its own, with unsaved changes; the projects already open stay as they are.
    const restore = async ({choose = false} = {}) => {
      let chosen = record;
      if (choose || records.length > 1) {
        chosen = await dialogs.chooseRecovery(records, discard);
        if (!records.length) offer.dismiss();
        if (!chosen) return;
      }
      const reservation = browserRecovery ? await browserRecovery.reserve(chosen) : null;
      if (browserRecovery && !reservation) throw messageError(new Error(''), "errors.app.thisRecoveryCopyIsOpenInAnotherTab", {});
      let adopted = false;
      const started = performance.now();
      try {
        let copy;
        if (chosen.native) {
          copy = await readNativeRecovery(desktop, {id: chosen.id});
          if (!copy) throw messageError(new Error(''), "errors.app.theRecoveryFileIsNoLongerAvailable", {});
        } else {
          copy = await readBrowserRecovery(undefined, {id: chosen.id});
          if (!copy || copy.savedAt !== chosen.savedAt || copy.token !== chosen.token) throw messageError(new Error(''), "errors.app.theRecoveryCopyChangedReopenStykanimateToSee", {});
        }
        const name = chosen.name || copy.name;
        const restored = await importer.importNative(new File([copy.blob], `${name}.styk`), {open: {layerTimeline: editor.layerTimeline}});
        // The restored project adopts the copy it came from: its next recovery write replaces it, saving removes it.
        if (!await acceptImport(restored, name, {recoveryId: chosen.native ? chosen.id : undefined})) return;
        editor.dirty = true;
        await reservation?.commit(projects.tabs.activeId);
        adopted = true;
        fit();
        updateUI();
        stats.recovery('restored'); stats.file('recover', 'styk', {ms: performance.now() - started});
        offer.dismiss();
        records.splice(records.indexOf(chosen), 1);
        if (records.length) showRecovery(records.length === 1 ? records[0] : null, records);
      } catch (error) { stats.recovery('failed'); stats.file('recover', 'styk', {error, stage: 'read', ms: performance.now() - started}); throw error; }
      finally { if (!adopted) reservation?.release(); }
    };
  }

  return { scheduleRecovery, offerRecovery, showRecovery };
}
