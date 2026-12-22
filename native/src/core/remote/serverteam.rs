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
    // a hash of the path (two paths that differ only in punctuation never share one)
    let h = super::proto::text_hash(root.trim_end_matches('/'));
    host::dir_of(inner).join("team").join(format!("{}.json", &h.trim_start_matches("s1:")[..32]))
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
        team::trim_inbox(&mut st.inbox); st.notices.truncate(100);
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

/// Something a person should hear about this project (an automation finished, needs them, paused).
pub fn notice_root(inner: &Inner, root: &str, title: &str, text: &str, sid: &str) { notice(inner, root, title, text, sid) }
/// The same in the project's notices only, with no notification (one notification for many projects is sent apart).
pub fn notice_quiet(inner: &Inner, root: &str, title: &str, text: &str) {
    let n = Notice { id: format!("n{}", crate::core::store::uid()), title: title.into(), text: text.chars().take(300).collect(), at: team::now(), sid: String::new() };
    edit(inner, root, |st| st.notices.insert(0, n));
}
/// A task an automation waits on ended: its run goes on (or fails).
fn tell_run(inner: &Arc<Inner>, root: &str, t: &TeamTask, report: &str, failed: bool) {
    // a run of Agents → Runs (0.8.1) moves on by itself (its beat looks at the task)
    let _ = (root, report, failed);
    if t.run.as_deref().is_some_and(|r| r.starts_with("r2-")) { let i = inner.clone(); std::thread::spawn(move || super::serverruns::step(&i)); }
}
/// A question waits in a session and no device shows it: whoever opens the project next hears it.
pub fn notice_waiting(inner: &Arc<Inner>, sid: &str, what: &str) {
    let Some(root) = root_of(inner, sid) else { return };
    notice(inner, &root, &format!("{} needs your answer", title_of(inner, sid)), what, sid);
}
static CHECKING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Work of a team goes on here (a task working, checks running): the server does not update meanwhile.
pub fn busy(inner: &Inner) -> bool {
    CHECKING.load(std::sync::atomic::Ordering::Relaxed) > 0 || roots(inner).iter().any(|r| load(inner, r).tasks.iter().any(|t| t.status == "working"))
}
/// Whether whoever hands this work out may use the account the target session runs on. A session on the machine's
/// own Claude login (its owner's subscription) takes work only from the owner: a member's message or task would be
/// that person using someone else's account (Anthropic's terms: an account is not shared).
pub fn may_drive(inner: &Inner, target: &str, from_sid: &str, device: Option<&str>) -> Result<(), String> {
    if !host::uses_owner_login(inner, target) { return Ok(()) }
    let ok = match device { Some(d) => host::is_owner(inner, d), None => from_sid.is_empty() || host::session_of_owner(inner, from_sid) };
    if ok { Ok(()) } else { Err(format!("{} runs on this server's own Claude login (its owner's account): only the owner's sessions may hand it work. Give it your own key (Tern → Settings → Remote) and start a session of your own, or ask the owner.", title_of(inner, target))) }
}

