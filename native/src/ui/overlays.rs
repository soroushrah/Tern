//! Overlays (Overlays.tsx, Settings.tsx, RunPicker.tsx): Search Everywhere with its tabs (All, Classes, Files,
//! Symbols, Actions, Text, Recent), the project switcher, the commit dialog, settings and the run picker.
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::{add_project, Workspace};
use crate::ui::tree::file_badge;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription, Window};
use crate::ui::kit::px;
use serde_json::Value;

thread_local! {
    static OV_MAX: std::cell::Cell<gpui_kit::Pixels> = const { std::cell::Cell::new(gpui_kit::px(10000.)) };
    static OV_TOP: std::cell::Cell<gpui_kit::Pixels> = const { std::cell::Cell::new(gpui_kit::px(90.)) };
}
/// A popup's height limit: its own size, but never taller than the window allows.
/// Settings' categories (left), in order.
pub const SETTINGS_TABS: [(&str, &str); 8] = [("general", "General"), ("editor", "Editor"), ("claude", "Claude"), ("remote", "Remote access"), ("sounds", "Sounds"), ("lsp", "Language servers"), ("keymap", "Shortcuts"), ("updates", "Updates")];
pub(crate) fn ov_max(h: f32) -> gpui_kit::Pixels { px(h).min(OV_MAX.with(|m| m.get())) }

gpui_kit::actions!(tern, [ToggleClaude, ToggleTerm, SearchEverywhere, Switcher, Settings, Commit, NewSession, ChatFind, CloseOverlay, OvUp, OvDown, OvEnter, OvTab, OvShiftTab, FindInFiles, ToggleTree, GotoClass, GotoFile, GotoSymbol]);
pub fn bind_keys(cx: &mut gpui_kit::App) {
    use gpui_kit::KeyBinding as K;
    cx.bind_keys([
        K::new("cmd-f", ChatFind, Some("Pane")), K::new("escape", CloseOverlay, Some("Overlay")), K::new("escape", CloseOverlay, Some("Workspace")),
        K::new("up", OvUp, Some("Overlay > Input")), K::new("down", OvDown, Some("Overlay > Input")), K::new("enter", OvEnter, Some("Overlay > Input")), K::new("tab", OvTab, Some("Overlay > Input")), K::new("shift-tab", OvShiftTab, Some("Overlay > Input")),
        K::new("up", OvUp, Some("Overlay")), K::new("down", OvDown, Some("Overlay")), K::new("enter", OvEnter, Some("Overlay")),
    ]);
}

pub struct Overlay { pub kind: String, pub input: Option<Entity<InputState>>, pub tab: String, pub sel: usize, pub files: Vec<String>, pub syms: Vec<Value>, pub hits: Vec<Value>, pub loading: bool, pub include: bool, pub tasks: Vec<(String, String, String)>, pub focus: gpui_kit::FocusHandle, pub fixed: bool, pub scope: Option<String>, pub inputs: std::collections::HashMap<String, Entity<InputState>>, pub _subs: Vec<Subscription> }

const TABS: [(&str, &str); 7] = [("all", "All"), ("classes", "Classes"), ("files", "Files"), ("symbols", "Symbols"), ("actions", "Actions"), ("text", "Text"), ("recent", "Recent")];
const CLASS_KINDS: [&str; 7] = ["class", "interface", "trait", "enum", "struct", "type", "mod"];
/// Actions reachable from Search Everywhere (Actions tab), with their keys.
const ACTIONS: [(&str, &str, &str); 13] = [("save", "Save", "⌘S"), ("search", "Search Everywhere", "⇧⇧"), ("text", "Find in Files", "⌘⇧F"), ("switch", "Switch Project", "⌘E"), ("claude", "Toggle Claude", "⌘⇧C"),
    ("term", "Toggle Terminal", "⌥F12"), ("tree", "Toggle Project Tree", "⌘1"), ("session", "New Claude Session", "⌘⇧N"), ("commit", "Commit…", "⌘K"), ("settings", "Settings", "⌘,"), ("review", "Review Changes", ""), ("run", "Run…", ""), ("updates", "Check for Updates…", "")];

/// Simple fuzzy score (in-order letters, bonus for word starts and contiguous runs), like fuzzy.ts.
pub fn fuzzy(hay: &str, q: &str) -> Option<i32> {
    if q.is_empty() { return Some(0) }
    let h: Vec<char> = hay.to_lowercase().chars().collect(); let mut score = 0; let mut hi = 0; let mut prev: Option<usize> = None;
    for qc in q.to_lowercase().chars() {
        let mut found = None; while hi < h.len() { if h[hi] == qc { found = Some(hi); break } hi += 1; }
        let i = found?; score += 1;
        if prev == Some(i.wrapping_sub(1)) { score += 5; }
        if i == 0 || !h[i - 1].is_alphanumeric() { score += 8; }
        prev = Some(i); hi += 1;
    }
    Some(score * 10 - h.len() as i32 / 4)
}
fn top<T: Clone>(list: &[T], q: &str, key: impl Fn(&T) -> String, n: usize) -> Vec<T> {
    let mut v: Vec<(i32, &T)> = list.iter().filter_map(|x| fuzzy(&key(x), q).map(|s| (s, x))).collect();
    v.sort_by(|a, b| b.0.cmp(&a.0)); v.into_iter().take(n).map(|(_, x)| x.clone()).collect()
}

#[derive(Clone)]
struct Item { kind: &'static str, title: String, sub: String, path: Option<String>, line: Option<usize>, action: Option<&'static str>, keys: String, sk: String }

