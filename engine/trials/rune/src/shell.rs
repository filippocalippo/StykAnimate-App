//! The shell around the docked window: Home, the menus, the dialogs, files and settings.

use crate::State;
use rune::El;
use trial_shell::look::Palette;

/// What this part draws over the docked window, in painter order.
pub fn overlay(_s: &State, _p: &Palette) -> Vec<El> {
    Vec::new()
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
