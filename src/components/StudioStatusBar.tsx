import { useEffect, useRef, useState } from 'react';
import { Activity, Download, Loader2, Radio } from 'lucide-react';
import type { Update } from '@tauri-apps/plugin-updater';
import type {
  BridgeStatus,
  RoslynStatusPayload,
  WorkspaceHealthPayload,
  WorkspaceSummary,
} from '../types.ts';

type StudioStatusBarProps = {
  workspace: WorkspaceSummary | null;
  roslynStatus: RoslynStatusPayload | null;
  onTrustRoslyn?: () => void | Promise<void>;
  health: WorkspaceHealthPayload | null;
  healthOpen: boolean;
  onToggleHealth: () => void;
  bridgeStatus: BridgeStatus;
  followAgent: boolean;
  onToggleFollow: () => void;
  pendingUpdate: Update | null;
  updating: boolean;
  onInstallUpdate: () => void;
};

export function StudioStatusBar({
  workspace,
  roslynStatus,
  onTrustRoslyn,
  health,
  healthOpen,
  onToggleHealth,
  bridgeStatus,
  followAgent,
  onToggleFollow,
  pendingUpdate,
  updating,
  onInstallUpdate,
}: StudioStatusBarProps) {
  const [trustPending, setTrustPending] = useState(false);
  const mountedRef = useRef(true);
  const trustTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (trustTimerRef.current !== null) {
        window.clearTimeout(trustTimerRef.current);
        trustTimerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (roslynStatus?.status !== 'untrusted') {
      setTrustPending(false);
    }
  }, [roslynStatus?.status]);

  useEffect(() => {
    setTrustPending(false);
  }, [workspace?.root]);

  const wsName = workspace?.root.split(/[\\/]/).filter(Boolean).pop() ?? 'No workspace';
  const score = health?.score;
  const scoreColor =
    score === undefined
      ? 'var(--text-muted)'
      : score >= 80
      ? 'var(--status-ok)'
      : score >= 50
      ? 'var(--status-warn)'
      : 'var(--status-danger)';

  return (
    <footer className="cm-statusbar">
      <div className="flex min-w-0 items-center gap-3">
        {workspace ? (
          <>
            <span className="font-mono-code truncate font-semibold" style={{ color: 'var(--text-primary)' }}>
              {wsName}
            </span>
            <span className="font-mono-code tabular-nums" style={{ color: 'var(--text-muted)' }}>
              {workspace.fileCount.toLocaleString()} files · {workspace.edgeCount.toLocaleString()} edges · {workspace.durationMs}ms
            </span>
            {roslynStatus && (
              roslynStatus.status === 'untrusted' && onTrustRoslyn ? (
                <button
                  type="button"
                  disabled={trustPending}
                  onClick={() => {
                    if (trustPending) return;
                    setTrustPending(true);
                    try {
                      const maybePromise = onTrustRoslyn();
                      if (
                        maybePromise &&
                        typeof (maybePromise as Promise<unknown>).finally === 'function'
                      ) {
                        void (maybePromise as Promise<unknown>).finally(() => {
                          if (mountedRef.current) {
                            setTrustPending(false);
                          }
                        });
                      } else {
                        if (trustTimerRef.current !== null) {
                          window.clearTimeout(trustTimerRef.current);
                        }
                        trustTimerRef.current = window.setTimeout(() => {
                          trustTimerRef.current = null;
                          if (mountedRef.current) {
                            setTrustPending(false);
                          }
                        }, 5000);
                      }
                    } catch {
                      setTrustPending(false);
                    }
                  }}
                  className="inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 transition hover:bg-[var(--bg-pill-hover)] disabled:cursor-not-allowed disabled:opacity-60"
                  style={{ color: 'var(--status-warn)' }}
                  title={roslynStatus.message}
                >
                  <span className="h-1.5 w-1.5 rounded-full bg-current" />
                  {trustPending ? 'Enabling Roslyn…' : 'Trust & Enable Roslyn'}
                </button>
              ) : (
                <span
                  className="inline-flex items-center gap-1"
                  style={{
                    color:
                      roslynStatus.status === 'ready'
                        ? 'var(--status-ok)'
                        : roslynStatus.status === 'running'
                        ? 'var(--accent)'
                        : 'var(--text-muted)',
                  }}
                  title={roslynStatus.message}
                >
                  <span
                    className={`h-1.5 w-1.5 rounded-full bg-current ${
                      roslynStatus.status === 'running' ? 'animate-pulse' : ''
                    }`}
                  />
                  {roslynStatus.status === 'running'
                    ? 'Roslyn analyzing…'
                    : roslynStatus.status === 'ready'
                    ? 'Roslyn ready'
                    : 'Tree-sitter'}
                </span>
              )
            )}
            <button
              type="button"
              onClick={onToggleHealth}
              className="inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 transition hover:bg-[var(--bg-pill-hover)]"
              style={{
                background: healthOpen ? 'var(--accent-soft)' : 'transparent',
                color: scoreColor,
              }}
              title="Open Architecture Health Audit"
            >
              <Activity className="h-3 w-3" />
              <span className="font-mono-code font-semibold tabular-nums">
                {score !== undefined ? `Health ${score}/100` : 'Health Audit'}
              </span>
            </button>
          </>
        ) : (
          <span style={{ color: 'var(--text-muted)' }}>Ready — Open a repository to begin</span>
        )}
      </div>

      <div className="flex shrink-0 items-center gap-2.5">
        {pendingUpdate && (
          <button
            type="button"
            disabled={updating}
            onClick={onInstallUpdate}
            className="inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 font-semibold transition hover:bg-[var(--bg-pill-hover)]"
            style={{ color: 'var(--accent)' }}
            title={`Download and install v${pendingUpdate.version}`}
          >
            {updating ? <Loader2 className="h-3 w-3 animate-spin" /> : <Download className="h-3 w-3" />}
            {updating ? 'Updating…' : `Update v${pendingUpdate.version}`}
          </button>
        )}

        <button
          type="button"
          onClick={onToggleFollow}
          className="inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 transition hover:bg-[var(--bg-pill-hover)]"
          style={{ color: followAgent ? 'var(--accent)' : 'var(--text-muted)' }}
          title="Toggle automatic camera focus on live agent edits"
        >
          <Radio className="h-3 w-3" />
          <span>{followAgent ? 'Follow: ON' : 'Follow: PAUSED'}</span>
        </button>

        <span
          className="inline-flex items-center gap-1"
          style={{ color: bridgeStatus.connected ? 'var(--status-ok)' : 'var(--status-danger)' }}
          title={bridgeStatus.reason ?? 'ALE SSE bridge status'}
        >
          <span className="h-1.5 w-1.5 rounded-full bg-current" />
          {bridgeStatus.connected ? 'ALE: Connected' : 'ALE: Offline'}
        </span>
      </div>
    </footer>
  );
}
