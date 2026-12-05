use super::git::git_path;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct Protection {
    active: HashMap<(PathBuf, bool), usize>,
    busy: HashSet<PathBuf>,
    changing: HashSet<PathBuf>,
}

pub struct CheckoutLease {
    protection: Arc<Mutex<Protection>>,
    key: (PathBuf, bool),
}

pub(super) struct Mutation {
    protection: Arc<Mutex<Protection>>,
    common: PathBuf,
    changing: Option<PathBuf>,
}

impl CheckoutState {
    pub fn protect(&self, cwd: impl AsRef<Path>) -> Result<CheckoutLease, String> {
        self.lease(cwd.as_ref(), true)
    }

    pub fn protect_shell(&self, cwd: impl AsRef<Path>) -> Result<CheckoutLease, String> {
        self.lease(cwd.as_ref(), false)
    }

    fn lease(&self, cwd: &Path, codex: bool) -> Result<CheckoutLease, String> {
        let cwd = cwd.canonicalize().map_err(|err| err.to_string())?;
        let mut guard = self.protection.lock().map_err(|err| err.to_string())?;
        if guard.changing.iter().any(|path| cwd.starts_with(path)) {
            return Err(
                "A Git operation is changing this checkout. Try again when it finishes.".into(),
            );
        }
        let key = (cwd, codex);
        *guard.active.entry(key.clone()).or_insert(0) += 1;
        Ok(CheckoutLease {
            protection: self.protection.clone(),
            key,
        })
    }

    pub(super) fn mutate(
        &self,
        root: &Path,
        changing: Option<&Path>,
        block_shells: bool,
    ) -> Result<Mutation, String> {
        let common = git_path(root, "--git-common-dir")?;
        let mut guard = self.protection.lock().map_err(|err| err.to_string())?;
        if guard.busy.contains(&common) {
            return Err("Another Git operation is running for this repository.".into());
        }
        if let Some(path) = changing {
            if guard
                .active
                .keys()
                .any(|(cwd, codex)| (*codex || block_shells) && cwd.starts_with(path))
            {
                return Err(
                    "Stop the running sessions in this checkout before changing it.".into(),
                );
            }
            guard.changing.insert(path.to_owned());
        }
        guard.busy.insert(common.clone());
        Ok(Mutation {
            protection: self.protection.clone(),
            common,
            changing: changing.map(Path::to_path_buf),
        })
    }
}

impl Drop for CheckoutLease {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.protection.lock() {
            if let Some(count) = guard.active.get_mut(&self.key) {
                *count -= 1;
                if *count == 0 {
                    guard.active.remove(&self.key);
                }
            }
        }
    }
}

impl Drop for Mutation {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.protection.lock() {
            guard.busy.remove(&self.common);
            if let Some(path) = &self.changing {
                guard.changing.remove(path);
            }
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct CheckoutState {
    protection: Arc<Mutex<Protection>>,
}
