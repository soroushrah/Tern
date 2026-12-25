# Settings

Settings is a popup with its sections on the left, in groups (0.10.0): General, Claude, Editor, Snippets, Shortcuts, Languages & Tools, Files (0.11.0: Sounds removed); MACHINES: My machines, Network, Sharing; TOOLS: Installed tools, Runtimes; then Updates. A project's own choices (where it runs, its Claude account, network, databases) are in its Project Settings (right-click its tab → Project Settings…, the account chip, Project → Project Settings…, ⌘;); Settings holds the defaults. Every option applies at once (text fields save on Enter or when leaving the field) and is kept in Tern's state file. This topic lists every option with its exact label, choices, default and effect.

## Opening Settings

- (0.11.1) A **Search** box at the top of the sections (as macOS System Settings): typing lists every option whose name
  or description has the words ("N found", or "Nothing for \"…\""), each with its section; a tap opens that section
  and clears the search. Find Action lists the same options too, as "<option> (Settings)".

- The gear at the bottom of the rail, "Settings" (default ⌘,), Tern menu → "Settings…", clicking the status-bar language item (when its server is not missing), or Find Action.
- Claude opens it with tern_open `{"view": "settings"}` or a section directly: `settings:general`, `settings:editor`, `settings:files`, `settings:runtimes`, `settings:claude`, `settings:remote`, `settings:lsp`, `settings:keymap` (Shortcuts), `settings:updates`; or tern_action ShowSettings. Claude cannot change settings itself; it tells the user which option to change (or the user asks Claude to open the right section).
- Esc or a click outside closes it.

## General

- "Theme": System / Dark / Light (default Dark; 0.11.1: System follows the device's light or dark as it changes). Also the action "Toggle Light/Dark Theme" (no default key; Find Action or a key the user assigns) and tern_action Tern.ToggleTheme.
- "Auto-save": On / Off (default On). "Write changes to disk as you type, when switching away and before sending to Claude": saves within 0.9 s of an edit (a file over 5 MB: when you pause for 5 seconds), when Tern's window loses focus, before a message goes to Claude, and on quit. Off: only ⌘S (and closing a tab) saves.
- (0.12.0) "Drag tabs out to new windows": On / Off (default On). A tab dragged out of its tab bar becomes a window of its own (topic app: Tabs and panels in windows of their own). Off: it stays in its bar.
- (0.13.0, 0.14.2) "Open projects in": Ask / This tab / New tab (default Ask). Where a folder opens when the window in use already shows a project: asked (This Tab / New Tab, with "Remember my choice", which sets this), This tab: in place of the project the window shows (that project closes, its files saved), New tab: a project tab added to the same window (topic app: Project windows). A separate window: drag the project's tab out, or File → New Window. A choice remembered before 0.14.2 reads as it means now (0.14.1's "This window" → This tab, "New window" → New tab; 0.13's "This window" → New tab). Projects opened without asking (Claude, the `tern` command, a dropped folder) are always a new project tab.
- "Copy on select": On / Off (default On). "Claude chat & terminal, like the Claude Code CLI": selecting text with the mouse in the chat or a terminal copies it immediately.
- (0.18.0) "Open links in": Browser / Tern (default Browser). Where a web link of the chat, a file, a Markdown preview or a terminal opens; the link's right-click menu has the other one. A localhost link of a project on another machine always opens in Tern (saved as `openLinks`).
- "Editor font size": 12 / 13 / 14 / 15 / 16 / 18 (default 14). The code editor's font size.
- (0.11.1) "Terminal font size": 11 / 12 / 13 / 14 / 15 / 16 / 18 (default 13).
- (0.15.0) "Terminal scrollback": 1,000 / 5,000 / 10,000 / 50,000 lines ("lines kept, for new terminals"; default 1,000). Each kept line costs memory (about 40 bytes per column), so the default keeps a terminal near 6 MB.
- "Interface size": Small / Comfortable / Large / Extra large (default Comfortable). "scales the whole IDE" (all text and controls).
- "Chat text size": 13 / 14 / 15 / 16 / 18 (default 14). Text size in the Claude chat. (The chat's font family — sans, serif or mono — is chosen in the chat's own screen, not here.)
- "Keep awake" (0.10.1: was "Keep this Mac awake"): Off / On / "On, screen may sleep". "While Tern is open, so long Claude work and builds are not cut off by sleep (macOS caffeinate). Also ☕ in the status bar. While another Mac is connected to this one, it stays awake by itself." On keeps display and system awake; "On, screen may sleep" lets the display sleep. Topic app.
- "Run tasks in the background": On / Off (On by default; 0.8.0). "New task and automations of the projects on this device go through Tern's engine here, as on a server: planned, worked on in their own copy, checked and reviewed, and they go on when Tern is closed. Off: a task is a plain chat." (0.13.0) The automations of this device's projects run there only: Off pauses them, and New automation offers to turn it on. Topic agents (This Mac's engine).

## Editor

