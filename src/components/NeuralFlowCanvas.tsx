import { useEffect, useMemo, useRef, useState } from 'react';
import {
  collectVisibleNodeIndices,
  computeAdaptiveGridStep,
  computeZoomAtCursor,
  screenToWorldInto,
  shouldAutoFitFlowCamera,
  shouldInitialViewportRefit,
  shouldRunAnimationLoop,
} from '../utils/neuralFlowCanvasHelpers.ts';
import {
  LIVE_PULSE_TTL_MS,
  MAX_CANVAS_BACKING_PX,
  advanceCometParticlesInPlace,
  buildActiveSignals,
  clampCanvasDpr,
  computeFitCamera,
  stepCameraSpring,
  type ActiveEdgeHighlight,
  type CameraState,
  type CameraVelocity,
  type CometParticle,
  type FlowMode,
  type LivePulseEntry,
} from '../utils/neuralFlowEngine.ts';
import {
  FLOW_ROLE_PALETTES,
  evalCubicBezierInto,
  hitTestFlowNode,
  type FlowLayoutEdge,
  type FlowLayoutGraph,
  type FlowLayoutNode,
} from '../utils/neuralFlowLayout.ts';
import type { ImpactPayload } from '../types.ts';

export type NeuralFlowCanvasProps = {
  layout: FlowLayoutGraph;
  mode: FlowMode;
  focusFileId: number | null;
  impactPayload: ImpactPayload | null;
  cycleGroups: readonly (readonly number[])[];
  livePulses: ReadonlyMap<number, LivePulseEntry>;
  fitRequestNonce: number;
  workspaceKey?: string;
  motionPaused?: boolean;
  onFocusFile: (fileId: number) => void;
  onDrillDownToMicro?: (fileId: number) => void;
};

const EMPTY_LIVE_PULSES: ReadonlyMap<number, LivePulseEntry> = new Map<number, LivePulseEntry>();

const PHASE_WATERMARK: Record<FlowMode, { code: string; title: string; sub: string; color: string }> = {
  overview: {
    code: '01',
    title: 'NEURAL TOPOLOGY',
    sub: 'hub spine -> layered modules',
    color: '#38BDF8',
  },
  impact: {
    code: '02',
    title: 'IMPACT WAVE',
    sub: 'depth 1 -> depth 2 -> callers',
    color: '#FB923C',
  },
  cycle: {
    code: '03',
    title: 'CYCLE ALERT',
    sub: 'strongly connected loops',
    color: '#F87171',
  },
  live: {
    code: '04',
    title: 'LIVE AGENT',
    sub: 'real-time file telemetry',
    color: '#4ADE80',
  },
};

