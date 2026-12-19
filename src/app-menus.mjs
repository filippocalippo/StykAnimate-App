import {tupleMessages, messageTuple, menuLabelKey} from './localization-bindings.mjs';
import {messageError} from './localized-error.mjs';
import {t as interfaceText} from './localization.mjs';
import {applicationMenuItems, markMenuItems} from './application-menu.mjs';
import {BackgroundDialog} from './background-dialog.mjs';
import {TextDialog} from './text-dialog.mjs';
import {SegmentValuesDialog} from './segment-values-dialog.mjs';
import {isMovieclip} from './movieclips.mjs';
import {bandBottom} from './shell/topbar.mjs';
import {showLegacyDialog} from './ui/ui-dialog.mjs';
import {openMenu, menuFor, installMenuBar} from './ui/ui-menu.mjs';
import {HOTKEY_BY_ID} from './hotkeys.mjs';
import {icon} from './icons.mjs';

const MENU_KEY_ALIASES = {
  "delete-single-segment": "delete",
  "duplicate-segment": "duplicate",
  "mirror-segment": "mirror",
  "mirror-segment-vertical": "mirror-vertical",
};
const DANGER_COMMANDS = new Set([
  "delete", "delete-segment", "delete-single-segment", "delete-frame", "clear-keys", "builder-context-delete-fill",
]);
const ADD_MENU_PROJECT_ROWS = 10;

const RAIL_VARIANTS = {
  lasso: {
    tool: "drawing-lasso", setting: "selectShape",
    label: interfaceText("app.selectionShape"), labelKey: "app.selectionShape",
    items: [
      messageTuple(["lasso", "lasso", interfaceText("app.lasso")], {2: {key: "app.lasso", params: {}}}),
      messageTuple(["rect", "sel-rect", interfaceText("app.rectangle")], {2: {key: "app.rectangle", params: {}}}),
      messageTuple(["ellipse", "sel-ellipse", interfaceText("app.ellipse")], {2: {key: "app.ellipse", params: {}}}),
      messageTuple(["wand", "wand", interfaceText("app.wand")], {2: {key: "app.wand", params: {}}}),
    ],
  },
  shape: {
    tool: "drawing-shape", setting: "shapeKind",
    label: interfaceText("app.shape"), labelKey: "app.shape",
    items: [
      messageTuple(["line", "line", interfaceText("app.line")], {2: {key: "app.line", params: {}}}),
      messageTuple(["rect", "shape-rect", interfaceText("app.rectangle")], {2: {key: "app.rectangle", params: {}}}),
      messageTuple(["ellipse", "shape-ellipse", interfaceText("app.ellipse")], {2: {key: "app.ellipse", params: {}}}),
    ],
  },
};

/**
 * Application dialogs (segment values, text, background, legacy modal) and
 * command/application/rail/zoom/project menus.
 */
