use super::{
    git::{clean_git, index_lock, root_for},
    CheckoutState,
};
use crate::platform::background;
use serde::Serialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const ARTIFACTS: &[&str] = &[
    "node_modules",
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

const PROJECT_OUTPUTS: &[(&str, &[&str])] = &[
    ("Cargo.toml", &["target"]),
    ("pom.xml", &["target"]),
    ("build.gradle", &["build"]),
    ("build.gradle.kts", &["build"]),
    ("CMakeLists.txt", &["build"]),
    ("package.json", &["dist", "build"]),
    ("pyproject.toml", &["dist", "build"]),
    ("setup.py", &["dist", "build"]),
];

fn project_outputs(root: &Path) -> Result<BTreeSet<PathBuf>, String> {
    let markers: Vec<_> = PROJECT_OUTPUTS
        .iter()
        .map(|(marker, _)| format!(":(glob)**/{marker}"))
        .collect();
    let mut args = vec![
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
    ];
    args.extend(markers.iter().map(String::as_str));
    let listing = clean_git(root, &args, true)?.checked(&[0])?;
    if listing.truncated {
        return Err("Too many project manifests. Clean the individual projects directly.".into());
    }

    let mut patterns = BTreeSet::new();
    for marker in listing
        .bytes
        .split(|byte| *byte == 0)
        .filter_map(|name| std::str::from_utf8(name).ok())
    {
        let path = Path::new(marker);
        let Some((_, outputs)) = PROJECT_OUTPUTS
            .iter()
            .find(|(name, _)| path.file_name().is_some_and(|file| file == *name))
        else {
            continue;
        };
        if !root
            .join(path)
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_file())
        {
            continue;
        }
        let parent = path.parent().unwrap_or(Path::new(""));
        for output in *outputs {
            patterns.insert(parent.join(output));
        }
    }
    Ok(patterns)
}

fn artifact_paths(root: &Path, qualified: bool) -> Result<Vec<String>, String> {
    let projects = if qualified {
        project_outputs(root)?
    } else {
        BTreeSet::new()
    };
    let listing = clean_git(
        root,
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ],
        true,
    )?
    .checked(&[0])?;
    if listing.truncated {
        return Err("Too many ignored paths. Clean individual projects directly.".into());
    }
    let installed = std::env::current_exe().ok();
    let mut paths = BTreeSet::new();
    for path in listing
        .bytes
        .split(|byte| *byte == 0)
        .filter_map(|name| std::str::from_utf8(name).ok())
    {
        let path = Path::new(path);
        for parent in path.ancestors() {
            let Some(name) = parent.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let known = ARTIFACTS.contains(&name)
                || (!qualified && ["target", "build", "dist"].contains(&name))
                || projects.contains(parent);
            if !known {
                continue;
            }
            let full = root.join(parent);
            if installed.as_ref().is_some_and(|exe| exe.starts_with(&full))
                || !full.symlink_metadata().is_ok_and(|meta| meta.is_dir())
            {
                continue;
            }
            paths.insert(parent.to_owned());
        }
    }

    // Git's directory scan can clean siblings when given glob pathspecs. Only pass literal roots.
    let mut roots: Vec<PathBuf> = Vec::new();
    for path in paths {
        if !roots.iter().any(|parent| path.starts_with(parent)) {
            roots.push(path);
        }
        if roots.len() > 512 {
            return Err("Too many build directories. Clean individual projects directly.".into());
        }
    }
    Ok(roots
        .into_iter()
        .map(|path| format!(":(top,literal){}", path.display()))
        .collect())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CleanResult {
    checkout: PathBuf,
    all: bool,
    applied: bool,
    pub(crate) output: String,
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
    run_cleanup(state, cwd, Cleanup::Cli { all, apply }, || {})
}

