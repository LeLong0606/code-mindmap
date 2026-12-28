import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  advanceCometParticles,
  appendFlowLog,
  buildActiveSignals,
  clampCanvasDpr,
  computeFlowHudStats,
  computeModuleLoads,
  screenToWorld,
  stepCameraSpring,
  worldToScreen,
} from '../src/utils/neuralFlowEngine.ts';
import { layoutVerticalHubSpine, selectHighSignalSubset } from '../src/utils/neuralFlowLayout.ts';
import type { FileNodeInfo, ImpactEdgePayload, ImpactPayload, WorkspaceHealthPayload } from '../src/types.ts';

function makeFile(id: number, folder = 'Core', extra: Partial<FileNodeInfo> = {}): FileNodeInfo {
  return {
    id,
    relPath: `${folder}/Mod${id}.ts`,
    language: 'typescript',
    symbols: [],
    importCount: 2,
    usedByCount: 2,
    ...extra,
  };
}

test('NF-P2-T1: clampCanvasDpr respects 16,384 backing store cap', () => {
  const dpr = clampCanvasDpr(6000, 5000, 4);
  assert.ok(Math.floor(6000 * dpr) <= 16384);
  assert.ok(Math.floor(5000 * dpr) <= 16384);
  assert.ok(dpr > 0);
});

test('NF-P2-T2: screenToWorld and worldToScreen are exact inverses', () => {
  const cam = { x: 120, y: -45, zoom: 1.75 };
  const world = screenToWorld(412, 289, cam, 1280, 720);
  const back = worldToScreen(world.x, world.y, cam, 1280, 720);
  assert.ok(Math.abs(back.x - 412) < 1e-6);
  assert.ok(Math.abs(back.y - 289) < 1e-6);
});

test('NF-P2-T3: stepCameraSpring converges cleanly and clamps huge dt spikes', () => {
  let camera = { x: 0, y: 0, zoom: 1 };
  let velocity = { vx: 0, vy: 0, vZoom: 0 };
  const target = { x: 400, y: -200, zoom: 1.5 };

  // Large dt spike must clamp without exploding to NaN/Infinity
  const spiked = stepCameraSpring(camera, velocity, target, 5.0);
  assert.equal(Number.isFinite(spiked.camera.x), true);
  assert.equal(Number.isFinite(spiked.camera.zoom), true);

  let settled = false;
  for (let i = 0; i < 120; i += 1) {
    const res = stepCameraSpring(camera, velocity, target, 1 / 60);
    camera = res.camera;
    velocity = res.velocity;
    settled = res.settled;
  }
  assert.equal(settled, true);
  assert.ok(Math.abs(camera.x - 400) < 0.5);
  assert.ok(Math.abs(camera.y - -200) < 0.5);
});

test('NF-P2-T4: Impact Wave staggers comet particle delaySec hop-by-hop (depth 1 -> 2 -> 3)', () => {
  const nodes = [
    makeFile(0, 'Core', { usedByCount: 10 }),
    makeFile(1, 'Svc'),
    makeFile(2, 'API'),
    makeFile(3, 'UI'),
  ];
  const edges: ImpactEdgePayload[] = [
    { fromFile: 1, toFile: 0 },
    { fromFile: 2, toFile: 1 },
    { fromFile: 3, toFile: 2 },
  ];
  const graph = layoutVerticalHubSpine(selectHighSignalSubset({ nodes, edges, focusFileId: 0 }), 0);
  const impactPayload: ImpactPayload = {
    target: nodes[0],
    nodes: [
      { node: nodes[1], depth: 1 },
      { node: nodes[2], depth: 2 },
      { node: nodes[3], depth: 3 },
    ],
    edges,
    totalAffected: 3,
    byFolder: [{ folder: 'Svc', count: 1 }],
  };

  const { seedParticles } = buildActiveSignals({
    mode: 'impact',
    graph,
    focusFileId: 0,
    impactPayload,
    cycleGroups: [],
    livePulses: new Map(),
    nowMs: 1000,
  });

  const p1 = seedParticles.find((p) => p.edgeId === '1->0');
  const p2 = seedParticles.find((p) => p.edgeId === '2->1');
  const p3 = seedParticles.find((p) => p.edgeId === '3->2');
  assert.ok(p1 && p2 && p3);
  assert.equal(p1.delaySec, 0);
  assert.ok(p2.delaySec > p1.delaySec);
  assert.ok(p3.delaySec > p2.delaySec);
});

