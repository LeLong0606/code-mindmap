import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { dsmHitTestCell } from '../utils/binaryGraphDecoder.ts';
import {
  computeDsmViewportWindow,
  isDsmCellVisible,
  packDsmCellKey,
} from '../utils/dsmViewport.ts';
import type { DsmCellPayload, DsmMatrixPayload } from '../types.ts';

type DsmMatrixViewProps = {
  workspaceKey: string;
  refreshToken?: number;
  themeMode: 'dark' | 'light';
  depth?: number;
  onSelectClusterPair?: (fromLabel: string, toLabel: string) => void;
};

const LABEL_MARGIN = 156;

export function DsmMatrixView({
  workspaceKey,
  refreshToken = 0,
  themeMode,
  depth = 1,
  onSelectClusterPair,
}: DsmMatrixViewProps) {
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [matrix, setMatrix] = useState<DsmMatrixPayload | null>(null);
  const [viewportSize, setViewportSize] = useState<{ width: number; height: number }>({
    width: 900,
    height: 700,
  });
  const [scrollPos, setScrollPos] = useState<{ left: number; top: number }>({
    left: 0,
    top: 0,
  });
  const [hovered, setHovered] = useState<{
    row: number;
    col: number;
    cell?: DsmCellPayload;
  } | null>(null);

  useEffect(() => {
    let cancelled = false;
    void invoke<DsmMatrixPayload>('get_dsm_matrix_cmd', { depth })
      .then((res) => {
        if (!cancelled) setMatrix(res);
      })
      .catch(() => {
        if (!cancelled) setMatrix(null);
      });
    return () => {
      cancelled = true;
    };
  }, [depth, refreshToken, workspaceKey]);

  useEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;

    const updateSize = () => {
      const w = Math.max(1, Math.floor(el.clientWidth));
      const h = Math.max(1, Math.floor(el.clientHeight));
      setViewportSize((prev) => (prev.width === w && prev.height === h ? prev : { width: w, height: h }));
    };

    updateSize();
    const observer = new ResizeObserver(updateSize);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const el = scrollContainerRef.current;
    if (el) {
      el.scrollLeft = 0;
      el.scrollTop = 0;
    }
    setScrollPos({ left: 0, top: 0 });
    setHovered(null);
  }, [workspaceKey, depth]);

  useEffect(() => {
    setHovered(null);
  }, [matrix, refreshToken]);

  const dim = matrix?.labels.length ?? 0;

  const cellLookup = useMemo(() => {
    const map = new Map<number, DsmCellPayload>();
    if (matrix) {
      for (let i = 0; i < matrix.cells.length; i += 1) {
        const c = matrix.cells[i];
        map.set(packDsmCellKey(c.row, c.col, dim), c);
      }
    }
    return map;
  }, [dim, matrix]);

  const cellSize = dim > 40 ? 18 : dim > 20 ? 22 : 28;

  const viewportWin = useMemo(
    () =>
      computeDsmViewportWindow({
        dimension: dim,
        cellSize,
        labelMargin: LABEL_MARGIN,
        scrollLeft: scrollPos.left,
        scrollTop: scrollPos.top,
        viewportWidth: viewportSize.width,
        viewportHeight: viewportSize.height,
        devicePixelRatio: typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1,
      }),
    [cellSize, dim, scrollPos.left, scrollPos.top, viewportSize.height, viewportSize.width]
  );

  // Draw only the visible viewport slice when data, dimensions, theme, or scroll window changes
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    if (!matrix) {
      ctx.save();
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      ctx.restore();
      return;
    }

    const {
      canvasWidth,
      canvasHeight,
      backingWidth,
      backingHeight,
      dpr,
      offsetX,
      offsetY,
      r0,
      r1,
      c0,
      c1,
    } = viewportWin;

    if (canvas.width !== backingWidth) canvas.width = backingWidth;
    if (canvas.height !== backingHeight) canvas.height = backingHeight;
    canvas.style.width = `${canvasWidth}px`;
    canvas.style.height = `${canvasHeight}px`;

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    const isDark = themeMode === 'dark';
    const bgColor = isDark ? '#141413' : '#FAF8F5';
    const labelColor = isDark ? '#D6D3CD' : '#2E2D2A';
    ctx.fillStyle = bgColor;
    ctx.fillRect(0, 0, canvasWidth, canvasHeight);

    ctx.save();
    ctx.translate(-offsetX, -offsetY);

    // Batch diagonal, upper-triangle, and lower-triangle backgrounds into 3 single-path fills
    if (r1 >= r0 && c1 >= c0) {
      ctx.beginPath();
      const diagStart = Math.max(r0, c0);
      const diagEnd = Math.min(r1, c1);
      for (let i = diagStart; i <= diagEnd; i += 1) {
        const x = LABEL_MARGIN + i * cellSize;
        const y = LABEL_MARGIN + i * cellSize;
        ctx.rect(x + 1, y + 1, cellSize - 2, cellSize - 2);
      }
      ctx.fillStyle = isDark ? '#2A2926' : '#E7E3DC';
      ctx.fill();

      ctx.beginPath();
      for (let r = r0; r <= r1; r += 1) {
        const colStart = Math.max(c0, r + 1);
        for (let c = colStart; c <= c1; c += 1) {
          ctx.rect(
            LABEL_MARGIN + c * cellSize + 1,
            LABEL_MARGIN + r * cellSize + 1,
            cellSize - 2,
            cellSize - 2
          );
        }
      }
      ctx.fillStyle = isDark ? 'rgba(248, 113, 113, 0.04)' : 'rgba(248, 113, 113, 0.06)';
      ctx.fill();

      ctx.beginPath();
      for (let r = r0; r <= r1; r += 1) {
        const colEnd = Math.min(c1, r - 1);
        for (let c = c0; c <= colEnd; c += 1) {
          ctx.rect(
            LABEL_MARGIN + c * cellSize + 1,
            LABEL_MARGIN + r * cellSize + 1,
            cellSize - 2,
            cellSize - 2
          );
        }
      }
      ctx.fillStyle = isDark ? 'rgba(255,255,255,0.02)' : 'rgba(0,0,0,0.02)';
      ctx.fill();

      const drawActiveCell = (cell: DsmCellPayload) => {
        const x = LABEL_MARGIN + cell.col * cellSize;
        const y = LABEL_MARGIN + cell.row * cellSize;
        ctx.fillStyle = cell.isUpperCycle ? '#F87171' : '#38BDF8';
        ctx.fillRect(x + 2, y + 2, cellSize - 4, cellSize - 4);
        ctx.fillStyle = '#0F172A';
        ctx.fillText(
          cell.weight > 99 ? '99+' : String(cell.weight),
          x + cellSize / 2,
          y + cellSize * 0.65
        );
      };

      const visibleArea = (r1 - r0 + 1) * (c1 - c0 + 1);
      ctx.font = 'bold 10px monospace';
      ctx.textAlign = 'center';
      if (visibleArea < matrix.cells.length) {
        for (let r = r0; r <= r1; r += 1) {
          for (let c = c0; c <= c1; c += 1) {
            const cell = cellLookup.get(packDsmCellKey(r, c, dim));
            if (cell) {
              drawActiveCell(cell);
            }
          }
        }
      } else {
        for (let i = 0; i < matrix.cells.length; i += 1) {
          const cell = matrix.cells[i];
          if (!isDsmCellVisible(cell, viewportWin)) continue;
          drawActiveCell(cell);
        }
      }
    }

    ctx.restore();

    // Pinned left row headers over opaque strip background
    if (canvasHeight > LABEL_MARGIN) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, LABEL_MARGIN, LABEL_MARGIN, canvasHeight - LABEL_MARGIN);
      ctx.clip();
      ctx.fillStyle = bgColor;
      ctx.fillRect(0, LABEL_MARGIN, LABEL_MARGIN, canvasHeight - LABEL_MARGIN);
      ctx.font = '11px monospace';
      ctx.fillStyle = labelColor;
      ctx.textAlign = 'right';
      for (let i = r0; i <= r1; i += 1) {
        const label = matrix.labels[i].slice(0, 20);
        const y = LABEL_MARGIN + i * cellSize + cellSize * 0.68 - offsetY;
        ctx.fillText(label, LABEL_MARGIN - 8, y);
      }
      ctx.restore();
    }

    // Pinned top rotated column headers over opaque strip background
    if (canvasWidth > LABEL_MARGIN) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(LABEL_MARGIN, 0, canvasWidth - LABEL_MARGIN, LABEL_MARGIN);
      ctx.clip();
      ctx.fillStyle = bgColor;
      ctx.fillRect(LABEL_MARGIN, 0, canvasWidth - LABEL_MARGIN, LABEL_MARGIN);
      ctx.font = '11px monospace';
      ctx.fillStyle = labelColor;
      for (let i = c0; i <= c1; i += 1) {
        const label = matrix.labels[i].slice(0, 20);
        const x = LABEL_MARGIN + i * cellSize + cellSize * 0.6 - offsetX;
        ctx.save();
        ctx.translate(x, LABEL_MARGIN - 8);
        ctx.rotate(-Math.PI / 4);
        ctx.textAlign = 'left';
        ctx.fillText(label, 0, 0);
        ctx.restore();
      }
      ctx.restore();
    }

    // Top-left corner mask so scrolled headers/cells never bleed into the origin box
    ctx.fillStyle = bgColor;
    ctx.fillRect(0, 0, LABEL_MARGIN, LABEL_MARGIN);
  }, [cellLookup, cellSize, dim, matrix, themeMode, viewportWin]);

  const scrollRafRef = useRef<number | null>(null);
  useEffect(() => {
    return () => {
      if (scrollRafRef.current !== null) {
        cancelAnimationFrame(scrollRafRef.current);
      }
    };
  }, []);

  return (
    <div className="flex h-full w-full flex-col overflow-hidden">
      <div
        className="flex shrink-0 items-center justify-between border-b px-4 py-2 text-xs"
        style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-subtle)' }}
      >
        <div className="flex items-center gap-3">
          <span className="font-semibold" style={{ color: 'var(--accent)' }}>
            Dependency Structure Matrix (DSM)
          </span>
          {matrix && (
            <span style={{ color: 'var(--text-secondary)' }}>
              {dim} modules · {matrix.cells.length} active pairs ·{' '}
              <strong style={{ color: matrix.cycleEdgeCount > 0 ? '#F87171' : '#4ADE80' }}>
                {matrix.cycleEdgeCount} cycle edge(s) above diagonal
              </strong>
            </span>
          )}
        </div>
        {hovered && matrix && (
          <span className="font-mono-code text-[11px]" style={{ color: 'var(--text-primary)' }}>
            {matrix.labels[hovered.row]} → {matrix.labels[hovered.col]}
            {hovered.cell
              ? ` (${hovered.cell.weight} refs${hovered.cell.isUpperCycle ? ' · CYCLE' : ''})`
              : ' (0 refs)'}
          </span>
        )}
      </div>

      <div
        ref={scrollContainerRef}
        onScroll={(ev) => {
          const target = ev.currentTarget;
          setHovered((prev) => (prev === null ? prev : null));
          if (scrollRafRef.current !== null) return;
          scrollRafRef.current = requestAnimationFrame(() => {
            scrollRafRef.current = null;
            const left = target.scrollLeft;
            const top = target.scrollTop;
            setScrollPos((prev) => (prev.left === left && prev.top === top ? prev : { left, top }));
          });
        }}
        className="min-h-0 flex-1 overflow-auto"
      >
        <div
          className="relative"
          style={{ width: viewportWin.totalSize, height: viewportWin.totalSize }}
        >
          <canvas
            ref={canvasRef}
            style={{
              position: 'absolute',
              left: viewportWin.offsetX,
              top: viewportWin.offsetY,
            }}
            onMouseMove={(ev) => {
              const rect = ev.currentTarget.getBoundingClientRect();
              const localX = ev.clientX - rect.left;
              const localY = ev.clientY - rect.top;
              if (localX < LABEL_MARGIN || localY < LABEL_MARGIN) {
                setHovered((prev) => (prev === null ? prev : null));
                return;
              }
              const hit = dsmHitTestCell(
                localX + viewportWin.offsetX,
                localY + viewportWin.offsetY,
                cellSize,
                LABEL_MARGIN,
                dim
              );
              if (!hit) {
                setHovered((prev) => (prev === null ? prev : null));
                return;
              }
              const [row, col] = hit;
              setHovered((prev) =>
                prev && prev.row === row && prev.col === col
                  ? prev
                  : { row, col, cell: cellLookup.get(packDsmCellKey(row, col, dim)) }
              );
            }}
            onMouseLeave={() => setHovered(null)}
            onClick={(ev) => {
              if (!matrix) return;
              const rect = ev.currentTarget.getBoundingClientRect();
              const localX = ev.clientX - rect.left;
              const localY = ev.clientY - rect.top;
              if (localX < LABEL_MARGIN || localY < LABEL_MARGIN) return;
              const hit = dsmHitTestCell(
                localX + viewportWin.offsetX,
                localY + viewportWin.offsetY,
                cellSize,
                LABEL_MARGIN,
                dim
              );
              if (!hit) return;
              const [row, col] = hit;
              onSelectClusterPair?.(matrix.labels[row], matrix.labels[col]);
            }}
          />
          {hovered && (
            <div
              className="pointer-events-none absolute border-2"
              style={{
                left: LABEL_MARGIN + hovered.col * cellSize + 1,
                top: LABEL_MARGIN + hovered.row * cellSize + 1,
                width: cellSize - 2,
                height: cellSize - 2,
                borderColor: '#D97757',
              }}
            />
          )}
        </div>
      </div>
    </div>
  );
}
