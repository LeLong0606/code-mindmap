import type { Edge, Node } from '@xyflow/react';
import type { ClusterGraphPayload } from '../types.ts';

export const MAX_MICRO_NODES = 250;
export const MACRO_AUTO_THRESHOLD = 300;

export function shouldDefaultToMacroView(fileCount: number): boolean {
  return fileCount >= MACRO_AUTO_THRESHOLD;
}

export function enforceMicroNodeCap<T extends { file: { id: number; usedByCount: number; importCount: number } }>(
  nodes: Node<T>[],
  edges: Edge[],
  cap = MAX_MICRO_NODES,
  focusId: number | null = null
): { nodes: Node<T>[]; edges: Edge[]; truncated: boolean } {
  if (nodes.length <= cap) {
    return { nodes, edges, truncated: false };
  }

  const ranked = [...nodes].sort((a, b) => {
    const af = a.data.file;
    const bf = b.data.file;
    const aFocus = focusId !== null && af.id === focusId ? 1 : 0;
    const bFocus = focusId !== null && bf.id === focusId ? 1 : 0;
    if (aFocus !== bFocus) return bFocus - aFocus;
    const aDeg = af.usedByCount + af.importCount;
    const bDeg = bf.usedByCount + bf.importCount;
    if (aDeg !== bDeg) return bDeg - aDeg;
    return af.id - bf.id;
  });

  const keptNodes = ranked.slice(0, Math.max(1, cap));
  const keptIds = new Set(keptNodes.map((n) => n.id));
  const keptEdges = edges.filter((e) => keptIds.has(e.source) && keptIds.has(e.target));

  return {
    nodes: keptNodes,
    edges: keptEdges,
    truncated: true,
  };
}

export type G6GraphData = {
  nodes: Array<{
    id: string;
    combo?: string;
    data: {
      label: string;
      path: string;
      fileCount: number;
      symbolCount: number;
      cycleCount: number;
      godCount: number;
      externalImports: number;
      externalUsedBy: number;
    };
    style: { x: number; y: number };
  }>;
  edges: Array<{
    id: string;
    source: string;
    target: string;
    data: { weight: number; hasCycle: boolean };
  }>;
  combos: Array<{
    id: string;
    data: { label: string };
  }>;
};

export function toG6ComboData(
  payload: ClusterGraphPayload,
  coordsByIndex?: Map<number, { x: number; y: number }>
): G6GraphData {
  const groupCounts = new Map<string, number>();
  for (const c of payload.clusters) {
    if (!c.path.includes('/')) continue;
    const parentGroup = c.path.split('/')[0];
    groupCounts.set(parentGroup, (groupCounts.get(parentGroup) ?? 0) + 1);
  }

  const comboMap = new Map<string, string>();
  const nodes: G6GraphData['nodes'] = [];

  payload.clusters.forEach((c, idx) => {
    let comboId: string | undefined;
    if (c.path.includes('/')) {
      const parentGroup = c.path.split('/')[0];
      if ((groupCounts.get(parentGroup) ?? 0) >= 2) {
        comboId = `combo:${parentGroup}`;
        if (!comboMap.has(comboId)) {
          comboMap.set(comboId, parentGroup);
        }
      }
    }

    const pos =
      typeof c.x === 'number' && typeof c.y === 'number' && (c.x !== 0 || c.y !== 0)
        ? { x: c.x, y: c.y }
        : coordsByIndex?.get(idx) ?? {
            x: (idx % 6) * 260,
            y: Math.floor(idx / 6) * 140,
          };

    nodes.push({
      id: c.id,
      ...(comboId ? { combo: comboId } : {}),
      data: {
        label: c.label,
        path: c.path,
        fileCount: c.fileCount,
        symbolCount: c.symbolCount,
        cycleCount: c.cycleCount,
        godCount: c.godCount,
        externalImports: c.externalImports,
        externalUsedBy: c.externalUsedBy,
      },
      style: {
        x: Number.isFinite(pos.x) ? pos.x : 0,
        y: Number.isFinite(pos.y) ? pos.y : 0,
      },
    });
  });

  const validIds = new Set(payload.clusters.map((c) => c.id));
  const edges: G6GraphData['edges'] = payload.edges
    .filter((e) => e.fromCluster !== e.toCluster && validIds.has(e.fromCluster) && validIds.has(e.toCluster))
    .map((e, idx) => ({
      id: `ce-${idx}-${e.fromCluster}-${e.toCluster}`,
      source: e.fromCluster,
      target: e.toCluster,
      data: { weight: e.weight, hasCycle: e.hasCycle },
    }));

  const combos = [...comboMap.entries()].map(([id, label]) => ({
    id,
    data: { label },
  }));

  return { nodes, edges, combos };
}
