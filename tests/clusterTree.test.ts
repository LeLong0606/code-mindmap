import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Edge, Node } from '@xyflow/react';
import {
  enforceMicroNodeCap,
  MAX_MICRO_NODES,
  shouldDefaultToMacroView,
  toG6ComboData,
} from '../src/utils/microGuard.ts';
import type { ClusterGraphPayload } from '../src/types.ts';

function makeFlowNode(id: number, deg: number): Node<{ file: { id: number; usedByCount: number; importCount: number } }> {
  return {
    id: String(id),
    position: { x: 0, y: 0 },
    data: {
      file: {
        id,
        usedByCount: deg,
        importCount: 1,
      },
    },
  };
}

test('P1-T1: shouldDefaultToMacroView triggers at >= 300 files (e.g. Soft_v3 2374)', () => {
  assert.equal(shouldDefaultToMacroView(299), false);
  assert.equal(shouldDefaultToMacroView(300), true);
  assert.equal(shouldDefaultToMacroView(2374), true);
  assert.equal(MAX_MICRO_NODES, 250);
});

test('P1-T2: enforceMicroNodeCap truncates deterministically, preserves focus, drops dangling edges', () => {
  const nodes = Array.from({ length: 300 }, (_, i) => makeFlowNode(i, i === 299 ? 0 : i));
  const edges: Edge[] = [
    { id: 'keep', source: '299', target: '298' },
    { id: 'drop', source: '299', target: '0' },
  ];

  const res = enforceMicroNodeCap(nodes, edges, 250, 299);
  assert.equal(res.truncated, true);
  assert.equal(res.nodes.length, 250);
  assert.ok(res.nodes.some((n) => n.id === '299'), 'Focus node must be preserved');
  assert.ok(!res.nodes.some((n) => n.id === '0'), 'Lowest-degree node should be trimmed');
  assert.equal(res.edges.length, 1);
  assert.equal(res.edges[0].id, 'keep');
});

test('P1-T3: toG6ComboData skips 1:1 depth-1 combos, creates multi-child combos, and filters self-loops', () => {
  const payload: ClusterGraphPayload = {
    totalFiles: 12,
    totalEdges: 5,
    clusters: [
      {
        id: 'cluster:DataAccess',
        label: 'DataAccess',
        path: 'DataAccess',
        fileCount: 3,
        symbolCount: 10,
        internalEdges: 0,
        externalImports: 0,
        externalUsedBy: 2,
        cycleCount: 0,
        godCount: 0,
        entryFileId: 0,
      },
      {
        id: 'cluster:UI/Forms',
        label: 'Forms',
        path: 'UI/Forms',
        fileCount: 5,
        symbolCount: 20,
        internalEdges: 2,
        externalImports: 3,
        externalUsedBy: 0,
        cycleCount: 0,
        godCount: 1,
        entryFileId: 1,
        x: 120,
        y: 45,
      },
      {
        id: 'cluster:UI/Controls',
        label: 'Controls',
        path: 'UI/Controls',
        fileCount: 4,
        symbolCount: 15,
        internalEdges: 1,
        externalImports: 2,
        externalUsedBy: 1,
        cycleCount: 2,
        godCount: 0,
        entryFileId: 3,
      },
    ],
    edges: [
      { fromCluster: 'cluster:UI/Forms', toCluster: 'cluster:DataAccess', weight: 3, hasCycle: false },
      { fromCluster: 'cluster:UI/Forms', toCluster: 'cluster:UI/Forms', weight: 9, hasCycle: false },
    ],
  };

  const g6 = toG6ComboData(payload);
  assert.equal(g6.combos.length, 1);
  assert.equal(g6.combos[0].id, 'combo:UI');
  assert.equal(g6.nodes[0].combo, undefined);
  assert.equal(g6.nodes[1].combo, 'combo:UI');
  assert.equal(g6.nodes[1].style.x, 120);
  assert.equal(g6.nodes.length, 3);
  assert.equal(g6.edges.length, 1);
  assert.ok(g6.nodes.every((n) => Number.isFinite(n.style.x) && Number.isFinite(n.style.y)));
});
