use super::{
    session_events::{Presentation, Running},
    terminal_launch::{launch_locked, Mode, TerminalRequest},
    terminal_output::{OutputPage, TerminalInfo},
    terminals::stop_locked,
};
use crate::{
    checkout::git::{same_checkout_family, WorkspaceFolder},
    codex::LiveState,
    platform::background,
    workspace::{Config, Repository, Session, Workspace, WorkspaceStore},
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

fn uuid() -> String {
    Uuid::new_v4().to_string()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(super) fn config(app: &AppHandle) -> Config {
    app.state::<WorkspaceStore>().get()
}

#[tauri::command]
pub(super) fn workspace_presentation(app: AppHandle) -> Presentation {
    app.state::<Running>().presentation.lock().unwrap().clone()
}

pub(super) fn edit<T>(
    app: &AppHandle,
    apply: impl FnOnce(&mut Config) -> Result<T, String>,
) -> Result<T, String> {
    let (config, response) = app.state::<WorkspaceStore>().edit(apply)?;
    let _ = app.emit("workspace-changed", &config);
    Ok(response)
}

pub(super) fn workspace<'a>(config: &'a Config, id: Option<&str>) -> Result<&'a Workspace, String> {
    match id {
        Some(id) => config.workspaces.iter().find(|item| item.id == id),
        None => config
            .workspaces
            .iter()
            .find(|item| item.id == config.active_workspace)
            .or_else(|| {
                config
                    .workspaces
                    .iter()
                    .find(|item| !item.repositories.is_empty())
            })
            .or_else(|| config.workspaces.first()),
    }
    .ok_or_else(|| "Workspace not found. Use workspace list or create a workspace.".into())
}

pub(super) fn workspace_mut<'a>(
    config: &'a mut Config,
    id: Option<&str>,
) -> Result<&'a mut Workspace, String> {
    let id = workspace(config, id)?.id.clone();
    Ok(config
        .workspaces
        .iter_mut()
        .find(|item| item.id == id)
        .unwrap())
}

pub(super) fn create_workspace(app: &AppHandle, name: String) -> Result<Workspace, String> {
    if name.trim().is_empty() {
        return Err("Enter a workspace name.".into());
    }
    edit(app, |config| {
        let entry = Workspace {
            id: uuid(),
            name: name.trim().into(),
            repositories: Vec::new(),
        };
        config.active_workspace.clone_from(&entry.id);
        config.workspaces.push(entry.clone());
        Ok(entry)
    })
}

pub(super) fn repository<'a>(workspace: &'a Workspace, id: &str) -> Result<&'a Repository, String> {
    workspace
        .repositories
        .iter()
        .find(|repo| repo.id == id || repo.path == Path::new(id))
        .ok_or_else(|| {
            format!(
                "Folder {id:?} is not in workspace {}. Use repo list.",
                workspace.id
            )
        })
}

