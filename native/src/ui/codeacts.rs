//! (0.18.2) Commands on code (core/codeacts.rs has the logic without the window): Generate, Implement / Override Methods, Extract
//! Method / Variable, Inline and Move are the language engine's own actions, picked out of its list by what they do; Go to Super,
//! Safe Delete and Copy Reference ask like every other "where is it" (ui/gotoui.rs); Complete Statement, Start New Line and Next /
//! Previous Method need no engine. And the Structure panel under the file tree. Each is in a menu and in Find Action too.
use crate::core::codeacts::{self as ca, Family};
use crate::core::lsp_ask::{self, By, Place, What};
use crate::core::{lsp, lsp_files, outline};
use crate::theme::Theme;
use crate::ui::gotoui::{name_at, Then};
use crate::ui::kit::*;
use crate::ui::lspui::{as_spots, text_now, Jump};
use crate::ui::parts::TREE;
use crate::ui::shell::Workspace;
use gpui_component::input::{EditorState, Rope, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use ropey::extra::esoterica::ropes_are_instances as same;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// Commands of the code editor (bound like actions::EDITOR_IDS).
pub const EDITOR_IDS: &[&str] = &["Generate", "ImplementMethods", "OverrideMethods", "ExtractMethod", "IntroduceVariable", "Inline", "Move", "SafeDelete", "CopyReference", "GotoSuperMethod", "ShowUsages",
    "EditorCompleteStatement", "EditorStartNewLine", "EditorStartNewLineBefore", "MethodUp", "MethodDown"];

/// What the editor's list of actions was opened for, and what its helpers found (each is asked on its own; the last one to answer
/// says it when none had anything).
pub struct Asked { family: Option<Family>, selected: bool, left: Cell<usize>, found: Cell<bool>, err: RefCell<Option<String>>, path: String }
thread_local! { static NOW: RefCell<Option<Rc<Asked>>> = const { RefCell::new(None) }; }
pub fn asked() -> Option<Rc<Asked>> { NOW.with(|n| n.borrow().clone()) }
impl Asked {
    pub fn family(&self) -> Option<Family> { self.family }
    #[cfg(test)] pub fn found(&self) -> bool { self.found.get() }
    /// Only the actions that are wanted.
    pub fn wanted(&self, l: Vec<lsp_types::CodeAction>) -> Vec<lsp_types::CodeAction> { match self.family { Some(f) => l.into_iter().filter(|a| f.takes(&a.title, a.kind.as_ref().map_or("", |k| k.as_str()))).collect(), None => l } }
}
/// A helper answered.
pub fn told(a: &Option<Rc<Asked>>, r: &Result<usize, String>, w: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let Some(a) = a else { return }; match r { Ok(n) => if *n > 0 { a.found.set(true); }, Err(e) => { a.err.borrow_mut().get_or_insert(e.clone()); } }
    let left = a.left.get().saturating_sub(1); a.left.set(left); if left > 0 || a.found.get() { return }
    // (Move: what the engine cannot move is a file)
    if a.family == Some(Family::Move) { w.files_open_mover(vec![a.path.clone()], window, cx); return }
    let say = a.err.borrow().clone().unwrap_or_else(|| a.family.map_or("No quick fixes here", |f| f.none(a.selected)).to_string()); w.flash(&say, cx);
}

/// The lines around the cursor, enough for what a command on one line looks at (a file may be large), and where they start.
fn around(text: &Rope, at: usize) -> (String, usize) {
    let row = text.offset_to_point(at.min(text.len())).row; let (a, b) = (text.line_start_offset(row.saturating_sub(300)), text.line_end_offset((row + 300).min(text.lines_len().saturating_sub(1)))); (text.slice(a..b.max(a)).to_string(), a)
}

impl Workspace {
    /// The open editors' texts of this moment.
    pub(crate) fn open_texts(&self, cx: &gpui_kit::App) -> lsp_ask::Open { self.editors.docs.iter().map(|(p, d)| (p.clone(), text_now(d.state.read(cx).text()))).collect() }
    /// A command of this file (actions.rs editor_cmd). False: not one of them.
    pub(crate) fn codeacts_cmd(&mut self, id: &str, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(f) = Family::of(id) { self.family_cmd(f, path, st, window, cx); return true }
        let at = { let s = st.read(cx); s.selected_range().end };
        match id {
            "EditorCompleteStatement" | "EditorStartNewLine" | "EditorStartNewLineBefore" => {
                if st.read(cx).context_menu_capabilities().is_readonly() { return true }
                let (t, from) = around(st.read(cx).text(), at); let here = at - from;
                let (r, s, c) = if id == "EditorCompleteStatement" { ca::complete_statement(path, &t, here) } else { ca::start_new_line(&t, here, id == "EditorStartNewLineBefore") };
                let c = from + c; st.update(cx, |x, cx| { x.set_selected_range(from + r.start..from + r.end, cx); if !s.is_empty() { x.replace(s, window, cx); } x.set_selected_range(c..c, cx); });
            }
            "MethodUp" | "MethodDown" => { let next = id == "MethodDown"; self.outlined(path, st, window, cx, move |w, path, st, items, window, cx| {
                let line = st.read(cx).cursor_position().line + 1; let Some(l) = ca::method_near(&items, line, next) else { return }; let t = st.read(cx).text().slice_line(l as usize - 1).to_string(); let deep = t.chars().take_while(|c| c.is_whitespace()).map(|c| c.len_utf16() as u32).sum();
                w.jump_in(&path, Jump::At(l as usize, deep), window, cx); }); }
            "ShowUsages" => self.go(What::Usages, false, path, st, window, cx),
            // (Go has no classes: what a method implements is the engine's to say)
            "GotoSuperMethod" => if path.ends_with(".go") { self.go(What::Implementation, false, path, st, window, cx) } else if lsp::lang_info(path).is_none() { self.flash("No language helper for this file", cx) } else { let at = st.read(cx).cursor(); self.go_then(What::Definition, Then::Super, at, path, st, window, cx) },
            "SafeDelete" => self.outlined(path, st, window, cx, |w, path, st, items, window, cx| w.safe_delete(path, st, items, window, cx)),
            "CopyReference" => self.outlined(path, st, window, cx, |w, path, st, items, window, cx| w.copy_reference(path, st, items, window, cx)),
            _ => return false,
        }
        true
    }
    /// The engine's actions of one family, in the editor's own list.
    fn family_cmd(&mut self, f: Family, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        if f == Family::Move && (lsp::lang_info(path).is_none() || self.project().is_none_or(|p| self.lsp.server(&p.root, path, &self.lsp_tx).is_none())) { self.files_open_mover(vec![path.to_string()], window, cx); return }
        self.context_actions(Some(f), path, st, window, cx);
    }
    /// The list of actions is about to be opened: for which of them, and how many helpers are asked.
    pub(crate) fn will_ask(&self, family: Option<Family>, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) {
        let (n, selected) = { let s = st.read(cx); (s.lsp().code_action_providers.len(), !s.selected_range().is_empty()) };
        NOW.with(|x| *x.borrow_mut() = Some(Rc::new(Asked { family, selected, left: Cell::new(n), found: Cell::new(false), err: RefCell::new(None), path: path.to_string() })));
    }
    /// The file's structure as it is now, read first when it is not yet (off the window's thread); nothing when the person went on
    /// typing meanwhile.
    fn outlined(&mut self, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>, f: impl FnOnce(&mut Self, String, Entity<EditorState>, Arc<Vec<outline::Item>>, &mut Window, &mut Context<Self>) + 'static) {
        let text = st.read(cx).text().clone(); let kept = self.lang.outlines.borrow().get(path).filter(|o| same(&o.text, &text)).map(|o| o.items.clone());
        if let Some(items) = kept { f(self, path.to_string(), st.clone(), items, window, cx); return }
        let (p, st) = (path.to_string(), st.clone());
        cx.spawn_in(window, async move |w, cx| {
            let (p2, t) = (p.clone(), text.clone()); let items = cx.background_executor().spawn(async move { outline::outline(&p2, &t.to_string()) }).await;
            let _ = w.update_in(cx, |w, window, cx| if same(st.read(cx).text(), &text) { f(w, p, st, Arc::new(items), window, cx) });
        }).detach();
    }

    // -------------------------------------------------------------------------------------------- Safe Delete
    fn safe_delete(&mut self, path: String, st: Entity<EditorState>, items: Arc<Vec<outline::Item>>, window: &mut Window, cx: &mut Context<Self>) {
        let (at, text) = { let s = st.read(cx); (s.selected_range().end, s.text().clone()) }; let row = text.offset_to_point(at).row; let start = text.line_start_offset(row);
        // (the name, or the words before it; its parameters are something else)
        let name = ca::declared(&items, row as u32).and_then(|i| { let line = text.slice_line(row).to_string(); let r = crate::core::editx::all_occurrences(&line, &i.name, true).into_iter().next()?; (at <= start + r.end).then_some(start + r.start) });
        match name { Some(n) => self.go_then(What::Usages, Then::Delete, n, &path, &st, window, cx), None => self.flash("Put the cursor on a name where it is declared", cx) }
    }
    /// Its usages are known: none, and it goes (one Undo brings it back); else they are shown, and it stays until the person says so.
    pub(crate) fn delete_unused(&mut self, path: String, at: usize, word: String, list: Vec<Place>, by: By, window: &mut Window, cx: &mut Context<Self>) {
        let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) else { return }; let text = st.read(cx).text().clone(); let row = text.offset_to_point(at).row as u32;
        let dirty: Vec<(String, lsp::Text)> = self.editors.docs.iter().filter(|(p, _)| **p == path || self.editors.is_dirty(p, cx)).map(|(p, d)| (p.clone(), text_now(d.state.read(cx).text()))).collect(); let root = self.root();
        cx.spawn_in(window, async move |w, cx| {
            let (t, p, name) = (text.clone(), path.clone(), word.clone());
            let r = cx.background_executor().spawn(async move {
                let t = t.to_string(); let items = outline::outline(&p, &t); let it = ca::declared(&items, row).ok_or("The file changed: try again")?; let own = it.line - 1..it.end;
                let mine = |f: &str, l: u32| f == p && own.contains(&l); let mut used: Vec<Place> = if by == By::Name { vec![] } else { list.into_iter().filter(|x| !mine(&x.path, x.line)).collect() }; let sure = !used.is_empty();
                // nothing the engine knows of: the same name as plain text (a template, a string, a language it does not read) may
                // still be one. Not another declaration of that name; open files as the editors have them
                if used.is_empty() {
                    for h in lsp_files::text_usages(&root, &name, 1000)? { let l = h.line.saturating_sub(1); if !dirty.iter().any(|d| d.0 == h.path) && !ca::declares(&h.text, &name) { used.push(Place { path: h.path, line: l, col: h.col }); } }
                    for (f, t) in &dirty { for (l, x) in t.lines().enumerate() { if x.contains(&name) && !mine(f, l as u32) && !ca::declares(x, &name) && let Some(r) = crate::core::editx::all_occurrences(x, &name, true).first() { used.push(Place { path: f.clone(), line: l as u32, col: x[..r.start].encode_utf16().count() as u32 }); } } }
                }
                let whole = ca::whole_declaration(&p, &t, &items, it).ok_or("Its brackets do not match: it is not clear where it ends")?; Ok::<_, String>((whole, used, sure))
            }).await;
            let _ = w.update_in(cx, |w, window, cx| {
                let (range, used, sure) = match r { Ok(x) => x, Err(e) => { w.flash(&e, cx); return } };
                if used.is_empty() { w.delete_lines(&path, &text, range, &word, window, cx); return }
                let n = used.len(); let note = if sure { format!("“{word}” is used in {n} place{}", if n == 1 { "" } else { "s" }) } else { format!("The text “{word}” is in {n} other place{}", if n == 1 { "" } else { "s" }) };
                let (p, t, wd) = (path.clone(), text.clone(), word.clone());
                w.show_places_ask(Some(note), Some(("Delete Anyway", Rc::new(move |w: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| w.delete_lines(&p, &t, range.clone(), &wd, window, cx)))), as_spots(used), window, cx);
            });
        }).detach();
    }
    fn delete_lines(&mut self, path: &str, was: &Rope, lines: Range<u32>, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) else { return }; if !same(st.read(cx).text(), was) { self.flash("The file changed: try again", cx); return }
        let end = |l: u32| if (l as usize) < was.lines_len() { was.line_start_offset(l as usize) } else { was.len() }; let (a, b) = (end(lines.start), end(lines.end));
        st.update(cx, |s, cx| { s.set_selected_range(a..b, cx); s.replace("", window, cx); let a = a.min(s.text().len()); s.set_selected_range(a..a, cx); s.focus(window, cx); });
        self.flash(&format!("“{name}” deleted (⌘Z brings it back)"), cx);
    }

    // -------------------------------------------------------------------------------------------- Copy Reference
    fn copy_reference(&mut self, path: String, st: Entity<EditorState>, items: Arc<Vec<outline::Item>>, window: &mut Window, cx: &mut Context<Self>) {
        let (at, text) = { let s = st.read(cx); (s.selected_range().end, s.text().clone()) }; let row = text.offset_to_point(at).row as u32; let word = name_at(&text, at).map(|r| text.slice(r).to_string()).unwrap_or_default();
        if ca::declared(&items, row).is_some_and(|i| word.is_empty() || i.name == word) { let t = text.to_string(); if let Some(n) = ca::full_name(&self.rel_of(&path), &t, &items, row) { self.copied(n, cx); return } }
        else if !word.is_empty() { self.go_then(What::Definition, Then::Name, at, &path, &st, window, cx); return }
        self.copied(format!("{}:{}", self.rel_of(&path), row + 1), cx);
    }
    /// What the name at the cursor is was found: its full name (a language without such names, or nothing found: this place).
    pub(crate) fn reference_got(&mut self, path: String, at: usize, list: Vec<Place>, _window: &mut Window, cx: &mut Context<Self>) {
        let row = self.editors.docs.get(&path).map_or(0, |d| d.state.read(cx).text().offset_to_point(at).row); let here = format!("{}:{}", self.rel_of(&path), row + 1);
        let Ok([p]) = <[Place; 1]>::try_from(list) else { self.copied(here, cx); return }; let (open, rel) = (self.open_texts(cx), self.rel_of(&p.path));
        cx.spawn(async move |w, cx| {
            let n = cx.background_executor().spawn(async move { let t = lsp_ask::text_of(&p.path, &open)?; ca::full_name(&rel, &t, &outline::outline(&p.path, &t), p.line) }).await;
            let _ = w.update(cx, |w, cx| w.copied(n.unwrap_or(here), cx));
        }).detach();
    }
    fn copied(&mut self, s: String, cx: &mut Context<Self>) { self.flash(&format!("Copied {s}"), cx); cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(s)); }
    /// A file's path in its project.
    fn rel_of(&self, path: &str) -> String { let r = self.root(); path.strip_prefix(&format!("{r}/")).unwrap_or(path).to_string() }

    // -------------------------------------------------------------------------------------------- the Structure panel
    /// Show or hide it (⌘7): under the file tree, which comes with it.
    pub(crate) fn toggle_structure(&mut self, cx: &mut Context<Self>) {
        let win = self.full_of(self.wins.cur_id());
        self.in_ctx(win, |w| { let on = w.saved.layout.structure && w.tree_shown(); w.saved.layout.structure = !on; if !on { w.show_tree(); } w.persist(); }); cx.notify();
    }
    fn structure_file(&self) -> Option<(String, Entity<EditorState>)> { let p = self.project()?.active.clone()?; let st = self.editors.docs.get(&p)?.state.clone(); Some((p, st)) }
    /// Once a frame: the entry at the cursor is another one, or the file is. Looks only at what is known.
    pub(crate) fn structure_frame(&mut self, cx: &mut Context<Self>) {
        if !self.saved.layout.structure || !self.saved.show_tree { return }
        let now = self.structure_file().map(|(p, st)| { let line = st.read(cx).cursor_position().line + 1; let i = self.lang.outlines.borrow().get(&p).and_then(|o| at_line(&o.items, line)); (p, i) });
        if now != self.lang.structure_at { if let Some((_, Some(i))) = &now { self.lang.structure_scroll.scroll_to_item(*i, gpui_kit::ScrollStrategy::Nearest); } self.lang.structure_at = now; self.parts_fresh(TREE); }
    }
    pub(crate) fn structure_panel(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.saved.layout.structure { return None }
        let file = self.structure_file(); let items = match &file { Some((p, st)) => self.outline_of(p, st, cx), None => Some(Arc::new(vec![])) };
        let head = div().h(px(32.)).flex_none().flex().items_center().px(px(14.)).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.mu).child(div().flex_1().child("Structure"))
            .child(div().id("st-close").relative().child(probe("st-close")).flex_none().size(px(24.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer().hover(|s| s.bg(t.hover)).child(icon("x", 11., t.mu)).on_click(cx.listener(|w, _, _, cx| w.toggle_structure(cx))));
        let none = |s: &'static str| div().px(px(14.)).py(px(6.)).text_size(px(12.5)).text_color(t.fa).child(s).into_any_element();
        let body = match items {
            None => none("Reading…"), Some(i) if i.is_empty() => none("Nothing to show"),
            Some(items) => { let (tt, n, path) = (*t, items.len(), file.map(|f| f.0).unwrap_or_default());
                gpui_kit::uniform_list("structure-list", n, cx.processor(move |w: &mut Workspace, r: Range<usize>, _, cx| { let on = w.lang.structure_at.as_ref().filter(|x| x.0 == path).and_then(|x| x.1);
                    r.filter_map(|i| items.get(i).map(|it| { let (p, l, t) = (path.clone(), it.line as usize, &tt);
                        div().id(("st-row", i)).relative().child(probe(format!("st-row-{i}"))).w_full().h(px(26.)).pl(px(10. + 14. * it.depth.min(8) as f32)).pr(px(8.)).flex().items_center().gap(px(6.)).rounded(px(6.)).cursor_pointer().text_size(px(13.)).when(on == Some(i), |d| d.bg(t.sel_soft)).hover(|s| s.bg(t.hover))
                            .child(crate::ui::langui::letter(&it.kind, t)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(it.name.clone()))
                            .on_click(cx.listener(move |w, _, window, cx| { w.nav_record(cx); w.jump_in(&p, Jump::At(l, 0), window, cx); if let Some(d) = w.editors.docs.get(&p) { let s = d.state.clone(); s.update(cx, |s, cx| s.focus(window, cx)); } })).into_any_element() })).collect::<Vec<_>>() }))
                    .track_scroll(&self.lang.structure_scroll).size_full().into_any_element() }
        };
        Some(div().flex_none().flex().flex_col().child(self.resizer(t, "structure", false, cx))
            .child(div().id(SharedString::from("structure-panel")).relative().child(probe("structure-panel")).h(px(self.saved.layout.structure_h)).flex_none().min_h_0().flex().flex_col().child(head).child(div().flex_1().min_h_0().px(px(6.)).pb(px(6.)).child(body))).into_any_element())
    }
}
/// The innermost entry that holds a line.
fn at_line(items: &[outline::Item], line: u32) -> Option<usize> { let last = outline::path_at(items, line).pop()?; items.iter().position(|i| std::ptr::eq(i, last)) }
