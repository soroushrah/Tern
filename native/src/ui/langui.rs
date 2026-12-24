//! Languages in the window (0.8.4): File Structure (the current file's classes, functions, headings), the symbol
//! path at the cursor in the breadcrumbs, the Problems list of the project's language helpers, the helpers' menu in
//! the status bar (each running helper with its memory, and Stop), Settings → Language servers (Install, Off), and the
//! commands that fall back without a helper (Find Usages as text matches, Reformat with the helper when the project
//! has no formatter, Go to Type Declaration, Show Context Actions). The structure is read where the project is
//! (core/outline.rs; another machine's file is outlined there), never on the window's thread.
#[allow(unused_imports)] use crate::ui::parts::{CENTER, OVER};
use crate::core::lsp::{self, Status};
use crate::core::lsp_ask::{Ask, By, Found, What};
use crate::core::lsp_edit;
use crate::core::outline::Item;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::lspui::{as_spots, lsp_pos, Jump, Spot};
use crate::ui::shell::{Undo, Workspace};
use gpui_component::input::{EditorState, Input, Rope, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A file's structure as last read, for the text it was read from (an edit makes another rope: read again).
pub struct Outline { pub text: Rope, pub items: Arc<Vec<Item>> }

/// (0.18.2) A helper's changes to make, what the message says ("Renamed"), and who hears what became of it.
pub struct HelperEdit { pub edit: Value, pub said: &'static str, pub then: Box<dyn FnOnce(Result<usize, String>, &mut Workspace, &mut Context<Workspace>)> }
#[derive(Default)]
pub struct LangUi {
    /// each open file's structure (breadcrumbs, File Structure); read again a moment after an edit
    pub outlines: RefCell<HashMap<String, Outline>>,
    pending: RefCell<HashSet<String>>,
    /// File Structure: which file it shows
    pub structure_of: Option<String>,
    /// Settings → Language servers: (project, when read, the list from where the project is)
    pub report: Option<(String, std::time::Instant, Value)>,
    report_pending: bool,
    /// the helpers' menu: each running helper's memory (KB), when read
    pub mem: HashMap<String, Option<u64>>,
    mem_at: Option<std::time::Instant>,
    mem_pending: bool,
    /// edits a language server asked for (`workspace/applyEdit`), made at the next frame (the editors need the window)
    pub edits: Vec<HelperEdit>,
    /// (0.18.2) the project whose helpers were started when it was opened (`engines_tick`)
    pub opened: String,
    /// (0.18.2) pages and files a helper asks to show
    pub shows: Vec<(Value, lsp::Reply)>,
    /// (0.9.1) Settings → Editor "Inlay hints" (the editors' providers read it), changed in Settings since the last frame
    pub hints_on: std::rc::Rc<std::cell::Cell<bool>>, pub hints_changed: bool,
    /// the rows each editor last asked hints for (a big file: asked again when you scroll past them)
    pub hint_rows: HashMap<String, std::rc::Rc<std::cell::Cell<Option<(usize, usize)>>>>,
    /// Call Hierarchy (⌃⌥H / ⇧⌥H): the tree it shows
    pub calls: Option<CallTree>,
    /// running helpers whose runtime changed ("Restart Eclipse JDT LS to use JDK 21?"), when last asked, and the
    /// changes answered Later (not asked again for that choice)
    pub rt_ask: Vec<lsp::RtChange>, rt_at: Option<std::time::Instant>, rt_rev: u64, rt_pending: bool, pub rt_later: HashMap<String, Option<String>>,
}

/// (0.9.1) Call Hierarchy: one row of its tree (a function, its depth, whether it is open, the calls it stands for); (0.18.2) Type
/// Hierarchy is the same tree of types (`types`; `incoming`: what is made of it, else what it is made of).
#[derive(Clone, Debug)]
pub struct CallRow { pub id: u64, pub item: Value, pub depth: usize, pub open: bool, pub loading: bool, pub leaf: bool,
    /// incoming: where this caller calls its parent (in its own file); outgoing: where the parent calls it
    pub from: Vec<Value> }
pub struct CallTree { pub types: bool, pub incoming: bool, pub roots: Vec<Value>, pub rows: Vec<CallRow>, pub srv: Arc<lsp::Server>, next: u64, pub name: String }
impl CallTree {
    fn row(&mut self, item: Value, depth: usize, from: Vec<Value>) -> CallRow { self.next += 1; CallRow { id: self.next, item, depth, open: false, loading: false, leaf: false, from } }
    /// Its roots again, for the other direction (Incoming / Outgoing Calls).
    fn reset(&mut self, incoming: bool) { self.incoming = incoming; let roots = self.roots.clone(); self.rows = vec![]; for r in roots { let x = self.row(r, 0, vec![]); self.rows.push(x); } }
}
/// A server's SymbolKind as File Structure's letters name it.
pub fn sym_kind(k: u64) -> &'static str { match k { 5 => "class", 6 | 9 => "method", 10 => "enum", 11 => "interface", 12 => "function", 13 | 14 => "constant", 7 | 8 => "property", 2 => "mod", 23 => "struct", _ => "function" } }

/// One letter for a kind (File Structure, breadcrumbs), as editors mark them.
fn kind_letter(k: &str) -> (&'static str, u32) {
    match k { "class" | "record" => ("C", 0x6fa8ff), "interface" => ("I", 0x5fd3d0), "trait" => ("T", 0x5fd3d0), "enum" => ("E", 0xf2c76d), "struct" => ("S", 0x6fa8ff), "type" => ("T", 0x5fd3d0), "mod" => ("N", 0x98a0b0),
        "method" => ("m", 0xb794f6), "function" => ("f", 0xb794f6), "constant" => ("K", 0xf2b66d), "property" => ("p", 0x8fd19e), "macro" => ("M", 0xe08a63), "endpoint" => ("R", 0x5fcf9a), "heading" => ("#", 0x98a0b0), _ => ("·", 0x98a0b0) }
}
fn letter(k: &str, t: &Theme) -> gpui_kit::Div {
    let (l, c) = kind_letter(k); let col: gpui_kit::Hsla = gpui_kit::rgb(c).into();
    let _ = t;
    div().w(px(18.)).h(px(16.)).flex_none().rounded(px(4.)).bg(col.opacity(0.15)).text_color(col).text_size(px(11.)).font_weight(FontWeight::BOLD).flex().items_center().justify_center().child(l)
}
fn sev_of(d: &lsp_types::Diagnostic) -> u8 { match d.severity { Some(lsp_types::DiagnosticSeverity::WARNING) => 1, Some(lsp_types::DiagnosticSeverity::INFORMATION) => 2, Some(lsp_types::DiagnosticSeverity::HINT) => 3, _ => 0 } }

impl Workspace {
    /// The hub learns Settings: which helpers are off, each project's JDK, and that missing ones are set up.
    pub fn lang_setup(&mut self) {
        self.lsp.auto_install.store(std::env::var("TERN_NO_ENGINE").is_err(), std::sync::atomic::Ordering::Relaxed);
        *self.lsp.off_groups.lock().unwrap() = self.saved.settings.lsp_off.iter().cloned().collect();
        crate::core::lsp_recipes::set_user_on(&self.saved.settings.lsp_on);
        self.lsp.own_list.store(true, std::sync::atomic::Ordering::Relaxed);
        self.lsp.py_all.store(self.saved.settings.py_all, std::sync::atomic::Ordering::Relaxed);
        self.lsp.go_hints.store(self.saved.settings.go_hints, std::sync::atomic::Ordering::Relaxed);
        *self.lsp.go_tags.lock().unwrap() = self.saved.projects.iter().filter_map(|p| Some((p.root.clone(), p.go_tags.clone()?))).collect();
        let global = self.saved.settings.java_home.clone();
        let mut j = self.lsp.java_home.lock().unwrap();
        for p in &self.saved.projects { j.insert(p.root.clone(), p.java_home.clone().filter(|x| !x.is_empty()).unwrap_or_else(|| global.clone())); }
    }

    /// The edits language servers asked for since the last frame.
    pub fn lang_apply_pending(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // (0.9.1) inlay hints turned on or off: every editor asks again (none when off)
        if self.lang.hints_changed {
            self.lang.hints_changed = false; self.lang.hints_on.set(self.saved.settings.inlay_hints);
            let all: Vec<Entity<EditorState>> = self.editors.docs.values().map(|d| d.state.clone()).collect();
            for st in all { st.update(cx, |s, cx| s.refresh(cx)); }
        }
        self.hints_follow_scroll(cx); self.sem_frame(cx);
        self.rt_check(cx);
    }
    /// What the helpers ask the window to do, now (also while it is hidden: nothing here waits for a drawing).
    pub(crate) fn helpers_soon(cx: &mut gpui_kit::App) { crate::ui::shell::with_ws(cx, |w, window, cx| w.helpers_now(window, cx)); }
    fn helpers_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (p, reply) in std::mem::take(&mut self.lang.shows) { let ok = self.show_for_helper(&p, window, cx); reply.send(json!({"success": ok})); }
        for e in std::mem::take(&mut self.lang.edits) { self.edit_project(&e.edit, e.said, window, cx, e.then); }
    }

    // ------------------------------------------------------------------------------------------- structure
    /// A file's structure as last read (None: not read yet); read again in the background when its text changed.
    pub fn outline_of(&self, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) -> Option<Arc<Vec<Item>>> {
        // a language without structure: nothing to read (never asked of the other machine at every edit)
        if !crate::core::outline::supported(path) { return Some(Arc::new(vec![])) }
        let text = st.read(cx).text().clone();
        let (have, fresh) = match self.lang.outlines.borrow().get(path) { Some(o) => (Some(o.items.clone()), ropey::extra::esoterica::ropes_are_instances(&o.text, &text)), None => (None, false) };
        if !fresh && self.lang.pending.borrow_mut().insert(path.to_string()) { self.read_outline(path.to_string(), have.is_some(), cx); }
        have
    }
    fn read_outline(&self, path: String, again: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |w, cx| {
            // after typing stops for a moment (the first time at once)
            if again { cx.background_executor().timer(std::time::Duration::from_millis(350)).await; }
            let Ok(Some((rope, dirty))) = w.update(cx, |w, cx| w.editors.docs.get(&path).map(|d| (d.state.read(cx).text().clone(), w.editors.is_dirty(&path, cx)))) else { let _ = w.update(cx, |w, _| { w.lang.pending.borrow_mut().remove(&path); }); return };
            let remote = crate::core::remote::is_remote(&path);
            // where the project is; a file of another machine as saved there, or its unsaved text
            let (p2, text) = (path.clone(), if remote && !dirty { None } else { Some(rope.clone()) });
            let items = cx.background_executor().spawn(async move { let text = text.map(|t| t.to_string()); crate::core::outline::outline_any(&p2, text.as_deref()) }).await.unwrap_or_default();
            let _ = w.update(cx, |w, cx| {
                w.lang.pending.borrow_mut().remove(&path);
                let items = Arc::new(items);
                // (0.18.1) the same structure as before, which is most of the time while typing: nothing to draw
                let same = w.lang.outlines.borrow().get(&path).is_some_and(|o| o.items == items);
                let moved = w.editors.docs.get(&path).is_some_and(|d| !ropey::extra::esoterica::ropes_are_instances(d.state.read(cx).text(), &rope));
                { let mut o = w.lang.outlines.borrow_mut(); o.insert(path.clone(), Outline { text: rope, items: items.clone() });
                  // closed tabs' structures go (each holds its text)
                  o.retain(|p, _| w.editors.docs.contains_key(p)); }
                // File Structure opened before it was read: the symbol at the cursor is selected
                if w.lang.structure_of.as_deref() == Some(path.as_str()) && w.overlay.as_ref().is_some_and(|o| o.kind == "structure" && o.sel == 0 && o.input.as_ref().is_some_and(|i| i.read(cx).value().is_empty())) {
                    let line = w.editors.docs.get(&path).map(|d| d.state.read(cx).cursor_position().line + 1).unwrap_or(1);
                    if let Some(o) = w.overlay.as_mut() { o.sel = items.iter().rposition(|i| i.line <= line && line <= i.end).unwrap_or(0); }
                }
                if !same { w.redraw(CENTER, cx); }
                // typed in meanwhile: read again, whether something draws it or not
                if moved && w.lang.pending.borrow_mut().insert(path.clone()) { w.read_outline(path.clone(), true, cx); }
            });
        }).detach();
    }
    /// The breadcrumbs: the file's folders, then the symbols holding the cursor (each a tap away).
    pub fn crumbs_view(&self, t: &Theme, root: &str, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) -> AnyElement {
        let base = crate::ui::editor::crumbs(t, root, path);
        let Some(items) = self.outline_of(path, st, cx) else { return base };
        let line = st.read(cx).cursor_position().line + 1;
        let at: Vec<Item> = crate::core::outline::path_at(&items, line).into_iter().cloned().collect();
        if at.is_empty() { return base }
        div().flex().items_center().min_w_0().overflow_hidden().child(div().flex_none().child(base))
            .child(div().relative().child(probe("crumbs-symbols")).flex().items_center().gap(px(6.)).min_w_0().text_size(px(13.)).text_color(t.fa)
                .children(at.into_iter().enumerate().map(|(i, it)| { let (p, l) = (path.to_string(), it.line as usize);
                    div().id(SharedString::from(format!("crumb-sym-{i}"))).relative().child(probe(format!("crumb-sym-{i}"))).flex().items_center().gap(px(5.)).cursor_pointer().hover(|s| s.text_color(t.tx))
                        .child(icon("chev", 11., t.fa)).child(letter(&it.kind, t)).child(div().whitespace_nowrap().child(it.name.clone()))
                        .on_click(cx.listener(move |w, _, window, cx| { w.nav_record(cx); w.jump_in(&p, Jump::At(l, 0), window, cx); cx.notify(); })) })))
            .into_any_element()
    }
    /// File Structure (⌘F12 / ⌘⇧O): the current file's symbols, filtered by typing; Enter or a tap goes there.
    pub fn open_structure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, st)) = self.project().and_then(|p| p.active.clone()).and_then(|p| self.editors.docs.get(&p).map(|d| (p.clone(), d.state.clone()))) else { self.flash("Open a file to see its structure", cx); return };
        self.open_overlay("structure", window, cx);
        self.lang.structure_of = Some(path.clone());
        // the innermost symbol at the cursor is selected
        if let Some(items) = self.outline_of(&path, &st, cx) {
            let line = st.read(cx).cursor_position().line + 1;
            let sel = items.iter().rposition(|i| i.line <= line && line <= i.end).unwrap_or(0);
            if let Some(o) = self.overlay.as_mut() { o.sel = sel; }
        }
        self.redraw(OVER, cx);
    }
    /// The rows File Structure shows: (index in the outline, item), filtered by its box.
    fn structure_rows(&self, cx: &mut Context<Self>) -> Option<Vec<Item>> {
        let path = self.lang.structure_of.clone()?;
        let st = self.editors.docs.get(&path)?.state.clone();
        let items = self.outline_of(&path, &st, cx)?;
        let q = self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default();
        if q.is_empty() { return Some(items.to_vec()) }
        let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        Some(crate::core::findex::rank_names(&q, &names, 200).into_iter().map(|k| Item { depth: 0, ..items[k].clone() }).collect())
    }
    fn structure_go(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rows) = self.structure_rows(cx) else { return };
        let (Some(it), Some(path)) = (rows.get(i).cloned(), self.lang.structure_of.clone()) else { return };
        self.overlay = None;
        self.nav_record(cx);
        self.jump_in(&path, Jump::At(it.line as usize, 0), window, cx);
        if let Some(d) = self.editors.docs.get(&path) { let s = d.state.clone(); s.update(cx, |s, cx| s.focus(window, cx)); }
        cx.notify();
    }

    // ------------------------------------------------------------------------------------------- problems
    /// The Problems list's rows: (file, problem), files in order, errors first.
    fn problem_rows(&self) -> Vec<(String, lsp_types::Diagnostic)> {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return vec![] };
        self.lsp.problems(&root).into_iter().flat_map(|(p, v)| v.into_iter().map(move |d| (p.clone(), d))).collect()
    }
    fn problem_go(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((p, d)) = self.problem_rows().get(i).cloned() else { return };
        self.overlay = None;
        self.nav_record(cx);
        self.jump_to(&p, Jump::At(d.range.start.line as usize + 1, d.range.start.character), window, cx);
        cx.notify();
    }
    /// The status bar's count of problems (errors, warnings): a tap opens the list.
    pub fn problems_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let root = self.project()?.root.clone();
        // (kept as diagnostics come: nothing copied or sorted per frame)
        let (e, w) = self.lsp.problem_counts(&root);
        if e == 0 && w == 0 { return None }
        Some(div().id("st-problems").relative().child(probe("st-problems")).cursor_pointer().flex().items_center().gap(px(8.)).hover(|s| s.text_color(t.tx))
            .when(e > 0, |d| d.child(div().flex().items_center().gap(px(4.)).child(div().text_color(t.red).child("✕")).child(e.to_string())))
            .when(w > 0, |d| d.child(div().flex().items_center().gap(px(4.)).child(div().text_color(t.amber).child("⚠")).child(w.to_string())))
            .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Problems").build(window, cx))
            .on_click(cx.listener(|w, _, window, cx| { w.open_overlay("problems", window, cx); w.redraw(OVER, cx); })).into_any_element())
    }

    // ------------------------------------------------------------------------------------------- helpers' menu
    /// The status bar's item for the file's language helper: its name and state; a tap opens the helpers' menu.
    pub fn lsp_chip(&self, t: &Theme, li: Option<&lsp::Lang>, st: Option<Status>, _lkey: Option<String>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let li = li?;
        let dot = match &st { Some(Status::Running) => t.green, Some(Status::Starting | Status::Installing(_)) => t.amber, Some(Status::Missing(_) | Status::Error(_)) => t.red, _ => t.fa };
        let tail = match &st { Some(Status::Missing(_)) => " · install".to_string(), Some(Status::Starting) => " · starting".into(), Some(Status::Installing(_)) => " · setting up…".into(), Some(Status::Error(_)) => " · error".into(), Some(Status::Off) => " · off".into(), _ => String::new() };
        Some(div().id("st-lsp").relative().child(probe("st-lsp")).cursor_pointer().flex().items_center().gap(px(8.)).hover(|s| s.text_color(t.tx))
            .child(if matches!(st, Some(Status::Installing(_))) { div().child(spin(11., t.amber)).into_any_element() } else { div().size(px(7.)).rounded(px(4.)).bg(dot).into_any_element() })
            .child(format!("{}{tail}", li.label))
            // (0.9.1) a set-up can be stopped from here (a tap)
            .when(matches!(st, Some(Status::Installing(_))), |d| { let g = li.group; d.child(div().id("st-lsp-cancel").relative().child(probe("st-lsp-cancel")).cursor_pointer().px(px(8.)).h(px(20.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_size(px(12.)).child("Cancel")
                .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.cancel_helper_setup(g, cx); }))) })
            .on_click(cx.listener(|w, _, window, cx| { w.open_overlay("lsphelpers", window, cx); w.lang.mem_at = None; w.redraw(OVER, cx); })).into_any_element())
    }
    /// The memory of the project's running helpers, read where they run (asked again every 2 s while the menu shows).
    fn read_memory(&mut self, cx: &mut Context<Self>) {
        if self.lang.mem_pending || self.lang.mem_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2)) { return }
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let list = self.lsp.running(&root);
        self.lang.mem_pending = true;
        cx.spawn(async move |w, cx| {
            let servers: Vec<Arc<lsp::Server>> = list.iter().map(|x| x.1.clone()).collect();
            let kb = cx.background_executor().spawn(async move { lsp::memory_of(&servers) }).await;
            let _ = w.update(cx, |w, cx| { w.lang.mem_pending = false; w.lang.mem_at = Some(std::time::Instant::now()); w.lang.mem = list.iter().map(|x| x.0.clone()).zip(kb).collect(); w.redraw(OVER, cx);
                // read again while the menu shows
                if w.overlay.as_ref().is_some_and(|o| o.kind == "lsphelpers") { cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(2100)).await; let _ = w.update(cx, |w, cx| w.redraw(OVER, cx)); }).detach(); } });
        }).detach();
    }
    /// Install a helper now (the menu's or Settings' button), where the project is.
    pub fn install_helper(&mut self, group: &str, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(r) = crate::core::lsp_recipes::recipe(group) else { return };
        let info = lsp::Lang { lang: r.group, lang_id: "", group: r.group, label: r.label };
        // (0.8.5) set up on purpose: "Set up … support?" may ask again another time
        if self.saved.settings.lsp_not_now.iter().any(|g| g == r.group) { self.saved.settings.lsp_not_now.retain(|g| g != r.group); self.persist(); }
        self.lsp.install_now(&root, info, &self.lsp_tx);
        self.lang.report = None;
        self.flash(&format!("Setting up {} {}— the open files use it when it is ready", r.label, if crate::core::remote::is_remote(&root) { "on the other machine " } else { "" }), cx);
    }
    /// (0.9.1) Cancel a helper's set-up (the status bar, the helpers' menu, Settings), where the project is.
    pub fn cancel_helper_setup(&mut self, group: &str, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let label = crate::core::lsp_recipes::recipe(group).map(|r| r.label).unwrap_or("the helper");
        self.lsp.cancel_install(&root, group);
        self.lang.report = None;
        self.flash(&format!("Cancelled the set-up of {label} — Install sets it up later"), cx);
        cx.notify();
    }
    /// Settings → Language servers: a helper on or off (off: stopped now, and never started for this language).
    /// (0.9.1) One that starts only where a project asks for it (Ruff) is turned on for every project with On, and
    /// off everywhere with Off; neither chosen, it follows each project's config.
    pub fn set_helper_off(&mut self, group: &str, off: bool, cx: &mut Context<Self>) {
        let on = &mut self.saved.settings.lsp_on;
        on.retain(|g| g != group); if !off && group == "ruff" { on.push(group.to_string()); }
        let l = &mut self.saved.settings.lsp_off;
        l.retain(|g| g != group); if off { l.push(group.to_string()); }
        self.lang_setup();
        let keys: Vec<String> = self.lsp.status.lock().unwrap().keys().filter(|k| k.ends_with(&format!("::{group}"))).cloned().collect();
        for k in keys { self.lsp_status.remove(&k); self.lsp.status.lock().unwrap().remove(&k); }
        if off { let keys: Vec<String> = self.lsp.servers.lock().unwrap().keys().filter(|k| k.ends_with(&format!("::{group}"))).cloned().collect(); for k in keys { self.lsp.stop_key(&k); } }
        else {
            // on again: the open files of its language get it
            let open: Vec<String> = self.editors.docs.keys().filter(|p| lsp::lang_info(p).is_some_and(|i| i.group == group) || lsp::extra_info(&crate::core::lsp_project::known(lsp::lang_info(p).map_or("", |i| i.group), self.project().map(|p| p.root.as_str()).unwrap_or(""), p), p).iter().any(|i| i.group == group)).cloned().collect();
            for p in open { if let Some(st) = self.editors.docs.get(&p).map(|d| d.state.clone()) { self.attach_lsp(&p, &st, cx); } }
        }
        self.persist(); cx.notify();
    }

    // ------------------------------------------------------------------------------------------- overlays
    pub fn lang_overlay_len(&self, kind: &str, cx: &mut Context<Self>) -> usize {
        match kind { "structure" => self.structure_rows(cx).map(|r| r.len()).unwrap_or(0), "problems" => self.problem_rows().len(), "callhier" => self.lang.calls.as_ref().map(|c| c.rows.len()).unwrap_or(0), _ => 0 }
    }
    pub fn lang_overlay_enter(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.overlay.as_ref().map(|o| o.sel).unwrap_or(0);
        match kind { "structure" => self.structure_go(sel, window, cx), "problems" => self.problem_go(sel, window, cx), "callhier" => self.calls_go(sel, window, cx), _ => {} }
    }
    pub fn lang_overlay_view(&mut self, kind: &str, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        let modal = |w: f32| div().w(fit_w(w)).max_h(crate::ui::overlays::ov_max(620.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden();
        let head = |title: String| div().h(px(48.)).flex_none().flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis().child(title)).child(kbd(t, "esc"));
        let sel = self.overlay.as_ref().map(|o| o.sel).unwrap_or(0);
        match kind {
            "structure" => {
                let name = self.lang.structure_of.as_deref().map(|p| p.rsplit('/').next().unwrap_or(p).to_string()).unwrap_or_default();
                let inp = self.overlay.as_ref().and_then(|o| o.input.clone());
                let rows = self.structure_rows(cx);
                let body: AnyElement = match rows {
                    None => div().p(px(16.)).text_color(t.mu).child("Reading the file's structure…").into_any_element(),
                    Some(r) if r.is_empty() => div().p(px(16.)).text_size(px(13.)).text_color(t.mu).child(if self.overlay.as_ref().and_then(|o| o.input.as_ref()).is_some_and(|i| !i.read(cx).value().trim().is_empty()) { "Nothing matches".to_string() } else { "No structure found in this file. File Structure lists classes, functions, methods and constants (PHP, JS / TS, Python, Go, Rust, Java, Kotlin, C / C++, C#, Ruby, Swift) and Markdown headings.".to_string() }).into_any_element(),
                    Some(r) => { let tt = *t; long_column("structure-list", r.len(), 30., cx.processor(move |w: &mut Workspace, i: usize, _window, cx| {
                        let t = &tt; let Some(it) = r.get(i) else { return div().into_any_element() }; let sel = w.overlay.as_ref().map(|o| o.sel).unwrap_or(0);
                        div().id(SharedString::from(format!("structure-{i}"))).relative().child(probe(format!("structure-{i}"))).w_full().h(px(30.)).flex_none().flex().items_center().gap(px(8.)).pr(px(10.)).pl(px(10. + 16. * it.depth as f32)).rounded(px(8.)).cursor_pointer()
                            .when(i == sel, |d| d.bg(t.sel)).hover(|s| s.bg(t.hover))
                            .child(letter(&it.kind, t)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.5)).child(it.name.clone()))
                            .child(div().text_size(px(12.)).text_color(t.fa).child(format!(":{}", it.line)))
                            .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { if o.sel != i { o.sel = i; w.redraw(OVER, cx); } } }))
                            .on_click(cx.listener(move |w, _, window, cx| w.structure_go(i, window, cx))).into_any_element()
                    }), window, cx).selected(sel, window).w_full().p(px(6.)).into_any_element() }
                };
                modal(560.).child(head(format!("File Structure — {name}")))
                    .when_some(inp, |d, i| d.child(div().px(px(12.)).py(px(8.)).border_b_1().border_color(t.bd).child(Input::new(&i))))
                    .child(body).into_any_element()
            }
            "problems" => {
                let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
                let rows = self.problem_rows();
                let (e, w) = rows.iter().fold((0, 0), |(e, w), (_, d)| match sev_of(d) { 0 => (e + 1, w), 1 => (e, w + 1), _ => (e, w) });
                // a file's name over its problems: (its place in `rows`, how many) or the problem's own place
                let mut list: Vec<(usize, Option<usize>)> = vec![]; let mut head_at = 0;
                for (i, (p, _)) in rows.iter().enumerate() {
                    if i == 0 || rows[i - 1].0 != *p { head_at = list.len(); list.push((i, Some(0))); }
                    if let Some(n) = list[head_at].1.as_mut() { *n += 1; }
                    list.push((i, None));
                }
                let n = list.len(); let (tt, list2) = (*t, list.clone());
                let column = long_column("problems-list", n, 30., cx.processor(move |w: &mut Workspace, k: usize, _window, cx| {
                    let t = &tt; let Some(&(i, head)) = list2.get(k) else { return div().into_any_element() }; let (p, d) = &rows[i];
                    if let Some(n) = head {
                        return div().w_full().h(px(if i == 0 { 28. } else { 34. })).flex_none().flex().items_center().gap(px(8.)).px(px(10.)).pt(px(if i == 0 { 0. } else { 6. })).child(crate::ui::tree::file_badge(p, 22.))
                            .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(p.strip_prefix(&format!("{root}/")).unwrap_or(p).to_string())).child(div().text_size(px(12.)).text_color(t.fa).child(n.to_string())).into_any_element()
                    }
                    let sel = w.overlay.as_ref().map(|o| o.sel).unwrap_or(0);
                    let (g, c) = match sev_of(d) { 0 => ("✕", t.red), 1 => ("⚠", t.amber), _ => ("ⓘ", t.blue) };
                    let msg = d.message.lines().next().unwrap_or("").to_string();
                    let src = d.source.clone().unwrap_or_default();
                    div().id(SharedString::from(format!("problem-{i}"))).relative().child(probe(format!("problem-{i}"))).w_full().min_h(px(30.)).flex_none().flex().items_center().gap(px(8.)).pl(px(30.)).pr(px(10.)).rounded(px(8.)).cursor_pointer()
                        .when(i == sel, |x| x.bg(t.sel)).hover(|s| s.bg(t.hover))
                        .child(div().w(px(14.)).text_color(c).child(g)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.)).child(msg))
                        .when(!src.is_empty(), |x| x.child(div().text_size(px(12.)).text_color(t.fa).child(src)))
                        .child(div().text_size(px(12.)).text_color(t.fa).child(format!("{}:{}", d.range.start.line + 1, d.range.start.character + 1)))
                        .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { if o.sel != i { o.sel = i; w.redraw(OVER, cx); } } }))
                        .on_click(cx.listener(move |w, _, window, cx| w.problem_go(i, window, cx))).into_any_element()
                }), window, cx).selected(list.iter().position(|x| *x == (sel, None)).unwrap_or(0), window).w_full().p(px(6.));
                let empty = list.is_empty();
                modal(720.).child(head(if empty { "Problems".to_string() } else { format!("Problems — {e} error{}, {w} warning{}", if e == 1 { "" } else { "s" }, if w == 1 { "" } else { "s" }) }))
                    .child(if empty { div().p(px(16.)).text_size(px(13.)).text_color(t.mu).child("No problems. The list shows what the language helpers found in the project's files (most check the files you open).").into_any_element() }
                        else { column.into_any_element() })
                    .into_any_element()
            }
            "callhier" => self.calls_view(t, window, cx),
            _ => self.helpers_view(t, cx),
        }
    }
    /// The helpers' menu: the current file's helper (its state and the fix), every running helper of the project with
    /// its memory and Stop, and a way to Settings.
    fn helpers_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        self.read_memory(cx);
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let active = self.project().and_then(|p| p.active.clone());
        let li = active.as_deref().and_then(lsp::lang_info);
        let cur = li.map(|l| (l, self.lsp_status.get(&self.lsp.key_of(&root, l.group, active.as_deref().unwrap_or(""))).map(|x| x.1.clone())));
        let running = self.lsp.running(&root);
        let modal = div().w(fit_w(520.)).max_h(crate::ui::overlays::ov_max(560.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden();
        let row = || div().min_h(px(40.)).flex_none().flex().items_center().gap(px(10.)).px(px(14.)).border_b_1().border_color(t.bd);
        let mut body: Vec<AnyElement> = vec![];
        if let Some((l, st)) = cur {
            let g = l.group.to_string();
            let (txt, btn): (String, Option<(&'static str, &'static str)>) = match &st {
                Some(Status::Running) => ("running".into(), None),
                Some(Status::Starting) => ("starting…".into(), None),
                Some(Status::Installing(step)) => (step.clone(), Some(("lh-cancel", "Cancel"))),
                Some(Status::Missing(_)) => ("not set up here".into(), if lsp::installable(l.group) { Some(("lh-install", "Install")) } else { None }),
                Some(Status::Error(e)) => (e.clone(), if lsp::installable(l.group) { Some(("lh-install", "Try again")) } else { None }),
                Some(Status::Off) => ("off (Settings → Language servers)".into(), Some(("lh-on", "Turn on"))),
                _ => ("starts when a file of its language is opened".into(), None),
            };
            let manual = crate::core::lsp_recipes::recipe(l.group).and_then(|r| if let crate::core::lsp_recipes::Install::Manual(m) = r.install { Some(m) } else { None });
            let note = self.lsp.notes.lock().unwrap().get(&self.lsp.key_of(&root, l.group, active.as_deref().unwrap_or(""))).cloned();
            // a runtime's page from the message ("— Install Node (https://nodejs.org)")
            let url = txt.rsplit_once('(').and_then(|(_, u)| u.strip_suffix(')')).filter(|u| u.starts_with("https://")).map(str::to_string);
            body.push(div().flex().flex_col().gap(px(6.)).px(px(14.)).py(px(10.)).border_b_1().border_color(t.bd)
                .child(div().text_size(px(12.)).text_color(t.fa).child("This file"))
                .child(div().flex().items_center().gap(px(10.)).child(div().font_weight(FontWeight::MEDIUM).child(l.label))
                    .child(div().relative().child(probe("lh-state")).flex_1().min_w_0().text_size(px(13.)).text_color(if matches!(st, Some(Status::Error(_)) | Some(Status::Missing(_))) { t.red } else { t.mu }).child(txt.clone()))
                    .when_some(btn, |d, (id, label)| { let g2 = g.clone(); let on = id == "lh-on"; let cancel = id == "lh-cancel"; d.child(if cancel { ghost(t) } else { primary(t) }.id(id).relative().child(probe(id)).flex().items_center().child(label).on_click(cx.listener(move |w, _, _, cx| { if cancel { w.cancel_helper_setup(&g2, cx); } else if on { w.set_helper_off(&g2, false, cx); } else { w.install_helper(&g2, cx); } cx.notify(); }))) })
                    .when_some(url, |d, u| d.child(ghost(t).id("lh-runtime").flex().items_center().child("Get it").on_click(move |_, _, cx| cx.open_url(&u)))))
                .when_some(manual.filter(|_| matches!(st, Some(Status::Missing(_)))), |d, m| d.child(div().text_size(px(12.5)).text_color(t.mu).child(m.to_string())))
                // (0.9.1) a copy passed over for its version: why Tern uses its own
                .when_some(note, |d, n| d.child(div().relative().child(probe("lh-note")).text_size(px(12.5)).text_color(t.mu).child(n)))
                .into_any_element());
        }
        body.push(div().px(px(14.)).pt(px(10.)).pb(px(4.)).text_size(px(12.)).text_color(t.fa).child(if running.is_empty() { "No language helper runs for this project" } else { "Running for this project" }).into_any_element());
        for (k, s) in &running {
            let mem = self.lang.mem.get(k).cloned().flatten().map(crate::core::lsp_recipes::mem_text).unwrap_or_else(|| "…".into());
            let where_ = if s.remote().is_some() { " · on the other machine" } else { "" };
            let k2 = k.clone(); let id = format!("lh-stop-{}", s.group);
            body.push(row().child(div().flex_1().min_w_0().child(s.label)).child(div().relative().child(probe(format!("lh-mem-{}", s.group))).text_size(px(13.)).text_color(t.mu).child(format!("{mem}{where_}")))
                .child(ghost(t).id(SharedString::from(id.clone())).relative().child(probe(id)).flex().items_center().child("Stop").on_click(cx.listener(move |w, _, _, cx| { w.lsp.stop_key(&k2); w.lsp_status.remove(&k2); w.lang.mem_at = None; w.flash("Stopped — it starts again when you work on a file of its language", cx); cx.notify(); })))
                .into_any_element());
        }
        body.push(div().px(px(14.)).py(px(10.)).flex().items_center().gap(px(8.)).child(div().flex_1().text_size(px(12.)).text_color(t.fa).child("Helpers stop by themselves after 10 minutes in another project."))
            .child(ghost(t).id("lh-settings").relative().child(probe("lh-settings")).flex().items_center().child("Settings…").on_click(cx.listener(|w, _, window, cx| { w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "lsp".into(); } w.redraw(OVER, cx); }))).into_any_element());
        modal.child(div().h(px(48.)).flex_none().flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Language helpers")).child(kbd(t, "esc")))
            .child(div().id("lh-list").overflow_y_scroll().flex().flex_col().children(body)).into_any_element()
    }

    // ------------------------------------------------------------------------------------------- Settings
    /// Settings → Language servers' rows: every helper Tern knows, whether it is here (where the project is), Install,
    /// its memory, and On / Off.
    pub fn lsp_settings_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let java = self.lsp.java_home.lock().unwrap().get(&root).cloned().unwrap_or_default();
        let fresh = self.lang.report.as_ref().is_some_and(|(r, at, _)| *r == root && at.elapsed() < std::time::Duration::from_secs(8));
        if !fresh && !self.lang.report_pending {
            self.lang.report_pending = true;
            let (r2, j2) = (root.clone(), java.clone());
            cx.spawn(async move |w, cx| {
                let v = cx.background_executor().spawn(async move { crate::core::lsp_recipes::report_any(&r2, &j2) }).await;
                let _ = w.update(cx, |w, cx| { w.lang.report_pending = false; w.lang.report = Some((root, std::time::Instant::now(), v)); w.redraw(OVER, cx); });
            }).detach();
        }
        let Some((_, _, v)) = self.lang.report.clone() else { return div().py(px(10.)).text_size(px(13.)).text_color(t.mu).child(if crate::core::remote::is_remote(&self.project().map(|p| p.root.clone()).unwrap_or_default()) { "Asking the other machine…" } else { "Looking for the helpers…" }).into_any_element() };
        if let Some(e) = v["error"].as_str() { return div().py(px(10.)).text_size(px(13.)).text_color(t.red).child(e.to_string()).into_any_element() }
        let off = self.saved.settings.lsp_off.clone(); let on_all = self.saved.settings.lsp_on.clone();
        // the languages of the open files first (the ones in use), then the rest in Tern's order
        let used: HashSet<&'static str> = self.editors.docs.keys().filter_map(|p| lsp::lang_info(p)).map(|i| i.group).collect();
        let mut list = v.as_array().cloned().unwrap_or_default();
        list.sort_by_key(|r| !used.contains(r["group"].as_str().unwrap_or("")));
        let rows = list.into_iter().map(|r| {
            let g = r["group"].as_str().unwrap_or("").to_string();
            // (0.9.1) Ruff: off where the project does not configure it, unless turned on for all
            let auto_off = r["auto_off"] == true && !on_all.contains(&g) && !off.contains(&g);
            let is_off = off.contains(&g) || auto_off;
            let inst = &r["install"];
            let state: (String, gpui_kit::Hsla) = if auto_off { ("off here: no Ruff config in this project".into(), t.fa) }
                else if is_off { ("off".into(), t.fa) }
                else if inst["state"] == "running" { (inst["step"].as_str().unwrap_or("setting up…").to_string(), t.amber) }
                else if r["found"].is_string() { ("installed".into(), t.green) }
                else if inst["state"] == "failed" { (inst["error"].as_str().unwrap_or("the set-up failed").to_string(), t.red) }
                else if r["missing"].as_str().is_some_and(|m| m.starts_with("not-needed")) { ("only in Laravel projects (artisan)".into(), t.fa) }
                else if r["missing"].as_str().is_some_and(|m| !m.starts_with("not-installed")) { (r["missing"].as_str().unwrap_or("").to_string(), t.red) }
                // (0.18.2) every one is asked first, on a card when a file of the language opens
                else { (crate::core::lsp_recipes::download_words(&g).map_or("not installed".into(), |w| format!("not installed: {w}")), t.mu) };
            let can_install = !is_off && !r["found"].is_string() && inst["state"] != "running" && lsp::installable(&g) && !r["missing"].as_str().is_some_and(|m| m.starts_with("not-needed")) && r["old"] != true;
            let (g1, g2) = (g.clone(), g.clone());
            div().flex().flex_col().gap(px(3.)).border_b_1().border_color(t.bd).py(px(8.))
                .child(div().flex().items_center().gap(px(10.))
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(14.)).text_color(t.tx).child(format!("{} · {}", r["language"].as_str().unwrap_or(""), r["label"].as_str().unwrap_or(""))))
                        .child(div().relative().child(probe(format!("lsp-state-{g}"))).flex().items_center().gap(px(6.)).text_size(px(12.5)).text_color(state.1).child(div().size(px(7.)).flex_none().rounded(px(4.)).bg(state.1)).child(div().flex_1().min_w_0().child(state.0))))
                    .when(can_install, |d| d.child(primary(t).id(SharedString::from(format!("inst-{g}"))).relative().child(probe(format!("inst-{g}"))).flex().items_center().child("Install").on_click(cx.listener(move |w, _, _, cx| w.install_helper(&g1, cx)))))
                    .when(inst["state"] == "running", |d| { let g3 = g.clone(); d.child(ghost(t).id(SharedString::from(format!("cancel-{g}"))).relative().child(probe(format!("cancel-{g}"))).flex().items_center().child("Cancel").on_click(cx.listener(move |w, _, _, cx| w.cancel_helper_setup(&g3, cx)))) })
                    .child(div().id(SharedString::from(format!("lsp-off-{g}"))).relative().child(probe(format!("lsp-off-{g}"))).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).bg(t.island2).text_color(if is_off { t.mu } else { t.tx })
                        .child(if is_off { "Off" } else { "On" }).on_click(cx.listener(move |w, _, _, cx| { w.set_helper_off(&g2, !is_off, cx); }))))
                .child(div().text_size(px(12.)).text_color(t.fa).child(format!("Memory: {}", r["note"].as_str().unwrap_or(""))))
                .when_some(r["why"].as_str().map(str::to_string), |d, why| d.child(div().text_size(px(12.)).text_color(t.mu).child(why)))
        }).collect::<Vec<_>>();
        div().flex().flex_col().children(rows).into_any_element()
    }

    // ------------------------------------------------------------------------------------------- commands
    /// Find Usages: the language helper's answer; without one (or none here yet), the name as whole-word text
    /// matches in the project's files, labelled so.
    pub fn find_usages(&mut self, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let (text, off) = { let s = st.read(cx); (s.text().clone(), s.cursor()) };
        let word = word_at(&text, off);
        let pos = lsp_pos(&text, off); let (ask, t, wd) = (Ask::new(&self.lsp, &root, path, What::Usages, &self.lsp_tx), crate::ui::lspui::text_now(&text), word.clone());
        let ask = cx.background_spawn(async move { ask.places(&t, pos.line, pos.character, &wd).await });
        cx.spawn_in(window, async move |w, cx| {
            let r = ask.await;
            let _ = w.update_in(cx, |w, window, cx| match r {
                Err(e) => w.flash(&e, cx),
                Ok(Found::Reading(r)) => w.flash(&r, cx),
                Ok(Found::Nothing) => w.flash(&format!("No usages found for “{word}”"), cx),
                Ok(Found::Places { list, by, part }) => { let what = if by == By::Name { format!("Text matches for “{word}” (no language helper answered): every whole-word “{word}” in the project") } else { "usages".into() }; w.show_places(&what, as_spots(list), window, cx); if part { w.flash("Reading project… there may be more", cx); } }
            });
        }).detach();
    }
    /// Go to Type Declaration (the language helper's `typeDefinition`).
    pub fn goto_type(&mut self, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) { self.goto_what(What::Type, "type declaration", path, st, window, cx) }
    /// Go to Implementation: asked of the helper that knows implementations best, where a language has two.
    pub fn goto_implementation(&mut self, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) { self.goto_what(What::Implementation, "implementation", path, st, window, cx) }
    /// One place opens, several are listed, none is said.
    fn goto_what(&mut self, what: What, name: &'static str, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        if lsp::lang_info(path).is_none() { self.flash("No language helper for this file (see Settings → Language servers)", cx); return }
        let (text, off) = { let s = st.read(cx); (s.text().clone(), s.cursor()) };
        let pos = lsp_pos(&text, off); let (ask, t) = (Ask::new(&self.lsp, &root, path, what, &self.lsp_tx), crate::ui::lspui::text_now(&text));
        let ask = cx.background_spawn(async move { match ask.places(&t, pos.line, pos.character, "").await? { Found::Reading(r) => Err(r), f => Ok(as_spots(f.list())) } });
        cx.spawn_in(window, async move |w, cx| {
            let r = ask.await;
            let _ = w.update_in(cx, |w, window, cx| match r {
                Err(e) => w.flash(&e, cx),
                Ok(s) if s.is_empty() => w.flash(&format!("No {name} found here"), cx),
                Ok(s) if s.len() == 1 => { let (p, l, c) = s[0].clone(); w.nav_record(cx); w.jump_to(&p, Jump::At(l as usize + 1, c), window, cx); }
                Ok(s) => w.show_places(&format!("{name}s"), s, window, cx),
            });
        }).detach();
    }
    /// Show Context Actions (⌥⏎ / ⌘.): the language helper's quick fixes and refactorings at the cursor, in the
    /// editor's own menu (gpui-component's code actions).
    pub fn context_actions(&mut self, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        if lsp::lang_info(path).is_none() { self.flash("No language helper for this file: no quick fixes here", cx); return }
        if self.lsp.server(&root, path, &self.lsp_tx).is_none() { let t = if self.lsp.starting(&root, path) { "The language helper is starting… try again in a moment" } else { "The language helper is not running for this file (see the status bar)" }; self.flash(t, cx); return }
        st.update(cx, |s, cx| s.focus(window, cx));
        window.dispatch_action(Box::new(gpui_component::input::ToggleCodeActions), cx);
    }
    /// Reformat Code: the project's formatter (Pint, Prettier, ruff, rustfmt) when it has one; else the language
    /// helper's formatting when it can (gopls, clangd, jdtls, Intelephense…); else Tern sets up its formatter.
    pub fn reformat_smart(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let srv = self.lsp.server_of(&path).filter(|s| s.can("documentFormattingProvider"));
        let Some(srv) = srv else { self.reformat_path(path, cx); return };
        let (r2, p2) = (root.clone(), path.clone());
        cx.spawn_in(window, async move |w, cx| {
            // a formatter of the project's own wins (asked where the project is)
            let has = cx.background_executor().spawn(async move {
                if crate::core::remote::is_remote(&p2) { crate::core::remote::call(&p2, "formatter_here", json!({"root": r2, "path": p2})).ok().is_some_and(|v| !v.is_null()) }
                else { crate::core::files::formatters::formatter_for(std::path::Path::new(&r2), std::path::Path::new(&p2)).is_some() }
            }).await;
            let _ = w.update_in(cx, |w, window, cx| { if has { w.reformat_path(path, cx); } else { w.format_with_helper(path, srv, window, cx); } });
        }).detach();
    }
    fn format_with_helper(&mut self, path: String, srv: Arc<lsp::Server>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) else { return };
        let Some(info) = lsp::lang_info(&path) else { return };
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let label = srv.label;
        let t0 = st.read(cx).text().to_string();
        cx.spawn_in(window, async move |w, cx| {
            // (0.9.1 review) the file's own indentation (.editorconfig, else its lines), read where the project is
            let (r2, p2) = (root.clone(), path.clone());
            let indent = cx.background_executor().spawn(async move { crate::ui::runui::indent_of(&r2, &p2, &t0) }).await;
            let Ok(Some((rx, v0))) = w.update(cx, |w, cx| {
                let text = w.editors.docs.get(&path)?.state.read(cx).text().to_string();
                srv.sync(&path, info.lang_id, &text);
                let v0 = srv.version_of(&path).map(|v| v as i64);
                Some((srv.request("textDocument/formatting", json!({"textDocument": {"uri": lsp::uri_of(&path)}, "options": indent.options()})), v0))
            }) else { return };
            let r = rx.await;
            let _ = w.update_in(cx, |w, window, cx| match r {
                // (0.9.1 review) typed meanwhile: the edits were made for an older text, never applied
                Ok(Ok(_)) if !w.editors.docs.get(&path).is_some_and(|d| w.lsp.edit_fits(&path, &d.state.read(cx).text().to_string(), v0)) => w.flash(lsp::STALE_EDIT, cx),
                Ok(Ok(v)) => { let edits: Vec<lsp_types::TextEdit> = serde_json::from_value(v).unwrap_or_default(); let n = if edits.is_empty() { 0 } else { w.edit_buffer(&path, &edits, window, cx) }; w.flash(&if n == 0 { format!("Already formatted ({label})") } else { format!("Formatted with {label}") }, cx); }
                Ok(Err(e)) => w.flash(&e, cx),
                Err(_) => w.flash("The language helper stopped", cx),
            });
        }).detach();
    }
    /// (0.9.1 review) Whether a helper's workspace edit fits the open editors' texts (lsp::Hub::edit_fits for every
    /// open file it changes).
    pub fn lsp_edit_fits(&self, edit: &Value, cx: &gpui_kit::App) -> bool {
        lsp::edit_versions(edit).into_iter().all(|(f, v)| match self.editors.docs.get(&f) { Some(d) => self.lsp.edit_fits(&f, &d.state.read(cx).text().to_string(), v), None => true })
    }
    /// A workspace edit (a quick fix): how many places of open files changed at once (`edit_project`).
    pub fn apply_workspace_edit(&mut self, edit: &Value, window: &mut Window, cx: &mut Context<Self>) -> usize { self.edit_project(edit, "", window, cx, |_, _, _| {}) }
    /// A helper's changes in the project (a rename, a quick fix, `workspace/applyEdit`, a moved file's imports): open files in
    /// their editor (unsaved edits kept), the others and the files made, renamed or deleted where the project is
    /// (core/lsp_edit.rs). All of it or nothing, and one Undo for all of it. `done` hears what really became of it.
    pub fn edit_project(&mut self, edit: &Value, said: &str, window: &mut Window, cx: &mut Context<Self>, done: impl FnOnce(Result<usize, String>, &mut Self, &mut Context<Self>) + 'static) -> usize {
        // (0.9.1 review) edits made for an older text than the editor's would corrupt the file: none is applied
        if !self.lsp_edit_fits(edit, cx) { self.flash(lsp::STALE_EDIT, cx); done(Err(lsp::STALE_EDIT.into()), self, cx); return 0 }
        let plan = lsp_edit::plan(edit); let root = self.root();
        let (open, far): (Vec<_>, Vec<_>) = plan.texts.into_iter().partition(|(f, _)| self.editors.docs.contains_key(f));
        let mut n = 0; let mut mine: Vec<(String, String, String)> = vec![]; let text = |w: &Self, f: &str, cx: &Context<Self>| w.editors.docs.get(f).map(|d| d.state.read(cx).text().to_string()).unwrap_or_default();
        for (f, e) in open { let was = text(self, &f, cx); n += self.edit_buffer(&f, &e, window, cx); let now = text(self, &f, cx); mine.push((f, was, now)); }
        let places = |n: usize| format!("{n} place{}", if n == 1 { "" } else { "s" });
        let rest = lsp_edit::Plan { texts: far, files: plan.files }; let said = said.to_string();
        if rest.is_empty() {
            if !said.is_empty() { let t = format!("{said} ({})", places(n)); if mine.len() > 1 { self.flash_with_undo(&t, Undo::Edit { root, token: None, open: mine }, cx); } else { self.flash(&t, cx); } }
            done(Ok(n), self, cx); return n
        }
        let files = rest.texts.len() + rest.files.len() + mine.len();
        cx.spawn_in(window, async move |w, cx| {
            let (r2, root2) = (root.clone(), root.clone());
            let r = cx.background_executor().spawn(async move { lsp_edit::apply(&r2, &rest) }).await;
            let _ = w.update_in(cx, |w, window, cx| match r {
                // nothing was changed on disk: the editors go back too
                Err(e) => { w.texts_back(mine, window, cx); w.flash(&e, cx); done(Err(e), w, cx); }
                Ok(a) => {
                    w.files_followed(&a.moved, &a.made, &a.gone, cx);
                    for m in mine.iter_mut() { if let Some((_, to)) = a.moved.iter().find(|x| x.0 == m.0) { m.0 = to.clone(); } }
                    let all = n + a.places; let what = if said.is_empty() { "Changed" } else { &said }; let t = format!("{what} ({}, {files} file{})", places(all), if files == 1 { "" } else { "s" });
                    if a.undo.is_some() { w.flash_with_undo(&t, Undo::Edit { root: root2, token: a.undo, open: mine }, cx); } else { w.flash(&t, cx); }
                    done(Ok(all), w, cx);
                }
            });
        }).detach();
        n
    }
    /// Files moved or renamed in Tern (from, to): a language helper that keeps the imports right is asked first, and its changes and
    /// the move are one step with one Undo. No such helper (or none has changes): `plain`, as ever. `done` hears of the first way.
    pub(crate) fn move_with_helpers(&mut self, moves: Vec<(String, String)>, said: &'static str, cx: &mut Context<Self>, plain: impl FnOnce(&mut Self, &mut Context<Self>) + 'static, done: impl FnOnce(Result<(), String>, &mut Self, &mut Context<Self>) + 'static) {
        let root = self.root(); let pre = format!("{root}/");
        let list: Vec<(String, String, bool)> = moves.iter().map(|(a, b)| (a.clone(), b.clone(), self.is_dir(a))).collect();
        let ask = if moves.iter().all(|(a, b)| a.starts_with(&pre) && b.starts_with(&pre)) { self.lsp.will_rename(&root, &list) } else { None };
        let Some(ask) = ask else { return plain(self, cx) };
        cx.spawn(async move |w, cx| {
            let got = cx.background_executor().spawn(async move { ask() }).await;
            let _ = w.update(cx, |w, cx| {
                let Some(mut edit) = got else { return plain(w, cx) };
                let mut dc = edit["documentChanges"].as_array().cloned().unwrap_or_default();
                dc.extend(moves.iter().map(|(a, b)| json!({"kind": "rename", "oldUri": lsp::uri_of(a), "newUri": lsp::uri_of(b)}))); edit["documentChanges"] = Value::Array(dc);
                w.lang.edits.push(HelperEdit { edit, said, then: Box::new(move |r, w, cx| { if r.is_ok() { w.files.sel = moves.into_iter().map(|x| x.1).collect(); } done(r.map(|_| ()), w, cx) }) }); Self::helpers_soon(cx);
            });
        }).detach();
    }
    /// Files a helper's edit moved, made or deleted: tabs and tree follow.
    fn files_followed(&mut self, moved: &[(String, String)], made: &[String], gone: &[String], cx: &mut Context<Self>) {
        for (a, b) in moved { self.files_moved(a, b, cx); }
        if !gone.is_empty() { self.files_deleted(gone, cx); }
        let dirs: Vec<String> = moved.iter().flat_map(|(a, b)| [a, b]).chain(made).chain(gone).filter_map(|p| p.rsplit_once('/').map(|x| x.0.to_string())).collect();
        if !dirs.is_empty() { self.reload_dirs(&dirs); }
        self.reload_clean(cx); self.refresh_git(); cx.notify();
    }
    /// Editors back to the text they had (path, before, after); one changed again since is left. How many were left.
    fn texts_back(&mut self, list: Vec<(String, String, String)>, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let mut left = 0;
        for (f, was, now) in list {
            // (its tab was not shown since: the text waits for it)
            if self.editors.carry.get(&f) == Some(&now) { self.editors.carry.insert(f, was); continue }
            if self.editors.docs.get(&f).is_none_or(|d| d.state.read(cx).text().to_string() != now) { left += 1; continue }
            if let Some(e) = lsp::text_change(&now, &was).and_then(|c| serde_json::from_value::<lsp_types::TextEdit>(json!({"range": c["range"], "newText": c["text"]})).ok()) { self.edit_buffer(&f, &[e], window, cx); }
        }
        left
    }
    /// Undo in the message after `edit_project`: files and texts back, all at once.
    pub fn edit_undo(&mut self, root: String, token: Option<u64>, mut open: Vec<(String, String, String)>, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |w, cx| {
            let r = cx.background_executor().spawn(async move { token.map_or(Ok(Default::default()), |t| lsp_edit::undo(&root, t)) }).await;
            let _ = w.update_in(cx, |w, window, cx| match r {
                Err(e) => w.flash(&e, cx),
                Ok((moved, mut left)) => {
                    w.files_followed(&moved, &[], &[], cx);
                    for m in open.iter_mut() { if let Some((_, to)) = moved.iter().find(|x| x.0 == m.0) { m.0 = to.clone(); } }
                    let k = w.texts_back(open, window, cx); if k > 0 { left.push(format!("{k} open")); }
                    w.flash(&if left.is_empty() { "Put back".to_string() } else { format!("Put back; changed again since and left: {}", left.join(", ")) }, cx);
                }
            });
        }).detach();
    }
    /// `window/showDocument`: a web page in the browser, a file in its tab at its place. Whether it was shown.
    fn show_for_helper(&mut self, p: &Value, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let uri = p["uri"].as_str().unwrap_or("");
        if uri.starts_with("https://") || uri.starts_with("http://") { cx.open_url(uri); return true }
        if !uri.starts_with("file://") || p["external"] == true { return false }
        let f = lsp::path_of(uri); if !crate::core::remote::is_remote(&f) && !std::path::Path::new(&f).is_file() { return false }
        let at = &p["selection"]["start"]; self.nav_record(cx);
        self.jump_to(&f, Jump::At(at["line"].as_u64().unwrap_or(0) as usize + 1, at["character"].as_u64().unwrap_or(0) as u32), window, cx); true
    }
}

