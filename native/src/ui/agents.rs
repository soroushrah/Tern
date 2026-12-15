//! Agents (rail): the project's team of Claude sessions, the Inbox of finished work, and automations. Made to be read
//! at a glance: the left list says, in words, who is working on what, what needs you and what runs by itself; the
//! middle shows today's numbers, what needs you (answered right there), what runs now (each worker's current action,
//! each run's steps lighting up), then what finished; one click opens the details. Everything is set up by asking
//! Claude (the box at the top, "Edit with Claude"); nothing has to be configured by hand.
use crate::core::automation::{Automation, Run, Step, Trigger};
use crate::core::claude::Msg;
use crate::core::session::Status;
use crate::core::store::Session;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, Hsla, SharedString, Window};
use crate::ui::kit::px;

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Page { #[default] Overview, Inbox(Option<String>), Automation(String), Team(String), New,
    /// (0.8.2) a machine's automation (machine, id), the form, a machine's connectors
    Auto2(String, String), Form2, Conns(String),
    /// (0.8.1) a machine's variables
    Vars(String) }

#[derive(Default)]
pub struct AgentsState {
    pub page: Page,
    /// the box "What should happen by itself?" and the New automation box
    pub ask: Option<Entity<InputState>>,
    pub words: Option<Entity<InputState>>,
    /// a run picked in an automation's history (else its latest)
    pub sel_run: Option<String>,
    /// Send back: the comment box of an Inbox item
    pub comment: Option<(String, Entity<InputState>)>,
    /// an Inbox item with its other actions shown; "what was asked" shown; an automation asked about deleting
    pub more: Option<String>,
    pub asked: std::collections::HashSet<String>,
    pub confirm_delete: Option<String>,
    pub helpers_open: bool,
    /// (0.8.0) the New task box, the project it starts in (else the one shown), and "own worktree"
    pub task: Option<Entity<InputState>>,
    pub task_project: Option<String>,
    pub task_wt: bool,
    /// (0.8.0) a run of this Mac's engine to show once its session came in (Open on its row)
    pub open_after_sync: Option<String>,
    /// (0.8.2) each connected machine's automations, connectors and outbox; the form; a secret being typed; Try it's cards
    pub machines: std::collections::HashMap<String, crate::ui::agents2::Machine2>,
    pub form: Option<crate::ui::agents2::Form2>,
    pub secret_input: Option<Entity<InputState>>,
    pub tried: Option<Result<Vec<String>, String>>,
    /// (0.8.3) a run's trail shown (run id, its lines); each machine's limits
    pub trail: Option<(String, Vec<String>)>,
    /// (0.8.4) "Tell me while I am away": to whom, quiet hours
    pub notify_to: Option<Entity<InputState>>,
    pub notify_quiet: Option<Entity<InputState>>,
    pub limits: std::collections::HashMap<String, crate::core::remote::serverruns::Limits>,
    pub building: bool,
    /// the Inbox shows its done items too
    pub show_done: bool,
    /// Inbox items whose checks are running now
    pub checks_running: std::collections::HashSet<String>,
    /// the Inbox's keys (j/k, ↩, a, e, r, c) work while the Agents page has the focus
    pub focus: Option<gpui_kit::FocusHandle>,
    pub want_focus: bool,
    /// work going on that a second click must not start again (a merge, a pull request)
    pub busy: std::collections::HashSet<String>,
}

/// A run's six stages as marks, the current one named (Take, Plan, Work, Check, Review, Result).
fn stage_strip(t: &Theme, r: &crate::core::remote::serverruns::RunRec) -> gpui_kit::Div {
    let names = ["Take", "Plan", "Work", "Check", "Review", "Result"];
    let at = crate::core::remote::serverruns::STAGES.iter().position(|s| *s == r.stage).unwrap_or(0);
    let mut d = div().relative().child(probe(format!("ag-strip-{}", r.id))).flex().flex_wrap().items_center().gap(px(4.)).text_size(px(11.));
    for (i, n) in names.iter().enumerate() {
        let (c, w) = if i < at || r.status == "review" || r.status == "done" { (t.green, FontWeight::NORMAL) } else if i == at { (t.clay, FontWeight::SEMIBOLD) } else { (t.fa, FontWeight::NORMAL) };
        d = d.child(div().px(px(5.)).rounded(px(5.)).bg(c.opacity(0.12)).text_color(c).font_weight(w).child(n.to_string()));
    }
    d
}
/// "2 min ago"
pub fn ago(ms: u64) -> String {
    let s = crate::core::team::now().saturating_sub(ms) / 1000;
    match s { 0..=44 => "just now".into(), 45..=3599 => format!("{} min ago", (s + 30) / 60), 3600..=86_399 => format!("{} h ago", s / 3600), _ => format!("{} d ago", s / 86_400) }
}
fn took(ms: u64) -> String { let s = ms / 1000; if s < 60 { format!("{s}s") } else if s < 3600 { format!("{}m", s / 60) } else { format!("{}h {}m", s / 3600, (s % 3600) / 60) } }
fn run_color(t: &Theme, status: &str) -> Hsla { match status { "running" => t.clay, "waiting" => t.amber, "done" => t.green, "failed" => t.red, _ => t.fa } }
fn step_icon(t: &Theme, s: &str) -> AnyElement {
    match s {
        "running" => spin(12., t.clay).into_any_element(),
        "waiting" => pulse(t.amber).into_any_element(),
        "done" => icon("check", 12., t.green).into_any_element(),
        "failed" => icon("x", 12., t.red).into_any_element(),
        _ => div().size(px(10.)).rounded(px(5.)).border_1().border_color(t.bd2).flex_none().into_any_element(),
    }
}
/// Plain text from markdown (for one-line previews).
fn plain(s: &str) -> String { s.replace("**", "").replace('`', "").replace("__", "").lines().map(|l| l.trim_start_matches(['#', '-', '*', '>', ' '])).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" ") }
fn one_line(s: &str, n: usize) -> String { let p = plain(s); if p.chars().count() > n { format!("{}…", p.chars().take(n).collect::<String>()) } else { p } }

/// What a working session is doing now: its current step of the todo list, else its last tool call.
pub fn activity(s: &Session) -> Option<String> {
    if let Some(todos) = &s.convo.todos { let done = todos.iter().filter(|t| t.status == "completed").count(); if let Some(cur) = todos.iter().find(|t| t.status == "in_progress") { return Some(format!("{} ({}/{})", cur.active_form.clone().unwrap_or(cur.content.clone()), done, todos.len())) } }
    let start = s.convo.msgs.iter().rposition(|m| matches!(m, Msg::User { .. })).unwrap_or(0);
    s.convo.msgs[start..].iter().rev().find_map(|m| if let Msg::Tool(t) = m { Some(format!("{} {}", t.name.trim_start_matches("mcp__tern-db__"), t.summary).trim().chars().take(80).collect::<String>()) } else { None })
}
/// What a working session is doing now (its todo step or last tool), for Claude's tools.
pub fn activity_of(s: &Session) -> Option<String> { activity(s) }
/// A session's state in words: (word, colour, pulsing). `review`: its finished work waits in the Inbox.
fn state_of_r(t: &Theme, s: &Session, review: bool) -> (String, Hsla, bool) {
    if review && !matches!(s.convo.status, Status::Working | Status::Waiting | Status::Error) { return ("done · to review".into(), t.green, false) }
    state_of(t, s)
}
fn state_of(t: &Theme, s: &Session) -> (String, Hsla, bool) {
    match s.convo.status {
        Status::Working => (format!("working {}", took(crate::core::team::now().saturating_sub(s.convo.turn_t0.unwrap_or(crate::core::team::now())))), t.clay, true),
        Status::Waiting => ("needs you".into(), t.amber, true),
        Status::Error => ("stopped with an error".into(), t.red, false),
        _ => ("free".into(), t.fa, false),
    }
}

