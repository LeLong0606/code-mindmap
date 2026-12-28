#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod graph;
mod indexer;
mod license;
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
    build_cluster_graph, compute_dsm_matrix, compute_layered_layout, encode_binary_graph,
    flatten_workspace_tree, model::WorkspaceHealthPayload, ClusterGraphPayload, CodeGraph,
    DsmMatrixPayload, FileId, FileNode, SymbolNode, WorkspaceTreeRow,
};
use license::{
    current_machine_hwid, evaluate_license_gate, now_unix_secs, verify_license_token,
    LicenseStatus, EMBEDDED_PUBLIC_KEY_BYTES,
};
use storage::sqlite::SqliteIndexStore;
use indexer::roslyn::{
    find_dotnet_target, load_roslyn_cache, merge_roslyn_edges, roslyn_cache_key,
    run_roslyn_sidecar, save_roslyn_cache,
};
use indexer::watcher::{start_workspace_watcher, WorkspaceWatcher};
use indexer::IndexProgress;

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
    license: Mutex<Option<license::LicenseStatus>>,
}

fn handle_workspace_fs_events(
    app: &tauri::AppHandle,
    graph: &Arc<RwLock<CodeGraph>>,
    generation: &Arc<AtomicU64>,
    current_gen: u64,
    update_root: &Path,
    event_root: &str,
    events: Vec<LiveFileEvent>,
) {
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
    for event in events.into_iter().rev() {
        let changed_path = event.rel_path;
        if !seen_paths.insert(changed_path.clone()) {
            continue;
        }
        if event.action == "edit" {
            let result = graph
                .write()
                .map_err(|_| "graph lock poisoned".to_string())
                .and_then(|mut graph| {
                    if generation.load(Ordering::SeqCst) != current_gen {
                        return Ok(true);
                    }
                    indexer::try_update_file_without_graph_changes(
                        update_root,
                        &changed_path,
                        &mut graph,
                    )
                });
            match result {
                Ok(true) => continue,
                Ok(false) => {}
                Err(err) => eprintln!("Incremental update for {changed_path} failed: {err}"),
            }
        }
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
    std::env::temp_dir().join("code-mindmap-recent.json")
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

fn persist_graph_edges(graph: &CodeGraph) -> Result<(), String> {
    let rows = graph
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
        .collect::<Vec<_>>();
    let db_path = SqliteIndexStore::db_path_for_root(&graph.root);
    SqliteIndexStore::open(&db_path)?.replace_edges(&rows)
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
    let force_roslyn_refresh = changed_paths.iter().any(|changed_path| {
        Path::new(changed_path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("cs"))
    });

    let pending_watcher_events = Arc::new(Mutex::new(Some(Vec::<LiveFileEvent>::new())));
    let app_watch = app.clone();
    let update_root = requested_root.clone();
    let event_root = path.clone();
    let graph_for_watch = Arc::clone(&state.graph);
    let generation_for_watch = Arc::clone(&state.workspace_gen);
    let process_event: Arc<dyn Fn(Vec<LiveFileEvent>) + Send + Sync> = {
        let app_watch = app_watch.clone();
        let graph_for_watch = Arc::clone(&graph_for_watch);
        let generation_for_watch = Arc::clone(&generation_for_watch);
        let update_root = update_root.clone();
        let event_root = event_root.clone();
        Arc::new(move |events| {
            handle_workspace_fs_events(
                &app_watch,
                &graph_for_watch,
                &generation_for_watch,
                current_gen,
                &update_root,
                &event_root,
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
            pending_events.extend(events);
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
    let mut roslyn_cache_hit = false;

    if let Some(ref target) = dotnet_target {
        let key = roslyn_cache_key(target, &g.files);
        if !force_roslyn_refresh {
            if let Some(cached) = load_roslyn_cache(&g.root, key) {
                merge_roslyn_edges(&mut g, &cached);
                roslyn_cache_hit = true;
                if let Err(err) = persist_graph_edges(&g) {
                    eprintln!("Failed to persist cached Roslyn edges: {err}");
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
    let files_snapshot = if dotnet_target.is_some() && !roslyn_cache_hit {
        g.files.clone()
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
    drop(indexer_guard);
    drop(publish_guard);

    let queued_events = pending_watcher_events
        .lock()
        .map_err(|_| "pending watcher event lock poisoned".to_string())?
        .take()
        .unwrap_or_default();
    process_event(queued_events);

    if let Some(target) = dotnet_target {
        if roslyn_cache_hit {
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
            tauri::async_runtime::spawn_blocking(move || {
                let key = roslyn_cache_key(&target, &files_snapshot);
                match run_roslyn_sidecar(&target, &canon_root) {
                    Ok(output) => {
                        if gen_arc.load(Ordering::SeqCst) != current_gen {
                            return;
                        }
                        save_roslyn_cache(&canon_root, key, &output);
                        let new_edge_count = {
                            let st = app_bg.state::<AppState>();
                            let Ok(mut guard) = st.graph.write() else {
                                return;
                            };
                            if gen_arc.load(Ordering::SeqCst) != current_gen {
                                return;
                            }
                            let new_edge_count = merge_roslyn_edges(&mut guard, &output);
                            if let Err(err) = persist_graph_edges(&guard) {
                                eprintln!("Failed to persist Roslyn edges: {err}");
                            }
                            new_edge_count
                        };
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
fn search_graph(query: String, limit: usize, state: State<AppState>) -> Vec<SearchHitPayload> {
    let Ok(guard) = state.graph.read() else {
        return Vec::new();
    };
    guard
        .search(&query, limit)
        .into_iter()
        .map(|h| SearchHitPayload {
            file_id: h.file_id,
            rel_path: h.rel_path,
            symbol: h.symbol.as_ref().map(SymbolPayload::from),
        })
        .collect()
}

#[tauri::command]
fn read_file_content(
    file_id: FileId,
    state: State<AppState>,
) -> Result<FileContentPayload, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
    let f = guard
        .files
        .get(file_id)
        .ok_or_else(|| format!("Invalid file_id: {file_id}"))?;
    let content = fs::read_to_string(&f.abs_path)
        .map_err(|e| format!("Failed to read {}: {e}", f.rel_path))?;
    Ok(FileContentPayload {
        file_id: f.id,
        rel_path: f.rel_path.clone(),
        language: f.language.clone(),
        content,
    })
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
fn compute_impact_cmd(
    file_id: FileId,
    max_depth: usize,
    max_nodes: usize,
    state: State<AppState>,
) -> Result<ImpactPayload, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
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
}

#[tauri::command]
fn find_shortest_path_cmd(
    from_id: FileId,
    to_id: FileId,
    state: State<AppState>,
) -> Result<Option<ShortestPathPayload>, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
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
}

#[tauri::command]
fn get_full_graph_cmd(state: State<AppState>) -> Result<FullGraphPayload, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
    let nodes = guard
        .files
        .iter()
        .map(|f| to_file_payload(&guard, f))
        .collect();
    let total_symbols = guard.files.iter().map(|f| f.symbols.len()).sum();
    let cycle_groups = guard.find_cycle_groups();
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
}

#[tauri::command]
fn find_symbol_references_cmd(
    file_id: FileId,
    symbol_name: String,
    state: State<AppState>,
) -> Result<Vec<SymbolRefPayload>, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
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
}

#[tauri::command]
fn open_in_editor_cmd(
    file_id: FileId,
    line: Option<usize>,
    state: State<AppState>,
) -> Result<(), String> {
    let abs_path = {
        let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
        let f = guard
            .files
            .get(file_id)
            .ok_or_else(|| format!("Invalid file_id: {file_id}"))?;
        f.abs_path.clone()
    };

    let target = if let Some(ln) = line {
        format!("{}:{ln}", abs_path.display())
    } else {
        abs_path.display().to_string()
    };

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let res = std::process::Command::new("code.cmd")
            .args(["-g", &target])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        if res.is_ok() {
            return Ok(());
        }
        std::process::Command::new("explorer")
            .arg(abs_path.as_os_str())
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
    let trimmed = path.trim().to_string();
    if let Ok(mut guard) = state.bridge_meta_path.lock() {
        *guard = trimmed.clone();
    }
    state
        .bridge_path_tx
        .send(PathBuf::from(trimmed))
        .map_err(|e| format!("bridge channel closed: {e}"))
}

#[tauri::command]
fn get_workspace_tree_cmd(
    expanded_dirs: Vec<String>,
    filter: Option<String>,
    state: State<AppState>,
) -> Result<Vec<WorkspaceTreeRow>, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
    let set: HashSet<String> = expanded_dirs.into_iter().collect();
    Ok(flatten_workspace_tree(&guard, &set, filter.as_deref()))
}

#[tauri::command]
fn get_cluster_graph_cmd(
    depth: Option<usize>,
    state: State<AppState>,
) -> Result<ClusterGraphPayload, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
    Ok(build_cluster_graph(&guard, depth.unwrap_or(1)))
}

#[tauri::command]
fn get_macro_layout_bin_cmd(
    depth: Option<usize>,
    state: State<AppState>,
) -> Result<tauri::ipc::Response, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
    let cg = build_cluster_graph(&guard, depth.unwrap_or(1));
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
    let bytes = encode_binary_graph(&rects, &layout_edges);
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn get_dsm_matrix_cmd(
    depth: Option<usize>,
    state: State<AppState>,
) -> Result<DsmMatrixPayload, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
    Ok(compute_dsm_matrix(&guard, depth.unwrap_or(1)))
}

#[tauri::command]
fn get_license_status_cmd(state: State<AppState>) -> LicenseStatus {
    let file_count = state.graph.read().map(|g| g.files.len()).unwrap_or(0);
    let active = state.license.lock().ok().and_then(|g| g.clone());
    evaluate_license_gate(active.as_ref(), file_count)
}

#[tauri::command]
fn activate_license_key_cmd(token: String, state: State<AppState>) -> Result<LicenseStatus, String> {
    let hwid = current_machine_hwid();
    let app_ver = env!("CARGO_PKG_VERSION");
    let status = verify_license_token(
        &token,
        &EMBEDDED_PUBLIC_KEY_BYTES,
        Some(&hwid),
        app_ver,
        now_unix_secs(),
    )
    .map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.license.lock() {
        *guard = Some(status.clone());
    }
    Ok(status)
}

#[tauri::command]
fn get_workspace_health_cmd(state: State<AppState>) -> Result<WorkspaceHealthPayload, String> {
    let guard = state.graph.read().map_err(|_| "graph lock poisoned")?;
    Ok(guard.compute_workspace_health())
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
        license: Mutex::new(None),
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
            get_license_status_cmd,
            activate_license_key_cmd,
            get_workspace_health_cmd,
            get_mcp_config_snippet_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Code MindMap");
}
