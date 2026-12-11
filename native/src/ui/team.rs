//! The project's Claude sessions as a team (see core/team.rs): new workers, tasks handed over (a session busy with
//! one gets the next when it is free), the report sent back to whoever asked when the worker's turn ends, finished
//! work in the Inbox with the checks Tern ran itself, and a word when two sessions change the same file.
use crate::core::session::Status;
use crate::core::store::{self, Session};
use crate::core::team::{self, InboxItem, TeamTask};
use crate::ui::shell::Workspace;
use gpui_kit::Context;

impl Workspace {
    pub fn project_by_id(&self, pid: &str) -> Option<&store::Project> { self.saved.projects.iter().find(|p| p.id == pid) }
    pub fn project_by_id_mut(&mut self, pid: &str) -> Option<&mut store::Project> { self.saved.projects.iter_mut().find(|p| p.id == pid) }
    /// A session of the project by its id or title (titles compared without case).
    pub fn team_find(&self, pid: &str, who: &str) -> Option<String> {
        let p = self.project_by_id(pid)?; let w = who.trim();
        p.sessions.iter().find(|s| s.id == w).or_else(|| p.sessions.iter().find(|s| s.title.eq_ignore_ascii_case(w))).or_else(|| p.sessions.iter().find(|s| s.title.to_lowercase().contains(&w.to_lowercase()) && !w.is_empty())).map(|s| s.id.clone())
    }

    /// A new session (a tab) in a project, not taking the place of the one shown: a worker, with its model, effort, mode
    /// and, when asked, its own git worktree (so it never edits the same files as the others).
    pub fn team_new_session(&mut self, pid: &str, title: &str, model: Option<String>, effort: Option<String>, mode: Option<String>, worktree: bool, cx: &mut Context<Self>) -> Result<String, String> {
        let p = self.project_by_id(pid).cloned().ok_or("No such project")?;
        let n = p.sessions.len();
        let mut s: Session = crate::ui::chat::logic::blank_session(self, if title.trim().is_empty() { format!("Worker {}", n + 1) } else { title.trim().chars().take(40).collect() });
        s.named = true;
        if let Some(m) = model.filter(|m| !m.is_empty()) { s.model_pref = Some(m); }
        if let Some(e) = effort.filter(|e| !e.is_empty()) { s.effort = Some(e); }
        if let Some(m) = mode.filter(|m| !m.is_empty()) { s.mode = m; }
        if worktree {
            if crate::core::remote::is_remote(&p.root) { return Err("Worktrees are not available for a project on another Mac yet: the worker works in the project folder".into()) }
            let w = crate::core::files::agents::wt_create(p.root.clone(), s.title.clone()).map_err(|e| e.trim_start_matches("fatal: ").chars().take(200).collect::<String>())?;
            s.wt = Some(store::Worktree { path: w.path, branch: w.branch, base: w.base, base_sha: w.base_sha, merged: false });
        }
        let id = s.id.clone();
        if let Some(q) = self.project_by_id_mut(pid) { q.sessions.push(s); }
        self.chat.dirty = true; cx.notify();
        Ok(id)
    }

