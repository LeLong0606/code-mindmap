import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { MarkerType, type Edge, type Node } from '@xyflow/react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { MindMapNodeData } from '../components/MindMapNode.tsx';
import {
  MAX_TRAIL_STEPS,
  appendCappedTrailEdge,
  appendCappedTrailStep,
  isCurrentRequestSeq,
  pruneExpiredPulseTs,
  rebalanceSingleColumn,
  shouldFetchPreview,
} from '../utils/canvasStateHelpers.ts';
import {
  LIVE_PULSE_TTL_MS,
  appendFlowLog,
  liveEventToLogEntry,
  type FlowLogEntry,
  type LivePulseEntry,
  type StudioViewMode,
} from '../utils/neuralFlowEngine.ts';
import type {
  BridgeStatus,
  FileContentPayload,
  FileNodeInfo,
  LiveEventWithId,
  NodeNeighborsPayload,
  TrailStep,
} from '../types.ts';

export type UseLiveTelemetryOptions = {
  workspaceRequestSeqRef: React.MutableRefObject<number>;
  viewModeRef: React.MutableRefObject<StudioViewMode>;
  previewOpenRef: React.MutableRefObject<boolean>;
  previewFileRef: React.MutableRefObject<FileContentPayload | null>;
  followRef: React.MutableRefObject<boolean>;
  nodeColsRef: React.MutableRefObject<Map<number, number>>;
  allocPosition: (
    fileId: number,
    preferredCol: number
  ) => { col: number; pos: { x: number; y: number } } | null;
  makeFlowNode: (
    file: FileNodeInfo,
    pos: { x: number; y: number },
    isFocusNode: boolean,
    showAllSymbols?: boolean
  ) => Node<MindMapNodeData>;
  setNodes: React.Dispatch<React.SetStateAction<Node<MindMapNodeData>[]>>;
  setEdges: React.Dispatch<React.SetStateAction<Edge[]>>;
  setFocusId: React.Dispatch<React.SetStateAction<number | null>>;
  loadPreview: (
    fileId: number,
    range?: [number, number] | null,
    requestId?: number
  ) => Promise<void>;
  setCenter: (
    x: number,
    y: number,
    options?: { zoom?: number; duration?: number }
  ) => Promise<boolean>;
  scheduleTimeout: (fn: () => void, delayMs: number) => number;
};

