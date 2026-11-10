//! The Library panel: the figures, assets and packs a project can take from.

use crate::State;
use crate::ui::{BODY, c};
use rune::{El, text};
use trial_shell::look::Palette;

/// The panel's body, inside the group the docking model gives it.
pub fn body(_s: &State, body: El, p: &Palette) -> El {
    body.center().child(text("Library is not built yet").font(BODY).color(c(p.text_3)))
}

/// What this part keeps for itself between frames.
#[derive(Default)]
pub struct Local {}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(_s: &mut State, _tx: &mut rune::Tx) -> bool {
    false
}

/// A key nobody above took. True when this part used it.
pub fn key(_s: &mut State, _event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    false
}

/// What this panel shows over the window (a menu, a popover).
pub fn overlay(_s: &State, _p: &Palette) -> Vec<El> {
    Vec::new()
}
