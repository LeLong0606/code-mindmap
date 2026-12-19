pub mod lang;
pub mod roslyn;
pub mod watcher;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, UNIX_EPOCH};

use crossbeam_channel::Sender;
use ignore::WalkBuilder;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tree_sitter::Parser;

use crate::graph::{CodeGraph, EdgeKind, FileId, FileNode, RefEdge, SymbolNode};
use lang::{detect_language, parse_file_ast_with_parser, SupportedLang};

#[derive(Debug, Clone)]
pub struct IndexProgress {
    pub scanned: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedFileEntry {
    rel_path: String,
    language: String,
    mtime_ms: u64,
    symbols: Vec<SymbolNode>,
    raw_imports: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct WorkspaceCache {
    version: u32,
    entries: HashMap<String, CachedFileEntry>,
}

const CACHE_VERSION: u32 = 4;
const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "bin",
    "obj",
    "vendor",
    ".next",
    ".nuxt",
    "__pycache__",
    "packages",
    "backups",
    "lib",
    "tmp_review",
    ".nuget",
    "service references",
    "web references",
    "crystalreports",
    "datasetreports",
];

pub(crate) fn is_skipped_dir(name: &str) -> bool {
    SKIP_DIRS.iter().any(|d| d.eq_ignore_ascii_case(name))
}

pub(crate) fn is_generated_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".designer.cs")
        || lower.ends_with(".g.cs")
        || lower.ends_with(".g.i.cs")
        || lower.ends_with(".generated.cs")
        || lower.ends_with(".assemblyinfo.cs")
}

fn cache_path_for(root: &Path) -> PathBuf {
    let mut hash: u64 = 14695981039346656037;
    for b in root.to_string_lossy().as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    std::env::temp_dir()
        .join("code-mindmap-cache")
        .join(format!("{hash:016x}.json"))
}

fn file_mtime_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn load_cache(path: &Path) -> WorkspaceCache {
    let Ok(bytes) = fs::read(path) else {
        return WorkspaceCache::default();
    };
    let Ok(cache) = serde_json::from_slice::<WorkspaceCache>(&bytes) else {
        return WorkspaceCache::default();
    };
    if cache.version != CACHE_VERSION {
        return WorkspaceCache::default();
    }
    cache
}

fn save_cache(path: &Path, cache: &WorkspaceCache) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(cache) {
        let _ = fs::write(path, bytes);
    }
}

