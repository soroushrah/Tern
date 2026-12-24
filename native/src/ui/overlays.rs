//! Overlays (Overlays.tsx, Settings.tsx, RunPicker.tsx): Search Everywhere with its tabs (All, Classes, Files,
//! Symbols, Actions, Text, Recent), the project switcher, the commit dialog, settings and the run picker.
#[allow(unused_imports)] use crate::ui::parts::{OVER};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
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
pub const SETTINGS_TABS: [(&str, &str); 13] = [("general", "General"), ("claude", "Claude"), ("editor", "Editor"), ("snippets", "Snippets"), ("keymap", "Shortcuts"), ("lsp", "Languages"), ("files", "Files"),
    ("machines", "My machines"), ("network", "Network"), ("remote", "Sharing"), ("tools", "Installed tools"), ("runtimes", "Runtimes"), ("updates", "Updates")];
/// (0.10.0) The sidebar's groups (a newcomer found one flat list of 13): a heading, then its categories.
pub const SETTINGS_GROUPS: [(&str, &[&str]); 4] = [("", &["general", "claude", "editor", "snippets", "keymap", "lsp", "files"]),
    ("Machines", &["machines", "network", "remote"]), ("Tools", &["tools", "runtimes"]), ("", &["updates"])];
pub(crate) fn ov_max(h: f32) -> gpui_kit::Pixels { px(h).min(OV_MAX.with(|m| m.get())) }

gpui_kit::actions!(tern, [ToggleClaude, ToggleTerm, SearchEverywhere, Switcher, Settings, Commit, NewSession, ChatFind, CloseOverlay, OvUp, OvDown, OvEnter, OvTab, OvShiftTab, FindInFiles, ToggleTree, GotoClass, GotoFile, GotoSymbol]);
pub fn bind_keys(cx: &mut gpui_kit::App) {
    use gpui_kit::KeyBinding as K;
    cx.bind_keys([
        K::new("cmd-f", ChatFind, Some("Pane")), K::new("escape", CloseOverlay, Some("Overlay")), K::new("escape", CloseOverlay, Some("Workspace")),
        K::new("up", OvUp, Some("Overlay > Input")), K::new("down", OvDown, Some("Overlay > Input")), K::new("enter", OvEnter, Some("Overlay > Input")), K::new("tab", OvTab, Some("Overlay > Input")), K::new("shift-tab", OvShiftTab, Some("Overlay > Input")),
        K::new("up", OvUp, Some("Overlay")), K::new("down", OvDown, Some("Overlay")), K::new("enter", OvEnter, Some("Overlay")),
    ]);
    crate::ui::search::bind_keys(cx);
}

/// (`hits`: a fixed list of places put in by Find Usages and the like; `sr`: Search Everywhere's and Find in Files' rows)
/// Pointing at a Switch Project row selects it (as the arrows do).
fn sw_hover(d: gpui_kit::Stateful<gpui_kit::Div>, k: usize, cx: &mut Context<Workspace>) -> gpui_kit::Stateful<gpui_kit::Div> { d.on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { if o.sel != k { o.sel = k; w.redraw(OVER, cx); } } })) }
/// (0.13.0) A row of Switch Project: an open project (its index), a recent one, or Open Folder….
#[derive(Clone)]
pub enum SwRow { Open(usize), Recent(crate::core::recent::RecentProject), OpenFolder }

pub struct Overlay { pub kind: String, pub input: Option<Entity<InputState>>, pub tab: String, pub sel: usize, pub hits: Vec<Value>, pub sr: crate::ui::search::Sr, pub include: bool, pub focus: gpui_kit::FocusHandle, pub fixed: bool, pub scope: Option<String>, pub inputs: std::collections::HashMap<String, Entity<InputState>>, pub _subs: Vec<Subscription> }

