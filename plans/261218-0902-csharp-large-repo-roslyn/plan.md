---
title: "Fix code-mindmap on Large Legacy C# Solutions (D:\\Soft_v3)"
description: "Two-stage indexing architecture: fast noise filtering + live Tree-sitter progress (<5s stage 1) and background Roslyn batch sidecar for 100% accurate C# class dependency edges."
status: completed
priority: P1
effort: "2-3d"
tags: [rust, tauri, react, csharp, roslyn, performance, indexing]
created: 2026-12-18
---

# Fix code-mindmap on Large Legacy C# Solutions (`D:\Soft_v3`)

## Overview

`code-mindmap` currently hangs when opening large legacy C#/.NET solutions like `D:\Soft_v3` (`SCTVSoft.sln`, 11,738 files / ~1.73 GB, 3,664 `.cs` files) because:
1. `SKIP_DIRS` in `src-tauri/src/indexer/mod.rs` misses legacy .NET folders (`packages`, `backups`, `Lib`, `tmp_review`, `.nuget`, `Service References`, `Web References`, `CrystalReports`, `DatasetReports`) and does not skip generated files (`*.Designer.cs`, `*.g.cs`, `*.generated.cs`, `*.AssemblyInfo.cs`).
2. `fs::read_to_string().unwrap_or_default()` silently drops non-UTF-8 legacy C# files, and `parse_file_ast` allocates a new `tree_sitter::Parser` per file.
3. `index_workspace_cmd` in `src-tauri/src/main.rs` passes `progress: None` to `index_workspace`, leaving the React UI without progress feedback.
4. `resolve_import` only matches `using` directives against file stems (`stem_index`), which fails to capture actual C# class-to-class dependencies.

This plan implements a **2-stage indexing architecture**:
- **Stage 1 (<5s)**: Aggressive noise filtering, encoding-safe reading, parser reuse, `.mindmapignore` support, and real-time `index-progress` events so the user can search and preview files immediately.
- **Stage 2 (Background)**: A lightweight Roslyn batch CLI (`tools/roslyn-graph`) using `MSBuildLocator` + `MSBuildWorkspace` extracts exact C# semantic edges, caches them on disk, merges them into `CodeGraph`, and exits cleanly so RAM is not held indefinitely.

## Architecture

```mermaid
flowchart LR
    U[User opens D:\Soft_v3] --> F[1. Fast Filter<br/>Skip packages, backups, Lib,<br/>*.Designer.cs, *.g.cs]
    F --> TS[2. Tree-sitter Pass <5s<br/>+ Tauri index-progress]
    TS --> UI[UI ready immediately:<br/>Search / Preview / MindMap]
    TS -.->|Detects .sln/.csproj| R[3. Background Roslyn Batch CLI<br/>MSBuildWorkspace SemanticModel]
    R -->|JSON edges + exit| G[(CodeGraph + Disk Cache)]
    G -->|graph-enriched + roslyn-status| UI
    R -.->|Missing MSBuild / Load error| FB[Fallback: keep Tree-sitter<br/>+ non-blocking UI badge]
```

## Extension Trace

The plan introduces a narrow background enrichment seam `enrich_workspace_async(root, graph_handle, app_handle)` in `src-tauri/src/indexer/roslyn.rs` (invoked from `main.rs` after Stage 1).
- **Stable contract**: Stage 1 always returns `CodeGraph` synchronously in <5s; optional background enrichers take `(root, WorkspaceCacheKey)` and emit `(Vec<RefEdge>, EnricherStatus)` to merge into `CodeGraph` and rebuild adjacency.
- **Next credible variant**: Adding a second language semantic enricher (e.g., `tsserver` / `rust-analyzer` batch) would add one branch matching workspace markers (`.sln`/`.csproj` vs `tsconfig.json`) and one small runner module, without changing Stage 1, `CodeGraph`, or UI event contracts (`graph-enriched`, `roslyn-status` generalized if needed later).
- **Scope discipline**: Keep only the concrete C# Roslyn implementation now—no speculative plugin registry, generic LSP JSON-RPC client, or config layer.

## Goals

| # | Goal | Priority |
|---|------|----------|
| 1 | Stage 1 (Tree-sitter + filtering + progress) opens `D:\Soft_v3` in `<5,000 ms` without UI freeze | P1 |
| 2 | Exclude generated/vendor noise (`*.Designer.cs`, `packages/`, `backups/`, `Lib/`, `tmp_review/`) | P1 |
| 3 | Extract 100% accurate C# class-to-class dependency edges via background Roslyn batch CLI | P1 |
| 4 | Cache Roslyn edges on disk (<2s warm reopen) and fall back cleanly on non-C# repos or missing MSBuild | P1 |

## Phases

| # | Phase | Status |
|---|-------|--------|
| 1 | [Phase 1: Fast Filter, Encoding Safety & Live Progress](./phase-01-fast-filter-and-progress.md) | Completed |
| 2 | [Phase 2: Roslyn Batch Sidecar CLI](./phase-02-roslyn-batch-sidecar.md) | Completed |
| 3 | [Phase 3: Tauri Background Enrichment, Cache & UI Status](./phase-03-tauri-enrichment-and-ui.md) | Completed |

## Success Criteria

- [ ] Opening `D:\Soft_v3` completes Stage 1 in `<5,000 ms` (`WorkspaceSummaryPayload.durationMs`) with live progress bar updates.
- [ ] Indexed file list for `D:\Soft_v3` contains zero `*.Designer.cs` / `*.g.cs` / `*.generated.cs` files and zero files under `packages/`, `backups/`, `Lib/`, `tmp_review/`.
- [ ] `tools/roslyn-graph` loads `D:\Soft_v3\SCTVSoft.sln` and produces accurate cross-file edges (e.g., `UserInterface` forms referencing `Process` / `DataAccess` classes).
- [ ] Warm reopen of `D:\Soft_v3` hits Roslyn disk cache in `<2,000 ms` without re-invoking MSBuild.
- [ ] Opening a non-C# repo (e.g., `D:\code-mindmap`) does not spawn Roslyn and behaves normally.

## Risks & Fallbacks

- **Legacy `.csproj` MSBuild compatibility**: `D:\Soft_v3\SCTVSoft.sln` targets legacy .NET Framework WinForms (`CrystalReports`, `Web References`). Verified host has `.NET SDK 10.0.403` and `Visual Studio 18 Enterprise` (`MSBuild 18.9.15`). If `MSBuildWorkspace` fails on specific legacy projects, Phase 2 skips failed projects gracefully and Phase 3 surfaces `unavailable`/`error` status while keeping Stage 1 Tree-sitter functional.

<!-- slug: csharp-large-repo-roslyn -->