- (0.15.0) "Git status limit": 1,000 / 10,000 / 50,000 / 200,000 ("Changes listed; past it, folders"; default 10,000). The most changes Tern keeps from git's status; past it the tree says "N of M changes shown". Topic git.
- "Skip files listed in .gitignore" (0.9.1): On / Off (default Off). "Search Everywhere, Go to File, Find / Replace in Files and the chat's @ list leave them out (off: they find them, only build and cache folders are skipped)". Off finds component packages in the project that git ignores. Either way log files (`*.log`) and Laravel's storage/logs, storage/app, storage/framework, bootstrap/cache and public/storage are never searched, and Replace in Files leaves `.env` and other secret-looking files unticked until you tick them. Applied where the project is, also for a project on another machine. Topic search, "The index".
- "Always select opened file" (0.9.3): On / Off (default On). "the file tree follows the file you open or switch to: its folders open and it is scrolled into view (off: use Select Opened File in the tree's ⋯ menu or Find Action)".
- "Reformat on save": On / Off (default Off). "an explicit ⌘S reformats: Pint, Prettier, ruff/black, rustfmt when found in the project; other files (Go, C, Java, Kotlin…) by their language helper, indented as the file is (.editorconfig, else its lines)": an explicit ⌘S also runs Reformat Code (auto-save does not reformat). (0.9.1) A file Tern has no formatter of its own for (Go, C / C++, Java, Kotlin…) is now formatted by its language helper (gopls, clangd, jdtls, Kotlin LSP) and saved again; so if you had this On before 0.9.1, those files are now reformatted on ⌘S too. The helper is told the file's own indentation (tabs or spaces and their width: the project's `.editorconfig` `indent_style` / `indent_size`, else what the file's lines use, else 4 spaces). Typed in while the helper worked: the answer is not applied ("Not reformatted: the file changed while its language helper was working. Save again to reformat it").
- "Organize imports on save" (0.9.1): On / Off (default Off). "an explicit ⌘S first sorts and cleans the imports with the language helper (gopls, Ruff…), then reformats if Reformat on save is on" (saved as `organizeImportsOnSave`; topic editor).
- (Before 0.8.5 the build settings and JDK / Android SDK paths were here: they are in Runtimes now.)

## Snippets

Settings → Snippets (0.9.1): your own snippets, per language. A row of languages ("Every file", PHP, Blade, JavaScript, JavaScript React, TypeScript, TypeScript React, Python, Go, Rust, Java, Kotlin, HTML, CSS, SCSS, Markdown, Vue, Svelte, JSON, YAML, Shell, Ruby, C#, C++, C, Swift, SQL; the shown file's language first), then "Your snippets" with "Add snippet": a form with "Name", "Prefix (what you type)" (no spaces; several separated by commas), "Body" (several lines; `$1`, `${1:placeholder}`) and "Description", "Save" ("A snippet needs a name, a prefix and a body") and "Cancel". Each of yours has "Edit" and "Remove"; "None yet for this language." when there are none. Below, "Built-in and project snippets" lists Tern's own and the project's (`.tern/snippets`; read only here). Kept with the settings as `userSnippets`. Topic editor: Snippets, live templates and Surround With.

## Files

Downloads (0.9.1). They are about files of another machine (a remote project) brought to this Mac; the settings are this Mac's (the device's), the same in every project.
- "Downloads go to": the folder (shown as "Downloads" for the Mac's Downloads folder, "~/…" under the home folder) with "Change…" (the macOS folder picker) and, once changed, "Use Downloads" (back to ~/Downloads). Default: the Downloads folder. Hint: "Where Download Here puts files of another machine (a name taken there is never replaced: "name (2)"). Download to… always asks". A chosen folder that is gone (a disk unplugged) means the Downloads folder again until it is back. Database exports ("Export CSV to …", topic databases) use it too.
- "Ask where to save each download": On / Off (default Off). "On: Download Here asks for a name (one file) or a folder each time, as Download to… does".
- Claude opens it with tern_open `{"view": "settings:files"}`. Topic files, "Download Here and Download to…".

## Runtimes

The project's runtimes (0.8.5); also Project menu → "Runtimes…" or Find Action "Runtimes…", tern_open `{"view": "settings:runtimes"}`. Details: topic run, "Runtimes".
- First line: "This project: <name>. Each runtime is found on this Mac with its version; Auto uses the one found first. Terminals, Run tasks, package commands and language helpers of the project use the one chosen here." (a project on another machine: "(on another machine: found and run there)", "on that machine"), and "Look again" ("Looking…" while it reads). "Looking for runtimes…" until the list comes; "Could not read them: …" when the other machine cannot be reached.
- One row per runtime the project uses (first, "<name> · used by this project") or that is installed there: JDK, Node, PHP, Python, Go, Rust, Ruby, .NET, Android SDK, Xcode (Xcode only on a Mac). Its hint: the version, path and "Auto (<how it was found>)" or "chosen for this project", plus "the project asks for 21 (pom.xml)" when the project names a version. Not found: "Not found here" (amber when the project needs it). A chosen one that was removed: "The chosen <name> is not there any more: <path>".
- The choice: chips "Auto" and each one found (its version and where it comes from: "21.0.2 · SDKMAN", "20.11.0 · nvm", "3.11.7 · the project's .venv"; up to 8; the path in the tooltip), and a box "or a path" (Enter or leaving it saves; empty = Auto). Toast "<name> of this project: <path> — new terminals, Run tasks and package commands use it".
- "The project asks for X (file): Y is here" with "Use Y" when the one in use does not have the version the project asks for but another installed one does.
- Missing (the project needs it and none is found, or none has the version it asks for): "Runs in a terminal tab: <command>" and a button with the fix ("Install JDK 21", "Install Node 20", "Create a virtual environment (.venv)") that runs it in a terminal tab; with no install command there "<fix>: download it from <page>" and "Download <name>" opens the official page.
- (0.9.1) Under Python, in amber, why the project's own virtualenv is not its terminals' Python by itself: "The project's .venv cannot run: its Python is gone (it links to …, which is not there). Terminals and tasks do not use it; make it again (python3 -m venv --clear .venv, or uv venv)" (it is then not among the chips, and the fix button says "Make the virtual environment again"), "Terminals keep your own Python environment (CONDA_PREFIX is set where Tern started): choose the project's virtualenv here to use it" (also VIRTUAL_ENV), or "Terminals keep pyenv's Python (the project's .python-version): …".
- The last line lists the runtimes not used by the project and not found: "Not used by this project and not found here: Go, Ruby, .NET".

"ALL PROJECTS ON THIS MAC" (under the list):
- "Build memory": Auto / Low RAM / Fast. "Gradle and Xcode without the IDE. Auto = low-RAM on Macs under 12 GB (single-use JVM, capped heap, 2 workers)". Low RAM adds Gradle flags (no daemon, 2 workers, 1.5 GB heap), Maven `-Xmx1g` and xcodebuild `-jobs 2`; Fast adds none.
- "Parallel builds": Auto / On / Off. "Android and iOS together. Off: one at a time". (0.15.0) Auto and On run heavy builds side by side on any machine; only Off makes one wait for the other. Tern never makes a build wait because of the machine's size or load (the low-memory build flags only tune a build's heap).
- "JDK path" (placeholder "auto-detected"): "Projects on this Mac without a JDK of their own (above). Empty = auto-detect (JAVA_HOME, Homebrew, Android Studio's bundled JDK)". Detection also uses /usr/libexec/java_home and SDKMAN.
- "Android SDK path" (placeholder "auto-detected"): "Projects on this Mac without an Android SDK of their own (above). Empty = auto-detect (ANDROID_HOME, android/local.properties, ~/Library/Android/sdk)".
- Before 0.8.5 a project could have its own "JDK path · <project>" and "Android SDK path · <project>" in Settings → Editor: those paths moved into the project's runtimes by themselves (a project on another machine the first time its Runtimes are read there); nothing is lost.