export function NeuralFlowCanvas({
  layout,
  mode,
  focusFileId,
  impactPayload,
  cycleGroups,
  livePulses,
  fitRequestNonce,
  workspaceKey = '',
  motionPaused = false,
  onFocusFile,
  onDrillDownToMicro,
}: NeuralFlowCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const viewportRef = useRef<{ width: number; height: number; dpr: number }>({
    width: 960,
    height: 540,
    dpr: 1,
  });
  const hasMeasuredViewportRef = useRef(false);
  const userMovedCameraRef = useRef(false);

  const cameraRef = useRef<CameraState>({ x: 320, y: 0, zoom: 0.85 });
  const targetCameraRef = useRef<CameraState>({ x: 320, y: 0, zoom: 0.85 });
  const velocityRef = useRef<CameraVelocity>({ vx: 0, vy: 0, vZoom: 0 });
  const cameraSettledRef = useRef(true);

  const fittedWorkspaceKeyRef = useRef<string | null>(null);
  const lastFitNonceRef = useRef<number>(0);
  const lastAutoPannedFocusIdRef = useRef<number | null>(null);

  const particlesRef = useRef<CometParticle[]>([]);
  const edgeHighlightsRef = useRef<Map<string, ActiveEdgeHighlight>>(new Map());
  const activeNodeIdsRef = useRef<Set<number>>(new Set());

  const edgeById = useMemo(() => {
    const edgeMap = new Map<string, FlowLayoutEdge>();
    for (const edge of layout.edges) {
      edgeMap.set(edge.id, edge);
    }
    return edgeMap;
  }, [layout]);

  const spineYRange = useMemo(() => {
    if (layout.spinePortYs.length === 0) {
      return null;
    }
    let minY = Infinity;
    let maxY = -Infinity;
    for (let i = 0; i < layout.spinePortYs.length; i += 1) {
      const py = layout.spinePortYs[i];
      if (py < minY) minY = py;
      if (py > maxY) maxY = py;
    }
    return { minPortY: minY - 24, maxPortY: maxY + 24 };
  }, [layout]);

  const edgeByIdRef = useRef<Map<string, FlowLayoutEdge>>(edgeById);
  const spineYRangeRef = useRef<{ minPortY: number; maxPortY: number } | null>(spineYRange);

  const hoveredIdRef = useRef<number | null>(null);
  const tooltipRef = useRef<HTMLDivElement | null>(null);
  const tooltipPosRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const visibleIndicesRef = useRef<number[]>([]);
  const scratchTlRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const scratchBrRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const scratchPtRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const gridPatternCacheRef = useRef<{
    step: number;
    tile: HTMLCanvasElement | null;
    pattern: CanvasPattern | null;
  }>({ step: 0, tile: null, pattern: null });
  const pointerDragRef = useRef<{
    active: boolean;
    moved: boolean;
    startX: number;
    startY: number;
    startCamX: number;
    startCamY: number;
  }>({ active: false, moved: false, startX: 0, startY: 0, startCamX: 0, startCamY: 0 });

  const rafIdRef = useRef<number | null>(null);
  const lastFrameTsRef = useRef<number>(0);
  const wakeLoopRef = useRef<() => void>(() => {});
  const layoutRef = useRef(layout);
  const modeRef = useRef(mode);
  const motionPausedRef = useRef(motionPaused);
  const focusIdRef = useRef(focusFileId);
  const livePulsesRef = useRef(livePulses);

  const [hoveredNode, setHoveredNode] = useState<FlowLayoutNode | null>(null);

  useEffect(() => {
    edgeByIdRef.current = edgeById;
    spineYRangeRef.current = spineYRange;
    layoutRef.current = layout;
  }, [edgeById, layout, spineYRange]);

  useEffect(() => {
    modeRef.current = mode;
    motionPausedRef.current = motionPaused;
    focusIdRef.current = focusFileId;
  }, [focusFileId, mode, motionPaused]);

  useEffect(() => {
    livePulsesRef.current = livePulses;
    if (livePulses.size > 0) {
      wakeLoopRef.current();
    }
  }, [livePulses]);

  // Resume animation immediately when the user unpauses Flow motion
  useEffect(() => {
    if (!motionPaused) {
      wakeLoopRef.current();
    }
  }, [motionPaused]);

  const signalLivePulses = mode === 'live' ? livePulses : EMPTY_LIVE_PULSES;

  // Re-seed signals whenever graph, mode, focus, impact, or (in live mode) live pulses change
  useEffect(() => {
    const { edgeHighlights, seedParticles, activeNodeIds } = buildActiveSignals({
      mode,
      graph: layout,
      focusFileId,
      impactPayload,
      cycleGroups,
      livePulses: signalLivePulses,
      nowMs: Date.now(),
    });
    edgeHighlightsRef.current = edgeHighlights;
    particlesRef.current = seedParticles;
    activeNodeIdsRef.current = activeNodeIds;
    wakeLoopRef.current();
  }, [cycleGroups, focusFileId, impactPayload, layout, mode, signalLivePulses]);

  // Fit view only on initial workspace/graph mount or explicit Fit button requests
  useEffect(() => {
    if (
      !shouldAutoFitFlowCamera({
        nodeCount: layout.nodes.length,
        workspaceKey,
        fittedWorkspaceKey: fittedWorkspaceKeyRef.current,
        fitRequestNonce,
        lastFitRequestNonce: lastFitNonceRef.current,
      })
    ) {
      return;
    }
    const { width, height } = viewportRef.current;
    const fit = computeFitCamera(layout.bounds, width, height, 48);
    targetCameraRef.current = fit;
    const isWorkspaceReset = fittedWorkspaceKeyRef.current !== workspaceKey;
    fittedWorkspaceKeyRef.current = workspaceKey;
    lastFitNonceRef.current = fitRequestNonce;
    if (isWorkspaceReset) {
      userMovedCameraRef.current = false;
      lastAutoPannedFocusIdRef.current = null;
    }
    if (isWorkspaceReset || fitRequestNonce === 0) {
      cameraRef.current = fit;
      velocityRef.current = { vx: 0, vy: 0, vZoom: 0 };
      cameraSettledRef.current = true;
    } else {
      cameraSettledRef.current = false;
    }
    wakeLoopRef.current();
  }, [fitRequestNonce, layout, workspaceKey]);

  // Smooth spring pan only when focusFileId changes and the focused node is off-screen
  useEffect(() => {
    if (focusFileId === null) {
      lastAutoPannedFocusIdRef.current = null;
      return;
    }
    if (lastAutoPannedFocusIdRef.current === focusFileId) {
      return;
    }
    const node = layout.nodeById.get(focusFileId);
    if (!node) return;
    lastAutoPannedFocusIdRef.current = focusFileId;
    const { width, height } = viewportRef.current;
    const cam = cameraRef.current;
    const halfW = width / (2 * cam.zoom);
    const halfH = height / (2 * cam.zoom);
    const cx = node.x + node.width / 2;
    const cy = node.y + node.height / 2;
    const outOfView =
      cx < cam.x - halfW + 80 ||
      cx > cam.x + halfW - 80 ||
      cy < cam.y - halfH + 60 ||
      cy > cam.y + halfH - 60;
    if (outOfView) {
      targetCameraRef.current = { x: cx, y: cy, zoom: Math.max(cam.zoom, 0.85) };
      cameraSettledRef.current = false;
      wakeLoopRef.current();
    }
  }, [focusFileId, layout]);

  // ResizeObserver & 60 FPS Canvas2D render loop
  useEffect(() => {
    const container = containerRef.current;
    const canvas = canvasRef.current;
    if (!container || !canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    gridPatternCacheRef.current.pattern = null;

    const motionQuery =
      typeof window !== 'undefined' && typeof window.matchMedia === 'function'
        ? window.matchMedia('(prefers-reduced-motion: reduce)')
        : null;

    const syncCanvasSize = (entry?: ResizeObserverEntry) => {
      const box = entry ? entry.contentRect : container.getBoundingClientRect();
      if (box.width <= 0 || box.height <= 0) {
        return;
      }
      const cssW = Math.max(1, Math.floor(box.width));
      const cssH = Math.max(1, Math.floor(box.height));
      const dpr = clampCanvasDpr(cssW, cssH, window.devicePixelRatio || 1, MAX_CANVAS_BACKING_PX);
      viewportRef.current = { width: cssW, height: cssH, dpr };
      const backingW = Math.floor(cssW * dpr);
      const backingH = Math.floor(cssH * dpr);
      if (canvas.width !== backingW || canvas.height !== backingH) {
        canvas.width = backingW;
        canvas.height = backingH;
        canvas.style.width = `${cssW}px`;
        canvas.style.height = `${cssH}px`;
      }
      if (
        shouldInitialViewportRefit({
          hasMeasuredViewport: hasMeasuredViewportRef.current,
          boxWidth: box.width,
          boxHeight: box.height,
          nodeCount: layoutRef.current.nodes.length,
          userMovedCamera: userMovedCameraRef.current,
        })
      ) {
        const fit = computeFitCamera(layoutRef.current.bounds, cssW, cssH, 48);
        cameraRef.current = fit;
        targetCameraRef.current = fit;
        cameraSettledRef.current = true;
      }
      hasMeasuredViewportRef.current = true;
    };

    const drawFrame = (nowTs: number) => {
      const { width: cssW, height: cssH, dpr } = viewportRef.current;
      const dtSec = lastFrameTsRef.current > 0 ? (nowTs - lastFrameTsRef.current) / 1000 : 0.016;
      lastFrameTsRef.current = nowTs;

      const reducedMotion = motionQuery?.matches ?? false;
      if (!cameraSettledRef.current) {
        if (reducedMotion) {
          cameraRef.current = { ...targetCameraRef.current };
          velocityRef.current = { vx: 0, vy: 0, vZoom: 0 };
          cameraSettledRef.current = true;
        } else {
          const step = stepCameraSpring(
            cameraRef.current,
            velocityRef.current,
            targetCameraRef.current,
            dtSec
          );
          cameraRef.current = step.camera;
          velocityRef.current = step.velocity;
          cameraSettledRef.current = step.settled;
        }
      }

      if (!reducedMotion && particlesRef.current.length > 0) {
        advanceCometParticlesInPlace(particlesRef.current, dtSec);
      }

      const cam = cameraRef.current;
      const curLayout = layoutRef.current;
      const edgeHighlights = edgeHighlightsRef.current;
      const activeIds = activeNodeIdsRef.current;
      const hoveredId = hoveredIdRef.current;
      const curFocusId = focusIdRef.current;
      const nowMs = Date.now();

      // 1. Background
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.globalCompositeOperation = 'source-over';
      ctx.globalAlpha = 1;
      ctx.fillStyle = '#0B0D12';
      ctx.fillRect(0, 0, cssW, cssH);

      // Subtle adaptive coordinate dot grid in world space (cached CanvasPattern single fillRect)
      if (cam.zoom >= 0.32) {
        const gridStep = computeAdaptiveGridStep(cam.zoom, cssW, cssH);
        const tl = scratchTlRef.current;
        const br = scratchBrRef.current;
        screenToWorldInto(0, 0, cam, cssW, cssH, tl);
        screenToWorldInto(cssW, cssH, cam, cssW, cssH, br);

        const cache = gridPatternCacheRef.current;
        if (cache.step !== gridStep || !cache.pattern) {
          const tile = cache.tile ?? document.createElement('canvas');
          tile.width = gridStep;
          tile.height = gridStep;
          const tctx = tile.getContext('2d');
          if (tctx) {
            tctx.clearRect(0, 0, gridStep, gridStep);
            tctx.fillStyle = 'rgba(148, 163, 184, 0.12)';
            tctx.fillRect(0, 0, 1.5, 1.5);
            cache.tile = tile;
            cache.pattern = ctx.createPattern(tile, 'repeat');
            cache.step = gridStep;
          }
        }

        if (cache.pattern) {
          ctx.save();
          ctx.translate(cssW / 2, cssH / 2);
          ctx.scale(cam.zoom, cam.zoom);
          ctx.translate(-cam.x, -cam.y);
          ctx.fillStyle = cache.pattern;
          const startX = Math.floor(tl.x / gridStep) * gridStep;
          const endX = Math.ceil(br.x / gridStep) * gridStep;
          const startY = Math.floor(tl.y / gridStep) * gridStep;
          const endY = Math.ceil(br.y / gridStep) * gridStep;
          ctx.fillRect(startX, startY, endX - startX + gridStep, endY - startY + gridStep);
          ctx.restore();
        }
      }

      // World transform for scene rendering
      ctx.save();
      ctx.translate(cssW / 2, cssH / 2);
      ctx.scale(cam.zoom, cam.zoom);
      ctx.translate(-cam.x, -cam.y);

      // 2. Vertical Hub Spine Rail
      const spineRange = spineYRangeRef.current;
      if (spineRange && curLayout.spinePortYs.length > 0) {
        ctx.strokeStyle = 'rgba(45, 212, 191, 0.22)';
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(curLayout.spineLineX + 18, spineRange.minPortY);
        ctx.lineTo(curLayout.spineLineX + 18, spineRange.maxPortY);
        ctx.stroke();

        for (const py of curLayout.spinePortYs) {
          ctx.fillStyle = 'rgba(45, 212, 191, 0.5)';
          ctx.beginPath();
          ctx.arc(curLayout.spineLineX + 18, py, 3.2, 0, Math.PI * 2);
          ctx.fill();
        }
      }

      // 3. Base Dim Bezier Wires
      ctx.strokeStyle = 'rgba(148, 163, 184, 0.13)';
      ctx.lineWidth = 1.1;
      for (const edge of curLayout.edges) {
        if (edgeHighlights.has(edge.id)) continue;
        ctx.beginPath();
        ctx.moveTo(edge.p0.x, edge.p0.y);
        ctx.bezierCurveTo(edge.cp1.x, edge.cp1.y, edge.cp2.x, edge.cp2.y, edge.p1.x, edge.p1.y);
        ctx.stroke();
      }

      // 4. Additive Neon Active Wires & Comet Particles
      ctx.save();
      ctx.globalCompositeOperation = 'lighter';
      for (const edge of curLayout.edges) {
        const hi = edgeHighlights.get(edge.id);
        if (!hi) continue;
        // Soft outer halo stroke
        ctx.globalAlpha = hi.opacity * 0.24;
        ctx.strokeStyle = hi.color;
        ctx.lineWidth = hi.width + 3.4;
        ctx.beginPath();
        ctx.moveTo(edge.p0.x, edge.p0.y);
        ctx.bezierCurveTo(edge.cp1.x, edge.cp1.y, edge.cp2.x, edge.cp2.y, edge.p1.x, edge.p1.y);
        ctx.stroke();

        // Crisp core stroke
        ctx.globalAlpha = hi.opacity;
        ctx.lineWidth = hi.width;
        ctx.beginPath();
        ctx.moveTo(edge.p0.x, edge.p0.y);
        ctx.bezierCurveTo(edge.cp1.x, edge.cp1.y, edge.cp2.x, edge.cp2.y, edge.p1.x, edge.p1.y);
        ctx.stroke();
      }

      // Animated comet particles (layered alpha circles, zero shadowBlur for 60 FPS)
      if (!reducedMotion && particlesRef.current.length > 0) {
        const edgeById = edgeByIdRef.current;
        const pt = scratchPtRef.current;
        for (let i = 0; i < particlesRef.current.length; i += 1) {
          const p = particlesRef.current[i];
          if (p.delaySec > 0) continue;
          const edge = edgeById.get(p.edgeId);
          if (!edge) continue;

          // Tail samples
          for (let s = 3; s >= 1; s -= 1) {
            const tailT = p.t - (p.length * s) / 4;
            if (tailT < 0) continue;
            evalCubicBezierInto(edge.p0, edge.cp1, edge.cp2, edge.p1, tailT, pt);
            ctx.globalAlpha = (0.35 * (4 - s)) / 4;
            ctx.fillStyle = p.color;
            ctx.beginPath();
            ctx.arc(pt.x, pt.y, 2.2 - s * 0.3, 0, Math.PI * 2);
            ctx.fill();
          }

          // Comet head outer halo + bright core
          evalCubicBezierInto(edge.p0, edge.cp1, edge.cp2, edge.p1, p.t, pt);
          ctx.globalAlpha = 0.28;
          ctx.fillStyle = p.color;
          ctx.beginPath();
          ctx.arc(pt.x, pt.y, 6.5, 0, Math.PI * 2);
          ctx.fill();

          ctx.globalAlpha = 0.95;
          ctx.fillStyle = '#FFFFFF';
          ctx.beginPath();
          ctx.arc(pt.x, pt.y, 2.4, 0, Math.PI * 2);
          ctx.fill();
        }
      }
      ctx.restore();

      // 5. Viewport-culled Compact Telemetry Node Cards
      const visibleIndices = visibleIndicesRef.current;
      const visibleCount = collectVisibleNodeIndices(
        curLayout.nodes,
        cam,
        cssW,
        cssH,
        visibleIndices,
        48
      );
      for (let i = 0; i < visibleCount; i += 1) {
        const node = curLayout.nodes[visibleIndices[i]];
        const pal = FLOW_ROLE_PALETTES[node.role];
        const isFocused = node.id === curFocusId;
        const isHovered = node.id === hoveredId;
        const isHighlighted = activeIds.has(node.id);
        const pulse = livePulsesRef.current.get(node.id);
        const pulseAge = pulse !== undefined ? nowMs - pulse.ts : -1;
        const hasFreshPulse = pulseAge >= 0 && pulseAge <= LIVE_PULSE_TTL_MS;

        // Card container
        ctx.globalAlpha = !isHighlighted && activeIds.size > 2 && modeRef.current !== 'overview' ? 0.55 : 1;
        ctx.fillStyle = '#121622';
        ctx.strokeStyle = isFocused
          ? '#D97757'
          : hasFreshPulse
          ? '#4ADE80'
          : isHovered
          ? '#38BDF8'
          : 'rgba(148, 163, 184, 0.22)';
        ctx.lineWidth = isFocused || isHovered || hasFreshPulse ? 2 : 1;

        ctx.beginPath();
        ctx.roundRect(node.x, node.y, node.width, node.height, 6);
        ctx.fill();
        ctx.stroke();

        // Colored Header Strip
        ctx.fillStyle = pal.headerBg;
        ctx.beginPath();
        ctx.roundRect(node.x, node.y, node.width, 20, [6, 6, 0, 0]);
        ctx.fill();

        ctx.font = '600 10.5px ui-monospace, SFMono-Regular, Menlo, monospace';
        ctx.fillStyle = '#F8FAFC';
        ctx.textAlign = 'left';
        ctx.fillText(node.shortTitle, node.x + 8, node.y + 13.5);

        if (node.badgeLabel !== null && node.badgeColor !== null) {
          ctx.font = '700 8.5px ui-monospace, SFMono-Regular, Menlo, monospace';
          ctx.textAlign = 'right';
          ctx.fillStyle = node.badgeColor;
          ctx.fillText(node.badgeLabel, node.x + node.width - 8, node.y + 13);
        }

        // Sub-rows with mini meter bars
        ctx.textAlign = 'left';
        for (let rIdx = 0; rIdx < node.subRows.length; rIdx += 1) {
          const row = node.subRows[rIdx];
          const ry = node.y + 32 + rIdx * 16;
          ctx.font = '500 9.5px ui-monospace, SFMono-Regular, Menlo, monospace';
          ctx.fillStyle = '#94A3B8';
          ctx.fillText(row.label, node.x + 8, ry);

          const barX = node.x + 98;
          const barW = 74;
          ctx.fillStyle = 'rgba(148, 163, 184, 0.14)';
          ctx.fillRect(barX, ry - 6, barW, 4);
          ctx.fillStyle = row.color;
          ctx.fillRect(barX, ry - 6, Math.max(2, Math.round(barW * row.ratio)), 4);

          ctx.textAlign = 'right';
          ctx.fillStyle = '#E2E8F0';
          ctx.fillText(row.valueText, node.x + node.width - 8, ry);
          ctx.textAlign = 'left';
        }

        // Glowing Input & Output Port Dots
        ctx.fillStyle = pal.accentHex;
        ctx.beginPath();
        ctx.arc(node.inputPort.x, node.inputPort.y, 2.8, 0, Math.PI * 2);
        ctx.fill();
        ctx.beginPath();
        ctx.arc(node.outputPort.x, node.outputPort.y, 2.8, 0, Math.PI * 2);
        ctx.fill();
      }

      ctx.globalAlpha = 1;
      ctx.restore();
    };

    const tick = (ts: number) => {
      rafIdRef.current = null;
      drawFrame(ts);
      const nowMs = Date.now();
      let activeLiveCount = 0;
      for (const p of livePulsesRef.current.values()) {
        const age = nowMs - p.ts;
        if (age >= 0 && age <= LIVE_PULSE_TTL_MS) {
          activeLiveCount += 1;
        }
      }
      const keepRunning = shouldRunAnimationLoop({
        reducedMotion: motionQuery?.matches ?? false,
        cameraSettled: cameraSettledRef.current,
        particleCount: particlesRef.current.length,
        activeLivePulseCount: activeLiveCount,
        documentHidden: document.hidden,
        ambientPaused: motionPausedRef.current,
      });
      if (keepRunning) {
        rafIdRef.current = window.requestAnimationFrame(tick);
      }
    };

    const wakeLoop = () => {
      if (document.hidden) return;
      if (rafIdRef.current === null) {
        lastFrameTsRef.current = 0;
        rafIdRef.current = window.requestAnimationFrame(tick);
      }
    };
    wakeLoopRef.current = wakeLoop;

    const ro = new ResizeObserver((entries) => {
      syncCanvasSize(entries[0]);
      wakeLoop();
    });
    ro.observe(container);

    const onVisibility = () => {
      if (document.hidden) {
        if (rafIdRef.current !== null) {
          window.cancelAnimationFrame(rafIdRef.current);
          rafIdRef.current = null;
        }
      } else {
        wakeLoop();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    wakeLoop();

    return () => {
      ro.disconnect();
      document.removeEventListener('visibilitychange', onVisibility);
      if (rafIdRef.current !== null) {
        window.cancelAnimationFrame(rafIdRef.current);
        rafIdRef.current = null;
      }
    };
  }, []);

  const wm = PHASE_WATERMARK[mode];

  return (
    <div ref={containerRef} className="relative h-full w-full overflow-hidden bg-[#0B0D12]">
      <canvas
        ref={canvasRef}
        className="block h-full w-full cursor-grab active:cursor-grabbing"
        onPointerDown={(ev) => {
          ev.currentTarget.setPointerCapture(ev.pointerId);
          pointerDragRef.current = {
            active: true,
            moved: false,
            startX: ev.clientX,
            startY: ev.clientY,
            startCamX: cameraRef.current.x,
            startCamY: cameraRef.current.y,
          };
          if (!motionPausedRef.current) {
            wakeLoopRef.current();
          }
        }}
        onPointerMove={(ev) => {
          const rect = ev.currentTarget.getBoundingClientRect();
          const sx = ev.clientX - rect.left;
          const sy = ev.clientY - rect.top;

          if (pointerDragRef.current.active && (ev.buttons & 1) === 0) {
            pointerDragRef.current.active = false;
            if (ev.currentTarget.hasPointerCapture(ev.pointerId)) {
              ev.currentTarget.releasePointerCapture(ev.pointerId);
            }
          }

          if (pointerDragRef.current.active) {
            const dx = ev.clientX - pointerDragRef.current.startX;
            const dy = ev.clientY - pointerDragRef.current.startY;
            if (Math.abs(dx) > 3 || Math.abs(dy) > 3) {
              pointerDragRef.current.moved = true;
              userMovedCameraRef.current = true;
            }
            const zoom = cameraRef.current.zoom;
            const nextCam = {
              x: pointerDragRef.current.startCamX - dx / zoom,
              y: pointerDragRef.current.startCamY - dy / zoom,
              zoom,
            };
            cameraRef.current = nextCam;
            targetCameraRef.current = nextCam;
            cameraSettledRef.current = true;
            wakeLoopRef.current();
            return;
          }

          screenToWorldInto(
            sx,
            sy,
            cameraRef.current,
            rect.width,
            rect.height,
            scratchPtRef.current
          );
          const hit = hitTestFlowNode(
            scratchPtRef.current.x,
            scratchPtRef.current.y,
            layout.nodes
          );
          const nextId = hit ? hit.id : null;

          const clampedX = Math.min(sx + 14, Math.max(0, viewportRef.current.width - 240));
          const clampedY = Math.min(sy + 14, Math.max(0, viewportRef.current.height - 110));
          tooltipPosRef.current = { x: clampedX, y: clampedY };
          if (tooltipRef.current) {
            tooltipRef.current.style.transform = `translate3d(${clampedX}px, ${clampedY}px, 0)`;
          }

          if (nextId !== hoveredIdRef.current) {
            hoveredIdRef.current = nextId;
            setHoveredNode(hit);
            wakeLoopRef.current();
          }
        }}
        onPointerUp={(ev) => {
          const wasMoved = pointerDragRef.current.moved;
          pointerDragRef.current.active = false;
          if (ev.currentTarget.hasPointerCapture(ev.pointerId)) {
            ev.currentTarget.releasePointerCapture(ev.pointerId);
          }
          if (!wasMoved) {
            const rect = ev.currentTarget.getBoundingClientRect();
            const sx = ev.clientX - rect.left;
            const sy = ev.clientY - rect.top;
            screenToWorldInto(sx, sy, cameraRef.current, rect.width, rect.height, scratchPtRef.current);
            const hit = hitTestFlowNode(
              scratchPtRef.current.x,
              scratchPtRef.current.y,
              layout.nodes
            );
            if (hit) {
              onFocusFile(hit.id);
            }
          }
        }}
        onPointerCancel={(ev) => {
          pointerDragRef.current.active = false;
          pointerDragRef.current.moved = false;
          if (ev.currentTarget.hasPointerCapture(ev.pointerId)) {
            ev.currentTarget.releasePointerCapture(ev.pointerId);
          }
        }}
        onPointerLeave={() => {
          if (hoveredIdRef.current !== null) {
            hoveredIdRef.current = null;
            setHoveredNode(null);
            wakeLoopRef.current();
          }
        }}
        onDoubleClick={(ev) => {
          if (!onDrillDownToMicro) return;
          const rect = ev.currentTarget.getBoundingClientRect();
          const sx = ev.clientX - rect.left;
          const sy = ev.clientY - rect.top;
          screenToWorldInto(sx, sy, cameraRef.current, rect.width, rect.height, scratchPtRef.current);
          const hit = hitTestFlowNode(
            scratchPtRef.current.x,
            scratchPtRef.current.y,
            layout.nodes
          );
          if (hit) onDrillDownToMicro(hit.id);
        }}
        onWheel={(ev) => {
          if (ev.deltaY === 0) return;
          const rect = ev.currentTarget.getBoundingClientRect();
          const sx = ev.clientX - rect.left;
          const sy = ev.clientY - rect.top;
          userMovedCameraRef.current = true;
          const next = computeZoomAtCursor(
            cameraRef.current,
            sx,
            sy,
            rect.width,
            rect.height,
            ev.deltaY
          );
          cameraRef.current = next;
          targetCameraRef.current = next;
          cameraSettledRef.current = true;
          wakeLoopRef.current();
        }}
      />

      {/* Top-Left Mission-Control Phase Overlay */}
      <div className="pointer-events-none absolute left-4 top-3 select-none">
        <div className="font-mono-code flex items-baseline gap-2">
          <span className="text-lg font-bold" style={{ color: wm.color }}>
            {wm.code}
          </span>
          <span className="text-sm font-bold tracking-wider text-slate-100">{wm.title}</span>
        </div>
        <div className="font-mono-code text-[10.5px] text-slate-400">{wm.sub}</div>
      </div>

      {/* Hover Tooltip HUD */}
      {hoveredNode && (
        <div
          ref={tooltipRef}
          className="font-mono-code pointer-events-none absolute left-0 top-0 z-20 max-w-xs rounded-md border px-2.5 py-2 text-[10.5px] shadow-xl"
          style={{
            transform: `translate3d(${tooltipPosRef.current.x}px, ${tooltipPosRef.current.y}px, 0)`,
            background: 'rgba(11, 13, 18, 0.94)',
            borderColor: 'rgba(56, 189, 248, 0.4)',
            color: '#E2E8F0',
          }}
        >
          <div className="truncate font-semibold text-sky-300">{hoveredNode.file.relPath}</div>
          <div className="mt-1 flex flex-wrap gap-2 text-[10px] text-slate-400">
            <span>lang: {hoveredNode.file.language}</span>
            <span>in: {hoveredNode.file.usedByCount}</span>
            <span>out: {hoveredNode.file.importCount}</span>
            <span>sym: {hoveredNode.file.symbols.length}</span>
          </div>
          {(hoveredNode.isCycle || hoveredNode.file.isGodFile) && (
            <div className="mt-1 flex gap-1.5 text-[9.5px] font-bold">
              {hoveredNode.isCycle && <span className="text-red-400">[CYCLE SCC]</span>}
              {hoveredNode.file.isGodFile && <span className="text-amber-400">[GOD FILE]</span>}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
