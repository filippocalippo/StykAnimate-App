//! The card grid's geometry and arrow-key navigation, owned by the core so the view computes nothing.
//!
//! Today's grid is `display: grid; grid-template-columns: repeat(auto-fill, minmax(112px, 1fr)); gap: 12px 10px`
//! (`src/styles/features/library.css`). A card is its thumbnail (`aspect-ratio: 5 / 4`), a 6 px gap and the info:
//! the name (`--type-small-strong`, 16 px line), 1 px, the kind (`--type-micro`, 14 px line).

use super::model::{Grid, ItemId};
use crate::layout::Rect;

/// `minmax(112px, 1fr)`.
pub const MIN_CARD: f64 = 112.0;
/// `gap: var(--space-3) var(--space-2-5)`: rows, then columns.
pub const ROW_GAP: f64 = 12.0;
pub const COLUMN_GAP: f64 = 10.0;
/// The card's info under the thumbnail: `gap: var(--space-1-5)`, the name's line, 1 px, the kind's line.
pub const INFO: f64 = 6.0 + 16.0 + 1.0 + 14.0;

/// The rectangles of `count` cards in a grid `width` wide (CSS grid's auto-fill: as many 112 px tracks as fit with
/// their gaps, at least one; the free space shared equally).
pub fn layout(width: f64, count: usize) -> Grid {
    let width = if width.is_finite() { width.max(0.0) } else { 0.0 };
    let columns = (((width + COLUMN_GAP) / (MIN_CARD + COLUMN_GAP)).floor() as usize).max(1);
    let card_width = ((width - COLUMN_GAP * (columns - 1) as f64) / columns as f64).max(MIN_CARD);
    let card_height = card_width * 4.0 / 5.0 + INFO;
    let rects = (0..count).map(|index| {
        let (row, column) = (index / columns, index % columns);
        Rect { x: column as f64 * (card_width + COLUMN_GAP), y: row as f64 * (card_height + ROW_GAP), w: card_width, h: card_height }
    }).collect::<Vec<_>>();
    let rows = count.div_ceil(columns);
    let height = if rows == 0 { 0.0 } else { rows as f64 * card_height + (rows - 1) as f64 * ROW_GAP };
    Grid { columns, card_width, card_height, rects, height }
}

/// The arrow and Home/End keys a card answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step { Left, Right, Up, Down, Home, End }

/// `neighbour(card, key)`: Home and End jump; Left and Right move by one in order; Up and Down go to the nearest card
/// in the closest row above or below by on-screen geometry (rows within 4 px are one row; then the nearest centre),
/// staying put when there is none. `ids` and `rects` are the cards in order.
pub fn neighbour(ids: &[ItemId], rects: &[Rect], from: ItemId, step: Step) -> Option<ItemId> {
    let index = ids.iter().position(|id| *id == from)?;
    let last = ids.len().checked_sub(1)?;
    match step {
        Step::Home => return ids.first().copied(),
        Step::End => return ids.last().copied(),
        Step::Left => return Some(ids[index.saturating_sub(1)]),
        Step::Right => return Some(ids[(index + 1).min(last)]),
        Step::Up | Step::Down => {}
    }
    let origin = rects.get(index)?;
    let (down, x) = (step == Step::Down, origin.x + origin.w / 2.0);
    let (mut best, mut best_row, mut best_x) = (None, f64::INFINITY, f64::INFINITY);
    for (id, rect) in ids.iter().zip(rects) {
        let row = if down { rect.y - origin.y } else { origin.y - rect.y };
        if row < 4.0 { continue; }
        let dx = (rect.x + rect.w / 2.0 - x).abs();
        if row < best_row - 4.0 || (row - best_row).abs() <= 4.0 && dx < best_x { best = Some(*id); best_row = row; best_x = dx; }
    }
    Some(best.unwrap_or(from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_fill_shares_the_free_space_and_keeps_one_column() {
        let grid = layout(240.0, 5);
        assert_eq!(grid.columns, 2);
        assert_eq!(grid.card_width, 115.0);
        assert_eq!(grid.rects[2].y, grid.card_height + ROW_GAP);
        assert_eq!(layout(60.0, 1).columns, 1);
        assert_eq!(layout(0.0, 0).height, 0.0);
    }

    #[test]
    fn arrows_follow_rows_and_the_nearest_centre() {
        let grid = layout(360.0, 7);
        let ids: Vec<_> = (0..7).map(ItemId).collect();
        assert_eq!(grid.columns, 3);
        assert_eq!(neighbour(&ids, &grid.rects, ItemId(1), Step::Down), Some(ItemId(4)));
        assert_eq!(neighbour(&ids, &grid.rects, ItemId(5), Step::Down), Some(ItemId(6)), "the nearest card of the next row");
        assert_eq!(neighbour(&ids, &grid.rects, ItemId(1), Step::Up), Some(ItemId(1)), "nothing above: stays");
        assert_eq!(neighbour(&ids, &grid.rects, ItemId(0), Step::Left), Some(ItemId(0)));
        assert_eq!(neighbour(&ids, &grid.rects, ItemId(6), Step::Right), Some(ItemId(6)));
        assert_eq!(neighbour(&ids, &grid.rects, ItemId(3), Step::End), Some(ItemId(6)));
    }
}
