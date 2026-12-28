# Code MindMap — Studio Design System (MASTER)

## 1. Visual Identity & Surfaces
Code MindMap uses a precision developer-studio palette inspired by **Claude Warm Obsidian Dark** (default) paired with **Cream Paper Light**, optimized for long-running monolith inspection without high-glare eye fatigue.

| Token | Dark (`:root`) | Light (`html.light`) | Semantic Role |
|---|---|---|---|
| `--bg-canvas` | `#181817` | `#FAF9F5` | Primary ReactFlow / G6 / DSM workspace backdrop |
| `--bg-surface` | `#212120` | `#FFFFFF` | Top Studio Bar, Explorer Tree, Code Preview, Drawers |
| `--bg-elevated` | `#2A2A28` | `#F3F1EA` | Interactive toolbar controls, active node cards, popovers |
| `--bg-pill` | `#262624` | `#F3F1EA` | Symbol tags, segmented track |
| `--bg-pill-hover` | `#343430` | `#E7E4DA` | Button & menu-item hover state |
| `--border-subtle` | `#383834` | `#E3E0D6` | Hairline separators & idle borders |
| `--border-strong` | `#4A4A44` | `#CFC9BA` | Popovers, modals, high-emphasis cards |
| `--text-primary` | `#ECECE8` | `#1F1E1D` | Primary headings, filenames, focused labels (4.5:1+ contrast) |
| `--text-secondary` | `#C9C8C3` | `#4D4B47` | Secondary body copy, metrics |
| `--text-muted` | `#8E8D88` | `#807D76` | Folder paths, metadata captions |
| `--accent` | `#D97757` | `#C96442` | Brand terracotta focus border, primary CTA, active tab |
| `--accent-soft` | `rgba(217, 119, 87, 0.16)` | `rgba(201, 100, 66, 0.13)` | Active state fill & highlight halo |

### Semantic Architecture Health Tokens
| Token | Dark | Light | Meaning |
|---|---|---|---|
| `--status-ok` | `#4ADE80` | `#16A34A` | Healthy score (>=80), Roslyn ready, ALE connected, Verified Pro |
| `--status-warn` | `#FBBF24` | `#D97706` | Moderate score (50–79), High-impact Hubs (>=5 callers), Edit pulse |
| `--status-danger` | `#F87171` | `#DC2626` | Critical score (<50), Circular dependencies (SCC), Delete/Syntax errors |
| `--status-info` | `#38BDF8` | `#0284C7` | Incoming callers (`usedBy`), DSM acyclic links, Read pulse |
| `--status-god` | `#C084FC` | `#9333EA` | Oversized God files (>2 MB) |

---

## 2. Typography & Scale
- **UI Sans:** `"Inter", "Segoe UI", system-ui, sans-serif` (`12px` compact studio controls, `13.5px` card titles, `14px–20px` modal/welcome headings).
- **Monospace Code/Metrics:** `"JetBrains Mono", "Cascadia Code", "Consolas", monospace` (`tabular-nums` alignment for file counts, DSM weights, health scores).

---

## 3. Studio Shell Architecture (3-Zone Bar + Canvas Dock + 28px Status Bar)
1. **Top Studio Bar (`48px` / `h-12`):**
   - **Left Zone (Workspace):** Rounded app emblem + `Code MindMap`, Explorer toggle, `Open Folder`, `Re-index`.
   - **Center Zone (Navigation):** Segmented mode switcher (`Micro` default · `Macro` · `DSM`) + Command Palette trigger (`Ctrl+K`).
   - **Right Zone (Grouped Actions):**
     - `Analyze ▾` popover: `Health Audit`, `Blast Radius (Impact)`, `Trace Path`, `Full Graph (All Refs)`.
     - `Export ▾` popover: `Save as .md…`, `Copy Markdown`, `AI Context Pack`, `Copy MCP Config`.
     - `Preview` (`Ctrl+\`), Theme toggle, ALE Settings.
2. **Main Split Workspace:**
   - Collapsible `256px` Virtualized Explorer (`FileTreeSidebar`) on the left.
   - Center Canvas (`Micro` default for instant `<1.5s` onboarding even on 2,300+ file monoliths, with 1-click switch to `Macro` or `DSM`).
   - **Floating Micro Canvas Dock:** Bottom-center floating pill (`Fit View`, `Reset Focus`, `Impact`, `Trace Path`) keeps canvas controls close to the viewport.
   - Right contextual drawers: Shiki `CodePreview` (`460px`) or `HealthAuditDrawer` (`360px`).
3. **Bottom Studio Status Bar (`28px` / `h-7`):**
   - Workspace root + `files · edges · ms`, **Roslyn** state, clickable **Health Score** pill, **ALE Live Bridge** + `Follow: ON/PAUSED`, **License Tier**, and **Auto-Update** trigger.

---

## 4. Accessibility & Interaction Rules
- Every clickable `.cm-btn`, `.cm-btn-icon`, and `.cm-menu-item` sets `cursor: pointer`, `150ms` transitions, and visible `:focus-visible` outline (`2px solid var(--accent)`).
- Respect `@media (prefers-reduced-motion: reduce)`.
- Maintain 100% English UI copy and SVG Lucide icons (zero raw emoji icons).
