//! Agents (rail): the project's team of Claude sessions, the Inbox of finished work, and automations. Made to be read
//! at a glance: the left list says, in words, who is working on what, what needs you and what runs by itself; the
//! middle shows today's numbers, what needs you (answered right there), what runs now (each worker's current action,
//! each run's steps lighting up), then what finished; one click opens the details. Everything is set up by asking
//! Claude (the box at the top, "Edit with Claude"); nothing has to be configured by hand.
#[allow(unused_imports)] use crate::ui::parts::{CLAUDE, VIEW};
use crate::core::claude::Msg;
use crate::core::session::Status;
use crate::core::store::Session;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Page { /** Now */ #[default] Overview, Inbox(Option<String>), Team(String), New,
    /// (0.16.0) every automation of every machine
    Autos,
    /// (0.8.2) a machine's automation (machine, id), a machine's connectors
    Auto2(String, String), Conns(String),
    /// (0.8.1) a machine's variables
    Vars(String) }

#[derive(Default)]
pub struct AgentsState {
    pub page: Page,
    /// (0.16.0) Now: the search box, the project cards whose Completed is open, one whose Clear waits for a word, the rows
    /// cleared here (until the machine has it), and the room the page has (measured while drawn)
    pub find: Option<Entity<InputState>>,
    pub done_open: std::collections::HashSet<String>,
    pub clear_ask: Option<String>,
    pub cleared: std::collections::HashSet<String>,
    pub width: std::rc::Rc<std::cell::Cell<f32>>,
    /// the box "What should happen by itself?" and the New automation box
    pub words: Option<Entity<InputState>>,
    /// an automation, or a worktree's work, asked about deleting
    pub confirm_delete: Option<String>,
    /// (0.11.0) the open automation's folder as its machine says (id, files, approved, running, last lines), and when read
    pub folder: Option<(String, serde_json::Value, u64)>,
    /// (0.8.0) the New task box, the project it starts in (else the one shown), and "own worktree"
    pub task: Option<Entity<InputState>>,
    pub task_project: Option<String>,
    pub task_wt: bool,
    /// (0.8.0) a run of this Mac's engine to show once its session came in (Open on its row)
    pub open_after_sync: Option<String>,
    /// (0.8.2) each connected machine's automations, connectors and outbox; a secret being typed (per connector and
    /// name); (0.13.0) what was pasted into Add, and Try it's tools (connector id, its tools or why not)
    pub machines: std::collections::HashMap<String, crate::ui::agents2::Machine2>,
    pub secret_input: std::collections::HashMap<String, Entity<InputState>>,
    pub conn_paste: Option<Entity<InputState>>,
    pub tried: Option<(String, Result<Vec<crate::core::remote::mcpentry::Tool>, String>)>,
    /// (0.8.3) a run's trail shown (run id, its lines); each machine's limits
    pub trail: Option<(String, Vec<String>)>,
    /// (0.8.4) "Tell me while I am away": (0.13.0) its webhook address, to whom, quiet hours
    pub notify_url: Option<Entity<InputState>>,
    pub notify_to: Option<Entity<InputState>>,
    pub notify_quiet: Option<Entity<InputState>>,
    /// the machine whose "Tell me while I am away" was put in the boxes (once; never typed over)
    pub notify_filled: Option<String>,
    pub limits: std::collections::HashMap<String, crate::core::remote::serverruns::Limits>,
    /// Inbox items whose checks are running now
    pub checks_running: std::collections::HashSet<String>,
    /// work going on that a second click must not start again (a merge, a pull request)
    pub busy: std::collections::HashSet<String>,
}

/// "2 min ago"
pub fn ago(ms: u64) -> String {
    let s = crate::core::team::now().saturating_sub(ms) / 1000;
    match s { 0..=44 => "just now".into(), 45..=3599 => format!("{} min ago", (s + 30) / 60), 3600..=86_399 => format!("{} h ago", s / 3600), _ => format!("{} d ago", s / 86_400) }
}
pub fn took(ms: u64) -> String { let s = ms / 1000; if s < 60 { format!("{s}s") } else if s < 3600 { format!("{}m", s / 60) } else { format!("{}h {}m", s / 3600, (s % 3600) / 60) } }
/// Plain text from markdown (for one-line previews).
fn plain(s: &str) -> String { s.replace("**", "").replace('`', "").replace("__", "").lines().map(|l| l.trim_start_matches(['#', '-', '*', '>', ' '])).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" ") }
pub fn one_line(s: &str, n: usize) -> String { let p = plain(s); if p.chars().count() > n { format!("{}…", p.chars().take(n).collect::<String>()) } else { p } }

/// What a working session is doing now: its current step of the todo list, else its last tool call.
pub fn activity(s: &Session) -> Option<String> {
    if let Some(todos) = &s.convo.todos { let done = todos.iter().filter(|t| t.status == "completed").count(); if let Some(cur) = todos.iter().find(|t| t.status == "in_progress") { return Some(format!("{} ({}/{})", cur.active_form.clone().unwrap_or(cur.content.clone()), done, todos.len())) } }
    let start = s.convo.msgs.iter().rposition(|m| matches!(m, Msg::User { .. })).unwrap_or(0);
    s.convo.msgs.iter().skip(start).rev().find_map(|m| if let Msg::Tool(t) = m { Some(format!("{} {}", t.name.trim_start_matches("mcp__tern-db__"), t.summary).trim().chars().take(80).collect::<String>()) } else { None })
}
/// What a working session is doing now (its todo step or last tool), for Claude's tools.
pub fn activity_of(s: &Session) -> Option<String> { activity(s) }

