//! Runs (0.8.1, Agents v2 phase 2): work that goes through one fixed path on the machine that does it, with no device
//! needed. A run is a card (a task typed in New task, later one from a connector or a schedule) and one Claude session
//! in its own worktree:
//!   Take → Plan → Work → Check → Review → Result
//! Take: queued until the limits have room (3 at once on this machine, 2 per person, by default). Plan and Work: the
//! session writes a short plan first, then does it, on its own branch (the team's task: its report and the files it
//! changed become a To review item). Check: the project's own checks, with the team's fix rounds. Review: a second,
//! fresh Claude (read-only, another model) looks at the card, the report and the diff and answers READY or NEEDS
//! CHANGES; needing changes goes back to the worker once. Result: the reviewer's verdict joins the item's proof, and the
//! run is To review. A person decides at the end: nothing merges by itself.
//! Each run is one small file, `agents/runs/<YYYY-MM>/<id>.json`, under the server's folder; the limits are in
//! `agents/limits.json`. The engine moves runs on a 3-second beat (and when asked), so a restart just goes on.

use super::host::{self, Inner};
use super::serverteam as team;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const STAGES: [&str; 6] = ["take", "plan", "work", "check", "review", "result"];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RunRec {
    pub id: String,
    /// the project (its root on this machine)
    pub root: String,
    pub title: String,
    /// what to do (the person's words, or the card's own text: data, fenced when it is a card)
    pub text: String,
    /// the device that asked (its Claude account is used)
    #[serde(default)] pub by: String,
    /// one of STAGES; status: queued, working, needs (a person), review (To review), done, failed, stopped
    pub stage: String,
    pub status: String,
    #[serde(default)] pub created: u64,
    #[serde(default)] pub started: u64,
    #[serde(default)] pub ended: u64,
    /// the run's session, its reviewer, its team task and its To review item
    #[serde(default)] pub sid: String,
    #[serde(default)] pub reviewer: String,
    #[serde(default)] pub task: String,
    #[serde(default)] pub item: String,
    #[serde(default = "yes")] pub worktree: bool,
    #[serde(default)] pub model: String,
    /// the reviewer's verdict (READY / NEEDS CHANGES and what), and how many times the work went back
    #[serde(default)] pub verdict: String,
    #[serde(default)] pub sendbacks: u32,
    #[serde(default)] pub cost: f64,
    /// in words: what it is doing, why it stopped
    #[serde(default)] pub note: String,
    /// (0.8.2) the automation that started it, the card it works on, and whether its results went out
    #[serde(default, skip_serializing_if = "String::is_empty")] pub automation: String,
    #[serde(default, skip_serializing_if = "Value::is_null")] pub card: serde_json::Value,
    #[serde(default)] pub out_done: bool,
    /// (0.8.3) more arguments for its session's Claude (only its automation's MCP servers, the sandbox)
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub extra: Vec<String>,
    /// (0.8.4) "change" (the whole path) or "answer" (an answer to a message: read only, no worktree, no checks, no
    /// reviewer; the answer is its result); its budget (dollars; 0: the machine's)
    #[serde(default, skip_serializing_if = "String::is_empty")] pub template: String,
    #[serde(default)] pub budget: f64,
    /// what earlier Claude processes of it cost (a Go on, a restart): the run's cost is this plus the current one
    #[serde(default)] pub spent: f64,
    /// what the session's conversation showed when `spent` was noted (a new process may start again from 0, or not)
    #[serde(default)] pub spent_base: f64,
    /// when it entered its current stage (Check and Review have their own time limit)
    #[serde(default)] pub stage_at: u64,
    /// since when it waits for a person (0: it does not)
    #[serde(default)] pub needs_at: u64,
    /// people told about it already (once per state)
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub told: Vec<String>,
    /// (0.11.0) an automation made the 0.11.0 way: its Claude Code mode, a plan first, a reviewer, Tern's tools
    #[serde(default, skip_serializing_if = "String::is_empty")] pub mode: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub plan: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub review: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub tern_tools: bool,
    /// (0.11.0) its automation keeps a session ready: the run uses it, and it stays started afterwards
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub keep: bool,
    /// (0.16.0) cleared from its project's Completed; it failed and nobody looked yet (Needs you)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub cleared: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub alert: bool,
    /// said with the list, never kept: its worktree has work that is not merged
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub open_wt: bool,
}
/// (0.11.0) An automation's choices for its run.
#[derive(Clone, Debug, Default)]
pub struct Path { pub mode: String, pub plan: bool, pub review: bool, pub tern_tools: bool, pub keep: bool }
use serde_json::Value;
fn yes() -> bool { true }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Limits {
    /// runs working at once on this machine (a warning above 5; at most 8)
    #[serde(default = "three")] pub at_once: u32,
    /// runs working at once per person
    #[serde(default = "two")] pub per_person: u32,
    /// minutes a run may work before it is stopped
    #[serde(default = "sixty")] pub minutes: u32,
    /// the fresh reviewer on or off, and its model
    #[serde(default = "yes")] pub reviewer: bool,
    #[serde(default = "sonnet")] pub reviewer_model: String,
    /// (0.8.3) Claude Code's Bash sandbox for runs (where this machine supports it)
    #[serde(default)] pub sandbox: bool,
    /// (0.8.4) dollars a run may cost (Claude Code's own estimate; it stops there and asks), and per person per month
    /// (0: no limit; new runs of that person wait)
    #[serde(default = "five")] pub run_usd: f64,
    #[serde(default)] pub person_month_usd: f64,
}
fn five() -> f64 { 5.0 }
fn three() -> u32 { 3 } fn two() -> u32 { 2 } fn sixty() -> u32 { 60 } fn sonnet() -> String { "sonnet".into() }
impl Default for Limits { fn default() -> Self { Limits { at_once: 3, per_person: 2, minutes: 60, reviewer: true, reviewer_model: "sonnet".into(), sandbox: false, run_usd: 5.0, person_month_usd: 0.0 } } }

