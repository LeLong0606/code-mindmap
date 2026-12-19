---
title: "Phase 3: 100% English UI Standardization & Final Verification"
status: completed
---

# Phase 3: 100% English UI Standardization & Final Verification

## Objective

Standardize every user-facing string in `D:\code-mindmap\src` to natural, consistent English and run full build/test verification including the release `.exe`.

## Audit Findings (`D:\code-mindmap\src\App.tsx`)

All other components (`CodePreview.tsx`, `CommandPalette.tsx`, `MindMapNode.tsx`, `ElkSplineEdge.tsx`) are already 100% English. Only 7 lines in `src/App.tsx` (lines 1834–1897) contain Vietnamese copy:

| Line | Current Vietnamese Copy | English Replacement |
|---|---|---|
| `1834` | `Đang tải Full Refs & Objects và tính bố cục...` | `Loading Full Refs & Objects and computing layout…` |
| `1864` | `Tải toàn bộ đồ thị (Full Refs & Objects)?` | `Load Full Graph (Refs & Objects)?` |
| `1867–1875` | `Workspace hiện có {files} và {refs}.` | `This workspace contains {files} and {refs}.` |
| `1878` | `Hiển thị toàn bộ file, cạnh liên kết và đầy đủ danh sách Object cùng lúc có thể tiêu tốn nhiều RAM/CPU và gây chậm trên repo lớn.` | `Rendering every file, dependency edge, and symbol simultaneously may use significant RAM/CPU and feel slow on large repositories.` |
| `1889` | `Hủy` | `Cancel` |
| `1897` | `Tiếp tục tải` | `Continue` |

## Verification Sweep

1. **Zero Vietnamese Diacritics Check**:
   - Run PowerShell scan across `D:\code-mindmap\src\**\*.ts*` for Vietnamese diacritic characters — must return `0` matches.
2. **Rust Tests**:
   - Run `cargo test` in `D:\code-mindmap\src-tauri` — all tests must pass (`0 failed`).
3. **Frontend & Release Build**:
   - Run `npm run tauri build` in `D:\code-mindmap` (ensure `code-mindmap.exe` is closed so output is not locked).
   - Confirm exit code `0` and output `D:\code-mindmap\src-tauri\target\release\code-mindmap.exe`.
