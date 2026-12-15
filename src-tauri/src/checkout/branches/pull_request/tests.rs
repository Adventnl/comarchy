use super::{main_changes::publish_main_changes, *};
use crate::checkout::tests::{fixture, run};
use std::cell::Cell;

#[test]
fn pr_merge_retries_the_open_pr_without_regenerating_its_summary() {
    let (temp, root) = fixture();
    let remote = temp.path().join("remote.git");
    let remote_path = remote.to_str().unwrap();
    run(&root, &["init", "--bare", remote_path]);
    run(&root, &["commit", "--allow-empty", "-m", "Initial"]);
    let main = revision(&root, "HEAD").unwrap();
    run(&root, &["remote", "add", "origin", remote_path]);
    run(&root, &["push", "origin", "main"]);
    run(&root, &["switch", "-c", "feature"]);
    std::fs::write(root.join("feature.txt"), "change").unwrap();

    let pr_state = Cell::new(None);
    let merge_allowed = Cell::new(false);
    let url = "https://github.com/example/project/pull/42";
    let github = |args: &[&str]| {
        let details = |state| {
            serde_json::json!({
                "number": 42, "url": url, "state": state, "isCrossRepository": false,
                "title": "Add the feature", "body": "Adds the feature.",
                "headRefOid": revision(&remote, "refs/heads/feature").unwrap(),
            })
        };
        let output = match &args[..2] {
            ["GET", "repos/example/project"] => serde_json::json!({
                "default_branch": "main",
                "allow_merge_commit": false, "allow_squash_merge": true, "allow_rebase_merge": false,
            }),
            ["GET", "repos/example/project/pulls"] => {
                serde_json::Value::Array(pr_state.get().map(details).into_iter().collect())
            }
            ["POST", "repos/example/project/pulls"] => {
                let body = args
                    .iter()
                    .find_map(|arg| arg.strip_prefix("body=@"))
                    .unwrap();
                assert_eq!(std::fs::read_to_string(body).unwrap(), "Adds the feature.");
                assert!(pr_state.replace(Some("OPEN")).is_none());
                details("OPEN")
            }
            ["PUT", endpoint] if endpoint.ends_with("/merge") => {
                assert_eq!(*endpoint, "repos/example/project/pulls/42/merge");
                assert_eq!(
                    &args[2..],
                    [
                        "-f",
                        "merge_method=squash",
                        "-f",
                        &format!("sha={}", revision(&remote, "refs/heads/feature").unwrap()),
                        "-f",
                        "commit_title=Add the feature",
                        "-f",
                        "commit_message=Adds the feature."
                    ]
                );
                if !merge_allowed.get() {
                    return Err("Required checks are pending.".into());
                }
                run(
                    &remote,
                    &["update-ref", "refs/heads/main", "refs/heads/feature"],
                );
                pr_state.set(Some("MERGED"));
                return Ok(r#"{"merged":true,"message":"Merged"}"#.into());
            }
            _ => panic!("Unexpected command: {args:?}"),
        };
        Ok(output.to_string())
    };
    let target = Target {
        repo: "example/project",
        branch: "feature",
        expected_base: "main",
        session_name: "Feature",
    };
    let state = CheckoutState::default();
    let first = publish(
        &state,
        &root,
        target,
        github,
        || Ok("Update feature".into()),
        |base, head| {
            assert_eq!(base, main);
            assert_eq!(head, revision(&root, "HEAD").unwrap());
            Ok(Description {
                title: "Add the feature".into(),
                body: "Adds the feature.".into(),
            })
        },
    );
    assert_eq!(
        first.err().unwrap(),
        "PR #42 is open. Required checks are pending."
    );
    assert_eq!(revision(&remote, "refs/heads/main").unwrap(), main);

    merge_allowed.set(true);
    let second = publish(
        &state,
        &root,
        target,
        github,
        || panic!("Already committed"),
        |_, _| panic!("Existing PR already has a summary"),
    )
    .unwrap();
    assert_eq!(second.state, "MERGED");
    assert!(second.cleanup_error.is_none(), "{:?}", second.cleanup_error);
    assert_eq!(current_branch(&root).unwrap(), None);
    assert!(revision(&root, "refs/heads/feature").is_err());
    assert!(revision(&remote, "refs/heads/feature").is_err());
    assert!(revision(&root, "refs/remotes/origin/feature").is_err());
    assert_eq!(
        std::fs::read_to_string(root.join("feature.txt")).unwrap(),
        "change"
    );
    assert_eq!(
        revision(&remote, "refs/heads/main").unwrap(),
        revision(&root, "HEAD").unwrap()
    );
    assert_eq!(revision(&root, "refs/heads/main").unwrap(), main);
    assert_eq!(
        revision(&root, "refs/remotes/origin/main").unwrap(),
        revision(&root, "HEAD").unwrap()
    );
}

#[test]
fn cleanup_keeps_a_branch_that_advanced_on_origin() {
    let (temp, root) = fixture();
    let remote = temp.path().join("remote.git");
    run(&root, &["init", "--bare", remote.to_str().unwrap()]);
    run(&root, &["commit", "--allow-empty", "-m", "Initial"]);
    run(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    run(&root, &["switch", "-c", "feature"]);
    let merged_head = revision(&root, "HEAD").unwrap();
    run(&root, &["commit", "--allow-empty", "-m", "New work"]);
    run(&root, &["push", "origin", "feature"]);
    let advanced = revision(&root, "HEAD").unwrap();
    run(&root, &["reset", "--hard", &merged_head]);

    assert!(delete_merged_branch(&root, "feature", &merged_head).is_err());
    assert_eq!(current_branch(&root).unwrap().as_deref(), Some("feature"));
    assert_eq!(revision(&root, "refs/heads/feature").unwrap(), merged_head);
    assert_eq!(revision(&remote, "refs/heads/feature").unwrap(), advanced);
}

#[test]
fn cleanup_prunes_the_tracking_ref_when_github_already_deleted_the_branch() {
    let (temp, root) = fixture();
    let remote = temp.path().join("remote.git");
    run(&root, &["init", "--bare", remote.to_str().unwrap()]);
    run(&root, &["commit", "--allow-empty", "-m", "Initial"]);
    run(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    run(&root, &["switch", "-c", "feature"]);
    run(&root, &["push", "origin", "feature"]);
    run(&remote, &["update-ref", "-d", "refs/heads/feature"]);
    let head = revision(&root, "HEAD").unwrap();
    assert_eq!(
        revision(&root, "refs/remotes/origin/feature").unwrap(),
        head
    );

    delete_merged_branch(&root, "feature", &head).unwrap();
    assert!(revision(&root, "refs/remotes/origin/feature").is_err());
    assert!(revision(&root, "refs/heads/feature").is_err());
    assert_eq!(revision(&root, "HEAD").unwrap(), head);
}

#[test]
fn source_control_keeps_main_checked_out_and_retries_the_same_pr() {
    let (temp, root) = fixture();
    let remote = temp.path().join("origin.git");
    run(&root, &["init", "--bare", remote.to_str().unwrap()]);
    std::fs::write(root.join("tracked"), "initial").unwrap();
    run(&root, &["add", "tracked"]);
    run(&root, &["commit", "-m", "Initial"]);
    let main = revision(&root, "HEAD").unwrap();
    run(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    run(&root, &["push", "origin", "main"]);

    std::fs::write(root.join("tracked"), "staged").unwrap();
    run(&root, &["add", "tracked"]);
    std::fs::write(root.join("tracked"), "latest").unwrap();
    std::fs::write(root.join("untracked"), "new").unwrap();

    let pr_state = Cell::new(None);
    let allow_merge = Cell::new(false);
    let allow_create = Cell::new(false);
    let remote_branch = std::cell::RefCell::new(String::new());
    let pr_head = std::cell::RefCell::new(String::new());
    let merge_sha = std::cell::RefCell::new(String::new());
    let github = |args: &[&str]| {
        let details = |state| {
            serde_json::json!({
                "number": 5, "url": "https://github.com/example/project/pull/5",
                "state": state, "isCrossRepository": false,
                "headRefOid": *pr_head.borrow(), "mergeSha": *merge_sha.borrow(),
                "title": "Update files", "body": "- Update files\n"
            })
        };
        let response = match &args[..2] {
            ["GET", "repos/example/project"] => serde_json::json!({
                "default_branch": "main", "allow_merge_commit": false,
                "allow_squash_merge": true, "allow_rebase_merge": false
            }),
            ["GET", "repos/example/project/pulls"] => {
                serde_json::Value::Array(pr_state.get().map(details).into_iter().collect())
            }
            ["POST", "repos/example/project/pulls"] => {
                assert!(args.windows(2).any(|pair| pair == ["-f", "base=main"]));
                assert!(args
                    .windows(2)
                    .any(|pair| pair == ["-f", "title=Update files"]));
                assert_eq!(revision(&root, "refs/heads/main").unwrap(), main);
                assert_eq!(revision(&remote, "refs/heads/main").unwrap(), main);
                let branch = args
                    .iter()
                    .find_map(|arg| arg.strip_prefix("head="))
                    .unwrap();
                assert!(branch.starts_with("comarchy/changes/robo-monkey-"));
                assert_eq!(current_branch(&root).unwrap().as_deref(), Some("main"));
                assert!(revision(&root, &format!("{LOCAL}{branch}")).is_err());
                remote_branch.replace(branch.into());
                pr_head.replace(revision(&remote, &format!("{LOCAL}{branch}")).unwrap());
                if !allow_create.get() {
                    return Err("GitHub was unavailable while creating the PR.".into());
                }
                assert!(pr_state.replace(Some("OPEN")).is_none());
                details("OPEN")
            }
            ["PUT", "repos/example/project/pulls/5/merge"] if allow_merge.get() => {
                assert!(args.contains(&"commit_title=Update files"));
                assert!(args.contains(&"commit_message=- Update files\n"));
                let head = pr_head.borrow();
                let tree = read_git(&root, &["rev-parse", &format!("{head}^{{tree}}")])
                    .unwrap()
                    .text();
                let squash = read_git(
                    &root,
                    &["commit-tree", tree.trim(), "-p", &main, "-m", "Squash"],
                )
                .unwrap()
                .text();
                let squash = squash.trim();
                run(
                    &root,
                    &["push", "origin", &format!("{squash}:refs/heads/main")],
                );
                merge_sha.replace(squash.into());
                pr_state.set(Some("MERGED"));
                return Ok(
                    serde_json::json!({"merged":true,"message":"Merged","sha":squash}).to_string(),
                );
            }
            ["PUT", endpoint] if endpoint.ends_with("/merge") => {
                return Err("Required checks are pending.".into())
            }
            _ => panic!("Unexpected command: {args:?}"),
        };
        Ok(response.to_string())
    };

    let state = CheckoutState::default();
    let (send, logs) = std::sync::mpsc::channel();
    let invoke = |message, send: std::sync::mpsc::Sender<String>| {
        crate::platform::process::with_command_output(
            move |line| send.send(line).unwrap(),
            || publish_main_changes(&state, &root, "example/project", message, None, github),
        )
    };
    run(
        &root,
        &[
            "config",
            "remote.origin.uploadpack",
            r#"sh -c 'echo "error: RPC failed; curl 52 Empty reply from server" >&2; exit 1' --"#,
        ],
    );
    let result = invoke("Update files", send.clone());
    assert!(result
        .err()
        .unwrap()
        .contains("Could not fetch origin/main"));
    let lines: Vec<_> = logs.try_iter().collect();
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("fetch --progress origin"))
            .count(),
        3
    );
    assert!(lines
        .iter()
        .any(|line| line.contains("curl 52 Empty reply")));
    assert!(lines.iter().any(|line| line.contains("Retrying fetch")));
    assert!(lines
        .iter()
        .all(|line| !line.contains("switch -c") && !line.contains("push --progress")));
    assert_eq!(current_branch(&root).unwrap().as_deref(), Some("main"));
    assert_eq!(revision(&root, "HEAD").unwrap(), main);
    assert_eq!(
        read_git(&root, &["show", ":tracked"]).unwrap().text(),
        "staged"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("tracked")).unwrap(),
        "latest"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("untracked")).unwrap(),
        "new"
    );
    assert!(pr_state.get().is_none());

    run(&root, &["config", "--unset", "remote.origin.uploadpack"]);
    assert_eq!(
        invoke("Update files", send.clone()).err().unwrap(),
        "GitHub was unavailable while creating the PR."
    );
    assert!(pending_main_merge(&root).unwrap());
    assert!(pr_state.get().is_none());
    allow_create.set(true);
    let result = invoke("Update files", send.clone());
    assert_eq!(
        result.err().unwrap(),
        "PR #5 is open. Required checks are pending."
    );
    assert_eq!(current_branch(&root).unwrap().as_deref(), Some("main"));
    assert_eq!(revision(&root, "HEAD").unwrap(), main);
    assert_eq!(
        read_git(&root, &["show", ":tracked"]).unwrap().text(),
        "staged"
    );
    assert!(pending_main_merge(&root).unwrap());
    let head = pr_head.borrow();
    assert_eq!(
        read_git(&root, &["show", &format!("{head}:tracked")])
            .unwrap()
            .text(),
        "latest"
    );
    assert_eq!(
        read_git(&root, &["show", &format!("{head}:untracked")])
            .unwrap()
            .text(),
        "new"
    );
    let lines: Vec<_> = logs.try_iter().collect();
    assert!(!lines.iter().any(|line| line.contains("switch -c")));
    assert!(lines.iter().any(|line| line.contains("push --progress")));
    allow_merge.set(true);
    let result = invoke("", send).unwrap();
    assert_eq!(result.state, "MERGED");
    assert!(result.cleanup_error.is_none(), "{:?}", result.cleanup_error);
    assert_eq!(current_branch(&root).unwrap().as_deref(), Some("main"));
    assert_eq!(revision(&root, "HEAD").unwrap(), *merge_sha.borrow());
    assert_eq!(
        revision(&remote, "refs/heads/main").unwrap(),
        *merge_sha.borrow()
    );
    assert!(get_status(&root).unwrap().is_clean());
    assert!(!pending_main_merge(&root).unwrap());
    assert!(revision(&remote, &format!("{LOCAL}{}", remote_branch.borrow())).is_err());
}

