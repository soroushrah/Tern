//! The team of a project on this machine (0.6.5): tasks one session hands another, reports, the Inbox and the
//! project's checks run here, with or without a device connected. The same rules as the Mac window's team
//! (`ui/team.rs`): a task waits until its session is free; its last answer is the report; Tern runs the project's checks
//! on work that changed files, sends it back to be fixed when they fail (up to the project's number of tries), and then
//! hands the report to whoever asked. Devices read the state (call "team_state") and act through calls.
use super::host::{self, Inner};
use crate::core::team::{self, InboxItem, TeamTask};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// A project's team on this machine (kept in `team/<project>.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TeamState {
    #[serde(default)] pub root: String,
    #[serde(default)] pub tasks: Vec<TeamTask>,
    #[serde(default)] pub inbox: Vec<InboxItem>,
    /// commands Tern runs itself on finished work (in the worker's folder)
    #[serde(default)] pub checks: Vec<String>,
    /// fix rounds when they fail (0: none)
    #[serde(default)] pub checks_fix: u32,
    /// the most a check may run, in minutes (0: 10)
    #[serde(default)] pub checks_limit: u32,
    /// what happened that a person should hear (finished work, a question): shown by the devices, newest first
    #[serde(default)] pub notices: Vec<Notice>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Notice { pub id: String, pub title: String, pub text: String, pub at: u64, #[serde(default)] pub sid: String }

static LOCK: Mutex<()> = Mutex::new(());
fn file(inner: &Inner, root: &str) -> std::path::PathBuf {
    let key: String = root.trim_end_matches('/').chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    host::dir_of(inner).join("team").join(format!("{key}.json"))
}
pub fn load(inner: &Inner, root: &str) -> TeamState {
    let r = root.trim_end_matches('/');
    let mut st: TeamState = std::fs::read_to_string(file(inner, r)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    st.root = r.to_string();
    st
}
/// Change a project's team as one step (read, change, write).
pub fn edit<T>(inner: &Inner, root: &str, f: impl FnOnce(&mut TeamState) -> T) -> T {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut st = load(inner, root);
    let before = st.clone();
    let r = f(&mut st);
    if st != before {
        let n = st.tasks.len(); if n > 300 { st.tasks.drain(..n - 300); }
        st.inbox.truncate(200); st.notices.truncate(100);
        if let Ok(t) = serde_json::to_string_pretty(&st) { super::auth::write_private(&file(inner, root), &t); }
    }
    r
}
/// Every project with a team on this machine (to find the one a session works in).
fn roots(inner: &Inner) -> Vec<String> {
    let dir = host::dir_of(inner).join("team");
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).filter_map(|t| serde_json::from_str::<TeamState>(&t).ok()).map(|s| s.root).filter(|r| !r.is_empty()).collect()
}
/// The project a session belongs to: the longest project folder that holds its folder (a worktree is inside its
/// project's `.tern/worktrees` or next to it: its registry entry says the project).
pub fn root_of(inner: &Inner, sid: &str) -> Option<String> {
    let e = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid)?;
    if !e.project.is_empty() { return Some(e.project) }
    Some(e.cwd)
}
fn title_of(inner: &Inner, sid: &str) -> String {
    host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| if e.title.is_empty() { "a session".into() } else { e.title }).unwrap_or("a session".into())
}
fn notice(inner: &Inner, root: &str, title: &str, text: &str, sid: &str) {
    let n = Notice { id: format!("n{}", crate::core::store::uid()), title: title.into(), text: text.chars().take(300).collect(), at: team::now(), sid: sid.into() };
    edit(inner, root, |st| st.notices.insert(0, n));
    host::notify_ui(inner, title, text);
}

