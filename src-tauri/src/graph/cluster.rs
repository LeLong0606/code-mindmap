use std::collections::{BTreeMap, HashMap, HashSet};
use serde::Serialize;

use crate::graph::model::{CodeGraph, FileId, FileNode, RefEdge};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

#[derive(Debug, Clone)]
pub struct CachedFileEntry {
    pub name: String,
    pub file_id: FileId,
    pub rel_path: String,
    pub lower_rel_path: String,
    pub import_count: usize,
    pub used_by_count: usize,
    pub cycle_count: usize,
    pub god_count: usize,
    pub syntax_error_count: usize,
}

#[derive(Debug, Clone, Default)]
pub struct CachedDirEntry {
    pub name: String,
    pub full_path: String,
    pub parent: Option<usize>,
    pub child_dirs: Vec<usize>,
    pub files: Vec<CachedFileEntry>,
    pub file_count: usize,
    pub import_count: usize,
    pub used_by_count: usize,
    pub cycle_count: usize,
    pub god_count: usize,
    pub syntax_error_count: usize,
}

/// Flat arena cache of the workspace folder hierarchy with pre-sorted child directories
/// and files, built once per graph index/rebuild to avoid per-click `BTreeMap` allocations.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceTreeCache {
    pub dirs: Vec<CachedDirEntry>,
    pub file_count: usize,
}