pub fn index_workspace(
    root: &Path,
    progress: Option<&Sender<IndexProgress>>,
) -> Result<CodeGraph, String> {
    let t0 = Instant::now();
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if !canon_root.is_dir() {
        return Err(format!("Not a directory: {}", root.display()));
    }

    let cpath = cache_path_for(&canon_root);
    let prev_cache = load_cache(&cpath);

    let mut discovered: Vec<(String, PathBuf, SupportedLang, u64)> = Vec::new();
    let walker = WalkBuilder::new(&canon_root)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .add_custom_ignore_filename(".mindmapignore")
        .filter_entry(|e| {
            if e.file_type().is_some_and(|ft| ft.is_dir()) {
                if let Some(name) = e.file_name().to_str() {
                    return !is_skipped_dir(name);
                }
            }
            true
        })
        .build();

    for dent in walker.flatten() {
        if !dent.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let abs = dent.path().to_path_buf();
        if is_generated_file(&abs) {
            continue;
        }
        let Some(lang) = detect_language(&abs) else {
            continue;
        };
        let Ok(meta) = dent.metadata() else {
            continue;
        };
        if meta.len() > 2 * 1024 * 1024 {
            continue;
        }
        let Ok(rel) = abs.strip_prefix(&canon_root) else {
            continue;
        };
        let rel_str = CodeGraph::normalize_rel(&rel.to_string_lossy());
        discovered.push((rel_str, abs, lang, file_mtime_ms(&meta)));
    }

    let total = discovered.len();
    if let Some(tx) = progress {
        let _ = tx.try_send(IndexProgress { scanned: 0, total });
    }

    let mut all_cached = !prev_cache.entries.is_empty() && discovered.len() == prev_cache.entries.len();
    let scanned_counter = AtomicUsize::new(0);

    let parsed: Vec<(String, PathBuf, CachedFileEntry)> = discovered
        .into_par_iter()
        .map_init(Parser::new, |parser, (rel_path, abs_path, lang, mtime_ms)| {
            let done = scanned_counter.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(tx) = progress {
                if done == total || done.is_multiple_of(50) {
                    let _ = tx.try_send(IndexProgress {
                        scanned: done,
                        total,
                    });
                }
            }
            if let Some(hit) = prev_cache.entries.get(&rel_path) {
                if hit.mtime_ms == mtime_ms && hit.language == lang.as_str() {
                    return (rel_path, abs_path, hit.clone());
                }
            }
            let bytes = fs::read(&abs_path).unwrap_or_default();
            let src = String::from_utf8_lossy(&bytes);
            let ast = parse_file_ast_with_parser(parser, lang, &src);
            let entry = CachedFileEntry {
                rel_path: rel_path.clone(),
                language: lang.as_str().to_string(),
                mtime_ms,
                symbols: ast.symbols,
                raw_imports: ast.raw_imports,
            };
            (rel_path, abs_path, entry)
        })
        .collect();

    if all_cached {
        for (rel, _, entry) in &parsed {
            if prev_cache
                .entries
                .get(rel)
                .is_none_or(|p| p.mtime_ms != entry.mtime_ms)
            {
                all_cached = false;
                break;
            }
        }
    }

    let mut next_cache = WorkspaceCache {
        version: CACHE_VERSION,
        entries: HashMap::with_capacity(parsed.len()),
    };
    let mut files = Vec::with_capacity(parsed.len());
    let mut path_to_id = HashMap::with_capacity(parsed.len());
    let mut raw_imports_by_id: Vec<(FileId, String, Vec<String>)> = Vec::with_capacity(parsed.len());

    let mut sorted = parsed;
    sorted.sort_by(|a, b| a.0.cmp(&b.0));

    for (id, (rel_path, abs_path, entry)) in sorted.into_iter().enumerate() {
        path_to_id.insert(rel_path.clone(), id);
        raw_imports_by_id.push((id, rel_path.clone(), entry.raw_imports.clone()));
        files.push(FileNode {
            id,
            rel_path: rel_path.clone(),
            abs_path,
            language: entry.language.clone(),
            mtime_ms: entry.mtime_ms,
            symbols: entry.symbols.clone(),
        });
        next_cache.entries.insert(rel_path, entry);
    }

    save_cache(&cpath, &next_cache);

    // Build suffix lookup for module/class/header imports (e.g., Java/C#/PHP/Go/Rust)
    let mut stem_index: HashMap<String, Vec<FileId>> = HashMap::new();
    for f in &files {
        let stem = Path::new(&f.rel_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !stem.is_empty() {
            stem_index.entry(stem).or_default().push(f.id);
        }
    }

    let alias_cfg = load_alias_config(&canon_root);
    let mut edges = Vec::new();
    let mut seen_edges: HashSet<(FileId, FileId)> = HashSet::new();

    for (from_id, from_rel, raws) in raw_imports_by_id {
        for raw in raws {
            if let Some(to_id) = resolve_import(
                from_id,
                &from_rel,
                &raw,
                &path_to_id,
                &stem_index,
                &files,
                &alias_cfg,
            ) {
                if to_id != from_id && seen_edges.insert((from_id, to_id)) {
                    edges.push(RefEdge {
                        from_file: from_id,
                        to_file: to_id,
                        kind: EdgeKind::Import,
                        symbol_hint: Some(raw),
                    });
                }
            }
        }
    }

    if let Some(tx) = progress {
        let _ = tx.try_send(IndexProgress {
            scanned: total,
            total,
        });
    }

    let mut graph = CodeGraph {
        root: canon_root,
        files,
        path_to_id,
        lower_path_to_id: HashMap::new(),
        imports: HashMap::new(),
        used_by: HashMap::new(),
        index_duration_ms: t0.elapsed().as_millis(),
        from_cache: all_cached,
    };
    graph.rebuild_adjacency(edges);
    Ok(graph)
}

#[derive(Debug, Default)]
struct AliasConfig {
    base_url: Option<String>,
    /// (prefix_before_star, suffix_after_star, target_prefixes)
    paths: Vec<(String, String, Vec<String>)>,
}

fn strip_json_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn strip_json_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
        } else if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
            out.push(c);
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn load_alias_config(root: &Path) -> AliasConfig {
    for name in ["tsconfig.json", "jsconfig.json"] {
        let path = root.join(name);
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let no_comments = strip_json_comments(&String::from_utf8_lossy(&bytes));
        let cleaned = strip_json_trailing_commas(&no_comments);
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&cleaned) else {
            continue;
        };
        let Some(opts) = val.get("compilerOptions") else {
            continue;
        };
        let base_url = opts
            .get("baseUrl")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().trim_start_matches("./").trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty() && s != ".");

        let mut paths = Vec::new();
        if let Some(obj) = opts.get("paths").and_then(|v| v.as_object()) {
            for (pat, targets_val) in obj {
                let Some(arr) = targets_val.as_array() else {
                    continue;
                };
                let targets: Vec<String> = arr
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(|s| s.trim().replace('\\', "/"))
                    .collect();
                if targets.is_empty() {
                    continue;
                }
                if let Some((pre, suf)) = pat.split_once('*') {
                    paths.push((pre.to_string(), suf.to_string(), targets));
                } else {
                    paths.push((pat.clone(), String::new(), targets));
                }
            }
        }
        return AliasConfig { base_url, paths };
    }
    AliasConfig::default()
}

