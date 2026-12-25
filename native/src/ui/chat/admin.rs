//! Tern's own editors for Claude Code's settings and tools (ClaudeAdmin.tsx): /config, /permissions, /hooks, /doctor,
//! /login, /output-style, /theme, /add-dir, /agents, /btw, /changes, /ultrareview, /remote-control, /chrome, /skills.
//! settings.json files are read and written in place; only the edited key changes.
use super::rows::{fmt_k, markdown};
use super::screens::screen_row;
use crate::core::store::{Project, Session};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, ElementId, Entity, FontWeight, SharedString, Window};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Default)]
pub struct AdminUi { pub scope: String, pub tab: String, pub inputs: HashMap<String, Entity<InputState>>, pub log: Vec<(String, String)>, pub busy: bool, pub hook_ev: String, pub checks: Option<Vec<(String, bool, String, String)>>, pub account: Option<String>, pub remote: bool, pub result: Option<Result<Value, String>>, pub raw: Option<Entity<TextareaState>> }

const SCOPES: [(&str, &str); 3] = [("user", "All projects"), ("project", "This project (shared)"), ("local", "This project (just me)")];
const EVENTS: [&str; 9] = ["PreToolUse", "PostToolUse", "UserPromptSubmit", "Stop", "SubagentStop", "SessionStart", "SessionEnd", "Notification", "PreCompact"];

/// Claude's settings file of a scope. A project on another machine: that machine's files (Claude runs there).
pub fn settings_path(scope: &str, root: &str) -> String {
    match scope { "user" => format!("{}/.claude/settings.json", home_for(root)), "project" => format!("{root}/.claude/settings.json"), _ => format!("{root}/.claude/settings.local.json") }
}
/// The home folder Claude uses for a project: this Mac's, or the other machine's (as a tern:// path).
pub fn home_for(root: &str) -> String {
    match crate::core::remote::split(root) {
        Some((id, _)) => crate::core::remote::join(id, &crate::core::remote::told().online.get(id).map(|x| x.0.clone()).unwrap_or_else(|| "/~".into())),
        None => crate::backend::extras::claude_home(),
    }
}
/// Whether the file is there (a file of another machine: as last read).
pub fn settings_exists(path: &str) -> bool {
    if crate::core::remote::is_remote(path) { return matches!(crate::core::remote::text_cached(path), Some(Ok(Some(_)))) }
    std::path::Path::new(path).exists()
}
/// (object, error, raw text)
static SETTINGS_KEPT: crate::core::memo::Memo<(Value, Option<String>, String)> = crate::core::memo::Memo::new();
/// (0.11.3) The screens draw from it every frame: a file here is read again only when it changes (core::memo).
pub fn read_settings(path: &str) -> (Value, Option<String>, String) {
    if crate::core::remote::is_remote(path) { return read_settings_now(path) }
    SETTINGS_KEPT.get(path, crate::core::memo::FILES_TTL, &crate::core::memo::stamp(&[path]), || read_settings_now(path))
}
fn read_settings_now(path: &str) -> (Value, Option<String>, String) {
    let t = if crate::core::remote::is_remote(path) {
        if path.contains("/~/") { return (json!({}), Some("Not connected to the other machine".into()), "{}".into()) }
        match crate::core::remote::text_cached(path) { None => return (json!({}), Some("Reading it from the other machine…".into()), "{}".into()), Some(Err(e)) => return (json!({}), Some(format!("Could not read it: {e}")), "{}".into()), Some(Ok(t)) => t.unwrap_or_default() }
    } else { std::fs::read_to_string(path).unwrap_or_default() };
    if t.trim().is_empty() { return (json!({}), None, "{}".into()) }
    match serde_json::from_str::<Value>(&t) { Ok(v) if v.is_object() => { let raw = serde_json::to_string_pretty(&v).unwrap_or_default(); (v, None, raw) } Ok(_) => (json!({}), Some("This file is not a JSON object".into()), t), Err(e) => (json!({}), Some(format!("This file is not valid JSON: {}", e.to_string().chars().take(80).collect::<String>())), t) }
}
/// Raw JSON: the whole file as written (also over a file there that is not valid JSON), only if it did not change
/// there since it was read.
pub fn write_settings_whole(path: &str, v: &Value) -> Result<(), String> {
    SETTINGS_KEPT.forget(path);
    if path.contains("/~/") || crate::core::remote::text_cached(path).is_none() { return Err("Not read from the other machine yet: try again in a moment".into()) }
    crate::core::remote::text_put_async(path, &(serde_json::to_string_pretty(v).unwrap_or_default() + "\n"));
    Ok(())
}
pub fn write_settings(path: &str, v: &Value) -> Result<(), String> {
    // forgotten now and once written (core::memo: a read meanwhile is never kept)
    struct Again<'a>(&'a str); impl Drop for Again<'_> { fn drop(&mut self) { SETTINGS_KEPT.forget(self.0); } }
    SETTINGS_KEPT.forget(path); let _again = Again(path);
    if crate::core::remote::is_remote(path) {
        // only a file that was read (never write defaults over one that is still being read)
        let Some(Ok(before)) = (if path.contains("/~/") { None } else { crate::core::remote::text_cached(path) }) else { return Err("Not read from the other machine yet: try again in a moment".into()) };
        // a file there that is not valid JSON: written whole (a repair), still only if it did not change meanwhile
        if before.as_deref().is_some_and(|t| !t.trim().is_empty() && serde_json::from_str::<Value>(t).is_err()) { return write_settings_whole(path, v) }
        // only what changed goes, applied there to the file as it is then (what changed there meanwhile stays)
        let before: Value = before.as_deref().filter(|t| !t.trim().is_empty()).and_then(|t| serde_json::from_str(t).ok()).unwrap_or(json!({}));
        crate::core::remote::json_patch_async(path, &before, v); return Ok(())
    }
    if let Some(d) = std::path::Path::new(path).parent() { let _ = std::fs::create_dir_all(d); }
    std::fs::write(path, serde_json::to_string_pretty(v).unwrap_or_default() + "\n").map_err(|e| e.to_string())
}
fn unset(o: &mut Value, k: &str, v: Value) { if let Some(m) = o.as_object_mut() { if v.is_null() || v == json!("") || v == json!(false) { m.remove(k); } else { m.insert(k.into(), v); } } }

