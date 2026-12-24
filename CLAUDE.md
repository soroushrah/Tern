# Tern

A light macOS IDE built around Claude Code: you and your agents work in one place.

## Layout

- `native/`: the app people install. Rust + GPUI (gpui-kit / gpui-component 0.13), edition 2024.
  - `src/core/`: no UI (sessions, Claude engines, language servers, keymap, store, updater).
  - `src/ui/`: the Workspace and its parts; `src/ui/chat/` is the Claude panel.
  - `src/uitests.rs`: headless UI tests with real mouse and keyboard events; elements are found through `probe()` names.
  - `src/core/files/` came from the earlier web-view app (Tauri + React), removed in 0.11.4; Tern is Rust only, with no
    Node or npm step. The chat has one engine (`src/core/engine.rs`: `claude -p` with stream-json); the CLI engine and
    its proxy were removed in 0.15.0.
- `site/`: the website and `install-server.sh`; `docs/PROTOCOL.md`: the protocol between Tern machines.

## Build and test

```sh
cd native
cargo test -- <names>         # locally: only the tests of what you changed (seconds); CI runs everything
cargo build --release
./scripts/make-installer.sh   # target/release/Tern.app + installer/Tern-<version>.pkg (also installs the `tern` command) and .dmg
```
Toolchain: `export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"`.

