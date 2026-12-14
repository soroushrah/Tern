# Settings

Settings is a popup with eight sections on the left: General, Editor, Claude, Remote access, Sounds, Language servers, Shortcuts, Updates. Every option applies at once (text fields save on Enter or when leaving the field) and is kept in Tern's state file. This topic lists every option with its exact label, choices, default and effect.

## Opening Settings

- The gear at the bottom of the rail, "Settings" (default ⌘,), Tern menu → "Settings…", clicking the status-bar language item (when its server is not missing), or Find Action.
- Claude opens it with tern_open `{"view": "settings"}` or a section directly: `settings:general`, `settings:editor`, `settings:claude`, `settings:remote`, `settings:sounds`, `settings:lsp`, `settings:keymap` (Shortcuts), `settings:updates`; or tern_action ShowSettings. Claude cannot change settings itself; it tells the user which option to change (or the user asks Claude to open the right section).
- Esc or a click outside closes it.

## General

- "Theme": Dark / Light (default Dark). Also the action "Toggle Light/Dark Theme" (no default key; Find Action or a key the user assigns) and tern_action Tern.ToggleTheme.
- "Auto-save": On / Off (default On). "Write changes to disk as you type, when switching away and before sending to Claude": saves 0.9 s after typing stops, when Tern's window loses focus, before a message goes to Claude, and on quit. Off: only ⌘S (and closing a tab) saves.
- "Copy on select": On / Off (default On). "Claude chat & terminal, like the Claude Code CLI": selecting text with the mouse in the chat or a terminal copies it immediately.
- "Editor font size": 12 / 13 / 14 / 15 / 16 / 18 (default 14). The code editor's font size.
- "Interface size": Small / Comfortable / Large / Extra large (default Comfortable). "scales the whole IDE" (all text and controls).
- "Chat text size": 13 / 14 / 15 / 16 / 18 (default 14). Text size in the Claude chat. (The chat's font family — sans, serif or mono — is chosen in the chat's own screen, not here.)
- "Keep this Mac awake": Off / On / "On, screen may sleep". "While Tern is open, so long Claude work and builds are not cut off by sleep (macOS caffeinate). Also ☕ in the status bar. While another Mac is connected to this one, it stays awake by itself." On keeps display and system awake; "On, screen may sleep" lets the display sleep. Topic app.
- "Run this Mac's tasks in the background": On / Off (On by default; 0.8.0). "New task and automations of the projects on this Mac go through Tern's engine here, as on a server: planned, worked on in their own copy, checked and reviewed, and they go on when Tern is closed. Off: a task is a plain chat." Topic agents (This Mac's engine).

## Editor

Despite the section name, most of these are build settings (Run tasks, topic run).
- "Build memory": Auto / Low RAM / Fast. "Gradle and Xcode without the IDE. Auto = low-RAM on Macs under 12 GB (single-use JVM, capped heap, 2 workers)". Low RAM adds Gradle flags (no daemon, 2 workers, 1.5 GB heap), Maven `-Xmx1g` and xcodebuild `-jobs 2`; Fast adds none.
- "Parallel builds": Auto / On / Off. "Android and iOS at the same time. Auto = only on Macs with 16 GB or more; otherwise they queue". Even when on, a second heavy build waits while RAM use is above 88 %.
- "JDK path" (placeholder "auto-detected"): "Projects on this Mac. Empty = auto-detect (JAVA_HOME, Homebrew, Android Studio's bundled JDK)". Detection also uses /usr/libexec/java_home and SDKMAN.
- "Android SDK path" (placeholder "auto-detected"): "Projects on this Mac. Empty = auto-detect (ANDROID_HOME, android/local.properties, ~/Library/Android/sdk)".
- "JDK path · <project>" and "Android SDK path · <project>" (shown when a project is open): override for the current project only. Local project: "Only this project (e.g. it needs JDK 17 while others use 21). Empty = use the setting above" / "Only this project. Empty = use the setting above". Project on another Mac: "This project is on another Mac: a path on that Mac (its builds run there). Empty = found there automatically" / "A path on the other Mac. Empty = found there automatically".
- "Reformat on save": On / Off (default Off). "(Pint, Prettier, ruff/black, rustfmt when found in the project)": an explicit ⌘S also runs Reformat Code (auto-save does not reformat).

## Claude

Defaults for Claude sessions (topic claude has the details):
- "Live streaming": On / Off (default On). "CLI engine: show Claude's words, thinking and commands as they are written (a local proxy reads the CLI's answer stream; nothing is changed). Restart a session to apply." Only affects sessions on the CLI engine.
- "Engine": "Stream (direct, recommended)" / "CLI (the interactive claude behind the chat)" (default Stream). "for new sessions, in every project · switch any session with its Stream / CLI chip".
- "Default permission mode for new sessions": Ask / Auto-edit / Auto / Plan (default Auto-edit). Ask = Claude asks before every edit or command; Auto-edit = file edits go through, commands ask; Auto = Claude Code decides what is safe; Plan = Claude plans first and asks before changing anything. Each session can switch its mode in the chat.
- "Model": Default / Opus / Sonnet / Haiku ("for new sessions"). Default = what Claude Code recommends for the user's plan. `/model` in a session picks any model for that session.
- "Effort": Default / Low / Medium / High / Max ("how hard Claude thinks"). `/effort` changes it per session.
- "Keep Claude warm": 2 / 5 / 10 / 30 (default 5). "minutes Tern's small helper Claude processes (titles, prompt improving) stay ready after use; your chat sessions keep running so their background work never stops". Chat sessions are never ended for being idle (topic claude).
- "Show thinking live": On / Off (default On). "expand Claude's reasoning while it streams".
- "Suggest next prompts": On / Off (default On). "grey text in the box after each reply; → or Tab uses it (one small extra model call per reply)".
- "Vim keys in the message box": On / Off (default Off). Vim-style normal / insert modes in the chat's message box.

## Remote access

Lets other Macs open this Mac's folders (topic remote). Only the first Tern window serves remote access; in another window this section says: "This is Tern window N. Remote access is served by your first Tern window: turn it on and copy this Mac's ID there. This window can still connect to other Macs (the globe), with an ID of its own: the other Mac asks to allow it once."
- "This Mac's ID": the ID to give to the Mac the user wants to work from ("It stays the same until you make a new one."). "Copy" copies it ("ID copied"). "New ID…" asks again with "Keep it" / "Make a new ID" (red); a new ID means the old one stops working and Macs must be let in again ("New ID made: the old one no longer works").
- "Allow remote access": On / Off. "Other Macs can connect with this Mac's ID: a Mac you let in, or one that knows the password. Claude, files and git run here."
- "Password": a box ("New password") with "Set" / "Change" and, when set, "Remove". At least 6 characters ("Use at least 6 characters"). Set: "a Mac with the ID and this password comes in without asking. 5 wrong tries turn it off for 15 minutes (longer each time)." None: "every new Mac is asked about here (Allow / Deny)." Toasts "Password set" / "No password: new Macs are asked about".
- "Use n0's servers": On / Off (default On). "For Macs outside this network: n0's free service finds the other Mac by its ID, and passes the encrypted connection along until the two Macs connect directly. n0 sees which Macs are online, never the content. Off: only Macs on this network can be reached, and Tern never contacts n0." A change applies when Tern restarts.
- "Macs let in": each Mac allowed before, with "ID <short id>" and " · connected now" when connected, and "Remove" ("Removed: it must be let in again"). "None yet." when empty.

## Sounds

Git sounds (topic git). Each row shows the chosen sound's name or "None", "▶" to play it, "✕" to remove it, and "Choose…" to pick a file (mp3, m4a, wav, aiff, aif, aac, caf):
- "Push": "when a push leaves this Mac: by Claude, Tern's terminal or any other app".
- "New tag": "when a tag is made here (tags that come with a fetch or pull stay silent)".
- "Merge request": "when Claude opens a pull or merge request (gh pr create, glab mr create)".

## Language servers

Intro: "Language servers give the editor its smarts for a language: completion, go to definition, hover info and error underlines. Optional: without one a file still opens and edits normally. Each starts only when you open a file of its language." Rows: "PHP · Intelephense", "TypeScript / JavaScript", "Python · Pyright", "Rust · rust-analyzer", each showing a green "installed" or an "Install" button. Install closes Settings and runs the installer in a terminal tab (topic editor). For a project on another Mac the rows are that Mac's servers ("Asking the other Mac…" while loading) and Install installs there.

## Shortcuts

- Top note: "Click Change, then press the new keys (⌘, ⌃ or ⌥ with a key, or an F-key). Esc cancels. ⇧⇧ opens Search everywhere." and "Reset all (N)" when N shortcuts were changed.
- One row per action: its title (a clay dot when changed), its keys or "none", and buttons "Change" (then "Press the new keys…" and the button becomes "Cancel"), "Clear" (no key) and "Reset" (back to Tern's default).
- A key needs ⌘, ⌃ or ⌥, or must be an F-key; otherwise "Use ⌘, ⌃ or ⌥ with a key (or an F-key)". Taking a key another action had moves it ("⌘X · taken from “Title”"). Other toasts: "Shortcut set: …", "Shortcut removed", "Back to Tern's shortcut", "All shortcuts are Tern's defaults again".
- Changes apply at once. A key the user gives to one action is taken away from the action that had it by default. When two defaults share a key, the action listed first keeps it. Some actions have no default key ("Open Folder…", "Toggle Light/Dark Theme"); give them one here.
- Not changeable here: ⌘S (always saves), ⌘Q, ⌘H, ⌥⌘H, Esc, ⇧⇧ (double Shift for Search Everywhere), ⌘C / ⌘X / ⌘V / ⌘Z / Enter / arrows in the file tree, Enter / ⇧Enter in the chat.
- Every action and its current keys: tern_help topic "shortcuts". What each does: topics overview, editor, search, files, run, terminal.

## Updates

- "Tern <version>" with "Check for updates" ("Checking…" while it runs): "New versions are checked at launch and every 4 hours; a card offers them, and Tern waits for Claude before restarting". Clicking closes Settings and checks now (topic app).
- "Claude Code <version>": "Tern's / commands were checked with this version (X)." or "Newer than the version Tern's / commands were checked with (X). Most likely all is well; a check (native/scripts/check-claude-cli.sh) confirms it." Without Claude Code: "Not installed: the chat shows how to install it."

## Where settings are kept

`~/.tern/native/state.json` (a second Tern window uses `state-N.json`), together with projects, sessions and layout. Shortcuts changes are under `settings.shortcuts`. Settings that are not in this popup: the chat font (chosen in the chat), the list of known remote Macs, and sound files.
