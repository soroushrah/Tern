//! Automations of a project on this machine (0.6.6): schedules, watchers, webhooks, file changes and "when a session
//! finishes" run here, with or without a device connected, by the same steps as in the Mac window
//! (`ui/automations.rs`): decide, start or use a session, hand it the item, wait for its report, ask the user, act
//! with Claude, notify, run a task. Standard practice (plans/research-0.6.6-automations.md): a schedule is in the
//! user's own time zone (IANA name kept with it), a time skipped by daylight saving runs at the next valid time and a
//! repeated one runs once, a run missed while the server was off is caught up once; webhooks have an unguessable URL,
//! GitHub's HMAC signature checked when a secret is set, an answer at once, and a delivery handled once; a day's cost
//! cap pauses an automation and says so.
use super::host::{self, Inner};
use super::serverteam;
use crate::core::automation::{self as au, Automation, Item, Run, Step, Trigger};
use crate::core::team::InboxItem;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct AutoState { #[serde(default)] pub root: String, #[serde(default)] pub automations: Vec<Automation>, #[serde(default)] pub paused: bool }

static LOCK: Mutex<()> = Mutex::new(());
fn file(inner: &Inner, root: &str) -> std::path::PathBuf {
    let h = super::proto::text_hash(root.trim_end_matches('/'));
    host::dir_of(inner).join("auto").join(format!("{}.json", &h.trim_start_matches("s1:")[..32]))
}
pub fn load(inner: &Inner, root: &str) -> AutoState {
    let r = root.trim_end_matches('/');
    let mut st: AutoState = std::fs::read_to_string(file(inner, r)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    st.root = r.to_string(); st
}
pub fn edit<T>(inner: &Inner, root: &str, f: impl FnOnce(&mut AutoState) -> T) -> T {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut st = load(inner, root);
    let before = st.clone();
    let r = f(&mut st);
    if st != before { for a in st.automations.iter_mut() { a.runs.truncate(30); let n = a.seen.len(); if n > 500 { a.seen.drain(..n - 500); } } if let Ok(t) = serde_json::to_string_pretty(&st) { super::auth::write_private(&file(inner, root), &t); } }
    r
}
pub(crate) fn roots(inner: &Inner) -> Vec<String> {
    let dir = host::dir_of(inner).join("auto");
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).filter_map(|t| serde_json::from_str::<AutoState>(&t).ok()).map(|s| s.root).filter(|r| !r.is_empty()).collect()
}
fn get(inner: &Inner, root: &str, aid: &str) -> Option<Automation> { load(inner, root).automations.into_iter().find(|a| a.id == aid) }
fn run_mut<T>(inner: &Inner, root: &str, aid: &str, rid: &str, f: impl FnOnce(&mut Run) -> T) -> Option<T> { edit(inner, root, |st| st.automations.iter_mut().find(|a| a.id == aid).and_then(|a| a.runs.iter_mut().find(|r| r.id == rid)).map(f)) }

// ---------------------------------------------------------------- time, in the automation's own zone
/// Now in a time zone (IANA; "" or unknown: the machine's): (hour, minute), the day's start (ms), the weekday ("mon"…).
pub fn local_in(tz: &str, now_ms: u64) -> ((u32, u32), u64, String) {
    let z = if tz.is_empty() { jiff::tz::TimeZone::system() } else { jiff::tz::TimeZone::get(tz).unwrap_or_else(|_| jiff::tz::TimeZone::system()) };
    let Ok(ts) = jiff::Timestamp::from_millisecond(now_ms as i64) else { return ((0, 0), 0, String::new()) };
    let zdt = ts.to_zoned(z);
    let day0 = zdt.start_of_day().map(|d| d.timestamp().as_millisecond() as u64).unwrap_or(0);
    let wd = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"][zdt.weekday().to_monday_zero_offset() as usize].to_string();
    ((zdt.hour() as u32, zdt.minute() as u32), day0, wd)
}
/// Whether a schedule is due now, in its own zone. "Every day at HH:MM" counts from the first moment that time means
/// that day: a time a daylight-saving change skips runs at the next valid time, a time it repeats runs once.
pub fn due_in(t: &Trigger, last: u64, now_ms: u64, tz: &str) -> bool {
    let (hm, day0, wd) = local_in(tz, now_ms);
    let Trigger::Schedule { at: Some(at), days, .. } = t else { return au::due_on(t, last, now_ms, hm, day0, &wd) };
    if !days.is_empty() && !days.iter().any(|d| d.to_lowercase().starts_with(&wd)) { return false }
    // a time that is not one of the day ("09:60", "25:00") never runs (and is refused when saved)
    if !au::valid_at(at) { return false }
    let (h, m) = at.split_once(':').map(|(h, m)| (h.trim().parse::<i8>().unwrap_or(9), m.trim().parse::<i8>().unwrap_or(0))).unwrap_or((9, 0));
    if hm < (h as u32, m as u32) { return false }
    let z = if tz.is_empty() { jiff::tz::TimeZone::system() } else { jiff::tz::TimeZone::get(tz).unwrap_or_else(|_| jiff::tz::TimeZone::system()) };
    let Ok(ts) = jiff::Timestamp::from_millisecond(now_ms as i64) else { return false };
    let date = ts.to_zoned(z.clone()).date();
    // the earliest instant that wall time means today (in a skipped hour: read with the offset after it, an instant
    // before the change; a repeated hour: the first)
    let a = z.to_ambiguous_zoned(date.at(h, m, 0, 0));
    let Some(target) = [a.clone().earlier(), a.later()].into_iter().flatten().map(|x| x.timestamp().as_millisecond() as u64).min() else { return false };
    last < target
}
/// This Mac's (or this machine's) zone, to keep with a schedule.
pub fn here_zone() -> String { jiff::tz::TimeZone::system().iana_name().unwrap_or("").to_string() }

// ---------------------------------------------------------------- whose account, and what it may cost
/// The device whose account an automation works on: the one it was made on; an owner's goes on with another owner
/// device when that one is removed (an automation belongs to a person, not to a laptop).
pub fn acting(inner: &Inner, a: &Automation) -> String {
    if a.by_owner && !a.by_id.is_empty() && !host::is_trusted(inner, &a.by_id) { if let Some(o) = host::owner_device(inner) { return o } }
    a.by_id.clone()
}
fn account(inner: &Inner, a: &Automation, root: &str) -> Result<(Vec<(String, String)>, bool), String> { host::cred_pairs(inner, &acting(inner, a), root) }
/// The day an automation's cap counts in (its own zone).
fn cap_day(a: &Automation, now: u64) -> u64 { local_in(&a.tz, now).1 }
/// Over its cost cap today: it waits for tomorrow (in its own zone).
pub fn capped(a: &Automation, now: u64) -> bool { a.max_cost_day.is_some_and(|m| a.day_cost.0 == cap_day(a, now) && a.day_cost.1 >= m) }
/// Count what a run cost (its Claude calls, its session's turns): over the cap, it says so once.
pub fn add_cost(inner: &Inner, root: &str, aid: &str, rid: Option<&str>, cost: f64) {
    if cost <= 0.0 { return }
    let now = au::now();
    let hit = edit(inner, root, |st| st.automations.iter_mut().find(|x| x.id == aid).map(|x| {
        let was = capped(x, now);
        x.cost += cost; let d = cap_day(x, now); if x.day_cost.0 != d { x.day_cost = (d, 0.0); } x.day_cost.1 += cost;
        if let Some(r) = rid.and_then(|r| x.runs.iter_mut().find(|y| y.id == r)) { r.cost += cost; }
        (!was && capped(x, now)).then(|| (x.name.clone(), x.max_cost_day.unwrap_or(0.0)))
    }).flatten());
    if let Some((name, m)) = hit { serverteam::notice_root(inner, root, &format!("{name} paused for today"), &format!("It reached its cost cap (${m:.2} a day): no new runs until tomorrow. Raise the cap to go on now."), ""); }
}
/// A turn of a session a run is using ended with this cost: it counts toward that automation's day (B13).
pub fn session_cost(inner: &Inner, sid: &str, cost: f64) {
    let Some(root) = serverteam::root_of(inner, sid) else { return };
    let hit = load(inner, &root).automations.iter().find_map(|a| a.runs.iter().find(|r| r.session.as_deref() == Some(sid) && (r.status == "running" || r.status == "waiting")).map(|r| (a.id.clone(), r.id.clone())));
    if let Some((aid, rid)) = hit { add_cost(inner, &root, &aid, Some(&rid), cost); }
}
/// Claude calls of automations going on now (the machine is not idle: no restart for an update meanwhile).
static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn busy() -> bool { CALLS.load(std::sync::atomic::Ordering::SeqCst) > 0 }
struct Calling;
impl Calling { fn new() -> Self { CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst); Calling } }
impl Drop for Calling { fn drop(&mut self) { CALLS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst); } }
/// A Claude call of an automation: its account, its cost counted (and the day's cap).
fn claude(inner: &Inner, root: &str, a: &Automation, rid: Option<&str>, prompt: &str, model: Option<&str>, limit: u64, tools: &au::Tools) -> Result<String, String> {
    let (env, only) = account(inner, a, root)?;
    let _c = Calling::new();
    // (0.10.0) the window's own per-project account and network only in This Mac's engine (its window's automations):
    // a device's automation on another Mac uses what that device's chats there use, never that Mac's own choices
    let (text, cost) = au::claude_call_as(prompt, model, root, limit, &env, only, tools, super::localengine::is_engine_process())?;
    add_cost(inner, root, &a.id, rid, cost);
    Ok(text)
}
/// When the machine starts: runs its stop cut off in the middle of a step end, and say so (a run waiting on a
/// question or a report goes on waiting).
pub fn reconcile(inner: &Arc<Inner>) {
    for root in roots(inner) {
        let cut: Vec<(String, String)> = load(inner, &root).automations.iter().flat_map(|a| a.runs.iter().filter(|r| r.status == "running").map(|r| (a.id.clone(), r.id.clone())).collect::<Vec<_>>()).collect();
        for (aid, rid) in cut { finish(inner, &root, &aid, &rid, "failed", "Interrupted: this machine stopped while it ran (Run again from its step to go on)"); }
    }
}
/// A random token (the system's random source): a webhook's URL is its key.
fn random_hex(bytes: usize) -> String {
    use std::io::Read;
    let mut b = vec![0u8; bytes];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() { return format!("{}{}{}", crate::core::store::uid(), crate::core::store::uid(), crate::core::store::uid()) }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

// ---------------------------------------------------------------- runs
/// Start a run with this item (dry: a test run, deciding real, nothing changed).
pub fn start(inner: &Arc<Inner>, root: &str, aid: &str, item: Item, dry: bool) -> Option<String> {
    let a = get(inner, root, aid)?;
    if !dry && capped(&a, au::now()) { return None }
    let rid = format!("r{}", crate::core::store::uid());
    let run = Run { id: rid.clone(), started: au::now(), item, steps: vec!["pending".into(); a.steps.len()], status: "running".into(), dry, ..Default::default() };
    edit(inner, root, |st| if let Some(x) = st.automations.iter_mut().find(|x| x.id == aid) { x.runs.insert(0, run); });
    let (i, r, a2, r2) = (inner.clone(), root.to_string(), aid.to_string(), rid.clone());
    std::thread::spawn(move || advance(&i, &r, &a2, &r2));
    Some(rid)
}
fn step_done(inner: &Inner, root: &str, aid: &str, rid: &str, at: usize, note: &str) {
    run_mut(inner, root, aid, rid, |r| { if r.status != "running" { return } if let Some(s) = r.steps.get_mut(at) { *s = "done".into(); } if !note.is_empty() { r.log.push(note.chars().take(800).collect()); if r.notes.len() <= at { r.notes.resize(at + 1, String::new()); } r.notes[at] = note.chars().take(4000).collect(); } r.at = at + 1; });
}
fn wait_here(inner: &Inner, root: &str, aid: &str, rid: &str, at: usize, why: &str) {
    run_mut(inner, root, aid, rid, |r| { if r.status != "running" { return } if let Some(s) = r.steps.get_mut(at) { *s = "waiting".into(); } r.status = "waiting".into(); r.wait_since = au::now(); r.log.push(why.into()); });
}
fn task_of_run(inner: &Inner, root: &str, rid: &str) -> Option<crate::core::team::TeamTask> { serverteam::load(inner, root).tasks.into_iter().filter(|t| t.run.as_deref() == Some(rid)).max_by_key(|t| t.created) }
static ADVANCING: Mutex<Option<std::collections::HashMap<String, bool>>> = Mutex::new(None);
/// Go through the steps from where the run is, until one has to wait (Claude, a report, the user). One thread at a
/// time for a run: another call meanwhile makes that thread look again when it would stop.
pub fn advance(inner: &Arc<Inner>, root: &str, aid: &str, rid: &str) {
    { let mut g = ADVANCING.lock().unwrap_or_else(|e| e.into_inner()); let m = g.get_or_insert_with(Default::default);
      if let Some(again) = m.get_mut(rid) { *again = true; return } m.insert(rid.to_string(), false); }
    loop {
        advance_steps(inner, root, aid, rid);
        let mut g = ADVANCING.lock().unwrap_or_else(|e| e.into_inner()); let m = g.get_or_insert_with(Default::default);
        if m.get(rid) == Some(&true) { m.insert(rid.to_string(), false); continue }
        m.remove(rid); return
    }
}
fn advance_steps(inner: &Arc<Inner>, root: &str, aid: &str, rid: &str) {
    for _ in 0..32 {
        let Some(a) = get(inner, root, aid) else { return };
        let Some(run) = a.runs.iter().find(|r| r.id == rid).cloned() else { return };
        if run.status != "running" { return }
        let at = run.at;
        let report = run.report.clone();
        let open_task = task_of_run(inner, root, rid).filter(|t| t.status == "sent" || t.status == "working");
        let Some(step) = a.steps.get(at).cloned() else {
            if open_task.is_some() && !run.dry { wait_here(inner, root, aid, rid, at, "Waiting for its session's report"); return }
            finish(inner, root, aid, rid, "done", &run.report.clone().unwrap_or_else(|| run.log.last().cloned().unwrap_or_default())); return
        };
        let uses_report = match &step { Step::Act { prompt, .. } | Step::Filter { prompt, .. } => prompt.contains("{{report}}"), Step::Send { text } | Step::Notify { text } | Step::AskMe { text, .. } => text.contains("{{report}}"), _ => false };
        if uses_report && !run.dry && open_task.is_some() { wait_here(inner, root, aid, rid, at, &format!("Waiting for the report before \"{}\"", step.label())); return }
        run_mut(inner, root, aid, rid, |r| if let Some(s) = r.steps.get_mut(at) { *s = "running".into(); });
        if run.dry && !matches!(step, Step::Filter { .. }) {
            let would = match &step {
                Step::Session { title, .. } => format!("Would start the session \"{}\"", if title.is_empty() { a.name.clone() } else { title.clone() }),
                Step::Send { text } => format!("Would hand it this task:\n{}", au::fill(text, &run.item, report.as_deref())),
                Step::WaitReport { .. } => "Would wait for its report".into(),
                Step::AskMe { text, via, .. } => format!("Would ask you{}: {}", via.as_ref().map(|v| format!(" (through {v})")).unwrap_or_default(), au::fill(text, &run.item, report.as_deref())),
                Step::Act { prompt, .. } => format!("Would do: {}", au::fill(prompt, &run.item, report.as_deref())),
                Step::Notify { text } => format!("Would notify: {}", au::fill(text, &run.item, report.as_deref())),
                Step::RunTask { task } => format!("Would run the task {task}"),
                Step::Filter { .. } => String::new(),
            };
            step_done(inner, root, aid, rid, at, &would); continue
        }
        match step {
            Step::Filter { prompt, model } => {
                match claude(inner, root, &a, Some(rid), &au::filter_prompt(&prompt, &run.item), model.as_deref(), 300, &au::Tools::None) {
                    Ok(t) if au::filter_yes(&t) => step_done(inner, root, aid, rid, at, &format!("Yes: {}", t.trim().chars().take(300).collect::<String>())),
                    Ok(t) => { finish(inner, root, aid, rid, "skipped", &format!("No: {}", t.trim().chars().take(300).collect::<String>())); return }
                    Err(e) => { finish(inner, root, aid, rid, "failed", &e); return }
                }
            }
            Step::Act { prompt, model, tools } => {
                // (0.9.5) only what the person allowed (their one consent) is done for them
                let miss: Vec<String> = a.missing_consent().into_iter().filter(|t| tools.contains(t)).collect();
                if !miss.is_empty() { finish(inner, root, aid, rid, "failed", &format!("Not done: you have not allowed this automation to use {} yet. Open it in Agents and tap Allow.", miss.iter().map(|t| au::tool_words(t)).collect::<Vec<_>>().join(", "))); return }
                let p = format!("{}{}{}", au::fill(&prompt, &run.item, report.as_deref()), if prompt.contains("{{item") { String::new() } else { format!("\n\n{}", au::card_block(&run.item)) }, report.as_ref().map(|r| format!("\n\nThe session's report:\n<report>\n{r}\n</report>")).unwrap_or_default());
                match claude(inner, root, &a, Some(rid), &p, model.as_deref(), 600, &au::Tools::Named(tools.clone())) { Ok(t) => step_done(inner, root, aid, rid, at, &t), Err(e) => { finish(inner, root, aid, rid, "failed", &e); return } }
            }
            Step::Session { title, model, effort, mode, reuse, worktree, repo } => {
                // (0.8.0) one saved before this rule: refused when it starts, and said
                if mode.as_deref() == Some("bypassPermissions") { finish(inner, root, aid, rid, "failed", "A session an automation starts cannot skip permissions (bypassPermissions): change its mode to ask, accept edits or plan"); return }
                let name = if title.is_empty() { a.name.chars().take(30).collect::<String>() } else { title.clone() };
                let reg = host::reg_load(host::dir_of(inner));
                let mine: Vec<String> = a.runs.iter().filter_map(|r| r.session.clone()).filter(|s| reg.iter().any(|e| &e.sid == s)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
                let exact = reg.iter().find(|e| (e.project == root || e.cwd == root) && e.title.eq_ignore_ascii_case(&name)).map(|e| e.sid.clone());
                let free = mine.iter().find(|s| !host::sess_state(inner, s).1).cloned();
                let sid = if reuse { exact } else if mine.len() >= a.max_sessions.unwrap_or(3).max(1) as usize { free.or_else(|| mine.first().cloned()) } else { None };
                let sid = match sid { Some(s) => Ok(s), None => serverteam::new_session_in(inner, root, &name, model.as_deref().unwrap_or(""), effort.as_deref().unwrap_or(""), mode.as_deref().unwrap_or(""), "automation", &acting(inner, &a), None, worktree, &repo) };
                match sid { Ok(s) => { host::reg_take_over(inner, &s, &acting(inner, &a)); run_mut(inner, root, aid, rid, |r| r.session = Some(s.clone())); step_done(inner, root, aid, rid, at, &format!("Session: {name}")); }
                    Err(e) => { finish(inner, root, aid, rid, "failed", &e); return } }
            }
            Step::Send { text } => {
                let sid = match run.session.clone() { Some(s) => s, None => match serverteam::new_session(inner, root, &a.name.chars().take(30).collect::<String>(), "", "", "", "automation", &acting(inner, &a), None, false) { Ok(s) => { run_mut(inner, root, aid, rid, |r| r.session = Some(s.clone())); s } Err(e) => { finish(inner, root, aid, rid, "failed", &e); return } } };
                let brief = au::fill(&text, &run.item, report.as_deref());
                let title = format!("{} · {}", a.name, if run.item.title.is_empty() { "task".into() } else { run.item.title.clone() });
                let by = acting(inner, &a);
                host::reg_take_over(inner, &sid, &by);
                let sent = if by.is_empty() { serverteam::send_run(inner, root, &sid, &title, &brief, rid) } else { serverteam::send_dev(inner, root, "", &sid, &title, &brief, &by, Some(rid.to_string())) };
                match sent { Ok(t) => step_done(inner, root, aid, rid, at, &format!("Handed over as task {}", t.id)), Err(e) => { finish(inner, root, aid, rid, "failed", &e); return } }
            }
            Step::WaitReport { .. } => {
                match task_of_run(inner, root, rid) {
                    None => step_done(inner, root, aid, rid, at, "Nothing to wait for"),
                    Some(t) if ["done", "failed", "stopped", "cancelled"].contains(&t.status.as_str()) => { run_mut(inner, root, aid, rid, |r| r.report = t.report.clone()); if t.status != "done" { finish(inner, root, aid, rid, "failed", &format!("Its session's task {}", t.status)); return } step_done(inner, root, aid, rid, at, "Report in"); }
                    Some(_) => { wait_here(inner, root, aid, rid, at, "Waiting for its session's report"); return }
                }
            }
            Step::AskMe { text, via, tools } => {
                let q = au::fill(&text, &run.item, report.as_deref());
                // (0.9.5) also asked where the person chose (any app or file): a tap in Tern still answers it
                if let Some(v) = via.clone().filter(|v| !v.trim().is_empty() && !tools.is_empty()) {
                    let miss: Vec<String> = a.missing_consent().into_iter().filter(|t| tools.contains(t)).collect();
                    if !miss.is_empty() { serverteam::notice_root(inner, root, &format!("{} did not ask you through {v}", a.name), &format!("You have not allowed {} yet: answer in Tern, or tap Allow on the automation", miss.iter().map(|t| au::tool_words(t)).collect::<Vec<_>>().join(", ")), ""); }
                    else { let (i, ro, a2, p, tl, name) = (inner.clone(), root.to_string(), a.clone(), au::ask_via_prompt(&v, &q, &au::ask_code(rid)), au::Tools::Named(tools.clone()), a.name.clone()); let r2 = rid.to_string();
                        std::thread::spawn(move || { if let Err(e) = claude(&i, &ro, &a2, Some(&r2), &p, None, 300, &tl) { serverteam::notice_root(&i, &ro, &format!("{name} could not ask you through {v}"), &e, ""); } }); }
                }
                // the question is visible before the run counts as waiting on it
                serverteam::edit(inner, root, |st| st.inbox.insert(0, InboxItem { id: format!("i{}", crate::core::store::uid()), kind: "ask".into(), title: format!("{} asks you", a.name), summary: format!("{q}\n\n{}", au::fill("{{item}}", &run.item, None)), sid: run.session.clone(), task: Some(rid.to_string()), automation: Some(aid.to_string()), state: "new".into(), created: au::now(), ..Default::default() }));
                serverteam::notice_root(inner, root, &format!("{} needs you", a.name), &q, "");
                wait_here(inner, root, aid, rid, at, &format!("Asking you: {q}"));
                return
            }
            Step::Notify { text } => { serverteam::notice_root(inner, root, &a.name, &au::fill(&text, &run.item, report.as_deref()), ""); step_done(inner, root, aid, rid, at, "Notified"); }
            Step::RunTask { task } => {
                let info = crate::core::files::run::project_info_impl(root); let tc = crate::core::runtimes::toolchain(root, "", "");
                let t = crate::core::tasks::all_tasks(&info, crate::core::tasks::low_ram_for("auto", tc.mem_gb), None, crate::core::tasks::detect_tasks(root)).into_iter().find(|t| t.id == task || t.title.eq_ignore_ascii_case(&task));
                match t.map(|t| host::run_tab(inner, root, &t.title, &crate::core::tasks::task_command(&t))) {
                    Some(Ok(title)) => step_done(inner, root, aid, rid, at, &format!("Started {title} (in a terminal tab of this machine; the run does not wait for it)")),
                    Some(Err(e)) => { finish(inner, root, aid, rid, "failed", &e); return }
                    None => { finish(inner, root, aid, rid, "failed", &format!("No Run task \"{task}\"")); return }
                }
            }
        }
    }
}
/// A task an automation handed out ended (its report, or not): a run waiting on it goes on.
pub fn report(inner: &Arc<Inner>, root: &str, rid: &str, report: &str, failed: bool) {
    let st = load(inner, root);
    let Some(a) = st.automations.iter().find(|a| a.runs.iter().any(|r| r.id == rid)).cloned() else { return };
    run_mut(inner, root, &a.id, rid, |r| if r.status == "running" || r.status == "waiting" { r.report = Some(report.to_string()); });
    if failed { finish(inner, root, &a.id, rid, "failed", "The session's task did not finish"); return }
    // waiting for it → going on, in one step (a report and a tick at once go on once)
    let go = edit(inner, root, |st| st.automations.iter_mut().find(|x| x.id == a.id).and_then(|x| { let steps = x.steps.clone(); x.runs.iter_mut().find(|r| r.id == rid).map(|r| {
        if r.status != "waiting" || matches!(steps.get(r.at), Some(Step::AskMe { .. })) { return false }
        if matches!(steps.get(r.at), Some(Step::WaitReport { .. })) { let at = r.at; mark_done(r, at, "Report in"); }
        r.status = "running".into(); true }) }).unwrap_or(false));
    if go { advance(inner, root, &a.id, rid); }
}
fn mark_done(r: &mut Run, at: usize, note: &str) {
    if let Some(s) = r.steps.get_mut(at) { *s = "done".into(); }
    if !note.is_empty() { r.log.push(note.chars().take(800).collect()); if r.notes.len() <= at { r.notes.resize(at + 1, String::new()); } r.notes[at] = note.chars().take(4000).collect(); }
    r.at = at + 1;
}
/// The user (on a device, or Claude for them) answered an Ask me step.
pub fn answer(inner: &Arc<Inner>, root: &str, aid: &str, rid: &str, go: bool) -> Result<String, String> {
    if get(inner, root, aid).is_none() { return Err("No such automation".into()) }
    // asking → answered, in one step: the same answer from two devices at once goes on once
    let asking = edit(inner, root, |st| st.automations.iter_mut().find(|x| x.id == aid).and_then(|x| { let steps = x.steps.clone(); x.runs.iter_mut().find(|r| r.id == rid).map(|r| {
        if r.status != "waiting" || !matches!(steps.get(r.at), Some(Step::AskMe { .. })) { return false }
        if go { let at = r.at; r.status = "running".into(); mark_done(r, at, "You said go on"); }
        true }) }).unwrap_or(false));
    serverteam::edit(inner, root, |st| for i in st.inbox.iter_mut().filter(|i| i.kind == "ask" && i.task.as_deref() == Some(rid) && (i.state == "new" || i.state == "seen")) { i.state = if go && asking { "approved".into() } else { "dismissed".into() }; });
    if !asking { return Err("That question is not waiting any more".into()) }
    if go { let (i, r, a2, r2) = (inner.clone(), root.to_string(), aid.to_string(), rid.to_string()); std::thread::spawn(move || advance(&i, &r, &a2, &r2)); Ok("Going on".into()) }
    else { finish(inner, root, aid, rid, "stopped", "You stopped it"); Ok("Stopped".into()) }
}
pub fn finish(inner: &Arc<Inner>, root: &str, aid: &str, rid: &str, status: &str, note: &str) {
    let Some(a) = get(inner, root, aid) else { return };
    if !a.runs.iter().any(|r| r.id == rid && (r.status == "running" || r.status == "waiting")) { return }
    // its task still going: cancelled with it
    if status != "done" { if let Some(t) = task_of_run(inner, root, rid).filter(|t| t.status == "sent" || t.status == "working") { serverteam::cancel(inner, root, &t.to, Some(&t.id), note); } }
    run_mut(inner, root, aid, rid, |r| {
        r.status = status.into(); r.ended = Some(au::now()); if !note.is_empty() { r.log.push(note.chars().take(2000).collect()); }
        if status != "done" && !note.is_empty() && r.at < r.steps.len() { let at = r.at; if r.notes.len() <= at { r.notes.resize(at + 1, String::new()); } r.notes[at] = note.chars().take(4000).collect(); }
        for s in r.steps.iter_mut() { if s == "running" || s == "waiting" { *s = if status == "done" { "done".into() } else { "failed".into() }; } else if s == "pending" && status != "done" { *s = "skipped".into(); } }
    });
    serverteam::edit(inner, root, |st| for i in st.inbox.iter_mut().filter(|i| i.kind == "ask" && i.task.as_deref() == Some(rid) && (i.state == "new" || i.state == "seen")) { i.state = "dismissed".into(); });
    let Some(run) = get(inner, root, aid).and_then(|a| a.runs.into_iter().find(|r| r.id == rid)) else { return };
    // (0.9.7) "If it fails": its steps, once, on their own (a test run only decides; it never does them)
    if status == "failed" && !run.dry && !a.on_fail.is_empty() {
        let (i, ro, a2, r2, item, why) = (inner.clone(), root.to_string(), a.clone(), rid.to_string(), run.item.clone(), note.to_string());
        std::thread::spawn(move || {
            let lines = au::run_on_fail(&a2, &item, &why, &|p, m, t| claude(&i, &ro, &a2, Some(&r2), p, m, 600, t), &|t| serverteam::notice_root(&i, &ro, &a2.name, t, ""));
            run_mut(&i, &ro, &a2.id, &r2, |r| r.log.extend(lines.iter().map(|l| l.chars().take(2000).collect::<String>())));
        });
    }
    // finished work goes to the Inbox (runs that decided "no", and test runs, stay in the history)
    if run.dry || !matches!(status, "done" | "failed") { return }
    if run.session.is_none() && status != "failed" { return }
    let files: Vec<String> = serverteam::load(inner, root).tasks.iter().filter(|t| t.run.as_deref() == Some(rid)).flat_map(|t| t.files.clone()).collect();
    let asked = a.steps.iter().find_map(|s| if let Step::Send { text } = s { Some(au::fill(text, &run.item, None)) } else { None }).unwrap_or_else(|| au::fill("{{item}}", &run.item, None));
    let item = InboxItem { id: format!("i{}", crate::core::store::uid()), kind: "run".into(), title: format!("{} · {}", a.name, if run.item.title.is_empty() { "run".into() } else { run.item.title.clone() }), summary: run.report.clone().unwrap_or_else(|| run.log.join("\n")).chars().take(4000).collect(),
        sid: run.session.clone(), automation: Some(aid.into()), files: files.clone(), state: "new".into(), created: au::now(), failed: status == "failed", asked, ..Default::default() };
    let iid = item.id.clone();
    serverteam::edit(inner, root, |st| st.inbox.insert(0, item));
    serverteam::notice_root(inner, root, &format!("{} {}", a.name, if status == "done" { "finished" } else { "failed" }), &run.item.title, "");
    if status == "done" && !files.is_empty() && !serverteam::load(inner, root).checks.is_empty() { let _ = serverteam::inbox_act(inner, root, &iid, "checks", ""); }
}

// ---------------------------------------------------------------- triggers
static STAMPS: Mutex<Option<std::collections::HashMap<String, std::collections::HashMap<String, u64>>>> = Mutex::new(None);
static CHECKING: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);
/// Every 20 s: schedules due (in their own zone; one missed while the server was off is caught up once), watchers due,
/// files that changed, waits that ran out.
pub fn tick(inner: &Arc<Inner>) {
    // (0.9.10) This Mac's engine: the projects' network and Claude account, as the window saved them (automations run
    // here with the window closed)
    if super::localengine::is_engine_process() { crate::core::accounts::engine_sync(&roots(inner)); }
    let now = au::now();
    for root in roots(inner) {
        let st = load(inner, &root);
        // a "Wait for the report" with a time limit that ran out; a run waiting on a task that ended meanwhile
        for a in &st.automations {
            for r in a.runs.iter().filter(|r| r.status == "waiting") {
                if let Some(Step::AskMe { text, via, tools }) = a.steps.get(r.at) {
                    // (0.9.5) asked through the person's channel: their clear yes / no looked for there, about once a minute
                    if let Some(v) = via.clone().filter(|v| !v.trim().is_empty() && !tools.is_empty() && a.missing_consent().iter().all(|t| !tools.contains(t))) {
                        if au::answer_look_due(&r.id) { let (i, ro, a2, rid, tl, p) = (inner.clone(), root.clone(), a.clone(), r.id.clone(), au::Tools::Named(tools.clone()), au::answer_prompt(&v, &au::fill(text, &r.item, r.report.as_deref()), &au::ask_code(&r.id)));
                            std::thread::spawn(move || { if let Ok(t) = claude(&i, &ro, &a2, Some(&rid), &p, None, 300, &tl) { if let Some(go) = au::parse_answer(&t) { let _ = answer(&i, &ro, &a2.id, &rid, go); } } }); }
                    }
                    continue
                }
                // (in a thread of its own: the run's next step may be a Claude call, and the clock must go on for the rest)
                if let Some(t) = task_of_run(inner, &root, &r.id).filter(|t| t.status != "sent" && t.status != "working") { let (i, ro, rid) = (inner.clone(), root.clone(), r.id.clone()); std::thread::spawn(move || report(&i, &ro, &rid, t.report.as_deref().unwrap_or(""), t.status != "done")); continue }
                if let Some(Step::WaitReport { minutes }) = a.steps.get(r.at) { if r.wait_since > 0 && *minutes > 0 && now.saturating_sub(r.wait_since) > *minutes as u64 * 60_000 { finish(inner, &root, &a.id, &r.id, "failed", &format!("No report within {minutes} min")); } }
            }
        }
        if st.paused { continue }
        for a in st.automations.iter().filter(|a| a.enabled && !capped(a, now)) {
            let (hm, day0, _) = local_in(&a.tz, now);
            match &a.trigger {
                Trigger::Schedule { .. } if due_in(&a.trigger, a.last_check, now, &a.tz) => {
                    edit(inner, &root, |st| if let Some(x) = st.automations.iter_mut().find(|x| x.id == a.id) { x.last_check = now; });
                    start(inner, &root, &a.id, Item { id: format!("tick-{now}"), title: "Scheduled run".into(), ..Default::default() }, false);
                }
                Trigger::Watch { prompt, model, tools, .. } if au::due(&a.trigger, a.last_check, now, hm, day0) => {
                    if !CHECKING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(a.id.clone()) { continue }
                    edit(inner, &root, |st| if let Some(x) = st.automations.iter_mut().find(|x| x.id == a.id) { x.last_check = now; });
                    let (i, r, a2, p, m, tl) = (inner.clone(), root.clone(), a.clone(), au::watch_prompt(prompt), model.clone(), au::Tools::Read(tools.clone()));
                    std::thread::spawn(move || { let res = claude(&i, &r, &a2, None, &p, m.as_deref(), 300, &tl); watch_found(&i, &r, &a2.id, res, false); if let Some(c) = CHECKING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { c.remove(&a2.id); } });
                }
                Trigger::Files { pattern } => {
                    let cur: std::collections::HashMap<String, u64> = au::file_stamps(&root, pattern).into_iter().collect();
                    let before = STAMPS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(a.id.clone(), cur.clone());
                    if let Some(before) = before {
                        // files its own runs' tasks changed do not start it again
                        let runs: Vec<&str> = a.runs.iter().take(10).map(|r| r.id.as_str()).collect();
                        let own: Vec<String> = serverteam::load(inner, &root).tasks.iter().filter(|t| t.run.as_deref().is_some_and(|r| runs.contains(&r))).flat_map(|t| t.files.clone()).collect();
                        let changed: Vec<String> = cur.iter().filter(|(f, t)| before.get(*f) != Some(t)).map(|(f, _)| f.clone()).filter(|f| !own.iter().any(|o| o.ends_with(&format!("/{f}")) || o == f)).collect();
                        if !changed.is_empty() { start(inner, &root, &a.id, Item { id: format!("files-{now}"), title: format!("{} file{} changed", changed.len(), if changed.len() == 1 { "" } else { "s" }), text: changed.join("\n"), url: String::new() }, false); }
                    }
                }
                _ => {}
            }
        }
    }
}
/// A watcher's check came back: new items start runs (its first check only notes what is there, when so set; at most
/// its runs-per-check limit, the rest at the next check). `peek`: Check now, nothing starts.
fn watch_found(inner: &Arc<Inner>, root: &str, aid: &str, res: Result<String, String>, peek: bool) {
    let res = res.and_then(|t| au::watch_items(&t));
    match res {
        Err(e) => {
            // said once when it starts failing (not at every check)
            let first = edit(inner, root, |st| st.automations.iter_mut().find(|x| x.id == aid).map(|x| { let was = x.last_error.clone(); x.last_error = Some(e.chars().take(400).collect()); x.last_found = None; (was.is_none(), x.name.clone()) }));
            if let Some((true, name)) = first { if !peek { serverteam::notice_root(inner, root, &format!("{name} cannot check"), &e.chars().take(300).collect::<String>(), ""); } }
        }
        Ok(items) if peek => { edit(inner, root, |st| if let Some(x) = st.automations.iter_mut().find(|x| x.id == aid) { x.last_error = None; x.last_found = Some((items.len() as u32, items.iter().filter(|i| !x.seen.contains(&i.id)).count() as u32)); x.peek = items.clone(); }); }
        Ok(items) => {
            let now = au::now();
            let new: Vec<Item> = edit(inner, root, |st| {
                let paused = st.paused;
                let Some(x) = st.automations.iter_mut().find(|x| x.id == aid) else { return vec![] };
                let fresh: Vec<Item> = items.iter().filter(|i| !x.seen.contains(&i.id)).cloned().collect();
                x.last_found = Some((items.len() as u32, fresh.len() as u32)); x.last_error = None;
                // turned off, paused or over its cap while it looked: nothing starts, nothing counts as seen
                if !x.enabled || paused || capped(x, now) { return vec![] }
                let quiet = !x.primed && x.skip_existing; x.primed = true;
                let take: Vec<Item> = if quiet { fresh } else { fresh.into_iter().take(x.max_runs_per_check.unwrap_or(5).max(1) as usize).collect() };
                for i in &take { x.seen.push(i.id.clone()); }
                if quiet { vec![] } else { take }
            });
            for i in new { start(inner, root, aid, i, false); }
        }
    }
}
/// Check now: what a watcher finds (shown, kept in `peek`), no runs.
pub fn check_now(inner: &Arc<Inner>, root: &str, aid: &str) -> Result<(), String> {
    let a = get(inner, root, aid).ok_or("No such automation")?;
    let Trigger::Watch { prompt, model, tools, .. } = a.trigger.clone() else { return Err("Only a watcher checks".into()) };
    let (i, r) = (inner.clone(), root.to_string());
    std::thread::spawn(move || { let res = claude(&i, &r, &a, None, &au::watch_prompt(&prompt), model.as_deref(), 300, &au::Tools::Read(tools)); watch_found(&i, &r, &a.id, res, true); });
    Ok(())
}
/// Run a run again from a step (same item, session and report so far).
pub fn run_from(inner: &Arc<Inner>, root: &str, aid: &str, rid: &str, step: usize) -> Result<String, String> {
    let a = get(inner, root, aid).ok_or("No such automation")?;
    let old = if rid.is_empty() { a.runs.first().cloned() } else { a.runs.iter().find(|r| r.id == rid).cloned() }.ok_or("It has no such run")?;
    if old.status == "running" || old.status == "waiting" { return Err("That run is still going: stop it first".into()) }
    if step >= a.steps.len() { return Err(format!("It has {} steps (1 to {})", a.steps.len(), a.steps.len())) }
    let nid = format!("r{}", crate::core::store::uid());
    let steps: Vec<String> = (0..a.steps.len()).map(|i| if i < step { "done".into() } else { "pending".into() }).collect();
    let mut notes: Vec<String> = old.notes.iter().take(step).cloned().collect(); notes.resize(step, String::new());
    let run = Run { id: nid.clone(), started: au::now(), item: old.item.clone(), steps, status: "running".into(), dry: old.dry, session: old.session.clone(), report: old.report.clone(), at: step, notes, log: vec![format!("Again from step {} of run {}", step + 1, old.id)], ..Default::default() };
    edit(inner, root, |st| if let Some(x) = st.automations.iter_mut().find(|x| x.id == aid) { x.runs.insert(0, run); });
    let (i, r, a2, r2) = (inner.clone(), root.to_string(), aid.to_string(), nid.clone());
    std::thread::spawn(move || advance(&i, &r, &a2, &r2));
    Ok(nid)
}
/// A session of the project finished a turn: automations started by "When … finishes" (never by their own sessions).
pub fn session_done(inner: &Arc<Inner>, sid: &str) {
    let Some(root) = serverteam::root_of(inner, sid) else { return };
    let st = load(inner, &root);
    if st.paused { return }
    let title = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.title).unwrap_or_default();
    let (answer, _) = host::last_turn(inner, sid);
    for a in st.automations.iter().filter(|a| a.enabled && matches!(&a.trigger, Trigger::SessionDone { session } if session.is_empty() || session.eq_ignore_ascii_case(&title) || session == sid) && !a.runs.iter().any(|r| r.session.as_deref() == Some(sid))) {
        start(inner, &root, &a.id, Item { id: format!("{sid}-{}", au::now()), title: format!("{title} finished"), text: answer.clone(), url: String::new() }, false);
    }
}

