//! (0.9.1) The ▶ beside runnable code in the editor's gutter: `func main`, Go tests and benchmarks, Rust's `fn main`, `#[test]` functions and test
//! modules, Python's `if __name__ == "__main__":`, pytest and unittest tests. A tap opens its menu: Run, Debug (the
//! debugger, ui/debugui.rs), Run with Coverage (Go). Run opens a terminal tab like Run tasks; when it ends, each
//! test's ▶ shows whether it passed (read from the output: core/runnables.rs parse_results).
//!
//! The ▶ lines come from the file's text (what the editor shows); what one runs is worked out where the project is
//! (core/runnables.rs `spec`, host op `runnable_spec`) and runs there. The ▶ shares the gutter's icon column with the
//! breakpoints(a line with a breakpoint shows the breakpoint); a tap on the line number still toggles a
//! breakpoint. Also here: "Organize imports on save" and "Rust: check with Clippy" (Settings → Editor), and the file
//! tree's New ▸ Go File / Rust File / Python File.
#[allow(unused_imports)] use crate::ui::parts::{CENTER, OVER};
use crate::core::runnables::{self, Runnable};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use crate::ui::terminal::RunState;
use gpui_component::input::{EditorState, GutterColumn, InputHitArea, LineDecoration, LineDecorationCollection, LineDecorationProvider, InputEditsEvent, Rope, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, Context, Entity, EntityId, Hsla, Pixels, Point, SharedString, Window};
use serde_json::json;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// What the gutters draw: each file's ▶ rows (0-based) and their state (0: not run, 1: passed, 2: failed, 3: ran but
/// no test ran: none matched, ignored or skipped).
#[derive(Default)]
struct View { marks: HashMap<String, Vec<(usize, u8)>>, colors: Option<(Hsla, Hsla, Hsla)> }

/// A run started from a ▶ whose end is waited for: its terminal tab, its file, the ▶'s test, its output's language.
#[derive(Clone, Debug)]
pub struct Pending { pub term: String, pub path: String, pub key: String, pub lang: String, pub kind: String }

#[derive(Default)]
pub struct RunUi {
    view: Rc<RefCell<View>>,
    /// each open file's runnables, for the text they were found in
    scans: HashMap<String, (Rope, Vec<Runnable>)>,
    /// files being read again for theirs (in the background)
    reading: HashSet<String>,
    pub(crate) colls: HashMap<EntityId, LineDecorationCollection>,
    /// what each test did the last time it ran: file → test key → passed (None: no test ran)
    pub results: HashMap<String, HashMap<String, Option<bool>>>,
    pub pending: Vec<Pending>,
    /// the ▶'s menu: (file, line, where)
    pub menu: Option<(String, u32, Point<Pixels>)>,
    /// a press the ▶ took (its release is the ▶'s too)
    pressed: bool,
    /// files saved with ⌘S whose imports are organized next (Settings → Editor "Organize imports on save")
    pub organize: Vec<String>,
}

/// One editor's ▶ column.
struct RunGutter { path: String, view: Rc<RefCell<View>> }
impl LineDecorationProvider for RunGutter {
    fn line_decorations(&self, rows: std::ops::Range<usize>, _: &App) -> Vec<LineDecoration> {
        let v = self.view.borrow();
        let Some((green, red, muted)) = v.colors else { return vec![] };
        v.marks.get(&self.path).map(|m| m.iter().filter(|(r, _)| rows.contains(r)).map(|(r, st)| {
            let (icon, c) = match st { 1 => ("tern/run-ok.svg", green), 2 => ("tern/run-fail.svg", red), 3 => ("tern/run.svg", muted), _ => ("tern/run.svg", green) };
            LineDecoration::new(*r).with_gutter_icon(icon, c)
        }).collect()).unwrap_or_default()
    }
    fn has_gutter_icons(&self) -> bool { true }
}

/// The row (0-based) of the gutter's icon column at a point of the window, if it is there.
fn icon_row(st: &Entity<EditorState>, pos: Point<Pixels>, cx: &App) -> Option<usize> {
    let hit = st.read(cx).hit_test(pos)?;
    match hit.area { InputHitArea::Gutter { column: Some(GutterColumn::Icons), .. } => hit.row, _ => None }
}
/// The ▶'s taps, for an editor anywhere in the window (editor.rs's editor_view; before the breakpoints' own): a tap
/// (or right-click) on a ▶ opens its menu; anywhere else the gutter does what it did.
pub fn gutter_events<E: InteractiveElement>(el: E, state: &Entity<EditorState>) -> E {
    let s1 = state.clone();
    el.capture_any_mouse_down(move |e, _, cx| {
        if e.button != gpui_kit::MouseButton::Left && e.button != gpui_kit::MouseButton::Right { return }
        let Some(row) = icon_row(&s1, e.position, cx) else { return };
        let Some(ws) = cx.try_global::<crate::ui::shell::WsHandle>().and_then(|h| h.0.upgrade()) else { return };
        let (id, pos) = (s1.entity_id(), e.position);
        if ws.update(cx, |w, cx| w.run_gutter_down(id, row, pos, cx)) { cx.stop_propagation(); }
    }).capture_any_mouse_up(move |_, _, cx| {
        let Some(ws) = cx.try_global::<crate::ui::shell::WsHandle>().and_then(|h| h.0.upgrade()) else { return };
        if ws.update(cx, |w, _| std::mem::take(&mut w.runx.pressed)) { cx.stop_propagation(); }
    })
}

/// The files Tern's own formatter takes (Pint, Prettier, Ruff / Black, rustfmt: Reformat Code's `reformat_path`); the
/// others are formatted by their language helper.
fn tern_formats(path: &str) -> bool { matches!(path.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default().as_str(), "php" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "json" | "css" | "scss" | "md" | "yml" | "yaml" | "html" | "vue" | "py" | "rs") }
/// Whether a file saved with ⌘S goes on after the save here (ui/runui.rs `organize_then_format`): its imports are
/// organized, or it is reformatted by its language helper (Tern has no formatter for it).
pub fn after_save_here(path: &str, organize: bool, format: bool) -> bool { crate::core::lsp::lang_info(path).is_some() && (organize || format && !tern_formats(path)) }
/// Said when a language helper's answer (Organize Imports, formatting on save) came after the file was typed in.
const SKIPPED: &str = "Not reformatted: the file changed while its language helper was working. Save again to reformat it";
/// A helper's edits apply only to the text they were asked for (`sent`): the buffer is still that text (`now`).
fn answer_applies(sent: &str, now: Option<&str>) -> bool { now == Some(sent) }
/// The file's indentation for a language helper's formatting: its `.editorconfig` files read where the project is
/// (this machine, or the other one), else its own lines. Waits: not on the window's thread.
pub fn indent_of(root: &str, path: &str, text: &str) -> crate::core::indent::Indent {
    crate::core::indent::for_file(root, path, text, |p| if crate::core::remote::is_remote(p) { crate::core::remote::text_get(p).ok().flatten() } else { std::fs::read_to_string(p).ok() })
}
/// The ▶ after an edit from `start` (row, column) to row `old_end`, whose new text ends on row `new_end` (rows from 0).
fn moved_by(list: &mut Vec<Runnable>, start: (usize, usize), old_end: usize, new_end: usize) {
    list.retain_mut(|r| {
        let row = r.line as usize - 1;
        // in front of the line, or on a line above it that it is joined to: it goes along
        if row > old_end || row == old_end && (start.0 < row || start.1 == 0) { r.line = (row + new_end - old_end) as u32 + 1; return true }
        row < start.0 || row == start.0 && (start.1 > 0 || old_end == row)
    });
}
/// What a ▶ is called in its menu: the test, the module or class, the program's file.
fn label_of(r: &Runnable, path: &str) -> String {
    match r.kind.as_str() { "main" => path.rsplit('/').next().unwrap_or(path).to_string(), _ => r.name.clone() }
}