**Testing is light locally, full in CI (owner's rule, 2026-12-15).** Locally run only the new or changed tests and the
tests of the module you touched (`cargo test -- uitests::the_tree`, `cargo test --no-default-features core::remote`);
never the whole suite by habit (~12 minutes and many tokens). CI (`ci.yml`) runs the full suite on Mac, Linux Intel
and Linux ARM on every pull request (a push to main only compiles them); a merge or release waits for CI to be green. Wait for CI with one background command that
reports at the end, not repeated status checks. **A failing test is never re-run to get green (owner's rule, 2026-12-16):** re-run only when no
test ran at all (GitHub gave the job no machine: 0 steps). Every failure is root-caused and fixed in the same version
before releasing; if it cannot be, tell the owner and let them decide. Re-runs once hid a real bug (0.9.3 → 0.9.4).

Tern's engine without the window (feature `ui` off; what Tern Server runs, and what CI tests on Linux Intel and ARM):
`cargo test --no-default-features`. Code in `src/core/` must build that way: no GPUI, no `crate::ui`, and anything
macOS-only behind `#[cfg(target_os = "macos")]` with a Linux version. Window-only modules are behind `#[cfg(feature = "ui")]`.
UI tests set `TERN_NO_ENGINE=1` (no Claude, no language servers) and use a temporary state file. A fixture that does not
parse fails the test, so the app never falls back to importing real data.

To run the app against test data: `TERN_NATIVE_STATE=/tmp/state.json TERN_NO_ENGINE=1 target/release/tern-native`.
Never point a test run at `~/.tern/native/state.json`.

## Releases

Pushing a branch never releases anything. `.github/workflows/ci.yml` tests every pull request (a push to `main` only compiles) and
builds the release app (`release-build`).
A `v*` tag releases: `.github/workflows/release-native.yml` takes the version from the tag, builds, and attaches `Tern-<v>.zip`, `Tern-<v>.pkg` and `latest.json` to the release. Installed apps update
from `releases/latest/download/latest.json`. Details: [RELEASING.md](RELEASING.md).

- Only the maintainer creates `v*` tags (a repository ruleset enforces it). Do not create or push tags unless asked.
- (0.15.0) The automatic way: a pull request that carries the new version (`native/Cargo.toml`, `Cargo.lock`,
  `native/manual/CHECKED`) and is the owner's merges itself when CI is green (`auto-merge.yml`), and the merge tags and
  releases it (`auto-release.yml`). Both need the owner's setup (RELEASING.md); `native/scripts/release.sh` stays the
  manual way. A builder's job then ends at "push and open the pull request".
- Commit messages can become the release notes: write them as a change a user would notice.
- The updater lives in `native/src/core/update.rs` (check, download, verify, swap) and `native/src/ui/update.rs` (card, chip).
  Keep its checks: checksum, bundle id `dev.tern.ide`, version, `codesign --verify`.

## Claude Code commands

`native/claude-commands.toml` lists every `/` command of Claude Code and how Tern shows it: its own screen (`screen`),
a Tern action, Claude working on it (`skill`), or Claude Code's own screen (`cli`). The chat's / menu, which screen a
command opens, and `COMMANDS.md` all come from it.

- **Rule: every `/` command Tern's chat handles must be in `native/claude-commands.toml`.** When you add one (a new
  screen, a new action, a new name for an old one), add its entry in the same change: `kind`, `desc`, and for a screen
  `screen` plus the JSON paths it reads in `fields`. Draw a new screen in `native/src/ui/chat/screens.rs`.
  Then the / menu shows it, `COMMANDS.md` lists it, and the `check-claude-cli` skill checks it against every new
  Claude Code automatically. The test `every_command_tern_handles_is_listed` fails if a command is handled but not listed.
- `COMMANDS.md` is generated: run `TERN_WRITE_DOCS=1 cargo test commands_md` after editing the .toml.
- After Claude Code updates, use the project skill `check-claude-cli` (`.claude/skills/check-claude-cli/SKILL.md`; say
  "check Claude" or type `/check-claude-cli`). It runs `native/scripts/check-claude-cli.sh`. It asks Claude Code itself (no model turn) for its
  commands and the data behind Tern's screens, reports new, removed or changed ones, and records the answers in
  `native/tests/claude-cli/` (only the fields screens read, text replaced; never commit personal data there).
  Fix what it reports, then `--update` marks the list as checked against that version.
- A screen whose data request fails offers Claude Code's own version of the command, so nothing is ever unusable.

## Claude Code not ready

`native/src/core/claude_health.rs` checks that Claude Code is installed, at least `MIN_VERSION`, and signed in
(`claude auth status`; an API key or a cloud provider counts). The chat shows a card above the message box with the fix
(install, update or sign in, run in Tern's terminal) and notices by itself when it is ready
(`native/src/ui/health.rs`). Without Claude Code a message stays in the box instead of being sent.

## Claude's manual (every feature, every release)

Claude in Tern's chat learns Tern from `native/manual/*.md` (built into the app, read with the tool `tern_help`; the
shortcuts, `/` commands and tools topics are written from the app itself). **Rule: every new or changed feature updates
its topic in the same change** (what the user sees, exact labels, how to reach it, limits, remote behaviour, and what
Claude can do with its tools). New tools for Claude go in `native/src/core/db/mcp.rs` and are explained in a topic.
Before a release, check every topic against the release and write its version in `native/manual/CHECKED`:
`scripts/release.sh` and the release build refuse a version the manual was not checked for. Tests in
`native/src/core/manual.rs` fail when a tool, a Settings section or a shortcut is missing from the manual.
Never name a topic `claude.md` or `agents.md` (macOS sees them as CLAUDE.md / AGENTS.md, which coding agents read as
instructions): the topic ids stay "claude" and "agents", their files are `chat.md` and `team-and-automations.md`.

## Regressions (before every release)

[REGRESSIONS.md](REGRESSIONS.md) lists every bug a user reported, as a rule. Before a release, check **each new or
changed feature** against every item there (UI test or the real app), not only where the bug first appeared. When a new
bug is reported and fixed, add it to the list in the same change.

## Conventions

- **The device is only a window; the destination does the work (hard rule for every feature).** Tern's purpose: on
  any device (Mac now; later a tablet, a phone, Windows or Linux) a person connects to a destination (a Tern Server, a
  Mac at home, a cloud PC, a codespace) and does all agentic work there: code, review, browser, agents, automations,
  monitoring, control. A $100 tablet must do what a $2,000 machine does. So:
  - work and its state live on the destination and keep going with no device connected; a feature never needs the
    device to stay on (only things truly about the device itself run there);
  - every action is reachable by touch (no hover-only or shortcut-only actions), and what needs the user is easy to
    see and answer from any device;
  - logic another client would need (Claude's start arguments, reading Claude's output into a conversation, team and
    automation logic) belongs on the destination, behind the protocol, not in the Mac window;
  - every release's review checks new and changed features against this rule; gaps go into `plans/`.
- **Standard UI first (rule for every feature).** Do what people already know from the apps they use: macOS (menus,
  ⌘ keys, Edit menu, Trash, Finder), browsers (tabs with a +, address bar that searches, star, ⌘T / ⌘L / ⌘F), code
  editors (file tree, editor, breakpoints) and database apps (tables, grids). Never invent a new way for something that
  already has a
  standard one; add features on top of it, so it stays easy.
- **No fixed "Mac" in on-screen text (UX rule).** Tern runs on Linux servers and will run on other devices: labels,
  menus and messages never say "Mac" as a fixed word ("Share this Mac", "This Mac's ID"). Use the generic word for the
  device in front of the user, or the machine's real name.
- **Nothing made for one app; automations as free as the Claude CLI.** An app the owner names (Teams, ClickUp…) is an
  example: no per-app cards, steps, code or texts. Agents and automations get general building blocks (any interval,
  programs that keep running, tools), and their limits are the person's settings, never walls: what a person can ask
  the Claude CLI to build, an automation can do. Never narrow a request silently.
- **Show, don't explain (UX rule).** Good UI is understood at a glance from short, plain labels (1–4 words). Never fix
  confusion by adding sentences: fix the structure instead (grouping, categories, a popup for a setup, a good default).
  A help line only where a newcomer would truly be stuck, and short. Judge a screen by a newcomer's eyes (screenshot +
  a task), not by knowing the code.
