export const MAX_DSM_CANVAS_BACKING_PX = 16384;

export type DsmViewportParams = {
  dimension: number;
  cellSize: number;
  labelMargin: number;
  scrollLeft: number;
  scrollTop: number;
  viewportWidth: number;
  viewportHeight: number;
  devicePixelRatio?: number;
};

export type DsmViewportWindow = {
  canvasWidth: number;
  canvasHeight: number;
  backingWidth: number;
  backingHeight: number;
  dpr: number;
  totalSize: number;
  offsetX: number;
  offsetY: number;
  r0: number;
  r1: number;
  c0: number;
  c1: number;
};

export function computeDsmViewportWindow(params: DsmViewportParams): DsmViewportWindow {
  const {
    dimension,
    cellSize,
    labelMargin,
    scrollLeft,
    scrollTop,
    viewportWidth,
    viewportHeight,
    devicePixelRatio = 1,
  } = params;

  const safeDim = Math.max(0, Math.floor(dimension));
  const safeCellSize = Math.max(1, cellSize);
  const totalSize = labelMargin + Math.max(1, safeDim) * safeCellSize + 24;

  const canvasWidth = Math.max(1, Math.min(Math.max(1, Math.ceil(viewportWidth)), totalSize));
  const canvasHeight = Math.max(1, Math.min(Math.max(1, Math.ceil(viewportHeight)), totalSize));

  const maxOffsetX = Math.max(0, totalSize - canvasWidth);
  const maxOffsetY = Math.max(0, totalSize - canvasHeight);
  const offsetX = Math.max(0, Math.min(Math.floor(scrollLeft), maxOffsetX));
  const offsetY = Math.max(0, Math.min(Math.floor(scrollTop), maxOffsetY));

  const rawDpr = Math.max(1, devicePixelRatio || 1);
  const maxCanvasDim = Math.max(canvasWidth, canvasHeight, 1);
  const dpr = Math.min(rawDpr, MAX_DSM_CANVAS_BACKING_PX / maxCanvasDim);
  const backingWidth = Math.max(1, Math.floor(canvasWidth * dpr));
  const backingHeight = Math.max(1, Math.floor(canvasHeight * dpr));

  const r0 = safeDim > 0 ? Math.max(0, Math.floor((offsetY - labelMargin) / safeCellSize)) : 0;
  const r1 =
    safeDim > 0
      ? Math.min(safeDim - 1, Math.floor((offsetY + canvasHeight - labelMargin) / safeCellSize))
      : -1;
  const c0 = safeDim > 0 ? Math.max(0, Math.floor((offsetX - labelMargin) / safeCellSize)) : 0;
  const c1 =
    safeDim > 0
      ? Math.min(safeDim - 1, Math.floor((offsetX + canvasWidth - labelMargin) / safeCellSize))
      : -1;

  return {
    canvasWidth,
    canvasHeight,
    backingWidth,
    backingHeight,
    dpr,
    totalSize,
    offsetX,
    offsetY,
    r0,
    r1,
    c0,
    c1,
  };
}

export function packDsmCellKey(row: number, col: number, dim: number): number {
  return row * dim + col;
}

export function isDsmCellVisible(
  cell: { row: number; col: number },
  win: DsmViewportWindow
): boolean {
  if (win.r1 < win.r0 || win.c1 < win.c0) return false;
  return cell.row >= win.r0 && cell.row <= win.r1 && cell.col >= win.c0 && cell.col <= win.c1;
}

export function filterVisibleDsmCells<T extends { row: number; col: number }>(
  cells: readonly T[],
  win: DsmViewportWindow
): T[] {
  if (win.r1 < win.r0 || win.c1 < win.c0) return [];
  const visible: T[] = [];
  for (const cell of cells) {
    if (isDsmCellVisible(cell, win)) {
      visible.push(cell);
    }
  }
  return visible;
}
