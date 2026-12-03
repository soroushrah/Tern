# Tern — handoff

Tern is a very light desktop IDE for macOS (Tauri 2 + React/TypeScript + CodeMirror 6) with the JetBrains/PhpStorm
keymap and a GUI for Claude Code instead of the CLI. Goals: small memory footprint (no JVM), many projects cheaply,
parallel Claude sessions, PHP/Laravel, JS/TS, Python, Rust, Vue and Capacitor (Android/iOS) work.
Last verified state: 37 vitest, 30 cargo tests, 110 browser e2e checks, native self-test 9/9.

## Run, test, build
```
npm install
npm run tauri dev                      # development
npm test                               # vitest (keymap, Claude parser, task builder, theme)
npm run test:rust                      # cargo test (needs rustup: PATH=/opt/homebrew/opt/rustup/bin:$PATH)
npx vite --port 1420 &  npm run test:e2e   # Playwright (system Chrome) against the in-browser demo backend
./scripts/make-installer.sh            # builds installer/Tern-<v>.pkg (+ tern command) and .dmg
```
Native self-test (real WKWebView + real Rust): launch the built binary with `TERN_SELFTEST=<fixture git repo>` and
`TERN_SELFTEST_OUT=<json>`; the fixture needs `app/Services/CheckoutService.php`, `a.js`, `a.py`, `a.rs`, one commit and
a modified `a.js`. It checks fs/git, symbols, keymap, Intelephense, terminal, formatters and a real Claude reply.

## Map
- `src-tauri/src/lib.rs` — fs/git commands, `claude_send` (spawns `claude -p … --output-format stream-json`), native menu,
  `tern <path>` open events (`RunEvent::Opened`), `install_cli`, self-test hooks.
- `src-tauri/src/extras.rs` — LSP (stdio, framed), terminals (portable-pty), search/symbol index, formatters
  (Pint, Prettier, ruff, rustfmt; auto-installed into `~/.tern`), JetBrains keymap reader, Claude slash commands/history.
- `src-tauri/src/run.rs` — project info (package.json scripts, Capacitor), per-Mac toolchain detection (JDK, Android SDK, Xcode).
- `src-tauri/src/agents.rs` — git worktrees for agent sessions, checkpoints (snapshot commits via a temp index), merge.
- `src/lib/store.ts` — zustand store: projects, sessions, panes/split, runs queue, worktree + checkpoint actions.
- `src/lib/api.ts` — one wrapper per Rust command, with an in-browser demo backend used by the e2e tests.
- `src/lib/keymap.ts`, `actions.ts` — JetBrains keymap chain → actions. `tasks.ts` — Run panel task builder.
- `src/components/ClaudePanel.tsx` (panes, chat, composer), `RunPicker.tsx`, `AgentDiff.tsx`, `AskPopover.tsx`, `TerminalPanel.tsx`.
- `e2e/` browser tests; `scripts/` installer + the `tern` shell command; `src/selftest.ts` native self-test.

## What exists
JetBrains keymap (⌘N class, ⇧⌘N file, ⌃⇧F find in files, ⌘G go to line, …); Claude chat with sessions per project,
`/resume` picker, slash commands, permission-mode chip, cost per session, finish notifications, clickable file links;
1–4 panes (drag to swap); worktree sessions (⌘⌥W) with Review & merge; per-turn checkpoints with Restore/Undo;
highlight → "Ask Claude" (⌘⌥K); Run panel (⌃R) with scripts + Capacitor tasks + low-RAM Gradle/xcodebuild + build queue;
"Ask Claude to fix" for failed tasks; LSP (PHP, TS/JS, Python, Rust); formatters; Vue highlighting/Prettier/⌘N;
auto-save; ⌥-click a tab × closes the others; native File/Claude menus; `tern .` command; .pkg/.dmg installers.

## Claude engine (new)
`src/lib/claude.ts` parses stream-json into events, `src/lib/session.ts` is the pure reducer, `store.ts` owns one live process per session (`claude_start/claude_write/claude_stop` in lib.rs; idle reaper; interrupt with 3 s kill fallback guarded by `turnGen`). The browser demo backend (`demoStart/demoWrite` in api.ts) speaks the same protocol, including permission/question/plan requests and sub-agents. Tests: `npx vitest run`, `node e2e/ui.mjs && node e2e/features.mjs && node e2e/claude.mjs`, native self-test (10 checks, incl. a real permission round-trip). PARITY.md lists what was investigated.

## Decisions worth knowing
- Builds are headless (`gradlew`, `xcodebuild`), never Android Studio/Xcode UIs. Under 12 GB RAM: low-RAM Gradle flags and heavy builds queue one at a time; parallel from 16 GB. Both overridable in Settings.
- Tool detection is per Mac (JDK, Android SDK, Xcode, CocoaPods) — nothing is hard-coded to the dev machine.
- Claude is driven through `claude -p` stream-json. It cannot ask for permission mid-run, so permission mode is chosen up front (Auto-edit / Plan / Full access).
- Tern-only actions get shortcuts only when the user's real keymap does not already use them. Native menu items have no accelerators so the keymap stays in charge.
- Esc is claimed in the web view so it never exits macOS full screen (unverified natively: assistive access was blocked).
- Worktrees live in `~/.tern/worktrees`; `node_modules`, `vendor`, `.env` are symlinked in and excluded. Closing a worktree session keeps the worktree until Discard.
- Checkpoints are commits under `refs/tern/cp/*`, made with a temp index, so HEAD, branches and the real index are never touched.
- Vue gets no language server (Volar needs a TypeScript-plugin setup that was not verifiable here).

## Known gaps / ideas, roughly by value
1. Run tasks only read `package.json`. Add Composer scripts, Cargo, Python (`pyproject`/Makefile) detectors in `run.rs` + `tasks.ts`.
2. Per-session model picker (`--model`) and effort; `@` file/symbol autocomplete in the composer.
3. Resizable pane dividers (panes split equally today); sessions that hand context to each other / fork a conversation.
4. Android/iOS builds and the Run panel have only been tested against the browser demo and unit tests — never on a real Capacitor project (the dev Mac had no JDK/SDK/Xcode). First real run on the 8 GB M1 is the real test.
5. The `.pkg`/`.dmg` are unsigned (no Apple Developer ID): right-click → Open or clear quarantine on other Macs. The `.pkg` install itself and the "Install 'tern' Command…" menu item have not been exercised end to end.
6. Checkpoints only exist in git projects; two non-worktree sessions in one folder can mix changes in one checkpoint.
7. Debugger, database tools and remote dev are intentionally absent (weight).

## Continuing on another machine (Android / iOS testing)
- The full Claude session is NOT in git (the repo is public and the transcript contains org-internal text). A sanitised copy sits in `.claude-session/` on the original Mac (git-ignored): copy it over (AirDrop/scp), then `./scripts/restore-session.sh <file>.jsonl` from the cloned project folder and `claude --resume <id>`.
- Or start a fresh session there and say: "read HANDOFF.md, PARITY.md and TESTING.md and continue with the Android/iOS build tests". Those files hold everything needed.
- On the new Mac: `npm i`, install Rust + Xcode/Android SDK; Tern's Run panel shows what is missing and how to install it.
