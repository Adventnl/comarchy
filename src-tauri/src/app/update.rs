use super::session_events::Running;
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    ffi::CString,
    fs::{self, File},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::{AppHandle, Manager};

const RELEASES: &str = "https://github.com/Adventnl/comarchy/releases";
const MANIFEST: &str = "comarchy-macos-arm64.json";
const RUNTIME: &str = "Contents/Resources/comarchy-runtime";
const RUNTIME_ID: &str = "Contents/Resources/comarchy-runtime.id";
const EXECUTABLE: &str = "Contents/MacOS/comarchy";
const MAX_ASSET: u64 = 512 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Installing(AtomicBool);

#[derive(Deserialize)]
struct Release {
    version: Version,
    runtime_id: String,
    app_sha256: String,
    runtime_sha256: String,
}

#[tauri::command]
pub(super) async fn check_app_update() -> Result<Option<String>, String> {
    if installed_app().is_none() {
        return Ok(None);
    }
    tauri::async_runtime::spawn_blocking(|| {
        latest_release().map(|release| release.map(|release| release.version.to_string()))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(super) async fn install_app_update(app: AppHandle, version: String) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let installing = &handle.state::<Installing>().0;
        if installing.swap(true, Ordering::AcqRel) {
            return Err("An update is already in progress.".into());
        }
        let result = install(&version);
        if result.is_err() {
            installing.store(false, Ordering::Release);
        }
        result
    })
    .await
    .map_err(|error| error.to_string())??;
    app.state::<Running>().quit.store(true, Ordering::Release);
    app.exit(0);
    Ok(())
}

fn installed_app() -> Option<PathBuf> {
    if cfg!(debug_assertions) || !cfg!(target_arch = "aarch64") {
        return None;
    }
    let executable = std::env::current_exe().ok()?.canonicalize().ok()?;
    let bundle = executable.ancestors().nth(3)?;
    (bundle
        .extension()
        .is_some_and(|extension| extension == "app")
        && executable == bundle.join(EXECUTABLE)
        && bundle.join(RUNTIME_ID).is_file())
    .then(|| bundle.to_path_buf())
}

fn fetch(url: &str, path: &Path, limit: u64, timeout: u64) -> Result<bool, String> {
    let output = Command::new("/usr/bin/curl")
        .args([
            "--disable",
            "--silent",
            "--show-error",
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "8",
            "--max-time",
            &timeout.to_string(),
            "--max-filesize",
            &limit.to_string(),
            "--write-out",
            "%{http_code}",
            "--output",
        ])
        .arg(path)
        .arg(url)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        eprintln!(
            "Comarchy update download: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        return Err("Download failed. Check your connection and try again.".into());
    }
    match output.stdout.as_slice() {
        b"200" => Ok(true),
        b"404" => Ok(false),
        _ => Err("GitHub couldn’t serve the update. Try again later.".into()),
    }
}

fn decoded(text: &str) -> Result<String, String> {
    STANDARD
        .decode(text.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| "The update signature is invalid.".into())
}

fn verified_release(manifest: &[u8], signature: &str) -> Result<Release, String> {
    let invalid = |_| "The update signature is invalid.".to_owned();
    let key = PublicKey::decode(&decoded(include_str!("../../updater.pub"))?).map_err(invalid)?;
    let signature = Signature::decode(&decoded(signature)?).map_err(invalid)?;
    key.verify(manifest, &signature, false).map_err(invalid)?;
    serde_json::from_slice(manifest).map_err(|_| "The update manifest is invalid.".into())
}

fn latest_release() -> Result<Option<Release>, String> {
    let work = tempfile::tempdir().map_err(|error| error.to_string())?;
    let manifest = work.path().join("manifest");
    let signature = work.path().join("signature");
    let url = format!("{RELEASES}/latest/download/{MANIFEST}");
    if !fetch(&url, &manifest, 8192, 20)? {
        return Ok(None);
    }
    if !fetch(&format!("{url}.sig"), &signature, 8192, 20)? {
        return Err("This release is missing its update signature.".into());
    }
    let release = verified_release(
        &fs::read(manifest).map_err(|error| error.to_string())?,
        &fs::read_to_string(signature).map_err(|error| error.to_string())?,
    )?;
    let current = Version::parse(env!("CARGO_PKG_VERSION")).map_err(|error| error.to_string())?;
    Ok((release.version.pre.is_empty() && release.version > current).then_some(release))
}

