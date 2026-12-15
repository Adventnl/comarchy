# Comarchy

Comarchy is a macOS workspace for up to ten real Codex CLI or shell terminals. Each session has Terminal, Explorer, Source Control, Branches, and Output views for its checkout.

To preview a web app, ask Codex in Comarchy to open its URL or run `comarchy browser open <session-id> <url>`. Get session IDs with `comarchy session list`. In Tabs layout, each session keeps its own browser and navigation history.

## Run on macOS

Open the **Comarchy** installer on an Apple Silicon Mac running macOS 26 or later. It installs **Comarchy.app** in Applications and **comarchy** in `/usr/local/bin`. The app includes Codex CLI, Git, GitHub CLI, and the Android display server. Install version 1.0.1 or later once to enable in-app updates. When **Update** appears in the toolbar, select it to install the new version and restart Comarchy.

Open **Settings → Permissions** and select **Allow microphone**. To work with protected files, select **Open Full Disk Access**, enable Comarchy in System Settings, then reopen it. macOS manages these permissions separately.

Comarchy uses your existing Codex configuration and sign-in. Run `comarchy codex login` if you need to sign in. New sessions use the highest Codex CLI version found on your login shell’s PATH, in known installation locations, or in the app bundle. Update Codex through its installer or package manager. An absolute executable path in Settings overrides auto-detection. Codex terminals use Full Access with approval prompts disabled.

- Comarchy starts at home with no open terminals. Switch workspaces in the sidebar. From home or the **Folders** menu, use **Open from Folder** to open a local folder. To clone, paste a GitHub repository URL, click **Clone**, and pick the parent folder. Use **Add folder** in the sidebar to register a folder without opening a terminal. Click **+** beside a folder to start Codex there, or use its **Worktrees** menu to choose a checkout.
- To remove several folders, click **Select** in the sidebar, then click folder names or **Select all** and choose **Remove selected**. Press **Esc** or click **Clear selection** to exit selection. The chevrons expand and collapse rows in either mode. Removing a folder closes its terminals and leaves its local files on disk.
- Panels are grouped by repository. **⌘T** opens a shell beside the active session in the same checkout. **⌘W** closes the active terminal. Click a terminal header and press **Ctrl+A**, then **Ctrl+W**, to select and close every terminal in the workspace. **⌘⇧W** closes them directly. Closing the last terminal returns to home. **⌘Q** quits Comarchy. Drag a panel by its grip to reorder it within its group or move the group, drag the dividers to resize, or maximize a session.
- Open **Terminal layout → Tab view** to show one terminal session at a time. Switch sessions from the tabs above the terminal. Pick a grid preset to show sessions together.
- Click the globe beside **Terminal layout** to open **Browser**. Enter a local address such as `localhost:3000` or an HTTP(S) URL. Closing the pane keeps the page available for the rest of the Comarchy session.
- In **Output**, enter a command such as `npm run dev` to run it in the session’s checkout and follow stdout and stderr. Use **Stop** to end the program.
- **Branches** shows local and fetched origin branches and their ahead and behind counts against the default branch. Fetch to update the comparison. Switching a running session asks before stopping its terminal.
- In **Source Control**, click the sparkle beside the commit field to draft a message you can edit. On `main` it summarizes all unignored changes. For a regular commit it summarizes staged changes. Set the Git message model and reasoning effort in **Settings**. Generation sends commit and diff excerpts through your Codex sign-in.
- On `main`, **PR & Merge into main** publishes all unignored changes on a temporary GitHub branch while your checkout stays on `main`. Turn on the sparkle beside the merge button to generate a PR summary and merge message. It also drafts the commit message if the field is empty. After merging, Comarchy syncs local `main` and deletes the temporary branch. If GitHub requires checks, use **Retry PR & Merge** to continue the same PR. Background commits use a separate Git index and skip local commit hooks.
- **PR & Merge** requires an authenticated GitHub CLI and a GitHub.com `origin`. From **Branches**, it publishes the selected feature branch into the default branch. Codex writes the messages, and Comarchy removes the branch after GitHub confirms the merge. The feature checkout stays open at its last commit. Rebase-only repositories record the PR summary on GitHub and retain the individual commit messages in Git history.
- Use **Compose** or **⌘⇧Enter** for multiline instructions. When a Codex question appears in the session, choose an option or enter your own answer when offered, then click **Send answer**. Use the terminal for approvals and for prompts shown there. **Prompt editor** invokes Codex’s Ctrl+G binding for `$VISUAL` or `$EDITOR`. Configure native bindings with `/keymap`.
- On macOS 26 or later, click **Dictate** or press **⌘U** in the terminal to record. Use the same control to stop and insert an editable transcript. Press **Enter** when you’re ready to send it. Allow microphone access when prompted. The first use of a language may download an on-device speech model.
- Use **History** in the toolbar to browse recent conversations across workspaces. Select repositories to filter the list or choose **By repository** to open one repository at a time. **Previous sessions** under a repository starts with that repository selected. Scroll for more conversations, or search, resume, and fork from the list. Closing a panel stops its terminal. Closing the window quits Comarchy when all Codex prompts are idle. If a prompt is active or waiting for input or approval, closing the window hides it until the prompt ends. Reopen Comarchy from the Dock to return to the session. **⌘Q** quits immediately and stops all terminals, including active prompts.
- Allow Comarchy notifications when macOS asks. Choose which session changes notify you in Settings.
- Turn on **Shut down when idle** before leaving work unattended. On first use, allow Comarchy to control System Events if macOS asks. Comarchy keeps the Mac awake and waits across all its workspaces. Turns waiting for input or approval count as idle. When terminal work stops, a two-minute countdown appears next to the switch. Turn the switch off to cancel.
- While armed, Comarchy steers active Codex turns and adds unattended instructions to new prompts. Running Output programs, setup jobs, and detected shell jobs delay shutdown. Codex terminals with unknown status block shutdown until they close or report their state. macOS can pause shutdown for unsaved work in another app.
- Repository settings accept a setup executable with one argument per line, literal environment entries, explicit checkout-relative environment files, and a `PORT` override. Keep secrets in a Git-ignored environment file. Use **Run setup** in a stopped panel to run the setup program in that checkout.
- Source Control uses Git. Pull is fast-forward only. Push is separate from commit. Operations that can change an active Codex checkout require stopping its terminal first.

