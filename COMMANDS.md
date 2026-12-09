<!-- Generated from native/claude-commands.toml by `cargo test` (TERN_WRITE_DOCS=1). Edit the .toml, not this file. -->
# Claude Code commands in Tern

Checked against **Claude Code 2.1.340** on 2026-12-09. To check a newer Claude Code: `native/scripts/check-claude-cli.sh`.

How Tern shows each command:

- **Tern screen**: Tern's own view, in the chat's style.
- **Tern action**: Tern does it itself.
- **Claude works**: a skill or prompt; Claude does the work in the chat.
- **Claude Code**: passed to Claude Code; with the CLI engine its own screen opens in the chat.

26 Tern screens, 18 Tern actions, 25 handled by Claude, 13 passed to Claude Code.

## Tern screens

| Command | What it does | Data | Notes |
|---|---|---|---|
| `/add-dir` | Give Claude another folder |  | interactive CLI only |
| `/agents` | Available sub-agents | `init:agents` |  |
| `/btw` `/side` | Ask a side question without interrupting |  | interactive CLI only |
| `/changes` | Files Claude changed, with line counts |  | Tern only |
| `/chrome` | Claude in Chrome (browser control) |  | interactive CLI only |
| `/config` `/settings` | Claude settings (model, style, env…) `key=value` | `file:~/.claude/settings.json` |  |
| `/context` | Context window fill | `control:get_context_usage` |  |
| `/cost` | Tokens and cost of this session | `stream:result usage` | interactive CLI only |
| `/doctor` | Check install, sign-in, settings, MCP `[prompt-audit [<path>]]` | `shell:claude doctor checks` |  |
| `/help` | What you can do here |  | interactive CLI only |
| `/hooks` | Commands that run around tool calls | `file:settings.json (hooks)` | interactive CLI only |
| `/ide` | About the IDE connection |  | interactive CLI only |
| `/login` | Sign in to Anthropic | `shell:claude auth` | interactive CLI only |
| `/logout` | Sign out | `shell:claude auth` | interactive CLI only |
| `/mcp` | MCP servers and their state `[reconnect\|enable\|disable [<server>\|all]]` | `control:mcp_status` |  |
| `/memory` | Edit CLAUDE.md | `file:CLAUDE.md` | interactive CLI only |
| `/output-style` | How Claude writes `[style]` | `file:settings.json (outputStyle)` |  |
| `/permissions` | Allow / ask / deny rules | `file:settings.json (permissions)` | interactive CLI only |
| `/plugins` | Installed plugins | `init:plugins` | interactive CLI only |
| `/remote-control` `/rc` | Let the Claude app continue this session |  | interactive CLI only |
| `/rewind` | Go back to an earlier message | `file:session transcript` | interactive CLI only |
| `/skills` | Available skills | `init:skills` | interactive CLI only |
| `/status` | Model, folder, session | `control:get_status` | interactive CLI only |
| `/theme` | Dark / light, fonts, size, vim keys |  | interactive CLI only |
| `/ultrareview` | Cloud multi-agent review of this branch |  |  |
| `/usage` | Plan usage and resets | `control:get_usage` |  |

## Tern actions

| Command | What it does | Data | Notes |
|---|---|---|---|
| `/bug` | Report a problem to Anthropic |  | interactive CLI only |
| `/clear` | Start a fresh session `[name]` |  |  |
| `/color` | Colour this session's tab `[red\|blue\|green\|yellow\|purple\|orange\|pink\|cyan\|default]` |  |  |
| `/compact` | Summarize the conversation to free context `<optional custom summarization instructions>` |  |  |
| `/copy` | Copy the whole conversation |  | interactive CLI only |
| `/diff` | Review the files Claude changed |  | Tern only |
| `/effort` | Choose how hard Claude thinks `<low\|medium\|high\|xhigh\|max\|auto\|ultracode [on\|off]>` |  |  |
| `/expand` | Show every tool call and thought (Ctrl+O) |  | Tern only |
| `/export` | Save the conversation as Markdown |  | interactive CLI only |
| `/focus` | Hide tool calls, read just the answers `[on\|off]` |  |  |
| `/model` | Choose the model `<model>` | `control:list_models` |  |
| `/new` | Start a fresh session |  | Tern only |
| `/reload-plugins` | Restart Claude to reload plugins and settings `[--force]` |  |  |
| `/rename` | Rename this session `[name]` |  |  |
| `/restart` | Restart Claude for this session (same conversation; reloads tools, MCP, settings) |  | Tern only |
| `/resume` | Resume a past conversation in this project | `file:~/.claude/projects/*.jsonl` | interactive CLI only |
| `/terminal` `/cli` | Continue this conversation in the interactive Claude Code CLI (terminal panel) — e.g. for Artifacts |  | Tern only |
| `/vim` | Toggle vim keys in the message box |  | interactive CLI only |

## Claude works

