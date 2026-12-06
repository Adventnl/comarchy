use super::{
    git::{clean_git, index_lock, root_for},
    CheckoutState,
};
use crate::platform::background;
use serde::Serialize;
use std::path::{Path, PathBuf};

const ARTIFACTS: &[&str] = &[
    "node_modules",
    "target",
    "build",
    "dist",
    ".next",
    ".nuxt",
    ".output",
    ".turbo",
    ".vite",
    ".parcel-cache",
    "coverage",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".gradle",
    ".build",
];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CleanResult {
    checkout: PathBuf,
    all: bool,
    applied: bool,
    output: String,
}

pub(crate) async fn clean(
    state: CheckoutState,
    cwd: String,
    all: bool,
    apply: bool,
) -> Result<CleanResult, String> {
    background(move || clean_checkout(&state, Path::new(&cwd), all, apply)).await
}

fn clean_checkout(
    state: &CheckoutState,
    cwd: &Path,
    all: bool,
    apply: bool,
) -> Result<CleanResult, String> {
    let root = root_for(cwd)?;
    if cwd.canonicalize().map_err(|error| error.to_string())? != root {
        return Err(format!("Choose the checkout root: {}", root.display()));
    }
    let _mutation = if apply {
        Some(state.mutate(&root, Some(&root), true)?)
    } else {
        None
    };
    if apply && index_lock(&root)?.exists() {
        return Err("Git is using an index lock. Try again after it finishes.".into());
    }

    let patterns: Vec<_> = ARTIFACTS
        .iter()
        .map(|name| format!(":(glob)**/{name}/**"))
        .collect();
    let run = |mode| {
        let mut args = vec!["clean", mode, if all { "-x" } else { "-X" }, "--"];
        if !all {
            args.extend(patterns.iter().map(String::as_str));
        }
        clean_git(&root, &args, mode == "-nd")?.checked(&[0])
    };
    let preview = run("-nd")?;
    if preview.truncated {
        return Err("The cleanup preview exceeds the output limit. No files were removed.".into());
    }
    let result = if apply { run("-fd")? } else { preview };
    let mut output = result.text();
    if result.truncated {
        output.push_str("\n[Git output truncated]");
    }
    Ok(CleanResult {
        checkout: root,
        all,
        applied: apply,
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkout::git::{git, MAX_GIT_OUTPUT};
    use std::fs;

    #[test]
    fn plans_and_cleans_without_discarding_tracked_files_or_nested_repositories() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| {
            git(root, args, false, None, MAX_GIT_OUTPUT)
                .unwrap()
                .checked(&[0])
                .unwrap()
        };
        run(&["init"]);
        fs::write(root.join(".gitignore"), "node_modules/\ntarget/\n.env\n").unwrap();
        fs::write(root.join("tracked"), "original").unwrap();
        run(&["add", ".gitignore", "tracked"]);
        fs::write(root.join("tracked"), "edited").unwrap();
        fs::write(root.join("notes"), "draft").unwrap();
        fs::write(root.join(".env"), "local").unwrap();
        for name in ["node_modules", "packages/a/target", "nested"] {
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(root.join(name).join("data"), "test").unwrap();
        }
        run(&["init", "nested"]);
        let state = CheckoutState::default();
        let preview = clean_checkout(&state, root, false, false).unwrap();
        assert!(preview.output.contains("node_modules"));
        assert!(preview.output.contains("packages/a/target"));
        assert!(!preview.output.contains(".env"));
        assert!(root.join("node_modules/data").exists());
        let lease = state.protect_shell(root).unwrap();
        assert!(clean_checkout(&state, root, false, true).is_err());
        drop(lease);
        clean_checkout(&state, root, false, true).unwrap();
        assert!(!root.join("node_modules/data").exists());
        assert!(!root.join("packages/a/target/data").exists());
        assert!(root.join(".env").exists());
        assert!(root.join("notes").exists());
        assert!(clean_checkout(&state, &root.join("nested/.git"), true, true).is_err());
        clean_checkout(&state, root, true, true).unwrap();
        assert!(!root.join(".env").exists());
        assert!(!root.join("notes").exists());
        assert_eq!(fs::read_to_string(root.join("tracked")).unwrap(), "edited");
        assert!(root.join("nested/data").exists());
    }
}
