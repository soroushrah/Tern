//! Download to This Mac and Download to… (0.9.1): files and folders of another machine (a Mac, a Tern Server, a
//! codespace) brought to this Mac the way browsers do it. "Download to This Mac" puts them in the folder of Settings →
//! Files ("Downloads go to", the Downloads folder unless changed), or asks each time when "Ask where to save each
//! download" is on; a name taken there is never replaced ("name (2).ext", as Safari). "Download to…" always asks: a
//! save panel for one file, a folder picker for several or a folder. Progress shows under the tree; when they are
//! there a message says where, with Show in Finder and Open. The other machine sends the files (core/xfer.rs); the
//! names and folders are core/downloads.rs.
use crate::core::downloads;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context};
use crate::ui::kit::px;
use serde_json::json;

impl Workspace {
    /// What a download is about: the selected rows or the open file, those of another machine.
    pub fn download_targets(&self) -> Vec<String> { self.files_targets().into_iter().filter(|p| crate::core::remote::is_remote(p)).collect() }
    fn dl_is_dir(&self, p: &str) -> bool { self.tree.dirs.values().flatten().any(|e| e.path == p && e.is_dir) || self.project().is_some_and(|x| x.root == p) }
    /// The folder downloads go to now.
    pub fn download_dir(&self) -> String { downloads::dir_for(&self.saved.settings.download_dir) }