- **A list that grows is a dropdown (UX rule, owner 2026-12-18).** Buttons side by side (segments, chips, radios) only
  for 2–4 fixed choices (On / Off, Light / Dark / System). A choice among things the person adds (machines, keys and
  tokens, people, connectors, projects) is a dropdown: `Workspace::dropdown` (`src/ui/dropdown.rs`), never a row of
  buttons that grows with their setup. Choosing several (on/off chips) stays as chips.
- **Tern must stay fast and use at most 200 MB of memory in total (less for light projects). No feature may break
  this; if one would, it isn't built that way (hard rule, owner 2026-12-21).** The light standard, no index of
  every file's content: a path-only index for file names, text search on demand and streamed with nothing kept,
  symbols from the language servers on request, and every collection that can grow bounded. The caps are about Tern's
  own memory only: Tern never limits the person's parallel work (sessions, terminals, builds, installs, helpers), never
  refuses or queues it because of load, and every cap a person may care about is a setting with a standard default.
- **Light by default: load only what the screen or the user needs, when it is needed; nothing heavy for projects or
  panels that are not shown; never rely on the user's project being tidy (no .gitignore, huge folders) (owner,
  2026-12-21).** Lazy applies to what is drawn and listed, never to what can be found: search is always complete.
- **Nothing slow while drawing (rule, owner 2026-12-18).** A render function runs many times a second: it never runs a
  program, reads the Keychain, reads or parses a file, or calls the network. Such a value is loaded in the background
  or comes through `core::memo::Memo` (kept until a time runs out or its files change; forgotten where Tern changes
  it). `core::db::keychain::get` is already kept that way.
- **A fix covers the whole app (rule, owner 2026-12-18).** When a bug is fixed, search the whole app for the same
  pattern and fix every place in the same change, with one shared solution, not piece by piece as each is reported.
