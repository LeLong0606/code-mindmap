import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import type { FileNodeInfo } from '../src/types.ts';
import {
  collectVisibleNodeIndices,
  computeAdaptiveGridStep,
  computeVisibleNodeIds,
  computeZoomAtCursor,
  screenToWorldInto,
  shouldAutoFitFlowCamera,
  shouldInitialViewportRefit,
  shouldRunAnimationLoop,
} from '../src/utils/neuralFlowCanvasHelpers.ts';
import {
  advanceCometParticlesInPlace,
  buildActiveSignals,
  screenToWorld,
  type CometParticle,
  type LivePulseEntry,
} from '../src/utils/neuralFlowEngine.ts';
import {
  evalCubicBezier,
  evalCubicBezierInto,
  layoutVerticalHubSpine,
  selectHighSignalSubset,
} from '../src/utils/neuralFlowLayout.ts';

test('p4_live_pulse_does_not_change_flow_layout_or_reset_camera', () => {
  // Initial mount / workspace switch with nodes triggers auto-fit
  assert.equal(
    shouldAutoFitFlowCamera({
      nodeCount: 24,
      workspaceKey: 'D:/repo-a',
      fittedWorkspaceKey: null,
      fitRequestNonce: 0,
      lastFitRequestNonce: 0,
    }),
    true
  );

  // Subsequent layout identity updates on the same workspace (e.g. live pulse or mode change) must NOT reset camera
  assert.equal(
    shouldAutoFitFlowCamera({
      nodeCount: 24,
      workspaceKey: 'D:/repo-a',
      fittedWorkspaceKey: 'D:/repo-a',
      fitRequestNonce: 0,
      lastFitRequestNonce: 0,
    }),
    false
  );

  // Explicit user Fit button press increments fitRequestNonce -> triggers camera fit
  assert.equal(
    shouldAutoFitFlowCamera({
      nodeCount: 24,
      workspaceKey: 'D:/repo-a',
      fittedWorkspaceKey: 'D:/repo-a',
      fitRequestNonce: 1,
      lastFitRequestNonce: 0,
    }),
    true
  );

  // Same nonce after fit completed does NOT re-trigger
  assert.equal(
    shouldAutoFitFlowCamera({
      nodeCount: 24,
      workspaceKey: 'D:/repo-a',
      fittedWorkspaceKey: 'D:/repo-a',
      fitRequestNonce: 1,
      lastFitRequestNonce: 1,
    }),
    false
  );

  // Switching workspace resets camera even when fitRequestNonce stays 0 (or non-zero)
  assert.equal(
    shouldAutoFitFlowCamera({
      nodeCount: 12,
      workspaceKey: 'D:/repo-b',
      fittedWorkspaceKey: 'D:/repo-a',
      fitRequestNonce: 1,
      lastFitRequestNonce: 1,
    }),
    true
  );

  // Empty graph never fits
  assert.equal(
    shouldAutoFitFlowCamera({
      nodeCount: 0,
      workspaceKey: 'D:/repo-b',
      fittedWorkspaceKey: null,
      fitRequestNonce: 1,
      lastFitRequestNonce: 0,
    }),
    false
  );
});

test('p4_advance_comet_particles_in_place_zero_clone', () => {
  const p0: CometParticle = {
    edgeId: '1->2',
    t: 0.25,
    speed: 0.5,
    color: '#38BDF8',
    length: 0.14,
    delaySec: 0,
  };
  const p1: CometParticle = {
    edgeId: '2->3',
    t: 0.1,
    speed: 0.8,
    color: '#FB923C',
    length: 0.16,
    delaySec: 0.01,
  };
  const particles = [p0, p1];

  const ret = advanceCometParticlesInPlace(particles, 0.02);
  assert.equal(ret, particles);
  assert.equal(ret[0], p0);
  assert.equal(ret[1], p1);
  assert.ok(Math.abs(p0.t - 0.26) < 1e-6);
  assert.equal(p1.delaySec, 0);
  assert.ok(Math.abs(p1.t - 0.108) < 1e-6);
});

test('p4_idle_overview_pauses_loop_when_hidden_or_settled', () => {
  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: false,
      particleCount: 36,
      activeLivePulseCount: 2,
      documentHidden: true,
      ambientPaused: false,
    }),
    false
  );

  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: true,
      particleCount: 36,
      activeLivePulseCount: 0,
      documentHidden: false,
      ambientPaused: true,
    }),
    false
  );

  // Camera spring still runs when unsettled even if ambient settled
  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: false,
      particleCount: 36,
      activeLivePulseCount: 0,
      documentHidden: false,
      ambientPaused: true,
    }),
    true
  );

  // Active live pulses wake loop even if ambient paused
  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: true,
      particleCount: 36,
      activeLivePulseCount: 1,
      documentHidden: false,
      ambientPaused: true,
    }),
    true
  );
});

