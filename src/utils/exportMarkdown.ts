import type { Edge, Node } from '@xyflow/react';
import type { MindMapNodeData } from '../components/MindMapNode.tsx';

const MAX_MERMAID_NODES = 120;
const MAX_MERMAID_EDGES = 250;
const HUB_CALLER_THRESHOLD = 5;

export interface BuildGraphMarkdownParams {
  workspacePath: string;
  viewMode: string;
  filters?: string[];
  nodes: Node<MindMapNodeData>[];
  edges: Edge[];
  focusId?: number | null;
  cycleGroups?: number[][];
}

function getWorkspaceName(workspacePath: string): string {
  const parts = workspacePath.split(/[\\/]/).filter(Boolean);
  return parts.length > 0 ? parts[parts.length - 1] : 'workspace';
}

function slugify(value: string): string {
  return value
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 48);
}

export function defaultMarkdownFilename(workspacePath: string, modeSlug: string): string {
  const base = slugify(getWorkspaceName(workspacePath)) || 'workspace';
  const mode = slugify(modeSlug) || 'graph';
  const date = new Date().toISOString().slice(0, 10);
  return `${base}-${mode}-${date}.md`;
}

export function escapeMermaidLabel(text: string): string {
  return text
    .replace(/[\r\n]+/g, ' ')
    .replace(/%{2,}/g, ' ')
    .replace(/[`"]/g, "'")
    .replace(/</g, '‹')
    .replace(/>/g, '›')
    .replace(/#/g, '')
    .replace(/;/g, ',')
    .replace(/\[/g, '(')
    .replace(/\]/g, ')')
    .trim();
}

export function escapeMarkdownCell(text: string): string {
  return text
    .replace(/[\r\n]+/g, ' ')
    .replace(/\|/g, '\\|')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/`/g, '\\`')
    .trim();
}

export function wrapCodeSpan(text: string): string {
  const cleaned = text.replace(/[\r\n]+/g, ' ').trim();
  const runs = cleaned.match(/`+/g);
  const maxRun = runs ? Math.max(...runs.map((r) => r.length)) : 0;
  const fence = '`'.repeat(maxRun + 1);
  if (cleaned.startsWith('`') || cleaned.endsWith('`')) {
    return `${fence} ${cleaned} ${fence}`;
  }
  return `${fence}${cleaned}${fence}`;
}

function splitPath(relPath: string): { dir: string; name: string } {
  const normalized = relPath.replace(/\\/g, '/');
  const idx = normalized.lastIndexOf('/');
  if (idx === -1) {
    return { dir: '(root)', name: normalized };
  }
  return {
    dir: normalized.slice(0, idx) || '(root)',
    name: normalized.slice(idx + 1),
  };
}

export function buildGraphMarkdown({
  workspacePath,
  viewMode,
  filters = [],
  nodes,
  edges,
  focusId = null,
  cycleGroups = [],
}: BuildGraphMarkdownParams): string {
  const visibleNodes = nodes.filter((n) => !n.hidden);
  const visibleIdSet = new Set(visibleNodes.map((n) => n.id));
  const nodeByFileId = new Map<number, Node<MindMapNodeData>>();
  for (const n of visibleNodes) {
    nodeByFileId.set(n.data.file.id, n);
  }

  const visibleEdges = edges.filter(
    (e) => visibleIdSet.has(e.source) && visibleIdSet.has(e.target)
  );

  const visibleCycleGroups = cycleGroups
    .map((group) => group.filter((id) => nodeByFileId.has(id)))
    .filter((group) => group.length >= 2);
  const cycleFileIds = new Set<number>();
  for (const group of visibleCycleGroups) {
    for (const id of group) cycleFileIds.add(id);
  }

  const hubs = visibleNodes
    .map((n) => n.data.file)
    .filter((f) => f.usedByCount >= HUB_CALLER_THRESHOLD)
    .sort((a, b) => b.usedByCount - a.usedByCount || a.relPath.localeCompare(b.relPath));
  const hubFileIds = new Set<number>(hubs.map((f) => f.id));

  const totalSymbols = visibleNodes.reduce((sum, n) => sum + n.data.file.symbols.length, 0);
  const workspaceName = getWorkspaceName(workspacePath);
  const generatedAt = new Date().toISOString();

  const lines: string[] = [];
  lines.push(`# Code MindMap — ${escapeMarkdownCell(workspaceName)}`);
  lines.push('');
  lines.push(`- **Workspace:** ${wrapCodeSpan(escapeMarkdownCell(workspacePath))}`);
  lines.push(
    `- **View Mode:** ${escapeMarkdownCell(viewMode)}${
      filters.length > 0 ? ` (${filters.map(escapeMarkdownCell).join(', ')})` : ''
    }`
  );
  lines.push(`- **Generated:** ${generatedAt}`);
  lines.push(
    `- **Summary:** ${visibleNodes.length} files · ${visibleEdges.length} references · ${totalSymbols} objects · ${hubs.length} hubs · ${visibleCycleGroups.length} cycle group${visibleCycleGroups.length === 1 ? '' : 's'}`
  );
  lines.push('');

  // Dependency Graph (Mermaid flowchart LR)
  lines.push('## Dependency Graph');
  lines.push('');

  if (visibleNodes.length === 0) {
    lines.push('_No visible files on the canvas._');
    lines.push('');
  } else {
    const isNodeCapped = visibleNodes.length > MAX_MERMAID_NODES;
    const isEdgeCapped = visibleEdges.length > MAX_MERMAID_EDGES;

    const scoreNode = (n: Node<MindMapNodeData>): number => {
      const f = n.data.file;
      let score = 0;
      if (focusId !== null && f.id === focusId) score += 10000;
      if (cycleFileIds.has(f.id)) score += 2000;
      if (hubFileIds.has(f.id)) score += 1000;
      score += f.usedByCount * 10 + f.importCount;
      return score;
    };

    const mermaidNodes = isNodeCapped
      ? [...visibleNodes]
          .sort((a, b) => scoreNode(b) - scoreNode(a) || a.data.file.relPath.localeCompare(b.data.file.relPath))
          .slice(0, MAX_MERMAID_NODES)
      : visibleNodes;
    const mermaidNodeIds = new Set(mermaidNodes.map((n) => n.id));

    const eligibleEdges = visibleEdges.filter(
      (e) => mermaidNodeIds.has(e.source) && mermaidNodeIds.has(e.target)
    );

    const scoreEdge = (e: Edge): number => {
      const src = Number(e.source);
      const tgt = Number(e.target);
      let score = 0;
      if (focusId !== null && (src === focusId || tgt === focusId)) score += 10000;
      if (cycleFileIds.has(src) && cycleFileIds.has(tgt)) score += 2000;
      if (hubFileIds.has(src) || hubFileIds.has(tgt)) score += 1000;
      return score;
    };

    const mermaidEdges =
      eligibleEdges.length > MAX_MERMAID_EDGES
        ? [...eligibleEdges].sort((a, b) => scoreEdge(b) - scoreEdge(a)).slice(0, MAX_MERMAID_EDGES)
        : eligibleEdges;

    if (isNodeCapped || isEdgeCapped || eligibleEdges.length > MAX_MERMAID_EDGES) {
      lines.push(
        `> **Note:** Mermaid diagram capped at ${mermaidNodes.length}/${visibleNodes.length} files and ${mermaidEdges.length}/${visibleEdges.length} references (prioritizing focus, hubs, and cycles) to stay within GitHub/Obsidian renderer limits. The full table below lists all ${visibleNodes.length} visible files.`
      );
      lines.push('');
    }

    // Group Mermaid nodes by folder
    const folderGroups = new Map<string, Node<MindMapNodeData>[]>();
    for (const n of mermaidNodes) {
      const { dir } = splitPath(n.data.file.relPath);
      const list = folderGroups.get(dir);
      if (list) list.push(n);
      else folderGroups.set(dir, [n]);
    }

    const sortedFolders = [...folderGroups.entries()].sort((a, b) => {
      if (a[0] === '(root)') return -1;
      if (b[0] === '(root)') return 1;
      return a[0].localeCompare(b[0]);
    });

    lines.push('```mermaid');
    lines.push('flowchart LR');
    sortedFolders.forEach(([dir, groupNodes], idx) => {
      lines.push(`  subgraph sg_${idx}["${escapeMermaidLabel(dir)}"]`);
      const sortedNodes = [...groupNodes].sort((a, b) =>
        a.data.file.relPath.localeCompare(b.data.file.relPath)
      );
      for (const n of sortedNodes) {
        const { name } = splitPath(n.data.file.relPath);
        lines.push(`    f${n.data.file.id}["${escapeMermaidLabel(name)}"]`);
      }
      lines.push('  end');
    });

    for (const e of mermaidEdges) {
      lines.push(`  f${e.source} --> f${e.target}`);
    }
    lines.push('```');
    lines.push('');
  }

  // Architecture Highlights (only if hubs or cycles exist)
  if (hubs.length > 0 || visibleCycleGroups.length > 0) {
    lines.push('## Architecture Highlights');
    lines.push('');

    if (hubs.length > 0) {
      lines.push(`### High-Impact Hubs (>= ${HUB_CALLER_THRESHOLD} callers)`);
      lines.push('');
      for (const f of hubs) {
        lines.push(
          `- ${wrapCodeSpan(escapeMarkdownCell(f.relPath))} — **${f.usedByCount}** callers, ${f.importCount} imports`
        );
      }
      lines.push('');
    }

    if (visibleCycleGroups.length > 0) {
      lines.push('### Circular Dependencies');
      lines.push('');
      visibleCycleGroups.forEach((group, idx) => {
        const names = group
          .map((id) => nodeByFileId.get(id)?.data.file.relPath ?? `#${id}`)
          .sort()
          .map((p) => wrapCodeSpan(escapeMarkdownCell(p)))
          .join(' ↔ ');
        lines.push(`- **Cycle ${idx + 1}** (${group.length} files): ${names}`);
      });
      lines.push('');
    }
  }

  // Files & Objects Table (always 100% of visible nodes)
  lines.push('## Files & Objects');
  lines.push('');
  lines.push('| File | Lang | Callers | Imports | Symbols |');
  lines.push('| --- | --- | ---: | ---: | --- |');

  const sortedAll = [...visibleNodes].sort((a, b) =>
    a.data.file.relPath.localeCompare(b.data.file.relPath)
  );
  for (const n of sortedAll) {
    const f = n.data.file;
    const fileCell = wrapCodeSpan(escapeMarkdownCell(f.relPath));
    const langCell = escapeMarkdownCell(f.language);
    const symbolsCell =
      f.symbols.length > 0
        ? f.symbols
            .map((s) => `${wrapCodeSpan(escapeMarkdownCell(s.name))} (${escapeMarkdownCell(s.kind)})`)
            .join(', ')
        : '—';
    lines.push(
      `| ${fileCell} | ${langCell} | ${f.usedByCount} | ${f.importCount} | ${symbolsCell} |`
    );
  }
  lines.push('');

  return lines.join('\n');
}

export interface BuildAiContextPackParams {
  workspacePath: string;
  focusFile: Node<MindMapNodeData>['data']['file'];
  nodes: Node<MindMapNodeData>[];
  edges: Edge[];
  cycleGroups?: number[][];
  maxChars?: number;
}

export function buildAiContextPack({
  workspacePath,
  focusFile,
  nodes,
  edges,
  cycleGroups = [],
  maxChars = 6000,
}: BuildAiContextPackParams): string {
  const byId = new Map<string, Node<MindMapNodeData>>();
  for (const n of nodes) byId.set(n.id, n);

  const fKey = String(focusFile.id);
  const callers = edges
    .filter((e) => e.target === fKey)
    .map((e) => byId.get(e.source)?.data.file.relPath)
    .filter((p): p is string => Boolean(p));
  const imports = edges
    .filter((e) => e.source === fKey)
    .map((e) => byId.get(e.target)?.data.file.relPath)
    .filter((p): p is string => Boolean(p));

  const focusCycles = cycleGroups.filter((grp) => grp.includes(focusFile.id));
  const lines: string[] = [
    `# AI Refactoring Context Pack`,
    ``,
    `- **Workspace:** ${wrapCodeSpan(escapeMarkdownCell(workspacePath))}`,
    `- **Focus File:** ${wrapCodeSpan(escapeMarkdownCell(focusFile.relPath))} (${escapeMarkdownCell(focusFile.language)})`,
    `- **Risk Metrics:** ${focusFile.usedByCount} callers · ${focusFile.importCount} imports · ${focusCycles.length} cycle group(s)`,
    ``,
    `## Direct Callers (Blast Radius)`,
    ...(callers.length > 0 ? callers.map((c) => `- ${wrapCodeSpan(escapeMarkdownCell(c))}`) : [`- _None_`]),
    ``,
    `## Direct Dependencies`,
    ...(imports.length > 0 ? imports.map((i) => `- ${wrapCodeSpan(escapeMarkdownCell(i))}`) : [`- _None_`]),
    ``,
    `## Cycle Warnings`,
    ...(focusCycles.length > 0
      ? focusCycles.map(
          (grp, idx) =>
            `- **Cycle ${idx + 1}:** ${grp
              .map((id) =>
                wrapCodeSpan(escapeMarkdownCell(byId.get(String(id))?.data.file.relPath ?? `#${id}`))
              )
              .join(' <-> ')}`
        )
      : [`- _No circular dependencies involving this file._`]),
    ``,
    `## Symbols in Focus`,
    ...(focusFile.symbols.length > 0
      ? focusFile.symbols.map(
          (s) =>
            `- ${wrapCodeSpan(`${escapeMarkdownCell(s.kind)} ${escapeMarkdownCell(s.name)}`)} (L${s.lineStart}-${s.lineEnd})`
        )
      : [`- _No symbols extracted._`]),
    ``,
  ];

  const full = lines.join('\n');
  if (full.length <= maxChars) return full;
  const suffix = '\n... [truncated to stay within AI token budget]\n';
  return full.slice(0, Math.max(0, maxChars - suffix.length)) + suffix;
}
