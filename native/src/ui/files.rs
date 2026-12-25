//! Managing files in the tree, here and in a remote project (the work then runs on the other Mac): select (click, ⌘-click,
//! ⇧-click, arrows), new file / folder and rename right in the tree, duplicate, copy / cut / paste (with Finder too),
//! drag to move, drop from Finder to copy, Move to…, delete to the Trash with ⌘Z, copy path, reveal in Finder, a terminal
//! or a search in that folder. And Claude: ask about these files, write a new file, update references after a rename or
//! move, and a check before deleting code other files still mention.
#[allow(unused_imports)] use crate::ui::parts::{OVER, STATUS, TREE};
use crate::core::xfer;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use serde_json::json;

/// 25668 → "25,668".
pub fn fmt_n(n: usize) -> String { let s = n.to_string(); let mut o = String::new(); for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { o.push(','); } o.push(c); } o }
/// The name the new-item row uses in the tree.
pub const NEW_ROW: &str = "\u{1}new";

#[derive(Default)]
pub struct FilesState {
    /// selected paths (in click order), and where a ⇧-click range starts
    pub sel: Vec<String>,
    pub anchor: Option<String>,
    /// "Select" is on: each tap adds a file to the selection or takes it out (as ⌘-click), for touch
    pub multi: bool,
    /// (0.15.0) projects whose "N of M changes shown" line was hidden (✕)
    pub git_cap_hidden: std::collections::HashSet<String>,
    /// Tern's own copy / cut, and the Mac clipboard's count when it was put there (Finder's copy is newer when it differs)
    pub clip: Option<(Vec<String>, bool, isize)>,
    /// a name being typed: a new file / folder in a folder, or a new name
    pub edit: Option<Edit>,
    /// the right-click menu: what it is about, where
    pub menu: Option<(Vec<String>, gpui_kit::Point<gpui_kit::Pixels>)>,
    pub ask: Option<Ask>,
    /// what went to the Trash, to put back with ⌘Z
    pub undo: Vec<Vec<(String, String)>>,
    /// a copy running: what, how far (0…1)
    pub busy: Option<(String, f32)>,
    /// a code file renamed or moved: offer Claude to update what refers to it
    pub refs: Option<(String, String)>,
    /// "Move to…": what moves, the filter box, the project's folders
    pub mover: Option<(Vec<String>, Entity<InputState>, Vec<String>)>,
    /// "New file with Claude…": in which folder, the description box
    pub ai_new: Option<(String, Entity<InputState>)>,
}
pub enum Edit { New { parent: String, dir: bool, input: Entity<InputState> }, Rename { path: String, input: Entity<InputState> } }
pub enum Ask {
    /// names taken where things are pasted / dropped / moved: replace, keep both or skip
    Clash { srcs: Vec<String>, dir: String, mv: bool, taken: Vec<String> },
    /// a delete that needs a yes: several items, a folder, or code other files mention
    Delete { paths: Vec<String>, refs: Vec<(String, Vec<String>)> },
}

fn parent(p: &str) -> String { p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default() }
fn is_code(p: &str) -> bool { let e = p.rsplit('.').next().unwrap_or("").to_lowercase(); ["rs", "ts", "tsx", "js", "jsx", "mjs", "py", "php", "java", "kt", "go", "rb", "swift", "c", "h", "cpp", "hpp", "cs", "vue", "svelte", "scala", "dart", "m", "mm", "ex", "exs"].contains(&e.as_str()) }

impl Workspace {
    pub(crate) fn root(&self) -> String { self.project().map(|p| p.root.clone()).unwrap_or_default() }
    /// What an action is about: the selection, else the open file.
    pub fn files_targets(&self) -> Vec<String> { if !self.files.sel.is_empty() { self.files.sel.clone() } else { self.project().and_then(|p| p.active.clone()).into_iter().collect() } }
    pub(crate) fn is_dir(&self, p: &str) -> bool { self.tree.dirs.values().flatten().any(|e| e.path == p && e.is_dir) || p == self.root() }
    /// The folder things go into: a selected folder, else the folder of the selected file, else the project.
    fn files_dir_for(&self, paths: &[String]) -> String {
        match paths.first() { Some(p) if self.is_dir(p) => p.clone(), Some(p) => parent(p), None => self.root() }
    }
    pub(crate) fn reload_dirs(&mut self, dirs: &[String]) { let mut seen = std::collections::HashSet::new(); for d in dirs { if seen.insert(d.clone()) { self.tree.load(d); } } self.refresh_git(); }
    /// A file / folder that moved (renamed): open tabs follow it (saved, reopened at the new path), the tree keeps it open.
    pub(crate) fn files_moved(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        let pre = format!("{from}/");
        // (0.18.2) the language helpers hear of it (the imports, for those that change them afterwards)
        let dir = self.is_dir(from); self.lsp.did_rename(&self.root(), &[(from.to_string(), to.to_string(), dir)]);
        let mut tabs: Vec<String> = self.project().map(|p| p.tabs.iter().map(|t| t.path.clone()).filter(|t| t == from || t.starts_with(&pre)).collect()).unwrap_or_default();
        // (0.9.1) the other groups of a split editor too
        for t in self.project().and_then(|p| p.editor_split.as_ref()).map(|s| s.groups.iter().flat_map(|g| g.tabs.clone()).collect::<Vec<_>>()).unwrap_or_default() { if (t == from || t.starts_with(&pre)) && !tabs.contains(&t) { tabs.push(t); } }
        // open editors (unsaved edits included) and views follow the file to its new name
        let fix0 = |p: &str| if p == from { to.to_string() } else if let Some(r) = p.strip_prefix(&pre) { format!("{to}/{r}") } else { p.to_string() };
        // (0.18.1) a text that waits for its tab to be shown goes along too (renamed twice before that, or a save its machine
        // refused), with why it is not saved
        let held: Vec<String> = self.editors.carry.keys().chain(self.remote.refused.keys()).filter(|p| *p == from || p.starts_with(&pre)).cloned().collect();
        for p in held {
            let n = fix0(&p);
            if let Some(t) = self.editors.carry.remove(&p) { self.editors.carry.insert(n.clone(), t); if self.editors.changed.remove(&p) { self.editors.changed.insert(n.clone()); } if let Some(l) = self.editors.looked.remove(&p) { self.editors.looked.insert(n.clone(), l); } }
            if let Some(t) = self.remote.refused.remove(&p) { self.remote.refused.insert(n.clone(), t); self.editors.changed.remove(&p); self.editors.changed.insert(n.clone()); }
            if let Some(w) = self.editors.unsaved.remove(&p) { self.editors.unsaved.insert(n, w); }
        }
        // each editor opens again under its new name (its saving, language server and colours follow the name); unsaved
        // edits are carried over to it, never written to the old name
        for t in &tabs {
            let unsaved = self.editors.docs.get(t).map(|d| (d.state.read(cx).value().to_string(), d.saved.clone())).filter(|(now, saved)| now != saved).map(|x| x.0);
            if let Some(text) = unsaved { self.editors.carry.insert(fix0(t), text); }
            if self.editors.views.contains_key(t) { crate::ui::viewer::forget_picture(t, cx); }
            if crate::core::remote::is_remote(t) { crate::core::remote::moved(t, &fix0(t)); }
            // (its open question goes along, and what its file was when it was read last: a change since is still seen)
            let (asked, seen) = (self.editors.changed.remove(t), self.editors.looked.get(t).copied());
            self.editors.close(t); if self.editors.carry.contains_key(&fix0(t)) { if asked { self.editors.changed.insert(fix0(t)); } if let Some(n) = seen { self.editors.looked.insert(fix0(t), n); } } self.md_moved(t, &fix0(t), cx);
        }
        let fix = |p: &str| if p == from { to.to_string() } else if let Some(r) = p.strip_prefix(&pre) { format!("{to}/{r}") } else { p.to_string() };
        if let Some(p) = self.project_mut() {
            for t in p.tabs.iter_mut() { t.path = fix(&t.path); }
            if let Some(a) = p.active.clone() { p.active = Some(fix(&a)); }
            // (0.9.1) the split editor's other groups and the bookmarks follow it too
            if let Some(sp) = p.editor_split.as_mut() { for g in sp.groups.iter_mut() { for t in g.tabs.iter_mut() { *t = fix(t); } if let Some(a) = g.active.clone() { g.active = Some(fix(&a)); } } }
            for b in p.bookmarks.iter_mut() { b.path = fix(&b.path); }
            let ex: Vec<(String, bool)> = p.expanded.iter().map(|(k, v)| (fix(k), *v)).collect(); p.expanded = ex.into_iter().collect();
            if let Some(s) = p.sel_dir.clone() { p.sel_dir = Some(fix(&s)); }
        }
        self.files.sel = self.files.sel.iter().map(|p| fix(p)).collect();
        self.persist(); cx.notify();
    }
    /// Text of these files (or of files in these folders) that is not saved: typed in an open one, waiting for its tab,
    /// refused by its machine.
    pub(crate) fn files_unsaved(&self, paths: &[String], cx: &gpui_kit::App) -> Vec<String> {
        let (e, r) = (&self.editors, &self.remote.refused);
        let mut v: Vec<String> = e.docs.keys().filter(|p| e.is_dirty(p, cx)).chain(e.carry.keys()).chain(r.keys()).filter(|t| paths.iter().any(|g| *t == g || t.starts_with(&format!("{g}/")))).cloned().collect(); v.sort(); v.dedup(); v
    }
    /// The person deleted them, or put others in their place: a text that waited goes with its file (saved later it made the
    /// file again).
    pub(crate) fn files_deleted(&mut self, paths: &[String], cx: &mut Context<Self>) {
        self.files_gone(paths, &[], cx);
        let gone = |t: &str| paths.iter().any(|g| t == g || t.starts_with(&format!("{g}/")));
        self.editors.carry.retain(|p, _| !gone(p)); self.editors.unsaved.retain(|p, _| !gone(p)); self.editors.changed.retain(|p| !gone(p)); self.remote.refused.retain(|p, _| !gone(p));
    }
    /// They were dragged out of the window (Finder has them now): text that is not saved stays in its tab, and saving it makes
    /// the file again.
    pub(crate) fn files_dragged_out(&mut self, paths: &[String], cx: &mut Context<Self>) {
        let kept = self.files_unsaved(paths, cx); self.files_gone(paths, &kept, cx);
        for k in kept.iter().filter(|k| self.editors.docs.contains_key(*k)) { self.editors.gone.insert(k.clone()); }
        match kept.as_slice() { [] => {} [one] => self.flash(&format!("{} was moved out · its unsaved text is still in its tab", xfer::base(one)), cx), many => self.flash(&format!("Moved out · the unsaved text of {} files is still in their tabs", many.len()), cx) }
    }
    /// These files are not there any more: their tabs, their places in a split and their bookmarks go, but not of the `kept`.
    pub(crate) fn files_gone(&mut self, paths: &[String], kept: &[String], cx: &mut Context<Self>) {
        let gone = |t: &str| !kept.iter().any(|k| k == t) && paths.iter().any(|g| t == g || t.starts_with(&format!("{g}/")));
        let open: Vec<String> = self.project().map(|p| p.tabs.iter().map(|t| t.path.clone()).filter(|t| gone(t)).collect()).unwrap_or_default();
        for t in open { self.editors.close(&t); self.md_forget(&t, cx); if let Some(p) = self.project_mut() { p.tabs.retain(|x| x.path != t); if p.active.as_deref() == Some(t.as_str()) { p.active = p.tabs.last().map(|x| x.path.clone()); } } }
        // (0.9.1) the split editor's other groups and the bookmarks lose them too
        let mut far = vec![];
        if let Some(p) = self.project_mut() {
            if let Some(sp) = p.editor_split.as_mut() { for g in sp.groups.iter_mut() { far.extend(g.tabs.iter().filter(|t| gone(t)).cloned()); g.tabs.retain(|t| !gone(t)); } }
            p.bookmarks.retain(|b| !gone(&b.path)); crate::core::editx::normalize(p);
        }
        for t in far { self.editors.close(&t); self.md_forget(&t, cx); }
        self.files.sel.retain(|s| !paths.contains(s));
        self.persist(); cx.notify();
    }

