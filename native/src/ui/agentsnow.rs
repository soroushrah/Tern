//! Agents (0.16.0): one calm page of what is happening now, as Claude Code's agent view shows it, and the list on its
//! left (Now, Automations, Connectors, Variables). Now, top to bottom: New task; Needs you (answered in place); one card
//! per project with its agents as a tree (a manager, its workers, their subagents) and, folded, what completed there.
//! Nothing needs a button press to get out of the way: a subagent goes when it finishes (a failed one after 30 s), a
//! worker 30 s after its last task, a finished session or run goes to its project's Completed until Clear. The items
//! and runs live where the work runs; this only draws them.
#[allow(unused_imports)] use crate::ui::parts::{CLAUDE, VIEW};
use crate::core::claude::{AgentStatus, Msg, Msgs, Tool, ToolState};
use crate::core::remote::{self, serverruns::RunRec};
use crate::core::session::Status;
use crate::core::store::{Project, Session};
use crate::core::team::{self, InboxItem};
use crate::theme::Theme;
use crate::ui::agents::{activity, ago, one_line, took, Page};
use crate::ui::dropdown::item;
use crate::ui::kit::px;
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString, Window};
use std::collections::{HashMap, HashSet};

/// How long what just ended stays: an idle worker, a failed subagent.
pub const LINGER_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dot { Live, Wait, Idle, Failed }
/// What Open shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Go { Session(String), Agent(String, String), Run(String, String, String), Report(String) }
/// What Stop ends.
#[derive(Clone, Debug, PartialEq)]
pub enum Halt { Session(String), Agent(String, String), Run(String, String), Checks(String) }
/// An agent at work: a session, a subagent, a machine's run.
#[derive(Clone, Debug)]
pub struct Row { pub key: String, pub depth: usize, pub dot: Dot, pub title: String, pub step: String, /** recent steps: width, still running */ pub bars: Vec<(f32, bool)>, pub model: String, pub ms: u64, pub cost: Option<f64>, pub open: Go, pub stop: Option<Halt> }
/// Something finished: an item where the work ran (`item`), or a machine's run (`run`: machine, id).
#[derive(Clone, Debug)]
pub struct Done { pub key: String, pub title: String, pub failed: bool, pub at: u64, pub note: String, pub bad_checks: usize, pub unmerged: bool, pub sid: Option<String>, pub item: Option<String>, pub run: Option<(String, String)>, pub open: Go }
#[derive(Clone, Debug, Default)]
pub struct Card { pub key: String, pub root: String, pub name: String, pub place: String, pub rows: Vec<Row>, pub done: Vec<Done> }

/// The rows of Now.
enum Now { Task, /** Needs you, and how many */ Needs(usize), Need { need: Need, last: bool }, Clear, Find(usize), NoMatch, Card { row: CardRow, key: String, first: bool, last: bool } }
/// What waits for the person: a question of a session, failed work, a run of a machine that failed, that reached its
/// budget or asks something, a connector to approve, a message or a card held, a value or a sign-in Claude asks for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum NeedKind { Session, Failed, Run, Budget, Connector, Answer, Outbox, Value }
/// One of them: the machine ("" for work of this window) and its id.
type Need = (NeedKind, String, String);
enum CardRow { Name(String, String), Row(Row), Completed { key: String, name: String, n: usize, one: bool, open: bool, open_wt: usize }, ClearAsk(String, usize), Done(Done, /** its report shows */ bool) }

/// The width of the steps column.
const BARS_W: f32 = 190.;
/// The background of what needs the person: a tint over the card colour, so it stays clean on a light page too.
pub fn need_bg(t: &Theme) -> gpui_kit::Hsla { t.island.blend(t.amber.opacity(0.12)) }
/// The last steps of a turn as small bars: as wide as they took, the one going on lit.
fn bars(msgs: &Msgs) -> Vec<(f32, bool)> {
    let start = msgs.iter().rposition(|m| matches!(m, Msg::User { .. })).unwrap_or(0);
    let mut v: Vec<(f32, bool)> = msgs.iter().skip(start).rev().filter_map(|m| if let Msg::Tool(t) = m { Some((8. + ((t.ms.unwrap_or(0) as f32 / 1000.).sqrt() * 7.).min(40.), t.state == ToolState::Run)) } else { None }).take(6).collect();
    for b in v.iter_mut().filter(|b| b.1) { b.0 = 40.; }
    // the newest that fit the column whole (a cut bar looks broken)
    let mut w = 0.; v.retain(|b| { w += b.0 + 3.; w <= BARS_W + 3. });
    v.reverse(); v
}
/// The subagents of a conversation still worth a row: running, or failed less than 30 s ago.
fn agents_now<'a>(l: &'a Msgs, depth: usize, now: u64, out: &mut Vec<(usize, &'a Tool)>) {
    for m in l { if let Msg::Tool(t) = m {
        let show = t.is_agent() && t.agent.as_ref().is_some_and(|a| a.status == AgentStatus::Running || (a.status == AgentStatus::Failed && a.ended.is_some_and(|e| now.saturating_sub(e) < LINGER_MS)));
        if show { out.push((depth, t)); }
        if !t.kids.is_empty() { agents_now(&t.kids, depth + show as usize, now, out); }
    } }
}
fn plural(n: usize, w: &str) -> String { format!("{n} {w}{}", if n == 1 { "" } else { "s" }) }

