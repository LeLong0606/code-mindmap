use std::collections::{HashMap, VecDeque};

const MAGIC: [u8; 4] = *b"CMG1";
const HEADER_BYTES: usize = 16;
const NODE_STRIDE_BYTES: usize = 24;
const EDGE_STRIDE_BYTES: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutNodeRect {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutEdgeRecord {
    pub from: u32,
    pub to: u32,
    pub weight: u32,
    pub flags: u32,
}

/// Computes a fast, deterministic layered layout using Tarjan SCC condensation + longest-path layering.
/// Guarantees non-overlapping bounding rectangles inside every layer and runs in milliseconds for 5k+ nodes.
pub fn compute_layered_layout(
    nodes: &[(u32, f32, f32, u32)],
    edges: &[(u32, u32, u32, u32)],
) -> (Vec<LayoutNodeRect>, Vec<LayoutEdgeRecord>) {
    if nodes.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let n = nodes.len();
    let mut id_to_idx: HashMap<u32, usize> = HashMap::with_capacity(n);
    let mut raw_adj: Vec<Vec<usize>> = vec![Vec::new(); n];

    for (i, &(id, _, _, _)) in nodes.iter().enumerate() {
        id_to_idx.insert(id, i);
    }

    let mut valid_edges = Vec::with_capacity(edges.len());
    for &(from, to, weight, flags) in edges {
        if from == to {
            continue;
        }
        if let (Some(&fi), Some(&ti)) = (id_to_idx.get(&from), id_to_idx.get(&to)) {
            raw_adj[fi].push(ti);
            valid_edges.push(LayoutEdgeRecord {
                from,
                to,
                weight,
                flags,
            });
        }
    }

    // Iterative Tarjan SCC condensation (prevents stack overflow on 5k+ chains on macOS/Unix)
    let mut idx_counter = 0usize;
    let mut indices = vec![None; n];
    let mut lowlink = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut tarjan_stack = Vec::with_capacity(n.min(256));
    let mut call_stack: Vec<(usize, usize)> = Vec::with_capacity(n.min(256));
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
                let w = adj[*edge_idx];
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
                    sccs.push(comp);
                }
                call_stack.pop();
                if let Some(&(parent, _)) = call_stack.last() {
                    lowlink[parent] = lowlink[parent].min(lowlink[v_id]);
                }
            }
        }
    }

    let mut node_to_scc = vec![0usize; n];
    for (scc_id, comp) in sccs.iter().enumerate() {
        for &ni in comp {
            node_to_scc[ni] = scc_id;
        }
    }

    let scc_count = sccs.len();
    let mut scc_adj: Vec<Vec<usize>> = vec![Vec::new(); scc_count];
    for e in &valid_edges {
        let su = node_to_scc[id_to_idx[&e.from]];
        let sv = node_to_scc[id_to_idx[&e.to]];
        if su != sv {
            scc_adj[su].push(sv);
        }
    }
    for adj in &mut scc_adj {
        adj.sort_unstable();
        adj.dedup();
    }
    let mut indegree = vec![0usize; scc_count];
    for adj in &scc_adj {
        for &v in adj {
            indegree[v] += 1;
        }
    }

    let mut scc_layer = vec![0usize; scc_count];
    let mut queue = VecDeque::new();
    for (sid, &deg) in indegree.iter().enumerate() {
        if deg == 0 {
            queue.push_back(sid);
        }
    }
    while let Some(u) = queue.pop_front() {
        let next_layer = scc_layer[u] + 1;
        for &v in &scc_adj[u] {
            if next_layer > scc_layer[v] {
                scc_layer[v] = next_layer;
            }
            indegree[v] -= 1;
            if indegree[v] == 0 {
                queue.push_back(v);
            }
        }
    }

    let max_layer = scc_layer.iter().copied().max().unwrap_or(0);
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
    for i in 0..nodes.len() {
        let l = scc_layer[node_to_scc[i]];
        layers[l].push(i);
    }

    // Sub-chunk huge layers into multiple columns (<= 35 items per column) so monoliths stay compact
    let max_per_col = 35usize;
    let col_step_x = 340.0f32;
    let row_gap_y = 28.0f32;

    let mut rects = vec![
        LayoutNodeRect {
            id: 0,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            flags: 0,
        };
        nodes.len()
    ];

    let mut col_cursor = 0usize;
    for layer_nodes in layers {
        if layer_nodes.is_empty() {
            continue;
        }
        for chunk in layer_nodes.chunks(max_per_col) {
            let x = col_cursor as f32 * col_step_x;
            let total_h: f32 = chunk
                .iter()
                .map(|&idx| nodes[idx].2.max(40.0))
                .sum::<f32>()
                + (chunk.len().saturating_sub(1) as f32 * row_gap_y);
            let mut y = -total_h * 0.5;
            for &idx in chunk {
                let (id, w, h, flags) = nodes[idx];
                let eff_w = w.max(80.0);
                let eff_h = h.max(40.0);
                rects[idx] = LayoutNodeRect {
                    id,
                    x,
                    y,
                    w: eff_w,
                    h: eff_h,
                    flags,
                };
                y += eff_h + row_gap_y;
            }
            col_cursor += 1;
        }
    }

    (rects, valid_edges)
}

