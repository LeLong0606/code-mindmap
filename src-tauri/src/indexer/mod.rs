pub mod dotnet_meta;
pub mod lang;
pub mod roslyn;
pub mod watcher;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, UNIX_EPOCH};

use crossbeam_channel::Sender;
use encoding_rs::{UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252};
use ignore::WalkBuilder;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tree_sitter::Parser;

use crate::graph::{CodeGraph, EdgeKind, FileId, FileNode, RefEdge, SymbolNode};
use crate::storage::sqlite::{CachedFileRecord, SqliteIndexStore};
use lang::{
    detect_language, parse_csharp_designer_refs_with_parser, parse_file_ast_with_parser,
    resolve_csharp_namespace_heuristic, SupportedLang,
};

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
    #[serde(default)]
    designer_mtime_ms: u64,
    #[serde(default)]
    is_god_file: bool,
    #[serde(default)]
    syntax_error_count: usize,
    #[serde(default)]
    has_designer_merged: bool,
    symbols: Vec<SymbolNode>,
    raw_imports: Vec<String>,
    #[serde(default)]
    namespaces: Vec<String>,
    #[serde(default)]
    type_refs: Vec<String>,
}

const CACHE_VERSION: u32 = 8;

pub(crate) fn decode_source_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let (cow, _, _) = UTF_8.decode(&bytes[3..]);
        return cow.into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (cow, _, _) = UTF_16LE.decode(&bytes[2..]);
        return cow.into_owned();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (cow, _, _) = UTF_16BE.decode(&bytes[2..]);
        return cow.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (cow, _, _) = WINDOWS_1252.decode(bytes);
            cow.into_owned()
        }
    }
}

pub(crate) fn is_designer_cs(path: &Path) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".designer.cs"))
}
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
    let _ = CACHE_VERSION;
    SqliteIndexStore::db_path_for_root(root)
}

fn file_mtime_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn load_sqlite_entries(db_path: &Path) -> HashMap<String, CachedFileEntry> {
    let Ok(store) = SqliteIndexStore::open(db_path) else {
        return HashMap::new();
    };
    let expected_version = CACHE_VERSION.to_string();
    if store.index_cache_version().ok().flatten().as_deref() != Some(expected_version.as_str()) {
        return HashMap::new();
    }
    let Ok(rows) = store.load_all_files() else {
        return HashMap::new();
    };
    rows.into_iter()
        .map(|(k, r)| {
            (
                k,
                CachedFileEntry {
                    rel_path: r.rel_path,
                    language: r.language,
                    mtime_ms: r.mtime_ms,
                    designer_mtime_ms: r.designer_mtime_ms,
                    is_god_file: r.is_god_file,
                    syntax_error_count: r.syntax_error_count,
                    has_designer_merged: r.has_designer_merged,
                    symbols: r.symbols,
                    raw_imports: r.raw_imports,
                    namespaces: r.namespaces,
                    type_refs: r.type_refs,
                },
            )
        })
        .collect()
}

pub fn index_workspace(
    root: &Path,
    progress: Option<&Sender<IndexProgress>>,
) -> Result<CodeGraph, String> {
    index_workspace_with_invalidated_paths(root, progress, &HashSet::new())
}

