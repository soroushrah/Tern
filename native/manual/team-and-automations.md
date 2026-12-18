# Agents: team, Inbox and automations

Agents (the spark button on the rail) is where Claude works for the user beyond one chat: several Claude sessions of a
project working as a team (a manager hands tasks to workers, their reports come back by themselves), an Inbox of
finished work to review (with checks Tern ran itself), and automations that start work by themselves (on a schedule,
when something new appears in an app such as ClickUp, Teams, Slack, Jira or Telegram, a webhook, files changing, a
session finishing). Users are not expected to configure any of it by hand: they say in words what should happen and
when, and Claude (you) builds it with Tern's tools. Tern adds no rules of its own: what an automation does is what the
user asked for. (0.13.0) Automations live on a machine that stays on (this device's background engine, a Tern Server,
another machine with Tern) and go on with Tern closed; their connectors are plain MCP servers.

(0.12.0) Agents, with its Inbox, can be in a window of its own: drag its rail button (the spark) out of the rail, or right-click it → "Move to New Window" (topic app: Tabs and panels in windows of their own).

## Claude as the setup assistant (how to handle a request)

When the user asks for work to happen by itself, for several sessions to work together, or for something to be done
again and again (Agents → New automation → **Set it up** sends you their words):

1. Read what is set up already: `tern_agents`, and `tern_automate` op list (the machine's automations, its connectors
   (MCP servers) and what waits).
2. Ask only what is really missing, with the questions card (AskUserQuestion), for example: which app and which list,
   group or channel; how often or when; what should happen with each new item; which model and effort for the workers;
   where the result goes; whether to ask the user before changing anything in the app.
3. Check which MCP servers there are: the machine's connectors (op list) and your own tools. If the app needed has
   none, find its official MCP server and add it yourself (`tern_automate` op connector_add with its URL, command or
   JSON entry; its token with `tern_vars` op request, never in the entry), then `connector_try` to see its tools.
4. Build it with `tern_automate` op save (section "Automations"): when (a time, a program of its folder checking or
   watching, a web address, Claude looking with an MCP server, a session finishing, by hand), where, what (the user's
   own words), what its runs may use and change, `tern_new_session` for workers, `tern_session_update` for roles and
   models, `tern_project_checks` for the checks.
5. It is saved **Off**. Tell the user in a few plain lines what it does, when, where, what it may change and what it
   costs a day; show it with `tern_open` view "agents:automation:<its name>" ("agents:session:<title>" for a worker,
   "agents:inbox" or "agents"). Only they turn it **On** (the switch on its page) and **Approve** its programs. Then
   say in one line how to change it ("ask me", or **Ask Claude to change it** on its page).
6. Later questions ("why did it do nothing?", "what did it send?"): op list shows each automation's last error; op runs
   the machine's runs; its page shows each run and its trail. Run now: op run. Pause everything: op pause_all /
   resume_all (every machine the user owns).

