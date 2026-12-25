# Tern at a glance

Tern is a macOS IDE built around Claude Code: one window holds the user's projects (folders on this Mac or on another Mac), a file tree, a code editor, terminals, a Review view of changed files, Databases, Docker and a Web panel, and the Claude panel where Claude Code sessions run. This topic explains what is where in the window, how projects work, which views exist, and which Tern tools Claude has. Other topics go deeper: files, editor, search, run, terminal, git, claude, databases, docker, web, remote, settings, app, and the generated topics shortcuts, commands and tools (read them with tern_help).

## Claude's Tern tools (how Claude acts in the window)

Every Claude session Tern starts has Tern's tools (named `mcp__tern-db__…`). The Tern ones:

- `tern_help`: this manual. No arguments: the topic index. `{"topic": "files"}`: one topic. `{"search": "words"}`: every section (a heading and its text) that contains all the words, across all topics. Use it before answering any question about Tern; never guess labels or shortcuts. The topic "shortcuts" lists the user's current keys (with their own changes), "commands" the `/` commands, "tools" every tool with whether it asks first.
- `tern_view`: what the user has open right now: Tern version, project name and folder (and whether it is on another Mac), the center view (editor, review, databases, docker, web panel), whether the Claude panel and terminal are shown, the theme, the file in the editor with cursor line and column and "not saved yet" if it has unsaved edits, the selected text (up to 4000 characters), open tabs, files selected in the tree, terminal tabs (id, state, a dev-server address), web pages, git branch and number of changed files. If the user is looking at another project than the session's, it says so. Use it when the user says "this", "here", "the selected…", "what I'm looking at".
- `tern_open`: show the user something. `{"path": "src/app.ts", "line": 42}` opens a file (relative to the project or absolute) at a 1-based line; refused when the user is looking at another project ("they can switch with ⌥⌘P"). `{"view": …}` with: `editor`, `review`, `database`, `docker`, `web`, `terminal`, `claude`, `remote` (the Connect to a Mac dialog), `run` (the Run tasks list), `search` (Search Everywhere), `settings`, `settings:<section>` (sections `general`, `tools`, `editor`, `claude`, `remote`, `lsp`, `keymap`, `updates`), `switcher` (Switch Project), `commit` (the commit dialog).
- `tern_action`: run one of Tern's own commands by its action id, as its shortcut would. Allowed ids only: SearchEverywhere, GotoFile, GotoClass, GotoSymbol, RecentFiles, GotoAction, FindInPath, ReplaceInPath, Find, GotoLine, CollapseRegion, ExpandRegion, SaveAll, PreviousTab, NextTab, Back, Forward, GotoDeclaration, GotoSuperMethod, FindUsages, ShowUsages, MethodUp, MethodDown, CopyReference, GotoNextError, GotoPreviousError, ActivateProjectToolWindow, ActivateStructureToolWindow, ActivateTerminalToolWindow, Tern.AgentMode, Tern.Run, Tern.ToggleClaude, Tern.SwitchProject, Tern.ReviewChanges, ShowSettings, Tern.ToggleTheme, VcsShowNextChangeMarker, VcsShowPrevChangeMarker, Annotate, LocalHistory.ShowHistory. Commands that change the open file's text (Comment Line, Duplicate Line, Rename, Reformat Code…) and Close Tab, new sessions, Send Selection to Claude and Open Folder… are not available; any other id returns the allowed list. Editor-only ids act on the file in the editor at its cursor.
- Others, explained in their topics: `tern_files` (move / rename / trash files, topic files), `tern_tasks` and `tern_run` (Run tasks and commands in terminal tabs, topics run and terminal), `tern_terminal` (read terminal tabs, topic terminal), database tools (topic databases), Docker tools (topic docker), web tools (topic web).
- tern_help, tern_view, tern_open, tern_tasks, tern_terminal and tern_action never ask the user; tern_run and tern_files show an Allow card first unless the user allowed them.
- In a remote project (folder on another Mac) the tools work the same; paths are that Mac's own paths.

## The window

