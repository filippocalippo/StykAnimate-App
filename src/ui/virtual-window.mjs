/**
 * Which rows of a long list exist in the page: only those in view and a few around them. Pure functions, so a list
 * of thousands of rows (Build's Structure, the Library's Blocks) keeps a few dozen elements however far it scrolls.
 *
 *   fixedWindow   rows of one height: the outliner's 30px rows
 *   rowsWindow    rows of their own heights, as offsets: a grid of cards under group labels
 *   scrollToShow  the scroll position that brings a row into view, or null when it already is
 */

/**
 * Rows `start` to `end` (exclusive) of `count` rows of `rowHeight`, for a view `viewHeight` tall scrolled to
 * `scrollTop`, with `before` and `after` spare rows each side. An empty list or view gives an empty window.
 */
export function fixedWindow({scrollTop = 0, viewHeight = 0, rowHeight, count, before = 4, after = 4}) {
  if (!(count > 0) || !(rowHeight > 0)) return {start: 0, end: 0, height: 0};
  const view = Math.max(1, viewHeight);
  const start = Math.max(0, Math.min(count - 1, Math.floor(Math.max(0, scrollTop) / rowHeight) - before));
  const end = Math.min(count, start + Math.ceil(view / rowHeight) + before + after);
  return {start, end, height: count * rowHeight};
}

/**
 * The index of the last row whose top is at or above `y` in `tops`, an ascending list of row tops: the row that
 * holds `y`. A binary search, so a window of 2,000 rows is found in a dozen steps.
 */
export function rowAt(tops, y) {
  let low = 0, high = tops.length - 1;
  if (high < 0) return -1;
  while (low < high) {
    const middle = (low + high + 1) >> 1;
    if (tops[middle] <= y) low = middle; else high = middle - 1;
  }
  return low;
}

/**
 * Rows `start` to `end` (exclusive) of rows starting at `tops` (ascending) in a list `height` tall, that meet the view
 * from `scrollTop` to `scrollTop + viewHeight` widened by `overscan` pixels each side.
 */
export function rowsWindow({tops, height, scrollTop = 0, viewHeight = 0, overscan = 0}) {
  if (!tops.length) return {start: 0, end: 0, height: 0};
  const top = Math.max(0, scrollTop - overscan), bottom = Math.min(height, scrollTop + Math.max(1, viewHeight) + overscan);
  const start = Math.max(0, rowAt(tops, top));
  const end = Math.min(tops.length, rowAt(tops, Math.max(top, bottom - 1e-6)) + 1);
  return {start, end, height};
}

/**
 * Where to scroll a view so the row from `top` to `top + height` is whole in it, keeping `margin` pixels clear where
 * it can: the nearest edge, as a browser's scrollIntoView({block: 'nearest'}) does. Null when it is already whole.
 */
export function scrollToShow({top, height, scrollTop, viewHeight, margin = 0}) {
  let next = null;
  if (top - margin < scrollTop) next = Math.max(0, top - margin);
  else if (top + height + margin > scrollTop + viewHeight) next = Math.max(0, top + height + margin - viewHeight);
  return next === scrollTop ? null : next;
}
