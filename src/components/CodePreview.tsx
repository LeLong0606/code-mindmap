import { startTransition, useEffect, useMemo, useRef, useState } from 'react';
import { codeToHtml } from 'shiki';
import { invoke } from '@tauri-apps/api/core';
import { ExternalLink, FileCode2, Link2, X } from 'lucide-react';
import type { FileContentPayload, SymbolRefPayload } from '../types.ts';

type Props = {
  file: FileContentPayload | null;
  highlightRange: [number, number] | null;
  themeMode: 'dark' | 'light';
  activeSymbol?: string | null;
  symbolRefs?: SymbolRefPayload[];
  onJumpToRef?: (fileId: number, line: number) => void;
  onClearRefs?: () => void;
};

const SHIKI_LANG_MAP: Record<string, string> = {
  typescript: 'typescript',
  tsx: 'tsx',
  javascript: 'javascript',
  rust: 'rust',
  python: 'python',
  java: 'java',
  csharp: 'csharp',
  php: 'php',
  c: 'c',
  cpp: 'cpp',
  go: 'go',
};

const DEFAULT_LINE_CAP = 1200;
const SHIKI_CACHE_MAX = 40;
const shikiHtmlCache = new Map<string, string>();

function setCachedHtml(key: string, html: string) {
  if (shikiHtmlCache.size >= SHIKI_CACHE_MAX) {
    const oldest = shikiHtmlCache.keys().next().value;
    if (oldest !== undefined) shikiHtmlCache.delete(oldest);
  }
  shikiHtmlCache.set(key, html);
}

