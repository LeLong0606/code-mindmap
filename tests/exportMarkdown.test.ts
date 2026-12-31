import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Edge, Node } from '@xyflow/react';
import type { MindMapNodeData } from '../src/components/MindMapNode.tsx';
import {
  buildAiContextPack,
  buildGraphMarkdown,
  escapeMarkdownCell,
  escapeMermaidLabel,
  wrapCodeSpan,
} from '../src/utils/exportMarkdown.ts';

const MALICIOUS_INPUT = 'evil`]%%<img src=x onerror=alert(1)>\n```\n| col |';

function makeNode(id: number, relPath: string, language = 'typescript', usedByCount = 0): Node<MindMapNodeData> {
  return {
    id: String(id),
    position: { x: 0, y: 0 },
    data: {
      file: {
        id,
        relPath,
        language,
        symbols: [
          {
            name: 'fn`]%%<img src=x onerror=alert(1)>\n```|sym',
            kind: 'function',
            lineStart: 1,
            lineEnd: 5,
          },
        ],
        importCount: 1,
        usedByCount,
      },
      isFocus: id === 1,
      isPreview: false,
      onExpandImports: () => {},
      onExpandUsedBy: () => {},
      onSelectSymbol: () => {},
    },
  };
}

test('P2-SEC-13: escapeMermaidLabel strips/escapes all Mermaid breakout and HTML injection characters', () => {
  const escaped = escapeMermaidLabel('dir"];alert(1)\n```<img src=x onerror=alert(1)>#foo;bar%%comment`');
  assert.equal(escaped.includes('\n'), false);
  assert.equal(escaped.includes('\r'), false);
  assert.equal(escaped.includes('"'), false);
  assert.equal(escaped.includes('['), false);
  assert.equal(escaped.includes(']'), false);
  assert.equal(escaped.includes('<'), false);
  assert.equal(escaped.includes('>'), false);
  assert.equal(escaped.includes('#'), false);
  assert.equal(escaped.includes(';'), false);
  assert.equal(escaped.includes('`'), false);
  assert.equal(escaped.includes('%%'), false);
});

test('P2-SEC-13: escapeMarkdownCell escapes backticks, angle brackets, pipes, and newlines', () => {
  const escaped = escapeMarkdownCell(MALICIOUS_INPUT);
  assert.equal(escaped.includes('\n'), false);
  assert.equal(escaped.includes('\r'), false);
  assert.equal(escaped.includes('<'), false);
  assert.equal(escaped.includes('>'), false);
  assert.match(escaped, /\\\|/);
  assert.doesNotMatch(escaped, /(^|[^\\])`/);
});

test('P2-SEC-13: wrapCodeSpan uses dynamic backtick fences longer than embedded runs and strips newlines', () => {
  const wrapped = wrapCodeSpan('a`b```c\r\nd`');
  assert.equal(wrapped.includes('\n'), false);
  assert.equal(wrapped.includes('\r'), false);
  assert.ok(wrapped.startsWith('```` '), `Expected 4-backtick opening fence, got: ${wrapped}`);
  assert.ok(wrapped.endsWith(' ````'), `Expected 4-backtick closing fence, got: ${wrapped}`);
});

test('P2-SEC-13: buildGraphMarkdown prevents breakout in Workspace header, Mermaid labels, hubs, cycles, and table', () => {
  const maliciousRepo = `D:\\repos\\${MALICIOUS_INPUT}`;
  const n1 = makeNode(1, `src/${MALICIOUS_INPUT}/index.ts`, 'ts|<img src=x>`\n', 6);
  const n2 = makeNode(2, 'src/other`]%%.ts', 'typescript', 2);
  const edges: Edge[] = [{ id: 'e1', source: '2', target: '1' }];

  const md = buildGraphMarkdown({
    workspacePath: maliciousRepo,
    viewMode: 'micro',
    nodes: [n1, n2],
    edges,
    focusId: 1,
    cycleGroups: [[1, 2]],
  });

  // Workspace header stays on a single line and does not allow unescaped HTML or fence breakout
  const workspaceLine = md.split('\n').find((l) => l.startsWith('- **Workspace:**'));
  assert.ok(workspaceLine, 'Expected Workspace header line');
  assert.equal(workspaceLine.includes('<img'), false);

  // Mermaid block must have exactly one opening ```mermaid and one closing ```
  const mermaidStart = md.indexOf('```mermaid\n');
  const mermaidEnd = md.indexOf('\n```\n', mermaidStart);
  assert.ok(mermaidStart !== -1 && mermaidEnd !== -1);
  const mermaidBody = md.slice(mermaidStart + '```mermaid\n'.length, mermaidEnd);
  assert.equal(mermaidBody.includes('```'), false, 'Mermaid body must not close code fence prematurely');
  assert.equal(mermaidBody.includes('<img'), false, 'Mermaid body must not contain raw <img tag');
  assert.equal(mermaidBody.includes('%%'), false, 'Mermaid body must not contain %% comment injection');

  // Table rows must remain single-line and not contain raw <img
  const tableRows = md
    .split('\n')
    .filter((l) => l.startsWith('| ') && !l.startsWith('| File |') && !l.startsWith('| --- |'));
  assert.equal(tableRows.length, 2);
  for (const row of tableRows) {
    assert.equal(row.includes('<img'), false);
  }
});

test('P2-SEC-13: buildAiContextPack keeps malicious paths/symbols inside code spans without raw HTML', () => {
  const n1 = makeNode(1, `src/${MALICIOUS_INPUT}/focus.ts`, 'typescript', 2);
  const n2 = makeNode(2, `src/${MALICIOUS_INPUT}/caller.ts`, 'typescript', 1);
  const pack = buildAiContextPack({
    workspacePath: `D:\\repos\\${MALICIOUS_INPUT}`,
    focusFile: n1.data.file,
    nodes: [n1, n2],
    edges: [{ id: 'e1', source: '2', target: '1' }],
    cycleGroups: [[1, 2]],
    maxChars: 8000,
  });

  assert.equal(pack.includes('<img'), false, 'Context pack must not contain raw <img HTML');
  const workspaceLine = pack.split('\n').find((l) => l.startsWith('- **Workspace:** '));
  assert.ok(workspaceLine, 'Expected Workspace line in context pack');
  const span = workspaceLine.slice('- **Workspace:** '.length);
  const openMatch = span.match(/^(`+)/);
  const closeMatch = span.match(/(`+)$/);
  assert.ok(openMatch && closeMatch && openMatch[1].length >= 2, 'Expected multi-backtick code span');
  assert.equal(openMatch[1].length, closeMatch[1].length, 'Opening and closing fence lengths must match');
  const inner = span.slice(openMatch[1].length, span.length - closeMatch[1].length);
  assert.equal(inner.includes(openMatch[1]), false, 'Inner content must not contain closing fence');
});
