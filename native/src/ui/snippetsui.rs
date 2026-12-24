//! Snippets in the editor (core/snippets.rs has the sets and the expansion): offered in completion next to the language
//! server's items, expanded by Tab after a prefix, listed by Insert Live Template (⌘J), and Surround With
//! (⌘⌥T) wraps the selection. Inside a snippet Tab / ⇧Tab go from place to place (the places of one number are typed
//! together), Esc ends it; a place with choices shows them to tap. Settings → Snippets: your own, per language.
#[allow(unused_imports)] use crate::ui::parts::{CENTER, OVER};
use crate::core::snippets::{self, Ctx, Expansion, Snippet, Stop, UserSnippet};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::input::{CompletionProvider, EditorState, Input, InputEditsEvent, InputEvent, InputState, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, Rope, RopeExt, Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription, Task, Window};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

gpui_kit::actions!(snip, [PkUp, PkDown, PkEnter, PkEsc]);
pub fn bind_keys(cx: &mut App) {
    use gpui_kit::KeyBinding as K;
    for c in [Some("SnipPick > Input"), Some("SnipPick")] { cx.bind_keys([K::new("up", PkUp, c), K::new("down", PkDown, c), K::new("enter", PkEnter, c), K::new("escape", PkEsc, c)]); }
}

