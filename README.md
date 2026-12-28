# Code MindMap

**Local-first interactive code architecture mindmap, dependency matrix, and live neural telemetry explorer** built with **Tauri v2**, **Rust**, **Tree-sitter**, **AntV G6**, **React Flow**, and **Canvas2D**.

[![License: PolyForm Noncommercial 1.0.0](https://img.shields.io/badge/License-PolyForm%20Noncommercial%201.0.0-orange.svg)](LICENSE)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8D8?logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![Rust](https://img.shields.io/badge/Backend-Rust%202021-DEA584?logo=rust&logoColor=black)](https://www.rust-lang.org/)
[![React 19](https://img.shields.io/badge/Frontend-React%2019%20%2B%20TS-61DAFB?logo=react&logoColor=black)](https://react.dev/)

> **Usage Note:** Free for personal, academic, research, and non-commercial use. Repackaging, rewriting, or reselling this software for commercial gain is **prohibited** under the [PolyForm Noncommercial License 1.0.0](LICENSE).

---

## Key Features

### 1. Four Specialized Architecture Views
- **Micro View (Default):** Progressive focus-driven dependency canvas (`@xyflow/react` + ELK/custom spline routing) with impact blast-radius coloring (`depth 1..3`), shortest dependency path tracer, and inline symbol expansion (`<= 250` active nodes for responsive interaction).
- **Macro View:** Folder-level architecture cluster graph powered by **AntV G6 v5** with Tarjan SCC circular-dependency highlighting and drill-down into files.
- **DSM View (Dependency Structure Matrix):** High-speed HTML5 Canvas2D adjacency matrix sorted to surface upper-triangular circular dependencies (`cycleEdgeCount`).
- **Flow View (Mission-Control Neural Telemetry):** Pure 60 FPS Canvas2D engine featuring a **Vertical Hub Spine**, additive neon Bezier wires (`globalCompositeOperation = 'lighter'`), animated comet pulses across 4 real-data modes (`Overview`, `Impact Wave`, `Cycle Alert`, `Live Agent`), a top monospace HUD (`FILES | EDGES | ACTIVE | CYCLES | GOD | HEALTH`), and a collapsible 4-column **Telemetry Dock** (`LIVE LOG` | `MODULE LOAD` | `ACTIVE SOURCE` via Shiki | `HEALTH KPI`).

### 2. Sub-5 ms Fuzzy & Graph-Aware `Ctrl+K` Search
- Powered in-memory by **`nucleo-matcher`** on the unified `CodeGraph` with zero per-keystroke string allocations and zero UAC/Administrator privileges required.
- Supports CamelCase & subsequence matching (e.g. `ordfrm` -> `OrderForm.cs`) across files and AST symbols, combined with structured architecture filters:
  - `ext:cs,ts` — filter by file extension
  - `dir:Services/Orders` — filter by directory substring
  - `cycle:` / `cycle:false` — filter files participating in circular dependency SCCs
  - `god:` — filter oversized God files (`> 2 MB`)

### 3. Legacy Monolith & Polyglot Resilience
- **10 Languages via Tree-sitter (`0.25`):** TypeScript/TSX, JavaScript, Rust, Python, Java, C#, PHP, C, C++, and Go.
- **Legacy C# / .NET Hardening:** Multi-encoding decoding (`UTF-8`, `UTF-16`, `Windows-1252` via `encoding_rs`), syntax-error tolerant parsing, `*.Designer.cs` partial-class coalescing, `.csproj` / `App.config` / SQL stored-procedure metadata extraction, and optional background Roslyn semantic enrichment (`tools/`).
- **Scale & Persistence:** Parallel `.gitignore` + `.mindmapignore` traversal (`WalkBuilder::build_parallel`), virtualized file tree (`@tanstack/react-virtual`), and persistent SQLite WAL + FTS5 caching (`rusqlite`).

### 4. Architecture Health Audit & Built-in MCP Server
- **Health Audit (`0–100`):** Automatically flags circular dependency groups, hub bottlenecks, God files, dead-code candidates, and syntax warnings.
- **AI Agent Integration (`--mcp`):** Built-in JSON-RPC 2.0 `stdio` MCP server exposing `get_blast_radius`, `get_cycle_breakers`, and `export_module_pack` tools, plus one-click Markdown & AI Context Pack export.

---

## Architecture Overview

```mermaid
flowchart LR
    subgraph Frontend ["Tauri WebView (React 19 + Vite 6 + Tailwind v4)"]
        Micro["Micro Graph (@xyflow/react)"]
        Macro["Macro Clusters (@antv/g6 v5)"]
        DSM["DSM Matrix (Canvas2D)"]
        Flow["Neural Flow & Telemetry Dock (Canvas2D + Shiki)"]
        SearchUI["Ctrl+K Palette + Virtual Explorer Tree"]
    end

    subgraph Backend ["Rust Core (src-tauri)"]
        Walk["Parallel Walker (ignore + rayon)"]
        AST["AST & .NET Meta (tree-sitter + encoding_rs)"]
        Graph["CodeGraph (petgraph + Tarjan SCC + nucleo-matcher)"]
        DB["SQLite WAL + FTS5 (rusqlite)"]
        Watch["Live Watcher (notify v6)"]
        MCP["MCP stdio Server (--mcp)"]
    end

    Walk --> AST --> Graph --> DB
    Watch --> Graph
    Graph --> Frontend
    Graph --> MCP
```

---

## Quick Start & Build from Source

### Prerequisites
- **Node.js 20+** and `npm`
- **Rust toolchain** (`rustup` stable) and platform dependencies for [Tauri v2](https://v2.tauri.app/start/prerequisites/) (WebView2 & MSVC Build Tools on Windows)

### Commands
```bash
# 1. Install frontend dependencies
npm ci

# 2. Run TypeScript unit tests (30 tests, Node native strip-types runner)
npm test

# 3. Run Rust backend unit tests (37 tests)
cargo test --manifest-path src-tauri/Cargo.toml

# 4. Launch development app
npm run tauri dev

# 5. Build standalone release executable
npm run tauri build -- --no-bundle
```

---

## Connecting AI Agents via MCP

`code-mindmap` includes a zero-config local MCP `stdio` server. Add this block to your MCP client configuration (Claude Code, Cursor, Windsurf, etc.):

```json
{
  "mcpServers": {
    "code-mindmap": {
      "command": "path/to/code-mindmap.exe",
      "args": ["--mcp", "path/to/your/workspace"]
    }
  }
}
```

Available MCP tools:
- `get_blast_radius` — Reverse-caller BFS impact radius for any relative file path.
- `get_cycle_breakers` — Strongly connected circular dependency groups and candidate edges to break them.
- `export_module_pack` — Compact Markdown/JSON architecture pack for a target folder prefix.

---

## Acknowledgments & Open-Source Inspiration

This project was built by learning from and integrating exceptional work from the international and Chinese open-source communities:

- **[GG-hmg/search-everything](https://github.com/GG-hmg/search-everything)** *(MIT)* — Studied its non-admin, user-space fast query parser (`ext:`, `dir:`) and zero-allocation search hot-path architecture to shape our `Ctrl+K` upgrade without needing Windows Admin/MFT access.
- **[helix-editor/nucleo](https://github.com/helix-editor/nucleo)** *(MPL-2.0)* — Powers our `nucleo-matcher` sub-5 ms fuzzy subsequence and CamelCase search engine.
- **[antvis/G6](https://github.com/antvis/G6)** *(MIT, Ant Group)* — Powers our Macro architecture cluster view.
- **[xyflow/xyflow](https://github.com/xyflow/xyflow)** *(MIT)* — Powers our progressive Micro dependency canvas.
- **[tree-sitter/tree-sitter](https://github.com/tree-sitter/tree-sitter)** *(MIT)* — Powers multi-language AST extraction.
- **[BurntSushi/ripgrep](https://github.com/BurntSushi/ripgrep)** *(MIT / Unlicense)* — `ignore` crate for parallel `.gitignore`-aware repository scanning.
- **[Voidtools Everything](https://www.voidtools.com/)** — UX inspiration for instant developer file search ergonomics.

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the complete list of dependencies, licenses, and repository links.

---

## License

Copyright (c) 2026 **LeLong0606**.  
This project is licensed under the **[PolyForm Noncommercial License 1.0.0](LICENSE)** (`PolyForm-Noncommercial-1.0.0`).

- **Allowed:** Personal use, learning, academic research, internal non-profit use, and non-commercial forks/contributions with required notices preserved.
- **Not Allowed:** Commercial use, paid redistribution, commercial SaaS hosting, or rewriting/repackaging to sell without separate written permission from the Licensor.
