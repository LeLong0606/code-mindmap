import type {
  FileNodeInfo,
  ImpactPayload,
  LiveEventWithId,
  WorkspaceHealthPayload,
} from '../types.ts';
import type { FlowLayoutGraph } from './neuralFlowLayout.ts';

export type FlowMode = 'overview' | 'impact' | 'cycle' | 'live';
export type StudioViewMode = 'micro' | 'macro' | 'dsm' | 'flow';

export type CameraState = {
  x: number;
  y: number;
  zoom: number;
};

export type CameraVelocity = {
  vx: number;
  vy: number;
  vZoom: number;
};

export type CometParticle = {
  edgeId: string;
  t: number; // [0..1)
  speed: number;
  color: string;
  length: number;
  delaySec: number;
};

export type ActiveEdgeHighlight = {
  edgeId: string;
  color: string;
  opacity: number;
  width: number;
  hopDepth?: number;
};

export type LivePulseEntry = {
  fileId: number;
  action: string;
  provider?: string | null;
  ts: number;
};

export type FlowLogEntry = {
  id: string;
  ts: number;
  tag: 'EDIT' | 'READ' | 'CREATE' | 'DELETE' | 'IMPACT' | 'CYCLE' | 'FOCUS';
  message: string;
  fileId: number | null;
  color: string;
};

export type ModuleLoadItem = {
  folder: string;
  fileCount: number;
  couplingRatio: number; // [0..1]
  cycleCount: number;
  godCount: number;
  statusColor: string;
};

export type FlowHudStats = {
  files: number;
  edges: number;
  active: number;
  cycles: number;
  god: number;
  healthScore: number | null;
  focusedFileLabel: string;
};

export type FlowDockKpis = {
  scoreText: string;
  scoreColor: string;
  blastText: string;
  cycleText: string;
  godText: string;
  deadText: string;
};

export const MAX_CANVAS_BACKING_PX = 16384;
export const LIVE_PULSE_TTL_MS = 2800;
export const MAX_FLOW_LOG_ENTRIES = 100;

let logSeqCounter = 0;

export function clampCanvasDpr(
  cssWidth: number,
  cssHeight: number,
  rawDpr: number,
  maxBackingPx = MAX_CANVAS_BACKING_PX
): number {
  const safeDpr = Number.isFinite(rawDpr) && rawDpr > 0 ? rawDpr : 1;
  const maxDim = Math.max(1, cssWidth, cssHeight);
  return Math.max(0.25, Math.min(safeDpr, maxBackingPx / maxDim));
}

export function screenToWorld(
  sx: number,
  sy: number,
  camera: CameraState,
  viewportW: number,
  viewportH: number
): { x: number; y: number } {
  return {
    x: (sx - viewportW / 2) / camera.zoom + camera.x,
    y: (sy - viewportH / 2) / camera.zoom + camera.y,
  };
}

export function worldToScreen(
  wx: number,
  wy: number,
  camera: CameraState,
  viewportW: number,
  viewportH: number
): { x: number; y: number } {
  return {
    x: (wx - camera.x) * camera.zoom + viewportW / 2,
    y: (wy - camera.y) * camera.zoom + viewportH / 2,
  };
}

