use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

pub type FileId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SymbolKind {
    Class,
    Struct,
    Interface,
    Function,
    Method,
    Enum,
    Module,
}

impl SymbolKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Struct => "struct",
            Self::Interface => "iface",
            Self::Function => "fn",
            Self::Method => "method",
            Self::Enum => "enum",
            Self::Module => "mod",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolNode {
    pub name: String,
    pub kind: SymbolKind,
    pub line_start: usize,
    pub line_end: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileNode {
    pub id: FileId,
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub language: String,
    pub mtime_ms: u64,
    pub symbols: Vec<SymbolNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EdgeKind {
    Import,
    Call,
    Inherit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefEdge {
    pub from_file: FileId,
    pub to_file: FileId,
    pub kind: EdgeKind,
    pub symbol_hint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub file_id: FileId,
    pub rel_path: String,
    pub symbol: Option<SymbolNode>,
    pub score: i32,
}

#[derive(Debug, Clone)]
pub struct ImpactNode {
    pub file_id: FileId,
    pub depth: usize,
}

#[derive(Debug, Clone)]
pub struct ImpactResult {
    pub target_id: FileId,
    pub nodes: Vec<ImpactNode>,
    pub edges: Vec<RefEdge>,
    pub total_affected: usize,
    pub by_folder: Vec<(String, usize)>,
}

#[derive(Debug, Clone)]
pub struct ShortestPathResult {
    pub node_ids: Vec<FileId>,
    pub edges: Vec<RefEdge>,
}

#[derive(Debug, Clone)]
pub struct SymbolRef {
    pub file_id: FileId,
    pub rel_path: String,
    pub line: usize,
    pub snippet: String,
}

#[derive(Debug, Clone, Default)]
pub struct CodeGraph {
    #[allow(dead_code)]
    pub root: PathBuf,
    pub files: Vec<FileNode>,
    pub path_to_id: HashMap<String, FileId>,
    pub lower_path_to_id: HashMap<String, FileId>,
    pub imports: HashMap<FileId, Vec<RefEdge>>,
    pub used_by: HashMap<FileId, Vec<RefEdge>>,
    pub index_duration_ms: u128,
    pub from_cache: bool,
}

impl CodeGraph {
    pub fn normalize_rel(rel: &str) -> String {
        rel.replace('\\', "/").trim_start_matches("./").to_string()
    }

    pub fn file_by_rel_path(&self, rel: &str) -> Option<FileId> {
        let norm = Self::normalize_rel(rel);
        self.path_to_id
            .get(&norm)
            .copied()
            .or_else(|| self.lower_path_to_id.get(&norm.to_ascii_lowercase()).copied())
    }

    pub fn rebuild_adjacency(&mut self, edges: Vec<RefEdge>) {
        self.path_to_id.clear();
        self.lower_path_to_id.clear();
        for f in &self.files {
            self.path_to_id.insert(f.rel_path.clone(), f.id);
            self.lower_path_to_id
                .insert(f.rel_path.to_ascii_lowercase(), f.id);
        }
        self.imports.clear();
        self.used_by.clear();
        for edge in edges {
            if edge.from_file == edge.to_file {
                continue;
            }
            self.imports
                .entry(edge.from_file)
                .or_default()
                .push(edge.clone());
            self.used_by
                .entry(edge.to_file)
                .or_default()
                .push(edge);
        }
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self
                .files
                .iter()
                .take(limit)
                .map(|f| SearchHit {
                    file_id: f.id,
                    rel_path: f.rel_path.clone(),
                    symbol: None,
                    score: 0,
                })
                .collect();
        }

        let mut hits = Vec::new();
        for f in &self.files {
            let lower_path = f.rel_path.to_ascii_lowercase();
            let base = lower_path.rsplit('/').next().unwrap_or(&lower_path);
            if base == q {
                hits.push(SearchHit {
                    file_id: f.id,
                    rel_path: f.rel_path.clone(),
                    symbol: None,
                    score: 1000,
                });
            } else if base.starts_with(&q) {
                hits.push(SearchHit {
                    file_id: f.id,
                    rel_path: f.rel_path.clone(),
                    symbol: None,
                    score: 850 - base.len() as i32,
                });
            } else if lower_path.contains(&q) {
                hits.push(SearchHit {
                    file_id: f.id,
                    rel_path: f.rel_path.clone(),
                    symbol: None,
                    score: 600 - lower_path.len() as i32,
                });
            }

            for sym in &f.symbols {
                let lower_sym = sym.name.to_ascii_lowercase();
                if lower_sym == q {
                    hits.push(SearchHit {
                        file_id: f.id,
                        rel_path: f.rel_path.clone(),
                        symbol: Some(sym.clone()),
                        score: 950,
                    });
                } else if lower_sym.starts_with(&q) {
                    hits.push(SearchHit {
                        file_id: f.id,
                        rel_path: f.rel_path.clone(),
                        symbol: Some(sym.clone()),
                        score: 780 - lower_sym.len() as i32,
                    });
                } else if lower_sym.contains(&q) {
                    hits.push(SearchHit {
                        file_id: f.id,
                        rel_path: f.rel_path.clone(),
                        symbol: Some(sym.clone()),
                        score: 520 - lower_sym.len() as i32,
                    });
                }
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.rel_path.cmp(&b.rel_path))
        });
        hits.truncate(limit);
        hits
    }

    pub fn compute_impact(
        &self,
        target_id: FileId,
        max_depth: usize,
        max_nodes: usize,
    ) -> Option<ImpactResult> {
        self.files.get(target_id)?;
        let max_d = max_depth.clamp(1, 5);
        let cap = max_nodes.max(1);

        let mut visited: HashSet<FileId> = HashSet::new();
        visited.insert(target_id);
        let mut queue: VecDeque<(FileId, usize)> = VecDeque::new();
        queue.push_back((target_id, 0));

        let mut all_callers: Vec<ImpactNode> = Vec::new();
        let mut folder_counts: HashMap<String, usize> = HashMap::new();

        while let Some((cur, depth)) = queue.pop_front() {
            if depth >= max_d {
                continue;
            }
            if let Some(callers) = self.used_by.get(&cur) {
                for edge in callers {
                    let caller_id = edge.from_file;
                    if visited.insert(caller_id) {
                        let next_depth = depth + 1;
                        all_callers.push(ImpactNode {
                            file_id: caller_id,
                            depth: next_depth,
                        });
                        if let Some(f) = self.files.get(caller_id) {
                            let top_folder = f
                                .rel_path
                                .split('/')
                                .next()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("root")
                                .to_string();
                            *folder_counts.entry(top_folder).or_insert(0) += 1;
                        }
                        queue.push_back((caller_id, next_depth));
                    }
                }
            }
        }

        let total_affected = all_callers.len();
        let mut by_folder: Vec<(String, usize)> = folder_counts.into_iter().collect();
        by_folder.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let displayed_nodes: Vec<ImpactNode> = all_callers.into_iter().take(cap).collect();
        let mut displayed_set: HashSet<FileId> = displayed_nodes.iter().map(|n| n.file_id).collect();
        displayed_set.insert(target_id);

        let mut edges = Vec::new();
        let mut seen_edges: HashSet<(FileId, FileId)> = HashSet::new();
        for &nid in &displayed_set {
            if let Some(imps) = self.imports.get(&nid) {
                for e in imps {
                    if displayed_set.contains(&e.to_file) && seen_edges.insert((e.from_file, e.to_file)) {
                        edges.push(e.clone());
                    }
                }
            }
        }

        Some(ImpactResult {
            target_id,
            nodes: displayed_nodes,
            edges,
            total_affected,
            by_folder,
        })
    }

    pub fn find_shortest_path(&self, from_id: FileId, to_id: FileId) -> Option<ShortestPathResult> {
        if self.files.get(from_id).is_none() || self.files.get(to_id).is_none() {
            return None;
        }
        if from_id == to_id {
            return Some(ShortestPathResult {
                node_ids: vec![from_id],
                edges: Vec::new(),
            });
        }

        let mut visited: HashSet<FileId> = HashSet::new();
        let mut parent: HashMap<FileId, (FileId, RefEdge)> = HashMap::new();
        let mut queue: VecDeque<FileId> = VecDeque::new();

        visited.insert(from_id);
        queue.push_back(from_id);

        let mut found = false;
        while let Some(cur) = queue.pop_front() {
            if cur == to_id {
                found = true;
                break;
            }
            if let Some(imps) = self.imports.get(&cur) {
                for e in imps {
                    let next = e.to_file;
                    if visited.insert(next) {
                        parent.insert(next, (cur, e.clone()));
                        queue.push_back(next);
                    }
                }
            }
        }

        if !found {
            return None;
        }

        let mut node_ids = vec![to_id];
        let mut edges = Vec::new();
        let mut cur = to_id;
        while let Some((prev, edge)) = parent.get(&cur) {
            edges.push(edge.clone());
            node_ids.push(*prev);
            cur = *prev;
            if cur == from_id {
                break;
            }
        }
        node_ids.reverse();
        edges.reverse();

        Some(ShortestPathResult { node_ids, edges })
    }

    pub fn find_symbol_references(
        &self,
        file_id: FileId,
        symbol_name: &str,
        limit: usize,
    ) -> Vec<SymbolRef> {
        let needle = symbol_name.trim();
        if needle.is_empty() || self.files.get(file_id).is_none() {
            return Vec::new();
        }

        let mut candidate_ids: Vec<FileId> = Vec::new();
        let mut seen: HashSet<FileId> = HashSet::new();
        if let Some(callers) = self.used_by.get(&file_id) {
            for e in callers {
                if seen.insert(e.from_file) {
                    candidate_ids.push(e.from_file);
                }
            }
        }
        if seen.insert(file_id) {
            candidate_ids.push(file_id);
        }

        // If no callers were resolved, also check sibling files in the same directory
        if candidate_ids.len() == 1 {
            let parent_dir = self.files[file_id]
                .rel_path
                .rsplit_once('/')
                .map(|(d, _)| d)
                .unwrap_or("");
            for f in &self.files {
                let f_dir = f.rel_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                if f_dir == parent_dir && seen.insert(f.id) {
                    candidate_ids.push(f.id);
                    if candidate_ids.len() >= 32 {
                        break;
                    }
                }
            }
        }

        let mut refs = Vec::new();
        for cid in candidate_ids {
            let Some(f) = self.files.get(cid) else {
                continue;
            };
            let Ok(bytes) = std::fs::read(&f.abs_path) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            for (idx, raw_line) in text.lines().enumerate() {
                if contains_whole_word(raw_line, needle) {
                    let trimmed = raw_line.trim();
                    let snippet = if trimmed.chars().count() > 120 {
                        format!("{}…", trimmed.chars().take(120).collect::<String>())
                    } else {
                        trimmed.to_string()
                    };
                    refs.push(SymbolRef {
                        file_id: f.id,
                        rel_path: f.rel_path.clone(),
                        line: idx + 1,
                        snippet,
                    });
                    if refs.len() >= limit {
                        return refs;
                    }
                }
            }
        }
        refs
    }

    /// Returns sorted SCC groups (each with size >= 2) representing distinct circular dependency cycles.
    pub fn find_cycle_groups(&self) -> Vec<Vec<FileId>> {
        let n = self.files.len();
        if n == 0 {
            return Vec::new();
        }
        let mut index_counter = 0usize;
        let mut indices: Vec<Option<usize>> = vec![None; n];
        let mut lowlink: Vec<usize> = vec![0; n];
        let mut on_stack: Vec<bool> = vec![false; n];
        let mut tarjan_stack: Vec<FileId> = Vec::new();
        let mut call_stack: Vec<(FileId, usize)> = Vec::new();
        let mut groups: Vec<Vec<FileId>> = Vec::new();

        for start in 0..n {
            if indices[start].is_some() {
                continue;
            }
            indices[start] = Some(index_counter);
            lowlink[start] = index_counter;
            index_counter += 1;
            on_stack[start] = true;
            tarjan_stack.push(start);
            call_stack.push((start, 0));

            while let Some((v, edge_idx)) = call_stack.last_mut() {
                let v_id = *v;
                let adj = self.imports.get(&v_id);
                let adj_len = adj.map_or(0, Vec::len);

                if *edge_idx < adj_len {
                    let w = adj.unwrap()[*edge_idx].to_file;
                    *edge_idx += 1;
                    if w >= n {
                        continue;
                    }
                    if indices[w].is_none() {
                        indices[w] = Some(index_counter);
                        lowlink[w] = index_counter;
                        index_counter += 1;
                        on_stack[w] = true;
                        tarjan_stack.push(w);
                        call_stack.push((w, 0));
                    } else if on_stack[w] {
                        if let Some(w_idx) = indices[w] {
                            if w_idx < lowlink[v_id] {
                                lowlink[v_id] = w_idx;
                            }
                        }
                    }
                } else {
                    if Some(lowlink[v_id]) == indices[v_id] {
                        let mut scc = Vec::new();
                        while let Some(w) = tarjan_stack.pop() {
                            on_stack[w] = false;
                            scc.push(w);
                            if w == v_id {
                                break;
                            }
                        }
                        if scc.len() >= 2 {
                            scc.sort_unstable();
                            groups.push(scc);
                        }
                    }
                    call_stack.pop();
                    if let Some((parent, _)) = call_stack.last() {
                        let p_id = *parent;
                        if lowlink[v_id] < lowlink[p_id] {
                            lowlink[p_id] = lowlink[v_id];
                        }
                    }
                }
            }
        }

        groups.sort_by_key(|g| g[0]);
        groups
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn contains_whole_word(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || hb.len() < nb.len() {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs_pos = start + pos;
        let left_ok = abs_pos == 0 || !is_ident_byte(hb[abs_pos - 1]);
        let right_idx = abs_pos + nb.len();
        let right_ok = right_idx >= hb.len() || !is_ident_byte(hb[right_idx]);
        if left_ok && right_ok {
            return true;
        }
        start = abs_pos + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_by_rel_path_supports_case_insensitive_fallback() {
        let mut g = CodeGraph::default();
        g.files.push(FileNode {
            id: 0,
            rel_path: "src/Panel/App.tsx".to_string(),
            abs_path: PathBuf::from("src/Panel/App.tsx"),
            language: "tsx".to_string(),
            mtime_ms: 0,
            symbols: Vec::new(),
        });
        g.rebuild_adjacency(Vec::new());

        assert_eq!(g.file_by_rel_path("src/Panel/App.tsx"), Some(0));
        assert_eq!(g.file_by_rel_path(r"SRC\panel\app.tsx"), Some(0));
        assert_eq!(g.file_by_rel_path("src/missing.tsx"), None);
    }

    fn make_sample_graph() -> CodeGraph {
        let mut g = CodeGraph::default();
        let paths = [
            "DataAccess/Connect.cs",
            "Process/Auth.cs",
            "Process/Billing.cs",
            "UserInterface/frmMain.cs",
            "UserInterface/frmPay.cs",
            "Isolated/Other.cs",
        ];
        for (id, p) in paths.iter().enumerate() {
            g.files.push(FileNode {
                id,
                rel_path: (*p).to_string(),
                abs_path: PathBuf::from(p),
                language: "csharp".to_string(),
                mtime_ms: 1,
                symbols: Vec::new(),
            });
        }
        // frmMain(3) -> Auth(1) -> Connect(0)
        // frmPay(4) -> Billing(2) -> Connect(0)
        // Cycle: Auth(1) -> Billing(2) -> Auth(1)
        g.rebuild_adjacency(vec![
            RefEdge { from_file: 1, to_file: 0, kind: EdgeKind::Call, symbol_hint: Some("Connect".into()) },
            RefEdge { from_file: 2, to_file: 0, kind: EdgeKind::Call, symbol_hint: Some("Connect".into()) },
            RefEdge { from_file: 3, to_file: 1, kind: EdgeKind::Call, symbol_hint: Some("Auth".into()) },
            RefEdge { from_file: 4, to_file: 2, kind: EdgeKind::Call, symbol_hint: Some("Billing".into()) },
            RefEdge { from_file: 1, to_file: 2, kind: EdgeKind::Call, symbol_hint: Some("Billing".into()) },
            RefEdge { from_file: 2, to_file: 1, kind: EdgeKind::Call, symbol_hint: Some("Auth".into()) },
        ]);
        g
    }

    #[test]
    fn compute_impact_handles_cycles_folder_counts_and_cap() {
        let g = make_sample_graph();
        let full = g.compute_impact(0, 3, 40).expect("impact");
        assert_eq!(full.total_affected, 4);
        assert_eq!(full.nodes.len(), 4);
        assert_eq!(full.by_folder, vec![("Process".into(), 2), ("UserInterface".into(), 2)]);
        assert!(full.nodes.iter().any(|n| n.file_id == 1 && n.depth == 1));
        assert!(full.nodes.iter().any(|n| n.file_id == 3 && n.depth == 2));

        // Capping displayed nodes preserves true total_affected
        let capped = g.compute_impact(0, 3, 2).expect("capped impact");
        assert_eq!(capped.nodes.len(), 2);
        assert_eq!(capped.total_affected, 4);
    }

    #[test]
    fn find_shortest_path_finds_chain_and_returns_none_when_disconnected() {
        let g = make_sample_graph();
        let path = g.find_shortest_path(3, 0).expect("path 3 -> 0");
        assert_eq!(path.node_ids, vec![3, 1, 0]);
        assert_eq!(path.edges.len(), 2);

        assert!(g.find_shortest_path(3, 5).is_none());
    }

    #[test]
    fn find_symbol_references_scopes_to_callers_with_whole_word_match() {
        let tmp = std::env::temp_dir().join(format!(
            "code_mindmap_symrefs_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        let a_path = tmp.join("a.ts");
        let b_path = tmp.join("b.ts");
        std::fs::write(&a_path, "export function formatUser() {}\n").unwrap();
        std::fs::write(&b_path, "const formatUserEx = 1;\nformatUser();\n").unwrap();

        let mut g = CodeGraph::default();
        g.files.push(FileNode {
            id: 0,
            rel_path: "a.ts".into(),
            abs_path: a_path,
            language: "typescript".into(),
            mtime_ms: 1,
            symbols: vec![],
        });
        g.files.push(FileNode {
            id: 1,
            rel_path: "b.ts".into(),
            abs_path: b_path,
            language: "typescript".into(),
            mtime_ms: 1,
            symbols: vec![],
        });
        g.rebuild_adjacency(vec![RefEdge {
            from_file: 1,
            to_file: 0,
            kind: EdgeKind::Import,
            symbol_hint: Some("formatUser".into()),
        }]);

        let refs = g.find_symbol_references(0, "formatUser", 20);
        // Should match line 2 of b.ts (not line 1 formatUserEx) and line 1 of a.ts
        assert!(refs.iter().any(|r| r.file_id == 1 && r.line == 2));
        assert!(!refs.iter().any(|r| r.file_id == 1 && r.line == 1));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn find_cycle_groups_separates_distinct_cycles_with_bridge() {
        let mut g = CodeGraph::default();
        for id in 0..6 {
            g.files.push(FileNode {
                id,
                rel_path: format!("f{id}.ts"),
                abs_path: PathBuf::from(format!("f{id}.ts")),
                language: "typescript".into(),
                mtime_ms: 1,
                symbols: vec![],
            });
        }
        g.rebuild_adjacency(vec![
            // Cycle 1: 0 <-> 1
            RefEdge { from_file: 0, to_file: 1, kind: EdgeKind::Import, symbol_hint: None },
            RefEdge { from_file: 1, to_file: 0, kind: EdgeKind::Import, symbol_hint: None },
            // One-way bridge from Cycle 1 to Cycle 2 (must NOT merge them)
            RefEdge { from_file: 0, to_file: 2, kind: EdgeKind::Import, symbol_hint: None },
            // Cycle 2: 2 <-> 3
            RefEdge { from_file: 2, to_file: 3, kind: EdgeKind::Import, symbol_hint: None },
            RefEdge { from_file: 3, to_file: 2, kind: EdgeKind::Import, symbol_hint: None },
            // Acyclic nodes: 4 -> 0, 5 isolated
            RefEdge { from_file: 4, to_file: 0, kind: EdgeKind::Import, symbol_hint: None },
        ]);
        assert_eq!(g.find_cycle_groups(), vec![vec![0, 1], vec![2, 3]]);
    }
}
