//! Variables, sign-ins and approvals in the window (0.8.1). Everything lives on the machine that does the work; this
//! shows it and answers it: the forms Claude asks for (values go from here straight to that machine, never to Claude
//! or the chat), the sign-in cards (a link, a code, Open, Copy code, a field to paste back into), the Approve cards
//! (a secret going to a new host, a sign-in command Tern does not know), and Agents → Variables (names, kinds,
//! descriptions, what uses each; Replace and Remove; a secret is never shown again).
//!
//! The same cards show in the chat above the message box (for the project's machine) and under Needs you.
use crate::core::remote::{self, localengine, vars::View, vars_asks::Ask};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Default)]
pub struct VarsUi {
    /// the open asks of each machine (forms, sign-ins), as it said last
    pub asks: Vec<(String, Ask)>,
    /// what is typed in a card's fields (ask id + name, or the page's), never saved
    pub inputs: HashMap<String, Entity<InputState>>,
    /// each machine's variables (Agents → Variables)
    pub lists: HashMap<String, Vec<View>>,
    /// the page's new variable: secret or plain
    pub new_plain: bool,
    pub confirm_remove: Option<String>,
    pub busy: bool,
}

/// The machine that does a project's work and the project's folder there: a remote project's machine, or this Mac's
/// engine for a project here (started now if it is not running; not when it is off in Settings).
pub fn dest_bg(root: &str, engine_off: bool) -> Result<(String, String), String> {
    if let Some((m, h)) = remote::split(root) { return Ok((m.to_string(), h.to_string())) }
    if engine_off { return Err("Variables live in the background engine, which is off (Settings → General → Run tasks in the background)".into()) }
    if std::env::var("TERN_NO_ENGINE").is_ok() { if let Some(id) = localengine::id() { return Ok((id, root.to_string())) } return Err("No engine in UI tests".into()) }
    let id = match localengine::id().filter(|i| remote::link(i).ok().is_some_and(|l| l.state().online() && l.has("agents2"))) {
        Some(i) => i,
        None => { localengine::mark_used_in(&localengine::dir()); let i = localengine::ensure()?; let _ = remote::link(&i); if !localengine::wait_ready(&i, 20) { return Err("The background engine did not answer".into()) } i }
    };
    Ok((id, root.to_string()))
}
fn call(mid: &str, f: &str, a: Value) -> Result<Value, String> { remote::call(&remote::join(mid, "/"), f, a) }

