# Claude Code / Claude app parity — investigation

Method: read `claude --help` (v2.1.335) and captured real sessions with `--output-format stream-json --verbose
--include-partial-messages --forward-subagent-text` (thinking, tools, a sub-agent) plus a stream-json-input session with
`--permission-prompt-tool stdio`. Everything under "Claude emits" below was seen in those captures, not assumed.

## Claude emits (and Tern does not use yet)
| Event | Seen as | Gives you |
|---|---|---|
| Thinking | `stream_event` thinking_delta, `assistant` content `thinking`, `system:thinking_tokens` | live reasoning text + token estimate |
| Tool calls | `assistant` content `tool_use` (+ `input_json_delta` while streaming) and `user` `tool_result` with `tool_use_result` | command + full input, output, error flag, structured results |
| Sub-agents | `tool_use` name **Agent**/**Task**, `system:task_started/task_progress/task_updated/task_notification`, nested messages with `parent_tool_use_id` + `agent_id` | what each sub-agent does, its tokens / tool count / duration, final summary |
| Usage | `result.usage`, `modelUsage`, per-message `usage`, `ttft_ms`, `duration_api_ms`, `num_turns`, `subagent_stats` | input/output/cache/thinking tokens, per-model split, context size |
| Rate limits | `rate_limit_event` (five_hour, seven_day utilization + reset) | the plan-usage meter |
| Session facts | `system:init`: model, permissionMode, tools(69), mcp_servers(+status), agents, skills, plugins, slash_commands, output_style | model badge, MCP health, agent/skill lists |
| Permission prompts | `control_request` `can_use_tool` (tool, input, `permission_suggestions`) when run with `--input-format stream-json --permission-prompt-tool stdio`; answer with `control_response` allow/deny | real Allow / Always / Deny dialogs (corrects my earlier "impossible in -p") |
| Control | `control_request` interrupt, set model / permission mode, get usage; caps `interrupt_*`, `ask_user_question_*` | real interrupt, switch model/mode mid-session, AskUserQuestion answers |
| Other | `system:permission_denied`, `commands_changed`, `status`, hook events (`--include-hook-events`), `prompt_suggestion` (`--prompt-suggestions`), compact boundaries | denied-tool notices, live command list, hook log, suggested next prompt |

## Gap list (Claude app / CLI vs Tern today)
Legend: ✅ have · 🟡 partial · ❌ missing

**Conversation rendering**
- ✅ Streaming text, markdown (headings, lists, bold, code), clickable file links, copy-on-select, checkpoints/restore (≈ /rewind)
- ❌ Thinking blocks (live, collapsible, token count)
- 🟡 Tool calls: one-line summary only → ❌ full input (Bash command), output/result, errors, durations, grouping; ❌ Grep/Glob/Read/WebFetch/WebSearch/MCP-specific cards
- 🟡 Edit diff (old→new only) → ❌ Write/MultiEdit/NotebookEdit diffs with line numbers, "open in diff"
- ❌ Sub-agents: nested card, live progress, tokens/tools/time, result. **Today sub-agent tool calls leak into the main chat as if the main agent ran them.**
- ❌ Todo/task list panel · ❌ background task (Bash run_in_background, Monitor) status · ❌ hook output
- ❌ Tables, syntax-highlighted code blocks with Copy button, images, mermaid
- ❌ Copy message, edit & resend a previous message, retry, fork conversation (`--fork-session`)

**Control**
- ❌ Permission prompts (Allow once / Always / Deny, session rules) — needs the stdio control protocol
- ❌ Plan mode: show the plan and Approve / keep planning · ❌ AskUserQuestion (options UI)
- 🟡 Interrupt: Ctrl+C/Stop kills the process → ❌ graceful interrupt that keeps the session warm
- ❌ Queue the next message while Claude works · ❌ per-session model, effort, fast mode, thinking toggle
- 🟡 Permission mode chip (3 of 6 modes; missing auto, manual, dontAsk) · ❌ allowed/disallowed tool rules, `--add-dir`, system-prompt append, output style, max budget

**Awareness**
- 🟡 Cost per session → ❌ tokens (in/out/cache/thinking), context-window meter, per-turn stats, TTFT/duration
- ❌ Plan-usage meter (5-hour / weekly utilization, reset time) · ❌ model name badge
- ❌ MCP servers list with connect status / reconnect (e.g. two of your servers are failing) · ❌ agents, skills, plugins browsers
- 🟡 Slash commands: list works; ❌ built-ins that need Claude's UI (/compact, /model, /context, /mcp, /memory, /agents, /init, /cost, /review as screens) · ❌ prompt suggestions · ❌ memory (CLAUDE.md) editor / `#` quick note
- ❌ Compaction notices + autocompact setting

**Input**
- 🟡 `@file` only via ⌘⌥K → ❌ `@` autocomplete (files, symbols, agents, MCP resources) · ❌ image paste/drag · ❌ multi-line attachments

**Sessions**
- ✅ Parallel sessions, panes, worktrees, resume · ❌ rename session (`-n`), search sessions, session list with status in a sidebar

## Architecture change this needs
Today: one short-lived `claude -p` process per message. That is why permission prompts, graceful interrupt, queueing, model
switching and live usage are impossible. Needed: **one long-lived `claude` process per session** using
`--input-format stream-json --output-format stream-json --include-partial-messages --forward-subagent-text
--permission-prompt-tool stdio`; user messages and control messages go to its stdin, and the parser grows an event model
(thinking, tool with result, sub-agent tree, usage, permission request). `--resume <id>` still restores a conversation.

## Proposed phases
1. **Event model + rendering**: thinking, tool cards with input/output, sub-agent tree (fixes the leak), usage/context/rate-limit meters, tables + code blocks. (No process change; biggest visible win.)
2. **Persistent process + control protocol**: permission dialogs, graceful interrupt, message queue, model/effort/mode switching, plan approval, AskUserQuestion.
3. **Awareness and input**: MCP/agents/skills/plugins panels, built-in slash commands as screens, `@` autocomplete, image paste, memory editor, rename/search sessions, fork/edit/retry.


## Status against the real CLI (checked with `claude` 2.1.x, `init` event + `--help`)
Legend: ✅ done · ➕ done and better than the CLI · ⏳ not yet

| CLI / app feature | Tern |
|---|---|
| Streaming text, thinking | ✅ real stream, ➕ paced typewriter reveal, thinking block with duration |
| Tool calls with input/output | ➕ expandable cards, diffs, file Preview popup, jump-to-file |
| Sub-agents | ➕ cards + own view per agent (live steps, status, tokens, tabs to switch), strip above the box |
| Permission prompts, AskUserQuestion, plan approval | ✅ cards (➕ "allow for this session", feedback on plan) |
| Esc / Ctrl+C interrupt, message queue | ✅ |
| `/model`, `/effort` | ➕ two separate /resume-style pickers (filter, ↑/↓, Enter, Esc) with real model ids, 1M variants, opusplan, custom id; `/model x` direct |
| `/mcp /agents /skills /plugins /usage /context /cost /status /memory /help` | ➕ as screens with meters |
| `/compact /clear /resume /rename /copy /export /diff /init …` | ✅ built-ins; every command the CLI reports in `init` is listed and sent through |
| `/config /doctor /hooks /permissions /vim /theme` (terminal UI) | ⏳ shown as "run in terminal" |
| ↑/↓ history, Shift+Tab mode, Ctrl+O expand, `!` shell, `@file`, image paste | ✅ (file paste: text files inline, drop by path ⏳ in Tauri) |
| Markdown, tables, code | ➕ syntax colour, Copy; Mermaid diagrams, HTML/SVG live preview, images in a popup |
| Context / cost / plan usage | ➕ always-visible ring, chips, per-turn footer |
| Checkpoints & rewind | ➕ per-turn file checkpoints with Restore/Undo; ⏳ rewind of the *conversation* |
| Background agents (`claude agents`, `--bg`), hooks editor, status line, vim mode, output styles, voice | ⏳ |


## Round 3 (everything the CLI does that Tern lacked)
The CLI's control channel (probed with the installed 2.1.335) offers: `list_models`, `get_context_usage`, `get_usage`, `get_status`, `mcp_status/toggle/reconnect`, `get_hooks_listing`, `list_permission_rules`, `background_tasks`, `stop_task`, `get_task_output`, `rewind_files`, `side_question`, `set_max_thinking_tokens`, `export_conversation` … Tern now uses these for its screens (`ctl()` in store.ts), so they show what the CLI knows.

| Feature | Tern |
|---|---|
| Every terminal-only command (`/config /permissions /hooks /doctor /login /logout /output-style /theme /vim /add-dir /rewind /color /focus /reload-plugins /bug /ide`) | ✅ native screens |
| Rewind the *conversation* (Esc Esc) | ✅ forks the transcript before your message, optional file restore |
| Tool input shown as it is typed, running command with timer, no generic loader | ✅ |
| Ctrl+B background a running command; background task chips with live output and Stop | ✅ |
| Ctrl+X Ctrl+S send now (interrupt + send) | ✅ |
| Status line from settings.json | ✅ |
| Files dragged from Finder → `@paths` | ✅ |
| Agent Mode (⌘⌥A): file tree hidden, chat full width; tree visibility remembered | ➕ |
| Voice input (mic button, WebKit speech; Fn Fn fallback) | ✅ engine present in the real window; mic permission is a manual check |
| `/btw` side question, `/changes` workspace diff, `/ultrareview`, `/remote-control`, `/chrome` (`--chrome`), live `/skills` | ✅ via the control channel |

| Artifacts (publish / update claude.ai artifact links) | ➕ `publish_artifact` tool in every chat session: Claude calls it itself; Tern runs a short interactive Claude Code helper in the background (Artifacts are off in `-p`, per the official docs). VS Code's panel has no equivalent; it sends you to the terminal. |
