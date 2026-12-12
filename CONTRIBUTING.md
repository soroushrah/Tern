# Contributing to Tern

## Where the code is

- `native/`: the native Tern app (Rust and GPUI, drawn on the GPU). This is the app people install.
- `src/` and `src-tauri/`: the earlier web-view app. The native app reuses some of its Rust backend
  (`src-tauri/src/clieng.rs`, `tap.rs`, `agents.rs`, `extras.rs`, `run.rs`), so changes there affect both.

## Build and test the native app

```sh
npm ci                     # Mermaid, which is built into the app
cd native
cargo test                 # unit tests and headless UI tests
cargo run --release        # run it
./scripts/make-installer.sh   # Tern.app and installer/Tern-<version>.pkg
```

## Claude Code commands

Every `/` command and how Tern shows it is listed in `native/claude-commands.toml`; `COMMANDS.md` is generated from it.
After Claude Code updates, run `native/scripts/check-claude-cli.sh` and fix what it reports. With Claude Code, the project
skill does all of it: say "check Claude" or type `/check-claude-cli` (`.claude/skills/check-claude-cli/SKILL.md`).

## Making changes

1. Fork the repo, or create a branch if you have access.
2. Keep each change focused, with tests. UI behaviour is tested in `native/src/uitests.rs` with real mouse and keyboard events.
3. Run `cargo test` in `native/` before opening a pull request.
4. Open a pull request against `main`. Describe what a user will notice and how you tested it.

Write commit messages as a change a user would notice ("Session tabs can be renamed"),
because they can become the release notes.

Changes reach `main` only through pull requests, which the maintainer reviews and merges.

## License

Tern is under the [Functional Source License 1.1, Apache 2.0 future license](LICENSE) (FSL-1.1-ALv2). By opening a pull request you agree that your contribution is shared under it too, and that Soroush Rahmani may also license your contribution under other terms (for example a commercial license, or Apache 2.0 earlier than two years). You keep the copyright of what you wrote, and you confirm you have the right to contribute it.

## The website

`site/` is the website (soroushrah.github.io/Tern), published by `.github/workflows/pages.yml` when it changes on `main`.
Its download buttons always point at the newest release's files.

## Releases

Only maintainers make releases, by creating a `v*` tag. Pushing or merging never releases anything.
See [RELEASING.md](RELEASING.md).
