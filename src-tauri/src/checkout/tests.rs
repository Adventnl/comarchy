use super::{
    actions::{self, GitAction, GitReply},
    explorer::{read_tree, search::search, TreeReply},
    git::{git, index_lock, MAX_GIT_OUTPUT},
    status::get_status,
    watch::start_watch,
    worktrees::list_worktrees,
    CheckoutState,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

fn perform_git(state: &CheckoutState, root: &Path, action: GitAction) -> Result<GitReply, String> {
    actions::perform_git(
        state,
        root,
        action,
        &crate::workspace::Preferences::default(),
    )
}

pub(super) fn run(path: &Path, args: &[&str]) {
    git(path, args, false, None, MAX_GIT_OUTPUT)
        .unwrap()
        .checked(&[0])
        .unwrap();
}

pub(super) fn fixture() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("checkout");
    fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    run(&root, &["init", "-b", "main"]);
    run(&root, &["config", "user.email", "test@example.invalid"]);
    run(&root, &["config", "user.name", "Comarchy Test"]);
    run(&root, &["config", "commit.gpgsign", "false"]);
    run(&root, &["config", "core.hooksPath", ".git/disabled-hooks"]);
    (temp, root)
}

#[test]
fn explorer_keeps_tracked_files_inside_ignored_directories() {
    let (_temp, root) = fixture();
    fs::write(root.join(".gitignore"), "dist/\nonly-ignored/\n").unwrap();
    fs::write(root.join(".hidden"), "hidden").unwrap();
    fs::create_dir(root.join("dist")).unwrap();
    fs::create_dir(root.join("only-ignored")).unwrap();
    fs::write(root.join("dist/中文[1].txt"), "tracked").unwrap();
    fs::write(root.join("dist/中文[2].txt"), "ignored").unwrap();
    fs::write(root.join("only-ignored/file.txt"), "ignored").unwrap();
    run(&root, &["add", "--force", "--", "dist/中文[1].txt"]);
    let names = |result: TreeReply| {
        result
            .entries
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(read_tree(&root, "", false, false).unwrap()), ["dist"]);
    assert_eq!(
        names(read_tree(&root, "dist", false, false).unwrap()),
        ["dist/中文[1].txt"]
    );
    assert_eq!(
        names(read_tree(&root, "", true, true).unwrap()),
        ["dist", "only-ignored", ".gitignore", ".hidden"]
    );
    assert_eq!(
        names(search(&root, "中文", false, false).unwrap()),
        ["dist/中文[1].txt"]
    );
    assert_eq!(
        names(search(&root, "中文", false, true).unwrap()),
        ["dist/中文[1].txt", "dist/中文[2].txt"]
    );
}

