//! The project's Claude sessions as a team (see core/team.rs): new workers, tasks handed over (a session busy with
//! one gets the next when it is free), the report sent back to whoever asked when the worker's turn ends, finished
//! work in the Inbox with the checks Tern ran itself, and a word when two sessions change the same file.
#[allow(unused_imports)] use crate::ui::parts::{VIEW};
use crate::core::session::Status;
use crate::core::store::{self, Session};
use crate::core::team::{self, InboxItem, TeamTask};
use crate::ui::shell::Workspace;
use gpui_kit::Context;

/// Checks running now (Inbox item → its process group) and the ones the user stopped.
static CHECK_PIDS: std::sync::Mutex<Vec<(String, u32)>> = std::sync::Mutex::new(Vec::new());
static CHECK_STOPPED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);
/// One check command in its folder: CI=1 (no watch modes or prompts), its own process group, killed past `limit` or
/// on Stop; its output is read on the side, so a child left holding the pipes never makes Tern wait.
fn run_check(cmd: &str, dir: &str, limit: std::time::Duration, iid: &str) -> std::io::Result<std::process::Output> {
    use std::io::Read; use std::os::unix::process::CommandExt;
    let mut child = std::process::Command::new("/bin/zsh").args(["-lc", cmd]).current_dir(dir).env("PATH", crate::backend::extras::full_path()).env("CI", "1")
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).process_group(0).spawn()?;
    let pid = child.id();
    struct Gone(u32); impl Drop for Gone { fn drop(&mut self) { CHECK_PIDS.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| x.1 != self.0); } }
    CHECK_PIDS.lock().unwrap_or_else(|e| e.into_inner()).push((iid.to_string(), pid)); let _gone = Gone(pid);
    let buf = std::sync::Arc::new(std::sync::Mutex::new((Vec::<u8>::new(), Vec::<u8>::new())));
    let (mut so, mut se) = (child.stdout.take(), child.stderr.take());
    let (b1, b2) = (buf.clone(), buf.clone());
    let r1 = std::thread::spawn(move || { let mut v = vec![]; if let Some(o) = so.as_mut() { let _ = o.read_to_end(&mut v); } b1.lock().unwrap_or_else(|e| e.into_inner()).0 = v; });
    let r2 = std::thread::spawn(move || { let mut v = vec![]; if let Some(o) = se.as_mut() { let _ = o.read_to_end(&mut v); } b2.lock().unwrap_or_else(|e| e.into_inner()).1 = v; });
    let t0 = std::time::Instant::now(); let mut note = String::new();
    let status = loop {
        if let Some(st) = child.try_wait()? { break st }
        let stopped = CHECK_STOPPED.lock().unwrap_or_else(|e| e.into_inner()).contains(iid);
        if stopped || t0.elapsed() >= limit {
            let _ = std::process::Command::new("/bin/kill").args(["-9", &format!("-{pid}")]).status();
            note = if stopped { "\n(stopped by the user)".into() } else { format!("\n(Tern stopped it after {} min: the checks' time limit)", limit.as_secs() / 60) };
            break child.wait()?
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    // its output: what came until the pipes closed, at most 2 s more
    let t1 = std::time::Instant::now(); while !(r1.is_finished() && r2.is_finished()) && t1.elapsed() < std::time::Duration::from_secs(2) { std::thread::sleep(std::time::Duration::from_millis(50)); }
    let (stdout, mut stderr) = std::mem::take(&mut *buf.lock().unwrap_or_else(|e| e.into_inner()));
    stderr.extend_from_slice(note.as_bytes());
    Ok(std::process::Output { status, stdout, stderr })
}
/// Stop the checks running for an Inbox item (its process groups are killed; the rest are not started).
pub fn stop_checks(iid: &str) {
    CHECK_STOPPED.lock().unwrap_or_else(|e| e.into_inner()).insert(iid.to_string());
    for (_, pid) in CHECK_PIDS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|x| x.0 == iid) { let _ = std::process::Command::new("/bin/kill").args(["-9", &format!("-{pid}")]).status(); }
}