pub fn index_workspace_with_invalidated_paths(
    root: &Path,
    progress: Option<&Sender<IndexProgress>>,
    invalidated_paths: &HashSet<String>,
) -> Result<CodeGraph, String> {
    let t0 = Instant::now();
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if !canon_root.is_dir() {
        return Err(format!("Not a directory: {}", root.display()));
    }

    let invalidated_paths: HashSet<String> = invalidated_paths
        .iter()
        .map(|path| CodeGraph::normalize_rel(path))
        .collect();
    let cpath = cache_path_for(&canon_root);
    let prev_entries = load_sqlite_entries(&cpath);

    let discovered_sync = std::sync::Mutex::new(Vec::<(String, PathBuf, SupportedLang, u64, bool)>::new());
    let designer_sync = std::sync::Mutex::new(Vec::<(String, PathBuf)>::new());
    WalkBuilder::new(&canon_root)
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
        .build_parallel()
        .run(|| {
            let root_ref = &canon_root;
            let discovered_out = &discovered_sync;
            let designer_out = &designer_sync;
            let mut local_discovered = Vec::new();
            let mut local_designer = Vec::new();
            struct FlushGuard<'a> {
                discovered: Vec<(String, PathBuf, SupportedLang, u64, bool)>,
                designer: Vec<(String, PathBuf)>,
                discovered_out: &'a std::sync::Mutex<Vec<(String, PathBuf, SupportedLang, u64, bool)>>,
                designer_out: &'a std::sync::Mutex<Vec<(String, PathBuf)>>,
            }
            impl Drop for FlushGuard<'_> {
                fn drop(&mut self) {
                    if !self.discovered.is_empty() {
                        if let Ok(mut g) = self.discovered_out.lock() {
                            g.append(&mut self.discovered);
                        }
                    }
                    if !self.designer.is_empty() {
                        if let Ok(mut g) = self.designer_out.lock() {
                            g.append(&mut self.designer);
                        }
                    }
                }
            }
            let mut guard = FlushGuard {
                discovered: std::mem::take(&mut local_discovered),
                designer: std::mem::take(&mut local_designer),
                discovered_out,
                designer_out,
            };
            Box::new(move |entry| {
                let Ok(dent) = entry else {
                    return ignore::WalkState::Continue;
                };
                if !dent.file_type().is_some_and(|ft| ft.is_file()) {
                    return ignore::WalkState::Continue;
                }
                let abs = dent.path().to_path_buf();
                if is_designer_cs(&abs) {
                    if let Ok(rel) = abs.strip_prefix(root_ref) {
                        guard.designer.push((CodeGraph::normalize_rel(&rel.to_string_lossy()), abs));
                    }
                    return ignore::WalkState::Continue;
                }
                if is_generated_file(&abs) {
                    return ignore::WalkState::Continue;
                }
                let Some(lang) = detect_language(&abs) else {
                    return ignore::WalkState::Continue;
                };
                let Ok(meta) = dent.metadata() else {
                    return ignore::WalkState::Continue;
                };
                let is_god_file = meta.len() > 2 * 1024 * 1024;
                let Ok(rel) = abs.strip_prefix(root_ref) else {
                    return ignore::WalkState::Continue;
                };
                let rel_str = CodeGraph::normalize_rel(&rel.to_string_lossy());
                guard.discovered.push((rel_str, abs, lang, file_mtime_ms(&meta), is_god_file));
                ignore::WalkState::Continue
            })
        });

    let mut discovered = discovered_sync.into_inner().unwrap_or_default();
    discovered.sort_by(|a, b| a.0.cmp(&b.0));
    let mut designer_files = designer_sync.into_inner().unwrap_or_default();
    designer_files.sort_by(|a, b| a.0.cmp(&b.0));

    // Coalesce *.Designer.cs control/type references in parallel and track mtime for cache hits
    let designer_parsed: Vec<(String, u64, Vec<String>)> = designer_files
        .par_iter()
        .map_init(Parser::new, |parser, (drel, dabs)| {
            let lower = drel.to_ascii_lowercase();
            let prefix = lower.strip_suffix(".designer.cs")?;
            let parent_key = format!("{prefix}.cs");
            let d_mtime = fs::metadata(dabs).map(|m| file_mtime_ms(&m)).unwrap_or(0).max(1);
            let refs = if let Ok((bytes, _)) =
                crate::app_paths::read_file_prefix_capped(dabs, 2 * 1024 * 1024)
            {
                let src = decode_source_bytes(&bytes);
                parse_csharp_designer_refs_with_parser(parser, &src)
            } else {
                Vec::new()
            };
            Some((parent_key, d_mtime, refs))
        })
        .flatten()
        .collect();

    let mut designer_refs_by_parent: HashMap<String, (u64, Vec<String>)> = HashMap::new();
    for (parent_key, d_mtime, refs) in designer_parsed {
        let entry = designer_refs_by_parent
            .entry(parent_key)
            .or_insert_with(|| (0, Vec::new()));
        entry.0 = entry.0.wrapping_add(d_mtime);
        if !refs.is_empty() {
            let mut seen: HashSet<String> = entry.1.iter().cloned().collect();
            for r in refs {
                if seen.insert(r.clone()) {
                    entry.1.push(r);
                }
            }
        }
    }

    let total = discovered.len();
    if let Some(tx) = progress {
        let _ = tx.try_send(IndexProgress { scanned: 0, total });
    }

    let mut all_cached = !prev_entries.is_empty() && discovered.len() == prev_entries.len();
    let scanned_counter = AtomicUsize::new(0);

    let parsed: Vec<(String, PathBuf, CachedFileEntry)> = discovered
        .into_par_iter()
        .map_init(Parser::new, |parser, (rel_path, abs_path, lang, mtime_ms, is_god_file)| {
            let done = scanned_counter.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(tx) = progress {
                if done == total || done.is_multiple_of(50) {
                    let _ = tx.try_send(IndexProgress {
                        scanned: done,
                        total,
                    });
                }
            }
            let designer_key = rel_path.to_ascii_lowercase();
            let extra_designer = designer_refs_by_parent.get(&designer_key);
            let cur_designer_mtime_ms = extra_designer.map_or(0, |(dm, _)| *dm);
            let has_designer_merged = extra_designer.is_some_and(|(_, refs)| !refs.is_empty());
            if let Some(hit) = prev_entries.get(&rel_path) {
                if hit.mtime_ms == mtime_ms
                    && hit.designer_mtime_ms == cur_designer_mtime_ms
                    && hit.language == lang.as_str()
                    && hit.is_god_file == is_god_file
                    && hit.has_designer_merged == has_designer_merged
                    && !invalidated_paths.contains(&rel_path)
                {
                    return (rel_path, abs_path, hit.clone());
                }
            }
            let bytes = crate::app_paths::read_file_prefix_capped(&abs_path, 2 * 1024 * 1024)
                .map(|(b, _)| b)
                .unwrap_or_default();
            let src = decode_source_bytes(&bytes);
            let mut ast = parse_file_ast_with_parser(parser, lang, &src);
            if lang == SupportedLang::CSharp {
                for sql_ref in dotnet_meta::extract_sql_proc_literals(&src, &rel_path) {
                    ast.raw_imports.push(sql_ref.target_name);
                }
            }
            if let Some((_, drefs)) = extra_designer {
                if !drefs.is_empty() {
                    let mut seen_types: HashSet<String> = ast.type_refs.iter().cloned().collect();
                    let mut seen_imps: HashSet<String> = ast.raw_imports.iter().cloned().collect();
                    for r in drefs {
                        if seen_types.insert(r.clone()) {
                            ast.type_refs.push(r.clone());
                        }
                        if seen_imps.insert(r.clone()) {
                            ast.raw_imports.push(r.clone());
                        }
                    }
                }
            }
            let entry = CachedFileEntry {
                rel_path: rel_path.clone(),
                language: lang.as_str().to_string(),
                mtime_ms,
                designer_mtime_ms: cur_designer_mtime_ms,
                is_god_file,
                syntax_error_count: ast.syntax_error_count,
                has_designer_merged,
                symbols: ast.symbols,
                raw_imports: ast.raw_imports,
                namespaces: ast.namespaces,
                type_refs: ast.type_refs,
            };
            (rel_path, abs_path, entry)
        })
        .collect();

    let mut files = Vec::with_capacity(parsed.len());
    let mut path_to_id = HashMap::with_capacity(parsed.len());
    let mut raw_imports_by_id: Vec<(FileId, String, Vec<String>)> = Vec::with_capacity(parsed.len());
    let mut file_namespaces: Vec<Vec<String>> = Vec::with_capacity(parsed.len());
    let mut file_raw_imports: Vec<Vec<String>> = Vec::with_capacity(parsed.len());
    let mut file_type_refs: Vec<Vec<String>> = Vec::with_capacity(parsed.len());
    let mut dirty_records: Vec<CachedFileRecord> = Vec::new();
    let mut active_paths: Vec<String> = Vec::with_capacity(parsed.len());

    let mut sorted = parsed;
    sorted.sort_by(|a, b| a.0.cmp(&b.0));

    for (id, (rel_path, abs_path, entry)) in sorted.into_iter().enumerate() {
        path_to_id.insert(rel_path.clone(), id);
        active_paths.push(rel_path.clone());
        raw_imports_by_id.push((id, rel_path.clone(), entry.raw_imports.clone()));
        file_namespaces.push(entry.namespaces.clone());
        file_raw_imports.push(entry.raw_imports.clone());
        file_type_refs.push(entry.type_refs.clone());
        files.push(FileNode {
            id,
            rel_path: rel_path.clone(),
            abs_path,
            language: entry.language.clone(),
            mtime_ms: entry.mtime_ms,
            symbols: entry.symbols.clone(),
            is_god_file: entry.is_god_file,
            syntax_error_count: entry.syntax_error_count,
            has_designer_merged: entry.has_designer_merged,
        });
        let is_dirty = invalidated_paths.contains(&rel_path)
            || prev_entries.get(&rel_path).is_none_or(|p| {
                p.mtime_ms != entry.mtime_ms
                    || p.designer_mtime_ms != entry.designer_mtime_ms
                    || p.language != entry.language
                    || p.is_god_file != entry.is_god_file
                    || p.syntax_error_count != entry.syntax_error_count
                    || p.has_designer_merged != entry.has_designer_merged
                    || p.symbols != entry.symbols
                    || p.raw_imports != entry.raw_imports
                    || p.namespaces != entry.namespaces
                    || p.type_refs != entry.type_refs
            });
        if is_dirty {
            all_cached = false;
            dirty_records.push(CachedFileRecord {
                rel_path,
                language: entry.language,
                mtime_ms: entry.mtime_ms,
                designer_mtime_ms: entry.designer_mtime_ms,
                is_god_file: entry.is_god_file,
                syntax_error_count: entry.syntax_error_count,
                has_designer_merged: entry.has_designer_merged,
                symbols: entry.symbols,
                raw_imports: entry.raw_imports,
                namespaces: entry.namespaces,
                type_refs: entry.type_refs,
            });
        }
    }
    let files_pruned = prev_entries.keys().any(|k| !path_to_id.contains_key(k));
    if files_pruned {
        all_cached = false;
    }

    // Build suffix lookup and mod.rs directory index for fast module/class/header resolution
    let lower_rel_paths: Vec<String> = files
        .iter()
        .map(|f| f.rel_path.to_ascii_lowercase())
        .collect();
    let mut stem_index: HashMap<String, Vec<FileId>> = HashMap::new();
    let mut mod_dir_index: HashMap<String, Vec<FileId>> = HashMap::new();
    for f in &files {
        let path = Path::new(&f.rel_path);
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !stem.is_empty() {
            stem_index.entry(stem).or_default().push(f.id);
        }
        if lower_rel_paths[f.id].ends_with("/mod.rs") || lower_rel_paths[f.id] == "mod.rs" {
            if let Some(parent_name) = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
            {
                mod_dir_index
                    .entry(parent_name.to_ascii_lowercase())
                    .or_default()
                    .push(f.id);
            }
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
                &mod_dir_index,
                &lower_rel_paths,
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

    // Add C# semantic Namespace+Type heuristic edges (covers WinForms .Designer.cs & missing Roslyn)
    for (from_id, to_id, sym) in resolve_csharp_namespace_heuristic(
        &files,
        &file_namespaces,
        &file_raw_imports,
        &file_type_refs,
    ) {
        if to_id != from_id && seen_edges.insert((from_id, to_id)) {
            edges.push(RefEdge {
                from_file: from_id,
                to_file: to_id,
                kind: EdgeKind::Call,
                symbol_hint: Some(sym),
            });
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
        index_duration_ms: t0.elapsed().as_millis(),
        from_cache: all_cached,
        ..Default::default()
    };
    graph.rebuild_adjacency(edges);
    if !(all_cached && dirty_records.is_empty() && !files_pruned) {
        let persisted_edges = graph
            .imports
            .values()
            .flatten()
            .filter_map(|edge| {
                let from = graph.files.get(edge.from_file)?;
                let to = graph.files.get(edge.to_file)?;
                let kind = match edge.kind {
                    EdgeKind::Import => "import",
                    EdgeKind::Call => "call",
                    EdgeKind::Inherit => "inherit",
                };
                Some((
                    from.rel_path.clone(),
                    to.rel_path.clone(),
                    kind.to_string(),
                    edge.symbol_hint.clone(),
                ))
            })
            .collect::<Vec<_>>();
        match SqliteIndexStore::open(&cpath) {
            Ok(mut store) => {
                if let Err(err) = store.replace_index_state(
                    &dirty_records,
                    &active_paths,
                    &persisted_edges,
                    &CACHE_VERSION.to_string(),
                ) {
                    eprintln!("Failed to persist workspace index: {err}");
                }
            }
            Err(err) => eprintln!("Failed to open workspace index cache: {err}"),
        }
    }
    Ok(graph)
}

pub struct FileUpdateSnapshot {
    #[allow(dead_code)]
    pub file_id: FileId,
    pub rel_path: String,
    pub language: String,
    pub symbols: Vec<SymbolNode>,
    pub is_god_file: bool,
    pub syntax_error_count: usize,
    pub has_designer_merged: bool,
    pub outgoing_edges: Vec<(String, String, Option<String>)>,
}

pub fn prepare_body_only_update(
    canon_root: &Path,
    store: &SqliteIndexStore,
    snapshot: FileUpdateSnapshot,
) -> Result<Option<(u64, CachedFileRecord, Vec<(String, String, Option<String>)>)>, String> {
    let rel = Path::new(&snapshot.rel_path);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir))
    {
        return Ok(None);
    }
    let abs_path = canon_root.join(rel);
    if is_generated_file(&abs_path) {
        return Ok(None);
    }
    let Ok(real_path) = fs::canonicalize(&abs_path) else {
        return Ok(None);
    };
    if !real_path.starts_with(canon_root) {
        return Ok(None);
    }
    let Some(language) = detect_language(&real_path) else {
        return Ok(None);
    };
    let metadata = fs::metadata(&real_path)
        .map_err(|e| format!("Failed to read metadata for {}: {e}", snapshot.rel_path))?;
    let is_god_file = metadata.len() > 2 * 1024 * 1024;
    let (bytes, _) = crate::app_paths::read_file_prefix_capped(&real_path, 2 * 1024 * 1024)
        .map_err(|e| format!("Failed to read {}: {e}", snapshot.rel_path))?;
    let source = decode_source_bytes(&bytes);
    let mut parser = Parser::new();
    let mut ast = parse_file_ast_with_parser(&mut parser, language, &source);
    if language == SupportedLang::CSharp {
        for sql_ref in dotnet_meta::extract_sql_proc_literals(&source, &snapshot.rel_path) {
            ast.raw_imports.push(sql_ref.target_name);
        }
    }

    let Some(previous) = store.load_file(&snapshot.rel_path)? else {
        return Ok(None);
    };
    if previous.language != language.as_str()
        || previous.has_designer_merged
        || previous.symbols != ast.symbols
        || previous.raw_imports != ast.raw_imports
        || previous.namespaces != ast.namespaces
        || previous.type_refs != ast.type_refs
        || previous.is_god_file != is_god_file
        || previous.syntax_error_count != ast.syntax_error_count
        || snapshot.language != language.as_str()
        || snapshot.symbols != ast.symbols
        || snapshot.is_god_file != is_god_file
        || snapshot.syntax_error_count != ast.syntax_error_count
        || snapshot.has_designer_merged
    {
        return Ok(None);
    }

    let mtime_ms = file_mtime_ms(&metadata);
    let record = CachedFileRecord {
        rel_path: snapshot.rel_path,
        language: language.as_str().to_string(),
        mtime_ms,
        designer_mtime_ms: previous.designer_mtime_ms,
        is_god_file,
        syntax_error_count: ast.syntax_error_count,
        has_designer_merged: false,
        symbols: ast.symbols,
        raw_imports: ast.raw_imports,
        namespaces: ast.namespaces,
        type_refs: ast.type_refs,
    };
    Ok(Some((mtime_ms, record, snapshot.outgoing_edges)))
}