| Command | What it does | Data | Notes |
|---|---|---|---|
| `/auto-mode-setup` | Teach auto mode about your environment, plus optional rule tweaks `[--request-id <uuid>] (--wizard posture=… scope=… depth=… --propose \| --expect-sha256 <64-hex> --apply-file <path>)` |  |  |
| `/batch` | Research and plan a large-scale change, then execute it in parallel across 5–30 isolated worktree agents that each open a PR. `<instruction>` |  |  |
| `/claude-api` | Reference for the Claude API / Anthropic SDK |  |  |
| `/claude-approvals` | Use BEFORE creating, changing, cleaning up or explaining a Claude Approvals policy file (.claude/approvals.yml) or custom classifier (.claude/classifiers/), or answering a question about its check, cost or speed `[what to change or explain]` |  |  |
| `/code-review` | Review the current diff, or a PR number/branch/path target, for correctness bugs (plus broken CLAUDE.md rules and cleanups where the model's recipe covers them; see /simplify) at the effort level given first, before any target (low\|medium\|high\|xhigh\|max: from few high-confidence findings to many, some uncertain; ultra: deep multi-agent review in the cloud); with no level given, it reuses the level you typed last `[low\|medium\|high\|xhigh\|max\|ultra] [--fix] [--comment] [<pr#>\|<branch>\|<path>] [--max-findings <n>\|all]` |  |  |
| `/dataviz` | Use this skill whenever you are about to create ANY chart, graph, plot, dashboard, or data visualization, in ANY output medium |  |  |
| `/debug` | Enable debug logging for this session and help diagnose issues `[issue description]` |  |  |
| `/deep-research` | Deep research harness |  |  |
| `/design-sync` | Sync a React design system to Claude Design `[<project hint, e.g. "Acme DS">]` |  |  |
| `/fewer-permission-prompts` | Scan your transcripts for common read-only Bash and MCP tool calls, then add a prioritized allowlist to project .claude/settings.json to reduce permission prompts. |  |  |
| `/goal` | Set a goal |  | wanted: goal card with progress |
| `/init` | Initialize a new CLAUDE.md file with codebase documentation |  |  |
| `/insights` | Generate a report analyzing your Claude Code sessions |  | wanted: report as a card |
| `/loop` | Run a prompt or slash command on a recurring interval (e.g `[interval] [prompt]` |  |  |
| `/plugin-authoring` | Make a mod: a change to Claude's own interface or behaviour, such as a theme, a panel or pane that stays beside the chat and updates, a band, status line, toast, slash command, or hook on tool calls |  |  |
| `/recap` | Generate a one-line session recap now |  | wanted: show the recap as a card |
| `/run` | Launch and drive this project's app to see a change working |  |  |
| `/run-skill-generator` | Author or improve the run-<unit> skill - a per-project skill that tells agents how to build, launch, and drive this project's app |  |  |
| `/schedule` | Create, update, list, or run cloud scheduled tasks (formerly "routines"): each starts a cloud agent on a cron schedule or once at a set time. |  |  |
| `/security-review` | Complete a security review of the pending changes on the current branch |  |  |
| `/simplify` | Review the changed code for reuse, simplification, efficiency, and altitude cleanups, then apply the fixes `[<target>]` |  |  |
| `/team-onboarding` | Help teammates ramp on Claude Code with a guide from your usage |  |  |
| `/update-config` | Use this skill to configure the Claude Code harness via settings.json |  |  |
| `/verify` | Verify that a code change actually does what it's supposed to by exercising it end-to-end and observing behavior |  |  |
| `/workflow-authoring` | Reference for writing a Workflow tool script (script API and gotchas, resume, quality patterns, worked examples) |  |  |

## Claude Code

| Command | What it does | Data | Notes |
|---|---|---|---|
| `/advisor` | Let Claude consult a stronger model at key moments `[fable\|opus\|sonnet\|off]` |  | wanted: picker like /model |
| `/autocompact` | Set how full the context gets before auto-summarizing `[auto\|<tokens>]` |  | wanted: slider in /context |
| `/design` | Grant or revoke Claude agent access to your Design projects `consent \| revoke` |  |  |
| `/design-consent` | Grant Claude agent access to your Design projects |  |  |
| `/design-revoke` | Revoke Claude agent access to your Design projects |  |  |
| `/extra-usage` | Renamed to /usage-credits |  |  |
| `/fast` | Toggle fast mode (Opus 5.5) `[on\|off]` |  | wanted: on/off switch next to the model chip |
| `/heapdump` | Dump the JS heap to the Desktop; on Linux with no Desktop folder, the home directory |  |  |
| `/import` | Import config from another AI coding agent |  |  |
| `/list-agents` | List subagents, teammates, and other Claude sessions you can message |  | wanted: list like /agents |
| `/reload-skills` | Pick up skills added or changed on disk during this session |  |  |
| `/skill-doctor` | Show which loaded skills are unused and costing context |  | wanted: list like /skills |
| `/usage-credits` | Configure usage credits or request them from your admin when you hit a limit |  | wanted: section in /usage |