    // ---------------------------------------------------------------- selecting
    /// A click on a row: plain (select it, open a file / open or close a folder), ⌘ (add / remove), ⇧ (a range).
    pub fn files_click(&mut self, path: &str, is_dir: bool, cmd: bool, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cmd = cmd || self.files.multi;
        let f = self.tree_focus.clone(); window.focus(&f, cx);
        self.files.menu = None; self.files.edit = None;
        if cmd { if let Some(i) = self.files.sel.iter().position(|x| x == path) { self.files.sel.remove(i); } else { self.files.sel.push(path.to_string()); } self.files.anchor = Some(path.to_string()); self.redraw(TREE, cx); return }
        if shift {
            let rows = self.project().map(|p| crate::ui::tree::rows(&self.tree, &p.root, &p.expanded)).unwrap_or_default();
            let a = self.files.anchor.clone().unwrap_or_else(|| path.to_string());
            let (i, j) = (rows.iter().position(|r| r.path == a), rows.iter().position(|r| r.path == path));
            if let (Some(i), Some(j)) = (i, j) { let (lo, hi) = if i <= j { (i, j) } else { (j, i) }; self.files.sel = rows[lo..=hi].iter().map(|r| r.path.clone()).collect(); }
            self.redraw(TREE, cx); return
        }
        self.files.sel = vec![path.to_string()]; self.files.anchor = Some(path.to_string());
        if let Some(p) = self.project_mut() { p.sel_dir = is_dir.then(|| path.to_string()); }
        if is_dir { self.toggle_dir(path); self.redraw(TREE, cx); } else {
            self.open_file(path, window, cx);
            // the keyboard stays in the tree (arrows, Enter to rename, ⌘C …); click the editor to type
            let f = self.tree_focus.clone(); window.focus(&f, cx);
        }
    }
    /// Keys in the tree: arrows, Enter (rename), ⌘C / ⌘X / ⌘V / ⌘Z, Escape. Duplicate (⌘D), Delete (⌘⌫) and Rename (⇧F6)
    /// come from the shortcuts (Settings → Shortcuts).
    pub fn files_key(&mut self, e: &gpui_kit::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let m = &e.keystroke.modifiers; let k = e.keystroke.key.as_str();
        if self.files.edit.is_some() { return false }
        let rows = self.project().map(|p| crate::ui::tree::rows(&self.tree, &p.root, &p.expanded)).unwrap_or_default();
        let cur = self.files.sel.last().cloned();
        let at = cur.as_ref().and_then(|c| rows.iter().position(|r| &r.path == c));
        match (m.platform, m.shift, k) {
            (false, _, "down") | (false, _, "up") => { let n = match (at, k) { (None, _) => 0, (Some(i), "down") => (i + 1).min(rows.len().saturating_sub(1)), (Some(i), _) => i.saturating_sub(1) };
                if let Some(r) = rows.get(n) { if m.shift { self.files.sel.push(r.path.clone()); } else { self.files.sel = vec![r.path.clone()]; self.files.anchor = Some(r.path.clone()); } if let Some(p) = self.project_mut() { p.sel_dir = r.is_dir.then(|| r.path.clone()); } } }
            (false, false, "right") | (false, false, "left") => if let Some(r) = at.and_then(|i| rows.get(i)) { if r.is_dir && (r.open != (k == "right")) { self.toggle_dir(&r.path.clone()); } else if k == "left" && !r.is_dir { let pd = parent(&r.path); if rows.iter().any(|x| x.path == pd) { self.files.sel = vec![pd]; } } },
            (false, false, "enter") => if let [one] = self.files.sel.as_slice() { let p = one.clone(); self.files_start_rename(&p, window, cx); },
            (false, false, "escape") => { self.files.sel.clear(); }
            // Quick Look, as in Finder
            (false, false, "space") => if let Some(p) = self.files.sel.last().cloned().filter(|p| !self.is_dir(p)) { self.quick_look(&p, cx); },
            (true, false, "c") => self.files_copy(false, cx),
            (true, false, "x") => self.files_copy(true, cx),
            (true, false, "v") => { let d = self.files_dir_for(&self.files.sel.clone()); self.files_paste(&d, cx); }
            (true, false, "z") => self.files_undo(cx),
            _ => return false,
        }
        self.redraw(TREE, cx);
        true
    }

