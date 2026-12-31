import { useRef } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ChevronDown, ChevronUp, Trash2 } from 'lucide-react';
import { CodePreview } from './CodePreview.tsx';
import {
  deriveFlowDockKpis,
  type FlowLogEntry,
  type FlowMode,
  type ModuleLoadItem,
} from '../utils/neuralFlowEngine.ts';
import type {
  FileContentPayload,
  ImpactPayload,
  WorkspaceHealthPayload,
} from '../types.ts';

export type TelemetryDockProps = {
  open: boolean;
  onToggleOpen: () => void;
  logs: readonly FlowLogEntry[];
  onClearLogs: () => void;
  moduleLoads: readonly ModuleLoadItem[];
  previewFile: FileContentPayload | null;
  workspaceKey?: string;
  highlightRange: [number, number] | null;
  themeMode: 'dark' | 'light';
  health: WorkspaceHealthPayload | null;
  impactPayload: ImpactPayload | null;
  cycleGroupsCount: number;
  godFileCount: number;
  onFocusFile: (fileId: number) => void;
  onSelectModule: (folder: string) => void;
  onSwitchFlowMode?: (mode: FlowMode) => void;
};

function formatTimeShort(ts: number): string {
  const d = new Date(ts);
  const hh = String(d.getHours()).padStart(2, '0');
  const mm = String(d.getMinutes()).padStart(2, '0');
  const ss = String(d.getSeconds()).padStart(2, '0');
  return `${hh}:${mm}:${ss}`;
}

