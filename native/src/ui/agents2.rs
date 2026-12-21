//! Agents in the window (0.8.2; 0.13.0): a machine's automations (said in words, built by Claude, run there with no
//! device connected) and its connectors (plain MCP servers); what waits for a person (an Approve, a card from someone
//! not on the list) under Needs you. Everything lives on the machine: this only shows it and asks it.
use crate::core::remote::serverauto2::{Auto2, Connector, Out};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use serde_json::json;

/// What a machine said: its automations, connectors and outbox, and its webhook port.
#[derive(Clone, Default)]
pub struct Machine2 { pub automations: Vec<Auto2>, pub connectors: Vec<Connector>, pub outbox: Vec<Out>, pub paused: bool, pub hook_port: u16,
    /// this device is a member there, not its owner (the owner's switches are not shown)
    pub member: bool,
    /// (0.13.0) each connector's variables, set or not (never a value); each automation's spend today; how this
    /// person is told while away
    pub secrets: std::collections::HashMap<String, Vec<(String, bool)>>,
    pub spent: std::collections::HashMap<String, f64>,
    pub notify: serde_json::Value }

/// An interval in words: "10 s", "5 min", "2 h".
fn every_words(a: &Auto2) -> String {
    let ms = a.every_ms(); let s = ms / 1000;
    if s < 60 { format!("{s} s") } else if s % 3600 == 0 { format!("{} h", s / 3600) } else { format!("{} min", s / 60) }
}
/// (0.13.0) When an automation starts, in plain words.
pub fn when_words(a: &Auto2, conns: &[Connector]) -> String {
    let conn = conns.iter().find(|c| c.id == a.when.connector).map(|c| c.name.clone()).unwrap_or_else(|| "its MCP server".into());
    match a.when.kind.as_str() {
        "time" if a.when.at.is_empty() => format!("Every {}", every_words(a)),
        "time" => { let days = if a.when.days.is_empty() { "Every day".to_string() } else { a.when.days.iter().map(|d| { let d = d.to_lowercase(); let d: String = d.chars().take(3).collect(); let mut c = d.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }).collect::<Vec<_>>().join(", ") }; format!("{days} at {}{}", a.when.at, if a.when.tz.is_empty() { String::new() } else { format!(" ({})", a.when.tz) }) }
        "check" => format!("Every {}, its program looks", every_words(a)),
        "monitor" => "When its program sees something".into(),
        "web" => "When its web address is called".into(),
        "look" => format!("Every {}, Claude looks with {conn}", every_words(a)),
        "session" => if a.when.session.is_empty() { "When a session of the project finishes".into() } else { format!("When the session {} finishes", a.when.session) },
        "connector" => "Needs setting up again (ask Claude to change it)".into(),
        _ => "When you run it".into(),
    }
}
/// What its runs may change through its MCP servers, in words.
fn changes_words(a: &Auto2) -> &'static str { match crate::core::remote::serverauto2::changes_rule(a) { "send" => "changes allowed", "ask" => "changes ask you first", _ => "reading only" } }
/// A connector's entry in one line: its command and arguments, or its address.
pub fn entry_words(c: &Connector) -> String {
    if !c.needs_setup.is_empty() { return if c.url.is_empty() { format!("{} {}", c.program, c.args.join(" ")) } else { c.url.clone() } }
    match c.mcp["url"].as_str() { Some(u) => u.to_string(), None => format!("{} {}", c.mcp["command"].as_str().unwrap_or(""), c.mcp["args"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default()).trim().to_string() }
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
                    let m = Machine2 { automations: serde_json::from_value(v["automations"].clone()).unwrap_or_default(), connectors: serde_json::from_value(v["connectors"].clone()).unwrap_or_default(), outbox: serde_json::from_value(v["outbox"].clone()).unwrap_or_default(), paused: v["paused"] == true, hook_port: v["hook_port"].as_u64().unwrap_or(47491) as u16, member: v["owner"] == false,
                        secrets: serde_json::from_value(v["secrets"].clone()).unwrap_or_default(), spent: serde_json::from_value(v["spent"].clone()).unwrap_or_default(), notify: v["notify"].clone() };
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
    /// (0.13.0) The one AUTOMATIONS list: every machine's automations (this device's engine, servers), grouped under
    /// the machine's name only when there is more than one place; New automation; each machine's connectors and
    /// variables. Pause all on its header pauses them all (one switch, one meaning).
    pub fn agents2_list(&mut self, t: &Theme, new_on: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = vec![];
        let page = self.agents.page.clone();
        let row = |id: String, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().min_h(px(30.)).px(px(8.)).py(px(3.)).flex().items_center().gap(px(8.)).rounded(px(7.)).text_size(px(13.)).when(on, |d| d.bg(t.sel)).when(!on, |d| d.hover(|s| s.bg(t.hover)));
        let mut machines: Vec<(String, Machine2)> = self.agents.machines.clone().into_iter().collect();
        // this device's engine first, then the others by name
        machines.sort_by_key(|(i, _)| (!crate::core::remote::localengine::is_engine(i), self.machine_name(&crate::core::remote::join(i, "/"))));
        let owned = machines.iter().any(|(_, m)| !m.member);
        let paused = machines.iter().any(|(_, m)| !m.member && m.paused);
        out.push(div().flex().items_center().pr(px(6.)).child(div().flex_1().min_w_0().px(px(8.)).pt(px(14.)).pb(px(2.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("AUTOMATIONS"))
            .when(owned, |d| d.child(div().id("ag-pause").relative().child(probe("ag-pause")).mt(px(12.)).cursor_pointer().text_size(px(11.)).text_color(if paused { t.amber } else { t.fa }).hover(|s| s.text_color(t.tx)).child(if paused { "Resume all" } else { "Pause all" })
                .on_click(cx.listener(move |w, _, _, cx| w.auto_pause_all(!paused, cx))))).into_any_element());
        let grouped = machines.len() > 1;
        let mut n = 0usize;
        for (mid, m) in &machines {
            if grouped { out.push(div().relative().child(probe(format!("ag2-group-{mid}"))).px(px(8.)).pt(px(8.)).pb(px(1.)).text_size(px(11.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(self.machine_name(&crate::core::remote::join(mid, "/"))).into_any_element()); }
            for a in &m.automations {
                let (m2, id) = (mid.clone(), a.id.clone());
                let on = page == crate::ui::agents::Page::Auto2(mid.clone(), a.id.clone());
                let sub = if !a.last_error.is_empty() { format!("Error: {}", a.last_error.chars().take(50).collect::<String>()) } else if !a.on { "Off".into() } else if m.paused { "Paused".into() } else { when_words(a, &m.connectors) };
                out.push(row(format!("ag2-a-{n}"), on).child(sdot(if a.on && !m.paused { t.green } else { t.bd2 })).child(div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(a.name.clone())).child(div().text_size(px(11.)).text_color(if a.last_error.is_empty() { t.fa } else { t.red }).overflow_hidden().whitespace_nowrap().text_ellipsis().child(sub)))
                    .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = crate::ui::agents::Page::Auto2(m2.clone(), id.clone()); w.agents.confirm_delete = None; w.agents.trail = None; cx.notify(); })).into_any_element());
                n += 1;
            }
        }
        out.push(row("ag-new".into(), new_on).text_color(t.mu).child(icon("plus", 13., t.mu)).child("New automation").on_click(cx.listener(|w, _, _, cx| { w.agents.page = crate::ui::agents::Page::New; cx.notify(); })).into_any_element());
        for (mid, m) in &machines {
            let place = if grouped { format!(" · {}", self.machine_name(&crate::core::remote::join(mid, "/"))) } else { String::new() };
            let (m4, m5) = (mid.clone(), mid.clone());
            let need = m.connectors.iter().filter(|c| !c.needs_setup.is_empty()).count();
            out.push(row(format!("ag2-conns-{mid}"), page == crate::ui::agents::Page::Conns(mid.clone())).text_color(t.mu).child(icon("globe", 13., t.mu)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Connectors ({}){place}", m.connectors.len())))
                .when(need > 0, |d| d.child(div().flex_none().px(px(6.)).rounded(px(8.)).bg(t.amber.opacity(0.2)).text_color(t.amber).text_size(px(11.)).child(format!("{need} to set up"))))
                .on_click(cx.listener(move |w, _, _, cx| { w.agents.page = crate::ui::agents::Page::Conns(m4.clone()); w.agents.tried = None; cx.notify(); })).into_any_element());
            let nv = self.vars.lists.get(mid).map(|l| l.len()).unwrap_or(0);
            out.push(row(format!("ag2-vars-{mid}"), page == crate::ui::agents::Page::Vars(mid.clone())).text_color(t.mu).child(icon("lock", 13., t.mu)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(if nv > 0 { format!("Variables ({nv}){place}") } else { format!("Variables{place}") })).on_click(cx.listener(move |w, _, _, cx| { w.agents.page = crate::ui::agents::Page::Vars(m5.clone()); w.vars_refresh(&m5, cx); cx.notify(); })).into_any_element());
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
            if !m.member { needs += m.connectors.iter().filter(|c| c.waiting).count(); }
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
    /// (0.13.0) One automation's page: what it does in plain words, its On/Off switch and Run now, Approve for its
    /// programs (only the person), its budget, its runs and their results, and Ask Claude to change it.
    pub fn agents2_auto_view(&mut self, t: &Theme, machine: &str, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = self.agents.machines.get(machine).cloned() else { return div().child("Reading…").into_any_element() };
        let Some(a) = m.automations.iter().find(|a| a.id == id).cloned() else { return div().text_color(t.fa).child("This automation is gone").into_any_element() };
        let (m1, m2, m3, a1, a2, a3) = (machine.to_string(), machine.to_string(), machine.to_string(), a.clone(), a.id.clone(), a.id.clone());
        let host = self.machine_name(&crate::core::remote::join(machine, "/"));
        let project = a.root.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
        let runs: Vec<crate::core::remote::serverruns::RunRec> = self.remote.runs.get(machine).map(|v| v.iter().filter(|r| r.automation == a.id).take(20).cloned().collect()).unwrap_or_default();
        let url = format!("http://<{host}'s address>:{}/hook/{}", m.hook_port, a.when.token);
        let (u2, ms, ids) = (url.clone(), machine.to_string(), a.id.clone());
        let on = a.on;
        let section = |s: &str| div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(s.to_string());
        // a standard switch (touch: the whole switch and its word)
        let switch = div().id("ag2-onoff").relative().child(probe("ag2-onoff")).cursor_pointer().flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.mu)
            .child(div().w(px(32.)).h(px(18.)).rounded(px(9.)).bg(if on { t.green } else { t.bd2 }).flex().items_center().when(on, |d| d.justify_end()).px(px(2.)).child(div().size(px(14.)).rounded(px(7.)).bg(gpui_kit::white())))
            .child(if on { "On" } else { "Off" })
            .on_click(cx.listener(move |w, _, _, cx| { let on = !a1.on; let word = if on { "On" } else { "Off" };
                // (0.10.0) only On / Off goes (a copy seconds old would undo another device's edit); an older machine:
                // its automation read again first, then saved
                if crate::core::remote::link(&m1).ok().is_some_and(|l| l.has("auto2_set_on")) { w.agents2_call(&m1, "auto2_set_on", json!({ "id": a1.id, "on": on }), word, cx); }
                else { w.agents2_toggle_fresh(&m1, &a1.id, on, word, cx); } }));
        let uses: Vec<String> = a.mcp.iter().filter_map(|i| m.connectors.iter().find(|c| &c.id == i).map(|c| c.name.clone())).collect();
        let spent = m.spent.get(&a.id).copied().unwrap_or(0.0);
        let cost = crate::core::remote::serverauto2::cost_words(&a);
        let mroot = (machine.to_string(), a.root.clone());
        let change = format!("Change my automation \"{}\" (id {}) on {host}: (ask me what to change)", a.name, a.id);
        div().flex().flex_col().gap(px(16.))
            .child(div().flex().flex_wrap().items_center().gap(px(10.)).child(div().flex_1().min_w(px(180.)).text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(a.name.clone()))
                .child(switch)
                .child(ghost(t).id("ag2-run").relative().child(probe("ag2-run")).flex().items_center().gap(px(6.)).child(icon("play", 11., t.mu)).child("Run now").on_click(cx.listener(move |w, _, _, cx| w.agents2_call(&m2, "auto2_run", json!({ "id": a2 }), "Started: its run shows below", cx))))
                .child({ let asking = self.agents.confirm_delete.as_deref() == Some(&format!("a2:{}", a.id));
                    ghost(t).id("ag2-del").relative().child(probe("ag2-del")).text_color(if asking { t.red } else { t.mu }).child(if asking { "Delete it? Tap again" } else { "Delete" }).on_click(cx.listener(move |w, _, _, cx| {
                        let k = format!("a2:{a3}");
                        if w.agents.confirm_delete.as_deref() != Some(&k) { w.agents.confirm_delete = Some(k); cx.notify(); return }
                        w.agents.confirm_delete = None; w.agents2_call(&m3, "auto2_delete", json!({ "id": a3 }), "Deleted", cx); w.agents.page = crate::ui::agents::Page::Overview; })) }))
            // what it does, in plain words: when · where, then its own words
            .child(div().relative().child(probe("ag2-what")).flex().flex_col().gap(px(4.)).child(section("WHAT IT DOES"))
                .child(div().text_size(px(13.)).text_color(t.mu).child(format!("{} · in {project} on {host}", when_words(&a, &m.connectors))))
                .child(div().text_size(px(13.)).child(a.what.clone()))
                .when(!uses.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child(format!("Uses {} · {}", uses.join(", "), changes_words(&a)))))
                .when(!a.people.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child(format!("Starts by itself for {}; others ask you", a.people.join(", "))))))
            .when(!a.last_error.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.red).child(a.last_error.clone())))
            .when(!on, |d| d.child(div().text_size(px(12.5)).text_color(t.amber).child("Off: turn it on with the switch above when it looks right.")))
            // (0.11.0) its folder: what Claude wrote for it, Approve (its programs run only as approved), their last lines
            .children(self.agents2_folder_view(t, machine, &a, cx))
            .child(div().relative().child(probe("ag2-budget")).flex().flex_col().gap(px(4.)).child(section("BUDGET"))
                .child(div().text_size(px(13.)).child(if a.day_usd > 0.0 { format!("Today ${spent:.2} of ${:.2} a day · at most {} runs an hour", a.day_usd, a.per_hour) } else { format!("Today ${spent:.2} · no daily limit · at most {} runs an hour", a.per_hour) }))
                .children(cost.map(|c| div().text_size(px(12.)).text_color(t.fa).child(c))))
            .when(a.when.kind == "web", |d| d.child(div().flex().flex_col().gap(px(6.)).p(px(10.)).rounded(px(8.)).bg(t.island2)
                .child(div().text_size(px(12.5)).child("Its web address (POST, with the secret as the header X-Tern-Secret):")).child(div().font_family(crate::theme::MONO).text_size(px(12.)).child(url))
                .child(div().flex().flex_wrap().gap(px(8.)).child(ghost(t).id("ag2-copy-url").child("Copy address").on_click(move |_, _, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(u2.clone()))))
                    // the secret is never in the list: asked of the machine when tapped (its maker and the owner may)
                    .child(ghost(t).id("ag2-copy-secret").relative().child(probe("ag2-copy-secret")).child("Copy secret").on_click(cx.listener(move |_, _, _, cx| {
                        let (m2, id) = (ms.clone(), ids.clone());
                        cx.spawn(async move |w, cx| {
                            let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m2, "/"), "auto2_secret", json!({ "id": id })) }).await;
                            let _ = w.update(cx, |w, cx| match r { Ok(v) => { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(v.as_str().unwrap_or("").to_string())); w.flash("Secret copied", cx); } Err(e) => w.flash(&e, cx) });
                        }).detach();
                    }))))))
            .child(div().flex().flex_col().gap(px(4.)).child(section(&format!("RUNS ({})", runs.len())))
                .when(runs.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child(if on { "None yet: Run now tries it." } else { "None yet." })))
                .children(runs.into_iter().map(|r| { let (m5, rid, open) = (machine.to_string(), r.id.clone(), self.agents.trail.as_ref().is_some_and(|x| x.0 == r.id));
                    div().flex().flex_col().child(div().id(SharedString::from(format!("ag2-r-{}", r.id))).relative().child(probe(format!("ag2-r-{}", r.id))).cursor_pointer().min_h(px(26.)).flex().items_center().gap(px(8.)).text_size(px(12.5)).child(sdot(match r.status.as_str() { "review" | "done" => t.green, "failed" | "stopped" => t.red, "needs" => t.amber, _ => t.clay })).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.title.clone())).child(div().flex_none().max_w(px(260.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.fa).child(format!("{}{} · {}", r.note, if r.cost > 0.0 { format!(" · ${:.2}", r.cost) } else { String::new() }, crate::ui::agents::ago(r.created))))
                        .on_click(cx.listener(move |w, _, _, cx| { if w.agents.trail.as_ref().is_some_and(|x| x.0 == rid) { w.agents.trail = None; cx.notify(); return } let (m6, r6) = (m5.clone(), rid.clone()); cx.spawn(async move |w, cx| { let r2 = r6.clone(); let v = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m6, "/"), "agents_trail", json!({ "id": r2 })) }).await; let lines: Vec<String> = v.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().map(|l| format!("{} · {}", crate::ui::agents::ago(l["t"].as_u64().unwrap_or(0)), l["what"].as_str().unwrap_or(""))).collect(); let _ = w.update(cx, |w, cx| { w.agents.trail = Some((r6, lines)); cx.notify(); }); }).detach(); })))
                        .when(open, |d| d.child(div().relative().child(probe("ag2-trail")).ml(px(16.)).p(px(8.)).rounded(px(6.)).bg(t.island2).font_family(crate::theme::MONO).text_size(px(11.5)).text_color(t.mu).flex().flex_col().children(self.agents.trail.as_ref().map(|x| x.1.clone()).unwrap_or_default().into_iter().map(|l| div().child(l)))))
                        .into_any_element() })))
            .child(div().flex().child(primary(t).id("ag2-change").relative().child(probe("ag2-change")).flex().items_center().gap(px(6.)).child(icon("spark", 12., t.on_clay)).child("Ask Claude to change it").on_click(cx.listener(move |w, _, _, cx| {
                // Claude changes it from its own project (tern_automate acts on the project's machine), when it is open here
                let full = if crate::core::remote::localengine::is_engine(&mroot.0) { mroot.1.clone() } else { crate::core::remote::join(&mroot.0, &mroot.1) };
                if let Some(pid) = w.saved.projects.iter().find(|p| p.root.trim_end_matches('/') == full.trim_end_matches('/')).map(|p| p.id.clone()) { if w.saved.active_id.as_deref() != Some(pid.as_str()) { w.switch_project(&pid); } }
                w.agents_ask_claude(&change, cx) }))))
            .into_any_element()
    }
    /// (0.13.0) A machine's connectors: plain MCP servers. Add (paste a URL, a command, any app's JSON or a
    /// `claude mcp add` line), Ask Claude to set one up; each with its entry, Try it (its tools), its secrets with Set,
    /// Remove; how this person is told while away; the machine's limits.
    pub fn agents2_conns_view(&mut self, t: &Theme, machine: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let m = self.agents.machines.get(machine).cloned().unwrap_or_default();
        let paste = self.agents.conn_paste.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("Paste its URL, its command (npx -y …), a claude mcp add line, or its JSON"))).clone();
        let section = |s: &str| div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(s.to_string());
        let m0 = machine.to_string();
        let mut col = div().flex().flex_col().gap(px(12.)).child(div().flex().flex_wrap().items_center().gap(px(10.)).child(div().flex_1().min_w(px(160.)).text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("Connectors"))
            .child({ let need = "Set up an MCP server on this machine for the app I name (ask me which, if I did not say): find its official MCP server, add it with tern_automate op connector_add (its URL, command or JSON entry), ask me for each token with tern_vars (never in the entry), then Try it (op connector_try) and tell me its tools."; let n = need.to_string(); ghost(t).id("ag2-conn-claude").relative().child(probe("ag2-conn-claude")).flex().items_center().gap(px(6.)).child(icon("spark", 11., t.clay)).child("Ask Claude to set one up").on_click(cx.listener(move |w, _, _, cx| w.agents_ask_claude(&n, cx))) }))
            .child(div().text_size(px(12.5)).text_color(t.mu).child("MCP servers this machine's automations may use. Their tokens stay on this machine."))
            .child(div().flex().flex_wrap().items_center().gap(px(8.)).child(div().flex_1().min_w(px(240.)).on_key_down(cx.listener({ let (m, p) = (m0.clone(), paste.clone()); move |w, e: &gpui_kit::KeyDownEvent, window, cx| { if e.keystroke.key == "enter" && !e.keystroke.modifiers.shift { w.agents2_conn_add(&m, &p, window, cx); } } })).child(Input::new(&paste)))
                .child(primary(t).id("ag2-conn-add").relative().child(probe("ag2-conn-add")).child("Add").on_click(cx.listener({ let (m, p) = (m0.clone(), paste.clone()); move |w, _, window, cx| w.agents2_conn_add(&m, &p, window, cx) }))));
        if m.connectors.is_empty() { col = col.child(div().text_size(px(13.)).text_color(t.fa).child("None yet.")); }
        let tried = self.agents.tried.clone();
        for (i, c) in m.connectors.iter().enumerate() {
            let (m1, c1, m2, c2) = (machine.to_string(), c.id.clone(), machine.to_string(), c.id.clone());
            let asking = self.agents.confirm_delete.as_deref() == Some(&format!("conn:{}", c.id));
            let mut card = div().relative().child(probe(format!("ag2-c-{i}"))).p(px(12.)).rounded(px(10.)).bg(t.island2).flex().flex_col().gap(px(6.))
                .child(div().flex().flex_wrap().items_center().gap(px(8.)).min_w_0().child(div().flex_none().max_w(px(220.)).overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child(c.name.clone())).child(div().flex_1().min_w(px(120.)).overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(crate::theme::MONO).text_size(px(12.)).text_color(t.fa).child(entry_words(c)))
                    .when(c.needs_setup.is_empty(), |d| d.child(ghost(t).id(SharedString::from(format!("ag2-try-{i}"))).relative().child(probe(format!("ag2-try-{i}"))).child("Try it").on_click(cx.listener(move |w, _, _, cx| {
                        let (m2, id) = (m1.clone(), c1.clone());
                        w.agents.tried = Some((id.clone(), Err("Starting it…".into()))); cx.notify();
                        cx.spawn(async move |w, cx| { let id2 = id.clone(); let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m2, "/"), "conn_try", json!({ "id": id2 })) }).await;
                            let _ = w.update(cx, |w, cx| { w.agents.tried = Some((id, r.and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string())))); cx.notify(); }); }).detach();
                    }))))
                    .child(ghost(t).id(SharedString::from(format!("ag2-rm-{i}"))).relative().child(probe(format!("ag2-rm-{i}"))).text_color(if asking { t.red } else { t.mu }).child(if asking { "Remove it? Tap again" } else { "Remove" }).on_click(cx.listener(move |w, _, _, cx| {
                        let k = format!("conn:{c2}");
                        if w.agents.confirm_delete.as_deref() != Some(&k) { w.agents.confirm_delete = Some(k); cx.notify(); return }
                        w.agents.confirm_delete = None; w.agents2_call(&m2, "conn_delete", json!({ "id": c2 }), "Removed", cx); }))));
            if !c.needs_setup.is_empty() { card = card.child(div().text_size(px(12.5)).text_color(t.amber).child(c.needs_setup.clone())); }
            if !c.note.is_empty() { card = card.child(div().min_w_0().text_size(px(12.5)).text_color(t.amber).child(c.note.clone())); }
            else if c.waiting && !m.member { card = card.child(div().text_size(px(12.5)).text_color(t.amber).child("Waits for your Approve (under Needs you) before it gets its variables")); }
            // its variables: set or not, and Set (hidden; never shown again)
            for (name, set) in m.secrets.get(&c.id).cloned().unwrap_or_default() {
                let key = format!("{}:{name}", c.id);
                let inp = self.agents.secret_input.entry(key.clone()).or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("Its value (hidden)").masked(true))).clone();
                let (m1, c1, s1, i2) = (machine.to_string(), c.id.clone(), name.clone(), inp.clone());
                card = card.child(div().flex().flex_wrap().items_center().gap(px(8.)).child(div().w(px(170.)).overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(crate::theme::MONO).text_size(px(12.)).child(name.clone()))
                    .child(div().w(px(56.)).text_size(px(12.)).text_color(if set { t.green } else { t.amber }).child(if set { "set" } else { "not set" }))
                    .child(div().w(px(200.)).child(Input::new(&inp).small()))
                    .child(ghost(t).id(SharedString::from(format!("ag2-sec-{i}-{name}"))).relative().child(probe(format!("ag2-sec-{i}-{name}"))).child("Set").on_click(cx.listener(move |w, _, window, cx| { let v = i2.read(cx).value().to_string(); if v.is_empty() { return } i2.update(cx, |x, cx| x.set_value("", window, cx)); w.agents2_call(&m1, "conn_secret_set", json!({ "id": c1, "name": s1, "value": v }), "Set", cx); }))));
            }
            if !c.reads.is_empty() || !c.writes.is_empty() { card = card.child(div().text_size(px(12.)).text_color(t.fa).child(format!("Reads: {}{}", if c.reads.is_empty() { "none".to_string() } else { c.reads.join(", ") }, if c.writes.is_empty() { String::new() } else { format!(" · changes: {}", c.writes.join(", ")) }))); }
            if let Some((_, r)) = tried.as_ref().filter(|x| x.0 == c.id) {
                let mut box_ = div().relative().child(probe("ag2-tried")).p(px(10.)).rounded(px(8.)).bg(t.island).flex().flex_col().gap(px(3.)).text_size(px(12.5));
                match r {
                    Ok(v) if v.is_empty() => box_ = box_.child(div().child("It has no tools")),
                    Ok(v) => {
                        for x in v.iter().take(60) { box_ = box_.child(div().flex().items_center().gap(px(8.)).min_w_0().child(div().flex_none().px(px(5.)).rounded(px(5.)).text_size(px(10.5)).bg(if x.reads { t.green.opacity(0.15) } else { t.amber.opacity(0.18) }).text_color(if x.reads { t.green } else { t.amber }).child(if x.reads { "reads" } else { "changes" })).child(div().flex_none().font_family(crate::theme::MONO).child(x.name.clone())).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.fa).child(x.description.clone()))); }
                        let (mut cc, m1) = (c.clone(), machine.to_string());
                        cc.reads = v.iter().filter(|x| x.reads).map(|x| x.name.clone()).collect(); cc.writes = v.iter().filter(|x| !x.reads).map(|x| x.name.clone()).collect();
                        let same = cc.reads == c.reads && cc.writes == c.writes;
                        if !same { box_ = box_.child(div().pt(px(4.)).child(ghost(t).id("ag2-use-tools").relative().child(probe("ag2-use-tools")).child("Use this list").on_click(cx.listener(move |w, _, _, cx| { w.agents2_call(&m1, "conn_save", json!({ "connector": cc, "person": true }), "Its reads are allowed for runs; its changes only where an automation allows them", cx); })))); }
                    }
                    Err(e) => box_ = box_.child(div().text_color(if e == "Starting it…" { t.mu } else { t.red }).child(e.clone())),
                }
                card = card.child(box_);
            }
            col = col.child(card);
        }
        // (0.8.4; 0.13.0 a webhook) how this person is told while away
        let n = m.notify.clone();
        let url = self.agents.notify_url.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("Webhook address (https://…)"))).clone();
        let to = self.agents.notify_to.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("To (a room or a person; optional)"))).clone();
        let quiet = self.agents.notify_quiet.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("Quiet hours (22:00-07:00)"))).clone();
        // what the machine has, shown once (never typed over)
        if self.agents.notify_filled.as_deref() != Some(machine) && n.is_object() {
            self.agents.notify_filled = Some(machine.to_string());
            let get = |k: &str| n[k].as_str().unwrap_or("").to_string();
            let (u, tt, q) = (get("url"), get("to"), get("quiet"));
            url.update(cx, |x, cx| x.set_value(u, window, cx)); to.update(cx, |x, cx| x.set_value(tt, window, cx)); quiet.update(cx, |x, cx| x.set_value(q, window, cx));
        }
        let headers = n["headers"].clone();
        let (m1, u2, t2, q2) = (machine.to_string(), url.clone(), to.clone(), quiet.clone());
        col = col.child(div().relative().child(probe("ag2-notify")).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.)).child(section("TELL ME WHILE I AM AWAY"))
            .child(div().flex().flex_wrap().items_center().gap(px(6.)).child(div().w(px(260.)).child(Input::new(&url).small())).child(div().w(px(170.)).child(Input::new(&to).small())).child(div().w(px(150.)).child(Input::new(&quiet).small()))
                .child(ghost(t).id("ag2-notify-save").relative().child(probe("ag2-notify-save")).child("Save").on_click(cx.listener(move |w, _, _, cx| { let (u, tt, q) = (u2.read(cx).value().trim().to_string(), t2.read(cx).value().to_string(), q2.read(cx).value().to_string()); w.agents2_call(&m1, "agents_notify", json!({ "set": { "url": u, "to": tt, "quiet": q, "headers": headers } }), if u.is_empty() { "Not told while away" } else { "You are told there while away" }, cx); }))))
            .child(div().text_size(px(11.5)).text_color(t.fa).child("A chat's incoming webhook (Slack, Teams, Discord, Mattermost) or your own: told when this device is not connected and a run needs you, is ready to review, or failed. Quiet hours hold all but what needs you.")));
        // this machine's limits (its owner changes them)
        let l = self.agents.limits.get(machine).cloned().unwrap_or_default();
        let chipl = |id: String, label: String, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(12.5)).when(on, |d| d.bg(t.sel_soft).text_color(t.tx)).when(!on, |d| d.bg(t.chip).text_color(t.mu)).child(label);
        let mut lrow = div().flex().flex_wrap().items_center().gap(px(6.)).child(div().text_size(px(12.5)).text_color(t.mu).child("Runs at once:"));
        for n in [1u32, 2, 3, 5, 8] { let (m1, l1) = (machine.to_string(), l.clone()); lrow = lrow.child(chipl(format!("ag2-once-{n}"), n.to_string(), l.at_once == n).on_click(cx.listener(move |w, _, _, cx| { let mut x = l1.clone(); x.at_once = n; w.agents2_limits(&m1, x, cx); }))); }
        let (m1, l1, m2, l2) = (machine.to_string(), l.clone(), machine.to_string(), l.clone());
        lrow = lrow.child(chipl("ag2-reviewer".into(), "A second Claude reviews".into(), l.reviewer).on_click(cx.listener(move |w, _, _, cx| { let mut x = l1.clone(); x.reviewer = !x.reviewer; w.agents2_limits(&m1, x, cx); })))
            .child(chipl("ag2-sandbox".into(), "Sandbox for runs".into(), l.sandbox).on_click(cx.listener(move |w, _, _, cx| { let mut x = l2.clone(); x.sandbox = !x.sandbox; w.agents2_limits(&m2, x, cx); })));
        col = col.child(div().relative().child(probe("ag2-limits")).p(px(10.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.)).child(section("THIS MACHINE (its owner sets these)")).child(lrow)
            .child(div().text_size(px(11.5)).text_color(t.fa).child("More than 5 at once is more than one person can review. The sandbox keeps a run's commands inside its folder (a build that writes elsewhere may need its folders listed).")));
        col.into_any_element()
    }
    /// (0.13.0) Add what was pasted: the machine reads it (any app's way of writing a server) and keeps its tokens.
    fn agents2_conn_add(&mut self, machine: &str, paste: &gpui_kit::Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let text = paste.read(cx).value().trim().to_string();
        if text.is_empty() { self.flash("Paste a server's URL, its command or its JSON first", cx); return }
        if !crate::core::remote::link(machine).ok().is_some_and(|l| l.has("mcp_connectors")) { self.flash("That machine's Tern is older: update it to add MCP servers here (or ask Claude)", cx); return }
        paste.update(cx, |x, cx| x.set_value("", window, cx));
        let (m, p2) = (machine.to_string(), paste.clone());
        cx.spawn_in(window, async move |w, cx| {
            let m2 = m.clone(); let t2 = text.clone();
            let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&m2, "/"), "conn_add", json!({ "text": t2, "person": true })) }).await;
            let _ = w.update_in(cx, |w, window, cx| { match r {
                Ok(v) => { let names: Vec<String> = v.as_array().into_iter().flatten().filter_map(|c| c["name"].as_str().map(String::from)).collect(); w.flash(&format!("Added {}: Try it to see its tools", names.join(", ")), cx); }
                // nothing lost: what was pasted comes back to fix
                Err(e) => { p2.update(cx, |x, cx| x.set_value(text.clone(), window, cx)); w.flash(&e, cx); }
            } w.agents2_tick(cx); });
        }).detach();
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
        for (mid, m) in self.agents.machines.clone() { for c in m.connectors.iter().filter(|c| c.waiting && !m.member) {
            let (m1, i1, sig) = (mid.clone(), c.id.clone(), c.sig_now.clone());
            // all of where they go: the program and its arguments, the address, the server's command, environment and
            // headers as written (with {{NAME}} where a value is filled in)
            let to = match c.kind.as_str() {
                "mcp" => format!("the MCP server {} {}{}{}", c.mcp["command"].as_str().or(c.mcp["url"].as_str()).unwrap_or(""), c.mcp["args"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default(), c.mcp["env"].as_object().map(|o| format!(" · env {}", o.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or(""))).collect::<Vec<_>>().join(" "))).unwrap_or_default(), c.mcp["headers"].as_object().map(|o| format!(" · headers {}", o.iter().map(|(k, v)| format!("{k}: {}", v.as_str().unwrap_or(""))).collect::<Vec<_>>().join("; "))).unwrap_or_default()),
                _ => entry_words(c),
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
                // (0.15.0) a failed answer is kept too (as nothing to show): asked again 3 s later, never at every frame
                let _ = w.update(cx, |w, cx| { w.agents.busy.remove(&format!("folder-{id}")); w.agents.folder = Some((id.clone(), r.unwrap_or(serde_json::Value::Null), crate::core::claude::now_ms())); cx.notify(); });
            }).detach();
        }
        let v = self.agents.folder.as_ref().filter(|f| f.0 == a.id && !f.1.is_null()).map(|f| f.1.clone())?;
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
