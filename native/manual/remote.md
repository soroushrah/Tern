# Remote projects (another Mac, or a Tern Server)

A Linux server or a Mac without Tern's window runs Tern Server (topic server): you pair it once with its pairing string (Connect to a machine…), then everything below works the same for it.

A remote project is a folder on another Mac that runs Tern, opened in this Tern. Tern connects Tern-to-Tern (no SSH) by the other Mac's permanent ID, end-to-end encrypted. Everything of that project runs on the other Mac: files, git, Claude sessions, terminals, builds, language servers, search, its databases and Docker; this Mac shows it and keeps working while the link is away. Claude's Tern tools (web_*, tern_*) still reach the window of the Mac the user sits at, and files can be copied or moved between the two Macs from the file tree. Terms: the host ("the other Mac", the one being worked on) and the guest ("this Mac", the one you sit at).

## IDs and addresses

- Each Tern makes a key pair on first use; "Your ID" is its public half: 64 hex characters. It never changes unless "New ID…" is used. Only the Mac holding the secret key can answer for an ID.
- Short form in the UI: first 6 characters + "…" + last 4.
- Remote paths are written `tern://<ID><path on that Mac>`, e.g. `tern://a1b2…/Users/me/code/shop`. Remote projects are saved like local ones.
- A second Tern window (instance 2, 3…) has an ID of its own for connecting out; only the first window serves remote access.

## Allowing access to this Mac (host side)

Settings → "Sharing" (0.10.1: was "Sharing"; 0.10.0: was "Remote access"; Claude can open it with tern_open view "settings:remote"):
- "Your ID": the full ID, "Copy" (flash "ID copied"), "New ID…" (asks inline "Keep it" / red "Make a new ID"; then disconnects every guest and link, makes a new key, clears the "Allowed" list, keeps the password; flash "New ID made: the old one no longer works").
- "Let others in": "On" / "Off". On: other machines can connect with the ID and the same-network finder answers. Off: every connected guest is disconnected at once and new connections are refused. It comes back on at start-up if it was on.
- "Password": "New password" + "Set" / "Change" (at least 6 characters, else "Use at least 6 characters"), "Remove". With a password, a device that has the ID and the password comes in without a question and is remembered ("The ID and the password let a device in."). Without one: "None: you are asked each time."
- "Reach other networks": "On" / "Off" (default On). On: n0's free service finds the other machine by its ID and relays the encrypted connection until the two connect directly; n0 sees which machines are online, never the content. Off: only machines on the same network can be reached and Tern never contacts n0. The row says "Applies when Tern restarts." after a change.
- "Allowed": each trusted device or machine with "ID <short>" and "· connected now", and "Remove" (removes trust and disconnects it now; flash "Removed: it must be let in again"). "None yet" when empty.
- In a second Tern window the section only says that remote access is served by the first window.

## Letting a Mac in

Order of checks for each incoming connection:
1. Same protocol version, else denied: "The other machine has a different Tern (protocol V, here 1). Update both to the same version."
2. A Mac already let in: in at once.
3. A password was given and this Mac has one: right → in, and remembered; wrong → "Wrong password." The host gets a notification "<name> tried a wrong password". After 5 wrong tries (counted across all Macs) the password stops working for 15 minutes, then 30, 60… doubling up to 16 hours; only a right password or setting / removing the password resets it. Macs already let in still get in during the lock. Denial while locked: "Too many wrong passwords: the password works again in N min. You can connect without it and be let in there."
4. Otherwise the host is asked: notification "<name> wants to connect", Tern comes to the front, amber card "<name> wants to connect" ("ID … · If you allow it, it can open and change your files and run Claude here, now and later (until you remove it in Settings → Sharing).") with "Deny" / "Allow". Allow = trusted for good. Deny: "Not allowed there." No answer in 2 minutes: the guest is told "Nobody clicked Allow there within 2 minutes. Try again, or connect with its password." Only one question at a time; another Mac knocking meanwhile is told to try again in a moment.
- Host flashes "<name> connected" / "<name> disconnected". Status bar chip while guests are connected: "<name> connected" (or "+N") with "Disconnect" (removes its trust and closes it; it must be let in again; acts on the first guest listed).
- Keep awake: if the Mac's keep-awake setting is off, a guest joining keeps the Mac awake (screen may sleep) until the last guest leaves; the status bar shows ☕ "Awake · connected". Clicking ☕ (or Tern menu "Keep Awake") turns that off until all guests leave.

## Connecting to a Mac (guest side)

