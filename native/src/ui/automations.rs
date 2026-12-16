//! Running automations (core/automation.rs) in the window: triggers checked every 20 s, each item's run going through its
//! steps one by one (Claude calls on a background thread with a time limit, sessions in tabs you can watch, waiting for
//! reports, asking you), every step's state kept for the live view (Agents), finished runs in the Inbox with the checks
//! Tern ran. A test run (dry) decides for real but only says what it would have sent, started or changed.
use crate::core::automation::{self as au, Automation, Item, Run, Step, Trigger};
use crate::core::store;
use crate::core::team::{self, InboxItem};
use crate::ui::shell::Workspace;
use gpui_kit::Context;
use serde_json::{json, Value};

#[derive(Default)]
pub struct AutoState {
    /// file change times per automation (Files triggers)
    pub stamps: std::collections::HashMap<String, std::collections::HashMap<String, u64>>,
    /// checks running now (a watch's Claude call): automation ids
    pub checking: std::collections::HashSet<String>,
    /// webhook deliveries already run (X-GitHub-Delivery), so a retry does not run twice
    pub hook_seen: Vec<String>,
    pub tick: u64,
    /// the start of today on this Mac (ms), kept by the 20 s tick (the views read it, never the clock)
    pub day0: u64,
    /// "Check now" results not to start runs: automation id → its found items, for the page
    pub peek: std::collections::HashMap<String, Result<Vec<Item>, String>>,
    /// when this Tern started; work begun before it was cut off by a quit or crash
    pub boot: u64,
    pub reconciled: bool,
    /// automations moved to the machine of their project (0.6.6), once each
    pub moved: std::collections::HashSet<String>,
    /// tasks "working" whose session was not busy at the last tick (dead at the next one)
    pub suspect: std::collections::HashMap<String, u32>,
    /// when Tern last looked at the Inbox's pull requests (ms)
    pub pr_seen: u64,
    /// CI fixes already pushed by themselves (item ids)
    pub pushed: std::collections::HashSet<String>,
}

/// An automation turned on, made or given a new trigger: a daily job waits for its next time (never runs at once
/// because today's time has passed); a watcher or an interval checks soon.
pub fn mark_on(a: &mut Automation) { a.last_check = if matches!(a.trigger, Trigger::Schedule { at: Some(_), .. }) { au::now() } else { 0 }; }

fn emit(tag: String, r: Result<Value, String>) { crate::core::remote::emit_db(tag, r) }
/// A watch check may take up to 3 of its intervals (at least 2 min, at most 15).
fn limit_for(t: &Trigger) -> u64 { match t { Trigger::Watch { every_min, .. } => ((*every_min).max(1) as u64 * 180).clamp(120, 900), _ => 300 } }

impl Workspace {
    fn auto_mut(&mut self, aid: &str) -> Option<&mut Automation> { self.saved.automations.iter_mut().find(|a| a.id == aid) }
    fn auto_run_mut(&mut self, aid: &str, rid: &str) -> Option<&mut Run> { self.auto_mut(aid).and_then(|a| a.runs.iter_mut().find(|r| r.id == rid)) }
    /// The project an automation works in, else the one shown. (0.10.0) Only a project open in Tern: a project tab the
    /// user closed is never opened again by a run (it came back at every run); such a run says it needs the project.
    fn auto_project(&mut self, a: &Automation) -> Option<String> {
        match a.project.as_ref().filter(|r| !r.is_empty()) {
            Some(root) => { let root = root.trim_end_matches('/'); self.saved.projects.iter().find(|p| p.root.trim_end_matches('/') == root).map(|p| p.id.clone()) }
            None => self.saved.active_id.clone(),
        }
    }
    /// Sessions an automation's runs started (theirs: their files do not trigger it again; free ones are reused).
    fn auto_sessions(&self, aid: &str) -> Vec<String> {
        let mut v: Vec<String> = self.saved.automations.iter().find(|a| a.id == aid).map(|a| a.runs.iter().filter_map(|r| r.session.clone()).collect()).unwrap_or_default();
        v.sort(); v.dedup(); v.retain(|s| self.sess(s).is_some()); v
    }

    /// Every 20 s: schedules and watches that are due, files that changed, waits that ran out.
    pub fn auto_tick(&mut self, cx: &mut Context<Self>) {
        // (0.9.5) runs asking the person through a channel they chose: their answer looked for there, about once a minute
        let asks: Vec<(String, String, String, String, Vec<String>, String)> = self.saved.automations.iter().filter(|a| !self.auto_elsewhere(a)).flat_map(|a| a.runs.iter().filter(|r| r.status == "waiting").filter_map(move |r| match a.steps.get(r.at) {
            Some(Step::AskMe { text, via: Some(v), tools }) if !v.trim().is_empty() && !tools.is_empty() && a.missing_consent().iter().all(|t| !tools.contains(t)) => Some((a.id.clone(), r.id.clone(), v.clone(), au::fill(text, &r.item, r.report.as_deref()), tools.clone(), a.project.clone().unwrap_or_default())),
            _ => None })).collect();
        for (aid, rid, v, q, tools, cwd) in asks {
            if !au::answer_look_due(&rid) { continue }
            let (p, tl, tag) = (au::answer_prompt(&v, &q, &au::ask_code(&rid)), au::Tools::Named(tools), format!("auto\u{1}answer\u{1}{aid}\u{1}{rid}"));
            std::thread::spawn(move || match au::claude_call(&p, None, &cwd, 300, &tl) {
                Ok((t, _)) => if let Some(go) = au::parse_answer(&t) { emit(tag, Ok(json!({ "go": go, "words": t.lines().nth(1).unwrap_or("").trim() }))); },
                Err(e) => emit(tag, Err(format!("Could not look for your answer in {v}: {e}"))),
            });
        }
        // the team's own upkeep (no Claude calls): what a quit left, tasks whose session died
        if !self.auto.reconciled { self.auto.reconciled = true; self.team_reconcile(cx); }
        let busy = |w: &Self, sid: &str| w.sess(sid).is_some_and(|s| matches!(s.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting));
        let idle: Vec<(String, String)> = self.saved.projects.iter().filter(|p| !self.team_elsewhere(&p.id)).flat_map(|p| p.team.iter()).filter(|t| t.status == "working").filter(|t| !busy(self, &t.to) && !self.checkpoint_pending(&t.to)).map(|t| (t.id.clone(), t.to.clone())).collect();
        // looks in a row: 2 (20–40 s), or 4 after the user's Stop (time to type a correction)
        let counts: std::collections::HashMap<String, u32> = idle.iter().map(|(id, _)| (id.clone(), self.auto.suspect.get(id).copied().unwrap_or(0) + 1)).collect();
        let dead: Vec<String> = idle.iter().filter(|(id, s)| counts[id] >= if self.chat.user_stopped.contains(s) { 4 } else { 2 }).map(|(_, s)| s.clone()).collect();
        self.auto.suspect = counts;
        for sid in dead { let why = if self.chat.user_stopped.contains(&sid) { "Stopped before it finished." } else { "Its session stopped working on it without finishing (it crashed, or its turn ended early)." }; self.team_task_died(&sid, why, cx); }
        self.pr_watch(false, cx);
        if std::env::var("TERN_NO_ENGINE").is_ok() && std::env::var("TERN_AUTOMATION_FAKE").is_err() { return }
        let now = au::now();
        let (hm, day0, wd) = local_now();
        self.auto.day0 = day0;
        // a "Wait for the report" with a time limit that ran out (also while paused or off)
        let all: Vec<Automation> = self.saved.automations.iter().filter(|a| !self.auto_elsewhere(a)).cloned().collect();
        for a in &all {
            let late: Vec<(String, usize)> = a.runs.iter().filter(|r| r.status == "waiting" && r.wait_since > 0).filter_map(|r| match a.steps.get(r.at) { Some(Step::WaitReport { minutes }) if *minutes > 0 && now.saturating_sub(r.wait_since) > *minutes as u64 * 60_000 => Some((r.id.clone(), *minutes as usize)), _ => None }).collect();
            for (rid, m) in late { self.auto_finish(&a.id, &rid, "failed", &format!("No report within {m} min"), cx); }
        }
        if self.center == crate::ui::shell::Center::Agents { cx.notify(); }
        if self.saved.automations_paused { self.persist(); return }
        let list: Vec<Automation> = self.saved.automations.iter().filter(|a| a.enabled && !self.auto_elsewhere(a)).cloned().collect();
        for a in list {
            match &a.trigger {
                Trigger::Schedule { .. } if crate::core::remote::serverauto::due_in(&a.trigger, a.last_check, now, &a.tz) => {
                    if let Some(x) = self.auto_mut(&a.id) { x.last_check = now; }
                    self.auto_start(&a.id, Item { id: format!("tick-{now}"), title: "Scheduled run".into(), ..Default::default() }, false, cx);
                }
                Trigger::Watch { prompt, model, tools, .. } if au::due(&a.trigger, a.last_check, now, hm, day0) && !self.auto.checking.contains(&a.id) => {
                    if let Some(x) = self.auto_mut(&a.id) { x.last_check = now; }
                    self.auto.checking.insert(a.id.clone());
                    let cwd = a.project.clone().unwrap_or_default(); let (p, m, aid, lim, tl) = (au::watch_prompt(prompt), model.clone(), a.id.clone(), limit_for(&a.trigger), au::Tools::Read(tools.clone()));
                    std::thread::spawn(move || { let r = au::claude_call(&p, m.as_deref(), &cwd, lim, &tl); emit(format!("auto\u{1}watch\u{1}{aid}"), r.map(|(t, c)| json!({"text": t, "cost": c}))); });
                }
                Trigger::Files { pattern } => {
                    let Some(root) = a.project.clone().filter(|r| !r.is_empty()) else { continue };
                    if !self.auto.checking.insert(a.id.clone()) { continue }
                    let (id, pat) = (a.id.clone(), pattern.clone());
                    std::thread::spawn(move || { let v: std::collections::HashMap<String, u64> = au::file_stamps(&root, &pat).into_iter().collect(); emit(format!("auto\u{1}files\u{1}{id}"), Ok(json!(v))); });
                }
                _ => {}
            }
        }
        self.persist();
    }
    /// A Files trigger's look at the folder came back: changed files (not its own sessions' edits) start a run.
    fn auto_files(&mut self, aid: &str, cur: std::collections::HashMap<String, u64>, cx: &mut Context<Self>) {
        self.auto.checking.remove(aid);
        let Some(a) = self.saved.automations.iter().find(|a| a.id == aid).cloned() else { return };
        if !a.enabled || self.saved.automations_paused { return }
        let now = au::now();
        {
            {
                {
                    let before = self.auto.stamps.insert(a.id.clone(), cur.clone());
                    if let Some(before) = before {
                        // files its own sessions changed do not start it again
                        let mut own: Vec<String> = self.auto_sessions(&a.id).iter().filter_map(|s| self.chat.team_touched.get(s).cloned()).flatten().collect();
                        let runs: Vec<&str> = a.runs.iter().take(10).map(|r| r.id.as_str()).collect();
                        own.extend(self.saved.projects.iter().flat_map(|p| p.team.iter()).filter(|t| t.run.as_deref().is_some_and(|r| runs.contains(&r))).flat_map(|t| t.files.clone()));
                        let changed: Vec<String> = cur.iter().filter(|(f, t)| before.get(*f) != Some(t)).map(|(f, _)| f.clone()).filter(|f| !own.iter().any(|o| o.ends_with(&format!("/{f}")) || o == f)).collect();
                        if !changed.is_empty() { self.auto_start(&a.id, Item { id: format!("files-{now}"), title: format!("{} file{} changed", changed.len(), if changed.len() == 1 { "" } else { "s" }), text: changed.join("\n"), url: String::new() }, false, cx); }
                    }
                }
            }
        }
    }