impl Workspace {
    pub fn open_overlay(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        // (0.11.1) Settings opens on what was asked for, never on a search left from before
        if kind == "settings" { if let Some((i, _)) = self.set_search.as_ref() { let i = i.clone(); i.update(cx, |s, cx| s.set_value("", window, cx)); } }
        let Some(root) = self.project().map(|p| p.root.clone()).or_else(|| (kind == "settings" || kind == "switcher" || kind == "remote" || kind == "dbconn" || kind == "dkserver" || kind == "webbm").then(String::new)) else { return };
        let (kind, tab) = match kind { "classes" | "files" | "symbols" | "text" | "actions" | "recent" => ("search", kind), k => (k, "all") };
        // (what had the keyboard: Find Action's Edit commands go there)
        if kind == "search" { self.focus_before = window.focused(cx); }
        if kind == "run" { self.task_gone = None; self.load_run_info(cx); }
        // (0.13.0) Switch Project lists Recent too: folders gone are looked for (in the background)
        if kind == "switcher" { self.recent_check_gone(cx); }
        // Settings → Shortcuts looks at the editors on this Mac again when it opens
        if kind == "settings" { self.keys.sc_found = None; }
        let input = if ["search", "commit", "gotoline", "rename", "run", "structure", "pkgadd", "pkgremove", "switcher"].contains(&kind) { Some(cx.new(|cx| InputState::new(window, cx).placeholder(match kind { "commit" => "Commit message", "pkgadd" => "axios, or axios@1.7", "pkgremove" => "Package name to remove", "structure" => "Type to filter: a class, a function…", "gotoline" => "Line[:column]", "rename" => "New name", "run" => "Run a task or a command…", "switcher" => "Type to filter open and recent projects", _ => "Type to search files, classes, symbols, actions…" }))) } else { None };
        // the name from the open editor (unsaved edits included; positions in UTF-16 like the server's)
        if kind == "rename" { if let (Some(i), Some((path, line, ch))) = (input.as_ref(), self.rename_at.clone()) { let word = self.rename_word(&path, line, ch, cx); i.update(cx, |st, cx| { st.set_value(word, window, cx); }); } }
        let mut subs = vec![];
        if let Some(i) = &input {
            i.update(cx, |s, cx| s.focus(window, cx));
            subs.push(cx.subscribe(i, |w: &mut Workspace, _, ev: &InputEvent, cx| { if let InputEvent::Change = ev { if let Some(o) = w.overlay.as_mut() { o.sel = 0; } w.search_changed(cx); w.redraw(OVER, cx); } }));
        }
        let focus = cx.focus_handle(); if input.is_none() { window.focus(&focus, cx); }
        let _ = &root;
        self.overlay = Some(Overlay { kind: kind.to_string(), input, tab: tab.to_string(), sel: if kind == "switcher" { self.saved.projects.iter().position(|p| Some(&p.id) == self.saved.active_id.as_ref()).unwrap_or(0) } else { 0 }, hits: vec![], sr: Default::default(), include: false, focus, fixed: false, scope: None, inputs: Default::default(), _subs: subs });
        if kind == "search" { self.search_start(cx); }
        // (0.11.0) Commit: its files, read where the project is
        if kind == "commit" { self.commit_files = None; self.commit_amend = false; if let Some(root) = self.project().map(|p| p.root.clone()) {
            cx.spawn(async move |w, cx| { let r = cx.background_executor().spawn(async move { crate::core::files::commit_plan(&root) }).await; let _ = w.update(cx, |w, cx| { match r { Ok(v) => w.commit_files = Some(v), Err(e) => { w.commit_files = Some(vec![]); w.flash(&e.chars().take(120).collect::<String>(), cx); } } cx.notify(); }); }).detach(); } }
        cx.notify();
    }
    pub(crate) fn ov_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.overlay.as_ref().map(|o| o.kind.clone()) else { return };
        if kind == "run" { if let Some(o) = self.overlay.as_mut() { let _ = o; } }
        let n = match kind.as_str() { "search" => self.search_len(), "switcher" => self.switcher_rows(cx).len(), "run" => self.run_tasks_shown(cx).len(), "structure" | "problems" | "callhier" => self.lang_overlay_len(&kind, cx), "pkgadd" => self.pkg_results_len(), _ => 0 };
        match key {
            "up" => { if let Some(o) = self.overlay.as_mut() { o.sel = o.sel.saturating_sub(1); } self.search_moved(); }
            "down" => { if let Some(o) = self.overlay.as_mut() { o.sel = (o.sel + 1).min(n.saturating_sub(1)); } self.search_moved(); }
            "tab" | "shifttab" if kind == "runtask" => self.task_form_tab(window, cx),
            // from the row to its pencil
            "tab" if kind == "run" => { let sel = self.overlay.as_ref().map(|o| o.sel).unwrap_or(0); if let Some(t) = self.run_tasks_shown(cx).get(sel).filter(|t| t.own()) { let n = t.title.clone(); self.task_form_open(Some(n), window, cx); } }
            "tab" | "shifttab" if kind == "search" => self.search_tab(key == "tab", window, cx),
            "enter" => match kind.as_str() {
                "search" => self.search_enter(window, cx),
                // (0.14.0) the database type picker: the first match
                "dbconn" if self.db.dlg.as_ref().is_some_and(|d| d.picking) => { let q = self.db.dlg.as_ref().map(|d| d.pick_q.read(cx).value().to_string()).unwrap_or_default(); if let Some(f) = crate::core::db::config::flavors_matching(&q).first() { self.db_pick_type(f.id, window, cx); } }
                "switcher" => { let sel = self.overlay.as_ref().map(|o| o.sel).unwrap_or(0); self.switch_pick(sel, window, cx); }
                "commit" => self.do_commit(cx),
                "gotoline" => { let v = self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()).unwrap_or_default(); self.overlay = None;
                    let mut it = v.split(':'); let line: usize = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0); let col: usize = it.next().and_then(|x| x.trim().parse().ok()).unwrap_or(1);
                    if line > 0 { self.nav_record(cx); if let Some(p) = self.project().and_then(|p| p.active.clone()) { if let Some(d) = self.editors.docs.get(&p) { let st = d.state.clone(); st.update(cx, |s, cx| s.set_cursor_position(gpui_component::input::Position { line: (line - 1) as u32, character: (col.max(1) - 1) as u32 }, window, cx)); } } } }
                "structure" | "problems" | "callhier" => self.lang_overlay_enter(&kind, window, cx),
                "pkgadd" | "pkgremove" => self.pkg_dialog_enter(window, cx),
                "runtask" => self.task_form_save(window, cx),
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
        let Some(id) = self.saved.projects.get(i).map(|p| p.id.clone()) else { return };
        self.switch_project(&id); cx.notify();
    }
    /// (0.13.0) Switch Project's rows, filtered by what is typed: the open projects, then Recent (not open), then
    /// Open Folder….
    pub fn switcher_rows(&self, cx: &App) -> Vec<SwRow> {
        let q = self.overlay.as_ref().filter(|o| o.kind == "switcher").and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().trim().to_lowercase()).unwrap_or_default();
        let hit = |hay: String| q.split_whitespace().all(|w| hay.to_lowercase().contains(w));
        let mut v: Vec<SwRow> = self.saved.projects.iter().enumerate().filter(|(_, p)| hit(format!("{} {}", p.name, self.root_words(&p.root)))).map(|(i, _)| SwRow::Open(i)).collect();
        let open: Vec<String> = self.saved.projects.iter().map(|p| p.root.clone()).collect();
        v.extend(crate::core::recent::not_open(&self.saved.recent, &open).into_iter().filter(|r| crate::core::recent::matches(r, &crate::core::recent::machine_of(&r.root).map(|id| self.machine_label(&id)).unwrap_or_default(), &q)).map(|r| SwRow::Recent(r.clone())));
        v.push(SwRow::OpenFolder);
        v
    }
    fn switch_pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.switcher_rows(cx).get(i).cloned() {
            Some(SwRow::Open(n)) => self.switch_to(n, cx),
            Some(SwRow::Recent(r)) => self.open_project_asking(&r.root, cx),
            Some(SwRow::OpenFolder) => { self.overlay = None; self.open_folder(window, cx); }
            None => {}
        }
    }
    fn do_commit(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let msg = self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default();
        if msg.is_empty() { return }
        // (0.11.0) only the ticked files (new ones added first), or the last commit changed (Amend)
        // a rename goes whole: its old path with it
        let files: Vec<String> = self.commit_files.as_ref().map(|v| v.iter().filter(|f| f.ticked).flat_map(|f| std::iter::once(f.path.clone()).chain((!f.orig.is_empty()).then(|| f.orig.clone()))).collect()).unwrap_or_default();
        if files.is_empty() && !self.commit_amend { self.flash("Tick at least one file", cx); return }
        let r = crate::core::files::commit_files(&root, &msg, &files, self.commit_amend);
        match r { Ok(_) => { self.overlay = None; self.refresh_git(); self.review_nonce += 1; self.flash("Committed", cx); } Err(e) => self.flash(&e.chars().take(120).collect::<String>(), cx) }
    }
    /// The cursor to a line (1-based) of an open file; a file of another machine on its way: there when it comes.
    pub fn goto_line(&mut self, path: &str, line: usize, window: &mut Window, cx: &mut Context<Self>) { self.jump_in(path, crate::ui::lspui::Jump::At(line, 0), window, cx) }

    pub fn overlay_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // a popup always fits the window (small laptop windows, the 1.1 zoom): below the top gap, with a margin at the bottom
        let vh = window.viewport_size().height;
        let top = px(90.).min(vh * 0.1);
        OV_MAX.with(|m| m.set(vh - top - gpui_kit::px(24.)));
        OV_TOP.with(|m| m.set(top));
        let o = self.overlay.as_ref()?; let kind = o.kind.clone(); let focus = o.focus.clone();
        let modal = |w: f32| div().w(px(w)).max_h(gpui_kit::relative(0.78)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden();
        let inner: AnyElement = match kind.as_str() {
            "search" => self.search_view(t, window, cx),
            "switcher" => {
                let sel = o.sel; let active = self.saved.active_id.clone(); let inp = o.input.clone();
                let filtering = inp.as_ref().is_some_and(|i| !i.read(cx).value().trim().is_empty());
                let all = self.switcher_rows(cx); let n_open = all.iter().filter(|r| matches!(r, SwRow::Open(_))).count();
                // (its place, the row), the name over the recent ones (None), and what is said when nothing matches
                let none = filtering && all.len() == 1; let mut at = 0; let mut said_recent = false;
                let mut rows: Vec<(usize, Option<SwRow>)> = vec![];
                for (k, row) in all.into_iter().enumerate() {
                    if matches!(row, SwRow::Recent(_)) && !said_recent { said_recent = true; rows.push((k, None)); }
                    if k == sel { at = rows.len(); }
                    rows.push((k, Some(row)));
                }
                let (tt, n) = (*t, rows.len());
                let list = long_rows("sw-list", rows, 60., move |w, r, (k, row), _, cx| {
                    let (t, k): (&Theme, usize) = (&tt, *k); let box_ = div().w_full().pb(px(2.));
                    match row {
                        None => box_.child(div().px(px(14.)).pt(px(10.)).pb(px(4.)).flex().items_center().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(div().flex_1().child("RECENT"))
                            .child(div().id("sw-clear").relative().child(probe("sw-clear")).cursor_pointer().text_color(t.fa).hover(|s| s.text_color(t.tx)).child("Clear Recent").on_click(cx.listener(|w, _, _, cx| w.recent_clear(cx))))),
                        Some(SwRow::Open(i)) => { let i = *i; let Some(p) = w.saved.projects.get(i) else { return div().into_any_element() }; let working = p.sessions.iter().filter(|s| s.convo.status == crate::core::session::Status::Working).count();
                            box_.child(sw_hover(div().id(SharedString::from(format!("sw-{i}"))).relative().child(probe(format!("sw-{i}"))).cursor_pointer().h(px(58.)).flex().items_center().gap(px(12.)).px(px(14.)).rounded(px(10.)).when(k == sel, |d| d.bg(t.sel))
                                .child(div().size(px(10.)).flex_none().rounded(px(5.)).bg(crate::ui::shell::hex(&p.color)))
                                .child(div().flex_1().min_w_0().flex().flex_col().child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::MEDIUM).child(p.name.clone())).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.5)).text_color(t.mu).child(w.root_words(&p.root))))
                                .child(if working > 0 { div().flex().items_center().gap(px(6.)).text_color(t.clay).text_size(px(12.5)).child(pulse(t.clay)).child("Claude working").into_any_element() } else if Some(&p.id) == active.as_ref() { div().text_color(t.green).text_size(px(12.5)).child("Active").into_any_element() } else { div().flex().items_center().gap(px(5.)).text_color(t.fa).text_size(px(12.5)).child(icon("moon", 13., t.fa)).child("Sleeping").into_any_element() })
                                .when(i < 9 && !filtering, |d| d.child(kbd(t, format!("{}", i + 1))))
                                .on_click(cx.listener(move |w, _, _, cx| w.switch_to(i, cx))), k, cx)) }
                        Some(SwRow::Recent(r)) => box_.child(sw_hover(w.recent_row(t, &format!("swr-{}", k - n_open), r, k == sel, false, cx), k, cx)),
                        Some(SwRow::OpenFolder) => box_.child(sw_hover(div().id("sw-open").relative().child(probe("sw-open")).cursor_pointer().h(px(48.)).flex().items_center().gap(px(12.)).px(px(14.)).rounded(px(10.)).when(k == sel, |d| d.bg(t.sel)).child(icon("plus", 16., t.mu)).child("Open Folder…").on_click(cx.listener(move |w, _, window, cx| w.switch_pick(k, window, cx))), k, cx))
                            .when(none && r + 1 == n, |d| d.child(div().px(px(14.)).py(px(8.)).text_color(t.fa).text_size(px(13.)).child("No project matches"))),
                    }.into_any_element()
                }, window, cx).selected(at, window).w_full().p(px(8.));
                modal(640.).child(div().h(px(52.)).flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Switch Project")).child(kbd(t, "esc")))
                    .when_some(inp, |d, i| d.child(div().px(px(12.)).pt(px(10.)).child(Input::new(&i))))
                    .child(list)
                    .into_any_element()
            }
            "commit" => {
                let inp = o.input.clone().unwrap();
                let files = &self.commit_files;
                let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
                let n = files.as_ref().map(|v| v.iter().filter(|f| f.ticked).count()).unwrap_or(0);
                let amend = self.commit_amend;
                let tick = |t: &Theme, on: bool| div().size(px(15.)).flex_none().rounded(px(4.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay).child(icon("check", 11., t.on_clay)));
                let mut list = div().max_h(px(260.)).flex().flex_col();
                match files {
                    None => list = list.child(div().py(px(6.)).text_color(t.mu).child("Reading the changes…")),
                    Some(v) if v.is_empty() => list = list.child(div().py(px(6.)).text_color(t.mu).child("Nothing changed")),
                    Some(v) => { let (n, tt) = (v.len(), *t); list = list.child(long_column("cm-list", n, 28., cx.processor(move |w: &mut Workspace, i: usize, _window, cx| {
                        let t = &tt; let Some(f) = w.commit_files.as_ref().and_then(|v| v.get(i)) else { return div().into_any_element() };
                        let rel = f.path.strip_prefix(&format!("{}/", root.trim_end_matches('/'))).unwrap_or(&f.path).to_string();
                        // (0.15.0) a folder of new files Tern lists as one row (a dependency folder, or past the limit): ticked, it all goes
                        let word = match f.code.as_str() { "?" if f.path.ends_with('/') => "new folder", "?" => "new", "A" => "added", "D" => "deleted", "R" => "renamed", _ => "" };
                        div().id(SharedString::from(format!("cm-f-{i}"))).relative().child(probe(format!("cm-f-{i}"))).cursor_pointer().w_full().h(px(28.)).flex().items_center().gap(px(8.)).px(px(4.)).rounded(px(6.)).hover(|s| s.bg(t.hover))
                            .child(tick(t, f.ticked)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).child(rel))
                            .when(!word.is_empty(), |d| d.child(div().text_size(px(11.5)).text_color(t.fa).child(word)))
                            .when(!f.by.is_empty(), |d| d.child(div().text_size(px(11.5)).text_color(t.amber).child(f.by.clone())))
                            .on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.commit_files.as_mut().and_then(|v| v.get_mut(i)) { x.ticked = !x.ticked; } w.redraw(OVER, cx); })).into_any_element()
                    }), window, cx).w_full()); }
                }
                modal(560.).child(div().h(px(52.)).flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).font_weight(FontWeight::SEMIBOLD).child("Commit"))
                    .child(div().p(px(16.)).flex().flex_col().gap(px(12.)).child(list).child(Input::new(&inp))
                        .child(div().flex().items_center().gap(px(8.))
                            .child(div().id("cm-amend").relative().child(probe("cm-amend")).cursor_pointer().flex().items_center().gap(px(6.)).text_size(px(13.)).child(tick(t, amend)).child("Amend")
                                .on_click(cx.listener(|w, _, _, cx| { w.commit_amend = !w.commit_amend; w.redraw(OVER, cx); })))
                            .child(div().flex_1())
                            .child(ghost(t).id("cm-cancel").child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.overlay = None; cx.notify(); })))
                            .child(primary(t).id("cm-go").relative().child(probe("cm-go")).flex().items_center().child(if amend && n == 0 { "Amend".to_string() } else { format!("Commit {n} file{}", if n == 1 { "" } else { "s" }) }).on_click(cx.listener(|w, _, _, cx| w.do_commit(cx))))))
                    .into_any_element()
            }
            "run" => self.run_picker_view(t, window, cx),
            "runtask" => self.task_form_view(t, cx),
            "pkgadd" | "pkgremove" => self.pkg_dialog_view(t, cx),
            "settings" => self.settings_view(t, window, cx),
            "remote" => self.remote_view(t, window, cx),
            "dbconn" => self.db_dialog_view(t, window, cx),
            "dkserver" => self.dk_dialog_view(t, cx),
            "webbm" => self.web_dialog_view(t, cx),
            "structure" | "problems" | "lsphelpers" | "callhier" => self.lang_overlay_view(&kind, t, window, cx),
            "gotoline" | "rename" => { let inp = o.input.clone().unwrap(); let title = if kind == "gotoline" { "Go to Line" } else { "Rename" };
                modal(420.).child(div().h(px(48.)).flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().p(px(16.)).flex().flex_col().gap(px(10.)).child(Input::new(&inp)).child(div().text_size(px(12.5)).text_color(t.fa).child(if kind == "gotoline" { "Enter to go · Esc to close" } else { "Enter renames it everywhere (language server) · Esc to close" }))
                        // Cancel and OK (Esc and Enter as well): by a tap too
                        .child(div().flex().justify_end().gap(px(8.)).child(ghost(t).id("ov-cancel").relative().child(probe("ov-cancel")).child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.overlay = None; cx.notify(); })))
                            .child(primary(t).id("ov-ok").relative().child(probe("ov-ok")).child(if kind == "gotoline" { "Go" } else { "Rename" }).on_click(cx.listener(|w, _, window, cx| w.ov_key("enter", window, cx)))))).into_any_element() }
            _ => return None,
        };
        let _ = window;
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().justify_center().pt(OV_TOP.with(|m| m.get())).key_context("Overlay").track_focus(&focus)
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, cx| { w.overlay = None; cx.notify(); }))
            .on_action(cx.listener(|w, _: &OvUp, window, cx| w.ov_key("up", window, cx))).on_action(cx.listener(|w, _: &OvDown, window, cx| w.ov_key("down", window, cx)))
            .on_action(cx.listener(|w, _: &OvEnter, window, cx| w.ov_key("enter", window, cx))).on_action(cx.listener(|w, _: &OvTab, window, cx| w.ov_key("tab", window, cx))).on_action(cx.listener(|w, _: &OvShiftTab, window, cx| w.ov_key("shifttab", window, cx)))
            .on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, _, cx| { if w.overlay.as_ref().is_some_and(|o| o.kind == "switcher" && o.input.as_ref().is_none_or(|i| i.read(cx).value().is_empty())) { if let Ok(n) = e.keystroke.key.parse::<usize>() { if n >= 1 && n <= w.saved.projects.len().min(9) { w.switch_to(n - 1, cx); } } } }))
            .child(div().on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(inner)).into_any_element())
    }

    /// A text field of the settings window; Enter or leaving it saves.
    pub(crate) fn setting_input(&mut self, key: &str, ph: &str, init: String, save: fn(&mut Workspace, String), window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(i) = self.overlay.as_ref().and_then(|o| o.inputs.get(key)) { return i.clone() }
        let ph = ph.to_string(); let inp = cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder(ph); s.set_value(init, window, cx); s });
        let sub = cx.subscribe(&inp, move |w: &mut Workspace, st, ev: &InputEvent, cx| { if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) { let v = st.read(cx).value().trim().to_string(); save(w, v); w.persist(); w.run_info.clear(); cx.notify(); } });
        if let Some(o) = self.overlay.as_mut() { o.inputs.insert(key.into(), inp.clone()); o._subs.push(sub); }
        inp
    }
    fn settings_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let st = self.saved.settings.clone();
        let sec = self.overlay.as_ref().map(|o| o.tab.clone()).filter(|t| SETTINGS_TABS.iter().any(|x| x.0 == t)).unwrap_or("general".into());
        // (0.11.1) the search box (made once; typing redraws), and what it finds
        if self.set_search.is_none() { let i = cx.new(|cx| InputState::new(window, cx).placeholder("Search")); let sub = cx.subscribe(&i, |w: &mut Workspace, _, ev: &InputEvent, cx| { if let InputEvent::Change = ev { w.redraw(OVER, cx); } }); self.set_search = Some((i, sub)); }
        let search = self.set_search.as_ref().map(|x| x.0.clone()).unwrap();
        let query = search.read(cx).value().to_string();
        let searching = !query.trim().is_empty();
        let found = if searching { crate::core::manual::settings_find(&crate::core::manual::settings_index(&SETTINGS_TABS), &query) } else { vec![] };
        // while searching no section shows (only what was found)
        let sec = if searching { String::new() } else { sec };
        let jdk = self.setting_input("jdk", "auto-detected", st.java_home.clone(), |w, v| w.saved.settings.java_home = v, window, cx);
        let sdk = self.setting_input("sdk", "auto-detected", st.android_home.clone(), |w, v| w.saved.settings.android_home = v, window, cx);
        // (0.8.5) Settings → Runtimes: the project's runtimes (ui/pkgui.rs), then what all projects of this Mac use
        let rt_rows = (sec == "runtimes").then(|| self.runtimes_view(t, window, cx)).unwrap_or_default();
        // (0.9.8) Settings → Tools (ui/toolsui.rs)
        let tool_rows = (sec == "tools").then(|| self.tools_view(t, window, cx)).unwrap_or_default();
        // (0.9.9) Settings → Network (ui/netui.rs) and Settings → Claude → Account (ui/acctui.rs)
        let net_rows = (sec == "network").then(|| self.net_settings(t, cx)).unwrap_or_default();
        let mode_dd = (sec == "claude").then(|| { use crate::ui::dropdown::item;
            let cur = Some(self.saved.settings.claude_mode.clone()).map(|m| if m == "default" { "manual".to_string() } else { m }).unwrap_or_default();
            self.dropdown(t, "startmode", &cur, vec![item("", "Default"), item("manual", "Ask"), item("acceptEdits", "Auto-edit"), item("auto", "Auto"), item("plan", "Plan")], "Default", cx, |w, v, cx| { w.saved.settings.claude_mode = v; w.persist(); cx.notify(); }) });
        let claude_rows = if sec == "claude" { self.claude_rows(t, cx) } else { vec![] };
        let acct_rows = (sec == "claude").then(|| self.account_settings(t, window, cx)).unwrap_or_default();
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        // a project on another Mac: its servers are looked for there when a file opens (not here)
        let remote_root = crate::core::remote::is_remote(&root);
        // Settings → Language servers: every helper Tern knows, looked for where the project is (ui/langui.rs)
        let helpers = (sec == "lsp").then(|| self.lsp_settings_rows(t, cx));
        // (0.9.1) Settings → Snippets: your own, per language (ui/snippetsui.rs)
        let snips = (sec == "snippets").then(|| self.snippets_settings(t, "Snippets", window, cx));
        // (0.9.1) Settings → Files: where downloads go (ui/downloads.rs)
        let dl_dir = (sec == "files").then(|| self.download_dir_ctl(t, cx));
        macro_rules! seg { ($id:expr, $opts:expr, $cur:expr, $set:expr) => {{
            let cur = $cur; let mut d = div().flex().flex_wrap().items_center().p(px(2.)).rounded(px(9.)).bg(t.island2);
            for (v, l) in $opts { let on = cur == v; let v2 = v.clone(); d = d.child(div().id(SharedString::from(format!("{}-{}", $id, l))).relative().child(probe(format!("seg-{}-{}", $id, l))).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(l)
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
                .child(div().w(px(176.)).flex_none().border_r_1().border_color(t.bd).p(px(8.)).flex().flex_col().gap(px(2.))
                    // (0.11.1) a search of every option, as macOS System Settings has
                    .child(div().relative().child(probe("set-search")).pb(px(6.)).child(Input::new(&search).small()))
                    .children(SETTINGS_GROUPS.iter().flat_map(|(group, ids)| {
                    let head = (!group.is_empty()).then(|| div().mt(px(10.)).px(px(10.)).pb(px(2.)).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(group.to_uppercase()).into_any_element());
                    head.into_iter().chain(ids.iter().filter_map(|id| SETTINGS_TABS.iter().find(|x| x.0 == *id)).map(|(id, title)| { let on = sec == *id; let id2 = id.to_string();
                    div().id(SharedString::from(format!("set-tab-{id}"))).relative().child(probe(format!("set-tab-{id}"))).cursor_pointer().h(px(30.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(13.5))
                        .when(on, |d| d.bg(t.sel).text_color(t.tx).font_weight(FontWeight::MEDIUM)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover)))
                        .child(title.to_string()).on_click(cx.listener(move |w, _, window, cx| { if id2 == "keymap" { w.keys.sc_found = None; } if let Some(o) = w.overlay.as_mut() { o.tab = id2.clone(); } if let Some((i, _)) = w.set_search.as_ref() { let i = i.clone(); i.update(cx, |s, cx| s.set_value("", window, cx)); } w.redraw(OVER, cx); })).into_any_element() })).collect::<Vec<_>>() })))
            .child(div().id("set-body").relative().child(probe("set-body")).flex_1().min_w_0().min_h_0().flex().flex_col()
                // (the snippets are a long list, which scrolls itself)
                .when(snips.is_none(), |d| d.overflow_y_scroll().overflow_x_hidden().px(px(24.)).pb(px(22.)).pt(px(14.)))
                // (0.11.1) a search typed: the options found, each opening its section (the sections are not shown meanwhile)
                .when(searching, |d| d.child(div().relative().child(probe("set-found")).flex().flex_col().gap(px(2.))
                    .child(div().mb(px(6.)).text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(if found.is_empty() { format!("Nothing for \"{}\"", query.trim()) } else { format!("{} found", found.len()) }))
                    .children(found.iter().enumerate().map(|(i, (label, sid, words))| { let (sid2, title) = (sid.clone(), SETTINGS_TABS.iter().find(|x| x.0 == sid).map(|x| x.1).unwrap_or(""));
                        div().id(SharedString::from(format!("set-hit-{i}"))).relative().child(probe(format!("set-hit-{i}"))).cursor_pointer().px(px(10.)).py(px(7.)).rounded(px(8.)).hover(|s| s.bg(t.hover)).flex().flex_col().gap(px(2.))
                            .child(div().flex().gap(px(8.)).child(div().text_size(px(13.5)).text_color(t.tx).child(label.clone())).child(div().text_size(px(12.)).text_color(t.fa).child(title.to_string())))
                            .when(!words.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(words.clone())))
                            .on_click(cx.listener(move |w, _, window, cx| { if let Some(o) = w.overlay.as_mut() { o.tab = sid2.clone(); } if let Some((i, _)) = w.set_search.as_ref() { let i = i.clone(); i.update(cx, |s, cx| s.set_value("", window, cx)); } w.redraw(OVER, cx); })) }))))
                .when(snips.is_none(), |d| d.child(div().mb(px(4.)).text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(SETTINGS_TABS.iter().find(|x| x.0 == sec).map(|x| x.1).unwrap_or(""))))
                .when_some(snips, |d, x| d.child(div().flex_1().min_h_0().child(x)))
                .when(sec == "general", |d| d.child(row("Theme", "", seg!("theme", [("system".to_string(), "System"), ("dark".to_string(), "Dark"), ("light".to_string(), "Light")], st.theme.clone(), |w: &mut Workspace, v: String| { w.saved.settings.theme = v; let th = w.theme(); let _ = th; w.retheme = true; }).into_any_element())))
                .when(sec == "general", |d| d.child(row("Auto-save", "Saves as you type", seg!("autosave", onoff, st.auto_save, |w: &mut Workspace, v: bool| w.saved.settings.auto_save = v).into_any_element())))
                // (0.12.0) off, a tab dragged out of its bar stays in it
                .when(sec == "general", |d| d.child(row("Drag tabs out to new windows", "", seg!("dragout", onoff, st.drag_out, |w: &mut Workspace, v: bool| w.saved.settings.drag_out = v).into_any_element())))
                // (0.13.0) "Open project in": asked, or always this window / a new window
                .when(sec == "general", |d| d.child(row("Open projects in", "", seg!("openin", [(String::new(), "Ask"), (crate::ui::recentui::OPEN_IN[0].1.to_string(), crate::ui::recentui::OPEN_IN[0].3), (crate::ui::recentui::OPEN_IN[1].1.to_string(), crate::ui::recentui::OPEN_IN[1].3)], st.open_in.clone(), |w: &mut Workspace, v: String| w.saved.settings.open_in = v).into_any_element())))
                .when(sec == "general", |d| d.child(row("Open links in", "", seg!("openlinks", [(String::new(), "Browser"), ("tern".to_string(), "Tern")], st.open_links.clone(), |w: &mut Workspace, v: String| w.saved.settings.open_links = v).into_any_element())))
                .when(sec == "general", |d| d.child(row("Copy on select", "Claude chat & terminal, like the Claude Code CLI", seg!("cos", onoff, st.copy_on_select, |w: &mut Workspace, v: bool| w.saved.settings.copy_on_select = v).into_any_element())))
                .when(sec == "general", |d| d.child(row("Editor font size", "", seg!("fs", [(12.0f32, "12"), (13., "13"), (14., "14"), (15., "15"), (16., "16"), (18., "18")], st.font_size, |w: &mut Workspace, v: f32| w.saved.settings.font_size = v).into_any_element())))
                .when(sec == "editor", |d| d.child(row("Skip files listed in .gitignore", "In search, Go to File and the chat's @ list", seg!("sgi", onoff, st.search_skip_gitignored, |w: &mut Workspace, v: bool| { w.saved.settings.search_skip_gitignored = v; w.search_settings_changed(); }).into_any_element())))
                // (0.15.0) "Git status limit": past it, git's changes show as folders and the tree says so once
                .when(sec == "editor", |d| d.child(row("Git status limit", "Changes listed; past it, folders", seg!("gitlim", [(1000u32, "1,000"), (10000, "10,000"), (50000, "50,000"), (200000, "200,000")], if st.git_status_limit == 0 { crate::core::gitstat::DEFAULT_LIMIT as u32 } else { st.git_status_limit }, |w: &mut Workspace, v: u32| { w.saved.settings.git_status_limit = v; crate::core::gitstat::set_limit(v as usize); w.refresh_git(); }).into_any_element())))
                .when(sec == "editor", |d| d.child(row("Always select opened file", "The file tree follows the open file", seg!("treefollow", onoff, st.tree_follow, |w: &mut Workspace, v: bool| { w.saved.settings.tree_follow = v; w.tree.revealed = None; }).into_any_element())))
                .when(sec == "editor", |d| d.child(row("Reformat on save", "On ⌘S, with the project's formatter (Prettier, Pint, ruff, rustfmt…)", seg!("fos", onoff, st.format_on_save, |w: &mut Workspace, v: bool| w.saved.settings.format_on_save = v).into_any_element())))
                .when(sec == "editor", |d| d.child(row("Organize imports on save", "On ⌘S", seg!("ois", onoff, st.organize_imports_on_save, |w: &mut Workspace, v: bool| w.saved.settings.organize_imports_on_save = v).into_any_element())))
                .when(sec == "editor", |d| d.child(row("Rust: check with Clippy", "Slower on big crates", seg!("clippy", onoff, st.rust_clippy, |w: &mut Workspace, v: bool| { w.saved.settings.rust_clippy = v; w.engine_setting_changed("rs"); }).into_any_element())))
                .when(sec == "editor", |d| d.child(row("Inlay hints", "Parameter names and types in the code", seg!("inlay", onoff, st.inlay_hints, |w: &mut Workspace, v: bool| { w.saved.settings.inlay_hints = v; w.lang.hints_changed = true; }).into_any_element())))
                .when_some(dl_dir, |d, c| d.child(row("Downloads go to", "For files from another machine", c)))
                .when(sec == "files", |d| d.child(row("Ask where to save each download", "", seg!("dlask", onoff, st.download_ask, |w: &mut Workspace, v: bool| w.saved.settings.download_ask = v).into_any_element())))
                .children(rt_rows)
                .children(tool_rows)
                .children(net_rows)
                .when(sec == "runtimes", |d| d.child(h3("All projects")))
                .when(sec == "runtimes", |d| d.child(row("Build memory", "Gradle and Xcode. Auto: low-memory under 12 GB", seg!("bmode", [("auto".to_string(), "Auto"), ("low".to_string(), "Low RAM"), ("fast".to_string(), "Fast")], st.build_mode.clone(), |w: &mut Workspace, v: String| w.saved.settings.build_mode = v).into_any_element())))
                .when(sec == "runtimes", |d| d.child(row("Parallel builds", "Android and iOS together. Off: one at a time", seg!("pbuild", [("auto".to_string(), "Auto"), ("on".to_string(), "On"), ("off".to_string(), "Off")], st.parallel_builds.clone(), |w: &mut Workspace, v: String| w.saved.settings.parallel_builds = v).into_any_element())))
                .when(sec == "runtimes", |d| d.child(row("JDK path", "Empty: found by itself", div().w(px(300.)).max_w_full().child(Input::new(&jdk).small()).into_any_element())))
                .when(sec == "runtimes", |d| d.child(row("Android SDK path", "Empty: found by itself", div().w(px(300.)).max_w_full().child(Input::new(&sdk).small()).into_any_element())))
                .when(sec == "general", |d| d.child(row("Terminal font size", "", seg!("termfont", [(11u32, "11"), (12, "12"), (13, "13"), (14, "14"), (15, "15"), (16, "16"), (18, "18")], if st.term_font == 0 { 13 } else { st.term_font }, |w: &mut Workspace, v: u32| { w.saved.settings.term_font = v; crate::ui::termsurface::set_font_size(v); w.retheme = true; }).into_any_element())))
                .when(sec == "general", |d| d.child(row("Terminal scrollback", "lines kept, for new terminals", seg!("termback", [(1000u32, "1,000"), (5000, "5,000"), (10000, "10,000"), (50000, "50,000")], if st.term_scrollback == 0 { 1000 } else { st.term_scrollback }, |w: &mut Workspace, v: u32| { w.saved.settings.term_scrollback = v; crate::core::termtext::set_scrollback(v as usize); }).into_any_element())))
                .when(sec == "general", |d| d.child(row("Interface size", "scales the whole IDE", seg!("zoom", [(0.95f32, "Small"), (1.1, "Comfortable"), (1.25, "Large"), (1.4, "Extra large")], st.ui_zoom, |w: &mut Workspace, v: f32| { w.saved.settings.ui_zoom = v; w.retheme = true; }).into_any_element())))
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
                .children(claude_rows)
                .children(acct_rows)
                .when(sec == "claude", |d| d.child(div().pt(px(14.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Sessions")))
                .when(sec == "claude", |d| d.child(row("Default permission mode for new sessions", "Default: the last one you picked, else Claude Code's settings", mode_dd.unwrap_or_else(|| div().into_any_element()))))
                .when(sec == "claude", |d| d.child(row("Model", "for new sessions", seg!("model", [("".to_string(), "Default"), ("opus".to_string(), "Opus"), ("sonnet".to_string(), "Sonnet"), ("haiku".to_string(), "Haiku")], st.model.clone(), |w: &mut Workspace, v: String| w.saved.settings.model = v).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Effort", "how hard Claude thinks", seg!("effort", [("".to_string(), "Default"), ("low".to_string(), "Low"), ("medium".to_string(), "Medium"), ("high".to_string(), "High"), ("max".to_string(), "Max")], st.effort.clone(), |w: &mut Workspace, v: String| w.saved.settings.effort = v).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Show thinking live", "Open while it streams", seg!("think", onoff, st.show_thinking, |w: &mut Workspace, v: bool| w.saved.settings.show_thinking = v).into_any_element())))
                // (0.10.0) a closed tool call: its head and a short preview of what it gave back, or its head alone
                .when(sec == "claude", |d| d.child(row("Tool calls", "", seg!("toolview", [(false, "Preview"), (true, "One line")], st.tool_one_line, |w: &mut Workspace, v: bool| { w.saved.settings.tool_one_line = v; w.chat.dirty = true; }).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Suggest next prompts", "Grey text after each reply; Tab uses it", seg!("sug", onoff, st.suggest_prompts, |w: &mut Workspace, v: bool| w.saved.settings.suggest_prompts = v).into_any_element())))
                .when(sec == "claude", |d| d.child(row("Vim keys in the message box", "", seg!("vim", onoff, st.vim_input, |w: &mut Workspace, v: bool| w.saved.settings.vim_input = v).into_any_element())))
                .when(sec == "general", |d| d.child(row("Keep awake", "While Tern is open (☕ in the status bar)", seg!("awake", [("off".to_string(), "Off"), ("on".to_string(), "On"), ("system".to_string(), "On, screen may sleep")], st.keep_awake.clone(), |w: &mut Workspace, v: String| { w.saved.settings.keep_awake = v; w.apply_awake(); }).into_any_element())))
                .when(sec == "general", |d| d.child(row("Run tasks in the background", "Tasks and automations go on when Tern is closed", seg!("engine", [(false, "On"), (true, "Off")], st.engine_off, |w: &mut Workspace, v: bool| { w.saved.settings.engine_off = v; w.engine_switched(); }).into_any_element())))
                .when(sec == "remote", |d| d.children(self.remote_settings(t, false, window, cx)))
                .when(sec == "machines", |d| d.children(self.remote_settings(t, true, window, cx)))
                .when(sec == "lsp", |d| d.child(div().pb(px(6.)).text_size(px(12.5)).text_color(t.fa).child(if remote_root { "Code help per language, on the project's machine. Installed only when you say so." } else { "Code help per language (completion, go to definition, errors). Installed only when you say so." })))
                .children(helpers)
                .when(sec == "keymap", |d| d.child(self.shortcuts_view(t, window, cx)))
))
            .into_any_element()
    }
}

impl Workspace {
    /// (0.10.0) A project's folder in short words: "~/Projects/shop", or "Office server: /home/me/api".
    pub fn root_words(&self, root: &str) -> String {
        if let Some((id, path)) = crate::core::remote::split(root) { let m = self.saved.settings.remote_macs.iter().find(|m| m.id == id).map(|m| m.name.clone()).unwrap_or_else(|| crate::core::remote::short(id)); return format!("{m}: {path}") }
        let home = crate::backend::extras::home();
        match root.strip_prefix(&home) { Some(r) if !home.is_empty() && (r.is_empty() || r.starts_with('/')) => format!("~{r}"), _ => root.to_string() }
    }
    pub(crate) fn load_run_info(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project().cloned() else { return };
        let jh = p.java_home.clone().filter(|x| !x.is_empty()).unwrap_or(self.saved.settings.java_home.clone()); let ah = p.android_home.clone().filter(|x| !x.is_empty()).unwrap_or(self.saved.settings.android_home.clone());
        let root = p.root.clone();
        // (0.18.1) the project's own tasks file, when it does not read: said in the list, never left out silently
        self.task_trouble = None;
        cx.spawn({ let root = root.clone(); async move |w, cx| {
            let r = root.clone();
            let bad = cx.background_executor().spawn(async move { crate::core::projtasks::call(&r, "trouble", serde_json::json!({})).ok().and_then(|v| v.as_str().map(str::to_string)) }).await;
            if let Some(e) = bad { let _ = w.update(cx, |w, cx| { w.task_trouble = Some((root, e)); cx.notify(); }); }
        } }).detach();
        // a project on another Mac: its tasks and tools are looked at there
        if crate::core::remote::is_remote(&root) { crate::core::remote::run_info_async(&root, p.java_home.as_deref().unwrap_or(""), p.android_home.as_deref().unwrap_or("")); return }
        cx.spawn(async move |w, cx| {
            let r2 = root.clone();
            // (0.9.1: Go, Cargo and Python tasks are looked for now too, off the window's thread)
            let data = cx.background_executor().spawn(async move { let _ = crate::core::runnables::lang_tasks(&r2); (crate::core::files::run::project_info_impl(&r2), crate::core::runtimes::toolchain(&r2, &jh, &ah)) }).await;
            let _ = w.update(cx, |w, cx| { w.run_info.insert(root, data); cx.notify(); });
        }).detach();
    }
    pub(crate) fn run_tasks(&self) -> Vec<crate::core::tasks::RunTask> {
        let Some(p) = self.project() else { return vec![] }; let Some((info, tc)) = self.run_info.get(&p.root) else { return vec![] };
        let low = crate::core::tasks::low_ram_for(&self.saved.settings.build_mode, tc.mem_gb);
        let found = if crate::core::remote::is_remote(&p.root) { self.remote.tasks.get(&p.root).cloned().unwrap_or_default() } else { detect_tasks(&p.root) };
        crate::core::tasks::all_tasks(info, low, p.web_build.clone(), found)
    }
    fn run_tasks_shown(&self, cx: &App) -> Vec<crate::core::tasks::RunTask> {
        let q = self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()).unwrap_or_default();
        let all = self.run_tasks();
        if q.trim().is_empty() { return all }
        let names: Vec<String> = all.iter().map(|t| format!("{} {}", t.title, t.cmd)).collect();
        crate::core::findex::rank_names(&q, &names.iter().map(String::as_str).collect::<Vec<_>>(), 60).into_iter().filter_map(|i| all.get(i).cloned()).collect()
    }
    pub(crate) fn pick_run(&mut self, t: crate::core::tasks::RunTask, cx: &mut Context<Self>) {
        if let Some(why) = crate::core::tasks::refused(&t) { self.flash(&why, cx); return }
        let tc = self.project().and_then(|p| self.run_info.get(&p.root)).map(|x| x.1.clone());
        let m = crate::core::tasks::missing_tools(&t, tc.as_ref());
        if !m.is_empty() { self.flash(&format!("Needs {} — see the hint below", m.iter().map(|x| x.0.clone()).collect::<Vec<_>>().join(", ")), cx); return }
        self.overlay = None; self.run_task(t, None, cx);
    }
    fn run_picker_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.project_frame_copy() else { return div().into_any_element() };
        let o = self.overlay.as_ref().unwrap(); let (sel, inp) = (o.sel, o.input.clone().unwrap());
        let q = inp.read(cx).value().to_string();
        let data = self.run_info.get(&p.root).cloned();
        let shown = self.run_tasks_shown(cx); let all_n = self.run_tasks().len();
        let tc = data.as_ref().map(|d| d.1.clone());
        let low = data.as_ref().is_some_and(|d| crate::core::tasks::low_ram_for(&self.saved.settings.build_mode, d.1.mem_gb));
        let cur = shown.get(sel).cloned(); let miss = cur.as_ref().map(|c| crate::core::tasks::missing_tools(c, tc.as_ref())).unwrap_or_default();
        // a group's name over its tasks
        let (n_shown, mut at) = (shown.len(), 0); let mut rows: Vec<(usize, bool, crate::core::tasks::RunTask)> = vec![]; let mut last = "";
        for (i, task) in shown.into_iter().enumerate() {
            if q.trim().is_empty() && task.group != last { last = task.group; rows.push((i, true, task.clone())); }
            if i == sel { at = rows.len(); }
            rows.push((i, false, task));
        }
        let (tt, tc2) = (*t, tc.clone());
        let list = long_rows("run-list", rows, 60., move |_, _, (i, name, task), _, cx| {
            let (t, i, tc) = (&tt, *i, &tc2);
            if *name { return div().w_full().px(px(12.)).pt(px(12.)).pb(px(6.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(task.group.to_uppercase()).into_any_element() }
            let m = crate::core::tasks::missing_tools(task, tc.as_ref()); let t2 = task.clone();
            let no = crate::core::tasks::refused(task); let bad = no.is_some();
            let meta = if let Some(why) = no { why } else if !task.steps.is_empty() { "web build + sync, then Gradle and Xcode one after the other".to_string() } else if task.cmd.chars().count() > 110 { format!("{}…", task.cmd.chars().take(110).collect::<String>()) } else { task.cmd.clone() };
            div().w_full().pb(px(2.)).child(div().id(SharedString::from(format!("run-{i}"))).relative().child(probe(format!("run-row-{i}"))).h(px(58.)).flex().items_center().gap(px(12.)).px(px(12.)).rounded(px(10.)).when(i == sel, |d| d.bg(t.sel))
                .child(div().size(px(32.)).rounded(px(10.)).flex().items_center().justify_center().bg(t.clay.opacity(0.15)).child(icon(match task.group { "Capacitor" => "branch", "Scripts" => "term", _ => "play" }, 13., t.clay)))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(task.title.clone())).child(div().font_family(MONO).text_size(px(12.5)).text_color(if bad { t.red } else { t.mu }).overflow_hidden().whitespace_nowrap().text_ellipsis().child(meta)))
                .child(if !m.is_empty() { div().text_size(px(13.)).text_color(t.amber).child(format!("needs {}", m[0].0)).into_any_element() } else if task.heavy { div().text_size(px(13.)).text_color(t.fa).child("heavy").into_any_element() } else { div().into_any_element() })
                // (0.18.1) the project's own tasks are edited here
                .when(task.own(), |d| { let n = task.title.clone(); let pid = format!("run-edit-{i}");
                    d.child(div().id(SharedString::from(pid.clone())).relative().child(probe(pid)).cursor_pointer().flex_none().size(px(44.)).rounded(px(10.)).flex().items_center().justify_center().hover(|s| s.bg(t.hover)).child(icon("pencil", 13., t.mu))
                        .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.task_form_open(Some(n.clone()), window, cx); }))) })
                .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { if o.sel != i { o.sel = i; w.redraw(OVER, cx); } } }))
                .on_click(cx.listener(move |w, _, _, cx| w.pick_run(t2.clone(), cx)))).into_any_element()
        }, window, cx).selected(at, window).w_full().p(px(8.));
        let chips: Vec<AnyElement> = data.as_ref().map(|(info, tc)| tc.tools.iter().filter(|x| x.name != "adb" && (x.name != "CocoaPods" || info.capacitor.as_ref().is_some_and(|c| c.ios == "workspace")) && (info.capacitor.is_some() || x.name.is_empty() || (info.java.is_some() && (x.name == "JDK" || x.name == "Maven")))).map(|x|
            div().flex().items_center().gap(px(6.)).px(px(8.)).h(px(24.)).rounded(px(999.)).bg(t.chip).text_size(px(12.)).text_color(if x.ok { t.mu } else { t.amber }).child(div().size(px(6.)).rounded(px(3.)).bg(if x.ok { t.green } else { t.amber })).child(x.name.clone()).into_any_element()).collect()).unwrap_or_default();
        let scripts: Vec<String> = data.as_ref().map(|d| d.0.scripts.iter().map(|s| s.name.clone()).collect()).unwrap_or_default();
        let web = p.web_build.clone().or_else(|| crate::core::tasks::pick_web_build(&scripts));
        div().w(fit_w(720.)).max_h(ov_max(640.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(52.)).flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("play", 17., t.green)).child(div().flex_1().min_w_0().child(Input::new(&inp).appearance(false))).child(kbd(t, "esc")))
            .when_some(data.clone(), |d, (info, tc)| d.child(div().flex().flex_wrap().items_center().gap(px(6.)).px(px(14.)).py(px(8.)).border_b_1().border_color(t.bd).children(chips)
                .when(info.capacitor.is_some(), |d| d.child(div().px(px(8.)).h(px(24.)).flex().items_center().rounded(px(999.)).bg(t.chip).text_size(px(12.)).text_color(t.mu).child(format!("{} · {} GB", if low { "Low-RAM builds" } else { "Fast builds" }, tc.mem_gb.round()))))
                .child(div().flex_1()).child(div().px(px(8.)).h(px(24.)).flex().items_center().rounded(px(999.)).bg(t.chip).text_size(px(12.)).text_color(t.mu).child(format!("{}{}", if info.pm.is_empty() { "npm".into() } else { info.pm.clone() }, if info.vue { " · Vue" } else { "" })))))
            .when(n_shown == 0 || data.is_none(), |d| d.child(div().flex_none().p(px(8.)).child(div().p(px(14.)).text_color(t.mu).child(if data.is_none() { "Looking at the project…" } else if all_n > 0 { "No matching tasks" } else { "No run tasks found here (package.json scripts, Capacitor, Go, Cargo, Python, Make…)" }))))
            .when(n_shown > 0, |d| d.child(list))
            .children(self.task_gone_row(t, &p.root, cx))
            .when_some(self.task_trouble.clone().filter(|x| x.0 == p.root), |d, (_, e)| d.child(div().id("run-trouble").relative().child(probe("run-trouble")).cursor_pointer().px(px(14.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(13.)).text_color(t.red).child(e).on_click(cx.listener(|w, _, window, cx| w.task_file_open(window, cx)))))
            .when(!miss.is_empty(), |d| d.child(div().px(px(14.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(13.)).text_color(t.amber).children(miss.iter().map(|(n, f)| div().child(format!("{n} not found. {f}"))))))
            .child(div().flex().items_center().gap(px(16.)).px(px(14.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(12.5)).text_color(t.mu)
                .child(div().flex().gap(px(4.)).child(kbd(t, "↑↓")).child("navigate")).child(div().flex().gap(px(4.)).child(kbd(t, "⏎")).child("run"))
                .when(cur.as_ref().is_some_and(|c| c.own()), |d| d.child(div().id("run-tab-edit").relative().child(probe("run-tab-edit")).cursor_pointer().flex().gap(px(4.)).child(kbd(t, "⇥")).child("edit").on_click(cx.listener(|w, _, window, cx| w.ov_key("tab", window, cx)))))
                // the project's own tasks: .tern/tasks.json, through a small form
                .child(div().id("run-add-task").relative().child(probe("run-add-task")).cursor_pointer().text_color(t.blue).child("Add Task…").on_click(cx.listener(|w, _, window, cx| w.task_form_open(None, window, cx))))
                .child(div().flex_1())
                .when(data.as_ref().is_some_and(|d| d.0.capacitor.is_some()) && !scripts.is_empty(), |d| d.child("Web build script").children(scripts.iter().map(|sname| { let on = web.as_deref() == Some(sname.as_str()); let n2 = sname.clone();
                    div().id(SharedString::from(format!("wb-{sname}"))).px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).when(on, |d| d.bg(t.chip).text_color(t.tx)).child(sname.clone()).on_click(cx.listener(move |w, _, _, cx| { if let Some(p) = w.project_mut() { p.web_build = Some(n2.clone()); } w.persist(); cx.notify(); })) }))))
            .into_any_element()
    }
}

pub use crate::core::tasks::detect_tasks;

// Settings → Shortcuts: ui/keys.rs
