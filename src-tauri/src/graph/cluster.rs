use std::collections::{BTreeMap, HashMap, HashSet};
use serde::Serialize;

use crate::graph::model::{CodeGraph, FileId};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceTreeRow {
    pub id: String,
    pub name: String,
    pub path: String,
    pub kind: String,
    pub depth: usize,
    pub file_id: Option<FileId>,
    pub file_count: usize,
    pub import_count: usize,
    pub used_by_count: usize,
    pub cycle_count: usize,
    pub god_count: usize,
    pub syntax_error_count: usize,
    pub has_children: bool,
    pub is_expanded: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterNode {
    pub id: String,
    pub label: String,
    pub path: String,
    pub file_count: usize,
    pub symbol_count: usize,
    pub internal_edges: usize,
    pub external_imports: usize,
    pub external_used_by: usize,
    pub cycle_count: usize,
    pub god_count: usize,
    pub entry_file_id: Option<FileId>,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterEdge {
    pub from_cluster: String,
    pub to_cluster: String,
    pub weight: usize,
    pub has_cycle: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterGraphPayload {
    pub clusters: Vec<ClusterNode>,
    pub edges: Vec<ClusterEdge>,
    pub total_files: usize,
    pub total_edges: usize,
}

pub fn cluster_path_for_rel(rel_path: &str, depth: usize) -> String {
    let d = depth.max(1);
    let parts: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 1 {
        return "(root)".to_string();
    }
    let dir_parts = &parts[..parts.len() - 1];
    let take_n = d.min(dir_parts.len());
    dir_parts[..take_n].join("/")
}

pub fn build_cluster_topology(g: &CodeGraph, depth: usize) -> ClusterGraphPayload {
    let cycle_groups = g.cached_cycle_groups();
    let mut file_to_scc: HashMap<FileId, usize> = HashMap::new();
    for (idx, grp) in cycle_groups.iter().enumerate() {
        for &fid in grp {
            file_to_scc.insert(fid, idx);
        }
    }

    let mut cluster_files: BTreeMap<String, Vec<FileId>> = BTreeMap::new();
    let mut file_to_cluster: HashMap<FileId, String> = HashMap::with_capacity(g.files.len());

    for f in &g.files {
        let cpath = cluster_path_for_rel(&f.rel_path, depth);
        file_to_cluster.insert(f.id, cpath.clone());
        cluster_files.entry(cpath).or_default().push(f.id);
    }

    let mut edge_weights: BTreeMap<(String, String), (usize, bool)> = BTreeMap::new();
    let mut internal_counts: HashMap<String, usize> = HashMap::new();
    let mut ext_imports: HashMap<String, usize> = HashMap::new();
    let mut ext_used_by: HashMap<String, usize> = HashMap::new();
    let mut total_edges = 0usize;

    for (from_id, edges) in &g.imports {
        let Some(from_c) = file_to_cluster.get(from_id) else {
            continue;
        };
        for e in edges {
            total_edges += 1;
            let Some(to_c) = file_to_cluster.get(&e.to_file) else {
                continue;
            };
            if from_c == to_c {
                *internal_counts.entry(from_c.clone()).or_insert(0) += 1;
            } else {
                let scc_match = match (file_to_scc.get(from_id), file_to_scc.get(&e.to_file)) {
                    (Some(a), Some(b)) => a == b,
                    _ => false,
                };
                let entry = edge_weights
                    .entry((from_c.clone(), to_c.clone()))
                    .or_insert((0, false));
                entry.0 += 1;
                if scc_match {
                    entry.1 = true;
                }
                *ext_imports.entry(from_c.clone()).or_insert(0) += 1;
                *ext_used_by.entry(to_c.clone()).or_insert(0) += 1;
            }
        }
    }

    let clusters: Vec<ClusterNode> = cluster_files
        .into_iter()
        .map(|(cpath, fids)| {
            let mut symbol_count = 0usize;
            let mut cycle_count = 0usize;
            let mut god_count = 0usize;
            let entry_file_id = fids.first().copied();
            for &fid in &fids {
                if let Some(f) = g.files.get(fid) {
                    symbol_count += f.symbols.len();
                    if f.is_god_file {
                        god_count += 1;
                    }
                }
                if file_to_scc.contains_key(&fid) {
                    cycle_count += 1;
                }
            }
            let label = cpath.rsplit('/').next().unwrap_or(&cpath).to_string();
            ClusterNode {
                id: format!("cluster:{cpath}"),
                label,
                path: cpath.clone(),
                file_count: fids.len(),
                symbol_count,
                internal_edges: internal_counts.get(&cpath).copied().unwrap_or(0),
                external_imports: ext_imports.get(&cpath).copied().unwrap_or(0),
                external_used_by: ext_used_by.get(&cpath).copied().unwrap_or(0),
                cycle_count,
                god_count,
                entry_file_id,
                x: 0.0,
                y: 0.0,
            }
        })
        .collect();

    let edges: Vec<ClusterEdge> = edge_weights
        .into_iter()
        .map(|((from_c, to_c), (weight, has_cycle))| ClusterEdge {
            from_cluster: format!("cluster:{from_c}"),
            to_cluster: format!("cluster:{to_c}"),
            weight,
            has_cycle,
        })
        .collect();

    ClusterGraphPayload {
        clusters,
        edges,
        total_files: g.files.len(),
        total_edges,
    }
}

pub fn build_cluster_graph(g: &CodeGraph, depth: usize) -> ClusterGraphPayload {
    let mut payload = build_cluster_topology(g, depth);

    // Compute layered layout center coordinates once inside build_cluster_graph
    let mut id_map = HashMap::with_capacity(payload.clusters.len());
    let mut layout_nodes = Vec::with_capacity(payload.clusters.len());
    for (idx, c) in payload.clusters.iter().enumerate() {
        let cid = idx as u32;
        id_map.insert(c.id.clone(), cid);
        let flags = u32::from(c.cycle_count > 0) | (u32::from(c.god_count > 0) << 1);
        layout_nodes.push((cid, 210.0f32, 56.0f32, flags));
    }
    let mut layout_edges = Vec::with_capacity(payload.edges.len());
    for e in &payload.edges {
        if let (Some(&u), Some(&v)) = (id_map.get(&e.from_cluster), id_map.get(&e.to_cluster)) {
            layout_edges.push((u, v, e.weight as u32, u32::from(e.has_cycle)));
        }
    }
    let (rects, _) = crate::graph::layout::compute_layered_layout(&layout_nodes, &layout_edges);
    for (c, r) in payload.clusters.iter_mut().zip(rects.iter()) {
        c.x = r.x + r.w * 0.5;
        c.y = r.y + r.h * 0.5;
    }

    payload
}

#[derive(Default)]
struct DirNode {
    children_dirs: BTreeMap<String, DirNode>,
    files: Vec<(String, FileId)>,
    file_count: usize,
    import_count: usize,
    used_by_count: usize,
    cycle_count: usize,
    god_count: usize,
    syntax_error_count: usize,
}

impl Drop for DirNode {
    fn drop(&mut self) {
        let mut stack: Vec<BTreeMap<String, DirNode>> = Vec::new();
        if !self.children_dirs.is_empty() {
            stack.push(std::mem::take(&mut self.children_dirs));
        }
        while let Some(map) = stack.pop() {
            for (_, mut child) in map {
                if !child.children_dirs.is_empty() {
                    stack.push(std::mem::take(&mut child.children_dirs));
                }
            }
        }
    }
}

pub fn flatten_workspace_tree(
    g: &CodeGraph,
    expanded_dirs: &HashSet<String>,
    filter: Option<&str>,
) -> Vec<WorkspaceTreeRow> {
    let filter_q = filter
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut effective_expanded = expanded_dirs.clone();
    let cycle_files = &g.cycle_files;

    let mut root = DirNode::default();
    for f in &g.files {
        if let Some(ref q) = filter_q {
            if !f.rel_path.to_ascii_lowercase().contains(q) {
                continue;
            }
            // Auto-expand all ancestor folders for any matching file
            let parts: Vec<&str> = f.rel_path.split('/').filter(|s| !s.is_empty()).collect();
            let mut acc = String::new();
            for &d in parts.iter().take(parts.len().saturating_sub(1)) {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(d);
                effective_expanded.insert(acc.clone());
            }
        }
        let imp = g.imports.get(&f.id).map_or(0, |v| v.len());
        let used = g.used_by.get(&f.id).map_or(0, |v| v.len());
        let in_cycle = usize::from(cycle_files.contains(&f.id));
        let is_god = usize::from(f.is_god_file);
        let syn_err = f.syntax_error_count;

        let parts: Vec<&str> = f.rel_path.split('/').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        let (dirs, file_name) = parts.split_at(parts.len() - 1);

        root.file_count += 1;
        root.import_count += imp;
        root.used_by_count += used;
        root.cycle_count += in_cycle;
        root.god_count += is_god;
        root.syntax_error_count += syn_err;

        let mut cur = &mut root;
        for &d in dirs {
            cur = cur.children_dirs.entry(d.to_string()).or_default();
            cur.file_count += 1;
            cur.import_count += imp;
            cur.used_by_count += used;
            cur.cycle_count += in_cycle;
            cur.god_count += is_god;
            cur.syntax_error_count += syn_err;
        }
        cur.files.push((file_name[0].to_string(), f.id));
    }

    enum TreeItem<'a> {
        Dir {
            dir_name: &'a str,
            child: &'a DirNode,
            full_path: String,
            depth: usize,
        },
        File {
            fname: &'a str,
            fid: FileId,
            depth: usize,
        },
    }

    fn push_children<'a>(
        node: &'a DirNode,
        prefix: &str,
        depth: usize,
        stack: &mut Vec<TreeItem<'a>>,
    ) {
        let mut sorted_files: Vec<(&str, FileId)> =
            node.files.iter().map(|(n, id)| (n.as_str(), *id)).collect();
        sorted_files.sort_unstable_by(|a, b| a.0.cmp(b.0));
        for (fname, fid) in sorted_files.into_iter().rev() {
            stack.push(TreeItem::File { fname, fid, depth });
        }
        for (dir_name, child) in node.children_dirs.iter().rev() {
            let full_path = if prefix.is_empty() {
                dir_name.clone()
            } else {
                format!("{prefix}/{dir_name}")
            };
            stack.push(TreeItem::Dir {
                dir_name: dir_name.as_str(),
                child,
                full_path,
                depth,
            });
        }
    }

    let mut rows = Vec::new();
    let mut stack: Vec<TreeItem<'_>> = Vec::new();
    push_children(&root, "", 0, &mut stack);

    while let Some(item) = stack.pop() {
        match item {
            TreeItem::Dir {
                dir_name,
                child,
                full_path,
                depth,
            } => {
                let is_expanded = effective_expanded.contains(&full_path);
                let has_children = !child.children_dirs.is_empty() || !child.files.is_empty();
                rows.push(WorkspaceTreeRow {
                    id: format!("dir:{full_path}"),
                    name: dir_name.to_string(),
                    path: full_path.clone(),
                    kind: "dir".to_string(),
                    depth,
                    file_id: None,
                    file_count: child.file_count,
                    import_count: child.import_count,
                    used_by_count: child.used_by_count,
                    cycle_count: child.cycle_count,
                    god_count: child.god_count,
                    syntax_error_count: child.syntax_error_count,
                    has_children,
                    is_expanded,
                });
                if is_expanded {
                    push_children(child, &full_path, depth + 1, &mut stack);
                }
            }
            TreeItem::File { fname, fid, depth } => {
                if let Some(f) = g.files.get(fid) {
                    rows.push(WorkspaceTreeRow {
                        id: format!("file:{fid}"),
                        name: fname.to_string(),
                        path: f.rel_path.clone(),
                        kind: "file".to_string(),
                        depth,
                        file_id: Some(fid),
                        file_count: 1,
                        import_count: g.imports.get(&fid).map_or(0, |v| v.len()),
                        used_by_count: g.used_by.get(&fid).map_or(0, |v| v.len()),
                        cycle_count: usize::from(cycle_files.contains(&fid)),
                        god_count: usize::from(f.is_god_file),
                        syntax_error_count: f.syntax_error_count,
                        has_children: false,
                        is_expanded: false,
                    });
                }
            }
        }
    }

    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::model::{EdgeKind, FileNode, RefEdge};
    use std::path::PathBuf;

    fn make_file(id: FileId, rel: &str, lang: &str) -> FileNode {
        FileNode {
            id,
            rel_path: rel.to_string(),
            abs_path: PathBuf::from(rel),
            language: lang.to_string(),
            mtime_ms: 1,
            symbols: Vec::new(),
            is_god_file: false,
            syntax_error_count: 0,
            has_designer_merged: false,
        }
    }

    #[test]
    fn p1_r1_groups_27_folders_and_aggregates_duplicate_edges() {
        let mut g = CodeGraph::default();
        let mut edges = Vec::new();
        for f_idx in 0..27 {
            let a = f_idx * 2;
            let b = f_idx * 2 + 1;
            g.files.push(make_file(a, &format!("Mod{f_idx:02}/FileA.cs"), "csharp"));
            g.files.push(make_file(b, &format!("Mod{f_idx:02}/FileB.cs"), "csharp"));
        }
        // Two duplicate cross-folder edges from Mod00 -> Mod01
        edges.push(RefEdge { from_file: 0, to_file: 2, kind: EdgeKind::Import, symbol_hint: None });
        edges.push(RefEdge { from_file: 1, to_file: 3, kind: EdgeKind::Import, symbol_hint: None });
        g.rebuild_adjacency(edges);

        let payload = build_cluster_graph(&g, 1);
        assert_eq!(payload.clusters.len(), 27);
        let e = payload
            .edges
            .iter()
            .find(|e| e.from_cluster == "cluster:Mod00" && e.to_cluster == "cluster:Mod01")
            .expect("aggregated edge");
        assert_eq!(e.weight, 2);
        assert!(!e.has_cycle);
    }

    #[test]
    fn p1_r2_marks_cycle_flag_on_scc_cross_cluster_edges() {
        let mut g = CodeGraph::default();
        g.files.push(make_file(0, "UI/MainForm.cs", "csharp"));
        g.files.push(make_file(1, "DAL/OrderRepo.cs", "csharp"));
        g.rebuild_adjacency(vec![
            RefEdge { from_file: 0, to_file: 1, kind: EdgeKind::Call, symbol_hint: None },
            RefEdge { from_file: 1, to_file: 0, kind: EdgeKind::Call, symbol_hint: None },
        ]);

        let payload = build_cluster_graph(&g, 1);
        assert_eq!(payload.edges.len(), 2);
        assert!(payload.edges.iter().all(|e| e.has_cycle));
    }

    #[test]
    fn p1_r3_flatten_workspace_tree_respects_expanded_dirs_and_counts() {
        let mut g = CodeGraph::default();
        g.files.push(make_file(0, "DataAccess/Repo.cs", "csharp"));
        g.files.push(make_file(1, "UI/Forms/OrderForm.cs", "csharp"));
        g.files.push(make_file(2, "Program.cs", "csharp"));
        g.rebuild_adjacency(vec![RefEdge {
            from_file: 1,
            to_file: 0,
            kind: EdgeKind::Call,
            symbol_hint: None,
        }]);

        let collapsed = flatten_workspace_tree(&g, &HashSet::new(), None);
        assert_eq!(
            collapsed.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            vec!["DataAccess", "UI", "Program.cs"]
        );
        assert_eq!(collapsed[1].file_count, 1);
        assert_eq!(collapsed[1].import_count, 1);

        let mut expanded = HashSet::new();
        expanded.insert("UI".to_string());
        expanded.insert("UI/Forms".to_string());
        let rows = flatten_workspace_tree(&g, &expanded, None);
        assert!(rows.iter().any(|r| r.path == "UI/Forms/OrderForm.cs" && r.depth == 2));

        // Filter query auto-expands collapsed ancestor folders
        let filtered = flatten_workspace_tree(&g, &HashSet::new(), Some("OrderForm"));
        assert!(filtered
            .iter()
            .any(|r| r.path == "UI/Forms/OrderForm.cs" && r.depth == 2));
        assert!(!filtered.iter().any(|r| r.name == "DataAccess"));
    }

    #[test]
    fn p1_r4_handles_polyglot_paths_uniformly() {
        let mut g = CodeGraph::default();
        g.files.push(make_file(0, "backend/Service.java", "java"));
        g.files.push(make_file(1, "frontend/App.tsx", "tsx"));
        g.files.push(make_file(2, "legacy/Order.cs", "csharp"));
        g.rebuild_adjacency(vec![RefEdge {
            from_file: 1,
            to_file: 0,
            kind: EdgeKind::Import,
            symbol_hint: None,
        }]);

        let payload = build_cluster_graph(&g, 1);
        assert_eq!(payload.clusters.len(), 3);
        assert_eq!(payload.edges.len(), 1);
    }

    #[test]
    fn p3_cluster_emit_node_iterative_handles_deep_nesting() {
        let handle = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                let mut g = CodeGraph::default();
                let mut rel = String::new();
                let mut expanded = HashSet::new();
                let mut acc = String::new();
                for i in 0..350 {
                    if !acc.is_empty() {
                        acc.push('/');
                    }
                    let seg = format!("d{i}");
                    acc.push_str(&seg);
                    expanded.insert(acc.clone());
                    rel.push_str(&seg);
                    rel.push('/');
                }
                rel.push_str("leaf.ts");
                g.files.push(make_file(0, &rel, "typescript"));
                g.rebuild_adjacency(vec![]);
                let rows = flatten_workspace_tree(&g, &expanded, None);
                assert_eq!(rows.len(), 351);
            })
            .unwrap();
        handle.join().expect("deep directory nesting must not stack overflow");
    }
}