fn dir(inner: &Inner) -> std::path::PathBuf { host::dir_of(inner).join("agents") }
fn month(ms: u64) -> String { jiff::Timestamp::from_millisecond(ms as i64).map(|t| t.strftime("%Y-%m").to_string()).unwrap_or_else(|_| "0000-00".into()) }
fn path(inner: &Inner, r: &RunRec) -> std::path::PathBuf { dir(inner).join("runs").join(month(r.created)).join(format!("{}.json", r.id)) }
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub fn save(inner: &Inner, r: &RunRec) {
    let p = path(inner, r);
    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(r).unwrap_or_default()).is_ok() { let _ = std::fs::rename(tmp, p); }
}
/// A person was told about it (once per state).
pub fn told(inner: &Inner, id: &str, key: &str, ok: bool) { edit(inner, id, |x| x.told.push(key.into())); trail(inner, id, &format!("{} the person away ({key})", if ok { "Told" } else { "Could not tell" })); }
/// Every run kept here (newest first; this month and the one before).
pub fn all(inner: &Inner) -> Vec<RunRec> {
    let mut v: Vec<RunRec> = vec![];
    let Ok(months) = std::fs::read_dir(dir(inner).join("runs")) else { return v };
    let mut ms: Vec<std::path::PathBuf> = months.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    ms.sort(); ms.reverse();
    for m in ms.into_iter().take(2) { for f in std::fs::read_dir(m).into_iter().flatten().flatten() { if f.path().extension().is_some_and(|e| e == "json") { if let Some(r) = std::fs::read(f.path()).ok().and_then(|b| serde_json::from_slice::<RunRec>(&b).ok()) { v.push(r); } } } }
    v.sort_by(|a, b| b.created.cmp(&a.created));
    v
}
/// (0.16.0) The runs as a device lists them, each saying whether its worktree still has work that is not merged.
pub fn listed(inner: &Inner, mut runs: Vec<RunRec>) -> Vec<RunRec> {
    let open: std::collections::HashSet<String> = host::reg_load(host::dir_of(inner)).into_iter().filter(|e| e.wt.as_ref().is_some_and(|w| !w.merged)).map(|e| e.sid).collect();
    let mut teams: std::collections::HashMap<String, team::TeamState> = Default::default();
    for r in runs.iter_mut() {
        r.open_wt = open.contains(&r.sid) && !matches!(r.status.as_str(), "queued" | "working" | "needs") && {
            let st = teams.entry(r.root.clone()).or_insert_with(|| team::load(inner, &r.root));
            // a finished run that changed nothing has nothing to merge
            st.inbox.iter().find(|i| i.id == r.item).is_none_or(|i| i.failed || !i.files.is_empty())
        };
    }
    runs
}
/// A run that is not finished works in this session (its turns are the run's, not a chat's).
pub fn works_in(inner: &Inner, sid: &str) -> bool { all(inner).iter().any(|r| r.sid == sid && matches!(r.status.as_str(), "queued" | "working" | "needs")) }
pub fn get(inner: &Inner, id: &str) -> Option<RunRec> { all(inner).into_iter().find(|r| r.id == id) }
fn edit(inner: &Inner, id: &str, f: impl FnOnce(&mut RunRec)) -> Option<RunRec> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = get(inner, id)?; let (st, sg) = (r.status.clone(), r.stage.clone()); f(&mut r);
    // since when it waits for a person (a day without an answer stops it)
    if r.status == "needs" { if st != "needs" || r.needs_at == 0 { r.needs_at = team_now(); } } else { r.needs_at = 0; }
    if r.status == "failed" && st != "failed" { r.alert = true; }
    save(inner, &r);
    // the trail: every change of stage or state, with its note
    if r.status != st || r.stage != sg { drop(_g); trail(inner, id, &format!("{} · {}{}", r.stage, r.status, if r.note.is_empty() { String::new() } else { format!(": {}", r.note) })); }
    Some(r)
}
/// The run's trail (`agents/trail/<id>.jsonl`): what happened, when; never rewritten.
pub fn trail(inner: &Inner, id: &str, what: &str) {
    if !id.starts_with("r2-") || id.contains('/') { return }
    use std::io::Write;
    let p = dir(inner).join("trail").join(format!("{id}.jsonl")); if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    let what = super::serverauto2::mask(inner, what);
    if let Some(d) = p.parent() { super::serverauto2::private_dir(d); }
    if let Ok(mut f) = { use std::os::unix::fs::OpenOptionsExt; std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(p) } { let _ = writeln!(f, "{}", serde_json::json!({ "t": team_now(), "what": what })); }
}
pub fn trail_of(inner: &Inner, id: &str) -> Vec<serde_json::Value> {
    if !id.starts_with("r2-") || id.contains('/') { return vec![] }
    std::fs::read_to_string(dir(inner).join("trail").join(format!("{id}.jsonl"))).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}