impl Workspace {
    pub fn open_overlay(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()).or_else(|| (kind == "settings" || kind == "switcher" || kind == "remote" || kind == "dbconn" || kind == "dkserver" || kind == "webbm").then(String::new)) else { return };
        let (kind, tab) = match kind { "classes" | "files" | "symbols" | "text" | "actions" => ("search", kind), k => (k, "all") };
        if kind == "run" { self.load_run_info(cx); }
        let input = if ["search", "commit", "gotoline", "rename", "run"].contains(&kind) { Some(cx.new(|cx| InputState::new(window, cx).placeholder(match kind { "commit" => "Commit message", "gotoline" => "Line[:column]", "rename" => "New name", "run" => "Run a script, sync Capacitor, build an APK…", _ => "Type to search files, classes, symbols, actions…" }))) } else { None };
        if kind == "rename" { if let (Some(i), Some((path, line, ch))) = (input.as_ref(), self.rename_at.clone()) { let word = std::fs::read_to_string(&path).ok().and_then(|t| t.lines().nth(line as usize).map(|l| { let c = (ch as usize).min(l.len()); let s = l[..c].rfind(|x: char| !(x.is_alphanumeric() || x == '_' || x == '$')).map(|i| i + 1).unwrap_or(0); let e = l[c..].find(|x: char| !(x.is_alphanumeric() || x == '_')).map(|i| c + i).unwrap_or(l.len()); l[s..e].to_string() })).unwrap_or_default(); i.update(cx, |st, cx| { st.set_value(word, window, cx); }); } }
        let mut subs = vec![];
        if let Some(i) = &input {
            i.update(cx, |s, cx| s.focus(window, cx));
            subs.push(cx.subscribe(i, |w: &mut Workspace, _, ev: &InputEvent, cx| { if let InputEvent::Change = ev { if let Some(o) = w.overlay.as_mut() { o.sel = 0; } w.search_text_later(cx); cx.notify(); } }));
        }
        let focus = cx.focus_handle(); if input.is_none() { window.focus(&focus, cx); }
        let tasks = vec![]; let _ = &root;
        self.overlay = Some(Overlay { kind: kind.to_string(), input, tab: tab.to_string(), sel: if kind == "switcher" { self.saved.projects.iter().position(|p| Some(&p.id) == self.saved.active_id.as_ref()).unwrap_or(0) } else { 0 }, files: vec![], syms: vec![], hits: vec![], loading: kind == "search", include: false, tasks, focus, fixed: false, scope: None, inputs: Default::default(), _subs: subs });
        if kind == "search" { self.index_project(cx); }
        cx.notify();
    }
    fn index_project(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let inc = self.overlay.as_ref().is_some_and(|o| o.include);
        cx.spawn(async move |w, cx| {
            let (files, syms) = cx.background_executor().spawn(async move {
                crate::core::files::index(&root, inc)
            }).await;
            let _ = w.update(cx, |w, cx| { if let Some(o) = w.overlay.as_mut() { o.files = files; o.syms = syms; o.loading = false; } cx.notify(); });
        }).detach();
    }
    fn search_text_later(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.overlay.as_ref() else { return }; if o.tab != "text" || o.fixed { return }
        let q = o.input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default(); let inc = o.include || o.scope.is_some();
        let Some(root) = o.scope.clone().or_else(|| self.project().map(|p| p.root.clone())) else { return };
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
            let still = w.read_with(cx, |w, cx| w.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()) == Some(q.clone())).unwrap_or(false);
            if !still || q.chars().count() < 2 { let _ = w.update(cx, |w, cx| { if let Some(o) = w.overlay.as_mut() { o.hits.clear(); } cx.notify(); }); return }
            let hits = cx.background_executor().spawn(async move { crate::core::files::search_text(&root, &q, false, 300, inc) }).await;
            let _ = w.update(cx, |w, cx| { if let Some(o) = w.overlay.as_mut() { o.hits = hits; } cx.notify(); });
        }).detach();
    }
    fn items(&self, cx: &Context<Self>) -> Vec<Item> {
        let Some(o) = self.overlay.as_ref() else { return vec![] }; let Some(p) = self.project() else { return vec![] };
        let q = o.input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        let rel = |f: &str| f.strip_prefix(&format!("{}/", p.root)).unwrap_or(f).to_string();
        let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_string();
        let file_items = |list: &[String], n: usize| -> Vec<Item> { top(list, &q, |f| rel(f), n).into_iter().map(|f| { let r = rel(&f); let b = base(&f); Item { kind: "file", sub: r[..r.len() - b.len()].trim_end_matches('/').to_string(), title: b, path: Some(f), line: None, action: None, keys: String::new(), sk: String::new() } }).collect() };
        let sym_items = |list: &[Value], n: usize| -> Vec<Item> { top(list, &q, |s| s["name"].as_str().unwrap_or("").to_string(), n).into_iter().map(|s| Item { kind: "sym", title: s["name"].as_str().unwrap_or("").into(), sub: format!("{} · {}:{}", s["kind"].as_str().unwrap_or(""), rel(s["path"].as_str().unwrap_or("")), s["line"]), path: s["path"].as_str().map(String::from), line: s["line"].as_u64().map(|x| x as usize), action: None, keys: String::new(), sk: s["kind"].as_str().unwrap_or("").into() }).collect() };
        let acts: Vec<(&'static str, &'static str, String)> = self.keymap.iter().map(|a| (a.id, a.title, a.keys.first().map(|k| crate::core::keymap::label(k)).unwrap_or_default())).collect();
        let act_items = |n: usize| -> Vec<Item> { top(&acts, &q, |a| a.1.to_string(), n).into_iter().map(|a| Item { kind: "action", title: a.1.into(), sub: "Action".into(), path: None, line: None, action: Some(a.0), keys: a.2.clone(), sk: String::new() }).collect() };
        let recent: Vec<String> = p.tabs.iter().rev().map(|t| t.path.clone()).collect();
        let classes: Vec<Value> = o.syms.iter().filter(|s| CLASS_KINDS.contains(&s["kind"].as_str().unwrap_or(""))).cloned().collect();
        let others: Vec<Value> = o.syms.iter().filter(|s| !CLASS_KINDS.contains(&s["kind"].as_str().unwrap_or(""))).cloned().collect();
        match o.tab.as_str() {
            "files" => file_items(&o.files, 50), "recent" => file_items(&recent, 50), "classes" => sym_items(&classes, 50), "symbols" => sym_items(&others, 50), "actions" => act_items(30),
            "text" => o.hits.iter().map(|h| Item { kind: "text", title: h["text"].as_str().unwrap_or("").into(), sub: format!("{}:{}", rel(h["path"].as_str().unwrap_or("")), h["line"]), path: h["path"].as_str().map(String::from), line: h["line"].as_u64().map(|x| x as usize), action: None, keys: String::new(), sk: String::new() }).collect(),
            _ => if q.is_empty() { let mut v: Vec<Item> = file_items(&recent, 8).into_iter().map(|mut i| { i.sub = "Recent".into(); i }).collect(); v.extend(act_items(6)); v }
                 else { let mut v = sym_items(&classes, 8); v.extend(file_items(&o.files, 15)); v.extend(sym_items(&others, 6)); v.extend(act_items(6)); v },
        }
    }
    fn run_item(&mut self, it: Item, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = None;
        if let Some(p) = &it.path { self.open_file(p, window, cx); if let Some(l) = it.line { self.goto_line(p, l, window, cx); } }
        if let Some(a) = it.action { self.run_keymap_action(a, window, cx); }
        cx.notify();
    }
    pub fn run_action(&mut self, a: &str, window: &mut Window, cx: &mut Context<Self>) {
        match a {
            "save" => self.save_active(cx), "search" => self.open_overlay("search", window, cx), "text" => self.open_overlay("text", window, cx), "switch" => self.open_overlay("switcher", window, cx),
            "claude" => self.show_claude = !self.show_claude, "term" => self.show_term = !self.show_term, "tree" => { self.saved.show_tree = !self.saved.show_tree; self.persist(); }
            "session" => { self.new_session(cx); } "commit" => self.open_overlay("commit", window, cx), "settings" => self.open_overlay("settings", window, cx),
            "review" => { self.center = crate::ui::shell::Center::Review; self.review = None; } "run" => self.open_overlay("run", window, cx), "updates" => self.check_updates(true, cx), _ => {}
        }
        cx.notify();
    }
    fn ov_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.overlay.as_ref().map(|o| o.kind.clone()) else { return };
        if kind == "run" { if let Some(o) = self.overlay.as_mut() { let _ = o; } }
        let n = match kind.as_str() { "search" => self.items(cx).len(), "switcher" => self.saved.projects.len() + 1, "run" => self.run_tasks_shown(cx).len(), _ => 0 };
        match key {
            "up" => { if let Some(o) = self.overlay.as_mut() { o.sel = o.sel.saturating_sub(1); } }
            "down" => { if let Some(o) = self.overlay.as_mut() { o.sel = (o.sel + 1).min(n.saturating_sub(1)); } }
            "tab" | "shifttab" if kind == "search" => { if let Some(o) = self.overlay.as_mut() { let i = TABS.iter().position(|t| t.0 == o.tab).unwrap_or(0); o.tab = TABS[(i + if key == "tab" { 1 } else { TABS.len() - 1 }) % TABS.len()].0.to_string(); o.sel = 0; } self.search_text_later(cx); }
            "enter" => match kind.as_str() {
                "search" => { let sel = self.overlay.as_ref().map(|o| o.sel).unwrap_or(0); if let Some(it) = self.items(cx).get(sel).cloned() { self.run_item(it, window, cx); } }
                "switcher" => { let sel = self.overlay.as_ref().map(|o| o.sel).unwrap_or(0); self.switch_to(sel, cx); }
                "commit" => self.do_commit(cx),
                "gotoline" => { let v = self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()).unwrap_or_default(); self.overlay = None;
                    let mut it = v.split(':'); let line: usize = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0); let col: usize = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(1);
                    if line > 0 { if let Some(p) = self.project().and_then(|p| p.active.clone()) { if let Some(d) = self.editors.docs.get(&p) { let st = d.state.clone(); st.update(cx, |s, cx| s.set_cursor_position(gpui_component::input::Position { line: (line - 1) as u32, character: (col.max(1) - 1) as u32 }, window, cx)); } } } }
                "rename" => { let v = self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default(); self.overlay = None; if !v.is_empty() { self.do_rename(v, window, cx); } }
                "run" => { let sel = self.overlay.as_ref().map(|o| o.sel).unwrap_or(0); if let Some(t) = self.run_tasks_shown(cx).get(sel).cloned() { self.pick_run(t, cx); } }
                _ => {}
            },
            _ => cx.propagate(),
        }
        cx.notify();
    }
    fn switch_to(&mut self, i: usize, cx: &mut Context<Self>) {
        self.overlay = None;
        if i >= self.saved.projects.len() {
            let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
            cx.spawn(async move |w, cx| { if let Ok(Ok(Some(p))) = rx.await { if let Some(p) = p.first() { let r = p.to_string_lossy().to_string(); let _ = w.update(cx, |w, cx| { add_project(&mut w.saved, &r); w.refresh_project(); w.persist(); cx.notify(); }); } } }).detach();
            return
        }
        let id = self.saved.projects[i].id.clone(); self.switch_project(&id); cx.notify();
    }
    fn do_commit(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let msg = self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default();
        if msg.is_empty() { return }
        let r = crate::core::files::commit(&root, &msg);
        match r { Ok(_) => { self.overlay = None; self.refresh_git(); self.review_nonce += 1; self.flash("Committed", cx); } Err(e) => self.flash(&e.chars().take(120).collect::<String>(), cx) }
    }
    pub fn goto_line(&mut self, path: &str, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(d) = self.editors.docs.get(path) { let st = d.state.clone(); st.update(cx, |s, cx| { s.set_cursor_position(gpui_component::input::Position { line: line.saturating_sub(1) as u32, character: 0 }, window, cx); }); }
    }

    pub fn overlay_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // a popup always fits the window (small laptop windows, the 1.1 zoom): below the top gap, with a margin at the bottom
        let vh = window.viewport_size().height;
        let top = px(90.).min(vh * 0.1);
        OV_MAX.with(|m| m.set(vh - top - gpui_kit::px(24.)));
        OV_TOP.with(|m| m.set(top));
        let o = self.overlay.as_ref()?; let kind = o.kind.clone(); let focus = o.focus.clone();
        let modal = |w: f32| div().w(px(w)).max_h(gpui_kit::relative(0.78)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden();
        let inner: AnyElement = match kind.as_str() {
            "search" => self.search_view(t, cx),
            "switcher" => {
                let sel = o.sel; let active = self.saved.active_id.clone();
                let rows = self.saved.projects.iter().enumerate().map(|(i, p)| { let working = p.sessions.iter().filter(|s| s.convo.status == crate::core::session::Status::Working).count();
                    div().id(SharedString::from(format!("sw-{i}"))).h(px(58.)).flex().items_center().gap(px(12.)).px(px(14.)).rounded(px(10.)).when(i == sel, |d| d.bg(t.sel))
                        .child(div().size(px(10.)).rounded(px(5.)).bg(crate::ui::shell::hex(&p.color)))
                        .child(div().flex_1().flex().flex_col().child(div().font_weight(FontWeight::MEDIUM).child(p.name.clone())).child(div().text_size(px(12.5)).text_color(t.mu).child(p.root.clone())))
                        .child(if working > 0 { div().flex().items_center().gap(px(6.)).text_color(t.clay).text_size(px(12.5)).child(pulse(t.clay)).child("Claude working").into_any_element() } else if Some(&p.id) == active.as_ref() { div().text_color(t.green).text_size(px(12.5)).child("Active").into_any_element() } else { div().flex().items_center().gap(px(5.)).text_color(t.fa).text_size(px(12.5)).child(icon("moon", 13., t.fa)).child("Sleeping").into_any_element() })
                        .child(kbd(t, format!("{}", i + 1)))
                        .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { if o.sel != i { o.sel = i; cx.notify(); } } }))
                        .on_click(cx.listener(move |w, _, _, cx| w.switch_to(i, cx))) }).collect::<Vec<_>>();
                let n = self.saved.projects.len();
                modal(640.).child(div().h(px(52.)).flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Switch project")).child(kbd(t, "esc")))
                    .child(div().id("sw-list").p(px(8.)).overflow_y_scroll().flex().flex_col().child(div().flex_none().flex().flex_col().gap(px(2.)).children(rows))
                        .child(div().id("sw-open").h(px(58.)).flex().items_center().gap(px(12.)).px(px(14.)).rounded(px(10.)).when(sel == n, |d| d.bg(t.sel)).child(icon("plus", 16., t.mu)).child("Open folder…").on_click(cx.listener(move |w, _, _, cx| w.switch_to(n, cx)))))
                    .into_any_element()
            }
            "commit" => {
                let n = self.project().map(|p| p.git.len()).unwrap_or(0); let inp = o.input.clone().unwrap();
                modal(520.).child(div().h(px(52.)).flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).font_weight(FontWeight::SEMIBOLD).child(format!("Commit {n} changed files")))
                    .child(div().p(px(16.)).flex().flex_col().gap(px(12.)).child(Input::new(&inp))
                        .child(div().flex().gap(px(8.)).justify_end().child(ghost(t).id("cm-cancel").child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.overlay = None; cx.notify(); })))
                            .child(primary(t).id("cm-go").child("Commit all").on_click(cx.listener(|w, _, _, cx| w.do_commit(cx))))))
                    .into_any_element()
            }
            "run" => self.run_picker_view(t, cx),
            "settings" => self.settings_view(t, window, cx),
            "remote" => self.remote_view(t, cx),
            "dbconn" => self.db_dialog_view(t, window, cx),
            "dkserver" => self.dk_dialog_view(t, cx),
            "webbm" => self.web_dialog_view(t, cx),
            "gotoline" | "rename" => { let inp = o.input.clone().unwrap(); let title = if kind == "gotoline" { "Go to Line" } else { "Rename" };
                modal(420.).child(div().h(px(48.)).flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().p(px(16.)).flex().flex_col().gap(px(10.)).child(Input::new(&inp)).child(div().text_size(px(12.5)).text_color(t.fa).child(if kind == "gotoline" { "Enter to go · Esc to close" } else { "Enter renames it everywhere (language server) · Esc to close" }))).into_any_element() }
            _ => return None,
        };
        let _ = window;
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().justify_center().pt(OV_TOP.with(|m| m.get())).key_context("Overlay").track_focus(&focus)
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, cx| { w.overlay = None; cx.notify(); }))
            .on_action(cx.listener(|w, _: &OvUp, window, cx| w.ov_key("up", window, cx))).on_action(cx.listener(|w, _: &OvDown, window, cx| w.ov_key("down", window, cx)))
            .on_action(cx.listener(|w, _: &OvEnter, window, cx| w.ov_key("enter", window, cx))).on_action(cx.listener(|w, _: &OvTab, window, cx| w.ov_key("tab", window, cx))).on_action(cx.listener(|w, _: &OvShiftTab, window, cx| w.ov_key("shifttab", window, cx)))
            .on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, _, cx| { if w.overlay.as_ref().is_some_and(|o| o.kind == "switcher") { if let Ok(n) = e.keystroke.key.parse::<usize>() { if n >= 1 && n <= w.saved.projects.len() { w.switch_to(n - 1, cx); } } } }))
            .child(div().on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(inner)).into_any_element())
    }

    fn search_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let items = self.items(cx); let o = self.overlay.as_ref().unwrap();
        let (sel, tab, inp, loading, inc, nhits) = (o.sel, o.tab.clone(), o.input.clone().unwrap(), o.loading, o.include, o.hits.len());
        let q = inp.read(cx).value().to_string();
        let tabs = TABS.map(|(id, name)| div().id(SharedString::from(format!("stab-{id}"))).px(px(12.)).h(px(30.)).flex().items_center().rounded(px(8.)).text_size(px(13.)).when(id == tab, |d| d.bg(t.chip).text_color(t.tx)).when(id != tab, |d| d.text_color(t.mu).hover(|s| s.text_color(t.tx))).child(name)
            .on_click(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { o.tab = id.to_string(); o.sel = 0; } w.search_text_later(cx); cx.notify(); })));
        let glyph = |k: &str| match k { "class" => "C", "interface" => "I", "trait" => "T", "enum" => "E", "struct" => "S", "type" => "T", "mod" => "M", "function" => "ƒ", _ => "•" };
        let rows = items.into_iter().enumerate().map(|(i, it)| { let it2 = it.clone();
            div().id(SharedString::from(format!("sr-{i}"))).h(px(38.)).flex().items_center().gap(px(10.)).px(px(12.)).rounded(px(9.)).when(i == sel, |d| d.bg(t.sel))
                .child(match it.kind { "file" => file_badge(it.path.as_deref().unwrap_or(""), 22.).into_any_element(), "sym" => div().w(px(22.)).h(px(16.)).rounded(px(5.)).bg(t.sel).text_color(t.blue).text_size(px(10.)).font_weight(FontWeight::BOLD).flex().items_center().justify_center().child(glyph(&it.sk)).into_any_element(), "text" => icon("search", 14., t.fa).into_any_element(), _ => icon("term", 16., t.blue).into_any_element() })
                .child(div().max_w(gpui_kit::relative(0.6)).overflow_hidden().whitespace_nowrap().text_ellipsis().when(it.kind == "text", |d| d.font_family(MONO).text_size(px(13.))).child(it.title.clone()))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.5)).text_color(t.fa).child(it.sub.clone()))
                .when(!it.keys.is_empty(), |d| d.child(kbd(t, it.keys.clone())))
                .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { if o.sel != i { o.sel = i; cx.notify(); } } }))
                .on_click(cx.listener(move |w, _, window, cx| w.run_item(it2.clone(), window, cx))) }).collect::<Vec<_>>();
        let empty = rows.is_empty();
        div().w(fit_w(760.)).max_h(ov_max(620.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(52.)).flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("search", 18., t.blue))
                .when_some(self.overlay.as_ref().and_then(|o| o.scope.clone()), |d, sc| { let root = self.project().map(|p| p.root.clone()).unwrap_or_default(); d.child(div().id("scopechip").flex().items_center().gap(px(5.)).px(px(8.)).h(px(24.)).rounded(px(7.)).bg(t.chip).text_size(px(12.5)).text_color(t.mu).child(icon("folder", 12., t.mu)).child(sc.strip_prefix(&format!("{root}/")).unwrap_or(&sc).to_string()).child(icon("x", 11., t.mu)).on_click(cx.listener(|w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { o.scope = None; } w.search_text_later(cx); cx.notify(); }))) })
                .child(div().flex_1().child(Input::new(&inp).appearance(false))))
            .child(div().flex().gap(px(4.)).px(px(10.)).py(px(6.)).border_b_1().border_color(t.bd).children(tabs))
            .child(div().id("sr-list").flex_1().min_h(px(60.).min(ov_max(60.))).overflow_y_scroll().p(px(8.)).flex().flex_col().child(div().flex_none().flex().flex_col().gap(px(2.)).children(rows))
                .when(empty, |d| d.child(div().p(px(14.)).text_color(t.mu).child(if tab == "text" && q.chars().count() < 2 { "Type at least 2 characters" } else { "No results" }))))
            .child(div().flex().items_center().gap(px(16.)).px(px(14.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(12.5)).text_color(t.mu)
                .child(div().flex().gap(px(4.)).child(kbd(t, "↑↓")).child("navigate")).child(div().flex().gap(px(4.)).child(kbd(t, "⏎")).child("open")).child(div().flex().gap(px(4.)).child(kbd(t, "⇥")).child("next tab")).child(div().flex_1())
                .when(loading, |d| d.child("indexing…")).when(tab == "text", |d| d.child(if nhits >= 300 { "first 300 matches".to_string() } else { format!("{nhits} matches") }))
                .child(div().id("sr-inc").flex().items_center().gap(px(6.)).child(div().size(px(14.)).rounded(px(3.)).border_1().border_color(t.bd2).when(inc, |d| d.bg(t.blue))).child("Include vendor & ignored files")
                    .on_click(cx.listener(|w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { o.include = !o.include; o.loading = true; } w.index_project(cx); w.search_text_later(cx); cx.notify(); }))))
            .into_any_element()
    }

    /// A text field of the settings window; Enter or leaving it saves.
    fn setting_input(&mut self, key: &str, ph: &str, init: String, save: fn(&mut Workspace, String), window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(i) = self.overlay.as_ref().and_then(|o| o.inputs.get(key)) { return i.clone() }
        let ph = ph.to_string(); let inp = cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder(ph); s.set_value(init, window, cx); s });
        let sub = cx.subscribe(&inp, move |w: &mut Workspace, st, ev: &InputEvent, cx| { if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) { let v = st.read(cx).value().trim().to_string(); save(w, v); w.persist(); w.run_info.clear(); cx.notify(); } });
        if let Some(o) = self.overlay.as_mut() { o.inputs.insert(key.into(), inp.clone()); o._subs.push(sub); }
        inp
    }
    fn settings_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use crate::core::gitsound::GitEv;
        let st = self.saved.settings.clone();
        let sec = self.overlay.as_ref().map(|o| o.tab.clone()).filter(|t| SETTINGS_TABS.iter().any(|x| x.0 == t)).unwrap_or("general".into());
        let jdk = self.setting_input("jdk", "auto-detected", st.java_home.clone(), |w, v| w.saved.settings.java_home = v, window, cx);
        let sdk = self.setting_input("sdk", "auto-detected", st.android_home.clone(), |w, v| w.saved.settings.android_home = v, window, cx);
        let proj = self.project().map(|p| (p.name.clone(), p.java_home.clone().unwrap_or_default(), p.android_home.clone().unwrap_or_default()));
        let pj = proj.clone().map(|(_, j, _)| self.setting_input("pjdk", if st.java_home.is_empty() { "same as all projects" } else { "same as all projects" }, j, |w, v| { if let Some(p) = w.project_mut() { p.java_home = Some(v).filter(|x| !x.is_empty()); } }, window, cx));
        let ps = proj.clone().map(|(_, _, a)| self.setting_input("psdk", "same as all projects", a, |w, v| { if let Some(p) = w.project_mut() { p.android_home = Some(v).filter(|x| !x.is_empty()); } }, window, cx));
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        // a project on another Mac: its servers are looked for there when a file opens (not here)
        let remote_root = crate::core::remote::is_remote(&root);
        const LSPS: [(&str, &str); 4] = [("php", "PHP · Intelephense"), ("ts", "TypeScript / JavaScript"), ("py", "Python · Pyright"), ("rs", "Rust · rust-analyzer")];
        // a project on another Mac: its servers are looked for there (asked once when Settings opens; None = not known yet)
        let servers: Vec<(&str, &str, Option<String>)> = if remote_root {
            if !self.remote.lsp.contains_key(&root) { self.remote.lsp.insert(root.clone(), None); crate::core::remote::lsp_status_async(&root); }
            match self.remote.lsp.get(&root).cloned().flatten() { Some(st) => LSPS.iter().map(|(l, n)| (*l, *n, st.get(*l).cloned().flatten())).collect(), None => vec![] }
        } else { LSPS.iter().map(|(l, n)| (*l, *n, crate::core::lsp::server_for(l, &root).err())).collect() };
        macro_rules! seg { ($id:expr, $opts:expr, $cur:expr, $set:expr) => {{
            let cur = $cur; let mut d = div().flex().flex_wrap().items_center().p(px(2.)).rounded(px(9.)).bg(t.island2);
            for (v, l) in $opts { let on = cur == v; let v2 = v.clone(); d = d.child(div().id(SharedString::from(format!("{}-{}", $id, l))).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(l)
                .on_click(cx.listener(move |w, _, _, cx| { let f: &dyn Fn(&mut Workspace, _) = &$set; f(w, v2.clone()); w.persist(); cx.notify(); }))); }
            d }}; }
        // the name and the control on one line, the hint under them across the whole row: a full-width hint is measured
        // at its real width, so a long one gets all the lines it needs (beside the control it was measured too wide
        // and a two-line hint ran into the next setting)
        let row = |label: &str, hint: &str, ctl: AnyElement| div().flex().flex_col().gap(px(3.)).border_b_1().border_color(t.bd).py(px(8.))
            // too narrow for both on one line: the control goes under the name (never off to the side)
            .child(div().min_h(px(30.)).flex().flex_wrap().items_center().gap_x(px(14.)).gap_y(px(6.)).child(div().flex_1().min_w(px(160.)).child(label.to_string())).child(div().relative().child(probe(format!("set-ctl:{label}"))).max_w_full().child(ctl)))
            .when(!hint.is_empty(), |d| d.child(div().relative().child(probe(format!("set-hint:{label}"))).text_size(px(12.5)).text_color(t.fa).child(hint.to_string())));
        let h3 = |x: &str| div().mt(px(22.)).mb(px(8.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(x.to_uppercase());
        let onoff = [(true, "On"), (false, "Off")];
        div().w(fit_w(860.)).h(ov_max(640.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(52.)).flex().items_center().px(px(20.)).border_b_1().border_color(t.bd).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child("Settings")).child(kbd(t, "esc")))
            .child(div().flex_1().min_h_0().flex()
                // the categories: one is shown at a time
                .child(div().w(px(176.)).flex_none().border_r_1().border_color(t.bd).p(px(8.)).flex().flex_col().gap(px(2.)).children(SETTINGS_TABS.iter().map(|(id, title)| { let on = sec == *id; let id2 = id.to_string();
                    div().id(SharedString::from(format!("set-tab-{id}"))).relative().child(probe(format!("set-tab-{id}"))).cursor_pointer().h(px(32.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(13.5))
                        .when(on, |d| d.bg(t.sel).text_color(t.tx).font_weight(FontWeight::MEDIUM)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover)))
                        .child(title.to_string()).on_click(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { o.tab = id2.clone(); } cx.notify(); })) })))
            .child(div().id("set-body").relative().child(probe("set-body")).flex_1().min_w_0().min_h_0().overflow_y_scroll().overflow_x_hidden().px(px(24.)).pb(px(22.)).pt(px(14.)).flex().flex_col()
                .child(div().mb(px(4.)).text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(SETTINGS_TABS.iter().find(|x| x.0 == sec).map(|x| x.1).unwrap_or("")))
                .when(sec == "general", |d| d.child(row("Theme", "", seg!("theme", [("dark".to_string(), "Dark"), ("light".to_string(), "Light")], st.theme.clone(), |w: &mut Workspace, v: String| { w.saved.settings.theme = v; let th = w.theme(); let _ = th; w.retheme = true; }).into_any_element())))
                .when(sec == "general", |d| d.child(row("Auto-save", "Write changes to disk as you type, when switching away and before sending to Claude", seg!("autosave", onoff, st.auto_save, |w: &mut Workspace, v: bool| w.saved.settings.auto_save = v).into_any_element())))
                .when(sec == "general", |d| d.child(row("Copy on select", "Claude chat & terminal, like the Claude Code CLI", seg!("cos", onoff, st.copy_on_select, |w: &mut Workspace, v: bool| w.saved.settings.copy_on_select = v).into_any_element())))
                .when(sec == "general", |d| d.child(row("Editor font size", "", seg!("fs", [(12.0f32, "12"), (13., "13"), (14., "14"), (15., "15"), (16., "16"), (18., "18")], st.font_size, |w: &mut Workspace, v: f32| w.saved.settings.font_size = v).into_any_element())))
                .when(sec == "editor", |d| d.child(row("Build memory", "Gradle and Xcode without the IDE. Auto = low-RAM on Macs under 12 GB (single-use JVM, capped heap, 2 workers)", seg!("bmode", [("auto".to_string(), "Auto"), ("low".to_string(), "Low RAM"), ("fast".to_string(), "Fast")], st.build_mode.clone(), |w: &mut Workspace, v: String| w.saved.settings.build_mode = v).into_any_element())))
                .when(sec == "editor", |d| d.child(row("Parallel builds", "Android and iOS at the same time. Auto = only on Macs with 16 GB or more; otherwise they queue", seg!("pbuild", [("auto".to_string(), "Auto"), ("on".to_string(), "On"), ("off".to_string(), "Off")], st.parallel_builds.clone(), |w: &mut Workspace, v: String| w.saved.settings.parallel_builds = v).into_any_element())))
                .when(sec == "editor", |d| d.child(row("JDK path", "Projects on this Mac. Empty = auto-detect (JAVA_HOME, Homebrew, Android Studio's bundled JDK)", div().w(px(300.)).max_w_full().child(Input::new(&jdk).small()).into_any_element())))
                .when(sec == "editor", |d| d.child(row("Android SDK path", "Projects on this Mac. Empty = auto-detect (ANDROID_HOME, android/local.properties, ~/Library/Android/sdk)", div().w(px(300.)).max_w_full().child(Input::new(&sdk).small()).into_any_element())))
                .when(sec == "editor", |d| d.when_some(proj.clone().zip(pj).zip(ps), |d, (((n, _, _), pj), ps)| d
                    .child(row(&format!("JDK path · {n}"), if remote_root { "This project is on another Mac: a path on that Mac (its builds run there). Empty = found there automatically" } else { "Only this project (e.g. it needs JDK 17 while others use 21). Empty = use the setting above" }, div().w(px(300.)).max_w_full().child(Input::new(&pj).small()).into_any_element()))
                    .child(row(&format!("Android SDK path · {n}"), if remote_root { "A path on the other Mac. Empty = found there automatically" } else { "Only this project. Empty = use the setting above" }, div().w(px(300.)).max_w_full().child(Input::new(&ps).small()).into_any_element()))))
                .when(sec == "editor", |d| d.child(row("Reformat on save", "(Pint, Prettier, ruff/black, rustfmt when found in the project)", seg!("fos", onoff, st.format_on_save, |w: &mut Workspace, v: bool| w.saved.settings.format_on_save = v).into_any_element())))
                .when(sec == "general", |d| d.child(row("Interface size", "scales the whole IDE", seg!("zoom", [(0.95f32, "Small"), (1.1, "Comfortable"), (1.25, "Large"), (1.4, "Extra large")], st.ui_zoom, |w: &mut Workspace, v: f32| { w.saved.settings.ui_zoom = v; w.retheme = true; }).into_any_element())))
                .when(sec == "general", |d| d.child(row("Code size", "editor and terminal", seg!("codesz", [(12.0f32, "12"), (13., "13"), (14., "14"), (15., "15"), (16., "16"), (18., "18")], st.font_size, |w: &mut Workspace, v: f32| w.saved.settings.font_size = v).into_any_element())))
                .when(sec == "general", |d| d.child(row("Chat text size", "", seg!("cs", [(13.0f32, "13"), (14., "14"), (15., "15"), (16., "16"), (18., "18")], st.chat_size, |w: &mut Workspace, v: f32| { w.saved.settings.chat_size = v; for u in w.panes_ui.values_mut() { u.ui_ver += 1; } }).into_any_element())))
                .when(sec == "updates", |d| d.child(row(&format!("Tern {}", crate::core::update::current()), "New versions are checked at launch and every 4 hours; a card offers them, and Tern waits for Claude before restarting",
                    div().id("check-updates").cursor_pointer().relative().child(probe("check-updates")).h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_size(px(13.)).text_color(t.tx).hover(|s| s.bg(t.hover))
                        .child(if matches!(self.upd.st, crate::ui::update::St::Checking) { "Checking…" } else { "Check for updates" }).on_click(cx.listener(|w, _, _, cx| { w.overlay = None; w.check_updates(true, cx); })).into_any_element())))
                .when(sec == "updates", |d| d.child({
                    let checked = crate::core::commands::manifest().cli.version.clone();
                    let (label, hint) = match self.chat.health.clone() {
                        Some(crate::core::claude_health::Health::Ok { version } | crate::core::claude_health::Health::SignedOut { version } | crate::core::claude_health::Health::Old { version }) =>
                            (format!("Claude Code {version}"), if crate::core::update::newer(&version, &checked) { format!("Newer than the version Tern's / commands were checked with ({checked}). Most likely all is well; a check (native/scripts/check-claude-cli.sh) confirms it.") } else { format!("Tern's / commands were checked with this version ({checked}).") }),
                        Some(crate::core::claude_health::Health::Missing) => ("Claude Code".into(), "Not installed: the chat shows how to install it.".into()),
                        None => ("Claude Code".into(), "Checking…".into()),
                    };
                    row(&label, &hint, div().into_any_element())
                }))
                .when(sec == "claude", |d| d.child(row("Live streaming", "CLI engine: show Claude's words, thinking and commands as they are written (a local proxy reads the CLI's answer stream; nothing is changed). Restart a session to apply.", seg!("live", onoff, st.cli_live != Some(false), |w: &mut Workspace, v: bool| w.saved.settings.cli_live = Some(v)).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Engine", "for new sessions, in every project · switch any session with its Stream / CLI chip", seg!("eng", [("stream".to_string(), "Stream (direct, recommended)"), ("cli".to_string(), "CLI (the interactive claude behind the chat)")], st.claude_engine.clone().unwrap_or("stream".into()), |w: &mut Workspace, v: String| w.saved.settings.claude_engine = Some(v)).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Default permission mode for new sessions", "", seg!("mode", [("manual".to_string(), "Ask"), ("acceptEdits".to_string(), "Auto-edit"), ("auto".to_string(), "Auto"), ("plan".to_string(), "Plan")], st.claude_mode.clone(), |w: &mut Workspace, v: String| w.saved.settings.claude_mode = v).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Model", "for new sessions", seg!("model", [("".to_string(), "Default"), ("opus".to_string(), "Opus"), ("sonnet".to_string(), "Sonnet"), ("haiku".to_string(), "Haiku")], st.model.clone(), |w: &mut Workspace, v: String| w.saved.settings.model = v).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Effort", "how hard Claude thinks", seg!("effort", [("".to_string(), "Default"), ("low".to_string(), "Low"), ("medium".to_string(), "Medium"), ("high".to_string(), "High"), ("max".to_string(), "Max")], st.effort.clone(), |w: &mut Workspace, v: String| w.saved.settings.effort = v).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Keep Claude warm", "minutes an idle session keeps its process (RAM); it resumes instantly after", seg!("warm", [(2u64, "2"), (5, "5"), (10, "10"), (30, "30")], st.keep_warm_min, |w: &mut Workspace, v: u64| w.saved.settings.keep_warm_min = v).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Show thinking live", "expand Claude's reasoning while it streams", seg!("think", onoff, st.show_thinking, |w: &mut Workspace, v: bool| w.saved.settings.show_thinking = v).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Suggest next prompts", "grey text in the box after each reply; → or Tab uses it (one small extra model call per reply)", seg!("sug", onoff, st.suggest_prompts, |w: &mut Workspace, v: bool| w.saved.settings.suggest_prompts = v).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Vim keys in the message box", "", seg!("vim", onoff, st.vim_input, |w: &mut Workspace, v: bool| w.saved.settings.vim_input = v).into_any_element())))
                .when(sec == "general", |d| d.child(row("Keep this Mac awake", "While Tern is open, so long Claude work and builds are not cut off by sleep (macOS caffeinate). Also ☕ in the status bar. While another Mac is connected to this one, it stays awake by itself.", seg!("awake", [("off".to_string(), "Off"), ("on".to_string(), "On"), ("system".to_string(), "On, screen may sleep")], st.keep_awake.clone(), |w: &mut Workspace, v: String| { w.saved.settings.keep_awake = v; w.apply_awake(); }).into_any_element())))
                .when(sec == "remote", |d| d.children(self.remote_settings(t, window, cx)))
                .when(sec == "sounds", |d| d.children([(GitEv::Push, "Push", "when a push leaves this Mac: by Claude, Tern's terminal or any other app"), (GitEv::Tag, "New tag", "when a tag is made here (tags that come with a fetch or pull stay silent)"), (GitEv::Mr, "Merge request", "when Claude opens a pull or merge request (gh pr create, glab mr create)")].into_iter().map(|(ev, label, hint)| {
                    let file = st.sounds.get(ev).to_string(); let k = ev.key(); let f2 = file.clone();
                    let btn = |id: String, txt: &str| div().id(SharedString::from(id.clone())).cursor_pointer().relative().child(probe(id)).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_size(px(13.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(txt.to_string());
                    row(label, hint, div().flex().items_center().gap(px(6.))
                        .child(div().relative().child(probe(format!("snd-name-{k}"))).max_w(px(180.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).text_color(if file.is_empty() { t.fa } else { t.mu }).child(if file.is_empty() { "None".to_string() } else { crate::core::gitsound::label(ev, &file) }))
                        .when(!file.is_empty(), |d| d.child(btn(format!("snd-play-{k}"), "▶").on_click(move |_, _, _| crate::core::gitsound::play_now(&f2)))
                            .child(btn(format!("snd-off-{k}"), "✕").on_click(cx.listener(move |w, _, _, cx| { crate::core::gitsound::forget(ev); w.saved.settings.sounds.set(ev, String::new()); w.persist(); cx.notify(); }))))
                        .child(btn(format!("snd-pick-{k}"), "Choose…").on_click(cx.listener(move |w, _, _, cx| w.pick_sound(ev, cx)))).into_any_element())
                })))
                .when(sec == "lsp", |d| d.child(div().pb(px(6.)).text_size(px(12.5)).text_color(t.fa).child(if remote_root { "Language servers give the editor its smarts for a language: completion, go to definition, hover info and error underlines. This project is on another Mac: these are the servers there, and Install puts one there." } else { "Language servers give the editor its smarts for a language: completion, go to definition, hover info and error underlines. Optional: without one a file still opens and edits normally. Each starts only when you open a file of its language." })))
                .when(sec == "lsp" && remote_root && servers.is_empty(), |d| d.child(div().py(px(10.)).text_size(px(13.)).text_color(t.mu).child("Asking the other Mac…")))
                .when(sec == "lsp", |d| d.children(servers.into_iter().map(|(l, n, miss)| row(n, "", match miss { None => div().flex().items_center().gap(px(8.)).text_size(px(13.)).text_color(t.mu).child(div().size(px(7.)).rounded(px(4.)).bg(t.green)).child("installed").into_any_element(),
                    Some(_) => primary(t).id(SharedString::from(format!("inst-{l}"))).child("Install").on_click(cx.listener(move |w, _, _, cx| { let k = format!("{}::{l}", w.project().map(|p| p.root.clone()).unwrap_or_default()); w.overlay = None; w.install_lsp(&k, cx); })).into_any_element() }))))
                .when(sec == "keymap", |d| d.child(self.shortcuts_view(t, cx)))
))
            .into_any_element()
    }
}

