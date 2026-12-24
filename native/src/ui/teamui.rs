//! (0.11.0) The Team page of a Tern Server (Settings → My machines → the server → Team…): its people and their roles,
//! Add a person (a pairing string for them), Suspend / Resume, Remove (what it stops is said first; their work given
//! to someone or turned off; Undo within 20 days), access ending on a date, the owner's settings, and the activity.
//! Members see the people and their roles only. Everything is done by the server (core/remote/serverpeople.rs).
#[allow(unused_imports)] use crate::ui::parts::{OVER};
use crate::core::remote;
use crate::theme::{Theme, MONO};
use gpui_component::Sizable;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use serde_json::{json, Value};

#[derive(Default)]
pub struct TeamDlg {
    pub machine: String, pub name: String,
    /// the server's answer to `team` (None: loading)
    pub data: Option<Value>,
    pub err: Option<String>,
    /// Remove…: (person, what it stops, give their work to)
    pub removing: Option<(String, String, String)>,
    /// Add a person: the name box, and the pairing string made for them
    pub add: Option<Entity<InputState>>, pub pairing: Option<String>,
    /// the activity, of one person or everyone ("")
    pub activity: Option<(String, Vec<Value>)>,
}

impl Workspace {
    pub fn open_team(&mut self, machine: &str, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let name = self.saved.settings.remote_macs.iter().find(|m| m.id == machine).map(|m| m.name.clone()).unwrap_or_else(|| remote::short(machine));
        self.overlay = None;
        self.team_dlg = Some(TeamDlg { machine: machine.into(), name, ..Default::default() });
        self.team_load(cx);
        self.redraw(OVER, cx);
    }
    fn team_load(&mut self, cx: &mut Context<Self>) { self.team_call("team", json!({}), cx) }
    /// Ask the server; its answer (the Team page's data) is shown.
    fn team_call(&mut self, f: &'static str, args: Value, cx: &mut Context<Self>) {
        let Some(m) = self.team_dlg.as_ref().map(|d| d.machine.clone()) else { return };
        let root = remote::join(&m, "/");
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { remote::call(&root, f, args) }).await;
            let _ = w.update(cx, |w, cx| { if let Some(d) = w.team_dlg.as_mut() { match r {
                Ok(v) if v.get("pairing").is_some() => { d.pairing = v["pairing"].as_str().map(str::to_string); }
                Ok(v) if v.get("words").is_some() => { if let Some(r) = d.removing.as_mut() { r.1 = v["words"].as_str().unwrap_or("").to_string(); } }
                Ok(v) if v.is_array() => { let who = d.activity.as_ref().map(|a| a.0.clone()).unwrap_or_default(); d.activity = Some((who, v.as_array().cloned().unwrap_or_default())); }
                Ok(v) => { d.data = Some(v); d.err = None; }
                Err(e) => d.err = Some(e),
            } } w.redraw(OVER, cx); });
        }).detach();
    }
    fn team_set(&mut self, args: Value, cx: &mut Context<Self>) { self.team_call("team_set", args, cx) }

    pub fn team_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.team_dlg.as_ref()?;
        let (name, data, err) = (d.name.clone(), d.data.clone(), d.err.clone());
        let removing = d.removing.clone(); let pairing = d.pairing.clone(); let activity = d.activity.clone();
        let owner = data.as_ref().is_some_and(|v| v["owner"] == true);
        let b = |id: String, label: &str| div().id(SharedString::from(id.clone())).cursor_pointer().relative().child(probe(id)).h(px(26.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).hover(|s| s.bg(t.hover)).child(label.to_string());
        let seg = |id: String, label: &str, sel: bool| div().id(SharedString::from(id.clone())).cursor_pointer().relative().child(probe(id)).h(px(24.)).px(px(9.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).when(sel, |d| d.bg(t.sel_soft).text_color(t.tx)).when(!sel, |d| d.text_color(t.mu)).child(label.to_string());
        let mut body = div().flex().flex_col().gap(px(2.));
        if let Some(e) = &err { body = body.child(div().text_size(px(13.)).text_color(t.red).child(e.clone())); }
        if data.is_none() && err.is_none() { body = body.child(div().text_color(t.mu).child("Reading…")); }
        if let Some(v) = &data {
            // the people
            body = body.child(div().pt(px(4.)).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("PEOPLE"));
            for (i, p) in v["people"].as_array().cloned().unwrap_or_default().iter().enumerate() {
                let person = p["person"].as_str().unwrap_or("").to_string();
                let role = p["role"].as_str().unwrap_or("member").to_string();
                let susp = p["suspended"] == true; let me = p["me"] == true;
                let devs = p["devices"].as_array().cloned().unwrap_or_default();
                let line2 = { let mut parts: Vec<String> = vec![];
                    if p["running"].as_u64().unwrap_or(0) > 0 { parts.push(format!("{} running", p["running"])); }
                    if devs.iter().any(|d| d["connected"] == true) { parts.push("connected".into()); }
                    if susp { parts.push("suspended".into()); }
                    if devs.iter().any(|d| d["ends_soon"] == true) { parts.push("access ends tomorrow".into()); }
                    if let Some(c) = p["spent_cents"].as_u64().filter(|c| *c > 0) { parts.push(format!("${:.2} this month (company key)", c as f64 / 100.0)); }
                    parts.join(" · ") };
                let mut r = div().relative().child(probe(format!("tm-p-{i}"))).py(px(7.)).border_b_1().border_color(t.bd).flex().flex_col().gap(px(4.))
                    .child(div().flex().items_center().gap(px(8.))
                        .child(div().flex_1().min_w_0().flex().flex_col()
                            .child(div().text_size(px(13.5)).text_color(if susp { t.fa } else { t.tx }).child(if me { format!("{person} (you)") } else { person.clone() }))
                            .when(!line2.is_empty(), |d| d.child(div().text_size(px(11.5)).text_color(if susp { t.amber } else { t.fa }).child(line2.clone()))))
                        .when(!owner, |d| d.child(div().text_size(px(12.)).text_color(t.mu).child(role.clone())))
                        .when(owner, |d| { let mut sg = div().flex().items_center().p(px(2.)).rounded(px(8.)).bg(t.island2);
                            for r2 in ["owner", "member", "viewer"] { let p2 = person.clone(); sg = sg.child(seg(format!("tm-role-{i}-{r2}"), r2, role == r2).on_click(cx.listener(move |w, _, _, cx| w.team_set(json!({ "op": "role", "person": p2, "role": r2 }), cx)))); }
                            d.child(sg) }));
                if owner && !me {
                    let (p3, p4) = (person.clone(), person.clone());
                    r = r.child(div().flex().flex_wrap().gap(px(6.))
                        .child(b(format!("tm-susp-{i}"), if susp { "Resume" } else { "Suspend" }).on_click(cx.listener(move |w, _, _, cx| w.team_set(json!({ "op": "suspend", "person": p3, "on": !susp }), cx))))
                        .child(b(format!("tm-rm-{i}"), "Remove…").on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = w.team_dlg.as_mut() { d.removing = Some((p4.clone(), String::new(), String::new())); } w.team_call("team_set", json!({ "op": "preview", "person": p4 }), cx); })))
                        .children(devs.iter().enumerate().map(|(k, dv)| { let id = dv["id"].as_str().unwrap_or("").to_string(); let ends = dv["ends_ms"].as_u64().unwrap_or(0);
                            let label = if ends == 0 { format!("{}: access ends…", dv["name"].as_str().unwrap_or("device")) } else { format!("{}: ends {}", dv["name"].as_str().unwrap_or("device"), day(ends)) };
                            b(format!("tm-ends-{i}-{k}"), &label).on_click(cx.listener(move |w, _, _, cx| { let at = if ends == 0 { crate::core::claude::now_ms() + 30 * 86_400_000 } else { 0 }; w.team_set(json!({ "op": "ends", "device": id, "at_ms": at }), cx); })) }))
                        .child(b(format!("tm-act-{i}"), "Activity").on_click({ let p5 = person.clone(); cx.listener(move |w, _, _, cx| { if let Some(d) = w.team_dlg.as_mut() { d.activity = Some((p5.clone(), vec![])); } w.team_call("team", json!({ "op": "activity", "person": p5 }), cx); }) })));
                }
                body = body.child(r);
            }
            // Remove…: what it stops, and who gets their work
            if let Some((person, words, give)) = removing.clone() {
                let others: Vec<String> = v["people"].as_array().cloned().unwrap_or_default().iter().filter_map(|p| p["person"].as_str().map(str::to_string)).filter(|p| *p != person).collect();
                // (0.11.3) a dropdown: the people are a list that grows
                let mut items = vec![crate::ui::dropdown::item("", "Turn off")];
                for o in &others { items.push(crate::ui::dropdown::item(o.clone(), format!("Give to {o}"))); }
                let gv = div().flex().flex_wrap().items_center().gap(px(6.)).child(div().text_size(px(12.5)).text_color(t.mu).child("Their work:"))
                    .child(self.dropdown(t, "tm-give", &give, items, "Turn off", cx, |w, v, cx| { if let Some(r) = w.team_dlg.as_mut().and_then(|d| d.removing.as_mut()) { r.2 = v; } w.redraw(OVER, cx); }));
                let (p6, g6) = (person.clone(), give.clone());
                body = body.child(div().relative().child(probe("tm-removing")).my(px(6.)).p(px(10.)).rounded(px(10.)).border_1().border_color(t.red).flex().flex_col().gap(px(8.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("Remove {person}?")))
                    .child(div().text_size(px(13.)).text_color(t.mu).child(if words.is_empty() { "Reading what it stops…".to_string() } else { format!("Stops: {words}. Undo within 20 days.") }))
                    .child(gv)
                    .child(div().flex().justify_end().gap(px(8.))
                        .child(crate::ui::kit::ghost(t).id("tm-rm-cancel").relative().child(probe("tm-rm-cancel")).flex().items_center().child("Cancel").on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.team_dlg.as_mut() { d.removing = None; } w.redraw(OVER, cx); })))
                        .child(div().id("tm-rm-yes").relative().child(probe("tm-rm-yes")).cursor_pointer().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).bg(t.red).text_color(gpui_kit::white()).text_size(px(13.)).child("Remove")
                            .on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = w.team_dlg.as_mut() { d.removing = None; } w.team_set(json!({ "op": "remove", "person": p6, "give_to": g6 }), cx); })))));
            }
            // removed in the last 20 days
            for (i, r) in v["removed"].as_array().cloned().unwrap_or_default().iter().enumerate() {
                let person = r["person"].as_str().unwrap_or("").to_string(); let p7 = person.clone();
                body = body.child(div().py(px(5.)).flex().items_center().gap(px(8.)).text_size(px(12.5)).text_color(t.fa)
                    .child(div().flex_1().min_w_0().child(format!("{person} removed · {} days to undo", r["days_left"])))
                    .child(b(format!("tm-undo-{i}"), "Undo").on_click(cx.listener(move |w, _, _, cx| w.team_set(json!({ "op": "undo", "person": p7 }), cx)))));
            }
            // Add a person: a pairing string for their device
            if owner {
                let inp = match self.team_dlg.as_mut().and_then(|d| d.add.clone()) { Some(i) => i, None => { let i = cx.new(|cx| InputState::new(window, cx).placeholder("Their name")); if let Some(d) = self.team_dlg.as_mut() { d.add = Some(i.clone()); } i } };
                let i2 = inp.clone();
                body = body.child(div().pt(px(8.)).flex().items_center().gap(px(6.))
                    .child(div().w(px(160.)).child(Input::new(&inp).small()))
                    .child(b("tm-add".into(), "Add a person").on_click(cx.listener(move |w, _, _, cx| { let n = i2.read(cx).value().trim().to_string(); if n.is_empty() { w.flash("Their name first", cx); return } w.team_set(json!({ "op": "pair", "person": n }), cx); }))));
                if let Some(ps) = pairing.clone() { let ps2 = ps.clone();
                    body = body.child(div().relative().child(probe("tm-pairing")).mt(px(6.)).p(px(10.)).rounded(px(10.)).bg(t.island2).flex().flex_col().gap(px(6.))
                        .child(div().text_size(px(12.5)).text_color(t.mu).child("On their device: Connect to a machine… → paste it. Valid 10 minutes, one device."))
                        .child(div().flex().items_center().gap(px(6.)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(MONO).text_size(px(11.5)).child(ps))
                            .child(b("tm-pair-copy".into(), "Copy").on_click(cx.listener(move |w, _, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(ps2.clone())); w.flash("Pairing string copied", cx); })))));
                }
            }
            // the owner's settings
            if owner {
                let tc = v["team"].clone();
                body = body.child(div().pt(px(12.)).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("SETTINGS"));
                let row = |label: &str, ctl: AnyElement| div().py(px(6.)).border_b_1().border_color(t.bd).flex().items_center().gap(px(10.)).child(div().flex_1().min_w_0().text_size(px(13.)).child(label.to_string())).child(ctl);
                let setv = |k: &'static str, val: Value, tc: &Value| { let mut n = tc.clone(); n[k] = val; json!({ "op": "settings", "team": n }) };
                let choice = |id: &str, k: &'static str, opts: &[(&str, Value)], tc: &Value, cx: &mut Context<Self>| { let mut sg = div().flex().items_center().p(px(2.)).rounded(px(8.)).bg(t.island2);
                    for (j, (label, val)) in opts.iter().enumerate() { let a = setv(k, val.clone(), tc); let sel = tc[k] == *val || (tc.get(k).is_none() && (*val == json!(0) || *val == json!(false))); sg = sg.child(seg(format!("{id}-{j}"), label, sel).on_click(cx.listener(move |w, _, _, cx| w.team_set(a.clone(), cx)))); }
                    sg.into_any_element() };
                body = body
                    .child(row("Spending cap per person (company key, a month)", choice("tm-cap", "cap_cents", &[("None", json!(0)), ("$20", json!(2000)), ("$50", json!(5000)), ("$100", json!(10000)), ("$250", json!(25000))], &tc, cx)))
                    .child(row("Running sessions per person", choice("tm-max", "max_sessions", &[("No limit", json!(0)), ("2", json!(2)), ("4", json!(4)), ("8", json!(8))], &tc, cx)))
                    .child(row("Stop idle sessions after", choice("tm-idle", "idle_min", &[("Never", json!(0)), ("30 min", json!(30)), ("1 hour", json!(60)), ("4 hours", json!(240))], &tc, cx)))
                    .child(row("Members may skip permissions", choice("tm-skip", "members_skip", &[("Yes", json!(true)), ("No", json!(false))], &tc, cx)))
                    .child(row("Members may update the server", choice("tm-upd", "members_update", &[("Yes", json!(true)), ("No", json!(false))], &tc, cx)))
                    .child(row("Members may change machine switches", choice("tm-sw", "members_switches", &[("Yes", json!(true)), ("No", json!(false))], &tc, cx)))
                    .child(row("Members may set an automation to Everything", choice("tm-ev", "members_everything", &[("Yes", json!(true)), ("No", json!(false))], &tc, cx)))
                    .child(div().pt(px(8.)).flex().child(b("tm-act-all".into(), "Activity").on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.team_dlg.as_mut() { d.activity = Some((String::new(), vec![])); } w.team_call("team", json!({ "op": "activity" }), cx); }))));
            }
            body = body.child(div().pt(px(10.)).text_size(px(12.)).text_color(t.fa).child("Everyone here can reach everything on this server."));
        }
        // the activity: who did what, when (never what was written)
        if let Some((who, lines)) = activity {
            let mut a = div().relative().child(probe("tm-activity")).mt(px(8.)).p(px(10.)).rounded(px(10.)).bg(t.island2).flex().flex_col().gap(px(3.)).max_h(px(260.))
                .child(div().flex_none().flex().items_center().child(div().flex_1().font_weight(FontWeight::SEMIBOLD).text_size(px(13.)).child(if who.is_empty() { "Activity".to_string() } else { format!("Activity · {who}") }))
                    .child(b("tm-act-close".into(), "Close").on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.team_dlg.as_mut() { d.activity = None; } w.redraw(OVER, cx); }))));
            if lines.is_empty() { a = a.child(div().text_size(px(12.5)).text_color(t.fa).child("Nothing yet")); }
            else { let tt = *t; a = a.child(long_rows("tm-activity-list", lines.clone(), 21., move |_, i, l, _, _| div().w_full().pb(px(3.)).child(div().relative().child(probe(format!("tm-line-{i}"))).text_size(px(12.)).font_family(MONO).text_color(tt.mu).overflow_hidden().whitespace_nowrap().text_ellipsis()
                .child(format!("{}  {}  {}  {}", when(l["at"].as_u64().unwrap_or(0)), l["person"].as_str().unwrap_or(""), l["action"].as_str().unwrap_or(""), l["target"].as_str().unwrap_or("")))).into_any_element(), window, cx).w_full()); }
            body = body.child(a);
        }
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().key_context("Overlay")
            .child(div().id("tm-card").w(px(620.)).max_w(gpui_kit::relative(0.94)).max_h(gpui_kit::relative(0.9)).overflow_y_scroll().p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().flex().flex_col().gap(px(8.))
                .child(div().flex().items_center().child(div().relative().child(probe("tm-title")).flex_1().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(format!("Team · {name}")))
                    .child(crate::ui::kit::ghost(t).id("tm-close").relative().child(probe("tm-close")).flex().items_center().child("Done").on_click(cx.listener(|w, _, _, cx| { w.team_dlg = None; w.redraw(OVER, cx); }))))
                .child(body))
            .into_any_element())
    }
}
fn day(ms: u64) -> String { jiff::Timestamp::from_millisecond(ms as i64).map(|t| t.to_zoned(jiff::tz::TimeZone::system()).strftime("%Y-%m-%d").to_string()).unwrap_or_default() }
fn when(ms: u64) -> String { jiff::Timestamp::from_millisecond(ms as i64).map(|t| t.to_zoned(jiff::tz::TimeZone::system()).strftime("%m-%d %H:%M").to_string()).unwrap_or_default() }