## Claude

Defaults for Claude sessions (topic claude has the details):
- "Default permission mode for new sessions": a list: Default / Ask / Auto-edit / Auto / Plan. (0.17.0) Default (what a new Tern has; before, Auto-edit, which became Default with this version) = the mode last picked in a chat, else the machine's Claude Code settings (`permissions.defaultMode`), else Ask; topic chat, "Permission modes". Ask = Claude asks before every edit or command; Auto-edit = file edits go through, commands ask; Auto = Claude Code decides what is safe; Plan = Claude plans first and asks before changing anything. Each session can switch its mode in the chat.
- (0.17.0) "Claude Code" (first in the section): one row per machine (this device and each connected one): its version and "Latest", or "<now> → <latest>" with **Update** (runs `claude update` in a terminal on that machine; then the chat offers Restart Claude), or the command its install needs with "Copy command" (Homebrew). "Not known": no Claude Code there, or an older Tern.
- "Model": Default / Opus / Sonnet / Haiku ("for new sessions"). Default = what Claude Code recommends for the user's plan. `/model` in a session picks any model for that session.
- "Effort": Default / Low / Medium / High / Max ("how hard Claude thinks"). `/effort` changes it per session.
- (0.15.0) There is no "Engine", "Live streaming" or "Keep Claude warm" any more: every session runs one engine (topic claude, "One engine"). Chat sessions are never ended for being idle.
- "Show thinking live": On / Off (default On). "expand Claude's reasoning while it streams".
- "Suggest next prompts": On / Off (default On). "grey text in the box after each reply; → or Tab uses it (one small extra model call per reply)".
- "Vim keys in the message box": On / Off (default Off). Vim-style normal / insert modes in the chat's message box.

## Sharing

(0.10.1: was "Sharing"; 0.10.0: was "Remote access"; the Claude account on each machine moved to My machines, and in 0.11.0 to Settings → Claude.)

