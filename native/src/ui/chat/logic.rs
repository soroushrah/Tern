//! The Claude sessions of the workspace: a 1:1 port of the session actions in src/lib/store.ts (send, queue, stop,
//! answer cards, modes, engines, model/effort, restart, fork, rewind, `!` commands, checkpoints, turn end) and of the
//! event routing (wireClaude / applyEv / cliQueue / onTurnEnd).
use crate::core::claude::{self, Ev, Msg, Tool, ToolState, Usage};
use crate::core::engine::{EngineEv, StartOpts};
use crate::core::files;
use crate::core::session::{self, Convo, Status};
use crate::core::store::{self, Project, Session};
use crate::ui::shell::Workspace;
use futures::channel::oneshot;
use gpui_kit::{Context, Window};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};

pub const SPLIT_N: [(&str, usize); 5] = [("1", 1), ("2c", 2), ("2r", 2), ("3", 3), ("4", 4)];
pub fn split_n(s: &str) -> usize { SPLIT_N.iter().find(|x| x.0 == s).map(|x| x.1).unwrap_or(1) }
pub fn cwd_of(p: &Project, s: Option<&Session>) -> String {
    s.and_then(|s| s.wt.as_ref().map(|w| w.path.clone()).or_else(|| s.cwd.clone())).unwrap_or_else(|| p.root.clone())
}
/// The sessions shown right now, in pane order.
pub fn pane_ids(p: &Project) -> Vec<String> {
    let ids: Vec<String> = p.panes.iter().filter(|id| p.sessions.iter().any(|x| &x.id == *id)).cloned().collect();
    if !ids.is_empty() { return ids.into_iter().take(split_n(&p.split)).collect() }
    p.active_session.clone().or_else(|| p.sessions.first().map(|s| s.id.clone())).into_iter().collect()
}
/// What Tern answers Claude Code when you answer a card: a permission (allow, always, deny), a question (the answers)
/// or a plan (approve, approve with auto-edit, keep planning); and the mode the session switches to, if any.
pub fn card_response(card: &Msg, decision: Option<&str>, note: Option<String>, answers: Option<HashMap<String, String>>) -> Option<(Value, Option<&'static str>)> {
    let ok = decision != Some("deny");
    Some(match card {
        Msg::Ask { input, .. } => { let mut inp = input.clone(); if let Some(o) = inp.as_object_mut() { o.insert("answers".into(), json!(answers.unwrap_or_default())); } (json!({ "behavior": "allow", "updatedInput": inp }), None) }
        Msg::Plan { plan, .. } => if ok {
            let mut r = json!({ "behavior": "allow", "updatedInput": { "plan": plan } });
            if decision == Some("allowAlways") { r["updatedPermissions"] = json!([{ "type": "setMode", "mode": "acceptEdits", "destination": "session" }]); }
            (r, Some(if decision == Some("allowAlways") { "acceptEdits" } else { "manual" }))
        } else { (json!({ "behavior": "deny", "message": note.filter(|n| !n.is_empty()).unwrap_or("Keep planning.".into()) }), None) },
        Msg::Perm { input, suggestions, .. } => if ok {
            let mut r = json!({ "behavior": "allow", "updatedInput": input });
            if decision == Some("allowAlways") && !suggestions.is_empty() { r["updatedPermissions"] = json!(suggestions); }
            (r, None)
        } else { (json!({ "behavior": "deny", "message": note.unwrap_or("The user denied this action in Tern.".into()) }), None) },
        _ => return None,
    })
}
pub fn is_busy(s: &Session) -> bool { matches!(s.convo.status, Status::Working | Status::Waiting) }

pub const IMPROVE_PROMPT: &str = "Rewrite the draft message below into a clear, correct prompt for you (Claude Code) to act on in this project. Fix grammar and spelling. Make it precise, the way a senior engineer would ask: the goal, the relevant files or context you already know from this session (only if clearly relevant), constraints, and what done looks like. Keep the user's intent, language and every specific (names, paths, numbers, commands). Do not invent requirements and do not answer or do the task. Keep it about as short as the task needs. Reply with ONLY the rewritten prompt text: no preamble, no quotes, no code fences.\n\nDraft:\n";
pub const SUGGEST_PROMPT: &str = "Predict the user's most likely next message in this conversation, as they would type it. If your last message asked a question with options, answer with the option you would recommend (just its short label, e.g. \"No\" or \"Yes, add it\"). Keep it under 12 words. Reply with only that text, no quotes, no explanation.";

/// suggest.ts recommendedOption: the option Claude marked as recommended, when it ends with a question.
pub fn recommended_option(text: &str) -> Option<String> {
    let tail: String = { let c: Vec<char> = text.chars().collect(); c[c.len().saturating_sub(1500)..].iter().collect() };
    if !tail.contains('?') { return None }
    let re = regex::Regex::new(r"(?i)^\s*(?:[-*•]|\d+[.)]|\(?[a-z]\))\s+\**([^:—–\n*]{1,60}?)\**\s*(?:\((?:recommended|suggested|default)\)|[:—–-]\s*.*\b(?:recommended|suggested)\b)").unwrap();
    let strip = regex::Regex::new(r"(?i)\s*\((?:recommended|suggested|default)\)\s*$").unwrap();
    for line in tail.split('\n') { if let Some(m) = re.captures(line) { return Some(strip.replace(&m[1], "").trim().to_string()) } }
    None
}
pub fn ends_with_question(text: &str) -> bool {
    let t = text.trim();
    let last600: String = { let c: Vec<char> = t.chars().collect(); c[c.len().saturating_sub(600)..].iter().collect() };
    regex::Regex::new(r"\?\s*(\*\*)?\s*$").unwrap().is_match(t)
        || (regex::Regex::new(r"\?[^?]{0,400}$").unwrap().is_match(&last600) && regex::Regex::new(r"\n\s*(?:[-*•]|\d+[.)])\s+").unwrap().is_match(&last600))
}

/// Everything about the Claude processes that is not saved: who is live, control requests waiting, the CLI typing queue.
#[derive(Default)]
pub struct Live {
    /// files each session changed (the team's same-file word), and the overlaps already told
    pub team_touched: HashMap<String, Vec<String>>,
    /// sessions that stopped a turn by Stop / Esc: its task ends as stopped unless the user steers it on
    pub user_stopped: std::collections::HashSet<String>,
    /// sessions where a cancelled task's Stop should hand out the next waiting one
    pub cancel_deliver: std::collections::HashSet<String>,
    /// Inbox items already verified (checks started or report released)
    pub verified: std::collections::HashSet<String>,
    /// turns whose checkpoint is still being made, oldest first, each with the task the turn was for (None: a plain
    /// chat turn); Tern checks a task's work once its checkpoint is in
    pub verify_task: HashMap<String, std::collections::VecDeque<Option<String>>>,
    pub team_warned: HashSet<String>,
    pub live: HashSet<String>,
    /// sessions on another machine closed here, not yet forgotten there (id → its folder)
    pub remote_closed: HashMap<String, String>,
    pub intentional_stop: HashSet<String>,
    pub touched_at: HashMap<String, u64>,
    pub pending_before: HashMap<String, String>,
    pub turn_gen: HashMap<String, u64>,
    pub ctl_wait: HashMap<String, oneshot::Sender<Result<Value, String>>>,
    pub helpers: HashSet<String>,
    pub cli_q: HashMap<String, VecDeque<Ev>>,
    pub cli_busy: HashSet<String>,
    /// (0.14.2) the plan windows Claude Code last sent with its answers, per account (`Workspace::acct_id`): a token's
    /// limits come only this way, and two accounts never show each other's
    pub rates: HashMap<String, crate::core::usage::Seen>,
    pub screens: HashMap<String, vt100::Parser>,
    pub drafts: HashMap<String, String>,
    /// CLI engine: lines waiting until the CLI has started (its SessionStart hook), so a first message is never typed too early
    pub cli_ready: HashSet<String>,
    pub cli_pending: HashMap<String, Vec<String>>,
    pub dirty: bool,
    /// how many times each session was changed: its conversation view redraws when this moves
    pub sess_ver: HashMap<String, u64>,
    /// conversations drawn since the last spinner step
    pub lists_shown: HashSet<String>,
    /// the chat whose text can be selected now (the one the pointer is over); the others side by side take no part
    pub sel_pane: Option<String>,
    /// UI tests (no Claude): the lines that would have been written
    pub test_sent: Vec<String>,
    /// UI tests: Claude Code's recorded answer to a control request, by its subtype (else "no Claude in tests")
    pub test_answers: std::collections::HashMap<String, Value>,
    /// Why the CLI behind a chat could not be started, shown on its screen.
    pub cli_start_err: HashMap<String, String>,
    /// Where each running Claude process's part of the conversation starts (to find background work it started).
    pub proc_from: HashMap<String, usize>,
    /// Sessions whose restart waits for your OK because Claude may still have background work running.
    pub restart_wait: HashSet<String>,
    /// (0.14.1) Sessions whose running Claude was already told to switch to the chosen model (once per start)
    pub model_fixed: HashSet<String>,
    /// (0.14.1) the other model Claude Code answered with that the chat said last, by session (said once per change)
    pub model_said: HashMap<String, String>,
    /// (0.14.1) a model change asked of a running Claude, by session, and where it is (`core::models::Change`)
    pub model_change: HashMap<String, crate::core::models::Change>,
    /// sessions whose folder Claude Code does not trust yet (its allow rules, plugins and hooks are off): session → folder
    pub untrusted: std::collections::HashMap<String, String>,
    /// a Trust this folder in progress
    pub trusting: HashSet<String>,
    /// right-click menu of a session tab: which session, where
    pub sess_menu: Option<(String, gpui_kit::Point<gpui_kit::Pixels>)>,
    /// a session tab being renamed in place
    pub sess_rename: Option<(String, gpui_kit::Entity<gpui_component::input::InputState>)>,
    pub rename_sub: Option<gpui_kit::Subscription>,
    /// Is Claude Code installed, new enough and signed in? (None: not checked yet)
    pub health: Option<crate::core::claude_health::Health>,
    /// the machine `health` is about (a server or another Mac); None: this Mac
    pub health_on: Option<String>,
    /// the shown project moved to another machine: its Claude Code is checked at the next frame
    pub health_recheck: bool,
    /// the number of the newest Claude Code check (older answers are dropped)
    pub health_gen: u64,
    pub health_checking: bool,
    pub health_polling: bool,
    /// "Not now" on the signed-out card
    pub health_hidden: bool,
}

