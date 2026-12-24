//! Git inside the editor (change bars, Annotate, Local History): the window's side. The
//! changes, blame and versions are made where the project is (core/gitlines.rs, core/localhistory.rs); here they are
//! drawn and acted on.
//!
//! - Change bars in the gutter, between the line numbers and the text (breakpoints stay left of the
//!   numbers): green added, blue modified, a red mark where lines were deleted; also on the scrollbar. They follow the
//!   text as you type (compared again 300 ms after the last key) and after commits and checkouts. A tap on a bar: the
//!   old lines, "Revert" and "Stage this change". Next / Previous Change move between them.
//! - Annotate with Git Blame: author and date of every line in a column left of the editor, the current line's at the
//!   end of the line, a tap shows the commit (message, author, date, files) with "Copy hash".
//! - Show Local History: the file's versions, one against the current text, "Revert to this version".
#[allow(unused_imports)] use crate::ui::parts::{CENTER, OVER, STATUS};
use crate::core::gitlines::{self, Blame, CommitInfo, Hunk, Kind};
use crate::core::localhistory::{self, Entry};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::input::{EditorState, GutterColumn, GutterDecoration, GutterDecorationCollection, InputEvent, InputEditsEvent, InputHit, InputHitArea, OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane, Rope, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, Hsla, Pixels, Point, SharedString, Subscription, WeakEntity, Window};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The actions (Find Action, the Git and Code menus, shortcuts).
pub const ACTIONS: &[&str] = &["VcsShowNextChangeMarker", "VcsShowPrevChangeMarker", "Annotate", "LocalHistory.ShowHistory", "InsertLiveTemplate", "SurroundWith"];
/// How long the editor waits after the last key before comparing again.
const DEBOUNCE_MS: u64 = 300;
/// The blame column's width.
const BLAME_W: f32 = 210.;

/// One open editor's git state.
pub struct DocGit {
    state: WeakEntity<EditorState>,
    gutter: GutterDecorationCollection, ruler: OverviewRulerDecorationCollection,
    /// the changes against HEAD, for the text of `gen_at`
    pub hunks: Vec<Hunk>,
    /// the colours its marks were drawn with
    drawn: Vec<Hsla>,
    ver: u64, gen_at: u64, busy: bool, again: bool,
    /// HEAD may have moved since the last look (a commit, a checkout): looked at when it is shown again
    stale: bool,
    pub blame: Option<Rc<Blame>>, blame_gen: u64, blame_busy: bool,
    _subs: Vec<Subscription>,
}

/// The change popup (a tap on a bar).
#[derive(Clone)]
pub struct ChangePop { pub path: String, pub idx: usize, pub at: Point<Pixels> }
/// The commit popup (a tap on a blame line).
pub struct CommitPop { pub path: String, pub sha: String, pub at: Point<Pixels>, pub info: Option<Result<CommitInfo, String>> }
/// Show Local History.
pub struct HistoryUi { pub path: String, pub list: Option<Result<Vec<Entry>, String>>, pub sel: Option<String>, pub text: Option<Result<String, String>>, pub diff: Option<Entity<gpui_component::diff::DiffState>>, pub empty_diff: bool }

#[derive(Default)]
pub struct GitxUi {
    pub docs: HashMap<String, DocGit>,
    /// files with Annotate on
    pub blame_on: HashSet<String>,
    pub pop: Option<ChangePop>,
    pub commit: Option<CommitPop>,
    pub history: Option<HistoryUi>,
    /// git's state may have changed (a save, a commit, Review): the bars are compared again
    pub head_dirty: bool,
    installed: bool,
    /// an arrow chose a row of the editor's open list (the next key is Enter, Tab or something else)
    pub list_moved: bool,
    /// snippets: the session, the pickers, the project's sets (ui/snippetsui.rs)
    pub snip: crate::ui::snippetsui::SnipUi,
}

fn bar_color(t: &Theme, k: Kind) -> Hsla { match k { Kind::Added => t.green, Kind::Modified => t.blue, Kind::Deleted => t.red } }

/// A change's byte range in the text (a deletion: the boundary where its lines were).
fn hunk_range(text: &Rope, h: &Hunk) -> std::ops::Range<usize> {
    let rows = text.lines_len();
    let start = |row: usize| if row < rows { text.line_start_offset(row) } else { text.len() };
    if h.kind == Kind::Deleted {
        // (the text's lines as git counts them: a final newline ends the last one, it does not start another)
        let n = if text.len() == 0 { 0 } else if text.char_at(text.len() - 1) == Some('\n') { rows.saturating_sub(1) } else { rows };
        // after the last line of a text without a final newline: the end (the mark goes below it)
        return if h.start >= n { text.len()..text.len() } else { let s = start(h.start); s..s }
    }
    start(h.start)..start(h.start + h.len)
}
/// The change on a row (a deletion's mark sits between two rows: both find it).
pub fn hunk_at(hunks: &[Hunk], row: usize) -> Option<usize> {
    hunks.iter().position(|h| if h.kind == Kind::Deleted { row == h.start || row + 1 == h.start } else { row >= h.start && row < h.start + h.len })
}

/// The list open at the cursor you type at.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EditorList { Suggestions, Fixes, Console }

