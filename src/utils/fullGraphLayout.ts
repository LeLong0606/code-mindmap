import type { ElkEdgeSection, ElkPoint } from './elkLayout.ts';
import type { FileNodeInfo, ImpactEdgePayload } from '../types.ts';

const FAST_LAYOUT_NODE_THRESHOLD = 1000;
const FAST_LAYOUT_EDGE_THRESHOLD = 2500;
const NODE_WIDTH = 276;
const NODE_GAP = 48;
const LAYER_GAP = 150;
const MAX_NODES_PER_COLUMN = 35;

export function shouldUseFastFullGraphLayout(
  files: FileNodeInfo[],
  edges: ImpactEdgePayload[]
): boolean {
  return files.length >= FAST_LAYOUT_NODE_THRESHOLD || edges.length >= FAST_LAYOUT_EDGE_THRESHOLD;
}

export function layoutLargeFullGraph(
  files: FileNodeInfo[],
  edges: ImpactEdgePayload[],
  estimateHeight: (file: FileNodeInfo) => number,
  focusFileId: number | null
): { positions: Map<string, ElkPoint>; edgeSections: Map<string, ElkEdgeSection[]> } {
  const fileIds = new Set(files.map((file) => file.id));
  const adjacency = new Map<number, Array<{ fileId: number; layerDelta: number }>>();

  for (const file of files) adjacency.set(file.id, []);

  for (const edge of edges) {
    if (
      edge.fromFile === edge.toFile ||
      !fileIds.has(edge.fromFile) ||
      !fileIds.has(edge.toFile)
    ) {
      continue;
    }

    adjacency.get(edge.fromFile)?.push({ fileId: edge.toFile, layerDelta: 1 });
    adjacency.get(edge.toFile)?.push({ fileId: edge.fromFile, layerDelta: -1 });
  }

  for (const neighbors of adjacency.values()) {
    neighbors.sort((a, b) => a.fileId - b.fileId || a.layerDelta - b.layerDelta);
  }

  const orderedFiles = [...files].sort(
    (a, b) => (a.relPath < b.relPath ? -1 : a.relPath > b.relPath ? 1 : a.id - b.id)
  );
  const seeds =
    focusFileId !== null && fileIds.has(focusFileId)
      ? [
          orderedFiles.find((file) => file.id === focusFileId)!,
          ...orderedFiles.filter((file) => file.id !== focusFileId),
        ]
      : orderedFiles;

  const layers = new Map<number, number>();
  for (const seed of seeds) {
    if (layers.has(seed.id)) continue;

    layers.set(seed.id, 0);
    const queue = [seed.id];
    for (let cursor = 0; cursor < queue.length; cursor += 1) {
      const currentId = queue[cursor];
      const currentLayer = layers.get(currentId) ?? 0;
      for (const neighbor of adjacency.get(currentId) ?? []) {
        if (layers.has(neighbor.fileId)) continue;
        layers.set(neighbor.fileId, currentLayer + neighbor.layerDelta);
        queue.push(neighbor.fileId);
      }
    }
  }

  const columns = new Map<number, FileNodeInfo[]>();
  for (const file of orderedFiles) {
    const layer = layers.get(file.id) ?? 0;
    const column = columns.get(layer) ?? [];
    column.push(file);
    columns.set(layer, column);
  }

  const positions = new Map<string, ElkPoint>();
  const sortedLayers = [...columns.keys()].sort((a, b) => a - b);
  let nextCol = Number.NEGATIVE_INFINITY;

  for (const layer of sortedLayers) {
    const column = columns.get(layer) ?? [];
    const baseCol = Math.max(layer, nextCol);
    const chunkCount = Math.max(1, Math.ceil(column.length / MAX_NODES_PER_COLUMN));

    for (let chunkIdx = 0; chunkIdx < chunkCount; chunkIdx += 1) {
      const start = chunkIdx * MAX_NODES_PER_COLUMN;
      const chunk = column.slice(start, start + MAX_NODES_PER_COLUMN);
      const x = (baseCol + chunkIdx) * (NODE_WIDTH + LAYER_GAP);
      let y = 0;
      for (const file of chunk) {
        positions.set(String(file.id), { x, y });
        y += Math.max(80, estimateHeight(file)) + NODE_GAP;
      }
    }

    nextCol = baseCol + chunkCount;
  }

  return { positions, edgeSections: new Map() };
}
