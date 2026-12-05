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
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| format!("Could not read {}: {error}", path.display()))?,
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
        self.persist(&next)?;
        *current = next;
        Ok(())
    }

    pub fn set_thread(&self, id: &str, thread: Option<&str>) -> Result<(), String> {
        let mut current = self.config.lock().unwrap();
        let Some(index) = current.sessions.iter().position(|session| session.id == id) else {
            return Ok(());
        };
        let session = &mut current.sessions[index];
        if session.thread_id.as_deref() == thread {
            return Ok(());
        }
        let previous = std::mem::replace(&mut session.thread_id, thread.map(str::to_owned));
        let result = self.persist(&current);
        if result.is_err() {
            current.sessions[index].thread_id = previous;
        }
        result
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
    fn stale_save_keeps_persisted_thread_until_checkout_changes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.json");
        let store = WorkspaceStore::open(path.clone()).unwrap();
        let mut stale = config_with_session();
        store.save(stale.clone()).unwrap();
        store.set_thread("session", Some("active-thread")).unwrap();
        store.save(stale.clone()).unwrap();
        let persisted = WorkspaceStore::open(path).unwrap().get();
        assert_eq!(
            persisted.sessions[0].thread_id.as_deref(),
            Some("active-thread")
        );

        stale.sessions[0].cwd = "/another-checkout".into();
        store.save(stale).unwrap();
        assert_eq!(store.get().sessions[0].thread_id, None);
    }

    #[test]
    fn failed_thread_persist_restores_the_in_memory_value() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.json");
        let store = WorkspaceStore::open(path.clone()).unwrap();
        store.save(config_with_session()).unwrap();
        store.set_thread("session", Some("saved")).unwrap();

        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(store.set_thread("session", None).is_err());
        assert_eq!(store.get().sessions[0].thread_id.as_deref(), Some("saved"));
    }

    #[test]
    fn stale_save_does_not_restore_a_cleared_thread() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.json");
        let store = WorkspaceStore::open(path.clone()).unwrap();
        store.save(config_with_session()).unwrap();
        store.set_thread("session", Some("saved")).unwrap();
        let stale = store.get();

        store.set_thread("session", None).unwrap();
        store.save(stale).unwrap();
        assert_eq!(
            WorkspaceStore::open(path).unwrap().get().sessions[0].thread_id,
            None
        );
    }
}
