//! Review: the changed files against HEAD (Review.tsx), a turn's checkpoint diff, or a worktree session's branch
//! (AgentDiff.tsx) — drawn with the component library's diff view, with Tern's file actions.
#[allow(unused_imports)] use crate::ui::parts::{CENTER, VIEW};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use std::rc::Rc;
// the review data and git actions live in the engine (they run on another machine for a remote project)
use crate::core::review::CUT;
pub use crate::core::review::{file_act, patch_with, revert_lines, ReviewReq};
#[allow(unused_imports)] use crate::core::review::git_out;

pub struct ReviewUi { pub key: String, pub state: Entity<DiffState>, pub split: bool, pub files: Rc<Vec<(String, usize, usize)>>, pub cur: Option<String>, pub edit: bool,
    /** the file "Edit file" asked for (once: it may come from another machine, or not at all), and whether the button was just pressed */ asked: Option<String>, pressed: bool, wide: Rc<std::cell::Cell<f32>>,
    /// each change of each file: (file, its first changed line in the file as it is now, the lines it spans there)
    pub hunks: Rc<Vec<(String, usize, usize, usize)>>, /** why the changes could not be read */ pub err: Option<String> }
/// How much of other reviews is kept, for going back to one.
const KEPT: usize = 8 << 20;
/// A patch, read (in the background: thousands of files, or one of a megabyte, take longer than a frame).
pub struct Changes { files: Vec<DiffFile>, list: Vec<(String, usize, usize)>, hunks: Vec<(String, usize, usize, usize)>, /** the patch's bytes */ size: usize, /** why there are none */ err: Option<String> }
impl Changes {
    pub fn read(patch: &Result<String, String>) -> Changes {
        let none = |e: String| Changes { files: vec![], list: vec![], hunks: vec![], size: 0, err: Some(e) };
        let patch = match patch { Ok(p) => p.as_str(), Err(e) => return none(e.clone()) };
        let files = match DiffFile::parse(patch) { Ok(f) => f, Err(e) => return none(e.to_string()) };
        // (a file too large to show whole says its real numbers)
        let mut all = std::collections::HashMap::new();
        if patch.contains(CUT) { let mut n = 0usize; for l in patch.lines() { if l.starts_with("diff --") { n += 1; } else if let Some((_, t)) = l.split_once(CUT).filter(|_| l.starts_with("@@ -")) && let Some((a, d)) = t.split_once(' ') && let (Ok(a), Ok(d)) = (a[1..].parse::<usize>(), d.trim_start_matches('\u{2212}').parse::<usize>()) { all.insert(n, (a, d)); } } }
        Changes { list: files.iter().enumerate().map(|(i, f)| { let (a, d) = all.get(&(i + 1)).copied().unwrap_or((f.additions(), f.deletions())); (f.path().to_string(), a, d) }).collect(), hunks: hunks_of(&files, patch), files, size: patch.len(), err: None }
    }
}
/// The changes of a unified patch, one per run of changed lines: (file, the line its ↶ sits on, first and last line it
/// covers in the file as it is now). File names come from the diff parser (spaces, other letters, folders named "b/"),
/// lines are counted by each hunk's header; files that are new, deleted, renamed or copied have none (Reject file is
/// their way).
pub fn patch_hunks(patch: &str) -> Vec<(String, usize, usize, usize)> { hunks_of(&DiffFile::parse(patch).unwrap_or_default(), patch) }
fn hunks_of(files: &[DiffFile], patch: &str) -> Vec<(String, usize, usize, usize)> {
    use gpui_component::diff::DiffFileStatus as St;
    // the patch's sections, in the order the parser gives the files
    let mut sections: Vec<Vec<&str>> = vec![];
    for l in patch.lines() { if l.starts_with("diff --git ") || sections.is_empty() { sections.push(vec![]); } sections.last_mut().unwrap().push(l); }
    if sections.first().is_some_and(|s| !s.first().is_some_and(|l| l.starts_with("diff --git "))) { sections.remove(0); }
    let mut out = vec![];
    for (f, sec) in files.iter().zip(sections.iter()) {
        if !matches!(f.status(), St::Modified) { continue }
        let name = f.path().to_string();
        let mut i = 0;
        while i < sec.len() {
            let Some(h) = sec[i].strip_prefix("@@ ") else { i += 1; continue };
            let nums: Vec<&str> = h.split_whitespace().take(2).collect();
            let range = |x: &str| { let mut it = x[1..].split(','); (it.next().and_then(|v| v.parse::<usize>().ok()).unwrap_or(1), it.next().and_then(|v| v.parse::<usize>().ok()).unwrap_or(1)) };
            let ((_, mut old_left), (new_start, new_count)) = match nums.as_slice() { [o, n] if o.starts_with('-') && n.starts_with('+') => (range(o), range(n)), _ => { i += 1; continue } };
            let mut new_left = new_count; let mut pos = new_start; i += 1;
            let last_line = (new_start + new_count).saturating_sub(1).max(1);
            let mut run: Option<(usize, usize)> = None; // (first new-side line, last new-side line) of the change being read
            let close = |run: &mut Option<(usize, usize)>, out: &mut Vec<(String, usize, usize, usize)>| { if let Some((a, b)) = run.take() { let at = a.min(last_line).max(1); out.push((name.clone(), at, at, b.max(a).min(last_line.max(a)).max(1))); } };
            while i < sec.len() && (old_left > 0 || new_left > 0) {
                let l = sec[i];
                match l.as_bytes().first() {
                    Some(b' ') => { close(&mut run, &mut out); old_left = old_left.saturating_sub(1); new_left = new_left.saturating_sub(1); pos += 1; }
                    Some(b'-') => { old_left = old_left.saturating_sub(1); if run.is_none() { run = Some((pos, pos)); } }
                    Some(b'+') => { new_left = new_left.saturating_sub(1); match run.as_mut() { Some(r) => r.1 = pos, None => run = Some((pos, pos)) } pos += 1; }
                    Some(b'\\') => {}
                    _ => break,
                }
                i += 1;
            }
            close(&mut run, &mut out);
        }
    }
    out
}
impl Workspace {
    /// What Review shows: the project, what is compared, and git's status then (another one is read again).
    fn review_key(&self, root: &str) -> String {
        // (0.15.0) the changes' fingerprint, made once when git's status is read (every frame sorted and joined them all)
        let git_sig = self.project().map(|p| format!("{:x}.{}", p.git.sig, p.git.total)).unwrap_or_default();
        format!("{}{git_sig}|{}", self.review_of(root), self.review_nonce)
    }
    /// The part of it that says which review this is, however its files change.
    fn review_of(&self, root: &str) -> String { format!("{root}|{}|", self.review.as_ref().map(|r| format!("{}{}{:?}", r.cwd, r.a, r.b)).unwrap_or_default()) }
    /// The file whose editor is beside the diff.
    pub fn review_file(&self) -> Option<String> {
        let u = self.review_ui.as_ref().filter(|u| u.edit && self.center == Center::Review)?; let dir = match self.review.as_ref() { Some(r) => &r.cwd, None => &self.project()?.root };
        Some(format!("{dir}/{}", u.cur.as_ref()?)).filter(|f| self.editors.docs.contains_key(f))
    }
    /// This file is being opened beside the diff ("Edit file"): it stays there and gets no tab.
    pub fn review_edits(&self, path: &str) -> bool { self.center == Center::Review && self.review_ui.as_ref().is_some_and(|u| u.edit && u.asked.as_deref() == Some(path)) }
    /// The changes for `key` are read, once: in the background (0.15.0; git ran on the window's thread while drawing), or
    /// on the machine that has the project. Review is drawn when they are here.
    fn review_read(&mut self, root: &str, key: &str, cx: &mut Context<Self>) {
        if self.remote.patches.contains_key(key) { return }
        // (the same review read before, or still being read: a large change is not kept once for each save)
        let of = self.review_of(root); self.remote.patches.retain(|k, _| !k.starts_with(&of)); self.remote.patches.insert(key.to_string(), None);
        let req = self.review.clone();
        if crate::core::remote::is_remote(root) { crate::core::remote::patch_async(root, req.as_ref().map(|r| r.a.clone()), req.as_ref().and_then(|r| r.b.clone()), key.to_string()); return }
        // (git's status as the tree has it; one is being read, after Stage file say: git is asked)
        let late = self.tree.git_due.contains(root) || self.tree.git_busy.contains_key(root);
        let known = self.project().filter(|_| !late).map(|p| p.git.clone()).unwrap_or_default();
        let root = root.to_string();
        self.changes_come(key.to_string(), move || patch_with(&root, req.as_ref(), &known), cx);
    }
    /// Review was opened: its changes are read from now, not from the next frame.
    pub fn review_ahead(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let key = self.review_key(&root);
        if self.review_ui.as_ref().is_none_or(|u| u.key != key) { self.review_read(&root, &key, cx); }
    }
    pub fn review_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return div().into_any_element() };
        let (req, key) = (self.review.clone(), self.review_key(&root));
        let made = if self.review_ui.as_ref().is_some_and(|u| u.key == key) { None } else {
            self.review_read(&root, &key, cx);
            match self.remote.patches.get(&key).cloned().flatten() { Some(p) => Some(p),
                // (the same review read again, after a save say: what it showed stays until the new one is here)
                None if self.review_ui.as_ref().is_some_and(|u| u.key.starts_with(&self.review_of(&root))) => None, None => return div().size_full().flex().items_center().justify_center().text_color(t.mu).child("Reading the changes…").into_any_element() }
        };
        if let Some(m) = made {
            let (files, list, hunks) = (m.files.clone(), m.list.clone(), m.hunks.clone());
            let split = self.review_ui.as_ref().map(|u| u.split).unwrap_or(false);
            let cur = self.review_ui.as_ref().and_then(|u| u.cur.clone()).filter(|c| list.iter().any(|x| &x.0 == c)).or(list.first().map(|x| x.0.clone()));
            let state = match self.review_ui.as_ref() { Some(u) => { let st = u.state.clone(); st.update(cx, |s, cx| s.set_files(files, cx)); st } None => { let d = cx.new(|cx| DiffState::new(files, cx));
                // (it colours its text in the background and says so itself; it is not a view of its own)
                cx.observe(&d, |w, _, cx| w.redraw(CENTER, cx)).detach(); d } };
            state.update(cx, |s, cx| s.set_mode(if split { DiffMode::Split } else { DiffMode::Unified }, cx));
            let (edit, asked, pressed, wide) = self.review_ui.as_ref().map(|u| (u.edit, u.asked.clone(), u.pressed, u.wide.clone())).unwrap_or_default();
            self.review_ui = Some(ReviewUi { key, state, split, files: Rc::new(list), cur, edit, asked, pressed, wide, hunks: Rc::new(hunks), err: m.err.clone() });
        }
        let u = self.review_ui.as_ref().unwrap();
        let (state, split, list, cur, edit) = (u.state.clone(), u.split, u.files.clone(), u.cur.clone(), u.edit);
        let sel = state.read(cx).selected_lines();
        let cur_abs = cur.as_ref().map(|c| format!("{}/{c}", req.as_ref().map(|r| r.cwd.clone()).unwrap_or(root.clone())));
        if edit && let Some(f) = cur_abs.as_ref() && let Some(u) = self.review_ui.as_mut() {
            let pressed = std::mem::take(&mut u.pressed);
            if (pressed || u.asked.as_deref() != Some(f)) && !self.editors.docs.contains_key(f) {
                u.asked = Some(f.clone()); let f = f.clone();
                let no = self.tab_content(&f, window, cx).err();
                // (a picture, or a file larger than the editor takes, has its own view: the button opens its tab)
                let own = no.is_none() && pressed && self.editors.views.contains_key(&f);
                if (no.is_some() || own) && let Some(u) = self.review_ui.as_mut() { u.edit = false; cx.defer_in(window, move |w, window, cx| { match no { Some(e) => w.flash(&e, cx), None => w.open_file(&f, window, cx) } w.redraw(VIEW, cx); }); }
            }
        }
        let wt = req.as_ref().and_then(|r| r.wt_sid.clone());
        let head_title = req.as_ref().map(|r| r.title.clone());
        let head = div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(12.)).border_b_1().border_color(t.bd)
            .child(ghost(t).id("rv-back").child("← Back to editor").on_click(cx.listener(|w, _, _, cx| { w.center = Center::Editor; w.review = None; cx.notify(); })))
            .when_some(head_title, |d, x| d.child(div().font_weight(FontWeight::SEMIBOLD).child(x)))
            .child(div().flex_1())
            .child(ghost(t).id("rv-mode").child(if split { "Unified" } else { "Side by side" }).on_click(cx.listener(|w, _, _, cx| { if let Some(u) = w.review_ui.as_mut() { u.split = !u.split; let m = if u.split { DiffMode::Split } else { DiffMode::Unified }; let st = u.state.clone(); st.update(cx, |s, cx| s.set_mode(m, cx)); } w.redraw(VIEW, cx); })))
            .when(req.is_none(), |d| d
                .child(ghost(t).id("rv-revsel").relative().child(probe("rv-revsel")).when(sel.is_none(), |d| d.opacity(0.5)).child("Revert selection").on_click(cx.listener(|w, _, _, cx| w.revert_selection(cx))))
                .child(ghost(t).id("rv-edit").relative().child(probe("rv-edit")).when(edit, |d| d.bg(t.sel_soft)).when(cur.is_none(), |d| d.opacity(0.5)).child(if edit { "Done editing" } else { "Edit file" }).on_click(cx.listener(|w, _, _, cx| { if let Some(u) = w.review_ui.as_mut() { u.edit = !u.edit; u.pressed = u.edit; } w.redraw(VIEW, cx); })))
                .child(ghost(t).id("rv-reject").when(cur.is_none(), |d| d.opacity(0.5)).child("Reject file").on_click(cx.listener(|w, _, _, cx| w.review_file_act("reject", cx))))
                .child(ghost(t).id("rv-stage").when(cur.is_none(), |d| d.opacity(0.5)).child("Stage file").on_click(cx.listener(|w, _, _, cx| w.review_file_act("stage", cx))))
                .child(primary(t).id("rv-commit").when(list.is_empty(), |d| d.opacity(0.5)).child("Commit…").on_click(cx.listener(|w, _, window, cx| w.open_overlay("commit", window, cx)))))
            .when_some(wt, |d, sid| { let (s1, s2) = (sid.clone(), sid.clone()); let merged = self.sess(&sid).and_then(|s| s.wt.as_ref().map(|w| w.merged)).unwrap_or(false);
                d.child(ghost(t).id("rv-discard").text_color(t.red).child("Discard").on_click(cx.listener(move |w, _, _, cx| { w.center = Center::Editor; w.review = None; w.wt_discard(&s1, cx); })))
                 .child(primary(t).id("rv-merge").when(merged, |d| d.opacity(0.5)).child(if merged { "Merged" } else { "Merge" }).on_click(cx.listener(move |w, _, _, cx| { w.wt_merge_then(&s2, cx, |w, _, cx| { w.review_nonce += 1; w.redraw(VIEW, cx); }); w.review_nonce += 1; w.redraw(VIEW, cx); }))) });
        let body: AnyElement = if let Some(e) = self.review_ui.as_ref().and_then(|u| u.err.clone()) {
            div().flex_1().flex().items_center().justify_center().child(div().flex().flex_col().items_center().max_w(px(520.)).text_color(t.fa).child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).mb(px(6.)).child("The changes could not be read")).child(div().text_center().child(e))
                .child(ghost(t).id("rv-again").relative().child(probe("rv-again")).mt(px(12.)).child("Try Again").on_click(cx.listener(|w, _, _, cx| { w.review_nonce += 1; w.redraw(VIEW, cx); })))).into_any_element()
        } else if list.is_empty() {
            div().flex_1().flex().items_center().justify_center().child(div().flex().flex_col().items_center().text_color(t.fa).child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).mb(px(6.)).child("No changes")).child("The working tree matches HEAD.")).into_any_element()
        } else {
            // (as many as the project has: only those in view are built)
            let tt = *t; let shown = list.clone();
            let files = long_column("rv-files", list.len(), 30., cx.processor(move |w: &mut Workspace, i: usize, _window, cx| {
                let t = &tt; let Some((f, a, dl)) = shown.get(i) else { return div().into_any_element() };
                let on = w.review_ui.as_ref().and_then(|u| u.cur.as_deref()) == Some(f.as_str()); let f2 = f.clone(); let name = f.rsplit('/').next().unwrap_or(f).to_string();
                div().id(SharedString::from(format!("rvf-{f}"))).relative().child(probe(format!("rvf-{f}"))).w_full().h(px(30.)).flex().items_center().gap(px(8.)).px(px(12.)).text_size(px(13.)).when(on, |d| d.bg(t.sel)).when(!on, |d| d.hover(|s| s.bg(t.hover)))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name)).child(div().text_size(px(12.)).text_color(t.green).child(format!("+{a}"))).child(div().text_size(px(12.)).text_color(t.red).child(format!("−{dl}")))
                    .on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.review_ui.as_mut() { u.cur = Some(f2.clone()); let st = u.state.clone(); let p = f2.clone(); st.update(cx, |s, cx| { s.set_all_files_collapsed(true, cx); s.set_file_collapsed(&p, false, cx); }); } w.redraw(VIEW, cx); })).into_any_element()
            }), window, cx).size_full().py(px(6.));
            let files = div().w(px(260.)).flex_none().h_full().border_r_1().border_color(t.bd).child(files);
            let editor = if edit { cur_abs.as_ref().and_then(|f| self.editors.docs.get(f)).map(|d| (d.state.clone(), cur_abs.clone().unwrap_or_default())) } else { None };
            // each change has ↶ in the gutter: a tap reverts that change (no line selection needed: touch)
            // (only for the working tree against HEAD: what a revert changes; a turn's, an Inbox item's or a worktree's
            // Review shows other changes)
            let hunks: Rc<Vec<(String, usize, usize, usize)>> = if req.is_none() { self.review_ui.as_ref().map(|u| u.hunks.clone()).unwrap_or_default() } else { Default::default() };
            let markers: Vec<gpui_component::diff::DiffGutterMarker> = hunks.iter().enumerate().map(|(i, (f, first, _, _))| gpui_component::diff::DiffGutterMarker::new(SharedString::from(format!("rvh-{i}")), gpui_component::diff::DiffLinePosition::new(f.clone(), gpui_component::diff::DiffSide::Modified, *first)).with_label("Revert this change")).collect();
            let (ws, tt) = (cx.weak_entity(), *t);
            let diff = Diff::new(&state).size_full().gutter_markers(markers).render_gutter_marker(move |m, _, _| {
                let i: usize = m.id().to_string().trim_start_matches("rvh-").parse().unwrap_or(usize::MAX);
                let h = hunks.get(i).cloned(); let ws = ws.clone();
                div().id(m.id().clone()).relative().child(probe(m.id().to_string())).size_full().flex().items_center().justify_center().rounded(px(3.)).cursor_pointer().text_size(px(11.)).text_color(tt.mu).hover(|s| s.bg(tt.hover).text_color(tt.tx)).child("↶")
                    .on_click(move |_, _, cx| { if let Some((f, _, a, b)) = h.clone() { let _ = ws.update(cx, |w, cx| w.revert_hunk(&f, a, b, cx)); } })
            });
            // (the diff lays itself out by the width it had when it was drawn last: drawn again when that changed)
            let wide = self.review_ui.as_ref().unwrap().wide.clone();
            let fit = gpui_kit::canvas(move |b, window, _| { let w = f32::from(b.size.width); if (wide.replace(w) - w).abs() > 0.5 { let v = window.current_view(); window.on_next_frame(move |_, cx| cx.notify(v)); } }, |_, _, _, _| {}).absolute().inset_0();
            div().flex_1().min_h_0().flex().child(files).child(div().flex_1().min_w_0().relative().child(diff).child(fit))
                .when_some(editor, |d, (st, path)| d.child(div().w(gpui_kit::relative(0.45)).flex_none().border_l_1().border_color(t.bd).flex().flex_col().children(self.disk_bar(t, &path, cx)).child(crate::ui::editor::editor_view(&st, self.saved.settings.font_size, &path))))
                .into_any_element()
        };
        island(t).flex_1().child(head).child(body).into_any_element()
    }
    /// The patch for Review's `key` is made and read in the background, then Review is drawn. (A few are kept: two windows
    /// can show Review of two projects; the ones being read always.)
    pub fn changes_come(&mut self, key: String, patch: impl FnOnce() -> Result<String, String> + Send + 'static, cx: &mut Context<Self>) {
        // (started here: a task of the window's thread would start it only after this frame)
        let read = cx.background_executor().spawn(async move { std::sync::Arc::new(Changes::read(&patch())) });
        cx.spawn(async move |w, cx| {
            let c = read.await;
            let _ = w.update(cx, |w, cx| {
                let all = &mut w.remote.patches; if !all.contains_key(&key) { return } // (it is read again already)
                let kept = || all.values().flatten(); if kept().count() >= 8 || kept().map(|c| c.size).sum::<usize>() + c.size > KEPT { all.retain(|_, v| v.is_none()); }
                all.insert(key, Some(c)); w.redraw(VIEW, cx);
            });
        }).detach();
    }
    /// Undo one change (its ↶ in the gutter: a tap, no line selection needed).
    pub fn revert_hunk(&mut self, file: &str, a: usize, b: usize, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        if crate::core::remote::is_remote(&root) { crate::core::remote::review_act(&root, "revert", file, a, b, true); return }
        // the file as it was, so the message's Undo puts the change back
        let full = format!("{}/{file}", root.trim_end_matches('/'));
        let before = std::fs::read_to_string(&full).ok();
        let done = revert_lines(&root, file, a, b, true); let left = std::fs::read_to_string(&full).ok();
        match done {
            Ok(n) => { self.refresh_git(); self.reload_clean(cx); self.review_nonce += 1; let msg = format!("Reverted {n} change{}", if n == 1 { "" } else { "s" });
                match before.zip(left) { Some((t, l)) => self.flash_with_undo(&msg, crate::ui::shell::Undo::Restore(full, t, l), cx), None => self.flash(&msg, cx) } }
            Err(e) => self.flash(&e, cx),
        }
    }
    /// Undo the selected changed lines in the working tree: the hunks they touch are applied in reverse.
    pub fn revert_selection(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(u) = self.review_ui.as_ref() else { return };
        let Some(sel) = u.state.read(cx).selected_lines() else { self.flash("Select the changed lines to revert (drag over line numbers)", cx); return };
        let file = sel.path().to_string(); let modified = sel.side() == gpui_component::diff::DiffSide::Modified;
        let (a, b) = (sel.start().min(sel.end()), sel.start().max(sel.end()));
        if crate::core::remote::is_remote(&root) { crate::core::remote::review_act(&root, "revert", &file, a, b, modified); return }
        match revert_lines(&root, &file, a, b, modified) {
            Ok(n) => { self.refresh_git(); self.reload_clean(cx); self.review_nonce += 1; self.flash(&format!("Reverted {n} change{}", if n == 1 { "" } else { "s" }), cx); }
            Err(e) => self.flash(&e, cx),
        }
    }
    fn review_file_act(&mut self, what: &str, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(cur) = self.review_ui.as_ref().and_then(|u| u.cur.clone()) else { return };
        if crate::core::remote::is_remote(&root) { crate::core::remote::review_act(&root, what, &cur, 0, 0, false); return }
        match file_act(&root, &cur, what) { Ok(msg) => { self.refresh_git(); self.reload_clean(cx); self.review_nonce += 1; self.flash(&msg, cx); } Err(e) => self.flash(&e, cx) }
    }
    #[cfg(test)] pub fn review_file_act_pub(&mut self, what: &str, cx: &mut Context<Self>) { self.review_file_act(what, cx) }
    /// A Review action done on the other Mac came back.
    pub fn review_done(&mut self, r: Result<String, String>, cx: &mut Context<Self>) {
        match r { Ok(msg) => { self.refresh_git(); self.reload_clean(cx); self.review_nonce += 1; self.flash(&msg, cx); } Err(e) => self.flash(&e, cx) }
    }
}