test('NF-P2-T5: Cycle Alert highlights intra-SCC edges only', () => {
  const nodes = [makeFile(1, 'A', { usedByCount: 10 }), makeFile(2, 'B'), makeFile(3, 'C')];
  const edges: ImpactEdgePayload[] = [
    { fromFile: 1, toFile: 2 },
    { fromFile: 2, toFile: 1 },
    { fromFile: 2, toFile: 3 },
  ];
  const graph = layoutVerticalHubSpine(
    selectHighSignalSubset({ nodes, edges, cycleGroups: [[1, 2]], focusFileId: 1 }),
    1
  );

  const { edgeHighlights } = buildActiveSignals({
    mode: 'cycle',
    graph,
    focusFileId: 1,
    impactPayload: null,
    cycleGroups: [[1, 2]],
    livePulses: new Map(),
    nowMs: 1000,
  });

  assert.equal(edgeHighlights.get('1->2')?.color, '#F87171');
  assert.equal(edgeHighlights.get('2->1')?.color, '#F87171');
  assert.equal(edgeHighlights.has('2->3'), false);
});

test('NF-P2-T6: Live Agent respects TTL expiry and appendFlowLog enforces ring buffer cap', () => {
  const nodes = [makeFile(1, 'A', { usedByCount: 8 }), makeFile(2, 'B')];
  const edges: ImpactEdgePayload[] = [{ fromFile: 1, toFile: 2 }];
  const graph = layoutVerticalHubSpine(selectHighSignalSubset({ nodes, edges, focusFileId: 1 }), 1);

  const livePulses = new Map([[1, { fileId: 1, action: 'edit', ts: 1000 }]]);
  const fresh = buildActiveSignals({
    mode: 'live',
    graph,
    focusFileId: 1,
    impactPayload: null,
    cycleGroups: [],
    livePulses,
    nowMs: 1500,
  });
  assert.equal(fresh.edgeHighlights.size, 1);

  const expired = buildActiveSignals({
    mode: 'live',
    graph,
    focusFileId: 1,
    impactPayload: null,
    cycleGroups: [],
    livePulses,
    nowMs: 4500,
  });
  assert.equal(expired.edgeHighlights.size, 0);

  let logs = [] as ReturnType<typeof appendFlowLog>;
  for (let i = 0; i < 120; i += 1) {
    logs = appendFlowLog(logs, {
      ts: i,
      tag: 'EDIT',
      message: `file-${i}.ts`,
      fileId: i,
      color: '#FBBF24',
    });
  }
  assert.equal(logs.length, 100);
  assert.equal(logs[logs.length - 1].fileId, 119);

  const stepped = advanceCometParticles(fresh.seedParticles, 0.25);
  assert.ok(stepped.every((p) => p.t >= 0 && p.t < 1));
});

test('NF-P2-T7: computeModuleLoads ranks top 9 folders and computeFlowHudStats extracts health/focus', () => {
  const nodes: FileNodeInfo[] = [];
  for (let i = 0; i < 20; i += 1) {
    nodes.push(
      makeFile(i, `Folder${i % 12}`, {
        importCount: (i % 5) + 1,
        usedByCount: i === 0 ? 30 : 2,
        isGodFile: i === 0,
      })
    );
  }
  const loads = computeModuleLoads(nodes, [[0, 12]], 9);
  assert.equal(loads.length, 9);
  assert.equal(loads[0].couplingRatio, 1);
  assert.ok(loads.every((m) => m.couplingRatio >= 0 && m.couplingRatio <= 1));

  const health: WorkspaceHealthPayload = {
    score: 74,
    totalFiles: 20,
    totalEdges: 40,
    cycleGroupsCount: 1,
    cycleFiles: [],
    godFiles: [],
    hubFiles: [],
    deadCodeFiles: [],
    syntaxWarningFiles: [],
  };
  const hud = computeFlowHudStats({
    totalFiles: 20,
    totalEdges: 40,
    activeCount: 20,
    health,
    cycleGroupsCount: 1,
    nodes,
    focusFileId: 0,
  });
  assert.equal(hud.healthScore, 74);
  assert.equal(hud.focusedFileLabel, '@Mod0.ts');
  assert.equal(hud.god, 1);
});
