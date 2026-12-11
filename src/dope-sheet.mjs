/**
 * The Dope Sheet panel: a Blender-style keyframe overview. One row per layer
 * with a keyframe diamond at each frame the layer holds a pose; expanding a
 * layer shows its authored property channels (Scale, Opacity, ...) as their own
 * rows with their keys. Selecting a keyframe and pressing T (the change-easing
 * shortcut) opens the shared interpolation/easing menu.
 *
 * Rows and keys come from the layer sheet (and, when present, the animation
 * channels) the engine holds; edits go through the same session commands the
 * timeline uses, so the panel stays in step with the document and its history.
 */
import {icon} from './icons.mjs';
import {localizedMarkup, localizedAttribute, localizedText, appendLocalized} from './localization-bindings.mjs';
import {t as interfaceText} from './localization.mjs';
import {sheetKeyTimes} from './layer-sheet.mjs';
import {animationChannels} from './animation-channels.mjs';
import {ANIMATION_PROPERTY_NAMES} from './animation-properties.mjs';
import {showKeyframeEasingPopover} from './keyframe-easing-popover.mjs';
import {keyEasing} from './keyframe-easing.mjs';

const PROPERTY_ORDER = ['scale', 'opacity', 'color', 'zIndex'];

export function mountDopeSheet(root, {editor, onError = () => {}} = {}) {
  const list = document.createElement('div');
  list.className = 'dope-rows';
  list.setAttribute('role', 'treegrid');
  localizedMarkup(root, '');
  appendLocalized(root, list);

  const state = {expanded: new Set(), selected: new Map()};

  // The keyframe-easing popover was written for the timeline's selection
  // contract. Provide the small subset it reads so the same menu works here,
  // targeting the layer sheet (the always-present pose structure).
  const host = {
    get editor() { return editor; },
    get ids() { return editor.layers.filter(layer => layer.kind === 'layer').map(layer => layer.id); },
    get selectedFrameIndices() { return []; },
    get live() { return null; },
    onSeek() {},
    strip: null,
    scroll: list,
    dispose: false,
    _destroyed: false,
    menu: null,
    easingAnchor: null,
    captureEasingSelection() {
      const out = [];
      for (const [channelId, ticks] of state.selected) {
        if (!ticks.size) continue;
        const arr = [...ticks].sort((a, b) => a - b);
        out.push({id: channelId, start: arr[0], end: arr[arr.length - 1]});
      }
      return out;
    },
    easingSettings(selection) {
      return selection.flatMap(({id, start, end}) => {
        const track = editor.report._styk?.layerSheet?.tracks?.[id];
        if (!track) return [];
        return (track.keys ?? []).filter(key => key.tick >= start && key.tick <= end).map(keyEasing);
      });
    },
    applyEasing(selection, easing) {
      return editor.movieclipBatch(interfaceText('dopeSheet.changeEasing'), () => {
        for (const {id, start, end} of selection) {
          editor.sheetSetEasing([id], start, end, easing);
          // A single selected key also adopts the mode for the segment into it.
          const track = editor.report._styk?.layerSheet?.tracks?.[id];
          if (track) {
            const prev = (track.keys ?? []).filter(key => key.tick < start).at(-1);
            if (prev) editor.sheetSetEasing([id], prev.tick, prev.tick, easing);
          }
        }
      });
    },
    showEasingPopover() { showKeyframeEasingPopover.call(this); },
  };

  const channels = () => animationChannels(editor.report);

  function propertyName(property) { return ANIMATION_PROPERTY_NAMES[property] ?? property; }

  function layerPropertyChannels(layer) {
    const out = [];
    for (const channel of channels()) {
      if (channel.property === 'pose') continue;
      const target = channel.target;
      const isLayer = target.kind === 'layer' && target.id === layer.id
        || target.kind === 'figure' && target.uid === layer.uid;
      if (!isLayer) continue;
      out.push(channel);
    }
    out.sort((a, b) => PROPERTY_ORDER.indexOf(a.property) - PROPERTY_ORDER.indexOf(b.property));
    return out;
  }

  function markers(ticks, hasKey, onKeyClick) {
    const box = document.createElement('div');
    box.className = 'dope-markers';
    for (const tick of ticks) {
      const mark = document.createElement('button');
      mark.type = 'button';
      mark.className = 'dope-key';
      mark.dataset.tick = tick;
      const key = hasKey(tick);
      mark.toggleAttribute('data-key', Boolean(key));
      localizedAttribute(mark, 'aria-label', 'dopeSheet.keyframeAt', {tick: tick + 1});
      if (key && onKeyClick) {
        mark.addEventListener('click', event => onKeyClick(tick, event));
      }
      box.append(mark);
    }
    return box;
  }

  function row(layer, ticks) {
    const el = document.createElement('div');
    el.className = 'dope-row dope-layer';
    el.dataset.layer = layer.id;
    el.setAttribute('role', 'row');
    const label = document.createElement('span');
    label.className = 'dope-label';
    const caret = document.createElement('button');
    caret.type = 'button';
    caret.className = 'dope-caret';
    caret.setAttribute('aria-expanded', String(state.expanded.has(layer.id)));
    localizedMarkup(caret, icon(state.expanded.has(layer.id) ? 'chevron-down' : 'chevron-right'));
    const name = document.createElement('span');
    name.className = 'dope-name';
    name.textContent = layer.name ?? layer.id;
    appendLocalized(label, caret, name);
    appendLocalized(el, label);
    const layerKeys = editor.layerFrameKeys(layer.id);
    appendLocalized(el, markers(ticks, tick => layerKeys.some(key => key.tick === tick), (tick, event) => {
      const set = state.selected.get(layer.id) ?? new Set();
      if (event.shiftKey || event.ctrlKey || event.metaKey) {
        if (set.has(tick)) set.delete(tick); else set.add(tick);
      } else { set.clear(); set.add(tick); }
      state.selected.set(layer.id, set);
      render();
    }));
    caret.addEventListener('click', () => {
      if (state.expanded.has(layer.id)) state.expanded.delete(layer.id); else state.expanded.add(layer.id);
      render();
    });
    return el;
  }

  function propertyRow(layer, channel, ticks) {
    const el = document.createElement('div');
    el.className = 'dope-row dope-property';
    el.dataset.layer = layer.id;
    el.dataset.channel = channel.id;
    el.setAttribute('role', 'row');
    const label = document.createElement('span');
    label.className = 'dope-label';
    const indent = document.createElement('span');
    indent.className = 'dope-indent';
    const name = document.createElement('span');
    name.className = 'dope-name';
    localizedText(name, 'dopeSheet.property', {property: propertyName(channel.property)});
    appendLocalized(label, indent, name);
    appendLocalized(el, label);
    appendLocalized(el, markers(ticks, tick => (channel.keys ?? []).some(key => key.tick === tick), (tick, event) => {
      const set = state.selected.get(channel.id) ?? new Set();
      if (event.shiftKey || event.ctrlKey || event.metaKey) {
        if (set.has(tick)) set.delete(tick); else set.add(tick);
      } else { set.clear(); set.add(tick); }
      state.selected.set(channel.id, set);
      render();
    }));
    return el;
  }

  function render() {
    const ticks = sheetKeyTimes(editor.report);
    list.replaceChildren();
    for (const layer of editor.layers) {
      if (layer.kind !== 'layer') continue;
      list.append(row(layer, ticks));
      if (state.expanded.has(layer.id)) {
        const props = layerPropertyChannels(layer);
        if (!props.length) {
          const none = document.createElement('div');
          none.className = 'dope-row dope-none';
          localizedText(none, 'dopeSheet.noPropertyChannels');
          appendLocalized(list, none);
        }
        for (const channel of props) list.append(propertyRow(layer, channel, ticks));
      }
    }
  }

  const onChange = () => { try { render(); } catch (error) { onError(error); } };
  editor.addEventListener('change', onChange);
  render();

  return {
    update: render,
    showEasing: () => { try { host.showEasingPopover(); } catch (error) { onError(error); } },
    destroy() { editor.removeEventListener('change', onChange); },
  };
}
