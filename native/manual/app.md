# The app

How Tern itself works as a Mac app: the menu bar (Tern, File, Edit, Go, Code, Git, Project, View, Web, Window, Help), quitting, updates, the `tern` command for opening folders from a shell, setting up Claude Code (install, update, sign in, folder trust), keeping the Mac awake, more windows, importing data from the earlier Tern, the files Tern keeps, and environment variables. Settings in topic settings.

## The menu bar

- Tern menu: "About Tern" (toast "Tern <version> · a light IDE with Claude Code built in"), "Check for Updates…", "Settings…", "Keyboard Shortcuts…" (Settings → Shortcuts; ⌘K ⌘S in the VS Code and Zed presets), "Install 'tern' Command…", "Keep Awake (on / off)", Services, "Hide Tern" (⌘H), "Hide Others" (⌥⌘H), "Show All", "Quit Tern" (⌘Q).
- File (0.11.1, as in VS Code and Xcode): "New File…" (⌘N: a new file in the folder chosen in the file tree, else the project's folder; its name is typed in the tree), "New Window" (moved from the Tern menu), "Open Folder…", "Save", "Close Tab" (⌘W: the file tab in the editor, the page tab in the Web panel), "Reopen Closed Tab" (0.9.1; ⌘⇧T in the VS Code, Zed and Sublime Text presets; topic editor), "Reload All from Disk". (Before 0.11.1 File also held the web page's "New Tab" and "Open Location…": they are in Web now.)
- Edit: "Undo", "Redo", "Cut", "Copy", "Paste", "Select All" (they act on whatever has the keyboard: a text box, the editor, or a web page), and the submenu "Find": "Find…" (⌘F: find in the file, in the web page, or in the Claude conversation, depending on what is shown), "Replace…", "Find in Files…", "Replace in Files…", "Select Next Occurrence", "Select All Occurrences".
- Git (0.9.1): "Review Changes", "Next Change", "Previous Change", "Annotate with Git Blame", "Show Local History" (topic git). Code also has "Insert Live Template…" and "Surround With…" (topic editor).
- Go and Code (0.8.2): every navigation and code command (topic editor lists them), each with the key of the keymap preset in use; the menu keys follow changes in Settings → Shortcuts at once. A chord (⌘K ⌘S) is not shown beside a menu item (macOS menus show one key).
- Project (0.8.5): "Run Tasks…", "Install Dependencies", "Add Package…", "Remove Package…", "Check for Outdated Packages", "Runtimes…" (topic run: Packages, Runtimes).
- View (0.9.1): (0.11.1) "Zoom In", "Zoom Out", "Actual Size"; the editor's layout and panels, "Split Right", "Split Down", "Move Tab to Other Group", "Close Group", "Hide All Panels (zen)", "Toggle Project Panel" (topic editor: Tabs, places and the split editor).
- Web (0.11.1; before: Reload Page in View, and the History and Bookmarks menus): "New Tab" (⌘T, a new web page tab; opens the Web panel), "Open Location…" (⌘L, the address bar), "Reload Page" (⌘R), "Back" (⌘[), "Forward" (⌘]), "Add Bookmark…" (⌘D); topic web.
- Window (0.11.1): "Minimize" (⌘M), "Zoom", and the list of Tern's windows (macOS adds it).
- (0.11.1) "Zoom In", "Zoom Out" and "Actual Size" (Find Action; ⌘= ⌘- ⌘0 in the VS Code and Zed presets: Tern's own keys keep ⌘= ⌘- for folding) make the whole window bigger or smaller in steps (80%–160% of Settings → General → Interface size, which shows the result; a toast "Interface size N%"). Settings → General → Theme also has "System" (follows the device's light or dark, as it changes).
- Help (0.11.1): macOS's search of every menu item at the top, "Ask Claude about Tern…" (the Claude panel with "In Tern, how do I " in its box; Claude answers from this manual), "Keyboard Shortcuts…", "What's New in Tern" (the release notes on GitHub).
- Clicking the Dock icon brings the window back.

## Quitting