test('p4_adaptive_dot_grid_bounds_draw_count', () => {
  const scenarios = [
    { zoom: 1.0, cssW: 1280, cssH: 720 },
    { zoom: 0.5, cssW: 1920, cssH: 1080 },
    { zoom: 0.32, cssW: 2560, cssH: 1440 },
    { zoom: 0.18, cssW: 3840, cssH: 2160 },
  ];

  for (const { zoom, cssW, cssH } of scenarios) {
    const step = computeAdaptiveGridStep(zoom, cssW, cssH);
    assert.ok(step >= 36);
    assert.equal(step % 36, 0);
    const cols = Math.ceil(cssW / (step * zoom)) + 1;
    const rows = Math.ceil(cssH / (step * zoom)) + 1;
    assert.ok(cols * rows <= 2500, `Expected <= 2500 dots for zoom=${zoom}, got ${cols * rows}`);
  }
});

test('p1_flow_overview_never_auto_pauses_after_idle_when_visible', () => {
  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: true,
      particleCount: 36,
      activeLivePulseCount: 0,
      documentHidden: false,
      ambientPaused: false,
    }),
    true
  );

  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: true,
      cameraSettled: true,
      particleCount: 36,
      activeLivePulseCount: 0,
      documentHidden: false,
      ambientPaused: false,
    }),
    false
  );

  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: true,
      particleCount: 36,
      activeLivePulseCount: 0,
      documentHidden: true,
      ambientPaused: false,
    }),
    false
  );

  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: true,
      particleCount: 36,
      activeLivePulseCount: 0,
      documentHidden: false,
      ambientPaused: true,
    }),
    false
  );
});

test('p1_neural_flow_canvas_has_no_silent_idle_timeout', () => {
  const canvasSrc = readFileSync(
    new URL('../src/components/NeuralFlowCanvas.tsx', import.meta.url),
    'utf8'
  );
  assert.ok(!canvasSrc.includes('OVERVIEW_AMBIENT_IDLE_MS'));
  assert.ok(canvasSrc.includes('motionPaused'));

  const hudSrc = readFileSync(
    new URL('../src/components/FlowHudBar.tsx', import.meta.url),
    'utf8'
  );
  assert.ok(hudSrc.includes('onToggleMotionPaused'));
  assert.ok(hudSrc.includes("'Pause'") || hudSrc.includes('Pause'));
  assert.ok(hudSrc.includes("'Play'") || hudSrc.includes('Play'));
});

test('p2_initial_viewport_refit_ignores_zero_size_and_works_with_nonzero_fit_nonce', () => {
  assert.equal(
    shouldInitialViewportRefit({
      hasMeasuredViewport: false,
      boxWidth: 0,
      boxHeight: 540,
      nodeCount: 24,
      userMovedCamera: false,
    }),
    false
  );
  assert.equal(
    shouldInitialViewportRefit({
      hasMeasuredViewport: false,
      boxWidth: 960,
      boxHeight: 0,
      nodeCount: 24,
      userMovedCamera: false,
    }),
    false
  );
  assert.equal(
    shouldInitialViewportRefit({
      hasMeasuredViewport: false,
      boxWidth: 1280,
      boxHeight: 720,
      nodeCount: 24,
      userMovedCamera: false,
    }),
    true
  );
  assert.equal(
    shouldInitialViewportRefit({
      hasMeasuredViewport: true,
      boxWidth: 1280,
      boxHeight: 720,
      nodeCount: 24,
      userMovedCamera: false,
    }),
    false
  );
  assert.equal(
    shouldInitialViewportRefit({
      hasMeasuredViewport: false,
      boxWidth: 1280,
      boxHeight: 720,
      nodeCount: 0,
      userMovedCamera: false,
    }),
    false
  );
  assert.equal(
    shouldInitialViewportRefit({
      hasMeasuredViewport: false,
      boxWidth: 1280,
      boxHeight: 720,
      nodeCount: 24,
      userMovedCamera: true,
    }),
    false
  );
});

function makePerfFile(
  id: number,
  relPath: string,
  overrides: Partial<FileNodeInfo> = {}
): FileNodeInfo {
  return {
    id,
    relPath,
    language: 'typescript',
    symbols: [],
    importCount: 1,
    usedByCount: 1,
    isGodFile: false,
    ...overrides,
  };
}

