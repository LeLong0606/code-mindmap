import { startTransition, useEffect, useMemo, useRef, useState } from 'react';
import { codeToHtml } from 'shiki';
import { invoke } from '@tauri-apps/api/core';
import { ExternalLink, FileCode2, Link2, X } from 'lucide-react';
import type { FileContentPayload, SymbolRefPayload } from '../types.ts';
import { buildShikiCacheKey, shikiHtmlCache } from '../utils/shikiCache.ts';
import { shouldHighlightWithShiki } from '../utils/codePreviewGuard.ts';

type Props = {
  file: FileContentPayload | null;
  workspaceKey?: string;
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

export function CodePreview({
  file,
  workspaceKey = '',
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
  const visibleSource = useMemo(() => {
    if (!file) return '';
    return lines.length > visibleCount ? lines.slice(0, visibleCount).join('\n') : file.content;
  }, [file, lines, visibleCount]);
  const canHighlight = useMemo(
    () => Boolean(file) && shouldHighlightWithShiki(visibleSource),
    [file, visibleSource]
  );
  const gutterText = useMemo(() => {
    if (visibleCount <= 0) return '';
    const nums = new Array<string>(visibleCount);
    for (let i = 0; i < visibleCount; i += 1) {
      nums[i] = String(i + 1);
    }
    return nums.join('\n');
  }, [visibleCount]);

  useEffect(() => {
    setShowAllLines(false);
  }, [file?.fileId]);

  useEffect(() => {
    if (!file || !canHighlight) {
      setHighlightedHtml('');
      return;
    }

    const cacheKey = buildShikiCacheKey(
      workspaceKey,
      file.relPath,
      file.content,
      themeMode,
      visibleCount
    );
    const cached = shikiHtmlCache.get(cacheKey);
    if (cached !== undefined) {
      setHighlightedHtml(cached);
      return;
    }

    let cancelled = false;
    const lang = SHIKI_LANG_MAP[file.language] ?? 'text';
    const theme = themeMode === 'dark' ? 'github-dark-default' : 'github-light-default';

    void codeToHtml(visibleSource, { lang, theme })
      .then((html) => {
        if (cancelled) return;
        shikiHtmlCache.set(cacheKey, html);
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
  }, [canHighlight, file, themeMode, visibleCount, visibleSource, workspaceKey]);

  useEffect(() => {
    if (!highlightRange || !scrollRef.current) return;
    const [startLine] = highlightRange;
    if (startLine > visibleCount) {
      setShowAllLines(true);
    }
    const clampedLine = Math.min(startLine, Math.max(1, visibleCount));
    const lineHeight = 19.5;
    const targetTop = Math.max(0, (clampedLine - 5) * lineHeight);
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
              {lines.length > 4000 ? `Show 4000L (of ${lines.length}L)` : `Show all ${lines.length}L`}
            </button>
          )}
          <button
            type="button"
            onClick={() => {
              void invoke('open_in_editor_cmd', {
                fileId: file.fileId,
                line: highlightRange ? highlightRange[0] : null,
              }).catch(() => {});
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
        {!canHighlight && (
          <div
            className="mb-2 rounded-md border px-2.5 py-1 text-[11px]"
            style={{
              background: 'var(--bg-surface)',
              borderColor: 'var(--border-subtle)',
              color: 'var(--text-muted)',
            }}
          >
            Plain text preview (file exceeds highlight limit)
          </div>
        )}
        {highlightedHtml ? (
          <div className="flex min-w-max">
            <pre
              className="font-mono-code m-0 select-none pr-3 text-right text-[12.5px] leading-[1.55]"
              style={{ color: 'var(--text-muted)' }}
            >
              {gutterText}
            </pre>
            <div
              className="shiki-code flex-1"
              dangerouslySetInnerHTML={{ __html: highlightedHtml }}
            />
          </div>
        ) : (
          <pre
            className="font-mono-code m-0 text-[12.5px] leading-[1.55]"
            style={{ color: 'var(--text-secondary)' }}
          >
            {visibleSource}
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