- **Fix the cause and keep the feature (rule, owner 2026-12-23).** Something slow or broken is fixed where it is wrong,
  found by measuring: never by doing it less often, hiding it, or taking a feature or an ability away. And the fix leaves
  every feature as it was. Something slow is a bug also when it is just as slow in other editors: the measure is a fixed
  standard (a key on screen within 16 ms, a click's new content within 100 ms, every frame under 16.7 ms), not another app.
- **A redesign is allowed when it is the real fix; no temporary or home-made ones (rule, owner 2026-12-24).** The goal is a
  standard structure that is easy to maintain. A big redesign or refactor needs no one's OK, but goes through this gate, and
  its notes go into the pull request. Only taking away or reducing a feature needs the owner's OK: stop and ask.
  1. **Evidence:** measurements that the present structure is the cause, and where it differs from the standard.
  2. **The standard:** how two or three mature products solve it (other editors, the toolkit's own examples),
     with sources.
  3. **Consequences:** what it touches and can break, data and older versions, the way back.
  4. **Old against new by numbers,** on the same tests (speed, memory, processor, behaviour), on a small working piece
     first; and the two or three strongest standard ways against each other.
  5. **The new one must win, and nothing may get worse.** Else the next standard way is tried; one that did not win is
     never merged.
- **A window is drawn in parts (0.18.1, `ui/parts.rs`).** The window's root is thin (boxes, borders, popups) and drawn with
  every change; its parts lie side by side, each a cached view that keeps its drawing until its own data changes. **No
  cached view inside another one,** and no timer, counter or trick to have one drawn again: what changed is told where it
  changes, outside drawing. In Claude's panel the session tabs, each conversation, its search, its message box and what
  covers it are parts of their own. What happens often (output, typing, streaming, a tick) and what is done inside one part
  calls `redraw(PARTS, cx)`, or `redraw_in(session, PARTS, cx)` for one session; `cx.notify()` on the Workspace draws
  everything, for what changes the whole window. `PARTS` are where the changed state is drawn, not where the click was.
  Something that turns or pulses is `kit::spin` / `kit::pulse`, never an animation that draws again. Measure with
  `native/scripts/measure-redraw.sh` (typing and streaming; with `TERN_MEASURE_MOVES` switching, opening and scrolling).
- **A list that can grow builds only the rows in view** (0.18.1): rows of one height are a `uniform_list`, others a
  `kit::long_rows` (its items) or `kit::long_column` (a count). Never a row per item in a scrolling `div`, unless their
  number has a small limit. `.selected(row)` when the arrow keys choose a row, `.typed_in(..)` when rows have a text
  field, `.at_end()` for a log. A row that would draw nothing is left out before counting (it makes the list build on),
  and `max_h` goes on a flex column around the list. Test it with `uitests_lists::long` and `keys`.
- **Tern's own files and its own words (rule, owner 2026-12-24).** Nobody may think Tern is a copy of something else.
  - In a project Tern writes only into `.tern/` (tasks, debug configurations, snippets, queries), in a simple documented
    form. Files another editor left there (`.vscode/tasks.json`, `launch.json`, `*.code-snippets`) are read, never
    written. (`.claude/`, `.devcontainer/` and `.git/` are Claude Code's, Codespaces' and git's own, for what they do.)
    Tern writes there only with `core::fsx::write_own`; what is never shared (pictures of pages) goes into a folder made
    with `core::fsx::own_private`, which git leaves out.
  - No other product's name describes Tern: not on screen, in the manual, the site, the release notes, comments, names in
    the code or tests. Say what it does. A name stays only where it is the real thing a person has or a license asks for:
    the shortcut presets and import, connections found in another app, a font, a license, a type a file must have. The
    test `no_other_products_name_describes_tern` lets a name pass only in "⌘P in the <name> preset" and the like, and has
    the exact words of every other place.
- No feature may get worse than it was.
- Stability over features: test with real data before calling something done.
- **Never rely on the maintainer's Mac (rule for code and tests).** People's Macs differ (shell files, PATH, Homebrew or
  not, which tools are installed) and a Tern Server is Linux. Code never assumes a tool is on the PATH of a
  non-interactive shell: find it (as `backend::claude_bin()` does) or give its full path. A test must pass on a clean
  Mac and on Linux (CI runs `--no-default-features` there): use fakes in a fresh temp folder, set what it needs itself,
  and never pass only because of something installed or configured on the developer's machine. When a fix depends on
  the shell or the OS, also check it on Linux (e.g. a Debian container).
