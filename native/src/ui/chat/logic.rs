//! The Claude sessions of the workspace: a 1:1 port of the session actions in src/lib/store.ts (send, queue, stop,
//! answer cards, modes, engines, model/effort, restart, fork, rewind, `!` commands, checkpoints, turn end) and of the
//! event routing (wireClaude / applyEv / cliQueue / onTurnEnd).
use crate::core::claude::{self, Ev, Msg, Msgs, Tool, ToolState, Usage};
use crate::core::engine::{EngineEv, StartOpts};
use crate::core::files;
use crate::core::session::{self, Convo, Status};
use crate::core::store::{self, Project, Session};
use crate::ui::parts::{Part, Parts, BOX, OVER, TALK};
use crate::ui::shell::Workspace;
use futures::channel::oneshot;
use gpui_kit::{Context, Window};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
/// (0.15.0) The most files a project keeps marked as touched by Claude (the dot in the tree; the oldest go first).
pub const TOUCHED_MAX: usize = 1000;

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
/// The tools the turn waits on now, and whether each can go on in the background (a command, an agent).
fn foreground(l: &Msgs) -> Vec<(String, bool)> {
    l.iter().rev().take_while(|m| !matches!(m, Msg::User { .. })).filter_map(|m| match m {
        Msg::Tool(t) if t.state == ToolState::Run && !t.id.starts_with("sh-") && !t.agent.as_ref().is_some_and(|a| a.background) => Some((t.id.clone(), t.name == "Bash" || t.is_agent())), _ => None }).collect()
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

/// Everything about the Claude processes that is not saved: who is live, control requests waiting.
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
    /// (0.15.0) this computer's book of plan windows (`core::usage`): what its sessions' accounts last reported
    /// (`Workspace::acct_id`; a token's limits come only this way, two accounts never show each other's), and what the
    /// machine of a remote session said
    pub plan_book: std::path::PathBuf,
    /// what stands in each chat's message box, not sent (changed only by `put_draft`), and the chats typed in since it was
    /// saved
    pub drafts: HashMap<String, String>, pub typed: HashSet<String>,
    /// chats whose first message waits for its checkpoint (they count as busy): what is written after it meanwhile, in order (null: Esc
    /// was pressed there), and whether that is to be read at once. Only the message's own writing takes it out, once
    pub first: HashMap<String, (Vec<Value>, bool)>,
    /// the pictures of messages that wait to be sent again (chat, its text): the queue itself has the words only, which is what is saved
    pub queue_pics: HashMap<(String, String), Vec<String>>,
    /// Send now under way: the messages it is for, and whether the turn was asked to make way
    pub now: HashMap<String, (HashSet<String>, bool)>,
    /// files for a chat that is not drawn yet
    pub to_attach: HashMap<String, Vec<String>>,
    pub dirty: bool,
    /// how many times each session was changed: its conversation view redraws when this moves
    pub sess_ver: HashMap<String, u64>,
    /// conversations drawn since the last spinner step
    /// the chat whose text can be selected now (the one the pointer is over); the others side by side take no part
    pub sel_pane: Option<String>,
    /// UI tests (no Claude): the lines that would have been written
    pub test_sent: Vec<String>,
    /// UI tests: Claude Code's recorded answer to a control request, by its subtype (else "no Claude in tests")
    pub test_answers: std::collections::HashMap<String, Value>,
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
    /// (0.17.0) sessions whose mode the person picked since their last message (`mode_used`)
    pub mode_picked: std::collections::HashSet<String>,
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
    Session { id: store::uid(), title, mode: st.start_mode().into(), model_pref: Some(st.model.clone()).filter(|m| !m.is_empty()), effort: Some(st.effort.clone()).filter(|e| !e.is_empty()),
        convo: Convo::default(), ..Default::default() }
}
/// What is kept across restarts, without what only this run needs. (0.18.1) A copy costs nothing much: the messages
/// are shared (core/msgs.rs), and the saver (core/chatstore.rs) cuts and writes those that changed, on its own thread.
pub fn slim_saved(s: &store::Saved) -> store::Saved {
    let mut s = s.clone();
    for p in &mut s.projects { for x in &mut p.sessions {
        x.queue.clear(); x.restart = false; x.convo.suggestion = None; x.convo.thinking_tokens = None; x.convo.compacting = false; x.convo.compact_t0 = None; x.convo.retry = None;
        if matches!(x.convo.status, Status::Working | Status::Waiting) { x.convo.status = Status::Idle; }
        x.convo.turn_t0 = None;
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
        self.team_cancel(sid, None, "Its session was closed", cx); self.chat.queue_pics.retain(|k, _| k.0 != sid);
        // a session on another machine: closed there too (other devices no longer get it)
        let cwd = self.cwd_for(sid);
        let left = self.sess(sid).and_then(|s| s.wt.clone()).filter(|w| !w.merged);
        if crate::core::remote::is_remote(&cwd) {
            let open_wt = left.is_some();
            // kept until the machine has it (it may be away): the list read later does not bring it back
            self.chat.remote_closed.insert(sid.to_string(), cwd.clone());
            let s2 = sid.to_string();
            cx.spawn(async move |w, cx| { let ok = cx.background_executor().spawn({ let s3 = s2.clone(); async move { crate::core::remote::call(&cwd, "sess_forget", json!({ "sid": s3, "wt": open_wt })).is_ok() } }).await; if ok { let _ = w.update(cx, |w, _| { w.chat.remote_closed.remove(&s2); }); } }).detach();
        }
        self.kill(sid);
        // text that was not sent waits for its conversation to be opened again (one never begun cannot be)
        let unsent = self.sess(sid).filter(|s| s.convo.cli_id.is_some() && !self.box_text(sid).trim().is_empty()).cloned();
        if unsent.is_some() { let t = self.box_text(sid); self.put_draft(sid, t); }
        match (unsent, self.proj_of(sid).map(|p| p.root.clone())) { (Some(s), Some(root)) => self.saved.put_away(&root, false, &s), _ => { self.chat.drafts.remove(sid); } }
        self.panes_ui.remove(sid); self.parts_forget(sid);
        if let Some(q) = self.project_mut() {
            // its rows in Agents keep the way back to work that is not merged
            if let Some(w) = &left { crate::core::team::keep_worktree(&mut q.inbox, sid, w); }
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
                s.convo.msgs.each_mut(|m| m.is_card(rid), |m| match m {
                    Msg::Ask { state, answers, .. } => { *state = claude::AskState::Answered; if answers.is_none() { *answers = Some(Default::default()); } }
                    Msg::Plan { state, .. } => { *state = if ok { claude::PlanState::Approved } else { claude::PlanState::Rejected }; }
                    Msg::Perm { state, .. } => { *state = if ok { claude::PermState::Allowed } else { claude::PermState::Denied }; }
                    _ => {}
                });
                let pending = s.convo.msgs.iter().any(|m| matches!(m, Msg::Perm { state: claude::PermState::Pending, .. } | Msg::Ask { state: claude::AskState::Pending, .. } | Msg::Plan { state: claude::PlanState::Pending, .. }));
                if s.convo.status == Status::Waiting && !pending { s.convo.status = Status::Working; }
            }
            _ => {}
        }
    }
    /// (0.11.0) After a restart, each session on this device shows its whole conversation again from Claude Code's own
    /// transcript (the one source, as the CLI reads it), not only the last messages Tern kept. Taken only when
    /// the transcript ends with the same message the kept copy does (never another conversation), or when nothing was kept
    /// (0.18.1: the kept messages could not be read).
    pub fn restore_from_transcripts(&mut self, cx: &mut Context<Self>) {
        let list: Vec<(String, String, String, Option<String>, bool)> = self.saved.projects.iter().flat_map(|p| p.sessions.iter().map(move |s| (p, s)))
            .filter(|(p, s)| !crate::core::remote::is_remote(&cwd_of(p, Some(s))) && s.convo.cli_id.is_some())
            .map(|(p, s)| (s.id.clone(), cwd_of(p, Some(s)), s.convo.cli_id.clone().unwrap_or_default(), last_user(&s.convo.msgs), !s.convo.msgs.is_empty())).collect();
        if list.is_empty() { return }
        cx.spawn(async move |w, cx| {
            let got = cx.background_executor().spawn(async move {
                list.into_iter().filter_map(|(sid, cwd, cid, last, kept)| { let lines = crate::core::files::transcript(&cwd, &cid); if lines.is_empty() { return None } let m = claude::msgs_from_transcript(&lines, &cwd); (last_user(&m) == last || (last.is_none() && !kept)).then_some((sid, m)) }).collect::<Vec<_>>()
            }).await;
            let _ = w.update(cx, |w, cx| { for (sid, m) in got { if let Some(s) = w.sess_mut(&sid) { let m = with_newer(&s.convo.msgs, m); if m.len() >= s.convo.msgs.len() && !matches!(s.convo.status, Status::Working | Status::Waiting) { s.convo.msgs = m; } } } cx.notify(); });
        }).detach();
    }
    /// Some of a remote session's output was dropped while this window was away (the machine keeps only so much): its
    /// conversation is read again from Claude's transcript there.
    pub(crate) fn remote_reload(&mut self, sid: &str, cx: &mut Context<Self>) {
        let cwd = self.cwd_for(sid);
        let Some(cid) = self.sess(sid).and_then(|s| s.convo.cli_id.clone()) else { return };
        let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            let c2 = cwd.clone();
            let msgs = cx.background_executor().spawn(async move { let lines = crate::core::files::transcript(&c2, &cid); (!lines.is_empty()).then(|| claude::msgs_from_transcript(&lines, &c2)) }).await;
            if let Some(m) = msgs { let _ = w.update(cx, |w, cx| { if let Some(s) = w.sess_mut(&sid) {
                // what the transcript cannot have: questions still waiting, and the message being written
                let keep: Vec<Msg> = s.convo.msgs.iter().filter(|x| matches!(x, Msg::Perm { state: claude::PermState::Pending, .. } | Msg::Ask { state: claude::AskState::Pending, .. } | Msg::Plan { state: claude::PlanState::Pending, .. } | Msg::Text { open: true, .. } | Msg::Thinking { open: true, .. })).cloned().collect();
                s.convo.msgs = with_newer(&s.convo.msgs, m);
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
    pub fn unqueue(&mut self, sid: &str, i: usize) { if let Some(s) = self.sess_mut(sid) { if i < s.queue.len() { let t = s.queue.remove(i); self.chat.queue_pics.remove(&(sid.to_string(), t)); } } }
    /// A message Claude did not read waits to be sent again, with its pictures.
    fn queue_again(&mut self, sid: &str, text: String, images: Vec<String>) { if !images.is_empty() { self.chat.queue_pics.insert((sid.to_string(), text.clone()), images); } if let Some(s) = self.sess_mut(sid) { s.queue.push(text); } }

    // ---------------------------------------------------------------- processes
    pub fn kill(&mut self, sid: &str) {
        // (a session on another machine sends no end back to the device that stopped it: nothing to wait for)
        self.claude_up.restart.remove(sid);
        if self.chat.live.remove(sid) { if !crate::core::remote::is_remote(&self.cwd_for(sid)) { self.chat.intentional_stop.insert(sid.to_string()); } self.engines.stop(sid); }
    }
    pub fn ensure_live(&mut self, sid: &str) -> Result<(), String> {
        if self.chat.live.contains(sid) && self.engines.alive(sid) { return Ok(()) }
        let o = self.start_opts(sid)?;
        self.engines.start(sid, o, self.tx.clone())?;
        // (it runs what is installed now)
        self.claude_up.restart.remove(sid);
        self.chat.live.insert(sid.to_string()); self.chat.model_fixed.remove(sid); self.chat.model_said.remove(sid);
        let n = self.sess(sid).map(|s| s.convo.msgs.len()).unwrap_or(0); self.chat.proc_from.insert(sid.to_string(), n);
        if let Some(s) = self.sess_mut(sid) { s.fork = false; s.convo.last_total = 0.0; s.convo.waits.clear(); s.restart = false; }
        Ok(())
    }
    /// How a session's Claude starts (or resumes): its folder, conversation, mode, model and effort (`start_choice`)…
    pub fn start_opts(&self, sid: &str) -> Result<StartOpts, String> {
        let p = self.proj_of(sid).ok_or("session not found")?; let s = self.sess(sid).ok_or("session not found")?;
        let st = &self.saved.settings;
        // Tern's tools (databases, Docker, web) are in every session
        let (model, effort) = self.start_choice(sid);
        Ok(StartOpts { db_tools: true, cwd: cwd_of(p, Some(s)), resume: s.convo.cli_id.clone(), mode: s.mode.clone(), model, effort, fork: s.fork,
            suggest: st.suggest_prompts, add_dirs: s.add_dirs.clone(), chrome: st.chrome, sid: String::new(), project: p.root.clone(), title: if s.named { s.title.clone() } else { String::new() }, role: s.role.clone().unwrap_or_default() })
    }
    /// Start Claude ahead of the first message (on focus), so MCP servers are connected by the time you send.
    pub fn warm(&mut self, sid: &str) { if !self.chat.live.contains(sid) { self.touch(sid); let _ = self.ensure_live(sid); } }
    pub fn write_line(&mut self, sid: &str, v: &Value) -> Result<(), String> {
        self.touch(sid);
        if std::env::var("TERN_NO_ENGINE").is_ok() && !crate::core::remote::test_machine(&self.cwd_for(sid)) { self.chat.test_sent.push(v.to_string()); return Ok(()) }
        self.ensure_live(sid)?;
        let line = v.to_string();
        if self.engines.write(sid, &line).is_err() { self.chat.live.remove(sid); self.ensure_live(sid)?; self.engines.write(sid, &line)?; }
        Ok(())
    }
    /// A control request on the session's channel (Claude is started for it when it is not running).
    pub fn ctl(&mut self, sid: &str, subtype: &str, extra: Value) -> oneshot::Receiver<Result<Value, String>> {
        let (tx, rx) = oneshot::channel();
        let started = if std::env::var("TERN_NO_ENGINE").is_ok() { Ok(()) } else { self.ensure_live(sid) };
        if let Err(e) = started { let _ = tx.send(Err(e)); return rx }
        self.touch(sid);
        let id = rid();
        let mut req = json!({ "subtype": subtype }); if let (Some(o), Some(e)) = (req.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
        // UI tests (no Claude): note the request like a written line, and answer that there is no Claude
        if std::env::var("TERN_NO_ENGINE").is_ok() { self.chat.test_sent.push(json!({ "type": "control_request", "request_id": id, "request": req }).to_string()); let _ = tx.send(self.chat.test_answers.get(subtype).cloned().ok_or_else(|| "no Claude in tests".to_string())); return rx }
        match self.engines.write(sid, &json!({ "type": "control_request", "request_id": id, "request": req }).to_string()) {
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
        let busy = is_busy(s) || self.chat.first.contains_key(&sid);
        // Claude reads it at its next step (once the command or tool it is running ends), as in the CLI, instead of after the
        // whole turn; until then it is shown as queued, then in the conversation where Claude took it in (its echo)
        if busy {
            let uuid = crate::core::session::new_uuid();
            let line = json!({ "type": "user", "uuid": uuid, "message": { "role": "user", "content": to_blocks(&text, &images) } });
            let r = match self.chat.first.get_mut(&sid) { Some(f) => { f.0.push(line); Ok(()) } None => self.write_line(&sid, &line) };
            match r {
                Ok(()) => if let Some(s) = self.sess_mut(&sid) { s.convo.queued.push(session::Queued { text, images, uuid }); },
                Err(e) => { self.queue_again(&sid, text, images); self.flash(&e.chars().take(120).collect::<String>(), cx); }
            }
            cx.notify(); return;
        }
        *self.chat.turn_gen.entry(sid.clone()).or_insert(0) += 1;
        if self.saved.settings.auto_save { self.flush_saves(cx); }
        let cwd = self.cwd_for(&sid);
        if let Some(s) = self.sess_mut(&sid) {
            s.convo.status = Status::Working; s.convo.suggestion = None; s.convo.turn_t0 = Some(crate::core::claude::now_ms());
            if s.convo.msgs.is_empty() && s.wt.is_none() && !s.named { s.title = crate::core::mention::words(&text).chars().take(32).collect(); }
            s.convo.msgs.push(Msg::User { text: text.clone(), images: images.clone() });
            // /compact: say so at once (Claude Code reports the compaction only once it has begun)
            if text.trim() == "/compact" || text.trim().starts_with("/compact ") { s.convo.compacting = true; s.convo.compact_t0 = Some(claude::now_ms()); }
        }
        cx.notify();
        // (what is sent until this one is written waits behind it)
        self.chat.first.insert(sid.clone(), (vec![], false));
        let label = format!("before: {}", crate::core::mention::words(&text).chars().take(50).collect::<String>());
        cx.spawn(async move |w, cx| {
            let before = cx.background_executor().spawn(async move { files::checkpoint_create(cwd, label) }).await;
            let _ = w.update(cx, |w, cx| {
                if let Some(b) = before { w.chat.pending_before.insert(sid.clone(), b); }
                let line = json!({ "type": "user", "message": { "role": "user", "content": to_blocks(&text, &images) } });
                let (after, now) = w.chat.first.remove(&sid).unwrap_or_default();
                // (the turn before was only over now, or its Claude ended: this one begins)
                if let Some(s) = w.sess_mut(&sid).filter(|s| !is_busy(s)) { s.convo.status = Status::Working; }
                let r = w.write_line(&sid, &line).and_then(|_| after.iter().try_for_each(|l| if l.is_null() { w.stop(&sid, cx); Ok(()) } else { w.write_line(&sid, l) }));
                if let Err(e) = r { for q in w.sess_mut(&sid).map(|s| std::mem::take(&mut s.convo.queued)).unwrap_or_default() { w.queue_again(&sid, q.text, q.images); } if let Some(s) = w.sess_mut(&sid) { s.convo.status = Status::Error; s.convo.msgs.push(Msg::Error { text: e }); } w.check_claude_health(cx); }
                else if now { w.read_now(&sid, cx); }
                cx.notify();
            });
        }).detach();
    }
    /// Interrupt like Esc in the CLI: Claude stops, the session stays warm. If it does not answer, the process is ended.
    pub fn stop(&mut self, sid: &str, cx: &mut Context<Self>) {
        // (its message is not written yet: stopped right after it is)
        if let Some(f) = self.chat.first.get_mut(sid) { f.0.push(Value::Null); return }
        if !self.chat.live.contains(sid) { if let Some(s) = self.sess_mut(sid) { s.convo.status = Status::Idle; } cx.notify(); return }
        let _ = self.engines.write(sid, &control(json!({ "subtype": "interrupt" })).to_string());
        fn walk(l: &Msgs, out: &mut Vec<String>) { for m in l { if let Msg::Tool(t) = m { if let Some(a) = &t.agent { if a.status == claude::AgentStatus::Running { if let Some(id) = &a.task_id { out.push(id.clone()); } } } walk(&t.kids, out); } } }
        let ids = { let mut v = vec![]; if let Some(s) = self.sess(sid) { walk(&s.convo.msgs, &mut v); v.extend(s.convo.tasks.iter().map(|t| t.id.clone())); } v };
        for tid in ids.into_iter().collect::<HashSet<_>>() { let _ = self.engines.write(sid, &control(json!({ "subtype": "stop_task", "task_id": tid })).to_string()); }
        let generation = *self.chat.turn_gen.get(sid).unwrap_or(&0); let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(3000)).await;
            let _ = w.update(cx, |w, cx| {
                let still = w.sess(&sid).is_some_and(is_busy) && *w.chat.turn_gen.get(&sid).unwrap_or(&0) == generation;
                // Claude is never ended here while it has background work (it would die with it): ask it once more to stop
                if still && w.bg_work(&sid) { let _ = w.engines.write(&sid, &control(json!({ "subtype": "interrupt" })).to_string()); return }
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
                s.convo.msgs.each_mut(|m| m.is_card(id), |m| if let Msg::Perm { state, note: nt, .. } = m { *state = if ok { claude::PermState::Allowed } else { claude::PermState::Denied }; *nt = note.clone(); });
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
            s.convo.msgs.each_mut(|m| m.is_card(id), |m| match m {
                Msg::Ask { state, answers: a, .. } => { *state = claude::AskState::Answered; *a = Some(answers.clone().unwrap_or_default()); }
                Msg::Plan { state, feedback, .. } => { *state = if ok { claude::PlanState::Approved } else { claude::PlanState::Rejected }; *feedback = note.clone(); }
                Msg::Perm { state, note: n, .. } => { *state = if ok { claude::PermState::Allowed } else { claude::PermState::Denied }; *n = if always { Some("always".into()) } else { note.clone() }; }
                _ => {}
            });
            let pending = s.convo.msgs.iter().any(|m| matches!(m, Msg::Perm { state: claude::PermState::Pending, .. } | Msg::Ask { state: claude::AskState::Pending, .. } | Msg::Plan { state: claude::PlanState::Pending, .. }));
            s.convo.status = if pending { Status::Waiting } else { Status::Working };
        }
        cx.notify();
    }
    /// (0.17.0) The mode a session is in (its chip, a worker's mode): the one chosen for it, else what Claude Code said it
    /// runs in, else the one it will start in (its machine's Claude Code settings; "manual": Claude Code's default).
    pub fn session_mode(&self, sid: &str) -> String {
        let Some(s) = self.sess(sid) else { return "manual".into() };
        let m = if !s.mode.is_empty() { s.mode.clone() } else { s.convo.info.as_ref().and_then(|i| i.permission_mode.clone()).filter(|m| !m.is_empty())
            .or_else(|| self.claude_up.info.get(&crate::ui::claudeup::machine_of(&self.cwd_for(sid))).map(|i| i.start_mode.clone())).unwrap_or_default() };
        if m.is_empty() || m == "default" { "manual".into() } else { m }
    }
    /// The person picked a mode with the chip (or ⇧Tab): the last one picked is where new sessions start.
    /// It counts once a message is sent in it (passing through Auto on the way to Plan is not picking Auto).
    pub fn mode_used(&mut self, sid: &str) {
        if !self.chat.mode_picked.remove(sid) { return }
        let m = self.session_mode(sid);
        if matches!(m.as_str(), "manual" | "acceptEdits" | "auto") && self.saved.settings.last_mode != m { self.saved.settings.last_mode = m; self.persist(); }
    }
    pub fn set_mode(&mut self, sid: &str, mode: &str, cx: &mut Context<Self>) {
        if self.sess(sid).is_none() { return }
        let live = self.chat.live.contains(sid);
        if let Some(s) = self.sess_mut(sid) { s.mode = mode.to_string(); }
        cx.notify();
        if live { let _ = self.write_line(sid, &control(json!({ "subtype": "set_permission_mode", "mode": mode }))); }
    }
    /// (0.14.1) The one answer to "what does this session's Claude start with": its own model and effort, else the app's
    /// defaults (`core::models::start_model`). Every start of its Claude (a message, a resume after a restart or an
    /// update, a restart for a new effort or mode, a machine) uses it.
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
        // a task Claude Code reports is exact: working until it says it ended. A background shell or agent of this
        // process counts as working too, to be safe (its report may not have come yet).
        fn bg(m: &Msg) -> bool { match m { Msg::Tool(t) => (match &t.agent {
            // a named agent (a teammate) lives in the process even when idle, waiting for messages
            Some(a) => a.status == claude::AgentStatus::Running || (t.is_agent() && t.input.as_ref().is_some_and(|i| i["name"].as_str().is_some_and(|n| !n.is_empty()))),
            None => t.input.as_ref().is_some_and(|i| i["run_in_background"].as_bool() == Some(true)),
        }) || t.kids.iter().any(bg), _ => false } }
        let from = self.chat.proc_from.get(sid).copied().unwrap_or(0).min(s.convo.msgs.len());
        s.convo.msgs.iter().skip(from).any(bg)
    }
    /// Restart now, even if background work stops with it (you said so).
    pub fn restart_now(&mut self, sid: &str, cx: &mut Context<Self>) {
        self.chat.restart_wait.remove(sid);
        self.kill(sid);
        if let Some(s) = self.sess_mut(sid) { s.restart = false; s.convo.status = Status::Idle; }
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
            // (not written yet: nothing to ask Claude)
            if let Some(f) = self.chat.first.get_mut(sid) { let n = f.0.len(); f.0.retain(|l| l["uuid"] != uuid.as_str()); if f.0.len() < n { self.taken_back(sid, &uuid, true, to_box, cx); continue } }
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
            let words = self.files_back(sid, &q.text).to_string();
            let text = if cur.trim().is_empty() { words } else { format!("{}\n{words}", cur.trim_end()) };
            if let Some(u) = self.panes_ui.get_mut(sid) { u.imgs.extend(q.images); }
            self.set_draft(sid, text, cx);
        }
        cx.notify();
    }
    pub fn stop_task(&mut self, sid: &str, task_id: &str, cx: &mut Context<Self>) {
        let rx = self.ctl(sid, "stop_task", json!({ "task_id": task_id }));
        cx.spawn(async move |w, cx| { if let Ok(Err(e)) = rx.await { let _ = w.update(cx, |w, cx| w.flash(&e, cx)); } }).detach();
    }
    /// Send now (⌃Enter as in the CLI, ⌘Enter, ⌃X ⌃S, the button on a queued message): what is in the box and every message
    /// that waits is read at once. A command or agent that runs goes on in the background and the turn takes the messages
    /// in; what cannot go there, a question or an answer being written is interrupted and the messages are next.
    pub fn send_now(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.submit(sid, window, cx);
        // (its files are still on their way: at once when they are there)
        if let Some(u) = self.panes_ui.get_mut(sid) { u.hold_now = u.hold; }
        self.read_now(sid, cx);
    }
    pub fn read_now(&mut self, sid: &str, cx: &mut Context<Self>) {
        let ids: HashSet<String> = self.sess(sid).filter(|s| is_busy(s) || self.chat.first.contains_key(sid)).map(|s| s.convo.queued.iter().map(|q| q.uuid.clone()).collect()).unwrap_or_default();
        if ids.is_empty() { return }
        if let Some(f) = self.chat.first.get_mut(sid) { f.1 = true; return }
        // one is under way: it takes them along (once the turn was asked to make way: asked again for new ones only)
        if let Some(n) = self.chat.now.get_mut(sid) { let new = !ids.is_subset(&n.0); n.0.extend(ids); if new && n.1 { self.cut_in(sid, cx); } return }
        self.chat.now.insert(sid.to_string(), (ids, false));
        // (what is only queued after this waits its turn)
        let waits = |w: &Self, sid: &str| w.chat.now.get(sid).is_some_and(|n| w.sess(sid).is_some_and(|s| is_busy(s) && s.convo.queued.iter().any(|q| n.0.contains(&q.uuid))));
        // what the turn waits on: None when something there cannot go to the background
        let runs = |w: &Self, sid: &str| w.sess(sid).filter(|s| s.convo.status != Status::Waiting).and_then(|s| foreground(&s.convo.msgs).into_iter().map(|(id, can)| can.then_some(id)).collect::<Option<Vec<_>>>());
        if runs(self, sid).is_none_or(|r| r.is_empty()) { self.cut_in(sid, cx); return }
        let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            let clock = cx.background_executor().clone(); let nap = |ms| clock.timer(std::time::Duration::from_millis(ms));
            // (Claude Code can move a command only once it ran for about 3 s: asked again until then)
            for _ in 0..12 {
                let Ok(asked) = w.update(cx, |w, _| if waits(w, &sid) { runs(w, &sid).map(|r| r.into_iter().map(|id| w.ctl(&sid, "background_tasks", json!({ "tool_use_id": id }))).collect::<Vec<_>>()) } else { Some(vec![]) }) else { return };
                let Some(asked) = asked else { break };
                let mut moved = true;
                for rx in asked { moved &= matches!(rx.await, Ok(Ok(v)) if v["backgrounded"] == true); }
                // (moved, or done by itself: Claude takes the messages in at its next step, which is now)
                if moved { nap(3000).await; break }
                nap(500).await;
            }
            let _ = w.update(cx, |w, cx| if waits(w, &sid) { w.cut_in(&sid, cx) } else { w.chat.now.remove(&sid); });
        }).detach();
    }
    /// The turn makes way for the messages that wait (they stay; a Claude Code older than 2.1.275 reads it as Esc).
    /// The interrupt alone is not enough: tried with 2.1.358, it ends the command that runs ("stopped") instead of moving it.
    fn cut_in(&mut self, sid: &str, cx: &mut Context<Self>) {
        if let Some(n) = self.chat.now.get_mut(sid) { n.1 = true; }
        let rx = self.ctl(sid, "interrupt", json!({ "send_now": true })); let sid = sid.to_string(); let late = cx.background_executor().timer(std::time::Duration::from_secs(10));
        cx.spawn(async move |w, cx| { let _ = futures::future::select(rx, std::pin::pin!(late)).await; let _ = w.update(cx, |w, _| w.chat.now.remove(&sid)); }).detach();
    }
    /// `!command`: run it in the session's folder and show the output as a tool card (Claude is not involved).
    pub fn run_shell_in_chat(&mut self, sid: &str, cmd: String, cx: &mut Context<Self>) {
        let id = format!("sh-{}", store::uid()); let cwd = self.cwd_for(sid);
        let card = |st: ToolState, result: Option<String>| Msg::Tool(Box::new(Tool { raw: None, id: id.clone(), name: "Bash".into(), summary: format!("!{cmd}"), input: Some(json!({ "command": cmd })), diff: None, state: st, result, t0: Some(claude::now_ms()), ms: None, open: false, agent: None, kids: Default::default() }));
        if let Some(s) = self.sess_mut(sid) { s.convo.msgs.push(Msg::User { text: format!("!{cmd}"), images: vec![] }); s.convo.msgs.push(card(ToolState::Run, None)); }
        cx.notify();
        let (sid, c2) = (sid.to_string(), cmd.clone());
        cx.spawn(async move |w, cx| {
            let out = cx.background_executor().spawn(async move { files::shell_exec(&cwd, &c2).unwrap_or_else(|e| format!("Error: {e}")) }).await;
            let _ = w.update(cx, |w, cx| { if let Some(s) = w.sess_mut(&sid) { s.convo.msgs.each_mut(|m| matches!(m, Msg::Tool(t) if t.id == id), |m| if let Msg::Tool(t) = m { t.state = ToolState::Done; t.result = Some(if out.trim().is_empty() { "(no output)".into() } else { out.trim().to_string() }); }); } cx.notify(); });
        }).detach();
    }
    /// Branch the conversation (claude --fork-session): a new session continuing from this one's history.
    pub fn fork_session(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(s) = self.sess(sid).cloned() else { return };
        if s.convo.cli_id.is_none() { self.flash("Nothing to fork yet", cx); return }
        let mut f = blank(self, format!("↳ {}", s.title).chars().take(32).collect());
        let mut msgs = s.convo.msgs.clone(); msgs.retain(|m| !matches!(m, Msg::Checkpoint { .. }));
        f.convo.msgs = msgs.tail(200); f.convo.cli_id = s.convo.cli_id.clone(); f.fork = true; f.mode = s.mode.clone(); f.model_pref = s.model_pref.clone();
        f.effort = s.effort.clone(); f.cwd = s.cwd.clone(); f.wt = s.wt.clone(); f.convo.usage = s.convo.usage; f.convo.ctx = s.convo.ctx; f.convo.window = s.convo.window; f.convo.info = s.convo.info.clone();
        let id = f.id.clone();
        if let Some(p) = self.saved.projects.iter_mut().find(|p| p.sessions.iter().any(|x| x.id == sid)) { p.sessions.push(f); }
        self.set_session(&id, cx); self.show_claude = true;
    }
    pub fn resume_session(&mut self, cli_id: &str, title: &str, msgs: Msgs, cwd: &str, cx: &mut Context<Self>) {
        if let Some(open) = self.project().and_then(|p| p.sessions.iter().find(|x| x.convo.cli_id.as_deref() == Some(cli_id)).map(|x| x.id.clone())) { self.unsent_back(cli_id, &open, cx); self.set_session(&open, cx); return }
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let mut s = blank(self, title.chars().take(32).collect()); s.convo.msgs = msgs; s.convo.cli_id = Some(cli_id.to_string());
        let c = cwd.trim_end_matches('/'); s.cwd = (c != root && !c.is_empty()).then(|| c.to_string());
        let id = s.id.clone();
        if let Some(p) = self.project_mut() { p.sessions.push(s); }
        self.unsent_back(cli_id, &id, cx);
        self.set_session(&id, cx); self.show_claude = true;
    }
    /// Go back to just before one of your messages (and optionally put the files back as they were then).
    pub fn rewind_session(&mut self, sid: &str, idx: usize, with_files: bool, cx: &mut Context<Self>) {
        let Some(s) = self.sess(sid).cloned() else { return };
        let Some(Msg::User { text: target, .. }) = s.convo.msgs.get(idx).cloned() else { return };
        let keep = s.convo.msgs.iter().take(idx).filter(|m| matches!(m, Msg::User { text, .. } if !text.starts_with('!'))).count();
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
        // nothing is left to come back to
        if let Some(w) = self.sess_mut(sid).and_then(|s| s.wt.as_mut()) { w.merged = true; }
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
    /// What stands in a chat's message box now (kept with the chat: core/chatstore.rs).
    pub fn put_draft(&mut self, sid: &str, text: String) {
        if self.chat.drafts.get(sid).map_or("", |x| x) == text { return }
        self.chat.drafts.insert(sid.to_string(), text); self.chat.typed.insert(sid.to_string());
    }
    /// What was typed since it was last asked, to save. `n`: the seconds counted. A long text (a pasted file) waits a
    /// second more for each 64 KB, so typing under it writes no more than that a second; a sent or cleared one never does.
    pub fn drafts_due(&mut self, n: u64) -> Vec<(String, String)> {
        let mut due = vec![]; let mut typed = std::mem::take(&mut self.chat.typed);
        typed.retain(|sid| { let now = n % (1 + self.chat.drafts.get(sid).map_or(0, |t| t.len()) as u64 / 65_536) == 0; if now { due.push((sid.clone(), self.box_text(sid))); } !now });
        self.chat.typed = typed;
        due
    }
    /// The conversation `cli_id` was closed with text that was not sent: it is in the box of `sid`, which has it now.
    fn unsent_back(&mut self, cli_id: &str, sid: &str, cx: &mut Context<Self>) {
        let Some(i) = self.saved.unsent.iter().rposition(|u| u.session.convo.cli_id.as_deref() == Some(cli_id)) else { return };
        if !self.draft(sid).trim().is_empty() { return }
        let old = self.saved.unsent.remove(i).session.id;
        if let Some(t) = self.chat.drafts.remove(&old) { self.set_draft(sid, t, cx); }
        self.persist();
    }
    pub fn set_draft(&mut self, sid: &str, text: String, cx: &mut Context<Self>) {
        let text = self.files_back(sid, &text).to_string();
        self.put_draft(sid, text.clone());
        if let Some(ui) = self.panes_ui.get(sid) { ui.pending_text.replace(Some(text)); }
        self.redraw(self.chat_parts(), cx);
    }

    // ---------------------------------------------------------------- events from Claude
    pub fn on_engine(&mut self, id: String, ev: EngineEv, window: &mut Window, cx: &mut Context<Self>) {
        if std::env::var("TERN_DEBUG").is_ok() { match &ev { EngineEv::Line(l) => eprintln!("[{id}] line {}", l.chars().take(300).collect::<String>()), EngineEv::Stderr(e) => eprintln!("[{id}] stderr {e}"), EngineEv::Exited(c) => eprintln!("[{id}] exit {c}") } }
        let line = match ev {
            EngineEv::Line(l) => l,
            EngineEv::Stderr(e) => {
                // not trusted yet: a card offers to trust the folder (it is not an error)
                if crate::core::trust::is_untrusted_notice(&e) { if let Some(cwd) = self.proj_of(&id).zip(self.sess(&id)).map(|(p, s)| cwd_of(p, Some(s))) { self.chat.untrusted.insert(id.clone(), cwd); } let rest: Vec<&str> = e.lines().filter(|l| !crate::core::trust::is_untrusted_notice(l)).collect(); if rest.iter().all(|l| l.trim().is_empty()) { cx.notify(); return } }
                let t = e.trim(); if !t.is_empty() { let t: String = t.chars().take(400).collect(); if let Some(s) = self.sess_mut(&id) { s.convo.msgs.push(Msg::Error { text: t }); } }
                cx.notify(); return
            }
            EngineEv::Exited(_) => {
                self.chat.live.remove(&id);
                let mut crashed = false;
                let planned = self.chat.intentional_stop.remove(&id);
                // (a message on its way, and what waits behind it, was not given to this Claude: the next one gets it)
                let first: Option<HashSet<String>> = self.chat.first.get(&id).map(|f| f.0.iter().filter_map(|l| l["uuid"].as_str().map(String::from)).collect());
                // messages Claude had not taken in yet: kept, to be sent again
                let mine = |q: &session::Queued| first.as_ref().is_some_and(|f| f.contains(&q.uuid)); let (keep, again): (Vec<_>, Vec<_>) = self.sess_mut(&id).map(|s| std::mem::take(&mut s.convo.queued)).unwrap_or_default().into_iter().partition(mine);
                for q in again { self.queue_again(&id, q.text, q.images); }
                if let Some(s) = self.sess_mut(&id) {
                    s.convo.last_total = 0.0; s.convo.waits.clear(); s.convo.queued = keep;
                    if is_busy(s) && !planned && first.is_none() { crashed = true; s.convo.status = Status::Error; s.convo.msgs.push(Msg::Error { text: "Claude stopped unexpectedly. Send another message to resume the conversation.".into() }); }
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
        if self.proj_of(&id).is_none() { return }
        // a session on another machine, shown on several devices: what another device wrote, and Claude's count
        if line.starts_with("{\"type\":\"tern_echo\"") { self.remote_echo(&id, &line); cx.notify(); return }
        if line.starts_with("{\"type\":\"tern\",\"what\":\"gap\"") {
            // what comes next (a new Claude's output from its start) says again whether it works
            if let Some(s) = self.sess_mut(&id) { if s.convo.status == Status::Working { s.convo.status = Status::Idle; } s.convo.waits.clear(); }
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
        self.touch(&id);
        let cwd = self.cwd_for(&id);
        let evs = claude::parse(&line, &cwd);
        if evs.is_empty() { return }
        // (0.18.1) what Claude writes, many times a second, changes its conversation only; the rest of the window is drawn
        // again when more than that happens (it starts, ends, asks, edits files)
        let only = evs.iter().all(|e| matches!(e, Ev::Delta { .. } | Ev::Start { .. } | Ev::Stop | Ev::ToolInput { .. } | Ev::ThinkingTokens { .. } | Ev::Agent { .. } | Ev::Rate { .. }));
        // (and its words touch nothing of the message box: its agents, its counters)
        let words = evs.iter().all(|e| matches!(e, Ev::Delta { .. } | Ev::Stop | Ev::ToolInput { .. } | Ev::ThinkingTokens { .. }));
        let was = self.sess(&id).map(|s| s.convo.status);
        let text = evs.iter().all(|e| matches!(e, Ev::Delta { block: claude::Block::Text, .. })) && self.talk_at_its_end(&id, cx);
        for ev in evs { self.apply_ev(&id, ev, window, cx); }
        // more text for the message at the end of the screen goes to its text view at once. The view reads it in the
        // background, then has its conversation drawn: telling it here too would draw every word twice
        let said = text && self.sess(&id).is_some_and(|s| { let l = &s.convo.msgs; let n = l.len(); matches!(l.last(), Some(Msg::Text { text, .. }) if super::rows::md_said(&id, n - 1, text, cx)) });
        if said { self.talk_is_told(&id, cx); }
        if only && self.sess(&id).map(|s| s.convo.status) == was {
            let p = if words { self.chat_parts().but(BOX).but(Parts::of(Part::Claude)).but(OVER) } else { self.chat_parts() };
            self.redraw_in(&id, if said { p.but(TALK) } else { p }, cx);
        } else { cx.notify(); }
    }
    /// One event into the session, and what follows from it: files touched, notifications, end of turn.
    pub fn apply_ev(&mut self, id: &str, ev: Ev, _window: &mut Window, cx: &mut Context<Self>) {
        if let Ev::Rate { five, week } = &ev {
            let Some(acct) = self.proj_of(id).map(|p| self.acct_id(p)) else { return };
            crate::core::usage::note(&self.chat.plan_book, &acct, crate::core::usage::Seen { five: five.clone(), week: week.clone(), at: claude::now_ms() });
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
                if let Some(p) = self.proj_of(id).map(|p| p.id.clone()) { if let Some(pm) = self.saved.projects.iter_mut().find(|x| x.id == p) { for t in touched { if !pm.touched.contains(t) { pm.touched.push(t.clone()); } } let n = pm.touched.len(); if n > TOUCHED_MAX { pm.touched.drain(..n - TOUCHED_MAX); } } }
                self.reload_clean(cx); self.refresh_git();
            }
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
        // (0.17.0) no mode was chosen: the one Claude Code started in is this conversation's from now on
        if let Ev::Init { info, .. } = &ev { if let Some(m) = info.permission_mode.clone().filter(|m| !m.is_empty()) { if let Some(s) = self.sess_mut(id).filter(|s| s.mode.is_empty()) { s.mode = if m == "default" { "manual".into() } else { m }; } } }
        let reports_model = matches!(ev, Ev::Init { .. } | Ev::Model { .. });
        if let Some(s) = self.sess_mut(id) { session::reduce(&mut s.convo, ev, claude::now_ms()); }
        if reports_model { self.model_check(id, cx); }
        // a turn ended: Stop's wait is over, also when the next one began at once with a message that waited
        if after.is_some() { *self.chat.turn_gen.entry(id.to_string()).or_insert(0) += 1; }
        // (0.18.2) interrupted to read a message that waits: the work goes on with it, nothing is finished or stopped yet
        if after.is_some_and(|(_, stopped)| stopped) && self.sess(id).is_some_and(|s| !s.convo.waits.is_empty()) { after = None; }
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
            else { self.kill(sid); if let Some(x) = self.sess_mut(sid) { x.restart = false; } }
        }
        if let Some(next) = s.queue.first().cloned() {
            if let Some(x) = self.sess_mut(sid) { x.queue.remove(0); }
            let sid = sid.to_string(); let pics = self.chat.queue_pics.remove(&(sid.clone(), next.clone())).unwrap_or_default();
            cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(50)).await; let _ = w.update(cx, |w, cx| w.send(next, Some(sid), pics, cx)); }).detach();
        } else { self.maybe_suggest(sid, cx); }
    }
    /// When Claude ends by asking something, offer the likely answer as grey text in the box (→ to use it), like the CLI.
    fn maybe_suggest(&mut self, sid: &str, cx: &mut Context<Self>) {
        if !self.saved.settings.suggest_prompts { return }
        let Some(s) = self.sess(sid) else { return };
        if s.convo.status != Status::Done { return }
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
    /// Idle language servers are ended after a while.
    pub fn reap_idle(&mut self) {
        // projects nobody touched for a while give back their language servers (reopened on the next file)
        let now_s = claude::now_ms() / 1000;
        if let Some(a) = self.saved.active_id.clone() { if let Some(p) = self.saved.projects.iter_mut().find(|p| p.id == a) { p.last_active = now_s; } }
        let idle: Vec<String> = self.saved.projects.iter().filter(|p| Some(&p.id) != self.saved.active_id.as_ref() && now_s.saturating_sub(p.last_active) > 10 * 60).map(|p| p.root.clone()).collect();
        for r in idle { self.lsp.stop_root(Some(&r)); }
        // Claude itself is never stopped for being idle: a shell or agent it runs in the background would die with it
        // ("Background shell command didn't finish before the previous session ended"), which the CLI never does
    }
}

/// (0.11.0) The last message the person wrote in a conversation (to tell that a transcript is the same conversation).
fn last_user(msgs: &Msgs) -> Option<String> { msgs.iter().rev().find_map(|m| if let Msg::User { text, .. } = m { Some(text.trim().to_string()) } else { None }) }

/// (0.18.1) A conversation read again from Claude's transcript, with the messages of `old` only a newer Tern knows (the
/// transcript has none of them for this one): each stays at the end of the turn it was in, counted from the last.
pub(crate) fn with_newer(old: &Msgs, new: Msgs) -> Msgs {
    if !old.iter().any(|m| matches!(m, Msg::Newer(_))) { return new }
    let is_user = |m: &std::sync::Arc<Msg>| matches!(**m, Msg::User { .. });
    let (mut out, mut turn): (Vec<std::sync::Arc<Msg>>, usize) = (new.shared().to_vec(), 0);
    for m in old.shared().iter().rev() {
        if is_user(m) { turn += 1; continue }
        if !matches!(**m, Msg::Newer(_)) { continue }
        // before what is already kept of that turn (they come last first), else at its end
        let end = if turn == 0 { out.len() } else { out.iter().enumerate().rev().filter(|(_, m)| is_user(m)).nth(turn - 1).map_or(0, |x| x.0) };
        let kept = out[..end].iter().rev().take_while(|m| matches!(***m, Msg::Newer(_))).count();
        out.insert(end - kept, m.clone());
    }
    out.into()
}
#[cfg(test)]
mod newer_tests {
    use super::*;
    /// (0.18.1, review) The conversation read again from the transcript keeps what only a newer Tern knows, in its turn.
    #[test]
    fn a_transcript_read_again_keeps_what_a_newer_tern_wrote() {
        let user = |t: &str| Msg::User { text: t.into(), images: vec![] };
        let text = |t: &str| Msg::Text { text: t.into(), streaming: false, open: false };
        let newer = |n: u32| Msg::Newer(json!({"kind": "canvas", "n": n}));
        let old: Msgs = vec![newer(0), user("one"), text("a"), newer(1), newer(2), user("two"), newer(3), text("b")].into();
        let new = || -> Msgs { vec![user("zero"), text("z"), user("one"), text("a"), text("a2"), user("two"), text("b")].into() };
        let words = |m: &Msgs| m.iter().map(|m| match m { Msg::User { text, .. } | Msg::Text { text, .. } => text.clone(), Msg::Newer(v) => v["n"].to_string(), _ => "?".into() }).collect::<Vec<_>>().join(" ");
        assert_eq!(words(&with_newer(&old, new())), "zero z 0 one a a2 1 2 two b 3");
        assert_eq!(words(&with_newer(&new(), new())), words(&new()));
        assert_eq!(words(&with_newer(&old, Msgs::new())), "0 1 2 3", "nothing lost when the transcript has no such turn");
    }
}

/// (0.14.1) A control request's answer: true when Claude Code confirmed it; false when it refused, is gone, or did not
/// answer within 8 seconds (the UI never waits silently).
async fn confirmed(rx: oneshot::Receiver<Result<Value, String>>, cx: &mut gpui_kit::AsyncApp) -> bool {
    let timer = cx.background_executor().timer(std::time::Duration::from_secs(8));
    match futures::future::select(Box::pin(rx), Box::pin(timer)).await { futures::future::Either::Left((Ok(Ok(_)), _)) => true, _ => false }
}
