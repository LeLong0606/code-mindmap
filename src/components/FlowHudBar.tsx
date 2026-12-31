import { Activity, Maximize2, PanelBottomClose, PanelBottomOpen, Pause, Play, Radio } from 'lucide-react';
import type { FlowHudStats, FlowMode } from '../utils/neuralFlowEngine.ts';

export type FlowHudBarProps = {
  stats: FlowHudStats;
  mode: FlowMode;
  onChangeMode: (mode: FlowMode) => void;
  autoFocusLive: boolean;
  onToggleAutoFocusLive: () => void;
  motionPaused: boolean;
  onToggleMotionPaused: () => void;
  dockOpen: boolean;
  onToggleDock: () => void;
  onFitView: () => void;
  truncatedCapInfo?: { shown: number; total: number } | null;
};

const MODE_OPTIONS: Array<{ id: FlowMode; label: string; accent: string }> = [
  { id: 'overview', label: 'Overview', accent: '#38BDF8' },
  { id: 'impact', label: 'Impact Wave', accent: '#FB923C' },
  { id: 'cycle', label: 'Cycle Alert', accent: '#F87171' },
  { id: 'live', label: 'Live Agent', accent: '#4ADE80' },
];

export function FlowHudBar({
  stats,
  mode,
  onChangeMode,
  autoFocusLive,
  onToggleAutoFocusLive,
  motionPaused,
  onToggleMotionPaused,
  dockOpen,
  onToggleDock,
  onFitView,
  truncatedCapInfo,
}: FlowHudBarProps) {
  const healthColor =
    stats.healthScore === null
      ? '#94A3B8'
      : stats.healthScore >= 85
      ? '#4ADE80'
      : stats.healthScore >= 55
      ? '#FBBF24'
      : '#F87171';

  return (
    <div
      className="font-mono-code flex h-9 shrink-0 items-center justify-between gap-3 border-b px-3 text-[11px] select-none"
      style={{
        background: '#0E1118',
        borderColor: 'rgba(148, 163, 184, 0.16)',
        color: '#CBD5E1',
      }}
    >
      {/* Left: Mission-Control Telemetry Readout */}
      <div className="flex min-w-0 items-center gap-2.5 overflow-x-auto">
        <span className="inline-flex items-center gap-1.5 font-semibold tracking-wider text-sky-400">
          <Activity className="h-3.5 w-3.5" />
          FLOW
        </span>
        <span className="text-slate-600">|</span>
        <span>
          FILES <strong className="text-slate-100">{stats.files.toLocaleString()}</strong>
        </span>
        <span className="text-slate-600">|</span>
        <span>
          EDGES <strong className="text-slate-100">{stats.edges.toLocaleString()}</strong>
        </span>
        <span className="text-slate-600">|</span>
        <span>
          ACTIVE <strong className="text-teal-300">{stats.active}</strong>
        </span>
        <span className="text-slate-600">|</span>
        <span>
          CYCLES{' '}
          <strong style={{ color: stats.cycles > 0 ? '#F87171' : '#94A3B8' }}>
            {stats.cycles}
          </strong>
        </span>
        <span className="text-slate-600">|</span>
        <span>
          GOD{' '}
          <strong style={{ color: stats.god > 0 ? '#FBBF24' : '#94A3B8' }}>
            {stats.god}
          </strong>
        </span>
        <span className="text-slate-600">|</span>
        <span>
          HEALTH{' '}
          <strong style={{ color: healthColor }}>
            {stats.healthScore !== null ? stats.healthScore : '--'}
          </strong>
        </span>
        <span className="text-slate-600">|</span>
        <span
          className="max-w-[180px] truncate rounded px-1.5 py-0.5 text-[10px]"
          style={{ background: 'rgba(56, 189, 248, 0.12)', color: '#7DD3FC' }}
          title={stats.focusedFileLabel}
        >
          {stats.focusedFileLabel}
        </span>
        {truncatedCapInfo && (
          <span
            className="rounded border px-1.5 py-0.5 text-[10px]"
            style={{
              borderColor: 'rgba(251, 191, 36, 0.35)',
              background: 'rgba(251, 191, 36, 0.08)',
              color: '#FCD34D',
            }}
            title="Showing highest-signal subgraph capped for locked 60 FPS"
          >
            CAP {truncatedCapInfo.shown}/{truncatedCapInfo.total.toLocaleString()}
          </span>
        )}
      </div>

      {/* Right: Phase Mode Pills & View Controls */}
      <div className="flex shrink-0 items-center gap-1.5">
        <div
          className="flex items-center rounded-md border p-0.5"
          style={{
            background: '#090B10',
            borderColor: 'rgba(148, 163, 184, 0.18)',
          }}
        >
          {MODE_OPTIONS.map((opt) => {
            const active = mode === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                onClick={() => onChangeMode(opt.id)}
                className="cursor-pointer rounded px-2 py-0.5 text-[10.5px] font-medium transition"
                style={{
                  background: active ? 'rgba(30, 41, 59, 0.95)' : 'transparent',
                  color: active ? opt.accent : '#94A3B8',
                  boxShadow: active ? `inset 0 0 0 1px ${opt.accent}55` : 'none',
                }}
              >
                {opt.label}
              </button>
            );
          })}
        </div>

        <button
          type="button"
          onClick={onToggleAutoFocusLive}
          className="inline-flex cursor-pointer items-center gap-1 rounded border px-2 py-0.5 text-[10.5px] transition"
          style={{
            background: autoFocusLive ? 'rgba(74, 222, 128, 0.14)' : 'transparent',
            borderColor: autoFocusLive
              ? 'rgba(74, 222, 128, 0.45)'
              : 'rgba(148, 163, 184, 0.2)',
            color: autoFocusLive ? '#4ADE80' : '#94A3B8',
          }}
          title="Auto-center camera when Live Agent events arrive"
        >
          <Radio className="h-3 w-3" />
          Auto-Focus
        </button>

        <button
          type="button"
          onClick={onToggleMotionPaused}
          className="inline-flex cursor-pointer items-center gap-1 rounded border px-2 py-0.5 text-[10.5px] transition"
          style={{
            background: motionPaused ? 'rgba(251, 191, 36, 0.14)' : 'transparent',
            borderColor: motionPaused
              ? 'rgba(251, 191, 36, 0.45)'
              : 'rgba(148, 163, 184, 0.2)',
            color: motionPaused ? '#FBBF24' : '#94A3B8',
          }}
          title={motionPaused ? 'Resume Neural Flow animation' : 'Pause Neural Flow animation'}
        >
          {motionPaused ? (
            <>
              <Play className="h-3 w-3" />
              Play
            </>
          ) : (
            <>
              <Pause className="h-3 w-3" />
              Pause
            </>
          )}
        </button>

        <button
          type="button"
          onClick={onFitView}
          className="inline-flex cursor-pointer items-center gap-1 rounded border px-2 py-0.5 text-[10.5px] text-slate-300 transition hover:border-sky-400"
          style={{ borderColor: 'rgba(148, 163, 184, 0.2)' }}
          title="Fit Neural Flow graph to viewport"
        >
          <Maximize2 className="h-3 w-3" />
          Fit
        </button>

        <button
          type="button"
          onClick={onToggleDock}
          className="inline-flex cursor-pointer items-center gap-1 rounded border px-2 py-0.5 text-[10.5px] text-slate-300 transition hover:border-sky-400"
          style={{ borderColor: 'rgba(148, 163, 184, 0.2)' }}
          title={dockOpen ? 'Collapse Telemetry Dock' : 'Expand Telemetry Dock'}
        >
          {dockOpen ? (
            <>
              <PanelBottomClose className="h-3 w-3" />
              Hide Dock
            </>
          ) : (
            <>
              <PanelBottomOpen className="h-3 w-3" />
              Show Dock
            </>
          )}
        </button>
      </div>
    </div>
  );
}
