# Tern Server

Tern Server is Tern without its window, on a machine you work on from Tern on your laptop: a Linux server (a VPS, an
office machine, a cloud VM) or a Mac used as a server. Your projects, terminals, builds, databases on that machine,
Docker, web pages (through that machine), and Claude Code sessions all run there; your laptop is the window. It is the
same program as Tern (same version, same engine), built without the window: on Linux it is `tern-server`; on a Mac it
is the Tern app started as `Tern --server`.

## Installing (Linux)

- One line, as the user that should own the projects (no root needed):
  `curl -fsSL https://github.com/tern-ide/Tern/releases/latest/download/install-server.sh | sh`
- It downloads the newest `tern-server` for the machine (x86_64 or aarch64 Linux; built on Debian bullseye, so it runs
  on glibc 2.31 and newer), checks its SHA-256, puts it in `~/.local/bin/tern-server`, installs the service (below),
  runs `tern-server doctor` and prints a pairing string. `TERN_NO_SERVICE=1` installs only.
- What the machine needs: curl, tar; git for Review, commits and worktrees; Claude Code for Claude sessions (the install
  command is shown by doctor: `curl -fsSL https://claude.ai/install.sh | bash`).

## Installing from Tern over SSH (0.6.7)

- Tern → globe → "Connect to a machine…" → "No Tern Server there yet? Install it over SSH…": type the server as
  `user@host`, `user@host:port`, `user@host -p port` or a name from `~/.ssh/config`, then "Install and connect". Tern
  runs the one-line install above there with this Mac's own `ssh` (your keys, ssh-agent and `~/.ssh/config`), shows its
  progress, reads the pairing string it prints and connects by itself; a private
  address in it is replaced by the host ssh reached. Running it again updates the server.
- A server that asks for a password: a password box appears ("This server asks for a password"); it is given to ssh
  through SSH_ASKPASS for that one run and never kept. A host key that changed is refused by ssh (said with the fix).
- Claude can do it too: `tern_remote` op install with `target` (keys only; a server that wants a password is left to
  the dialog), then it connects by itself.

## A browser for Claude (0.7.1)

- `tern-server browser on` (or the globe's menu → the server's "Browser off" chip, owners only; or ask Claude:
  `tern_remote` op browser; when its Chromium is not there yet, (0.18.2) Tern asks you first, with its size, also when Claude turned it on) gives every Claude session started there a browser, also the ones the server starts
  itself (automations, team tasks): Microsoft's Playwright MCP 0.0.87 with Playwright's own headless Chromium (the
  versions Tern was tested with, not "latest"), its profile in memory (no logins or cookies kept); snapshots and
  screenshots go to a temporary folder (`/tmp/tern-browser`), not the project. Claude opens pages, clicks, fills forms
  and takes screenshots there, with no laptop connected; the screenshots show in the conversation on any device.
