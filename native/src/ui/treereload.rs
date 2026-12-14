//! The tree's "Reload from Disk" (0.9.1; JetBrains' name, VS Code's "Refresh Explorer"): on a folder it reads that
//! folder and every folder shown below it again (files made or removed outside Tern show, gone ones leave), open files
//! in it without unsaved edits take what is on disk, pictures and cards follow, and search's file list is read again.
//! On the project (right-click on empty space) it is Reload All from Disk (⌥⌘Y). On a file: that file. In a project on
//! another machine that machine lists and reads again; this window only shows the answer.
use crate::ui::shell::Workspace;
use gpui_kit::{Context, Window};

impl Workspace {
    pub fn files_reload(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.files.menu = None;
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        if path.is_empty() || path == root {
            self.fs_resync(cx);
            if !crate::core::remote::is_remote(&root) { crate::core::findex::changed(&root, &[root.clone()], true); }
            self.flash("Reloaded from disk", cx);
            return
        }
        let pre = format!("{}/", path.trim_end_matches('/'));
        let is_dir = self.tree.dirs.contains_key(path) || self.tree.dirs.values().flatten().any(|e| e.path == path && e.is_dir);
        // the folder and every folder shown under it (a file: its own folder, for its row)
        let mut dirs: Vec<String> = if is_dir { self.tree.dirs.keys().filter(|d| *d == path || d.starts_with(&pre)).cloned().collect() } else { vec![] };
        if is_dir && !dirs.iter().any(|d| d == path) { dirs.push(path.to_string()); }
        if !is_dir { dirs.push(path.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or(root.clone())); }
        for d in &dirs { self.tree.load(d); }
        // open files in it: this Mac's are read again now; another machine's are asked for (unless edited here)
        self.editors.reload_clean_in(Some(path), window, cx);
        for p in self.editors.docs.keys().filter(|p| crate::core::remote::is_remote(p) && (*p == path || p.starts_with(&pre))).cloned().collect::<Vec<_>>() {
            if !self.editors.is_dirty(&p, cx) { crate::core::remote::read_async(&p); }
        }
        for p in self.editors.views.keys().filter(|p| *p == path || p.starts_with(&pre)).cloned().collect::<Vec<_>>() { self.view_changed(&p, cx); }
        // search's list of files (the watcher's rescan); another machine keeps its own
        if !crate::core::remote::is_remote(&root) { crate::core::findex::changed(&root, &[path.to_string()], true); }
        self.refresh_git();
        let rel = path.strip_prefix(&format!("{root}/")).unwrap_or(path).to_string();
        self.flash(&format!("Reloaded {rel}"), cx);
    }
}
