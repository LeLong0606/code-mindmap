use std::collections::{BTreeMap, HashMap, VecDeque};
use serde::Serialize;

use crate::graph::cluster::build_cluster_topology;
use crate::graph::model::CodeGraph;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DsmCell {
    pub row: usize,
    pub col: usize,
    pub weight: usize,
    pub is_upper_cycle: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DsmMatrixPayload {
    pub ids: Vec<String>,
    pub labels: Vec<String>,
    pub cells: Vec<DsmCell>,
    pub cycle_edge_count: usize,
}

/// Computes an SCC-triangularized Dependency Structure Matrix over depth-N clusters.
/// Topological sink dependencies appear first (low index), callers later (high index),
/// placing clean acyclic edges in the lower triangle (`row > col`) and cycle feedback edges
/// in the upper triangle (`row < col`) with `is_upper_cycle = true`.
pub fn compute_dsm_matrix(g: &CodeGraph, depth: usize) -> DsmMatrixPayload {
    let cg = build_cluster_topology(g, depth);
    let n = cg.clusters.len();
    if n == 0 {
        return DsmMatrixPayload {
            ids: Vec::new(),
            labels: Vec::new(),
            cells: Vec::new(),
            cycle_edge_count: 0,
        };
    }

    let mut id_to_raw = HashMap::with_capacity(n);
    for (i, c) in cg.clusters.iter().enumerate() {
        id_to_raw.insert(c.id.clone(), i);
    }

    let mut raw_adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for e in &cg.edges {
        if let (Some(&u), Some(&v)) = (id_to_raw.get(&e.from_cluster), id_to_raw.get(&e.to_cluster)) {
            if u != v {
                raw_adj[u].push((v, e.weight));
            }
        }
    }

    // Iterative Tarjan SCC on cluster graph (safe for deep dependency chains)
    let mut idx_counter = 0usize;
    let mut indices = vec![None; n];
    let mut lowlink = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut tarjan_stack = Vec::new();
    let mut call_stack: Vec<(usize, usize)> = Vec::new();
    let mut sccs: Vec<Vec<usize>> = Vec::new();

    for start in 0..n {
        if indices[start].is_some() {
            continue;
        }
        indices[start] = Some(idx_counter);
        lowlink[start] = idx_counter;
        idx_counter += 1;
        tarjan_stack.push(start);
        on_stack[start] = true;
        call_stack.push((start, 0));

        while let Some((v, edge_idx)) = call_stack.last_mut() {
            let v_id = *v;
            let adj = &raw_adj[v_id];
            if *edge_idx < adj.len() {
                let w = adj[*edge_idx].0;
                *edge_idx += 1;
                if indices[w].is_none() {
                    indices[w] = Some(idx_counter);
                    lowlink[w] = idx_counter;
                    idx_counter += 1;
                    tarjan_stack.push(w);
                    on_stack[w] = true;
                    call_stack.push((w, 0));
                } else if on_stack[w] {
                    if let Some(wi) = indices[w] {
                        lowlink[v_id] = lowlink[v_id].min(wi);
                    }
                }
            } else {
                if Some(lowlink[v_id]) == indices[v_id] {
                    let mut comp = Vec::new();
                    while let Some(w) = tarjan_stack.pop() {
                        on_stack[w] = false;
                        comp.push(w);
                        if w == v_id {
                            break;
                        }
                    }
                    comp.sort_by(|&a, &b| raw_adj[a].len().cmp(&raw_adj[b].len()).then_with(|| a.cmp(&b)));
                    sccs.push(comp);
                }
                call_stack.pop();
                if let Some((parent, _)) = call_stack.last() {
                    let p_id = *parent;
                    lowlink[p_id] = lowlink[p_id].min(lowlink[v_id]);
                }
            }
        }
    }

    let mut raw_to_scc = vec![0usize; n];
    for (sid, comp) in sccs.iter().enumerate() {
        for &r in comp {
            raw_to_scc[r] = sid;
        }
    }

    // Reverse topological order on SCC DAG: if caller_scc -> dep_scc, dep_scc gets LOWER index so caller row > dep col.
    let scc_count = sccs.len();
    let mut rev_scc_adj: Vec<Vec<usize>> = vec![Vec::new(); scc_count];
    for (u, adj) in raw_adj.iter().enumerate() {
        let su = raw_to_scc[u];
        for &(v, _) in adj {
            let sv = raw_to_scc[v];
            if su != sv {
                rev_scc_adj[sv].push(su);
            }
        }
    }
    let mut rev_indegree = vec![0usize; scc_count];
    for adj in &mut rev_scc_adj {
        adj.sort_unstable();
        adj.dedup();
        for &su in adj.iter() {
            rev_indegree[su] += 1;
        }
    }

    let mut q = VecDeque::new();
    for (sid, &deg) in rev_indegree.iter().enumerate() {
        if deg == 0 {
            q.push_back(sid);
        }
    }
    let mut ordered_sccs = Vec::with_capacity(scc_count);
    let mut in_ordered = vec![false; scc_count];
    while let Some(u) = q.pop_front() {
        ordered_sccs.push(u);
        in_ordered[u] = true;
        for &next in &rev_scc_adj[u] {
            rev_indegree[next] -= 1;
            if rev_indegree[next] == 0 {
                q.push_back(next);
            }
        }
    }
    if ordered_sccs.len() < scc_count {
        for (sid, &seen) in in_ordered.iter().enumerate() {
            if !seen {
                ordered_sccs.push(sid);
            }
        }
    }

    let mut order_raw = Vec::with_capacity(n);
    for sid in ordered_sccs {
        order_raw.extend_from_slice(&sccs[sid]);
    }

    let mut raw_to_pos = vec![0usize; n];
    let mut ids = Vec::with_capacity(n);
    let mut labels = Vec::with_capacity(n);
    for (pos, &raw_idx) in order_raw.iter().enumerate() {
        raw_to_pos[raw_idx] = pos;
        ids.push(cg.clusters[raw_idx].id.clone());
        labels.push(cg.clusters[raw_idx].path.clone());
    }

    let mut cell_map: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (u, adj) in raw_adj.iter().enumerate() {
        let row = raw_to_pos[u];
        for &(v, w) in adj {
            let col = raw_to_pos[v];
            *cell_map.entry((row, col)).or_insert(0) += w;
        }
    }

    let mut cells = Vec::with_capacity(cell_map.len());
    let mut cycle_edge_count = 0usize;
    for ((row, col), weight) in cell_map {
        let is_upper_cycle = row < col;
        if is_upper_cycle {
            cycle_edge_count += weight;
        }
        cells.push(DsmCell {
            row,
            col,
            weight,
            is_upper_cycle,
        });
    }

    DsmMatrixPayload {
        ids,
        labels,
        cells,
        cycle_edge_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::model::{EdgeKind, FileNode, RefEdge};
    use std::path::PathBuf;

    fn make_file(id: usize, rel: &str) -> FileNode {
        FileNode {
            id,
            rel_path: rel.to_string(),
            abs_path: PathBuf::from(rel),
            language: "csharp".to_string(),
            mtime_ms: 1,
            symbols: Vec::new(),
            is_god_file: false,
            syntax_error_count: 0,
            has_designer_merged: false,
        }
    }

    #[test]
    fn p2_r4_places_dag_edges_in_lower_triangle_and_flags_cycle_above_diagonal() {
        let mut g = CodeGraph::default();
        // A -> B -> C (acyclic chain), plus D <-> E (cycle)
        g.files.push(make_file(0, "A/a.cs"));
        g.files.push(make_file(1, "B/b.cs"));
        g.files.push(make_file(2, "C/c.cs"));
        g.files.push(make_file(3, "D/d.cs"));
        g.files.push(make_file(4, "E/e.cs"));
        g.rebuild_adjacency(vec![
            RefEdge { from_file: 0, to_file: 1, kind: EdgeKind::Import, symbol_hint: None },
            RefEdge { from_file: 1, to_file: 2, kind: EdgeKind::Import, symbol_hint: None },
            RefEdge { from_file: 3, to_file: 4, kind: EdgeKind::Import, symbol_hint: None },
            RefEdge { from_file: 4, to_file: 3, kind: EdgeKind::Import, symbol_hint: None },
        ]);

        let dsm = compute_dsm_matrix(&g, 1);
        let pos_of = |label: &str| dsm.labels.iter().position(|l| l == label).unwrap();
        let pa = pos_of("A");
        let pb = pos_of("B");
        let pc = pos_of("C");
        assert!(pc < pb && pb < pa, "Expected C < B < A in DSM order, got {:?}", dsm.labels);

        // Clean DAG edges must sit in lower triangle (row > col) with is_upper_cycle == false
        let ab = dsm.cells.iter().find(|c| c.row == pa && c.col == pb).unwrap();
        assert!(ab.row > ab.col && !ab.is_upper_cycle);
        let bc = dsm.cells.iter().find(|c| c.row == pb && c.col == pc).unwrap();
        assert!(bc.row > bc.col && !bc.is_upper_cycle);

        // Cycle D <-> E must produce at least one upper triangle cell flagged is_upper_cycle
        assert!(dsm.cells.iter().any(|c| c.is_upper_cycle && c.row < c.col));
        assert!(dsm.cycle_edge_count >= 1);
    }

    #[test]
    fn p3_dsm_iterative_tarjan_handles_5000_node_chain_without_stack_overflow() {
        let handle = std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(|| {
                let mut g = CodeGraph::default();
                let mut edges = Vec::new();
                for i in 0..5000usize {
                    g.files.push(make_file(i, &format!("M{i}/f.cs")));
                    if i + 1 < 5000 {
                        edges.push(RefEdge {
                            from_file: i,
                            to_file: i + 1,
                            kind: EdgeKind::Import,
                            symbol_hint: None,
                        });
                    }
                }
                g.rebuild_adjacency(edges);
                let dsm = compute_dsm_matrix(&g, 1);
                assert_eq!(dsm.ids.len(), 5000);
                assert_eq!(dsm.cycle_edge_count, 0);
            })
            .unwrap();
        handle.join().expect("5000-node chain must not stack overflow");
    }
}