/// What Claude is told when the user asks for something in Agents: find the need, plan, build, test, show.
pub fn setup_prompt(need: &str) -> String {
    format!("I want something set up in Tern's Agents (a team of Claude sessions working together, a watcher, or an automation that runs by itself).\n\nWhat I need: {}\n\nHow you work (0.8.1): you do the setup yourself on the machine that does the work — install a CLI there if it is missing, add an MCP server, or use the service's API (tern_http). I may be on a tablet: never ask me to run a command, open a terminal or edit a file. For a token or a key: tern_vars op list first (reuse a name that fits), else op request (a form on my device; you never see the value) and refer to it as {{{{NAME}}}}. For a sign-in through a browser (gh, gcloud, an MCP server's login): tern_signin. Help me as my setup assistant: read Tern's manual first (tern_help topic \"agents\"), look at what is set up (tern_agents, tern_automate op list), then ask me only what is really missing (which app, when it should run, what should happen, where the result goes) with the questions card. Check which MCP servers the machine has (tern_automate op list: its connectors). When I agree, build it yourself: an automation with tern_automate (its programs written into its folder with folder_write, an MCP server added with connector_add), a team with tern_new_session, tern_session_update, tern_project_checks. It is saved Off: then tell me in a few plain lines what it does, when, where, what it may change and what it costs a day, show it to me (tern_open with view \"agents:automation:<its name>\", or \"agents:session:<title>\" for a team) and say that I turn it on there (and Approve its programs, if it has any). Only I turn it on. End with one line on how to change it (ask you).",
        if need.trim().is_empty() { "(ask me)".to_string() } else { need.trim().to_string() })
}

impl Workspace {
    pub fn open_agents(&mut self, cx: &mut Context<Self>) { self.center = Center::Agents; cx.notify(); }
    /// Ask Claude to set something up: in the project's setup session (one, reused when it is free).
    pub fn agents_ask_claude(&mut self, need: &str, cx: &mut Context<Self>) {
        let reuse = self.project().and_then(|p| p.sessions.iter().find(|s| s.title == "Agents setup" && s.role.as_deref() == Some("helper") && !matches!(s.convo.status, Status::Working | Status::Waiting)).map(|s| s.id.clone()));
        let sid = match reuse { Some(s) => { self.set_session(&s, cx); s } None => { let s = self.new_session(cx); if let Some(x) = self.sess_mut(&s) { x.title = "Agents setup".into(); x.named = true; x.role = Some("helper".into()); } s } };
        self.show_claude = true;
        self.send(setup_prompt(need), Some(sid), vec![], cx);
    }
    /// Select a session: its page here, its chat on the right.
    pub fn agents_pick_session(&mut self, sid: &str, cx: &mut Context<Self>) {
        if let Some(pid) = self.proj_of(sid).map(|p| p.id.clone()) { if self.saved.active_id.as_deref() != Some(pid.as_str()) { self.switch_project(&pid); } }
        self.set_session(sid, cx); self.show_claude = true;
        self.agents.page = Page::Overview; self.redraw(VIEW, cx);
    }