- Chromium runs there without its own sandbox (Playwright's way on Linux servers): let Claude open the sites you
  trust (your own app, its staging, documentation).
- Needs Node.js 20 or newer. Turning it on installs Playwright and its Chromium as the server's user, into Tern's own
  folder there (a minute or two;
  from a device it goes on in the background and a notice says when it is ready; (0.18.2) a Tern update
  that brings a newer Playwright downloads nothing by itself: the installed one goes on, `tern-server browser update`
  installs the new one; Claude always runs Tern's copy, which never downloads anything: when it is gone, the browser is
  "not installed" until you turn it on again, also once after the update to 0.18.2). On Linux Chromium also needs
  system libraries: `tern-server doctor` names the missing ones, and they are installed once as root with
  `sudo npx playwright@1.66.0-alpha-2026-12-10 install-deps chromium` (Tern never runs sudo). `tern-server browser off` turns it off; `tern-server browser` and `tern-server doctor` say its state.
- Sessions already running keep what they had: the next start gets it (or loses it).

## Your Claude setup on the server (0.6.7)

- "Copy my Claude setup" (in the folder picker after connecting; or ask Claude: `tern_remote` op copy_setup) copies from
  this Mac's `~/.claude`: settings.json, CLAUDE.md, and the agents, skills, commands and output-styles folders (files
  as they are, scripts stay runnable; a folder that is a link is followed). Never a login, credentials, history or
  transcripts. From settings.json it leaves out `env` (keys and tokens live there), key helpers (`apiKeyHelper`,
  `awsAuthRefresh`…), `hooks` and `statusLine` (commands with this Mac's paths) and `permissions.allow` /
  `defaultMode` (what Claude may do without asking, for everyone there). Only what the server lacks is added: its own
  files stay, and settings get only the keys they do not have. Says what was added, kept and not copied. On a shared
  server only its owner can do it.

## A Mac without the window

- The Tern app is the server: `/Applications/Tern.app/Contents/MacOS/Tern --server service install` makes a LaunchAgent
  that starts it when the user logs in, with no window and no Dock icon. The Mac must stay logged in (System Settings →
  Users & Groups → Automatic login, for a Mac used as a server). Every `tern-server` command below works as
  `Tern --server <command>`. It updates with the app (Tern → Check for Updates…).

## Pairing a device

- On the server: `tern-server pair`. It prints a pairing string `tern-pair:<ID>:<CODE>:<address:port>` and the same as
  a QR code. The code is valid for 10 minutes, works for one device (two knocking at the same moment: one gets it), and
  ends after 5 wrong tries. Behind NAT (most cloud machines) set the address devices reach it at once:
  `tern-server address <public-host-or-IP>[:port]` (`auto` goes back to the machine's own address).
- In Tern on the laptop: the globe in the project tab bar → "Connect to a machine…" → paste the pairing string into
  the first box (or the server's ID there and the code in the second box) → Connect. Then pick a folder on the server
  ("Open this folder"): it opens as a project.
- A device not paired is refused at once: "This is a Tern Server: pair this device first. On the server run
  tern-server pair and enter the pairing string it shows in Tern (Connect to a server…)." A server never asks "Allow?"
  (nobody is at its screen) and does not use a password.
- `tern-server devices` lists the people and their devices let in (person, device name, ID, role, added, last seen);
  `tern-server remove <name or ID>` takes one device's access away and disconnects it at once.
- (0.11.0) `tern-server pair --for Ann` makes a code whose device is Ann's (the Team page's "Add a person" does the
  same from an owner's device, and shows the pairing string to copy).

## People and the team (0.11.0)

A Tern Server is for one person or a small team that trusts each other: everything runs as the server's one Linux
user, so anyone with a terminal can reach every file ("Everyone here can reach everything on this server."). People who
must not see each other's work get a server each (one Tern Server per Linux user or container,
Codespaces and Coder do). Tern keeps a team safe from accidents and gives the owner a view and a few limits.

- **People:** each device belongs to a person (a person with a laptop and a tablet is one person). A device paired
  without a name is its own person (its name). Name or merge devices: the Team page, or `tern-server person <device>
  <name>` (the device takes that person's role).
- **Roles** (per person, all their devices): **owner** (changes the server: people, settings, its Claude login),
  **member** (works: sessions, terminals, files), **viewer** (opens projects, reads files, watches sessions; no
  typing, no terminal, no saving, no Claude of their own, no network through the server: a real limit, since a viewer
  has no terminal). The server always keeps an owner who can get in. `tern-server role <person> owner|member|viewer`.
- **Sessions have an owner:** a session belongs to the person who started it. Others watch it: the message box is one
  line, "<person>'s session", with **Fork** (a copy on your own account) and **Ask to join**. Typing, stopping,
  closing, renaming, changing its mode and answering its questions: its person or the server's owner. Ask to join
  shows that person "<name> asks to type here" with **No** / **Let them type**; their session's ⋯ / right-click menu
  has **Let others type** (and "Stop letting others type"). A session on the owner's own Claude login is never typed
  in by a member, shared or not (one person's subscription is not shared). A not-running session of another person is
  not started again on your account: Fork it. One restarted by the owner (or by anyone while it is shared) stays its
  person's, on their account. "Members may skip permissions" Off also holds when a session is started again.
- **Your own copy:** in a project where another person's session is running, a new session (+ or ⌘T) asks once for
  that project "<person> is working here" with **My own copy** (first: a git worktree and branch of its own on the
  server, so a branch switch or a commit never mixes your work with theirs; merged back with Review & merge or a pull
  request) and **Same folder**. The choice is kept for the project.
- **Automations and connectors** (Agents): changed, turned on or off, run or deleted by who made them (their person)
  or the owner; a save keeps it its maker's. (0.13.0: the older automations of steps are gone; Pause all is the
  owner's switch for the whole server.)
- **Usage:** a member sees their own; the owner sees everyone's (with each person's company-key spending this month).
- **Team page** (owner: Settings → My machines → the server → **Team…**; members see the people and roles only):
  - each person with their role (owner / member / viewer), what runs ("2 running", "connected", "suspended", "access
    ends tomorrow", "$12.40 this month (company key)"), **Suspend** / **Resume**, **Remove…**, per device "<device>:
    access ends…" (30 days from now; tap again for never), **Activity**;
  - **Remove…** says first what it stops ("Stops: 3 sessions, 2 automations, 1 saved key. Undo within 20 days.") and
    asks "Their work:" (a dropdown) **Turn off** or **Give to <person>** (their sessions and automations go on as that person's);
    removed people are listed with "N days to undo" and **Undo**;
  - **Add a person**: their name, then a pairing string (valid 10 minutes, one device) with Copy;
  - **Settings**: "Spending cap per person (company key, a month)" None / $20 / $50 / $100 / $250 (at the cap a new
    turn on the company key is refused: "Your spending on the company key this month reached the owner's cap ($50.00).
    Use your own key, or ask the owner."; a person's own key is never capped), "Running sessions per person" No limit /
    2 / 4 / 8 ("You have 4 sessions running (the owner's limit is 4): stop one first"), "Stop idle sessions after"
    Never / 30 min / 1 hour / 4 hours (idle = no turn, no question and nobody watching; the conversation stays and goes
    on at the next message), "Members may skip permissions" (No: a member's session cannot start in or switch to skip
    permissions), "Members may update the server" (default No: only the owner updates or restarts it; before an update every connected device is told "<server> restarts in 5 minutes for an update (it waits for running work)", and it still waits for Claude's turns, and for terminals that printed in the last 2 minutes for 30 minutes at most), "Members may
    change machine switches" (Docker Auto, Claude's browser, members' network; default No), "Members may set an
    automation to Everything" (default No); **Activity**.
  - The same from the command line: `tern-server team` (shows them), `tern-server team cap 50`, `team sessions 4`,
    `team idle 60`, `team members-skip off`, `team members-update on`, `team members-switches on`,
    `team members-everything on` (none/never/off/0 clear a number).
- **Suspend** (`tern-server suspend <person>`, `resume`): their devices are disconnected and not let in ("Your access
  to this server is paused or has ended. Ask its owner."), their running sessions stop, their automations are turned
  off; nothing is deleted, and Resume turns those automations on again.
- **Remove** (`tern-server remove <person> [--give-to <person>]`): their devices are taken off and disconnected, their
  running sessions stop (or go to the person given, with their automations), their automations are turned off, and
  their saved keys, project accounts and time zone on the server are deleted; usage history stays.
  `tern-server undo-remove <person>` (or Undo) within 20 days brings their devices back (automations turned off stay
  off).
- **Access ends on a date** (a contractor): per device, `tern-server ends <device> <YYYY-MM-DD|never>` or the Team page;
  from then the device is suspended.
- **Activity log** (`activity.jsonl` in the server's folder, only its user can read it; kept 90 days, at most 20 MB):
  one line per event with when, the person, the device, what and to what: connected / disconnected, paired,
  session-started (project, account, mode), session-stopped, session-shared, wrote-in (a message in another person's
  session: never what it said), asked-to-join, terminal (its folder, never what is typed), network (an address reached
  through the server, once an hour), team (people, roles and settings changed), update, idle-stopped, access-ended.
  The owner reads it on the Team page (Activity, or per person) and with `tern-server activity [person]`.
- **Older Terns:** a 0.10.x device on a 0.11.0 server keeps working; what it may no longer do (type into another
  person's session, update the server as a member) is refused with one sentence.

## Running it (the service)

- `tern-server service install`:
  - Linux with systemd: a user service `tern-server` (`~/.config/systemd/user/tern-server.service`), started now and at
    every boot, restarted by itself; lingering is turned on so it runs with nobody logged in (when the system refuses,
    it prints `sudo loginctl enable-linger <you>` to run once). Its PATH is the user's login shell's (Claude Code, node,
    docker are found as in a terminal).
  - No systemd (a container, some VMs; also where `systemctl` is there but systemd does not run, as in a GitHub
    codespace: Tern checks that `/run/systemd/system` exists, systemd's own test): started in the background now;
    cron's `@reboot` starts it after a reboot when cron is there. In a codespace set up from Tern, its start command
    starts it each time the codespace starts (`tern-server status` says so). A `tern-server.dir` file next to the
    program names the server's folder when it is not `~/.tern/server` (a codespace keeps it in `/workspaces/.tern-server`),
    so every `tern-server` command typed later finds the same server. In a codespace the install prints no pairing
    code (Tern connects by itself; `tern-server pair` there still makes one). The server keeps the key it got at its
    first start (0.7.4), and at each start that is given GitHub's secrets lets in the devices GitHub names
    (`TERN_TRUST_…` secrets) and drops the ones it let in that way that GitHub no longer names (forgotten in Tern; at
    the first start with 0.7.4, every owner GitHub does not name). A restart by itself (an update) changes nobody.
    Devices paired by hand as members stay; a device taken out with `tern-server remove` is not let in again by
    GitHub, only by pairing it by hand.
  - macOS: the LaunchAgent above.
- `tern-server service status | restart | uninstall`; `tern-server run` serves in the terminal (what the service runs).
  On a stop (systemd, launchd, Ctrl-C) it tells connected devices first, so they reconnect within a second.
- `tern-server status`: running or not, version, name, ID, address, devices, Claude Code, service.
- `tern-server doctor`: Claude Code (installed, version, signed in), git, the shells it uses, the UDP port, relays,
  docker / node, the service.
- `tern-server logs`: the last 200 lines of `~/.tern/server/server.log` (start, devices connecting and leaving, pairing,
  refusals, updates).

## Security

- A paired device can do what the server's user can do on that machine (files, terminals, Claude with its permissions),
  as with SSH access. Pair only your own devices, remove the ones you no longer use, and run Tern Server as a normal user
  that owns the projects (it warns in its log when it runs as root).
- The connection is end-to-end encrypted; the ID is the server's key (`~/.tern/server/remote/key`, mode 600). Back up
  `~/.tern/server` to keep its ID (devices then stay paired after a reinstall); someone with that key can pose as it.
- The log (`tern-server logs`) records starts, pairing, devices connecting, leaving and refused, removals and updates.
- Updates are checked against the SHA-256 the GitHub release lists (no separate signature yet), and are downloaded into a
  folder only this user can open.

## Network

- Webhooks of automations come in on TCP port 47491 (`tern-server hooks <n>` changes it): an automation's webhook URL
  is `http://<the server's address>:47491/hook/<its token>`. Open that port, or for a server behind NAT use a tunnel
  (Cloudflare Tunnel, or a reverse proxy you run). A webhook with a secret checks GitHub's X-Hub-Signature-256; a
  delivery GitHub sends again is run once. Only a POST runs one; the URL is plain http: on a server open to the
  internet give every webhook a secret and put TLS in front.

- It listens on UDP port 47490 (`tern-server port <n>` changes it; restart after). The pairing string carries its
  address, so the laptop goes straight there; open that UDP port in the server's firewall for a direct connection.
- n0's lookup and relays are on by default (`tern-server relays on|off`): the server is then also reachable by its ID
  alone and through firewalls that block UDP (slower, through a relay). With relays off, only the address works.

## Claude Code on the server

- Whose Claude account a session uses (0.6.5), in this order: the person's own Claude API key (Tern → Settings →
  Settings → Claude → "Who uses which account" (0.11.0; before: My machines): the key chosen for this server, or their default; kept in their Mac's Keychain,
  sent to the server with its name when they connect and
  held there in memory only), else the company key (`tern-server key set`, asked for with hidden input, kept in the
  server's private secrets file), else the server's own Claude login. The server's own login is only for its owners:
  a member device with neither key is refused with what to do, because one person's subscription must not be shared
  (Anthropic's terms). A Claude on a key starts with that key only, and the commands it runs never see it
  (Tern's shell wrapper, `CLAUDE_CODE_SHELL_PREFIX`, takes it away from them); on the server's own login it uses whatever the server is signed in with (its
  sign-in, or a token or key in the service's environment).
- Owners and members: the first device paired is the owner, later ones are members (`tern-server devices` shows it;
  `tern-server role <device> owner|member` changes it). Devices paired before 0.6.5 are owners.
- `tern-server usage`: Claude's cost per person this month (Claude Code's own estimate per turn; the Anthropic Console
  has the real figures for API keys). Each session also says whose account it uses (tern_sessions, the session list).
- A session on the server's own login takes messages and tasks only from the owner (and the owner's sessions): a
  member can watch it, and is told to start a session of their own (on their key or the company key). A device that is
  removed has its key forgotten at once.
- Keys on a shared server: every paired device can run commands there as the server's user, so a determined member
  could read another person's key from a running Claude or the company key from the secrets file. Share a server only
  with people you trust with that, use keys with spending limits (Anthropic Console), and revoke a key when someone
  leaves. Separate server users per person are not built yet.
- Not supported: carrying a person's claude.ai subscription sign-in through Tern to a shared server (Anthropic's terms
  do not allow apps to pass those credentials on). For a team, use API keys (each person's own, or a company key) or a
  Claude Team / Enterprise plan with each person signed in on their own server.
- Sessions of a project on the server run the server's own Claude Code, signed in on the server with your subscription.
  Tern shows a card above the message box when it is missing, too old or not signed in "on <server>": Install, Update
  or Sign in runs it in a terminal of that server (sign-in shows a link: open it on your laptop, approve, paste the code
  back). Tern never copies your laptop's sign-in to the server.

## Updates

- From the laptop: when the server runs an older Tern, Tern offers to update it (as for another Mac); the server
  updates when no Claude turn is running there and restarts.
- On the server: `tern-server update` (the newest release, checked against its SHA-256, swapped in place, restarted).
  `auto_update` in `~/.tern/server/server.json` lets it update by itself (when idle, checked hourly).

## Where it keeps things

- `~/.tern/server/`: `remote/` (its ID key, mode 600; `host.json` with the devices let in; `pair.json` while a code is
  valid; `sessions.json`: the server's Claude sessions, kept across restarts), `server.json` (port, relays, name, auto_update), `secrets.json` (passwords of database connections kept on
  the server, mode 600: Linux has no Keychain), `server.log`, `server.pid`, `state.json`.

## Claude

- `tern_remote`: op list (known Macs and servers, connected or not), op connect with `pairing` (the string from
  tern-server pair, which the user gives) or `id` + `password`, op status with `machine` (connection, Tern version,
  Claude Code there), op open with `machine` and `folder` (opens a folder there as a project, the same way the user's
  Open Folder… does). (0.13.0) A machine connected this way stays connected, with no project of it open, until the
  user's ⏏ Disconnect in the globe's menu; Claude cannot disconnect it.
- Claude can also tell the user the install line and the commands above; it never invents a pairing string.

## Limits (0.6.7)

- A Mac used as a server keeps running the version it started with after the app updates itself: restart it
  (`Tern --server service restart`).
- With the laptop closed, Claude sessions on the server keep running, and every paired device shows the same sessions
  (0.6.3; see "Sessions belong to the other machine" in the remote topic), and Claude's tern_run, tern_terminal,
  tern_tasks, tern_files and tern_help work with no window (0.6.4; "Work with no window" in the remote topic). Teams,
  finished work (0.6.5), automations (0.6.6) and worktree sessions (0.6.7) run on the server too. Your Claude setup is
  copied with "Copy my Claude setup" (above); MCP servers that need programs or logins on your Mac are not.
- Pages through the server: requests to the server's localhost reach its dev servers as `localhost` (Vite, Rails and
  Django accept them), also inside the Web panel's tunnels; each request then has a connection of its own. Answers are
  not changed back: a redirect to `http://localhost:<port>` leaves the tunnel's address; https to localhost passes as is.
- x86_64 and aarch64 Linux with glibc 2.31 or newer; no Alpine (musl) build yet.
