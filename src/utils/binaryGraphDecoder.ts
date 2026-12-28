export type DecodedBinaryNode = {
  id: number;
  x: number;
  y: number;
  w: number;
  h: number;
  flags: number;
};

export type DecodedBinaryEdge = {
  from: number;
  to: number;
  weight: number;
  flags: number;
};

export type DecodedBinaryGraph = {
  nodeCount: number;
  edgeCount: number;
  nodes: DecodedBinaryNode[];
  edges: DecodedBinaryEdge[];
  nodeCoords: Float32Array;
  edgeTuples: Uint32Array;
};

const HEADER_BYTES = 16;
const NODE_STRIDE = 24;
const EDGE_STRIDE = 16;

export function decodeBinaryGraph(buffer: ArrayBuffer): DecodedBinaryGraph {
  if (buffer.byteLength < HEADER_BYTES) {
    throw new Error(`Binary graph too short: ${buffer.byteLength} bytes`);
  }

  const view = new DataView(buffer);
  const magic = String.fromCharCode(
    view.getUint8(0),
    view.getUint8(1),
    view.getUint8(2),
    view.getUint8(3)
  );
  if (magic !== 'CMG1') {
    throw new Error(`Invalid binary graph magic header: ${magic}`);
  }

  const nodeCount = view.getUint32(4, true);
  const edgeCount = view.getUint32(8, true);
  const expectedLength = HEADER_BYTES + nodeCount * NODE_STRIDE + edgeCount * EDGE_STRIDE;
  if (buffer.byteLength !== expectedLength) {
    throw new Error(
      `Binary graph buffer length mismatch: expected ${expectedLength}, got ${buffer.byteLength}`
    );
  }

  const nodeCoords = new Float32Array(nodeCount * 4);
  const nodes: DecodedBinaryNode[] = [];
  let offset = HEADER_BYTES;
  for (let i = 0; i < nodeCount; i += 1) {
    const id = view.getUint32(offset, true);
    const x = view.getFloat32(offset + 4, true);
    const y = view.getFloat32(offset + 8, true);
    const w = view.getFloat32(offset + 12, true);
    const h = view.getFloat32(offset + 16, true);
    const flags = view.getUint32(offset + 20, true);
    nodeCoords[i * 4] = x;
    nodeCoords[i * 4 + 1] = y;
    nodeCoords[i * 4 + 2] = w;
    nodeCoords[i * 4 + 3] = h;
    nodes.push({ id, x, y, w, h, flags });
    offset += NODE_STRIDE;
  }

  const edgeTuples = new Uint32Array(edgeCount * 4);
  const edges: DecodedBinaryEdge[] = [];
  for (let i = 0; i < edgeCount; i += 1) {
    const from = view.getUint32(offset, true);
    const to = view.getUint32(offset + 4, true);
    const weight = view.getUint32(offset + 8, true);
    const flags = view.getUint32(offset + 12, true);
    edgeTuples[i * 4] = from;
    edgeTuples[i * 4 + 1] = to;
    edgeTuples[i * 4 + 2] = weight;
    edgeTuples[i * 4 + 3] = flags;
    edges.push({ from, to, weight, flags });
    offset += EDGE_STRIDE;
  }

  return { nodeCount, edgeCount, nodes, edges, nodeCoords, edgeTuples };
}

export function dsmHitTestCell(
  pointerX: number,
  pointerY: number,
  cellSize: number,
  gridOffset: number,
  dimension: number
): [number, number] | null {
  if (dimension <= 0 || cellSize <= 0) return null;
  const relX = pointerX - gridOffset;
  const relY = pointerY - gridOffset;
  if (relX < 0 || relY < 0) return null;
  const col = Math.floor(relX / cellSize);
  const row = Math.floor(relY / cellSize);
  if (row < 0 || row >= dimension || col < 0 || col >= dimension) {
    return null;
  }
  return [row, col];
}