impl Workspace {
    /// Claude's tern_vars, tern_signin and tern_http: answered on the machine; what needs the person waits for them.
    pub fn vars_tool(&mut self, n: u64, tool: &str, a: &Value, p: &crate::core::store::Project, cx: &mut Context<Self>) {
        let (tool, a, root, off) = (tool.to_string(), a.clone(), p.root.clone(), self.saved.settings.engine_off);
        cx.spawn(async move |w, cx| {
            let ex = cx.background_executor().clone();
            let bg = move |f: Box<dyn FnOnce() -> Result<Value, String> + Send>| ex.spawn(async move { f() });
            let r2 = root.clone();
            let dest = match cx.background_executor().spawn(async move { dest_bg(&r2, off) }).await { Ok(d) => d, Err(e) => { crate::core::db::mcp::web_reply(n, Err(e)); return } };
            let (mid, host_root) = dest;
            // wait for the person (an ask's state on the machine, or a decision here), showing it meanwhile
            let out: Result<String, String> = match (tool.as_str(), a["op"].as_str().unwrap_or("")) {
                ("tern_vars", "list") | ("tern_vars", "") => { let (m, h) = (mid.clone(), host_root.clone()); bg(Box::new(move || call(&m, "vars_list", json!({ "root": h })))).await.map(|v| list_words(&v)) }
                ("tern_vars", "describe") => { let (m, a2) = (mid.clone(), a.clone()); bg(Box::new(move || call(&m, "vars_describe", json!({ "name": a2["name"], "desc": a2["desc"], "help": a2["help"] })))).await.map(|_| "Saved".into()) }
                ("tern_vars", "request") => {
                    let (m, a2, h) = (mid.clone(), a.clone(), host_root.clone());
                    match bg(Box::new(move || call(&m, "vars_ask", json!({ "fields": a2["fields"], "why": a2["why"], "root": h })))).await {
                        Err(e) => Err(e),
                        Ok(v) if v["state"] == "done" => Ok(v["note"].as_str().unwrap_or("Set already").to_string()),
                        Ok(v) => { let id = v["id"].as_str().unwrap_or("").to_string(); wait_ask(&w, cx, &mid, &id, 15 * 60).await.and_then(|st| said(&st)) }
                    }
                }
                ("tern_vars", o) => Err(format!("Unknown op {o}: list, request, describe")),
                ("tern_signin", _) => {
                    let recipe = a["recipe"].as_str().unwrap_or("").to_string();
                    let known = remote::signin::recipe(&recipe);
                    let cmd: Vec<String> = a["command"].as_array().map(|x| x.iter().filter_map(|y| y.as_str().map(String::from)).collect()).unwrap_or_default();
                    if known.is_none() && cmd.is_empty() { Err("Say a recipe (gh, glab, gcloud, az, aws, vercel, wrangler) or the command".into()) }
                    else {
                        // a command Tern does not know: the machine asks the person first (an approval on their devices)
                        let (m, a2) = (mid.clone(), json!({ "recipe": recipe, "cmd": cmd, "why": a["why"], "tool": a["tool"] }));
                        match bg(Box::new(move || call(&m, "signin_start", a2))).await {
                            Err(e) => Err(e),
                            Ok(v) => {
                                let mut id = v["id"].as_str().unwrap_or("").to_string();
                                let mut r: Result<String, String> = Ok(String::new());
                                if let Some(ap) = v["approve"].as_str() { match wait_ask(&w, cx, &mid, ap, 15 * 60).await { Ok(st) if st["state"] == "done" => id = st["next"].as_str().unwrap_or("").to_string(), Ok(_) => r = Err("The person did not approve that sign-in".into()), Err(e) => r = Err(e) } }
                                if r.is_ok() { wait_ask(&w, cx, &mid, &id, 15 * 60).await.and_then(|st| said(&st)) } else { r }
                            }
                        }
                    }
                }
                ("tern_http", _) => {
                    let mut req = a.clone(); req["root"] = json!(host_root);
                    let mut tries = 0; let mut out = Err("Not called".to_string());
                    while tries < 2 {
                        tries += 1;
                        let (m, r) = (mid.clone(), req.clone());
                        match bg(Box::new(move || call(&m, "vars_http", r))).await {
                            Err(e) => { out = Err(e); break }
                            Ok(v) if v["needs_approval"] == true => {
                                // the machine asked the person (on every device of theirs); then the call again
                                let host = v["host"].as_str().unwrap_or("").to_string();
                                match wait_ask(&w, cx, &mid, v["approve"].as_str().unwrap_or(""), 14 * 60).await { Ok(st) if st["state"] == "done" => {}, Ok(_) => { out = Err(format!("The person did not allow that secret to go to {host}")); break } Err(e) => { out = Err(e); break } }
                            }
                            Ok(v) => { out = Ok(format!("HTTP {}\n{}", v["status"], v["body"].as_str().unwrap_or(""))); break }
                        }
                    }
                    out
                }
                _ => Err("Unknown tool".into()),
            };
            let _ = w.update(cx, |w, cx| { w.vars_refresh(&mid, cx); });
            crate::core::db::mcp::web_reply(n, out);
        }).detach();
    }

