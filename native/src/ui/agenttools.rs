//! Claude's tools for Agents (tern_agents, tern_sessions, tern_send, tern_new_session, tern_session_update,
//! tern_automation, tern_inbox, tern_project_checks): everything a user can do in Agents, Claude can do from the chat —
//! set up a team, hand tasks out, build and run automations, act on the Inbox. The window answers them.
use crate::core::automation::{self as au, Automation, Item};
use crate::core::store::Project;
use crate::ui::shell::Workspace;
use gpui_kit::{Context, Window};
use serde_json::Value;

pub const TOOLS: [&str; 8] = ["tern_agents", "tern_sessions", "tern_send", "tern_new_session", "tern_session_update", "tern_automation", "tern_inbox", "tern_project_checks"];

impl Workspace {
    /// Everything set up in Agents, as text for Claude.
    pub fn agents_text(&self) -> String {
        let mut s = String::new();
        for p in &self.saved.projects {
            if p.sessions.is_empty() && p.inbox.is_empty() { continue }
            s.push_str(&self.team_text(&p.id, None));
            let new = p.inbox.iter().filter(|i| i.state == "new").count();
            s.push_str(&format!("Inbox: {} item(s), {new} new{}\n\n", p.inbox.len(), if p.checks.is_empty() { String::new() } else { format!(" · checks Tern runs: {}", p.checks.join("; ")) }));
        }
        if self.saved.automations.is_empty() { s.push_str("Automations: none yet.\n"); }
        else {
            s.push_str("Automations:\n");
            for a in &self.saved.automations {
                s.push_str(&format!("- {} · id {} · {} · {}{}\n  steps: {}\n", a.name, a.id, if a.enabled { "on" } else { "off" }, a.trigger.summary(), a.project.as_ref().map(|p| format!(" · project {p}")).unwrap_or_default(),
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
                let task = a["task"].as_str().unwrap_or("").to_string();
                if task.trim().is_empty() { return reply(Err("Give the task".into())) }
                match self.team_send(&pid, me.as_deref(), &sid, a["title"].as_str().unwrap_or(""), &task, None, cx) {
                    Err(e) => reply(Err(e)),
                    Ok(t) => {
                        let who = self.sess(&sid).map(|s| s.title.clone()).unwrap_or_default();
                        let wait = a["wait_seconds"].as_u64().unwrap_or(0).min(1800);
                        if wait == 0 { return reply(Ok(format!("Task {} sent to {who} ({}). Its report comes back to you as a message when it finishes.", t.id, if t.status == "working" || self.sess(&sid).is_some_and(|s| s.convo.status == crate::core::session::Status::Working) { "working on it" } else { "it starts when it is free" }))) }
                        let (tid, pid2) = (t.id.clone(), pid.clone());
                        cx.spawn(async move |w, cx| {
                            let start = std::time::Instant::now();
                            loop {
                                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                                let r = w.update(cx, |w, _| w.saved.projects.iter().find(|p| p.id == pid2).and_then(|p| p.team.iter().find(|x| x.id == tid)).filter(|x| x.status == "done" || x.status == "failed").map(|x| format!("{} · {}\n{}", x.title, x.status, x.report.clone().unwrap_or_default())));
                                match r { Ok(Some(t)) => { crate::core::db::mcp::web_reply(n, Ok(t)); return } Err(_) => return, _ => {} }
                                if start.elapsed().as_secs() >= wait { crate::core::db::mcp::web_reply(n, Ok(format!("Still working on task {tid}; its report comes to you as a message when it finishes."))); return }
                            }
                        }).detach();
                    }
                }
            }
            "tern_new_session" => {
                let s = |k: &str| a[k].as_str().map(str::to_string).filter(|x| !x.is_empty());
                match self.team_new_session(&pid, a["title"].as_str().unwrap_or(""), s("model"), s("effort"), s("mode"), a["worktree"].as_bool().unwrap_or(false), cx) {
                    Err(e) => reply(Err(e)),
                    Ok(sid) => {
                        if let Some(r) = s("role") { if let Some(x) = self.sess_mut(&sid) { x.role = Some(r); } }
                        let title = self.sess(&sid).map(|x| x.title.clone()).unwrap_or_default();
                        let mut out = format!("Added {title} (id {sid}).");
                        if let Some(task) = s("task") { match self.team_send(&pid, me.as_deref(), &sid, "", &task, None, cx) { Ok(t) => out.push_str(&format!(" It got task {}; its report comes back to you.", t.id)), Err(e) => out.push_str(&format!(" The task was not sent: {e}")) } }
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
                if restart && me.as_deref() != Some(sid.as_str()) { self.restart_session(&sid, cx); }
                self.persist(); cx.notify();
                reply(Ok(format!("Updated {}.", self.sess(&sid).map(|x| x.title.clone()).unwrap_or_default())))
            }
            "tern_automation" => reply(self.tool_automation(a, p, cx)),
            "tern_inbox" => {
                let op = a["op"].as_str().unwrap_or("list");
                let id = a["id"].as_str().unwrap_or("");
                if op == "list" || id.is_empty() {
                    let items: Vec<String> = p.inbox.iter().filter(|i| i.state != "dismissed").take(40).map(|i| format!("- {} · id {} · {} · {}{}{}\n  {}", i.title, i.id, i.state, crate::ui::agents::ago(i.created), if i.failed { " · failed" } else { "" },
                        if i.checks.is_empty() { String::new() } else { format!(" · checks: {}", i.checks.iter().map(|c| format!("{} {}", c.0, if c.1 { "passed" } else { "FAILED" })).collect::<Vec<_>>().join(", ")) }, i.summary.chars().take(400).collect::<String>().replace('\n', " "))).collect();
                    return reply(Ok(if items.is_empty() { "The Inbox is empty.".into() } else { items.join("\n") }))
                }
                let Some(item) = p.inbox.iter().find(|i| i.id == id).cloned() else { return reply(Err(format!("No Inbox item {id}"))) };
                match op {
                    "approve" => { self.inbox_state(id, "approved", cx); reply(Ok("Approved".into())) }
                    "dismiss" => { self.inbox_state(id, "dismissed", cx); reply(Ok("Dismissed".into())) }
                    "merge" => { let Some(sid) = item.sid.clone() else { return reply(Err("No session did this".into())) }; if self.sess(&sid).and_then(|s| s.wt.clone()).is_none() { return reply(Err("Its session has no worktree: the changes are in the project already".into())) } self.wt_merge(&sid, cx); self.inbox_state(id, "approved", cx); reply(Ok("Merged (see the flash in Tern for the result)".into())) }
                    "send_back" => { let Some(sid) = item.sid.clone() else { return reply(Err("No session did this".into())) }; let c = a["comment"].as_str().unwrap_or(""); if c.trim().is_empty() { return reply(Err("Give the comment".into())) } self.send(format!("Feedback on your last work: {c}"), Some(sid), vec![], cx); self.inbox_state(id, "sent back", cx); reply(Ok("Sent back to the session".into())) }
                    "review" => { self.inbox_fresh_review(id, cx); reply(Ok("A fresh Claude is reviewing it; its verdict comes to the Inbox".into())) }
                    _ => reply(Err("op: list, approve, dismiss, send_back, merge, review".into())),
                }
            }
            "tern_project_checks" => {
                let list: Vec<String> = a["checks"].as_array().map(|v| v.iter().filter_map(|x| x.as_str()).map(str::to_string).filter(|x| !x.trim().is_empty()).collect()).unwrap_or_default();
                if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == pid) { q.checks = list.clone(); }
                self.agents.checks = None; self.persist(); cx.notify();
                reply(Ok(if list.is_empty() { "No checks: Tern runs none.".into() } else { format!("Tern now runs on finished work: {}", list.join("; ")) }))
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
                if v["project"].is_null() { v["project"] = Value::String(p.root.clone()); }
                if v["name"].is_null() { v["name"] = Value::String("Automation".into()); }
                let mut auto: Automation = serde_json::from_value(v).map_err(|e| format!("Not a Tern automation: {e}"))?;
                if auto.steps.is_empty() && !matches!(auto.trigger, au::Trigger::Manual) { return Err("An automation needs at least one step".into()) }
                if auto.enabled { auto.last_check = 0; }
                let id = self.auto_save(auto.clone(), cx);
                self.agents.page = crate::ui::agents::Page::Automation(id.clone()); self.center = crate::ui::shell::Center::Agents;
                Ok(format!("{} automation {} (id {}): {} → {}. It is {}. The user sees it in Agents (rail) with each run live.", if existing.is_some() { "Changed" } else { "Made" }, auto.name, id, auto.trigger.summary(), auto.steps.iter().map(|s| s.label()).collect::<Vec<_>>().join(" → "), if auto.enabled { "on" } else { "off: enable it with op enable when the user agrees" }))
            }
            "run" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                let it = &a["item"];
                let item = Item { id: format!("manual-{}", au::now()), title: it["title"].as_str().unwrap_or("Run now").into(), text: it["text"].as_str().unwrap_or("").into(), url: it["url"].as_str().unwrap_or("").into() };
                let rid = self.auto_start(&id, item, cx).ok_or("Could not start it")?;
                self.agents.page = crate::ui::agents::Page::Automation(id.clone()); self.agents.sel_run = Some(rid.clone()); self.center = crate::ui::shell::Center::Agents;
                Ok(format!("Started run {rid}: the user watches it in Agents. tern_agents shows how it goes."))
            }
            "enable" | "disable" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                if let Some(x) = self.saved.automations.iter_mut().find(|x| x.id == id) { x.enabled = op == "enable"; if x.enabled { x.last_check = 0; } }
                self.persist(); cx.notify();
                Ok(format!("{} is {}", id, if op == "enable" { "on: it runs by itself while Tern is open" } else { "off" }))
            }
            "delete" => { let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?; self.saved.automations.retain(|x| x.id != id); self.persist(); cx.notify(); Ok("Deleted".into()) }
            "stop" => {
                let id = find(self, a["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
                let runs: Vec<String> = self.saved.automations.iter().find(|x| x.id == id).map(|x| x.runs.iter().filter(|r| r.status == "running" || r.status == "waiting").map(|r| r.id.clone()).collect()).unwrap_or_default();
                for r in &runs { self.auto_stop(&id, r, cx); }
                Ok(format!("Stopped {} run(s)", runs.len()))
            }
            _ => Err("op: save, run, enable, disable, delete, stop".into()),
        }
    }
}
