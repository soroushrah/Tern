//! The project tree (FileTree.tsx): folders first, file badges, git colours and codes, Claude's edits, expand on click.
use crate::core::fsx::{self, Entry};
use crate::theme::Theme;
use crate::ui::kit::*;
use gpui_kit::prelude::*;
use gpui_kit::{div, rgb, AnyElement, FontWeight, Hsla, SharedString};
use crate::ui::kit::px;
use std::collections::HashMap;

pub fn git_color(t: &Theme, code: &str) -> Hsla { match code { "M" => t.amber, "A" | "?" => t.green, "D" => t.red, "R" => t.blue, _ => t.tree_tx } }

/// The badge in front of a file name (.badge): its label on a 15%-tinted pill in the kind's colour.
pub fn file_badge(path: &str, w: f32) -> AnyElement {
    // Tern's own colours for the languages it knew first; every other known kind by its kind's colour
    let (l, c) = match (fsx::kind_of(path), crate::core::filetypes::of(path)) {
        (k, _) if k != "file" => { let (l, c) = fsx::badge(k); (l.to_string(), c) }
        (_, Some((l, k))) => (l, k.colour()),
        _ => ("TXT".to_string(), 0x7f8796),
    };
    let col: Hsla = rgb(c).into();
    div().w(px(w)).h(px(16.)).flex_none().rounded(px(5.)).bg(col.opacity(0.15)).text_color(col).text_size(px(11.)).font_weight(FontWeight::BOLD)
        .flex().items_center().justify_center().child(l).into_any_element()
}

#[derive(Default)]
pub struct TreeState { pub dirs: HashMap<String, Vec<Entry>>, pub scroll: gpui_kit::UniformListScrollHandle,
    /// the project folder watched for changes made outside Tern, and the last change read (see ui/fswatch.rs)
    pub watched: Option<String>, pub seq: u64,
    /// (0.13.0) every project folder a whole window shows (the main window, project windows) is watched: its root and
    /// the last change read (`watched` / `seq`: the one asked for last)
    pub watched_all: HashMap<String, u64>,
    /// a batch of changes is due (read once, a moment after the first change)
    pub due: bool,
    /// when git's status was last read for changes (at most once a second)
    pub git_at: u64,
    /// (0.15.0) git's status asked for these project folders (read in the background at the next frame), and the ones
    /// being read (true: asked again meanwhile, read once more after)
    pub git_due: std::collections::HashSet<String>, pub git_busy: HashMap<String, bool>,
    /// projects whose git status is read when the once-a-second wait ends
    pub git_later: std::collections::HashSet<String>,
    /// how many times git's status was read (tests: a storm of changes is a few reads)
    pub git_reads: usize,
    /// a project on another Mac: the last change read there, and whether its Tern can tell (older ones cannot)
    pub rseq: HashMap<String, u64>, pub rpoll: bool, pub rold: std::collections::HashSet<String>,
    /// (0.9.3) the open file the tree was last brought to, and the one whose folders were asked for (a remote one comes later)
    pub revealed: Option<String>, pub reveal_for: Option<String> }
impl TreeState {
    /// Read a folder again; one that is gone leaves the tree.
    pub fn load(&mut self, dir: &str) { if crate::core::remote::is_remote(dir) { crate::core::remote::list_dir_async(dir); return } match fsx::list_dir(std::path::Path::new(dir)) { Ok(v) => { self.dirs.insert(dir.to_string(), v); } Err(_) => { if !std::path::Path::new(dir).exists() { self.dirs.remove(dir); } } } }
}

pub struct RowInfo { pub path: String, pub is_dir: bool, pub name: String, pub depth: usize, pub open: bool }

/// The visible rows, in order.
pub fn rows(st: &TreeState, root: &str, expanded: &HashMap<String, bool>) -> Vec<RowInfo> {
    let mut out = vec![];
    fn walk(st: &TreeState, dir: &str, depth: usize, ex: &HashMap<String, bool>, out: &mut Vec<RowInfo>) {
        for e in st.dirs.get(dir).into_iter().flatten() {
            let open = e.is_dir && *ex.get(&e.path).unwrap_or(&false);
            out.push(RowInfo { path: e.path.clone(), is_dir: e.is_dir, name: e.name.clone(), depth, open });
            if open { walk(st, &e.path, depth + 1, ex, out); }
        }
    }
    walk(st, root, 0, expanded, &mut out);
    out
}

/// One row (.trow): 28px, radius 8, indent 10 + 16 per level.
pub fn row(t: &Theme, r: &RowInfo, active: bool, sel: bool, git: &crate::core::gitstat::GitMap, touched: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    // (0.15.0) looked up in the sorted map: a closed folder's dot no longer goes through every change at each frame
    let g = git.code(&r.path).map(str::to_string);
    let dirty = r.is_dir && !r.open && git.changed_under(&r.path);
    div().id(SharedString::from(format!("t:{}", r.path))).h(px(28.)).w_full().flex().items_center().gap(px(7.)).pr(px(12.)).rounded(px(8.))
        .pl(px(10. + r.depth as f32 * 16.)).text_color(t.tree_tx).hover(|s| s.bg(t.hover))
        .when(sel && !active, |d| d.bg(t.blue.opacity(0.14)))
        .when(active, |d| d.bg(t.island2).text_color(t.tx).font_weight(FontWeight::MEDIUM))
        .child(if r.is_dir { icon(if r.open { "chevd" } else { "chev" }, 13., t.fa).into_any_element() } else { div().w(px(13.)).flex_none().into_any_element() })
        .child(if r.is_dir { icon("folder", 16., if r.open { rgb(0x7f8cff).into() } else { t.mu }).into_any_element() } else { file_badge(&r.path, 22.) })
        .child(div().flex_1().overflow_hidden().whitespace_nowrap().text_ellipsis().when_some(g.clone(), |d, g| d.text_color(git_color(t, &g))).child(r.name.clone()))
        .when(touched, |d| d.child(div().size(px(6.)).rounded(px(3.)).bg(t.clay).flex_none()))
        .when_some(g, |d, g| d.child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(git_color(t, &g)).child(if g == "?" { "U".to_string() } else { g })))
        .when(dirty, |d| d.child(div().size(px(6.)).rounded(px(3.)).bg(t.amber).flex_none()))
}
