import ELK from 'elkjs/lib/elk.bundled.js';
import type { FileNodeInfo, ImpactEdgePayload } from '../types.ts';

export type ElkPoint = {
  x: number;
  y: number;
};

export type ElkEdgeSection = {
  startPoint: ElkPoint;
  endPoint: ElkPoint;
  bendPoints?: ElkPoint[];
};

const elk = new ELK();

export async function layoutFullGraphWithElk(
  files: FileNodeInfo[],
  edges: ImpactEdgePayload[],
  estimateHeight: (f: FileNodeInfo) => number
): Promise<{
  positions: Map<string, ElkPoint>;
  edgeSections: Map<string, ElkEdgeSection[]>;
}> {
  const validIds = new Set(files.map((f) => f.id));

  const graph = {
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

  const result = await elk.layout(graph);

  const positions = new Map<string, ElkPoint>();
  for (const child of result.children ?? []) {
    positions.set(child.id, { x: child.x ?? 0, y: child.y ?? 0 });
  }

  const edgeSections = new Map<string, ElkEdgeSection[]>();
  for (const edge of (result.edges ?? []) as Array<{ id: string; sections?: ElkEdgeSection[] }>) {
    if (edge.sections && edge.sections.length > 0) {
      edgeSections.set(edge.id, edge.sections);
    }
  }

  return { positions, edgeSections };
}