impl Workspace {
    /// The open list of the editor (or database console) that has the keyboard.
    pub fn list_open(&self, window: &Window, cx: &gpui_kit::App) -> Option<EditorList> {
        if self.db_list_open(window, cx) { return Some(EditorList::Console) }
        let p = self.project()?.active.as_ref()?;
        let s = self.editors.docs.get(p)?.state.read(cx);
        if !gpui_kit::Focusable::focus_handle(s, cx).is_focused(window) { return None }
        if s.completion_menu_state().open { Some(EditorList::Suggestions) } else if s.code_action_menu_state().open { Some(EditorList::Fixes) } else { None }
    }
    /// Once at start: the snippet keys (Tab, ⇧Tab, Esc in a snippet; Tab after a prefix).
    pub fn gx_install(&mut self, cx: &mut Context<Self>) {
        if self.gx.installed { return }
        self.gx.installed = true;
        crate::ui::snippetsui::bind_keys(cx);
        let weak = cx.weak_entity();
        cx.intercept_keystrokes(move |ev, window, cx| {
            let k = &ev.keystroke; let m = &k.modifiers;
            // The open list of the editor or the database console you type in: Enter, and Tab in a suggestion list, choose
            // its row. (0.9.1 review) gpui-component's lists let the key go on after choosing, so it was also typed; the
            // key is taken here and only the list's Enter action is sent.
            let plain = !(m.platform || m.control || m.alt || m.shift);
            let Some(ws) = weak.upgrade() else { return };
            if plain && (k.key == "enter" || k.key == "tab") {
                let list = ws.read(cx).list_open(window, cx);
                let moved = ws.update(cx, |w, _| std::mem::take(&mut w.gx.list_moved));
                let choose = match list { None => false, Some(EditorList::Fixes) => k.key == "enter", Some(EditorList::Console) => true,
                    // (a snippet's whole prefix and Tab is that snippet, unless another row was chosen)
                    Some(EditorList::Suggestions) => k.key == "enter" || moved || !ws.read(cx).snip_at_prefix(cx) };
                if choose { cx.stop_propagation(); window.dispatch_action(Box::new(gpui_component::input::Enter { secondary: false, shift: false }), cx); return }
                if k.key == "enter" { return }
            } else if k.key == "up" || k.key == "down" {
                if plain && ws.read(cx).list_open(window, cx).is_some() { ws.update(cx, |w, _| w.gx.list_moved = true); }
                return
            } else if ws.read(cx).gx.list_moved { ws.update(cx, |w, _| w.gx.list_moved = false); }
            if !(k.key == "tab" || k.key == "escape") || m.platform || m.control || m.alt { return }
            if ws.read(cx).key_rec.is_some() { return }
            let (key, shift) = (k.key.clone(), m.shift);
            if ws.update(cx, |w, cx| w.snip_key(&key, shift, window, cx)) { cx.stop_propagation(); }
        }).detach();
    }

