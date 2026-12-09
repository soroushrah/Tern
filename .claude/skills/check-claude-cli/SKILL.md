---
name: check-claude-cli
description: Check Tern against the installed Claude Code and fix what changed. Use when the user says "check Claude", "Claude Code updated", "new Claude CLI version", "are the / commands still ok", or asks to add a Claude Code command to Tern's list. Runs native/scripts/check-claude-cli.sh, fixes new, removed or changed commands and screen data, updates native/claude-commands.toml and COMMANDS.md, runs the tests, and opens a pull request.
---

# Check Tern against Claude Code

Tern shows Claude Code's `/` commands in its own chat screens. `native/claude-commands.toml` lists every command and how
Tern shows it; the `/` menu, the screens Tern opens and `COMMANDS.md` all come from it. This skill keeps that list true
for the Claude Code installed on this machine.

## Adding a command to Tern

The same list is where a new Tern command starts. When Tern gets a new `/` command (its own screen or action, or a new
name for an existing one), add it to `native/claude-commands.toml` in the same change: `kind`, `desc`, and for a screen
`screen` and the JSON paths it reads in `fields`. The check then covers it on every run. `cargo test` fails while a
command handled in `native/src/ui/chat/mod.rs` (`run_command`) is missing from the list.

## 1. Run the check

```sh
claude --version
native/scripts/check-claude-cli.sh
```

It asks Claude Code itself through its control channel (no model turn, no cost) and prints:
- `new command /x`: Claude Code has a built-in command the list does not know.
- `/x is no longer in Claude Code`: a listed command disappeared.
- `/x: Claude Code's <request> answer has no <path>`: the data a Tern screen reads changed shape.
- `note:` lines: Claude Code describes a command as removed or renamed.

It also rewrites the recordings in `native/tests/claude-cli/` (only the fields screens read, every text replaced).
If it says "Claude Code is not installed", stop and tell the user.

## 2. Fix each finding

**New command.** Add an entry to `native/claude-commands.toml` with `name`, `kind`, `desc` (one short line, plain words)
and `args` if it takes any. Pick the kind:
- `skill`: Claude does the work as a prompt (reviews, research, generators). Most new commands are this.
- `cli`: Claude Code changes something itself or shows its own dialog (toggles, settings, dumps).
- `screen` or `action`: only when Tern already draws a view for it or does it itself.

If Tern should get its own screen for it later, add `wanted = "<what the screen would be>"`.
Internal commands (names starting with `__`, server-only workflows) get `hidden = true`.

**Removed command.** If Tern has a screen or action for it (`kind = "screen"` or `"action"`), keep it but add
`interactive_only = true` when the command still exists in the interactive CLI; otherwise delete the entry. Delete
`skill` and `cli` entries outright.

**Screen data changed.** Open the recording in `native/tests/claude-cli/<request>.json` and the screen's code in
`native/src/ui/chat/screens.rs` (search for the request name, such as `get_usage`). Make the screen read the new shape,
keeping it working with the old one when that is easy. Update the command's `fields` to the paths the screen reads.

**Renamed command (note line).** Add the new name as its own entry; keep the old one only while Claude Code still has it.

## 3. Regenerate, test, mark as checked

```sh
cd native
TERN_WRITE_DOCS=1 cargo test commands_md     # rewrites COMMANDS.md from the list
cargo test                                   # all tests must pass
./scripts/check-claude-cli.sh --update       # must print "Nothing broken"; records the version and date in the list
TERN_WRITE_DOCS=1 cargo test commands_md     # COMMANDS.md shows the new version
```

Check the recordings before committing: `grep -il "@" native/tests/claude-cli/*.json` must find nothing, and they must
hold no names, paths or ids, because this repo is public.

## 4. Ship it

Commit on a branch named `claude-cli-<version>` with a message a user would understand, for example
"Checked with Claude Code 2.1.341: /new-thing added, /status reads its new format". Push it and open a pull request
against `main`. Do not create a `v*` tag; releasing is the maintainer's decision (see RELEASING.md).

Then tell the user, in plain words: which Claude Code version was checked, what was new or broken, what you changed,
and which `wanted` screens are still to build (the check lists them).
