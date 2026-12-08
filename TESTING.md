# Tern — manual test checklist

Install `Tern-0.1.0.pkg`, open a project (`tern /path/to/project` or the Open folder button). Tick each line. ⌘ = Cmd.

## 0. Look and reading
- [ ] Text is comfortable to read in the tree, editor and chat. If not: Settings → Reading (Interface size, Code size, Chat text size, Chat font) or `/theme`.
- [ ] Dark and light both readable (`/theme`).

## 1. Layout (agent-first)
- [ ] ⌘1 (or the folder icon in the rail) hides the file tree completely; restart Tern — it stays hidden.
- [ ] ⌘⌥A = Agent Mode: tree hidden, Claude full width. Press again to come back.
- [ ] ⌘` opens/focuses Claude. Layout buttons: 1, 2 (side by side / stacked), 3, 4 panes; drag a pane's ⠿ handle onto another to swap.

## 2. Talking to Claude (streaming, thinking, tools)
- [ ] Send "explain this project": text appears as it is written, nothing waits for the end.
- [ ] Ask something hard with effort High (`/effort high`): a "Thinking" block shows live, then "Thought for Ns".
- [ ] Ask "run `sleep 10 && echo hi`": the Bash card shows the command as it is typed, a ticking timer, and the line "Running Bash …" — no generic loader.
- [ ] While it runs press **Ctrl+B**: it moves to the background, a chip appears, click it to see output / Stop.
- [ ] Click a tool card: input, output, diff. Click a file name: opens in the editor. "Preview" on an .html/.svg/.png file Claude wrote opens a popup.
- [ ] Ask Claude to "use an agent to count files here": a sub-agent card; click it (or its chip above the box): own view with live steps, status, tokens; tabs switch between agents; ← Main goes back.

## 3. Control while it works
- [ ] Esc or Ctrl+C interrupts. Typing while it works queues the message (chip with ✕). **Ctrl+X Ctrl+S** interrupts and sends it right now.
- [ ] A permission card appears for something outside the project (e.g. "write /tmp/x.txt"): Allow / Allow for this session / Deny all work.
- [ ] "ask me which of two options I prefer using the question tool": question card; the answer reaches Claude.
- [ ] `/model` → plan mode (Shift+Tab cycles mode): "plan how to add X" → plan card with Approve / Keep planning + feedback.

## 4. Input
- [ ] ↑ / ↓ in the box walk through earlier prompts. `@Che…` completes file names. Paste an image (⌘V) → thumbnail attaches. Paste a copied text file → inserted as a block. Drag files from Finder into the window → `@paths`.
- [ ] `!ls` runs a shell command and shows output. Shift+Tab cycles permission mode. Ctrl+O expands every tool call/thought.
- [ ] Mic button: dictate (allow Microphone + Speech Recognition when macOS asks). If macOS blocks it, use Fn Fn.
- [ ] `/vim` then Esc, `0`, `x`, `i` … vim keys in the box.

## 5. Commands (each opens a native screen — none say "use the terminal")
`/model` `/effort` `/context` `/usage` `/cost` `/status` `/mcp` (Reconnect / Disable) `/agents` `/skills` `/plugins` `/memory` (edits CLAUDE.md) `/config` (add an env var; Raw JSON tab) `/permissions` (add `Bash(ls:*)`) `/hooks` (add a hook) `/doctor` `/login` `/logout` `/output-style` `/theme` `/add-dir` `/rewind` `/rename` `/copy` `/export` `/changes` `/btw` (side question) `/ultrareview` (only runs on the button; may be blocked by your plan) `/remote-control` (off until you press) `/chrome` `/color` `/focus` `/reload-plugins` `/bug` `/help` `/compact` `/clear` `/resume`.
- [ ] `/rewind`: pick an earlier message → the conversation goes back to just before it and the text returns to the box ("+ files" restores files too).
- [ ] Any custom command / skill you own shows in the `/` list and works.

## 6. Rich output
- [ ] "draw a flowchart in mermaid" and "ER diagram of orders, customers, products": rendered diagrams, **Open larger** (zoom), Copy SVG.
- [ ] "show a small html page in an html code block": live preview, Open larger. A markdown table renders as a table; code has colours + Copy.

## 7. Safety net and parallel work
- [ ] After a turn that changed files: Checkpoint row → click to see the diff → Restore → Undo restore.
- [ ] ⎇ button: a session in its own git worktree; Review & merge.
- [ ] Highlight code in the editor → "Ask Claude" button; ⌘⌥K sends `@file#lines`.
- [ ] Run panel (⌃R): a failing task offers "Ask Claude to fix".