impl Workspace {
    /// This turn's checkpoint (still being made) belongs to this task. True: one is coming.
    fn claim_checkpoint(&mut self, sid: &str, tid: &str) -> bool {
        match self.chat.verify_task.get_mut(sid).and_then(|q| q.back_mut()) { Some(slot) if slot.is_none() => { *slot = Some(tid.to_string()); true } Some(slot) => slot.as_deref() == Some(tid), None => false }
    }
    pub fn checkpoint_pending(&self, sid: &str) -> bool { self.chat.verify_task.get(sid).is_some_and(|q| !q.is_empty()) }
    pub fn project_by_id(&self, pid: &str) -> Option<&store::Project> { self.saved.projects.iter().find(|p| p.id == pid) }
    pub fn project_by_id_mut(&mut self, pid: &str) -> Option<&mut store::Project> { self.saved.projects.iter_mut().find(|p| p.id == pid) }
    /// A session of the project by its id or title (titles compared without case).
    pub fn team_find(&self, pid: &str, who: &str) -> Option<String> {
        let p = self.project_by_id(pid)?; let w = who.trim();
        p.sessions.iter().find(|s| s.id == w).or_else(|| p.sessions.iter().find(|s| s.title.eq_ignore_ascii_case(w))).or_else(|| p.sessions.iter().find(|s| s.title.to_lowercase().contains(&w.to_lowercase()) && !w.is_empty())).map(|s| s.id.clone())
    }

    /// A new session (a tab) in a project, not taking the place of the one shown: a worker, with its model, effort, mode
    /// and, when asked, its own git worktree (so it never edits the same files as the others).
    pub fn team_new_session(&mut self, pid: &str, title: &str, model: Option<String>, effort: Option<String>, mode: Option<String>, worktree: bool, cx: &mut Context<Self>) -> Result<String, String> { self.team_new_session_in(pid, title, model, effort, mode, worktree, "", cx) }
    /// (0.12.0) With its worktree branched from `repo`, a repository folder inside the project (empty: the project's
    /// own, or the one its folder holds); checked on the machine that has the project.
    #[allow(clippy::too_many_arguments)]
    pub fn team_new_session_in(&mut self, pid: &str, title: &str, model: Option<String>, effort: Option<String>, mode: Option<String>, worktree: bool, repo: &str, cx: &mut Context<Self>) -> Result<String, String> {
        let p = self.project_by_id(pid).cloned().ok_or("No such project")?;
        // the machine runs this project's team: the session is made there (tasks can go to it at once), shown here
        if let Some(root) = self.server_team(pid) {
            let host_root = crate::core::remote::split(&root).map(|x| x.1.to_string()).unwrap_or_default();
            let sid = crate::core::remote::call(&root, "team_new_session", serde_json::json!({ "root": host_root, "title": title, "model": model.clone().unwrap_or_default(), "effort": effort.clone().unwrap_or_default(), "mode": mode.clone().unwrap_or_default(), "worktree": worktree, "repo": repo }))?;
            // with its own worktree there: (sid, where it works)
            let (sid, wt) = match sid.as_str() { Some(x) => (x.to_string(), None), None => (sid["sid"].as_str().unwrap_or("").to_string(), serde_json::from_value::<store::Worktree>(sid["wt"].clone()).ok()) };
            if sid.is_empty() { return Err("The other machine did not add it".into()) }
            let mut s: Session = crate::ui::chat::logic::blank_session(self, if title.trim().is_empty() { format!("Worker {}", p.sessions.len() + 1) } else { title.trim().chars().take(40).collect() });
            s.id = sid.clone(); s.named = true; s.remote_title = s.title.clone();
            if let Some(m) = model.filter(|m| !m.is_empty()) { s.model_pref = Some(m); }
            if let Some(e) = effort.filter(|e| !e.is_empty()) { s.effort = Some(e); }
            if let Some(m) = mode.filter(|m| !m.is_empty()) { s.mode = m; }
            if let Some(((id, _), w)) = crate::core::remote::split(&root).zip(wt) { s.wt = Some(store::Worktree { path: crate::core::remote::join(id, &w.path), ..w }); }
            if let Some(q) = self.project_by_id_mut(pid) { q.sessions.push(s); }
            self.chat.dirty = true; cx.notify();
            return Ok(sid)
        }
        let n = p.sessions.len();
        let mut s: Session = crate::ui::chat::logic::blank_session(self, if title.trim().is_empty() { format!("Worker {}", n + 1) } else { title.trim().chars().take(40).collect() });
        s.named = true;
        if let Some(m) = model.filter(|m| !m.is_empty()) { s.model_pref = Some(m); }
        if let Some(e) = effort.filter(|e| !e.is_empty()) { s.effort = Some(e); }
        if let Some(m) = mode.filter(|m| !m.is_empty()) { s.mode = m; }
        if worktree {
            let w = crate::core::remote::wt::create_for_in(&p.root, &s.title, &s.id, repo).map_err(|e| e.trim_start_matches("fatal: ").chars().take(200).collect::<String>())?;
            s.wt = Some(w);
        }
        let id = s.id.clone();
        if let Some(q) = self.project_by_id_mut(pid) { q.sessions.push(s); }
        self.chat.dirty = true; cx.notify();
        Ok(id)
    }