- The red window button asks "Quit Tern?" (it lists Claude sessions that are working, uncommitted database changes and, 0.11.0, codespaces that keep running on GitHub; Cancel / Quit).
- ⌘Q (Tern menu → "Quit Tern") while Claude works in any session asks the same "Quit Tern?" question. Otherwise it quits at once, unless database changes are not committed: then the Databases view opens with "N changes not committed" / "Quitting rolls them back. Commit them first to keep them." and "Quit and roll back".
- On quit: an update download is paused (it resumes next time), unsaved files are saved if auto-save is on, and projects, sessions and layout are kept for next time. Claude conversations continue on the next message after restart; running terminal tasks end.

## Updates

- Tern checks for a new version 8 seconds after start and then every 4 hours (only the first window, only an installed app, not a development build). Manual check: Settings → Updates → "Check for updates" or Tern menu → "Check for Updates…" (toast "Tern X is the latest version" when up to date).
- A card (bottom right) offers it: "Tern X is available", "You have Y", up to 6 lines of release notes, a warning when Claude has background work ("Claude has background work running in N sessions; it stops when Tern restarts. Update when it is done."), and buttons "Later" and "Restart & update" — or "Update when Claude finishes" when any session is busy (also a session working for a connected Mac).
- Waiting for Claude: "Tern X is ready to install" / "Waiting for Claude to finish its turn — then Tern restarts by itself. Your sessions stay." with Cancel.
- Downloading: progress bar and e.g. "6.5 of 17.3 MB · 12 KB/s · about 14 min left" ("Connecting…", "less than a minute left"). On a slow connection: "The connection is slow. You can keep working; if you close Tern, the download continues next time." Cancel keeps the partial file. Downloads resume, retry up to 8 times, and give up only when nothing arrives for a minute.
- Before installing Tern checks the checksum, that the app is Tern (bundle id), its version and its code signature. If Tern's app folder is not writable (an older install owned by root) macOS asks for the password once ("Tern needs your password once so it can update itself.").
- Installing: Tern saves every file and its state, stops Claude sessions, quits, swaps the app (the old one is kept until the new one is in place) and reopens: "Installing Tern X…" / "Tern restarts in a moment."
- Failed: the error, "You can download it from the releases page instead.", buttons "Later", "Releases page", "Try again".
- After "Later", a status-bar chip stays: "Update to X", "Update waiting for Claude" or "Downloading update N%"; click it to reopen the card.
- A connected Mac running an older Tern can be updated from this Mac (banner "Update it"; topic remote).
- Claude cannot install updates; it can open Settings → Updates with tern_open `{"view": "settings:updates"}`.

## The `tern` command

- `tern` opens the current folder in Tern; `tern <path> …` opens each folder (as a project) or file (in its project, or its folder as a new project); `tern -h` / `--help` shows help. A missing path: "tern: no such file or folder: X".
- Installed at `/usr/local/bin/tern` by the .pkg installer, or with Tern menu → "Install 'tern' Command…", or the one-time card "Open folders from Terminal" ("Add the tern command: type  tern .  in any folder to open it in Tern. macOS asks for your password once.") with "Add command" / "Not now". macOS asks for an administrator password when /usr/local/bin is not writable. Toast "Installed: type  tern .  in any folder (/usr/local/bin/tern)".
- Finder's Open With, dropping a folder on the Dock icon, and passing paths on the command line work the same way.

## Claude Code setup (the card above the message box)

- Tern runs the user's own Claude Code (version 2.1.0 or newer, signed in). It looks for `claude` in `TERN_CLAUDE_BIN`, `~/.local/bin/claude`, /opt/homebrew/bin, /usr/local/bin, then the login shell's PATH. An API key (ANTHROPIC_API_KEY / ANTHROPIC_AUTH_TOKEN) or Bedrock / Vertex / Foundry setup counts as signed in.
- Checked at start, whenever Tern comes back to the front while something is wrong, and after a session fails to start.
- Not installed: "Claude Code isn't installed" ("Tern's chat runs Claude Code, Anthropic's coding agent. Install it once (about a minute); Tern notices when it's ready.") with "Install Claude Code" (runs the official installer `curl -fsSL https://claude.ai/install.sh | bash` in a terminal tab). Messages stay in the box instead of being sent; this card cannot be dismissed.
- Too old: "Claude Code X is too old for Tern" / "Tern needs Claude Code 2.1.0 or newer. Updating keeps your sessions and settings." with "Update Claude Code" (`claude update`).
- Signed out: "Sign in to Claude Code" / "Claude Code is installed but not signed in, so Claude can't answer yet. Signing in opens your browser." with "Sign in" (`claude auth login`).
- Also "Check again" ("Checking…"), "Instructions" (Claude Code's setup page) and "Not now" (except when not installed). While a fix runs: "Waiting for it to finish in the terminal below…"; Tern rechecks every 3 seconds for up to 10 minutes and says "Claude Code is ready". With no project open the fix cannot run in a terminal tab: "Open a folder first, or run in a terminal: <command>".
- Folder trust: when Claude Code reports that the project folder is not trusted yet, Tern answers Claude Code's own trust question ("Yes, I trust this folder") for it in the background (up to 40 seconds). If that fails: "Claude Code did not ask about the folder (it may need you to sign in: run claude in Tern's terminal)". A folder on another Mac is trusted on that Mac.
- Settings → Updates shows the Claude Code version and whether Tern's `/` command list was checked against it.

