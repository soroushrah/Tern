//! The tree, git's colours and open files follow changes made outside Tern: Finder, a terminal, git, Claude's shell
//! commands, the other Mac. A local project is watched (core/fswatch.rs: one batch a moment after the first change);
//! a project on another Mac is asked every 2 s while Tern is in front; coming back to Tern, the toolbar's reload button
//! and Reload All from Disk (⌥⌘Y) read every shown folder again.
#[allow(unused_imports)] use crate::ui::parts::{BARS, CENTER, OVER, TREE};
use crate::core::{fswatch, remote};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, px, AnyElement, Context, FontWeight};

/// Folders whose changes alone do not make Tern read git's status again (they are ignored by git almost always).
/// (0.15.0) with every dependency and build folder search knows by name (core/gitstat.rs `is_dep_dir`): never by .gitignore
const NOISY: &[&str] = &[".build"];
/// Whether a change under `root` can change what git's status shows: not inside a dependency or build folder (by name),
/// and not inside a folder git already gives as one new folder (`map`: its files are new whatever they become).
pub fn moves_git(root: &str, p: &str, map: &crate::core::gitstat::GitMap) -> bool {
    let rel = p.strip_prefix(root).unwrap_or(p).trim_start_matches('/');
    if rel.split('/').any(|seg| NOISY.contains(&seg) || crate::core::gitstat::is_dep_dir(seg)) { return false }
    // (the folder itself changing, e.g. removed, still counts)
    !map.new_dirs().any(|d| p.len() > d.len() + 1 && p.starts_with(d) && p.as_bytes()[d.len()] == b'/')
}

