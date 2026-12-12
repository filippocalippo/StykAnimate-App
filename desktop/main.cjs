'use strict';
const { t, messageError, useLocale } = require('./localization.cjs');


const { app, BrowserWindow, Menu, dialog, ipcMain, shell, session, clipboard, protocol } = require('electron');
const path = require('node:path');
const os = require('node:os');
const fs = require('node:fs/promises');
const { mkdirSync, existsSync } = require('node:fs');
const { registerAppScheme, handleAppProtocol } = require('./web-host.cjs');
const { applyGpuSwitches, relaunchOnX11 } = require('./gpu-switches.cjs');
const { RecoveryStore, atomicWrite } = require('./recovery.cjs');
const { FileStreams } = require('./file-streams.cjs');
const { PagePushes } = require('./page-pushes.cjs');
const { SharedClipboard } = require('./shared-clipboard.cjs');
const { workspaceDirectory } = require('./workspace-instance.cjs');
const { spawn } = require('node:child_process');
const { sampleRoot, listSamples, readSample } = require('./samples.cjs');
const { WorkspacePreferences } = require('./preferences.cjs');
const { SupportService } = require('./support.cjs');
const { ProjectFiles } = require('./project-files.cjs');
const { FontService } = require('./font-service.cjs');
const { VideoExportService } = require('./video-export-service.cjs');
const { AudioService } = require('./audio-service.cjs');
const { VfwExportService } = require('./vfw-export-service.cjs');
const { RecentFiles } = require('./recent-files.cjs');
const { ProjectLibrary } = require('./project-library.cjs');
const { LibraryStore } = require('./library-store.cjs');
const { PublicLibrary, DownloadLedger, isPublicId } = require('./public-library.cjs');
const { GameArtStore } = require('./game-art-store.cjs');
const { GameArtSources, defaultGameDirs } = require('./game-art-sources.cjs');
const { StatsService, machineFacts, statsEndpoint } = require('./stats.cjs');
const serviceConfig = require('./service-config.json');
const { UpdateService, updateAvailabilityDetails } = require('./updates.cjs');
const releaseInfo = require('./release-info.json');
const getReleaseHistory = require('./release-history.cjs').createReleaseHistory();
// An internal test build (STYK_INTERNAL_BUILD=1 while packaging) reports on the channel `internal` (scripts/before-pack.cjs).
let buildChannel = {};
try { buildChannel = require('./build-channel.json'); } catch { /* A source checkout and older packages have none. */ }
const { RELEASES_URL, DONATE_URL } = require('./release-links.cjs');
const { toArrayBuffer } = require('./fs-utils.cjs');

// On Wayland the window cannot show WebGPU content, and Chromium picks its display
// backend before this file runs, so start again under XWayland (gpu-switches.cjs).
if (relaunchOnX11(app)) return;

