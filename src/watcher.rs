//! File-system watcher with debounced event delivery.
//!
//! A background thread coalesces raw events over a 300 ms window and
//! sends [`FsEvent`] values to the main thread via `std::sync::mpsc`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use notify::event::{CreateKind, ModifyKind, RenameMode};
use notify::{EventKind, RecursiveMode, Watcher};

/// High-level filesystem event delivered to the application.
#[derive(Debug)]
pub enum FsEvent {
    FileModified(PathBuf),
    EntryCreated { path: PathBuf, is_dir: bool },
    EntryRemoved(PathBuf),
    EntryRenamed { from: PathBuf, to: PathBuf },
}

/// Owns the active watch and the sender that keeps the debounce thread alive.
pub struct WatcherHandle {
    raw_tx: mpsc::Sender<notify::Event>,
    watcher: Box<dyn Watcher>,
}

impl WatcherHandle {
    /// Start receiving recursive events before taking the tree snapshot. Keep the
    /// shallow watch active until both registration and the scan succeed.
    pub(crate) fn scan_with_recursive_watch<T>(
        &mut self,
        root: &Path,
        scan: impl FnOnce() -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let watcher = start_watch(root, RecursiveMode::Recursive, &self.raw_tx)?;
        let tree = scan()?;
        self.watcher = watcher;
        Ok(tree)
    }
}

fn start_watch(
    root: &Path,
    mode: RecursiveMode,
    raw_tx: &mpsc::Sender<notify::Event>,
) -> anyhow::Result<Box<dyn Watcher>> {
    let forward_events = || {
        let tx = raw_tx.clone();
        move |result: notify::Result<notify::Event>| {
            if let Ok(event) = result {
                let _ = tx.send(event);
            }
        }
    };
    let mut watcher = notify::recommended_watcher(forward_events())?;
    let result = watcher.watch(root, mode);
    // inotify aborts the whole registration on an inaccessible child.
    // PollWatcher skips unreadable subtrees and still observes the accessible ones.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if let Err(error) = &result {
        let inaccessible_child =
            matches!(
                &error.kind,
                notify::ErrorKind::Io(error) if error.kind() == std::io::ErrorKind::PermissionDenied
            ) && error.paths.iter().any(|path| path != root && path.starts_with(root));
        if matches!(mode, RecursiveMode::Recursive) && inaccessible_child {
            drop(watcher);
            std::fs::read_dir(root)?;
            let config = notify::Config::default().with_poll_interval(Duration::from_secs(1));
            let mut fallback = notify::PollWatcher::new(forward_events(), config)?;
            fallback.watch(root, mode)?;
            return Ok(Box::new(fallback));
        }
    }
    result.with_context(|| format!("failed to watch {}", root.display()))?;
    Ok(Box::new(watcher))
}

/// Internal kind used while coalescing raw notify events.
#[derive(Debug, Clone)]
enum PendingKind {
    Modified,
    Created { is_dir: bool },
    Removed,
    RenamedFrom,
    RenamedTo,
    RenamedBoth { from: PathBuf },
}

const DEBOUNCE_MS: u64 = 300;

/// Spawn the watcher thread and return an event receiver + shutdown handle.
pub fn spawn_watcher(
    root: &Path,
    mode: RecursiveMode,
) -> anyhow::Result<(mpsc::Receiver<FsEvent>, WatcherHandle)> {
    let (fs_tx, fs_rx) = mpsc::channel::<FsEvent>();
    let (raw_tx, raw_rx) = mpsc::channel::<notify::Event>();
    let watcher = start_watch(root, mode, &raw_tx)?;

    std::thread::Builder::new().name("fs-watcher".into()).spawn(move || {
        let mut pending: HashMap<PathBuf, (PendingKind, Instant)> = HashMap::new();
        let debounce = Duration::from_millis(DEBOUNCE_MS);

        loop {
            if let Some(deadline) = pending.values().map(|(_, ts)| *ts + debounce).min() {
                match raw_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(event) => process_raw_event(&event, &mut pending),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            } else if let Ok(event) = raw_rx.recv() {
                process_raw_event(&event, &mut pending);
            } else {
                break;
            }

            // Flush entries older than debounce window.
            let now = Instant::now();
            let ready: Vec<PathBuf> = pending
                .iter()
                .filter(|(_, (_, ts))| now.duration_since(*ts) >= debounce)
                .map(|(p, _)| p.clone())
                .collect();

            for path in ready {
                if let Some((kind, _)) = pending.remove(&path) {
                    if fs_tx.send(to_fs_event(path, kind)).is_err() {
                        return;
                    }
                }
            }
        }
    })?;

    Ok((fs_rx, WatcherHandle { raw_tx, watcher }))
}

