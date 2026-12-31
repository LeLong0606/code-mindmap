#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_paths;
mod bridge;
mod graph;
mod indexer;
mod mcp;
mod storage;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use crossbeam_channel::{unbounded, Sender};
use serde::Serialize;
use tauri::{Emitter, Manager, State};

use bridge::{
    default_ale_meta_path, spawn_bridge_thread, BridgeMsg, BridgeStatusPayload, LiveFileEvent,
};
use graph::{
    build_cluster_graph, build_cluster_topology, compute_dsm_matrix, compute_layered_layout,
    encode_binary_graph, flatten_workspace_tree, model::WorkspaceHealthPayload,
    ClusterGraphPayload, CodeGraph, DsmMatrixPayload, FileId, FileNode, SymbolNode,
    WorkspaceTreeRow,
};
use storage::sqlite::SqliteIndexStore;
use indexer::roslyn::{
    find_dotnet_target, load_roslyn_cache, merge_roslyn_edges, roslyn_cache_key,
    roslyn_cache_key_from_pairs, run_roslyn_sidecar_with_cancel, save_roslyn_cache,
    TrustedWorkspaceStore,
};
use indexer::watcher::{start_workspace_watcher, WorkspaceWatcher};
use indexer::{
    is_structural_csharp_change, prepare_body_only_update, FileUpdateSnapshot, IndexProgress,
};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SymbolPayload {
    name: String,
    kind: String,
    line_start: usize,
    line_end: usize,
}