impl Workspace {
    // ------------------------------------------------------------------------------------------- call hierarchy
    /// Call Hierarchy (⌃⌥H, VS Code's ⇧⌥H; Go → Call Hierarchy; Find Action): the function at the cursor, who calls it
    /// (Incoming Calls) or what it calls (Outgoing Calls), each level opened by a tap, a tap on a row goes there. Asked
    /// of the file's language helper (`textDocument/prepareCallHierarchy`, `callHierarchy/incomingCalls`,
    /// `outgoingCalls`); a project on another machine: its helper there.
    pub fn hierarchy(&mut self, types: bool, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(info) = lsp::lang_info(path) else { self.flash("No language helper for this file", cx); return };
        let (method, cap, what) = if types { ("textDocument/prepareTypeHierarchy", "typeHierarchyProvider", "type hierarchy") } else { ("textDocument/prepareCallHierarchy", "callHierarchyProvider", "call hierarchy") };
        let Some(soon) = self.lsp.soon_for(&root, path, method, &self.lsp_tx) else { self.flash("The language helper is not running for this file (see the status bar)", cx); return };
        let (text, off) = { let s = st.read(cx); (s.text().clone(), s.cursor()) };
        let pos = lsp_pos(&text, off); let (t, p) = (crate::ui::lspui::text_now(&text), path.to_string());
        let ask = cx.background_spawn(async move {
            let Some(srv) = soon.get().await else { return Err("The language helper did not start".to_string()) };
            if !srv.can(cap) { return Err(format!("{} has no {what}", srv.label)) }
            let v = srv.ask(&p, info.lang_id, &t, method, json!({"textDocument": {"uri": lsp::uri_of(&p)}, "position": {"line": pos.line, "character": pos.character}})).await?;
            Ok((srv, v.as_array().cloned().unwrap_or_default()))
        });
        cx.spawn_in(window, async move |w, cx| {
            let r = ask.await;
            let _ = w.update_in(cx, |w, window, cx| match r {
                Err(e) => w.flash(&e, cx),
                Ok((_, items)) if items.is_empty() => w.flash(if types { "No type here: put the cursor on a class or type name" } else { "No function here: put the cursor on a function or method name" }, cx),
                Ok((srv, items)) => {
                    let name = items[0]["name"].as_str().unwrap_or("").to_string();
                    let mut tree = CallTree { types, incoming: true, roots: items, rows: vec![], srv, next: 0, name };
                    tree.reset(true);
                    w.lang.calls = Some(tree);
                    w.open_overlay("callhier", window, cx);
                    // the first level at once
                    let n = w.lang.calls.as_ref().map(|c| c.rows.len()).unwrap_or(0);
                    for i in (0..n).rev() { w.calls_toggle(i, cx); }
                }
            });
        }).detach();
    }
    /// Incoming Calls or Outgoing Calls (the toggle in its header).
    pub fn calls_direction(&mut self, incoming: bool, cx: &mut Context<Self>) {
        let Some(c) = self.lang.calls.as_mut() else { return };
        if c.incoming == incoming { return }
        c.reset(incoming);
        if let Some(o) = self.overlay.as_mut() { o.sel = 0; }
        let n = c.rows.len();
        for i in (0..n).rev() { self.calls_toggle(i, cx); }
        self.redraw(OVER, cx);
    }
    /// A row opens (its callers or callees asked for) or closes.
    pub fn calls_toggle(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(c) = self.lang.calls.as_mut() else { return };
        let Some(r) = c.rows.get(i).cloned() else { return };
        if r.loading || r.leaf { return }
        if r.open {
            let end = c.rows[i + 1..].iter().position(|x| x.depth <= r.depth).map(|k| i + 1 + k).unwrap_or(c.rows.len());
            c.rows.drain(i + 1..end); c.rows[i].open = false; self.redraw(OVER, cx); return
        }
        c.rows[i].loading = true;
        let (srv, incoming, id, types) = (c.srv.clone(), c.incoming, r.id, c.types);
        let rx = srv.request(match (types, incoming) { (false, true) => "callHierarchy/incomingCalls", (false, false) => "callHierarchy/outgoingCalls", (true, true) => "typeHierarchy/subtypes", (true, false) => "typeHierarchy/supertypes" }, json!({"item": r.item}));
        cx.spawn(async move |w, cx| {
            let got = rx.await;
            let _ = w.update(cx, |w, cx| {
                let Some(c) = w.lang.calls.as_mut() else { return };
                // (the tree changed meanwhile: another direction, closed)
                if c.incoming != incoming { return }
                let Some(i) = c.rows.iter().position(|x| x.id == id) else { return };
                c.rows[i].loading = false;
                let list = match got { Ok(Ok(v)) => v.as_array().cloned().unwrap_or_default(), Ok(Err(e)) => { w.flash(&e, cx); return } Err(_) => vec![] };
                let depth = c.rows[i].depth + 1;
                let kids: Vec<CallRow> = list.into_iter().filter_map(|x| { let it = if types { x.clone() } else { x[if incoming { "from" } else { "to" }].clone() }; if it.is_null() { return None } let from = x["fromRanges"].as_array().cloned().unwrap_or_default(); Some((it, from)) }).collect::<Vec<_>>().into_iter().map(|(it, from)| c.row(it, depth, from)).collect();
                if kids.is_empty() { c.rows[i].leaf = true; } else { c.rows[i].open = true; }
                let at = i + 1; c.rows.splice(at..at, kids);
                w.redraw(OVER, cx);
            });
        }).detach();
        self.redraw(OVER, cx);
    }
    /// A row's place: a caller at its call (incoming), a callee or the function itself at its definition.
    fn calls_place(c: &CallTree, r: &CallRow) -> Option<Spot> {
        let uri = r.item["uri"].as_str()?;
        let at = if c.incoming && r.depth > 0 { r.from.first().map(|f| &f["start"]) } else { None }.unwrap_or(&r.item["selectionRange"]["start"]);
        Some((lsp::path_of(uri), at["line"].as_u64().unwrap_or(0) as u32, at["character"].as_u64().unwrap_or(0) as u32))
    }
    pub fn calls_go(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spot) = self.lang.calls.as_ref().and_then(|c| c.rows.get(i).and_then(|r| Self::calls_place(c, r))) else { return };
        self.overlay = None;
        self.nav_record(cx);
        let (p, l, ch) = spot;
        self.jump_to(&p, Jump::At(l as usize + 1, ch), window, cx);
        cx.notify();
    }
    fn calls_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let Some(c) = self.lang.calls.as_ref() else { return div().into_any_element() };
        let (incoming, types) = (c.incoming, c.types);
        let seg = |id: &'static str, label: &'static str, on: bool, inc: bool| div().id(id).relative().child(probe(id)).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM)
            .when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(label).on_click(cx.listener(move |w, _, _, cx| w.calls_direction(inc, cx)));
        let ways = div().flex().items_center().p(px(2.)).rounded(px(9.)).bg(t.island2).child(seg("ch-incoming", if types { "Subtypes" } else { "Incoming Calls" }, incoming, true)).child(seg("ch-outgoing", if types { "Supertypes" } else { "Outgoing Calls" }, !incoming, false));
        let (title, empty) = (format!("{} Hierarchy — {}", if types { "Type" } else { "Call" }, c.name), c.rows.iter().all(|r| r.leaf) && c.rows.len() == c.roots.len());
        let tt = *t;
        let rows = long_column("ch-list", c.rows.len(), 30., cx.processor(move |w: &mut Workspace, i: usize, _window, cx| {
            let t = &tt; let sel = w.overlay.as_ref().map(|o| o.sel).unwrap_or(0);
            let Some((c, r)) = w.lang.calls.as_ref().and_then(|c| Some((c, c.rows.get(i)?))) else { return div().into_any_element() };
            let name = r.item["name"].as_str().unwrap_or("").to_string();
            let detail = r.item["detail"].as_str().unwrap_or("").to_string();
            let file = r.item["uri"].as_str().map(lsp::path_of).unwrap_or_default();
            let rel = file.strip_prefix(&format!("{root}/")).unwrap_or(&file).to_string();
            let line = Self::calls_place(c, r).map(|s| s.1 + 1).unwrap_or(1);
            let tri = if r.loading { "…" } else if r.leaf { " " } else if r.open { "▾" } else { "▸" };
            let calls = if r.from.len() > 1 { format!(" · {} calls", r.from.len()) } else { String::new() };
            div().id(SharedString::from(format!("ch-row-{i}"))).relative().child(probe(format!("ch-row-{i}"))).w_full().h(px(30.)).flex_none().flex().items_center().gap(px(6.)).pr(px(10.)).pl(px(6. + 16. * r.depth as f32)).rounded(px(8.)).cursor_pointer()
                .when(i == sel, |d| d.bg(t.sel)).hover(|s| s.bg(t.hover))
                // the triangle opens a level (a tap: no keys needed)
                .child(div().id(SharedString::from(format!("ch-x-{i}"))).relative().child(probe(format!("ch-x-{i}"))).w(px(20.)).h(px(24.)).flex().items_center().justify_center().text_color(t.mu)
                    .child(tri).on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.calls_toggle(i, cx); })))
                .child(letter(sym_kind(r.item["kind"].as_u64().unwrap_or(12)), t))
                .child(div().flex_none().text_size(px(13.5)).child(name))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(t.fa).child(format!("{}{calls}", if detail.is_empty() { String::new() } else { format!("  {detail}") })))
                .child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(format!("{rel}:{line}")))
                .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { if o.sel != i { o.sel = i; w.redraw(OVER, cx); } } }))
                .on_click(cx.listener(move |w, _, window, cx| w.calls_go(i, window, cx))).into_any_element()
        }), window, cx).selected(self.overlay.as_ref().map(|o| o.sel).unwrap_or(0), window).w_full().p(px(6.));
        div().w(fit_w(680.)).max_h(crate::ui::overlays::ov_max(620.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().min_h(px(48.)).flex_none().flex().flex_wrap().items_center().gap(px(10.)).px(px(16.)).py(px(6.)).border_b_1().border_color(t.bd)
                .child(div().flex_1().min_w(px(160.)).font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis().child(title))
                .child(ways)
                .child(kbd(t, "esc")))
            .child(rows)
            .when(empty, |d| d.child(div().px(px(16.)).pb(px(12.)).text_size(px(13.)).text_color(t.mu).child(match (types, incoming) { (false, true) => "Nothing calls it.", (false, false) => "It calls nothing.", (true, true) => "Nothing is made of it.", (true, false) => "It is made of nothing else." })))
            .into_any_element()
    }

    // ------------------------------------------------------------------------------------------- inlay hints
    /// A big file asks inlay hints for the rows it shows (and around them): scrolled past them, it asks again.
    fn hints_follow_scroll(&mut self, cx: &mut Context<Self>) {
        if !self.saved.settings.inlay_hints { return }
        let Some(path) = self.project().and_then(|p| p.active.clone()) else { return };
        let (Some(rows), Some(st)) = (self.lang.hint_rows.get(&path).cloned(), self.editors.docs.get(&path).map(|d| d.state.clone())) else { return };
        self.lang.hint_rows.retain(|p, _| self.editors.docs.contains_key(p));
        let Some((a, b)) = rows.get() else { return };
        let s = st.read(cx);
        if s.text().lines_len() <= crate::ui::lspui::HINT_ALL_ROWS { return }
        let Some(shown) = s.visible_row_range() else { return };
        if shown.start < a || shown.end > b { rows.set(None); st.update(cx, |s, cx| s.refresh(cx)); }
    }

    // ------------------------------------------------------------------------------------------- runtimes
    /// (0.9.1) The project's running helpers whose runtime choice changed (Settings → Runtimes here, Claude's
    /// tern_runtimes): asked where the project is, off the window's thread, at once after a change made here and every
    /// 20 seconds while helpers run.
    fn rt_check(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let rev = crate::core::runtimes::REV.load(std::sync::atomic::Ordering::Relaxed);
        if self.lang.rt_pending || (rev == self.lang.rt_rev && self.lang.rt_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(20))) { return }
        if self.lsp.running(&root).is_empty() { self.lang.rt_ask.clear(); self.lang.rt_at = Some(std::time::Instant::now()); return }
        self.lang.rt_pending = true; self.lang.rt_rev = rev;
        let hub = self.lsp.clone();
        cx.spawn(async move |w, cx| {
            let r2 = root.clone();
            let ch = cx.background_executor().spawn(async move { hub.runtime_changes(&r2) }).await;
            let _ = w.update(cx, |w, cx| {
                w.lang.rt_pending = false; w.lang.rt_at = Some(std::time::Instant::now());
                let ask: Vec<lsp::RtChange> = ch.into_iter().filter(|c| w.lang.rt_later.get(&c.key) != Some(&c.value)).collect();
                if ask != w.lang.rt_ask { w.lang.rt_ask = ask; cx.notify(); }
            });
        }).detach();
    }
    /// "Restart Eclipse JDT LS to use JDK 21?" above the editor, with Restart and Later.
    pub fn restart_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let root = self.project()?.root.clone();
        let c = self.lang.rt_ask.iter().find(|c| c.key.starts_with(&format!("{root}::")))?.clone();
        let (k1, k2, v2) = (c.key.clone(), c.key.clone(), c.value.clone());
        Some(div().id("lh-restart").relative().child(probe("lh-restart")).flex_none().flex().flex_wrap().items_center().gap(px(10.)).px(px(16.)).py(px(6.)).text_size(px(12.5)).border_b_1().border_color(t.bd).bg(t.blue.opacity(0.08))
            .child(div().flex_1().min_w(px(160.)).text_color(t.tx).child(format!("Restart {} to use {}?", c.label, c.runtime)))
            .child(primary(t).id("lh-restart-go").relative().child(probe("lh-restart-go")).flex().items_center().child("Restart").on_click(cx.listener(move |w, _, window, cx| w.restart_helper(&k1, window, cx))))
            .child(ghost(t).id("lh-restart-later").relative().child(probe("lh-restart-later")).flex().items_center().child("Later").on_click(cx.listener(move |w, _, _, cx| { w.lang.rt_later.insert(k2.clone(), v2.clone()); w.lang.rt_ask.retain(|x| x.key != k2); w.redraw(CENTER, cx); })))
            .into_any_element())
    }
    /// Restart a helper (the card's Restart): stopped, then started again for the open files of its language, with
    /// the runtime chosen now.
    pub fn restart_helper(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let Some((root, group)) = crate::core::lsp_project::parts(key).map(|(r, _, g)| (r.to_string(), g.to_string())) else { return };
        let label = self.lsp.servers.lock().unwrap().get(key).map(|s| s.label).unwrap_or("The language helper");
        self.lsp.stop_key(key); self.lsp_status.remove(key);
        self.lang.rt_ask.retain(|x| x.key != key); self.lang.rt_later.remove(key);
        let pre = format!("{}/", root.trim_end_matches('/'));
        let open: Vec<String> = self.editors.docs.keys().filter(|p| p.starts_with(&pre) && (lsp::lang_info(p).is_some_and(|i| i.group == group) || lsp::extra_info(&crate::core::lsp_project::known(lsp::lang_info(p).map_or("", |i| i.group), &root, p), p).iter().any(|i| i.group == group))).cloned().collect();
        for p in open { if let Some(st) = self.editors.docs.get(&p).map(|d| d.state.clone()) { self.attach_lsp(&p, &st, cx); } }
        self.flash(&format!("Restarting {label}…"), cx);
        cx.notify();
    }
}

/// The word at an offset (or just before it).
pub fn word_at(text: &Rope, off: usize) -> String {
    text.word_range(off.min(text.len())).or_else(|| text.word_range(off.saturating_sub(1))).map(|r| text.slice(r).to_string()).unwrap_or_default()
}
