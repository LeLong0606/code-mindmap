<div align="center">
  <img src="docs/assets/icon.png" width="112" height="112" alt="Code MindMap App Icon" />
  <h1>Code MindMap</h1>
  <p>
    <strong>Free, open-source, local-first code architecture mindmap, dependency structure matrix, and 60 FPS neural telemetry explorer</strong>
    <br />
    Built with Tauri v2, Rust, Tree-sitter, React 19, AntV G6, React Flow, and Canvas2D.
  </p>
  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="License: MIT" /></a>
    <a href="https://github.com/LeLong0606/code-mindmap/releases/latest"><img src="https://img.shields.io/badge/Release-v0.4.0-10B981.svg" alt="Latest Release v0.4.0" /></a>
    <a href="https://v2.tauri.app/"><img src="https://img.shields.io/badge/Tauri-v2-24C8D8?logo=tauri&logoColor=white" alt="Tauri v2" /></a>
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Backend-Rust%202021-DEA584?logo=rust&logoColor=black" alt="Rust" /></a>
    <a href="https://react.dev/"><img src="https://img.shields.io/badge/Frontend-React%2019%20%2B%20TS-61DAFB?logo=react&logoColor=black" alt="React 19" /></a>
  </p>
  <p>
    <a href="https://github.com/LeLong0606/code-mindmap/releases/latest">Download v0.4.0</a> ·
    <a href="https://github.com/LeLong0606/code-mindmap/releases/download/v0.3.0/code-mindmap-v0.3.0-demo-1080p.mp4">Watch Full HD 1080p Demo (MP4)</a> ·
    <a href="#screenshots">Screenshots</a> ·
    <a href="#connecting-ai-agents-via-mcp">MCP Server</a>
  </p>
</div>

---

## Full HD Demo Preview

> **100% Free & Open Source under the [MIT License](LICENSE)** — every view (`Micro`, `Macro`, `DSM`, `Flow`, `Full Graph`), unlimited workspace scale, Markdown/AI Context exports, and the built-in `--mcp` server are completely free with no license gates.

<div align="center">
  <a href="https://github.com/LeLong0606/code-mindmap/releases/download/v0.3.0/code-mindmap-v0.3.0-demo-1080p.mp4">
    <img src="docs/assets/demo-preview.gif" alt="Code MindMap Full HD Walkthrough Preview" width="960" />
  </a>
  <br />
  <sub>
    Click the preview above or download
    <a href="https://github.com/LeLong0606/code-mindmap/releases/download/v0.3.0/code-mindmap-v0.3.0-demo-1080p.mp4"><strong>code-mindmap-v0.3.0-demo-1080p.mp4 (1920×1080 Full HD)</strong></a>
    from Releases.
  </sub>
</div>

---

## Screenshots

### Neural Flow & Mission-Control Telemetry (`1920×1080`)
60 FPS Canvas2D Vertical Hub Spine, additive neon Bezier wires, real-data `Overview` / `Impact Wave` / `Cycle Alert` / `Live Agent` modes, explicit `Pause` / `Play` HUD toggle, and a 4-column **Telemetry Dock** (`LIVE LOG` · `MODULE LOAD` · `ACTIVE SOURCE` via Shiki · `HEALTH KPI`).

![Neural Flow View](docs/assets/01-neural-flow.png)

### Micro View & Inline Shiki Code Preview (`1920×1080`)
Progressive focus-driven dependency canvas (`@xyflow/react` + ELK Web Worker routing) with caller/import expansion, semantic zoom levels, and a 16 MB workspace-isolated Shiki preview drawer.

![Micro Focus View](docs/assets/02-micro-focus.png)

| Macro Architecture Clusters (`AntV G6 v5`) | Dependency Structure Matrix (`DSM Canvas2D`) |
| :---: | :---: |
| ![Macro Clusters View](docs/assets/03-macro-clusters.png) | ![DSM Matrix View](docs/assets/04-dsm-matrix.png) |
| **Sub-5 ms `Ctrl+K` Fuzzy Search** | **Architecture Health Audit (`0–100`)** |
| ![Ctrl+K Search Palette](docs/assets/05-command-palette.png) | ![Health Audit Drawer](docs/assets/06-health-audit.png) |

---

## Key Features

### 1. Four Specialized Architecture Views
- **Micro View (Default):** Progressive focus-driven dependency graph (`<= 250` active nodes; `<= 600` capped Full Graph mode) with non-blocking ELK Web Worker splines, blast-radius depth highlighting (`1..3` hops), shortest-path tracing, and inline AST symbol pills.
- **Macro View:** Folder-level architecture clusters built with **AntV G6 v5**, highlighting Tarjan SCC circular dependencies and supporting double-click drill-down into files.
- **DSM View (Dependency Structure Matrix):** Viewport-virtualized Canvas2D adjacency matrix sorted to isolate DAG dependencies in the lower triangle and surface circular cycles above the diagonal.
- **Flow View (Neural Telemetry):** High-contrast Canvas2D explorer with a Vertical Hub Spine, animated comet signals across 4 modes (`Overview`, `Impact Wave`, `Cycle Alert`, `Live Agent`), Pause/Play control, and live AI agent event streaming via ALE Bridge.

