import { memo } from 'react';
import { Handle, Position, type NodeProps } from '@xyflow/react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import type { FileNodeInfo, SymbolInfo } from '../types.ts';
import { useReactFlowZoomTier } from '../utils/reactFlowZoomContext.ts';

export type MindMapNodeData = {
  file: FileNodeInfo;
  isFocus: boolean;
  isPreview: boolean;
  showAllSymbols?: boolean;
  isCycle?: boolean;
  isHub?: boolean;
  isConnected?: boolean;
  isDimmed?: boolean;
  impactDepth?: number;
  trailSeq?: number;
  liveAction?: string;
  liveProvider?: string | null;
  usedByExpanded?: boolean;
  importsExpanded?: boolean;
  onExpandUsedBy: (fileId: number) => void;
  onExpandImports: (fileId: number) => void;
  onSelectSymbol: (fileId: number, sym: SymbolInfo) => void;
};

const LANG_COLORS: Record<string, string> = {
  typescript: '#38BDF8',
  tsx: '#38BDF8',
  javascript: '#FACC15',
  rust: '#D97757',
  python: '#4ADE80',
  java: '#F87171',
  csharp: '#C084FC',
  php: '#818CF8',
  go: '#2DD4BF',
  c: '#94A3B8',
  cpp: '#94A3B8',
};

const LANG_TAGS: Record<string, string> = {
  typescript: 'TS',
  tsx: 'TSX',
  javascript: 'JS',
  rust: 'RS',
  python: 'PY',
  java: 'JAVA',
  csharp: 'C#',
  php: 'PHP',
  go: 'GO',
  c: 'C',
  cpp: 'C++',
};

const ACTION_COLORS: Record<string, string> = {
  read: '#38BDF8',
  edit: '#FBBF24',
  create: '#4ADE80',
  delete: '#F87171',
};

