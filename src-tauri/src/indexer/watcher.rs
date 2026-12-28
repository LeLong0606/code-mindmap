use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::bridge::LiveFileEvent;
use crate::graph::CodeGraph;
use crate::indexer::lang::detect_language;
use crate::indexer::{is_generated_file, is_skipped_dir};

pub struct WorkspaceWatcher {
    _watcher: RecommendedWatcher,
}

struct PendingEvents {
    events: Vec<LiveFileEvent>,
    last_seen: Instant,
}

fn queue_event(pending: &mut HashMap<String, PendingEvents>, event: LiveFileEvent, now: Instant) {
    let path = event.rel_path.clone();
    let pending = pending.entry(path).or_insert_with(|| PendingEvents {
        events: Vec::new(),
        last_seen: now,
    });
    pending.events.push(event);
    pending.last_seen = now;
}

fn take_expired_events(
    pending: &mut HashMap<String, PendingEvents>,
    now: Instant,
    debounce: Duration,
) -> Vec<LiveFileEvent> {
    let expired = pending
        .iter()
        .filter(|(_, events)| now.duration_since(events.last_seen) >= debounce)
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    expired
        .into_iter()
        .filter_map(|path| pending.remove(&path).map(|pending| pending.events))
        .flatten()
        .collect()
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
        EventKind::Modify(ModifyKind::Name(_)) => Some("rename"),
        EventKind::Modify(_) => Some("edit"),
        EventKind::Remove(_) => Some("delete"),
        _ => None,
    }
}

pub fn start_workspace_watcher<F>(root: PathBuf, on_events: F) -> Result<WorkspaceWatcher, String>
where
    F: Fn(Vec<LiveFileEvent>) + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher =
        notify::recommended_watcher(tx).map_err(|e| format!("Failed to create watcher: {e}"))?;
    watcher
        .watch(&root, RecursiveMode::Recursive)
        .map_err(|e| format!("Failed to watch {}: {e}", root.display()))?;

    thread::spawn(move || {
        let debounce = Duration::from_millis(250);
        let mut pending = HashMap::<String, PendingEvents>::new();
        loop {
            let wait = pending
                .values()
                .map(|event| debounce.saturating_sub(event.last_seen.elapsed()))
                .min();
            let received = match wait {
                Some(wait) => rx.recv_timeout(wait),
                None => match rx.recv() {
                    Ok(event) => Ok(event),
                    Err(_) => Err(mpsc::RecvTimeoutError::Disconnected),
                },
            };
            match received {
                Ok(Ok(ev)) => {
                    let Some(action) = map_event_action(&ev.kind) else {
                        continue;
                    };
                    let now = Instant::now();
                    for path in ev.paths {
                        if should_ignore_path(&root, &path) {
                            continue;
                        }
                        let Some(rel_path) = rel_path_from_root(&root, &path) else {
                            continue;
                        };
                        let ts = std::time::SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_millis() as i64)
                            .unwrap_or(0);
                        queue_event(
                            &mut pending,
                            LiveFileEvent {
                                rel_path,
                                action: action.to_string(),
                                agent_id: None,
                                provider: Some("FS".to_string()),
                                ts,
                            },
                            now,
                        );
                    }
                }
                Ok(Err(_)) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let events = take_expired_events(&mut pending, Instant::now(), debounce);
                    if !events.is_empty() {
                        on_events(events);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    Ok(WorkspaceWatcher { _watcher: watcher })
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::ModifyKind;

    #[test]
    fn rel_path_from_root_strips_windows_verbatim_prefix() {
        let root = Path::new(r"\\?\D:\code-mindmap");
        let abs = Path::new(r"D:\code-mindmap\src\App.tsx");
        assert_eq!(rel_path_from_root(root, abs), Some("src/App.tsx".into()));
    }

    #[test]
    fn create_edit_delete_and_rename_events_are_classified() {
        assert_eq!(
            map_event_action(&EventKind::Create(notify::event::CreateKind::File)),
            Some("create")
        );
        assert_eq!(
            map_event_action(&EventKind::Modify(ModifyKind::Data(
                notify::event::DataChange::Content
            ))),
            Some("edit")
        );
        assert_eq!(
            map_event_action(&EventKind::Remove(notify::event::RemoveKind::File)),
            Some("delete")
        );
        assert_eq!(
            map_event_action(&EventKind::Modify(ModifyKind::Name(
                notify::event::RenameMode::Both
            ))),
            Some("rename")
        );
    }

    #[test]
    fn debounce_preserves_the_action_sequence_for_a_path() {
        let start = Instant::now();
        let debounce = Duration::from_millis(250);
        let event = |action: &str| LiveFileEvent {
            rel_path: "src/main.rs".into(),
            action: action.into(),
            agent_id: None,
            provider: Some("FS".into()),
            ts: 0,
        };
        let mut pending = HashMap::new();
        queue_event(&mut pending, event("edit"), start);
        queue_event(
            &mut pending,
            event("delete"),
            start + Duration::from_millis(100),
        );

        assert!(
            take_expired_events(&mut pending, start + Duration::from_millis(300), debounce)
                .is_empty()
        );
        let ready = take_expired_events(&mut pending, start + Duration::from_millis(351), debounce);
        assert_eq!(ready.len(), 2);
        assert_eq!(ready[0].action, "edit");
        assert_eq!(ready[1].action, "delete");
    }
}