/// From a device (it is the device that decides, whichever session it names as the sender); `run`: an automation's
/// run waiting for the report.
pub fn send_dev(inner: &Arc<Inner>, root: &str, from: &str, to: &str, title: &str, brief: &str, device: &str, run: Option<String>) -> Result<TeamTask, String> { send_dev_after(inner, root, from, to, title, brief, device, run, None) }
/// As send_dev, going on with an earlier task's work (its item's files and title are carried on).
#[allow(clippy::too_many_arguments)]
pub fn send_dev_after(inner: &Arc<Inner>, root: &str, from: &str, to: &str, title: &str, brief: &str, device: &str, run: Option<String>, parent: Option<String>) -> Result<TeamTask, String> {
    if from == to { return Err("A session cannot hand a task to itself".into()) }
    if !host::reg_load(host::dir_of(inner)).iter().any(|e| e.sid == to) { return Err("No such session in this project".into()) }
    may_drive(inner, to, from, Some(device))?;
    // a member's device never names one of the owner's sessions as the sender (its report would land there)
    if !from.is_empty() && !host::is_owner(inner, device) && host::session_of_owner(inner, from) { return Err("Name one of your own sessions as the sender".into()) }
    send_ex_checked(inner, root, from, to, title, brief, |x| { x.run = run; x.parent = parent; })
}
/// Start the next waiting task of a session that is free.
pub fn deliver(inner: &Arc<Inner>, root: &str, sid: &str) {
    let (running, busy, waiting) = host::sess_state(inner, sid);
    if busy || waiting { return }
    // its Claude cannot start yet (it runs on a person's key, which comes when their device connects): it waits, and
    // whoever opens the project hears why (once per task)
    if !running && host::can_start(inner, sid).is_err() {
        let first = edit(inner, root, |st| st.tasks.iter_mut().find(|t| t.to == sid && t.status == "sent" && t.report.is_none()).map(|t| { t.report = Some("waiting for its owner's key".into()); t.title.clone() }));
        if let Some(title) = first { notice(inner, root, &format!("{} waits for its person's Claude key", title_of(inner, sid)), &format!("\"{title}\" starts when that person's Tern connects (their own API key)"), sid); }
        return
    }
    let next = edit(inner, root, |st| {
        if st.tasks.iter().any(|t| t.to == sid && t.status == "working") { return None }
        let t = st.tasks.iter_mut().find(|t| t.to == sid && t.status == "sent")?;
        t.status = "working".into();
        Some(t.clone())
    });
    let Some(t) = next else { return };
    let from_title = if t.from.is_empty() { "you".to_string() } else { title_of(inner, &t.from) };
    // what the folder looks like now (git): files the turn changes by any means (shell commands too) are found after
    let cwd = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.cwd).unwrap_or(root.to_string());
    // (0.9.10) per task, and kept until the task ends: "Go on" continues the same task, and its "before" must stay the one
    // of the task's start (keyed by session, a Go on that started before the last turn's end was looked at replaced it,
    // so that turn's work read as "nothing changed")
    // a task that goes on from another (Go on after a budget, a fix round) starts from that one's "before": the work done
    // before it is its work too (else a turn stopped by the budget was never looked at)
    { let mut g = SNAP.lock().unwrap_or_else(|e| e.into_inner()); let m = g.get_or_insert_with(Default::default);
      let base = t.parent.as_ref().and_then(|p| m.get(p).cloned());
      m.entry(t.id.clone()).or_insert_with(|| base.unwrap_or_else(|| git_state(&cwd)));
      // a few hundred at most (tasks stopped and never continued leave theirs)
      if m.len() > 300 { let k: Vec<String> = m.keys().take(m.len() - 300).cloned().collect(); for x in k { m.remove(&x); } } }
    // another session already working in this folder: this task's files come from its own edits only
    // (and they share it with this one from now on: both count only what their own edits and commands name)
    let others: Vec<String> = host::reg_load(host::dir_of(inner)).into_iter().filter(|e| e.sid != sid && e.cwd == cwd && host::sess_state(inner, &e.sid).1).map(|e| e.sid).collect();
    if !others.is_empty() { let mut g = SHARED.lock().unwrap_or_else(|e| e.into_inner()); let m = g.get_or_insert_with(Default::default); m.insert(sid.to_string()); for o in others { m.insert(o); } }
    if let Err(e) = host::send_text(inner, sid, &team::task_message(&from_title, &t.id, &t.title, &t.brief)) {
        end_task(inner, root, sid, &t, "failed", &format!("It could not start: {e}"), true);
    }
}
/// A task ends without a finished turn (it could not start, its Claude stopped, the user stopped it): whoever handed
/// it out hears it, the Inbox has it, and (unless the user stopped it) the next task goes on.
/// (0.9.10) A task ended: its starting snapshot goes (a Go on would have started it again first, so it is not needed).
fn forget_snapshot(task: &str) { if let Some(m) = SNAP.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { m.remove(task); } }
fn end_task(inner: &Arc<Inner>, root: &str, sid: &str, t: &TeamTask, status: &str, why: &str, next: bool) {
    let (so_far, _) = host::last_turn(inner, sid);
    let report = if so_far.trim().is_empty() { why.to_string() } else { format!("{why}\n\nWhat it had said so far:\n{so_far}") };
    // ended only if it is still waiting or working (a cancel, a stop and an exit can come together: one report)
    let mine = edit(inner, root, |st| match st.tasks.iter_mut().find(|x| x.id == t.id && (x.status == "working" || x.status == "sent")) { Some(x) => { x.status = status.into(); x.done_at = Some(team::now()); x.report = Some(report.clone()); true } None => false });
    if !mine { return }
    tell_run(inner, root, t, &report, true);
    // a run's task: the run says how it went (one Inbox item for one piece of work)
    if t.run.is_some() { if next { deliver_soon(inner, root, sid); } return }
    let me = title_of(inner, sid);
    if !t.from.is_empty() && t.from != sid { if let Err(e) = host::send_text(inner, &t.from, &format!("{}{me} · {} (task {}, {status})\n\n{report}", team::REPORT_MARK, t.title, t.id)) { notice(inner, root, "A report could not be delivered", &format!("{me} · {}: {e}", t.title), &t.from); } }
    edit(inner, root, |st| st.inbox.insert(0, InboxItem { id: format!("i{}", crate::core::store::uid()), kind: "task".into(), title: format!("{me} · {}", t.title), summary: report.chars().take(4000).collect(), sid: Some(sid.into()), task: Some(t.id.clone()), state: "new".into(), created: team::now(), failed: true, needs: status != "stopped" || next, asked: t.brief.clone(), ..Default::default() }));
    notice(inner, root, &format!("{me}: {status}"), &t.title, sid);
    if next { deliver_soon(inner, root, sid); }
}
fn deliver_soon(inner: &Arc<Inner>, root: &str, sid: &str) { let (i, r, s) = (inner.clone(), root.to_string(), sid.to_string()); std::thread::spawn(move || deliver(&i, &r, &s)); }
/// Its Claude ended with a task working (a crash, it was stopped, the server stopping): that task ends as failed.
pub fn claude_ended(inner: &Arc<Inner>, sid: &str) {
    // (a turn's end that came just before its exit is handled first)
    std::thread::sleep(std::time::Duration::from_millis(1500));
    wait_recorded(inner, sid);
    if host::sess_state(inner, sid).0 { return }
    let Some(root) = root_of(inner, sid) else { return };
    let Some(t) = load(inner, &root).tasks.into_iter().find(|t| t.to == sid && t.status == "working") else { return };
    end_task(inner, &root, sid, &t, "failed", "Its Claude stopped before it finished (it crashed, or it was ended). Send the task again to redo it.", true);
}
/// Tasks waiting to start, everywhere (after a person's key arrived).
pub fn reconcile_waiting(inner: &Arc<Inner>) {
    for root in roots(inner) { let mut sids: Vec<String> = load(inner, &root).tasks.iter().filter(|t| t.status == "sent").map(|t| t.to.clone()).collect(); sids.sort(); sids.dedup(); for s in sids { deliver(inner, &root, &s); } }
}
/// (0.16.1) Turns that ended and are not recorded yet (machine and session): whatever ends the session just then (Stop, a
/// restart, a limit, its exit) waits for them, so finished work is never written down as stopped.
static ENDING: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());
fn ending_key(inner: &Arc<Inner>, sid: &str) -> (usize, String) { (Arc::as_ptr(inner) as usize, sid.to_string()) }
pub fn turn_ending(inner: &Arc<Inner>, sid: &str) { ENDING.lock().unwrap_or_else(|e| e.into_inner()).push(ending_key(inner, sid)); }
/// Held while an ended turn is recorded.
pub struct TurnEnding(pub Arc<Inner>, pub String);
impl Drop for TurnEnding { fn drop(&mut self) { let k = ending_key(&self.0, &self.1); let mut v = ENDING.lock().unwrap_or_else(|e| e.into_inner()); if let Some(n) = v.iter().position(|x| *x == k) { v.remove(n); } } }
fn wait_recorded(inner: &Arc<Inner>, sid: &str) {
    let k = ending_key(inner, sid);
    for _ in 0..600 { if !ENDING.lock().unwrap_or_else(|e| e.into_inner()).contains(&k) { return } std::thread::sleep(std::time::Duration::from_millis(50)); }
}
/// The task a session works on now.
pub fn working_task(inner: &Inner, sid: &str) -> Option<String> { load(inner, &root_of(inner, sid)?).tasks.into_iter().find(|t| t.to == sid && t.status == "working").map(|t| t.id) }
/// A device ended a session's Claude (Stop, a restart, a rewind): the task it worked on then ends as stopped (never one
/// that started since: Go on right after its budget was recorded as stopped).
pub fn session_stopped(inner: &Arc<Inner>, sid: &str, task: &str) {
    wait_recorded(inner, sid);
    let Some(root) = root_of(inner, sid) else { return };
    let Some(t) = load(inner, &root).tasks.into_iter().find(|t| t.id == task && t.status == "working") else { return };
    end_task(inner, &root, sid, &t, "stopped", "Stopped from a device before it finished.", false);
}
/// When the server starts: tasks it was doing end as failed (the restart ended them), held reports go out, waiting
/// tasks start.
/// The tasks working when the server starts (read before anything is served): only these can have been cut off by
/// the restart. (0.9.4: the check ran later on its own thread and also ended a task started after the server came up
/// whose Claude was not running yet.)
pub fn working_at_start(inner: &Arc<Inner>) -> std::collections::HashSet<String> {
    roots(inner).into_iter().flat_map(|r| load(inner, &r).tasks.into_iter().filter(|t| t.status == "working").map(|t| t.id)).collect()
}
pub fn reconcile(inner: &Arc<Inner>, before: &std::collections::HashSet<String>) {
    for root in roots(inner) {
        let st = load(inner, &root);
        for t in st.tasks.iter().filter(|t| t.status == "working" && before.contains(&t.id)) { if !host::sess_state(inner, &t.to).0 { end_task(inner, &root, &t.to, t, "failed", "The server restarted while it worked on it. Send the task again to redo it.", false); } }
        for i in st.inbox.iter().filter(|i| i.hold.is_some()) { release(inner, &root, &i.id, Some("not run (the server restarted)"), None); }
        let mut sids: Vec<String> = load(inner, &root).tasks.iter().filter(|t| t.status == "sent").map(|t| t.to.clone()).collect(); sids.dedup();
        for s in sids { deliver(inner, &root, &s); }
    }
}
static SHARED: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);
static SNAP: Mutex<Option<std::collections::HashMap<String, std::collections::HashMap<String, (String, u64, u64)>>>> = Mutex::new(None);
/// The folder's changed files as git sees them, with their size and time (a file changed again shows too).
fn git_state(dir: &str) -> std::collections::HashMap<String, (String, u64, u64)> {
    // (only this folder's own files: "-- ." limits it to the project inside a bigger repository; -z keeps every name as it is)
    // (0.15.0) new files one by one, bounded: a dependency folder or a folder past the limit is one entry
    // (core/gitstat.rs; `-uall` listed a .venv's 25,000 files and looked at each)
    let lim = crate::core::gitstat::limit();
    let Ok((raws, _)) = crate::core::gitstat::porcelain(dir, true, lim) else { return Default::default() };
    let Some(top) = crate::core::gitstat::top(dir) else { return Default::default() };
    // paths as the project names them (git gives them from the repository's top, which may be the real path behind a
    // link, e.g. /private/var on a Mac): the project folder's own place in the repository is taken off
    let prefix = std::process::Command::new("git").args(["rev-parse", "--show-prefix"]).current_dir(dir).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let items: Vec<(String, String)> = crate::core::gitstat::expand(&top, raws, lim).into_iter().map(|r| (String::from_utf8_lossy(&r.xy).to_string(), r.path)).collect();
    items.into_iter().map(|(st, path)| {
        let full = format!("{}/{}", dir.trim_end_matches('/'), path.strip_prefix(&prefix).unwrap_or(&path));
        let l = format!("{st} ");
        let m = std::fs::metadata(&full).ok();
        (full, (l[..2].to_string(), m.as_ref().map(|m| m.len()).unwrap_or(0), m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)))
    }).collect()
}
/// What changed in the folder since the task started (all its turns, a Go on's too).
fn git_changed(task: &str, dir: &str) -> Vec<String> {
    let before = SNAP.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(task).cloned()).unwrap_or_default();
    let now = git_state(dir);
    let mut v: Vec<String> = now.iter().filter(|(f, s)| before.get(*f) != Some(*s)).map(|(f, _)| f.clone()).collect();
    v.extend(before.keys().filter(|f| !now.contains_key(*f)).cloned());
    v.sort(); v
}

