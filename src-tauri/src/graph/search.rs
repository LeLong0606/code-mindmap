use std::collections::{BinaryHeap, HashMap, HashSet};

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32String};

use crate::graph::model::{FileId, FileNode, RefEdge, SearchHit};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedQuery {
    pub exts: Vec<String>,
    pub dirs: Vec<String>,
    pub cycle: Option<bool>,
    pub god: Option<bool>,
    pub terms: String,
}

impl ParsedQuery {
    pub fn has_filters(&self) -> bool {
        !self.exts.is_empty()
            || !self.dirs.is_empty()
            || self.cycle.is_some()
            || self.god.is_some()
    }
}

fn parse_bool_flag(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "" | "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

pub fn parse_query(raw: &str) -> ParsedQuery {
    let mut parsed = ParsedQuery::default();
    let mut free_terms: Vec<&str> = Vec::new();

    for token in raw.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("ext:") {
            let mut any = false;
            for part in rest.split(',') {
                let ext = part.trim().trim_start_matches('.');
                if !ext.is_empty() {
                    parsed.exts.push(ext.to_string());
                    any = true;
                }
            }
            if !any && !rest.is_empty() {
                free_terms.push(token);
            }
        } else if let Some(rest) = lower.strip_prefix("dir:") {
            let norm = rest.replace('\\', "/");
            let trimmed = norm.trim_matches('/');
            if !trimmed.is_empty() {
                parsed.dirs.push(trimmed.to_string());
            }
        } else if let Some(rest) = lower.strip_prefix("cycle:") {
            if let Some(flag) = parse_bool_flag(rest) {
                parsed.cycle = Some(flag);
            } else {
                free_terms.push(token);
            }
        } else if let Some(rest) = lower.strip_prefix("god:") {
            if let Some(flag) = parse_bool_flag(rest) {
                parsed.god = Some(flag);
            } else {
                free_terms.push(token);
            }
        } else {
            free_terms.push(token);
        }
    }

    parsed.terms = free_terms.join(" ");
    parsed
}

pub const MAX_SEARCH_LIMIT: usize = 200;

pub fn clamp_search_limit(limit: usize) -> usize {
    limit.min(MAX_SEARCH_LIMIT)
}

#[derive(Debug, Clone)]
pub struct SearchFileMeta {
    pub file_id: FileId,
    pub rel_path_rank: usize,
    pub ext_lower: String,
    pub dir_lower: String,
    pub base_lower: String,
    pub rel_utf32: Utf32String,
    pub base_utf32: Utf32String,
    pub symbols_utf32: Vec<Utf32String>,
    pub is_god: bool,
    pub in_cycle: bool,
    pub used_by_count: usize,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct ScoredRef {
    pub file_id: FileId,
    pub symbol_idx: Option<usize>,
    pub score: i32,
    pub rel_path_rank: usize,
}

impl ScoredRef {
    fn cmp_better(&self, other: &Self) -> std::cmp::Ordering {
        other
            .score
            .cmp(&self.score)
            .then_with(|| self.rel_path_rank.cmp(&other.rel_path_rank))
            .then_with(|| self.symbol_idx.cmp(&other.symbol_idx))
            .then_with(|| self.file_id.cmp(&other.file_id))
    }
}

/// Max-heap wrapper ordered so `peek()` holds the worst of the top-K candidates.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct WorstFirst(pub ScoredRef);

impl Ord for WorstFirst {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other
            .0
            .score
            .cmp(&self.0.score)
            .then_with(|| self.0.rel_path_rank.cmp(&other.0.rel_path_rank))
            .then_with(|| self.0.symbol_idx.cmp(&other.0.symbol_idx))
            .then_with(|| self.0.file_id.cmp(&other.0.file_id))
    }
}

