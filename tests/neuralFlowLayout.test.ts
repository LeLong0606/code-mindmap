import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  SPINE_X,
  assignRoleColor,
  evalCubicBezier,
  hitTestFlowNode,
  layoutVerticalHubSpine,
  selectHighSignalSubset,
} from '../src/utils/neuralFlowLayout.ts';
import type { FileNodeInfo, ImpactEdgePayload } from '../src/types.ts';

function makeFile(
  id: number,
  overrides: Partial<FileNodeInfo> = {}
): FileNodeInfo {
  return {
    id,
    relPath: `src/Core/File${id}.cs`,
    language: 'csharp',
    symbols: [],
    importCount: 1,
    usedByCount: 1,
    isGodFile: false,
    ...overrides,
  };
}

test('NF-P1-T1: monolith 2,374-file scale cap preserves focus, hubs, and valid edges', () => {
  const nodes: FileNodeInfo[] = Array.from({ length: 2374 }, (_, id) =>
    makeFile(id, {
      relPath: id === 10 ? 'Core/SharedHub.cs' : `Mod${id % 20}/File${id}.cs`,
      usedByCount: id === 10 ? 80 : id % 3,
      importCount: id === 1999 ? 0 : 2,
    })
  );
  // Make focus 1999 have degree 0 while edges link other nodes
  nodes[1999].usedByCount = 0;
  const edges: ImpactEdgePayload[] = [];
  for (let i = 0; i < 6000; i += 1) {
    const fromFile = (i * 13) % 2374;
    const toFile = (i * 29 + 1) % 2374;
    if (fromFile === 1999 || toFile === 1999) continue;
    edges.push({ fromFile, toFile, symbolHint: i % 2 === 0 ? 'Call' : null });
  }

  const subset = selectHighSignalSubset({
    nodes,
    edges,
    focusFileId: 1999,
    maxNodes: 140,
  });

  assert.equal(subset.truncated, true);
  assert.equal(subset.nodes.length, 140);
  const keptIds = new Set(subset.nodes.map((n) => n.id));
  assert.equal(keptIds.has(1999), true);
  assert.equal(keptIds.has(10), true);
  for (const e of subset.edges) {
    assert.equal(keptIds.has(e.fromFile), true);
    assert.equal(keptIds.has(e.toFile), true);
    assert.notEqual(e.fromFile, e.toFile);
  }
});

test('NF-P1-T2: Vertical Hub Spine placement places hubs at col 0 with zero overlap', () => {
  const nodes: FileNodeInfo[] = [];
  for (let i = 0; i < 30; i += 1) {
    const folder = ['UI', 'Services', 'Data', 'Core'][i % 4];
    nodes.push(
      makeFile(i, {
        relPath: `${folder}/Node${i}.ts`,
        usedByCount: i < 4 ? 10 + i : 1,
        importCount: i < 4 ? 1 : 3,
      })
    );
  }
  const edges: ImpactEdgePayload[] = [];
  for (let i = 4; i < 30; i += 1) {
    edges.push({ fromFile: i % 4, toFile: i });
    if (i > 12) edges.push({ fromFile: i - 6, toFile: i });
  }

  const subset = selectHighSignalSubset({
    nodes,
    edges,
    focusFileId: 0,
  });
  const layout = layoutVerticalHubSpine(subset, 0);

  const spineNodes = layout.nodes.filter((n) => n.isSpineHub);
  assert.ok(spineNodes.length >= 4);
  for (const hub of spineNodes) {
    assert.equal(hub.col, 0);
    assert.equal(hub.x, SPINE_X);
  }

  const nonSpine = layout.nodes.filter((n) => !n.isSpineHub);
  assert.ok(nonSpine.length > 0);
  for (const node of nonSpine) {
    assert.ok(node.col >= 1);
    assert.ok(node.x > SPINE_X);
  }

  // Verify pairwise zero overlap across ALL nodes
  for (let i = 0; i < layout.nodes.length; i += 1) {
    const a = layout.nodes[i];
    for (let j = i + 1; j < layout.nodes.length; j += 1) {
      const b = layout.nodes[j];
      const overlapsX = a.x < b.x + b.width && a.x + a.width > b.x;
      const overlapsY = a.y < b.y + b.height && a.y + a.height > b.y;
      assert.equal(
        overlapsX && overlapsY,
        false,
        `Nodes ${a.id} and ${b.id} overlapped`
      );
    }
  }
});