type Commit = std::rc::Rc<dyn Fn(&mut Workspace, String, &mut Context<Workspace>)>;
type Press = std::rc::Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;
fn seg_row(t: &Theme, id: &str, opts: Vec<(String, String)>, cur: &str, on: Commit, cx: &mut Context<Workspace>) -> AnyElement {
    let mut d = div().flex().flex_wrap().items_center().p(px(2.)).rounded(px(9.)).bg(t.island2).gap(px(2.));
    for (v, l) in opts { let o = v == cur; let (v2, f) = (v.clone(), on.clone()); d = d.child(div().id(SharedString::from(format!("{id}-{v}"))).relative().child(probe(format!("adm-{id}-{v}"))).h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).when(o, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!o, |d| d.text_color(t.mu)).child(l).on_click(cx.listener(move |w, _, _, cx| { f(w, v2.clone(), cx); cx.notify(); }))); }
    d.into_any_element()
}
fn press(t: &Theme, id: &str, l: &str, primary_: bool, f: Press, cx: &mut Context<Workspace>) -> AnyElement {
    let b = if primary_ { primary(t) } else { chip(t) }; b.id(SharedString::from(id.to_string())).relative().child(probe(format!("adm-{id}"))).child(l.to_string()).on_click(cx.listener(move |w, _, window, cx| f(w, window, cx))).into_any_element()
}
/// A line of an admin screen: a name and what goes with it.
fn line(t: &Theme, k: AnyElement, v: AnyElement) -> gpui_kit::Div { div().min_h(px(40.)).flex().items_center().gap(px(14.)).border_b_1().border_color(t.bd).py(px(4.)).child(div().flex_1().min_w_0().child(k)).child(v) }
/// The rows of the screens whose lists grow.
enum Rule { Head(&'static str), Note(&'static str), Rule(&'static str, String), Add(Entity<InputState>) }
enum Hook { Note(&'static str), One(String, usize, Option<String>, String), Head, Event, Match(Entity<InputState>), Cmd(Entity<InputState>, Commit) }
enum Agent { Head(&'static str), Note(&'static str), Run(String, crate::core::claude::AgentInfo), Kind(String) }

impl Workspace {
    fn admin(&mut self, sid: &str) -> &mut AdminUi { &mut self.panes_ui.get_mut(sid).unwrap().admin }
    /// A text field of a screen, created once; Enter (and leaving it, when `on_blur`) commits it.
    fn admin_input(&mut self, sid: &str, key: &str, ph: &str, init: &str, on_blur: bool, commit: Commit, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(i) = self.panes_ui[sid].admin.inputs.get(key) { return i.clone() }
        let (ph, init) = (ph.to_string(), init.to_string());
        let inp = cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder(ph); s.set_value(init, window, cx); s });
        let sub = cx.subscribe(&inp, move |w: &mut Workspace, st, ev: &InputEvent, cx| match ev { InputEvent::PressEnter { .. } => { let v = st.read(cx).value().to_string(); commit(w, v, cx); cx.notify(); } InputEvent::Blur if on_blur => { let v = st.read(cx).value().to_string(); commit(w, v, cx); cx.notify(); } _ => {} });
        let u = self.panes_ui.get_mut(sid).unwrap(); u.admin.inputs.insert(key.into(), inp.clone()); u._subs.push(sub);
        inp
    }
    fn clear_input(&mut self, sid: &str, key: &str) { self.panes_ui.get_mut(sid).unwrap().admin.inputs.remove(key); }
    fn update_settings(&mut self, path: &str, f: impl FnOnce(&mut Value), cx: &mut Context<Self>) {
        let (mut v, err, _) = read_settings(path);
        if let Some(e) = err { self.flash(if e.starts_with("Reading") { "Still reading it from the other machine: try again in a moment" } else { "Fix the JSON first (Raw tab)" }, cx); return }
        f(&mut v);
        if let Err(e) = write_settings(path, &v) { self.flash(&e, cx); }
        cx.notify();
    }

    /// The body of an admin screen, or None when `sc` is not one of them. One whose list grows gives it in `long`, with
    /// what stands under it in `foot`.
    #[allow(clippy::too_many_arguments)]
    pub fn admin_body(&mut self, t: &Theme, p: &Project, s: &Session, sc: &str, long: &mut Option<LongColumn>, foot: &mut Vec<AnyElement>, window: &mut Window, cx: &mut Context<Self>) -> Option<Vec<AnyElement>> {
        let sid = s.id.clone(); let root = p.root.clone();
        let small = |x: String| div().text_size(px(12.5)).text_color(t.mu).child(x).into_any_element();
        let err_el = |x: String| div().text_size(px(13.)).text_color(t.red).child(x).into_any_element();
        let row = |k: AnyElement, v: AnyElement| line(t, k, v).into_any_element();
        // a setting: its name and control on one line, its hint under them across the row (a hint beside the control
        // is measured too wide, and when it wrapped it ran into the next row)
        let row_h = |l: &str, h: &str, v: AnyElement| div().flex().flex_col().gap(px(2.)).border_b_1().border_color(t.bd).py(px(6.))
            .child(div().min_h(px(30.)).flex().items_center().gap(px(14.)).child(div().flex_1().min_w_0().child(l.to_string())).child(div().flex_none().child(v)))
            .when(!h.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.fa).child(h.to_string()))).into_any_element();
        let segs = |id: &str, opts: Vec<(String, String)>, cur: &str, on: Commit, cx: &mut Context<Workspace>| seg_row(t, id, opts, cur, on, cx);
        let btn = |id: &str, l: &str, primary_: bool, f: Press, cx: &mut Context<Workspace>| press(t, id, l, primary_, f, cx);
        let scope_default = match sc { "permissions" => "local", "hooks" => "project", _ => "user" };
        if self.admin(&sid).scope.is_empty() { self.admin(&sid).scope = scope_default.into(); self.admin(&sid).tab = "form".into(); self.admin(&sid).hook_ev = "PostToolUse".into(); }
        let scope = self.admin(&sid).scope.clone();
        let scope_tabs = |me: &mut Workspace, cx: &mut Context<Workspace>| { let s2 = sid.clone(); segs("scope", SCOPES.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), &me.panes_ui[&sid].admin.scope.clone(), std::rc::Rc::new(move |w, v, _| { let a = w.admin(&s2); a.scope = v; a.inputs.clear(); }), cx) };
        let mut b: Vec<AnyElement> = vec![]; let tt = *t; let kept = self.panes_ui[&sid].screen_data.clone();
        // a file of the other machine not read yet (or not readable): nothing to edit until it is (a form made now
        // would hold empty values and could write them over the real file)
        let not_ready = if ["config", "permissions", "hooks"].contains(&sc) { let p = settings_path(&scope, &root); if crate::core::remote::is_remote(&p) { read_settings(&p).1.filter(|e| e.starts_with("Reading") || e.starts_with("Could not") || e.starts_with("Not connected")) } else { None } } else { None };
        if let Some(e) = not_ready.clone() { b.push(scope_tabs(self, cx)); b.push(small(e)); self.admin(&sid).raw = None; }
        match if not_ready.is_some() { "" } else { sc } {
            "" => {}
            "config" => {
                let path = settings_path(&scope, &root); let (o, err, raw) = read_settings(&path); let tab = self.admin(&sid).tab.clone();
                b.push(scope_tabs(self, cx)); b.push(small(path.clone()));
                if let Some(e) = err.clone() { b.push(err_el(e)); }
                let s2 = sid.clone(); b.push(segs("cfgtab", vec![("form".into(), "Options".into()), ("raw".into(), "Raw JSON".into())], &tab, std::rc::Rc::new(move |w, v, _| { let a = w.admin(&s2); a.tab = v; a.raw = None; }), cx));
                if tab == "form" {
                    let field = |me: &mut Workspace, key: &'static str, label: &str, hint: &str, window: &mut Window, cx: &mut Context<Workspace>| { let p2 = path.clone(); let cur = o[key].as_str().map(String::from).or_else(|| o[key].as_u64().map(|n| n.to_string())).unwrap_or_default();
                        let inp = me.admin_input(&sid, &format!("{scope}-{key}"), "", &cur, true, std::rc::Rc::new(move |w, v, cx| { let v = v.trim().to_string(); w.update_settings(&p2, |x| unset(x, key, if key == "cleanupPeriodDays" { v.parse::<u64>().map(|n| json!(n)).unwrap_or(Value::Null) } else { json!(v) }), cx); }), window, cx);
                        row_h(label, hint, div().w(px(220.)).child(Input::new(&inp).small()).into_any_element()) };
                    b.push(field(self, "model", "Model", "alias or full id, e.g. opus, claude-sonnet-5-5", window, cx));
                    b.push(field(self, "outputStyle", "Output style", "how Claude writes (Default, Explanatory, Learning, or yours)", window, cx));
                    let p2 = path.clone(); let dm = o["permissions"]["defaultMode"].as_str().unwrap_or("").to_string();
                    b.push(row_h("Default permission mode", "", segs("dmode", vec![("".into(), "Default".into()), ("default".into(), "Ask".into()), ("acceptEdits".into(), "Auto-edit".into()), ("auto".into(), "Auto".into()), ("plan".into(), "Plan".into())], &dm, std::rc::Rc::new(move |w, v, cx| w.update_settings(&p2, |x| { if !x["permissions"].is_object() { x["permissions"] = json!({}); } unset(&mut x["permissions"], "defaultMode", json!(v)); if x["permissions"].as_object().is_some_and(|m| m.is_empty()) { x.as_object_mut().unwrap().remove("permissions"); } }, cx)), cx)));
                    for (k, l, h) in [("alwaysThinkingEnabled", "Always think", "extended thinking on every turn"), ("includeCoAuthoredBy", "Co-author commits", "add “Co-Authored-By: Claude” to commits"), ("verbose", "Verbose output", "show full tool output")] {
                        let p2 = path.clone(); let on = o[k].as_bool().unwrap_or(false);
                        b.push(row_h(l, h, segs(k, vec![("on".into(), "On".into()), ("off".into(), "Off".into())], if on { "on" } else { "off" }, std::rc::Rc::new(move |w, v, cx| w.update_settings(&p2, |x| unset(x, k, json!(v == "on")), cx)), cx)));
                    }
                    b.push(field(self, "cleanupPeriodDays", "Keep history for", "days before old conversations are deleted", window, cx));
                    b.push(small("Environment variables for Claude".into()));
                    for (k, v) in o["env"].as_object().cloned().unwrap_or_default() { let (p2, k2) = (path.clone(), k.clone());
                        b.push(row(div().font_family(MONO).child(k.clone()).into_any_element(), div().flex().items_center().gap(px(8.)).child(div().text_color(t.mu).child(v.as_str().map(String::from).unwrap_or(v.to_string()))).child(btn(&format!("rmenv-{k}"), "✕", false, std::rc::Rc::new(move |w, _, cx| w.update_settings(&p2, |x| { if let Some(m) = x["env"].as_object_mut() { m.remove(&k2); } if x["env"].as_object().is_some_and(|m| m.is_empty()) { x.as_object_mut().unwrap().remove("env"); } }, cx)), cx)).into_any_element())); }
                    let nk = self.admin_input(&sid, "envk", "NAME", "", false, std::rc::Rc::new(|_, _, _| {}), window, cx);
                    let (p2, s2) = (path.clone(), sid.clone()); let nv_commit: Commit = std::rc::Rc::new(move |w, v, cx| { let k = w.panes_ui[&s2].admin.inputs.get("envk").map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default(); if k.is_empty() { return } w.update_settings(&p2, |x| { if !x["env"].is_object() { x["env"] = json!({}); } x["env"][&k] = json!(v); }, cx); w.clear_input(&s2, "envk"); w.clear_input(&s2, "envv"); });
                    let nv = self.admin_input(&sid, "envv", "value", "", false, nv_commit.clone(), window, cx);
                    let (s3, nvc) = (sid.clone(), nv_commit.clone());
                    b.push(div().flex().gap(px(8.)).child(div().w(px(180.)).child(Input::new(&nk).small())).child(div().flex_1().min_w_0().child(Input::new(&nv).small())).child(btn("envadd", "Add", false, std::rc::Rc::new(move |w, _, cx| { let v = w.panes_ui[&s3].admin.inputs.get("envv").map(|i| i.read(cx).value().to_string()).unwrap_or_default(); nvc(w, v, cx); }), cx)).into_any_element());
                } else {
                    let rawi = if let Some(i) = self.panes_ui[&sid].admin.raw.clone() { i } else { let r2 = raw.clone(); let i = cx.new(|cx| { let mut s = TextareaState::new(window, cx).rows(14); s.set_value(r2, window, cx); s }); self.admin(&sid).raw = Some(i.clone()); i };
                    let (p2, i2) = (path.clone(), rawi.clone());
                    b.push(div().h(px(300.)).font_family(MONO).text_size(px(13.)).child(Textarea::new(&rawi).h_full()).into_any_element());
                    b.push(btn("rawsave", "Save", true, std::rc::Rc::new(move |w, _, cx| { let t = i2.read(cx).value().to_string(); match serde_json::from_str::<Value>(if t.trim().is_empty() { "{}" } else { &t }) { Ok(v) => { let r = if crate::core::remote::is_remote(&p2) { write_settings_whole(&p2, &v) } else { write_settings(&p2, &v) }; if let Err(e) = r { w.flash(&e, cx); } else { w.flash("Saved", cx); } } Err(e) => w.flash(&format!("Invalid JSON: {}", e.to_string().chars().take(80).collect::<String>()), cx) } }), cx));
                }
            }
            "permissions" => {
                let path = settings_path(&scope, &root); let (o, err, _) = read_settings(&path);
                b.push(scope_tabs(self, cx)); b.push(small(path.clone())); if let Some(e) = err { b.push(err_el(e)); }
                let mut rows: Vec<Rule> = vec![]; let mut fields = vec![];
                for (k, title) in [("allow", "Always allow — runs without asking"), ("ask", "Always ask"), ("deny", "Never allow")] {
                    rows.push(Rule::Head(title));
                    let at = rows.len(); rows.extend(o["permissions"][k].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(|r| Rule::Rule(k, r.to_string())));
                    if rows.len() == at { rows.push(Rule::Note("None")); }
                    let (p2, s2) = (path.clone(), sid.clone());
                    let inp = self.admin_input(&sid, &format!("{scope}-add-{k}"), "e.g. Bash(npm run test:*)  ·  Edit(src/**)  ·  WebFetch(domain:github.com)", "", false, std::rc::Rc::new(move |w, v, cx| { let v = v.trim().to_string(); if v.is_empty() { return } w.update_settings(&p2, |x| { if !x["permissions"].is_object() { x["permissions"] = json!({}); } if !x["permissions"][k].is_array() { x["permissions"][k] = json!([]); } x["permissions"][k].as_array_mut().unwrap().push(json!(v)); }, cx); let sc2 = w.admin(&s2).scope.clone(); w.clear_input(&s2, &format!("{sc2}-add-{k}")); }), window, cx);
                    fields.push((rows.len(), gpui_kit::Focusable::focus_handle(inp.read(cx), cx))); rows.push(Rule::Add(inp));
                }
                *long = Some(long_rows(SharedString::from(format!("scr-permissions:{sid}:{scope}")), rows, 48., move |_, _, r, _, cx| { let t = &tt; match r {
                    Rule::Head(x) => screen_row(div().mt(px(6.)).text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(t.mu).child(*x)),
                    Rule::Note(x) => screen_row(div().text_size(px(12.5)).text_color(t.mu).child(*x)),
                    Rule::Rule(k, r) => { let (k, p2, r2) = (*k, path.clone(), r.clone());
                        let x = press(t, &format!("rm-{k}-{r}"), "✕", false, std::rc::Rc::new(move |w, _, cx| w.update_settings(&p2, |x| { if let Some(a) = x["permissions"][k].as_array_mut() { a.retain(|y| y.as_str() != Some(&r2)); if a.is_empty() { x["permissions"].as_object_mut().unwrap().remove(k); } } }, cx)), cx);
                        screen_row(line(t, div().font_family(MONO).text_size(px(13.)).child(r.clone()).into_any_element(), x)) }
                    Rule::Add(i) => screen_row(Input::new(i).small()),
                } }, window, cx).typed_in(&fields, window));
            }
            "hooks" => {
                let path = settings_path(&scope, &root); let (o, err, _) = read_settings(&path);
                b.push(scope_tabs(self, cx)); b.push(small(path.clone())); if let Some(e) = err { b.push(err_el(e)); }
                b.push(small("Hooks run your commands at points in Claude's loop — format after every edit, block risky commands, notify when done.".into()));
                let hooks = o["hooks"].as_object().cloned().unwrap_or_default(); let n: usize = hooks.values().map(|l| l.as_array().map(|a| a.len()).unwrap_or(0)).sum();
                let mut rows: Vec<Hook> = vec![]; if n == 0 { rows.push(Hook::Note("No hooks at this level.")); }
                for (e, l) in &hooks { for (i, h) in l.as_array().into_iter().flatten().enumerate() {
                    rows.push(Hook::One(e.clone(), i, h["matcher"].as_str().map(String::from), h["hooks"].as_array().map(|a| a.iter().filter_map(|x| x["command"].as_str()).collect::<Vec<_>>().join(" && ")).unwrap_or_default())); } }
                let m = self.admin_input(&sid, "hmatch", "Matcher (e.g. Edit|Write) — optional", "", false, std::rc::Rc::new(|_, _, _| {}), window, cx);
                let (p2, s3) = (path.clone(), sid.clone());
                let add: Commit = std::rc::Rc::new(move |w, cmd, cx| { let cmd = cmd.trim().to_string(); if cmd.is_empty() { return } let ev = w.admin(&s3).hook_ev.clone(); let m = w.panes_ui[&s3].admin.inputs.get("hmatch").map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default();
                    w.update_settings(&p2, |x| { if !x["hooks"].is_object() { x["hooks"] = json!({}); } if !x["hooks"][&ev].is_array() { x["hooks"][&ev] = json!([]); } let mut e = json!({ "hooks": [{ "type": "command", "command": cmd }] }); if !m.is_empty() { e["matcher"] = json!(m); } x["hooks"][&ev].as_array_mut().unwrap().push(e); }, cx); w.clear_input(&s3, "hcmd"); });
                let c = self.admin_input(&sid, "hcmd", "Shell command, e.g. npx prettier --write $CLAUDE_FILE_PATHS", "", false, add.clone(), window, cx);
                let at = rows.len(); let field = |i: &Entity<InputState>, cx: &Context<Self>| gpui_kit::Focusable::focus_handle(i.read(cx), cx);
                let fields = [(at + 2, field(&m, cx)), (at + 3, field(&c, cx))];
                rows.extend([Hook::Head, Hook::Event, Hook::Match(m), Hook::Cmd(c, add)]);
                let sid9 = sid.clone();
                *long = Some(long_rows(SharedString::from(format!("scr-hooks:{sid}:{scope}")), rows, 40., move |w, _, r, _, cx| { let t = &tt; match r {
                    Hook::Note(x) => screen_row(div().text_size(px(12.5)).text_color(t.mu).child(*x)),
                    Hook::One(e, i, matcher, cmd) => { let (p2, e2, i) = (path.clone(), e.clone(), *i);
                        screen_row(div().flex().items_center().gap(px(8.)).py(px(4.)).border_b_1().border_color(t.bd).child(div().px(px(6.)).rounded(px(5.)).bg(t.chip).text_size(px(12.)).child(e.clone())).when_some(matcher.clone(), |d, m| d.child(div().font_family(MONO).text_size(px(12.5)).child(m))).child(div().flex_1().min_w_0().font_family(MONO).text_size(px(12.5)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(cmd.clone()))
                            .child(press(t, &format!("rmh-{e}-{i}"), "✕", false, std::rc::Rc::new(move |w, _, cx| w.update_settings(&p2, |x| { if let Some(a) = x["hooks"][&e2].as_array_mut() { if i < a.len() { a.remove(i); } if a.is_empty() { x["hooks"].as_object_mut().unwrap().remove(&e2); } } if x["hooks"].as_object().is_some_and(|m| m.is_empty()) { x.as_object_mut().unwrap().remove("hooks"); } }, cx)), cx))) }
                    Hook::Head => screen_row(div().mt(px(6.)).text_size(px(12.5)).font_weight(FontWeight::BOLD).text_color(t.mu).child("Add a hook")),
                    Hook::Event => { let s2 = sid9.clone(); let ev = w.admin(&s2).hook_ev.clone();
                        screen_row(seg_row(t, "hookev", EVENTS.iter().map(|e| (e.to_string(), e.to_string())).collect(), &ev, std::rc::Rc::new(move |w, v, _| w.admin(&s2).hook_ev = v), cx)) }
                    Hook::Match(i) => screen_row(Input::new(i).small()),
                    Hook::Cmd(i, add) => { let (i2, add) = (i.clone(), add.clone());
                        screen_row(div().flex().gap(px(8.)).child(div().flex_1().min_w_0().child(Input::new(i).small())).child(press(t, "hadd", "Add", false, std::rc::Rc::new(move |w, _, cx| { let v = i2.read(cx).value().to_string(); add(w, v, cx); }), cx))) }
                } }, window, cx).typed_in(&fields, window));
            }
            "doctor" => {
                if self.admin(&sid).checks.is_none() && !self.admin(&sid).busy { self.run_doctor(&sid, cx); }
                for (n, ok, d, fix) in self.admin(&sid).checks.clone().unwrap_or_default() {
                    b.push(div().flex().items_center().gap(px(10.)).py(px(6.)).border_b_1().border_color(t.bd).child(div().size(px(8.)).rounded(px(4.)).bg(if ok { t.green } else { t.red })).child(div().w(px(150.)).font_weight(FontWeight::SEMIBOLD).child(n)).child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(t.mu).child(format!("{d}{}", if !ok && !fix.is_empty() { format!(" — {fix}") } else { String::new() }))).into_any_element());
                }
                let busy = self.admin(&sid).busy; let s2 = sid.clone();
                b.push(btn("docagain", if busy { "Checking…" } else { "Check again" }, true, std::rc::Rc::new(move |w, _, cx| { if !w.admin(&s2).busy { w.run_doctor(&s2, cx); } }), cx));
            }
            "account" => {
                if self.admin(&sid).account.is_none() && !self.admin(&sid).busy { self.account_act(&sid, None, cx); }
                b.push(div().p(px(10.)).rounded(px(8.)).bg(t.bg).font_family(MONO).text_size(px(12.5)).text_color(t.mu).child(self.admin(&sid).account.clone().unwrap_or("Checking…".into())).into_any_element());
                let (s1, s2, s3) = (sid.clone(), sid.clone(), sid.clone());
                b.push(div().flex().gap(px(8.)).child(btn("signin", "Sign in", true, std::rc::Rc::new(move |w, _, cx| { w.fix_claude("signin", cx); w.admin(&s1).account = Some("Finish signing in in the terminal below (your browser opens), then press Refresh.".into()); cx.notify(); }), cx)).child(btn("signout", "Sign out", false, std::rc::Rc::new(move |w, _, cx| w.account_act(&s2, Some("claude auth logout 2>&1"), cx)), cx)).child(btn("acrefresh", "Refresh", false, std::rc::Rc::new(move |w, _, cx| w.account_act(&s3, None, cx)), cx)).into_any_element());
            }
            "style" => {
                let path = settings_path("user", &root); let (o, _, _) = read_settings(&path);
                let dirs = [format!("{}/.claude/output-styles", crate::backend::extras::claude_home()), format!("{root}/.claude/output-styles")];
                static STYLES: crate::core::memo::Memo<Vec<String>> = crate::core::memo::Memo::new();
                let names = STYLES.get(&root, crate::core::memo::FILES_TTL, &crate::core::memo::stamp(&dirs), || { let mut names = vec!["Default".to_string(), "Explanatory".into(), "Learning".into()];
                for d in &dirs { for e in std::fs::read_dir(d).into_iter().flatten().flatten() { let n = e.file_name().to_string_lossy().to_string(); if let Some(x) = n.strip_suffix(".md") { if !names.iter().any(|y| y == x) { names.push(x.into()); } } } } names });
                let cur = o["outputStyle"].as_str().filter(|x| !x.is_empty()).unwrap_or("Default").to_string();
                b.push(small("How Claude writes its answers. Applies when the session next starts (a new session, or ↻ Restart).".into()));
                for n in names { let on = n == cur; let (p2, n2) = (path.clone(), n.clone());
                    b.push(div().id(SharedString::from(format!("style-{n}"))).relative().child(probe(format!("adm-style-{n}"))).flex().items_center().gap(px(10.)).px(px(12.)).py(px(8.)).rounded(px(10.)).border_1().bg(if on { t.sel_soft } else { t.chip }).border_color(if on { t.clay } else { t.bd }).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(n.clone())).when(on, |d| d.child(div().text_color(t.clay).child("✓")))
                        .on_click(cx.listener(move |w, _, _, cx| { let n3 = n2.clone(); w.update_settings(&p2, |x| unset(x, "outputStyle", json!(if n3 == "Default" { "" } else { n3.as_str() })), cx); w.flash(&format!("Output style: {n2} (from the next session start)"), cx); })).into_any_element()); }
            }
            "theme" => {
                let st = self.saved.settings.clone();
                b.push(row_h("Appearance", "", segs("thm", vec![("system".into(), "System".into()), ("dark".into(), "Dark".into()), ("light".into(), "Light".into())], &st.theme, std::rc::Rc::new(|w, v, _| { w.saved.settings.theme = v; w.retheme = true; w.persist(); }), cx)));
                b.push(row_h("Chat font", "", segs("cfont", vec![("sans".into(), "Sans".into()), ("serif".into(), "Serif".into()), ("mono".into(), "Mono".into())], &st.chat_font, std::rc::Rc::new(|w, v, _| { w.saved.settings.chat_font = v; w.retheme = true; w.persist(); }), cx)));
                b.push(row_h(&format!("Chat text size: {}px", st.chat_size), "", segs("csize", (12..=22).step_by(1).map(|n| (n.to_string(), n.to_string())).collect(), &format!("{}", st.chat_size as i32), std::rc::Rc::new(|w, v, _| { w.saved.settings.chat_size = v.parse().unwrap_or(14.); w.retheme = true; w.persist(); }), cx)));
                b.push(row_h("Interface size", "", segs("uiz", vec![("0.95".into(), "Small".into()), ("1.1".into(), "Comfortable".into()), ("1.25".into(), "Large".into()), ("1.4".into(), "Extra large".into())], &format!("{}", st.ui_zoom), std::rc::Rc::new(|w, v, _| { w.saved.settings.ui_zoom = v.parse().unwrap_or(1.1); w.retheme = true; w.persist(); }), cx)));
                b.push(row_h("Vim keys in the message box", "Esc for normal mode: h j k l w b 0 $ x dd i a o", segs("vim", vec![("on".into(), "On".into()), ("off".into(), "Off".into())], if st.vim_input { "on" } else { "off" }, std::rc::Rc::new(|w, v, _| { w.saved.settings.vim_input = v == "on"; w.persist(); }), cx)));
            }
            "adddir" => {
                b.push(small("Give Claude access to folders outside this project (a shared library, another repo). It reloads on your next message.".into()));
                if s.add_dirs.is_empty() { b.push(small("No extra folders.".into())); }
                for d in s.add_dirs.clone() { let (s2, d2) = (sid.clone(), d.clone());
                    b.push(row(div().font_family(MONO).text_size(px(13.)).child(d.clone()).into_any_element(), btn(&format!("rmdir-{d}"), "✕", false, std::rc::Rc::new(move |w, _, cx| { if let Some(x) = w.sess_mut(&s2) { x.add_dirs.retain(|y| y != &d2); } w.restart_session(&s2, cx); }), cx))); }
                let s2 = sid.clone();
                b.push(btn("adddirpick", "Add a folder…", true, std::rc::Rc::new(move |_, _, cx| { let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Add".into()) }); let s3 = s2.clone();
                    cx.spawn(async move |w, cx| { if let Ok(Ok(Some(p))) = rx.await { if let Some(p) = p.first() { let d = p.to_string_lossy().to_string(); let _ = w.update(cx, |w, cx| { w.add_dir(&s3, &d, cx); w.flash(&format!("Added {}", d.rsplit('/').next().unwrap_or("")), cx); }); } } }).detach(); }), cx));
            }
            "agents" => {
                let runs = super::collect_agents(&s.convo.msgs);
                let mut rows = vec![Agent::Head("This session — running and finished sub-agents")];
                if runs.is_empty() { rows.push(Agent::Note("None yet. Ask Claude to “use an agent to…” and it shows up here, live.")); }
                rows.extend(runs.iter().filter_map(|x| Some(Agent::Run(x.id.clone(), x.agent.clone()?))));
                rows.push(Agent::Head("Available types"));
                match s.convo.info.as_ref().filter(|i| !i.agents.is_empty()) { Some(i) => rows.extend(i.agents.iter().cloned().map(Agent::Kind)), None => rows.push(Agent::Note("Send a message first — Claude Code reports them at start.")) }
                let sid = sid.clone();
                *long = Some(long_rows(SharedString::from(format!("scr-agents:{sid}")), rows, 48., move |_, i, r, _, cx| { let t = &tt; match r {
                    Agent::Head(x) => screen_row(div().when(i > 0, |d| d.mt(px(8.))).text_size(px(12.5)).text_color(t.mu).child(*x)),
                    Agent::Note(x) => screen_row(div().text_size(px(12.5)).text_color(t.mu).child(*x)),
                    Agent::Kind(a) => screen_row(line(t, div().child(a.clone()).into_any_element(), div().text_color(t.mu).child("available").into_any_element())),
                    Agent::Run(id, a) => { let (s2, id) = (sid.clone(), id.clone());
                        screen_row(div().id(SharedString::from(format!("agrow-{id}"))).relative().child(probe(format!("agrow-{id}"))).flex().items_center().gap(px(10.)).px(px(12.)).py(px(8.)).rounded(px(10.)).border_1().bg(t.chip).border_color(t.bd).hover(|s| s.border_color(t.bd2))
                            .child(div().size(px(8.)).rounded(px(4.)).bg(match a.status { crate::core::claude::AgentStatus::Running => t.clay, crate::core::claude::AgentStatus::Done => t.green, crate::core::claude::AgentStatus::Failed => t.red, _ => t.fa })).child(div().min_w(px(150.)).font_weight(FontWeight::SEMIBOLD).child(if a.description.is_empty() { a.kind.clone() } else { a.description.clone() }))
                            .child(div().flex_1().text_size(px(13.)).text_color(t.mu).child(format!("{} · {} tokens · {} tools{}", a.kind, fmt_k(a.tokens), a.tools, if a.background { " · background" } else { "" })))
                            .on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.panes_ui.get_mut(&s2) { u.screen = None; u.agent = Some(id.clone()); } cx.notify(); }))) }
                } }, window, cx));
            }
            "side" => {
                b.push(small("A quick question about this conversation. It does not become part of it and does not interrupt Claude.".into()));
                let (n, busy, size) = (self.admin(&sid).log.len(), self.admin(&sid).busy, self.saved.settings.chat_size); let sid9 = sid.clone();
                if n > 0 || busy { *long = Some(long_column(SharedString::from(format!("scr-side:{sid}")), n + busy as usize, 90., cx.processor(move |w: &mut Workspace, i: usize, _window, cx| { let t = &tt;
                    let Some((q, a)) = w.admin(&sid9).log.get(i).cloned() else { return screen_row(div().flex().items_center().gap(px(6.)).text_size(px(12.5)).text_color(t.mu).child(spin(12., t.clay)).child("Thinking…")) };
                    screen_row(div().relative().child(probe(format!("side-q-{i}"))).flex().flex_col().gap(px(4.)).p(px(10.)).rounded(px(10.)).bg(t.island2).child(div().font_weight(FontWeight::SEMIBOLD).child(q)).child(markdown(ElementId::Name(format!("side-{sid9}-{i}").into()), &a, t, size, cx)))
                }), window, cx).at_end()); }
                let s2 = sid.clone();
                let ask: Commit = std::rc::Rc::new(move |w, q, cx| { let q = q.trim().to_string(); if q.is_empty() || w.admin(&s2).busy { return } w.clear_input(&s2, "sideq"); w.admin(&s2).busy = true; let rx = w.ctl(&s2, "side_question", json!({ "question": q })); let s3 = s2.clone();
                    cx.spawn(async move |w, cx| { let r = rx.await; let _ = w.update(cx, |w, cx| { let a = match r { Ok(Ok(v)) => v["response"].as_str().unwrap_or("(no answer)").to_string(), Ok(Err(e)) => format!("Error: {e}"), Err(_) => "Error: cancelled".into() }; let ad = w.admin(&s3); ad.busy = false; ad.log.push((q, a)); cx.notify(); }); }).detach(); });
                let inp = self.admin_input(&sid, "sideq", "Ask on the side…", "", false, ask.clone(), window, cx);
                if self.panes_ui[&sid].admin.log.is_empty() && !self.admin(&sid).busy { inp.update(cx, |s, cx| s.focus(window, cx)); }
                let (s4, a2) = (sid.clone(), ask.clone());
                (if long.is_some() { foot } else { &mut b }).push(div().flex().gap(px(8.)).child(div().flex_1().min_w_0().child(Input::new(&inp).small())).child(btn("sideask", "Ask", false, std::rc::Rc::new(move |w, _, cx| { let v = w.panes_ui[&s4].admin.inputs.get("sideq").map(|i| i.read(cx).value().to_string()).unwrap_or_default(); a2(w, v, cx); }), cx)).into_any_element());
            }
            "workspace" => {
                match kept.as_deref() {
                    Some(Ok(d)) => { let d = &d["diff"]; let st = &d["stats"];
                        b.push(div().flex().gap(px(6.)).text_size(px(13.)).child(div().font_weight(FontWeight::BOLD).child(st["filesCount"].to_string())).child(format!("file{}", if st["filesCount"] == 1 { "" } else { "s" })).child("·").child(div().text_color(t.green).child(format!("+{}", st["linesAdded"]))).child(div().text_color(t.red).child(format!("−{}", st["linesRemoved"]))).into_any_element());
                        let n = d["perFileStats"].as_array().map(|a| a.len()).unwrap_or(0); if n == 0 { b.push(small("No changes.".into())); }
                        let (cwd, kept) = (self.cwd_for(&sid), kept.clone());
                        *long = Some(long_column(SharedString::from(format!("scr-workspace:{sid}")), n, 46., cx.processor(move |_: &mut Workspace, i: usize, _window, cx| { let t = &tt; let Some(Ok(d)) = kept.as_deref() else { return div().into_any_element() }; let f = &d["diff"]["perFileStats"][i];
                            let path = f["path"].as_str().unwrap_or("").to_string(); let full = format!("{cwd}/{path}");
                            screen_row(div().id(SharedString::from(format!("wsf-{path}"))).relative().child(probe(format!("wsf-{path}"))).flex().items_center().gap(px(10.)).px(px(12.)).py(px(8.)).rounded(px(10.)).border_1().bg(t.chip).border_color(t.bd).child(div().min_w(px(150.)).font_weight(FontWeight::SEMIBOLD).child(path.rsplit('/').next().unwrap_or("").to_string())).child(div().flex_1().text_size(px(13.)).text_color(t.mu).child(format!("{path} · {}{}", f["status"].as_str().unwrap_or(""), if f["isUntracked"] == true { " · new" } else { "" }))).child(div().text_color(t.green).child(format!("+{}", f["added"]))).child(div().text_color(t.red).child(format!("−{}", f["removed"])))
                                .on_click(cx.listener(move |w, _, window, cx| w.open_file(&full, window, cx)))) }), window, cx));
                        let s2 = sid.clone(); foot.push(btn("wsreview", "Open full review", true, std::rc::Rc::new(move |w, _, cx| { w.center = crate::ui::shell::Center::Review; w.review = None; if let Some(u) = w.panes_ui.get_mut(&s2) { u.screen = None; } cx.notify(); }), cx)); }
                    Some(Err(e)) => b.push(err_el(e.clone())), None => b.push(small("Asking Claude Code…".into())),
                }
            }
            "ultra" => {
                b.push(small("Ultrareview sends the current branch to a multi-agent review in the cloud and returns the findings. It can bill as plan usage, so it only starts when you press the button.".into()));
                let busy = self.admin(&sid).busy; let s2 = sid.clone();
                b.push(btn("ultrago", if busy { "Starting…" } else { "Launch ultrareview" }, true, std::rc::Rc::new(move |w, _, cx| { if w.admin(&s2).busy { return } w.admin(&s2).busy = true; let rx = w.ctl(&s2, "ultrareview_launch", json!({})); let s3 = s2.clone(); cx.spawn(async move |w, cx| { let r = rx.await.unwrap_or(Err("cancelled".into())); let _ = w.update(cx, |w, cx| { let a = w.admin(&s3); a.busy = false; a.result = Some(r); cx.notify(); }); }).detach(); }), cx));
                match self.admin(&sid).result.clone() { Some(Err(e)) => b.push(err_el(e)), Some(Ok(r)) => { let url = r["actionUrl"].as_str().or(r["url"].as_str()).map(String::from);
                    b.push(div().p(px(12.)).rounded(px(12.)).border_1().border_color(t.bd).bg(t.island2).flex().flex_col().gap(px(8.)).child(div().font_weight(FontWeight::BOLD).child(r["status"].as_str().unwrap_or("Result").to_string())).child(r["message"].as_str().unwrap_or("").to_string())
                        .when_some(url, |d, u| { let u2 = u.clone(); d.child(chip(t).id("ultraurl").child(format!("Open {}", u.trim_start_matches("https://").trim_start_matches("http://").chars().take(40).collect::<String>())).on_click(move |_, _, cx| crate::ui::opener::open_out(&u2, cx))) }).into_any_element()); } None => {} }
            }
            "remote" => {
                b.push(small("Remote Control lets the Claude app on your phone or the web continue this session. It needs a claude.ai subscription. While it is on, anyone signed in as you can send this session instructions.".into()));
                let (on, busy) = (self.admin(&sid).remote, self.admin(&sid).busy); let s2 = sid.clone();
                b.push(btn("remotego", if on { "Turn off" } else { "Turn on for this session" }, !on, std::rc::Rc::new(move |w, _, cx| { if w.admin(&s2).busy { return } let v = !w.admin(&s2).remote; w.admin(&s2).busy = true; let rx = w.ctl(&s2, "remote_control", json!({ "enabled": v })); let s3 = s2.clone();
                    cx.spawn(async move |w, cx| { let r = rx.await.unwrap_or(Err("cancelled".into())); let _ = w.update(cx, |w, cx| { let a = w.admin(&s3); a.busy = false; match r { Ok(_) => { a.remote = v; a.result = None; } Err(e) => a.result = Some(Err(e)) } cx.notify(); }); }).detach(); }), cx));
                b.push(small(if busy { "…".into() } else if on { "On — open the Claude app and pick this session.".into() } else { "Off".into() }));
                if let Some(Err(e)) = self.admin(&sid).result.clone() { b.push(err_el(e)); }
            }
            "chrome" => {
                b.push(small("Lets Claude see and drive your Chrome (needs the “Claude in Chrome” extension). Takes effect when the session restarts.".into()));
                let on = self.saved.settings.chrome; let s2 = sid.clone();
                b.push(row_h("Use Claude in Chrome", "starts Claude with --chrome", segs("chrome", vec![("on".into(), "On".into()), ("off".into(), "Off".into())], if on { "on" } else { "off" }, std::rc::Rc::new(move |w, v, cx| { w.saved.settings.chrome = v == "on"; w.persist(); w.restart_session(&s2, cx); }), cx)));
                let st = match kept.as_deref() { Some(Ok(v)) => serde_json::to_string_pretty(v.get("browsers").unwrap_or(v)).unwrap_or_default(), Some(Err(e)) => e.clone(), None => "Checking…".into() };
                b.push(div().p(px(10.)).rounded(px(8.)).bg(t.bg).font_family(MONO).text_size(px(12.5)).text_color(t.mu).child(st).into_any_element());
            }
            "skills" => {
                match kept.as_deref() {
                    Some(Ok(d)) => { let all: &[Value] = d["skills"].as_array().map(|a| &a[..]).unwrap_or(&[]);
                        let f = self.admin_input(&sid, "skillq", &format!("Filter {} skills…", all.len()), "", false, std::rc::Rc::new(|_, _, _| {}), window, cx);
                        let q = f.read(cx).value().to_lowercase();
                        b.push(Input::new(&f).small().into_any_element());
                        let found: Vec<usize> = (0..all.len()).filter(|&i| format!("{}{}", all[i]["name"].as_str().unwrap_or(""), all[i]["description"].as_str().unwrap_or("")).to_lowercase().contains(&q)).collect();
                        let kept = kept.clone();
                        *long = Some(long_rows(SharedString::from(format!("scr-skills:{sid}:{q}")), found, 60., move |_, _, &i, _, _| { let t = &tt; let Some(Ok(d)) = kept.as_deref() else { return div().into_any_element() }; let x = &d["skills"][i]; let name = x["name"].as_str().unwrap_or("");
                            screen_row(line(t, div().relative().child(probe(format!("skill:{name}"))).font_family(MONO).child(format!("/{name}")).into_any_element(), div().max_w(px(420.)).text_size(px(13.)).text_color(t.mu).child(x["description"].as_str().unwrap_or("").chars().take(160).collect::<String>()).into_any_element()))
                        }, window, cx)); }
                    Some(Err(e)) => b.push(err_el(e.clone())), None => b.push(small("Asking Claude Code…".into())),
                }
            }
            _ => return None,
        }
        Some(b)
    }

    fn run_doctor(&mut self, sid: &str, cx: &mut Context<Self>) {
        self.admin(sid).busy = true;
        let cwd = self.cwd_for(sid); let root = self.proj_of(sid).map(|p| p.root.clone()).unwrap_or_default();
        let mcp = self.sess(sid).and_then(|s| s.convo.info.clone()).map(|i| i.mcp).unwrap_or_default(); let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            let out = cx.background_executor().spawn(async move {
                let sh = |c: &str| crate::core::files::shell_exec(&cwd, c).unwrap_or_else(|e| format!("ERR {e}")).trim().to_string();
                let mut out: Vec<(String, bool, String, String)> = vec![];
                // (0.9.8) the tools Tern needs, checked on the machine of the project (the same list as Settings → Tools)
                let tools: Result<Vec<crate::core::tools::Tool>, String> = if crate::core::remote::is_remote(&cwd) { crate::core::remote::call(&cwd, "tools", serde_json::json!({})).and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string())) } else { Ok(crate::core::tools::check()) };
                match tools {
                    Ok(list) => for t in list { let ok = t.found.is_some(); out.push((t.name.clone(), ok || !t.required, t.found.clone().unwrap_or_else(|| format!("not installed{}: {}", if t.required { "" } else { " (optional)" }, t.why)), if ok { String::new() } else { "Settings → Tools installs it".into() })); },
                    Err(e) => out.push(("Tools".into(), false, e, "Settings → Tools".into())),
                }
                let au = sh("claude auth status 2>&1 | head -4"); let bad = regex::Regex::new(r"(?i)not logged|not signed|error|ERR").unwrap().is_match(&au); out.push(("Signed in".into(), !bad && !au.is_empty(), au.replace('\n', " · ").chars().take(160).collect(), "Run /login".into()));
                for (sc, l) in SCOPES { let f = settings_path(sc, &root); if crate::core::remote::is_remote(&f) { for _ in 0..50 { if crate::core::remote::text_cached(&f).is_some() { break } std::thread::sleep(std::time::Duration::from_millis(100)); } } let exists = settings_exists(&f); let (_, err, _) = read_settings(&f); out.push((format!("Settings · {l}"), err.is_none(), if !exists { "not present (fine)".into() } else if let Some(e) = err { e } else { "valid".into() }, "Fix the JSON in /config → Raw".into())); }
                for m in mcp { let ok = m.status == "connected"; out.push((format!("MCP · {}", m.name), ok, m.status, if ok { String::new() } else { "Check the server command in your MCP config, then /reload-plugins".into() })); }
                let total: f64 = sh("sysctl -n hw.memsize").parse().unwrap_or(0.0); let vm = sh("vm_stat");
                let page = 16384.0; let grab = |k: &str| vm.lines().find(|l| l.starts_with(k)).and_then(|l| l.split(':').nth(1)).and_then(|x| x.trim().trim_end_matches('.').parse::<f64>().ok()).unwrap_or(0.0);
                if total > 0.0 { let used = (grab("Pages active") + grab("Pages wired down") + grab("Pages occupied by compressor")) * page; let pct = used / total * 100.0; out.push(("Memory".into(), pct < 90.0, format!("{:.0}% of {:.0} GB in use", pct, total / 1e9), "Close other apps or lower “keep Claude warm”".into())); }
                else {
                    // Linux (a Tern Server): /proc/meminfo
                    let mi = sh("cat /proc/meminfo"); let kb = |k: &str| mi.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0);
                    let (t, a) = (kb("MemTotal:"), kb("MemAvailable:"));
                    if t > 0.0 { let pct = (t - a) / t * 100.0; out.push(("Memory".into(), pct < 90.0, format!("{:.0}% of {:.0} GB in use", pct, t * 1024.0 / 1e9), "Stop builds or dev servers you no longer need on the server".into())); }
                }
                out
            }).await;
            let _ = w.update(cx, |w, cx| { if let Some(u) = w.panes_ui.get_mut(&sid) { u.admin.checks = Some(out); u.admin.busy = false; } cx.notify(); });
        }).detach();
    }
    fn account_act(&mut self, sid: &str, cmd: Option<&'static str>, cx: &mut Context<Self>) {
        self.admin(sid).busy = true;
        if let Some(c) = cmd { self.admin(sid).account = Some(if c.contains("login") { "Opening your browser to sign in…".into() } else { "Working…".into() }); }
        let cwd = self.cwd_for(sid); let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            let st = cx.background_executor().spawn(async move { if let Some(c) = cmd { let _ = crate::core::files::shell_exec(&cwd, c); } crate::core::files::shell_exec(&cwd, "claude auth status 2>&1").map(|t| if t.trim().is_empty() { "No status".into() } else { t.trim().to_string() }).unwrap_or_else(|e| format!("Error: {e}")) }).await;
            let _ = w.update(cx, |w, cx| { if let Some(u) = w.panes_ui.get_mut(&sid) { u.admin.account = Some(st); u.admin.busy = false; } if cmd.is_some() { w.restart_session(&sid, cx); } cx.notify(); });
        }).detach();
    }
}