fn shared_prefix_len(a: &str, b: &str) -> usize {
    let a_parts: Vec<&str> = a.split('/').filter(|s| !s.is_empty()).collect();
    let b_parts: Vec<&str> = b.split('/').filter(|s| !s.is_empty()).collect();
    a_parts
        .iter()
        .zip(b_parts.iter())
        .take_while(|(x, y)| x.eq_ignore_ascii_case(y))
        .count()
}

fn pick_best_candidate(
    from_id: FileId,
    from_rel: &str,
    suffix: &str,
    candidates: &[FileId],
    files: &[FileNode],
) -> Option<FileId> {
    let mut best: Option<(usize, FileId)> = None;
    let suffix_slash = format!("/{suffix}");
    let suffix_dot = format!("/{suffix}.");
    for &cid in candidates {
        if cid == from_id {
            continue;
        }
        let rel_lower = files[cid].rel_path.to_ascii_lowercase();
        let mut score = shared_prefix_len(from_rel, &files[cid].rel_path) * 10;
        if rel_lower.contains(&suffix_dot) || rel_lower.starts_with(&format!("{suffix}.")) {
            score += 1000;
        } else if rel_lower.contains(&suffix_slash) || rel_lower.contains(suffix) {
            score += 500;
        }
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, cid));
        }
    }
    best.map(|(_, cid)| cid)
}

