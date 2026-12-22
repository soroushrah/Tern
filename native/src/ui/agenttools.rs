//! Claude's tools for Agents (tern_agents, tern_sessions, tern_send, tern_new_session, tern_session_update,
//! tern_automate, tern_inbox, tern_project_checks): everything a user can do in Agents, Claude can do from the chat —
//! set up a team, hand tasks out, build automations (on the machine of the project), act on the Inbox. The window
//! answers them; automations and connectors live on the machine (the window only passes the call on).
use crate::core::store::Project;
use crate::ui::shell::Workspace;
use gpui_kit::{Context, Window};
use serde_json::Value;

pub const TOOLS: [&str; 13] = ["tern_automate", "tern_answer", "tern_agents", "tern_sessions", "tern_send", "tern_new_session", "tern_session_update", "tern_inbox", "tern_project_checks", "tern_session_peek", "tern_session_close", "tern_task_cancel", "tern_approve_plan"];

impl Workspace {
    /// Everything set up in Agents, as text for Claude.
    pub fn agents_text(&self) -> String {
        let mut s = String::new();
        for p in &self.saved.projects {
            if p.sessions.is_empty() && p.inbox.is_empty() { continue }
            s.push_str(&self.team_text(&p.id, None));
            let new = p.inbox.iter().filter(|i| i.state == "new").count();
            s.push_str(&format!("Inbox: {} item(s), {new} new{}\n\n", p.inbox.len(), if p.checks.is_empty() { String::new() } else { format!(" · checks Tern runs: {}{}", p.checks.join("; "), if p.checks_fix > 0 { format!(" (failing work goes back to be fixed, up to {}×)", p.checks_fix) } else { String::new() }) + &format!(" · each may run {} min", if p.checks_limit == 0 { 10 } else { p.checks_limit }) }));
        }
        // (0.13.0) automations live on machines (this device's engine, servers): as the window read them last
        let all: Vec<(String, &crate::ui::agents2::Machine2)> = self.agents.machines.iter().map(|(i, m)| (self.machine_name(&crate::core::remote::join(i, "/")), m)).collect();
        if all.iter().all(|(_, m)| m.automations.is_empty()) { s.push_str("Automations: none yet (tern_automate op list asks the project's machine).\n"); }
        for (host, m) in all.iter().filter(|(_, m)| !m.automations.is_empty()) {
            s.push_str(&format!("Automations on {host}:\n"));
            for a in &m.automations { s.push_str(&format!("- {} · id {} · {} · {} · in {}\n", a.name, a.id, if a.on { "on" } else { "off" }, crate::ui::agents2::when_words(a, &m.connectors), a.root)); }
        }
        s
    }

