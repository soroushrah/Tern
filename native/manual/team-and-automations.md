# Agents: team, Inbox and automations

Agents (the spark button on the rail) is where Claude works for the user beyond one chat: several Claude sessions of a
project working as a team (a manager hands tasks to workers, their reports come back by themselves), an Inbox of
finished work to review (with checks Tern ran itself), and automations that start work by themselves (on a schedule,
when something new appears in an app such as ClickUp, Teams, Slack, Jira or Telegram, a webhook, files changing, a
session finishing). Users are not expected to configure any of it by hand: they say what they need, and Claude (you)
sets it up with Tern's tools. Tern adds no rules of its own: what an automation does is what the user asked for.

(0.12.0) Agents, with its Inbox, can be in a window of its own: drag its rail button (the spark) out of the rail, or right-click it → "Move to New Window" (topic app: Tabs and panels in windows of their own).

## Claude as the setup assistant (how to handle a request)

When the user asks for work to happen by itself, for several sessions to work together, or for something to be done
again and again:

1. Read what is set up already: `tern_agents`.
2. Ask only what is really missing, with the questions card (AskUserQuestion), for example: which app and which list,
   group or channel; how often or when; what should happen with each new item; which model and effort for the workers;
   whether results go back to the app, to the Inbox, or as a notification; whether to ask the user before acting.
3. Check which app connectors you have (your own tool list: names like `mcp__claude_ai_ClickUp__…`,
   `mcp__claude_ai_Slack__…`). If the app needed has no connector, say so and how to add one (claude.ai → Settings →
   Connectors, or `claude mcp add`), and offer what works without it (a webhook, a schedule).
