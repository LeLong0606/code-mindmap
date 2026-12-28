# Third-Party Notices & Open-Source Inspiration

`Code MindMap` (`https://github.com/LeLong0606/code-mindmap`) is built on top of outstanding open-source libraries, Rust crates, and engineering research from global and Chinese developer communities. We gratefully acknowledge every project below.

---

## 1. Architectural & Engineering Inspiration

| Project | Authors / Maintainers | License | How It Inspired `Code MindMap` |
| :--- | :--- | :--- | :--- |
| **[GG-hmg/search-everything](https://github.com/GG-hmg/search-everything)** (`pts`) | GG-hmg | MIT | Inspired our non-admin, user-space query filter design (`ext:`, `dir:`, `cycle:`, `god:`) and zero-allocation hot-path search discipline without requiring Windows UAC/MFT elevation. |
| **[helix-editor/nucleo](https://github.com/helix-editor/nucleo)** (`nucleo-matcher`) | Pascal Kuthe & Helix Contributors | MPL-2.0 | Direct Cargo dependency powering sub-5 ms fuzzy subsequence and CamelCase matching (`ordfrm -> OrderForm.cs`) across files and AST symbols in `Ctrl+K`. |
| **[antvis/G6](https://github.com/antvis/G6)** (`@antv/g6`) | AntV Team (Ant Group) | MIT | Direct dependency powering Macro Architecture cluster visualization and folder grouping. |
| **[xyflow/xyflow](https://github.com/xyflow/xyflow)** (`@xyflow/react`) | webkid / xyflow Team | MIT | Direct dependency powering the interactive Micro progressive dependency canvas. |
| **[tree-sitter/tree-sitter](https://github.com/tree-sitter/tree-sitter)** | Max Brunsfeld & Contributors | MIT | Direct Rust dependency powering fast, error-tolerant multi-language AST extraction across 10 languages. |
| **[BurntSushi/ripgrep](https://github.com/BurntSushi/ripgrep)** (`ignore`) | Andrew Gallant (BurntSushi) | MIT / Unlicense | Direct `ignore` crate powering parallel, `.gitignore`-respecting directory traversal (`WalkBuilder::build_parallel`). |
| **[Voidtools Everything](https://www.voidtools.com/)** | David Carpenter | Freeware (Closed-Source) | UX inspiration for instant local file-lookup ergonomics (our implementation stays 100% user-space without NTFS `$MFT`/Admin privileges). |
| **[Model Context Protocol (MCP)](https://modelcontextprotocol.io/)** | Anthropic & Open Standard Contributors | MIT | JSON-RPC 2.0 `stdio` standard used by our built-in `--mcp <workspace>` server (`get_blast_radius`, `get_cycle_breakers`, `export_module_pack`). |
| **DSM & Tarjan's SCC** | Donald Steward / Robert Tarjan | Classical Algorithms | Theoretical foundation for Dependency Structure Matrix (DSM) clustering and strongly-connected circular dependency detection (`src-tauri/src/graph/dsm.rs`). |

---

## 2. Frontend Dependencies (`package.json`)

| Package | Repository / Homepage | License |
| :--- | :--- | :--- |
| `react`, `react-dom` | https://github.com/facebook/react | MIT |
| `@tauri-apps/api`, `@tauri-apps/plugin-process`, `@tauri-apps/plugin-updater` | https://github.com/tauri-apps/tauri | MIT / Apache-2.0 |
| `@xyflow/react` | https://github.com/xyflow/xyflow | MIT |
| `@antv/g6` | https://github.com/antvis/G6 | MIT |
| `elkjs` | https://github.com/kieler/elkjs | EPL-2.0 |
| `shiki` | https://github.com/shikijs/shiki | MIT |
| `@tanstack/react-virtual` | https://github.com/TanStack/virtual | MIT |
| `lucide-react` | https://github.com/lucide-icons/lucide | ISC |
| `tailwindcss`, `@tailwindcss/vite` | https://github.com/tailwindlabs/tailwindcss | MIT |

---

## 3. Rust Backend Crates (`src-tauri/Cargo.toml`)

| Crate | Repository / Homepage | License |
| :--- | :--- | :--- |
| `tauri`, `tauri-build`, `tauri-plugin-process`, `tauri-plugin-updater` | https://github.com/tauri-apps/tauri | MIT / Apache-2.0 |
| `nucleo-matcher` | https://github.com/helix-editor/nucleo | MPL-2.0 |
| `tree-sitter` & language grammars (`typescript`, `javascript`, `rust`, `python`, `java`, `c-sharp`, `php`, `c`, `cpp`, `go`) | https://github.com/tree-sitter/tree-sitter | MIT |
| `rusqlite` (`bundled` SQLite + WAL + FTS5) | https://github.com/rusqlite/rusqlite | MIT |
| `petgraph` | https://github.com/petgraph/petgraph | MIT / Apache-2.0 |
| `ignore` | https://github.com/BurntSushi/ripgrep | Unlicense / MIT |
| `rayon` | https://github.com/rayon-rs/rayon | MIT / Apache-2.0 |
| `crossbeam-channel` | https://github.com/crossbeam-rs/crossbeam | MIT / Apache-2.0 |
| `notify` | https://github.com/notify-rs/notify | CC0-1.0 |
| `encoding_rs` | https://github.com/hsivonen/encoding_rs | Apache-2.0 / MIT |
| `quick-xml` | https://github.com/tafia/quick-xml | MIT |
| `serde`, `serde_json` | https://github.com/serde-rs/serde | MIT / Apache-2.0 |
| `rfd` | https://github.com/PolyMeilex/rfd | MIT |
| `ed25519-dalek` | https://github.com/dalek-cryptography/curve25519-dalek | BSD-3-Clause |
| `base64` | https://github.com/marshallpierce/rust-base64 | MIT / Apache-2.0 |
