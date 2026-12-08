# Native Tern — working plan

Goal: the same Tern (every feature in PARITY-CHECKLIST.md, same look), drawn natively with GPUI instead of a web view.
Measured proof (Dec 8): same screen natively 162 MB vs 356 MB web (after trimming) / 670 MB before.

## Layout of the code
- `native/` — the GPUI app (gpui-kit 0.13 = gpui-pre 0.3.16 + gpui-component). Today's app (src/, src-tauri/) stays untouched.
- Backend reused as is where it has no Tauri types: `clieng.rs`, `tap.rs` (included with `#[path]`), plus small shims
  (`extras::full_path/home/project_dir`, `claude_bin`). Tauri-bound code (extras, run, agents, lib) is ported without
  the command wrappers (same logic).
- Frontend logic (TS: claude.ts parse, session.ts reduce, store.ts, keymap.ts, tasks.ts, lsp.ts) is ported to Rust 1:1.

## Modules (native/src)
- core/: fsx (tree, read/write, search, symbols, git), proc (claude -p stream engine), engine (CLI engine = clieng/tap),
  claude (parse), session (reduce), store (projects, sessions, settings, persistence), keymap, tasks, lsp, term (pty + vt)
- ui/: app shell (titlebar, rail, status), tree, editor (gpui-component editor), terminal view, claude panel
  (panes, stream, cards, composer, chips, screens, find, CLI drawer), overlays (search everywhere, switcher, commit,
  settings, run picker), review/diff, toasts, theme (dark/light from styles.css variables)

## Rules
- No downgrade: each checklist item works the same or better. Look matches today's CSS (colours, radii, spacing, fonts).
- Light: measure memory at the end against the web build (same window, same content).
- Test: gpui-kit headless UI tests for the checklist + the live CLI tests that exist today.

## Progress log
- (start) crate builds with gpui-kit.
