use std::collections::{HashMap, HashSet};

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
        let mut entries = Vec::with_capacity(files.len());
        for f in files {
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

    pub fn search(&self, files: &[FileNode], query: &str, limit: usize) -> Vec<SearchHit> {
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

            let mut matched: Vec<(&SearchFileMeta, &FileNode)> = self
                .entries
                .iter()
                .filter_map(|meta| {
                    if Self::matches_filters(meta, &pq) {
                        files.get(meta.file_id).map(|f| (meta, f))
                    } else {
                        None
                    }
                })
                .collect();

            let cmp_filter = |a: &(&SearchFileMeta, &FileNode), b: &(&SearchFileMeta, &FileNode)| {
                b.0.used_by_count
                    .cmp(&a.0.used_by_count)
                    .then_with(|| b.0.is_god.cmp(&a.0.is_god))
                    .then_with(|| a.1.rel_path.cmp(&b.1.rel_path))
            };
            if matched.len() > limit {
                matched.select_nth_unstable_by(limit - 1, cmp_filter);
                matched.truncate(limit);
            }
            matched.sort_unstable_by(cmp_filter);

            return matched
                .into_iter()
                .map(|(meta, f)| SearchHit {
                    file_id: f.id,
                    rel_path: f.rel_path.clone(),
                    symbol: None,
                    score: (meta.used_by_count as i32) + if meta.is_god { 50 } else { 0 },
                })
                .collect();
        }

        let pattern = Pattern::parse(&pq.terms, CaseMatching::Smart, Normalization::Smart);
        let mut path_matcher = Matcher::new(Config::DEFAULT.match_paths());
        let mut sym_matcher = Matcher::new(Config::DEFAULT);
        let terms_lower = pq.terms.to_ascii_lowercase();
        let single_term = !terms_lower.contains(' ');

        #[derive(Clone, Eq, PartialEq)]
        struct ScoredRef {
            file_id: FileId,
            symbol_idx: Option<usize>,
            score: i32,
            rel_path_idx: FileId,
        }

        // Max-heap by "worst" item (lowest score, highest rel_path, highest symbol_idx)
        // so heap.peek() is always the worst of the top-K candidates to evict.
        let cmp_better = |a: &ScoredRef, b: &ScoredRef| {
            b.score.cmp(&a.score).then_with(|| {
                let ap = files.get(a.rel_path_idx).map_or("", |f| f.rel_path.as_str());
                let bp = files.get(b.rel_path_idx).map_or("", |f| f.rel_path.as_str());
                ap.cmp(bp).then_with(|| a.symbol_idx.cmp(&b.symbol_idx))
            })
        };

        // Use a bounded vector/heap only pushing when better than threshold once full,
        // or maintaining bounded BinaryHeap via wrapper.
        struct WorstFirst<'a> {
            item: ScoredRef,
            files: &'a [FileNode],
        }
        impl Eq for WorstFirst<'_> {}
        impl PartialEq for WorstFirst<'_> {
            fn eq(&self, other: &Self) -> bool {
                self.item == other.item
            }
        }
        impl Ord for WorstFirst<'_> {
            fn cmp(&self, other: &Self) -> std::cmp::Ordering {
                // Reverse of cmp_better: worst item is Ordering::Greater so BinaryHeap puts worst at peek()
                other.item.score.cmp(&self.item.score).then_with(|| {
                    let ap = self
                        .files
                        .get(self.item.rel_path_idx)
                        .map_or("", |f| f.rel_path.as_str());
                    let bp = other
                        .files
                        .get(other.item.rel_path_idx)
                        .map_or("", |f| f.rel_path.as_str());
                    ap.cmp(bp).then_with(|| self.item.symbol_idx.cmp(&other.item.symbol_idx))
                })
            }
        }
        impl PartialOrd for WorstFirst<'_> {
            fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }

        let mut heap: std::collections::BinaryHeap<WorstFirst<'_>> =
            std::collections::BinaryHeap::with_capacity(limit + 1);

        let mut push_candidate = |cand: ScoredRef| {
            if heap.len() < limit {
                heap.push(WorstFirst { item: cand, files });
            } else if let Some(worst) = heap.peek() {
                if cmp_better(&cand, &worst.item) == std::cmp::Ordering::Less {
                    heap.pop();
                    heap.push(WorstFirst { item: cand, files });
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
            let base_score = pattern.score(meta.base_utf32.slice(..), &mut path_matcher);
            let rel_score = pattern.score(meta.rel_utf32.slice(..), &mut path_matcher);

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
                push_candidate(ScoredRef {
                    file_id: f.id,
                    symbol_idx: None,
                    score: total,
                    rel_path_idx: f.id,
                });
            }

            for (idx, sym_u32) in meta.symbols_utf32.iter().enumerate() {
                if let Some(raw_score) = pattern.score(sym_u32.slice(..), &mut sym_matcher) {
                    let mut total = raw_score as i32 + graph_bonus + 40;
                    if single_term {
                        let sym_name = &f.symbols[idx].name;
                        if sym_name.eq_ignore_ascii_case(&terms_lower) {
                            total += 320;
                        }
                    }
                    push_candidate(ScoredRef {
                        file_id: f.id,
                        symbol_idx: Some(idx),
                        score: total,
                        rel_path_idx: f.id,
                    });
                }
            }
        }

        let mut hits: Vec<ScoredRef> = heap.into_iter().map(|w| w.item).collect();
        hits.sort_unstable_by(cmp_better);

        hits.into_iter()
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
}
