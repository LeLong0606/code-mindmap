use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::bridge::LiveFileEvent;
use crate::graph::CodeGraph;
use crate::indexer::lang::detect_language;
use crate::indexer::{is_generated_file, is_skipped_dir};

pub struct WorkspaceWatcher {
    _watcher: RecommendedWatcher,
}

fn strip_verbatim(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    s.strip_prefix("//?/").unwrap_or(&s).to_string()
}

fn rel_path_from_root(root: &Path, abs: &Path) -> Option<String> {
    let r = strip_verbatim(root);
    let r_trim = r.trim_end_matches('/');
    let a = strip_verbatim(abs);

    #[cfg(target_os = "windows")]
    let matches = a.to_ascii_lowercase().starts_with(&format!("{}/", r_trim.to_ascii_lowercase()));
    #[cfg(not(target_os = "windows"))]
    let matches = a.starts_with(&format!("{r_trim}/"));

    if matches {
        let rel = &a[r_trim.len() + 1..];
        Some(CodeGraph::normalize_rel(rel))
    } else {
        None
    }
}

fn should_ignore_path(root: &Path, abs: &Path) -> bool {
    if is_generated_file(abs) {
        return true;
    }
    if detect_language(abs).is_none() {
        return true;
    }
    if let Some(rel) = rel_path_from_root(root, abs) {
        for comp in rel.split('/') {
            if is_skipped_dir(comp) {
                return true;
            }
        }
    }
    false
}

fn map_event_action(kind: &EventKind) -> Option<&'static str> {
    match kind {
        EventKind::Create(_) => Some("create"),
        EventKind::Modify(_) => Some("edit"),
        EventKind::Remove(_) => Some("delete"),
        _ => None,
    }
}

pub fn start_workspace_watcher<F>(root: PathBuf, on_event: F) -> Result<WorkspaceWatcher, String>
where
    F: Fn(LiveFileEvent) + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher =
        notify::recommended_watcher(tx).map_err(|e| format!("Failed to create watcher: {e}"))?;
    watcher
        .watch(&root, RecursiveMode::Recursive)
        .map_err(|e| format!("Failed to watch {}: {e}", root.display()))?;

    thread::spawn(move || {
        let mut last_seen: HashMap<String, Instant> = HashMap::new();
        while let Ok(res) = rx.recv() {
            let Ok(ev) = res else {
                continue;
            };
            let Some(action) = map_event_action(&ev.kind) else {
                continue;
            };
            let now = Instant::now();
            for path in ev.paths {
                if should_ignore_path(&root, &path) {
                    continue;
                }
                let Some(rel_str) = rel_path_from_root(&root, &path) else {
                    continue;
                };
                if let Some(prev) = last_seen.get(&rel_str) {
                    if now.duration_since(*prev) < Duration::from_millis(250) {
                        continue;
                    }
                }
                last_seen.insert(rel_str.clone(), now);
                if last_seen.len() > 2048 {
                    last_seen.retain(|_, t| now.duration_since(*t) < Duration::from_secs(10));
                }

                let ts = std::time::SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                on_event(LiveFileEvent {
                    rel_path: rel_str,
                    action: action.to_string(),
                    agent_id: None,
                    provider: Some("FS".to_string()),
                    ts,
                });
            }
        }
    });

    Ok(WorkspaceWatcher { _watcher: watcher })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_path_from_root_strips_windows_verbatim_prefix() {
        let root = Path::new(r"\\?\D:\code-mindmap");
        let abs = Path::new(r"D:\code-mindmap\src\App.tsx");
        assert_eq!(rel_path_from_root(root, abs), Some("src/App.tsx".into()));
    }
}
