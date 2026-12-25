//! (0.18.2) The suggestion list, drawn by Tern (what fits, in which order and what a row replaces: core/suggest.rs).
//! It opens while you type a name or a sign its engine asks for (`.`, `->`), or by Basic Completion (⌃Space). Each of the
//! file's engines is asked on its own and joins with its answer: a slow one never holds the first one back. Every key
//! filters what is there; an engine is asked again only when it said it left some out, or a new word starts. Enter and
//! Tab accept: the edit is counted from the text of now, at every cursor, with its import and its places to fill in, as
//! one act (ui/edits.rs). The same list has Tern's snippets, and the database console's names (ui/dbcomplete.rs).
//! The editor's own list never opens: its provider here only tells of what is typed.
use crate::core::suggest::{self, Batch, Item};
use crate::core::{lsp, snippets};
use crate::theme::{Theme, MONO};
use crate::ui::edits::{moved, Act, Sels};
use crate::ui::kit::*;
use crate::ui::parts::OVER;
use crate::ui::shell::Workspace;
use gpui_component::input::{CompletionProvider, EditorState, Rope, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, Context, Entity, Focusable, HighlightStyle, MouseButton, ScrollStrategy, SharedString, StyledText, Subscription, Task, UniformListScrollHandle, WeakEntity, Window};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ops::Range;

/// Where the list is: an open file, or a database console (its tab).
#[derive(Clone, PartialEq, Debug)]
pub enum Src { File(String), Console(String) }
/// Tern's snippets come after what the engines say.
const SNIPS: usize = 100;
const ROW: f32 = 26.;
const SHOWN: usize = 10;
/// How long nothing was typed and no arrow pressed before the chosen row's text comes: a key costs what the rows cost.
const PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

/// What an engine told later about a row (its text, its import).
#[derive(Clone, Default)]
struct More { detail: String, doc: String, extra: Vec<lsp_types::TextEdit>, /// the text that goes in, with a call's brackets (TypeScript's engines say them only here)
    put: Option<(String, bool)>, /// a constant or an import that is a function: its call's brackets
    call: Option<String> }
pub struct List {
    id: u64, pub src: Src, st: WeakEntity<EditorState>,
    /// where its line starts, the line's text before the word, and the whole of it up to the cursor
    line: usize, lead: String, before: String, len: usize,
    /// the line's number, and how many other cursors are before this one on it
    row: usize, others: usize,
    /// the engines that could not answer, and how often: asked again with the next key
    failed: HashMap<usize, u8>,
    /// opened by a sign or by hand: it stays with nothing typed
    empty_ok: bool, manual: bool,
    batches: Vec<Batch>, pub rows: Vec<(u16, u32)>, pub sel: usize,
    /// an arrow chose the row
    pub picked: bool,
    /// the questions on their way, by engine, and the text each was asked with
    asked: HashMap<usize, (String, Task<()>)>,
    more: HashMap<(usize, String), More>, resolving: Option<((usize, String), Task<()>)>,
    names: Option<Task<()>>,
    /// typing or moving through the rows rests: only then the chosen row's text is asked for and drawn (`PAUSE`)
    rest: bool, pause: Option<Task<()>>,
    scroll: UniformListScrollHandle, _watch: Subscription,
}
#[derive(Default)]
pub struct SugUi {
    pub list: Option<List>, next: u64,
    /// Esc closed it for this word (the editor, its line's number and where the word starts in it: `word_place`)
    quiet: Option<(gpui_kit::EntityId, usize, isize)>,
    /// the accepted rows' imports, on their way
    late: Vec<Late>,
    /// the `)` of calls that were put in: typing it steps over it (the editor, how much text is after it)
    ends: Vec<(gpui_kit::EntityId, usize)>,
    snips: Option<(String, u64, std::rc::Rc<Vec<snippets::Snippet>>)>,
}

/// What an accepted row's engine is asked for: a call's brackets and the import.
struct Late {
    id: u64, st: WeakEntity<EditorState>, path: String,
    /// the row, where it is in and the cursors it left (its brackets come while both are so), and whether its import is missing too
    item: Item, word: Word, at: Vec<Range<usize>>, sels: Sels, import: bool,
    /// the text when the row was in, how much of it is above its line, and the name that went in
    base: Rope, top: usize, name: String,
    /// the other late imports put in since, and what is above the line with them
    since: Vec<Vec<(Range<usize>, String)>>, above: String,
    _task: Task<()>,
}
/// The line a row was chosen in, the place in it, and the text before that (at most 2000 bytes).
struct Word { line: String, at: usize, above: String }
/// The most answers waited for.
const LATE: usize = 20;
/// How often an engine that could not answer is asked again for one word.
const TRIES: u8 = 2;
/// How many of the other cursors are before the first one on its line.
fn others(sels: &[(Range<usize>, bool)], line: usize, cur: usize) -> usize { sels.iter().skip(1).filter(|(r, _)| r.start >= line && r.end < cur).count() }
/// Where the word being typed starts in its line, without what the `others` typed on it.
fn word_place(before: &str, w: usize, others: usize) -> isize { w as isize - (others * (before.len() - w)) as isize }

