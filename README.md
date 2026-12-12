# Tern

A light desktop IDE built around Claude Code: you and your agents work in one place.

**Tern is now a native app** (`native/`, Rust and GPUI, drawn on the GPU). It uses about 100 MB of memory where the
web-view version below used 500 MB to 2 GB.
- **Website:** [soroushrah.github.io/Tern](https://soroushrah.github.io/Tern)
- **Install:** download `Tern-<version>.dmg` or `.pkg` from the [latest release](https://github.com/soroushrah/Tern/releases/latest).
  After that, Tern updates itself. The installer also adds the `tern` command: `tern .` opens the current folder.
- **Develop:** see [CONTRIBUTING.md](CONTRIBUTING.md).
- **Release:** create a `v*` tag; GitHub builds and publishes it. See [RELEASING.md](RELEASING.md).
- **Claude Code commands:** which `/` commands Tern shows in its own screens: [COMMANDS.md](COMMANDS.md).

Tern is free to use, and its source is open to read, change and contribute to under the [Functional Source License 1.1](LICENSE) (FSL-1.1-ALv2): use it for anything, at home or at work, except to sell a competing product or service built from it. Each version becomes Apache 2.0 two years after its release. The name and logo are not covered: see [TRADEMARK.md](TRADEMARK.md). Bug reports, ideas and pull requests are welcome:
see [CONTRIBUTING.md](CONTRIBUTING.md), and the [good first issues](https://github.com/soroushrah/Tern/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22).

The rest of this file describes the earlier web-view app (Tauri + React + CodeMirror) in `src/` and `src-tauri/`.

## Run
- App: `open src-tauri/target/release/bundle/macos/Tern.app`
- Dev: `npm install && npm run tauri dev`
- Build the app: `npm run tauri build -- --bundles app`

## What it does
- Several projects open at once (title-bar tabs). Idle projects stop their language servers after 10 minutes.
- Editor with syntax colours for PHP, Blade, TS/TSX/JS, Python, Rust, JSON, Markdown, YAML, SQL, CSS, HTML.
- Language servers (autocomplete, errors, hover, go to definition/implementation, usages, rename, signature help):
  Intelephense, TypeScript, Pyright, rust-analyzer. Installed into `~/.tern/servers` (Settings → Language servers → Install).
- Every shortcut can be changed in Settings → Shortcuts (Reset all brings back Tern's defaults).
  Double Shift opens Search Everywhere: Files, Classes, Symbols, Actions, Text, Recent.
- Reformat (`ReformatCode`) runs Pint, Prettier, ruff/black or rustfmt found in the project. Optional "reformat on save".
- Claude Code: each session is one long-lived `claude` process (stream-json + control protocol), so follow-ups are instant and an idle one is stopped after a few minutes (RAM) and resumed on the next message. Modes: Auto-edit, Plan, Full access.
- The chat goes beyond the CLI: live thinking, expandable tool cards (input, output, diff), nested sub-agent cards with tokens, permission / question / plan-approval cards, message queue, Esc/⌃C interrupt, model/effort switching, context ring, plan-usage meter, per-turn tokens+cost, tables and syntax-coloured code with Copy, `@file` completion, image paste, `/mcp /agents /skills /plugins /usage /context /cost /status /memory /model` as screens, Mermaid diagrams / HTML / SVG / images rendered in the chat (with popup + zoom), a separate view per sub-agent, ↑/↓ prompt history, `!command`, search inside a conversation, Edit-and-resend, turn jump, Retry, Fork, checkpoints with Restore.
- Review Claude's changes in a side-by-side diff with per-hunk revert, stage and commit.
- Integrated terminal (real PTY), resizable panels, dark/light theme, tabs restored after restart.

## Run, build, Vue, Capacitor
- **▶ / ⌃R** lists every `package.json` script (any package manager), plus Capacitor tasks: sync, build APK/AAB, run, open in Xcode / Android Studio, and build both platforms.
- Builds are headless (`gradlew`, `xcodebuild`), so Android Studio and Xcode don't need to be open. On Macs under 12 GB they use low-RAM Gradle flags and heavy builds queue one at a time; override in Settings.
- Missing tools (JDK, Android SDK, Xcode, CocoaPods) are detected per Mac and shown with the fix.
- Vue: `.vue` highlighting, Prettier formatting, components found with ⌘N. No Vue language server yet.
- Agent features: ⌘⌥K sends the selection to Claude as `@file#Lx-y`, per-session cost line, notification when Claude finishes in the background.

## Agent workspace
- **Panes:** 1, 2 (side by side or stacked), 3 (two on top, one below) or 4 Claude sessions at once. Drag a pane by its ⠿ handle onto another to swap them.
- **Worktree sessions (⎇, ⌘⌥W):** the agent works in its own git worktree (`~/.tern/worktrees`), so parallel sessions never touch each other or your checkout. Review & merge shows the diff and merges the branch back; Discard throws it away. `node_modules`, `vendor` and `.env` are linked in.
- **Checkpoints:** every turn that changes files leaves a checkpoint row with the exact diff and a Restore button (undoable).
- **Ask Claude:** highlight text in the editor, terminal or chat and click Ask Claude. A failed Run task has "Ask Claude to fix", which sends the command and its output.
- ⌥-click a tab's × to close the other tabs. File menu: Open Project…, Switch Project…, Close Project.

## Install
`./scripts/make-installer.sh` builds `installer/Tern-<version>.pkg` (installs the app to /Applications **and** the `tern` command to /usr/local/bin) and `installer/Tern-<version>.dmg` (drag to Applications; then Tern menu → "Install 'tern' Command…").
`tern .` opens the current folder, `tern path/to/file.php` opens the file in its git project. Finder "Open With" and dropping a folder on the Dock icon work too. The installers are unsigned: on another Mac, right-click → Open the first time (or `xattr -dr com.apple.quarantine` the file).

## Test
- `npm test` – frontend unit tests (keymap, fuzzy search, Claude stream parser, theme, real LSP server integration)
- `npm run test:rust` – backend tests (files, git, search, formatters, keymap chain, PTY terminal, `claude_send`, real language servers)
- `npm run test:e2e` – browser end-to-end tests against the in-browser demo backend (start `npm run dev` first; needs Google Chrome)
- Native self-test (real app, real backend, real `claude`):
  `TERN_SELFTEST=/path/to/a/git/project TERN_SELFTEST_OUT=/tmp/report.json src-tauri/target/release/bundle/macos/Tern.app/Contents/MacOS/tern`
