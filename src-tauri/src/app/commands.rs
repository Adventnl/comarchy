use crate::{
    checkout::{
        branches::pull_request::{merge_current_branch, PullRequest},
        CheckoutState,
    },
    codex::{CodexManager, HistoryPage, HistoryThread},
    platform::{background, launch_env::installed_codex},
    workspace::{Config, WorkspaceStore},
};
use std::{collections::HashSet, path::Path, sync::atomic::Ordering};
use tauri::{AppHandle, Manager, State};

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
        running.retain_sessions(&config);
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
) -> Result<PullRequest, String> {
    let state = app.state::<CheckoutState>().inner().clone();
    let configured = app
        .state::<WorkspaceStore>()
        .read(|config| config.preferences.codex_path.clone());
    background(move || {
        merge_current_branch(&state, Path::new(&cwd), &branch, &base, &name, || {
            installed_codex(&configured)
        })
    })
    .await
}