/// What Claude is told when the user asks for something in Agents: find the need, plan, build, test, show.
pub fn setup_prompt(need: &str) -> String {
    format!("I want something set up in Tern's Agents (a team of Claude sessions working together, a watcher, or an automation that runs by itself).\n\nWhat I need: {}\n\nHow you work (0.8.1): you do the setup yourself on the machine that does the work — install a CLI there if it is missing, add an MCP server, or use the service's API (tern_http). I may be on a tablet: never ask me to run a command, open a terminal or edit a file. For a token or a key: tern_vars op list first (reuse a name that fits), else op request (a form on my device; you never see the value) and refer to it as {{{{NAME}}}}. For a sign-in through a browser (gh, gcloud, an MCP server's login): tern_signin. Help me as my setup assistant: read Tern's manual first (tern_help topic \"agents\"), look at what is set up (tern_agents), then ask me only what is really missing (which app, when it should run, what should happen, where the result goes) with the questions card. Check which app connectors you have. Tell me the plan in plain words, short. When I agree, build it with Tern's tools (tern_automation, tern_new_session, tern_session_update, tern_project_checks), test an automation with op \"test\" (a test run: it decides for real but sends and changes nothing) and look at its run with tern_automation op \"get\", then turn it on (unless I said to keep it off) and show it to me (tern_open with view \"agents:automation:<its name>\", or \"agents:session:<title>\" for a team). End with one line on how to see it working and how to change it (ask you).",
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
    /// What needs the user (every project): sessions waiting for an answer, automations asking; and new Inbox items.
    pub fn agents_counts(&self) -> (usize, usize, usize) {
        let asking = |r: &Run| r.status == "waiting" && r.log.last().is_some_and(|l| l.starts_with("Asking you"));
        let run_sessions: Vec<&str> = self.saved.automations.iter().flat_map(|a| a.runs.iter().filter(|r| r.status == "running" || r.status == "waiting").filter_map(|r| r.session.as_deref())).collect();
        let working = self.saved.projects.iter().flat_map(|p| p.sessions.iter()).filter(|s| s.convo.status == Status::Working && !run_sessions.contains(&s.id.as_str())).count() + self.saved.automations.iter().flat_map(|a| a.runs.iter()).filter(|r| r.status == "running" || (r.status == "waiting" && !asking(r))).count();
        let needs = self.saved.projects.iter().flat_map(|p| p.sessions.iter()).filter(|s| s.convo.status == Status::Waiting).count() + self.saved.automations.iter().flat_map(|a| a.runs.iter()).filter(|r| asking(r)).count();
        let review = self.saved.projects.iter().flat_map(|p| p.inbox.iter()).filter(|i| (i.state == "new" || i.state == "seen") && i.kind != "ask").count();
        (working, needs, review)
    }
    /// Select a session: its page here, its chat on the right.
    pub fn agents_pick_session(&mut self, sid: &str, cx: &mut Context<Self>) {
        if let Some(pid) = self.proj_of(sid).map(|p| p.id.clone()) { if self.saved.active_id.as_deref() != Some(pid.as_str()) { self.switch_project(&pid); } }
        self.set_session(sid, cx); self.show_claude = true;
        self.agents.page = Page::Overview; cx.notify();
    }

    // ---------------------------------------------------------------- the left list
    pub fn agents_panel(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.agents.ask.is_none() { self.agents.ask = Some(cx.new(|cx| InputState::new(window, cx).placeholder("What should happen by itself? Ask Claude…"))); }
        let ask = self.agents.ask.clone().unwrap();
        let (working, needs, review) = self.agents_counts();
        let page = self.agents.page.clone();
        let paused = self.saved.automations_paused;
        let row = |id: String, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().min_h(px(30.)).px(px(8.)).py(px(3.)).flex().items_center().gap(px(8.)).rounded(px(7.)).text_size(px(13.)).when(on, |d| d.bg(t.sel)).when(!on, |d| d.hover(|s| s.bg(t.hover)));
        let head = |label: &str| div().px(px(8.)).pt(px(14.)).pb(px(2.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(label.to_string());
        let mut list = div().flex().flex_col().gap(px(1.));
        // (0.8.0) Runs: the one list of every session and run, by what it needs (the team, the Inbox and the Now page
        // are places in it)
        let runs_on = matches!(page, Page::Overview | Page::Inbox(_) | Page::Team(_));
        list = list.child(row("ag-overview".into(), runs_on).child(icon("spark", 14., t.clay)).child(div().flex_1().font_weight(FontWeight::MEDIUM).child("Runs"))
            .when(needs > 0, |d| d.child(div().px(px(6.)).rounded(px(8.)).bg(t.amber.opacity(0.2)).text_color(t.amber).text_size(px(11.)).child(format!("{needs} need you"))))
            .when(review > 0, |d| d.child(div().px(px(6.)).rounded(px(8.)).bg(t.clay.opacity(0.18)).text_color(t.clay).text_size(px(11.)).child(format!("{review} to review"))))
            .when(working > 0, |d| d.child(div().flex().items_center().gap(px(4.)).text_size(px(11.)).text_color(t.mu).child(pulse(t.clay)).child(format!("{working}"))))
            .on_click(cx.listener(|w, _, _, cx| { w.agents.page = Page::Overview; cx.notify(); })));
        // automations
        list = list.child(div().flex().items_center().pr(px(6.)).child(div().flex_1().child(head("AUTOMATIONS")))
            .when(!self.saved.automations.is_empty(), |d| d.child(div().id("ag-pause").relative().child(probe("ag-pause")).mt(px(12.)).cursor_pointer().text_size(px(11.)).text_color(if paused { t.amber } else { t.fa }).hover(|s| s.text_color(t.tx)).child(if paused { "Resume all" } else { "Pause all" })
                .on_click(cx.listener(|w, _, _, cx| { let p = !w.saved.automations_paused; w.auto_pause_all(p, cx); w.flash(if p { "Automations paused (also on the machines that run them)" } else { "Automations run again" }, cx); })))));
        for (i, a) in self.saved.automations.iter().enumerate() {
            let aid = a.id.clone(); let on = page == Page::Automation(aid.clone());
            let last = a.runs.first();
            let live = last.is_some_and(|r| r.status == "running" || r.status == "waiting");
            let checking = self.auto.checking.contains(&a.id) && matches!(a.trigger, Trigger::Watch { .. });
            let dot: AnyElement = if live { pulse(run_color(t, &last.unwrap().status)).into_any_element() } else if checking { spin(10., t.mu).into_any_element() } else if a.enabled && !paused { sdot(t.green).into_any_element() } else { sdot(t.bd2).into_any_element() };
            let sub = if live { last.map(|r| { let what = if r.at >= a.steps.len() { "Waiting for the report" } else { a.steps.get(r.at).map(|s| s.label()).unwrap_or("…") }; format!("{what} · {}", r.item.title.chars().take(40).collect::<String>()) }).unwrap_or_default() }
                else if checking { "Checking now…".into() }
                else if !a.enabled { "Off".into() } else if paused { "Paused".into() }
                else if let Some(e) = &a.last_error { format!("Check failed: {}", e.chars().take(40).collect::<String>()) }
                else { match (last, self.auto_next(a)) { (Some(r), Some(n)) => format!("{}{} {} · next {n}", if r.dry { "Test · " } else { "" }, match r.status.as_str() { "done" => "Done", "failed" => "Failed", "skipped" => "Nothing to do", "stopped" => "Stopped", _ => "" }, ago(r.started)), (None, Some(n)) => format!("Next {n}"), (Some(r), None) => format!("{}{} {}", if r.dry { "Test · " } else { "" }, match r.status.as_str() { "done" => "Done", "failed" => "Failed", "skipped" => "Nothing to do", "stopped" => "Stopped", s => s }, ago(r.started)), (None, None) => a.trigger.summary().chars().take(40).collect() } };
            let other = a.project.as_ref().filter(|r| self.project().is_none_or(|p| p.root.trim_end_matches('/') != r.trim_end_matches('/'))).and_then(|r| self.saved.projects.iter().find(|p| p.root.trim_end_matches('/') == r.trim_end_matches('/')).map(|p| p.name.clone()).or_else(|| r.rsplit('/').next().map(str::to_string)));
            let sub = match other { Some(n) => format!("{n} · {sub}"), None => sub };
            let bad = a.last_error.is_some() || (last.is_some_and(|r| r.status == "failed") && !live);
            list = list.child(row(format!("ag-a-{i}"), on).child(dot)
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(a.name.clone())).child(div().text_size(px(11.)).text_color(if bad { t.red } else { t.fa }).overflow_hidden().whitespace_nowrap().text_ellipsis().child(sub)))
                .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = Page::Automation(aid.clone()); w.agents.sel_run = None; w.agents.confirm_delete = None; cx.notify(); })));
        }
        // (0.8.0) with this Mac's engine, a new automation is made there (AUTOMATIONS ON THIS MAC below); the ones made
        // here before keep running here
        if self.engine_online().is_none() || page == Page::New { list = list.child(row("ag-new".into(), page == Page::New).text_color(t.mu).child(icon("plus", 13., t.mu)).child("New automation").on_click(cx.listener(|w, _, window, cx| {
            // (0.8.0) on this Mac's engine (started now the first time); the older kind made here only when it is off
            if !w.saved.settings.engine_off && std::env::var("TERN_NO_ENGINE").is_err() { w.engine_start_then(|w, id, window, cx| { w.agents2_tick(cx); w.agents2_form(&id, "auto", window, cx); w.agents.page = Page::Overview; cx.notify(); }, |w, why, _, cx| { w.flash(&why, cx); w.agents.page = Page::New; cx.notify(); }, window, cx); return }
            w.agents.page = Page::New; cx.notify(); }))); }
        // (0.8.2) automations and connectors of each machine that runs them
        for e in self.agents2_list(t, cx) { list = list.child(e); }
        island(t).w(px(self.saved.layout.db)).flex_none().min_h_0().overflow_hidden()
            .child(div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(14.)).border_b_1().border_color(t.bd).child(icon("spark", 15., t.clay)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Agents")))
            // the way to set anything up: ask Claude
            .child(div().flex_none().p(px(10.)).border_b_1().border_color(t.bd).flex().flex_col().gap(px(6.))
                .child(div().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, window, cx| { if e.keystroke.key == "enter" { let need = w.agents.ask.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); if need.trim().is_empty() { return } if let Some(i) = w.agents.ask.clone() { i.update(cx, |s, cx| s.set_value("", window, cx)); } w.agents_ask_claude(&need, cx); } })).child(div().flex().gap(px(6.)).child(div().flex_1().child(Input::new(&ask).small()))
                    // Ask (as Enter): by a tap too
                    .child(div().id("ag-ask-go").relative().child(probe("ag-ask-go")).cursor_pointer().px(px(10.)).h(px(26.)).flex().items_center().rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).child("Ask")
                        .on_click(cx.listener(|w, _, window, cx| { let need = w.agents.ask.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); if need.trim().is_empty() { return } if let Some(i) = w.agents.ask.clone() { i.update(cx, |s, cx| s.set_value("", window, cx)); } w.agents_ask_claude(&need, cx); })))))
                .child(div().text_size(px(11.)).text_color(t.fa).child("A watcher, a daily job, work from a tracker… Claude asks what it needs, plans it and sets it up.")))
            .child(div().id("ag-list").flex_1().min_h_0().overflow_y_scroll().p(px(6.)).child(list))
            .into_any_element()
    }

    // ---------------------------------------------------------------- the middle
    pub fn agents_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // (0.8.0) the Inbox and a session are places in the one list
        let body = match self.agents.page.clone() {
            Page::Overview | Page::Inbox(_) | Page::Team(_) => self.agents_overview(t, window, cx),
            Page::Automation(id) => self.agents_automation(t, &id, cx),
            Page::New => self.agents_new(t, window, cx),
            Page::Auto2(m, id) => self.agents2_auto_view(t, &m, &id, cx),
            Page::Form2 => self.agents2_form_view(t, cx),
            Page::Conns(m) => self.agents2_conns_view(t, &m, window, cx),
            Page::Vars(m) => self.vars_page(t, &m, window, cx),
        };
        let fh = self.agents.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        if std::mem::take(&mut self.agents.want_focus) { window.focus(&fh, cx); }
        let inbox = matches!(self.agents.page, Page::Inbox(_) | Page::Overview);
        island(t).flex_1().min_w_0().min_h_0().track_focus(&fh)
            .when(inbox, |d| d.on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, window, cx| { let m = &e.keystroke.modifiers; if m.platform || m.control || m.alt || w.agents.comment.is_some() { return } if w.inbox_key(&e.keystroke.key, window, cx) { cx.stop_propagation(); } }))
                .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, window, cx| { if w.agents.comment.is_none() { if let Some(f) = w.agents.focus.clone() { window.focus(&f, cx); } } })))
            .child(div().id("ag-page").flex_1().min_h_0().overflow_y_scroll().child(div().max_w(px(920.)).w_full().mx_auto().p(px(22.)).flex().flex_col().gap(px(18.)).child(body))).into_any_element()
    }
    fn section(&self, t: &Theme, title: &str, n: Option<usize>) -> gpui_kit::Div {
        div().flex().items_center().gap(px(8.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(title.to_uppercase()).when_some(n, |d, n| d.child(div().text_color(t.mu).child(n.to_string())))
    }
    fn card(&self, t: &Theme, id: String) -> gpui_kit::Stateful<gpui_kit::Div> {
        div().id(SharedString::from(id.clone())).relative().child(probe(id)).p(px(12.)).rounded(px(12.)).bg(t.island2).border_1().border_color(t.bd).flex().flex_col().gap(px(6.))
    }
    /// A run's steps as a row of small marks with the current one named (the live line).
    fn run_line(&self, t: &Theme, a: &Automation, r: &Run) -> gpui_kit::Div {
        let mut marks = div().flex().items_center().gap(px(4.));
        for (i, s) in r.steps.iter().enumerate() { marks = marks.child(step_icon(t, s)).when(i + 1 < r.steps.len(), |d| d.child(div().w(px(10.)).h(px(1.)).bg(t.bd2))); }
        let cur = a.steps.get(r.at).map(|s| s.label()).unwrap_or(if r.status == "waiting" { "the report" } else { "Finishing" });
        div().flex().items_center().gap(px(10.)).child(marks).child(div().text_size(px(12.)).text_color(run_color(t, &r.status)).child(match r.status.as_str() { "waiting" => format!("Waiting: {cur}"), "running" => cur.to_string(), s => s.to_string() }))
    }

    /// "this Mac", or the machine's name: where a project's sessions run.
    pub fn where_of(&self, p: &crate::core::store::Project) -> String { if crate::core::remote::is_remote(&p.root) { format!("{} · {}", p.name, self.machine_name(&p.root)) } else { format!("{} · this Mac", p.name) } }
    /// Agents → Runs (0.8.0): every session and run of every project in one list, by what it needs: Needs you (an
    /// answer, right on the row), Working, To review (finished work with Tern's proof and its actions), Done. A New
    /// task box on top starts work in any project, in the background.
    fn agents_overview(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(px(18.));
        if self.auto.day0 == 0 { self.auto.day0 = crate::ui::automations::local_now().1; }
        let day0 = self.auto.day0;
        // New task: what Claude should do, where, in its own worktree or not
        if self.agents.task.is_none() { self.agents.task = Some(cx.new(|cx| InputState::new(window, cx).placeholder("New task: what should Claude do?"))); }
        let task = self.agents.task.clone().unwrap();
        let projects: Vec<(String, String)> = self.saved.projects.iter().map(|p| (p.id.clone(), self.where_of(p))).collect();
        let pick = self.agents.task_project.clone().filter(|id| projects.iter().any(|x| &x.0 == id)).or_else(|| self.project().map(|p| p.id.clone())).unwrap_or_default();
        let pick_words = projects.iter().find(|x| x.0 == pick).map(|x| x.1.clone()).unwrap_or("no project".into());
        // (0.8.x) a server's run gets its own worktree unless switched off (Discard can then take its work away)
        let wt = self.task_wt_on(&pick);
        col = col.child(div().flex().flex_col().gap(px(6.))
            .child(div().flex().flex_wrap().items_center().gap(px(6.))
                .child(div().flex_1().min_w(px(220.)).on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, window, cx| { if e.keystroke.key == "enter" && !e.keystroke.modifiers.shift { w.agents_start_task(window, cx); } })).child(Input::new(&task)))
                // where: a tap moves to the next project (touch: no menu to aim at)
                .child(div().id("ag-task-where").relative().child(probe("ag-task-where")).cursor_pointer().h(px(30.)).px(px(10.)).max_w(px(240.)).flex().items_center().gap(px(6.)).rounded(px(8.)).bg(t.chip).text_size(px(12.5)).child(icon("folder", 12., t.mu)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(pick_words))
                    .on_click(cx.listener(move |w, _, _, cx| { let ids: Vec<String> = w.saved.projects.iter().map(|p| p.id.clone()).collect(); if ids.is_empty() { return } let cur = ids.iter().position(|x| *x == pick).unwrap_or(0); w.agents.task_project = Some(ids[(cur + 1) % ids.len()].clone()); cx.notify(); })))
                .child(div().id("ag-task-wt").relative().child(probe("ag-task-wt")).cursor_pointer().h(px(30.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(12.5)).when(wt, |d| d.bg(t.sel_soft).text_color(t.tx)).when(!wt, |d| d.bg(t.chip).text_color(t.mu)).child("Own worktree")
                    .on_click(cx.listener(|w, _, _, cx| { w.agents.task_wt = !w.agents.task_wt; cx.notify(); })))
                .child(primary(t).id("ag-task-go").relative().child(probe("ag-task-go")).child("Start").on_click(cx.listener(|w, _, window, cx| w.agents_start_task(window, cx)))))
            .child(div().text_size(px(11.5)).text_color(t.fa).child("It starts as a new session there and works in the background; on a server it goes on when you close the laptop. It shows below as it works, and under To review when it is done.")));
        // what needs you, answered right here
        let mut needs_el: Vec<AnyElement> = vec![];
        for p in &self.saved.projects { for s in p.sessions.iter().filter(|s| s.convo.status == Status::Waiting) {
            let (sid, pid) = (s.id.clone(), p.id.clone());
            let pending = s.convo.msgs.iter().rev().find(|m| matches!(m, Msg::Perm { state: crate::core::claude::PermState::Pending, .. } | Msg::Ask { state: crate::core::claude::AskState::Pending, .. } | Msg::Plan { state: crate::core::claude::PlanState::Pending, .. })).cloned();
            let (what, quick): (String, Option<(String, &str, &str)>) = match &pending {
                Some(Msg::Perm { id, tool, input, .. }) => (format!("May it use {}{}?", tool.trim_start_matches("mcp__tern-db__"), input["command"].as_str().or(input["file_path"].as_str()).map(|c| format!(": {}", c.chars().take(160).collect::<String>())).unwrap_or_default()), Some((id.clone(), "Allow", "allow"))),
                Some(Msg::Ask { questions, .. }) => (questions.first().map(|q| q.question.clone()).unwrap_or("A question".into()), None),
                Some(Msg::Plan { id, plan, .. }) => (format!("A plan to approve: {}", one_line(plan, 200)), Some((id.clone(), "Approve", "allowAlways"))),
                _ => ("Waiting for your answer".into(), None),
            };
            let (s1, s2, p2) = (sid.clone(), sid.clone(), pid.clone());
            needs_el.push(self.card(t, format!("ag-need-{}", s.id)).border_color(t.amber.opacity(0.6))
                .child(div().flex().items_center().gap(px(8.)).child(pulse(t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).child(s.title.clone())).child(div().text_size(px(12.)).text_color(t.fa).child(p.name.clone())))
                .child(div().text_size(px(13.)).child(what))
                // a single question with choices: answered with one click
                .when_some(match &pending { Some(Msg::Ask { id, questions, .. }) if questions.len() == 1 && !questions[0].multi_select && !questions[0].options.is_empty() => Some((id.clone(), questions[0].clone())), _ => None }, |d, (cid, q)| {
                    d.child(div().flex().flex_wrap().gap(px(6.)).children(q.options.iter().enumerate().map(|(k, o)| { let (sa, ca, qq, lab) = (s1.clone(), cid.clone(), q.question.clone(), o.label.clone());
                        ghost(t).id(SharedString::from(format!("ag-opt-{}-{k}", s.id))).relative().child(probe(format!("ag-opt-{}-{k}", s.id))).child(o.label.clone()).on_click(cx.listener(move |w, _, _, cx| { let mut m = std::collections::HashMap::new(); m.insert(qq.clone(), lab.clone()); w.answer_card(&sa, &ca, None, None, Some(m), cx); })) }))) })
                .child(div().flex().gap(px(8.))
                    .when_some(quick.clone(), |d, (cid, label, dec)| { let (sa, ca) = (s1.clone(), cid.clone()); d.child(primary(t).id(SharedString::from(format!("ag-quick-{}", s.id))).relative().child(probe(format!("ag-quick-{}", s.id))).child(label).on_click(cx.listener(move |w, _, _, cx| w.answer_card(&sa, &ca, Some(dec), None, None, cx)))) })
                    .when_some(quick.filter(|q| q.2 == "allow"), |d, (cid, _, _)| { let (sb, cb) = (s1.clone(), cid.clone()); d.child(ghost(t).id(SharedString::from(format!("ag-deny-{}", s.id))).child("Deny").on_click(cx.listener(move |w, _, _, cx| w.answer_card(&sb, &cb, Some("deny"), None, None, cx)))) })
                    .child(ghost(t).id(SharedString::from(format!("ag-need-open-{}", s.id))).relative().child(probe(format!("ag-need-open-{}", s.id))).child("Open").on_click(cx.listener(move |w, _, _, cx| { w.switch_project(&p2); w.agents_pick_session(&s2, cx); })))).into_any_element());
        } }
        for a in &self.saved.automations { for r in a.runs.iter().filter(|r| r.status == "waiting" && r.log.last().is_some_and(|l| l.starts_with("Asking you"))) {
            let (aid, rid, aid2, rid2) = (a.id.clone(), r.id.clone(), a.id.clone(), r.id.clone());
            needs_el.push(self.card(t, format!("ag-ask-{}", r.id)).border_color(t.amber.opacity(0.6)).child(div().flex().items_center().gap(px(8.)).child(pulse(t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).child(a.name.clone())).child(div().text_size(px(12.)).text_color(t.fa).child(r.item.title.clone())))
                .child(div().text_size(px(13.)).child(r.log.last().cloned().unwrap_or_default().trim_start_matches("Asking you: ").chars().take(600).collect::<String>()))
                .child(div().flex().gap(px(8.)).child(primary(t).id(SharedString::from(format!("ag-go-{}", r.id))).relative().child(probe(format!("ag-go-{}", r.id))).child("Go on").on_click(cx.listener(move |w, _, _, cx| w.auto_answer(&aid, &rid, true, cx))))
                    .child(ghost(t).id(SharedString::from(format!("ag-stop-{}", r.id))).child("Stop").on_click(cx.listener(move |w, _, _, cx| w.auto_answer(&aid2, &rid2, false, cx))))).into_any_element());
        } }
        needs_el.extend(self.agents2_needs(t, cx));
        needs_el.extend(self.vars_cards(t, None, window, cx));
        col = col.child(div().flex().flex_col().gap(px(8.)).child(self.section(t, "Needs you", Some(needs_el.len())))
            .when(needs_el.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child("Nothing waits for you.")))
            .children(needs_el));
        // what runs now
        let mut now: Vec<AnyElement> = vec![];
        for a in &self.saved.automations { for r in a.runs.iter().filter(|r| r.status == "running" || (r.status == "waiting" && !r.log.last().is_some_and(|l| l.starts_with("Asking you")))) {
            let aid = a.id.clone(); let rid = r.id.clone();
            now.push(self.card(t, format!("ag-run-{}", r.id)).cursor_pointer().hover(|s| s.border_color(t.bd2))
                .child(div().flex().items_center().gap(px(8.)).child(icon("spark", 13., t.clay)).child(div().font_weight(FontWeight::SEMIBOLD).child(a.name.clone())).when(r.dry, |d| d.child(div().px(px(5.)).rounded(px(5.)).bg(t.chip).text_size(px(10.)).text_color(t.mu).child("test"))).child(div().flex_1().min_w_0().text_size(px(12.)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.item.title.clone())).child(div().text_size(px(12.)).text_color(t.fa).child(took(crate::core::team::now().saturating_sub(r.started)))))
                .child(self.run_line(t, a, r))
                .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = Page::Automation(aid.clone()); w.agents.sel_run = Some(rid.clone()); cx.notify(); })).into_any_element());
        } }
        // every project's working sessions (an automation's own run is shown above, once)
        let run_sessions: Vec<String> = self.saved.automations.iter().flat_map(|a| a.runs.iter().filter(|r| r.status == "running" || r.status == "waiting").filter_map(|r| r.session.clone())).collect();
        for p in &self.saved.projects { for s in p.sessions.iter().filter(|s| s.convo.status == Status::Working && !run_sessions.contains(&s.id)) {
            let task = p.team.iter().rev().find(|x| x.to == s.id && x.status == "working").map(|x| x.title.clone());
            let doing = activity(s);
            let sid = s.id.clone(); let t0 = s.convo.turn_t0.unwrap_or(crate::core::team::now());
            // started by another session (it handed this one a task): said on the row
            let parent = p.team.iter().rev().find(|x| x.to == s.id).and_then(|x| p.sessions.iter().find(|y| y.id == x.from)).map(|y| y.title.clone());
            now.push(self.card(t, format!("ag-work-{}", s.id)).cursor_pointer().hover(|x| x.border_color(t.bd2))
                .child(div().flex().items_center().gap(px(8.)).child(pulse(t.clay)).child(div().font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis().child(s.title.clone())).child(div().flex_1().min_w_0().text_size(px(12.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(match parent { Some(x) => format!("{} · for {x}", self.where_of(p)), None => self.where_of(p) })).child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(format!("{} · ${:.2}", took(crate::core::team::now().saturating_sub(t0)), s.convo.cost))))
                .when_some(doing.or(task), |d, x| d.child(div().text_size(px(12.5)).text_color(t.clay).overflow_hidden().whitespace_nowrap().text_ellipsis().child(x)))
                .when_some(self.run_of(&s.id), |d, r| d.child(stage_strip(t, &r)))
                .on_click(cx.listener(move |w, _, _, cx| w.agents_pick_session(&sid, cx))).into_any_element());
        } }
        // Tern checking finished work (its report waits for it)
        for p in &self.saved.projects { for i in p.inbox.iter().filter(|i| self.agents.checks_running.contains(&i.id)) {
            let id = i.id.clone();
            now.push(self.card(t, format!("ag-chk-{}", i.id)).cursor_pointer().hover(|x| x.border_color(t.bd2))
                .child(div().flex().items_center().gap(px(8.)).child(spin(12., t.clay)).child(div().font_weight(FontWeight::SEMIBOLD).child("Tern is checking")).child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(i.title.clone())))
                .child(div().text_size(px(12.)).text_color(t.fa).child(format!("{}{}", p.checks.join(" · "), if i.hold.is_some() { " — its report goes out when they finish" } else { "" })))
                .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = Page::Inbox(Some(id.clone())); cx.notify(); })).into_any_element());
        } }
        // runs of the machines: checked or reviewed now (their session is quiet), and those waiting their turn
        let shown: Vec<String> = self.saved.projects.iter().flat_map(|p| p.sessions.iter().filter(|s| s.convo.status == Status::Working).map(|s| s.id.clone())).collect();
        for r in self.remote.runs.values().flatten().filter(|r| r.status == "working" && !shown.contains(&r.sid)) {
            let (mid, sid) = (self.remote.runs.iter().find(|(_, v)| v.iter().any(|x| x.id == r.id)).map(|x| x.0.clone()).unwrap_or_default(), r.sid.clone());
            now.push(self.card(t, format!("ag-run2-{}", r.id)).cursor_pointer().hover(|x| x.border_color(t.bd2))
                .child(div().flex().items_center().gap(px(8.)).child(spin(12., t.clay)).child(div().font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.title.clone())).child(div().flex_1().min_w_0().text_size(px(12.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("{} · {}", r.root.rsplit('/').next().unwrap_or(""), self.machine_name(&crate::core::remote::join(&mid, "/"))))).child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(format!("{} · ${:.2}", took(crate::core::team::now().saturating_sub(r.started)), r.cost))))
                .child(div().text_size(px(12.5)).text_color(t.clay).child(r.note.clone()))
                .child(stage_strip(t, r))
                .on_click(cx.listener(move |w, _, _, cx| { if !sid.is_empty() { w.agents_pick_session(&sid, cx); } })).into_any_element());
        }
        let queued: Vec<&crate::core::remote::serverruns::RunRec> = self.remote.runs.values().flatten().filter(|r| r.status == "queued").collect();
        if !queued.is_empty() { now.push(div().relative().child(probe("ag-queued")).px(px(12.)).text_size(px(12.5)).text_color(t.fa).child(format!("{} waiting their turn: {}", queued.len(), queued.iter().map(|r| r.title.clone()).take(4).collect::<Vec<_>>().join(" · "))).into_any_element()); }
        col = col.child(div().flex().flex_col().gap(px(8.)).child(self.section(t, "Working", Some(now.len())))
            .when(now.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child("Nothing is working now.")))
            .children(now));
        // finished work, every project: To review (until you act), then Done
        let sel = match &self.agents.page { Page::Inbox(s) => s.clone(), _ => None };
        let open = |i: &crate::core::team::InboxItem| (i.state == "new" || i.state == "seen") && i.kind != "ask";
        let runs_review = self.agents2_review(t, cx);
        let review_n: usize = self.saved.projects.iter().map(|p| p.inbox.iter().filter(|i| open(i)).count()).sum::<usize>() + runs_review.len();
        let mut review = div().flex().flex_col().gap(px(8.)).child(div().flex().flex_wrap().items_center().gap(px(10.)).child(div().flex_1().child(self.section(t, "To review", Some(review_n))))
            .when_some(self.project().cloned(), |d, p| d.child(div().flex().items_center().gap(px(8.)).text_size(px(12.)).text_color(t.fa)
                .child(if p.checks.is_empty() { format!("{}: no checks yet", p.name) } else { format!("{}: Tern runs {}", p.name, p.checks.join(" · ")) })
                .child(div().id("ag-checks").relative().child(probe("ag-checks")).cursor_pointer().text_color(t.clay).hover(|s| s.text_color(t.tx)).child(if p.checks.is_empty() { "Ask Claude to add checks".to_string() } else if p.checks_fix > 0 { format!("Change (fails go back to be fixed, up to {}×)", p.checks_fix) } else { "Change".to_string() })
                    .on_click(cx.listener(|w, _, _, cx| w.agents_ask_claude("Set the checks Tern runs on finished work in this project (look at how this project builds and tests, then use tern_project_checks).", cx)))))));
        if review_n == 0 { review = review.child(div().text_size(px(12.5)).text_color(t.fa).child("Nothing to review. Finished work shows here with the files it changed and the checks Tern ran.")); }
        review = review.children(runs_review);
        for p in self.saved.projects.clone() {
            let items: Vec<crate::core::team::InboxItem> = p.inbox.iter().filter(|i| open(i)).take(80).cloned().collect();
            if items.is_empty() { continue }
            review = review.child(self.inbox_rows(t, p, items, sel.clone(), cx));
        }
        col = col.child(review);
        let done: Vec<(crate::core::store::Project, Vec<crate::core::team::InboxItem>)> = self.saved.projects.iter().map(|p| (p.clone(), p.inbox.iter().filter(|i| !matches!(i.state.as_str(), "new" | "seen" | "dismissed") && i.kind != "ask").cloned().collect::<Vec<_>>())).filter(|x| !x.1.is_empty()).collect();
        let today = done.iter().map(|x| x.1.iter().filter(|i| i.created >= day0).count()).sum::<usize>();
        let all: usize = done.iter().map(|x| x.1.len()).sum();
        if all > 0 {
            let show = self.agents.show_done;
            let mut d = div().flex().flex_col().gap(px(8.)).child(div().flex().items_center().gap(px(10.)).child(self.section(t, "Done", None)).child(div().text_size(px(12.)).text_color(t.fa).child(format!("today {today}")))
                .child(div().id("ag-done").relative().child(probe("ag-done")).cursor_pointer().text_size(px(12.)).text_color(t.clay).hover(|s| s.text_color(t.tx)).child(if show { "Hide".to_string() } else { format!("Show ({all})") }).on_click(cx.listener(|w, _, _, cx| { w.agents.show_done = !w.agents.show_done; cx.notify(); }))));
            if show { for (p, items) in done { d = d.child(self.inbox_rows(t, p, items.into_iter().take(40).collect(), sel.clone(), cx)); } }
            col = col.child(d);
        }
        let here = self.project().map(|p| p.root.trim_end_matches('/').to_string()).unwrap_or_default();
        let pname = |a: &Automation| a.project.as_ref().filter(|r| r.trim_end_matches('/') != here).map(|r| self.saved.projects.iter().find(|p| p.root.trim_end_matches('/') == r.trim_end_matches('/')).map(|p| p.name.clone()).unwrap_or_else(|| r.rsplit('/').next().unwrap_or("").to_string()));
        let coming: Vec<(String, String, String)> = self.saved.automations.iter().filter(|a| matches!(a.trigger, Trigger::Schedule { .. })).filter_map(|a| self.auto_next(a).map(|n| (a.id.clone(), match pname(a) { Some(p) => format!("{} · {p}", a.name), None => a.name.clone() }, n))).collect();
        let watching: Vec<String> = if self.saved.automations_paused { vec![] } else { self.saved.automations.iter().filter(|a| a.enabled && matches!(a.trigger, Trigger::Watch { .. } | Trigger::Webhook { .. } | Trigger::Files { .. } | Trigger::SessionDone { .. })).map(|a| a.name.clone()).collect() };
        if !coming.is_empty() || !watching.is_empty() {
            col = col.child(div().flex().flex_col().gap(px(4.)).child(self.section(t, "Coming up", Some(coming.len())))
                .when(!watching.is_empty(), |d| d.child(div().px(px(10.)).py(px(3.)).flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.mu).child(sdot(t.green)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Watching: {}", watching.join(", "))))))
                .children(coming.into_iter().map(|(id, name, next)| { let i2 = id.clone(); div().id(SharedString::from(format!("ag-next-{id}"))).cursor_pointer().px(px(10.)).py(px(5.)).rounded(px(8.)).hover(|s| s.bg(t.hover)).flex().items_center().gap(px(8.)).text_size(px(12.5))
                    .child(sdot(t.green)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name)).child(div().text_color(t.fa).child(next))
                    .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = Page::Automation(i2.clone()); cx.notify(); })) })));
        }
        col.into_any_element()
    }
    /// (0.8.1) While Agents is shown: each connected machine that runs runs says what they are doing.
    pub fn agents_runs_tick(&mut self, cx: &mut Context<Self>) {
        if self.center != Center::Agents { return }
        self.agents2_tick(cx);
        let ids: Vec<String> = self.remote.states.iter().filter(|(_, s)| s.online()).map(|(i, _)| i.clone()).filter(|i| crate::core::remote::link(i).ok().is_some_and(|l| l.has("agents2"))).collect();
        for id in ids {
            cx.spawn(async move |w, cx| {
                let i2 = id.clone();
                let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&i2, "/"), "agents_list", serde_json::json!({})) }).await;
                if let Ok(v) = r { let runs: Vec<crate::core::remote::serverruns::RunRec> = serde_json::from_value(v["runs"].clone()).unwrap_or_default(); let _ = w.update(cx, |w, cx| { w.remote.runs.insert(id, runs); cx.notify(); }); }
            }).detach();
        }
    }
    /// The run a session of a remote project belongs to (its stage strip on the row).
    fn run_of(&self, sid: &str) -> Option<crate::core::remote::serverruns::RunRec> { self.remote.runs.values().flatten().find(|r| r.sid == sid || r.reviewer == sid).cloned() }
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
            Ok(sid) => { inp.update(cx, |s, cx| s.set_value("", window, cx)); self.send(text, Some(sid), vec![], cx); self.flash(&format!("Started \"{title}\": it shows under Working"), cx); }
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
                        let there = if engine { "on this Mac (it goes on when Tern is closed)" } else { "on the server" };
                        w.flash(&format!("Started \"{title}\" {there}: it is planned, worked on, checked and reviewed; it shows under Working"), cx);
                        // its session shows in the project at once
                        if engine { w.remote.synced.remove(&root); w.remote_sessions_sync(&root, cx); }
                    }
                    Err(e) => w.flash(&e, cx),
                }
                w.agents_runs_tick(cx);
            });
        }).detach();
    }
    fn agents_automation(&mut self, t: &Theme, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(a) = self.saved.automations.iter().find(|a| a.id == id).cloned() else { return div().text_color(t.mu).child("This automation is gone").into_any_element() };
        let run = self.agents.sel_run.as_ref().and_then(|r| a.runs.iter().find(|x| &x.id == r)).or(a.runs.first()).cloned();
        let (i1, i2, i3, i4, i5, i6) = (a.id.clone(), a.id.clone(), a.id.clone(), a.id.clone(), a.id.clone(), a.id.clone());
        let btn = |idn: &str| ghost(t).id(SharedString::from(idn.to_string())).relative().child(probe(idn.to_string())).h(px(28.)).flex().items_center().gap(px(6.)).text_size(px(12.5));
        let on = a.enabled;
        // a standard switch
        let switch = div().id("au-toggle").relative().child(probe("au-toggle")).cursor_pointer().flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.mu)
            .child(div().w(px(32.)).h(px(18.)).rounded(px(9.)).bg(if on { t.green } else { t.bd2 }).flex().items_center().when(on, |d| d.justify_end()).px(px(2.)).child(div().size(px(14.)).rounded(px(7.)).bg(gpui_kit::white())))
            .child(if on { "On" } else { "Off" })
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if on { "Runs by itself while Tern is open: click to turn off" } else { "Click to turn it on" }).build(window, cx))
            .on_click(cx.listener(move |w, _, _, cx| { let on = !w.saved.automations.iter().find(|x| x.id == i1).is_some_and(|x| x.enabled); w.auto_set_on(&i1, on, cx); }));
        let health = {
            let checking = self.auto.checking.contains(&a.id) && matches!(a.trigger, Trigger::Watch { .. });
            let mut parts: Vec<String> = vec![];
            if checking { parts.push("Checking now…".into()); }
            else if let Some(e) = &a.last_error { parts.push(format!("Last check failed: {}", e.chars().take(200).collect::<String>())); }
            else if let (Some((found, new)), true) = (a.last_found, matches!(a.trigger, Trigger::Watch { .. }) && a.last_check > 0) { parts.push(format!("Checked {} · {found} found, {new} new", ago(a.last_check))); }
            if let Some(n) = self.auto_next(&a) { parts.push(format!("next {n}")); }
            if self.saved.automations_paused { parts.push("all automations are paused".into()); }
            if a.cost > 0.0 { parts.push(format!("its Claude calls cost ${:.2}", a.cost)); }
            parts.join(" · ")
        };
        let confirm = self.agents.confirm_delete.as_deref() == Some(a.id.as_str());
        let head = div().flex().flex_col().gap(px(8.))
            .child(div().flex().flex_wrap().items_center().gap(px(10.))
                .child(div().flex_1().min_w(px(200.)).text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(a.name.clone()))
                .child(switch)
                .child(btn("au-run").child(icon("play", 11., t.mu)).child("Run now").on_click(cx.listener(move |w, _, _, cx| { let n = crate::core::team::now(); if let Some(r) = w.auto_start(&i2, crate::core::automation::Item { id: format!("manual-{n}"), title: "Run now".into(), ..Default::default() }, false, cx) { w.agents.sel_run = Some(r); } cx.notify(); })))
                .when(matches!(a.trigger, Trigger::Watch { .. }), |d| { let ic = a.id.clone(); d.child(btn("au-check").child("Check now").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Check the app once now and show what it finds (no runs start)").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| w.auto_check_now(&ic, cx)))) })
                .child(btn("au-test").child("Test").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("A test run: it decides for real, but sends, starts and changes nothing; each step says what it would have done").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| { let n = crate::core::team::now(); if let Some(r) = w.auto_start(&i5, crate::core::automation::Item { id: format!("test-{n}"), title: "Test run".into(), text: "A sample item for a test run".into(), ..Default::default() }, true, cx) { w.agents.sel_run = Some(r); } cx.notify(); })))
                .child({ let i7 = a.id.clone(); btn("au-keep").child("Save as idea").on_click(cx.listener(move |w, _, _, cx| { let x = w.saved.automations.iter().find(|x| x.id == i7).cloned(); if let Some(x) = x { let words = if x.describe.trim().is_empty() { x.name.clone() } else { x.describe.clone() }; match w.idea_save(&x.name, &words, false) { Ok(_) => w.flash("Kept under My ideas (New automation)", cx), Err(e) => w.flash(&e, cx) } } })) })
                .child(btn("au-edit").child(icon("spark", 11., t.clay)).child("Edit with Claude").on_click(cx.listener(move |w, _, _, cx| { let x = w.saved.automations.iter().find(|x| x.id == i3).cloned(); if let Some(x) = x { w.agents_ask_claude(&format!("Change my automation \"{}\" (id {}): (ask me what to change)", x.name, x.id), cx); } })))
                .child(div().id("au-del").relative().child(probe("au-del")).cursor_pointer().h(px(28.)).px(px(8.)).flex().items_center().rounded(px(8.)).text_size(px(12.5)).text_color(t.fa).hover(|s| s.bg(t.hover).text_color(t.red)).child("Delete…")
                    .on_click(cx.listener(move |w, _, _, cx| { w.agents.confirm_delete = Some(i4.clone()); cx.notify(); }))))
            .when(confirm, |d| d.child(div().p(px(10.)).rounded(px(10.)).border_1().border_color(t.red.opacity(0.5)).flex().flex_wrap().items_center().gap(px(10.)).child(div().flex_1().text_size(px(13.)).child(format!("Delete \"{}\" and its run history?", a.name)))
                .child(ghost(t).id("au-del-no").child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.agents.confirm_delete = None; cx.notify(); })))
                .child(div().id("au-del-yes").relative().child(probe("au-del-yes")).cursor_pointer().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).bg(t.red).text_color(gpui_kit::white()).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child("Delete").on_click(cx.listener(move |w, _, _, cx| { w.auto_delete(&i6, cx); w.agents.confirm_delete = None; w.agents.page = Page::Overview; w.flash("Automation deleted", cx); cx.notify(); })))))
            .when(!a.describe.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.fa).child(format!("“{}”", a.describe.trim()))))
            .when(!health.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(if a.last_error.is_some() { t.red } else { t.mu }).child(health)))
            // (0.9.5) what it would do for the person waits for their one Allow (only their own tap gives it)
            .when(!a.missing_consent().is_empty(), |d| { let (ia, miss) = (a.id.clone(), a.missing_consent());
                d.child(div().id("au-consent").relative().child(probe("au-consent")).p(px(12.)).rounded(px(10.)).border_1().border_color(t.clay.opacity(0.6)).flex().flex_col().gap(px(6.)).text_size(px(13.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Allow Tern to do these for you, every time this automation runs?"))
                    .children(miss.iter().map(|m| div().text_color(t.mu).child(format!("• {}", crate::core::automation::tool_words(m)))))
                    .child(div().text_size(px(12.)).text_color(t.fa).child("You are responsible for what it does with them. You can take this back by turning it off or editing it. This one Allow also answers Claude Code when a rule asks for a person each time."))
                    .child(div().flex().gap(px(8.)).child(div().id("au-allow").relative().child(probe("au-allow")).cursor_pointer().h(px(30.)).px(px(14.)).flex().items_center().rounded(px(8.)).bg(t.clay).text_color(t.on_clay).font_weight(FontWeight::SEMIBOLD).child("Allow and turn on")
                        .on_click(cx.listener(move |w, _, _, cx| w.auto_allow(&ia, cx))))))
            })
            .when_some(self.auto.peek.get(&a.id).cloned(), |d, pk| d.child(div().p(px(10.)).rounded(px(10.)).bg(t.island2).flex().flex_col().gap(px(4.)).text_size(px(12.5))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(match &pk { Ok(v) => format!("CHECK NOW FOUND {} ITEM{}", v.len(), if v.len() == 1 { "" } else { "S" }), Err(_) => "CHECK NOW FAILED".into() }))
                .children(match pk { Ok(v) => v.into_iter().take(10).map(|i| div().text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("{} · {}", i.title, if i.url.is_empty() { i.id } else { i.url }))).collect::<Vec<_>>(), Err(e) => vec![div().text_color(t.red).child(e)] })));
        // the flow: the trigger, then each step, lit by the run picked (its latest by default)
        let mut flow = div().flex().flex_col();
        let node = |n: usize, label: &str, text: String, state: &str, last: bool, extra: Option<AnyElement>| {
            div().flex().gap(px(12.))
                .child(div().w(px(26.)).flex_none().flex().flex_col().items_center().child(div().size(px(26.)).rounded(px(13.)).flex().items_center().justify_center().bg(t.island2).border_1().border_color(if state == "running" || state == "waiting" { run_color(t, state) } else { t.bd2 }).child(if state == "pending" || state.is_empty() { div().text_size(px(11.)).text_color(t.fa).child(if n == 0 { "▸".to_string() } else { n.to_string() }).into_any_element() } else { step_icon(t, state) }))
                    .when(!last, |d| d.child(div().w(px(2.)).flex_1().min_h(px(14.)).bg(if state == "done" { t.green.opacity(0.5) } else { t.bd }))))
                .child(div().flex_1().min_w_0().pb(px(14.)).flex().flex_col().gap(px(2.)).child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(label.to_uppercase())).child(div().text_size(px(13.)).child(text)).children(extra))
        };
        flow = flow.child(node(0, "When", a.trigger.summary(), if run.is_some() { "done" } else { "" }, a.steps.is_empty(), None));
        for (i, s) in a.steps.iter().enumerate() {
            let st = run.as_ref().and_then(|r| r.steps.get(i)).cloned().unwrap_or_default();
            let key = format!("flow-{}-{i}", a.id); let open = self.agents.asked.contains(&key);
            let long = s.full().chars().count() > 140;
            // what this step did in the selected run: one line; open, the whole of it, the words it used, and Run again from here
            let note = run.as_ref().and_then(|r| r.notes.get(i)).cloned().filter(|n| !n.trim().is_empty());
            let extra = run.as_ref().filter(|_| note.is_some() || open).map(|r| {
                let used = crate::core::automation::fill(&s.full(), &r.item, r.report.as_deref());
                let ended = !matches!(r.status.as_str(), "running" | "waiting");
                let (aid2, rid2) = (a.id.clone(), r.id.clone());
                div().flex().flex_col().gap(px(4.)).mt(px(2.))
                    .when_some(note.clone(), |d, n| d.child(div().text_size(px(12.)).font_family(crate::theme::MONO).text_color(if st == "failed" { t.red } else { t.mu }).child(if open { n.chars().take(4000).collect::<String>() } else { one_line(&n, 140) })))
                    // (0.9.5) refused by a rule outside Tern: the person does it with Claude, approving it themselves
                    .when(note.as_deref().is_some_and(|n| n.contains(crate::core::automation::REFUSED)), |d| { let u2 = used.clone();
                        d.child(div().id(SharedString::from(format!("au-withme-{i}"))).relative().child(probe(format!("au-withme-{i}"))).cursor_pointer().text_size(px(12.)).text_color(t.clay).child("Do it with me (you approve it in Claude)")
                            .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); let sid = w.new_session(cx); if let Some(x) = w.sess_mut(&sid) { x.mode = "default".into(); } w.show_claude = true; w.send(format!("Do this for me now. When a tool asks for my approval, I approve it myself in the card:\n\n{u2}"), Some(sid), vec![], cx); }))) })
                    .when(open && used != s.full(), |d| d.child(div().text_size(px(11.5)).text_color(t.fa).child(format!("In this run: {}", used.chars().take(1500).collect::<String>()))))
                    .when(open && ended, |d| d.child(div().id(SharedString::from(format!("au-again-{i}"))).relative().child(probe(format!("au-again-{i}"))).cursor_pointer().text_size(px(12.)).text_color(t.clay).hover(|s| s.text_color(t.tx)).child("Run again from here")
                        .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); match w.auto_rerun_from(&aid2, &rid2, i, cx) { Ok(_) => w.flash(&format!("Running again from step {}", i + 1), cx), Err(e) => w.flash(&e, cx) } }))))
                    .into_any_element()
            });
            let el = node(i + 1, s.label(), if open { s.full() } else { s.summary() }, &st, i + 1 == a.steps.len(), extra);
            let can_open = long || run.is_some();
            flow = flow.child(div().id(SharedString::from(key.clone())).relative().child(probe(key.clone())).when(can_open, |d| d.cursor_pointer().on_click(cx.listener(move |w, _, _, cx| { if !w.agents.asked.remove(&key) { w.agents.asked.insert(key.clone()); } cx.notify(); }))).child(el));
        }
        let lands = if a.steps.iter().any(|s| matches!(s, Step::Session { .. } | Step::Send { .. })) { "Then: its report goes to the Inbox (with the project's checks when it changed files)" } else if a.steps.iter().any(|s| matches!(s, Step::Act { .. })) { "Then: done (the Act step's answer is in the run)" } else { "Then: done (the run keeps its log)" };
        let proj = a.project.as_ref().map(|r| self.saved.projects.iter().find(|p| p.root.trim_end_matches('/') == r.trim_end_matches('/')).map(|p| p.name.clone()).unwrap_or_else(|| r.clone())).unwrap_or("the project shown".into());
        flow = flow.child(div().pl(px(38.)).text_size(px(12.)).text_color(t.fa).child(format!("{lands} · works in {proj}")));
        // (0.9.7) "If it fails": done once when a run fails (only shown when the automation has it)
        if !a.on_fail.is_empty() {
            flow = flow.child(div().id("au-onfail").relative().child(probe("au-onfail")).mt(px(8.)).ml(px(38.)).p(px(10.)).rounded(px(10.)).border_1().border_color(t.red.opacity(0.4)).flex().flex_col().gap(px(4.)).text_size(px(12.5))
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("IF IT FAILS"))
                .children(a.on_fail.iter().map(|s| div().child(format!("{}: {}", s.label(), s.summary())))));
        }
        let runs = div().w(px(250.)).flex_grow(1.).flex_shrink_0().flex().flex_col().gap(px(4.)).child(self.section(t, "Runs", Some(a.runs.len())))
            .when(a.runs.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child(if a.enabled { "Waiting for its trigger. Test runs it safely now." } else { "Turn it on, or Test it first" })))
            .children(a.runs.iter().take(30).map(|r| { let (rid, on) = (r.id.clone(), run.as_ref().is_some_and(|x| x.id == r.id));
                div().id(SharedString::from(format!("au-r-{}", r.id))).cursor_pointer().px(px(8.)).py(px(6.)).rounded(px(8.)).flex().items_center().gap(px(8.)).when(on, |d| d.bg(t.sel)).when(!on, |d| d.hover(|s| s.bg(t.hover)))
                    .child(if r.status == "running" || r.status == "waiting" { pulse(run_color(t, &r.status)).into_any_element() } else { sdot(run_color(t, &r.status)).into_any_element() })
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(12.5)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("{}{}", if r.dry { "Test · " } else { "" }, if r.item.title.is_empty() { "Run".to_string() } else { r.item.title.clone() }))).child(div().text_size(px(11.)).text_color(t.fa).child(format!("{} · {}{}", match r.status.as_str() { "skipped" => "nothing to do", s => s }, ago(r.started), if r.cost > 0.0 { format!(" · ${:.3}", r.cost) } else { String::new() }))))
                    .on_click(cx.listener(move |w, _, _, cx| { w.agents.sel_run = Some(rid.clone()); cx.notify(); })) }));
        let detail = run.clone().map(|r| { let (aid, rid, sid) = (a.id.clone(), r.id.clone(), r.session.clone());
            div().flex().flex_col().gap(px(6.)).child(self.section(t, if r.dry { "This test run" } else { "This run" }, None))
                .when(!r.item.text.is_empty() || !r.item.url.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child(format!("{}{}", r.item.url, if r.item.text.is_empty() { String::new() } else { format!("\n{}", r.item.text.chars().take(500).collect::<String>()) }))))
                .children(r.log.iter().rev().take(10).rev().map(|l| div().text_size(px(12.5)).font_family(crate::theme::MONO).text_color(t.mu).child(l.chars().take(800).collect::<String>())))
                .when_some(r.report.clone(), |d, rep| d.child(div().p(px(10.)).rounded(px(8.)).bg(t.island2).child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("au-md-{}", r.id))), &rep.chars().take(6000).collect::<String>(), t, 13., cx))))
                .child(div().flex().flex_wrap().gap(px(8.))
                    .when(r.status != "running" && r.status != "waiting" && !r.dry, |d| { let (a2, item) = (a.id.clone(), r.item.clone()); d.child(ghost(t).id("au-again").relative().child(probe("au-again")).child("Run again with this item").on_click(cx.listener(move |w, _, _, cx| { if let Some(n) = w.auto_start(&a2, item.clone(), false, cx) { w.agents.sel_run = Some(n); } cx.notify(); }))) })
                    .when_some(sid, |d, sid| d.child(ghost(t).id("au-open-s").child("Open its session").on_click(cx.listener(move |w, _, _, cx| w.agents_pick_session(&sid, cx)))))
                    .when(r.status == "running" || r.status == "waiting", |d| d.child(ghost(t).id("au-stop").child("Stop this run").on_click(cx.listener(move |w, _, _, cx| w.auto_stop(&aid, &rid, cx)))))) });
        div().flex().flex_col().gap(px(18.)).child(head)
            .child(div().flex().flex_wrap().gap(px(22.)).items_start().child(div().flex_1().min_w(px(300.)).flex().flex_col().gap(px(8.)).child(self.section(t, "Flow", None)).child(flow)).child(runs))
            .children(detail).into_any_element()
    }

    fn agents_new(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.agents.words.is_none() { self.agents.words = Some(cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Every night at 2:00 run the tests 5 times; when one fails only sometimes, a session finds why and fixes it"))); }
        let words = self.agents.words.clone().unwrap();
        let mine = self.ideas_all();
        let go = cx.listener(|w, _, _, cx| { let s = w.agents.words.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); w.agents_ask_claude(&s, cx); });
        div().flex().flex_col().gap(px(16.))
            .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("New automation"))
            .child(div().text_size(px(13.)).text_color(t.mu).child("Say in your words what should happen and when. Claude asks what is missing, uses the app connectors you have (your chat, issue tracker, email…, or none), builds it, tests it and shows it here."))
            .child(div().on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" && e.keystroke.modifiers.platform { let s = w.agents.words.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); w.agents_ask_claude(&s, cx); } })).child(Input::new(&words)))
            .child(div().flex().items_center().gap(px(8.)).child(primary(t).id("au-build").relative().child(probe("au-build")).flex().items_center().gap(px(6.)).child(icon("spark", 12., t.on_clay)).child("Ask Claude to set it up").on_click(go)).child(div().text_size(px(12.)).text_color(t.fa).child("⌘↩")))
            .child(div().flex().items_center().gap(px(10.)).child(div().flex_1().child(self.section(t, "Ideas for me", None)))
                .child(ghost(t).id("au-ideas-me").relative().child(probe("au-ideas-me")).flex().items_center().gap(px(6.)).child(icon("spark", 11., t.clay)).child("Ask Claude for ideas").on_click(cx.listener(|w, _, _, cx| w.agents_ask_claude(IDEAS_FOR_ME, cx)))))
            .child(div().text_size(px(12.5)).text_color(t.fa).child("Claude looks at this project and the app connectors you have, and keeps 3–5 ideas that fit you under My ideas. Click an idea to put it in the box; change it, then ask Claude."))
            .when(!mine.is_empty(), |d| d.child(self.section(t, "My ideas", Some(mine.len())))
                .children(mine.into_iter().enumerate().map(|(i, idea)| { let (w2, iid) = (idea.words.clone(), idea.id.clone());
                    self.card(t, format!("au-my-{i}")).cursor_pointer().hover(|s| s.border_color(t.bd2))
                        .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(idea.title.clone()))
                            .when(idea.shared, |d| d.child(div().flex_none().text_size(px(11.)).px(px(6.)).rounded(px(6.)).bg(t.chip).text_color(t.mu).child("shared in the project")))
                            .child(div().id(SharedString::from(format!("au-my-x-{i}"))).relative().child(probe(format!("au-my-x-{i}"))).flex_none().p(px(3.)).rounded(px(5.)).hover(|s| s.bg(t.bd2)).child(icon("x", 11., t.fa))
                                .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); let _ = w.idea_delete(&iid); cx.notify(); }))))
                        .child(div().text_size(px(12.5)).text_color(t.mu).child(idea.words.clone()))
                        .on_click(cx.listener(move |w, _, window, cx| { if let Some(i) = w.agents.words.clone() { let v = w2.clone(); i.update(cx, |s, cx| s.set_value(v, window, cx)); } cx.notify(); })).into_any_element() })))
            .child(self.section(t, "Ideas", None))
            .children(crate::core::automation::templates().into_iter().enumerate().map(|(i, (title, w))| { let w2 = w.to_string();
                self.card(t, format!("au-tpl-{i}")).cursor_pointer().hover(|s| s.border_color(t.bd2)).child(div().font_weight(FontWeight::MEDIUM).child(title.to_string())).child(div().text_size(px(12.5)).text_color(t.mu).child(w.to_string()))
                    .on_click(cx.listener(move |w, _, window, cx| { if let Some(i) = w.agents.words.clone() { let v = w2.clone(); i.update(cx, |s, cx| s.set_value(v, window, cx)); } cx.notify(); })).into_any_element() }))
            .into_any_element()
    }

    fn agents_session(&mut self, t: &Theme, sid: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = self.sess(sid).cloned() else { return div().text_color(t.mu).child("This session is closed").into_any_element() };
        let Some(p) = self.proj_of(sid).cloned() else { return div().into_any_element() };
        let (s1, s2, s3) = (sid.to_string(), sid.to_string(), sid.to_string());
        let mgr = s.role.as_deref() == Some("manager");
        let (word, col, _) = state_of(t, &s);
        let tasks: Vec<crate::core::team::TeamTask> = p.team.iter().rev().filter(|x| x.to == sid || x.from == sid).take(30).cloned().collect();
        let busy = s.convo.status == Status::Working;
        div().flex().flex_col().gap(px(16.))
            .child(div().flex().flex_wrap().items_center().gap(px(10.))
                .child(div().flex_1().min_w(px(200.)).flex().flex_col().gap(px(2.)).child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(s.title.clone()))
                    .child(div().flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.mu).child(sdot(col)).child(div().text_color(col).child(word)).child(format!("· {}{} · ${:.2}{}", s.model_pref.clone().or(s.convo.model.clone()).unwrap_or("default model".into()), s.effort.as_ref().map(|e| format!(" · {e} effort")).unwrap_or_default(), s.convo.cost, s.wt.as_ref().map(|w| format!(" · worktree {}", w.branch)).unwrap_or_default()))))
                .child(div().id("ag-role").relative().child(probe("ag-role")).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(if mgr { t.blue.opacity(0.15) } else { t.chip }).text_color(if mgr { t.blue } else { t.mu }).text_size(px(12.5)).child(if mgr { "Manager" } else { "Make manager" })
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("The manager hands the others tasks and gets their reports").build(window, cx))
                    .on_click(cx.listener(move |w, _, _, cx| { let pid = w.proj_of(&s1).map(|p| p.id.clone()); let on = w.sess(&s1).is_some_and(|s| s.role.as_deref() == Some("manager"));
                        if let Some(pid) = pid { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { for x in p.sessions.iter_mut() { if x.id == s1 { x.role = if on { None } else { Some("manager".into()) }; } else if !on && x.role.as_deref() == Some("manager") { x.role = None; } } } }
                        w.persist(); cx.notify(); })))
                .when(busy, |d| d.child(ghost(t).id("ag-stop-s").relative().child(probe("ag-stop-s")).child("Stop").on_click(cx.listener(move |w, _, _, cx| w.stop(&s2, cx))))))
            .when_some(if busy { activity(&s) } else { None }, |d, a| d.child(div().text_size(px(13.)).text_color(t.clay).child(format!("Now: {a}"))))
            .when(mgr, |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child("Tell it what you need in its chat (on the right); it hands tasks to the others and their reports come back to it by themselves.")))
            .child(self.section(t, "Tasks", Some(tasks.len())))
            .when(tasks.is_empty(), |d| d.child(div().text_size(px(13.)).text_color(t.fa).child(if mgr { "No tasks handed out yet." } else { "No tasks yet. A manager session hands them out, or an automation does." })))
            .children(tasks.into_iter().map(|x| { let incoming = x.to == s3; let other = if incoming { x.from.clone() } else { x.to.clone() }; let who = self.sess(&other).map(|o| o.title.clone()).unwrap_or(if incoming { "an automation".into() } else { "a session".into() });
                let col = match x.status.as_str() { "done" => t.green, "failed" => t.red, "working" => t.clay, _ => t.fa };
                let (rid, rid2) = (x.id.clone(), x.id.clone()); let shown = self.agents.asked.contains(&x.id);
                self.card(t, format!("ag-t-{}", x.id)).child(div().flex().items_center().gap(px(8.)).child(sdot(col)).child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(x.title.clone())))
                    .child(div().text_size(px(12.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("{} {who} · {} · {}", if incoming { "from" } else { "to" }, x.status, ago(x.created))))
                    .child(div().id(SharedString::from(format!("ag-ta-{}", x.id))).cursor_pointer().text_size(px(12.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child(if shown { "▾ What was asked" } else { "▸ What was asked" }).on_click(cx.listener(move |w, _, _, cx| { if !w.agents.asked.remove(&rid2) { w.agents.asked.insert(rid2.clone()); } cx.notify(); })))
                    .when(shown, |d| d.child(div().pl(px(10.)).border_l_2().border_color(t.bd2).text_size(px(12.5)).text_color(t.mu).child(x.brief.chars().take(3000).collect::<String>())))
                    .when_some(x.report.clone(), |d, r| d.child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("ag-tr-{rid}"))), &r.chars().take(3000).collect::<String>(), t, 12.5, cx))).into_any_element() }))
            .into_any_element()
    }

    /// Finished work of one project (its Inbox items): one row each, the open one with its proof and actions.
    fn inbox_rows(&mut self, t: &Theme, p: crate::core::store::Project, items: Vec<crate::core::team::InboxItem>, sel: Option<String>, cx: &mut Context<Self>) -> gpui_kit::Div {
        let open_id = sel.clone();
        let other = self.project().is_none_or(|x| x.id != p.id);
        let wher = self.where_of(&p);
        let mut col = div().flex().flex_col().gap(px(2.));
        for i in items {
            let open = open_id.as_deref() == Some(i.id.as_str());
            let id = i.id.clone();
            let bad = i.checks.iter().filter(|c| !c.1).count();
            let line = div().id(SharedString::from(format!("ag-ih-{}", i.id))).relative().child(probe(format!("ag-ih-{}", i.id))).cursor_pointer().px(px(10.)).py(px(8.)).rounded(px(8.)).flex().items_center().gap(px(8.)).when(open, |d| d.bg(t.sel)).when(!open, |d| d.hover(|s| s.bg(t.hover)))
                .child(match (i.kind.as_str(), i.failed) { ("ask", _) => pulse(t.amber).into_any_element(), (_, true) => icon("x", 12., t.red).into_any_element(), _ => icon("check", 12., t.green).into_any_element() })
                .child(div().flex_1().min_w_0().font_weight(if i.state == "new" { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).overflow_hidden().whitespace_nowrap().text_ellipsis().child(i.title.clone()))
                .child(div().flex_none().max_w(px(140.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(11.5)).text_color(t.fa).child(wher.clone()))
                .when(!i.files.is_empty(), |d| d.child(div().flex_none().text_size(px(11.5)).text_color(t.fa).child(format!("{} file{}", i.files.len(), if i.files.len() == 1 { "" } else { "s" }))))
                .when(!i.checks.is_empty(), |d| d.child(div().flex_none().text_size(px(11.5)).px(px(6.)).rounded(px(6.)).bg(if bad == 0 { t.green.opacity(0.15) } else { t.red.opacity(0.15) }).text_color(if bad == 0 { t.green } else { t.red }).child(if bad == 0 { "checks pass".to_string() } else { format!("{bad} check{} fail", if bad == 1 { "" } else { "s" }) })))
                .when(!i.pr_ci.is_empty() && !matches!(i.pr_ci.as_str(), "merged" | "closed"), |d| { let (c, l) = ci_look(&i.pr_ci, t); d.child(div().flex_none().text_size(px(11.5)).px(px(6.)).rounded(px(6.)).bg(c.opacity(0.15)).text_color(c).child(l)) })
                .when(i.state != "new" && i.state != "seen", |d| d.child(div().flex_none().text_size(px(11.5)).text_color(t.fa).child(i.state.clone())))
                .child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(ago(i.created)))
                .on_click(cx.listener(move |w, _, _, cx| {
                    // its project becomes the one shown (its actions work there, its chat beside it)
                    let pid = w.saved.projects.iter().find(|p| p.inbox.iter().any(|x| x.id == id)).map(|p| p.id.clone()).unwrap_or_default();
                    if w.project().is_none_or(|p| p.id != pid) { w.switch_project(&pid); }
                    if let Some(x) = w.saved.projects.iter_mut().find(|p| p.id == pid).and_then(|p| p.inbox.iter_mut().find(|x| x.id == id)) { if x.state == "new" { x.state = "seen".into(); } }
                    let again = w.agents.page == Page::Inbox(Some(id.clone())); w.agents.page = Page::Inbox(if again { None } else { Some(id.clone()) }); w.agents.more = None; cx.notify(); }));
            col = col.child(line);
            if !open || other { continue }
            let (iid_a, iid_b, iid_c, iid_d, iid_e, iid_f) = (i.id.clone(), i.id.clone(), i.id.clone(), i.id.clone(), i.id.clone(), i.id.clone());
            let sess_wt = i.sid.as_ref().and_then(|s| self.sess(s)).and_then(|s| s.wt.clone());
            let has_wt = sess_wt.as_ref().is_some_and(|w| !w.merged);
            let more = self.agents.more.as_deref() == Some(i.id.as_str());
            let asked_open = self.agents.asked.contains(&i.id);
            let mut d = div().ml(px(20.)).mb(px(10.)).p(px(12.)).rounded(px(10.)).bg(t.island2).border_1().border_color(t.bd).flex().flex_col().gap(px(10.));
            if i.kind == "ask" {
                let (aid, rid) = (i.automation.clone().unwrap_or_default(), i.task.clone().unwrap_or_default()); let (aid2, rid2) = (aid.clone(), rid.clone());
                d = d.child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("ag-md-{}", i.id))), &i.summary.chars().take(4000).collect::<String>(), t, 13., cx))
                    .child(div().flex().gap(px(8.)).child(primary(t).id("ag-ask-go").relative().child(probe("ag-ask-go")).child("Go on").on_click(cx.listener(move |w, _, _, cx| w.auto_answer(&aid, &rid, true, cx))))
                        .child(ghost(t).id("ag-ask-stop").child("Stop").on_click(cx.listener(move |w, _, _, cx| w.auto_answer(&aid2, &rid2, false, cx)))));
                col = col.child(d); continue
            }
            let mut body = div().flex().flex_col().gap(px(10.));
            if !i.asked.is_empty() {
                body = body.child(div().id(SharedString::from(format!("ag-ia-{}", i.id))).cursor_pointer().text_size(px(12.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child(if asked_open { "▾ What was asked" } else { "▸ What was asked" }).on_click(cx.listener(move |w, _, _, cx| { if !w.agents.asked.remove(&iid_f) { w.agents.asked.insert(iid_f.clone()); } cx.notify(); })))
                    .when(asked_open, |x| x.child(div().pl(px(10.)).border_l_2().border_color(t.bd2).text_size(px(12.5)).text_color(t.mu).child(i.asked.chars().take(3000).collect::<String>())));
            }
            body = body.child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("ag-md-{}", i.id))), &i.summary.chars().take(6000).collect::<String>(), t, 13., cx));
            if !i.files.is_empty() {
                body = body.child(div().flex().flex_wrap().items_center().gap(px(6.)).text_size(px(12.)).child(div().text_color(t.fa).child("Changed:"))
                    .children(i.files.iter().take(20).enumerate().map(|(k, f)| { let f2 = f.clone(); let rel = f.strip_prefix(&format!("{}/", p.root)).unwrap_or(f).to_string();
                        div().id(SharedString::from(format!("ag-if-{}-{k}", i.id))).cursor_pointer().px(px(6.)).rounded(px(5.)).bg(t.chip).font_family(crate::theme::MONO).text_color(t.mu).hover(|s| s.text_color(t.tx)).child(rel)
                            .on_click(cx.listener(move |w, _, window, cx| w.open_file(&f2, window, cx))) })));
            }
            // proof Tern got itself, apart from what the agent says
            let running = self.agents.checks_running.contains(&i.id);
            let checks_el = (if running { let ic = i.id.clone(); div().flex().items_center().gap(px(6.)).text_size(px(12.)).text_color(t.mu).child(spin(11., t.mu)).child("Tern is running the checks…").child(div().id("ag-stopchecks").cursor_pointer().text_color(t.fa).hover(|s| s.text_color(t.tx)).child("Stop").on_click(move |_, _, _| crate::ui::team::stop_checks(&ic))).into_any_element() }
                else if i.checks.is_empty() { div().text_size(px(12.)).text_color(t.fa).child(if p.checks.is_empty() { "Not verified by Tern: this project has no checks (Ask Claude to add checks, above). Only the agent's own word above." } else if i.sid.is_none() { "Nothing for Tern to check: no session changed code for this item." } else { if i.files.is_empty() { "Not checked by Tern: this work changed no files." } else { "Tern's checks did not run for this item (the work failed, or it ran on another Mac). More… → Run the checks again." } }).into_any_element() }
                else { div().flex().flex_col().gap(px(4.)).child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("VERIFIED BY TERN"))
                    .children(i.checks.iter().map(|(cmd, ok, out)| div().flex().flex_col().gap(px(2.)).child(div().flex().items_center().gap(px(6.)).text_size(px(12.5)).child(if *ok { icon("check", 11., t.green) } else { icon("x", 11., t.red) }).child(div().font_family(crate::theme::MONO).child(cmd.clone()))).when(!*ok, |d| d.child(div().text_size(px(11.5)).font_family(crate::theme::MONO).text_color(t.mu).child(out.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n")))))).into_any_element() });
            let sid_back = i.sid.clone(); let sid_open = i.sid.clone(); let sid_merge = i.sid.clone();
            d = d.child(div().flex().flex_wrap().gap(px(8.))
                    .child(primary(t).id("ag-show").relative().child(probe("ag-show")).child("Show changes").on_click(cx.listener(move |w, _, _, cx| w.inbox_show_changes(&iid_a, cx))))
                    .when(has_wt, |x| x.child(ghost(t).id("ag-merge").relative().child(probe("ag-merge")).child("Approve and merge").on_click(cx.listener(move |w, _, _, cx| { if let Some(s) = sid_merge.clone() { let i = iid_b.clone(); w.wt_merge_then(&s, cx, move |w, r, cx| { if r.is_ok() { w.inbox_state(&i, "approved", cx); } }); } }))))
                    .when(i.pr_ci == "failing" && i.sid.is_some(), |x| { let ip = iid_c.clone(); x.child(ghost(t).id("ag-fixci").relative().child(probe("ag-fixci")).child("Fix CI").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Send the failing CI log back to the session that did it, as a new task").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| w.inbox_fix_ci(&ip, None, cx)))) })
                    .when(has_wt && i.pr.is_some() && i.state != "pull request" && !matches!(i.pr_ci.as_str(), "merged" | "closed") && !crate::core::remote::is_remote(&p.root), |x| { let ip = iid_c.clone(); x.child(ghost(t).id("ag-push").relative().child(probe("ag-push")).child("Push to pull request").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Commit and push this work to its pull request (CI runs again)").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| w.inbox_pr(&ip, cx)))) })
                    .when(has_wt && i.pr.is_none() && !crate::core::remote::is_remote(&p.root), |x| { let ip = iid_c.clone(); x.child(ghost(t).id("ag-pr").relative().child(probe("ag-pr")).child("Open pull request").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Push its branch and open a pull request with its report (needs a remote and the gh command)").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| w.inbox_pr(&ip, cx)))) })
                    .when(!has_wt && !i.files.is_empty() && (!crate::core::remote::is_remote(&p.root) || self.server_team(&p.id).is_some()), |x| { let ic = iid_c.clone(); x.child(ghost(t).id("ag-commit").relative().child(probe("ag-commit")).child("Approve and commit").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Commit the files it changed, with its title as the message").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| w.inbox_commit(&ic, cx)))) })
                    .when(!has_wt, |x| x.child(ghost(t).id("ag-ok").relative().child(probe("ag-ok")).child("Approve").on_click(cx.listener(move |w, _, _, cx| w.inbox_state(&iid_c, "approved", cx)))))
                    .when(sid_back.is_some(), |x| x.child(ghost(t).id("ag-back").relative().child(probe("ag-back")).child("Send back…").on_click(cx.listener(move |w, _, window, cx| { let inp = cx.new(|cx| InputState::new(window, cx).placeholder("What should it change? Enter sends it as a new task")); inp.update(cx, |x, cx| x.focus(window, cx)); w.agents.comment = Some((iid_d.clone(), inp)); cx.notify(); }))))
                    .child(div().id("ag-more").relative().child(probe("ag-more")).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(12.5)).text_color(t.mu).hover(|s| s.bg(t.hover)).child(if more { "Less" } else { "More…" }).on_click(cx.listener(move |w, _, _, cx| { w.agents.more = if w.agents.more.as_deref() == Some(iid_e.as_str()) { None } else { Some(iid_e.clone()) }; cx.notify(); }))))
                .when(more, |x| { let (r1, r2) = (i.id.clone(), i.id.clone()); x.child(div().flex().flex_wrap().gap(px(8.))
                    .child(ghost(t).id("ag-review").relative().child(probe("ag-review")).flex().items_center().gap(px(6.)).child(icon("spark", 11., t.clay)).child("Review with a fresh Claude").on_click(cx.listener(move |w, _, _, cx| w.inbox_fresh_review(&r1, cx))))
                    .when_some(sid_open, |d, s| d.child(ghost(t).id("ag-open-s").child("Open its session").on_click(cx.listener(move |w, _, _, cx| w.agents_pick_session(&s, cx)))))
                    .when(i.sid.is_some(), |d| { let r3 = i.id.clone(); d.child(ghost(t).id("ag-rerun").child("Run the checks again").on_click(cx.listener(move |w, _, _, cx| { let pid = w.project().map(|p| p.id.clone()).unwrap_or_default(); w.inbox_run_checks(&pid, &r3, cx); w.flash("Running the checks", cx); }))) })
                    .child(div().id("ag-dismiss").cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().text_size(px(12.5)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child("Dismiss").on_click(cx.listener(move |w, _, _, cx| w.inbox_state(&r2, "dismissed", cx))))) })
                .when_some(self.agents.comment.clone().filter(|(x, _)| *x == i.id), |d, (iid, inp)| { let inp2 = inp.clone(); let (i3, inp3) = (iid.clone(), inp.clone()); d.child(div().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" { let v = inp.read(cx).value().to_string(); if v.trim().is_empty() { return } w.agents.comment = None; w.agents.want_focus = true; w.inbox_send_back(&iid, &v, cx); } else if e.keystroke.key == "escape" { w.agents.comment = None; w.agents.want_focus = true; cx.notify(); } })).child(Input::new(&inp2)))
                    // Send and Cancel (Enter and Esc as well): by a tap too
                    .child({ div().flex().justify_end().gap(px(6.)).mt(px(4.))
                        .child(div().id("ib-sb-no").relative().child(probe("ib-sb-no")).cursor_pointer().px(px(10.)).h(px(24.)).flex().items_center().rounded(px(6.)).bg(t.chip).text_size(px(12.5)).child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.agents.comment = None; w.agents.want_focus = true; cx.notify(); })))
                        .child(div().id("ib-sb-go").relative().child(probe("ib-sb-go")).cursor_pointer().px(px(10.)).h(px(24.)).flex().items_center().rounded(px(6.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).child("Send back").on_click(cx.listener(move |w, _, _, cx| { let v = inp3.read(cx).value().to_string(); if v.trim().is_empty() { return } w.agents.comment = None; w.agents.want_focus = true; w.inbox_send_back(&i3, &v, cx); }))) }) });
            // where a pull request was opened for it
            if let Some(url) = i.pr.clone() { let u2 = url.clone();
                let ci = if i.pr_ci.is_empty() { None } else { Some(ci_look(&i.pr_ci, t)) };
                d = d.child(div().flex().flex_wrap().items_center().gap(px(8.)).text_size(px(12.5))
                    .child(div().id("ag-pr-url").cursor_pointer().text_color(t.blue).hover(|s| s.underline()).child(format!("Pull request: {url}")).on_click(move |_, _, cx| cx.open_url(&u2)))
                    .when_some(ci, |d, (c, l)| d.child(div().text_color(c).child(if i.pr_note.is_empty() { l.to_string() } else { format!("{l}: {}", i.pr_note) })))
                    .when(!matches!(i.pr_ci.as_str(), "merged" | "closed"), |d| d.child(div().id("ag-ci-now").relative().child(probe("ag-ci-now")).cursor_pointer().text_color(t.fa).hover(|s| s.text_color(t.tx)).child(if self.agents.busy.contains("pr-watch") { "Checking…" } else { "Check now" }).on_click(cx.listener(|w, _, _, cx| { w.pr_watch(true, cx); cx.notify(); })))));
            }
            d = d.child(checks_el).child(body);
            col = col.child(d);
        }
        col
    }
    pub fn inbox_state(&mut self, iid: &str, state: &str, cx: &mut Context<Self>) {
        // an item of a team on another machine: changed there (the mirror changes at once)
        if let Some(root) = self.saved.projects.iter().find(|p| p.inbox.iter().any(|x| x.id == iid)).map(|p| p.id.clone()).and_then(|pid| self.server_team(&pid)) {
            let op = match state { "approved" => "approve", "dismissed" => "dismiss", "seen" => "seen", _ => "" };
            if !op.is_empty() { let (r, id, op) = (root.clone(), iid.to_string(), op.to_string()); std::thread::spawn(move || { let _ = crate::core::remote::call(&r, "inbox_act", serde_json::json!({ "root": r, "id": id, "op": op })); }); }
        }
        for p in self.saved.projects.iter_mut() { if let Some(x) = p.inbox.iter_mut().find(|x| x.id == iid) { x.state = state.into(); } }
        self.persist(); cx.notify();
    }
    /// The Inbox from the keyboard, as in Mail or Linear: j / k (or ↓ / ↑) the next / previous item (it opens), ↩ open or
    /// close, Esc close, a approve (a worktree: merge), e dismiss, r send back, c show changes. True: the key was used.
    pub fn inbox_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.project().cloned() else { return false };
        let show_done = self.agents.show_done;
        let ids: Vec<String> = p.inbox.iter().filter(|i| i.state != "dismissed" && (show_done || i.state == "new" || i.state == "seen")).take(80).map(|i| i.id.clone()).collect();
        let cur = match &self.agents.page { Page::Inbox(Some(id)) => ids.iter().position(|x| x == id), _ => None };
        let open = |w: &mut Self, id: Option<String>, cx: &mut Context<Self>| { if let Some(id) = &id { if let Some(x) = w.saved.projects.iter_mut().find(|q| q.id == p.id).and_then(|q| q.inbox.iter_mut().find(|x| &x.id == id)) { if x.state == "new" { x.state = "seen".into(); } } } w.agents.page = Page::Inbox(id); w.agents.more = None; cx.notify(); };
        match key {
            "j" | "down" => { let n = cur.map(|c| (c + 1).min(ids.len().saturating_sub(1))).unwrap_or(0); open(self, ids.get(n).cloned(), cx); }
            "k" | "up" => { let n = cur.map(|c| c.saturating_sub(1)).unwrap_or(0); open(self, ids.get(n).cloned(), cx); }
            "enter" => { if cur.is_some() { open(self, None, cx); } else { open(self, ids.first().cloned(), cx); } }
            "escape" => { if cur.is_none() { return false } open(self, None, cx); }
            "a" | "e" | "r" | "c" => {
                let Some(c) = cur else { return false }; let id = ids[c].clone();
                let item = p.inbox.iter().find(|i| i.id == id).cloned().unwrap_or_default();
                match key {
                    "a" if item.kind == "ask" => { let (aid, rid) = (item.automation.clone().unwrap_or_default(), item.task.clone().unwrap_or_default()); self.auto_answer(&aid, &rid, true, cx); }
                    "a" => { let wt = item.sid.as_ref().and_then(|s| self.sess(s)).and_then(|s| s.wt.clone()).is_some_and(|w| !w.merged);
                        if wt { let i = id.clone(); self.wt_merge_then(item.sid.as_deref().unwrap_or(""), cx, move |w, r, cx| { if r.is_ok() { w.inbox_state(&i, "approved", cx); } }); } else { self.inbox_state(&id, "approved", cx); } }
                    "e" => { self.inbox_state(&id, "dismissed", cx); }
                    "r" => { if item.sid.is_none() { return false } let inp = cx.new(|cx| InputState::new(window, cx).placeholder("What should it change? Enter sends it as a new task")); inp.update(cx, |x, cx| x.focus(window, cx)); self.agents.comment = Some((id.clone(), inp)); cx.notify(); return true }
                    _ => { self.inbox_show_changes(&id, cx); return true }
                }
                // decided: the next one opens (as in Mail)
                let left: Vec<String> = self.project().map(|p| p.inbox.iter().filter(|i| i.state != "dismissed" && (show_done || i.state == "new" || i.state == "seen")).take(80).map(|i| i.id.clone()).collect()).unwrap_or_default();
                let next = if left.contains(&id) { ids.get(c + 1).cloned() } else { left.get(c.min(left.len().saturating_sub(1))).cloned() };
                open(self, next, cx);
            }
            _ => return false,
        }
        true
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
        let body = format!("{}\n\n---\nWhat was asked:\n{}\n\nOpened from Tern's Inbox.", item.summary.chars().take(6000).collect::<String>(), item.asked.chars().take(3000).collect::<String>());
        let iid = iid.to_string();
        self.flash("Opening a pull request…", cx);
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { crate::core::remote::wt::pr(&root, &wt.path, &wt.base, &wt.branch, &title, &body) }).await;
            let _ = w.update(cx, |w, cx| { w.agents.busy.remove(&format!("pr-{iid}")); match r {
                Ok((url, again)) => { for p in w.saved.projects.iter_mut() { if let Some(x) = p.inbox.iter_mut().find(|x| x.id == iid) { x.pr = Some(url.clone()); x.state = "pull request".into(); x.pr_ci = "running".into(); x.pr_note.clear(); } } w.auto.pr_seen = crate::core::team::now().saturating_sub(90_000); w.persist(); let m = if again { format!("Pushed to its pull request: {url}") } else { format!("Pull request opened: {url}") }; w.flash(&m, cx); if let Some(a) = answer { crate::core::db::mcp::web_reply(a, Ok(m)); } cx.notify(); }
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
        let cps: Vec<(String, String, Vec<(String, String)>)> = s.convo.msgs[start..].iter().filter_map(|m| if let Msg::Checkpoint { before, after, files, .. } = m { Some((before.clone(), after.clone(), files.iter().map(|f| (f.path.clone(), f.code.clone())).collect())) } else { None }).collect();
        let (Some(first), Some(last)) = (cps.first().cloned(), cps.last().cloned()) else { self.flash("No changes recorded for this work (it changed no files, or ran on another Mac)", cx); return };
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
            Ok(t) => { if let Some(x) = self.saved.projects.iter_mut().find(|p| p.id == pid).and_then(|q| q.team.iter_mut().find(|x| x.id == t.id)) { x.parent = item.task.clone(); } self.inbox_state(iid, "sent back", cx); self.flash("Sent back as a new task: its report comes to the Inbox", cx); Ok(t.id) }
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
        cx.spawn(async move |w, cx| {
            let got = cx.background_executor().spawn(async move {
                urls.into_iter().filter_map(|(u, root)| {
                    let o = std::process::Command::new("gh").args(["pr", "view", &u, "--json", "state,statusCheckRollup"]).current_dir(&root).env("PATH", crate::backend::extras::full_path()).output().ok()?;
                    if !o.status.success() { return None }
                    let v: serde_json::Value = serde_json::from_slice(&o.stdout).ok()?;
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
        self.persist(); cx.notify();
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
        let worker_model = item.sid.as_ref().and_then(|s| self.sess(s)).and_then(|s| s.model_pref.clone().or(s.convo.model.clone())).unwrap_or_default();
        let model = if worker_model.contains("opus") { "sonnet" } else { "opus" };
        let Ok(sid) = self.team_new_session(&pid, &format!("Review · {}", item.title.chars().take(24).collect::<String>()), Some(model.into()), Some("high".into()), Some("plan".into()), false, cx) else { return };
        if let Some(x) = self.sess_mut(&sid) { x.role = Some("helper".into()); }
        let wt = item.sid.as_ref().and_then(|s| self.sess(s)).and_then(|s| s.wt.clone());
        let brief = format!("Review this finished work with fresh eyes. Read only; change nothing.\n\nWhat was asked:\n{}\n\nWhat the worker reported:\n{}\n\nFiles it changed: {}\n{}\nCheck it against what was asked: bugs, missing cases, broken behaviour, tests that do not test anything. Skip style. End with: a verdict (ready / needs changes), and a short list of the problems with file and line.",
            if item.asked.is_empty() { "(see the report)".into() } else { item.asked.chars().take(4000).collect::<String>() }, item.summary.chars().take(6000).collect::<String>(), if item.files.is_empty() { "(see git diff)".into() } else { item.files.join(", ") }, wt.map(|w| format!("Its work is in the worktree {} (branch {}); compare it with {}.\n", w.path, w.branch, w.base)).unwrap_or_default());
        let _ = self.team_send(&pid, None, &sid, &format!("Review: {}", item.title.chars().take(50).collect::<String>()), &brief, None, cx);
        self.flash("A fresh Claude is reviewing it: its verdict comes to the Inbox", cx);
    }
}

/// "Ideas for me": Claude suggests automations from this project and the connectors it really has, and keeps them.
pub const IDEAS_FOR_ME: &str = "Suggest 3 to 5 automations that would really help me in this project. First look: how this project builds, tests and ships (its scripts, CI, git remote, issue tracker), what the team set up already (tern_agents), and which app connectors you actually have in this chat (your tools; name none you do not have). For each idea: a short title and the words to set it up (when, what, where the result goes). Keep each with tern_automation op save_idea, then show me the list (tern_open view agents) and ask which one to build first. Build nothing yet.";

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
            let root = self.project().map(|p| p.root.clone()).filter(|r| !crate::core::remote::is_remote(r)).ok_or("Shared ideas need a project on this Mac")?;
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

/// A pull request's CI as a colour and a short label.
fn ci_look(ci: &str, t: &Theme) -> (gpui_kit::Hsla, &'static str) {
    match ci { "passing" => (t.green, "CI passes"), "failing" => (t.red, "CI fails"), "running" => (t.amber, "CI running"), "merged" => (t.green, "merged"), "closed" => (t.fa, "closed"), _ => (t.fa, "no CI") }
}
/// The failing checks of a pull request, with the end of each GitHub Actions job's log (at most 3 jobs, 8000 characters).
fn ci_logs(url: &str, root: &str) -> String {
    if std::env::var("TERN_NO_ENGINE").is_ok() { return "(no logs in tests)".into() }
    let run = |args: &[&str]| std::process::Command::new("gh").args(args).current_dir(root).env("PATH", crate::backend::extras::full_path()).output().ok().filter(|o| !o.stdout.is_empty()).map(|o| String::from_utf8_lossy(&o.stdout).to_string());
    let Some(v) = run(&["pr", "checks", url, "--json", "name,bucket,link"]).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { return "(Tern could not read its checks: look at the pull request)".into() };
    let bad: Vec<(String, String)> = v.as_array().cloned().unwrap_or_default().iter().filter(|c| c["bucket"] == "fail").map(|c| (c["name"].as_str().unwrap_or("check").to_string(), c["link"].as_str().unwrap_or("").to_string())).collect();
    if bad.is_empty() { return "(no check is failing now)".into() }
    let mut out = String::new();
    for (name, link) in bad.iter().take(3) {
        let job = link.split("/job/").nth(1).map(|j| j.split(|c: char| !c.is_ascii_digit()).next().unwrap_or("").to_string()).filter(|j| !j.is_empty());
        let log = job.and_then(|j| run(&["run", "view", "--job", &j, "--log-failed"])).map(|l| { let lines: Vec<&str> = l.lines().collect(); lines[lines.len().saturating_sub(80)..].join("\n") });
        out.push_str(&format!("Failing: {name} {link}\n{}\n\n", log.map(|l| format!("```\n{l}\n```")).unwrap_or_else(|| "(no log Tern can read: open the link)".into())));
    }
    out.chars().rev().take(8000).collect::<Vec<_>>().into_iter().rev().collect()
}