fn rid() -> String { format!("{}{}", store::uid(), store::uid()) }
fn control(req: Value) -> Value { json!({ "type": "control_request", "request_id": rid(), "request": req }) }
fn to_blocks(text: &str, images: &[String]) -> Value {
    if images.is_empty() { return json!(text) }
    let mut v: Vec<Value> = images.iter().map(|u| {
        let (mt, data) = u.strip_prefix("data:").and_then(|r| r.split_once(";base64,")).unwrap_or(("image/png", ""));
        json!({ "type": "image", "source": { "type": "base64", "media_type": mt, "data": data } })
    }).collect();
    v.push(json!({ "type": "text", "text": text }));
    Value::Array(v)
}
pub fn blank_session(w: &Workspace, title: String) -> Session { blank(w, title) }
fn blank(w: &Workspace, title: String) -> Session {
    let st = &w.saved.settings;
    Session { id: store::uid(), title, mode: st.claude_mode.clone(), model_pref: Some(st.model.clone()).filter(|m| !m.is_empty()), effort: Some(st.effort.clone()).filter(|e| !e.is_empty()),
        engine: (st.claude_engine.as_deref() == Some("cli")).then(|| "cli".into()), convo: Convo::default(), ..Default::default() }
}
fn slim(msgs: &[Msg]) -> Vec<Msg> {
    msgs.iter().map(|m| match m {
        Msg::Tool(t) => { let mut t = t.clone(); t.input = None; t.t0 = None; t.open = false; t.result = t.result.map(|r| r.chars().take(1500).collect()); let k = slim(&t.kids); t.kids = k[k.len().saturating_sub(30)..].to_vec(); Msg::Tool(t) }
        Msg::User { text, .. } => Msg::User { text: text.clone(), images: vec![] },
        Msg::Text { text, .. } => Msg::Text { text: text.clone(), streaming: false, open: false },
        Msg::Thinking { text, ms, .. } => Msg::Thinking { text: text.chars().take(4000).collect(), streaming: false, open: false, ms: *ms, t0: None },
        x => x.clone(),
    }).collect()
}
/// What is kept across restarts (store.ts subscribe → localStorage): the last 200 messages, slimmed.
pub fn slim_saved(s: &store::Saved) -> store::Saved {
    let mut s = s.clone();
    for p in &mut s.projects { for x in &mut p.sessions {
        x.queue.clear(); x.restart = false; x.convo.suggestion = None; x.convo.thinking_tokens = None; x.convo.compacting = false; x.convo.compact_t0 = None; x.convo.retry = None;
        if matches!(x.convo.status, Status::Working | Status::Waiting) { x.convo.status = Status::Idle; }
        x.convo.turn_t0 = None;
        let n = x.convo.msgs.len(); x.convo.msgs = slim(&x.convo.msgs[n.saturating_sub(200)..]);
    } }
    s
}

impl Workspace {
    pub fn proj_of(&self, sid: &str) -> Option<&Project> { self.saved.projects.iter().find(|p| p.sessions.iter().any(|x| x.id == sid)) }
    pub fn sess(&self, sid: &str) -> Option<&Session> { self.saved.projects.iter().flat_map(|p| p.sessions.iter()).find(|s| s.id == sid) }
    pub fn sess_mut(&mut self, sid: &str) -> Option<&mut Session> { self.chat.dirty = true; *self.chat.sess_ver.entry(sid.to_string()).or_default() += 1; self.saved.projects.iter_mut().flat_map(|p| p.sessions.iter_mut()).find(|s| s.id == sid) }
    pub fn cwd_for(&self, sid: &str) -> String { self.proj_of(sid).map(|p| cwd_of(p, self.sess(sid))).unwrap_or_default() }
    fn touch(&mut self, sid: &str) { self.chat.touched_at.insert(sid.to_string(), claude::now_ms()); }