Lets other machines open this device's folders (topic remote). Only the first Tern window serves remote access; in another window this section says: "This is Tern window N. Remote access is served by your first Tern window: turn it on and copy the ID there. This window can still connect to other machines (the globe), with an ID of its own: each asks to allow it once."
- "Your ID": "Give it to the device you work from." "Copy" copies it ("ID copied"). "New ID…" asks again with "Keep it" / "Make a new ID" (red); a new ID means the old one stops working and everyone must be let in again ("New ID made: the old one no longer works").
- "Let others in": On / Off. On: other machines can connect with the ID; Claude, files and git run here. Off: every connected guest is disconnected at once and new connections are refused.
- "Password": a box ("New password") with "Set" / "Change" and, when set, "Remove". At least 6 characters ("Use at least 6 characters"). Set: "The ID and the password let a device in." (5 wrong tries turn it off for 15 minutes, longer each time). None: "None: you are asked each time." (Allow / Deny). Toasts "Password set" / "No password: you are asked about each new device".
- "Reach other networks": On / Off (default On). "Through n0's free relay; it never sees content." n0's free service finds the other machine by its ID and passes the encrypted connection along until the two connect directly. Off: only machines on this network can be reached, and Tern never contacts n0. A change applies when Tern restarts ("Applies when Tern restarts.").
- "Allowed": each device or machine let in before, with "ID <short id>" and " · connected now" when connected, and "Remove" ("Removed: it must be let in again"). "None yet" when empty.

## Languages & Tools

(0.18.2; before: "Languages", "Language servers".) Everything Tern can install for the project's machine, and the choices that go with it. For a project on another machine it says "On <machine>": that machine's tools, installed and removed there. "Search tools" narrows all of it by name, language, category or source.

Two kinds:
- **General helpers** come by themselves, without a question: CSS, HTML and JSON, YAML, Shell scripts and Prettier (about 150 MB). Once per machine, quietly in the background a few seconds after Tern opened; on another machine when a project there is first opened. They need Node 18 or newer: until it is there Tern waits (the row says "Needs Node"), and does not install Node itself. Without a network it tries again later. A new version comes with an update of Tern. One you removed here stays removed until you press Install.
- **Each language's tools, debuggers and database clients** are offered, once, when you open something that uses them: "This project uses PHP. Install PHP support?" (see the editor topic), with the size and where it comes from. A yes counts for every project on that machine (kept there in `~/.tern/installs.json`; another machine is asked for itself); a new version is offered again.


Looking whether a tool is here, or which version, downloads nothing (rustup, corepack, mise and uv would). A helper that works in your project works as you set it up: with the project's own Rust, Go, Node or Python, and its packages.

Editing:
- "Suggestions while typing": On / Off (default On). Off: the list opens only with Complete Code (⌃Space).
- "Parameter help": On / Off (default On). What a call takes shows by itself after `(`; Off: only with Parameter Info.
- "Inlay hints": On / Off (default On). Parameter names and types from the language helper, shown in the code (not part of the file); Off removes them from every open editor at once.
- "PHP engine": PHPantom / Intelephense, and "Python engine": Pyrefly / basedpyright. Which one this machine uses from now on (it deletes nothing). One that is not installed is offered first.
- "Python: type problems": Few / All (default Few). Few: what Pyrefly is sure of. All: also attributes it cannot see, such as those Django adds while the program runs; most of them are no mistakes in a Django project.
- "Go: inlay hints": On / Off (default Off, saved as `goHints`).
- "Go: build tags": this project's tags, with commas (`integration,e2e`): gopls then reads the files behind them.
- "Rust: check with Clippy": On / Off (default Off). rust-analyzer runs cargo clippy instead of cargo check (slower on big crates); changing it starts rust-analyzer again (saved as `rustClippy`).

