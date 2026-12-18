import {isHotkeyInput} from "./hotkeys.mjs";
import {setText, setHidden} from "./ui/dom-write.mjs";

/** The armed S‑P‑D sequence, in physical KeyboardEvent.code order. */
export const EASTER_EGG_SEQUENCE = Object.freeze(['KeyS', 'KeyP', 'KeyD']);
/** The letter shown in the top‑right corner. */
export const EASTER_EGG_LETTER = 'D';

/**
 * The pure sequence step: advance a match count by one code. `step` is how many
 * codes of SEQUENCE have matched so far; a code that keeps the sequence returns
 * the next count, anything else resets to 0. Returns the new count.
 */
export function stepEasterEgg(code, step = 0) {
  if (code === EASTER_EGG_SEQUENCE[step]) return step + 1;
  return 0;
}

/**
 * The S‑P‑D easter egg (github.com/filippocalippo/StykAnimate-App/issues/23): a
 * press in the blank area of the stage header (the window's top‑right corner)
 * arms it, then typing S then P then D shows a "D" pinned to the window's
 * top‑right corner in a monospace font and the current text colour. A second
 * armed S‑P‑D hides it again.
 *
 * It is a hidden joke: nothing tells a person it is there, and it changes no
 * document, preference or saved state. Pressing the blank header again and
 * retyping S‑P‑D hides it. Ordinary keys do nothing until the blank header is
 * pressed, so no shortcut (the bare P tool key, the S split key, the D depth
 * hold) is disturbed.
 *
 * Returns {destroy()}: destroy removes the listeners and the mark.
 */
export function installEasterEgg({window: win = globalThis.window, document: doc = win?.document} = {}) {
  const controller = new AbortController(), {signal} = controller;
  const stage = () => doc.querySelector('.stage-head');
  // The mark is created lazily on first show and kept, so an arm that never
  // completes leaves no element in the page.
  let mark = null, armed = false, step = 0;

  function show() {
    if (!mark) {
      mark = doc.createElement('span');
      mark.className = 'easter-egg-d';
      mark.setAttribute('aria-hidden', 'true');
      doc.body.append(mark);
    }
    setText(mark, EASTER_EGG_LETTER);
    setHidden(mark, false);
  }
  function hide() {
    if (mark) setHidden(mark, true);
  }

  /** A press in the header's blank area (not on any control) arms the sequence. */
  function armOnBlankPress(event) {
    const head = stage();
    if (!head || !head.contains(event.target)) return;
    // Not a control: the header's toggles, crumb, zoom and the rest are
    // buttons or otherwise interactive; a press on them is not "blank". The
    // header's own role=toolbar is not a control, so it does not disqualify.
    if (event.target !== head && event.target.closest?.('button, a, input, select, textarea, [role], [data-action], .ui-split, .stage-head-msg, .ui-optbar')) return;
    armed = true;
    step = 0;
  }

  function onKeyDown(event) {
    if (!armed || event.repeat || event.isComposing || event.keyCode === 229) return;
    if (isHotkeyInput(event.target)) return;
    // A chord or an interrupt (Esc) disarms; only a clean S, P, D advances.
    if (event.ctrlKey || event.metaKey || event.altKey || event.code === 'Escape') { armed = false; step = 0; return; }
    step = stepEasterEgg(event.code, step);
    if (step !== EASTER_EGG_SEQUENCE.length) return;
    armed = false; step = 0;
    // Toggle: the first completed run shows the mark, a later one hides it.
    if (mark && !mark.hidden) hide();
    else show();
  }

  // Listen in the capture phase so the header's controls (which stop bubbling
  // for their own presses) cannot keep a blank-press arm from being seen.
  doc.addEventListener('pointerdown', armOnBlankPress, {signal, capture: true});
  doc.addEventListener('keydown', onKeyDown, {signal, capture: true});

  return {
    destroy() { controller.abort(); mark?.remove(); },
  };
}