#[allow(dead_code)]
pub fn prepare_and_persist_body_only_update(
    root: &Path,
    snapshot: FileUpdateSnapshot,
) -> Result<Option<u64>, String> {
    let canon_root = fs::canonicalize(root)
        .map_err(|e| format!("Failed to canonicalize workspace {}: {e}", root.display()))?;
    let db_path = cache_path_for(&canon_root);
    let mut store = SqliteIndexStore::open(&db_path)?;
    let Some((mtime_ms, record, outgoing_edges)) =
        prepare_body_only_update(&canon_root, &store, snapshot)?
    else {
        return Ok(None);
    };
    store.upsert_file_incremental(&record, &outgoing_edges)?;
    Ok(Some(mtime_ms))
}

pub fn is_structural_csharp_change(
    canon_root: &Path,
    rel_path: &str,
    previous: Option<&CachedFileRecord>,
) -> bool {
    let norm_rel = CodeGraph::normalize_rel(rel_path);
    if norm_rel == "." {
        return true;
    }
    let path = Path::new(&norm_rel);
    let ext_lower = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(ext_lower.as_deref(), Some("sln" | "csproj")) {
        return true;
    }
    if ext_lower.as_deref() != Some("cs") {
        return false;
    }
    if is_generated_file(path) {
        return true;
    }
    let abs_path = canon_root.join(path);
    let Ok(real_path) = fs::canonicalize(&abs_path) else {
        return true;
    };
    if !real_path.starts_with(canon_root) {
        return true;
    }
    let Ok(metadata) = fs::metadata(&real_path) else {
        return true;
    };
    let is_god_file = metadata.len() > 2 * 1024 * 1024;
    let Ok((bytes, _)) = crate::app_paths::read_file_prefix_capped(&real_path, 2 * 1024 * 1024)
    else {
        return true;
    };
    let source = decode_source_bytes(&bytes);
    let mut parser = Parser::new();
    let mut ast = parse_file_ast_with_parser(&mut parser, SupportedLang::CSharp, &source);
    for sql_ref in dotnet_meta::extract_sql_proc_literals(&source, &norm_rel) {
        ast.raw_imports.push(sql_ref.target_name);
    }
    let Some(previous) = previous else {
        return true;
    };
    previous.language != SupportedLang::CSharp.as_str()
        || previous.has_designer_merged
        || previous.symbols != ast.symbols
        || previous.raw_imports != ast.raw_imports
        || previous.namespaces != ast.namespaces
        || previous.type_refs != ast.type_refs
        || previous.is_god_file != is_god_file
        || previous.syntax_error_count != ast.syntax_error_count
}

