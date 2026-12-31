import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  computeDsmViewportWindow,
  filterVisibleDsmCells,
} from '../src/utils/dsmViewport.ts';

test('p5_dsm_viewport_culling_bounds_canvas_memory_and_draws_only_visible_cells', () => {
  const win = computeDsmViewportWindow({
    dimension: 1000,
    cellSize: 18,
    labelMargin: 156,
    scrollLeft: 0,
    scrollTop: 0,
    viewportWidth: 900,
    viewportHeight: 700,
    devicePixelRatio: 2,
  });

  assert.equal(win.canvasWidth, 900);
  assert.equal(win.canvasHeight, 700);
  assert.ok(win.backingWidth <= 16384);
  assert.ok(win.backingHeight <= 16384);
  assert.ok(win.backingWidth * win.backingHeight * 4 < 32 * 1024 * 1024);

  assert.equal(win.r0, 0);
  assert.equal(win.c0, 0);
  assert.ok(win.r1 < 50 && win.r1 >= 25);
  assert.ok(win.c1 < 60 && win.c1 >= 35);

  const cells = [
    { row: 0, col: 0, weight: 1, isUpperCycle: false },
    { row: win.r1, col: win.c1, weight: 2, isUpperCycle: true },
    { row: win.r1 + 5, col: win.c1, weight: 3, isUpperCycle: false },
    { row: 999, col: 999, weight: 4, isUpperCycle: false },
  ];
  const visible = filterVisibleDsmCells(cells, win);
  assert.equal(visible.length, 2);
  assert.deepEqual(
    visible.map((c) => `${c.row}:${c.col}`),
    ['0:0', `${win.r1}:${win.c1}`]
  );

  // Scrolled window shifts visible range without enlarging canvas
  const scrolled = computeDsmViewportWindow({
    dimension: 1000,
    cellSize: 18,
    labelMargin: 156,
    scrollLeft: 5000,
    scrollTop: 4000,
    viewportWidth: 900,
    viewportHeight: 700,
    devicePixelRatio: 2,
  });
  assert.equal(scrolled.canvasWidth, 900);
  assert.equal(scrolled.canvasHeight, 700);
  assert.ok(scrolled.r0 > 200);
  assert.ok(scrolled.c0 > 250);
  assert.equal(filterVisibleDsmCells(cells, scrolled).length, 0);
});