/// What a worktree has that its base does not: files not committed, and those of its commits.
fn wt_changed(w: &crate::core::store::Worktree) -> Vec<String> {
    let mut v: Vec<String> = git_state(&w.path).into_keys().collect();
    if let Ok(o) = std::process::Command::new("git").args(["diff", "--name-only", "-z", &format!("{}...HEAD", w.base)]).current_dir(&w.path).stdin(std::process::Stdio::null()).output() {
        if o.status.success() { v.extend(String::from_utf8_lossy(&o.stdout).split('\0').filter(|x| !x.is_empty()).map(|x| format!("{}/{x}", w.path.trim_end_matches('/')))); }
    }
    v.sort(); v.dedup(); v
}

/// A session's turn ended here: its working task is done (its answer is the report), its work is checked, the report
/// goes to whoever asked, and its next task starts.
pub fn turn_end(inner: &Arc<Inner>, sid: &str, failed: bool, stopped: bool, turn: host::TurnDone) {
    // (0.13.0) automations started "when a session finishes" (never by a session of their own runs)
    if !failed && !stopped { let (i, s2, t) = (inner.clone(), sid.to_string(), turn.clone()); std::thread::spawn(move || super::serverauto2::session_done(&i, &s2, &t.report, &t.files)); }
    let Some(root) = root_of(inner, sid).or_else(|| roots(inner).into_iter().find(|r| load(inner, r).tasks.iter().any(|t| t.to == sid && t.status == "working"))) else { return };
    let st = load(inner, &root);
    let Some(t) = st.tasks.iter().find(|t| t.to == sid && t.status == "working").cloned() else {
        // not a task: a turn the user started
        // (0.16.0) it goes to the project's Completed (failed: Needs you), one row per session until cleared; when it
        // changed files in a project with checks, Tern runs them (0.8.1: proof for all work)
        let run_session = host::reg_load(host::dir_of(inner)).iter().any(|e| e.sid == sid && matches!(e.role.as_str(), "helper" | "review")) || super::serverruns::works_in(inner, sid);
        if !stopped && !run_session {
            let (report, mut files) = (turn.report, turn.files);
            let me = title_of(inner, sid);
            // in its own worktree: what shell commands changed too (not merged is said, and Clear warns, for that as well)
            let known: Vec<String> = st.inbox.iter().find(|i| i.kind == "turn" && i.sid.as_deref() == Some(sid) && matches!(i.state.as_str(), "new" | "seen")).map(|i| i.files.clone()).unwrap_or_default();
            if let Some(w) = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).and_then(|e| e.wt) { for f in wt_changed(&w) { if !files.contains(&f) && !known.contains(&f) { files.push(f); } } }
            let iid = edit(inner, &root, |st| team::turn_item(&mut st.inbox, sid, &me, &report, &files, failed));
            if !failed && !files.is_empty() && !st.checks.is_empty() {
                let cwd = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.cwd).unwrap_or(root.clone());
                let (i2, r2, id2) = (inner.clone(), root.clone(), iid);
                let (cmds, limit) = (st.checks.clone(), std::time::Duration::from_secs(if st.checks_limit == 0 { 600 } else { st.checks_limit as u64 * 60 }));
                std::thread::spawn(move || run_checks(&i2, &r2, &id2, &cwd, &cmds, limit));
            }
        }
        deliver(inner, &root, sid); return
    };
    // stopped by the user (or for them): no checks, no fix round, the next task waits for them
    if stopped { end_task(inner, &root, sid, &t, "stopped", "Stopped before it finished.", false); return }
    let (report, mut files) = (turn.report, turn.files);
    let cwd0 = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.cwd).unwrap_or(root.clone());
    // what git sees changed counts only when no other session worked in this folder meanwhile (else it could be theirs:
    // then only this turn's own edits count, as the window does in a shared folder)
    let alone = !SHARED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.contains(sid)) && !host::reg_load(host::dir_of(inner)).iter().any(|e| e.sid != sid && e.cwd == cwd0 && host::sess_state(inner, &e.sid).1);
    let from_git = git_changed(&t.id, &cwd0);
    // in a folder shared with other working sessions: a changed file counts when this turn's own shell commands
    // named it (it is most likely theirs otherwise)
    let cmds = if alone { vec![] } else { turn.cmds };
    let rel = |f: &str| f.strip_prefix(&format!("{}/", cwd0.trim_end_matches('/'))).unwrap_or(f).to_string();
    let writes = |c: &str| [">", "tee ", "sed -i", "mv ", "cp ", "touch ", "rm ", "mkdir ", "git checkout", "git apply", "patch "].iter().any(|w| c.contains(w));
    let names = |c: &str, f: &str| { let r = rel(f); c.contains(&format!(" {r}")) || c.contains(&format!(">{r}")) || c.contains(&format!("/{r}")) || c.contains(f) };
    // a build or a run may make files without naming them
    let may_change = |c: &str| writes(c) || ["npm ", "pnpm ", "yarn", "make", "cargo ", "go ", "gradle", "mvn ", "python", "node ", "./", "sh ", "bash "].iter().any(|w| c.contains(w));
    if !alone {
        // what the other sessions of this folder claim (their own edits, files their write commands name)
        let others: Vec<String> = host::reg_load(host::dir_of(inner)).into_iter().filter(|e| e.sid != sid && e.cwd == cwd0).map(|e| e.sid).collect();
        let claimed = |f: &str| others.iter().any(|o| { let (_, t) = host::last_turn(inner, o); t.iter().any(|x| x == f) || host::turn_commands(inner, o).iter().any(|c| writes(c) && names(c, f)) });
        let mine_named = |f: &str| cmds.iter().any(|c| writes(c) && names(c, f));
        let changed_any = cmds.iter().any(|c| may_change(c));
        for f in from_git { if !files.contains(&f) && (mine_named(&f) || (changed_any && !claimed(&f))) { files.push(f); } }
    } else { for f in from_git { if !files.contains(&f) { files.push(f); } } }
    if let Some(m) = SHARED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { m.remove(sid); }
    let me = title_of(inner, sid);
    forget_snapshot(&t.id);
    edit(inner, &root, |st| if let Some(x) = st.tasks.iter_mut().find(|x| x.id == t.id) { x.status = if failed { "failed".into() } else { "done".into() }; x.done_at = Some(team::now()); x.report = Some(report.clone()); for f in &files { if !x.files.contains(f) { x.files.push(f.clone()); } } });
    let msg = team::report_message(&me, &t.id, &t.title, !failed, &report);
    tell_run(inner, &root, &t, &report, failed);
    // a run's task: the run puts its work in the Inbox and runs the checks once, when it ends
    if t.run.as_deref().is_some_and(|r| !r.starts_with("r2-")) { deliver(inner, &root, sid); return }
    // a follow-up (fix round, send back) carries on its first item
    let first = t.parent.as_ref().and_then(|pt| st.inbox.iter().find(|i| i.task.as_deref() == Some(pt.as_str())).cloned());
    let mut all_files = files.clone();
    let (title, asked) = match &first {
        Some(f) => { for x in &f.files { if !all_files.contains(x) { all_files.insert(0, x.clone()); } } (f.title.clone(), format!("{}\n\nThen: {} — {}", f.asked, t.title, t.brief.chars().take(600).collect::<String>())) }
        None => (format!("{me} · {}", t.title), t.brief.clone()),
    };
    let item = InboxItem { id: format!("i{}", crate::core::store::uid()), kind: "task".into(), title: title.clone(), summary: report.chars().take(4000).collect(), sid: Some(sid.into()), task: Some(t.id.clone()),
        // (a tern_send waiting for this report itself gets it as its answer: no report message too)
        // (a tern_send waiting for this report gets it, with the checks' result, as its answer: held for "")
        files: all_files.clone(), state: "new".into(), created: team::now(), failed, needs: failed, asked, hold: if t.waiter { Some((String::new(), msg.clone())) } else { (!t.from.is_empty()).then(|| (t.from.clone(), msg.clone())) }, pr: first.and_then(|f| f.pr), ..Default::default() };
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
    CHECKING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let res: Vec<(String, bool, String)> = cmds.iter().map(|c| { let (ok, out) = run_check(c, dir, limit); (c.clone(), ok, out) }).collect();
    CHECKING.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    let failed: Vec<(String, String)> = res.iter().filter(|c| !c.1).map(|c| (c.0.clone(), c.2.clone())).collect();
    let put = || edit(inner, root, |st| if let Some(i) = st.inbox.iter_mut().find(|i| i.id == iid) { i.checks = res.clone(); });
    // a fix round first marks the item sent back, then its checks are written: a run never sees failed checks on an
    // item that is about to be sent back (it reviewed the old work while the fix round started, under load)
    if !failed.is_empty() && fix_round(inner, root, iid, &failed) { put(); return }
    put();
    release(inner, root, iid, None, Some(&res));
}
/// A check: the command in a login shell, its output's last lines, within the limit (then it is ended, group and all).
pub fn run_check(cmd: &str, dir: &str, limit: std::time::Duration) -> (bool, String) {
    use std::io::Read; use std::os::unix::process::CommandExt;
    let child = std::process::Command::new(crate::core::fsx::user_shell()).args(["-lc", cmd]).current_dir(dir).env("PATH", crate::backend::extras::full_path()).env("CI", "1")
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).process_group(0).spawn();
    let mut child = match child { Ok(c) => c, Err(e) => return (false, e.to_string()) };
    let pid = child.id() as i32;
    // read on the side, keeping the newest 256 KB of each: a program the check left running (a server, `&`) keeps the
    // pipes open, so its output is not waited for past 2 s after the check ended
    let (mut so, mut se) = (child.stdout.take(), child.stderr.take());
    let read = |r: Option<Box<dyn Read + Send>>| { let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>(); std::thread::spawn(move || { let mut v: Vec<u8> = vec![]; if let Some(mut o) = r { let mut b = [0u8; 8192]; while let Ok(n) = o.read(&mut b) { if n == 0 { break } v.extend_from_slice(&b[..n]); if v.len() > 512 * 1024 { v.drain(..v.len() - 256 * 1024); } } } let _ = tx.send(v); }); rx };
    let (r1, r2) = (read(so.take().map(|o| Box::new(o) as Box<dyn Read + Send>)), read(se.take().map(|o| Box::new(o) as Box<dyn Read + Send>)));
    let t0 = std::time::Instant::now(); let mut note = String::new();
    let status = loop {
        match child.try_wait() { Ok(Some(s)) => break Some(s), Ok(None) => {}, Err(_) => break None }
        if t0.elapsed() >= limit { unsafe { libc::kill(-pid, libc::SIGKILL); } note = if limit.as_secs() >= 60 { format!("\n(stopped: it ran over {} min)", limit.as_secs() / 60) } else { format!("\n(stopped: it ran over {} s)", limit.as_secs()) }; let _ = child.wait(); break None }
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    // one deadline for both (a child holding both pipes costs 2 s, not 4)
    let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let left = || end.saturating_duration_since(std::time::Instant::now());
    let (o1, o2) = (r1.recv_timeout(left()).unwrap_or_default(), r2.recv_timeout(left()).unwrap_or_default());
    let all = format!("{}{}", String::from_utf8_lossy(&o1), String::from_utf8_lossy(&o2));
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
    let waited = task.as_ref().is_some_and(|t| t.waiter);
    let Ok(t) = send_ex_checked(inner, root, &from, &sid, &title, &brief, |x| { x.fix_round = round + 1; x.parent = item.task.clone(); x.waiter = waited; }) else { return false };
    let _ = t;
    true
}
fn send_ex(inner: &Arc<Inner>, root: &str, from: &str, to: &str, title: &str, brief: &str, f: impl FnOnce(&mut TeamTask)) -> Result<TeamTask, String> {
    may_drive(inner, to, from, None)?;
    send_ex_checked(inner, root, from, to, title, brief, f)
}
fn send_ex_checked(inner: &Arc<Inner>, root: &str, from: &str, to: &str, title: &str, brief: &str, f: impl FnOnce(&mut TeamTask)) -> Result<TeamTask, String> {
    let title = if title.trim().is_empty() { brief.lines().next().unwrap_or("Task").chars().take(60).collect::<String>() } else { title.trim().chars().take(80).collect() };
    let mut task = TeamTask { id: format!("t{}", crate::core::store::uid()), from: if from == to { String::new() } else { from.into() }, to: to.into(), title, brief: brief.into(), status: "sent".into(), created: team::now(), ..Default::default() };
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
    let tid = load(inner, root).inbox.iter().find(|i| i.id == iid).and_then(|i| i.task.clone());
    if to.is_empty() { if let Some(tid) = tid { edit(inner, root, |st| if let Some(x) = st.tasks.iter_mut().find(|x| x.id == tid) { x.report = Some(format!("{msg}{line}")); }); } return }
    if host::reg_load(host::dir_of(inner)).iter().any(|e| e.sid == to) { if let Err(e) = host::send_text(inner, &to, &format!("{msg}{line}")) { notice(inner, root, "A report could not be delivered", &e, &to); } }
}

