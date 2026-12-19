---
title: "Phase 1: Rust Tarjan SCC Cycle Detection & Payload"
status: completed
---

# Phase 1: Rust Tarjan SCC Cycle Detection & Payload

## Objective

Compute all files participating in circular dependency cycles (`SCC size >= 2`) directly on `CodeGraph` in Rust and expose them in `FullGraphPayload` and `src/types.ts`.

## Changes

### 1. `src-tauri/src/graph/model.rs`
- Add `pub fn find_cycle_file_ids(&self) -> Vec<FileId>` on `impl CodeGraph`:
  - Run iterative or recursive Tarjan's Strongly Connected Components (SCC) algorithm over `0..self.files.len()` using `self.imports`.
  - Collect every `FileId` belonging to any SCC with `scc.len() >= 2` (self-loops are already filtered in `rebuild_adjacency`).
  - Sort and deduplicate the resulting `Vec<FileId>` for deterministic output.
- Add unit test `find_cycle_file_ids_detects_scc_cycles_and_excludes_acyclic_nodes`:
  - Build a graph with `0 -> 1 -> 2 -> 0` (cycle) plus `3 -> 0` (acyclic caller) and `4 -> 5` (acyclic chain).
  - Assert `find_cycle_file_ids()` equals `vec![0, 1, 2]`.

### 2. `src-tauri/src/main.rs`
- Update `FullGraphPayload`:
  ```rust
  #[derive(Clone, Serialize)]
  #[serde(rename_all = "camelCase")]
  struct FullGraphPayload {
      nodes: Vec<FileNodePayload>,
      edges: Vec<ImpactEdgePayload>,
      total_symbols: usize,
      cycle_file_ids: Vec<FileId>,
  }
  ```
- In `get_full_graph_cmd`, compute `let cycle_file_ids = guard.find_cycle_file_ids();` and include it in `FullGraphPayload`.

### 3. `src/types.ts`
- Add `cycleFileIds: number[];` to `FullGraphPayload`.

## Verification

- Run `cargo test` inside `D:\code-mindmap\src-tauri` (use `BypassSandbox: true` if MSVC `cl.exe` requires it).
- Confirm all tests pass (`0 failed`), including `find_cycle_file_ids_detects_scc_cycles_and_excludes_acyclic_nodes`.