#[cfg(test)]
pub fn try_update_file_without_graph_changes(
    root: &Path,
    rel_path: &str,
    graph: &mut CodeGraph,
) -> Result<bool, String> {
    let canon_root = fs::canonicalize(root)
        .map_err(|e| format!("Failed to canonicalize workspace {}: {e}", root.display()))?;
    if canon_root != graph.root {
        return Ok(false);
    }

    let rel_path = CodeGraph::normalize_rel(rel_path);
    let rel = Path::new(&rel_path);
    if rel.is_absolute()
        || rel.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::Prefix(_)
            )
        })
    {
        return Ok(false);
    }

    let abs_path = canon_root.join(rel);
    if is_generated_file(&abs_path) {
        return Ok(false);
    }
    let Ok(real_path) = fs::canonicalize(&abs_path) else {
        return Ok(false);
    };
    if !real_path.starts_with(&canon_root) {
        return Ok(false);
    }
    let Some(language) = detect_language(&real_path) else {
        return Ok(false);
    };
    let Some(file_id) = graph.file_by_rel_path(&rel_path) else {
        return Ok(false);
    };
    let metadata = fs::metadata(&real_path)
        .map_err(|e| format!("Failed to read metadata for {rel_path}: {e}"))?;
    let is_god_file = metadata.len() > 2 * 1024 * 1024;
    let (bytes, _) = crate::app_paths::read_file_prefix_capped(&real_path, 2 * 1024 * 1024)
        .map_err(|e| format!("Failed to read {rel_path}: {e}"))?;
    let source = decode_source_bytes(&bytes);
    let mut parser = Parser::new();
    let mut ast = parse_file_ast_with_parser(&mut parser, language, &source);
    if language == SupportedLang::CSharp {
        for sql_ref in dotnet_meta::extract_sql_proc_literals(&source, &rel_path) {
            ast.raw_imports.push(sql_ref.target_name);
        }
    }

    let file = &graph.files[file_id];
    let db_path = cache_path_for(&canon_root);
    let mut store = SqliteIndexStore::open(&db_path)?;
    let Some(previous) = store.load_file(&rel_path)? else {
        return Ok(false);
    };
    if previous.language != language.as_str()
        || previous.has_designer_merged
        || previous.symbols != ast.symbols
        || previous.raw_imports != ast.raw_imports
        || previous.namespaces != ast.namespaces
        || previous.type_refs != ast.type_refs
        || previous.is_god_file != is_god_file
        || previous.syntax_error_count != ast.syntax_error_count
        || file.language != language.as_str()
        || file.symbols != ast.symbols
        || file.is_god_file != is_god_file
        || file.syntax_error_count != ast.syntax_error_count
        || file.has_designer_merged
    {
        return Ok(false);
    }

    let outgoing_edges = graph
        .imports
        .get(&file_id)
        .into_iter()
        .flatten()
        .filter_map(|edge| {
            let target = graph.files.get(edge.to_file)?;
            let kind = match edge.kind {
                EdgeKind::Import => "import",
                EdgeKind::Call => "call",
                EdgeKind::Inherit => "inherit",
            };
            Some((
                target.rel_path.clone(),
                kind.to_string(),
                edge.symbol_hint.clone(),
            ))
        })
        .collect::<Vec<_>>();
    let mtime_ms = file_mtime_ms(&metadata);
    let record = CachedFileRecord {
        rel_path,
        language: language.as_str().to_string(),
        mtime_ms,
        designer_mtime_ms: previous.designer_mtime_ms,
        is_god_file,
        syntax_error_count: ast.syntax_error_count,
        has_designer_merged: false,
        symbols: ast.symbols,
        raw_imports: ast.raw_imports,
        namespaces: ast.namespaces,
        type_refs: ast.type_refs,
    };
    store.upsert_file_incremental(&record, &outgoing_edges)?;
    graph.files[file_id].mtime_ms = mtime_ms;
    Ok(true)
}