    /// Read a machine's open asks and its variables again (cards and the page follow).
    pub fn vars_refresh(&mut self, mid: &str, cx: &mut Context<Self>) {
        let m = mid.to_string();
        cx.spawn(async move |w, cx| {
            let m2 = m.clone();
            if let Ok(v) = cx.background_executor().spawn(async move { call(&m2, "vars_list", json!({})) }).await { let _ = w.update(cx, |w, cx| w.vars_apply(&m, &v, cx)); }
        }).detach();
    }
    pub fn vars_apply(&mut self, mid: &str, v: &Value, cx: &mut Context<Self>) {
        let asks: Vec<Ask> = serde_json::from_value(v["requests"].clone()).unwrap_or_default();
        let list: Vec<View> = serde_json::from_value(v["vars"].clone()).unwrap_or_default();
        let before = self.vars.asks.iter().filter(|(m, _)| m == mid).count();
        self.vars.asks.retain(|(m, _)| m != mid);
        let fresh = asks.len() > before;
        self.vars.asks.extend(asks.into_iter().map(|a| (mid.to_string(), a)));
        // what was typed into a card that is gone is dropped (never kept in memory longer than needed)
        let live: Vec<String> = self.vars.asks.iter().map(|(_, a)| a.id.clone()).collect();
        self.vars.inputs.retain(|k, _| k.starts_with("page:") || live.iter().any(|i| k.starts_with(&format!("{i}:"))));
        self.vars.busy = false;
        self.vars.lists.insert(mid.to_string(), list);
        // a new one while Tern is not in front: said
        if fresh && !self.window_active { crate::core::files::notify("Tern", "Claude needs something from you (a value or a sign-in)"); }
        cx.notify();
    }
    /// Every 3 s: the asks of the open project's machine (this Mac's engine for a project here), so a card shows in the
    /// chat; in Agents, every connected machine's.
    pub fn vars_tick(&mut self, cx: &mut Context<Self>) {
        let mut ids: Vec<String> = vec![];
        if let Some(r) = self.project().map(|p| p.root.clone()) { if let Some((m, _)) = remote::split(&r) { ids.push(m.to_string()); } else if let Some(e) = self.engine_online() { ids.push(e); } }
        if self.center == crate::ui::shell::Center::Agents { for (i, s) in &self.remote.states { if s.online() && !ids.contains(i) && remote::link(i).ok().is_some_and(|l| l.has("agents2")) { ids.push(i.clone()); } } }
        for id in ids.into_iter().filter(|i| remote::link(i).ok().is_some_and(|l| l.state().online() && l.has("agents2"))) { self.vars_refresh(&id, cx); }
    }