    // ---------------------------------------------------------------- new, rename, duplicate
    pub fn files_start_new(&mut self, parent_dir: &str, dir: bool, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(if dir { "Folder name" } else { "File name, e.g. utils.ts (folders/ are made too)" }));
        input.update(cx, |s, cx| s.focus(window, cx));
        if parent_dir != self.root() { if let Some(p) = self.project_mut() { p.expanded.insert(parent_dir.to_string(), true); } self.tree.load(parent_dir); }
        self.files.edit = Some(Edit::New { parent: parent_dir.to_string(), dir, input }); self.files.menu = None; self.redraw(TREE, cx);
    }
    pub fn files_start_rename(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = xfer::base(path);
        let input = cx.new(|cx| { let mut s = InputState::new(window, cx); s.set_value(name.clone(), window, cx); s });
        // the name without its extension is selected (as Finder does)
        input.update(cx, |s, cx| { s.focus(window, cx); let end = if self.is_dir(path) { name.len() } else { name.rfind('.').filter(|i| *i > 0).unwrap_or(name.len()) }; s.set_selected_range(0..end, cx); });
        self.files.edit = Some(Edit::Rename { path: path.to_string(), input }); self.files.menu = None; self.redraw(TREE, cx);
    }
    /// Enter in the name box: make the file / folder, or rename.
    pub fn files_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.files.edit.take() else { return };
        let f = self.tree_focus.clone(); window.focus(&f, cx);
        let name = match &edit { Edit::New { input, .. } | Edit::Rename { input, .. } => input.read(cx).value().trim().to_string() };
        if name.is_empty() || name == "." || name == ".." || name.contains('\0') { self.redraw(TREE, cx); return }
        match edit {
            Edit::New { parent: pd, dir, .. } => {
                let path = format!("{pd}/{}", name.trim_start_matches('/'));
                let r = xfer::op(&path, json!({"op": if dir { "new_dir" } else { "new_file" }, "path": path, "template": true}));
                match r {
                    Ok(_) => { let made_in = parent(&path); self.reload_dirs(&[pd.clone(), made_in.clone()]); self.files.sel = vec![path.clone()];
                        if !dir { self.open_file(&path, window, cx); } else if let Some(p) = self.project_mut() { p.expanded.insert(path.clone(), true); } }
                    Err(e) => self.flash(&e, cx),
                }
            }
            Edit::Rename { path, .. } => {
                if name.contains('/') { self.flash("A name cannot have a slash (use Move to… or drag it)", cx); return }
                let to = format!("{}/{name}", parent(&path));
                if to == path { self.redraw(TREE, cx); return }
                self.move_with_helpers(vec![(path.clone(), to.clone())], "Renamed", cx, move |w, cx| {
                    match xfer::op(&path, json!({"op": "rename", "from": path, "to": to})) {
                        Ok(_) => { w.files_moved(&path, &to, cx); w.reload_dirs(&[parent(&path)]); if is_code(&path) || w.is_dir(&to) { w.files.refs = Some((path, to)); } }
                        Err(e) => w.flash(&e, cx),
                    }
                    cx.notify();
                }, |_, _, _| {});
            }
        }
        cx.notify();
    }
    pub fn files_duplicate(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.files_targets().first().cloned() else { return };
        let pd = parent(&p);
        let names: Vec<String> = self.tree.dirs.get(&pd).map(|v| v.iter().map(|e| xfer::base(&e.path)).collect()).unwrap_or_default();
        let name = xfer::free_name(|n| names.iter().any(|x| x == n), &xfer::base(&p));
        self.files_run(vec![(p, Some(name))], pd, false, cx);
    }

    // ---------------------------------------------------------------- copy, cut, paste, drop, move
    pub fn files_copy(&mut self, cut: bool, cx: &mut Context<Self>) {
        let paths = self.files_targets();
        if paths.is_empty() { return }
        let n = paths.len();
        if paths.iter().all(|p| !crate::core::remote::is_remote(p)) {
            let count = crate::core::pasteboard::write_files(&paths, None);
            self.files.clip = Some((paths, cut, count));
            self.flash(&format!("{} {n} item{} (paste here, or in Finder)", if cut { "Cut" } else { "Copied" }, if n == 1 { "" } else { "s" }), cx);
            return
        }
        // the other Mac's files: in Tern at once; for Finder they come to this Mac first
        self.files.clip = Some((paths.clone(), cut, -1));
        self.flash(&format!("{} {n} item{}: bringing them here for Finder…", if cut { "Cut" } else { "Copied" }, if n == 1 { "" } else { "s" }), cx);
        std::thread::spawn(move || {
            let dir = std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(format!(".tern/clipboard/{}", crate::core::store::uid()));
            let _ = std::fs::create_dir_all(&dir);
            let srcs: Vec<(String, Option<String>)> = paths.iter().map(|p| (p.clone(), Some(xfer::base(p)))).collect();
            let r = xfer::download(&srcs, &dir.to_string_lossy(), &|d, t| crate::core::remote::emit_db("files\u{1}progress".into(), Ok(json!({"what": "Bringing files here", "f": d as f64 / t as f64}))))
                .map(|_| { let local: Vec<String> = srcs.iter().map(|(_, n)| dir.join(n.as_ref().unwrap()).to_string_lossy().to_string()).collect(); crate::core::pasteboard::write_files(&local, None) });
            crate::core::remote::emit_db("files\u{1}copied".into(), r.map(|c| json!(c)));
        });
    }
    /// Paste into a folder: Tern's own copy / cut when it is still what the Mac clipboard has, else what Finder copied.
    pub fn files_paste(&mut self, dir: &str, cx: &mut Context<Self>) {
        let now = crate::core::pasteboard::change_count(None);
        let (srcs, mv) = match &self.files.clip {
            Some((paths, cut, count)) if *count == now || *count == -1 => (paths.clone(), *cut),
            _ => (crate::core::pasteboard::read_files(None), false),
        };
        if srcs.is_empty() { self.flash("Nothing to paste: copy files here or in Finder first", cx); return }
        if mv { self.files.clip = None; }
        self.files_place(srcs, dir.to_string(), mv, cx);
    }
    /// Files dropped from Finder or the desktop onto a folder: copied there.
    pub fn files_drop(&mut self, paths: Vec<String>, dir: &str, cx: &mut Context<Self>) {
        // (0.9.1) rows dragged out of the window and back onto the tree: still a move inside the tree
        if crate::ui::dragout::is_own(&paths) { self.files_drag_move(paths, dir, cx); return }
        self.files_place(paths, dir.to_string(), false, cx);
    }
    /// Rows dragged inside the tree onto a folder: moved there.
    pub fn files_drag_move(&mut self, paths: Vec<String>, dir: &str, cx: &mut Context<Self>) {
        let paths: Vec<String> = paths.into_iter().filter(|p| parent(p) != dir && p != dir && !dir.starts_with(&format!("{p}/"))).collect();
        if paths.is_empty() { return }
        self.files_place(paths, dir.to_string(), true, cx);
    }
    /// Put things into a folder: names taken there are asked about first (replace / keep both / skip).
    pub(crate) fn files_place(&mut self, srcs: Vec<String>, dir: String, mv: bool, cx: &mut Context<Self>) {
        let names: Vec<String> = srcs.iter().map(|s| xfer::base(s)).collect();
        // moving within the same folder means nothing; a copy of a file onto itself keeps both
        let taken = match xfer::taken(&dir, &names) { Ok(t) => t, Err(e) => { self.flash(&e, cx); return } };
        let taken: Vec<String> = taken.into_iter().filter(|n| srcs.iter().any(|s| xfer::base(s) == *n && parent(s) != dir)).collect();
        let self_copies = srcs.iter().any(|s| parent(s) == dir);
        if taken.is_empty() && !self_copies { let plan = srcs.iter().map(|s| (s.clone(), Some(xfer::base(s)))).collect(); self.files_run(plan, dir, mv, cx); return }
        if taken.is_empty() && self_copies && !mv { self.files_resolve(srcs, dir, mv, xfer::Clash::KeepBoth, cx); return }
        self.files.ask = Some(Ask::Clash { srcs, dir, mv, taken }); self.redraw(OVER, cx);
    }
    fn files_resolve(&mut self, srcs: Vec<String>, dir: String, mv: bool, how: xfer::Clash, cx: &mut Context<Self>) {
        // Replace: what has those names goes to the Trash first (⌘Z in the tree puts it back)
        if matches!(how, xfer::Clash::Replace) {
            let old: Vec<String> = srcs.iter().filter(|s| parent(s) != dir).map(|s| format!("{dir}/{}", xfer::base(s))).collect();
            let old: Vec<String> = match xfer::taken(&dir, &old.iter().map(|p| xfer::base(p)).collect::<Vec<_>>()) { Ok(t) => old.into_iter().filter(|p| t.contains(&xfer::base(p))).collect(), Err(_) => vec![] };
            if !old.is_empty() {
                match xfer::op(&old[0], json!({"op": "trash", "paths": old})).and_then(|v| serde_json::from_value::<Vec<(String, String)>>(v).map_err(|e| e.to_string())) {
                    Ok(done) => { self.files.undo.push(done); self.files_deleted(&old, cx); }
                    Err(e) => { self.flash(&format!("Could not replace: {e}"), cx); return }
                }
            }
        }
        let existing: Vec<String> = { let mut v: Vec<String> = self.tree.dirs.get(&dir).map(|x| x.iter().map(|e| xfer::base(&e.path)).collect()).unwrap_or_default(); if let Ok(t) = xfer::taken(&dir, &srcs.iter().map(|s| xfer::base(s)).collect::<Vec<_>>()) { v.extend(t); } v };
        let mut used = existing.clone();
        let plan: Vec<(String, Option<String>)> = srcs.iter().map(|s| { let n = xfer::base(s);
            let clash = existing.contains(&n) && !(mv && parent(s) == dir);
            let name = match (clash || parent(s) == dir, how) { (false, _) => Some(n), (true, xfer::Clash::Replace) => Some(n), (true, xfer::Clash::Skip) => None, (true, xfer::Clash::KeepBoth) => Some(xfer::free_name(|x| used.iter().any(|u| u == x), &n)) };
            if let Some(x) = &name { used.push(x.clone()); }
            (s.clone(), name) }).collect();
        self.files_run(plan, dir, mv, cx);
    }
    /// Copy / move on a background thread (with progress), then the tree and the open tabs follow.
    fn files_run(&mut self, plan: Vec<(String, Option<String>)>, dir: String, mv: bool, cx: &mut Context<Self>) {
        if !mv { return self.files_run_now(plan, dir, mv, cx) }
        let moves = plan.iter().filter_map(|(s, n)| Some((s.clone(), format!("{dir}/{}", n.as_ref()?)))).collect();
        self.move_with_helpers(moves, "Moved", cx, move |w, cx| w.files_run_now(plan, dir, true, cx), |_, _, _| {});
    }
    fn files_run_now(&mut self, plan: Vec<(String, Option<String>)>, dir: String, mv: bool, cx: &mut Context<Self>) {
        let n = plan.iter().filter(|p| p.1.is_some()).count();
        if n == 0 { return }
        let what = format!("{} {n} item{}", if mv { "Moving" } else { "Copying" }, if n == 1 { "" } else { "s" });
        self.files.busy = Some((what.clone(), 0.));
        let p2 = plan.clone(); let d2 = dir.clone();
        std::thread::spawn(move || {
            let r = xfer::put(&p2, &d2, mv, &|d, t| crate::core::remote::emit_db("files\u{1}progress".into(), Ok(json!({"what": what, "f": d as f64 / t as f64}))));
            let left = if r.is_ok() && !mv { xfer::left_out(&p2, &d2) } else { 0 };
            crate::core::remote::emit_db("files\u{1}done".into(), r.map(|n| json!({"n": n, "plan": p2, "dir": d2, "mv": mv, "links": left})));
        });
        cx.notify();
    }
    pub fn files_open_mover(&mut self, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.root();
        let dirs: Vec<String> = xfer::op(&root, json!({"op": "dirs", "root": root})).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Move to which folder? Type to filter")); self.kb_keep(window, cx);
        input.update(cx, |s, cx| s.focus(window, cx));
        self.files.mover = Some((paths, input, dirs)); self.files.menu = None; self.redraw(OVER, cx);
    }

    // ---------------------------------------------------------------- delete, undo
    /// To the Trash. One file goes at once (⌘Z puts it back); several, a folder, or code other files mention are asked
    /// about first.
    pub fn files_delete(&mut self, paths: Vec<String>, confirmed: bool, cx: &mut Context<Self>) {
        let root = self.root();
        let paths: Vec<String> = paths.into_iter().filter(|p| *p != root).collect();
        if paths.is_empty() { return }
        if !confirmed {
            let code: Vec<String> = paths.iter().filter(|p| is_code(p) || self.is_dir(p)).cloned().collect();
            let refs: Vec<(String, Vec<String>)> = if code.is_empty() { vec![] } else { xfer::op(&root, json!({"op": "mentions", "root": root, "paths": code})).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default() };
            if paths.len() > 1 || paths.iter().any(|p| self.is_dir(p)) || !refs.is_empty() { self.files.ask = Some(Ask::Delete { paths, refs }); self.files.menu = None; self.redraw(OVER, cx); return }
        }
        match xfer::op(&paths[0], json!({"op": "trash", "paths": paths})).and_then(|v| serde_json::from_value::<Vec<(String, String)>>(v).map_err(|e| e.to_string())) {
            Ok(done) => { let n = done.len(); self.files.undo.push(done); self.files_deleted(&paths, cx); self.reload_dirs(&paths.iter().map(|p| parent(p)).collect::<Vec<_>>()); self.flash_undo(&format!("Moved {n} item{} to the Trash · ⌘Z in the tree puts {} back", if n == 1 { "" } else { "s" }, if n == 1 { "it" } else { "them" }), cx); }
            Err(e) => self.flash(&e, cx),
        }
    }
    /// A message with an Undo button, shown a little longer (time to reach it).
    pub fn flash_undo(&mut self, text: &str, cx: &mut Context<Self>) { self.flash_with_undo(text, crate::ui::shell::Undo::Trash, cx) }
    pub fn flash_with_undo(&mut self, text: &str, undo: crate::ui::shell::Undo, cx: &mut Context<Self>) {
        self.toast = Some(text.to_string().into()); self.toast_undo = Some(undo); self.toast_gen += 1; cx.notify();
        let shown_gen = self.toast_gen;
        cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(6000)).await; let _ = w.update(cx, |w, cx| { if w.toast_gen == shown_gen { w.toast = None; w.toast_undo = None; w.redraw(STATUS.and(OVER), cx); } }); }).detach();
    }
    pub fn files_undo(&mut self, cx: &mut Context<Self>) {
        let Some(items) = self.files.undo.pop() else { self.flash("Nothing to put back", cx); return };
        let any = items[0].0.clone();
        match xfer::op(&any, json!({"op": "untrash", "items": items})) {
            Ok(_) => { self.reload_dirs(&items.iter().map(|x| parent(&x.0)).collect::<Vec<_>>()); self.flash(&format!("Put back {} item{}", items.len(), if items.len() == 1 { "" } else { "s" }), cx); }
            Err(e) => { self.flash(&e, cx); }
        }
    }

    // ---------------------------------------------------------------- answers from the background
    pub fn on_files(&mut self, parts: &[&str], r: Result<serde_json::Value, String>, cx: &mut Context<Self>) {
        // (0.9.1) downloads and drags out of the window: ui/downloads.rs
        if self.on_downloads(parts, &r, cx) { return }
        match (parts, r) {
            (["progress"], Ok(v)) => { self.files.busy = Some((v["what"].as_str().unwrap_or("").to_string(), v["f"].as_f64().unwrap_or(0.) as f32)); }
            (["done"], Ok(v)) => {
                self.files.busy = None;
                let dir = v["dir"].as_str().unwrap_or("").to_string(); let mv = v["mv"].as_bool().unwrap_or(false);
                let plan: Vec<(String, Option<String>)> = serde_json::from_value(v["plan"].clone()).unwrap_or_default();
                let mut dirs = vec![dir.clone()];
                if mv { for (s, n) in &plan { if let Some(n) = n { let to = format!("{dir}/{n}"); self.files_moved(s, &to, cx); dirs.push(parent(s)); if is_code(s) { self.files.refs = Some((s.clone(), to)); } } } }
                self.files.sel = plan.iter().filter_map(|(_, n)| n.as_ref().map(|n| format!("{dir}/{n}"))).collect();
                self.reload_dirs(&dirs);
                let n = v["n"].as_u64().unwrap_or(0);
                let left = xfer::links_said(v["links"].as_u64().unwrap_or(0) as usize);
                self.flash(&format!("{} {n} item{}{}{left}", if mv { "Moved" } else { "Copied" }, if n == 1 { "" } else { "s" }, if left.is_empty() { "" } else { " · " }), cx);
            }
            (["done"], Err(e)) => { self.files.busy = None; self.flash(&e, cx); }
            (["copied"], Ok(c)) => { if let Some(clip) = self.files.clip.as_mut() { clip.2 = c.as_i64().unwrap_or(-1) as isize; } self.files.busy = None; self.flash("Copied (paste here, or in Finder)", cx); }
            (["copied"], Err(e)) => { self.files.busy = None; self.flash(&e, cx); }
            _ => {}
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- Claude
    fn files_ask_claude(&mut self, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.root();
        let refs: Vec<String> = paths.iter().map(|p| format!("@{}", p.strip_prefix(&format!("{root}/")).unwrap_or(p))).collect();
        self.ask_claude(format!("{} — ", refs.join(" ")), window, cx);
    }
    pub(crate) fn files_ai_new(&mut self, dir: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("What should the new file do? Claude picks the name and follows the project's style")); self.kb_keep(window, cx);
        input.update(cx, |s, cx| s.focus(window, cx));
        self.files.ai_new = Some((dir.to_string(), input)); self.files.menu = None; self.redraw(OVER, cx);
    }

    // ---------------------------------------------------------------- what floats over the tree
    pub fn files_overlays(&self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut v = vec![];
        let root = self.root();
        let rel = |p: &str| p.strip_prefix(&format!("{root}/")).map(str::to_string).unwrap_or_else(|| if p == root { "the project".into() } else { p.to_string() });
        if let Some((paths, at)) = self.files.menu.clone() {
            let one = paths.len() == 1; let first = paths.first().cloned().unwrap_or(root.clone());
            let dir = self.files_dir_for(&paths); let remote = crate::core::remote::is_remote(&root); let on_root = paths.is_empty();
            let it = |id: &str, label: &str, key: &str| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().px(px(10.)).min_h(px(28.)).flex().items_center().gap(px(10.)).rounded(px(6.)).text_size(px(13.)).hover(|s| s.bg(t.hover)).child(div().flex_1().min_w_0().child(label.to_string())).child(div().text_size(px(11.5)).text_color(t.fa).child(key.to_string()));
            let sep = || div().h(px(1.)).my(px(3.)).bg(t.bd);
            macro_rules! act { ($id:expr, $label:expr, $key:expr, $f:expr) => { it($id, $label, $key).on_click(cx.listener($f)) } }
            let (d1, d2, d3, p1, p2, p3, p4, p5, p6, p7, f1, f2, f3, f4) = (dir.clone(), dir.clone(), dir.clone(), paths.clone(), paths.clone(), paths.clone(), paths.clone(), paths.clone(), paths.clone(), paths.clone(), first.clone(), first.clone(), first.clone(), first.clone());
            let d4 = dir.clone(); let d5 = dir.clone(); let d6 = dir.clone();
            let key_of = |id: &str| self.keymap.iter().find(|a| a.id == id).and_then(|a| a.keys.first()).map(|k| crate::core::keymap::label(k)).unwrap_or_default();
            let (k_dup, k_del) = (key_of("EditorDuplicate"), key_of("EditorDeleteLine"));
            let mut col = div().id("fm-menu").occlude().w(px(260.)).max_h(popup_max_h()).overflow_y_scroll().p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(act!("fm-newfile", "New File…", "", move |w, _, window, cx| w.files_start_new(&d1, false, window, cx)))
                .child(act!("fm-newdir", "New Folder…", "", move |w, _, window, cx| w.files_start_new(&d2, true, window, cx)))
                // (0.9.1) New ▸ Go File / Rust File / Python File (a Go file starts with its package)
                .children(self.new_file_kinds().into_iter().map(|(id, label, ext)| { let d = dir.clone(); it(id, label, "").on_click(cx.listener(move |w, _, window, cx| w.files_start_new_kind(&d, ext, window, cx))) }))
                .child(it("fm-ainew", "New file with Claude…", "").child(icon("spark", 12., t.clay)).on_click(cx.listener(move |w, _, window, cx| w.files_ai_new(&d3, window, cx))))
                // several files by taps (as ⌘-click): Done in the tree's header ends it
                .child(act!("fm-locate", "Select Opened File", "", move |w, _, _, cx| { w.files.menu = None; w.tree_reveal(true); cx.notify(); }))
                .child(act!("fm-multi", if self.files.multi { "Stop Selecting Several" } else { "Select Several" }, "⌘-click", move |w, _, _, cx| { w.files.multi = !w.files.multi; w.files.menu = None; w.redraw(TREE, cx); }))
                // files from anywhere into this folder (as a drop from Finder or a paste does): the standard file picker
                .child({ let d7 = dir.clone(); act!("fm-addfiles", "Add Files…", "", move |w, _, _, cx| { w.files.menu = None; let d8 = d7.clone();
                    let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: true, directories: true, multiple: true, prompt: Some("Add".into()) });
                    cx.spawn(async move |w, cx| { if let Ok(Ok(Some(paths))) = rx.await { let v: Vec<String> = paths.iter().map(|p| p.to_string_lossy().to_string()).collect(); let _ = w.update(cx, |w, cx| w.files_drop(v, &d8, cx)); } }).detach(); }) });
            if !on_root {
                col = col.child(sep())
                    .when(one, |c| c.child(act!("fm-rename", "Rename…", "↩", move |w, _, window, cx| w.files_start_rename(&f1, window, cx))))
                    .child(act!("fm-dup", "Duplicate", &k_dup, move |w, _, _, cx| { w.files.sel = p1.clone(); w.files.menu = None; w.files_duplicate(cx); }))
                    .child(act!("fm-copy", "Copy", "⌘C", move |w, _, _, cx| { w.files.sel = p2.clone(); w.files.menu = None; w.files_copy(false, cx); }))
                    .child(act!("fm-cut", "Cut", "⌘X", move |w, _, _, cx| { w.files.sel = p3.clone(); w.files.menu = None; w.files_copy(true, cx); }));
            }
            col = col.child(act!("fm-paste", "Paste", "⌘V", move |w, _, _, cx| { w.files.menu = None; w.files_paste(&d4, cx); }));
            if !on_root {
                col = col.child(act!("fm-move", "Move to…", "", move |w, _, window, cx| w.files_open_mover(p4.clone(), window, cx)))
                    .child(it("fm-delete", "Move to Trash", &k_del).text_color(t.red).on_click(cx.listener(move |w, _, _, cx| { w.files.menu = None; w.files_delete(p5.clone(), false, cx); })))
                    .child(sep())
                    .child(act!("fm-path", "Copy Path", "", move |w, _, _, cx| { let s = f2.clone(); let s = crate::core::remote::split(&s).map(|x| x.1.to_string()).unwrap_or(s); cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(s)); w.files.menu = None; w.flash("Path copied", cx); }))
                    .child(act!("fm-relpath", "Copy Relative Path", "", move |w, _, _, cx| { let r = w.root(); let s = f3.strip_prefix(&format!("{r}/")).unwrap_or(&f3).to_string(); cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(s)); w.files.menu = None; w.flash("Relative path copied", cx); }));
            }
            // (0.9.1) another machine's files: to this Mac's downloads folder, or asked where (as a browser's Save As)
            let can = crate::ui::opener::can_bring(&f4);
            if remote && !on_root && can {
                let (q1, q2) = (paths.clone(), paths.clone());
                col = col.child(sep())
                    .child(act!("fm-download", "Download Here", "", move |w, _, _, cx| w.download_here(q1.clone(), cx)))
                    .child(act!("fm-downloadto", "Download to…", "", move |w, _, _, cx| w.download_to(q2.clone(), cx)));
            }
            // (0.14.0) a SQLite file opens as a database (a .db dropped or opened)
            if one && !on_root && crate::ui::dbkinds::db_file_engine(&f4).is_some() { let f9 = f4.clone(); col = col.child(act!("fm-opendb", "Open in Databases", "", move |w, _, window, cx| { w.files.menu = None; w.db_open_file(&f9, window, cx); })); }
            // (0.18.0) a page in Tern or the browser; any file in the app this device opens it with
            if one && !on_root && can && !self.is_dir(&f4) {
                let (g1, g2, g3) = (f4.clone(), f4.clone(), f4.clone());
                if crate::ui::opener::is_page(&f4) {
                    col = col.child(act!("fm-page-tern", "Open in Tern", "", move |w, _, _, cx| { w.files.menu = None; w.open_page(&g1, true, cx); cx.notify(); }))
                        .child(act!("fm-page-browser", "Open in Browser", "", move |w, _, _, cx| { w.files.menu = None; w.open_page(&g2, false, cx); cx.notify(); }));
                }
                col = col.child(act!("fm-app", "Open with Default App", "", move |w, _, _, cx| { w.files.menu = None; w.open_with_app(&g3, cx); w.redraw(OVER, cx); }));
            }
            col = col.when(!remote, |c| c.child(act!("fm-reveal", "Reveal in Finder", "", move |w, _, _, cx| { let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(&f4).status(); w.files.menu = None; w.redraw(OVER, cx); })))
                .child(act!("fm-term", "Open Terminal Here", "", move |w, _, _, cx| { w.files.menu = None; w.open_term_at(&d5, cx); }))
                .child(act!("fm-find", "Find in This Folder…", "", move |w, _, window, cx| { w.files.menu = None; w.open_overlay("text", window, cx); if let Some(o) = w.overlay.as_mut() { o.scope = Some(d6.clone()); } }))
                // (0.9.1) read it again from disk (on empty space: the whole project, as ⌥⌘Y)
                .child({ let rp: Vec<String> = if on_root { vec![String::new()] } else { paths.clone() }; let k = if on_root { key_of("Synchronize") } else { String::new() }; act!("fm-reload", "Reload from Disk", &k, move |w, _, window, cx| for p in &rp { w.files_reload(p, window, cx); }) })
                .child(sep())
                .child(it("fm-ask", if on_root { "Ask Claude about the project" } else if one { "Ask Claude about this" } else { "Ask Claude about these" }, "").child(icon("spark", 12., t.clay)).on_click(cx.listener(move |w, _, window, cx| { w.files.menu = None; let p = if p6.is_empty() { vec![w.root()] } else { p6.clone() }; w.files_ask_claude(p, window, cx); })));
            let _ = p7;
            v.push(popup_at(at, col));
        }
        let card = |w: f32, danger: bool| div().w(px(w)).max_w(gpui_kit::relative(0.9)).p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(if danger { t.red } else { t.bd2 }).shadow_lg().flex().flex_col().gap(px(10.));
        let scrim = || div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center();
        let btn = |id: &str, label: &str, strong: bool, color: gpui_kit::Hsla| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).text_size(px(13.)).when(strong, |d| d.bg(color).text_color(gpui_kit::white()).font_weight(FontWeight::SEMIBOLD)).when(!strong, |d| d.bg(t.chip).hover(|s| s.bg(t.hover))).child(label.to_string());
        match &self.files.ask {
            Some(Ask::Clash { srcs, dir, mv, taken }) => {
                let (s1, s2, s3, d1, d2, d3, m) = (srcs.clone(), srcs.clone(), srcs.clone(), dir.clone(), dir.clone(), dir.clone(), *mv);
                v.push(scrim().child(card(460., false)
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(format!("{} name{} already in {}", taken.len(), if taken.len() == 1 { " is" } else { "s are" }, rel(dir))))
                    .child(div().text_size(px(12.5)).font_family(crate::theme::MONO).text_color(t.mu).child(taken.iter().take(6).cloned().collect::<Vec<_>>().join(", ")))
                    .child(div().flex().justify_end().gap(px(8.))
                        .child(btn("fq-cancel", "Cancel", false, t.chip).on_click(cx.listener(|w, _, _, cx| { w.files.ask = None; w.redraw(OVER, cx); })))
                        .child(btn("fq-skip", "Skip those", false, t.chip).on_click(cx.listener(move |w, _, _, cx| { w.files.ask = None; w.files_resolve(s1.clone(), d1.clone(), m, xfer::Clash::Skip, cx); })))
                        .child(btn("fq-both", "Keep both", false, t.chip).on_click(cx.listener(move |w, _, _, cx| { w.files.ask = None; w.files_resolve(s2.clone(), d2.clone(), m, xfer::Clash::KeepBoth, cx); })))
                        .child(btn("fq-replace", "Replace", true, t.red).on_click(cx.listener(move |w, _, _, cx| { w.files.ask = None; w.files_resolve(s3.clone(), d3.clone(), m, xfer::Clash::Replace, cx); })))))
                    .into_any_element());
            }
            Some(Ask::Delete { paths, refs }) => {
                let (p1, p2) = (paths.clone(), paths.clone());
                let names: Vec<String> = paths.iter().map(|p| rel(p)).collect();
                let used: Vec<String> = refs.iter().map(|(p, f)| format!("{} is mentioned in {} file{}: {}{}", xfer::base(p), f.len(), if f.len() == 1 { "" } else { "s" }, f.iter().take(3).cloned().collect::<Vec<_>>().join(", "), if f.len() > 3 { ", …" } else { "" })).collect();
                v.push(scrim().child(card(500., !refs.is_empty())
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(format!("Move {} item{} to the Trash?", paths.len(), if paths.len() == 1 { "" } else { "s" })))
                    .child(div().text_size(px(12.5)).text_color(t.mu).child(names.iter().take(6).cloned().collect::<Vec<_>>().join(", ") + if names.len() > 6 { ", …" } else { "" }))
                    .children(used.into_iter().map(|u| div().text_size(px(12.5)).text_color(t.amber).child(u)))
                    .child(div().text_size(px(12.)).text_color(t.fa).child("⌘Z in the tree, or Finder's Put Back, brings them back."))
                    .child(div().flex().flex_wrap().justify_end().gap(px(8.))
                        .child(btn("fd-cancel", "Cancel", false, t.chip).on_click(cx.listener(|w, _, _, cx| { w.files.ask = None; w.redraw(OVER, cx); })))
                        .when(!refs.is_empty(), |d| d.child(btn("fd-claude", "Ask Claude to clean up first", false, t.chip).on_click(cx.listener(move |w, _, window, cx| { w.files.ask = None; let r = w.root(); let list = p1.iter().map(|p| format!("`{}`", p.strip_prefix(&format!("{r}/")).unwrap_or(p))).collect::<Vec<_>>().join(", "); w.ask_claude(format!("I want to delete {list}. Other files still use it: update or remove those uses so nothing breaks, then delete it."), window, cx); }))))
                        .child(btn("fd-yes", "Move to Trash", true, t.red).on_click(cx.listener(move |w, _, _, cx| { w.files.ask = None; w.files_delete(p2.clone(), true, cx); })))))
                    .into_any_element());
            }
            None => {}
        }
        if let Some((paths, input, dirs)) = self.files.mover.clone() {
            let q = input.read(cx).value().to_lowercase();
            let list: Vec<(String, String)> = dirs.iter().map(|d| (d.clone(), rel(d))).filter(|(_, r)| q.is_empty() || r.to_lowercase().contains(&q)).collect();
            let (tt, p0) = (*t, paths.clone());
            let list = long_rows("fmv-list", list, 28., move |_, i, (d, r), _, cx| { let (t, p, d2) = (&tt, p0.clone(), d.clone());
                div().w_full().id(SharedString::from(format!("fmv-{i}"))).relative().child(probe(format!("fmv-{i}"))).cursor_pointer().px(px(8.)).min_h(px(28.)).flex().items_center().gap(px(8.)).rounded(px(6.)).text_size(px(13.)).hover(|s| s.bg(t.hover)).child(icon("folder", 13., t.mu)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.clone()))
                    .on_click(cx.listener(move |w, _, _, cx| { w.files.mover = None; w.files_drag_move(p.clone(), &d2, cx); })).into_any_element() }, window, cx).w_full();
            v.push(scrim().child(card(520., false).child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(format!("Move {} item{} to…", paths.len(), if paths.len() == 1 { "" } else { "s" })))
                .child(Input::new(&input).small())
                .child(div().w_full().max_h(px(320.)).flex().flex_col().child(list))
                .child(div().flex().justify_end().child(btn("fmv-cancel", "Cancel", false, t.chip).on_click(cx.listener(|w, _, _, cx| { w.files.mover = None; w.redraw(OVER, cx); })))))
                .into_any_element());
        }
        if let Some((dir, input)) = self.files.ai_new.clone() {
            let d2 = dir.clone();
            v.push(scrim().child(card(540., false).child(div().flex().items_center().gap(px(8.)).child(icon("spark", 14., t.clay)).child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(format!("New file in {} with Claude", rel(&dir)))))
                .child(div().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, window, cx| { if e.keystroke.key == "enter" { let what = w.files.ai_new.as_ref().map(|x| x.1.read(cx).value().to_string()).unwrap_or_default(); if what.trim().is_empty() { return } w.files.ai_new = None; let r = w.root(); let where_ = d2.strip_prefix(&format!("{r}/")).map(|s| format!("`{s}/`")).unwrap_or("the project's root".into()); w.ask_claude(format!("Create a new file in {where_}: {what}. Pick a fitting name, follow this project's existing style and conventions (look at nearby files first), and wire it in where needed."), window, cx); } else if e.keystroke.key == "escape" { w.files.ai_new = None; w.redraw(OVER, cx); } })).child(Input::new(&input)))
                .child(div().flex().justify_end().child(btn("fai-cancel", "Cancel", false, t.chip).on_click(cx.listener(|w, _, _, cx| { w.files.ai_new = None; w.redraw(OVER, cx); })))))
                .into_any_element());
        }
        v
    }
    /// Under the tree: a copy running, or "update references with Claude" after a rename / move of code.
    /// (0.15.0) Quiet lines under the tree about git's status: past Settings' "Git status limit" (said once, ✕ hides it
    /// for the project), and a dependency folder git sees as new (".venv" in no .gitignore): "Add to .gitignore?" asked
    /// once (Add / Not now, kept with the project). Neither is needed: Tern is light either way (core/gitstat.rs).
    pub fn git_note(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.project()?;
        let root = p.root.trim_end_matches('/').to_string();
        let line = || div().flex_none().px(px(10.)).py(px(6.)).border_t_1().border_color(t.bd).flex().flex_wrap().items_center().gap(px(6.)).text_size(px(12.)).text_color(t.mu);
        let btn = |id: &str, label: &str| div().id(SharedString::from(id.to_string())).relative().child(probe(id)).flex_none().cursor_pointer().h(px(22.)).px(px(8.)).flex().items_center().rounded(px(6.)).bg(t.chip).text_color(t.tx).child(label.to_string());
        if p.git.capped() && !self.files.git_cap_hidden.contains(&root) {
            let r2 = root.clone();
            return Some(line().child(div().id("git-cap").relative().child(probe("git-cap")).flex_1().min_w_0().child(format!("{} of {} changes shown", fmt_n(p.git.len()), fmt_n(p.git.total))))
                .child(div().id("git-cap-x").relative().child(probe("git-cap-x")).flex_none().cursor_pointer().p(px(4.)).child(icon("x", 11., t.fa))
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Settings → Editor → Git status limit").build(window, cx))
                    .on_click(cx.listener(move |w, _, _, cx| { w.files.git_cap_hidden.insert(r2.clone()); w.redraw(TREE, cx); }))).into_any_element())
        }
        if crate::core::remote::is_remote(&root) { return None }
        let pre = format!("{root}/");
        let rel = p.git.new_dirs().filter_map(|d| d.strip_prefix(&pre)).find(|r| r.rsplit('/').next().is_some_and(crate::core::gitstat::is_dep_dir) && !p.gitignore_asked.iter().any(|a| a == r))?.to_string();
        let (r1, r2, root1) = (rel.clone(), rel.clone(), root.clone());
        Some(line().child(div().flex_1().min_w_0().child(format!("Add {rel} to .gitignore?")))
            .child(btn("gi-add", "Add").on_click(cx.listener(move |w, _, _, cx| {
                match crate::core::gitstat::add_to_gitignore(&root1, &r1) { Ok(()) => { w.flash(&format!("{r1} added to .gitignore"), cx); } Err(e) => w.flash(&format!("Could not change .gitignore: {e}"), cx) }
                if let Some(p) = w.project_mut() { p.gitignore_asked.push(r1.clone()); }
                w.persist(); w.refresh_git(); w.redraw(TREE, cx); })))
            .child(btn("gi-no", "Not now").on_click(cx.listener(move |w, _, _, cx| { if let Some(p) = w.project_mut() { p.gitignore_asked.push(r2.clone()); } w.persist(); w.redraw(TREE, cx); })))
            .into_any_element())
    }
    pub fn files_footer(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some((what, f)) = self.files.busy.clone() {
            return Some(div().flex_none().px(px(12.)).py(px(8.)).border_t_1().border_color(t.bd).flex().flex_col().gap(px(5.)).text_size(px(12.)).text_color(t.mu)
                .child(div().flex().items_center().gap(px(6.)).child(spin(11., t.clay)).child(format!("{what}… {}%", (f * 100.) as u32)))
                .child(div().h(px(4.)).rounded(px(2.)).bg(t.bd).child(div().h_full().w(gpui_kit::relative(f.clamp(0.02, 1.))).rounded(px(2.)).bg(t.clay))).into_any_element())
        }
        let (from, to) = self.files.refs.clone()?;
        let (f2, t2) = (from.clone(), to.clone());
        Some(div().flex_none().px(px(10.)).py(px(8.)).border_t_1().border_color(t.bd).flex().items_center().gap(px(6.)).text_size(px(12.))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.mu).child(format!("{} → {}", xfer::base(&from), xfer::base(&to))))
            .child(div().id("fr-claude").relative().child(probe("fr-claude")).flex_none().cursor_pointer().h(px(24.)).px(px(8.)).flex().items_center().gap(px(5.)).rounded(px(6.)).bg(t.clay).text_color(t.on_clay).font_weight(FontWeight::SEMIBOLD).child(icon("spark", 11., t.on_clay)).child("Update references")
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Ask Claude to update every import and reference to the new name or place").build(window, cx))
                .on_click(cx.listener(move |w, _, window, cx| { w.files.refs = None; let r = w.root(); let rel = |p: &str| p.strip_prefix(&format!("{r}/")).unwrap_or(p).to_string(); w.ask_claude(format!("I renamed / moved `{}` to `{}`. Find and update every import, path and reference to it in this project (code, configs, docs), then check it still builds.", rel(&f2), rel(&t2)), window, cx); })))
            .child(div().id("fr-x").relative().child(probe("fr-x")).flex_none().cursor_pointer().child(icon("x", 11., t.fa)).on_click(cx.listener(|w, _, _, cx| { w.files.refs = None; w.redraw(TREE, cx); })))
            .into_any_element())
    }
}