## Android app preview

Open a session and select **Android** in the toolbar. Use the detected Gradle project or select **Choose APK**, choose a virtual device, then click **Run**. The app opens on a dedicated display in the docked pane. Use **Build** for build output and **Logcat** for app logs. **Rebuild on save** recompiles Gradle projects, and **Reload on APK change** reinstalls a replaced APK. Closing the pane keeps the preview running.

Install Android Emulator, Platform-Tools and an Android system image, then create a virtual device in Android Studio’s Device Manager. Opening standalone APKs also requires SDK Build-Tools. Set the project’s `JAVA_HOME` in Repository settings if its compiler cannot find the JDK. Comarchy uses the SDK from `local.properties`, `ANDROID_HOME`, or the standard SDK location. The SDK image supplies the Android runtime. Comarchy bundles the scrcpy display server and the system webview needs H.264 WebCodecs support.

On macOS and Linux, run these commands from a checkout open in Comarchy. `--build-script` runs an executable from your current directory and uses the APK it produces. Comarchy reruns it when checkout sources change. Pass `--no-live` to disable automatic updates or `--avd NAME` to pick a device.

```sh
comarchy android start --module app --variant debug
comarchy android start --apk path/to/app.apk
comarchy android start --build-script ./build.sh --apk build/outputs/app.apk
```

## Comarchy Agent

Open **Comarchy Agent** beside **New session**. It starts in `~/Projects` and uses that folder as the default clone destination. Hide the panel to keep it running, or use **Stop agent** to end the session. From Terminal, run `comarchy agent start`, `comarchy agent status`, or `comarchy agent stop`. Use `comarchy terminal attach comarchy-agent` to interact with its TUI.

In the Workspaces sidebar, use **Select** and **Select all** to preview and clean build artifacts across repositories. Cleanup recognizes Git-ignored output directories such as Cargo `target`, Node dependencies and framework outputs, and Python caches. Review the paths and select **Clean artifacts** to remove them. The dialog shows the current repository, the percentage of repositories processed, and the result for each repository.

## Comarchy CLI

The installer adds the CLI to `/usr/local/bin`. The CLI starts Comarchy without a window when needed and uses the same workspaces and terminals as the desktop. Use `comarchy app show` to open the window.

```sh
comarchy help
comarchy help session
comarchy workspace create Projects
comarchy repo clone https://github.com/OWNER/first https://github.com/OWNER/second --parent ~/Projects
comarchy repo list
comarchy session new REPO_ID
comarchy session status SESSION_ID
printf '%s\n' 'Summarize this repository.' | comarchy codex send SESSION_ID --stdin
comarchy terminal attach SESSION_ID
comarchy session close SESSION_ID
```

Use `--open` on `repo add` or `repo clone` to start Codex in each folder. Add `--mode shell` or `--mode setup` to `session new` to run a shell or the repository setup program. Use `--thread THREAD_ID` to resume a conversation and add `--fork` to fork it. Press **Ctrl+]** to detach from a terminal. `terminal read --follow` streams output, and `terminal write` accepts shell input and native Codex key sequences. Use `session status` to check whether structured prompts are available.