test('p3_zero_alloc_bezier_and_visible_index_reuse_buffers', () => {
  const p0 = { x: 10, y: 20 };
  const cp1 = { x: 120, y: -40 };
  const cp2 = { x: 240, y: 180 };
  const p1 = { x: 350, y: 90 };
  const ptOut = { x: 0, y: 0 };

  for (const t of [0, 0.25, 0.5, 0.75, 1]) {
    const ret = evalCubicBezierInto(p0, cp1, cp2, p1, t, ptOut);
    assert.equal(ret, undefined);
    const expected = evalCubicBezier(p0, cp1, cp2, p1, t);
    assert.ok(Math.abs(ptOut.x - expected.x) < 1e-9);
    assert.ok(Math.abs(ptOut.y - expected.y) < 1e-9);
  }

  const cam = { x: 145, y: -60, zoom: 0.75 };
  const worldOut = { x: 0, y: 0 };
  for (const [sx, sy] of [
    [0, 0],
    [640, 360],
    [1280, 720],
  ]) {
    const ret = screenToWorldInto(sx, sy, cam, 1280, 720, worldOut);
    assert.equal(ret, undefined);
    const expected = screenToWorld(sx, sy, cam, 1280, 720);
    assert.ok(Math.abs(worldOut.x - expected.x) < 1e-9);
    assert.ok(Math.abs(worldOut.y - expected.y) < 1e-9);
  }

  const nodes = Array.from({ length: 48 }, (_, i) =>
    makePerfFile(i, `Mod${i % 4}/File${i}.ts`, { usedByCount: i < 4 ? 10 : 1 })
  );
  const graph = layoutVerticalHubSpine(
    selectHighSignalSubset({ nodes, edges: [], focusFileId: 0 }),
    0
  );

  const outIndices = [999, 888, 777];
  const visibleCount = collectVisibleNodeIndices(
    graph.nodes,
    { x: 0, y: 0, zoom: 1 },
    400,
    240,
    outIndices,
    20
  );
  assert.equal(outIndices.length, visibleCount);
  assert.ok(visibleCount > 0);
  const expectedSet = computeVisibleNodeIds(graph.nodes, { x: 0, y: 0, zoom: 1 }, 400, 240, 20);
  const actualSet = new Set(outIndices.map((idx) => graph.nodes[idx].id));
  assert.deepEqual(actualSet, expectedSet);

  // Reuse same array reference when nothing is visible
  const emptyCount = collectVisibleNodeIndices(
    graph.nodes,
    { x: 100_000, y: 100_000, zoom: 1 },
    400,
    240,
    outIndices,
    20
  );
  assert.equal(emptyCount, 0);
  assert.equal(outIndices.length, 0);
});

test('p3_flow_layout_precomputes_card_display_without_frame_split', () => {
  const files: FileNodeInfo[] = [
    makePerfFile(1, 'src/Services/VeryLongOrderValidationServiceName.ts', {
      usedByCount: 12,
      isGodFile: true,
    }),
    makePerfFile(2, 'src/Core/GodManager.ts', {
      usedByCount: 1,
      isGodFile: true,
    }),
    makePerfFile(3, 'src/Core/HubRouter.ts', {
      usedByCount: 10,
      isGodFile: false,
    }),
    makePerfFile(4, 'src/UI/Button.tsx', {
      usedByCount: 1,
      importCount: 2,
      isGodFile: false,
    }),
  ];
  const subset = selectHighSignalSubset({
    nodes: files,
    edges: [
      { fromFile: 1, toFile: 2 },
      { fromFile: 2, toFile: 1 },
      { fromFile: 3, toFile: 4 },
    ],
    cycleGroups: [[1, 2]],
    focusFileId: 1,
  });
  const graph = layoutVerticalHubSpine(subset, 1);

  const n1 = graph.nodeById.get(1);
  assert.ok(n1);
  assert.ok(n1.shortTitle.length <= 24);
  assert.ok(n1.shortTitle.endsWith('...'));
  assert.equal(n1.badgeLabel, 'CYCLE');
  assert.equal(n1.badgeColor, '#FECACA');

  const n2 = graph.nodeById.get(2);
  assert.ok(n2);
  assert.equal(n2.shortTitle, 'GodManager.ts');
  assert.equal(n2.badgeLabel, 'CYCLE');
  assert.equal(n2.badgeColor, '#FECACA');

  // Non-cycle god file gets GOD badge (use 4+ nodes so <=3 hub fallback does not promote normal node)
  const godOnlySubset = selectHighSignalSubset({
    nodes: [files[1], files[2], files[3], makePerfFile(5, 'src/UI/Input.tsx')],
    edges: [{ fromFile: 3, toFile: 4 }],
    focusFileId: 3,
  });
  const godGraph = layoutVerticalHubSpine(godOnlySubset, 3);
  const godNode = godGraph.nodeById.get(2);
  assert.ok(godNode);
  assert.equal(godNode.badgeLabel, 'GOD');
  assert.equal(godNode.badgeColor, '#FEF08A');

  const hubNode = godGraph.nodeById.get(3);
  assert.ok(hubNode);
  assert.equal(hubNode.badgeLabel, 'HUB');
  assert.equal(hubNode.badgeColor, '#CCFBF1');

  const normalNode = godGraph.nodeById.get(4);
  assert.ok(normalNode);
  assert.equal(normalNode.shortTitle, 'Button.tsx');
  assert.equal(normalNode.badgeLabel, null);
  assert.equal(normalNode.badgeColor, null);

  const canvasSrc = readFileSync(
    new URL('../src/components/NeuralFlowCanvas.tsx', import.meta.url),
    'utf8'
  );
  assert.ok(canvasSrc.includes('collectVisibleNodeIndices'));
  assert.ok(canvasSrc.includes('evalCubicBezierInto'));
  assert.ok(canvasSrc.includes('screenToWorldInto'));
  assert.ok(canvasSrc.includes('createPattern'));
  assert.ok(!canvasSrc.includes('formatNodeCardDisplay'));
  assert.ok(!canvasSrc.includes('computeVisibleNodeIds'));
  assert.ok(!canvasSrc.includes('evalCubicBezier('));
});