### 2. Sub-5 ms Fuzzy & Graph-Aware `Ctrl+K` Search
- Powered in-memory by **`nucleo-matcher`** on `CodeGraph` with bounded top-K ranking and zero Windows UAC/Administrator privileges required.
- Supports CamelCase & subsequence matching (e.g. `ordfrm` → `OrderForm.cs`) combined with structured filters:
  - `ext:cs,ts` — filter by file extension
  - `dir:src/components` — filter by path substring
  - `cycle:` / `cycle:false` — isolate circular dependency SCC files
  - `god:` — isolate oversized God files

### 3. Polyglot & Legacy Monolith Resilience + Security Hardening
- **10 Languages via Tree-sitter (`0.25`):** TypeScript/TSX, JavaScript, Rust, Python, Java, C#, PHP, C, C++, and Go.
- **Legacy C# / .NET Hardening:** Multi-encoding decoding (`UTF-8`, `UTF-16`, `Windows-1252`), error-tolerant syntax recovery, `*.Designer.cs` partial-class coalescing, `.csproj` / `App.config` / SQL proc metadata extraction, and optional **Workspace Trust** gated Roslyn semantic enrichment (`roslyn-graph.exe` placed alongside the app executable in release builds).
- **Security & Scale:** Strict Tauri CSP (`worker-src 'self' blob:`), confined file reads, SHA-256 keyed private SQLite WAL cache (`rusqlite`), non-blocking `spawn_blocking` IPC commands, `.gitignore` + `.mindmapignore` aware watcher, and Shiki/Mermaid breakout sanitization.

### 4. Architecture Health Audit & Built-in MCP Server
- **Health Audit (`0–100`):** Flags circular dependency SCCs, bottleneck hubs, God files, dead-code candidates, and syntax warnings.
- **AI Agent Integration (`--mcp`):** Built-in JSON-RPC 2.0 `stdio` MCP server exposing `get_blast_radius`, `get_cycle_breakers`, and `export_module_pack`, plus one-click Markdown and AI Context Pack exports.

---

## Architecture Overview

```mermaid
flowchart LR
    subgraph Frontend ["Tauri WebView (React 19 + Vite 6 + Tailwind v4)"]
        Micro["Micro Graph (@xyflow/react + ELK Worker)"]
        Macro["Macro Clusters (@antv/g6 v5)"]
        DSM["DSM Matrix (Virtualized Canvas2D)"]
        Flow["Neural Flow & Telemetry Dock (Canvas2D + Shiki)"]
        SearchUI["Ctrl+K Palette + Virtual Explorer Tree"]
    end

    subgraph Backend ["Rust Core (src-tauri)"]
        Walk["Parallel Walker (ignore + rayon)"]
        AST["AST & .NET Meta (tree-sitter + encoding_rs)"]
        Graph["CodeGraph (petgraph + Tarjan SCC + nucleo-matcher)"]
        DB["Private SQLite WAL Cache (rusqlite)"]
        Watch["Gitignore-Aware Watcher (notify v6)"]
        MCP["MCP stdio Server (--mcp)"]
    end

    Walk --> AST --> Graph --> DB
    Watch --> Graph
    Graph --> Frontend
    Graph --> MCP
```

---

## Download & Quick Start

### Prebuilt Binaries
Download the Windows installer (`.exe` / `.msi`) or portable zip from the [**Latest Release**](https://github.com/LeLong0606/code-mindmap/releases/latest).  
*(Optional for deep C# semantic solution graphs: build `tools/roslyn-graph` and place `roslyn-graph.exe` next to `code-mindmap.exe`, then click **Trust & Enable Roslyn** in the status bar.)*

### Build from Source

#### Prerequisites
- **Node.js 22+** and `npm`
- **Rust toolchain** (`rustup` stable) and [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/) (WebView2 & MSVC Build Tools on Windows)
- *(Optional)* **.NET 10 SDK** if building the `tools/roslyn-graph` semantic sidecar

#### Commands
```bash
# 1. Install frontend dependencies
npm ci

# 2. Run TypeScript & frontend unit tests (79 tests, Node native strip-types runner)
npm test

# 3. Typecheck and build frontend assets
npm run build

# 4. Run Rust backend unit tests (90 tests)
cargo test --manifest-path src-tauri/Cargo.toml

# 5. Launch desktop app in dev mode
npm run tauri dev

# 6. Build standalone release executable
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
- `export_module_pack` — Compact Markdown/JSON architecture pack constrained safely within the workspace.

---

## Acknowledgments & Open-Source Inspiration

- **[GG-hmg/search-everything](https://github.com/GG-hmg/search-everything)** *(MIT)* — Inspiration for user-space fast query parsing (`ext:`, `dir:`) and zero-allocation search ergonomics.
- **[helix-editor/nucleo](https://github.com/helix-editor/nucleo)** *(MPL-2.0)* — Sub-5 ms fuzzy subsequence and CamelCase search engine.
- **[antvis/G6](https://github.com/antvis/G6)** *(MIT)* — Macro architecture cluster graph engine.
- **[xyflow/xyflow](https://github.com/xyflow/xyflow)** *(MIT)* — Progressive Micro dependency canvas.
- **[tree-sitter/tree-sitter](https://github.com/tree-sitter/tree-sitter)** *(MIT)* — Multi-language AST extraction.
- **[BurntSushi/ripgrep](https://github.com/BurntSushi/ripgrep)** *(MIT / Unlicense)* — `ignore` crate for parallel `.gitignore`-aware repository traversal.

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the complete list of dependencies and notices.

---

## License

Copyright (c) 2026 **LeLong0606**.  
Released under the **[MIT License](LICENSE)**.
