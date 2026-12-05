# Comarchy

Comarchy is a macOS workspace for up to six real Codex CLI or shell terminals. Each session has Terminal, Explorer, Source Control, and Branches views for its checkout.

## Run on macOS

Install Xcode Command Line Tools, Rust, Node.js 22.12 or newer, Git, and the Codex CLI. Sign in to Codex from Terminal before opening the workspace.

```sh
npm ci
npm run tauri dev
```

Build a local Mac application with `npm run tauri build`. Cargo places the app in `src-tauri/target/release/bundle/macos/` by default. In Settings, set an absolute Codex executable path if auto-detection misses your installation. Comarchy uses your existing Codex configuration, authentication, and permissions.

- Add a Git repository with the native folder picker. **New session** opens with the focused repository selected and lets you choose any repository in the workspace. Starting Codex from the default branch or a detached checkout creates a linked worktree on a new `codex/<session-name>-<id>` branch. The worktree starts from committed files. Choose an existing feature checkout to continue on that branch.
- Panels are grouped by repository. **⌘T** opens a shell beside the selected session in the same checkout. **⌘W** closes the selected panel when several are visible and closes the window when one or none is visible. **⌘⇧W** closes the window from any panel. Drag a panel by its grip to reorder it within its group or move the group, drag the dividers to resize, or maximize a session.
- **Branches** shows local and fetched origin branches and their ahead and behind counts against the default branch. Fetch to update the comparison. Switching a running session asks before stopping its terminal.
- **PR & Merge** requires an authenticated GitHub CLI and a GitHub.com `origin`. Confirm to commit all unignored changes, push the feature branch, and open and merge a pull request into the default branch. Codex writes the PR description. Git and GitHub CLI handle the rest. If GitHub blocks a merge, resolve the requirements and retry to reuse the open PR.
- Use **Compose** or **⌘⇧Enter** for multiline instructions. Use the native terminal for structured questions and approvals. **Prompt editor** invokes Codex’s Ctrl+G binding for `$VISUAL` or `$EDITOR`. Configure native bindings with `/keymap`.
- Open **Previous sessions** under a repository to search, resume, or fork. Closing a panel stops its terminal. Closing the window or quitting stops all terminals. These actions ask for confirmation when they would stop an active Codex prompt, including one waiting for input or approval. Reopening the app restores workspace organization and offers to resume saved conversations.
- Allow Comarchy notifications when macOS asks. Choose which session changes notify you in Settings.
- Repository settings accept a setup executable with one argument per line, literal environment entries, explicit checkout-relative environment files, and a `PORT` override. Keep secrets in a Git-ignored environment file. Use **Run setup** in a stopped panel to run the setup program in that checkout.
- Source Control runs system Git. Pull is fast-forward only. Push is separate from commit. Operations that can change an active Codex checkout require stopping its terminal first.

## Codex compatibility

The structured adapter was verified with Codex CLI 0.173.0. A private local App Server serves the authentic TUIs over Unix sockets. Comarchy associates each panel with the thread returned to its TUI. Terminal output is used only for display. Comarchy creates and assigns Git worktrees before launching Codex so new, resumed, and forked TUIs can all receive an explicit checkout path.

When the installed CLI cannot use the structured adapter, or a checkout has a custom environment, Comarchy opens the standalone TUI and shows **Unknown** for agent activity. Close confirmation relies on structured turn status. In standalone mode, use the terminal or its prompt editor. Use `codex resume` directly if the installed CLI also lacks the App Server history API.

[Codex App Server protocol](https://learn.chatgpt.com/docs/app-server) · [Codex keymaps and prompt editor](https://learn.chatgpt.com/docs/cli-customization)

Windows requires separate runtime and packaging verification.

## Rust backend

`app` owns Tauri setup and session orchestration. `checkout` owns Git operations, file browsing, and mutation leases. `codex` owns the App Server supervisor, socket relay, and thread state. `pty` owns child processes and terminal I/O, `workspace` owns the saved configuration, and `platform` owns executable discovery and subprocess I/O.

Hold a checkout lease from terminal preparation through process exit. Git mutations acquire a repository guard and optionally reserve the checkout they change. Workspace writes use atomic replacement, and thread updates roll back in memory if persistence fails.

## Frontend

The workspace screen composes the sidebar, session grid, and dialogs. Hooks handle UI state and call services or typed connectors. Tauri commands, events, and native plugins enter through `src/connectors/`. The architecture check enforces import direction and rejects barrel re-exports.

## Verification

```sh
npm run validate
```

The gate checks frontend boundaries and types, tests workspace persistence, builds the frontend, runs Rust formatting, Clippy and tests, and exercises the installed Codex CLI. The protocol smoke test requires Python 3.11+ and `websockets` 15+. It uses a disposable Codex profile and a local model fixture.
