import type { FileNodeInfo, ImpactEdgePayload } from '../types.ts';

export const DEFAULT_FLOW_NODE_CAP = 140;
export const MAX_FLOW_NODE_CAP = 160;
export const SPINE_X = 0;
export const FLOW_NODE_WIDTH = 228;
export const FLOW_BASE_NODE_HEIGHT = 76;
export const FLOW_ROW_HEIGHT = 16;
export const FLOW_COL_SPACING = 330;
export const FLOW_ROW_GAP = 22;

export type FlowRoleColor = 'pink' | 'teal' | 'blue' | 'orange' | 'red' | 'amber';

export type FlowRolePalette = {
  role: FlowRoleColor;
  headerBg: string;
  accentHex: string;
  glowRgba: string;
};

export const FLOW_ROLE_PALETTES: Record<FlowRoleColor, FlowRolePalette> = {
  red: {
    role: 'red',
    headerBg: '#B91C1C',
    accentHex: '#F87171',
    glowRgba: 'rgba(248, 113, 113, 0.35)',
  },
  amber: {
    role: 'amber',
    headerBg: '#B45309',
    accentHex: '#FBBF24',
    glowRgba: 'rgba(251, 191, 36, 0.35)',
  },
  teal: {
    role: 'teal',
    headerBg: '#0F766E',
    accentHex: '#2DD4BF',
    glowRgba: 'rgba(45, 212, 191, 0.32)',
  },
  pink: {
    role: 'pink',
    headerBg: '#9D174D',
    accentHex: '#F472B6',
    glowRgba: 'rgba(244, 114, 182, 0.3)',
  },
  blue: {
    role: 'blue',
    headerBg: '#1D4ED8',
    accentHex: '#38BDF8',
    glowRgba: 'rgba(56, 189, 248, 0.32)',
  },
  orange: {
    role: 'orange',
    headerBg: '#C2410C',
    accentHex: '#FB923C',
    glowRgba: 'rgba(251, 146, 60, 0.32)',
  },
};

export type FlowSubsetInput = {
  nodes: readonly FileNodeInfo[];
  edges: readonly ImpactEdgePayload[];
  focusFileId: number | null;
  impactFileIds?: ReadonlySet<number>;
  cycleGroups?: readonly (readonly number[])[];
  liveFileIds?: ReadonlySet<number>;
  selectedFolderPath?: string | null;
  maxNodes?: number;
  maxEdges?: number;
};

export type FlowSubsetResult = {
  nodes: FileNodeInfo[];
  edges: ImpactEdgePayload[];
  hubFileIds: Set<number>;
  cycleFileIds: Set<number>;
  truncated: boolean;
  totalFiles: number;
  totalEdges: number;
};

export type FlowLayoutNode = {
  id: number;
  file: FileNodeInfo;
  x: number;
  y: number;
  width: number;
  height: number;
  col: number; // 0 = vertical hub spine, >= 1 = fanned layered columns
  isSpineHub: boolean;
  isFocus: boolean;
  isCycle: boolean;
  folderKey: string;
  role: FlowRoleColor;
  shortTitle: string;
  badgeLabel: string | null;
  badgeColor: string | null;
  subRows: Array<{ label: string; valueText: string; ratio: number; color: string }>;
  inputPort: { x: number; y: number };
  outputPort: { x: number; y: number };
};

export type FlowLayoutEdge = {
  id: string;
  fromFile: number;
  toFile: number;
  symbolHint?: string | null;
  p0: { x: number; y: number };
  cp1: { x: number; y: number };
  cp2: { x: number; y: number };
  p1: { x: number; y: number };
  isFromSpine: boolean;
  isCycleEdge: boolean;
};

export type FlowLayoutGraph = {
  nodes: FlowLayoutNode[];
  edges: FlowLayoutEdge[];
  nodeById: Map<number, FlowLayoutNode>;
  spineLineX: number;
  spinePortYs: number[];
  bounds: { minX: number; minY: number; maxX: number; maxY: number };
};

