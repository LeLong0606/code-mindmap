import { useCallback, useEffect, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { invoke } from '@tauri-apps/api/core';
import { ChevronDown, ChevronRight, FileCode2, Folder, FolderOpen, Search } from 'lucide-react';
import type { WorkspaceTreeRow } from '../types.ts';

type FileTreeSidebarProps = {
  workspaceKey: string;
  refreshToken?: number;
  focusedFileId: number | null;
  onSelectFile: (fileId: number) => void;
  onSelectFolder?: (folderPath: string) => void;
};

export function FileTreeSidebar({
  workspaceKey,
  refreshToken = 0,
  focusedFileId,
  onSelectFile,
  onSelectFolder,
}: FileTreeSidebarProps) {
  const [rows, setRows] = useState<WorkspaceTreeRow[]>([]);
  const [, setExpandedDirs] = useState<Set<string>>(() => new Set());
  const expandedRef = useRef<Set<string>>(new Set());
  const [filterText, setFilterText] = useState('');
  const filterRef = useRef(filterText);
  filterRef.current = filterText;
  const workspaceKeyRef = useRef(workspaceKey);
  workspaceKeyRef.current = workspaceKey;
  const lastMountedWorkspaceRef = useRef<{ workspaceKey: string; filterText: string } | null>(null);
  const [loading, setLoading] = useState(false);
  const parentRef = useRef<HTMLDivElement | null>(null);
  const reqSeqRef = useRef(0);

  const fetchTree = useCallback(async (expanded: Set<string>, filter: string) => {
    const seq = ++reqSeqRef.current;
    setLoading(true);
    try {
      const next = await invoke<WorkspaceTreeRow[]>('get_workspace_tree_cmd', {
        expandedDirs: [...expanded],
        filter: filter.trim() || null,
      });
      if (seq === reqSeqRef.current) {
        setRows(next);
      }
    } catch {
      if (seq === reqSeqRef.current) {
        setRows([]);
      }
    } finally {
      if (seq === reqSeqRef.current) {
        setLoading(false);
      }
    }
  }, []);

  // Reset expanded state ONLY when opening a different workspace root
  useEffect(() => {
    const initial = new Set<string>();
    expandedRef.current = initial;
    setExpandedDirs(initial);
    filterRef.current = '';
    setFilterText('');
    lastMountedWorkspaceRef.current = { workspaceKey, filterText: '' };
    void fetchTree(initial, '');
  }, [workspaceKey, fetchTree]);

  // Refresh tree counts when background Roslyn enriches edges, preserving expanded folders
  useEffect(() => {
    if (refreshToken === 0) return;
    void fetchTree(expandedRef.current, filterRef.current);
  }, [refreshToken, fetchTree]);

  // Debounced server-side tree filter so collapsed directories also match
  useEffect(() => {
    const last = lastMountedWorkspaceRef.current;
    if (last && last.workspaceKey === workspaceKeyRef.current && last.filterText === filterText) {
      return;
    }
    lastMountedWorkspaceRef.current = { workspaceKey: workspaceKeyRef.current, filterText };

    const timer = window.setTimeout(() => {
      void fetchTree(expandedRef.current, filterText);
    }, 120);
    return () => window.clearTimeout(timer);
  }, [filterText, fetchTree]);

  const toggleDir = useCallback(
    (dirPath: string) => {
      const next = new Set(expandedRef.current);
      if (next.has(dirPath)) next.delete(dirPath);
      else next.add(dirPath);
      expandedRef.current = next;
      setExpandedDirs(next);
      void fetchTree(next, filterRef.current);
    },
    [fetchTree]
  );

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => 28,
    overscan: 12,
  });

  return (
    <aside
      className="flex w-64 shrink-0 flex-col border-r"
      style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-subtle)' }}
    >
      <div
        className="flex items-center justify-between border-b px-3 py-2"
        style={{ borderColor: 'var(--border-subtle)' }}
      >
        <span className="text-[11px] font-bold uppercase tracking-wider" style={{ color: 'var(--text-muted)' }}>
          Explorer
        </span>
        <span className="font-mono-code text-[10px]" style={{ color: 'var(--text-muted)' }}>
          {rows.length} rows
        </span>
      </div>

      <div className="border-b px-2 py-1.5" style={{ borderColor: 'var(--border-subtle)' }}>
        <div
          className="flex items-center gap-1.5 rounded-md border px-2 py-1"
          style={{ background: 'var(--bg-canvas)', borderColor: 'var(--border-subtle)' }}
        >
          <Search className="h-3 w-3 shrink-0" style={{ color: 'var(--text-muted)' }} />
          <input
            value={filterText}
            onChange={(e) => setFilterText(e.target.value)}
            placeholder="Filter tree…"
            className="w-full bg-transparent text-[11px] outline-none"
            style={{ color: 'var(--text-primary)' }}
          />
        </div>
      </div>

      <div ref={parentRef} className="min-h-0 flex-1 overflow-y-auto px-1 py-1">
        {loading && rows.length === 0 ? (
          <div className="p-3 text-center text-[11px]" style={{ color: 'var(--text-muted)' }}>
            Loading tree…
          </div>
        ) : (
          <div
            style={{
              height: `${virtualizer.getTotalSize()}px`,
              width: '100%',
              position: 'relative',
            }}
          >
            {virtualizer.getVirtualItems().map((vRow) => {
              const row = rows[vRow.index];
              const isSelected = row.fileId !== null && row.fileId === focusedFileId;
              return (
                <button
                  key={row.id}
                  type="button"
                  onClick={() => {
                    if (row.kind === 'dir') {
                      toggleDir(row.path);
                      onSelectFolder?.(row.path);
                    } else if (row.fileId !== null) {
                      onSelectFile(row.fileId);
                    }
                  }}
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    width: '100%',
                    height: `${vRow.size}px`,
                    transform: `translateY(${vRow.start}px)`,
                    paddingLeft: `${8 + row.depth * 14}px`,
                    background: isSelected ? 'var(--accent-soft)' : 'transparent',
                    color: isSelected ? 'var(--accent)' : 'var(--text-secondary)',
                  }}
                  className="flex items-center justify-between gap-1.5 rounded-md pr-2 text-left text-[11.5px] transition hover:bg-[var(--bg-pill-hover)]"
                  title={`${row.path} (${row.fileCount} files · ${row.usedByCount} callers · ${row.importCount} imports)`}
                >
                  <span className="flex min-w-0 items-center gap-1.5">
                    {row.kind === 'dir' ? (
                      <>
                        {row.isExpanded ? (
                          <ChevronDown className="h-3 w-3 shrink-0 opacity-70" />
                        ) : (
                          <ChevronRight className="h-3 w-3 shrink-0 opacity-70" />
                        )}
                        {row.isExpanded ? (
                          <FolderOpen className="h-3.5 w-3.5 shrink-0" style={{ color: 'var(--accent)' }} />
                        ) : (
                          <Folder className="h-3.5 w-3.5 shrink-0" style={{ color: 'var(--accent)' }} />
                        )}
                      </>
                    ) : (
                      <FileCode2 className="ml-3.5 h-3.5 w-3.5 shrink-0 opacity-75" />
                    )}
                    <span className="truncate font-medium">{row.name}</span>
                  </span>

                  <span className="font-mono-code flex shrink-0 items-center gap-1 text-[9.5px]">
                    {row.cycleCount > 0 && (
                      <span
                        className="rounded px-1 font-bold"
                        style={{ background: 'rgba(248,113,113,0.18)', color: '#F87171' }}
                        title="Circular dependencies"
                      >
                        C{row.cycleCount}
                      </span>
                    )}
                    {row.godCount > 0 && (
                      <span
                        className="rounded px-1 font-bold"
                        style={{ background: 'rgba(192,132,252,0.18)', color: '#C084FC' }}
                        title="God file (>2MB)"
                      >
                        G
                      </span>
                    )}
                    {row.kind === 'dir' ? (
                      <span style={{ color: 'var(--text-muted)' }}>{row.fileCount}</span>
                    ) : (
                      <span style={{ color: 'var(--text-muted)' }}>
                        {row.usedByCount}/{row.importCount}
                      </span>
                    )}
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