impl Workspace {
    /// Agents is on screen: in the main window, or in a window of its own.
    pub fn agents_shown(&self) -> bool { self.center == Center::Agents || self.wins.holder("view", "agents").is_some() }
    /// The project here a machine's run belongs to.
    fn run_project(&self, mid: &str, r: &RunRec) -> Option<&Project> {
        let engine = remote::localengine::is_engine(mid);
        let inside = |root: &str| { let root = root.trim_end_matches('/'); r.root == root || r.root.starts_with(&format!("{root}/")) };
        self.saved.projects.iter().filter(|p| match remote::split(&p.root) { Some((m, path)) => m == mid && inside(path), None => engine && inside(&p.root) }).max_by_key(|p| p.root.len())
    }
    /// What waits for the person, in the order of Needs you: sessions with a question, failed work nobody looked at, and
    /// what waits on the machines (their lists read last).
    fn needs(&self) -> impl Iterator<Item = (NeedKind, &str, &str)> {
        let here: HashSet<&str> = self.saved.projects.iter().flat_map(|p| p.sessions.iter().map(|s| s.id.as_str())).collect();
        let runs = || self.remote.runs.iter().flat_map(|(m, v)| v.iter().filter(|r| r.status == "needs").map(move |r| (m.as_str(), r)));
        let budget = |r: &RunRec| r.note.starts_with("Reached $");
        self.saved.projects.iter().flat_map(|p| p.sessions.iter().filter(|s| s.convo.status == Status::Waiting).map(|s| (NeedKind::Session, "", s.id.as_str())))
            .chain(self.saved.projects.iter().flat_map(|p| self.failed_items(p).map(|i| (NeedKind::Failed, "", i.id.as_str()))))
            .chain(self.failed_runs().into_iter().map(|(m, r)| (NeedKind::Run, m.as_str(), r.id.as_str())))
            .chain(runs().filter(move |(_, r)| budget(r)).map(|(m, r)| (NeedKind::Budget, m, r.id.as_str())))
            .chain(self.agents.machines.iter().filter(|(_, m)| !m.member).flat_map(|(k, m)| m.connectors.iter().filter(|c| c.waiting).map(move |c| (NeedKind::Connector, k.as_str(), c.id.as_str()))))
            .chain(runs().filter(move |(_, r)| !budget(r) && !here.contains(r.sid.as_str())).map(|(m, r)| (NeedKind::Answer, m, r.id.as_str())))
            .chain(self.agents.machines.iter().flat_map(|(k, m)| m.outbox.iter().filter(|o| o.state == "held" || o.state == "waiting").map(move |o| (NeedKind::Outbox, k.as_str(), o.id.as_str()))))
            .chain(self.vars_open(None).map(|(m, a)| (NeedKind::Value, m.as_str(), a.id.as_str())))
    }
    /// The Agents button's number, and Needs you's.
    pub fn needs_count(&self) -> usize { self.needs().count() }
    fn failed_items<'a>(&'a self, p: &'a Project) -> impl Iterator<Item = &'a InboxItem> {
        p.inbox.iter().filter(move |i| i.asks(&p.inbox) && !i.sid.as_ref().is_some_and(|s| p.sessions.iter().any(|x| &x.id == s && matches!(x.convo.status, Status::Working | Status::Waiting))))
    }
    /// Failed runs of the machines that no item here speaks for.
    fn failed_runs(&self) -> Vec<(&String, &RunRec)> {
        self.remote.runs.iter().flat_map(|(m, v)| v.iter().map(move |r| (m, r))).filter(|(m, r)| r.alert && !r.cleared && matches!(r.status.as_str(), "failed" | "stopped" | "review") && !self.agents.cleared.contains(&r.id) && !self.run_item_here(m, r)).collect()
    }
    fn run_item_here(&self, mid: &str, r: &RunRec) -> bool { !r.item.is_empty() && self.run_project(mid, r).is_some_and(|p| p.inbox.iter().any(|i| i.id == r.item)) }
    /// The project cards: who works now, as a tree, and what completed there. (Reads what is in memory only.)
    pub fn now_cards(&self, now: u64) -> Vec<Card> {
        let mut cards: Vec<Card> = vec![];
        let mut runs: HashMap<String, Vec<(&String, &RunRec)>> = HashMap::new();
        let mut elsewhere: Vec<(&String, &RunRec)> = vec![];
        for (m, v) in &self.remote.runs { for r in v.iter().filter(|r| !r.cleared && !self.agents.cleared.contains(&r.id)) { match self.run_project(m, r) { Some(p) => runs.entry(p.id.clone()).or_default().push((m, r)), None => elsewhere.push((m, r)) } } }
        for p in &self.saved.projects {
            let c = self.project_card(p, runs.remove(&p.id).unwrap_or_default(), now);
            if !c.rows.is_empty() || !c.done.is_empty() { cards.push(c); }
        }
        // runs of a machine's folder that is not open here
        elsewhere.sort_by(|a, b| (a.0, &a.1.root).cmp(&(b.0, &b.1.root)));
        for (m, r) in elsewhere {
            let key = format!("{m}{}", r.root);
            if cards.last().is_none_or(|c| c.key != key) { cards.push(Card { key: key.clone(), root: remote::join(m, &r.root), name: r.root.trim_end_matches('/').rsplit('/').next().unwrap_or("").into(), place: self.machine_name(&remote::join(m, "/")), ..Default::default() }); }
            let c = cards.last_mut().unwrap();
            if let Some(x) = self.run_row(m, r, now) { c.rows.push(x); } else if let Some(d) = self.run_done(m, r) { c.done.push(d); }
        }
        cards.retain(|c| !c.rows.is_empty() || !c.done.is_empty());
        for c in cards.iter_mut() { c.done.sort_by(|a, b| b.at.cmp(&a.at)); }
        cards.sort_by_key(|c| c.rows.is_empty()); // (stable: the projects' own order)
        cards
    }
    fn project_card(&self, p: &Project, runs: Vec<(&String, &RunRec)>, now: u64) -> Card {
        let sess: HashMap<&str, &Session> = p.sessions.iter().map(|s| (s.id.as_str(), s)).collect();
        let open_tasks = |sid: &str| p.team.iter().filter(|x| x.from == sid && x.to != sid && matches!(x.status.as_str(), "sent" | "working") && sess.contains_key(x.to.as_str())).map(|x| x.to.as_str()).collect::<HashSet<_>>().len();
        // (session or run, who handed it its work, its rows: itself, then its subagents)
        let mut nodes: Vec<(String, Option<String>, Vec<Row>)> = vec![];
        for s in &p.sessions {
            let working = s.convo.status == Status::Working;
            let mut subs = vec![];
            if working || self.chat.live.contains(&s.id) { agents_now(&s.convo.msgs, 1, now, &mut subs); }
            let task = p.team.iter().rev().find(|x| x.to == s.id && x.status != "sent");
            let waits = open_tasks(&s.id);
            let run = runs.iter().find(|(_, r)| r.sid == s.id || r.reviewer == s.id);
            // a worker whose task just ended stays a moment (it is alive, and may get the next one)
            let idle = task.and_then(|x| x.done_at).filter(|d| now.saturating_sub(*d) < LINGER_MS);
            let (dot, step, ms, stop) = if working {
                (Dot::Live, activity(s).or_else(|| task.filter(|x| x.status == "working").map(|x| x.title.clone())).unwrap_or("Working".into()), s.convo.turn_t0.map(|x| now.saturating_sub(x)).unwrap_or(0),
                    Some(match run { Some((m, r)) if r.status == "working" && r.sid == s.id => Halt::Run((*m).clone(), r.id.clone()), _ => Halt::Session(s.id.clone()) }))
            } else if waits > 0 {
                let since = p.team.iter().filter(|x| x.from == s.id && matches!(x.status.as_str(), "sent" | "working")).map(|x| x.created).min().unwrap_or(now);
                (if s.convo.status == Status::Waiting { Dot::Wait } else { Dot::Idle }, if s.convo.status == Status::Waiting { "Waiting for you".into() } else { format!("Waiting for {}", plural(waits, "worker")) }, now.saturating_sub(since), None)
            } else if s.convo.status == Status::Waiting { if subs.is_empty() { continue } (Dot::Wait, "Waiting for you".into(), 0, None) }
            else if !subs.is_empty() { (Dot::Idle, format!("Waiting for {}", plural(subs.len(), "agent")), 0, None) }
            else if let Some(d) = idle { (Dot::Idle, "Idle".into(), task.map(|x| d.saturating_sub(x.created)).unwrap_or(0), None) }
            else { continue };
            let mut rows = vec![Row { key: s.id.clone(), depth: 0, dot, title: s.title.clone(), step, bars: bars(&s.convo.msgs), model: self.session_model(&s.id).map(|m| crate::core::models::short(&m)).unwrap_or_default(), ms, cost: Some(s.convo.cost), open: Go::Session(s.id.clone()), stop }];
            for (d, x) in subs { let a = x.agent.as_ref().unwrap(); let live = a.status == AgentStatus::Running;
                rows.push(Row { key: x.id.clone(), depth: d, dot: if live { Dot::Live } else { Dot::Failed }, title: if a.description.is_empty() { a.kind.clone() } else { a.description.clone() }, step: if live { a.last.clone().unwrap_or("Working".into()) } else { "Failed".into() },
                    bars: bars(&x.kids), model: String::new(), ms: if live { x.t0.map(|t| now.saturating_sub(t)).unwrap_or(a.ms) } else { a.ms }, cost: None, open: Go::Agent(s.id.clone(), x.id.clone()), stop: a.task_id.clone().filter(|_| live).map(|t| Halt::Agent(s.id.clone(), t)) }); }
            let parent = match run { Some((_, r)) if r.reviewer == s.id => Some(r.sid.clone()), _ => task.map(|x| x.from.clone()).filter(|f| !f.is_empty()) };
            nodes.push((s.id.clone(), parent, rows));
        }
        // a machine's run whose session is quiet (waiting its turn, being checked or reviewed), or is not here
        for (m, r) in &runs { if nodes.iter().any(|n| n.0 == r.sid) { continue } if let Some(x) = self.run_row(m, r, now) { nodes.push((if r.sid.is_empty() { r.id.clone() } else { r.sid.clone() }, None, vec![x])); } }
        // Tern's own checks on finished work
        let checking = |i: &InboxItem| self.agents.checks_running.contains(&i.id) || i.checking(p.checks.len(), p.checks_limit as u32);
        for i in p.inbox.iter().filter(|i| checking(i)) { nodes.push((i.id.clone(), i.sid.clone(), vec![Row { key: i.id.clone(), depth: 0, dot: Dot::Live, title: "Checks".into(), step: one_line(&i.title, 100), bars: vec![], model: String::new(), ms: now.saturating_sub(i.created), cost: None, open: Go::Report(i.id.clone()), stop: self.agents.checks_running.contains(&i.id).then(|| Halt::Checks(i.id.clone())) }])); }
        let shown: HashSet<String> = nodes.iter().map(|n| n.0.clone()).collect();
        let mut rows = vec![];
        // the tree: who has nobody above it here first, each with those it handed work to under it
        fn put(at: usize, depth: usize, nodes: &[(String, Option<String>, Vec<Row>)], used: &mut Vec<bool>, out: &mut Vec<Row>) {
            if std::mem::replace(&mut used[at], true) { return }
            out.extend(nodes[at].2.iter().cloned().map(|mut r| { r.depth += depth; r }));
            for k in 0..nodes.len() { if nodes[k].1.as_deref() == Some(nodes[at].0.as_str()) { put(k, depth + 1, nodes, used, out); } }
        }
        let mut used = vec![false; nodes.len()];
        for k in 0..nodes.len() { if nodes[k].1.as_ref().is_none_or(|x| !shown.contains(x) || *x == nodes[k].0) { put(k, 0, &nodes, &mut used, &mut rows); } }
        for k in 0..nodes.len() { put(k, 0, &nodes, &mut used, &mut rows); } // (two that handed each other work)

        // what completed: the items kept where the work ran, then the machine's runs no item here speaks for
        let autos: HashMap<&str, &str> = self.agents.machines.values().flat_map(|m| m.automations.iter().map(|a| (a.id.as_str(), a.name.as_str()))).collect();
        let mut done: Vec<Done> = vec![];
        for i in p.inbox.iter().filter(|i| i.completed(&p.team) && !self.agents.cleared.contains(&i.id) && !checking(i) && !i.asks(&p.inbox)) {
            // its run goes on (checks, the reviewer): its row above speaks for it
            if runs.iter().any(|(_, r)| r.item == i.id && matches!(r.status.as_str(), "queued" | "working" | "needs")) { continue }
            // a chat that works again is not finished
            if i.kind == "turn" && i.sid.as_ref().is_some_and(|s| shown.contains(s) || sess.get(s.as_str()).is_some_and(|x| x.convo.status == Status::Waiting)) { continue }
            let s = i.sid.as_ref().and_then(|s| sess.get(s.as_str()));
            let unmerged = match s { Some(s) => s.wt.as_ref(), None => i.wt.as_ref() }.is_some_and(|w| !w.merged) && (i.failed || !i.files.is_empty()) && !matches!(i.pr_ci.as_str(), "merged") && i.state != "merged";
            done.push(Done { key: i.id.clone(), title: if i.kind == "turn" { s.map(|s| s.title.clone()).unwrap_or(i.title.clone()) } else { i.title.clone() }, failed: i.failed, at: i.created, note: i.automation.as_deref().and_then(|a| autos.get(a)).map(|x| x.to_string()).unwrap_or_default(),
                bad_checks: i.checks.iter().filter(|c| !c.1).count(), unmerged, sid: i.sid.clone(), item: Some(i.id.clone()), run: None, open: match (&i.sid, s) { (Some(s), Some(_)) => Go::Session(s.clone()), _ => Go::Report(i.id.clone()) } });
        }
        for (m, r) in &runs { if self.run_item_here(m, r) || r.alert { continue } if let Some(d) = self.run_done(m, r) { done.push(d); } }
        Card { key: p.id.clone(), root: p.root.clone(), name: p.name.clone(), place: self.machine_name(&p.root), rows, done }
    }
    fn run_row(&self, m: &str, r: &RunRec, now: u64) -> Option<Row> {
        if !matches!(r.status.as_str(), "queued" | "working") { return None }
        let queued = r.status == "queued";
        Some(Row { key: r.id.clone(), depth: 0, dot: if queued { Dot::Idle } else { Dot::Live }, title: r.title.clone(), step: if r.note.is_empty() { if queued { "Waiting its turn".into() } else { "Working".into() } } else { r.note.clone() }, bars: vec![],
            model: if r.model.is_empty() { String::new() } else { crate::core::models::short(&r.model) }, ms: now.saturating_sub(if r.started > 0 { r.started } else { r.created }), cost: (!queued).then_some(r.cost), open: Go::Run(m.into(), r.root.clone(), r.sid.clone()), stop: Some(Halt::Run(m.into(), r.id.clone())) })
    }
    fn run_done(&self, m: &str, r: &RunRec) -> Option<Done> {
        if !matches!(r.status.as_str(), "review" | "done" | "failed" | "stopped") || r.alert { return None }
        let auto = self.agents.machines.get(m).and_then(|x| x.automations.iter().find(|a| a.id == r.automation)).map(|a| a.name.clone()).unwrap_or_default();
        // (a machine of before 0.16.0 does not say what is merged: a run still to look at counts as not merged)
        let old = !remote::link(m).ok().is_some_and(|l| l.has("now_clear"));
        let unmerged = r.open_wt || (old && r.worktree && r.status == "review" && r.template != "answer");
        // (such a machine keeps no "cleared": done there is what Clear made it)
        if old && r.status == "done" { return None }
        Some(Done { key: r.id.clone(), title: r.title.clone(), failed: matches!(r.status.as_str(), "failed" | "stopped"), at: r.ended.max(r.created), note: auto, bad_checks: 0, unmerged, sid: Some(r.sid.clone()).filter(|s| !s.is_empty()), item: None, run: Some((m.into(), r.id.clone())), open: Go::Run(m.into(), r.root.clone(), r.sid.clone()) })
    }

