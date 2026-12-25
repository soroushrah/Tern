//! The editor area (EditorArea.tsx): file tabs with badge, unsaved / Claude dot and close; breadcrumbs; the code editor.
use crate::core::{bigfile, fsx};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::tree::file_badge;
use gpui_component::input::{Editor, EditorState, InputEvent, Rope, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription, Window};
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use std::collections::HashMap;

/// The editor's grammar for a file (tree-sitter grammars bundled with gpui-component: core/fsx.rs language_of).
pub fn language_for(path: &str) -> &'static str { fsx::language_of(path).0 }

pub struct Doc { pub state: Entity<EditorState>,
    /** the text its file has: the pieces of it that were not edited are the editor's own (no second copy of the file) */ pub saved: Rope,
    /** (0.18.2) over 5 MB, or with a very long line (core/bigfile.rs `is_large`): edited and saved as text only, without colours, structure and helpers */ pub large: bool, _subs: [Subscription; 2],
    /** the text at its last edit (`edits_of`) */ last: std::rc::Rc<std::cell::RefCell<Rope>>, /** bytes of old and new text the reloads from disk left in its undo history */ pub held: usize,
    /** whether the text differs from `saved`, known for this very text (the editor's rope, shared: any edit or new
    text makes another one) and forgotten when `saved` changes: the frame asks for every tab, so it never compares
    (or copies) whole texts each time */
    dirty: std::cell::RefCell<Option<(Rope, bool)>> }

#[derive(Default)]
pub struct Editors { pub docs: HashMap<String, Doc>,
    /// open files with unsaved edits whose file changed on disk since (the bar: Load the disk version / Keep mine)
    pub changed: std::collections::HashSet<String>,
    /// open files deleted on disk (the tab says so; saving puts the file back)
    pub gone: std::collections::HashSet<String>,
    /// files open in a tab that are not text: a picture, or a card (Quick Look, Open with Default App…)
    pub views: HashMap<String, View>,
    /// (0.18.2) the ones larger than the editor takes: read only, the part in view (ui/bigview.rs)
    pub big: HashMap<String, crate::ui::bigview::BigRef>,
    /// open files with no unsaved edits that became larger than the editor takes: they go on in that view
    pub outgrew: Vec<String>,
    /// tabs whose file could not be shown (not there, not readable): not tried again every frame
    pub failed: std::collections::HashSet<String>,
    /// (0.18.1) files whose last save failed, with why: the bar over them says it (Try Again, Discard Changes), and their tab,
    /// their project and Tern do not close without a word
    pub unsaved: HashMap<String, String>,
    /// unsaved edits of a file that was renamed or moved: put back in its editor when it opens under the new name
    pub carry: HashMap<String, String>,
    /// (0.18.1) files that Auto-save writes in a moment: what is typed until then goes with that save
    pub due: std::collections::HashSet<String>,
    /// (0.18.2) the size and time each file had when it was last read, or written: with the same ones it is not read again
    pub looked: HashMap<String, (u64, u128)>,
    /// the texts sent to another machine for each file and not answered yet, oldest first (an answer with one of them
    /// is this editor's own save, not another writer)
    pub sent: HashMap<String, Vec<Rope>>,
    /// the language servers: told when a tab closes, and about text put into an editor from disk or another machine
    pub lsp: Option<std::sync::Arc<crate::core::lsp::Hub>> }

/// A tab for a file that is not text.
#[derive(Clone, Debug, Default)]
pub struct View { pub kind: crate::core::filetypes::Kind, /** (0.18.2) read only, the part in view (ui/bigview.rs) */ pub big: bool, pub size: Option<u64>, /** its content is UTF-8 text after all */ pub text_ok: bool,
    /** why the editor cannot take it, when its name says text ("Larger than 5 MB…", "Not UTF-8 text") */ pub why: Option<String>,
    /** the file's size and change time when it was read (it is read again only when they change) */ pub stamp: Option<(u64, u128)> }

