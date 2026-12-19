---
title: "Phase 3: Tauri Background Enrichment, Cache & UI Status"
status: done
---

# Phase 3: Tauri Background Enrichment, Cache & UI Status

## Overview

Connect `tools/roslyn-graph` to the Tauri backend as a non-blocking background enricher with disk caching, safe workspace-switch cancellation, clean fallback when MSBuild is unavailable, and a non-intrusive status badge in the React UI.

## Target Files

- `src-tauri/src/indexer/roslyn.rs` (new)
- `src-tauri/src/indexer/mod.rs`
- `src-tauri/src/main.rs`
- `src-tauri/tauri.conf.json` (if bundling sidecar/tool binary path)
- `src/types.ts`
- `src/App.tsx`

## Requirements

- [ ] Detect `.sln` (preferred, root-level first) or `.csproj` files in the workspace root after Stage 1 completes. If none exist, skip Roslyn completely.
- [ ] Implement Roslyn disk cache under `%TEMP%/code-mindmap-cache/<workspace-hash>.roslyn.json` keyed by a hash of `.sln`/`.csproj` paths + indexed `.cs` relative paths and `mtime_ms` values.
- [ ] On cache hit, merge cached Roslyn edges into `CodeGraph` immediately (no sidecar spawn) and emit `roslyn-status` = `ready`.
- [ ] On cache miss, spawn `roslyn-graph` asynchronously in a background task:
  - Track an `Arc<AtomicU64>` workspace generation ID in `AppState` so switching folders cancels/ignores stale Roslyn results.
  - Locate `roslyn-graph` binary (dev: `dotnet run` / built `tools/roslyn-graph/bin/.../roslyn-graph.exe`; release: bundled resource/sidecar) without blocking Stage 1.
  - Merge returned `(from, to, symbol)` edges into `CodeGraph` (matching via `file_by_rel_path` / `lower_path_to_id`), call `graph.rebuild_adjacency`, and save Roslyn cache.
  - Emit `roslyn-status` (`running` | `ready` | `unavailable` | `error`, with `edgeCount` / `message`) and `graph-enriched` Tauri events.
- [ ] Fallback cleanly: if `dotnet`/MSBuild is missing or `roslyn-graph` exits non-zero, emit `roslyn-status` = `unavailable` or `error` with a concise reason and keep Stage 1 Tree-sitter graph intact.
- [ ] Update `src/App.tsx` and `src/types.ts`:
  - Display a compact Roslyn status pill in the header (`Roslyn: Đang phân tích...`, `Roslyn: Sẵn sàng (+X edges)`, or `Roslyn: Dùng Tree-sitter`).
  - On `graph-enriched`, refresh `workspace` summary counts (`edgeCount`) and re-fetch neighbors for currently visible/focused nodes so new C# edges appear automatically.

## Implementation Steps

1. Create `src-tauri/src/indexer/roslyn.rs`:
   - `find_dotnet_target(root: &Path) -> Option<PathBuf>`
   - `roslyn_cache_key(target: &Path, files: &[FileNode]) -> u64`
   - `load_roslyn_cache` / `save_roslyn_cache`
   - `run_roslyn_sidecar(target: &Path, root: &Path) -> Result<RoslynGraphOutput, String>`
   - `merge_roslyn_edges(graph: &mut CodeGraph, output: &RoslynGraphOutput) -> usize`
2. Update `src-tauri/src/indexer/mod.rs` to export `pub mod roslyn;`.
3. Update `src-tauri/src/main.rs`:
   - Add `workspace_gen: Arc<AtomicU64>` to `AppState`.
   - After `index_workspace_cmd` stores the Stage 1 `CodeGraph` and returns `WorkspaceSummaryPayload`, spawn a background task if `find_dotnet_target(&root)` returns `Some(...)`.
   - Handle cache hit vs sidecar run, check `workspace_gen` before mutating `state.graph`, and emit `roslyn-status` + `graph-enriched`.
4. Update `src/types.ts` and `src/App.tsx`:
   - Add `RoslynStatusPayload` and `GraphEnrichedPayload`.
   - Subscribe to `roslyn-status` and `graph-enriched`, render header badge, and refresh active node neighbors when enrichment completes.

## Todo

- [ ] Implement `src-tauri/src/indexer/roslyn.rs` (target detection, cache key/IO, sidecar runner, edge merger)
- [ ] Wire background enrichment + generation guard + Tauri events in `src-tauri/src/main.rs`
- [ ] Add `roslyn-status` badge and `graph-enriched` neighbor refresh in `src/App.tsx` and `src/types.ts`
- [ ] Add Rust unit tests for `merge_roslyn_edges` and cache key invalidation

## Verification & Success Criteria

- `cargo test` in `D:\code-mindmap\src-tauri` passes.
- `npm run build` in `D:\code-mindmap` passes.
- End-to-end verification on `D:\Soft_v3`:
  - Stage 1 opens in `<5,000 ms`, UI is immediately interactive, header shows `Roslyn: Đang phân tích...`.
  - Background Roslyn finishes, header updates to `Roslyn: Sẵn sàng`, `edgeCount` increases, and expanding a `UserInterface` Form node shows accurate `Process` / `DataAccess` dependencies.
  - Re-opening `D:\Soft_v3` hits the Roslyn disk cache in `<2,000 ms`.
- End-to-end verification on `D:\code-mindmap`: no Roslyn process is spawned and no Roslyn badge error appears.
