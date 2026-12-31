import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import {
  appendFlowLog,
  deriveFlowDockKpis,
  liveEventToLogEntry,
  resolveNextViewModeAfterSearch,
  selectTopFileInFolder,
  shouldFetchFlowImpact,
  shouldFetchFlowPreview,
} from '../src/utils/neuralFlowEngine.ts';
import type {
  FileNodeInfo,
  FlowSnapshotPayload,
  ImpactPayload,
  LiveEventWithId,
  WorkspaceHealthPayload,
} from '../src/types.ts';
import { computeModuleLoads } from '../src/utils/neuralFlowEngine.ts';
import { shouldFetchPreview } from '../src/utils/canvasStateHelpers.ts';

function makeFile(id: number, relPath: string, deg = 1): FileNodeInfo {
  return {
    id,
    relPath,
    language: 'csharp',
    symbols: [],
    importCount: deg,
    usedByCount: deg,
  };
}

test('NF-P4-T1: search selection preserves flow mode and keeps micro/macro/dsm returning to micro', () => {
  assert.equal(resolveNextViewModeAfterSearch('flow'), 'flow');
  assert.equal(resolveNextViewModeAfterSearch('micro'), 'micro');
  assert.equal(resolveNextViewModeAfterSearch('macro'), 'micro');
  assert.equal(resolveNextViewModeAfterSearch('dsm'), 'micro');
});

test('NF-P4-T2: selectTopFileInFolder selects highest degree file in chosen module', () => {
  const files = [
    makeFile(1, 'Services/Low.cs', 1),
    makeFile(2, 'Services/Orders/OrderHub.cs', 25),
    makeFile(3, 'UI/MainForm.cs', 40),
  ];
  assert.equal(selectTopFileInFolder(files, 'Services'), 2);
  assert.equal(selectTopFileInFolder(files, 'Missing'), null);
});

test('NF-P4-T3: deriveFlowDockKpis handles null health and populated impact/health cleanly', () => {
  const loadingKpi = deriveFlowDockKpis(null, null, 3, 2);
  assert.equal(loadingKpi.scoreText, '--');
  assert.equal(loadingKpi.cycleText, '3');
  assert.equal(loadingKpi.godText, '2');

  const health: WorkspaceHealthPayload = {
    score: 62,
    totalFiles: 100,
    totalEdges: 250,
    cycleGroupsCount: 4,
    cycleFiles: [],
    godFiles: [
      { fileId: 1, relPath: 'God.cs', metric: 3, detail: '3MB' },
    ],
    hubFiles: [],
    deadCodeFiles: [
      { fileId: 2, relPath: 'Dead.cs', metric: 0, detail: '0' },
    ],
    syntaxWarningFiles: [],
  };
  const impact: ImpactPayload = {
    target: makeFile(1, 'God.cs'),
    nodes: [],
    edges: [],
    totalAffected: 19,
    byFolder: [],
  };
  const loaded = deriveFlowDockKpis(health, impact, 4, 1);
  assert.equal(loaded.scoreText, '62');
  assert.equal(loaded.blastText, '19');
  assert.equal(loaded.cycleText, '4');
  assert.equal(loaded.godText, '1');
  assert.equal(loaded.deadText, '1');
});

test('NF-P4-T4: shouldFetchFlowImpact and liveEventToLogEntry integrate cleanly', () => {
  assert.equal(shouldFetchFlowImpact('flow', 'impact', 42), true);
  assert.equal(shouldFetchFlowImpact('flow', 'overview', 42), false);
  assert.equal(shouldFetchFlowImpact('micro', 'impact', 42), false);
  assert.equal(shouldFetchFlowImpact('flow', 'impact', null), false);

  const ev: LiveEventWithId = {
    fileId: 12,
    event: { relPath: 'BLL/Order.cs', action: 'edit', ts: 9999 },
  };
  const logEntry = liveEventToLogEntry(ev);
  assert.equal(logEntry.tag, 'EDIT');
  assert.equal(logEntry.fileId, 12);
  assert.equal(logEntry.message, 'Order.cs');
  const next = appendFlowLog([], logEntry);
  assert.equal(next.length, 1);
});