impl Workspace {
    fn load_run_info(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project().cloned() else { return };
        let jh = p.java_home.clone().filter(|x| !x.is_empty()).unwrap_or(self.saved.settings.java_home.clone()); let ah = p.android_home.clone().filter(|x| !x.is_empty()).unwrap_or(self.saved.settings.android_home.clone());
        let root = p.root.clone();
        // a project on another Mac: its tasks and tools are looked at there
        if crate::core::remote::is_remote(&root) { crate::core::remote::run_info_async(&root, p.java_home.as_deref().unwrap_or(""), p.android_home.as_deref().unwrap_or("")); return }
        cx.spawn(async move |w, cx| {
            let r2 = root.clone();
            let data = cx.background_executor().spawn(async move { (crate::core::files::run::project_info_impl(&r2), crate::core::files::run::toolchain_impl(&r2, &jh, &ah)) }).await;
            let _ = w.update(cx, |w, cx| { w.run_info.insert(root, data); cx.notify(); });
        }).detach();
    }
    fn run_tasks(&self) -> Vec<crate::core::tasks::RunTask> {
        let Some(p) = self.project() else { return vec![] }; let Some((info, tc)) = self.run_info.get(&p.root) else { return vec![] };
        let low = crate::core::tasks::low_ram_for(&self.saved.settings.build_mode, tc.mem_gb);
        let mut ts = crate::core::tasks::build_tasks(info, low, p.web_build.clone());
        // tasks not covered by today's detection (composer, make, cargo) still come last
        let known: std::collections::HashSet<String> = ts.iter().map(|x| x.cmd.clone()).collect();
        let found = if crate::core::remote::is_remote(&p.root) { self.remote.tasks.get(&p.root).cloned().unwrap_or_default() } else { detect_tasks(&p.root) };
        for (title, cmd, group) in found { if group != "Scripts" && !known.contains(&cmd) { ts.push(crate::core::tasks::RunTask { id: format!("x:{cmd}"), group: "Scripts", title: format!("{title} ({group})"), cmd, heavy: false, needs: vec![], steps: vec![] }); } }
        ts
    }
    fn run_tasks_shown(&self, cx: &App) -> Vec<crate::core::tasks::RunTask> {
        let q = self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        let all = self.run_tasks();
        if q.trim().is_empty() { all } else { top(&all, &q, |t| format!("{} {}", t.title, t.cmd), 60) }
    }
    fn pick_run(&mut self, t: crate::core::tasks::RunTask, cx: &mut Context<Self>) {
        let tc = self.project().and_then(|p| self.run_info.get(&p.root)).map(|x| x.1.clone());
        let m = crate::core::tasks::missing_tools(&t, tc.as_ref());
        if !m.is_empty() { self.flash(&format!("Needs {} — see the hint below", m.iter().map(|x| x.0.clone()).collect::<Vec<_>>().join(", ")), cx); return }
        self.overlay = None; self.run_task(t, None, cx);
    }
    fn run_picker_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.project().cloned() else { return div().into_any_element() };
        let o = self.overlay.as_ref().unwrap(); let (sel, inp) = (o.sel, o.input.clone().unwrap());
        let q = inp.read(cx).value().to_string();
        let data = self.run_info.get(&p.root).cloned();
        let shown = self.run_tasks_shown(cx); let all_n = self.run_tasks().len();
        let tc = data.as_ref().map(|d| d.1.clone());
        let low = data.as_ref().is_some_and(|d| crate::core::tasks::low_ram_for(&self.saved.settings.build_mode, d.1.mem_gb));
        let cur = shown.get(sel).cloned(); let miss = cur.as_ref().map(|c| crate::core::tasks::missing_tools(c, tc.as_ref())).unwrap_or_default();
        let mut rows: Vec<AnyElement> = vec![]; let mut last = "";
        for (i, task) in shown.iter().enumerate() {
            if q.trim().is_empty() && task.group != last { rows.push(div().px(px(12.)).pt(px(12.)).pb(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(task.group.to_uppercase()).into_any_element()); last = task.group; }
            let m = crate::core::tasks::missing_tools(task, tc.as_ref()); let t2 = task.clone();
            let meta = if !task.steps.is_empty() { "web build + sync, then Gradle and Xcode one after the other".to_string() } else if task.cmd.chars().count() > 110 { format!("{}…", task.cmd.chars().take(110).collect::<String>()) } else { task.cmd.clone() };
            rows.push(div().id(SharedString::from(format!("run-{i}"))).h(px(58.)).flex().items_center().gap(px(12.)).px(px(12.)).rounded(px(10.)).when(i == sel, |d| d.bg(t.sel))
                .child(div().size(px(32.)).rounded(px(10.)).flex().items_center().justify_center().bg(t.clay.opacity(0.15)).child(icon(match task.group { "Capacitor" => "branch", "Scripts" => "term", _ => "play" }, 13., t.clay)))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(task.title.clone())).child(div().font_family(MONO).text_size(px(12.5)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(meta)))
                .child(if !m.is_empty() { div().text_size(px(13.)).text_color(t.amber).child(format!("needs {}", m[0].0)).into_any_element() } else if task.heavy { div().text_size(px(13.)).text_color(t.fa).child("heavy").into_any_element() } else { div().into_any_element() })
                .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { if o.sel != i { o.sel = i; cx.notify(); } } }))
                .on_click(cx.listener(move |w, _, _, cx| w.pick_run(t2.clone(), cx))).into_any_element());
        }
        let chips: Vec<AnyElement> = data.as_ref().map(|(info, tc)| tc.tools.iter().filter(|x| x.name != "adb" && (x.name != "CocoaPods" || info.capacitor.as_ref().is_some_and(|c| c.ios == "workspace")) && (info.capacitor.is_some() || x.name.is_empty() || (info.java.is_some() && (x.name == "JDK" || x.name == "Maven")))).map(|x|
            div().flex().items_center().gap(px(6.)).px(px(8.)).h(px(24.)).rounded(px(999.)).bg(t.chip).text_size(px(12.)).text_color(if x.ok { t.mu } else { t.amber }).child(div().size(px(6.)).rounded(px(3.)).bg(if x.ok { t.green } else { t.amber })).child(x.name.clone()).into_any_element()).collect()).unwrap_or_default();
        let scripts: Vec<String> = data.as_ref().map(|d| d.0.scripts.iter().map(|s| s.name.clone()).collect()).unwrap_or_default();
        let web = p.web_build.clone().or_else(|| crate::core::tasks::pick_web_build(&scripts));
        div().w(fit_w(720.)).max_h(ov_max(640.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(52.)).flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("play", 17., t.green)).child(div().flex_1().child(Input::new(&inp).appearance(false))).child(kbd(t, "esc")))
            .when_some(data.clone(), |d, (info, tc)| d.child(div().flex().flex_wrap().items_center().gap(px(6.)).px(px(14.)).py(px(8.)).border_b_1().border_color(t.bd).children(chips)
                .when(info.capacitor.is_some(), |d| d.child(div().px(px(8.)).h(px(24.)).flex().items_center().rounded(px(999.)).bg(t.chip).text_size(px(12.)).text_color(t.mu).child(format!("{} · {} GB", if low { "Low-RAM builds" } else { "Fast builds" }, tc.mem_gb.round()))))
                .child(div().flex_1()).child(div().px(px(8.)).h(px(24.)).flex().items_center().rounded(px(999.)).bg(t.chip).text_size(px(12.)).text_color(t.mu).child(format!("{}{}", if info.pm.is_empty() { "npm".into() } else { info.pm.clone() }, if info.vue { " · Vue" } else { "" })))))
            .child(div().id("run-list").flex_1().min_h(px(60.)).overflow_y_scroll().p(px(8.)).flex().flex_col().gap(px(2.))
                .when(data.is_none(), |d| d.child(div().p(px(14.)).text_color(t.mu).child("Looking at the project…")))
                .when(data.is_some() && shown.is_empty(), |d| d.child(div().p(px(14.)).text_color(t.mu).child(if all_n > 0 { "No matching tasks" } else { "No package.json scripts or Capacitor project found here" })))
                .child(div().flex_none().flex().flex_col().gap(px(2.)).children(rows)))
            .when(!miss.is_empty(), |d| d.child(div().px(px(14.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(13.)).text_color(t.amber).children(miss.iter().map(|(n, f)| div().child(format!("{n} not found. {f}"))))))
            .child(div().flex().items_center().gap(px(16.)).px(px(14.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(12.5)).text_color(t.mu)
                .child(div().flex().gap(px(4.)).child(kbd(t, "↑↓")).child("navigate")).child(div().flex().gap(px(4.)).child(kbd(t, "⏎")).child("run")).child(div().flex_1())
                .when(data.as_ref().is_some_and(|d| d.0.capacitor.is_some()) && !scripts.is_empty(), |d| d.child("Web build script").children(scripts.iter().map(|sname| { let on = web.as_deref() == Some(sname.as_str()); let n2 = sname.clone();
                    div().id(SharedString::from(format!("wb-{sname}"))).px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).when(on, |d| d.bg(t.chip).text_color(t.tx)).child(sname.clone()).on_click(cx.listener(move |w, _, _, cx| { if let Some(p) = w.project_mut() { p.web_build = Some(n2.clone()); } w.persist(); cx.notify(); })) }))))
            .into_any_element()
    }
}

