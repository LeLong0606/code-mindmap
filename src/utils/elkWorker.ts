import ELK from 'elkjs/lib/elk.bundled.js';

export type ElkWorkerPoint = {
  x: number;
  y: number;
};

export type ElkWorkerEdgeSection = {
  startPoint: ElkWorkerPoint;
  endPoint: ElkWorkerPoint;
  bendPoints?: ElkWorkerPoint[];
};

export type ElkWorkerGraph = {
  id: string;
  layoutOptions: Record<string, string>;
  children: Array<{ id: string; width: number; height: number }>;
  edges: Array<{ id: string; sources: string[]; targets: string[] }>;
};

export type ElkWorkerRequest = {
  id: number;
  graph: ElkWorkerGraph;
};

export type ElkWorkerResponse =
  | {
      id: number;
      ok: true;
      children: Array<{ id: string; x?: number; y?: number }>;
      edges: Array<{ id: string; sections?: ElkWorkerEdgeSection[] }>;
    }
  | {
      id: number;
      ok: false;
      error: string;
    };

const elk = new ELK();

self.onmessage = async (event: MessageEvent<ElkWorkerRequest>) => {
  const { id, graph } = event.data;
  try {
    const result = await elk.layout(graph);
    const children = (result.children ?? []).map((child) => ({
      id: child.id,
      x: child.x,
      y: child.y,
    }));
    const edges = ((result.edges ?? []) as Array<{ id: string; sections?: ElkWorkerEdgeSection[] }>).map(
      (edge) => ({
        id: edge.id,
        sections: edge.sections,
      })
    );
    const response: ElkWorkerResponse = { id, ok: true, children, edges };
    self.postMessage(response);
  } catch (err) {
    const response: ElkWorkerResponse = {
      id,
      ok: false,
      error: err instanceof Error ? err.message : String(err),
    };
    self.postMessage(response);
  }
};