Then the tools by category (the languages of the open files first): Languages (each language's helper, and Go itself), Debuggers, Formatters, linters (Prettier, Laravel Pint, rustfmt, golangci-lint), Databases (DuckDB, Oracle Instant Client). A row says what it is, its state, its version, size, source and licence, and what a helper takes in memory:
- "Not installed", with "Install" (the size is on the row; the press is the yes). While it comes the row and the status bar say how far it is, with "Cancel". A failure says why, with "Try again".
- "Installed 1.1.0"; "Installed 0.20.0 · 0.25.0 is out" with "Update". "Your own: /opt/homebrew/bin/gopls": a copy you installed; Tern uses it and never changes or removes it (a formatter: what Reformat Code runs in this project). An update runs at once, in every open project of that machine. "· in use" where a language has two engines.
- "Off in this project" / "Off", with "Turn on". "Not needed in this project": Laravel's helper without an `artisan` file, Ruff in a project that does not configure it.
- "⋯" has the rest: "Use this one", "Turn off here" (this project), "Turn off everywhere" (this device's setting, saved as `lspOff`), "Turn on everywhere" (Ruff, in every Python project: `lspOn`) (Go itself and Django's types are only used by others: nothing to turn off), "Remove" (Tern's copy goes from that machine and does not come back by itself).

A machine with an older Tern shows its language helpers only; to install there, update its Tern (what that Tern would install by itself is offered here first). A device with an older Tern cannot install tools on this one: it says "Update Tern on this device to install it".

## Shortcuts

Tern's keys come in presets, the keys of the editor the user comes from, with the user's own changes on top (0.8.2):
- "Keys of" (0.18.2: a list to choose from): VS Code / JetBrains / JetBrains Classic / Sublime Text / Zed / Tern classic. "The keys of the editor you come from; your own changes below stay on top of them." Picking one applies at once (toast "VS Code keys"); the user's own changes stay. A new install starts with VS Code (and asks "Where do you come from?", below); a user from before 0.8.2 has Tern classic, the keys Tern had before (⌘E Recent Files, ⌘B Go to Declaration…), until they pick another: an existing user's keys never change by themselves. Every old key still works there; the one addition is Find in Files on ⌘⇧F (as in every preset) besides its old ⌃⇧F. Someone whose state file cannot be read is still an existing user (Tern classic, no question card); the file is kept beside the new one.
- The presets are small tables on top of Tern classic, written from each editor's own default macOS keymap. Examples: VS Code ⌘P Go to File, ⌘⇧P Find Action, ⌘⇧F / ⌘⇧H Find / Replace in Files, ⌃G Go to Line, ⌘T Go to Symbol, ⌘⇧O File Structure, F12 Go to Declaration, ⇧F12 Find Usages, F2 Rename, ⌘D Select Next Occurrence, ⌥↑/⌥↓ Move Line, ⇧⌥↓ Duplicate Line, ⌘⇧K Delete Line, ⌘B Toggle Project Panel, ⌃` Toggle Terminal, ⌘K ⌘I Quick Documentation, ⌘K ⌘S Keyboard Shortcuts, ⌃- / ⌃⇧- Back / Forward. JetBrains (IntelliJ / PhpStorm macOS keymap): Tern classic plus ⌘[ / ⌘] Back / Forward, F1 Quick Documentation, double-tap ⌥ and hold, then ↑ / ↓ to add cursors. The commands on code of 0.18.2 (Generate ⌃⏎, Type Hierarchy ⌃⌥⇧H…) have keys that were free: no key of an older preset changed. (0.18.2) The JetBrains Classic preset (the older of those editors' two Mac keymaps), the same for every language: ⌘N class, ⌘⇧N file, ⌘G line, ⌘Y Delete Line, ⌘W Extend Selection, ⌃N Generate, ⌘I / ⌘O Implement / Override Methods, ⇧F10 Run, ⇧F9 Debug, ⌘⌦ Safe Delete, ⌃H Type Hierarchy (Tern's New File is ⌃⌥N there and New Claude Session ⌃⌘N); its ⌃← / ⌃→ and ⌃↑ / ⌃↓ are macOS's own, so the JetBrains keys (⌃⇧↑ / ⌃⇧↓ methods) are there instead. In it the keys of that editor win: where Tern has an action of its own on such a key, Tern's action has another. Sublime Text: ⌘P / ⌘T Go to File, ⌘R File Structure, ⌘⇧R Go to Symbol, ⌃G Go to Line, ⌘⇧D Duplicate, ⌃⇧K Delete Line, ⌃⌘↑/↓ Move Line, ⌃⇧↑/↓ add cursors, ⌘B Run Tasks, F12 / ⌘⌥↓ definition. Zed: VS Code's keys with Zed's own ⇧F12 implementation, ⌥⇧F12 usages, ⌘⇧I format. In VS Code, JetBrains, Sublime Text and Zed, Toggle Claude Panel is ⌘Esc (as in Claude Code's own extensions) or ⌘2, never ⌘` (macOS uses ⌘` to switch a Mac app's windows; Tern classic keeps it).
- Every F-key shortcut in a preset also has a second key without an F-key (Macs use F-keys for brightness and sound unless fn is held): ⌃⌥B definition, ⌃⌥I implementation, ⌃⌥U usages, ⌃⌥N rename (⌃⌥⇧R in JetBrains Classic), ⌃⌥E / ⌃⌥⇧E next / previous problem, ⌃` terminal (⌃⌥` in JetBrains Classic, where ⌃` is the light / dark theme). A row with an F-key says "without F-keys: …".
- Keys macOS keeps for itself are never used and cannot be recorded: ⌘Space, ⌃⌘Space, ⌘Tab, ⌘`, ⌘H, ⌥⌘H, ⌘M, ⌘Q, ⌃⌘Q, ⌥⌘Esc, ⌘⇧3/4/5, ⌃←/→/↑/↓, ⌃⌘D, ⌘F5, ⌥⌘F5 ("⌘H belongs to macOS (Hide Tern): choose another").
- "Where do you come from?…" opens the question card again; "Import my shortcuts from <editor>" (shown when the preset's editor has shortcut changes of the user's own on this Mac, looked at in the background each time the section opens) imports them (below; "Importing…" while it reads, off the window's thread).
- "⌘-click in code": "Go to definition" (default; VS Code, JetBrains and Zed do so) or "Add a cursor (Sublime Text)" (⌘-click and ⌥-click then add a cursor; the definition is reached with Go → Go to Definition or its key). ⌥-click always adds a cursor.
- A search box "Search by name" filters the actions; "Find by pressing keys" then a key press shows only the actions with that key (a chip with the key and ✕ clears it).
- Note: "Click Change, then press the new keys (⌘, ⌃ or ⌥ with a key, or an F-key; ⌘K then a key makes a chord). Esc cancels. Every F-key shortcut also has a second key, for keyboards whose F-keys set brightness and sound." and "Reset all (N)" when N shortcuts were changed.
- One row per action: its title (a clay dot when changed), its keys or "none" (a chord shows as "⌘K ⌘S"), and buttons "Change" (then "Press the new keys…" and the button becomes "Cancel"), "Clear" (no key) and "Reset" (back to the preset's key). Under a row, amber notes say what its keys meet: "<Preset>'s ⌘P is now “Go to Line”'s" (a preset key the user gave to another action), "⌘T in the web view stays the browser's", and for ⌃Space that it also switches keyboard layouts on a Mac with two of them (System Settings → Keyboard → Shortcuts → Input Sources; ⌥Esc or ⌘I complete too in the presets).
- A key needs ⌘, ⌃ or ⌥, or must be an F-key; otherwise "Use ⌘, ⌃ or ⌥ with a key (or an F-key)". ⌘K first records a chord: "⌘K… now the chord's second key". Taking a key another action had moves it ("⌘X · taken from “Title”"). Recording an ⌥ key that types a character on this keyboard says so: in text boxes it keeps typing it. Other toasts: "Shortcut set: …", "Shortcut removed", "Back to the <preset> shortcut", "All shortcuts are the <preset> ones again".
- Changes apply at once, also in the menu bar. A key the user gives to one action is taken away from the action that had it in the preset. Some actions have no default key ("Open Folder…" in Tern classic and the JetBrains presets, "Toggle Light/Dark Theme" in most); give them one here.
- Not changeable here: ⌘S (always saves; in a database console the query, 0.18.2), ⌘Q, ⌘H, ⌥⌘H, Esc, ⌘⇧⇧ (hold ⌘ and press Shift twice: Search Everywhere, in every preset; 0.10.2, before: a double Shift alone, which fired while typing), ⌘C / ⌘X / ⌘V / ⌘Z / Enter / arrows in the file tree, Enter / ⇧Enter in the chat.
- Every action and its current keys: tern_help topic "shortcuts". What each does: topics overview, editor, search, files, run, terminal.

### Where do you come from?

The first time a new install opens, a card asks "Where do you come from?" ("Tern uses the keys you already know. Change it any time in Settings → Shortcuts."). It lists VS Code, JetBrains, JetBrains Classic, Sublime Text, Zed and Tern classic with three of each one's keys, and "installed" beside an editor found here (VS Code or Cursor: ~/Library/Application Support/Code or Cursor; JetBrains: ~/Library/Application Support/JetBrains/<product>; Sublime Text: ~/Library/Application Support/Sublime Text; Zed: ~/.config/zed). For the JetBrains presets it is beside the one of the two its keymap is built on. "Not now (keep VS Code)" closes it. Picking one sets the preset and says "<Editor>'s keys are on…", then offers "Import my own shortcuts" when that editor has the user's own changes, and "Done". The card is not shown again; Settings → Shortcuts → "Where do you come from?…" opens it any time.

Import reads, never writes: VS Code / Cursor `User/keybindings.json` (comments allowed; a "-command" entry removes that key), the JetBrains product used last (its active keymap from options/mac/keymap.xml and keymaps/*.xml, up to IntelliJ's macOS keymap; a bundled parent other than that is read from the IDE in /Applications, as the earlier Tern did), Sublime Text's `Packages/User/Default (OSX).sublime-keymap`, Zed's `keymap.json` (null removes a key). Each command is matched to Tern's action (e.g. workbench.action.quickOpen → Go to File, editor.action.revealDefinition → Go to Declaration); a key added there moves to that action. The result says "Imported N shortcuts from VS Code." and "Could not map (no Tern action yet): gitlens.showCommitSearch (⌘U), …". Imported keys are ordinary changes of the user (Reset / Reset all undo them). (0.18.2) A JetBrains keymap built on the other of the two sets switches Tern to that set, with the person's own changes on top. A JetBrains product on a standard keymap without changes says the preset already has its keys.

### How keys behave

- Chords: ⌘K then a second key (VS Code's and Zed's ⌘K ⌘S, ⌘K ⌘I; Sublime's ⌘K ⌘B). After the first key a hint at the bottom says "⌘K was pressed: waiting for the next key… (Esc cancels)".
- ⌥ keys and keyboard layouts: on many layouts ⌥ + a key types a character (German ⌥L @, ⌥5 [, ⌥8 {, ⌥7 |; French and others alike). In the editor and every text box such a key types its character even when a shortcut uses it; on a US layout (where ⌥ keys type symbols like ƒ or ¬) the shortcut runs.
- The web view keeps its browser keys while a page shows (⌘T New Tab, ⌘L, ⌘R, ⌘[ / ⌘] page Back / Forward, ⌘D) even when a preset gives them to an action (VS Code's ⌘T Go to Symbol, JetBrains' ⌘[ Back work elsewhere).
- Shortcuts are the device's (this Mac's window), the same in every project, local or on another machine.
- Claude can open this section with tern_open `{"view": "settings:keymap"}` (tern_action does not run "Keyboard Shortcuts"); Claude cannot change shortcuts itself: it tells the user which preset or key to pick. tern_help topic "shortcuts" lists the current keys of the preset in use.

## Updates

- "Tern <version>" with "Check for updates" ("Checking…" while it runs): "New versions are checked at launch and every 4 hours; a card offers them, and Tern waits for Claude before restarting". Clicking closes Settings and checks now (topic app).
- "Claude Code <version>": "Tern's / commands were checked with this version (X)." or "Newer than the version Tern's / commands were checked with (X). Most likely all is well; a check (native/scripts/check-claude-cli.sh) confirms it." Without Claude Code: "Not installed: the chat shows how to install it."

## Where settings are kept

`~/.tern/native/state.json` (a second Tern window uses `state-N.json`), together with projects, sessions and layout. Shortcuts changes are under `settings.shortcuts`, the preset under `settings.keymapPreset` (missing: Tern classic), ⌘-click under `settings.cmdClickCursor`. A project's runtimes are kept on the machine that has the project, in `~/.tern/native/runtimes.json` (by project folder), so its terminals and Claude's runs use them with no window open. Settings that are not in this popup: the chat font (chosen in the chat), the list of known remote Macs, and sound files.

## Tools (0.9.8)

Settings → Tools (also what `/doctor` lists first): what Tern needs, on **This Mac** and on each connected machine,
checked on that machine (what matters is the machine that does the work, also from a tablet).

- **GitHub** row: "Signed in: pull requests open in your name; codespaces" with "Sign out", or "Not signed in: needed
  for pull requests and codespaces (no gh program needed)" with "Sign in with GitHub" (a short code, GitHub's page).
- Per machine, each tool: a dot (green: there; red: required and missing; grey: optional and missing), its name,
  "required" or "optional", what it is for, and its version, or "Missing. Install runs: <command>" with **Install**
  (the command for that system: Homebrew on a Mac, apt / dnf / yum / pacman / apk / zypper on Linux; it runs in a
  terminal tab on that machine, in its home folder, where you can type a password), or "Missing. <where to get it>".
- The tools: **Claude Code** (required: Tern's chat, agents and automations; installed with its own installer, with
  wget or after curl when curl is missing), **git** (required: changes, Review, worktrees, pull requests; on a Mac
  `xcode-select --install`), **ssh** (optional: databases and Docker on servers that do not run Tern, and installing a
  Tern Server on one), **Docker** (optional: the Docker view). "Check again" checks every machine again.
- Tern itself needs no other program (0.9.8): its HTTPS requests (GitHub, `tern_http`, automations, downloads, the
  Tern Server's update) are its own, checked against the system's trust store; no `gh`, no `curl` on a server; on
  Linux it reads running programs from /proc (no `ps`).
- Where a missing tool is needed, that place says so: a database through SSH "ssh is not installed:
  Settings → Tools installs it", the Docker view "Docker is not installed: Settings → Tools installs it".

## Network (0.9.9)

Settings → Network: the network every project on this computer uses unless it chooses its own ("Default", a dropdown
since 0.11.3: "This device", or "Through <machine>" with online / not connected / not allowed in grey with "What goes through it": Claude, Web pages, Terminals and Claude's commands),
"Projects with their own network" with "Use the default", and "Machines you own" with "Let members use <machine>'s
network". Details in the remote topic ("Network through a machine").

## Claude → Account (0.9.9)

Settings → Claude has, after Claude Code's versions, **Account**:
- "This device's sign-in": who is signed in (as `claude auth status` says) with "Sign in / Switch" (runs `claude auth
  login` in Tern's terminal).
- Your keys and tokens, each "<name> (API key)" or "<name> (token: no claude.ai connectors)" with "Used by: …" and
  "Remove" (refused while a server, a project or a default uses it: "\"Work\" is used by …: choose another account
  for them first", so nothing ever quietly runs on another account; 0.10.0: also while a project of another Tern window
  uses it: "the project <name> (another window)").
- "Add a key or token": a name, the value (an API key `sk-ant-api…` from console.anthropic.com, billed per use; or a
  token `sk-ant-oat…` from `claude setup-token`, which uses that claude.ai plan and gets no claude.ai connectors such
  as Microsoft 365 or Gmail, nor Remote Control), Paste, Add. Kept in the Keychain. Each person uses their own.
- (0.9.10) "Make a token from it" → "Make token": runs `claude setup-token` in a terminal tab (your browser opens; approve it); Tern saves the token it prints as "This device's account (token)" (read twice to be sure it is whole; never shown or logged), to choose for other machines or projects (a token gets no claude.ai connectors).
- (0.11.0) **Who uses which account**: one table for every place, each with its own choice (0.11.3: each a dropdown,
  since the keys are a list that grows; tap it, then the choice; Esc or a tap elsewhere closes it):
  - "This device": "This device's sign-in" or one of the keys/tokens (projects here, unless a project chooses its own);
  - "New machines": "Its own sign-in" or one of the keys/tokens (the default for machines);
  - one row per machine: "Default (<what it is now>)", "Its own sign-in" (on a server you do not own, only when its
    owner set a company key), each key/token, and "Keep after restart" (the key stays on that machine so its runs and
    automations go on after it restarts);
  - "Projects with their own choice" (here or on another machine), each with "Use the default". A project's own choice
    wins over the table; it is set in its Project Settings.
  - After a change, a machine with sessions still running on the account before asks "Restart them on …?" (Not now /
    Restart them).
A project chooses its own in its Project Settings → Account (0.10.0; right-click its tab → "Project Settings…", the account chip, Project → Project Settings…, ⌘;) (or Find Action "Project Claude Account… (this
project's Claude account)", or a tap on the account chip in the Claude panel): "Same as all projects (…)", "This device's
sign-in", or a key/token; Save restarts its Claude sessions. The key goes only to that project's Claude sessions and
automations (Tern's shell wrapper takes it away from the commands Claude runs; 0.10.0: no longer Claude Code's scrub switch,
which forced every session to the "default" permission mode), never to its terminals. A
project whose own `.claude/settings*.json` sets an account (env ANTHROPIC_API_KEY / CLAUDE_CODE_OAUTH_TOKEN /
ANTHROPIC_AUTH_TOKEN, or apiKeyHelper) keeps it: Tern says so and does not set one. A chosen key that is no longer on
this Mac: the session does not start ("…It does not start on another account by itself."). Other machines' accounts are in the same table (0.11.0; before: Settings → My machines; 0.9.10: every machine,
a Mac running Tern as well as a Tern Server or a codespace; "Default for other machines" and each machine: "Its own
sign-in" or one of your keys/tokens; that machine stays signed in as it is for its own work; before 0.9.10 only Tern
Servers got your key, so on update other Macs keep their own sign-in until you choose). A token goes as a token.
(0.9.10) A project on another machine chooses too (its Project Settings → Account): "Same as <machine> (…)",
"<machine>'s own sign-in", or one of your keys/tokens: sent for that project only. (0.10.0) That machine keeps the
choice for the project, so what it starts by itself uses it too (the project's automations, team tasks, a session it
starts again after a restart); the key itself is kept there only with "keep my key on this machine", else only its
name, and after that machine restarts such a session waits for your Tern to connect ("…It does not start on another
account by itself."). Your automations on another Mac use your account and that Mac's own network, as your chats
there do, never that Mac's own choices for the project. "N sessions run on another account: restart" no longer counts
sessions that run on their project's own key.

## My machines

(0.10.0) The machines you work on (Macs with Tern, Tern Servers, codespaces), one row each with "server · connected" /
"codespace · not connected"…, **Team…** on a connected Tern Server (topic server, "People and the team"), **Connect** on
one not connected, and "Connect to a machine…". (0.11.0: which Claude account each machine uses moved to Settings →
Claude, "Who uses which account".)

## Project Settings

(0.10.0) One sheet for what a project uses, opened from its tab's right-click menu ("Project Settings…"), the account
chip in the Claude panel, the tab's "via <machine>" label, Project → Project Settings… (⌘;) or Find Action "Project
Settings…". Rows (0.11.3: Account and Network are dropdowns): **Runs on** (This device, or the machine), **Account** ("Default" with what it is now in grey,
"This device's sign-in" or "<machine>'s sign-in", each key or token with "API key" / "token" in grey, "Add a key or
token…"), **Network** ("Default", "This device", "Through <machine>" with online / not connected / not allowed, and
what goes through it: Claude, Web pages, Terminals; a project on another machine: "<machine>'s network"), **Databases**
(how many, Open). Save changes only what changed and starts the project's Claude sessions again with it. When Claude
Code's own settings (the project's .claude/settings*.json, or your ~/.claude/settings.json) set an account, Account says
"Claude Code settings" and why: they win over Tern's choice.

## Installed tools

(0.10.0: was "Tools".) What Tern needs on each machine (Claude Code, git, ssh, Docker), found or missing, with Install.

- (0.10.0) Settings → Claude → "Tool calls": "Preview" (default: a closed tool call shows a short preview of what it gave back) or "One line" (its name and what it did, nothing under it). The chat's expand-all button (⌃O) still opens them all.

- (0.10.0) "Run tasks in the background" Off reaches the engine even while it is starting (waits up to about
  90 s), pauses its automations, stops the sessions it still runs first ("Stopped N background sessions: they go on
  here"), then hands them back. If it cannot reach the engine: "The background engine did not answer: its
  automations may still run. Turn background tasks On, then Off again."
- (0.10.0) Runtimes: terminals, Run tasks, Claude, package commands and language helpers of the project use the one
  chosen here; a project's runtimes are also shown in its Project Settings (Change… opens this page).
