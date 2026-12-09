mod types;
pub(crate) use types::{HistoryPage, HistoryThread, LiveState, Status};

use std::sync::Arc;
pub(crate) const DEFAULT_MODE_QUESTIONS: &str = "features.default_mode_request_user_input=true";
type Observe = Arc<dyn Fn(LiveState) + Send + Sync>;
type HasWindow = Arc<dyn Fn() -> bool + Send + Sync>;

#[cfg(unix)]
mod manager;
#[cfg(unix)]
mod protocol;
#[cfg(unix)]
mod question;
#[cfg(unix)]
mod relay;
#[cfg(unix)]
mod server;
#[cfg(unix)]
mod thread_state;
#[cfg(unix)]
mod unattended;

#[cfg(unix)]
pub(crate) use {manager::CodexManager, server::run_supervisor_if_requested};

#[cfg(unix)]
fn rollout_path(thread: &serde_json::Value) -> Option<&std::path::Path> {
    thread["path"].as_str().map(std::path::Path::new)
}

#[cfg(unix)]
fn has_saved_rollout(path: &std::path::Path) -> bool {
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
}
#[cfg(not(unix))]
mod fallback;
#[cfg(not(unix))]
pub(crate) use fallback::{run_supervisor_if_requested, CodexManager};
