//! The window's upkeep of Agents (every 20 s): the team's tasks a quit or crash cut off, tasks whose session died, the
//! Inbox's pull requests, and Pause all. (0.13.0) Automations no longer run in the window: they live on a machine (this
//! device's engine, a Tern Server: core/remote/serverauto2.rs) and go on with Tern closed.
#[allow(unused_imports)] use crate::ui::parts::{VIEW};
use crate::core::store;
use crate::core::team::{self, InboxItem};
use crate::ui::shell::Workspace;
use gpui_kit::Context;
use serde_json::json;

#[derive(Default)]
pub struct AutoState {
    /// the start of today on this device (ms), kept by the 20 s tick (the views read it, never the clock)
    pub day0: u64,
    /// when this Tern started; work begun before it was cut off by a quit or crash
    pub boot: u64,
    pub reconciled: bool,
    /// tasks "working" whose session was not busy at the last tick (dead at the next one)
    pub suspect: std::collections::HashMap<String, u32>,
    /// when Tern last looked at the Inbox's pull requests (ms)
    pub pr_seen: u64,
    /// CI fixes already pushed by themselves (item ids)
    pub pushed: std::collections::HashSet<String>,
}

impl Workspace {
    /// Every 20 s: the team's own upkeep (no Claude calls): what a quit left, tasks whose session died, pull requests.
    pub fn auto_tick(&mut self, cx: &mut Context<Self>) {
        if !self.auto.reconciled { self.auto.reconciled = true; self.team_reconcile(cx); }
        let busy = |w: &Self, sid: &str| w.sess(sid).is_some_and(|s| matches!(s.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting));
        let idle: Vec<(String, String)> = self.saved.projects.iter().filter(|p| !self.team_elsewhere(&p.id)).flat_map(|p| p.team.iter()).filter(|t| t.status == "working").filter(|t| !busy(self, &t.to) && !self.checkpoint_pending(&t.to)).map(|t| (t.id.clone(), t.to.clone())).collect();
        // looks in a row: 2 (20–40 s), or 4 after the user's Stop (time to type a correction)
        let counts: std::collections::HashMap<String, u32> = idle.iter().map(|(id, _)| (id.clone(), self.auto.suspect.get(id).copied().unwrap_or(0) + 1)).collect();
        let dead: Vec<String> = idle.iter().filter(|(id, s)| counts[id] >= if self.chat.user_stopped.contains(s) { 4 } else { 2 }).map(|(_, s)| s.clone()).collect();
        self.auto.suspect = counts;
        for sid in dead { let why = if self.chat.user_stopped.contains(&sid) { "Stopped before it finished." } else { "Its session stopped working on it without finishing (it crashed, or its turn ended early)." }; self.team_task_died(&sid, why, cx); }
        self.pr_watch(false, cx);
        self.auto.day0 = local_now().1;
        if self.center == crate::ui::shell::Center::Agents { self.redraw(VIEW, cx); }
    }