#[test]
fn git_changes_use_literal_names_and_preserve_unstaged_content() {
    let (_temp, root) = fixture();
    let state = CheckoutState::default();
    let old = "-old [name].txt";
    let new = if cfg!(windows) {
        "new name 中文.txt"
    } else {
        "new name\n中文.txt"
    };
    fs::write(root.join(old), "first\n").unwrap();
    perform_git(
        &state,
        &root,
        GitAction::Stage {
            path: old.into(),
            old_path: None,
        },
    )
    .unwrap();
    let staged = get_status(&root).unwrap();
    assert!(staged.unborn);
    assert_eq!(staged.changes[0].staged, Some('A'));
    fs::write(root.join(old), "modified before initial commit\n").unwrap();
    perform_git(&state, &root, GitAction::UnstageAll).unwrap();
    assert_eq!(
        fs::read_to_string(root.join(old)).unwrap(),
        "modified before initial commit\n"
    );
    assert!(get_status(&root)
        .unwrap()
        .changes
        .iter()
        .any(|change| change.path == old && change.untracked));
    perform_git(&state, &root, GitAction::StageAll).unwrap();
    perform_git(
        &state,
        &root,
        GitAction::Commit {
            message: "Initial".into(),
        },
    )
    .unwrap();
    run(&root, &["mv", "--", old, new]);
    let snapshot = get_status(&root).unwrap();
    let rename = &snapshot.changes[0];
    assert_eq!(rename.path, new);
    assert_eq!(rename.old_path.as_deref(), Some(old));
    assert_eq!(rename.staged, Some('R'));
    let diff = perform_git(
        &state,
        &root,
        GitAction::Diff {
            path: new.into(),
            old_path: Some(old.into()),
            staged: true,
            untracked: false,
        },
    )
    .unwrap();
    assert!(diff.text.contains("rename from"));
    perform_git(
        &state,
        &root,
        GitAction::Unstage {
            path: new.into(),
            old_path: Some(old.into()),
        },
    )
    .unwrap();
    assert!(root.join(new).is_file());
    assert!(!root.join(old).exists());
    assert!(perform_git(
        &state,
        &root,
        GitAction::Discard {
            path: new.into(),
            untracked: true,
            confirmed: false,
        }
    )
    .is_err());
    assert!(root.join(new).exists());
    perform_git(
        &state,
        &root,
        GitAction::Discard {
            path: new.into(),
            untracked: true,
            confirmed: true,
        },
    )
    .unwrap();
    assert!(!root.join(new).exists());
    perform_git(
        &state,
        &root,
        GitAction::Discard {
            path: old.into(),
            untracked: false,
            confirmed: true,
        },
    )
    .unwrap();
    assert!(root.join(old).exists());
    assert!(get_status(&root).unwrap().changes.is_empty());
}

#[test]
fn conflicts_locks_and_active_worktrees_remain_visible() {
    let (temp, root) = fixture();
    let state = CheckoutState::default();
    fs::write(root.join("conflict.txt"), "start\n").unwrap();
    fs::write(root.join(".gitignore"), ".env\n").unwrap();
    run(&root, &["add", "--", "conflict.txt", ".gitignore"]);
    run(&root, &["commit", "-m", "Initial"]);
    let worktree = temp.path().canonicalize().unwrap().join("agent checkout");
    run(
        &root,
        &[
            "worktree",
            "add",
            "-b",
            "agent",
            "--",
            worktree.to_str().unwrap(),
        ],
    );
    let lease = state.protect(&worktree).unwrap();
    assert!(state.mutate(&root, Some(&worktree), true).is_err());
    assert!(state.mutate(&worktree, Some(&worktree), false).is_err());
    assert!(state.mutate(&root, Some(&root), false).is_ok());
    drop(lease);
    let mutation = state.mutate(&root, Some(&worktree), true).unwrap();
    assert!(state.protect_shell(&worktree).is_err());
    drop(mutation);
    fs::write(worktree.join(".env"), "unsaved").unwrap();
    let trees = list_worktrees(&root, true).unwrap();
    assert!(trees[0].main);
    assert_eq!(trees[1].branch.as_deref(), Some("agent"));
    assert_eq!(trees[1].dirty, Some(true));
    fs::write(index_lock(&worktree).unwrap(), "").unwrap();
    assert!(get_status(&worktree).unwrap().locked);
    assert!(perform_git(&state, &worktree, GitAction::StageAll).is_err());
    assert!(index_lock(&worktree).unwrap().exists());
    fs::remove_file(index_lock(&worktree).unwrap()).unwrap();
    fs::write(worktree.join("conflict.txt"), "agent\n").unwrap();
    run(&worktree, &["commit", "-am", "agent"]);
    fs::write(root.join("conflict.txt"), "main\n").unwrap();
    run(&root, &["commit", "-am", "main"]);
    assert_eq!(
        git(&root, &["merge", "agent"], false, None, MAX_GIT_OUTPUT)
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    let status = get_status(&root).unwrap();
    assert_eq!(status.changes.len(), 1);
    assert!(status.changes[0].conflict);
    assert_eq!(status.changes[0].path, "conflict.txt");
}

#[test]
fn fetch_pull_and_push_are_separate_operations() {
    let (temp, root) = fixture();
    let state = CheckoutState::default();
    let remote = temp.path().join("remote.git");
    let other = temp.path().join("other checkout");
    let as_str = |path: PathBuf| path.into_os_string().into_string().unwrap();
    let remote = as_str(remote);
    run(&root, &["init", "--bare", "--initial-branch=main", &remote]);
    run(&root, &["config", "push.autoSetupRemote", "true"]);
    run(&root, &["remote", "add", "origin", &remote]);
    fs::write(root.join("message.txt"), "initial\n").unwrap();
    perform_git(&state, &root, GitAction::StageAll).unwrap();
    perform_git(
        &state,
        &root,
        GitAction::Commit {
            message: "Initial".into(),
        },
    )
    .unwrap();
    assert!(git(
        Path::new(&remote),
        &["rev-parse", "--verify", "refs/heads/main"],
        true,
        None,
        MAX_GIT_OUTPUT
    )
    .unwrap()
    .checked(&[0])
    .is_err());
    perform_git(&state, &root, GitAction::Push).unwrap();
    run(&root, &["clone", "--", &remote, other.to_str().unwrap()]);
    run(&other, &["config", "user.email", "test@example.invalid"]);
    run(&other, &["config", "user.name", "Comarchy Test"]);
    run(&other, &["config", "commit.gpgsign", "false"]);
    run(&other, &["config", "core.hooksPath", ".git/disabled-hooks"]);
    fs::write(other.join("message.txt"), "from other checkout\n").unwrap();
    run(&other, &["commit", "-am", "Second"]);
    run(&other, &["push"]);
    perform_git(&state, &root, GitAction::Fetch).unwrap();
    assert_eq!(get_status(&root).unwrap().behind, 1);
    assert_eq!(
        fs::read_to_string(root.join("message.txt")).unwrap(),
        "initial\n"
    );
    assert!(perform_git(&state, &root, GitAction::Pull { confirmed: false }).is_err());
    perform_git(&state, &root, GitAction::Pull { confirmed: true }).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("message.txt")).unwrap(),
        "from other checkout\n"
    );
    assert_eq!(get_status(&root).unwrap().behind, 0);
}

