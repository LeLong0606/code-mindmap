import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Background,
  Controls,
  MarkerType,
  MiniMap,
  ReactFlow,
  ReactFlowProvider,
  useEdgesState,
  useNodesState,
  useReactFlow,
  type Edge,
  type Node,
} from '@xyflow/react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { relaunch } from '@tauri-apps/plugin-process';
import { check, type Update } from '@tauri-apps/plugin-updater';
import {
  AlertTriangle,
  ChevronLeft,
  ChevronRight,
  Download,
  Eraser,
  FolderOpen,
  GitFork,
  Loader2,
  Maximize2,
  Moon,
  Network,
  PanelRightClose,
  PanelRightOpen,
  Radio,
  RefreshCw,
  Route,
  Search,
  Settings,
  Sun,
  Trash2,
  X,
} from 'lucide-react';
import { CodePreview } from './components/CodePreview.tsx';
import { CommandPalette } from './components/CommandPalette.tsx';
import { MindMapNode, type MindMapNodeData } from './components/MindMapNode.tsx';
import { ElkSplineEdge } from './components/ElkSplineEdge.tsx';
import type {
  BridgeStatePayload,
  BridgeStatus,
  FileContentPayload,
  FileNodeInfo,
  FullGraphPayload,
  GraphEnrichedPayload,
  ImpactPayload,
  IndexProgressPayload,
  LiveEventWithId,
  NodeNeighborsPayload,
  RoslynStatusPayload,
  SearchHit,
  ShortestPathPayload,
  SymbolInfo,
  SymbolRefPayload,
  TrailStep,
  WorkspaceSummary,
} from './types.ts';

const NODE_TYPES = { mindmap: MindMapNode };
const EDGE_TYPES = { spline: ElkSplineEdge };
const COL_SPACING = 440;
const NODE_GAP_Y = 36;

const BG_EDGE_STYLE_IDLE = { stroke: 'var(--border-strong)', strokeWidth: 1.2, opacity: 0.26 };
const BG_EDGE_STYLE_DIM = { stroke: 'var(--border-strong)', strokeWidth: 1.2, opacity: 0.14 };
const BG_EDGE_STYLE_CYCLE_DIM = { stroke: 'var(--border-strong)', strokeWidth: 1.2, opacity: 0.08 };
const BG_MARKER = { type: MarkerType.ArrowClosed, width: 11, height: 11, color: 'var(--border-strong)' };
const OUT_MARKER = { type: MarkerType.ArrowClosed, width: 15, height: 15, color: 'var(--accent)' };
const IN_MARKER = { type: MarkerType.ArrowClosed, width: 15, height: 15, color: '#38BDF8' };
const CYCLE_MARKER = { type: MarkerType.ArrowClosed, width: 15, height: 15, color: '#F87171' };
const OUT_EDGE_STYLE = { stroke: 'var(--accent)', strokeWidth: 2.2, opacity: 1 };
const IN_EDGE_STYLE = { stroke: '#38BDF8', strokeWidth: 2.2, opacity: 1 };
const CYCLE_EDGE_STYLE = { stroke: '#F87171', strokeWidth: 2.2, opacity: 1 };
const FOCUS_LABEL_STYLE = {
  fill: 'var(--text-primary)',
  fontSize: 10.5,
  fontWeight: 600,
  fontFamily: 'monospace',
};
const FOCUS_LABEL_BG_STYLE = { fill: 'var(--bg-elevated)', fillOpacity: 0.95 };
const FOCUS_LABEL_BG_PADDING: [number, number] = [4, 6];

function estimateNodeHeight(file: FileNodeInfo, isFocus: boolean, showAllSymbols = false): number {
  const shownSyms = showAllSymbols ? file.symbols.length : Math.min(file.symbols.length, isFocus ? 6 : 3);
  const footerH = file.usedByCount > 0 || file.importCount > 0 ? 32 : 0;
  if (shownSyms === 0) return 92 + footerH;
  const symRows = Math.ceil(shownSyms / 2);
  const symHeight = showAllSymbols && file.symbols.length > 10 ? Math.min(320, symRows * 30) : symRows * 30;
  return 104 + symHeight + footerH;
}

function nodeHeight(n: Node<MindMapNodeData>): number {
  const est = estimateNodeHeight(n.data.file, n.data.isFocus, n.data.showAllSymbols);
  return Math.max(n.measured?.height ?? 0, est);
}

function rebalanceSingleColumn(
  nodes: Node<MindMapNodeData>[],
  targetCol: number
): Node<MindMapNodeData>[] {
  const list = nodes.filter((n) => Math.round(n.position.x / COL_SPACING) === targetCol);
  if (list.length === 0) return nodes;

  const sorted = [...list].sort((a, b) => a.position.y - b.position.y);
  const heights = sorted.map(nodeHeight);
  const totalH =
    heights.reduce((sum, h) => sum + h, 0) + Math.max(0, sorted.length - 1) * NODE_GAP_Y;
  const nextPos = new Map<string, { x: number; y: number }>();
  let cursorY = -totalH / 2;
  sorted.forEach((n, idx) => {
    nextPos.set(n.id, { x: targetCol * COL_SPACING, y: cursorY });
    cursorY += heights[idx] + NODE_GAP_Y;
  });

  return nodes.map((n) => {
    const p = nextPos.get(n.id);
    return p ? { ...n, position: p } : n;
  });
}

function rebalanceAllColumns(nodes: Node<MindMapNodeData>[]): Node<MindMapNodeData>[] {
  const cols = new Set<number>();
  for (const n of nodes) {
    cols.add(Math.round(n.position.x / COL_SPACING));
  }
  let result = nodes;
  for (const col of cols) {
    result = rebalanceSingleColumn(result, col);
  }
  return result;
}

function shortEdgeLabel(hint?: string | null): string | undefined {
  if (!hint) return undefined;
  const cleaned = hint.trim();
  if (!cleaned) return undefined;
  const last = cleaned.split(/[\/\\]|::|\./).filter(Boolean).pop() ?? cleaned;
  return last.length > 22 ? `${last.slice(0, 20)}…` : last;
}