    /// After a quit, crash or restart: tasks that were working when Tern closed end as interrupted (whoever
    /// asked is not woken; the Inbox says so); tasks still waiting are handed out.
    pub fn team_reconcile(&mut self, cx: &mut Context<Self>) {
        self.auto.reconciled = true;
        let boot = if self.auto.boot == 0 { team::now() } else { self.auto.boot };
        let busy = |w: &Self, sid: &str| w.sess(sid).is_some_and(|s| matches!(s.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting));
        let mut cut: Vec<(String, crate::core::team::TeamTask)> = vec![];
        // (a project whose team lives on another machine is left to it)
        for p in &self.saved.projects { if self.team_elsewhere(&p.id) { continue } for t in p.team.iter().filter(|t| t.status == "working" && t.created < boot) { if !busy(self, &t.to) { cut.push((p.id.clone(), t.clone())); } } }
        for p in self.saved.projects.iter_mut() { for t in p.team.iter_mut() { t.waiter = false; } }
        const WHY: &str = "Interrupted: Tern was closed while this was working. Send it again to redo it.";
        for (pid, t) in &cut {
            if let Some(x) = self.project_by_id_mut(pid).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.status = "failed".into(); x.done_at = Some(team::now()); x.report = Some(WHY.into()); }
            if t.run.is_none() { let title = self.sess(&t.to).map(|s| s.title.clone()).unwrap_or("A session".into());
                self.inbox_add(pid, InboxItem { id: format!("i{}", store::uid()), kind: "task".into(), title: format!("{title} · {}", t.title), summary: WHY.into(), sid: Some(t.to.clone()), task: Some(t.id.clone()), state: "new".into(), created: team::now(), failed: true, needs: true, asked: t.brief.clone(), ..Default::default() }, cx); }
        }
        let held: Vec<(String, String)> = self.saved.projects.iter().filter(|p| !self.team_elsewhere(&p.id)).flat_map(|p| p.inbox.iter().filter(|i| i.hold.is_some()).map(|i| (p.id.clone(), i.id.clone()))).collect();
        for (pid, iid) in held { self.team_verify(&pid, &iid, cx); }
        let waiting: Vec<String> = self.saved.projects.iter().filter(|p| !self.team_elsewhere(&p.id)).flat_map(|p| p.team.iter().filter(|t| t.status == "sent").map(|t| t.to.clone())).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        for sid in waiting { if !busy(self, &sid) { self.team_deliver(&sid, cx); } }
        self.persist(); cx.notify();
    }
    /// Pause all / run again: every automation of this device's engine and of the machines this person owns: one
    /// switch, one meaning. Once done, a message says where it paused and which machines it could not reach.
    pub fn auto_pause_all(&mut self, paused: bool, cx: &mut Context<Self>) {
        // the machines with automations of their own: the ones read last, and This Mac's engine when it is on
        let mut ids: Vec<String> = self.agents.machines.iter().filter(|(_, m)| !m.member).map(|(i, _)| i.clone()).collect();
        if !self.saved.settings.engine_off { if let Some(e) = crate::core::remote::localengine::id() { if !ids.contains(&e) { ids.push(e); } } }
        ids.sort();
        let named: Vec<(String, String)> = ids.into_iter().map(|i| { let n = self.machine_name(&crate::core::remote::join(&i, "/")); (i, n) }).collect();
        for (i, _) in &named { if let Some(m) = self.agents.machines.get_mut(i) { m.paused = paused; } }
        cx.spawn(async move |w, cx| {
            let (done, missed) = cx.background_executor().spawn(async move {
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
        self.redraw(VIEW, cx);
    }
    /// (0.13.0) A session of a project on this device finished a turn: this device's engine hears it, so its
    /// automations "when a session finishes" start (sessions the engine runs itself it knows already).
    pub fn auto_session_done(&mut self, pid: &str, sid: &str, cx: &mut Context<Self>) {
        let Some(p) = self.project_by_id(pid).cloned() else { return };
        if crate::core::remote::is_remote(&p.root) { return }
        let Some(er) = self.engine_root(&p.root) else { return };
        let Some((mid, host_root)) = crate::core::remote::split(&er).map(|(a, b)| (a.to_string(), b.to_string())) else { return };
        if !crate::core::remote::link(&mid).ok().is_some_and(|l| l.has("mcp_connectors")) { return }
        // only when one of its automations waits for a session (the list read last)
        if !self.agents.machines.get(&mid).is_some_and(|m| m.automations.iter().any(|a| a.on && a.when.kind == "session")) { return }
        let Some(s) = self.sess(sid) else { return };
        let (title, answer) = (s.title.clone(), team::last_answer(&s.convo.msgs));
        let files = self.chat.team_touched.get(sid).cloned().unwrap_or_default();
        let args = json!({ "root": host_root, "sid": sid, "title": title, "answer": answer, "files": files });
        let _ = cx;
        std::thread::spawn(move || { let _ = crate::core::remote::call(&crate::core::remote::join(&mid, "/"), "auto2_session_done", args); });
    }
}

/// This device's local time: (hour, minute), the start of today (ms), and the weekday ("mon" … "sun").
pub fn local_now() -> ((u32, u32), u64, String) {
    // this device's clock and time zone (localtime_r: no process, cheap enough for every redraw)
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
    let mut s = if done.is_empty() { if paused { "Nothing was paused".to_string() } else { "Nothing was resumed".to_string() } } else { format!("{} {}", if paused { "Paused:" } else { "Resumed:" }, done.join(", ")) };
    if !missed.is_empty() { s.push_str(&format!(" · not reached: {}", missed.join(", "))); }
    s
}