test('p2_telemetry_dock_forwards_workspace_key_and_flow_preview_checks_dock', () => {
  assert.equal(shouldFetchFlowPreview('flow', true, 42, null), true);
  assert.equal(shouldFetchFlowPreview('flow', true, 42, 42), false);
  assert.equal(shouldFetchFlowPreview('flow', false, 42, null), false);
  assert.equal(shouldFetchFlowPreview('micro', true, 42, null), false);
  assert.equal(shouldFetchFlowPreview('flow', true, null, null), false);

  const dockSrc = readFileSync(
    new URL('../src/components/TelemetryDock.tsx', import.meta.url),
    'utf8'
  );
  assert.ok(dockSrc.includes('workspaceKey'));
  assert.ok(dockSrc.includes('workspaceKey={workspaceKey}'));

  const appSrc = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.ok(appSrc.includes('<TelemetryDock') && appSrc.includes('workspaceKey={workspace.root}'));
  assert.ok(appSrc.includes('get_flow_snapshot_cmd') && appSrc.includes('lastMissingSnapshotFocusRef'));

  const paletteSrc = readFileSync(new URL('../src/components/CommandPalette.tsx', import.meta.url), 'utf8');
  assert.ok(paletteSrc.includes('scrollTop = 0'));
});

test('p3_flow_snapshot_prefers_backend_module_loads_and_gates_dock_preview', () => {
  const payloadWithBackendStats: FlowSnapshotPayload = {
    nodes: [makeFile(1, 'Services/Order.cs', 3), makeFile(2, 'UI/Form.cs', 1)],
    edges: [{ fromFile: 2, toFile: 1 }],
    totalSymbols: 10,
    cycleGroups: [[1, 2]],
    totalFiles: 500,
    totalEdges: 900,
    truncated: true,
    totalCycleGroups: 7,
    moduleLoads: [
      {
        folder: 'Services',
        fileCount: 25,
        couplingRatio: 0.9,
        cycleCount: 3,
        godCount: 1,
        statusColor: '#F87171',
      },
    ],
  };

  const resolvedLoads =
    payloadWithBackendStats.moduleLoads ??
    computeModuleLoads(payloadWithBackendStats.nodes, payloadWithBackendStats.cycleGroups, 9);
  const resolvedCycleCount =
    payloadWithBackendStats.totalCycleGroups ?? payloadWithBackendStats.cycleGroups.length;

  assert.equal(resolvedLoads.length, 1);
  assert.equal(resolvedLoads[0].folder, 'Services');
  assert.equal(resolvedCycleCount, 7);

  const fallbackPayload: FlowSnapshotPayload = {
    nodes: payloadWithBackendStats.nodes,
    edges: payloadWithBackendStats.edges,
    totalSymbols: 10,
    cycleGroups: [[1, 2]],
    totalFiles: 2,
    totalEdges: 1,
    truncated: false,
  };
  assert.equal(
    fallbackPayload.totalCycleGroups ?? fallbackPayload.cycleGroups.length,
    1
  );
  assert.equal(
    (fallbackPayload.moduleLoads ?? computeModuleLoads(fallbackPayload.nodes, fallbackPayload.cycleGroups, 9)).length,
    2
  );

  // Flow dock gating via shouldFetchPreview
  assert.equal(shouldFetchPreview(true, 'flow', false), false);
  assert.equal(shouldFetchPreview(false, 'flow', true), true);

  const appSrc = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.ok(appSrc.includes('flowGraphData.moduleLoads ??'));
  assert.ok(appSrc.includes('flowGraphData.totalCycleGroups ?? flowGraphData.cycleGroups.length'));
  assert.ok(appSrc.includes('lastMissingSnapshotFocusRef.current = null'));
});
