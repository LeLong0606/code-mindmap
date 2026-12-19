---
title: "Full Graph Pro (Semantic Zoom + Architecture Filters) & 100% English UI"
description: "Add Tarjan SCC circular dependency detection in Rust, Macro/Micro Semantic Zoom in MindMapNode, instant Full Graph banner toggles (Hide Orphans, Cycles, Hubs), and standardize all UI copy to English."
status: completed
priority: P1
effort: "0.5d"
tags: [rust, react, reactflow, semantic-zoom, tarjan, i18n]
created: 2026-12-19
---

# Full Graph Pro & 100% English UI

## Overview

`code-mindmap` currently renders every symbol pill and footer control in Full Graph mode regardless of zoom scale, offers no instant filtering for isolated files, circular dependencies, or high-blast-radius hubs, and still contains 7 Vietnamese UI strings in the Full Graph warning modal and loading overlay (`src/App.tsx:1834-1897`).

This plan delivers:
1. **Tarjan SCC Cycle Detection (Rust)** — `<1ms` in-memory detection of circular import dependencies returned in `FullGraphPayload.cycleFileIds`.
2. **Macro/Micro Semantic Zoom & Instant Architecture Filters (React)** — Boolean zoom selector (`transform[2] < 0.45`) in `MindMapNode` for crisp bird's-eye readability plus instant `Hide Orphans (N)`, `Cycles (N)`, and `Hubs (N)` banner toggles without re-running ELK layout.
3. **100% English UI Standardization** — Replace all remaining Vietnamese UI copy with concise English and verify zero Vietnamese diacritics remain in `src/`.

## Architecture

```mermaid
flowchart LR
    G[(CodeGraph in RAM)] -->|"Tarjan SCC (<1ms)"| FG["get_full_graph_cmd<br/>nodes + edges + cycleFileIds"]
    FG --> UI["Full Graph Banner<br/>Hide Orphans · Cycles · Hubs"]
    UI -->|"Instant hidden / dim / badge (no ELK rerun)"| RF["ReactFlow Canvas"]
    Z["Viewport Zoom < 0.45"] -->|"Boolean selector"| MZ["Macro Card<br/>Filename + Counts + CYCLE/HUB"]
    Z2["Viewport Zoom >= 0.45"] -->|"Boolean selector"| DZ["Micro Card<br/>Full Symbols + Expand Footer"]
```

## Goals

| # | Goal | Priority |
|---|---|---|
| 1 | Detect all circular dependency files via Tarjan SCC in `<1ms` with unit test coverage | P1 |
| 2 | Enable Macro/Micro Semantic Zoom in Full Graph without per-frame React re-renders | P1 |
| 3 | Add instant `Hide Orphans (N)`, `Cycles (N)`, and `Hubs (N)` toggles on the Full Graph banner | P1 |
| 4 | Ensure 100% of UI text across `src/` is in English (zero Vietnamese diacritics remaining) | P1 |

## Phases

| # | Phase | Status |
|---|---|---|
| 1 | [Phase 1: Rust Tarjan SCC Cycle Detection & Payload](./phase-01-rust-cycle-detection.md) | Completed |
| 2 | [Phase 2: Semantic Zoom & Instant Architecture Filters](./phase-02-semantic-zoom-and-filters.md) | Completed |
| 3 | [Phase 3: 100% English UI Standardization & Final Verification](./phase-03-english-ui-and-verification.md) | Completed |

## Success Criteria

- [x] `cargo test` inside `D:\code-mindmap\src-tauri` passes 100%, including the new Tarjan SCC unit test.
- [x] Zooming out below `0.45` in Full Graph switches cards to Macro view (filename + summary counts + `CYCLE`/`HUB` badge); zooming in `>= 0.45` restores full symbol pills.
- [x] Full Graph banner displays instant toggles `Hide Orphans (N)`, `Cycles (N)`, and `Hubs (N)` with accurate counts and zero ELK re-layout delay.
- [x] Diacritic scan across `D:\code-mindmap\src` returns zero Vietnamese characters.
- [x] `npm run build` and `npm run tauri build` exit with code `0` and produce `D:\code-mindmap\src-tauri\target\release\code-mindmap.exe`.

## Risks & Fallbacks

- **Zoom re-render thrashing**: Subscribing directly to numeric `s.transform[2]` inside `MindMapNode` would re-render all cards every animation frame. Mitigated strictly by using a boolean selector `useStore((s) => s.transform[2] < 0.45)` so React re-renders only once when crossing `0.45`.
- **Visual gaps when hiding orphans**: Using ReactFlow `node.hidden = true` preserves ELK layout coordinates and mental map with `<10ms` toggle latency.

<!-- slug: full-graph-pro-and-en-ui -->
