import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { MarkerType, type Edge, type Node } from '@xyflow/react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { MindMapNodeData } from '../components/MindMapNode.tsx';
import {
  MAX_TRAIL_STEPS,
  buildMountedNodeIds,
  computeEarliestPulseExpiryDelay,
  isCurrentRequestSeq,
  pruneExpiredPulseState,
  rebalanceAllColumns,
  rebalanceSingleColumn,
  shouldFetchPreview,
} from '../utils/canvasStateHelpers.ts';
import {
  LIVE_PULSE_TTL_MS,
  type FlowLogEntry,
  type LivePulseEntry,
  type StudioViewMode,
} from '../utils/neuralFlowEngine.ts';
import {
  RingBuffer,
  coalesceLiveEventBatch,
  createFlowLogEntry,
  type FlowPulseTsRecord,
  type LivePulseRecord,
} from '../utils/ringBuffer.ts';
import type {
  BridgeStatus,
  FileContentPayload,
  FileNodeInfo,
  LiveEventWithId,
  NodeNeighborsPayload,
  TrailStep,
} from '../types.ts';

const FLOW_LOG_RING_CAPACITY = 128;

export type UseLiveTelemetryOptions = {
  workspaceRequestSeqRef: React.MutableRefObject<number>;
  viewModeRef: React.MutableRefObject<StudioViewMode>;
  previewOpenRef: React.MutableRefObject<boolean>;
  previewFileRef: React.MutableRefObject<FileContentPayload | null>;
  followRef: React.MutableRefObject<boolean>;
  nodeColsRef: React.MutableRefObject<Map<number, number>>;
  fullGraphModeRef?: React.MutableRefObject<unknown>;
  canvasEpochRef?: React.MutableRefObject<number>;
  flowDockOpenRef?: React.MutableRefObject<boolean>;
  nodesRef?: React.MutableRefObject<Node<MindMapNodeData>[]>;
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
  fullGraphModeRef,
  canvasEpochRef,
  flowDockOpenRef,
  nodesRef,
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
  const [flowPulseTs, setFlowPulseTs] = useState<FlowPulseTsRecord>({});
  const [livePulses, setLivePulses] = useState<LivePulseRecord>({});
  const [trail, setTrail] = useState<TrailStep[]>([]);
  const [activeTrailIdx, setActiveTrailIdx] = useState<number | null>(null);

  const nextSeqRef = useRef(1);
  const trailRef = useRef<TrailStep[]>([]);
  trailRef.current = trail;
  const flowLogsRingRef = useRef(new RingBuffer<FlowLogEntry>(FLOW_LOG_RING_CAPACITY));
  const trailRingRef = useRef(new RingBuffer<TrailStep>(MAX_TRAIL_STEPS));
  const livePulsesRef = useRef<LivePulseRecord>({});
  const flowPulseTsRef = useRef<FlowPulseTsRecord>({});
  const pulseSweepTimerRef = useRef<number | null>(null);
  const liveEventQueueRef = useRef<Promise<void>>(Promise.resolve());
  const trailEpochRef = useRef(0);

  const clearPulseSweepTimer = useCallback(() => {
    if (pulseSweepTimerRef.current !== null) {
      window.clearTimeout(pulseSweepTimerRef.current);
      pulseSweepTimerRef.current = null;
    }
  }, []);

  const clearTrail = useCallback(() => {
    trailEpochRef.current += 1;
    trailRingRef.current.clear();
    trailRef.current = [];
    setTrail([]);
    setActiveTrailIdx(null);
  }, []);

  const resetTelemetry = useCallback(() => {
    trailEpochRef.current += 1;
    clearPulseSweepTimer();
    trailRingRef.current.clear();
    flowLogsRingRef.current.clear();
    trailRef.current = [];
    nextSeqRef.current = 1;
    livePulsesRef.current = {};
    flowPulseTsRef.current = {};
    setTrail([]);
    setActiveTrailIdx(null);
    setFlowLogs([]);
    setFlowPulseTs({});
    setLivePulses({});
  }, [clearPulseSweepTimer]);

  const clearLogs = useCallback(() => {
    flowLogsRingRef.current.clear();
    setFlowLogs([]);
  }, []);

  const appendFocusLog = useCallback((fileId: number, relPath: string) => {
    flowLogsRingRef.current.push(
      createFlowLogEntry({
        ts: Date.now(),
        tag: 'FOCUS',
        message: relPath.split('/').pop() ?? relPath,
        fileId,
        color: '#38BDF8',
      })
    );
    setFlowLogs(flowLogsRingRef.current.toArray());
  }, []);

  useEffect(() => {
    let disposed = false;

    const schedulePulseSweep = () => {
      clearPulseSweepTimer();
      if (disposed) return;
      const delayMs = computeEarliestPulseExpiryDelay(
        flowPulseTsRef.current,
        Date.now(),
        LIVE_PULSE_TTL_MS
      );
      if (delayMs === null) return;

      pulseSweepTimerRef.current = window.setTimeout(() => {
        pulseSweepTimerRef.current = null;
        if (disposed) return;

        const pruned = pruneExpiredPulseState(
          livePulsesRef.current,
          flowPulseTsRef.current,
          Date.now(),
          LIVE_PULSE_TTL_MS
        );
        if (pruned.changed) {
          livePulsesRef.current = pruned.livePulses;
          flowPulseTsRef.current = pruned.flowPulseTs;
          setLivePulses(pruned.livePulses);
          setFlowPulseTs(pruned.flowPulseTs);
        }
        schedulePulseSweep();
      }, delayMs);
    };

    const enqueueBatch = (events: readonly LiveEventWithId[]) => {
      if (events.length === 0) return;
      const capturedWorkspaceSeq = workspaceRequestSeqRef.current;
      const capturedTrailEpoch = trailEpochRef.current;
      const capturedCanvasEpoch = canvasEpochRef?.current ?? 0;

      liveEventQueueRef.current = liveEventQueueRef.current
        .then(async () => {
          if (disposed) return;
          if (
            !isCurrentRequestSeq(capturedWorkspaceSeq, workspaceRequestSeqRef.current) ||
            trailEpochRef.current !== capturedTrailEpoch
          ) {
            return;
          }

          const batchResult = coalesceLiveEventBatch({
            events,
            flowLogsRing: flowLogsRingRef.current,
            trailRing: trailRingRef.current,
            prevLivePulses: livePulsesRef.current,
            prevFlowPulseTs: flowPulseTsRef.current,
            nextSeq: nextSeqRef.current,
          });

          if (batchResult.acceptedEvents.length === 0) return;

          // Commit batched state updates in one single pass
          nextSeqRef.current = batchResult.nextSeq;
          livePulsesRef.current = batchResult.livePulses;
          flowPulseTsRef.current = batchResult.flowPulseTs;
          setLivePulses(batchResult.livePulses);
          setFlowPulseTs(batchResult.flowPulseTs);
          setFlowLogs(batchResult.flowLogs);
          if (batchResult.trailChanged) {
            trailRef.current = batchResult.trail;
            setTrail(batchResult.trail);
            setActiveTrailIdx(batchResult.activeTrailIdx);
          }

          schedulePulseSweep();

          const dockOpen = flowDockOpenRef?.current ?? true;
          const previewPath = previewFileRef.current?.relPath?.toLowerCase();
          if (
            previewPath &&
            !followRef.current &&
            shouldFetchPreview(previewOpenRef.current, viewModeRef.current, dockOpen)
          ) {
            for (let i = batchResult.acceptedEvents.length - 1; i >= 0; i -= 1) {
              const ev = batchResult.acceptedEvents[i];
              if (
                ev.event.action === 'edit' &&
                ev.event.relPath.toLowerCase() === previewPath
              ) {
                void loadPreview(ev.fileId, null, capturedWorkspaceSeq);
                break;
              }
            }
          }

          if (viewModeRef.current === 'flow') {
            if (followRef.current && batchResult.lastFileId !== null) {
              setFocusId(batchResult.lastFileId);
              if (shouldFetchPreview(previewOpenRef.current, viewModeRef.current, dockOpen)) {
                void loadPreview(batchResult.lastFileId, null, capturedWorkspaceSeq);
              }
            }
            return;
          }

          // Only update ReactFlow Micro canvas & camera when Micro Focus View is active
          if (
            viewModeRef.current !== 'micro' ||
            (fullGraphModeRef?.current ?? null) !== null ||
            (canvasEpochRef ? canvasEpochRef.current !== capturedCanvasEpoch : false)
          ) {
            return;
          }

          const missingFileIds: number[] = [];
          const missingSet = new Set<number>();
          for (let i = 0; i < batchResult.acceptedEvents.length; i += 1) {
            const fid = batchResult.acceptedEvents[i].fileId;
            if (!nodeColsRef.current.has(fid) && !missingSet.has(fid)) {
              missingSet.add(fid);
              missingFileIds.push(fid);
              if (missingFileIds.length >= 16) break;
            }
          }

          const neighborByFileId = new Map<number, NodeNeighborsPayload>();
          if (missingFileIds.length > 0) {
            const settled = await Promise.allSettled(
              missingFileIds.map((fid) =>
                invoke<NodeNeighborsPayload>('get_node_neighbors', { fileId: fid })
              )
            );
            if (disposed) return;
            if (
              !isCurrentRequestSeq(capturedWorkspaceSeq, workspaceRequestSeqRef.current) ||
              trailEpochRef.current !== capturedTrailEpoch ||
              viewModeRef.current !== 'micro' ||
              (fullGraphModeRef?.current ?? null) !== null ||
              (canvasEpochRef ? canvasEpochRef.current !== capturedCanvasEpoch : false)
            ) {
              return;
            }
            for (let i = 0; i < missingFileIds.length; i += 1) {
              const item = settled[i];
              if (item.status === 'fulfilled') {
                neighborByFileId.set(missingFileIds[i], item.value);
              }
            }
          }

          const addedNodes: Node<MindMapNodeData>[] = [];
          const touchedCols = new Set<number>();
          const newTrailEdges: Edge[] = [];
          const targetFileId = batchResult.lastFileId;

          for (let i = 0; i < batchResult.acceptedEvents.length; i += 1) {
            const ev = batchResult.acceptedEvents[i];
            if (!nodeColsRef.current.has(ev.fileId)) {
              const neighborPayload = neighborByFileId.get(ev.fileId);
              if (neighborPayload) {
                const prevCol = ev.prevTrailStep
                  ? (nodeColsRef.current.get(ev.prevTrailStep.fileId) ?? 0)
                  : -1;
                const alloc = allocPosition(ev.fileId, prevCol + 1);
                if (alloc) {
                  touchedCols.add(alloc.col);
                  addedNodes.push(makeFlowNode(neighborPayload.node, alloc.pos, true));
                }
              }
            }
          }

          const mountedIds = buildMountedNodeIds(
            nodeColsRef.current,
            addedNodes.map((n) => n.id)
          );

          for (let i = 0; i < batchResult.acceptedEvents.length; i += 1) {
            const ev = batchResult.acceptedEvents[i];
            if (
              !ev.isDuplicateTrail &&
              ev.prevTrailStep &&
              ev.prevTrailStep.fileId !== ev.fileId &&
              mountedIds.has(ev.prevTrailStep.fileId) &&
              mountedIds.has(ev.fileId)
            ) {
              const edgeId = `trail-${ev.prevTrailStep.fileId}-${ev.fileId}-${ev.trailSeq}`;
              newTrailEdges.push({
                id: edgeId,
                source: String(ev.prevTrailStep.fileId),
                target: String(ev.fileId),
                animated: true,
                label: `#${ev.trailSeq} ${ev.event.action.toUpperCase()}`,
                markerEnd: {
                  type: MarkerType.ArrowClosed,
                  color: '#D97757',
                  width: 15,
                  height: 15,
                },
                style: { stroke: '#D97757', strokeWidth: 2.2, strokeDasharray: '6 4' },
                labelStyle: { fill: '#D97757', fontSize: 10.5, fontWeight: 700 },
                labelBgStyle: { fill: 'var(--bg-canvas)', fillOpacity: 0.95 },
              });
            }
          }

          let postRebalanceTargetPos: { x: number; y: number } | null =
            targetFileId !== null
              ? (nodesRef?.current.find((n) => n.id === String(targetFileId))?.position ?? null)
              : null;

          if (addedNodes.length > 0) {
            setNodes((prev) => {
              const existingIds = new Set(prev.map((n) => n.id));
              const uniqueAdded = addedNodes.filter((n) => !existingIds.has(n.id));
              if (uniqueAdded.length === 0) return prev;
              const combined = [...prev, ...uniqueAdded];
              const rebalanced =
                touchedCols.size === 1
                  ? rebalanceSingleColumn(combined, Array.from(touchedCols)[0])
                  : rebalanceAllColumns(combined);
              if (targetFileId !== null) {
                const targetNode = rebalanced.find((n) => n.id === String(targetFileId));
                if (targetNode) {
                  postRebalanceTargetPos = targetNode.position;
                }
              }
              return rebalanced;
            });
          }

          if (newTrailEdges.length > 0) {
            setEdges((prev) => {
              const merged = [...prev, ...newTrailEdges];
              const excess = merged.filter((e) => e.id.startsWith('trail-')).length - MAX_TRAIL_STEPS;
              if (excess <= 0) return merged;
              let toDrop = excess;
              return merged.filter((e) => {
                if (toDrop > 0 && e.id.startsWith('trail-')) {
                  toDrop -= 1;
                  return false;
                }
                return true;
              });
            });
          }

          if (followRef.current && targetFileId !== null) {
            setFocusId(targetFileId);
            if (shouldFetchPreview(previewOpenRef.current, viewModeRef.current, dockOpen)) {
              void loadPreview(targetFileId, null, capturedWorkspaceSeq);
            }
            scheduleTimeout(() => {
              if (
                disposed ||
                !isCurrentRequestSeq(capturedWorkspaceSeq, workspaceRequestSeqRef.current) ||
                viewModeRef.current !== 'micro' ||
                (fullGraphModeRef?.current ?? null) !== null ||
                (canvasEpochRef ? canvasEpochRef.current !== capturedCanvasEpoch : false)
              ) {
                return;
              }
              const livePos =
                nodesRef?.current.find((n) => n.id === String(targetFileId))?.position ??
                postRebalanceTargetPos;
              if (livePos) {
                void setCenter(livePos.x + 138, livePos.y + 45, { zoom: 0.92, duration: 350 });
              }
            }, 40);
          }
        })
        .catch(() => {});
    };

    const unlistenStatus = listen<BridgeStatus>('ale-bridge-status', (e) => {
      if (!disposed) setBridgeStatus(e.payload);
    });

    const unlistenBatch = listen<LiveEventWithId[]>('ale-live-event-batch', (e) => {
      enqueueBatch(Array.isArray(e.payload) ? e.payload : []);
    });

    const unlistenEvent = listen<LiveEventWithId>('ale-live-event', (e) => {
      enqueueBatch([e.payload]);
    });

    return () => {
      disposed = true;
      clearPulseSweepTimer();
      void unlistenStatus.then((f) => f());
      void unlistenBatch.then((f) => f());
      void unlistenEvent.then((f) => f());
    };
  }, [
    allocPosition,
    canvasEpochRef,
    clearPulseSweepTimer,
    flowDockOpenRef,
    followRef,
    fullGraphModeRef,
    loadPreview,
    makeFlowNode,
    nodeColsRef,
    nodesRef,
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