fn unpack(
    release: &Release,
    kind: &str,
    expected: &str,
    work: &Path,
    destination: &Path,
) -> Result<(), String> {
    let version = &release.version;
    let archive = work.join(format!("{kind}.zip"));
    let url = format!("{RELEASES}/download/v{version}/Comarchy-{version}-macos-arm64-{kind}.zip");
    if !fetch(&url, &archive, MAX_ASSET, 600)? {
        return Err("This release is missing an update download.".into());
    }
    let mut file = File::open(&archive).map_err(|error| error.to_string())?;
    let mut digest = Sha256::new();
    io::copy(&mut file.by_ref().take(MAX_ASSET + 1), &mut digest)
        .map_err(|error| error.to_string())?;
    if format!("{:x}", digest.finalize()) != expected {
        return Err("The update failed its integrity check.".into());
    }
    command("/usr/bin/ditto", &["-x", "-k"], &[&archive, destination])
}

fn command(program: &str, flags: &[&str], paths: &[&Path]) -> Result<(), String> {
    let output = Command::new(program)
        .args(flags)
        .args(paths)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(())
}

fn verify_app(bundle: &Path) -> Result<(), String> {
    command(
        "/usr/bin/codesign",
        &["--verify", "--deep", "--strict"],
        &[bundle],
    )
    .map_err(|error| {
        eprintln!("Comarchy update signature verification: {error}");
        "macOS couldn’t verify the updated app.".into()
    })
}

fn prepare_bundle(bundle: &Path, work: &Path, release: &Release) -> Result<PathBuf, String> {
    unpack(release, "app", &release.app_sha256, work, work)?;
    let staged = work.join("Comarchy.app");
    let runtime = staged.join(RUNTIME);
    let runtime_id =
        fs::read_to_string(staged.join(RUNTIME_ID)).map_err(|error| error.to_string())?;
    if runtime_id.trim() != release.runtime_id {
        return Err("The update contains an unexpected tool version.".into());
    }
    let installed_runtime = fs::read_to_string(bundle.join(RUNTIME_ID)).unwrap_or_default();
    if installed_runtime.trim() == release.runtime_id
        && command("/bin/cp", &["-cRp"], &[&bundle.join(RUNTIME), &runtime]).is_ok()
        && verify_app(&staged).is_ok()
    {
        return Ok(staged);
    }
    if runtime.exists() {
        fs::remove_dir_all(&runtime).map_err(|error| error.to_string())?;
    }
    unpack(
        release,
        "runtime",
        &release.runtime_sha256,
        work,
        &staged.join("Contents/Resources"),
    )?;
    verify_app(&staged)?;
    Ok(staged)
}

fn swap_bundles(installed: &Path, staged: &Path) -> io::Result<()> {
    let installed = CString::new(installed.as_os_str().as_bytes())?;
    let staged = CString::new(staged.as_os_str().as_bytes())?;
    // Both bundles are on the same volume, so the installed path never disappears.
    let result = unsafe {
        libc::renameatx_np(
            libc::AT_FDCWD,
            installed.as_ptr(),
            libc::AT_FDCWD,
            staged.as_ptr(),
            libc::RENAME_SWAP,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn install(version: &str) -> Result<(), String> {
    let bundle = installed_app().ok_or("Open the installed Comarchy app to update.")?;
    let executable = bundle.join(EXECUTABLE);
    let running = File::open(&executable).map_err(|error| error.to_string())?;
    if unsafe { libc::flock(running.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("An update is already in progress.".into());
    }
    let release = latest_release()?
        .filter(|release| release.version.to_string() == version)
        .ok_or("The release changed. Check for updates again.")?;
    let work = tempfile::Builder::new()
        .prefix(".comarchy-update-")
        .tempdir_in(
            bundle
                .parent()
                .ok_or("Comarchy’s install location is unavailable.")?,
        )
        .map_err(|_| {
            "Comarchy can’t write to its install location. Open it from a writable folder."
        })?;
    let staged = prepare_bundle(&bundle, work.path(), &release)?;
    let before = running.metadata().map_err(|error| error.to_string())?;
    let after = fs::metadata(&executable).map_err(|error| error.to_string())?;
    if (before.dev(), before.ino()) != (after.dev(), after.ino()) {
        return Err("Comarchy changed during the update. Reopen it and try again.".into());
    }
    swap_bundles(&bundle, &staged)
        .map_err(|error| format!("Couldn’t replace Comarchy. {error}"))?;
    if let Err(error) = relaunch(&bundle) {
        if let Err(rollback) = swap_bundles(&bundle, &staged) {
            eprintln!("Comarchy update rollback: {rollback}");
            return Err("The update installed. Reopen Comarchy to finish.".into());
        }
        return Err(format!("Couldn’t restart Comarchy. {error}"));
    }
    Ok(())
}

fn relaunch(bundle: &Path) -> Result<(), String> {
    let mut open = Command::new("/usr/bin/open");
    open.args(["-n", "-a"]).arg(bundle);
    if let Some(profile) = std::env::var_os("COMARCHY_PROFILE_DIR") {
        let mut assignment = std::ffi::OsString::from("COMARCHY_PROFILE_DIR=");
        assignment.push(profile);
        open.arg("--env").arg(assignment);
    }
    let output = open
        .args(["--args", "--after-update"])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(())
}
