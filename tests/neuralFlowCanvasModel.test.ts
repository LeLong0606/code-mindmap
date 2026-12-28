import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  computeVisibleNodeIds,
  computeZoomAtCursor,
  formatNodeCardDisplay,
  shouldRunAnimationLoop,
} from '../src/utils/neuralFlowCanvasHelpers.ts';
import { screenToWorld } from '../src/utils/neuralFlowEngine.ts';
import { layoutVerticalHubSpine, selectHighSignalSubset } from '../src/utils/neuralFlowLayout.ts';
import type { FileNodeInfo } from '../src/types.ts';

function makeFile(id: number, relPath: string, extra: Partial<FileNodeInfo> = {}): FileNodeInfo {
  return {
    id,
    relPath,
    language: 'csharp',
    symbols: [],
    importCount: 1,
    usedByCount: 1,
    ...extra,
  };
}

test('NF-P3-T1: computeVisibleNodeIds viewport culling keeps only intersecting cards', () => {
  const nodes = Array.from({ length: 60 }, (_, i) =>
    makeFile(i, `Mod${i % 4}/File${i}.cs`, { usedByCount: i < 4 ? 10 : 1 })
  );
  const graph = layoutVerticalHubSpine(selectHighSignalSubset({ nodes, edges: [], focusFileId: 0 }), 0);

  const visible = computeVisibleNodeIds(
    graph.nodes,
    { x: 0, y: 0, zoom: 1 },
    400,
    240,
    20
  );
  assert.ok(visible.size > 0);
  assert.ok(visible.size < graph.nodes.length);

  for (const n of graph.nodes) {
    const inHoriz = n.x + n.width >= -220 && n.x <= 220;
    const inVert = n.y + n.height >= -140 && n.y <= 140;
    assert.equal(visible.has(n.id), inHoriz && inVert);
  }
});

test('NF-P3-T2: computeZoomAtCursor preserves world coordinates under cursor', () => {
  const cam = { x: 0, y: 0, zoom: 1 };
  const viewportW = 1200;
  const viewportH = 800;
  const before = screenToWorld(300, 200, cam, viewportW, viewportH);

  const nextCam = computeZoomAtCursor(cam, 300, 200, viewportW, viewportH, -120);
  const after = screenToWorld(300, 200, nextCam, viewportW, viewportH);

  assert.ok(nextCam.zoom > cam.zoom);
  assert.ok(Math.abs(before.x - after.x) < 1e-5);
  assert.ok(Math.abs(before.y - after.y) < 1e-5);
});

test('NF-P3-T3: shouldRunAnimationLoop stops when reducedMotion or idle/settled', () => {
  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: true,
      cameraSettled: false,
      particleCount: 25,
      activeLivePulseCount: 2,
      documentHidden: false,
    }),
    false
  );
  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: true,
      particleCount: 0,
      activeLivePulseCount: 0,
      documentHidden: false,
    }),
    false
  );
  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: false,
      particleCount: 0,
      activeLivePulseCount: 0,
      documentHidden: false,
    }),
    true
  );
  assert.equal(
    shouldRunAnimationLoop({
      reducedMotion: false,
      cameraSettled: true,
      particleCount: 10,
      activeLivePulseCount: 0,
      documentHidden: true,
    }),
    false
  );
});

test('NF-P3-T4: formatNodeCardDisplay truncates basename and emits English CYCLE/GOD badges', () => {
  const file = makeFile(1, 'src/Services/Orders/OrderValidationServiceExtendedImplementation.cs', {
    isGodFile: true,
  });
  const display = formatNodeCardDisplay(file, true, false);
  assert.ok(display.shortTitle.length <= 24);
  assert.equal(display.badges.includes('CYCLE'), true);
  assert.equal(display.badges.includes('GOD'), true);
});