/// Tells the window what is typed in an editor.
pub struct Typed { pub ws: WeakEntity<Workspace>, pub src: Src, pub st: WeakEntity<EditorState> }
impl CompletionProvider for Typed {
    /// (Basic Completion, from the editor's own action)
    fn completions(&self, _: &Rope, _: usize, _: lsp_types::CompletionContext, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<lsp_types::CompletionResponse>> {
        let (ws, src, st) = (self.ws.clone(), self.src.clone(), self.st.clone());
        window.defer(cx, move |window, cx| { let _ = ws.update(cx, |w, cx| if let Some(st) = st.upgrade() { w.sug_now(src, &st, window, cx); }); });
        Task::ready(Ok(lsp_types::CompletionResponse::Array(vec![])))
    }
    fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
        let (ws, src, st, t) = (self.ws.clone(), self.src.clone(), self.st.clone(), new_text.to_string());
        cx.defer(move |cx| { let _ = ws.update(cx, |w, cx| if let Some(st) = st.upgrade() { w.sug_typed(src, &st, &t, cx); }); });
        false
    }
}
pub(crate) fn ext_of(path: &str) -> String { path.rsplit('/').next().unwrap_or("").rsplit('.').next().unwrap_or("").to_lowercase() }
/// The cursor's line: where it starts, its number, its text up to the cursor, and all of it.
fn line_of(text: &Rope, at: usize) -> (usize, usize, String, String) {
    let at = at.min(text.len()); let row = text.offset_to_point(at).row; let s = text.line_start_offset(row);
    let all = text.slice_line(row).to_string(); let all = all.trim_end_matches(['\n', '\r']).to_string();
    (s, row, all.get(..at - s).unwrap_or(&all).to_string(), all)
}
impl List {
    fn item(&self, r: (u16, u32)) -> &Item { &self.batches[r.0 as usize].items[r.1 as usize] }
    /// The row's name for what its engine tells later.
    fn key(&self, r: (u16, u32)) -> (usize, String) { let i = self.item(r); (self.batches[r.0 as usize].from, format!("{}\u{1}{}", i.label, i.detail)) }
    /// What is known of the chosen row, as Markdown; nothing before typing rests.
    fn about(&self) -> String {
        let Some(r) = self.rows.get(self.sel.min(self.rows.len().saturating_sub(1))).copied().filter(|_| self.rest) else { return String::new() }; let item = self.item(r); let more = self.more.get(&self.key(r));
        if item.snippet && self.batches[r.0 as usize].from == SNIPS { return format!("```\n{}\n```", snippets::preview(&item.text)) }
        let full = more.map(|m| m.detail.clone()).filter(|d| !d.is_empty()).or_else(|| item.raw["detail"].as_str().map(str::to_string)).map(|d| d.trim().chars().take(600).collect::<String>()).filter(|d| *d != item.label && (*d != item.detail || d.len() > 36)).unwrap_or_default();
        let d = more.map(|m| m.doc.clone()).filter(|d| !d.is_empty()).unwrap_or_else(|| item.doc.clone()); if full.is_empty() { return d }
        format!("```{}\n{full}\n```\n{d}", match &self.src { Src::File(p) => ext_of(p), _ => "sql".into() })
    }
    /// The rows that fit now. `typed`: the best one is chosen again (an answer that joins leaves the chosen one).
    fn order(&mut self, typed: bool) {
        let was = (!typed && self.picked).then(|| self.rows.get(self.sel).map(|r| self.key(*r))).flatten();
        self.rows = suggest::rank(&self.batches, &self.before, self.line, self.lead.len());
        self.sel = was.and_then(|k| self.rows.iter().position(|r| self.key(*r) == k)).unwrap_or_else(|| { self.picked = false; suggest::start_row(&self.batches, &self.rows, self.before.len() > self.lead.len()) });
        self.scroll.scroll_to_item(self.sel, ScrollStrategy::Nearest);
    }
    fn put(&mut self, from: usize, b: Option<Batch>) {
        // (rows are told by their place in `batches`: an engine keeps its own)
        match (self.batches.iter().position(|x| x.from == from), b) { (Some(i), Some(b)) => self.batches[i] = b, (Some(i), None) => { self.batches[i].items.clear(); self.batches[i].incomplete = false; } (None, Some(b)) => self.batches.push(b), _ => {} }
    }
    /// Under its line (or over it, when there is no room), and how high.
    fn under(&self, view: gpui_kit::Size<gpui_kit::Pixels>, line: gpui_kit::Bounds<gpui_kit::Pixels>) -> (bool, gpui_kit::Pixels) { let h = px(self.rows.len().min(SHOWN) as f32 * ROW + 8.); let (under, over) = (view.height - line.bottom() - px(8.), line.top() - px(8.)); (under >= h || under >= over, h) }
    pub fn shown(&self) -> bool { !self.rows.is_empty() }
    #[cfg(test)] pub fn labels(&self) -> Vec<String> { self.rows.iter().map(|r| self.item(*r).label.clone()).collect() }
    #[cfg(test)] pub fn answered(&self) -> bool { self.asked.is_empty() }
    #[cfg(test)] pub fn forget(&mut self) { self.more.clear(); self.resolving = None; }
    #[cfg(test)] pub fn told(&self) -> Vec<(String, String)> { self.rows.iter().map(|r| { let i = self.item(*r); (i.label.clone(), i.detail.clone()) }).collect() }
}