## 8. Projects, editor, PhpStorm keymap
- [ ] ⌘N class, ⌘⇧N file, ⌃⇧F find in files, double ⇧ search everywhere, ⌘B go to declaration, ⌘D duplicate (your real keymap).
- [ ] Two projects open: each has its own Claude sessions and language server status; Settings → per-project JDK / Android SDK.
- [ ] File menu → Open Project…; `tern <folder>` from a terminal.

## 9. Resilience
- [ ] Quit and reopen: sessions and drafts are back; the next message resumes the conversation.
- [ ] Leave a session idle > 4 min (Settings → Keep Claude warm): the process stops (RAM) and revives on the next message.
- [ ] Kill the claude process from Activity Monitor mid-turn: the chat says it stopped and the next message resumes.

## Java / Spring Boot (light support)
Open a folder with `pom.xml` or `build.gradle(.kts)` (a Spring Boot starter works).
1. Open a `.java` file: syntax colouring, `JVA` badge; `.kt`, `.properties`, `.gradle`, `pom.xml` also coloured.
2. Symbols (⌘O / ⌘⇧O / ⌘F12): classes and methods appear; `@GetMapping` etc. routes are listed as endpoints.
3. Run panel: group **Spring Boot** (or **Java**): Run, Run with profile “dev/prod” (from `application-*.properties/yml`), Debug on :5005, Test, Package, Clean. Uses `./mvnw` / `./gradlew` when present, else `mvn` / `gradle`.
4. Missing JDK or Maven shows the fix hint in the toolchain list. Low-RAM mode caps Maven/Gradle heap.
5. No Java language server is started (stays light). Everything else is the same as other projects.

## /model and /effort pickers
`/model` opens a list like `/resume` (cursor on the current model). ↑/↓ move, typing filters (or type any model id → “Use …”), Enter picks and closes, Esc closes. `/effort` is its own list. The two chips under the box (model, effort) open the same pickers. Works even when the message box has focus.

## Permission modes
Mode chip / Shift+Tab cycles: Ask every time → Auto-edit → **Auto (Claude decides)** → Plan → Skip permissions. Auto lets Claude run what it judges safe and only asks for risky things. Same list in Settings → Default Claude mode and /config.

## Suggested prompts, finished agents, no side-scroll
- After a reply, a grey suggestion appears inside the message box (CLI-style). → or Tab turns it into real text; typing anything else replaces it. Settings → Suggest next prompts turns it off (it costs one small extra model call per turn; on by default like the CLI).
- The sub-agent strip lists only running agents. “Show N finished” reveals the done ones; they always stay clickable in the conversation.
- The chat and the tab strips never show a sideways scrollbar; wide code and tables scroll inside their own box.
- Tool cards: expand one with long output (e.g. `cat` a big file): it scrolls sideways and up/down inside the card, with a visible scrollbar.

## Claude's questions (AskUserQuestion)
Ask Claude to "ask me 3 questions with options before you start". One question at a time with tabs (✓ when answered) and a Review step. ↑/↓ move, Space picks, number keys pick, Enter = next (or send), ←/→ switch questions, "Type something else…" is its own option. Multi-choice questions show checkboxes. Options with a preview show it beside the list. After sending, the card collapses to a summary.

## ✨ Improve prompt
Type a rough prompt (typos fine), click **✨ Improve** (or ⌘⇧I). Claude rewrites it into a clear engineering prompt (goal, context from this session, constraints, done-when) and puts it in the box without sending. Edit if you like, press Enter. **↶ Original** brings your text back. Uses the session's own context (Claude Code's side question), so it does not add anything to the conversation.

## Search the conversation, margin selection, restart
- **⌘F** while in the chat (or with no file open): search box over the conversation. Every match is highlighted (thoughts and tool results included; cards open while searching), count shows “3 / 17”, Enter / ⇧Enter or ↑↓ move, **Only matches** hides other messages, Esc closes. In the editor ⌘F still searches the file.
- Make the window wide (the chat column stays 920px, centred). Start a drag in the empty space left or right of a message, between two messages, or beside a card or code block: the selection starts at the nearest line (left of a line = its first letter, right of it = its end), never at the top of the chat. Dragging below or above the chat scrolls it. Automated in WebKit at 2560px: `node e2e/select.mjs` (needs `npm run dev`).
- **↻** next to the mic (or `/restart`): restarts Claude for this session with the same conversation (`--resume`), reloading tools, MCP servers, plugins and settings. Asks first if Claude is working.
- **Continue in terminal** (terminal icon next to ↻, or `/terminal`): opens this same conversation in the interactive Claude Code CLI in Tern's terminal panel. Use it for things only the interactive CLI offers, e.g. **Artifacts** (they don't load in the mode Tern's chat runs Claude in). Afterwards press ↻ in the chat to pick up what happened.
- Click into the message box of a new or idle session: Claude starts in the background right then, so MCP servers and claude.ai connectors (Claude Docs, Figma…) are usually connected by the time you send. Ask "which Claude_Docs tools do you have?" as the first message after ~20 s: they should be listed.

