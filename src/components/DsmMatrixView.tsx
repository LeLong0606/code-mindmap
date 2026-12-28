import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { dsmHitTestCell } from '../utils/binaryGraphDecoder.ts';
import type { DsmCellPayload, DsmMatrixPayload } from '../types.ts';

type DsmMatrixViewProps = {
  workspaceKey: string;
  refreshToken?: number;
  themeMode: 'dark' | 'light';
  depth?: number;
  onSelectClusterPair?: (fromLabel: string, toLabel: string) => void;
};

const LABEL_MARGIN = 156;
const MAX_CANVAS_BACKING_PX = 16384;

export function DsmMatrixView({
  workspaceKey,
  refreshToken = 0,
  themeMode,
  depth = 1,
  onSelectClusterPair,
}: DsmMatrixViewProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [matrix, setMatrix] = useState<DsmMatrixPayload | null>(null);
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

  const cellLookup = useMemo(() => {
    const map = new Map<string, DsmCellPayload>();
    if (matrix) {
      for (const c of matrix.cells) {
        map.set(`${c.row}:${c.col}`, c);
      }
    }
    return map;
  }, [matrix]);

  const dim = matrix?.labels.length ?? 0;
  const cellSize = dim > 40 ? 18 : dim > 20 ? 22 : 28;
  const canvasSize = LABEL_MARGIN + Math.max(1, dim) * cellSize + 24;

  // Draw static matrix only when data, dimensions, or theme changes (zero redraw on hover)
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !matrix) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const rawDpr = window.devicePixelRatio || 1;
    const dpr = Math.min(rawDpr, MAX_CANVAS_BACKING_PX / Math.max(1, canvasSize));
    canvas.width = Math.floor(canvasSize * dpr);
    canvas.height = Math.floor(canvasSize * dpr);
    canvas.style.width = `${canvasSize}px`;
    canvas.style.height = `${canvasSize}px`;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    const isDark = themeMode === 'dark';
    ctx.fillStyle = isDark ? '#141413' : '#FAF8F5';
    ctx.fillRect(0, 0, canvasSize, canvasSize);

    ctx.font = '11px monospace';
    for (let i = 0; i < dim; i += 1) {
      const label = matrix.labels[i].slice(0, 20);
      const y = LABEL_MARGIN + i * cellSize + cellSize * 0.68;

      ctx.fillStyle = isDark ? '#D6D3CD' : '#2E2D2A';
      ctx.textAlign = 'right';
      ctx.fillText(label, LABEL_MARGIN - 8, y);

      ctx.save();
      ctx.translate(LABEL_MARGIN + i * cellSize + cellSize * 0.6, LABEL_MARGIN - 8);
      ctx.rotate(-Math.PI / 4);
      ctx.textAlign = 'left';
      ctx.fillText(label, 0, 0);
      ctx.restore();
    }

    for (let r = 0; r < dim; r += 1) {
      for (let c = 0; c < dim; c += 1) {
        const x = LABEL_MARGIN + c * cellSize;
        const y = LABEL_MARGIN + r * cellSize;

        if (r === c) {
          ctx.fillStyle = isDark ? '#2A2926' : '#E7E3DC';
          ctx.fillRect(x + 1, y + 1, cellSize - 2, cellSize - 2);
        } else {
          ctx.fillStyle =
            r < c
              ? isDark
                ? 'rgba(248, 113, 113, 0.04)'
                : 'rgba(248, 113, 113, 0.06)'
              : isDark
              ? 'rgba(255,255,255,0.02)'
              : 'rgba(0,0,0,0.02)';
          ctx.fillRect(x + 1, y + 1, cellSize - 2, cellSize - 2);
        }

        const cell = cellLookup.get(`${r}:${c}`);
        if (cell) {
          ctx.fillStyle = cell.isUpperCycle ? '#F87171' : '#38BDF8';
          ctx.fillRect(x + 2, y + 2, cellSize - 4, cellSize - 4);
          ctx.fillStyle = '#0F172A';
          ctx.font = 'bold 10px monospace';
          ctx.textAlign = 'center';
          ctx.fillText(
            cell.weight > 99 ? '99+' : String(cell.weight),
            x + cellSize / 2,
            y + cellSize * 0.65
          );
        }
      }
    }
  }, [canvasSize, cellLookup, cellSize, dim, matrix, themeMode]);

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
            {hovered.cell ? ` (${hovered.cell.weight} refs${hovered.cell.isUpperCycle ? ' · CYCLE' : ''})` : ' (0 refs)'}
          </span>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-auto p-4">
        <div className="relative inline-block" style={{ width: canvasSize, height: canvasSize }}>
          <canvas
            ref={canvasRef}
            onMouseMove={(ev) => {
              const rect = ev.currentTarget.getBoundingClientRect();
              const hit = dsmHitTestCell(
                ev.clientX - rect.left,
                ev.clientY - rect.top,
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
                  : { row, col, cell: cellLookup.get(`${row}:${col}`) }
              );
            }}
            onMouseLeave={() => setHovered(null)}
            onClick={(ev) => {
              if (!matrix) return;
              const rect = ev.currentTarget.getBoundingClientRect();
              const hit = dsmHitTestCell(
                ev.clientX - rect.left,
                ev.clientY - rect.top,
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