    /// Hand a session a task. It starts now when the session is free, else when it next finishes. `from`: the asking
    /// session (its report goes back there); `run`: an automation run waiting for the report.
    /// A project on a machine that runs its team itself (a Tern Server, 0.6.5): its root there.
    pub fn server_team(&self, pid: &str) -> Option<String> {
        let root = self.project_by_id(pid)?.root.clone();
        let (id, _) = crate::core::remote::split(&root)?;
        crate::core::remote::link(id).ok().filter(|l| l.has("server_team")).map(|_| root)
    }
    /// The team of this project may live on another machine (it does, or the connection has not said yet): this window
    /// never acts on its copy (it would send reports or fail tasks the machine handles).
    pub fn team_elsewhere(&self, pid: &str) -> bool {
        let Some(root) = self.project_by_id(pid).map(|p| p.root.clone()) else { return false };
        let Some((id, _)) = crate::core::remote::split(&root) else { return false };
        match crate::core::remote::link(id) { Ok(l) => !l.state().online() || l.has("server_team"), Err(_) => true }
    }
    pub fn team_send(&mut self, pid: &str, from: Option<&str>, to: &str, title: &str, brief: &str, run: Option<String>, cx: &mut Context<Self>) -> Result<TeamTask, String> {
        // not connected yet to the machine that may run this project's team: not sent here (it would be lost)
        if self.server_team(pid).is_none() && self.team_elsewhere(pid) { return Err("Not connected to the other machine yet: try again in a moment".into()) }
        // the machine runs this project's team: the task is handed there (the mirror shows it at once)
        if let Some(root) = self.server_team(pid) {
            let v = crate::core::remote::call(&root, "team_send", serde_json::json!({ "root": root, "from": from.unwrap_or(""), "to": to, "title": title, "brief": brief, "run": run }))?;
            let t: TeamTask = serde_json::from_value(v).map_err(|e| e.to_string())?;
            let mut t = t; t.run = run;
            if let Some(q) = self.project_by_id_mut(pid) { q.team.push(t.clone()); }
            cx.notify();
            return Ok(t)
        }
        if from == Some(to) { return Err("A session cannot hand a task to itself".into()) }
        if self.sess(to).is_none() || self.proj_of(to).map(|p| p.id.as_str()) != Some(pid) { return Err("No such session in this project".into()) }
        let task = TeamTask { files: vec![], waiter: false, fix_round: 0, parent: None, ci: None, id: format!("t{}", store::uid()), from: from.unwrap_or("").into(), to: to.into(), title: if title.trim().is_empty() { brief.lines().next().unwrap_or("Task").chars().take(60).collect() } else { title.trim().chars().take(80).collect() },
            brief: brief.to_string(), status: "sent".into(), created: team::now(), done_at: None, report: None, run };
        if let Some(q) = self.project_by_id_mut(pid) { q.team.push(task.clone()); let n = q.team.len(); if n > 300 { q.team.drain(..n - 300); } }
        self.team_deliver(to, cx);
        Ok(task)
    }
    /// Start the next waiting task of a session that is free.
    pub fn team_deliver(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(s) = self.sess(sid).cloned() else { return };
        // (the machine runs this project's team itself)
        if self.proj_of(sid).is_some_and(|p| self.team_elsewhere(&p.id.clone())) { return }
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
        self.chat.user_stopped.remove(sid); // a new task: the user's earlier Stop was about the one before
        self.send(team::task_message(&from_title, &t.id, &t.title, &t.brief), Some(sid.to_string()), vec![], cx);
    }