export function useLiveTelemetry({
  workspaceRequestSeqRef,
  viewModeRef,
  previewOpenRef,
  previewFileRef,
  followRef,
  nodeColsRef,
  allocPosition,
  makeFlowNode,
  setNodes,
  setEdges,
  setFocusId,
  loadPreview,
  setCenter,
  scheduleTimeout,
}: UseLiveTelemetryOptions) {
  const [bridgeStatus, setBridgeStatus] = useState<BridgeStatus>({
    connected: false,
    reason: 'Connecting...',
  });
  const [flowLogs, setFlowLogs] = useState<FlowLogEntry[]>([]);
  const [flowPulseTs, setFlowPulseTs] = useState<Record<number, number>>({});
  const [livePulses, setLivePulses] = useState<
    Record<number, { action: string; provider?: string | null }>
  >({});
  const [trail, setTrail] = useState<TrailStep[]>([]);
  const [activeTrailIdx, setActiveTrailIdx] = useState<number | null>(null);

  const nextSeqRef = useRef(1);
  const trailRef = useRef<TrailStep[]>([]);
  trailRef.current = trail;
  const pulseTimersRef = useRef<Record<number, number>>({});
  const liveEventQueueRef = useRef<Promise<void>>(Promise.resolve());

  const clearAllPulseTimers = useCallback(() => {
    for (const timerId of Object.values(pulseTimersRef.current)) {
      window.clearTimeout(timerId);
    }
    pulseTimersRef.current = {};
  }, []);

  const clearTrail = useCallback(() => {
    trailRef.current = [];
    setTrail([]);
    setActiveTrailIdx(null);
  }, []);

  const resetTelemetry = useCallback(() => {
    clearAllPulseTimers();
    trailRef.current = [];
    nextSeqRef.current = 1;
    setTrail([]);
    setActiveTrailIdx(null);
    setFlowLogs([]);
    setFlowPulseTs({});
    setLivePulses({});
  }, [clearAllPulseTimers]);

  const clearLogs = useCallback(() => {
    setFlowLogs([]);
  }, []);

  const appendFocusLog = useCallback((fileId: number, relPath: string) => {
    setFlowLogs((prev) =>
      appendFlowLog(prev, {
        ts: Date.now(),
        tag: 'FOCUS',
        message: relPath.split('/').pop() ?? relPath,
        fileId,
        color: '#38BDF8',
      })
    );
  }, []);

  useEffect(() => {
    let disposed = false;
    const unlistenStatus = listen<BridgeStatus>('ale-bridge-status', (e) => {
      if (!disposed) setBridgeStatus(e.payload);
    });

    const unlistenEvent = listen<LiveEventWithId>('ale-live-event', (e) => {
      const capturedWorkspaceSeq = workspaceRequestSeqRef.current;
      liveEventQueueRef.current = liveEventQueueRef.current
        .then(async () => {
          if (disposed) return;
          if (!isCurrentRequestSeq(capturedWorkspaceSeq, workspaceRequestSeqRef.current)) {
            return;
          }

          const { fileId, event } = e.payload;
          if (fileId === null) return;

          const previewPath = previewFileRef.current?.relPath;
          if (
            event.action === 'edit' &&
            !followRef.current &&
            previewPath?.toLowerCase() === event.relPath.toLowerCase() &&
            shouldFetchPreview(previewOpenRef.current, viewModeRef.current)
          ) {
            void loadPreview(fileId, null, capturedWorkspaceSeq);
          }

          // Pulse highlight for 2.8s and prune expired entries
          const pulseTs = event.ts || Date.now();
          setLivePulses((prev) => ({
            ...prev,
            [fileId]: { action: event.action, provider: event.provider },
          }));
          setFlowPulseTs((prev) => ({
            ...pruneExpiredPulseTs(prev, pulseTs, LIVE_PULSE_TTL_MS),
            [fileId]: pulseTs,
          }));
          setFlowLogs((prev) => appendFlowLog(prev, liveEventToLogEntry(e.payload, pulseTs)));

          if (pulseTimersRef.current[fileId]) {
            window.clearTimeout(pulseTimersRef.current[fileId]);
          }
          pulseTimersRef.current[fileId] = window.setTimeout(() => {
            delete pulseTimersRef.current[fileId];
            if (disposed) return;
            setLivePulses((prev) => {
              if (!(fileId in prev)) return prev;
              const copy = { ...prev };
              delete copy[fileId];
              return copy;
            });
            setFlowPulseTs((prev) => {
              if (!(fileId in prev)) return prev;
              const copy = { ...prev };
              delete copy[fileId];
              return copy;
            });
          }, LIVE_PULSE_TTL_MS);

          // Record ordered trail step without nested state updaters
          const prevSteps = trailRef.current;
          const lastStep = prevSteps[prevSteps.length - 1];
          let seq = lastStep?.seq ?? 0;
          const isDuplicate =
            Boolean(lastStep) && lastStep.fileId === fileId && lastStep.action === event.action;

          if (!isDuplicate) {
            seq = nextSeqRef.current++;
            const step: TrailStep = {
              seq,
              fileId,
              relPath: event.relPath,
              action: event.action,
              provider: event.provider,
            };
            const { trail: nextTrail, activeIdx } = appendCappedTrailStep(
              prevSteps,
              step,
              MAX_TRAIL_STEPS
            );
            trailRef.current = nextTrail;
            setTrail(nextTrail);
            setActiveTrailIdx(activeIdx);
          }

          if (viewModeRef.current === 'flow') {
            if (followRef.current) {
              setFocusId(fileId);
              if (shouldFetchPreview(previewOpenRef.current, viewModeRef.current)) {
                void loadPreview(fileId, null, capturedWorkspaceSeq);
              }
            }
            return;
          }

          // Only update ReactFlow Micro canvas & camera when Micro View is active
          if (viewModeRef.current !== 'micro') {
            return;
          }

          let targetPos: { x: number; y: number } | null = null;
          if (!nodeColsRef.current.has(fileId)) {
            try {
              const res = await invoke<NodeNeighborsPayload>('get_node_neighbors', { fileId });
              if (disposed) return;
              if (!isCurrentRequestSeq(capturedWorkspaceSeq, workspaceRequestSeqRef.current)) {
                return;
              }
              const latestSteps = trailRef.current;
              const prevStepForCol = isDuplicate
                ? latestSteps[latestSteps.length - 1]
                : latestSteps.length >= 2
                ? latestSteps[latestSteps.length - 2]
                : undefined;
              const prevCol = prevStepForCol
                ? (nodeColsRef.current.get(prevStepForCol.fileId) ?? 0)
                : -1;
              if (!nodeColsRef.current.has(fileId)) {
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
              }
            } catch {
              // Ignore missing node lookups
            }
          }

          if (!isCurrentRequestSeq(capturedWorkspaceSeq, workspaceRequestSeqRef.current)) {
            return;
          }

          // Add animated AI trail edge from previous step -> current step (capped at 50)
          const latestSteps = trailRef.current;
          const prevStepForEdge =
            !isDuplicate && latestSteps.length >= 2
              ? latestSteps[latestSteps.length - 2]
              : undefined;
          if (prevStepForEdge && prevStepForEdge.fileId !== fileId) {
            const edgeId = `trail-${prevStepForEdge.fileId}-${fileId}-${seq}`;
            setEdges((prev) =>
              appendCappedTrailEdge(
                prev,
                {
                  id: edgeId,
                  source: String(prevStepForEdge.fileId),
                  target: String(fileId),
                  animated: true,
                  label: `#${seq} ${event.action.toUpperCase()}`,
                  markerEnd: {
                    type: MarkerType.ArrowClosed,
                    color: '#D97757',
                    width: 15,
                    height: 15,
                  },
                  style: { stroke: '#D97757', strokeWidth: 2.2, strokeDasharray: '6 4' },
                  labelStyle: { fill: '#D97757', fontSize: 10.5, fontWeight: 700 },
                  labelBgStyle: { fill: 'var(--bg-canvas)', fillOpacity: 0.95 },
                },
                MAX_TRAIL_STEPS
              )
            );
          }

          if (followRef.current) {
            setFocusId(fileId);
            if (shouldFetchPreview(previewOpenRef.current, viewModeRef.current)) {
              void loadPreview(fileId, null, capturedWorkspaceSeq);
            }
            if (targetPos) {
              const pos = targetPos;
              scheduleTimeout(() => {
                if (isCurrentRequestSeq(capturedWorkspaceSeq, workspaceRequestSeqRef.current)) {
                  void setCenter(pos.x + 138, pos.y + 45, { zoom: 0.92, duration: 350 });
                }
              }, 40);
            }
          }
        })
        .catch(() => {});
    });

    return () => {
      disposed = true;
      clearAllPulseTimers();
      void unlistenStatus.then((f) => f());
      void unlistenEvent.then((f) => f());
    };
  }, [
    allocPosition,
    clearAllPulseTimers,
    followRef,
    loadPreview,
    makeFlowNode,
    nodeColsRef,
    previewFileRef,
    previewOpenRef,
    scheduleTimeout,
    setCenter,
    setEdges,
    setFocusId,
    setNodes,
    viewModeRef,
    workspaceRequestSeqRef,
  ]);

  const flowLivePulseMap = useMemo(() => {
    const map = new Map<number, LivePulseEntry>();
    for (const [idStr, p] of Object.entries(livePulses)) {
      const id = Number(idStr);
      map.set(id, {
        fileId: id,
        action: p.action,
        provider: p.provider,
        ts: flowPulseTs[id] ?? Date.now(),
      });
    }
    return map;
  }, [flowPulseTs, livePulses]);

  return {
    bridgeStatus,
    setBridgeStatus,
    flowLogs,
    clearLogs,
    appendFocusLog,
    livePulses,
    flowLivePulseMap,
    trail,
    activeTrailIdx,
    setActiveTrailIdx,
    clearTrail,
    resetTelemetry,
  };
}
