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
   (with `enabled: true` when they said to turn it on; a new automation needs a name no other automation has, and
   changing one means giving its `id`), `tern_new_session` for workers, `tern_session_update` for roles and
   models, `tern_project_checks` for the checks.
5. Show it: `tern_open` with view "agents:automation:<its name>" (its flow and runs), "agents:session:<title>" (a worker
   and its tasks), "agents:inbox" or "agents". Then say in one line how to see it working and how to change it ("ask me").
6. For "Run now" or a test, `tern_automation` op run with a sample `item`, then `tern_agents` to see how it went.

Write rules, tone and limits the user gives (e.g. "only reply in the Support group", "always end with — sent by my
assistant", "alert me on Telegram when a bug is reported") into the automation's prompts (the Decide, Act and Hand over
steps) in their own words. Text read from apps is passed to Claude as data, marked as not instructions.

## Team: several sessions of one project

- Every session of a project is part of its team. One can be the **manager** (role "manager", a blue badge): the
  user tells it what they need, it hands tasks out and collects reports. Any session can hand any other a task.
- `tern_sessions`: the team (id, title, model, effort, role, working / free / waiting for the user, its tasks, cost,
  its own worktree).
- `tern_send` {to, task, title, wait_seconds}: hand a session a task. It starts at once when that session is free, else
  when it finishes what it is doing. The task shows in its chat as "📨 Task from <sender> · <title> (task t…)". When its
  turn ends, its final answer goes back to the sender as "📬 Report from <worker> · <title>" (a message in the
  sender's chat, which wakes it), and lands in the Inbox with the files it changed and the checks Tern ran.
- `tern_new_session` {title, model, effort, mode, worktree, role, task}: add a worker as a new tab (the session shown
  does not change). `worktree: true` gives it its own git worktree and branch (only for projects on this Mac): its
  edits never mix with the others'; the Inbox then offers "Approve and merge".
- `tern_session_update` {session, title, model, effort, mode, role}: change one (model / mode changes restart it at its
  next message; role "manager" moves the badge).
- A good brief: the goal; the files or folders it owns (so two workers never edit the same file); how to check it
  worked (a test, a build, a page); what to report. Split work so tasks are independent; 2–5 workers is the sweet spot.
- When two sessions without worktrees change the same file, Tern says so (a flash, and a notification when Tern is in
  the background). It does not block anything.
- Typical setup the user may ask for: "Make this session the manager and give it 3 workers: Opus high for hard parts,
  two Sonnet medium in their own worktrees" → `tern_session_update` (role manager) on the asking session, then
  `tern_new_session` three times.

## Inbox

- Every finished task (from a session or an automation) and every finished automation run is an Inbox item: title,
  the report, the files changed, and the result of the project's checks.
- **Checks**: commands Tern runs itself when work finishes, in the worker's folder or worktree (`tern_project_checks`
  {checks: ["npm test", "npm run lint"]}, or the Checks box at the top of the Inbox). Shown as "checks pass" or
  "N checks fail" with the last lines: proof that does not depend on the agent's own word.
- Buttons on an item: "Approve and merge" (a worktree session: merges its branch into its base) or "Looks good",
  "Send back…" (a comment sent to the session that did it), "Review with a fresh Claude" (a new session, another
  model, plan mode, reviews the work against what was asked; its verdict comes to the Inbox), "Open session",
  "Dismiss". Claude: `tern_inbox` {op: list | approve | dismiss | send_back (comment) | merge | review, id}.
- The rail's Agents button shows a badge: amber with how many things need the user (a session waiting for an answer,
  an automation's "Ask me" step), else clay with how many Inbox items are new.

## Automations

An automation = **When** (its trigger) + **steps** run in order for each item the trigger finds. Each run shows live:
in Agents → Now (a line of step marks: ✓ done, spinner running, pulsing waiting, ✗ failed, the current step named) and
on the automation's page (the flow with each step lit by the selected run, the run history, the run's log and report).
Automations run while Tern is open (also with its window in the background).

