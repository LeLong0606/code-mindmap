export type SymbolInfo = {
  name: string;
  kind: string;
  lineStart: number;
  lineEnd: number;
};

export type FileNodeInfo = {
  id: number;
  relPath: string;
  language: string;
  symbols: SymbolInfo[];
  importCount: number;
  usedByCount: number;
  isGodFile?: boolean;
  syntaxErrorCount?: number;
  hasDesignerMerged?: boolean;
};

export type WorkspaceTreeRow = {
  id: string;
  name: string;
  path: string;
  kind: 'dir' | 'file';
  depth: number;
  fileId: number | null;
  fileCount: number;
  importCount: number;
  usedByCount: number;
  cycleCount: number;
  godCount: number;
  syntaxErrorCount: number;
  hasChildren: boolean;
  isExpanded: boolean;
};

export type ClusterNodePayload = {
  id: string;
  label: string;
  path: string;
  fileCount: number;
  symbolCount: number;
  internalEdges: number;
  externalImports: number;
  externalUsedBy: number;
  cycleCount: number;
  godCount: number;
  entryFileId: number | null;
  x?: number;
  y?: number;
};

export type ClusterEdgePayload = {
  fromCluster: string;
  toCluster: string;
  weight: number;
  hasCycle: boolean;
};

export type ClusterGraphPayload = {
  clusters: ClusterNodePayload[];
  edges: ClusterEdgePayload[];
  totalFiles: number;
  totalEdges: number;
};

export type DsmCellPayload = {
  row: number;
  col: number;
  weight: number;
  isUpperCycle: boolean;
};

export type DsmMatrixPayload = {
  ids: string[];
  labels: string[];
  cells: DsmCellPayload[];
  cycleEdgeCount: number;
};

export type HealthFileEntry = {
  fileId: number;
  relPath: string;
  metric: number;
  detail: string;
};

export type WorkspaceHealthPayload = {
  score: number;
  totalFiles: number;
  totalEdges: number;
  cycleGroupsCount: number;
  cycleFiles: HealthFileEntry[];
  godFiles: HealthFileEntry[];
  hubFiles: HealthFileEntry[];
  deadCodeFiles: HealthFileEntry[];
  syntaxWarningFiles: HealthFileEntry[];
};

export type NeighborEdge = {
  node: FileNodeInfo;
  symbolHint?: string | null;
};

export type NodeNeighborsPayload = {
  node: FileNodeInfo;
  imports: NeighborEdge[];
  usedBy: NeighborEdge[];
};

export type WorkspaceSummary = {
  root: string;
  fileCount: number;
  edgeCount: number;
  durationMs: number;
  fromCache: boolean;
  initialFocusId: number | null;
};

export type WorkspaceReindexRequiredPayload = {
  root: string;
  changedPath: string;
};

export type SearchHit = {
  fileId: number;
  relPath: string;
  symbol?: SymbolInfo | null;
};

export type FileContentPayload = {
  fileId: number;
  relPath: string;
  language: string;
  content: string;
};

export type BridgeStatus = {
  connected: boolean;
  reason?: string | null;
};

export type BridgeStatePayload = {
  metaPath: string;
  status: BridgeStatus;
};

export type LiveFileEvent = {
  relPath: string;
  action: 'read' | 'edit' | 'create' | 'delete' | string;
  agentId?: string | null;
  provider?: string | null;
  ts: number;
};

export type LiveEventWithId = {
  fileId: number | null;
  event: LiveFileEvent;
};

export type TrailStep = {
  seq: number;
  fileId: number;
  relPath: string;
  action: string;
  provider?: string | null;
};

export type IndexProgressPayload = {
  scanned: number;
  total: number;
};

export type RoslynStatusPayload = {
  status: 'none' | 'running' | 'ready' | 'unavailable' | 'error' | string;
  message: string;
  edgeCount: number;
};

export type GraphEnrichedPayload = {
  edgeCount: number;
  fromCache: boolean;
};

export type ImpactEdgePayload = {
  fromFile: number;
  toFile: number;
  symbolHint?: string | null;
};

export type ImpactPayload = {
  target: FileNodeInfo;
  nodes: { node: FileNodeInfo; depth: number }[];
  edges: ImpactEdgePayload[];
  totalAffected: number;
  byFolder: { folder: string; count: number }[];
};

export type ShortestPathPayload = {
  nodes: FileNodeInfo[];
  edges: ImpactEdgePayload[];
};

export type FullGraphPayload = {
  nodes: FileNodeInfo[];
  edges: ImpactEdgePayload[];
  totalSymbols: number;
  cycleGroups: number[][];
};

export type FlowModuleLoadItem = {
  folder: string;
  fileCount: number;
  couplingRatio: number;
  cycleCount: number;
  godCount: number;
  statusColor: string;
};

export type FlowSnapshotPayload = FullGraphPayload & {
  totalFiles: number;
  totalEdges: number;
  truncated: boolean;
  totalCycleGroups?: number;
  moduleLoads?: FlowModuleLoadItem[];
};

export type SymbolRefPayload = {
  fileId: number;
  relPath: string;
  line: number;
  snippet: string;
};