export function stepCameraSpring(
  current: CameraState,
  velocity: CameraVelocity,
  target: CameraState,
  dtSec: number
): { camera: CameraState; velocity: CameraVelocity; settled: boolean } {
  const dt = Math.min(0.05, Math.max(0, Number.isFinite(dtSec) ? dtSec : 0));
  if (dt === 0) {
    return { camera: current, velocity, settled: false };
  }

  const k = 140;
  const c = 2 * Math.sqrt(k);

  const ax = k * (target.x - current.x) - c * velocity.vx;
  const ay = k * (target.y - current.y) - c * velocity.vy;
  const az = k * (target.zoom - current.zoom) - c * velocity.vZoom;

  const vx = velocity.vx + ax * dt;
  const vy = velocity.vy + ay * dt;
  const vZoom = velocity.vZoom + az * dt;

  const x = current.x + vx * dt;
  const y = current.y + vy * dt;
  const zoom = Math.max(0.18, Math.min(2.6, current.zoom + vZoom * dt));

  const dx = Math.abs(target.x - x);
  const dy = Math.abs(target.y - y);
  const dz = Math.abs(target.zoom - zoom);
  const speedSq = vx * vx + vy * vy;

  if (dx < 0.25 && dy < 0.25 && dz < 0.001 && speedSq < 0.25) {
    return {
      camera: { ...target },
      velocity: { vx: 0, vy: 0, vZoom: 0 },
      settled: true,
    };
  }

  return {
    camera: { x, y, zoom },
    velocity: { vx, vy, vZoom },
    settled: false,
  };
}

export function computeFitCamera(
  bounds: FlowLayoutGraph['bounds'],
  viewportW: number,
  viewportH: number,
  paddingPx = 56
): CameraState {
  const bw = Math.max(1, bounds.maxX - bounds.minX);
  const bh = Math.max(1, bounds.maxY - bounds.minY);
  const availW = Math.max(80, viewportW - paddingPx * 2);
  const availH = Math.max(80, viewportH - paddingPx * 2);
  const zoom = Math.max(0.22, Math.min(1.35, Math.min(availW / bw, availH / bh)));
  return {
    x: (bounds.minX + bounds.maxX) / 2,
    y: (bounds.minY + bounds.maxY) / 2,
    zoom,
  };
}

