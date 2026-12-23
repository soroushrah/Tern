//! (0.9.1) The everyday editor actions VS Code and JetBrains people reach for (core/editx.rs has the logic without
//! the window): Reopen Closed Tab, the ⌃Tab tab switcher (recently used), Recent Locations, the split editor (two or
//! three groups, each with its tabs), Comment with Block Comment, Select All Occurrences, Add Cursors to Line Ends,
//! Organize Imports, Peek Definition, change case / sort lines / transpose, Hide All Panels (zen), Go to Test (and
//! back), and bookmarks in code (a mark in the gutter, a list, saved with the project). Every one is in a menu and in
//! Find Action (by touch), and its keys come from the keymap preset (core/keymap.rs).
#[allow(unused_imports)] use crate::ui::parts::{CENTER, OVER};
use crate::core::editx as ex;
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::input::{EditorState, GutterDecoration, GutterDecorationCollection, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, EntityId, FocusHandle, FontWeight, SharedString, Window};
use serde_json::json;
use std::collections::HashMap;

/// Commands of the code editor (bound where the editor has the keyboard, like actions::EDITOR_IDS).
pub const EDITOR_IDS: &[&str] = &["CommentByBlockComment", "SelectAllOccurrences", "EditorAddCaretPerSelectedLine", "OptimizeImports", "QuickImplementations", "EditorToggleCase",
    "Tern.Uppercase", "Tern.Lowercase", "Tern.TitleCase", "Tern.SortLines", "Tern.Transpose", "ToggleBookmark"];
/// The most closed tabs Reopen Closed Tab remembers per project.
const CLOSED_MAX: usize = 30;

/// The window's part (Workspace.editx).
#[derive(Default)]
pub struct EditX {
    /// closed tabs per project, the last closed last: (file, cursor)
    pub closed: HashMap<String, Vec<(String, usize)>>,
    /// per project, the files in the order they were last shown (the switcher's order)
    pub mru: HashMap<String, Vec<String>>,
    /// the list popup: the tab switcher, Recent Locations, Bookmarks, a choice of tests
    pub pick: Option<Pick>,
    /// Peek Definition's popup
    pub peek: Option<Peek>,
    /// Hide All Panels is on: what was shown before
    pub zen: Option<Zen>,
    /// Agent Mode is on: the file tree was shown before
    pub agent_tree: Option<bool>,
    /// the bookmarks' marks in each open editor: (its editor, the marks, their lines)
    gutters: HashMap<String, (EntityId, GutterDecorationCollection, Vec<usize>)>,
}
#[derive(Clone, Copy, Debug)]
pub struct Zen { tree: bool, claude: bool, term: bool, claude_max: bool }
#[derive(Clone, Debug)]
pub struct PickRow { pub path: String, pub line: Option<usize>, pub text: String }
pub struct Pick { pub kind: &'static str, pub title: String, pub rows: Vec<PickRow>, pub sel: usize, /** opened with ⌃ held: letting it go opens the row */ pub held: bool, focus: FocusHandle }
pub struct Peek { pub path: String, /** 0-based */ pub line: usize, pub first: usize, pub lines: Vec<String>, focus: FocusHandle }

fn name_of(p: &str) -> String { p.rsplit('/').next().unwrap_or(p).to_string() }

impl Workspace {
    fn mru_now(&self) -> Vec<String> { self.project().and_then(|p| self.editx.mru.get(&p.id).cloned()).unwrap_or_default() }

    /// Once a frame (light: the active project's tabs and its bookmarked open files only): the recently used order, a
    /// split with an empty group, panels shown again while hidden, the bookmarks' marks.
    pub fn editx_frame(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        let (pid, active) = (p.id.clone(), p.active.clone());
        if let Some(a) = active { let v = self.editx.mru.entry(pid).or_default(); if v.first() != Some(&a) { v.retain(|x| *x != a); v.insert(0, a); v.truncate(100); } }
        // (0.15.0) a group a dragged tab left empty stays until the drag is over (VS Code keeps it too): the tab may go back
        if self.wins.drag.is_idle() && self.project().is_some_and(|p| p.editor_split.is_some()) { if let Some(p) = self.project_mut() { if ex::normalize(p) { self.persist(); } } }
        // a panel shown again while they were hidden: Hide All Panels is over (the rest stays as it is)
        if self.editx.zen.is_some() && (self.saved.show_tree || self.show_claude || self.show_term) { self.editx.zen = None; }
        self.bm_sync(cx);
    }