/// A snippet being filled in: its places (byte ranges in the file, kept up to date as you type) and the one you are at.
pub struct Session { pub path: String, pub stops: Vec<Stop>, pub cur: usize, skip: Option<(usize, usize)>, deco: Option<RangeDecorationCollection> }
/// Insert Live Template / Surround With: the list.
pub struct Pick { pub kind: &'static str, pub path: String, pub items: Vec<Snippet>, pub input: Entity<InputState>, pub sel: usize, pub range: Range<usize>, _sub: Subscription }
/// Settings → Snippets: the snippet being added (`idx` None) or changed.
pub struct Form { pub idx: Option<usize>, pub lang: String, pub name: Entity<InputState>, pub prefix: Entity<InputState>, pub desc: Entity<InputState>, pub body: Entity<TextareaState>, pub err: Option<String> }

#[derive(Default)]
pub struct SnipUi {
    pub session: Option<Session>,
    pub pick: Option<Pick>,
    /// each project's own snippets (.tern/snippets, read where it is) and when they were read
    projects: HashMap<String, (Rc<Vec<Snippet>>, std::time::Instant)>,
    loading: HashSet<String>,
    /// bumped when the snippets a file can use change (a project's were read, yours were changed)
    pub ver: u64,
    providers: HashMap<String, Rc<SnipCompletion>>,
    pub form: Option<Form>,
    /// Settings → Snippets: the language shown
    pub lang: Option<String>,
}

/// The editor's completion with snippets: the language server's items (its provider, kept inside), then the snippets
/// whose prefix starts with the word being typed.
pub struct SnipCompletion {
    pub inner: Option<Rc<dyn CompletionProvider>>,
    snips: RefCell<Vec<Snippet>>, ver: Cell<u64>,
    path: String, root: String,
    /// the snippets offered last, as they would be inserted (one picked: its places follow)
    pending: RefCell<Vec<Expansion>>,
    inner_n: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}
impl SnipCompletion {
    fn items(&self, text: &Rope, offset: usize, cx: &App) -> (Vec<lsp_types::CompletionItem>, Vec<Expansion>) {
        let row = text.offset_to_point(offset).row; let ls = text.line_start_offset(row);
        let before = text.slice(ls..offset).to_string();
        let word = snippets::typed_word(&before).to_string();
        if word.is_empty() { return (vec![], vec![]) }
        let low = word.to_lowercase();
        // (nothing starts with this word: nothing more is done for this key)
        let hits: Vec<(Snippet, String)> = self.snips.borrow().iter().filter_map(|s| s.prefix.iter().find(|p| p.to_lowercase().starts_with(&low)).map(|p| (s.clone(), p.clone()))).take(40).collect();
        if hits.is_empty() { return (vec![], vec![]) }
        let line = text.slice_line(row).to_string();
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        // (0.9.1 review) the clipboard is read only for a snippet that uses it
        let clip = if hits.iter().any(|(s, _)| snippets::uses_clipboard(&s.body)) { cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default() } else { String::new() };
        let ctx = Ctx::new(&self.path, &self.root, "", line.trim_end_matches('\n'), &word, row, &clip, &indent, &indent_unit(text));
        let (from, to) = (text.offset_to_position(offset - word.len()), text.offset_to_position(offset));
        let mut items = vec![]; let mut exps = vec![];
        for (s, p) in hits {
            let e = snippets::expand(&s.body, &ctx);
            items.push(lsp_types::CompletionItem { label: p.clone(), kind: Some(lsp_types::CompletionItemKind::SNIPPET), detail: Some(format!("{} (snippet)", s.name)),
                documentation: Some(lsp_types::Documentation::String(snippets::preview(&s.body))), filter_text: Some(p.clone()), sort_text: Some(format!("~{p}")),
                text_edit: Some(lsp_types::CompletionTextEdit::Edit(lsp_types::TextEdit { range: lsp_types::Range { start: from, end: to }, new_text: e.text.clone() })), ..Default::default() });
            exps.push(e);
        }
        (items, exps)
    }
}
impl CompletionProvider for SnipCompletion {
    fn completions(&self, text: &Rope, offset: usize, trigger: lsp_types::CompletionContext, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<lsp_types::CompletionResponse>> {
        let inner = self.inner.as_ref().map(|p| p.completions(text, offset, trigger, window, cx));
        let (mine, exps) = self.items(text, offset, cx);
        *self.pending.borrow_mut() = exps;
        let n = self.inner_n.clone();
        cx.background_spawn(async move {
            let mut v = match inner { Some(t) => match t.await { Ok(lsp_types::CompletionResponse::Array(a)) => a, Ok(lsp_types::CompletionResponse::List(l)) => l.items, Err(e) if mine.is_empty() => return Err(e), Err(_) => vec![] }, None => vec![] };
            n.store(v.len(), std::sync::atomic::Ordering::Relaxed);
            v.extend(mine);
            Ok(lsp_types::CompletionResponse::Array(v))
        })
    }
    fn inline_completion(&self, rope: &Rope, offset: usize, trigger: lsp_types::InlineCompletionContext, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<lsp_types::InlineCompletionResponse>> {
        match &self.inner { Some(p) => p.inline_completion(rope, offset, trigger, window, cx), None => Task::ready(Ok(lsp_types::InlineCompletionResponse::Array(vec![]))) }
    }
    fn inline_completion_debounce(&self) -> std::time::Duration { self.inner.as_ref().map(|p| p.inline_completion_debounce()).unwrap_or(std::time::Duration::from_millis(300)) }
    fn resolve_completions(&self, idx: Vec<usize>, all: Rc<RefCell<Box<[lsp_types::request::Completion]>>>, cx: &mut App) -> Task<anyhow::Result<bool>> {
        // (only the server's own items are resolved by it: snippets come after them)
        let n = self.inner_n.load(std::sync::atomic::Ordering::Relaxed); let idx: Vec<usize> = idx.into_iter().filter(|i| *i < n).collect();
        match &self.inner { Some(p) if !idx.is_empty() => p.resolve_completions(idx, all, cx), _ => Task::ready(Ok(false)) }
    }
    fn is_completion_trigger(&self, offset: usize, new_text: &str, cx: &mut App) -> bool {
        if self.inner.as_ref().is_some_and(|p| p.is_completion_trigger(offset, new_text, cx)) { return true }
        // a letter that starts a snippet's prefix
        new_text.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '@' || c == ':') && !self.snips.borrow().is_empty()
    }
}

/// One indent step of a file: a tab if its lines start with tabs, else the smallest indentation it uses (4 when none).
pub fn indent_unit(text: &Rope) -> String {
    let mut min = usize::MAX;
    for (i, l) in text.iter_lines().enumerate() { if i > 400 { break } let l = l.to_string(); if l.starts_with('\t') { return "\t".into() } let n = l.chars().take_while(|c| *c == ' ').count(); if n >= 2 && n < min && !l.trim().is_empty() { min = n; } }
    " ".repeat(if min == usize::MAX { 4 } else { min.min(8) })
}

/// Follow one edit: a range before it moves, one it is inside grows or shrinks; `grow`: the place being typed in takes
/// text typed at its edges.
fn adjust(r: &mut Range<usize>, s: usize, oe: usize, ne: usize, grow: bool) {
    let d = ne as isize - oe as isize;
    let sh = |x: usize| (x as isize + d).max(0) as usize;
    let insertion = s == oe;
    if oe < r.start || (oe == r.start && (!insertion || !grow)) { *r = sh(r.start)..sh(r.end); return }
    if s > r.end || (s == r.end && !grow) { return }
    if s >= r.start && oe <= r.end { r.end = sh(r.end); return }
    let start = r.start.min(s); let end = if oe >= r.end { ne } else { sh(r.end) };
    *r = start..end.max(start);
}

impl Workspace {
    fn active_doc(&self) -> Option<(String, Entity<EditorState>)> { let p = self.project()?.active.clone()?; Some((p.clone(), self.editors.docs.get(&p)?.state.clone())) }
    /// Every snippet a file can use (yours, the project's, the built-in ones).
    pub fn snip_all(&self, path: &str) -> Vec<Snippet> {
        let user: Vec<Snippet> = self.saved.settings.user_snippets.iter().map(UserSnippet::to_snippet).collect();
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let proj = self.gx.snip.projects.get(&root).map(|x| x.0.clone()).unwrap_or_default();
        snippets::for_file(path, &proj, &user).into_iter().cloned().collect()
    }
    /// Each frame for the shown file: the project's snippets are read (again after 30 s), completion has them.
    pub fn snip_frame(&mut self, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let old = self.gx.snip.projects.get(&root).is_none_or(|x| x.1.elapsed() > std::time::Duration::from_secs(30));
        if old && self.gx.snip.loading.insert(root.clone()) {
            let r2 = root.clone();
            cx.spawn(async move |w, cx| {
                let r3 = r2.clone();
                let got = cx.background_executor().spawn(async move { snippets::project(&r3) }).await;
                let _ = w.update(cx, |w, cx| { w.gx.snip.loading.remove(&r2); let same = w.gx.snip.projects.get(&r2).is_some_and(|x| *x.0 == got); w.gx.snip.projects.insert(r2, (Rc::new(got), std::time::Instant::now())); if !same { w.gx.snip.ver += 1; w.redraw(CENTER, cx); } });
            }).detach();
        }
        // completion: the language server's provider (as the language side set it) inside Tern's
        let cur = st.read(cx).lsp().completion_provider.clone();
        let mine = self.gx.snip.providers.get(path).cloned();
        let is_mine = |p: &Rc<dyn CompletionProvider>| mine.as_ref().is_some_and(|m| std::ptr::addr_eq(Rc::as_ptr(p), Rc::as_ptr(m)));
        let prov = match (&cur, &mine) {
            (Some(c), Some(m)) if is_mine(c) => m.clone(),
            _ => {
                let p = Rc::new(SnipCompletion { inner: cur.clone(), snips: RefCell::new(vec![]), ver: Cell::new(u64::MAX), path: path.to_string(), root: root.clone(), pending: RefCell::new(vec![]), inner_n: Default::default() });
                let pd: Rc<dyn CompletionProvider> = p.clone();
                st.update(cx, |s, _| s.lsp_mut().completion_provider = Some(pd));
                self.gx.snip.providers.insert(path.to_string(), p.clone());
                p
            }
        };
        if prov.ver.get() != self.gx.snip.ver { prov.ver.set(self.gx.snip.ver); *prov.snips.borrow_mut() = self.snip_all(path); }
        self.gx.snip.providers.retain(|p, _| self.editors.docs.contains_key(p));
    }
    /// Your snippets changed (Settings → Snippets).
    pub fn snip_user_changed(&mut self) { self.gx.snip.ver += 1; self.persist(); }