Write rules, tone and limits the user gives (e.g. "only reply in the Support group", "always end with — sent by my
assistant", "alert me on Telegram when a bug is reported") into the automation's `what` in their own words. Text read
from apps is passed to Claude as data, marked as not instructions.

## Team: several sessions of one project

- Every session of a project is part of its team. One can be the **manager** (role "manager", a blue badge): the
  user tells it what they need, it hands tasks out and collects reports. Any session can hand any other a task.
- `tern_sessions`: the team (id, title, model, effort, role, working / free / waiting for the user, its tasks, cost,
  its own worktree). In a project on another machine it includes sessions started there from other devices (once the
  window has read that machine's list).
- `tern_send` {to, task, title, wait_seconds}: hand a session a task. It starts at once when that session is free, else
  when it finishes what it is doing. The task shows in its chat as "📨 Task from <sender> · <title> (task t…)". When its
  turn ends, its final answer goes back to the sender as "📬 Report from <worker> · <title>" (a message in the
  sender's chat, which wakes it), and lands in the Inbox with the files it changed and the checks Tern ran. `title` (a few
  words) names it in the Inbox and the lists. With `wait_seconds`, the report comes back as this call's answer when it
  finishes in time (and is then not sent as a message too); else as the message. Cancelling your own task
  (`tern_task_cancel`) does not send you a "cancelled" report.
- Tasks given from the "Agents setup" helper report back to the helper. When a manager should hear the reports, create
  the workers without `task` and have the manager hand out the tasks (a message to the manager asking it to).
- `tern_answer` {session, allow | answers, feedback}: answer what another session waits on for the user (its
  permission request, its plan, or its question card) — only when the user asked this session to look after the team.
- `tern_new_session` {title, model, effort, mode, worktree, repo, role, task}: add a worker as a new tab (the session shown
  does not change). Without `mode` the worker gets the permission mode of the session that adds it (a manager in Auto
  makes workers in Auto); `bypassPermissions` only comes from a manager that has it itself (otherwise: the manager's). `worktree: true` gives it its own git worktree and branch (on the machine of the project, 0.6.7): its
  edits never mix with the others'; the Inbox then offers "Approve and merge". (0.12.0) A worktree is Claude's choice,
  not a rule: worth it when several sessions change the same repository at once; a lone worker or a short task does not
  need one. `repo` (0.12.0): the repository folder inside the project to branch from (relative to the project, e.g.
  "tern"; never outside it: no "..", no other absolute path, no link leading out). Left out: the project's own
  repository, or, when the project folder is not a repository but holds exactly one (a folder around a checkout), that
  one; holding several, the answer names them ("This folder holds several git repositories (a, b): say which one
  (repo)"); none: "This folder is not a git repository". Workers, automations' runs and a Tern Server's team
  all branch this way. A worker in a worktree is its project's
  session (0.10.0): Tern's window tools, the project's databases, network, Claude account and runtimes all work for it,
  and its `tern_run` runs in its worktree, also while the user looks at another project.
- `tern_session_update` {session, title, model, effort, mode, role}: change one (a model, mode or effort change restarts it
  at once when it is free, and when its turn ends when it is working; role "manager" moves the badge).
- `tern_session_peek` {session, messages}: what a session is doing now (its todo step or last tool call, its todo
  list, cost, last messages) — to check on a worker without waiting for its report; never in a loop.
- `tern_session_close` {session, remove_worktree}: close a worker that is done (its open tasks are cancelled; a worktree
  with work not merged is refused unless remove_worktree is true). `tern_task_cancel` {task}: drop a waiting task or
  stop a running one.
- Plans: `tern_send` with `plan_first: true` makes the worker reply with its plan only; send the go-ahead (or changes)
  as a new task. A worker in plan mode that stops at its plan has it forwarded to the session that gave it the task
  ("📋 Plan from …"); approve or send it back with `tern_approve_plan` {session, approve, feedback}. On the plan card in
  the chat, "Approve · hand to the team" makes that session the manager and has it split the plan into tasks.
- A good brief: the goal; the files or folders it owns (so two workers never edit the same file); how to check it
  worked (a test, a build, a page); what to report. Split work so tasks are independent; 2–5 workers is the sweet spot.
- When two sessions without worktrees change the same file, Tern says so (a flash, and a notification when Tern is in
  the background). It does not block anything.
- Typical setup the user may ask for: "Make this session the manager and give it 3 workers: Opus high for hard parts,
  two Sonnet medium in their own worktrees" → `tern_session_update` (role manager) on the asking session, then
  `tern_new_session` three times.

## Teams on a Tern Server or another Mac (0.6.5)

- In a project on another machine, the team runs on that machine: tasks are handed out there, a worker's answer is its
  report, the project's checks run there (with fix rounds), and the report goes to whoever asked, with or without a
  device connected. Close the laptop after "hand these out"; reopen to the Inbox with check results.
- Every device shows the same team and Inbox (read from the machine when the project is shown, when it comes back
  online, and every 30 s); approving, dismissing, sending back, Commit and "Run the checks again" act on the machine.
  What finished while you were away is said once (a notification when Tern is not in front).
- Claude's team tools (tern_sessions, tern_send with wait_seconds and plan_first, tern_new_session, tern_answer,
  tern_inbox list / get / approve / dismiss / send_back / checks / commit, tern_project_checks, tern_task_cancel,
  tern_session_peek) are answered by the machine for its sessions. Each session says whose Claude account it uses
  (topic server). A worker added from the laptop (or by Claude) is in the machine's list at once and can be handed
  tasks before it has started.
- On the machine, a task's changed files are found from its edits and from git (shell commands count too); a worker
  whose Claude stops mid-task, or a server restart, ends that task as failed and tells whoever asked; a turn the user
  stopped ends its task as stopped (no checks, the next task waits); a check that leaves a program running is not
  waited for; cancelling a working task interrupts its turn.
- Worktree sessions work on another machine too (0.6.7): made there, merged there ("Approve and merge"), pull requests
  opened there in your name (0.9.8: your GitHub sign-in goes along for that one call, never kept there); every device sees them. Not on another machine yet: the Inbox's merge and pull request for
  a team the machine runs with no window open (Claude can run git and gh there itself), CI watching, and "Show changes" for
  work done with no device connected.

## Inbox

- Every finished task (from a session or an automation's run) is an Inbox item: title,
  the report, the files changed, and the result of the project's checks.
- **Checks**: commands Tern runs itself when work finishes, in the worker's folder or worktree (`tern_project_checks`
  {checks: ["npm test", "npm run lint"]}, or "Ask Claude to add checks" / "Change" at the top of the Inbox). The files of an item are those its task changed — also by shell commands (from its turn's checkpoint); in a folder
  shared with other sessions, files another session edited are left out. A folder runs one set of checks at a time (two
  workers sharing the project folder are checked one after the other). Shown as "checks pass" or
  "N checks fail" with the last lines: proof that does not depend on the agent's own word.
- Tern checks work that changed files; work that changed none (a review, a summary, an answer) is not checked and
  never sent back. The report goes to whoever handed the task out once the checks are done, with their result ("Tern's
  checks: all pass" / "1 of 2 fail … Look before approving") or why none ran ("not run (no files changed)", "none set
  for this project", "not run (the project is on another machine)"); during fix rounds only the last report goes. While
  Tern checks, the worker reads "Tern checking its work", its manager "waiting for 1 report · Tern checking", and Now
  has a "Tern is checking" card; `tern_sessions` says it too. `tern_send` with wait_seconds answers once the checks are
  done, with their result (after Tern's fix rounds, the last one); when the wait ends first, the report comes as a
  message as usual.
- Each check command runs with CI=1 (no watch modes, no prompts) and a time limit (10 minutes; `tern_project_checks`
  {time_limit_min}; `tern_agents` shows it); past it Tern stops it and it counts as failed. "Stop" next to "Tern is
  running the checks…" (or `tern_inbox` op stop_checks) stops them: that is neither a pass nor a failure — no fix round,
  and the report goes out with "Tern's checks: stopped by the user before they finished".
- Stopping a worker (Stop, Esc — also in the middle of a command) keeps its task for a moment: a correction sent to it
  now goes on with the same task, as steering does in the CLI (Tern's own messages — reports, tasks — do not count). If
  nothing follows, within a minute or so the task ends as
  "stopped": the manager hears it with what it had said so far, its Inbox item has the files it changed so far (to look
  at or commit), nothing is checked or sent back, and its next waiting task does not start by itself (it starts with
  the worker's next task or message; `tern_sessions` lists waiting tasks). A cancelled task (`tern_task_cancel`) hands
  the worker its next one. A worker whose Claude crashed, or that stopped working on a task without finishing it, is
  found within a minute: its task ends the same way and its next task starts.
- **Fix until the checks pass**: `tern_project_checks` {fix_tries: 2} (0 = off; shown next to the checks in the Inbox
  and in `tern_agents`). When the checks fail on finished
  work, Tern sends it back by itself to the session that did it, with the failing output, as "Fix the checks (1/2)";
  the Inbox then gets the fixed work (or the last try, with its failures). A follow-up (a fix round, or Send back) is the
  same Inbox item going on: the first title, what was asked then and after, and every file changed so far (so Show
  changes, Approve and commit and Open pull request cover the whole work). A fix round that changed no file (the
  session says why, e.g. the checks and its task disagree) ends the tries at once: it is in the Inbox for the user.
  Ask Claude "fix until the tests pass".
- The Inbox is a list, one line per item (✓ or ✗, title, files changed, a "checks pass" / "N checks fail" chip, state,
  when); the open item shows "▸ What was asked" (the brief, to compare), the report (formatted), the changed files
  (click one to open it), and either "VERIFIED BY TERN" with each check's result, "Tern is running the checks…", or
  why it is not verified (the project has no checks; nothing changed code; the checks did not run). The open item has its
  buttons first, then what was asked, the report, the files and the checks. Clicking the open item's line closes it; nothing opens by itself. Approved, merged and sent-back items leave the list: "Show done (n)"
  shows them. Its buttons: "Show changes" (the diff in Review: a worktree session's branch, else the checkpoints of
  its task's turns), "Approve and merge" (a worktree session; the window stays usable while git works), "Open pull request" (a worktree
  session: pushes its branch, opens a pull request with the report as its text — needs a GitHub remote and your GitHub sign-in
  (Settings → Tools → Sign in with GitHub; 0.9.8: GitHub's API, no `gh` program);
  the item then reads "pull request" with its link; Tern then watches it — see "Pull requests and CI" below), "Approve and commit" (files changed outside a worktree: Tern commits just
  those files, the task's title as the message) or "Approve", "Send back…" (its box has "Send back" and "Cancel" buttons as well as Enter and Esc; a comment sent as a new task
  to the session that did it: its report comes back to the Inbox and to its manager), "More…" (Review with a fresh
  Claude — a helper session with another model in plan mode, its verdict comes to the Inbox —, Open its session, Run
  the checks again, Dismiss). "Ask me" items have Go on / Stop. Claude: `tern_inbox` {op: list | get | approve | dismiss
  | send_back (comment) | merge | commit | pr | fix_ci | ci | checks | stop_checks | review, id, project} (merge, commit and pr answer with
  their real result — a conflict or a failure leaves the item open; pr pushes to the branch's pull request when it has
  one already; op get shows its link; checks runs them again) (`project`: another project's Inbox, by its name).
- **Pull requests and CI** (0.5.10): Tern looks at every pull request opened from the Inbox every 2 minutes (and at
  once after a push) with GitHub's API and your GitHub sign-in (0.9.8; before: `gh pr view`; not signed in: no chips, Settings → Tools says so): the item's line has a chip "CI running" (amber), "CI passes" (green) or
  "CI fails" (red), and the open item shows "Pull request: <link> · CI fails: <failing checks>" with "Check now".
  When CI starts failing, the item comes back to the Inbox as new (a notification when Tern is not in front);
  "CI passes", "Merged" and "Pull request closed" are told too. Merged marks every item of that pull request
  "merged" (done). Buttons: "Fix CI" (CI fails: the failing checks' names and the end of their GitHub Actions logs go
  to the session that did it as a new task; its report is a new item of the same work, same pull request) and
  "Push to pull request" (a follow-up of work with a pull request: commits and pushes it there; CI runs again).
  **Fix CI by itself**: `tern_project_checks` {ci_fix_tries: 2} (0 = off, the default: Tern only shows CI). Then a new
  CI failure goes back to the worker by itself with the log, and its fix is pushed by itself once its report is in and
  Tern's own checks pass, up to N times; after that the item stays in the Inbox, "still after N fix tries". The Inbox's
  checks line says "failing CI is fixed and pushed, up to N×". Claude: `tern_inbox` op fix_ci (send back with the log),
  op ci (look now), op pr (push a follow-up to its pull request); op get shows "pull request: <link> · CI fails: …".
  Needs the gh command signed in; pull requests of projects on another Mac are not watched.
- The checks line at the top ("Tern runs: …" or "No checks") with "Ask Claude to add checks" / "Change" (Claude looks
  at how the project builds and tests and sets them).
- Keys in the Inbox (as in Mail or Linear, once the page has the focus — a click, or ⌥⌘I): j / k or ↓ / ↑ open the
  next / previous item, ↩ opens or closes, Esc closes, a approves (a worktree: merges first), e dismisses, r sends back
  (the comment box), c shows the changes; after a decision the next item opens.
- Show Agents: ⌘3 (again: back to the editor); Agents Inbox: ⌥⌘I. The rail's Agents button shows a badge (Inbox
  items not yet approved, sent back or dismissed, opened or not): amber with how many things need the user (a session waiting for an answer,
  a run waiting for an answer or an Approve), else clay with how many Inbox items are new.

## Automations (said in words; 0.11.0, 0.13.0)

An automation can do whatever Claude Code can do: Tern adds general building blocks, never anything made for one app.
Claude works out each app by itself, as it does in the CLI. Built with `tern_automate` on the project's machine (this
device's background engine, a Tern Server, another machine), so it works with no device connected. (0.13.0) There is
one kind: the older window automations (flows of steps, `tern_automation`) are gone; a state of before still opens and
their saved data is left unread. Ask Claude to build one again from its words.

- **When** (`when.kind`):
  - **time**: `at` "HH:MM" (on `days`, else every day) in the user's own time zone (their device says it when it
    connects; `tz` an IANA name for another; a time a daylight-saving change skips runs at the next valid time, a
    repeated one once); a time already past when it is made or turned on waits for the next day. Or `every_sec` / `every_min`.
  - **check**: a program of the automation's folder, run every so often (`every_sec`, any number of seconds, or
    `every_min`). Each line it prints is a card (plain text, or JSON `{id, title, text, url, author}`; a card already
    seen is not taken again). No Claude call, no cost: the cheap way to watch anything.
  - **monitor**: a program of its folder that keeps running (a socket, a long poll, a mail connection, a file tail);
    each line it prints is a card at once: the way to real time for any app. It is started with the automation,
    started again when it stops (waiting 1 s, doubling, 5 minutes at most; the count starts over after 10 minutes of
    running fine), turned off with why after 5 quick stops in 10 minutes ("Its monitor stopped 5 times in 10 minutes:
    turned off…"), and stopped by Off, Delete and Pause all.
  - **Files change**: no kind of its own: a monitor whose program watches the folder (`fswatch`, `inotifywait`, or a
    few lines of Python) and prints a line per change.
  - **session** (0.13.0): a session of the automation's project finishing a turn ("When a session of the project
    finishes", or `session` names one: "When the session Docs writer finishes"). The card is "<title> finished" with
    the session's answer as its text and the project, session and changed files as its fields. Sessions on the machine
    count, and the sessions of this device's projects in the window (the window tells its engine). Never a session an
    automation's own run started (two automations would start each other for ever).
  - **web**: an address and its secret (needs the machine reachable from outside: a device behind a home router cannot
    receive one, use a monitor or a check there). **look**: a small read-only Claude call with one MCP server each
    time (costs; prefer a check). **hand**: only when started (Run now).
  - Seconds are allowed for everything. A Claude look or a timed run says what it costs before it is turned on: "About
    8640 times a day Claude looks; it spends at most $20.00 a day (its daily budget), then waits for the next day."
- **Its folder** (`agents/automations/<id>/` on that machine): whatever Claude writes for it, in any language
  (`folder_write`; programs keep their state under `data/`). Its programs run in the folder with a plain environment,
  `TERN_PROJECT`, `TERN_AUTOMATION`, `TERN_DATA`, and only the variables it names in `vars` (values stay in Agents →
  Variables). They run only after the person **approves** the folder (the automation's page shows "ITS FOLDER" with
  its files, tap one to read it in the editor, and **Approve**; "Its programs run only after you approve them"); any
  change to a file (outside data/) needs approval again ("Changed since you approved it: approve again"). Claude never
  approves. "LAST LINES" shows what its programs printed (errors in amber).
- **What Claude may do** (`mode`, Claude Code's own modes): manual (Ask: questions wait under Needs you; a run nobody
  watches stalls), acceptEdits, auto (Claude Code's classifier: suggested for runs nobody watches), bypassPermissions
  (Everything: any tool and command without asking, as the CLI with permissions skipped; said plainly once; on a shared
  Tern Server only its owner, or members when the owner allows it: Team → "Members may set an automation to
  Everything").
- **Its path** (each off unless asked for): plan first, a second Claude reviews, its own worktree, Tern's tools (as in a
  chat), keep ready (one Claude started before anything comes and reused by each run, so an answer takes seconds; an
  idle Claude costs nothing, it uses memory).
- **Its MCP servers** (`mcp`: connector ids): a run gets only those (`--strict-mcp-config`: no other MCP server of the
  machine, no claude.ai connector), their read tools allowed, and **what it may change** through them (`changes`, the
  outbox for tools): **send** (allowed), **ask** (Claude Code asks before each change; the run waits under Needs you
  with Open, the person answers in its chat), **never** (refused; the default). In Everything mode nobody is asked, so
  ask works as never there.
- **People** (optional): authors whose cards start work by themselves; a card from anyone else waits under Needs you
  ("From ben@…: start this?" with **Start** / **Skip**). **Only when** (optional): rules on the card's fields
  ("status is To do"), no model.
- Budget (`day_usd`, $20 a day by default, its looks included; beyond it its cards wait for the next day), `per_hour`
  (10 new runs an hour; the cards over it are kept and taken first later, never lost) and the machine's limits
  (Agents → Connectors → THIS MACHINE) are settings, never walls.
- **Variables** in configs: `${NAME}`, `${NAME:-default}` (as `.mcp.json`) or `{{NAME}}`.
- **Project checks as a Claude Code hook** (`tern_project_checks` with `as_hooks: true`, only when the user wants it):
  also written as a Stop hook in the project's `.claude/settings.json`, so the CLI and VS Code run them too for
  everyone in the repository; a failing check makes Claude go on once with what failed. `as_hooks: false` takes it out.
- What it never does: take a card twice (each card id and version is noted once, kept across restarts); start a card
  that fails its rules; start anything from a look that ended after it was turned Off or deleted; run more than the
  machine's limits at once (the rest wait their turn); merge anything (a run ends at To review).
- **A web address automation**'s page shows its address (`http://<machine's address>:<webhook port>/hook/<token>`) and
  secret with **Copy address** / **Copy secret** (to its maker and the machine's owner: Copy secret asks the machine
  for it when tapped; it is never in the list a device loads). The caller sends the secret as `X-Tern-Secret`, signs
  the body as GitHub does (`X-Hub-Signature-256`), or as Standard Webhooks does (`webhook-id`, `webhook-timestamp`,
  `webhook-signature` over id.timestamp.body). A call more than 5 minutes old is refused; a repeat of the same delivery
  is not taken twice.
- **The trail**: on an automation's page, tapping a run shows what happened, when: each stage, a permission denied, who
  decided (`agents_trail` {id}; kept in `agents/trail/<run>.jsonl`, never rewritten).
- **Budgets of a run**: a run may cost $5 (the machine's setting `run_usd`); then it stops and waits under Needs you:
  "Reached $5.00 for this run: go on, or stop" with **Go on** (as much again) and **Stop**. A person's month
  (`person_month_usd`, 0 = none): their new runs wait. `agents_usage`: this month's runs and cost per person and per
  automation.
- Who may use what (a shared machine): a connector and an automation are their maker's; the machine's owner may use
  and change all. Another member can neither try a connector, nor use it in an automation, nor start an automation by
  hand, nor see a webhook's address and secret, nor see what waits in its outbox.
- Claude: `tern_automate` ops list, save, folder_write, folder_list, folder_read, run, delete, runs, task {text,
  title}, connector_add, connector_save, connector_try, connector_delete, ideas, save_idea {title, words, share},
  delete_idea {idea}, pause_all, resume_all. On / Off and Approve are the person's only (asked of Claude, it says so).
  What Claude saves is **Off** (also when it changes one that was On).

## The Agents view (what the user sees)

(0.8.0) One list of all the work, in every project and on every connected machine, by what it needs.
- Left (0.10.0; 0.13.0): **Inbox** (with "N need you", "N to review" and how many work), then one **AUTOMATIONS**
  list with "Pause all" / "Resume all" on its header: each automation with a dot (green on, grey off) and in words
  when it runs ("Every day at 09:00", "Every 30 s, its program looks", "When a session of the project finishes",
  "Off", "Paused", or its error in red). Grouped under each machine's name ("this device", "Home Server") only when
  automations live on more than one place. Then **New automation**, and each machine's **Connectors (N)** (with "N to
  set up" when an old one needs setting up again) and **Variables**. (The TEAM list, "manager" and "Helpers" are gone:
  a session another one handed a task says "for <that session>" on its row.)
- Runs (the start page), top to bottom:
  - **New task**: a box "New task: what should Claude do?", where it starts (a tap moves to the next project, "shop ·
    this Mac" or "shop · <server>"), "Own worktree", Start (↩). It becomes a new session there, its words the first
    message, working in the background. On a server, and on this Mac through its engine (0.8.0), it is planned,
    worked on in its own worktree, checked and reviewed, and goes on when the laptop or Tern is closed.
  - **Needs you**: each waiting session of every project with the question itself — "May it use Bash: npm test?",
    the plan, the question card's question; a question with choices has them as buttons — answered right there:
    Allow / Deny / Approve, or Open; a run of a machine waiting for an answer (Open / Stop), at its budget (Go on /
    Stop), a card from someone not on the list (Start / Skip), a connector to approve (Approve).
  - **Working**: each working session of every project with where
    it runs ("shop · this device"), its task, current action, time and cost; finished work Tern is checking.
  - **To review**: finished work of every project (what the Inbox was), one row each with where it ran, the files and
    Tern's checks (and the project's checks line with "Change"); tapping a row shows its project and opens it: what was
    asked, the report, the files, "VERIFIED BY TERN", Show changes, Approve and merge / Approve and commit / Approve,
    Open pull request / Push to pull request, Fix CI, Send back…, More… (Review with a fresh Claude, Open its session,
    Run the checks again, Dismiss). Keys j / k, ↩, a, r, e, c work there.
  - **Done**: "today N" and Show / Hide (approved, merged, committed and sent work).
- **Runs on a machine that runs them** (0.8.1: a Tern Server, or a Mac with Tern, updated): New task in a project there
  does not just open a session: it becomes a **run** in that machine's queue, which goes through one fixed path with
  no device connected — **Take** (it waits its turn: 3 runs at once on the machine and 2 per person by default; "N
  waiting their turn: …" under Working), **Plan** and **Work** (one session in its own worktree writes a short plan,
  then does it and reports), **Check** (it waits for the project's own checks and their fix rounds, and follows the
  fixed work; at most the checks' own time limit for each round plus 10 minutes, 30 minutes or more), **Review** (a
  second, fresh Claude, 20 minutes and $1 at most, with no MCP server,
  read only, another model — Sonnet by default — answers READY or NEEDS CHANGES with file and line; needing changes
  goes back to the worker once), **Result** (the verdict joins the proof under "Reviewer (a second Claude):" and the
  run is To review). A working run's row shows the six stages with the current one lit and its cost; a run that works
  (Plan, Work) longer than its time limit (60 min) is stopped, and a run whose Claude ends before it finishes (a crash,
  the machine restarting) ends as failed with the reason. Under **To review** each finished run of a machine has
  **Done**, **Open** (its project and chat) and **Discard** (asks first; its worktree is removed); approving or
  dismissing its row where the project is open marks the run Done too. A run that waits for a permission or a question
  is under **Needs you** with **Open** (Allow / Deny in its chat) and **Stop**; after 24 hours without an answer it is
  stopped. New task
  gives a server's run its **Own worktree** by default (the switch turns it off). A run's session gets none of Tern's
  own tools and never skips permissions, also when a device opens its chat (a device cannot switch it to bypass or
  change its role). Nothing merges by itself: a person approves at the end. A member of a shared
  machine sees their own runs, automations, usage and the connectors they may use; its owner sees all. Claude: `tern_automate` op runs (the machine's runs) and task
  {text, title} (starts one in the current project). Runs are kept in `agents/runs/<YYYY-MM>/<id>.json` under the
  server's folder.
- **Proof for all work** (0.8.1, on such a machine): a chat turn that changed files, in a project with checks set, gets
  Tern's checks and a To review row ("<session> · changed N files"), as a task's work does; one row per session until
  it is reviewed (a later turn updates it).
- The rail's Agents button shows one number: what needs you and what is to review, over every project (amber when
  something needs you). (0.10.0) It also counts what waits on This Mac's engine and your machines (a run to review or
  waiting for an answer, a run at its budget, a connector to approve, an outbox card to send or start), from their
  lists read every half minute while Agents is not open. ⌥⌘I and `tern_open` "agents:inbox" open the list; "agents:session:<title>" opens that
  session's chat beside it.
- **An automation's page** (0.13.0): its name with an **On / Off** switch, **Run now** and **Delete** (tap again to
  delete); **WHAT IT DOES** in plain words (when · in <project> on <machine>, then its own words, the MCP servers it
  uses and what it may change, who starts it by themselves); its last error in red; "Off: turn it on with the switch
  above when it looks right."; **ITS FOLDER** with **Approve** when it has programs; **BUDGET** ("Today $1.25 of $5.00
  a day · at most 10 runs an hour", and what a look or a timed run costs a day); a web address automation's address
  and secret; **RUNS** (each with its status dot, title, note, cost and when; tap for its trail); **Ask Claude to change
  it** (the project's Agents setup session, with the automation named).
- **New automation** (0.13.0: one page, no form): "Say what should happen and when.", a box for the words and **Set it
  up** (⌘↩: the project's "Agents setup" session asks what is missing, builds it, tells a short summary with its cost
  and saves it Off for you to turn on). For a project on this device whose background tasks are off: "Automations of
  this project run in the background, which is off." with **Turn it on**. Below: **Ideas** with **Suggest more** (Claude
  looks at the project — how it builds, tests and ships — and at the MCP servers it really has, keeps 3–5 ideas with
  save_idea, and asks which to build; it builds nothing yet); the kept ideas (by the user or Claude: the title, the
  words, "shared in the project" for the project's ones, × removes it); **Examples** (built in, none needs a particular
  app: nightly review, a second look at finished work, weekly dependency updates, flaky test hunt, docs that no longer
  match the code, new issues → a worker, bug reports in my team's chat → tasks, release notes draft, webhook → a task,
  files changed → checked). Tapping an idea puts its words in the box to change before asking Claude. Ideas are kept
  with the user's settings, or with share true in the project's `.tern/automation-ideas.json` (commit it and the team
  sees them too). Claude: `tern_automate` op ideas, save_idea {title, words, share}, delete_idea {idea}.
- The chat's own "/agents" screen (Claude Code's sub-agents) is titled "Sub-agents"; it is a different thing.

## Variables, sign-ins and setting things up (0.8.1)

**How Claude sets things up (rule):** on the machine that does the work, Claude does it itself — installs a CLI there
if it is missing (Homebrew on a Mac; `~/.local/bin`, npm or a release download on a server; sudo in a codespace),
adds an MCP server, or uses the service's API through `tern_http`. The person may be on a tablet: Claude never asks
them to run a command, open a terminal, or edit a file. The person only fills in a form, signs in on a sign-in card,
or taps Approve.

**Variables** (Agents → **Variables** of a machine, under its Connectors): named values on that machine —
`GITHUB_TOKEN`, `JIRA_URL`, `JIRA_TOKEN` — each **secret** (never shown again, only replaced) or **plain** (a URL,
readable), with a description, when it was set and by whom, which connectors use it, and the hosts a secret may go
to. **Replace**, **Remove** (asked first), **Add a variable** (name, value, Secret / Plain, what it is for).
- Claude: `tern_vars` op `list` (names, kinds, descriptions, what uses them; plain values; never a secret's value),
  op `request` {fields: [{name, secret, desc, help}], why} — a **form card** on the person's device (in the chat above
  the message box, and under Needs you on every device), each field with **Paste**, "Where do I get this?", **Save**
  and **Not now**; the values go from the device straight to the machine, never to Claude or the chat. op `describe`.
  Claude lists first and reuses a name that fits.
- Used as `{{NAME}}` in an MCP server's args, env and headers (`tern_automate` connector_add / connector_save), in a
  webhook's headers and in an automation's programs (`vars`): Tern fills them in on the machine only when that program
  starts, and only for it. Never in Claude's own environment, its commands, its config files or a prompt. A
  connector's `secrets` list (names) is given to its server as environment variables of those names. A name that is not set stops the program: "… needs
  JIRA_TOKEN — not set on this machine".
- **Approve:** a connector Claude made or changed so that variables would go to a program or an address nobody
  approved shows "Approve the connector …? It would give JIRA_TOKEN to …" under Needs you, with the program and its
  arguments, or the server's command, environment and headers, as written; it does not run until then. Only the
  machine's owner approves (a member's connector waits for them), and the Approve counts only for what was shown (a
  change a moment later waits again). A script changed after its Approve waits again too (its content is part of
  what was approved). Connectors the owner saves in the form are approved by that. A token typed into a connector's
  config instead of `{{NAME}}` is refused. An MCP server gets its values only through a one-time pass Tern hands to
  each run: Tern's helper run by hand from a command gives nothing.
- `tern_http` {method, url, headers, body}: `{{NAME}}` only in headers (never in the address or the body, where it
  could be stored at the host and read back; no Range or Host header). Tern makes the call on the machine and returns
  the status and the body (20 KB) with every secret masked. A secret goes only to its hosts, never to this machine or
  a private address; the first time it would go to a host, every device of the owner shows "Send a secret to a
  website? Claude's call would send GH_TOKEN to api.github.com" with **Allow api.github.com** / **Don't allow**.
- Kept in the machine's `agents/vars.json` (0600, its folder 0700), with an audit log of every set, replace, remove,
  approval and use (names, never values). Claude's sessions there (and chats on this Mac, for its engine's folder)
  are denied reading or changing Tern's folder: Read, Edit, and Bash commands that name it. Secrets are masked (also
  in base64, URL, hex and JSON form) in everything Tern writes down or shows, connectors' answers and errors included.
  A name or value that looks like a token is always kept as a secret, whatever a form said. The connectors' secrets
  of before 0.8.1 became variables of the same names (a connector keeps its own value where two differed).
- Only the machine's owner sets, replaces and removes them, sees what Claude asks, and answers it; others let in see
  the names.
- **The limit (said plainly):** Claude runs as the same user as Tern on that machine. Tern keeps values out of
  everything Claude is given and blocks the usual ways to Tern's folder, but a command written to get round the rules
  could still read a file that user can read. For a machine where that matters, run Claude as another user (planned
  for Tern Server) or keep the tokens narrow (one repository, read only) and short-lived.

**Sign-in cards** (`tern_signin`): for a tool that signs in through a browser, Tern runs the sign-in on the machine in
a terminal of its own and shows a card on every device: what signs in, Claude's reason, the code (large, **Copy
code**), the link with its domain plain to see (**Copy code and open** / **Open**: the device's own browser), a field
"Paste the address the browser ended on, or the code it shows" with **Send**, and **Cancel**. It answers the tool's
"Press Enter" itself, and closes everywhere when the tool says it is signed in. Known: `gh` (GitHub CLI), `glab`,
`gcloud`, `az`, `aws` (sso), `vercel`, `wrangler`; another command shows "Sign this machine in? Claude wants to run …"
first (**Run it** / **Don't allow**). Claude learns only signed in, failed or cancelled. A sign-in has 15 minutes.

## This Mac's engine (0.8.0): the projects on this Mac work like a server's

A project on this Mac gets the same as a project on a Tern Server, from the same code: a **New task** is planned,
worked on in its own worktree, checked, reviewed by a second Claude and waits under To review; its **automations** and
**connectors** (under AUTOMATIONS, "this device" when grouped) run there. It runs in **Tern's engine on this Mac**: Tern
itself started a second time without a window (`Tern --server`, folder `~/.tern/native/engine`), reachable only from
this Mac (127.0.0.1, UDP 47488; its webhooks on 127.0.0.1:47489), with one device let in: this Mac's Tern, as owner.
Claude runs there with this Mac's own Claude login, as in a chat.

- **It starts only when used:** the first New task of a project on this Mac, or New automation, starts it ("Starting
  Tern's engine on this Mac (once)…"); from then on it starts with Tern. Someone who never uses them never has it.
- **It goes on when Tern is closed** while a run works or an automation is On; with neither and no window for 10
  minutes it stops by itself. After Tern updates it restarts on the new version as soon as nothing runs in it.
- A run's session shows in the project on this Mac with the other sessions (its folder is the engine's, so it runs
  there): open it, answer it, stop it as any chat. Open on a run's row shows that project and that session.
- **Off:** Settings → General → "Run tasks in the background" (On / Off). Off: New task of a project on
  this Mac is a plain chat, and its automations cannot run (New automation says so, with **Turn it on**). Off also pauses the
  engine's automations (On resumes them) and makes the sessions it ran this Mac's own again (a next message resumes
  them in the chat). (0.10.0) Off reaches the engine even when it is still starting or its link just dropped (it waits
  for it, up to a minute and a half), stops the sessions it still runs for this Mac's projects first ("Stopped N
  background sessions: they go on here"), and only then hands them back, so one conversation never runs twice. If the
  engine does not answer, the window says so ("The background engine did not answer…"). A task the engine cannot start (it does not answer) also becomes a plain chat, and says why.
- A task of a project on this Mac takes the project's checks along (To review → the checks line), so the engine
  runs them as a server runs its own.
- About 70 MB of memory while it runs (no window, no editor, no language servers); the Claude of a run is what costs,
  as for a chat.
- (0.10.0) Its sessions (a run's, a team task's) and its Claude steps use the project's Claude account and network as
  the window chose them, from every Tern window's projects; an automation whose project's tab is closed follows the
  defaults (Settings → Claude → Account, Settings → Network).
- Limits: it runs while this Mac is on; after a restart of the Mac it starts again when Tern is opened.

## Connectors: plain MCP servers (0.8.2, 0.13.0)

A **connector** is how the machine's automations reach something outside: an MCP server, written as every MCP app
writes it (Claude Code's `.mcp.json`, Codex's `mcp_servers`): a local one `{command, args, env}` or a remote one
`{type: "http", url, headers}`. Tern keeps the machine's list and hands a run the servers its automation names (today
to Claude Code with `--mcp-config` and `--strict-mcp-config`; another agent's config would be made from the same list).
Tern adds only what an agent's config cannot hold: the secrets stay on the machine (`{{NAME}}` variables filled in when
the server starts, never written into a config: Tern starts a local server through its own wrapper, `--tern-connector
run <id>`, and gives a remote one its headers the same way, each with a one-time pass for that run), which tools runs
may use (reads allowed; changes by the automation's send / ask / never), and the outbox (a card from someone not on an
automation's list waits for a person).

- **Agents → Connectors (N)** of a machine: **Add**: one box, "Paste its URL, its command (npx -y …), a claude mcp add
  line, or its JSON", and **Add** (↩). It takes what a README gives, for any app: a URL (`https://mcp.notion.com/mcp`),
  a command (`npx -y @modelcontextprotocol/server-github`, `KEY=value` words before it become its env), Claude Code's
  or Claude Desktop's or Cursor's `{"mcpServers": {…}}`, VS Code's `{"servers": {…}}` (comments allowed), Zed's
  `{"context_servers": {…}}`, one entry `{"command": …}` or `"name": {…}`, a `claude mcp add …` / `claude mcp add-json`
  / `codex mcp add …` line, or Codex's TOML `[mcp_servers.<name>]`. The name comes from it (github, notion), else the
  machine names it. A token typed into it (an env value under a name like TOKEN / KEY / SECRET / PASSWORD, an
  Authorization header, an argument that looks like a token) is taken out: it becomes a secret variable of the machine
  (the owner's; a member's paste with a token is refused) and the entry says `{{NAME}}` ("Bearer {{SENTRY_TOKEN}}").
  What could not be read is said, and the pasted text comes back to fix.
- **Ask Claude to set one up**: Claude finds the app's official MCP server, adds it, asks for its token with a form
  (never in the chat), tries it and tells its tools.
- Each connector: its name and entry (command and arguments, or address), **Try it** (Tern starts it once on the
  machine, as a run would, and lists its tools, each marked **reads** or **changes** — the tool's own readOnlyHint,
  else its name: get / list / search / read… — with **Use this list**: its reads are allowed for runs, its changes only
  where an automation allows them; until its tools are sorted this way, only automations whose changes are "send" get
  the server at all (with "ask" or "never" nothing would hold its changing tools back); a remote server is asked over
  Streamable HTTP; the older SSE transport is not tried), **Remove** (tap again; automations that used it lose it), each variable it gets with "set" / "not set", a
  hidden box and **Set** (the owner sets a variable of the machine, reused by name in Variables; a member a value for
  this connector only; never shown again), and "Reads: … · changes: …".
- **Approve**: a connector Claude made or changed that gets a variable waits under Needs you ("Approve the connector
  …? It would give GITHUB_TOKEN to the MCP server npx -y …") until the machine's owner approves what was shown (see
  Variables).
- **Connectors of before 0.13.0** (Tern's own kinds: a command speaking verbs, a web address Tern POSTed to) are gone.
  The machine converts them when it reads them: one whose command or address is an MCP server (it says mcp) becomes
  one (and waits for an Approve again when it gets a variable); any other stays in the list with its name and "Needs
  setting up again as an MCP server…" (amber; "N to set up" on its row), is never tried or given to a run, and can be
  removed. An automation whose cards came from one ("A connector's cards") says "A connector's cards are gone: ask
  Claude to change it". Replies held for one in the outbox are not sent (Drop removes them).
- **Tell me while I am away** (0.8.4; 0.13.0 a webhook): a **webhook address** (a chat's incoming webhook — Slack,
  Teams workflows, Discord, Mattermost — or a script of yours), **To** (optional) and **Quiet hours** (22:00-07:00),
  **Save**. When this device is not connected, a run that needs you, is ready to review or failed is said there once:
  Tern POSTs `{"text": "shop · Fix login: needs you — …", "to": …, "verb": "send"}` (with Tern's own HTTPS; https, or
  plain http only to the machine itself). Headers may use `{{NAME}}` (a token kept as a variable); a token typed in is
  refused. Quiet hours hold all but Needs you. A web connector chosen there before 0.13.0 still works: its address and
  secret are read from it. A reply typed there approves nothing.
- **THIS MACHINE** (its owner): runs at once (1, 2, 3, 5, 8), "A second Claude reviews", "Sandbox for runs" (Claude
  Code's Bash sandbox: commands stay in the run's folder; a build that writes elsewhere may need its folders listed).
- **Keep my key on this server** (Settings → Remote → each server: **Keep it there**): the key is stored on that server
  (`agents/keys.json`, readable only by it), so its runs and automations go on after it restarts; without it the key is
  in its memory only and they wait until a device of yours connects.
- Everything stops at once: **Pause all** (`auto2_pause` on each machine the user owns): no look, no webhook, no queued
  run and no Run now starts until Resume all; its message says where ("Paused: this device, Home Server") and names
  machines it could not reach ("not reached: …"). Files on the machine, all under `agents/` (readable only by the
  machine's user): `connectors.json`, `vars.json`, `automations/<id>.json` and `<id>/`, `seen/<automation>.log`,
  `held/<automation>.jsonl`, `outbox/`, `trail/`, `notify.json`.
- A look ("Let Claude look") reads with that MCP server's read tools only, no built-in tools: it reads outside text,
  and reading and sending together could send a file away.

## Limits

- Automations run on a machine that stays on: this device's background engine runs while this device is on (and
  starts again when Tern opens after a restart); a Tern Server always.
- A Claude look costs a small Claude call each time; a check or a monitor program costs nothing: prefer them.
- A web address needs the machine reachable from outside (this device's engine listens on 127.0.0.1 only: an outside
  service needs a tunnel).
- Worktrees for workers only for projects on this Mac; on another Mac workers share the project folder.
- A session busy with a task gets the next one when it finishes (one task at a time per session).
- Closing a worker's tab (or `tern_session_close`, `tern_task_cancel`) cancels its open tasks: whoever handed them
  gets a "cancelled" report.
- Quitting Tern (or a crash) while a task of the window works: on the next start it ends as failed, "Interrupted: Tern
  was closed while this was working" (in the Inbox; the manager is not woken); send it again. Tasks still waiting are
  handed out. Runs and automations on a machine go on.
- Changing a working session's model, mode or effort (`tern_session_update`) waits for its turn to end.
- (0.10.0) Inbox rows: the automation that made it (else where it ran), and an arrow: a row opens to Approve, Send
  back… and the rest. A question of an older window automation left in the Inbox can only be dismissed.