pub(crate) fn artifact_cleanup(
    state: &CheckoutState,
    cwd: &Path,
    expected: Option<&str>,
    removing: impl FnOnce(),
) -> Result<CleanResult, String> {
    run_cleanup(state, cwd, Cleanup::Artifacts { expected }, removing)
}

enum Cleanup<'a> {
    Cli { all: bool, apply: bool },
    Artifacts { expected: Option<&'a str> },
}

fn run_cleanup(
    state: &CheckoutState,
    cwd: &Path,
    cleanup: Cleanup<'_>,
    removing: impl FnOnce(),
) -> Result<CleanResult, String> {
    let (all, apply, expected) = match cleanup {
        Cleanup::Cli { all, apply } => (all, apply, None),
        Cleanup::Artifacts { expected } => (false, expected.is_some(), expected),
    };
    let root = root_for(cwd)?;
    if cwd.canonicalize().map_err(|error| error.to_string())? != root {
        return Err(format!("Choose the checkout root: {}", root.display()));
    }
    let _mutation = if apply {
        Some(state.mutate(&root, expected.is_none().then_some(root.as_path()), true)?)
    } else {
        None
    };
    if apply && index_lock(&root)?.exists() {
        return Err("Git is using an index lock. Try again after it finishes.".into());
    }

    let patterns = if all {
        Vec::new()
    } else {
        artifact_paths(&root, matches!(cleanup, Cleanup::Artifacts { .. }))?
    };
    if !all && patterns.is_empty() {
        if expected.is_some_and(|output| !output.is_empty()) {
            return Err("Build outputs changed. Scan again before cleaning.".into());
        }
        return Ok(CleanResult {
            checkout: root,
            all,
            applied: apply,
            output: String::new(),
        });
    }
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
    if let Some(expected) = expected {
        if preview.text() != expected {
            return Err("Build outputs changed. Scan again before cleaning.".into());
        }
        if expected.is_empty() {
            return Ok(CleanResult {
                checkout: root,
                all,
                applied: true,
                output: String::new(),
            });
        }
    }
    let result = if apply {
        removing();
        run("-fd")?
    } else {
        preview
    };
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
    use crate::checkout::git::{git, read_git, MAX_GIT_OUTPUT};
    use std::fs;

    #[test]
    fn artifact_cleanup_checks_manifests_and_rejects_a_stale_preview() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        read_git(root, &["init"]).unwrap();
        fs::write(root.join(".gitignore"), "target/\nbuild/\ndist/\n.env\n").unwrap();
        for (directory, manifest) in [
            ("rust/target", Some(("rust/Cargo.toml", "[workspace]"))),
            ("web/dist", Some(("web/package.json", "{}"))),
            ("notes/build", None),
        ] {
            fs::create_dir_all(root.join(directory)).unwrap();
            fs::write(root.join(directory).join("data"), "output").unwrap();
            if let Some((path, content)) = manifest {
                fs::write(root.join(path), content).unwrap();
            }
        }
        fs::write(root.join(".env"), "keep").unwrap();
        let state = CheckoutState::default();
        let preview = artifact_cleanup(&state, root, None, || {}).unwrap().output;
        assert!(preview.contains("rust/target"), "{preview}");
        assert!(preview.contains("web/dist"), "{preview}");
        assert!(!preview.contains("notes"), "{preview}");
        fs::remove_file(root.join("web/package.json")).unwrap();
        assert!(
            artifact_cleanup(&state, root, Some(&preview), || panic!("stale preview")).is_err()
        );
        assert!(root.join("rust/target/data").exists());

        let preview = artifact_cleanup(&state, root, None, || {}).unwrap().output;
        let mut removing = false;
        artifact_cleanup(&state, root, Some(&preview), || {
            removing = true;
            assert!(root.join("web/dist/data").exists());
        })
        .unwrap();
        assert!(removing);
        assert!(!root.join("rust/target/data").exists());
        assert!(root.join("web/dist/data").exists());
        assert!(root.join("notes/build/data").exists());
        assert!(root.join(".env").exists());
    }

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