/// Run tasks found in the project (tasks.ts): npm/pnpm/yarn scripts, composer scripts, make targets, cargo, gradle.
pub fn detect_tasks(root: &str) -> Vec<(String, String, String)> {
    let mut v = vec![];
    let rd = |f: &str| std::fs::read_to_string(format!("{root}/{f}")).ok();
    if let Some(pkg) = rd("package.json").and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        let pm = if std::path::Path::new(&format!("{root}/pnpm-lock.yaml")).exists() { "pnpm" } else if std::path::Path::new(&format!("{root}/yarn.lock")).exists() { "yarn" } else if std::path::Path::new(&format!("{root}/bun.lockb")).exists() { "bun" } else { "npm" };
        if let Some(o) = pkg["scripts"].as_object() { for k in o.keys() { v.push((k.clone(), format!("{pm} run {k}"), "Scripts".to_string())); } }
    }
    if let Some(c) = rd("composer.json").and_then(|t| serde_json::from_str::<Value>(&t).ok()) { if let Some(o) = c["scripts"].as_object() { for k in o.keys() { v.push((k.clone(), format!("composer run {k}"), "Composer".into())); } } }
    if std::path::Path::new(&format!("{root}/artisan")).exists() { v.push(("serve".into(), "php artisan serve".into(), "Laravel".into())); v.push(("test".into(), "php artisan test".into(), "Laravel".into())); }
    if let Some(m) = rd("Makefile") { for l in m.lines() { if let Some(t) = l.split(':').next().filter(|t| !t.is_empty() && !t.starts_with(['\t', '.', '#', ' ']) && t.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') && l.contains(':') && !l.contains(":=")) { v.push((t.to_string(), format!("make {t}"), "Make".into())); } } }
    if rd("Cargo.toml").is_some() { for (t, c) in [("build", "cargo build"), ("run", "cargo run"), ("test", "cargo test")] { v.push((t.into(), c.into(), "Cargo".into())); } }
    if std::path::Path::new(&format!("{root}/gradlew")).exists() { for (t, c) in [("build", "./gradlew build"), ("test", "./gradlew test"), ("assembleDebug", "./gradlew assembleDebug")] { v.push((t.into(), c.into(), "Gradle".into())); } }
    v
}

impl Workspace {
    /// Settings → Shortcuts: every action with its keys; Change (press the new keys), Clear, Reset, and Reset all.
    fn shortcuts_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let changed = &self.saved.settings.shortcuts;
        let rec = self.key_rec.clone();
        let b = |id: String, label: &str| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().h(px(24.)).px(px(9.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label.to_string());
        let mut col = div().flex().flex_col()
            .child(div().flex().flex_wrap().items_center().gap(px(10.)).pb(px(8.)).border_b_1().border_color(t.bd)
                .child(div().flex_1().min_w(px(200.)).text_size(px(12.5)).text_color(t.fa).child("Click Change, then press the new keys (⌘, ⌃ or ⌥ with a key, or an F-key). Esc cancels. ⇧⇧ opens Search everywhere."))
                .when(!changed.is_empty(), |d| d.child(b("sc-reset-all".into(), &format!("Reset all ({})", changed.len())).on_click(cx.listener(|w, _, _, cx| w.reset_shortcut(None, cx))))));
        for (i, a) in self.keymap.iter().enumerate() {
            let is_changed = changed.contains_key(a.id);
            let recording = rec.as_deref() == Some(a.id);
            let (id1, id2, id3) = (a.id.to_string(), a.id.to_string(), a.id.to_string());
            col = col.child(div().min_h(px(38.)).flex().flex_wrap().items_center().gap_x(px(10.)).gap_y(px(4.)).py(px(4.)).border_b_1().border_color(t.bd).text_size(px(13.))
                .child(div().flex_1().min_w(px(180.)).flex().items_center().gap(px(6.)).child(a.title).when(is_changed, |d| d.child(div().size(px(6.)).rounded(px(3.)).bg(t.clay))))
                .child(div().relative().child(probe(format!("sc-keys-{i}"))).flex().flex_wrap().gap(px(4.)).items_center()
                    .when(recording, |d| d.child(div().px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).border_1().border_color(t.clay).text_color(t.clay).text_size(px(12.)).child("Press the new keys…")))
                    .when(!recording && a.keys.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.fa).child("none")))
                    .when(!recording, |d| d.children(a.keys.iter().map(|k| kbd(t, crate::core::keymap::label(k))))))
                .child(div().flex().gap(px(4.))
                    .child(b(format!("sc-change-{i}"), if recording { "Cancel" } else { "Change" }).on_click(cx.listener(move |w, _, _, cx| { w.key_rec = if w.key_rec.as_deref() == Some(id1.as_str()) { None } else { Some(id1.clone()) }; cx.notify(); })))
                    .when(!a.keys.is_empty() && !recording, |d| d.child(b(format!("sc-clear-{i}"), "Clear").on_click(cx.listener(move |w, _, _, cx| w.set_shortcut(&id2, None, cx)))))
                    .when(is_changed && !recording, |d| d.child(b(format!("sc-reset-{i}"), "Reset").on_click(cx.listener(move |w, _, _, cx| w.reset_shortcut(Some(&id3), cx)))))));
        }
        col.into_any_element()
    }
}
