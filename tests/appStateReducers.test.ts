import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import {
  appendCappedTrailEdge,
  appendCappedTrailStep,
  buildMountedNodeIds,
  computeEarliestPulseExpiryDelay,
  filterMountedTrailEdges,
  isCurrentRequestSeq,
  pruneExpiredPulseState,
  pruneExpiredPulseTs,
  rebalanceAllColumns,
  shouldFetchPreview,
  type RebalanceableNode,
} from '../src/utils/canvasStateHelpers.ts';
import type { FlowLogEntry } from '../src/utils/neuralFlowEngine.ts';
import { RingBuffer, coalesceLiveEventBatch } from '../src/utils/ringBuffer.ts';
import type { FileNodeInfo, LiveEventWithId, TrailStep } from '../src/types.ts';

const ROOT = path.resolve(import.meta.dirname, '..');

function makeFile(id: number, symbolsCount = 2): FileNodeInfo {
  const symbols = Array.from({ length: symbolsCount }, (_, i) => ({
    name: `Sym${i}`,
    kind: 'method',
    lineStart: i * 10 + 1,
    lineEnd: i * 10 + 5,
  }));
  return {
    id,
    relPath: `src/File${id}.ts`,
    language: 'typescript',
    symbols,
    importCount: 1,
    usedByCount: 1,
  };
}

function makeRebalanceNode(
  id: number,
  col: number,
  y: number,
  symbolsCount: number,
  isFocus = false,
  measuredHeight?: number
): RebalanceableNode {
  return {
    id: String(id),
    position: { x: col * 440, y },
    measured: measuredHeight !== undefined ? { height: measuredHeight } : undefined,
    data: {
      file: makeFile(id, symbolsCount),
      isFocus,
      showAllSymbols: false,
    },
  };
}

test('p4_trail_edges_capped_at_50', () => {
  type EdgeLike = { id: string; source: string; target: string };
  let edges: EdgeLike[] = [
    { id: 'dep-1-2', source: '1', target: '2' },
    { id: 'dep-2-3', source: '2', target: '3' },
  ];
  let trail: TrailStep[] = [];

  for (let i = 1; i <= 75; i += 1) {
    const step: TrailStep = {
      seq: i,
      fileId: i,
      relPath: `src/File${i}.ts`,
      action: 'edit',
    };
    const res = appendCappedTrailStep(trail, step, 50);
    trail = res.trail;
    if (i > 1) {
      edges = appendCappedTrailEdge(
        edges,
        {
          id: `trail-${i - 1}-${i}-${i}`,
          source: String(i - 1),
          target: String(i),
        },
        50
      );
    }
  }

  assert.equal(trail.length, 50);
  assert.equal(trail[0].seq, 26);
  assert.equal(trail[49].seq, 75);

  const nonTrailEdges = edges.filter((e) => !e.id.startsWith('trail-'));
  const trailEdges = edges.filter((e) => e.id.startsWith('trail-'));
  assert.equal(nonTrailEdges.length, 2);
  assert.ok(trailEdges.length <= 50);
  assert.equal(trailEdges.length, 50);
  assert.equal(trailEdges[0].id, 'trail-25-26-26');
  assert.equal(trailEdges[49].id, 'trail-74-75-75');
});

test('p4_flow_pulse_ts_prunes_expired_entries', () => {
  const input: Record<number, number> = {
    1: 1000,
    2: 2500,
    3: 4000,
    4: 5000,
  };
  const pruned = pruneExpiredPulseTs(input, 5500, 2800);
  assert.deepEqual(pruned, {
    3: 4000,
    4: 5000,
  });
});