    /// Answers from background work (watch checks, Decide and Act steps, webhooks).
    pub fn on_auto(&mut self, parts: &[&str], r: Result<Value, String>, cx: &mut Context<Self>) {
        match parts {
            ["watch", aid] => {
                self.auto.checking.remove(*aid);
                match r {
                    Ok(v) => {
                        let cost = v["cost"].as_f64().unwrap_or(0.0);
                        // Claude could not look (no connector for it here, no access): said, not "found 0"
                        let items = match au::watch_items(v["text"].as_str().unwrap_or("")) { Ok(i) => i, Err(e) => { if let Some(x) = self.auto_mut(aid) { x.cost += cost; x.last_error = Some(e); x.last_found = None; } self.persist(); cx.notify(); return } };
                        let Some(a) = self.saved.automations.iter().find(|a| a.id == *aid).cloned() else { return };
                        if !a.enabled || self.saved.automations_paused { if let Some(x) = self.auto_mut(aid) { x.cost += cost; } self.persist(); cx.notify(); return }
                        let fresh: Vec<Item> = items.iter().filter(|i| !a.seen.contains(&i.id)).cloned().collect();
                        // the first check only notes what is there already (unless asked to work on it too)
                        let quiet = !a.primed && a.skip_existing;
                        // at most 5 runs a check; the rest wait for the next check (seen only once started)
                        let take: Vec<Item> = if quiet { fresh.clone() } else { fresh.iter().take(a.max_runs_per_check.unwrap_or(5).max(1) as usize).cloned().collect() };
                        if let Some(x) = self.auto_mut(aid) {
                            for i in &take { x.seen.push(i.id.clone()); } let n = x.seen.len(); if n > 2000 { x.seen.drain(..n - 2000); }
                            x.primed = true; x.cost += cost; x.last_found = Some((items.len() as u32, if quiet { 0 } else { fresh.len() as u32 })); x.last_error = None;
                        }
                        if !quiet { for i in take { self.auto_start(aid, i, false, cx); } }
                    }
                    Err(e) => { if let Some(a) = self.auto_mut(aid) { a.last_error = Some(e.chars().take(300).collect()); a.last_found = None; } }
                }
            }
            ["step", aid, rid, kind] => {
                let ok = r.is_ok(); let text = match &r { Ok(v) => v["text"].as_str().unwrap_or("").to_string(), Err(e) => e.clone() };
                let cost = r.as_ref().ok().and_then(|v| v["cost"].as_f64()).unwrap_or(0.0);
                if let Some(a) = self.auto_mut(aid) { a.cost += cost; }
                if let Some(run) = self.auto_run_mut(aid, rid) { run.cost += cost; }
                let at = self.auto_run_mut(aid, rid).map(|run| run.at).unwrap_or(0);
                let want = |s: &Step| matches!((*kind, s), ("filter", Step::Filter { .. }) | ("act", Step::Act { .. }));
                let live = self.saved.automations.iter().find(|a| a.id == *aid).is_some_and(|a| a.runs.iter().any(|r| r.id == *rid && r.status == "running" && a.steps.get(r.at).is_some_and(|s| want(s))));
                if !live { self.persist(); cx.notify(); return } // stopped, deleted or ended meanwhile: its answer is only costed
                match (*kind, ok) {
                    ("filter", true) if au::filter_yes(&text) => { self.auto_step_done(aid, rid, at, &format!("Decided yes: {}", first_line(&text))); self.auto_advance(aid, rid, cx); }
                    ("filter", true) => { self.auto_finish(aid, rid, "skipped", &format!("Decided no: {}", first_line(&text)), cx); }
                    ("act", true) => { self.auto_step_done(aid, rid, at, &format!("Done: {}", text.chars().take(600).collect::<String>())); self.auto_advance(aid, rid, cx); }
                    (_, _) => { if let Some(run) = self.auto_run_mut(aid, rid) { if let Some(s) = run.steps.get_mut(at) { *s = "failed".into(); } } self.auto_finish(aid, rid, "failed", &format!("Step failed: {text}"), cx); }
                }
            }
            // (0.9.7) "If it fails" done: what each of its steps did, in the run's log, and what it cost
            ["onfail", aid, rid] => {
                let (lines, cost) = match &r { Ok(v) => (v["lines"].as_array().map(|a| a.iter().filter_map(|l| l.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default(), v["cost"].as_f64().unwrap_or(0.0)), Err(e) => (vec![format!("If it fails: {e}")], 0.0) };
                if let Some(a) = self.auto_mut(aid) { a.cost += cost; }
                if let Some(run) = self.auto_run_mut(aid, rid) { run.cost += cost; run.log.extend(lines.into_iter().map(|l| l.chars().take(2000).collect::<String>())); }
                self.persist(); cx.notify();
            }
            // (0.9.5) Ask me through the person's channel: their clear yes / no read there, or why it could not ask or look
            ["answer", aid, rid] => {
                match r { Ok(v) => { if let Some(go) = v["go"].as_bool() { let still = self.saved.automations.iter().find(|a| a.id == *aid).is_some_and(|a| a.runs.iter().any(|x| x.id == *rid && x.status == "waiting")); if still { if let Some(x) = self.auto_run_mut(aid, rid) { x.log.push(format!("Your answer there: {}", v["words"].as_str().unwrap_or(""))); } self.auto_answer(aid, rid, go, cx); } } }
                    Err(e) => { if let Some(x) = self.auto_run_mut(aid, rid) { if !x.log.last().is_some_and(|l| l == &e) { x.log.push(e); } } self.persist(); cx.notify(); } }
            }
            ["files", aid] => {
                let cur: std::collections::HashMap<String, u64> = r.ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
                self.auto_files(aid, cur, cx);
            }
            ["peek", aid] => {
                self.auto.checking.remove(*aid);
                let res = r.and_then(|v| au::watch_items(v["text"].as_str().unwrap_or(""))).map_err(|e| e.chars().take(400).collect::<String>());
                if let (Ok(v), Some(x)) = (&res, self.auto_mut(aid)) { x.last_error = None; x.last_found = Some((v.len() as u32, v.iter().filter(|i| !x.seen.contains(&i.id)).count() as u32)); }
                if let (Err(e), Some(x)) = (&res, self.auto_mut(aid)) { x.last_error = Some(e.clone()); }
                self.auto.peek.insert(aid.to_string(), res);
            }
            ["hook", token] => {
                let v = r.ok().unwrap_or_default();
                let (head, body) = (v["head"].as_str().unwrap_or("").to_string(), v["body"].as_str().unwrap_or("").to_string());
                if self.saved.automations_paused { return }
                // (0.8.0) the token compared in constant time, and the automation's secret checked (a signature, or
                // X-Tern-Secret): any other program on this Mac cannot start a run
                let found: Vec<(String, String)> = self.saved.automations.iter().filter(|a| a.enabled).filter_map(|a| match &a.trigger { Trigger::Webhook { token: t, secret } if au::same(t.as_bytes(), token.as_bytes()) => Some((a.id.clone(), secret.clone())), _ => None }).collect();
                for (aid, secret) in found {
                    if secret.is_empty() { if let Some(x) = self.auto_mut(&aid) { x.last_error = Some("A call came in, but this webhook has no secret yet: open it and save it once (Tern makes one), then send it as X-Tern-Secret".into()); } continue }
                    match au::hook_ok(&secret, &head, body.as_bytes(), &mut self.auto.hook_seen) {
                        Ok(()) => { self.auto_start(&aid, au::hook_item(&body), false, cx); }
                        Err("delivered already") => {}
                        Err(e) => { if let Some(x) = self.auto_mut(&aid) { x.last_error = Some(format!("A call came in and was refused ({e}): send the secret as X-Tern-Secret, or sign it as GitHub does")); } }
                    }
                }
            }
            _ => {}
        }
        self.persist(); cx.notify();
    }

    /// After a quit, crash or restart: tasks and runs that were working when Tern closed end as interrupted (whoever
    /// asked is not woken; the Inbox says so); tasks still waiting are handed out; an Ask me keeps waiting.
    pub fn team_reconcile(&mut self, cx: &mut Context<Self>) {
        self.auto.reconciled = true;
        let boot = if self.auto.boot == 0 { au::now() } else { self.auto.boot };
        let busy = |w: &Self, sid: &str| w.sess(sid).is_some_and(|s| matches!(s.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting));
        let mut cut: Vec<(String, crate::core::team::TeamTask)> = vec![];
        // (a project whose team lives on another machine is left to it)
        for p in &self.saved.projects { if self.team_elsewhere(&p.id) { continue } for t in p.team.iter().filter(|t| t.status == "working" && t.created < boot) { if !busy(self, &t.to) { cut.push((p.id.clone(), t.clone())); } } }
        for p in self.saved.projects.iter_mut() { for t in p.team.iter_mut() { t.waiter = false; } }
        const WHY: &str = "Interrupted: Tern was closed while this was working. Send it again to redo it.";
        for (pid, t) in &cut {
            if let Some(x) = self.project_by_id_mut(pid).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.status = "failed".into(); x.done_at = Some(team::now()); x.report = Some(WHY.into()); }
            if t.run.is_none() { let title = self.sess(&t.to).map(|s| s.title.clone()).unwrap_or("A session".into());
                self.inbox_add(pid, InboxItem { id: format!("i{}", store::uid()), kind: "task".into(), title: format!("{title} · {}", t.title), summary: WHY.into(), sid: Some(t.to.clone()), task: Some(t.id.clone()), state: "new".into(), created: team::now(), failed: true, asked: t.brief.clone(), ..Default::default() }, cx); }
        }
        let queued = |rid: &str| self.saved.projects.iter().flat_map(|p| p.team.iter()).any(|t| t.run.as_deref() == Some(rid) && t.status == "sent");
        let runs: Vec<(String, String, bool)> = self.saved.automations.iter().filter(|a| !self.auto_elsewhere(a)).flat_map(|a| a.runs.iter().filter(|r| r.started < boot && (r.status == "running" || (r.status == "waiting" && !matches!(a.steps.get(r.at), Some(Step::AskMe { .. })) && !queued(&r.id)))).map(|r| (a.id.clone(), r.id.clone(), r.dry)).collect::<Vec<_>>()).collect();
        for (aid, rid, _) in runs { self.auto_finish(&aid, &rid, "failed", "Interrupted: Tern was closed while this ran. Run again with this item to redo it.", cx); }
        let held: Vec<(String, String)> = self.saved.projects.iter().filter(|p| !self.team_elsewhere(&p.id)).flat_map(|p| p.inbox.iter().filter(|i| i.hold.is_some()).map(|i| (p.id.clone(), i.id.clone()))).collect();
        for (pid, iid) in held { self.team_verify(&pid, &iid, cx); }
        let waiting: Vec<String> = self.saved.projects.iter().filter(|p| !self.team_elsewhere(&p.id)).flat_map(|p| p.team.iter().filter(|t| t.status == "sent").map(|t| t.to.clone())).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        for sid in waiting { if !busy(self, &sid) { self.team_deliver(&sid, cx); } }
        self.persist(); cx.notify();
    }
    /// Check now: a watcher's check once, its items shown on its page (no runs start, nothing is marked seen).
    pub fn auto_check_now(&mut self, aid: &str, cx: &mut Context<Self>) {
        let Some(a) = self.saved.automations.iter().find(|a| a.id == aid).cloned() else { return };
        if let Some(root) = self.auto_server(&a) { match self.auto_act(&root, aid, "check", json!({})) { Ok(_) => self.flash("Checking on the other machine: what it finds shows here in a moment", cx), Err(e) => self.flash(&e, cx) } return }
        let Trigger::Watch { prompt, model, tools, .. } = &a.trigger else { self.flash("Only watchers check an app", cx); return };
        if !self.auto.checking.insert(aid.to_string()) { return }
        let cwd = a.project.clone().unwrap_or_default(); let (p, m, id, lim, tl) = (au::watch_prompt(prompt), model.clone(), aid.to_string(), limit_for(&a.trigger), au::Tools::Read(tools.clone()));
        std::thread::spawn(move || { let r = au::claude_call(&p, m.as_deref(), &cwd, lim, &tl); emit(format!("auto\u{1}peek\u{1}{id}"), r.map(|(t, c)| json!({"text": t, "cost": c}))); });
        cx.notify();
    }
    /// Delete an automation: its runs stop (their sessions' tasks too) and its questions go.
    /// An automation of a project on a machine that runs them itself (0.6.6): that project's root here (tern://…).
    pub fn auto_server(&self, a: &Automation) -> Option<String> {
        let root = a.project.clone().filter(|r| crate::core::remote::is_remote(r))?;
        let (id, _) = crate::core::remote::split(&root)?;
        crate::core::remote::link(id).ok().filter(|l| l.has("server_auto")).map(|_| root)
    }
    /// Its project is on another machine that runs (or may run: not connected yet) its automations: this window's
    /// engine leaves it alone.
    pub fn auto_elsewhere(&self, a: &Automation) -> bool {
        let Some(root) = a.project.clone().filter(|r| crate::core::remote::is_remote(r)) else { return false };
        let Some((id, _)) = crate::core::remote::split(&root) else { return false };
        match crate::core::remote::link(id) { Ok(l) => !l.state().online() || l.has("server_auto"), Err(_) => true }
    }
    fn auto_act(&self, root: &str, aid: &str, op: &str, extra: Value) -> Result<String, String> {
        let mut args = json!({ "root": root, "id": aid, "op": op }); if let (Some(o), Some(e)) = (args.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
        crate::core::remote::call(root, "auto_act", args).map(|v| v.as_str().unwrap_or("").to_string())
    }
    /// Pause all / run again: this window's automations, those of every project on a machine that runs them, and
    /// (0.10.0) every automation of This Mac's engine and of the machines this person owns (Agents v2): one switch,
    /// one meaning. Once done, a message says where it paused and which machines it could not reach.
    pub fn auto_pause_all(&mut self, paused: bool, cx: &mut Context<Self>) {
        self.saved.automations_paused = paused; self.persist();
        let roots: Vec<String> = self.saved.automations.iter().filter_map(|a| self.auto_server(a)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        // the machines with automations of their own: the ones read last, and This Mac's engine when it is on
        let mut ids: Vec<String> = self.agents.machines.iter().filter(|(_, m)| !m.member).map(|(i, _)| i.clone()).collect();
        if !self.saved.settings.engine_off { if let Some(e) = crate::core::remote::localengine::id() { if !ids.contains(&e) { ids.push(e); } } }
        ids.sort();
        let named: Vec<(String, String)> = ids.into_iter().map(|i| { let n = self.machine_name(&crate::core::remote::join(&i, "/")); (i, n) }).collect();
        for (i, _) in &named { if let Some(m) = self.agents.machines.get_mut(i) { m.paused = paused; } }
        cx.spawn(async move |w, cx| {
            let (done, missed) = cx.background_executor().spawn(async move {
                for r in roots { let host = crate::core::remote::split(&r).map(|x| x.1.to_string()).unwrap_or_default(); let _ = crate::core::remote::call(&r, "auto_act", json!({ "root": host, "id": "", "op": "pause", "paused": paused })); }
                let (mut done, mut missed) = (vec![], vec![]);
                for (i, n) in named {
                    let up = crate::core::remote::link(&i).ok().is_some_and(|l| l.state().online() && l.has("agents2"));
                    if up && crate::core::remote::call(&crate::core::remote::join(&i, "/"), "auto2_pause", json!({ "on": paused })).is_ok() { done.push(n) } else { missed.push(n) }
                }
                (done, missed)
            }).await;
            let _ = w.update(cx, |w, cx| {
                let msg = pause_all_words(paused, &done, &missed);
                w.flash(&msg, cx); w.agents2_tick(cx);
            });
        }).detach();
        cx.notify();
    }
    /// On or off (an automation of a server project: there).
    pub fn auto_set_on(&mut self, aid: &str, on: bool, cx: &mut Context<Self>) {
        // (0.9.5) its actions need the person's one consent first (the Allow card on its page)
        if on { if let Some(why) = self.saved.automations.iter().find(|x| x.id == aid).and_then(au::consent_needed) { self.flash(&why, cx); return } }
        if let Some(root) = self.saved.automations.iter().find(|x| x.id == aid).and_then(|a| self.auto_server(a)) { if let Err(e) = self.auto_act(&root, aid, if on { "on" } else { "off" }, json!({})) { self.flash(&e, cx); return } }
        if let Some(x) = self.saved.automations.iter_mut().find(|x| x.id == aid) { let was = x.enabled; x.enabled = on; if on && !was { mark_on(x); } }
        self.persist(); cx.notify();
    }
    /// (0.9.5) The person's Allow: Tern may do this automation's actions for them, every time; then it is turned on.
    pub fn auto_allow(&mut self, aid: &str, cx: &mut Context<Self>) {
        if let Some(root) = self.saved.automations.iter().find(|x| x.id == aid).and_then(|a| self.auto_server(a)) { if let Err(e) = self.auto_act(&root, aid, "consent", json!({})) { self.flash(&e, cx); return } }
        if let Some(x) = self.saved.automations.iter_mut().find(|x| x.id == aid) { x.give_consent(); }
        self.auto_set_on(aid, true, cx);
    }
    /// The machine's automations of a project, shown here as they are there; the ones this window had for that project
    /// from before 0.6.6 move there once (they run there from then on).
    pub fn apply_server_autos(&mut self, root: &str, st: crate::core::remote::serverauto::AutoState, cx: &mut Context<Self>) {
        let host_root = crate::core::remote::split(root).map(|x| x.1.to_string()).unwrap_or_default();
        // only one that was never on the machine moves there (one the machine has deleted stays deleted); one the
        // machine does not take stays here, with why
        let old: Vec<Automation> = self.saved.automations.iter().filter(|a| a.project.as_deref() == Some(root) && !a.machine && !st.automations.iter().any(|x| x.id == a.id)).cloned().collect();
        let mut kept: Vec<Automation> = vec![]; let mut moving: Vec<Automation> = vec![];
        for a in old {
            if !self.auto.moved.insert(a.id.clone()) { kept.push(a); continue }
            let mut b = a.clone(); b.project = Some(host_root.clone()); b.runs.retain(|r| r.status != "running" && r.status != "waiting"); if b.tz.is_empty() { b.tz = crate::core::remote::serverauto::here_zone(); }
            match crate::core::remote::call(root, "auto_save", json!({ "root": host_root, "automation": b })) {
                Ok(_) => moving.push(a),
                Err(e) => { let mut k = a; k.last_error = Some(format!("Not moved to the other machine: {e}. Fix it and save it again.")); kept.push(k); }
            }
        }
        if !moving.is_empty() { self.flash(&format!("{} automation{} of this project now run{} on the other machine (also with your laptop closed)", moving.len(), if moving.len() == 1 { "" } else { "s" }, if moving.len() == 1 { "s" } else { "" }), cx); return }
        let mut mine: Vec<Automation> = st.automations.into_iter().map(|mut a| { a.project = Some(root.to_string()); a }).collect();
        mine.extend(kept);
        let before: Vec<Automation> = self.saved.automations.iter().filter(|a| a.project.as_deref() == Some(root)).cloned().collect();
        if before != mine { self.saved.automations.retain(|a| a.project.as_deref() != Some(root)); self.saved.automations.extend(mine); cx.notify(); }
    }
    pub fn auto_delete(&mut self, aid: &str, cx: &mut Context<Self>) {
        if let Some(root) = self.saved.automations.iter().find(|x| x.id == aid).and_then(|a| self.auto_server(a)) {
            if let Err(e) = self.auto_act(&root, aid, "delete", json!({})) { self.flash(&e, cx); return }
            self.saved.automations.retain(|x| x.id != aid);
            if self.agents.page == crate::ui::agents::Page::Automation(aid.to_string()) { self.agents.page = crate::ui::agents::Page::Overview; }
            self.persist(); cx.notify(); return
        }
        let live: Vec<String> = self.saved.automations.iter().find(|x| x.id == aid).map(|x| x.runs.iter().filter(|r| r.status == "running" || r.status == "waiting").map(|r| r.id.clone()).collect()).unwrap_or_default();
        for r in live { self.auto_finish(aid, &r, "stopped", "Its automation was deleted", cx); }
        for p in self.saved.projects.iter_mut() { for i in p.inbox.iter_mut().filter(|i| i.automation.as_deref() == Some(aid) && i.kind == "ask") { i.state = "dismissed".into(); } }
        self.saved.automations.retain(|x| x.id != aid); self.auto.peek.remove(aid);
        if self.agents.page == crate::ui::agents::Page::Automation(aid.to_string()) { self.agents.page = crate::ui::agents::Page::Overview; }
        self.persist(); cx.notify();
    }
    /// A session closed: its open tasks fail, whoever handed them hears it, runs waiting on them end.
    pub fn team_task_gone(&mut self, sid: &str, why: &str, cx: &mut Context<Self>) { self.team_cancel(sid, None, why, cx); }
    /// A run starts for one item (Run now, Test, a trigger, a webhook…). `dry`: a test run.
    pub fn auto_start(&mut self, aid: &str, item: Item, dry: bool, cx: &mut Context<Self>) -> Option<String> {
        let a = self.saved.automations.iter().find(|a| a.id == aid)?.clone();
        // a server project's automation runs there
        if let Some(root) = self.auto_server(&a) { return match self.auto_act(&root, aid, if dry { "test" } else { "run" }, json!({ "item": item })) { Ok(r) => Some(r), Err(e) => { self.flash(&e, cx); None } } }
        let rid = format!("r{}", store::uid());
        let run = Run { id: rid.clone(), started: au::now(), item, steps: vec!["pending".into(); a.steps.len()], status: "running".into(), dry, ..Default::default() };
        if let Some(x) = self.auto_mut(aid) { x.runs.insert(0, run); x.runs.truncate(30); }
        self.auto_advance(aid, &rid, cx);
        Some(rid)
    }
    /// Run again from a step: a new run with the same item (and session and report so far), the steps before it as
    /// they were, going on from that step. A test run stays a test.
    pub fn auto_rerun_from(&mut self, aid: &str, rid: &str, step: usize, cx: &mut Context<Self>) -> Result<String, String> {
        let a = self.saved.automations.iter().find(|a| a.id == aid).cloned().ok_or("No such automation")?;
        if let Some(root) = self.auto_server(&a) { let n = self.auto_act(&root, aid, "run_from", json!({ "run": rid, "step": step + 1 }))?; self.agents.sel_run = Some(n.clone()); cx.notify(); return Ok(n) }
        let old = a.runs.iter().find(|r| r.id == rid).cloned().ok_or("No such run")?;
        if old.status == "running" || old.status == "waiting" { return Err("That run is still going: stop it first".into()) }
        if step >= a.steps.len() { return Err(format!("It has {} steps (1 to {})", a.steps.len(), a.steps.len())) }
        let nid = format!("r{}", store::uid());
        let mut steps: Vec<String> = (0..a.steps.len()).map(|i| if i < step { old.steps.get(i).cloned().unwrap_or("done".into()) } else { "pending".into() }).collect();
        for s in steps.iter_mut().take(step) { if s != "done" { *s = "done".into(); } }
        let mut notes: Vec<String> = old.notes.iter().take(step).cloned().collect(); notes.resize(step, String::new());
        let run = Run { id: nid.clone(), started: au::now(), item: old.item.clone(), steps, status: "running".into(), dry: old.dry, session: old.session.clone(), report: old.report.clone(), at: step, notes, log: vec![format!("Again from step {} (run {rid})", step + 1)], ..Default::default() };
        if let Some(x) = self.auto_mut(aid) { x.runs.insert(0, run); x.runs.truncate(30); }
        self.agents.sel_run = Some(nid.clone());
        self.auto_advance(aid, &nid, cx);
        self.persist(); cx.notify();
        Ok(nid)
    }
    fn auto_step_done(&mut self, aid: &str, rid: &str, at: usize, note: &str) {
        if let Some(run) = self.auto_run_mut(aid, rid) { if let Some(s) = run.steps.get_mut(at) { *s = "done".into(); } if !note.is_empty() { run.log.push(note.chars().take(800).collect()); if run.notes.len() <= at { run.notes.resize(at + 1, String::new()); } run.notes[at] = note.chars().take(4000).collect(); } run.at = at + 1; run.status = "running".into(); run.wait_since = 0; }
    }
    /// Go through the steps from where the run is, until one has to wait (Claude working, a report, the user).
    pub fn auto_advance(&mut self, aid: &str, rid: &str, cx: &mut Context<Self>) {
        for _ in 0..32 {
            let Some(a) = self.saved.automations.iter().find(|a| a.id == aid).cloned() else { return };
            let Some(run) = a.runs.iter().find(|r| r.id == rid).cloned() else { return };
            if run.status != "running" { return }
            let at = run.at;
            let Some(step) = a.steps.get(at).cloned() else {
                let open = self.saved.projects.iter().flat_map(|p| p.team.iter()).any(|t| t.run.as_deref() == Some(rid) && (t.status == "sent" || t.status == "working"));
                if open && !run.dry { if let Some(r) = self.auto_run_mut(aid, rid) { r.status = "waiting".into(); r.log.push("Waiting for its session's report".into()); } self.persist(); cx.notify(); return }
                let done = run.report.clone().unwrap_or_else(|| run.log.last().cloned().unwrap_or_default()); self.auto_finish(aid, rid, "done", &done, cx); return };
            let uses_report = match &step { Step::Act { prompt, .. } | Step::Filter { prompt, .. } => prompt.contains("{{report}}"), Step::Send { text } | Step::Notify { text } | Step::AskMe { text, .. } => text.contains("{{report}}"), _ => false };
            if uses_report && !run.dry && self.saved.projects.iter().flat_map(|p| p.team.iter()).any(|t| t.run.as_deref() == Some(rid) && (t.status == "sent" || t.status == "working")) {
                // it needs the report: wait for it here, as a Wait step would
                if let Some(r) = self.auto_run_mut(aid, rid) { r.status = "waiting".into(); r.log.push(format!("Waiting for the report before \"{}\"", step.label())); }
                self.persist(); cx.notify(); return
            }
            if let Some(r) = self.auto_run_mut(aid, rid) { if let Some(s) = r.steps.get_mut(at) { *s = "running".into(); } }
            let pid = self.auto_project(&a);
            if pid.is_none() && !run.dry {
                let name = a.project.as_deref().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
                self.auto_finish(aid, rid, "failed", &closed_words(&name), cx); return
            }
            let cwd = pid.as_ref().and_then(|p| self.saved.projects.iter().find(|x| &x.id == p)).map(|p| p.root.clone()).unwrap_or_default();
            let report = run.report.clone();
            // a test run: says what it would do, changes nothing (deciding stays real: it only reads)
            if run.dry && !matches!(step, Step::Filter { .. }) {
                let would = match &step {
                    Step::Session { title, model, .. } => format!("Would start the session \"{}\"{}", if title.is_empty() { a.name.clone() } else { title.clone() }, model.as_ref().map(|m| format!(" ({m})")).unwrap_or_default()),
                    Step::Send { text } => format!("Would hand it this task:\n{}", au::fill(text, &run.item, report.as_deref())),
                    Step::WaitReport { .. } => "Would wait for its report".to_string(),
                    Step::AskMe { text, via, .. } => format!("Would ask you{}: {}", via.as_ref().map(|v| format!(" (through {v})")).unwrap_or_default(), au::fill(text, &run.item, report.as_deref())),
                    Step::Act { prompt, .. } => format!("Would do: {}", au::fill(prompt, &run.item, report.as_deref())),
                    Step::Notify { text } => format!("Would notify: {}", au::fill(text, &run.item, report.as_deref())),
                    Step::RunTask { task } => format!("Would run the task {task}"),
                    Step::Filter { .. } => String::new(),
                };
                self.auto_step_done(aid, rid, at, &would);
                continue
            }
            match step {
                Step::Filter { prompt, model } => { let (p, aid2, rid2) = (au::filter_prompt(&prompt, &run.item), aid.to_string(), rid.to_string());
                    std::thread::spawn(move || { let r = au::claude_call(&p, model.as_deref(), &cwd, 300, &au::Tools::None); emit(format!("auto\u{1}step\u{1}{aid2}\u{1}{rid2}\u{1}filter"), r.map(|(t, c)| json!({"text": t, "cost": c}))); }); return }
                Step::Act { prompt, model, tools } => {
                    // (0.9.5) only what the person allowed (their one consent) is done for them
                    let miss: Vec<String> = a.missing_consent().into_iter().filter(|t| tools.contains(t)).collect();
                    if !miss.is_empty() { self.auto_finish(aid, rid, "failed", &format!("Not done: you have not allowed this automation to use {} yet. Open it in Agents and tap Allow.", miss.iter().map(|t| au::tool_words(t)).collect::<Vec<_>>().join(", ")), cx); return }
                    let p = format!("{}{}{}", au::fill(&prompt, &run.item, report.as_deref()), if prompt.contains("{{item") { String::new() } else { format!("\n\n{}", au::card_block(&run.item)) }, report.as_ref().map(|r| format!("\n\nThe session's report:\n<report>\n{r}\n</report>")).unwrap_or_default());
                    let (aid2, rid2, tl) = (aid.to_string(), rid.to_string(), au::Tools::Named(tools.clone()));
                    std::thread::spawn(move || { let r = au::claude_call(&p, model.as_deref(), &cwd, 600, &tl); emit(format!("auto\u{1}step\u{1}{aid2}\u{1}{rid2}\u{1}act"), r.map(|(t, c)| json!({"text": t, "cost": c}))); }); return }
                Step::Session { title, model, effort, mode, worktree, reuse } => {
                    // (0.8.0) one saved before this rule: refused when it starts, and said
                    if mode.as_deref() == Some("bypassPermissions") { self.auto_finish(aid, rid, "failed", "A session an automation starts cannot skip permissions (bypassPermissions): change its mode to ask, accept edits or plan", cx); return }
                    let Some(pid) = pid.clone() else { self.auto_finish(aid, rid, "failed", "No project to work in: set the automation's project", cx); return };
                    let name = if title.is_empty() { a.name.chars().take(30).collect::<String>() } else { title.clone() };
                    // never more than 3 sessions of one automation: a free one of its own is used again
                    let own_free = self.auto_sessions(aid).into_iter().filter(|s| self.sess(s).is_some_and(|x| !matches!(x.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting))).collect::<Vec<_>>();
                    let own = self.auto_sessions(aid);
                    let exact = self.project_by_id(&pid).and_then(|p| p.sessions.iter().find(|s| s.title.eq_ignore_ascii_case(&name)).map(|s| s.id.clone()));
                    let sid = if reuse { exact } else if own.len() >= a.max_sessions.unwrap_or(3).max(1) as usize { own_free.first().cloned().or_else(|| own.iter().min_by_key(|s| self.project_by_id(&pid).map(|p| p.team.iter().filter(|t| &t.to == *s && t.status == "sent").count()).unwrap_or(0)).cloned()) } else { None };
                    let sid = match sid { Some(s) => Ok(s), None => self.team_new_session(&pid, &name, model, effort, mode, worktree, cx).inspect(|s| { if let Some(x) = self.sess_mut(s) { x.role = Some("automation".into()); } }) };
                    match sid { Ok(s) => { if let Some(r) = self.auto_run_mut(aid, rid) { r.session = Some(s.clone()); } let t = self.sess(&s).map(|x| x.title.clone()).unwrap_or_default(); self.auto_step_done(aid, rid, at, &format!("Session: {t}")); }
                        Err(e) => { self.auto_finish(aid, rid, "failed", &e, cx); return } }
                }
                Step::Send { text } => {
                    let Some(pid) = pid.clone() else { self.auto_finish(aid, rid, "failed", "No project to work in", cx); return };
                    let sid = match run.session.clone() { Some(s) => s, None => match self.team_new_session(&pid, &a.name, None, None, None, false, cx) { Ok(s) => { if let Some(r) = self.auto_run_mut(aid, rid) { r.session = Some(s.clone()); } s } Err(e) => { self.auto_finish(aid, rid, "failed", &e, cx); return } } };
                    let brief = au::fill(&text, &run.item, report.as_deref());
                    match self.team_send(&pid, None, &sid, &format!("{} · {}", a.name, if run.item.title.is_empty() { "task".into() } else { run.item.title.clone() }), &brief, Some(rid.to_string()), cx) {
                        Ok(t) => self.auto_step_done(aid, rid, at, &format!("Handed over as task {}", t.id)), Err(e) => { self.auto_finish(aid, rid, "failed", &e, cx); return } }
                }
                Step::WaitReport { .. } => {
                    // the report may be in already (a quick session)
                    let has_task = self.saved.projects.iter().flat_map(|p| p.team.iter()).any(|t| t.run.as_deref() == Some(rid));
                    let done = self.saved.projects.iter().flat_map(|p| p.team.iter()).find(|t| t.run.as_deref() == Some(rid) && (t.status == "done" || t.status == "failed")).cloned();
                    if !has_task { self.auto_step_done(aid, rid, at, "Nothing to wait for"); continue }
                    match done { Some(t) => { if let Some(r) = self.auto_run_mut(aid, rid) { r.report = t.report.clone(); } self.auto_step_done(aid, rid, at, "Report in"); }
                        None => { if let Some(r) = self.auto_run_mut(aid, rid) { if let Some(s) = r.steps.get_mut(at) { *s = "waiting".into(); } r.status = "waiting".into(); r.wait_since = au::now(); } self.persist(); cx.notify(); return } }
                }
                Step::AskMe { text, via, tools } => {
                    let q = au::fill(&text, &run.item, report.as_deref());
                    // (0.9.5) also asked where the person chose (any app or file): a tap in Tern still answers it
                    if let Some(v) = via.clone().filter(|v| !v.trim().is_empty() && !tools.is_empty()) {
                        let miss: Vec<String> = a.missing_consent().into_iter().filter(|t| tools.contains(t)).collect();
                        let tag = format!("auto\u{1}answer\u{1}{aid}\u{1}{rid}");
                        if !miss.is_empty() { emit(tag, Err(format!("Not asked through {v}: you have not allowed {} yet (answer here in Tern, or tap Allow on the automation)", miss.iter().map(|t| au::tool_words(t)).collect::<Vec<_>>().join(", ")))); }
                        else { let (p, tl, cwd) = (au::ask_via_prompt(&v, &q, &au::ask_code(rid)), au::Tools::Named(tools.clone()), cwd.clone());
                            std::thread::spawn(move || { if let Err(e) = au::claude_call(&p, None, &cwd, 300, &tl) { emit(tag, Err(format!("Could not ask you through {v}: {e}"))); } }); }
                    }
                    if let Some(r) = self.auto_run_mut(aid, rid) { if let Some(s) = r.steps.get_mut(at) { *s = "waiting".into(); } r.status = "waiting".into(); r.wait_since = au::now(); r.log.push(format!("Asking you: {q}")); }
                    if let Some(pid) = pid { self.inbox_add(&pid, InboxItem { id: format!("i{}", store::uid()), kind: "ask".into(), title: format!("{} asks you", a.name), summary: format!("{q}\n\n{}", au::fill("{{item}}", &run.item, None)), sid: run.session.clone(), task: Some(rid.to_string()), automation: Some(aid.to_string()), state: "new".into(), created: team::now(), ..Default::default() }, cx); }
                    crate::core::files::notify(&format!("{} needs you", a.name), &q.chars().take(200).collect::<String>());
                    cx.notify(); return
                }
                Step::Notify { text } => { crate::core::files::notify(&a.name, &au::fill(&text, &run.item, report.as_deref()).chars().take(240).collect::<String>()); self.auto_step_done(aid, rid, at, "Notified"); }
                Step::RunTask { task } => {
                    let Some(pid) = pid.clone() else { self.auto_finish(aid, rid, "failed", "No project", cx); return };
                    let shown = self.saved.active_id.clone(); let (term_was, show_was) = (self.active_term.clone(), self.show_term);
                    if shown.as_deref() != Some(pid.as_str()) { self.switch_project(&pid); }
                    let t = self.run_tasks().into_iter().find(|t| t.id == task || t.title.eq_ignore_ascii_case(&task));
                    let started = t.map(|t| { let title = t.title.clone(); self.run_task(t, None, cx); title });
                    if let Some(s) = shown.filter(|s| s != &pid) { self.switch_project(&s); self.active_term = term_was; self.show_term = show_was; }
                    match started { Some(title) => { self.auto_step_done(aid, rid, at, &format!("Started {title} (in the terminal; the run does not wait for it)")); }
                        None => { self.auto_finish(aid, rid, "failed", &format!("No Run task \"{task}\""), cx); return } }
                }
            }
        }
    }
    /// The report an automation waited for came in (or the session stopped).
    pub fn auto_report(&mut self, rid: &str, report: &str, failed: bool, cx: &mut Context<Self>) {
        let Some(aid) = self.saved.automations.iter().find(|a| a.runs.iter().any(|r| r.id == rid)).map(|a| a.id.clone()) else { return };
        if let Some(r) = self.auto_run_mut(&aid, rid) { r.report = Some(report.to_string()); }
        if failed { self.auto_finish(&aid, rid, "failed", "The session stopped with an error", cx); return }
        let Some(a) = self.saved.automations.iter().find(|a| a.id == aid).cloned() else { return };
        let Some(run) = a.runs.iter().find(|r| r.id == rid) else { return };
        if run.status == "waiting" && (matches!(a.steps.get(run.at), Some(Step::WaitReport { .. })) || run.at >= a.steps.len()) { let at = run.at; self.auto_step_done(&aid, rid, at, "Report in"); self.auto_advance(&aid, rid, cx); }
        else if run.status == "waiting" && !matches!(a.steps.get(run.at), Some(Step::AskMe { .. })) { if let Some(r) = self.auto_run_mut(&aid, rid) { r.status = "running".into(); r.log.push("Report in".into()); } self.auto_advance(&aid, rid, cx); }
    }
    /// The user (or Claude for them) answered an Ask me step: Go on / Stop.
    pub fn auto_answer(&mut self, aid: &str, rid: &str, go: bool, cx: &mut Context<Self>) {
        if let Some(root) = self.saved.automations.iter().find(|x| x.id == aid).and_then(|a| self.auto_server(a)) { match self.auto_act(&root, aid, "answer", json!({ "run": rid, "go": go })) { Ok(m) => self.flash(&m, cx), Err(e) => self.flash(&e, cx) } return }
        let asking = self.saved.automations.iter().find(|a| a.id == aid).is_some_and(|a| a.runs.iter().any(|r| r.id == rid && r.status == "waiting" && matches!(a.steps.get(r.at), Some(Step::AskMe { .. }))));
        if !asking { for p in self.saved.projects.iter_mut() { for i in p.inbox.iter_mut().filter(|i| i.kind == "ask" && i.task.as_deref() == Some(rid)) { i.state = "dismissed".into(); } } self.flash("That question is not waiting any more", cx); return }
        let at = self.auto_run_mut(aid, rid).map(|r| r.at).unwrap_or(0);
        for p in self.saved.projects.iter_mut() { for i in p.inbox.iter_mut().filter(|i| i.kind == "ask" && i.task.as_deref() == Some(rid)) { i.state = if go { "approved".into() } else { "dismissed".into() }; } }
        if go { if let Some(r) = self.auto_run_mut(aid, rid) { r.status = "running".into(); } self.auto_step_done(aid, rid, at, "You said go on"); self.auto_advance(aid, rid, cx); }
        else { self.auto_finish(aid, rid, "stopped", "You stopped it", cx); }
    }
    pub fn auto_stop(&mut self, aid: &str, rid: &str, cx: &mut Context<Self>) {
        if let Some(root) = self.saved.automations.iter().find(|x| x.id == aid).and_then(|a| self.auto_server(a)) { if let Err(e) = self.auto_act(&root, aid, "stop", json!({ "run": rid })) { self.flash(&e, cx); } return }
        self.auto_finish(aid, rid, "stopped", "Stopped", cx);
    }
    pub fn auto_finish(&mut self, aid: &str, rid: &str, status: &str, note: &str, cx: &mut Context<Self>) {
        let Some(a) = self.saved.automations.iter().find(|a| a.id == aid).cloned() else { return };
        if !a.runs.iter().any(|r| r.id == rid && (r.status == "running" || r.status == "waiting")) { return } // ended already
        if status != "done" {
            let open: Vec<(String, crate::core::team::TeamTask)> = self.saved.projects.iter().flat_map(|p| p.team.iter().filter(|t| t.run.as_deref() == Some(rid) && (t.status == "sent" || t.status == "working")).map(|t| (p.id.clone(), t.clone()))).collect();
            for (pid, t) in open {
                if let Some(x) = self.project_by_id_mut(&pid).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.status = "cancelled".into(); x.done_at = Some(team::now()); x.report = Some(note.to_string()); }
                if t.status == "working" { self.stop(&t.to, cx); }
            }
        }
        if let Some(r) = self.auto_run_mut(aid, rid) {
            r.status = status.into(); r.ended = Some(au::now()); if !note.is_empty() { r.log.push(note.chars().take(2000).collect()); }
            // the step it ended at says why (a failure, a limit, a stop)
            if status != "done" && !note.is_empty() && r.at < r.steps.len() { let at = r.at; if r.notes.len() <= at { r.notes.resize(at + 1, String::new()); } r.notes[at] = note.chars().take(4000).collect(); }
            for s in r.steps.iter_mut() { if s == "running" || s == "waiting" { *s = if status == "done" { "done".into() } else { "failed".into() }; } else if s == "pending" && status != "done" { *s = "skipped".into(); } }
        }
        for p in self.saved.projects.iter_mut() { for i in p.inbox.iter_mut().filter(|i| i.kind == "ask" && i.task.as_deref() == Some(rid) && (i.state == "new" || i.state == "seen")) { i.state = "dismissed".into(); } }
        let run = self.saved.automations.iter().find(|a| a.id == aid).and_then(|a| a.runs.iter().find(|r| r.id == rid)).cloned();
        // (0.9.7) "If it fails": its steps, once, on their own (a test run only decides; it never does them)
        if let Some(run) = run.as_ref().filter(|r| status == "failed" && !r.dry && !a.on_fail.is_empty()) {
            let cwd = a.project.clone().unwrap_or_default();
            let (a2, item, why, tag) = (a.clone(), run.item.clone(), note.to_string(), format!("auto\u{1}onfail\u{1}{aid}\u{1}{rid}"));
            std::thread::spawn(move || {
                let cost = std::cell::Cell::new(0.0);
                let lines = au::run_on_fail(&a2, &item, &why, &|p, m, t| au::claude_call(p, m, &cwd, 600, t).map(|(x, c)| { cost.set(cost.get() + c); x }), &|t| crate::core::files::notify(&a2.name, t));
                emit(tag, Ok(json!({"lines": lines, "cost": cost.get()})));
            });
        }
        // finished work goes to the Inbox, with the project's checks (runs that decided "no", and test runs, stay in the history)
        if let (Some(run), "done" | "failed") = (run, status) {
            if run.dry { self.persist(); cx.notify(); return }
            if let Some(pid) = self.auto_project(&a) {
                let summary = run.report.clone().unwrap_or_else(|| run.log.join("\n"));
                let asked = a.steps.iter().find_map(|s| if let Step::Send { text } = s { Some(au::fill(text, &run.item, None)) } else { None }).unwrap_or_else(|| au::fill("{{item}}", &run.item, None));
                let item = InboxItem { pr: None, hold: None, pr_ci: String::new(), pr_note: String::new(), id: format!("i{}", store::uid()), kind: "run".into(), title: format!("{} · {}", a.name, if run.item.title.is_empty() { "run".into() } else { run.item.title.clone() }), summary: summary.chars().take(6000).collect(), sid: run.session.clone(), task: None, automation: Some(aid.to_string()),
                    files: { let mut f: Vec<String> = self.saved.projects.iter().flat_map(|p| p.team.iter()).filter(|t| t.run.as_deref() == Some(rid)).flat_map(|t| t.files.clone()).collect(); for x in run.session.as_ref().and_then(|s| self.chat.team_touched.get(s).cloned()).unwrap_or_default() { if !f.contains(&x) { f.push(x); } } f }, checks: vec![], state: "new".into(), created: team::now(), failed: status == "failed", asked };
                let iid = item.id.clone(); let has_session = run.session.is_some(); let changed = !item.files.is_empty();
                if has_session || status == "failed" { self.inbox_add(&pid, item, cx); }
                if has_session && changed && status == "done" { self.inbox_run_checks(&pid, &iid, cx); }
            }
        }
        self.persist(); cx.notify();
    }
    /// A session finished a turn: automations started by "When … finishes" (never by a session one of their own runs started).
    pub fn auto_session_done(&mut self, pid: &str, sid: &str, cx: &mut Context<Self>) {
        if self.saved.automations_paused { return }
        let Some(root) = self.saved.projects.iter().find(|p| p.id == pid).map(|p| p.root.clone()) else { return };
        let Some(s) = self.sess(sid).cloned() else { return };
        let ids: Vec<String> = self.saved.automations.iter().filter(|a| a.enabled && !self.auto_elsewhere(a) && a.project.as_deref().is_none_or(|r| r.trim_end_matches('/') == root))
            .filter(|a| matches!(&a.trigger, Trigger::SessionDone { session } if session.is_empty() || session.eq_ignore_ascii_case(&s.title) || session == sid))
            .filter(|a| !a.runs.iter().any(|r| r.session.as_deref() == Some(sid))).map(|a| a.id.clone()).collect();
        for aid in ids { self.auto_start(&aid, Item { id: format!("{sid}-{}", s.convo.turns), title: format!("{} finished", s.title), text: team::last_answer(&s.convo.msgs), url: String::new() }, false, cx); }
    }

    /// Save an automation (new or changed); returns its id.
    pub fn auto_save(&mut self, mut a: Automation, cx: &mut Context<Self>) -> String {
        if a.id.is_empty() { a.id = format!("au{}", store::uid()); }
        // (0.8.0) a session an automation starts never skips permissions: not saved, and said
        if let Err(e) = au::check(&a) { self.flash(&e, cx); return a.id }
        // a webhook: a long token and a secret, made here
        au::harden_hook(&mut a.trigger);
        // the time zone its schedule is in (this Mac's): kept with it, so a server elsewhere runs it at your time
        if a.tz.is_empty() { a.tz = crate::core::remote::serverauto::here_zone(); }
        if let Some(root) = self.auto_server(&a) {
            let mut b = a.clone(); b.project = crate::core::remote::split(&root).map(|x| x.1.to_string());
            match crate::core::remote::call(&root, "auto_save", json!({ "root": b.project.clone().unwrap_or_default(), "automation": b })) {
                Ok(v) => { let id = v.as_str().unwrap_or(&a.id).to_string(); a.id = id.clone(); if let Some(x) = self.saved.automations.iter_mut().find(|x| x.id == id) { let runs = x.runs.clone(); *x = a; x.runs = runs; } else { self.saved.automations.push(a); } self.persist(); cx.notify(); return id }
                Err(e) => { self.flash(&format!("Not saved on the other machine: {e}"), cx); return a.id }
            }
        }
        // (0.9.5) a save never gives consent: the old one's is kept, new actions wait for the person's Allow
        let old = self.saved.automations.iter().find(|x| x.id == a.id).cloned();
        au::keep_consent(old.as_ref(), &mut a);
        if let Some(x) = self.saved.automations.iter_mut().find(|x| x.id == a.id) { let (runs, seen, last, primed, cost) = (x.runs.clone(), x.seen.clone(), x.last_check, x.primed, x.cost); let trig_same = x.trigger == a.trigger;
            let was_on = x.enabled;
            let same_watch = matches!((&x.trigger, &a.trigger), (Trigger::Watch { prompt: p1, .. }, Trigger::Watch { prompt: p2, .. }) if p1 == p2);
            *x = a.clone(); x.runs = runs; x.cost = cost;
            if trig_same { x.seen = seen; x.last_check = last; x.primed = primed; }
            else { if same_watch { x.seen = seen; x.primed = primed; } mark_on(x); }
            if x.enabled && !was_on { mark_on(x); } }
        else { mark_on(&mut a); self.saved.automations.push(a.clone()); }
        self.auto.peek.remove(&a.id);
        self.persist(); cx.notify();
        a.id
    }
    /// When an automation checks next ("in 4 min", "09:00", "Mon 09:00").
    pub fn auto_next(&self, a: &Automation) -> Option<String> {
        if !a.enabled || self.saved.automations_paused { return None }
        match &a.trigger {
            Trigger::Schedule { at: Some(t), days, .. } => {
                let (hm, day0, wd) = local_now();
                let (h, m) = t.split_once(':').map(|(h, m)| (h.trim().parse::<u32>().unwrap_or(9), m.trim().parse::<u32>().unwrap_or(0))).unwrap_or((9, 0));
                let today_ok = days.is_empty() || days.iter().any(|d| d.to_lowercase().starts_with(&wd[..3.min(wd.len())]));
                let ran_today = a.last_check >= day0;
                if today_ok && hm < (h, m) { return Some(format!("today {t}")) }
                if today_ok && !ran_today && hm >= (h, m) { return Some("soon".into()) }
                const W: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
                let i = W.iter().position(|d| wd.starts_with(d)).unwrap_or(0);
                for k in 1..=7 { let d = W[(i + k) % 7]; if days.is_empty() || days.iter().any(|x| x.to_lowercase().starts_with(d)) { return Some(if k == 1 { format!("tomorrow {t}") } else { format!("{} {t}", d[..1].to_uppercase() + &d[1..]) }) } }
                Some(format!("at {t}"))
            }
            Trigger::Schedule { every_min, at: None, .. } | Trigger::Watch { every_min, .. } => { let left = (a.last_check + (*every_min).max(1) as u64 * 60_000).saturating_sub(au::now()); Some(if left < 30_000 { "soon".into() } else { format!("in {} min", (left + 30_000) / 60_000) }) }
            _ => None,
        }
    }
}

fn first_line(s: &str) -> String { s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().take(200).collect() }

/// This Mac's local time: (hour, minute), the start of today (ms), and the weekday ("mon" … "sun").
pub fn local_now() -> ((u32, u32), u64, String) {
    // this Mac's clock and time zone (localtime_r: no process, cheap enough for every redraw)
    #[repr(C)] struct Tm { sec: i32, min: i32, hour: i32, mday: i32, mon: i32, year: i32, wday: i32, yday: i32, isdst: i32, gmtoff: i64, zone: *const i8 }
    unsafe extern "C" { fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm; }
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let mut tm = Tm { sec: 0, min: 0, hour: 0, mday: 0, mon: 0, year: 0, wday: 0, yday: 0, isdst: 0, gmtoff: 0, zone: std::ptr::null() };
    if unsafe { localtime_r(&s, &mut tm) }.is_null() { return ((0, 0), 0, String::new()) }
    let into_day = tm.hour as i64 * 3600 + tm.min as i64 * 60 + tm.sec as i64;
    const D: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    ((tm.hour as u32, tm.min as u32), ((s - into_day).max(0) as u64) * 1000, D[tm.wday.clamp(0, 6) as usize].to_string())
}
#[cfg(test)]
mod clock_tests {
    #[test]
    fn the_local_clock_matches_date() {
        let ((h, m), day0, wd) = super::local_now();
        let out = String::from_utf8_lossy(&std::process::Command::new("/bin/date").arg("+%H %M %a").output().unwrap().stdout).to_lowercase();
        let p: Vec<&str> = out.split_whitespace().collect();
        let (dh, dm): (u32, u32) = (p[0].parse().unwrap(), p[1].parse().unwrap());
        assert!(dh == h && (dm as i64 - m as i64).abs() <= 1, "{h}:{m} vs {out}");
        assert_eq!(wd, p[2]);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        assert!(now >= day0 && now - day0 < 86_400_000 && (now - day0) / 3_600_000 == h as u64 || (now - day0) / 3_600_000 == h as u64 + 1);
    }
}

/// (0.10.0) What Pause all / Resume all did, in a few words: where, and which machines it could not reach.
pub fn pause_all_words(paused: bool, done: &[String], missed: &[String]) -> String {
    let mut places = vec!["here".to_string()]; places.extend(done.iter().cloned());
    let mut s = format!("{} {}", if paused { "Paused:" } else { "Resumed:" }, places.join(", "));
    if !missed.is_empty() { s.push_str(&format!(" · not reached: {}", missed.join(", "))); }
    s
}

/// (0.10.0) Why a window automation's run did not start: its project is closed in Tern (it is not opened again for it).
pub fn closed_words(project: &str) -> String { format!("{} is closed in Tern: open it to run this automation", if project.is_empty() { "Its project".to_string() } else { project.to_string() }) }