## Keeping the Mac awake

- The ☕ in the status bar, Tern menu → "Keep Awake (on / off)", or Settings → General → "Keep awake" (0.10.1: was "Keep this Mac awake") (Off / On / "On, screen may sleep"). Uses macOS `caffeinate` tied to Tern: On keeps display and system awake, "On, screen may sleep" lets the display sleep. Ends when Tern quits.
- Status bar shows "Awake"; tooltip "Kept awake while Tern is open. Click to let it sleep." (or "Keep awake while Tern is open" when off). Toasts "Kept awake while Tern is open" / "Keep awake is off".
- While another Mac is connected to this one (remote access), this Mac stays awake by itself (screen may sleep), shown as "Awake · connected". Turning it off then keeps it off until that Mac leaves.

## More windows (New Window)

- Tern menu → "New Window" starts another Tern window (a separate process numbered 2, 3…; toast "Tern N is opening: open a project there"). Its title is "Tern N" and its title bar shows "Window N".
- Each window has its own projects, sessions and layout (`~/.tern/native/state-N.json`); a new one starts with window 1's settings.
- Remote access serving and automatic updates are done by window 1 only; other windows can still connect to other Macs.

## First start: importing the earlier Tern

When Tern starts for the first time (no state file), it imports the data of the earlier web-view version of Tern if present: projects with their tabs, active file, expanded folders and Claude sessions (messages included; sessions that were working come back idle), settings, layout and tree visibility. Only window 1 imports. A new install with nothing to import gets the VS Code keymap preset and the card "Where do you come from?" (topic settings, Shortcuts); one that imported the earlier Tern keeps Tern classic.
If the state file ever cannot be read, it is kept as `state.unreadable-<time>.json` and a toast says "Your saved sessions could not be read. The file was kept: <path>".

## Files Tern keeps

- `~/.tern/native/state.json`: projects, sessions, settings, layout (`state-N.json` for other windows; `instance-N.pid`).
- `~/.tern/native/history/`: Local History (0.9.1): compressed versions of the projects' files, per project, 30 days and 100 MB per project at most (topic git). On a Tern Server or another Mac the history of its projects is kept there.
- `~/.tern/servers`: language servers Tern installed.
- `~/.tern/updates/<version>/`: downloaded updates.
- `~/.tern/clipboard/<id>/`: files of another Mac copied for Finder.
- `/usr/local/bin/tern`: the `tern` command.
- Claude Code's own data stays in `~/.claude` (Tern reads its conversations for `/resume`).

## Environment variables

- `TERN_NATIVE_STATE=<file>`: use another state file.
- `TERN_CLAUDE_BIN=<path>`: which `claude` to run.
- `TERN_NO_ENGINE=1`: test mode without Claude, language servers, caffeinate or update checks.
- `TERN_UPDATE_FEED=<url>`: another update feed (also enables checks in development builds); `TERN_AUTO_UPDATE`: install an update as soon as it is found.
- `TERN_EDITORS_HOME=<folder>`: where "Where do you come from?" looks for other editors (tests; default the home folder).
- `TERN_OPEN_SCREEN=<screen>`: open a screen at start (settings, settings:<section>, search, run, switcher, commit, remote, docker, web:<url>, db…).
- Read from the environment for builds and Claude: JAVA_HOME, ANDROID_HOME, ANDROID_SDK_ROOT, SHELL, ANTHROPIC_API_KEY and similar.
