import type { FileNodeInfo, TrailStep } from '../types.ts';
import { LIVE_PULSE_TTL_MS, type StudioViewMode } from './neuralFlowEngine.ts';

export const COL_SPACING = 440;
export const NODE_GAP_Y = 36;
export const MAX_TRAIL_STEPS = 50;

export type RebalanceableNodeData = {
  file: FileNodeInfo;
  isFocus: boolean;
  showAllSymbols?: boolean;
};

export type RebalanceableNode = {
  id: string;
  position: { x: number; y: number };
  measured?: { height?: number };
  data: RebalanceableNodeData;
};

export function estimateNodeHeight(
  file: FileNodeInfo,
  isFocus: boolean,
  showAllSymbols = false
): number {
  const shownSyms = showAllSymbols
    ? file.symbols.length
    : Math.min(file.symbols.length, isFocus ? 6 : 3);
  const footerH = file.usedByCount > 0 || file.importCount > 0 ? 32 : 0;
  if (shownSyms === 0) return 92 + footerH;
  const symRows = Math.ceil(shownSyms / 2);
  const symHeight =
    showAllSymbols && file.symbols.length > 10 ? Math.min(320, symRows * 30) : symRows * 30;
  return 104 + symHeight + footerH;
}

export function nodeHeight(n: RebalanceableNode): number {
  const est = estimateNodeHeight(n.data.file, n.data.isFocus, n.data.showAllSymbols);
  return Math.max(n.measured?.height ?? 0, est);
}

function packSortedColumn<TNode extends RebalanceableNode>(
  col: number,
  colNodes: TNode[],
  nextPos: Map<string, { x: number; y: number }>
): void {
  const sorted = [...colNodes].sort((a, b) => a.position.y - b.position.y);
  const heights = sorted.map(nodeHeight);
  const totalH =
    heights.reduce((sum, h) => sum + h, 0) + Math.max(0, sorted.length - 1) * NODE_GAP_Y;
  let cursorY = -totalH / 2;
  for (let idx = 0; idx < sorted.length; idx += 1) {
    nextPos.set(sorted[idx].id, { x: col * COL_SPACING, y: cursorY });
    cursorY += heights[idx] + NODE_GAP_Y;
  }
}

export function rebalanceSingleColumn<TNode extends RebalanceableNode>(
  nodes: readonly TNode[],
  targetCol: number
): TNode[] {
  const list = nodes.filter((n) => Math.round(n.position.x / COL_SPACING) === targetCol);
  if (list.length === 0) return [...nodes];

  const nextPos = new Map<string, { x: number; y: number }>();
  packSortedColumn(targetCol, list, nextPos);
  return nodes.map((n) => {
    const p = nextPos.get(n.id);
    return p ? { ...n, position: p } : n;
  });
}

export function rebalanceAllColumns<TNode extends RebalanceableNode>(
  nodes: readonly TNode[]
): TNode[] {
  if (nodes.length === 0) return [];
  const byCol = new Map<number, TNode[]>();
  for (const n of nodes) {
    const col = Math.round(n.position.x / COL_SPACING);
    const group = byCol.get(col);
    if (group) {
      group.push(n);
    } else {
      byCol.set(col, [n]);
    }
  }

  const nextPos = new Map<string, { x: number; y: number }>();
  for (const [col, colNodes] of byCol.entries()) {
    packSortedColumn(col, colNodes, nextPos);
  }

  return nodes.map((n) => {
    const p = nextPos.get(n.id);
    return p ? { ...n, position: p } : n;
  });
}

export function appendCappedTrailStep(
  prev: readonly TrailStep[],
  step: TrailStep,
  maxSteps = MAX_TRAIL_STEPS
): { trail: TrailStep[]; activeIdx: number } {
  const next = [...prev, step];
  const capped = next.length > maxSteps ? next.slice(next.length - maxSteps) : next;
  return { trail: capped, activeIdx: capped.length - 1 };
}

