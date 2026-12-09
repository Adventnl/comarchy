use super::{value, Params};
use crate::{
    app::automation::{self, LaunchOptions, NewSession},
    checkout::{self, CheckoutState},
    platform::background,
    workspace::{Preferences, RepositorySettings},
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};
use tauri::{AppHandle, Manager};

pub(super) async fn dispatch(app: &AppHandle, command: &str, p: &Params) -> Result<Value, String> {
    let scope = p.optional::<String>("workspace")?;
    let scope = scope.as_deref();
    let config = automation::config(app);
    let repo_id = || p.required::<String>("repo");
    match command {
        "workspace list" => value(
            json!({"activeWorkspace": automation::workspace(&config, None).ok().map(|item| &item.id), "workspaces": config.workspaces }),
        ),
        "workspace show" => value(automation::workspace(&config, scope)?),
        "workspace create" => value(automation::create_workspace(app, p.required("name")?)?),
        "workspace select" => {
            let id: String = p.required("workspace")?;
            value(automation::edit(app, |config| {
                let selected = automation::workspace(config, Some(&id))?.clone();
                config.active_workspace = id;
                Ok(selected)
            })?)
        }
        "workspace rename" => {
            let id: String = p.required("workspace")?;
            let name: String = p.required("name")?;
            if name.trim().is_empty() {
                return Err("Enter a workspace name.".into());
            }
            value(automation::edit(app, |config| {
                let workspace = automation::workspace_mut(config, Some(&id))?;
                workspace.name = name.trim().into();
                Ok(workspace.clone())
            })?)
        }
        "workspace remove" => {
            let id: String = p.required("workspace")?;
            let force = p.flag("force")?;
            let app = app.clone();
            value(background(move || automation::remove_workspace(&app, &id, force)).await?)
        }
        "repo list" => value(&automation::workspace(&config, scope)?.repositories),
        "repo add" | "repo clone" => {
            let target = automation::workspace(&config, scope)?.id.clone();
            let clone = command == "repo clone";
            let parent = if clone { Some(p.path("parent")?) } else { None };
            let items: Vec<String> = p.required(if clone { "urls" } else { "paths" })?;
            if items.is_empty() || items.len() > 50 {
                return Err("Pass between 1 and 50 folders or URLs.".into());
            }
            let open = p.flag("open")?;
            let mut results = Vec::new();
            let mut failed = false;
            for item in items {
                let result = if let Some(parent) = &parent {
                    checkout::git::clone_workspace_repository(item.clone(), parent.clone(), None)
                        .await
                } else if Path::new(&item).is_absolute() {
                    checkout::git::workspace_folder(item.clone()).await
                } else {
                    Err("Folder paths must be absolute.".into())
                };
                let result = match result {
                    Ok(folder) => {
                        let path = folder.path.clone();
                        automation::add_repository(app, folder, Some(&target))
                            .map_err(|error| format!("Folder is at {}. {error}", path.display()))
                    }
                    Err(error) => Err(error),
                };
                match result {
                    Ok(repo) => {
                        let session = if open {
                            automation::new_session(
                                app.clone(),
                                NewSession {
                                    repo: repo.id.clone(),
                                    workspace: Some(target.clone()),
                                    name: None,
                                    cwd: None,
                                    launch: LaunchOptions {
                                        mode: None,
                                        thread: None,
                                        fork: false,
                                        stopped: false,
                                        rows: None,
                                        cols: None,
                                    },
                                },
                            )
                            .await
                            .map(Some)
                        } else {
                            Ok(None)
                        };
                        match session {
                            Ok(session) => results
                                .push(json!({"input": item, "repo": repo, "session": session})),
                            Err(error) => {
                                failed = true;
                                results.push(json!({"input": item, "repo": repo, "error": error}));
                            }
                        }
                    }
                    Err(error) => {
                        failed = true;
                        results.push(json!({"input": item, "error": error}));
                    }
                }
            }
            value(json!({ "ok": !failed, "results": results }))
        }
        "repo remove" => {
            let scope = scope.map(str::to_owned);
            let repos: Vec<String> = p.required("repos")?;
            if repos.is_empty() {
                return Err("Provide at least one repository ID or path.".into());
            }
            let force = p.flag("force")?;
            let app = app.clone();
            value(
                background(move || {
                    automation::remove_repositories(&app, &repos, scope.as_deref(), force)
                })
                .await?,
            )
        }
        "repo clean" => {
            let repo = automation::repository(automation::workspace(&config, scope)?, &repo_id()?)?;
            if repo.plain_folder {
                return Err("Cleanup requires a Git checkout.".into());
            }
            let cwd = repo
                .path
                .to_str()
                .ok_or("Path is not valid Unicode.")?
                .into();
            value(
                checkout::clean::clean(
                    app.state::<CheckoutState>().inner().clone(),
                    cwd,
                    p.flag("all")?,
                    p.flag("apply")?,
                )
                .await?,
            )
        }
        "repo expand" | "repo collapse" | "repo settings" => {
            let id = repo_id()?;
            let patch: Option<Value> = p.optional("patch")?;
            if command == "repo settings" && patch.is_none() {
                return value(
                    &automation::repository(automation::workspace(&config, scope)?, &id)?.settings,
                );
            }
            automation::edit(app, |config| {
                let workspace = automation::workspace_mut(config, scope)?;
                let id = automation::repository(workspace, &id)?.id.clone();
                let repo = workspace
                    .repositories
                    .iter_mut()
                    .find(|repo| repo.id == id)
                    .unwrap();
                if let Some(patch) = patch {
                    repo.settings = update::<RepositorySettings>(&repo.settings, patch)?;
                    return value(&repo.settings);
                }
                repo.expanded = command == "repo expand";
                value(repo)
            })
        }
        "settings show" => value(config.preferences),
        "settings update" => {
            let patch: Value = p.required("patch")?;
            value(automation::edit(app, |config| {
                let updated: Preferences = update(&config.preferences, patch)?;
                if !matches!(
                    updated.multiline_key.as_str(),
                    "native" | "shift" | "option"
                ) {
                    return Err("multilineKey must be native, shift, or option.".into());
                }
                config.preferences = updated;
                Ok(config.preferences.clone())
            })?)
        }
        "layout show" => value(
            json!({"layout": config.layout, "sidebarHidden": config.sidebar_hidden, "split": config.split}),
        ),
        "layout set" => {
            let layout: Option<String> = p.optional("layout")?;
            let sidebar_hidden: Option<bool> = p.optional("sidebarHidden")?;
            let splits: Option<BTreeMap<String, Vec<f64>>> = p.optional("split")?;
            if layout
                .as_ref()
                .is_some_and(|layout| !matches!(layout.as_str(), "wide" | "tall" | "tabs"))
            {
                return Err("Layout must be wide, tall, or tabs.".into());
            }
            if splits.as_ref().is_some_and(|splits| {
                splits.values().any(|sizes| {
                    !(2..=6).contains(&sizes.len())
                        || sizes.iter().any(|size| !size.is_finite() || *size <= 0.0)
                })
            }) {
                return Err("Each split needs two to six positive sizes.".into());
            }
            automation::edit(app, |config| {
                if let Some(layout) = layout {
                    config.layout = layout;
                }
                if let Some(hidden) = sidebar_hidden {
                    config.sidebar_hidden = hidden;
                }
                if let Some(splits) = splits {
                    config.split.extend(splits);
                }
                value(
                    json!({"layout": config.layout, "sidebarHidden": config.sidebar_hidden, "split": config.split}),
                )
            })
        }
        _ => Err(format!("Unknown command {command:?}.")),
    }
}

fn update<T: DeserializeOwned + Serialize>(existing: &T, patch: Value) -> Result<T, String> {
    let mut next = value(existing)?;
    let patch = patch
        .as_object()
        .ok_or("Settings patch must be a JSON object.")?;
    let fields = next.as_object_mut().ok_or("Settings are unavailable.")?;
    for (key, entry) in patch {
        let field = fields
            .get_mut(key)
            .ok_or_else(|| format!("Unknown setting {key:?}."))?;
        field.clone_from(entry);
    }
    serde_json::from_value(next).map_err(|error| error.to_string())
}