fn process_raw_event(
    event: &notify::Event,
    pending: &mut HashMap<PathBuf, (PendingKind, Instant)>,
) {
    let now = Instant::now();

    // inotify sends the two individual rename events followed by the pair.
    if let EventKind::Modify(ModifyKind::Name(RenameMode::Both)) = event.kind {
        if let [from, to] = event.paths.as_slice() {
            pending.remove(from);
            pending.insert(to.clone(), (PendingKind::RenamedBoth { from: from.clone() }, now));
        }
        return;
    }

    for path in &event.paths {
        match &event.kind {
            EventKind::Create(create_kind) => {
                let is_dir = *create_kind == CreateKind::Folder
                    || (*create_kind == CreateKind::Any && path.is_dir());
                pending.insert(path.clone(), (PendingKind::Created { is_dir }, now));
            }
            EventKind::Modify(modify_kind) => {
                match modify_kind {
                    ModifyKind::Name(rename_mode) => {
                        match rename_mode {
                            RenameMode::From => {
                                pending.insert(path.clone(), (PendingKind::RenamedFrom, now));
                            }
                            RenameMode::To => {
                                pending.insert(path.clone(), (PendingKind::RenamedTo, now));
                            }
                            _ => {
                                // Treat any other rename as modification.
                                pending.insert(path.clone(), (PendingKind::Modified, now));
                            }
                        }
                    }
                    _ => {
                        // Data or metadata modification.
                        // A create or rename into this path already implies new content.
                        pending
                            .entry(path.clone())
                            .and_modify(|(kind, ts)| {
                                if !matches!(
                                    kind,
                                    PendingKind::Created { .. }
                                        | PendingKind::RenamedTo
                                        | PendingKind::RenamedBoth { .. }
                                ) {
                                    *kind = PendingKind::Modified;
                                }
                                *ts = now;
                            })
                            .or_insert((PendingKind::Modified, now));
                    }
                }
            }
            EventKind::Remove(_) => {
                pending.insert(path.clone(), (PendingKind::Removed, now));
            }
            _ => {}
        }
    }
}

