use super::{listing::branch_page, *};
use crate::checkout::tests::{fixture, run};

#[test]
fn agent_worktrees_leave_the_default_checkout_and_its_changes_in_place() {
    let (temp, root) = fixture();
    let state = CheckoutState::default();
    let directory = temp.path().join("sessions");
    assert!(
        create_agent_checkout(&state, &root, &directory, "Fix contact page")
            .unwrap_err()
            .contains("initial commit")
    );

    run(&root, &["commit", "--allow-empty", "-m", "Initial"]);
    let head = revision(&root, "HEAD").unwrap();
    fs::write(root.join("local.txt"), "user's uncommitted work").unwrap();
    let first = create_agent_checkout(&state, &root, &directory, "Fix contact page").unwrap();
    let second = create_agent_checkout(&state, &root, &directory, "Fix contact page").unwrap();
    assert_ne!(first, second);
    assert_eq!(current_branch(&root).unwrap().as_deref(), Some("main"));
    assert_eq!(revision(&root, "HEAD").unwrap(), head);
    assert!(!first.join("local.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("local.txt")).unwrap(),
        "user's uncommitted work"
    );
    assert!(current_branch(&first)
        .unwrap()
        .unwrap()
        .starts_with("codex/fix-contact-page-"));
    assert!(require_agent_branch(&root).is_err());
    assert!(require_agent_branch(&first).is_ok());
    assert_eq!(
        create_agent_checkout(&state, &first, &directory, "Resume").unwrap(),
        first
    );
}

#[test]
fn branch_page_compares_local_and_remote_branches_to_the_remote_default() {
    let (_temp, root) = fixture();
    run(&root, &["commit", "--allow-empty", "-m", "Initial"]);
    let initial = revision(&root, "HEAD").unwrap();
    run(&root, &["branch", "feature"]);
    run(
        &root,
        &["commit", "--allow-empty", "-m", "Default advanced"],
    );
    run(&root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    run(
        &root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    run(
        &root,
        &["update-ref", "refs/remotes/origin/remote-only", &initial],
    );
    run(&root, &["switch", "feature"]);
    run(&root, &["commit", "--allow-empty", "-m", "Feature change"]);

    let page = branch_page(&root, "", 0).unwrap();
    assert_eq!(page.current.as_deref(), Some("feature"));
    assert_eq!(page.against.as_deref(), Some("origin/main"));
    assert_eq!(page.branches.len(), 3);
    assert_eq!(page.branches[0].name, "feature");
    assert_eq!(
        (page.branches[0].behind, page.branches[0].ahead),
        (Some(1), Some(1))
    );
    assert_eq!(page.branches[1].name, "main");
    assert!(!page.branches[2].local);
    assert_eq!(
        (page.branches[2].behind, page.branches[2].ahead),
        (Some(1), Some(0))
    );
    assert_eq!(branch_page(&root, "REMOTE", 0).unwrap().branches.len(), 1);
}