impl PartialOrd for WorstFirst {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Persistent per-worker scratch buffers reused across search queries to avoid
/// per-keystroke `Matcher`, `BinaryHeap`, and `Vec` reallocations.
pub struct SearchScratch {
    pub path_matcher: Matcher,
    pub sym_matcher: Matcher,
    pub matched_indices: Vec<(usize, usize)>,
    pub heap_buf: BinaryHeap<WorstFirst>,
    pub scored_buf: Vec<ScoredRef>,
}

impl Default for SearchScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchScratch {
    pub fn new() -> Self {
        Self {
            path_matcher: Matcher::new(Config::DEFAULT.match_paths()),
            sym_matcher: Matcher::new(Config::DEFAULT),
            matched_indices: Vec::with_capacity(256),
            heap_buf: BinaryHeap::with_capacity(MAX_SEARCH_LIMIT + 1),
            scored_buf: Vec::with_capacity(MAX_SEARCH_LIMIT + 1),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SearchIndex {
    entries: Vec<SearchFileMeta>,
}

impl SearchIndex {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn build(
        files: &[FileNode],
        cycle_files: &HashSet<FileId>,
        used_by: &HashMap<FileId, Vec<RefEdge>>,
    ) -> Self {
        let mut sorted_idx: Vec<usize> = (0..files.len()).collect();
        sorted_idx.sort_unstable_by(|&a, &b| files[a].rel_path.cmp(&files[b].rel_path));
        let mut ranks = vec![0usize; files.len()];
        let mut current_rank = 0usize;
        for (pos, &idx) in sorted_idx.iter().enumerate() {
            if pos > 0 && files[idx].rel_path != files[sorted_idx[pos - 1]].rel_path {
                current_rank = pos;
            }
            ranks[idx] = current_rank;
        }

        let mut entries = Vec::with_capacity(files.len());
        for (idx, f) in files.iter().enumerate() {
            let lower_rel = f.rel_path.to_ascii_lowercase();
            let (dir_lower, base_lower) = match lower_rel.rsplit_once('/') {
                Some((d, b)) => (d.to_string(), b.to_string()),
                None => (String::new(), lower_rel.clone()),
            };
            let ext_lower = base_lower
                .rsplit_once('.')
                .map(|(_, e)| e.to_string())
                .unwrap_or_default();
            let base_slice = f.rel_path.rsplit('/').next().unwrap_or(&f.rel_path);
            let rel_utf32 = Utf32String::from(f.rel_path.as_str());
            let base_utf32 = Utf32String::from(base_slice);
            let symbols_utf32 = f
                .symbols
                .iter()
                .map(|s| Utf32String::from(s.name.as_str()))
                .collect();

            entries.push(SearchFileMeta {
                file_id: f.id,
                rel_path_rank: ranks[idx],
                ext_lower,
                dir_lower,
                base_lower,
                rel_utf32,
                base_utf32,
                symbols_utf32,
                is_god: f.is_god_file,
                in_cycle: cycle_files.contains(&f.id),
                used_by_count: used_by.get(&f.id).map_or(0, Vec::len),
            });
        }
        Self { entries }
    }

    fn matches_filters(meta: &SearchFileMeta, pq: &ParsedQuery) -> bool {
        if !pq.exts.is_empty() && !pq.exts.iter().any(|e| meta.ext_lower == *e) {
            return false;
        }
        if !pq.dirs.is_empty() && !pq.dirs.iter().any(|d| meta.dir_lower.contains(d)) {
            return false;
        }
        if let Some(want_cycle) = pq.cycle {
            if meta.in_cycle != want_cycle {
                return false;
            }
        }
        if let Some(want_god) = pq.god {
            if meta.is_god != want_god {
                return false;
            }
        }
        true
    }

    #[allow(dead_code)]
    pub fn search(&self, files: &[FileNode], query: &str, limit: usize) -> Vec<SearchHit> {
        let mut scratch = SearchScratch::default();
        self.search_with_scratch(files, query, limit, &mut scratch)
    }

    pub fn search_with_scratch(
        &self,
        files: &[FileNode],
        query: &str,
        limit: usize,
        scratch: &mut SearchScratch,
    ) -> Vec<SearchHit> {
        let limit = clamp_search_limit(limit);
        if limit == 0 || self.entries.is_empty() {
            return Vec::new();
        }

        let pq = parse_query(query);
        if pq.terms.is_empty() {
            if !pq.has_filters() {
                return files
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

            scratch.matched_indices.clear();
            for (entry_idx, meta) in self.entries.iter().enumerate() {
                if Self::matches_filters(meta, &pq) && files.get(meta.file_id).is_some() {
                    scratch.matched_indices.push((entry_idx, meta.file_id));
                }
            }

            let entries = &self.entries;
            let cmp_filter = |a: &(usize, usize), b: &(usize, usize)| {
                let ma = &entries[a.0];
                let mb = &entries[b.0];
                mb.used_by_count
                    .cmp(&ma.used_by_count)
                    .then_with(|| mb.is_god.cmp(&ma.is_god))
                    .then_with(|| ma.rel_path_rank.cmp(&mb.rel_path_rank))
            };
            if scratch.matched_indices.len() > limit {
                scratch
                    .matched_indices
                    .select_nth_unstable_by(limit - 1, cmp_filter);
                scratch.matched_indices.truncate(limit);
            }
            scratch.matched_indices.sort_unstable_by(cmp_filter);

            return scratch
                .matched_indices
                .iter()
                .filter_map(|&(entry_idx, file_id)| {
                    let meta = &entries[entry_idx];
                    let f = files.get(file_id)?;
                    Some(SearchHit {
                        file_id: f.id,
                        rel_path: f.rel_path.clone(),
                        symbol: None,
                        score: (meta.used_by_count as i32) + if meta.is_god { 50 } else { 0 },
                    })
                })
                .collect();
        }

        let pattern = Pattern::parse(&pq.terms, CaseMatching::Smart, Normalization::Smart);
        let terms_lower = pq.terms.to_ascii_lowercase();
        let single_term = !terms_lower.contains(' ');

        scratch.heap_buf.clear();
        scratch.scored_buf.clear();

        let push_candidate = |heap: &mut BinaryHeap<WorstFirst>, cand: ScoredRef| {
            if heap.len() < limit {
                heap.push(WorstFirst(cand));
            } else if let Some(worst) = heap.peek() {
                if cand.cmp_better(&worst.0) == std::cmp::Ordering::Less {
                    heap.pop();
                    heap.push(WorstFirst(cand));
                }
            }
        };

        for meta in &self.entries {
            if !Self::matches_filters(meta, &pq) {
                continue;
            }
            let Some(f) = files.get(meta.file_id) else {
                continue;
            };

            let graph_bonus = (meta.used_by_count.min(50) * 2) as i32;
            let rel_score = pattern.score(meta.rel_utf32.slice(..), &mut scratch.path_matcher);
            let base_score = if rel_score.is_some() {
                pattern.score(meta.base_utf32.slice(..), &mut scratch.path_matcher)
            } else {
                None
            };

            if let Some(best_path_raw) = match (base_score, rel_score) {
                (Some(b), Some(r)) => Some(b.max(r) as i32),
                (Some(b), None) => Some(b as i32),
                (None, Some(r)) => Some(r as i32),
                (None, None) => None,
            } {
                let mut total = best_path_raw + graph_bonus;
                if base_score.is_some() {
                    total += 160;
                }
                if single_term {
                    if meta.base_lower == terms_lower {
                        total += 400;
                    } else if meta.base_lower.starts_with(&terms_lower) {
                        total += 180;
                    }
                }
                push_candidate(
                    &mut scratch.heap_buf,
                    ScoredRef {
                        file_id: f.id,
                        symbol_idx: None,
                        score: total,
                        rel_path_rank: meta.rel_path_rank,
                    },
                );
            }

            for (idx, sym_u32) in meta.symbols_utf32.iter().enumerate() {
                if let Some(raw_score) = pattern.score(sym_u32.slice(..), &mut scratch.sym_matcher)
                {
                    let mut total = raw_score as i32 + graph_bonus + 40;
                    if single_term {
                        let sym_name = &f.symbols[idx].name;
                        if sym_name.eq_ignore_ascii_case(&terms_lower) {
                            total += 320;
                        }
                    }
                    push_candidate(
                        &mut scratch.heap_buf,
                        ScoredRef {
                            file_id: f.id,
                            symbol_idx: Some(idx),
                            score: total,
                            rel_path_rank: meta.rel_path_rank,
                        },
                    );
                }
            }
        }

        scratch
            .scored_buf
            .extend(scratch.heap_buf.drain().map(|w| w.0));
        scratch
            .scored_buf
            .sort_unstable_by(|a, b| a.cmp_better(b));

        scratch
            .scored_buf
            .iter()
            .filter_map(|h| {
                let f = files.get(h.file_id)?;
                Some(SearchHit {
                    file_id: f.id,
                    rel_path: f.rel_path.clone(),
                    symbol: h.symbol_idx.and_then(|idx| f.symbols.get(idx).cloned()),
                    score: h.score,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::model::{CodeGraph, EdgeKind, SymbolKind, SymbolNode};
    use std::path::PathBuf;
    use std::time::Instant;

    fn make_sample_graph() -> CodeGraph {
        let mut g = CodeGraph::default();
        g.files.push(FileNode {
            id: 0,
            rel_path: "UserInterface/OrderForm.cs".into(),
            abs_path: PathBuf::from("UserInterface/OrderForm.cs"),
            language: "csharp".into(),
            mtime_ms: 1,
            is_god_file: true,
            symbols: vec![SymbolNode {
                name: "OrderForm".into(),
                kind: SymbolKind::Class,
                line_start: 5,
                line_end: 120,
            }],
            ..Default::default()
        });
        g.files.push(FileNode {
            id: 1,
            rel_path: "Services/OrderService.cs".into(),
            abs_path: PathBuf::from("Services/OrderService.cs"),
            language: "csharp".into(),
            mtime_ms: 1,
            symbols: vec![SymbolNode {
                name: "OrderService".into(),
                kind: SymbolKind::Class,
                line_start: 3,
                line_end: 80,
            }],
            ..Default::default()
        });
        g.files.push(FileNode {
            id: 2,
            rel_path: "src/utils/dateFormatter.ts".into(),
            abs_path: PathBuf::from("src/utils/dateFormatter.ts"),
            language: "typescript".into(),
            mtime_ms: 1,
            symbols: vec![SymbolNode {
                name: "formatOrderDate".into(),
                kind: SymbolKind::Function,
                line_start: 1,
                line_end: 15,
            }],
            ..Default::default()
        });
        g.rebuild_adjacency(vec![
            RefEdge {
                from_file: 0,
                to_file: 1,
                kind: EdgeKind::Import,
                symbol_hint: None,
            },
            RefEdge {
                from_file: 1,
                to_file: 0,
                kind: EdgeKind::Import,
                symbol_hint: None,
            },
        ]);
        g
    }

    #[test]
    fn parse_query_extracts_filters_and_free_terms() {
        let pq = parse_query("ext:.cs,tsx dir:UI\\Forms cycle: god:false ordfrm Order");
        assert_eq!(pq.exts, vec!["cs", "tsx"]);
        assert_eq!(pq.dirs, vec!["ui/forms"]);
        assert_eq!(pq.cycle, Some(true));
        assert_eq!(pq.god, Some(false));
        assert_eq!(pq.terms, "ordfrm Order");
    }

    #[test]
    fn fuzzy_subsequence_and_camelcase_match_files_and_symbols() {
        let g = make_sample_graph();
        let file_hits = g.search("ordfrm", 10);
        assert!(
            file_hits
                .first()
                .is_some_and(|h| h.rel_path == "UserInterface/OrderForm.cs"),
            "Expected OrderForm.cs first, got {:?}",
            file_hits.iter().map(|h| &h.rel_path).collect::<Vec<_>>()
        );

        let sym_hits = g.search("OrdSvc", 10);
        assert!(
            sym_hits.iter().any(|h| {
                h.rel_path == "Services/OrderService.cs"
                    && h.symbol.as_ref().is_some_and(|s| s.name == "OrderService")
            }),
            "Expected OrderService symbol hit"
        );
    }

    #[test]
    fn structured_filters_work_standalone_and_combined() {
        let g = make_sample_graph();

        let ts_hits = g.search("ext:ts", 10);
        assert_eq!(ts_hits.len(), 1);
        assert_eq!(ts_hits[0].rel_path, "src/utils/dateFormatter.ts");

        let multi_ext = g.search("ext:cs,ts", 10);
        assert_eq!(multi_ext.len(), 3);

        let god_hits = g.search("god:", 10);
        assert_eq!(god_hits.len(), 1);
        assert_eq!(god_hits[0].rel_path, "UserInterface/OrderForm.cs");

        let non_cycle = g.search("cycle:false", 10);
        assert_eq!(non_cycle.len(), 1);
        assert_eq!(non_cycle[0].rel_path, "src/utils/dateFormatter.ts");

        let combined = g.search("ext:cs dir:userinterface cycle: ordfrm", 10);
        assert!(!combined.is_empty());
        assert!(combined
            .iter()
            .all(|h| h.rel_path == "UserInterface/OrderForm.cs"));
    }

    #[test]
    fn search_12k_files_50k_symbols_latency() {
        let mut g = CodeGraph::default();
        let total_files = 12_000usize;
        for id in 0..total_files {
            let folder = format!("Mod{:02}/Sub{:02}", id % 100, (id / 100) % 20);
            let rel_path = if id == 5050 {
                "Mod50/UI/OrderForm.cs".to_string()
            } else {
                format!("{folder}/LegacyEntity{id}.cs")
            };
            let syms: Vec<SymbolNode> = (0..5)
                .map(|j| SymbolNode {
                    name: if id == 5050 && j == 0 {
                        "OrderForm".to_string()
                    } else {
                        format!("HandleEntity{id}Step{j}")
                    },
                    kind: SymbolKind::Method,
                    line_start: j * 10 + 1,
                    line_end: j * 10 + 8,
                })
                .collect();
            g.files.push(FileNode {
                id,
                rel_path: rel_path.clone(),
                abs_path: PathBuf::from(rel_path),
                language: "csharp".into(),
                mtime_ms: 1,
                is_god_file: id % 200 == 0,
                symbols: syms,
                ..Default::default()
            });
        }
        let mut edges = Vec::new();
        for id in 0..1000usize {
            edges.push(RefEdge {
                from_file: id,
                to_file: (id + 1) % 1000,
                kind: EdgeKind::Import,
                symbol_hint: None,
            });
        }
        g.rebuild_adjacency(edges);

        // 12,000 files * 5 symbols = 60,000 symbols (> 50k symbols)
        let t0 = Instant::now();
        let hits = g.search("ordfrm", 30);
        let fuzzy_elapsed_us = t0.elapsed().as_micros();

        let t1 = Instant::now();
        let filtered_hits = g.search("ext:cs dir:mod50 ordfrm", 30);
        let filtered_elapsed_us = t1.elapsed().as_micros();

        println!(
            "12k files / 60k symbols search latency: fuzzy={}us ({:.2}ms), filtered={}us ({:.2}ms)",
            fuzzy_elapsed_us,
            fuzzy_elapsed_us as f64 / 1000.0,
            filtered_elapsed_us,
            filtered_elapsed_us as f64 / 1000.0
        );

        assert_eq!(
            hits.first().map(|h| h.rel_path.as_str()),
            Some("Mod50/UI/OrderForm.cs")
        );
        assert_eq!(
            filtered_hits.first().map(|h| h.rel_path.as_str()),
            Some("Mod50/UI/OrderForm.cs")
        );
        if !cfg!(debug_assertions) {
            assert!(
                fuzzy_elapsed_us < 5_000,
                "Expected < 5ms release fuzzy latency, got {}us",
                fuzzy_elapsed_us
            );
            assert!(
                filtered_elapsed_us < 5_000,
                "Expected < 5ms release filtered latency, got {}us",
                filtered_elapsed_us
            );
        }
    }

    #[test]
    fn p3_search_clamps_limit_and_matches_top_k_min_heap() {
        assert_eq!(clamp_search_limit(5000), 200);
        let g = make_sample_graph();
        let all = g.search("Order", 10);
        let top2 = g.search("Order", 2);
        assert_eq!(top2.len(), 2.min(all.len()));
        assert_eq!(
            top2.iter().map(|h| (&h.rel_path, h.symbol.as_ref().map(|s| &s.name))).collect::<Vec<_>>(),
            all.iter().take(2).map(|h| (&h.rel_path, h.symbol.as_ref().map(|s| &s.name))).collect::<Vec<_>>()
        );
    }

    #[test]
    fn p2_search_scratch_reuses_vec_capacity_across_queries() {
        let mut g = CodeGraph::default();
        let total_files = 12_000usize;
        for id in 0..total_files {
            let folder = format!("Mod{:02}/Sub{:02}", id % 100, (id / 100) % 20);
            let rel_path = if id == 5050 {
                "Mod50/UI/OrderForm.cs".to_string()
            } else {
                format!("{folder}/LegacyEntity{id}.cs")
            };
            let syms: Vec<SymbolNode> = (0..5)
                .map(|j| SymbolNode {
                    name: if id == 5050 && j == 0 {
                        "OrderForm".to_string()
                    } else {
                        format!("HandleEntity{id}Step{j}")
                    },
                    kind: SymbolKind::Method,
                    line_start: j * 10 + 1,
                    line_end: j * 10 + 8,
                })
                .collect();
            g.files.push(FileNode {
                id,
                rel_path: rel_path.clone(),
                abs_path: PathBuf::from(rel_path),
                language: "csharp".into(),
                mtime_ms: 1,
                is_god_file: id % 200 == 0,
                symbols: syms,
                ..Default::default()
            });
        }
        g.rebuild_adjacency(Vec::new());

        let mut scratch = SearchScratch::new();

        // Warm up with a large filter-only query and a fuzzy query
        let filter_hits = g.search_with_scratch("ext:cs", 50, &mut scratch);
        assert_eq!(filter_hits.len(), 50);
        let cap_matched = scratch.matched_indices.capacity();
        assert!(cap_matched >= 12_000, "expected >= 12000 capacity, got {cap_matched}");

        let fuzzy_hits1 = g.search_with_scratch("ordfrm", 40, &mut scratch);
        assert_eq!(
            fuzzy_hits1.first().map(|h| h.rel_path.as_str()),
            Some("Mod50/UI/OrderForm.cs")
        );
        let cap_heap = scratch.heap_buf.capacity();
        let cap_scored = scratch.scored_buf.capacity();
        assert!(cap_heap >= 40);
        assert!(cap_scored >= 40);

        // Consecutive queries must preserve capacity without shrinking or reallocating
        let t0 = Instant::now();
        let fuzzy_hits2 = g.search_with_scratch("ordfrm", 20, &mut scratch);
        let _filter_hits2 = g.search_with_scratch("ext:cs dir:mod50", 20, &mut scratch);
        let elapsed_us = t0.elapsed().as_micros();

        println!(
            "release scratch reuse (12k files / 60k symbols): combined={}us ({:.2}ms)",
            elapsed_us,
            elapsed_us as f64 / 1000.0
        );

        assert!(!fuzzy_hits2.is_empty());
        assert_eq!(scratch.matched_indices.capacity(), cap_matched);
        assert_eq!(scratch.heap_buf.capacity(), cap_heap);
        assert_eq!(scratch.scored_buf.capacity(), cap_scored);

        if !cfg!(debug_assertions) {
            assert!(
                elapsed_us < 10_000,
                "Expected < 10ms combined scratch searches, got {elapsed_us}us"
            );
        }
    }

    #[test]
    fn worst_first_breaks_ties_deterministically_by_file_id() {
        let a = ScoredRef {
            file_id: 2,
            symbol_idx: None,
            score: 100,
            rel_path_rank: 5,
        };
        let b = ScoredRef {
            file_id: 9,
            symbol_idx: None,
            score: 100,
            rel_path_rank: 5,
        };
        assert_eq!(a.cmp_better(&b), std::cmp::Ordering::Less);
        assert_eq!(WorstFirst(a).cmp(&WorstFirst(b)), std::cmp::Ordering::Less);

        let mut heap = BinaryHeap::new();
        heap.push(WorstFirst(a));
        heap.push(WorstFirst(b));
        assert_eq!(heap.peek().unwrap().0.file_id, 9);
    }
}
