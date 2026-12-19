use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::graph::{CodeGraph, EdgeKind, FileId, FileNode, RefEdge};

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

    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                    if ext.eq_ignore_ascii_case("sln") {
                        slns.push(p);
                    } else if ext.eq_ignore_ascii_case("csproj") {
                        csprojs.push(p);
                    }
                }
            }
        }
    }

    slns.sort();
    if let Some(first) = slns.into_iter().next() {
        return Some(first);
    }
    csprojs.sort();
    if let Some(first) = csprojs.into_iter().next() {
        return Some(first);
    }

    // Fallback: check 1 level deeper (e.g. src/*.sln)
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            if let Ok(sub) = fs::read_dir(&dir) {
                for s in sub.flatten() {
                    let p = s.path();
                    if p.is_file() {
                        if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                            if ext.eq_ignore_ascii_case("sln") {
                                return Some(p);
                            }
                        }
                    }
                }
            }
        }
    }

    None
}

pub fn roslyn_cache_key(target: &Path, files: &[FileNode]) -> u64 {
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
    for f in files {
        if f.language == "csharp" {
            h = fnv1a_bytes(h, f.rel_path.as_bytes());
            h = fnv1a_bytes(h, &f.mtime_ms.to_le_bytes());
        }
    }
    h
}

fn roslyn_cache_path(root: &Path) -> PathBuf {
    let h = fnv1a_bytes(14695981039346656037, root.to_string_lossy().as_bytes());
    std::env::temp_dir()
        .join("code-mindmap-cache")
        .join(format!("{h:016x}.roslyn.json"))
}

pub fn load_roslyn_cache(root: &Path, expected_key: u64) -> Option<RoslynGraphOutput> {
    let bytes = fs::read(roslyn_cache_path(root)).ok()?;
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

fn find_sidecar_invocation(target: &Path, root: &Path, out_json: &Path) -> Option<Command> {
    let mut candidate_dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..5 {
            if let Some(dir) = cur {
                candidate_dirs.push(dir.to_path_buf());
                cur = dir.parent();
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

    // Check prebuilt exe/dll locations first
    for base in &candidate_dirs {
        let direct_exe = base.join("roslyn-graph.exe");
        if direct_exe.is_file() {
            let mut cmd = Command::new(direct_exe);
            cmd.arg(target).arg("--root").arg(root).arg("--out").arg(out_json);
            return Some(cmd);
        }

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

    // Fallback to `dotnet run --project tools/roslyn-graph/roslyn-graph.csproj`
    for base in &candidate_dirs {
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

    None
}

pub fn run_roslyn_sidecar(target: &Path, root: &Path) -> Result<RoslynGraphOutput, String> {
    let out_json = std::env::temp_dir().join(format!(
        "code_mindmap_roslyn_{}_{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));

    let mut cmd = find_sidecar_invocation(target, root, &out_json)
        .ok_or_else(|| "Roslyn sidecar (tools/roslyn-graph) not found".to_string())?;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to start dotnet/roslyn-graph: {e}"))?;

    if !output.status.success() {
        let _ = fs::remove_file(&out_json);
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("roslyn-graph exited with {}", output.status)
        } else {
            stderr
        });
    }

    let bytes = fs::read(&out_json)
        .map_err(|e| format!("Failed to read Roslyn output JSON: {e}"))?;
    let _ = fs::remove_file(&out_json);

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
                },
                FileNode {
                    id: 1,
                    rel_path: "Process/Auth.cs".into(),
                    abs_path: PathBuf::from("Process/Auth.cs"),
                    language: "csharp".into(),
                    mtime_ms: 200,
                    symbols: vec![],
                },
                FileNode {
                    id: 2,
                    rel_path: "scripts/app.ts".into(),
                    abs_path: PathBuf::from("scripts/app.ts"),
                    language: "typescript".into(),
                    mtime_ms: 300,
                    symbols: vec![],
                },
                FileNode {
                    id: 3,
                    rel_path: "scripts/util.ts".into(),
                    abs_path: PathBuf::from("scripts/util.ts"),
                    language: "typescript".into(),
                    mtime_ms: 400,
                    symbols: vec![],
                },
            ],
            path_to_id: HashMap::new(),
            lower_path_to_id: HashMap::new(),
            imports: HashMap::new(),
            used_by: HashMap::new(),
            index_duration_ms: 10,
            from_cache: false,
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
        }];
        let k1 = roslyn_cache_key(target, &files);
        files[0].mtime_ms = 101;
        let k2 = roslyn_cache_key(target, &files);
        assert_ne!(k1, k2);
    }
}