impl WorkspaceTreeCache {
    pub fn build(
        files: &[FileNode],
        cycle_files: &HashSet<FileId>,
        imports: &HashMap<FileId, Vec<RefEdge>>,
        used_by: &HashMap<FileId, Vec<RefEdge>>,
    ) -> Self {
        let mut dirs = vec![CachedDirEntry::default()];
        let mut child_lookup: Vec<HashMap<String, usize>> = vec![HashMap::new()];

        for f in files {
            let imp = imports.get(&f.id).map_or(0, Vec::len);
            let used = used_by.get(&f.id).map_or(0, Vec::len);
            let in_cycle = usize::from(cycle_files.contains(&f.id));
            let is_god = usize::from(f.is_god_file);
            let syn_err = f.syntax_error_count;

            let mut parts_iter = f.rel_path.split('/').filter(|s| !s.is_empty());
            let Some(mut prev_seg) = parts_iter.next() else {
                continue;
            };

            dirs[0].file_count += 1;
            dirs[0].import_count += imp;
            dirs[0].used_by_count += used;
            dirs[0].cycle_count += in_cycle;
            dirs[0].god_count += is_god;
            dirs[0].syntax_error_count += syn_err;

            let mut cur_idx = 0usize;
            for seg in parts_iter {
                let d_name = prev_seg;
                prev_seg = seg;

                let next_idx = if let Some(&existing) = child_lookup[cur_idx].get(d_name) {
                    existing
                } else {
                    let full_path = if dirs[cur_idx].full_path.is_empty() {
                        d_name.to_string()
                    } else {
                        format!("{}/{}", dirs[cur_idx].full_path, d_name)
                    };
                    let new_idx = dirs.len();
                    dirs.push(CachedDirEntry {
                        name: d_name.to_string(),
                        full_path,
                        parent: Some(cur_idx),
                        ..Default::default()
                    });
                    child_lookup.push(HashMap::new());
                    child_lookup[cur_idx].insert(d_name.to_string(), new_idx);
                    dirs[cur_idx].child_dirs.push(new_idx);
                    new_idx
                };

                cur_idx = next_idx;
                dirs[cur_idx].file_count += 1;
                dirs[cur_idx].import_count += imp;
                dirs[cur_idx].used_by_count += used;
                dirs[cur_idx].cycle_count += in_cycle;
                dirs[cur_idx].god_count += is_god;
                dirs[cur_idx].syntax_error_count += syn_err;
            }

            dirs[cur_idx].files.push(CachedFileEntry {
                name: prev_seg.to_string(),
                file_id: f.id,
                rel_path: f.rel_path.clone(),
                lower_rel_path: f.rel_path.to_ascii_lowercase(),
                import_count: imp,
                used_by_count: used,
                cycle_count: in_cycle,
                god_count: is_god,
                syntax_error_count: syn_err,
            });
        }

        // Pre-sort child directories and files once so traversal needs zero sorting.
        let dir_names: Vec<String> = dirs.iter().map(|d| d.name.clone()).collect();
        for d in &mut dirs {
            d.child_dirs
                .sort_unstable_by(|&a, &b| dir_names[a].cmp(&dir_names[b]));
            d.files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        }

        Self {
            dirs,
            file_count: files.len(),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct FilteredDirAgg {
    file_count: usize,
    import_count: usize,
    used_by_count: usize,
    cycle_count: usize,
    god_count: usize,
    syntax_error_count: usize,
}

fn flatten_from_cache(
    cache: &WorkspaceTreeCache,
    expanded_dirs: &HashSet<String>,
    filter: Option<&str>,
    out_rows: &mut Vec<WorkspaceTreeRow>,
) {
    out_rows.clear();
    if cache.dirs.is_empty() {
        return;
    }

    let filter_q = filter
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    enum StackItem {
        Dir {
            dir_idx: usize,
            depth: usize,
        },
        File {
            dir_idx: usize,
            file_idx: usize,
            depth: usize,
        },
    }

    if let Some(ref q) = filter_q {
        let mut aggs = vec![FilteredDirAgg::default(); cache.dirs.len()];
        // Child indices are always strictly greater than parent indices because parents are created before children.
        for dir_idx in (0..cache.dirs.len()).rev() {
            let dir = &cache.dirs[dir_idx];
            let mut local = aggs[dir_idx];
            for fe in &dir.files {
                if fe.lower_rel_path.contains(q.as_str()) {
                    local.file_count += 1;
                    local.import_count += fe.import_count;
                    local.used_by_count += fe.used_by_count;
                    local.cycle_count += fe.cycle_count;
                    local.god_count += fe.god_count;
                    local.syntax_error_count += fe.syntax_error_count;
                }
            }
            aggs[dir_idx] = local;
            if local.file_count > 0 {
                if let Some(p_idx) = dir.parent {
                    aggs[p_idx].file_count += local.file_count;
                    aggs[p_idx].import_count += local.import_count;
                    aggs[p_idx].used_by_count += local.used_by_count;
                    aggs[p_idx].cycle_count += local.cycle_count;
                    aggs[p_idx].god_count += local.god_count;
                    aggs[p_idx].syntax_error_count += local.syntax_error_count;
                }
            }
        }

        let push_filtered = |dir_idx: usize, depth: usize, stack: &mut Vec<StackItem>| {
            let dir = &cache.dirs[dir_idx];
            for (file_idx, fe) in dir.files.iter().enumerate().rev() {
                if fe.lower_rel_path.contains(q.as_str()) {
                    stack.push(StackItem::File {
                        dir_idx,
                        file_idx,
                        depth,
                    });
                }
            }
            for &child_idx in dir.child_dirs.iter().rev() {
                if aggs[child_idx].file_count > 0 {
                    stack.push(StackItem::Dir {
                        dir_idx: child_idx,
                        depth,
                    });
                }
            }
        };

        let mut stack = Vec::new();
        push_filtered(0, 0, &mut stack);
        while let Some(item) = stack.pop() {
            match item {
                StackItem::Dir { dir_idx, depth } => {
                    let dir = &cache.dirs[dir_idx];
                    let agg = aggs[dir_idx];
                    let is_expanded = true;
                    out_rows.push(WorkspaceTreeRow {
                        id: format!("dir:{}", dir.full_path),
                        name: dir.name.clone(),
                        path: dir.full_path.clone(),
                        kind: "dir".to_string(),
                        depth,
                        file_id: None,
                        file_count: agg.file_count,
                        import_count: agg.import_count,
                        used_by_count: agg.used_by_count,
                        cycle_count: agg.cycle_count,
                        god_count: agg.god_count,
                        syntax_error_count: agg.syntax_error_count,
                        has_children: agg.file_count > 0,
                        is_expanded,
                    });
                    if is_expanded {
                        push_filtered(dir_idx, depth + 1, &mut stack);
                    }
                }
                StackItem::File {
                    dir_idx,
                    file_idx,
                    depth,
                } => {
                    let file = &cache.dirs[dir_idx].files[file_idx];
                    out_rows.push(WorkspaceTreeRow {
                        id: format!("file:{}", file.file_id),
                        name: file.name.clone(),
                        path: file.rel_path.clone(),
                        kind: "file".to_string(),
                        depth,
                        file_id: Some(file.file_id),
                        file_count: 1,
                        import_count: file.import_count,
                        used_by_count: file.used_by_count,
                        cycle_count: file.cycle_count,
                        god_count: file.god_count,
                        syntax_error_count: file.syntax_error_count,
                        has_children: false,
                        is_expanded: false,
                    });
                }
            }
        }
        return;
    }

    let push_unfiltered = |dir_idx: usize, depth: usize, stack: &mut Vec<StackItem>| {
        let dir = &cache.dirs[dir_idx];
        for file_idx in (0..dir.files.len()).rev() {
            stack.push(StackItem::File {
                dir_idx,
                file_idx,
                depth,
            });
        }
        for &child_idx in dir.child_dirs.iter().rev() {
            stack.push(StackItem::Dir {
                dir_idx: child_idx,
                depth,
            });
        }
    };

    let mut stack = Vec::new();
    push_unfiltered(0, 0, &mut stack);
    while let Some(item) = stack.pop() {
        match item {
            StackItem::Dir { dir_idx, depth } => {
                let dir = &cache.dirs[dir_idx];
                let is_expanded = expanded_dirs.contains(&dir.full_path);
                let has_children = !dir.child_dirs.is_empty() || !dir.files.is_empty();
                out_rows.push(WorkspaceTreeRow {
                    id: format!("dir:{}", dir.full_path),
                    name: dir.name.clone(),
                    path: dir.full_path.clone(),
                    kind: "dir".to_string(),
                    depth,
                    file_id: None,
                    file_count: dir.file_count,
                    import_count: dir.import_count,
                    used_by_count: dir.used_by_count,
                    cycle_count: dir.cycle_count,
                    god_count: dir.god_count,
                    syntax_error_count: dir.syntax_error_count,
                    has_children,
                    is_expanded,
                });
                if is_expanded {
                    push_unfiltered(dir_idx, depth + 1, &mut stack);
                }
            }
            StackItem::File {
                dir_idx,
                file_idx,
                depth,
            } => {
                let file = &cache.dirs[dir_idx].files[file_idx];
                out_rows.push(WorkspaceTreeRow {
                    id: format!("file:{}", file.file_id),
                    name: file.name.clone(),
                    path: file.rel_path.clone(),
                    kind: "file".to_string(),
                    depth,
                    file_id: Some(file.file_id),
                    file_count: 1,
                    import_count: file.import_count,
                    used_by_count: file.used_by_count,
                    cycle_count: file.cycle_count,
                    god_count: file.god_count,
                    syntax_error_count: file.syntax_error_count,
                    has_children: false,
                    is_expanded: false,
                });
            }
        }
    }
}

pub fn flatten_cached_workspace_tree(
    g: &CodeGraph,
    expanded_dirs: &HashSet<String>,
    filter: Option<&str>,
    out_rows: &mut Vec<WorkspaceTreeRow>,
) {
    if g.tree_cache.file_count == g.files.len()
        && (!g.tree_cache.dirs.is_empty() || g.files.is_empty())
    {
        flatten_from_cache(&g.tree_cache, expanded_dirs, filter, out_rows);
    } else {
        let tmp = WorkspaceTreeCache::build(&g.files, &g.cycle_files, &g.imports, &g.used_by);
        flatten_from_cache(&tmp, expanded_dirs, filter, out_rows);
    }
}

#[allow(dead_code)]
pub fn flatten_workspace_tree(
    g: &CodeGraph,
    expanded_dirs: &HashSet<String>,
    filter: Option<&str>,
) -> Vec<WorkspaceTreeRow> {
    let mut rows = Vec::new();
    flatten_cached_workspace_tree(g, expanded_dirs, filter, &mut rows);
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

    #[test]
    fn p2_workspace_tree_cache_matches_flatten_output_and_avoids_rebuild() {
        let mut g = CodeGraph::default();
        let total = 2_400usize;
        for id in 0..total {
            let dir_a = format!("Module{:02}", id % 24);
            let dir_b = format!("Sub{:02}", (id / 24) % 10);
            let rel = if id == 0 {
                "RootEntry.ts".to_string()
            } else {
                format!("{dir_a}/{dir_b}/File{id:04}.ts")
            };
            g.files.push(make_file(id, &rel, "typescript"));
        }
        g.files[1].is_god_file = true;
        g.files[2].syntax_error_count = 2;
        g.rebuild_adjacency(vec![
            RefEdge {
                from_file: 1,
                to_file: 2,
                kind: EdgeKind::Import,
                symbol_hint: None,
            },
            RefEdge {
                from_file: 2,
                to_file: 1,
                kind: EdgeKind::Import,
                symbol_hint: None,
            },
        ]);

        assert_eq!(g.tree_cache.file_count, total);

        let mut expanded = HashSet::new();
        expanded.insert("Module01".to_string());
        expanded.insert("Module01/Sub00".to_string());

        let mut out_rows = Vec::new();
        flatten_cached_workspace_tree(&g, &expanded, None, &mut out_rows);
        let direct = flatten_workspace_tree(&g, &expanded, None);
        assert_eq!(out_rows, direct);
        assert!(out_rows.iter().any(|r| r.path == "Module01/Sub00/File0001.ts" && r.depth == 2));

        // Reuse capacity across repeated toggles and filter queries
        let cap_before = out_rows.capacity();
        let t0 = std::time::Instant::now();
        for toggle in 0..20 {
            if toggle % 2 == 0 {
                expanded.insert("Module02".to_string());
            } else {
                expanded.remove("Module02");
            }
            flatten_cached_workspace_tree(&g, &expanded, None, &mut out_rows);
            assert!(out_rows.capacity() >= cap_before);
        }
        let elapsed_us = t0.elapsed().as_micros();

        // Filter auto-expands ancestors and sums only matching files
        flatten_cached_workspace_tree(&g, &HashSet::new(), Some("File0001"), &mut out_rows);
        assert_eq!(out_rows.len(), 3);
        assert_eq!(out_rows[0].name, "Module01");
        assert_eq!(out_rows[0].file_count, 1);
        assert_eq!(out_rows[1].name, "Sub00");
        assert_eq!(out_rows[2].name, "File0001.ts");

        if !cfg!(debug_assertions) {
            assert!(
                elapsed_us < 20_000,
                "Expected 20 toggles on 2.4k files < 20ms, got {elapsed_us}us"
            );
        }
    }
}