    // ---------------------------------------------------------------- sessions and panes
    pub fn new_session(&mut self, cx: &mut Context<Self>) -> String {
        let Some(n) = self.project().map(|p| p.sessions.len()) else { return String::new() };
        let s = blank(self, format!("Session {}", n + 1)); let id = s.id.clone();
        if let Some(q) = self.project_mut() {
            let vis = pane_ids(q); let n = split_n(&q.split);
            let at = vis.iter().position(|x| Some(x) == q.active_session.as_ref()).unwrap_or(0);
            q.panes = if vis.len() < n { let mut v = vis.clone(); v.push(id.clone()); v } else { vis.iter().enumerate().map(|(i, x)| if i == at { id.clone() } else { x.clone() }).collect() };
            q.sessions.push(s); q.active_session = Some(id.clone());
        }
        self.show_claude = true; self.chat.dirty = true; cx.notify();
        id
    }
    pub fn set_session(&mut self, sid: &str, cx: &mut Context<Self>) {
        // (0.12.0) a session in a window of its own: that window comes to the front with it
        if self.wins.holder("session", sid).is_some_and(|h| h != self.wins.cur_id()) { if let Some(s) = self.sess_mut(sid) { s.unread = false; } self.reveal_piece("session", sid, cx); return }
        if let Some(q) = self.project_mut() {
            let vis = pane_ids(q);
            if !vis.iter().any(|x| x == sid) {
                let at = vis.iter().position(|x| Some(x) == q.active_session.as_ref()).unwrap_or(0);
                q.panes = if vis.is_empty() { vec![sid.to_string()] } else { vis.iter().enumerate().map(|(i, x)| if i == at { sid.to_string() } else { x.clone() }).collect() };
            }
            q.active_session = Some(sid.to_string());
        }
        if let Some(s) = self.sess_mut(sid) { s.unread = false; }
        cx.notify();
    }
    pub fn set_split(&mut self, split: &str, cx: &mut Context<Self>) {
        let Some(p) = self.project().cloned() else { return };
        let n = split_n(split);
        let mut ids: Vec<String> = pane_ids(&p).into_iter().take(n).collect();
        for x in &p.sessions { if ids.len() < n && !ids.contains(&x.id) { ids.push(x.id.clone()); } }
        let mut made = vec![];
        while ids.len() < n { let x = blank(self, format!("Session {}", p.sessions.len() + made.len() + 1)); ids.push(x.id.clone()); made.push(x); }
        if let Some(q) = self.project_mut() {
            q.split = split.to_string(); q.sessions.extend(made);
            if !q.active_session.as_ref().is_some_and(|a| ids.contains(a)) { q.active_session = ids.first().cloned(); }
            q.panes = ids;
        }
        if n > 1 { self.show_claude = true; if self.saved.layout.claude_dock == "side" && !p.tabs.is_empty() && !self.saved.layout.claude_max { self.saved.layout.claude_max = true; } }
        self.chat.dirty = true; cx.notify();
    }
    pub fn swap_panes(&mut self, i: usize, j: usize, cx: &mut Context<Self>) {
        if let Some(q) = self.project_mut() { let mut ids = pane_ids(q); if i < ids.len() && j < ids.len() && i != j { ids.swap(i, j); q.panes = ids; } }
        cx.notify();
    }
    pub fn close_session(&mut self, sid: &str, cx: &mut Context<Self>) {
        // its open tasks fail: whoever handed them hears it, automation runs waiting on it end
        self.team_cancel(sid, None, "Its session was closed", cx);
        // a session on another machine: closed there too (other devices no longer get it)
        let cwd = self.cwd_for(sid);
        if crate::core::remote::is_remote(&cwd) {
            // kept until the machine has it (it may be away): the list read later does not bring it back
            self.chat.remote_closed.insert(sid.to_string(), cwd.clone());
            let s2 = sid.to_string();
            cx.spawn(async move |w, cx| { let ok = cx.background_executor().spawn({ let s3 = s2.clone(); async move { crate::core::remote::call(&cwd, "sess_forget", json!({ "sid": s3 })).is_ok() } }).await; if ok { let _ = w.update(cx, |w, _| { w.chat.remote_closed.remove(&s2); }); } }).detach();
        }
        self.kill(sid);
        self.panes_ui.remove(sid);
        if let Some(q) = self.project_mut() {
            q.sessions.retain(|x| x.id != sid);
            let n = split_n(&q.split); let mut ids: Vec<String> = pane_ids(q).into_iter().filter(|x| x != sid).collect();
            for x in &q.sessions { if ids.len() < n && !ids.contains(&x.id) { ids.push(x.id.clone()); } }
            q.split = if ids.len() >= n { q.split.clone() } else if ids.len() <= 1 { "1".into() } else if ids.len() == 2 { if q.split == "2r" { "2r".into() } else { "2c".into() } } else { "3".into() };
            if q.active_session.as_deref() == Some(sid) || !q.active_session.as_ref().is_some_and(|a| ids.contains(a)) { q.active_session = ids.first().cloned(); }
            q.panes = ids;
        }
        // the last session closed: the chat goes away (it opens again with a new session)
        if self.project().is_some_and(|p| p.sessions.is_empty()) { self.show_claude = false; }
        self.chat.dirty = true; cx.notify();
    }
    /// Rename in the tab itself (double-click, or Rename in the tab's menu): Enter or clicking away keeps it, Esc cancels.
    pub fn start_rename(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::input::{InputEvent, InputState}; use gpui_kit::AppContext;
        let Some(title) = self.sess(sid).map(|s| s.title.clone()) else { return };
        let inp = cx.new(|cx| { let mut st = InputState::new(window, cx); st.set_value(title, window, cx); st });
        inp.update(cx, |st, cx| { st.focus(window, cx); st.select_all(window, cx); });
        let s1 = sid.to_string();
        self.chat.rename_sub = Some(cx.subscribe(&inp, move |w: &mut Workspace, st, ev: &InputEvent, cx| match ev {
            InputEvent::PressEnter { .. } | InputEvent::Blur => { let v = st.read(cx).value().to_string(); w.finish_rename(&s1, Some(v), cx); }
            _ => {}
        }));
        self.chat.sess_rename = Some((sid.to_string(), inp)); self.chat.sess_menu = None; cx.notify();
    }
    pub fn finish_rename(&mut self, sid: &str, title: Option<String>, cx: &mut Context<Self>) {
        if self.chat.sess_rename.as_ref().is_none_or(|(s, _)| s != sid) { return }
        self.chat.sess_rename = None; self.chat.rename_sub = None;
        if let Some(t) = title { self.rename_session(sid, &t); self.chat.dirty = true; }
        cx.notify();
    }
    pub fn close_other_sessions(&mut self, keep: &str, cx: &mut Context<Self>) {
        let others: Vec<String> = self.project().map(|p| p.sessions.iter().filter(|x| x.id != keep).map(|x| x.id.clone()).collect()).unwrap_or_default();
        for o in others { self.close_session(&o, cx); }
        self.set_session(keep, cx);
    }
    /// Another device wrote into this session: its message shows here too, a question it answered is answered here.
    fn remote_echo(&mut self, sid: &str, line: &str) {
        let Ok(j) = serde_json::from_str::<Value>(line) else { return };
        let l = &j["line"];
        let Some(s) = self.sess_mut(sid) else { return };
        match l["type"].as_str() {
            Some("user") => {
                let c = &l["message"]["content"];
                let text = c.as_str().map(String::from).unwrap_or_else(|| c.as_array().map(|a| a.iter().filter_map(|b| (b["type"] == "text").then(|| b["text"].as_str().unwrap_or("").to_string())).collect::<Vec<_>>().join("\n")).unwrap_or_default());
                if text.trim().is_empty() { return }
                // (the machine sends a device none of its own messages: the same text twice is two messages)
                s.convo.msgs.push(Msg::User { text, images: vec![] });
                if !matches!(s.convo.status, Status::Working | Status::Waiting) { s.convo.status = Status::Working; }
            }
            Some("control_response") => {
                let rid = l["response"]["request_id"].as_str().unwrap_or("");
                let ok = l["response"]["response"]["behavior"].as_str() != Some("deny");
                for m in s.convo.msgs.iter_mut() { match m {
                    Msg::Ask { id, state, answers, .. } if id == rid => { *state = claude::AskState::Answered; if answers.is_none() { *answers = Some(Default::default()); } }
                    Msg::Plan { id, state, .. } if id == rid => { *state = if ok { claude::PlanState::Approved } else { claude::PlanState::Rejected }; }
                    Msg::Perm { id, state, .. } if id == rid => { *state = if ok { claude::PermState::Allowed } else { claude::PermState::Denied }; }
                    _ => {}
                } }
                let pending = s.convo.msgs.iter().any(|m| matches!(m, Msg::Perm { state: claude::PermState::Pending, .. } | Msg::Ask { state: claude::AskState::Pending, .. } | Msg::Plan { state: claude::PlanState::Pending, .. }));
                if s.convo.status == Status::Waiting && !pending { s.convo.status = Status::Working; }
            }
            _ => {}
        }
    }
    /// (0.11.0) After a restart, each session on this device shows its whole conversation again from Claude Code's own
    /// transcript (the one source, as the CLI and VS Code read it), not only the last messages Tern kept. Taken only when
    /// the transcript ends with the same message the kept copy does (never another conversation).
    pub fn restore_from_transcripts(&mut self, cx: &mut Context<Self>) {
        let list: Vec<(String, String, String, Option<String>)> = self.saved.projects.iter().flat_map(|p| p.sessions.iter().map(move |s| (p, s)))
            .filter(|(p, s)| !crate::core::remote::is_remote(&cwd_of(p, Some(s))) && s.convo.cli_id.is_some())
            .map(|(p, s)| (s.id.clone(), cwd_of(p, Some(s)), s.convo.cli_id.clone().unwrap_or_default(), last_user(&s.convo.msgs))).collect();
        if list.is_empty() { return }
        cx.spawn(async move |w, cx| {
            let got = cx.background_executor().spawn(async move {
                list.into_iter().filter_map(|(sid, cwd, cid, last)| { let lines = crate::core::files::transcript(&cwd, &cid); if lines.is_empty() { return None } let m = claude::msgs_from_transcript(&lines, &cwd); (last.is_some() && last_user(&m) == last).then_some((sid, m)) }).collect::<Vec<_>>()
            }).await;
            let _ = w.update(cx, |w, cx| { for (sid, m) in got { if let Some(s) = w.sess_mut(&sid) { if m.len() >= s.convo.msgs.len() && !matches!(s.convo.status, Status::Working | Status::Waiting) { s.convo.msgs = m; } } } cx.notify(); });
        }).detach();
    }
    /// Some of a remote session's output was dropped while this window was away (the machine keeps only so much): its
    /// conversation is read again from Claude's transcript there.
    fn remote_reload(&mut self, sid: &str, cx: &mut Context<Self>) {
        let cwd = self.cwd_for(sid);
        let Some(cid) = self.sess(sid).and_then(|s| s.convo.cli_id.clone()) else { return };
        let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            let c2 = cwd.clone();
            let msgs = cx.background_executor().spawn(async move { let lines = crate::core::files::transcript(&c2, &cid); (!lines.is_empty()).then(|| claude::msgs_from_transcript(&lines, &c2)) }).await;
            if let Some(m) = msgs { let _ = w.update(cx, |w, cx| { if let Some(s) = w.sess_mut(&sid) {
                // what the transcript cannot have: questions still waiting, and the message being written
                let keep: Vec<Msg> = s.convo.msgs.iter().filter(|x| matches!(x, Msg::Perm { state: claude::PermState::Pending, .. } | Msg::Ask { state: claude::AskState::Pending, .. } | Msg::Plan { state: claude::PlanState::Pending, .. } | Msg::Text { open: true, .. } | Msg::Thinking { open: true, .. })).cloned().collect();
                s.convo.msgs = m;
                s.convo.msgs.extend(keep);
            } cx.notify(); }); }
        }).detach();
    }
    pub fn rename_session(&mut self, sid: &str, title: &str) {
        let t = title.trim(); if t.is_empty() { return }
        let t: String = t.chars().take(40).collect();
        let cwd = self.cwd_for(sid);
        let remote = crate::core::remote::is_remote(&cwd);
        if let Some(s) = self.sess_mut(sid) { s.title = t.clone(); s.named = true; if remote { s.remote_title = t.clone(); } }
        // (0.11.0) Claude Code's own name for the conversation too (claude --resume shows it)
        if !remote { if let Some(cid) = self.sess(sid).and_then(|s| s.convo.cli_id.clone()) { let (c, t2) = (cwd.clone(), t.clone()); std::thread::spawn(move || crate::core::files::claude_title(&c, &cid, &t2)); } }
        // a session on another machine: its other devices get the name too
        if crate::core::remote::is_remote(&cwd) { let s2 = sid.to_string(); std::thread::spawn(move || { let _ = crate::core::remote::call(&cwd, "sess_note", json!({ "sid": s2, "title": t })); }); }
    }
    pub fn set_color(&mut self, sid: &str, c: &str) { if let Some(s) = self.sess_mut(sid) { s.color = Some(c.to_string()); } }
    pub fn unqueue(&mut self, sid: &str, i: usize) { if let Some(s) = self.sess_mut(sid) { if i < s.queue.len() { s.queue.remove(i); } } }

    // ---------------------------------------------------------------- processes
    pub fn kill(&mut self, sid: &str) {
        self.chat.cli_ready.remove(sid); self.chat.cli_pending.remove(sid);
        // (a session on another machine sends no end back to the device that stopped it: nothing to wait for)
        if self.chat.live.remove(sid) { if !crate::core::remote::is_remote(&self.cwd_for(sid)) { self.chat.intentional_stop.insert(sid.to_string()); } self.engines.stop(sid); }
        self.chat.screens.remove(sid);
    }
    pub fn ensure_live(&mut self, sid: &str) -> Result<(), String> {
        if self.chat.live.contains(sid) && self.engines.alive(sid) { return Ok(()) }
        let o = self.start_opts(sid)?;
        let cli = o.engine_cli;
        self.engines.start(sid, o, self.tx.clone())?;
        self.chat.live.insert(sid.to_string()); self.chat.model_fixed.remove(sid); self.chat.model_said.remove(sid);
        let n = self.sess(sid).map(|s| s.convo.msgs.len()).unwrap_or(0); self.chat.proc_from.insert(sid.to_string(), n);
        if cli { self.chat.cli_ready.remove(sid); } else { self.chat.cli_ready.insert(sid.to_string()); }
        if let Some(s) = self.sess_mut(sid) { s.fork = false; s.convo.last_total = 0.0; s.restart = false; }
        Ok(())
    }
    /// How a session's Claude starts (or resumes): its folder, conversation, mode, model and effort (`start_choice`)…
    pub fn start_opts(&self, sid: &str) -> Result<StartOpts, String> {
        let p = self.proj_of(sid).ok_or("session not found")?; let s = self.sess(sid).ok_or("session not found")?;
        let st = &self.saved.settings;
        // Tern's tools (databases, Docker, web) are in every session
        let (model, effort) = self.start_choice(sid);
        Ok(StartOpts { db_tools: true, cwd: cwd_of(p, Some(s)), resume: s.convo.cli_id.clone(), mode: s.mode.clone(), model, effort, fork: s.fork,
            suggest: st.suggest_prompts, add_dirs: s.add_dirs.clone(), chrome: st.chrome, engine_cli: s.engine.as_deref() == Some("cli") && !crate::core::remote::is_remote(&cwd_of(p, Some(s))), tap: st.cli_live != Some(false), sid: String::new(), project: p.root.clone(), title: if s.named { s.title.clone() } else { String::new() }, role: s.role.clone().unwrap_or_default() })
    }
    /// Start Claude ahead of the first message (on focus), so MCP servers are connected by the time you send.
    pub fn warm(&mut self, sid: &str) { if !self.chat.live.contains(sid) { self.touch(sid); let _ = self.ensure_live(sid); } }
    pub fn write_line(&mut self, sid: &str, v: &Value) -> Result<(), String> {
        self.touch(sid);
        if std::env::var("TERN_NO_ENGINE").is_ok() && !crate::core::remote::test_machine(&self.cwd_for(sid)) { self.chat.test_sent.push(v.to_string()); return Ok(()) }
        self.ensure_live(sid)?;
        let line = v.to_string();
        if !self.chat.cli_ready.contains(sid) { self.chat.cli_pending.entry(sid.to_string()).or_default().push(line); return Ok(()) }
        if self.engines.write(sid, &line).is_err() { self.chat.live.remove(sid); self.ensure_live(sid)?; self.engines.write(sid, &line)?; }
        Ok(())
    }
    /// A control request on the session's channel; CLI sessions ask a hidden Stream helper for usage, models and side questions.
    pub fn ctl(&mut self, sid: &str, subtype: &str, extra: Value) -> oneshot::Receiver<Result<Value, String>> {
        let (tx, rx) = oneshot::channel();
        let via_helper = self.sess(sid).is_some_and(|s| s.engine.as_deref() == Some("cli")) && ["get_usage", "list_models", "side_question", "initialize", "get_settings", "get_context_usage"].contains(&subtype);
        let target = if via_helper { format!("{sid}~helper") } else { sid.to_string() };
        let started = if std::env::var("TERN_NO_ENGINE").is_ok() { Ok(()) } else if via_helper {
            if !self.engines.alive(&target) {
                let Some(p) = self.proj_of(sid) else { let _ = tx.send(Err("session not found".into())); return rx };
                let s = self.sess(sid); let o = StartOpts { db_tools: false, cwd: cwd_of(p, s), resume: None, mode: "default".into(), model: self.start_choice(sid).0, effort: None, fork: false, suggest: false, add_dirs: vec![], chrome: false, engine_cli: false, tap: false, sid: String::new(), ..Default::default() };
                self.engines.start(&target, o, self.tx.clone()).map(|_| { self.chat.helpers.insert(target.clone()); })
            } else { Ok(()) }
        } else { self.ensure_live(sid) };
        if let Err(e) = started { let _ = tx.send(Err(e)); return rx }
        self.touch(&target);
        let id = rid();
        let mut req = json!({ "subtype": subtype }); if let (Some(o), Some(e)) = (req.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
        // UI tests (no Claude): note the request like a written line, and answer that there is no Claude
        if std::env::var("TERN_NO_ENGINE").is_ok() { self.chat.test_sent.push(json!({ "type": "control_request", "request_id": id, "request": req }).to_string()); let _ = tx.send(self.chat.test_answers.get(subtype).cloned().ok_or_else(|| "no Claude in tests".to_string())); return rx }
        match self.engines.write(&target, &json!({ "type": "control_request", "request_id": id, "request": req }).to_string()) {
            Ok(()) => { self.chat.ctl_wait.insert(id, tx); }
            Err(e) => { let _ = tx.send(Err(e)); }
        }
        rx
    }

    // ---------------------------------------------------------------- talking to Claude
    pub fn send(&mut self, text: String, sid: Option<String>, images: Vec<String>, cx: &mut Context<Self>) {
        if text.trim().is_empty() && images.is_empty() { return }
        let terns_own = text.starts_with(crate::core::team::REPORT_MARK) || text.starts_with(crate::core::team::TASK_MARK) || text.starts_with("📋 Plan from");
        if !terns_own { if let Some(s) = &sid { self.chat.user_stopped.remove(s); } else if let Some(s) = self.project().and_then(|p| p.active_session.clone()) { self.chat.user_stopped.remove(&s); } }
        let sid = match sid.or_else(|| self.project().and_then(|p| p.active_session.clone())) { Some(s) => s, None => self.new_session(cx) };
        let Some(s) = self.sess(&sid) else { return };
        let busy = is_busy(s); let cli = s.engine.as_deref() == Some("cli");
        if busy && cli { // the CLI queues it itself (and may take it into the turn that is running)
            if let Some(s) = self.sess_mut(&sid) { s.convo.msgs.push(Msg::User { text: text.clone(), images: images.clone() }); }
            let line = json!({ "type": "user", "message": { "role": "user", "content": to_blocks(&text, &images) } });
            if let Err(e) = self.write_line(&sid, &line) { self.flash(&e.chars().take(120).collect::<String>(), cx); }
            cx.notify(); return;
        }
        // Claude reads it at its next step (once the command or tool it is running ends), as in the CLI, instead of after the
        // whole turn; until then it is shown as queued, then in the conversation where Claude took it in (its echo)
        if busy {
            let uuid = crate::clieng::new_uuid();
            let line = json!({ "type": "user", "uuid": uuid, "message": { "role": "user", "content": to_blocks(&text, &images) } });
            match self.write_line(&sid, &line) {
                Ok(()) => if let Some(s) = self.sess_mut(&sid) { s.convo.queued.push(session::Queued { text, images, uuid }); },
                Err(e) => { if let Some(s) = self.sess_mut(&sid) { s.queue.push(text); } self.flash(&e.chars().take(120).collect::<String>(), cx); }
            }
            cx.notify(); return;
        }
        *self.chat.turn_gen.entry(sid.clone()).or_insert(0) += 1;
        if self.saved.settings.auto_save { self.flush_saves(cx); }
        let cwd = self.cwd_for(&sid);
        if let Some(s) = self.sess_mut(&sid) {
            s.convo.status = Status::Working; s.convo.suggestion = None; s.convo.turn_t0 = Some(crate::core::claude::now_ms());
            if s.convo.msgs.is_empty() && s.wt.is_none() && !s.named { s.title = text.chars().take(32).collect(); }
            s.convo.msgs.push(Msg::User { text: text.clone(), images: images.clone() });
            // /compact: say so at once (Claude Code reports the compaction only once it has begun)
            if text.trim() == "/compact" || text.trim().starts_with("/compact ") { s.convo.compacting = true; s.convo.compact_t0 = Some(claude::now_ms()); }
        }
        cx.notify();
        let label = format!("before: {}", text.chars().take(50).collect::<String>());
        cx.spawn(async move |w, cx| {
            let before = cx.background_executor().spawn(async move { files::checkpoint_create(cwd, label) }).await;
            let _ = w.update(cx, |w, cx| {
                if let Some(b) = before { w.chat.pending_before.insert(sid.clone(), b); }
                let line = json!({ "type": "user", "message": { "role": "user", "content": to_blocks(&text, &images) } });
                if let Err(e) = w.write_line(&sid, &line) { if let Some(s) = w.sess_mut(&sid) { s.convo.status = Status::Error; s.convo.msgs.push(Msg::Error { text: e }); } w.check_claude_health(cx); }
                cx.notify();
            });
        }).detach();
    }
    /// Interrupt like Esc in the CLI: Claude stops, the session stays warm. If it does not answer, the process is ended.
    pub fn stop(&mut self, sid: &str, cx: &mut Context<Self>) {
        if !self.chat.live.contains(sid) { if let Some(s) = self.sess_mut(sid) { s.convo.status = Status::Idle; } cx.notify(); return }
        let _ = self.engines.write(sid, &control(json!({ "subtype": "interrupt" })).to_string());
        fn walk(l: &[Msg], out: &mut Vec<String>) { for m in l { if let Msg::Tool(t) = m { if let Some(a) = &t.agent { if a.status == claude::AgentStatus::Running { if let Some(id) = &a.task_id { out.push(id.clone()); } } } walk(&t.kids, out); } } }
        let (ids, cli) = { let s = self.sess(sid); let mut v = vec![]; if let Some(s) = s { walk(&s.convo.msgs, &mut v); v.extend(s.convo.tasks.iter().map(|t| t.id.clone())); } (v, s.is_some_and(|s| s.engine.as_deref() == Some("cli"))) };
        if !cli { for tid in ids.into_iter().collect::<HashSet<_>>() { let _ = self.engines.write(sid, &control(json!({ "subtype": "stop_task", "task_id": tid })).to_string()); } }
        let generation = *self.chat.turn_gen.get(sid).unwrap_or(&0); let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(3000)).await;
            let _ = w.update(cx, |w, cx| {
                let still = w.sess(&sid).is_some_and(is_busy) && *w.chat.turn_gen.get(&sid).unwrap_or(&0) == generation;
                // Claude is never ended here while it has background work (it would die with it), and the CLI never (Esc
                // in the CLI does not end it either): ask it once more to stop
                if still && (cli || w.bg_work(&sid)) { let _ = w.engines.write(&sid, &control(json!({ "subtype": "interrupt" })).to_string()); return }
                if still {
                    w.kill(&sid);
                    if let Some(s) = w.sess_mut(&sid) { let lt = s.convo.last_total; session::reduce(&mut s.convo, Ev::Result { error: false, interrupted: true, text: String::new(), cost: lt, ms: 0, turns: 0, usage: Usage::default(), windows: HashMap::new(), denials: vec![], model: None }, claude::now_ms()); s.convo.last_total = 0.0; }
                    w.team_turn_end_ex(&sid, false, true, cx); // killed after Stop: the task ends as stopped
                    cx.notify();
                }
            });
        }).detach();
    }
    /// Answer a permission request / question / plan that Claude is waiting on.
    pub fn answer_card(&mut self, sid: &str, id: &str, decision: Option<&str>, note: Option<String>, answers: Option<HashMap<String, String>>, cx: &mut Context<Self>) {
        let Some(card) = self.sess(sid).and_then(|s| s.convo.msgs.iter().find(|m| matches!(m, Msg::Perm { id: i, .. } | Msg::Ask { id: i, .. } | Msg::Plan { id: i, .. } if i == id)).cloned()) else { return };
        let ok = decision != Some("deny");
        // (0.10.0) Tern's own question (Docker set to Ask): the answer goes to the tool waiting for it
        if let Some(n) = crate::ui::terntools::docker_ask_n(id) {
            if !crate::core::db::mcp::web_waiting(n) { return }
            crate::core::db::mcp::web_reply(n, Ok(if ok { "allow" } else { "deny" }.into()));
            if let Some(s) = self.sess_mut(sid) {
                for m in s.convo.msgs.iter_mut() { if let Msg::Perm { id: i, state, note: nt, .. } = m { if i == id { *state = if ok { claude::PermState::Allowed } else { claude::PermState::Denied }; *nt = note.clone(); } } }
                let pending = s.convo.msgs.iter().any(|m| matches!(m, Msg::Perm { state: claude::PermState::Pending, .. } | Msg::Ask { state: claude::AskState::Pending, .. } | Msg::Plan { state: claude::PlanState::Pending, .. }));
                s.convo.status = if pending { Status::Waiting } else { Status::Working };
            }
            cx.notify(); return
        }
        let Some((response, new_mode)) = card_response(&card, decision, note.clone(), answers.clone()) else { return };
        if let Err(e) = self.write_line(sid, &json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": response } })) { self.flash(&e.chars().take(120).collect::<String>(), cx); return }
        let always = decision == Some("allowAlways");
        if let Some(s) = self.sess_mut(sid) {
            if let Some(m) = new_mode { s.mode = m.to_string(); }
            for m in s.convo.msgs.iter_mut() { match m {
                Msg::Ask { id: i, state, answers: a, .. } if i == id => { *state = claude::AskState::Answered; *a = Some(answers.clone().unwrap_or_default()); }
                Msg::Plan { id: i, state, feedback, .. } if i == id => { *state = if ok { claude::PlanState::Approved } else { claude::PlanState::Rejected }; *feedback = note.clone(); }
                Msg::Perm { id: i, state, note: n, .. } if i == id => { *state = if ok { claude::PermState::Allowed } else { claude::PermState::Denied }; *n = if always { Some("always".into()) } else { note.clone() }; }
                _ => {}
            } }
            let pending = s.convo.msgs.iter().any(|m| matches!(m, Msg::Perm { state: claude::PermState::Pending, .. } | Msg::Ask { state: claude::AskState::Pending, .. } | Msg::Plan { state: claude::PlanState::Pending, .. }));
            s.convo.status = if pending { Status::Waiting } else { Status::Working };
        }
        cx.notify();
    }
    pub fn set_mode(&mut self, sid: &str, mode: &str, cx: &mut Context<Self>) {
        let Some(s) = self.sess(sid) else { return };
        let cli = s.engine.as_deref() == Some("cli"); let live = self.chat.live.contains(sid);
        if cli && live && !is_busy(s) && self.bg_work(sid) { // switching means a restart, which waits for your OK
            let cur = s.mode.clone();
            if let Some(s) = self.sess_mut(sid) { s.pending_mode = (mode != cur).then(|| mode.to_string()); s.restart = mode != cur; }
            if mode != cur { self.chat.restart_wait.insert(sid.to_string()); }
            cx.notify(); return;
        }
        if cli && live && is_busy(s) { // the CLI keeps its mode until the turn ends; the chip shows both
            let cur = s.mode.clone();
            if let Some(s) = self.sess_mut(sid) { s.pending_mode = (mode != cur).then(|| mode.to_string()); s.restart = mode != cur; }
            cx.notify(); return;
        }
        if let Some(s) = self.sess_mut(sid) { s.mode = mode.to_string(); s.pending_mode = None; }
        cx.notify();
        if cli { // the CLI starts again in that mode (same conversation); a quick series of clicks restarts it once
            let generation = { let g = self.mode_gen.entry(sid.to_string()).or_insert(0); *g += 1; *g }; let sid = sid.to_string();
            cx.spawn(async move |w, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
                let _ = w.update(cx, |w, cx| {
                    if w.mode_gen.get(&sid) != Some(&generation) || !w.chat.live.contains(&sid) { return }
                    if w.sess(&sid).is_some_and(is_busy) { if let Some(s) = w.sess_mut(&sid) { s.restart = true; } } else { w.restart_session(&sid, cx); }
                });
            }).detach();
            return;
        }
        if live { let _ = self.write_line(sid, &control(json!({ "subtype": "set_permission_mode", "mode": mode }))); }
    }
    pub fn set_engine(&mut self, sid: &str, engine: &str, cx: &mut Context<Self>) {
        let Some(s) = self.sess(sid) else { return };
        if is_busy(s) { self.flash("Wait until Claude has finished, then switch", cx); return }
        if self.bg_work(sid) { self.flash("Claude still has background work running; switch when it is done", cx); return }
        if let Some(s) = self.sess_mut(sid) { s.engine = (engine == "cli").then(|| "cli".to_string()); s.cli_term = None; }
        self.kill(sid);
        self.flash(if engine == "cli" { "CLI engine: the real interactive claude runs behind this chat" } else { "Stream engine (claude -p)" }, cx);
    }
    /// Show or hide the real CLI behind a chat. Showing it starts the CLI when it is not running (a session not typed in
    /// yet, or one put to sleep): it used to say "Starting the CLI…" and wait for something else to start it.
    pub fn show_cli_term(&mut self, sid: &str, on: bool, cx: &mut Context<Self>) {
        if std::env::var("TERN_DEBUG").is_ok() { eprintln!("show_cli_term {sid} {on}"); }
        if let Some(s) = self.sess_mut(sid) { s.cli_term = on.then(|| "manual".to_string()); }
        if on && self.sess(sid).is_some_and(|s| s.engine.as_deref() == Some("cli")) {
            self.touch(sid);
            if let Err(e) = self.ensure_live(sid) { self.chat.cli_start_err.insert(sid.to_string(), e); } else { self.chat.cli_start_err.remove(sid); }
        }
        cx.notify();
    }
    /// (0.14.1) The one answer to "what does this session's Claude start with": its own model and effort, else the app's
    /// defaults (`core::models::start_model`). Every start of its Claude (a message, a resume after a restart or an
    /// update, a restart for a new effort or mode, its hidden helper, the CLI engine, a machine) uses it.
    pub fn start_choice(&self, sid: &str) -> (Option<String>, Option<String>) {
        let st = &self.saved.settings;
        let s = self.sess(sid);
        (crate::core::models::start_model(s.and_then(|s| s.model_pref.as_deref()), &st.model), crate::core::models::start_effort(s.and_then(|s| s.effort.as_deref()), &st.effort))
    }
    /// (0.14.1) The model a session shows (chip, /model, tern_sessions): what Claude Code reports running, else what it
    /// starts with; None: Default (Claude Code decides, not started yet).
    pub fn session_model(&self, sid: &str) -> Option<String> {
        let running = self.sess(sid).and_then(|s| s.convo.model.clone());
        crate::core::models::shown(running.as_deref(), self.start_choice(sid).0.as_deref())
    }
    /// Choose a session's model (/model, the picker, Claude's tools). The choice is kept at once (every later start uses
    /// it); a running Claude is told, and the choice is said once Claude Code confirms it, or that it applies from the
    /// next start when it does not.
    pub fn set_model(&mut self, sid: &str, alias: &str, cx: &mut Context<Self>) {
        // (0.14.1) Default picked on purpose is a choice too ("default": Claude Code decides), never "no choice", which
        // would start with the app's default
        let new = if alias.trim().is_empty() { "default".to_string() } else { alias.trim().to_string() };
        use crate::core::models::Change;
        // (0.14.0) what runs is unknown until Claude Code says it again (its next reply): until then the choice shows
        if let Some(s) = self.sess_mut(sid) { if !s.model_pref.as_deref().is_some_and(|p| crate::core::models::same(p, &new)) { s.convo.model = None; } s.model_pref = Some(new.clone()); }
        self.persist();
        // not running: the choice is its next start's
        if !self.chat.live.contains(sid) { self.model_change_to(sid, Change::Confirmed(new), cx); return }
        if self.sess(sid).is_some_and(|s| s.engine.as_deref() == Some("cli")) { self.restart_session(sid, cx); self.model_change_to(sid, Change::Confirmed(new), cx); return }
        self.chat.model_fixed.insert(sid.to_string());
        self.model_change_to(sid, Change::Requested(new.clone()), cx);
        let rx = self.ctl(sid, "set_model", json!({ "model": new }));
        let sid = sid.to_string();
        cx.spawn(async move |w, cx| { let ok = confirmed(rx, cx).await; let _ = w.update(cx, |w, cx| {
            // (a newer request meanwhile has its own answer)
            if w.chat.model_change.get(&sid) != Some(&Change::Requested(new.clone())) { return }
            w.model_change_to(&sid, if ok { Change::Confirmed(new) } else { Change::NotConfirmed(new) }, cx);
        }); }).detach();
    }
    /// A model change moves on: kept by session, said in a toast.
    fn model_change_to(&mut self, sid: &str, c: crate::core::models::Change, cx: &mut Context<Self>) {
        self.flash(&c.said(), cx);
        self.chat.model_change.insert(sid.to_string(), c);
        cx.notify();
    }
    /// (0.14.1) Claude Code said which model answers (its own report: each reply's `model`). When it is not the
    /// session's choice (a start that came back on another model, or Claude Code switching by itself, as it does
    /// without a word when a model's usage limit is reached), the chat says so plainly, once per change; and Claude
    /// Code is asked once per start to use the session's model again (said when it confirms).
    fn model_check(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(running) = self.sess(sid).and_then(|s| s.convo.model.clone()) else { return };
        let Some(chosen) = self.start_choice(sid).0 else { return };
        if crate::core::models::runs(&chosen, &running) { self.chat.model_said.remove(sid); return }
        if self.chat.model_said.get(sid).is_some_and(|m| crate::core::models::same(m, &running)) { return }
        self.chat.model_said.insert(sid.to_string(), running.clone());
        let (r, c) = (crate::core::models::short(&running), crate::core::models::short(&chosen));
        if let Some(s) = self.sess_mut(sid) { s.convo.msgs.push(Msg::Notice { text: format!("Claude Code switched to {r}: this session's model is {c}. Claude Code gave no reason (a usage limit of {c} is the usual one: /usage)") }); }
        if !self.chat.live.contains(sid) || !self.chat.model_fixed.insert(sid.to_string()) { cx.notify(); return }
        // the CLI engine takes a model only at its start: it starts again with it (after this turn when busy)
        if self.sess(sid).is_some_and(|s| s.engine.as_deref() == Some("cli")) {
            let busy = self.sess(sid).is_some_and(is_busy);
            if let Some(s) = self.sess_mut(sid) { s.convo.msgs.push(Msg::Notice { text: format!("Claude starts again with {c}") }); if busy { s.restart = true; } }
            if !busy { self.restart_session(sid, cx); }
            return
        }
        let rx = self.ctl(sid, "set_model", json!({ "model": chosen }));
        let sid = sid.to_string();
        cx.spawn(async move |w, cx| { let ok = confirmed(rx, cx).await; let _ = w.update(cx, |w, cx| {
            let text = if ok { format!("Asked Claude Code to use {c} again: it confirmed (the next answers say which model answers)") } else { format!("Claude Code did not take {c}: it applies from the next start") };
            if let Some(s) = w.sess_mut(&sid) { s.convo.msgs.push(Msg::Notice { text }); }
            cx.notify();
        }); }).detach();
    }
    pub fn set_effort(&mut self, sid: &str, effort: &str, cx: &mut Context<Self>) {
        let live = self.chat.live.contains(sid); let busy = self.sess(sid).is_some_and(is_busy);
        // (0.14.1) Default picked on purpose is a choice ("default"), not "none" (which starts with the app's default)
        if let Some(s) = self.sess_mut(sid) { s.effort = Some(if effort.trim().is_empty() { "default".to_string() } else { effort.to_string() }); s.restart = live; }
        if live && !busy { if self.bg_work(sid) { self.chat.restart_wait.insert(sid.to_string()); cx.notify(); return } self.kill(sid); if let Some(s) = self.sess_mut(sid) { s.restart = false; } }
        else if live { self.flash("Effort applies from the next message", cx); }
    }
    /// Start Claude again with the same conversation (--resume): tools, MCP servers, plugins, settings reload. When it
    /// may still have background work running (a shell, an agent), it waits for your OK instead, as the work would stop.
    /// Trust this folder (the card): Claude Code's own question, answered Yes; then Claude restarts to use the folder's settings.
    pub fn trust_folder(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(cwd) = self.chat.untrusted.get(sid).cloned() else { return };
        if !self.chat.trusting.insert(sid.to_string()) { return }
        let sid = sid.to_string(); cx.notify();
        cx.spawn(async move |w, cx| {
            let c2 = cwd.clone();
            let r = cx.background_executor().spawn(async move { crate::core::trust::trust_folder(&c2) }).await;
            let _ = w.update(cx, |w, cx| {
                w.chat.trusting.remove(&sid);
                match r {
                    Ok(()) => { w.chat.untrusted.retain(|_, c| *c != cwd); w.flash("Folder trusted: Claude restarts with its settings", cx); w.restart_session(&sid, cx); }
                    Err(e) => w.flash(&format!("Not trusted: {e}"), cx),
                }
                cx.notify();
            });
        }).detach();
    }
    pub fn restart_session(&mut self, sid: &str, cx: &mut Context<Self>) {
        if self.chat.live.contains(sid) && self.bg_work(sid) {
            if let Some(s) = self.sess_mut(sid) { s.restart = true; }
            self.chat.restart_wait.insert(sid.to_string()); cx.notify(); return
        }
        self.restart_now(sid, cx);
    }
    /// Background work the running Claude may still be doing: a shell or agent it started in the background, a task it
    /// reports, or an agent still working. (Counted from when the process started; a finished one may still count,
    /// which only means you are asked first.)
    pub fn bg_work(&self, sid: &str) -> bool {
        let Some(s) = self.sess(sid) else { return false };
        if !self.chat.live.contains(sid) { return false }
        if !s.convo.tasks.is_empty() { return true }
        // a task Claude Code reports (stream engine) is exact: working until it says it ended. A background shell with no
        // reports (the CLI engine does not send them) counts as working, to be safe.
        fn bg(m: &Msg) -> bool { match m { Msg::Tool(t) => (match &t.agent {
            // a named agent (a teammate) lives in the process even when idle, waiting for messages
            Some(a) => a.status == claude::AgentStatus::Running || (t.is_agent() && t.input.as_ref().is_some_and(|i| i["name"].as_str().is_some_and(|n| !n.is_empty()))),
            None => t.input.as_ref().is_some_and(|i| i["run_in_background"].as_bool() == Some(true)),
        }) || t.kids.iter().any(bg), _ => false } }
        let from = self.chat.proc_from.get(sid).copied().unwrap_or(0).min(s.convo.msgs.len());
        s.convo.msgs[from..].iter().any(bg)
    }
    /// Restart now, even if background work stops with it (you said so).
    pub fn restart_now(&mut self, sid: &str, cx: &mut Context<Self>) {
        self.chat.restart_wait.remove(sid);
        self.kill(sid);
        if let Some(s) = self.sess_mut(sid) { s.restart = false; s.convo.status = Status::Idle; if let Some(m) = s.pending_mode.take() { s.mode = m; } }
        let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let _ = w.update(cx, |w, cx| match w.ensure_live(&sid) {
                Ok(()) => w.flash("Claude restarted — same conversation, tools and settings reloaded", cx),
                Err(e) => w.flash(&format!("Restart failed: {}", e.chars().take(80).collect::<String>()), cx),
            });
        }).detach();
        cx.notify();
    }
    pub fn background_tool(&mut self, sid: &str, tool_use_id: &str, cx: &mut Context<Self>) {
        if self.sess(sid).is_some_and(|s| s.engine.as_deref() == Some("cli")) { let _ = self.engines.keys(sid, "\x02"); self.flash("Sent Ctrl+B to the CLI (run in the background)", cx); return }
        let rx = self.ctl(sid, "background_tasks", json!({ "tool_use_id": tool_use_id }));
        cx.spawn(async move |w, cx| { let r = rx.await; let _ = w.update(cx, |w, cx| match r { Ok(Ok(v)) => w.flash(if v["backgrounded"].as_bool() == Some(true) { "Running in the background" } else { "That command is not running any more" }, cx), Ok(Err(e)) => w.flash(&e, cx), _ => {} }); }).detach();
    }
    /// Take queued messages back before Claude reads them (↑ in an empty box, or Edit / ✕ on one): Claude Code withdraws
    /// each (cancel_async_message) and says whether it could; one it already took in stays and you are told.
    /// `which`: one message (by its id) or all; `to_box`: put the text back in the message box to edit.
    pub fn take_back(&mut self, sid: &str, which: Option<String>, to_box: bool, cx: &mut Context<Self>) {
        // (0.11.1) each message as it is now: Claude Code's own word that it was withdrawn can take it out of the queue
        // before the answer arrives, and its text must still come back to the box
        let ids: Vec<(String, crate::core::session::Queued)> = self.sess(sid).map(|s| s.convo.queued.iter().filter(|q| which.as_ref().is_none_or(|w| *w == q.uuid)).map(|q| (q.uuid.clone(), q.clone())).collect()).unwrap_or_default();
        for (uuid, q) in ids {
            self.taking_back.insert(uuid.clone(), q);
            let rx = self.ctl(sid, "cancel_async_message", json!({ "message_uuid": uuid }));
            let sid = sid.to_string();
            cx.spawn(async move |w, cx| {
                let withdrawn = matches!(rx.await, Ok(Ok(v)) if v["cancelled"] == true);
                let _ = w.update(cx, |w, cx| w.taken_back(&sid, &uuid, withdrawn, to_box, cx));
            }).detach();
        }
    }
    /// Claude Code answered a take-back: withdrawn (out of the queue, back in the box if asked) or already taken in.
    pub fn taken_back(&mut self, sid: &str, uuid: &str, withdrawn: bool, to_box: bool, cx: &mut Context<Self>) {
        if !withdrawn { self.taking_back.remove(uuid); if self.sess(sid).is_some_and(|s| s.convo.queued.iter().any(|q| q.uuid == uuid)) { self.flash("Claude has already read that message", cx); } return }
        let kept = self.taking_back.remove(uuid);
        let Some(q) = self.sess_mut(sid).and_then(|s| { let i = s.convo.queued.iter().position(|q| q.uuid == uuid)?; Some(s.convo.queued.remove(i)) }).or(kept) else { return };
        if to_box {
            let cur = self.draft(sid);
            let text = if cur.trim().is_empty() { q.text } else { format!("{}\n{}", cur.trim_end(), q.text) };
            if let Some(u) = self.panes_ui.get_mut(sid) { u.imgs.extend(q.images); }
            self.set_draft(sid, text, cx);
        }
        cx.notify();
    }
    pub fn stop_task(&mut self, sid: &str, task_id: &str, cx: &mut Context<Self>) {
        let rx = self.ctl(sid, "stop_task", json!({ "task_id": task_id }));
        cx.spawn(async move |w, cx| { if let Ok(Err(e)) = rx.await { let _ = w.update(cx, |w, cx| w.flash(&e, cx)); } }).detach();
    }
    /// Ctrl+X Ctrl+S: interrupt and send this message now instead of queueing it.
    pub fn send_now(&mut self, sid: &str, text: String, cx: &mut Context<Self>) {
        if !self.sess(sid).is_some_and(is_busy) { self.send(text, Some(sid.to_string()), vec![], cx); return }
        self.stop(sid, cx); let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            for _ in 0..50 { cx.background_executor().timer(std::time::Duration::from_millis(100)).await; if w.read_with(cx, |w, _| !w.sess(&sid).is_some_and(is_busy)).unwrap_or(true) { break } }
            let _ = w.update(cx, |w, cx| w.send(text, Some(sid), vec![], cx));
        }).detach();
    }
    /// `!command`: run it in the session's folder and show the output as a tool card (Claude is not involved).
    pub fn run_shell_in_chat(&mut self, sid: &str, cmd: String, cx: &mut Context<Self>) {
        let id = format!("sh-{}", store::uid()); let cwd = self.cwd_for(sid);
        let card = |st: ToolState, result: Option<String>| Msg::Tool(Box::new(Tool { raw: None, id: id.clone(), name: "Bash".into(), summary: format!("!{cmd}"), input: Some(json!({ "command": cmd })), diff: None, state: st, result, t0: Some(claude::now_ms()), ms: None, open: false, agent: None, kids: vec![] }));
        if let Some(s) = self.sess_mut(sid) { s.convo.msgs.push(Msg::User { text: format!("!{cmd}"), images: vec![] }); s.convo.msgs.push(card(ToolState::Run, None)); }
        cx.notify();
        let (sid, c2) = (sid.to_string(), cmd.clone());
        cx.spawn(async move |w, cx| {
            let out = cx.background_executor().spawn(async move { files::shell_exec(&cwd, &c2).unwrap_or_else(|e| format!("Error: {e}")) }).await;
            let _ = w.update(cx, |w, cx| { if let Some(s) = w.sess_mut(&sid) { for m in s.convo.msgs.iter_mut() { if let Msg::Tool(t) = m { if t.id == id { t.state = ToolState::Done; t.result = Some(if out.trim().is_empty() { "(no output)".into() } else { out.trim().to_string() }); } } } } cx.notify(); });
        }).detach();
    }
    /// Branch the conversation (claude --fork-session): a new session continuing from this one's history.
    pub fn fork_session(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(s) = self.sess(sid).cloned() else { return };
        if s.convo.cli_id.is_none() { self.flash("Nothing to fork yet", cx); return }
        let mut f = blank(self, format!("↳ {}", s.title).chars().take(32).collect());
        let msgs: Vec<Msg> = s.convo.msgs.iter().filter(|m| !matches!(m, Msg::Checkpoint { .. })).cloned().collect();
        f.convo.msgs = msgs[msgs.len().saturating_sub(200)..].to_vec(); f.convo.cli_id = s.convo.cli_id.clone(); f.fork = true; f.mode = s.mode.clone(); f.model_pref = s.model_pref.clone();
        f.effort = s.effort.clone(); f.cwd = s.cwd.clone(); f.wt = s.wt.clone(); f.convo.usage = s.convo.usage; f.convo.ctx = s.convo.ctx; f.convo.window = s.convo.window; f.convo.info = s.convo.info.clone(); f.engine = s.engine.clone();
        let id = f.id.clone();
        if let Some(p) = self.saved.projects.iter_mut().find(|p| p.sessions.iter().any(|x| x.id == sid)) { p.sessions.push(f); }
        self.set_session(&id, cx); self.show_claude = true;
    }
    pub fn resume_session(&mut self, cli_id: &str, title: &str, msgs: Vec<Msg>, cwd: &str, cx: &mut Context<Self>) {
        if let Some(open) = self.project().and_then(|p| p.sessions.iter().find(|x| x.convo.cli_id.as_deref() == Some(cli_id)).map(|x| x.id.clone())) { self.set_session(&open, cx); return }
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let mut s = blank(self, title.chars().take(32).collect()); s.convo.msgs = msgs; s.convo.cli_id = Some(cli_id.to_string());
        let c = cwd.trim_end_matches('/'); s.cwd = (c != root && !c.is_empty()).then(|| c.to_string());
        let id = s.id.clone();
        if let Some(p) = self.project_mut() { p.sessions.push(s); }
        self.set_session(&id, cx); self.show_claude = true;
    }
    /// Go back to just before one of your messages (and optionally put the files back as they were then).
    pub fn rewind_session(&mut self, sid: &str, idx: usize, with_files: bool, cx: &mut Context<Self>) {
        let Some(s) = self.sess(sid).cloned() else { return };
        let Some(Msg::User { text: target, .. }) = s.convo.msgs.get(idx).cloned() else { return };
        let keep = s.convo.msgs[..idx].iter().filter(|m| matches!(m, Msg::User { text, .. } if !text.starts_with('!'))).count();
        if with_files {
            let cps: Vec<usize> = s.convo.msgs.iter().enumerate().filter(|(i, m)| *i > idx && matches!(m, Msg::Checkpoint { restored: false, .. })).map(|(i, _)| i).rev().collect();
            for i in cps { self.restore_checkpoint(sid, i, cx); }
        }
        let mut cli = s.convo.cli_id.clone();
        if let Some(id) = &s.convo.cli_id { match files::rewind(&self.cwd_for(sid), id, keep) { Ok(n) => cli = Some(n), Err(e) => { self.flash(&format!("Could not rewind: {}", e.chars().take(80).collect::<String>()), cx); return } } }
        self.kill(sid);
        if let Some(x) = self.sess_mut(sid) { x.convo.cli_id = cli; x.convo.msgs.truncate(idx); x.convo.status = Status::Idle; x.queue.clear(); x.convo.todos = None; x.convo.last_total = 0.0; x.fork = false; }
        self.set_draft(sid, target, cx);
        self.flash(if with_files { "Rewound conversation and files" } else { "Rewound conversation" }, cx);
    }
    pub fn restore_checkpoint(&mut self, sid: &str, idx: usize, cx: &mut Context<Self>) {
        let cwd = self.cwd_for(sid);
        let Some(Msg::Checkpoint { before, restored, safety, .. }) = self.sess(sid).and_then(|s| s.convo.msgs.get(idx).cloned()) else { return };
        let r = if restored { files::checkpoint_restore(cwd, safety.unwrap_or_default()) } else { files::checkpoint_restore(cwd, before) };
        match r {
            Ok(sf) => {
                if let Some(s) = self.sess_mut(sid) { if let Some(Msg::Checkpoint { restored: r, safety: s2, .. }) = s.convo.msgs.get_mut(idx) { *r = !restored; *s2 = if restored { None } else { Some(sf) }; } }
                self.reload_clean(cx); self.refresh_git();
                self.flash(if restored { "Restore undone" } else { "Files restored to before this turn" }, cx);
            }
            Err(e) => self.flash(&e.chars().take(160).collect::<String>(), cx),
        }
    }
    pub fn new_worktree_session(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project().cloned() else { return };
        // on another machine: the session shows at once, its worktree is made there (off this window's thread) and
        // kept with the session there
        if crate::core::remote::is_remote(&p.root) {
            // the session appears once its worktree is there (nothing can be sent to it in the main checkout first)
            let sid = crate::core::store::uid();
            let (root, name, s2) = (p.root.clone(), format!("session {}", p.sessions.len() + 1), sid.clone());
            self.flash("Making its worktree on the other machine…", cx);
            cx.spawn(async move |w, cx| {
                let r = cx.background_executor().spawn(async move { crate::core::remote::wt::create_for(&root, &name, &s2) }).await;
                let _ = w.update(cx, |w, cx| match r {
                    Ok(wt) => {
                        let id = w.new_session(cx);
                        // it takes the id its worktree is kept under on the machine
                        if let Some(q) = w.project_mut() {
                            for s in q.sessions.iter_mut().filter(|s| s.id == id) { s.id = sid.clone(); s.title = wt.branch.trim_start_matches("tern/").chars().take(24).collect(); s.wt = Some(wt.clone()); }
                            for x in q.panes.iter_mut().filter(|x| **x == id) { *x = sid.clone(); }
                            if q.active_session.as_deref() == Some(id.as_str()) { q.active_session = Some(sid.clone()); }
                        }
                        w.chat.dirty = true; cx.notify();
                    }
                    Err(e) => { w.flash(&e.trim_start_matches("fatal: ").chars().take(160).collect::<String>(), cx); }
                });
            }).detach();
            return
        }
        match crate::core::remote::wt::create(&p.root, &format!("session {}", p.sessions.len() + 1)) {
            Ok(w) => { let id = self.new_session(cx); if let Some(s) = self.sess_mut(&id) { s.title = w.branch.trim_start_matches("tern/").chars().take(24).collect(); s.wt = Some(store::Worktree { path: w.path, branch: w.branch, base: w.base, base_sha: w.base_sha, merged: false }); } }
            Err(e) => self.flash(&e.trim_start_matches("fatal: ").chars().take(160).collect::<String>(), cx),
        }
    }
    /// Merge a worktree session's branch into its base, off the UI thread (git hooks can take a while); `done` hears
    /// whether it merged.
    pub fn wt_merge_then(&mut self, sid: &str, cx: &mut Context<Self>, done: impl FnOnce(&mut Self, Result<(), String>, &mut Context<Self>) + 'static) {
        let Some((root, s)) = self.proj_of(sid).map(|p| p.root.clone()).zip(self.sess(sid).cloned()) else { done(self, Err("No such session".into()), cx); return };
        let Some(wt) = s.wt.clone() else { done(self, Err("It has no worktree".into()), cx); return };
        if !self.agents.busy.insert(format!("merge-{sid}")) { done(self, Err("It is being merged already".into()), cx); return }
        self.flash(&format!("Merging into {}…", wt.base), cx);
        let sid = sid.to_string(); let (path, branch, msg) = (wt.path.clone(), wt.branch.clone(), format!("Tern: {}", s.title));
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::remote::wt::merge(&root, &path, &branch, &msg) }).await;
            let _ = w.update(cx, |w, cx| {
                w.agents.busy.remove(&format!("merge-{sid}"));
                let r = match r {
                    Ok(_) => { if let Some(x) = w.sess_mut(&sid) { if let Some(m) = x.wt.as_mut() { m.merged = true; } } w.flash(&format!("Merged into {}", wt.base), cx); w.reload_clean(cx); w.refresh_git(); Ok(()) }
                    Err(e) => { w.flash(&e.chars().take(200).collect::<String>(), cx); Err(e) }
                };
                done(w, r, cx); cx.notify();
            });
        }).detach();
    }
    pub fn wt_discard(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some((root, wt)) = self.proj_of(sid).map(|p| p.root.clone()).zip(self.sess(sid).and_then(|s| s.wt.clone())) else { return };
        // (off this window's thread: on another machine it is a call there)
        cx.background_executor().spawn(async move { let _ = crate::core::remote::wt::remove(&root, &wt.path, &wt.branch); }).detach();
        self.close_session(sid, cx); self.flash("Worktree discarded", cx);
    }
    pub fn set_session_cwd(&mut self, sid: &str, cwd: Option<String>, cx: &mut Context<Self>) {
        let Some(root) = self.proj_of(sid).map(|p| p.root.clone()) else { return };
        let Some(s) = self.sess(sid) else { return }; if s.wt.is_some() { return }
        let next = cwd.map(|c| c.trim_end_matches('/').to_string()).filter(|c| c != &root);
        if next == s.cwd { return }
        let label = next.clone().unwrap_or(root.clone());
        if let Some(s) = self.sess_mut(sid) { if s.convo.cli_id.is_some() { s.convo.msgs.push(Msg::Text { text: format!("Working folder is now **{label}** — this starts a new Claude conversation there."), streaming: false, open: false }); } s.cwd = next; s.convo.cli_id = None; }
        self.flash(&format!("Claude now works in {}", label.rsplit('/').next().unwrap_or("")), cx);
    }
    pub fn add_dir(&mut self, sid: &str, dir: &str, cx: &mut Context<Self>) {
        if let Some(s) = self.sess_mut(sid) { if !s.add_dirs.iter().any(|d| d == dir) { s.add_dirs.push(dir.to_string()); } }
        self.restart_session(sid, cx);
    }
    pub fn set_draft(&mut self, sid: &str, text: String, cx: &mut Context<Self>) {
        self.chat.drafts.insert(sid.to_string(), text.clone());
        if let Some(ui) = self.panes_ui.get(sid) { ui.pending_text.replace(Some(text)); }
        cx.notify();
    }

    // ---------------------------------------------------------------- events from Claude
    pub fn on_engine(&mut self, id: String, ev: EngineEv, window: &mut Window, cx: &mut Context<Self>) {
        if std::env::var("TERN_DEBUG").is_ok() { match &ev { EngineEv::Line(l) => eprintln!("[{id}] line {}", l.chars().take(300).collect::<String>()), EngineEv::Stderr(e) => eprintln!("[{id}] stderr {e}"), EngineEv::Exited(c) => eprintln!("[{id}] exit {c}"), EngineEv::Screen(b) => eprintln!("[{id}] screen {} bytes", b.len()) } }
        let line = match ev {
            EngineEv::Screen(b) => { let p = self.chat.screens.entry(id.clone()).or_insert_with(|| vt100::Parser::new(40, 120, 2000)); p.process(&b); if std::env::var("TERN_DEBUG").is_ok() { let _ = std::fs::write("/tmp/tern-native-screen.txt", p.screen().contents()); }
                // the CLI's screen changes many times a second while it works; redraw only when it is on screen (>_)
                if self.sess(&id).is_some_and(|s| s.cli_term.is_some()) { cx.notify(); } return }
            EngineEv::Line(l) => l,
            EngineEv::Stderr(e) => {
                if id.ends_with("~helper") { return }
                // not trusted yet: a card offers to trust the folder (it is not an error)
                if crate::core::trust::is_untrusted_notice(&e) { if let Some(cwd) = self.proj_of(&id).zip(self.sess(&id)).map(|(p, s)| cwd_of(p, Some(s))) { self.chat.untrusted.insert(id.clone(), cwd); } let rest: Vec<&str> = e.lines().filter(|l| !crate::core::trust::is_untrusted_notice(l)).collect(); if rest.iter().all(|l| l.trim().is_empty()) { cx.notify(); return } }
                let t = e.trim(); if !t.is_empty() { let t: String = t.chars().take(400).collect(); if let Some(s) = self.sess_mut(&id) { s.convo.msgs.push(Msg::Error { text: t }); } }
                cx.notify(); return
            }
            EngineEv::Exited(_) => {
                if id.ends_with("~helper") { self.chat.helpers.remove(&id); return }
                self.chat.live.remove(&id);
                let mut crashed = false;
                let planned = self.chat.intentional_stop.remove(&id);
                if let Some(s) = self.sess_mut(&id) {
                    s.convo.last_total = 0.0;
                    // messages Claude had not taken in yet: kept, to be sent again
                    for q in std::mem::take(&mut s.convo.queued) { s.queue.push(q.text); }
                    if is_busy(s) && !planned { crashed = true; s.convo.status = Status::Error; s.convo.msgs.push(Msg::Error { text: "Claude stopped unexpectedly. Send another message to resume the conversation.".into() }); }
                }
                if crashed { self.team_task_died(&id, "Its Claude stopped unexpectedly (the process ended). Send the task again to redo it.", cx); }
                cx.notify(); return
            }
        };
        // (0.9.1) Claude is about to edit a file: Local History keeps it as it is, labelled (core/localhistory.rs)
        if line.contains("\"tool_use\"") { if let Some(root) = self.proj_of(&id).map(|p| p.root.clone()) { crate::core::localhistory::claude_line(&line, &root); } }
        if line.contains("\"control_response\"") {
            if let Ok(j) = serde_json::from_str::<Value>(&line) {
                let rid = j["response"]["request_id"].as_str().unwrap_or("").to_string();
                if let Some(w) = self.chat.ctl_wait.remove(&rid) {
                    let _ = w.send(if j["response"]["subtype"] == "success" { Ok(j["response"]["response"].clone()) } else { Err(j["response"]["error"].as_str().unwrap_or("failed").to_string()) });
                    return
                }
            }
        }
        if id.ends_with("~helper") { return }
        if self.proj_of(&id).is_none() { return }
        // a session on another machine, shown on several devices: what another device wrote, and Claude's count
        if line.starts_with("{\"type\":\"tern_echo\"") { self.remote_echo(&id, &line); cx.notify(); return }
        if line.starts_with("{\"type\":\"tern\",\"what\":\"gap\"") {
            // what comes next (a new Claude's output from its start) says again whether it works
            if let Some(s) = self.sess_mut(&id) { if s.convo.status == Status::Working { s.convo.status = Status::Idle; } }
            self.remote_reload(&id, cx); return
        }
        // joined a session there: if whole messages came since its transcript was read here, it is read again
        if line.starts_with("{\"type\":\"tern\",\"what\":\"joined\"") {
            let rev = serde_json::from_str::<Value>(&line).ok().and_then(|j| j["rev"].as_u64()).unwrap_or(0);
            let behind = self.sess(&id).is_some_and(|s| rev > s.remote_rev);
            if let Some(s) = self.sess_mut(&id) { s.remote_rev = s.remote_rev.max(rev); }
            if behind { self.remote_reload(&id, cx); }
            return
        }
        if crate::core::remote::is_remote(&self.cwd_for(&id)) && crate::core::remote::proto::turn_line(&line) { if let Some(s) = self.sess_mut(&id) { s.remote_rev += 1; } }
        if !self.chat.cli_ready.contains(&id) && line.contains("\"subtype\":\"init\"") { // the CLI is up: send what waited
            self.chat.cli_ready.insert(id.clone());
            for l in self.chat.cli_pending.remove(&id).unwrap_or_default() { let _ = self.engines.write(&id, &l); }
        }
        self.touch(&id);
        let cwd = self.cwd_for(&id); let cli = self.sess(&id).is_some_and(|s| s.engine.as_deref() == Some("cli"));
        for ev in claude::parse(&line, &cwd) { if cli { self.cli_queue(&id, ev, cx); } else { self.apply_ev(&id, ev, window, cx); } }
        cx.notify();
    }
    fn is_dup_text(&self, id: &str, ev: &Ev) -> bool {
        let Ev::Blocks { blocks, parent: None, .. } = ev else { return false };
        let [Msg::Text { text, .. }] = blocks.as_slice() else { return false };
        let Some(s) = self.sess(id) else { return false };
        if s.convo.msgs.iter().any(|m| matches!(m, Msg::Text { open: true, .. })) { return false }
        let last_user = s.convo.msgs.iter().rposition(|m| matches!(m, Msg::User { .. })).map(|i| i + 1).unwrap_or(0);
        s.convo.msgs[last_user..].iter().any(|m| matches!(m, Msg::Text { text: t, .. } if t.trim() == text.trim()))
    }
    /// CLI engine: a paragraph the CLI logged whole is written out quickly (like streaming), keeping later events in order.
    fn cli_queue(&mut self, id: &str, ev: Ev, cx: &mut Context<Self>) {
        self.chat.cli_q.entry(id.to_string()).or_default().push_back(ev);
        if !self.chat.cli_busy.insert(id.to_string()) { return }
        let id = id.to_string();
        cx.spawn(async move |w, cx| {
            loop {
                let next = w.update(cx, |w, _| w.chat.cli_q.get_mut(&id).and_then(|q| q.pop_front())).ok().flatten();
                let Some(next) = next else { break };
                if w.read_with(cx, |w, _| w.is_dup_text(&id, &next)).unwrap_or(false) { continue }
                let text = match &next { Ev::Blocks { blocks, parent: None, streamed: false, .. } if blocks.len() == 1 => if let Msg::Text { text, .. } = &blocks[0] { text.clone() } else { String::new() }, _ => String::new() };
                if !text.is_empty() {
                    let _ = w.update(cx, |w, cx| { if let Some(s) = w.sess_mut(&id) { session::reduce(&mut s.convo, Ev::Start { block: claude::Block::Text, id: None, name: None }, claude::now_ms()); } cx.notify(); });
                    let chars: Vec<char> = text.chars().collect();
                    let total = (chars.len() * 3).clamp(120, 900); let steps = (total / 16).max(1); let size = chars.len().div_ceil(steps).max(1);
                    // the effect never holds the chat back: once anything else is waiting (a tool, the end of the turn, a
                    // question), the rest of the paragraph is written at once, so the chat is never behind the CLI
                    let mut at = 0;
                    while at < chars.len() {
                        let behind = w.read_with(cx, |w, _| w.chat.cli_q.get(&id).is_some_and(|q| !q.is_empty())).unwrap_or(true);
                        let end = if behind { chars.len() } else { (at + size).min(chars.len()) };
                        let piece: String = chars[at..end].iter().collect(); at = end;
                        let _ = w.update(cx, |w, cx| { if let Some(s) = w.sess_mut(&id) { session::reduce(&mut s.convo, Ev::Delta { block: claude::Block::Text, text: piece }, claude::now_ms()); } cx.notify(); });
                        if at < chars.len() { cx.background_executor().timer(std::time::Duration::from_millis(16)).await; }
                    }
                    let _ = w.update(cx, |w, _| { if let Some(s) = w.sess_mut(&id) { session::reduce(&mut s.convo, Ev::Stop, claude::now_ms()); } });
                }
                let _ = w.update_in(cx, |w, window, cx| { w.apply_ev(&id, next, window, cx); cx.notify(); });
            }
            let _ = w.update(cx, |w, _| { w.chat.cli_busy.remove(&id); });
        }).detach();
    }
    /// One event into the session, and what follows from it: files touched, notifications, end of turn.
    pub fn apply_ev(&mut self, id: &str, ev: Ev, _window: &mut Window, cx: &mut Context<Self>) {
        if self.sess(id).is_some_and(|s| s.engine.as_deref() == Some("cli")) && self.is_dup_text(id, &ev) { return }
        if let Ev::Rate { five, week } = &ev {
            let Some(acct) = self.proj_of(id).map(|p| self.acct_id(p)) else { return };
            let r = self.chat.rates.entry(acct).or_default();
            if five.is_some() { r.five = five.clone(); } if week.is_some() { r.week = week.clone(); }
            return
        }
        let name = self.proj_of(id).map(|p| p.name.clone()).unwrap_or_default();
        let wt = self.sess(id).is_some_and(|s| s.wt.is_some());
        let focused = cx.windows().iter().any(|_| self.window_active);
        let mut after: Option<(bool, bool)> = None;
        // Claude's database change on a connection set to Auto: Tern answers the question itself (no card to click)
        // a session on a machine that answers Auto questions itself: left to it (one answer, by its rules)
        let machine_answers = crate::core::remote::split(&self.cwd_for(id)).is_some_and(|(m, _)| crate::core::remote::link(m).is_ok_and(|l| l.has("auto_answers")));
        let db_auto = if machine_answers { None } else { match &ev { Ev::Perm { request_id, tool, input, .. } if tool == "mcp__tern-db__db_execute" => {
            let key = input["connection"].as_str().unwrap_or("");
            let conns: Vec<crate::core::db::config::DbConn> = self.proj_of(id).map(|p| self.db_conns_of(p)).unwrap_or_default();
            let c = conns.iter().find(|c| c.id == key).or_else(|| conns.iter().find(|c| c.name.eq_ignore_ascii_case(key))).or_else(|| (conns.len() == 1).then(|| &conns[0]));
            c.filter(|c| c.allow.auto_for_in(c.engine, input["sql"].as_str().unwrap_or(""))).map(|_| request_id.clone()) }
            // (0.10.0) the session's own machine's Docker switch, not the one of the project in view
            Ev::Perm { request_id, tool, .. } if (tool == "mcp__tern-db__docker_exec" || tool == "mcp__tern-db__docker_action") && self.dk_allow_at(&self.cwd_for(id)).change == 2 => Some(request_id.clone()),
            _ => None } };
        if let Ev::Blocks { touched, .. } = &ev { if !touched.is_empty() { let t = touched.clone(); self.team_touch(id, &t, cx); } }
        if let Ev::Perm { tool, input, .. } = &ev { if tool == "ExitPlanMode" { let plan = input["plan"].as_str().unwrap_or("").to_string(); self.team_plan(id, &plan, cx); } }
        match &ev {
            Ev::Blocks { touched, .. } if !touched.is_empty() && !wt => {
                if let Some(p) = self.proj_of(id).map(|p| p.id.clone()) { if let Some(pm) = self.saved.projects.iter_mut().find(|x| x.id == p) { for t in touched { if !pm.touched.contains(t) { pm.touched.push(t.clone()); } } } }
                self.reload_clean(cx); self.refresh_git();
            }
            Ev::Tern { what, mode, text } => match what.as_str() {
                "mode" => if let Some(m) = mode { let m = m.clone(); if let Some(s) = self.sess_mut(id) { s.mode = m; } },
                "terminal_done" => if let Some(s) = self.sess_mut(id) { s.cli_wait = None; if s.cli_term.as_deref() == Some("auto") { s.cli_term = None; } },
                "cli_waiting" => { let t = text.clone().unwrap_or("It is asking something only the CLI can take".into()); if let Some(s) = self.sess_mut(id) { s.cli_wait = Some(t.clone()); } if !focused { files::notify("Claude is waiting in the CLI", &format!("{name}: {t}")); } }
                "terminal" => { let t = text.clone(); if let Some(s) = self.sess_mut(id) { if s.cli_term.is_none() { s.cli_term = Some("auto".into()); } s.cli_why = t.clone(); } if !focused { files::notify("Claude needs you in the CLI", &format!("{name}: {}", t.unwrap_or("a dialog is open".into()))); } }
                _ => {}
            },
            Ev::Perm { .. } if db_auto.is_some() => {}
            Ev::Perm { tool, input, .. } if !focused => files::notify(&format!("{name} needs your answer"), &match tool.as_str() { "AskUserQuestion" => input["questions"][0]["question"].as_str().unwrap_or("A question").chars().take(180).collect::<String>(), "ExitPlanMode" => "A plan to approve".to_string(), t => format!("May it use {}?", t.trim_start_matches("mcp__tern-db__").trim_start_matches("mcp__")) }),
            Ev::Result { error, interrupted, .. } => after = Some((*error, *interrupted)),
            // Claude's database tools: db_show opens what it showed; after db_execute, what waits for Commit is asked
            Ev::Results { items, .. } if self.sess(id).is_some_and(|s| items.iter().any(|(tid, _, _)| session::tool_named(&s.convo.msgs, tid).is_some_and(|(n, _)| n.starts_with("mcp__tern-db__")))) => {
                let todo: Vec<(String, serde_json::Value)> = items.iter().filter(|(_, _, err)| !*err).filter_map(|(tid, _, _)| self.sess(id).and_then(|s| session::tool_named(&s.convo.msgs, tid))).filter(|(n, _)| n == "mcp__tern-db__db_show" || n == "mcp__tern-db__db_execute").collect();
                for (n, input) in todo { self.db_after_claude(&n, &input, _window, cx); }
            }
            _ => {}
        }
        let reports_model = matches!(ev, Ev::Init { .. } | Ev::Model { .. });
        if let Some(s) = self.sess_mut(id) { session::reduce(&mut s.convo, ev, claude::now_ms()); }
        if reports_model { self.model_check(id, cx); }
        if let Some(rid) = db_auto { self.answer_card(id, &rid, Some("allow"), Some("auto (database setting)".into()), None, cx); }
        if let Some((failed, stopped)) = after { self.on_turn_end(id, failed, cx); self.team_turn_end_ex(id, failed, stopped, cx); }
    }
    /// A turn finished: checkpoint, unread dot, refresh files, notify, send the next queued message, suggestion.
    fn on_turn_end(&mut self, sid: &str, failed: bool, cx: &mut Context<Self>) {
        let Some(p) = self.proj_of(sid).cloned() else { return }; let Some(s) = self.sess(sid).cloned() else { return };
        let visible = self.saved.active_id.as_deref() == Some(p.id.as_str()) && p.active_session.as_deref() == Some(sid);
        if let Some(x) = self.sess_mut(sid) { x.unread = !visible; }
        if let Some(before) = self.chat.pending_before.remove(sid) {
            self.chat.verify_task.entry(sid.to_string()).or_default().push_back(None);
            let cwd = cwd_of(&p, Some(&s)); let sid2 = sid.to_string(); let cwd2 = cwd.clone();
            cx.spawn(async move |w, cx| {
                let r = cx.background_executor().spawn(async move {
                    let after = files::checkpoint_create(cwd.clone(), "after".into())?;
                    let fl = files::checkpoint_files(cwd, before.clone(), Some(after.clone())).ok()?;
                    Some((before, after, fl))
                }).await;
                // always told, also when nothing changed: the team's report waits for this to know what to check
                let _ = w.update(cx, |w, cx| {
                    let mut paths: Vec<String> = vec![];
                    if let Some((before, after, fl)) = r { if !fl.is_empty() {
                        paths = fl.iter().map(|c| c.path.clone()).collect();
                        if let Some(x) = w.sess_mut(&sid2) { x.convo.msgs.push(Msg::Checkpoint { before, after, files: fl.into_iter().map(|c| claude::CheckpointFile { path: c.path, code: c.code }).collect(), restored: false, safety: None }); }
                    } }
                    w.team_checkpoint(&sid2, &cwd2, &paths, cx);
                    cx.notify();
                });
            }).detach();
        }
        if s.wt.is_none() { self.reload_clean(cx); self.refresh_git(); }
        if !self.window_active { files::notify(if failed { "Claude hit an error" } else { "Claude finished" }, &p.name); }
        if s.restart {
            if self.bg_work(sid) { self.chat.restart_wait.insert(sid.to_string()); }
            else { self.kill(sid); if let Some(x) = self.sess_mut(sid) { x.restart = false; if let Some(m) = x.pending_mode.take() { x.mode = m; } } }
        }
        if let Some(next) = s.queue.first().cloned() {
            if let Some(x) = self.sess_mut(sid) { x.queue.remove(0); }
            let sid = sid.to_string();
            cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(50)).await; let _ = w.update(cx, |w, cx| w.send(next, Some(sid), vec![], cx)); }).detach();
        } else { self.maybe_suggest(sid, cx); }
    }
    /// When Claude ends by asking something, offer the likely answer as grey text in the box (→ to use it), like the CLI.
    fn maybe_suggest(&mut self, sid: &str, cx: &mut Context<Self>) {
        if !self.saved.settings.suggest_prompts { return }
        let Some(s) = self.sess(sid) else { return };
        if s.engine.as_deref() == Some("cli") || s.convo.status != Status::Done { return }
        let turn = s.convo.turns; let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
            let last = w.read_with(cx, |w, _| { let s = w.sess(&sid)?; if s.convo.suggestion.is_some() || s.convo.turns != turn || s.convo.status != Status::Done { return None } s.convo.msgs.iter().rev().find_map(|m| if let Msg::Text { text, .. } = m { Some(text.clone()) } else { None }) }).ok().flatten();
            let Some(last) = last else { return };
            if !ends_with_question(&last) { return }
            let sug = match recommended_option(&last) {
                Some(x) => x,
                None => {
                    let Ok(rx) = w.update(cx, |w, _| w.ctl(&sid, "side_question", json!({ "question": SUGGEST_PROMPT }))) else { return };
                    let Ok(Ok(r)) = rx.await else { return };
                    r["response"].as_str().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '“' || c == '”' || c == '\'').lines().next().unwrap_or("").chars().take(160).collect()
                }
            };
            let _ = w.update(cx, |w, cx| { if let Some(s) = w.sess_mut(&sid) { if !sug.is_empty() && s.convo.turns == turn && s.convo.suggestion.is_none() && s.convo.status == Status::Done { s.convo.suggestion = Some(sug); } } cx.notify(); });
        }).detach();
    }
    /// Hidden helper processes and idle language servers are ended after a while.
    pub fn reap_idle(&mut self) {
        // projects nobody touched for a while give back their language servers (reopened on the next file)
        let now_s = claude::now_ms() / 1000;
        if let Some(a) = self.saved.active_id.clone() { if let Some(p) = self.saved.projects.iter_mut().find(|p| p.id == a) { p.last_active = now_s; } }
        let idle: Vec<String> = self.saved.projects.iter().filter(|p| Some(&p.id) != self.saved.active_id.as_ref() && now_s.saturating_sub(p.last_active) > 10 * 60).map(|p| p.root.clone()).collect();
        for r in idle { self.lsp.stop_root(Some(&r)); }
        let warm = self.saved.settings.keep_warm_min.max(1) * 60_000; let now = claude::now_ms();
        for h in self.chat.helpers.clone() { if now - self.chat.touched_at.get(&h).copied().unwrap_or(0) > warm { self.chat.helpers.remove(&h); self.engines.stop(&h); } }
        // Claude itself is never stopped for being idle: a shell or agent it runs in the background would die with it
        // ("Background shell command didn't finish before the previous session ended"), which the CLI never does
    }
}

/// (0.11.0) The last message the person wrote in a conversation (to tell that a transcript is the same conversation).
fn last_user(msgs: &[Msg]) -> Option<String> { msgs.iter().rev().find_map(|m| if let Msg::User { text, .. } = m { Some(text.trim().to_string()) } else { None }) }

/// (0.14.1) A control request's answer: true when Claude Code confirmed it; false when it refused, is gone, or did not
/// answer within 8 seconds (the UI never waits silently).
async fn confirmed(rx: oneshot::Receiver<Result<Value, String>>, cx: &mut gpui_kit::AsyncApp) -> bool {
    let timer = cx.background_executor().timer(std::time::Duration::from_secs(8));
    match futures::future::select(Box::pin(rx), Box::pin(timer)).await { futures::future::Either::Left((Ok(Ok(_)), _)) => true, _ => false }
}