export function extractFolderKey(relPath: string): string {
  const norm = relPath.replace(/\\/g, '/').replace(/^\.\//, '');
  const idx = norm.indexOf('/');
  return idx === -1 ? '(root)' : norm.slice(0, idx);
}

export function assignRoleColor(
  file: FileNodeInfo,
  isSpineHub: boolean,
  isCycle: boolean
): FlowRolePalette {
  if (isCycle) return FLOW_ROLE_PALETTES.red;
  if (file.isGodFile) return FLOW_ROLE_PALETTES.amber;
  if (isSpineHub) return FLOW_ROLE_PALETTES.teal;

  const folder = extractFolderKey(file.relPath).toLowerCase();
  let hash = 0;
  for (let i = 0; i < folder.length; i += 1) {
    hash = (hash * 31 + folder.charCodeAt(i)) >>> 0;
  }
  const paletteChoices: FlowRoleColor[] = ['pink', 'blue', 'orange'];
  return FLOW_ROLE_PALETTES[paletteChoices[hash % paletteChoices.length]];
}

export function estimateFlowNodeHeight(file: FileNodeInfo, isCycle = false): number {
  const rowCount = file.symbols.length > 0 || isCycle ? 3 : 2;
  return FLOW_BASE_NODE_HEIGHT + Math.max(0, rowCount - 2) * FLOW_ROW_HEIGHT;
}

export function selectHighSignalSubset(input: FlowSubsetInput): FlowSubsetResult {
  const cap = Math.min(MAX_FLOW_NODE_CAP, Math.max(1, input.maxNodes ?? DEFAULT_FLOW_NODE_CAP));
  const edgeCap = Math.max(1, input.maxEdges ?? 420);

  const cycleFileIds = new Set<number>();
  for (const grp of input.cycleGroups ?? []) {
    if (grp.length < 2) continue;
    for (const fid of grp) {
      cycleFileIds.add(fid);
    }
  }

  const adj = new Map<number, number[]>();
  for (const e of input.edges) {
    if (e.fromFile === e.toFile) continue;
    const outList = adj.get(e.fromFile);
    if (outList) outList.push(e.toFile);
    else adj.set(e.fromFile, [e.toFile]);
    const inList = adj.get(e.toFile);
    if (inList) inList.push(e.fromFile);
    else adj.set(e.toFile, [e.fromFile]);
  }

  const hop1 = new Set<number>();
  const hop2 = new Set<number>();
  if (input.focusFileId !== null) {
    for (const nb of adj.get(input.focusFileId) ?? []) {
      if (nb !== input.focusFileId) hop1.add(nb);
    }
    for (const h1 of hop1) {
      for (const nb of adj.get(h1) ?? []) {
        if (nb !== input.focusFileId && !hop1.has(nb)) {
          hop2.add(nb);
        }
      }
    }
  }

  const folderNorm = input.selectedFolderPath
    ? input.selectedFolderPath.replace(/\\/g, '/').replace(/^\/+|\/+$/g, '').toLowerCase()
    : null;

  const scored = input.nodes.map((file) => {
    let score = file.usedByCount * 120 + file.importCount * 40;
    if (file.id === input.focusFileId) score += 1_000_000;
    if (input.liveFileIds?.has(file.id)) score += 200_000;
    if (input.impactFileIds?.has(file.id)) score += 150_000;
    if (hop1.has(file.id)) score += 100_000;
    if (hop2.has(file.id)) score += 40_000;
    if (cycleFileIds.has(file.id)) score += 30_000;
    if (file.isGodFile) score += 20_000;
    if (folderNorm) {
      const relNorm = file.relPath.replace(/\\/g, '/').toLowerCase();
      if (relNorm === folderNorm || relNorm.startsWith(`${folderNorm}/`)) {
        score += 25_000;
      }
    }
    return { file, score };
  });

  scored.sort((a, b) => b.score - a.score || a.file.id - b.file.id);
  const keptNodes = scored.slice(0, cap).map((item) => item.file);
  const keptIds = new Set(keptNodes.map((n) => n.id));

  const seenEdges = new Set<string>();
  const validEdges: ImpactEdgePayload[] = [];
  for (const e of input.edges) {
    if (e.fromFile === e.toFile) continue;
    if (!keptIds.has(e.fromFile) || !keptIds.has(e.toFile)) continue;
    const key = `${e.fromFile}->${e.toFile}`;
    if (seenEdges.has(key)) continue;
    seenEdges.add(key);
    validEdges.push(e);
  }

  validEdges.sort((a, b) => {
    const aFocus = Number(a.fromFile === input.focusFileId || a.toFile === input.focusFileId);
    const bFocus = Number(b.fromFile === input.focusFileId || b.toFile === input.focusFileId);
    if (bFocus !== aFocus) return bFocus - aFocus;
    const aCyc = Number(cycleFileIds.has(a.fromFile) && cycleFileIds.has(a.toFile));
    const bCyc = Number(cycleFileIds.has(b.fromFile) && cycleFileIds.has(b.toFile));
    if (bCyc !== aCyc) return bCyc - aCyc;
    return a.fromFile - b.fromFile || a.toFile - b.toFile;
  });

  const keptEdges = validEdges.slice(0, edgeCap);
  const hubFileIds = new Set<number>();
  for (const n of keptNodes) {
    if (n.usedByCount >= 5 || n.isGodFile) {
      hubFileIds.add(n.id);
    }
  }

  return {
    nodes: keptNodes,
    edges: keptEdges,
    hubFileIds,
    cycleFileIds,
    truncated: input.nodes.length > keptNodes.length || validEdges.length > keptEdges.length,
    totalFiles: input.nodes.length,
    totalEdges: input.edges.length,
  };
}

function precomputeNodeCardDisplay(
  file: FileNodeInfo,
  isCycle: boolean,
  isSpineHub: boolean
): { shortTitle: string; badgeLabel: string | null; badgeColor: string | null } {
  const slashIdx = file.relPath.lastIndexOf('/');
  const baseName = slashIdx === -1 ? file.relPath : file.relPath.slice(slashIdx + 1);
  const shortTitle = baseName.length <= 24 ? baseName : `${baseName.slice(0, 21)}...`;
  if (isCycle) {
    return { shortTitle, badgeLabel: 'CYCLE', badgeColor: '#FECACA' };
  }
  if (file.isGodFile) {
    return { shortTitle, badgeLabel: 'GOD', badgeColor: '#FEF08A' };
  }
  if (isSpineHub) {
    return { shortTitle, badgeLabel: 'HUB', badgeColor: '#CCFBF1' };
  }
  return { shortTitle, badgeLabel: null, badgeColor: null };
}

export function evalCubicBezierInto(
  p0: { x: number; y: number },
  cp1: { x: number; y: number },
  cp2: { x: number; y: number },
  p1: { x: number; y: number },
  t: number,
  out: { x: number; y: number }
): void {
  const u = 1 - t;
  const uu = u * u;
  const tt = t * t;
  const uuu = uu * u;
  const ttt = tt * t;
  out.x = uuu * p0.x + 3 * uu * t * cp1.x + 3 * u * tt * cp2.x + ttt * p1.x;
  out.y = uuu * p0.y + 3 * uu * t * cp1.y + 3 * u * tt * cp2.y + ttt * p1.y;
}

export function evalCubicBezier(
  p0: { x: number; y: number },
  cp1: { x: number; y: number },
  cp2: { x: number; y: number },
  p1: { x: number; y: number },
  t: number
): { x: number; y: number } {
  const out = { x: 0, y: 0 };
  evalCubicBezierInto(p0, cp1, cp2, p1, t, out);
  return out;
}

export function hitTestFlowNode(
  worldX: number,
  worldY: number,
  nodes: readonly FlowLayoutNode[]
): FlowLayoutNode | null {
  for (let i = nodes.length - 1; i >= 0; i -= 1) {
    const n = nodes[i];
    if (
      worldX >= n.x &&
      worldX <= n.x + n.width &&
      worldY >= n.y &&
      worldY <= n.y + n.height
    ) {
      return n;
    }
  }
  return null;
}

function computeBezierControlPoints(
  p0: { x: number; y: number },
  p1: { x: number; y: number },
  edgeIdx: number
): { cp1: { x: number; y: number }; cp2: { x: number; y: number } } {
  if (p1.x > p0.x) {
    const dx = Math.max(80, Math.abs(p1.x - p0.x) * 0.48);
    return {
      cp1: { x: p0.x + dx, y: p0.y },
      cp2: { x: p1.x - dx, y: p1.y },
    };
  }
  const dir = p1.y >= p0.y ? -1 : 1;
  const arch = (68 + (edgeIdx % 5) * 14) * dir;
  return {
    cp1: { x: p0.x + 76, y: p0.y + arch },
    cp2: { x: p1.x - 76, y: p1.y + arch },
  };
}

export function layoutVerticalHubSpine(
  subset: FlowSubsetResult,
  focusFileId: number | null
): FlowLayoutGraph {
  if (subset.nodes.length === 0) {
    return {
      nodes: [],
      edges: [],
      nodeById: new Map(),
      spineLineX: SPINE_X + FLOW_NODE_WIDTH,
      spinePortYs: [],
      bounds: { minX: 0, minY: 0, maxX: 0, maxY: 0 },
    };
  }

  const maxHubCap = Math.min(14, Math.max(3, Math.floor(subset.nodes.length * 0.16)));
  const sortedByIn = [...subset.nodes].sort(
    (a, b) => b.usedByCount - a.usedByCount || a.id - b.id
  );
  const spineHubIds = new Set<number>();
  for (const f of sortedByIn) {
    if (spineHubIds.size >= maxHubCap) break;
    if (f.usedByCount >= 5 || f.isGodFile || subset.nodes.length <= 3) {
      spineHubIds.add(f.id);
    }
  }
  if (spineHubIds.size === 0 && sortedByIn.length > 0) {
    const fallbackCap = Math.min(3, sortedByIn.length);
    for (let i = 0; i < fallbackCap; i += 1) {
      spineHubIds.add(sortedByIn[i].id);
    }
  }

  const outAdj = new Map<number, number[]>();
  const inAdj = new Map<number, number[]>();
  for (const e of subset.edges) {
    const outList = outAdj.get(e.fromFile);
    if (outList) outList.push(e.toFile);
    else outAdj.set(e.fromFile, [e.toFile]);
    const inList = inAdj.get(e.toFile);
    if (inList) inList.push(e.fromFile);
    else inAdj.set(e.toFile, [e.fromFile]);
  }

  const colMap = new Map<number, number>();
  const queue: Array<{ id: number; col: number }> = [];
  for (const hid of spineHubIds) {
    colMap.set(hid, 0);
    queue.push({ id: hid, col: 0 });
  }
  if (focusFileId !== null && !colMap.has(focusFileId)) {
    const hasHubNeighbor = (outAdj.get(focusFileId) ?? []).some((id) => spineHubIds.has(id)) ||
      (inAdj.get(focusFileId) ?? []).some((id) => spineHubIds.has(id));
    if (hasHubNeighbor) {
      colMap.set(focusFileId, 1);
      queue.push({ id: focusFileId, col: 1 });
    }
  }

  let head = 0;
  while (head < queue.length) {
    const cur = queue[head];
    head += 1;
    const nextCol = Math.min(3, Math.max(1, cur.col + 1));
    for (const nb of outAdj.get(cur.id) ?? []) {
      if (!colMap.has(nb)) {
        colMap.set(nb, nextCol);
        queue.push({ id: nb, col: nextCol });
      }
    }
    for (const caller of inAdj.get(cur.id) ?? []) {
      if (!colMap.has(caller)) {
        colMap.set(caller, nextCol);
        queue.push({ id: caller, col: nextCol });
      }
    }
  }

  for (const f of subset.nodes) {
    if (!colMap.has(f.id)) {
      const col = f.importCount > f.usedByCount ? 2 : 1;
      colMap.set(f.id, col);
    }
  }

  let maxUsedBy = 1;
  let maxImports = 1;
  for (const f of subset.nodes) {
    if (f.usedByCount > maxUsedBy) maxUsedBy = f.usedByCount;
    if (f.importCount > maxImports) maxImports = f.importCount;
  }

  const columns = new Map<number, FileNodeInfo[]>();
  for (const f of subset.nodes) {
    const col = colMap.get(f.id) ?? 1;
    const bucket = columns.get(col);
    if (bucket) bucket.push(f);
    else columns.set(col, [f]);
  }

  const layoutNodes: FlowLayoutNode[] = [];
  const nodeById = new Map<number, FlowLayoutNode>();
  const spinePortYs: number[] = [];

  for (const [col, list] of columns.entries()) {
    list.sort((a, b) => {
      const fa = extractFolderKey(a.relPath);
      const fb = extractFolderKey(b.relPath);
      return (
        fa.localeCompare(fb) ||
        b.usedByCount + b.importCount - (a.usedByCount + a.importCount) ||
        a.id - b.id
      );
    });

    const heights = list.map((f) => estimateFlowNodeHeight(f, subset.cycleFileIds.has(f.id)));
    const totalH =
      heights.reduce((s, h) => s + h, 0) + Math.max(0, list.length - 1) * FLOW_ROW_GAP;
    let cursorY = -totalH / 2;
    const x = SPINE_X + col * FLOW_COL_SPACING;

    list.forEach((f, idx) => {
      const isSpineHub = col === 0;
      const isCycle = subset.cycleFileIds.has(f.id);
      const height = heights[idx];
      const role = assignRoleColor(f, isSpineHub, isCycle).role;

      const subRows: FlowLayoutNode['subRows'] = [
        {
          label: 'CALLERS',
          valueText: String(f.usedByCount),
          ratio: Math.min(1, f.usedByCount / maxUsedBy),
          color: '#2DD4BF',
        },
        {
          label: 'IMPORTS',
          valueText: String(f.importCount),
          ratio: Math.min(1, f.importCount / maxImports),
          color: '#FB923C',
        },
      ];
      if (isCycle) {
        subRows.push({
          label: 'CYCLE SCC',
          valueText: 'LOOP',
          ratio: 1,
          color: '#F87171',
        });
      } else if (f.symbols.length > 0) {
        subRows.push({
          label: f.symbols[0].name.slice(0, 14),
          valueText: `${f.symbols.length} SYM`,
          ratio: Math.min(1, f.symbols.length / 20),
          color: '#38BDF8',
        });
      }

      const midY = cursorY + height / 2;
      const { shortTitle, badgeLabel, badgeColor } = precomputeNodeCardDisplay(
        f,
        isCycle,
        isSpineHub
      );

      const node: FlowLayoutNode = {
        id: f.id,
        file: f,
        x,
        y: cursorY,
        width: FLOW_NODE_WIDTH,
        height,
        col,
        isSpineHub,
        isFocus: f.id === focusFileId,
        isCycle,
        folderKey: extractFolderKey(f.relPath),
        role,
        shortTitle,
        badgeLabel,
        badgeColor,
        subRows,
        inputPort: { x, y: midY },
        outputPort: { x: x + FLOW_NODE_WIDTH, y: midY },
      };

      if (isSpineHub) {
        spinePortYs.push(midY);
      }
      layoutNodes.push(node);
      nodeById.set(f.id, node);
      cursorY += height + FLOW_ROW_GAP;
    });
  }

  const layoutEdges: FlowLayoutEdge[] = [];
  subset.edges.forEach((e, idx) => {
    const src = nodeById.get(e.fromFile);
    const dst = nodeById.get(e.toFile);
    if (!src || !dst) return;
    const p0 = src.outputPort;
    const p1 = dst.inputPort;
    const { cp1, cp2 } = computeBezierControlPoints(p0, p1, idx);
    layoutEdges.push({
      id: `${e.fromFile}->${e.toFile}`,
      fromFile: e.fromFile,
      toFile: e.toFile,
      symbolHint: e.symbolHint,
      p0,
      cp1,
      cp2,
      p1,
      isFromSpine: src.isSpineHub,
      isCycleEdge: subset.cycleFileIds.has(e.fromFile) && subset.cycleFileIds.has(e.toFile),
    });
  });

  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const n of layoutNodes) {
    if (n.x < minX) minX = n.x;
    if (n.y < minY) minY = n.y;
    if (n.x + n.width > maxX) maxX = n.x + n.width;
    if (n.y + n.height > maxY) maxY = n.y + n.height;
  }

  return {
    nodes: layoutNodes,
    edges: layoutEdges,
    nodeById,
    spineLineX: SPINE_X + FLOW_NODE_WIDTH,
    spinePortYs,
    bounds: {
      minX: Number.isFinite(minX) ? minX : 0,
      minY: Number.isFinite(minY) ? minY : 0,
      maxX: Number.isFinite(maxX) ? maxX : 0,
      maxY: Number.isFinite(maxY) ? maxY : 0,
    },
  };
}