/// Each edit of a file's text, with the text before it (what is kept about its lines moves along).
fn edits_of(path: &str, state: &Entity<EditorState>, last: std::rc::Rc<std::cell::RefCell<Rope>>, cx: &mut Context<Workspace>) -> Subscription {
    let p = path.to_string();
    cx.subscribe(state, move |w: &mut Workspace, _, ev: &gpui_component::input::InputEditsEvent, cx| { let mut last = last.borrow_mut(); w.problems_move(&p, &last, ev, cx); w.run_edits(&p, &mut last, ev) })
}
/// `text` as pieces: the editor's own when they say the same.
fn shared(own: &Rope, text: &str) -> Rope { if *own == text { own.clone() } else { Rope::from_str(text) } }
fn differ(a: &Rope, b: &Rope) -> bool { crate::core::lsp::rope_change(a, b).is_some() }
impl Doc {
    /// (0.18.2) The file's text is this now, and the editor shows it: only what differs is put in, so the cursor, the selection and
    /// the place the person reads stay; at the end of a growing log the view stays at the end.
    fn take<V: 'static>(&mut self, path: &str, text: &str, window: &mut Window, cx: &mut Context<V>) {
        self.held += put(&self.state, text, self.held, window, cx);
        // (put in whole: there is no edit to follow. Else `edits_of` hears of it in a moment, and needs the text before it)
        if self.held > HELD { self.held = 0; *self.last.borrow_mut() = self.state.read(cx).text().clone(); } self.saved = shared(self.state.read(cx).text(), text); self.dirty.replace(None);
        let large = bigfile::is_large(text); if large != self.large { self.large = large; let lang = if large { "text" } else { language_for(path) }; self.state.update(cx, |s, cx| s.set_highlighter(lang, cx)); }
    }
}
/// Reloads from disk leave at most this much text in a file's undo history (a report of 2 MB written anew every minute: gigabytes
/// after a day). Over it the history begins anew.
const HELD: usize = 4 << 20;
/// Put `text` in an editor as one edit of what differs (see `Doc::take`). `held`: what earlier ones left in the undo history; the
/// bytes this one adds to it.
fn put<V: 'static>(st: &Entity<EditorState>, text: &str, held: usize, window: &mut Window, cx: &mut Context<V>) -> usize {
    let new = Rope::from_str(text);
    st.update(cx, |s, cx| {
        let old = s.text().clone(); let Some((a, b, c)) = crate::core::lsp::rope_change(&old, &new) else { return 0 }; let more = b - a + c - a;
        let (rows, was) = (new.lines_len(), old.lines_len()); let (y, high, lh) = (s.scroll_y_f64(), s.content_height_f64(), s.line_height().map_or(0., f64::from)); let shown = s.visible_row_range();
        let at_end = b == old.len() && was > 1 && shown.as_ref().is_some_and(|r| r.end >= was); let above = shown.is_some_and(|r| old.offset_to_point(b).row < r.start);
        let (top, sel) = (s.scroll_offset(), s.selections()); let moved = |i: usize| if i <= a { i } else if i >= b { i - b + c } else { a + (i - a).min(c - a) };
        if held + more > HELD { s.set_value(text.to_string(), window, cx); } else { s.set_selected_range(a..b, cx); s.replace(new.slice(a..c).to_string(), window, cx); }
        s.set_selections(sel.into_iter().map(|(r, back)| (moved(r.start)..moved(r.end), back)).collect(), cx);
        // (the same lines stay on the screen: what came in above them, or at the end they are at, moves the view along)
        let y = if at_end || above { y - (rows as f64 - was as f64) * lh } else { y }; s.set_scroll_offset(top, cx); s.set_scroll_y_f64(y.min(0.), cx);
        // (new last lines that take more than one row each: known once they are laid out)
        if at_end { cx.on_next_frame(window, move |s, window, cx| cx.on_next_frame(window, move |s, _, cx| { let more = s.content_height_f64() - high - (rows as f64 - was as f64) * lh; if more > 1. && lh > 0. { s.scroll_by_y_f64(-more, cx); } let _ = s; })); }
        more
    })
}
/// Why a file was not saved: its question is open.
pub const ASKED: &str = "Choose which version to keep first: Load Disk Version or Keep Mine";
impl Editors {
    /// The document for a file, opened (read from disk) the first time.
    pub fn open(&mut self, path: &str, window: &mut Window, cx: &mut Context<Workspace>, on_change: impl Fn(&mut Workspace, &str, &mut Context<Workspace>) + 'static) -> Result<(), String> {
        if self.docs.contains_key(path) { return Ok(()) }
        let n = crate::ui::viewer::stamp(path); let text = bigfile::read_text(path)?; self.open_text(path, text, window, cx, on_change); if let Some(n) = n { self.looked.insert(path.to_string(), n); } Ok(())
    }
    /// Open a file whose text came from elsewhere (another Mac).
    pub fn open_text(&mut self, path: &str, text: String, window: &mut Window, cx: &mut Context<Workspace>, on_change: impl Fn(&mut Workspace, &str, &mut Context<Workspace>) + 'static) {
        if self.docs.contains_key(path) { return }
        let large = bigfile::is_large(&text); let lang = if large { "text" } else { language_for(path) };
        let text: SharedString = text.into(); let t2 = text.clone();
        let state = cx.new(|cx| EditorState::new(window, cx).language(lang).default_value(t2));
        let p = path.to_string();
        let sub = cx.subscribe(&state, move |v, _st, ev: &InputEvent, cx| { if matches!(ev, InputEvent::Change) { on_change(v, &p, cx); } });
        let last = std::rc::Rc::new(std::cell::RefCell::new(state.read(cx).text().clone())); let edits = edits_of(path, &state, last.clone(), cx); let saved = shared(state.read(cx).text(), &text);
        self.docs.insert(path.to_string(), Doc { state, saved, large, _subs: [edits, sub], last, held: 0, dirty: Default::default() });
    }
    /// Over 5 MB: its text can be edited and saved, and nothing reads all of it at every change.
    pub fn is_large(&self, path: &str) -> bool { self.docs.get(path).is_some_and(|d| d.large) }
    /// New text of a file from another Mac: shown unless you have unsaved edits in it.
    /// The file's text from disk or the other machine, for an editor with no unsaved edits and no open question.
    /// True when the editor took it.
    pub fn reload_text<V: 'static>(&mut self, path: &str, text: String, window: &mut Window, cx: &mut Context<V>) -> bool {
        if self.changed.contains(path) { return false }
        let Some(d) = self.docs.get_mut(path) else { return false };
        if differ(d.state.read(cx).text(), &d.saved) || d.saved == text.as_str() { return false }
        d.take(path, &text, window, cx);
        self.told(path, cx);
        true
    }
    /// The other machine wrote this text: it is the file's saved text now (edits made since stay unsaved).
    pub fn confirm(&mut self, path: &str, text: Rope) { self.unsaved.remove(path); if let Some(d) = self.docs.get_mut(path) { d.saved = text; d.dirty.replace(None); } }
    /// Put this text in the editor as unsaved edits (a save that was refused: still the user's to keep).
    pub fn set_unsaved<V: 'static>(&mut self, path: &str, text: String, window: &mut Window, cx: &mut Context<V>) {
        if let Some(d) = self.docs.get_mut(path) { d.state.update(cx, |s, cx| s.set_value(text, window, cx)); *d.last.borrow_mut() = d.state.read(cx).text().clone(); d.held = 0; d.dirty.replace(None); }
        self.told(path, cx);
    }
    /// Put this text in the editor as the file's saved text (the user chose the other machine's version).
    pub fn set_text<V: 'static>(&mut self, path: &str, text: &str, window: &mut Window, cx: &mut Context<V>) {
        let Some(d) = self.docs.get_mut(path) else { return };
        d.take(path, text, window, cx);
        self.unsaved.remove(path); self.told(path, cx);
    }
    pub fn is_dirty(&self, path: &str, cx: &App) -> bool {
        let Some(d) = self.docs.get(path) else { return false };
        let text = d.state.read(cx).text();
        // the same rope as last time (no edit since: an edit makes a new one): the same answer, in O(1)
        if let Some((seen, dirty)) = d.dirty.borrow().as_ref() { if ropey::extra::esoterica::ropes_are_instances(seen, text) { return *dirty } }
        // compared in place (pieces no edit touched are the same ones in both), once per edit
        let dirty = text.len() != d.saved.len() || differ(text, &d.saved);
        d.dirty.replace(Some((text.clone(), dirty))); dirty
    }
    /// The language server that has this file open hears its new text (put in without an edit event: from disk, the
    /// other machine, a choice in the bar).
    fn told(&self, path: &str, cx: &App) {
        let (Some(h), Some(d), Some(info)) = (self.lsp.as_ref(), self.docs.get(path), crate::core::lsp::lang_info(path)) else { return }; if d.large { h.closed(path); return }
        if let Some(s) = h.server_of(path).filter(|s| s.has(path)) { s.sync(path, info.lang_id, &crate::ui::lspui::text_now(d.state.read(cx).text())); }
    }
    /// (0.18.2) A file of this device has a text this editor never showed (Claude, git or another program wrote it a moment ago, or no
    /// watcher sees it): the person is asked which one to keep, before anything is written over it.
    pub fn asks(&mut self, path: &str) -> bool {
        if crate::core::remote::is_remote(path) || self.changed.contains(path) { return self.changed.contains(path) }
        let Some(now) = crate::ui::viewer::stamp(path) else { return false }; if self.looked.get(path) == Some(&now) { return false } let Some(d) = self.docs.get(path) else { return false };
        // (one that is not UTF-8 any more, too large, or cannot be read is not the text shown here either)
        match bigfile::read_text(path) { Ok(t) if d.saved == t.as_str() => { self.looked.insert(path.to_string(), now); false } Err(_) if !std::path::Path::new(path).is_file() => false, _ => { self.changed.insert(path.to_string()); self.unsaved.remove(path); true } }
    }
    /// The only way a file is saved, but for the person's own word (`write_over`): a text of the disk that this editor never showed is asked
    /// about first, whoever saves (Auto-save, ⌘S, Reformat, Try Again, a tool of Claude's).
    pub fn save(&mut self, path: &str, cx: &App) -> Result<(), String> {
        // (without edits there is nothing to write: what is on disk is shown when it is read again)
        if self.nothing_to_save(path, cx) { self.unsaved.remove(path); return Ok(()) }
        if !crate::core::remote::is_remote(path) && self.asks(path) { return Err(ASKED.into()) }
        self.write_over(path, cx)
    }
    /// A file of this device that is on disk and has no edits here.
    pub fn nothing_to_save(&self, path: &str, cx: &App) -> bool { !crate::core::remote::is_remote(path) && self.docs.contains_key(path) && !self.is_dirty(path, cx) && std::path::Path::new(path).is_file() }
    /// Saved, whatever its file has now: the person was asked, and saves (⌘S while the bar is open).
    pub fn write_over(&mut self, path: &str, cx: &App) -> Result<(), String> {
        let Some(d) = self.docs.get_mut(path) else { return Ok(()) };
        let text = d.state.read(cx).text().clone();
        // a file of another machine counts as saved when that machine wrote it (RemoteUi::Saved → confirm); while a
        // question about it is open (it changed there) nothing is sent: the user chooses first
        if crate::core::remote::is_remote(path) { if self.changed.contains(path) { return Err("Choose which version to keep first: Load Their Version, Keep Mine or Discard Mine".into()) } { let v = self.sent.entry(path.to_string()).or_default(); v.push(text.clone()); if v.len() > 16 { v.remove(0); } } crate::core::remote::write_async(path, &text.to_string()); return Ok(()) }
        if let Err(e) = fsx::write_pieces(path, &|| text.chunks()) { self.unsaved.insert(path.to_string(), e.clone()); return Err(e) }
        // (0.9.1) Local History keeps the saved version (in the background; core/localhistory.rs)
        crate::core::localhistory::snapshot_rope(path, &text, "Saved");
        if let Some(n) = crate::ui::viewer::stamp(path) { self.looked.insert(path.to_string(), n); }
        d.saved = text; d.dirty.replace(None); self.changed.remove(path); self.gone.remove(path); self.unsaved.remove(path); Ok(())
    }
    pub fn close(&mut self, path: &str) { if self.docs.remove(path).is_some() { if let Some(h) = &self.lsp { h.closed(path); } } self.changed.remove(path); self.gone.remove(path); self.views.remove(path); self.big.remove(path); self.failed.remove(path); self.sent.remove(path); self.looked.remove(path); self.unsaved.remove(path); if crate::core::remote::is_remote(path) { crate::core::remote::forget(path); } }
    /// A formatter wrote this text while the person typed: it counts as seen, and the edits here stay, to be saved over it. Anything else
    /// that is on disk by now is asked about.
    pub fn formatted(&mut self, path: &str, text: Option<&str>) { let n = crate::ui::viewer::stamp(path); if let (Ok(t), Some(d)) = (bigfile::read_text(path), self.docs.get_mut(path)) && text == Some(t.as_str()) { d.saved = Rope::from_str(&t); d.dirty.replace(None); if let Some(n) = n { self.looked.insert(path.to_string(), n); } } }
    /// The bar's choice for a file changed on disk while it had unsaved edits: the disk's text, or keep the edits
    /// (the next save writes them over the disk's). Err: the disk's text cannot be shown; the question stays.
    pub fn take_disk<V: 'static>(&mut self, path: &str, disk: bool, window: &mut Window, cx: &mut Context<V>) -> Result<(), String> {
        let Some(d) = self.docs.get_mut(path) else { return Ok(()) }; let now = crate::ui::viewer::stamp(path);
        let text = match bigfile::read_text(path) { Err(e) if disk && e != bigfile::HUGE => return Err(e), r => r };
        self.changed.remove(path); self.unsaved.remove(path); if let Some(n) = now { self.looked.insert(path.to_string(), n); }
        let Ok(text) = text else { if disk { self.outgrew.push(path.to_string()); } else { d.saved = Rope::new(); d.dirty.replace(None); } return Ok(()) };
        if disk { d.take(path, &text, window, cx); } else { d.saved = Rope::from_str(&text); }
        d.dirty.replace(None);
        if disk { self.told(path, cx); }
        Ok(())
    }
    /// Files changed on disk (by Claude, git, a checkpoint) reload in the editor unless they have unsaved edits.
    pub fn reload_clean<V: 'static>(&mut self, window: &mut Window, cx: &mut Context<V>) { self.reload_clean_in(None, window, cx) }
    /// The same for the open files in one folder (or that one file) only: the tree's "Reload from Disk" (0.9.1).
    pub fn reload_clean_in<V: 'static>(&mut self, under: Option<&str>, window: &mut Window, cx: &mut Context<V>) {
        let mut reloaded = vec![];
        for (path, d) in self.docs.iter_mut() {
            if crate::core::remote::is_remote(path) { continue }
            if let Some(u) = under { if path != u && !path.starts_with(&format!("{}/", u.trim_end_matches('/'))) { continue } }
            // (its size and time are those of the last look: it is the same text, not read again)
            let now = crate::ui::viewer::stamp(path); if now.is_some() && self.looked.get(path) == now.as_ref() { self.gone.remove(path); continue }
            let disk = match bigfile::read_text(path) {
                Ok(t) => { self.gone.remove(path); t }
                // (it grew past what the editor takes: with unsaved edits the person is asked, as always)
                Err(e) if e == bigfile::HUGE => { if differ(d.state.read(cx).text(), &d.saved) { self.changed.insert(path.clone()); } else { self.outgrew.push(path.clone()); } if let Some(n) = now { self.looked.insert(path.clone(), n); } continue }
                // (it is there and cannot be shown, not UTF-8 any more: said, and looked at again only when it changes)
                Err(_) => { match now { Some(n) if std::path::Path::new(path).is_file() => { self.gone.remove(path); self.changed.insert(path.clone()); self.looked.insert(path.clone(), n); } _ if !std::path::Path::new(path).exists() => { self.gone.insert(path.clone()); } Some(n) => { self.looked.insert(path.clone(), n); } None => {} } continue }
            };
            if let Some(n) = now { self.looked.insert(path.clone(), n); }
            // (what it had before is there again: nothing to ask)
            if differ(d.state.read(cx).text(), &d.saved) { if d.saved != disk.as_str() { self.changed.insert(path.clone()); } else { self.changed.remove(path); } continue }
            if d.saved != disk.as_str() { d.take(path, &disk, window, cx); reloaded.push(path.clone()); }
            self.changed.remove(path);
        }
        for p in reloaded { self.told(&p, cx); }
    }
    /// Files of this device with edits that are not saved.
    pub fn dirty_here(&self, cx: &App) -> Vec<String> { let mut v: Vec<String> = self.docs.keys().filter(|p| self.is_dirty(p, cx)).chain(self.carry.keys().filter(|p| !self.docs.contains_key(*p))).filter(|p| !crate::core::remote::is_remote(p)).cloned().collect(); v.sort(); v }
    /// The unsaved text of a file of this device whose tab was not shown since it was renamed, into the file.
    pub fn save_carried(&mut self, path: &str) -> Result<(), String> {
        let Some(text) = self.carry.get(path) else { return Ok(()) };
        // (it changed since its editor closed, or was asked about before the renaming: its tab asks)
        if self.changed.contains(path) || std::path::Path::new(path).is_file() && crate::ui::viewer::stamp(path).is_some_and(|n| self.looked.get(path).is_some_and(|l| *l != n)) { self.changed.insert(path.to_string()); return Err(ASKED.into()) }
        if let Err(e) = fsx::write_file(path, text) { self.unsaved.insert(path.to_string(), e.clone()); return Err(e) }
        crate::core::localhistory::snapshot_later(path, Some(text.clone()), "Saved", "");
        self.carry.remove(path); self.unsaved.remove(path); Ok(())
    }
    /// Save every unsaved file (before Claude reads the project).
    pub fn save_all(&mut self, cx: &App) { let paths: Vec<String> = self.docs.keys().cloned().collect(); for p in paths { if self.is_dirty(&p, cx) && !self.changed.contains(&p) { let _ = self.save(&p, cx); } }
        let left: Vec<String> = self.carry.keys().filter(|p| !crate::core::remote::is_remote(p) && !self.docs.contains_key(*p)).cloned().collect(); for p in left { let _ = self.save_carried(&p); } }
}

