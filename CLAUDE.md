# Tern

A light desktop IDE built around Claude Code: you and your agents work in one place. Rust + GPUI, no Node.

## Layout

- `native/src/core/`: no UI (sessions, Claude, language servers, keymap, store, updater). `native/src/ui/`: the window; `ui/chat/`: Claude's panel.
- `native/src/uitests*.rs`: headless UI tests with real mouse and key events; elements are found by `probe()` names.
- `native/manual/*.md`: Claude's manual. `site/`: website and `install-server.sh`. `docs/PROTOCOL.md`: between Tern machines.

## Build and test

```sh
export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"; cd native
cargo test -- <names>                        # with the window
cargo test --no-default-features <names>     # the engine alone, as Tern Server runs it
cargo build --release && ./scripts/make-installer.sh
TERN_NATIVE_STATE=/tmp/state.json TERN_NO_ENGINE=1 target/release/tern-native   # try it on test data
```
- **Never point a run at `~/.tern/native/state.json`** (the person's real data).
- Locally only the tests of what you changed; CI runs everything on every pull request (Mac, Linux Intel).
- A failing test is never re-run to get green, only when no test ran (no machine, 0 steps). Find the cause and fix it, or ask the owner.
- `src/core/` builds without the window and on Linux: no GPUI, no `crate::ui`, macOS only behind `cfg` with a Linux version.
- Tests pass on a clean Mac and on Linux: fakes in a fresh temp folder, `TERN_NO_ENGINE=1`, nothing from the developer's computer.
- Code finds its programs itself (as `backend::claude_bin()` does); the PATH of a non-interactive shell is not enough.

## Release

- Automatic: the owner's pull request with the new version in `native/Cargo.toml`, `Cargo.lock` and `native/manual/CHECKED`.
  `ci.yml` tests and builds the app (one Mac job) and both Tern Servers (one Linux job); `publish.yml` then merges it, tags it
  and publishes exactly those files. After a merge nothing is tested or built again. A draft waits.
  Its `## Release notes` lines (`- …`) are the notes, else the commit messages.
- Main moved on since the test: a new version is not merged or published; press Update branch on the pull request.
- Publishing failed, or a draft was marked ready after its CI: Actions → Merge and publish → Run workflow, with the pull request's
  number (its files are kept 14 days). No machine for a job: re-run it in Actions.
- Only the maintainer makes `v*` tags, and a tag alone builds nothing; never create or push one unasked.
- Each version is published once: a broken one is fixed under the next number. `v1.2.3-beta.1` is never offered as an update.
- Before one: new and changed features against [REGRESSIONS.md](REGRESSIONS.md) and the manual, then the version in `CHECKED`.
- **RELEASE_TOKEN: renew before 2027-12-22** (else 401, nothing merges by itself): GitHub → Developer settings → Fine-grained
  tokens → Tern release → Regenerate; then Tern → Settings → Environments → release → update the secret. It needs
  Contents and Pull requests (read and write) on this repository only.
- Repository rules (Settings → Rules): `Protect main` (pull request, 1 approval, admins bypass; by hand `gh pr merge --admin`);
  `CI must pass` (`test`, `test-linux (ubuntu-24.04)`; no bypass); `Release tags` (`v*`, admins only).
- The updater (`core/update.rs`, `ui/update.rs`) keeps its checks: checksum, bundle id `dev.tern.ide`, version, `codesign --verify`.
  Try one with `TERN_UPDATE_FEED=file:///…/latest.json TERN_AUTO_UPDATE=1`, a copy of the app and a test state.

## With every change

- **Manual:** a new or changed feature updates its topic in `native/manual/` (labels, how to reach it, limits, remote, tools).
  Tools for Claude are in `core/db/mcp.rs`. Never name a topic `claude.md` or `agents.md`.
- **`/` commands:** each one the chat handles is in `native/claude-commands.toml`; then `TERN_WRITE_DOCS=1 cargo test commands_md`
  writes `COMMANDS.md`. New screens go in `ui/chat/screens.rs`. After a Claude Code update: the skill `check-claude-cli`.
- **Bugs:** a reported bug that can come back gets one short line in REGRESSIONS.md.
- **Commit messages** say what a person would notice.

## How it is built

- **The destination does the work; the device is only a window.** Work and state live on the project's machine and go on with no
  device connected. Logic another client would need is there, behind the protocol.
- **The window is drawn in parts** (`ui/parts.rs`): no cached view inside another, no timer or trick to have one drawn.
  What happens often calls `redraw(PARTS, cx)` or `redraw_in(session, PARTS, cx)` where it changes, outside drawing; `PARTS` are where the
  state is drawn, not where the click was. `cx.notify()` on the Workspace draws everything. What turns or pulses: `kit::spin` / `kit::pulse`.
- **A list that can grow builds only the rows in view:** `uniform_list` (one height), `kit::long_rows`, `kit::long_column`;
  `.selected(row)` for arrow keys, `.typed_in(..)` for text fields, `.at_end()` for a log. Empty rows are left out before
  counting, `max_h` goes on a flex column around it. Test with `uitests_lists`.
- **Nothing slow while drawing:** no program, Keychain, file or network; load in the background or through `core::memo::Memo`.
- **Fast, and at most 200 MB of Tern's own memory.** Load what is shown, when it is shown; every collection has a limit; no index
  of file contents. Search stays complete, and huge folders without .gitignore are normal.
- **Never limit the person's own work** (sessions, builds, terminals). A cap they may care about is a setting.
- Speed is a fixed standard: a key on screen in 16 ms, a click in 100 ms, a frame in 16.7 ms (`scripts/measure-redraw.sh`).

## How it looks

- Standard UI first: what people know from macOS, browsers, editors and database apps. Never a new way for a known thing.
- Show, don't explain: labels of 1–4 words. Fix the structure, not with more text.
- Every action works by touch: nothing only on hover or by a shortcut.
- A list that grows with the person's setup is a dropdown (`Workspace::dropdown`); buttons side by side only for 2–4 fixed choices.
- On-screen text never says "Mac" as a fixed word: the generic word, or the machine's name.

## Rules

- **Fix the cause, measured, and keep every feature.** Taking away or reducing one needs the owner's OK. No feature gets worse.
- A fix covers the whole app: find the same pattern everywhere, one shared solution.
- A redesign is fine when it is the real fix: show in the pull request the evidence, how mature products solve it (sources), what it can
  break, and old against new in numbers. It is merged only when it wins and nothing gets worse.
- Nothing made for one app: general building blocks for agents and automations, as free as the Claude CLI.
- **Tern's own files and its own words.** In a project Tern writes only into `.tern/`, with `core::fsx::write_own` (private things:
  `own_private`); other editors' files are only read. No other product's name describes Tern (`core/ownwords.rs`).
- Stability over features: try it with real data before calling it done.