/// Cancel a session's task (or all it has waiting): whoever handed it out hears it.
pub fn cancel(inner: &Arc<Inner>, root: &str, sid: &str, task: Option<&str>, why: &str) -> usize {
    let ended = edit(inner, root, |st| { let mut v = vec![]; for t in st.tasks.iter_mut().filter(|t| t.to == sid && (t.status == "sent" || t.status == "working") && task.is_none_or(|x| x == t.id)) { v.push(t.clone()); t.status = "cancelled".into(); t.done_at = Some(team::now()); t.report = Some(why.into()); } v });
    let me = title_of(inner, sid);
    // a running one: its turn is interrupted (as Esc does)
    if ended.iter().any(|t| t.status == "working") { host::interrupt(inner, sid); }
    for t in &ended { if !t.from.is_empty() && t.from != sid { let _ = host::send_text(inner, &t.from, &format!("{}{me} · {} (task {}, cancelled)\n\n{why}", team::REPORT_MARK, t.title, t.id)); } }
    ended.len()
}

/// An Inbox action: approve, dismiss, seen, send_back (with a comment: a new task to the session that did it).
pub fn inbox_act(inner: &Arc<Inner>, root: &str, iid: &str, op: &str, comment: &str) -> Result<String, String> { inbox_act_by(inner, root, iid, op, comment, None) }
pub fn inbox_act_by(inner: &Arc<Inner>, root: &str, iid: &str, op: &str, comment: &str, device: Option<&str>) -> Result<String, String> { inbox_act_as(inner, root, iid, op, comment, device, None) }
/// `caller`: the session whose Claude asks (tern_inbox): send back is its work.
pub fn inbox_act_as(inner: &Arc<Inner>, root: &str, iid: &str, op: &str, comment: &str, device: Option<&str>, caller: Option<&str>) -> Result<String, String> {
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
            match (device, caller) { (Some(d), _) => may_drive(inner, &sid, "", Some(d))?, (None, Some(c)) => may_drive(inner, &sid, c, None)?, _ => may_drive(inner, &sid, &from, None)? }
            set("sent back");
            send_ex_checked(inner, root, &from, &sid, &format!("Sent back: {}", item.title.chars().take(50).collect::<String>()), comment, |x| x.parent = item.task.clone())?;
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
            let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(root).env("PATH", crate::backend::extras::full_path()).env("LC_ALL", "C").output().map_err(|e| e.to_string());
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

/// (0.16.0) Clear in a project's Completed: its rows go, for every device. Files, branches, worktrees and chats stay.
/// How many could not be cleared (another person's runs).
pub fn clear(inner: &Arc<Inner>, root: &str, items: &[String], runs: &[String], by: &str) -> usize {
    // (work that is still checked, or whose run goes on, is not finished: it stays)
    let mine: Vec<(String, String, bool)> = super::serverruns::all(inner).into_iter().filter(|r| items.contains(&r.item)).map(|r| (r.id, r.item, matches!(r.status.as_str(), "queued" | "working" | "needs"))).collect();
    if !items.is_empty() { edit(inner, root, |st| { let (n, limit) = (st.checks.len(), st.checks_limit as u32); for i in st.inbox.iter_mut().filter(|i| items.contains(&i.id) && !i.checking(n, limit) && !mine.iter().any(|m| m.2 && m.1 == i.id)) { i.state = "dismissed".into(); } }); }
    // the run an item speaks for goes with it (else its row comes back where that project is not open)
    for (id, _, _) in mine.iter().filter(|m| !m.2 && !runs.contains(&m.0)) { let _ = super::serverruns::act(inner, id, "clear", by); }
    runs.iter().filter(|r| super::serverruns::act(inner, r, "clear", by).is_err()).count()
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
    let items: Vec<String> = st.inbox.iter().filter(|i| i.state != "dismissed" && !(i.kind == "turn" && i.files.is_empty())).take(40).map(|i| format!("- {} · id {} · {}{}{}\n  {}", i.title, i.id, i.state, if i.failed { " · failed" } else { "" },
        if i.checks.is_empty() { String::new() } else { format!(" · checks: {}", i.checks.iter().map(|c| format!("{} {}", c.0, if c.1 { "passed" } else { "FAILED" })).collect::<Vec<_>>().join(", ")) }, i.summary.chars().take(400).collect::<String>().replace('\n', " "))).collect();
    if items.is_empty() { "The Inbox is empty.".into() } else { items.join("\n") }
}

/// A new session of the project in the machine's list (it starts with its first task or message), on the account of
/// the device (or the session) that adds it.
#[allow(clippy::too_many_arguments)]
pub fn new_session(inner: &Inner, root: &str, title: &str, model: &str, effort: &str, mode: &str, role: &str, by: &str, sid: Option<&str>, worktree: bool) -> Result<String, String> { new_session_in(inner, root, title, model, effort, mode, role, by, sid, worktree, "") }
/// (0.12.0) With its worktree branched from `repo` (a repository folder inside the project; empty: the project's own,
/// or the one it holds).
#[allow(clippy::too_many_arguments)]
pub fn new_session_in(inner: &Inner, root: &str, title: &str, model: &str, effort: &str, mode: &str, role: &str, by: &str, sid: Option<&str>, worktree: bool, repo: &str) -> Result<String, String> {
    let sid = sid.filter(|s| !s.is_empty() && !s.contains('/')).map(String::from).unwrap_or_else(crate::core::store::uid);
    if host::reg_load(host::dir_of(inner)).iter().any(|e| e.sid == sid) { return Ok(sid) }
    let n = host::reg_load(host::dir_of(inner)).iter().filter(|e| e.project == root).count();
    let title: String = if title.trim().is_empty() { format!("Worker {}", n + 1) } else { title.trim().chars().take(40).collect() };
    // its own worktree here: its own branch, so it never edits the files the others edit
    let wt = if worktree { Some(super::wt::local_create_in(root, &title, repo).map_err(|e| e.trim_start_matches("fatal: ").chars().take(200).collect::<String>())?) } else { None };
    host::reg_add(inner, host::RegEntry { sid: sid.clone(), cwd: wt.as_ref().map(|w| w.path.clone()).unwrap_or(root.into()), project: root.into(), title,
        model: model.into(), effort: effort.into(), mode: mode.into(), role: role.into(), by_id: by.into(), last: team::now(), wt, ..Default::default() });
    Ok(sid)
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
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let st = load(inner, &root);
                // the task and its fix rounds: all finished, their checks done; the answer is the last one's report
                let mut chain = vec![tid.clone()];
                loop { let more: Vec<String> = st.tasks.iter().filter(|x| x.parent.as_ref().is_some_and(|p| chain.contains(p)) && !chain.contains(&x.id)).map(|x| x.id.clone()).collect(); if more.is_empty() { break } chain.extend(more); }
                let checking = st.inbox.iter().any(|i| i.task.as_ref().is_some_and(|x| chain.contains(x)) && i.hold.is_some()) || st.tasks.iter().any(|x| chain.contains(&x.id) && (x.status == "sent" || x.status == "working"));
                let t = st.tasks.iter().filter(|x| chain.contains(&x.id)).max_by_key(|x| x.created).cloned();
                match t { Some(t) if !checking && ["done", "failed", "stopped", "cancelled"].contains(&t.status.as_str()) => return Some(Ok(format!("Task {tid} {}:\n{}", t.status, t.report.unwrap_or_default()))), None => return Some(Err("The task is gone".into())), _ => {} }
                if t0.elapsed().as_secs() >= wait {
                    // no longer waited for: its report goes to the asking session as a message, when it comes
                    // the task and its fix rounds: no longer waited for; their reports go to the asking session as messages
                    edit(inner, &root, |st| {
                        let mut chain = vec![tid.clone()];
                        loop { let more: Vec<String> = st.tasks.iter().filter(|x| x.parent.as_ref().is_some_and(|p| chain.contains(p)) && !chain.contains(&x.id)).map(|x| x.id.clone()).collect(); if more.is_empty() { break } chain.extend(more); }
                        let from = st.tasks.iter().find(|x| x.id == tid).map(|x| x.from.clone()).unwrap_or_default();
                        for x in st.tasks.iter_mut().filter(|x| chain.contains(&x.id)) { x.waiter = false; }
                        for i in st.inbox.iter_mut().filter(|i| i.task.as_ref().is_some_and(|t| chain.contains(t))) { if let Some(h) = i.hold.as_mut() { if h.0.is_empty() { h.0 = from.clone(); } } } });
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
            blocking(Box::new(move || inbox_act_as(&i2, &r2, &id, &op, &comment, None, Some(&s2)))).await
        }
        "tern_project_checks" => {
            let cmds: Option<Vec<String>> = a["commands"].as_array().or(a["checks"].as_array()).map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).filter(|x| !x.trim().is_empty()).collect());
            let hooks = a["as_hooks"].as_bool();
            let r = edit(inner, &root, |st| {
                if let Some(c) = cmds { st.checks = c; }
                if let Some(n) = a["fix_tries"].as_u64() { st.checks_fix = n.min(10) as u32; }
                if let Some(n) = a["time_limit_min"].as_u64() { st.checks_limit = n.clamp(1, 120) as u32; }
                format!("Checks: {} · fix rounds {} · time limit {} min", if st.checks.is_empty() { "none".into() } else { st.checks.join(", ") }, st.checks_fix, if st.checks_limit == 0 { 10 } else { st.checks_limit })
            });
            // (0.11.0) as a Claude Code hook too, when asked (or taken out)
            let r = match hooks { Some(on) => { let list = if on { load(inner, &root).checks } else { vec![] }; match crate::core::team::write_check_hooks(&root, &list) { Ok(w) => format!("{r}\n{w}"), Err(e) => return Some(Err(e)) } } None => r };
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
        "tern_new_session" => {
            let by = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.by_id).unwrap_or_default();
            let g = |k: &str| a[k].as_str().unwrap_or("").to_string();
            // a worker gets the permission mode of the session that adds it (its manager), unless asked for another
            let mine = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.mode).filter(|m| !m.is_empty());
            let mode = crate::core::team::worker_mode(Some(g("mode")).as_deref(), mine.as_deref()).unwrap_or_default();
            let new = match new_session_in(inner, &root, &g("title"), &g("model"), &g("effort"), &mode, &g("role"), &by, None, a["worktree"] == true, &g("repo")) { Ok(x) => x, Err(e) => return Some(Err(e)) };
            let note = match host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == new).and_then(|e| e.wt) { Some(w) => format!(" in its own worktree (branch {})", w.branch), None => String::new() };
            let task = g("task");
            if task.trim().is_empty() { return Some(Ok(format!("Added {} (id {new}){note}. It starts with its first task (tern_send).", title_of(inner, &new)))) }
            let title = a["task_title"].as_str().unwrap_or("").to_string();
            blocking(Box::new(move || send_ex(&i2, &r2, &s2, &new, &title, &task, |_| {}).map(|t| format!("Added {} (id {}){note} and handed it task {}: its report comes back to you.", title_of(&i2, &new), new, t.id)))).await
        }
        "tern_answer" => {
            let who = a["session"].as_str().unwrap_or("");
            let Some(t) = find(who) else { return Some(Err(format!("No session \"{who}\" in this project"))) };
            if t == sid { return Some(Err("Not your own cards".into())) }
            if let Err(e) = may_drive(inner, &t, sid, None) { return Some(Err(e)) }
            host::answer_waiting(inner, &t, a["allow"].as_bool().unwrap_or(true), &a["answers"], a["feedback"].as_str())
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