/// Hand a session a task (`from`: the asking session, "" for the user or an automation). It starts at once when the
/// session is free, else when it finishes.
pub fn send(inner: &Arc<Inner>, root: &str, from: &str, to: &str, title: &str, brief: &str) -> Result<TeamTask, String> {
    if from == to { return Err("A session cannot hand a task to itself".into()) }
    if !host::reg_load(host::dir_of(inner)).iter().any(|e| e.sid == to) { return Err("No such session in this project".into()) }
    let task = TeamTask { id: format!("t{}", crate::core::store::uid()), from: from.into(), to: to.into(),
        title: if title.trim().is_empty() { brief.lines().next().unwrap_or("Task").chars().take(60).collect() } else { title.trim().chars().take(80).collect() },
        brief: brief.into(), status: "sent".into(), created: team::now(), ..Default::default() };
    edit(inner, root, |st| st.tasks.push(task.clone()));
    deliver(inner, root, to);
    Ok(task)
}
/// Start the next waiting task of a session that is free.
pub fn deliver(inner: &Arc<Inner>, root: &str, sid: &str) {
    let (_, busy, waiting) = host::sess_state(inner, sid);
    if busy || waiting { return }
    let next = edit(inner, root, |st| {
        if st.tasks.iter().any(|t| t.to == sid && t.status == "working") { return None }
        let t = st.tasks.iter_mut().find(|t| t.to == sid && t.status == "sent")?;
        t.status = "working".into();
        Some(t.clone())
    });
    let Some(t) = next else { return };
    let from_title = if t.from.is_empty() { "you".to_string() } else { title_of(inner, &t.from) };
    if let Err(e) = host::send_text(inner, sid, &team::task_message(&from_title, &t.id, &t.title, &t.brief)) {
        edit(inner, root, |st| if let Some(x) = st.tasks.iter_mut().find(|x| x.id == t.id) { x.status = "failed".into(); x.report = Some(format!("Could not start it: {e}")); x.done_at = Some(team::now()); });
    }
}

/// A session's turn ended here: its working task is done (its answer is the report), its work is checked, the report
/// goes to whoever asked, and its next task starts.
pub fn turn_end(inner: &Arc<Inner>, sid: &str, failed: bool) {
    let Some(root) = root_of(inner, sid).or_else(|| roots(inner).into_iter().find(|r| load(inner, r).tasks.iter().any(|t| t.to == sid && t.status == "working"))) else { return };
    let st = load(inner, &root);
    let Some(t) = st.tasks.iter().find(|t| t.to == sid && t.status == "working").cloned() else {
        // not a task: a turn the user started; when it was a long one and nobody watches, they hear it ended
        deliver(inner, &root, sid); return
    };
    let (report, files) = host::last_turn(inner, sid);
    let me = title_of(inner, sid);
    edit(inner, &root, |st| if let Some(x) = st.tasks.iter_mut().find(|x| x.id == t.id) { x.status = if failed { "failed".into() } else { "done".into() }; x.done_at = Some(team::now()); x.report = Some(report.clone()); for f in &files { if !x.files.contains(f) { x.files.push(f.clone()); } } });
    let msg = team::report_message(&me, &t.id, &t.title, !failed, &report);
    // a follow-up (fix round, send back) carries on its first item
    let first = t.parent.as_ref().and_then(|pt| st.inbox.iter().find(|i| i.task.as_deref() == Some(pt.as_str())).cloned());
    let mut all_files = files.clone();
    let (title, asked) = match &first {
        Some(f) => { for x in &f.files { if !all_files.contains(x) { all_files.insert(0, x.clone()); } } (f.title.clone(), format!("{}\n\nThen: {} — {}", f.asked, t.title, t.brief.chars().take(600).collect::<String>())) }
        None => (format!("{me} · {}", t.title), t.brief.clone()),
    };
    let item = InboxItem { id: format!("i{}", crate::core::store::uid()), kind: "task".into(), title: title.clone(), summary: report.chars().take(4000).collect(), sid: Some(sid.into()), task: Some(t.id.clone()),
        // (a tern_send waiting for this report itself gets it as its answer: no report message too)
        files: all_files.clone(), state: "new".into(), created: team::now(), failed, asked, hold: (!t.from.is_empty() && !t.waiter).then(|| (t.from.clone(), msg.clone())), pr: first.and_then(|f| f.pr), ..Default::default() };
    let iid = item.id.clone();
    edit(inner, &root, |st| st.inbox.insert(0, item));
    notice(inner, &root, &format!("{me} finished"), &t.title, sid);
    // Tern's own checks, on work that changed files
    let cwd = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.cwd).unwrap_or(root.clone());
    if all_files.is_empty() || st.checks.is_empty() || failed {
        release(inner, &root, &iid, Some(if failed { "not run (it stopped with an error)" } else if all_files.is_empty() { "not run (no files changed)" } else { "none set for this project" }), None);
    } else {
        let (i2, r2, id2) = (inner.clone(), root.clone(), iid.clone());
        let (cmds, limit) = (st.checks.clone(), std::time::Duration::from_secs(if st.checks_limit == 0 { 600 } else { st.checks_limit as u64 * 60 }));
        std::thread::spawn(move || run_checks(&i2, &r2, &id2, &cwd, &cmds, limit));
    }
    deliver(inner, &root, sid);
}

