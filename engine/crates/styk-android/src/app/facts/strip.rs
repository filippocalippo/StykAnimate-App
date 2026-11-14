//! The `strip` section: the Simple timeline's cards in the timeline window's frames.

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let timeline = sources.host.core.timeline();
    let window = sources.state.window;
    let cards = timeline.cards_in(window.first_frame, window.first_frame.saturating_add(window.frames));
    writer
        .root("Strip")
        .u32("count", timeline.model().card_count as u32)
        .list("cards", cards.len(), |i, card| {
            card.u32("index", cards[i].index as u32).u32("tick", cards[i].tick).u32("end", cards[i].end);
        })
        .done();
}
