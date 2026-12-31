import type { FileNodeInfo, ImpactEdgePayload } from '../types.ts';
import type { ElkWorkerGraph, ElkWorkerRequest, ElkWorkerResponse } from './elkWorker.ts';
import { layoutLargeFullGraph } from './fullGraphLayout.ts';

export type ElkPoint = {
  x: number;
  y: number;
};

export type ElkEdgeSection = {
  startPoint: ElkPoint;
  endPoint: ElkPoint;
  bendPoints?: ElkPoint[];
};

const ELK_WORKER_TIMEOUT_MS = 3000;

type PendingLayout = {
  resolve: (result: {
    positions: Map<string, ElkPoint>;
    edgeSections: Map<string, ElkEdgeSection[]>;
  }) => void;
  timer: ReturnType<typeof setTimeout>;
  fallback: () => {
    positions: Map<string, ElkPoint>;
    edgeSections: Map<string, ElkEdgeSection[]>;
  };
};

let workerInstance: Worker | null = null;
let latestGenerationId = 0;
let activePending: { id: number; entry: PendingLayout } | null = null;

export function terminateElkWorker(): void {
  if (activePending) {
    clearTimeout(activePending.entry.timer);
    activePending.entry.resolve({ positions: new Map(), edgeSections: new Map() });
    activePending = null;
  }
  if (workerInstance) {
    workerInstance.terminate();
    workerInstance = null;
  }
}

function toLayoutResult(
  children: Array<{ id: string; x?: number; y?: number }>,
  edges: Array<{ id: string; sections?: ElkEdgeSection[] }>
): {
  positions: Map<string, ElkPoint>;
  edgeSections: Map<string, ElkEdgeSection[]>;
} {
  const positions = new Map<string, ElkPoint>();
  for (const child of children) {
    positions.set(child.id, { x: child.x ?? 0, y: child.y ?? 0 });
  }

  const edgeSections = new Map<string, ElkEdgeSection[]>();
  for (const edge of edges) {
    if (edge.sections && edge.sections.length > 0) {
      edgeSections.set(edge.id, edge.sections);
    }
  }

  return { positions, edgeSections };
}

function getOrCreateWorker(): Worker {
  if (!workerInstance) {
    workerInstance = new Worker(new URL('./elkWorker.ts', import.meta.url), {
      type: 'module',
    });
    workerInstance.onmessage = (event: MessageEvent<ElkWorkerResponse>) => {
      const msg = event.data;
      if (!activePending || msg.id !== activePending.id) {
        return;
      }
      const pending = activePending;
      activePending = null;
      clearTimeout(pending.entry.timer);

      if (msg.ok) {
        pending.entry.resolve(toLayoutResult(msg.children, msg.edges));
      } else {
        pending.entry.resolve(pending.entry.fallback());
      }
    };
    workerInstance.onerror = () => {
      if (activePending) {
        const pending = activePending;
        activePending = null;
        clearTimeout(pending.entry.timer);
        pending.entry.resolve(pending.entry.fallback());
      }
      workerInstance?.terminate();
      workerInstance = null;
    };
  }
  return workerInstance;
}

function buildElkGraph(
  files: FileNodeInfo[],
  edges: ImpactEdgePayload[],
  estimateHeight: (f: FileNodeInfo) => number
): ElkWorkerGraph {
  const validIds = new Set(files.map((f) => f.id));

  return {
    id: 'root',
    layoutOptions: {
      'elk.algorithm': 'layered',
      'elk.direction': 'RIGHT',
      'elk.edgeRouting': 'SPLINES',
      'elk.layered.crossingMinimization.strategy': 'LAYER_SWEEP',
      'elk.layered.nodePlacement.strategy': 'NETWORK_SIMPLEX',
      'elk.spacing.nodeNode': '48',
      'elk.layered.spacing.nodeNodeBetweenLayers': '150',
      'elk.spacing.edgeNode': '28',
      'elk.spacing.edgeEdge': '16',
      'elk.layered.spacing.edgeNodeBetweenLayers': '28',
      'elk.layered.spacing.edgeEdgeBetweenLayers': '16',
    },
    children: files.map((f) => ({
      id: String(f.id),
      width: 276,
      height: estimateHeight(f),
    })),
    edges: edges
      .filter((e) => e.fromFile !== e.toFile && validIds.has(e.fromFile) && validIds.has(e.toFile))
      .map((e, idx) => ({
        id: `full-dep-${e.fromFile}-${e.toFile}-${idx}`,
        sources: [String(e.fromFile)],
        targets: [String(e.toFile)],
      })),
  };
}

export async function layoutFullGraphWithElk(
  files: FileNodeInfo[],
  edges: ImpactEdgePayload[],
  estimateHeight: (f: FileNodeInfo) => number
): Promise<{
  positions: Map<string, ElkPoint>;
  edgeSections: Map<string, ElkEdgeSection[]>;
}> {
  const graph = buildElkGraph(files, edges, estimateHeight);
  const runSyncFallback = () => layoutLargeFullGraph(files, edges, estimateHeight, null);

  if (typeof Worker === 'undefined') {
    const { default: ELK } = await import('elkjs/lib/elk.bundled.js');
    const elk = new ELK();
    const result = await elk.layout(graph);
    return toLayoutResult(
      result.children ?? [],
      (result.edges ?? []) as Array<{ id: string; sections?: ElkEdgeSection[] }>
    );
  }

  const generationId = ++latestGenerationId;

  // Cancel any superseded run and recycle worker so stale ELK computation stops immediately
  if (activePending) {
    clearTimeout(activePending.entry.timer);
    activePending.entry.resolve({ positions: new Map(), edgeSections: new Map() });
    activePending = null;
    if (workerInstance) {
      workerInstance.terminate();
      workerInstance = null;
    }
  }

  return new Promise((resolve) => {
    let worker: Worker;
    try {
      worker = getOrCreateWorker();
    } catch {
      resolve(runSyncFallback());
      return;
    }

    const timer = setTimeout(() => {
      if (!activePending || activePending.id !== generationId) return;
      activePending = null;
      workerInstance?.terminate();
      workerInstance = null;
      resolve(runSyncFallback());
    }, ELK_WORKER_TIMEOUT_MS);

    activePending = {
      id: generationId,
      entry: {
        resolve,
        timer,
        fallback: runSyncFallback,
      },
    };

    const request: ElkWorkerRequest = { id: generationId, graph };
    worker.postMessage(request);
  });
}