export function createAppMenus(ctx) {
  const {
    $, editor, state, desktop, overlays, projects,
    pause, cancelDrag, finishKeyboardHandle, selectTrack, currentFrame, rangeFrames,
    setTool, openSample, queueUI, status, toast, fail, guarded,
    getHotkeys, getCommands, getToggleStates, getShell, getWorkspaceLayout,
    getBuilderMode, getDrawingController, getStudioShell, getLocalization,
  } = ctx;

  let textDialog = null, segmentValuesDialog = null, backgroundDialog = null, lastMenuAnchor = null;

  function showDialog(title, body, {titleKey, titleParams} = {}) {
    showLegacyDialog(title, body, {
      titleKey, titleParams,
      dialog: $("dialog"),
      content: $("dialog-content"),
      overlays,
      icon: (name) => icon(name),
      t: (key, params) => getLocalization()?.t(key, params),
    });
  }

  function showSegmentValues({ hover = false } = {}) {
    finishKeyboardHandle();
    pause();
    cancelDrag();
    if (hover && state.hoverCameraHandle) {
      selectTrack({ id: "camera", kind: "camera" });
      requestAnimationFrame(() => $("inspector").querySelector('[data-field="camera_x"]')?.focus());
      return;
    }
    const handle = hover ? state.hoverHandle : null;
    if (handle) editor.select(handle.uid, handle.joint);
    if (editor.selectedJoint < 0 || editor.selectedUid == null) return;
    segmentValuesDialog ??= new SegmentValuesDialog({
      dialog: $("dialog"),
      content: $("dialog-content"),
      editor,
      clipboard: desktop?.readClipboardText && desktop?.writeClipboardText
        ? { readText: () => desktop.readClipboardText(), writeText: (text) => desktop.writeClipboardText(text) }
        : navigator.clipboard,
      onClose: queueUI,
      onError: fail,
    });
    segmentValuesDialog.open({
      editMode: state.handleEditHeld,
      isolate: Boolean(state.isolateHeld || state.isolateMode),
    });
  }

  function showTextDialog(editExisting = false) {
    pause();
    const report = editor.report, figure = editExisting ? editor.figure : null, typeId = figure?.figure_type_id;
    textDialog ??= new TextDialog({
      dialog: $("dialog"),
      content: $("dialog-content"),
      fontService: desktop?.listFonts && desktop?.readFont
        ? { listFonts: desktop.listFonts, readFont: desktop.readFont }
        : undefined,
    });
    const segment = figure?.segments?.[editor.selectedJoint];
    const initialOptions = segment?.primitive_code === 5
      ? { assetIndex: segment.extra_u16 ?? segment.extra?.[0] ?? 0 }
      : undefined;
    textDialog.open({
      figure,
      initialOptions,
      onApply: async (definition) => {
        if (editor.report !== report)
          throw messageError(new Error(''), "errors.app.theDocumentChangedOpenTheTextEditorAgain", {});
        if (editExisting)
          editor.replaceFigureDefinition(typeId, definition, { label: interfaceText("app.editText"), labelKey: "app.editText" });
        else editor.importFigure(definition);
        status(editExisting ? {messageKey: "app.textUpdated", messageParams: {}} : {messageKey: "app.textAdded", messageParams: {}});
      },
    });
  }

  function showBackgroundDialog() {
    pause();
    backgroundDialog ??= new BackgroundDialog({ dialog: $("dialog"), content: $("dialog-content"), onError: fail });
    const options = { indices: rangeFrames() }, report = editor.report;
    const apply = (operation) => {
      if (editor.report !== report)
        throw messageError(new Error(''), "errors.app.theDocumentChangedOpenBackgroundSettingsAgain", {});
      return operation();
    };
    backgroundDialog.open({
      report: editor.report,
      frame: currentFrame(),
      onUse: (id) => apply(() => editor.setSceneBackground(id, options)),
      onCreate: (asset) => apply(() => editor.importSceneBackground(asset, options)),
      onRename: (id, name) => apply(() => editor.renameSceneBackground(id, name)),
    });
  }

  function closeDialog() { $("dialog").close(); }

  const menuHost = $("menu");
  const menuTopInset = () => bandBottom(document) + 6;
  const menuOptions = {
    host: menuHost,
    overlays,
    icon: (name) => icon(name),
    t: (key, params) => getLocalization()?.t(key, params),
    topInset: menuTopInset,
  };

  function menuShortcut(command, text = "") {
    const hotkeys = getHotkeys();
    let id = MENU_KEY_ALIASES[command] ?? command;
    if (id === "play" && !hotkeys.label("play")) id = "play-pan";
    return HOTKEY_BY_ID.has(id) ? hotkeys.label(id).split(" / ")[0] : text;
  }

  function menuItems(rows) {
    return rows.map((row) => {
      if (!Array.isArray(row)) return row && Array.isArray(row.submenu) ? { ...row, submenu: menuItems(row.submenu) } : row ?? null;
      const [command, glyph, label, shortcut = "", disabled = false] = row;
      return {
        command, icon: glyph, label, labelKey: menuLabelKey(command) ?? tupleMessages(row)[2]?.key, labelParams: tupleMessages(row)[2]?.params,
        shortcut: menuShortcut(command, shortcut), disabled: Boolean(disabled), danger: DANGER_COMMANDS.has(command),
      };
    });
  }

  function panelsMenu() {
    const shell = getShell();
    const row = (id, label, glyph) => {
      const shown = id === "timeline" ? shell.presentation(id) === "docked" : shell.registry.isVisible(id);
      return {
        label, icon: glyph, checked: shown, hidden: shell.presentation(id) === "unavailable", shortcut: menuShortcut(`panel-toggle-${id}`),
        run: () => (id === "timeline" ? shell.togglePanel(id) : shown ? shell.workspace.fold(id) : shell.showPanel(id)),
      };
    };
    return {
      label: interfaceText("app.panels"), labelKey: "app.panels", icon: "layout",
      submenu: [
        row("properties", interfaceText("app.properties"), "inspector"),
        row("vfx", "VFX", "fx"),
        row("library", interfaceText("app.library"), "library"),
        row("structure", interfaceText("app.structure"), "structure"),
        row("timeline", interfaceText("app.timeline"), "timeline"),
      ],
    };
  }

  function appMenuItems(name) {
    const toggles = getToggleStates();
    const items = menuItems(applicationMenuItems(name, editor, desktop)).map((item) =>
      item?.command && toggles[item.command] ? { ...item, checked: toggles[item.command]() } : item);
    if (name === "view" && getShell()) items.splice(items.findIndex((item) => item?.command === "layout-focus"), 0, panelsMenu());
    if (name !== "animation" || getWorkspaceLayout()?.tier !== "minimal") return items;
    const audio = $("timeline-audio"), range = $("range-edit");
    const folded = [
      { command: "toggle-audio", icon: "music", label: interfaceText("app.audio"), labelKey: "app.audio", checked: audio?.getAttribute("aria-expanded") === "true", hidden: !audio },
      {
        command: "toggle-range-edit", icon: "frame", label: interfaceText("app.editTogether"), labelKey: "app.editTogether",
        checked: range?.getAttribute("aria-pressed") === "true",
        disabled: Boolean(range?.disabled), hidden: !range || getBuilderMode()?.active || getDrawingController()?.active,
      },
    ];
    items.splice(items.findIndex((item) => item?.command === "toggle-loop") + 1, 0, ...folded);
    return items;
  }

  installMenuBar(document.querySelector(".app-menubar"), {
    ...menuOptions,
    menus: Object.fromEntries(
      [...document.querySelectorAll("[data-app-menu]")].map((button) => [button.dataset.appMenu, () => appMenuItems(button.dataset.appMenu)]),
    ),
  });

  function closeMenu(reason = "close") { menuFor(menuHost)?.close(reason, { restore: false }); }

  function openProjectsMenu() {
    if (projects.tabs.size < 2) return null;
    return {
      label: interfaceText("projectTabs.openProjects"), labelKey: "projectTabs.openProjects", icon: "layers",
      submenu: projects.tabs.items.map((item) => ({
        label: item.name || interfaceText("app.untitled"), checked: item.id === projects.tabs.activeId,
        run: guarded(() => projects.activate(item.id)),
      })),
    };
  }

  function projectMenuItems(id) {
    const item = projects.tabs.get(id);
    if (!item) return [];
    if (id !== projects.tabs.activeId) return [
      { label: interfaceText("projectTabs.switchToThisProject"), labelKey: "projectTabs.switchToThisProject", icon: "layers", run: guarded(() => projects.activate(id)) },
      { label: interfaceText("commands.closeProject"), labelKey: "commands.closeProject", icon: "close", run: guarded(() => projects.close(id)) },
    ];
    return [
      messageTuple(["save", "save", interfaceText("common.save"), "Ctrl S"], {2: {key: "common.save", params: {}}}),
      messageTuple(["save-as", "save", interfaceText("common.saveAs"), "Ctrl Shift S"], {2: {key: "common.saveAs", params: {}}}),
      messageTuple(["reload-project", "save", interfaceText("commands.reloadProject"), "", !desktop?.reloadCurrentFile || !state.hasSaveTarget], {2: {key: "commands.reloadProject", params: {}}}),
      messageTuple(["rename", "file", interfaceText("commands.rename")], {2: {key: "commands.rename", params: {}}}),
      null,
      messageTuple(["close-project", "close", interfaceText("commands.closeProject"), "Ctrl W"], {2: {key: "commands.closeProject", params: {}}}),
      messageTuple(["close-saved-projects", "close", interfaceText("commands.closeSavedProjects"), "", projects.tabs.size < 2], {2: {key: "commands.closeSavedProjects", params: {}}}),
    ];
  }

  function showCommandMenu(items, anchor, { label, labelKey, labelParams, placement } = {}) {
    const element = anchor?.nodeType === 1 ? anchor : null;
    const open = element && menuFor(element);
    if (open) { open.close("toggle", { restore: true }); return null; }
    lastMenuAnchor = anchor;
    const invoker = element ?? anchor?.invoker ?? document.activeElement;
    const inPopover = Boolean(invoker?.closest?.(".ui-popover:popover-open"));
    return openMenu({
      ...menuOptions,
      ...(inPopover ? { host: undefined } : {}),
      items: menuItems(items),
      ...(element ? { anchor: element } : { point: { x: anchor.left ?? anchor.x ?? 0, y: anchor.bottom ?? anchor.y ?? 0 } }),
      ...(label ? { label, labelKey, labelParams } : {}),
      ...(placement ? { placement } : {}),
      invoker,
    });
  }

  function showMenu(anchor) {
    const commands = getCommands();
    showCommandMenu(markMenuItems({
      palette: {
        command: "command-palette", icon: "search", label: commands.label("command-palette"), labelKey: "overlays.palette.open",
        shortcut: commands.shortcut("command-palette"), keyshortcuts: commands.keyShortcuts("command-palette"),
      },
      menus: [...document.querySelectorAll(".titlebar .app-menubar [data-app-menu]")].map((button) => ({
        label: button.textContent.trim(), submenu: appMenuItems(button.dataset.appMenu),
      })),
      projects: openProjectsMenu(),
    }), anchor);
  }

  function addProjectFigure(id) {
    pause();
    if (getBuilderMode()?.active) return toast(interfaceText("app.finishTheFigureOrReturnToAnimateTo2"), "app.finishTheFigureOrReturnToAnimateTo2", {});
    if (rangeFrames()) editor.addFigureInFrames(id, rangeFrames());
    else editor.addFigure(id);
    if ($("insert-dialog").open) $("insert-dialog").close();
    setTool("select");
  }

  function addMenuItems({ draw = false } = {}) {
    const figureIcon = (figure) => (isMovieclip(figure) ? "frame" : figure.text_assets?.length ? "text" : figure.image_assets?.length ? "image" : "person");
    const figures = editor.report.figure_types ?? [];
    const project = figures.slice(0, ADD_MENU_PROJECT_ROWS).map((figure) => ({
      label: String(figure.name || `Figure ${figure.figure_type_id}`), icon: figureIcon(figure), run: () => addProjectFigure(figure.figure_type_id),
    }));
    const samples = (state.samples ?? []).map((sample) => ({
      label: sample.name, icon: sample.kind === "stk" ? "person" : "file",
      run: () => { if (getBuilderMode()?.active) return toast(interfaceText("app.finishTheFigureOrReturnToAnimateTo3"), "app.finishTheFigureOrReturnToAnimateTo3", {}); openSample(sample.path).catch(fail); },
    }));
    const drawingController = getDrawingController();
    return [
      ...(draw ? [{ label: interfaceText("app.newDrawingLayer"), labelKey: "app.newDrawingLayer", icon: "brush", run: () => drawingController?.run(() => drawingController.action("new")) }, null] : []),
      messageTuple(["add-figure", "person", interfaceText("app.stickFigure")], {2: {key: "app.stickFigure", params: {}}}),
      { command: "add-text", icon: "text", label: interfaceText("app.text"), labelKey: "app.text", shortcut: menuShortcut("add-text", "T") },
      { command: "import-sprite", icon: "image", label: interfaceText("app.image"), labelKey: "app.image", shortcut: "" },
      messageTuple(["import", "import", interfaceText("app.importFigures")], {2: {key: "app.importFigures", params: {}}}),
      messageTuple(["movieclip-new", "frame", interfaceText("app.movieclip")], {2: {key: "app.movieclip", params: {}}}),
      messageTuple(["movieclip-create", "frame", interfaceText("app.movieclipFromSelection"), "", !editor.object], {2: {key: "app.movieclipFromSelection", params: {}}}),
      messageTuple(["movieclip-range", "frame", interfaceText("app.movieclipFromFrames")], {2: {key: "app.movieclipFromFrames", params: {}}}),
      null,
      ...(project.length ? [{ label: interfaceText("app.inThisProject"), labelKey: "app.inThisProject" }, ...project] : []),
      {
        label: figures.length > ADD_MENU_PROJECT_ROWS ? interfaceText('app.allLengthInThisProject', {length: figures.length}) : interfaceText("app.allInThisProject"),
        labelKey: (figures.length > ADD_MENU_PROJECT_ROWS ? 'app.allLengthInThisProject' : "app.allInThisProject"),
        labelParams: (figures.length > ADD_MENU_PROJECT_ROWS ? {length: figures.length} : {}),
        icon: "layers",
        run: () => getStudioShell()?.showInsertDialog(),
      },
      null,
      {
        label: interfaceText("app.examples"), labelKey: "app.examples", icon: "layers",
        submenu: [{ command: "rig-examples", icon: "person", label: interfaceText("app.rigExamples2"), labelKey: "app.rigExamples2" }, ...(samples.length ? [{ label: interfaceText("app.animations"), labelKey: "app.animations" }, ...samples] : [])],
      },
    ];
  }

  function showAddMenu(anchor) {
    if (getBuilderMode()?.active) return;
    return showCommandMenu(addMenuItems({ draw: Boolean(getDrawingController()?.active) }), anchor, { label: interfaceText("app.add"), labelKey: "app.add", placement: "right-start" });
  }

  function showRailMenu(kind, anchor) {
    if (kind === "add") return showAddMenu(anchor);
    const variants = RAIL_VARIANTS[kind], drawing = getDrawingController();
    if (!variants || !drawing) return;
    const current = drawing.settings[variants.setting];
    return showCommandMenu(variants.items.map((_tuple) => {
      const [value, glyph, label] = _tuple, _messages = tupleMessages(_tuple);
      return {
        label, ...(_messages[2] ? {labelKey: _messages[2].key, labelParams: _messages[2].params} : {}), icon: glyph, radio: true, checked: current === value,
        run: () => { drawing.settings[variants.setting] = value; setTool(variants.tool); drawing.onUI(); drawing.onRender(); },
      };
    }), anchor, { label: variants.label, placement: "right-start" });
  }

  function showZoomMenu(anchor) {
    showCommandMenu([
      messageTuple(["zoom-in", "plus", interfaceText("app.zoomIn"), "+"], {2: {key: "app.zoomIn", params: {}}}),
      messageTuple(["zoom-out", "minus", interfaceText("app.zoomOut"), "−"], {2: {key: "app.zoomOut", params: {}}}),
      null,
      messageTuple(["zoom-reset", "frame", interfaceText("app.fitCanvas"), "Shift 1"], {2: {key: "app.fitCanvas", params: {}}}),
      messageTuple(["zoom-selection", "center", interfaceText("app.fitSelection"), "Shift 2", !editor.object], {2: {key: "app.fitSelection", params: {}}}),
      null,
      ...[25, 50, 100, 200].map((n) => ["zoom-" + n, "zoom", n + "%", ""]),
    ], anchor);
  }

  return {
    showDialog, showSegmentValues, showTextDialog, showBackgroundDialog, closeDialog,
    menuShortcut, menuTopInset, appMenuItems, closeMenu, projectMenuItems, showMenu, showCommandMenu,
    addProjectFigure, showAddMenu, showRailMenu, showZoomMenu,
    get lastMenuAnchor() { return lastMenuAnchor; },
  };
}
