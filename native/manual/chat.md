# Claude in Tern

Tern's Claude panel runs Claude Code itself: each chat session is its own long-lived Claude Code process in the project's folder (or on the other Mac for a remote project). Tern draws the conversation (Markdown, tool cards with diffs, sub-agents, todo lists), answers Claude Code's permission, question and plan requests with cards, and adds its own tools (tern_help, tern_view, databases, Docker, web panel, Run tasks, terminals). Sessions belong to a project, keep running in the background, and can run in git worktrees. Two engines exist: Stream (the default, `claude -p` with stream-json) and CLI (the real interactive `claude` in a hidden terminal). Tern sends only what the user typed plus pasted images; Claude learns what the user has open by calling tern_view.

## Shortcuts for Claude

Default keys; the user can change every one in Settings → Shortcuts (the topic "shortcuts" lists the user's current keys).

- "Toggle Claude Panel" (⌘` or ⌘2, action id Tern.ToggleClaude): panel hidden → shows it and puts the cursor in the message box; panel shown but focus elsewhere → focuses the message box; focus already in the box → hides the panel and returns focus to the editor.
- "New Claude Session" (⌘⌥N, Tern.NewSession): a new session in this project (see Sessions).
- "New Claude Session in a Git Worktree" (⌘⌥W, Tern.NewWorktreeSession): a new session working in its own git worktree and branch (see Worktree sessions).
- "Send Selection to Claude" (⌘⌥K, Tern.SendToClaude): puts the editor selection into the message box as `@file#L10-20` followed by the code in a fence (the fence only when the selection spans under 60 lines); with no selection it inserts `@file `. It never sends: the user adds a question and presses Enter.
- "Agent Mode: hide the file tree, give Claude the room" (⌘⌥A, Tern.AgentMode): hides the file tree, shows the Claude panel and maximizes it. Pressing it again brings the tree back (if it was shown before) and un-maximizes.
- In a chat pane (fixed keys): ⌘F find in chat, ⌃C stop, ⌃O expand/collapse all tool calls, ⌃B send the running command to the background, ⌘⇧I improve the prompt.

## The Claude panel: docking, maximizing, hiding

- Docks at the side (default) or at the bottom: the dock button at the right end of the panel's header bar switches. Drag the panel's edge to resize it.
- Maximize/shrink button (only when docked at the side and editor tabs are open): Claude takes the middle of the window instead of the editor. Opening a file un-maximizes it. The rail's "files" button (side dock with tabs open) also hides or brings back the open files. With no file open, a side-docked Claude fills the middle by itself.
- Hide: "Toggle Claude Panel" (above). Closing the last session also hides the panel; it reopens with a new session.
- Header bar, left to right: session tabs; "+" (new session); green "⎇" (new worktree session); a database chip when the project has database connections (the connection name or "N databases"; tooltip "Claude can use: A, B (as each connection allows). Every session sees new connections at once."; click opens Databases); split buttons 1, 2c (side by side), 2r (stacked), 3 (two on top, one below), 4 (2×2); maximize/shrink; dock toggle.
- Splits: choosing a split fills the panes with existing sessions, then creates blank "Session N" ones for the rest. With more than one pane, docked at the side and editor tabs open, the panel maximizes by itself. Closing sessions shrinks the split.
- Each pane in a split has a header: grip "⠿" (drag onto another pane to swap them), status dot, title, worktree chip, "Review & merge" (worktree sessions), ×. The focused pane has a clay border; others are dimmed. Text can be selected only in the pane under the pointer.
- Empty pane: "Start a session. Each session is its own Claude Code process in <project>." with a "New session" button.
- Status dot (tabs and pane headers): clay, pulsing = working; amber = waiting for the user (a card); green = done; red = error; grey = idle.

## Sessions

- Sessions belong to a project: each project has its own tabs, panes and split. Switching project (⌥⌘P) shows that project's sessions; the others keep running.
- New session ("+", ⌘⌥N, `/clear`, `/new`): titled "Session N"; mode, model, effort and engine come from Settings → Claude. It takes a free pane or replaces the active one. `/clear` does not wipe anything: the old session stays as a tab (its `[name]` argument is ignored).
- Switch: click a tab (it goes into the active pane and its unread dot clears), or click inside a pane.
- (0.12.0) A session in a window of its own: drag its tab out of the tab bar, or its menu → "Move Tab to New Window" (topic app: Tabs and panels in windows of their own). Its window shows the conversation and its message box only.
- Tabs: status dot, ⎇ for worktree sessions, title, clay "•" when a turn finished while the session was not visible, × (on the active tab; on an inactive one when the mouse is over it: tap a tab to select it, then ×), a bottom border in the session's color. A tab shown in a pane but not active has a faint clay underline. Drag a tab onto another to reorder. (0.15.0) Many tabs shrink, then the bar scrolls; "+" and "⎇" stay at its end; a tab's tooltip (or a long press) shows its whole title (topic app, "Tab bars").
- Right-click a tab: "Rename…", "Fork conversation", (0.11.0, your own session on a Tern Server) "Let others type" / "Stop letting others type", "Close", "Close other sessions" (when there is more than one).
- Rename: double-click the tab, "Rename…", or `/rename <name>` (0.11.0: the name is Claude Code's name too: written into its transcript as its own /rename does, so `claude --resume` shows it; on a Tern Server too) (`/rename` alone opens "Rename session"). Enter or clicking away saves, Esc cancels; 40 characters at most. A new session is auto-titled from the first 32 characters of its first message (worktree sessions keep their branch name).
- Color: `/color` alone cycles six colors; `/color <name>` sets red, orange, yellow, green, blue, purple (or violet), pink, cyan (or teal) or gray (or grey); `/color #hex` sets any color.
- Close: ends that Claude process. Chat sessions are otherwise never ended for being idle (a background shell or agent would die with them).
- Warm start: focusing an idle session's message box starts Claude early, so MCP servers are connected by the first send.
- (0.11.0) After an app restart, each session on this device shows its whole conversation again from Claude Code's own transcript (the same one `claude --resume` reads; taken only when it ends with the same message, else the kept copy stays). Before that, or without a transcript: the last 200 messages of each session come back, slimmed (tool inputs dropped, results cut to 1,500 characters, thinking to 4,000, pasted images dropped); busy sessions come back idle; the Claude conversation itself resumes on the next message. Drafts are kept per session.
- "Claude stopped unexpectedly. Send another message to resume the conversation.": the process died mid-turn. Queued messages it had not read are re-sent.

## History, resume, fork, rewind, edit

- `/resume` opens the picker "Resume a conversation…": Claude Code's conversations of this working folder (`~/.claude/projects/…`, newest 60), grouped Today / Yesterday / Previous 7 days / Older, each with "N messages · ⎇ branch" and its age. Type to filter, ↑/↓, Enter, Esc. An open conversation is switched to; otherwise a new session rebuilds the last 800 transcript lines (text, thinking, tool cards; not images) and continues it. Conversations without a real prompt are not listed.
- Fork: the turn footer's "Fork" or the tab menu's "Fork conversation" ("Nothing to fork yet" without a conversation). The new session "↳ <title>" gets a copy of the conversation (`--fork-session`), the same mode, model, effort, folder, worktree and engine, and Tern switches to it. Both continue separately.
- Rewind: "Rewind" under your message (it shows when you tap the message, or point at it with the mouse), or `/rewind`. The "Rewind" screen lists your messages newest first, each with "Conversation" (go back to just before it) and "Conversation + files" (also restore files from the checkpoints). The message text goes back into the box; the old transcript is kept, a new conversation id continues. With the CLI engine `/rewind` opens the CLI's own rewind.
- Copy: "Copy" under your message (shown the same way) copies its text.
- New line: "↵" in the bar under the message box adds a line (as ⇧Enter; Enter sends).
- An open tool row has "Copy command" and "Copy output".
- Edit puts your message in the box; if you were writing something, the status bar's "Undo" puts it back.
- Attach: "📎" in the bar under the message box opens the file picker (any files, from anywhere; as a drop or a paste does).
- The grey suggested prompt: a tap on its "→" takes it (as → or Tab).
- The active session tab's "⋯" opens its menu (Rename…, Fork, Close, Close other sessions), as a right-click does.
- The "/" and "@" menus close with a tap outside them (as Esc).
- Edit: "Edit" under your message (shown the same way) puts its text in the box (nothing is truncated; it is a new message).
- Retry: the turn footer's "Retry" re-sends your last message. "Copy" copies Claude's last reply.

## Worktree sessions

- "⎇" in the header or ⌘⌥W. Needs a git repository with at least one commit ("This project has no commits yet, so it cannot be branched"). In a project on another Mac or a Tern Server (0.6.7) the worktree is made there (`~/.tern/worktrees` of that machine), and Review & merge, Discard and pull requests act there with its git and gh.
- Creates `~/.tern/worktrees/<repo>-<slug>-<hex>` on a new branch `tern/<slug>-<hex>` from the current HEAD. Git-ignored node_modules, vendor, .env, .env.local and .venv are symlinked from the main checkout. The main checkout is untouched while Claude works; Claude's edits there do not reload the editor.
- The session is titled with the branch; the folder chip reads "worktree"; the pane header shows "⎇ branch" (grey once merged) and "Review & merge".
- "Review & merge" opens Review of the branch against its base, with "Merge" and "Discard". Merge commits everything ("Tern: <title>") and merges with `--no-ff` into whatever the main checkout has checked out: "Merged into <base>"; on conflict nothing changes ("Merge was not applied (nothing changed): …"). Discard removes the worktree and branch and closes the session at once, without confirmation.
- Closing a worktree session's tab leaves its folder and branch on disk.

## Working folder and extra folders

- The folder chip in the message box (tooltip "Working folder: X") opens "Working folder": "Claude runs in" the project root or the current subfolder, or "Choose another folder…" (starts a new conversation there). Not for worktree sessions or while Claude works.
- `/add-dir` ("Extra folders"): give Claude access to folders outside the project. "Add a folder…" picks one and restarts Claude with `--add-dir` (same conversation); ✕ removes one.
- ↻ "Restart Claude (same conversation)" or `/restart` / `/reload-plugins`: restarts the process with the same conversation so tools, MCP servers, plugins and settings reload. If Claude has background work (a background shell, a running agent, a teammate), a card asks first: "Claude started work in the background (a shell or an agent) that would stop. Restart when it is done." with "Later" / "Restart now". The same card appears for any change that needs a restart.

## The message box

- Placeholder "Ask Claude…", grows to 12 lines; its border takes the permission mode's color.
- Enter sends. ⇧Enter or ⌥Enter adds a new line.
- (0.18.1) **Text not sent is kept** with its chat, saved within about a second of typing (a very long text takes longer: one second more for every 64 KB): after quitting, a crash or an update it is in the box again. A project that is closed and opened again has its chats with text not sent as tabs again. A chat closed with × gives its text back when its conversation is resumed (`/resume`); one that never had a message is gone with it. It goes when it is sent or cleared. Attached files are kept (they are `@paths` in the text); **pictures in the box are not**: attach them again. For a chat on another machine the text is kept on this device, so another device does not see it. At most 100 chats that are not open keep their text (the oldest goes first).
- ↑ at the top of the box: earlier messages of this session; ↓ goes forward and back to the draft. ↑ in an empty box while messages are queued takes them back to edit.
- Esc: closes the / or @ menu; else vim normal mode if vim keys are on; else stops Claude when it is working. ⇧Tab cycles the permission mode. Tab or → accepts a grey suggestion.
- (0.18.2) ⌃Enter (as in the CLI) or ⌘Enter: "send now"; ⌃X then ⌃S within 1.5 s does the same. See "Sending while Claude works".
- Vim keys: `/vim` or `/theme` → "Vim keys in the message box" (h j k l w b 0 $ x dd i a A I o; "-- NORMAL --  (i to type)").
- Toolbar (it compacts with width; under 470 px a "⋯" menu holds Dictate, Restart, Improve, Expand, Search): folder chip, 🎙 "Dictate" (macOS Dictation), ↻ restart, "✨ Improve" (⌘⇧I; rewrites the draft into a precise prompt through a side question, nothing added to the conversation; "↶ Original" undoes), "⇱" expand all tool calls, search, mode chip, model chip, effort chip, context ring, 5-hour usage "NN%", session cost (0.11.1: its tooltip "Claude Code's estimate at API prices. On a subscription you are not billed this."; it is Claude Code's own total_cost_usd added up per session), send ↑ / stop ■.
- `!command`: runs in the session folder (`zsh -lc`, killed after 60 s, output capped at 60,000 characters) and shows as a Bash card. Claude does not see it.
- If `~/.claude/settings.json` has a `statusLine.command`, Tern runs it after each turn and shows its first line above the box.

## @ mentions, images, files, selections

- Type `@word` (at the start or after a space): a menu of the project's files ranked as Go to File ranks them (fuzzy: `@usrctl` finds `UserController.php`; open and recent files first; up to 50 rows, scrolling, the typed letters bold), with the same file rules as search (gitignored files too, no dependency or build folders; topic search). ↑↓ and Enter/Tab or a click inserts `@path `. It is ranked where the project is, in the background (the list for the previous letters shows until the new one comes); for a project on another machine only the top rows come to this device (an older Tern there sends its whole file list once, as before). Tern sends the mention as text naming the file; it does not attach the file's content itself.
- (0.18.2) **Files**: drop them on the chat, paste them (⌘V) or choose them with "📎": all three do the same, for any kind of file and for folders. Each is a small chip above the box with its name and ✕; a picture (png, jpg, gif, webp up to 8 MB, a copied picture too) is a small picture with ✕. The words in the box stay as typed. The same file twice is one chip.
  - Claude gets a picture as a picture; of any other file it gets the full path (`@"/path/with spaces.csv"`, before the text) and reads it itself. In the conversation the files stay chips: a tap opens one.
  - With several chats side by side, files go to the chat they are dropped on (dropped on the panel's tabs: to the one in use); that place is marked while dragging.
  - A project on another machine: Claude there cannot see this device's files, so a file is sent there first (of a folder everything but links that lead out of it: Tern says how many it left out), into the project's `.tern/attached/` (git leaves it out; the chip shows how far it is, a failed one is red and says why). Enter meanwhile: the message goes by itself when the files are there. ✕ removes the sent copy too; copies older than 30 days go by themselves. A file already on that machine (its own tree's rows) is only named. Pictures are not sent there: they are in the message.
  - A message put back into the box (Edit, Rewind, a queued one taken back) brings its files back as chips. Files not sent yet are kept with the box's text, over a restart too; pictures are not (attach them again).
  - A long text pasted stays text.
- Other ways text reaches the box (none of them sends): "Send Selection to Claude" (⌘⌥K); the small "Ask Claude" button that appears next to a fresh selection in the editor or a terminal (terminal text comes as "Regarding this terminal output:" plus a fence); the file tree's "Ask Claude about this / these / the project"; "Ask Claude" in Docker (with recent logs); "Ask Claude to fix" on a failed Run task.
- Settings → General "Auto-save" saves unsaved editor files before each message, so Claude reads what is on screen.

## What Tern sends with a message

- Only the text typed, the paths of the attached files, and the attached images (images go first, as image blocks). No open file, selection, cursor, terminal or git state is added.
- Context gets in through @ mentions, ⌘⌥K, paste, drop, or by Claude calling tern_view, which returns the project (and which Mac it is on), the current view, the file in the editor with cursor line and selected text, unsaved state, open tabs, files selected in the tree, terminal tabs (with dev-server addresses), web pages and the git branch. When the user says "this", "here" or "the selected…", call tern_view.
- Every session also carries a short note about Tern in the instructions of Tern's tool server (what the tools do; call tern_help for questions about Tern). Tern adds no other system prompt.
- The `/ide` screen says so too: "Tern is your IDE, nothing to connect. Claude asks Tern what you have open (the file, cursor line, selected text, terminals, pages) with its tern_view tool, opens files and views, runs tasks in terminal tabs you watch, and its edits appear in the editor with a diff. ⌘⌥K sends the selection with its file and lines; @ mentions files."

## / menu and prompt suggestions

- Typing `/` at the start (no space yet) opens the / menu: up to 12 matches (prefix first). Sources: Tern's command list ("BUILT-IN" and "CLAUDE CODE" badges), the user's and project's commands and skills (`~/.claude/commands`, `.claude/commands`, `~/.claude/skills`, `.claude/skills`, installed plugins as `plugin:name`), and anything else Claude Code reports ("Claude Code command"). Enter on an exact name runs it; picking a screen or action runs it at once, others insert "/name ".
- The custom command list is read once per project per app run: new command files show after restarting Tern.
- A custom command with the same name as a Tern screen goes to Claude, not the screen. A message with images that starts with "/" is sent as text.
- Grey suggestions in an empty box (→ or Tab accepts, typing clears; Stream engine only; Settings → Claude "Suggest next prompts"): Claude Code's own prompt suggestion, or Tern's: 1.5 s after a reply that ends with a question, the option Claude marked "(recommended)", "(suggested)" or "(default)", or else a short guessed reply.

## Sending while Claude works

- The message goes at once and shows as a "Queued" row ("Claude reads it at its next step · ↑ to edit", "Edit", "✕"); Claude reads it after its current tool, not after the whole turn, and it then appears in the conversation where Claude took it in. Withdrawing too late: "Claude has already read that message". If Claude stopped first: "Not sent (Claude stopped first): …".
- (0.18.2) **Send now** (⌃Enter, ⌘Enter, or "Send now" on a queued message): Claude reads what is in the box and everything queued right away, in the order you sent it. A command or agent that runs goes on in the background and Claude answers in the same turn (a command that just began can be moved only after about 3 seconds; one that cannot be moved within 6 is stopped). While Claude only writes, waits for your answer to a question or uses another tool, the turn is interrupted and your messages are next. A file still on its way to another machine: the messages go when it is there, still as Send now. Plain Enter queues, as before. When Claude is not working, ⌃Enter sends like Enter.
- Stop (■, Esc, ⌃C): interrupts like Esc in the CLI; (0.18.2) messages still queued are read next, and a team task goes on with them; the process stays up. It also stops running background agents and tasks. If Claude is still busy after 3 s, Tern ends the process and marks the turn "Interrupted".

## Permission modes

- Mode chip (click, or ⇧Tab in the box) cycles: "Ask every time" (no color) → "Auto-edit" (clay; accepts file edits) → "Auto" ("Auto (Claude decides)", green) → "Plan" (blue; Claude plans, changes nothing) → "Skip permissions" (red).
- "Skip permissions" asks first, once per app run: "Skip permissions starts Claude with --dangerously-skip-permissions: it runs any command and edits any file without asking. Continue?" ("Cancel" / "Continue"). After "Continue", switching any session to it again does not ask until Tern restarts.
- The mode changes live: Claude is told, nothing restarts.
- (0.17.0) The mode a new session starts in, the first that applies: 1. Settings → Claude "Default permission mode for new sessions" when it is not Default; 2. the mode last picked with the chip and used for a message (Ask, Auto-edit or Auto; Plan and Skip permissions are for that session only); 3. `permissions.defaultMode` in the managed settings or `~/.claude/settings.json` of the machine that runs the session; 4. Claude Code's default for programs (Ask every time). A project's own `.claude/settings*.json` is not read for it. The chip shows the mode; once Claude Code started, the one it says it runs in stays the conversation's.

## Model and effort

- Model chip (e.g. "opus") → "Choose a model…": Claude Code's own list ("The list comes from your Claude Code."), or the built-in fallback (Default, Fable 5.2, Opus 5.5, Sonnet 5.5, Haiku 5.5, Opus · 1M context, Sonnet · 1M context, "Opus plans, Sonnet builds"). Typing an unknown id offers "Use “X”". `/model <name>` sets it directly; it switches live. (0.14.0) The ticked row is the model the session runs: what you chose matches its row whether it was written as an alias ("opus"), a full id ("claude-opus-5-5") or with a suffix ("opus[1m]"); with nothing chosen, Default, or the row of the model Claude Code reports running when that is another one. "Current: <model> · <effort> effort" shows the model that really ran (as Claude Code reported it), else your choice until its next reply. The model chip, tern_sessions and the team list show the same. Choosing Default on a running session switches it back too.
- Effort chip → "How hard should Claude think?": Default, Low, Medium, High, Extra high, Max. `/effort low|medium|high|xhigh|max` sets it directly. Applying restarts the process (same conversation); while busy, "Effort applies from the next message".
- Defaults for new sessions: Settings → Claude "Model" (Default/Opus/Sonnet/Haiku) and "Effort" (Default/Low/Medium/High/Max).
- (0.14.1) What a session starts with: its own model and effort, every time its Claude starts or resumes (the first message, after a restart or an update of Tern, after a new effort or mode, on a machine, and when the machine restarts it by itself); a session with no choice of its own uses Settings → Claude's, and its chip shows that model. Choosing "Default" is a choice too: Claude Code decides. A click in the model list is kept at once; on a running session the chip shows "→ <name>" and the toast "Model: <name>…" until Claude Code confirms ("Model: <name>"), else "Model: <name>, from the next start (Claude Code did not confirm)" (no answer in 8 seconds counts as not confirmed). The model shown (the chip, /model's "Current", tern_sessions) is the one Claude Code says really answered: each reply carries it (a subagent on another model does not change it), and each turn's footer shows it ("Opus 5.5 · 4.2s · …"). When it is not the session's model (a start that came back on another one, or Claude Code switching by itself, as it does without a word when a model's usage limit is reached), the chat says so once per change: "Claude Code switched to <model>: this session's model is <choice>. Claude Code gave no reason (a usage limit of <choice> is the usual one: /usage)"; Tern then asks Claude Code once per start to use the session's model again and says "Asked Claude Code to use <choice> again: it confirmed" (or "Claude Code did not take <choice>: it applies from the next start").

- (0.17.0) **Update Claude** next to the model chip: shown only when the Claude Code of the session's machine is behind its latest release (tooltip "Claude Code <now> → <latest>"). It runs `claude update` in a terminal on that machine; when it is installed, sessions that still run the older one show **Restart Claude** (same conversation; after the turn, if one is going on). An install that cannot update itself (Homebrew, a Linux package) opens Settings → Claude, which says the command it needs. Tern never updates Claude Code by itself. Nothing is shown without network, or for a machine with a Tern older than 0.17.0.
- (0.17.0) What Tern passes to Claude Code, and what that overrides: `--permission-mode` (always; from the order above, so `defaultMode` of a project does not count), `--model` and `--effort` only when chosen in the session or in Settings (else Claude Code's settings decide), `--prompt-suggestions` when Settings → Claude has them on, `--chrome` when on, `--add-dir` for folders added in the session, `--resume` / `--fork-session` for the conversation, `--mcp-config` for Tern's tools (added to yours), `--settings` with one deny rule for Tern's own engine folder (added to yours). The rest is how the two programs talk. Hooks, MCP servers, CLAUDE.md, allow and deny rules load as in the terminal.

## Permission cards

- "Claude wants to use <Tool>" (amber while pending) with a preview (the command, path, URL, or the new file's content). Buttons: "Allow"; "Allow for this session" (only when Claude Code proposes rules; Tern passes those rules back as proposed); "Deny" (Claude is told "The user denied this action in Tern."). Afterwards "Allowed" / "Allowed for the rest of this session" / "Denied". A card left unanswered becomes Denied when the turn ends.
- Tern's tools that only look (tern_help, tern_view, tern_open, tern_tasks, tern_terminal, tern_action, the database reads, Docker reads, web tools) never ask. tern_run, tern_files, db_execute, docker_exec and docker_action ask, unless the mode allows them.
- Tern answers some cards itself: a db_execute on a connection whose changes are set to Auto, or docker_exec / docker_action when Docker changes are allowed without asking, are allowed by Tern with the quiet line "Allowed without asking: this connection is set to Auto for changes". A change on staging or prod still waits for the user's Commit in Tern (see topics databases, docker).
- macOS notifications when Tern is not the front window: "Claude needs your answer" (a question / a plan to approve / permission for <Tool>), "Claude finished", "Claude hit an error".

## Questions and plans

- Question card (AskUserQuestion): numbered options with descriptions, a free field "Type something else…", tabs when there are several questions plus "Review"; "← Back", "Next →" / "Skip for now →", "Send answer(s)", "Copy". Keys: ↑↓, Space, Enter, ←→, 1–9. A single single-choice question answers on click.
- Plan card (ExitPlanMode): "Claude's plan" as Markdown. "Approve · auto-edit" (the session switches to Auto-edit), "Approve · ask each time" (switches to Ask every time), "Keep planning…" ("What should change?" → "Send feedback"). A plain rejection sends "Keep planning."; an unanswered plan counts as rejected at the end of the turn.

## Conversation view

- Your messages: right-aligned bubbles, text shown literally, images as thumbnails, whole and in their own shape (at most 180 × 240, also a very tall or wide one; a click opens it large, with zoom); "Rewind" and "Edit" show under a message when you tap it or point at it.
- Claude's replies: selectable Markdown with tables and code ("Copy" on code blocks). File paths become links (`src/a.rs:12`, `~/notes.md`, a path with spaces in `code`, `[text](docs/a.md)`): see "Links and paths" below. Web links open in the browser or in Tern (Settings → General "Open links in"). (0.18.1) A picture in a reply (a file, one from the web, one written into the reply) is shown up to a largest height; a click opens it whole (a file in its tab). Pictures are read when they come near view and let go again after, so a long chat with many screenshots stays light. Closed ```mermaid, ```svg and ```html blocks render as pictures ("Open larger", "Copy", "Code"/"Hide code"). (0.11.4) Mermaid diagrams are drawn by Tern itself (Mermaid 12 syntax: flowchart, sequence, class, state, ER, Gantt, pie, mindmap and the others), without a web view; a diagram with a mistake shows what is wrong.
- Thinking: "Thinking…" live (Settings → Claude "Show thinking live"), then "Thought for 4.2s", click to expand.
- Tool cards: status (spinner, ✓, ✗, ■ stopped), name and summary (a file link for Read/Write/Edit, the description or command for Bash, the pattern, URL or query, "N items" for TodoWrite, "Database · query: …", "Docker · logs of X", "Web · screenshot", "server · tool" for other MCP tools), timer, chevron. Collapsed: a one-line −/+ diff with "+N lines −N lines", "Read N lines", or the first result lines. Expanded: "$ command" or the input, the diff (removed lines, then added), the result (4,000 characters shown). "Preview" on finished file tools for html, svg, images and Markdown. "Background" on a running Bash (same as ⌃B).
- "⇱", ⌃O or `/expand` opens every card and thought. `/focus` hides tool calls, thinking and checkpoints ("Focus: only answers").
- Turn footer: duration, cost, tokens in/out/thinking/cached, "Copy", "Retry", "Fork".
- Checkpoint row after a turn that changed files (git repositories only): "Checkpoint · N files changed" (click: Review of this turn), "Restore" (files back to before the turn; files created since are removed, git-ignored files never touched), then "Undo restore". Snapshots are hidden git commits; the index, HEAD and branches are not touched.
- Activity line while working: the running tool, "Thinking…", "Compacting the conversation…", "Retrying" (overloaded, rate limited, server error, connection problem, attempt X of Y), "⏸ Waiting for your answer above", then elapsed time and estimated tokens.
- Notices: "Interrupted", "Conversation compacted (was 369k tokens)", "Denied: <tool>", "Opened pull request #N: URL".
- Scrolling: follows new output; "↓" jumps to the latest; ↑/↓ at the top right jump between your own messages. Settings → General "Copy on select".

### Links and paths (0.18.0)

One rule wherever a path is clicked (the chat, a terminal, a file, a Markdown preview), looked up on the project's own machine:
- `/…` and `~/…` are exactly that file (`~` is that machine's home), also outside the project. `:12`, `:12:5` and `#L12` go to the line.
- A short path is looked for from the session's own folder first (a session in its own worktree opens its own copy), then the project's folder, then the session's extra folders (/add-dir). In a file or preview the file's own folder comes first; in a terminal, the folder its shell is in.
- Not there: the project (in a worktree session its own copy first) is searched for a file whose path ends that way (a repository inside the project). One opens; several are listed to pick from; none says "<path> was not found".
- The pointer over a link shows its full path. A file outside the project opens in a normal tab and is not added to the tree. A folder of the project is selected in the tree; one outside offers "Open Terminal Here" and "Reveal in Finder".
- (0.18.2) A click on a link opens it also when the hand moves a little (up to 4 px); dragging further selects the text. The window does not wait for the browser to start; when a link cannot be opened, Tern says so.
- Right-click (or hold) a link: a web link has "Open in Tern", "Open in Browser", "Copy Link"; a file "Open File", "Open with Default App", "Copy Path" (an HTML file also "Open in Tern" / "Open in Browser").
- A localhost link in a project on another machine is that machine's: it always opens in Tern.
- Another machine with Tern before 0.18.0 opens the exact path only (no search, no list).

## Find in chat

⌘F in a chat pane or the search icon: "Search the whole conversation (thoughts, tool calls, results)…". Matches are highlighted and every card opens while searching; "3 of 12" or "No results", starting at the latest match; Enter next, ⇧Enter previous; "Only matches" hides the other messages; × or Escape closes.

## Todo lists, background tasks, sub-agents

- Todo panel above the box when Claude uses TodoWrite: "done/total · <current step>", ✓ done (struck through), › in progress, ○ pending; collapsible.
- Background task chips (shells and watchers Claude Code runs in the background): click opens "Background task": what it is (its description, "Shell command" / "Agent" and "running for 2 min", 0.9.4), live output and "Stop". A command that prints only when it ends shows "Running. Nothing printed yet: some commands print only when they finish." Background work keeps running after the turn; its end is reported in the chat and Claude may continue by itself.
- Sub-agents: an "Agent" card per sub-agent (description, type, tokens, tool count, time, the last 3 steps while running, "Open ↗"). The agent strip above the box shows running and recently finished agents ("Show/Hide N finished agent(s)"). The sub-agent view ("← Main") shows "Task given to this agent", every step, and "Final result handed back". When idle with agents still running: "N agent(s) still working in the background". `/agents` lists this session's agents and the available types; `/list-agents` the agents Claude Code reports.

## One engine

- (0.15.0) Every session runs one engine, here and on any machine: `claude -p` with stream-json, with CLAUDE_CODE_ARTIFACT=1 so Claude Code's own Artifact tools load. Live mode and model switches, Tern's tools, prompt suggestions, `--chrome`.
- The CLI engine (the interactive `claude` behind the chat), its "Stream" / "CLI" chip, its screen ("Answer in CLI", `/terminal`, `/cli`), Settings → Claude "Engine", "Live streaming" and "Keep Claude warm", and "Continue in a terminal" are gone. Tern builds nothing in their place: whoever wants Claude Code's own CLI opens a terminal tab and runs `claude` (`claude --resume` lists this project's conversations, Tern's included). A session that ran the CLI engine in an older Tern opens on the one engine, its conversation kept.
- A command only the interactive CLI has (kind "cli" in the topic "commands": `/design`, `/import`, `/heapdump`, `/reload-skills`, `/extra-usage`…) is not in the / menu; typed anyway, the chat answers in one line: "Run `claude` in a terminal for this one."

## Artifacts

Claude Code's own Artifact tools (the claude-artifacts server: publish pages and documents to claude.ai) are available in every session through CLAUDE_CODE_ARTIFACT=1, an undocumented switch Tern checks after each Claude Code update (`check-claude-cli`). Tern shows their calls as ordinary tool cards ("claude-artifacts · …"); links in replies open in the browser. Tern has no artifact viewer of its own.

## Usage, context and cost

- Context ring (green, amber over 60%, red over 85%) → "Context" screen (`/context`): tokens by category (Stream) or cache/input/answer tokens plus "Full breakdown (the CLI's /context)" (CLI). "Use /compact to summarize, or start a new session when this fills up."
- "NN%" (5-hour plan usage) → "Usage" (`/usage`): "Plan", "5-hour window", "Weekly window", "Weekly · Opus", "Weekly · Sonnet" with reset times ("resets in 3h 12m"; a window not started yet shows no reset), this session's cost, usage credits, "What is using your limits", "Usage credits…".
  - (0.14.2) Signed in with a token from `claude setup-token` (Settings → Claude): Claude Code's usage request has no plan limits for a token; they come with each of Claude's answers, and /usage shows those (Plan "Subscription (token)", the 5-hour and weekly windows with their resets), as Claude Code's own /usage does. Before Claude's first answer on that account: "Plan limits show after Claude's first answer." With an API key: "API key: no plan limits, billed per use." and the session's cost. The limits are kept per account: a project on another account shows its own (also the "NN%" chip). Before 0.14.2 /usage showed nothing with a token.
- Session cost → "Cost" (`/cost`): session cost, turns, input, output, thinking, cache read/write.

## Folder trust and Claude Code health

- Untrusted folder: "Claude Code doesn't trust this folder yet" / "So this project's own allow rules, plugins and hooks are off. Trust it only if it is your code or your team's." → "Trust this folder" (Claude restarts with the project's settings) or "Not now".
- Health card above the box (checked at start, when Tern comes to the front, and after a failed start): "Claude Code isn't installed" → "Install Claude Code"; "Claude Code {version} is too old for Tern" (needs 2.1.0 or newer) → "Update Claude Code"; "Sign in to Claude Code" → "Sign in" (opens the browser). Each runs in Tern's terminal, then Tern checks by itself ("Waiting for it to finish in the terminal below…", "Claude Code is ready"). Also "Check again", "Instructions", "Not now" (not offered when Claude Code is missing). Only a missing Claude Code blocks sending ("Install Claude Code first: see the card above the message box"); Tern screens and actions still work. An API key, Bedrock, Vertex or Foundry setup counts as signed in.
- (0.9.9) The Claude panel's header shows the **account chip**: the Claude account this project's sessions use ("This device's sign-in", "Work (API key)", "Personal (token: no claude.ai connectors)", for a project on another machine what that machine says it uses: "Token B · on Mac2", "Mac2's own sign-in", "… (this project)", or "set by the project (…)"); a tap opens the project's "Claude account…".
- (0.9.10) `/usage` and `/status` start with "Account: …" (whose account they are about). (0.10.0) Project Settings shows them as rows: Runs on, Account, Network, Databases.
- `/doctor` ("Health check") checks the tools Tern needs on the project's machine (Claude Code, git, ssh, Docker: the same list as Settings → Tools, with "Settings → Tools installs it" for a missing one; 0.9.8), sign-in, settings files, MCP servers and memory. `/login` / `/logout` ("Account") signs in or out and restarts Claude; its "Sign in" runs `claude auth login` in Tern's terminal (as the health card does), then "Refresh" shows the new state. Tern finds Claude Code where it was installed (~/.local/bin, Homebrew, npm, nvm) even when the shell's own PATH lacks it, on a Mac and on a Linux server.

## Chrome, remote control, side questions

- `/chrome` ("Claude in Chrome"): "Use Claude in Chrome" starts sessions with `--chrome` (needs the Claude in Chrome extension). It is one setting for all sessions, but only the current session restarts; others pick it up when they restart. Stream engine only (the CLI engine opens the CLI's own `/chrome`).
- `/remote-control` (`/rc`): lets the Claude app on a phone or the web continue this session; "Turn on for this session" / "Turn off". Its on/off state is not remembered by Tern.
- `/btw` (`/side`, "Side question"): ask about the conversation without adding to it or interrupting Claude.

There is no sound for a finished turn; that is a macOS notification when Tern is in the background. When Claude opens a pull or merge request, the chat shows "Claude opened pull request #7" with its link. (0.11.0: Tern's git sounds were removed.)

## Remote projects

For a project on another Mac, Claude runs on that Mac (its `claude`, Stream engine), in that folder, and keeps running when this Mac disconnects; reconnecting fetches what was missed. History, rewind, checkpoints, `!` commands, the @ file list (ranked there: only the top rows come) and the project's / commands come from that Mac (the / commands load a moment later). Database and Docker tools are served by the Tern installed there, with the connections kept there. Tern's window tools (tern_view, tern_open…) still answer from this Mac's window, with that Mac's paths. Worktree sessions are not available. See topic "remote". (0.11.0) On a Tern Server shared by a team, another person's session is watched: its message box is one line, "<person>'s session", with Fork and Ask to join; your own session's menu has "Let others type" (topic server, "People and the team").

## Tern's tools for Claude

Every session, on either engine and in remote projects, gets Tern's tool server (tools named mcp__tern-db__…). The topic "tools" is the generated list with which ones ask first. In short:
- Tern window: tern_help (this manual), tern_view (what the user has open), tern_open (open a file at a line, or a view), tern_action (run a Tern command by id), tern_files (move, rename, trash files the way the tree does, undoable) — topic "files".
- Run and terminals: tern_tasks, tern_run, tern_terminal — topics "run", "terminal".
- Databases: db_connections, db_schema, db_query, db_explain, db_show, db_execute — topic "databases".
- Docker: docker_places, docker_containers, docker_logs, docker_inspect, docker_exec, docker_action — topic "docker".
- Web panel: web_pages, web_open, web_read, web_console, web_screenshot, web_reload — topic "web".

## / commands: how Tern shows them

The topic "commands" is generated from the app and lists every command. Each is shown one of four ways:
- Tern's own screen (an overlay in the pane, × closes): `/usage`, `/context`, `/cost`, `/status`, `/mcp` (servers with "Reconnect", "Disable"/"Enable"), `/agents`, `/skills`, `/plugins`, `/memory` (open CLAUDE.md of the project or all projects), `/config` (`/settings`, "Claude settings": Claude Code's settings files with scope tabs, "Options" and "Raw JSON"; in a project on another machine these, `/permissions`, `/hooks` and `/memory` are that machine's files, where Claude runs: "Reading it from the other machine…" for a moment, then the form), `/permissions` (always allow / always ask / never allow rules), `/hooks`, `/doctor`, `/login`, `/output-style` ("Output style": "How Claude writes its answers. Applies when the session next starts…"; a new session or ↻ restart picks it up), `/theme` (Tern's appearance), `/add-dir`, `/rewind`, `/btw`, `/changes`, `/ultrareview` (starts only on its button: it can bill), `/remote-control`, `/chrome`, `/fast`, `/advisor`, `/autocompact`, `/skill-doctor`, `/goal`, `/insights`, `/recap`, `/help`, `/ide`. If a screen's data cannot be fetched: "Try again" or "Use Claude Code's own /<name>" (opens it in a terminal tab).
- A Tern action: `/resume`, `/clear`, `/new`, `/compact`, `/model`, `/effort`, `/rename`, `/color`, `/copy` (conversation as Markdown), `/export` (saves `claude-<title>.md` in the folder and opens it), `/diff` (Review), `/expand`, `/focus`, `/vim`, `/restart`, `/reload-plugins`, `/bug`.
- Claude does it (sent as a message: a skill or prompt Claude works on): for example `/init`, `/code-review`, `/security-review`, `/simplify`, `/loop`, `/schedule`, `/run`, `/verify`, `/debug`, `/update-config`.
- Only in Claude Code's interactive CLI (not in the / menu; typed, the chat answers "Run `claude` in a terminal for this one."): `/design`, `/import`, `/heapdump`, `/reload-skills`, `/extra-usage`.
Before the first message, lists that come from Claude Code say "Send a message first. Claude Code reports these when the session starts."

- (0.10.0) The account chip names the signed-in account ("you@co.com (max)") once Tern has read it from Claude Code (`claude auth status`), instead of only "This device's sign-in".