    pub fn agent_tool(&mut self, n: u64, tool: &str, a: &Value, p: &Project, window: &mut Window, cx: &mut Context<Self>) {
        let reply = move |r: Result<String, String>| crate::core::db::mcp::web_reply(n, r);
        let me = a["_sid"].as_str().filter(|s| !s.is_empty() && self.sess(s).is_some()).map(str::to_string);
        let pid = p.id.clone();
        let _ = window;
        match tool {
            "tern_agents" => reply(Ok(self.agents_text())),
            "tern_sessions" => reply(Ok(self.team_text(&pid, me.as_deref()))),
            "tern_send" => {
                let to = a["to"].as_str().unwrap_or("");
                let Some(sid) = self.team_find(&pid, to) else { return reply(Err(format!("No session \"{to}\" in this project: tern_sessions lists them"))) };
                let mut task = a["task"].as_str().unwrap_or("").to_string();
                if task.trim().is_empty() { return reply(Err("Give the task".into())) }
                if a["plan_first"].as_bool() == Some(true) { task.push_str("\n\nPlan first: do not change anything yet. Reply with your plan only (the files you will change, the steps, how you will check it). You get a go-ahead (or changes to the plan) as a new task."); }
                match self.team_send(&pid, me.as_deref(), &sid, a["title"].as_str().unwrap_or(""), &task, None, cx) {
                    Err(e) => reply(Err(e)),
                    Ok(t) => {
                        let who = self.sess(&sid).map(|s| s.title.clone()).unwrap_or_default();
                        let wait = a["wait_seconds"].as_u64().unwrap_or(0).min(1800);
                        // while this call waits, the report comes back here (not also as a message)
                        if wait > 0 { if let Some(x) = self.saved.projects.iter_mut().find(|q| q.id == pid).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.waiter = true; } }
                        if wait == 0 { return reply(Ok(format!("Task {} sent to {who} ({}). Its report comes back to you as a message when it finishes.", t.id, if t.status == "working" || self.sess(&sid).is_some_and(|s| s.convo.status == crate::core::session::Status::Working) { "working on it" } else { "it starts when it is free" }))) }
                        let (tid, pid2) = (t.id.clone(), pid.clone());
                        cx.spawn(async move |w, cx| {
                            let start = std::time::Instant::now();
                            loop {
                                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                                // done, and checked by Tern (its report no longer held), following fix rounds to the last one
                                let r = w.update(cx, |w, _| w.saved.projects.iter().find(|p| p.id == pid2).and_then(|p| {
                                    let mut cur = tid.clone();
                                    while let Some(next) = p.team.iter().find(|x| x.parent.as_deref() == Some(cur.as_str()) && x.fix_round > 0) { cur = next.id.clone(); }
                                    let x = p.team.iter().find(|x| x.id == cur)?;
                                    if !matches!(x.status.as_str(), "done" | "failed" | "cancelled" | "stopped") { return None }
                                    let item = p.inbox.iter().find(|i| i.task.as_deref() == Some(x.id.as_str()));
                                    if item.is_some_and(|i| i.hold.is_some()) { return None }
                                    let checks = item.map(|i| if i.checks.is_empty() { String::new() } else { format!("\n\nTern's checks: {}", i.checks.iter().map(|c| format!("{} {}", c.0, if c.1 { "passed" } else { "FAILED" })).collect::<Vec<_>>().join("; ")) }).unwrap_or_default();
                                    Some(format!("{} · {}\n{}{checks}", x.title, x.status, x.report.clone().unwrap_or_default()))
                                }));
                                match r { Ok(Some(t)) => { crate::core::db::mcp::web_reply(n, Ok(t)); return } Err(_) => return, _ => {} }
                                if start.elapsed().as_secs() >= wait { let (p3, t3) = (pid2.clone(), tid.clone()); let _ = w.update(cx, move |w, _| { if let Some(q) = w.saved.projects.iter_mut().find(|q| q.id == p3) {
                                    // the report is no longer waited for here: it goes to the caller as a message (also one held for the checks)
                                    let mut ids = vec![t3.clone()];
                                    while let Some(next) = q.team.iter().find(|x| x.parent.as_deref() == ids.last().map(|s| s.as_str()) && x.fix_round > 0) { ids.push(next.id.clone()); }
                                    let chain: Vec<(String, String)> = q.team.iter().filter(|x| ids.contains(&x.id)).map(|x| (x.id.clone(), x.from.clone())).collect();
                                    for x in q.team.iter_mut().filter(|x| chain.iter().any(|c| c.0 == x.id)) { x.waiter = false; }
                                    for i in q.inbox.iter_mut() { if let (Some(h), Some(t)) = (i.hold.as_mut(), i.task.as_ref()) { if h.0.is_empty() { if let Some(c) = chain.iter().find(|c| &c.0 == t) { h.0 = c.1.clone(); } } } }
                                } }); crate::core::db::mcp::web_reply(n, Ok(format!("Still working on task {tid}; its report comes to you as a message when it finishes."))); return }
                            }
                        }).detach();
                    }
                }
            }
            "tern_new_session" => {
                let s = |k: &str| a[k].as_str().map(str::to_string).filter(|x| !x.is_empty());
                // a worker gets the permission mode of the session that adds it (its manager), unless asked for another
                let mine = me.as_deref().and_then(|m| self.sess(m)).map(|x| x.mode.clone()).filter(|m| !m.is_empty());
                let mode = crate::core::team::worker_mode(s("mode").as_deref(), mine.as_deref());
                match self.team_new_session_in(&pid, a["title"].as_str().unwrap_or(""), s("model"), s("effort"), mode, a["worktree"].as_bool().unwrap_or(false), a["repo"].as_str().unwrap_or(""), cx) {
                    Err(e) => reply(Err(e)),
                    Ok(sid) => {
                        if let Some(r) = s("role") { if let Some(x) = self.sess_mut(&sid) { x.role = Some(r); } }
                        let title = self.sess(&sid).map(|x| x.title.clone()).unwrap_or_default();
                        let mut out = format!("Added {title} (id {sid}).");
                        if let Some(task) = s("task") { match self.team_send(&pid, me.as_deref(), &sid, &s("task_title").unwrap_or_default(), &task, None, cx) { Ok(t) => out.push_str(&format!(" It got task {}; its report comes back to you.", t.id)), Err(e) => out.push_str(&format!(" The task was not sent: {e}")) } }
                        self.persist(); reply(Ok(out))
                    }
                }
            }
            "tern_session_update" => {
                let who = a["session"].as_str().unwrap_or("");
                let Some(sid) = self.team_find(&pid, who) else { return reply(Err(format!("No session \"{who}\" in this project"))) };
                let manager = a["role"].as_str() == Some("manager");
                if manager { if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == pid) { for x in q.sessions.iter_mut() { if x.role.as_deref() == Some("manager") { x.role = None; } } } }
                let restart = a["model"].is_string() || a["mode"].is_string() || a["effort"].is_string();
                if let Some(x) = self.sess_mut(&sid) {
                    if let Some(v) = a["title"].as_str().filter(|v| !v.is_empty()) { x.title = v.chars().take(40).collect(); }
                    if let Some(v) = a["model"].as_str() { let v = if v.trim().is_empty() { "default" } else { v.trim() }; if !x.model_pref.as_deref().is_some_and(|p| crate::core::models::same(p, v)) { x.convo.model = None; } x.model_pref = Some(v.into()); }
                    if let Some(v) = a["effort"].as_str().filter(|v| !v.is_empty()) { x.effort = Some(v.into()); }
                    if let Some(v) = a["mode"].as_str().filter(|v| !v.is_empty()) { x.mode = v.into(); }
                    if let Some(v) = a["role"].as_str() { x.role = if v.is_empty() { None } else { Some(v.into()) }; }
                }
                let busy = self.sess(&sid).is_some_and(|s| matches!(s.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting));
                if restart && me.as_deref() != Some(sid.as_str()) { if busy { if let Some(x) = self.sess_mut(&sid) { x.restart = true; } } else { self.restart_session(&sid, cx); } }
                self.persist(); cx.notify();
                reply(Ok(format!("Updated {}{}.", self.sess(&sid).map(|x| x.title.clone()).unwrap_or_default(), if restart && busy { " (it is working: the change applies when this turn ends)" } else { "" })))
            }
            // (0.8.2) connectors and automations on the machine of the project (Agents v2)
            // (0.8.2; 0.13.0 the only kind) connectors and automations on the machine of the project
            "tern_automate" => {
                let op = a["op"].as_str().unwrap_or("list").to_string();
                // ideas and Pause all are the person's own (this window), not one machine's
                match op.as_str() {
                    "ideas" => { let mine = self.ideas_all(); let mut s = String::from("Ideas kept (Agents → New automation → Ideas):\n"); if mine.is_empty() { s.push_str("(none yet)\n"); } for i in &mine { s.push_str(&format!("- {} [{}{}]: {}\n", i.title, i.id, if i.shared { ", shared in the project" } else { "" }, i.words)); } s.push_str("Examples:\n"); for (t, w) in crate::core::automation::templates() { s.push_str(&format!("- {t}: {w}\n")); } return reply(Ok(s)) }
                    "save_idea" => { let share = a["share"].as_bool().unwrap_or(false); let r = self.idea_save(a["title"].as_str().unwrap_or(""), a["words"].as_str().unwrap_or(""), share).map(|id| format!("Kept as idea {id}{}: it shows under Ideas in Agents → New automation", if share { " in the project's .tern/automation-ideas.json (commit it to share it with the team)" } else { "" })); cx.notify(); return reply(r) }
                    "delete_idea" => { let r = self.idea_delete(a["idea"].as_str().or(a["id"].as_str()).unwrap_or("")).map(|_| "Idea removed".to_string()); cx.notify(); return reply(r) }
                    "pause_all" | "resume_all" => { self.auto_pause_all(op == "pause_all", cx); return reply(Ok(if op == "pause_all" { "Every automation is paused: this device's background engine and the machines the user owns that are connected (Tern's message names any it could not reach)".into() } else { "Automations run again (this device's background engine and the user's connected machines)".into() })) }
                    "on" | "off" | "enable" | "disable" | "approve" => return reply(Err("Only the person turns an automation on or off and approves its programs: tell them to open it in Agents (tern_open view agents:automation:<name>)".into())),
                    _ => {}
                }
                // a project on this device: its machine is this device's engine (started now the first time)
                if !crate::core::remote::is_remote(&p.root) && self.engine_root(&p.root).is_none() {
                    if self.saved.settings.engine_off || std::env::var("TERN_NO_ENGINE").is_ok() { return reply(Err("Automations of a project on this device run in its background engine, which is off (Settings → General → Run tasks in the background): ask the user to turn it on".into())) }
                    let (root, args) = (p.root.clone(), a.clone());
                    self.engine_start_then(move |w, id, _, cx| { w.automate_on(n, &id, &root, &args, cx) }, move |_, why, _, _| crate::core::db::mcp::web_reply(n, Err(format!("The background engine did not start: {why}"))), window, cx);
                    return
                }
                let full = self.engine_root(&p.root).unwrap_or(p.root.clone());
                let Some((mid, host_root)) = crate::core::remote::split(&full).map(|(a, b)| (a.to_string(), b.to_string())).filter(|(m, _)| crate::core::remote::link(m).ok().is_some_and(|l| l.has("agents2"))) else { return reply(Err("Automations run on a machine that stays on (this device's background engine, a Tern Server, or another machine with Tern 0.8.2 or later): this project's machine cannot run them".into())) };
                self.automate_on(n, &mid, &host_root, a, cx);
            }
            "tern_inbox" => {
                let p = &match a["project"].as_str().filter(|x| !x.is_empty()) { Some(name) => match self.saved.projects.iter().find(|q| q.name.eq_ignore_ascii_case(name) || q.root == name) { Some(q) => q.clone(), None => return reply(Err(format!("No project \"{name}\""))) }, None => p.clone() };
                let op = a["op"].as_str().unwrap_or("list");
                let id = a["id"].as_str().unwrap_or("");
                if op == "list" || id.is_empty() {
                    let items: Vec<String> = p.inbox.iter().filter(|i| i.state != "dismissed" && !(i.kind == "turn" && i.files.is_empty())).take(40).map(|i| format!("- {} · id {} · {} · {}{}{}\n  {}", i.title, i.id, i.state, crate::ui::agents::ago(i.created), if i.failed { " · failed" } else { "" },
                        if i.checks.is_empty() { String::new() } else { format!(" · checks: {}", i.checks.iter().map(|c| format!("{} {}", c.0, if c.1 { "passed" } else { "FAILED" })).collect::<Vec<_>>().join(", ")) }, i.summary.chars().take(400).collect::<String>().replace('\n', " "))).collect();
                    return reply(Ok(if items.is_empty() { "The Inbox is empty.".into() } else { items.join("\n") }))
                }
                let Some(item) = p.inbox.iter().find(|i| i.id == id).cloned() else { return reply(Err(format!("No Inbox item {id}"))) };
                match op {
                    "get" => reply(Ok(format!("{}{}{}\nstate {} · {}{}\nWhat was asked:\n{}\n\nReport:\n{}\n\nFiles: {}\nChecks Tern ran: {}", item.title, item.pr.as_ref().map(|u| format!("\npull request: {u}{}", match item.pr_ci.as_str() { "" => String::new(), "failing" => format!(" · CI fails: {} (op fix_ci sends it back with the log)", item.pr_note), c => format!(" · CI {c}") })).unwrap_or_default(), if item.hold.is_some() { "\n(its report goes to whoever asked once Tern's checks finish)" } else { "" }, item.state, crate::ui::agents::ago(item.created), if item.failed { " · failed" } else { "" }, item.asked, item.summary, item.files.join(", "), if item.checks.is_empty() { if p.checks.is_empty() { "none (the project has no checks: tern_project_checks sets them)".into() } else if item.sid.is_none() { "none (no session changed code for this item)".into() } else { "not run for this item (still running, or the work failed)".into() } } else { item.checks.iter().map(|c| format!("{} {}\n{}", c.0, if c.1 { "passed" } else { "FAILED" }, c.2)).collect::<Vec<_>>().join("\n") }))),
                    "approve" => { self.inbox_state(id, "approved", cx); reply(Ok("Approved".into())) }
                    "dismiss" => { self.inbox_state(id, "dismissed", cx); reply(Ok("Dismissed".into())) }
                    "merge" => { let Some(sid) = item.sid.clone() else { return reply(Err("No session did this".into())) }; if self.sess(&sid).and_then(|s| s.wt.clone()).is_none() { return reply(Err("Its session has no worktree: the changes are in the project already (op commit commits them)".into())) }
                        let id2 = id.to_string(); self.wt_merge_then(&sid, cx, move |w, r, cx| match r { Ok(()) => { w.inbox_state(&id2, "approved", cx); crate::core::db::mcp::web_reply(n, Ok("Merged into its base branch; approved".into())) } Err(e) => crate::core::db::mcp::web_reply(n, Err(format!("Not merged (the item stays open): {e}"))) }); }
                    "commit" => { if item.files.is_empty() { return reply(Err("No files recorded for this item".into())) } if self.sess(item.sid.as_deref().unwrap_or("")).is_some_and(|s| s.wt.as_ref().is_some_and(|w| !w.merged)) { return reply(Err("Its session has a worktree: use op merge".into())) } self.inbox_commit_then(id, Some(n), cx); }
                    "pr" => { self.inbox_pr_then(id, Some(n), cx); }
                    "fix_ci" => { self.inbox_fix_ci(id, Some(n), cx); }
                    "ci" => { if item.pr.is_none() { return reply(Err("It has no pull request".into())) } self.pr_watch(true, cx); reply(Ok(format!("CI as Tern last saw it: {}{}. Tern is looking again now (it also looks every 2 min); op get shows the new state.", if item.pr_ci.is_empty() { "not looked yet".to_string() } else { item.pr_ci.clone() }, if item.pr_note.is_empty() { String::new() } else { format!(" ({})", item.pr_note) }))) }
                    "stop_checks" => { if !self.agents.checks_running.contains(id) { return reply(Err("Its checks are not running".into())) } crate::ui::team::stop_checks(id); reply(Ok("Stopped its checks (the ones not started are skipped; the item keeps what ran; its report goes out saying so)".into())) }
                    "checks" => { self.inbox_run_checks(&p.id, id, cx); reply(Ok("Running the project's checks again; op get shows the result when they finish".into())) }
                    "send_back" => { if item.sid.is_none() { return reply(Err("No session did this".into())) } let c = a["comment"].as_str().unwrap_or(""); if c.trim().is_empty() { return reply(Err("Give the comment".into())) } self.inbox_send_back(id, c, cx); reply(Ok("Sent back as a new task: the session's report comes back (to the Inbox, and to its manager)".into())) }
                    "review" => { self.inbox_fresh_review(id, cx); reply(Ok("A fresh Claude is reviewing it; its verdict comes to the Inbox".into())) }
                    _ => reply(Err("op: list, get, approve, dismiss, send_back, merge, commit, pr, checks, stop_checks, review".into())),
                }
            }
            "tern_answer" => {
                let who = a["session"].as_str().unwrap_or("");
                let Some(sid) = self.team_find(&pid, who) else { return reply(Err(format!("No session \"{who}\" in this project"))) };
                if me.as_deref() == Some(sid.as_str()) { return reply(Err("Not your own cards".into())) }
                let pending = self.sess(&sid).and_then(|s| s.convo.msgs.iter().rev().find_map(|m| match m { crate::core::claude::Msg::Perm { id, tool, state: crate::core::claude::PermState::Pending, .. } => Some((id.clone(), "perm", tool.clone())), crate::core::claude::Msg::Ask { id, state: crate::core::claude::AskState::Pending, .. } => Some((id.clone(), "ask", String::new())), crate::core::claude::Msg::Plan { id, state: crate::core::claude::PlanState::Pending, .. } => Some((id.clone(), "plan", String::new())), _ => None }));
                let Some((cid, kind, tool)) = pending else { return reply(Err("Nothing is waiting in that session".into())) };
                match kind {
                    "ask" => { let ans: std::collections::HashMap<String, String> = a["answers"].as_object().map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect()).unwrap_or_default(); if ans.is_empty() { return reply(Err("Give answers: {\"<question>\": \"<option label or text>\"}".into())) } self.answer_card(&sid, &cid, None, None, Some(ans), cx); reply(Ok("Answered".into())) }
                    _ => { let ok = a["allow"].as_bool().unwrap_or(true); self.answer_card(&sid, &cid, Some(if ok { if kind == "plan" { "allowAlways" } else { "allow" } } else { "deny" }), a["feedback"].as_str().map(str::to_string), None, cx); reply(Ok(format!("{} {}", if ok { "Allowed" } else { "Denied" }, if kind == "plan" { "the plan".to_string() } else { tool }))) }
                }
            }
            "tern_session_peek" => {
                let who = a["session"].as_str().unwrap_or("");
                let Some(sid) = self.team_find(&pid, who) else { return reply(Err(format!("No session \"{who}\" in this project"))) };
                let s = self.sess(&sid).cloned().unwrap();
                let n = a["messages"].as_u64().unwrap_or(6).clamp(1, 30) as usize;
                let last: Vec<String> = s.convo.msgs.iter().rev().filter_map(|m| match m { crate::core::claude::Msg::User { text, .. } => Some(format!("[to it] {}", text.chars().take(600).collect::<String>())), crate::core::claude::Msg::Text { text, .. } => Some(format!("[it] {}", text.chars().take(1200).collect::<String>())), crate::core::claude::Msg::Tool(t) => Some(format!("[tool] {} {}", t.name, t.summary)), _ => None }).take(n).collect::<Vec<_>>().into_iter().rev().collect();
                let todos = s.convo.todos.as_ref().map(|v| v.iter().map(|x| format!("{} {}", match x.status.as_str() { "completed" => "✓", "in_progress" => "▶", _ => "·" }, x.content)).collect::<Vec<_>>().join("\n")).unwrap_or_default();
                reply(Ok(format!("{} · {:?}{}\n{}{}\n\nLast messages:\n{}", s.title, s.convo.status, crate::ui::agents::activity(&s).map(|x| format!(" · now: {x}")).unwrap_or_default(), if todos.is_empty() { String::new() } else { format!("Its todo list:\n{todos}\n") }, format!("cost ${:.2}", s.convo.cost), last.join("\n"))))
            }
            "tern_session_close" => {
                let who = a["session"].as_str().unwrap_or("");
                let Some(sid) = self.team_find(&pid, who) else { return reply(Err(format!("No session \"{who}\" in this project"))) };
                if me.as_deref() == Some(sid.as_str()) { return reply(Err("A session cannot close itself".into())) }
                let wt = self.sess(&sid).and_then(|s| s.wt.clone());
                if let Some(w) = wt.filter(|w| !w.merged) { if a["remove_worktree"].as_bool() == Some(true) { let _ = crate::core::remote::wt::remove(&p.root, &w.path, &w.branch); } else { return reply(Err(format!("It has its own worktree with work not merged (branch {}): merge it (tern_inbox op merge) or pass remove_worktree true to throw it away", w.branch))) } }
                self.close_session(&sid, cx); self.persist();
                reply(Ok("Closed".into()))
            }
            "tern_task_cancel" => {
                let id = a["task"].as_str().unwrap_or("");
                let Some(t) = p.team.iter().find(|t| t.id == id).cloned() else { return reply(Err(format!("No task {id}"))) };
                if t.status != "sent" && t.status != "working" { return reply(Err(format!("Task {id} is {} already", t.status))) }
                self.team_cancel_by(&t.to, Some(id), "Cancelled", me.as_deref(), cx);
                self.persist(); cx.notify();
                reply(Ok(format!("Cancelled task {id}{}", if t.status == "working" { " (its session was stopped)" } else { "" })))
            }
            "tern_approve_plan" => {
                let who = a["session"].as_str().unwrap_or("");
                let Some(sid) = self.team_find(&pid, who) else { return reply(Err(format!("No session \"{who}\" in this project"))) };
                let plan = self.sess(&sid).and_then(|s| s.convo.msgs.iter().rev().find_map(|m| if let crate::core::claude::Msg::Plan { id, state: crate::core::claude::PlanState::Pending, .. } = m { Some(id.clone()) } else { None }));
                let Some(plan) = plan else { return reply(Err("That session has no plan waiting (a worker in plan mode shows one; with plan_first it sends its plan as its report instead)".into())) };
                let ok = a["approve"].as_bool().unwrap_or(true);
                let fb = a["feedback"].as_str().map(str::to_string).filter(|f| !f.is_empty());
                self.answer_card(&sid, &plan, Some(if ok { "allowAlways" } else { "deny" }), fb, None, cx);
                reply(Ok(if ok { "Approved: it goes on (edits allowed)".into() } else { "Sent back with your feedback: it plans again".into() }))
            }
            "tern_project_checks" => {
                let list: Vec<String> = a["checks"].as_array().map(|v| v.iter().filter_map(|x| x.as_str()).map(str::to_string).filter(|x| !x.trim().is_empty()).collect()).unwrap_or_default();
                let fix = a["fix_tries"].as_u64().map(|n| n.min(20) as u32);
                let lim = a["time_limit_min"].as_u64().map(|n| n.clamp(1, 240) as u32);
                let cif = a["ci_fix_tries"].as_u64().map(|n| n.min(20) as u32);
                if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == pid) { if a["checks"].is_array() { q.checks = list.clone(); } if let Some(n) = fix { q.checks_fix = n; } if let Some(n) = lim { q.checks_limit = n; } if let Some(n) = cif { q.ci_fix = n; } }
                let (list, fixn, cin) = self.saved.projects.iter().find(|q| q.id == pid).map(|q| (q.checks.clone(), q.checks_fix, q.ci_fix)).unwrap_or_default();
                // (0.11.0) as a Claude Code hook too, when asked (or taken out)
                let hook_words = match a["as_hooks"].as_bool() { Some(on) => match self.saved.projects.iter().find(|q| q.id == pid).map(|q| q.root.clone()).filter(|r| !crate::core::remote::is_remote(r)) { Some(root) => match crate::core::team::write_check_hooks(&root, if on { &list } else { &[] }) { Ok(w) => format!("\n{w}"), Err(e) => format!("\nNot written as a hook: {e}") }, None => String::new() }, None => String::new() };
                let ci_line = if cin > 0 { format!(" CI failing on a pull request from the Inbox goes back to be fixed and the fix is pushed, up to {cin} time(s).") } else { String::new() };
                self.persist(); cx.notify();
                let limn = self.saved.projects.iter().find(|q| q.id == pid).map(|q| if q.checks_limit == 0 { 10 } else { q.checks_limit }).unwrap_or(10);
                reply(Ok({ let t: String = if list.is_empty() { "No checks: Tern runs none.".into() } else { format!("Tern now runs on finished work (each command at most {limn} min, with CI=1): {}{}", list.join("; "), if fixn > 0 { format!(". When they fail, the work goes back with their output, up to {fixn} time(s)") } else { String::new() }) } + &ci_line; format!("{t}{hook_words}") }))
            }
            _ => reply(Err(format!("Unknown tool {tool}"))),
        }
    }

    /// (0.13.0) tern_automate's call to the project's machine (`mid`; `host_root` the project's folder there).
    pub fn automate_on(&mut self, n: u64, mid: &str, host_root: &str, a: &Value, cx: &mut Context<Self>) {
        let host_root = if crate::core::remote::split(host_root).is_some() { crate::core::remote::split(host_root).map(|x| x.1.to_string()).unwrap_or_default() } else { host_root.to_string() };
        let reply = move |r: Result<String, String>| crate::core::db::mcp::web_reply(n, r);
        let op = a["op"].as_str().unwrap_or("list").to_string();
        let mcp2 = crate::core::remote::link(mid).ok().is_some_and(|l| l.has("mcp_connectors"));
        let (f, args) = match op.as_str() {
            "list" => ("auto2_list", serde_json::json!({})),
            // (0.13.0) a connector is an MCP server: its entry ({command, args, env} or {url, headers}), or what a
            // person would paste (connector_add)
            "connector_save" => { let mut c = a["connector"].clone(); if c["kind"].is_null() { c["kind"] = Value::String("mcp".into()); } ("conn_save", serde_json::json!({ "connector": c })) }
            "connector_add" if mcp2 => ("conn_add", serde_json::json!({ "text": a["text"].as_str().map(String::from).unwrap_or_else(|| a["entry"].to_string()), "name": a["name"] })),
            "connector_try" | "connector_tools" => ("conn_try", serde_json::json!({ "id": a["id"] })),
            "connector_delete" if mcp2 => ("conn_delete", serde_json::json!({ "id": a["id"] })),
            "connector_add" | "connector_delete" => return reply(Err("That machine's Tern is older than 0.13.0: use connector_save with the MCP entry".into())),
            "save" => { let mut au = a["automation"].clone(); if au["root"].as_str().is_none_or(|r| r.is_empty()) { au["root"] = Value::String(host_root.clone()); } ("auto2_save", serde_json::json!({ "automation": au, "person": false })) }
            "run" => ("auto2_run", serde_json::json!({ "id": a["id"] })),
            // (0.11.0) the automation's own folder: Claude writes and reads it; approving is the person's
            "folder_write" => ("auto2_folder", serde_json::json!({ "op": "write", "id": a["id"], "path": a["path"], "text": a["text"] })),
            "folder_read" => ("auto2_folder", serde_json::json!({ "op": "read", "id": a["id"], "path": a["path"] })),
            "folder_list" => ("auto2_folder", serde_json::json!({ "op": "list", "id": a["id"] })),
            "delete" => ("auto2_delete", serde_json::json!({ "id": a["id"] })),
            // (0.8.x) runs: what works, waits or is ready there; a task on the path (plan, work, checks, review)
            "runs" => ("agents_list", serde_json::json!({})),
            "task" => { let text = a["text"].as_str().unwrap_or("").trim().to_string(); if text.is_empty() { return reply(Err("Say what the run should do (text)".into())) } ("agents_task", serde_json::json!({ "root": host_root.clone(), "title": a["title"].as_str().unwrap_or(""), "text": text, "worktree": true })) }
            o => return reply(Err(format!("Unknown op {o}: list, save, folder_write, folder_list, folder_read, run, delete, runs, task, connector_add, connector_save, connector_try, connector_delete, ideas, save_idea, delete_idea, pause_all, resume_all"))),
        };
        let root = crate::core::remote::join(mid, "/");
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::remote::call(&root, f, args) }).await;
            let _ = w.update(cx, |w, cx| { w.agents2_tick(cx); w.agents_runs_tick(cx); });
            crate::core::db::mcp::web_reply(n, r.map(|v| { let mut t = serde_json::to_string_pretty(&v).unwrap_or_default();
                if op == "save" { t.push_str("\n\nSaved Off: tell the user in a few plain lines what it does, when, where, what it may change and what it costs a day; they turn it On on its page in Agents (tern_open view agents:automation:<its name>)."); if let Some(c) = v["cost"].as_str() { t.push_str(&format!(" Its cost: {c}")); } if v["when"]["kind"] == "check" || v["when"]["kind"] == "monitor" { t.push_str(" Write its program with folder_write; it runs after the user approves its folder (its page → Approve)."); } }
                if op == "connector_save" || op == "connector_add" { t.push_str("\n\nIts tokens are set by the user (tern_vars op request asks them; you never see the values). connector_try lists its tools; a connector Claude saved that gets a variable waits for the person's Approve."); }
                t }));
        }).detach();
    }
}
