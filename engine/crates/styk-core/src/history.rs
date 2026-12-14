//! Undo and redo: the session's own history, through the answer adapter.

use crate::answers;
use crate::commands::{CommandId, Context};
use crate::i18n::Msg;

/// Runs `undo` or `redo` on the active document.
pub fn run(context: &mut Context<'_>, id: CommandId) -> Result<(), Msg> {
    use crate::timeline::Selection;
    let active = context.documents.active().ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
    let document = active.id();
    // Advanced Add moves a one-cell edit cursor to the duplicate. History restores the session
    // playhead, but not the front end's cursor. A stale cursor would insert a key at a held pose
    // instead of duplicating the restored frame. Preserve explicit ranges and off-cursor choices.
    let cursor = match context.view.range() {
        Selection::Span { first, last } if first == last && active.view().is_ok_and(|view| view.tick as usize == *first) => Some(*first),
        _ => None,
    };
    let method = if id == CommandId::Redo { "redo" } else { "undo" };
    answers::call(context.documents, document, method, &[], context.session)?;
    if let Some(before) = cursor
        && let Some(view) = context.documents.active().and_then(|document| document.view().ok())
        && before != view.tick as usize
    {
        let tick = view.tick as usize;
        context.view.set_timeline_selection(Selection::Span { first: tick, last: tick });
    }
    Ok(())
}
