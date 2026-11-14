/** Which rows of a long list exist in the page (src/ui/virtual-window.mjs): Build's Structure and the Library's Blocks. */
import test from 'node:test';
import assert from 'node:assert/strict';
import {fixedWindow, rowAt, rowsWindow, scrollToShow} from '../src/ui/virtual-window.mjs';

test('rows of one height: the rows in view and four each side, as Structure draws them', () => {
  assert.deepEqual(fixedWindow({scrollTop: 0, viewHeight: 300, rowHeight: 30, count: 1000}), {start: 0, end: 18, height: 30000});
  assert.deepEqual(fixedWindow({scrollTop: 3000, viewHeight: 300, rowHeight: 30, count: 1000}), {start: 96, end: 114, height: 30000});
  assert.deepEqual(fixedWindow({scrollTop: 29990, viewHeight: 300, rowHeight: 30, count: 1000}), {start: 995, end: 1000, height: 30000});
  assert.deepEqual(fixedWindow({scrollTop: 0, viewHeight: 0, rowHeight: 30, count: 3}), {start: 0, end: 3, height: 90}, 'a view not laid out yet still gets rows');
  assert.deepEqual(fixedWindow({rowHeight: 30, count: 0}), {start: 0, end: 0, height: 0});
});

test('rows of their own heights: a binary search finds the rows that meet the view', () => {
  const tops = [0, 30, 140, 250, 354, 384, 494];
  assert.equal(rowAt(tops, 0), 0); assert.equal(rowAt(tops, 139), 1); assert.equal(rowAt(tops, 140), 2); assert.equal(rowAt(tops, 9999), 6);
  assert.equal(rowAt([], 10), -1);
  assert.deepEqual(rowsWindow({tops, height: 600, scrollTop: 0, viewHeight: 100}), {start: 0, end: 2, height: 600});
  assert.deepEqual(rowsWindow({tops, height: 600, scrollTop: 260, viewHeight: 100}), {start: 3, end: 5, height: 600});
  assert.deepEqual(rowsWindow({tops, height: 600, scrollTop: 260, viewHeight: 100, overscan: 120}), {start: 2, end: 6, height: 600});
  assert.deepEqual(rowsWindow({tops, height: 600, scrollTop: 590, viewHeight: 100}), {start: 6, end: 7, height: 600});
  assert.deepEqual(rowsWindow({tops: [], height: 0}), {start: 0, end: 0, height: 0});
  // 2,000 rows: still a handful.
  const many = Array.from({length: 2000}, (_, i) => i * 96);
  const window = rowsWindow({tops: many, height: 2000 * 96, scrollTop: 100000, viewHeight: 600, overscan: 320});
  assert.ok(window.end - window.start <= 14, `${window.end - window.start} rows`);
});

test('scrolling a row into view moves to the nearest edge, and not at all when it shows', () => {
  assert.equal(scrollToShow({top: 500, height: 100, scrollTop: 0, viewHeight: 400}), 200);
  assert.equal(scrollToShow({top: 50, height: 100, scrollTop: 300, viewHeight: 400, margin: 4}), 46);
  assert.equal(scrollToShow({top: 350, height: 100, scrollTop: 300, viewHeight: 400}), null);
  assert.equal(scrollToShow({top: 0, height: 10, scrollTop: 0, viewHeight: 400, margin: 8}), null);
});
