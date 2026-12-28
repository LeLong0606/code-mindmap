import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Edge, Node } from '@xyflow/react';
import type { MindMapNodeData } from '../src/components/MindMapNode.tsx';
import { buildAiContextPack } from '../src/utils/exportMarkdown.ts';

function makeMindNode(id: number, relPath: string): Node<MindMapNodeData> {
  return {
    id: String(id),
    position: { x: 0, y: 0 },
    data: {
      file: {
        id,
        relPath,
        language: 'csharp',
        symbols: Array.from({ length: 12 }, (_, idx) => ({
          name: `HandleOrder_${idx}|Pipe`,
          kind: 'method',
          lineStart: idx * 10 + 1,
          lineEnd: idx * 10 + 9,
        })),
        importCount: 1,
        usedByCount: 2,
      },
      isFocus: id === 1,
      isPreview: false,
      onExpandImports: () => {},
      onExpandUsedBy: () => {},
      onSelectSymbol: () => {},
    },
  };
}

test('P4-T1: buildAiContextPack stays within maxChars, keeps cycle warnings, and escapes pipes', () => {
  const n0 = makeMindNode(0, 'DAL/OrderRepo.cs');
  const n1 = makeMindNode(1, 'BLL/OrderService.cs');
  const n2 = makeMindNode(2, 'UI/OrderForm.cs');
  const edges: Edge[] = [
    { id: 'e1', source: '2', target: '1' },
    { id: 'e2', source: '1', target: '0' },
  ];

  const full = buildAiContextPack({
    workspacePath: 'D:\\Soft_v3',
    focusFile: n1.data.file,
    nodes: [n0, n1, n2],
    edges,
    cycleGroups: [[0, 1]],
    maxChars: 5000,
  });
  assert.ok(full.includes('Cycle 1'));
  assert.ok(full.includes('HandleOrder_0\\|Pipe'));
  assert.ok(full.includes('UI/OrderForm.cs'));

  const capped = buildAiContextPack({
    workspacePath: 'D:\\Soft_v3',
    focusFile: n1.data.file,
    nodes: [n0, n1, n2],
    edges,
    cycleGroups: [[0, 1]],
    maxChars: 350,
  });
  assert.ok(capped.length <= 350);
  assert.ok(capped.includes('[truncated to stay within AI token budget]'));
});