export function TelemetryDock({
  open,
  onToggleOpen,
  logs,
  onClearLogs,
  moduleLoads,
  previewFile,
  workspaceKey = '',
  highlightRange,
  themeMode,
  health,
  impactPayload,
  cycleGroupsCount,
  godFileCount,
  onFocusFile,
  onSelectModule,
  onSwitchFlowMode,
}: TelemetryDockProps) {
  const logScrollRef = useRef<HTMLDivElement | null>(null);
  const logVirtualizer = useVirtualizer({
    count: logs.length,
    getScrollElement: () => logScrollRef.current,
    estimateSize: () => 22,
    overscan: 8,
  });
  const kpi = deriveFlowDockKpis(health, impactPayload, cycleGroupsCount, godFileCount);

  if (!open) {
    return (
      <div
        className="font-mono-code flex h-7 shrink-0 items-center justify-between border-t px-3 text-[11px]"
        style={{
          background: '#0D1017',
          borderColor: 'rgba(148, 163, 184, 0.16)',
          color: '#94A3B8',
        }}
      >
        <div className="flex items-center gap-3">
          <span className="font-semibold text-slate-300">TELEMETRY DOCK</span>
          <span>LOGS {logs.length}</span>
          <span>MODULES {moduleLoads.length}</span>
          <span>
            HEALTH <strong style={{ color: kpi.scoreColor }}>{kpi.scoreText}</strong>/100
          </span>
        </div>
        <button
          type="button"
          onClick={onToggleOpen}
          className="inline-flex cursor-pointer items-center gap-1 text-sky-400 hover:text-sky-300"
        >
          <ChevronUp className="h-3.5 w-3.5" />
          Expand
        </button>
      </div>
    );
  }

  return (
    <div
      className="flex h-[228px] shrink-0 flex-col border-t"
      style={{
        background: '#0D1017',
        borderColor: 'rgba(148, 163, 184, 0.18)',
        color: '#CBD5E1',
      }}
    >
      <div
        className="font-mono-code grid min-h-0 flex-1 grid-cols-12 divide-x overflow-hidden"
        style={{ borderColor: 'rgba(148, 163, 184, 0.14)' }}
      >
        {/* Col 1: LIVE LOG */}
        <div className="col-span-3 flex min-h-0 flex-col" style={{ borderColor: 'rgba(148, 163, 184, 0.14)' }}>
          <div
            className="flex h-7 shrink-0 items-center justify-between border-b px-2.5 text-[10.5px]"
            style={{ borderColor: 'rgba(148, 163, 184, 0.14)', background: '#111520' }}
          >
            <span className="font-bold tracking-wider text-slate-200">
              LIVE LOG ({logs.length})
            </span>
            <button
              type="button"
              onClick={onClearLogs}
              className="inline-flex cursor-pointer items-center gap-1 text-[10px] text-slate-400 hover:text-slate-200"
              title="Clear live log"
            >
              <Trash2 className="h-3 w-3" />
              Clear
            </button>
          </div>
          <div ref={logScrollRef} className="min-h-0 flex-1 overflow-y-auto px-2 py-1.5 text-[10.5px]">
            {logs.length === 0 ? (
              <div className="py-6 text-center text-[10.5px] text-slate-500">
                Waiting for file watcher or navigation events...
              </div>
            ) : (
              <div
                style={{
                  height: `${logVirtualizer.getTotalSize()}px`,
                  width: '100%',
                  position: 'relative',
                }}
              >
                {logVirtualizer.getVirtualItems().map((vRow) => {
                  const entry = logs[logs.length - 1 - vRow.index];
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      disabled={entry.fileId === null}
                      onClick={() => {
                        if (entry.fileId !== null) onFocusFile(entry.fileId);
                      }}
                      style={{
                        position: 'absolute',
                        top: 0,
                        left: 0,
                        width: '100%',
                        height: `${vRow.size}px`,
                        transform: `translateY(${vRow.start}px)`,
                      }}
                      className="flex w-full cursor-pointer items-center gap-1.5 rounded px-1 py-0.5 text-left hover:bg-slate-800/60 disabled:cursor-default"
                    >
                      <span className="shrink-0 text-[9.5px] text-slate-500">
                        {formatTimeShort(entry.ts)}
                      </span>
                      <span
                        className="w-12 shrink-0 font-bold"
                        style={{ color: entry.color }}
                      >
                        {entry.tag}
                      </span>
                      <span className="truncate text-slate-200">{entry.message}</span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        </div>

        {/* Col 2: MODULE LOAD */}
        <div className="col-span-3 flex min-h-0 flex-col" style={{ borderColor: 'rgba(148, 163, 184, 0.14)' }}>
          <div
            className="flex h-7 shrink-0 items-center justify-between border-b px-2.5 text-[10.5px]"
            style={{ borderColor: 'rgba(148, 163, 184, 0.14)', background: '#111520' }}
          >
            <span className="font-bold tracking-wider text-slate-200">
              MODULE LOAD ({moduleLoads.length})
            </span>
            <span className="text-[10px] text-slate-500">coupling</span>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto px-2.5 py-1.5 text-[10.5px]">
            {moduleLoads.length === 0 ? (
              <div className="py-6 text-center text-slate-500">No modules loaded</div>
            ) : (
              <div className="flex flex-col gap-1.5">
                {moduleLoads.map((mod) => (
                  <button
                    key={mod.folder}
                    type="button"
                    onClick={() => onSelectModule(mod.folder)}
                    className="flex w-full cursor-pointer items-center gap-2 rounded px-1 py-0.5 text-left hover:bg-slate-800/60"
                    title={`Focus top hub in ${mod.folder} (${mod.fileCount} files)`}
                  >
                    <span className="w-24 shrink-0 truncate text-slate-200">
                      {mod.folder}
                    </span>
                    <div className="h-2 flex-1 overflow-hidden rounded-full bg-slate-800">
                      <div
                        className="h-full rounded-full transition-all"
                        style={{
                          width: `${Math.max(4, Math.round(mod.couplingRatio * 100))}%`,
                          background: mod.statusColor,
                        }}
                      />
                    </div>
                    <span className="w-12 shrink-0 text-right text-[10px] text-slate-400">
                      {mod.fileCount}f{mod.cycleCount > 0 ? ` C${mod.cycleCount}` : ''}
                    </span>
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>

        {/* Col 3: ACTIVE SOURCE (Reuses CodePreview / Shiki) */}
        <div className="col-span-4 flex min-h-0 flex-col" style={{ borderColor: 'rgba(148, 163, 184, 0.14)' }}>
          <div
            className="flex h-7 shrink-0 items-center justify-between border-b px-2.5 text-[10.5px]"
            style={{ borderColor: 'rgba(148, 163, 184, 0.14)', background: '#111520' }}
          >
            <span className="font-bold tracking-wider text-slate-200">ACTIVE SOURCE</span>
            <span className="max-w-[200px] truncate text-[10px] text-sky-300">
              {previewFile ? previewFile.relPath : 'No file selected'}
            </span>
          </div>
          <div
            className="min-h-0 flex-1 overflow-hidden font-sans"
            style={{ background: 'var(--bg-surface)' }}
          >
            <CodePreview
              file={previewFile}
              workspaceKey={workspaceKey}
              highlightRange={highlightRange}
              themeMode={themeMode}
            />
          </div>
        </div>

        {/* Col 4: HEALTH KPI */}
        <div className="col-span-2 flex min-h-0 flex-col" style={{ borderColor: 'rgba(148, 163, 184, 0.14)' }}>
          <div
            className="flex h-7 shrink-0 items-center justify-between border-b px-2.5 text-[10.5px]"
            style={{ borderColor: 'rgba(148, 163, 184, 0.14)', background: '#111520' }}
          >
            <span className="font-bold tracking-wider text-slate-200">HEALTH KPI</span>
            <button
              type="button"
              onClick={onToggleOpen}
              className="inline-flex cursor-pointer items-center gap-0.5 text-[10px] text-slate-400 hover:text-slate-200"
              title="Collapse Telemetry Dock"
            >
              <ChevronDown className="h-3 w-3" />
              Hide
            </button>
          </div>
          <div className="flex min-h-0 flex-1 flex-col justify-between p-2.5">
            <div className="grid grid-cols-2 gap-x-2 gap-y-1 text-[10.5px]">
              <span className="text-slate-400">BLAST</span>
              <button
                type="button"
                onClick={() => onSwitchFlowMode?.('impact')}
                className="cursor-pointer text-right font-semibold text-orange-300 hover:underline"
              >
                {kpi.blastText}
              </button>
              <span className="text-slate-400">CYCLES</span>
              <button
                type="button"
                onClick={() => onSwitchFlowMode?.('cycle')}
                className="cursor-pointer text-right font-semibold text-red-400 hover:underline"
              >
                {kpi.cycleText}
              </button>
              <span className="text-slate-400">GOD FILES</span>
              <span className="text-right font-semibold text-amber-300">{kpi.godText}</span>
              <span className="text-slate-400">DEAD CODE</span>
              <span className="text-right font-semibold text-slate-300">{kpi.deadText}</span>
            </div>

            <div className="border-t pt-2" style={{ borderColor: 'rgba(148, 163, 184, 0.14)' }}>
              <div className="text-[9.5px] uppercase tracking-wider text-slate-400">
                Architecture Score
              </div>
              <div className="mt-0.5 flex items-baseline gap-1">
                <span
                  className="text-2xl font-extrabold leading-none tracking-tight"
                  style={{ color: kpi.scoreColor }}
                >
                  {kpi.scoreText}
                </span>
                <span className="text-[11px] text-slate-500">/100</span>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