function MindMapStudio() {
  const { setCenter, fitView } = useReactFlow();
  const [themeMode, setThemeMode] = useState<'dark' | 'light'>('dark');
  const [workspace, setWorkspace] = useState<WorkspaceSummary | null>(null);
  const [recentFolders, setRecentFolders] = useState<string[]>([]);
  const [indexing, setIndexing] = useState(false);
  const [indexProgress, setIndexProgress] = useState<IndexProgressPayload | null>(null);
  const [indexError, setIndexError] = useState<string | null>(null);
  const [roslynStatus, setRoslynStatus] = useState<RoslynStatusPayload | null>(null);

  const [nodes, setNodes, onNodesChange] = useNodesState<Node<MindMapNodeData>>([]);
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>([]);
  const colRowsRef = useRef<Map<number, number>>(new Map());
  const nodeColsRef = useRef<Map<number, number>>(new Map());

  const [focusId, setFocusId] = useState<number | null>(null);
  const [previewFile, setPreviewFile] = useState<FileContentPayload | null>(null);
  const [highlightRange, setHighlightRange] = useState<[number, number] | null>(null);
  const [activeSymbol, setActiveSymbol] = useState<string | null>(null);
  const [symbolRefs, setSymbolRefs] = useState<SymbolRefPayload[]>([]);

  const [searchOpen, setSearchOpen] = useState(false);
  const [pathPickerOpen, setPathPickerOpen] = useState(false);
  const [impactMode, setImpactMode] = useState<{
    targetId: number;
    targetName: string;
    depth: number;
    totalAffected: number;
    shownCount: number;
    byFolder: { folder: string; count: number }[];
  } | null>(null);
  const [pathMode, setPathMode] = useState<{
    fromId: number;
    fromName: string;
    toId: number;
    toName: string;
    hops: number;
    notFound?: boolean;
  } | null>(null);
  const [previewOpen, setPreviewOpen] = useState(false);
  const [fullGraphMode, setFullGraphMode] = useState<{
    fileCount: number;
    edgeCount: number;
    symbolCount: number;
    cycleGroups: number[][];
    cycleFileCount: number;
    orphanCount: number;
    hubCount: number;
  } | null>(null);
  const [hideOrphans, setHideOrphans] = useState(false);
  const [fullGraphLens, setFullGraphLens] = useState<'none' | 'cycles' | 'hubs'>('none');
  const [fullGraphWarningOpen, setFullGraphWarningOpen] = useState(false);
  const [fullGraphLoading, setFullGraphLoading] = useState(false);
  const [pendingUpdate, setPendingUpdate] = useState<Update | null>(null);
  const [updating, setUpdating] = useState(false);
  const [followAgent, setFollowAgent] = useState(true);
  const followRef = useRef(followAgent);
  followRef.current = followAgent;

  const [bridgeStatus, setBridgeStatus] = useState<BridgeStatus>({
    connected: false,
    reason: 'Connecting...',
  });
  const [bridgeMetaPath, setBridgeMetaPath] = useState('');
  const [bridgeOpen, setBridgeOpen] = useState(false);

  const [trail, setTrail] = useState<TrailStep[]>([]);
  const [activeTrailIdx, setActiveTrailIdx] = useState<number | null>(null);
  const nextSeqRef = useRef(1);
  const trailRef = useRef<TrailStep[]>([]);
  trailRef.current = trail;

  const [livePulses, setLivePulses] = useState<
    Record<number, { action: string; provider?: string | null }>
  >({});
  const expandedBranchesRef = useRef<Map<string, Set<number>>>(new Map());
  const focusIdRef = useRef<number | null>(focusId);
  focusIdRef.current = focusId;

  const pulseTimersRef = useRef<Record<number, number>>({});

  // Persist focusId across refresh
  useEffect(() => {
    if (focusId !== null) {
      localStorage.setItem('cm.lastFocusId', String(focusId));
    }
  }, [focusId]);
  // Sync HTML class for Claude Dark / Cream Light theme
  useEffect(() => {
    const root = document.documentElement;
    if (themeMode === 'light') {
      root.classList.add('light');
      root.classList.remove('dark');
    } else {
      root.classList.add('dark');
      root.classList.remove('light');
    }
  }, [themeMode]);

  // Initial load: recent folders, bridge state & auto-restore last workspace on refresh
  useEffect(() => {
    void invoke<string[]>('get_recent_folders').then(setRecentFolders);
    void invoke<BridgeStatePayload>('get_bridge_state').then((st) => {
      setBridgeMetaPath(st.metaPath);
      setBridgeStatus(st.status);
    });
    const timer = window.setTimeout(() => {
      void check()
        .then((upd) => {
          if (upd) setPendingUpdate(upd);
        })
        .catch(() => {
          // Silent fallback when offline or repository is private
        });
    }, 3000);
    return () => window.clearTimeout(timer);
  }, []);

  // Listen to live index progress events
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listen<IndexProgressPayload>('index-progress', (ev) => {
      setIndexProgress(ev.payload);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, []);

  // Listen to background Roslyn status & graph-enriched events
  useEffect(() => {
    let unlistenStatus: (() => void) | undefined;
    let unlistenEnriched: (() => void) | undefined;
    void listen<RoslynStatusPayload>('roslyn-status', (ev) => {
      setRoslynStatus(ev.payload.status === 'none' ? null : ev.payload);
    }).then((fn) => {
      unlistenStatus = fn;
    });
    void listen<GraphEnrichedPayload>('graph-enriched', (ev) => {
      setWorkspace((prev) => (prev ? { ...prev, edgeCount: ev.payload.edgeCount } : prev));
      const curFocus = focusIdRef.current;
      if (curFocus !== null) {
        void invoke<NodeNeighborsPayload>('get_node_neighbors', { fileId: curFocus })
          .then((res) => {
            setNodes((prev) =>
              prev.map((n) =>
                n.id === String(curFocus) ? { ...n, data: { ...n.data, file: res.node } } : n
              )
            );
          })
          .catch(() => {});
      }
    }).then((fn) => {
      unlistenEnriched = fn;
    });
    return () => {
      unlistenStatus?.();
      unlistenEnriched?.();
    };
  }, [setNodes]);

  const loadPreview = useCallback(async (fileId: number, range: [number, number] | null = null) => {
    try {
      const content = await invoke<FileContentPayload>('read_file_content', { fileId });
      setPreviewFile(content);
      setHighlightRange(range);
    } catch {
      // Ignore missing/unreadable files
    }
  }, []);

  useEffect(() => {
    if (previewOpen && focusId !== null && previewFile?.fileId !== focusId) {
      void loadPreview(focusId, null);
    }
  }, [focusId, loadPreview, previewFile?.fileId, previewOpen]);

  const handleSelectSymbol = useCallback(
    (fileId: number, sym: SymbolInfo) => {
      setFocusId(fileId);
      setActiveSymbol(sym.name);
      void loadPreview(fileId, [sym.lineStart, sym.lineEnd]);
      void invoke<SymbolRefPayload[]>('find_symbol_references_cmd', {
        fileId,
        symbolName: sym.name,
      })
        .then(setSymbolRefs)
        .catch(() => setSymbolRefs([]));
    },
    [loadPreview]
  );

  // Allocate a non-overlapping position in `col`
  const allocPosition = useCallback((fileId: number, preferredCol: number) => {
    const existingCol = nodeColsRef.current.get(fileId);
    if (existingCol !== undefined) {
      return null;
    }
    const rowIdx = colRowsRef.current.get(preferredCol) ?? 0;
    colRowsRef.current.set(preferredCol, rowIdx + 1);
    nodeColsRef.current.set(fileId, preferredCol);
    // Alternate above/below center; rebalanceColumns will pack exact heights without overlap
    const signedRow =
      rowIdx === 0 ? 0 : rowIdx % 2 === 1 ? Math.ceil(rowIdx / 2) : -(rowIdx / 2);
    return {
      col: preferredCol,
      pos: { x: preferredCol * COL_SPACING, y: signedRow * 140 },
    };
  }, []);

  const expandImportsRef = useRef<(id: number) => void>(() => {});
  const expandUsedByRef = useRef<(id: number) => void>(() => {});

  const makeFlowNode = useCallback(
    (
      file: FileNodeInfo,
      pos: { x: number; y: number },
      isFocusNode: boolean,
      showAllSymbols = false
    ): Node<MindMapNodeData> => ({
      id: String(file.id),
      type: 'mindmap',
      position: pos,
      data: {
        file,
        isFocus: isFocusNode,
        isPreview: false,
        showAllSymbols,
        onExpandUsedBy: (id) => expandUsedByRef.current(id),
        onExpandImports: (id) => expandImportsRef.current(id),
        onSelectSymbol: handleSelectSymbol,
      },
    }),
    [handleSelectSymbol]
  );

  // Progressive expand / collapse toggle: keeps unrelated nodes & cleanly prunes collapsed branch
  const expandDirection = useCallback(
    async (fileId: number, dir: 'imports' | 'usedBy') => {
      const branchKey = `${fileId}:${dir}`;
      const existingChildren = expandedBranchesRef.current.get(branchKey);

      // Collapse branch if already expanded
      if (existingChildren) {
        expandedBranchesRef.current.delete(branchKey);

        // Preserve any edge still owned by another open branch (e.g., parent's imports branch)
        const retainedEdgeIds = new Set<string>();
        for (const [key, children] of expandedBranchesRef.current.entries()) {
          const [ownerId, ownerDir] = key.split(':');
          for (const cid of children) {
            const f = ownerDir === 'imports' ? ownerId : String(cid);
            const t = ownerDir === 'imports' ? String(cid) : ownerId;
            retainedEdgeIds.add(`dep-${f}-${t}`);
          }
        }

        const removedEdgeIds = new Set<string>();
        for (const childId of existingChildren) {
          const from = dir === 'imports' ? String(fileId) : String(childId);
          const to = dir === 'imports' ? String(childId) : String(fileId);
          const edgeId = `dep-${from}-${to}`;
          if (!retainedEdgeIds.has(edgeId)) {
            removedEdgeIds.add(edgeId);
          }
        }

        setEdges((prev) => {
          const nextEdges = prev.filter((e) => !removedEdgeIds.has(e.id));
          const connectedIds = new Set<string>();
          for (const e of nextEdges) {
            connectedIds.add(e.source);
            connectedIds.add(e.target);
          }

          setNodes((prevNodes) => {
            const curFocus = focusIdRef.current;
            const kept = prevNodes.filter((n) => {
              const nid = Number(n.id);
              if (nid === fileId || nid === curFocus) return true;
              if (existingChildren.has(nid) && !connectedIds.has(n.id)) {
                nodeColsRef.current.delete(nid);
                expandedBranchesRef.current.delete(`${nid}:imports`);
                expandedBranchesRef.current.delete(`${nid}:usedBy`);
                return false;
              }
              return true;
            });
            const baseCol = nodeColsRef.current.get(fileId) ?? 0;
            const targetCol = dir === 'imports' ? baseCol + 1 : baseCol - 1;
            return rebalanceSingleColumn(
              kept.map((n) =>
                n.id === String(fileId)
                  ? {
                      ...n,
                      data: {
                        ...n.data,
                        usedByExpanded: dir === 'usedBy' ? false : n.data.usedByExpanded,
                        importsExpanded: dir === 'imports' ? false : n.data.importsExpanded,
                      },
                    }
                  : n
              ),
              targetCol
            );
          });

          return nextEdges;
        });
        return;
      }

      // Expand branch
      try {
        const res = await invoke<NodeNeighborsPayload>('get_node_neighbors', { fileId });
        const baseCol = nodeColsRef.current.get(fileId) ?? 0;
        const targetCol = dir === 'imports' ? baseCol + 1 : baseCol - 1;
        const list = (dir === 'imports' ? res.imports : res.usedBy).slice(0, 12);
        const childSet = new Set<number>(list.map((i) => i.node.id));
        expandedBranchesRef.current.set(branchKey, childSet);

        setNodes((prev) => {
          const next = [...prev];
          for (const item of list) {
            if (!next.some((n) => n.id === String(item.node.id))) {
              const alloc = allocPosition(item.node.id, targetCol);
              if (alloc) {
                next.push(makeFlowNode(item.node, alloc.pos, false));
              }
            }
          }
          return rebalanceSingleColumn(
            next.map((n) =>
              n.id === String(fileId)
                ? {
                    ...n,
                    data: {
                      ...n.data,
                      usedByExpanded: dir === 'usedBy' ? true : n.data.usedByExpanded,
                      importsExpanded: dir === 'imports' ? true : n.data.importsExpanded,
                    },
                  }
                : n
            ),
            targetCol
          );
        });

        setEdges((prev) => {
          const next = [...prev];
          for (const item of list) {
            const from = dir === 'imports' ? String(fileId) : String(item.node.id);
            const to = dir === 'imports' ? String(item.node.id) : String(fileId);
            const edgeId = `dep-${from}-${to}`;
            if (!next.some((e) => e.id === edgeId)) {
              next.push({
                id: edgeId,
                source: from,
                target: to,
                label: shortEdgeLabel(item.symbolHint),
                markerEnd: { type: MarkerType.ArrowClosed, width: 14, height: 14 },
                style: { stroke: 'var(--border-strong)', strokeWidth: 1.5 },
                labelStyle: { fill: 'var(--text-muted)', fontSize: 10, fontFamily: 'monospace' },
                labelBgStyle: { fill: 'var(--bg-canvas)', fillOpacity: 0.9 },
              });
            }
          }
          return next;
        });
      } catch {
        // Ignore
      }
    },
    [allocPosition, makeFlowNode, setEdges, setNodes]
  );

  expandImportsRef.current = (id) => void expandDirection(id, 'imports');
  expandUsedByRef.current = (id) => void expandDirection(id, 'usedBy');

  // Seed canvas with a focus file + its immediate UsedBy & Imports
  const seedFocusCanvas = useCallback(
    async (fileId: number, range: [number, number] | null = null) => {
      setImpactMode(null);
      setPathMode(null);
      setFullGraphMode(null);
      setHideOrphans(false);
      setFullGraphLens('none');
      colRowsRef.current.clear();
      nodeColsRef.current.clear();
      expandedBranchesRef.current.clear();
      const res = await invoke<NodeNeighborsPayload>('get_node_neighbors', { fileId });

      const initialNodes: Node<MindMapNodeData>[] = [];
      const initialEdges: Edge[] = [];

      const seededUsedBy = res.usedBy.slice(0, 8);
      const seededImports = res.imports.slice(0, 8);
      if (seededUsedBy.length > 0) {
        expandedBranchesRef.current.set(
          `${res.node.id}:usedBy`,
          new Set(seededUsedBy.map((c) => c.node.id))
        );
      }
      if (seededImports.length > 0) {
        expandedBranchesRef.current.set(
          `${res.node.id}:imports`,
          new Set(seededImports.map((i) => i.node.id))
        );
      }

      const centerAlloc = allocPosition(res.node.id, 0);
      if (centerAlloc) {
        const centerNode = makeFlowNode(res.node, centerAlloc.pos, true);
        centerNode.data.usedByExpanded = seededUsedBy.length > 0;
        centerNode.data.importsExpanded = seededImports.length > 0;
        initialNodes.push(centerNode);
      }

      for (const caller of seededUsedBy) {
        const a = allocPosition(caller.node.id, -1);
        if (a) {
          initialNodes.push(makeFlowNode(caller.node, a.pos, false));
        }
        initialEdges.push({
          id: `dep-${caller.node.id}-${res.node.id}`,
          source: String(caller.node.id),
          target: String(res.node.id),
          label: shortEdgeLabel(caller.symbolHint),
          markerEnd: { type: MarkerType.ArrowClosed, width: 14, height: 14 },
          style: { stroke: 'var(--border-strong)', strokeWidth: 1.5 },
          labelStyle: { fill: 'var(--text-muted)', fontSize: 10, fontFamily: 'monospace' },
          labelBgStyle: { fill: 'var(--bg-canvas)', fillOpacity: 0.9 },
        });
      }

      for (const imp of seededImports) {
        const a = allocPosition(imp.node.id, 1);
        if (a) {
          initialNodes.push(makeFlowNode(imp.node, a.pos, false));
        }
        initialEdges.push({
          id: `dep-${res.node.id}-${imp.node.id}`,
          source: String(res.node.id),
          target: String(imp.node.id),
          label: shortEdgeLabel(imp.symbolHint),
          markerEnd: { type: MarkerType.ArrowClosed, width: 14, height: 14 },
          style: { stroke: 'var(--border-strong)', strokeWidth: 1.5 },
          labelStyle: { fill: 'var(--text-muted)', fontSize: 10, fontFamily: 'monospace' },
          labelBgStyle: { fill: 'var(--bg-canvas)', fillOpacity: 0.9 },
        });
      }

      const positioned = rebalanceAllColumns(initialNodes);
      setNodes(positioned);
      setEdges(initialEdges);
      setFocusId(fileId);
      void loadPreview(fileId, range);
      setTimeout(() => void fitView({ padding: 0.22, duration: 380 }), 50);
    },
    [allocPosition, fitView, loadPreview, makeFlowNode, setEdges, setNodes]
  );

  // Blast Radius (Impact Analysis): reverse BFS over used_by
  const runImpactAnalysis = useCallback(
    async (targetId: number, depth = 3) => {
      try {
        const res = await invoke<ImpactPayload>('compute_impact_cmd', {
          fileId: targetId,
          maxDepth: depth,
          maxNodes: 40,
        });
        colRowsRef.current.clear();
        nodeColsRef.current.clear();
        expandedBranchesRef.current.clear();
        setPathMode(null);
        setFullGraphMode(null);
        setHideOrphans(false);
        setFullGraphLens('none');

        const nextNodes: Node<MindMapNodeData>[] = [];
        const targetAlloc = allocPosition(res.target.id, 0);
        if (targetAlloc) {
          nextNodes.push(makeFlowNode(res.target, targetAlloc.pos, true));
        }
        for (const item of res.nodes) {
          const alloc = allocPosition(item.node.id, -item.depth);
          if (alloc) {
            const n = makeFlowNode(item.node, alloc.pos, false);
            n.data.impactDepth = item.depth;
            nextNodes.push(n);
          }
        }

        const nextEdges: Edge[] = res.edges.map((e) => ({
          id: `dep-${e.fromFile}-${e.toFile}`,
          source: String(e.fromFile),
          target: String(e.toFile),
          label: shortEdgeLabel(e.symbolHint),
          markerEnd: { type: MarkerType.ArrowClosed, width: 14, height: 14 },
          style: { stroke: 'var(--border-strong)', strokeWidth: 1.5 },
          labelStyle: { fill: 'var(--text-muted)', fontSize: 10, fontFamily: 'monospace' },
          labelBgStyle: { fill: 'var(--bg-canvas)', fillOpacity: 0.9 },
        }));

        setNodes(rebalanceAllColumns(nextNodes));
        setEdges(nextEdges);
        setFocusId(targetId);
        void loadPreview(targetId, null);
        setImpactMode({
          targetId,
          targetName: res.target.relPath.split('/').pop() ?? res.target.relPath,
          depth,
          totalAffected: res.totalAffected,
          shownCount: res.nodes.length,
          byFolder: res.byFolder,
        });
        setTimeout(() => void fitView({ padding: 0.22, duration: 380 }), 50);
      } catch {
        // Ignore
      }
    },
    [allocPosition, fitView, loadPreview, makeFlowNode, setEdges, setNodes]
  );

  // Shortest Path Finder (A -> B): forward BFS over imports
  const runTracePath = useCallback(
    async (fromId: number, toId: number, toLabel?: string) => {
      try {
        const res = await invoke<ShortestPathPayload | null>('find_shortest_path_cmd', {
          fromId,
          toId,
        });
        const fromName =
          previewFile?.fileId === fromId
            ? previewFile.relPath.split('/').pop() ?? previewFile.relPath
            : `#${fromId}`;
        const toName = toLabel?.split('/').pop() ?? `#${toId}`;

        if (!res || res.nodes.length === 0) {
          setImpactMode(null);
          setFullGraphMode(null);
          setHideOrphans(false);
          setFullGraphLens('none');
          setPathMode({ fromId, fromName, toId, toName, hops: 0, notFound: true });
          return;
        }

        colRowsRef.current.clear();
        nodeColsRef.current.clear();
        expandedBranchesRef.current.clear();
        setImpactMode(null);
        setFullGraphMode(null);
        setHideOrphans(false);
        setFullGraphLens('none');

        const nextNodes: Node<MindMapNodeData>[] = [];
        res.nodes.forEach((file, idx) => {
          const alloc = allocPosition(file.id, idx);
          if (alloc) {
            nextNodes.push(makeFlowNode(file, alloc.pos, idx === 0));
          }
        });

        const nextEdges: Edge[] = res.edges.map((e) => ({
          id: `dep-${e.fromFile}-${e.toFile}`,
          source: String(e.fromFile),
          target: String(e.toFile),
          label: shortEdgeLabel(e.symbolHint),
          animated: true,
          markerEnd: { type: MarkerType.ArrowClosed, width: 15, height: 15, color: 'var(--accent)' },
          style: { stroke: 'var(--accent)', strokeWidth: 2.4 },
          labelStyle: { fill: 'var(--text-primary)', fontSize: 10.5, fontWeight: 600, fontFamily: 'monospace' },
          labelBgStyle: { fill: 'var(--bg-elevated)', fillOpacity: 0.95 },
          labelBgPadding: [4, 6] as [number, number],
          labelBgBorderRadius: 4,
        }));

        setNodes(rebalanceAllColumns(nextNodes));
        setEdges(nextEdges);
        setFocusId(fromId);
        void loadPreview(fromId, null);
        setPathMode({
          fromId,
          fromName: res.nodes[0].relPath.split('/').pop() ?? res.nodes[0].relPath,
          toId,
          toName: res.nodes[res.nodes.length - 1].relPath.split('/').pop() ?? toName,
          hops: Math.max(0, res.nodes.length - 1),
          notFound: false,
        });
        setTimeout(() => void fitView({ padding: 0.25, duration: 380 }), 50);
      } catch {
        // Ignore
      }
    },
    [allocPosition, fitView, loadPreview, makeFlowNode, previewFile, setEdges, setNodes]
  );

  // Full Graph (all files, all Refs, and full Objects inside each file node)
  const loadFullGraph = useCallback(async () => {
    setFullGraphWarningOpen(false);
    setFullGraphLoading(true);
    try {
      // Yield a paint frame so the loading overlay renders before heavy layout/DOM mount
      await new Promise<void>((resolve) => {
        requestAnimationFrame(() => setTimeout(resolve, 20));
      });
      const payload = await invoke<FullGraphPayload>('get_full_graph_cmd');
      colRowsRef.current.clear();
      nodeColsRef.current.clear();
      expandedBranchesRef.current.clear();
      setImpactMode(null);
      setPathMode(null);

      // Topological layered layout + SPLINES obstacle-avoiding routing via ELK.js (lazy-loaded)
      const { layoutFullGraphWithElk } = await import('./utils/elkLayout.ts');
      const { positions, edgeSections } = await layoutFullGraphWithElk(
        payload.nodes,
        payload.edges,
        (f) => estimateNodeHeight(f, f.id === focusId, true)
      );

      const validIds = new Set(payload.nodes.map((f) => f.id));

      const nextNodes: Node<MindMapNodeData>[] = payload.nodes.map((f) => {
        const pos = positions.get(String(f.id)) ?? { x: 0, y: 0 };
        const node = makeFlowNode(f, pos, f.id === focusId, true);
        node.data.isPreview = f.id === previewFile?.fileId;
        return node;
      });

      const nextEdges: Edge[] = payload.edges
        .filter((e) => e.fromFile !== e.toFile && validIds.has(e.fromFile) && validIds.has(e.toFile))
        .map((e, idx) => {
          const edgeId = `full-dep-${e.fromFile}-${e.toFile}-${idx}`;
          return {
            id: edgeId,
            source: String(e.fromFile),
            target: String(e.toFile),
            type: 'spline',
            label: shortEdgeLabel(e.symbolHint),
            animated: false,
            markerEnd: { type: MarkerType.ArrowClosed, width: 14, height: 14 },
            style: { stroke: 'var(--border-strong)', strokeWidth: 1.3 },
            data: { elkSections: edgeSections.get(edgeId) },
            labelStyle: { fill: 'var(--text-muted)', fontSize: 10, fontFamily: 'monospace' },
            labelBgStyle: { fill: 'var(--bg-canvas)', fillOpacity: 0.9 },
          };
        });

      setNodes(nextNodes);
      setEdges(nextEdges);
      const orphanCount = payload.nodes.filter(
        (f) => f.importCount === 0 && f.usedByCount === 0
      ).length;
      const hubCount = payload.nodes.filter((f) => f.usedByCount >= 5).length;
      const cycleFileCount = payload.cycleGroups.reduce((sum, g) => sum + g.length, 0);
      setHideOrphans(false);
      setFullGraphLens('none');
      setFullGraphMode({
        fileCount: payload.nodes.length,
        edgeCount: payload.edges.length,
        symbolCount: payload.totalSymbols,
        cycleGroups: payload.cycleGroups,
        cycleFileCount,
        orphanCount,
        hubCount,
      });
      setTimeout(() => void fitView({ padding: 0.16, duration: 300 }), 60);
    } catch (err) {
      setIndexError(err instanceof Error ? err.message : String(err));
    } finally {
      setFullGraphLoading(false);
    }
  }, [fitView, focusId, makeFlowNode, previewFile?.fileId, setEdges, setNodes]);

  // Open & index workspace
  const openWorkspacePath = useCallback(
    async (folderPath: string, preferredFocusId: number | null = null) => {
      setFullGraphMode(null);
      setHideOrphans(false);
      setFullGraphLens('none');
      setIndexing(true);
      setIndexProgress(null);
      setIndexError(null);
      try {
        const summary = await invoke<WorkspaceSummary>('index_workspace_cmd', { path: folderPath });
        setWorkspace(summary);
        localStorage.setItem('cm.lastWorkspace', folderPath);
        setTrail([]);
        setActiveTrailIdx(null);
        nextSeqRef.current = 1;
        void invoke<string[]>('get_recent_folders').then(setRecentFolders);
        const targetFocus =
          preferredFocusId !== null && preferredFocusId < summary.fileCount
            ? preferredFocusId
            : summary.initialFocusId;
        if (targetFocus !== null) {
          await seedFocusCanvas(targetFocus);
        } else {
          setNodes([]);
          setEdges([]);
          setFocusId(null);
          setPreviewFile(null);
        }
      } catch (err) {
        setIndexError(err instanceof Error ? err.message : String(err));
      } finally {
        setIndexing(false);
        setIndexProgress(null);
      }
    },
    [seedFocusCanvas, setEdges, setNodes]
  );

  // Auto-restore last workspace when user refreshes (F5 / Ctrl+R)
  const restoredOnceRef = useRef(false);
  useEffect(() => {
    if (restoredOnceRef.current) return;
    restoredOnceRef.current = true;
    const savedRoot = localStorage.getItem('cm.lastWorkspace');
    if (savedRoot) {
      const savedFidRaw = localStorage.getItem('cm.lastFocusId');
      const savedFid = savedFidRaw ? Number(savedFidRaw) : null;
      void openWorkspacePath(savedRoot, Number.isFinite(savedFid) ? savedFid : null);
    }
  }, [openWorkspacePath]);

  const handlePickFolder = useCallback(async () => {
    const picked = await invoke<string | null>('pick_folder');
    if (picked) {
      await openWorkspacePath(picked);
    }
  }, [openWorkspacePath]);

  // Progressive Flow live SSE listener
  useEffect(() => {
    const unlistenStatus = listen<BridgeStatus>('ale-bridge-status', (e) => {
      setBridgeStatus(e.payload);
    });

    const unlistenEvent = listen<LiveEventWithId>('ale-live-event', async (e) => {
      const { fileId, event } = e.payload;
      if (fileId === null) return;

      // Pulse highlight for 2.8s
      setLivePulses((prev) => ({
        ...prev,
        [fileId]: { action: event.action, provider: event.provider },
      }));
      if (pulseTimersRef.current[fileId]) {
        window.clearTimeout(pulseTimersRef.current[fileId]);
      }
      pulseTimersRef.current[fileId] = window.setTimeout(() => {
        setLivePulses((prev) => {
          const copy = { ...prev };
          delete copy[fileId];
          return copy;
        });
      }, 2800);

      // Record ordered trail step
      const prevSteps = trailRef.current;
      const lastStep = prevSteps[prevSteps.length - 1];
      let seq = lastStep?.seq ?? 0;
      const isDuplicate = lastStep && lastStep.fileId === fileId && lastStep.action === event.action;

      if (!isDuplicate) {
        seq = nextSeqRef.current++;
        const step: TrailStep = {
          seq,
          fileId,
          relPath: event.relPath,
          action: event.action,
          provider: event.provider,
        };
        setTrail((prev) => {
          const next = [...prev, step];
          if (next.length > 50) next.shift();
          setActiveTrailIdx(next.length - 1);
          return next;
        });
      }

      // Accumulate node onto Progressive Flow Canvas (never wipe existing nodes!)
      let targetPos: { x: number; y: number } | null = null;
      const alreadyOnCanvas = nodeColsRef.current.has(fileId);
      if (!alreadyOnCanvas) {
        try {
          const res = await invoke<NodeNeighborsPayload>('get_node_neighbors', { fileId });
          const prevCol = lastStep ? (nodeColsRef.current.get(lastStep.fileId) ?? 0) : -1;
          const alloc = allocPosition(fileId, prevCol + 1);
          if (alloc) {
            targetPos = alloc.pos;
            setNodes((prev) =>
              prev.some((n) => n.id === String(fileId))
                ? prev
                : rebalanceSingleColumn(
                    [...prev, makeFlowNode(res.node, alloc.pos, true)],
                    alloc.col
                  )
            );
          }
        } catch {
          // Ignore
        }
      }

      // Add animated AI trail edge from previous step -> current step
      if (lastStep && lastStep.fileId !== fileId && !isDuplicate) {
        const edgeId = `trail-${lastStep.fileId}-${fileId}-${seq}`;
        setEdges((prev) => [
          ...prev,
          {
            id: edgeId,
            source: String(lastStep.fileId),
            target: String(fileId),
            animated: true,
            label: `#${seq} ${event.action.toUpperCase()}`,
            markerEnd: { type: MarkerType.ArrowClosed, color: '#D97757', width: 15, height: 15 },
            style: { stroke: '#D97757', strokeWidth: 2.2, strokeDasharray: '6 4' },
            labelStyle: { fill: '#D97757', fontSize: 10.5, fontWeight: 700 },
            labelBgStyle: { fill: 'var(--bg-canvas)', fillOpacity: 0.95 },
          },
        ]);
      }

      if (followRef.current) {
        setFocusId(fileId);
        void loadPreview(fileId, null);
        if (targetPos) {
          setTimeout(() => {
            void setCenter(targetPos!.x + 138, targetPos!.y + 45, { zoom: 0.92, duration: 350 });
          }, 40);
        }
      }
    });

    return () => {
      void unlistenStatus.then((f) => f());
      void unlistenEvent.then((f) => f());
    };
  }, [allocPosition, loadPreview, makeFlowNode, setCenter, setEdges, setNodes]);

  // Sync live pulses, trail badges, focus & preview state ONLY for nodes that actually changed
  const trailSeqByFile = useMemo(() => {
    const map = new Map<number, number>();
    for (const s of trail) map.set(s.fileId, s.seq);
    return map;
  }, [trail]);

  const connectedNodeIds = useMemo(() => {
    const set = new Set<string>();
    if (focusId === null) return set;
    const fStr = String(focusId);
    for (const e of edges) {
      if (e.source === fStr) set.add(e.target);
      if (e.target === fStr) set.add(e.source);
    }
    return set;
  }, [edges, focusId]);

  const cycleSccMap = useMemo(() => {
    const map = new Map<number, number>();
    (fullGraphMode?.cycleGroups ?? []).forEach((grp, idx) => {
      for (const id of grp) map.set(id, idx);
    });
    return map;
  }, [fullGraphMode?.cycleGroups]);

  const styledEdgeCacheRef = useRef<Map<string, { sourceEdge: Edge; modeKey: string; styled: Edge }>>(
    new Map()
  );

  const styledEdges = useMemo(() => {
    const isCycleLens = Boolean(fullGraphMode && fullGraphLens === 'cycles');
    const isPathMode = Boolean(pathMode && !pathMode.notFound);
    const fStr = focusId !== null ? String(focusId) : null;
    const prevCache = styledEdgeCacheRef.current;
    const nextCache = new Map<string, { sourceEdge: Edge; modeKey: string; styled: Edge }>();

    const result = edges.map((e) => {
      let modeKey: string;
      if (isPathMode) {
        modeKey = 'path';
      } else {
        const srcScc = isCycleLens ? cycleSccMap.get(Number(e.source)) : undefined;
        const inCycle =
          isCycleLens && srcScc !== undefined && srcScc === cycleSccMap.get(Number(e.target));
        const isOut = fStr !== null && e.source === fStr;
        const isIn = fStr !== null && e.target === fStr;

        if (inCycle) modeKey = 'cycle';
        else if (isOut) modeKey = 'out';
        else if (isIn) modeKey = 'in';
        else if (isCycleLens) modeKey = 'bg-cycle';
        else if (fStr === null) modeKey = 'bg-idle';
        else modeKey = 'bg-dim';
      }

      const cached = prevCache.get(e.id);
      if (cached && cached.sourceEdge === e && cached.modeKey === modeKey) {
        nextCache.set(e.id, cached);
        return cached.styled;
      }

      const baseData = e.data as Record<string, unknown> | undefined;
      let styled: Edge;
      if (modeKey === 'path') {
        styled = {
          ...e,
          type: 'spline',
          animated: true,
          data: { ...baseData, isHighlighted: true, accentColor: 'var(--accent)', showLabel: true },
        };
      } else if (modeKey === 'cycle' || modeKey === 'out' || modeKey === 'in') {
        const stroke =
          modeKey === 'cycle' ? '#F87171' : modeKey === 'out' ? 'var(--accent)' : '#38BDF8';
        styled = {
          ...e,
          type: 'spline',
          animated: true,
          zIndex: 10,
          markerEnd:
            modeKey === 'cycle' ? CYCLE_MARKER : modeKey === 'out' ? OUT_MARKER : IN_MARKER,
          style:
            modeKey === 'cycle'
              ? CYCLE_EDGE_STYLE
              : modeKey === 'out'
                ? OUT_EDGE_STYLE
                : IN_EDGE_STYLE,
          data: { ...baseData, isHighlighted: true, accentColor: stroke, showLabel: true },
          labelStyle: FOCUS_LABEL_STYLE,
          labelBgStyle: FOCUS_LABEL_BG_STYLE,
          labelBgPadding: FOCUS_LABEL_BG_PADDING,
          labelBgBorderRadius: 4,
        };
      } else {
        styled = {
          ...e,
          type: 'spline',
          animated: false,
          zIndex: 0,
          markerEnd: BG_MARKER,
          style:
            modeKey === 'bg-cycle'
              ? BG_EDGE_STYLE_CYCLE_DIM
              : modeKey === 'bg-idle'
                ? BG_EDGE_STYLE_IDLE
                : BG_EDGE_STYLE_DIM,
          data: { ...baseData, isHighlighted: false, showLabel: false },
        };
      }

      nextCache.set(e.id, { sourceEdge: e, modeKey, styled });
      return styled;
    });

    styledEdgeCacheRef.current = nextCache;
    return result;
  }, [cycleSccMap, edges, focusId, fullGraphLens, fullGraphMode, pathMode]);

  useEffect(() => {
    setNodes((prev) => {
      let anyChanged = false;
      let focusChanged = false;
      const lensActive = Boolean(fullGraphMode && fullGraphLens !== 'none');
      const next = prev.map((n) => {
        const fid = Number(n.id);
        const pulse = livePulses[fid];
        const nextFocus = focusId === fid;
        const nextPreview = previewFile?.fileId === fid;
        const nextConnected = focusId !== null && !nextFocus && connectedNodeIds.has(n.id);
        const nextCycle = Boolean(fullGraphMode && fullGraphLens === 'cycles' && cycleSccMap.has(fid));
        const nextHub = Boolean(fullGraphMode && fullGraphLens === 'hubs' && n.data.file.usedByCount >= 5);
        const nextHidden = Boolean(
          fullGraphMode &&
            hideOrphans &&
            n.data.file.importCount === 0 &&
            n.data.file.usedByCount === 0
        );
        const lensMatch = nextCycle || nextHub;
        const nextDimmed = lensActive
          ? !lensMatch && !nextFocus
          : focusId !== null && !nextFocus && !nextConnected;
        const nextSeq = trailSeqByFile.get(fid);
        const nextAction = pulse?.action;
        const nextProvider = pulse?.provider;
        const d = n.data;
        if (
          Boolean(n.hidden) === nextHidden &&
          d.isFocus === nextFocus &&
          d.isPreview === nextPreview &&
          d.isConnected === nextConnected &&
          d.isCycle === nextCycle &&
          d.isHub === nextHub &&
          d.isDimmed === nextDimmed &&
          d.trailSeq === nextSeq &&
          d.liveAction === nextAction &&
          d.liveProvider === nextProvider
        ) {
          return n;
        }
        if (d.isFocus !== nextFocus) {
          focusChanged = true;
        }
        anyChanged = true;
        return {
          ...n,
          hidden: nextHidden,
          data: {
            ...d,
            isFocus: nextFocus,
            isPreview: nextPreview,
            isConnected: nextConnected,
            isCycle: nextCycle,
            isHub: nextHub,
            isDimmed: nextDimmed,
            trailSeq: nextSeq,
            liveAction: nextAction,
            liveProvider: nextProvider,
          },
        };
      });
      if (!anyChanged) return prev;
      return focusChanged && !fullGraphMode ? rebalanceAllColumns(next) : next;
    });
  }, [
    connectedNodeIds,
    cycleSccMap,
    focusId,
    fullGraphLens,
    fullGraphMode,
    hideOrphans,
    livePulses,
    previewFile?.fileId,
    setNodes,
    trailSeqByFile,
  ]);

  // Global keyboard shortcuts: Ctrl+K, Ctrl+\, Alt+Left, Alt+Right
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setSearchOpen((v) => !v);
      } else if ((e.ctrlKey || e.metaKey) && e.key === '\\') {
        e.preventDefault();
        setPreviewOpen((v) => !v);
      } else if (e.altKey && e.key === 'ArrowLeft' && trail.length > 0) {
        e.preventDefault();
        const nextIdx = Math.max(0, (activeTrailIdx ?? trail.length - 1) - 1);
        setActiveTrailIdx(nextIdx);
        setFollowAgent(false);
        const fid = trail[nextIdx].fileId;
        setFocusId(fid);
        void loadPreview(fid, null);
      } else if (e.altKey && e.key === 'ArrowRight' && trail.length > 0) {
        e.preventDefault();
        const nextIdx = Math.min(trail.length - 1, (activeTrailIdx ?? 0) + 1);
        setActiveTrailIdx(nextIdx);
        setFollowAgent(false);
        const fid = trail[nextIdx].fileId;
        setFocusId(fid);
        void loadPreview(fid, null);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [activeTrailIdx, loadPreview, trail]);

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden" style={{ background: 'var(--bg-canvas)' }}>
      {/* Claude Top Studio Bar */}
      <header
        className="flex h-12 shrink-0 items-center justify-between gap-3 border-b px-4"
        style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-subtle)' }}
      >
        <div className="flex items-center gap-2.5">
          <img src="/icon.png" alt="Code MindMap" className="h-6 w-6 rounded-md shadow-xs" />
          <span className="text-sm font-bold tracking-tight" style={{ color: 'var(--accent)' }}>
            Code MindMap
          </span>
          <button
            type="button"
            disabled={indexing}
            onClick={() => void handlePickFolder()}
            className="inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 text-xs font-medium transition hover:border-[var(--accent)]"
            style={{
              background: 'var(--bg-elevated)',
              borderColor: 'var(--border-subtle)',
              color: 'var(--text-primary)',
            }}
          >
            <FolderOpen className="h-3.5 w-3.5" />
            {indexing ? 'Indexing…' : 'Open Folder'}
          </button>

          {workspace && (
            <>
              <button
                type="button"
                disabled={indexing}
                title="Re-index current workspace"
                onClick={() => void openWorkspacePath(workspace.root, focusId)}
                className="rounded-lg border p-1.5 transition hover:border-[var(--accent)]"
                style={{
                  background: 'var(--bg-elevated)',
                  borderColor: 'var(--border-subtle)',
                  color: 'var(--text-secondary)',
                }}
              >
                <RefreshCw className={`h-3.5 w-3.5 ${indexing ? 'animate-spin' : ''}`} />
              </button>
              <span className="text-[11px]" style={{ color: 'var(--text-muted)' }}>
                {workspace.fileCount} files · {workspace.edgeCount} edges · {workspace.durationMs}ms
              </span>
              {roslynStatus && (
                <span
                  className="inline-flex items-center gap-1.5 rounded-full border px-2 py-0.5 text-[10px] font-medium"
                  style={{
                    background:
                      roslynStatus.status === 'ready'
                        ? 'rgba(34, 197, 94, 0.12)'
                        : roslynStatus.status === 'running'
                        ? 'var(--accent-soft)'
                        : 'var(--bg-elevated)',
                    borderColor:
                      roslynStatus.status === 'ready'
                        ? 'rgba(34, 197, 94, 0.4)'
                        : roslynStatus.status === 'running'
                        ? 'var(--accent)'
                        : 'var(--border-subtle)',
                    color:
                      roslynStatus.status === 'ready'
                        ? '#4ade80'
                        : roslynStatus.status === 'running'
                        ? 'var(--accent)'
                        : 'var(--text-muted)',
                  }}
                  title={roslynStatus.message}
                >
                  <span
                    className={`h-1.5 w-1.5 rounded-full ${
                      roslynStatus.status === 'running' ? 'animate-pulse bg-current' : 'bg-current'
                    }`}
                  />
                  {roslynStatus.status === 'running'
                    ? 'Roslyn analyzing…'
                    : roslynStatus.status === 'ready'
                    ? 'Roslyn ready'
                    : 'Tree-sitter fallback'}
                </span>
              )}
            </>
          )}
        </div>

        {/* Centered Command Palette Trigger */}
        <button
          type="button"
          onClick={() => setSearchOpen(true)}
          className="flex w-72 items-center justify-between rounded-lg border px-3 py-1 text-xs transition hover:border-[var(--accent)]"
          style={{
            background: 'var(--bg-canvas)',
            borderColor: 'var(--border-subtle)',
            color: 'var(--text-muted)',
          }}
        >
          <span className="flex items-center gap-2">
            <Search className="h-3.5 w-3.5" />
            Search files & symbols…
          </span>
          <kbd
            className="rounded border px-1.5 py-0.5 text-[10px]"
            style={{ borderColor: 'var(--border-subtle)' }}
          >
            Ctrl+K
          </kbd>
        </button>

        {/* Right Controls */}
        <div className="flex items-center gap-2">
          {workspace && (
            <button
              type="button"
              onClick={() => {
                if (fullGraphMode) {
                  const fallbackId = focusId ?? workspace.initialFocusId;
                  if (fallbackId !== null) {
                    void seedFocusCanvas(fallbackId);
                  } else {
                    setFullGraphMode(null);
                  }
                } else {
                  setFullGraphWarningOpen(true);
                }
              }}
              className="inline-flex items-center gap-1 rounded-lg border px-2 py-1 text-xs font-medium transition hover:border-[var(--accent)]"
              style={{
                background: fullGraphMode ? 'var(--accent-soft)' : 'var(--bg-elevated)',
                borderColor: fullGraphMode ? 'var(--accent)' : 'var(--border-subtle)',
                color: fullGraphMode ? 'var(--accent)' : 'var(--text-secondary)',
              }}
              title="Full Graph: show all files, Refs & Objects"
            >
              <Network className="h-3.5 w-3.5" />
              Full Graph
            </button>
          )}
          {workspace && focusId !== null && (
            <>
              <button
                type="button"
                onClick={() => void runImpactAnalysis(focusId, impactMode?.depth ?? 3)}
                className="inline-flex items-center gap-1 rounded-lg border px-2 py-1 text-xs font-medium transition hover:border-[var(--accent)]"
                style={{
                  background: impactMode ? 'var(--accent-soft)' : 'var(--bg-elevated)',
                  borderColor: impactMode ? 'var(--accent)' : 'var(--border-subtle)',
                  color: impactMode ? 'var(--accent)' : 'var(--text-secondary)',
                }}
                title="Blast Radius: see all callers affected by editing this file"
              >
                <GitFork className="h-3.5 w-3.5" />
                Impact
              </button>
              <button
                type="button"
                onClick={() => setPathPickerOpen(true)}
                className="inline-flex items-center gap-1 rounded-lg border px-2 py-1 text-xs font-medium transition hover:border-[var(--accent)]"
                style={{
                  background: pathMode ? 'var(--accent-soft)' : 'var(--bg-elevated)',
                  borderColor: pathMode ? 'var(--accent)' : 'var(--border-subtle)',
                  color: pathMode ? 'var(--accent)' : 'var(--text-secondary)',
                }}
                title="Trace shortest dependency path from focused file to another file"
              >
                <Route className="h-3.5 w-3.5" />
                Trace Path
              </button>
            </>
          )}
          {pendingUpdate && (
            <button
              type="button"
              disabled={updating}
              onClick={async () => {
                setUpdating(true);
                try {
                  await pendingUpdate.downloadAndInstall();
                  await relaunch();
                } catch {
                  setUpdating(false);
                }
              }}
              className="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs font-semibold transition hover:opacity-90 disabled:opacity-60"
              style={{
                background: 'var(--accent-soft)',
                borderColor: 'var(--accent)',
                color: 'var(--accent)',
              }}
              title={`Download and install v${pendingUpdate.version}`}
            >
              {updating ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Download className="h-3 w-3" />
              )}
              {updating ? 'Updating…' : `Update v${pendingUpdate.version}`}
            </button>
          )}
          <button
            type="button"
            onClick={() => setFollowAgent((v) => !v)}
            className="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs font-medium transition"
            style={{
              background: followAgent ? 'var(--accent-soft)' : 'var(--bg-elevated)',
              borderColor: followAgent ? 'var(--accent)' : 'var(--border-subtle)',
              color: followAgent ? 'var(--accent)' : 'var(--text-muted)',
            }}
          >
            <Radio className="h-3 w-3" />
            {followAgent ? 'Follow: ON' : 'Follow: PAUSED'}
          </button>

          {nodes.length > 0 && (
            <>
              <button
                type="button"
                title="Fit canvas"
                onClick={() => void fitView({ padding: 0.22, duration: 350 })}
                className="rounded-lg border p-1.5 transition hover:border-[var(--accent)]"
                style={{
                  background: 'var(--bg-elevated)',
                  borderColor: 'var(--border-subtle)',
                  color: 'var(--text-secondary)',
                }}
              >
                <Maximize2 className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                title="Reset canvas to current focus"
                onClick={() => {
                  if (focusId !== null) void seedFocusCanvas(focusId);
                }}
                className="rounded-lg border p-1.5 transition hover:border-[var(--accent)]"
                style={{
                  background: 'var(--bg-elevated)',
                  borderColor: 'var(--border-subtle)',
                  color: 'var(--text-secondary)',
                }}
              >
                <Eraser className="h-3.5 w-3.5" />
              </button>
            </>
          )}

          <div
            className="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium"
            style={{
              background: 'var(--bg-elevated)',
              borderColor: bridgeStatus.connected ? 'rgba(74, 222, 128, 0.4)' : 'rgba(248, 113, 113, 0.4)',
              color: bridgeStatus.connected ? '#4ADE80' : '#F87171',
            }}
            title={bridgeStatus.reason ?? 'Connected to agent-live-explorer SSE'}
          >
            <span
              className="h-2 w-2 rounded-full"
              style={{ background: bridgeStatus.connected ? '#4ADE80' : '#F87171' }}
            />
            {bridgeStatus.connected ? 'ALE: Connected' : 'ALE: Offline'}
          </div>

          <button
            type="button"
            onClick={() => setPreviewOpen((v) => !v)}
            className="rounded-lg border p-1.5 transition hover:border-[var(--accent)]"
            style={{
              background: previewOpen ? 'var(--accent-soft)' : 'var(--bg-elevated)',
              borderColor: previewOpen ? 'var(--accent)' : 'var(--border-subtle)',
              color: previewOpen ? 'var(--accent)' : 'var(--text-secondary)',
            }}
            title="Toggle Code Preview (Ctrl+\)"
          >
            {previewOpen ? (
              <PanelRightClose className="h-3.5 w-3.5" />
            ) : (
              <PanelRightOpen className="h-3.5 w-3.5" />
            )}
          </button>

          <button
            type="button"
            onClick={() => setThemeMode((m) => (m === 'dark' ? 'light' : 'dark'))}
            className="rounded-lg border p-1.5 transition hover:border-[var(--accent)]"
            style={{
              background: 'var(--bg-elevated)',
              borderColor: 'var(--border-subtle)',
              color: 'var(--text-secondary)',
            }}
            title="Toggle Claude Dark / Cream Light"
          >
            {themeMode === 'dark' ? <Sun className="h-3.5 w-3.5" /> : <Moon className="h-3.5 w-3.5" />}
          </button>

          <button
            type="button"
            onClick={() => setBridgeOpen((v) => !v)}
            className="rounded-lg border p-1.5 transition hover:border-[var(--accent)]"
            style={{
              background: 'var(--bg-elevated)',
              borderColor: 'var(--border-subtle)',
              color: 'var(--text-secondary)',
            }}
            title="ALE Bridge Settings"
          >
            <Settings className="h-3.5 w-3.5" />
          </button>
        </div>
      </header>

      {/* Main Split Workspace */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* Progressive Flow Canvas */}
        <div className="relative flex-1 overflow-hidden">
          {!workspace && !indexing ? (
            <div className="flex h-full items-center justify-center p-6">
              <div
                className="w-full max-w-md rounded-2xl border p-7 shadow-xl"
                style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-subtle)' }}
              >
                <div className="text-center">
                  <img
                    src="/icon.png"
                    alt="Code MindMap"
                    className="mx-auto mb-3 h-14 w-14 rounded-2xl shadow-lg"
                  />
                  <h1 className="text-xl font-bold" style={{ color: 'var(--accent)' }}>
                    Code MindMap
                  </h1>
                  <p className="mt-1.5 text-xs" style={{ color: 'var(--text-secondary)' }}>
                    Progressive dependency explorer & live AI agent flow
                  </p>
                  {indexError && (
                    <p className="mt-2 text-xs text-red-400">{indexError}</p>
                  )}
                  <button
                    type="button"
                    onClick={() => void handlePickFolder()}
                    className="mt-5 inline-flex items-center gap-2 rounded-xl px-5 py-2.5 text-xs font-semibold text-white shadow transition hover:opacity-90"
                    style={{ background: 'var(--accent)' }}
                  >
                    <FolderOpen className="h-4 w-4" />
                    Open Repository Folder
                  </button>
                </div>

                {recentFolders.length > 0 && (
                  <div className="mt-6 border-t pt-4" style={{ borderColor: 'var(--border-subtle)' }}>
                    <div className="mb-2 text-[11px] font-semibold uppercase tracking-wider" style={{ color: 'var(--text-muted)' }}>
                      Recent Workspaces
                    </div>
                    <div className="flex flex-col gap-1">
                      {recentFolders.map((p) => (
                        <button
                          key={p}
                          type="button"
                          onClick={() => void openWorkspacePath(p)}
                          className="font-mono-code truncate rounded-lg px-2.5 py-1.5 text-left text-xs transition hover:bg-[var(--bg-pill-hover)]"
                          style={{ color: 'var(--text-secondary)' }}
                          title={p}
                        >
                          {p}
                        </button>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            </div>
          ) : indexing && !workspace ? (
            <div className="flex h-full items-center justify-center p-6">
              <div
                className="w-full max-w-md rounded-2xl border p-6 shadow-xl"
                style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-subtle)' }}
              >
                <div className="flex items-center justify-between text-xs font-semibold" style={{ color: 'var(--text-primary)' }}>
                  <span>Scanning & indexing repository…</span>
                  <span className="font-mono-code" style={{ color: 'var(--text-muted)' }}>
                    {indexProgress
                      ? `${indexProgress.scanned.toLocaleString()} / ${indexProgress.total.toLocaleString()}`
                      : 'Discovering files…'}
                  </span>
                </div>
                <div
                  className="mt-3 h-2 w-full overflow-hidden rounded-full"
                  style={{ background: 'var(--bg-canvas)' }}
                >
                  <div
                    className="h-full rounded-full transition-all duration-150"
                    style={{
                      background: 'var(--accent)',
                      width:
                        indexProgress && indexProgress.total > 0
                          ? `${Math.min(100, Math.round((indexProgress.scanned / indexProgress.total) * 100))}%`
                          : '15%',
                    }}
                  />
                </div>
              </div>
            </div>
          ) : (
            <>
              {fullGraphMode && (
                <div
                  className="absolute left-1/2 top-3 z-20 flex max-w-[92%] -translate-x-1/2 flex-wrap items-center gap-2.5 rounded-xl border px-3.5 py-2 text-xs shadow-lg backdrop-blur-sm"
                  style={{
                    background: 'var(--bg-surface)',
                    borderColor: 'var(--accent)',
                    color: 'var(--text-primary)',
                  }}
                >
                  <span className="flex items-center gap-1.5 font-semibold" style={{ color: 'var(--accent)' }}>
                    <Network className="h-3.5 w-3.5" />
                    Full Graph (Refs &amp; Objects)
                  </span>
                  <span style={{ color: 'var(--text-secondary)' }}>
                    {fullGraphMode.fileCount.toLocaleString()} files · {fullGraphMode.edgeCount.toLocaleString()} refs ·{' '}
                    {fullGraphMode.symbolCount.toLocaleString()} objects
                  </span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => setHideOrphans((v) => !v)}
                      className="rounded-md border px-2 py-0.5 text-[11px] font-medium transition hover:border-[var(--accent)]"
                      style={{
                        background: hideOrphans ? 'var(--accent-soft)' : 'var(--bg-elevated)',
                        borderColor: hideOrphans ? 'var(--accent)' : 'var(--border-subtle)',
                        color: hideOrphans ? 'var(--accent)' : 'var(--text-secondary)',
                      }}
                      title="Hide isolated files with 0 callers and 0 imports"
                    >
                      Hide Orphans ({fullGraphMode.orphanCount})
                    </button>
                    <button
                      type="button"
                      disabled={fullGraphMode.cycleFileCount === 0}
                      onClick={() =>
                        setFullGraphLens((prev) => (prev === 'cycles' ? 'none' : 'cycles'))
                      }
                      className="rounded-md border px-2 py-0.5 text-[11px] font-medium transition hover:border-[#F87171] disabled:cursor-not-allowed disabled:opacity-45"
                      style={{
                        background:
                          fullGraphLens === 'cycles'
                            ? 'rgba(248, 113, 113, 0.16)'
                            : 'var(--bg-elevated)',
                        borderColor:
                          fullGraphLens === 'cycles' ? '#F87171' : 'var(--border-subtle)',
                        color: fullGraphLens === 'cycles' ? '#F87171' : 'var(--text-secondary)',
                      }}
                      title="Highlight circular dependency cycles (Tarjan SCC)"
                    >
                      Cycles ({fullGraphMode.cycleFileCount})
                    </button>
                    <button
                      type="button"
                      disabled={fullGraphMode.hubCount === 0}
                      onClick={() =>
                        setFullGraphLens((prev) => (prev === 'hubs' ? 'none' : 'hubs'))
                      }
                      className="rounded-md border px-2 py-0.5 text-[11px] font-medium transition hover:border-[#FBBF24] disabled:cursor-not-allowed disabled:opacity-45"
                      style={{
                        background:
                          fullGraphLens === 'hubs'
                            ? 'rgba(251, 191, 36, 0.16)'
                            : 'var(--bg-elevated)',
                        borderColor:
                          fullGraphLens === 'hubs' ? '#FBBF24' : 'var(--border-subtle)',
                        color: fullGraphLens === 'hubs' ? '#FBBF24' : 'var(--text-secondary)',
                      }}
                      title="Highlight high-impact hub files (>= 5 callers)"
                    >
                      Hubs ({fullGraphMode.hubCount})
                    </button>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      const fallbackId = focusId ?? workspace?.initialFocusId ?? null;
                      if (fallbackId !== null) {
                        void seedFocusCanvas(fallbackId);
                      } else {
                        setFullGraphMode(null);
                        setHideOrphans(false);
                        setFullGraphLens('none');
                      }
                    }}
                    className="inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] transition hover:border-[var(--accent)]"
                    style={{
                      background: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-secondary)',
                    }}
                  >
                    <X className="h-3 w-3" />
                    Exit Full Graph
                  </button>
                </div>
              )}

              {impactMode && (
                <div
                  className="absolute left-1/2 top-3 z-20 flex max-w-[92%] -translate-x-1/2 flex-wrap items-center gap-2.5 rounded-xl border px-3.5 py-2 text-xs shadow-lg backdrop-blur-sm"
                  style={{
                    background: 'var(--bg-surface)',
                    borderColor: 'var(--accent)',
                    color: 'var(--text-primary)',
                  }}
                >
                  <span className="flex items-center gap-1.5 font-semibold" style={{ color: 'var(--accent)' }}>
                    <GitFork className="h-3.5 w-3.5" />
                    Impact: {impactMode.targetName}
                  </span>
                  <span className="flex items-center gap-1" style={{ color: 'var(--text-muted)' }}>
                    Depth:
                    {[1, 2, 3].map((d) => (
                      <button
                        key={d}
                        type="button"
                        onClick={() => void runImpactAnalysis(impactMode.targetId, d)}
                        className="rounded px-1.5 py-0.5 text-[11px] font-semibold transition"
                        style={{
                          background: impactMode.depth === d ? 'var(--accent)' : 'var(--bg-elevated)',
                          color: impactMode.depth === d ? '#fff' : 'var(--text-secondary)',
                        }}
                      >
                        {d}
                      </button>
                    ))}
                  </span>
                  <span style={{ color: 'var(--text-secondary)' }}>
                    {impactMode.totalAffected > impactMode.shownCount
                      ? `Showing ${impactMode.shownCount} / ${impactMode.totalAffected} affected`
                      : `${impactMode.totalAffected} file${impactMode.totalAffected === 1 ? '' : 's'} affected`}
                    {impactMode.byFolder.length > 0 &&
                      ` (${impactMode.byFolder
                        .slice(0, 4)
                        .map((f) => `${f.count} ${f.folder}`)
                        .join(' · ')})`}
                  </span>
                  <button
                    type="button"
                    onClick={() => void seedFocusCanvas(impactMode.targetId)}
                    className="inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] transition hover:border-[var(--accent)]"
                    style={{
                      background: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-secondary)',
                    }}
                  >
                    <X className="h-3 w-3" />
                    Exit
                  </button>
                </div>
              )}

              {pathMode && (
                <div
                  className="absolute left-1/2 top-3 z-20 flex max-w-[92%] -translate-x-1/2 items-center gap-2.5 rounded-xl border px-3.5 py-2 text-xs shadow-lg backdrop-blur-sm"
                  style={{
                    background: 'var(--bg-surface)',
                    borderColor: pathMode.notFound ? '#F87171' : 'var(--accent)',
                    color: 'var(--text-primary)',
                  }}
                >
                  <Route
                    className="h-3.5 w-3.5"
                    style={{ color: pathMode.notFound ? '#F87171' : 'var(--accent)' }}
                  />
                  {pathMode.notFound ? (
                    <span style={{ color: '#F87171' }}>
                      No dependency path found from <strong>{pathMode.fromName}</strong> to{' '}
                      <strong>{pathMode.toName}</strong>
                    </span>
                  ) : (
                    <span>
                      Path: <strong>{pathMode.fromName}</strong> →{' '}
                      <strong>{pathMode.toName}</strong> ({pathMode.hops} hop
                      {pathMode.hops === 1 ? '' : 's'})
                    </span>
                  )}
                  <button
                    type="button"
                    onClick={() => void seedFocusCanvas(pathMode.fromId)}
                    className="inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px] transition hover:border-[var(--accent)]"
                    style={{
                      background: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-secondary)',
                    }}
                  >
                    <X className="h-3 w-3" />
                    Exit
                  </button>
                </div>
              )}

              <ReactFlow
              nodes={nodes}
              edges={styledEdges}
              nodeTypes={NODE_TYPES}
              edgeTypes={EDGE_TYPES}
              defaultEdgeOptions={{ type: 'spline' }}
              onNodesChange={onNodesChange}
              onEdgesChange={onEdgesChange}
              onNodeClick={(_ev, node) => {
                const fid = Number(node.id);
                setFocusId(fid);
                if (previewOpen) {
                  void loadPreview(fid, null);
                }
              }}
              onNodeDoubleClick={(_ev, node) => {
                void seedFocusCanvas(Number(node.id));
              }}
              onlyRenderVisibleElements
              fitView
              minZoom={0.25}
              maxZoom={2.2}
              proOptions={{ hideAttribution: true }}
            >
              <Background gap={28} size={1.2} color="var(--grid-dot)" />
              <Controls />
              <MiniMap nodeColor={() => 'var(--accent)'} maskColor="rgba(0,0,0,0.28)" />
            </ReactFlow>
            </>
          )}
        </div>

        {/* Right Shiki Code Preview Pane */}
        {previewOpen && (
          <aside
            className="w-[460px] shrink-0 border-l"
            style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-subtle)' }}
          >
            <CodePreview
              file={previewFile}
              highlightRange={highlightRange}
              themeMode={themeMode}
              activeSymbol={activeSymbol}
              symbolRefs={symbolRefs}
              onJumpToRef={(fid, line) => {
                setFocusId(fid);
                void loadPreview(fid, [line, line]);
              }}
              onClearRefs={() => {
                setActiveSymbol(null);
                setSymbolRefs([]);
              }}
            />
          </aside>
        )}
      </div>

      {/* Bottom Replay Timeline Strip */}
      {trail.length > 0 && (
        <footer
          className="flex h-11 shrink-0 items-center gap-2 border-t px-4"
          style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-subtle)' }}
        >
          <span className="text-[11px] font-bold tracking-wider" style={{ color: 'var(--text-muted)' }}>
            TRAIL ({trail.length})
          </span>
          <button
            type="button"
            onClick={() => {
              const nextIdx = Math.max(0, (activeTrailIdx ?? trail.length - 1) - 1);
              setActiveTrailIdx(nextIdx);
              setFollowAgent(false);
              const fid = trail[nextIdx].fileId;
              setFocusId(fid);
              void loadPreview(fid, null);
            }}
            className="rounded-md border p-1 transition hover:border-[var(--accent)]"
            style={{ background: 'var(--bg-elevated)', borderColor: 'var(--border-subtle)' }}
            title="Previous step (Alt+Left)"
          >
            <ChevronLeft className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => {
              const nextIdx = Math.min(trail.length - 1, (activeTrailIdx ?? 0) + 1);
              setActiveTrailIdx(nextIdx);
              setFollowAgent(false);
              const fid = trail[nextIdx].fileId;
              setFocusId(fid);
              void loadPreview(fid, null);
            }}
            className="rounded-md border p-1 transition hover:border-[var(--accent)]"
            style={{ background: 'var(--bg-elevated)', borderColor: 'var(--border-subtle)' }}
            title="Next step (Alt+Right)"
          >
            <ChevronRight className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => {
              setFollowAgent(true);
              const last = trail[trail.length - 1];
              setActiveTrailIdx(trail.length - 1);
              setFocusId(last.fileId);
              void loadPreview(last.fileId, null);
            }}
            className="rounded-md border px-2 py-0.5 text-[11px] font-medium transition hover:border-[var(--accent)]"
            style={{ background: 'var(--bg-elevated)', borderColor: 'var(--border-subtle)', color: 'var(--accent)' }}
          >
            Live
          </button>
          <button
            type="button"
            onClick={() => {
              setTrail([]);
              setActiveTrailIdx(null);
            }}
            className="rounded-md border p-1 transition hover:border-red-400"
            style={{ background: 'var(--bg-elevated)', borderColor: 'var(--border-subtle)', color: 'var(--text-muted)' }}
            title="Clear trail"
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>

          <div className="flex flex-1 items-center gap-1.5 overflow-x-auto py-1">
            {trail.map((step, idx) => {
              const active = idx === activeTrailIdx;
              const fname = step.relPath.split('/').pop() ?? step.relPath;
              return (
                <button
                  key={`${step.seq}-${step.fileId}`}
                  type="button"
                  onClick={() => {
                    setActiveTrailIdx(idx);
                    setFollowAgent(false);
                    setFocusId(step.fileId);
                    void loadPreview(step.fileId, null);
                  }}
                  className="shrink-0 rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition"
                  style={{
                    background: active ? 'var(--accent-soft)' : 'var(--bg-pill)',
                    borderColor: active ? 'var(--accent)' : 'var(--border-subtle)',
                    color: active ? 'var(--accent)' : 'var(--text-secondary)',
                  }}
                >
                  #{step.seq} {step.action.toUpperCase()} {fname}
                </button>
              );
            })}
          </div>
        </footer>
      )}

      <CommandPalette
        open={searchOpen}
        onClose={() => setSearchOpen(false)}
        onSelect={(hit: SearchHit) => {
          const range: [number, number] | null = hit.symbol
            ? [hit.symbol.lineStart, hit.symbol.lineEnd]
            : null;
          void seedFocusCanvas(hit.fileId, range);
        }}
      />

      <CommandPalette
        open={pathPickerOpen}
        onClose={() => setPathPickerOpen(false)}
        placeholder="Trace shortest dependency path to target file…"
        onSelect={(hit: SearchHit) => {
          if (focusId !== null) {
            void runTracePath(focusId, hit.fileId, hit.relPath);
          }
        }}
      />

      {fullGraphLoading && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-xs">
          <div
            className="flex flex-col items-center gap-3 rounded-2xl border px-7 py-6 shadow-2xl"
            style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-strong)' }}
          >
            <Loader2 className="h-7 w-7 animate-spin" style={{ color: 'var(--accent)' }} />
            <div className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
              Loading Full Refs &amp; Objects and computing layout…
            </div>
            {workspace && (
              <div className="font-mono-code text-xs" style={{ color: 'var(--text-muted)' }}>
                {workspace.fileCount.toLocaleString()} files · {workspace.edgeCount.toLocaleString()} refs
              </div>
            )}
          </div>
        </div>
      )}

      {fullGraphWarningOpen && workspace && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/55"
          onClick={() => setFullGraphWarningOpen(false)}
        >
          <div
            className="w-full max-w-md rounded-2xl border p-5 shadow-2xl"
            style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-strong)' }}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start gap-3">
              <div
                className="mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-xl"
                style={{ background: 'rgba(251, 191, 36, 0.14)', color: '#FBBF24' }}
              >
                <AlertTriangle className="h-5 w-5" />
              </div>
              <div>
                <h2 className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
                  Load Full Graph (Refs &amp; Objects)?
                </h2>
                <p className="mt-1.5 text-xs leading-relaxed" style={{ color: 'var(--text-secondary)' }}>
                  This workspace contains{' '}
                  <strong className="font-mono-code" style={{ color: 'var(--text-primary)' }}>
                    {workspace.fileCount.toLocaleString()} files
                  </strong>{' '}
                  and{' '}
                  <strong className="font-mono-code" style={{ color: 'var(--text-primary)' }}>
                    {workspace.edgeCount.toLocaleString()} refs
                  </strong>
                  .
                </p>
                <p className="mt-1.5 text-xs leading-relaxed" style={{ color: 'var(--text-muted)' }}>
                  Rendering every file, dependency edge, and symbol simultaneously may use significant RAM/CPU and feel slow on large repositories.
                </p>
              </div>
            </div>
            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setFullGraphWarningOpen(false)}
                className="rounded-lg border px-3.5 py-1.5 text-xs font-medium transition hover:border-[var(--accent)]"
                style={{ borderColor: 'var(--border-subtle)', color: 'var(--text-secondary)' }}
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => void loadFullGraph()}
                className="rounded-lg px-3.5 py-1.5 text-xs font-semibold text-white transition hover:opacity-90"
                style={{ background: 'var(--accent)' }}
              >
                Continue
              </button>
            </div>
          </div>
        </div>
      )}

      {bridgeOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/50"
          onClick={() => setBridgeOpen(false)}
        >
          <div
            className="w-full max-w-md rounded-2xl border p-5 shadow-2xl"
            style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-strong)' }}
            onClick={(e) => e.stopPropagation()}
          >
            <h2 className="text-sm font-semibold">ALE Live Bridge Settings</h2>
            <p className="mt-1 text-xs" style={{ color: 'var(--text-muted)' }}>
              Path to agent-live-explorer&apos;s ale-query.json:
            </p>
            <input
              value={bridgeMetaPath}
              onChange={(e) => setBridgeMetaPath(e.target.value)}
              className="font-mono-code mt-2 w-full rounded-lg border px-3 py-2 text-xs outline-none focus:border-[var(--accent)]"
              style={{
                background: 'var(--bg-canvas)',
                borderColor: 'var(--border-subtle)',
                color: 'var(--text-primary)',
              }}
            />
            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setBridgeOpen(false)}
                className="rounded-lg border px-3 py-1.5 text-xs"
                style={{ borderColor: 'var(--border-subtle)' }}
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => {
                  void invoke('set_bridge_path', { path: bridgeMetaPath });
                  setBridgeOpen(false);
                }}
                className="rounded-lg px-3 py-1.5 text-xs font-semibold text-white"
                style={{ background: 'var(--accent)' }}
              >
                Apply & Reconnect
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export default function App() {
  return (
    <ReactFlowProvider>
      <MindMapStudio />
    </ReactFlowProvider>
  );
}