test('p4_rebalance_all_columns_single_pass_matches_positions', () => {
  const COL_SPACING = 440;
  const NODE_GAP_Y = 36;

  function estimateHeight(n: RebalanceableNode): number {
    const file = n.data.file;
    const shownSyms = n.data.showAllSymbols
      ? file.symbols.length
      : Math.min(file.symbols.length, n.data.isFocus ? 6 : 3);
    const footerH = file.usedByCount > 0 || file.importCount > 0 ? 32 : 0;
    const est =
      shownSyms === 0
        ? 92 + footerH
        : 104 +
          (n.data.showAllSymbols && file.symbols.length > 10
            ? Math.min(320, Math.ceil(shownSyms / 2) * 30)
            : Math.ceil(shownSyms / 2) * 30) +
          footerH;
    return Math.max(n.measured?.height ?? 0, est);
  }

  function multiPassReference(nodes: RebalanceableNode[]): RebalanceableNode[] {
    const cols = new Set<number>();
    for (const n of nodes) cols.add(Math.round(n.position.x / COL_SPACING));
    let result = nodes;
    for (const targetCol of cols) {
      const list = result.filter((n) => Math.round(n.position.x / COL_SPACING) === targetCol);
      const sorted = [...list].sort((a, b) => a.position.y - b.position.y);
      const heights = sorted.map(estimateHeight);
      const totalH =
        heights.reduce((sum, h) => sum + h, 0) + Math.max(0, sorted.length - 1) * NODE_GAP_Y;
      const nextPos = new Map<string, { x: number; y: number }>();
      let cursorY = -totalH / 2;
      sorted.forEach((n, idx) => {
        nextPos.set(n.id, { x: targetCol * COL_SPACING, y: cursorY });
        cursorY += heights[idx] + NODE_GAP_Y;
      });
      result = result.map((n) => {
        const p = nextPos.get(n.id);
        return p ? { ...n, position: p } : n;
      });
    }
    return result;
  }

  const input = [
    makeRebalanceNode(1, -1, 120, 4),
    makeRebalanceNode(2, 0, 50, 6, true, 260),
    makeRebalanceNode(3, -1, -40, 0),
    makeRebalanceNode(4, 1, 10, 2),
    makeRebalanceNode(5, 1, -100, 8),
    makeRebalanceNode(6, 0, -200, 1),
  ];

  const expected = multiPassReference(input);
  const actual = rebalanceAllColumns(input);

  assert.equal(actual.length, expected.length);
  for (let i = 0; i < expected.length; i += 1) {
    assert.equal(actual[i].id, expected[i].id);
    assert.deepEqual(actual[i].position, expected[i].position);
  }
});

test('p4_preview_skipped_when_drawer_closed_outside_flow', () => {
  assert.equal(shouldFetchPreview(false, 'micro'), false);
  assert.equal(shouldFetchPreview(false, 'macro'), false);
  assert.equal(shouldFetchPreview(false, 'dsm'), false);
  assert.equal(shouldFetchPreview(false, 'flow'), true);
  assert.equal(shouldFetchPreview(true, 'micro'), true);
  assert.equal(shouldFetchPreview(true, 'flow'), true);
  assert.equal(shouldFetchPreview(false, 'flow', false), false);
  assert.equal(shouldFetchPreview(true, 'flow', false), false);
  assert.equal(shouldFetchPreview(false, 'flow', true), true);
  assert.equal(shouldFetchPreview(true, 'micro', false), true);
});

test('p4_stale_preview_and_live_event_seq_discarded', () => {
  // Stale preview request sequence rejected even within same workspace
  assert.equal(isCurrentRequestSeq(3, 3, 10, 11), false);
  // Stale workspace sequence rejected even if preview seq matches
  assert.equal(isCurrentRequestSeq(2, 3, 11, 11), false);
  // Matching workspace & preview sequence accepted
  assert.equal(isCurrentRequestSeq(3, 3, 11, 11), true);
  // Live event workspace sequence check (without preview seq)
  assert.equal(isCurrentRequestSeq(4, 5), false);
  assert.equal(isCurrentRequestSeq(5, 5), true);
});