fn to_fs_event(path: PathBuf, kind: PendingKind) -> FsEvent {
    match kind {
        PendingKind::Modified => FsEvent::FileModified(path),
        PendingKind::Created { is_dir } => FsEvent::EntryCreated { path, is_dir },
        PendingKind::Removed => FsEvent::EntryRemoved(path),
        PendingKind::RenamedFrom => FsEvent::EntryRemoved(path),
        PendingKind::RenamedTo => {
            let is_dir = path.is_dir();
            FsEvent::EntryCreated { path, is_dir }
        }
        PendingKind::RenamedBoth { from } => FsEvent::EntryRenamed { from, to: path },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, ModifyKind, RemoveKind, RenameMode};
    use notify::Event;
    use std::path::PathBuf;

    #[cfg(target_os = "linux")]
    #[test]
    fn recursive_watch_skips_unreadable_child_and_observes_sibling() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("blocked");
        let sibling = dir.path().join("sibling");
        fs::create_dir(&blocked).unwrap();
        fs::create_dir(&sibling).unwrap();
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();
        let registration = spawn_watcher(dir.path(), RecursiveMode::Recursive);
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
        let (events, _watcher) = registration.unwrap();
        let path = sibling.join("new.md");
        fs::write(&path, "# New").unwrap();

        let timeout = Instant::now() + Duration::from_secs(5);
        loop {
            let event =
                events.recv_timeout(timeout.saturating_duration_since(Instant::now())).unwrap();
            if matches!(event, FsEvent::EntryCreated { path: created, .. } if created == path) {
                break;
            }
        }
    }

    // ── process_raw_event ────────────────────────────────────────

    #[test]
    fn process_create_file() {
        let mut pending = HashMap::new();
        let mut event = Event::new(EventKind::Create(CreateKind::File));
        event.paths.push(PathBuf::from("/tmp/test.md"));
        process_raw_event(&event, &mut pending);

        let (kind, _) = pending.get(Path::new("/tmp/test.md")).unwrap();
        assert!(matches!(kind, PendingKind::Created { is_dir: false }));
    }

    #[test]
    fn process_create_folder() {
        let mut pending = HashMap::new();
        let mut event = Event::new(EventKind::Create(CreateKind::Folder));
        event.paths.push(PathBuf::from("/tmp/subdir"));
        process_raw_event(&event, &mut pending);

        let (kind, _) = pending.get(Path::new("/tmp/subdir")).unwrap();
        assert!(matches!(kind, PendingKind::Created { is_dir: true }));
    }

    #[test]
    fn process_modify_no_overwrite_create() {
        let mut pending = HashMap::new();

        // First: create event.
        let mut create_ev = Event::new(EventKind::Create(CreateKind::File));
        create_ev.paths.push(PathBuf::from("/tmp/test.md"));
        process_raw_event(&create_ev, &mut pending);

        let (_, ts_before) = pending.get(Path::new("/tmp/test.md")).unwrap();
        let ts_before = *ts_before;

        // Second: modify event — should NOT overwrite Created kind.
        let mut modify_ev =
            Event::new(EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Content)));
        modify_ev.paths.push(PathBuf::from("/tmp/test.md"));
        process_raw_event(&modify_ev, &mut pending);

        let (kind, ts_after) = pending.get(Path::new("/tmp/test.md")).unwrap();
        assert!(matches!(kind, PendingKind::Created { .. }));
        assert!(*ts_after >= ts_before);
    }

    #[test]
    fn process_remove() {
        let mut pending = HashMap::new();
        let mut event = Event::new(EventKind::Remove(RemoveKind::Any));
        event.paths.push(PathBuf::from("/tmp/test.md"));
        process_raw_event(&event, &mut pending);

        let (kind, _) = pending.get(Path::new("/tmp/test.md")).unwrap();
        assert!(matches!(kind, PendingKind::Removed));
    }

    #[test]
    fn process_rename_both() {
        let mut pending = HashMap::new();
        let mut event = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)));
        event.paths.push(PathBuf::from("/tmp/.replacement"));
        event.paths.push(PathBuf::from("/tmp/new.md"));
        process_raw_event(&event, &mut pending);

        let edit =
            Event::new(EventKind::Modify(ModifyKind::Any)).add_path(PathBuf::from("/tmp/new.md"));
        process_raw_event(&edit, &mut pending);

        // `from` path should be absent.
        assert!(!pending.contains_key(Path::new("/tmp/.replacement")));
        // `to` path should have RenamedBoth with the correct `from`.
        let (kind, _) = pending.get(Path::new("/tmp/new.md")).unwrap();
        match kind {
            PendingKind::RenamedBoth { from } => {
                assert_eq!(from, Path::new("/tmp/.replacement"));
            }
            other => panic!("expected RenamedBoth, got {other:?}"),
        }
    }

    #[test]
    fn process_preserves_dotfile_events_for_open_documents() {
        let mut pending = HashMap::new();
        let mut event = Event::new(EventKind::Create(CreateKind::File));
        event.paths.push(PathBuf::from("/tmp/.gitignore"));
        process_raw_event(&event, &mut pending);

        assert!(pending.contains_key(Path::new("/tmp/.gitignore")));
    }

    // ── to_fs_event ──────────────────────────────────────────────

    #[test]
    fn to_fs_event_modified() {
        let ev = to_fs_event(PathBuf::from("/tmp/test.md"), PendingKind::Modified);
        assert!(matches!(ev, FsEvent::FileModified(_)));
    }

    #[test]
    fn to_fs_event_renamed_from_becomes_removed() {
        let ev = to_fs_event(PathBuf::from("/tmp/test.md"), PendingKind::RenamedFrom);
        assert!(matches!(ev, FsEvent::EntryRemoved(_)));
    }
}