export function buildActiveSignals(params: {
  mode: FlowMode;
  graph: FlowLayoutGraph;
  focusFileId: number | null;
  impactPayload: ImpactPayload | null;
  cycleGroups: readonly (readonly number[])[];
  livePulses: ReadonlyMap<number, LivePulseEntry>;
  nowMs: number;
}): {
  edgeHighlights: Map<string, ActiveEdgeHighlight>;
  seedParticles: CometParticle[];
  activeNodeIds: Set<number>;
} {
  const edgeHighlights = new Map<string, ActiveEdgeHighlight>();
  const seedParticles: CometParticle[] = [];
  const activeNodeIds = new Set<number>();

  if (params.mode === 'impact') {
    const depthByFile = new Map<number, number>();
    if (params.impactPayload) {
      depthByFile.set(params.impactPayload.target.id, 0);
      activeNodeIds.add(params.impactPayload.target.id);
      for (const n of params.impactPayload.nodes) {
        depthByFile.set(n.node.id, n.depth);
        activeNodeIds.add(n.node.id);
      }
    }
    for (const edge of params.graph.edges) {
      const fromD = depthByFile.get(edge.fromFile);
      const toD = depthByFile.get(edge.toFile);
      if (fromD === undefined || toD === undefined) continue;
      const hopDepth = Math.max(1, Math.max(fromD, toD));
      const color =
        hopDepth <= 1 ? '#F97316' : hopDepth === 2 ? '#FB923C' : '#F87171';
      edgeHighlights.set(edge.id, {
        edgeId: edge.id,
        color,
        opacity: 0.92,
        width: 2.1,
        hopDepth,
      });
      if (seedParticles.length < 120) {
        seedParticles.push({
          edgeId: edge.id,
          t: 0,
          speed: 0.72,
          color,
          length: 0.16,
          delaySec: (hopDepth - 1) * 0.35,
        });
      }
    }
    return { edgeHighlights, seedParticles, activeNodeIds };
  }

  if (params.mode === 'cycle') {
    const sccMap = new Map<number, number>();
    params.cycleGroups.forEach((grp, idx) => {
      if (grp.length < 2) return;
      for (const fid of grp) {
        sccMap.set(fid, idx);
        activeNodeIds.add(fid);
      }
    });
    for (const edge of params.graph.edges) {
      const sA = sccMap.get(edge.fromFile);
      const sB = sccMap.get(edge.toFile);
      if (sA !== undefined && sA === sB) {
        edgeHighlights.set(edge.id, {
          edgeId: edge.id,
          color: '#F87171',
          opacity: 0.95,
          width: 2.2,
        });
        if (seedParticles.length < 120) {
          seedParticles.push({
            edgeId: edge.id,
            t: (seedParticles.length * 0.23) % 1,
            speed: 0.8,
            color: '#F87171',
            length: 0.18,
            delaySec: 0,
          });
        }
      }
    }
    return { edgeHighlights, seedParticles, activeNodeIds };
  }

  if (params.mode === 'live') {
    const activePulseColor = new Map<number, { color: string; opacity: number }>();
    for (const [fid, pulse] of params.livePulses.entries()) {
      const age = params.nowMs - pulse.ts;
      if (age < 0 || age > LIVE_PULSE_TTL_MS) continue;
      const opacity = Math.max(0.25, 1 - age / LIVE_PULSE_TTL_MS);
      const action = pulse.action.toLowerCase();
      const color =
        action === 'create'
          ? '#4ADE80'
          : action === 'edit'
          ? '#FBBF24'
          : action === 'delete'
          ? '#F87171'
          : '#38BDF8';
      activePulseColor.set(fid, { color, opacity });
      activeNodeIds.add(fid);
    }

    for (const edge of params.graph.edges) {
      const hit = activePulseColor.get(edge.fromFile) ?? activePulseColor.get(edge.toFile);
      if (!hit) continue;
      edgeHighlights.set(edge.id, {
        edgeId: edge.id,
        color: hit.color,
        opacity: hit.opacity,
        width: 2.2,
      });
      if (seedParticles.length < 120) {
        seedParticles.push({
          edgeId: edge.id,
          t: (seedParticles.length * 0.19) % 1,
          speed: 0.9,
          color: hit.color,
          length: 0.18,
          delaySec: 0,
        });
      }
    }
    return { edgeHighlights, seedParticles, activeNodeIds };
  }

  // Overview mode: focus incident edges + spine fan highlights capped cleanly
  if (params.focusFileId !== null) activeNodeIds.add(params.focusFileId);
  for (const edge of params.graph.edges) {
    const isOut = edge.fromFile === params.focusFileId;
    const isIn = edge.toFile === params.focusFileId;
    if (isOut || isIn) {
      activeNodeIds.add(edge.fromFile);
      activeNodeIds.add(edge.toFile);
      const color = isOut ? '#FB923C' : '#38BDF8';
      edgeHighlights.set(edge.id, {
        edgeId: edge.id,
        color,
        opacity: 0.9,
        width: 2.0,
      });
      if (seedParticles.length < 60) {
        seedParticles.push({
          edgeId: edge.id,
          t: (seedParticles.length * 0.27) % 1,
          speed: 0.55,
          color,
          length: 0.14,
          delaySec: 0,
        });
      }
    } else if (edge.isFromSpine && seedParticles.length < 36) {
      edgeHighlights.set(edge.id, {
        edgeId: edge.id,
        color: '#2DD4BF',
        opacity: 0.42,
        width: 1.3,
      });
      seedParticles.push({
        edgeId: edge.id,
        t: (seedParticles.length * 0.31) % 1,
        speed: 0.42,
        color: '#2DD4BF',
        length: 0.1,
        delaySec: 0,
      });
    }
  }

  return { edgeHighlights, seedParticles, activeNodeIds };
}

export function advanceCometParticles(
  particles: readonly CometParticle[],
  dtSec: number
): CometParticle[] {
  const dt = Math.min(0.05, Math.max(0, Number.isFinite(dtSec) ? dtSec : 0));
  return particles.map((p) => {
    if (p.delaySec > 0) {
      const remDelay = p.delaySec - dt;
      if (remDelay > 0) {
        return { ...p, delaySec: remDelay };
      }
      const leftover = -remDelay;
      const nextT = (p.t + p.speed * leftover) % 1;
      return { ...p, delaySec: 0, t: nextT < 0 ? nextT + 1 : nextT };
    }
    const nextT = (p.t + p.speed * dt) % 1;
    return { ...p, t: nextT < 0 ? nextT + 1 : nextT };
  });
}