Most commands emit JSON. Errors go to stderr with a nonzero exit status. Batch folder commands report the result of each input even if part of the batch fails. `comarchy call GROUP COMMAND --json OBJECT` accepts camel-case parameters and absolute filesystem paths. Pass `--json -` to read the object from stdin. Terminal output responses include a generation token and a byte cursor. Pass both back with `--generation` and `--cursor` to continue reading the same terminal.

Use `comarchy shutdown on` to arm idle shutdown and `comarchy shutdown off` to cancel it. Closing sessions or quitting with an active Codex prompt requires `--force`.

### Clean a checkout

```sh
comarchy clean ~/Projects/first                  # Preview ignored build artifacts
comarchy clean ~/Projects/first --apply          # Delete those artifacts
comarchy repo clean REPO_ID --all                # Preview all untracked and ignored files
comarchy repo clean REPO_ID --all --apply        # Delete the previewed class of files
```

The default targets ignored artifacts such as `node_modules`, `target`, `build`, and `dist`. The broader mode also removes local files such as `.env` and untracked drafts. Both modes preserve tracked files, including local edits, and skip embedded Git repositories. Apply runs against the current checkout and requires stopping its running Comarchy terminals first.

## Codex compatibility

The structured adapter was verified with Codex CLI 0.174.0 and 0.177.4. Comarchy enables the question tool in Default mode for the Codex processes it starts. Structured questions appear in the session across its views. A private local App Server serves the authentic TUIs over Unix sockets. Comarchy associates each panel with the thread returned to its TUI. Terminal output is used only for display. New, resumed, and forked TUIs receive the selected checkout path. Comarchy saves trust for that path through Codex’s App Server.

When the installed CLI cannot use the structured adapter, or a checkout has a custom environment, Comarchy opens the standalone TUI and shows **Unknown** for agent activity. Close confirmation relies on structured turn status. In standalone mode, use the terminal or its prompt editor. Use `codex resume` directly if the installed CLI also lacks the App Server history API.

[Codex App Server protocol](https://learn.chatgpt.com/docs/app-server) · [Codex keymaps and prompt editor](https://learn.chatgpt.com/docs/cli-customization)

Windows requires separate runtime and packaging verification.

## Build from source

On the build Mac, install Xcode Command Line Tools with the macOS 26 SDK or newer, Rust, and Node.js 22.12 or newer. Run `npm ci`, then `npm run tauri dev` for live reload or `npm run package:macos` to create the standalone installer in `src-tauri/target/installers/`. For Developer ID distribution, set `COMARCHY_APP_SIGN_IDENTITY`, `COMARCHY_PKG_SIGN_IDENTITY`, and `COMARCHY_NOTARY_PROFILE` before building.

### Publish an update

1. Set the same new version in `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, and `src-tauri/tauri.conf.json`.
2. Run `npm run package:macos` with the release signing key. Set `TAURI_SIGNING_PRIVATE_KEY_PATH` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` on another build machine. Keep that key and a backup private. Its public key must match `src-tauri/updater.pub`.
3. Attach the `.pkg`, `-app.zip`, `-runtime.zip`, `comarchy-macos-arm64.json`, and `comarchy-macos-arm64.json.sig` to a public GitHub release tagged `v<version>` in `Adventnl/comarchy`. Set it as the latest stable release once the assets are uploaded.

The updater checks the signed manifest against the app version. It reuses installed Git, GitHub CLI, and Codex when their files match, and downloads the tool archive when they change. Packaging caches the built tools on the build Mac.

## Rust backend

`app` owns Tauri setup and session orchestration. `checkout` owns Git operations, file browsing, and mutation leases. `codex` owns the App Server supervisor, socket relay, and thread state. `pty` owns child processes and terminal I/O, `workspace` owns the saved configuration, and `platform` owns executable discovery and subprocess I/O.

Hold a checkout lease from terminal preparation through process exit. Git mutations acquire a repository guard and optionally reserve the checkout they change. Workspace writes use atomic replacement, and thread updates roll back in memory if persistence fails.

## Frontend

The workspace screen composes the sidebar, session grid, and dialogs. Hooks handle UI state and call services or typed connectors. Tauri commands, events, and native plugins enter through `src/connectors/`. The architecture check enforces import direction and rejects barrel re-exports.

New workspace controls and panels use the shared motion tokens for state changes and transitions. Keep Explorer rows anchored during disclosure, and respect Reduce Motion.

## Verification

```sh
npm run validate
```

The gate checks frontend boundaries and types, tests workspace persistence, builds the frontend, runs Rust formatting, Clippy and tests, and exercises the installed Codex CLI. The protocol smoke test requires Python 3.11+ and `websockets` 15+. It uses a disposable Codex profile and a local model fixture.