pub fn encode_binary_graph(nodes: &[LayoutNodeRect], edges: &[LayoutEdgeRecord]) -> Vec<u8> {
    let total_bytes =
        HEADER_BYTES + nodes.len() * NODE_STRIDE_BYTES + edges.len() * EDGE_STRIDE_BYTES;
    let mut buf = Vec::with_capacity(total_bytes);

    buf.extend_from_slice(&MAGIC);
    buf.extend_from_slice(&(nodes.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(edges.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());

    for n in nodes {
        buf.extend_from_slice(&n.id.to_le_bytes());
        buf.extend_from_slice(&n.x.to_le_bytes());
        buf.extend_from_slice(&n.y.to_le_bytes());
        buf.extend_from_slice(&n.w.to_le_bytes());
        buf.extend_from_slice(&n.h.to_le_bytes());
        buf.extend_from_slice(&n.flags.to_le_bytes());
    }

    for e in edges {
        buf.extend_from_slice(&e.from.to_le_bytes());
        buf.extend_from_slice(&e.to.to_le_bytes());
        buf.extend_from_slice(&e.weight.to_le_bytes());
        buf.extend_from_slice(&e.flags.to_le_bytes());
    }

    buf
}

#[cfg(test)]
pub fn expected_binary_len(node_count: usize, edge_count: usize) -> Result<usize, String> {
    let nodes_bytes = node_count
        .checked_mul(NODE_STRIDE_BYTES)
        .ok_or_else(|| "Binary graph node_count overflow".to_string())?;
    let edges_bytes = edge_count
        .checked_mul(EDGE_STRIDE_BYTES)
        .ok_or_else(|| "Binary graph edge_count overflow".to_string())?;
    HEADER_BYTES
        .checked_add(nodes_bytes)
        .and_then(|v| v.checked_add(edges_bytes))
        .ok_or_else(|| "Binary graph total byte length overflow".to_string())
}

#[cfg(test)]
pub fn decode_binary_graph(
    bytes: &[u8],
) -> Result<(Vec<LayoutNodeRect>, Vec<LayoutEdgeRecord>), String> {
    if bytes.len() < HEADER_BYTES {
        return Err("Binary graph buffer too small for header".to_string());
    }
    if bytes[0..4] != MAGIC {
        return Err("Invalid binary graph magic header".to_string());
    }
    let node_count = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let edge_count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let expected = expected_binary_len(node_count, edge_count)?;
    if bytes.len() != expected {
        return Err(format!(
            "Binary graph length mismatch: expected {expected}, got {}",
            bytes.len()
        ));
    }

    let mut nodes = Vec::with_capacity(node_count);
    let mut offset = HEADER_BYTES;
    for _ in 0..node_count {
        nodes.push(LayoutNodeRect {
            id: u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()),
            x: f32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()),
            y: f32::from_le_bytes(bytes[offset + 8..offset + 12].try_into().unwrap()),
            w: f32::from_le_bytes(bytes[offset + 12..offset + 16].try_into().unwrap()),
            h: f32::from_le_bytes(bytes[offset + 16..offset + 20].try_into().unwrap()),
            flags: u32::from_le_bytes(bytes[offset + 20..offset + 24].try_into().unwrap()),
        });
        offset += NODE_STRIDE_BYTES;
    }

    let mut edges = Vec::with_capacity(edge_count);
    for _ in 0..edge_count {
        edges.push(LayoutEdgeRecord {
            from: u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()),
            to: u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()),
            weight: u32::from_le_bytes(bytes[offset + 8..offset + 12].try_into().unwrap()),
            flags: u32::from_le_bytes(bytes[offset + 12..offset + 16].try_into().unwrap()),
        });
        offset += EDGE_STRIDE_BYTES;
    }

    Ok((nodes, edges))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn p2_r2_5000_node_layout_fast_and_non_overlapping() {
        let nodes: Vec<(u32, f32, f32, u32)> = (0..5000u32)
            .map(|id| (id, 220.0, 64.0, id % 3))
            .collect();
        let mut edges = Vec::with_capacity(15000);
        for u in 0..5000u32 {
            for k in 1..=3u32 {
                let v = (u + k * 7) % 5000;
                if u != v {
                    edges.push((u, v, k, 0));
                }
            }
        }

        let t0 = Instant::now();
        let (rects, out_edges) = compute_layered_layout(&nodes, &edges);
        let elapsed_ms = t0.elapsed().as_millis();

        assert_eq!(rects.len(), 5000);
        assert!(!out_edges.is_empty());
        assert!(
            elapsed_ms < 300,
            "Expected 5000-node layout < 300ms, took {elapsed_ms}ms"
        );

        // Verify no vertical overlap among nodes sharing the exact same column x
        let mut by_col: HashMap<i32, Vec<&LayoutNodeRect>> = HashMap::new();
        for r in &rects {
            by_col.entry(r.x.round() as i32).or_default().push(r);
        }
        for (_, mut col) in by_col {
            col.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
            for pair in col.windows(2) {
                assert!(pair[0].y + pair[0].h <= pair[1].y + 0.01);
            }
        }
    }

    #[test]
    fn p2_r3_binary_graph_roundtrip_and_byte_size() {
        let nodes = vec![
            LayoutNodeRect { id: 1, x: 10.5, y: -24.0, w: 220.0, h: 64.0, flags: 3 },
            LayoutNodeRect { id: 2, x: 350.5, y: 12.25, w: 220.0, h: 80.0, flags: 0 },
        ];
        let edges = vec![LayoutEdgeRecord {
            from: 1,
            to: 2,
            weight: 14,
            flags: 1,
        }];

        let bytes = encode_binary_graph(&nodes, &edges);
        assert_eq!(bytes.len(), 16 + 2 * 24 + 1 * 16);

        let (dec_nodes, dec_edges) = decode_binary_graph(&bytes).expect("decode");
        assert_eq!(dec_nodes, nodes);
        assert_eq!(dec_edges, edges);
    }

    #[test]
    fn p2_decode_binary_graph_rejects_overflow_counts() {
        assert!(expected_binary_len(usize::MAX, 1).is_err());
        let mut buf = Vec::from(MAGIC);
        buf.extend_from_slice(&u32::MAX.to_le_bytes());
        buf.extend_from_slice(&u32::MAX.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        assert!(decode_binary_graph(&buf).is_err());
    }
}
