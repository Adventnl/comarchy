use serde::Serialize;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const SETTINGS: [&str; 2] = ["settings.gradle.kts", "settings.gradle"];
const BUILD: [&str; 2] = ["build.gradle.kts", "build.gradle"];
const MAX_DIRECTORIES: usize = 256;
const MAX_GRADLE_FILE: u64 = 128 * 1024;

#[derive(Serialize)]
pub(in crate::app) struct Project {
    pub(super) path: PathBuf,
    pub(super) modules: Vec<String>,
}

fn settings(directory: &Path) -> bool {
    SETTINGS.iter().any(|name| directory.join(name).is_file())
}

fn android_application(directory: &Path) -> bool {
    BUILD.iter().any(|name| {
        let Ok(file) = fs::File::open(directory.join(name)) else {
            return false;
        };
        let mut source = String::new();
        file.take(MAX_GRADLE_FILE)
            .read_to_string(&mut source)
            .is_ok()
            && source.lines().any(|line| {
                let line = line.trim_start();
                !line.starts_with("//")
                    && !line.contains("apply false")
                    && [
                        "com.android.application",
                        "libs.plugins.android.application",
                        "libs.plugins.androidApplication",
                    ]
                    .iter()
                    .any(|plugin| line.contains(plugin))
            })
    })
}

fn children(directory: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && !entry.file_name().to_str().is_some_and(|name| {
                    name.starts_with('.')
                        || matches!(
                            name,
                            "build" | "target" | "node_modules" | "vendor" | "src" | "build-logic"
                        )
                })
        })
        .map(|entry| entry.path())
}

fn modules(project: &Path) -> Vec<String> {
    let mut result = Vec::new();
    if project.join("src/main/AndroidManifest.xml").is_file() && android_application(project) {
        result.push(":".into());
    }
    let mut pending = vec![(project.to_path_buf(), 0)];
    for _ in 0..MAX_DIRECTORIES {
        let Some((directory, depth)) = pending.pop() else {
            break;
        };
        if depth == 3 {
            continue;
        }
        for child in children(&directory).take(MAX_DIRECTORIES) {
            if settings(&child) {
                continue;
            }
            if android_application(&child) {
                let module = child
                    .strip_prefix(project)
                    .unwrap()
                    .iter()
                    .map(|part| part.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(":");
                result.push(module);
            }
            pending.push((child, depth + 1));
        }
    }
    // Convention plugins often hide the application's plugin ID from the module's build file.
    if !result.iter().any(|module| module == "app")
        && BUILD
            .iter()
            .any(|name| project.join("app").join(name).is_file())
        && project.join("app/src/main/AndroidManifest.xml").is_file()
    {
        result.push("app".into());
    }
    result.sort_by(|a, b| (a != "app", a).cmp(&(b != "app", b)));
    result
}

pub(super) fn discover(checkout: &Path) -> Vec<Project> {
    let mut projects = Vec::new();
    let mut pending = vec![(checkout.to_path_buf(), 0)];
    for _ in 0..MAX_DIRECTORIES {
        let Some((directory, depth)) = pending.pop() else {
            break;
        };
        if settings(&directory) {
            let modules = modules(&directory);
            if !modules.is_empty() {
                projects.push(Project {
                    path: directory.strip_prefix(checkout).unwrap().to_path_buf(),
                    modules,
                });
                continue;
            }
        }
        if depth < 3 {
            let mut subdirs: Vec<_> = children(&directory).take(MAX_DIRECTORIES).collect();
            subdirs.sort_by_key(|path| {
                (
                    path.file_name().is_some_and(|name| name == "android"),
                    path.clone(),
                )
            });
            pending.extend(subdirs.into_iter().map(|child| (child, depth + 1)));
        }
    }
    projects.sort_by(|a, b| {
        let rank = |path: &Path| match path.to_str() {
            Some("") => 0,
            Some("android") => 1,
            _ => 2,
        };
        (rank(&a.path), &a.path).cmp(&(rank(&b.path), &b.path))
    });
    projects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_nested_gradle_apps_without_including_library_or_build_output() {
        let checkout = tempfile::tempdir().unwrap();
        let root = checkout.path();
        fs::write(root.join("settings.gradle.kts"), "").unwrap();
        for (path, plugin) in [
            ("android/app", "com.android.application"),
            ("android/wear", "alias(libs.plugins.android.application)"),
            (
                "android/composeApp",
                "alias(libs.plugins.androidApplication)",
            ),
            ("android/library", "com.android.library"),
            ("build/cache/app", "com.android.application"),
        ] {
            let directory = root.join(path);
            fs::create_dir_all(&directory).unwrap();
            fs::write(directory.join("build.gradle.kts"), plugin).unwrap();
        }
        fs::write(root.join("android/settings.gradle"), "").unwrap();
        fs::write(root.join("build/cache/settings.gradle"), "").unwrap();
        let projects = discover(root);
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].path, Path::new("android"));
        assert_eq!(projects[0].modules, ["app", "composeApp", "wear"]);
    }
}
