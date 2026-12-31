import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import {
  computeAdaptiveGridStep,
  shouldAutoFitFlowCamera,
  shouldInitialViewportRefit,
  shouldRunAnimationLoop,
} from '../src/utils/neuralFlowCanvasHelpers.ts';
import {
  advanceCometParticlesInPlace,
  type CometParticle,
} from '../src/utils/neuralFlowEngine.ts';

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
