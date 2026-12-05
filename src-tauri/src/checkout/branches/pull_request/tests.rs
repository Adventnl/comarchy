use super::*;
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
                "headRefOid": revision(&remote, "refs/heads/feature").unwrap(),
            })
        };
        let output = match &args[..2] {
            ["repo", "view"] => serde_json::json!({
                "defaultBranchRef": { "name": "main" },
                "mergeCommitAllowed": false, "squashMergeAllowed": true, "rebaseMergeAllowed": false,
            }),
            ["pr", "list"] => {
                serde_json::Value::Array(pr_state.get().map(details).into_iter().collect())
            }
            ["pr", "create"] => {
                let body = args.iter().position(|arg| *arg == "--body-file").unwrap();
                assert_eq!(
                    std::fs::read_to_string(args[body + 1]).unwrap(),
                    "Adds the feature."
                );
                assert!(pr_state.replace(Some("OPEN")).is_none());
                return Ok(url.into());
            }
            ["pr", "view"] => details(pr_state.get().unwrap()),
            ["pr", "merge"] => {
                assert_eq!(args[2], "42");
                assert_eq!(
                    &args[5..],
                    [
                        "--squash",
                        "--match-head-commit",
                        &revision(&remote, "refs/heads/feature").unwrap()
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
                return Ok(String::new());
            }
            _ => panic!("Unexpected command: {args:?}"),
        };
        Ok(output.to_string())
    };
    let target = Target {
        repo: "github.com/example/project",
        branch: "feature",
        expected_base: "main",
        session_name: "Feature",
    };
    let state = CheckoutState::default();
    let first = publish(&state, &root, target, github, |base, head| {
        assert_eq!(base, main);
        assert_eq!(head, revision(&root, "HEAD").unwrap());
        Ok("Adds the feature.".into())
    });
    assert_eq!(
        first.err().unwrap(),
        "PR #42 is open. Required checks are pending."
    );
    assert_eq!(revision(&remote, "refs/heads/main").unwrap(), main);

    merge_allowed.set(true);
    let second = publish(&state, &root, target, github, |_, _| {
        panic!("Existing PR already has a summary")
    })
    .unwrap();
    assert_eq!(second.state, "MERGED");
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