fn resolve_import(
    from_id: FileId,
    from_rel: &str,
    raw: &str,
    path_to_id: &HashMap<String, FileId>,
    stem_index: &HashMap<String, Vec<FileId>>,
    files: &[FileNode],
    alias_cfg: &AliasConfig,
) -> Option<FileId> {
    let cleaned = raw.trim().replace('\\', "/");
    if cleaned.is_empty() {
        return None;
    }

    // 0. tsconfig/jsconfig path alias resolution (e.g. `@/components/Foo`)
    for (pre, suf, targets) in &alias_cfg.paths {
        let matched_mid = if suf.is_empty() && !pre.is_empty() && cleaned == *pre {
            Some("")
        } else if cleaned.starts_with(pre) && cleaned.ends_with(suf) && cleaned.len() >= pre.len() + suf.len() {
            Some(&cleaned[pre.len()..cleaned.len() - suf.len()])
        } else {
            None
        };
        if let Some(mid) = matched_mid {
            for target in targets {
                let replaced = if let Some((t_pre, t_suf)) = target.split_once('*') {
                    format!("{t_pre}{mid}{t_suf}")
                } else {
                    target.clone()
                };
                let candidate = if let Some(ref base) = alias_cfg.base_url {
                    normalize_joined_path(Path::new(base), &replaced)
                } else {
                    replaced.trim_start_matches("./").trim_start_matches('/').to_string()
                };
                if let Some(id) = match_with_extensions(&candidate, path_to_id) {
                    return Some(id);
                }
            }
        }
    }
    if let Some(ref base) = alias_cfg.base_url {
        let candidate = normalize_joined_path(Path::new(base), &cleaned);
        if let Some(id) = match_with_extensions(&candidate, path_to_id) {
            return Some(id);
        }
    }

    let base_dir = Path::new(from_rel).parent().unwrap_or(Path::new(""));

    // 1. Relative path resolution (TS/JS/C/C++/PHP)
    if cleaned.starts_with("./") || cleaned.starts_with("../") || cleaned.contains('/') {
        let joined = normalize_joined_path(base_dir, &cleaned);
        if let Some(id) = match_with_extensions(&joined, path_to_id) {
            return Some(id);
        }
        // Also try matching from workspace root (e.g. `src/foo/bar` or `#include "foo/bar.h"`)
        let root_try = cleaned.trim_start_matches("./").trim_start_matches('/');
        if let Some(id) = match_with_extensions(root_try, path_to_id) {
            return Some(id);
        }
    }

    // 1b. Direct sibling module/file check (e.g., Rust `mod foo;` -> `base_dir/foo.rs` or `base_dir/foo/mod.rs`)
    if !cleaned.contains('/') && !cleaned.contains("::") && !cleaned.contains('.') {
        let sibling = normalize_joined_path(base_dir, &cleaned);
        if let Some(id) = match_with_extensions(&sibling, path_to_id) {
            if id != from_id {
                return Some(id);
            }
        }
    }

    // 2. Dotted / :: / \ namespace or module resolution (Rust, Python, Java, C#, PHP)
    let norm_sep = cleaned
        .replace("::", "/")
        .replace('.', "/");
    let parts: Vec<&str> = norm_sep
        .split('/')
        .filter(|s| !s.is_empty() && *s != "*" && *s != "crate" && *s != "self" && *s != "super")
        .collect();

    for i in (0..parts.len()).rev() {
        let sub_path = parts[..=i].join("/");
        let rel_sub = normalize_joined_path(base_dir, &sub_path);
        if let Some(id) = match_with_extensions(&rel_sub, path_to_id) {
            if id != from_id {
                return Some(id);
            }
        }
        if let Some(id) = match_with_extensions(&sub_path, path_to_id) {
            if id != from_id {
                return Some(id);
            }
        }

        let key = parts[i].to_ascii_lowercase();
        let suffix = sub_path.to_ascii_lowercase();
        if let Some(candidates) = stem_index.get(&key) {
            if let Some(best) = pick_best_candidate(from_id, from_rel, &suffix, candidates, files) {
                return Some(best);
            }
        }

        // Check folder-module layout (e.g. `.../state/mod.rs` when `use crate::state::Foo`)
        if let Some(mod_candidates) = stem_index.get("mod") {
            let mod_suffix = format!("{suffix}/mod.rs");
            let matching_mods: Vec<FileId> = mod_candidates
                .iter()
                .copied()
                .filter(|&cid| {
                    cid != from_id
                        && files[cid]
                            .rel_path
                            .to_ascii_lowercase()
                            .ends_with(&mod_suffix)
                })
                .collect();
            if let Some(best) =
                pick_best_candidate(from_id, from_rel, &mod_suffix, &matching_mods, files)
            {
                return Some(best);
            }
        }
    }

    None
}

fn match_with_extensions(candidate: &str, path_to_id: &HashMap<String, FileId>) -> Option<FileId> {
    if let Some(&id) = path_to_id.get(candidate) {
        return Some(id);
    }

    // TS ESM style imports: `./foo.js` -> `foo.ts` / `foo.tsx` / `foo.mts` / `foo.cts`
    let lower = candidate.to_ascii_lowercase();
    for js_ext in [".js", ".jsx", ".mjs", ".cjs"] {
        if lower.ends_with(js_ext) {
            let stem = &candidate[..candidate.len() - js_ext.len()];
            const TS_FALLBACK_EXTS: &[&str] = &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];
            for ext in TS_FALLBACK_EXTS {
                let with_ext = format!("{stem}.{ext}");
                if let Some(&id) = path_to_id.get(&with_ext) {
                    return Some(id);
                }
                let with_index = format!("{stem}/index.{ext}");
                if let Some(&id) = path_to_id.get(&with_index) {
                    return Some(id);
                }
            }
            break;
        }
    }

    const EXTS: &[&str] = &[
        "ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs", "rs", "py", "java", "cs", "php",
        "go", "c", "h", "cpp", "hpp",
    ];
    for ext in EXTS {
        let with_ext = format!("{candidate}.{ext}");
        if let Some(&id) = path_to_id.get(&with_ext) {
            return Some(id);
        }
        let with_index = format!("{candidate}/index.{ext}");
        if let Some(&id) = path_to_id.get(&with_index) {
            return Some(id);
        }
        let with_mod = format!("{candidate}/mod.{ext}");
        if let Some(&id) = path_to_id.get(&with_mod) {
            return Some(id);
        }
    }
    None
}

