//! The developer tools: what the application is doing, drawn over it or docked in it.

use crate::State;
use rune::{El, PopupMenu};
use trial_shell::look::Palette;

/// What this part draws over the docked window, in painter order.
pub fn overlay(_s: &State, _p: &Palette) -> Vec<El> {
    Vec::new()
}

/// A developer panel's body.
pub fn panel(_s: &State, _kind: &str, body: El, _p: &Palette) -> El {
    body
}

/// The developer submenu of the panel menu.
pub fn menu(_s: &State) -> PopupMenu {
    PopupMenu::new()
}

/// A developer menu item was picked.
pub fn picked(_s: &mut State, _id: &str) {}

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
