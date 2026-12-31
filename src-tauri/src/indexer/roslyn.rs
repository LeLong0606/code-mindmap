use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::app_paths;
use crate::graph::{CodeGraph, EdgeKind, FileId, FileNode, RefEdge};

const MAX_ROSLYN_STDERR_BYTES: usize = 64 * 1024;
const MAX_ROSLYN_JSON_BYTES: usize = 64 * 1024 * 1024;
const ROSLYN_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoslynEdgeRecord {
    pub from: String,
    pub to: String,
    pub symbol: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoslynGraphOutput {
    pub solution: String,
    pub project_count: usize,
    pub document_count: usize,
    pub edges: Vec<RoslynEdgeRecord>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RoslynCacheFile {
    cache_key: u64,
    output: RoslynGraphOutput,
}

fn fnv1a_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    hash
}

pub fn find_dotnet_target(root: &Path) -> Option<PathBuf> {
    let mut slns = Vec::new();
    let mut csprojs = Vec::new();

    let walker = ignore::WalkBuilder::new(root)
        .max_depth(Some(4))
        .hidden(false)
        .git_ignore(true)
        .build();

    for dent in walker.flatten() {
        if !dent.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let p = dent.path();
        if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
            if ext.eq_ignore_ascii_case("sln") {
                slns.push(p.to_path_buf());
            } else if ext.eq_ignore_ascii_case("csproj") {
                csprojs.push(p.to_path_buf());
            }
        }
    }

    slns.sort();
    if let Some(first) = slns.into_iter().next() {
        return Some(first);
    }
    csprojs.sort();
    csprojs.into_iter().next()
}

pub fn roslyn_cache_key_from_pairs(target: &Path, cs_mtimes: &[(String, u64)]) -> u64 {
    let mut h: u64 = 14695981039346656037;
    h = fnv1a_bytes(h, target.to_string_lossy().as_bytes());
    if let Ok(meta) = fs::metadata(target) {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        h = fnv1a_bytes(h, &mtime.to_le_bytes());
    }
    for (rel_path, mtime_ms) in cs_mtimes {
        h = fnv1a_bytes(h, rel_path.as_bytes());
        h = fnv1a_bytes(h, &mtime_ms.to_le_bytes());
    }
    h
}

pub fn roslyn_cache_key(target: &Path, files: &[FileNode]) -> u64 {
    let pairs: Vec<(String, u64)> = files
        .iter()
        .filter(|f| f.language == "csharp")
        .map(|f| (f.rel_path.clone(), f.mtime_ms))
        .collect();
    roslyn_cache_key_from_pairs(target, &pairs)
}

fn roslyn_cache_path(root: &Path) -> PathBuf {
    let h = app_paths::sha256_hex(root.to_string_lossy().as_bytes());
    app_paths::app_private_cache_dir().join(format!("{h}.roslyn.json"))
}

