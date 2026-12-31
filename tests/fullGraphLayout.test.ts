import assert from 'node:assert/strict';
import { test } from 'node:test';
import { layoutLargeFullGraph, shouldUseFastFullGraphLayout } from '../src/utils/fullGraphLayout.ts';
import type { FileNodeInfo, ImpactEdgePayload } from '../src/types.ts';

function makeFile(id: number): FileNodeInfo {
  return {
    id,
    relPath: `src/file-${id}.ts`,
    language: 'typescript',
    symbols: [],
    importCount: 0,
    usedByCount: 0,
  };
}

test('selects the fast layout for large node or edge counts', () => {
  assert.equal(shouldUseFastFullGraphLayout(Array.from({ length: 1000 }, (_, i) => makeFile(i)), []), true);
  assert.equal(
    shouldUseFastFullGraphLayout(
      [makeFile(1)],
      Array.from({ length: 2500 }, (_, i) => ({ fromFile: i, toFile: i + 1 }))
    ),
    true
  );
  assert.equal(shouldUseFastFullGraphLayout([makeFile(1)], []), false);
});

test('places every file without overlap and keeps imports to the right of the focus', () => {
  const files = [makeFile(1), makeFile(2), makeFile(3), makeFile(4)];
  const edges: ImpactEdgePayload[] = [
    { fromFile: 1, toFile: 2 },
    { fromFile: 3, toFile: 1 },
  ];

  const { positions, edgeSections } = layoutLargeFullGraph(files, edges, () => 100, 1);

  assert.equal(positions.size, files.length);
  assert.deepEqual(positions.get('2'), { x: 426, y: 0 });
  assert.deepEqual(positions.get('3'), { x: -426, y: 0 });
  assert.deepEqual(positions.get('4'), { x: 0, y: 148 });
  assert.equal(edgeSections.size, 0);
});

test('lays out a dense graph using every file without routing every edge', () => {
  const files = Array.from({ length: 1800 }, (_, i) => makeFile(i));
  const edges: ImpactEdgePayload[] = [];
  for (let fromFile = 0; fromFile < files.length; fromFile += 1) {
    for (let offset = 1; offset <= 6 && fromFile + offset < files.length; offset += 1) {
      edges.push({ fromFile, toFile: fromFile + offset });
    }
  }

  assert.equal(shouldUseFastFullGraphLayout(files, edges), true);
  const result = layoutLargeFullGraph(files, edges, () => 180, 0);

  assert.equal(result.positions.size, files.length);
  assert.equal(result.edgeSections.size, 0);
  assert.ok([...result.positions.values()].every(({ x, y }) => Number.isFinite(x) && Number.isFinite(y)));
});

test('p5_subchunks_wide_layers_at_35_per_column', () => {
  const files = Array.from({ length: 105 }, (_, i) => makeFile(i + 1));
  const edges: ImpactEdgePayload[] = [];
  const { positions } = layoutLargeFullGraph(files, edges, () => 120, 1);

  assert.equal(positions.size, 105);
  const countsByX = new Map<number, number>();
  for (const pos of positions.values()) {
    countsByX.set(pos.x, (countsByX.get(pos.x) ?? 0) + 1);
  }
  assert.ok(countsByX.size >= 3, `expected at least 3 X-columns, got ${countsByX.size}`);
  for (const [x, count] of countsByX) {
    assert.ok(count <= 35, `column x=${x} has ${count} nodes (>35)`);
  }

  // Also verify star graph with 105 leaves in one BFS layer
  const starFiles = Array.from({ length: 106 }, (_, i) => makeFile(i + 1));
  const starEdges: ImpactEdgePayload[] = Array.from({ length: 105 }, (_, i) => ({
    fromFile: 1,
    toFile: i + 2,
  }));
  const starResult = layoutLargeFullGraph(starFiles, starEdges, () => 120, 1);
  assert.equal(starResult.positions.size, 106);
  const starCountsByX = new Map<number, number>();
  for (const pos of starResult.positions.values()) {
    starCountsByX.set(pos.x, (starCountsByX.get(pos.x) ?? 0) + 1);
  }
  for (const [x, count] of starCountsByX) {
    assert.ok(count <= 35, `star column x=${x} has ${count} nodes (>35)`);
  }
});
