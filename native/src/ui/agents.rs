//! Agents (rail): the project's team of Claude sessions, the Inbox of finished work, and automations. Made to be read
//! at a glance: the left list says who is working, what needs you and what runs by itself; the middle shows what needs
//! you first, then what runs now (each run's steps lighting up), then what finished; one click opens the details.
//! Everything here is set up by asking Claude (the box at the top, "Edit with Claude"); nothing has to be configured by hand.
use crate::core::automation::{Automation, Run, Step, Trigger};
use crate::core::session::Status;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, Hsla, SharedString, Window};
use crate::ui::kit::px;

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Page { #[default] Overview, Inbox(Option<String>), Automation(String), Team(String), New }

#[derive(Default)]
pub struct AgentsState {
    pub page: Page,
    /// making an automation from words (a quick Claude call)
    pub building: bool,
    /// the box "What should happen by itself?" and the New automation box
    pub ask: Option<Entity<InputState>>,
    pub words: Option<Entity<InputState>>,
    /// a run picked in an automation's history (else its latest)
    pub sel_run: Option<String>,
    /// Send back: the comment box of an Inbox item
    pub comment: Option<(String, Entity<InputState>)>,
    pub checks: Option<Entity<InputState>>,
}

/// "2 min ago"
pub fn ago(ms: u64) -> String {
    let s = crate::core::team::now().saturating_sub(ms) / 1000;
    match s { 0..=44 => "just now".into(), 45..=3599 => format!("{} min ago", (s + 30) / 60), 3600..=86_399 => format!("{} h ago", s / 3600), _ => format!("{} d ago", s / 86_400) }
}
fn took(ms: u64) -> String { let s = ms / 1000; if s < 60 { format!("{s}s") } else if s < 3600 { format!("{}m {}s", s / 60, s % 60) } else { format!("{}h {}m", s / 3600, (s % 3600) / 60) } }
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

/// What Claude is told when the user asks for something in Agents: find the need, plan, build, show.
pub fn setup_prompt(need: &str) -> String {
    format!("I want something set up in Tern's Agents (a team of Claude sessions working together, a watcher, or an automation that runs by itself).\n\nWhat I need: {}\n\nHelp me as my setup assistant: read Tern's manual first (tern_help topic \"agents\"), then ask me only what is really missing (which app, when it should run, what should happen, where the result goes), using the questions card. Check which app connectors you have. Then tell me the plan in plain words, short. When I agree, build it with Tern's tools (tern_automation, tern_new_session, tern_session_update, tern_project_checks), turn it on, and show it to me (tern_open with view \"agents:automation:<its name>\", or \"agents:session:<title>\" for a team). Afterwards, say in one line how to see it working and how to change it.",
        if need.trim().is_empty() { "(ask me)".to_string() } else { need.trim().to_string() })
}

impl Workspace {
    pub fn open_agents(&mut self, cx: &mut Context<Self>) { self.center = Center::Agents; cx.notify(); }
    /// Ask Claude to set something up (a new session, so the conversation stays about this).
    pub fn agents_ask_claude(&mut self, need: &str, cx: &mut Context<Self>) {
        let sid = self.new_session(cx);
        if let Some(s) = self.sess_mut(&sid) { s.title = "Agents setup".into(); s.named = true; }
        self.show_claude = true;
        self.send(setup_prompt(need), Some(sid), vec![], cx);
    }
    /// What needs the user now: sessions waiting for an answer, automation runs asking, new Inbox items.
    pub fn agents_counts(&self) -> (usize, usize, usize) {
        let all_sess = self.saved.projects.iter().flat_map(|p| p.sessions.iter());
        let working = all_sess.clone().filter(|s| s.convo.status == Status::Working).count() + self.saved.automations.iter().flat_map(|a| a.runs.iter()).filter(|r| r.status == "running").count();
        let needs = all_sess.filter(|s| s.convo.status == Status::Waiting).count() + self.saved.automations.iter().flat_map(|a| a.runs.iter()).filter(|r| r.status == "waiting" && r.log.last().is_some_and(|l| l.starts_with("Asking you"))).count();
        let review = self.project().map(|p| p.inbox.iter().filter(|i| i.state == "new").count()).unwrap_or(0);
        (working, needs, review)
    }

    // ---------------------------------------------------------------- the left list
    pub fn agents_panel(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.agents.ask.is_none() { self.agents.ask = Some(cx.new(|cx| InputState::new(window, cx).placeholder("What should happen by itself? Ask Claude…"))); }
        let ask = self.agents.ask.clone().unwrap();
        let (working, needs, review) = self.agents_counts();
        let page = self.agents.page.clone();
        let row = |id: String, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().min_h(px(30.)).px(px(8.)).flex().items_center().gap(px(8.)).rounded(px(7.)).text_size(px(13.)).when(on, |d| d.bg(t.sel)).when(!on, |d| d.hover(|s| s.bg(t.hover)));
        let head = |label: &str| div().px(px(8.)).pt(px(14.)).pb(px(4.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(label.to_string());
        let mut list = div().flex().flex_col().gap(px(1.));
        // Overview, with what is happening
        list = list.child(row("ag-overview".into(), page == Page::Overview).child(icon("spark", 14., t.clay)).child(div().flex_1().font_weight(FontWeight::MEDIUM).child("Now"))
            .when(needs > 0, |d| d.child(div().px(px(6.)).rounded(px(8.)).bg(t.amber.opacity(0.2)).text_color(t.amber).text_size(px(11.)).child(format!("{needs} need you"))))
            .when(working > 0, |d| d.child(div().flex().items_center().gap(px(4.)).text_size(px(11.)).text_color(t.mu).child(pulse(t.clay)).child(working.to_string())))
            .on_click(cx.listener(|w, _, _, cx| { w.agents.page = Page::Overview; cx.notify(); })));
        list = list.child(row("ag-inbox".into(), matches!(page, Page::Inbox(_))).child(icon("list", 14., t.mu)).child(div().flex_1().child("Inbox"))
            .when(review > 0, |d| d.child(div().min_w(px(18.)).h(px(18.)).px(px(5.)).rounded(px(9.)).bg(t.clay).text_color(t.on_clay).text_size(px(11.)).font_weight(FontWeight::BOLD).flex().items_center().justify_center().child(review.to_string())))
            .on_click(cx.listener(|w, _, _, cx| { w.agents.page = Page::Inbox(None); cx.notify(); })));
        // the team of this project
        if let Some(p) = self.project().cloned() {
            list = list.child(head(&format!("TEAM · {}", p.name.to_uppercase())));
            for (i, s) in p.sessions.iter().enumerate() {
                let sid = s.id.clone(); let on = page == Page::Team(sid.clone());
                let task = p.team.iter().rev().find(|x| x.to == s.id && (x.status == "working" || x.status == "sent")).map(|x| x.title.clone());
                let dot: AnyElement = match s.convo.status { Status::Working => pulse(t.clay).into_any_element(), Status::Waiting => pulse(t.amber).into_any_element(), Status::Error => sdot(t.red).into_any_element(), _ => sdot(t.bd2).into_any_element() };
                let sub = format!("{}{}", s.model_pref.clone().or(s.convo.model.clone()).unwrap_or("default".into()).split('-').take(2).collect::<Vec<_>>().join(" "), s.effort.as_ref().map(|e| format!(" · {e}")).unwrap_or_default());
                list = list.child(row(format!("ag-s-{i}"), on).child(dot)
                    .child(div().flex_1().min_w_0().flex().flex_col()
                        .child(div().flex().items_center().gap(px(6.)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(s.title.clone())).when(s.role.as_deref() == Some("manager"), |d| d.child(div().flex_none().px(px(5.)).rounded(px(5.)).bg(t.blue.opacity(0.18)).text_color(t.blue).text_size(px(10.)).child("manager"))))
                        .child(div().text_size(px(11.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(task.unwrap_or(sub))))
                    .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = Page::Team(sid.clone()); cx.notify(); })));
            }
            if p.sessions.is_empty() { list = list.child(div().px(px(8.)).py(px(4.)).text_size(px(12.)).text_color(t.fa).child("No sessions yet")); }
        }
        // automations
        list = list.child(head("AUTOMATIONS"));
        for (i, a) in self.saved.automations.iter().enumerate() {
            let aid = a.id.clone(); let on = page == Page::Automation(aid.clone());
            let last = a.runs.first();
            let live = last.is_some_and(|r| r.status == "running" || r.status == "waiting");
            let dot: AnyElement = if live { pulse(run_color(t, &last.unwrap().status)).into_any_element() } else if a.enabled { sdot(t.green).into_any_element() } else { sdot(t.bd2).into_any_element() };
            let sub = if live { last.map(|r| { let at = r.at.min(a.steps.len().saturating_sub(1)); format!("{} · {}", a.steps.get(at).map(|s| s.label()).unwrap_or("…"), r.item.title.chars().take(40).collect::<String>()) }).unwrap_or_default() }
                else if !a.enabled { "Off".into() } else { last.map(|r| format!("{} {}", match r.status.as_str() { "done" => "Done", "failed" => "Failed", "skipped" => "Nothing to do", "stopped" => "Stopped", _ => "" }, ago(r.started))).unwrap_or_else(|| a.trigger.summary().chars().take(40).collect()) };
            list = list.child(row(format!("ag-a-{i}"), on).child(dot)
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(a.name.clone())).child(div().text_size(px(11.)).text_color(if last.is_some_and(|r| r.status == "failed") && !live { t.red } else { t.fa }).overflow_hidden().whitespace_nowrap().text_ellipsis().child(sub)))
                .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = Page::Automation(aid.clone()); w.agents.sel_run = None; cx.notify(); })));
        }
        list = list.child(row("ag-new".into(), page == Page::New).text_color(t.mu).child(icon("plus", 13., t.mu)).child("New automation").on_click(cx.listener(|w, _, _, cx| { w.agents.page = Page::New; cx.notify(); })));
        island(t).w(px(self.saved.layout.db)).flex_none().min_h_0().overflow_hidden()
            .child(div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(14.)).border_b_1().border_color(t.bd).child(icon("spark", 15., t.clay)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Agents")))
            // the way to set anything up: ask Claude
            .child(div().flex_none().p(px(10.)).border_b_1().border_color(t.bd).flex().flex_col().gap(px(6.))
                .child(div().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, window, cx| { if e.keystroke.key == "enter" { let need = w.agents.ask.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); if need.trim().is_empty() { return } if let Some(i) = w.agents.ask.clone() { i.update(cx, |s, cx| s.set_value("", window, cx)); } w.agents_ask_claude(&need, cx); } })).child(Input::new(&ask).small()))
                .child(div().text_size(px(11.)).text_color(t.fa).child("Claude asks what it needs, plans it and sets it up for you.")))
            .child(div().id("ag-list").flex_1().min_h_0().overflow_y_scroll().p(px(6.)).child(list))
            .into_any_element()
    }

    // ---------------------------------------------------------------- the middle
    pub fn agents_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let body = match self.agents.page.clone() {
            Page::Overview => self.agents_overview(t, cx),
            Page::Inbox(sel) => self.agents_inbox(t, sel, window, cx),
            Page::Automation(id) => self.agents_automation(t, &id, cx),
            Page::Team(sid) => self.agents_session(t, &sid, cx),
            Page::New => self.agents_new(t, window, cx),
        };
        island(t).flex_1().min_w_0().min_h_0().child(div().id("ag-page").flex_1().min_h_0().overflow_y_scroll().child(div().max_w(px(920.)).w_full().mx_auto().p(px(22.)).flex().flex_col().gap(px(18.)).child(body))).into_any_element()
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
        let cur = a.steps.get(r.at).map(|s| s.label()).unwrap_or("Finishing");
        div().flex().items_center().gap(px(10.)).child(marks).child(div().text_size(px(12.)).text_color(run_color(t, &r.status)).child(match r.status.as_str() { "waiting" => format!("Waiting: {cur}"), "running" => cur.to_string(), s => s.to_string() }))
    }

    fn agents_overview(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(px(18.));
        // what needs you
        let mut needs: Vec<AnyElement> = vec![];
        for p in &self.saved.projects { for s in p.sessions.iter().filter(|s| s.convo.status == Status::Waiting) {
            let (sid, pid) = (s.id.clone(), p.id.clone());
            needs.push(self.card(t, format!("ag-need-{}", s.id)).border_color(t.amber.opacity(0.6)).child(div().flex().items_center().gap(px(8.)).child(pulse(t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).child(s.title.clone())).child(div().text_size(px(12.)).text_color(t.fa).child(p.name.clone())))
                .child(div().text_size(px(13.)).text_color(t.mu).child("Is waiting for your answer (a question, a plan or a permission)."))
                .child(div().flex().child(primary(t).id(SharedString::from(format!("ag-need-open-{}", s.id))).child("Answer").on_click(cx.listener(move |w, _, _, cx| { w.switch_project(&pid); w.set_session(&sid, cx); w.show_claude = true; cx.notify(); })))).into_any_element());
        } }
        for a in &self.saved.automations { for r in a.runs.iter().filter(|r| r.status == "waiting" && r.log.last().is_some_and(|l| l.starts_with("Asking you"))) {
            let (aid, rid, aid2, rid2) = (a.id.clone(), r.id.clone(), a.id.clone(), r.id.clone());
            needs.push(self.card(t, format!("ag-ask-{}", r.id)).border_color(t.amber.opacity(0.6)).child(div().flex().items_center().gap(px(8.)).child(pulse(t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).child(a.name.clone())).child(div().text_size(px(12.)).text_color(t.fa).child(r.item.title.clone())))
                .child(div().text_size(px(13.)).child(r.log.last().cloned().unwrap_or_default().trim_start_matches("Asking you: ").to_string()))
                .child(div().flex().gap(px(8.)).child(primary(t).id(SharedString::from(format!("ag-go-{}", r.id))).child("Go on").on_click(cx.listener(move |w, _, _, cx| w.auto_answer(&aid, &rid, true, cx))))
                    .child(ghost(t).id(SharedString::from(format!("ag-stop-{}", r.id))).child("Stop").on_click(cx.listener(move |w, _, _, cx| w.auto_answer(&aid2, &rid2, false, cx))))).into_any_element());
        } }
        if !needs.is_empty() { col = col.child(div().flex().flex_col().gap(px(8.)).child(self.section(t, "Needs you", Some(needs.len()))).children(needs)); }
        // what runs now
        let mut now: Vec<AnyElement> = vec![];
        for a in &self.saved.automations { for r in a.runs.iter().filter(|r| r.status == "running" || (r.status == "waiting" && !r.log.last().is_some_and(|l| l.starts_with("Asking you")))) {
            let aid = a.id.clone(); let rid = r.id.clone();
            now.push(self.card(t, format!("ag-run-{}", r.id)).cursor_pointer().hover(|s| s.border_color(t.bd2))
                .child(div().flex().items_center().gap(px(8.)).child(icon("spark", 13., t.clay)).child(div().font_weight(FontWeight::SEMIBOLD).child(a.name.clone())).child(div().flex_1().min_w_0().text_size(px(12.)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.item.title.clone())).child(div().text_size(px(12.)).text_color(t.fa).child(took(crate::core::team::now().saturating_sub(r.started)))))
                .child(self.run_line(t, a, r))
                .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = Page::Automation(aid.clone()); w.agents.sel_run = Some(rid.clone()); cx.notify(); })).into_any_element());
        } }
        if let Some(p) = self.project() { for s in p.sessions.iter().filter(|s| s.convo.status == Status::Working) {
            let task = p.team.iter().rev().find(|x| x.to == s.id && x.status == "working").map(|x| x.title.clone()).unwrap_or_else(|| "Working".into());
            let sid = s.id.clone(); let t0 = s.convo.turn_t0.unwrap_or(crate::core::team::now());
            now.push(self.card(t, format!("ag-work-{}", s.id)).cursor_pointer().hover(|x| x.border_color(t.bd2))
                .child(div().flex().items_center().gap(px(8.)).child(pulse(t.clay)).child(div().font_weight(FontWeight::SEMIBOLD).child(s.title.clone())).child(div().flex_1().min_w_0().text_size(px(12.)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(task)).child(div().text_size(px(12.)).text_color(t.fa).child(format!("{} · ${:.2}", took(crate::core::team::now().saturating_sub(t0)), s.convo.cost))))
                .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = Page::Team(sid.clone()); cx.notify(); })).into_any_element());
        } }
        col = col.child(div().flex().flex_col().gap(px(8.)).child(self.section(t, "Now", Some(now.len())))
            .when(now.is_empty(), |d| d.child(div().text_size(px(13.)).text_color(t.fa).child("Nothing is running. Sessions working and automation runs show here, step by step.")))
            .children(now));
        // finished, to look at
        let recent: Vec<crate::core::team::InboxItem> = self.project().map(|p| p.inbox.iter().filter(|i| i.state == "new").take(5).cloned().collect()).unwrap_or_default();
        if !recent.is_empty() {
            col = col.child(div().flex().flex_col().gap(px(8.)).child(self.section(t, "To review", Some(recent.len())))
                .children(recent.into_iter().map(|i| { let id = i.id.clone();
                    self.card(t, format!("ag-rec-{}", i.id)).cursor_pointer().hover(|s| s.border_color(t.bd2)).child(div().flex().items_center().gap(px(8.)).child(if i.failed { icon("x", 12., t.red) } else { icon("check", 12., t.green) }).child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(i.title.clone())).child(div().text_size(px(12.)).text_color(t.fa).child(ago(i.created))))
                        .child(div().text_size(px(12.5)).text_color(t.mu).overflow_hidden().child(i.summary.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(160).collect::<String>()))
                        .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = Page::Inbox(Some(id.clone())); cx.notify(); })).into_any_element() })));
        }
        // nothing set up yet: what it can do
        if self.saved.automations.is_empty() && self.project().is_none_or(|p| p.sessions.len() < 2) {
            col = col.child(div().flex().flex_col().gap(px(8.)).child(self.section(t, "Ideas", None))
                .children(crate::core::automation::templates().into_iter().take(4).enumerate().map(|(i, (title, words))| { let w2 = words.to_string();
                    self.card(t, format!("ag-idea-{i}")).cursor_pointer().hover(|s| s.border_color(t.bd2)).child(div().font_weight(FontWeight::MEDIUM).child(title.to_string())).child(div().text_size(px(12.5)).text_color(t.mu).child(words.to_string()))
                        .on_click(cx.listener(move |w, _, _, cx| w.agents_ask_claude(&w2, cx))).into_any_element() }))
                .child(div().text_size(px(12.)).text_color(t.fa).child("Click one to have Claude set it up with you, or type what you need in the box on the left. For a team: \"Make this session the manager and give it 3 workers: Opus for hard parts, two Sonnet.\"")));
        }
        col.into_any_element()
    }

    fn agents_automation(&mut self, t: &Theme, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(a) = self.saved.automations.iter().find(|a| a.id == id).cloned() else { return div().text_color(t.mu).child("This automation is gone").into_any_element() };
        let run = self.agents.sel_run.as_ref().and_then(|r| a.runs.iter().find(|x| &x.id == r)).or(a.runs.first()).cloned();
        let (i1, i2, i3, i4) = (a.id.clone(), a.id.clone(), a.id.clone(), a.id.clone());
        let btn = |idn: &str| ghost(t).id(SharedString::from(idn.to_string())).relative().child(probe(idn.to_string())).h(px(28.)).flex().items_center().gap(px(6.)).text_size(px(12.5));
        let head = div().flex().flex_wrap().items_center().gap(px(10.))
            .child(div().flex_1().min_w(px(200.)).flex().flex_col().gap(px(2.)).child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(a.name.clone())).when(!a.describe.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child(a.describe.replace("[skip existing]", "").trim().to_string()))))
            .child(div().id("au-toggle").relative().child(probe("au-toggle")).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().gap(px(6.)).rounded(px(8.)).bg(if a.enabled { t.green.opacity(0.15) } else { t.chip }).text_color(if a.enabled { t.green } else { t.mu }).text_size(px(12.5)).child(sdot(if a.enabled { t.green } else { t.fa })).child(if a.enabled { "On" } else { "Off" })
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if a.enabled { "Running by itself: click to pause" } else { "Click to turn it on" }).build(window, cx))
                .on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.saved.automations.iter_mut().find(|x| x.id == i1) { x.enabled = !x.enabled; if x.enabled { x.last_check = 0; } } w.persist(); cx.notify(); })))
            .child(btn("au-run").child(icon("play", 11., t.mu)).child("Run now").on_click(cx.listener(move |w, _, _, cx| { let n = crate::core::team::now(); if let Some(r) = w.auto_start(&i2, crate::core::automation::Item { id: format!("manual-{n}"), title: "Run now".into(), ..Default::default() }, cx) { w.agents.sel_run = Some(r); } cx.notify(); })))
            .child(btn("au-edit").child(icon("spark", 11., t.clay)).child("Edit with Claude").on_click(cx.listener(move |w, _, _, cx| { let x = w.saved.automations.iter().find(|x| x.id == i3).cloned(); if let Some(x) = x { w.agents_ask_claude(&format!("Change my automation \"{}\" (id {}). It is: {}. What I want changed: (ask me)", x.name, x.id, serde_json::to_string(&x.steps).unwrap_or_default().chars().take(3000).collect::<String>()), cx); } })))
            .child(div().id("au-del").relative().child(probe("au-del")).cursor_pointer().size(px(28.)).flex().items_center().justify_center().rounded(px(8.)).hover(|s| s.bg(t.hover)).child(icon("x", 12., t.fa))
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Delete this automation").build(window, cx))
                .on_click(cx.listener(move |w, _, _, cx| { w.saved.automations.retain(|x| x.id != i4); w.agents.page = Page::Overview; w.persist(); w.flash("Automation deleted", cx); cx.notify(); })));
        // the flow: the trigger, then each step, lit by the run picked (its latest by default)
        let mut flow = div().flex().flex_col();
        let node = |n: usize, label: &str, text: String, state: &str, last: bool| {
            div().flex().gap(px(12.))
                .child(div().w(px(26.)).flex_none().flex().flex_col().items_center().child(div().size(px(26.)).rounded(px(13.)).flex().items_center().justify_center().bg(t.island2).border_1().border_color(if state == "running" || state == "waiting" { run_color(t, state) } else { t.bd2 }).child(if state == "pending" || state.is_empty() { div().text_size(px(11.)).text_color(t.fa).child(n.to_string()).into_any_element() } else { step_icon(t, state) }))
                    .when(!last, |d| d.child(div().w(px(2.)).flex_1().min_h(px(14.)).bg(if state == "done" { t.green.opacity(0.5) } else { t.bd }))))
                .child(div().flex_1().min_w_0().pb(px(14.)).flex().flex_col().gap(px(2.)).child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(label.to_uppercase())).child(div().text_size(px(13.)).child(text)))
        };
        flow = flow.child(node(0, "When", a.trigger.summary(), if run.is_some() { "done" } else { "" }, a.steps.is_empty()));
        for (i, s) in a.steps.iter().enumerate() { let st = run.as_ref().and_then(|r| r.steps.get(i)).cloned().unwrap_or_default(); flow = flow.child(node(i + 1, s.label(), s.summary(), &st, i + 1 == a.steps.len())); }
        // the runs: newest first, one click shows its steps above and its log below
        let runs = div().w(px(250.)).flex_grow(1.).flex_shrink_0().flex().flex_col().gap(px(4.)).child(self.section(t, "Runs", Some(a.runs.len())))
            .when(a.runs.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child(if a.enabled { "Waiting for its trigger" } else { "Turn it on, or Run now" })))
            .children(a.runs.iter().take(30).map(|r| { let (rid, on) = (r.id.clone(), run.as_ref().is_some_and(|x| x.id == r.id));
                div().id(SharedString::from(format!("au-r-{}", r.id))).cursor_pointer().px(px(8.)).py(px(6.)).rounded(px(8.)).flex().items_center().gap(px(8.)).when(on, |d| d.bg(t.sel)).when(!on, |d| d.hover(|s| s.bg(t.hover)))
                    .child(if r.status == "running" || r.status == "waiting" { pulse(run_color(t, &r.status)).into_any_element() } else { sdot(run_color(t, &r.status)).into_any_element() })
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(12.5)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(if r.item.title.is_empty() { "Run".to_string() } else { r.item.title.clone() })).child(div().text_size(px(11.)).text_color(t.fa).child(format!("{} · {}", match r.status.as_str() { "skipped" => "nothing to do", s => s }, ago(r.started)))))
                    .on_click(cx.listener(move |w, _, _, cx| { w.agents.sel_run = Some(rid.clone()); cx.notify(); })) }));
        let detail = run.clone().map(|r| { let (aid, rid, sid) = (a.id.clone(), r.id.clone(), r.session.clone());
            div().flex().flex_col().gap(px(6.)).child(self.section(t, "This run", None))
                .when(!r.item.text.is_empty() || !r.item.url.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child(format!("{}{}", r.item.url, if r.item.text.is_empty() { String::new() } else { format!("\n{}", r.item.text.chars().take(500).collect::<String>()) }))))
                .children(r.log.iter().rev().take(8).rev().map(|l| div().text_size(px(12.5)).font_family(crate::theme::MONO).text_color(t.mu).child(l.chars().take(600).collect::<String>())))
                .when_some(r.report.clone(), |d, rep| d.child(div().p(px(10.)).rounded(px(8.)).bg(t.island2).child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("au-md-{}", r.id))), &rep.chars().take(6000).collect::<String>(), t, 13., cx))))
                .child(div().flex().gap(px(8.))
                    .when_some(sid, |d, sid| d.child(ghost(t).id("au-open-s").child("Open its session").on_click(cx.listener(move |w, _, _, cx| { if let Some(pid) = w.proj_of(&sid).map(|p| p.id.clone()) { w.switch_project(&pid); } w.set_session(&sid, cx); w.show_claude = true; cx.notify(); }))))
                    .when(r.status == "running" || r.status == "waiting", |d| d.child(ghost(t).id("au-stop").child("Stop this run").on_click(cx.listener(move |w, _, _, cx| w.auto_stop(&aid, &rid, cx)))))) });
        div().flex().flex_col().gap(px(18.)).child(head)
            .child(div().flex().flex_wrap().gap(px(22.)).items_start().child(div().flex_1().min_w(px(300.)).flex().flex_col().gap(px(8.)).child(self.section(t, "Flow", None)).child(flow)).child(runs))
            .children(detail).into_any_element()
    }

    fn agents_new(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.agents.words.is_none() { self.agents.words = Some(cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Every 5 minutes check ClickUp for new tasks assigned to me; start a Sonnet session in its own worktree for each…"))); }
        let words = self.agents.words.clone().unwrap(); let building = self.agents.building;
        let go = cx.listener(|w, _, _, cx| { let s = w.agents.words.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); if !s.trim().is_empty() { w.auto_from_words(&s, cx); } });
        let talk = cx.listener(|w, _, _, cx| { let s = w.agents.words.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); w.agents_ask_claude(&s, cx); });
        div().flex().flex_col().gap(px(16.))
            .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("New automation"))
            .child(div().text_size(px(13.)).text_color(t.mu).child("Say in your words what should happen and when. Tern turns it into steps you can check before turning it on. Claude uses your app connectors (ClickUp, Teams, Slack, Jira, Telegram…)."))
            .child(div().on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" && e.keystroke.modifiers.platform { let s = w.agents.words.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); if !s.trim().is_empty() { w.auto_from_words(&s, cx); } } })).child(Input::new(&words)))
            .child(div().flex().items_center().gap(px(8.))
                .child(primary(t).id("au-build").relative().child(probe("au-build")).flex().items_center().gap(px(6.)).when(building, |d| d.opacity(0.6)).child(if building { spin(12., t.on_clay).into_any_element() } else { icon("spark", 12., t.on_clay).into_any_element() }).child(if building { "Making it…" } else { "Make it" }).when(!building, |d| d.on_click(go)))
                .child(ghost(t).id("au-talk").relative().child(probe("au-talk")).child("Talk it through with Claude").on_click(talk)))
            .child(self.section(t, "Or start from", None))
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
        let state = match s.convo.status { Status::Working => ("Working", t.clay), Status::Waiting => ("Needs you", t.amber), Status::Error => ("Stopped with an error", t.red), _ => ("Free", t.mu) };
        let tasks: Vec<crate::core::team::TeamTask> = p.team.iter().rev().filter(|x| x.to == sid || x.from == sid).take(30).cloned().collect();
        div().flex().flex_col().gap(px(16.))
            .child(div().flex().flex_wrap().items_center().gap(px(10.))
                .child(div().flex_1().min_w(px(200.)).flex().flex_col().gap(px(2.)).child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(s.title.clone()))
                    .child(div().flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.mu).child(sdot(state.1)).child(state.0).child(format!("· {}{} · ${:.2}{}", s.model_pref.clone().or(s.convo.model.clone()).unwrap_or("default model".into()), s.effort.as_ref().map(|e| format!(" · {e} effort")).unwrap_or_default(), s.convo.cost, s.wt.as_ref().map(|w| format!(" · worktree {}", w.branch)).unwrap_or_default()))))
                .child(div().id("ag-role").relative().child(probe("ag-role")).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(if mgr { t.blue.opacity(0.15) } else { t.chip }).text_color(if mgr { t.blue } else { t.mu }).text_size(px(12.5)).child(if mgr { "Manager" } else { "Make manager" })
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("The manager hands the others tasks and gets their reports").build(window, cx))
                    .on_click(cx.listener(move |w, _, _, cx| { let pid = w.proj_of(&s1).map(|p| p.id.clone()); let on = w.sess(&s1).is_some_and(|s| s.role.as_deref() == Some("manager"));
                        if let Some(pid) = pid { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { for x in p.sessions.iter_mut() { if x.id == s1 { x.role = if on { None } else { Some("manager".into()) }; } else if !on && x.role.as_deref() == Some("manager") { x.role = None; } } } }
                        w.persist(); cx.notify(); })))
                .child(primary(t).id("ag-open").relative().child(probe("ag-open")).child("Open chat").on_click(cx.listener(move |w, _, _, cx| { if let Some(pid) = w.proj_of(&s2).map(|p| p.id.clone()) { w.switch_project(&pid); } w.set_session(&s2, cx); w.show_claude = true; cx.notify(); }))))
            .when(mgr, |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child("Tell it what you need in its chat; it hands tasks to the others (tern_send) and their reports come back to it by themselves.")))
            .child(self.section(t, "Tasks", Some(tasks.len())))
            .when(tasks.is_empty(), |d| d.child(div().text_size(px(13.)).text_color(t.fa).child(if mgr { "No tasks handed out yet." } else { "No tasks yet. A manager session hands them out, or an automation does." })))
            .children(tasks.into_iter().map(|x| { let incoming = x.to == s3; let other = if incoming { x.from.clone() } else { x.to.clone() }; let who = self.sess(&other).map(|o| o.title.clone()).unwrap_or(if incoming { "an automation".into() } else { "a session".into() });
                let col = match x.status.as_str() { "done" => t.green, "failed" => t.red, "working" => t.clay, _ => t.fa };
                let rid = x.id.clone();
                self.card(t, format!("ag-t-{}", x.id)).child(div().flex().items_center().gap(px(8.)).child(sdot(col)).child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(x.title.clone())))
                    .child(div().text_size(px(12.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("{} {who} · {} · {}", if incoming { "from" } else { "to" }, x.status, ago(x.created))))
                    .when_some(x.report.clone(), |d, r| d.child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("ag-tr-{rid}"))), &r.chars().take(1500).collect::<String>(), t, 12.5, cx))).into_any_element() }))
            .into_any_element()
    }

    fn agents_inbox(&mut self, t: &Theme, sel: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.project().cloned() else { return div().into_any_element() };
        if self.agents.checks.is_none() { let v = p.checks.join("; "); self.agents.checks = Some(cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder("Checks Tern runs on finished work, e.g. npm test; npm run lint"); s.set_value(v, window, cx); s })); }
        let checks = self.agents.checks.clone().unwrap();
        let pid = p.id.clone();
        let items: Vec<crate::core::team::InboxItem> = p.inbox.iter().filter(|i| i.state != "dismissed").take(80).cloned().collect();
        let mut col = div().flex().flex_col().gap(px(10.))
            .child(div().flex().items_center().gap(px(10.)).child(div().flex_1().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("Inbox")).child(div().text_size(px(12.5)).text_color(t.mu).child("Finished work from the team and automations, to look at")))
            .child(div().flex().items_center().gap(px(8.)).child(div().text_size(px(12.)).text_color(t.fa).flex_none().child("Checks"))
                .child(div().flex_1().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" { let v = w.agents.checks.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); let list: Vec<String> = v.split(';').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(); if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { p.checks = list; } w.persist(); w.flash("Checks saved: Tern runs them on finished work", cx); } })).child(Input::new(&checks).small())));
        if items.is_empty() { return col.child(div().text_size(px(13.)).text_color(t.fa).child("Nothing to review. When a worker or an automation finishes, its report, the files it changed and the checks Tern ran show here.")).into_any_element() }
        for i in items {
            let open = sel.as_deref() == Some(i.id.as_str()) || (sel.is_none() && i.state == "new" && col_is_first(&p, &i));
            let id = i.id.clone();
            let mut c = self.card(t, format!("ag-i-{}", i.id)).when(i.state == "new", |d| d.border_color(t.bd2))
                .child(div().id(SharedString::from(format!("ag-ih-{}", i.id))).cursor_pointer().flex().items_center().gap(px(8.))
                    .child(match (i.kind.as_str(), i.failed) { ("ask", _) => pulse(t.amber).into_any_element(), (_, true) => icon("x", 12., t.red).into_any_element(), _ => icon("check", 12., t.green).into_any_element() })
                    .child(div().flex_1().min_w_0().font_weight(if i.state == "new" { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).overflow_hidden().whitespace_nowrap().text_ellipsis().child(i.title.clone()))
                    .when(!i.checks.is_empty(), |d| { let bad = i.checks.iter().filter(|c| !c.1).count(); d.child(div().text_size(px(11.5)).px(px(6.)).rounded(px(6.)).bg(if bad == 0 { t.green.opacity(0.15) } else { t.red.opacity(0.15) }).text_color(if bad == 0 { t.green } else { t.red }).child(if bad == 0 { "checks pass".to_string() } else { format!("{bad} check{} fail", if bad == 1 { "" } else { "s" }) })) })
                    .child(div().text_size(px(12.)).text_color(t.fa).child(ago(i.created)))
                    .on_click(cx.listener(move |w, _, _, cx| { let pid = w.project().map(|p| p.id.clone()).unwrap_or_default(); if let Some(x) = w.saved.projects.iter_mut().find(|p| p.id == pid).and_then(|p| p.inbox.iter_mut().find(|x| x.id == id)) { if x.state == "new" { x.state = "seen".into(); } } w.agents.page = Page::Inbox(Some(id.clone())); cx.notify(); })));
            if open {
                let (sid1, sid2, sid3, iid1, iid2, iid3, iid4) = (i.sid.clone(), i.sid.clone(), i.sid.clone(), i.id.clone(), i.id.clone(), i.id.clone(), i.id.clone());
                let has_wt = i.sid.as_ref().and_then(|s| self.sess(s)).and_then(|s| s.wt.clone()).is_some_and(|w| !w.merged);
                c = c.child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("ag-md-{}", i.id))), &i.summary.chars().take(6000).collect::<String>(), t, 13., cx))
                    .when(!i.files.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.mu).child(format!("Changed: {}", i.files.iter().map(|f| f.strip_prefix(&format!("{}/", p.root)).unwrap_or(f).to_string()).collect::<Vec<_>>().join(", ")))))
                    .children(i.checks.iter().map(|(cmd, ok, out)| div().flex().flex_col().gap(px(2.)).child(div().flex().items_center().gap(px(6.)).text_size(px(12.5)).child(if *ok { icon("check", 11., t.green) } else { icon("x", 11., t.red) }).child(div().font_family(crate::theme::MONO).child(cmd.clone()))).when(!*ok, |d| d.child(div().text_size(px(11.5)).font_family(crate::theme::MONO).text_color(t.mu).child(out.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"))))))
                    .child(div().flex().flex_wrap().gap(px(8.)).pt(px(4.))
                        .when(has_wt, |d| d.child(primary(t).id("ag-merge").relative().child(probe("ag-merge")).child("Approve and merge").on_click(cx.listener(move |w, _, _, cx| { if let Some(s) = sid1.clone() { w.wt_merge(&s, cx); } w.inbox_state(&iid1, "approved", cx); }))))
                        .when(!has_wt, |d| d.child(primary(t).id("ag-ok").relative().child(probe("ag-ok")).child("Looks good").on_click(cx.listener(move |w, _, _, cx| w.inbox_state(&iid4, "approved", cx)))))
                        .when_some(sid2, |d, s| d.child(ghost(t).id("ag-back").relative().child(probe("ag-back")).child("Send back…").on_click(cx.listener(move |w, _, window, cx| { let inp = cx.new(|cx| InputState::new(window, cx).placeholder("What should it change? Enter sends it to the session")); inp.update(cx, |x, cx| x.focus(window, cx)); w.agents.comment = Some((s.clone(), inp)); cx.notify(); }))))
                        .child(ghost(t).id("ag-review").relative().child(probe("ag-review")).flex().items_center().gap(px(6.)).child(icon("spark", 11., t.clay)).child("Review with a fresh Claude").on_click(cx.listener(move |w, _, _, cx| w.inbox_fresh_review(&iid3, cx))))
                        .when_some(sid3, |d, s| d.child(ghost(t).id("ag-open-s").child("Open session").on_click(cx.listener(move |w, _, _, cx| { if let Some(pid) = w.proj_of(&s).map(|p| p.id.clone()) { w.switch_project(&pid); } w.set_session(&s, cx); w.show_claude = true; cx.notify(); }))))
                        .child(div().id("ag-dismiss").cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().text_size(px(12.5)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child("Dismiss").on_click(cx.listener(move |w, _, _, cx| w.inbox_state(&iid2, "dismissed", cx)))))
                    .when_some(self.agents.comment.clone(), |d, (s, inp)| d.child(div().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" { let v = inp.read(cx).value().to_string(); if v.trim().is_empty() { return } w.agents.comment = None; w.send(format!("Feedback on your last work: {v}"), Some(s.clone()), vec![], cx); w.flash("Sent back to the session", cx); } else if e.keystroke.key == "escape" { w.agents.comment = None; cx.notify(); } })).child(Input::new(&self.agents.comment.as_ref().unwrap().1))));
            }
            col = col.child(c);
        }
        col.into_any_element()
    }
    pub fn inbox_state(&mut self, iid: &str, state: &str, cx: &mut Context<Self>) {
        for p in self.saved.projects.iter_mut() { if let Some(x) = p.inbox.iter_mut().find(|x| x.id == iid) { x.state = state.into(); } }
        self.persist(); cx.notify();
    }
    /// A second opinion: a new session (another model) reviews the work against what was asked; its answer is a new Inbox item.
    pub fn inbox_fresh_review(&mut self, iid: &str, cx: &mut Context<Self>) {
        let Some((pid, item)) = self.saved.projects.iter().find_map(|p| p.inbox.iter().find(|x| x.id == iid).map(|x| (p.id.clone(), x.clone()))) else { return };
        let worker_model = item.sid.as_ref().and_then(|s| self.sess(s)).and_then(|s| s.model_pref.clone().or(s.convo.model.clone())).unwrap_or_default();
        let model = if worker_model.contains("opus") { "sonnet" } else { "opus" };
        let Ok(sid) = self.team_new_session(&pid, &format!("Review · {}", item.title.chars().take(24).collect::<String>()), Some(model.into()), Some("high".into()), Some("plan".into()), false, cx) else { return };
        let wt = item.sid.as_ref().and_then(|s| self.sess(s)).and_then(|s| s.wt.clone());
        let brief = format!("Review this finished work with fresh eyes. Read only; change nothing.\n\nWhat was asked and what the worker reported:\n{}\n\nFiles it changed: {}\n{}\nCheck it against what was asked: bugs, missing cases, broken behaviour, tests that do not test anything. Skip style. End with: a verdict (ready / needs changes), and a short list of the problems with file and line.",
            item.summary.chars().take(6000).collect::<String>(), if item.files.is_empty() { "(see git diff)".into() } else { item.files.join(", ") }, wt.map(|w| format!("Its work is in the worktree {} (branch {}); compare it with {}.\n", w.path, w.branch, w.base)).unwrap_or_default());
        let _ = self.team_send(&pid, None, &sid, &format!("Review: {}", item.title.chars().take(50).collect::<String>()), &brief, None, cx);
        self.flash("A fresh Claude is reviewing it: its verdict comes to the Inbox", cx);
    }
}
fn col_is_first(p: &crate::core::store::Project, i: &crate::core::team::InboxItem) -> bool { p.inbox.iter().find(|x| x.state == "new").is_some_and(|x| x.id == i.id) }