impl Workspace {
    /// Once at start: the watcher wakes the window through the queue remote and database answers use; another Mac's
    /// project is asked what changed every 2 s.
    pub fn fs_start(&mut self, cx: &mut Context<Self>) {
        fswatch::on_wake(|root| remote::emit_db(format!("fs\u{1}{root}"), Ok(serde_json::Value::Null)));
        cx.spawn(async move |w, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            if w.update(cx, |w, cx| { w.fs_remote_poll(cx); w.fs_view_poll(cx); }).is_err() { break }
        }).detach();
    }
    /// (0.15.0) The tree's folders of projects no window shows are let go (read again when the project is shown: every
    /// folder ever opened in every project was kept).
    pub fn tree_prune(&mut self, root: &str) {
        let shown: Vec<String> = std::iter::once(crate::ui::wins::MAIN).chain(self.wins.list.iter().filter(|w| w.kind.whole()).map(|w| w.id))
            .filter_map(|w| self.win_active_project(w)).filter_map(|pid| self.saved.projects.iter().find(|p| p.id == pid).map(|p| p.root.trim_end_matches('/').to_string())).chain(std::iter::once(root.trim_end_matches('/').to_string())).collect();
        self.tree.dirs.retain(|d, _| shown.iter().any(|r| d == r || (d.starts_with(r.as_str()) && d.as_bytes().get(r.len()) == Some(&b'/'))));
    }
    /// Watch the shown project. (0.13.0) Every whole window's shown project is watched (the main window's, each project
    /// window's); one no window shows any longer stops being watched.
    pub fn fs_watch(&mut self, root: &str) {
        if remote::is_remote(root) || root.is_empty() { return }
        if !self.tree.watched_all.contains_key(root) && fswatch::watch(root).is_ok() { self.tree.watched_all.insert(root.to_string(), fswatch::changes(root, u64::MAX).seq); }
        if let Some(s) = self.tree.watched_all.get(root) { self.tree.watched = Some(root.to_string()); self.tree.seq = *s; }
        let shown: std::collections::HashSet<String> = std::iter::once(crate::ui::wins::MAIN).chain(self.wins.list.iter().filter(|w| w.kind.whole()).map(|w| w.id))
            .filter_map(|w| self.win_active_project(w)).filter_map(|pid| self.saved.projects.iter().find(|p| p.id == pid).map(|p| p.root.clone())).chain(std::iter::once(root.to_string())).collect();
        let gone: Vec<String> = self.tree.watched_all.keys().filter(|r| !shown.contains(*r)).cloned().collect();
        for r in gone { fswatch::unwatch(&r); self.tree.watched_all.remove(&r); }
    }
    /// The watcher saw a change: read the batch a moment later (a storm of changes is one read).
    pub fn fs_wake(&mut self, cx: &mut Context<Self>) {
        if self.tree.due { return }
        self.tree.due = true;
        cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(250)).await; let _ = w.update(cx, |w, cx| { w.tree.due = false; w.fs_flush(cx); }); }).detach();
    }
    /// Read what changed in the watched projects since the last read and show it.
    pub fn fs_flush(&mut self, cx: &mut Context<Self>) {
        let roots: Vec<(String, u64)> = self.tree.watched_all.iter().map(|(r, s)| (r.clone(), *s)).collect();
        for (root, seq) in roots {
            let c = fswatch::changes(&root, seq);
            self.tree.watched_all.insert(root.clone(), c.seq);
            if self.tree.watched.as_deref() == Some(root.as_str()) { self.tree.seq = c.seq; }
            // its watcher started again (numbers from 0): read everything shown
            if c.seq < seq { self.fs_resync(cx); continue }
            self.fs_apply(&root, &c.paths, c.git, c.all, cx);
        }
    }
    /// Changed paths: their folders that the tree shows are read again (a removed folder leaves it), open files reload
    /// (unsaved edits are kept and the file says it changed on disk; a deleted one says so), git's colours follow.
    pub fn fs_apply(&mut self, root: &str, paths: &[String], git: bool, all: bool, cx: &mut Context<Self>) {
        if all { self.fs_resync(cx); return }
        if paths.is_empty() && !git { return }
        // a tab whose file could not be shown is tried again once its file changed (it may be there now)
        let mut again = false; for p in paths { again |= self.editors.failed.remove(p); }
        let dirs: Vec<String> = fswatch::dirs_of(paths).into_iter().filter(|d| self.tree.dirs.contains_key(d)).collect();
        for d in &dirs { self.tree.load(d); }
        if paths.iter().any(|p| self.editors.docs.contains_key(p)) { self.reload_clean(cx); }
        self.md_files_changed(paths, cx);
        for p in paths.iter().filter(|p| self.editors.views.contains_key(*p)).cloned().collect::<Vec<_>>() { self.view_changed(&p, cx); }
        // (0.15.0) only a change that can move git's status reads it again (writing 10,000 files into a .venv or into a
        // folder that is already new does not), and for the project that changed, not the one shown
        let map = self.saved.projects.iter().find(|p| p.root == root).map(|p| p.git.clone()).unwrap_or_default();
        if git || paths.iter().any(|p| moves_git(root, p, &map)) { self.fs_git(root, cx); }
        // (0.18.1) the files' own places: the tree when a folder it shows changed, the editor when an open file did (a
        // build writing thousands of files drew the whole window four times a second)
        if !dirs.is_empty() { self.redraw(TREE, cx); }
        if again || paths.iter().any(|p| self.editors.docs.contains_key(p) || self.editors.views.contains_key(p) || self.project().is_some_and(|x| x.active.as_ref() == Some(p))) { self.redraw(CENTER.and(TREE).and(BARS), cx); }
    }
    /// git's status of a project again, at most once a second (the last change of a burst is always read).
    fn fs_git(&mut self, root: &str, cx: &mut Context<Self>) {
        let now = crate::core::team::now();
        let read = |w: &mut Workspace, root: &str| { if remote::is_remote(root) { if w.project().is_some_and(|p| p.root == root) { w.refresh_git(); } } else { w.gx_git_changed(); w.tree.git_due.insert(root.to_string()); } };
        if now.saturating_sub(self.tree.git_at) >= 1000 { self.tree.git_at = now; read(self, root); self.redraw(OVER, cx); return }
        self.tree.git_later.insert(root.to_string());
        if self.tree.git_at > now { return } // one is already waiting
        let wait = 1000 - now.saturating_sub(self.tree.git_at);
        self.tree.git_at = now + wait;
        cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(wait)).await; let _ = w.update(cx, |w, cx| { for r in std::mem::take(&mut w.tree.git_later) { read(w, &r); } w.redraw(OVER, cx); }); }).detach();
    }
    /// Read every folder the tree shows again, git's status and open files (back in Tern, the reload button, ⌥⌘Y).
    pub fn fs_resync(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let dirs: Vec<String> = self.tree.dirs.keys().filter(|d| **d == root || d.starts_with(&format!("{root}/"))).cloned().collect();
        for d in &dirs { self.tree.load(d); }
        if !self.tree.dirs.contains_key(&root) { self.tree.load(&root); }
        if self.tree.watched_all.contains_key(&root) { let n = fswatch::changes(&root, u64::MAX).seq; self.tree.watched_all.insert(root.clone(), n); if self.tree.watched.as_deref() == Some(root.as_str()) { self.tree.seq = n; } }
        for p in self.editors.views.keys().cloned().collect::<Vec<_>>() { self.view_changed(&p, cx); }
        self.editors.failed.clear();
        self.refresh_git(); self.reload_clean(cx); cx.notify();
    }
    /// (0.18.2) The files in view that no watcher sees (a log outside the project, a very large file): looked at every 2 seconds.
    pub fn fs_view_poll(&mut self, cx: &mut Context<Self>) {
        self.big_tick(cx);
        let out = |p: &String| self.editors.docs.contains_key(p) && !remote::is_remote(p) && !self.tree.watched_all.keys().any(|r| p.strip_prefix(r.trim_end_matches('/')).is_some_and(|x| x.starts_with('/')));
        if self.files_in_view().iter().any(|p| out(p) && match crate::ui::viewer::stamp(p) { None => !self.editors.gone.contains(p), n => n.as_ref() != self.editors.looked.get(p) }) { self.reload_clean(cx); }
    }
    /// The files whose text is on the screen: each window's tab in front, and the other groups of a split.
    pub fn files_in_view(&self) -> Vec<String> {
        let mut v: Vec<String> = self.wins.list.iter().filter_map(|w| w.pieces.get(w.active)).filter(|p| p.kind == "file").map(|p| p.id.clone()).collect();
        for w in std::iter::once(crate::ui::wins::MAIN).chain(self.wins.list.iter().filter(|w| w.kind.whole()).map(|w| w.id)) { let Some(p) = self.win_active_project(w).and_then(|id| self.saved.projects.iter().find(|p| p.id == id)) else { continue }; v.extend(p.active.clone()); if let Some(s) = &p.editor_split { v.extend(s.groups.iter().filter_map(|g| g.active.clone())); } }
        v.sort(); v.dedup(); v
    }
    /// A project on another Mac: what changed there since the last look (its Tern watches the folder). A Tern too old
    /// to tell is not asked again; coming back to Tern still reads everything shown.
    fn fs_remote_poll(&mut self, cx: &mut Context<Self>) {
        if !self.window_active || self.tree.rpoll { return }
        let Some(root) = self.project().map(|p| p.root.clone()).filter(|r| remote::is_remote(r)) else { return };
        let online = remote::split(&root).and_then(|(id, _)| self.remote.states.get(id)).is_some_and(|st| st.online());
        if self.tree.rold.contains(&root) || !online { return }
        let after = self.tree.rseq.get(&root).copied();
        self.tree.rpoll = true;
        cx.spawn(async move |w, cx| {
            let r2 = root.clone();
            let r = cx.background_executor().spawn(async move { remote::call(&r2, "fs_changes", serde_json::json!({"root": r2, "after": after.unwrap_or(0)})) }).await;
            let _ = w.update(cx, |w, cx| { w.tree.rpoll = false; match r {
                Ok(v) => {
                    let seq = v["seq"].as_u64().unwrap_or(0);
                    w.tree.rseq.insert(root.clone(), seq);
                    // the first look only marks where to start
                    let Some(after) = after else { return };
                    if seq < after { w.fs_resync(cx); return }
                    let Some(id) = remote::split(&root).map(|x| x.0.to_string()) else { return };
                    let paths: Vec<String> = v["paths"].as_array().map(|a| a.iter().filter_map(|p| p.as_str()).map(|p| remote::join(&id, p)).collect()).unwrap_or_default();
                    w.fs_apply(&root, &paths, v["git"].as_bool().unwrap_or(false), v["all"].as_bool().unwrap_or(false), cx);
                }
                Err(e) if e.contains("does not know") => { w.tree.rold.insert(root); }
                Err(_) => {}
            } });
        }).detach();
    }
    /// The bar over a file that could not be saved, that changed on disk while it had unsaved edits, or that was deleted.
    pub fn disk_bar(&self, t: &Theme, path: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bar = || div().flex_none().flex().flex_wrap().items_center().gap(px(10.)).px(px(16.)).py(px(6.)).text_size(px(12.5)).border_b_1().border_color(t.bd);
        if let Some(why) = self.editors.unsaved.get(path).filter(|_| self.editors.is_dirty(path, cx)) {
            let (p1, p2) = (path.to_string(), path.to_string());
            return Some(bar().bg(t.red.opacity(0.08)).child(div().flex_1().min_w(px(160.)).text_color(t.tx).child(format!("Not saved: {why}")))
                .child(ghost(t).id("save-again").relative().child(probe("save-again")).child("Try Again").on_click(cx.listener(move |w, _, _, cx| w.save_again(&p1, cx))))
                .child(ghost(t).id("save-discard").relative().child(probe("save-discard")).child("Discard Changes").on_click(cx.listener(move |w, _, window, cx| {
                    let saved = w.editors.docs.get(&p2).map(|d| d.saved.clone()).unwrap_or_default();
                    w.editors.set_text(&p2, &saved.to_string(), window, cx); w.reload_clean(cx); w.redraw(CENTER, cx); }))).into_any_element())
        }
        if self.editors.gone.contains(path) {
            let p = path.to_string();
            return Some(bar().bg(t.red.opacity(0.08)).child(div().flex_1().min_w(px(160.)).text_color(t.tx).child("This file was deleted on disk. Saving (⌘S) puts it back."))
                .child(ghost(t).id("disk-close").relative().child(probe("disk-close")).child("Close Tab").on_click(cx.listener(move |w, _, _, cx| w.close_tab(&p, cx)))).into_any_element())
        }
        if self.editors.changed.contains(path) && remote::is_remote(path) {
            let (p1, p2) = (path.to_string(), path.to_string());
            return Some(bar().bg(t.amber.opacity(0.10)).child(div().flex_1().min_w(px(160.)).text_color(t.tx).font_weight(FontWeight::MEDIUM).child("This file changed on the other machine since you last saw it. Your save did not overwrite it."))
                .child(ghost(t).id("disk-load").relative().child(probe("disk-load")).child("Load Their Version").on_click(cx.listener(move |w, _, _, cx| { w.remote.take_theirs.insert(p1.clone()); remote::read_async(&p1); w.redraw(CENTER, cx); })))
                .child(ghost(t).id("disk-keep").relative().child(probe("disk-keep")).child("Keep Mine").on_click(cx.listener(move |w, _, _, cx| { let text = w.editors.docs.get(&p2).map(|d| d.state.read(cx).text().clone()); if let Some(text) = text { remote::write_over(&p2, &text.to_string()); w.editors.sent.entry(p2.clone()).or_default().push(text); } w.editors.changed.remove(&p2); w.redraw(CENTER, cx); })))
                .child({ let p3 = path.to_string(); ghost(t).id("disk-discard").relative().child(probe("disk-discard")).child("Discard Mine").on_click(cx.listener(move |w, _, window, cx| {
                    // the user's edits go; the editor shows the last text it had from the other machine (the tab can close)
                    let saved = w.editors.docs.get(&p3).map(|d| d.saved.clone()).unwrap_or_default();
                    w.editors.set_text(&p3, &saved.to_string(), window, cx); w.editors.changed.remove(&p3); w.editors.sent.remove(&p3);
                    w.remote.take_theirs.insert(p3.clone()); remote::read_async(&p3); w.redraw(CENTER, cx); })) })
                .into_any_element())
        }
        if self.editors.changed.contains(path) {
            let (p1, p2) = (path.to_string(), path.to_string());
            return Some(bar().bg(t.amber.opacity(0.10)).child(div().flex_1().min_w(px(160.)).text_color(t.tx).font_weight(FontWeight::MEDIUM).child(if self.editors.is_dirty(path, cx) { "This file changed on disk, and you have unsaved edits." } else { "This file changed on disk, and it is not text the editor can show." }))
                .child(ghost(t).id("disk-load").relative().child(probe("disk-load")).child("Load Disk Version").on_click(cx.listener(move |w, _, window, cx| { if let Err(e) = w.editors.take_disk(&p1, true, window, cx) { w.flash(&format!("It cannot be shown: {e}"), cx); } w.big_instead(window, cx); w.redraw(CENTER, cx); })))
                .child(ghost(t).id("disk-keep").relative().child(probe("disk-keep")).child("Keep Mine").on_click(cx.listener(move |w, _, window, cx| { let _ = w.editors.take_disk(&p2, false, window, cx); if w.saved.settings.auto_save { w.schedule_save_pub(p2.clone(), cx); } w.redraw(CENTER, cx); }))).into_any_element())
        }
        None
    }
}
