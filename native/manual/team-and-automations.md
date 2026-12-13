# Agents: team, Inbox and automations

Agents (the spark button on the rail) is where Claude works for the user beyond one chat: several Claude sessions of a
project working as a team (a manager hands tasks to workers, their reports come back by themselves), an Inbox of
finished work to review (with checks Tern ran itself), and automations that start work by themselves (on a schedule,
when something new appears in an app such as ClickUp, Teams, Slack, Jira or Telegram, a webhook, files changing, a
session finishing). Users are not expected to configure any of it by hand: they say what they need, and Claude (you)
sets it up with Tern's tools. Tern adds no rules of its own: what an automation does is what the user asked for.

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
4. Say the plan in plain words, short (When → steps), and build it when the user agrees: `tern_automation` op save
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
   resume_all (every automation; "Pause all" on the page). An "Ask me" step can be answered from the chat: op answer {id, go}.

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
- `tern_new_session` {title, model, effort, mode, worktree, role, task}: add a worker as a new tab (the session shown
  does not change). `worktree: true` gives it its own git worktree and branch (on the machine of the project, 0.6.7): its
  edits never mix with the others'; the Inbox then offers "Approve and merge".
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
  opened there with its gh; every device sees them. Not on another machine yet: the Inbox's merge and pull request for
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
  for this project", "not run (the project is on another Mac)"); during fix rounds only the last report goes. While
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
  session: pushes its branch, opens a pull request with the report as its text — needs a remote and the gh command;
  the item then reads "pull request" with its link; Tern then watches it — see "Pull requests and CI" below), "Approve and commit" (files changed outside a worktree: Tern commits just
  those files, the task's title as the message) or "Approve", "Send back…" (its box has "Send back" and "Cancel" buttons as well as Enter and Esc; a comment sent as a new task
  to the session that did it: its report comes back to the Inbox and to its manager), "More…" (Review with a fresh
  Claude — a helper session with another model in plan mode, its verdict comes to the Inbox —, Open its session, Run
  the checks again, Dismiss). "Ask me" items have Go on / Stop. Claude: `tern_inbox` {op: list | get | approve | dismiss
  | send_back (comment) | merge | commit | pr | fix_ci | ci | checks | stop_checks | review, id, project} (merge, commit and pr answer with
  their real result — a conflict or a failure leaves the item open; pr pushes to the branch's pull request when it has
  one already; op get shows its link; checks runs them again) (`project`: another project's Inbox, by its name).
- **Pull requests and CI** (0.5.10): Tern looks at every pull request opened from the Inbox every 2 minutes (and at
  once after a push) with `gh pr view`: the item's line has a chip "CI running" (amber), "CI passes" (green) or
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

## Automations

### Automations of a project on a Tern Server or another Mac (0.6.6)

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
  one. "Use" (reuse) means the session of exactly that title.
- `{"kind":"send","text":"Work on this ClickUp task:\n{{item}}"}` — Hand over: the session gets it as a task.
- `{"kind":"wait_report","minutes":0}` — wait for that session's report (it is then `{{report}}`); minutes > 0: the
  run fails when no report came in that long. A flow that hands work over and has no Wait still waits for the report
  at its end (the run stays "waiting", "Waiting for the report"), so the report always reaches the Inbox with the
  checks; a step whose text uses `{{report}}` waits for it the same way. Runs whose flow has no session (only Decide,
  Act, Notify…) stay in the run history; they go to the Inbox only when they fail.
- `{"kind":"ask_me","text":"Send this reply?\n{{report}}"}` — Ask me: stops until the user clicks Go on or Stop (Agents
  → Needs you, a notification, an Inbox item).
- `{"kind":"act","prompt":"With ClickUp, comment {{report}} on the task {{item.url}}"}` — Act in an app: a one-off
  Claude call with the user's connectors (post a reply, create a card, send a Telegram alert…).
- `{"kind":"notify","text":"New bug: {{item.title}}"}` — a Mac notification.
- `{"kind":"run_task","task":"Android: build debug APK"}` — one of the project's Run tasks, in a terminal tab of its
  project (the project shown does not change). The run goes on at once: it does not wait for the task to finish.

The Watch, Decide and Act calls run Claude Code without permission prompts (they are unattended), in the project's
folder, with the user's own settings and connectors; sessions started by a flow use the mode set in their step.

Example — ClickUp task → a worker → report back:
```json
{"name":"ClickUp tasks to Claude","enabled":true,"project":"/Users/me/shop","describe":"…user's words…",
 "trigger":{"kind":"watch","prompt":"With ClickUp: open tasks assigned to me in the list Sprint","every_min":5},
 "steps":[{"kind":"session","title":"ClickUp worker","model":"sonnet","worktree":true},
          {"kind":"send","text":"Do this ClickUp task, then report what you changed and how you checked it:\n{{item}}"},
          {"kind":"wait_report","minutes":0},
          {"kind":"act","prompt":"With ClickUp, add this as a comment on {{item.url}}: {{report}}"}]}
```
Example — bug in a Teams group → card and Telegram alert:
```json
{"name":"Bugs from Dev group","enabled":true,
 "trigger":{"kind":"watch","prompt":"With Microsoft Teams: new messages in the group Dev","every_min":5},
 "steps":[{"kind":"filter","prompt":"Go on only if the message reports a bug"},
          {"kind":"act","prompt":"With ClickUp, create a task in the list Bugs from this message (title, steps, who reported it)"},
          {"kind":"act","prompt":"With Telegram, send me: New bug from Dev group: {{item.title}}"}]}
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
          {"kind":"act","prompt":"With Microsoft Teams, reply in the same chat ({{item.url}}) with exactly: {{report}}"}]}
```

Runs that finish go to the Inbox with the project's checks run on their session's work (test runs and runs a Decide
step ended do not). Every automation's Claude calls (checks, Decide, Act) are costed; the page shows it.

## The Agents view (what the user sees)

- Left: "What should happen by itself? Ask Claude…" — anything typed there goes to the project's "Agents setup"
  session (one, reused when free; a helper), where Claude asks, plans, builds, tests and shows it. Below:
  - Now (with "N need you" and "N working"), Inbox (count of new items);
  - TEAM · project, with the line "Your chats in this project. Any can hand another a task.": each session with a dot
    (pulsing clay working, pulsing amber needs you, green "done · to review" when its work waits in the Inbox, grey
    free, red error), its title, a "manager" badge, and in words what it does ("working 3m · Editing src/login.ts
    (2/5)", "needs you", "free"; a manager whose tasks are out: "waiting for 2 reports"; tasks waiting their turn: "2 queued"); clicking one opens its page
    and switches the chat on the right to it. Helper sessions (setup, reviews) and the sessions automations start are
    grouped under "Helpers (n)". A session an automation run uses shows in that run's card on Now, not twice;
  - AUTOMATIONS with "Pause all" / "Resume all": each with a dot (pulsing while a run goes, a spinner while checking,
    green on, grey off) and in words its state ("Checking now…", the step it is on, "Done 3 min ago · next in 4 min",
    "Check failed: …", "Off", "Paused"; an automation of another project has that project's name first); New
    automation.
- Now (the start page): a row of numbers (working now, need you, to review, done today, failed today, Claude cost),
  "Needs you" (each waiting session with the question itself; a question with choices has them as buttons — "May it use Bash: npm test?", the plan, the question
  card's question — answered right there: Allow / Deny / Approve, or Open; each Ask me step with Go on / Stop), "Now"
  (each running run with its step line; each working session with its task, current action, time and cost), "To
  review" (the newest Inbox items, one line each), "Coming up" (each scheduled automation's next run — another project's with its name — and one "Watching: …" line for the watchers, webhooks and other
  triggers that are on). The numbers: working
  now (this project's sessions and the automations' runs), need you (everywhere), to review (this project's Inbox),
  done and failed today (finished today), and below them what Claude cost so far (this project's chats; the
  automations' own calls). With nothing set up: ideas to click.
- An automation's page: its name, an On/Off switch, Run now, Check now (a watcher: checks its app once and lists what
  it found, no runs start), Test (a test run), "Save as idea" (keeps its words under My ideas, to make another like it), "Edit with Claude", "Delete…" (asks
  first); the user's words; its health ("Checked 3 min ago · 2 found, 0 new · next in 2 min · its Claude calls cost
  $0.04", or the last check's error); the Flow (When, then each step, connected, lit by the selected run; under each step, one line of what it did in that run (Decide's answer, the session it
  started, what it sent, what it would have done in a test, why it failed — in red); clicking a step opens it: its whole
  text, the whole result, "In this run: …" (its words with the item and report filled in) and "Run again from here" (a
  run that ended: a new run with the same item, session and report so far, the steps before it as they were, going on
  from that step; a test run stays a test); it ends with where the result goes and the project it works in); Runs (newest
  first, test runs marked); This run (the item, the log, the report, "Run again with this item", Open its session, Stop this run). Turning a
  daily job (at a time) back on does not run it again the same day; its next run reads "today 09:00", "tomorrow
  09:00" or "Mon 09:00".
- New automation: a box for the words and "Ask Claude to set it up" (⌘↩). Below it: "Ideas for me" with "Ask Claude
  for ideas" (Claude looks at the project — how it builds, tests and ships — and at the app connectors it really has,
  keeps 3–5 ideas that fit with save_idea, and asks which to build; it builds nothing yet); "My ideas" (kept by the user
  or Claude: the title, the words, "shared in the project" for the project's ones, × removes it); "Ideas" (built in, none
  needs a particular app: nightly review, failing CI on my pull requests → fixed, weekly dependency updates, flaky test
  hunt, docs that no longer match the code, new issues → a worker, bug reports in my team's chat → tasks, release notes
  draft, webhook → a task). Clicking an idea puts its words in the box to change before asking Claude. The Agents
  overview (nothing set up yet) shows four ideas and "Ideas for me". Ideas are kept with the user's settings, or with
  share true in the project's `.tern/automation-ideas.json` (commit it and the team sees them too). Claude:
  `tern_automation` op ideas, save_idea {title, words, share}, delete_idea {idea}, run_from {id, run, step}.
- A session's page: its state in words, model, effort, cost, worktree, Make manager, Stop (while working), what it is
  doing now, and its tasks (to and from it: "▸ What was asked", the report).
- Quitting while automations are on offers "Keep running in the background" (Tern hides; automations keep going).
- The chat's own "/agents" screen (Claude Code's sub-agents) is titled "Sub-agents"; it is a different thing.

## Limits

- Automations run only while Tern is open (its window may be closed to the Dock / in the background, not quit).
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