    /// Tab, ⇧Tab and Esc in the editor (before its own keys). True: taken.
    pub fn snip_key(&mut self, key: &str, shift: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.center != Center::Editor || self.overlay.is_some() || self.gx.snip.pick.is_some() { return false }
        let Some((path, st)) = self.active_doc() else { return false };
        if !gpui_kit::Focusable::focus_handle(st.read(cx), cx).is_focused(window) { return false }
        let menu_open = st.read(cx).completion_menu_state().open;
        if let Some(s) = self.gx.snip.session.as_ref().filter(|s| s.path == path) {
            if key == "escape" { if !menu_open { self.snip_end(cx); } return false }
            // (0.18.2: an open list takes Tab before this, `gx_install`; ⇧Tab closes it and goes back)
            if menu_open { st.update(cx, |x, cx| x.dismiss_completion_overlay(cx)); }
            let sel = st.read(cx).selected_range();
            let inside = s.stops.iter().any(|x| x.ranges.iter().any(|r| sel.start >= r.start && sel.end <= r.end));
            // the cursor left the snippet: it ends, and Tab is Tab again
            if !inside { self.snip_end(cx); return false }
            let n = s.cur as isize + if shift { -1 } else { 1 };
            if n >= 0 { self.snip_goto(n as usize, window, cx); }
            return true
        }
        if key != "tab" || shift { return false }
        let Some((body, n)) = self.snip_prefix(&path, &st, cx) else { return false };
        let cur = st.read(cx).cursor();
        // the completion list for the same word goes (Tab took the snippet)
        if menu_open { st.update(cx, |x, cx| x.dismiss_completion_overlay(cx)); }
        self.snip_insert(&path, &st, &body, cur - n..cur, "", None, window, cx);
        true
    }

    /// The snippet whose prefix the text before the cursor ends with: its body and the prefix's length.
    fn snip_prefix(&self, path: &str, st: &Entity<EditorState>, cx: &App) -> Option<(String, usize)> {
        let s = st.read(cx); if !s.selected_range().is_empty() { return None }
        let cur = s.cursor(); let text = s.text(); let row = text.offset_to_point(cur).row;
        let before = text.slice(text.line_start_offset(row)..cur).to_string();
        let all = self.snip_all(path); let refs: Vec<&Snippet> = all.iter().collect();
        snippets::at_prefix(&refs, &before).map(|(sn, n)| (sn.body.clone(), n))
    }
    /// Tab after a snippet's whole prefix, outside a snippet: that snippet (even while the suggestions are open).
    pub fn snip_at_prefix(&self, cx: &App) -> bool {
        let Some((path, st)) = self.active_doc() else { return false };
        self.gx.snip.session.as_ref().is_none_or(|s| s.path != path) && self.snip_prefix(&path, &st, cx).is_some()
    }

