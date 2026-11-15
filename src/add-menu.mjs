/**
 * The Add menu (experience.md §3.3): the rail's + in Animate, and in Draw the +'s corner tick, led there by New drawing
 * layer. What today's Insert dialog added, one list: a stick figure, text, an image, the features' own rows after it
 * (Blocks: Character from skin… and Blocks…, src/blocks/characters.mjs), figures from a file, a movieclip; another copy of
 * a figure already in the project; the examples.
 *
 * `app` is what the menu reaches of the app: `{editor, samples(), drawing(), builderActive(), toast, fail, openSample,
 * menuShortcut, addProjectFigure, showInsertDialog, extraRows()}`.
 */
import {messageTuple} from './localization-bindings.mjs';
import {t as interfaceText} from './localization.mjs';
import {figureRows} from './figure-types.mjs';

/** The Add menu lists at most this many of the project's figures; All in this project… shows every one, with search. */
export const ADD_MENU_PROJECT_ROWS = 10;
const KIND_ICONS = Object.freeze({Movieclip: 'frame', Text: 'text', Image: 'image', Item: 'image'});

/**
 * The figure types a person can add another copy of, as rows (no type fetched): not a drawing layer's cels nor a block
 * layer's carriers, which are what those layers show and never figures of their own.
 */
export const addableFigureRows = figures => figureRows(figures).filter(row => row.cel === null && row.kind !== 'Blocks');

/** The Add menu's rows (src/ui/ui-menu.mjs items). `draw`: opened from Draw's +. */
export function addMenuItems(app, {draw = false} = {}) {
  const {editor} = app;
  const rows = addableFigureRows(editor.report.figure_types ?? []);
  const project = rows.slice(0, ADD_MENU_PROJECT_ROWS).map(row => ({
    label: String(row.name || `Figure ${row.id}`), icon: KIND_ICONS[row.kind] ?? 'person', run: () => app.addProjectFigure(row.id),
  }));
  const samples = (app.samples() ?? []).map((sample) => ({ label: sample.name, icon: sample.kind === "stk" ? "person" : "file",
    run: () => { if (app.builderActive()) return app.toast(interfaceText("app.finishTheFigureOrReturnToAnimateTo3"), "app.finishTheFigureOrReturnToAnimateTo3", {}); app.openSample(sample.path).catch(app.fail); } }));
  const drawing = app.drawing();
  return [
    ...(draw ? [{ label: interfaceText("app.newDrawingLayer"), labelKey: "app.newDrawingLayer", icon: "brush", run: () => drawing?.run(() => drawing.action("new")) }, null] : []),
    messageTuple(["add-figure", "person", interfaceText("app.stickFigure")], {2: {key: "app.stickFigure", params: {}}}),
    // The Add menu's own short names (today's Insert dialog: Text, Image), not the File menu's longer ones.
    { command: "add-text", icon: "text", label: interfaceText("app.text"), labelKey: "app.text", shortcut: app.menuShortcut("add-text", "T") },
    { command: "import-sprite", icon: "image", label: interfaceText("app.image"), labelKey: "app.image", shortcut: "" },
    ...(app.extraRows?.() ?? []),
    messageTuple(["import", "import", interfaceText("app.importFigures")], {2: {key: "app.importFigures", params: {}}}),
    messageTuple(["movieclip-new", "frame", interfaceText("app.movieclip")], {2: {key: "app.movieclip", params: {}}}),
    messageTuple(["movieclip-create", "frame", interfaceText("app.movieclipFromSelection"), "", !editor.object], {2: {key: "app.movieclipFromSelection", params: {}}}),
    messageTuple(["movieclip-range", "frame", interfaceText("app.movieclipFromFrames")], {2: {key: "app.movieclipFromFrames", params: {}}}),
    null,
    ...(project.length ? [{ label: interfaceText("app.inThisProject"), labelKey: "app.inThisProject" }, ...project] : []),
    { label: rows.length > ADD_MENU_PROJECT_ROWS ? interfaceText('app.allLengthInThisProject', {length: rows.length}) : interfaceText("app.allInThisProject"), labelKey: (rows.length > ADD_MENU_PROJECT_ROWS ? 'app.allLengthInThisProject' : "app.allInThisProject"), labelParams: (rows.length > ADD_MENU_PROJECT_ROWS ? {length: rows.length} : {}), icon: "layers",
      run: () => app.showInsertDialog() },
    null,
    { label: interfaceText("app.examples"), labelKey: "app.examples", icon: "layers", submenu: [{ command: "rig-examples", icon: "person", label: interfaceText("app.rigExamples2"), labelKey: "app.rigExamples2" }, ...(samples.length ? [{ label: interfaceText("app.animations"), labelKey: "app.animations" }, ...samples] : [])] },
  ];
}