fn normalize_joined_path(base_dir: &Path, rel: &str) -> String {
    let mut stack: Vec<String> = base_dir
        .to_string_lossy()
        .replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .map(String::from)
        .collect();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other.to_string()),
        }
    }
    stack.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_multilang_symbols_imports_and_cache() {
        let tmp = std::env::temp_dir().join(format!(
            "code_mindmap_idx_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(tmp.join("src")).unwrap();
        fs::write(
            tmp.join("src/utils.ts"),
            "export function formatUser(id: string) { return id; }\nexport class Helper {}\n",
        )
        .unwrap();
        fs::write(
            tmp.join("src/app.ts"),
            "import { formatUser } from './utils';\nexport function runApp() { return formatUser('1'); }\n",
        )
        .unwrap();
        fs::write(
            tmp.join("src/Service.java"),
            "package com.example;\npublic class Service { public void execute() {} }\n",
        )
        .unwrap();
        fs::write(
            tmp.join("src/worker.py"),
            "from src.utils import formatUser\ndef process_job():\n    pass\n",
        )
        .unwrap();

        let g1 = index_workspace(&tmp, None).expect("first index");
        assert!(!g1.from_cache);
        assert_eq!(g1.files.len(), 4);

        let app_id = g1.file_by_rel_path("src/app.ts").expect("app.ts");
        let utils_id = g1.file_by_rel_path("src/utils.ts").expect("utils.ts");
        let java_id = g1.file_by_rel_path("src/Service.java").expect("Service.java");

        assert!(g1.imports.get(&app_id).is_some_and(|e| e.iter().any(|x| x.to_file == utils_id)));
        assert!(g1.used_by.get(&utils_id).is_some_and(|e| e.iter().any(|x| x.from_file == app_id)));
        assert!(g1.files[java_id].symbols.iter().any(|s| s.name == "Service"));
        assert!(g1.files[utils_id].symbols.iter().any(|s| s.name == "formatUser"));

        let g2 = index_workspace(&tmp, None).expect("cached index");
        assert!(g2.from_cache, "second index should hit disk cache");
        assert_eq!(g2.files.len(), 4);

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_file(cache_path_for(&tmp));
    }

    #[test]
    fn skips_dotnet_bloat_and_generated_files_and_handles_non_utf8() {
        let tmp = std::env::temp_dir().join(format!(
            "code_mindmap_cs_filter_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(tmp.join("packages/SomePkg")).unwrap();
        fs::create_dir_all(tmp.join("Lib")).unwrap();
        fs::create_dir_all(tmp.join("UI")).unwrap();

        fs::write(tmp.join("packages/SomePkg/Dummy.cs"), "class Dummy {}").unwrap();
        fs::write(tmp.join("Lib/Helper.cs"), "class LibHelper {}").unwrap();
        fs::write(tmp.join("UI/MainForm.Designer.cs"), "partial class MainForm {}").unwrap();
        fs::write(tmp.join("UI/MainForm.g.cs"), "partial class MainFormGen {}").unwrap();

        // Write invalid UTF-8 comment + valid C# class (simulating legacy Windows-1258/1252)
        let mut raw_bytes = b"// \xff\xfe legacy comment\npublic class MainForm { public void LoadData() {} }\n".to_vec();
        fs::write(tmp.join("UI/MainForm.cs"), &raw_bytes).unwrap();
        raw_bytes.clear();

        let g = index_workspace(&tmp, None).expect("index filtered csharp");
        assert_eq!(g.files.len(), 1);
        assert_eq!(g.files[0].rel_path, "UI/MainForm.cs");
        assert!(
            g.files[0].symbols.iter().any(|s| s.name == "MainForm"),
            "Expected MainForm symbol, got: {:?}",
            g.files[0].symbols
        );

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_file(cache_path_for(&tmp));
    }

    #[test]
    fn resolves_tsconfig_path_aliases() {
        let tmp = std::env::temp_dir().join(format!(
            "code_mindmap_alias_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(tmp.join("src/utils")).unwrap();
        fs::write(
            tmp.join("tsconfig.json"),
            "// comment\n{\n  \"compilerOptions\": {\n    \"baseUrl\": \".\",\n    \"paths\": { \"@/*\": [\"src/*\"] }\n  }\n}\n",
        )
        .unwrap();
        fs::write(
            tmp.join("src/utils/math.ts"),
            "export function add(a: number, b: number) { return a + b; }\n",
        )
        .unwrap();
        fs::write(
            tmp.join("src/main.ts"),
            "import { add } from '@/utils/math';\nexport const x = add(1, 2);\n",
        )
        .unwrap();

        let g = index_workspace(&tmp, None).expect("index with tsconfig");
        let main_id = g.file_by_rel_path("src/main.ts").unwrap();
        let math_id = g.file_by_rel_path("src/utils/math.ts").unwrap();
        assert!(g
            .imports
            .get(&main_id)
            .is_some_and(|edges| edges.iter().any(|e| e.to_file == math_id)));

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_file(cache_path_for(&tmp));
    }

    #[test]
    fn resolves_ts_esm_js_extension_and_mjs() {
        let tmp = std::env::temp_dir().join(format!(
            "code_mindmap_esm_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(tmp.join("src")).unwrap();
        fs::write(tmp.join("src/types.ts"), "export interface Foo { id: string }\n").unwrap();
        fs::write(tmp.join("src/View.tsx"), "export function View() { return null; }\n").unwrap();
        fs::write(tmp.join("src/cli.mjs"), "export function runCli() {}\n").unwrap();
        fs::write(
            tmp.join("src/main.ts"),
            "import type { Foo } from './types.js';\nimport { View } from './View.js';\nimport { runCli } from './cli.mjs';\nexport const v = View;\n",
        )
        .unwrap();

        let g = index_workspace(&tmp, None).expect("index esm workspace");
        let main_id = g.file_by_rel_path("src/main.ts").unwrap();
        let types_id = g.file_by_rel_path("src/types.ts").unwrap();
        let view_id = g.file_by_rel_path("src/View.tsx").unwrap();
        let cli_id = g.file_by_rel_path("src/cli.mjs").unwrap();

        let imps = g.imports.get(&main_id).expect("main.ts imports");
        assert!(imps.iter().any(|e| e.to_file == types_id), "missing .js -> .ts");
        assert!(imps.iter().any(|e| e.to_file == view_id), "missing .js -> .tsx");
        assert!(imps.iter().any(|e| e.to_file == cli_id), "missing .mjs");

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_file(cache_path_for(&tmp));
    }

    #[test]
    fn resolves_rust_grouped_and_symbol_uses_and_crate_local_mods() {
        let tmp = std::env::temp_dir().join(format!(
            "code_mindmap_rust_use_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(tmp.join("crates/a/src/state")).unwrap();
        fs::create_dir_all(tmp.join("crates/b/src")).unwrap();

        fs::write(tmp.join("crates/a/src/util.rs"), "pub fn help_a() {}\n").unwrap();
        fs::write(tmp.join("crates/b/src/util.rs"), "pub fn help_b() {}\n").unwrap();
        fs::write(
            tmp.join("crates/a/src/state/commands.rs"),
            "pub struct CommandStore;\npub struct CommandEntry;\n",
        )
        .unwrap();
        fs::write(
            tmp.join("crates/a/src/state/file_state.rs"),
            "pub struct FileState;\n",
        )
        .unwrap();
        fs::write(
            tmp.join("crates/a/src/main.rs"),
            "mod util;\nuse crate::state::commands::{CommandStore, CommandEntry};\nuse crate::state::file_state::FileState;\nfn main() {}\n",
        )
        .unwrap();

        let g = index_workspace(&tmp, None).expect("index rust workspace");
        let main_a = g.file_by_rel_path("crates/a/src/main.rs").unwrap();
        let util_a = g.file_by_rel_path("crates/a/src/util.rs").unwrap();
        let util_b = g.file_by_rel_path("crates/b/src/util.rs").unwrap();
        let cmd_rs = g.file_by_rel_path("crates/a/src/state/commands.rs").unwrap();
        let fs_rs = g.file_by_rel_path("crates/a/src/state/file_state.rs").unwrap();

        let imps = g.imports.get(&main_a).expect("main.rs imports");
        assert!(imps.iter().any(|e| e.to_file == util_a), "missing local mod util");
        assert!(!imps.iter().any(|e| e.to_file == util_b), "resolved wrong crate util.rs");
        assert!(imps.iter().any(|e| e.to_file == cmd_rs), "missing grouped use");
        assert!(imps.iter().any(|e| e.to_file == fs_rs), "missing symbol use");

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_file(cache_path_for(&tmp));
    }
}