/// The file tabs of a bar (an editor group's; drawn in `Workspace::tab_bar` by `file_tabs`); `tag`: each tab's name
/// ("tab" → "tab:<path>", `wins::tab_probe`).
#[allow(clippy::too_many_arguments)]
pub fn file_tab_items(t: &Theme, tag: &str, tabs: &[String], gone: &std::collections::HashSet<String>, active: Option<&str>, dirty: &dyn Fn(&str) -> bool, claude: &[String], on: &dyn Fn(gpui_kit::Stateful<gpui_kit::Div>, String) -> AnyElement, close: &dyn Fn(gpui_kit::Stateful<gpui_kit::Div>, String) -> gpui_kit::Stateful<gpui_kit::Div>) -> Vec<AnyElement> {
    tabs.iter().map(|p| {
        let is = Some(p.as_str()) == active; let name = p.rsplit('/').next().unwrap_or(p).to_string();
        let tab = div().id(SharedString::from(format!("{tag}:{p}"))).relative().child(probe(format!("{tag}:{p}"))).h(px(32.)).flex().items_center().gap(px(8.)).pl(px(10.)).pr(px(8.)).rounded(px(9.)).text_color(t.mu).whitespace_nowrap()
            .when(is, |d| d.bg(t.island2).text_color(t.tx).font_weight(FontWeight::MEDIUM))
            .child(div().flex_none().child(file_badge(p, 22.))).child(div().min_w_0().overflow_hidden().text_ellipsis().when(gone.contains(p), |d| d.line_through().text_color(t.red)).child(name))
            .when(claude.contains(p), |d| d.child(div().flex_none().size(px(6.)).rounded(px(3.)).bg(t.clay)))
            .when(!claude.contains(p) && dirty(p), |d| d.child(div().flex_none().size(px(6.)).rounded(px(3.)).bg(t.amber)))
            .child(close(div().id(SharedString::from(format!("x:{p}"))).flex_none().flex().rounded(px(5.)).hover(|s| s.bg(t.bd2)).child(icon("x", 14., t.fa)), p.clone()));
        on(tab, p.clone())
    }).collect()
}