    // ---------------------------------------------------------------- acting on a row
    pub fn now_open(&mut self, go: &Go, window: &mut Window, cx: &mut Context<Self>) {
        match go {
            Go::Session(s) => self.agents_pick_session(s, cx),
            Go::Agent(s, id) => { self.agents_pick_session(s, cx); self.open_agent(s, Some(id.clone()), cx); }
            Go::Run(m, root, sid) => self.agents2_open_run(m, root, sid, window, cx),
            // its chat is closed: the report, right under its row
            Go::Report(i) => { self.agents.page = if self.agents.page == Page::Inbox(Some(i.clone())) { Page::Overview } else { Page::Inbox(Some(i.clone())) }; self.redraw(VIEW, cx); }
        }
    }
    fn now_stop(&mut self, h: &Halt, cx: &mut Context<Self>) {
        match h {
            Halt::Session(s) => self.stop(s, cx),
            Halt::Agent(s, t) => self.stop_task(s, t, cx),
            Halt::Run(m, id) => self.agents2_call(m, "agents_act", serde_json::json!({ "id": id, "op": "stop" }), "Stopped", cx),
            Halt::Checks(i) => crate::ui::team::stop_checks(i),
        }
        self.redraw(VIEW.and(CLAUDE), cx);
    }
    /// A failed one was looked at (opened, or put away): it goes to its project's Completed.
    fn now_seen(&mut self, d_item: Option<&str>, run: Option<&(String, String)>, cx: &mut Context<Self>) {
        if let Some(i) = d_item { self.inbox_state(i, "seen", cx); }
        if let Some((m, id)) = run {
            if let Some(r) = self.remote.runs.get_mut(m).and_then(|v| v.iter_mut().find(|r| &r.id == id)) { r.alert = false; }
            self.agents2_call(m, "agents_act", serde_json::json!({ "id": id, "op": "seen" }), "Moved to Completed", cx);
        }
    }
    /// Clear: a project's completed rows go, on every device. Files, branches, worktrees and chats stay. A row that is the
    /// only way to work that is not merged (no chat of it here) stays.
    pub fn now_clear(&mut self, card: &str, cx: &mut Context<Self>) {
        self.agents.clear_ask = None;
        let Some(c) = self.now_cards(team::now()).into_iter().find(|c| c.key == card) else { return };
        let (go, keep): (Vec<Done>, Vec<Done>) = c.done.into_iter().partition(|d| !d.unmerged || d.sid.as_deref().is_some_and(|s| self.sess(s).is_some()));
        if !keep.is_empty() { self.flash(&format!("{} not merged: kept (open it to merge, or discard it)", keep.len()), cx); }
        let away = self.saved.projects.iter().any(|p| p.id == card) && self.team_elsewhere(card) && self.server_team(card).is_none();
        if away { self.flash("Not connected to its machine: nothing was cleared", cx); return }
        let items: Vec<String> = go.iter().filter_map(|d| d.item.clone()).collect();
        let mut by_machine: HashMap<String, Vec<String>> = HashMap::new();
        for (m, r) in go.iter().filter_map(|d| d.run.clone()) { by_machine.entry(m).or_default().push(r); }
        for d in &go { self.agents.cleared.insert(d.key.clone()); }
        let there = self.saved.projects.iter().find(|p| p.id == card).map(|p| p.id.clone()).and_then(|p| self.server_team(&p));
        for p in self.saved.projects.iter_mut().filter(|p| p.id == card) { for i in p.inbox.iter_mut().filter(|i| items.contains(&i.id)) { i.state = "dismissed".into(); } }
        self.persist(); self.redraw(VIEW, cx);
        // where the work ran
        let mut calls: Vec<(String, Vec<String>, Vec<String>)> = vec![];
        if let Some(r) = there { let runs = remote::split(&r).and_then(|(m, _)| by_machine.remove(m)).unwrap_or_default(); if !items.is_empty() || !runs.is_empty() { calls.push((r, items, runs)); } }
        for (m, runs) in by_machine { let root = go.iter().find_map(|d| match &d.open { Go::Run(x, root, _) if *x == m => Some(remote::join(&m, root)), _ => None }).unwrap_or(remote::join(&m, "/")); calls.push((root, vec![], runs)); }
        for (root, items, runs) in calls {
            cx.spawn(async move |w, cx| {
                let keys: Vec<String> = items.iter().chain(&runs).cloned().collect();
                let r = cx.background_executor().spawn(async move { clear_there(&root, &items, &runs) }).await;
                let _ = w.update(cx, |w, cx| { match r {
                    Ok(0) => {}
                    Ok(n) => w.flash(&format!("{} not cleared: started by someone else", plural(n, "row")), cx),
                    Err(e) => { for k in &keys { w.agents.cleared.remove(k); } w.flash(&format!("Not cleared there: {e}"), cx); }
                } w.agents_runs_tick(cx); });
            }).detach();
        }
    }
    /// ⋯ of a completed row whose work is not merged.
    fn now_more(&mut self, d: &Done, what: &str, cx: &mut Context<Self>) {
        let here = d.sid.clone().filter(|s| self.sess(s).is_some());
        if what == "discard" { self.agents.confirm_delete = Some(format!("wt:{}", d.key)); self.redraw(VIEW, cx); return }
        let Some(sid) = here else { return };
        if self.sess(&sid).is_some_and(crate::ui::chat::logic::is_busy) { self.flash("It is working: wait until it finishes", cx); return }
        if let Some(pid) = self.proj_of(&sid).map(|p| p.id.clone()) { self.switch_project(&pid); }
        match what { "merge" => self.wt_merge_then(&sid, cx, |_, _, _| {}), _ => self.review_worktree(&sid, cx) }
    }
    fn now_discard(&mut self, d: &Done, cx: &mut Context<Self>) {
        self.agents.confirm_delete = None;
        if let Some((m, id)) = &d.run { self.agents.cleared.insert(d.key.clone()); self.agents2_call(m, "agents_act", serde_json::json!({ "id": id, "op": "discard" }), "Discarded", cx); return }
        let Some(sid) = d.sid.clone().filter(|s| self.sess(s).is_some()) else {
            // its chat is closed: the worktree it left
            let Some((iid, root, w)) = d.item.as_ref().and_then(|i| self.saved.projects.iter().find_map(|p| p.inbox.iter().find(|x| &x.id == i).and_then(|x| x.wt.clone()).map(|w| (i.clone(), p.root.clone(), w)))) else { return };
            cx.spawn(async move |me, cx| {
                let r = cx.background_executor().spawn(async move { remote::wt::remove(&root, &w.path, &w.branch) }).await;
                let _ = me.update(cx, |me, cx| match r { Ok(_) => { me.inbox_state(&iid, "dismissed", cx); me.flash("Worktree discarded", cx); } Err(e) => me.flash(&format!("Not discarded: {e}"), cx) });
            }).detach();
            return
        };
        if self.sess(&sid).is_some_and(crate::ui::chat::logic::is_busy) { self.flash("It is working: stop it first", cx); return }
        // (closing its chat works in its own project)
        if let Some(pid) = self.proj_of(&sid).map(|p| p.id.clone()) { self.switch_project(&pid); }
        if let Some(i) = &d.item { self.inbox_state(i, "dismissed", cx); }
        self.wt_discard(&sid, cx);
    }

