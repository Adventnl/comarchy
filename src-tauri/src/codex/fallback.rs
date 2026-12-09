use super::{HasWindow, HistoryPage, HistoryThread, Observe};
use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

pub fn run_supervisor_if_requested() {}

#[derive(Default)]
pub struct CodexManager {}

impl CodexManager {
    pub fn open(
        &self,
        _: &Path,
        _: &str,
        _: &Path,
        _: Option<String>,
        _: Observe,
        _: HasWindow,
    ) -> Result<String, String> {
        Err("Structured Codex control is unavailable on this platform.".into())
    }

    pub fn trust_standalone_checkout(
        &self,
        _: &Path,
        _: &Path,
        _: &HashMap<OsString, OsString>,
    ) -> Result<(), String> {
        Err("Saving Codex folder trust is unavailable on this platform.".into())
    }

    pub fn set_unattended(&self, _: bool) {}

    pub fn close(&self, _: &str) {}

    pub fn shutdown(&self) {}

    pub fn send(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err("Use the terminal to send an instruction.".into())
    }

    pub fn answer(
        &self,
        _: &str,
        _: String,
        _: std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        Err("Answer in the terminal.".into())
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
