mod types;
pub(crate) use types::{HistoryPage, HistoryThread, LiveState, Status};

use std::sync::Arc;
type Observe = Arc<dyn Fn(LiveState) + Send + Sync>;

#[cfg(unix)]
mod manager;
#[cfg(unix)]
mod protocol;
#[cfg(unix)]
mod relay;
#[cfg(unix)]
mod server;
#[cfg(unix)]
mod thread_state;

#[cfg(unix)]
pub(crate) use {manager::CodexManager, server::run_supervisor_if_requested};
#[cfg(not(unix))]
mod fallback;
#[cfg(not(unix))]
pub(crate) use fallback::{run_supervisor_if_requested, CodexManager};
