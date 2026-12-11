import {messageError} from './localized-error.mjs';
import {installColorPickers} from './color-picker.mjs';
import {bindProjectPalette, projectColors} from './color-palette.mjs';
import {displayedSegmentPaint, displayedColor} from './figure-colors.mjs';
import {parseColor, hexColor, backgroundPaint, paintBackground} from './paint.mjs';
import {resolveInstanceFigure} from './animation-style.mjs';

/**
 * Binds the project colour palette and every canvas/inspector colour picker.
 * Guards against null selection targets and stale selection/frame edits.
 */
export function installAppColorPickers({
  editor, overlay, sampleCanvasColor, pause, rangeFrames, updateBuilderStyle, getDrawingController,
}) {
  bindProjectPalette({
    colors: () => projectColors(editor.report),
    add: color => editor.addPaletteColor(color),
    addMany: colors => editor.addPaletteColors(colors),
    remove: color => editor.removePaletteColor(color),
    move: (color, index) => editor.movePaletteColor(color, index),
    subscribe: listener => {
      const changed = event => { if (event.detail?.palette || event.detail?.kind === 'document') listener(); };
      editor.addEventListener('change', changed);
      return () => editor.removeEventListener('change', changed);
    },
  });

  installColorPickers((input, event) => {
    if (input.dataset.drawSetting === 'color' || input.dataset.drawSetting === 'color2') {
      return getDrawingController()?.colorPicker(input);
    }
    if (input.dataset.paletteColor !== undefined) {
      const uid = editor.selectedUid, figure = editor.figure, report = editor.report, tick = editor.tick;
      const entry = editor.figurePalette().find(item => item.color === input.dataset.paletteColor);
      if (!entry) return false;
      return {
        anchor: input,
        paint: {type: 'solid', stops: [{offset: 0, color: parseColor(entry.color).color, opacity: 1}]},
        gradients: false, alpha: false,
        onChange: paint => {
          if (editor.report !== report || editor.selectedUid !== uid || editor.figure !== figure || editor.tick !== tick)
            throw messageError(new Error(''), "errors.app.selectionChangedReopenThePalette", {});
          pause();
          editor.replaceFigureColor(entry.color, paint.stops[0].color, {targets: entry, indices: rangeFrames()});
        },
      };
    }
    if (input.id === 'figure-color') {
      if (!editor.object) return false;
      const report = editor.report, tick = editor.tick, uids = [...editor.selectedUids].join(',');
      let previous = input.value, previousOpacity = 1 - (editor.object.field28 ?? 0) / 255;
      return {
        anchor: input,
        paint: {type: 'solid', stops: [{offset: 0, color: parseColor(input.value).color, opacity: previousOpacity}]},
        gradients: false,
        onChange: paint => {
          if (editor.report !== report || editor.tick !== tick || [...editor.selectedUids].join(',') !== uids)
            throw messageError(new Error(''), "errors.app.selectionChangedReopenTheColorPicker", {});
          const value = hexColor(paint.stops[0].color), opacity = paint.stops[0].opacity;
          pause();
          editor.setFigureColor(value === previous && opacity !== previousOpacity ? undefined : value, {indices: rangeFrames(), opacity});
          previous = value; previousOpacity = opacity;
        },
      };
    }
    if (input.id === 'segment-color') {
      const uid = editor.selectedUid, joint = editor.selectedJoint, figure = editor.figure, object = editor.object;
      const seg = figure && object ? resolveInstanceFigure(figure, object)?.segments?.[joint] : null;
      if (!seg) return false;
      return {
        anchor: input,
        paint: displayedSegmentPaint(editor.report, figure, object, seg),
        onChange: paint => {
          if (editor.selectedUid !== uid || editor.selectedJoint !== joint || editor.figure !== figure)
            throw messageError(new Error(''), "errors.app.selectionChangedReopenTheColorPicker", {});
          pause();
          updateBuilderStyle({paint}, event);
        },
      };
    }
    if (input.id === 'background-color' || input.id === 'crumb-background') {
      const bg = editor.report.backgrounds?.find(b => b.background_id === editor.frame.background_id);
      const override = editor.frame._stykBackgroundColor;
      return {
        anchor: input,
        paint: backgroundPaint(override === undefined ? bg : {kind: 2, color: override}),
        onChange: paint => {
          if (paint.type === 'solid') editor.setSceneColor(paintBackground(paint).color, {indices: rangeFrames()});
          else editor.importSceneBackground({...paintBackground(paint), name: paint.type + ' gradient'}, {indices: rangeFrames()});
        },
      };
    }
    if (input.dataset.polygonColor !== undefined) {
      const uid = editor.selectedUid, figure = editor.figure, object = editor.object, index = Number(input.dataset.polygonColor);
      const p = figure && object ? resolveInstanceFigure(figure, object)?.polyfills?.[index] : null;
      if (!p) return false;
      return {
        anchor: input,
        gradients: false,
        paint: {type: 'solid', stops: [{offset: 0, color: displayedColor(editor.report, figure, object, p.color_rgb), opacity: p.alpha_raw !== undefined ? 1 - p.alpha_raw / 255 : p.color_alpha ?? 1}]},
        onChange: paint => {
          if (editor.selectedUid !== uid || editor.figure !== figure)
            throw messageError(new Error(''), "errors.app.selectionChangedReopenTheColorPicker", {});
          editor.updatePolygon(index, {color: paint.stops[0].color, opacity: paint.stops[0].opacity});
        },
      };
    }
    const pairs = {'background-first': 'background-alpha', 'background-second': 'background-alpha-b', 'text-color': 'text-opacity'};
    const opacityId = pairs[input.id], opacity = opacityId && document.getElementById(opacityId);
    if (opacity) {
      return {
        anchor: input,
        paint: {type: 'solid', stops: [{offset: 0, color: parseColor(input.value).color, opacity: Number(opacity.value) / 100}]},
        gradients: false,
        onChange: paint => {
          const current = document.getElementById(input.id); if (!current) return;
          current.value = hexColor(paint.stops[0].color);
          current.dispatchEvent(new Event('input', {bubbles: true}));
          current.dispatchEvent(new Event('change', {bubbles: true}));
          const field = document.getElementById(opacityId);
          if (field) {
            field.value = paint.stops[0].opacity * 100;
            field.dispatchEvent(new Event('input', {bubbles: true}));
            field.dispatchEvent(new Event('change', {bubbles: true}));
          }
        },
      };
    }
  }, {surface: () => overlay, sample: sampleCanvasColor});
}
