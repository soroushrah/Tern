//! Agents v2 in the window (0.8.2): a machine's connectors and automations (cards from anywhere become runs; results go
//! back), set up by hand in a short form or by asking Claude; what waits for a person (a message to send, a card from
//! someone not on the list) under Needs you. Everything lives on the machine: this only shows it and asks it.
use crate::core::remote::serverauto2::{Auto2, Connector, Out};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use serde_json::json;

/// What a machine said: its automations, connectors and outbox, and its webhook port.
#[derive(Clone, Default)]
pub struct Machine2 { pub automations: Vec<Auto2>, pub connectors: Vec<Connector>, pub outbox: Vec<Out>, pub paused: bool, pub hook_port: u16,
    /// this device is a member there, not its owner (the owner's switches are not shown)
    pub member: bool }

/// The form (a new automation or connector) being filled in.
#[derive(Default)]
pub struct Form2 {
    pub machine: String,
    /// "auto" or "conn"
    pub what: String,
    pub name: Option<Entity<InputState>>,
    pub text: Option<Entity<InputState>>,
    pub extra: Option<Entity<InputState>>,
    pub rule: Option<Entity<InputState>>,
    pub people: Option<Entity<InputState>>,
    pub set_status: Option<Entity<InputState>>,
    pub when: String,
    pub conn: String,
    pub project: String,
    pub reply: String,
    pub publish: bool,
    pub conn_kind: String,
    pub tried: Option<Result<Vec<String>, String>>,
    /// (0.8.3) what Claude looks for (Let Claude look), an MCP connector's read and write tools, the MCP connectors
    /// its runs get, what a permission does ("ask" or "deny")
    pub look: Option<Entity<InputState>>,
    pub reads: Option<Entity<InputState>>,
    pub writes: Option<Entity<InputState>>,
    pub mcp: Vec<String>,
    pub on_ask: String,
    /// (0.8.4) "change" or "answer" (Answer a message), and the rooms whose answers go by themselves
    pub template: String,
    pub rooms: Option<Entity<InputState>>,
    /// (0.11.0) a check's or a monitor's program (in its folder), what Claude may do (Claude Code's modes), and its path
    pub cmd: Option<Entity<InputState>>,
    pub mode: String,
    pub plan: bool, pub review: bool, pub worktree: bool, pub tern_tools: bool, pub keep_ready: bool,
}