    /// A session's turn ended: its working task is done (its answer is the report, sent back and put in the Inbox),
    /// the next task waiting for it starts, and automations waiting for it go on.
    pub fn team_turn_end(&mut self, sid: &str, failed: bool, cx: &mut Context<Self>) { self.team_turn_end_ex(sid, failed, false, cx) }
    /// `stopped`: the user (or Claude for them) stopped the turn: its task ends as stopped — no checks, no fix round,
    /// and the next waiting task is not started (the user stopped this worker).
    pub fn team_turn_end_ex(&mut self, sid: &str, failed: bool, stopped: bool, cx: &mut Context<Self>) {
        let Some(p) = self.proj_of(sid).cloned() else { return };
        // the machine runs this project's team: its tasks, reports and checks happen there (the mirror shows them)
        // (0.13.0) "when a session finishes" counts a turn that finished, never a stopped or failed one (as on a machine)
        if self.team_elsewhere(&p.id) { if !failed && !stopped { self.auto_session_done(&p.id, sid, cx); } return }
        let Some(s) = self.sess(sid).cloned() else { return };
        if stopped {
            // a task stopped by the user stays its task for a moment: a correction sent now (Esc, then a new message) goes
            // on with it, as in the CLI; else the sweep ends it as stopped within a minute (its files kept)
            if let Some(t) = p.team.iter().find(|t| t.to == sid && t.status == "working") { self.claim_checkpoint(sid, &t.id.clone()); self.chat.user_stopped.insert(sid.to_string()); self.auto.suspect.remove(&t.id); }
            if self.chat.cancel_deliver.remove(sid) { self.team_deliver(sid, cx); }
            return
        }
        // a turn started by Tern's own message (a report) while the user's Stop stands: the stopped task stays stopped
        if self.chat.user_stopped.contains(sid) && p.team.iter().any(|t| t.to == sid && t.status == "working") { self.team_task_died(sid, "Stopped before it finished.", cx); return }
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
            let item = InboxItem { pr: first.as_ref().and_then(|f| f.pr.clone()), pr_ci: String::new(), pr_note: String::new(), id: format!("i{}", store::uid()), kind: "task".into(), title, summary: report.chars().take(4000).collect(), sid: Some(sid.to_string()), task: Some(t.id.clone()),
                automation: None, files, checks: vec![], state: "new".into(), created: team::now(), failed, needs: failed, wt: None, asked, hold: if t.run.is_none() && to_sender { Some((t.from.clone(), msg)) } else if t.run.is_none() && waited { Some((String::new(), msg)) } else { None } };
            let iid = item.id.clone();
            let pending = self.claim_checkpoint(sid, &t.id);
            if t.run.is_none() { self.inbox_add(&p.id, item, cx); if !pending { self.team_verify(&p.id, &iid, cx); } }
            if !self.window_active { crate::core::files::notify(&format!("{} finished", s.title), &t.title); }
        } else if s.role.as_deref() != Some("helper") {
            // (0.16.0) a chat's own turn: the session goes to its project's Completed (failed: Needs you, unless its chat
            // is in front of the person now)
            let shown = self.window_active && self.show_claude && self.project().is_some_and(|q| q.id == p.id && q.active_session.as_deref() == Some(sid));
            let (report, files) = (team::last_answer(&s.convo.msgs), self.chat.team_touched.get(sid).cloned().unwrap_or_default());
            if let Some(q) = self.project_by_id_mut(&p.id) { let iid = team::turn_item(&mut q.inbox, sid, &s.title, &report, &files, failed); if shown { if let Some(i) = q.inbox.iter_mut().find(|i| i.id == iid) { i.needs = false; } } team::trim_inbox(&mut q.inbox); }
            self.persist(); cx.notify();
        }
        // a session finishing can start automations (When … finishes)
        if !failed { self.auto_session_done(&p.id, sid, cx); }
        self.team_deliver(sid, cx);
    }

    /// A turn's checkpoint is in: the files it changed (also by shell commands) go on that session's newest Inbox item,
    /// except, in a folder shared with other sessions, files another session edited.
    pub fn team_checkpoint(&mut self, sid: &str, cwd: &str, files: &[String], cx: &mut Context<Self>) {
        let Some(p) = self.proj_of(sid).cloned() else { return };
        // a worktree that changed after its merge has work to merge again
        if !files.is_empty() { if let Some(w) = self.sess_mut(sid).and_then(|s| s.wt.as_mut()) { w.merged = false; } }
        let shared = self.sess(sid).is_some_and(|s| s.wt.is_none());
        let others: Vec<String> = if shared { p.sessions.iter().filter(|s| s.id != sid && s.wt.is_none()).flat_map(|s| self.chat.team_touched.get(&s.id).cloned().unwrap_or_default()).collect() } else { vec![] };
        let abs: Vec<String> = files.iter().map(|f| if f.starts_with('/') { f.clone() } else { format!("{}/{}", cwd.trim_end_matches('/'), f) }).filter(|f| !others.contains(f)).collect();
        // the task whose turn this was (remembered when the turn ended; a plain chat turn has none)
        let slot = self.chat.verify_task.get_mut(sid).and_then(|q| q.pop_front()).flatten();
        let Some(t) = slot.and_then(|tid| p.team.iter().find(|x| x.id == tid).cloned()) else {
            // (0.16.0) a chat's own turn: its row knows them too (a team elsewhere: the machine finds them itself)
            if !abs.is_empty() && !self.team_elsewhere(&p.id) {
                let me = self.sess(sid).map(|s| s.title.clone()).unwrap_or_default();
                if let Some(i) = self.project_by_id_mut(&p.id).and_then(|q| q.inbox.iter_mut().find(|i| i.kind == "turn" && i.sid.as_deref() == Some(sid) && matches!(i.state.as_str(), "new" | "seen"))) { i.add_files(&me, &abs); }
                cx.notify();
            }
            self.persist(); return
        };
        if let Some(x) = self.project_by_id_mut(&p.id).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { for f in &abs { if !x.files.contains(f) { x.files.push(f.clone()); } } }
        // its Inbox item (a task's, or its run's once that is filed)
        let mut found: Option<(String, String)> = None;
        if let Some(it) = self.project_by_id_mut(&p.id).and_then(|q| q.inbox.iter_mut().find(|i| i.task.as_deref() == Some(t.id.as_str()) || (i.kind == "run" && t.run.is_some() && i.sid.as_deref() == Some(sid) && i.created >= t.created))) {
            for f in abs { if !it.files.contains(&f) { it.files.push(f); } }
            found = Some((it.id.clone(), it.kind.clone()));
        }
        self.persist(); cx.notify();
        let more = self.chat.verify_task.get(sid).is_some_and(|q| q.iter().any(|x| x.as_deref() == Some(t.id.as_str())));
        match found {
            Some((iid, k)) if k == "task" => { if !more { self.team_verify(&p.id, &iid, cx) } }
            // a run's work changed files by shell commands only: checked now that they are known
            Some((iid, _)) => { let has = self.project_by_id(&p.id).and_then(|q| q.inbox.iter().find(|i| i.id == iid)).is_some_and(|i| !i.files.is_empty() && !i.failed && i.checks.is_empty()); if has && self.chat.verified.insert(iid.clone()) { self.inbox_run_checks(&p.id, &iid, cx); } }
            None => {}
        }
    }
    /// The work of an Inbox item is complete (its files known): Tern runs the project's checks on it when it changed
    /// files, then the report goes to whoever handed the task out with the checks' result (or the work goes back to be
    /// fixed). Work that changed nothing is not checked, and its report goes at once.
    pub fn team_verify(&mut self, pid: &str, iid: &str, cx: &mut Context<Self>) {
        if !self.chat.verified.insert(iid.to_string()) { return }
        let Some(p) = self.project_by_id(pid).cloned() else { return };
        let Some(item) = p.inbox.iter().find(|i| i.id == iid).cloned() else { return };
        let why = if item.files.is_empty() { Some("not run (no files changed)") } else if p.checks.is_empty() { Some("none set for this project") } else if crate::core::remote::is_remote(&p.root) { Some("not run (the project is on another machine)") } else { None };
        if let Some(w) = why { self.release_report_why(pid, iid, w, cx); return }
        self.inbox_run_checks(pid, iid, cx);
    }
    /// Send a held report to whoever handed the task out, with Tern's checks (None: none ran).
    pub fn release_report_why(&mut self, pid: &str, iid: &str, why: &str, cx: &mut Context<Self>) {
        let Some((to, msg)) = self.project_by_id_mut(pid).and_then(|q| q.inbox.iter_mut().find(|i| i.id == iid)).and_then(|i| i.hold.take()) else { return };
        self.chat.verified.remove(iid); self.persist();
        if !to.is_empty() && self.sess(&to).is_some() { self.send(format!("{msg}\n\nTern's checks: {why}."), Some(to), vec![], cx); }
    }
    pub fn release_report(&mut self, pid: &str, iid: &str, checks: Option<&[(String, bool, String)]>, cx: &mut Context<Self>) {
        let Some((to, msg)) = self.project_by_id_mut(pid).and_then(|q| q.inbox.iter_mut().find(|i| i.id == iid)).and_then(|i| i.hold.take()) else { return };
        self.chat.verified.remove(iid);
        let line = match checks { Some(c) if c.iter().all(|x| x.1) => format!("\n\nTern's checks: all pass ({}).", c.iter().map(|x| x.0.clone()).collect::<Vec<_>>().join(", ")), Some(c) => format!("\n\nTern's checks: {} of {} fail ({}). Look before approving.", c.iter().filter(|x| !x.1).count(), c.len(), c.iter().filter(|x| !x.1).map(|x| x.0.clone()).collect::<Vec<_>>().join(", ")), None => String::new() };
        self.persist();
        if !to.is_empty() && self.sess(&to).is_some() { self.send(format!("{msg}{line}"), Some(to), vec![], cx); }
    }
    /// Its tasks fail (or one of them): whoever handed them hears it, runs waiting on them end.
    /// Its working task ended without finishing (stopped, crashed, killed): it is "stopped" with what it said so far,
    /// whoever handed it out hears it, its run ends; nothing is checked or sent back.
    pub fn team_task_died(&mut self, sid: &str, why: &str, cx: &mut Context<Self>) {
        let Some(p) = self.proj_of(sid).cloned() else { return };
        if self.team_elsewhere(&p.id) { return }
        let Some(t) = p.team.iter().find(|t| t.to == sid && t.status == "working").cloned() else { return };
        let so_far = self.sess(sid).map(|s| team::last_answer(&s.convo.msgs)).unwrap_or_default();
        let report = if so_far.trim().is_empty() { why.to_string() } else { format!("{why}\n\nWhat it had said so far:\n{so_far}") };
        if let Some(x) = self.project_by_id_mut(&p.id).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.status = "stopped".into(); x.done_at = Some(team::now()); x.report = Some(report.clone()); x.waiter = false; }
        if let Some(q) = self.chat.verify_task.get_mut(sid) { for x in q.iter_mut() { if x.as_deref() == Some(t.id.as_str()) { *x = None; } } }
        let title = self.sess(sid).map(|s| s.title.clone()).unwrap_or("A session".into());
        if !t.from.is_empty() && t.from != sid && self.sess(&t.from).is_some() { self.send(format!("{}{title} · {} (task {}, stopped)\n\n{report}", team::REPORT_MARK, t.title, t.id), Some(t.from.clone()), vec![], cx); }
        // what it changed before it stopped (its checkpoints, its edits), to look at or commit
        let mut files = self.project_by_id(&p.id).and_then(|q| q.team.iter().find(|x| x.id == t.id)).map(|x| x.files.clone()).unwrap_or_default();
        for f in self.chat.team_touched.get(sid).cloned().unwrap_or_default() { if !files.contains(&f) { files.push(f); } }
        // (0.13.0) a task of an older automation of the window (run set) ends with nothing more to tell
        match t.run.clone() {
            Some(_) => {}
            None => { self.inbox_add(&p.id, InboxItem { id: format!("i{}", store::uid()), kind: "task".into(), title: format!("{title} · {}", t.title), summary: report, sid: Some(sid.to_string()), task: Some(t.id.clone()), files, state: "new".into(), created: team::now(), failed: true, needs: !self.chat.user_stopped.contains(sid), asked: t.brief.clone(), ..Default::default() }, cx); }
        }
        // the next waiting task: not when the user stopped this worker
        if !self.chat.user_stopped.remove(sid) && !self.sess(sid).is_some_and(|s| matches!(s.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting)) { self.team_deliver(sid, cx); }
        self.persist(); cx.notify();
    }
    pub fn team_cancel(&mut self, sid: &str, task: Option<&str>, why: &str, cx: &mut Context<Self>) { self.team_cancel_by(sid, task, why, None, cx) }
    pub fn team_cancel_by(&mut self, sid: &str, task: Option<&str>, why: &str, by: Option<&str>, cx: &mut Context<Self>) {
        // the machine runs this project's team: it cancels there (closing the session tells it)
        if self.proj_of(sid).is_some_and(|p| self.team_elsewhere(&p.id.clone())) { return }
        let mut ended: Vec<TeamTask> = vec![];
        for p in self.saved.projects.iter_mut() { for t in p.team.iter_mut().filter(|t| t.to == sid && (t.status == "sent" || t.status == "working") && task.is_none_or(|x| x == t.id)) { ended.push(t.clone()); t.status = "cancelled".into(); t.done_at = Some(team::now()); t.report = Some(why.to_string()); } }
        let title = self.sess(sid).map(|s| s.title.clone()).unwrap_or("a session".into());
        for t in ended {
            if t.status == "working" && task.is_some() {
                if self.sess(sid).is_some_and(|s| matches!(s.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting)) { self.chat.cancel_deliver.insert(sid.to_string()); self.stop(sid, cx); }
                else { self.chat.user_stopped.remove(sid); self.team_deliver(sid, cx); }
            }
            if !t.from.is_empty() && t.from != sid && by != Some(t.from.as_str()) && self.sess(&t.from).is_some() { self.send(format!("{}{title} · {} (task {}, cancelled)\n\n{why}", team::REPORT_MARK, t.title, t.id), Some(t.from.clone()), vec![], cx); }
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
            let waited = item.hold.as_ref().is_some_and(|h| h.0.is_empty());
            if let Some(x) = self.project_by_id_mut(pid).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.fix_round = round + 1; x.parent = item.task.clone(); if waited { x.waiter = true; } }
            self.inbox_state(iid, "sent back", cx);
            return true
        }
        false
    }

    pub fn inbox_add(&mut self, pid: &str, item: InboxItem, cx: &mut Context<Self>) {
        if let Some(q) = self.project_by_id_mut(pid) { q.inbox.insert(0, item); team::trim_inbox(&mut q.inbox); }
        self.persist(); self.redraw(VIEW, cx);
    }
    /// The project's checks (Agents → Inbox → Checks), run by Tern in the session's folder (its worktree when it has one).
    pub fn inbox_run_checks(&mut self, pid: &str, iid: &str, cx: &mut Context<Self>) {
        if let Some(root) = self.server_team(pid) { let (r, id) = (root.clone(), iid.to_string()); std::thread::spawn(move || { let _ = crate::core::remote::call(&r, "inbox_act", serde_json::json!({ "root": r, "id": id, "op": "checks" })); }); return }
        let Some(p) = self.project_by_id(pid).cloned() else { return };
        if p.checks.is_empty() || crate::core::remote::is_remote(&p.root) { return }
        let dir = p.inbox.iter().find(|i| i.id == iid).and_then(|i| i.sid.clone()).and_then(|sid| self.sess(&sid).and_then(|s| s.wt.as_ref().map(|w| w.path.clone()))).unwrap_or(p.root.clone());
        let (pid, iid, cmds) = (pid.to_string(), iid.to_string(), p.checks.clone());
        let limit = std::time::Duration::from_secs(if p.checks_limit == 0 { 600 } else { p.checks_limit as u64 * 60 });
        let iid_bg = iid.clone();
        self.agents.checks_running.insert(iid.clone()); self.redraw(VIEW, cx);
        cx.spawn(async move |w, cx| {
            let res = cx.background_executor().spawn(async move {
                // one folder runs its checks one set at a time (two `cargo test` in one folder collide)
                let lock = { static Q: std::sync::Mutex<Option<std::collections::HashMap<String, std::sync::Arc<std::sync::Mutex<()>>>>> = std::sync::Mutex::new(None);
                    let mut q = Q.lock().unwrap_or_else(|e| e.into_inner()); q.get_or_insert_with(Default::default).entry(dir.clone()).or_default().clone() };
                let _g = loop { match lock.try_lock() { Ok(g) => break Some(g), Err(std::sync::TryLockError::Poisoned(e)) => break Some(e.into_inner()), Err(_) => {} } if CHECK_STOPPED.lock().unwrap_or_else(|e| e.into_inner()).contains(&iid_bg) { break None } std::thread::sleep(std::time::Duration::from_millis(200)); };
                cmds.into_iter().map(|c| {
                    if CHECK_STOPPED.lock().unwrap_or_else(|e| e.into_inner()).contains(&iid_bg) { return (c, false, "Stopped".to_string()) }
                    let out = run_check(&c, &dir, limit, &iid_bg);
                    match out { Ok(o) => { let all = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)); let l: Vec<&str> = all.lines().collect(); (c, o.status.success(), l[l.len().saturating_sub(30)..].join("\n")) } Err(e) => (c, false, e.to_string()) }
                }).collect::<Vec<_>>()
            }).await;
            let _ = w.update(cx, |w, cx| {
                w.agents.checks_running.remove(&iid);
                let was_stopped = CHECK_STOPPED.lock().unwrap_or_else(|e| e.into_inner()).remove(&iid);
                let failed: Vec<(String, String)> = res.iter().filter(|c| !c.1).map(|c| (c.0.clone(), c.2.clone())).collect();
                if let Some(i) = w.project_by_id_mut(&pid).and_then(|p| p.inbox.iter_mut().find(|i| i.id == iid)) { i.checks = res; }
                w.persist(); w.redraw(VIEW, cx);
                let res = w.project_by_id(&pid).and_then(|p| p.inbox.iter().find(|i| i.id == iid)).map(|i| i.checks.clone()).unwrap_or_default();
                if was_stopped { w.release_report_why(&pid, &iid, "stopped by the user before they finished", cx); return }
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
            let checking = p.inbox.iter().any(|i| i.sid.as_deref() == Some(s.id.as_str()) && self.agents.checks_running.contains(&i.id));
            let state = match s.convo.status { Status::Working => format!("working{}", crate::ui::agents::activity_of(s).map(|a| format!(" ({a})")).unwrap_or_default()), Status::Waiting => "waiting for the user".into(), Status::Error => "stopped with an error".into(), _ if checking => "done; Tern is running the checks on its work (its report follows)".into(), _ => "free".into() };
            let task = p.team.iter().filter(|t| t.to == s.id && (t.status == "working" || t.status == "sent")).map(|t| format!("{} ({})", t.title, t.status)).collect::<Vec<_>>();
            out.push_str(&format!("- {}{} · id {} · {}{}{} · {} · cost ${:.2}{}{}\n", s.title, if me == Some(s.id.as_str()) { " (you)" } else { "" }, s.id, self.session_model(&s.id).unwrap_or("default model".into()),
                self.start_choice(&s.id).1.map(|e| format!(" · {e} effort")).unwrap_or_default(), s.role.as_ref().map(|r| format!(" · {r}")).unwrap_or_default(), state, s.convo.cost,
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
        self.send("Run this plan as the team's manager instead of doing all of it yourself: split it into independent tasks (each owning its own files), see the team with tern_sessions, add workers with tern_new_session where needed (a strong model for hard parts, a fast one for routine ones; a worktree of its own for a worker when several change the same repository), hand each a clear brief with tern_send, then wait for their reports, check them (the Inbox shows the checks Tern ran), and tell me when it is done.".into(), Some(sid.to_string()), vec![], cx);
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