export const MindMapNode = memo(function MindMapNode({ data }: NodeProps & { data: MindMapNodeData }) {
  const {
    file,
    isFocus,
    isPreview,
    showAllSymbols,
    isCycle,
    isHub,
    isConnected,
    isDimmed,
    impactDepth,
    trailSeq,
    liveAction,
    liveProvider,
  } = data;
  const { isMacroZoom } = useReactFlowZoomTier();
  const macroMode = Boolean(showAllSymbols && isMacroZoom);
  const parts = file.relPath.split('/');
  const fileName = parts.pop() ?? file.relPath;
  const dirPart = parts.join('/') || '.';
  const langCol = LANG_COLORS[file.language] ?? '#8E8D88';
  const langTag = LANG_TAGS[file.language] ?? 'SRC';
  const actionCol = liveAction ? (ACTION_COLORS[liveAction] ?? '#38BDF8') : undefined;
  const crudClass = liveAction
    ? liveAction === 'create'
      ? 'node-crud-create'
      : liveAction === 'edit'
        ? 'node-crud-edit'
        : liveAction === 'delete'
          ? 'node-crud-delete'
          : 'node-crud-read'
    : '';

  return (
    <div
      className={`node-enter relative w-[276px] rounded-xl border transition-[opacity,border-color] duration-150 select-none hover:opacity-100 ${crudClass}`}
      style={{
        opacity: isDimmed && !liveAction ? 0.45 : 1,
        background: isFocus ? 'var(--bg-elevated)' : 'var(--bg-surface)',
        borderColor: actionCol
          ? actionCol
          : isCycle
            ? '#F87171'
            : isHub
              ? '#FBBF24'
              : isFocus
                ? 'var(--accent)'
                : isConnected
                  ? 'rgba(56, 189, 248, 0.55)'
                  : isPreview
                    ? 'var(--border-strong)'
                    : 'var(--border-subtle)',
        boxShadow: isCycle
          ? '0 0 0 2px rgba(248, 113, 113, 0.28), 0 10px 26px rgba(0, 0, 0, 0.35)'
          : isHub
            ? '0 0 0 2px rgba(251, 191, 36, 0.25), 0 10px 26px rgba(0, 0, 0, 0.35)'
            : isFocus
              ? '0 0 0 2px var(--accent-soft), 0 12px 30px rgba(0, 0, 0, 0.38)'
              : isConnected
                ? '0 0 0 1px rgba(56, 189, 248, 0.25), 0 6px 18px rgba(0, 0, 0, 0.26)'
                : '0 4px 14px rgba(0, 0, 0, 0.2)',
      }}
    >
      <Handle
        type="target"
        position={Position.Left}
        className="!h-2.5 !w-2.5 !border-2 !border-[var(--bg-surface)] !bg-[var(--text-muted)]"
      />
      <Handle
        type="source"
        position={Position.Right}
        className="!h-2.5 !w-2.5 !border-2 !border-[var(--bg-surface)] !bg-[var(--text-muted)]"
      />

      {/* Left language accent stripe */}
      <div
        className="absolute left-0 top-2.5 bottom-2.5 w-[3px] rounded-r-full"
        style={{ background: langCol }}
      />

      {/* #N Step Trail badge */}
      {trailSeq !== undefined && (
        <div
          className="absolute -left-2.5 -top-2.5 flex h-6 min-w-6 items-center justify-center rounded-full px-1.5 text-[11px] font-bold shadow"
          style={{ background: 'var(--accent)', color: '#fff' }}
        >
          #{trailSeq}
        </div>
      )}

      {/* Live action pill */}
      {liveAction && (
        <div
          className="absolute -top-3 right-2.5 rounded-full px-2 py-0.5 text-[10px] font-semibold uppercase tracking-wide shadow"
          style={{ background: actionCol, color: '#111827' }}
        >
          {liveAction}
          {liveProvider ? ` · ${liveProvider}` : ''}
        </div>
      )}

      {/* Cycle / Hub / Dirty-code badges */}
      {!liveAction && (isCycle || isHub || file.isGodFile || (file.syntaxErrorCount ?? 0) > 0) && (
        <div className="font-mono-code absolute -top-2.5 right-2.5 flex items-center gap-1">
          {(isCycle || isHub) && (
            <span
              className="rounded-full px-2 py-0.5 text-[10px] font-bold tracking-wide shadow"
              style={{
                background: isCycle ? '#F87171' : '#FBBF24',
                color: '#111827',
              }}
            >
              {isCycle ? 'CYCLE' : 'HUB'}
            </span>
          )}
          {file.isGodFile && (
            <span
              className="rounded-full px-1.5 py-0.5 text-[9.5px] font-bold tracking-wide shadow"
              style={{ background: '#C084FC', color: '#111827' }}
              title="God file (>2 MB)"
            >
              GOD
            </span>
          )}
          {(file.syntaxErrorCount ?? 0) > 0 && (
            <span
              className="rounded-full px-1.5 py-0.5 text-[9.5px] font-bold tracking-wide shadow"
              style={{ background: '#FB923C', color: '#111827' }}
              title={`${file.syntaxErrorCount} syntax recovery warning(s)`}
            >
              SYNTAX
            </span>
          )}
        </div>
      )}

      {/* Impact depth badge (D1 / D2 / D3) */}
      {!liveAction && !isCycle && !isHub && impactDepth !== undefined && impactDepth > 0 && (
        <div
          className="font-mono-code absolute -top-2.5 right-2.5 rounded-full px-2 py-0.5 text-[10px] font-bold shadow"
          style={{
            background:
              impactDepth === 1 ? '#F87171' : impactDepth === 2 ? '#FBBF24' : '#FACC15',
            color: '#111827',
          }}
          title={`Impact depth: ${impactDepth} hop${impactDepth > 1 ? 's' : ''} away`}
        >
          D{impactDepth}
        </div>
      )}

      {/* Card body */}
      <div className="px-3.5 py-2.5 pl-4">
        <div className="flex items-center justify-between gap-2">
          <span
            className={`truncate font-semibold leading-tight ${macroMode ? 'text-[15.5px]' : 'text-[13.5px]'}`}
            style={{ color: 'var(--text-primary)' }}
            title={file.relPath}
          >
            {fileName}
          </span>
          <span
            className="font-mono-code shrink-0 rounded px-1.5 py-0.5 text-[10px] font-semibold"
            style={{
              background: `${langCol}22`,
              color: langCol,
            }}
          >
            {langTag}
          </span>
        </div>

        <div
          className="font-mono-code mt-0.5 flex items-center gap-1.5 truncate text-[11px]"
          style={{ color: 'var(--text-muted)' }}
          title={dirPart}
        >
          <span className="truncate">{dirPart}</span>
          {file.hasDesignerMerged && (
            <span
              className="shrink-0 rounded px-1 py-0 text-[9px] font-semibold"
              style={{ background: 'var(--accent-soft)', color: 'var(--accent)' }}
              title="WinForms .Designer.cs control refs merged"
            >
              +Designer
            </span>
          )}
        </div>

        {macroMode ? (
          <div
            className="font-mono-code mt-2 flex items-center gap-2 text-[11px]"
            style={{ color: 'var(--text-secondary)' }}
          >
            <span>{file.usedByCount} callers</span>
            <span style={{ color: 'var(--text-muted)' }}>·</span>
            <span>{file.importCount} imports</span>
            {file.symbols.length > 0 && (
              <>
                <span style={{ color: 'var(--text-muted)' }}>·</span>
                <span>{file.symbols.length} objects</span>
              </>
            )}
          </div>
        ) : (
          <>
            {/* Symbol pills */}
            {file.symbols.length > 0 && (
              <div
                className={`nodrag mt-2 flex flex-wrap gap-1 ${
                  showAllSymbols && file.symbols.length > 10 ? 'max-h-[320px] overflow-y-auto pr-1' : ''
                }`}
              >
                {(showAllSymbols ? file.symbols : file.symbols.slice(0, isFocus ? 6 : 3)).map((sym, idx) => (
                  <button
                    key={`${sym.name}-${sym.lineStart}-${idx}`}
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      data.onSelectSymbol(file.id, sym);
                    }}
                    className="font-mono-code inline-flex max-w-[235px] items-center gap-1 truncate rounded-md border px-1.5 py-0.5 text-[10.5px] transition hover:border-[var(--accent)]"
                    style={{
                      background: 'var(--bg-pill)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-secondary)',
                    }}
                    title={`${sym.kind} ${sym.name} (L${sym.lineStart}–L${sym.lineEnd})`}
                  >
                    <span style={{ color: 'var(--accent)' }}>{sym.kind}</span>
                    <span className="truncate">{sym.name}</span>
                  </button>
                ))}
              </div>
            )}

            {/* Branch expand/collapse footer (keeps left/right handles unobstructed) */}
            {(file.usedByCount > 0 || file.importCount > 0) && (
              <div
                className="nodrag mt-2.5 flex items-center justify-between gap-2 border-t pt-1.5"
                style={{ borderColor: 'var(--border-subtle)' }}
              >
                {file.usedByCount > 0 ? (
                  <button
                    type="button"
                    aria-label={`Expand ${file.usedByCount} callers for ${fileName}`}
                    title={`Expand ${file.usedByCount} callers (Used by)`}
                    onClick={(e) => {
                      e.stopPropagation();
                      data.onExpandUsedBy(file.id);
                    }}
                    className="inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[10.5px] font-medium transition hover:border-[var(--accent)]"
                    style={{
                      background: data.usedByExpanded ? 'var(--accent)' : 'var(--bg-pill)',
                      borderColor: data.usedByExpanded ? 'var(--accent)' : 'var(--border-subtle)',
                      color: data.usedByExpanded ? '#fff' : 'var(--text-secondary)',
                    }}
                  >
                    <ChevronLeft className="h-3 w-3" />
                    <span>{file.usedByCount} callers</span>
                  </button>
                ) : (
                  <span />
                )}

                {file.importCount > 0 && (
                  <button
                    type="button"
                    aria-label={`Expand ${file.importCount} imports for ${fileName}`}
                    title={`Expand ${file.importCount} imports`}
                    onClick={(e) => {
                      e.stopPropagation();
                      data.onExpandImports(file.id);
                    }}
                    className="inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[10.5px] font-medium transition hover:border-[var(--accent)]"
                    style={{
                      background: data.importsExpanded ? 'var(--accent)' : 'var(--bg-pill)',
                      borderColor: data.importsExpanded ? 'var(--accent)' : 'var(--border-subtle)',
                      color: data.importsExpanded ? '#fff' : 'var(--text-secondary)',
                    }}
                  >
                    <span>{file.importCount} imports</span>
                    <ChevronRight className="h-3 w-3" />
                  </button>
                )}
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
});