impl Workspace {
    /// The tree's rows, with the row for a name being typed for a new file / folder.
/// (0.9.3) Bring the tree to the open file: open its folders, scroll to its row (it shows as the active one). With
    /// `force` (Select Opened File) even when it was shown before or the setting is off; else only when it changed.
    pub fn tree_reveal(&mut self, force: bool) {
        if !force { self.tree_show_step(); }
        if !force && !self.saved.settings.tree_follow { return }
        let Some(p) = self.project() else { return };
        let (root, Some(a)) = (p.root.trim_end_matches('/').to_string(), p.active.clone()) else { return };
        if !force && self.tree.revealed.as_ref() == Some(&a) { return }
        if !a.starts_with(&format!("{root}/")) { self.tree.revealed = Some(a); return }
        // its folders, outermost first: opened (and read once)
        let mut dirs = vec![]; let mut d = a.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
        while d.len() > root.len() { dirs.push(d.clone()); d = d.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default(); }
        dirs.reverse();
        let ask = force || self.tree.reveal_for.as_ref() != Some(&a);
        let mut changed = false;
        if let Some(p) = self.project_mut() { for d in &dirs { if !p.expanded.get(d).copied().unwrap_or(false) { p.expanded.insert(d.clone(), true); changed = true; } } }
        if ask { self.tree.reveal_for = Some(a.clone()); for d in &dirs { if force || !self.tree.dirs.contains_key(d) { self.tree.load(d); } } }
        if changed { self.persist(); }
        // the row is there (a folder of another machine: when its list comes): scrolled to
        if let Some(i) = self.files_rows().iter().position(|r| r.path == a) { self.tree.scroll.scroll_to_item(i, gpui_kit::ScrollStrategy::Center); self.tree.revealed = Some(a); }
    }
    pub fn files_rows(&self) -> Vec<crate::ui::tree::RowInfo> {
        let Some(p) = self.project() else { return vec![] };
        let mut rows = crate::ui::tree::rows(&self.tree, &p.root, &p.expanded);
        if let Some(Edit::New { parent: pd, dir, .. }) = &self.files.edit {
            let (at, depth) = match rows.iter().position(|r| &r.path == pd) { Some(i) => (i + 1, rows[i].depth + 1), None => (0, 0) };
            rows.insert(at.min(rows.len()), crate::ui::tree::RowInfo { path: NEW_ROW.into(), is_dir: *dir, name: String::new(), depth, open: false });
        }
        rows
    }
    /// One row: selection, clicks (⌘ / ⇧), right click, dragging to move, drops, the name box when typing a name.
    pub fn files_row(&mut self, t: &Theme, r: &crate::ui::tree::RowInfo, active: bool, git: &crate::core::gitstat::GitMap, touched: bool, cx: &mut Context<Self>) -> AnyElement {
        let editing = match &self.files.edit { Some(Edit::New { input, .. }) if r.path == NEW_ROW => Some(input.clone()), Some(Edit::Rename { path, input }) if *path == r.path => Some(input.clone()), _ => None };
        if let Some(input) = editing {
            let ic = if r.is_dir { icon("folder", 16., t.mu).into_any_element() } else { crate::ui::tree::file_badge(if r.path == NEW_ROW { "new.txt" } else { &r.path }, 22.) };
            return div().id(SharedString::from(format!("t:edit:{}", r.path))).h(px(30.)).w_full().flex().items_center().gap(px(7.)).pr(px(16.)).pl(px(16. + r.depth as f32 * 16. + 20.))
                .child(ic)
                .child(div().flex_1().on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, window, cx| { if e.keystroke.key == "enter" { cx.stop_propagation(); w.files_commit(window, cx); } else if e.keystroke.key == "escape" { cx.stop_propagation(); w.files.edit = None; let f = w.tree_focus.clone(); window.focus(&f, cx); w.redraw(TREE, cx); } })).child(Input::new(&input).xsmall()))
                // ✓ keeps the name, ✕ throws it away (Enter and Esc as well): by a tap too
                .child(div().id("t:ok").relative().child(probe("t:ok")).cursor_pointer().px(px(6.)).h(px(22.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_color(t.green).child("✓").on_click(cx.listener(|w, _, window, cx| w.files_commit(window, cx))))
                .child(div().id("t:no").relative().child(probe("t:no")).cursor_pointer().px(px(6.)).h(px(22.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_color(t.mu).child("✕").on_click(cx.listener(|w, _, window, cx| { w.files.edit = None; let f = w.tree_focus.clone(); window.focus(&f, cx); w.redraw(TREE, cx); })))
                .into_any_element()
        }
        let sel = self.files.sel.contains(&r.path);
        let (path, is_dir) = (r.path.clone(), r.is_dir);
        let (p1, p2, p3) = (path.clone(), path.clone(), path.clone());
        // where things dropped on this row go: the folder, or the file's folder
        let target = if is_dir { path.clone() } else { parent(&path) };
        let (t1, t2) = (target.clone(), target.clone());
        let dragging: Vec<String> = if sel { self.files.sel.clone() } else { vec![path.clone()] };
        // (0.9.1) past the window's edge the drag becomes a macOS one (to Finder, the Desktop…): which are folders
        let out: Vec<(String, bool)> = dragging.iter().map(|p| (p.clone(), if *p == path { is_dir } else { self.is_dir(p) })).collect();
        let tt = *t;
        // a full-width row (its highlight too), inset from the panel's edges
        let row = crate::ui::tree::row(t, r, active, sel, git, touched)
            .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| { let m = e.modifiers(); w.files_click(&p1, is_dir, m.platform, m.shift, window, cx); }))
            .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); if !w.files.sel.contains(&p2) { w.files.sel = vec![p2.clone()]; } w.files.menu = Some((w.files.sel.clone(), e.position)); w.redraw(TREE, cx); }))
            .on_drag(crate::ui::chat::TabDrag { kind: "tree", id: dragging.join("\n"), title: if dragging.len() == 1 { xfer::base(&p3) } else { format!("{} items", dragging.len()) }, piece: None, bar: String::new() }, move |d, _, _, cx| cx.new(|_| crate::ui::chat::DragGhost { title: d.title.clone(), t: tt }))
            .external_drag_payload(move |_: &crate::ui::chat::TabDrag, window, cx| { crate::ui::dragout::start(out.clone(), window, cx); None })
            .drag_over::<crate::ui::chat::TabDrag>(move |st, d, _, _| if d.kind == "tree" && is_dir { st.bg(tt.blue.opacity(0.18)) } else { st })
            .drag_over::<gpui_kit::ExternalPaths>(move |st, _, _, _| if is_dir { st.bg(tt.blue.opacity(0.18)) } else { st })
            .on_drop(cx.listener(move |w, d: &crate::ui::chat::TabDrag, _, cx| { if d.kind == "tree" { cx.stop_propagation(); w.files_drag_move(d.id.split('\n').map(str::to_string).collect(), &t1, cx); } }))
            .on_drop(cx.listener(move |w, p: &gpui_kit::ExternalPaths, _, cx| { cx.stop_propagation(); let v: Vec<String> = p.paths().iter().map(|x| x.to_string_lossy().to_string()).collect(); w.files_drop(v, &t2, cx); }));
        // the selected row's ⋯: the same menu as a right-click (New, Rename, Duplicate, Copy, Move, Trash, Copy Path…), by a tap
        let p4 = path.clone();
        div().w_full().px(px(6.)).relative().child(probe(format!("trow:{path}"))).child(row)
            .when(sel, |d| d.child(div().absolute().right(px(12.)).top(px(4.)).child(div().id(SharedString::from(format!("t:more:{path}"))).relative().child(probe(format!("t:more:{path}"))).cursor_pointer().px(px(6.)).h(px(22.)).flex().items_center().rounded(px(5.)).bg(tt.chip).text_color(tt.mu).child("⋯")
                .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); if !w.files.sel.contains(&p4) { w.files.sel = vec![p4.clone()]; } w.files.menu = Some((w.files.sel.clone(), e.position())); w.redraw(TREE, cx); })))))
            .into_any_element()
    }
}