/** Mutates comet particles in place to avoid per-frame allocations at 60 FPS. */
export function advanceCometParticlesInPlace(
  particles: CometParticle[],
  dtSec: number
): CometParticle[] {
  const dt = Math.min(0.05, Math.max(0, Number.isFinite(dtSec) ? dtSec : 0));
  for (let i = 0; i < particles.length; i += 1) {
    const p = particles[i];
    if (p.delaySec > 0) {
      const remDelay = p.delaySec - dt;
      if (remDelay > 0) {
        p.delaySec = remDelay;
        continue;
      }
      const leftover = -remDelay;
      const nextT = (p.t + p.speed * leftover) % 1;
      p.delaySec = 0;
      p.t = nextT < 0 ? nextT + 1 : nextT;
    } else {
      const nextT = (p.t + p.speed * dt) % 1;
      p.t = nextT < 0 ? nextT + 1 : nextT;
    }
  }
  return particles;
}

export function appendFlowLog(
  existing: readonly FlowLogEntry[],
  entry: Omit<FlowLogEntry, 'id'>,
  maxEntries = MAX_FLOW_LOG_ENTRIES
): FlowLogEntry[] {
  logSeqCounter += 1;
  const nextItem: FlowLogEntry = {
    ...entry,
    id: `flog-${entry.ts}-${logSeqCounter}`,
  };
  const next = [...existing, nextItem];
  if (next.length > maxEntries) {
    return next.slice(next.length - maxEntries);
  }
  return next;
}

export function liveEventToLogEntry(
  payload: LiveEventWithId,
  nowMs = Date.now()
): Omit<FlowLogEntry, 'id'> {
  const action = payload.event.action.toLowerCase();
  const baseName = payload.event.relPath.split('/').pop() ?? payload.event.relPath;
  const tag: FlowLogEntry['tag'] =
    action === 'create'
      ? 'CREATE'
      : action === 'edit'
      ? 'EDIT'
      : action === 'delete'
      ? 'DELETE'
      : 'READ';
  const color =
    tag === 'CREATE'
      ? '#4ADE80'
      : tag === 'EDIT'
      ? '#FBBF24'
      : tag === 'DELETE'
      ? '#F87171'
      : '#38BDF8';
  return {
    ts: payload.event.ts || nowMs,
    tag,
    message: baseName,
    fileId: payload.fileId,
    color,
  };
}