test('NF-P1-T3: backward/cycle Bezier arcs off chord and evalCubicBezier matches endpoints', () => {
  const subset = selectHighSignalSubset({
    nodes: [
      makeFile(1, { relPath: 'Core/Hub.ts', usedByCount: 10, importCount: 1 }),
      makeFile(2, { relPath: 'UI/Page.ts', usedByCount: 1, importCount: 4 }),
    ],
    edges: [
      { fromFile: 1, toFile: 2 },
      { fromFile: 2, toFile: 1 },
    ],
    cycleGroups: [[1, 2]],
    focusFileId: 1,
  });
  const layout = layoutVerticalHubSpine(subset, 1);
  const backEdge = layout.edges.find((e) => e.p1.x <= e.p0.x);
  assert.ok(backEdge, 'Expected at least one backward cycle edge');

  const start = evalCubicBezier(backEdge.p0, backEdge.cp1, backEdge.cp2, backEdge.p1, 0);
  const end = evalCubicBezier(backEdge.p0, backEdge.cp1, backEdge.cp2, backEdge.p1, 1);
  const mid = evalCubicBezier(backEdge.p0, backEdge.cp1, backEdge.cp2, backEdge.p1, 0.5);

  assert.ok(Math.abs(start.x - backEdge.p0.x) < 1e-6);
  assert.ok(Math.abs(start.y - backEdge.p0.y) < 1e-6);
  assert.ok(Math.abs(end.x - backEdge.p1.x) < 1e-6);
  assert.ok(Math.abs(end.y - backEdge.p1.y) < 1e-6);
  const chordMidY = (backEdge.p0.y + backEdge.p1.y) / 2;
  assert.ok(Math.abs(mid.y - chordMidY) > 5);
});

test('NF-P1-T4: assignRoleColor prioritizes cycle > god > spine hub > deterministic folder role', () => {
  const cycleGod = makeFile(1, { isGodFile: true });
  assert.equal(assignRoleColor(cycleGod, true, true).role, 'red');

  const godOnly = makeFile(2, { isGodFile: true });
  assert.equal(assignRoleColor(godOnly, false, false).role, 'amber');

  const hubOnly = makeFile(3, { isGodFile: false });
  assert.equal(assignRoleColor(hubOnly, true, false).role, 'teal');

  const normal = makeFile(4, { relPath: 'UI/Button.tsx' });
  const pal = assignRoleColor(normal, false, false);
  assert.ok(['pink', 'blue', 'orange'].includes(pal.role));
});

test('NF-P1-T5: hitTestFlowNode hits interior and returns null in gaps', () => {
  const subset = selectHighSignalSubset({
    nodes: [
      makeFile(1, { usedByCount: 10 }),
      makeFile(2, { usedByCount: 10 }),
    ],
    edges: [],
    focusFileId: 1,
  });
  const layout = layoutVerticalHubSpine(subset, 1);
  const first = layout.nodes[0];
  const second = layout.nodes[1];

  const hit = hitTestFlowNode(first.x + 12, first.y + 12, layout.nodes);
  assert.equal(hit?.id, first.id);

  const gapY = (first.y + first.height + second.y) / 2;
  const miss = hitTestFlowNode(first.x + 12, gapY, layout.nodes);
  assert.equal(miss, null);
});

test('NF-P1-T6: empty graph and single node edge cases produce finite bounds', () => {
  const emptySub = selectHighSignalSubset({
    nodes: [],
    edges: [],
    focusFileId: null,
  });
  const emptyLayout = layoutVerticalHubSpine(emptySub, null);
  assert.equal(emptyLayout.nodes.length, 0);
  assert.equal(emptyLayout.edges.length, 0);
  assert.equal(Number.isFinite(emptyLayout.bounds.minX), true);

  const singleSub = selectHighSignalSubset({
    nodes: [makeFile(42)],
    edges: [{ fromFile: 42, toFile: 42 }],
    focusFileId: 42,
  });
  const singleLayout = layoutVerticalHubSpine(singleSub, 42);
  assert.equal(singleLayout.nodes.length, 1);
  assert.equal(singleLayout.edges.length, 0);
  assert.equal(singleLayout.nodes[0].col, 0);
});