const APP_ROOT = path.resolve(__dirname, '..');
const MAX_FILE_BYTES = 256 * 1024 * 1024;
const fileFilters = () => [
  { name: t('desktop.main.animationAndStickFigures'), extensions: ['styk', 'stykmov', 'stkz', 'piv', 'stk', 'json', 'nodes', 'nodemc', 'stknds', 'zip'] },
  { name: t('desktop.main.stykanimateMovieclip'), extensions: ['stykmov'] },
  { name: t('desktop.main.stykanimateFigure'), extensions: ['stkz'] },
  { name: t('desktop.main.pivotAnimation'), extensions: ['piv'] },
  { name: t('desktop.main.pivotStickFigure'), extensions: ['stk'] },
  { name: t('desktop.main.stykanimateProject'), extensions: ['styk', 'json'] },
];
let window;
// The origin the editor page is served from: the app scheme (web-host.cjs).
let webHost;
let fileStreams;
let videoExports;
let audioImports;
let vfwExports;
let recentFiles;
let projectLibrary;
let library;
let gameArt;
let gameArtSources;
let stats;
let statsReady;
let statsClosed = false;
let updates;
let startupShown = false;
// What the main process sends to the page on its own waits here until the page's listeners are on (desktop/page-pushes.cjs).
const pushes = new PagePushes((channel, args) => { if (window && !window.isDestroyed()) window.webContents.send(channel, ...args); });
let pendingProtocol = process.argv.find(value => /^stykanimate:\/\//i.test(value));
// A public library link (stykanimate://library/<id>) waits here until the
// workspace takes it, so a link that starts the app is not lost during startup.
let publicLibraryLink = null;
function handleProtocol(value) {
  try {
    const url = new URL(value);
    if (url.protocol !== 'stykanimate:' || url.username || url.password || url.search || url.hash || url.port) return false;
    const root = ['', '/'].includes(url.pathname), asset = /^\/([^/]+)\/?$/.exec(url.pathname)?.[1];
    if (!(root && ['open', 'privacy', 'library'].includes(url.hostname)) && !(url.hostname === 'library' && isPublicId(asset))) return false;
    if (!window) { pendingProtocol = value; return true; }
    if (window.isMinimized()) window.restore(); window.show(); window.focus();
    if (url.hostname === 'privacy') sendAction('privacy');
    if (url.hostname === 'library') { publicLibraryLink = asset ?? ''; pushes.send('styk:public-library-link'); }
    return true;
  } catch { return false; }
}
const projectFiles = new ProjectFiles();
// What the window holds (several projects, one in front): `name` is the project in front, `dirty` is true while
// any open project has unsaved changes, `unsaved` counts them and `unsavedName` names one of them.
let documentState = { name: 'Untitled', dirty: false, unsaved: 0, unsavedName: '' };
let quitting = false;
let pendingFiles = process.argv.slice(app.isPackaged ? 1 : 2).filter((arg) => /\.(piv|stk|styk|stkz|stykmov|json|nodes|nodemc|stknds|zip)$/i.test(arg));

// Windows and macOS use Chromium's normal driver allowlist. Linux needs the
// Vulkan WebGPU opt-in to reach the GPU; see gpu-switches.cjs.
applyGpuSwitches(app.commandLine);
// After the GPU process crashes twice (a driver reset, a hung GPU), Chromium refuses WebGPU and WebGL to the page for
// the rest of the run, so the stage could not start again and the canvas stayed dead until a restart. The editor
// reconnects its canvas itself (app.mjs `scheduleGpuRecovery`): it needs those APIs back once the GPU process is up.
app.disableDomainBlockingFor3DAPIs();
registerAppScheme(protocol);

// STYK_BACKGROUND_WINDOW=1 (scripts and agents driving the app, packaged smoke tests too) opens the
// window off-screen, out of the taskbar and without taking focus, and keeps it drawing there
// (Windows would otherwise count an off-screen window as occluded and stop its frames).
const backgroundWindow = process.env.STYK_BACKGROUND_WINDOW === '1';
if (backgroundWindow) app.commandLine.appendSwitch('disable-features', 'CalculateNativeWinOcclusion');
// The developer tools (docs/DEVTOOLS.md): only a source checkout started with --styk-developer (npm run dev) or
// STYK_DEVELOPER=1 loads them. Their module is not packaged, and a packaged app never looks for it.
const developer = !app.isPackaged && (process.argv.includes('--styk-developer') || process.env.STYK_DEVELOPER === '1') ? require('./devtools.cjs') : null;
let developerTools = null;
// The profiling command attaches to the page through the inspector protocol, on the port it names.
if (developer && /^\d+$/.test(process.env.STYK_REMOTE_DEBUGGING_PORT ?? '')) app.commandLine.appendSwitch('remote-debugging-port', process.env.STYK_REMOTE_DEBUGGING_PORT);

app.setName('StykAnimate');
const profileDirectory = process.env.STYK_USER_DATA_DIR || (!app.isPackaged ? path.join(APP_ROOT, '.desktop-data') : null);
if (profileDirectory) {
  mkdirSync(profileDirectory, { recursive: true });
  app.setPath('userData', profileDirectory);
  app.setPath('sessionData', profileDirectory);
  app.setPath('crashDumps', path.join(profileDirectory, 'crashes'));
}
const primaryInstance = app.requestSingleInstanceLock();
const instanceDirectory = primaryInstance ? app.getPath('userData') : workspaceDirectory(app.getPath('userData'));
if (!primaryInstance) {
  mkdirSync(instanceDirectory, {recursive: true});
  app.setPath('sessionData', instanceDirectory);
  app.setPath('crashDumps', path.join(instanceDirectory, 'crashes'));
}
/**
 * IndexedDB here is temporary worker storage (undo caches), so the previous launch's is reclaimed before any editor or
 * worker can use the session. The folder goes before Chromium opens its storage, which happens after `ready`: far quicker
 * than clearing it through the session, and the page loads once it is gone. Local storage stays: the origin is the same on
 * every launch, so recent colours, palettes and the brush library last, as in the browser; settings, layout, hotkeys and
 * recovery live in native files (`scripts/smoke-storage.mjs`, and the restart smokes clear local storage to prove it).
 */
let browserStorageCleared = Promise.resolve();
if (!primaryInstance && pendingProtocol) app.quit();
else {
  browserStorageCleared = fs.rm(path.join(app.getPath('sessionData'), 'IndexedDB'), {recursive: true, force: true})
    .then(() => {}, error => console.warn('Temporary browser storage cleanup:', error.message));
  app.on('second-instance', (_event, argv) => {
    // Each ordinary launch owns its project. Protocol links still target the
    // primary workspace without opening an extra editor.
    for (const value of argv.filter(arg => /^stykanimate:\/\//i.test(arg))) handleProtocol(value);
  });
  app.on('open-url', (event, url) => { event.preventDefault(); handleProtocol(url); });
  app.on('open-file', (event, file) => { event.preventDefault(); queueOpenFile(file); });
  app.whenReady().then(start).catch(async (error) => {
    dialog.showErrorBox(t('desktop.main.stykanimateCouldNotStart'), error.message);
    app.quit();
  });
}

function trusted(event) {
  const url = event.senderFrame?.url || '';
  if (!window || event.sender !== window.webContents || !webHost || !webHost.owns(url)) {
    throw messageError(new Error(''), 'desktop.main.errors.thisOperationIsRestrictedToTheStykAnimateWorkspace', {});
  }
}

function handle(channel, listener) {
  ipcMain.handle(channel, async (...args) => {
    try { return await listener(...args); }
    catch (error) {
      // Electron only carries an Error's text across invoke; translate at that boundary.
      if (error?.messageKey) { const visible = new Error(t(error.messageKey, error.messageParams), {cause: error}); visible.name = error.name; throw visible; }
      throw error;
    }
  });
}

function sendAction(action) {
  if (!window || window.isDestroyed()) return;
  pushes.send('styk:menu-action', action);
}

function windowState() {
  return { maximized: window?.isMaximized() || false, fullscreen: window?.isFullScreen() || false, focused: window?.isFocused() || false };
}

function nativeMenu() {
  // Editor shortcuts belong to the renderer's customizable, focus-aware dispatcher.
  // Native accelerators would intercept disabled/reassigned keys and text editing.
  const item = (label, action) => ({ label, click: () => sendAction(action) });
  const template = [
    ...(process.platform === 'darwin' ? [{ role: 'appMenu' }] : []),
    { label: t('desktop.main.file'), submenu: [
      item(t('menu.newAnimation'), 'new'),
      item(t('desktop.main.newWindow'), 'new-window'),
      item(t('menu.openProject'), 'open'),
      { type: 'separator' },
      item(t('common.save'), 'save'),
      item(t('common.saveAs'), 'save-as'),
      item(t('desktop.main.saveFigure'), 'export-stkz'),
      item(t('common.export'), 'export'),
      { type: 'separator' },
      process.platform === 'darwin' ? { role: 'close' } : { role: 'quit' },
    ] },
    { label: t('desktop.main.edit'), submenu: [
      item(t('common.undo'), 'undo'), item(t('common.redo'), 'redo'),
      { type: 'separator' },
      item(t('common.cut'), 'cut'), item(t('common.copy'), 'copy'), item(t('common.paste'), 'paste'),
      item(t('common.duplicate'), 'duplicate'), item(t('common.delete'), 'delete'),
      { type: 'separator' }, item(t('desktop.main.selectAll'), 'select-all'),
    ] },
    { label: t('desktop.main.animation'), submenu: [
      item(t('desktop.main.playPause'), 'play'), item(t('timeline.addFrame'), 'add-frame'),
      item(t('desktop.main.previousFrame'), 'previous-frame'), item(t('desktop.main.nextFrame'), 'next-frame'),
      { type: 'separator' }, item(t('timeline.onion'), 'toggle-onion'),
    ] },
    { label: t('desktop.main.view'), submenu: [
      item(t('desktop.main.zoomIn'), 'zoom-in'), item(t('desktop.main.zoomOut'), 'zoom-out'),
      item(t('desktop.main.fitCanvas'), 'zoom-reset'), { type: 'separator' }, { role: 'togglefullscreen', accelerator: '' },
      ...(!app.isPackaged ? [{ role: 'toggleDevTools', accelerator: '' }] : []),
    ] },
    { label: t('desktop.main.help'), submenu: [item(t('menu.shortcuts'), 'help'), item(t('desktop.main.checkForUpdates'), 'check-updates'), item(t('desktop.main.whatSNew'), 'release-notes'), item(t('desktop.main.supportDevelopment'), 'donate'), item(t('desktop.main.aboutStykAnimate'), 'about')] },
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

async function readImportFile(file) {
  const started = performance.now();
  const extension = path.extname(file).toLowerCase();
  if (!['.piv', '.stk', '.styk', '.stkz', '.stykmov', '.json', '.nodes', '.nodemc', '.stknds', '.zip'].includes(extension)) throw messageError(new Error(''), 'desktop.main.errors.chooseAStykAnimatePivotOrStickNodesFile', {});
  const limit = ['.styk', '.stkz', '.stykmov', '.json'].includes(extension) ? MAX_FILE_BYTES : 128 * 1024 * 1024;
  const stat = await fs.stat(file);
  if (!stat.isFile()) throw messageError(new Error(''), 'desktop.main.errors.chooseAnAnimationOrStickFigureFile', {});
  if (stat.size > limit) throw messageError(new Error(''), 'desktop.main.errors.thisFileExceedsTheValueMBImportLimit', {value: limit / 1024 / 1024});
  const bytes = await fs.readFile(file);
  if (bytes.length > limit) throw messageError(new Error(''), 'desktop.main.errors.thisFileGrewPastTheImportLimitWhileBeingRead', {});
  app.addRecentDocument(file);
  await rememberRecent(file);
  // The renderer transfers these compact source bytes to its import worker.
  // Expanded JSON is never parsed or transported through Electron main.
  return {
    // A file this large owns its buffer: sent as it is, not copied.
    bytes: bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength ? bytes.buffer : bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength),
    filename: path.basename(file),
    nativePath: file,
    openToken: projectFiles.rememberOpen(path.resolve(file)),
    kind: extension === '.stykmov' ? 'stykmov' : extension === '.stkz' ? 'stkz' : extension === '.stk' ? 'stk' : extension === '.piv' ? 'piv' : 'styk',
    sourceBytes: bytes.length,
    timings: { native_read_ms: +(performance.now() - started).toFixed(3) },
  };
}

async function rememberRecent(file) {
  if (!recentFiles || !/\.(piv|stk|styk|stkz|stykmov|json|nodes|nodemc|stknds|zip)$/i.test(file)) return;
  // A damaged preferences directory must not turn a completed save into failure.
  try { await recentFiles.remember(path.resolve(file)); }
  catch (error) { console.warn('Recent files could not be updated:', error.message); }
  // Home's project list (desktop/project-library.cjs) follows the same opens and saves.
  try { await projectLibrary?.remember(path.resolve(file)); }
  catch (error) { console.warn('The project list could not be updated:', error.message); }
}

async function queueOpenFile(file) {
  if (!window || !webHost) { pendingFiles.push(file); return; }
  try { pushes.send('styk:file-opened', await readImportFile(file)); }
  catch (error) { dialog.showErrorBox(t('desktop.main.unableToOpenFile'), error.message); }
}

// Opens and links that came before the window existed go to the page once it does; the page's listeners may not be on yet, which `pushes` waits for.
async function flushPendingOpens() {
  if (pendingProtocol) { const value = pendingProtocol; pendingProtocol = null; handleProtocol(value); }
  const files = pendingFiles.splice(0);
  for (const file of files) await queueOpenFile(file);
}

function documentActionCurrent(checkpoint) {
  return checkpoint === undefined || Boolean(checkpoint && typeof checkpoint.revision === 'string' &&
    typeof checkpoint.saved === 'boolean' && checkpoint.revision === documentState.revision &&
    (!checkpoint.saved || !documentState.dirty));
}

/** The question asked before unsaved work is closed: one project by its name, several by their count. */
function unsavedPrompt({ restart = false } = {}) {
  const several = documentState.unsaved > 1;
  return {
    message: several ? t('desktop.main.saveChangesToProjects', {count: documentState.unsaved})
      : t('desktop.main.saveChangesToName', {name: documentState.unsavedName || documentState.name}),
    several,
    buttons: several
      ? [t(restart ? 'desktop.main.saveAllAndRestart' : 'desktop.main.saveAll'), t('desktop.main.cancel'), t(restart ? 'desktop.main.discardAllAndRestart' : 'desktop.main.discardAll')]
      : [t(restart ? 'desktop.main.saveAndRestart' : 'common.save'), t('desktop.main.cancel'), t(restart ? 'desktop.main.discardAndRestart' : 'desktop.main.discard')],
  };
}

function registerIpc() {
  handle('styk:update-state', event => { trusted(event); return updates.snapshot(); });
  handle('styk:update-check', event => { trusted(event); void updates.check(); return updates.snapshot(); });
  handle('styk:update-releases', event => { trusted(event); return shell.openExternal(RELEASES_URL); });
  handle('styk:donate', event => { trusted(event); return shell.openExternal(DONATE_URL); });
  handle('styk:release-history', event => { trusted(event); return getReleaseHistory(); });
  handle('styk:release-info', (event, startup = false) => {
    trusted(event);
    if (startup && startupShown) return null;
    if (startup) startupShown = true;
    return { ...releaseInfo, version: app.getVersion() };
  });
  handle('styk:update-restart', (event, checkpoint) => {
    trusted(event);
    if (!documentActionCurrent(checkpoint)) return false;
    return updates.restart(async () => {
      if (!documentActionCurrent(checkpoint)) return false;
      const revision = documentState.revision;
      if (documentState.dirty) {
        const prompt = unsavedPrompt({ restart: true });
        const answer = await dialog.showMessageBox(window, {
          type: 'question', title: t('desktop.main.restartToUpdate'), message: prompt.message,
          detail: t('desktop.main.stykanimateWillCloseInstallTheDownloadedUpdateAndReopen'),
          buttons: prompt.buttons, defaultId: 0, cancelId: 1,
        });
        if (answer.response === 0) { sendAction('save-and-update'); return false; }
        if (answer.response !== 2) return false;
      }
      if (stats && !statsClosed) { await stats.close().catch(() => {}); statsClosed = true; }
      if (documentState.revision !== revision || !documentActionCurrent(checkpoint)) return false;
      quitting = true;
      return true;
    }, () => { quitting = false; });
  });
  const withStats = handler => async (event, ...args) => { trusted(event); await statsReady; if (!stats) throw messageError(new Error(''), 'desktop.main.errors.privacySettingsAreUnavailablePleaseRestartStykAnimate', {}); return handler(...args); };
  const support = new SupportService({ directory: app.getPath('userData'), version: app.getVersion(), development: !app.isPackaged });
  handle('styk:support-context', event => { trusted(event); return support.context(); });
  handle('styk:support-live', (event, id) => { trusted(event); return support.connectLive(id, value => { if (!event.sender.isDestroyed()) event.sender.send('styk:support-live-event', value); }); });
  handle('styk:support-live-close', (event, connection) => { trusted(event); if (Number.isSafeInteger(connection)) support.closeLive(connection); });
  app.on('browser-window-created', (_event, createdWindow) => createdWindow.on('closed', () => support.closeLive()));
  handle('styk:support-save-state', (event, value) => { trusted(event); return support.saveState(value); });
  handle('styk:support-request', (event, value) => { trusted(event); return support.request(value); });
  handle('styk:support-copy-access', async event => { trusted(event); clipboard.writeText(await support.accessLink()); return { copied: true }; });
  handle('styk:support-restore', (event, key) => { trusted(event); return support.restore(key); });
  handle('styk:support-download', async (event, value) => {
    trusted(event);
    if (!/^[a-f0-9]{32}$/.test(value?.threadId || '') || !/^[a-f0-9]{32}$/.test(value?.fileId || '')) throw messageError(new Error(''), 'desktop.main.errors.invalidAttachment', {});
    const result = await support.request({ path: `/threads/${value.threadId}/files/${value.fileId}` });
    if (!result.ok) throw messageError(new Error(''), 'desktop.main.errors.attachmentCouldNotBeDownloaded', {});
    const encoded = /filename\*=UTF-8''([^;]+)/.exec(result.disposition)?.[1];
    let name = 'attachment'; try { if (encoded) name = path.basename(decodeURIComponent(encoded)); } catch { /* Safe fallback. */ }
    const destination = await dialog.showSaveDialog(window, { title: t('desktop.main.saveReportAttachment'), defaultPath: name });
    if (destination.canceled || !destination.filePath) return { saved: false };
    await atomicWrite(destination.filePath, Buffer.from(result.bytes)); return { saved: true };
  });
  // Statistics (docs/STATISTICS.md): the bridge's calls, and nothing else of the service.
  handle('styk:stats-state', withStats(() => stats.getState()));
  handle('styk:stats-enabled', withStats(on => stats.setEnabled(on)));
  handle('styk:stats-notice-seen', withStats(() => stats.markNoticeSeen()));
  handle('styk:stats-notice-shown', withStats(() => stats.markNoticeShown()));
  handle('styk:stats-session', withStats((summary, facts) => stats.recordSession(summary, facts)));
  handle('styk:stats-report', withStats(report => stats.recordReport(report)));
  handle('styk:stats-preview', withStats(() => stats.preview()));
  const SERVICE_ROUTES = Object.freeze({ home: '/', download: '/download/', privacy: '/privacy/' });
  handle('styk:service-page', (event, page) => {
    trusted(event);
    const route = typeof page === 'string' && Object.hasOwn(SERVICE_ROUTES, page) ? SERVICE_ROUTES[page] : null;
    if (!route) throw messageError(new Error(''), 'desktop.main.errors.unknownStykAnimatePage', {});
    const site = statsEndpoint(!app.isPackaged ? process.env.STYK_SITE_URL || serviceConfig.siteUrl : serviceConfig.siteUrl, !app.isPackaged);
    if (!site) throw messageError(new Error(''), 'desktop.main.errors.thePublicWebsiteIsNotConfiguredYetContactAleRipresoGmailCom', {});
    return shell.openExternal(site + route);
  });
  for (const [channel, method] of [['list','list'], ['mkdir','createFolder'], ['thumbnail','thumbnail'], ['save-begin','beginSave'], ['write','write'], ['finish','finish'], ['cancel','cancel'], ['read-begin','beginRead'], ['read','read'], ['change','change']])
    handle(`styk:library-${channel}`, (event, ...args) => { trusted(event); return library[method](...args); });
  handle('styk:library-reveal', async (event, folder = '') => { trusted(event); const error = await shell.openPath(await library.folder(folder)); if (error) throw new Error(error); });
  handle('styk:library-trash', (event, relative) => { trusted(event); return library.trash(relative, target => shell.trashItem(target)); });
  handle('styk:library-thumbnail-cache', (event, options) => { trusted(event); return library.cacheThumbnail(options); });
  // The community library (desktop/public-library.cjs): what people share on the website, read through its API.
  // Which assets were already downloaded once (public ids only): the site counts each person's first download of an asset, no more.
  const communityDownloads = new DownloadLedger(new WorkspacePreferences(app.getPath('userData'), { filename: 'community-downloads.json', maxBytes: 128 * 1024 }));
  const publicLibrary = new PublicLibrary({site: process.env.STYK_PUBLIC_LIBRARY_URL, downloads: communityDownloads});
  handle('styk:public-library-list', (event, refresh = false) => { trusted(event); return publicLibrary.catalog({refresh: refresh === true}); });
  handle('styk:public-library-preview', (event, id) => { trusted(event); return publicLibrary.preview(id); });
  handle('styk:public-library-read', async (event, id) => {
    trusted(event); const {name, bytes} = await publicLibrary.asset(id);
    return {name, bytes: toArrayBuffer(bytes)};
  });
  handle('styk:public-library-save', async (event, options) => {
    trusted(event);
    // The panel converts the website's poster to the PNG preview the library keeps; the store validates it.
    const {item, extension, bytes} = await publicLibrary.asset(options?.id);
    return library.saveBytes({folder: typeof options?.folder === 'string' ? options.folder : '', name: item.name, extension, kind: item.kind, thumbnail: options?.thumbnail, bytes});
  });
  handle('styk:public-library-page', (event, id) => { trusted(event); return shell.openExternal(publicLibrary.pageFor(id)); });
  // Game art (docs/GAME-ART.md, "Desktop"): the store of unpacked packs under user data, and where packs come from. The page
  // names versions and packs by id and store files by their fixed names; no path crosses, and the network is this process's.
  const gameArtRoot = process.env.STYK_GAME_ART_DIR || path.join(app.getPath('userData'), 'game-art');
  gameArt = new GameArtStore(gameArtRoot);
  gameArtSources = new GameArtSources({ downloads: path.join(gameArtRoot, 'downloads'), services: process.env.STYK_GAME_ART_SERVICES,
    // The mob shapes are read by the page's own reader (src/game-art/web-shapes.mjs), loaded from where the page is.
    webRoot: app.isPackaged ? path.join(process.resourcesPath, 'web') : APP_ROOT,
    gameDirs: defaultGameDirs({ appData: app.getPath('appData'), home: os.homedir(), override: process.env.STYK_GAME_INSTALL_DIR }) });
  for (const [channel, method] of [['status', 'gameArtStatus'], ['write-begin', 'beginPackWrite'], ['write', 'writePackEntry'], ['write-batch', 'writePackEntries'], ['write-finish', 'finishPackWrite'],
    ['write-cancel', 'cancelPackWrite'], ['read', 'readGameArt'], ['order', 'setPackOrder'], ['remove', 'removePack']])
    handle(`styk:game-art-${channel}`, (event, ...args) => { trusted(event); return gameArt[method](...args); });
  for (const [channel, method] of [['installed', 'findInstalledGame'], ['game-read', 'beginGameRead'], ['download', 'beginDownload'], ['skin', 'skinByName'],
    ['source-read', 'readSourceChunk'], ['source-cancel', 'cancelSourceRead']])
    handle(`styk:game-art-${channel}`, (event, ...args) => { trusted(event); return gameArtSources[method](...args); });
  // The store's folder in the file manager ("Show in folder"); the page learns no path.
  handle('styk:game-art-reveal', async event => { trusted(event); await gameArt.init(); const error = await shell.openPath(gameArtRoot); if (error) throw new Error(error); });
  handle('styk:game-art-pick-pack', async event => {
    trusted(event);
    const result = await dialog.showOpenDialog(window, { title: t('desktop.main.chooseAResourcePack'), properties: ['openFile'], filters: [{ name: t('desktop.main.resourcePacks'), extensions: ['zip', 'mcpack'] }] });
    return result.canceled || !result.filePaths[0] ? null : gameArtSources.beginPackRead(result.filePaths[0]);
  });
  // The page's listeners for what the main process pushes are on: everything held until now goes out.
  handle('styk:page-listening', event => { trusted(event); pushes.listen(); return true; });
  handle('styk:public-library-link', event => { trusted(event); const id = publicLibraryLink; publicLibraryLink = null; return id; });
  recentFiles = new RecentFiles({directory: app.getPath('userData'), limit: 20});
  handle('styk:recent-list', event => { trusted(event); return recentFiles.list(); });
  handle('styk:recent-open', async (event, id) => { trusted(event); return readImportFile(await recentFiles.resolve(id)); });
  handle('styk:recent-clear', event => { trusted(event); return recentFiles.clear(); });
  // Home's projects (desktop/project-library.cjs): the renderer names a project by its opaque id, never by a path.
  projectLibrary = new ProjectLibrary({directory: path.join(app.getPath('userData'), 'project-library')});
  handle('styk:projects-list', event => { trusted(event); return projectLibrary.list({open: [...projectFiles.documents.values()]}); });
  handle('styk:projects-open', async (event, id) => { trusted(event); return readImportFile(await projectLibrary.resolve(id)); });
  handle('styk:projects-update', (event, id, changes) => { trusted(event); return projectLibrary.update(id, changes && typeof changes === 'object' ? changes : {}); });
  handle('styk:projects-remove', (event, id) => { trusted(event); return projectLibrary.remove(id); });
  handle('styk:projects-reveal', async (event, id) => { trusted(event); shell.showItemInFolder(await projectLibrary.location(id)); return true; });
  handle('styk:projects-preview', (event, id) => { trusted(event); return projectLibrary.preview(id); });
  // The picture and counts of the project in front: its save target is known here, so no path crosses the bridge.
  handle('styk:projects-preview-set', (event, options) => {
    trusted(event);
    const document = projectFiles.requireCurrent(options?.documentToken);
    return document.filename ? projectLibrary.setPreview(document.filename, {thumbnail: options?.thumbnail, stats: options?.stats}) : {stored: false};
  });
  handle('styk:projects-folder', (event, change) => {
    trusted(event);
    if (change?.action === 'create') return projectLibrary.createFolder(change.name);
    if (change?.action === 'rename') return projectLibrary.renameFolder(change.name, change.to);
    if (change?.action === 'delete') return projectLibrary.deleteFolder(change.name);
    throw messageError(new Error(''), 'desktop.projectLibrary.errors.unknownFolderChange', {});
  });
  handle('styk:clipboard-text-read', event => {
    trusted(event); const text = clipboard.readText();
    if (text.length > 100) throw messageError(new Error(''), 'desktop.main.errors.theClipboardDoesNotContainAShortSegmentValue', {});
    return text;
  });
  handle('styk:clipboard-text-write', (event, text) => {
    trusted(event);
    if (typeof text !== 'string' || text.length > 100) throw messageError(new Error(''), 'desktop.main.errors.segmentClipboardTextMustContainAtMost100Characters', {});
    clipboard.writeText(text); return true;
  });
  const encoderRoot = app.isPackaged ? process.resourcesPath : path.join(APP_ROOT, 'build');
  audioImports = new AudioService({encoderPath: path.join(encoderRoot, 'video-encoder', process.platform === 'win32' ? 'ffmpeg.exe' : 'ffmpeg'), tempRoot: app.getPath('temp')});
  for (const [channel, method] of [['audio-begin','begin'],['audio-write','write'],['audio-finish','finish'],['audio-read','read'],['audio-cancel','cancel']])
    handle(`styk:${channel}`, (event, ...args) => { trusted(event); return audioImports[method](...args); });
  videoExports = new VideoExportService({encoderPath: path.join(encoderRoot, 'video-encoder', process.platform === 'win32' ? 'ffmpeg.exe' : 'ffmpeg'), tempRoot: app.getPath('temp')});
  for (const [channel, method] of [
    ['video-capabilities', 'capabilities'], ['video-begin', 'begin'], ['video-frame-begin', 'beginFrame'], ['video-frame-chunk', 'writeFrameChunk'],
    ['video-frame-end', 'endFrame'], ['video-finish', 'finish'], ['video-read', 'read'], ['video-cancel', 'cancel'], ['video-audio-chunk', 'writeAudioChunk'],
  ]) handle(`styk:${channel}`, (event, ...args) => { trusted(event); return videoExports[method](...args); });
  handle('styk:video-save', async (event, token, options) => {
    trusted(event);
    const filters = saveFilters(options, 'webm');
    const result = await dialog.showSaveDialog(window, {
      title: t('desktop.main.saveVideo'), defaultPath: path.basename(String(options?.defaultPath || 'video.webm')), filters,
      properties: ['createDirectory', 'showOverwriteConfirmation'],
    });
    if (result.canceled || !result.filePath) { await videoExports.cancel(token).catch(() => {}); return { saved: false }; }
    return videoExports.save(token, result.filePath);
  });
  const vfwRoot = app.isPackaged ? path.join(process.resourcesPath, 'vfw') : path.join(APP_ROOT, 'native', 'bin');
  vfwExports = new VfwExportService({helperPaths: {x86: path.join(vfwRoot, 'x86', 'styk-vfw.exe'), x64: path.join(vfwRoot, 'x64', 'styk-vfw.exe')}, tempRoot: app.getPath('temp')});
  for (const [channel, method] of [
    ['vfw-capabilities', 'capabilities'], ['vfw-begin', 'begin'], ['vfw-frame-begin', 'beginFrame'], ['vfw-frame-chunk', 'writeFrameChunk'],
    ['vfw-frame-end', 'endFrame'], ['vfw-finish', 'finish'], ['vfw-read', 'read'], ['vfw-cancel', 'cancel'],
  ]) handle(`styk:${channel}`, (event, ...args) => { trusted(event); return vfwExports[method](...args); });
  handle('styk:vfw-save', async (event, token, options) => {
    trusted(event);
    const filters = saveFilters(options, 'avi');
    const result = await dialog.showSaveDialog(window, {
      title: t('desktop.main.saveVideo'), defaultPath: path.basename(String(options?.defaultPath || 'video.avi')), filters,
      properties: ['createDirectory', 'showOverwriteConfirmation'],
    });
    if (result.canceled || !result.filePath) { await vfwExports.cancel(token).catch(() => {}); return { saved: false }; }
    return vfwExports.save(token, result.filePath);
  });
  handle('styk:vfw-configure', async (event, options) => {
    trusted(event); const owner = window;
    const handle = owner.getNativeWindowHandle();
    const hwnd = (handle.length >= 8 ? handle.readBigUInt64LE() : BigInt(handle.readUInt32LE())).toString();
    try { return await vfwExports.configure(options, hwnd); }
    finally { if (!owner.isDestroyed()) { owner.setEnabled(true); owner.focus(); } }
  });
  const recovery = new RecoveryStore(instanceDirectory);
  const sharedClipboard = new SharedClipboard(clipboard);
  for (const [channel, method] of [['write-begin', 'beginWrite'], ['write', 'write'], ['finish', 'finish'], ['read-begin', 'beginRead'], ['read', 'read'], ['cancel', 'cancel']])
    handle(`styk:shared-clipboard-${channel}`, (event, ...args) => { trusted(event); return sharedClipboard[method](...args); });
  app.on('will-quit', () => sharedClipboard.dispose());
  handle('styk:new-window', event => {
    trusted(event);
    return new Promise((resolve, reject) => {
      const child = spawn(process.execPath, app.isPackaged ? [] : [APP_ROOT], {detached: true, stdio: 'ignore', windowsHide: true, env: process.env});
      child.once('error', reject);
      child.once('spawn', () => { child.unref(); resolve(true); });
    });
  });
  const preferences = new WorkspacePreferences(app.getPath('userData'));
  const editorSettings = sharedEditorSettings ?? new WorkspacePreferences(app.getPath('userData'), { filename: 'editor-settings.json' });
  // The person's effect presets (src/vfx-user-presets.mjs): their own file, so they never crowd the 16 KB settings.
  const vfxPresets = new WorkspacePreferences(app.getPath('userData'), { filename: 'vfx-presets.json', maxBytes: 1024 * 1024 });
  const fonts = new FontService();
  handle('styk:fonts-list', event => { trusted(event); return fonts.listFonts(); });
  handle('styk:fonts-read', async (event, id) => {
    trusted(event); const bytes = await fonts.readFont(id);
    return toArrayBuffer(bytes);
  });
  handle('styk:workspace-preferences-get', (event) => { trusted(event); return preferences.get(); });
  handle('styk:workspace-preferences-set', (event, value) => { trusted(event); return preferences.set(value); });
  handle('styk:editor-settings-get', (event) => { trusted(event); return editorSettings.get(); });
  handle('styk:editor-settings-set', async (event, value) => {
    trusted(event);
    await editorSettings.set(value);
    if (useLocale(value?.locale)) nativeMenu();
    return {saved: true};
  });
  handle('styk:vfx-presets-get', (event) => { trusted(event); return vfxPresets.get(); });
  handle('styk:vfx-presets-set', (event, value) => { trusted(event); return vfxPresets.set(value); });
  // A file already committed whose clean-up failed: a problem for statistics, never a failed save.
  fileStreams = new FileStreams({onCommitError: error => stats?.recordReport({kind: 'problem', type: 'error', message: /^\w{1,40}$/.test(error?.code ?? '') ? error.code : 'Error',
    stack: [], doing: 'saving', trail: [], times: 1})});
  const projectTransfers = new Map();
  let projectRequestPending = false;
  // A save belongs to the project in front: bringing another one there ends what the previous one had in flight.
  const cancelProjectTransfers = async () => {
    const stale = [...projectTransfers.keys()];
    projectTransfers.clear();
    await Promise.all(stale.map((token) => fileStreams.cancel(token)));
  };
  // A recovery copy by the name the renderer was given (`recovery` is the single copy of earlier versions).
  // An open project's copy is never listed, so it can be neither restored twice nor discarded from under it.
  const spareRecovery = async (id) => {
    const slot = id === 'recovery' ? null : id;
    const record = typeof id === 'string' && !projectFiles.recoverySlots.has(slot) ? (await recovery.list()).find(item => item.slot === slot) : null;
    if (!record) throw messageError(new Error(''), 'desktop.recovery.errors.thisRecoveryCopyIsNoLongerAvailable', {});
    return record;
  };
  handle('styk:document-activate', async (event, options) => {
    trusted(event);
    const restored = options?.recoveryId === undefined || options?.recoveryId === null ? undefined : (await spareRecovery(options.recoveryId)).slot;
    const document = projectFiles.activate(options || {}, { recovery: restored });
    await cancelProjectTransfers();
    return document;
  });
  handle('styk:document-select', async (event, documentToken) => {
    trusted(event);
    const document = projectFiles.select(documentToken);
    await cancelProjectTransfers();
    return document;
  });
  handle('styk:document-release', (event, documentToken) => { trusted(event); return projectFiles.release(documentToken); });
  handle('styk:project-write-begin', async (event, options) => {
    trusted(event);
    fileStreams.validateSize(options?.size);
    const document = projectFiles.requireCurrent(options?.documentToken);
    for (const token of projectTransfers.keys()) if (!fileStreams.jobs.has(token)) projectTransfers.delete(token);
    if (projectRequestPending || projectTransfers.size) throw messageError(new Error(''), 'desktop.main.errors.aProjectSaveIsAlreadyInProgress', {});
    projectRequestPending = true;
    try {
      let destination = document.filename;
      if (options.saveAs || !destination) {
        const result = await dialog.showSaveDialog(window, {
          title: t(options.saveAs ? 'common.saveAs' : 'desktop.main.saveAnimation'),
          defaultPath: destination || path.basename(String(options.defaultPath || 'Untitled.styk')),
          filters: [{ name: t('desktop.main.stykanimateProject'), extensions: ['styk'] }],
          properties: ['createDirectory', 'showOverwriteConfirmation'],
        });
        if (result.canceled || !result.filePath) return null;
        destination = projectFiles.validateDestination(result.filePath);
      }
      projectFiles.requireCurrent(document.documentToken);
      const transfer = await fileStreams.beginWrite({ destination, size: options.size, onCommit: async () => {
        // A document switch invalidates old capabilities, including pending dialogs.
        if (projectFiles.current?.documentToken === document.documentToken) projectFiles.commit(document.documentToken, destination);
        app.addRecentDocument(destination);
        await rememberRecent(destination);
      } });
      try { projectFiles.requireCurrent(document.documentToken); }
      catch (error) { await fileStreams.cancel(transfer.token); throw error; }
      projectTransfers.set(transfer.token, document.documentToken);
      return { ...transfer, filename: path.basename(destination), documentToken: document.documentToken };
    } finally { projectRequestPending = false; }
  });
  // One write at a time per recovery copy; a newer snapshot of the same project replaces the one in flight.
  const recoveryWrites = new Map();
  const cancelRecoveryWrite = async (slot) => {
    const token = recoveryWrites.get(slot);
    if (token === undefined) return;
    recoveryWrites.delete(slot);
    await fileStreams.cancel(token);
  };
  const forgetRecoveryWrite = (token) => { for (const [slot, value] of recoveryWrites) if (value === token) recoveryWrites.delete(slot); };
  let recoveryControl = Promise.resolve();
  function controlRecovery(operation) {
    const result = recoveryControl.then(operation);
    recoveryControl = result.catch(() => {});
    return result;
  }
  const saveFilters = (options, fallback = 'styk') => (Array.isArray(options?.filters) ? options.filters.slice(0, 8).map((filter) => ({
    name: String(filter.name || 'File').slice(0, 80),
    extensions: Array.isArray(filter.extensions) ? filter.extensions.filter((ext) => /^[a-z0-9*]{1,12}$/i.test(ext)) : [],
  })).filter((filter) => filter.extensions.length) : [{ name: t('desktop.main.stykanimateProject'), extensions: [fallback] }]);
  handle('styk:file-write-begin', async (event, options) => {
    trusted(event);
    const stream = options?.stream === true;
    if (stream) fileStreams.validateStreamSize(options?.size); else fileStreams.validateSize(options?.size);
    const filters = saveFilters(options);
    const result = await dialog.showSaveDialog(window, {
      title: t('desktop.main.saveAnimation'), defaultPath: path.basename(String(options.defaultPath || 'Untitled.styk')), filters,
      properties: ['createDirectory', 'showOverwriteConfirmation'],
    });
    if (result.canceled || !result.filePath) return null;
    return fileStreams.beginWrite({ destination: result.filePath, size: stream ? (options.size ?? null) : options.size, stream, onCommit: async () => {
      app.addRecentDocument(result.filePath);
      await rememberRecent(result.filePath);
    } });
  });
  handle('styk:recovery-write-begin', async (event, options) => {
    trusted(event);
    fileStreams.validateSize(options?.size);
    if (!options.size) throw messageError(new Error(''), 'desktop.main.errors.recoveryDataIsEmpty', {});
    // A project's copy is named by its document; without one the write is the single copy of earlier versions.
    const slot = options.documentToken === undefined || options.documentToken === null ? null : projectFiles.require(options.documentToken).recovery;
    return controlRecovery(async () => {
      await cancelRecoveryWrite(slot);
      const result = await fileStreams.beginWrite({ destination: recovery.paths(slot).file, size: options.size, onCommit: async () => {
        await recovery.updateMetadata(options.name, slot);
        await recovery.prune(projectFiles.recoverySlots);
      } });
      recoveryWrites.set(slot, result.token);
      return result;
    });
  });
  handle('styk:file-write-chunk', (event, token, bytes) => { trusted(event); return fileStreams.write(token, bytes); });
  handle('styk:file-write-patch', (event, token, offset, bytes) => { trusted(event); return fileStreams.patch(token, offset, bytes); });
  handle('styk:file-write-finish', async (event, token) => {
    trusted(event);
    const documentToken = projectTransfers.get(token);
    if (documentToken) projectFiles.requireCurrent(documentToken);
    try {
      const result = await fileStreams.finish(token);
      forgetRecoveryWrite(token);
      return documentToken ? { ...result, documentToken, filename: path.basename(result.path) } : result;
    } finally { if (!fileStreams.jobs.has(token)) projectTransfers.delete(token); }
  });
  handle('styk:file-write-cancel', async (event, token) => {
    trusted(event);
    const result = await fileStreams.cancel(token);
    projectTransfers.delete(token);
    forgetRecoveryWrite(token);
    return result;
  });
  const describeRecovery = ({ slot, ...record }) => ({ id: slot ?? 'recovery', ...record });
  // The newest copy, whoever owns it: what a single-project caller means by "the recovery".
  handle('styk:recovery-info', async (event) => {
    trusted(event);
    const [newest] = await recovery.list();
    if (!newest) return null;
    const { slot, ...info } = newest;
    return info;
  });
  // The copies no open project owns: what a start after a crash can offer to restore.
  handle('styk:recovery-list', async (event) => {
    trusted(event);
    const owned = projectFiles.recoverySlots;
    return (await recovery.list()).filter(record => !owned.has(record.slot)).map(describeRecovery);
  });
  handle('styk:recovery-read-begin', async (event, id) => {
    trusted(event);
    const record = id === undefined || id === null ? (await recovery.list())[0] : await spareRecovery(id);
    if (!record) return null;
    const transfer = await fileStreams.beginRead(recovery.paths(record.slot).file);
    return transfer ? { ...describeRecovery(record), ...transfer } : null;
  });
  handle('styk:file-read-chunk', (event, token) => { trusted(event); return fileStreams.read(token); });
  handle('styk:file-read-close', (event, token) => { trusted(event); return fileStreams.closeRead(token); });
  handle('styk:recovery-save', (event, options) => {
    trusted(event);
    return controlRecovery(async () => {
      await cancelRecoveryWrite(null);
      return recovery.save(options);
    });
  });
  handle('styk:recovery-get', (event) => { trusted(event); return recovery.get(); });
  // {documentToken}: that open project's copy (it was saved or closed). {id}: a listed copy the person discards.
  // Nothing: every copy, as a single-project caller's "delete the recovery" always meant.
  handle('styk:recovery-delete', async (event, target) => {
    trusted(event);
    if (target === undefined || target === null) return controlRecovery(async () => {
      for (const slot of [...recoveryWrites.keys()]) await cancelRecoveryWrite(slot);
      return recovery.deleteAll();
    });
    const slot = typeof target.documentToken === 'string' ? projectFiles.require(target.documentToken).recovery : (await spareRecovery(target.id)).slot;
    return controlRecovery(async () => {
      await cancelRecoveryWrite(slot);
      return recovery.delete(slot);
    });
  });
  handle('styk:open-file', async (event) => {
    trusted(event);
    const result = await dialog.showOpenDialog(window, { title: t('desktop.main.openAnimationOrStickFigure'), properties: ['openFile'], filters: fileFilters() });
    return result.canceled ? null : readImportFile(result.filePaths[0]);
  });
  handle('styk:save-file', async (event, options) => {
    trusted(event);
    if (!options || typeof options !== 'object') throw messageError(new Error(''), 'desktop.main.errors.saveOptionsAreRequired', {});
    let data;
    if (typeof options.data === 'string') {
      if (!['base64', 'utf8', undefined].includes(options.encoding)) throw messageError(new Error(''), 'desktop.main.errors.unsupportedFileEncoding', {});
      data = Buffer.from(options.data, options.encoding || 'utf8');
    } else if (options.data instanceof Uint8Array || Array.isArray(options.data)) data = Buffer.from(options.data);
    else throw messageError(new Error(''), 'desktop.main.errors.theFileMustContainTextOrBytes', {});
    if (data.byteLength > MAX_FILE_BYTES) throw messageError(new Error(''), 'desktop.main.errors.thisExportExceedsThe256MBLimit', {});
    const filters = Array.isArray(options.filters) ? options.filters.slice(0, 8).map((filter) => ({
      name: String(filter.name || 'File').slice(0, 80),
      extensions: Array.isArray(filter.extensions) ? filter.extensions.filter((ext) => /^[a-z0-9*]{1,12}$/i.test(ext)) : [],
    })).filter((filter) => filter.extensions.length) : [{ name: t('desktop.main.stykanimateProject'), extensions: ['styk'] }];
    const result = await dialog.showSaveDialog(window, {
      title: t('desktop.main.saveAnimation'),
      defaultPath: path.basename(String(options.defaultPath || 'Untitled.styk')),
      filters,
      properties: ['createDirectory', 'showOverwriteConfirmation'],
    });
    if (result.canceled || !result.filePath) return null;
    // Only the path selected by the native dialog is writable through this API.
    await atomicWrite(result.filePath, data);
    app.addRecentDocument(result.filePath);
    await rememberRecent(result.filePath);
    return { saved: true, path: result.filePath };
  });
  handle('styk:window', (event, action, checkpoint) => {
    trusted(event);
    if (action === 'minimize') window.minimize();
    else if (action === 'maximize') window.isMaximized() ? window.unmaximize() : window.maximize();
    else if (action === 'close') {
      if (!documentActionCurrent(checkpoint)) return false;
      window.close();
    }
    else throw messageError(new Error(''), 'desktop.main.errors.unknownWindowAction', {});
    return windowState();
  });
  handle('styk:window-state', (event) => { trusted(event); return windowState(); });
  // The sample list and the bytes of one sample, under the rules in samples.cjs.
  handle('styk:samples-list', async (event) => {
    trusted(event);
    return listSamples(await sampleRoot({ appRoot: APP_ROOT, packaged: app.isPackaged }));
  });
  handle('styk:sample-read', async (event, relative) => {
    trusted(event);
    return readSample(await sampleRoot({ appRoot: APP_ROOT, packaged: app.isPackaged }), relative);
  });
  ipcMain.on('styk:memory-bytes', (event) => {
    try { trusted(event); event.returnValue = os.totalmem(); }
    catch { event.returnValue = 0; }
  });
  handle('styk:document-state', (event, state) => {
    trusted(event);
    const name = String(state?.name || 'Untitled').slice(0, 180), dirty = Boolean(state?.dirty);
    const unsaved = Number.isSafeInteger(state?.unsaved) ? Math.max(dirty ? 1 : 0, Math.min(64, state.unsaved)) : dirty ? 1 : 0;
    documentState = { name, dirty, revision: String(state?.revision || '').slice(0, 160), unsaved,
      unsavedName: String(state?.unsavedName || name).slice(0, 180) };
    stats?.noteUnsaved(dirty);
    // The title names the project in front; its dot is that project's own.
    window.setTitle(`${(state?.activeDirty ?? dirty) ? '• ' : ''}${name} — StykAnimate`);
    window.setDocumentEdited(dirty);
  });
}

/**
 * Where the window starts: 'editor' when it opens with a file (Home would only flash before it), or what
 * STYK_STARTUP_VIEW says ('home' or 'editor': scripts that drive the editor ask for it). Otherwise the
 * person's setting decides, in the renderer (src/home/home.mjs).
 */
function startupView() {
  const asked = process.env.STYK_STARTUP_VIEW;
  if (asked === 'home' || asked === 'editor') return asked;
  return pendingFiles.length || pendingProtocol ? 'editor' : null;
}

/** `storageCleared` settles when the previous launch's browser storage is gone: the page loads after it. */
async function createWindow(storageCleared = Promise.resolve()) {
  const view = startupView();
  if (developer) developerTools ??= developer.startDevtools({ appRoot: APP_ROOT, page: () => window?.webContents ?? null, openFile: queueOpenFile });
  window = new BrowserWindow({
    width: 1560, height: 1000, minWidth: 1000, minHeight: 680,
    ...(backgroundWindow ? { x: -20000, y: -20000, skipTaskbar: true } : {}),
    backgroundColor: '#0a0b0f', show: false,
    title: 'StykAnimate',
    icon: path.join(__dirname, 'assets', 'stykanimate.png'),
    frame: process.platform === 'darwin',
    ...(process.platform === 'darwin' ? { titleBarStyle: 'hidden', trafficLightPosition: { x: 14, y: 16 } } : {}),
    autoHideMenuBar: process.platform !== 'darwin',
    webPreferences: {
      preload: path.join(__dirname, 'preload.cjs'),
      contextIsolation: true, nodeIntegration: false, sandbox: true,
      webSecurity: true, allowRunningInsecureContent: false,
      backgroundThrottling: !backgroundWindow, spellcheck: false,
      additionalArguments: [`--styk-memory-bytes=${os.totalmem()}`, ...(view ? [`--styk-startup-view=${view}`] : []), ...(developerTools ? [developerTools.preloadArgument] : [])],
    },
  });
  window.webContents.setWindowOpenHandler(({ url }) => {
    if (/^https:\/\/(?:github\.com|pivotanimator\.net)\//.test(url)) shell.openExternal(url);
    return { action: 'deny' };
  });
  window.webContents.on('will-navigate', (event, url) => {
    if (!webHost.owns(url)) event.preventDefault();
  });
  window.webContents.on('will-attach-webview', (event) => event.preventDefault());
  if (developerTools) {
    // F12 and Ctrl+Shift+I open the browser inspector in a developer launch.
    window.webContents.on('before-input-event', (event, input) => {
      if (input.type !== 'keyDown' || !(input.key === 'F12' || (input.control && input.shift && input.key.toLowerCase() === 'i'))) return;
      event.preventDefault();
      window?.webContents.toggleDevTools();
    });
    window.webContents.on('did-start-navigation', (_event, _url, inPlace, mainFrame) => { if (mainFrame && !inPlace) developerTools.pageChanged(); });
  }
  const editorWindow = window;
  let rendererFailed = false, crashDialogPending = false;
  async function offerRendererRecovery() {
    if (crashDialogPending || editorWindow.isDestroyed()) return;
    crashDialogPending = true;
    try {
      const answer = await dialog.showMessageBox(editorWindow, {
        type: 'error', title: t('desktop.main.editorStopped'), message: t('desktop.main.theAnimationEditorStoppedUnexpectedly'),
        detail: t('desktop.main.savedFilesAndAnyRecoverySnapshotRemainOnDiskReopenTheEditorToUseTheRecoveryOptionOrOpenYourSavedProjectChangesMadeAfterT'),
        buttons: [t('desktop.main.reopenEditor'), t('desktop.main.keepWindowOpen'), t('desktop.main.closeWindow')], defaultId: 0, cancelId: 1,
      });
      if (editorWindow.isDestroyed() || !rendererFailed) return;
      if (answer.response === 0) {
        documentState = { name: 'Untitled', dirty: false, unsaved: 0, unsavedName: '' };
        await editorWindow.loadURL(webHost.origin);
      } else if (answer.response === 2) {
        // The dead renderer cannot save. Closing this window must retain the
        // existing recovery file and must not wait for a save acknowledgement.
        documentState.dirty = false;
        rendererFailed = false;
        editorWindow.close();
      }
    } catch (error) {
      console.error('Could not reopen the editor:', error.message);
    } finally { crashDialogPending = false; }
  }
  const cancelRendererJobs = () => {
    projectFiles.clear();
    void fileStreams?.dispose?.().catch(() => {});
    void videoExports?.dispose?.().catch(() => {});
    void vfwExports?.dispose?.().catch(() => {});
    void audioImports?.dispose?.().catch(() => {});
  };
  window.webContents.on('render-process-gone', (_event, details) => {
    if (details.reason === 'clean-exit' || quitting) return;
    rendererFailed = true; pushes.reset(); cancelRendererJobs();
    stats?.windowGone(details.reason);
    // One bounded, local diagnostic survives even when statistics are off.
    // It contains no document contents or user identifiers.
    void atomicWrite(path.join(instanceDirectory, 'last-renderer-crash.json'), Buffer.from(JSON.stringify({
      version: app.getVersion(), occurredAt: new Date().toISOString(), reason: details.reason, exitCode: details.exitCode,
    }))).catch(() => {});
    void offerRendererRecovery();
  });
  window.on('unresponsive', () => stats?.unresponsive());
  for (const event of ['maximize', 'unmaximize', 'enter-full-screen', 'leave-full-screen', 'focus', 'blur']) {
    window.on(event, () => { if (editorWindow && !editorWindow.isDestroyed()) editorWindow.webContents.send('styk:window-state', windowState()); });
  }
  let closePromptPending = false;
  window.on('close', async (event) => {
    if (!quitting && rendererFailed) { event.preventDefault(); void offerRendererRecovery(); return; }
    if (!quitting && documentState.dirty) {
      event.preventDefault();
      if (closePromptPending || editorWindow.isDestroyed()) return;
      closePromptPending = true;
      try {
        const prompt = unsavedPrompt();
        const answer = await dialog.showMessageBox(editorWindow, {
          type: 'question', title: t('desktop.main.unsavedAnimation'), message: prompt.message,
          detail: t(prompt.several ? 'desktop.main.theseProjectsHaveChangesThatHaveNotBeenSaved' : 'desktop.main.yourAnimationHasChangesThatHaveNotBeenSaved'),
          buttons: prompt.buttons, defaultId: 0, cancelId: 1,
        });
        if (editorWindow.isDestroyed()) return;
        if (answer.response === 0) sendAction('save-and-close');
        else if (answer.response === 2) { documentState.dirty = false; editorWindow.close(); }
      } finally { closePromptPending = false; }
    }
  });
  window.on('closed', () => { window = null; });
  window.once('ready-to-show', () => backgroundWindow ? window.showInactive() : window.show());
  window.webContents.on('did-start-loading', () => { pushes.reset(); });
  // A page that loads again opens its own documents; the previous page's cannot be written any more.
  window.webContents.on('did-start-navigation', (event, _url, inPlace, mainFrame) => {
    if ((event.isMainFrame ?? mainFrame) && !(event.isSameDocument ?? inPlace)) cancelRendererJobs();
  });
  window.webContents.on('did-finish-load', () => { rendererFailed = false; });
  await storageCleared;
  await window.loadURL(webHost.origin);
  if (process.env.STYK_DEVTOOLS === '1') window.webContents.openDevTools({ mode: 'detach' });
  await flushPendingOpens();
}

let sharedEditorSettings = null;
async function start() {
  sharedEditorSettings = new WorkspacePreferences(app.getPath('userData'), {filename: 'editor-settings.json'});
  const saved = await sharedEditorSettings.get();
  useLocale(saved.locale);
  const availability = updateAvailabilityDetails({ packaged: app.isPackaged, platform: process.platform,
    appImage: process.env.APPIMAGE,
    portable: Boolean(process.env.PORTABLE_EXECUTABLE_DIR), installed: existsSync(path.join(path.dirname(process.execPath), 'Uninstall StykAnimate.exe')) });
  const unavailable = availability.message;
  const updater = unavailable ? null : process.platform === 'linux'
    ? new (require('./appimage-updater.cjs').LinuxAppImageUpdater)()
    : require('electron-updater').autoUpdater;
  if (updater && process.platform === 'win32') updater.installDirectory = path.dirname(process.execPath);
  updates = new UpdateService({ updater,
    currentVersion: app.getVersion(), unavailable, unavailableMessageKey: availability.messageKey,
    onState: value => { if (value.status === 'error') quitting = false; if (window && !window.isDestroyed()) window.webContents.send('styk:update-state-changed', value); },
  });
  if (app.isPackaged) app.setAsDefaultProtocolClient('stykanimate');
  // Statistics (desktop/stats.cjs): a development run uploads only to a local site that STYK_SITE_URL names.
  const localSite = /^http:\/\/(?:127\.0\.0\.1|localhost)(?::\d+)?\/?$/.test(process.env.STYK_SITE_URL ?? '') ? process.env.STYK_SITE_URL : '';
  statsReady = new StatsService({ directory: app.getPath('userData'), instanceDirectory,
    schemaPath: path.join(app.isPackaged ? path.join(process.resourcesPath, 'web') : APP_ROOT, 'src', 'stats', 'schema.mjs'), version: app.getVersion(),
    channel: !app.isPackaged ? 'development' : buildChannel.internal === true ? 'internal' : serviceConfig.channel,
    siteUrl: app.isPackaged ? serviceConfig.siteUrl : localSite,
    machine: machineFacts({ totalmem: os.totalmem(), cores: os.availableParallelism() }),
    onState: value => { if (window && !window.isDestroyed()) window.webContents.send('styk:stats-state-changed', value); },
  }).init().then(service => { stats = service; return service; }).catch(() => { /* Statistics never keep the app from starting. */ });
  // The graphics card's vendor and kind, once the GPU process has answered (never its model).
  void Promise.all([app.getGPUInfo('basic'), statsReady]).then(([gpuInfo, service]) => {
    if (service) service.machine = machineFacts({ gpuInfo, totalmem: os.totalmem(), cores: os.availableParallelism() });
  }).catch(() => {});
  library = new LibraryStore(process.env.STYK_LIBRARY_DIR || path.join(app.getPath('documents'), 'StykAnimate', 'library'));
  // A temporarily unavailable Documents volume should not prevent animation work.
  void library.init().catch(error => console.warn('Library initialization:', error.message));
  // The packaged app ships its scripts bundled (scripts/build-app.mjs); from source the page loads the modules, unless
  // STYK_BUNDLE_DIR names a bundle built with `npm run app:bundle`.
  const packagedBundle = path.join(process.resourcesPath || '', 'bundle');
  const bundleRoot = app.isPackaged ? (existsSync(packagedBundle) ? packagedBundle : null) : process.env.STYK_BUNDLE_DIR || null;
  webHost = await handleAppProtocol({ protocol, appRoot: APP_ROOT, resourcesPath: process.resourcesPath, packaged: app.isPackaged, bundleRoot });
  session.defaultSession.setPermissionRequestHandler((_contents, _permission, callback) => callback(false));
  session.defaultSession.setPermissionCheckHandler(() => false);
  // Each workspace owns a separate Chromium session directory. IndexedDB here is
  // temporary worker storage only; native recovery, preferences and library data
  // live in files. Reclaim the previous launch's undo caches before any
  // editor/worker can use the session.
  nativeMenu();
  registerIpc();
  await createWindow(browserStorageCleared);
  updates.start();
  app.on('activate', () => { if (!window) createWindow(); });
}

let servicesDisposed = false;
app.on('before-quit', (event) => {
  if (window && documentState.dirty && !quitting) { event.preventDefault(); window.close(); }
  else {
    quitting = true;
    if (!servicesDisposed) {
      event.preventDefault();
      servicesDisposed = true;
      const tasks = [
        stats && !statsClosed ? ((statsClosed = true), stats.close().catch(() => {})) : null,
        gameArt?.dispose?.().catch(() => {}),
        gameArtSources?.dispose?.().catch(() => {}),
        library?.dispose?.().catch(() => {}),
        fileStreams?.dispose?.().catch(() => {}),
        videoExports?.dispose?.().catch(() => {}),
        vfwExports?.dispose?.().catch(() => {}),
        audioImports?.dispose?.().catch(() => {}),
      ].filter(Boolean);
      const bounded = Promise.race([Promise.allSettled(tasks), new Promise(resolve => setTimeout(resolve, 2000).unref?.())]);
      void bounded.finally(() => app.quit());
    }
  }
});
app.on('window-all-closed', () => { if (process.platform !== 'darwin') app.quit(); });
app.on('will-quit', () => updates?.dispose());
app.on('will-quit', () => developerTools?.close());
