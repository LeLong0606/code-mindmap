---
title: "Phase 1: Fast Filter, Encoding Safety & Live Progress"
status: done
---

# Phase 1: Fast Filter, Encoding Safety & Live Progress

## Overview

Eliminate Stage 1 hangs and noise on large legacy C# repositories (`D:\Soft_v3`) so initial workspace opening completes in `<5,000 ms` with live UI progress and zero generated/vendor bloat.

## Target Files

- `src-tauri/src/indexer/mod.rs`
- `src-tauri/src/indexer/lang.rs`
- `src-tauri/src/main.rs`
- `src/types.ts`
- `src/App.tsx`

## Requirements

- [ ] Expand `SKIP_DIRS` in `src-tauri/src/indexer/mod.rs` to skip `.NET`/legacy directories: `packages`, `backups`, `Lib`, `tmp_review`, `.nuget`, `Service References`, `Web References`, `CrystalReports`, `DatasetReports` (case-insensitive directory name matching).
- [ ] Skip generated C# files by suffix (case-insensitive): `*.Designer.cs`, `*.g.cs`, `*.g.i.cs`, `*.generated.cs`, `*.AssemblyInfo.cs`.
- [ ] Support `.mindmapignore` via `WalkBuilder::add_custom_ignore_filename(".mindmapignore")`.
- [ ] Replace `fs::read_to_string(&abs_path).unwrap_or_default()` with `fs::read(&abs_path)` + `String::from_utf8_lossy(&bytes)` so legacy Windows-1252/1258/UTF-16 C# files are not silently dropped.
- [ ] Reuse `tree_sitter::Parser` per Rayon worker thread (`map_init` in `src-tauri/src/indexer/mod.rs` + helper in `src-tauri/src/indexer/lang.rs`) instead of instantiating a parser per file.
- [ ] Wire `crossbeam_channel` progress reporting in `index_workspace_cmd` (`src-tauri/src/main.rs`), emitting throttled `index-progress` Tauri events (`{ scanned, total }`, e.g., every 50 files or 100ms).
- [ ] Listen to `index-progress` in `src/App.tsx` and render a live progress bar + file counter while `indexing === true`.

## Implementation Steps

1. Update `src-tauri/src/indexer/mod.rs`:
   - Expand `SKIP_DIRS` and make directory check case-insensitive (`eq_ignore_ascii_case`).
   - Add `is_generated_file(path: &Path) -> bool` helper and filter out generated C# suffixes during walk.
   - Add `.add_custom_ignore_filename(".mindmapignore")` on `WalkBuilder`.
   - Update parallel parse loop to track atomic `scanned` counter, send throttled `IndexProgress` updates, read bytes with `from_utf8_lossy`, and reuse thread-local `Parser` instances.
2. Update `src-tauri/src/indexer/lang.rs`:
   - Expose `parse_file_ast_with_parser(parser: &mut Parser, lang: SupportedLang, source: &str) -> ParsedFile` while keeping `parse_file_ast` as a thin wrapper for existing callers/tests.
3. Update `src-tauri/src/main.rs`:
   - Accept `app: tauri::AppHandle` in `index_workspace_cmd`.
   - Create `crossbeam_channel::unbounded::<IndexProgress>()`, spawn a lightweight relay thread emitting `app.emit("index-progress", ...)` on updates, and pass `Some(&tx)` to `index_workspace`.
4. Update `src/types.ts` and `src/App.tsx`:
   - Add `IndexProgressPayload` type (`{ scanned: number; total: number }`).
   - Subscribe to `index-progress` via `listen(...)` and display a progress bar + count in the indexing overlay/header.

## Todo

- [ ] Update `SKIP_DIRS`, generated-file filter, `.mindmapignore`, and `from_utf8_lossy` in `src-tauri/src/indexer/mod.rs`
- [ ] Add reusable `Parser` API in `src-tauri/src/indexer/lang.rs` and wire Rayon `map_init` + progress counter
- [ ] Emit `index-progress` events from `index_workspace_cmd` in `src-tauri/src/main.rs`
- [ ] Render live progress bar in `src/App.tsx`
- [ ] Add unit test in `src-tauri/src/indexer/mod.rs` verifying `*.Designer.cs` and `packages/` are excluded and non-UTF8 bytes still parse

## Verification & Success Criteria

- Run `cargo test` in `D:\code-mindmap\src-tauri` — all tests pass.
- Run `npm run build` in `D:\code-mindmap` — TypeScript + Vite build succeeds.
- Open `D:\Soft_v3` in the app:
  - Stage 1 completes in `<5,000 ms` (`durationMs < 5000`).
  - Progress bar updates smoothly during scan.
  - Search/file list contains zero `*.Designer.cs`, `packages/`, `backups/`, `Lib/`, or `tmp_review/` entries.