    // -------------------------------------------------------------------------------------------- dispatch
    /// The actions of this module that are not editor commands (actions.rs run_keymap_action).
    pub fn editx_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match id {
            "ReopenClosedTab" => self.reopen_closed(window, cx),
            "Switcher" => self.switcher(window, cx),
            "RecentLocations" => self.recent_locations(window, cx),
            "SplitVertically" | "SplitHorizontally" => { let mru = self.mru_now(); let r = self.project_mut().map(|p| ex::split_open(p, id == "SplitHorizontally", &mru)); self.split_done(r, window, cx); }
            "MoveEditorToOppositeTabGroup" => { let mru = self.mru_now(); let r = self.project_mut().map(|p| ex::move_to_other(p, &mru)); self.split_done(r, window, cx); }
            "Unsplit" => { let r = self.project_mut().map(ex::close_group); self.split_done(r, window, cx); }
            "HideAllWindows" => self.zen_toggle(cx),
            "GotoTest" => self.goto_test(window, cx),
            "ShowBookmarks" => self.show_bookmarks(window, cx),
            // from the menu or Find Action with the keyboard elsewhere: the open file's command
            _ if EDITOR_IDS.contains(&id) => { if let Some((p, st)) = self.editx_active() { if self.md_cmd_in_preview(id, &p, &st, window, cx) { return true } self.editx_cmd(id, &p, &st, window, cx); } }
            _ => return false,
        }
        cx.notify(); true
    }
    fn editx_active(&self) -> Option<(String, Entity<EditorState>)> { let p = self.project()?.active.clone()?; Some((p.clone(), self.editors.docs.get(&p)?.state.clone())) }
    fn split_done(&mut self, r: Option<Result<(), &'static str>>, window: &mut Window, cx: &mut Context<Self>) {
        match r { Some(Err(e)) => self.flash(e, cx), Some(Ok(())) => { self.center = Center::Editor; self.persist(); self.focus_active(window, cx); } None => {} }
    }
    fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, st)) = self.editx_active() { st.update(cx, |s, cx| s.focus(window, cx)); }
    }

    /// The editor commands (actions.rs editor_cmd, with the open file).
    pub fn editx_cmd(&mut self, id: &str, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let (text, sel) = { let s = st.read(cx); (s.value().to_string(), s.selected_range()) };
        let put = |st: &Entity<EditorState>, range: std::ops::Range<usize>, new: String, after: std::ops::Range<usize>, window: &mut Window, cx: &mut Context<Workspace>| {
            st.update(cx, |s, cx| { s.set_selected_range(range, cx); s.replace(new, window, cx); s.set_selected_range(after, cx); });
        };
        match id {
            "CommentByBlockComment" => {
                let Some((o, c)) = ex::block_delims(path) else { self.flash("This language has no block comments: Comment Line (⌘/) comments each line", cx); return };
                let (r, new, after) = ex::toggle_block(&text, sel, o, c); put(st, r, new, after, window, cx);
            }
            "SelectAllOccurrences" => {
                let (needle, word, first) = if sel.is_empty() { match ex::word_at(&text, sel.start) { Some(r) => (text[r.clone()].to_string(), true, r), None => return } } else { (text[sel.clone()].to_string(), false, sel.clone()) };
                let all = ex::all_occurrences(&text, &needle, word);
                let mut v = vec![(first.clone(), false)]; v.extend(all.iter().filter(|r| **r != first).map(|r| (r.clone(), false)));
                let n = v.len(); st.update(cx, |s, cx| s.set_selections(v, cx));
                self.flash(&format!("{n} occurrence{} of “{}”", if n == 1 { "" } else { "s" }, needle.chars().take(40).collect::<String>()), cx);
            }
            "EditorAddCaretPerSelectedLine" => {
                if sel.is_empty() { self.flash("Select some lines first: a cursor goes to the end of each", cx); return }
                let v: Vec<(std::ops::Range<usize>, bool)> = ex::line_ends(&text, sel).into_iter().map(|e| (e..e, false)).collect();
                st.update(cx, |s, cx| s.set_selections(v, cx));
            }
            "EditorToggleCase" | "Tern.Uppercase" | "Tern.Lowercase" | "Tern.TitleCase" => {
                let r = if sel.is_empty() { match ex::word_at(&text, sel.start) { Some(r) => r, None => return } } else { sel.clone() };
                let s = &text[r.clone()];
                let new = match id { "Tern.Uppercase" => s.to_uppercase(), "Tern.Lowercase" => s.to_lowercase(), "Tern.TitleCase" => ex::title_case(s), _ => ex::toggle_case(s) };
                let len = new.len(); put(st, r.clone(), new, if sel.is_empty() { sel.clone() } else { r.start..r.start + len }, window, cx);
            }
            "Tern.SortLines" => {
                // the selected lines; none selected: the whole file (as JetBrains does)
                let r = if sel.is_empty() { 0..text.len() } else { ex::line_span(&text, sel) };
                let new = ex::sort_lines(&text[r.clone()]); let len = new.len(); put(st, r.clone(), new, r.start..r.start + len, window, cx);
            }
            "Tern.Transpose" => { if !sel.is_empty() { return } if let Some((r, new, c)) = ex::transpose(&text, sel.start) { put(st, r, new, c..c, window, cx); } }
            "ToggleBookmark" => self.bm_toggle(path, st, cx),
            "OptimizeImports" => self.organize_imports(path, st, window, cx),
            "QuickImplementations" => self.peek_definition(path, st, window, cx),
            _ => {}
        }
    }

    // -------------------------------------------------------------------------------------------- closed tabs
    /// A tab is closing (shell.rs close_tab): kept for Reopen Closed Tab with where its cursor was.
    pub fn editx_closed(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(pid) = self.project().map(|p| p.id.clone()) else { return };
        let off = self.editors.docs.get(path).map(|d| d.state.read(cx).cursor()).unwrap_or(0);
        let v = self.editx.closed.entry(pid).or_default(); v.retain(|x| x.0 != path); v.push((path.to_string(), off));
        if v.len() > CLOSED_MAX { v.remove(0); }
    }
    /// Closing this tab keeps its editor: another group of the split shows it too.
    pub fn editx_held(&self, path: &str) -> bool { self.project().is_some_and(|p| ex::held_elsewhere(p, path)) }
    fn reopen_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pid) = self.project().map(|p| p.id.clone()) else { return };
        while let Some((path, off)) = self.editx.closed.get_mut(&pid).and_then(|v| v.pop()) {
            // a file gone since (a file of another machine is asked for, and says so when it is not there)
            if !crate::core::remote::is_remote(&path) && !std::path::Path::new(&path).is_file() { continue }
            if self.project().is_some_and(|p| p.tabs.iter().any(|t| t.path == path)) { continue }
            self.open_file(&path, window, cx);
            self.jump_in(&path, crate::ui::lspui::Jump::Offset(off), window, cx);
            return
        }
        self.flash("No closed tab to reopen", cx);
    }

    // -------------------------------------------------------------------------------------------- the list popup
    fn open_pick(&mut self, kind: &'static str, title: String, rows: Vec<PickRow>, sel: usize, held: bool, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle(); window.focus(&focus, cx);
        let sel = sel.min(rows.len().saturating_sub(1));
        self.editx.pick = Some(Pick { kind, title, rows, sel, held, focus }); self.redraw(OVER, cx);
    }
    /// ⌃Tab (⌃⇧Tab backwards): the open tabs, the most recently used first; held ⌃ and Tab again moves, letting ⌃ go
    /// opens it (VS Code's editor history, JetBrains' Switcher). Opened from a menu: a list to tap.
    fn switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = window.modifiers().shift;
        if let Some(p) = self.editx.pick.as_mut().filter(|p| p.kind == "switcher") {
            let n = p.rows.len().max(1); p.sel = if back { (p.sel + n - 1) % n } else { (p.sel + 1) % n }; self.redraw(OVER, cx); return
        }
        let Some(p) = self.project() else { return };
        if p.tabs.is_empty() { self.flash("No open tabs", cx); return }
        let mru = self.mru_now(); let root = p.root.clone();
        let mut order: Vec<String> = mru.iter().filter(|m| p.tabs.iter().any(|t| &t.path == *m)).cloned().collect();
        if let Some(a) = &p.active { order.retain(|x| x != a); order.insert(0, a.clone()); }
        for t in &p.tabs { if !order.contains(&t.path) { order.push(t.path.clone()); } }
        let rows: Vec<PickRow> = order.iter().map(|f| PickRow { path: f.clone(), line: None, text: f.strip_prefix(&format!("{root}/")).and_then(|r| r.rsplit_once('/')).map(|x| x.0.to_string()).unwrap_or_default() }).collect();
        let n = rows.len(); let held = window.modifiers().control;
        self.open_pick("switcher", "Switcher".into(), rows, if back { n.saturating_sub(1) } else { 1.min(n - 1) }, held, window, cx);
    }
    fn pick_open(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.editx.pick.take() else { return };
        let Some(r) = p.rows.get(i).cloned() else { cx.notify(); return };
        match r.line {
            Some(l) => self.jump_to(&r.path, crate::ui::lspui::Jump::At(l, 0), window, cx),
            None => self.open_file(&r.path, window, cx),
        }
        self.focus_active(window, cx); cx.notify();
    }
    fn pick_close(&mut self, window: &mut Window, cx: &mut Context<Self>) { self.editx.pick = None; self.focus_active(window, cx); self.redraw(OVER, cx); }
    /// Recent Locations (JetBrains ⌘⇧E): the places of Back / Forward, the newest first, each with its line's text
    /// (an open file's from its editor; the others read where they are, off the window's thread).
    fn recent_locations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.nav_record(cx);
        let mut seen = std::collections::HashSet::new();
        let mut rows: Vec<(String, Option<(usize, String)>, usize)> = vec![];
        for (path, off) in self.nav.iter().rev() {
            let known = self.editors.docs.get(path).map(|d| { let t = d.state.read(cx).text(); let row = t.offset_to_point((*off).min(t.len())).row; (row + 1, t.slice_line(row).to_string().trim().chars().take(200).collect::<String>()) });
            let key = (path.clone(), known.as_ref().map(|k| k.0).unwrap_or(usize::MAX - *off));
            if !seen.insert(key) { continue }
            rows.push((path.clone(), known, *off)); if rows.len() >= 50 { break }
        }
        if rows.is_empty() { self.flash("No recent locations yet: they come from Back / Forward", cx); return }
        cx.spawn_in(window, async move |w, cx| {
            let got = cx.background_executor().spawn(async move {
                let mut texts: HashMap<String, Option<String>> = HashMap::new();
                rows.into_iter().map(|(p, k, off)| match k {
                    Some((l, t)) => PickRow { path: p, line: Some(l), text: t },
                    None => { let t = texts.entry(p.clone()).or_insert_with(|| read_text(&p)).clone().unwrap_or_default(); let off = off.min(t.len()); let off = (0..=off).rev().find(|i| t.is_char_boundary(*i)).unwrap_or(0);
                        let l = t[..off].matches('\n').count(); PickRow { path: p, line: Some(l + 1), text: t.lines().nth(l).unwrap_or("").trim().chars().take(200).collect() } }
                }).collect::<Vec<_>>()
            }).await;
            let mut uniq = std::collections::HashSet::new();
            let rows: Vec<PickRow> = got.into_iter().filter(|r| uniq.insert((r.path.clone(), r.line))).collect();
            let _ = w.update_in(cx, |w, window, cx| { let sel = if rows.len() > 1 { 1 } else { 0 }; w.open_pick("locations", "Recent Locations".into(), rows, sel, false, window, cx); });
        }).detach();
    }

    // -------------------------------------------------------------------------------------------- zen
    /// Hide All Panels (JetBrains ⌘⇧F12, VS Code's zen ⌘K Z): only the editor; the same key, Esc or the button brings
    /// the panels back as they were.
    pub fn zen_toggle(&mut self, cx: &mut Context<Self>) {
        match self.editx.zen.take() {
            Some(z) => { self.saved.show_tree = z.tree; self.show_claude = z.claude; self.show_term = z.term; self.saved.layout.claude_max = z.claude_max; }
            None => {
                self.editx.zen = Some(Zen { tree: self.saved.show_tree, claude: self.show_claude, term: self.show_term, claude_max: self.saved.layout.claude_max });
                self.saved.show_tree = false; self.show_claude = false; self.show_term = false; self.saved.layout.claude_max = false; self.center = Center::Editor;
            }
        }
        self.chat.dirty = true; self.persist(); cx.notify();
    }
    /// Esc with nothing else to close: the panels come back (shell.rs CloseOverlay).
    pub fn editx_escape(&mut self, cx: &mut Context<Self>) -> bool { if self.editx.zen.is_some() { self.zen_toggle(cx); return true } false }

    // -------------------------------------------------------------------------------------------- go to test
    /// Go to Test (JetBrains ⌘⇧T): the open file's test by the usual names and folders (FooTest.php, foo.test.ts,
    /// foo_test.go, test_foo.py, FooTest.kt, tests/ mirrors); from a test, the file it tests. The project's files are
    /// listed where the project is (another machine's: there), off the window's thread.
    fn goto_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        let Some(path) = p.active.clone() else { self.flash("Open a file first", cx); return };
        let root = p.root.clone(); let test = ex::is_test(&path);
        if (if test { ex::subject_names(&path) } else { ex::test_names(&path) }).is_empty() { self.flash(&format!("No test naming convention for {}", name_of(&path)), cx); return }
        let p2 = path.clone();
        cx.spawn_in(window, async move |w, cx| {
            let found = cx.background_executor().spawn(async move { let files = crate::core::files::search_files(&root, 200_000); ex::related(&p2, &files) }).await;
            let _ = w.update_in(cx, |w, window, cx| match found.len() {
                // (0.9.1) Rust keeps its unit tests in the file itself: its `mod tests` (RustRover's Go to Test)
                0 if !test && path.ends_with(".rs") && w.editors.docs.get(&path).and_then(|d| crate::core::runnables::scan(&path, &d.state.read(cx).value()).into_iter().find(|r| r.kind == "mod")).is_some() => {
                    let line = w.editors.docs.get(&path).and_then(|d| crate::core::runnables::scan(&path, &d.state.read(cx).value()).into_iter().find(|r| r.kind == "mod")).map(|r| r.line as usize).unwrap_or(1);
                    w.nav_record(cx); w.jump_to(&path, crate::ui::lspui::Jump::At(line, 0), window, cx);
                }
                0 => w.flash(&if test { format!("No tested file found for {}", name_of(&path)) } else { format!("No test found for {}", name_of(&path)) }, cx),
                1 => w.open_file(&found[0], window, cx),
                _ => { let root = w.project().map(|p| p.root.clone()).unwrap_or_default(); let rows = found.iter().map(|f| PickRow { path: f.clone(), line: None, text: f.strip_prefix(&format!("{root}/")).unwrap_or(f).to_string() }).collect();
                    w.open_pick("tests", if test { "Choose the tested file".into() } else { "Choose a test".into() }, rows, 0, false, window, cx); }
            });
        }).detach();
    }

    // -------------------------------------------------------------------------------------------- bookmarks
    fn bm_lines(&self, path: &str) -> Vec<usize> { let mut v: Vec<usize> = self.project().map(|p| p.bookmarks.iter().filter(|b| b.path == path).map(|b| b.line).collect()).unwrap_or_default(); v.sort(); v.dedup(); v }
    fn bm_marks(st: &Entity<EditorState>, lines: &[usize], cx: &gpui_kit::App) -> Vec<GutterDecoration> {
        let t = st.read(cx).text(); let blue = if crate::ui::chat::rows::DARK.with(|d| d.get()) { Theme::dark().blue } else { Theme::light().blue };
        lines.iter().filter(|l| **l >= 1 && **l <= t.lines_len()).map(|l| { let (a, b) = (t.line_start_offset(l - 1), t.line_end_offset(l - 1)); GutterDecoration::new(a..if b > a { b } else { (a + 1).min(t.len()) }).with_color(blue) }).collect()
    }
    /// Toggle Bookmark (JetBrains F3): a mark on the cursor's line, or away; kept with the project.
    fn bm_toggle(&mut self, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) {
        let line = st.read(cx).cursor_position().line as usize + 1;
        let Some(p) = self.project_mut() else { return };
        let on = !p.bookmarks.iter().any(|b| b.path == path && b.line == line);
        if on { p.bookmarks.push(ex::Bookmark { path: path.to_string(), line }); } else { p.bookmarks.retain(|b| !(b.path == path && b.line == line)); }
        let lines = self.bm_lines(path);
        let marks = Self::bm_marks(st, &lines, cx);
        if lines.is_empty() { if let Some(g) = self.editx.gutters.remove(path) { g.1.dispose(cx); } }
        else { match self.editx.gutters.get_mut(path).filter(|g| g.0 == st.entity_id()) {
            Some(g) => { g.1.set(marks, cx); g.2 = lines; }
            None => { let c = st.update(cx, |s, cx| s.create_gutter_decorations_collection(marks, cx)); self.editx.gutters.insert(path.to_string(), (st.entity_id(), c, lines)); }
        } }
        self.persist();
        self.flash(&if on { format!("Bookmark on line {line}") } else { format!("Bookmark removed from line {line}") }, cx);
    }
    /// The marks follow edits in an open file: their lines are read back (a whole new text from disk puts them back
    /// where they were instead of piling them up at the top).
    fn bm_sync(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        let paths: Vec<String> = { let mut v: Vec<String> = p.bookmarks.iter().map(|b| b.path.clone()).collect(); v.extend(self.editx.gutters.keys().cloned()); v.sort(); v.dedup(); v };
        for path in paths {
            let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) else { self.editx.gutters.remove(&path); continue };
            let lines = self.bm_lines(&path);
            match self.editx.gutters.get(&path).filter(|g| g.0 == st.entity_id()) {
                None => { if lines.is_empty() { continue } let marks = Self::bm_marks(&st, &lines, cx); let c = st.update(cx, |s, cx| s.create_gutter_decorations_collection(marks, cx)); self.editx.gutters.insert(path.clone(), (st.entity_id(), c, lines)); }
                Some(_) if lines.is_empty() => { if let Some(g) = self.editx.gutters.remove(&path) { g.1.dispose(cx); } }
                Some((_, c, known)) => {
                    let t = st.read(cx).text().clone();
                    let mut now: Vec<usize> = c.get_ranges(cx).iter().map(|r| t.offset_to_point(r.start.min(t.len())).row + 1).collect(); now.sort();
                    let mut uniq = now.clone(); uniq.dedup();
                    if now == *known { continue }
                    if uniq.len() == known.len() && known == &lines {
                        // edits moved them: the saved lines follow
                        if let Some(p) = self.project_mut() { p.bookmarks.retain(|b| b.path != path); for l in &uniq { p.bookmarks.push(ex::Bookmark { path: path.clone(), line: *l }); } }
                        if let Some(g) = self.editx.gutters.get_mut(&path) { g.2 = uniq; } self.persist();
                    } else { let marks = Self::bm_marks(&st, &lines, cx); c.set(marks, cx); if let Some(g) = self.editx.gutters.get_mut(&path) { g.2 = lines; } }
                }
            }
        }
    }
    /// The lines (1-based) the gutter marks of an open file are on now (tests).
    #[cfg(test)]
    pub fn bm_marked_lines(&self, path: &str, cx: &gpui_kit::App) -> Vec<usize> {
        let (Some(g), Some(d)) = (self.editx.gutters.get(path), self.editors.docs.get(path)) else { return vec![] };
        let t = d.state.read(cx).text(); let mut v: Vec<usize> = g.1.get_ranges(cx).iter().map(|r| t.offset_to_point(r.start).row + 1).collect(); v.sort(); v
    }
    /// Show Bookmarks (JetBrains ⌘F3): every bookmark of the project with its line's text; a tap goes there, ✕ removes it.
    fn show_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        if p.bookmarks.is_empty() { self.flash("No bookmarks yet: Toggle Bookmark puts one on the cursor's line", cx); return }
        let mut bms = p.bookmarks.clone(); bms.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line))); bms.dedup();
        let known: Vec<Option<String>> = bms.iter().map(|b| self.editors.docs.get(&b.path).map(|d| { let t = d.state.read(cx).text(); if b.line >= 1 && b.line <= t.lines_len() { t.slice_line(b.line - 1).to_string().trim().chars().take(200).collect() } else { String::new() } })).collect();
        cx.spawn_in(window, async move |w, cx| {
            let ask: Vec<(String, usize)> = bms.iter().zip(&known).filter(|(_, k)| k.is_none()).map(|(b, _)| (b.path.clone(), b.line)).collect();
            let got = cx.background_executor().spawn(async move { crate::core::lsp_files::lines(&ask) }).await; let mut got = got.into_iter();
            let rows: Vec<PickRow> = bms.into_iter().zip(known).map(|(b, k)| PickRow { path: b.path, line: Some(b.line), text: k.unwrap_or_else(|| got.next().unwrap_or_default()) }).collect();
            let _ = w.update_in(cx, |w, window, cx| w.open_pick("bookmarks", "Bookmarks".into(), rows, 0, false, window, cx));
        }).detach();
    }
    fn bm_remove(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(r) = self.editx.pick.as_mut().filter(|p| p.kind == "bookmarks").and_then(|p| if i < p.rows.len() { Some(p.rows.remove(i)) } else { None }) else { return };
        if let Some(p) = self.project_mut() { p.bookmarks.retain(|b| !(b.path == r.path && Some(b.line) == r.line)); }
        if let Some(st) = self.editors.docs.get(&r.path).map(|d| d.state.clone()) { let lines = self.bm_lines(&r.path);
            if lines.is_empty() { if let Some(g) = self.editx.gutters.remove(&r.path) { g.1.dispose(cx); } }
            else { let marks = Self::bm_marks(&st, &lines, cx); if let Some(g) = self.editx.gutters.get_mut(&r.path) { g.1.set(marks, cx); g.2 = lines; } } }
        if let Some(p) = self.editx.pick.as_mut() { p.sel = p.sel.min(p.rows.len().saturating_sub(1)); if p.rows.is_empty() { self.editx.pick = None; } }
        self.persist(); self.redraw(CENTER.and(OVER), cx);
    }

    // -------------------------------------------------------------------------------------------- language server
    /// Organize Imports (VS Code ⇧⌥O, JetBrains ⌃⌥O): the language server's `source.organizeImports` action, applied.
    fn organize_imports(&mut self, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(info) = crate::core::lsp::lang_info(path) else { self.flash("No language server for this file (see Settings ⌘,)", cx); return };
        let Some(srv) = self.lsp.server(&root, path, &self.lsp_tx) else { self.flash(if crate::core::remote::is_remote(&root) { "The language server is starting on the other machine…" } else { "The language server is starting… try again in a moment" }, cx); return };
        let text = st.read(cx).text().clone(); srv.sync(path, info.lang_id, &text.to_string());
        let p_sent = (path.to_string(), text.to_string());
        let end = crate::ui::lspui::lsp_pos(&text, text.len());
        let rx = srv.request("textDocument/codeAction", json!({"textDocument": {"uri": crate::core::lsp::uri_of(path)}, "range": {"start": {"line": 0, "character": 0}, "end": {"line": end.line, "character": end.character}}, "context": {"diagnostics": [], "only": ["source.organizeImports"], "triggerKind": 1}}));
        cx.spawn_in(window, async move |w, cx| {
            let v = match rx.await { Ok(Ok(v)) => v, Ok(Err(e)) => { let _ = w.update(cx, |w, cx| w.flash(&e, cx)); return } Err(_) => return };
            // (a server may answer with more than asked for: only its organize-imports action)
            let Some(mut a) = crate::ui::lspui::code_actions_of(&v).into_iter().find(|a| a.kind.as_ref().is_some_and(|k| k.as_str().starts_with("source.organizeImports")) || a.kind.is_none() && a.title.to_lowercase().contains("import")) else { let _ = w.update(cx, |w, cx| w.flash("Nothing to organize (or the language server cannot organize imports)", cx)); return };
            if a.edit.is_none() && a.command.is_none() { if let Ok(Ok(v)) = srv.request("codeAction/resolve", serde_json::to_value(&a).unwrap_or_default()).await { if let Ok(x) = serde_json::from_value(v) { a = x; } } }
            // (typed in meanwhile: the helper's places are for the older text, nothing is changed)
            if let Some(e) = &a.edit { let e = serde_json::to_value(e).unwrap_or_default(); let _ = w.update_in(cx, |w, window, cx| {
                let same = w.editors.docs.get(&p_sent.0).is_some_and(|d| d.state.read(cx).text().to_string() == p_sent.1);
                if !same || !w.lsp_edit_fits(&e, cx) { w.flash(crate::core::lsp::STALE_EDIT, cx); return }
                w.apply_workspace_edit(&e, window, cx); w.flash("Imports organized", cx);
            }); }
            if let Some(c) = &a.command { let _ = srv.request("workspace/executeCommand", json!({"command": c.command, "arguments": c.arguments})).await; if a.edit.is_none() { let _ = w.update(cx, |w, cx| w.flash("Imports organized", cx)); } }
        }).detach();
    }
    /// Peek Definition (VS Code ⌥F12, JetBrains ⌥Space / ⌘Y): the definition's lines in a small popup; Enter opens
    /// it. The language server answers (Tern's symbol reader without one); a file of another machine is read there.
    fn peek_definition(&mut self, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let (text, off) = { let s = st.read(cx); (s.text().clone(), s.cursor()) };
        let word = text.word_range(off.min(text.len())).or_else(|| text.word_range(off.saturating_sub(1))).map(|r| text.slice(r).to_string()).unwrap_or_default();
        let pos = crate::ui::lspui::lsp_pos(&text, off);
        let soon = crate::core::lsp::lang_info(path).and_then(|i| self.lsp.server_soon(&root, path, &self.lsp_tx).map(|s| (s, i)));
        let (t, p, r, wd) = (text.to_string(), path.to_string(), root.clone(), word.clone());
        let open: std::collections::HashSet<String> = self.editors.docs.keys().cloned().collect();
        cx.spawn_in(window, async move |w, cx| {
            let found = cx.background_executor().spawn(async move {
                let fallback = |t: &str| if wd.is_empty() { None } else { crate::core::lsp_files::definitions_at(&r, &p, t, pos.line, pos.character, &wd).into_iter().next().map(|d| (d.path, d.line.saturating_sub(1))) };
                let spot = match soon {
                    Some((soon, info)) => match soon.get().await {
                        Some(srv) => { srv.sync(&p, info.lang_id, &t);
                            let v = match srv.request("textDocument/definition", json!({"textDocument": {"uri": crate::core::lsp::uri_of(&p)}, "position": {"line": pos.line, "character": pos.character}})).await { Ok(Ok(v)) => v, _ => serde_json::Value::Null };
                            let first = v.as_array().and_then(|a| a.first().cloned()).or_else(|| v.is_object().then(|| v.clone()));
                            first.and_then(|l| { let uri = l["uri"].as_str().or(l["targetUri"].as_str())?; let rg = if l["targetSelectionRange"].is_object() { &l["targetSelectionRange"] } else { &l["range"] }; Some((crate::core::lsp::path_of(uri), rg["start"]["line"].as_u64()? as usize)) }).or_else(|| fallback(&t)) }
                        None => fallback(&t),
                    },
                    None => fallback(&t),
                };
                let (dp, line) = spot?;
                let first = line.saturating_sub(2);
                // a file open in a tab: its lines as the editor shows them (read below, on the window's thread)
                if open.contains(&dp) { return Some((dp, line, first, None)) }
                let body = read_text(&dp)?;
                Some((dp, line, first, Some(body.lines().skip(first).take(14).map(|l| l.chars().take(220).collect::<String>()).collect::<Vec<_>>())))
            }).await;
            let _ = w.update_in(cx, |w, window, cx| match found.and_then(|(dp, line, first, lines)| {
                let lines = match lines { Some(l) => l, None => { let t = w.editors.docs.get(&dp)?.state.read(cx).text().clone(); (first..(first + 14).min(t.lines_len())).map(|l| t.slice_line(l).to_string().trim_end_matches(['\n', '\r']).chars().take(220).collect()).collect() } };
                Some((dp, line, first, lines))
            }) {
                None => w.flash(&if word.is_empty() { "No definition here".to_string() } else { format!("No definition found for “{word}”") }, cx),
                Some((dp, line, first, lines)) => { let focus = cx.focus_handle(); window.focus(&focus, cx); w.editx.peek = Some(Peek { path: dp, line, first, lines, focus }); w.redraw(OVER, cx); }
            });
        }).detach();
    }
    fn peek_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.editx.peek.take() else { return };
        self.jump_to(&p.path, crate::ui::lspui::Jump::At(p.line + 1, 0), window, cx); self.focus_active(window, cx); cx.notify();
    }

    // -------------------------------------------------------------------------------------------- the split editor
    /// Group `i` takes the keyboard (a press in it).
    pub fn editx_focus_group(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project_mut() else { return };
        if ex::focus_group(p, i) { self.persist(); let _ = window; cx.notify(); }
    }
    /// The editor area: one group, or the groups of a split side by side (Split Right) or one above the other.
    pub fn editx_groups(&mut self, t: &Theme, p: &crate::core::store::Project, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(sp) = p.editor_split.clone().filter(|s| s.groups.len() > 1 && self.wins.cur_piece().is_none()) else { return self.editor_area(t, p, cx) };
        let mut shown: Vec<String> = p.active.iter().cloned().collect();
        let mut row = div().flex_1().flex().min_w_0().min_h_0().gap(px(6.)).when(sp.down, |d| d.flex_col());
        for (i, g) in sp.groups.iter().enumerate() {
            let focused = i == sp.focus;
            let inner = if focused { self.editor_area(t, p, cx) } else { self.group_view(t, p, i, g, &mut shown, window, cx) };
            row = row.child(div().id(SharedString::from(format!("egroup-{i}"))).relative().child(probe(format!("egroup-{i}"))).flex_1().flex_basis(gpui_kit::relative(0.)).min_w_0().min_h_0().flex().rounded(px(15.)).border_1()
                .border_color(if focused { t.clay.opacity(0.55) } else { gpui_kit::transparent_black() }).child(inner));
        }
        row.into_any_element()
    }
    /// A group without the keyboard: its tabs (a tap on one takes the keyboard there and shows it) and its file.
    #[allow(clippy::too_many_arguments)]
    fn group_view(&mut self, t: &Theme, p: &crate::core::store::Project, i: usize, g: &ex::EditorGroup, shown: &mut Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let active = g.active.clone();
        // (0.15.0) its tabs are a bar like every other: the same drawing and drag as the group with the keyboard
        let mut a = island(t).flex_1().child(self.file_tabs(t, p, i, cx));
        let body: AnyElement = match active {
            None => div().flex_1().into_any_element(),
            // a file shows in one group at a time (one editor per file): here it says so, a tap shows it here
            // (0.12.0) in a window of its own: a tap brings that window
            Some(path) if self.wins.holder("file", &path).is_some() => { let p2 = path.clone(); div().id(SharedString::from(format!("egroup-out-{i}"))).relative().child(probe(format!("egroup-out-{i}"))).flex_1().flex().flex_col().items_center().justify_center().gap(px(10.)).text_color(t.mu).cursor_pointer()
                .child(name_of(&path)).child(ghost(t).child("In its own window"))
                .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, _, _, cx| { w.reveal_piece("file", &p2, cx); })).into_any_element() }
            Some(path) if shown.contains(&path) => div().id(SharedString::from(format!("egroup-here-{i}"))).relative().child(probe(format!("egroup-here-{i}"))).flex_1().flex().flex_col().items_center().justify_center().gap(px(10.)).text_color(t.mu).cursor_pointer()
                .child(format!("{} is shown in the other group", name_of(&path))).child(ghost(t).child("Show Here"))
                .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, _, window, cx| { w.editx_focus_group(i, window, cx); w.focus_active(window, cx); })).into_any_element(),
            Some(path) => {
                shown.push(path.clone());
                if !self.editors.docs.contains_key(&path) && !self.editors.views.contains_key(&path) && !self.editors.failed.contains(&path) { if self.tab_content(&path, window, cx).is_err() { self.editors.failed.insert(path.clone()); } }
                let el = if let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) { self.file_body(t, &path, &st, |w, _| crate::ui::editor::editor_view(&st, w.saved.settings.font_size, &path), cx) }
                    else if let Some(v) = self.editors.views.get(&path).cloned() { self.file_view(t, &path, &v, cx) }
                    else { div().flex_1().flex().items_center().justify_center().text_color(t.fa).child(if self.editors.failed.contains(&path) { "This file cannot be shown" } else { "Opening…" }).into_any_element() };
                div().flex_1().min_h_0().flex().flex_col().capture_any_mouse_down(cx.listener(move |w, _, window, cx| w.editx_focus_group(i, window, cx))).child(el).into_any_element()
            }
        };
        a = a.child(body);
        a.into_any_element()
    }

    /// (0.15.0) ✕ on a tab of editor group `i` (⌥: Close Others in the group with the keyboard).
    pub fn group_tab_close(&mut self, i: usize, path: &str, others: bool, cx: &mut Context<Self>) {
        let mine = self.project().is_none_or(|p| p.editor_split.as_ref().is_none_or(|s| s.focus == i));
        match (mine, others) { (true, true) => self.close_other_tabs(path, cx), (true, false) => self.close_tab(path, cx), (false, _) => self.group_close_tab(i, path, cx) }
    }
    /// ✕ on a tab of a group without the keyboard: saved, kept for Reopen Closed Tab, its editor closed when no group
    /// shows it any more.
    /// Goes through the same guard as `close_tab` (a file with an open question about the other machine's version stays).
    pub fn group_close_tab(&mut self, i: usize, path: &str, cx: &mut Context<Self>) {
        if !self.tab_close_ok(path, cx) { return }
        self.editx_closed(path, cx);
        if let Some(p) = self.project_mut() { ex::close_in_group(p, i, path); }
        let shown = self.project().is_some_and(|p| p.tabs.iter().any(|t| t.path == path) || ex::held_elsewhere(p, path));
        if !shown { self.editors.close(path); }
        self.persist(); cx.notify();
    }

    // -------------------------------------------------------------------------------------------- drawing
    /// The popups of this module.
    pub fn editx_popups(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![];
        if let Some(p) = &self.editx.pick {
            let (kind, tt) = (p.kind, *t);
            let list = long_column("pick-list", p.rows.len(), 42., cx.processor(move |w: &mut Workspace, i: usize, _window, cx| {
                let t = &tt; let Some((r, sel)) = w.editx.pick.as_ref().and_then(|p| Some((p.rows.get(i)?, p.sel))) else { return div().into_any_element() };
                let title = name_of(&r.path);
                div().w_full().pb(px(2.)).child(div().id(SharedString::from(format!("pick-{i}"))).relative().child(probe(format!("pick-{i}"))).min_h(px(40.)).flex().items_center().gap(px(10.)).px(px(12.)).py(px(4.)).rounded(px(9.)).cursor_pointer().when(i == sel, |d| d.bg(t.sel)).hover(|s| s.bg(t.hover))
                    .child(crate::ui::tree::file_badge(&r.path, 20.))
                    .child(div().flex_1().min_w_0().flex().flex_col()
                        .child(div().flex().gap(px(6.)).child(div().font_weight(FontWeight::MEDIUM).child(title)).when_some(r.line, |d, l| d.child(div().text_color(t.fa).child(format!(":{l}")))))
                        .when(!r.text.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().when(r.line.is_some(), |d| d.font_family(MONO)).child(r.text.clone()))))
                    .when(kind == "bookmarks", |d| d.child(div().id(SharedString::from(format!("pick-x-{i}"))).relative().child(probe(format!("pick-x-{i}"))).p(px(4.)).rounded(px(5.)).hover(|s| s.bg(t.bd2)).child(icon("x", 13., t.fa))
                        .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.bm_remove(i, cx); }))))
                    .on_click(cx.listener(move |w, _, window, cx| w.pick_open(i, window, cx)))).into_any_element()
            }), window, cx).w_full().p(px(6.));
            let hint = match kind { "switcher" => "Hold ⌃ and press Tab to move, let go to open · ↑↓ ⏎ · Esc", "bookmarks" => "⏎ or a tap goes there · ✕ removes · Esc", _ => "↑↓ ⏎ or a tap · Esc" };
            out.push(div().absolute().occlude().inset_0().bg(t.scrim).flex().justify_center().pt(px(90.)).key_context("Overlay").track_focus(&p.focus)
                .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, window, cx| w.pick_close(window, cx)))
                .on_action(cx.listener(|w, _: &crate::ui::overlays::OvUp, _, cx| { if let Some(p) = w.editx.pick.as_mut() { p.sel = p.sel.saturating_sub(1); } w.redraw(OVER, cx); }))
                .on_action(cx.listener(|w, _: &crate::ui::overlays::OvDown, _, cx| { if let Some(p) = w.editx.pick.as_mut() { p.sel = (p.sel + 1).min(p.rows.len().saturating_sub(1)); } w.redraw(OVER, cx); }))
                .on_action(cx.listener(|w, _: &crate::ui::overlays::OvEnter, window, cx| { let i = w.editx.pick.as_ref().map(|p| p.sel).unwrap_or(0); w.pick_open(i, window, cx); }))
                .on_action(cx.listener(|w, _: &crate::ui::overlays::CloseOverlay, window, cx| w.pick_close(window, cx)))
                // the switcher: ⌃ let go opens the chosen tab
                .on_modifiers_changed(cx.listener(|w, e: &gpui_kit::ModifiersChangedEvent, window, cx| { if w.editx.pick.as_ref().is_some_and(|p| p.kind == "switcher" && p.held) && !e.modifiers.control { let i = w.editx.pick.as_ref().map(|p| p.sel).unwrap_or(0); w.pick_open(i, window, cx); } }))
                .child(div().id("pick").relative().child(probe(format!("pick:{kind}"))).on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).w(fit_w(560.)).max_h(crate::ui::overlays::ov_max(560.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
                    .child(div().h(px(46.)).flex_none().flex().items_center().px(px(16.)).border_b_1().border_color(t.bd).font_weight(FontWeight::SEMIBOLD).child(div().flex_1().min_w_0().child(p.title.clone())).child(kbd(t, "esc")))
                    .child(list)
                    .child(div().flex_none().px(px(14.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(12.5)).text_color(t.mu).child(hint)))
                .into_any_element());
        }
        if let Some(pk) = &self.editx.peek {
            let lines = pk.lines.iter().enumerate().map(|(k, l)| { let n = pk.first + k; div().flex().gap(px(12.)).when(n == pk.line, |d| d.bg(t.sel_soft)).child(div().w(px(44.)).flex_none().text_color(t.fa).flex().justify_end().child(format!("{}", n + 1))).child(div().whitespace_nowrap().child(if l.is_empty() { " ".to_string() } else { l.replace('\t', "    ") })) }).collect::<Vec<_>>();
            out.push(div().absolute().occlude().inset_0().flex().justify_center().pt(px(110.)).key_context("Overlay").track_focus(&pk.focus)
                .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, window, cx| { w.editx.peek = None; w.focus_active(window, cx); w.redraw(OVER, cx); }))
                .on_action(cx.listener(|w, _: &crate::ui::overlays::OvEnter, window, cx| w.peek_open(window, cx)))
                .on_action(cx.listener(|w, _: &crate::ui::overlays::CloseOverlay, window, cx| { w.editx.peek = None; w.focus_active(window, cx); w.redraw(OVER, cx); }))
                .child(div().id("peek").relative().child(probe("peek")).on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).w(fit_w(760.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(14.)).shadow_lg().flex().flex_col().overflow_hidden()
                    .child(div().h(px(40.)).flex().items_center().gap(px(10.)).px(px(14.)).border_b_1().border_color(t.bd).child(crate::ui::tree::file_badge(&pk.path, 18.)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(format!("{}:{}", name_of(&pk.path), pk.line + 1)))
                        .child(div().id("peek-open").relative().child(probe("peek-open")).child(primary(t).child("Open ⏎")).on_click(cx.listener(|w, _, window, cx| w.peek_open(window, cx))))
                        .child(div().id("peek-x").p(px(4.)).rounded(px(5.)).cursor_pointer().hover(|s| s.bg(t.bd2)).child(icon("x", 13., t.fa)).on_click(cx.listener(|w, _, window, cx| { w.editx.peek = None; w.focus_active(window, cx); w.redraw(OVER, cx); }))))
                    .child(div().id("peek-body").p(px(10.)).max_h(px(360.)).overflow_y_scroll().overflow_x_hidden().font_family(MONO).text_size(px(13.)).text_color(t.tx).flex().flex_col().children(lines)))
                .into_any_element());
        }
        out
    }
    pub fn zen_button(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.editx.zen.is_some().then(|| div().absolute().bottom(px(38.)).right(px(18.)).child(div().id("zen-off").relative().child(probe("zen-off")).child(chip(t).cursor_pointer().child("Show Panels (Esc)"))
            .on_click(cx.listener(|w, _, _, cx| w.zen_toggle(cx)))).into_any_element())
    }
}

/// A file's text where it is (this Mac, or the other machine), at most 5 MB; None when it cannot be read.
fn read_text(path: &str) -> Option<String> {
    if crate::core::remote::is_remote(path) { return crate::core::remote::text_get(path).ok().flatten() }
    crate::core::fsx::read_file(std::path::Path::new(path)).ok()
}
