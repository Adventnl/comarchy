use super::{listing::branch_page, *};
use crate::checkout::tests::{fixture, run};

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