export function computeModuleLoads(
  nodes: readonly FileNodeInfo[],
  cycleGroups: readonly (readonly number[])[],
  topN = 9
): ModuleLoadItem[] {
  const cycleSet = new Set<number>();
  for (const grp of cycleGroups) {
    if (grp.length < 2) continue;
    for (const fid of grp) cycleSet.add(fid);
  }

  const map = new Map<
    string,
    { fileCount: number; coupling: number; cycleCount: number; godCount: number }
  >();
  for (const f of nodes) {
    const norm = f.relPath.replace(/\\/g, '/').replace(/^\.\//, '');
    const slash = norm.indexOf('/');
    const folder = slash === -1 ? '(root)' : norm.slice(0, slash);
    const cur = map.get(folder) ?? { fileCount: 0, coupling: 0, cycleCount: 0, godCount: 0 };
    cur.fileCount += 1;
    cur.coupling += f.importCount + f.usedByCount;
    if (cycleSet.has(f.id)) cur.cycleCount += 1;
    if (f.isGodFile) cur.godCount += 1;
    map.set(folder, cur);
  }

  const rows = [...map.entries()].map(([folder, v]) => ({
    folder,
    ...v,
    score: v.cycleCount * 5 + v.coupling,
  }));
  rows.sort((a, b) => b.score - a.score || a.folder.localeCompare(b.folder));
  const sliced = rows.slice(0, Math.max(1, topN));
  const maxScore = Math.max(1, sliced[0]?.score ?? 1);

  return sliced.map((r) => ({
    folder: r.folder,
    fileCount: r.fileCount,
    couplingRatio: Math.min(1, r.score / maxScore),
    cycleCount: r.cycleCount,
    godCount: r.godCount,
    statusColor:
      r.cycleCount > 0 ? '#F87171' : r.godCount > 0 ? '#FBBF24' : '#2DD4BF',
  }));
}

export function computeFlowHudStats(params: {
  totalFiles: number;
  totalEdges: number;
  activeCount: number;
  health: WorkspaceHealthPayload | null;
  cycleGroupsCount: number;
  nodes: readonly FileNodeInfo[];
  focusFileId: number | null;
}): FlowHudStats {
  const focused =
    params.focusFileId !== null
      ? params.nodes.find((n) => n.id === params.focusFileId)
      : undefined;
  const short = focused
    ? `@${focused.relPath.split('/').pop() ?? focused.relPath}`
    : '@none';
  const god = Math.max(
    params.health?.godFiles.length ?? 0,
    params.nodes.filter((n) => n.isGodFile).length
  );

  return {
    files: params.totalFiles,
    edges: params.totalEdges,
    active: params.activeCount,
    cycles: params.cycleGroupsCount,
    god,
    healthScore: params.health ? params.health.score : null,
    focusedFileLabel: short,
  };
}

export function resolveNextViewModeAfterSearch(current: StudioViewMode): StudioViewMode {
  return current === 'flow' ? 'flow' : 'micro';
}

export function selectTopFileInFolder(
  nodes: readonly FileNodeInfo[],
  folder: string
): number | null {
  const prefix = folder.replace(/\\/g, '/').replace(/^\/+|\/+$/g, '').toLowerCase();
  let bestId: number | null = null;
  let bestDeg = -1;
  for (const f of nodes) {
    const norm = f.relPath.replace(/\\/g, '/').toLowerCase();
    const matches =
      prefix === '(root)' ? !norm.includes('/') : norm === prefix || norm.startsWith(`${prefix}/`);
    if (!matches) continue;
    const deg = f.usedByCount + f.importCount;
    if (deg > bestDeg || (deg === bestDeg && (bestId === null || f.id < bestId))) {
      bestDeg = deg;
      bestId = f.id;
    }
  }
  return bestId;
}

export function deriveFlowDockKpis(
  health: WorkspaceHealthPayload | null,
  impactPayload: ImpactPayload | null,
  cycleGroupsCount: number,
  godCount: number
): FlowDockKpis {
  if (!health) {
    return {
      scoreText: '--',
      scoreColor: '#94A3B8',
      blastText: String(impactPayload ? impactPayload.totalAffected : 0),
      cycleText: String(cycleGroupsCount),
      godText: String(godCount),
      deadText: '--',
    };
  }
  const scoreColor =
    health.score >= 85 ? '#4ADE80' : health.score >= 55 ? '#FBBF24' : '#F87171';
  return {
    scoreText: String(health.score),
    scoreColor,
    blastText: String(impactPayload ? impactPayload.totalAffected : 0),
    cycleText: String(health.cycleGroupsCount),
    godText: String(health.godFiles.length),
    deadText: String(health.deadCodeFiles.length),
  };
}

export function shouldFetchFlowImpact(
  viewMode: StudioViewMode,
  flowMode: FlowMode,
  focusId: number | null
): boolean {
  return viewMode === 'flow' && flowMode === 'impact' && focusId !== null;
}

export function shouldFetchFlowPreview(
  viewMode: StudioViewMode,
  flowDockOpen: boolean,
  focusId: number | null,
  currentPreviewFileId: number | null
): boolean {
  return (
    viewMode === 'flow' &&
    flowDockOpen &&
    focusId !== null &&
    currentPreviewFileId !== focusId
  );
}