/// How long after an edit a file is read again for its ▶ (its structure waits the same way, ui/langui.rs).
const READ_AFTER: std::time::Duration = std::time::Duration::from_millis(300);
impl Workspace {
    /// Every frame: the ▶ of the active project's open Go, Rust and Python files (found again when their text
    /// changed), each test's last result, the runs that ended, imports to organize after a save.
    pub fn run_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        { let t = self.theme(); self.runx.view.borrow_mut().colors = Some((t.green, t.red, t.fa)); }
        self.lsp.rust_clippy.store(self.saved.settings.rust_clippy, std::sync::atomic::Ordering::Relaxed);
        if !self.runx.organize.is_empty() { for p in std::mem::take(&mut self.runx.organize) { self.organize_then_format(p, window, cx); } }
        self.run_results();
        let Some(p) = self.project() else { return };
        let root = p.root.clone();
        let docs: Vec<(String, Entity<EditorState>)> = p.tabs.iter().filter(|t| runnables::lang_of(&t.path).is_some() && !self.editors.is_large(&t.path)).filter_map(|t| self.editors.docs.get(&t.path).map(|d| (t.path.clone(), d.state.clone()))).collect();
        if docs.is_empty() { return }
        // a breakpoint's line (or the line the debugger stopped at) shows the debugger's mark
        let taken: Vec<(String, u32)> = self.dbg.st.get(&root).map(|s| s.bps.iter().map(|b| (b.path.clone(), b.line)).chain(s.sess.as_ref().and_then(|x| x.at.clone())).collect()).unwrap_or_default();
        for (path, st) in docs {
            let id = st.entity_id();
            if !self.runx.colls.contains_key(&id) {
                let prov = Rc::new(RunGutter { path: path.clone(), view: self.runx.view.clone() });
                let c = st.update(cx, |s, cx| s.create_line_decorations_collection(prov, cx));
                // (closed files' go)
                let open: HashSet<EntityId> = self.editors.docs.values().map(|d| d.state.entity_id()).collect();
                self.runx.colls.retain(|i, _| open.contains(i));
                { let RunUi { scans, pending, .. } = &mut self.runx; scans.retain(|p, _| self.editors.docs.contains_key(p) || pending.iter().any(|x| x.path == *p)); }
                self.runx.colls.insert(id, c);
            }
            let text = st.read(cx).text().clone();
            match self.runx.scans.get(&path) {
                None => { let list = runnables::scan(&path, &text.to_string()); self.runx.scans.insert(path.clone(), (text, list)); }
                // (0.18.1) the whole file is read, so not here, at every key: its marks have moved with the text already
                Some((r, _)) => if !ropey::extra::esoterica::ropes_are_instances(r, &text) { self.run_read(path.clone(), cx); }
            }
            let res = self.runx.results.get(&path);
            let marks: Vec<(usize, u8)> = self.runx.scans[&path].1.iter().filter(|r| !taken.iter().any(|(bp, l)| *bp == path && *l == r.line))
                .map(|r| (r.line as usize - 1, match res.and_then(|m| m.get(&r.key)) { Some(Some(true)) => 1, Some(Some(false)) => 2, Some(None) => 3, None => 0 })).collect();
            let same = self.runx.view.borrow().marks.get(&path) == Some(&marks);
            if !same { self.runx.view.borrow_mut().marks.insert(path, marks); self.parts_fresh(CENTER); }
        }
    }
    /// The text was edited: the ▶ below move with their lines at once, one whose line is gone goes.
    /// An edit inside one line that says the same to them as before (`outline::line_says`): they, and the file's structure, are
    /// those of the new text as they are, and nothing is read. `last`: the text before.
    pub(crate) fn run_edits(&mut self, path: &str, last: &mut Rope, ev: &InputEditsEvent) {
        let is = |a: &Rope, b: &Rope| ropey::extra::esoterica::ropes_are_instances(a, b);
        for (e, text) in ev.edits() {
            let was = std::mem::replace(last, text.clone()); let (row, one) = (e.start_position.row, e.old_end_position.row == e.start_position.row && e.new_end_position.row == e.start_position.row);
            let mut outlines = self.lang.outlines.borrow_mut(); let (o, s) = (outlines.get_mut(path).filter(|o| is(&o.text, &was)), self.runx.scans.get_mut(path));
            let line = |t: &Rope| (t.line_len(row) < 1000).then(|| t.slice_line(row).to_string()).and_then(|l| crate::core::outline::line_says(path, l.trim_end_matches('\n')));
            let same = one && was.len() + e.new_end_byte == text.len() + e.old_end_byte && (o.is_some() || s.as_ref().is_some_and(|s| is(&s.0, &was))) && line(&was).is_some_and(|l| line(text) == Some(l));
            if same && let Some(o) = o { o.text = text.clone(); }
            let Some((of, list)) = s else { continue };
            if same && is(of, &was) { *of = text.clone(); continue }
            // (the whole text replaced, a reload: they stay until the new one is read)
            if e.start_byte == 0 && e.new_end_byte == text.len() { continue }
            moved_by(list, (row, e.start_position.column), e.old_end_position.row, e.new_end_position.row);
        }
    }
    /// (tests) A file's ▶ are those of its text as it is now, and whether they are being read again.
    #[cfg(test)] pub fn run_known(&self, path: &str, cx: &gpui_kit::App) -> (bool, bool) {
        let t = self.editors.docs[path].state.read(cx).text().clone(); (self.runx.scans.get(path).is_some_and(|s| ropey::extra::esoterica::ropes_are_instances(&s.0, &t)), self.runx.reading.contains(path))
    }
    /// Find a file's ▶ again, in the background; typed in meanwhile, once more.
    fn run_read(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.runx.reading.insert(path.clone()) { return }
        cx.spawn(async move |w, cx| loop {
            // (0.18.2) once in a while, not at every key: the marks move with their lines meanwhile
            cx.background_executor().timer(READ_AFTER).await;
            let Ok(Some(text)) = w.update(cx, |w, cx| { let t = w.editors.docs.get(&path).map(|d| d.state.read(cx).text().clone()); if t.is_none() { w.runx.reading.remove(&path); w.runx.scans.remove(&path); } t }) else { return };
            let (p, t) = (path.clone(), text.clone());
            let list = cx.background_executor().spawn(async move { runnables::scan(&p, &t.to_string()) }).await;
            let done = w.update(cx, |w, cx| {
                if !w.editors.docs.get(&path).is_some_and(|d| ropey::extra::esoterica::ropes_are_instances(d.state.read(cx).text(), &text)) { return false }
                w.runx.reading.remove(&path);
                let same = w.runx.scans.get(&path).is_some_and(|(_, l)| *l == list);
                w.runx.scans.insert(path.clone(), (text, list));
                if !same { w.redraw(CENTER, cx); }
                true
            });
            if done.unwrap_or(true) { return }
        }).detach();
    }
    /// The runs started from a ▶ that ended: each test's result from the output, the ▶'s own from it (or from how the
    /// run ended: a module, a class, a test whose line the output does not have).
    fn run_results(&mut self) {
        if self.runx.pending.is_empty() { return }
        let mut ended: Vec<(Pending, Option<(bool, String)>)> = vec![];
        let mut keep = vec![];
        for p in std::mem::take(&mut self.runx.pending) {
            match self.terms.iter_mut().find(|t| t.id == p.term) {
                None => {}
                Some(t) => match t.run {
                    Some(RunState::Ok) | Some(RunState::Fail) => { let out = crate::core::termtext::tail(&mut t.surf.screen(), 5000); ended.push((p, Some((t.run == Some(RunState::Ok), out)))); }
                    Some(RunState::Stopped) | Some(RunState::Skipped) | None => ended.push((p, None)),
                    _ => keep.push(p),
                },
            }
        }
        self.runx.pending = keep;
        for (p, r) in ended { if let Some((ok, out)) = r { self.run_record(&p, ok, &out); } }
    }
    /// A run's output read into its file's results. A test that was ignored or skipped, or a run in which no test ran
    /// (none matched, all skipped), is "no test ran" (a muted ▶), never passed.
    pub fn run_record(&mut self, p: &Pending, ok: bool, out: &str) {
        let found = runnables::parse_results(&p.lang, out);
        let skipped: Vec<String> = runnables::parse_skipped(&p.lang, out).into_iter().filter(|k| !found.iter().any(|x| x.0 == *k)).collect();
        let none = runnables::none_ran(&p.lang, out);
        let keys: Vec<String> = self.runx.scans.get(&p.path).map(|s| s.1.iter().map(|r| r.key.clone()).collect()).unwrap_or_default();
        let m = self.runx.results.entry(p.path.clone()).or_default();
        for k in &skipped { if keys.contains(k) { m.insert(k.clone(), None); } }
        for (k, pass) in &found { if keys.contains(k) { m.insert(k.clone(), Some(*pass)); } }
        if p.kind == "mod" || p.kind == "class" || !found.iter().any(|x| x.0 == p.key) {
            m.insert(p.key.clone(), if none || skipped.contains(&p.key) && p.kind == "test" { None } else { Some(ok) });
        }
    }
    /// A press in the gutter's icon column: on a ▶, its menu (true: the ▶ takes it, no breakpoint is toggled).
    pub fn run_gutter_down(&mut self, id: EntityId, row: usize, pos: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.editors.docs.iter().find(|(_, d)| d.state.entity_id() == id).map(|(p, _)| p.clone()) else { return false };
        if !self.runx.view.borrow().marks.get(&path).is_some_and(|m| m.iter().any(|(r, _)| *r == row)) { return false }
        self.runx.menu = Some((path, row as u32 + 1, pos)); self.runx.pressed = true; self.redraw(OVER, cx);
        true
    }
    /// A click elsewhere closes the ▶'s menu.
    pub fn run_close_popups(&mut self) -> bool { self.runx.menu.take().is_some() }
    /// The ▶'s menu (a window-level popup).
    pub fn run_popups(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some((path, line, at)) = self.runx.menu.clone() else { return vec![] };
        let Some(r) = self.runx.scans.get(&path).and_then(|s| s.1.iter().find(|r| r.line == line).cloned()) else { self.runx.menu = None; return vec![] };
        let name = label_of(&r, &path);
        let item = |id: &str, icon_name: &str, color: Hsla, label: String| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).flex().items_center().gap(px(8.)).px(px(10.)).h(px(32.)).rounded(px(6.)).text_size(px(13.)).text_color(t.tx).cursor_pointer().hover(|s| s.bg(t.hover)).child(icon(icon_name, 13., color)).child(label);
        let (p1, p2, p3) = (path.clone(), path.clone(), path.clone());
        let cover = runnables::lang_of(&path) == Some("go") && matches!(r.kind.as_str(), "test" | "example" | "fuzz");
        let res = self.runx.results.get(&path).and_then(|m| m.get(&r.key)).copied();
        let m = div().occlude().w(px(260.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().px(px(10.)).py(px(4.)).text_size(px(12.)).text_color(t.fa).child(format!("{}:{line}{}", path.rsplit('/').next().unwrap_or(&path), match res { Some(Some(true)) => " · passed last time", Some(Some(false)) => " · failed last time", Some(None) => " · No test ran last time", None => "" })))
            .child(item("runm-run", "play", t.green, format!("Run '{name}'")).on_click(cx.listener(move |w, _, _, cx| { w.runx.menu = None; w.redraw(OVER, cx); w.run_runnable(&p1, line, "run", cx); })))
            .child(item("runm-debug", "dbg-bug", t.clay, format!("Debug '{name}'")).on_click(cx.listener(move |w, _, _, cx| { w.runx.menu = None; w.redraw(OVER, cx); w.run_runnable(&p2, line, "debug", cx); })))
            .when(cover, |d| d.child(item("runm-cover", "check", t.mu, format!("Run '{name}' with Coverage")).on_click(cx.listener(move |w, _, _, cx| { w.runx.menu = None; w.redraw(OVER, cx); w.run_runnable(&p3, line, "cover", cx); }))));
        vec![popup_at(at, m)]
    }
    /// Run (or debug, or run with coverage) the ▶ of a line: the file is saved first,
    /// the machine that has the project says what runs, a terminal tab runs it there (the debugger debugs it there).
    pub fn run_runnable(&mut self, path: &str, line: u32, mode: &str, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) else { return };
        let text = st.read(cx).value().to_string();
        self.editors.save_all(cx);
        let (r2, p2, m2) = (root.clone(), path.to_string(), mode.to_string());
        let task = cx.background_executor().spawn(async move {
            // (a file of another machine: its save arrives there first)
            let t0 = std::time::Instant::now();
            while crate::core::remote::is_remote(&p2) && crate::core::remote::saving(&p2) && t0.elapsed() < std::time::Duration::from_secs(20) { std::thread::sleep(std::time::Duration::from_millis(50)); }
            runnables::spec_any(&r2, &p2, &text, line, &m2)
        });
        let (path, mode) = (path.to_string(), mode.to_string());
        cx.spawn(async move |w, cx| {
            let got = task.await;
            let _ = w.update(cx, |w, cx| match got {
                Err(e) => w.flash(&e, cx),
                Ok(s) if mode == "debug" => {
                    let Some(cfg) = s.debug.clone() else { w.flash("This cannot be debugged yet", cx); return };
                    w.dbg.shown = true; w.dbg.tab = "debugger";
                    w.debug_cmd("start", json!({"config": cfg, "file": path}), cx);
                }
                Ok(s) => {
                    let id = w.run_task(crate::core::tasks::RunTask { id: format!("runnable:{}", s.key), group: "Scripts", title: s.title.clone(), cmd: s.cmd.clone(), heavy: false, needs: vec![], steps: vec![] }, None, cx);
                    if s.kind != "main" && !id.is_empty() {
                        if let Some(m) = w.runx.results.get_mut(&path) { m.remove(&s.key); }
                        w.runx.pending.push(Pending { term: id, path: path.clone(), key: s.key, lang: s.lang, kind: s.kind });
                    }
                    cx.notify();
                }
            });
        }).detach();
    }

    // ------------------------------------------------------------------------------------- organize imports on save
    /// After ⌘S: Organize Imports (Settings → Editor "Organize imports on save": the file's language helpers are asked
    /// for their `source.organizeImports` action: gopls; Ruff's `source.organizeImports.ruff`), applied and saved; then
    /// "Reformat on save": the project's formatter (Reformat Code's), or for a file Tern has no formatter for (Go, C,
    /// Java…) the language helper's formatting (gopls is gofmt), applied and saved again.
    pub fn organize_then_format(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let (org, fmt) = (self.saved.settings.organize_imports_on_save, self.saved.settings.format_on_save);
        let tern_fmt = tern_formats(&path);
        let (Some(root), Some(st), Some(info)) = (self.project().map(|p| p.root.clone()), self.editors.docs.get(&path).map(|d| d.state.clone()), crate::core::lsp::lang_info(&path)) else { if fmt { self.reformat_saved(path, cx); } return };
        let mut servers: Vec<std::sync::Arc<crate::core::lsp::Server>> = self.lsp.server(&root, &path, &self.lsp_tx).into_iter().collect();
        servers.extend(self.lsp.extras(&root, &path, &self.lsp_tx).into_iter().filter(|s| crate::core::lsp_ask::helps(s.group, "textDocument/formatting")));
        let organizers: Vec<_> = if org { servers.iter().filter(|s| s.can("codeActionProvider")).cloned().collect() } else { vec![] };
        let formatter = if fmt && !tern_fmt { servers.iter().find(|s| s.can("documentFormattingProvider")).cloned() } else { None };
        if organizers.is_empty() && formatter.is_none() { if fmt && tern_fmt { self.reformat_saved(path, cx); } return }
        let text = st.read(cx).text().clone(); let t = text.to_string();
        for s in &servers { s.sync(&path, info.lang_id, &t); }
        let end = crate::ui::lspui::lsp_pos(&text, text.len());
        let params = json!({"textDocument": {"uri": crate::core::lsp::uri_of(&path)}, "range": {"start": {"line": 0, "character": 0}, "end": {"line": end.line, "character": end.character}}, "context": {"diagnostics": [], "only": ["source.organizeImports"], "triggerKind": 1}});
        let lang_id = info.lang_id;
        cx.spawn_in(window, async move |w, cx| {
            let mut edit = None;
            for s in organizers {
                let Ok(Ok(v)) = s.request("textDocument/codeAction", params.clone()).await else { continue };
                let Some(mut a) = crate::ui::lspui::code_actions_of(&v).into_iter().find(|a| a.kind.as_ref().is_some_and(|k| k.as_str().starts_with("source.organizeImports"))) else { continue };
                if a.edit.is_none() { if let Ok(Ok(v)) = s.request("codeAction/resolve", serde_json::to_value(&a).unwrap_or_default()).await { if let Ok(x) = serde_json::from_value(v) { a = x; } } }
                if let Some(e) = a.edit { edit = Some(serde_json::to_value(e).unwrap_or_default()); break }
            }
            let save = |w: &mut Workspace, cx: &mut Context<Workspace>| { if w.editors.is_dirty(&path, cx) { let _ = w.editors.save(&path, cx); if let Some(s) = w.lsp.server_of(&path) { s.saved(&path); } } };
            let now = |w: &Workspace, cx: &App| w.editors.docs.get(&path).map(|d| d.state.read(cx).value().to_string());
            let p2 = path.clone();
            let text = w.update_in(cx, |w, window, cx| {
                // the helper's places are for the text it was given: typed since, they would land in the wrong place
                if let Some(e) = edit { if answer_applies(&t, now(w, cx).as_deref()) { if w.apply_workspace_edit(&e, window, cx) > 0 { save(w, cx); } } else { w.flash(SKIPPED, cx); return None } }
                if fmt && tern_fmt { w.reformat_saved(p2.clone(), cx); }
                now(w, cx)
            }).ok().flatten();
            // the helper's formatting, on the text as it is now, indented as the file is (.editorconfig, else its lines)
            let (Some(f), Some(text)) = (formatter, text) else { return };
            let (r3, p3, t3) = (root.clone(), path.clone(), text.clone());
            let indent = cx.background_executor().spawn(async move { indent_of(&r3, &p3, &t3) }).await;
            f.sync(&path, lang_id, &text);
            let v0 = f.version_of(&path);
            let r = f.request("textDocument/formatting", json!({"textDocument": {"uri": crate::core::lsp::uri_of(&path)}, "options": indent.options()})).await;
            if matches!(&r, Ok(Err(e)) if e == crate::core::lsp::STALE_EDIT) { let _ = w.update(cx, |w, cx| w.flash(SKIPPED, cx)); return }
            let Ok(Ok(v)) = r else { return };
            let edits: Vec<lsp_types::TextEdit> = serde_json::from_value(v).unwrap_or_default();
            if edits.is_empty() { return }
            let _ = w.update_in(cx, |w, window, cx| {
                // the buffer is still the text the helper formatted, and the helper's copy of it is that version
                let cur = now(w, cx);
                if !answer_applies(&text, cur.as_deref()) || !w.lsp.edit_fits(&path, cur.as_deref().unwrap_or(""), v0.map(|v| v as i64)) { w.flash(SKIPPED, cx); return }
                if w.edit_buffer(&path, &edits, window, cx) > 0 { save(w, cx); } w.redraw(CENTER, cx);
            });
        }).detach();
    }
    /// A setting an engine reads at its start changed (Clippy, Go's hints and tags, Python's problems): it starts again.
    pub fn engine_setting_changed(&mut self, group: &str) {
        self.lang_setup(); self.lsp.rust_clippy.store(self.saved.settings.rust_clippy, std::sync::atomic::Ordering::Relaxed);
        let keys: Vec<String> = self.lsp.servers.lock().unwrap().keys().filter(|k| crate::core::lsp_project::parts(k).is_some_and(|p| p.2 == group)).cloned().collect(); if keys.is_empty() { return }
        for k in keys { self.lsp.stop_key(&k); }
        if let Some(root) = self.project().map(|p| p.root.clone()) { self.lsp.open_project(&root, &self.lsp_tx); if let Some(p) = self.project().and_then(|p| p.active.clone()) { let _ = self.lsp.server(&root, &p, &self.lsp_tx); } }
    }

    // --------------------------------------------------------------------------------------------- new files
    /// The file tree's New menu: Go File / Rust File / Python File for the project's languages (its root's go.mod,
    /// Cargo.toml, Python files).
    pub fn new_file_kinds(&self) -> Vec<(&'static str, &'static str, &'static str)> {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return vec![] };
        let names: Vec<String> = self.tree.dirs.get(&root).map(|v| v.iter().map(|e| e.name.clone()).collect()).unwrap_or_default();
        let has = |n: &str| names.iter().any(|x| x == n);
        let mut v = vec![];
        if has("go.mod") || has("go.work") { v.push(("fm-new-go", "Go File…", ".go")); }
        if has("Cargo.toml") { v.push(("fm-new-rs", "Rust File…", ".rs")); }
        if ["pyproject.toml", "requirements.txt", "setup.py", "manage.py", "Pipfile"].iter().any(|n| has(n)) || names.iter().any(|n| n.ends_with(".py")) { v.push(("fm-new-py", "Python File…", ".py")); }
        v
    }
    /// New ▸ Go File (and the others): the name box with the extension already there, the cursor before it.
    pub fn files_start_new_kind(&mut self, dir: &str, ext: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.files_start_new(dir, false, window, cx);
        if let Some(crate::ui::files::Edit::New { input, .. }) = &self.files.edit { let i = input.clone(); i.update(cx, |s, cx| { s.set_value(ext.to_string(), window, cx); s.set_selected_range(0..0, cx); }); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{point, px, AnyWindowHandle, TestAppContext};
    fn frame(cx: &mut TestAppContext, h: AnyWindowHandle) { crate::uitests::frame(cx, h) }
    fn exe(p: &std::path::Path, body: &str) { std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, body).unwrap(); use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    /// A project on another machine (a Tern Server, a Mac at home: the test's own host) with these files, `open` in the
    /// editor: what the ▶ runs is worked out there and runs there, in a terminal tab of that machine.
    struct Proj { h: AnyWindowHandle, ws: Entity<Workspace>, home: crate::core::remote::testkit::Home, host: String, file: String }
    fn project(cx: &mut TestAppContext, name: &str, files: &[(&str, &str)], open: &str) -> Proj {
        let home = crate::core::remote::testkit::home(&format!("runui-{name}"), "/usr/bin/false");
        let d = std::fs::canonicalize(&home.dir).unwrap().join("proj");
        for (f, t) in files { let p = d.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
        let host = d.to_string_lossy().to_string(); let root = crate::core::remote::join(&home.id, &host); let file = format!("{root}/{open}");
        let mut st = crate::uitests::state(json!([]), json!({}));
        st["projects"][0]["root"] = json!(root); st["projects"][0]["tabs"] = json!([{"path": file}]); st["projects"][0]["active"] = json!(file);
        let (h, ws) = crate::uitests::open(cx, st); frame(cx, h);
        // (a file of another machine is read from there when its tab opens)
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&file, window, cx))).unwrap(); frame(cx, h);
        Proj { h, ws, home, host, file }
    }
    /// Draw, take what the other machine sent, until `f` holds.
    fn wait(cx: &mut TestAppContext, p: &Proj, what: &str, f: impl Fn(&Workspace) -> bool) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(40);
        while std::time::Instant::now() < until {
            cx.update_window(p.h, |root, window, cx| { if let Some(w) = crate::uitests::workspace(&root, cx) { w.update(cx, |w, cx| { w.pump_remote(window, cx); w.debug_pump(cx); }); } }).unwrap();
            frame(cx, p.h);
            if cx.read(|cx| f(p.ws.read(cx))) { return }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let terms: Vec<String> = cx.read(|cx| p.ws.read(cx).terms.iter().map(|t| format!("{} · {:?} · {:?} · {}", t.title, t.cmd, t.run.map(|r| r == RunState::Ok), t.surf.screen().screen().contents())).collect());
        let docs: Vec<String> = cx.read(|cx| p.ws.read(cx).editors.docs.keys().cloned().collect()); let marks = cx.read(|cx| format!("{:?}", p.ws.read(cx).runx.view.borrow().marks)); let act = cx.read(|cx| p.ws.read(cx).project().map(|x| (x.root.clone(), x.active.clone(), x.tabs.len())));
        panic!("never happened: {what}; docs {docs:?}; marks {marks}; project {act:?}; terminals: {terms:#?}");
    }
    /// A point of the gutter's icon column (or the line numbers) beside a line (1-based), by the editor's own hit test.
    fn gutter_at(cx: &mut TestAppContext, p: &Proj, line: usize, col: GutterColumn) -> Point<Pixels> {
        frame(cx, p.h);
        let b = crate::ui::kit::PROBES.with(|x| x.borrow().get("code-editor").copied()).expect("the editor is drawn");
        cx.read(|cx| {
            let st = p.ws.read(cx).editors.docs[&p.file].state.clone();
            for y in (0..700).step_by(2) { for x in (0..90).step_by(2) {
                let at = point(b.origin.x + px(x as f32), b.origin.y + px(y as f32));
                if let Some(hit) = st.read(cx).hit_test(at) { if hit.row == Some(line - 1) && matches!(hit.area, InputHitArea::Gutter { column: Some(c), .. } if c == col) { return at } }
            } }
            panic!("no {col:?} beside line {line}")
        })
    }
    /// A tap at a point of the window, as a finger or the mouse gives it.
    fn tap(cx: &mut TestAppContext, h: AnyWindowHandle, c: Point<Pixels>) {
        cx.update_window(h, |_, window, cx| {
            window.dispatch_event(gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent { button: gpui_kit::MouseButton::Left, position: c, modifiers: Default::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button: gpui_kit::MouseButton::Left, position: c, modifiers: Default::default(), click_count: 1 }), cx);
        }).unwrap();
        frame(cx, h);
    }
    /// A click on what a probe marks (the middle of it).
    fn click(cx: &mut TestAppContext, h: AnyWindowHandle, name: &str) {
        frame(cx, h);
        let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn"));
        tap(cx, h, point(b.origin.x + b.size.width / 2., b.origin.y + b.size.height / 2.));
    }
    fn mark(w: &Workspace, path: &str, line: usize) -> Option<u8> { w.runx.view.borrow().marks.get(path).and_then(|m| m.iter().find(|x| x.0 == line - 1).map(|x| x.1)) }
    fn last_term(cx: &mut TestAppContext, p: &Proj) -> (Option<String>, String) { cx.read(|cx| p.ws.read(cx).terms.last().map(|t| (t.cmd.clone(), t.surf.screen().screen().contents())).unwrap_or_default()) }
    /// Tap the ▶ of a line, then Run in its menu.
    fn run_line(cx: &mut TestAppContext, p: &Proj, line: usize) {
        let at = gutter_at(cx, p, line, GutterColumn::Icons);
        tap(cx, p.h, at);
        assert!(cx.read(|cx| p.ws.read(cx).runx.menu.is_some()), "a tap on the ▶ of line {line} opens its menu");
        click(cx, p.h, "runm-run");
    }

    /// Go: the ▶ beside each test (not a helper); a tap opens Run / Debug / Run with Coverage; Run runs exactly that
    /// test (`go test -v -run '^TestAdd$' ./calc`) in a terminal tab on the project's machine with the project's Go (a
    /// fake one, chosen in Settings → Runtimes there), and the ▶ shows it passed; a failing test's ▶ shows it failed;
    /// a tap on the line number still toggles a breakpoint, and that line then shows the breakpoint.
    #[gpui_kit::test]
    fn go_tests_run_from_the_gutter_and_show_their_result(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let t = "package calc\n\nimport \"testing\"\n\nfunc TestAdd(t *testing.T) {}\n\nfunc TestSub(t *testing.T) {}\n\nfunc helper() {}\n";
        let p = project(cx, "go", &[("go.mod", "module m\n"), ("calc/calc_test.go", t)], "calc/calc_test.go");
        // the project's Go there: prints what it was asked, and a result as go test -v does
        let bin = std::path::Path::new(&p.host).join(".fakego/bin/go");
        exe(&bin, "#!/bin/sh\necho \"fake go $*\"\ncase \"$*\" in *TestSub*) echo '--- FAIL: TestSub (0.00s)'; exit 1;; esac\necho '--- PASS: TestAdd (0.00s)'\necho PASS\n");
        crate::core::runtimes::set(&p.host, "go", Some(&bin.to_string_lossy())).unwrap();
        let file = p.file.clone();
        wait(cx, &p, "the ▶ of both tests", |w| mark(w, &file, 5) == Some(0) && mark(w, &file, 7) == Some(0));
        assert!(cx.read(|cx| p.ws.read(cx).runx.view.borrow().marks[&file].len()) == 2, "no ▶ beside a helper");
        let at = gutter_at(cx, &p, 5, GutterColumn::Icons);
        tap(cx, p.h, at);
        assert!(cx.read(|cx| p.ws.read(cx).runx.menu.is_some()), "a tap on the ▶ opens its menu");
        for x in ["runm-run", "runm-debug", "runm-cover"] { assert!(crate::ui::kit::PROBES.with(|m| m.borrow().contains_key(x)), "{x}"); }
        click(cx, p.h, "runm-run");
        wait(cx, &p, "TestAdd passed", |w| mark(w, &file, 5) == Some(1));
        let (cmd, out) = last_term(cx, &p);
        assert_eq!(cmd.as_deref(), Some("go test -v -run '^TestAdd$' ./calc"));
        assert!(out.contains("fake go test -v -run ^TestAdd$ ./calc"), "the project's Go ran it there: {out}");
        assert!(cx.read(|cx| p.ws.read(cx).dbg.st.values().all(|s| s.bps.is_empty())), "the ▶ toggled no breakpoint");
        run_line(cx, &p, 7);
        wait(cx, &p, "TestSub failed", |w| mark(w, &file, 7) == Some(2) && mark(w, &file, 5) == Some(1));
        // the line number: a breakpoint, which takes the ▶'s place on its line
        let num = gutter_at(cx, &p, 5, GutterColumn::LineNumbers);
        tap(cx, p.h, num);
        assert!(cx.read(|cx| p.ws.read(cx).runx.menu.is_none()), "the line number is not the ▶");
        wait(cx, &p, "the breakpoint's line shows no ▶", |w| w.dbg.st.values().any(|s| s.bps.iter().any(|b| b.line == 5)) && mark(w, &file, 5).is_none());
        crate::core::dap::clear_bps(&p.host, None);
        let _ = std::fs::remove_dir_all(&p.home.dir);
    }

    /// Rust: the ▶ of a #[test] runs `cargo test --package calc --lib -- tests::adds --exact` with the project's
    /// toolchain there, and shows the result.
    #[gpui_kit::test]
    fn rust_tests_run_from_the_gutter(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rs = "pub fn add() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n}\n";
        let p = project(cx, "rs", &[("Cargo.toml", "[package]\nname = \"calc\"\n"), ("src/lib.rs", rs)], "src/lib.rs");
        let bin = std::path::Path::new(&p.host).join(".toolchain/bin/cargo");
        exe(&bin, "#!/bin/sh\necho \"fake cargo $*\"\necho 'test tests::adds ... ok'\n");
        // (the Rust runtime is a toolchain's rustc: its folder comes first on PATH, with cargo next to it)
        exe(&bin.with_file_name("rustc"), "#!/bin/sh\necho rustc 1.80.0\n");
        crate::core::runtimes::set(&p.host, "rust", Some(&bin.with_file_name("rustc").to_string_lossy())).unwrap();
        let file = p.file.clone();
        wait(cx, &p, "the ▶ of the test and its module", |w| mark(w, &file, 4) == Some(0) && mark(w, &file, 6) == Some(0));
        let at = gutter_at(cx, &p, 6, GutterColumn::Icons);
        tap(cx, p.h, at);
        assert!(!crate::ui::kit::PROBES.with(|x| x.borrow().contains_key("runm-cover")), "coverage only for Go");
        click(cx, p.h, "runm-run");
        wait(cx, &p, "the test passed", |w| mark(w, &file, 6) == Some(1));
        let (cmd, out) = last_term(cx, &p);
        assert_eq!(cmd.as_deref(), Some("cargo test --package calc --lib -- tests::adds --exact"));
        assert!(out.contains("fake cargo test"), "{out}");
        let _ = std::fs::remove_dir_all(&p.home.dir);
    }

    /// Python: a pytest test runs `python -m pytest -rA path::test` with the project's virtualenv (a fake one, found
    /// by itself: nothing chosen), a passing and a failing one show their results.
    #[gpui_kit::test]
    fn python_tests_run_from_the_gutter_with_the_virtualenv(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let py = "def test_ok():\n    pass\n\ndef test_bad():\n    assert False\n";
        let p = project(cx, "py", &[("pyproject.toml", "[tool.pytest.ini_options]\n"), ("tests/test_x.py", py)], "tests/test_x.py");
        let venv = std::path::Path::new(&p.host).join(".venv");
        std::fs::create_dir_all(&venv).unwrap(); std::fs::write(venv.join("pyvenv.cfg"), "version = 3.12.0\n").unwrap();
        exe(&venv.join("bin/python"), "#!/bin/sh\necho \"venv python $*\"\ncase \"$*\" in *test_bad*) echo 'FAILED tests/test_x.py::test_bad - assert False'; exit 1;; esac\necho 'PASSED tests/test_x.py::test_ok'\n");
        let file = p.file.clone();
        wait(cx, &p, "the ▶ of both tests", |w| mark(w, &file, 1) == Some(0) && mark(w, &file, 4) == Some(0));
        run_line(cx, &p, 1);
        wait(cx, &p, "test_ok passed", |w| mark(w, &file, 1) == Some(1));
        run_line(cx, &p, 4);
        wait(cx, &p, "test_bad failed", |w| mark(w, &file, 4) == Some(2));
        let (cmd, out) = last_term(cx, &p);
        assert_eq!(cmd.as_deref(), Some("python -m pytest -rA tests/test_x.py::test_bad"));
        assert!(out.contains("venv python -m pytest"), "the project's virtualenv ran it: {out}");
        let _ = std::fs::remove_dir_all(&p.home.dir);
    }

    /// A project on this Mac with the stand-in language helper (every language's, also Ruff's).
    fn local(cx: &mut TestAppContext, name: &str, files: &[(&str, &str)], open: &str, settings: serde_json::Value) -> (AnyWindowHandle, Entity<Workspace>, String, String, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("tern-runui-local-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
        for (f, t) in files { let p = format!("{root}/{f}"); std::fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap(); std::fs::write(&p, t).unwrap(); }
        let mut st = crate::uitests::state(json!([]), json!({})); st["projects"][0]["root"] = json!(root);
        st["settings"]["autoSave"] = json!(false);
        if let Some(o) = settings.as_object() { for (k, v) in o { st["settings"][k] = v.clone(); } }
        let (h, ws) = crate::uitests::open(cx, st);
        let bin = crate::core::lsp::fake::server(&format!("runui-{name}"));
        cx.executor().allow_parking();
        cx.update(|cx| ws.update(cx, |w, _| *w.lsp.test_bin.lock().unwrap() = Some(bin.clone())));
        let file = format!("{root}/{open}");
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&file, window, cx))).unwrap(); frame(cx, h);
        (h, ws, root, file, bin)
    }
    fn wait_local(cx: &mut TestAppContext, h: AnyWindowHandle, what: &str, f: impl Fn(&mut TestAppContext) -> bool) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while std::time::Instant::now() < until { frame(cx, h); if f(cx) { return } std::thread::sleep(std::time::Duration::from_millis(30)); }
        panic!("never happened: {what}");
    }

    /// ⌘S with "Organize imports on save" and "Reformat on save": the helper organizes the imports, then (Go: Tern has
    /// no formatter of its own) the helper formats; the file is saved with both, the editor clean.
    #[gpui_kit::test]
    fn saving_organizes_imports_and_formats_with_the_helper(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let text = "package main\n\nimport \"UNSORTED\"\n\nfunc main() {}   \n";
        let (h, ws, root, file, bin) = local(cx, "orgsave", &[("go.mod", "module m\n"), ("main.go", text)], "main.go", json!({"organizeImportsOnSave": true, "formatOnSave": true}));
        wait_local(cx, h, "the helper has the file", |_| crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/didOpen"));
        cx.update(|cx| ws.update(cx, |w, cx| w.save_active(cx)));
        wait_local(cx, h, "organized and formatted, saved", |_| std::fs::read_to_string(&file).is_ok_and(|t| t.contains("\"SORTED\"") && t.contains("func main() {}\n")));
        assert!(!cx.read(|cx| ws.read(cx).editors.is_dirty(&file, cx)), "nothing left unsaved");
        assert!(crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/formatting"));
        cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }

    /// Python: Ruff runs next to the type checker (a project with no other formatter); Show Context Actions asks both
    /// (each helper's quick fixes in one menu, ui/langextra.rs).
    #[gpui_kit::test]
    fn ruff_runs_next_to_the_type_checker_and_offers_its_fixes(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let text = "x = oops\n";
        // (0.9.1 review: Ruff starts by itself only where the project configures it)
        let (h, ws, root, file, bin) = local(cx, "ruff", &[("requirements.txt", "requests\n"), ("ruff.toml", "line-length = 100\n"), ("a.py", text)], "a.py", json!({}));
        wait_local(cx, h, "basedpyright's and Ruff's", |cx| { let r = cx.read(|cx| ws.read(cx).lsp.running(&root).into_iter().map(|x| x.0).collect::<Vec<_>>()); r.iter().any(|k| k.ends_with("::py")) && r.iter().any(|k| k.ends_with("::ruff")) });
        assert!(cx.read(|cx| ws.read(cx).editors.docs[&file].state.read(cx).lsp().code_action_providers.iter().any(|p| p.id().as_ref() == "tern-lsp-extra")));
        let st = cx.read(|cx| ws.read(cx).editors.docs[&file].state.clone());
        cx.update_window(h, |_, window, cx| st.update(cx, |s, cx| { s.focus(window, cx); s.set_selected_range(5..5, cx); })).unwrap(); frame(cx, h);
        wait_local(cx, h, "both have the file", |_| crate::core::lsp::fake::log(&bin).iter().filter(|m| m["m"] == "textDocument/didOpen").count() >= 2);
        let before = crate::core::lsp::fake::log(&bin).iter().filter(|m| m["m"] == "textDocument/codeAction").count();
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("ShowIntentionActions", window, cx))).unwrap();
        wait_local(cx, h, "both asked for their fixes", |_| crate::core::lsp::fake::log(&bin).iter().filter(|m| m["m"] == "textDocument/codeAction").count() >= before + 2);
        cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }

    /// The file tree's New menu has Go File… for a Go project; it puts `.go` in the name box, and the new file starts
    /// with the package of the files next to it.
    #[gpui_kit::test]
    fn new_go_file_starts_with_its_package(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (h, ws, root, _file, bin) = local(cx, "newgo", &[("go.mod", "module m\n"), ("store/db.go", "package store\n"), ("README.md", "")], "README.md", json!({}));
        cx.update(|cx| ws.update(cx, |w, cx| { w.files.menu = Some((vec![], point(px(40.), px(80.)))); cx.notify(); })); frame(cx, h);
        assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("fm-new-go")) && !crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("fm-new-rs")), "Go File… for a Go project only");
        let dir = format!("{root}/store");
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.files_start_new_kind(&dir, ".go", window, cx))).unwrap(); frame(cx, h);
        let input = cx.read(|cx| match ws.read(cx).files.edit.as_ref() { Some(crate::ui::files::Edit::New { input, .. }) => input.clone(), _ => panic!("the name box") });
        assert_eq!(cx.read(|cx| input.read(cx).value().to_string()), ".go");
        cx.update_window(h, |_, window, cx| { input.update(cx, |s, cx| s.set_value("cache.go".to_string(), window, cx)); ws.update(cx, |w, cx| w.files_commit(window, cx)); }).unwrap(); frame(cx, h);
        assert_eq!(std::fs::read_to_string(format!("{dir}/cache.go")).unwrap(), "package store\n");
        let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }

    /// (0.18.1) The ▶ go along with their lines at every edit, before the file is read again, and are right after it.
    #[test]
    fn the_marks_move_with_the_text() {
        let list = |v: &[(u32, &str)]| -> Vec<Runnable> { v.iter().map(|(l, n)| Runnable { line: *l, kind: "test".into(), name: n.to_string(), key: n.to_string() }).collect() };
        let after = |start: (usize, usize), old_end: usize, new_end: usize| { let mut v = list(&[(3, "a"), (5, "b"), (9, "c")]); moved_by(&mut v, start, old_end, new_end); v.iter().map(|r| (r.line, r.name.clone())).collect::<Vec<_>>() };
        let is = |got: Vec<(u32, String)>, want: &[(u32, &str)]| assert_eq!(got, want.iter().map(|(l, n)| (*l, n.to_string())).collect::<Vec<_>>());
        is(after((4, 7), 4, 4), &[(3, "a"), (5, "b"), (9, "c")]); // a letter in b's line
        is(after((4, 7), 4, 5), &[(3, "a"), (5, "b"), (10, "c")]); // Enter in it
        is(after((4, 0), 4, 5), &[(3, "a"), (6, "b"), (10, "c")]); // Enter before it
        is(after((3, 4), 4, 3), &[(3, "a"), (4, "b"), (8, "c")]); // joined to the line above
        is(after((4, 0), 5, 4), &[(3, "a"), (8, "c")]); // the line deleted
        is(after((1, 2), 6, 1), &[(4, "c")]); // a piece deleted with a and b in it
    }
    #[gpui_kit::test]
    fn the_marks_are_right_after_typing(cx: &mut TestAppContext) {
        let rs = "pub fn add() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n}\n"; let (h, ws, r) = crate::uitests::ex_open(cx, "marks", &[("src/lib.rs", rs)], "classic"); let f = format!("{r}/src/lib.rs");
        let rows = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).runx.view.borrow().marks.get(&f).map(|m| m.iter().map(|x| x.0 + 1).collect::<Vec<_>>()).unwrap_or_default());
        assert_eq!(rows(cx), [4, 6]);
        let put = |cx: &mut TestAppContext, at: usize, t: &str| { cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&f].state.clone(); s.update(cx, |s, cx| { s.set_selected_range(at..at, cx); s.replace(t.to_string(), window, cx); }); }).unwrap(); };
        put(cx, 0, "\n"); assert_eq!(cx.read(|cx| ws.read(cx).runx.scans[&f].1.iter().map(|r| r.line).collect::<Vec<_>>()), [5, 7], "with the edit itself");
        put(cx, 1, "\n");
        frame(cx, h); cx.executor().advance_clock(READ_AFTER); cx.run_until_parked(); frame(cx, h); assert_eq!(rows(cx), [6, 8]); assert!(ws.read_with(cx, |w, _| w.runx.reading.is_empty()));
        // a new test
        let at = rs.find("}\n}").unwrap() + 2 + 2; put(cx, at, "    #[test]\n    fn more() {}\n"); frame(cx, h); cx.executor().advance_clock(READ_AFTER); cx.run_until_parked(); frame(cx, h); assert_eq!(rows(cx), [6, 8, 10]);
        let _ = std::fs::remove_dir_all(r);
    }
    /// (0.9.1 review) A language helper's formatting (Reformat on save) is applied only to the text it was asked for:
    /// typed in meanwhile, it is skipped with a note (its places would land in the wrong spot).
    #[test]
    fn a_late_formatting_answer_is_not_applied() {
        assert!(answer_applies("a\n", Some("a\n")));
        assert!(!answer_applies("a\n", Some("ab\n")), "typed since");
        assert!(!answer_applies("a\n", None), "closed since");
        assert!(SKIPPED.starts_with("Not reformatted"));
    }
    /// (0.9.1 review) A ▶ whose run ran no test (none matched, all ignored or skipped) shows "No test ran", not green.
    #[gpui_kit::test]
    fn a_run_with_no_test_is_not_green(cx: &mut TestAppContext) {
        let (_h, ws) = crate::uitests::open(cx, crate::uitests::state(json!([]), json!({})));
        let path = "/p/src/cli.rs".to_string();
        let text = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn parses() {}\n    #[test]\n    #[ignore]\n    fn slow() {}\n}\n";
        let found = runnables::scan(&path, text);
        let k = |name: &str| found.iter().find(|r| r.name == name).map(|r| r.key.clone()).unwrap_or_else(|| panic!("{name} in {found:?}"));
        let got = cx.update(|cx| ws.update(cx, |w, _| {
            w.runx.scans.insert(path.clone(), (Rope::from(text), runnables::scan(&path, text)));
            let p = Pending { term: "t".into(), path: path.clone(), key: k("parses"), lang: "rust".into(), kind: "test".into() };
            w.run_record(&p, true, "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out\n");
            let a = w.runx.results[&path].get(&k("parses")).copied();
            let m = Pending { term: "t".into(), path: path.clone(), key: k("tests"), lang: "rust".into(), kind: "mod".into() };
            w.run_record(&m, true, &format!("running 2 tests\ntest {} ... ok\ntest {} ... ignored\n\ntest result: ok. 1 passed; 0 failed; 1 ignored\n", k("parses"), k("slow")));
            (a, w.runx.results[&path].get(&k("parses")).copied(), w.runx.results[&path].get(&k("slow")).copied(), w.runx.results[&path].get(&k("tests")).copied())
        }));
        assert_eq!(got, (Some(None), Some(Some(true)), Some(None), Some(Some(true))), "no test ran: neutral; the ignored one: neutral; the rest as they ran");
    }
}
