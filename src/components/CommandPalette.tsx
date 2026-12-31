import { useEffect, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { FileCode, Search, Sparkles } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import type { SearchHit } from '../types.ts';

type Props = {
  open: boolean;
  onClose: () => void;
  onSelect: (hit: SearchHit) => void;
  placeholder?: string;
};

export function CommandPalette({ open, onClose, onSelect, placeholder }: Props) {
  const [query, setQuery] = useState('');
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const hitsScrollRef = useRef<HTMLDivElement | null>(null);

  const rowVirtualizer = useVirtualizer({
    count: hits.length,
    getScrollElement: () => hitsScrollRef.current,
    estimateSize: () => 48,
    overscan: 6,
  });

  useEffect(() => {
    if (!open) return;
    setQuery('');
    setHits([]);
    setActiveIdx(0);
    const focusTimer = window.setTimeout(() => inputRef.current?.focus(), 20);
    return () => {
      window.clearTimeout(focusTimer);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    const runSearch = () => {
      void invoke<SearchHit[]>('search_graph', { query, limit: 30 })
        .then((res) => {
          if (!cancelled) {
            setHits(res);
            setActiveIdx(0);
            if (hitsScrollRef.current) {
              hitsScrollRef.current.scrollTop = 0;
            }
          }
        })
        .catch(() => {
          if (!cancelled) {
            setHits([]);
          }
        });
    };
    if (query.trim() === '') {
      runSearch();
      return () => {
        cancelled = true;
      };
    }
    const timer = setTimeout(runSearch, 70);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [open, query]);

  useEffect(() => {
    if (open && hits.length > 0) {
      rowVirtualizer.scrollToIndex(Math.min(activeIdx, hits.length - 1));
    }
  }, [activeIdx, hits.length, open, rowVirtualizer]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/50 pt-20 backdrop-blur-xs"
      onClick={onClose}
    >
      <div
        className="w-full max-w-xl overflow-hidden rounded-2xl border shadow-2xl"
        style={{
          background: 'var(--bg-surface)',
          borderColor: 'var(--border-strong)',
        }}
        onClick={(e) => e.stopPropagation()}
      >
        <div
          className="flex items-center gap-2.5 border-b px-4 py-3"
          style={{ borderColor: 'var(--border-subtle)' }}
        >
          <Search className="h-4 w-4 shrink-0" style={{ color: 'var(--accent)' }} />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') onClose();
              else if (e.key === 'ArrowDown') {
                e.preventDefault();
                if (hits.length > 0) {
                  setActiveIdx((i) => Math.min(i + 1, hits.length - 1));
                }
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                if (hits.length > 0) {
                  setActiveIdx((i) => Math.max(0, i - 1));
                }
              } else if (e.key === 'Enter' && hits[activeIdx]) {
                onSelect(hits[activeIdx]);
                onClose();
              }
            }}
            placeholder={placeholder ?? 'Jump to file or symbol... (filters: ext:cs dir:UI cycle: god:)'}
            className="w-full bg-transparent text-sm outline-none"
            style={{ color: 'var(--text-primary)' }}
          />
          <span
            className="rounded border px-1.5 py-0.5 text-[10px]"
            style={{ borderColor: 'var(--border-subtle)', color: 'var(--text-muted)' }}
          >
            ESC
          </span>
        </div>

        <div ref={hitsScrollRef} className="max-h-80 overflow-y-auto p-1.5">
          {hits.length === 0 ? (
            <div className="px-4 py-8 text-center text-xs" style={{ color: 'var(--text-muted)' }}>
              No matching files or symbols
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
                const idx = vRow.index;
                const hit = hits[idx];
                const selected = idx === activeIdx;
                return (
                  <button
                    key={`${hit.fileId}-${hit.symbol?.name ?? 'file'}-${idx}`}
                    type="button"
                    onMouseEnter={() => setActiveIdx(idx)}
                    onClick={() => {
                      onSelect(hit);
                      onClose();
                    }}
                    style={{
                      position: 'absolute',
                      top: 0,
                      left: 0,
                      width: '100%',
                      height: `${vRow.size}px`,
                      transform: `translateY(${vRow.start}px)`,
                      background: selected ? 'var(--bg-pill-hover)' : 'transparent',
                      color: 'var(--text-primary)',
                    }}
                    className="flex w-full items-center justify-between gap-3 rounded-lg px-3 py-2 text-left text-xs transition"
                  >
                    <div className="flex min-w-0 items-center gap-2.5">
                      {hit.symbol ? (
                        <Sparkles className="h-3.5 w-3.5 shrink-0" style={{ color: 'var(--accent)' }} />
                      ) : (
                        <FileCode className="h-3.5 w-3.5 shrink-0" style={{ color: 'var(--text-muted)' }} />
                      )}
                      <div className="min-w-0">
                        <div className="truncate font-medium">
                          {hit.symbol ? (
                            <>
                              <span className="font-mono-code mr-1.5" style={{ color: 'var(--accent)' }}>
                                {hit.symbol.kind}
                              </span>
                              {hit.symbol.name}
                            </>
                          ) : (
                            hit.relPath.split('/').pop()
                          )}
                        </div>
                        <div className="font-mono-code truncate text-[11px]" style={{ color: 'var(--text-muted)' }}>
                          {hit.relPath}
                          {hit.symbol ? `:${hit.symbol.lineStart}` : ''}
                        </div>
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