impl From<&SymbolNode> for SymbolPayload {
    fn from(s: &SymbolNode) -> Self {
        Self {
            name: s.name.clone(),
            kind: s.kind.label().to_string(),
            line_start: s.line_start,
            line_end: s.line_end,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FileNodePayload {
    id: FileId,
    rel_path: String,
    language: String,
    symbols: Vec<SymbolPayload>,
    import_count: usize,
    used_by_count: usize,
    is_god_file: bool,
    syntax_error_count: usize,
    has_designer_merged: bool,
}

fn to_file_payload(g: &CodeGraph, f: &FileNode) -> FileNodePayload {
    let import_count = g.imports.get(&f.id).map_or(0, |v| v.len());
    let used_by_count = g.used_by.get(&f.id).map_or(0, |v| v.len());
    FileNodePayload {
        id: f.id,
        rel_path: f.rel_path.clone(),
        language: f.language.clone(),
        symbols: f.symbols.iter().take(12).map(SymbolPayload::from).collect(),
        import_count,
        used_by_count,
        is_god_file: f.is_god_file,
        syntax_error_count: f.syntax_error_count,
        has_designer_merged: f.has_designer_merged,
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NeighborEdgePayload {
    node: FileNodePayload,
    symbol_hint: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NodeNeighborsPayload {
    node: FileNodePayload,
    imports: Vec<NeighborEdgePayload>,
    used_by: Vec<NeighborEdgePayload>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceSummaryPayload {
    root: String,
    file_count: usize,
    edge_count: usize,
    duration_ms: u128,
    from_cache: bool,
    initial_focus_id: Option<FileId>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchHitPayload {
    file_id: FileId,
    rel_path: String,
    symbol: Option<SymbolPayload>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FileContentPayload {
    file_id: FileId,
    rel_path: String,
    language: String,
    content: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeStatePayload {
    meta_path: String,
    status: BridgeStatusPayload,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LiveEventWithId {
    file_id: Option<FileId>,
    event: LiveFileEvent,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImpactNodePayload {
    node: FileNodePayload,
    depth: usize,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderCountPayload {
    folder: String,
    count: usize,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImpactEdgePayload {
    from_file: FileId,
    to_file: FileId,
    symbol_hint: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImpactPayload {
    target: FileNodePayload,
    nodes: Vec<ImpactNodePayload>,
    edges: Vec<ImpactEdgePayload>,
    total_affected: usize,
    by_folder: Vec<FolderCountPayload>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShortestPathPayload {
    nodes: Vec<FileNodePayload>,
    edges: Vec<ImpactEdgePayload>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FullGraphPayload {
    nodes: Vec<FileNodePayload>,
    edges: Vec<ImpactEdgePayload>,
    total_symbols: usize,
    cycle_groups: Vec<Vec<FileId>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SymbolRefPayload {
    file_id: FileId,
    rel_path: String,
    line: usize,
    snippet: String,
}

struct AppState {
    graph: Arc<RwLock<CodeGraph>>,
    recent_folders: Mutex<Vec<String>>,
    bridge_path_tx: Sender<PathBuf>,
    bridge_meta_path: Mutex<String>,
    bridge_status: Mutex<BridgeStatusPayload>,
    workspace_gen: Arc<AtomicU64>,
    workspace_publish_lock: Mutex<()>,
    indexer_lock: Arc<Mutex<()>>,
    active_root: Mutex<Option<PathBuf>>,
    watcher: Mutex<Option<WorkspaceWatcher>>,
    sqlite_cache: Arc<Mutex<Option<(PathBuf, SqliteIndexStore)>>>,
}

fn handle_workspace_fs_events(
    app: &tauri::AppHandle,
    graph: &Arc<RwLock<CodeGraph>>,
    generation: &Arc<AtomicU64>,
    current_gen: u64,
    update_root: &Path,
    event_root: &str,
    sqlite_cache: &Arc<Mutex<Option<(PathBuf, SqliteIndexStore)>>>,
    events: Vec<LiveFileEvent>,
) {
    if events.is_empty() {
        return;
    }
    if generation.load(Ordering::SeqCst) != current_gen {
        let active_root = app
            .state::<AppState>()
            .active_root
            .lock()
            .ok()
            .and_then(|root| root.clone());
        if active_root.as_deref() == Some(update_root) {
            let mut seen_paths = HashSet::new();
            for event in events.into_iter().rev() {
                if seen_paths.insert(event.rel_path.clone()) {
                    let _ = app.emit(
                        "workspace-reindex-required",
                        WorkspaceReindexRequiredPayload {
                            root: event_root.to_string(),
                            changed_path: event.rel_path,
                        },
                    );
                }
            }
        }
        return;
    }

    for event in &events {
        let file_id = graph
            .read()
            .ok()
            .and_then(|g| g.file_by_rel_path(&event.rel_path));
        let _ = app.emit(
            "ale-live-event",
            LiveEventWithId {
                file_id,
                event: event.clone(),
            },
        );
    }

    let mut seen_paths = HashSet::new();
    let mut edit_snapshots: Vec<(FileId, String, FileUpdateSnapshot)> = Vec::new();
    let mut reindex_paths: Vec<String> = Vec::new();

    for event in events.into_iter().rev() {
        let changed_path = event.rel_path;
        if !seen_paths.insert(changed_path.clone()) {
            continue;
        }
        if event.action == "edit" {
            let snapshot_opt = graph.read().ok().and_then(|g| {
                if generation.load(Ordering::SeqCst) != current_gen || g.root != update_root {
                    return None;
                }
                let fid = g.file_by_rel_path(&changed_path)?;
                let f = g.files.get(fid)?;
                let outgoing_edges = g
                    .imports
                    .get(&fid)
                    .into_iter()
                    .flatten()
                    .filter_map(|edge| {
                        let target = g.files.get(edge.to_file)?;
                        let kind = match edge.kind {
                            graph::EdgeKind::Import => "import",
                            graph::EdgeKind::Call => "call",
                            graph::EdgeKind::Inherit => "inherit",
                        };
                        Some((
                            target.rel_path.clone(),
                            kind.to_string(),
                            edge.symbol_hint.clone(),
                        ))
                    })
                    .collect();
                Some((
                    fid,
                    changed_path.clone(),
                    FileUpdateSnapshot {
                        file_id: fid,
                        rel_path: changed_path.clone(),
                        language: f.language.clone(),
                        symbols: f.symbols.clone(),
                        is_god_file: f.is_god_file,
                        syntax_error_count: f.syntax_error_count,
                        has_designer_merged: f.has_designer_merged,
                        outgoing_edges,
                    },
                ))
            });
            if let Some(item) = snapshot_opt {
                edit_snapshots.push(item);
                continue;
            }
        }
        reindex_paths.push(changed_path);
    }

    if !edit_snapshots.is_empty() {
        let mut batch_to_persist = Vec::with_capacity(edit_snapshots.len());
        let mut mtime_updates: Vec<(FileId, u64)> = Vec::new();
        let mut cache_guard = sqlite_cache.lock().ok();
        let store_ready = if let Some(guard) = cache_guard.as_mut() {
            let need_open = guard
                .as_ref()
                .is_none_or(|(cached_root, _)| cached_root != update_root);
            if need_open {
                let db_path = SqliteIndexStore::db_path_for_root(update_root);
                if let Ok(store) = SqliteIndexStore::open(&db_path) {
                    **guard = Some((update_root.to_path_buf(), store));
                }
            }
            guard.as_mut().map(|(_, store)| store)
        } else {
            None
        };

        if let Some(store) = store_ready {
            for (fid, changed_path, snapshot) in edit_snapshots {
                match prepare_body_only_update(update_root, store, snapshot) {
                    Ok(Some((new_mtime, record, outgoing_edges))) => {
                        batch_to_persist.push((record, outgoing_edges));
                        mtime_updates.push((fid, new_mtime));
                    }
                    Ok(None) => reindex_paths.push(changed_path),
                    Err(err) => {
                        eprintln!("Incremental update for {changed_path} failed: {err}");
                        reindex_paths.push(changed_path);
                    }
                }
            }
            if !batch_to_persist.is_empty() {
                if let Err(err) = store.upsert_files_incremental(&batch_to_persist) {
                    eprintln!("Batch incremental SQLite update failed: {err}");
                    mtime_updates.clear();
                    for (rec, _) in batch_to_persist {
                        reindex_paths.push(rec.rel_path);
                    }
                }
            }
        } else {
            for (_, changed_path, _) in edit_snapshots {
                reindex_paths.push(changed_path);
            }
        }
        drop(cache_guard);

        if !mtime_updates.is_empty() {
            if let Ok(mut g) = graph.write() {
                if generation.load(Ordering::SeqCst) == current_gen {
                    for (fid, new_mtime) in mtime_updates {
                        if let Some(f) = g.files.get_mut(fid) {
                            f.mtime_ms = new_mtime;
                        }
                    }
                }
            }
        }
    }

    for changed_path in reindex_paths {
        let _ = app.emit(
            "workspace-reindex-required",
            WorkspaceReindexRequiredPayload {
                root: event_root.to_string(),
                changed_path,
            },
        );
    }
}

fn recent_file_path() -> PathBuf {
    app_paths::app_local_data_dir().join("recent-folders.json")
}

fn load_recent_folders() -> Vec<String> {
    let Ok(bytes) = fs::read(recent_file_path()) else {
        return Vec::new();
    };
    serde_json::from_slice::<Vec<String>>(&bytes).unwrap_or_default()
}

fn save_recent_folder(root: &Path, list: &mut Vec<String>) {
    let s = root.to_string_lossy().into_owned();
    list.retain(|x| !x.eq_ignore_ascii_case(&s));
    list.insert(0, s);
    list.truncate(5);
    if let Ok(bytes) = serde_json::to_vec(list) {
        let _ = fs::write(recent_file_path(), bytes);
    }
}

#[tauri::command]
fn pick_folder() -> Option<String> {
    rfd::FileDialog::new()
        .pick_folder()
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
fn save_markdown_cmd(default_name: String, content: String) -> Result<Option<String>, String> {
    const MAX_MARKDOWN_EXPORT_BYTES: usize = 16 * 1024 * 1024;
    if content.len() > MAX_MARKDOWN_EXPORT_BYTES {
        return Err("Export content exceeds 16 MB safety limit".to_string());
    }
    let picked = rfd::FileDialog::new()
        .set_file_name(&default_name)
        .add_filter("Markdown", &["md"])
        .save_file();
    match picked {
        Some(path) => {
            std::fs::write(&path, content)
                .map_err(|e| format!("Failed to write file: {}", e))?;
            Ok(Some(path.to_string_lossy().to_string()))
        }
        None => Ok(None),
    }
}

#[tauri::command]
fn get_recent_folders(state: State<AppState>) -> Vec<String> {
    state
        .recent_folders
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct IndexProgressPayload {
    scanned: usize,
    total: usize,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RoslynStatusPayload {
    status: String,
    message: String,
    edge_count: usize,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GraphEnrichedPayload {
    edge_count: usize,
    from_cache: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceReindexRequiredPayload {
    root: String,
    changed_path: String,
}

fn collect_persisted_edge_rows(graph: &CodeGraph) -> Vec<(String, String, String, Option<String>)> {
    graph
        .imports
        .values()
        .flatten()
        .filter_map(|edge| {
            let from = graph.files.get(edge.from_file)?;
            let to = graph.files.get(edge.to_file)?;
            let kind = match edge.kind {
                graph::EdgeKind::Import => "import",
                graph::EdgeKind::Call => "call",
                graph::EdgeKind::Inherit => "inherit",
            };
            Some((
                from.rel_path.clone(),
                to.rel_path.clone(),
                kind.to_string(),
                edge.symbol_hint.clone(),
            ))
        })
        .collect()
}

fn persist_edge_rows(
    root: &Path,
    rows: &[(String, String, String, Option<String>)],
    sqlite_cache: &Arc<Mutex<Option<(PathBuf, SqliteIndexStore)>>>,
) -> Result<(), String> {
    let mut cache_guard = sqlite_cache
        .lock()
        .map_err(|_| "sqlite cache lock poisoned".to_string())?;
    let need_open = cache_guard
        .as_ref()
        .is_none_or(|(cached_root, _)| cached_root != root);
    if need_open {
        let db_path = SqliteIndexStore::db_path_for_root(root);
        let store = SqliteIndexStore::open(&db_path)?;
        *cache_guard = Some((root.to_path_buf(), store));
    }
    if let Some((_, store)) = cache_guard.as_mut() {
        return store.replace_edges(rows);
    }
    Ok(())
}

fn drain_pending_watcher_events(
    pending: &Mutex<Option<Vec<LiveFileEvent>>>,
) -> Result<Vec<LiveFileEvent>, String> {
    pending
        .lock()
        .map_err(|_| "pending watcher event lock poisoned".to_string())?
        .take()
        .ok_or_else(|| "pending watcher queue already drained".to_string())
        .or_else(|_| Ok(Vec::new()))
}

#[tauri::command]
async fn index_workspace_cmd(
    path: String,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkspaceSummaryPayload, String> {
    index_workspace_impl(path, Vec::new(), app, state).await
}

#[tauri::command]
async fn refresh_workspace_cmd(
    path: String,
    changed_paths: Vec<String>,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkspaceSummaryPayload, String> {
    index_workspace_impl(path, changed_paths, app, state).await
}

async fn index_workspace_impl(
    path: String,
    changed_paths: Vec<String>,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkspaceSummaryPayload, String> {
    let requested_root = PathBuf::from(&path);
    let requested_root = fs::canonicalize(&requested_root).unwrap_or(requested_root);
    let current_gen = {
        let _publish_guard = state
            .workspace_publish_lock
            .lock()
            .map_err(|_| "workspace publish lock poisoned".to_string())?;
        let current_gen = state.workspace_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let mut active_root = state
            .active_root
            .lock()
            .map_err(|_| "active root lock poisoned".to_string())?;
        *active_root = Some(requested_root.clone());
        current_gen
    };
    let force_roslyn_refresh = if changed_paths.is_empty() {
        false
    } else if let Ok(mut guard) = state.sqlite_cache.lock() {
        let need_open = guard
            .as_ref()
            .is_none_or(|(cached_root, _)| cached_root != &requested_root);
        if need_open {
            let db_path = SqliteIndexStore::db_path_for_root(&requested_root);
            if let Ok(store) = SqliteIndexStore::open(&db_path) {
                *guard = Some((requested_root.clone(), store));
            }
        }
        if let Some((_, store)) = guard.as_ref() {
            changed_paths
                .iter()
                .any(|p| is_structural_csharp_change(&requested_root, p, store))
        } else {
            changed_paths.iter().any(|changed_path| {
                Path::new(changed_path).extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("cs")
                        || ext.eq_ignore_ascii_case("csproj")
                        || ext.eq_ignore_ascii_case("sln")
                })
            })
        }
    } else {
        true
    };

    const MAX_PENDING_WATCHER_EVENTS: usize = 500;
    let pending_watcher_events = Arc::new(Mutex::new(Some(Vec::<LiveFileEvent>::new())));
    let app_watch = app.clone();
    let update_root = requested_root.clone();
    let event_root = path.clone();
    let graph_for_watch = Arc::clone(&state.graph);
    let generation_for_watch = Arc::clone(&state.workspace_gen);
    let sqlite_cache_for_watch = Arc::clone(&state.sqlite_cache);
    let process_event: Arc<dyn Fn(Vec<LiveFileEvent>) + Send + Sync> = {
        let app_watch = app_watch.clone();
        let graph_for_watch = Arc::clone(&graph_for_watch);
        let generation_for_watch = Arc::clone(&generation_for_watch);
        let update_root = update_root.clone();
        let event_root = event_root.clone();
        let sqlite_cache_for_watch = Arc::clone(&sqlite_cache_for_watch);
        Arc::new(move |events| {
            handle_workspace_fs_events(
                &app_watch,
                &graph_for_watch,
                &generation_for_watch,
                current_gen,
                &update_root,
                &event_root,
                &sqlite_cache_for_watch,
                events,
            );
        })
    };
    let pending_for_watch = Arc::clone(&pending_watcher_events);
    let process_event_for_watch = Arc::clone(&process_event);
    let new_watcher = match start_workspace_watcher(requested_root.clone(), move |events| {
        let mut pending = match pending_for_watch.lock() {
            Ok(pending) => pending,
            Err(_) => {
                eprintln!("Pending watcher event lock poisoned");
                process_event_for_watch(events);
                return;
            }
        };
        if let Some(pending_events) = pending.as_mut() {
            if pending_events.len() + events.len() <= MAX_PENDING_WATCHER_EVENTS {
                pending_events.extend(events);
            } else {
                pending_events.clear();
                pending_events.push(LiveFileEvent {
                    rel_path: ".".to_string(),
                    action: "create".to_string(),
                    agent_id: None,
                    provider: Some("FS".to_string()),
                    ts: 0,
                });
            }
            return;
        }
        drop(pending);
        process_event_for_watch(events);
    }) {
        Ok(watcher) => Some(watcher),
        Err(err) => {
            eprintln!("Failed to start workspace watcher: {err}");
            None
        }
    };

    let path_clone = path.clone();
    let invalidated_paths = changed_paths.into_iter().collect::<HashSet<_>>();
    let (prog_tx, prog_rx) = unbounded::<IndexProgress>();
    let app_for_prog = app.clone();
    let relay_handle = std::thread::spawn(move || {
        let mut last_emit = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_millis(200))
            .unwrap_or_else(std::time::Instant::now);
        while let Ok(p) = prog_rx.recv() {
            let now = std::time::Instant::now();
            if p.scanned == 0 || p.scanned == p.total || now.duration_since(last_emit).as_millis() >= 80 {
                last_emit = now;
                let _ = app_for_prog.emit(
                    "index-progress",
                    IndexProgressPayload {
                        scanned: p.scanned,
                        total: p.total,
                    },
                );
            }
        }
    });

    let workspace_gen = Arc::clone(&state.workspace_gen);
    let indexer_lock = Arc::clone(&state.indexer_lock);
    let indexed = tauri::async_runtime::spawn_blocking(move || {
        let _indexer_guard = indexer_lock
            .lock()
            .map_err(|_| "indexer lock poisoned".to_string())?;
        if workspace_gen.load(Ordering::SeqCst) != current_gen {
            return Err("Workspace indexing superseded by a newer request".to_string());
        }
        let root = PathBuf::from(&path_clone);
        indexer::index_workspace_with_invalidated_paths(&root, Some(&prog_tx), &invalidated_paths)
    })
    .await
    .map_err(|e| format!("Indexer task failed: {e}"))?;

    let _ = relay_handle.join();
    let g = indexed?;

    let publish_guard = state
        .workspace_publish_lock
        .lock()
        .map_err(|_| "workspace publish lock poisoned".to_string())?;
    if state.workspace_gen.load(Ordering::SeqCst) != current_gen {
        return Err("Workspace indexing superseded by a newer request".to_string());
    }
    let indexer_guard = state
        .indexer_lock
        .lock()
        .map_err(|_| "indexer lock poisoned".to_string())?;

    let root = PathBuf::from(&path);
    if let Ok(mut recents) = state.recent_folders.lock() {
        save_recent_folder(&root, &mut recents);
    }

    let mut g = g;
    let dotnet_target = find_dotnet_target(&g.root);
    let workspace_trusted = dotnet_target
        .as_ref()
        .is_some_and(|_| TrustedWorkspaceStore::load_default().is_trusted(&g.root, "roslyn"));
    let mut roslyn_cache_hit = false;

    if workspace_trusted {
        if let Some(ref target) = dotnet_target {
            let key = roslyn_cache_key(target, &g.files);
            if !force_roslyn_refresh {
                if let Some(cached) = load_roslyn_cache(&g.root, key) {
                    merge_roslyn_edges(&mut g, &cached);
                    roslyn_cache_hit = true;
                    let edge_rows = collect_persisted_edge_rows(&g);
                    if let Err(err) = persist_edge_rows(&g.root, &edge_rows, &state.sqlite_cache) {
                        eprintln!("Failed to persist cached Roslyn edges: {err}");
                    }
                }
            }
        }
    }

    let file_count = g.files.len();
    let edge_count: usize = g.imports.values().map(|v| v.len()).sum();
    let duration_ms = g.index_duration_ms;
    let from_cache = g.from_cache;
    let initial_focus_id = g
        .files
        .iter()
        .max_by_key(|f| {
            let imp = g.imports.get(&f.id).map_or(0, |v| v.len());
            let used = g.used_by.get(&f.id).map_or(0, |v| v.len());
            imp + used
        })
        .map(|f| f.id);

    let canon_root = g.root.clone();
    let cs_pairs_snapshot: Vec<(String, u64)> = if dotnet_target.is_some() && !roslyn_cache_hit {
        g.files
            .iter()
            .filter(|f| f.language == "csharp")
            .map(|f| (f.rel_path.clone(), f.mtime_ms))
            .collect()
    } else {
        Vec::new()
    };

    let mut graph_guard = state
        .graph
        .write()
        .map_err(|_| "graph lock poisoned".to_string())?;
    let mut watcher_guard = state
        .watcher
        .lock()
        .map_err(|_| "watcher lock poisoned".to_string())?;
    *graph_guard = g;
    *watcher_guard = new_watcher;
    drop(watcher_guard);
    drop(graph_guard);
    let queued_events = drain_pending_watcher_events(&pending_watcher_events)?;
    drop(indexer_guard);
    drop(publish_guard);
    process_event(queued_events);

    if let Some(target) = dotnet_target {
        if !workspace_trusted {
            let _ = app.emit(
                "roslyn-status",
                RoslynStatusPayload {
                    status: "untrusted".into(),
                    message: "Roslyn disabled (click to trust workspace)".into(),
                    edge_count,
                },
            );
        } else if roslyn_cache_hit {
            let _ = app.emit(
                "roslyn-status",
                RoslynStatusPayload {
                    status: "ready".into(),
                    message: format!("Roslyn cached ({edge_count} edges)"),
                    edge_count,
                },
            );
        } else {
            let target_name = target
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("solution")
                .to_string();
            let _ = app.emit(
                "roslyn-status",
                RoslynStatusPayload {
                    status: "running".into(),
                    message: format!("Roslyn analyzing {target_name}..."),
                    edge_count,
                },
            );

            let app_bg = app.clone();
            let gen_arc = Arc::clone(&state.workspace_gen);
            let sqlite_cache = Arc::clone(&state.sqlite_cache);
            tauri::async_runtime::spawn_blocking(move || {
                let key = roslyn_cache_key_from_pairs(&target, &cs_pairs_snapshot);
                let cancel_check = || gen_arc.load(Ordering::SeqCst) != current_gen;
                match run_roslyn_sidecar_with_cancel(&target, &canon_root, cancel_check) {
                    Ok(output) => {
                        if gen_arc.load(Ordering::SeqCst) != current_gen {
                            return;
                        }
                        save_roslyn_cache(&canon_root, key, &output);
                        let (new_edge_count, edge_rows) = {
                            let st = app_bg.state::<AppState>();
                            let Ok(mut guard) = st.graph.write() else {
                                return;
                            };
                            if gen_arc.load(Ordering::SeqCst) != current_gen {
                                return;
                            }
                            let new_edge_count = merge_roslyn_edges(&mut guard, &output);
                            let rows = collect_persisted_edge_rows(&guard);
                            (new_edge_count, rows)
                        };
                        if let Err(err) = persist_edge_rows(&canon_root, &edge_rows, &sqlite_cache) {
                            eprintln!("Failed to persist Roslyn edges: {err}");
                        }
                        let _ = app_bg.emit(
                            "graph-enriched",
                            GraphEnrichedPayload {
                                edge_count: new_edge_count,
                                from_cache: false,
                            },
                        );
                        let _ = app_bg.emit(
                            "roslyn-status",
                            RoslynStatusPayload {
                                status: "ready".into(),
                                message: format!("Roslyn ready ({new_edge_count} edges)"),
                                edge_count: new_edge_count,
                            },
                        );
                    }
                    Err(err) => {
                        if gen_arc.load(Ordering::SeqCst) != current_gen {
                            return;
                        }
                        let _ = app_bg.emit(
                            "roslyn-status",
                            RoslynStatusPayload {
                                status: "unavailable".into(),
                                message: format!("Tree-sitter fallback ({err})"),
                                edge_count,
                            },
                        );
                    }
                }
            });
        }
    } else {
        let _ = app.emit(
            "roslyn-status",
            RoslynStatusPayload {
                status: "none".into(),
                message: String::new(),
                edge_count,
            },
        );
    }

    Ok(WorkspaceSummaryPayload {
        root: path,
        file_count,
        edge_count,
        duration_ms,
        from_cache,
        initial_focus_id,
    })
}

#[tauri::command]
fn get_node_neighbors(
    file_id: FileId,
    state: State<AppState>,
) -> Result<NodeNeighborsPayload, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
    let f = guard
        .files
        .get(file_id)
        .ok_or_else(|| format!("Invalid file_id: {file_id}"))?;

    let imports = guard
        .imports
        .get(&file_id)
        .map(|edges| {
            edges
                .iter()
                .take(24)
                .filter_map(|e| {
                    guard.files.get(e.to_file).map(|target| NeighborEdgePayload {
                        node: to_file_payload(&guard, target),
                        symbol_hint: e.symbol_hint.clone(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let used_by = guard
        .used_by
        .get(&file_id)
        .map(|edges| {
            edges
                .iter()
                .take(24)
                .filter_map(|e| {
                    guard
                        .files
                        .get(e.from_file)
                        .map(|caller| NeighborEdgePayload {
                            node: to_file_payload(&guard, caller),
                            symbol_hint: e.symbol_hint.clone(),
                        })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(NodeNeighborsPayload {
        node: to_file_payload(&guard, f),
        imports,
        used_by,
    })
}

#[tauri::command]
fn get_file_id_by_path_cmd(rel_path: String, state: State<AppState>) -> Option<FileId> {
    state
        .graph
        .read()
        .ok()
        .and_then(|graph| graph.file_by_rel_path(&rel_path))
}

#[tauri::command]
async fn search_graph(
    query: String,
    limit: usize,
    state: State<'_, AppState>,
) -> Result<Vec<SearchHitPayload>, String> {
    let graph = Arc::clone(&state.graph);
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(guard) = graph.read() else {
            return Ok(Vec::new());
        };
        Ok(guard
            .search(&query, limit)
            .into_iter()
            .map(|h| SearchHitPayload {
                file_id: h.file_id,
                rel_path: h.rel_path,
                symbol: h.symbol.as_ref().map(SymbolPayload::from),
            })
            .collect())
    })
    .await
    .map_err(|e| format!("search task failed: {e}"))?
}

#[tauri::command]
async fn read_file_content(
    file_id: FileId,
    state: State<'_, AppState>,
) -> Result<FileContentPayload, String> {
    const MAX_PREVIEW_BYTES: usize = 2 * 1024 * 1024;
    let (root, abs_path, rel_path, language) = {
        let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
        let f = guard
            .files
            .get(file_id)
            .ok_or_else(|| format!("Invalid file_id: {file_id}"))?;
        (
            guard.root.clone(),
            f.abs_path.clone(),
            f.rel_path.clone(),
            f.language.clone(),
        )
    };
    tauri::async_runtime::spawn_blocking(move || {
        let (mut content, truncated) =
            app_paths::read_confined_file_capped(&root, &abs_path, MAX_PREVIEW_BYTES)
                .map_err(|e| format!("Failed to read {rel_path}: {e}"))?;
        if truncated {
            content.push_str("\n\n// [Truncated at 2 MB preview limit]");
        }
        Ok(FileContentPayload {
            file_id,
            rel_path,
            language,
            content,
        })
    })
    .await
    .map_err(|e| format!("read task failed: {e}"))?
}

#[tauri::command]
fn get_bridge_state(state: State<AppState>) -> BridgeStatePayload {
    let meta_path = state
        .bridge_meta_path
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let status = state
        .bridge_status
        .lock()
        .map(|g| g.clone())
        .unwrap_or(BridgeStatusPayload {
            connected: false,
            reason: Some("Initializing".to_string()),
        });
    BridgeStatePayload { meta_path, status }
}

#[tauri::command]
async fn compute_impact_cmd(
    file_id: FileId,
    max_depth: usize,
    max_nodes: usize,
    state: State<'_, AppState>,
) -> Result<ImpactPayload, String> {
    let graph = Arc::clone(&state.graph);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = graph.read().map_err(|_| "graph lock poisoned")?;
        let res = guard
            .compute_impact(file_id, max_depth, max_nodes)
            .ok_or_else(|| format!("Invalid file_id: {file_id}"))?;
        let target = to_file_payload(&guard, &guard.files[res.target_id]);
        let nodes = res
            .nodes
            .into_iter()
            .filter_map(|n| {
                guard.files.get(n.file_id).map(|f| ImpactNodePayload {
                    node: to_file_payload(&guard, f),
                    depth: n.depth,
                })
            })
            .collect();
        let edges = res
            .edges
            .into_iter()
            .map(|e| ImpactEdgePayload {
                from_file: e.from_file,
                to_file: e.to_file,
                symbol_hint: e.symbol_hint,
            })
            .collect();
        let by_folder = res
            .by_folder
            .into_iter()
            .map(|(folder, count)| FolderCountPayload { folder, count })
            .collect();
        Ok(ImpactPayload {
            target,
            nodes,
            edges,
            total_affected: res.total_affected,
            by_folder,
        })
    })
    .await
    .map_err(|e| format!("impact task failed: {e}"))?
}

#[tauri::command]
async fn find_shortest_path_cmd(
    from_id: FileId,
    to_id: FileId,
    state: State<'_, AppState>,
) -> Result<Option<ShortestPathPayload>, String> {
    let graph = Arc::clone(&state.graph);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = graph.read().map_err(|_| "graph lock poisoned")?;
        let Some(res) = guard.find_shortest_path(from_id, to_id) else {
            return Ok(None);
        };
        let nodes = res
            .node_ids
            .into_iter()
            .filter_map(|id| guard.files.get(id).map(|f| to_file_payload(&guard, f)))
            .collect();
        let edges = res
            .edges
            .into_iter()
            .map(|e| ImpactEdgePayload {
                from_file: e.from_file,
                to_file: e.to_file,
                symbol_hint: e.symbol_hint,
            })
            .collect();
        Ok(Some(ShortestPathPayload { nodes, edges }))
    })
    .await
    .map_err(|e| format!("shortest path task failed: {e}"))?
}

#[tauri::command]
async fn get_full_graph_cmd(state: State<'_, AppState>) -> Result<FullGraphPayload, String> {
    let graph = Arc::clone(&state.graph);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = graph.read().map_err(|_| "graph lock poisoned")?;
        let nodes = guard
            .files
            .iter()
            .map(|f| to_file_payload(&guard, f))
            .collect();
        let total_symbols = guard.files.iter().map(|f| f.symbols.len()).sum();
        let cycle_groups = guard.cached_cycle_groups().to_vec();
        let edges = guard
            .imports
            .values()
            .flatten()
            .map(|e| ImpactEdgePayload {
                from_file: e.from_file,
                to_file: e.to_file,
                symbol_hint: e.symbol_hint.clone(),
            })
            .collect();
        Ok(FullGraphPayload {
            nodes,
            edges,
            total_symbols,
            cycle_groups,
        })
    })
    .await
    .map_err(|e| format!("full graph task failed: {e}"))?
}

#[tauri::command]
async fn find_symbol_references_cmd(
    file_id: FileId,
    symbol_name: String,
    state: State<'_, AppState>,
) -> Result<Vec<SymbolRefPayload>, String> {
    let graph = Arc::clone(&state.graph);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = graph.read().map_err(|_| "graph lock poisoned")?;
        let refs = guard.find_symbol_references(file_id, &symbol_name, 50);
        Ok(refs
            .into_iter()
            .map(|r| SymbolRefPayload {
                file_id: r.file_id,
                rel_path: r.rel_path,
                line: r.line,
                snippet: r.snippet,
            })
            .collect())
    })
    .await
    .map_err(|e| format!("symbol refs task failed: {e}"))?
}

#[tauri::command]
fn open_in_editor_cmd(
    file_id: FileId,
    line: Option<usize>,
    state: State<AppState>,
) -> Result<(), String> {
    let (root, raw_abs) = {
        let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
        let f = guard
            .files
            .get(file_id)
            .ok_or_else(|| format!("Invalid file_id: {file_id}"))?;
        (guard.root.clone(), f.abs_path.clone())
    };
    let abs_path = resolve_confined_editor_path(&root, &raw_abs)?;

    let target = if let Some(ln) = line {
        format!("{}:{ln}", abs_path.display())
    } else {
        abs_path.display().to_string()
    };

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        if let Some(code_exe) = find_vscode_exe() {
            let res = std::process::Command::new(code_exe)
                .args(["-g", &target])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
            if res.is_ok() {
                return Ok(());
            }
        }
        std::process::Command::new("explorer")
            .arg(build_explorer_select_arg(&abs_path))
            .spawn()
            .map_err(|e| format!("Failed to open file: {e}"))?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::process::Command::new("code")
            .args(["-g", &target])
            .spawn();
    }
    Ok(())
}

#[tauri::command]
fn set_bridge_path(path: String, state: State<AppState>) -> Result<(), String> {
    let valid_path = validate_bridge_meta_path(&path)?;
    let trimmed = valid_path.to_string_lossy().into_owned();
    if let Ok(mut guard) = state.bridge_meta_path.lock() {
        *guard = trimmed.clone();
    }
    state
        .bridge_path_tx
        .send(valid_path)
        .map_err(|e| format!("bridge channel closed: {e}"))
}

#[tauri::command]
fn trust_workspace_roslyn_cmd(
    path: String,
    app: tauri::AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let requested = fs::canonicalize(Path::new(&path))
        .map_err(|e| format!("Invalid workspace path: {e}"))?;
    {
        let active = state
            .active_root
            .lock()
            .map_err(|_| "active root lock poisoned")?;
        if active.as_ref() != Some(&requested) {
            return Err("Workspace path does not match active workspace".to_string());
        }
    }
    let mut store = TrustedWorkspaceStore::load_default();
    store.trust_workspace(&requested, "roslyn")?;

    let (dotnet_target, cs_pairs_snapshot, edge_count) = {
        let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
        let target = find_dotnet_target(&guard.root);
        let edge_count = guard.imports.values().map(|v| v.len()).sum();
        let pairs: Vec<(String, u64)> = guard
            .files
            .iter()
            .filter(|f| f.language == "csharp")
            .map(|f| (f.rel_path.clone(), f.mtime_ms))
            .collect();
        (target, pairs, edge_count)
    };

    let Some(target) = dotnet_target else {
        return Ok(());
    };

    let current_gen = state.workspace_gen.load(Ordering::SeqCst);
    let target_name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("solution")
        .to_string();
    let _ = app.emit(
        "roslyn-status",
        RoslynStatusPayload {
            status: "running".into(),
            message: format!("Roslyn analyzing {target_name}..."),
            edge_count,
        },
    );
    let app_bg = app.clone();
    let gen_arc = Arc::clone(&state.workspace_gen);
    let sqlite_cache = Arc::clone(&state.sqlite_cache);
    let canon_root = requested;
    tauri::async_runtime::spawn_blocking(move || {
        let key = roslyn_cache_key_from_pairs(&target, &cs_pairs_snapshot);
        let output = if let Some(cached) = load_roslyn_cache(&canon_root, key) {
            Ok((cached, true))
        } else {
            run_roslyn_sidecar_with_cancel(&target, &canon_root, || {
                gen_arc.load(Ordering::SeqCst) != current_gen
            })
            .map(|out| (out, false))
        };
        match output {
            Ok((out, from_cache)) => {
                if gen_arc.load(Ordering::SeqCst) != current_gen {
                    return;
                }
                if !from_cache {
                    save_roslyn_cache(&canon_root, key, &out);
                }
                let (new_edge_count, edge_rows) = {
                    let st = app_bg.state::<AppState>();
                    let Ok(mut guard) = st.graph.write() else {
                        return;
                    };
                    if gen_arc.load(Ordering::SeqCst) != current_gen {
                        return;
                    }
                    let count = merge_roslyn_edges(&mut guard, &out);
                    let rows = collect_persisted_edge_rows(&guard);
                    (count, rows)
                };
                if let Err(err) = persist_edge_rows(&canon_root, &edge_rows, &sqlite_cache) {
                    eprintln!("Failed to persist Roslyn edges: {err}");
                }
                let _ = app_bg.emit(
                    "graph-enriched",
                    GraphEnrichedPayload {
                        edge_count: new_edge_count,
                        from_cache,
                    },
                );
                let _ = app_bg.emit(
                    "roslyn-status",
                    RoslynStatusPayload {
                        status: "ready".into(),
                        message: format!("Roslyn ready ({new_edge_count} edges)"),
                        edge_count: new_edge_count,
                    },
                );
            }
            Err(err) => {
                if gen_arc.load(Ordering::SeqCst) != current_gen {
                    return;
                }
                let _ = app_bg.emit(
                    "roslyn-status",
                    RoslynStatusPayload {
                        status: "unavailable".into(),
                        message: format!("Tree-sitter fallback ({err})"),
                        edge_count,
                    },
                );
            }
        }
    });
    Ok(())
}

#[tauri::command]
async fn get_workspace_tree_cmd(
    expanded_dirs: Vec<String>,
    filter: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<WorkspaceTreeRow>, String> {
    let graph = Arc::clone(&state.graph);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = graph.read().map_err(|_| "graph lock poisoned")?;
        let set: HashSet<String> = expanded_dirs.into_iter().collect();
        Ok(flatten_workspace_tree(&guard, &set, filter.as_deref()))
    })
    .await
    .map_err(|e| format!("workspace tree task failed: {e}"))?
}

#[tauri::command]
async fn get_cluster_graph_cmd(
    depth: Option<usize>,
    state: State<'_, AppState>,
) -> Result<ClusterGraphPayload, String> {
    let graph = Arc::clone(&state.graph);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = graph.read().map_err(|_| "graph lock poisoned")?;
        Ok(build_cluster_graph(&guard, depth.unwrap_or(1)))
    })
    .await
    .map_err(|e| format!("cluster graph task failed: {e}"))?
}

#[tauri::command]
async fn get_macro_layout_bin_cmd(
    depth: Option<usize>,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let graph = Arc::clone(&state.graph);
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        let guard = graph.read().map_err(|_| "graph lock poisoned")?;
        let cg = build_cluster_topology(&guard, depth.unwrap_or(1));
        let mut id_map = std::collections::HashMap::with_capacity(cg.clusters.len());
        let mut nodes_in = Vec::with_capacity(cg.clusters.len());
        for (idx, c) in cg.clusters.iter().enumerate() {
            let cid = idx as u32;
            id_map.insert(c.id.clone(), cid);
            let flags = u32::from(c.cycle_count > 0) | (u32::from(c.god_count > 0) << 1);
            nodes_in.push((cid, 220.0f32, 72.0f32, flags));
        }
        let mut edges_in = Vec::with_capacity(cg.edges.len());
        for e in &cg.edges {
            if let (Some(&u), Some(&v)) = (id_map.get(&e.from_cluster), id_map.get(&e.to_cluster)) {
                edges_in.push((u, v, e.weight as u32, u32::from(e.has_cycle)));
            }
        }
        let (rects, layout_edges) = compute_layered_layout(&nodes_in, &edges_in);
        Ok::<Vec<u8>, String>(encode_binary_graph(&rects, &layout_edges))
    })
    .await
    .map_err(|e| format!("macro layout task failed: {e}"))??;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
async fn get_dsm_matrix_cmd(
    depth: Option<usize>,
    state: State<'_, AppState>,
) -> Result<DsmMatrixPayload, String> {
    let graph = Arc::clone(&state.graph);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = graph.read().map_err(|_| "graph lock poisoned")?;
        Ok(compute_dsm_matrix(&guard, depth.unwrap_or(1)))
    })
    .await
    .map_err(|e| format!("dsm task failed: {e}"))?
}

#[tauri::command]
async fn get_workspace_health_cmd(state: State<'_, AppState>) -> Result<WorkspaceHealthPayload, String> {
    let graph = Arc::clone(&state.graph);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = graph.read().map_err(|_| "graph lock poisoned")?;
        Ok(guard.compute_workspace_health())
    })
    .await
    .map_err(|e| format!("health audit task failed: {e}"))?
}

#[tauri::command]
fn get_mcp_config_snippet_cmd(state: State<AppState>) -> Result<String, String> {
    let root = state
        .graph
        .read()
        .map_err(|_| "graph lock poisoned")?
        .root
        .to_string_lossy()
        .to_string();
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "code-mindmap.exe".to_string());
    let snippet = serde_json::json!({
        "mcpServers": {
            "code-mindmap": {
                "command": exe,
                "args": ["--mcp", root]
            }
        }
    });
    serde_json::to_string_pretty(&snippet).map_err(|e| e.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--mcp") {
        let ws = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        if let Err(err) = mcp::run_mcp_stdio(&ws) {
            eprintln!("MCP server error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let meta_path = default_ale_meta_path();
    let (path_tx, path_rx) = unbounded();
    let app_state = AppState {
        graph: Arc::new(RwLock::new(CodeGraph::default())),
        recent_folders: Mutex::new(load_recent_folders()),
        bridge_path_tx: path_tx,
        bridge_meta_path: Mutex::new(meta_path.to_string_lossy().into_owned()),
        bridge_status: Mutex::new(BridgeStatusPayload {
            connected: false,
            reason: Some("Connecting...".to_string()),
        }),
        workspace_gen: Arc::new(AtomicU64::new(0)),
        workspace_publish_lock: Mutex::new(()),
        indexer_lock: Arc::new(Mutex::new(())),
        active_root: Mutex::new(None),
        watcher: Mutex::new(None),
        sqlite_cache: Arc::new(Mutex::new(None)),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(app_state)
        .setup(move |app| {
            let handle = app.handle().clone();
            spawn_bridge_thread(meta_path, path_rx, move |msg| match msg {
                BridgeMsg::Status(st) => {
                    if let Ok(mut guard) = handle.state::<AppState>().bridge_status.lock() {
                        *guard = st.clone();
                    }
                    let _ = handle.emit("ale-bridge-status", st);
                }
                BridgeMsg::Event(ev) => {
                    let file_id = handle
                        .state::<AppState>()
                        .graph
                        .read()
                        .ok()
                        .and_then(|g| g.file_by_rel_path(&ev.rel_path));
                    let _ = handle.emit("ale-live-event", LiveEventWithId { file_id, event: ev });
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pick_folder,
            save_markdown_cmd,
            get_recent_folders,
            index_workspace_cmd,
            refresh_workspace_cmd,
            get_node_neighbors,
            get_file_id_by_path_cmd,
            search_graph,
            read_file_content,
            get_bridge_state,
            set_bridge_path,
            compute_impact_cmd,
            find_shortest_path_cmd,
            get_full_graph_cmd,
            find_symbol_references_cmd,
            open_in_editor_cmd,
            get_workspace_tree_cmd,
            get_cluster_graph_cmd,
            get_macro_layout_bin_cmd,
            get_dsm_matrix_cmd,
            get_workspace_health_cmd,
            get_mcp_config_snippet_cmd,
            trust_workspace_roslyn_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Code MindMap");
}

#[cfg(target_os = "windows")]
fn find_vscode_exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join("Programs").join("Microsoft VS Code").join("Code.exe"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(pf).join("Microsoft VS Code").join("Code.exe"));
    }
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        candidates.push(PathBuf::from(pf86).join("Microsoft VS Code").join("Code.exe"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn resolve_confined_editor_path(root: &Path, candidate: &Path) -> Result<PathBuf, String> {
    let canon_root = fs::canonicalize(root).map_err(|e| format!("Invalid workspace root: {e}"))?;
    let canon_file = fs::canonicalize(candidate).map_err(|e| format!("Invalid target path: {e}"))?;
    if !canon_file.starts_with(&canon_root) || !canon_file.is_file() {
        return Err("Target file escapes workspace boundary".to_string());
    }
    let s = canon_file.to_string_lossy();
    if s.contains(['\r', '\n', '\0']) || s.starts_with('-') {
        return Err("Unsafe characters in target path".to_string());
    }
    Ok(canon_file)
}

fn build_explorer_select_arg(path: &Path) -> String {
    format!("/select,{}", path.display())
}

fn validate_bridge_meta_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Bridge path cannot be empty".to_string());
    }
    let path = PathBuf::from(trimmed);
    let is_json = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if !is_json {
        return Err("Bridge metadata must be a .json file".to_string());
    }
    let canon = fs::canonicalize(&path).map_err(|e| format!("Bridge file not accessible: {e}"))?;
    let meta = fs::metadata(&canon).map_err(|e| format!("Bridge metadata error: {e}"))?;
    if !meta.is_file() || meta.len() > 16 * 1024 {
        return Err("Bridge metadata must be a regular file <= 16 KB".to_string());
    }
    Ok(canon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p1_open_in_editor_rejects_symlink_escape_and_uses_explorer_select_args() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repo");
        let outside = tmp.path().join("secret.txt");
        fs::create_dir_all(&root).unwrap();
        fs::write(&outside, b"secret").unwrap();
        let canon_root = fs::canonicalize(&root).unwrap();
        let canon_outside = fs::canonicalize(&outside).unwrap();
        assert!(resolve_confined_editor_path(&canon_root, &canon_outside).is_err());

        let inside = root.join("main.rs");
        fs::write(&inside, b"fn main() {}").unwrap();
        let canon_inside = fs::canonicalize(&inside).unwrap();
        let ok = resolve_confined_editor_path(&canon_root, &canon_inside).unwrap();
        let arg = build_explorer_select_arg(&ok);
        assert!(arg.starts_with("/select,"), "got {arg}");
    }

    #[test]
    fn p1_set_bridge_path_rejects_non_json_or_missing_file() {
        let tmp = tempfile::tempdir().unwrap();
        let txt = tmp.path().join("not-json.txt");
        fs::write(&txt, b"{}").unwrap();
        assert!(validate_bridge_meta_path(txt.to_str().unwrap()).is_err());
        assert!(validate_bridge_meta_path(tmp.path().join("missing.json").to_str().unwrap()).is_err());
    }

    #[test]
    fn p3_watcher_pending_events_drain_before_releasing_publish_guard() {
        let pending = Mutex::new(Some(vec![LiveFileEvent {
            rel_path: "a.ts".into(),
            action: "edit".into(),
            agent_id: None,
            provider: None,
            ts: 1,
        }]));
        let drained = drain_pending_watcher_events(&pending).unwrap();
        assert_eq!(drained.len(), 1);
        assert!(pending.lock().unwrap().is_none());
    }
}