/// Run the checks one after the other in the worker's folder (CI=1, a time limit each), then fix or report.
fn run_checks(inner: &Arc<Inner>, root: &str, iid: &str, dir: &str, cmds: &[String], limit: std::time::Duration) {
    // one folder runs one set of checks at a time (two `cargo test` in one folder collide)
    static DIRS: Mutex<Option<std::collections::HashMap<String, Arc<Mutex<()>>>>> = Mutex::new(None);
    let lock = { let mut d = DIRS.lock().unwrap_or_else(|e| e.into_inner()); d.get_or_insert_with(Default::default).entry(dir.to_string()).or_default().clone() };
    let _one = lock.lock().unwrap_or_else(|e| e.into_inner());
    let res: Vec<(String, bool, String)> = cmds.iter().map(|c| { let (ok, out) = run_check(c, dir, limit); (c.clone(), ok, out) }).collect();
    edit(inner, root, |st| if let Some(i) = st.inbox.iter_mut().find(|i| i.id == iid) { i.checks = res.clone(); });
    let failed: Vec<(String, String)> = res.iter().filter(|c| !c.1).map(|c| (c.0.clone(), c.2.clone())).collect();
    if !failed.is_empty() && fix_round(inner, root, iid, &failed) { return }
    release(inner, root, iid, None, Some(&res));
}
/// A check: the command in a login shell, its output's last lines, within the limit (then it is ended, group and all).
pub fn run_check(cmd: &str, dir: &str, limit: std::time::Duration) -> (bool, String) {
    use std::io::Read; use std::os::unix::process::CommandExt;
    let child = std::process::Command::new(crate::core::fsx::user_shell()).args(["-lc", cmd]).current_dir(dir).env("PATH", crate::backend::extras::full_path()).env("CI", "1")
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).process_group(0).spawn();
    let mut child = match child { Ok(c) => c, Err(e) => return (false, e.to_string()) };
    let pid = child.id() as i32;
    let (mut so, mut se) = (child.stdout.take(), child.stderr.take());
    let r1 = std::thread::spawn(move || { let mut v = vec![]; if let Some(o) = so.as_mut() { let _ = o.read_to_end(&mut v); } v });
    let r2 = std::thread::spawn(move || { let mut v = vec![]; if let Some(o) = se.as_mut() { let _ = o.read_to_end(&mut v); } v });
    let t0 = std::time::Instant::now(); let mut note = String::new();
    let status = loop {
        match child.try_wait() { Ok(Some(s)) => break Some(s), Ok(None) => {}, Err(_) => break None }
        if t0.elapsed() >= limit { unsafe { libc::kill(-pid, libc::SIGKILL); } note = format!("\n(stopped: it ran over {} min)", limit.as_secs() / 60); let _ = child.wait(); break None }
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    let all = format!("{}{}", String::from_utf8_lossy(&r1.join().unwrap_or_default()), String::from_utf8_lossy(&r2.join().unwrap_or_default()));
    let l: Vec<&str> = all.lines().collect();
    (status.is_some_and(|s| s.success()), format!("{}{note}", l[l.len().saturating_sub(30)..].join("\n")))
}
/// The checks failed: back to the session that did it with their output (a new task), up to the project's number.
fn fix_round(inner: &Arc<Inner>, root: &str, iid: &str, failed: &[(String, String)]) -> bool {
    let st = load(inner, root);
    if st.checks_fix == 0 { return false }
    let Some(item) = st.inbox.iter().find(|i| i.id == iid).cloned() else { return false };
    if item.state != "new" && item.state != "seen" { return false }
    let Some(sid) = item.sid.clone() else { return false };
    let task = item.task.as_ref().and_then(|t| st.tasks.iter().find(|x| &x.id == t)).cloned();
    let round = task.as_ref().map(|t| t.fix_round).unwrap_or(0);
    if round >= st.checks_fix { return false }
    if round > 0 && task.as_ref().is_some_and(|t| t.files.is_empty()) { return false }
    let out: String = failed.iter().map(|(c, o)| format!("$ {c}\n{}", o.lines().rev().take(25).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"))).collect::<Vec<_>>().join("\n\n");
    let brief = format!("Tern's checks fail on your last work. Fix it so they pass, then say what you changed.\n\n{out}");
    let title = format!("Fix the checks ({}/{})", round + 1, st.checks_fix);
    let from = task.as_ref().map(|t| t.from.clone()).unwrap_or_default();
    // the report goes out with the fix round's result
    edit(inner, root, |st| if let Some(i) = st.inbox.iter_mut().find(|i| i.id == iid) { i.state = "sent back".into(); i.hold = None; });
    let Ok(t) = send_ex(inner, root, &from, &sid, &title, &brief, |x| { x.fix_round = round + 1; x.parent = item.task.clone(); }) else { return false };
    let _ = t;
    true
}
fn send_ex(inner: &Arc<Inner>, root: &str, from: &str, to: &str, title: &str, brief: &str, f: impl FnOnce(&mut TeamTask)) -> Result<TeamTask, String> {
    let mut task = TeamTask { id: format!("t{}", crate::core::store::uid()), from: if from == to { String::new() } else { from.into() }, to: to.into(), title: title.into(), brief: brief.into(), status: "sent".into(), created: team::now(), ..Default::default() };
    f(&mut task);
    edit(inner, root, |st| st.tasks.push(task.clone()));
    deliver(inner, root, to);
    Ok(task)
}
/// Send a held report to whoever handed the task out, with the checks' result.
fn release(inner: &Arc<Inner>, root: &str, iid: &str, why: Option<&str>, checks: Option<&[(String, bool, String)]>) {
    let held = edit(inner, root, |st| st.inbox.iter_mut().find(|i| i.id == iid).and_then(|i| i.hold.take()));
    let Some((to, msg)) = held else { return };
    let line = match (why, checks) {
        (Some(w), _) => format!("\n\nTern's checks: {w}."),
        (None, Some(c)) if c.iter().all(|x| x.1) => format!("\n\nTern's checks: all pass ({}).", c.iter().map(|x| x.0.clone()).collect::<Vec<_>>().join(", ")),
        (None, Some(c)) => format!("\n\nTern's checks: {} of {} fail ({}). Look before approving.", c.iter().filter(|x| !x.1).count(), c.len(), c.iter().filter(|x| !x.1).map(|x| x.0.clone()).collect::<Vec<_>>().join(", ")),
        _ => String::new(),
    };
    if !to.is_empty() && host::reg_load(host::dir_of(inner)).iter().any(|e| e.sid == to) { let _ = host::send_text(inner, &to, &format!("{msg}{line}")); }
}

/// Cancel a session's task (or all it has waiting): whoever handed it out hears it.
pub fn cancel(inner: &Arc<Inner>, root: &str, sid: &str, task: Option<&str>, why: &str) -> usize {
    let ended = edit(inner, root, |st| { let mut v = vec![]; for t in st.tasks.iter_mut().filter(|t| t.to == sid && (t.status == "sent" || t.status == "working") && task.is_none_or(|x| x == t.id)) { v.push(t.clone()); t.status = "cancelled".into(); t.done_at = Some(team::now()); t.report = Some(why.into()); } v });
    let me = title_of(inner, sid);
    for t in &ended { if !t.from.is_empty() && t.from != sid { let _ = host::send_text(inner, &t.from, &format!("{}{me} · {} (task {}, cancelled)\n\n{why}", team::REPORT_MARK, t.title, t.id)); } }
    ended.len()
}

/// An Inbox action: approve, dismiss, seen, send_back (with a comment: a new task to the session that did it).
pub fn inbox_act(inner: &Arc<Inner>, root: &str, iid: &str, op: &str, comment: &str) -> Result<String, String> {
    let st = load(inner, root);
    let item = st.inbox.iter().find(|i| i.id == iid).cloned().ok_or(format!("No Inbox item {iid}"))?;
    let set = |s: &str| edit(inner, root, |st| if let Some(i) = st.inbox.iter_mut().find(|i| i.id == iid) { i.state = s.into(); });
    match op {
        "approve" => { set("approved"); Ok("Approved".into()) }
        "dismiss" => { set("dismissed"); Ok("Dismissed".into()) }
        "seen" => { if item.state == "new" { set("seen"); } Ok("Seen".into()) }
        "send_back" => {
            let sid = item.sid.clone().ok_or("No session did this")?;
            if comment.trim().is_empty() { return Err("Give the comment".into()) }
            let from = item.task.as_ref().and_then(|t| st.tasks.iter().find(|x| &x.id == t)).map(|t| t.from.clone()).unwrap_or_default();
            set("sent back");
            send_ex(inner, root, &from, &sid, &format!("Sent back: {}", item.title.chars().take(50).collect::<String>()), comment, |x| x.parent = item.task.clone())?;
            Ok("Sent back as a new task: the session's report comes back".into())
        }
        "checks" => {
            if st.checks.is_empty() { return Err("This project has no checks (tern_project_checks sets them)".into()) }
            let sid = item.sid.clone().unwrap_or_default();
            let cwd = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.cwd).unwrap_or(root.to_string());
            let (i2, r2, id2, cmds, limit) = (inner.clone(), root.to_string(), iid.to_string(), st.checks.clone(), std::time::Duration::from_secs(if st.checks_limit == 0 { 600 } else { st.checks_limit as u64 * 60 }));
            std::thread::spawn(move || run_checks(&i2, &r2, &id2, &cwd, &cmds, limit));
            Ok("Running the project's checks; op get shows the result when they finish".into())
        }
        // its files committed in the project (on this machine), the item's title as the message
        "commit" => {
            if item.files.is_empty() { return Err("No files recorded for this item".into()) }
            let files: Vec<String> = item.files.iter().map(|f| f.strip_prefix(&format!("{}/", root.trim_end_matches('/'))).unwrap_or(f).to_string()).collect();
            let msg = item.title.split_once(" · ").map(|x| x.1.to_string()).unwrap_or(item.title.clone());
            let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(root).env("PATH", crate::backend::extras::full_path()).output().map_err(|e| e.to_string());
            let mut add = vec!["add", "--"]; add.extend(files.iter().map(|f| f.as_str()));
            let a = git(&add)?; if !a.status.success() { return Err(String::from_utf8_lossy(&a.stderr).trim().chars().take(300).collect()) }
            let mut c = vec!["commit", "-m", msg.as_str(), "--"]; c.extend(files.iter().map(|f| f.as_str()));
            let o = git(&c)?;
            if !o.status.success() { let e = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)); return Err(if e.contains("nothing to commit") { "Nothing to commit: those files have no changes".into() } else { e.trim().chars().take(300).collect() }) }
            set("approved");
            Ok(format!("Committed {} file(s): {msg}", files.len()))
        }
        _ => Err("op: approve, dismiss, seen, send_back, checks, commit".into()),
    }
}