    // ---------------------------------------------------------------- the pages: ui/agentsnow.rs
    pub(crate) fn section(&self, t: &Theme, title: &str, n: Option<usize>) -> gpui_kit::Div {
        div().flex().items_center().gap(px(8.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(title.to_uppercase()).when_some(n, |d, n| d.child(div().text_color(t.mu).child(n.to_string())))
    }
    pub(crate) fn card(&self, t: &Theme, id: String) -> gpui_kit::Stateful<gpui_kit::Div> {
        div().id(SharedString::from(id.clone())).relative().child(probe(id)).p(px(12.)).rounded(px(12.)).bg(t.island2).border_1().border_color(t.bd).flex().flex_col().gap(px(6.))
    }
    /// (0.8.1) While Agents is shown: each connected machine that runs runs says what they are doing.
    pub fn agents_runs_tick(&mut self, cx: &mut Context<Self>) {
        if !self.agents_shown() { return }
        self.redraw(VIEW.and(CLAUDE), cx); // what hides by itself (a worker idle for 30 s) and the times
        self.agents2_tick(cx);
        let ids: Vec<String> = self.remote.states.iter().filter(|(_, s)| s.online()).map(|(i, _)| i.clone()).filter(|i| crate::core::remote::link(i).ok().is_some_and(|l| l.has("agents2"))).collect();
        for id in ids {
            cx.spawn(async move |w, cx| {
                let i2 = id.clone();
                let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&i2, "/"), "agents_list", serde_json::json!({})) }).await;
                if let Ok(v) = r { let runs: Vec<crate::core::remote::serverruns::RunRec> = serde_json::from_value(v["runs"].clone()).unwrap_or_default(); let _ = w.update(cx, |w, cx| { w.remote.runs.insert(id, runs); w.redraw(VIEW.and(CLAUDE), cx); }); }
            }).detach();
        }
    }
    /// Start the New task: a new session in the chosen project (its own worktree when asked), the words its first
    /// message; it works in the background and shows in the list. On a machine that runs runs (0.8.1) it goes to its
    /// queue there: planned, worked, checked and reviewed with no device connected.
    /// "Own worktree" for New task: on by default for a server's runs, off for this Mac's (the switch turns the default).
    pub fn task_wt_on(&self, pid: &str) -> bool {
        let server = self.saved.projects.iter().find(|p| p.id == pid).is_some_and(|p| self.engine_root(&p.root).is_some() || crate::core::remote::split(&p.root).and_then(|(i, _)| crate::core::remote::link(i).ok()).is_some_and(|l| l.has("agents2")));
        server != self.agents.task_wt
    }
    pub fn agents_start_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(inp) = self.agents.task.clone() else { return };
        let text = inp.read(cx).value().trim().to_string();
        if text.is_empty() { self.flash("Say what Claude should do first", cx); return }
        let Some(pid) = self.agents.task_project.clone().filter(|id| self.saved.projects.iter().any(|p| &p.id == id)).or_else(|| self.project().map(|p| p.id.clone())) else { self.flash("Open a project first", cx); return };
        let title: String = text.split_whitespace().take(6).collect::<Vec<_>>().join(" ").chars().take(40).collect();
        let Some(p) = self.saved.projects.iter().find(|p| p.id == pid).cloned() else { return };
        // decided now, as the switch shows it (it means the same once this Mac's engine has started)
        let wt = self.task_wt_on(&pid);
        // a project on this Mac: its checks go with the task (the engine runs them, as a server does its own)
        let local = !crate::core::remote::is_remote(&p.root);
        let checks = local.then(|| (p.checks.clone(), p.checks_fix, p.checks_limit));
        let has2 = |r: &str| crate::core::remote::split(r).and_then(|(i, _)| crate::core::remote::link(i).ok()).is_some_and(|l| l.has("agents2"));
        // a server, or this Mac's engine when it runs: the same path (plan, work, checks, review)
        if let Some(root) = self.engine_root(&p.root).or(Some(p.root.clone())).filter(|r| has2(r)) {
            inp.update(cx, |s, cx| s.set_value("", window, cx));
            self.agents_task_on(root, title, text, wt, checks, cx);
            return
        }
        // a project on this Mac whose engine is not running yet: started now, then the task goes there (a plain chat
        // if it cannot start)
        if local && !self.saved.settings.engine_off && std::env::var("TERN_NO_ENGINE").is_err() {
            inp.update(cx, |s, cx| s.set_value("", window, cx));
            let (root, p2, t1, t2, x1, x2) = (p.root.clone(), pid.clone(), title.clone(), title, text.clone(), text);
            self.engine_start_then(move |w, id, _, cx| w.agents_task_on(crate::core::remote::join(&id, &root), t1, x1, wt, checks, cx),
                move |w, why, _, cx| match w.team_new_session(&p2, &t2, None, None, None, wt, cx) { Ok(sid) => { w.send(x2, Some(sid), vec![], cx); w.flash(&format!("Started \"{t2}\" as a chat ({why})"), cx); } Err(e) => w.flash(&e, cx) },
                window, cx);
            return
        }
        match self.team_new_session(&pid, &title, None, None, None, wt, cx) {
            Ok(sid) => { inp.update(cx, |s, cx| s.set_value("", window, cx)); self.send(text, Some(sid), vec![], cx); self.flash(&format!("Started \"{title}\""), cx); }
            Err(e) => self.flash(&e, cx),
        }
        cx.notify();
    }
    /// A task to a machine that runs the new engine (a server, or this Mac's engine): `root` is its folder there
    /// (`tern://<machine>/<folder>`); with the checks of a project on this Mac.
    pub fn agents_task_on(&mut self, root: String, title: String, text: String, wt: bool, checks: Option<(Vec<String>, u32, u32)>, cx: &mut Context<Self>) {
        let (mid, host_root) = crate::core::remote::split(&root).map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
        let mut args = serde_json::json!({ "root": host_root, "title": title, "text": text, "worktree": wt });
        if let Some((c, fix, limit)) = checks { args["checks"] = serde_json::json!(c); args["checks_fix"] = fix.into(); args["checks_limit"] = limit.into(); }
        let engine = crate::core::remote::localengine::is_engine(&mid);
        cx.spawn(async move |w, cx| {
            let m2 = mid.clone();
            let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m2, "/"), "agents_task", args) }).await;
            let _ = w.update(cx, |w, cx| {
                match r {
                    Ok(_) => {
                        let there = if engine { "here (it goes on when Tern is closed)" } else { "on the server" };
                        w.flash(&format!("Started \"{title}\" {there}: it is planned, worked on, checked and reviewed"), cx);
                        // its session shows in the project at once
                        if engine { w.remote.synced.remove(&root); w.remote_sessions_sync(&root, cx); }
                    }
                    Err(e) => w.flash(&e, cx),
                }
                w.agents_runs_tick(cx);
            });
        }).detach();
    }
    pub(crate) fn agents_new(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.agents.words.is_none() { self.agents.words = Some(cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Every night at 2:00 run the tests 5 times; when one fails only sometimes, a session finds why and fixes it"))); }
        let words = self.agents.words.clone().unwrap();
        let mine = self.ideas_all();
        let go = cx.listener(|w, _, _, cx| { let s = w.agents.words.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); if s.trim().is_empty() { w.flash("Say what should happen and when first", cx); return } w.agents_ask_claude(&s, cx); });
        // a project on this device: its automations run in this device's background engine (Settings → General)
        let engine_off = self.saved.settings.engine_off && self.project().is_some_and(|p| !crate::core::remote::is_remote(&p.root));
        div().flex().flex_col().gap(px(16.))
            .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("New automation"))
            .child(div().text_size(px(13.)).text_color(t.mu).child("Say what should happen and when."))
            .child(div().on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" && e.keystroke.modifiers.platform { let s = w.agents.words.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); w.agents_ask_claude(&s, cx); } })).child(Input::new(&words)))
            // (0.13.0) no form: Claude builds it from the words, says it in a few lines, and saves it Off for you to turn on
            .when(engine_off, |d| d.child(div().relative().child(probe("au-engine-off")).flex().flex_wrap().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.amber).child("Automations of this project run in the background, which is off.")
                .child(ghost(t).id("au-engine-on").child("Turn it on").on_click(cx.listener(|w, _, _, cx| { w.saved.settings.engine_off = false; w.persist(); w.flash("Background tasks are on: automations go on when Tern is closed", cx); w.redraw(VIEW, cx); })))))
            .child(div().flex().items_center().gap(px(8.)).child(primary(t).id("au-build").relative().child(probe("au-build")).flex().items_center().gap(px(6.)).child(icon("spark", 12., t.on_clay)).child("Set it up").on_click(go)).child(div().text_size(px(12.)).text_color(t.fa).child("⌘↩")))
            .child(div().flex().items_center().gap(px(10.)).child(div().flex_1().min_w_0().child(self.section(t, "Ideas", None)))
                .child(ghost(t).id("au-ideas-me").relative().child(probe("au-ideas-me")).flex().items_center().gap(px(6.)).child(icon("spark", 11., t.clay)).child("Suggest more").on_click(cx.listener(|w, _, _, cx| w.agents_ask_claude(IDEAS_FOR_ME, cx)))))
            .when(!mine.is_empty(), |d| d
                .children(mine.into_iter().enumerate().map(|(i, idea)| { let (w2, iid) = (idea.words.clone(), idea.id.clone());
                    self.card(t, format!("au-my-{i}")).cursor_pointer().hover(|s| s.border_color(t.bd2))
                        .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(idea.title.clone()))
                            .when(idea.shared, |d| d.child(div().flex_none().text_size(px(11.)).px(px(6.)).rounded(px(6.)).bg(t.chip).text_color(t.mu).child("shared in the project")))
                            .child(div().id(SharedString::from(format!("au-my-x-{i}"))).relative().child(probe(format!("au-my-x-{i}"))).flex_none().p(px(3.)).rounded(px(5.)).hover(|s| s.bg(t.bd2)).child(icon("x", 11., t.fa))
                                .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); let _ = w.idea_delete(&iid); w.redraw(VIEW, cx); }))))
                        .child(div().text_size(px(12.5)).text_color(t.mu).child(idea.words.clone()))
                        .on_click(cx.listener(move |w, _, window, cx| { if let Some(i) = w.agents.words.clone() { let v = w2.clone(); i.update(cx, |s, cx| s.set_value(v, window, cx)); } w.redraw(VIEW, cx); })).into_any_element() })))
            .child(self.section(t, "Examples", None))
            .children(crate::core::automation::templates().into_iter().enumerate().map(|(i, (title, w))| { let w2 = w.to_string();
                self.card(t, format!("au-tpl-{i}")).cursor_pointer().hover(|s| s.border_color(t.bd2)).child(div().font_weight(FontWeight::MEDIUM).child(title.to_string())).child(div().text_size(px(12.5)).text_color(t.mu).child(w.to_string()))
                    .on_click(cx.listener(move |w, _, window, cx| { if let Some(i) = w.agents.words.clone() { let v = w2.clone(); i.update(cx, |s, cx| s.set_value(v, window, cx)); } w.redraw(VIEW, cx); })).into_any_element() }))
            .into_any_element()
    }


    pub fn inbox_state(&mut self, iid: &str, state: &str, cx: &mut Context<Self>) {
        // an item of a team on another machine: changed there (the mirror changes at once)
        if let Some(root) = self.saved.projects.iter().find(|p| p.inbox.iter().any(|x| x.id == iid)).map(|p| p.id.clone()).and_then(|pid| self.server_team(&pid)) {
            let op = match state { "approved" => "approve", "dismissed" => "dismiss", "seen" => "seen", _ => "" };
            if !op.is_empty() { let (r, id, op) = (root.clone(), iid.to_string(), op.to_string()); std::thread::spawn(move || { let _ = crate::core::remote::call(&r, "inbox_act", serde_json::json!({ "root": r, "id": id, "op": op })); }); }
        }
        for p in self.saved.projects.iter_mut() { if let Some(x) = p.inbox.iter_mut().find(|x| x.id == iid) { x.state = state.into(); } }
        self.persist(); self.redraw(VIEW, cx);
    }
    /// Open a pull request for a worktree session's work: commit what is left, push its branch, `gh pr create` with the
    /// report as the body; the item keeps the link and reads "pull request".
    pub fn inbox_pr(&mut self, iid: &str, cx: &mut Context<Self>) { self.inbox_pr_then(iid, None, cx) }
    pub fn inbox_pr_then(&mut self, iid: &str, answer: Option<u64>, cx: &mut Context<Self>) {
        let reply = |m: Result<String, String>| if let Some(a) = answer { crate::core::db::mcp::web_reply(a, m) };
        let Some((root, item)) = self.saved.projects.iter().find_map(|p| p.inbox.iter().find(|x| x.id == iid).map(|x| (p.root.clone(), x.clone()))) else { reply(Err("No such item".into())); return };
        let Some(wt) = item.sid.as_ref().and_then(|s| self.sess(s)).and_then(|s| s.wt.clone()) else { self.flash("Only work done in a worktree becomes a pull request", cx); reply(Err("Only work done in a worktree becomes a pull request".into())); return };
        if !self.agents.busy.insert(format!("pr-{iid}")) { reply(Err("A pull request is being opened for it already".into())); return }
        let title = item.title.split_once(" · ").map(|x| x.1.to_string()).unwrap_or(item.title.clone());
        let body = format!("{}\n\n---\nWhat was asked:\n{}\n\nOpened from Tern.", item.summary.chars().take(6000).collect::<String>(), item.asked.chars().take(3000).collect::<String>());
        let iid = iid.to_string();
        self.flash("Opening a pull request…", cx);
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::remote::wt::pr(&root, &wt.path, &wt.base, &wt.branch, &title, &body) }).await;
            let _ = w.update(cx, |w, cx| { w.agents.busy.remove(&format!("pr-{iid}")); match r {
                Ok((url, again)) => { for p in w.saved.projects.iter_mut() { if let Some(x) = p.inbox.iter_mut().find(|x| x.id == iid) { x.pr = Some(url.clone()); x.state = "pull request".into(); x.pr_ci = "running".into(); x.pr_note.clear(); } } w.auto.pr_seen = crate::core::team::now().saturating_sub(90_000); w.persist(); let m = if again { format!("Pushed to its pull request: {url}") } else { format!("Pull request opened: {url}") }; w.flash(&m, cx); if let Some(a) = answer { crate::core::db::mcp::web_reply(a, Ok(m)); } w.redraw(VIEW, cx); }
                Err(e) => { let m = format!("No pull request: {}", e.chars().take(300).collect::<String>()); w.flash(&m, cx); if let Some(a) = answer { crate::core::db::mcp::web_reply(a, Err(m)); } }
            } });
        }).detach();
    }
    /// Approve and commit: the files the work changed, committed with its title (work outside a worktree).
    pub fn inbox_commit(&mut self, iid: &str, cx: &mut Context<Self>) { self.inbox_commit_then(iid, None, cx) }
    /// `answer`: Claude's call waiting for the result.
    pub fn inbox_commit_then(&mut self, iid: &str, answer: Option<u64>, cx: &mut Context<Self>) {
        let say = move |m: Result<String, String>| if let Some(a) = answer { crate::core::db::mcp::web_reply(a, m) };
        let Some((root, item)) = self.saved.projects.iter().find_map(|p| p.inbox.iter().find(|x| x.id == iid).map(|x| (p.root.clone(), x.clone()))) else { say(Err("No such item".into())); return };
        // a team on another machine: committed there
        if let Some(pid) = self.saved.projects.iter().find(|p| p.root == root).map(|p| p.id.clone()) { if let Some(r) = self.server_team(&pid) {
            let id = iid.to_string(); self.flash("Committing on the other machine…", cx);
            cx.spawn(async move |w, cx| {
                let res = cx.background_executor().spawn(async move { crate::core::remote::call(&r, "inbox_act", serde_json::json!({ "root": r, "id": id, "op": "commit" })).map(|v| v.as_str().unwrap_or("").to_string()) }).await;
                let _ = w.update(cx, |w, cx| { match &res { Ok(m) => w.flash(m, cx), Err(e) => w.flash(e, cx) } say(res); });
            }).detach();
            return
        } }
        let files: Vec<String> = item.files.iter().map(|f| f.strip_prefix(&format!("{root}/")).unwrap_or(f).to_string()).collect();
        if files.is_empty() { say(Err("No files recorded for this item".into())); return }
        if !self.agents.busy.insert(format!("commit-{iid}")) { say(Err("It is being committed already".into())); return }
        let msg = if item.kind == "run" { item.title.clone() } else { item.title.split_once(" · ").map(|x| x.1.to_string()).unwrap_or(item.title.clone()) };
        let iid = iid.to_string();
        self.flash("Committing…", cx);
        cx.spawn(async move |w, cx| {
            let (m2, r2) = (msg.clone(), root.clone());
            let res = cx.background_executor().spawn(async move {
                let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(&r2).env("PATH", crate::backend::extras::full_path()).output();
                // a file that is gone counts only if git knew it (its deletion is committed)
                let keep: Vec<String> = files.into_iter().filter(|f| std::path::Path::new(&r2).join(f).exists() || git(&["ls-files", "--error-unmatch", "--", f]).is_ok_and(|o| o.status.success())).collect();
                if keep.is_empty() { return Err("None of its files are there any more".to_string()) }
                let mut add = vec!["add", "-A", "--"]; add.extend(keep.iter().map(|s| s.as_str()));
                let o = git(&add).map_err(|e| e.to_string())?; if !o.status.success() { return Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
                let mut c = vec!["commit", "-m", m2.as_str(), "--"]; c.extend(keep.iter().map(|s| s.as_str()));
                let o = git(&c).map_err(|e| e.to_string())?; if !o.status.success() { return Err(format!("{}{}", String::from_utf8_lossy(&o.stdout).trim(), String::from_utf8_lossy(&o.stderr).trim())) }
                Ok(keep.len())
            }).await;
            let _ = w.update(cx, |w, cx| { w.agents.busy.remove(&format!("commit-{iid}")); match res {
                Ok(n) => { w.inbox_state(&iid, "approved", cx); w.refresh_git(); let m = format!("Committed {n} file{}: {msg}", if n == 1 { "" } else { "s" }); w.flash(&m, cx); if let Some(a) = answer { crate::core::db::mcp::web_reply(a, Ok(format!("{m}. The item is approved."))); } }
                Err(e) => { let m = format!("Not committed: {}", e.chars().take(300).collect::<String>()); w.flash(&m, cx); if let Some(a) = answer { crate::core::db::mcp::web_reply(a, Err(m)); } }
            } });
        }).detach();
    }
    /// The code this work changed: a worktree session's branch, else the checkpoints of its task's turns.
    pub fn inbox_show_changes(&mut self, iid: &str, cx: &mut Context<Self>) {
        let Some(item) = self.saved.projects.iter().find_map(|p| p.inbox.iter().find(|x| x.id == iid).cloned()) else { return };
        let Some(sid) = item.sid.clone() else { self.flash("No session did this: nothing to show", cx); return };
        if self.sess(&sid).is_some_and(|s| s.wt.as_ref().is_some_and(|w| !w.merged)) { self.review_worktree(&sid, cx); return }
        let Some(s) = self.sess(&sid).cloned() else { return };
        // from the task's message on (or the last turn)
        let start = item.task.as_ref().and_then(|t| s.convo.msgs.iter().rposition(|m| matches!(m, Msg::User { text, .. } if text.contains(&format!("(task {t})"))))).unwrap_or_else(|| s.convo.msgs.iter().rposition(|m| matches!(m, Msg::User { .. })).unwrap_or(0));
        let cps: Vec<(String, String, Vec<(String, String)>)> = s.convo.msgs.iter().skip(start).filter_map(|m| if let Msg::Checkpoint { before, after, files, .. } = m { Some((before.clone(), after.clone(), files.iter().map(|f| (f.path.clone(), f.code.clone())).collect())) } else { None }).collect();
        let (Some(first), Some(last)) = (cps.first().cloned(), cps.last().cloned()) else { self.flash("No changes recorded for this work (it changed no files, or ran on another machine)", cx); return };
        let mut files: Vec<(String, String)> = vec![]; for c in &cps { for f in &c.2 { if !files.iter().any(|x| x.0 == f.0) { files.push(f.clone()); } } }
        self.review = Some(crate::ui::review::ReviewReq { title: item.title.chars().take(60).collect(), cwd: self.cwd_for(&sid), a: first.0, b: Some(last.1), files, wt_sid: None });
        self.center = Center::Review; cx.notify();
    }
    /// Send back: a new task to the session that did it (its report comes back to whoever asked the first time, and to the Inbox).
    pub fn inbox_send_back(&mut self, iid: &str, comment: &str, cx: &mut Context<Self>) { let _ = self.inbox_send_back_task(iid, comment, cx); }
    /// The same, giving the new task's id.
    pub fn inbox_send_back_task(&mut self, iid: &str, comment: &str, cx: &mut Context<Self>) -> Result<String, String> {
        let Some((pid, item)) = self.saved.projects.iter().find_map(|p| p.inbox.iter().find(|x| x.id == iid).map(|x| (p.id.clone(), x.clone()))) else { return Err("No such item".into()) };
        if let Some(root) = self.server_team(&pid) {
            let r = crate::core::remote::call(&root, "inbox_act", serde_json::json!({ "root": root, "id": iid, "op": "send_back", "comment": comment }))?;
            if let Some(x) = self.project_by_id_mut(&pid).and_then(|p| p.inbox.iter_mut().find(|x| x.id == iid)) { x.state = "sent back".into(); }
            cx.notify(); let _ = item;
            return Ok(r.as_str().unwrap_or("").to_string())
        }
        let Some(sid) = item.sid.clone() else { return Err("No session did this work".into()) };
        let from = item.task.as_ref().and_then(|t| self.saved.projects.iter().find(|p| p.id == pid).and_then(|p| p.team.iter().find(|x| &x.id == t))).map(|x| x.from.clone()).filter(|f| !f.is_empty() && f != &sid);
        let title = format!("Changes: {}", item.title.split(" · ").last().unwrap_or(&item.title).chars().take(60).collect::<String>());
        match self.team_send(&pid, from.as_deref(), &sid, &title, &format!("Feedback on your work for \"{}\":\n{comment}\n\nChange it, check it again, and report what you changed.", item.title), None, cx) {
            Ok(t) => { if let Some(x) = self.saved.projects.iter_mut().find(|p| p.id == pid).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.parent = item.task.clone(); } self.inbox_state(iid, "sent back", cx); self.flash("Sent back as a new task", cx); Ok(t.id) }
            Err(e) => { self.flash(&e, cx); Err(e) }
        }
    }
    /// Pull requests opened from the Inbox: their CI, and whether they were merged or closed (`gh pr view`, every 2 min,
    /// or now with `force`). A fix whose CI failed and whose own checks pass is pushed when the project fixes CI by itself.
    pub fn pr_watch(&mut self, force: bool, cx: &mut Context<Self>) {
        self.pr_autopush(cx);
        let now = crate::core::team::now();
        if !force && now.saturating_sub(self.auto.pr_seen) < 120_000 { return }
        if std::env::var("TERN_NO_ENGINE").is_ok() { return }
        let mut urls: Vec<(String, String)> = vec![];
        for p in &self.saved.projects { if crate::core::remote::is_remote(&p.root) { continue } for i in &p.inbox { if let Some(u) = &i.pr { if i.state != "dismissed" && !matches!(i.pr_ci.as_str(), "merged" | "closed") && !urls.iter().any(|x| &x.0 == u) { urls.push((u.clone(), p.root.clone())); } } } }
        if urls.is_empty() || !self.agents.busy.insert("pr-watch".into()) { return }
        self.auto.pr_seen = now;
        // (0.9.8) GitHub's API with your GitHub sign-in (no `gh`); not signed in: Settings → Tools says so
        let Some(tok) = crate::core::github::token() else { self.agents.busy.remove("pr-watch"); return };
        cx.spawn(async move |w, cx| {
            let got = cx.background_executor().spawn(async move {
                urls.into_iter().filter_map(|(u, _root)| {
                    let v = crate::core::github::pr_rollup(&tok, &u).ok()?;
                    let (ci, note) = crate::core::team::pr_ci_of(&v); Some((u, ci, note))
                }).collect::<Vec<_>>()
            }).await;
            let _ = w.update(cx, |w, cx| { w.agents.busy.remove("pr-watch"); for (u, ci, note) in got { w.pr_apply(&u, &ci, &note, cx); } });
        }).detach();
    }
    /// What a pull request's CI now is: every item with it shows it; a new failure brings its latest item back to the
    /// Inbox (or goes back to be fixed, when the project fixes CI by itself); merged marks them done.
    pub fn pr_apply(&mut self, url: &str, ci: &str, note: &str, cx: &mut Context<Self>) {
        let Some(p) = self.saved.projects.iter().find(|p| p.inbox.iter().any(|i| i.pr.as_deref() == Some(url) && i.state != "dismissed")) else { return };
        let (pid, tries) = (p.id.clone(), p.ci_fix);
        let rounds = p.team.iter().filter(|t| t.ci.as_deref() == Some(url)).count() as u32;
        let Some(last) = p.inbox.iter().filter(|i| i.pr.as_deref() == Some(url) && i.state != "dismissed").max_by_key(|i| i.created).cloned() else { return };
        if last.pr_ci == ci && last.pr_note == note { return }
        let old = last.pr_ci.clone();
        if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == pid) { for i in q.inbox.iter_mut().filter(|i| i.pr.as_deref() == Some(url)) { i.pr_ci = ci.into(); i.pr_note = note.into(); if ci == "merged" && matches!(i.state.as_str(), "new" | "seen" | "pull request") { i.state = "merged".into(); } } }
        let name = last.title.split(" · ").last().unwrap_or(&last.title).chars().take(60).collect::<String>();
        let tell = |w: &mut Self, head: &str, body: &str, cx: &mut Context<Self>| { w.flash(&format!("{head}: {body}"), cx); if !w.window_active { crate::core::files::notify(head, body); } };
        match ci {
            "failing" if old != "failing" => {
                let alive = last.sid.as_ref().and_then(|s| self.sess(s)).is_some_and(|s| s.wt.as_ref().is_some_and(|w| !w.merged));
                // a fix of it is still on its way: its push brings the next result
                let fixing = self.saved.projects.iter().find(|q| q.id == pid).is_some_and(|q| q.team.iter().any(|t| t.ci.as_deref() == Some(url) && matches!(t.status.as_str(), "sent" | "working")));
                if fixing {}
                else if tries > 0 && rounds < tries && alive { self.inbox_fix_ci(&last.id, None, cx); tell(self, "CI failed", &format!("{name} ({note}): sent back to be fixed, try {} of {tries}", rounds + 1), cx); }
                else {
                    if let Some(x) = self.saved.projects.iter_mut().find(|q| q.id == pid).and_then(|q| q.inbox.iter_mut().find(|i| i.id == last.id)) { x.state = "new".into(); }
                    tell(self, "CI failed", &format!("{name} ({note}){}", if tries > 0 && rounds >= tries { format!(", still after {rounds} fix tries") } else { String::new() }), cx);
                }
            }
            "passing" if old == "running" || old == "failing" => tell(self, "CI passes", &name, cx),
            "merged" => tell(self, "Merged", &name, cx),
            "closed" => tell(self, "Pull request closed", &name, cx),
            _ => {}
        }
        self.persist(); self.redraw(VIEW, cx);
    }
    /// Fix CI: the failing checks' names and the end of their logs go back to the session that did it, as a new task
    /// (its report comes to the Inbox; "Push to pull request" sends the fix).
    pub fn inbox_fix_ci(&mut self, iid: &str, answer: Option<u64>, cx: &mut Context<Self>) {
        let reply = move |m: Result<String, String>| if let Some(a) = answer { crate::core::db::mcp::web_reply(a, m) };
        let Some((root, item)) = self.saved.projects.iter().find_map(|p| p.inbox.iter().find(|x| x.id == iid).map(|x| (p.root.clone(), x.clone()))) else { reply(Err("No such item".into())); return };
        let Some(url) = item.pr.clone() else { reply(Err("It has no pull request".into())); return };
        if item.sid.as_ref().and_then(|s| self.sess(s)).is_none() { reply(Err("The session that did it is closed: open the pull request to see what failed".into())); return }
        if !self.agents.busy.insert(format!("ci-{iid}")) { reply(Err("It is being sent back already".into())); return }
        let (iid, names) = (iid.to_string(), item.pr_note.clone());
        self.flash("Getting the failing CI logs…", cx);
        cx.spawn(async move |w, cx| {
            let u2 = url.clone();
            let logs = cx.background_executor().spawn(async move { ci_logs(&u2, &root) }).await;
            let _ = w.update(cx, |w, cx| { w.agents.busy.remove(&format!("ci-{iid}"));
                let comment = format!("CI fails on your pull request {url}{}.\n\n{logs}\n\nFix the cause in your worktree (not the check), run the failing check yourself if you can, and commit. Tern pushes your fix to the same pull request.", if names.is_empty() { String::new() } else { format!(" ({names})") });
                match w.inbox_send_back_task(&iid, &comment, cx) {
                    Ok(tid) => { for q in w.saved.projects.iter_mut() { if let Some(x) = q.team.iter_mut().find(|x| x.id == tid) { x.ci = Some(url.clone()); } } w.persist(); reply(Ok(format!("Sent back with the failing CI log as task {tid}; its report comes to the Inbox, then push it with op pr"))); }
                    Err(e) => reply(Err(e)),
                }
            });
        }).detach();
    }
    /// A CI fix whose report is in and whose checks passed: pushed to its pull request (when the project fixes CI by itself).
    fn pr_autopush(&mut self, cx: &mut Context<Self>) {
        let mut go: Vec<String> = vec![];
        for p in &self.saved.projects {
            if p.ci_fix == 0 || crate::core::remote::is_remote(&p.root) { continue }
            for i in &p.inbox {
                let Some(u) = &i.pr else { continue };
                let ci_task = i.task.as_ref().and_then(|t| p.team.iter().find(|x| &x.id == t)).is_some_and(|t| t.ci.as_deref() == Some(u.as_str()));
                let checked = i.checks.iter().all(|c| c.1) && (p.checks.is_empty() || !i.checks.is_empty() || i.files.is_empty());
                if ci_task && i.state == "new" && !i.failed && i.hold.is_none() && checked && !self.agents.checks_running.contains(&i.id) && !matches!(i.pr_ci.as_str(), "merged" | "closed") && !self.auto.pushed.contains(&i.id) { go.push(i.id.clone()); }
            }
        }
        for iid in go { self.auto.pushed.insert(iid.clone()); self.inbox_pr(&iid, cx); }
    }

    /// A second opinion: a new helper session (another model) reviews the work against what was asked; its answer is a new Inbox item.
    pub fn inbox_fresh_review(&mut self, iid: &str, cx: &mut Context<Self>) {
        let Some((pid, item)) = self.saved.projects.iter().find_map(|p| p.inbox.iter().find(|x| x.id == iid).map(|x| (p.id.clone(), x.clone()))) else { return };
        let worker_model = item.sid.as_ref().and_then(|s| self.session_model(s)).unwrap_or_default();
        let model = if crate::core::models::family(&worker_model) == Some("opus") { "sonnet" } else { "opus" };
        let Ok(sid) = self.team_new_session(&pid, &format!("Review · {}", item.title.chars().take(24).collect::<String>()), Some(model.into()), Some("high".into()), Some("plan".into()), false, cx) else { return };
        if let Some(x) = self.sess_mut(&sid) { x.role = Some("helper".into()); }
        let wt = item.sid.as_ref().and_then(|s| self.sess(s)).and_then(|s| s.wt.clone());
        let brief = format!("Review this finished work with fresh eyes. Read only; change nothing.\n\nWhat was asked:\n{}\n\nWhat the worker reported:\n{}\n\nFiles it changed: {}\n{}\nCheck it against what was asked: bugs, missing cases, broken behaviour, tests that do not test anything. Skip style. End with: a verdict (ready / needs changes), and a short list of the problems with file and line.",
            if item.asked.is_empty() { "(see the report)".into() } else { item.asked.chars().take(4000).collect::<String>() }, item.summary.chars().take(6000).collect::<String>(), if item.files.is_empty() { "(see git diff)".into() } else { item.files.join(", ") }, wt.map(|w| format!("Its work is in the worktree {} (branch {}); compare it with {}.\n", w.path, w.branch, w.base)).unwrap_or_default());
        let _ = self.team_send(&pid, None, &sid, &format!("Review: {}", item.title.chars().take(50).collect::<String>()), &brief, None, cx);
        self.flash("A fresh Claude is reviewing it", cx);
    }
}