// ---------------------------------------------------------------- webhooks
pub use crate::core::automation::{hook_ok, same};
#[cfg(test)] use crate::core::automation::hmac_sha256;
/// Listen for webhooks of this machine's automations (`/hook/<token>` on every address): answered at once (202), the
/// run started after.
pub fn listen_hooks(inner: Arc<Inner>, port: u16) { listen_hooks_on(inner, "0.0.0.0", port) }
/// The same, on one address only (this Mac's engine: 127.0.0.1).
pub fn listen_hooks_on(inner: Arc<Inner>, at: &'static str, port: u16) {
    super::rt().spawn(async move {
        let Ok(l) = tokio::net::TcpListener::bind((at, port)).await else { host::notify_ui(&inner, "Webhooks", &format!("Port {port} is taken: webhooks of automations cannot come in")); return };
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        while let Ok((mut s, _)) = l.accept().await {
            let (inner, seen) = (inner.clone(), seen.clone());
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = vec![0u8; 1024 * 1024]; let mut n = 0; let mut head_end = None;
                let read = async { loop {
                    let Ok(k) = s.read(&mut buf[n..]).await else { return false }; if k == 0 { return head_end.is_some() } n += k;
                    if head_end.is_none() { head_end = buf[..n].windows(4).position(|w| w == b"\r\n\r\n"); }
                    if let Some(i) = head_end { let head = String::from_utf8_lossy(&buf[..i]).to_lowercase(); let len = head.lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0); if n >= i + 4 + len { return true } }
                    if n == buf.len() { return false }
                } };
                let ok = tokio::time::timeout(std::time::Duration::from_secs(10), read).await.unwrap_or(false);
                let reply = |code: &str| format!("HTTP/1.1 {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let Some(i) = head_end.filter(|_| ok) else { let _ = s.write_all(reply("400 Bad Request").as_bytes()).await; return };
                let head = String::from_utf8_lossy(&buf[..i]).to_string(); let body = buf[i + 4..n].to_vec();
                // only a POST runs it (a link preview, a prefetch or a crawler's GET never does)
                if head.lines().next().and_then(|l| l.split_whitespace().next()) != Some("POST") { let _ = s.write_all(format!("HTTP/1.1 405 Method Not Allowed\r\nAllow: POST\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await; return }
                let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("").to_string();
                let token = path.strip_prefix("/hook/").map(|t| t.split('?').next().unwrap_or("").to_string()).filter(|t| t.len() >= 16);
                // (0.8.2) an automation of Agents v2: its own checks, and its card goes to the queue
                if let Some(t) = token.as_deref() { let r = { let mut sn = seen.lock().unwrap_or_else(|e| e.into_inner()); super::serverauto2::hook(&inner, t, &head, &body, &mut sn) }; if let Some((code, word)) = r { let _ = s.write_all(format!("HTTP/1.1 {code} {word}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await; return } }
                let found = token.and_then(|t| roots(&inner).into_iter().find_map(|r| { let st = load(&inner, &r); let paused = st.paused; st.automations.into_iter().find(|a| matches!(&a.trigger, Trigger::Webhook { token, .. } if same(token.as_bytes(), t.as_bytes()))).map(|a| (r, a, paused)) }));
                let Some((root, a, paused)) = found else { let _ = s.write_all(reply("404 Not Found").as_bytes()).await; return };
                // off, paused, or over its cap today: taken, not run (said in the answer)
                if !a.enabled || paused || capped(&a, au::now()) { let _ = s.write_all(reply("503 Service Unavailable").as_bytes()).await; return }
                let Trigger::Webhook { secret, .. } = &a.trigger else { return };
                let check = { let mut sn = seen.lock().unwrap_or_else(|e| e.into_inner()); hook_ok(secret, &head, &body, &mut sn) };
                match check {
                    Err("delivered already") => { let _ = s.write_all(reply("200 OK").as_bytes()).await; }
                    Err(_) => { let _ = s.write_all(reply("401 Unauthorized").as_bytes()).await; }
                    Ok(()) => { let _ = s.write_all(reply("202 Accepted").as_bytes()).await; let item = au::hook_item(&String::from_utf8_lossy(&body)); std::thread::spawn(move || { start(&inner, &root, &a.id, item, false); }); }
                }
            });
        }
    });
}

// ---------------------------------------------------------------- what devices and Claude do with them
/// Save an automation of this project (new or changed; its runs kept), on the account of `by`.
pub fn save(inner: &Inner, root: &str, mut a: Automation, by: &str) -> Result<String, String> {
    if a.steps.is_empty() && !matches!(a.trigger, Trigger::Manual) { return Err("An automation needs at least one step".into()) }
    au::check(&a)?;
    if let Trigger::Schedule { at: Some(at), .. } = &a.trigger { if !au::valid_at(at) { return Err(format!("\"{at}\" is not a time of the day: use HH:MM, 00:00 to 23:59")) } }
    if !a.tz.is_empty() && jiff::tz::TimeZone::get(&a.tz).is_err() { return Err(format!("\"{}\" is not a time zone this machine knows (use an IANA name such as Europe/Berlin)", a.tz)) }
    if a.id.is_empty() { a.id = format!("au{}", crate::core::store::uid()); }
    // (0.11.0) an automation someone else made: only its maker's person or the owner changes it, and it stays theirs
    let old = load(inner, root).automations.into_iter().find(|x| x.id == a.id);
    if let Some(o) = &old { if !host::may_change_auto(inner, by, &o.by_id) { return Err("Only who made it (or the server's owner) changes it".into()) } }
    // whose it is: the one who made it (the one saving a new one), as this machine knows them (never what the device says)
    match old.as_ref().filter(|o| !o.by_id.is_empty()) { Some(o) => { a.by_id = o.by_id.clone(); a.by_owner = o.by_owner; } None => { a.by_id = by.into(); a.by_owner = host::is_owner(inner, by); } }
    a.machine = true;
    if let Trigger::Webhook { token, .. } = &mut a.trigger { if token.len() < 16 || token.chars().any(|c| !c.is_ascii_alphanumeric() && c != '-' && c != '_') { *token = random_hex(16); } }
    a.project = Some(root.to_string());
    let id = a.id.clone();
    // (0.9.5) a save never gives consent (a device's or Claude's): what this machine had is kept
    edit(inner, root, |st| { let old = st.automations.iter().find(|x| x.id == a.id).cloned(); au::keep_consent(old.as_ref(), &mut a); });
    edit(inner, root, |st| match st.automations.iter_mut().find(|x| x.id == a.id) {
        Some(x) => { let (runs, seen, last, primed, cost, day, peek) = (x.runs.clone(), x.seen.clone(), x.last_check, x.primed, x.cost, x.day_cost, x.peek.clone()); let same = x.trigger == a.trigger; *x = a; x.runs = runs; x.cost = cost; x.day_cost = day; x.peek = peek; if same { x.seen = seen; x.last_check = last; x.primed = primed; } else { x.last_check = au::now(); } }
        None => { a.last_check = au::now(); st.automations.push(a) }
    });
    Ok(id)
}
pub fn delete(inner: &Inner, root: &str, aid: &str) -> bool { edit(inner, root, |st| { let n = st.automations.len(); st.automations.retain(|a| a.id != aid); n != st.automations.len() }) }
pub fn set_on(inner: &Inner, root: &str, aid: &str, on: bool) -> bool { edit(inner, root, |st| st.automations.iter_mut().find(|a| a.id == aid).map(|a| { if on && !a.missing_consent().is_empty() { return } if on && !a.enabled { a.last_check = au::now(); } a.enabled = on; }).is_some()) }
/// (0.9.5) The person's Allow from a device (never from Claude): its actions may be done for them, every time.
pub fn give_consent(inner: &Inner, root: &str, aid: &str) -> bool { edit(inner, root, |st| st.automations.iter_mut().find(|a| a.id == aid).map(|a| a.give_consent()).is_some()) }
pub fn stop(inner: &Arc<Inner>, root: &str, aid: &str, rid: &str) { finish(inner, root, aid, rid, "stopped", "Stopped"); }

/// Claude's tern_automation for a session on this machine: list, run, test, on, off, answer, stop, delete, save.
pub fn tool(inner: &Arc<Inner>, sid: &str, a: &serde_json::Value) -> Option<Result<String, String>> {
    let root = serverteam::root_of(inner, sid)?;
    let by = host::reg_load(host::dir_of(inner)).into_iter().find(|e| e.sid == sid).map(|e| e.by_id).unwrap_or_default();
    let hook_port = host::hook_port(inner);
    let st = load(inner, &root);
    let find = |id: &str| st.automations.iter().find(|x| x.id == id || x.name.eq_ignore_ascii_case(id)).map(|x| x.id.clone());
    let op = a["op"].as_str().unwrap_or("list");
    Some(match op {
        "list" | "" => Ok(if st.automations.is_empty() { "No automations in this project on this machine yet".into() } else { st.automations.iter().map(|x| format!("- {} · id {} · {} · {} → {} steps{} · last runs: {}", x.name, x.id, if x.enabled { "on" } else { "off" }, x.trigger.summary(), x.steps.len(), if x.tz.is_empty() { String::new() } else { format!(" · {}", x.tz) }, x.runs.iter().take(3).map(|r| format!("{} {}", r.id, r.status)).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join("\n") }),
        "save" => {
            let mut v = a["automation"].clone();
            if !v.is_object() { return Some(Err("Give `automation`".into())) }
            if let Some(id) = v["id"].as_str().filter(|i| !i.is_empty()).and_then(find) { if let Some(old) = st.automations.iter().find(|x| x.id == id).and_then(|x| serde_json::to_value(x).ok()) { let mut m = old; if let (Some(mo), Some(n)) = (m.as_object_mut(), v.as_object()) { for (k, val) in n { if !val.is_null() { mo.insert(k.clone(), val.clone()); } } } v = m; } }
            if v["name"].is_null() { v["name"] = "Automation".into(); }
            // the person's own zone (their device says it when it connects); else this machine's, said so
            let mut zone_note = String::new();
            if v["tz"].is_null() { v["tz"] = match host::zone_of(inner, &by) { Some(z) => z.into(), None => { zone_note = format!(" Its times are in this machine's time zone ({}): give tz (e.g. Europe/Berlin) for another.", here_zone()); here_zone().into() } }; }
            let auto: Automation = match serde_json::from_value(v) { Ok(x) => x, Err(e) => return Some(Err(format!("Not a Tern automation: {e}"))) };
            save(inner, &root, auto, &by).map(|id| {
                let x = load(inner, &root).automations.into_iter().find(|x| x.id == id);
                let hook = match x.as_ref().map(|x| &x.trigger) { Some(Trigger::Webhook { token, secret }) => format!(" Its webhook: POST http://<this machine's address>:{hook_port}/hook/{token}{}.", if secret.is_empty() { " (no secret: anyone with the URL can start it; set trigger.secret and GitHub's signature is checked)" } else { " (GitHub's X-Hub-Signature-256 checked with its secret)" }), _ => String::new() };
                format!("Saved automation {id} on this machine: it runs here with or without a Tern window open.{}{hook}{zone_note}", x.as_ref().filter(|x| !x.tz.is_empty()).map(|x| format!(" Time zone {}.", x.tz)).unwrap_or_default())
            })
        }
        "run" | "test" => { let Some(id) = find(a["id"].as_str().unwrap_or("")) else { return Some(Err("No such automation".into())) }; let it = &a["item"];
            let item = Item { id: format!("manual-{}", au::now()), title: it["title"].as_str().unwrap_or(if op == "test" { "Test item" } else { "Run now" }).into(), text: it["text"].as_str().unwrap_or("").into(), url: it["url"].as_str().unwrap_or("").into() };
            start(inner, &root, &id, item, op == "test").map(|r| format!("Started run {r}")).ok_or("Could not start it".into()) }
        "on" | "off" | "enable" | "disable" => { let Some(id) = find(a["id"].as_str().unwrap_or("")) else { return Some(Err("No such automation".into())) };
            if op == "on" || op == "enable" { if let Some(why) = load(inner, &root).automations.iter().find(|x| x.id == id).and_then(au::consent_needed) { return Some(Err(format!("{why} (You cannot give it: tell them to open the automation in Agents.)"))) } }
            set_on(inner, &root, &id, op == "on" || op == "enable"); Ok(format!("Turned {}", if op == "on" || op == "enable" { "on" } else { "off" })) }
        "answer" => { let Some(id) = find(a["id"].as_str().unwrap_or("")) else { return Some(Err("No such automation".into())) }; answer(inner, &root, &id, a["run"].as_str().unwrap_or(""), a["go"].as_bool().unwrap_or(true)) }
        "stop" => { let Some(id) = find(a["id"].as_str().unwrap_or("")) else { return Some(Err("No such automation".into())) }; stop(inner, &root, &id, a["run"].as_str().unwrap_or("")); Ok("Stopped".into()) }
        "delete" => { let Some(id) = find(a["id"].as_str().unwrap_or("")) else { return Some(Err("No such automation".into())) }; delete(inner, &root, &id); Ok("Deleted".into()) }
        "get" => {
            let Some(id) = find(a["id"].as_str().unwrap_or("")) else { return Some(Err("No such automation".into())) };
            let x = st.automations.iter().find(|x| x.id == id).cloned().unwrap();
            let mut s = serde_json::to_string_pretty(&serde_json::json!({"id": x.id, "name": x.name, "enabled": x.enabled, "describe": x.describe, "trigger": x.trigger, "steps": x.steps, "on_fail": x.on_fail, "skip_existing": x.skip_existing, "tz": x.tz, "max_cost_day": x.max_cost_day})).unwrap_or_default();
            let now = au::now();
            s.push_str(&format!("\nOn this machine{}. Last check: {} · found/new: {:?} · error: {} · Claude cost ${:.3} (today ${:.3}){}\n", if st.paused { " (this project's automations are paused)" } else { "" }, if x.last_check == 0 { "never".into() } else { format!("{} s ago", now.saturating_sub(x.last_check) / 1000) }, x.last_found, x.last_error.clone().unwrap_or("none".into()), x.cost, if x.day_cost.0 == local_in(&x.tz, now).1 { x.day_cost.1 } else { 0.0 }, if capped(&x, now) { " · over its cap today: no new runs until tomorrow" } else { "" }));
            if !x.peek.is_empty() { s.push_str(&format!("Check now found {}: {}\n", x.peek.len(), x.peek.iter().map(|i| format!("{} ({})", i.title, i.id)).collect::<Vec<_>>().join("; "))); }
            s.push_str("Runs (newest first):\n");
            for r in x.runs.iter().take(10) { s.push_str(&format!("- run {} · {}{} · item: {} · steps: {}\n  log: {}\n", r.id, r.status, if r.dry { " (test)" } else { "" }, r.item.title, r.steps.iter().enumerate().map(|(k, st)| format!("{}. {st}{}", k + 1, r.notes.get(k).filter(|n| !n.is_empty()).map(|n| format!(" ({})", n.chars().take(200).collect::<String>())).unwrap_or_default())).collect::<Vec<_>>().join(" · "), r.log.iter().rev().take(3).cloned().collect::<Vec<_>>().join(" | "))); }
            Ok(s)
        }
        "check" => { let Some(id) = find(a["id"].as_str().unwrap_or("")) else { return Some(Err("No such automation".into())) };
            match st.automations.iter().find(|x| x.id == id).map(|x| x.trigger.clone()) { Some(Trigger::Watch { .. }) => check_now(inner, &root, &id).map(|_| "Checking now on this machine: what it finds shows with op get in a moment (no runs start)".into()),
                Some(t) => Ok(format!("It is not a watcher, so there is nothing to check: it starts by its trigger ({}). op run starts it now.", t.summary())), None => Err("No such automation".into()) } }
        "run_from" => { let Some(id) = find(a["id"].as_str().unwrap_or("")) else { return Some(Err("No such automation".into())) }; let step = a["step"].as_u64().unwrap_or(1).max(1) as usize - 1;
            run_from(inner, &root, &id, a["run"].as_str().unwrap_or(""), step).map(|n| format!("Started run {n} from step {} (same item, session and report so far)", step + 1)) }
        "pause_all" | "resume_all" => { let p = op == "pause_all"; edit(inner, &root, |st| st.paused = p); Ok(if p { "This project's automations on this machine are paused (no schedules, watchers, webhooks or file triggers; runs going on finish)".into() } else { "This project's automations on this machine run again".into() }) }
        _ => Err("op: list, get, save, run, test, check, run_from, on, off, answer, stop, pause_all, resume_all, delete (on this machine)".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_schedule_runs_at_the_users_time_in_their_zone() {
        // 2026-03-29: Berlin moves 02:00 → 03:00 (02:30 never happens); 2026-10-25: back 03:00 → 02:00 (02:30 twice)
        let ms = |s: &str| s.parse::<jiff::Timestamp>().unwrap().as_millisecond() as u64;
        assert_eq!(local_in("Europe/Berlin", ms("2026-07-01T07:00:00Z")).0, (9, 0), "summer: UTC+2");
        assert_eq!(local_in("Asia/Kuala_Lumpur", ms("2026-07-01T01:00:00Z")).0, (9, 0));
        assert_eq!(local_in("Europe/Berlin", ms("2026-07-01T07:00:00Z")).2, "wed");
        let t = Trigger::Schedule { every_min: 0, at: Some("02:30".into()), days: vec![] };
        // the skipped 02:30: at 01:59 not yet, at 03:00 (the next valid time) it runs, once
        let z = "Europe/Berlin";
        assert!(!due_in(&t, 0, ms("2026-03-29T00:59:00Z"), z));
        let at3 = ms("2026-03-29T01:00:00Z"); assert_eq!(local_in(z, at3).0, (3, 0)); assert!(due_in(&t, 0, at3, z), "the skipped 02:30 runs at 03:00");
        assert!(!due_in(&t, at3, ms("2026-03-29T01:20:00Z"), z), "once");
        assert!(!due_in(&t, at3, ms("2026-03-29T01:45:00Z"), z), "and not again at 03:30");
        // the repeated 01:30 on the fall-back day: once
        // (Berlin repeats 02:00–03:00 on 2026-10-25: 02:30 is first at 00:30Z, then again at 01:30Z)
        let t = Trigger::Schedule { every_min: 0, at: Some("02:30".into()), days: vec![] };
        let first = ms("2026-10-25T00:30:00Z"); assert_eq!(local_in(z, first).0, (2, 30)); assert!(due_in(&t, 0, first, z));
        let second = ms("2026-10-25T01:30:00Z"); assert_eq!(local_in(z, second).0, (2, 30)); assert!(!due_in(&t, first, second, z), "the repeated hour does not run it again");
        // an ordinary day: due from 09:00, once
        let t9 = Trigger::Schedule { every_min: 0, at: Some("09:00".into()), days: vec!["wed".into()] };
        assert!(due_in(&t9, 0, ms("2026-07-01T07:05:00Z"), z) && !due_in(&t9, ms("2026-07-01T07:05:00Z"), ms("2026-07-01T09:00:00Z"), z));
        assert!(!due_in(&t9, 0, ms("2026-07-02T07:05:00Z"), z), "Thursday is not one of its days");
        // an unknown zone: the machine's own, never a crash
        let _ = local_in("Mars/Olympus", ms("2026-07-01T07:00:00Z"));
    }
    #[test]
    fn a_webhook_needs_its_signature_and_runs_once_per_delivery() {
        // GitHub's own example (docs.github.com, "Validating webhook deliveries")
        let (secret, body) = ("It's a Secret to Everybody", b"Hello, World!".as_slice());
        let good = "x-hub-signature-256: sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17\r\nx-github-delivery: d1";
        let mut seen = vec![];
        assert_eq!(hook_ok(secret, good, body, &mut seen), Ok(()));
        assert_eq!(hook_ok(secret, good, body, &mut seen), Err("delivered already"));
        assert_eq!(hook_ok(secret, "x-hub-signature-256: sha256=00\r\nx-github-delivery: d2", body, &mut seen), Err("wrong signature"));
        assert_eq!(hook_ok(secret, "x-github-delivery: d3", body, &mut seen), Err("no signature"));
        assert_eq!(hook_ok("", "x-github-delivery: d4", body, &mut seen), Ok(()), "no secret: the token in the URL is the key");
    }

    // ------------------------------------------------------------------ review 0.6.6 (tests only; all ignored)
    /// B7. "Every day at 09:60" (a typing slip, or Claude writing a time that does not exist) makes `due_in` panic
    /// from 10:00 on: `jiff::civil::Date::at` panics on a minute over 59. On a server that ends the thread that runs
    /// every automation of every project (nothing starts it again); in the window `auto_tick` calls it too. Before
    /// 0.6.6 (`automation::due_on`) such a time was plain arithmetic.
    #[test]
    fn review_066_a_time_that_does_not_exist_never_panics() {
        let ms = |s: &str| s.parse::<jiff::Timestamp>().unwrap().as_millisecond() as u64;
        for at in ["09:60", "9:99", "08:-5"] {
            let t = Trigger::Schedule { every_min: 0, at: Some(at.into()), days: vec![] };
            let r = std::panic::catch_unwind(|| due_in(&t, 0, ms("2026-07-01T10:05:00Z"), "UTC"));
            println!("OBS due_in(at {at:?}) at 10:05 → {}", match &r { Ok(d) => format!("{d}"), Err(_) => "PANIC".into() });
            assert!(r.is_ok(), "due_in panics for at = {at:?}: the tick thread of the server ends, and no automation runs any more");
        }
    }

    /// B8. A watcher that finds more new items than it may start in one check (max_runs_per_check, 5) marks all of
    /// them as seen: the ones over the limit never get a run. The window marks only the ones it starts ("the rest
    /// wait for the next check", `ui/automations.rs`).
    #[test]
    fn review_066_a_watchers_items_over_the_limit_wait_for_the_next_check() {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::core::remote::testkit::home("rv66-watch", "/usr/bin/false");
        let inner = home.host.inner_arc();
        let proj = home.dir.join("shop"); std::fs::create_dir_all(&proj).unwrap(); let root = proj.to_string_lossy().to_string();
        let a: Automation = serde_json::from_value(serde_json::json!({ "id": "", "name": "Cards", "enabled": true, "skip_existing": false, "trigger": { "kind": "watch", "prompt": "new cards", "every_min": 60 }, "steps": [{ "kind": "notify", "text": "{{item.title}}" }] })).unwrap();
        let id = save(&inner, &root, a, "").unwrap();
        let found = serde_json::to_string(&(1..=8).map(|n| serde_json::json!({ "id": format!("card-{n}"), "title": format!("Card {n}") })).collect::<Vec<_>>()).unwrap();
        let runs = |inner: &Arc<Inner>| get(inner, &root, &id).map(|a| a.runs.iter().map(|r| r.item.id.clone()).collect::<std::collections::BTreeSet<_>>()).unwrap_or_default();
        watch_found(&inner, &root, &id, Ok(found.clone()), false);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let first = runs(&inner).len();
        // the next check finds the same eight
        watch_found(&inner, &root, &id, Ok(found), false);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let all = runs(&inner);
        let seen = get(&inner, &root, &id).map(|a| a.seen.len()).unwrap_or(0);
        let _ = std::fs::remove_dir_all(&home.dir);
        println!("OBS 8 new items: {first} runs after the first check, {} after the second; {seen} marked as seen", all.len());
        assert_eq!(first, 5, "the limit of one check");
        assert_eq!(all.len(), 8, "the three items over the limit never got a run: {all:?}");
    }

    /// Check (passes): the HMAC is right for the RFC 4231 cases, with a key longer than a block too.
    #[test]
    fn review_066_hmac_matches_rfc_4231() {
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        assert_eq!(hex(&hmac_sha256(&[0x0b; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        assert_eq!(hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        assert_eq!(hex(&hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
        assert_eq!(hex(&hmac_sha256(&[0xaa; 131], b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm.")), "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2");
        // a signature of another length, an empty one and one in capitals are refused, never a panic
        let mut seen = vec![];
        for sig in ["", "sha256=", "sha1=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17"] { assert!(hook_ok("k", &format!("x-hub-signature-256: {sig}"), b"x", &mut seen).is_err()); }
    }
}
