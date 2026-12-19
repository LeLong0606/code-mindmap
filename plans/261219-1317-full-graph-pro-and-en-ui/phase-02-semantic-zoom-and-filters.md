---
title: "Phase 2: Semantic Zoom & Instant Architecture Filters"
status: completed
---

# Phase 2: Semantic Zoom & Instant Architecture Filters

## Objective

Make Full Graph readable at any zoom level via Macro/Micro Semantic Zoom and give users instant toggles for hiding isolated files (`Orphans`), inspecting circular dependencies (`Cycles`), and spotting high-impact files (`Hubs`).

## Changes

### 1. `src/components/MindMapNode.tsx`
- Import `useStore` from `'@xyflow/react'`.
- Extend `MindMapNodeData`:
  - `isCycle?: boolean;`
  - `isHub?: boolean;`
- Inside `MindMapNode`:
  - Add `const isMacroZoom = useStore((s) => s.transform[2] < 0.45);`
  - Compute `const macroMode = Boolean(showAllSymbols && isMacroZoom);` (keeps Focus/Impact/Path cards unchanged).
  - Highlight styling priority:
    - `isCycle` -> border `#F87171` + badge `CYCLE`
    - `isHub` -> border `#FBBF24` + badge `HUB`
  - When `macroMode` is `true`:
    - Render enlarged filename (`text-[15.5px] font-semibold`) + directory path + single compact metrics line (`{file.usedByCount} callers · {file.importCount} imports`).
    - Hide symbol pills and expand/collapse footer buttons to eliminate visual clutter and reduce DOM paint cost when zoomed out.
  - When `macroMode` is `false`:
    - Render standard full symbol pills and footer controls as before.

### 2. `src/App.tsx`
- Extend `fullGraphMode` state:
  ```ts
  {
    fileCount: number;
    edgeCount: number;
    symbolCount: number;
    cycleFileIds: number[];
    orphanCount: number;
    hubCount: number;
  }
  ```
- Add filter state:
  - `const [hideOrphans, setHideOrphans] = useState(false);`
  - `const [fullGraphLens, setFullGraphLens] = useState<'none' | 'cycles' | 'hubs'>('none');`
- Reset `hideOrphans` (`false`) and `fullGraphLens` (`'none'`) whenever entering/exiting Full Graph.
- Compute `orphanCount` (`importCount === 0 && usedByCount === 0`) and `hubCount` (`usedByCount >= 5`) inside `loadFullGraph` from `payload.nodes`.
- Update the Full Graph banner with 3 English toggle buttons:
  - `Hide Orphans ({fullGraphMode.orphanCount})`
  - `Cycles ({fullGraphMode.cycleFileIds.length})` (disabled if `0`)
  - `Hubs ({fullGraphMode.hubCount})` (disabled if `0`)
- Apply node updates in `useEffect` (without triggering `rebalanceAllColumns`):
  - `hidden: Boolean(fullGraphMode && hideOrphans && n.data.file.importCount === 0 && n.data.file.usedByCount === 0)`
  - `isCycle: fullGraphMode && fullGraphLens === 'cycles' && cycleSet.has(fid)`
  - `isHub: fullGraphMode && fullGraphLens === 'hubs' && n.data.file.usedByCount >= 5`
  - Dim non-matching nodes when `fullGraphLens !== 'none'` and `focusId === null`.
- Update `styledEdges`:
  - When `fullGraphMode && fullGraphLens === 'cycles'`: highlight edges where both `source` and `target` are in `cycleSet` (`stroke: '#F87171'`, `animated: true`, `strokeWidth: 2.2`, `opacity: 1`, `isHighlighted: true`), and dim non-cycle edges (`opacity: 0.08`).
  - When `fullGraphMode && hideOrphans`: ReactFlow automatically hides edges connected to hidden nodes.

## Verification

- Verify `npm run build` compiles with zero TypeScript or Vite errors.
- Manual check criteria: zooming below `0.45` collapses cards cleanly to Macro mode; toggling `Hide Orphans`, `Cycles`, and `Hubs` updates immediately with zero ELK re-layout delay.