- Top to bottom: title bar, a remote banner (only for a project on another Mac that is not connected or runs an older Tern), the body, the status bar.
- Body, left to right: the rail (a column of buttons), the file tree (when shown and the center is the Editor) or the side panel of Agents / Databases / Docker / Web, the middle column, and the Claude panel when it is docked at the side (the default).
- Middle column: the center view (Editor, Review, Agents, Databases, Docker or Web), then Claude when docked at the bottom, then the terminal panel at the bottom.
- The Claude panel's header has a button that moves it between the side and the bottom (details: topic claude).
- Claude takes the whole middle when docked at the side and no file tabs are open, or Agent Mode / the Files rail button hid the files, or the Database / Web view has nothing open.
- The terminal fills the middle when maximized ("Fill the window") or when nothing else would be there; its "Back to the bottom" button is then hidden if it fills the middle by itself.
- Resizing: drag the edges between parts. Limits: tree 160–520 px (default 264), Databases/Docker/Web side panel 200–640 (280), Claude at the side 300–720 (392), Claude at the bottom 160–700 (320), terminal 100–600 (240). Sizes are saved.
- With no project open, the welcome screen shows "Tern", "A light IDE built around Claude Code: you and your agents, in one place.", an "Open a folder" button, and (0.13.0) "RECENT": the last 5 recent projects (name and where; a tap opens; ✕ removes; dimmed "offline" / "not found"), "Clear", and "More…" (Switch Project with all of them; "Switch Project…" when there are 5 or fewer). A machine's Docker or Terminal chosen in the globe's menu shows here too ("← Welcome" goes back; the terminal sits below).

## Title bar