test('p4_batched_live_telemetry_processes_burst_in_single_commit_pass', () => {
  const flowLogsRing = new RingBuffer<FlowLogEntry>(128);
  const trailRing = new RingBuffer<TrailStep>(50);

  const burst: LiveEventWithId[] = [];
  const baseTs = 10_000;
  for (let i = 1; i <= 200; i += 1) {
    burst.push({
      fileId: i,
      event: {
        relPath: `src/Module${i}.ts`,
        action: i % 2 === 0 ? 'edit' : 'read',
        provider: 'claude-code',
        ts: baseTs + i * 2,
      },
    });
  }
  // Include a null fileId that must be ignored
  burst.push({
    fileId: null,
    event: {
      relPath: 'README.md',
      action: 'read',
      provider: 'claude-code',
      ts: baseTs + 500,
    },
  });

  const result = coalesceLiveEventBatch({
    events: burst,
    flowLogsRing,
    trailRing,
    prevLivePulses: {
      999: { action: 'read', provider: 'old' },
      998: { action: 'edit', provider: 'recent' },
    },
    prevFlowPulseTs: {
      999: baseTs - 4000, // expired (> 2800ms ago)
      998: baseTs - 500, // still alive
    },
    nextSeq: 1,
    nowMs: baseTs + 500,
    pulseTtlMs: 2800,
  });

  assert.equal(result.flowLogs.length, 128);
  assert.equal(result.flowLogs[0].fileId, 73);
  assert.equal(result.flowLogs[127].fileId, 200);

  assert.equal(result.trail.length, 50);
  assert.equal(result.trail[0].seq, 151);
  assert.equal(result.trail[49].seq, 200);
  assert.equal(result.activeTrailIdx, 49);
  assert.equal(result.nextSeq, 201);
  assert.equal(result.lastFileId, 200);

  // Expired pulse 999 pruned, recent 998 kept, burst pulses populated
  assert.equal(result.flowPulseTs[999], undefined);
  assert.equal(result.livePulses[999], undefined);
  assert.equal(result.flowPulseTs[998], baseTs - 500);
  assert.equal(result.livePulses[998]?.action, 'edit');
  assert.equal(result.livePulses[200]?.action, 'edit');
  assert.equal(result.flowPulseTs[200], baseTs + 400);

  // Contract checks: virtualized lists & batched telemetry listener
  for (const rel of [
    'src/components/HealthAuditDrawer.tsx',
    'src/components/TelemetryDock.tsx',
    'src/components/CommandPalette.tsx',
  ]) {
    const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
    assert.match(src, /import\s+\{[^}]*\buseVirtualizer\b[^}]*\}\s+from\s+['"]@tanstack\/react-virtual['"]/);
  }

  const hookSrc = fs.readFileSync(path.join(ROOT, 'src/hooks/useLiveTelemetry.ts'), 'utf8');
  assert.match(hookSrc, /listen[^(]*\(\s*['"]ale-live-event-batch['"]/);
  assert.match(hookSrc, /RingBuffer/);
  assert.match(hookSrc, /pulseSweepTimerRef/);
  assert.match(hookSrc, /fullGraphModeRef/);
  assert.match(hookSrc, /canvasEpochRef/);
  assert.match(hookSrc, /buildMountedNodeIds/);
});

test('p3_mounted_ids_filter_drops_dangling_trail_edges', () => {
  const existingCols = new Map<number, number>([
    [10, 0],
    [20, 1],
  ]);
  const addedNodeIds = ['30', '40'];
  const mountedIds = buildMountedNodeIds(existingCols, addedNodeIds);

  assert.equal(mountedIds.has(10), true);
  assert.equal(mountedIds.has(20), true);
  assert.equal(mountedIds.has(30), true);
  assert.equal(mountedIds.has(40), true);
  assert.equal(mountedIds.has(99), false);

  const candidateEdges = [
    { id: 'trail-10-20-1', source: '10', target: '20' },
    { id: 'trail-20-30-2', source: '20', target: '30' },
    { id: 'trail-30-99-3', source: '30', target: '99' },
    { id: 'trail-99-40-4', source: '99', target: '40' },
  ];
  const filtered = filterMountedTrailEdges(candidateEdges, mountedIds);
  assert.deepEqual(
    filtered.map((e) => e.id),
    ['trail-10-20-1', 'trail-20-30-2']
  );
});

test('p3_coalesced_pulse_sweep_computes_earliest_delay_and_prunes_batch', () => {
  assert.equal(computeEarliestPulseExpiryDelay({}, 5000, 2800), null);

  const pulseTs = { 1: 1000, 2: 2500, 3: 4000 };
  // Earliest expiry is file 1 at 1000 + 2800 = 3800; at now=3000 delay is 801ms (+1ms boundary)
  assert.equal(computeEarliestPulseExpiryDelay(pulseTs, 3000, 2800), 801);

  const pulses = {
    1: { action: 'read', provider: 'a' },
    2: { action: 'edit', provider: 'b' },
    3: { action: 'create', provider: 'c' },
  };

  // Before any pulse expires, changed=false
  const noChange = pruneExpiredPulseState(pulses, pulseTs, 3500, 2800);
  assert.equal(noChange.changed, false);
  assert.deepEqual(Object.keys(noChange.flowPulseTs), ['1', '2', '3']);

  // At 5500, both 1 (1000) and 2 (2500) are pruned in one single commit
  const pruned = pruneExpiredPulseState(pulses, pulseTs, 5500, 2800);
  assert.equal(pruned.changed, true);
  assert.deepEqual(pruned.flowPulseTs, { 3: 4000 });
  assert.deepEqual(pruned.livePulses, { 3: { action: 'create', provider: 'c' } });
});

test('p3_epoch_and_lifecycle_guards_present_in_app_and_telemetry', () => {
  // trailEpoch / canvasEpoch check via isCurrentRequestSeq
  assert.equal(isCurrentRequestSeq(1, 1, 4, 5), false);
  assert.equal(isCurrentRequestSeq(1, 1, 5, 5), true);

  const appSrc = fs.readFileSync(path.join(ROOT, 'src/App.tsx'), 'utf8');
  assert.match(appSrc, /inFlightPreviewFileIdRef/);
  assert.match(appSrc, /flowSnapshotSeqRef/);
  assert.match(appSrc, /focusRelPathRef/);
  assert.match(appSrc, /canvasEpochRef/);
  assert.match(appSrc, /let disposed = false/);
});