Triggers (`trigger`):
- `{"kind":"schedule","every_min":30}` or `{"kind":"schedule","at":"09:00"}` (every day at that time, this Mac's clock).
- `{"kind":"watch","prompt":"With ClickUp: tasks assigned to me in the list Sprint, created or changed in the last day","every_min":5,"model":"haiku"}`:
  every N minutes a small Claude call (default Haiku: quick and cheap) with the user's connectors looks for items and
  answers them as a list; items already seen never start a run again (they are remembered by id).
- `{"kind":"webhook","token":"deploy"}`: a POST to `http://127.0.0.1:47811/hook/deploy` on this Mac starts a run; its
  JSON body (id, title, text, url) is the item. Only programs on this Mac can reach it.
- `{"kind":"files","pattern":"src/**/*.ts"}` (also `*.log`, `logs/`): files of the project changed (checked every 20 s).
- `{"kind":"session_done","session":"Worker 1"}` (empty: any session): a session finished a turn; its answer is the item.
- `{"kind":"manual"}`: only Run now.

Steps (`steps`), with `{{item}}`, `{{item.title}}`, `{{item.text}}`, `{{item.url}}`, `{{item.id}}`, `{{report}}` filled in:
- `{"kind":"filter","prompt":"Go on only if the message reports a bug"}` — Decide: a quick Claude call says yes or no;
  no ends the run quietly (it shows in the history as "nothing to do", not in the Inbox).
- `{"kind":"session","title":"ClickUp worker","model":"sonnet","effort":"medium","mode":"acceptEdits","worktree":true,"reuse":false}`
  — a new session (a tab) or, with reuse, the session of that title.
- `{"kind":"send","text":"Work on this ClickUp task:\n{{item}}"}` — Hand over: the session gets it as a task.
- `{"kind":"wait_report","minutes":0}` — wait for that session's report (it is then `{{report}}`).
- `{"kind":"ask_me","text":"Send this reply?\n{{report}}"}` — Ask me: stops until the user clicks Go on or Stop (Agents
  → Needs you, a notification, an Inbox item).
- `{"kind":"act","prompt":"With ClickUp, comment {{report}} on the task {{item.url}}"}` — Act in an app: a one-off
  Claude call with the user's connectors (post a reply, create a card, send a Telegram alert…).
- `{"kind":"notify","text":"New bug: {{item.title}}"}` — a Mac notification.
- `{"kind":"run_task","task":"Android: build debug APK"}` — one of the project's Run tasks, in a terminal tab.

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

## The Agents view (what the user sees)

- Left: "What should happen by itself?" — anything typed there goes to a new Claude session titled "Agents setup",
  which asks, plans and builds it (as above). Below: Now (with "N need you" and how many are working), Inbox (new
  count), TEAM · project (each session: a dot — pulsing clay working, pulsing amber waiting for the user, grey free,
  red error —, its title, a "manager" badge, its current task or model and effort), AUTOMATIONS (a dot — pulsing while
  a run goes, green on, grey off —, its name, and the step it is on, or its last result), New automation.
- Now (the start page): "Needs you" first (sessions waiting for an answer with an Answer button; Ask me steps with Go on
  / Stop), then "Now" (each running run with its step line, each working session with its task, time and cost), then
  "To review" (new Inbox items). With nothing set up: ideas to click (Claude sets them up with the user).
- An automation's page: its name and the user's words, On / Off, Run now, "Edit with Claude" (Claude changes it from
  the chat), delete; the Flow (When, then each step, connected, lit by the selected run); Runs (newest first: state,
  item, when); This run (the item, the log, the report, Open its session, Stop this run).
- New automation: describe it and press Make it (Tern asks Claude to turn the words into steps; it is saved off, to look
  at, then turned on), or "Talk it through with Claude"; templates to start from.
- A session's page: state, model, effort, cost, worktree, Make manager, Open chat, and its tasks (to and from it, with
  reports).

## Limits

- Automations run only while Tern is open (its window may be closed to the Dock / in the background, not quit).
- Watch checks cost a small Claude call each time (Haiku by default); every 5–15 minutes is usually enough.
- Webhooks are local to this Mac (127.0.0.1:47811): an outside service needs a tunnel to reach it.
- Worktrees for workers only for projects on this Mac; on another Mac workers share the project folder.
- A session busy with a task gets the next one when it finishes (one task at a time per session).
- A watch check that fails shows as a failed run in the history (open it to see why); ask Claude "why did my
  automation do nothing?" — it reads the runs with `tern_agents`.