    /// Put a snippet in place of `replace` (`indent`: Surround's own indentation, the text then starts with it) and go
    /// to its first place.
    #[allow(clippy::too_many_arguments)]
    pub fn snip_insert(&mut self, path: &str, st: &Entity<EditorState>, body: &str, replace: Range<usize>, selected: &str, indent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.snip_end(cx);
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let clip = if snippets::uses_clipboard(body) { cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default() } else { String::new() };
        let (ctx, lead) = {
            let s = st.read(cx); let text = s.text(); let row = text.offset_to_point(replace.start).row;
            let line = text.slice_line(row).to_string();
            let line_indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let word = text.word_at(replace.start);
            let ind = indent.clone().unwrap_or(line_indent);
            (Ctx::new(path, &root, selected, line.trim_end_matches('\n'), &word, row, &clip, &ind, &indent_unit(text)), indent.unwrap_or_default())
        };
        let e = snippets::expand(body, &ctx);
        let text = format!("{lead}{}", e.text);
        let base = replace.start + lead.len();
        st.update(cx, |s, cx| { s.set_selected_range(replace.clone(), cx); s.replace(text.clone(), window, cx); });
        let stops: Vec<Stop> = e.stops.into_iter().map(|s| Stop { ranges: s.ranges.into_iter().map(|r| r.start + base..r.end + base).collect(), ..s }).collect();
        if let Some(p) = self.gx.snip.providers.get(path) { p.pending.borrow_mut().clear(); }
        self.snip_start(path, st, stops, Some((replace.start, replace.start + text.len())), window, cx);
    }
    fn snip_start(&mut self, path: &str, st: &Entity<EditorState>, stops: Vec<Stop>, skip: Option<(usize, usize)>, window: &mut Window, cx: &mut Context<Self>) {
        // nothing to visit: the cursor goes to the end ($0)
        if stops.len() == 1 && stops[0].idx == 0 { let r = stops[0].ranges[0].clone(); st.update(cx, |s, cx| s.set_selected_range(r, cx)); return }
        let deco = st.update(cx, |s, cx| s.create_range_decorations_collection(vec![], cx));
        self.gx.snip.session = Some(Session { path: path.to_string(), stops, cur: 0, skip, deco: Some(deco) });
        self.snip_goto(0, window, cx);
    }
    /// Go to place `i` (past the last: the snippet ends there).
    fn snip_goto(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.gx.snip.session.as_mut() else { return };
        let Some(st) = self.editors.docs.get(&s.path).map(|d| d.state.clone()) else { self.gx.snip.session = None; return };
        let i = i.min(s.stops.len() - 1);
        s.cur = i;
        let stop = s.stops[i].clone();
        let last = stop.idx == 0;
        st.update(cx, |x, cx| { x.set_selections(stop.ranges.iter().map(|r| (r.clone(), false)).collect(), cx); x.focus(window, cx); });
        if last { self.snip_end(cx); } else { self.snip_deco(cx); }
        cx.notify();
    }
    fn snip_deco(&mut self, cx: &mut Context<Self>) {
        let t = self.theme();
        let Some(s) = self.gx.snip.session.as_ref() else { return };
        let Some(d) = s.deco.clone() else { return };
        let marks: Vec<RangeDecoration> = s.stops.iter().enumerate().flat_map(|(i, st)| { let on = i == s.cur; st.ranges.iter().filter(move |r| !r.is_empty() || on).map(move |r| RangeDecoration::new(r.clone()).with_style(RangeDecorationStyle::Frame).with_color(if on { t.clay } else { t.bd2 })) }).collect();
        d.set(marks, cx);
    }
    pub fn snip_end(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.gx.snip.session.take() { if let Some(d) = s.deco { d.dispose(cx); } }
        cx.notify();
    }
    /// The file's edits: the snippet's places follow them.
    pub fn snip_edits(&mut self, path: &str, _st: &Entity<EditorState>, ev: &InputEditsEvent, cx: &mut Context<Self>) {
        let Some(s) = self.gx.snip.session.as_mut().filter(|s| s.path == path) else { return };
        for (e, _) in ev.edits() {
            // the snippet's own insertion (its places are already where it put them)
            if s.skip.is_some_and(|(a, b)| e.start_byte == a && e.new_end_byte == b) { s.skip = None; continue }
            let cur = s.cur;
            for (i, st) in s.stops.iter_mut().enumerate() { for r in st.ranges.iter_mut() { adjust(r, e.start_byte, e.old_end_byte, e.new_end_byte, i == cur); } }
        }
        self.snip_deco(cx);
    }
    /// The text changed: a snippet just picked in completion starts its places.
    pub fn snip_changed(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(p) = self.gx.snip.providers.get(path).cloned() else { return };
        if p.pending.borrow().is_empty() { return }
        let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) else { return };
        let (cur, text) = { let s = st.read(cx); (s.cursor(), s.text().clone()) };
        let full = text.to_string();
        let found = p.pending.borrow().iter().find(|e| !e.text.is_empty() && cur >= e.text.len() && full.is_char_boundary(cur - e.text.len()) && full.get(cur - e.text.len()..cur) == Some(e.text.as_str())).cloned();
        let Some(e) = found else { return };
        p.pending.borrow_mut().clear();
        let base = cur - e.text.len();
        let stops: Vec<Stop> = e.stops.into_iter().map(|s| Stop { ranges: s.ranges.into_iter().map(|r| r.start + base..r.end + base).collect(), ..s }).collect();
        let path = path.to_string();
        // (after the editor's own update: its completion is still finishing)
        let ws = cx.weak_entity();
        cx.defer(move |cx| { let Some(win) = cx.windows().first().copied() else { return }; let _ = win.update(cx, |_, window, cx| { let _ = ws.update(cx, |w, cx| w.snip_start(&path, &st, stops, None, window, cx)); }); });
    }
    /// Pick one of the current place's choices.
    pub fn snip_choose(&mut self, choice: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.gx.snip.session.as_ref() else { return };
        let Some(st) = self.editors.docs.get(&s.path).map(|d| d.state.clone()) else { return };
        let r = s.stops[s.cur].ranges[0].clone(); let c = choice.to_string();
        st.update(cx, |x, cx| { x.set_selected_range(r, cx); x.replace(c, window, cx); x.focus(window, cx); });
        let n = self.gx.snip.session.as_ref().map(|s| s.cur + 1).unwrap_or(0);
        // (after the edit is followed: then the next place)
        cx.spawn_in(window, async move |w, cx| { let _ = w.update_in(cx, |w, window, cx| w.snip_goto(n, window, cx)); }).detach();
    }

