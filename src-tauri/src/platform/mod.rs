pub(crate) mod launch_env;
pub(crate) mod process;
#[cfg(target_os = "macos")]
pub(crate) mod proxy;

pub(crate) async fn background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}