    // ---------------------------------------------------------------- the left list
    /// A phone's width: the list is a row on top of the page.
    pub fn agents_compact(&self, window: &Window) -> bool { window.viewport_size().width < px(760.) }
    /// The machines with automations: this device's engine first, then by name.
    fn agent_places(&self) -> Vec<String> {
        let mut v: Vec<String> = self.agents.machines.keys().cloned().collect();
        v.sort_by_key(|i| (!remote::localengine::is_engine(i), self.machine_name(&remote::join(i, "/"))));
        v
    }
    fn agents_nav(&self, t: &Theme, wide: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let page = &self.agents.page;
        let first = self.agent_places().into_iter().next().unwrap_or_default();
        let needs = self.needs_count();
        let on = self.agents.machines.values().map(|m| if m.paused { 0 } else { m.automations.iter().filter(|a| a.on).count() }).sum::<usize>();
        let setup = self.agents.machines.values().flat_map(|m| m.connectors.iter()).filter(|c| !c.needs_setup.is_empty()).count();
        [("ag-overview", "Now", matches!(page, Page::Overview | Page::Inbox(_) | Page::Team(_)), if needs > 0 { needs.to_string() } else { String::new() }, needs > 0, Page::Overview),
            ("ag-autos", "Automations", matches!(page, Page::Autos | Page::New | Page::Auto2(..)), if on > 0 { format!("{on} on") } else { String::new() }, false, Page::Autos),
            ("ag-conns", "Connectors", matches!(page, Page::Conns(_)), if setup > 0 { format!("{setup} to set up") } else { String::new() }, setup > 0, Page::Conns(first.clone())),
            ("ag-vars", "Variables", matches!(page, Page::Vars(_)), String::new(), false, Page::Vars(first))]
            .into_iter().map(|(id, label, sel, n, hot, to)| div().id(id).relative().child(probe(id)).cursor_pointer().min_h(px(36.)).px(px(12.)).flex().items_center().gap(px(8.)).rounded(px(8.)).text_size(px(14.))
                .when(sel, |d| d.bg(t.sel_soft).font_weight(FontWeight::SEMIBOLD)).when(!sel, |d| d.hover(|s| s.bg(t.hover)))
                .child(div().when(wide, |d| d.flex_1()).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label))
                .when(!n.is_empty() && (wide || hot), |d| d.child(div().flex_none().text_size(px(12.)).text_color(if hot { t.amber } else { t.mu }).child(n)))
                .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = to.clone(); w.agents.tried = None; w.agents.confirm_delete = None; if let Page::Vars(m) = &to { if !m.is_empty() { w.vars_refresh(m, cx); } } w.redraw(VIEW, cx); })).into_any_element()).collect()
    }
    pub fn agents_panel(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.agents_compact(window) { return div().into_any_element() }
        let nav = self.agents_nav(t, true, cx);
        island(t).w(px(self.saved.layout.db)).flex_none().min_h_0().overflow_hidden()
            .child(div().px(px(24.)).pt(px(16.)).pb(px(8.)).text_size(px(15.)).font_weight(FontWeight::BOLD).child("Agents"))
            .child(div().id("ag-list").flex_1().min_h_0().overflow_y_scroll().p(px(12.)).pt(px(4.)).flex().flex_col().gap(px(2.)).children(nav))
            .into_any_element()
    }

    // ---------------------------------------------------------------- the page
    pub fn agents_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let places = self.agent_places();
        let pick = |w: &Self, m: &str, to: fn(String) -> Page, cx: &mut Context<Self>| (places.len() > 1).then(|| w.dropdown(t, "ag-place", m, places.iter().map(|i| item(i.clone(), w.machine_name(&remote::join(i, "/")))).collect(), "", cx, move |w, v, cx| { if matches!(to(String::new()), Page::Vars(_)) { w.vars_refresh(&v, cx); } w.agents.page = to(v); w.agents.tried = None; w.redraw(VIEW, cx); }));
        let back = |cx: &mut Context<Self>| div().id("ag-back-autos").relative().child(probe("ag-back-autos")).cursor_pointer().self_start().min_h(px(28.)).flex().items_center().text_size(px(13.)).text_color(t.mu).hover(|s| s.text_color(t.tx)).child("‹ Automations").on_click(cx.listener(|w, _, _, cx| { w.agents.page = Page::Autos; w.redraw(VIEW, cx); }));
        let none = || div().text_size(px(13.)).text_color(t.mu).child("No machine is connected yet").into_any_element();
        let now = matches!(self.agents.page, Page::Overview | Page::Inbox(_) | Page::Team(_));
        let body = match self.agents.page.clone() {
            Page::Overview | Page::Inbox(_) | Page::Team(_) => self.now_page(t, window, cx),
            Page::Autos => self.autos_page(t, cx),
            Page::New => div().flex().flex_col().gap(px(10.)).child(back(cx)).child(self.agents_new(t, window, cx)).into_any_element(),
            Page::Auto2(m, id) => div().flex().flex_col().gap(px(10.)).child(back(cx)).child(self.agents2_auto_view(t, &m, &id, cx)).into_any_element(),
            Page::Conns(m) if m.is_empty() => none(),
            Page::Conns(m) => { let p = pick(self, &m, Page::Conns, cx); div().flex().flex_col().gap(px(12.)).children(p.map(|p| div().flex().child(p))).child(self.agents2_conns_view(t, &m, window, cx)).into_any_element() }
            Page::Vars(m) if m.is_empty() => none(),
            Page::Vars(m) => { let p = pick(self, &m, Page::Vars, cx); div().flex().flex_col().gap(px(12.)).children(p.map(|p| div().flex().child(p))).child(self.vars_page(t, &m, window, cx)).into_any_element() }
        };
        let nav = self.agents_compact(window).then(|| div().flex_none().flex().flex_wrap().gap(px(4.)).p(px(8.)).children(self.agents_nav(t, false, cx)));
        // the room it has, measured while drawn (the chat beside it, a small window): rows show less when it is narrow
        let cell = self.agents.width.clone();
        let measure = gpui_kit::canvas(move |b, window, _| { let w = b.size.width / px(1.); if (cell.replace(w) - w).abs() > 1. { let v = window.current_view(); window.on_next_frame(move |_, cx| cx.notify(v)); } }, |_, _, _, _| {}).absolute().inset_0();
        let page = if now { div().id("ag-page").relative().child(probe("ag-page")).flex_1().min_h_0().flex().flex_col().child(div().flex_none().relative().child(measure).max_w(px(1100.)).w_full().mx_auto().h(px(1.))).child(body) }
            else { div().id("ag-page").relative().child(probe("ag-page")).flex_1().min_h_0().overflow_y_scroll().child(div().relative().child(measure).max_w(px(920.)).w_full().mx_auto().p(px(22.)).flex().flex_col().gap(px(18.)).child(body)) };
        // Now is cards on the window itself; the other pages are one panel
        if now { div().flex_1().min_w_0().min_h_0().flex().flex_col().children(nav).child(page).into_any_element() } else { island(t).flex_1().min_w_0().min_h_0().children(nav).child(page).into_any_element() }
    }

    /// Every automation, grouped under its machine's name when there is more than one place.
    fn autos_page(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let places = self.agent_places();
        let ms: Vec<(String, crate::ui::agents2::Machine2)> = places.into_iter().filter_map(|i| self.agents.machines.get(&i).cloned().map(|m| (i, m))).collect();
        let paused = ms.iter().any(|(_, m)| !m.member && m.paused);
        let mut col = div().flex().flex_col().gap(px(12.)).child(div().flex().flex_wrap().items_center().gap(px(8.)).child(div().flex_1().min_w(px(140.)).text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("Automations"))
            .when(ms.iter().any(|(_, m)| !m.member), |d| d.child(ghost(t).id("ag-pause").relative().child(probe("ag-pause")).when(paused, |d| d.text_color(t.amber)).child(if paused { "Resume all" } else { "Pause all" }).on_click(cx.listener(move |w, _, _, cx| w.auto_pause_all(!paused, cx)))))
            .child(primary(t).id("ag-new").relative().child(probe("ag-new")).child("New automation").on_click(cx.listener(|w, _, _, cx| { w.agents.page = Page::New; w.redraw(VIEW, cx); }))));
        let mut n = 0;
        for (mid, m) in &ms {
            if m.automations.is_empty() { continue }
            if ms.len() > 1 { col = col.child(div().relative().child(probe(format!("ag2-group-{mid}"))).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.mu).child(self.machine_name(&remote::join(mid, "/")))); }
            let mut list = div().rounded(px(12.)).border_1().border_color(t.bd).bg(t.island2).overflow_hidden().flex().flex_col();
            for (k, a) in m.automations.iter().enumerate() {
                let to = Page::Auto2(mid.clone(), a.id.clone());
                let sub = if !a.last_error.is_empty() { format!("Error: {}", a.last_error.chars().take(120).collect::<String>()) } else if !a.on { "Off".into() } else if m.paused { "Paused".into() } else { crate::ui::agents2::when_words(a, &m.connectors) };
                list = list.child(div().id(SharedString::from(format!("ag2-a-{n}"))).relative().child(probe(format!("ag2-a-{n}"))).cursor_pointer().min_h(px(48.)).px(px(16.)).py(px(8.)).flex().items_center().gap(px(12.)).when(k > 0, |d| d.border_t_1().border_color(t.bd)).hover(|s| s.bg(t.hover))
                    .child(sdot(if a.on && !m.paused { t.green } else { t.fa }))
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis().child(a.name.clone())).child(div().text_size(px(12.5)).text_color(if a.last_error.is_empty() { t.mu } else { t.red }).overflow_hidden().whitespace_nowrap().text_ellipsis().child(sub)))
                    .child(icon("chev", 12., t.fa))
                    .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = to.clone(); w.agents.confirm_delete = None; w.agents.trail = None; w.redraw(VIEW, cx); })));
                n += 1;
            }
            col = col.child(list);
        }
        if n == 0 { col = col.child(div().text_size(px(13.)).text_color(t.mu).child("No automations yet")); }
        col.into_any_element()
    }

    /// One row of Needs you: a dot, what it is, what it asks, its answers.
    pub fn need_card(&self, t: &Theme, id: String, title: String, what: String, buttons: Vec<AnyElement>) -> gpui_kit::Stateful<gpui_kit::Div> {
        div().id(SharedString::from(id.clone())).relative().child(probe(id)).px(px(16.)).py(px(14.)).rounded(px(12.)).bg(need_bg(t)).border_1().border_color(t.amber.opacity(0.35)).flex().flex_wrap().items_center().gap(px(12.))
            .child(div().flex_1().min_w(px(220.)).flex().items_center().gap(px(12.)).child(sdot(t.amber).size(px(9.)).rounded(px(5.)))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(3.)).child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis().child(title)).child(div().text_size(px(12.5)).text_color(t.mu).child(what))))
            .child(div().flex().flex_wrap().gap(px(8.)).children(buttons))
    }
    /// The card of one thing that waits for the person (`None`: it is answered since).
    fn need_row(&mut self, t: &Theme, (kind, mid, id): &Need, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let btn = |d: gpui_kit::Div, id: String, label: String| d.h(px(32.)).id(SharedString::from(id.clone())).relative().child(probe(id)).child(label);
        // failed: opened or put away, it goes to Completed
        let failed = |key: &str, title: String, why: String, it: Option<String>, run: Option<(String, String)>, go: Go, cx: &mut Context<Self>| {
            let (i2, r2) = (it.clone(), run.clone());
            let b = vec![
                btn(primary(t), format!("ag-fail-open-{key}"), "Open".into()).on_click(cx.listener(move |w, _, window, cx| { w.now_seen(it.as_deref(), run.as_ref(), cx); w.now_open(&go, window, cx); })).into_any_element(),
                btn(ghost(t), format!("ag-fail-ok-{key}"), "Dismiss".into()).on_click(cx.listener(move |w, _, _, cx| w.now_seen(i2.as_deref(), r2.as_ref(), cx))).into_any_element()];
            Some(self.need_card(t, format!("ag-fail-{key}"), title, why, b).into_any_element())
        };
        match kind {
            NeedKind::Session => {
                let s = self.saved.projects.iter().flat_map(|p| &p.sessions).find(|s| s.id == *id)?;
            let sid = s.id.clone();
            let pending = s.convo.msgs.iter().rev().find(|m| matches!(m, Msg::Perm { state: crate::core::claude::PermState::Pending, .. } | Msg::Ask { state: crate::core::claude::AskState::Pending, .. } | Msg::Plan { state: crate::core::claude::PlanState::Pending, .. }));
            let (what, quick): (String, Option<(String, &'static str, &'static str)>) = match pending {
                Some(Msg::Perm { id, tool, input, .. }) => { let c = input["command"].as_str().or(input["file_path"].as_str()).unwrap_or(""); let long = c.chars().count() > 400;
                    // a command too long to show here is read in its chat before it is allowed
                    (format!("May it use {}{}{}?", tool.trim_start_matches("mcp__tern-db__"), if c.is_empty() { "" } else { ": " }, if long { format!("{}…", c.chars().take(400).collect::<String>()) } else { c.to_string() }), (!long).then(|| (id.clone(), "Allow", "allow"))) }
                Some(Msg::Ask { questions, .. }) => (questions.first().map(|q| q.question.clone()).unwrap_or("A question".into()), None),
                Some(Msg::Plan { id, plan, .. }) => (format!("A plan to approve: {}", one_line(plan, 200)), Some((id.clone(), "Approve", "allowAlways"))),
                _ => ("Waiting for your answer".into(), None),
            };
            let mut b: Vec<AnyElement> = vec![];
            // a single question with choices: answered with one click
            if let Some(Msg::Ask { id, questions, .. }) = pending { if questions.len() == 1 && !questions[0].multi_select { for (k, o) in questions[0].options.iter().enumerate() {
                let (s1, c1, q, l) = (sid.clone(), id.clone(), questions[0].question.clone(), o.label.clone());
                b.push(btn(ghost(t), format!("ag-opt-{sid}-{k}"), l.clone()).on_click(cx.listener(move |w, _, _, cx| w.answer_card(&s1, &c1, None, None, Some(HashMap::from([(q.clone(), l.clone())])), cx))).into_any_element());
            } } }
            if let Some((cid, label, dec)) = quick {
                let (s1, c1) = (sid.clone(), cid.clone());
                b.push(btn(primary(t), format!("ag-quick-{sid}"), label.into()).on_click(cx.listener(move |w, _, _, cx| w.answer_card(&s1, &c1, Some(dec), None, None, cx))).into_any_element());
                if dec == "allow" { let s1 = sid.clone(); b.push(btn(ghost(t), format!("ag-deny-{sid}"), "Deny".into()).on_click(cx.listener(move |w, _, _, cx| w.answer_card(&s1, &cid, Some("deny"), None, None, cx))).into_any_element()); }
            }
            let s1 = sid.clone();
            b.push(btn(ghost(t), format!("ag-need-open-{sid}"), "Open".into()).on_click(cx.listener(move |w, _, _, cx| w.agents_pick_session(&s1, cx))).into_any_element());
                Some(self.need_card(t, format!("ag-need-{sid}"), s.title.clone(), what, b).into_any_element())
            }
            NeedKind::Failed => {
                let (p, i) = self.saved.projects.iter().find_map(|p| Some((p, p.inbox.iter().find(|i| i.id == *id)?)))?;
                let go = match i.sid.as_deref().filter(|s| p.sessions.iter().any(|x| x.id == *s)) { Some(s) => Go::Session(s.into()), None => Go::Report(i.id.clone()) };
                let why = one_line(&i.summary, 200);
                failed(id, i.title.clone(), if why.is_empty() { "It stopped with an error".into() } else { why }, Some(i.id.clone()), None, go, cx)
            }
            NeedKind::Run => {
                let r = self.remote.runs.get(mid)?.iter().find(|r| r.id == *id)?;
                failed(id, r.title.clone(), r.note.clone(), None, Some((mid.clone(), r.id.clone())), Go::Run(mid.clone(), r.root.clone(), r.sid.clone()), cx)
            }
            NeedKind::Value => self.vars_card(t, mid, id, window, cx),
            NeedKind::Budget | NeedKind::Connector | NeedKind::Answer | NeedKind::Outbox => self.agents2_need(t, *kind, mid, id, cx),
        }
    }

    /// New task: what Claude should do, where, in its own worktree or not.
    fn now_task(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        let task = self.agents.task.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("What should Claude do?"))).clone();
        let pick = self.agents.task_project.clone().filter(|id| self.saved.projects.iter().any(|p| &p.id == id)).or_else(|| self.project().map(|p| p.id.clone())).unwrap_or_default();
        let places: Vec<crate::ui::dropdown::Item> = self.saved.projects.iter().map(|p| crate::ui::dropdown::Item { value: p.id.clone(), label: p.name.clone(), note: if remote::is_remote(&p.root) { self.machine_name(&p.root) } else { String::new() } }).collect();
        // (0.8.x) a server's run gets its own worktree unless switched off (Discard can then take its work away)
        let wt = self.task_wt_on(&pick);
        let drop = self.dropdown(t, "ag-task-where", &pick, places, "No project", cx, |w, v, cx| { w.agents.task_project = Some(v); w.redraw(VIEW, cx); });
        div().flex().flex_wrap().items_center().gap(px(10.))
            .child(div().flex_1().min_w(px(220.)).on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, window, cx| { if e.keystroke.key == "enter" && !e.keystroke.modifiers.shift { w.agents_start_task(window, cx); } })).child(Input::new(&task).large()))
            .child(drop)
            .child(div().id("ag-task-wt").relative().child(probe("ag-task-wt")).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().gap(px(6.)).rounded(px(8.)).text_size(px(13.)).when(wt, |d| d.bg(t.sel_soft).text_color(t.tx).child(icon("check", 11., t.blue))).when(!wt, |d| d.bg(t.chip).text_color(t.mu)).child("Own worktree")
                .on_click(cx.listener(|w, _, _, cx| { w.agents.task_wt = !w.agents.task_wt; w.redraw(VIEW, cx); })))
            .child(primary(t).h(px(36.)).px(px(20.)).id("ag-task-go").relative().child(probe("ag-task-go")).child("Start").on_click(cx.listener(|w, _, window, cx| w.agents_start_task(window, cx))))
    }
    /// The page as one long list (what completed stays until it is cleared, up to 200 of a project): only the rows in
    /// view are built, a card is the rows between its first and its last one.
    fn now_page(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut l: Vec<Now> = vec![Now::Task];
        let list: Vec<Need> = self.needs().map(|(k, m, i)| (k, m.to_string(), i.to_string())).collect(); let needs = list.len();
        if needs > 0 { l.push(Now::Needs(needs)); l.extend(list.into_iter().enumerate().map(|(i, need)| Now::Need { need, last: i + 1 == needs })); }
        let find = self.agents.find.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("Find agent or project"))).clone();
        let q = find.read(cx).value().trim().to_lowercase();
        let all = self.now_cards(team::now());
        if all.is_empty() { if needs == 0 { l.push(Now::Clear); } } else {
            l.push(Now::Find(all.iter().map(|c| c.rows.len()).sum()));
            let hit = |s: &str| s.to_lowercase().contains(&q);
            let mut shown = 0;
            for mut c in all {
                if !q.is_empty() && !hit(&c.name) && !hit(&c.place) {
                    // a match keeps those above it, so the tree still reads
                    let mut keep = vec![false; c.rows.len()];
                    for k in 0..c.rows.len() { if hit(&c.rows[k].title) { keep[k] = true; let mut d = c.rows[k].depth; for j in (0..k).rev() { if c.rows[j].depth < d { d = c.rows[j].depth; keep[j] = true; } } } }
                    let mut k = 0; c.rows.retain(|_| { k += 1; keep[k - 1] });
                    c.done.retain(|d| hit(&d.title));
                    if c.rows.is_empty() && c.done.is_empty() { continue }
                }
                shown += 1;
                self.now_card(c, !q.is_empty(), &mut l);
            }
            if shown == 0 { l.push(Now::NoMatch); }
        }
        let field = |i: &gpui_kit::Entity<InputState>, cx: &Context<Self>| gpui_kit::Focusable::focus_handle(i.read(cx), cx);
        let mut fields: Vec<(usize, gpui_kit::FocusHandle)> = self.agents.task.iter().map(|i| (0, field(i, cx))).collect();
        // (a value typed or pasted into a card out of view still goes there)
        for (at, x) in l.iter().enumerate() { if let Now::Need { need: (NeedKind::Value, _, id), .. } = x { fields.extend(self.vars_fields(id).iter().map(|i| (at, field(i, cx)))); } }
        if let Some(at) = l.iter().position(|x| matches!(x, Now::Find(_))) { fields.push((at, field(&find, cx))); }
        let tt = *t;
        long_rows("ag-now", l, 48., move |w, _, x, window, cx| { let t = &tt;
            let e = match x {
                Now::Task => div().pb(px(18.)).child(w.now_task(t, window, cx)),
                Now::Needs(n) => div().pb(px(8.)).child(div().relative().child(probe("ag-needs")).child(w.section(t, "Needs you", Some(*n)))),
                Now::Need { need, last } => div().pb(px(if *last { 18. } else { 8. })).children(w.need_row(t, need, window, cx)),
                Now::Clear => div().child(div().relative().child(probe("ag-clear-all")).py(px(48.)).flex().justify_center().text_size(px(15.)).text_color(t.mu).child("All clear")),
                Now::Find(running) => div().pb(px(8.)).child(div().flex().flex_wrap().items_center().gap(px(10.)).child(div().flex_1().min_w(px(120.)).child(if *running > 0 { w.section(t, "Running", Some(*running)) } else { w.section(t, "Nothing running", None) }))
                    .child(div().relative().child(probe("ag-find")).w(px(240.)).max_w_full().children(w.agents.find.as_ref().map(Input::new)))),
                Now::NoMatch => div().child(div().py(px(20.)).text_size(px(13.)).text_color(t.mu).child("No match")),
                Now::Card { row, key, first, last } => div().when(*last, |d| d.pb(px(8.))).child(div().relative().when(*first, |d| d.child(probe(format!("ag-card-{key}"))).border_t_1().rounded_t(px(12.))).when(*last, |d| d.border_b_1().rounded_b(px(12.)))
                    .bg(t.island).border_l_1().border_r_1().border_color(t.bd).overflow_hidden().child(w.now_card_row(t, row, cx))),
            };
            div().w_full().flex().justify_center().child(e.w_full().max_w(px(1100.)).px(px(6.))).into_any_element()
        }, window, cx).typed_in(&fields, window).flex_1().min_h_0().w_full().py(px(6.)).into_any_element()
    }

    /// A card's rows: its name over who works, what completed (folded), a question about it.
    fn now_card(&self, c: Card, searching: bool, l: &mut Vec<Now>) {
        let one = c.rows.is_empty();
        let report = match &self.agents.page { Page::Inbox(Some(i)) => Some(i.clone()), _ => None };
        let open = self.agents.done_open.contains(&c.key) || (searching && one) || report.as_ref().is_some_and(|r| c.done.iter().any(|d| &d.key == r));
        let mut v: Vec<CardRow> = vec![];
        if !one { v.push(CardRow::Name(c.name.clone(), c.place)); v.extend(c.rows.into_iter().map(CardRow::Row)); }
        if !c.done.is_empty() {
            let open_wt = c.done.iter().filter(|d| d.unmerged).count();
            v.push(CardRow::Completed { key: c.key.clone(), name: c.name, n: c.done.len(), one, open, open_wt });
            if self.agents.clear_ask.as_deref() == Some(c.key.as_str()) { v.push(CardRow::ClearAsk(c.key.clone(), open_wt)); }
            if open { v.extend(c.done.into_iter().map(|d| { let r = report.as_deref() == Some(d.key.as_str()); CardRow::Done(d, r) })); }
        }
        let n = v.len();
        l.extend(v.into_iter().enumerate().map(|(i, row)| Now::Card { row, key: c.key.clone(), first: i == 0, last: i + 1 == n }));
    }
    fn now_card_row(&mut self, t: &Theme, r: &CardRow, cx: &mut Context<Self>) -> AnyElement {
        match r {
            CardRow::Name(name, place) => div().px(px(16.)).py(px(9.)).rounded_t(px(11.)).bg(t.island2).flex().justify_between().gap(px(12.)).text_size(px(12.)).text_color(t.mu).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::BOLD).text_color(t.tx).child(name.clone())).child(div().flex_none().child(place.clone())).into_any_element(),
            CardRow::Row(r) => self.now_row(t, r.clone(), cx),
            CardRow::Completed { key, name, n, one, open, open_wt } => { let (one, open, open_wt, k1, k2) = (*one, *open, *open_wt, key.clone(), key.clone());
                div().id(SharedString::from(format!("ag-done-{}", key))).relative().child(probe(format!("ag-done-{}", key))).cursor_pointer().min_h(px(38.)).pl(px(16.)).pr(px(4.)).flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.mu).when(one, |d| d.bg(t.island2).rounded_t(px(11.)).when(!open, |d| d.rounded_b(px(11.)))).when(!one, |d| d.border_t_1().border_color(t.bd)).hover(|s| s.text_color(t.tx))
                    .child(div().flex_none().child(if open { "▾" } else { "▸" }))
                    .child(div().flex_1().min_w_0().flex().overflow_hidden().whitespace_nowrap().map(|d| if one { d.child(div().min_w_0().overflow_hidden().text_ellipsis().font_weight(FontWeight::BOLD).text_color(t.tx).child(name.clone())).child(div().flex_none().child(format!("\u{a0}· {n} completed"))) } else { d.child(format!("Completed ({n})")) }))
                    .child(div().id(SharedString::from(format!("ag-clear-{}", key))).relative().child(probe(format!("ag-clear-{}", key))).cursor_pointer().flex_none().h(px(32.)).px(px(12.)).flex().items_center().rounded(px(8.)).hover(|s| s.bg(t.hover).text_color(t.tx)).child("Clear")
                        .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); if open_wt > 0 { w.agents.clear_ask = Some(k1.clone()); w.redraw(VIEW, cx); } else { w.now_clear(&k1, cx); } })))
                    .on_click(cx.listener(move |w, _, _, cx| { let was = open; if was { w.agents.done_open.remove(&k2); if matches!(w.agents.page, Page::Inbox(_)) { w.agents.page = Page::Overview; } } else { w.agents.done_open.insert(k2.clone()); } w.redraw(VIEW, cx); })).into_any_element()
            }
            CardRow::ClearAsk(key, open_wt) => { let k3 = key.clone();
                self.now_ask(t, format!("ag-clear-ask-{key}"), format!("{open_wt} not merged. Clear keeps the worktree and the chat: merge there later."), "Clear", false, cx.listener(move |w, _: &gpui_kit::ClickEvent, _, cx| w.now_clear(&k3, cx)), cx.listener(|w, _: &gpui_kit::ClickEvent, _, cx| { w.agents.clear_ask = None; w.redraw(VIEW, cx); })) }
            CardRow::Done(d, report) => self.now_done(t, d.clone(), report.then_some(d.key.as_str()), cx),
        }
    }
    /// A question in the list, answered there.
    #[allow(clippy::too_many_arguments)]
    fn now_ask(&self, t: &Theme, id: String, what: String, yes: &str, red: bool, on: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static, no: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static) -> AnyElement {
        div().relative().child(probe(id.clone())).px(px(16.)).py(px(10.)).border_t_1().border_color(t.bd).flex().flex_wrap().items_center().gap(px(8.)).text_size(px(12.5)).child(div().flex_1().min_w(px(200.)).child(what))
            .child(if red { ghost(t).text_color(t.red) } else { primary(t) }.h(px(32.)).id(SharedString::from(format!("{id}-yes"))).relative().child(probe(format!("{id}-yes"))).child(yes.to_string()).on_click(on))
            .child(ghost(t).h(px(32.)).id(SharedString::from(format!("{id}-no"))).relative().child(probe(format!("{id}-no"))).child("Keep").on_click(no)).into_any_element()
    }
    fn now_row(&self, t: &Theme, r: Row, cx: &mut Context<Self>) -> AnyElement {
        let w = self.agents.width.get();
        let (wide, mid) = (w == 0. || w >= 860., w == 0. || w >= 600.);
        let dot = match r.dot { Dot::Live => pulse(t.blue).into_any_element(), Dot::Wait => sdot(t.amber).into_any_element(), Dot::Idle => sdot(t.fa).into_any_element(), Dot::Failed => sdot(t.red).into_any_element() };
        let time = [if r.ms > 0 { took(r.ms) } else { String::new() }, r.cost.map(|c| format!("${c:.2}")).unwrap_or_default()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
        let (go, halt) = (r.open.clone(), r.stop.clone());
        div().relative().child(probe(format!("ag-row-{}", r.key))).pl(px(16. + 26. * r.depth.min(if mid { 5 } else { 2 }) as f32)).pr(px(16.)).py(px(12.)).border_t_1().border_color(t.bd).flex().flex_wrap().items_center().gap(px(12.))
            .child(div().flex_1().min_w(px(if mid { 160. } else { 220. })).flex().items_center().gap(px(10.))
                .when(r.depth > 0, |d| d.child(div().flex_none().size(px(12.)).mt(px(-10.)).border_l_1().border_b_1().border_color(t.bd2)))
                .child(div().flex_none().size(px(17.)).rounded(px(9.)).when(r.dot == Dot::Live, |d| d.bg(t.blue.opacity(0.2))).flex().items_center().justify_center().child(dot))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(3.)).child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.title.clone())).child(div().text_size(px(12.5)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.step.clone()))))
            .when(wide, |d| d.child(div().flex_none().w(px(BARS_W)).flex().items_center().gap(px(3.)).overflow_hidden().children(r.bars.iter().map(|(w, live)| div().flex_none().h(px(6.)).w(px(*w)).rounded(px(3.)).bg(if *live { t.blue } else { t.fa.opacity(0.45) })))))
            .when(mid, |d| d.child(div().flex_none().w(px(96.)).text_size(px(12.5)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.model.clone())))
            .child(div().flex_none().when(mid, |d| d.w(px(104.)).flex().justify_end()).text_size(px(12.5)).text_color(t.mu).whitespace_nowrap().child(time))
            .child(ghost(t).h(px(32.)).id(SharedString::from(format!("ag-open-{}", r.key))).relative().child(probe(format!("ag-open-{}", r.key))).child("Open").on_click(cx.listener(move |w, _, window, cx| w.now_open(&go, window, cx))))
            // (the room of Stop is kept: the columns stay in line)
            .child(div().flex_none().when(mid, |d| d.w(px(58.))).flex().when_some(halt, |d, h| d.child(ghost(t).h(px(32.)).id(SharedString::from(format!("ag-stop-{}", r.key))).relative().child(probe(format!("ag-stop-{}", r.key))).child("Stop").on_click(cx.listener(move |w, _, _, cx| w.now_stop(&h, cx))))))
            .into_any_element()
    }
    fn now_done(&mut self, t: &Theme, d: Done, report: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let go = d.open.clone();
        let asks = self.agents.confirm_delete.as_deref() == Some(&format!("wt:{}", d.key));
        let here = d.sid.as_deref().is_some_and(|s| self.sess(s).is_some());
        let more = d.unmerged.then(|| { let d2 = d.clone(); let items = if here { vec![item("merge", "Merge"), item("changes", "Open changes"), item("discard", "Discard…")] } else { vec![item("discard", "Discard…")] };
            self.more_button(t, &format!("ag-more-{}", d.key), items, cx, move |w, v, cx| w.now_more(&d2, &v, cx)) });
        let mut el = div().flex().flex_col().border_t_1().border_color(t.bd)
            .child(div().id(SharedString::from(format!("ag-ih-{}", d.key))).relative().child(probe(format!("ag-ih-{}", d.key))).cursor_pointer().min_h(px(40.)).pl(px(16.)).pr(px(4.)).flex().items_center().gap(px(10.)).hover(|s| s.bg(t.hover))
                .child(if d.failed { icon("x", 12., t.red) } else { icon("check", 12., t.green) })
                .child(div().flex_1().min_w_0().text_size(px(13.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(d.title.clone()))
                .when(!d.note.is_empty(), |x| x.child(div().flex_none().max_w(px(160.)).text_size(px(12.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(d.note.clone())))
                .when(d.bad_checks > 0, |x| x.child(div().flex_none().text_size(px(12.)).text_color(t.red).child(format!("{} failed", plural(d.bad_checks, "check")))))
                .when(d.unmerged, |x| x.child(div().relative().child(probe(format!("ag-unmerged-{}", d.key))).flex_none().text_size(px(12.)).text_color(t.amber).child("not merged")))
                .child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(ago(d.at)))
                .child(match more { Some(m) => m, None => div().flex_none().w(px(8.)).into_any_element() })
                .on_click(cx.listener(move |w, _, window, cx| w.now_open(&go, window, cx))));
        if asks {
            let d2 = d.clone();
            el = el.child(self.now_ask(t, format!("ag-discard-{}", d.key), "Discard its worktree, branch and chat? This cannot be undone.".into(), "Discard", true, cx.listener(move |w, _: &gpui_kit::ClickEvent, _, cx| w.now_discard(&d2, cx)), cx.listener(|w, _: &gpui_kit::ClickEvent, _, cx| { w.agents.confirm_delete = None; w.redraw(VIEW, cx); })));
        }
        if report == Some(d.key.as_str()) { if let Some(i) = self.saved.projects.iter().find_map(|p| p.inbox.iter().find(|i| i.id == d.key)).cloned() {
            el = el.child(div().relative().child(probe(format!("ag-report-{}", d.key))).px(px(16.)).pb(px(14.)).flex().flex_col().gap(px(8.))
                .when(!i.asked.is_empty(), |x| x.child(div().pl(px(10.)).border_l_2().border_color(t.bd2).text_size(px(12.5)).text_color(t.mu).child(i.asked.chars().take(3000).collect::<String>())))
                .child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("ag-md-{}", i.id))), &i.summary.chars().take(6000).collect::<String>(), t, 13., cx)));
        } }
        el.into_any_element()
    }
}

/// Clear on the machine: in one call, or (a Tern of before 0.16.0) one by one. How many it did not clear.
fn clear_there(root: &str, items: &[String], runs: &[String]) -> Result<usize, String> {
    let (mid, host_root) = remote::split(root).ok_or("No machine")?;
    if remote::link(mid)?.has("now_clear") { return remote::call(root, "now_clear", serde_json::json!({ "root": host_root, "items": items, "runs": runs })).map(|v| v["kept"].as_u64().unwrap_or(0) as usize) }
    let mut kept = 0;
    for i in items { remote::call(root, "inbox_act", serde_json::json!({ "root": root, "id": i, "op": "dismiss" })).map(|_| ()).or_else(|e| if e.contains("No Inbox item") { Ok(()) } else { Err(e) })?; }
    for r in runs { if remote::call(root, "agents_act", serde_json::json!({ "id": r, "op": "done" })).is_err() { kept += 1; } }
    Ok(kept)
}
