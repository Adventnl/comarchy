# Comarchy

Comarchy is a macOS workspace for up to six real Codex CLI or shell terminals. Each session has its own checkout, Terminal, Explorer, and Source Control.

## Run on macOS

Install Xcode Command Line Tools, Rust, Node.js 22.12 or newer, Git, and the Codex CLI. Sign in to Codex from Terminal before opening the workspace.

```sh
npm ci
npm run tauri dev
```

Build a local Mac application with `npm run tauri build`. Cargo places the app in `src-tauri/target/release/bundle/macos/` by default. In Settings, set an absolute Codex executable path if auto-detection misses your installation. Comarchy uses your existing Codex configuration, authentication, and permissions.

- Add a Git repository with the native folder picker. Open a session at its main checkout or at a worktree. The repository actions menu also creates worktrees and moves a stopped session to another checkout.
- Drag a panel by its grip, drag the dividers to resize, or maximize a session. The layout menu switches between wide and tall grids. Changing tabs keeps the terminal and its scrollback alive.
- Use **Compose** or **⌘⇧Enter** for multiline instructions. Use the native terminal for structured questions and approvals. **Prompt editor** invokes Codex’s Ctrl+G binding for `$VISUAL` or `$EDITOR`. Configure native bindings with `/keymap`.
- Open **Previous sessions** under a repository to search, resume, or fork. Closing the window hides it and keeps processes running. Quitting stops them. Reopening the app restores workspace organization and offers to resume saved conversations.
- Allow Comarchy notifications when macOS asks. Choose which session changes notify you in Settings.
- Repository settings accept a setup executable with one argument per line, literal environment entries, explicit checkout-relative environment files, and a `PORT` override. Use **Run setup** in a stopped panel to run the setup program in that checkout.
- Source Control runs system Git. Pull is fast-forward only. Push is separate from commit. Operations that can change an active Codex checkout require stopping its terminal first.

## Codex compatibility

The structured adapter was verified with Codex CLI 0.173.0. A private local App Server serves the authentic TUIs over Unix sockets. Comarchy associates each panel with the thread returned to its TUI. Terminal output is used only for display. Comarchy creates and assigns Git worktrees before launching Codex so new, resumed, and forked TUIs can all receive an explicit checkout path.

When the installed CLI cannot use the structured adapter, or a checkout has a custom environment, Comarchy opens the standalone TUI and shows **Unknown** for agent activity. In standalone mode, use the terminal or its prompt editor. Use `codex resume` directly if the installed CLI also lacks the App Server history API.

[Codex App Server protocol](https://learn.chatgpt.com/docs/app-server) · [Codex keymaps and prompt editor](https://learn.chatgpt.com/docs/cli-customization)

Windows requires separate runtime and packaging verification.

## Verification

```sh
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
python3 scripts/verify-codex-protocol.py
```

The protocol smoke test requires Python 3.11+ and `websockets` 15+. It uses the installed CLI, a disposable Codex profile, and a local model fixture to verify routing, multiline input, steering, questions, approval interruption, history, resume, and fork.
