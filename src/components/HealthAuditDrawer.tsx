import { useEffect, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { Activity, AlertTriangle, Cpu, GitCommitHorizontal, RefreshCw, Skull, X } from 'lucide-react';
import type { HealthFileEntry, WorkspaceHealthPayload } from '../types.ts';

type HealthAuditDrawerProps = {
  open: boolean;
  health: WorkspaceHealthPayload | null;
  loading?: boolean;
  onRefresh: () => void;
  onClose: () => void;
  onFocusFile: (fileId: number) => void;
};

type AuditTab = 'cycles' | 'hubs' | 'god' | 'dead' | 'syntax';

export function HealthAuditDrawer({
  open,
  health,
  loading = false,
  onRefresh,
  onClose,
  onFocusFile,
}: HealthAuditDrawerProps) {
  const [tab, setTab] = useState<AuditTab>('cycles');
  const listScrollRef = useRef<HTMLDivElement | null>(null);

  const score = health?.score ?? 100;
  const scoreColor =
    score >= 80 ? 'var(--status-ok)' : score >= 50 ? 'var(--status-warn)' : 'var(--status-danger)';

  const items: HealthFileEntry[] = !health
    ? []
    : tab === 'cycles'
    ? health.cycleFiles
    : tab === 'hubs'
    ? health.hubFiles
    : tab === 'god'
    ? health.godFiles
    : tab === 'dead'
    ? health.deadCodeFiles
    : health.syntaxWarningFiles;

  const rowVirtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => listScrollRef.current,
    estimateSize: () => 34,
    overscan: 8,
  });

  useEffect(() => {
    if (listScrollRef.current) {
      listScrollRef.current.scrollTop = 0;
    }
  }, [tab]);

  if (!open) return null;

  const tabs: Array<{ id: AuditTab; label: string; count: number; color: string }> = [
    { id: 'cycles', label: 'Cycles', count: health?.cycleFiles.length ?? 0, color: 'var(--status-danger)' },
    { id: 'hubs', label: 'Hubs', count: health?.hubFiles.length ?? 0, color: 'var(--status-warn)' },
    { id: 'god', label: 'God', count: health?.godFiles.length ?? 0, color: 'var(--status-god)' },
    { id: 'dead', label: 'Dead', count: health?.deadCodeFiles.length ?? 0, color: 'var(--status-info)' },
    { id: 'syntax', label: 'Syntax', count: health?.syntaxWarningFiles.length ?? 0, color: 'var(--accent)' },
  ];

  return (
    <aside
      className="flex w-[360px] shrink-0 flex-col border-l"
      style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-subtle)' }}
    >
      <div
        className="flex items-center justify-between border-b px-4 py-3"
        style={{ borderColor: 'var(--border-subtle)' }}
      >
        <div className="flex items-center gap-2">
          <Activity className="h-4 w-4" style={{ color: 'var(--accent)' }} />
          <span className="text-xs font-semibold tracking-tight" style={{ color: 'var(--text-primary)' }}>
            Architecture Health Audit
          </span>
        </div>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={onRefresh}
            disabled={loading}
            className="cm-btn-icon"
            title="Recompute health audit"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
          </button>
          <button type="button" onClick={onClose} className="cm-btn-icon" title="Close drawer">
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {health && (
        <div className="border-b px-4 py-3" style={{ borderColor: 'var(--border-subtle)' }}>
          <div className="flex items-center justify-between">
            <div>
              <div className="text-[11px] uppercase tracking-wider" style={{ color: 'var(--text-muted)' }}>
                Health Score
              </div>
              <div className="mt-0.5 flex items-baseline gap-2">
                <span
                  className="font-mono-code text-2xl font-bold tabular-nums"
                  style={{ color: scoreColor }}
                >
                  {score}
                </span>
                <span className="text-xs" style={{ color: 'var(--text-muted)' }}>
                  / 100
                </span>
              </div>
            </div>
            <div className="text-right text-[11px]" style={{ color: 'var(--text-secondary)' }}>
              <div>{health.totalFiles.toLocaleString()} files</div>
              <div>{health.cycleGroupsCount} cycle group(s)</div>
            </div>
          </div>

          <div className="mt-3 flex flex-wrap gap-1">
            {tabs.map((t) => {
              const active = tab === t.id;
              return (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => setTab(t.id)}
                  className="cm-btn !px-2 !py-1 !text-[11px]"
                  style={{
                    borderColor: active ? t.color : 'var(--border-subtle)',
                    background: active ? 'var(--bg-pill-hover)' : 'var(--bg-canvas)',
                    color: active ? t.color : 'var(--text-secondary)',
                  }}
                >
                  <span>{t.label}</span>
                  <span className="font-mono-code font-bold">{t.count}</span>
                </button>
              );
            })}
          </div>
        </div>
      )}

      <div ref={listScrollRef} className="min-h-0 flex-1 overflow-y-auto p-2">
        {items.length === 0 ? (
          <div className="p-6 text-center text-xs" style={{ color: 'var(--text-muted)' }}>
            No entries detected in this category.
          </div>
        ) : (
          <div
            style={{
              height: `${rowVirtualizer.getTotalSize()}px`,
              width: '100%',
              position: 'relative',
            }}
          >
            {rowVirtualizer.getVirtualItems().map((vRow) => {
              const item = items[vRow.index];
              return (
                <button
                  key={`${tab}-${item.fileId}`}
                  data-testid="health-audit-row"
                  type="button"
                  onClick={() => onFocusFile(item.fileId)}
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    width: '100%',
                    height: `${vRow.size}px`,
                    transform: `translateY(${vRow.start}px)`,
                  }}
                  className="cm-menu-item border border-transparent hover:border-[var(--border-subtle)]"
                  title={item.relPath}
                >
                  <span className="flex min-w-0 items-center gap-2">
                    {tab === 'cycles' ? (
                      <GitCommitHorizontal className="h-3.5 w-3.5 shrink-0" style={{ color: 'var(--status-danger)' }} />
                    ) : tab === 'god' ? (
                      <Cpu className="h-3.5 w-3.5 shrink-0" style={{ color: 'var(--status-god)' }} />
                    ) : tab === 'dead' ? (
                      <Skull className="h-3.5 w-3.5 shrink-0" style={{ color: 'var(--status-info)' }} />
                    ) : (
                      <AlertTriangle className="h-3.5 w-3.5 shrink-0" style={{ color: 'var(--status-warn)' }} />
                    )}
                    <span className="font-mono-code truncate text-[11px]" style={{ color: 'var(--text-primary)' }}>
                      {item.relPath}
                    </span>
                  </span>
                  <span
                    className="font-mono-code shrink-0 text-[10px]"
                    style={{ color: 'var(--text-muted)' }}
                  >
                    {item.detail}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>
    </aside>
  );
}