- Globe button in the project tab bar (tooltip "Machines"). With no known machine it opens the dialog "Connect to a machine". Otherwise (0.13.0) it opens the one list of machines, "MACHINES":
  - each machine with a dot (green connected, amber connecting / waiting, red not let in, grey not connected), its name, and "short ID (or "server", "codespace · …") · connected · direct, same network, 12 ms", "connecting…", "waiting to be let in", "not let in: tap to connect" (with the reason) or "not connected · tap to connect";
  - next to a connected (or connecting) machine an eject-style "⏏ Disconnect"; next to one not connected "✕" (Forget this machine);
  - under a connected machine: "Open Folder…" (the Open Folder dialog on it), "Terminal" (a shell in its home folder: with the active project's terminals, or below the welcome screen when no project is open), "Docker" (the Docker view on that machine's place, also with no project open), and a server's "Browser on/off", a codespace's "Start again" and "Stop";
  - under each machine, its own recent projects (up to 4; dimmed "offline" while it is not connected; a tap opens, connecting first; ✕ removes it from Recent);
  - a tap on a machine: connected → Open Folder… on it; not connected → it connects right there (no dialog, no folder forced; a codespace, or a machine that did not let you in, opens the Connect dialog instead);
  - at the bottom "+ Connect to a Machine…" (the dialog "Connect to a machine": the ID or a server's pairing string, and a password or pairing code) and "Machine Settings…" (Settings → My machines: names, keys, who is allowed; setup only).
  Its status comes from the links Tern already has; nothing is tested while the menu draws.
- (0.10.0) The Connect dialog has three tabs: "Has Tern" (a Mac with Tern, or a Tern Server: its ID or pairing string; Tern's own connection, no SSH), "Install Tern on a server" (SSH is used once, to install Tern Server; then Tern connects on its own), "GitHub codespace".
- Dialog "Connect to a machine": the ID ("An ID, or a server's pairing string (tern-pair:…)") and "Password (only if it has one)", then "Connect". Errors: "Paste its ID first", "That is this device's own ID…", "That is not a Tern ID (64 letters and digits…)".
- While asked: "Waiting to be let in: someone there must click Allow." If a password was typed but the other Mac has none, the password is not used and the text says so.
- Once in (0.13.0): "Connected to <host name>" over that machine's folders: starts in its home folder, subfolders only (hidden ones left out), "↑ Up", then "Open This Folder" adds it as a project, or "Done" (or Esc) closes the dialog and leaves the machine connected with no folder forced ("It stays connected: open a folder now or later (Machines)."). "Copy my Claude setup" copies settings, CLAUDE.md, agents and skills there (never the login).
- (0.13.0) Open Folder… (title-bar "+", File → Open Folder…, the welcome screen, Switch Project's last row, the globe's "Open Folder…"): with no machine connected it is the macOS folder panel, as before. With a machine connected it is the dialog "Open Folder" with "Where" (a dropdown: "This device" and each connected machine; the active project's machine first, else This device) above that place's folders, "↑ Up", "Cancel" and "Open This Folder"; for This device also "Choose in Finder…" (the macOS panel). Opening on a machine takes the same clicks as here.
- Known Macs are kept in this Mac's state.json (`remoteMacs`), newest first.

## Finding the other Mac and the connection path

- Same network first: a UDP broadcast on port 47491 asking for that ID (IPv4; not Bonjour); only the Mac with that ID answers, and only while its remote access is on. Then a direct connection (6 s).
- Otherwise through n0 (discovery and relays), up to 30 s: "The other machine did not answer. Is it on, with Tern open and remote access allowed?". With n0 off and the Mac not on this network: "Not found on this network. n0's servers are off (Settings → Sharing), so only machines on the same network can be reached."
- Path shown: "direct, same network", "direct", or "through a relay", with the round-trip time; it updates as the path changes.

## Connection states

- Project tab globe: green online, amber waiting / reconnecting, red denied, grey connecting; its tooltip says "Connected to <host> · <path>", "Waiting to be let in", "Reconnecting… <reason>"…
- Banner above a project that is not online: waiting ("Waiting for someone there to click Allow…"), "Connecting…", offline ("Not connected, trying again by itself: <reason>. Keep working: saves and messages wait and are sent when it is back." + "Try again"), denied (the reason + "Try again" + "Use password…"), after Disconnect ("Disconnected. Claude and terminals keep running there until you connect again." + "Connect"). " · N saved file(s) waiting" is added while saves wait.
- One link per remote Mac, shared by all its projects. It reconnects by itself after 1, 2, 4, 8, 15, then every 30 s; "Try again" skips the wait. A denial stops retrying until you connect again (no pile of questions on the other Mac).
- Disconnect (globe menu, "⏏ Disconnect"): flash "Disconnected: Claude and terminals keep running there until you connect again"; nothing reconnects by itself (also not at the next start); projects stay.
- **Closing a project** of another machine (0.18.1): everything there goes on, as with no device connected, and nothing of it is asked about: its terminals and Run tasks, Claude (also while it works), a debug session. When the project is opened again they are there: the terminals' tabs, and the conversations as they went on. Asked about is only what would be lost: database changes not committed, and a file whose save waits because the machine is away ("Not saved there yet": it is written when the machine is back, also with the project closed, but is lost if Tern quits before that; quitting asks about it too). Files are saved first; one that changed there too, or that the machine could not write, keeps the project open until you choose. To stop something there, stop it or close its tab before the project.
- (0.13.0) A machine stays connected until Disconnect: closing its last project keeps the link, and a machine left connected is connected again at the next start (`remoteMacs[].linked` in state.json). So its Docker, a database "Through <machine>" and a project's network "Through <machine>" keep working with no project of it open. (Before 0.13.0 closing the last project of a machine dropped its link.)
- Files changed on the other Mac (by its user, a terminal, git, Claude) show in the tree here within about 2 seconds while Tern is in front, and files changed from here show in that Mac's own Tern window (each side's Tern watches the folder; topic files). An older Tern there: the tree is read again when Tern comes to the front or with Reload All from Disk (⌥⌘Y).
- On reconnect: waiting saves are written, the project refreshes, and every Claude session, terminal and program asks for the output it missed. A session the other Mac no longer has ends.
- Update banner when the other Mac's Tern is older: "<host> has Tern X (here Y). Update it from here: …" + "Update it"; the other Mac updates when its Claude is done and reconnects. A development build there cannot update itself.

## What runs where

- Files: read (text of any size; over 20 MB read only and only the part in view, see "Large files" in the editor topic; "Binary or non-UTF-8 file"), write, new file / folder, rename, move, Trash (the other Mac's Trash; ⌘Z in the tree puts back), "Move to…". Saves made while the link is away are kept (newest text per file, in memory only: lost if Tern quits) and written when it is back.
- Git: status, diffs, Review actions, commit, the editor's change bars, staging one change, blame (0.9.1), all on the other Mac (the editor's text goes there once, then only the edits since; only the changes and names come back). Local History and the project's snippets are kept and read there too.
- Claude: sessions run that Mac's `claude` in the remote folder and keep running when the guest leaves; up to 50,000 events per session are kept for a returning guest. History, rewind, checkpoints, the project's / commands and the @ file list come from there. Chat `!command` runs there.
- Terminals and Run tasks: login shell on the other Mac with its PATH, JDK and Android SDK, and the project's runtimes chosen there; they keep running while away and replay their output.
- Packages and runtimes (0.8.5): the package managers, whether the packages folder is missing or out of date (the "Install dependencies" bar), the runtimes with their versions (Settings → Runtimes) and their fixes are all read on the other machine; Install dependencies, Add / Remove package, Check for outdated packages and "Install JDK 21"-style fixes run in a terminal tab there (Homebrew only if it is installed there; otherwise the download page opens on this device). A runtime chosen for the project is a path on that machine and is kept there (`~/.tern/native/runtimes.json`), so its own tabs and Claude's runs use it with no device connected. A project's JDK / Android SDK path kept here by an older Tern moves there the first time its Runtimes are read.
- Language helpers (0.8.4): looked for, set up (into that machine's `~/.tern/servers`, with its runtimes, steps shown here) and run there; their memory is read there (the helpers' menu); Laravel LSP joins Intelephense when that project has `artisan`. (0.18.2) Which helper is used for PHP and Python, which folder each works in, and the Undo of a rename or move are that machine's too. File Structure, the breadcrumbs' symbols, ⌘-click without a server (Composer's PSR-4 / class map, JS / TS imports, Python imports) and Find Usages' text matches are computed there too; this Mac only sends the question (with an unsaved file's text) and shows the answer.
- Language servers, Search Everywhere (the file list, kept up to date there, the symbols and the ranking: only the top 50 rows come to this Mac), Find / Replace in Files (run there, read page by page while it works): on the other Mac. When it cannot answer, the popup shows the error instead of "No results". An older Tern there: Search Everywhere gets its whole lists once (ranked here) and Find in Files is plain text only (said in the popup); Replace in Files needs Tern updated there.
  The language server there is told about files changed on that machine's disk by that machine (Claude, git, a
  terminal there; no device needs to be connected). Rename edits files that are not open there, Reformat Code runs the
  formatter there (set up there the first time, never on this device), ⌘B / ⌘-click without a server finds the
  definitions there, and a jump into a file not open yet lands on its line when the file arrives (topic editor).
- Databases: connections kept and opened on the other Mac unless set to "Connect from: this device" (see the databases topic). Docker: the other Mac appears as a place (see docker). Web panel: pages load through the other Mac (see web).
- Saves never overwrite work done there meanwhile (0.6.0): each save says which version of the file it was based on (the text an editor here last showed). If the file changed on the other machine since (Claude, a terminal or someone else), was removed there, or is no longer text, nothing is written: a toast says "<file> changed on the other machine since you last saw it: nothing was overwritten. Choose which version to keep." and the editor shows a bar "This file changed on the other machine since you last saw it. Your save did not overwrite it." with "Load Their Version" (their text replaces the editor's; "Could not load their version: …" when it cannot be read), "Keep Mine" (writes yours over it) and "Discard Mine" (your edits go; the editor shows their text again). Until the user chooses, the editor keeps the user's text as unsaved edits, background reloads leave it alone, ⌘S says "Choose which version to keep first: Load Their Version, Keep Mine or Discard Mine" and sends nothing, and ⌘W does not close the tab (same words). A refused save of a file with no open tab opens it with the user's text and the bar, in its own project (0.18.1: it became a tab of the project that was shown); when that project is closed, a message says so at once, quitting asks, and the text is there when the project is opened again; if the file is not on the other machine any more, the editor opens with the user's text anyway ("<file> is not on the other machine any more (…): your text is kept here; Keep Mine puts it back"). Only a lost link makes a save wait; an error of the other machine (its disk, permissions, a timeout with the link up) is said ("Not saved on the other machine (<file>): …") and the editor stays unsaved. A save made while the other machine was away waits with the version it was based on (also when its tab is closed meanwhile) and is checked when the machine is back; a newer save of the same file always replaces a waiting one. When the link drops after the other machine wrote a save but before its answer came, Tern knows that save as its own (no question). ⌘S on a file of another machine says "Saving on the other machine…"; it counts as saved (no amber dot) when that machine wrote it. When another writer here (e.g. /export) writes a file that is open with no unsaved edits, the editor shows what was written; with unsaved edits, the bar asks which version to keep. An undo made while a save is on its way stays undone. Quitting Tern with saves not yet written there says "N files are not saved on the other machine yet: they are lost if you quit now." on the quit card, and ⌘Q asks the same question first. A file of another machine counts as saved (no amber dot) only when that machine has written it; one save per file is on its way at a time (a newer one waits and goes after it, based on what the first wrote), so quick saves while typing never conflict with each other. The other machine checks and writes each file as one step (a lock per file, which reads wait for too, so a read never sees it half written); it writes the file in place (links, permissions and Finder tags stay). A Tern older than 0.6.0 on the other machine writes without checking.
- Different Tern versions on the two machines (0.6.0): each side says what it can do when it connects; a request the other side does not know is answered "Tern on the other machine does not know "<request>" (update both to the same version)" and the connection stays up (before 0.6.0 such a request dropped the connection); messages it does not know are skipped, also while connecting.
- Protection before a Mac is let in (0.6.0): it has 10 seconds to say who it is and prove its password, its messages may be at most 16 KB, and at most 8 Macs may knock at once ("Busy with other connections. Try again in a moment.").
- Output kept for a Mac that is away: per Claude session or terminal at most 50,000 events and 16 MB (the newest), per language server 2 MB; ended sessions, terminals and language servers are forgotten a day after they ended (checked when a new one starts).
- Claude's Tern tools in a session on the other Mac run that Mac's own Tern program (wherever it is installed).
- Request limits: each request 30 s ("The other machine did not answer in time"); while offline, file and git requests wait up to 20 s for the link, terminal requests 60 s, Claude messages up to 15 minutes (in order). Messages are at most 32 MiB.
- A feature the other Mac's Tern does not know: Tern on the other Mac does not know "X" (update both Macs to the same version).

## Claude in a remote project

- Claude runs on the other Mac, in the project folder there: Bash, file edits and builds act on that Mac.
- Tern's window tools (web_*, tern_view, tern_open, tern_run, tern_terminal, tern_tasks, tern_files, tern_action, tern_help) go back over the link (with no window showing the session, the machine answers tern_run, tern_terminal, tern_tasks, tern_files, tern_sessions and tern_help itself: "Work with no window" below) to one Tern window showing the session (the device that wrote into it last, else the newest), so a command runs once, so web_open, web_read, web_console, tern_view, tern_run etc. work as in a local project. Time limit 30 s (tern_run up to its wait + 30 s); if no window shows the session: "No Tern window shows this session now (the user's laptop is closed or Tern is quit)." at once; if the window does not answer in time: "No Tern window showing this session answered (is one open and connected?)".

## Work with no window (0.6.4)

- When no Tern window shows a session on the other machine (the laptop is closed, Tern is quit, or no device has the
  project open), Claude keeps working there and the machine answers Tern's tools itself:
  - `tern_run` runs the command or Run task in a terminal tab of the machine and waits for it as usual (exit code and
    last lines). The tab shows in every device's Terminal panel when it opens the project, with all its output and
    how it ended (running ones go on live). Closing it on a device closes it for every device. The machine keeps its
    30 latest tabs.
  - `tern_terminal` lists and reads those tabs (the devices' own tabs are not there while no window is open).
  - `tern_tasks` lists the project's Run tasks as found on the machine (its own JDK and SDKs).
  - `tern_packages` and `tern_runtimes` list and run there too (an install in a tab of the machine, like tern_run).
  - `tern_files` moves, renames and trashes files of the project there (the Trash of the machine; on Linux the
    freedesktop Trash).
  - `tern_help` answers from the manual.
  - If the window Claude asked goes away before it answers (the lid closes), the machine notices (about 35 s for a
    laptop that went to sleep; at once for one that quit) and answers tern_help, tern_tasks, tern_terminal and
    tern_sessions itself; for the others (tern_run, tern_files…) it answers at once that the window may have started
    them, so nothing runs twice.
  - `tern_sessions` lists the project's sessions on the machine (working, free, waiting for the user, not running);
    team tasks and the Inbox are not there until 0.6.5.
  - Every other window tool (web_*, tern_view, tern_open, tern_action…) answers at once that no window shows the
    session, instead of waiting 30 s.
- Limits: the machine's tabs live in its memory (a restart of the server ends them); a tab shows the newest 16 MB of
  its output; at most 30 tabs run at once. Claude still asks before commands and edits it is not allowed to make by
  itself (Settings of the session's permission mode, or `/permissions`); with the laptop closed such a question waits
  for a device, so for "send and close the lid" pick Auto-edit / Auto or allow the project's commands first.
- Typing into a tab of the machine reaches it (⌃C stops what runs); closing it ends everything it started.
- Database and Docker actions the user set to Auto are approved by the machine itself, by its rules (the connections
  and Docker setting kept there), once, whether or not a window shows the session; no device is asked or notified. Other questions wait for a device (they show on the first one that opens the project).
- `/config`, `/permissions`, `/hooks` and `/memory` in a project on another machine read and write that machine's
  Claude settings (its home folder's `~/.claude/settings.json`, `~/.claude/CLAUDE.md`, and the project's files there),
  since Claude runs there. A screen shows "Reading it from the other machine…" for a moment the first time.

## Claude account on other machines (0.6.5; keys, a default and a choice per server in 0.7.5)

Which Claude account sessions on a Tern Server use (Claude always runs on the server; this only decides whose account
pays). Settings → Remote → **Claude account on other machines**:
- **Your keys**: add a Claude API key (from console.anthropic.com) with a name ("Personal", a client's name): name,
  key (Paste), **Add**. Each line says which servers use it, with **Remove**. Kept in this Mac's Keychain, never shown
  again. The one key of before 0.7.5 became "My key", the default, so nothing changed for anyone.
- **Default for servers**: **Off** (servers use their own account: the server's Claude sign-in, or a company key its
  owner set with `tern-server key set`) or one of your keys. The first key you add becomes the default.
- **Each server** (every Tern Server you connected to) has three choices: **As the default (…)**, **Off**, or one of
  your keys. So the default can be on while one server is off, the default off while one server uses a key, and each
  server can use a different key. Changing the default moves the servers set to "As the default"; the others keep
  their choice. A removed key's servers go back to the default.
- On a server you share but do not own, **Off** is offered only when its owner set a company key (the owner's sign-in
  is one person's account and is never shared); without one, choose a key.
- A server gets only the key chosen for it, with its name, when this device connects (and at once after a change, if
  connected), and keeps it in memory only: after the server restarts, sessions that need it wait until a device of
  yours connects again. A change applies when a session's Claude starts next (a new session, or the next message after
  it was ended). When sessions you started on a connected server are running on the account used before, Settings
  asks "<server> has N running sessions on the account used before. Restart them on <the new account>?" (what they
  are doing now stops, subagents too; the conversations stay and your next message starts them on the new account)
  with **Not now** and **Restart them**.
- Each session says whose account it runs on in the session list: "Mac's key (Work client)", "the company key", or
  "the server's login".

## GitHub codespaces (0.7.3; every device, Delete, Forget and the stop notice in 0.7.4)

Work on a GitHub repository with nothing of it on this device: Tern Server runs inside a GitHub codespace (a Linux
machine in GitHub's cloud, with sudo, Docker, git and Node), and files, terminals, Claude, the web panel and the
databases panel work there. Nothing to install on the device (no `gh`): the same on a Mac and, later, a tablet.

- Reach it: the globe → Connect to a machine… → **Work in a GitHub codespace…**.
- **Sign in with GitHub** (once per device, as GitHub's own CLI does it): Tern copies a short code and opens GitHub's
  page in the browser (where you are signed in to GitHub already); type the code there and press Authorize. A card in
  Tern shows the code with **Copy**, **Open GitHub's page again** and **Cancel**, and closes by itself when GitHub says
  yes. Tern asks GitHub for `codespace` and `repo` access (`repo` reaches every repository your account can, with no
  end date, as GitHub's CLI); the token stays in this device's keychain and goes only to GitHub. **Sign out** (next to
  the account's name) forgets it on this device and says, with **Open on GitHub** and **Copy**, where to take Tern's
  access away on every device: github.com/settings/applications. If GitHub stops accepting it (taken away there), Tern forgets it and shows Sign in
  with GitHub again.
- The list shows your codespaces (running ones with a green dot, Stop and Connect; every one has **Delete**). One made
  without Tern's setup says "made without Tern's setup" and has no Connect (Tern cannot reach a codespace with no Tern
  Server in it).
- **Delete** (0.7.4) asks first: "Delete <name> (<repository>, <branch>)? Its files and anything not pushed to GitHub
  are gone for good, Claude's sessions there too. GitHub stops billing its storage." (with "It has work that is not
  pushed to GitHub." first when GitHub says so) and **Cancel** / **Delete**. It also leaves the globe's menu. One
  deleted elsewhere already counts as deleted; codespaces deleted on github.com leave the globe's menu when the list
  is read (not one that is connected, and not one of another GitHub account).
- **New codespace**: type owner/repository (and a branch, or its default), **Next…**, pick a size, then **Create and
  connect** (GitHub bills its hours and storage; the dialog says so before). One at a time per repository.
- The first time for a repository (or a branch without it) Tern asks **Set <repo> up for Tern?**: it adds one file,
  `.devcontainer/tern/devcontainer.json` (a commit on that branch, or the default branch; marked `[skip ci]`). It keeps
  the repository's own dev container settings (image, Dockerfile, compose files, features, commands; their paths still
  point at the same files) or uses GitHub's own default image, and adds a start command: Claude Code from Anthropic's
  installer (claude.ai/install.sh) when it is missing, and Tern Server (installed or updated; if the download fails,
  the one installed before starts). Every codespace made from it then starts Tern Server by itself. Codespaces made
  before stay as they are. A protected branch refuses the commit: Tern says so; type another branch.
- No pairing code: Tern makes a seed for the repository on this device (kept in its keychain) and gives it, with this
  device's ID, to GitHub as encrypted Codespaces secrets (`TERN_SEED_…`, `TERN_TRUST_…`; only your own codespaces of
  that repository get them). Each codespace's Tern Server makes its own ID from the seed and its name at its first
  start and keeps it (two codespaces of one repository are two machines). Tern keeps each codespace's ID on GitHub in
  the name of one more secret of your account (`TERN_ID_…`, given to no repository), so any device signed in to your
  GitHub account finds it: written when Tern makes the codespace, and again once its Tern Server lets a device in
  (an ID is never published on a guess). A device keeps the ID it reached a codespace by, and an ID that appears on
  GitHub later never replaces it (as ssh keeps a known host's key). The device is the server's owner. A new codespace takes a minute or two the first time; a
  stopped one starts in about a minute.
- **Every device of yours** (0.7.4; a second Mac, later a tablet), signed in to the same GitHub account: Connect just
  works. Tern reads the codespace's ID on GitHub and adds only this device's own secret (`TERN_TRUST_<code>_<this
  device's name>`); nothing changes for your other devices. A codespace that runs learns which devices it lets in only when it starts, so for a device new to it
  Tern asks **Start <name> again for this device?** (Claude sessions and terminals there stop; its files are kept)
  with **Not now** and **Start it again**. A new codespace made from the second device works on the first one too
  (it writes a new seed for the codespaces made from then on; those made before keep their key). A codespace an older
  Tern made has no ID on GitHub until a device with 0.7.4 connects to it once (through Connect or the globe's menu):
  until then another device is told so, and to make a new one if that device is gone. A codespace made by 0.7.3 that a
  device already reached keeps its key at its first start with 0.7.4, whatever seed another device wrote since. An ID
  Tern only worked out (from this device's seed) counts as known only after the codespace let this device in under it;
  when GitHub's list of IDs cannot be read and none is known here, Connect says so instead of guessing.
- **When Tern Server does not answer** (0.7.4): the codespace runs on GitHub but connecting gets no answer for two
  minutes: the dialog says so, where its creation log is (github.com/codespaces → its … menu → View creation log;
  **Open on GitHub**) and offers **Start it again**. If the codespace refused this device, the dialog says so at once
  and offers Start it again (that lets it in).
- **Devices that can open your codespaces…** (0.7.4; at the bottom of the codespaces part): each Tern you connected
  with ("This device", "<its name> · <code> · added <date>"). A device you lost or gave away is still signed in to
  GitHub, and its next Connect would let it in again: first revoke Tern on GitHub (**Open GitHub's page**:
  github.com/settings/applications; every device then signs in again), then **Forget** it (asked first): its secret
  goes, and your codespaces no longer let it in once they start again (Tern Server drops the devices GitHub no longer
  names; at its first start with 0.7.4 that is every owner GitHub does not name, also those 0.7.3 let in). A device
  taken out on the server itself (`tern-server remove`) stays out until it is paired by hand.
- A company's repositories: if its organization has not allowed Tern, Tern says so and where an owner approves it
  (github.com/settings/connections/applications/…); an organization with single sign-on needs Tern authorized there.
- (0.11.0) A running codespace's row in the globe's menu says how long it has run ("codespace · up 1 h 20 min · GitHub
  stops it at 14:05", counted from when this device saw it running) and has **Stop** (red): "Stop <name>?" / "What
  runs there stops; its files are kept." with Cancel and Stop. Stop disconnects and stops it on GitHub (its hours stop).
- (0.11.0) **Start again** (a switch on the codespace's row in the globe's menu; off by default): when GitHub stops it
  (its idle time, or its 12-hour limit) while this device still needs it (a project of it is open, or a project's
  network goes through it), Tern starts it again at once ("GitHub stopped <name>: starting it again") and reconnects
  (at most once in 5 minutes). What ran there at that moment stopped; conversations stay. A codespace you stopped
  yourself (Stop) stays stopped until you connect to it again. The stop notice then says
  "… · Tern starts it again". There is no "keep it running": GitHub counts use only through its own editor's
  connections, and Tern does not invent activity; a codespace stops at its idle time, and after 12 hours always.
- (0.11.0) Quitting Tern never stops a codespace: it keeps running until GitHub's idle stop. The first
  time Tern quits with a codespace running, "Quit Tern?" says "<name> keeps running on GitHub (billed by the hour) until
  its idle stop."; after that ⌘Q asks nothing for it (the red button's "Quit Tern?" still lists it).
- Later: the codespace stays in the globe's menu ("codespace · GitHub stops it at 14:05" while connected, else
  "codespace · stops 4 h after it starts"); tapping it connects at once if it runs, else starts it again through
  GitHub and connects.
- **The stop notice** (0.7.4): ten minutes before GitHub stops a connected codespace, Tern shows "GitHub stops <name>
  at 14:05" (unless it sees use from another editor connected to it or on its page on GitHub) with **Start it again
  now** (a fresh idle time; what runs there stops now instead) and **OK**, and a desktop notification. The time is
  GitHub's `last_used_at` plus the idle time, read from GitHub when a device connects (also one another device
  started) and asked again first. Once per stop; the card goes by itself after that time and never covers a question
  Claude waits on.
- When GitHub stops it: GitHub stops a codespace when it sees no use for its idle time, and it only sees use through
  its own connections (an editor connected to it, the codespace's web page, `gh codespace ssh`), not work through Tern (tested: a Tern
  terminal printing every minute did not keep it running). So with only Tern connected a codespace stops its idle
  time after it starts: Tern asks for 4 hours, GitHub's longest (an organization may allow less); the list says
  "GitHub stops it 4 hours after it starts". Tern does not fake activity to keep it running. Stopping keeps
  everything in it; tapping it in the globe's menu (or Connect) starts it again in about a minute. GitHub also stops
  any codespace after 12 hours. A rebuild keeps only `/workspaces` (Tern keeps its server state in
  `/workspaces/.tern-server`). What runs in a stopped codespace stops with it (Claude sessions too): long work,
  automations and nightly jobs belong on a Tern Server.
- Claude Code in the codespace: installed by the setup; sign it in once with `claude` in Tern's terminal there, or set
  one of your keys for it in **Claude account on other machines** (above) and sessions use it with no sign-in.
- Claude can do the same with `tern_remote`: op codespaces (list), op codespace with `codespace` (start and connect),
  op codespace_create with `repo` (and `branch`, `size`): Tern first shows "Claude wants to make a codespace for
  <repo>" with **Allow** and **Deny** (it is billed, and the setup commit may come with it); op codespace_stop
  and op codespace_delete with `codespace`: Tern first shows "Claude wants to stop / delete the codespace <name>
  (<repository>, <branch>)" with Allow and Deny (stopping ends what runs there, also for other devices; a name GitHub
  does not know is refused before any card). A running codespace that must start again for this device is never
  restarted by Claude without the user: it asks them to press Connect (Tern asks them).
  Without a GitHub sign-in it tells the user where to sign in.

## Sessions belong to the other machine (0.6.3)

- A Claude session in a project on another Mac or a Tern Server belongs to that machine, not to the device that
  started it. Every trusted device that opens the project sees the same sessions: a session started from another
  device appears in the session list by itself (read when the project is shown, when the machine comes back online,
  and every 30 s), with its name and its conversation (read from Claude Code's own transcript there).
- A running session is shown live on every device at once. A message one device sends shows on the others; a
  question Claude asks (a permission, a question, a plan) shows on every device and the first answer counts (the
  card is marked answered on the others).
- Quitting Tern (or closing the laptop) does not stop Claude there. Opened again, the session's conversation is read
  again if it went on meanwhile, and a running session shows live again, with any question still waiting for an answer.
- If the machine restarted, its sessions are still listed (kept in `sessions.json` there); the next message starts
  Claude again and resumes the conversation.
- Renaming a session renames it on every device (also a name given by the first message, by a team task or by
  Claude). Closing a session (its ✕) stops it on the machine, ends it on every device showing it, and takes it off the
  machine's list, so no device gets it again (devices that already have it keep their copy until they close it). A
  session closed while the machine is away is closed there when it is back.
- Ending a session's Claude on one device (closing it, rewind, a new model or effort) ends it on every device; the
  next message from any device starts it again, resuming the conversation. Installing a Tern update on one device
  does not end sessions on other machines.
- A session that went on while a device was away gets its conversation from Claude Code's transcript: Tern's own notes
  in it (errors, "Claude stopped") are not in the transcript. A message being written when a device joins shows when
  it is finished. The machine keeps a session's recent output only (so a device away for a long turn reads the
  transcript again).
- Each device showing a session does its own end-of-turn work (checkpoints, team reports) until 0.6.5. Very long transcripts are read in part: lines with
  pictures or huge tool results leave those out, and only the newest 12 MB are read.
- web_open of `http://localhost:PORT` shows the dev server of the Mac Claude runs on (pages load through it). web_screenshot takes the picture on the Mac the user sits at and copies it to the other Mac (`<project>/.tern/screenshots/<tab id>.png`), so Claude there reads it with its file tools.
- Database and Docker tools run on the other Mac with that Mac's stored connections, servers and Claude permissions; they cannot reach this Mac's own Docker, its SSH servers, or a "Connect from: this device" connection.

## Copying and moving files between the Macs

From the file tree (see also the files topic):
- ⌘C / ⌘X / ⌘V in the tree, or the right-click "Copy ⌘C", "Cut ⌘X", "Paste ⌘V". Copy in one project, paste into a folder of another (local or remote).
- Drop files from Finder or the desktop onto a folder of a remote project: copied to the other Mac. (0.18.2) Dropped in the middle they open from this device; dropped on Claude's chat they are sent to the project's machine for Claude (topic chat). Dragging rows inside the tree onto a folder moves them.
- Download Here / Download to… (0.9.1; right-click, a file's card, Find Action): into the downloads folder of Settings → Files, never over a file there ("name (2)"), or asked where; a message says where with "Show in Finder" and "Open". Dragging rows of the remote project out of Tern's window to Finder or the Desktop brings them there too (a file promise: Finder names the place, Tern fetches the files). Topic files.
- Copying the other Mac's files: usable for Paste in Tern at once; for Finder they are downloaded first to `~/.tern/clipboard/<id>/` (flash "Copied N items: bringing them here for Finder…", progress "Bringing files here", then "Copied (paste here, or in Finder)"), so they can be pasted in Finder.
- Paste uses Tern's own copy / cut if the Mac clipboard has not changed since, else files copied in Finder (always a copy). Nothing there: "Nothing to paste: copy files here or in Finder first".
- Routes: this Mac → other Mac (upload) and other Mac → this Mac (download) in 1 MiB pieces over the link, folders included, binary-safe; within the same other Mac the copy / move happens there directly; between two different other Macs files pass through a temporary folder on this Mac.
- Cut and paste (move): in every direction (this Mac → other Mac, other Mac → this Mac, between two different other Macs) everything is copied first and the originals are removed only after everything arrived; within the same other Mac it is a move there.
- Name clashes ask "N name(s) are already in <folder>" (up to 6 listed): "Cancel", "Skip those", "Keep both" (Finder-style "report copy.pdf", "report copy 2.pdf"), red "Replace" (the old items go to the Trash of their Mac first; ⌘Z in the tree puts them back). A copy into its own folder keeps both by itself; a folder cannot go inside itself.
- Progress under the tree: "Copying N items… P%" / "Moving N items… P%" with a bar; then "Copied N items" / "Moved N items". Only files go through the clipboard: there is no text clipboard sync between the Macs.

## Security and where things are kept

- Transport: iroh (QUIC), encrypted end to end; the ID is the key, so a wrong Mac cannot answer for it.
- The password is never stored or sent in clear: the host keeps an Argon2id hash; the guest proves it with an HMAC over a fresh random challenge per connection.
- Host files in `~/.tern/native/remote/` (`remote-N/` for window N): `key` (secret key, mode 0600) and `host.json` (access on/off, password hash, trusted Macs, wrong-password lock).
- This Mac's state.json: `remoteServers` (n0 on/off), `remoteMacs` (known Macs), `keepAwake`.
- Chrome profiles for pages through another machine: `~/.tern/chrome-through-<short ID>` (its projects), `~/.tern/chrome-through-<short ID>-net` (projects here whose pages go through it).

## How the other machine is doing (0.7.0)

- The Connect dialog's ID box and password box have "Paste" beside them (so does the API key box in Settings → Remote).
- The globe's menu shows, under each connected machine, how busy it is ("idle", "working", "busy"), the memory it has
  left and the free space of its disk ("almost full" in amber: under 1 GB, under 5%, or under 5 GB when that is also under 15%). It is read when the menu opens.
- A Tern Server's row also has a "Browser on" / "Browser off" chip: the browser on the server (topic server,
  "Browser on the server"); a tap turns it on or off (owners).
- A machine whose disk is almost full says so itself, in the notices of every project there (once every 6 hours while
  it stays so), with or without a window open: Claude, git and builds fail when it is full.
- Behind the scenes (0.7.0): the machine builds Claude's start arguments itself from what a session wants, and serves
  each session's conversation to devices, so any device (later a tablet or a phone) shows the same thing without
  rebuilding it. The protocol is written down in `docs/PROTOCOL.md`.

## Known limits

- Pages through the other machine need the link: a loaded page stays while it is down; one that cannot load says "<machine> is offline. This page loads through it." and loads by itself once it is back (topic web).
- The wrong-password lock is shared by all Macs and can grow to 16 hours; a Mac already let in is not affected.
- The host's status-bar "Disconnect" removes trust: that Mac must be let in again.
- Saves waiting while offline live only in memory.

## Network through a machine (0.9.6; 0.9.9: a default for all projects, databases per connection)

A project on this computer can send its connections out through a Tern machine (a Tern Server, another Mac, a
codespace) while all its work stays here (editor, builds, Claude Code and its tools), like a VPN for that project.

- **Settings → Network** (the default for every project on this computer): "This device's network" or "Through
  <machine> (online / not connected / its owner has not let members use its network)", then "What goes through it":
  "Claude" (Claude's chat with Anthropic, both engines, and the projects' automations), "Web pages" (pages in the web
  panel), "Terminals and Claude's commands" (curl, npm, git… in terminals and Claude's Bash; off by default). Below:
  "Projects with their own network" (each with "Use the default"), and "Machines you own" with "Let members use
  <machine>'s network" (members may reach any address through it; off: only its own localhost). (0.10.0) Turning
  "Claude" or "Terminals and Claude's commands" on or off there restarts the Claude sessions of the projects that
  follow the default (a busy one when its turn ends), as a project's own Save does; "Web pages" restarts none.
- **A project's own choice:** (0.10.0) its Project Settings → Network: right-click its tab → "Project Settings…", tap its "via <machine>" label, Project → Project Settings… (⌘;), or Find Action
  "Project Network… (this project's network)": "Same as all projects (…)", "This device", or "Through <machine>"
  with the same checkboxes; Save restarts its Claude sessions on the new network. A project on another machine shows
  one line: it uses that machine's own network.
- **Databases** choose their own way in each connection (Databases → a connection → "Connect": Directly / Through SSH
  / Through <machine>); see the databases topic.
- (0.18.1) **A change counts at once:** open web pages load again the new way, Claude sessions restart (a busy one when
  its turn ends), and the next database query opens its connection again when the connection itself was changed
  (changes that wait for Commit end first where they were made). A terminal or a debugged program already running keeps
  the network it was started with; a new one has the new network.
- **What you see:** the project's tab shows "via <machine>" (red "via <machine>: offline" when that machine is not
  connected). The dialog shows "Last connection through it: 2 min ago (Claude / a terminal / a database)".
- **Offline:** Claude does not start and the chat shows "<machine> is offline: this project's network goes through
  it…" with **"Use this device's network for now"** (until Tern quits or (0.18.1) a network is chosen again, the same one too; the choice stays).
  Never quietly through this device's network otherwise. A terminal with commands going through it gets a proxy
  that fails (its TERN_NETWORK says why). (0.10.0) When the machine goes offline while a session runs, the chat says
  "<machine> is offline: Claude's connection goes through it".
- **How:** each connection is a stream over Tern's encrypted link (iroh: QUIC with TLS 1.3, by the machine's permanent
  ID, direct or through iroh's relay). Claude Code gets the standard `HTTPS_PROXY` pointing at Tern on this computer; its traffic
  stays encrypted end to end with Anthropic. Local MCP servers and localhost stay here (NO_PROXY); with commands off, Claude's Bash runs through Claude Code's documented
  CLAUDE_CODE_SHELL_PREFIX (~/.tern/claude-shell.sh, which takes the proxy away; the same wrapper hides a project's
  Claude key from the commands). (0.10.0) It takes away only Tern's proxy and puts back your own (a company
  HTTPS_PROXY from Tern's environment or your shell files), runs the command in your $SHELL when it is bash or zsh
  (else bash, else /bin/sh: Claude Code writes commands for bash or zsh), chains your own CLAUDE_CODE_SHELL_PREFIX
  (with arguments too, split at its last " -" as Claude Code does), and Claude's own tools and commands cannot change
  it (deny rules in every session's settings; Tern also rewrites it whenever a Claude starts).
- **Limits:** TCP only, no whole-system VPN. Not a way to use Claude where Anthropic does not offer it (that breaks
  Anthropic's terms), and not a way to share one Claude login.