impl Workspace {
    /// Read every connected machine's automations (while Agents is shown; with the runs).
    pub fn agents2_tick(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.remote.states.iter().filter(|(_, s)| s.online()).map(|(i, _)| i.clone()).filter(|i| crate::core::remote::link(i).ok().is_some_and(|l| l.has("agents2"))).collect();
        for id in ids {
            cx.spawn(async move |w, cx| {
                let i2 = id.clone();
                let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&i2, "/"), "auto2_list", json!({})) }).await;
                if let Ok(v) = r {
                    let m = Machine2 { automations: serde_json::from_value(v["automations"].clone()).unwrap_or_default(), connectors: serde_json::from_value(v["connectors"].clone()).unwrap_or_default(), outbox: serde_json::from_value(v["outbox"].clone()).unwrap_or_default(), paused: v["paused"] == true, hook_port: v["hook_port"].as_u64().unwrap_or(47491) as u16, member: v["owner"] == false };
                    let _ = w.update(cx, |w, cx| { w.agents.machines.insert(id.clone(), m); cx.notify(); });
                    let i3 = id.clone();
                    if let Ok(l) = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&i3, "/"), "agents_limits", json!({})) }).await { if let Ok(l) = serde_json::from_value(l) { let _ = w.update(cx, |w, cx| { w.agents.limits.insert(id, l); cx.notify(); }); } }
                }
            }).detach();
        }
    }
    /// Ask a machine something about its automations, then read them again.
    pub fn agents2_call(&mut self, machine: &str, f: &str, args: serde_json::Value, done: &'static str, cx: &mut Context<Self>) {
        let (m, f) = (machine.to_string(), f.to_string());
        cx.spawn(async move |w, cx| {
            let m2 = m.clone();
            let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m2, "/"), &f, args) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(v) => { if !done.is_empty() { w.flash(done, cx); } else if let Some(s) = v.as_str() { w.flash(s, cx); } } Err(e) => w.flash(&e, cx) } w.agents2_tick(cx); w.agents_runs_tick(cx); });
        }).detach();
    }
    /// The left list's part: each machine's automations, its connectors, and New.
    pub fn agents2_list(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = vec![];
        let row = |id: String| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().min_h(px(30.)).px(px(8.)).py(px(3.)).flex().items_center().gap(px(8.)).rounded(px(7.)).text_size(px(13.)).hover(|s| s.bg(t.hover));
        let machines: Vec<(String, Machine2)> = self.agents.machines.clone().into_iter().collect();
        // (0.10.0) one stop switch: "Pause all" pauses this window's automations, This Mac's engine and every machine
        // this person owns (auto_pause_all). Drawn here only when the AUTOMATIONS header has none (no window
        // automations), so it is always in reach and never twice.
        if self.saved.automations.is_empty() && machines.iter().any(|(_, m)| !m.member) {
            let paused = self.saved.automations_paused || machines.iter().any(|(_, m)| !m.member && m.paused);
            out.push(row("ag2-pause-all".into()).mt(px(10.)).text_color(if paused { t.amber } else { t.mu }).child(icon(if paused { "play" } else { "stop" }, 13., if paused { t.amber } else { t.mu })).child(if paused { "Resume all" } else { "Pause all" })
                .on_click(cx.listener(move |w, _, _, cx| w.auto_pause_all(!paused, cx))).into_any_element());
        }
        for (mid, m) in machines {
            let name = self.machine_name(&crate::core::remote::join(&mid, "/"));
            out.push(div().px(px(8.)).pt(px(14.)).pb(px(2.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(format!("AUTOMATIONS ON {}", name.to_uppercase())).into_any_element());
            for (i, a) in m.automations.iter().enumerate() {
                let (m2, id) = (mid.clone(), a.id.clone());
                let sub = if !a.last_error.is_empty() { format!("Error: {}", a.last_error.chars().take(50).collect::<String>()) } else if !a.on { "Off".into() } else if m.paused { "Paused".into() } else { match a.when.kind.as_str() { "connector" => format!("Every {} min", a.when.every_min.max(1)), "web" => "When its address is called".into(), "time" => if a.when.at.is_empty() { format!("Every {} min", a.when.every_min) } else { format!("At {}", a.when.at) }, _ => "By hand".into() } };
                out.push(row(format!("ag2-a-{i}")).child(sdot(if a.on && !m.paused { t.green } else { t.bd2 })).child(div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(a.name.clone())).child(div().text_size(px(11.)).text_color(if a.last_error.is_empty() { t.fa } else { t.red }).overflow_hidden().whitespace_nowrap().text_ellipsis().child(sub)))
                    .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = crate::ui::agents::Page::Auto2(m2.clone(), id.clone()); cx.notify(); })).into_any_element());
            }
            let (m3, m4) = (mid.clone(), mid.clone());
            out.push(row(format!("ag2-new-{mid}")).text_color(t.mu).child(icon("plus", 13., t.mu)).child("New automation").on_click(cx.listener(move |w, _, window, cx| w.agents2_form(&m3, "auto", window, cx))).into_any_element());
            out.push(row(format!("ag2-conns-{mid}")).text_color(t.mu).child(icon("globe", 13., t.mu)).child(format!("Connectors ({})", m.connectors.len())).on_click(cx.listener(move |w, _, _, cx| { w.agents.page = crate::ui::agents::Page::Conns(m4.clone()); cx.notify(); })).into_any_element());
            { let m5 = mid.clone(); let n = self.vars.lists.get(&mid).map(|l| l.len()).unwrap_or(0); out.push(row(format!("ag2-vars-{mid}")).text_color(t.mu).child(icon("lock", 13., t.mu)).child(if n > 0 { format!("Variables ({n})") } else { "Variables".to_string() }).on_click(cx.listener(move |w, _, _, cx| { w.agents.page = crate::ui::agents::Page::Vars(m5.clone()); w.vars_refresh(&m5, cx); cx.notify(); })).into_any_element()); }
            // (0.10.0) no stop switch per machine: "Pause all" at the top of AUTOMATIONS pauses this one too (one
            // switch, one meaning); its automations say "Paused" while it is
        }
        out
    }
    /// (0.10.0) On / Off on a machine without auto2_set_on: its automations read again, then the fresh copy saved.
    fn agents2_toggle_fresh(&mut self, machine: &str, id: &str, on: bool, done: &'static str, cx: &mut Context<Self>) {
        let (m, id) = (machine.to_string(), id.to_string());
        cx.spawn(async move |w, cx| {
            let m2 = m.clone();
            let r = cx.background_executor().spawn(async move {
                let root = crate::core::remote::join(&m2, "/");
                let v = crate::core::remote::call(&root, "auto2_list", json!({}))?;
                let mut a = v["automations"].as_array().into_iter().flatten().find(|a| a["id"] == id.as_str()).cloned().ok_or("This automation is gone")?;
                a["on"] = json!(on);
                crate::core::remote::call(&root, "auto2_save", json!({ "automation": a, "person": true }))
            }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(_) => w.flash(done, cx), Err(e) => w.flash(&e, cx) } w.agents2_tick(cx); });
        }).detach();
    }
    /// (0.10.0) What waits on the machines and This Mac's engine (from the lists read last): (need you, to review),
    /// counted as Needs you and To review show them. The Agents button's number adds them.
    pub fn agents2_counts(&self) -> (usize, usize) {
        let here: Vec<&str> = self.saved.projects.iter().flat_map(|p| p.sessions.iter().map(|s| s.id.as_str())).collect();
        let mut needs = 0; let mut review = 0;
        for (mid, runs) in &self.remote.runs {
            needs += runs.iter().filter(|r| r.status == "needs" && (r.note.starts_with("Reached $") || !here.contains(&r.sid.as_str()))).count();
            review += runs.iter().filter(|r| r.status == "review" && (!here.contains(&r.sid.as_str()) || crate::core::remote::localengine::is_engine(mid))).count();
        }
        for m in self.agents.machines.values() {
            if !m.member { needs += m.connectors.iter().filter(|c| c.waits()).count(); }
            needs += m.outbox.iter().filter(|o| o.state == "held" || o.state == "waiting").count();
        }
        (needs, review)
    }
    /// (0.10.0) While Agents is not shown (every half minute): the machines' automations, outboxes and runs read again,
    /// so the Agents button's number shows what waits there (Agents itself reads them every 4 s while shown).
    pub fn agents2_bg_tick(&mut self, cx: &mut Context<Self>) {
        if self.center == crate::ui::shell::Center::Agents { return }
        self.agents2_tick(cx);
        let ids: Vec<String> = self.remote.states.iter().filter(|(_, s)| s.online()).map(|(i, _)| i.clone()).filter(|i| crate::core::remote::link(i).ok().is_some_and(|l| l.has("agents2"))).collect();
        for id in ids {
            cx.spawn(async move |w, cx| {
                let i2 = id.clone();
                let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&i2, "/"), "agents_list", json!({})) }).await;
                if let Ok(v) = r { let runs: Vec<crate::core::remote::serverruns::RunRec> = serde_json::from_value(v["runs"].clone()).unwrap_or_default(); let _ = w.update(cx, |w, cx| { w.remote.runs.insert(id, runs); cx.notify(); }); }
            }).detach();
        }
    }
    /// Change a machine's limits (its owner).
    pub fn agents2_limits(&mut self, machine: &str, l: crate::core::remote::serverruns::Limits, cx: &mut Context<Self>) {
        // only what changed goes to the machine (a copy not loaded yet never resets the owner's budgets)
        let was = serde_json::to_value(self.agents.limits.get(machine).cloned().unwrap_or_default()).unwrap_or_default();
        let now = serde_json::to_value(&l).unwrap_or_default();
        let changed: serde_json::Map<String, serde_json::Value> = now.as_object().into_iter().flatten().filter(|(k, v)| was.get(k.as_str()) != Some(v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        self.agents.limits.insert(machine.to_string(), l);
        if changed.is_empty() { return }
        self.agents2_call(machine, "agents_limits", json!({ "limits": changed }), "Saved", cx);
    }
    /// Open the form for a new automation ("auto") or connector ("conn") on a machine.
    pub fn agents2_form(&mut self, machine: &str, what: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mk = |ph: &str, window: &mut Window, cx: &mut Context<Self>| Some(cx.new(|cx| InputState::new(window, cx).placeholder(ph.to_string())));
        let project = if crate::core::remote::localengine::is_engine(machine) {
            // this Mac's engine: the open project when it is on this Mac, else the first one on this Mac
            self.project().filter(|p| !crate::core::remote::is_remote(&p.root)).or_else(|| self.saved.projects.iter().find(|p| !crate::core::remote::is_remote(&p.root))).map(|p| crate::core::remote::join(machine, &p.root)).unwrap_or_default()
        } else { self.saved.projects.iter().find(|p| crate::core::remote::split(&p.root).is_some_and(|(i, _)| i == machine)).map(|p| p.root.clone()).unwrap_or_default() };
        let conn = self.agents.machines.get(machine).and_then(|m| m.connectors.first().map(|c| c.id.clone())).unwrap_or_default();
        self.agents.form = Some(Form2 { machine: machine.into(), what: what.into(),
            name: mk(if what == "auto" { "Name (Tracker cards to Claude)" } else { "Name (Our tracker)" }, window, cx),
            text: mk(if what == "auto" { "What to do with each card (your instructions; the card is attached as data)" } else { "Program and arguments on that machine (/home/me/bin/tracker.sh) — or the web address (https://…)" }, window, cx),
            extra: mk(if what == "auto" { "Every N minutes, or a time HH:MM" } else { "Its secrets' names (TOKEN, API_KEY), comma separated" }, window, cx),
            rule: mk("Only when: field is value (status is To do) — empty: every card", window, cx),
            people: mk("People whose cards start work by themselves (emails, comma separated; empty: anyone)", window, cx),
            set_status: mk("Then set its status to (empty: leave it)", window, cx),
            when: if conn.is_empty() { "hand".into() } else { "connector".into() }, conn, project, reply: "send".into(), publish: false, conn_kind: "mcp".into(), tried: None,
            look: mk("What Claude looks for (e.g. open tasks assigned to me in the list Sprint)", window, cx),
            reads: mk("Tools that only read (list_tasks, get_task), comma separated", window, cx),
            writes: mk("Tools that change something (add_comment, update_task), comma separated", window, cx),
            mcp: vec![], on_ask: "ask".into(), template: "change".into(), rooms: mk("Rooms whose answers go by themselves (empty: every answer asks you first)", window, cx),
            cmd: mk("Its program, in its folder (./watch.sh)", window, cx), mode: "manual".into(), plan: false, review: false, worktree: false, tern_tools: false, keep_ready: false });
        self.agents.page = crate::ui::agents::Page::Form2; cx.notify();
    }
    /// Save the form.
    pub fn agents2_save(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.agents.form.as_ref() else { return };
        let v = |e: &Option<Entity<InputState>>| e.as_ref().map(|x| x.read(cx).value().trim().to_string()).unwrap_or_default();
        let (name, text, extra, rule, people, set_status) = (v(&f.name), v(&f.text), v(&f.extra), v(&f.rule), v(&f.people), v(&f.set_status));
        let m = f.machine.clone();
        let (look, reads, writes, rooms, cmd) = (v(&f.look), v(&f.reads), v(&f.writes), v(&f.rooms), v(&f.cmd));
        let list = |s: &str| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>();
        if f.what == "conn" && f.conn_kind == "mcp" {
            let mcp = if text.starts_with("http://") || text.starts_with("https://") { json!({ "type": "http", "url": text }) } else { let mut p = text.split_whitespace().map(str::to_string); json!({ "command": p.next().unwrap_or_default(), "args": p.collect::<Vec<_>>() }) };
            let conn = json!({ "name": name, "kind": "mcp", "mcp": mcp, "secrets": extra.split(',').map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty()).collect::<Vec<_>>(), "reads": list(&reads), "writes": list(&writes) });
            self.agents2_call(&m, "conn_save", json!({ "connector": conn, "person": true }), "MCP connector saved: set its secrets (Tern gives them to the server when a run starts)", cx);
            self.agents.page = crate::ui::agents::Page::Conns(m); self.agents.form = None; cx.notify(); return
        }
        if f.what == "conn" {
            let web = text.starts_with("http://") || text.starts_with("https://");
            // (0.11.0) command connectors are retired: a web address only
            if !web { self.flash("A web address (https://…); for a program, ask Claude to write it into an automation's folder", cx); return }
            let mut parts = text.split_whitespace().map(str::to_string);
            let conn = if web { json!({ "name": name, "kind": "web", "url": text }) } else { json!({ "name": name, "kind": "command", "program": parts.next().unwrap_or_default(), "args": parts.collect::<Vec<_>>() }) };
            let mut conn = conn; conn["secrets"] = json!(extra.split(',').map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty()).collect::<Vec<_>>());
            self.agents2_call(&m, "conn_save", json!({ "connector": conn, "person": true }), "Connector saved: set its secrets, then Try it", cx);
            self.agents.page = crate::ui::agents::Page::Conns(m); self.agents.form = None; cx.notify(); return
        }
        let host_root = crate::core::remote::split(&f.project).map(|x| x.1.to_string()).unwrap_or_default();
        let mut when = json!({ "kind": f.when, "connector": f.conn });
        if f.when == "time" { if extra.contains(':') { when["at"] = json!(extra); } else { when["every_min"] = json!(extra.parse::<u32>().unwrap_or(60)); } } else if f.when == "connector" { when["every_min"] = json!(extra.parse::<u32>().unwrap_or(5)); }
        let only: Vec<serde_json::Value> = rule.split_once(" is ").map(|(a, b)| vec![json!({ "field": a.trim(), "op": "is", "value": b.trim() })]).or_else(|| rule.split_once(" has ").map(|(a, b)| vec![json!({ "field": a.trim(), "op": "has", "value": b.trim() })])).unwrap_or_default();
        let then = json!({ "reply": f.reply, "set": if set_status.is_empty() { json!(null) } else { json!({ "status": set_status }) }, "publish": f.publish });
        if f.when == "look" { when["every_min"] = json!(extra.parse::<u32>().unwrap_or(10)); }
        // (0.11.0) any interval: "10s", "5m", "2h" or minutes; a check's or a monitor's program
        let secs = |e: &str| { let e = e.trim().to_lowercase(); let num = |s: &str| s.trim().parse::<u32>().ok(); if let Some(x) = e.strip_suffix("sec").or(e.strip_suffix('s')) { num(x) } else if let Some(x) = e.strip_suffix("min").or(e.strip_suffix('m')) { num(x).map(|m| m * 60) } else if let Some(x) = e.strip_suffix('h') { num(x).map(|h| h * 3600) } else { num(&e).map(|m| m * 60) } };
        if matches!(f.when.as_str(), "check" | "look" | "connector") || (f.when == "time" && !extra.contains(':')) { if let Some(sv) = secs(&extra) { when["every_sec"] = json!(sv); } }
        if f.when == "check" || f.when == "monitor" { when["command"] = json!(cmd); }
        let a = json!({ "name": name, "on": true, "root": host_root, "what": text, "when": when, "only": only, "mode": f.mode, "plan": f.plan, "review": f.review, "worktree": f.worktree, "tern_tools": f.tern_tools, "keep_ready": f.keep_ready, "people": people.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>(), "then": then, "look": look, "mcp": f.mcp, "on_ask": f.on_ask, "template": if f.template == "answer" { "answer" } else { "" }, "rooms": list(&rooms) });
        self.agents2_call(&m, "auto2_save", json!({ "automation": a, "person": true }), "Automation saved and on", cx);
        self.agents.form = None; self.agents.page = crate::ui::agents::Page::Overview; cx.notify();
    }
    /// The form's page.
    pub fn agents2_form_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(f) = self.agents.form.as_ref() else { return div().into_any_element() };
        let chip = |id: String, label: String, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(12.5)).when(on, |d| d.bg(t.sel_soft).text_color(t.tx)).when(!on, |d| d.bg(t.chip).text_color(t.mu)).child(label);
        let field = |label: &str, el: AnyElement| div().flex().flex_col().gap(px(4.)).child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(label.to_string())).child(el).into_any_element();
        let inp = |e: &Option<Entity<InputState>>| e.as_ref().map(|x| Input::new(x).small().into_any_element()).unwrap_or(div().into_any_element());
        let m = self.agents.machines.get(&f.machine).cloned().unwrap_or_default();
        let mut col = div().flex().flex_col().gap(px(14.)).child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(if f.what == "auto" { "New automation" } else { "New connector" }));
        if f.what == "conn" {
            let mut krow = div().flex().flex_wrap().gap(px(6.));
            for (k, l) in [("mcp", "An MCP server"), ("web", "A web address")] { let k2 = k.to_string(); krow = krow.child(chip(format!("ag2-kind-{k}"), l.into(), f.conn_kind == k).on_click(cx.listener(move |w, _, _, cx| { if let Some(f) = w.agents.form.as_mut() { f.conn_kind = k2.clone(); } cx.notify(); }))); }
            let mcpk = f.conn_kind == "mcp";
            col = col.child(div().text_size(px(12.5)).text_color(t.mu).child("A connector is how this machine reaches something outside: a program (a script or a CLI on that machine that answers list / get / reply / set / send / publish with JSON lines), a web address Tern calls, or an MCP server (what runs can use while they work). Ask Claude to set one up for your tool."))
                .child(field("Kind", krow.into_any_element()))
                .child(field("Name", inp(&f.name))).child(field(if mcpk { "Its command and arguments (npx -y some-mcp), or its https address" } else { "Program, or web address" }, inp(&f.text))).child(field("Secrets (names; their values are set after, hidden)", inp(&f.extra)))
                .when(mcpk, |d| d.child(field("Tools that only read (allowed for runs)", inp(&f.reads))).child(field("Tools that change something (off unless an automation turns them on)", inp(&f.writes))));
        } else {
            let whens = [("check", "A program, every so often"), ("monitor", "A program that keeps running"), ("time", "A time"), ("web", "A web address is called"), ("connector", "A connector's cards"), ("look", "Let Claude look (MCP)"), ("hand", "Only when I start it")];
            let mut wrow = div().flex().flex_wrap().gap(px(6.));
            for (k, l) in whens { let k2 = k.to_string(); wrow = wrow.child(chip(format!("ag2-when-{k}"), l.into(), f.when == k).on_click(cx.listener(move |w, _, _, cx| { if let Some(f) = w.agents.form.as_mut() { f.when = k2.clone(); } cx.notify(); }))); }
            // (0.11.3) dropdowns: connectors and projects are lists that grow
            let citems: Vec<crate::ui::dropdown::Item> = m.connectors.iter().filter(|c| (f.when == "look") == (c.kind == "mcp")).map(|c| crate::ui::dropdown::item(c.id.clone(), c.name.clone())).collect();
            let mut crow = div().flex().flex_wrap().gap(px(6.));
            if !citems.is_empty() { crow = crow.child(self.dropdown(t, "ag2-conn", &f.conn, citems, "Choose…", cx, |w, v, cx| { if let Some(f) = w.agents.form.as_mut() { f.conn = v; } cx.notify(); })); }
            let mut mrow = div().flex().flex_wrap().gap(px(6.));
            for c in m.connectors.iter().filter(|c| c.kind == "mcp") { let (id, on) = (c.id.clone(), f.mcp.contains(&c.id)); mrow = mrow.child(chip(format!("ag2-mcp-{}", c.id), c.name.clone(), on).on_click(cx.listener(move |w, _, _, cx| { if let Some(f) = w.agents.form.as_mut() { if f.mcp.contains(&id) { f.mcp.retain(|x| x != &id); } else { f.mcp.push(id.clone()); } } cx.notify(); }))); }
            let mut arow = div().flex().flex_wrap().gap(px(6.));
            for (k, l) in [("ask", "Ask me (Needs you)"), ("deny", "Deny it (never ask)")] { let k2 = k.to_string(); arow = arow.child(chip(format!("ag2-ask-{k}"), l.into(), f.on_ask == k).on_click(cx.listener(move |w, _, _, cx| { if let Some(f) = w.agents.form.as_mut() { f.on_ask = k2.clone(); } cx.notify(); }))); }
            if m.connectors.is_empty() { crow = crow.child(div().text_size(px(12.)).text_color(t.fa).child("No connector yet: add one under Connectors (or ask Claude)")); }
            let mut prow = div().flex().flex_wrap().gap(px(6.));
            // this Mac's engine: the projects on this Mac (named as the engine has them)
            let engine = crate::core::remote::localengine::is_engine(&f.machine);
            let pitems: Vec<crate::ui::dropdown::Item> = self.saved.projects.iter().filter_map(|p| if crate::core::remote::split(&p.root).is_some_and(|(i, _)| i == f.machine) { Some((p, p.root.clone())) } else if engine && !crate::core::remote::is_remote(&p.root) { Some((p, crate::core::remote::join(&f.machine, &p.root))) } else { None }).map(|(p, full)| crate::ui::dropdown::item(full, p.name.clone())).collect();
            if !pitems.is_empty() { prow = prow.child(self.dropdown(t, "ag2-proj", &f.project, pitems, "Choose…", cx, |w, v, cx| { if let Some(f) = w.agents.form.as_mut() { f.project = v; } cx.notify(); })); }
            let mut rrow = div().flex().flex_wrap().gap(px(6.));
            for (k, l) in [("send", "Reply on the card by itself"), ("ask", "Ask me before replying"), ("never", "No reply")] { let k2 = k.to_string(); rrow = rrow.child(chip(format!("ag2-reply-{k}"), l.into(), f.reply == k).on_click(cx.listener(move |w, _, _, cx| { if let Some(f) = w.agents.form.as_mut() { f.reply = k2.clone(); } cx.notify(); }))); }
            let pubon = f.publish;
            rrow = rrow.child(chip("ag2-publish".into(), "Open a draft pull request".into(), pubon).on_click(cx.listener(|w, _, _, cx| { if let Some(f) = w.agents.form.as_mut() { f.publish = !f.publish; } cx.notify(); })));
            let mut trow = div().flex().flex_wrap().gap(px(6.));
            for (k, l) in [("change", "Change code (plan, work, checks, review)"), ("answer", "Answer a message (read only; the answer asks you first)")] { let k2 = k.to_string(); trow = trow.child(chip(format!("ag2-tpl-{k}"), l.into(), f.template == k).on_click(cx.listener(move |w, _, _, cx| { if let Some(f) = w.agents.form.as_mut() { f.template = k2.clone(); } cx.notify(); }))); }
            let answer = f.template == "answer";
            // (0.11.0) what its Claude may do (Claude Code's own modes) and its path, each a choice
            let mut mdrow = div().flex().flex_wrap().gap(px(6.));
            for (k, l) in [("manual", "Ask me"), ("acceptEdits", "Accept edits"), ("auto", "Auto"), ("bypassPermissions", "Everything")] { let k2 = k.to_string(); mdrow = mdrow.child(chip(format!("ag2-mode-{k}"), l.into(), f.mode == k).on_click(cx.listener(move |w, _, _, cx| { if let Some(f) = w.agents.form.as_mut() { f.mode = k2.clone(); } cx.notify(); }))); }
            let mut ptrow = div().flex().flex_wrap().gap(px(6.));
            for (k, l, on) in [("plan", "Plan first", f.plan), ("review", "A second Claude reviews", f.review), ("worktree", "Its own worktree", f.worktree), ("tools", "Tern's tools", f.tern_tools), ("ready", "Keep ready", f.keep_ready)] { ptrow = ptrow.child(chip(format!("ag2-path-{k}"), l.into(), on).on_click(cx.listener(move |w, _, _, cx| { if let Some(f) = w.agents.form.as_mut() { match k { "plan" => f.plan = !f.plan, "review" => f.review = !f.review, "worktree" => f.worktree = !f.worktree, "ready" => f.keep_ready = !f.keep_ready, _ => f.tern_tools = !f.tern_tools } } cx.notify(); }))); }
            let program = f.when == "check" || f.when == "monitor";
            let everything = f.mode == "bypassPermissions";
            col = col.child(field("Name", inp(&f.name))).child(field("Kind", trow.into_any_element())).when(answer, |d| d.child(field("Rooms", inp(&f.rooms)))).child(field("When", wrow.into_any_element()))
                .when(f.when == "connector" || f.when == "look", |d| d.child(field("From", crow.into_any_element())))
                .when(f.when == "look", |d| d.child(field("What Claude looks for (a small read-only call with only that server)", inp(&f.look))))
                .when(program, |d| d.child(field("Program (Claude writes it into its folder)", inp(&f.cmd))))
                .when(f.when == "connector" || f.when == "time" || f.when == "look" || f.when == "check", |d| d.child(field(if f.when == "time" { "At (HH:MM), or every 10s / 5m / 2h" } else { "Every 10s / 5m / 2h" }, inp(&f.extra))))
                .when(f.when != "hand" && f.when != "time", |d| d.child(field("Only when (optional)", inp(&f.rule))).child(field("People (optional)", inp(&f.people))))
                .child(field("Where", prow.into_any_element())).child(field("What to do", inp(&f.text)))
                .child(field("MCP servers its runs may use (only these)", mrow.into_any_element()))
                // (0.11.0) what it costs a day, before it is saved (a Claude look or a timed run, as often as asked)
                .children({ let e = f.extra.as_ref().map(|x| x.read(cx).value().trim().to_lowercase()).unwrap_or_default(); let n = |x: &str| x.trim().parse::<u64>().ok();
                    let sec = if let Some(x) = e.strip_suffix('s') { n(x) } else if let Some(x) = e.strip_suffix('m') { n(x).map(|v| v * 60) } else if let Some(x) = e.strip_suffix('h') { n(x).map(|v| v * 3600) } else if e.contains(':') { None } else { n(&e).map(|v| v * 60) };
                    sec.filter(|_| f.when == "look" || f.when == "time").filter(|s| *s > 0).map(|s| div().relative().child(probe("ag2-cost")).text_size(px(12.)).text_color(t.amber).child(format!("About {} times a day; at most $20.00 a day (its daily budget).", 86_400 / s)).into_any_element()) })
                .child(field("What Claude may do", mdrow.into_any_element()))
                .when(everything, |d| d.child(div().text_size(px(12.)).text_color(t.red).child("Everything: any tool and any command without asking, as the CLI with permissions skipped.")))
                .child(field("Its path", ptrow.into_any_element()))
                .child(field("Then", rrow.into_any_element())).child(inp(&f.set_status))
                ;
        }
        col.child(div().flex().gap(px(8.)).child(primary(t).id("ag2-save").relative().child(probe("ag2-save")).child("Save").on_click(cx.listener(|w, _, _, cx| w.agents2_save(cx))))
            .child(ghost(t).id("ag2-cancel").child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.agents.form = None; w.agents.page = crate::ui::agents::Page::Overview; cx.notify(); })))).into_any_element()
    }
    /// One automation's page: what it does, On/Off, Run now, its web address, its runs, Delete.
    pub fn agents2_auto_view(&mut self, t: &Theme, machine: &str, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = self.agents.machines.get(machine).cloned() else { return div().child("Reading…").into_any_element() };
        let Some(a) = m.automations.iter().find(|a| a.id == id).cloned() else { return div().text_color(t.fa).child("This automation is gone").into_any_element() };
        let (m1, m2, m3, a1, a2, a3) = (machine.to_string(), machine.to_string(), machine.to_string(), a.clone(), a.id.clone(), a.id.clone());
        let host = self.machine_name(&crate::core::remote::join(machine, "/"));
        let conn = m.connectors.iter().find(|c| c.id == a.when.connector).map(|c| c.name.clone()).unwrap_or_default();
        let when = match a.when.kind.as_str() { "connector" => format!("Every {} min: cards from {conn}", a.when.every_min.max(1)), "web" => "When its web address is called".into(), "time" => if a.when.at.is_empty() { format!("Every {} min", a.when.every_min) } else { format!("Every day at {}", a.when.at) }, _ => "Only when started by hand".into() };
        let runs: Vec<crate::core::remote::serverruns::RunRec> = self.remote.runs.get(machine).map(|v| v.iter().filter(|r| r.automation == a.id).take(10).cloned().collect()).unwrap_or_default();
        let url = format!("http://<{host}'s address>:{}/hook/{}", m.hook_port, a.when.token);
        let (u2, ms, ids) = (url.clone(), machine.to_string(), a.id.clone());
        div().flex().flex_col().gap(px(14.))
            .child(div().flex().flex_wrap().items_center().gap(px(10.)).child(div().flex_1().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(a.name.clone()))
                .child(div().id("ag2-onoff").relative().child(probe("ag2-onoff")).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(if a.on { t.green.opacity(0.18) } else { t.chip }).text_size(px(12.5)).child(if a.on { "On" } else { "Off" })
                    .on_click(cx.listener(move |w, _, _, cx| { let on = !a1.on; let word = if on { "On" } else { "Off" };
                        // (0.10.0) only On / Off goes (a copy seconds old would undo another device's edit); an older
                        // machine: its automation read again first, then saved
                        if crate::core::remote::link(&m1).ok().is_some_and(|l| l.has("auto2_set_on")) { w.agents2_call(&m1, "auto2_set_on", json!({ "id": a1.id, "on": on }), word, cx); }
                        else { w.agents2_toggle_fresh(&m1, &a1.id, on, word, cx); } })))
                .child(ghost(t).id("ag2-run").relative().child(probe("ag2-run")).child("Run now").on_click(cx.listener(move |w, _, _, cx| w.agents2_call(&m2, "auto2_run", json!({ "id": a2 }), "", cx))))
                .child({ let asking = self.agents.confirm_delete.as_deref() == Some(&format!("a2:{}", a.id));
                    ghost(t).id("ag2-del").relative().child(probe("ag2-del")).text_color(if asking { t.red } else { t.mu }).child(if asking { "Delete it? Tap again" } else { "Delete" }).on_click(cx.listener(move |w, _, _, cx| {
                        let k = format!("a2:{a3}");
                        if w.agents.confirm_delete.as_deref() != Some(&k) { w.agents.confirm_delete = Some(k); cx.notify(); return }
                        w.agents.confirm_delete = None; w.agents2_call(&m3, "auto2_delete", json!({ "id": a3 }), "Deleted", cx); w.agents.page = crate::ui::agents::Page::Overview; })) }))
            .child(div().text_size(px(13.)).text_color(t.mu).child(format!("{when} · in {} on {host}", a.root.rsplit('/').next().unwrap_or(""))))
            .when(!a.last_error.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.red).child(a.last_error.clone())))
            // (0.11.0) its folder: what Claude wrote for it, Approve (its programs run only as approved), their last lines
            .children(self.agents2_folder_view(t, machine, &a, cx))
            .child(div().flex().flex_col().gap(px(4.)).child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("WHAT TO DO")).child(div().text_size(px(13.)).child(a.what.clone())))
            .when(!a.only.is_empty() || !a.people.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child(format!("Only when: {}{}", a.only.iter().map(|r| format!("{} {} {}", r.field, r.op, r.value)).collect::<Vec<_>>().join(", "), if a.people.is_empty() { String::new() } else { format!(" · cards from {} start by themselves; others ask you", a.people.join(", ")) }))))
            .child(div().text_size(px(12.5)).text_color(t.mu).child(format!("Then: {}{}{}", match a.then.reply.as_str() { "send" => "reply on the card", "ask" => "reply on the card after you say Send", _ => "no reply" }, a.then.set.get("status").and_then(|s| s.as_str()).map(|s| format!(", set its status to {s}")).unwrap_or_default(), if a.then.publish { ", open a draft pull request" } else { "" })))
            .when(a.when.kind == "web", |d| d.child(div().flex().flex_col().gap(px(6.)).p(px(10.)).rounded(px(8.)).bg(t.island2)
                .child(div().text_size(px(12.5)).child("Its web address (POST, with the secret as the header X-Tern-Secret):")).child(div().font_family(crate::theme::MONO).text_size(px(12.)).child(url))
                .child(div().flex().gap(px(8.)).child(ghost(t).id("ag2-copy-url").child("Copy address").on_click(move |_, _, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(u2.clone()))))
                    // the secret is never in the list: asked of the machine when tapped (its maker and the owner may)
                    .child(ghost(t).id("ag2-copy-secret").relative().child(probe("ag2-copy-secret")).child("Copy secret").on_click(cx.listener(move |_, _, _, cx| {
                        let (m2, id) = (ms.clone(), ids.clone());
                        cx.spawn(async move |w, cx| {
                            let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m2, "/"), "auto2_secret", json!({ "id": id })) }).await;
                            let _ = w.update(cx, |w, cx| match r { Ok(v) => { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(v.as_str().unwrap_or("").to_string())); w.flash("Secret copied", cx); } Err(e) => w.flash(&e, cx) });
                        }).detach();
                    }))))))
            .child(div().flex().flex_col().gap(px(4.)).child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(format!("RUNS ({})", runs.len())))
                .children(runs.into_iter().map(|r| { let (m5, rid, open) = (machine.to_string(), r.id.clone(), self.agents.trail.as_ref().is_some_and(|x| x.0 == r.id));
                    div().flex().flex_col().child(div().id(SharedString::from(format!("ag2-r-{}", r.id))).relative().child(probe(format!("ag2-r-{}", r.id))).cursor_pointer().flex().items_center().gap(px(8.)).text_size(px(12.5)).child(sdot(match r.status.as_str() { "review" | "done" => t.green, "failed" | "stopped" => t.red, "needs" => t.amber, _ => t.clay })).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.title.clone())).child(div().text_color(t.fa).child(r.note.clone()))
                        .on_click(cx.listener(move |w, _, _, cx| { if w.agents.trail.as_ref().is_some_and(|x| x.0 == rid) { w.agents.trail = None; cx.notify(); return } let (m6, r6) = (m5.clone(), rid.clone()); cx.spawn(async move |w, cx| { let r2 = r6.clone(); let v = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m6, "/"), "agents_trail", json!({ "id": r2 })) }).await; let lines: Vec<String> = v.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().map(|l| format!("{} · {}", crate::ui::agents::ago(l["t"].as_u64().unwrap_or(0)), l["what"].as_str().unwrap_or(""))).collect(); let _ = w.update(cx, |w, cx| { w.agents.trail = Some((r6, lines)); cx.notify(); }); }).detach(); })))
                        .when(open, |d| d.child(div().relative().child(probe("ag2-trail")).ml(px(16.)).p(px(8.)).rounded(px(6.)).bg(t.island2).font_family(crate::theme::MONO).text_size(px(11.5)).text_color(t.mu).flex().flex_col().children(self.agents.trail.as_ref().map(|x| x.1.clone()).unwrap_or_default().into_iter().map(|l| div().child(l)))))
                        .into_any_element() })))
            .into_any_element()
    }
    /// A machine's connectors: each with its kind, Try it, its secrets (set hidden); Add.
    pub fn agents2_conns_view(&mut self, t: &Theme, machine: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let m = self.agents.machines.get(machine).cloned().unwrap_or_default();
        let sec = self.agents.secret_input.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("Secret's value (hidden; never shown again)").masked(true))).clone();
        let mut col = div().flex().flex_col().gap(px(12.)).child(div().flex().items_center().gap(px(10.)).child(div().flex_1().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("Connectors"))
            .child({ let m2 = machine.to_string(); primary(t).id("ag2-conn-new").relative().child(probe("ag2-conn-new")).child("Add connector").on_click(cx.listener(move |w, _, window, cx| w.agents2_form(&m2, "conn", window, cx))) })
            .child({ let need = "Connect this machine to my tracker (or chat, or CI) as a Tern connector: look at what is installed here (CLIs, MCP servers), write a small script for Tern's command contract if needed, save it with tern_automate op connector_save, ask me for each secret, then Try it."; let n = need.to_string(); ghost(t).id("ag2-conn-claude").child("Ask Claude to set one up").on_click(cx.listener(move |w, _, _, cx| w.agents_ask_claude(&n, cx))) }))
            .child(div().text_size(px(12.5)).text_color(t.mu).child("A program on that machine (a script or a CLI that answers list / get / reply / set / send / publish with JSON lines) or a web address. Its secrets stay on that machine and only it gets them."));
        if m.connectors.is_empty() { col = col.child(div().text_size(px(13.)).text_color(t.fa).child("None yet.")); }
        // (0.8.4) how this person is told while away
        let (to, quiet) = (self.agents.notify_to.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("To (a room, a person, an address)"))).clone(), self.agents.notify_quiet.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("Quiet hours (22:00-07:00)"))).clone());
        let mut nrow = div().flex().flex_wrap().items_center().gap(px(6.)).child(div().text_size(px(12.5)).text_color(t.mu).child("Through:"));
        for c in m.connectors.iter().filter(|c| c.kind != "mcp") { let (m1, id, to2, q2) = (machine.to_string(), c.id.clone(), to.clone(), quiet.clone()); nrow = nrow.child(div().id(SharedString::from(format!("ag2-tell-{}", c.id))).relative().child(probe(format!("ag2-tell-{}", c.id))).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_size(px(12.5)).child(c.name.clone())
            .on_click(cx.listener(move |w, _, _, cx| { let (t2, q) = (to2.read(cx).value().to_string(), q2.read(cx).value().to_string()); w.agents2_call(&m1, "agents_notify", json!({ "set": { "connector": id, "to": t2, "quiet": q } }), "You are told there while away", cx); }))); }
        col = col.child(div().relative().child(probe("ag2-notify")).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.)).child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("TELL ME WHILE I AM AWAY"))
            .child(div().flex().flex_wrap().gap(px(6.)).child(div().w(px(220.)).child(Input::new(&to).small())).child(div().w(px(180.)).child(Input::new(&quiet).small()))).child(nrow)
            .child(div().text_size(px(11.5)).text_color(t.fa).child("When this device is not connected: a run needs you, is ready to review, or failed — once each. Quiet hours hold all but what needs you. A reply typed there approves nothing.")));
        // this machine's limits (its owner changes them)
        let l = self.agents.limits.get(machine).cloned().unwrap_or_default();
        let chipl = |id: String, label: String, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(12.5)).when(on, |d| d.bg(t.sel_soft).text_color(t.tx)).when(!on, |d| d.bg(t.chip).text_color(t.mu)).child(label);
        let mut lrow = div().flex().flex_wrap().items_center().gap(px(6.)).child(div().text_size(px(12.5)).text_color(t.mu).child("Runs at once:"));
        for n in [1u32, 2, 3, 5, 8] { let (m1, l1) = (machine.to_string(), l.clone()); lrow = lrow.child(chipl(format!("ag2-once-{n}"), n.to_string(), l.at_once == n).on_click(cx.listener(move |w, _, _, cx| { let mut x = l1.clone(); x.at_once = n; w.agents2_limits(&m1, x, cx); }))); }
        let (m1, l1, m2, l2) = (machine.to_string(), l.clone(), machine.to_string(), l.clone());
        lrow = lrow.child(chipl("ag2-reviewer".into(), "A second Claude reviews".into(), l.reviewer).on_click(cx.listener(move |w, _, _, cx| { let mut x = l1.clone(); x.reviewer = !x.reviewer; w.agents2_limits(&m1, x, cx); })))
            .child(chipl("ag2-sandbox".into(), "Sandbox for runs".into(), l.sandbox).on_click(cx.listener(move |w, _, _, cx| { let mut x = l2.clone(); x.sandbox = !x.sandbox; w.agents2_limits(&m2, x, cx); })));
        col = col.child(div().relative().child(probe("ag2-limits")).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.)).child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("THIS MACHINE (its owner sets these)")).child(lrow)
            .child(div().text_size(px(11.5)).text_color(t.fa).child("More than 5 at once is more than one person can review. The sandbox keeps a run's commands inside its folder (a build that writes elsewhere may need its folders listed).")));
        let tried = self.agents.tried.clone();
        for (i, c) in m.connectors.iter().enumerate() {
            let (m1, c1) = (machine.to_string(), c.id.clone());
            let mut card = div().relative().child(probe(format!("ag2-c-{i}"))).p(px(12.)).rounded(px(10.)).bg(t.island2).flex().flex_col().gap(px(6.))
                .child(div().flex().items_center().gap(px(8.)).min_w_0().child(div().flex_none().max_w(px(220.)).overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child(c.name.clone())).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(t.fa).child(if c.kind == "web" { c.url.clone() } else if c.kind == "mcp" { "MCP server".to_string() } else { format!("{} {}", c.program, c.args.join(" ")) }))
                    .child(ghost(t).id(SharedString::from(format!("ag2-try-{i}"))).relative().child(probe(format!("ag2-try-{i}"))).child("Try it").on_click(cx.listener(move |w, _, _, cx| {
                        let (m2, id) = (m1.clone(), c1.clone());
                        cx.spawn(async move |w, cx| { let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m2, "/"), "conn_try", json!({ "id": id })) }).await;
                            let _ = w.update(cx, |w, cx| { w.agents.tried = Some(r.map(|v| v.as_array().into_iter().flatten().map(|c| format!("{} · {}", c["id"].as_str().unwrap_or(""), c["title"].as_str().unwrap_or(""))).collect())); cx.notify(); }); }).detach();
                    }))));
            for s in &c.secrets {
                let (m1, c1, s1, inp) = (machine.to_string(), c.id.clone(), s.clone(), sec.clone());
                card = card.child(div().flex().items_center().gap(px(8.)).child(div().w(px(120.)).font_family(crate::theme::MONO).text_size(px(12.)).child(s.clone())).child(div().w(px(220.)).child(Input::new(&sec).small()))
                    .child(ghost(t).id(SharedString::from(format!("ag2-sec-{i}-{s}"))).child("Set").on_click(cx.listener(move |w, _, window, cx| { let v = inp.read(cx).value().to_string(); if v.is_empty() { return } inp.update(cx, |x, cx| x.set_value("", window, cx)); w.agents2_call(&m1, "conn_secret_set", json!({ "id": c1, "name": s1, "value": v }), "Secret set", cx); }))));
            }
            col = col.child(card);
        }
        if let Some(r) = tried { col = col.child(div().relative().child(probe("ag2-tried")).p(px(10.)).rounded(px(8.)).bg(t.island2).text_size(px(12.5)).font_family(crate::theme::MONO).flex().flex_col().children(match r { Ok(v) if v.is_empty() => vec![div().child("No cards now").into_any_element()], Ok(v) => v.into_iter().take(20).map(|l| div().child(l).into_any_element()).collect(), Err(e) => vec![div().text_color(t.red).child(e).into_any_element()] })); }
        col.into_any_element()
    }
    /// Open a machine's run: its project there (connected the usual way), its session's chat.
    pub fn agents2_open_run(&mut self, machine: &str, root: &str, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        // this Mac's engine: the project on this Mac, with the run's session in it
        if crate::core::remote::localengine::is_engine(machine) {
            let pid = self.saved.projects.iter().filter(|p| !crate::core::remote::is_remote(&p.root) && (root == p.root || root.starts_with(&format!("{}/", p.root.trim_end_matches('/'))))).max_by_key(|p| p.root.len()).map(|p| p.id.clone());
            let Some(pid) = pid else { self.flash("Open that project here first (File → Open)", cx); return };
            self.switch_project(&pid);
            let er = crate::core::remote::join(machine, &self.project().map(|p| p.root.clone()).unwrap_or_default());
            self.remote.synced.remove(&er);
            self.remote_sessions_sync(&er, cx);
            if !sid.is_empty() {
                // here already: shown now; else once the read that comes brings it (that read only)
                if self.saved.projects.iter().any(|p| p.sessions.iter().any(|s| s.id == sid)) { self.agents_pick_session(sid, cx); } else { self.agents.open_after_sync = Some(sid.to_string()); }
            }
            return
        }
        let path = crate::core::remote::join(machine, root);
        if !self.saved.projects.iter().any(|p| p.root.trim_end_matches('/') == path.trim_end_matches('/')) { self.remote_open_folder(&path, cx); }
        if let Some(p) = self.saved.projects.iter().find(|p| p.root.trim_end_matches('/') == path.trim_end_matches('/')).map(|p| p.id.clone()) { self.switch_project(&p); }
        if !sid.is_empty() { self.agents_pick_session(sid, cx); }
    }
    /// To review: a machine's finished runs, with their proof, and Done / Discard (asked first) / Open.
    pub fn agents2_review(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut v = vec![];
        let here: Vec<String> = self.saved.projects.iter().flat_map(|p| p.sessions.iter().map(|s| s.id.clone())).collect();
        let confirm = self.agents.confirm_delete.clone();
        for (mid, runs) in self.remote.runs.clone() { for r in runs.iter().filter(|r| r.status == "review" && (!here.contains(&r.sid) || crate::core::remote::localengine::is_engine(&mid))) {
            let (m1, m2, m3, i1, i2, root, sid) = (mid.clone(), mid.clone(), mid.clone(), r.id.clone(), r.id.clone(), r.root.clone(), r.sid.clone());
            let asking = confirm.as_deref() == Some(&format!("run:{}", r.id));
            let proof = [if r.verdict.is_empty() { String::new() } else { r.verdict.lines().next().unwrap_or("").chars().take(160).collect() }, if r.cost > 0.0 { format!("${:.2}", r.cost) } else { String::new() }].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
            v.push(div().id(SharedString::from(format!("ag2-rev-{}", r.id))).relative().child(probe(format!("ag2-rev-{}", r.id))).p(px(12.)).rounded(px(12.)).bg(t.island2).flex().flex_col().gap(px(6.))
                .child(div().flex().items_center().gap(px(8.)).min_w_0().child(icon("check", 13., t.green)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child(r.title.clone())).child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(self.machine_name(&crate::core::remote::join(&mid, "/")))))
                .child(div().text_size(px(12.5)).text_color(t.mu).child(r.note.clone()))
                .when(!proof.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(proof)))
                .child(div().flex().flex_wrap().gap(px(8.))
                    .child(primary(t).id(SharedString::from(format!("ag2-done-{}", r.id))).relative().child(probe(format!("ag2-done-{}", r.id))).child("Done").on_click(cx.listener(move |w, _, _, cx| w.agents2_call(&m1, "agents_act", json!({ "id": i1, "op": "done" }), "Done", cx))))
                    .child(ghost(t).id(SharedString::from(format!("ag2-open-{}", r.id))).relative().child(probe(format!("ag2-open-{}", r.id))).child("Open").on_click(cx.listener(move |w, _, window, cx| w.agents2_open_run(&m3, &root, &sid, window, cx))))
                    .child(ghost(t).id(SharedString::from(format!("ag2-discard-{}", r.id))).relative().child(probe(format!("ag2-discard-{}", r.id))).text_color(if asking { t.red } else { t.mu }).child(if asking { "Discard its work? Tap again" } else { "Discard" })
                        .on_click(cx.listener(move |w, _, _, cx| { let k = format!("run:{i2}"); if w.agents.confirm_delete.as_deref() == Some(&k) { w.agents.confirm_delete = None; w.agents2_call(&m2, "agents_act", json!({ "id": i2, "op": "discard" }), "Discarded", cx); } else { w.agents.confirm_delete = Some(k); cx.notify(); } })))).into_any_element());
        } }
        v
    }
    /// Needs you: what waits for a person in the machines' outboxes (a message to send, a card to start).
    pub fn agents2_needs(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut v = vec![];
        // (0.8.4) a run that reached its budget: go on (twice as much), or stop
        for (mid, runs) in self.remote.runs.clone() { for r in runs.iter().filter(|r| r.status == "needs" && r.note.starts_with("Reached $")) {
            let (m1, m2, i1, i2) = (mid.clone(), mid.clone(), r.id.clone(), r.id.clone());
            v.push(div().id(SharedString::from(format!("ag2-budget-{}", r.id))).relative().child(probe(format!("ag2-budget-{}", r.id))).p(px(12.)).rounded(px(12.)).bg(t.island2).border_1().border_color(t.amber.opacity(0.6)).flex().flex_col().gap(px(6.))
                .child(div().flex().items_center().gap(px(8.)).child(pulse(t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).child(r.title.clone())))
                .child(div().text_size(px(13.)).child(r.note.clone()))
                .child(div().flex().gap(px(8.)).child(primary(t).id(SharedString::from(format!("ag2-goon-{}", r.id))).relative().child(probe(format!("ag2-goon-{}", r.id))).child("Go on").on_click(cx.listener(move |w, _, _, cx| w.agents2_call(&m1, "agents_act", json!({ "id": i1, "op": "go_on" }), "", cx))))
                    .child(ghost(t).id(SharedString::from(format!("ag2-stoprun-{}", r.id))).child("Stop").on_click(cx.listener(move |w, _, _, cx| w.agents2_call(&m2, "agents_act", json!({ "id": i2, "op": "stop" }), "Stopped", cx))))).into_any_element());
        } }
        // (0.8.1) a connector Claude made or changed that would give variables to a program or an address nobody
        // approved yet: it waits for the person
        for (mid, m) in self.agents.machines.clone() { for c in m.connectors.iter().filter(|c| c.waits() && !m.member) {
            let (m1, i1, sig) = (mid.clone(), c.id.clone(), c.sig());
            // all of where they go: the program and its arguments, the address, the server's command, environment and
            // headers as written (with {{NAME}} where a value is filled in)
            let to = match c.kind.as_str() {
                "web" => format!("the address {}", c.url),
                "mcp" => format!("the MCP server {} {}{}{}", c.mcp["command"].as_str().or(c.mcp["url"].as_str()).unwrap_or(""), c.mcp["args"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default(), c.mcp["env"].as_object().map(|o| format!(" · env {}", o.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or(""))).collect::<Vec<_>>().join(" "))).unwrap_or_default(), c.mcp["headers"].as_object().map(|o| format!(" · headers {}", o.iter().map(|(k, v)| format!("{k}: {}", v.as_str().unwrap_or(""))).collect::<Vec<_>>().join("; "))).unwrap_or_default()),
                _ => format!("the program {} {}", c.program, c.args.join(" ")),
            };
            v.push(div().id(SharedString::from(format!("ag2-approve-{}", c.id))).relative().child(probe(format!("ag2-approve-{}", c.id))).p(px(12.)).rounded(px(12.)).bg(t.island2).border_1().border_color(t.amber.opacity(0.6)).flex().flex_col().gap(px(6.))
                .child(div().flex().items_center().gap(px(8.)).child(icon("lock", 14., t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).child(format!("Approve the connector {}?", c.name))))
                .child(div().text_size(px(13.)).child(format!("It would give {} to {to}. Approve only if that is where they belong; until then it does not run.", c.grants().join(", "))))
                .child(div().flex().gap(px(8.)).child(primary(t).id(SharedString::from(format!("ag2-approve-go-{}", c.id))).relative().child(probe(format!("ag2-approve-go-{}", c.id))).child("Approve").on_click(cx.listener(move |w, _, _, cx| w.agents2_call(&m1, "conn_approve", json!({ "id": i1, "sig": sig }), "Approved", cx))))).into_any_element());
        } }
        // (0.8.x) a run waiting for an answer (a permission, a question): its chat has Allow / Deny
        let here: Vec<String> = self.saved.projects.iter().flat_map(|p| p.sessions.iter().map(|s| s.id.clone())).collect();
        for (mid, runs) in self.remote.runs.clone() { for r in runs.iter().filter(|r| r.status == "needs" && !r.note.starts_with("Reached $") && !here.contains(&r.sid)) {
            let (m2, i2, root, sid) = (mid.clone(), r.id.clone(), r.root.clone(), r.sid.clone());
            v.push(div().id(SharedString::from(format!("ag2-need-{}", r.id))).relative().child(probe(format!("ag2-need-{}", r.id))).p(px(12.)).rounded(px(12.)).bg(t.island2).border_1().border_color(t.amber.opacity(0.6)).flex().flex_col().gap(px(6.))
                .child(div().flex().items_center().gap(px(8.)).min_w_0().child(pulse(t.amber)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child(r.title.clone())))
                .child(div().text_size(px(13.)).child(if r.note.is_empty() { "Waiting for your answer".to_string() } else { r.note.clone() }))
                .child(div().flex().gap(px(8.)).child(primary(t).id(SharedString::from(format!("ag2-needopen-{}", r.id))).relative().child(probe(format!("ag2-needopen-{}", r.id))).child("Open").on_click(cx.listener(move |w, _, window, cx| w.agents2_open_run(&m2, &root, &sid, window, cx))))
                    .child(ghost(t).id(SharedString::from(format!("ag2-needstop-{}", r.id))).child("Stop").on_click({ let (m3, i3) = (mid.clone(), i2.clone()); cx.listener(move |w, _, _, cx| w.agents2_call(&m3, "agents_act", json!({ "id": i3, "op": "stop" }), "Stopped", cx)) }))).into_any_element());
        } }
        for (mid, m) in self.agents.machines.clone() { for o in m.outbox.iter().filter(|o| o.state == "held" || o.state == "waiting") {
            let name = m.automations.iter().find(|a| a.id == o.automation).map(|a| a.name.clone()).unwrap_or_default();
            let what = if o.state == "waiting" { format!("{} · {}", o.note, o.input["title"].as_str().unwrap_or("")) } else { format!("{} → {}", match o.verb.as_str() { "reply" => "Reply on the card", "set" => "Set the card's fields", "send" => "Send a message", "publish" => "Open a pull request", v => v }, o.input["text"].as_str().or(o.input["to"].as_str()).unwrap_or("").chars().take(300).collect::<String>()) };
            let (m1, m2, i1, i2) = (mid.clone(), mid.clone(), o.id.clone(), o.id.clone());
            v.push(div().id(SharedString::from(format!("ag2-out-{}", o.id))).relative().child(probe(format!("ag2-out-{}", o.id))).p(px(12.)).rounded(px(12.)).bg(t.island2).border_1().border_color(t.amber.opacity(0.6)).flex().flex_col().gap(px(6.))
                .child(div().flex().items_center().gap(px(8.)).child(pulse(t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).child(name)))
                .child(div().text_size(px(13.)).child(what))
                .child(div().flex().gap(px(8.)).child(primary(t).id(SharedString::from(format!("ag2-send-{}", o.id))).relative().child(probe(format!("ag2-send-{}", o.id))).child(if o.state == "waiting" { "Start" } else { "Send" }).on_click(cx.listener(move |w, _, _, cx| w.agents2_call(&m1, "outbox_act", json!({ "id": i1, "op": "send" }), "", cx))))
                    .child(ghost(t).id(SharedString::from(format!("ag2-drop-{}", o.id))).child(if o.state == "waiting" { "Skip" } else { "Drop" }).on_click(cx.listener(move |w, _, _, cx| w.agents2_call(&m2, "outbox_act", json!({ "id": i2, "op": "drop" }), "", cx))))).into_any_element());
        } }
        v
    }
}