    /// Hand a session a task. It starts now when the session is free, else when it next finishes. `from`: the asking
    /// session (its report goes back there); `run`: an automation run waiting for the report.
    pub fn team_send(&mut self, pid: &str, from: Option<&str>, to: &str, title: &str, brief: &str, run: Option<String>, cx: &mut Context<Self>) -> Result<TeamTask, String> {
        if from == Some(to) { return Err("A session cannot hand a task to itself".into()) }
        if self.sess(to).is_none() || self.proj_of(to).map(|p| p.id.as_str()) != Some(pid) { return Err("No such session in this project".into()) }
        let task = TeamTask { files: vec![], waiter: false, fix_round: 0, parent: None, id: format!("t{}", store::uid()), from: from.unwrap_or("").into(), to: to.into(), title: if title.trim().is_empty() { brief.lines().next().unwrap_or("Task").chars().take(60).collect() } else { title.trim().chars().take(80).collect() },
            brief: brief.to_string(), status: "sent".into(), created: team::now(), done_at: None, report: None, run };
        if let Some(q) = self.project_by_id_mut(pid) { q.team.push(task.clone()); let n = q.team.len(); if n > 300 { q.team.drain(..n - 300); } }
        self.team_deliver(to, cx);
        Ok(task)
    }
    /// Start the next waiting task of a session that is free.
    pub fn team_deliver(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(s) = self.sess(sid).cloned() else { return };
        if matches!(s.convo.status, Status::Working | Status::Waiting) { return }
        let Some(pid) = self.proj_of(sid).map(|p| p.id.clone()) else { return };
        let working = self.project_by_id(&pid).is_some_and(|p| p.team.iter().any(|t| t.to == sid && t.status == "working"));
        if working { return }
        let Some(t) = self.project_by_id(&pid).and_then(|p| p.team.iter().find(|t| t.to == sid && t.status == "sent").cloned()) else { return };
        let from_title = if t.from.is_empty() { if t.run.is_some() { "an automation".to_string() } else { "you".to_string() } } else { self.sess(&t.from).map(|x| x.title.clone()).unwrap_or("another session".into()) };
        if let Some(x) = self.project_by_id_mut(&pid).and_then(|p| p.team.iter_mut().find(|x| x.id == t.id)) { x.status = "working".into(); }
        self.chat.team_touched.remove(sid);
        // a session whose first message is a task is named after it (not after the task's long text)
        if let Some(x) = self.sess_mut(sid) { if x.convo.msgs.is_empty() && !x.named { x.title = t.title.chars().take(32).collect(); x.named = true; } }
        self.send(team::task_message(&from_title, &t.id, &t.title, &t.brief), Some(sid.to_string()), vec![], cx);
    }

