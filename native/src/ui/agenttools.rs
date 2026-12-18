//! Claude's tools for Agents (tern_agents, tern_sessions, tern_send, tern_new_session, tern_session_update,
//! tern_automation, tern_inbox, tern_project_checks): everything a user can do in Agents, Claude can do from the chat —
//! set up a team, hand tasks out, build and run automations, act on the Inbox. The window answers them.
use crate::core::automation::{self as au, Automation, Item};
use crate::core::store::Project;
use crate::ui::shell::Workspace;
use gpui_kit::{Context, Window};
use serde_json::Value;

pub const TOOLS: [&str; 14] = ["tern_automate", "tern_answer", "tern_agents", "tern_sessions", "tern_send", "tern_new_session", "tern_session_update", "tern_automation", "tern_inbox", "tern_project_checks", "tern_session_peek", "tern_session_close", "tern_task_cancel", "tern_approve_plan"];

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
        if self.saved.automations.is_empty() { s.push_str("Automations: none yet.\n"); }
        else {
            s.push_str("Automations:\n");
            for a in &self.saved.automations {
                s.push_str(&format!("- {} · id {} · {} · {}{}\n  steps: {}\n", a.name, a.id, if a.enabled { self.auto_next(a).map(|n| format!("on · next {n}")).unwrap_or("on".into()) } else { "off".into() }, a.trigger.summary(), a.project.as_ref().map(|p| format!(" · project {p}")).unwrap_or_default(),
                    a.steps.iter().map(|x| format!("{} ({})", x.label(), x.summary())).collect::<Vec<_>>().join(" → ")));
                for r in a.runs.iter().take(3) { s.push_str(&format!("  run {} · {} · {} · {}{}\n", r.id, r.status, r.item.title, crate::ui::agents::ago(r.started), r.log.last().map(|l| format!(" · {}", l.chars().take(160).collect::<String>())).unwrap_or_default())); }
            }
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
                    if let Some(v) = a["model"].as_str().filter(|v| !v.is_empty()) { x.model_pref = Some(v.into()); }
                    if let Some(v) = a["effort"].as_str().filter(|v| !v.is_empty()) { x.effort = Some(v.into()); }
                    if let Some(v) = a["mode"].as_str().filter(|v| !v.is_empty()) { x.mode = v.into(); }
                    if let Some(v) = a["role"].as_str() { x.role = if v.is_empty() { None } else { Some(v.into()) }; }
                }
                let busy = self.sess(&sid).is_some_and(|s| matches!(s.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting));
                if restart && me.as_deref() != Some(sid.as_str()) { if busy { if let Some(x) = self.sess_mut(&sid) { x.restart = true; } } else { self.restart_session(&sid, cx); } }
                self.persist(); cx.notify();
                reply(Ok(format!("Updated {}{}.", self.sess(&sid).map(|x| x.title.clone()).unwrap_or_default(), if restart && busy { " (it is working: the change applies when this turn ends)" } else { "" })))
            }
            "tern_automation" => reply(self.tool_automation(a, p, cx)),
            // (0.8.2) connectors and automations on the machine of the project (Agents v2)
            "tern_automate" => {
                // (0.8.0) a project on this Mac: its machine is this Mac's engine
                let full = self.engine_root(&p.root).unwrap_or(p.root.clone());
                let Some((mid, host_root)) = crate::core::remote::split(&full).map(|(a, b)| (a.to_string(), b.to_string())).filter(|(m, _)| crate::core::remote::link(m).ok().is_some_and(|l| l.has("agents2"))) else { return reply(Err("Connectors and automations of this kind run on a machine that stays on (a Tern Server, or another machine with Tern 0.8.2): open a project there. For this device, use tern_automation.".into())) };
                let op = a["op"].as_str().unwrap_or("list").to_string();
                let (f, args) = match op.as_str() {
                    "list" => ("auto2_list", serde_json::json!({})),
                    // (0.11.0) command connectors are retired for new ones (an MCP server, or programs in an automation's folder)
                    "connector_save" if a["connector"]["kind"] == "command" && a["connector"]["id"].as_str().is_none_or(|i| i.is_empty()) => return reply(Err("Command connectors are retired: use an MCP server (kind mcp), or write the program into the automation's folder (folder_write) and use a check or a monitor".into())),
                    "connector_save" => ("conn_save", serde_json::json!({ "connector": a["connector"] })),
                    "connector_try" => ("conn_try", serde_json::json!({ "id": a["id"] })),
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
                    o => return reply(Err(format!("Unknown op {o}: list, save, folder_write, folder_list, folder_read, run, delete, runs, task, connector_save, connector_try"))),
                };
                let root = crate::core::remote::join(&mid, "/");
                cx.spawn(async move |w, cx| {
                    let r = cx.background_executor().spawn(async move { crate::core::remote::call(&root, f, args) }).await;
                    let _ = w.update(cx, |w, cx| { w.agents2_tick(cx); w.agents_runs_tick(cx); });
                    crate::core::db::mcp::web_reply(n, r.map(|v| { let mut t = serde_json::to_string_pretty(&v).unwrap_or_default(); if op == "save" { t.push_str("\n\nSaved Off: the user turns it On in Agents (its page), after looking at it."); if let Some(c) = v["cost"].as_str() { t.push_str(&format!(" Tell the user what it costs before they turn it on: {c}")); } if v["when"]["kind"] == "check" || v["when"]["kind"] == "monitor" { t.push_str(" Write its program with folder_write; it runs after the user approves its folder (its page → Approve)."); } } if op == "connector_save" { t.push_str("\n\nIts secrets are set by the user in Agents → Connectors on that machine (hidden; you never see them)."); } t }));
                }).detach();
            }
            "tern_inbox" => {
                let p = &match a["project"].as_str().filter(|x| !x.is_empty()) { Some(name) => match self.saved.projects.iter().find(|q| q.name.eq_ignore_ascii_case(name) || q.root == name) { Some(q) => q.clone(), None => return reply(Err(format!("No project \"{name}\""))) }, None => p.clone() };
                let op = a["op"].as_str().unwrap_or("list");
                let id = a["id"].as_str().unwrap_or("");
                if op == "list" || id.is_empty() {
                    let items: Vec<String> = p.inbox.iter().filter(|i| i.state != "dismissed").take(40).map(|i| format!("- {} · id {} · {} · {}{}{}\n  {}", i.title, i.id, i.state, crate::ui::agents::ago(i.created), if i.failed { " · failed" } else { "" },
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

    fn tool_automation(&mut self, a: &Value, p: &Project, cx: &mut Context<Self>) -> Result<String, String> {
        let op = a["op"].as_str().unwrap_or("");
        let find = |w: &Workspace, id: &str| w.saved.automations.iter().find(|x| x.id == id || x.name.eq_ignore_ascii_case(id)).map(|x| x.id.clone());
        match op {
            "save" => {
                let mut v = a["automation"].clone();
                if !v.is_object() { return Err("Give `automation` (see the tool's description for its shape)".into()) }
                // the id or name of one that exists: changed, its runs kept
                let existing = v["id"].as_str().filter(|i| !i.is_empty()).and_then(|i| self.saved.automations.iter().find(|x| x.id == i).map(|x| x.id.clone()));
                if existing.is_none() { if let Some(n) = v["name"].as_str() { if let Some(other) = self.saved.automations.iter().find(|x| x.name.eq_ignore_ascii_case(n)) { return Err(format!("An automation named \"{}\" exists already (id {}): give its id to change it, or another name", other.name, other.id)) } } }
                v["id"] = Value::String(existing.clone().unwrap_or_default());
                // a change: the fields given replace those, the rest stays as it was (on stays on, its words, its setting)
                if let Some(old) = existing.as_ref().and_then(|e| self.saved.automations.iter().find(|x| &x.id == e)).and_then(|x| serde_json::to_value(x).ok()) {
                    let mut merged = old; if let (Some(m), Some(n)) = (merged.as_object_mut(), v.as_object()) { for (k, val) in n { if !val.is_null() { m.insert(k.clone(), val.clone()); } } }
                    for k in ["runs", "seen", "last_check", "primed", "last_found", "last_error", "cost"] { if let Some(m) = merged.as_object_mut() { m.remove(k); } }
                    v = merged;
                }
                if v["project"].is_null() { v["project"] = Value::String(p.root.clone()); }
                if v["name"].is_null() { v["name"] = Value::String("Automation".into()); }
                let mut auto: Automation = serde_json::from_value(v).map_err(|e| format!("Not a Tern automation: {e}"))?;
                if auto.steps.is_empty() && !matches!(auto.trigger, au::Trigger::Manual) { return Err("An automation needs at least one step".into()) }
                au::check(&auto)?;
                let was_on = existing.as_ref().and_then(|e| self.saved.automations.iter().find(|x| &x.id == e)).is_some_and(|x| x.enabled);
                if let au::Trigger::Files { pattern } = &auto.trigger { if !pattern.trim().is_empty() && !pattern.trim().ends_with('/') && au::glob_regex(pattern).is_none() { return Err(format!("The file pattern \"{pattern}\" cannot be read: use *, **, ? and {{a,b}}")) } }
                if auto.enabled && !was_on { crate::ui::automations::mark_on(&mut auto); }
                let id = self.auto_save(auto.clone(), cx);
                self.agents.page = crate::ui::agents::Page::Automation(id.clone());
                // (0.9.5) what it would do for them waits for their own Allow
                let consent = self.saved.automations.iter().find(|x| x.id == id).and_then(au::consent_needed).map(|w| format!(" {w} Tell the user plainly; you cannot allow it yourself.")).unwrap_or_default();
                Ok(format!("{}{consent}", format!("{} automation {} (id {}): {} → {}. It is {}. The user sees it in Agents (rail) with each run live.", if existing.is_some() { "Changed" } else { "Made" }, auto.name, id, auto.trigger.summary(), auto.steps.iter().map(|s| s.label()).collect::<Vec<_>>().join(" → "), if self.saved.automations.iter().find(|x| x.id == id).is_some_and(|x| x.enabled) { "on" } else { "off: enable it with op enable when the user agrees" })))
            }
            "run" | "test" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                let it = &a["item"];
                let item = Item { id: format!("manual-{}", au::now()), title: it["title"].as_str().unwrap_or(if op == "test" { "Test item" } else { "Run now" }).into(), text: it["text"].as_str().unwrap_or("").into(), url: it["url"].as_str().unwrap_or("").into() };
                let rid = self.auto_start(&id, item, op == "test", cx).ok_or("Could not start it")?;
                self.agents.page = crate::ui::agents::Page::Automation(id.clone()); self.agents.sel_run = Some(rid.clone());
                Ok(format!("Started run {rid}: the user watches it in Agents. tern_agents shows how it goes."))
            }
            "ideas" => {
                let mine = self.ideas_all();
                let mut s = String::from("Ideas kept (My ideas):\n");
                if mine.is_empty() { s.push_str("(none yet)\n"); }
                for i in &mine { s.push_str(&format!("- {} [{}{}]: {}\n", i.title, i.id, if i.shared { ", shared in the project" } else { "" }, i.words)); }
                s.push_str("Built in:\n"); for (t, w) in au::templates() { s.push_str(&format!("- {t}: {w}\n")); }
                Ok(s)
            }
            "save_idea" => {
                let id = self.idea_save(a["title"].as_str().unwrap_or(""), a["words"].as_str().unwrap_or(""), a["share"].as_bool().unwrap_or(false))?;
                cx.notify();
                Ok(format!("Kept as idea {id}{}: it shows under My ideas in Agents → New automation", if a["share"].as_bool().unwrap_or(false) { " in the project's .tern/automation-ideas.json (commit it to share it with the team)" } else { "" }))
            }
            "delete_idea" => { self.idea_delete(a["idea"].as_str().or(a["id"].as_str()).unwrap_or(""))?; cx.notify(); Ok("Idea removed".into()) }
            "run_from" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                let rid = a["run"].as_str().map(str::to_string).or_else(|| self.saved.automations.iter().find(|x| x.id == id).and_then(|x| x.runs.first()).map(|r| r.id.clone())).ok_or("It has no runs")?;
                let step = a["step"].as_u64().unwrap_or(1).max(1) as usize - 1;
                let nid = self.auto_rerun_from(&id, &rid, step, cx)?;
                self.agents.page = crate::ui::agents::Page::Automation(id.clone());
                Ok(format!("Started run {nid}: run {rid} again from step {} (same item, session and report so far)", step + 1))
            }
            "get" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                let x = self.saved.automations.iter().find(|x| x.id == id).cloned().unwrap();
                let mut s = serde_json::to_string_pretty(&serde_json::json!({"id": x.id, "name": x.name, "enabled": x.enabled, "project": x.project, "describe": x.describe, "trigger": x.trigger, "steps": x.steps, "on_fail": x.on_fail, "skip_existing": x.skip_existing})).unwrap_or_default();
                s.push_str(&format!("\nLast check: {} · found/new: {:?} · error: {} · Claude calls cost ${:.3}\nRuns (newest first):\n", if x.last_check == 0 { "never".into() } else { crate::ui::agents::ago(x.last_check) }, x.last_found, x.last_error.clone().unwrap_or("none".into()), x.cost));
                s.push_str(&format!("Next: {}\n", self.auto_next(&x).unwrap_or_else(|| if !x.enabled { "off".into() } else if self.saved.automations_paused { "paused (Pause all)".into() } else { "when its trigger fires".into() })));
                if let Some(pk) = self.auto.peek.get(&x.id) { s.push_str(&match pk { Ok(v) => format!("Check now found {} item(s): {}\n", v.len(), v.iter().map(|i| format!("{} ({})", i.title, i.id)).collect::<Vec<_>>().join("; ")), Err(e) => format!("Check now failed: {e}\n") }); }
                for r in x.runs.iter().take(10) { s.push_str(&format!("- run {} · {}{} · {} · item: {} · steps: {}\n  log: {}\n{}", r.id, r.status, if r.dry { " (test)" } else { "" }, crate::ui::agents::ago(r.started), r.item.title, r.steps.iter().enumerate().map(|(k, st)| match r.notes.get(k).filter(|n| !n.is_empty()) { Some(n) => format!("{}:{st} ({})", k + 1, n.chars().take(200).collect::<String>()), None => format!("{}:{st}", k + 1) }).collect::<Vec<_>>().join(", "), r.log.join(" | ").chars().take(1500).collect::<String>(), r.report.as_ref().map(|t| format!("  report: {}\n", t.chars().take(1500).collect::<String>())).unwrap_or_default())); }
                Ok(s)
            }
            "answer" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                let rid = a["run"].as_str().map(str::to_string).or_else(|| self.saved.automations.iter().find(|x| x.id == id).and_then(|x| x.runs.iter().find(|r| r.status == "waiting" && matches!(x.steps.get(r.at), Some(au::Step::AskMe { .. }))).map(|r| r.id.clone()))).ok_or("No run is waiting at an Ask me step")?;
                let go = a["go"].as_bool().unwrap_or(true);
                self.auto_answer(&id, &rid, go, cx);
                Ok(if go { "It goes on".into() } else { "Stopped".into() })
            }
            "pause_all" | "resume_all" => { self.auto_pause_all(op == "pause_all", cx); Ok(if op == "pause_all" { "Every automation is paused: this window's, the background engine's and those of the machines the user owns that are connected (Tern's message names any it could not reach)".into() } else { "Automations run again (here, the background engine and the user's connected machines)".into() }) }
            "check" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                self.auto_check_now(&id, cx);
                Ok("Checking now: the items it finds show on its page (no runs start). Read them with op get in a moment.".into())
            }
            "enable" | "disable" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                // (0.9.5) its actions need the person's own Allow: Claude cannot give it
                if op == "enable" { if let Some(why) = self.saved.automations.iter().find(|x| x.id == id).and_then(crate::core::automation::consent_needed) { self.open_agents(cx); return Err(format!("{why} Tell them: Agents shows an Allow card on the automation's page; you cannot allow it yourself.")) } }
                self.auto_set_on(&id, op == "enable", cx);
                Ok(format!("{} is {}", id, if op == "enable" { "on: it runs by itself while Tern is open" } else { "off" }))
            }
            "delete" => { let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?; self.auto_delete(&id, cx); Ok("Deleted".into()) }
            "stop" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                let one = a["run"].as_str().filter(|r| !r.is_empty());
                let runs: Vec<String> = self.saved.automations.iter().find(|x| x.id == id).map(|x| x.runs.iter().filter(|r| (r.status == "running" || r.status == "waiting") && one.is_none_or(|o| o == r.id)).map(|r| r.id.clone()).collect()).unwrap_or_default();
                for r in &runs { self.auto_stop(&id, r, cx); }
                Ok(format!("Stopped {} run(s)", runs.len()))
            }
            _ => Err("op: save, get, check, test, run, answer, enable, disable, delete, stop, pause_all, resume_all".into()),
        }
    }
}