## Artifacts from the chat (publish_artifact)
Ask in the chat: "make a small HTML page about X and publish it as an artifact" (or "update https://claude.ai/artifact/… with this page"). Claude builds the page and calls **publish_artifact** by itself; the card runs ~15–60 s and the link comes back in the chat (new artifacts are private). Behind it, Tern runs a short interactive Claude Code session in the background (Claude Code keeps Artifacts off in `-p` mode, which the chat uses). Needs a claude.ai login (`/login`).
- Auto-scroll: while Claude writes, the chat follows only if you are at the bottom. Scroll up to read: it stays put and a **↓ Latest** button appears. Click it (or scroll to the end, or send a message) and following resumes.
- Suggested answer: when Claude ends with a question and options (e.g. "- No: … / - Yes: …"), the likely answer appears as grey text in the box within ~2 s; → or Tab makes it real, typing replaces it. The option Claude marks “recommended” is used directly; otherwise Tern asks Claude briefly on the side.
- Every chat session gets a hidden one-line system note telling Claude to publish artifacts with publish_artifact (not shown in the chat). Sessions started before this update: press ↻ once.
- publish_artifact speed/reliability: an update to an existing link takes ~8–13 s (checked 3/3). The helper uses the chat session's model, runs in ~/.tern/publisher without your MCP servers/hooks, allows only the Artifacts publish when Claude Code asks permission (public pages), and reports a failure reason within seconds. Its last run is logged at ~/.tern/publisher/last-run.log.

## Claude CLI view (left menu, Claude mark with ›_)
The real interactive `claude` (not `-p`), one session per pane, with Tern's input bar under it. Automated: `node e2e/cli.mjs` (needs `npm run dev`).
- Click the ›_ Claude button in the left menu: a pane starts `claude --session-id <id>` in the project. Everything the CLI has works as in a terminal (Artifacts, / commands, dialogs).
- Type in the bar, Enter sends; ⌥Enter or ⇧Enter for a new line (several lines go to the CLI as one paste). ✨ Improve (⌘⇧I) rewrites the draft first; 🎤 starts macOS Dictation; pasting an image passes it to the CLI (Ctrl+V).
- With the bar empty, ↑ ↓ Enter Esc Tab ⇧Tab go to the CLI, for its own pickers and permission dialogs; Ctrl+C always does. You can also click into the CLI and type there.
- Split · new session adds a pane beside the others; Resume… opens an earlier conversation (from the chat, a terminal or this view). ↻ restarts with `--resume`; ✕ closes (the conversation stays).
- File paths in the output (src/x.ts:12) open in the editor. Open in chat (speech-bubble icon) moves the conversation to the chat view; the chat's Continue in terminal button opens it here.
- **Rich** (pane header) opens the same session beside the CLI, read live from Claude's session log: your messages, rendered text, tool cards with results and diffs, thinking, and tokens per turn. The % in the header is how full the context is (assumes a 200k window unless the model id ends in [1m]).
- ⌘F in the view (or the 🔍 in a pane) searches that pane's whole conversation with highlights; Enter / ⇧Enter step, Esc closes.

## Chat engine: Stream or CLI
Each chat session has an engine chip next to the permission mode: **Stream** (`claude -p`, as before) or **CLI** (the real interactive `claude` runs hidden behind the same chat). Click it to switch; the conversation continues (`--resume`). Settings → Claude → Engine sets it for new sessions.
- CLI engine: messages, tool cards, sub-agents, permission cards, Claude's questions and plan approval all show as usual. They come from the session log, Claude Code hooks and its status line (passed with `--settings`; your own settings files are untouched). Images are attached by pasting their file path into the CLI.
- Replies appear a block at a time (the log is written per block), not word by word.
- The ›_ chip shows the real CLI screen in a drawer. It opens by itself when the CLI shows a dialog of its own (or sits at a start screen); type there, Esc closes CLI dialogs. Text typed there shows in the chat too.
- /mcp, /usage, /context, /status, /btw, /skills, /rewind and similar open the CLI's own version in the drawer. Model and effort changes restart the CLI with --model / --effort (the CLI's /model would also change your default).
- Automated: `node e2e/clieng.mjs` (demo), `cargo test clieng` (translation), and against the real CLI: `cd src-tauri && cargo build && TERN_LIVE=1 cargo test live_cli_engine -- --ignored --nocapture` (one short turn: Bash permission, a question, the result).