/// "Ideas for me": Claude suggests automations from this project and the connectors it really has, and keeps them.
pub const IDEAS_FOR_ME: &str = "Suggest 3 to 5 automations that would really help me in this project. First look: how this project builds, tests and ships (its scripts, CI, git remote, issue tracker), what the team set up already (tern_agents), and which app connectors you actually have in this chat (your tools; name none you do not have). For each idea: a short title and the words to set it up (when, what, where the result goes). Keep each with tern_automate op save_idea, then show me the list (tern_open view agents) and ask which one to build first. Build nothing yet.";

impl Workspace {
    /// The user's ideas, then the project's shared ones.
    pub fn ideas_all(&self) -> Vec<crate::core::automation::Idea> {
        let mut v = self.saved.ideas.clone();
        if let Some(p) = self.project() { v.extend(crate::core::automation::project_ideas(&p.root)); }
        v
    }
    /// Keep an idea: with the user's settings, or `share` in the project's .tern/automation-ideas.json (for the team).
    /// The same title again replaces it.
    pub fn idea_save(&mut self, title: &str, words: &str, share: bool) -> Result<String, String> {
        let (title, words) = (title.trim().chars().take(80).collect::<String>(), words.trim().chars().take(2000).collect::<String>());
        if title.is_empty() || words.is_empty() { return Err("An idea needs a title and its words".into()) }
        let id = format!("idea{}", crate::core::store::uid());
        let idea = crate::core::automation::Idea { id: id.clone(), title: title.clone(), words, created: crate::core::team::now(), shared: share };
        if share {
            let root = self.project().map(|p| p.root.clone()).filter(|r| !crate::core::remote::is_remote(r)).ok_or("Shared ideas need a project on this device")?;
            let mut v = crate::core::automation::project_ideas(&root); v.retain(|x| !x.title.eq_ignore_ascii_case(&title)); v.push(idea);
            crate::core::automation::write_project_ideas(&root, &v)?;
        } else { self.saved.ideas.retain(|x| !x.title.eq_ignore_ascii_case(&title)); self.saved.ideas.push(idea); self.persist(); }
        Ok(id)
    }
    /// Remove an idea (by id or title), the user's or the project's.
    pub fn idea_delete(&mut self, id: &str) -> Result<(), String> {
        let hit = |x: &crate::core::automation::Idea| x.id == id || x.title.eq_ignore_ascii_case(id);
        if self.saved.ideas.iter().any(hit) { self.saved.ideas.retain(|x| !hit(x)); self.persist(); return Ok(()) }
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let mut v = crate::core::automation::project_ideas(&root);
        if !v.iter().any(hit) { return Err("No such idea".into()) }
        v.retain(|x| !hit(x)); crate::core::automation::write_project_ideas(&root, &v)
    }
}

/// The failing checks of a pull request, with the end of each GitHub Actions job's log (at most 3 jobs, 8000 characters).
fn ci_logs(url: &str, _root: &str) -> String {
    if std::env::var("TERN_NO_ENGINE").is_ok() { return "(no logs in tests)".into() }
    // (0.9.8) GitHub's API with your GitHub sign-in (no `gh`)
    match crate::core::github::token() { Some(t) => crate::core::github::pr_failing_logs(&t, url), None => "(Tern could not read its checks: sign in with GitHub in Settings → Tools, or look at the pull request on GitHub)".into() }
}