    /// A session's turn ended: its working task is done (its answer is the report, sent back and put in the Inbox),
    /// the next task waiting for it starts, and automations waiting for it go on.
    pub fn team_turn_end(&mut self, sid: &str, failed: bool, cx: &mut Context<Self>) {
        let Some(p) = self.proj_of(sid).cloned() else { return };
        let Some(s) = self.sess(sid).cloned() else { return };
        if let Some(t) = p.team.iter().find(|t| t.to == sid && t.status == "working").cloned() {
            let report = team::last_answer(&s.convo.msgs);
            if let Some(x) = self.project_by_id_mut(&p.id).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.status = if failed { "failed".into() } else { "done".into() }; x.done_at = Some(team::now()); x.report = Some(report.clone()); }
            // back to whoever asked
            let waited = self.project_by_id(&p.id).and_then(|q| q.team.iter().find(|x| x.id == t.id)).is_some_and(|x| x.waiter);
            let to_sender = !t.from.is_empty() && !waited && self.sess(&t.from).is_some();
            let msg = team::report_message(&s.title, &t.id, &t.title, !failed, &report);
            // an automation's task reports at once (its run goes on); other work reports once Tern checked it
            if t.run.is_some() && to_sender { self.send(msg.clone(), Some(t.from.clone()), vec![], cx); }
            // the Inbox: what it did, the files it changed, and the checks Tern runs itself; a follow-up (send back, fix
            // round) carries on its first item: the same title, what was asked, every file so far
            let mut files: Vec<String> = self.chat.team_touched.get(sid).cloned().unwrap_or_default();
            let first = t.parent.as_ref().and_then(|pt| p.inbox.iter().find(|i| i.task.as_deref() == Some(pt.as_str())).cloned());
            let (title, asked) = match &first {
                Some(f) => { for x in &f.files { if !files.contains(x) { files.insert(0, x.clone()); } } (f.title.clone(), format!("{}\n\nThen: {} — {}", f.asked, t.title, t.brief.chars().take(600).collect::<String>())) }
                None => (format!("{} · {}", s.title, t.title), t.brief.clone()),
            };
            let item = InboxItem { pr: first.as_ref().and_then(|f| f.pr.clone()), id: format!("i{}", store::uid()), kind: "task".into(), title, summary: report.chars().take(4000).collect(), sid: Some(sid.to_string()), task: Some(t.id.clone()),
                automation: None, files, checks: vec![], state: "new".into(), created: team::now(), failed, asked, hold: if t.run.is_none() && to_sender { Some((t.from.clone(), msg)) } else { None } };
            let iid = item.id.clone();
            if t.run.is_none() { self.inbox_add(&p.id, item, cx); if !self.chat.verify_wait.contains(sid) { self.team_verify(&p.id, &iid, cx); } }
            if !self.window_active { crate::core::files::notify(&format!("{} finished", s.title), &t.title); }
            if let Some(run) = t.run.clone() { self.auto_report(&run, &report, failed, cx); }
        }
        // a session finishing can start automations (When … finishes)
        self.auto_session_done(&p.id, sid, cx);
        self.team_deliver(sid, cx);
    }

    /// A turn's checkpoint is in: the files it changed (also by shell commands) go on that session's newest Inbox item,
    /// except, in a folder shared with other sessions, files another session edited.
    pub fn team_checkpoint(&mut self, sid: &str, cwd: &str, files: &[String], cx: &mut Context<Self>) {
        self.chat.verify_wait.remove(sid);
        let Some(p) = self.proj_of(sid).cloned() else { return };
        // a worktree that changed after its merge has work to merge again
        if !files.is_empty() { if let Some(w) = self.sess_mut(sid).and_then(|s| s.wt.as_mut()) { w.merged = false; } }
        let shared = self.sess(sid).is_some_and(|s| s.wt.is_none());
        let others: Vec<String> = if shared { p.sessions.iter().filter(|s| s.id != sid && s.wt.is_none()).flat_map(|s| self.chat.team_touched.get(&s.id).cloned().unwrap_or_default()).collect() } else { vec![] };
        let abs: Vec<String> = files.iter().map(|f| if f.starts_with('/') { f.clone() } else { format!("{}/{}", cwd.trim_end_matches('/'), f) }).filter(|f| !others.contains(f)).collect();
        // the task whose turn this was: the newest one of this session that just finished, and only when this turn was
        // that task's (a plain chat turn afterwards is not)
        let now = team::now();
        let last_user = self.sess(sid).and_then(|s| s.convo.msgs.iter().rev().find_map(|m| if let crate::core::claude::Msg::User { text, .. } = m { Some(text.clone()) } else { None })).unwrap_or_default();
        let Some(t) = p.team.iter().filter(|t| t.to == sid && (t.status == "done" || t.status == "failed") && t.done_at.is_some_and(|d| now.saturating_sub(d) < 600_000)).max_by_key(|t| t.done_at).cloned().filter(|t| last_user.contains(&format!("(task {})", t.id))) else { self.persist(); return };
        if let Some(x) = self.project_by_id_mut(&p.id).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { for f in &abs { if !x.files.contains(f) { x.files.push(f.clone()); } } }
        // its Inbox item (a task's, or its run's once that is filed), while it waits for a decision
        let mut found = None;
        if let Some(it) = self.project_by_id_mut(&p.id).and_then(|q| q.inbox.iter_mut().find(|i| (i.state == "new" || i.state == "seen") && (i.task.as_deref() == Some(t.id.as_str()) || (i.kind == "run" && t.run.is_some() && i.sid.as_deref() == Some(sid) && i.created >= t.created)))) {
            for f in abs { if !it.files.contains(&f) { it.files.push(f); } }
            if it.kind == "task" { found = Some(it.id.clone()); }
        }
        self.persist(); cx.notify();
        if let Some(iid) = found { self.team_verify(&p.id, &iid, cx); }
    }
    /// The work of an Inbox item is complete (its files known): Tern runs the project's checks on it when it changed
    /// files, then the report goes to whoever handed the task out with the checks' result (or the work goes back to be
    /// fixed). Work that changed nothing is not checked, and its report goes at once.
    pub fn team_verify(&mut self, pid: &str, iid: &str, cx: &mut Context<Self>) {
        if !self.chat.verified.insert(iid.to_string()) { return }
        let Some(p) = self.project_by_id(pid).cloned() else { return };
        let Some(item) = p.inbox.iter().find(|i| i.id == iid).cloned() else { return };
        if item.files.is_empty() || p.checks.is_empty() || crate::core::remote::is_remote(&p.root) { self.release_report(pid, iid, None, cx); return }
        self.inbox_run_checks(pid, iid, cx);
    }
    /// Send a held report to whoever handed the task out, with Tern's checks (None: none ran).
    pub fn release_report(&mut self, pid: &str, iid: &str, checks: Option<&[(String, bool, String)]>, cx: &mut Context<Self>) {
        let Some((to, msg)) = self.project_by_id_mut(pid).and_then(|q| q.inbox.iter_mut().find(|i| i.id == iid)).and_then(|i| i.hold.take()) else { return };
        let line = match checks { Some(c) if c.iter().all(|x| x.1) => format!("\n\nTern's checks: all pass ({}).", c.iter().map(|x| x.0.clone()).collect::<Vec<_>>().join(", ")), Some(c) => format!("\n\nTern's checks: {} of {} fail ({}). Look before approving.", c.iter().filter(|x| !x.1).count(), c.len(), c.iter().filter(|x| !x.1).map(|x| x.0.clone()).collect::<Vec<_>>().join(", ")), None => String::new() };
        self.persist();
        if self.sess(&to).is_some() { self.send(format!("{msg}{line}"), Some(to), vec![], cx); }
    }
    /// Its tasks fail (or one of them): whoever handed them hears it, runs waiting on them end.
    pub fn team_cancel(&mut self, sid: &str, task: Option<&str>, why: &str, cx: &mut Context<Self>) { self.team_cancel_by(sid, task, why, None, cx) }
    pub fn team_cancel_by(&mut self, sid: &str, task: Option<&str>, why: &str, by: Option<&str>, cx: &mut Context<Self>) {
        let mut ended: Vec<TeamTask> = vec![];
        for p in self.saved.projects.iter_mut() { for t in p.team.iter_mut().filter(|t| t.to == sid && (t.status == "sent" || t.status == "working") && task.is_none_or(|x| x == t.id)) { ended.push(t.clone()); t.status = "cancelled".into(); t.done_at = Some(team::now()); t.report = Some(why.to_string()); } }
        let title = self.sess(sid).map(|s| s.title.clone()).unwrap_or("a session".into());
        for t in ended {
            if t.status == "working" && task.is_some() { self.stop(sid, cx); }
            if !t.from.is_empty() && t.from != sid && by != Some(t.from.as_str()) && self.sess(&t.from).is_some() { self.send(format!("{}{title} · {} (task {}, cancelled)\n\n{why}", team::REPORT_MARK, t.title, t.id), Some(t.from.clone()), vec![], cx); }
            if let Some(run) = t.run.clone() { if let Some(aid) = self.saved.automations.iter().find(|a| a.runs.iter().any(|r| r.id == run)).map(|a| a.id.clone()) { self.auto_finish(&aid, &run, "failed", why, cx); } }
        }
        self.persist(); cx.notify();
    }

    /// The checks failed on finished work: with the project's "fix until the checks pass", it goes back to the session
    /// that did it with their output, as a new task (up to the project's number of times).
    fn checks_fix(&mut self, pid: &str, iid: &str, failed: &[(String, String)], cx: &mut Context<Self>) -> bool {
        let Some(p) = self.project_by_id(pid).cloned() else { return false };
        if p.checks_fix == 0 { return false }
        let Some(item) = p.inbox.iter().find(|i| i.id == iid).cloned() else { return false };
        if item.state != "new" && item.state != "seen" { return false }
        if item.files.is_empty() { return false } // a review, a summary, an answer: nothing of its own to fix
        let Some(sid) = item.sid.clone() else { return false };
        let task = item.task.as_ref().and_then(|t| p.team.iter().find(|x| &x.id == t)).cloned();
        let round = task.as_ref().map(|t| t.fix_round).unwrap_or(0);
        if round >= p.checks_fix { return false }
        // a fix round that changed nothing (the session explained why instead): another try would change nothing either
        if round > 0 && task.as_ref().is_some_and(|t| t.files.is_empty()) && !self.chat.team_touched.get(&sid).is_some_and(|f| !f.is_empty()) { return false }
        let out: String = failed.iter().map(|(c, o)| format!("$ {c}\n{}", o.lines().rev().take(25).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"))).collect::<Vec<_>>().join("\n\n");
        let brief = format!("Tern's checks fail on your last work. Fix it so they pass, then say what you changed.\n\n{out}");
        let title = format!("Fix the checks ({}/{})", round + 1, p.checks_fix);
        let from = item.task.as_ref().and_then(|t| p.team.iter().find(|x| &x.id == t)).map(|t| t.from.clone()).filter(|f| !f.is_empty());
        if let Ok(t) = self.team_send(pid, from.as_deref(), &sid, &title, &brief, None, cx) {
            if let Some(x) = self.project_by_id_mut(pid).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.fix_round = round + 1; x.parent = item.task.clone(); }
            self.inbox_state(iid, "sent back", cx);
            return true
        }
        false
    }

    pub fn inbox_add(&mut self, pid: &str, item: InboxItem, cx: &mut Context<Self>) {
        if let Some(q) = self.project_by_id_mut(pid) { q.inbox.insert(0, item); q.inbox.truncate(200); }
        self.persist(); cx.notify();
    }
    /// The project's checks (Agents → Inbox → Checks), run by Tern in the session's folder (its worktree when it has one).
    pub fn inbox_run_checks(&mut self, pid: &str, iid: &str, cx: &mut Context<Self>) {
        let Some(p) = self.project_by_id(pid).cloned() else { return };
        if p.checks.is_empty() || crate::core::remote::is_remote(&p.root) { return }
        let dir = p.inbox.iter().find(|i| i.id == iid).and_then(|i| i.sid.clone()).and_then(|sid| self.sess(&sid).and_then(|s| s.wt.as_ref().map(|w| w.path.clone()))).unwrap_or(p.root.clone());
        let (pid, iid, cmds) = (pid.to_string(), iid.to_string(), p.checks.clone());
        self.agents.checks_running.insert(iid.clone()); cx.notify();
        cx.spawn(async move |w, cx| {
            let res = cx.background_executor().spawn(async move {
                // one folder runs its checks one set at a time (two `cargo test` in one folder collide)
                let lock = { static Q: std::sync::Mutex<Option<std::collections::HashMap<String, std::sync::Arc<std::sync::Mutex<()>>>>> = std::sync::Mutex::new(None);
                    let mut q = Q.lock().unwrap_or_else(|e| e.into_inner()); q.get_or_insert_with(Default::default).entry(dir.clone()).or_default().clone() };
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                cmds.into_iter().map(|c| {
                    let out = std::process::Command::new("/bin/zsh").args(["-lc", &c]).current_dir(&dir).env("PATH", crate::backend::extras::full_path()).output();
                    match out { Ok(o) => { let all = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)); let l: Vec<&str> = all.lines().collect(); (c, o.status.success(), l[l.len().saturating_sub(30)..].join("\n")) } Err(e) => (c, false, e.to_string()) }
                }).collect::<Vec<_>>()
            }).await;
            let _ = w.update(cx, |w, cx| {
                w.agents.checks_running.remove(&iid);
                let failed: Vec<(String, String)> = res.iter().filter(|c| !c.1).map(|c| (c.0.clone(), c.2.clone())).collect();
                if let Some(i) = w.project_by_id_mut(&pid).and_then(|p| p.inbox.iter_mut().find(|i| i.id == iid)) { i.checks = res; }
                w.persist(); cx.notify();
                let res = w.project_by_id(&pid).and_then(|p| p.inbox.iter().find(|i| i.id == iid)).map(|i| i.checks.clone()).unwrap_or_default();
                let fixing = !failed.is_empty() && w.checks_fix(&pid, &iid, &failed, cx);
                if fixing { if let Some(i) = w.project_by_id_mut(&pid).and_then(|p| p.inbox.iter_mut().find(|i| i.id == iid)) { i.hold = None; } } // the fix round's report is the one that goes
                else { w.release_report(&pid, &iid, Some(&res), cx); }
            });
        }).detach();
    }

    /// Files a session changed (from its tool calls); two sessions without worktrees on one file: the user hears it.
    pub fn team_touch(&mut self, sid: &str, files: &[String], cx: &mut Context<Self>) {
        let e = self.chat.team_touched.entry(sid.to_string()).or_default();
        for f in files { if !e.contains(f) { e.push(f.clone()); } }
        let Some(p) = self.proj_of(sid).cloned() else { return };
        if !files.is_empty() { if let Some(w) = self.sess_mut(sid).and_then(|s| s.wt.as_mut()) { w.merged = false; } }
        if self.sess(sid).is_some_and(|s| s.wt.is_some()) { return }
        let shared: Vec<(String, Vec<String>)> = p.sessions.iter().filter(|s| s.wt.is_none()).filter_map(|s| self.chat.team_touched.get(&s.id).map(|f| (s.id.clone(), f.clone()))).collect();
        for (file, who) in team::overlaps(&shared) {
            if !files.contains(&file) { continue }
            let key = format!("{file}\u{1}{}", who.join(","));
            if !self.chat.team_warned.insert(key) { continue }
            let names: Vec<String> = who.iter().filter_map(|x| self.sess(x).map(|s| s.title.clone())).collect();
            let rel = file.strip_prefix(&format!("{}/", p.root)).unwrap_or(&file).to_string();
            self.flash(&format!("{} both changed {rel}", names.join(" and ")), cx);
            if !self.window_active { crate::core::files::notify("Two sessions changed the same file", &format!("{}: {rel}", names.join(" and "))); }
        }
    }

    /// The team as text for Claude (tern_sessions).
    pub fn team_text(&self, pid: &str, me: Option<&str>) -> String {
        let Some(p) = self.project_by_id(pid) else { return "No project".into() };
        let mut out = format!("Claude sessions of the project {} (you can hand any of them a task with tern_send; its report comes back to you):\n", p.name);
        for s in &p.sessions {
            let state = match s.convo.status { Status::Working => "working", Status::Waiting => "waiting for the user", Status::Error => "stopped with an error", _ => "free" };
            let task = p.team.iter().filter(|t| t.to == s.id && (t.status == "working" || t.status == "sent")).map(|t| format!("{} ({})", t.title, t.status)).collect::<Vec<_>>();
            out.push_str(&format!("- {}{} · id {} · {}{}{} · {} · cost ${:.2}{}{}\n", s.title, if me == Some(s.id.as_str()) { " (you)" } else { "" }, s.id, s.model_pref.clone().or(s.convo.model.clone()).unwrap_or("default model".into()),
                s.effort.as_ref().map(|e| format!(" · {e} effort")).unwrap_or_default(), s.role.as_ref().map(|r| format!(" · {r}")).unwrap_or_default(), state, s.convo.cost,
                s.wt.as_ref().map(|w| format!(" · own worktree {}", w.branch)).unwrap_or_default(), if task.is_empty() { String::new() } else { format!(" · tasks: {}", task.join("; ")) }));
        }
        let open: Vec<&TeamTask> = p.team.iter().filter(|t| t.status == "sent" || t.status == "working").collect();
        if !open.is_empty() { out.push_str(&format!("\nOpen tasks: {}\n", open.iter().map(|t| format!("{} → {} ({})", t.id, self.sess(&t.to).map(|s| s.title.clone()).unwrap_or_default(), t.status)).collect::<Vec<_>>().join(", "))); }
        out
    }

    /// The plan approved as the team's work: this session becomes the manager and splits it into tasks for workers.
    pub fn plan_to_team(&mut self, sid: &str, plan_id: &str, cx: &mut Context<Self>) {
        self.answer_card(sid, plan_id, Some("allowAlways"), None, None, cx);
        if let Some(pid) = self.proj_of(sid).map(|p| p.id.clone()) { if let Some(p) = self.project_by_id_mut(&pid) { for x in p.sessions.iter_mut() { if x.id == sid { x.role = Some("manager".into()); } else if x.role.as_deref() == Some("manager") { x.role = None; } } } }
        self.send("Run this plan as the team's manager instead of doing all of it yourself: split it into independent tasks (each owning its own files), see the team with tern_sessions, add workers with tern_new_session where needed (a strong model for hard parts, a fast one for routine ones, their own worktrees for code), hand each a clear brief with tern_send, then wait for their reports, check them (the Inbox shows the checks Tern ran), and tell me when it is done.".into(), Some(sid.to_string()), vec![], cx);
    }

    /// A worker in plan mode stopped at its plan: the session that handed it the task gets the plan to approve.
    pub fn team_plan(&mut self, sid: &str, plan: &str, cx: &mut Context<Self>) {
        let Some(p) = self.proj_of(sid).cloned() else { return };
        let Some(t) = p.team.iter().find(|t| t.to == sid && t.status == "working" && !t.from.is_empty()).cloned() else { return };
        if self.sess(&t.from).is_none() { return }
        let worker = self.sess(sid).map(|s| s.title.clone()).unwrap_or_default();
        self.send(format!("📋 Plan from {worker} for task {} ({}):\n\n{}\n\n— Approve it with tern_approve_plan {{\"session\": \"{worker}\"}}, or send it back with feedback (approve false).", t.id, t.title, plan.chars().take(8000).collect::<String>()), Some(t.from.clone()), vec![], cx);
    }
}