export function appendCappedTrailEdge<TEdge extends { id: string }>(
  prev: readonly TEdge[],
  newEdge: TEdge,
  maxTrailEdges = MAX_TRAIL_STEPS
): TEdge[] {
  const nonTrail: TEdge[] = [];
  const trailEdges: TEdge[] = [];
  for (const e of prev) {
    if (e.id.startsWith('trail-')) {
      trailEdges.push(e);
    } else {
      nonTrail.push(e);
    }
  }

  if (!trailEdges.some((e) => e.id === newEdge.id)) {
    trailEdges.push(newEdge);
  }

  const cappedTrail =
    trailEdges.length > maxTrailEdges
      ? trailEdges.slice(trailEdges.length - maxTrailEdges)
      : trailEdges;

  return [...nonTrail, ...cappedTrail];
}

export function pruneExpiredPulseTs(
  pulseTs: Readonly<Record<number, number>>,
  nowMs: number,
  ttlMs = LIVE_PULSE_TTL_MS
): Record<number, number> {
  const next: Record<number, number> = {};
  for (const [key, ts] of Object.entries(pulseTs)) {
    if (nowMs - ts <= ttlMs) {
      next[Number(key)] = ts;
    }
  }
  return next;
}

export function buildMountedNodeIds(
  nodeCols: ReadonlyMap<number, number>,
  addedNodeIds: readonly (string | number)[]
): Set<number> {
  const mounted = new Set<number>(nodeCols.keys());
  for (let i = 0; i < addedNodeIds.length; i += 1) {
    const id = Number(addedNodeIds[i]);
    if (Number.isFinite(id)) {
      mounted.add(id);
    }
  }
  return mounted;
}

export function filterMountedTrailEdges<TEdge extends { source: string; target: string }>(
  edges: readonly TEdge[],
  mountedIds: ReadonlySet<number>
): TEdge[] {
  return edges.filter(
    (e) => mountedIds.has(Number(e.source)) && mountedIds.has(Number(e.target))
  );
}

export function computeEarliestPulseExpiryDelay(
  pulseTs: Readonly<Record<number, number>>,
  nowMs: number,
  ttlMs = LIVE_PULSE_TTL_MS
): number | null {
  let earliestTs = Infinity;
  for (const ts of Object.values(pulseTs)) {
    if (ts < earliestTs) {
      earliestTs = ts;
    }
  }
  if (!Number.isFinite(earliestTs)) {
    return null;
  }
  // +1ms ensures `nowMs - ts > ttlMs` holds when the sweep timer executes
  return Math.max(0, earliestTs + ttlMs - nowMs + 1);
}

export function pruneExpiredPulseState<TPulse>(
  livePulses: Readonly<Record<number, TPulse>>,
  flowPulseTs: Readonly<Record<number, number>>,
  nowMs: number,
  ttlMs = LIVE_PULSE_TTL_MS
): {
  livePulses: Record<number, TPulse>;
  flowPulseTs: Record<number, number>;
  changed: boolean;
} {
  const nextTs = pruneExpiredPulseTs(flowPulseTs, nowMs, ttlMs);
  const tsCountBefore = Object.keys(flowPulseTs).length;
  const tsCountAfter = Object.keys(nextTs).length;
  const nextPulses: Record<number, TPulse> = {};
  let pulsePruned = false;

  for (const [key, pulse] of Object.entries(livePulses)) {
    const id = Number(key);
    if (id in nextTs) {
      nextPulses[id] = pulse;
    } else {
      pulsePruned = true;
    }
  }

  const changed = pulsePruned || tsCountAfter !== tsCountBefore;
  return {
    livePulses: changed ? nextPulses : { ...livePulses },
    flowPulseTs: changed ? nextTs : { ...flowPulseTs },
    changed,
  };
}

export function shouldFetchPreview(
  previewOpen: boolean,
  viewMode: StudioViewMode,
  flowDockOpen = true
): boolean {
  return viewMode === 'flow' ? flowDockOpen : previewOpen;
}

export function isCurrentRequestSeq(
  capturedWorkspaceSeq: number,
  currentWorkspaceSeq: number,
  capturedRequestSeq?: number,
  currentRequestSeq?: number
): boolean {
  if (capturedWorkspaceSeq !== currentWorkspaceSeq) {
    return false;
  }
  if (capturedRequestSeq !== undefined && currentRequestSeq !== undefined) {
    return capturedRequestSeq === currentRequestSeq;
  }
  return true;
}
