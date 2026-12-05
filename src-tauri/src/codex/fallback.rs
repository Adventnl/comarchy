use super::{HistoryPage, HistoryThread, Observe};
use std::path::{Path, PathBuf};

pub fn run_supervisor_if_requested() {}

#[derive(Default)]
pub struct CodexManager {}

impl CodexManager {
    pub fn open(&self, _: &Path, _: &str, _: &Path, _: Observe) -> Result<String, String> {
        Err("Structured Codex control is unavailable on this platform.".into())
    }

    pub fn close(&self, _: &str) {}

    pub fn shutdown(&self) {}

    pub fn send(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err("Use the terminal to send an instruction.".into())
    }

    pub fn history(
        &self,
        _: &Path,
        _: &[String],
        _: Option<&str>,
        _: Option<&str>,
    ) -> Result<HistoryPage, String> {
        Err("Use Codex resume in the terminal to access history.".into())
    }

    pub fn inspect(&self, _: &Path, _: &str) -> Result<HistoryThread, String> {
        Err("Codex history is unavailable on this platform.".into())
    }

    pub fn saved_rollout(&self, _: &Path, _: &str) -> Option<PathBuf> {
        None
    }
}