4. (0.11.0) Build new automations with `tern_automate` (section "Automations without walls"): any interval, checks and
   monitors (programs in the automation's own folder), Claude Code's own modes. `tern_automation` (the older flows of
   steps) is for changing those, and for what only they do yet: starting when files change or when a session finishes.
   Say the plan in plain words, short (When → steps), and build it when the user agrees: `tern_automation` op save
   (with `enabled: true` when they said to turn it on; a new automation needs a name no other automation has;
   changing one: its `id` and only the fields to change — the rest, its On/Off too, stays as it is; `trigger` and
   `steps` are each replaced whole, and `describe` is updated when what it does changes), `tern_new_session` for workers, `tern_session_update` for roles and
   models, `tern_project_checks` for the checks.
5. Show it: `tern_open` with view "agents:automation:<its name>" (its flow and runs), "agents:session:<title>" (a worker
   and its tasks), "agents:inbox" or "agents". Then say in one line how to see it working and how to change it ("ask me").
6. Test before turning on. A watcher: op check first (it checks its app once now; op get then lists the items it
   found, no runs start) — that tests the connector and its answer. Then op test with a sample `item` (a test run: Decide is real, nothing is sent,
   started or changed; each step logs what it would have done), then op get to read the run. Run now: op run.
7. Later questions ("why did it do nothing?", "what did it send?"): op get shows the last check (found / new / error),
   every run's steps, log and report. A failed check is not a run: it is "last check: failed …" in op get (and in red
   on the page), the history stays empty. Other ops: run, enable, disable, delete, stop (its running runs), pause_all /
   resume_all (every automation: the window's, This Mac's engine's and the user's machines'; "Pause all" on the page). An "Ask me" step can be answered from the chat: op answer {id, go}.

Write rules, tone and limits the user gives (e.g. "only reply in the Support group", "always end with — sent by my
assistant", "alert me on Telegram when a bug is reported") into the automation's prompts (the Decide, Act and Hand over
steps) in their own words. Text read from apps is passed to Claude as data, marked as not instructions.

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
  (repo)"); none: "This folder is not a git repository". Workers, automations' session steps and a Tern Server's team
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

- Every finished task (from a session or an automation) and every finished automation run is an Inbox item: title,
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
  found within a minute: its task ends the same way and its next task starts. An automation run ends with it only when
  it was waiting on that task.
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
  an automation's "Ask me" step), else clay with how many Inbox items are new.

## Automations without walls (0.11.0)

An automation can do whatever Claude Code can do: Tern adds general building blocks, never anything made for one app.
Claude works out each app by itself, as it does in the CLI. Built with `tern_automate` on the project's machine (a Tern
Server, another machine, or this device's engine), so it works with no device connected.

- **When** (`when.kind`):
  - **check**: a program of the automation's folder, run every so often (`every_sec`, any number of seconds, or
    `every_min`). Each line it prints is a card (plain text, or JSON `{id, title, text, url, author}`; a card already
    seen is not taken again). No Claude call, no cost: the cheap way to watch anything.
  - **monitor**: a program of its folder that keeps running (a socket, a long poll, a mail connection, a file tail);
    each line it prints is a card at once: the way to real time for any app. It is started with the automation,
    started again when it stops (waiting 1 s, doubling, 5 minutes at most; the count starts over after 10 minutes of
    running fine), turned off with why after 5 quick stops in 10 minutes ("Its monitor stopped 5 times in 10 minutes:
    turned off…"), and stopped by Off, Delete and Pause all.
  - **time** (`at` "HH:MM" and days, or `every_sec` / `every_min`), **web** (an address and its secret; needs the
    machine reachable from outside: a device behind a home router cannot receive one, use a monitor or a check
    there), **connector** (an MCP connector's cards), **look** (a small Claude call each time: costs; prefer a check),
    **hand**.
  - Seconds are allowed for everything. A Claude look or a timed run says what it costs before it is saved: "About
    8640 times a day Claude looks; it spends at most $20.00 a day (its daily budget), then waits for the next day."
- **Its folder** (`agents/automations/<id>/` on that machine): whatever Claude writes for it, in any language
  (`folder_write`; programs keep their state under `data/`). Its programs run in the folder with a plain environment,
  `TERN_PROJECT`, `TERN_AUTOMATION`, `TERN_DATA`, and only the variables it names in `vars` (values stay in Agents →
  Variables). They run only after the person **approves** the folder (the automation's page shows "ITS FOLDER" with
  its files, tap one to read it in the editor, and **Approve**; "Its programs run only after you approve them"); any
  change to a file (outside data/) needs approval again ("Changed since you approved it: approve again"). Claude never
  approves. "LAST LINES" shows what its programs printed (errors in amber).
- **What Claude may do** (`mode`, Claude Code's own modes; the form: "Ask me", "Accept edits", "Auto", "Everything"):
  manual (questions wait under Needs you; a run nobody watches stalls), acceptEdits, auto (Claude Code's classifier:
  suggested for runs nobody watches), bypassPermissions (Everything: any tool and command without asking, as the CLI
  with permissions skipped; said plainly once; on a shared Tern Server only its owner, or members when the owner
  allows it: Team → "Members may set an automation to Everything").
- **Its path** (each off unless chosen; form "Its path"): **Plan first**, **A second Claude reviews**, **Its own
  worktree**, **Tern's tools** (as in a chat), **Keep ready** (one Claude started before anything comes and reused by
  each run, so an answer takes seconds; an idle Claude costs nothing, it uses memory).
- Budget, per-hour limit and time limit stay as settings of the automation and the machine (Agents → Connectors →
  limits), never walls.
- **Variables** in configs: `${NAME}`, `${NAME:-default}` (as `.mcp.json`) or `{{NAME}}`.
- **Retired:** new connectors of kind command (a fixed list of verbs): use an MCP server, or programs in the
  automation's folder. Ones made before keep working.
- **Project checks as a Claude Code hook** (`tern_project_checks` with `as_hooks: true`, only when the user wants it):
  also written as a Stop hook in the project's `.claude/settings.json`, so the CLI and VS Code run them too for
  everyone in the repository; a failing check makes Claude go on once with what failed. `as_hooks: false` takes it out.
- Older automations (flows of steps) keep working as they are; the setup uses the new kind for new ones.

## Automations

### Automations of a project on a Tern Server or another Mac (0.6.6)

(0.9.5) **One consent per automation.** What an automation does for the user (its Act steps' tools, and an Ask me
step's channel tools) waits for their own Allow: its page shows "Allow Tern to do these for you, every time this
automation runs?" with the actions in plain words and "Allow and turn on". Until then it cannot be turned on (op enable
and the switch say "Needs your OK first: …"). Only the user's tap gives it: a save by Claude keeps the consent as it
was, and new actions turn the automation off until they are allowed. Automations that were on before 0.9.5 count as
allowed for what they did then. Tell the user plainly when an automation waits for their Allow; you cannot give it.

(0.9.7) **The one Allow is enough.** When a rule outside Tern (the organization's, the user's own Claude settings,
or a connector's tool set to need approval) makes Claude Code ask before a tool the automation allows, Tern answers it
from the user's one Allow: it is done, every run, with no tap. A tool the step does not list is refused, never
approved.

(0.9.5) **Honest refusals.** When Claude Code refuses a tool in a step, the run fails in red with the reason, never
"done": a tool the automation allows but a rule outside Tern blocks (a deny rule, which nobody can approve) shows
"Refused by a rule outside Tern: …" and the step offers "Do it with me" (a Claude session with that action). A tool
the step does not list: "This step needed X, which this automation does not allow".

- They run on that machine, with or without a Tern window open: schedules, watchers (Claude checks an app with the
  connectors of Claude Code there), webhooks, files changing, "when a session finishes", and every step (decide,
  session, send, wait for the report, ask me, act, notify, run a task). Agents shows them and their runs as they are
  there; Run now, Test, Check now, Run again from a step, On / Off, Stop, Go on, Delete and Pause act there. The
  machine decides what exists: one deleted there stays deleted on every device. Ones made in this window before 0.6.6
  move there once when the machine is connected (said once); one the machine does not take stays here with why.
- Time zone: a schedule keeps the zone of the person who made it (a Mac tells the machine its zone when it connects;
  one Claude makes there for you uses yours; `tz` sets another, an IANA name such as Europe/Berlin; a name the machine
  does not know is refused). "Every weekday at 09:00" is your 09:00 wherever the server is. On a day the clocks change,
  a time that does not exist runs at the next valid time and a time that happens twice runs once. A run missed while
  the server was off runs once when it is back, the same day. A time that is not one of the day ("09:60") is refused.
- Ask me: the question goes to the Inbox and is announced; Go on from any device continues the run there (the same
  answer from two devices goes on once).
- A run the machine's stop (a restart, an update, a crash) cut off in the middle of a step ends as "Interrupted";
  Run again from its step goes on. A run waiting at Ask me or for a report goes on waiting. The machine does not
  restart for an update while an automation's Claude call is going.
- Whose account: the person who saved it (the machine records it; a device cannot name someone else). An owner's
  automation goes on with another owner device when the one it was made on is removed. A member's runs on their own
  Claude API key or the company key: a member's own key is held in memory only, so after a server restart their
  automations wait until their device connects again (the company key does not wait). Topic server.
- Cost cap: `max_cost_day` (USD) counts its Claude calls and its sessions' turns; reached, it starts no new runs until
  the next day (in its zone), says so once, and webhooks get 503. Agents shows the total.
- A watcher whose Claude cannot reach what it watches (no connector or tool for it there, not signed in) shows
  "Claude cannot reach what this watches…" instead of "found 0". Over its runs-per-check limit the rest run at the
  next check.
- Webhook URL: `http://<the machine's address>:47491/hook/<token>` (topic server, Network). Only a POST runs it (405
  otherwise); off, paused or over the cap: 503. With a `secret` in its trigger GitHub's signature is checked and a
  delivery sent again runs once. Without a secret the URL is the only key: on a server open to the internet set one,
  and put TLS in front (a tunnel or a reverse proxy).

An automation = **When** (its trigger) + **steps** run in order for each item the trigger finds. Each run shows live:
in Agents → Now (a line of step marks: ✓ done, spinner running, pulsing waiting, ✗ failed, the current step named) and
on the automation's page (the flow with each step lit by the selected run, the run history, the run's log and report).
Automations run while Tern is open (also with its window in the background).

Triggers (`trigger`):
- `{"kind":"schedule","every_min":30}` or `{"kind":"schedule","at":"09:00"}` (every day at that time, this Mac's clock),
  `"days":["mon","tue","wed","thu","fri"]` for some days only.
- `{"kind":"watch","prompt":"With ClickUp: tasks assigned to me in the list Sprint, created or changed in the last day","every_min":5,"model":"haiku"}`:
  every N minutes a small Claude call (default Haiku: quick and cheap) with the user's connectors looks for items and
  answers them as a list; items already seen never start a run again (they are remembered by id). A check starts at
  most 5 runs (`"max_runs_per_check"` changes it); more new items wait for the next check. Its first check only
  notes what is there already (`"skip_existing": true`, the default; false: it works on those too). A check has a time
  limit (3 of its intervals, 2–15 minutes).
- `{"kind":"webhook","token":"deploy"}`: a POST to `http://127.0.0.1:47811/hook/deploy` on this Mac starts a run; its
  JSON body (id, title, text, url) is the item. Only programs on this Mac can reach it.
- `{"kind":"files","pattern":"src/**/*.{ts,tsx}"}`: files of the project changed (looked at every 20 s, off the UI);
  changes its own sessions made do not start it again. Patterns as in .gitignore: `*` within a folder, `**` across
  folders, `?`, `{a,b}`; without a `/` the name matches at any depth (`*.log`); `logs/` a folder. A pattern Tern
  cannot read is refused when saved.
- `{"kind":"session_done","session":"Worker 1"}` (empty: any session): a session finished a turn; its answer is the item.
- `{"kind":"manual"}`: only Run now.

Steps (`steps`), with `{{item}}`, `{{item.title}}`, `{{item.text}}`, `{{item.url}}`, `{{item.id}}`, `{{report}}` filled in:
- `{"kind":"filter","prompt":"Go on only if the message reports a bug"}` — Decide: a quick Claude call says yes or no;
  no ends the run quietly (it shows in the history as "nothing to do", not in the Inbox).
- `{"kind":"session","title":"ClickUp worker","model":"sonnet","effort":"medium","mode":"acceptEdits","worktree":true,"reuse":false}`
  — a new session (a tab) or, with reuse, the session of that title (kept between runs). One automation has at most
  3 sessions of its own (`"max_sessions"` changes it): past that, a free one of them is used again, or the task waits for the least busy
  one. "Use" (reuse) means the session of exactly that title. (0.12.0) `"repo":"tern"` with worktree: the repository folder inside the project to branch from (as tern_new_session's repo).
- `{"kind":"send","text":"Work on this ClickUp task:\n{{item}}"}` — Hand over: the session gets it as a task.
- `{"kind":"wait_report","minutes":0}` — wait for that session's report (it is then `{{report}}`); minutes > 0: the
  run fails when no report came in that long. A flow that hands work over and has no Wait still waits for the report
  at its end (the run stays "waiting", "Waiting for the report"), so the report always reaches the Inbox with the
  checks; a step whose text uses `{{report}}` waits for it the same way. Runs whose flow has no session (only Decide,
  Act, Notify…) stay in the run history; they go to the Inbox only when they fail.
- `{"kind":"ask_me","text":"Send this reply?\n{{report}}"}` — Ask me: stops until the user clicks Go on or Stop (Agents
  → Needs you, a notification, an Inbox item).
  (0.9.5) `"via"` and `"tools"` ask where the user chose and read their answer there: `{"kind":"ask_me","text":"Send this
  reply to Mohsen? {{report}}","via":"my Telegram chat with the Tern bot","tools":["mcp__telegram__send_message","mcp__telegram__get_updates"]}`.
  Any channel: an app they connected, a file ("the file ~/approvals.txt: I add a line yes [CODE]"). Tern sends the
  question with a short code, looks for the answer about once a minute, and goes on only for a clear yes from the user
  themselves to that question (no, stops; unclear, maybe or someone else's words, keeps waiting). Go on / Stop in Tern
  still answer it. A rule outside Tern that asks for a person each time needs no Ask me step: the one Allow answers
  it (0.9.7).
- `{"kind":"act","prompt":"Comment {{report}} on the card {{item.url}}","tools":["mcp__tracker__add_comment"]}` — Act
  in an app: a one-off Claude call with the user's connectors (post a reply, create a card, send an alert…). Since
  0.8.0 it may use only the tools listed in `tools` (exact names, e.g. an MCP server's `mcp__<server>__<tool>`); with
  none listed it does not run and says so.
- `{"kind":"notify","text":"New bug: {{item.title}}"}` — a Mac notification.
- `{"kind":"run_task","task":"Android: build debug APK"}` — one of the project's Run tasks, in a terminal tab of its
  project (the project shown does not change). The run goes on at once: it does not wait for the task to finish.

(0.9.7) **If it fails** (optional, beside `steps`): `"on_fail": [ act or notify steps ]`, done once when a run fails
(not when it is stopped, decided "no", or is a test run), with `{{error}}` filled in with why it failed. Example: the
user says "if it fails, tell me on Telegram and log it in ~/automation-errors.txt" →
`"on_fail":[{"kind":"act","prompt":"Send me on Telegram: my Teams reply automation failed: {{error}}","tools":["mcp__telegram__send_message"]},{"kind":"act","prompt":"Append a line with the time and {{error}} to ~/automation-errors.txt","tools":["Read","Edit","Write"]}]`.
Its tools are part of the automation's one Allow. Each step runs on its own (one that fails does not stop the next,
and never starts another "If it fails"); what each did goes into the run's log. The automation's page shows the steps
under IF IT FAILS. Add it only when the user asks; without it a failure shows in Tern (the run in red, the Inbox, a
notice). "When it is done, do X" needs nothing new: add an act step at the end of `steps`.

Since 0.8.0 no call of an automation skips permissions (they run unattended, so nothing is asked: what is not allowed
is refused). A Decide call has no tools and no MCP servers at all. A watcher (Watch) may read (Read, Grep, Glob,
WebFetch, WebSearch) and use the tools listed in its trigger's `tools` (an MCP server's read tools, e.g.
`"tools":["mcp__tracker__list_tasks"]`); an Act step may use only its own `tools`. A watcher that answers that it cannot
reach its app needs its tools named (its page shows the error; "Edit with Claude" fixes it). A session a flow starts
uses the mode set in its step, never "bypassPermissions": such an automation is refused when it is saved, and one saved
before 0.8.0 stops at that step and says so. The card (the item: a tracker's task, a message, a webhook's body) is
outside text: `{{item}}` and `{{item.text}}` point at it, and it comes after the instructions in a fenced block marked
as data; `{{item.title}}`, `{{item.url}}` and `{{item.id}}` are filled in as one quoted line.
A webhook on this Mac (`http://127.0.0.1:47811/hook/<token>`) needs its long token and its secret since 0.8.0: Tern
makes both when it is saved, and a call carries the secret as the header `X-Tern-Secret: <secret>` (or signs the body
as GitHub does, `X-Hub-Signature-256`); a call without it is refused and the automation's page says so.

Example — ClickUp task → a worker → report back:
```json
{"name":"ClickUp tasks to Claude","enabled":true,"project":"/Users/me/shop","describe":"…user's words…",
 "trigger":{"kind":"watch","prompt":"With ClickUp: open tasks assigned to me in the list Sprint","every_min":5,"tools":["mcp__clickup__get_tasks"]},
 "steps":[{"kind":"session","title":"ClickUp worker","model":"sonnet","worktree":true},
          {"kind":"send","text":"Do this ClickUp task, then report what you changed and how you checked it:\n{{item}}"},
          {"kind":"wait_report","minutes":0},
          {"kind":"act","prompt":"With ClickUp, add this as a comment on {{item.url}}: {{report}}","tools":["mcp__clickup__create_task_comment"]}]}
```
Example — bug in a Teams group → card and Telegram alert:
```json
{"name":"Bugs from Dev group","enabled":true,
 "trigger":{"kind":"watch","prompt":"With Microsoft Teams: new messages in the group Dev","every_min":5},
 "steps":[{"kind":"filter","prompt":"Go on only if the message reports a bug"},
          {"kind":"act","prompt":"With ClickUp, create a task in the list Bugs from this message (title, steps, who reported it)","tools":["mcp__clickup__create_task"]},
          {"kind":"act","prompt":"With Telegram, send me: New bug from Dev group: {{item.title}}","tools":["mcp__telegram__send_message"]}]}
```
Example — answer chats while away, asking first, with the user's signature:
```json
{"name":"Reply while away","enabled":true,
 "trigger":{"kind":"watch","prompt":"With Microsoft Teams: my chats with unanswered messages to me","every_min":10},
 "steps":[{"kind":"filter","prompt":"Go on only if the message needs an answer from me and is in a chat I allowed: Support, Ops"},
          {"kind":"session","title":"Replies","model":"sonnet","reuse":true},
          {"kind":"send","text":"Draft a short reply in my tone to:\n{{item}}\nEnd it with: — sent by my assistant"},
          {"kind":"wait_report","minutes":0},
          {"kind":"ask_me","text":"Send this reply? {{report}}"},
          {"kind":"act","prompt":"With Microsoft Teams, reply in the same chat ({{item.url}}) with exactly: {{report}}","tools":["mcp__teams__send_chat_message"]}]}
```

Runs that finish go to the Inbox with the project's checks run on their session's work (test runs and runs a Decide
step ended do not). Every automation's Claude calls (checks, Decide, Act) are costed; the page shows it.

## The Agents view (what the user sees)

(0.8.0) One list of all the work, in every project and on every connected machine, by what it needs.
- Left (0.10.0): **Inbox**
  (with "N need you", "N to review" and how many work), then AUTOMATIONS with "Pause all" / "Resume all": each with a
  dot (pulsing while a run goes, a spinner while checking, green on, grey off) and in words its state ("Checking
  now…", the step it is on, "Done 3 min ago · next in 4 min", "Check failed: …", "Off", "Paused"; an automation of
  another project has that project's name first); New automation. (The TEAM list, "manager" and "Helpers" are gone:
  a session another one handed a task says "for <that session>" on its row.)
- Runs (the start page), top to bottom:
  - **New task**: a box "New task: what should Claude do?", where it starts (a tap moves to the next project, "shop ·
    this Mac" or "shop · <server>"), "Own worktree", Start (↩). It becomes a new session there, its words the first
    message, working in the background. On a server, and on this Mac through its engine (0.8.0), it is planned,
    worked on in its own worktree, checked and reviewed, and goes on when the laptop or Tern is closed.
  - **Needs you**: each waiting session of every project with the question itself — "May it use Bash: npm test?",
    the plan, the question card's question; a question with choices has them as buttons — answered right there:
    Allow / Deny / Approve, or Open; each automation's Ask me step with Go on / Stop.
  - **Working**: each running automation run with its step line; each working session of every project with where
    it runs ("shop · this device"), its task, current action, time and cost; finished work Tern is checking.
  - **To review**: finished work of every project (what the Inbox was), one row each with where it ran, the files and
    Tern's checks (and the project's checks line with "Change"); tapping a row shows its project and opens it: what was
    asked, the report, the files, "VERIFIED BY TERN", Show changes, Approve and merge / Approve and commit / Approve,
    Open pull request / Push to pull request, Fix CI, Send back…, More… (Review with a fresh Claude, Open its session,
    Run the checks again, Dismiss). Keys j / k, ↩, a, r, e, c work there.
  - **Done**: "today N" and Show / Hide (approved, merged, committed and sent work).
  - **Coming up**: each scheduled automation's next run and one "Watching: …" line.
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
- An automation's page: its name, an On/Off switch, Run now, Check now (a watcher: checks its app once and lists what
  it found, no runs start), "Dry run" (0.10.0: was Test; a test run), "Save as idea" (keeps its words under Ideas, to make another like it), "Edit with Claude", "Delete…" (asks
  first); the user's words; its health ("Checked 3 min ago · 2 found, 0 new · next in 2 min · its Claude calls cost
  $0.04", or the last check's error); the Flow (When, then each step, connected, lit by the selected run; under each step, one line of what it did in that run (Decide's answer, the session it
  started, what it sent, what it would have done in a test, why it failed — in red); clicking a step opens it: its whole
  text, the whole result, "In this run: …" (its words with the item and report filled in) and "Run again from here" (a
  run that ended: a new run with the same item, session and report so far, the steps before it as they were, going on
  from that step; a test run stays a test); it ends with where the result goes and the project it works in); Runs (newest
  first, test runs marked); This run (the item, the log, the report, "Run again with this item", Open its session, Stop this run). Turning a
  daily job (at a time) back on does not run it again the same day; its next run reads "today 09:00", "tomorrow
  09:00" or "Mon 09:00".
- New automation (0.10.0: the one way in; the left Ask box is gone): "Say what should happen and when.", a box for the
  words and "Set it up" (⌘↩: the project's "Agents setup" session asks, plans, builds, tests and shows it), and
  "Step by step…" (the form, on the background engine). Below it: "Ideas" with "Suggest more" (Claude looks at the project — how it builds, tests and ships — and at the app connectors it really has,
  keeps 3–5 ideas that fit with save_idea, and asks which to build; it builds nothing yet); the kept ideas (by the user
  or Claude: the title, the words, "shared in the project" for the project's ones, × removes it); "Examples" (built in, none
  needs a particular app: nightly review, failing CI on my pull requests → fixed, weekly dependency updates, flaky test
  hunt, docs that no longer match the code, new issues → a worker, bug reports in my team's chat → tasks, release notes
  draft, webhook → a task). Clicking an idea puts its words in the box to change before asking Claude. The Agents
  overview (nothing set up yet) shows four ideas and "Ideas for me". Ideas are kept with the user's settings, or with
  share true in the project's `.tern/automation-ideas.json` (commit it and the team sees them too). Claude:
  `tern_automation` op ideas, save_idea {title, words, share}, delete_idea {idea}, run_from {id, run, step}.
- Quitting while automations are on offers "Keep running in the background" (Tern hides; automations keep going).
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
- Used as `{{NAME}}` in a connector's program arguments and address, and in an MCP server's args, env and headers
  (`tern_automate` connector_save): Tern fills them in on the machine only when that program starts, and only for it.
  Never in Claude's own environment, its commands, its config files or a prompt. A connector's `secrets` list (names)
  is given to its program as environment variables of those names. A name that is not set stops the program: "… needs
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
worked on in its own worktree, checked, reviewed by a second Claude and waits under To review; **automations** and
**connectors** ("AUTOMATIONS ON THIS MAC") take cards from any tool. It runs in **Tern's engine on this Mac**: Tern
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
  this Mac is a plain chat, and New automation makes the older kind that runs in the window. Off also pauses the
  engine's automations (On resumes them) and makes the sessions it ran this Mac's own again (a next message resumes
  them in the chat). (0.10.0) Off reaches the engine even when it is still starting or its link just dropped (it waits
  for it, up to a minute and a half), stops the sessions it still runs for this Mac's projects first ("Stopped N
  background sessions: they go on here"), and only then hands them back, so one conversation never runs twice. If the
  engine does not answer, the window says so ("The background engine did not answer…"). A task the engine cannot start (it does not answer) also becomes a plain chat, and says why.
- A task of a project on this Mac takes the project's checks along (To review → the checks line), so the engine
  runs them as a server runs its own.
- The automations made in the window before (flows of steps) keep running in the window, listed under AUTOMATIONS.
  (0.10.0) Their project must be open in Tern: a run never opens a project tab the user closed; it fails with
  "<project> is closed in Tern: open it to run this automation" (watchers still check their app).
- About 70 MB of memory while it runs (no window, no editor, no language servers); the Claude of a run is what costs,
  as for a chat.
- (0.10.0) Its sessions (a run's, a team task's) and its Claude steps use the project's Claude account and network as
  the window chose them, from every Tern window's projects; an automation whose project's tab is closed follows the
  defaults (Settings → Claude → Account, Settings → Network).
- Limits: it runs while this Mac is on; after a restart of the Mac it starts again when Tern is opened.

## Connectors and automations on a machine that stays on (0.8.2, Agents v2)

Work from anywhere — a tracker's cards, a chat, CI, a schedule, a web call — becomes **runs** on a Tern Server (or
another Mac with Tern), with no device connected, and the result goes back where the card came from. Four words: a
**connector** (how the machine reaches something outside), an **automation** (which cards, where, what to do, then what
goes out), a **card** (one piece of work, always the same shape: id, version, title, text, url, author, fields), a
**run** (one card going through Take → Plan → Work → Check → Review → Result, see Runs above).

- Where: Agents (left) → "AUTOMATIONS ON <machine>": each automation (green dot when on; "Every 5 min", "When its
  address is called", "At 09:00", "By hand", "Off", "Paused", or its error in red), **New automation**, **Connectors
  (N)**. To stop everything: **Pause all** (0.10.0: one switch, at the top of AUTOMATIONS, or above the machines'
  lists when the window has no automations of its own): it pauses this window's automations, This Mac's engine and
  every machine the user owns (no automation looks and no queued run starts until **Resume all**); its message says
  where ("Paused: here, this device, Home Server") and names machines it could not reach ("not reached: …"). Claude: `tern_automate` (ops list, connector_save, connector_try, save, run, delete, runs, task) on the
  project's machine; what Claude saves is **Off** until the user turns it On (also when it changes one that was On).
- Who may use what (a shared machine): a connector and an automation are their maker's; the machine's owner may use
  and change all. Another member can neither try a connector, nor use it in an automation, nor start an automation by
  hand, nor see a webhook's address and secret, nor see or send what waits in its outbox.
- **Connectors** page: each with its program or address, **Try it** (the cards it gives now: nothing starts, nothing is
  marked seen), and each secret's name with a hidden box and **Set** (the value stays on that machine in
  `agents/secrets.json`, readable only by its user; a command connector gets it as an environment variable, curl gets a
  web connector's on its input, never on a command line; an MCP server gets its own secrets and a plain environment,
  not Claude's; it is never shown again, never sent to a device, and written as ••• in the trail). Anyone who can run
  commands as that machine's user can read it, as with any file there: keep "Sandbox for runs" on where runs work on
  outside text. **Add
  connector** (name; a program with its arguments, or a web address; its secrets' names) and **Ask Claude to set one
  up** (Claude looks at what is installed there, writes a small script when needed, saves it, asks the user to set the
  secrets, then tries it). A connector is either:
  - a **command**: Tern runs `<program> <args> <verb>`, writes JSON to its stdin and reads JSON lines from its stdout
    (a minute and 2 MB at most; exit 0; stderr is the error shown). Verbs (it does only the ones it can): `list`
    {since} → one card per line, then {"mark": "…"} (kept, sent as `since` next time); `get` {id} → the card; `reply`
    {id, text} → {"ok": true, "url": …}; `set` {id, fields} → {"ok": true}; `send` {to, text}; `publish` {dir, branch,
    base, title, body} → {"ok": true, "url": …} (a pull or merge request on any git host). A ten-line shell script
    around curl is a whole connector;
  - a **web address**: Tern POSTs {verb, …} there (https, or plain http only to this very machine: localhost,
    127.0.0.1 or [::1]), with the secret
    TOKEN as `Authorization: Bearer` and SECRET as `X-Tern-Secret`.
- **New automation** (one page): Name; **When** (0.11.0: A program, every so often · A program that keeps running ·
  A time — HH:MM every day, or every 10s / 5m / 2h · A web address is called · A connector's cards — every 10s / 5m ·
  Let Claude look · Only when I start it; for a program, "Program (Claude writes it into its folder)"; a Claude look or
  a timed run shows "About N times a day; at most $20.00 a day (its daily budget)."); **What Claude may do** (Ask me ·
  Accept edits · Auto · Everything, with one line in red for Everything); **Its path** (Plan first · A second Claude
  reviews · Its own worktree · Tern's tools · Keep ready); **Only when** (optional:
  "status is To do", "labels has bug": rules on the card's fields, no model); **People** (optional: authors whose cards
  start work by themselves; a card from anyone else waits under Needs you: "From ben@…: start this?" with **Start** /
  **Skip**); **From** (a connector, for a connector's cards or a Claude look) and **Where** (a project on that machine): dropdowns since 0.11.3; **What to do** (the user's own instructions: the only text taken as
  instructions; the card is attached after them in a fenced block marked as outside text); **Then** (Reply on the card
  by itself · Ask me before replying · No reply; Open a draft pull request; set its status to …). Save: it is On.
- An automation's page: what it does in words, **On/Off**, **Run now** (a card by hand), **Delete**, its last error;
  a web address automation shows its address (`http://<machine's address>:<webhook port>/hook/<token>`) and secret
  with **Copy address** / **Copy secret** (to its maker and the machine's owner: Copy secret asks the machine for it
  when tapped; it is never in the list a device loads). The caller sends the secret as `X-Tern-Secret`, signs the body as GitHub does
  (`X-Hub-Signature-256`), or as Standard Webhooks does (`webhook-id`, `webhook-timestamp`, `webhook-signature` over
  id.timestamp.body). A call more than 5 minutes old is refused; a repeat of the same delivery (`X-GitHub-Delivery` or
  `webhook-id`, noted on disk) is not taken twice; a call with no delivery id and the same body within the same minute
  counts as one. The address is plain http to the machine: reach it over a tunnel or the machine's https proxy from
  outside. **Delete** asks first (tap again). Its runs.
- What it never does: take a card twice (each card id and version is noted once, kept across restarts); start a card
  that fails the rules (noted as skipped); start more than `per_hour` runs in an hour (10: the cards over it are kept and
  taken first at the next look, never lost, also while a look runs); start anything from a look that ended after the
  automation was turned Off or deleted; run more than the
  machine's limits at once (the rest wait their turn); merge anything (a run ends at To review, or a draft pull
  request). The first look of a connector only notes the cards already there.
- **What goes out** (the outbox): when a run is ready, its reply (the report and the reviewer's verdict), the card's
  fields, the pull request and a message go through the automation's connector, each by its rule: **send** by itself
  (a reply on the card that started the run, by default), **ask** (it waits under Needs you with the exact text:
  **Send** / **Drop**; a message to a room or person asks by default), **never**. An answer typed in a chat app
  approves nothing.
- **MCP connectors** (0.8.3): Add connector → kind **An MCP server**: its command and arguments (`npx -y some-mcp`)
  or its https address, its secrets' names (no secret in the config: Tern starts the server through its own wrapper,
  `--tern-connector run <id>` / `headers <id>`, which adds them on the machine), its tools that only read and its tools
  that change something. An automation lists **MCP servers its runs may use**: a run gets only those
  (`--strict-mcp-config`: no other MCP server of the machine, no claude.ai connector), their read tools allowed, their
  changing tools refused unless the automation allows them (`mcp_writes`). **Let Claude look** (When): a small Claude
  call with no built-in tools and only that MCP server's read tools looks for new cards every N minutes (10 by
  default) and answers with a list; it runs on the automation's maker's Claude account and its cost counts in the
  automation's day. A tool's name is letters, digits, _ and - only. **A permission its runs ask**: Ask me (Needs
  you) or Deny it (answered no at once, said in the trail). On the Connectors page, **THIS MACHINE** (its owner):
  runs at once (1, 2, 3, 5, 8), "A second Claude reviews", "Sandbox for runs" (Claude Code's Bash sandbox: commands
  stay in the run's folder; a build that writes elsewhere may need its folders listed).
- **The trail** (0.8.3): on an automation's page, tapping a run shows what happened, when: each stage, a permission
  denied, what was sent or held and who decided (`agents_trail` {id}; kept in `agents/trail/<run>.jsonl`, never
  rewritten).
- **Budgets** (0.8.4): a run may cost $5 (the machine's setting `run_usd`; Claude Code gets `--max-budget-usd` and Tern
  watches the cost); then it stops and waits under Needs you: "Reached $5.00 for this run: go on, or stop" with **Go
  on** (as much again: the run goes back to Work, its session goes on where it stopped; the work from before and after
  is one row, checked and reviewed as one) and **Stop**. A run's cost adds up over every Claude process it had. An automation may spend `day_usd`
  a day ($20, its looks included): beyond that its cards wait for the next day. A person's month (`person_month_usd`,
  0 = none): their new runs wait and take no place from others'. Limits changed by the owner change only that value. `agents_usage`: this month's runs and cost per person and per automation (Claude Code's estimate).
- **Tell me while I am away** (0.8.4, the Connectors page): to whom, quiet hours (22:00-07:00), and **Through:** a
  connector that can send. When this device is not connected, a run that needs you, is ready to review or failed is
  said there once ("shop · Fix login: needs you — …"); quiet hours hold all but Needs you. A reply typed there
  approves nothing: the link opens Tern.
- **Answer a message** (0.8.4, the form's Kind): for chats and tickets. A run that only reads (no worktree, no checks,
  no reviewer) writes the answer; it waits under Needs you (**Send** / **Drop**) unless the card's room is listed in
  **Rooms** (then it goes by itself). An answer whose turn failed is never sent: the run ends as failed. A card from a bot (`fields.bot` true, an author ending in [bot] or -bot) is
  never answered.
- **Keep my key on this server** (0.8.4, Settings → Remote → each server: **Keep it there**): the key is stored on
  that server (`agents/keys.json`, readable only by it), so its runs and automations go on after it restarts; without
  it the key is in its memory only and they wait until a device of yours connects.
- Everything stops at once: **Pause all** (`auto2_pause` on each machine the user owns, 0.10.0): no look, no webhook, no queued
  run and no new task or Run now starts until Resume. Files on the machine, all under `agents/` (readable only by
  the machine's user): `connectors.json`, `secrets.json`, `automations/<id>.json`, `seen/<automation>.log`,
  `held/<automation>.jsonl` (cards over a limit), `outbox/`, `trail/`.
- Watchers of before (flows on this Mac) read files with Read, Grep and Glob, but since 0.8.x not the web (WebFetch,
  WebSearch): they read outside text, and the two together could send a file away.
- The automations of before (flows of steps, on this Mac or a server) keep working as they are, under AUTOMATIONS.

## Limits

- Automations made in the window (the older kind) run only while Tern is open; those on this Mac's engine go on
  when Tern is closed (see This Mac's engine).
- Watch checks cost a small Claude call each time (Haiku by default); every 5–15 minutes is usually enough.
- Webhooks are local to this Mac (127.0.0.1:47811): an outside service needs a tunnel to reach it.
- Worktrees for workers only for projects on this Mac; on another Mac workers share the project folder.
- A session busy with a task gets the next one when it finishes (one task at a time per session).
- A watch check that fails is not a run: the automation's page shows "Check failed: …" in red (its history stays
  empty); ask Claude "why did my automation do nothing?" — it reads the last check and the runs with op get.
- Closing a worker's tab (or `tern_session_close`, `tern_task_cancel`) cancels its open tasks: whoever handed them
  gets a "cancelled" report, and an automation run waiting on it ends as failed. Stopping or deleting a run (or its
  automation) cancels the task it gave a session, and stops that session if it is working on it.
- Quitting Tern (or a crash) while work runs: on the next start, tasks and runs that were working end as failed,
  "Interrupted: Tern was closed while this was working" (in the Inbox and the run history; the manager is not woken);
  send the task again or "Run again with this item". Tasks still waiting are handed out; an "Ask me" keeps waiting.
- Automations run while Tern is open (also hidden: quit offers "Keep running in the background"); a daily job missed
  while Tern was closed (or paused) runs once, late, when Tern opens again (or on Resume all) the same day; days
  missed before that are not made up; a run waiting on a task that had not started yet keeps waiting.
- Stopping a run (or turning its automation off) also drops a Decide or Act answer that comes back afterwards;
  `tern_automation` op stop with `run` stops one run, without it all of them.
- Changing a working session's model, mode or effort (`tern_session_update`) waits for its turn to end.

- (0.10.0) Inbox rows: the automation that made it (else where it ran), and an arrow: a row opens to Approve, Send
  back… and the rest.