    fn vars_input(&mut self, key: &str, secret: bool, ph: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let ph = ph.to_string();
        self.vars.inputs.entry(key.to_string()).or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder(ph).masked(secret))).clone()
    }
    /// The asks open for the person: on this machine (None: on all). (A kind this version does not know has no card.)
    pub fn vars_open<'a>(&'a self, only: Option<&'a str>) -> impl Iterator<Item = &'a (String, Ask)> {
        self.vars.asks.iter().filter(move |(m, a)| a.state == "open" && matches!(a.kind.as_str(), "approve" | "vars" | "signin") && only.is_none_or(|o| o == m))
    }
    /// The text fields shown on an ask's card.
    pub fn vars_fields(&self, ask: &str) -> Vec<Entity<InputState>> {
        let pre = format!("{ask}:"); self.vars.inputs.iter().filter(|(k, _)| k.starts_with(&pre)).map(|x| x.1.clone()).collect()
    }
    /// The cards for what waits for the person on machine `mid`, above session `sid`'s message box: as high as they are, up to a part of
    /// the window, then they scroll (only those in view are built).
    pub fn vars_cards(&mut self, t: &Theme, sid: &str, mid: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ids: Vec<(String, String)> = self.vars_open(Some(mid)).map(|(m, a)| (m.clone(), a.id.clone())).collect();
        if ids.is_empty() { return None }
        // (a value typed or pasted into a card out of view still goes there)
        let fields: Vec<(usize, gpui_kit::FocusHandle)> = ids.iter().enumerate().flat_map(|(at, (_, a))| self.vars_fields(a).into_iter().map(move |i| (at, i))).map(|(at, i)| (at, gpui_kit::Focusable::focus_handle(i.read(cx), cx))).collect();
        let (tt, last) = (*t, ids.len() - 1);
        let list = crate::ui::kit::long_rows(SharedString::from(format!("vars-{sid}")), ids, 120., move |w, i, (m, a), window, cx| div().w_full().when(i < last, |d| d.pb(px(8.))).children(w.vars_card(&tt, m, a, window, cx)).into_any_element(), window, cx).typed_in(&fields, window);
        Some(div().w_full().flex().flex_col().max_h(window.viewport_size().height * 0.4).child(list.w_full()).into_any_element())
    }
    /// One of them.
    pub fn vars_card(&mut self, t: &Theme, mid: &str, ask: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (mid, a) = self.vars_open(Some(mid)).find(|(_, a)| a.id == ask)?.clone();
        Some(self.vars_card_of(t, mid, a, window, cx))
    }
    fn vars_card_of(&mut self, t: &Theme, mid: String, a: Ask, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let place = self.machine_name(&remote::join(&mid, "/"));
        if a.kind == "approve" {
            let (m1, m2, i1, i2) = (mid.clone(), mid.clone(), a.id.clone(), a.id.clone());
            let yes = if a.action["kind"] == "hosts" { format!("Allow {}", a.action["host"].as_str().unwrap_or("")) } else { "Run it".to_string() };
            return card(t, &format!("vc-{}", a.id)).child(head(t, "lock", &format!("{} ({place})", a.tool))).child(div().text_size(px(13.)).child(a.note.clone()))
                .child(div().flex().flex_wrap().gap(px(8.)).child(primary(t).id(SharedString::from(format!("vc-yes-{}", a.id))).relative().child(probe(format!("vc-yes-{}", a.id))).child(yes).on_click(cx.listener(move |w, _, _, cx| w.vars_answer(&m1, &i1, true, cx))))
                    .child(ghost(t).id(SharedString::from(format!("vc-no-{}", a.id))).relative().child(probe(format!("vc-no-{}", a.id))).child("Don't allow").on_click(cx.listener(move |w, _, _, cx| w.vars_answer(&m2, &i2, false, cx))))).into_any_element();
        }
        if a.kind == "vars" {
            let mut col = card(t, &format!("va-{}", a.id)).child(head(t, "lock", &format!("Claude asks for {} on {place}", if a.fields.len() == 1 { "a value".to_string() } else { format!("{} values", a.fields.len()) })));
            if !a.why.is_empty() { col = col.child(div().text_size(px(12.5)).text_color(t.mu).child(format!("Claude: “{}”", a.why))); }
            col = col.child(div().text_size(px(11.5)).text_color(t.fa).child("Kept on that machine only. Claude and the chat never see what you type here."));
            for f in a.fields.iter().filter(|f| !f.set) {
                let key = format!("{}:{}", a.id, f.name);
                let inp = self.vars_input(&key, f.secret, if f.secret { "Paste or type it (hidden)" } else { "Its value" }, window, cx);
                let (i2, help) = (inp.clone(), f.help.clone());
                col = col.child(div().flex().flex_col().gap(px(4.))
                    .child(div().flex().items_center().gap(px(6.)).child(div().font_family(MONO).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(f.name.clone())).child(div().text_size(px(11.)).text_color(t.fa).child(if f.secret { "secret" } else { "plain" })))
                    .when(!f.desc.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.mu).child(f.desc.clone())))
                    .child(div().flex().items_center().gap(px(6.)).child(div().flex_1().min_w(px(160.)).child(Input::new(&inp)))
                        .child(ghost(t).id(SharedString::from(format!("va-paste-{key}"))).relative().child(probe(format!("va-paste-{key}"))).child("Paste").on_click(cx.listener(move |_, _, window, cx| { if let Some(s) = cx.read_from_clipboard().and_then(|c| c.text()) { i2.update(cx, |st, cx| st.set_value(s.trim().to_string(), window, cx)); } }))))
                    .when(!help.is_empty(), |d| { let h = help.clone(); d.child(div().id(SharedString::from(format!("va-help-{key}"))).cursor_pointer().text_size(px(12.)).text_color(t.blue).hover(|s| s.underline()).child(format!("Where do I get this? ({})", remote::vars::host_of(&help))).on_click(move |_, _, cx| crate::ui::opener::open_out(&h, cx))) }));
            }
            let (m1, m2, id1, id2, names) = (mid.clone(), mid.clone(), a.id.clone(), a.id.clone(), a.fields.iter().filter(|f| !f.set).map(|f| (f.name.clone(), f.secret, f.desc.clone(), f.help.clone())).collect::<Vec<_>>());
            col = col.child(div().flex().flex_wrap().gap(px(8.))
                .child(primary(t).id(SharedString::from(format!("va-save-{}", a.id))).relative().child(probe(format!("va-save-{}", a.id))).child("Save").on_click(cx.listener(move |w, _, window, cx| w.vars_save_form(&m1, &id1, &names, window, cx))))
                .child(ghost(t).id(SharedString::from(format!("va-drop-{}", a.id))).relative().child(probe(format!("va-drop-{}", a.id))).child("Not now").on_click(cx.listener(move |w, _, _, cx| { let (m, i) = (m2.clone(), id2.clone()); w.vars.asks.retain(|(_, x)| x.id != i); std::thread::spawn(move || { let _ = call(&m, "vars_ask_drop", json!({ "id": i })); }); cx.notify(); }))));
            col.into_any_element()
        } else {
            let key = format!("{}:paste", a.id);
            let inp = self.vars_input(&key, false, "Paste the address the browser ended on, or the code it shows", window, cx);
            let host = remote::vars::host_of(&a.url);
            let (u1, c1, c2, m1, id1, m2, id2, i2) = (a.url.clone(), a.code.clone(), a.code.clone(), mid.clone(), a.id.clone(), mid.clone(), a.id.clone(), inp.clone());
            let mut col = card(t, &format!("vs-{}", a.id)).child(head(t, "globe", &format!("Sign {place} in to {}", a.tool)));
            if !a.why.is_empty() { col = col.child(div().text_size(px(12.5)).text_color(t.mu).child(format!("Claude: “{}”", a.why))); }
            if !a.code.is_empty() { col = col.child(div().flex().items_center().gap(px(10.)).child(div().font_family(MONO).text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(a.code.clone()))
                .child(ghost(t).id(SharedString::from(format!("vs-copy-{}", a.id))).relative().child(probe(format!("vs-copy-{}", a.id))).child("Copy code").on_click(cx.listener(move |w, _, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(c1.clone())); w.flash("Code copied", cx); })))); }
            if !a.url.is_empty() {
                col = col.child(div().text_size(px(12.5)).flex().flex_wrap().gap(px(4.)).child(div().child("Opens")).child(div().font_weight(FontWeight::SEMIBOLD).child(host.clone())).child(div().text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().max_w(px(360.)).child(a.url.clone())))
                    .child(div().flex().flex_wrap().gap(px(8.)).child(primary(t).id(SharedString::from(format!("vs-open-{}", a.id))).relative().child(probe(format!("vs-open-{}", a.id))).child(if a.code.is_empty() { "Open".to_string() } else { "Copy code and open".to_string() }).on_click(cx.listener(move |_, _, _, cx| { if !c2.is_empty() { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(c2.clone())); } if !cfg!(test) { crate::ui::opener::open_out(&u1, cx); } }))));
            } else { col = col.child(div().text_size(px(12.5)).text_color(t.mu).child(if a.note.is_empty() { "Starting…".to_string() } else { a.note.clone() })); }
            col = col.child(div().flex().items_center().gap(px(6.)).child(div().flex_1().min_w(px(160.)).child(Input::new(&inp)))
                .child(ghost(t).id(SharedString::from(format!("vs-send-{}", a.id))).relative().child(probe(format!("vs-send-{}", a.id))).child("Send").on_click(cx.listener(move |_, _, window, cx| { let text = i2.read(cx).value().trim().to_string(); if text.is_empty() { return } i2.update(cx, |s, cx| s.set_value("", window, cx)); let (m, i) = (m1.clone(), id1.clone()); cx.spawn(async move |w, cx| { let r = cx.background_executor().spawn(async move { call(&m, "signin_paste", json!({ "id": i, "text": text })) }).await; let _ = w.update(cx, |w, cx| { if let Err(e) = r { w.flash(&e, cx); } }); }).detach(); }))))
                .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().text_size(px(11.5)).text_color(t.fa).child(if a.note.is_empty() { String::new() } else { a.note.clone() }))
                    .child(ghost(t).id(SharedString::from(format!("vs-cancel-{}", a.id))).relative().child(probe(format!("vs-cancel-{}", a.id))).child("Cancel").on_click(cx.listener(move |w, _, _, cx| { let (m, i) = (m2.clone(), id2.clone()); w.vars.asks.retain(|(_, x)| x.id != i); std::thread::spawn(move || { let _ = call(&m, "signin_cancel", json!({ "id": i })); }); cx.notify(); }))));
            col.into_any_element()
        }
    }
    fn vars_answer(&mut self, mid: &str, id: &str, yes: bool, cx: &mut Context<Self>) {
        self.vars.asks.retain(|(_, a)| a.id != id);
        let (m, i) = (mid.to_string(), id.to_string());
        cx.spawn(async move |w, cx| {
            let m2 = m.clone();
            let r = cx.background_executor().spawn(async move { call(&m2, "ask_answer", json!({ "id": i, "yes": yes })) }).await;
            let _ = w.update(cx, |w, cx| { if let Err(e) = r { w.flash(&e, cx); } w.vars_refresh(&m, cx); });
        }).detach();
        cx.notify();
    }
    /// Save what was typed in a form: each value goes to the machine (vars_set), the fields are emptied.
    fn vars_save_form(&mut self, mid: &str, ask: &str, fields: &[(String, bool, String, String)], window: &mut Window, cx: &mut Context<Self>) {
        let mut sets = vec![];
        for (name, secret, desc, help) in fields {
            let key = format!("{ask}:{name}");
            let Some(inp) = self.vars.inputs.get(&key).cloned() else { continue };
            let val = inp.read(cx).value().to_string();
            if val.trim().is_empty() { continue }
            inp.update(cx, |s, cx| s.set_value("", window, cx));
            sets.push(json!({ "name": name, "value": val.trim(), "secret": secret, "desc": desc, "help": help }));
        }
        if sets.is_empty() { self.flash("Type or paste a value first", cx); return }
        let m = mid.to_string();
        cx.spawn(async move |w, cx| {
            let m2 = m.clone();
            let r = cx.background_executor().spawn(async move { for s in sets { call(&m2, "vars_set", s)?; } Ok::<_, String>(()) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(()) => w.flash("Saved on that machine", cx), Err(e) => w.flash(&e, cx) } w.vars_refresh(&m, cx); });
        }).detach();
    }

    /// Agents → Variables of a machine: each with its kind, description, what uses it, when it was last set; Replace,
    /// Remove (asked first); a new one.
    pub fn vars_page(&mut self, t: &Theme, mid: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.vars.lists.contains_key(mid) && !self.vars.busy { self.vars.busy = true; self.vars_refresh(mid, cx); }
        let list = self.vars.lists.get(mid).cloned().unwrap_or_default();
        let place = self.machine_name(&remote::join(mid, "/"));
        let mut col = div().flex().flex_col().gap(px(12.)).child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(format!("Variables on {place}")))
            .child(div().text_size(px(12.5)).text_color(t.mu).child("Named values connectors and MCP servers use as {{NAME}}: filled in on that machine when the program starts. A secret is never shown again (Replace it). Claude sees only names and descriptions, and asks for a missing one with a form."));
        if list.is_empty() { col = col.child(div().text_size(px(12.5)).text_color(t.fa).child("None yet. Add one below, or ask Claude to set up a connector: it asks for what it needs.")); }
        let confirm = self.vars.confirm_remove.clone();
        for x in &list {
            let key = format!("page:{mid}:{}", x.name);
            let inp = self.vars_input(&key, x.secret, if x.secret { "New value (hidden)" } else { "New value" }, window, cx);
            let (m1, n1, i1, s1, m2, n2) = (mid.to_string(), x.name.clone(), inp.clone(), x.secret, mid.to_string(), x.name.clone());
            let asking = confirm.as_deref() == Some(x.name.as_str());
            let when = if x.updated > 0 { format!("{} {} by {}", if x.set { "set" } else { "empty" }, crate::ui::agents::ago(x.updated), x.updated_by) } else { "not set".into() };
            col = col.child(card(t, &format!("vp-{}", x.name)).child(div().flex().items_center().gap(px(8.)).min_w_0().child(div().font_family(MONO).font_weight(FontWeight::SEMIBOLD).child(x.name.clone())).child(div().text_size(px(11.5)).text_color(t.fa).child(if x.secret { "secret" } else { "plain" })).child(div().flex_1()).child(div().text_size(px(11.5)).text_color(t.fa).child(when)))
                .when(!x.desc.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child(x.desc.clone())))
                .when(!x.secret && !x.value.is_empty(), |d| d.child(div().font_family(MONO).text_size(px(12.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(x.value.clone())))
                .child(div().text_size(px(11.5)).text_color(t.fa).child(format!("{}{}", if x.used_by.is_empty() { "Not used yet".to_string() } else { format!("Used by {}", x.used_by.join(", ")) }, if x.hosts.is_empty() { String::new() } else { format!(" · goes only to {}", x.hosts.join(", ")) })))
                .child(div().flex().flex_wrap().items_center().gap(px(6.)).child(div().flex_1().min_w(px(160.)).child(Input::new(&inp)))
                    .child(ghost(t).id(SharedString::from(format!("vp-set-{}", x.name))).relative().child(probe(format!("vp-set-{}", x.name))).child(if x.set { "Replace" } else { "Set" }).on_click(cx.listener(move |w, _, window, cx| { let val = i1.read(cx).value().trim().to_string(); if val.is_empty() { w.flash("Type or paste the new value first", cx); return } i1.update(cx, |s, cx| s.set_value("", window, cx)); w.vars_call(&m1, "vars_set", json!({ "name": n1, "value": val, "secret": s1 }), "Saved", cx); })))
                    .child(ghost(t).id(SharedString::from(format!("vp-rm-{}", x.name))).relative().child(probe(format!("vp-rm-{}", x.name))).child(if asking { "Remove: sure?" } else { "Remove" }).on_click(cx.listener(move |w, _, _, cx| { if w.vars.confirm_remove.as_deref() == Some(n2.as_str()) { w.vars.confirm_remove = None; w.vars_call(&m2, "vars_remove", json!({ "name": n2 }), "Removed", cx); } else { w.vars.confirm_remove = Some(n2.clone()); cx.notify(); } })))).into_any_element());
        }
        // a new one
        let (nk, vk, dk) = (format!("page:{mid}:+name"), format!("page:{mid}:+value"), format!("page:{mid}:+desc"));
        let plain = self.vars.new_plain;
        let ni = self.vars_input(&nk, false, "NAME (GITHUB_TOKEN)", window, cx);
        let vi = self.vars_input(&format!("{vk}:{plain}"), !plain, "Value", window, cx);
        let di = self.vars_input(&dk, false, "What it is for (optional)", window, cx);
        let (m3, a1, a2, a3) = (mid.to_string(), ni.clone(), vi.clone(), di.clone());
        col = col.child(card(t, "vp-new").child(head(t, "plus", "Add a variable"))
            .child(div().flex().flex_wrap().gap(px(6.)).child(div().w(px(200.)).child(Input::new(&ni))).child(div().flex_1().min_w(px(160.)).child(Input::new(&vi))))
            .child(Input::new(&di))
            .child(div().flex().flex_wrap().gap(px(8.)).child(ghost(t).id("vp-kind").relative().child(probe("vp-kind")).child(if plain { "Plain (readable)" } else { "Secret (never shown again)" }).on_click(cx.listener(|w, _, _, cx| { w.vars.new_plain = !w.vars.new_plain; cx.notify(); })))
                .child(primary(t).id("vp-add").relative().child(probe("vp-add")).child("Add").on_click(cx.listener(move |w, _, window, cx| {
                    let name = a1.read(cx).value().trim().to_uppercase(); let val = a2.read(cx).value().trim().to_string(); let desc = a3.read(cx).value().trim().to_string();
                    if name.is_empty() || val.is_empty() { w.flash("A name and a value", cx); return }
                    if let Err(e) = remote::vars::name_ok(&name) { w.flash(&e, cx); return }
                    for i in [&a1, &a2, &a3] { i.update(cx, |s, cx| s.set_value("", window, cx)); }
                    let secret = !w.vars.new_plain;
                    w.vars_call(&m3, "vars_set", json!({ "name": name, "value": val, "secret": secret, "desc": desc }), "Added", cx);
                }))))
            .into_any_element());
        col.into_any_element()
    }
    fn vars_call(&mut self, mid: &str, f: &'static str, a: Value, done: &'static str, cx: &mut Context<Self>) {
        let m = mid.to_string();
        cx.spawn(async move |w, cx| {
            let m2 = m.clone();
            let r = cx.background_executor().spawn(async move { call(&m2, f, a) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(_) => w.flash(done, cx), Err(e) => w.flash(&e, cx) } w.vars_refresh(&m, cx); });
        }).detach();
    }
}