pub fn limits(inner: &Inner) -> Limits { std::fs::read(dir(inner).join("limits.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
pub fn set_limits(inner: &Inner, mut l: Limits) -> Limits {
    l.at_once = l.at_once.clamp(1, 8); l.per_person = l.per_person.clamp(1, 8); l.minutes = l.minutes.clamp(5, 24 * 60);
    let _ = std::fs::create_dir_all(dir(inner));
    let _ = std::fs::write(dir(inner).join("limits.json"), serde_json::to_vec_pretty(&l).unwrap_or_default());
    l
}

/// A new run (Take): queued until there is room, then the engine starts it.
pub fn task(inner: &Arc<Inner>, root: &str, title: &str, text: &str, by: &str, worktree: bool, model: &str) -> Result<RunRec, String> { task_with(inner, root, title, text, by, worktree, model, "", Value::Null, vec![]) }
/// The same for an automation's card: which automation, the card, and its session's extra arguments.
#[allow(clippy::too_many_arguments)]
pub fn task_with(inner: &Arc<Inner>, root: &str, title: &str, text: &str, by: &str, worktree: bool, model: &str, automation: &str, card: Value, extra: Vec<String>) -> Result<RunRec, String> { task_with_path(inner, root, title, text, by, worktree, model, automation, card, extra, None) }
/// (0.11.0) The same, with an automation's choices for its run (mode, plan, review, Tern's tools), set before it is taken.
#[allow(clippy::too_many_arguments)]
pub fn task_with_path(inner: &Arc<Inner>, root: &str, title: &str, text: &str, by: &str, worktree: bool, model: &str, automation: &str, card: Value, extra: Vec<String>, path: Option<Path>) -> Result<RunRec, String> {
    if text.trim().is_empty() { return Err("Say what Claude should do".into()) }
    if !std::path::Path::new(root).is_dir() { return Err(format!("No project folder {root} on this machine")) }
    // its own worktree needs a git repository: a folder without one works in place
    // (0.12.0) also a project folder that holds its repository (the worktree is branched from it)
    let worktree = worktree && crate::core::files::agents::repo_top(root).is_ok();
    let title: String = if title.trim().is_empty() { text.split_whitespace().take(6).collect::<Vec<_>>().join(" ") } else { title.trim().to_string() }.chars().take(60).collect();
    let r = RunRec { id: format!("r2-{}", crate::core::store::uid()), root: root.into(), title, text: text.into(), by: by.into(), stage: "take".into(), status: "queued".into(), created: team_now(), worktree, model: model.into(), note: "Waiting its turn".into(), automation: automation.into(), card, extra, ..Default::default() };
    let mut r = r;
    if let Some(p) = path { r.mode = p.mode; r.plan = p.plan; r.review = Some(p.review); r.tern_tools = p.tern_tools; r.keep = p.keep; }
    { let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner()); save(inner, &r); }
    let i = inner.clone(); std::thread::spawn(move || step(&i));
    Ok(r)
}
fn team_now() -> u64 { crate::core::team::now() }
/// What a run's session is told: plan first, then the work, on its own branch; the checks and a reviewer follow.
pub fn brief(r: &RunRec) -> String {
    // (0.11.0) an automation made the 0.11.0 way: what it says, with a plan first only when chosen
    if !r.mode.is_empty() { return if r.plan { format!("{}\n\nFirst write a short plan (what you will change, how you will know it works), then do it. End with a short report.", r.text.trim()) } else { format!("{}\n\nEnd with a short report of what you did.", r.text.trim()) } }
    if r.template == "answer" { return format!("{}\n\nWrite only the answer to send, in the person's own language and tone, short. Change no files and run nothing that changes anything. If you cannot answer it, say so in one line.", r.text.trim()) }
    format!("{}\n\nWork in this order:\n1. Plan: read what is asked and the code it touches. Write a short plan first: what you will change, how you will know it works, what you will not touch.\n2. Work: do the plan. Keep to what is asked. Run the tests or a build that shows it works.\n3. End with a short report: what you changed and how you checked it.\nTern then runs the project's own checks and a second Claude reviews your changes; a person decides at the end (nothing is merged by itself).", r.text.trim())
}
/// The reviewer's brief: the request, the worker's report, the diff; a fixed answer.
pub fn review_brief(r: &RunRec, report: &str, diff: &str) -> String {
    format!("You review another Claude's finished work. Read only: change nothing.\n\nWhat was asked:\n{}\n\nIts report:\n{}\n\nThe changes (git diff):\n```diff\n{}\n```\n\nCheck that it does what was asked, that nothing is broken or left half done, and that tests were not weakened. Skip style. Answer on the first line with exactly READY or NEEDS CHANGES, then at most 8 short lines: each problem with its file and line.",
        r.text.trim().chars().take(4000).collect::<String>(), report.trim().chars().take(4000).collect::<String>(), diff.chars().take(40_000).collect::<String>())
}
/// READY or NEEDS CHANGES (with what) from the reviewer's answer; None when it said neither.
pub fn verdict(answer: &str) -> Option<(bool, String)> {
    let a = answer.trim();
    let first = a.lines().next().unwrap_or("").trim().trim_matches(['*', '#', ' ', '`']).to_uppercase();
    if first.starts_with("READY") { return Some((true, a.to_string())) }
    if first.starts_with("NEEDS CHANGES") || first.starts_with("NEEDS CHANGE") { return Some((false, a.to_string())) }
    None
}
fn sess_cost(inner: &Inner, sid: &str) -> f64 { host::sess_cost(inner, sid) }
impl RunRec {
    /// What it cost so far: earlier processes (`spent`) plus what the current one added since.
    fn cost_now(&self, inner: &Inner) -> f64 {
        let c = sess_cost(inner, &self.sid);
        let added = if c >= self.spent_base { c - self.spent_base } else { c };
        (self.spent + added).max(self.cost)
    }
}
fn cwd_of(inner: &Inner, sid: &str) -> Option<String> { host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.cwd) }
/// The run's changes in its folder: what its branch changed (and what is not committed yet).
fn diff_of(dir: &str, base: &str) -> String {
    let git = |a: &[&str]| std::process::Command::new("git").args(a).current_dir(dir).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    // since where its branch started (its worktree's base), else its last commit: committed work and edits
    let base = if base.is_empty() { "HEAD".to_string() } else { base.to_string() };
    let mut d = git(&["diff", &base]);
    // new files git does not know yet
    for f in git(&["-c", "core.quotepath=off", "ls-files", "-z", "--others", "--exclude-standard"]).split('\0').filter(|f| !f.is_empty()).take(50) { d.push_str(&git(&["diff", "--no-index", "--", "/dev/null", f])); }
    d
}

/// Tests: how long a step waits between reading what a session cost and what it does (a turn may end just then),
/// and twice that before an ended turn is recorded.
#[cfg(test)] pub static STEP_GAP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Tests: how long after a session was ended its task is written down as stopped (its next task may start before).
#[cfg(test)] pub static STOP_GAP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Move every run one step on (the 3-second beat; also right after a change).
pub fn step(inner: &Arc<Inner>) {
    // one step at a time (the beat and a turn's end both ask): two at once could start a run, or its reviewer, twice
    static STEP: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = STEP.lock().unwrap_or_else(|e| e.into_inner());
    let l = limits(inner);
    let runs = all(inner);
    let now = team_now();
    let busy = |r: &RunRec| r.status == "working" || r.status == "needs";
    let mut working = runs.iter().filter(|r| busy(r) && host::sess_state(inner, &r.sid).2 == false).count();
    for r in runs.iter().rev() {
        // (B20) waiting for a person a whole day: stopped (said in Needs you and the trail before)
        if r.status == "needs" && r.needs_at > 0 && now.saturating_sub(r.needs_at) > 24 * 3_600_000 { stop_run(inner, &r.id, "Nobody answered for 24 hours: stopped"); continue }
        match (r.status.as_str(), r.stage.as_str()) {
            // To review: approved or dismissed where its row was (a device with that project open): the run is Done
            ("review", _) => {
                if r.item.is_empty() { continue }
                let st = team::load(inner, &r.root);
                // (0.16.0) looked at where its row was: it no longer asks
                if r.alert && st.inbox.iter().any(|i| i.id == r.item && i.state != "new") { edit(inner, &r.id, |x| x.alert = false); }
                if st.inbox.iter().find(|i| i.id == r.item).is_some_and(|i| matches!(i.state.as_str(), "approved" | "committed" | "merged" | "dismissed")) { edit(inner, &r.id, |x| { x.status = "done".into(); if x.ended == 0 { x.ended = now; } x.note = "Done".into(); }); }
            }
            // Take: room on this machine and for this person (a run that waits for a person gives its place back)
            ("queued", _) => {
                // everything paused on this machine: queued runs wait (said once)
                if super::serverauto2::paused(inner) { if r.note != "Paused" { edit(inner, &r.id, |x| x.note = "Paused".into()); } continue }
                // a person's monthly budget reached: their runs wait (said once) and take no place
                if l.person_month_usd > 0.0 && month_cost(&runs, &r.by, now) >= l.person_month_usd { if r.note != "Waiting: this person's monthly budget is reached" { edit(inner, &r.id, |x| x.note = "Waiting: this person's monthly budget is reached".into()); } continue }
                let mine = runs.iter().filter(|x| busy(x) && x.by == r.by).count();
                if working >= l.at_once as usize || mine >= l.per_person as usize { continue }
                working += 1;
                let model = if r.model.is_empty() { String::new() } else { r.model.clone() };
                // (0.11.0) an automation's own mode (Claude Code's: Ask, Accept edits, Auto, Everything); its session is an
                // automation's (Tern's tools when chosen; skip permissions only when chosen and allowed)
                let mode = if !r.mode.is_empty() { r.mode.as_str() } else if r.template == "answer" { "plan" } else { "acceptEdits" };
                let role = if r.mode.is_empty() { "run" } else if r.tern_tools || r.mode == "bypassPermissions" { "automation" } else { "run" };
                // (0.11.0) Keep ready: its automation's ready session, when it is started and free
                let ready = if r.keep { super::serverauto2::get(inner, &r.automation).map(|a| a.ready_sid).filter(|s| !s.is_empty() && { let (on, busy, waiting) = host::sess_state(inner, s); on && !busy && !waiting }) } else { None };
                if let Some(sid) = ready {
                    match team::send_dev(inner, &r.root, "", &sid, &r.title, &brief(r), &r.by, Some(r.id.clone())) {
                        Ok(t) => { edit(inner, &r.id, |x| { x.sid = sid.clone(); x.task = t.id.clone(); x.status = "working".into(); x.stage = "work".into(); x.started = now; x.note = "Working (its ready session)".into(); }); }
                        Err(e) => { edit(inner, &r.id, |x| { x.status = "failed".into(); x.ended = now; x.note = e.clone(); }); }
                    }
                    continue
                }
                match team::new_session(inner, &r.root, &r.title, &model, "", mode, role, &r.by, None, r.worktree && r.template != "answer") {
                    Ok(sid) => { let mut extra = r.extra.clone();
                        let budget = if r.budget > 0.0 { r.budget } else { l.run_usd };
                        if budget > 0.0 { extra.extend(["--max-budget-usd".to_string(), format!("{budget:.2}")]); } if limits(inner).sandbox && !extra.iter().any(|x| x == "--settings") { extra.extend(["--settings".to_string(), serde_json::json!({ "sandbox": { "enabled": true } }).to_string()]); } host::reg_set_extra(inner, &sid, &extra); match team::send_dev(inner, &r.root, "", &sid, &r.title, &brief(r), &r.by, Some(r.id.clone())) {
                        Ok(t) => { edit(inner, &r.id, |x| { x.sid = sid.clone(); x.task = t.id.clone(); x.status = "working".into(); x.stage = "plan".into(); x.started = now; x.note = "Planning, then working".into(); }); }
                        Err(e) => { edit(inner, &r.id, |x| { x.status = "failed".into(); x.ended = now; x.note = e.clone(); }); }
                    } },
                    Err(e) => { edit(inner, &r.id, |x| { x.status = "failed".into(); x.ended = now; x.note = e.clone(); }); }
                }
            }
            // Plan and Work: the session's turn; waiting for a person shows as Needs you
            ("working" | "needs", "plan" | "work") => {
                // what it cost first, then what its session does: a turn that ends in between is then seen as ended (the
                // other way round it still looked busy, and its session was ended before its row was made)
                let spent = r.cost_now(inner);
                #[cfg(test)] std::thread::sleep(std::time::Duration::from_millis(STEP_GAP.load(std::sync::atomic::Ordering::Relaxed)));
                let (_, sbusy, waiting) = host::sess_state(inner, &r.sid);
                let st = team::load(inner, &r.root);
                let t = st.tasks.iter().find(|t| t.id == r.task);
                let status = if waiting { "needs" } else { "working" };
                // (0.8.3) an automation set to deny what it was not allowed: answered no, and said in its trail
                if waiting && !r.automation.is_empty() && super::serverauto2::get(inner, &r.automation).is_some_and(|a| a.on_ask == "deny") {
                    let _ = host::answer_waiting(inner, &r.sid, false, &Value::Null, Some("Not allowed for this automation (it never asks): do without it, or say in your report what you could not do."));
                    trail(inner, &r.id, "A permission was asked: denied (this automation never asks)");
                    continue
                }
                if r.minutes_over(&l, now) { stop_run(inner, &r.id, &format!("Stopped after {} minutes (the time limit)", l.minutes)); continue }
                // its budget: Claude stops there; Tern asks whether to go on (Needs you)
                let budget = if r.budget > 0.0 { r.budget } else { l.run_usd };
                // a turn that finished over the budget: its row (its files) is made first, then Tern asks (Go on carries it on)
                // (and a turn that just ended is closed by Tern first: its task done and its row made, else its files are lost)
                if budget > 0.0 && spent >= budget && r.status != "needs" && (!sbusy && t.is_some_and(|t| t.status == "working" || t.status == "sent") || t.is_some_and(|t| t.status == "done" || t.status == "failed") && !st.inbox.iter().any(|i| i.task.as_deref() == Some(r.task.as_str()))) { continue }
                if budget > 0.0 && spent >= budget && r.status != "needs" { host::end_session(inner, &r.sid, &r.sid, None); edit(inner, &r.id, |x| { x.status = "needs".into(); x.cost = spent; x.spent = spent; x.spent_base = sess_cost(inner, &x.sid); x.note = format!("Reached ${budget:.2} for this run: go on, or stop"); }); continue }
                if r.note.starts_with("Reached $") { continue }
                match t.map(|t| t.status.as_str()) {
                    Some("failed") if r.template == "answer" => { edit(inner, &r.id, |x| { x.status = "failed".into(); x.ended = now; x.cost = x.cost_now(inner); x.note = "It stopped with an error: no answer was sent".into(); }); end_processes(inner, r); }
                    Some("done") if r.template == "answer" => {
                        // an answer: its text is the result (no checks, no reviewer)
                        // its text is the item made a moment after the task ended: wait for it (an empty answer never goes out)
                        let Some(item) = st.inbox.iter().find(|i| i.task.as_deref() == Some(r.task.as_str())).map(|i| i.id.clone()) else { if t.and_then(|t| t.done_at).is_some_and(|d| now.saturating_sub(d) < 10_000) { continue } stop_run(inner, &r.id, "It ended without an answer"); continue };
                        edit(inner, &r.id, |x| { x.item = item; x.cost = x.cost_now(inner); });
                        finish(inner, &r.id, "The answer is ready");
                    }
                    Some("done") | Some("failed") => {
                        let item = st.inbox.iter().find(|i| i.task.as_deref() == Some(r.task.as_str())).map(|i| i.id.clone()).unwrap_or_default();
                        let failed = t.is_some_and(|t| t.status == "failed");
                        edit(inner, &r.id, |x| { x.status = "working".into(); x.stage = "check".into(); x.stage_at = now; x.item = item; x.cost = x.cost_now(inner); x.note = if failed { "It stopped with an error".into() } else { "Tern is checking its work".into() }; });
                    }
                    Some("stopped") => { edit(inner, &r.id, |x| { x.status = "stopped".into(); x.ended = now; x.note = "Stopped".into(); }); }
                    _ => { if r.status != status || (sbusy && r.stage == "plan") { edit(inner, &r.id, |x| { x.status = status.into(); if sbusy { x.stage = "work".into(); } x.note = if waiting { "Waiting for your answer".into() } else { "Working".into() }; x.cost = sess_cost(inner, &x.sid); }); } }
                }
            }
            // Check: Tern's checks (and their fix rounds) end when no task of this session works and the item has its result
            ("working", "check") => {
                let st = team::load(inner, &r.root);
                let open_task = st.tasks.iter().any(|t| t.to == r.sid && (t.status == "working" || t.status == "sent"));
                let (_, sbusy, _) = host::sess_state(inner, &r.sid);
                // its item (made a moment after its task ended)
                let item = st.inbox.iter().find(|i| (!r.item.is_empty() && i.id == r.item) || (r.item.is_empty() && i.task.as_deref() == Some(r.task.as_str())));
                // a fix round (Tern's checks failed) makes a newer item for the same work: the run follows it
                if let Some(cur) = item.filter(|i| i.state == "sent back") {
                    if let Some(n) = st.inbox.iter().filter(|i| i.sid.as_deref() == Some(r.sid.as_str()) && (i.state == "new" || i.state == "seen") && i.created >= cur.created && i.id != cur.id).max_by_key(|i| i.created) { let nid = n.id.clone(); edit(inner, &r.id, |x| x.item = nid); }
                    continue
                }
                if r.item.is_empty() { if let Some(i) = item { let iid = i.id.clone(); edit(inner, &r.id, |x| x.item = iid); } else if !open_task && !sbusy {
                    // its task ended and no work came of it (Claude stopped, the machine restarted, it could not start)
                    let why = st.tasks.iter().find(|t| t.id == r.task).and_then(|t| t.report.clone()).unwrap_or_default();
                    if now.saturating_sub(r.stage_at.max(r.started)) > 5_000 { edit(inner, &r.id, |x| { x.status = "failed".into(); x.ended = now; x.note = format!("It stopped before it finished{}", if why.is_empty() { String::new() } else { format!(": {}", why.chars().take(200).collect::<String>()) }); }); end_processes(inner, r); }
                    continue
                } }
                let checked = item.is_some_and(|i| !i.checks.is_empty() || i.files.is_empty() || i.failed || st.checks.is_empty());
                // (B20) Check has its own time limit
                let check_limit = (if st.checks_limit == 0 { 10 } else { st.checks_limit as u64 }) * 60_000 * (st.checks_fix as u64 + 1) + 10 * 60_000;
                if r.stage_at > 0 && now.saturating_sub(r.stage_at) > check_limit.max(30 * 60_000) && !checked { finish(inner, &r.id, "Tern's checks took longer than 30 minutes: not reviewed"); continue }
                if open_task || sbusy || !checked { continue }
                if r.review == Some(false) { finish(inner, &r.id, "Done (no review chosen)"); continue }
                if !l.reviewer || item.is_none_or(|i| i.files.is_empty() || i.failed) { finish(inner, &r.id, "Tern did not review it: nothing changed"); continue }
                // Review: a second, fresh Claude, read-only, another model
                let dir = cwd_of(inner, &r.sid).unwrap_or(r.root.clone());
                let report = item.map(|i| i.summary.clone()).unwrap_or_default();
                let base = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == r.sid).and_then(|e| e.wt).map(|w| if w.base_sha.is_empty() { w.base } else { w.base_sha }).unwrap_or_default();
                let rb = review_brief(r, &report, &diff_of(&dir, &base));
                match team::new_session(inner, &r.root, &format!("Review: {}", r.title.chars().take(40).collect::<String>()), &l.reviewer_model, "", "plan", "review", &r.by, None, false) {
                    Ok(rsid) => {
                        // the reviewer reads where the work is (its worktree), not the project's main folder
                        host::reg_set_cwd(inner, &rsid, &dir);
                        // read only, no MCP server of the machine, a small budget of its own
                        host::reg_set_extra(inner, &rsid, &["--strict-mcp-config".to_string(), "--max-budget-usd".into(), "1.00".into()]);
                        match host::start_session(inner, &rsid).and_then(|_| host::send_text(inner, &rsid, &rb)) {
                            Ok(()) => { edit(inner, &r.id, |x| { x.reviewer = rsid.clone(); x.stage = "review".into(); x.stage_at = now; x.note = "A second Claude reviews it".into(); }); }
                            Err(e) => finish(inner, &r.id, &format!("Not reviewed: {e}")),
                        }
                    }
                    Err(e) => finish(inner, &r.id, &format!("Not reviewed: {e}")),
                }
            }
            // Review: its answer READY / NEEDS CHANGES; needing changes goes back to the worker once
            ("working", "review") => {
                let (alive, rbusy, _) = host::sess_state(inner, &r.reviewer);
                if r.stage_at > 0 && now.saturating_sub(r.stage_at) > 20 * 60_000 { host::end_session(inner, &r.reviewer, &r.reviewer, None); finish(inner, &r.id, "The reviewer took longer than 20 minutes: not reviewed"); continue }
                if rbusy || (!alive && host::last_turn(inner, &r.reviewer).0.is_empty() && now.saturating_sub(r.started) < 5 * 60_000) { continue }
                let answer = host::last_turn(inner, &r.reviewer).0;
                let v = verdict(&answer);
                let cost = sess_cost(inner, &r.sid) + sess_cost(inner, &r.reviewer);
                match v {
                    Some((false, what)) if r.sendbacks == 0 => {
                        let item = r.item.clone();
                        match team::inbox_act_by(inner, &r.root, &item, "send_back", &format!("A reviewer (a second Claude) found problems. Fix them, then report again:\n{what}"), Some(&r.by)) {
                            Ok(_) => { let tid = team::load(inner, &r.root).tasks.iter().rev().find(|t| t.to == r.sid && (t.status == "sent" || t.status == "working")).map(|t| t.id.clone()).unwrap_or_default(); edit(inner, &r.id, |x| { x.sendbacks += 1; x.verdict = what.clone(); x.stage = "work".into(); x.task = tid; x.item.clear(); x.cost = cost; x.note = "Sent back by the reviewer: fixing".into(); }); host::end_session(inner, &r.reviewer, &r.reviewer, None); }
                            Err(e) => { edit(inner, &r.id, |x| x.verdict = what.clone()); finish(inner, &r.id, &format!("The reviewer asked for changes; they could not be sent back ({e})")); }
                        }
                    }
                    Some((ok, what)) => { edit(inner, &r.id, |x| { x.verdict = what.clone(); x.cost = cost; }); finish(inner, &r.id, if ok { "Ready (reviewed)" } else { "The reviewer still asks for changes" }); }
                    None => { edit(inner, &r.id, |x| { x.verdict = answer.chars().take(1500).collect(); x.cost = cost; }); finish(inner, &r.id, "The reviewer did not give a clear verdict"); }
                }
            }
            _ => {}
        }
    }
}
impl RunRec { fn minutes_over(&self, l: &Limits, now: u64) -> bool { self.started > 0 && self.status == "working" && now.saturating_sub(self.started) > l.minutes as u64 * 60_000 } }
/// Result: the verdict joins the item's proof; the run is To review (a person decides).
/// Its Claude processes end (the worker's conversation stays: a Send back resumes it).
fn end_processes(inner: &Arc<Inner>, r: &RunRec) {
    // (0.11.0) a ready session stays started for the next one
    for s in [&r.sid, &r.reviewer] { if !s.is_empty() && !(r.keep && *s == r.sid) && !host::sess_state(inner, s).1 { host::end_session(inner, s, s, None); } }
}
fn finish(inner: &Arc<Inner>, id: &str, note: &str) {
    let Some(r) = edit(inner, id, |x| { x.stage = "result".into(); x.status = "review".into(); x.ended = team_now(); x.note = note.into(); x.cost = x.cost_now(inner); }) else { return };
    end_processes(inner, &r);
    if !r.item.is_empty() {
        let v = r.verdict.trim().to_string();
        let failed = team::edit(inner, &r.root, |st| if let Some(i) = st.inbox.iter_mut().find(|i| i.id == r.item) {
            if !v.is_empty() && !i.summary.contains("Reviewer (a second Claude):") { i.summary = format!("{}\n\n**Reviewer (a second Claude):** {}", i.summary, v.chars().take(1500).collect::<String>()); }
            i.kind = "run".into();
            i.needs
        } else { false });
        if failed { edit(inner, id, |x| x.alert = true); }
    }
}
fn stop_run(inner: &Arc<Inner>, id: &str, why: &str) {
    let Some(r) = edit(inner, id, |x| { x.status = "stopped".into(); x.ended = team_now(); x.note = why.into(); x.alert = !matches!(why, "Stopped by you" | "Discarded"); }) else { return };
    if !r.sid.is_empty() { host::end_session(inner, &r.sid, &r.sid, None); }
    if !r.reviewer.is_empty() { host::end_session(inner, &r.reviewer, &r.reviewer, None); }
}
/// A person's word on a run: done (it leaves To review), stop (it ends now), discard (ends and its worktree goes).
pub fn act(inner: &Arc<Inner>, id: &str, op: &str, by: &str) -> Result<String, String> {
    let r = get(inner, id).ok_or("No such run")?;
    if r.by != by && !host::is_owner(inner, by) { return Err("Only who started it (or the machine's owner) can do that".into()) }
    match op {
        // its budget reached: twice as much, and it goes on where it stopped (Claude resumes its conversation)
        "go_on" if r.note.starts_with("Reached $") => {
            let l = limits(inner); let now_budget = if r.budget > 0.0 { r.budget } else { l.run_usd };
            // as much again as its budget, from what it has spent (a budget already passed is not "doubled" into nothing)
            let nb = (now_budget * 2.0).max(r.cost.max(r.spent) + now_budget);
            // its next process gets the new budget (the cost so far is kept in the run)
            let mut extra: Vec<String> = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == r.sid).map(|e| e.extra).unwrap_or_default();
            if let Some(i) = extra.iter().position(|x| x == "--max-budget-usd") { extra.drain(i..(i + 2).min(extra.len())); }
            extra.extend(["--max-budget-usd".to_string(), format!("{:.2}", (nb - r.spent).max(0.5))]);
            host::reg_set_extra(inner, &r.sid, &extra);
            let t = team::send_dev_after(inner, &r.root, "", &r.sid, &r.title, "Go on with the task where you stopped, then report as before.", by, Some(r.id.clone()), Some(r.task.clone()))?;
            // the first turn's row is carried on by this one (not a second row under To review)
            let first = r.task.clone();
            team::edit(inner, &r.root, |st| for i in st.inbox.iter_mut().filter(|i| i.task.as_deref() == Some(first.as_str()) && (i.state == "new" || i.state == "seen")) { i.state = "sent back".into(); });
            edit(inner, id, |x| { x.budget = nb; x.status = "working".into(); x.stage = "work".into(); x.task = t.id.clone(); x.item.clear(); x.note = format!("Going on (budget ${nb:.2})"); });
            Ok(format!("Going on, up to ${:.2}", now_budget * 2.0))
        }
        "done" => { edit(inner, id, |x| { x.status = "done".into(); if x.ended == 0 { x.ended = team_now(); } }); if !r.item.is_empty() { let _ = team::inbox_act_by(inner, &r.root, &r.item, "approve", "", Some(by)); } Ok("Done".into()) }
        "stop" => { stop_run(inner, id, "Stopped by you"); Ok("Stopped".into()) }
        "discard" => { stop_run(inner, id, "Discarded"); if r.worktree && !r.sid.is_empty() { let _ = host::wt_remove_of(inner, &r.sid); } edit(inner, id, |x| { x.status = "done".into(); x.cleared = true; }); if !r.item.is_empty() { let _ = team::inbox_act_by(inner, &r.root, &r.item, "dismiss", "", Some(by)); } Ok("Discarded: its session ended and its worktree was removed".into()) }
        // (0.16.0) opened, or put away: it no longer asks; Clear: its row goes (its files, worktree and chat stay)
        "seen" => { edit(inner, id, |x| x.alert = false); Ok("Seen".into()) }
        "clear" => {
            if matches!(r.status.as_str(), "queued" | "working" | "needs") { return Err("It is not finished".into()) }
            edit(inner, id, |x| { x.cleared = true; x.alert = false; if x.status == "review" { x.status = "done".into(); if x.ended == 0 { x.ended = team_now(); } } });
            if !r.item.is_empty() { let _ = team::inbox_act_by(inner, &r.root, &r.item, "dismiss", "", Some(by)); }
            Ok("Cleared".into())
        }
        _ => Err(format!("Unknown action {op}")),
    }
}
/// What a person's runs cost this month (Claude Code's estimate).
fn month_cost(runs: &[RunRec], by: &str, now: u64) -> f64 { let m = month(now); runs.iter().filter(|r| r.by == by && month(r.created) == m).map(|r| r.cost).sum() }
/// Usage: this month's runs and cost, per person and per automation (an estimate; the Anthropic Console has the real
/// figures for keys).
pub fn usage(inner: &Inner, only: Option<&str>) -> serde_json::Value {
    let (mut runs, m) = (all(inner), month(team_now()));
    if let Some(who) = only { runs.retain(|r| r.by == who); }
    let mut per: std::collections::BTreeMap<String, (u32, f64)> = Default::default();
    let mut auto: std::collections::BTreeMap<String, (u32, f64)> = Default::default();
    for r in runs.iter().filter(|r| month(r.created) == m) { let e = per.entry(r.by.chars().take(8).collect()).or_default(); e.0 += 1; e.1 += r.cost; if !r.automation.is_empty() { let a = auto.entry(r.automation.clone()).or_default(); a.0 += 1; a.1 += r.cost; } }
    serde_json::json!({ "month": m, "people": per.into_iter().map(|(k, v)| serde_json::json!({ "who": k, "runs": v.0, "usd": (v.1 * 100.0).round() / 100.0 })).collect::<Vec<_>>(), "automations": auto.into_iter().map(|(k, v)| serde_json::json!({ "id": k, "runs": v.0, "usd": (v.1 * 100.0).round() / 100.0 })).collect::<Vec<_>>() })
}
/// The beat: runs move on with no device connected.
pub fn start_beat(inner: Arc<Inner>) {
    static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ON.swap(true, std::sync::atomic::Ordering::SeqCst) { return }
    std::thread::spawn(move || loop { step(&inner); super::serverauto2::tell(&inner); std::thread::sleep(std::time::Duration::from_secs(3)); });
}
/// Runs going on (the server does not update itself meanwhile).
pub fn busy(inner: &Inner) -> bool { all(inner).iter().any(|r| matches!(r.status.as_str(), "working" | "needs" | "queued")) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_reviewers_verdict_is_read() {
        assert_eq!(verdict("READY\nAll good").map(|x| x.0), Some(true));
        assert_eq!(verdict("**NEEDS CHANGES**\n- a.rs:3 off by one").map(|x| x.0), Some(false));
        assert_eq!(verdict("Looks fine to me"), None);
        let r = RunRec { text: "Fix the login".into(), ..Default::default() };
        assert!(review_brief(&r, "done", "+x").contains("READY or NEEDS CHANGES") && brief(&r).starts_with("Fix the login"));
        let l = set_limits_for_test(Limits { at_once: 40, per_person: 0, minutes: 1, reviewer: true, reviewer_model: "opus".into(), sandbox: false, run_usd: 5.0, person_month_usd: 0.0 });
        assert_eq!((l.at_once, l.per_person, l.minutes), (8, 1, 5));
    }
    fn set_limits_for_test(mut l: Limits) -> Limits { l.at_once = l.at_once.clamp(1, 8); l.per_person = l.per_person.clamp(1, 8); l.minutes = l.minutes.clamp(5, 24 * 60); l }
}
