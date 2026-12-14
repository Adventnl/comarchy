use crate::{
    checkout::{
        branches::pull_request::{merge_current_branch, PullRequest},
        CheckoutState,
    },
    codex::{CodexManager, HistoryPage, HistoryThread},
    platform::{background, launch_env::installed_codex, process::with_command_output},
    workspace::{Config, WorkspaceStore},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::atomic::Ordering,
};
use tauri::{ipc::Channel, AppHandle, Manager, State};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RepositoryCleanup {
    id: String,
    name: String,
    path: std::path::PathBuf,
    output: String,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CleanupProgress {
    id: String,
    name: Option<String>,
    completed: usize,
    total: usize,
    deleting: bool,
    error: Option<String>,
}

#[tauri::command]
pub(super) async fn workspace_clean_repositories(
    app: AppHandle,
    workspace_id: String,
    ids: Vec<String>,
    previews: Option<Vec<RepositoryCleanup>>,
    on_progress: Channel<CleanupProgress>,
) -> Result<Vec<RepositoryCleanup>, String> {
    background(move || {
        let repositories = app
            .state::<WorkspaceStore>()
            .read(|config| {
                config
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == workspace_id)
                    .map(|workspace| workspace.repositories.clone())
            })
            .ok_or("Workspace no longer exists.")?;
        let state = app.state::<CheckoutState>();
        let applying = previews.is_some();
        let previews: BTreeMap<_, _> = previews
            .unwrap_or_default()
            .into_iter()
            .map(|preview| (preview.id.clone(), preview))
            .collect();
        let mut results = Vec::new();
        let mut seen = HashSet::new();
        let ids: Vec<_> = ids
            .into_iter()
            .filter(|id| seen.insert(id.clone()))
            .collect();
        let total = ids.len();
        for (completed, id) in ids.into_iter().enumerate() {
            let repo = repositories.iter().find(|repo| repo.id == id);
            let mut result = RepositoryCleanup {
                id: id.clone(),
                name: repo.map_or_else(|| id.clone(), |repo| repo.name.clone()),
                path: repo.map_or_else(Default::default, |repo| repo.path.clone()),
                output: String::new(),
                error: None,
            };
            let name = result.name.clone();
            let progress = |completed, deleting, active: bool, error| {
                let _ = on_progress.send(CleanupProgress {
                    id: id.clone(),
                    name: active.then(|| name.clone()),
                    completed,
                    total,
                    deleting,
                    error,
                });
            };
            progress(completed, false, true, None);
            let clean = || {
                let repo = repo.ok_or("Repository is no longer in this workspace.")?;
                if repo.plain_folder {
                    return Err("Cleanup requires a Git checkout.".into());
                }
                let expected = if applying {
                    Some(
                        previews
                            .get(&id)
                            .filter(|preview| preview.path == repo.path && preview.error.is_none())
                            .ok_or("Repository changed. Scan again before cleaning.")?
                            .output
                            .as_str(),
                    )
                } else {
                    None
                };
                crate::checkout::clean::artifact_cleanup(&state, &repo.path, expected, || {
                    progress(completed, true, true, None);
                })
            };
            match clean() {
                Ok(cleaned) => result.output = cleaned.output,
                Err(error) => result.error = Some(error),
            }
            progress(completed + 1, false, false, result.error.clone());
            results.push(result);
        }
        Ok(results)
    })
    .await
}

#[tauri::command]
pub(super) fn workspace_load(store: State<'_, WorkspaceStore>) -> Config {
    store.get()
}

#[tauri::command]
pub(super) async fn workspace_save(app: AppHandle, config: Config) -> Result<Config, String> {
    background(move || {
        let running = app.state::<super::session_events::Running>();
        let _operation = running.operations.lock().unwrap();
        let store = app.state::<WorkspaceStore>();
        store.save(config)?;
        let config = store.get();
        running.retain_sessions(&app, &config);
        Ok(config)
    })
    .await
}

#[tauri::command]
pub(super) async fn codex_send(
    app: AppHandle,
    id: String,
    text: String,
    expected_thread_id: String,
) -> Result<(), String> {
    background(move || {
        let running = app.state::<super::session_events::Running>();
        let _input = running.input.read().unwrap();
        super::power::allow_work(&app)?;
        running.activity.fetch_add(1, Ordering::Relaxed);
        app.state::<CodexManager>()
            .send(&id, &text, &expected_thread_id)
    })
    .await
}

#[tauri::command]
pub(super) async fn codex_answer(
    app: AppHandle,
    id: String,
    token: String,
    answers: BTreeMap<String, String>,
) -> Result<(), String> {
    background(move || {
        let running = app.state::<super::session_events::Running>();
        let _input = running.input.read().unwrap();
        super::power::allow_work(&app)?;
        running.activity.fetch_add(1, Ordering::Relaxed);
        app.state::<CodexManager>().answer(&id, token, answers)
    })
    .await
}

#[tauri::command]
pub(super) async fn codex_history(
    app: AppHandle,
    cwds: Vec<String>,
    search: Option<String>,
    cursor: Option<String>,
) -> Result<HistoryPage, String> {
    background(move || {
        let configured = app
            .state::<WorkspaceStore>()
            .read(|config| config.preferences.codex_path.clone());
        let paths: HashSet<_> = cwds.into_iter().filter(|cwd| !cwd.is_empty()).collect();
        app.state::<CodexManager>().history(
            &installed_codex(&configured)?,
            &paths.into_iter().collect::<Vec<_>>(),
            search.as_deref(),
            cursor.as_deref(),
        )
    })
    .await
}

#[tauri::command]
pub(super) async fn codex_inspect(
    app: AppHandle,
    thread_id: String,
) -> Result<HistoryThread, String> {
    background(move || {
        let configured = app
            .state::<WorkspaceStore>()
            .read(|config| config.preferences.codex_path.clone());
        app.state::<CodexManager>()
            .inspect(&installed_codex(&configured)?, &thread_id)
    })
    .await
}

#[tauri::command]
pub(super) async fn checkout_pr_merge(
    app: AppHandle,
    cwd: String,
    branch: String,
    base: String,
    name: String,
    on_progress: Channel<String>,
) -> Result<PullRequest, String> {
    let state = app.state::<CheckoutState>().inner().clone();
    let configured = app
        .state::<WorkspaceStore>()
        .read(|config| config.preferences.codex_path.clone());
    background(move || {
        with_command_output(
            move |line| {
                let _ = on_progress.send(line);
            },
            || {
                merge_current_branch(&state, Path::new(&cwd), &branch, &base, &name, || {
                    installed_codex(&configured)
                })
            },
        )
    })
    .await
}
