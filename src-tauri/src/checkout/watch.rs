use super::git::{git_path, root_for};
use crate::platform::background;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State};

#[derive(Clone, Default)]
pub(crate) struct CheckoutWatches(Arc<Mutex<HashMap<PathBuf, WatchEntry>>>);

impl CheckoutWatches {
    pub(crate) fn shutdown(&self) {
        if let Ok(mut watches) = self.0.lock() {
            let active = std::mem::take(&mut *watches);
            drop(watches);
            drop(active);
        }
    }
}

struct WatchEntry {
    _watcher: RecommendedWatcher,
    users: usize,
}

fn relevant(path: &Path, root: &Path, git_dir: &Path, common: &Path) -> bool {
    let metadata = path
        .strip_prefix(git_dir)
        .or_else(|_| path.strip_prefix(common));
    if let Ok(relative) = metadata {
        if relative.as_os_str().is_empty()
            || relative.starts_with("refs")
            || relative.starts_with("worktrees")
        {
            return true;
        }
        return matches!(
            relative.to_str(),
            Some(
                "index"
                    | "index.lock"
                    | "HEAD"
                    | "HEAD.lock"
                    | "packed-refs"
                    | "MERGE_HEAD"
                    | "CHERRY_PICK_HEAD"
                    | "config"
            )
        );
    }
    path.starts_with(root)
}

pub(super) fn start_watch(
    root: &Path,
    changed: impl Fn() + Send + 'static,
) -> Result<RecommendedWatcher, String> {
    let git_dir = git_path(root, "--git-dir")?;
    let common = git_path(root, "--git-common-dir")?;
    let (pending, changes) = mpsc::sync_channel(1);
    let (watch_root, watch_git_dir, watch_common) =
        (root.to_owned(), git_dir.clone(), common.clone());
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event {
            if !matches!(event.kind, EventKind::Access(_))
                && (event.need_rescan()
                    || event
                        .paths
                        .iter()
                        .any(|path| relevant(path, &watch_root, &watch_git_dir, &watch_common)))
            {
                let _ = pending.try_send(());
            }
        }
    })
    .map_err(|err| err.to_string())?;
    watcher
        .watch(root, RecursiveMode::Recursive)
        .map_err(|err| err.to_string())?;
    if !git_dir.starts_with(root) {
        watcher
            .watch(&git_dir, RecursiveMode::Recursive)
            .map_err(|err| err.to_string())?;
    }
    if !common.starts_with(root) && !common.starts_with(&git_dir) {
        watcher
            .watch(&common, RecursiveMode::NonRecursive)
            .map_err(|err| err.to_string())?;
        for path in [common.join("refs"), common.join("worktrees")] {
            if path.is_dir() {
                watcher
                    .watch(&path, RecursiveMode::Recursive)
                    .map_err(|err| err.to_string())?;
            }
        }
    }
    thread::spawn(move || {
        while changes.recv().is_ok() {
            let deadline = Instant::now() + Duration::from_millis(700);
            while changes
                .recv_timeout(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(160)),
                )
                .is_ok()
            {
                if Instant::now() >= deadline {
                    break;
                }
            }
            changed();
        }
    });
    Ok(watcher)
}

#[tauri::command]
pub async fn checkout_watch(
    cwd: String,
    app: AppHandle,
    state: State<'_, CheckoutWatches>,
) -> Result<String, String> {
    let state = state.inner().clone();
    background(move || {
        let root = root_for(Path::new(&cwd))?;
        let mut watches = state.0.lock().map_err(|err| err.to_string())?;
        if let Some(watch) = watches.get_mut(&root) {
            watch.users += 1;
        } else {
            let label = root.to_string_lossy().into_owned();
            let watcher = start_watch(&root, move || {
                let _ = app.emit("checkout-changed", &label);
            })?;
            watches.insert(
                root.clone(),
                WatchEntry {
                    _watcher: watcher,
                    users: 1,
                },
            );
        }
        Ok(root.to_string_lossy().into_owned())
    })
    .await
}

#[tauri::command]
pub fn checkout_unwatch(cwd: String, state: State<'_, CheckoutWatches>) -> Result<(), String> {
    let mut watches = state.0.lock().map_err(|err| err.to_string())?;
    let path = Path::new(&cwd);
    if let Some(watch) = watches.get_mut(path) {
        watch.users -= 1;
        if watch.users == 0 {
            watches.remove(path);
        }
    }
    Ok(())
}