#[test]
fn source_control_keeps_conflicting_changes_on_main_without_pushing() {
    let (temp, root) = fixture();
    let remote = temp.path().join("origin.git");
    run(&root, &["init", "--bare", remote.to_str().unwrap()]);
    std::fs::write(root.join("tracked"), "initial\n").unwrap();
    run(&root, &["add", "tracked"]);
    run(&root, &["commit", "-m", "Initial"]);
    let main = revision(&root, "HEAD").unwrap();
    run(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    run(&root, &["switch", "-c", "upstream"]);
    std::fs::write(root.join("tracked"), "upstream\n").unwrap();
    run(&root, &["commit", "-am", "Upstream change"]);
    run(&root, &["push", "origin", "HEAD:main"]);
    run(&root, &["switch", "main"]);
    std::fs::write(root.join("tracked"), "local\n").unwrap();

    let result = publish_main_changes(
        &CheckoutState::default(),
        &root,
        "example/project",
        "Update tracked",
        None,
        |args| match &args[..2] {
            ["GET", "repos/example/project"] => Ok(serde_json::json!({
                "default_branch": "main", "allow_merge_commit": true,
                "allow_squash_merge": false, "allow_rebase_merge": false
            })
            .to_string()),
            ["GET", "repos/example/project/pulls"] => Ok("[]".into()),
            _ => panic!("Conflict should stop publication: {args:?}"),
        },
    );
    assert!(result
        .err()
        .unwrap()
        .contains("Merge conflicts with origin/main"));
    assert_eq!(current_branch(&root).unwrap().as_deref(), Some("main"));
    assert_eq!(revision(&root, "HEAD").unwrap(), main);
    assert!(!pending_main_merge(&root).unwrap());
    assert_eq!(
        std::fs::read_to_string(root.join("tracked")).unwrap(),
        "local\n"
    );
    assert!(!get_status(&root).unwrap().is_clean());
}
