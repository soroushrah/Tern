# The app

How Tern itself works as a Mac app: the menu bar (Tern, File, Edit, Go, Code, Git, Project, View, Web, Window, Help), quitting, updates, the `tern` command for opening folders from a shell, setting up Claude Code (install, update, sign in, folder trust), keeping the Mac awake, tabs and panels in windows of their own (0.12.0), more windows, importing data from the earlier Tern, the files Tern keeps, and environment variables. Settings in topic settings.

## The menu bar

- Tern menu: "About Tern" (toast "Tern <version> · a light IDE with Claude Code built in"), "Check for Updates…", "Settings…", "Keyboard Shortcuts…" (Settings → Shortcuts; ⌘K ⌘S in the VS Code and Zed presets), "Install 'tern' Command…", "Keep Awake (on / off)", Services, "Hide Tern" (⌘H), "Hide Others" (⌥⌘H), "Show All", "Quit Tern" (⌘Q).
- File (0.11.1, as in VS Code and Xcode): "New File…" (⌘N: a new file in the folder chosen in the file tree, else the project's folder; its name is typed in the tree), "New Window" (0.13.0: an empty project window in this Tern, see Project windows below), "Open Folder…" (0.13.0: with a machine connected it asks "Where": topic remote), "New Tern Instance" (0.13.0: Tern opened a second time, what New Window did before), "Open Recent" (0.13.0: the last 10 projects, here and on machines, by name — "api — Office server" for a machine's — then "Clear Menu"; topic overview, Projects), "Save", "Close Tab" (⌘W: the file tab in the editor, the page tab in the Web panel), "Reopen Closed Tab" (0.9.1; ⌘⇧T in the VS Code, Zed and Sublime Text presets; topic editor), "Reload All from Disk". (Before 0.11.1 File also held the web page's "New Tab" and "Open Location…": they are in Web now.)
- Edit: "Undo", "Redo", "Cut", "Copy", "Paste", "Select All" (they act on whatever has the keyboard: a text box, the editor, or a web page), and the submenu "Find": "Find…" (⌘F: find in the file, in the web page, or in the Claude conversation, depending on what is shown), "Replace…", "Find in Files…", "Replace in Files…", "Select Next Occurrence", "Select All Occurrences".
- Git (0.9.1): "Review Changes", "Next Change", "Previous Change", "Annotate with Git Blame", "Show Local History" (topic git). Code also has "Insert Live Template…" and "Surround With…" (topic editor).
- Go and Code (0.8.2): every navigation and code command (topic editor lists them), each with the key of the keymap preset in use; the menu keys follow changes in Settings → Shortcuts at once. A chord (⌘K ⌘S) is not shown beside a menu item (macOS menus show one key).
- Project (0.8.5): "Run Tasks…", "Install Dependencies", "Add Package…", "Remove Package…", "Check for Outdated Packages", "Runtimes…" (topic run: Packages, Runtimes).
- View (0.9.1): (0.11.1) "Zoom In", "Zoom Out", "Actual Size"; the editor's layout and panels, "Split Right", "Split Down", "Move Tab to Other Group", "Close Group", "Hide All Panels (zen)", "Toggle Project Panel" (topic editor: Tabs, places and the split editor).
- Web (0.11.1; before: Reload Page in View, and the History and Bookmarks menus): "New Tab" (⌘T, a new web page tab; opens the Web panel), "Open Location…" (⌘L, the address bar), "Reload Page" (⌘R), "Back" (⌘[), "Forward" (⌘]), "Add Bookmark…" (⌘D); topic web.
- Window (0.11.1): "Minimize" (⌘M), "Zoom"; (0.12.0) "Move Tab to New Window" (⌥⌘⇧N), "Move to Main Window", "Merge All Windows", "Reset Layout"; and the list of Tern's windows (macOS adds it). See "Tabs and panels in windows of their own" below.
- (0.11.1) "Zoom In", "Zoom Out" and "Actual Size" (Find Action; ⌘= ⌘- ⌘0 in the VS Code and Zed presets: Tern's own keys keep ⌘= ⌘- for folding) make the whole window bigger or smaller in steps (80%–160% of Settings → General → Interface size, which shows the result; a toast "Interface size N%"). Settings → General → Theme also has "System" (follows the device's light or dark, as it changes).
- Help (0.11.1): macOS's search of every menu item at the top, "Ask Claude about Tern…" (the Claude panel with "In Tern, how do I " in its box; Claude answers from this manual), "Keyboard Shortcuts…", "What's New in Tern" (the release notes on GitHub).
- Clicking the Dock icon brings the main window back (with the windows of their own).

## Quitting

- The red button of the main window asks "Quit Tern?" (the red button of a window of its own closes only that window and its tabs: see below) (it lists Claude sessions that are working, uncommitted database changes and, 0.11.0, codespaces that keep running on GitHub; Cancel / Quit).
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
- Signed out: "Sign in to Claude Code" / "Claude Code is installed but not signed in, so Claude can't answer yet. Signing in opens your browser." with "Sign in" (`claude auth login`). After an install this is the next card. Not shown for a project that runs with a key or token (Settings → Claude, or its own settings).
- Also "Check again" ("Checking…"), "Instructions" (Claude Code's setup page) and "Not now" (except when not installed). While a fix runs: "Waiting for it to finish in the terminal below…"; Tern rechecks every 3 seconds for up to 10 minutes and says "Claude Code is ready". With no project open the fix cannot run in a terminal tab: "Open a folder first, or run in a terminal: <command>".
- Folder trust: when Claude Code reports that the project folder is not trusted yet, Tern answers Claude Code's own trust question ("Yes, I trust this folder") for it in the background (up to 40 seconds) and says it is trusted only once Claude Code has saved it for this folder (for a git repository: its top folder, which also covers its worktrees). A trusted folder above it (your home folder, say) does not count, as in Claude Code. The home folder itself cannot be trusted for good: "Claude Code trusts the home folder for one session only: open a project's folder". If that fails: "Claude Code did not ask about the folder (it may need you to sign in: run claude in Tern's terminal)". A folder on another Mac is trusted on that Mac.
- Settings → Updates shows the Claude Code version and whether Tern's `/` command list was checked against it.

## Keeping the Mac awake

- The ☕ in the status bar, Tern menu → "Keep Awake (on / off)", or Settings → General → "Keep awake" (0.10.1: was "Keep this Mac awake") (Off / On / "On, screen may sleep"). Uses macOS `caffeinate` tied to Tern: On keeps display and system awake, "On, screen may sleep" lets the display sleep. Ends when Tern quits.
- Status bar shows "Awake"; tooltip "Kept awake while Tern is open. Click to let it sleep." (or "Keep awake while Tern is open" when off). Toasts "Kept awake while Tern is open" / "Keep awake is off".
- While another Mac is connected to this one (remote access), this Mac stays awake by itself (screen may sleep), shown as "Awake · connected". Turning it off then keeps it off until that Mac leaves.

## Tab bars (0.15.0)

Every tab bar works the same (project tabs, file tabs of each editor group, session tabs, terminal tabs, database tabs, page tabs, the tabs of a window of its own), as Chrome's scrolling tab strip and VS Code's "shrink" tabs do:

- A tab is as wide as its title, at most 240 points. When the bar is full the tabs shrink, down to 80 points, their titles cut with "…"; with more tabs the bar scrolls sideways (mouse wheel, trackpad, finger). The tab shown is scrolled into view when it changes (not while a tab is being sorted).
- The bar's end buttons stay at its end, whole, however many tabs are open: "+" (Open Folder… on the project bar, New session and "⎇" New worktree session on the session bar, New Terminal, New SQL console, New Tab on the page bar) and the globe (Machines).
- The full title: pointing at a tab shows it in a tooltip (a file: its path in the project; a project: its name and where it is; a page: its title and address). With a finger, a long press (half a second, without moving) shows the same tooltip under the tab; it goes a moment after the finger lifts.
- Sorting, tearing off and joining work the same in a scrolled bar: the lifted tab stays inside the part of the bar you see.

## Tabs and panels in windows of their own (0.12.0)

All in one Tern, as in Chrome, VS Code and JetBrains: put a tab or a panel in a window of its own, for example the database next to a Claude session on a second monitor. Quitting Tern closes them all; the main window is the one with the project tabs.

- What can go into a window of its own: every tab (a file, a Claude session, a database tab, a web page, a terminal) and every panel of the rail (Databases, Web, Docker, Agents, Review, Debug). A window of its own holds tabs: drop more tabs on its tab bar to put them together (a database and a session side by side in one window).
- How:
  - Drag a tab out of its tab bar (a rail button out of the rail): it becomes a window at once and follows the pointer (carry it to the other monitor); let go anywhere away from a tab bar and it stays there.
  - The window keeps the tab under the pointer exactly where it was taken, on any display (0.13.0: a second display left of, right of or above the main one works as the main one; a tab torn off there stays there).
  - Inside its tab bar a drag reorders, live: the other tabs make room as it moves; a small wobble outside the bar (a little margin) still reorders and never makes a window. Esc during the drag puts it back where it was.
  - (0.14.2) What you see while sorting (as Chrome and Safari): once the drag starts, the tab is lifted (a shadow) and follows the pointer along its bar, kept inside the bar (a rail button moves up and down the rail; the rail's order is fixed, it goes back to its place); the other tabs slide aside to show where it lands; let go, it slides into that place. Every bar does this: project tabs, file tabs, session tabs, terminal tabs, database tabs, page tabs, the rail and the tabs of a window of its own. (Before 0.14.2 the tab did not move with the pointer: it seemed stuck until let go.)
  - (0.14.1) The only tab of a window (a window of its own with one tab, a project window with one project, the main window with one project) is like the window's title bar: dragging it moves the window, smoothly, as macOS moves any window (no new window, nothing left behind); let go over another window's tab bar that can hold it and it joins that bar (the main window is only ever moved, it never joins another). A double-click on the empty part of a window's top bar zooms it, as a title bar does; dragging that empty part moves the window. A window in full screen does not move (as macOS).
  - (0.14.1) Over a tab bar a carried window turns see-through and a line shows where its tab will go; let go there and the tab joins that bar (its window closes). It joins when you let go, not while hovering (Chrome joins while hovering; Tern lets macOS move the window, which keeps the move smooth). Only the window in front under the pointer counts: a bar hidden behind another window takes nothing, and two windows that cross never move together.
  - In full screen (0.13.0): a torn-off tab (and Move Tab to New Window) opens as a normal window over the full-screen window, in its Space (as Chrome and Firefox do), never as a full-screen Space of its own; it can be dragged back onto the bar. Once no Tern window is in full screen it is an ordinary window again (its green button can make it full screen).
  - Over any Tern tab bar during the same drag (its own, the main window's, another window's), the tab goes to that bar at the place shown by a line, when it is let go (0.14.1: once a tab is a window it stays a window until it is let go). A bar only takes tabs it can hold: a whole window's file tabs take files of the project it shows, its session tabs sessions, its database tabs database tabs, its pages pages, its terminal tabs terminals, its rail the panels, its project tabs projects; a window of its own takes any tab or panel (not a project: projects go to project tabs).
  - Right-click a tab (file, database, web page, terminal; a terminal's menu also closes it, the others or all: topic terminal) → "Move Tab to New Window" (a rail button of a panel → "Move to New Window"); a session tab's menu (right-click or its ⋯) has it too. Also Window → "Move Tab to New Window" and its key ⌥⌘⇧N (Find Action too): the tab in use (the terminal or Claude's box when it has the keyboard, else the view in the middle).
- Back: drag the tab onto a tab bar of the main window (a window with one tab: its tab is at its top, so this is like dragging the window itself; dragging by the title bar only moves the window, as macOS does). Or right-click it → "Move to Main Window" (also Window → "Move to Main Window" in that window), or Window → "Merge All Windows" (every tab of every window back in the main window). A window left without tabs closes.
- The red button of a window of its own closes the window and its tabs, as closing each tab would: a file is saved first (a file with an open "which version to keep" question and a console with changes not committed stay, and say why); a session closes; a panel just goes back to the main window's rail. To keep the tabs, bring them back first (Move to Main Window or Merge All Windows).
- In a window of its own everything works as in the main window: ⌘S saves its file, ⌘F finds in it (in a session window: in the conversation), ⌘W closes its tab (the window with its last tab; in a Web or Databases panel window: its page or database tab, as in the main window), Search Everywhere, Settings, questions and messages open in the window in use. Opening something that is in a window of its own (a file from the tree, a session from a notification, Databases from the rail or from Claude) brings that window to the front with it instead of a second copy; a rail button of a panel in a window of its own has a small blue mark.
- What opens from a window of its own: a file opened from a file window (⌘B, a search hit…) joins that window; a page opened from a page window, a database tab from a database window and a terminal from a terminal window too; anything else (a file from a chat window, Review…) opens in the main window.
- One Tern: the windows come to the front together with Tern; ⌘M on the main window minimizes the windows of their own that came from it too (0.14.1: on a project window, the ones that came from it; a project window is a window of its own and goes with nobody; on a window of its own, only that window); clicking the Dock icon brings back the main window and the windows that came from it; ⌘` (macOS' key for the next window) moves between them, except in the Tern classic keys, where ⌘` is "Toggle Claude Panel" (use the Window menu's list there). A panel in a window of its own (Databases, Web, Review, Debug) shows the project the window it came from shows (the main window's, or a project window's). Tern counts as "in front" (for notifications) while any of its windows is.
- A window of its own has a ⋯ on its shown tab (the same menu as a right-click, by a tap). Its tabs scroll sideways when many.
- Remembered: each window's display, place, size and tabs, and the main window's place too, are kept (`mainWindow`, `windows` in the state file) and opened again at the next start. A display that is gone: the window opens on the main display, inside it. Terminals and database consoles come back with their windows; a window whose tabs are not ready yet (a session of another machine) waits up to 20 seconds; a tab that is gone (a closed session) is left out, and a window with none left is not opened.
- Window → "Reset Layout": every tab back in the main window, the main window back to 1440×900 in the middle of its display, and the panels to their first sizes.
- Off switch: Settings → General → "Drag tabs out to new windows" (On by default). Off: a tab dragged out of its bar stays in it (the menus still move tabs).
- Not offered (on purpose): docking anywhere (free docking), named layouts, the file tree or the rail in a window of their own. A web page moves to its window live (it does not load again).
- Claude's tools: tern_view lists the windows of their own and what each holds (`windows`; 0.13.0: a project window as "project window [project …]"); tern_open and db_show / web_open of something in a window of its own bring that window to the front. A project Claude opens (tern_remote open, a folder) opens in the window in use as a new project tab, without asking where and without closing anything.

## Project windows (0.13.0)

A project can have a whole window of its own in the same Tern, as in JetBrains IDEs (a window per project) and Chrome
(a tab dragged out becomes a window): its own project tabs, rail, file tree, editor, terminal, Claude panel and status
line. Menus and keys act on the window in front.

- How:
  - Drag a project tab out of the project tabs (top left): it becomes a project window at once and follows the pointer; let go anywhere away from a tab bar and it stays there. Inside the project tabs a drag only reorders them. Over another window's project tabs (the main window's or another project window's) it joins them, at the place shown. (0.14.1) A window's only project tab moves that window instead (see above): the main window is never left empty.
  - A project tab's menu (right-click, or the ⋯ on the shown project tab, by a tap) → "Move to New Window" (when the window has more than one project); in a project window also "Move to Main Window" (and Window → "Move to Main Window": its shown project goes back).
  - File → "New Window": an empty project window (its welcome screen), a separate window cascaded from the window in use at its size (0.14.1: from a full-screen window it opens full screen in a Space of its own, never glued over the other); a folder opened there (+, ⌘O, Open Recent) opens in it.
  - Opening a folder (+, File → Open Folder…, Open Recent, Switch Project, the welcome screen, a machine's folders) when the window in use already shows a project asks "Open “name”: Where should it open?" with **This Tab**, **New Tab** and Cancel (0.14.2; it was This Window / New Window); "Remember my choice" keeps the answer. Settings → General → "Open projects in": Ask (default) / This tab / New tab. A window without a project opens it there without asking. A separate window for a project: drag its tab out of the project tabs, or File → "New Window" (then open the folder there).
    - **This Tab** (0.14.1's This Window): the project the window shows closes (as closing it does: its files are saved first) and the new project takes its place, at the same tab position; the window's other project tabs stay. Unsaved files are saved, as closing a tab does (Tern never asks Save / Don't Save: it saves). Work going on is asked about first, in a card "Close “<name>”?" with what goes on ("Claude is working in “<session>”.", "A console has changes not committed.", "“<task>” is still running.") and "It stops if you close.": **Close Project** stops it (Claude's process, the console's changes rolled back, the task) and goes on with the opening; **Cancel** leaves everything as it was. A file of another machine that changed there keeps the project open until you choose which version to keep (toast "<name> stays open: a file there needs you"). The project tab's ✕, "Close project" and a project window's red button do the same.
    - **New Tab** (0.14.2): the project is added as a project tab of the same window, after the others, and shown; nothing closes, no window is made (as opening a project always did before 0.13.0). In a project window it is a tab of that window.
    - A choice remembered by an earlier Tern reads as it means now: 0.14.1's "This window" is This Tab, 0.14.1's "New window" is New Tab, 0.13's "This window" (it added a tab) is New Tab.
    - A project Claude opens (tern_remote open, a folder), the `tern` command opens or a folder dropped on Tern is a New Tab of the window in use: nothing of yours closes and nothing is asked, whatever "Open projects in" says.
    - A project moved to a window of its own (its menu's "Move to New Window") opens like File → New Window; a project tab torn off by a drag in full screen stays over the full-screen window while it follows the pointer, as every torn-off tab.
  - A project that is already open in a window is never opened twice: that window shows it and comes to the front (also from Switch Project and Next / Previous Project, which go through the projects of the window in use).
- In a project window everything works as in the main window, on its own projects: ⌘W closes its tab, ⌘S saves its file, Search Everywhere, Settings, questions and messages open there; its tabs and panels tear off into windows of their own as in the main window (each remembers the window it came from: a panel torn out of a project window shows that window's project; when that window closes, it belongs to the main window).
- The red button of a project window closes its projects (each file is saved as closing its tab would; a file with an open question keeps its project open and says why) and the window. Quit closes every window. (0.14.1) A project tab's ✕ and its menu's "Close project" close it the same way (before, they left an unsaved file unsaved).
- Window → "Merge All Windows" puts every project and tab back into the main window.
- Switching windows: macOS lists every Tern window by its project's name in the Window menu (minimized ones too) and ⌘` moves between them (in Tern classic ⌘` stays "Toggle Claude Panel": use the Window menu there).
- Remembered: project windows come back after a restart with their projects, the project they showed, their place and display (`windows` in the state file, `"full": true`); the main window leaves their projects out.
- Limits: each project is in one window at a time; the second Tern below has its own projects and sessions, a project window shares everything with the main window (sessions, settings, connections).

## A second Tern (New Tern Instance)

- File → "New Tern Instance" (until 0.13.0 this was File → New Window) starts Tern a second time (a separate process numbered 2, 3…; toast "Tern N is opening: open a project there"). Its title bar shows "Window N".
- Each instance has its own projects, sessions and layout (`~/.tern/native/state-N.json`); a new one starts with the first one's settings.
- Remote access serving and automatic updates are done by the first instance only; other instances can still connect to other machines.

## First start: importing the earlier Tern

When Tern starts for the first time (no state file), it imports the data of the earlier web-view version of Tern if present: projects with their tabs, active file, expanded folders and Claude sessions (messages included; sessions that were working come back idle), settings, layout and tree visibility. Only window 1 imports. A new install with nothing to import gets the VS Code keymap preset and the card "Where do you come from?" (topic settings, Shortcuts); one that imported the earlier Tern keeps Tern classic.
If the state file ever cannot be read, it is kept as `state.unreadable-<time>.json` and a toast says "Your saved sessions could not be read. The file was kept: <path>" (every window's own file, (0.18.1) for 20 seconds).

## Saved conversations: when something is wrong (0.18.1)

- A damaged `state.chats.db` is kept as `state.unreadable-<time>.chats.db` and a new one is made. A conversation is shown whole or not at all, never cut: one that could not be read comes back from Claude Code's own transcript (on the machine where it ran). Toast: "Some chats could not be read; Claude's history brings them back. The file was kept: <path>".
- The database cannot be opened just now (another program has it locked for more than 5 seconds, a disk error): it stays as it is, the messages go into `state.json` meanwhile, and the next start puts them together. Toast: "The saved chats cannot be opened now (…). They are safe: start Tern again to retry".
- Tern started twice with the same number: the second takes the next free one, with its own projects ("Tern is already running: this window has its own projects"). One started while another is still quitting waits for it (up to a minute; after half a second a small window says "Waiting for Tern to close…", its close button gives up) and opens with the same projects; after that the toast is "The Tern before this one has not ended yet. Quit and open Tern again for your projects".
- After a newer Tern was used: a message this version does not know shows as the line "A newer Tern shows this message"; it is kept for the newer one, also when the conversation is read again from Claude's transcript.
- **Back to Tern 0.18.0 or older:** those keep conversations inside `state.json`, so chats look empty there. Quit Tern, rename `~/.tern/native/state.json` to something else and `state.before-0.18.1.json` (the state as it was at the update, kept once) to `state.json`, then open the older Tern. What was said since is in Claude Code's transcripts: `/resume` shows it.
- Updating again after that: what the older Tern wrote is shown. Messages that were only in the database (and conversations of sessions the older Tern closed) are kept in `state.older-chats-<time>.json`. A session closed in this version is not copied there, and closing one takes it out of that file (an empty one is removed); Claude Code's own transcript stays, and so does `state.before-0.18.1.json`, which was made once at the update and still has the chats closed since: delete it when you will not go back.

- A damaged `databases.json` (the saved database connections) is kept as `databases.unreadable-<time>.json` and never written over: the first change says where it is, and the next one starts a new file.

## Files Tern keeps

- `~/.tern/native/state.json`: projects, sessions, settings, layout (`state-N.json` for other windows; `instance-N.pid`). (0.18.1) The conversations are beside it in `state.chats.db` (only what changed is written; `-wal` and `-shm` belong to it), `state.lock` is held by the Tern that uses them. Only this person can read these files (mode 600).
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