impl Workspace {
    /// The list on screen, for the editor that has the keyboard.
    pub fn sug_open(&self, window: &Window, cx: &App) -> bool { self.sug.list.as_ref().is_some_and(|l| l.shown() && l.st.upgrade().is_some_and(|s| s.read(cx).focus_handle(cx).is_focused(window))) }
    pub fn sug_close(&mut self, cx: &mut Context<Self>) { if self.sug.list.take().is_some_and(|l| l.shown()) { self.redraw(OVER, cx); } }
    /// Every snippet of the file (kept until the sets change).
    fn sug_snips(&mut self, path: &str) -> std::rc::Rc<Vec<snippets::Snippet>> {
        let v = self.gx.snip.ver;
        if let Some((_, _, l)) = self.sug.snips.as_ref().filter(|x| x.0 == path && x.1 == v) { return l.clone() }
        let l = std::rc::Rc::new(self.snip_all(path)); self.sug.snips = Some((path.to_string(), v, l.clone())); l
    }
    /// The snippets whose prefix starts with what is typed, as rows.
    fn sug_snip_rows(&mut self, path: &str, at: usize, before: &str) -> Batch {
        let word = snippets::typed_word(before); let low = word.to_lowercase();
        let items = if word.is_empty() { vec![] } else { self.sug_snips(path).iter().filter_map(|s| s.prefix.iter().find(|p| p.to_lowercase().starts_with(&low)).map(|p| (s, p))).take(40).enumerate().map(|(n, (s, p))| suggest::own(p, &format!("{} (snippet)", s.name), 15, &s.body, true, word.len(), n)).collect() };
        Batch { from: SNIPS, at, lead: before.to_string(), items, incomplete: false, whole: false }
    }
    /// A key typed something in an editor.
    pub(crate) fn sug_typed(&mut self, src: Src, st: &Entity<EditorState>, new: &str, cx: &mut Context<Self>) {
        self.sug_sync(cx); self.par_typed(&src, st, new, cx);
        if self.sug.list.as_ref().is_some_and(|l| l.src == src) || !self.saved.settings.suggest_typing { return }
        let (Some(ch), false) = (new.chars().last(), new.contains(['\n', '\r'])) else { return };
        let (cur, text, sels) = { let s = st.read(cx); if s.is_composing() { return } (s.cursor(), s.text().clone(), s.selections()) };
        let (line, row, before, _) = line_of(&text, cur);
        match &src {
            // a letter, a digit, _ or a dot, and the quotes that open a name
            Src::Console(_) => if ch.is_alphanumeric() || "_.\"`[$:".contains(ch) { self.sug_start(src, st, false, cx) },
            Src::File(path) => {
                let ext = ext_of(path); let w = suggest::word_start(&before, &ext); let word = &before[w..];
                if !word.is_empty() && self.sug.quiet == Some((st.entity_id(), row, word_place(&before, w, others(&sels, line, cur)))) { return }
                self.sug.quiet = None;
                let snip = !self.sug_snip_rows(path, cur, &before).items.is_empty();
                if if word.is_empty() { self.sug_signs(path, &before).contains(&ch) } else { !word.starts_with(|c: char| c.is_ascii_digit()) } || snip { self.sug_start(src, st, false, cx) }
            }
        }
    }
    /// The signs that open the list in a file: what its engines ask for; before they told: what every engine asks for.
    fn sug_signs(&self, path: &str, before: &str) -> Vec<char> {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return vec![] }; if lsp::lang_info(path).is_none() { return vec![] }
        let all: Vec<char> = self.lsp.running(&root).iter().filter(|(_, s)| s.has(path) && crate::core::lsp_ask::helps(s.group, "textDocument/completion")).flat_map(|(_, s)| signs(&s.caps.lock().unwrap())).collect();
        if !all.is_empty() { return all }
        let mut v = vec!['.', '$', '\\', '/']; if before.ends_with("->") { v.push('>'); } if before.ends_with("::") { v.push(':'); } v
    }
    /// The list for the place typed at: asked for now.
    fn sug_start(&mut self, src: Src, st: &Entity<EditorState>, manual: bool, cx: &mut Context<Self>) {
        let (cur, text, sels) = { let s = st.read(cx); (s.cursor(), s.text().clone(), s.selections()) }; let (line, row, before, _) = line_of(&text, cur);
        let w = match &src { Src::File(p) => suggest::word_start(&before, &ext_of(p)), Src::Console(_) => before.len() };
        self.sug.next += 1; let id = self.sug.next;
        let watch = cx.observe(st, |w, _, cx| w.sug_sync(cx));
        self.sug.list = Some(List { id, src: src.clone(), st: st.downgrade(), line, row, others: others(&sels, line, cur), failed: HashMap::new(), lead: before[..w].to_string(), len: text.len(), empty_ok: manual || w == before.len(), manual, before: before.clone(), batches: vec![], rows: vec![], sel: 0, picked: false, asked: HashMap::new(), more: HashMap::new(), resolving: None, names: None, rest: false, pause: None, scroll: UniformListScrollHandle::new(), _watch: watch });
        match &src {
            Src::File(p) => { let b = self.sug_snip_rows(p, cur, &before); if let Some(l) = self.sug.list.as_mut() { l.put(SNIPS, Some(b)); l.order(true); } self.sug_ask(None, cx); }
            Src::Console(_) => self.sug_names(cx),
        }
        self.sug_shown(true, cx);
    }
    /// The engines are asked (`only`: these), each on its own.
    fn sug_ask(&mut self, only: Option<Vec<usize>>, cx: &mut Context<Self>) {
        let Some(l) = self.sug.list.as_ref() else { return }; let Src::File(path) = l.src.clone() else { return };
        let (Some(info), Some(root), Some(st)) = (lsp::lang_info(&path), self.project().map(|p| p.root.clone()), l.st.upgrade()) else { return };
        let had: Vec<usize> = l.batches.iter().map(|b| b.from).collect();
        // (3: more of an answer that left some out)
        let (id, before, lead, kind) = (l.id, l.before.clone(), l.lead.len(), if only.is_some() || l.manual || l.before.len() > l.lead.len() { 1 } else { 2 });
        let rope = st.read(cx).text().clone(); let cur = l.line + before.len(); let (line, row, _, all) = line_of(&rope, cur);
        if line != l.line { return }
        let pos = crate::ui::lspui::lsp_pos(&rope, cur); let sign = before.chars().last().unwrap_or(' ');
        let mut p = json!({"textDocument": {"uri": lsp::uri_of(&path)}, "position": {"line": pos.line, "character": pos.character}, "context": {"triggerKind": kind}}); if kind == 2 { p["context"]["triggerCharacter"] = json!(sign.to_string()); }
        // (in the order their rows have among equals: the file's own engine, then the project's others)
        let first = self.lsp.server_soon(&root, &path, &self.lsp_tx).map(|s| (0usize, s));
        let rest = self.lsp.extras(&root, &path, &self.lsp_tx).into_iter().enumerate().map(|(i, s)| (i + 1, lsp::Soon::Now(s)));
        let mut text = None;
        for (from, soon) in first.into_iter().chain(rest) {
            if only.as_ref().is_some_and(|o| !o.contains(&from)) { continue }
            if let lsp::Soon::Now(s) = &soon { if !crate::core::lsp_ask::helps(s.group, "textDocument/completion") || !s.can("completionProvider") || (kind == 2 && !signs(&s.caps.lock().unwrap()).contains(&sign)) { continue } }
            let t = text.get_or_insert_with(|| std::sync::Arc::new(crate::ui::lspui::text_now(&rope))).clone();
            let (mut p, path, all, n) = (p.clone(), path.clone(), all.clone(), before.len()); if only.is_some() && had.contains(&from) { p["context"]["triggerKind"] = json!(3); }
            let task = cx.spawn(async move |w, cx| {
                let got = cx.background_executor().spawn(async move {
                    let Some(srv) = soon.get().await else { return Ok(None) }; if !srv.can("completionProvider") || (kind == 2 && !signs(&srv.caps.lock().unwrap()).contains(&sign)) { return Ok(None) }
                    let v = srv.ask(&path, info.lang_id, &t, "textDocument/completion", p).await.map_err(|_| ())?; let mut b = suggest::read(v, from, cur, &all, n, row as u32); if suggest::leaves_brackets(srv.label) { suggest::with_brackets(&mut b, &all, n, &t[t.floor_char_boundary(cur.saturating_sub(2000).min(t.len()))..t.floor_char_boundary(cur)]); } Ok(Some(b))
                }).await;
                let _ = w.update(cx, |w, cx| w.sug_got(id, from, (line, lead), got, cx));
            });
            if let Some(l) = self.sug.list.as_mut() { l.asked.insert(from, (before.clone(), task)); }
        }
    }
    /// An engine answered (Err: it could not). `then`: where the line started and how long the text before the word was, when it was asked.
    fn sug_got(&mut self, id: u64, from: usize, then: (usize, usize), got: Result<Option<Batch>, ()>, cx: &mut Context<Self>) {
        let Some(l) = self.sug.list.as_mut().filter(|l| l.id == id) else { return };
        if got.is_err() { *l.failed.entry(from).or_default() += 1; }
        let mut got = got.ok().flatten(); if let Some(b) = got.as_mut() { l.failed.remove(&from); follow(b, then, (l.line, &l.lead)); }
        let for_text = l.asked.remove(&from).map(|x| x.0).unwrap_or_default();
        let again = got.as_ref().is_some_and(|b| b.incomplete) && for_text != l.before;
        // (an answer that did not come leaves the rows that are there)
        if got.is_some() { l.put(from, got); l.order(false); }
        if again { self.sug_ask(Some(vec![from]), cx); }
        let Some(l) = self.sug.list.as_ref() else { return };
        if l.manual && l.asked.is_empty() && !l.shown() { self.sug.list = None; self.flash("No suggestions here", cx); return }
        self.sug_shown(false, cx);
    }
    /// The database's names for the console, again while some are still being read.
    fn sug_names(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.sug.list.as_ref() else { return }; let Src::Console(tab) = l.src.clone() else { return };
        let (Some(st), id) = (l.st.upgrade(), l.id) else { return }; let (cur, text) = { let s = st.read(cx); (s.cursor(), s.text().to_string()) };
        let got = self.db_complete(&tab, &text, cur, cx);
        let Some(l) = self.sug.list.as_mut() else { return };
        let (start, items, pending) = got.unwrap_or((cur, vec![], false));
        if start < l.line { self.sug_close(cx); return }
        l.lead = l.before.get(..start - l.line).unwrap_or(&l.before).to_string();
        l.put(0, Some(Batch { from: 0, at: cur, lead: l.before.clone(), items: items.iter().enumerate().map(|(n, i)| crate::ui::dbcomplete::row_of(i, cur - start, n)).collect(), incomplete: false, whole: true })); l.order(true);
        let since = std::time::Instant::now();
        l.names = pending.then(|| cx.spawn(async move |w, cx| {
            // what is missing is loading: looked at as it comes, at most 3 s
            while since.elapsed() < std::time::Duration::from_secs(3) {
                cx.background_executor().timer(std::time::Duration::from_millis(40)).await;
                let Ok(more) = w.update(cx, |w, cx| { if w.sug.list.as_ref().is_none_or(|l| l.id != id) { return false } let p = w.db_complete(&tab, &text, cur, cx).is_some_and(|x| x.2); if !p { w.sug_names(cx); w.sug_shown(false, cx); } p }) else { return }; if !more { return }
            }
            let _ = w.update(cx, |w, cx| if w.sug.list.as_ref().is_some_and(|l| l.id == id && !l.shown()) { w.sug_close(cx); });
        }));
    }
    /// The editor changed or its cursor moved: the list follows the word, or closes.
    fn sug_sync(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.sug.list.as_ref() else { return };
        let Some(st) = l.st.upgrade() else { self.sug.list = None; return };
        let (cur, len, one, text) = { let s = st.read(cx); (s.cursor(), s.text().len(), s.selected_range().is_empty(), s.text().clone()) };
        if one && len == l.len && cur == l.line + l.before.len() { return }
        let (line, row, before, _) = line_of(&text, cur); let changed = len != l.len;
        // (several cursors type: the line starts further on, and the word too when others are before it on its line)
        let mut lead = None;
        let here = one && (line == l.line || (changed && row == l.row)) && match &l.src {
            Src::File(p) => {
                let w = suggest::word_start(&before, &ext_of(p)); let same = before[..w] == l.lead || (changed && l.others > 0 && l.others == others(&st.read(cx).selections(), line, cur) && word_place(&before, w, l.others) == word_place(&l.before, l.lead.len(), l.others));
                lead = Some(before[..w].to_string()); same && (before.len() > w || l.empty_ok)
            }
            Src::Console(_) => changed && (before.len() < l.before.len() || before[l.before.len()..].chars().all(|c| c.is_alphanumeric() || "_.\"`[$:".contains(c))) && before.len() >= l.lead.len(),
        };
        if !here { self.sug_close(cx); return }
        let src = l.src.clone(); let shorter = before.len() < l.before.len();
        let l = self.sug.list.as_mut().unwrap(); let was = (l.line, l.lead.len());
        if let Some(lead) = lead.filter(|x| line != l.line || *x != l.lead) { l.line = line; l.lead = lead; let (now, lead) = (l.line, l.lead.clone()); for b in l.batches.iter_mut() { follow(b, was, (now, &lead)); } }
        l.line = line; l.before = before.clone(); l.len = len;
        match src {
            Src::Console(_) => self.sug_names(cx),
            Src::File(p) => {
                let b = self.sug_snip_rows(&p, cur, &before); let Some(l) = self.sug.list.as_mut() else { return };
                l.put(SNIPS, Some(b)); l.order(true);
                // asked again: who left some out, and who was asked for more than stands there now
                let mut due: Vec<usize> = l.batches.iter().filter(|b| b.from != SNIPS && (b.incomplete || (shorter && b.at > cur)) && !l.asked.contains_key(&b.from)).map(|b| b.from).collect();
                due.extend(l.failed.iter().filter(|(f, n)| **n <= TRIES && !l.asked.contains_key(f) && !l.batches.iter().any(|b| b.from == **f)).map(|x| *x.0));
                if !due.is_empty() { self.sug_ask(Some(due), cx); }
            }
        }
        self.sug_shown(true, cx);
    }
    /// The rows changed: drawn. `moved`: by a key, so the chosen one's text waits until the keys rest (an answer that joins does not
    /// make it wait again).
    fn sug_shown(&mut self, moved: bool, cx: &mut Context<Self>) {
        self.redraw(OVER, cx); let Some(l) = self.sug.list.as_mut() else { return };
        if !moved { if l.rest { self.sug_resolve(cx); } return }
        let id = l.id; l.rest = false;
        l.pause = Some(cx.spawn(async move |w, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = w.update(cx, |w, cx| { let Some(l) = w.sug.list.as_mut().filter(|l| l.id == id) else { return }; l.rest = true; if !l.about().is_empty() { w.redraw(OVER, cx); } w.sug_resolve(cx); });
        }));
    }
    /// What the chosen row's engine keeps for later is asked for.
    fn sug_resolve(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.sug.list.as_ref() else { return }; let Some(r) = l.rows.get(l.sel).copied() else { return };
        let (key, id) = (l.key(r), l.id); if key.0 == SNIPS || l.more.contains_key(&key) || l.resolving.as_ref().is_some_and(|x| x.0 == key) { return }
        let Src::File(path) = &l.src else { return }; let raw = l.item(r).raw.clone(); let Some(srv) = self.sug_engine(path, key.0) else { return };
        let k2 = key.clone();
        let task = cx.spawn(async move |w, cx| {
            let got = cx.background_executor().spawn(async move { srv.request("completionItem/resolve", raw).await.ok()?.ok().map(|v| more_of(&v)) }).await;
            let _ = w.update(cx, |w, cx| if let Some(l) = w.sug.list.as_mut().filter(|l| l.id == id) { if l.resolving.as_ref().is_some_and(|x| x.0 == k2) { l.resolving = None; } if l.more.len() > 500 { l.more.clear(); } let was = l.about(); l.more.insert(k2, got.unwrap_or_default()); if l.about() != was { w.redraw(OVER, cx); } });
        });
        if let Some(l) = self.sug.list.as_mut() { l.resolving = Some((key, task)); }
    }
    /// The engine a file's row came from, when it tells more about a row.
    fn sug_engine(&self, path: &str, from: usize) -> Option<std::sync::Arc<lsp::Server>> {
        let root = self.project()?.root.clone();
        let s = if from == 0 { self.lsp.server_of(path) } else { self.lsp.extras(&root, path, &self.lsp_tx).into_iter().nth(from - 1) }?;
        let has = s.caps.lock().unwrap()["completionProvider"]["resolveProvider"] == true; has.then_some(s)
    }
    /// Basic Completion (⌃Space): the list, whatever Settings say; in a console a single name goes in at once.
    pub fn sug_now(&mut self, src: Src, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        if self.sug.list.as_ref().is_some_and(|l| l.src == src && l.shown()) { return }
        self.sug.quiet = None; let console = matches!(src, Src::Console(_));
        self.sug_start(src, st, true, cx); let Some(l) = self.sug.list.as_ref() else { return };
        if console && l.names.is_none() && l.rows.len() == 1 { self.sug_accept(false, window, cx); return }
        if l.asked.is_empty() && l.names.is_none() && !l.shown() { self.sug.list = None; self.flash("No suggestions here", cx); }
    }
    /// `)` typed at the end of a call that a suggestion put in: over the one that is there. True: done.
    pub fn sug_over(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(st) = self.sug.ends.last().map(|x| x.0).and_then(|id| self.editors.docs.values().find(|d| d.state.entity_id() == id)).map(|d| d.state.clone()) else { return false };
        let s = st.read(cx); if !s.focus_handle(cx).is_focused(window) || s.selections().len() != 1 || !s.selected_range().is_empty() { return false }
        let (cur, after) = (s.cursor(), s.text().len() - s.cursor()); if s.text().char_at(cur) != Some(')') { return false }
        let Some(i) = self.sug.ends.iter().rposition(|x| *x == (st.entity_id(), after)) else { return false };
        self.sug.ends.remove(i); self.sug_close(cx); st.update(cx, |s, cx| s.set_selected_range(cur + 1..cur + 1, cx)); true
    }
    /// The keys the open list takes. True: taken.
    pub fn sug_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.sug_open(window, cx) { return false }
        // a snippet's whole prefix and Tab is that snippet, unless another row was chosen
        if key == "tab" && matches!(self.sug.list.as_ref().unwrap().src, Src::File(_)) && !self.sug.list.as_ref().unwrap().picked && self.snip_at_prefix(cx) { self.sug_close(cx); return false }
        let l = self.sug.list.as_mut().unwrap(); let n = l.rows.len();
        match key {
            "enter" | "tab" => { self.sug_accept(key == "tab", window, cx); return true }
            "escape" => { self.sug.quiet = Some((l.st.entity_id(), l.row, word_place(&l.before, l.lead.len(), l.others))); self.sug_close(cx); return true }
            "up" => l.sel = if l.sel == 0 { n - 1 } else { l.sel - 1 }, "down" => l.sel = (l.sel + 1) % n,
            "pageup" => l.sel = l.sel.saturating_sub(SHOWN - 1), "pagedown" => l.sel = (l.sel + SHOWN - 1).min(n - 1),
            _ => return false,
        }
        l.picked = true; l.scroll.scroll_to_item(l.sel, ScrollStrategy::Nearest); self.sug_shown(true, cx); true
    }
    /// The chosen row goes in. `rest`: in place of the whole word, also what stands after the cursor (Tab).
    pub fn sug_accept(&mut self, rest: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = self.sug.list.take() else { return }; self.redraw(OVER, cx);
        let (Some(st), Some(r)) = (l.st.upgrade(), l.rows.get(l.sel).copied()) else { return };
        let (batch, item, key) = (&l.batches[r.0 as usize], l.item(r).clone(), l.key(r)); let mut item = item; let more = l.more.get(&key).cloned();
        let (text, sels) = { let s = st.read(cx); (s.text().clone(), s.selections()) };
        let (path, ext) = match &l.src { Src::File(p) => (p.clone(), ext_of(p)), Src::Console(_) => (String::new(), "sql".to_string()) };
        let cursors: Vec<usize> = sels.iter().map(|(r, rev)| if *rev { r.start } else { r.end }).collect();
        let mut at: Vec<Range<usize>> = vec![];
        for r in suggest::ranges(batch, &item, &|o| { let (s, _, _, all) = line_of(&text, o); (s, all) }, &cursors, rest, &ext) { if at.iter().all(|x| r.end < x.start || x.end < r.start) { at.push(r); } }
        let Some(main) = at.first().cloned() else { return };
        let word = { let (s, _, _, line) = line_of(&text, cursors[0]); let from = text.clip_offset(cursors[0].saturating_sub(2000), sum_tree::Bias::Right).min(cursors[0]); Word { line, at: cursors[0] - s, above: text.slice(from..cursors[0]).to_string() } };
        if let Some(m) = &more { m.told(&mut item, &word, &ext); }
        // (its text was not waited for: what its engine says now, for the text the row was chosen in, still goes in)
        let late = if more.is_none() && key.0 != SNIPS && !path.is_empty() { self.sug_engine(&path, key.0).map(|s| s.request("completionItem/resolve", item.raw.clone())) } else { None };
        let e = self.sug_text(&path, &item, &text, &main, cx); let row = text.offset_to_point(main.start).row;
        // its other changes, for the text of now: they were made for the question's (the same but for the word typed since)
        let extra = if item.extra.is_empty() { more.as_ref().map(|m| m.extra.clone()).unwrap_or_default() } else { item.extra.clone() };
        let since = cursors[0] as isize - batch.at as isize; let q = batch.at;
        let place = |p: &lsp_types::Position| { let o = crate::ui::lspui::lsp_offset(&text, p); if since != 0 && p.line as usize == row && o >= q { (o as isize + since).max(0) as usize } else { o } };
        let mut other: Vec<(Range<usize>, String)> = extra.iter().map(|e| { let to = place(&e.range.end); (place(&e.range.start)..to, as_below(&ext, &text, to, &e.new_text)) }).filter(|(r, _)| r.start <= r.end && r.end <= text.len() && at.iter().all(|m| r.end <= m.start || m.end <= r.start)).collect();
        other = crate::core::lsp_files::edit_order(other.iter().map(|(r, t)| (r.start, r.end, t.as_str())).collect()).into_iter().map(|(a, b, t)| (a..b, t.to_string())).collect();
        let mut mains: Vec<(Range<usize>, String)> = at.iter().map(|r| (r.clone(), e.text.clone())).collect(); mains.sort_by_key(|m| std::cmp::Reverse(m.0.start));
        let after: Vec<(Range<usize>, String)> = other.iter().map(|(r, t)| (moved(r.start, &mains)..moved(r.end, &mains), t.clone())).collect();
        if !path.is_empty() { self.snip_leave(&path, main.start, cx); }
        let mut act = Act::start(&st, cx); act.put(&at, &e.text, window, cx); act.edits(&after, window, cx);
        // where each one's text begins now
        let starts: Vec<usize> = at.iter().map(|r| { let before = mains.iter().filter(|m| m.0.end <= r.start && m.0 != *r).map(|m| m.1.len() as isize - m.0.len() as isize).sum::<isize>(); moved((r.start as isize + before) as usize, &after) }).collect();
        self.sug_places(&path, &st, &e, &starts, act, window, cx);
        if path.is_empty() { return }
        self.sug_after(&path, &st, key.0, &item, window, cx);
        if let Some(ask) = late { let at = starts.iter().map(|s| *s..*s + e.text.len()).collect(); self.sug_late(&path, &st, ask, item, word, at, suggest::name_of(&e.text), window, cx); }
        if key.0 != SNIPS { self.sug_called(&path, &st, &e, at.len() == 1, cx); }
    }
    /// What goes in for a row at `main`, and its places to fill in.
    fn sug_text(&self, path: &str, item: &Item, text: &Rope, main: &Range<usize>, cx: &App) -> snippets::Expansion {
        let (_, row, _, all) = line_of(text, main.start); let indent: String = all.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let body = suggest::without_call(item, text.char_at(main.end));
        if item.snippet && (body == item.text || body.contains(['$', '\\'])) {
            let root = self.project().map(|p| p.root.clone()).unwrap_or_default(); let clip = if snippets::uses_clipboard(&body) { cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default() } else { String::new() };
            snippets::expand(&body, &snippets::Ctx::new(path, &root, "", &all, &text.slice(main.clone()).to_string(), row, &clip, &indent, &crate::ui::snippetsui::indent_unit(text)))
        } else { let t = suggest::indented(&body, &indent); snippets::Expansion { stops: vec![snippets::Stop { idx: 0, ranges: vec![t.len()..t.len()], choices: vec![] }], text: t } }
    }
    /// The text is in, beginning at `starts`: the cursors go to its places, and the act is done.
    #[allow(clippy::too_many_arguments)]
    fn sug_places(&mut self, path: &str, st: &Entity<EditorState>, e: &snippets::Expansion, starts: &[usize], act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let stops: Vec<snippets::Stop> = e.stops.iter().map(|s| snippets::Stop { idx: s.idx, choices: s.choices.clone(), ranges: starts.iter().flat_map(|b| s.ranges.iter().map(move |r| b + r.start..b + r.end)).collect() }).collect();
        if stops.len() == 1 || path.is_empty() { let to = stops.last().map(|s| s.ranges.iter().map(|r| (r.clone(), false)).collect()).unwrap_or_default(); st.update(cx, |s, cx| s.set_selections(to, cx)); } else { self.snip_start(path, st, stops, window, cx); }
        self.act_done(act, cx);
        // (a call with brackets of its own: typing `)` at its end steps over that one)
        self.sug.ends.retain(|x| x.0 == st.entity_id()); if self.sug.ends.len() > 20 { self.sug.ends.remove(0); }
        if starts.len() == 1 && e.text.ends_with(')') && (e.stops.len() > 1 || e.stops[0].ranges[0].end < e.text.len()) { let after = st.read(cx).text().len() - (starts[0] + e.text.len() - 1); self.sug.ends.push((st.entity_id(), after)); }
    }
    /// A call that was put in: what it takes.
    fn sug_called(&mut self, path: &str, st: &Entity<EditorState>, e: &snippets::Expansion, one: bool, cx: &mut Context<Self>) {
        // (its engine did not say whether it takes something, `new Collection()`: asked, and the cursor goes in when it does)
        if one && e.text.ends_with("()") && e.stops.len() == 1 && e.stops[0].ranges[0].start == e.text.len() { self.par_inside(path, st, cx); } else if e.text.contains('(') { self.par_after(path, st, cx); }
    }
    /// The `)` before the cursor belongs to a call that was put in, and the cursor goes before it: typing `)` steps over it.
    pub(crate) fn sug_step_in(&mut self, st: &Entity<EditorState>, cx: &mut Context<Self>) {
        let (cur, len) = { let s = st.read(cx); (s.cursor(), s.text().len()) }; if cur == 0 { return }
        self.sug.ends.push((st.entity_id(), len - (cur - 1))); st.update(cx, |s, cx| s.set_selected_range(cur - 1..cur - 1, cx));
    }
    /// The accepted row's brackets and import come later. The brackets: while its text and the cursors are as it left them. The import:
    /// when what is above its line is still the same and its name still there (it was not taken back). `at`: where the row is now.
    #[allow(clippy::too_many_arguments)]
    fn sug_late(&mut self, path: &str, st: &Entity<EditorState>, ask: lsp::Answer, item: Item, word: Word, at: Vec<Range<usize>>, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let (base, sels) = { let s = st.read(cx); (s.text().clone(), s.selections()) }; let top = line_of(&base, at[0].start).0; self.sug.next += 1; let id = self.sug.next;
        let task = cx.spawn_in(window, async move |w, cx| {
            let got = cx.background_executor().spawn(async move { ask.await.ok()?.ok().map(|v| more_of(&v)) }).await;
            let _ = w.update_in(cx, |w, window, cx| w.sug_late_got(id, got.unwrap_or_default(), window, cx));
        });
        self.sug.late.retain(|l| l.st.upgrade().is_some()); if self.sug.late.len() >= LATE { self.sug.late.remove(0); }
        self.sug.late.push(Late { id, st: st.downgrade(), path: path.to_string(), import: item.extra.is_empty(), item, word, at, sels, above: base.slice(0..top).to_string(), base, top, name, since: vec![], _task: task });
    }
    fn sug_late_got(&mut self, id: u64, more: More, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut l) = self.sug.late.iter().position(|l| l.id == id).map(|i| self.sug.late.remove(i)) else { return };
        let Some(st) = l.st.upgrade() else { return }; let (text, sels) = { let s = st.read(cx); (s.text().clone(), s.selections()) }; let ext = ext_of(&l.path);
        // (nothing else was done since: part of the accepted row's own act)
        let own = text.len() == l.base.len() && text == l.base;
        let call = own && sels == l.sels && { let was = (l.item.text.clone(), l.item.snippet); more.told(&mut l.item, &l.word, &ext); was != (l.item.text.clone(), l.item.snippet) };
        // its places are of the text it was accepted in: through the imports that came since (one of them the same: it is there)
        let extra = if l.import && l.stands(&text) { more.extra } else { vec![] };
        let list = crate::core::lsp_files::edit_order(extra.iter().map(|e| (crate::ui::lspui::lsp_offset(&l.base, &e.range.start), crate::ui::lspui::lsp_offset(&l.base, &e.range.end), e.new_text.as_str())).filter(|e| e.1 <= l.top).collect());
        let now = |o: usize| l.since.iter().fold(o, |o, e| moved(o, e));
        let list: Vec<(Range<usize>, String)> = list.into_iter().map(|(a, b, t)| (now(a)..now(b), t)).map(|(r, t)| { let t = as_below(&ext, &text, r.end, t); (r, t) }).filter(|(r, t)| !l.since.iter().flatten().any(|x| x.1 == *t && r.end >= t.len() && text.is_char_boundary(r.end - t.len()) && text.slice(r.end - t.len()..r.end) == t.as_str())).collect();
        if list.is_empty() && !call { return }
        let mut others: Vec<usize> = (0..self.sug.late.len()).filter(|i| { let o = &self.sug.late[*i]; o.st == l.st && o.stands(&text) }).collect();
        let mut act = if own { self.act_again(&st, cx) } else { Act::start(&st, cx) };
        let put = call.then(|| { let e = self.sug_text(&l.path, &l.item, &text, &l.at[0], cx); self.snip_leave(&l.path, l.at[0].start, cx); act.put(&l.at, &e.text, window, cx); e });
        act.edits(&list, window, cx);
        match &put {
            Some(e) => {
                let starts: Vec<usize> = l.at.iter().map(|r| { let more = l.at.iter().filter(|x| x.start < r.start).count() as isize * (e.text.len() as isize - r.len() as isize); moved((r.start as isize + more) as usize, &list) }).collect();
                self.sug_places(&l.path, &st, e, &starts, act, window, cx); self.sug_called(&l.path, &st, e, starts.len() == 1, cx);
            }
            None => { let sels = sels.into_iter().map(|(r, x)| (moved(r.start, &list)..moved(r.end, &list), x)).collect(); st.update(cx, |s, cx| s.set_selections(sels, cx)); self.act_done(act, cx); }
        }
        let text = st.read(cx).text().clone(); for i in others.drain(..) { let o = &mut self.sug.late[i]; o.above = text.slice(0..moved(o.above.len(), &list)).to_string(); o.since.push(list.clone()); }
    }
    /// What the row asks for once it is in: more suggestions, or a command of its engine.
    #[allow(clippy::too_many_arguments)]
    fn sug_after(&mut self, path: &str, st: &Entity<EditorState>, from: usize, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let c = &item.raw["command"]; let Some(name) = c["command"].as_str() else { return };
        if name.ends_with("triggerParameterHints") { self.par_after(path, st, cx); return }
        if name.ends_with("triggerSuggest") { let (ws, src, st) = (cx.weak_entity(), Src::File(path.to_string()), st.clone()); window.defer(cx, move |_, cx| { let _ = ws.update(cx, |w, cx| w.sug_start(src, &st, false, cx)); }); return }
        let Some(srv) = (if from == 0 { self.lsp.server_of(path) } else { self.project().map(|p| p.root.clone()).and_then(|root| self.lsp.extras(&root, path, &self.lsp_tx).into_iter().nth(from - 1)) }) else { return };
        let has = srv.caps.lock().unwrap()["executeCommandProvider"]["commands"].as_array().is_some_and(|a| a.iter().any(|x| x == name));
        if has { let p = json!({"command": name, "arguments": c["arguments"]}); cx.background_spawn(async move { let _ = srv.request("workspace/executeCommand", p).await; }).detach(); }
    }
    /// Whether the list is over its line now (there is no room under it): parameter help goes to the other side.
    pub(crate) fn sug_over_line(&self, view: gpui_kit::Size<gpui_kit::Pixels>, line: gpui_kit::Bounds<gpui_kit::Pixels>) -> bool { self.sug.list.as_ref().is_some_and(|l| l.shown() && !l.under(view, line).0) }
    /// The list at the word, over the window.
    pub(crate) fn sug_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.sug.list.is_none() { return None }
        // (its editor has not the keyboard any more, or another tab is shown: it is closed)
        let on = self.sug.list.as_ref().and_then(|l| l.st.upgrade()).is_some_and(|s| s.read(cx).focus_handle(cx).is_focused(window));
        if !on { self.sug.list = None; return None }
        let l = self.sug.list.as_ref()?; if !l.shown() { return None }
        let (st, word) = (l.st.upgrade()?, l.line + l.lead.len());
        let place = st.read(cx).range_to_bounds(&(word..word))?; let view = window.viewport_size();
        // (drawn from the editor's last layout: when that changes in this frame, once more)
        let (st2, me) = (st.downgrade(), cx.weak_entity());
        let follow = gpui_kit::canvas(|_, _, _| {}, move |_, _, window, cx| { let now = st2.upgrade().and_then(|s| s.read(cx).range_to_bounds(&(word..word))); if now != Some(place) { let me = me.clone(); window.on_next_frame(move |_, cx| { let _ = me.update(cx, |w, cx| w.redraw(OVER, cx)); }); } }).absolute().size_0();
        let wide = l.rows.iter().take(60).map(|r| { let i = l.item(*r); i.label.chars().count() + i.detail.chars().count().min(36) }).max().unwrap_or(0);
        let gap = gpui_kit::px(8.); let w = px(wide as f32 * 7.7 + 60.).clamp(px(240.), px(560.)).min(view.width - gap * 2.); let rows = l.rows.len().min(SHOWN);
        let left = (place.origin.x - px(30.)).min(view.width - w - gap).max(gap);
        let (below, _) = l.under(view, place);
        // what is known of the chosen row: beside the list, or in it when there is no room beside, else on the other side of the
        // line (where the parameter box may be); always inside the window
        let doc = l.about(); let name = l.item(l.rows[l.sel.min(l.rows.len() - 1)]).label.clone();
        let dw = px(340.); let (right, before) = (view.width - left - w - gap, left - gap); let side = if right >= dw { Some(left + w + px(4.)) } else if before >= dw { Some(left - dw - px(4.)) } else { None };
        let (here, there) = { let (under, over) = (view.height - place.bottom() - px(2.) - gap, place.top() - px(2.) - gap); if below { (under, over) } else { (over, under) } };
        let (at, high) = match side {
            Some(_) if here >= px(120.) => (Doc::Beside, here.min(px(260.))),
            None if here - px(rows as f32 * ROW + 8.) >= px(60.) => (Doc::Inside, (here - px(rows as f32 * ROW + 8.)).min(px(110.))),
            _ if there >= px(60.) && !self.par.now.as_ref().is_some_and(|p| p.is_told()) => (Doc::Over, there.min(px(260.))),
            _ => (Doc::Off, px(0.)) };
        let (tt, scroll, n) = (*t, l.scroll.clone(), l.rows.len());
        let list = gpui_kit::uniform_list("sg-list", n, cx.processor(move |w: &mut Workspace, range: Range<usize>, _window, cx| {
            #[cfg(test)] LONG_ROWS.with(|c| c.set(c.get() + range.len()));
            let Some(l) = w.sug.list.as_ref() else { return vec![] }; let typed = &l.before[l.lead.len()..];
            range.filter_map(|i| l.rows.get(i).map(|r| (i, l.item(*r)))).map(|(i, x)| row(&tt, i, x, i == l.sel, typed, cx)).collect()
        })).track_scroll(&scroll).h(px(rows as f32 * ROW)).w_full();
        let card = |t: &Theme| div().occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).bg(t.modal).border_1().border_color(t.bd2).rounded(px(10.)).shadow_lg().overflow_hidden();
        let text = (at != Doc::Off && !doc.trim().is_empty()).then(|| div().id("sg-doc").relative().child(probe("sg-doc")).px(px(12.)).py(px(8.)).max_h(high).overflow_y_scroll().text_size(px(12.5)).text_color(t.mu)
            .child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("sg-doc-{name}"))), &doc, t, 12.5, cx)));
        let (inside, beside) = if at == Doc::Inside { (text, None) } else { (None, text) };
        let main = card(t).absolute().left(left).w(w).p(px(3.)).child(div().child(probe("sg-list")));
        // (at the end away from the line: the rows stay where they are when it comes)
        let main = match inside { Some(x) if below => main.child(list).child(div().border_t_1().border_color(t.bd).child(x)), Some(x) => main.child(div().border_b_1().border_color(t.bd).child(x)).child(list), None => main.child(list) };
        let y = |d: gpui_kit::Div, under: bool| if under { d.top(place.bottom() + px(2.)) } else { d.bottom(view.height - place.top() + px(2.)) };
        Some(div().absolute().inset_0().child(follow).child(y(main, below)).when_some(beside, |d, x| d.child(if at == Doc::Over { y(card(t).absolute().left(left).w(w.max(dw).min(view.width - left - gap)).child(x), !below) } else { y(card(t).absolute().left(side.unwrap_or_default()).w(dw).child(x), below) })).into_any_element())
    }
}
impl More {
    /// The row as its engine told it: its text with a call's brackets.
    fn told(&self, item: &mut Item, w: &Word, ext: &str) {
        if let Some((t, s)) = self.put.as_ref().filter(|(t, _)| item.snippet || item.text.strip_suffix("()") != Some(t)) { item.text = t.clone(); item.snippet = *s; }
        if let Some(call) = self.call.as_ref().filter(|_| suggest::is_script(ext)) { suggest::told_call(item, call, &w.line, w.at, &w.above); }
    }
}
/// Where the chosen row's text is.
#[derive(Clone, Copy, PartialEq)]
enum Doc { Beside, Inside, Over, Off }
impl Late {
    /// What is above the row's line is as it was, and the row is still in.
    fn stands(&self, text: &Rope) -> bool {
        let n = self.above.len(); if n > text.len() || !text.is_char_boundary(n) || text.slice(0..n) != self.above.as_str() { return false }
        let line = line_of(text, n).3; let wordy = |c: char| c.is_alphanumeric() || c == '_';
        line.match_indices(&self.name).any(|(i, m)| !line[..i].ends_with(wordy) && !line[i + m.len()..].starts_with(wordy))
    }
}
/// An answer goes with its line: `was`: where that started and how long the text before the word was, and now (that text).
fn follow(b: &mut Batch, was: (usize, usize), now: (usize, &str)) {
    if was == (now.0, now.1.len()) { return } let Some(word) = b.lead.get(was.1..).filter(|_| b.at >= was.0 + was.1) else { return };
    b.lead = format!("{}{word}", now.1); b.at = b.at - was.0 - was.1 + now.0 + now.1.len();
}
fn signs(caps: &Value) -> Vec<char> { caps["completionProvider"]["triggerCharacters"].as_array().into_iter().flatten().filter_map(|x| x.as_str()?.chars().next()).collect() }
/// A helper's text for this place of a file, indented as the script it goes into (`suggest::import_as_below`).
pub(crate) fn as_below(ext: &str, text: &gpui_component::input::Rope, at: usize, new: &str) -> String {
    if !matches!(ext, "svelte" | "vue") || at > text.len() { return new.to_string() }
    let to = text.clip_offset((at + 2000).min(text.len()), sum_tree::Bias::Left); suggest::import_as_below(ext, new, &text.slice(at..to).to_string()).unwrap_or_else(|| new.to_string())
}
fn more_of(v: &Value) -> More { More { call: suggest::call_told(v["detail"].as_str().unwrap_or("")), detail: v["detail"].as_str().unwrap_or("").chars().take(600).collect(), doc: suggest::doc_of(&v["documentation"]), extra: serde_json::from_value(v["additionalTextEdits"].clone()).unwrap_or_default(),
    put: v["textEdit"]["newText"].as_str().or(v["insertText"].as_str()).map(|t| (t.to_string(), v["insertTextFormat"] == 2)) } }

