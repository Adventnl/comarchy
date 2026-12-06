use super::Config;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::PathBuf,
    sync::Mutex,
};

pub struct WorkspaceStore {
    path: PathBuf,
    config: Mutex<Config>,
}

impl WorkspaceStore {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let config = match fs::read(&path) {
            Ok(bytes) => {
                let mut persisted: Config = serde_json::from_slice(&bytes)
                    .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
                persisted.sessions.clear();
                persisted.revision = 0;
                persisted
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(error) => return Err(error.to_string()),
        };
        Ok(Self {
            path,
            config: Mutex::new(config),
        })
    }

    pub fn get(&self) -> Config {
        self.read(Config::clone)
    }

    pub fn read<T>(&self, project: impl FnOnce(&Config) -> T) -> T {
        project(&self.config.lock().unwrap())
    }

    pub fn save(&self, mut next: Config) -> Result<(), String> {
        let mut current = self.config.lock().unwrap();
        if next.revision != current.revision {
            return Err("The workspace changed. Try the action again.".into());
        }
        let mut threads = HashMap::with_capacity(current.sessions.len());
        for session in &current.sessions {
            threads
                .entry((session.id.as_str(), session.cwd.as_path()))
                .or_insert(&session.thread_id);
        }
        let mut ids = HashSet::with_capacity(next.sessions.len());
        for session in &mut next.sessions {
            if !ids.insert(session.id.as_str()) {
                return Err("Duplicate session ID.".into());
            }
            if let Some(thread) = threads.get(&(session.id.as_str(), session.cwd.as_path())) {
                session.thread_id.clone_from(thread);
            }
        }
        self.commit(&mut current, next)
    }

    pub fn edit<T>(
        &self,
        edit: impl FnOnce(&mut Config) -> Result<T, String>,
    ) -> Result<(Config, T), String> {
        let mut current = self.config.lock().unwrap();
        let mut next = current.clone();
        let response = edit(&mut next)?;
        self.commit(&mut current, next)?;
        Ok((current.clone(), response))
    }

    fn commit(&self, current: &mut Config, mut next: Config) -> Result<(), String> {
        let revision = current.revision + 1;
        let sessions = std::mem::take(&mut next.sessions);
        next.revision = 0;
        self.persist(&next)?;
        next.sessions = sessions;
        next.revision = revision;
        *current = next;
        Ok(())
    }

    pub fn set_thread(&self, id: &str, thread: Option<&str>) {
        let mut current = self.config.lock().unwrap();
        if let Some(session) = current.sessions.iter_mut().find(|session| session.id == id) {
            session.thread_id = thread.map(str::to_owned);
        }
    }

    fn persist(&self, config: &Config) -> Result<(), String> {
        let directory = self.path.parent().ok_or("Workspace path has no parent.")?;
        fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let mut file =
            tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
        serde_json::to_writer_pretty(file.as_file_mut(), config)
            .map_err(|error| error.to_string())?;
        file.write_all(b"\n").map_err(|error| error.to_string())?;
        file.as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        file.persist(&self.path)
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::model::Session;

    fn config_with_session() -> Config {
        Config {
            sessions: vec![Session {
                id: "session".into(),
                workspace_id: "default".into(),
                repo_id: "repo".into(),
                cwd: "/checkout".into(),
                name: "Session".into(),
                thread_id: None,
            }],
            ..Config::default()
        }
    }

    #[test]
    fn stale_save_keeps_live_thread_until_checkout_changes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.json");
        let store = WorkspaceStore::open(path).unwrap();
        let mut stale = config_with_session();
        store.save(stale.clone()).unwrap();
        stale.revision += 1;
        store.set_thread("session", Some("active-thread"));
        store.save(stale.clone()).unwrap();
        assert_eq!(
            store.get().sessions[0].thread_id.as_deref(),
            Some("active-thread")
        );

        stale.revision += 1;
        stale.sessions[0].cwd = "/another-checkout".into();
        store.save(stale).unwrap();
        assert_eq!(store.get().sessions[0].thread_id, None);
    }

    #[test]
    fn stale_desktop_save_cannot_replace_a_cli_change() {
        let directory = tempfile::tempdir().unwrap();
        let store = WorkspaceStore::open(directory.path().join("workspace.json")).unwrap();
        let stale = store.get();
        store
            .edit(|config| {
                config.sidebar_hidden = true;
                Ok(())
            })
            .unwrap();
        assert!(store.save(stale).is_err());
        assert!(store.get().sidebar_hidden);
    }

    #[test]
    fn terminal_sessions_are_only_available_in_the_running_process() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.json");
        let mut config = config_with_session();
        config.sidebar_hidden = true;
        // Older versions wrote their terminal list to the workspace file.
        fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
        let store = WorkspaceStore::open(path.clone()).unwrap();
        assert!(store.get().sessions.is_empty());
        assert!(store.get().sidebar_hidden);

        store.save(config).unwrap();
        assert_eq!(store.get().sessions.len(), 1);
        let disk: Config = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert!(disk.sessions.is_empty());
        assert!(disk.sidebar_hidden);
    }

    #[test]
    fn stale_save_does_not_restore_a_cleared_thread() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.json");
        let store = WorkspaceStore::open(path).unwrap();
        store.save(config_with_session()).unwrap();
        store.set_thread("session", Some("saved"));
        let stale = store.get();

        store.set_thread("session", None);
        store.save(stale).unwrap();
        assert_eq!(store.get().sessions[0].thread_id, None);
    }
}
