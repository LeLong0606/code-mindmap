import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import {
  computeDsmViewportWindow,
  filterVisibleDsmCells,
  isDsmCellVisible,
  packDsmCellKey,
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

test('p3_dsm_int_cell_key_and_zero_copy_window_check', () => {
  assert.equal(packDsmCellKey(0, 0, 100), 0);
  assert.equal(packDsmCellKey(3, 17, 100), 317);

  const dim = 20;
  const seen = new Set<number>();
  for (let r = 0; r < dim; r += 1) {
    for (let c = 0; c < dim; c += 1) {
      const k = packDsmCellKey(r, c, dim);
      assert.equal(typeof k, 'number');
      assert.equal(Number.isInteger(k), true);
      assert.equal(k, r * dim + c);
      seen.add(k);
    }
  }
  assert.equal(seen.size, dim * dim);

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

  const probeCells = [
    { row: 0, col: 0, weight: 1, isUpperCycle: false },
    { row: win.r1, col: win.c1, weight: 2, isUpperCycle: true },
    { row: win.r1 + 1, col: win.c1, weight: 3, isUpperCycle: false },
    { row: win.r1, col: win.c1 + 1, weight: 4, isUpperCycle: false },
    { row: -1, col: 0, weight: 5, isUpperCycle: false },
  ];
  const expectedVisible = new Set(filterVisibleDsmCells(probeCells, win));
  for (const cell of probeCells) {
    assert.equal(isDsmCellVisible(cell, win), expectedVisible.has(cell));
  }

  const emptyWin = computeDsmViewportWindow({
    dimension: 0,
    cellSize: 18,
    labelMargin: 156,
    scrollLeft: 0,
    scrollTop: 0,
    viewportWidth: 900,
    viewportHeight: 700,
  });
  assert.equal(isDsmCellVisible({ row: 0, col: 0 }, emptyWin), false);

  const dsmSrc = readFileSync(
    new URL('../src/components/DsmMatrixView.tsx', import.meta.url),
    'utf8'
  );
  assert.ok(dsmSrc.includes('packDsmCellKey'));
  assert.ok(dsmSrc.includes('isDsmCellVisible'));
  assert.ok(!dsmSrc.includes('`${c.row}:${c.col}`'));
  assert.ok(!dsmSrc.includes('`${row}:${col}`'));
  assert.ok(!dsmSrc.includes('filterVisibleDsmCells'));
});

test('m17_l5_l6_dsm_matrix_view_clears_null_matrix_pins_headers_and_probes_dense_windows', () => {
  const dsmSrc = readFileSync(
    new URL('../src/components/DsmMatrixView.tsx', import.meta.url),
    'utf8'
  );

  // M-17: clearRect when !matrix before early return
  assert.ok(dsmSrc.includes('clearRect(0, 0, canvas.width, canvas.height)'));
  // L-6: reset hovered on refreshToken / matrix changes
  assert.ok(dsmSrc.includes('[matrix, refreshToken]'));
  // L-6: pinned header strips drawn after ctx.restore() with opaque background fills
  const restoreIdx = dsmSrc.indexOf('ctx.restore();');
  const rowHeaderIdx = dsmSrc.indexOf('LABEL_MARGIN - 8, y');
  const colHeaderIdx = dsmSrc.indexOf('ctx.rotate(-Math.PI / 4)');
  assert.ok(restoreIdx > 0);
  assert.ok(rowHeaderIdx > restoreIdx);
  assert.ok(colHeaderIdx > restoreIdx);
  // L-5: dense visible window probe via cellLookup.get(packDsmCellKey(...))
  assert.ok(dsmSrc.includes('visibleArea < matrix.cells.length'));
  assert.ok(dsmSrc.includes('cellLookup.get(packDsmCellKey(r, c, dim))'));
});