impl Workspace {
    /// (0.11.0) An automation's folder on its machine: its files (tap to open), Approve when its programs wait for it,
    /// and what they printed last.
    fn agents2_folder_view(&mut self, t: &Theme, machine: &str, a: &crate::core::remote::serverauto2::Auto2, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = crate::core::claude::now_ms();
        let fresh = self.agents.folder.as_ref().filter(|f| f.0 == a.id).map(|f| now.saturating_sub(f.2) < 3000).unwrap_or(false);
        // only from a machine that answers now (a call to one not connected would wait)
        let online = crate::core::remote::localengine::is_engine(machine) || self.remote.states.get(machine).is_some_and(|s| s.online());
        if !fresh && online && self.agents.busy.insert(format!("folder-{}", a.id)) {
            let (m, id) = (machine.to_string(), a.id.clone());
            cx.spawn(async move |w, cx| {
                let (m2, id2) = (m.clone(), id.clone());
                let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m2, "/"), "auto2_folder", json!({ "op": "list", "id": id2 })) }).await;
                let _ = w.update(cx, |w, cx| { w.agents.busy.remove(&format!("folder-{id}")); if let Ok(v) = r { w.agents.folder = Some((id.clone(), v, crate::core::claude::now_ms())); } cx.notify(); });
            }).detach();
        }
        let v = self.agents.folder.as_ref().filter(|f| f.0 == a.id).map(|f| f.1.clone())?;
        let files = v["files"].as_array().cloned().unwrap_or_default();
        let program = matches!(a.when.kind.as_str(), "check" | "monitor");
        if files.is_empty() && !program { return None }
        let dir = v["folder"].as_str().unwrap_or("").to_string();
        let approved = v["approved"] == true; let running = v["running"] == true;
        let last: Vec<String> = v["last"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
        let mut col = div().relative().child(probe("ag2-folder")).flex().flex_col().gap(px(6.)).p(px(10.)).rounded(px(8.)).bg(t.island2)
            .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(format!("ITS FOLDER ({}){}", files.len(), if program { if running { " · running" } else { "" } } else { "" }))));
        if files.is_empty() { col = col.child(div().text_size(px(12.5)).text_color(t.mu).child("Empty: ask Claude to write its program")); }
        for (i, f) in files.iter().enumerate().take(30) {
            let p = f["path"].as_str().unwrap_or("").to_string();
            let full = crate::core::remote::join(machine, &format!("{}/{}", dir.trim_end_matches('/'), p));
            col = col.child(div().id(SharedString::from(format!("ag2-file-{i}"))).relative().child(probe(format!("ag2-file-{i}"))).cursor_pointer().text_size(px(12.5)).font_family(crate::theme::MONO).text_color(t.blue).child(p)
                .on_click(cx.listener(move |w, _, window, cx| w.open_file(&full, window, cx))));
        }
        if !files.is_empty() && !approved {
            let (m, id) = (machine.to_string(), a.id.clone());
            col = col.child(div().flex().flex_wrap().items_center().gap(px(8.)).pt(px(4.))
                .child(div().flex_1().min_w(px(160.)).text_size(px(12.5)).text_color(t.amber).child("Its programs run only after you approve them (read them above)."))
                .child(primary(t).id("ag2-approve").relative().child(probe("ag2-approve")).flex().items_center().child("Approve").on_click(cx.listener(move |w, _, _, cx| { w.agents.folder = None; w.agents2_call(&m, "auto2_folder", json!({ "op": "approve", "id": id, "by_person": true }), "Approved: its programs run as they are now", cx); }))));
        }
        if !last.is_empty() {
            col = col.child(div().pt(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("LAST LINES"));
            for l in last.iter().rev().take(12).rev() { col = col.child(div().text_size(px(11.5)).font_family(crate::theme::MONO).text_color(if l.starts_with("! ") { t.amber } else { t.mu }).overflow_hidden().whitespace_nowrap().text_ellipsis().child(l.clone())); }
        }
        Some(col.into_any_element())
    }
}