fn card(t: &Theme, id: &str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).p(px(12.)).rounded(px(12.)).bg(t.island2).border_1().border_color(t.amber.opacity(0.6)).flex().flex_col().gap(px(8.))
}
fn head(t: &Theme, ic: &str, title: &str) -> gpui_kit::Div { div().flex().items_center().gap(px(8.)).child(icon(ic, 14., t.amber)).child(div().font_weight(FontWeight::SEMIBOLD).child(title.to_string())) }
/// The variables in words, for Claude: names, kinds, descriptions, what uses them (plain values shown).
pub fn list_words(v: &Value) -> String {
    let list: Vec<View> = serde_json::from_value(v["vars"].clone()).unwrap_or_default();
    if list.is_empty() { return "No variables on this machine yet. Use op request for what you need (with a description and where to get it).".into() }
    let mut s = String::from("Variables on this machine (use them as {{NAME}}; a secret's value is never shown):\n");
    for x in list { s.push_str(&format!("- {} · {}{} · {}{}{}{}\n", x.name, if x.secret { "secret" } else { "plain" }, if x.set { "" } else { " · NOT SET" }, if x.desc.is_empty() { "no description" } else { &x.desc }, if !x.secret && !x.value.is_empty() { format!(" · value {}", x.value) } else { String::new() }, if x.used_by.is_empty() { String::new() } else { format!(" · used by {}", x.used_by.join(", ")) }, if x.scope.is_empty() { String::new() } else { format!(" · only for {}", x.scope) })); }
    s
}
/// Wait for an ask on the machine to be answered, refreshing the cards meanwhile: what Claude is told.
async fn wait_ask(w: &gpui_kit::WeakEntity<Workspace>, cx: &mut gpui_kit::AsyncApp, mid: &str, id: &str, secs: u64) -> Result<Value, String> {
    let _ = w.update(cx, |w, cx| w.vars_refresh(mid, cx));
    let t0 = std::time::Instant::now();
    loop {
        cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
        let (m, i) = (mid.to_string(), id.to_string());
        let st = cx.background_executor().spawn(async move { call(&m, "vars_ask_state", json!({ "id": i })) }).await;
        let _ = w.update(cx, |w, cx| w.vars_refresh(mid, cx));
        match st {
            Err(e) => return Err(e),
            Ok(v) => match v["state"].as_str().unwrap_or("") {
                "open" => {}
                "gone" => return Err("That ask is gone (over an hour old)".into()),
                _ => return Ok(v),
            },
        }
        if t0.elapsed().as_secs() > secs { return Err("Nobody answered in time: ask again when the person is there".into()) }
    }
}

/// What Claude is told when an ask ended (never a value, a code or the sign-in's screen).
fn said(v: &Value) -> Result<String, String> {
    let set: Vec<String> = v["set"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    match v["state"].as_str().unwrap_or("") {
        "done" if v["kind"] == "signin" => Ok("Signed in".into()),
        "done" => Ok(format!("Set: {} (use them as {{{{NAME}}}})", set.join(", "))),
        "dropped" => Err(format!("The person chose Not now{}", if set.is_empty() { String::new() } else { format!(" (set: {})", set.join(", ")) })),
        "failed" => Err("The sign-in did not finish (the person sees why on their card)".into()),
        s => Err(format!("Ended: {s}")),
    }
}