/// The team as Claude reads it (tern_sessions).
pub fn sessions_text(inner: &Inner, root: &str) -> String {
    let st = load(inner, root);
    let reg = host::reg_load(host::dir_of(inner));
    let mut v = vec![];
    for e in reg.iter().filter(|e| e.project == root || e.cwd == root || e.cwd.starts_with(&format!("{}/", root.trim_end_matches('/')))) {
        let (running, busy, waiting) = host::sess_state(inner, &e.sid);
        let checking = st.inbox.iter().any(|i| i.sid.as_deref() == Some(e.sid.as_str()) && i.hold.is_some() && i.checks.is_empty());
        let tasks: Vec<String> = st.tasks.iter().filter(|t| t.to == e.sid && (t.status == "sent" || t.status == "working")).map(|t| format!("{} ({}, {})", t.title, t.id, t.status)).collect();
        v.push(format!("- {} · id {} · {}{}{}{}{}", if e.title.is_empty() { "(no name yet)" } else { &e.title }, e.sid,
            if waiting { "waiting for the user" } else if busy { "working" } else if checking { "free · Tern is checking its work" } else if running { "free" } else { "free (starts at its next message)" },
            Some(e.model.clone()).filter(|m| !m.is_empty()).map(|m| format!(" · {m}")).unwrap_or_default(), Some(e.effort.clone()).filter(|m| !m.is_empty()).map(|m| format!(" · effort {m}")).unwrap_or_default(),
            Some(e.role.clone()).filter(|m| !m.is_empty()).map(|m| format!(" · {m}")).unwrap_or_default(),
            if tasks.is_empty() { String::new() } else { format!(" · tasks: {}", tasks.join("; ")) }));
    }
    if v.is_empty() { "No sessions of this project on this machine".into() } else { format!("The team (sessions of this project on this machine):\n{}", v.join("\n")) }
}
pub fn inbox_text(inner: &Inner, root: &str) -> String {
    let st = load(inner, root);
    let items: Vec<String> = st.inbox.iter().filter(|i| i.state != "dismissed").take(40).map(|i| format!("- {} · id {} · {}{}{}\n  {}", i.title, i.id, i.state, if i.failed { " · failed" } else { "" },
        if i.checks.is_empty() { String::new() } else { format!(" · checks: {}", i.checks.iter().map(|c| format!("{} {}", c.0, if c.1 { "passed" } else { "FAILED" })).collect::<Vec<_>>().join(", ")) }, i.summary.chars().take(400).collect::<String>().replace('\n', " "))).collect();
    if items.is_empty() { "The Inbox is empty.".into() } else { items.join("\n") }
}

