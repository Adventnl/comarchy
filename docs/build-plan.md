# Build plan

## ▶ Resume here

Run `npm run validate` before changing or packaging the desktop app. Use a disposable Git repository to verify session launch, Explorer, Source Control, and Branches at the minimum and full window widths.

For dependency maintenance, rerun `npm audit` and `cargo audit --file src-tauri/Cargo.lock`. RustSec flags the transitive crates `chrono` (RUSTSEC-2026-0543), `zbus_names` (RUSTSEC-2026-0371), `zvariant` (RUSTSEC-2026-0370), and `zvariant_derive` (RUSTSEC-2026-0372) as unmaintained. Review the dependencies that bring them in when upgrading Tauri and its plugins.