    /// Download to This Mac: into the downloads folder (or asked, when Settings says so); never over a file there.
    pub fn download_here(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.files.menu = None; self.redraw(crate::ui::parts::OVER, cx);
        if paths.is_empty() { self.flash("Nothing to download: these files are here already", cx); return }
        if self.saved.settings.download_ask { self.download_to(paths, cx); return }
        let dir = self.download_dir();
        let plan = downloads::plan(&paths, &dir);
        self.download_run(plan, dir, false, cx);
    }
    /// Download to…: where, asked each time (a name for one file; a folder for several or a folder).
    pub fn download_to(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.files.menu = None; self.redraw(crate::ui::parts::OVER, cx);
        if paths.is_empty() { self.flash("Nothing to download: these files are here already", cx); return }
        let start = std::path::PathBuf::from(self.download_dir());
        if paths.len() == 1 && !self.dl_is_dir(&paths[0]) {
            let src = paths[0].clone();
            let rx = cx.prompt_for_new_path(&start, Some(&crate::core::xfer::base(&src)));
            cx.spawn(async move |w, cx| {
                // the save panel asked before replacing a file there: its answer stands
                if let Ok(Ok(Some(p))) = rx.await {
                    let (dir, name) = (p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default(), p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                    if !dir.is_empty() && !name.is_empty() { let _ = w.update(cx, |w, cx| w.download_run(vec![(src, Some(name))], dir, true, cx)); }
                }
            }).detach();
            return
        }
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Download Here".into()) });
        cx.spawn(async move |w, cx| {
            if let Ok(Ok(Some(dirs))) = rx.await { if let Some(d) = dirs.first() {
                let dir = d.to_string_lossy().to_string();
                let _ = w.update(cx, |w, cx| { let plan = downloads::plan(&paths, &dir); w.download_run(plan, dir, false, cx); });
            } }
        }).detach();
    }
    /// The files come on a thread, with progress under the tree. Each name is taken there when its download starts (a
    /// file that appeared meanwhile is never replaced: the next free name); `replace`: the save panel asked the user
    /// to replace the file there and they said yes.
    /// (0.18.0) "Open with Default App" of a file on another machine: into the downloads folder, then opened.
    pub fn download_and_open(&mut self, path: &str, cx: &mut Context<Self>) { let dir = self.download_dir(); let plan = downloads::plan(&[path.to_string()], &dir); self.download_go(plan, dir, false, true, cx); }
    fn download_run(&mut self, plan: Vec<(String, Option<String>)>, dir: String, replace: bool, cx: &mut Context<Self>) { self.download_go(plan, dir, replace, false, cx) }
    fn download_go(&mut self, plan: Vec<(String, Option<String>)>, dir: String, replace: bool, open: bool, cx: &mut Context<Self>) {
        let n = plan.len();
        if n == 0 { return }
        let what = if n == 1 { format!("Downloading {}", crate::core::xfer::base(&plan[0].0)) } else { format!("Downloading {n} items") };
        self.files.busy = Some((what.clone(), 0.));
        std::thread::spawn(move || {
            let r = downloads::fetch_as(&plan, &dir, replace, &|d, t| crate::core::remote::emit_db("files\u{1}progress".into(), Ok(json!({"what": what, "f": d as f64 / t.max(1) as f64}))));
            crate::core::remote::emit_db("files\u{1}downloaded".into(), r.map(|paths| json!({"paths": paths, "dir": dir, "open": open})));
        });
        cx.notify();
    }
    /// What downloads and drags out of the window answer (from ui/files.rs's `on_files`); false: not theirs.
    pub fn on_downloads(&mut self, parts: &[&str], r: &Result<serde_json::Value, String>, cx: &mut Context<Self>) -> bool {
        match (parts, r) {
            (["downloaded"], Ok(v)) => {
                self.files.busy = None;
                let paths: Vec<String> = serde_json::from_value(v["paths"].clone()).unwrap_or_default();
                let dir = v["dir"].as_str().unwrap_or("").to_string();
                let Some(first) = paths.first().cloned() else { return true };
                if v["open"] == true { self.open_default_app(&first, cx); }
                let text = if paths.len() == 1 { format!("Downloaded to {}: {}", downloads::shown(&dir), crate::core::xfer::base(&first)) } else { format!("Downloaded {} items to {}", paths.len(), downloads::shown(&dir)) };
                self.flash_with_undo(&text, crate::ui::shell::Undo::Downloaded(first), cx);
            }
            (["downloaded"], Err(e)) => { self.files.busy = None; self.flash(e, cx); }
            // Finder moved this Mac's files (a drag out with ⌘): the tree and the tabs let go of them
            (["dragged"], Ok(v)) => {
                let paths: Vec<String> = serde_json::from_value(v["paths"].clone()).unwrap_or_default();
                if v["mv"].as_bool().unwrap_or(false) && !paths.is_empty() {
                    let dirs: Vec<String> = paths.iter().map(|p| p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default()).collect();
                    self.files_gone(&paths, cx); self.reload_dirs(&dirs);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
    /// The message's buttons after a download: Show in Finder, Open.
    pub fn download_toast_buttons(&self, t: &Theme, path: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let b = |id: &'static str, label: &'static str| div().id(id).relative().child(probe(id)).cursor_pointer().px(px(8.)).h(px(20.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_size(px(12.)).child(label);
        let (p1, p2) = (path.to_string(), path.to_string());
        vec![
            b("toast-reveal", "Show in Finder").on_click(cx.listener(move |w, _, _, cx| { w.reveal_in_finder(&p1); w.toast = None; w.toast_undo = None; cx.notify(); })).into_any_element(),
            b("toast-open", "Open").on_click(cx.listener(move |w, _, _, cx| { w.open_default_app(&p2, cx); w.toast = None; w.toast_undo = None; cx.notify(); })).into_any_element(),
        ]
    }
    /// Settings → Files "Downloads go to": the folder, Change… (the macOS folder picker) and, once changed, Downloads.
    pub fn download_dir_ctl(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let dir = self.download_dir();
        let chip = |id: &'static str, label: &'static str| div().id(id).relative().child(probe(id)).cursor_pointer().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_size(px(13.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label);
        div().flex().flex_wrap().items_center().gap(px(8.))
            .child(div().id("dl-dir").relative().child(probe("dl-dir")).max_w(px(300.)).flex().items_center().gap(px(6.)).text_size(px(13.)).child(icon("folder", 14., t.mu))
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(downloads::shown(&dir))))
            .child(chip("dl-change", "Change…").on_click(cx.listener(|_, _, _, cx| {
                let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose".into()) });
                cx.spawn(async move |w, cx| { if let Ok(Ok(Some(d))) = rx.await { if let Some(d) = d.first() { let d = d.to_string_lossy().to_string(); let _ = w.update(cx, |w, cx| { w.saved.settings.download_dir = if d == downloads::default_dir() { String::new() } else { d }; w.persist(); cx.notify(); }); } } }).detach();
            })))
            .when(!self.saved.settings.download_dir.is_empty(), |d| d.child(chip("dl-reset", "Use Downloads").on_click(cx.listener(|w, _, _, cx| { w.saved.settings.download_dir.clear(); w.persist(); cx.notify(); }))))
            .into_any_element()
    }
}