/// The sign of a row's kind (LSP's CompletionItemKind): a letter and its colour.
fn sign_of(t: &Theme, kind: u8) -> (&'static str, gpui_kit::Hsla) {
    match kind { 2 | 4 => ("m", t.syn_fn), 3 => ("f", t.syn_fn), 5 | 10 => ("p", t.syn_prop), 6 => ("v", t.syn_num), 7 => ("C", t.syn_type), 8 => ("I", t.syn_type), 9 | 19 => ("M", t.syn_meta), 13 => ("E", t.syn_type), 20 | 21 | 12 => ("c", t.syn_num), 14 => ("k", t.syn_kw), 15 => ("s", t.clay), 17 | 18 => ("F", t.mu), 22 => ("S", t.syn_type), 25 => ("T", t.syn_type), _ => ("·", t.mu) }
}
fn row(t: &Theme, i: usize, x: &Item, on: bool, typed: &str, cx: &mut Context<Workspace>) -> AnyElement {
    let (sign, color) = sign_of(t, x.kind);
    // the letters what is typed stands for (a name matched by another text of its: from its beginning)
    let hits = suggest::hits(&x.label, typed).unwrap_or_default(); let mut marks: Vec<(Range<usize>, HighlightStyle)> = vec![]; let mut h = hits.iter().peekable();
    for (k, (b, c)) in x.label.char_indices().enumerate() { if h.peek() == Some(&&k) { h.next(); match marks.last_mut() { Some(m) if m.0.end == b => m.0.end = b + c.len_utf8(), _ => marks.push((b..b + c.len_utf8(), HighlightStyle { color: Some(t.blue), ..Default::default() })) } } }
    div().id(("sg-row", i)).relative().child(probe(format!("sg-{i}"))).h(px(ROW)).w_full().px(px(6.)).flex().items_center().gap(px(8.)).rounded(px(6.)).cursor_pointer().font_family(MONO).text_size(px(13.)).when(on, |d| d.bg(t.sel)).when(!on, |d| d.hover(|s| s.bg(t.hover)))
        .child(div().flex_none().w(px(16.)).text_size(px(12.)).text_color(color).flex().justify_center().child(sign))
        .child(div().flex_1().min_w(px(80.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(if x.old { t.fa } else { t.tx }).when(x.old, |d| d.line_through()).child(StyledText::new(x.label.clone()).with_highlights(marks)))
        .when(!x.detail.is_empty(), |d| d.child(div().min_w_0().max_w(gpui_kit::relative(0.5)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(t.mu).child(x.detail.clone())))
        .on_click(cx.listener(move |w, _, window, cx| { if let Some(l) = w.sug.list.as_mut() { l.sel = i; } w.sug_accept(false, window, cx); })).into_any_element()
}