export function CodePreview({
  file,
  highlightRange,
  themeMode,
  activeSymbol,
  symbolRefs = [],
  onJumpToRef,
  onClearRefs,
}: Props) {
  const [highlightedHtml, setHighlightedHtml] = useState<string>('');
  const [showAllLines, setShowAllLines] = useState(false);
  const scrollRef = useRef<HTMLDivElement | null>(null);

  const lines = useMemo(() => (file ? file.content.split('\n') : []), [file]);
  const isTruncated = !showAllLines && lines.length > DEFAULT_LINE_CAP;
  const visibleCount = isTruncated ? DEFAULT_LINE_CAP : Math.min(lines.length, 4000);

  useEffect(() => {
    setShowAllLines(false);
  }, [file?.fileId]);

  useEffect(() => {
    if (!file) {
      setHighlightedHtml('');
      return;
    }

    const cacheKey = `${file.fileId}:${themeMode}:${visibleCount}`;
    const cached = shikiHtmlCache.get(cacheKey);
    if (cached !== undefined) {
      setHighlightedHtml(cached);
      return;
    }

    let cancelled = false;
    const lang = SHIKI_LANG_MAP[file.language] ?? 'text';
    const theme = themeMode === 'dark' ? 'github-dark-default' : 'github-light-default';
    const source = lines.length > visibleCount ? lines.slice(0, visibleCount).join('\n') : file.content;

    void codeToHtml(source, { lang, theme })
      .then((html) => {
        if (cancelled) return;
        setCachedHtml(cacheKey, html);
        startTransition(() => {
          setHighlightedHtml(html);
        });
      })
      .catch(() => {
        if (!cancelled) setHighlightedHtml('');
      });

    return () => {
      cancelled = true;
    };
  }, [file, lines, themeMode, visibleCount]);

  useEffect(() => {
    if (!highlightRange || !scrollRef.current) return;
    const [startLine] = highlightRange;
    if (startLine > visibleCount) {
      setShowAllLines(true);
    }
    const lineHeight = 19.5;
    const targetTop = Math.max(0, (startLine - 5) * lineHeight);
    scrollRef.current.scrollTo({ top: targetTop, behavior: 'smooth' });
  }, [highlightRange, file?.fileId, visibleCount]);

  if (!file) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-2 p-6 text-center">
        <FileCode2 className="h-8 w-8 opacity-40" style={{ color: 'var(--text-muted)' }} />
        <p className="text-xs" style={{ color: 'var(--text-muted)' }}>
          Click any node or symbol pill to inspect source code (read-only)
        </p>
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <div
        className="flex items-center justify-between gap-2 border-b px-3.5 py-2.5"
        style={{ borderColor: 'var(--border-subtle)', background: 'var(--bg-surface)' }}
      >
        <div className="min-w-0">
          <div
            className="font-mono-code truncate text-xs font-semibold"
            style={{ color: 'var(--text-primary)' }}
            title={file.relPath}
          >
            {file.relPath}
          </div>
          <div className="text-[11px]" style={{ color: 'var(--text-muted)' }}>
            {file.language} · {lines.length} lines
            {highlightRange ? ` · L${highlightRange[0]}–L${highlightRange[1]}` : ''}
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          {isTruncated && (
            <button
              type="button"
              onClick={() => setShowAllLines(true)}
              className="rounded-md border px-2 py-0.5 text-[10.5px] font-medium transition hover:border-[var(--accent)]"
              style={{
                background: 'var(--bg-elevated)',
                borderColor: 'var(--border-subtle)',
                color: 'var(--accent)',
              }}
            >
              Show all {lines.length}L
            </button>
          )}
          <button
            type="button"
            onClick={() => {
              void invoke('open_in_editor_cmd', {
                fileId: file.fileId,
                line: highlightRange ? highlightRange[0] : null,
              });
            }}
            className="inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[10.5px] font-medium transition hover:border-[var(--accent)]"
            style={{
              background: 'var(--bg-elevated)',
              borderColor: 'var(--border-subtle)',
              color: 'var(--text-secondary)',
            }}
            title="Open in VS Code (code -g)"
          >
            <ExternalLink className="h-3 w-3" />
            Open
          </button>
        </div>
      </div>

      <div ref={scrollRef} className="flex-1 overflow-auto p-3">
        {highlightedHtml ? (
          <div className="flex min-w-max">
            <div
              className="font-mono-code select-none pr-3 text-right text-[12px] leading-[1.55]"
              style={{ color: 'var(--text-muted)' }}
            >
              {lines.slice(0, visibleCount).map((_, idx) => {
                const ln = idx + 1;
                const active =
                  highlightRange !== null && ln >= highlightRange[0] && ln <= highlightRange[1];
                return (
                  <div
                    key={ln}
                    style={{
                      color: active ? 'var(--accent)' : 'var(--text-muted)',
                      fontWeight: active ? 600 : 400,
                    }}
                  >
                    {ln}
                  </div>
                );
              })}
            </div>
            <div
              className="shiki-code flex-1"
              dangerouslySetInnerHTML={{ __html: highlightedHtml }}
            />
          </div>
        ) : (
          <pre
            className="font-mono-code text-[12.5px] leading-[1.55]"
            style={{ color: 'var(--text-secondary)' }}
          >
            {lines.slice(0, visibleCount).join('\n')}
          </pre>
        )}
      </div>

      {activeSymbol && (
        <div
          className="flex max-h-48 shrink-0 flex-col border-t"
          style={{ borderColor: 'var(--border-subtle)', background: 'var(--bg-canvas)' }}
        >
          <div
            className="flex items-center justify-between border-b px-3 py-1.5 text-[11px]"
            style={{ borderColor: 'var(--border-subtle)', background: 'var(--bg-surface)' }}
          >
            <span className="flex items-center gap-1.5 font-semibold" style={{ color: 'var(--text-primary)' }}>
              <Link2 className="h-3 w-3" style={{ color: 'var(--accent)' }} />
              Refs to <code className="font-mono-code" style={{ color: 'var(--accent)' }}>{activeSymbol}</code>
              <span style={{ color: 'var(--text-muted)' }}>({symbolRefs.length})</span>
            </span>
            {onClearRefs && (
              <button
                type="button"
                onClick={onClearRefs}
                className="rounded p-0.5 hover:bg-[var(--bg-elevated)]"
                style={{ color: 'var(--text-muted)' }}
                title="Close references"
              >
                <X className="h-3 w-3" />
              </button>
            )}
          </div>
          <div className="flex-1 overflow-auto p-1.5">
            {symbolRefs.length === 0 ? (
              <div className="px-2 py-2 text-[11px]" style={{ color: 'var(--text-muted)' }}>
                No references found in callers.
              </div>
            ) : (
              symbolRefs.map((r, idx) => (
                <button
                  key={`${r.fileId}-${r.line}-${idx}`}
                  type="button"
                  onClick={() => onJumpToRef?.(r.fileId, r.line)}
                  className="flex w-full items-baseline gap-2 rounded-md px-2 py-1 text-left text-[11px] transition hover:bg-[var(--bg-elevated)]"
                >
                  <span
                    className="font-mono-code shrink-0 font-semibold"
                    style={{ color: 'var(--accent)' }}
                  >
                    {r.relPath.split('/').pop()}:{r.line}
                  </span>
                  <span
                    className="font-mono-code truncate"
                    style={{ color: 'var(--text-secondary)' }}
                    title={r.relPath}
                  >
                    {r.snippet}
                  </span>
                </button>
              ))
            )}
          </div>
        </div>
      )}
    </div>
  );
}