pub fn crumbs(t: &Theme, root: &str, active: &str) -> AnyElement {
    let rel = active.strip_prefix(&format!("{root}/")).unwrap_or(active);
    let parts: Vec<&str> = rel.split('/').collect(); let n = parts.len();
    div().h(px(30.)).flex_none().flex().items_center().gap(px(6.)).px(px(16.)).text_size(px(13.)).text_color(t.fa)
        .children(parts.into_iter().enumerate().map(|(i, c)| div().flex().items_center().gap(px(6.)).when(i > 0, |d| d.child(icon("chev", 11., t.fa))).child(div().when(i == n - 1, |d| d.text_color(t.tx)).child(c.to_string()))))
        .into_any_element()
}

pub fn editor_view(state: &Entity<EditorState>, font_size: f32, path: &str) -> AnyElement {
    // (0.18.0) the right-click menu starts with the link under the pointer (ui/opener.rs)
    let (st2, p2) = (state.clone(), path.to_string());
    // (⌘-click adds a cursor when Settings → Shortcuts says so: ui/keys.rs)
    // (0.9.1: a click on the line numbers toggles a breakpoint; ui/debugui.rs draws them, in its own gutter column)
    // (0.9.1: a tap on a ▶ of a test or program opens its menu, before the breakpoints see it; ui/runui.rs)
    crate::ui::debugui::gutter_events(crate::ui::runui::gutter_events(crate::ui::gotoui::clicks(crate::ui::keys::cmd_click(div().id("code-editor").hover_listener_mode(gpui_kit::HoverListenerMode::InputModalityIndependent)
        // the pointer left: its link is no longer pointed at (coming back to it asks again)
        .on_hover({ let st = state.clone(); move |on, _, cx| if !on { st.update(cx, |s, cx| s.clear_hover_state(cx)); crate::ui::shell::with_ws(cx, |w, _, cx| w.editor_left(cx)); } }).relative().child(crate::ui::kit::probe("code-editor")).flex_1().min_h_0().font_family(MONO).text_size(px(font_size)).child(Editor::new(state).bordered(false).h_full().context_menu(move |m, _, cx| crate::ui::opener::editor_menu(m, &st2, &p2, cx)))), state, path), state), state).into_any_element()
}

#[cfg(test)]
mod tests {
    /// Every grammar a file can get is one gpui-component has (a name it does not know would be plain text).
    #[test]
    fn every_language_name_has_its_grammar() {
        let reg = gpui_component::highlighter::LanguageRegistry::singleton();
        for f in ["a.go", "a.c", "a.cpp", "a.cs", "a.rb", "a.swift", "a.svelte", "a.scss", "Dockerfile", "Makefile", "a.lua", "a.zig", "a.ex", "a.graphql", "a.proto", "a.diff",
            "CMakeLists.txt", "a.erb", "a.php", "a.ts", "a.tsx", "a.js", "a.py", "a.rs", "a.java", "a.kt", "a.json", "a.md", "a.yml", "a.sql", "a.toml", "a.css", "a.sh", "a.html"] {
            let g = super::language_for(&format!("/p/{f}"));
            assert!(reg.language(g).is_some_and(|c| c.language.is_some()), "{f}: no grammar {g}");
        }
    }
}