    /// Each frame, before drawing: the shown file's editor has its bars (attached the first time), closed files are
    /// let go, and a change of git's state is looked at.
    pub fn gx_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        self.gx.docs.retain(|p, d| d.state.upgrade().is_some() && self.editors.docs.contains_key(p));
        self.gx_mark_stale();
        if self.center != Center::Editor && self.center != Center::Review { return }
        let Some(path) = self.project().and_then(|p| p.active.clone()) else { return };
        let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) else { return };
        let fresh = self.gx.docs.get(&path).is_some_and(|d| d.state == st.downgrade());
        if !fresh { self.gx_attach(&path, &st, cx); }
        if self.gx.docs.get(&path).is_some_and(|d| d.stale && !d.busy) { if let Some(d) = self.gx.docs.get_mut(&path) { d.stale = false; } self.gx_refresh(&path, cx); }
        self.snip_frame(&path, &st, cx);
    }

    /// (tests) Nothing waits for a comparison.
    #[cfg(test)] pub fn gx_settled(&self, path: &str) -> bool { !self.gx.head_dirty && self.gx.docs.get(path).is_some_and(|d| !d.stale && !d.busy) }
    /// git's state may have changed: every file is to be compared again.
    fn gx_mark_stale(&mut self) { if std::mem::take(&mut self.gx.head_dirty) { for d in self.gx.docs.values_mut() { d.stale = true; } } }
    fn gx_attach(&mut self, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) {
        let (gutter, ruler) = st.update(cx, |s, cx| {
            // from the text outward: fold marks, change bars, line numbers, then the icons (breakpoints) at the edge
            s.set_gutter_order([GutterColumn::FoldIcons, GutterColumn::Decorations, GutterColumn::LineNumbers, GutterColumn::Icons], cx);
            s.set_gutter_decorations_width(gpui_kit::px(4.), cx);
            (s.create_gutter_decorations_collection(vec![], cx), s.create_overview_ruler_decorations_collection(vec![], cx))
        });
        let (p1, p2) = (path.to_string(), path.to_string());
        let subs = vec![
            cx.subscribe(st, move |w: &mut Workspace, _, ev: &InputEvent, cx| { if matches!(ev, InputEvent::Change) { w.gx_changed(&p1, cx); } }),
            cx.subscribe(st, move |w: &mut Workspace, st, ev: &InputEditsEvent, cx| { w.snip_edits(&p2, &st, ev, cx); }),
        ];
        self.gx.docs.insert(path.to_string(), DocGit { state: st.downgrade(), gutter, ruler, hunks: vec![], drawn: vec![], ver: 0, gen_at: u64::MAX, busy: false, again: false, stale: false, blame: None, blame_gen: u64::MAX, blame_busy: false, _subs: subs });
        self.gx_refresh(path, cx);
    }

    /// The text changed: compared again once typing pauses.
    fn gx_changed(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(d) = self.gx.docs.get_mut(path) else { return };
        d.ver += 1; let g = d.ver; let p = path.to_string();
        self.snip_changed(path, cx);
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(DEBOUNCE_MS)).await;
            let _ = w.update(cx, |w, cx| { if w.gx.docs.get(&p).is_some_and(|d| d.ver == g) { w.gx_refresh(&p, cx); if w.gx.blame_on.contains(&p) { w.gx_blame_fetch(&p, cx); } } });
        }).detach();
    }

    /// Compare the editor's text with HEAD where the file is (in the background), then draw the bars.
    pub fn gx_refresh(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(d) = self.gx.docs.get_mut(path) else { return };
        if d.busy { d.again = true; return }
        let Some(st) = d.state.upgrade() else { return };
        d.busy = true; let g = d.ver;
        let rope = st.read(cx).text().clone();
        let p = path.to_string();
        cx.spawn(async move |w, cx| {
            let p2 = p.clone();
            let r = cx.background_executor().spawn(async move { gitlines::hunks(&p2, &rope.to_string()) }).await;
            let _ = w.update(cx, |w, cx| {
                let Some(d) = w.gx.docs.get_mut(&p) else { return };
                d.busy = false;
                // (a project on another machine that is away keeps its last bars)
                let mut moved = false;
                if let Ok(h) = r { if d.ver == g { moved = d.hunks != h; d.hunks = h; d.gen_at = g; w.gx_draw(&p, cx); } }
                let again = w.gx.docs.get_mut(&p).map(|d| std::mem::take(&mut d.again) || d.ver != g).unwrap_or(false);
                if again { w.gx_refresh(&p, cx); }
                // (a commit meanwhile: compared again now, a drawing may not come)
                else { w.gx_mark_stale(); if w.gx.docs.get_mut(&p).is_some_and(|d| std::mem::take(&mut d.stale)) { w.gx_refresh(&p, cx); } }
                // (0.18.1) the same changes as before, which is most of the time: nothing to draw
                if moved { w.redraw(CENTER.and(STATUS).and(OVER), cx); }
            });
        }).detach();
    }

    fn gx_draw(&mut self, path: &str, cx: &mut Context<Self>) {
        let t = self.theme();
        let Some(d) = self.gx.docs.get_mut(path) else { return };
        let Some(st) = d.state.upgrade() else { return };
        let text = st.read(cx).text().clone();
        // (they moved with the text as it was typed in: already where they belong, nothing to draw)
        let (at, colors): (Vec<_>, Vec<Hsla>) = d.hunks.iter().map(|h| (hunk_range(&text, h), bar_color(&t, h.kind))).unzip();
        if d.drawn == colors && d.gutter.get_ranges(cx) == at { return }
        d.drawn = colors;
        let marks: Vec<GutterDecoration> = d.hunks.iter().map(|h| GutterDecoration::new(hunk_range(&text, h)).with_color(bar_color(&t, h.kind))).collect();
        let ruler: Vec<OverviewRulerDecoration> = d.hunks.iter().map(|h| OverviewRulerDecoration::new(hunk_range(&text, h)).with_lane(OverviewRulerLane::Left).with_color(bar_color(&t, h.kind))).collect();
        let (g, r) = (d.gutter.clone(), d.ruler.clone());
        g.set(marks, cx); r.set(ruler, cx);
    }

    /// git's state may have changed (refresh_git): the shown file is compared again, the others when shown.
    pub fn gx_git_changed(&mut self) { self.gx.head_dirty = true; }

    // ------------------------------------------------------------------------------------------- the change popup

    /// The shown file's changes (for tests and the popup).
    pub fn gx_hunks(&self, path: &str) -> Vec<Hunk> { self.gx.docs.get(path).map(|d| d.hunks.clone()).unwrap_or_default() }

    /// Revert one change in the editor (an edit like typing: ⌘Z puts it back).
    /// (0.9.1 review) The change `idx` if the bars were made for the editor's text as it is now; else None, "Changes
    /// moved, try again" and the bars are made again (an edit, or another machine's answer, may have moved the lines).
    fn gx_current_hunk(&mut self, path: &str, idx: usize, cx: &mut Context<Self>) -> Option<Hunk> {
        let d = self.gx.docs.get(path)?;
        if d.gen_at == d.ver { if let Some(h) = d.hunks.get(idx).cloned() { return Some(h) } }
        self.gx.pop = None;
        self.flash("Changes moved, try again", cx);
        self.gx_refresh(path, cx);
        None
    }
    pub fn gx_revert(&mut self, path: &str, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(h) = self.gx_current_hunk(path, idx, cx) else { return };
        let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) else { return };
        let text = st.read(cx).value().to_string();
        let (range, new) = gitlines::revert_edit(&text, &h);
        st.update(cx, |s, cx| { s.set_selected_range(range.clone(), cx); s.replace(new, window, cx); });
        self.gx.pop = None;
        self.flash("Reverted this change", cx);
        self.gx_refresh(path, cx);
    }
    /// Stage one change (its text put in the index where the project is; the project's machine checks it is still a
    /// change of this text).
    pub fn gx_stage(&mut self, path: &str, idx: usize, cx: &mut Context<Self>) {
        let Some(h) = self.gx_current_hunk(path, idx, cx) else { return };
        let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) else { return };
        let text = st.read(cx).text().clone();
        self.gx.pop = None;
        let p = path.to_string();
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { gitlines::stage(&p, &text.to_string(), &h) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(()) => { w.flash("Staged this change", cx); w.refresh_git(); } Err(e) => w.flash(&e, cx) } cx.notify(); });
        }).detach();
    }
    /// Next / Previous Change: the cursor goes to the next change (round the file) and its popup opens.
    pub fn gx_next_change(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.project().and_then(|p| p.active.clone()) else { return };
        let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) else { return };
        let hunks = self.gx_hunks(&path);
        if hunks.is_empty() { self.flash("No changes in this file", cx); return }
        let row = st.read(cx).cursor_position().line as usize;
        let i = if forward { hunks.iter().position(|h| h.start > row).unwrap_or(0) } else { hunks.iter().rposition(|h| h.start < row).unwrap_or(hunks.len() - 1) };
        let line = hunks[i].start.min(st.read(cx).text().lines_len().saturating_sub(1));
        st.update(cx, |s, cx| s.set_cursor_position(gpui_component::input::Position { line: line as u32, character: 0 }, window, cx));
        let at = st.read(cx).row_bounds(line).map(|b| gpui_kit::point(b.origin.x + gpui_kit::px(48.), b.origin.y + b.size.height)).unwrap_or_else(|| gpui_kit::point(gpui_kit::px(320.), gpui_kit::px(240.)));
        self.gx.pop = Some(ChangePop { path, idx: i, at });
        self.redraw(CENTER.and(STATUS).and(OVER), cx);
    }

    // ------------------------------------------------------------------------------------------------- blame

    pub fn gx_toggle_blame(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.project().and_then(|p| p.active.clone()).filter(|p| self.editors.docs.contains_key(p)) else { self.flash("Open a file to annotate it", cx); return };
        if !self.gx.blame_on.remove(&path) { self.gx.blame_on.insert(path.clone()); self.gx_blame_fetch(&path, cx); } else { self.gx.commit = None; }
        self.redraw(CENTER.and(STATUS).and(OVER), cx);
    }
    fn gx_blame_fetch(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(d) = self.gx.docs.get_mut(path) else { return };
        if d.blame_busy || d.blame_gen == d.ver { return }
        let Some(st) = d.state.upgrade() else { return };
        d.blame_busy = true; let g = d.ver;
        let rope = st.read(cx).text().clone(); let p = path.to_string();
        cx.spawn(async move |w, cx| {
            let p2 = p.clone();
            let r = cx.background_executor().spawn(async move { gitlines::blame(&p2, &rope.to_string()) }).await;
            let _ = w.update(cx, |w, cx| {
                let Some(d) = w.gx.docs.get_mut(&p) else { return };
                d.blame_busy = false;
                match r { Ok(b) => { d.blame = Some(Rc::new(b)); d.blame_gen = g; } Err(e) => { w.gx.blame_on.remove(&p); w.flash(&e, cx); } }
                if w.gx.docs.get(&p).is_some_and(|d| d.ver != g) && w.gx.blame_on.contains(&p) { w.gx_blame_fetch(&p, cx); }
                w.redraw(CENTER.and(STATUS).and(OVER), cx);
            });
        }).detach();
    }
    /// Show the commit of a line (blame's tap).
    pub fn gx_show_commit(&mut self, path: &str, line: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(c) = self.gx.docs.get(path).and_then(|d| d.blame.as_ref()).and_then(|b| b.of_line(line)).cloned() else { return };
        if c.uncommitted() { self.gx.commit = Some(CommitPop { path: path.to_string(), sha: c.sha, at, info: Some(Err("Not committed yet: these lines changed since the last commit.".into())) }); self.redraw(CENTER.and(STATUS).and(OVER), cx); return }
        self.gx.commit = Some(CommitPop { path: path.to_string(), sha: c.sha.clone(), at, info: None });
        let (p, sha) = (path.to_string(), c.sha);
        cx.spawn(async move |w, cx| {
            let s2 = sha.clone();
            let r = cx.background_executor().spawn(async move { gitlines::commit(&p, &s2) }).await;
            let _ = w.update(cx, |w, cx| { if let Some(c) = w.gx.commit.as_mut().filter(|c| c.sha == sha) { c.info = Some(r); } w.redraw(CENTER.and(STATUS).and(OVER), cx); });
        }).detach();
        self.redraw(CENTER.and(STATUS).and(OVER), cx);
    }
    /// The status bar's blame of the current line (Annotate on): a tap shows its commit.
    pub fn gx_status_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let path = self.project()?.active.clone()?;
        if !self.gx.blame_on.contains(&path) { return None }
        let st = self.editors.docs.get(&path)?.state.clone();
        let line = st.read(cx).cursor_position().line as usize;
        let c = self.gx.docs.get(&path)?.blame.as_ref()?.of_line(line)?.clone();
        let now = (crate::core::claude::now_ms() / 1000) as i64;
        let label = if c.uncommitted() { "Not committed yet".to_string() } else { format!("{}, {}", c.author, gitlines::ago(c.time, now)) };
        Some(div().id("gx-status").relative().child(probe("gx-status")).cursor_pointer().flex().items_center().gap(px(6.)).px(px(6.)).h(px(22.)).rounded(px(6.)).hover(|s| s.bg(t.hover).text_color(t.tx))
            .child(icon("branch", 12., t.mu)).child(label)
            .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { let at = e.position(); w.gx_show_commit(&path, line, gpui_kit::point(at.x, at.y - gpui_kit::px(260.)), cx); })).into_any_element())
    }

    // ------------------------------------------------------------------------------------------- Local History

    pub fn gx_history_open(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.project().and_then(|p| p.active.clone()).filter(|p| self.editors.docs.contains_key(p)) else { self.flash("Open a file to see its Local History", cx); return };
        self.gx.history = Some(HistoryUi { path: path.clone(), list: None, sel: None, text: None, diff: None, empty_diff: false });
        // what is on screen now is a version too (unsaved edits are not lost by looking)
        cx.spawn(async move |w, cx| {
            let p2 = path.clone();
            let r = cx.background_executor().spawn(async move { localhistory::list(&p2) }).await;
            let _ = w.update(cx, |w, cx| {
                let first = r.as_ref().ok().and_then(|l| l.first().map(|e| e.id()));
                if let Some(h) = w.gx.history.as_mut().filter(|h| h.path == path) { h.list = Some(r); }
                if let Some(id) = first { w.gx_history_pick(&id, cx); }
                w.redraw(CENTER.and(STATUS).and(OVER), cx);
            });
        }).detach();
        self.redraw(CENTER.and(STATUS).and(OVER), cx);
    }
    pub fn gx_history_pick(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(h) = self.gx.history.as_mut() else { return };
        h.sel = Some(id.to_string()); h.text = None; h.diff = None;
        let (path, id) = (h.path.clone(), id.to_string());
        cx.spawn(async move |w, cx| {
            let (p2, i2) = (path.clone(), id.clone());
            let r = cx.background_executor().spawn(async move { localhistory::text(&p2, &i2) }).await;
            let _ = w.update(cx, |w, cx| {
                let cur = w.editors.docs.get(&path).map(|d| d.state.read(cx).value().to_string()).unwrap_or_default();
                let name = path.rsplit('/').next().unwrap_or("file").to_string();
                let patch = r.as_ref().ok().map(|old| gitlines::unified(&name, old, &cur, 3));
                let Some(h) = w.gx.history.as_mut().filter(|h| h.path == path && h.sel.as_deref() == Some(id.as_str())) else { return };
                h.empty_diff = patch.as_ref().is_some_and(|p| p.is_empty());
                h.diff = patch.filter(|p| !p.is_empty()).map(|p| { let files = gpui_component::diff::DiffFile::parse(&p).unwrap_or_default(); { let d = cx.new(|cx| gpui_component::diff::DiffState::new(files, cx)); cx.observe(&d, |w, _, cx| w.redraw(CENTER, cx)).detach(); d } });
                h.text = Some(r);
                w.redraw(CENTER.and(STATUS).and(OVER), cx);
            });
        }).detach();
        self.redraw(CENTER.and(STATUS).and(OVER), cx);
    }
    /// Put the chosen version in the editor (an edit: ⌘Z takes it back; the text before is kept as a version first).
    pub fn gx_history_revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(h) = self.gx.history.as_ref() else { return };
        let Some(Ok(text)) = h.text.clone() else { return };
        let path = h.path.clone();
        let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) else { return };
        let cur = st.read(cx).value().to_string();
        localhistory::put(&path, Some(cur.clone()), "Label", "Before revert");
        let (range, new) = gitlines::minimal_edit(&cur, &text);
        st.update(cx, |s, cx| { s.set_selected_range(range, cx); s.replace(new, window, cx); s.focus(window, cx); });
        self.gx.history = None;
        self.flash("Reverted to this version", cx);
        if self.saved.settings.auto_save { self.schedule_save(path, cx); }
        cx.notify();
    }

    // ------------------------------------------------------------------------------------------------ actions

    /// Run one of this file's actions (true: it was one).
    pub fn gx_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match id {
            "VcsShowNextChangeMarker" => self.gx_next_change(true, window, cx),
            "VcsShowPrevChangeMarker" => self.gx_next_change(false, window, cx),
            "Annotate" => self.gx_toggle_blame(cx),
            "LocalHistory.ShowHistory" => self.gx_history_open(cx),
            "InsertLiveTemplate" => self.snip_pick_open("insert", window, cx),
            "SurroundWith" => self.snip_pick_open("surround", window, cx),
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------------------------------------------ drawing

    /// The editor with its git parts: the blame column, the current line's blame, the popups, Local History, and the
    /// snippet lists.
    pub fn gx_wrap(&self, t: &Theme, path: &str, st: &Entity<EditorState>, editor: AnyElement, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let fs = self.saved.settings.font_size;
        let blame = if self.gx.blame_on.contains(path) { Some(self.gx.docs.get(path).and_then(|d| d.blame.clone())) } else { None };
        let hunks: Rc<Vec<Hunk>> = Rc::new(self.gx_hunks(path));
        let (st1, p1, h1) = (st.clone(), path.to_string(), hunks.clone());
        let mut w = div().id("gx-wrap").relative().flex_1().min_h_0().min_w_0().flex()
            // a tap on a change bar (a little either side counts: a finger)
            .capture_any_mouse_down(cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| {
                if e.button != gpui_kit::MouseButton::Left { return }
                let s = st1.read(cx);
                let row = [0., 6., -6.].iter().find_map(|dx| match s.hit_test(gpui_kit::point(e.position.x + gpui_kit::px(*dx), e.position.y)) {
                    Some(InputHit { area: InputHitArea::Gutter { column: Some(GutterColumn::Decorations), .. }, row: Some(r), .. }) => Some(r),
                    _ => None,
                });
                if let Some(i) = row.and_then(|r| hunk_at(&h1, r)) { w.gx.pop = Some(ChangePop { path: p1.clone(), idx: i, at: gpui_kit::point(e.position.x + gpui_kit::px(10.), e.position.y + gpui_kit::px(8.)) }); w.gx.commit = None; cx.stop_propagation(); w.redraw(CENTER.and(STATUS).and(OVER), cx); }
            }));
        // Annotate: who and when, line by line, left of the editor
        if let Some(b) = blame.clone() {
            let (st2, tt, b2) = (st.clone(), *t, b.clone());
            let now = (crate::core::claude::now_ms() / 1000) as i64;
            let col = gpui_kit::canvas(|_, _, _| {}, move |bounds, _, window, cx| {
                let Some(b) = b2.as_ref() else { return };
                let rows: Vec<(Pixels, String, Hsla, Pixels)> = {
                    let s = st2.read(cx);
                    let Some(r) = s.visible_row_range() else { return };
                    let lh = s.line_height().unwrap_or(gpui_kit::px(20.));
                    let mut last: Option<u32> = None;
                    r.filter_map(|row| { let rb = s.row_bounds(row)?; let ci = *b.lines.get(row)?; let c = b.commits.get(ci as usize)?;
                        // a run of lines from one commit: its name once, then a faint mark
                        let first = last != Some(ci); last = Some(ci);
                        let label = if c.uncommitted() { if first { "Not committed yet".to_string() } else { "·".into() } } else if first { format!("{}  {}", gitlines::date(c.time), short(&c.author)) } else { "·".into() };
                        let color = if c.uncommitted() { tt.amber } else if now - c.time < 7 * 86_400 { tt.tx } else { tt.mu };
                        Some((rb.origin.y, label, color, lh)) }).collect()
                };
                window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
                    for (y, label, color, lh) in rows {
                        let run = gpui_kit::TextRun { len: label.len(), font: gpui_kit::font(MONO), color, background_color: None, underline: None, strikethrough: None };
                        let shaped = window.text_system().shape_line(label.into(), gpui_kit::px(fs * 0.82), &[run], None);
                        let _ = shaped.paint(gpui_kit::point(bounds.origin.x + gpui_kit::px(10.), y), lh, gpui_kit::TextAlign::Left, None, window, cx);
                    }
                });
            }).size_full();
            let (st3, p3) = (st.clone(), path.to_string());
            w = w.child(div().id("gx-blame-col").relative().child(probe("gx-blame-col")).w(px(BLAME_W)).flex_none().h_full().border_r_1().border_color(t.bd).bg(t.island2).cursor_pointer().child(col)
                .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| {
                    let s = st3.read(cx);
                    let row = s.visible_row_range().and_then(|mut r| r.find(|row| s.row_bounds(*row).is_some_and(|b| e.position.y >= b.origin.y && e.position.y < b.origin.y + b.size.height)));
                    if let Some(row) = row { w.gx.pop = None; w.gx_show_commit(&p3, row, gpui_kit::point(e.position.x + gpui_kit::px(12.), e.position.y + gpui_kit::px(8.)), cx); }
                })));
        }
        let mut ed = div().relative().flex_1().min_w_0().min_h_0().flex().flex_col().child(editor);
        // the current line's blame, faint, after its end
        if let Some(Some(b)) = blame {
            let (st4, tt) = (st.clone(), *t);
            let now = (crate::core::claude::now_ms() / 1000) as i64;
            ed = ed.child(gpui_kit::canvas(|_, _, _| {}, move |bounds, _, window, cx| {
                let got = { let s = st4.read(cx); let pos = s.cursor_position(); let row = pos.line as usize; let text = s.text();
                    let end = text.line_end_offset(row);
                    b.of_line(row).zip(s.range_to_bounds(&(end..end))).map(|(c, rb)| (c.clone(), rb, s.line_height().unwrap_or(rb.size.height))) };
                let Some((c, rb, lh)) = got else { return };
                let label = if c.uncommitted() { "You · Not committed yet".to_string() } else { format!("{}, {} · {}", c.author, gitlines::ago(c.time, now), c.summary.chars().take(80).collect::<String>()) };
                let run = gpui_kit::TextRun { len: label.len(), font: gpui_kit::font(MONO), color: tt.fa, background_color: None, underline: None, strikethrough: None };
                window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
                    let shaped = window.text_system().shape_line(label.into(), gpui_kit::px(fs * 0.86), &[run], None);
                    let _ = shaped.paint(gpui_kit::point(rb.origin.x + gpui_kit::px(fs * 2.5), rb.origin.y), lh, gpui_kit::TextAlign::Left, None, window, cx);
                });
            }).absolute().inset_0());
        }
        w = w.child(ed);
        // the change popup
        if let Some(pop) = self.gx.pop.as_ref().filter(|p| p.path == path) { if let Some(h) = hunks.get(pop.idx) { w = w.child(self.gx_change_card(t, pop, h, hunks.len(), cx)); } }
        if let Some(c) = self.gx.commit.as_ref().filter(|c| c.path == path) { w = w.child(self.gx_commit_card(t, c, cx)); }
        if let Some(h) = self.gx.history.as_ref().filter(|h| h.path == path) { w = w.child(self.gx_history_view(t, h, window, cx)); }
        if let Some(x) = self.snip_overlay(t, path, st, window, cx) { w = w.child(x); }
        w.into_any_element()
    }

    fn gx_change_card(&self, t: &Theme, pop: &ChangePop, h: &Hunk, n: usize, cx: &mut Context<Self>) -> AnyElement {
        let (title, old) = match h.kind { Kind::Added => (format!("{} added line{}", h.len, if h.len == 1 { "" } else { "s" }), None), Kind::Modified => ("Changed lines: before".to_string(), Some(h.old.clone())), Kind::Deleted => (format!("{} deleted line{}", h.old.len(), if h.old.len() == 1 { "" } else { "s" }), Some(h.old.clone())) };
        let (p1, p2, i) = (pop.path.clone(), pop.path.clone(), pop.idx);
        let more = old.as_ref().map(|o| o.len().saturating_sub(14)).unwrap_or(0);
        let card = div().id("gx-pop").relative().child(probe("gx-pop")).occlude().w(px(520.)).max_w(px(640.)).rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().p(px(10.)).flex().flex_col().gap(px(8.))
            .on_mouse_down_out(cx.listener(|w, _, _, cx| { w.gx.pop = None; w.redraw(CENTER.and(STATUS).and(OVER), cx); }))
            .child(div().flex().items_center().gap(px(8.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx)
                .child(div().w(px(4.)).h(px(14.)).rounded(px(2.)).bg(bar_color(t, h.kind))).child(title).child(div().flex_1())
                .child(div().text_size(px(12.)).font_weight(FontWeight::NORMAL).text_color(t.fa).child(format!("{} of {n}", i + 1))))
            .when_some(old, |d, o| d.child(div().rounded(px(6.)).bg(t.del_bg).px(px(8.)).py(px(6.)).font_family(MONO).text_size(px(12.5)).text_color(t.tx).flex().flex_col()
                .children(o.into_iter().take(14).map(|l| div().whitespace_nowrap().overflow_hidden().child(if l.is_empty() { " ".to_string() } else { l })))
                .when(more > 0, |d| d.child(div().text_color(t.fa).child(format!("… {more} more"))))))
            .child(div().flex().flex_wrap().gap(px(8.))
                .child(ghost(t).id("gx-revert").relative().child(probe("gx-revert")).child("Revert").on_click(cx.listener(move |w, _, window, cx| w.gx_revert(&p1, i, window, cx))))
                .child(ghost(t).id("gx-stage").relative().child(probe("gx-stage")).child("Stage this change").on_click(cx.listener(move |w, _, _, cx| w.gx_stage(&p2, i, cx))))
                .child(div().flex_1())
                .child(ghost(t).id("gx-prev").child("↑").on_click(cx.listener(|w, _, window, cx| w.gx_next_change(false, window, cx))))
                .child(ghost(t).id("gx-next").child("↓").on_click(cx.listener(|w, _, window, cx| w.gx_next_change(true, window, cx))))
                .child(ghost(t).id("gx-close").child("✕").on_click(cx.listener(|w, _, _, cx| { w.gx.pop = None; w.redraw(CENTER.and(STATUS).and(OVER), cx); }))));
        gpui_kit::deferred(gpui_kit::anchored().position(pop.at).child(card)).with_priority(2).into_any_element()
    }

    fn gx_commit_card(&self, t: &Theme, c: &CommitPop, cx: &mut Context<Self>) -> AnyElement {
        let body: AnyElement = match &c.info {
            None => div().text_color(t.mu).child("Reading the commit…").into_any_element(),
            Some(Err(e)) => div().text_color(t.mu).child(e.clone()).into_any_element(),
            Some(Ok(i)) => {
                let (summary, rest) = i.message.split_once('\n').map(|(a, b)| (a.to_string(), b.trim().to_string())).unwrap_or((i.message.clone(), String::new()));
                let when = jiff::Timestamp::from_second(i.time).ok().map(|ts| ts.to_zoned(jiff::tz::TimeZone::system()).strftime("%A, %B %-d, %Y at %H:%M").to_string()).unwrap_or_default();
                let more = i.files.len().saturating_sub(12);
                let sha = i.sha.clone();
                div().flex().flex_col().gap(px(6.))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(summary))
                    .when(!rest.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.tx).child(rest)))
                    .child(div().text_size(px(12.5)).text_color(t.mu).child(format!("{} <{}> · {when}", i.author, i.mail)))
                    .child(div().font_family(MONO).text_size(px(12.)).text_color(t.fa).child(i.sha.chars().take(12).collect::<String>()))
                    .child(div().flex().flex_col().text_size(px(12.5)).children(i.files.iter().take(12).map(|(s, f)| div().flex().gap(px(8.)).child(div().w(px(14.)).text_color(match s.as_str() { "A" => t.green, "D" => t.red, _ => t.amber }).child(s.clone())).child(div().text_color(t.tx).child(f.clone()))))
                        .when(more > 0, |d| d.child(div().text_color(t.fa).child(format!("and {more} more files")))))
                    .child(div().flex().gap(px(8.))
                        .child(ghost(t).id("gx-copyhash").relative().child(probe("gx-copyhash")).child("Copy hash").on_click(cx.listener(move |w, _, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(sha.clone())); w.flash("Commit hash copied", cx); })))
                        .child(ghost(t).id("gx-commit-close").child("Close").on_click(cx.listener(|w, _, _, cx| { w.gx.commit = None; w.redraw(CENTER.and(STATUS).and(OVER), cx); }))))
                    .into_any_element()
            }
        };
        let card = div().id("gx-commit").relative().child(probe("gx-commit")).occlude().w(px(460.)).max_w(gpui_kit::relative(0.94)).rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().p(px(12.)).text_size(px(13.))
            .on_mouse_down_out(cx.listener(|w, _, _, cx| { w.gx.commit = None; w.redraw(CENTER.and(STATUS).and(OVER), cx); }))
            .child(body);
        gpui_kit::deferred(gpui_kit::anchored().position(c.at).child(card)).with_priority(2).into_any_element()
    }

    fn gx_history_view(&self, t: &Theme, h: &HistoryUi, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let name = h.path.rsplit('/').next().unwrap_or("").to_string();
        let list: AnyElement = match &h.list {
            None => div().p(px(14.)).text_color(t.mu).child("Reading the versions…").into_any_element(),
            Some(Err(e)) => div().p(px(14.)).text_color(t.mu).child(e.clone()).into_any_element(),
            Some(Ok(l)) if l.is_empty() => div().p(px(14.)).text_color(t.mu).child("No versions yet. Tern keeps one each time the file is saved or changes on disk.").into_any_element(),
            Some(Ok(l)) => { let tt = *t; let l: Vec<(Entry, bool)> = l.iter().map(|e| (e.clone(), h.sel.as_deref() == Some(e.id().as_str()))).collect();
              long_rows(SharedString::from(format!("lh-list:{}", h.path)), l, 46., move |_, i, (e, on), _, cx| {
                let (t, id, on) = (&tt, e.id(), *on);
                let what = if e.label.is_empty() { e.source.clone() } else { e.label.clone() };
                div().w_full().id(SharedString::from(format!("lh-row-{i}"))).relative().child(probe(format!("lh-row-{i}"))).cursor_pointer().px(px(12.)).py(px(6.)).flex().flex_col().gap(px(1.))
                    .when(on, |d| d.bg(t.sel)).when(!on, |d| d.hover(|s| s.bg(t.hover)))
                    .child(div().text_size(px(13.)).text_color(t.tx).child(when_label(e.time)))
                    .child(div().text_size(px(12.)).text_color(if e.label.is_empty() { t.mu } else { t.clay }).when(!e.label.is_empty(), |d| d.font_weight(FontWeight::MEDIUM)).child(what))
                    .on_click(cx.listener(move |w, _, _, cx| w.gx_history_pick(&id, cx))).into_any_element()
              }, window, cx).size_full().py(px(4.)).into_any_element() }
        };
        let right: AnyElement = match (&h.text, &h.diff) {
            (None, _) if h.sel.is_some() => div().flex_1().flex().items_center().justify_center().text_color(t.mu).child("Reading this version…").into_any_element(),
            (Some(Err(e)), _) => div().flex_1().flex().items_center().justify_center().text_color(t.mu).child(e.clone()).into_any_element(),
            (Some(Ok(_)), Some(d)) => div().flex_1().min_w_0().min_h_0().child(gpui_component::diff::Diff::new(d).size_full()).into_any_element(),
            (Some(Ok(_)), None) if h.empty_diff => div().flex_1().flex().items_center().justify_center().text_color(t.mu).child("This version is the same as the editor's text.").into_any_element(),
            _ => div().flex_1().into_any_element(),
        };
        let can = matches!(h.text, Some(Ok(_))) && !h.empty_diff;
        div().id("lh-panel").relative().child(probe("lh-panel")).absolute().inset_0().occlude().bg(t.island).flex().flex_col()
            .child(div().min_h(px(44.)).flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(12.)).py(px(6.)).border_b_1().border_color(t.bd)
                .child(div().flex_1().min_w(px(120.)).flex().flex_col()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.tx).overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Local History: {name}")))
                    .child(div().text_size(px(12.)).text_color(t.fa).child("older version on the left, the editor's text on the right")))
                .child(primary(t).id("lh-revert").relative().child(probe("lh-revert")).when(!can, |d| d.opacity(0.5)).child("Revert to this version").on_click(cx.listener(move |w, _, window, cx| { if can { w.gx_history_revert(window, cx); } })))
                .child(ghost(t).id("lh-close").relative().child(probe("lh-close")).child("Close").on_click(cx.listener(|w, _, _, cx| { w.gx.history = None; w.redraw(CENTER.and(STATUS).and(OVER), cx); }))))
            .child(div().flex_1().min_h_0().flex()
                .child(div().w(px(250.)).flex_none().border_r_1().border_color(t.bd).flex().flex_col().min_h_0().child(list))
                .child(right))
            .into_any_element()
    }
}

/// "Ann Smith" → at most 14 letters.
fn short(name: &str) -> String { let n: String = name.chars().take(14).collect(); if name.chars().count() > 14 { format!("{}…", n.trim_end()) } else { n } }
/// "Today 14:02", "Yesterday 09:10", "Dec 3, 14:02"
pub fn when_label(ms: u64) -> String {
    let Ok(ts) = jiff::Timestamp::from_millisecond(ms as i64) else { return String::new() };
    let tz = jiff::tz::TimeZone::system();
    let z = ts.to_zoned(tz.clone()); let today = jiff::Timestamp::now().to_zoned(tz).date();
    if z.date() == today { format!("Today {}", z.strftime("%H:%M:%S")) }
    else if today.yesterday().ok() == Some(z.date()) { format!("Yesterday {}", z.strftime("%H:%M")) }
    else { z.strftime("%b %-d, %H:%M").to_string() }
}
