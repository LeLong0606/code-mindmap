use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use crossbeam_channel::{bounded, Sender};
use serde::Serialize;

use crate::bridge::LiveFileEvent;
use crate::graph::cluster::{flatten_cached_workspace_tree, WorkspaceTreeRow};
use crate::graph::model::{
    to_file_payload, CodeGraph, FileId, FileNodePayload, ImpactEdgePayload, SearchHit,
};
use crate::graph::search::SearchScratch;

pub const LIVE_EVENT_RING_CAP: usize = 256;
pub const FLOW_MAX_NODES: usize = 140;
pub const FLOW_MAX_EDGES: usize = 420;

/// Fixed-capacity ring buffer for live telemetry events, evicting the oldest
/// slot when full and coalescing duplicate `(rel_path, action)` bursts.
pub struct LiveEventRingBuffer {
    buf: VecDeque<LiveFileEvent>,
}

impl Default for LiveEventRingBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveEventRingBuffer {
    pub fn new() -> Self {
        Self {
            buf: VecDeque::with_capacity(LIVE_EVENT_RING_CAP),
        }
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn push(&mut self, ev: LiveFileEvent) {
        if self.buf.len() >= LIVE_EVENT_RING_CAP {
            self.buf.pop_front();
        }
        self.buf.push_back(ev);
    }

    /// Drains all buffered events into `out`, coalescing duplicate `(rel_path, action)`
    /// pairs while keeping the latest timestamp/agent/provider in chronological order.
    pub fn drain_coalesced(&mut self, out: &mut Vec<LiveFileEvent>) {
        out.clear();
        if self.buf.is_empty() {
            return;
        }
        let mut seen: HashSet<(&str, &str)> = HashSet::with_capacity(self.buf.len());
        for ev in self.buf.iter().rev() {
            if seen.insert((ev.rel_path.as_str(), ev.action.as_str())) {
                out.push(ev.clone());
            }
        }
        out.reverse();
        self.buf.clear();
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowModuleLoadPayload {
    pub folder: String,
    pub file_count: usize,
    pub coupling_ratio: f64,
    pub cycle_count: usize,
    pub god_count: usize,
    pub status_color: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowSnapshotPayload {
    pub nodes: Vec<FileNodePayload>,
    pub edges: Vec<ImpactEdgePayload>,
    pub total_files: usize,
    pub total_edges: usize,
    pub total_symbols: usize,
    pub cycle_groups: Vec<Vec<FileId>>,
    pub total_cycle_groups: usize,
    pub module_loads: Vec<FlowModuleLoadPayload>,
    pub truncated: bool,
}

fn extract_top_folder(rel_path: &str) -> String {
    let norm = rel_path.replace('\\', "/");
    let stripped = norm.strip_prefix("./").unwrap_or(&norm);
    match stripped.find('/') {
        Some(idx) => stripped[..idx].to_string(),
        None => "(root)".to_string(),
    }
}

fn compute_module_loads(
    g: &CodeGraph,
    all_cycle_groups: &[Vec<FileId>],
) -> Vec<FlowModuleLoadPayload> {
    let mut cycle_set = HashSet::new();
    for grp in all_cycle_groups {
        if grp.len() < 2 {
            continue;
        }
        for &fid in grp {
            cycle_set.insert(fid);
        }
    }

    struct FolderAccum {
        file_count: usize,
        coupling: usize,
        cycle_count: usize,
        god_count: usize,
    }

    let mut by_folder: HashMap<String, FolderAccum> = HashMap::new();
    for f in &g.files {
        let folder = extract_top_folder(&f.rel_path);
        let entry = by_folder.entry(folder).or_insert(FolderAccum {
            file_count: 0,
            coupling: 0,
            cycle_count: 0,
            god_count: 0,
        });
        entry.file_count += 1;
        let import_count = g.imports.get(&f.id).map_or(0, Vec::len);
        let used_by_count = g.used_by.get(&f.id).map_or(0, Vec::len);
        entry.coupling += import_count + used_by_count;
        if cycle_set.contains(&f.id) {
            entry.cycle_count += 1;
        }
        if f.is_god_file {
            entry.god_count += 1;
        }
    }

    struct ScoredFolder {
        folder: String,
        file_count: usize,
        cycle_count: usize,
        god_count: usize,
        score: usize,
    }

    let mut rows: Vec<ScoredFolder> = by_folder
        .into_iter()
        .map(|(folder, acc)| ScoredFolder {
            folder,
            file_count: acc.file_count,
            cycle_count: acc.cycle_count,
            god_count: acc.god_count,
            score: acc.cycle_count * 5 + acc.coupling,
        })
        .collect();

    rows.sort_unstable_by(|a, b| b.score.cmp(&a.score).then_with(|| a.folder.cmp(&b.folder)));
    rows.truncate(9);
    let max_score = rows.first().map_or(1, |r| r.score).max(1);

    rows.into_iter()
        .map(|r| FlowModuleLoadPayload {
            folder: r.folder,
            file_count: r.file_count,
            coupling_ratio: (r.score as f64 / max_score as f64).min(1.0),
            cycle_count: r.cycle_count,
            god_count: r.god_count,
            status_color: if r.cycle_count > 0 {
                "#F87171".to_string()
            } else if r.god_count > 0 {
                "#FBBF24".to_string()
            } else {
                "#2DD4BF".to_string()
            },
        })
        .collect()
}

/// Computes a bounded high-signal Flow subgraph matching `selectHighSignalSubset`
/// (`<= 140` nodes, `<= 420` edges) in Rust so large workspaces avoid serializing
/// the entire graph across IPC.
pub fn compute_flow_snapshot(
    g: &CodeGraph,
    focus_file_id: Option<FileId>,
    selected_folder: Option<&str>,
    max_nodes: usize,
    max_edges: usize,
) -> FlowSnapshotPayload {
    let cap = max_nodes.clamp(1, FLOW_MAX_NODES);
    let edge_cap = max_edges.clamp(1, FLOW_MAX_EDGES);

    let total_edges: usize = g.imports.values().map(Vec::len).sum();

    let mut hop1 = HashSet::new();
    let mut hop2 = HashSet::new();
    if let Some(fid) = focus_file_id {
        for e in g.imports.get(&fid).into_iter().flatten() {
            if e.to_file != fid {
                hop1.insert(e.to_file);
            }
        }
        for e in g.used_by.get(&fid).into_iter().flatten() {
            if e.from_file != fid {
                hop1.insert(e.from_file);
            }
        }
        for &h1 in &hop1 {
            for e in g.imports.get(&h1).into_iter().flatten() {
                if e.to_file != fid && !hop1.contains(&e.to_file) {
                    hop2.insert(e.to_file);
                }
            }
            for e in g.used_by.get(&h1).into_iter().flatten() {
                if e.from_file != fid && !hop1.contains(&e.from_file) {
                    hop2.insert(e.from_file);
                }
            }
        }
    }

    let folder_norm = selected_folder
        .map(|s| {
            s.replace('\\', "/")
                .trim_matches('/')
                .to_ascii_lowercase()
        })
        .filter(|s| !s.is_empty());

    let mut scored: Vec<(i64, FileId)> = Vec::with_capacity(g.files.len());
    let mut total_symbols = 0usize;
    for f in &g.files {
        total_symbols += f.symbols.len();
        let import_count = g.imports.get(&f.id).map_or(0, Vec::len) as i64;
        let used_by_count = g.used_by.get(&f.id).map_or(0, Vec::len) as i64;
        let mut score = used_by_count * 120 + import_count * 40;
        if Some(f.id) == focus_file_id {
            score += 1_000_000;
        }
        if hop1.contains(&f.id) {
            score += 100_000;
        }
        if hop2.contains(&f.id) {
            score += 40_000;
        }
        if g.cycle_files.contains(&f.id) {
            score += 30_000;
        }
        if f.is_god_file {
            score += 20_000;
        }
        if let Some(ref folder_prefix) = folder_norm {
            let rel_norm = f.rel_path.replace('\\', "/").to_ascii_lowercase();
            let matches_prefix = rel_norm == *folder_prefix
                || (rel_norm.starts_with(folder_prefix)
                    && rel_norm.as_bytes().get(folder_prefix.len()) == Some(&b'/'));
            if matches_prefix {
                score += 25_000;
            }
        }
        scored.push((score, f.id));
    }

    scored.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let kept_len = scored.len().min(cap);
    let mut kept_ids = HashSet::with_capacity(kept_len);
    let mut nodes = Vec::with_capacity(kept_len);
    for &(_, fid) in scored.iter().take(kept_len) {
        if let Some(f) = g.files.get(fid) {
            kept_ids.insert(fid);
            nodes.push(to_file_payload(g, f));
        }
    }

    let mut seen_edges = HashSet::new();
    let mut valid_edges = Vec::new();
    for &from_id in &kept_ids {
        let Some(edges) = g.imports.get(&from_id) else {
            continue;
        };
        for e in edges {
            if e.from_file == e.to_file || !kept_ids.contains(&e.to_file) {
                continue;
            }
            if seen_edges.insert((e.from_file, e.to_file)) {
                valid_edges.push(ImpactEdgePayload {
                    from_file: e.from_file,
                    to_file: e.to_file,
                    symbol_hint: e.symbol_hint.clone(),
                });
            }
        }
    }

    valid_edges.sort_unstable_by(|a, b| {
        let a_focus = u8::from(
            Some(a.from_file) == focus_file_id || Some(a.to_file) == focus_file_id,
        );
        let b_focus = u8::from(
            Some(b.from_file) == focus_file_id || Some(b.to_file) == focus_file_id,
        );
        let a_cyc = u8::from(
            g.cycle_files.contains(&a.from_file) && g.cycle_files.contains(&a.to_file),
        );
        let b_cyc = u8::from(
            g.cycle_files.contains(&b.from_file) && g.cycle_files.contains(&b.to_file),
        );
        b_focus
            .cmp(&a_focus)
            .then_with(|| b_cyc.cmp(&a_cyc))
            .then_with(|| a.from_file.cmp(&b.from_file))
            .then_with(|| a.to_file.cmp(&b.to_file))
    });

    let valid_edges_len = valid_edges.len();
    valid_edges.truncate(edge_cap);
    let truncated = g.files.len() > nodes.len() || valid_edges_len > valid_edges.len();

    let all_cycle_groups = g.cached_cycle_groups();
    let total_cycle_groups = all_cycle_groups.len();
    let cycle_groups: Vec<Vec<FileId>> = all_cycle_groups
        .iter()
        .filter(|grp| grp.iter().any(|id| kept_ids.contains(id)))
        .cloned()
        .collect();
    let module_loads = compute_module_loads(g, all_cycle_groups);

    FlowSnapshotPayload {
        nodes,
        edges: valid_edges,
        total_files: g.files.len(),
        total_edges,
        total_symbols,
        cycle_groups,
        total_cycle_groups,
        module_loads,
        truncated,
    }
}

enum ViewRequest {
    Search {
        graph: Arc<RwLock<CodeGraph>>,
        query: String,
        limit: usize,
        reply: Sender<Result<Vec<SearchHit>, String>>,
    },
    WorkspaceTree {
        graph: Arc<RwLock<CodeGraph>>,
        expanded_dirs: HashSet<String>,
        filter: Option<String>,
        reply: Sender<Result<Vec<WorkspaceTreeRow>, String>>,
    },
    FlowSnapshot {
        graph: Arc<RwLock<CodeGraph>>,
        focus_file_id: Option<FileId>,
        selected_folder_path: Option<String>,
        reply: Sender<Result<FlowSnapshotPayload, String>>,
    },
}

/// Handle to a dedicated View-Logic worker thread consuming bounded requests and
/// reusing persistent `SearchScratch` and `Vec<WorkspaceTreeRow>` buffers.
#[derive(Clone)]
pub struct ViewWorkerHandle {
    tx: Sender<ViewRequest>,
}

impl Default for ViewWorkerHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewWorkerHandle {
    pub fn new() -> Self {
        let (tx, rx) = bounded::<ViewRequest>(128);
        if let Err(err) = std::thread::Builder::new()
            .name("view-logic-worker".to_string())
            .spawn(move || {
                let mut search_scratch = SearchScratch::new();
                let mut tree_rows_scratch: Vec<WorkspaceTreeRow> = Vec::with_capacity(512);
                while let Ok(req) = rx.recv() {
                    match req {
                        ViewRequest::Search {
                            graph,
                            query,
                            limit,
                            reply,
                        } => {
                            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                match graph.read() {
                                    Ok(guard) => Ok(guard.search_with_scratch(
                                        &query,
                                        limit,
                                        &mut search_scratch,
                                    )),
                                    Err(_) => Err("graph lock poisoned".to_string()),
                                }
                            }))
                            .unwrap_or_else(|_| {
                                Err("view-logic worker panicked during search".to_string())
                            });
                            let _ = reply.send(res);
                        }
                        ViewRequest::WorkspaceTree {
                            graph,
                            expanded_dirs,
                            filter,
                            reply,
                        } => {
                            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                match graph.read() {
                                    Ok(guard) => {
                                        flatten_cached_workspace_tree(
                                            &guard,
                                            &expanded_dirs,
                                            filter.as_deref(),
                                            &mut tree_rows_scratch,
                                        );
                                        Ok(tree_rows_scratch.clone())
                                    }
                                    Err(_) => Err("graph lock poisoned".to_string()),
                                }
                            }))
                            .unwrap_or_else(|_| {
                                tree_rows_scratch.clear();
                                Err("view-logic worker panicked during workspace tree".to_string())
                            });
                            let _ = reply.send(res);
                        }
                        ViewRequest::FlowSnapshot {
                            graph,
                            focus_file_id,
                            selected_folder_path,
                            reply,
                        } => {
                            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                match graph.read() {
                                    Ok(guard) => Ok(compute_flow_snapshot(
                                        &guard,
                                        focus_file_id,
                                        selected_folder_path.as_deref(),
                                        FLOW_MAX_NODES,
                                        FLOW_MAX_EDGES,
                                    )),
                                    Err(_) => Err("graph lock poisoned".to_string()),
                                }
                            }))
                            .unwrap_or_else(|_| {
                                Err("view-logic worker panicked during flow snapshot".to_string())
                            });
                            let _ = reply.send(res);
                        }
                    }
                }
            })
        {
            eprintln!("Failed to spawn view-logic-worker thread: {err}");
        }
        Self { tx }
    }

    async fn dispatch<T, F>(
        &self,
        task_label: &'static str,
        build_req: F,
    ) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(Sender<Result<T, String>>) -> ViewRequest + Send + 'static,
    {
        let tx = self.tx.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let (reply_tx, reply_rx) = bounded(1);
            tx.send_timeout(build_req(reply_tx), Duration::from_secs(5))
                .map_err(|_| "view-logic worker queue saturated or closed".to_string())?;
            reply_rx
                .recv_timeout(Duration::from_secs(10))
                .map_err(|err| match err {
                    crossbeam_channel::RecvTimeoutError::Timeout => {
                        "view-logic worker request timed out".to_string()
                    }
                    crossbeam_channel::RecvTimeoutError::Disconnected => {
                        "view-logic worker dropped reply".to_string()
                    }
                })?
        })
        .await
        .map_err(|e| format!("{task_label} task failed: {e}"))?
    }

    pub async fn search(
        &self,
        graph: Arc<RwLock<CodeGraph>>,
        query: String,
        limit: usize,
    ) -> Result<Vec<SearchHit>, String> {
        self.dispatch("search", move |reply| ViewRequest::Search {
            graph,
            query,
            limit,
            reply,
        })
        .await
    }

    pub async fn workspace_tree(
        &self,
        graph: Arc<RwLock<CodeGraph>>,
        expanded_dirs: HashSet<String>,
        filter: Option<String>,
    ) -> Result<Vec<WorkspaceTreeRow>, String> {
        self.dispatch("workspace tree", move |reply| ViewRequest::WorkspaceTree {
            graph,
            expanded_dirs,
            filter,
            reply,
        })
        .await
    }

    pub async fn flow_snapshot(
        &self,
        graph: Arc<RwLock<CodeGraph>>,
        focus_file_id: Option<FileId>,
        selected_folder_path: Option<String>,
    ) -> Result<FlowSnapshotPayload, String> {
        self.dispatch("flow snapshot", move |reply| ViewRequest::FlowSnapshot {
            graph,
            focus_file_id,
            selected_folder_path,
            reply,
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::model::{EdgeKind, FileNode, RefEdge, SymbolKind, SymbolNode};
    use std::path::PathBuf;

    fn ev(rel_path: &str, action: &str, ts: i64, agent: &str) -> LiveFileEvent {
        LiveFileEvent {
            rel_path: rel_path.to_string(),
            action: action.to_string(),
            agent_id: Some(agent.to_string()),
            provider: Some("ALE".to_string()),
            ts,
        }
    }

    #[test]
    fn p2_live_event_ring_buffer_caps_at_256_and_coalesces_bursts() {
        let mut ring = LiveEventRingBuffer::new();
        for i in 0..300 {
            ring.push(ev(&format!("src/f{i}.ts"), "read", i as i64, "agent-1"));
        }
        assert_eq!(ring.len(), LIVE_EVENT_RING_CAP);

        let mut out = Vec::new();
        ring.drain_coalesced(&mut out);
        assert_eq!(out.len(), LIVE_EVENT_RING_CAP);
        // Oldest 44 events (0..44) were evicted
        assert_eq!(out.first().unwrap().rel_path, "src/f44.ts");
        assert_eq!(out.last().unwrap().rel_path, "src/f299.ts");
        assert!(ring.is_empty());

        // Coalesce duplicate (rel_path, action) pairs keeping latest metadata
        ring.push(ev("src/a.ts", "edit", 10, "agent-old"));
        ring.push(ev("src/b.ts", "read", 11, "agent-1"));
        ring.push(ev("src/a.ts", "edit", 25, "agent-new"));
        ring.push(ev("src/a.ts", "read", 30, "agent-1"));

        let out_cap = out.capacity();
        ring.drain_coalesced(&mut out);
        assert!(out.capacity() >= out_cap);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].rel_path, "src/b.ts");
        assert_eq!(out[1].rel_path, "src/a.ts");
        assert_eq!(out[1].action, "edit");
        assert_eq!(out[1].ts, 25);
        assert_eq!(out[1].agent_id.as_deref(), Some("agent-new"));
        assert_eq!(out[2].rel_path, "src/a.ts");
        assert_eq!(out[2].action, "read");
    }

    #[test]
    fn p2_flow_snapshot_caps_nodes_at_140_and_edges_at_420() {
        let mut g = CodeGraph::default();
        for id in 0..300usize {
            let rel = format!("Mod{}/File{id}.ts", id % 10);
            g.files.push(FileNode {
                id,
                rel_path: rel.clone(),
                abs_path: PathBuf::from(rel),
                language: "typescript".to_string(),
                mtime_ms: 1,
                symbols: vec![SymbolNode {
                    name: format!("sym{id}"),
                    kind: SymbolKind::Function,
                    line_start: 1,
                    line_end: 5,
                }],
                is_god_file: id < 5,
                ..Default::default()
            });
        }
        // Dense edges across the first 160 nodes (> 420 edges)
        let mut edges = Vec::new();
        for from in 0..160usize {
            for offset in 1..=6usize {
                edges.push(RefEdge {
                    from_file: from,
                    to_file: (from + offset) % 160,
                    kind: EdgeKind::Import,
                    symbol_hint: None,
                });
            }
        }
        g.rebuild_adjacency(edges);

        let snap = compute_flow_snapshot(&g, Some(10), Some("Mod0"), 500, 999);
        assert!(snap.nodes.len() <= FLOW_MAX_NODES);
        assert_eq!(snap.nodes.len(), FLOW_MAX_NODES);
        assert!(snap.edges.len() <= FLOW_MAX_EDGES);
        assert_eq!(snap.edges.len(), FLOW_MAX_EDGES);
        assert_eq!(snap.total_files, 300);
        assert_eq!(snap.total_edges, 960);
        assert_eq!(snap.total_symbols, 300);
        assert!(snap.truncated);
        assert_eq!(snap.nodes[0].id, 10, "focus file must rank first");

        // Folder boost must respect "/" path-segment boundary (Mod0 must NOT boost Mod00/Mod1..9)
        let mod0_only = compute_flow_snapshot(&g, None, Some("Mod0"), 1, 10);
        assert!(mod0_only.nodes[0].rel_path.starts_with("Mod0/"));
    }

    #[test]
    fn flow_snapshot_computes_module_loads_top9_and_filters_cycle_groups() {
        let mut g = CodeGraph::default();
        // 11 folders: folder_00..folder_09 + (root)
        // folder_00 has a 2-node cycle -> red (#F87171)
        // folder_01 has a god file -> amber (#FBBF24)
        // folder_02..09 and (root) are healthy -> teal (#2DD4BF)
        let mut files = vec![
            FileNode {
                id: 0,
                rel_path: "./folder_00/A.ts".into(),
                abs_path: PathBuf::from("folder_00/A.ts"),
                language: "typescript".into(),
                mtime_ms: 1,
                ..Default::default()
            },
            FileNode {
                id: 1,
                rel_path: r".\folder_00\B.ts".into(),
                abs_path: PathBuf::from("folder_00/B.ts"),
                language: "typescript".into(),
                mtime_ms: 1,
                ..Default::default()
            },
            FileNode {
                id: 2,
                rel_path: "folder_01/God.ts".into(),
                abs_path: PathBuf::from("folder_01/God.ts"),
                language: "typescript".into(),
                mtime_ms: 1,
                is_god_file: true,
                ..Default::default()
            },
            FileNode {
                id: 3,
                rel_path: "./RootMain.ts".into(),
                abs_path: PathBuf::from("RootMain.ts"),
                language: "typescript".into(),
                mtime_ms: 1,
                ..Default::default()
            },
        ];
        for idx in 4..12usize {
            let folder = format!("folder_{idx:02}");
            files.push(FileNode {
                id: idx,
                rel_path: format!("{folder}/F{idx}.ts"),
                abs_path: PathBuf::from(format!("{folder}/F{idx}.ts")),
                language: "typescript".into(),
                mtime_ms: 1,
                ..Default::default()
            });
        }
        // Extra cycle in folder_09 (ids 12 & 13) with low coupling so cap=3 drops them
        files.push(FileNode {
            id: 12,
            rel_path: "low_cyc/C1.ts".into(),
            abs_path: PathBuf::from("low_cyc/C1.ts"),
            language: "typescript".into(),
            mtime_ms: 1,
            ..Default::default()
        });
        files.push(FileNode {
            id: 13,
            rel_path: "low_cyc/C2.ts".into(),
            abs_path: PathBuf::from("low_cyc/C2.ts"),
            language: "typescript".into(),
            mtime_ms: 1,
            ..Default::default()
        });
        g.files = files;

        let mut edges = vec![
            RefEdge { from_file: 0, to_file: 1, kind: EdgeKind::Import, symbol_hint: None },
            RefEdge { from_file: 1, to_file: 0, kind: EdgeKind::Import, symbol_hint: None },
            RefEdge { from_file: 2, to_file: 3, kind: EdgeKind::Import, symbol_hint: None },
            RefEdge { from_file: 12, to_file: 13, kind: EdgeKind::Import, symbol_hint: None },
            RefEdge { from_file: 13, to_file: 12, kind: EdgeKind::Import, symbol_hint: None },
        ];
        // Give folder_04..11 some coupling so low_cyc ranks below top-9 or inside top-9 cleanly
        for idx in 4..12usize {
            edges.push(RefEdge {
                from_file: idx,
                to_file: 2,
                kind: EdgeKind::Import,
                symbol_hint: None,
            });
        }
        g.rebuild_adjacency(edges);

        // Request cap = 3 nodes focused on id=2 (folder_01/God.ts), which excludes low_cyc (12, 13)
        // and folder_00 (0, 1) if we make folder_01 + RootMain + folder_04 top-3:
        // Wait: cycle files get +30_000, god gets +20_000, focus gets +1_000_000, hop1 gets +100_000.
        // With focus=12, kept(3) = {12, 13, ...}; cycle_group [0, 1] is NOT in kept_ids!
        let snap = compute_flow_snapshot(&g, Some(12), None, 2, 20);
        assert_eq!(snap.total_cycle_groups, 2);
        assert_eq!(snap.cycle_groups.len(), 1);
        assert!(snap.cycle_groups[0].contains(&12));
        assert_eq!(snap.module_loads.len(), 9, "module_loads must cap at top 9 across full graph");

        let f00 = snap.module_loads.iter().find(|m| m.folder == "folder_00").unwrap();
        assert_eq!(f00.file_count, 2);
        assert_eq!(f00.cycle_count, 2);
        assert_eq!(f00.status_color, "#F87171");

        let f01 = snap.module_loads.iter().find(|m| m.folder == "folder_01").unwrap();
        assert_eq!(f01.god_count, 1);
        assert_eq!(f01.cycle_count, 0);
        assert_eq!(f01.status_color, "#FBBF24");

        let root_mod = snap.module_loads.iter().find(|m| m.folder == "(root)");
        if let Some(rm) = root_mod {
            assert_eq!(rm.status_color, "#2DD4BF");
        }
        assert!((snap.module_loads[0].coupling_ratio - 1.0).abs() < 1e-9);
    }
}