#[derive(Debug, Default)]
struct AliasConfig {
    base_url: Option<String>,
    /// (prefix_before_star, suffix_after_star, target_prefixes)
    paths: Vec<(String, String, Vec<String>)>,
}

fn strip_json_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            chars.next();
            for ch in chars.by_ref() {
                if ch == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            while let Some(ch) = chars.next() {
                if ch == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn strip_json_trailing_commas(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == ',' {
            let mut look = chars.clone();
            let mut next_non_ws = None;
            for ch in look.by_ref() {
                if !ch.is_whitespace() {
                    next_non_ws = Some(ch);
                    break;
                }
            }
            if matches!(next_non_ws, Some('}') | Some(']')) {
                continue;
            }
            out.push(c);
        } else {
            out.push(c);
        }
    }
    out
}

fn load_alias_config(root: &Path) -> AliasConfig {
    for name in ["tsconfig.json", "jsconfig.json"] {
        let path = root.join(name);
        let Ok((bytes, truncated)) = crate::app_paths::read_file_prefix_capped(&path, 1024 * 1024) else {
            continue;
        };
        if truncated {
            continue;
        }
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
    a.split('/')
        .filter(|s| !s.is_empty())
        .zip(b.split('/').filter(|s| !s.is_empty()))
        .take_while(|(x, y)| x.eq_ignore_ascii_case(y))
        .count()
}

fn pick_best_candidate(
    from_id: FileId,
    from_rel: &str,
    suffix: &str,
    candidates: &[FileId],
    lower_rel_paths: &[String],
    files: &[FileNode],
) -> Option<FileId> {
    let mut best: Option<(usize, FileId)> = None;
    let suffix_slash = format!("/{suffix}");
    let suffix_dot = format!("/{suffix}.");
    let suffix_start_dot = format!("{suffix}.");
    for &cid in candidates {
        if cid == from_id {
            continue;
        }
        let rel_lower = &lower_rel_paths[cid];
        let mut score = shared_prefix_len(from_rel, &files[cid].rel_path) * 10;
        if rel_lower.contains(&suffix_dot) || rel_lower.starts_with(&suffix_start_dot) {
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

#[allow(clippy::too_many_arguments)]
fn resolve_import(
    from_id: FileId,
    from_rel: &str,
    raw: &str,
    path_to_id: &HashMap<String, FileId>,
    stem_index: &HashMap<String, Vec<FileId>>,
    mod_dir_index: &HashMap<String, Vec<FileId>>,
    lower_rel_paths: &[String],
    files: &[FileNode],
    alias_cfg: &AliasConfig,
) -> Option<FileId> {
    let cleaned = raw.trim().replace('\\', "/");
    if cleaned.is_empty() {
        return None;
    }

    let mut scratch = String::with_capacity(128);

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
                if let Some(id) = match_with_extensions(&candidate, path_to_id, &mut scratch) {
                    return Some(id);
                }
            }
        }
    }
    if let Some(ref base) = alias_cfg.base_url {
        let candidate = normalize_joined_path(Path::new(base), &cleaned);
        if let Some(id) = match_with_extensions(&candidate, path_to_id, &mut scratch) {
            return Some(id);
        }
    }

    let base_dir = Path::new(from_rel).parent().unwrap_or(Path::new(""));

    // 1. Relative path resolution (TS/JS/C/C++/PHP)
    if cleaned.starts_with("./") || cleaned.starts_with("../") || cleaned.contains('/') {
        let joined = normalize_joined_path(base_dir, &cleaned);
        if let Some(id) = match_with_extensions(&joined, path_to_id, &mut scratch) {
            return Some(id);
        }
        // Also try matching from workspace root (e.g. `src/foo/bar` or `#include "foo/bar.h"`)
        let root_try = cleaned.trim_start_matches("./").trim_start_matches('/');
        if let Some(id) = match_with_extensions(root_try, path_to_id, &mut scratch) {
            return Some(id);
        }
    }

    // 1b. Direct sibling module/file check (e.g., Rust `mod foo;` -> `base_dir/foo.rs` or `base_dir/foo/mod.rs`)
    if !cleaned.contains('/') && !cleaned.contains("::") && !cleaned.contains('.') {
        let sibling = normalize_joined_path(base_dir, &cleaned);
        if let Some(id) = match_with_extensions(&sibling, path_to_id, &mut scratch) {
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
        if let Some(id) = match_with_extensions(&rel_sub, path_to_id, &mut scratch) {
            if id != from_id {
                return Some(id);
            }
        }
        if let Some(id) = match_with_extensions(&sub_path, path_to_id, &mut scratch) {
            if id != from_id {
                return Some(id);
            }
        }

        let key = parts[i].to_ascii_lowercase();
        let suffix = sub_path.to_ascii_lowercase();
        if let Some(candidates) = stem_index.get(&key) {
            if let Some(best) = pick_best_candidate(
                from_id,
                from_rel,
                &suffix,
                candidates,
                lower_rel_paths,
                files,
            ) {
                return Some(best);
            }
        }

        // Check folder-module layout (e.g. `.../state/mod.rs` when `use crate::state::Foo`)
        if let Some(mod_candidates) = mod_dir_index.get(&key) {
            let mod_suffix = format!("{suffix}/mod.rs");
            let matching_mods: Vec<FileId> = mod_candidates
                .iter()
                .copied()
                .filter(|&cid| cid != from_id && lower_rel_paths[cid].ends_with(&mod_suffix))
                .collect();
            if let Some(best) = pick_best_candidate(
                from_id,
                from_rel,
                &mod_suffix,
                &matching_mods,
                lower_rel_paths,
                files,
            ) {
                return Some(best);
            }
        }
    }

    None
}

fn match_with_extensions(
    candidate: &str,
    path_to_id: &HashMap<String, FileId>,
    buf: &mut String,
) -> Option<FileId> {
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
                buf.clear();
                buf.push_str(stem);
                buf.push('.');
                buf.push_str(ext);
                if let Some(&id) = path_to_id.get(buf.as_str()) {
                    return Some(id);
                }
                buf.clear();
                buf.push_str(stem);
                buf.push_str("/index.");
                buf.push_str(ext);
                if let Some(&id) = path_to_id.get(buf.as_str()) {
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
        buf.clear();
        buf.push_str(candidate);
        buf.push('.');
        buf.push_str(ext);
        if let Some(&id) = path_to_id.get(buf.as_str()) {
            return Some(id);
        }
        buf.clear();
        buf.push_str(candidate);
        buf.push_str("/index.");
        buf.push_str(ext);
        if let Some(&id) = path_to_id.get(buf.as_str()) {
            return Some(id);
        }
        buf.clear();
        buf.push_str(candidate);
        buf.push_str("/mod.");
        buf.push_str(ext);
        if let Some(&id) = path_to_id.get(buf.as_str()) {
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

    fn test_workspace(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "code_mindmap_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("src")).unwrap();
        root
    }

    fn clean_test_workspace(root: &Path) {
        let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let cache = cache_path_for(&canonical_root);
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_file(&cache);
        let _ = fs::remove_file(cache.with_extension("sqlite-wal"));
        let _ = fs::remove_file(cache.with_extension("sqlite-shm"));
    }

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
    fn body_only_edit_updates_one_file_incrementally() {
        let root = test_workspace("delta_edit");
        let file_path = root.join("src/target.ts");
        fs::write(
            &file_path,
            "export function keep() { return 1; }\n",
        )
        .unwrap();
        for index in 0..250 {
            fs::write(
                root.join(format!("src/module_{index}.ts")),
                format!("export const value_{index} = {index};\n"),
            )
            .unwrap();
        }
        let mut graph = index_workspace(&root, None).expect("initial index");
        fs::write(
            &file_path,
            "export function keep() { return 2; }\n",
        )
        .unwrap();

        let started = Instant::now();
        assert!(try_update_file_without_graph_changes(
            &root,
            "src/target.ts",
            &mut graph
        )
        .unwrap());
        println!("single-file delta latency: {:?}", started.elapsed());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert_eq!(
            graph.files[graph.file_by_rel_path("src/target.ts").unwrap()]
                .symbols
                .iter()
                .map(|symbol| symbol.name.as_str())
                .collect::<Vec<_>>(),
            vec!["keep"]
        );
        clean_test_workspace(&root);
    }

    #[test]
    fn structural_edit_requires_full_index() {
        let root = test_workspace("delta_fallback");
        let file_path = root.join("src/target.ts");
        fs::write(&file_path, "export function before() { return 1; }\n").unwrap();
        let mut graph = index_workspace(&root, None).expect("initial index");
        fs::write(&file_path, "export function after() { return 1; }\n").unwrap();

        assert!(!try_update_file_without_graph_changes(
            &root,
            "src/target.ts",
            &mut graph
        )
        .unwrap());
        assert!(graph.files[graph.file_by_rel_path("src/target.ts").unwrap()]
            .symbols
            .iter()
            .any(|symbol| symbol.name == "before"));
        clean_test_workspace(&root);
    }

    #[test]
    fn invalidated_path_bypasses_cache_even_when_metadata_matches() {
        let root = test_workspace("forced_reparse");
        let file_path = root.join("src/target.ts");
        fs::write(&file_path, "export function before() { return 1; }\n").unwrap();
        let _ = index_workspace(&root, None).expect("initial index");
        fs::write(&file_path, "export function after() { return 1; }\n").unwrap();

        let canonical_root = fs::canonicalize(&root).unwrap();
        let cache_path = cache_path_for(&canonical_root);
        let mut cached = SqliteIndexStore::open(&cache_path)
            .unwrap()
            .load_file("src/target.ts")
            .unwrap()
            .unwrap();
        cached.mtime_ms = file_mtime_ms(&fs::metadata(&file_path).unwrap());
        SqliteIndexStore::open(&cache_path)
            .unwrap()
            .upsert_batch(&[cached])
            .unwrap();

        let mut invalidated = HashSet::new();
        invalidated.insert("src/target.ts".to_string());
        let graph =
            index_workspace_with_invalidated_paths(&root, None, &invalidated).expect("reindex");
        assert!(graph.files[graph.file_by_rel_path("src/target.ts").unwrap()]
            .symbols
            .iter()
            .any(|symbol| symbol.name == "after"));
        clean_test_workspace(&root);
    }

    #[test]
    fn rename_fallback_rebuilds_paths_and_edges_without_orphans() {
        let root = test_workspace("rename_fallback");
        fs::write(root.join("src/entry.ts"), "import './old';\n").unwrap();
        fs::write(root.join("src/old.ts"), "export const oldValue = 1;\n").unwrap();
        let _ = index_workspace(&root, None).expect("initial index");
        fs::rename(root.join("src/old.ts"), root.join("src/new.ts")).unwrap();

        let invalidated = HashSet::from([
            "src/old.ts".to_string(),
            "src/new.ts".to_string(),
        ]);
        let graph =
            index_workspace_with_invalidated_paths(&root, None, &invalidated).expect("reindex");
        assert!(graph.file_by_rel_path("src/old.ts").is_none());
        assert!(graph.file_by_rel_path("src/new.ts").is_some());
        assert!(graph.imports.values().flatten().all(|edge| {
            edge.from_file < graph.files.len() && edge.to_file < graph.files.len()
        }));
        clean_test_workspace(&root);
    }

    #[test]
    fn create_delete_fallback_rebuilds_paths_and_edges_without_orphans() {
        let root = test_workspace("create_delete_fallback");
        fs::write(root.join("src/entry.ts"), "import './target';\n").unwrap();
        fs::write(root.join("src/target.ts"), "export const target = 1;\n").unwrap();
        let _ = index_workspace(&root, None).expect("initial index");
        fs::remove_file(root.join("src/target.ts")).unwrap();
        fs::write(root.join("src/created.ts"), "export const created = 1;\n").unwrap();

        let invalidated = HashSet::from([
            "src/target.ts".to_string(),
            "src/created.ts".to_string(),
        ]);
        let graph =
            index_workspace_with_invalidated_paths(&root, None, &invalidated).expect("reindex");
        assert!(graph.file_by_rel_path("src/target.ts").is_none());
        assert!(graph.file_by_rel_path("src/created.ts").is_some());
        assert!(graph.imports.values().flatten().all(|edge| {
            edge.from_file < graph.files.len() && edge.to_file < graph.files.len()
        }));
        clean_test_workspace(&root);
    }

    #[test]
    fn csharp_cache_preserves_namespace_edges_and_edits_fall_back() {
        let root = test_workspace("csharp_cache");
        fs::create_dir_all(root.join("src/Data")).unwrap();
        fs::create_dir_all(root.join("src/App")).unwrap();
        fs::write(
            root.join("src/Data/RepositoryFile.cs"),
            "namespace Soft.Data { public class OrderRepo {} }\n",
        )
        .unwrap();
        let service_path = root.join("src/App/OrderService.cs");
        fs::write(
            &service_path,
            "using Soft.Data;\nnamespace Soft.App { public class OrderService { private OrderRepo _repo; public void Run() { var r = new OrderRepo(); } } }\n",
        )
        .unwrap();

        let first = index_workspace(&root, None).expect("initial C# index");
        let service_id = first.file_by_rel_path("src/App/OrderService.cs").unwrap();
        let repository_id = first.file_by_rel_path("src/Data/RepositoryFile.cs").unwrap();
        assert!(first.imports.get(&service_id).is_some_and(|edges| {
            edges.iter().any(|edge| edge.to_file == repository_id)
        }));

        let mut cached = index_workspace(&root, None).expect("cached C# index");
        assert!(cached.from_cache);
        assert!(cached.imports.get(&service_id).is_some_and(|edges| {
            edges.iter().any(|edge| edge.to_file == repository_id)
        }));
        fs::write(
            &service_path,
            "using Soft.Data;\nnamespace Soft.App { public class OrderService { private OrderRepo _repo; public void Run() { var r = new OrderRepo(); } } // body edit\n",
        )
        .unwrap();
        assert!(!try_update_file_without_graph_changes(
            &root,
            "src/App/OrderService.cs",
            &mut cached
        )
        .unwrap());
        clean_test_workspace(&root);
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

    #[test]
    fn p3_r1_decodes_windows_1252_legacy_csharp_cleanly() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"// Caf\xe9 legacy report\npublic class BillingReport {}\n");
        let decoded = decode_source_bytes(&bytes);
        assert!(decoded.contains("Café"));
        assert!(!decoded.contains('\u{FFFD}'));
        assert!(decoded.contains("BillingReport"));
    }

    #[test]
    fn p3_r3_coalesces_designer_cs_refs_into_parent_form() {
        let tmp = std::env::temp_dir().join(format!(
            "code_mindmap_designer_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(tmp.join("UI")).unwrap();
        fs::write(
            tmp.join("UI/CustomGrid.cs"),
            "namespace Soft.UI { public class CustomGrid {} }\n",
        )
        .unwrap();
        fs::write(
            tmp.join("UI/OrderForm.cs"),
            "namespace Soft.UI { public partial class OrderForm { } }\n",
        )
        .unwrap();
        fs::write(
            tmp.join("UI/OrderForm.Designer.cs"),
            "namespace Soft.UI { partial class OrderForm { private CustomGrid grd1; } }\n",
        )
        .unwrap();

        let g = index_workspace(&tmp, None).expect("index designer");
        assert_eq!(g.files.len(), 2);
        let form_id = g.file_by_rel_path("UI/OrderForm.cs").unwrap();
        let grid_id = g.file_by_rel_path("UI/CustomGrid.cs").unwrap();
        assert!(g.files[form_id].has_designer_merged);
        assert!(g
            .imports
            .get(&form_id)
            .is_some_and(|edges| edges.iter().any(|e| e.to_file == grid_id)));

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_file(cache_path_for(&tmp));
    }

    #[test]
    fn p3_r4_indexes_over_2mb_god_file_without_skipping() {
        let tmp = std::env::temp_dir().join(format!(
            "code_mindmap_godfile_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(tmp.join("Legacy")).unwrap();
        let mut big = String::from("using System;\npublic class GiantController {\n");
        let filler = "    // padding line for legacy monolith god file\n";
        while big.len() < 2 * 1024 * 1024 + 4096 {
            big.push_str(filler);
        }
        big.push_str("    public void FinalMethod() {}\n}\n");
        fs::write(tmp.join("Legacy/GiantController.cs"), &big).unwrap();

        let g = index_workspace(&tmp, None).expect("index god file");
        assert_eq!(g.files.len(), 1);
        assert!(g.files[0].is_god_file);
        assert!(g.files[0].symbols.iter().any(|s| s.name == "GiantController"));

        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_file(cache_path_for(&tmp));
    }

    #[test]
    fn p3_cache_hit_skips_replace_index_state_edge_rewrite() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(repo.join("a.ts"), "import './b';\nexport const a = 1;\n").unwrap();
        fs::write(repo.join("b.ts"), "export const b = 2;\n").unwrap();

        let g1 = index_workspace(&repo, None).unwrap();
        assert!(!g1.from_cache);
        let db = cache_path_for(&g1.root);
        let max_rowid_1 = SqliteIndexStore::open(&db).unwrap().max_edge_rowid();
        assert!(max_rowid_1 >= 1);

        let g2 = index_workspace(&repo, None).unwrap();
        assert!(g2.from_cache);
        let max_rowid_2 = SqliteIndexStore::open(&db).unwrap().max_edge_rowid();
        assert_eq!(max_rowid_1, max_rowid_2, "100% cache hit must not wipe/rewrite edges");
        let _ = fs::remove_file(db);
    }

    #[test]
    fn p6_winforms_designer_cache_hit_when_unchanged() {
        let root = test_workspace("winforms_designer_cache");
        fs::create_dir_all(root.join("UI")).unwrap();
        fs::write(
            root.join("UI/CustomGrid.cs"),
            "namespace Soft.UI { public class CustomGrid {} }\n",
        )
        .unwrap();
        fs::write(
            root.join("UI/Form1.cs"),
            "namespace Soft.UI { public partial class Form1 {} }\n",
        )
        .unwrap();
        fs::write(
            root.join("UI/Form1.Designer.cs"),
            "namespace Soft.UI { partial class Form1 { private CustomGrid grid1; } }\n",
        )
        .unwrap();

        let g1 = index_workspace(&root, None).expect("first winforms index");
        assert!(!g1.from_cache);
        let form_id = g1.file_by_rel_path("UI/Form1.cs").unwrap();
        let grid_id = g1.file_by_rel_path("UI/CustomGrid.cs").unwrap();
        assert!(g1.files[form_id].has_designer_merged);
        assert!(g1
            .imports
            .get(&form_id)
            .is_some_and(|e| e.iter().any(|x| x.to_file == grid_id)));

        let g2 = index_workspace(&root, None).expect("second winforms index");
        assert!(g2.from_cache, "unchanged WinForms Form1.cs + Form1.Designer.cs must hit cache");
        let form_id_2 = g2.file_by_rel_path("UI/Form1.cs").unwrap();
        let grid_id_2 = g2.file_by_rel_path("UI/CustomGrid.cs").unwrap();
        assert!(g2.files[form_id_2].has_designer_merged);
        assert!(g2
            .imports
            .get(&form_id_2)
            .is_some_and(|e| e.iter().any(|x| x.to_file == grid_id_2)));

        clean_test_workspace(&root);
    }

    #[test]
    fn p6_csharp_body_only_edit_updates_incrementally_without_roslyn_wipe() {
        let root = test_workspace("csharp_body_only_edit");
        fs::create_dir_all(root.join("src/Data")).unwrap();
        fs::create_dir_all(root.join("src/App")).unwrap();
        fs::write(
            root.join("src/Data/OrderRepo.cs"),
            "namespace Soft.Data { public class OrderRepo {} }\n",
        )
        .unwrap();
        let service_path = root.join("src/App/OrderService.cs");
        fs::write(
            &service_path,
            "using Soft.Data;\nnamespace Soft.App { public class OrderService { private OrderRepo _repo; public int Calc() { return 1; } } }\n",
        )
        .unwrap();

        let mut graph = index_workspace(&root, None).expect("initial C# index");
        fs::write(
            &service_path,
            "using Soft.Data;\nnamespace Soft.App { public class OrderService { private OrderRepo _repo; public int Calc() { return 42; } } }\n",
        )
        .unwrap();

        assert!(
            try_update_file_without_graph_changes(&root, "src/App/OrderService.cs", &mut graph)
                .unwrap(),
            "C# body-only edit with identical symbols/imports/namespaces/type_refs should update incrementally"
        );
        clean_test_workspace(&root);
    }

    #[test]
    fn p6_mod_rs_resolution_uses_index_without_linear_scan() {
        let root = test_workspace("mod_rs_index");
        fs::create_dir_all(root.join("crates/alpha/src/state")).unwrap();
        fs::create_dir_all(root.join("crates/beta/src/state")).unwrap();
        fs::write(
            root.join("crates/alpha/src/state/mod.rs"),
            "pub struct AlphaState;\n",
        )
        .unwrap();
        fs::write(
            root.join("crates/beta/src/state/mod.rs"),
            "pub struct BetaState;\n",
        )
        .unwrap();
        fs::write(
            root.join("crates/alpha/src/main.rs"),
            "use crate::state::AlphaState;\nfn main() {}\n",
        )
        .unwrap();
        fs::write(
            root.join("crates/beta/src/main.rs"),
            "use crate::state::BetaState;\nfn main() {}\n",
        )
        .unwrap();

        let g = index_workspace(&root, None).expect("index multi-crate mod.rs");
        let alpha_main = g.file_by_rel_path("crates/alpha/src/main.rs").unwrap();
        let alpha_mod = g.file_by_rel_path("crates/alpha/src/state/mod.rs").unwrap();
        let beta_main = g.file_by_rel_path("crates/beta/src/main.rs").unwrap();
        let beta_mod = g.file_by_rel_path("crates/beta/src/state/mod.rs").unwrap();

        assert!(g
            .imports
            .get(&alpha_main)
            .is_some_and(|e| e.iter().any(|x| x.to_file == alpha_mod)));
        assert!(g
            .imports
            .get(&beta_main)
            .is_some_and(|e| e.iter().any(|x| x.to_file == beta_mod)));

        clean_test_workspace(&root);
    }
}