pub fn load_roslyn_cache(root: &Path, expected_key: u64) -> Option<RoslynGraphOutput> {
    let file = File::open(roslyn_cache_path(root)).ok()?;
    let mut bytes = Vec::new();
    BufReader::new(file)
        .take((MAX_ROSLYN_JSON_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_ROSLYN_JSON_BYTES {
        return None;
    }
    let cached: RoslynCacheFile = serde_json::from_slice(&bytes).ok()?;
    if cached.cache_key == expected_key {
        Some(cached.output)
    } else {
        None
    }
}

pub fn save_roslyn_cache(root: &Path, cache_key: u64, output: &RoslynGraphOutput) {
    let path = roslyn_cache_path(root);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let payload = RoslynCacheFile {
        cache_key,
        output: output.clone(),
    };
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        let _ = fs::write(path, bytes);
    }
}

pub fn find_sidecar_invocation(target: &Path, root: &Path, out_json: &Path) -> Option<Command> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let allow_dev = cfg!(debug_assertions);
    let mut candidate_dirs = Vec::new();
    if let Some(dir) = exe_dir.as_ref() {
        candidate_dirs.push(dir.clone());
        let mut cur = dir.parent();
        for _ in 0..4 {
            if let Some(parent) = cur {
                candidate_dirs.push(parent.to_path_buf());
                cur = parent.parent();
            } else {
                break;
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidate_dirs.push(cwd.clone());
        if let Some(parent) = cwd.parent() {
            candidate_dirs.push(parent.to_path_buf());
        }
    }
    resolve_sidecar_from_dirs(&candidate_dirs, allow_dev, target, root, out_json)
}

pub fn resolve_sidecar_from_dirs(
    candidate_dirs: &[PathBuf],
    allow_dev_fallbacks: bool,
    target: &Path,
    root: &Path,
    out_json: &Path,
) -> Option<Command> {
    let search_dirs = if allow_dev_fallbacks {
        candidate_dirs
    } else {
        // Release builds only trust the installation directory next to current_exe()
        &candidate_dirs[..candidate_dirs.len().min(1)]
    };

    #[cfg(target_os = "windows")]
    let exe_name = "roslyn-graph.exe";
    #[cfg(not(target_os = "windows"))]
    let exe_name = "roslyn-graph";

    // Check prebuilt exe/dll locations first
    for base in search_dirs {
        let direct_exe = base.join(exe_name);
        if direct_exe.is_file() {
            let mut cmd = Command::new(direct_exe);
            cmd.arg(target).arg("--root").arg(root).arg("--out").arg(out_json);
            return Some(cmd);
        }

        if allow_dev_fallbacks {
            for cfg in ["Release", "Debug"] {
                let dll = base
                    .join("tools")
                    .join("roslyn-graph")
                    .join("bin")
                    .join(cfg)
                    .join("net10.0")
                    .join("roslyn-graph.dll");
                if dll.is_file() {
                    let mut cmd = Command::new("dotnet");
                    cmd.arg(dll)
                        .arg(target)
                        .arg("--root")
                        .arg(root)
                        .arg("--out")
                        .arg(out_json);
                    return Some(cmd);
                }
            }
        }
    }

    if allow_dev_fallbacks {
        // Fallback to `dotnet run --project tools/roslyn-graph/roslyn-graph.csproj` (debug/dev only)
        for base in search_dirs {
            let csproj = base
                .join("tools")
                .join("roslyn-graph")
                .join("roslyn-graph.csproj");
            if csproj.is_file() {
                let mut cmd = Command::new("dotnet");
                cmd.arg("run")
                    .arg("--project")
                    .arg(csproj)
                    .arg("--")
                    .arg(target)
                    .arg("--root")
                    .arg(root)
                    .arg("--out")
                    .arg(out_json);
                return Some(cmd);
            }
        }
    }

    None
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TrustedWorkspaceData {
    trusted: HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct TrustedWorkspaceStore {
    path: PathBuf,
    trusted: HashSet<String>,
}

impl TrustedWorkspaceStore {
    pub fn load_default() -> Self {
        Self::load_from_path(app_paths::app_local_data_dir().join("trusted-workspaces.json"))
    }

    pub fn load_from_path(path: PathBuf) -> Self {
        let trusted = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<TrustedWorkspaceData>(&bytes).ok())
            .map(|d| d.trusted)
            .unwrap_or_default();
        Self { path, trusted }
    }

    fn trust_key(canon_root: &Path, analyzer_id: &str) -> String {
        let resolved = fs::canonicalize(canon_root).unwrap_or_else(|_| canon_root.to_path_buf());
        let raw = resolved.to_string_lossy();
        #[cfg(target_os = "windows")]
        let normalized = raw.to_ascii_lowercase();
        #[cfg(not(target_os = "windows"))]
        let normalized = raw.into_owned();
        format!("{analyzer_id}:{}", app_paths::sha256_full_hex(normalized.as_bytes()))
    }

    pub fn is_trusted(&self, canon_root: &Path, analyzer_id: &str) -> bool {
        self.trusted.contains(&Self::trust_key(canon_root, analyzer_id))
    }

    pub fn trust_workspace(&mut self, canon_root: &Path, analyzer_id: &str) -> Result<(), String> {
        self.trusted.insert(Self::trust_key(canon_root, analyzer_id));
        if let Some(parent) = self.path.parent() {
            app_paths::ensure_private_dir(parent);
        }
        let payload = TrustedWorkspaceData {
            trusted: self.trusted.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&payload)
            .map_err(|e| format!("Failed to serialize trust store: {e}"))?;
        fs::write(&self.path, bytes).map_err(|e| format!("Failed to persist trust store: {e}"))
    }
}

pub struct TempOutputGuard {
    pub path: PathBuf,
}

impl TempOutputGuard {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for TempOutputGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn read_capped<R: Read + Send + 'static>(mut reader: R, cap: usize) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader.by_ref().take(cap as u64).read_to_end(&mut buf);
        buf
    })
}

pub fn run_child_with_limits(
    mut cmd: Command,
    timeout: Duration,
    cancel_check: impl Fn() -> bool,
) -> Result<std::process::Output, String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start dotnet/roslyn-graph: {e}"))?;

    let stdout_handle = child.stdout.take().map(|r| read_capped(r, MAX_ROSLYN_STDERR_BYTES));
    let stderr_handle = child.stderr.take().map(|r| read_capped(r, MAX_ROSLYN_STDERR_BYTES));

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if cancel_check() {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Roslyn analysis cancelled".to_string());
                }
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("Roslyn analysis timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("Failed waiting for roslyn-graph: {e}"));
            }
        }
    };

    let stdout = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