    // ------------------------------------------------------------------------- Insert Live Template / Surround With

    pub fn snip_pick_open(&mut self, kind: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, st)) = self.active_doc().filter(|_| self.center == Center::Editor) else { self.flash("Open a file first", cx); return };
        let range = st.read(cx).selected_range();
        let items = if kind == "surround" {
            let user: Vec<Snippet> = self.saved.settings.user_snippets.iter().map(UserSnippet::to_snippet).collect();
            let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
            let proj = self.gx.snip.projects.get(&root).map(|x| x.0.clone()).unwrap_or_default();
            snippets::surround_for(&path, &proj, &user)
        } else { self.snip_all(&path) };
        if items.is_empty() { self.flash("No snippets for this file", cx); return }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(if kind == "surround" { "Surround with…" } else { "Insert live template…" }));
        input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe(&input, |w: &mut Workspace, _, ev: &InputEvent, cx| { if matches!(ev, InputEvent::Change) { if let Some(p) = w.gx.snip.pick.as_mut() { p.sel = 0; } w.redraw(CENTER, cx); } });
        self.gx.snip.pick = Some(Pick { kind, path, items, input, sel: 0, range, _sub: sub });
        cx.notify();
    }
    fn snip_pick_list(&self, cx: &App) -> Vec<Snippet> {
        let Some(p) = self.gx.snip.pick.as_ref() else { return vec![] };
        let q = p.input.read(cx).value().trim().to_lowercase();
        let mut v: Vec<(u8, Snippet)> = p.items.iter().filter_map(|s| {
            if q.is_empty() { return Some((1, s.clone())) }
            if s.prefix.iter().any(|x| x.to_lowercase().starts_with(&q)) { Some((0, s.clone())) } else if s.name.to_lowercase().contains(&q) || s.prefix.iter().any(|x| x.to_lowercase().contains(&q)) { Some((1, s.clone())) } else { None }
        }).collect();
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    }
    pub fn snip_pick_choose(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.snip_pick_list(cx);
        let Some(p) = self.gx.snip.pick.take() else { return };
        let Some(sn) = list.get(i).cloned() else { return };
        let Some(st) = self.editors.docs.get(&p.path).map(|d| d.state.clone()) else { return };
        st.update(cx, |s, cx| s.focus(window, cx));
        let text = st.read(cx).text().clone();
        let r = p.range.clone();
        if p.kind == "surround" {
            let (a, b) = (text.offset_to_point(r.start).row, text.offset_to_point(r.end).row);
            let line = text.slice_line(a).to_string();
            let within = r.start != r.end && a == b && text.slice(r.clone()).to_string().trim() != line.trim();
            if within {
                // a part of one line: wrapped where it is
                let sel = text.slice(r.clone()).to_string();
                self.snip_insert(&p.path, &st, &sn.body, r, &sel, None, window, cx);
            } else {
                // whole lines: their common indentation goes, the snippet brings it back around them
                let b = if b > a && text.line_start_offset(b) == r.end { b - 1 } else { b };
                let (s0, e0) = (text.line_start_offset(a), text.line_end_offset(b));
                let (body, indent) = snippets::dedent(&text.slice(s0..e0).to_string());
                self.snip_insert(&p.path, &st, &sn.body, s0..e0, &body, Some(indent), window, cx);
            }
        } else {
            let sel = text.slice(r.clone()).to_string();
            self.snip_insert(&p.path, &st, &sn.body, r, &sel, None, window, cx);
        }
        cx.notify();
    }
    fn snip_pick_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.gx.snip.pick.take() { if let Some(st) = self.editors.docs.get(&p.path).map(|d| d.state.clone()) { st.update(cx, |s, cx| s.focus(window, cx)); } }
        cx.notify();
    }

    /// The list (Insert Live Template / Surround With) and the current place's choices, over the editor.
    pub fn snip_overlay(&self, t: &Theme, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = { let s = st.read(cx); let c = s.cursor(); s.range_to_bounds(&(c..c)).map(|b| gpui_kit::point(b.origin.x, b.origin.y + b.size.height + gpui_kit::px(4.))) };
        if let Some(p) = self.gx.snip.pick.as_ref().filter(|p| p.path == path) {
            let list = self.snip_pick_list(cx);
            let sel = p.sel.min(list.len().saturating_sub(1));
            let title = if p.kind == "surround" { "Surround With" } else { "Insert Live Template" };
            let tt = *t; let none = list.is_empty();
            let list = long_rows("sn-list", list, 44., move |_, i, s, _, cx| { let t = &tt;
                div().w_full().id(SharedString::from(format!("sn-item-{i}"))).relative().child(probe(format!("sn-item-{i}"))).cursor_pointer().px(px(12.)).py(px(5.)).flex().items_center().gap(px(10.))
                    .when(i == sel, |d| d.bg(t.sel)).when(i != sel, |d| d.hover(|x| x.bg(t.hover)))
                    .child(div().w(px(90.)).flex_none().font_family(MONO).text_size(px(12.5)).text_color(t.clay).overflow_hidden().whitespace_nowrap().child(s.prefix.first().cloned().unwrap_or_default()))
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(13.)).text_color(t.tx).child(s.name.clone()))
                        .child(div().text_size(px(11.5)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("{}{}", s.source, if s.description.is_empty() { String::new() } else { format!(" · {}", s.description) }))))
                    .on_click(cx.listener(move |w, _, window, cx| w.snip_pick_choose(i, window, cx))).into_any_element()
            }, window, cx).selected(sel, window).w_full().py(px(4.));
            let card = div().id("sn-pick").relative().child(probe("sn-pick")).occlude().key_context("SnipPick").w(px(440.)).max_w(gpui_kit::relative(0.94)).max_h(px(380.)).rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().flex().flex_col().overflow_hidden()
                .on_action(cx.listener(|w, _: &PkUp, _, cx| { if let Some(p) = w.gx.snip.pick.as_mut() { p.sel = p.sel.saturating_sub(1); } w.redraw(CENTER, cx); }))
                .on_action(cx.listener(|w, _: &PkDown, _, cx| { let n = w.snip_pick_list(cx).len(); if let Some(p) = w.gx.snip.pick.as_mut() { p.sel = (p.sel + 1).min(n.saturating_sub(1)); } w.redraw(CENTER, cx); }))
                .on_action(cx.listener(move |w, _: &PkEnter, window, cx| { let i = w.gx.snip.pick.as_ref().map(|p| p.sel).unwrap_or(0); w.snip_pick_choose(i, window, cx); }))
                .on_action(cx.listener(|w, _: &PkEsc, window, cx| w.snip_pick_close(window, cx)))
                .on_mouse_down_out(cx.listener(|w, _, window, cx| w.snip_pick_close(window, cx)))
                .child(div().px(px(12.)).pt(px(10.)).pb(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.mu).child(title))
                .child(div().px(px(10.)).pb(px(8.)).border_b_1().border_color(t.bd).child(Input::new(&p.input).appearance(false)))
                .when(none, |d| d.child(div().px(px(12.)).py(px(12.)).text_color(t.fa).text_size(px(13.)).child("No snippet matches"))).when(!none, |d| d.child(list));
            let pos = at.unwrap_or_else(|| gpui_kit::point(gpui_kit::px(300.), gpui_kit::px(160.)));
            return Some(gpui_kit::deferred(gpui_kit::anchored().position(pos).child(card)).with_priority(2).into_any_element())
        }
        let s = self.gx.snip.session.as_ref().filter(|s| s.path == path)?;
        let choices = s.stops.get(s.cur).map(|x| x.choices.clone()).filter(|c| !c.is_empty())?;
        let bar = div().id("sn-choices").relative().child(probe("sn-choices")).occlude().flex().flex_wrap().items_center().gap(px(6.)).p(px(6.)).rounded(px(9.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().text_size(px(12.5))
            .child(div().text_color(t.mu).px(px(4.)).child("Choose:"))
            .children(choices.into_iter().enumerate().map(|(i, c)| { let c2 = c.clone(); ghost(t).id(SharedString::from(format!("sn-choice-{i}"))).relative().child(probe(format!("sn-choice-{i}"))).font_family(MONO).child(c).on_click(cx.listener(move |w, _, window, cx| w.snip_choose(&c2, window, cx))) }));
        let pos = at.unwrap_or_else(|| gpui_kit::point(gpui_kit::px(300.), gpui_kit::px(160.)));
        Some(gpui_kit::deferred(gpui_kit::anchored().position(pos).child(bar)).with_priority(2).into_any_element())
    }

    // ------------------------------------------------------------------------------------- Settings → Snippets

    /// Settings → Snippets: your own of a language, then Tern's and the project's. One long list: only the rows in view
    /// are built.
    pub fn snippets_settings(&mut self, t: &Theme, title: &'static str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        enum Row { Head, None(&'static str), Mine(usize, UserSnippet), Form, Theirs, Their(Snippet) }
        let lang = self.gx.snip.lang.clone().unwrap_or_else(|| self.active_doc().and_then(|(p, _)| snippets::langs_of(&p).first().map(|l| l.to_string())).unwrap_or_default());
        let form = self.gx.snip.form.as_ref().map(|f| f.idx);
        let mut rows = vec![Row::Head];
        // the form stands where it was asked for: a new one at the top, a change under its snippet
        if form == Some(None) { rows.push(Row::Form); }
        for (i, s) in self.saved.settings.user_snippets.iter().enumerate().filter(|(_, s)| s.lang == lang) { rows.push(Row::Mine(i, s.clone())); if form == Some(Some(i)) { rows.push(Row::Form); } }
        if form.is_some() && !rows.iter().any(|r| matches!(r, Row::Form)) { rows.insert(1, Row::Form); }
        if rows.len() == 1 { rows.push(Row::None("None yet for this language.")); }
        // what Tern and the project bring for this language (read only)
        let path = format!("/x/file{}", match lang.as_str() { "" => "", l => ext_of(l) });
        let theirs: Vec<Snippet> = { let root = self.project().map(|p| p.root.clone()).unwrap_or_default(); let proj = self.gx.snip.projects.get(&root).map(|x| x.0.clone()).unwrap_or_default();
            snippets::for_file(&path, &proj, &[]).into_iter().filter(|s| if lang.is_empty() { s.scope.is_empty() } else { !s.scope.is_empty() }).cloned().collect() };
        rows.push(Row::Theirs);
        if theirs.is_empty() { rows.push(Row::None("None for this language.")); }
        rows.extend(theirs.into_iter().map(Row::Their));
        // (its fields keep the keyboard while they are scrolled out of view)
        let fields: Vec<(usize, gpui_kit::FocusHandle)> = self.gx.snip.form.as_ref().zip(rows.iter().position(|r| matches!(r, Row::Form)))
            .map(|(f, i)| [&f.name, &f.prefix, &f.desc].into_iter().map(|x| (i, gpui_kit::Focusable::focus_handle(x.read(cx), cx))).chain([(i, gpui_kit::Focusable::focus_handle(f.body.read(cx), cx))]).collect()).unwrap_or_default();
        let tt = *t;
        long_rows("set-snips", rows, 40., move |w, _, r, _, cx| { let t = &tt;
            let row = |t: &Theme, prefix: String, name: String, what: String| div().flex_1().min_w_0().flex().items_center().gap(px(10.))
                .child(div().w(px(110.)).flex_none().font_family(MONO).text_size(px(12.5)).text_color(t.clay).overflow_hidden().whitespace_nowrap().child(prefix))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(13.)).text_color(t.tx).child(name)).child(div().text_size(px(11.5)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(what)));
            div().w_full().px(px(24.)).child(match r {
                Row::Head => div().flex().flex_col().gap(px(10.)).pb(px(10.)).child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_size(px(12.5)).text_color(t.mu).child("$1, ${1:placeholder}, ${1|one,two|}, $0 and variables such as $TM_FILENAME, $TM_SELECTED_TEXT, $CLIPBOARD, $CURRENT_YEAR. In a file: completion offers them, Tab after a prefix expands one, Insert Live Template (⌘J) lists them, Surround With (⌘⌥T) wraps the selection. The project's own are in .tern/snippets."))
                        .child(div().flex().flex_wrap().gap(px(6.)).children(snippets::LANGS.iter().map(|(id, name)| { let on = *id == lang; let id2 = id.to_string();
            div().id(SharedString::from(format!("snl-{id}"))).relative().child(probe(format!("snl-{id}"))).cursor_pointer().h(px(26.)).px(px(10.)).flex().items_center().rounded(px(7.)).text_size(px(12.5))
                .when(on, |d| d.bg(t.sel).text_color(t.tx).font_weight(FontWeight::MEDIUM)).when(!on, |d| d.text_color(t.mu).bg(t.island2).hover(|s| s.bg(t.hover)))
                .child(name.to_string()).on_click(cx.listener(move |w, _, _, cx| { w.gx.snip.lang = Some(id2.clone()); w.gx.snip.form = None; cx.notify(); })) })))
                        .child(div().flex().items_center().gap(px(8.)).child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(13.5)).child("Your snippets")).child(div().flex_1())
                .child(primary(t).id("sn-add").relative().child(probe("sn-add")).child("Add snippet").on_click(cx.listener(move |w, _, window, cx| w.snip_form_open(None, window, cx))))),
                Row::None(s) => div().pb(px(10.)).text_size(px(12.5)).text_color(t.fa).child(*s),
                Row::Mine(i, s) => { let i = *i;
                    div().pb(px(10.)).child(div().flex().items_center().gap(px(8.)).py(px(4.)).border_b_1().border_color(t.bd)
                .child(row(t, s.prefix.clone(), s.name.clone(), snippets::preview(&s.body).replace('\n', " ⏎ ")))
                .child(ghost(t).id(SharedString::from(format!("sn-edit-{i}"))).relative().child(probe(format!("sn-edit-{i}"))).child("Edit").on_click(cx.listener(move |w, _, window, cx| w.snip_form_open(Some(i), window, cx))))
                .child(ghost(t).id(SharedString::from(format!("sn-del-{i}"))).relative().child(probe(format!("sn-del-{i}"))).text_color(t.red).child("Remove").on_click(cx.listener(move |w, _, _, cx| { if i < w.saved.settings.user_snippets.len() { w.saved.settings.user_snippets.remove(i); } w.gx.snip.form = None; w.snip_user_changed(); cx.notify(); })))) }
                Row::Form => div().pb(px(10.)).children(w.snip_form(t, cx)),
                Row::Theirs => div().pt(px(8.)).pb(px(10.)).font_weight(FontWeight::SEMIBOLD).text_size(px(13.5)).child("Built-in and project snippets"),
                Row::Their(s) => div().pb(px(10.)).child(div().flex().items_center().py(px(3.)).child(row(t, s.prefix.join(", "), s.name.clone(), format!("{} · {}", s.source, snippets::preview(&s.body).replace('\n', " ⏎ "))))),
            }).into_any_element()
        }, window, cx).typed_in(&fields, window).size_full().pt(px(14.)).pb(px(22.)).into_any_element()
    }
    /// The form of a new snippet, or of one that is changed.
    fn snip_form(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.gx.snip.form.as_ref()?;
        let field = |label: &str, el: AnyElement| div().flex().flex_col().gap(px(3.)).child(div().text_size(px(12.)).text_color(t.mu).child(label.to_string())).child(el);
        let boxed = |el: AnyElement| div().rounded(px(8.)).border_1().border_color(t.bd2).px(px(8.)).py(px(4.)).child(el).into_any_element();
        Some(div().id("sn-form").relative().child(probe("sn-form")).flex().flex_col().gap(px(8.)).p(px(12.)).rounded(px(10.)).bg(t.island2)
            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(13.)).child(if f.idx.is_some() { "Change snippet" } else { "New snippet" }))
            .child(div().flex().gap(px(8.)).child(div().flex_1().min_w_0().child(field("Name", boxed(Input::new(&f.name).appearance(false).into_any_element())))).child(div().w(px(160.)).child(field("Prefix (what you type)", boxed(Input::new(&f.prefix).appearance(false).into_any_element())))))
            .child(field("Body", div().h(px(150.)).rounded(px(8.)).border_1().border_color(t.bd2).font_family(MONO).text_size(px(13.)).child(Textarea::new(&f.body).appearance(false).h_full()).into_any_element()))
            .child(field("Description", boxed(Input::new(&f.desc).appearance(false).into_any_element())))
            .when_some(f.err.clone(), |d, e| d.child(div().text_size(px(12.5)).text_color(t.red).child(e)))
            .child(div().flex().gap(px(8.)).child(div().flex_1())
                .child(ghost(t).id("sn-cancel").child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.gx.snip.form = None; cx.notify(); })))
                .child(primary(t).id("sn-save").relative().child(probe("sn-save")).child("Save").on_click(cx.listener(|w, _, _, cx| w.snip_form_save(cx))))).into_any_element())
    }
    pub(crate) fn snip_form_open(&mut self, idx: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.gx.snip.lang.clone().unwrap_or_else(|| self.active_doc().and_then(|(p, _)| snippets::langs_of(&p).first().map(|l| l.to_string())).unwrap_or_default());
        let s = idx.and_then(|i| self.saved.settings.user_snippets.get(i).cloned()).unwrap_or_default();
        let mk = |v: String, ph: &str, window: &mut Window, cx: &mut Context<Self>| { let ph = ph.to_string(); cx.new(|cx| { let mut i = InputState::new(window, cx).placeholder(ph); i.set_value(v, window, cx); i }) };
        let name = mk(s.name.clone(), "Log a value", window, cx); let prefix = mk(s.prefix.clone(), "logv", window, cx); let desc = mk(s.description.clone(), "optional", window, cx);
        let b = s.body.clone();
        let body = cx.new(|cx| { let mut x = TextareaState::new(window, cx).rows(6).placeholder("console.log('$1', $1);$0"); x.set_value(b, window, cx); x });
        name.update(cx, |x, cx| x.focus(window, cx));
        self.gx.snip.form = Some(Form { idx, lang, name, prefix, desc, body, err: None });
        cx.notify();
    }
    fn snip_form_save(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.gx.snip.form.as_mut() else { return };
        let s = UserSnippet { lang: f.lang.clone(), name: f.name.read(cx).value().trim().to_string(), prefix: f.prefix.read(cx).value().trim().to_string(), body: f.body.read(cx).value().to_string(), description: f.desc.read(cx).value().trim().to_string() };
        if s.name.is_empty() || s.prefix.is_empty() || s.body.trim().is_empty() { f.err = Some("A snippet needs a name, a prefix and a body".into()); cx.notify(); return }
        if s.prefix.contains(char::is_whitespace) { f.err = Some("A prefix has no spaces (it is what you type before Tab)".into()); cx.notify(); return }
        match f.idx { Some(i) if i < self.saved.settings.user_snippets.len() => self.saved.settings.user_snippets[i] = s, _ => self.saved.settings.user_snippets.push(s) }
        self.gx.snip.form = None;
        self.snip_user_changed();
        self.flash("Snippet saved", cx);
        cx.notify();
    }
}
/// A file name ending for a language id (to ask which snippets a language's files get).
fn ext_of(lang: &str) -> &'static str {
    match lang { "php" => ".php", "blade" => ".blade.php", "javascript" => ".js", "javascriptreact" => ".jsx", "typescript" => ".ts", "typescriptreact" => ".tsx", "python" => ".py", "go" => ".go", "rust" => ".rs", "java" => ".java", "kotlin" => ".kt",
        "html" => ".html", "css" => ".css", "scss" => ".scss", "markdown" => ".md", "vue" => ".vue", "svelte" => ".svelte", "json" => ".json", "yaml" => ".yml", "shellscript" => ".sh", "ruby" => ".rb", "csharp" => ".cs", "cpp" => ".cpp", "c" => ".c", "swift" => ".swift", "sql" => ".sql", _ => "" }
}

#[cfg(test)]
mod tests {
    use super::adjust;
    #[test]
    fn places_follow_the_edits() {
        // typing over a selected placeholder
        let mut r = 4..9; adjust(&mut r, 4, 9, 5, true); assert_eq!(r, 4..5);
        // typing at its end, or into an empty place, grows it
        let mut r = 4..5; adjust(&mut r, 5, 5, 6, true); assert_eq!(r, 4..6);
        let mut r = 7..7; adjust(&mut r, 7, 7, 10, true); assert_eq!(r, 7..10);
        // a place after the edit moves; one right after an edit that ends where it starts moves too
        let mut r = 12..15; adjust(&mut r, 4, 9, 5, false); assert_eq!(r, 8..11);
        let mut r = 9..12; adjust(&mut r, 4, 9, 5, false); assert_eq!(r, 5..8);
        // a place before stays; typing at the edge of another place does not grow it
        let mut r = 0..3; adjust(&mut r, 4, 9, 5, false); assert_eq!(r, 0..3);
        let mut r = 0..3; adjust(&mut r, 3, 3, 4, false); assert_eq!(r, 0..3);
        let mut r = 3..6; adjust(&mut r, 3, 3, 4, false); assert_eq!(r, 4..7);
    }
}