pub(super) fn add_repository(
    app: &AppHandle,
    folder: WorkspaceFolder,
    workspace_id: Option<&str>,
) -> Result<Repository, String> {
    edit(app, |config| {
        let workspace = workspace_mut(config, workspace_id)?;
        if let Some(repo) = workspace
            .repositories
            .iter_mut()
            .find(|repo| repo.path == folder.path)
        {
            repo.plain_folder = folder.plain_folder;
            repo.last_opened_at = Some(now());
            return Ok(repo.clone());
        }
        let repo = Repository {
            id: uuid(),
            name: filename(&folder.path),
            path: folder.path,
            expanded: true,
            plain_folder: folder.plain_folder,
            last_opened_at: Some(now()),
            history_paths: Vec::new(),
            settings: Default::default(),
        };
        workspace.repositories.push(repo.clone());
        Ok(repo)
    })
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(super) fn remove_repositories(
    app: &AppHandle,
    ids: &[String],
    workspace_id: Option<&str>,
    force: bool,
) -> Result<Vec<String>, String> {
    let running = app.state::<Running>();
    let _operation = running.operations.lock().unwrap();
    let snapshot = config(app);
    let workspace = workspace(&snapshot, workspace_id)?;
    let ids: Vec<_> = ids
        .iter()
        .map(|id| repository(workspace, id).map(|repo| repo.id.clone()))
        .collect::<Result<_, _>>()?;
    let workspace_id = &workspace.id;
    let assigned =
        |session: &Session| session.workspace_id == *workspace_id && ids.contains(&session.repo_id);
    stop_sessions(
        app,
        snapshot.sessions.iter().filter(|session| assigned(session)),
        force,
    )?;
    edit(app, |config| {
        config.sessions.retain(|session| !assigned(session));
        workspace_mut(config, Some(workspace_id))?
            .repositories
            .retain(|repo| !ids.contains(&repo.id));
        Ok(())
    })?;
    running.retain_sessions(app, &config(app));
    Ok(ids)
}

pub(super) fn remove_workspace(app: &AppHandle, id: &str, force: bool) -> Result<(), String> {
    let running = app.state::<Running>();
    let _operation = running.operations.lock().unwrap();
    let snapshot = config(app);
    workspace(&snapshot, Some(id))?;
    stop_sessions(
        app,
        snapshot
            .sessions
            .iter()
            .filter(|session| session.workspace_id == id),
        force,
    )?;
    edit(app, |config| {
        config.sessions.retain(|session| session.workspace_id != id);
        config.workspaces.retain(|workspace| workspace.id != id);
        if config.workspaces.is_empty() {
            config.workspaces = Config::default().workspaces;
        }
        if config.active_workspace == id {
            config.active_workspace = workspace(config, None)?.id.clone();
        }
        Ok(())
    })?;
    running.retain_sessions(app, &config(app));
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct NewSession {
    pub repo: String,
    pub workspace: Option<String>,
    pub name: Option<String>,
    pub cwd: Option<PathBuf>,
    #[serde(flatten)]
    pub launch: LaunchOptions,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LaunchOptions {
    pub mode: Option<Mode>,
    pub thread: Option<String>,
    #[serde(default)]
    pub fork: bool,
    #[serde(default)]
    pub stopped: bool,
    pub rows: Option<u16>,
    pub cols: Option<u16>,
}

pub(super) async fn new_session(app: AppHandle, request: NewSession) -> Result<Session, String> {
    background(move || {
        if request.launch.fork && request.launch.thread.is_none() {
            return Err("Pass --thread to fork a conversation.".into());
        }
        let running = app.state::<Running>();
        let _operation = running.operations.lock().unwrap();
        let config = config(&app);
        let workspace = workspace(&config, request.workspace.as_deref())?;
        let repo = repository(workspace, &request.repo)?;
        let cwd = resolve_checkout(repo, request.cwd.as_deref().unwrap_or(&repo.path))?;
        if let Some(thread) = &request.launch.thread {
            if Uuid::parse_str(thread).is_err() {
                return Err("Invalid conversation ID.".into());
            }
            if !request.launch.fork
                && config
                    .sessions
                    .iter()
                    .any(|session| session.thread_id.as_ref() == Some(thread))
            {
                return Err(
                    "This conversation already has a session. Use session list to find it.".into(),
                );
            }
        }
        if config
            .sessions
            .iter()
            .filter(|session| session.workspace_id == workspace.id)
            .count()
            >= 6
        {
            return Err("Close a session to make room in this workspace.".into());
        }
        let session = Session {
            id: uuid(),
            repo_id: repo.id.clone(),
            workspace_id: workspace.id.clone(),
            name: request.name.unwrap_or_else(|| {
                if cwd == repo.path {
                    repo.name.clone()
                } else {
                    filename(&cwd)
                }
            }),
            cwd,
            thread_id: request
                .launch
                .thread
                .clone()
                .filter(|_| !request.launch.fork),
        };
        edit(&app, |config| {
            let index = config.sessions.iter().rposition(|item| {
                item.workspace_id == session.workspace_id && item.repo_id == session.repo_id
            });
            let index = index.map_or(config.sessions.len(), |index| index + 1);
            config.sessions.insert(index, session.clone());
            register_checkout(config, &session)?;
            Ok(())
        })?;
        if !request.launch.stopped {
            start_locked(&app, &session.id, request.launch)
                .map_err(|error| format!("Session {} was added. {error}", session.id))?;
        }
        Ok(session)
    })
    .await
}

fn register_checkout(config: &mut Config, session: &Session) -> Result<(), String> {
    let repo = workspace_mut(config, Some(&session.workspace_id))?
        .repositories
        .iter_mut()
        .find(|repo| repo.id == session.repo_id)
        .ok_or("Repository no longer exists.")?;
    repo.expanded = true;
    repo.last_opened_at = Some(now());
    if !repo.history_paths.contains(&session.cwd) {
        repo.history_paths.push(session.cwd.clone());
    }
    Ok(())
}

fn resolve_checkout(repo: &Repository, cwd: &Path) -> Result<PathBuf, String> {
    let cwd = if repo.plain_folder {
        cwd.canonicalize().map_err(|error| error.to_string())?
    } else {
        same_checkout_family(&repo.path, cwd)?
    };
    if !cwd.is_dir() || (repo.plain_folder && cwd != repo.path) {
        return Err("Choose a checkout belonging to this folder.".into());
    }
    Ok(cwd)
}

pub(super) async fn start(
    app: AppHandle,
    id: String,
    launch: LaunchOptions,
) -> Result<TerminalInfo, String> {
    background(move || {
        let running = app.state::<Running>();
        let _operation = running.operations.lock().unwrap();
        start_locked(&app, &id, launch)
    })
    .await
}

fn start_locked(app: &AppHandle, id: &str, options: LaunchOptions) -> Result<TerminalInfo, String> {
    let mode = options.mode.unwrap_or(Mode::Codex);
    if options.fork && options.thread.is_none() {
        return Err("Pass --thread to fork a conversation.".into());
    }
    if mode != Mode::Codex && options.thread.is_some() {
        return Err("A conversation requires Codex mode.".into());
    }
    let token = uuid();
    launch_locked(
        app,
        TerminalRequest {
            id: id.into(),
            token: token.clone(),
            mode,
            thread_id: options.thread,
            fork: options.fork,
            rows: options.rows.unwrap_or(24),
            cols: options.cols.unwrap_or(100),
        },
        None,
    )?;
    let info = TerminalInfo {
        id: id.into(),
        token,
        mode,
    };
    let _ = app.emit("terminal-started", terminal_snapshot(app, &info));
    Ok(info)
}

fn stop_sessions<'a>(
    app: &AppHandle,
    sessions: impl Iterator<Item = &'a Session>,
    force: bool,
) -> Result<(), String> {
    let ids: Vec<_> = sessions.map(|session| session.id.as_str()).collect();
    if !force
        && app
            .state::<Running>()
            .sessions
            .lock()
            .unwrap()
            .iter()
            .any(|(id, session)| {
                ids.contains(&id.as_str()) && session.state.status.has_active_prompt()
            })
    {
        return Err("A Codex prompt is active. Pass --force to stop it.".into());
    }
    for id in ids {
        if !stop_locked(app, id, !force, true)? {
            return Err(format!(
                "A Codex prompt is active in {id}. Pass --force to stop it."
            ));
        }
    }
    Ok(())
}

pub(super) fn close_sessions(
    app: &AppHandle,
    ids: &[String],
    workspace_id: Option<&str>,
    force: bool,
) -> Result<Vec<String>, String> {
    let running = app.state::<Running>();
    let _operation = running.operations.lock().unwrap();
    let snapshot = config(app);
    let ids = if ids.is_empty() {
        let id = &workspace(&snapshot, workspace_id)?.id;
        snapshot
            .sessions
            .iter()
            .filter(|session| &session.workspace_id == id)
            .map(|session| session.id.clone())
            .collect()
    } else {
        for id in ids {
            snapshot.session_repository(id)?;
        }
        ids.to_vec()
    };
    stop_sessions(
        app,
        snapshot
            .sessions
            .iter()
            .filter(|session| ids.contains(&session.id)),
        force,
    )?;
    let removed = edit(app, |config| {
        config.sessions.retain(|session| !ids.contains(&session.id));
        Ok(ids)
    })?;
    running.retain_sessions(app, &config(app));
    Ok(removed)
}

pub(super) fn move_session(
    app: &AppHandle,
    id: &str,
    cwd: &Path,
    force: bool,
) -> Result<Session, String> {
    let running = app.state::<Running>();
    let _operation = running.operations.lock().unwrap();
    let snapshot = config(app);
    let (session, repo) = snapshot.session_repository(id)?;
    let cwd = resolve_checkout(repo, cwd)?;
    if cwd == session.cwd {
        return Ok(session.clone());
    }
    if running.sessions.lock().unwrap().contains_key(id) && !force {
        return Err("Stop this terminal first, or pass --force to move it.".into());
    }
    stop_sessions(app, std::iter::once(session), force)?;
    let moved = edit(app, |config| {
        let session = config
            .sessions
            .iter_mut()
            .find(|session| session.id == id)
            .ok_or("Session no longer exists.")?;
        session.cwd = cwd;
        session.thread_id = None;
        let session = session.clone();
        register_checkout(config, &session)?;
        Ok(session)
    })?;
    running.retain_sessions(app, &config(app));
    Ok(moved)
}

pub(super) fn reorder(app: &AppHandle, source: &str, target: &str) -> Result<(), String> {
    edit(app, |config| {
        let (source_session, _) = config.session_repository(source)?;
        let (target_session, _) = config.session_repository(target)?;
        if source_session.workspace_id != target_session.workspace_id {
            return Err("Sessions must be in the same workspace.".into());
        }
        let mut groups: Vec<Vec<Session>> = Vec::new();
        for session in std::mem::take(&mut config.sessions) {
            if let Some(group) = groups.iter_mut().find(|group| {
                group[0].workspace_id == session.workspace_id && group[0].repo_id == session.repo_id
            }) {
                group.push(session);
            } else {
                groups.push(vec![session]);
            }
        }
        let from = groups
            .iter()
            .position(|group| group.iter().any(|session| session.id == source))
            .unwrap();
        let to = groups
            .iter()
            .position(|group| group.iter().any(|session| session.id == target))
            .unwrap();
        if from == to {
            let group = &mut groups[from];
            let from = group
                .iter()
                .position(|session| session.id == source)
                .unwrap();
            let to = group
                .iter()
                .position(|session| session.id == target)
                .unwrap();
            let session = group.remove(from);
            group.insert(to, session);
        } else {
            let group = groups.remove(from);
            groups.insert(to, group);
        }
        config.sessions = groups.into_iter().flatten().collect();
        Ok(())
    })
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TerminalSnapshot {
    #[serde(flatten)]
    pub terminal: TerminalInfo,
    state: LiveState,
    running: bool,
}

fn terminal_snapshot(app: &AppHandle, info: &TerminalInfo) -> TerminalSnapshot {
    let running = app.state::<Running>();
    let sessions = running.sessions.lock().unwrap();
    let session = sessions
        .get(&info.id)
        .filter(|session| session.token == info.token && !session.closing);
    let state = session.map(|session| session.state.clone()).or_else(|| {
        let outputs = running.output.lock().unwrap();
        let output = outputs.get(&info.id)?.lock().unwrap();
        (output.info.token == info.token)
            .then(|| output.final_state.clone())
            .flatten()
    });
    TerminalSnapshot {
        terminal: info.clone(),
        running: session.is_some(),
        state: state.unwrap_or_default(),
    }
}

#[tauri::command]
pub(super) fn workspace_terminals(app: AppHandle) -> Vec<TerminalSnapshot> {
    let running = app.state::<Running>();
    let info: Vec<_> = running
        .output
        .lock()
        .unwrap()
        .values()
        .map(|output| output.lock().unwrap().info.clone())
        .collect();
    info.iter()
        .map(|info| terminal_snapshot(&app, info))
        .collect()
}

pub(super) fn token(app: &AppHandle, id: &str, generation: Option<&str>) -> Result<String, String> {
    let running = app.state::<Running>();
    let sessions = running.sessions.lock().unwrap();
    let session = sessions
        .get(id)
        .filter(|session| !session.closing)
        .ok_or("The terminal is disconnected.")?;
    if generation.is_some_and(|token| token != session.token) {
        return Err("This terminal has been replaced.".into());
    }
    Ok(session.token.clone())
}

pub(super) fn output(
    app: &AppHandle,
    id: &str,
    cursor: Option<u64>,
    generation: Option<&str>,
) -> Result<OutputPage, String> {
    let running = app.state::<Running>();
    let live_token = token(app, id, None).ok();
    let output = running
        .output
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or("Terminal output is unavailable.")?;
    let output = output.lock().unwrap();
    if generation.is_some_and(|token| token != output.info.token) {
        return Err("This terminal has been replaced. Read from the new generation.".into());
    }
    output.page(cursor, live_token.as_ref() == Some(&output.info.token))
}

pub(super) fn thread(app: &AppHandle, id: &str) -> Result<String, String> {
    app.state::<Running>().sessions.lock().unwrap().get(id).and_then(|session| session.state.thread_id.clone())
        .ok_or_else(|| "No structured Codex conversation is attached. Check session status before sending a prompt.".into())
}