#[allow(dead_code)]
pub fn run_roslyn_sidecar(target: &Path, root: &Path) -> Result<RoslynGraphOutput, String> {
    run_roslyn_sidecar_with_cancel(target, root, || false)
}

pub fn run_roslyn_sidecar_with_cancel(
    target: &Path,
    root: &Path,
    cancel_check: impl Fn() -> bool,
) -> Result<RoslynGraphOutput, String> {
    let cache_dir = app_paths::app_private_cache_dir();
    let tmp_file = tempfile::Builder::new()
        .prefix("code_mindmap_roslyn_")
        .suffix(".json")
        .tempfile_in(&cache_dir)
        .map_err(|e| format!("Failed to create Roslyn temp file: {e}"))?;
    let (_, out_json) = tmp_file
        .keep()
        .map_err(|e| format!("Failed to persist Roslyn temp path: {}", e.error))?;
    let _guard = TempOutputGuard::new(out_json.clone());

    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut cmd = find_sidecar_invocation(target, root, &out_json)
        .ok_or_else(|| "Roslyn sidecar (tools/roslyn-graph) not found".to_string())?;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = run_child_with_limits(cmd, ROSLYN_TIMEOUT, cancel_check)?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("roslyn-graph exited with {}", output.status)
        } else {
            stderr
        });
    }

    let file = File::open(&out_json)
        .map_err(|e| format!("Failed to open Roslyn output JSON: {e}"))?;
    let mut bytes = Vec::new();
    BufReader::new(file)
        .take((MAX_ROSLYN_JSON_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read Roslyn output JSON: {e}"))?;
    if bytes.len() > MAX_ROSLYN_JSON_BYTES {
        return Err(format!(
            "Roslyn output JSON exceeded {} MB cap",
            MAX_ROSLYN_JSON_BYTES / (1024 * 1024)
        ));
    }

    serde_json::from_slice::<RoslynGraphOutput>(&bytes)
        .map_err(|e| format!("Invalid Roslyn output JSON: {e}"))
}

pub fn merge_roslyn_edges(graph: &mut CodeGraph, output: &RoslynGraphOutput) -> usize {
    let mut merged: Vec<RefEdge> = Vec::new();
    let mut seen: HashSet<(FileId, FileId)> = HashSet::new();

    // Preserve existing edges for non-C# files (or cross-language edges)
    for edges in graph.imports.values() {
        for e in edges {
            let from_cs = graph
                .files
                .get(e.from_file)
                .is_some_and(|f| f.language == "csharp");
            let to_cs = graph
                .files
                .get(e.to_file)
                .is_some_and(|f| f.language == "csharp");
            if !(from_cs && to_cs) && seen.insert((e.from_file, e.to_file)) {
                merged.push(e.clone());
            }
        }
    }

    // Add exact Roslyn C# edges
    for rec in &output.edges {
        let Some(from_id) = graph.file_by_rel_path(&rec.from) else {
            continue;
        };
        let Some(to_id) = graph.file_by_rel_path(&rec.to) else {
            continue;
        };
        if from_id != to_id && seen.insert((from_id, to_id)) {
            merged.push(RefEdge {
                from_file: from_id,
                to_file: to_id,
                kind: EdgeKind::Call,
                symbol_hint: Some(rec.symbol.clone()),
            });
        }
    }

    graph.rebuild_adjacency(merged);
    graph.imports.values().map(|v| v.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn merge_roslyn_edges_replaces_csharp_edges_and_preserves_others() {
        let mut graph = CodeGraph {
            root: PathBuf::from("."),
            files: vec![
                FileNode {
                    id: 0,
                    rel_path: "UI/MainForm.cs".into(),
                    abs_path: PathBuf::from("UI/MainForm.cs"),
                    language: "csharp".into(),
                    mtime_ms: 100,
                    symbols: vec![],
                    ..Default::default()
                },
                FileNode {
                    id: 1,
                    rel_path: "Process/Auth.cs".into(),
                    abs_path: PathBuf::from("Process/Auth.cs"),
                    language: "csharp".into(),
                    mtime_ms: 200,
                    symbols: vec![],
                    ..Default::default()
                },
                FileNode {
                    id: 2,
                    rel_path: "scripts/app.ts".into(),
                    abs_path: PathBuf::from("scripts/app.ts"),
                    language: "typescript".into(),
                    mtime_ms: 300,
                    symbols: vec![],
                    ..Default::default()
                },
                FileNode {
                    id: 3,
                    rel_path: "scripts/util.ts".into(),
                    abs_path: PathBuf::from("scripts/util.ts"),
                    language: "typescript".into(),
                    mtime_ms: 400,
                    symbols: vec![],
                    ..Default::default()
                },
            ],
            path_to_id: HashMap::new(),
            lower_path_to_id: HashMap::new(),
            imports: HashMap::new(),
            used_by: HashMap::new(),
            index_duration_ms: 10,
            from_cache: false,
            ..Default::default()
        };
        graph.rebuild_adjacency(vec![RefEdge {
            from_file: 2,
            to_file: 3,
            kind: EdgeKind::Import,
            symbol_hint: Some("./util".into()),
        }]);

        let roslyn_out = RoslynGraphOutput {
            solution: "App.sln".into(),
            project_count: 2,
            document_count: 2,
            edges: vec![RoslynEdgeRecord {
                from: "ui/mainform.cs".into(),
                to: "Process/Auth.cs".into(),
                symbol: "Auth".into(),
            }],
            warnings: vec![],
        };

        let total = merge_roslyn_edges(&mut graph, &roslyn_out);
        assert_eq!(total, 2);
        assert!(graph.imports.get(&0).is_some_and(|v| v[0].to_file == 1));
        assert!(graph.imports.get(&2).is_some_and(|v| v[0].to_file == 3));
    }

    #[test]
    fn roslyn_cache_key_changes_when_cs_mtime_changes() {
        let target = Path::new("App.sln");
        let mut files = vec![FileNode {
            id: 0,
            rel_path: "A.cs".into(),
            abs_path: PathBuf::from("A.cs"),
            language: "csharp".into(),
            mtime_ms: 100,
            symbols: vec![],
            ..Default::default()
        }];
        let k1 = roslyn_cache_key(target, &files);
        files[0].mtime_ms = 101;
        let k2 = roslyn_cache_key(target, &files);
        assert_ne!(k1, k2);
    }

    #[test]
    fn p1_untrusted_workspace_skips_roslyn_auto_run() {
        let tmp = tempfile::tempdir().unwrap();
        let store_path = tmp.path().join("trusted.json");
        let repo_root = tmp.path().join("untrusted-repo");
        fs::create_dir_all(&repo_root).unwrap();
        let mut store = TrustedWorkspaceStore::load_from_path(store_path.clone());
        assert!(!store.is_trusted(&repo_root, "roslyn"));
        store.trust_workspace(&repo_root, "roslyn").unwrap();
        let reloaded = TrustedWorkspaceStore::load_from_path(store_path);
        assert!(reloaded.is_trusted(&repo_root, "roslyn"));
    }

    #[test]
    fn p1_release_sidecar_resolver_ignores_cwd_and_parents() {
        let tmp = tempfile::tempdir().unwrap();
        let exe_dir = tmp.path().join("install").join("bin");
        let parent_dir = tmp.path().join("install");
        let cwd_dir = tmp.path().join("downloads");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&cwd_dir).unwrap();
        fs::write(parent_dir.join("roslyn-graph.exe"), b"evil").unwrap();
        fs::write(cwd_dir.join("roslyn-graph.exe"), b"evil2").unwrap();
        let out_json = tmp.path().join("out.json");
        let cmd = resolve_sidecar_from_dirs(
            &[exe_dir.clone(), parent_dir, cwd_dir],
            false,
            Path::new("App.sln"),
            tmp.path(),
            &out_json,
        );
        assert!(cmd.is_none(), "release resolver must ignore parent and cwd dirs");
    }

    #[test]
    fn p1_sidecar_timeout_kills_child_and_removes_temp_file() {
        let tmp = tempfile::tempdir().unwrap();
        let out_json = tmp.path().join("out.json");
        fs::write(&out_json, b"{}").unwrap();
        let _guard = TempOutputGuard::new(out_json.clone());
        #[cfg(target_os = "windows")]
        let cmd = {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 5"]);
            c
        };
        #[cfg(not(target_os = "windows"))]
        let cmd = {
            let mut c = Command::new("sleep");
            c.arg("5");
            c
        };
        let res = run_child_with_limits(cmd, std::time::Duration::from_millis(80), || false);
        assert!(res.is_err(), "sleeping child should time out");
        drop(_guard);
        assert!(!out_json.exists(), "temp file must be removed on drop");
    }

    #[test]
    fn p1_temp_file_cleaned_on_read_error() {
        let tmp = tempfile::tempdir().unwrap();
        let out_json = tmp.path().join("err.json");
        fs::write(&out_json, b"corrupt").unwrap();
        {
            let _guard = TempOutputGuard::new(out_json.clone());
        }
        assert!(!out_json.exists());
    }
}