/// Claude's team tools of a session on this machine, answered here (with or without a window): the team lives here.
pub async fn tool(inner: &Arc<Inner>, sid: &str, tool: &str, a: &serde_json::Value) -> Option<Result<String, String>> {
    let root = root_of(inner, sid)?;
    let find = |who: &str| -> Option<String> {
        let reg = host::reg_load(host::dir_of(inner));
        let w = who.trim();
        let mine: Vec<&host::RegEntry> = reg.iter().filter(|e| e.project == root || e.cwd == root || e.cwd.starts_with(&format!("{}/", root.trim_end_matches('/')))).collect();
        mine.iter().find(|e| e.sid == w).or_else(|| mine.iter().find(|e| e.title.eq_ignore_ascii_case(w))).or_else(|| mine.iter().find(|e| !w.is_empty() && e.title.to_lowercase().contains(&w.to_lowercase()))).map(|e| e.sid.clone())
    };
    let (i2, r2, s2) = (inner.clone(), root.clone(), sid.to_string());
    let blocking = move |f: Box<dyn FnOnce() -> Result<String, String> + Send>| async move { tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string()).and_then(|r| r) };
    Some(match tool {
        "tern_sessions" => Ok(sessions_text(inner, &root)),
        "tern_send" => {
            let to = a["to"].as_str().or(a["session"].as_str()).unwrap_or("");
            let Some(to) = find(to) else { return Some(Err(format!("No session \"{to}\" in this project (tern_sessions lists them)"))) };
            let (title, mut brief) = (a["title"].as_str().unwrap_or("").to_string(), a["task"].as_str().or(a["brief"].as_str()).unwrap_or("").to_string());
            if brief.trim().is_empty() { return Some(Err("Give the task (a brief)".into())) }
            if a["plan_first"] == true { brief.push_str("\n\nFirst reply with your plan only (no changes yet); wait for the go-ahead."); }
            let wait = a["wait_seconds"].as_u64().unwrap_or(0).min(1800);
            let sent = blocking(Box::new(move || { if s2 == to { return Err("A session cannot hand a task to itself".into()) } send_ex(&i2, &r2, &s2, &to, &title, &brief, |x| x.waiter = wait > 0).map(|t| t.id) })).await;
            let tid = match sent { Ok(t) => t, Err(e) => return Some(Err(e)) };
            if wait == 0 { return Some(Ok(format!("Sent as task {tid}: it starts now if that session is free, else when it finishes. Its report comes back to you as a message (\"📬 Report from …\") and lands in the Inbox."))) }
            // waiting for the report itself
            let t0 = std::time::Instant::now();
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                let t = load(inner, &root).tasks.into_iter().find(|t| t.id == tid);
                match t { Some(t) if ["done", "failed", "stopped", "cancelled"].contains(&t.status.as_str()) => return Some(Ok(format!("Task {tid} {}:\n{}", t.status, t.report.unwrap_or_default()))), None => return Some(Err("The task is gone".into())), _ => {} }
                if t0.elapsed().as_secs() >= wait {
                    edit(inner, &root, |st| if let Some(x) = st.tasks.iter_mut().find(|x| x.id == tid) { x.waiter = false; });
                    return Some(Ok(format!("Task {tid} is not finished after {wait} s: its report comes back to you as a message when it is.")))
                }
            }
        }
        "tern_inbox" => {
            let op = a["op"].as_str().unwrap_or("list"); let id = a["id"].as_str().unwrap_or("");
            if op == "list" || id.is_empty() { return Some(Ok(inbox_text(inner, &root))) }
            if op == "get" {
                let st = load(inner, &root);
                return Some(st.inbox.iter().find(|i| i.id == id).map(|i| format!("{}\nstate {}{}\nWhat was asked:\n{}\n\nReport:\n{}\n\nFiles: {}\nChecks Tern ran: {}", i.title, i.state, if i.failed { " · failed" } else { "" }, i.asked, i.summary,
                    if i.files.is_empty() { "none recorded".into() } else { i.files.join(", ") }, if i.checks.is_empty() { "none".into() } else { i.checks.iter().map(|c| format!("\n$ {} → {}\n{}", c.0, if c.1 { "passed" } else { "FAILED" }, c.2)).collect::<String>() })).ok_or(format!("No Inbox item {id}")))
            }
            let (op, id, comment) = (op.to_string(), id.to_string(), a["comment"].as_str().unwrap_or("").to_string());
            blocking(Box::new(move || inbox_act(&i2, &r2, &id, &op, &comment))).await
        }
        "tern_project_checks" => {
            let cmds: Option<Vec<String>> = a["commands"].as_array().or(a["checks"].as_array()).map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).filter(|x| !x.trim().is_empty()).collect());
            let r = edit(inner, &root, |st| {
                if let Some(c) = cmds { st.checks = c; }
                if let Some(n) = a["fix_tries"].as_u64() { st.checks_fix = n.min(10) as u32; }
                if let Some(n) = a["time_limit_min"].as_u64() { st.checks_limit = n.clamp(1, 120) as u32; }
                format!("Checks: {} · fix rounds {} · time limit {} min", if st.checks.is_empty() { "none".into() } else { st.checks.join(", ") }, st.checks_fix, if st.checks_limit == 0 { 10 } else { st.checks_limit })
            });
            Ok(r)
        }
        "tern_task_cancel" => {
            let who = a["session"].as_str().unwrap_or("");
            let task = a["task"].as_str().map(String::from);
            let target = if who.is_empty() { load(inner, &root).tasks.iter().find(|t| task.as_deref() == Some(t.id.as_str())).map(|t| t.to.clone()) } else { find(who) };
            let Some(target) = target else { return Some(Err("No such session or task".into())) };
            let why = a["why"].as_str().unwrap_or("Cancelled").to_string();
            blocking(Box::new(move || { let n = cancel(&i2, &r2, &target, task.as_deref(), &why); if n == 0 { Err("No task waiting or working there".into()) } else { Ok(format!("Cancelled {n} task(s)")) } })).await
        }
        "tern_session_peek" => {
            let who = a["session"].as_str().unwrap_or("");
            let Some(t) = find(who) else { return Some(Err(format!("No session \"{who}\" in this project"))) };
            let (running, busy, waiting) = host::sess_state(inner, &t);
            let (last, files) = host::last_turn(inner, &t);
            Ok(format!("{} · {}\nLast answer:\n{}\nFiles its turn changed: {}", title_of(inner, &t), if waiting { "waiting for the user" } else if busy { "working" } else if running { "free" } else { "not running" }, if last.is_empty() { "(none yet)".into() } else { last.chars().take(3000).collect::<String>() }, if files.is_empty() { "none".into() } else { files.join(", ") }))
        }
        _ => return None,
    })
}
