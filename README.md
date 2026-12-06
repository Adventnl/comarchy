# Comarchy

Comarchy is a macOS workspace for up to six real Codex CLI or shell terminals. Each session has Terminal, Explorer, Source Control, and Branches views for its checkout.

## Run on macOS

Install Xcode Command Line Tools, Rust, Node.js 22.12 or newer, Git, and the Codex CLI. Sign in to Codex from Terminal before opening the workspace.

Double-click `launch.command` in Finder or run `./launch.command`. It builds Comarchy when the local app sources change and opens the cached app on repeat launches. Run `./launch.command --install` to create **Comarchy Launcher** in your Applications folder. Drag that launcher to the Dock for one-click updates. If you move the checkout, run the install command again from the new location.

For frontend development with live reload, run:

```sh
npm ci
npm run tauri dev
```

Build a local Mac application with `npm run tauri build`. Cargo places the app in `src-tauri/target/release/bundle/macos/` by default. In Settings, set an absolute Codex executable path if auto-detection misses your installation. Comarchy uses your existing Codex configuration and authentication. Codex terminals launch with Full Access and trust the selected checkout.

- Comarchy starts at home with no open terminals. Switch workspaces in the sidebar. From home or the **Folders** menu, use **Open from Folder** to open a local folder. To clone, paste a GitHub repository URL, click **Clone**, and pick the parent folder. Use **Add folder** in the sidebar to register a folder without opening a terminal. Click **+** beside a folder to start Codex there, or use its **Worktrees** menu to choose a checkout.
- Panels are grouped by repository. **⌘T** opens a shell beside the selected session in the same checkout. **Ctrl+W** or **⌘W** closes the selected terminal. Closing the last terminal returns to home. **⌘Q** quits Comarchy. Drag a panel by its grip to reorder it within its group or move the group, drag the dividers to resize, or maximize a session.
- **Branches** shows local and fetched origin branches and their ahead and behind counts against the default branch. Fetch to update the comparison. Switching a running session asks before stopping its terminal.
- **PR & Merge** requires an authenticated GitHub CLI and a GitHub.com `origin`. Confirm to commit all unignored changes, push the feature branch, and open and merge a pull request into the default branch. Codex writes the PR description. After GitHub confirms the merge, Comarchy deletes the merged branch locally and on origin if its tip still matches the PR. The checkout stays open at the merged branch’s last commit. If GitHub blocks a merge, resolve the requirements and retry to reuse the open PR.
- Use **Compose** or **⌘⇧Enter** for multiline instructions. Use the native terminal for structured questions and approvals. **Prompt editor** invokes Codex’s Ctrl+G binding for `$VISUAL` or `$EDITOR`. Configure native bindings with `/keymap`.
- Use **History** in the toolbar to browse recent conversations across workspaces. Select repositories to filter the list or choose **By repository** to open one repository at a time. **Previous sessions** under a repository starts with that repository selected. Scroll for more conversations, or search, resume, and fork from the list. Closing a panel stops its terminal. Closing the window or quitting stops all terminals. These actions ask for confirmation when they would stop an active Codex prompt, including one waiting for input or approval.
- Allow Comarchy notifications when macOS asks. Choose which session changes notify you in Settings.
- Turn on **Shut down when idle** before leaving work unattended. On first use, allow Comarchy to control System Events if macOS asks. Comarchy keeps the Mac awake and waits across all its workspaces. Turns waiting for input or approval count as idle. When terminal work stops, a two-minute countdown appears next to the switch. Turn the switch off to cancel.
- While armed, Comarchy steers active Codex turns and adds unattended instructions to new prompts. Running setup jobs and detected shell jobs delay shutdown. Codex terminals with unknown status block shutdown until they close or report their state. macOS can pause shutdown for unsaved work in another app.
- Repository settings accept a setup executable with one argument per line, literal environment entries, explicit checkout-relative environment files, and a `PORT` override. Keep secrets in a Git-ignored environment file. Use **Run setup** in a stopped panel to run the setup program in that checkout.
- Source Control runs system Git. Pull is fast-forward only. Push is separate from commit. Operations that can change an active Codex checkout require stopping its terminal first.

## Codex compatibility

The structured adapter was verified with Codex CLI 0.173.0. A private local App Server serves the authentic TUIs over Unix sockets. Comarchy associates each panel with the thread returned to its TUI. Terminal output is used only for display. New, resumed, and forked TUIs receive the selected checkout path. Comarchy saves trust for that path through Codex’s App Server.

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