- "Window N" chip in a second or later Tern instance (see topic app, A second Tern). A project can also have a whole window of its own in the same Tern (topic app, Project windows).
- Project tabs: color dot, a globe for projects on another Mac (colored by connection state), name. Click switches project (reloads tree and git). The active tab has an × that closes the project. Drag a project tab onto another to reorder. Right-click a project tab → Rename… to rename it (0.9.3: double-click no longer renames; it only switches, like a click): only the label changes (Enter keeps it, Escape cancels, an empty name gives back the folder's name); databases, web pages, sessions, runtimes and settings stay with the project's folder. A renamed tab shows its folder on hover; right-click → "Use the folder's name" undoes it. Right-click → Close project closes it.
- "+": folder picker; adds the folder as a project (or switches to it if open).
- Globe ("Connect to a machine…"): opens the Connect dialog if no Macs are saved, else a menu of known Macs (topic remote).
- Green ▶ (Run): opens the Run tasks list (topic run).
- Search pill "Search everywhere ⌘⇧⇧": opens Search Everywhere (topic search). (0.10.2: the pill shows the shortcut as set.)

## The rail (left column of buttons)

Top to bottom:
- (0.17.1) Folder, Review, Agents, Docker, Web and Databases are one group: at most one is on (blue). Another one takes its place; a second click hides it, and nothing earlier comes back. The Claude, Debug and Terminal buttons are separate: each shows / hides its own panel.
- Folder: shows / hides the file tree (in place of the view that is on). It comes back only when asked for: this button, ⌘1, Select Opened File, New File.
- Files (only when Claude is docked at the side and the project has open file tabs): hides all open files so Claude gets the middle, and brings them back. Opening any file also brings them back.
- Review (diff icon): toggles the Review view. A badge shows the number of changed files ("99+" above 99); tooltip "Review · N changed files".
- In the Databases view with tabs open: "Hide the database tabs" / "Show the database tabs".
- Agents (spark): what happens now in every project (needs you, running, completed), and automations (topic agents). A badge: how many things need the user (a question, failed work, an automation asking), nothing else.
- Docker (box): toggles the Docker view (topic docker).
- Web: toggles the Web panel; with pages open, a "Hide the pages" / "Show the pages" button (topic web).
- Databases: toggles the Database view (topic databases).
- Claude mark: shows / hides the Claude panel.
- Debug (bug): shows / hides the Debug panel at the bottom; a dot while a debug session runs (green) or is paused (amber) (topic debug).
- Terminal: shows / hides the terminal panel; if the project has no terminal, opens one.
- Gear (bottom): Settings.

## Status bar

Left to right: a chip with Macs connected to this one (remote access); ☕ keep-awake ("Awake", or "Awake · connected"; click toggles, topic app); branch icon and branch name; "clean" or "N changed"; pulsing "N Claude working" for the active project; "RAM N%" while local Run tasks run or wait (amber above 80 %, red above 92 %); a spinner "N running · M queued" (click shows the terminal); the language helper of the open file (green dot running, amber "· starting", red "· error", grey "· off"; 0.18.2: "PHP: not installed" with "Install" beside it; a click opens the helpers' menu, topic editor; while it is set up its step with "Cancel", which stops the set-up); the update chip (topic app); then on the right "Ln X, Col Y", "UTF-8" and the language name (PHP, Blade, TypeScript, JavaScript, Python, Rust, JSON, Markdown, YAML, SQL, CSS, HTML, TOML, Shell, Env, XML, Vue, Lock; Java, Kotlin, Properties; everything else shows "Text"). Short messages ("toasts") appear in green at the right for about 2.4 seconds.

## Projects

- A project is a folder. Open one with the title-bar "+", the welcome screen's "Open a folder" or its recent projects, the last row "Open Folder…" of Switch Project or its Recent rows, File → Open Folder… and File → Open Recent, the globe's menu (a machine's Open Folder… and recent projects), the `tern` command in a shell, Finder's Open With, dropping on the Dock icon, or a command-line argument. Each gets a name (the folder name) and a color. (0.13.0) All of them open the project the same way; a project already open is switched to.
- Opening a file instead of a folder: it opens in the open project whose folder contains it (the deepest one); otherwise its parent folder becomes a new project.
- Each project keeps its open tabs, active file, expanded folders, Claude sessions, panes, terminals, its own JDK / Android SDK paths and its web build script.
- Closing a project (× on its tab, its menu's "Close project"): its files are saved, in every group of a split editor, and what it started ends with it: its terminals and what runs in them, the Claudes of this window, its debug session, web pages, language servers and database tabs (consoles leave the database; connections are kept). Sessions of the background engine (automations, workers, reviewers) go on and are not asked about. It becomes the first recent project.
- (0.18.1) When something in it still runs, it is asked once, with all of it named: "Close “shop”?", "Still running, stops if you close:" and a line for each: a task or a program in a terminal, "Waiting its turn" (a queued task), "Claude is working", "Claude works in the background", "Changes not committed" (a database console, or a table on a connection no other open project has), "Debugging". "Close Project" stops them, "Cancel" (or Esc) keeps the project open as it was. Something that began while the question stood is asked about too, before anything stops. Idle shells are closed without a question. A file that cannot be saved keeps its project open, with all its tabs (topic editor, Saving). Several projects closed at once (a project window's red button) are one question too: "Close 2 projects?".
- A project on another machine: closing it here ends nothing there and asks about nothing that goes on there (topic remote, Closing a project). (0.13.0) Its machine stays connected.
- "Switch Project" (default ⌘⌥P): a box "Type to filter open and recent projects", then the open projects with color, name, folder, state ("Claude working", "Active", "Sleeping") and a number 1–9 (pressed while the box is empty), then (0.13.0) "RECENT" with "Clear Recent" and the recent projects not open (name, where, "offline" / "not found" / "connecting…" or why it could not open; ✕ "Remove from Recent"; right-click: Open, Remove from Recent, Clear Recent), and the last row "Open Folder…". Typing filters every row (name, folder, machine); ↑↓ and Enter, or a tap. "Next Project" / "Previous Project" (⌃⌘→ / ⌃⌘←; VS Code preset ⌃⌘] / ⌃⌘[) step through the project tabs. Search topic has more.
- (0.13.0) Recent projects: the projects opened or closed last, here and on machines, newest first, at most 50, kept in state.json (`recentProjects`, survives a restart); a project of another machine is kept with that machine's name. File → Open Recent shows the last 10 by name ("shop", "api — Office server"; the folder above when two have the same name), then "Clear Menu". A recent project of a machine that is not connected is dimmed "offline": a tap connects the machine and opens it when it is in ("Connecting to <name>…"; "<name> did not answer: not opened" after 30 s, or the machine's reason, on its row and in the status bar). A folder of this device that is gone is dimmed "not found" (looked for in the background when a list opens) and does not open ("Not found: <folder>").
- "Open Folder…" (an action with no default key in Tern classic, ⌘O in the VS Code, Sublime Text and Zed presets; Find Action runs it, or the user gives it a key in Settings → Shortcuts): the macOS folder picker, like the title-bar "+"; (0.13.0) with a machine connected, the dialog with "Where" (topic remote).
- Projects on another Mac: topic remote.

## Views (the center)

- Editor: file tabs and the code editor (topic editor).
- Review: changed files as diffs, revert, stage, commit (topic git). "Review Changes" (default ⌘⌥D) toggles it.
- Databases, Docker, Web: their own topics (databases, docker, web).
- The terminal panel and the Claude panel sit beside or below whichever view is shown.

## Panels and modes (shortcuts)

Default keys of Tern classic; the VS Code, JetBrains, Sublime Text and Zed presets differ (VS Code: ⌘B tree, ⌃` terminal, ⌘Esc or ⌘2 Claude), the user can change them in Settings → Shortcuts, and tern_help topic "shortcuts" lists the current ones. A new install first asks "Where do you come from?" to pick the preset (topic settings).
- "Toggle Project Panel" (⌘1): shows / hides the file tree; from Review, Agents, Databases, Docker or Web it shows the tree in their place.
- "Toggle Terminal" (⌥F12): shows / hides the terminal panel; with no terminal in the project it opens one.
- "Toggle Claude Panel" (⌘` and ⌘2): closed → opens Claude and puts the cursor in the message box; open but not focused → focuses the box; focused → hides Claude and returns to the editor.
- "Agent Mode: hide the file tree, give Claude the room" (⌘⌥A): hides the tree and shows Claude maximized (taking the middle when docked at the side); pressing it again restores the files, and the tree if it was shown before.
- "New Claude Session" (⌘⌥N): a new Claude session tab in this project.
- "New Claude Session in a Git Worktree" (⌘⌥W): a session working in its own git worktree and branch, so its changes stay apart until merged (Review shows Discard / Merge for it; topic claude).
- "Send Selection to Claude" (⌘⌥K): puts `@file#Lx-y` and the selected code (if under 60 lines) into the Claude message box; with no selection just `@file `.
- "Settings" (⌘,): opens Settings (topic settings).
- "Toggle Light/Dark Theme" (no default key): switches between the dark and light theme (same as Settings → General → Theme).
- "Find Action" (⌘⇧A) runs any of these by name.

## Ask Claude from anywhere

- Select text in the editor (mouse) or drag-select in a terminal: a small "Ask Claude" button appears near the mouse once per selection. Clicking puts the text into the active session's message box (editor: `@relpath#Lx-y` plus the code if under 60 lines; terminal: "Regarding this terminal output:" plus the text) and opens the Claude panel. Clicking elsewhere or scrolling dismisses it. It never appears in the chat itself.
- Dropping files from Finder onto the window (outside the file tree) adds them as `@path` references to the message box. Dropping on the file tree copies them into the project instead (topic files).
- The file tree's right-click menu has "Ask Claude about this", "New file with Claude…" and more (topic files).

## The menu bar

Besides the Tern menu (About, updates, Settings…, Keep Awake, Quit; topic app) the menu bar has File ("New Tab" ⌘T, "Open Location…" ⌘L, "Close Tab" ⌘W), Edit ("Undo", "Redo", "Cut", "Copy", "Paste", "Select All", "Find…" ⌘F), View (0.9.1: "Split Right", "Split Down", "Move Tab to Other Group", "Close Group", "Hide All Panels (zen)", "Toggle Project Panel"; "Reload Page" ⌘R), History ("Back" ⌘[, "Forward" ⌘]) and Bookmarks ("Add Bookmark…" ⌘D). New Tab, Open Location, Reload Page, Back, Forward and Add Bookmark are for the Web panel (topic web); Close Tab closes the file tab, or the page tab in the Web panel; Find… finds in the file, the web page or the Claude conversation. A Project menu (0.8.5) has "Run Tasks…", "Install Dependencies", "Add Package…", "Remove Package…", "Check for Outdated Packages" and "Runtimes…" (topic run).

## Escape and popups

Esc closes, in order: the session tab menu, a terminal or session rename (cancelled), the image popup, the open overlay (search, settings, run…), the Ask Claude button / parameter info. Images and diagrams open in a popup (86 % of the window) with − / zoom % / + (25 % steps) / Fit / ×.

## Quitting

- The red close button asks "Quit Tern?": "Claude is working in N session(s): it stops, and you can continue later." and/or "N database change(s) are not committed: rolled back.", else "Your sessions, files and layout are kept for next time." Buttons Cancel / Quit.
- ⌘Q (Tern → Quit Tern) asks the same "Quit Tern?" question while Claude is working; otherwise it quits at once, except that uncommitted database changes ask first ("Quit and roll back").
- (0.18.1) Files that could not be saved, or were not (auto-save off), are asked about too: "<file> is not saved: <why>: its changes are lost if you quit now."
- On quit unsaved files are saved if auto-save is on, and everything (projects, sessions, layout) is kept for next time.