#[test]
fn native_watch_delivers_external_changes() {
    let (_temp, root) = fixture();
    let (sender, receiver) = mpsc::channel();
    let _watch = start_watch(&root, move || {
        let _ = sender.send(());
    })
    .unwrap();
    fs::write(root.join("external.txt"), "outside Comarchy\n").unwrap();
    receiver.recv_timeout(Duration::from_secs(4)).unwrap();
    assert!(get_status(&root)
        .unwrap()
        .changes
        .iter()
        .any(|change| change.path == "external.txt"));
}

#[test]
fn explorer_filters_ignored_directories_across_batches() {
    let (_temp, root) = fixture();
    let nested = root.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(root.join(".gitignore"), "nested/ignored-*/\n").unwrap();
    for index in 0..600 {
        let directory = nested.join(format!("ignored-{index:04}"));
        fs::create_dir(&directory).unwrap();
        if index % 100 == 0 {
            fs::write(directory.join("tracked.txt"), "tracked").unwrap();
        }
    }
    run(&root, &["add", "-f", "nested"]);
    let listing = read_tree(&root, "nested", false, false).unwrap();
    let paths: Vec<_> = listing
        .entries
        .into_iter()
        .map(|entry| entry.path)
        .collect();
    let expected: Vec<_> = (0..600)
        .step_by(100)
        .map(|index| format!("nested/ignored-{index:04}"))
        .collect();
    assert_eq!(paths, expected);
}

#[test]
fn untracked_diff_is_limited_to_files() {
    let (_temp, root) = fixture();
    fs::create_dir(root.join("directory")).unwrap();
    let result = perform_git(
        &CheckoutState::default(),
        &root,
        GitAction::Diff {
            path: "directory".into(),
            old_path: None,
            staged: false,
            untracked: true,
        },
    );
    assert_eq!(result.err().as_deref(), Some("Choose a file to compare."));
}