test('l8_compute_zoom_at_cursor_returns_unchanged_camera_on_zero_delta', () => {
  const cam = { x: 120, y: -45, zoom: 1.15 };
  const sameZero = computeZoomAtCursor(cam, 400, 300, 1280, 720, 0);
  assert.equal(sameZero, cam);

  const sameNaN = computeZoomAtCursor(cam, 400, 300, 1280, 720, Number.NaN);
  assert.equal(sameNaN, cam);

  const zoomedIn = computeZoomAtCursor(cam, 400, 300, 1280, 720, -120);
  assert.notEqual(zoomedIn, cam);
  assert.ok(zoomedIn.zoom > cam.zoom);

  const zoomedOut = computeZoomAtCursor(cam, 400, 300, 1280, 720, 120);
  assert.notEqual(zoomedOut, cam);
  assert.ok(zoomedOut.zoom < cam.zoom);
});

test('m14_non_live_modes_remain_independent_of_live_pulses', () => {
  const files: FileNodeInfo[] = [
    makePerfFile(1, 'src/a.ts', { usedByCount: 8 }),
    makePerfFile(2, 'src/b.ts', { usedByCount: 2 }),
    makePerfFile(3, 'src/c.ts', { usedByCount: 1 }),
  ];
  const subset = selectHighSignalSubset({
    nodes: files,
    edges: [
      { fromFile: 1, toFile: 2 },
      { fromFile: 2, toFile: 3 },
      { fromFile: 3, toFile: 2 },
    ],
    cycleGroups: [[2, 3]],
    focusFileId: 1,
  });
  const graph = layoutVerticalHubSpine(subset, 1);

  const emptyPulses = new Map<number, LivePulseEntry>();
  const activePulses = new Map<number, LivePulseEntry>([
    [1, { fileId: 1, action: 'edit', ts: 1000 }],
    [2, { fileId: 2, action: 'create', ts: 1000 }],
  ]);

  for (const mode of ['overview', 'impact', 'cycle'] as const) {
    const baseSignals = buildActiveSignals({
      mode,
      graph,
      focusFileId: 1,
      impactPayload: {
        target: files[0],
        nodes: [{ node: files[1], depth: 1 }],
        totalAffected: 1,
      },
      cycleGroups: [[2, 3]],
      livePulses: emptyPulses,
      nowMs: 1200,
    });
    const pulsedSignals = buildActiveSignals({
      mode,
      graph,
      focusFileId: 1,
      impactPayload: {
        target: files[0],
        nodes: [{ node: files[1], depth: 1 }],
        totalAffected: 1,
      },
      cycleGroups: [[2, 3]],
      livePulses: activePulses,
      nowMs: 1200,
    });

    assert.deepEqual(pulsedSignals.edgeHighlights, baseSignals.edgeHighlights);
    assert.deepEqual(pulsedSignals.seedParticles, baseSignals.seedParticles);
    assert.deepEqual(pulsedSignals.activeNodeIds, baseSignals.activeNodeIds);
  }

  const canvasSrc = readFileSync(
    new URL('../src/components/NeuralFlowCanvas.tsx', import.meta.url),
    'utf8'
  );
  assert.ok(canvasSrc.includes('EMPTY_LIVE_PULSES'));
  assert.ok(canvasSrc.includes("mode === 'live' ? livePulses : EMPTY_LIVE_PULSES"));
  assert.ok(canvasSrc.includes('lastAutoPannedFocusIdRef'));
  assert.ok(canvasSrc.includes('onPointerCancel'));
  assert.ok(canvasSrc.includes('(ev.buttons & 1) === 0'));
  assert.ok(canvasSrc.includes('if (ev.deltaY === 0) return;'));
  assert.ok(!canvasSrc.includes('cachedLayoutRef'));
});
