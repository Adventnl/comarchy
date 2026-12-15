use super::{value, Params};
use crate::{
    app::{automation, commands, terminals},
    checkout::{self, actions::GitAction, CheckoutState},
    platform::background,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{path::Path, sync::mpsc, time::Duration};
use tauri::{ipc::Channel, AppHandle, Manager};

pub(super) async fn dispatch(app: &AppHandle, command: &str, p: &Params) -> Result<Value, String> {
    let session = p.optional::<String>("session")?;
    let cwd = if let Some(id) = &session {
        let config = automation::config(app);
        let (session, _) = config.session_repository(id)?;
        session
            .cwd
            .to_str()
            .ok_or("Path is not valid Unicode.")?
            .to_owned()
    } else {
        p.path("cwd")?
    };
    let checkout = app.state::<CheckoutState>();
    let branch = || p.required::<String>("branch");
    let path = || p.required::<String>("path");
    let confirmed = || p.flag("yes");
    let progress = || Channel::new(|_| Ok(()));
    match command {
        "clean" => value(
            checkout::clean::clean(
                checkout.inner().clone(),
                cwd,
                p.flag("all")?,
                p.flag("apply")?,
            )
            .await?,
        ),
        "git status" => value(checkout::status::checkout_status(cwd).await?),
        "branch current" => value(checkout::branches::checkout_branch(cwd).await?),
        "branch list" => value(
            checkout::branches::listing::checkout_branches(
                cwd,
                p.optional("query")?.unwrap_or_default(),
                p.optional("offset")?.unwrap_or(0),
            )
            .await?,
        ),
        "branch fetch" => {
            value(checkout::branches::checkout_fetch_branches(cwd, checkout, progress()).await?)
        }
        "branch switch" => {
            let branch = branch()?;
            if let Some(id) = &session {
                if automation::token(app, id, None).is_ok() {
                    if !p.flag("force")? {
                        return Err(
                            "Stop this terminal first, or pass --force to switch branches.".into(),
                        );
                    }
                    terminals::stop_terminal(app.clone(), id.clone(), false, Some(true)).await?;
                }
            }
            let cwd = checkout::branches::checkout_switch_branch(cwd, branch, checkout, progress())
                .await?;
            if let Some(id) = session {
                let app = app.clone();
                return value(
                    background(move || automation::move_session(&app, &id, Path::new(&cwd), false))
                        .await?,
                );
            }
            value(cwd)
        }
        "branch merge" => {
            if !confirmed()? {
                return Err("Review your changes before merging, then pass --yes.".into());
            }
            let branch = branch()?;
            let name = p.optional("name")?.unwrap_or_else(|| branch.clone());
            value(
                commands::checkout_pr_merge(
                    app.clone(),
                    cwd,
                    branch,
                    p.required("base")?,
                    name,
                    progress(),
                )
                .await?,
            )
        }
        "worktree list" => {
            value(checkout::worktrees::checkout_worktrees(cwd, Some(p.flag("dirty")?)).await?)
        }
        "worktree create" => value(
            checkout::worktrees::checkout_worktree_create(
                cwd,
                p.path("path")?,
                branch()?,
                p.optional("base")?,
                checkout,
            )
            .await?,
        ),
        "worktree remove" => {
            let path = p.path("path")?;
            let canonical = Path::new(&path)
                .canonicalize()
                .map_err(|err| err.to_string())?;
            if automation::config(app)
                .sessions
                .iter()
                .any(|session| session.cwd == canonical)
            {
                return Err("Close the sessions assigned to this worktree first.".into());
            }
            value(
                checkout::worktrees::checkout_worktree_remove(
                    cwd,
                    path,
                    confirmed()?,
                    Some(p.flag("force")?),
                    checkout,
                )
                .await?,
            )
        }
        "files tree" => value(
            checkout::explorer::checkout_tree(
                cwd,
                p.optional("directory")?.unwrap_or_default(),
                p.flag("hidden")?,
                p.flag("ignored")?,
                None,
            )
            .await?,
        ),
        "files search" => value(
            checkout::explorer::search::checkout_search(
                cwd,
                p.required("query")?,
                p.flag("hidden")?,
                p.flag("ignored")?,
                None,
            )
            .await?,
        ),
        "files preview" => {
            value(checkout::explorer::files::checkout_preview(cwd, path()?, None).await?)
        }
        "files media" => value(
            json!({"base64": STANDARD.encode(checkout::explorer::files::preview_media(cwd, path()?, false).await?) }),
        ),
        "files reveal" => {
            value(checkout::explorer::files::checkout_reveal(cwd, path()?, None).await?)
        }
        "files watch" => {
            let seconds: u64 = p.optional("timeout")?.unwrap_or(30);
            if !(1..=60).contains(&seconds) {
                return Err("Watch timeout must be between 1 and 60 seconds.".into());
            }
            background(move || {
                let root = checkout::git::root_for(Path::new(&cwd))?;
                let (send, receive) = mpsc::sync_channel(1);
                let _watcher = checkout::watch::start_watch(&root, move || {
                    let _ = send.try_send(());
                })?;
                let changed = receive.recv_timeout(Duration::from_secs(seconds)).is_ok();
                value(json!({"cwd": root, "changed": changed}))
            })
            .await
        }
        _ => {
            let action = match command {
                "git stage" => GitAction::Stage {
                    path: path()?,
                    old_path: p.optional("oldPath")?,
                },
                "git unstage" => GitAction::Unstage {
                    path: path()?,
                    old_path: p.optional("oldPath")?,
                },
                "git stage-all" => GitAction::StageAll,
                "git unstage-all" => GitAction::UnstageAll,
                "git discard" => GitAction::Discard {
                    path: path()?,
                    untracked: p.flag("untracked")?,
                    confirmed: confirmed()?,
                },
                "git diff" => GitAction::Diff {
                    path: path()?,
                    old_path: p.optional("oldPath")?,
                    staged: p.flag("staged")?,
                    untracked: p.flag("untracked")?,
                },
                "git commit" => GitAction::Commit {
                    message: p.required("message")?,
                },
                "git fetch" => GitAction::Fetch,
                "git pull" => GitAction::Pull {
                    confirmed: confirmed()?,
                },
                "git push" => GitAction::Push,
                "git stash" => GitAction::Stash {
                    message: p.optional("message")?.unwrap_or_default(),
                    confirmed: confirmed()?,
                },
                "git stash-pop" => GitAction::StashPop {
                    confirmed: confirmed()?,
                },
                "git history" => GitAction::History,
                "git compare" => GitAction::Compare { branch: branch()? },
                "branch create" => GitAction::CreateBranch { branch: branch()? },
                _ => return Err(format!("Unknown command {command:?}.")),
            };
            value(
                checkout::actions::checkout_git(cwd, action, checkout, app.state(), progress())
                    .await?,
            )
        }
    }
}
