//! Search Everywhere (⇧⇧; Go to File, Class, Symbol; Recent Files; Find Action) and Find / Replace in Files (⌘⇧F /
//! ⌘⇧R): the popup sends what was typed to where the project is (core/findex.rs ranks, core/textfind.rs searches,
//! on this Mac or the project's machine) and shows the answer. Nothing is ranked or searched while drawing: the rows
//! are made when an answer comes, and a hover only moves the selection.
#[allow(unused_imports)] use crate::ui::parts::{OVER};
use crate::core::{findex, textfind};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::lspui::Jump;
use crate::ui::shell::Workspace;
use crate::ui::tree::file_badge;
use gpui_component::input::{Input, InputEvent, InputState, RopeExt};
use gpui_component::Sizable;
use crate::ui::overlays::ov_max;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use std::collections::{HashMap, HashSet};

gpui_kit::actions!(tern, [FindCase, FindWords, FindRegex, FindPreserveCase]);
/// Find in Files' options from the keyboard (⌥C Match Case, ⌥W Words, ⌥X Regex; ⌥P Preserve case), while its tab is shown.
pub fn bind_keys(cx: &mut gpui_kit::App) {
    use gpui_kit::KeyBinding as K;
    cx.bind_keys([K::new("alt-c", FindCase, Some("FindInFiles")), K::new("alt-w", FindWords, Some("FindInFiles")), K::new("alt-x", FindRegex, Some("FindInFiles")), K::new("alt-p", FindPreserveCase, Some("FindInFiles"))]);
}

/// A text with the characters at `hl` (character places, counted from `from` in the whole name) in bold and the accent
/// colour: Go to File's and the @ list's matched letters.
pub fn hl_text(text: &str, hl: &[u32], from: usize, t: &Theme) -> gpui_kit::StyledText {
    let style = gpui_kit::HighlightStyle { color: Some(t.blue), font_weight: Some(FontWeight::BOLD), ..Default::default() };
    let mut runs: Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)> = vec![];
    if !hl.is_empty() {
        for (ci, (b, c)) in text.char_indices().enumerate() {
            if hl.binary_search(&((ci + from) as u32)).is_ok() {
                let e = b + c.len_utf8();
                match runs.last_mut() { Some(r) if r.0.end == b => r.0.end = e, _ => runs.push((b..e, style)) }
            }
        }
    }
    gpui_kit::StyledText::new(text.to_string()).with_highlights(runs)
}

pub const TABS: [(&str, &str); 7] = [("all", "All"), ("classes", "Classes"), ("files", "Files"), ("symbols", "Symbols"), ("actions", "Actions"), ("text", "Text"), ("recent", "Recent")];
/// Recently opened files kept per project.
pub const RECENT_MAX: usize = 50;
/// Search Everywhere's rows for one query.
const ROWS: usize = 50;
const ROW_H: f32 = 36.;

#[derive(Clone, Debug, Default)]
pub struct Row { pub kind: &'static str, pub title: String, pub sub: String, pub path: Option<String>, pub line: Option<u32>, pub col: Option<u32>, pub len: u32, pub action: Option<&'static str>, pub keys: String, pub sk: String, pub hit: Option<usize>, pub count: usize,
    /// (0.9.1) the matched letters: character places in the file's path (relative) or the symbol's name
    pub hl: Vec<u32>,
    /// a match over several lines ends there (line, column after it)
    pub end: Option<[u32; 2]> }

/// The popup's search state (in the Overlay).
#[derive(Default)]
pub struct Sr {
    /// a number per query: an answer for an older one is dropped
    pub generation: u64,
    pub rows: Vec<Row>,
    /// (0.18.2) what the project's language engines find for the words asked last, and that question
    engine: (String, Vec<crate::core::lsp_ask::Symbol>), engine_ask: Option<gpui_kit::Task<()>>,
    /// the answer for what is typed has not come yet
    pub pending: bool,
    /// the project's list: "indexing", "ready" or "error"; the symbols: "none", "indexing", "ready"
    pub state: String, pub syms_state: String,
    pub err: Option<String>,
    pub count: usize, pub capped: bool, pub syms_capped: bool,
    /// Enter was pressed before the answer: the first row opens when it comes
    pub enter_wait: bool,
    /// the user moved the selection (keys, a click): Enter runs that row at once
    pub picked: bool,
    /// `file:line:col`: where to go in the file
    pub goto: Option<(u32, Option<u32>)>,
    /// the fixed list shown (Find Usages and the like): how many of `hits` were made into rows
    pub fixed_rows: Option<usize>,
    // ---- Find / Replace in Files
    pub replacing: bool,
    pub mask: Option<Entity<InputState>>, pub with: Option<Entity<InputState>>,
    pub fgen: u64,
    /// the running search: (where it runs, its id)
    pub fid: Option<(String, u64)>,
    pub hits: Vec<textfind::Hit>,
    pub searched: usize, pub nfiles: usize, pub done: bool, pub truncated: bool, pub searching: bool,
    pub ferr: Option<String>, pub note: Option<String>,
    /// what the note's button does with the list (Safe Delete: "Delete Anyway")
    pub ask: Option<(&'static str, std::rc::Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>)>,
    /// open files with unsaved edits: their matches come from the editor, not the disk
    pub dirty: HashSet<String>,
    /// Replace in Files: files and matches switched off
    pub off_files: HashSet<String>, pub off_hits: HashSet<usize>,
    /// (0.9.1 review) secret-looking files (`.env`, keys…) already unticked once: a tick the user gives them stays
    pub secret_seen: HashSet<String>,
    pub first_ms: Option<u64>,
}

impl Sr {
    /// The engines' rows that are not there yet, after Tern's own and before the actions: (where, how many).
    fn join_engines(&mut self, root: &str, tab: &str) -> (usize, usize) {
        let at = self.rows.iter().position(|r| matches!(r.kind, "action" | "setting")).unwrap_or(self.rows.len()); if self.engine.1.is_empty() { return (at, 0) }
        let there: HashSet<(&str, u32)> = self.rows.iter().filter(|r| r.kind == "sym").filter_map(|r| Some((r.path.as_deref()?, r.line?))).collect(); let pre = format!("{root}/");
        let more: Vec<Row> = self.engine.1.iter().filter(|s| (tab == "all" || (tab == "classes") == matches!(s.kind, 5 | 10 | 11 | 23)) && !there.contains(&(s.at.path.as_str(), s.at.line + 1))).take(ROWS).map(|s| {
            let kind = crate::ui::langui::sym_kind(s.kind); let inside = if s.inside.is_empty() { String::new() } else { format!(" in {}", s.inside) };
            Row { kind: "sym", title: s.name.clone(), sub: format!("{kind}{inside} · {}:{}", s.at.path.strip_prefix(&pre).unwrap_or(&s.at.path), s.at.line + 1), path: Some(s.at.path.clone()), line: Some(s.at.line + 1), sk: kind.into(), hl: crate::core::suggest::hits(&s.name, &self.engine.0).unwrap_or_default().into_iter().map(|i| i as u32).collect(), ..Default::default() }
        }).collect();
        let n = more.len(); self.rows.splice(at..at, more); (at, n)
    }
}
thread_local! {
    /// Find in Files' options, kept while Tern runs (Match Case, Words, Regex, the file mask)
    static OPTS: std::cell::RefCell<(bool, bool, bool, String)> = const { std::cell::RefCell::new((false, false, false, String::new())) };
    /// Replace in Files' Preserve case, kept while Tern runs
    static PRESERVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// ⇧⇧: (Shift is down and nothing else happened, when the last lone Shift was let go)
    static SHIFT: std::cell::Cell<(bool, u64, u8)> = const { std::cell::Cell::new((false, 0, 0)) };
}
fn opts() -> (bool, bool, bool, String) { OPTS.with(|o| o.borrow().clone()) }
fn set_opts(f: impl FnOnce(&mut (bool, bool, bool, String))) { OPTS.with(|o| f(&mut o.borrow_mut())) }
/// The window's name for its searches: a newer one stops the older (here and on the project's machine).
fn owner(cx: &Context<Workspace>) -> String { format!("win-{}-{}", std::process::id(), cx.entity_id()) }

impl Workspace {
    fn sr(&mut self) -> Option<&mut Sr> { self.overlay.as_mut().map(|o| &mut o.sr) }
    fn query_text(&self, cx: &gpui_kit::App) -> String { self.overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| textfind::clean_query(&i.read(cx).value())).unwrap_or_default() }

    /// ⇧⇧ = Search Everywhere: only a lone Shift pressed twice, with no other key in between, so two
    /// capitals typed with separate Shift presses (`IO`, `PDO`) never open it. Again inside it: with ignored files too.
    /// A double Shift (Search Everywhere): "shift shift" alone, or (0.10.2, the default) "meta shift shift" with ⌘ held
    /// through both taps. Only the one the keymap names counts; any key pressed between cancels it.
    pub fn shift_tap(&mut self, m: &gpui_kit::Modifiers, window: &mut Window, cx: &mut Context<Self>) {
        // which double Shift this is: 1 with ⌘ held (and nothing else), 0 with no other modifier
        let mode: Option<u8> = if m.control || m.alt || m.function { None } else if m.platform { Some(1) } else { Some(0) };
        let (clean, tap, tap_mode) = SHIFT.with(|s| s.get());
        let now = crate::core::claude::now_ms();
        let Some(mode) = mode else { SHIFT.with(|s| s.set((false, 0, 0))); return };
        let wanted = |w: &Workspace, mode: u8| { let want = if mode == 1 { "meta shift shift" } else { "shift shift" }; w.keymap.iter().any(|a| a.id == "SearchEverywhere" && a.keys.iter().any(|k| k == want)) };
        if m.shift {
            if tap > 0 && tap_mode == mode && now.saturating_sub(tap) < 400 && wanted(self, mode) {
                SHIFT.with(|s| s.set((false, 0, 0)));
                if self.overlay.as_ref().is_some_and(|o| o.kind == "search") {
                    if let Some(o) = self.overlay.as_mut() { o.include = !o.include; }
                    self.search_query(cx);
                } else { self.open_overlay("search", window, cx); }
                return
            }
            SHIFT.with(|s| s.set((true, 0, mode)));
        } else {
            // Shift let go with the same modifiers held: a tap (when no key came between)
            SHIFT.with(|s| s.set((false, if clean && tap_mode == mode { now } else { 0 }, mode)));
        }
    }
    /// Any key pressed (seen before anything handles it): the Shift taps so far do not count.
    /// (0.10.2) Search Everywhere's shortcut as the person has it ("⌘⇧⇧" by default), for the pill and the hints.
    pub fn search_keys_label(&self) -> String { self.keymap.iter().find(|a| a.id == "SearchEverywhere").and_then(|a| a.keys.first()).map(|k| crate::core::keymap::label(k)).unwrap_or_default() }
    pub fn shift_typed(&mut self) { SHIFT.with(|s| s.set((false, 0, 0))); }

    /// A file was opened: first in the project's Recent Files (kept with the project, at most RECENT_MAX).
    pub fn note_recent(&mut self, path: &str) {
        let Some(p) = self.project_mut() else { return };
        if !path.starts_with(&format!("{}/", p.root)) { return }
        if p.recent.first().map(String::as_str) == Some(path) { return }
        p.recent.retain(|x| x != path); p.recent.insert(0, path.to_string()); p.recent.truncate(RECENT_MAX);
    }

    /// The popup just opened (or its tab or options changed): ask for its rows.
    pub fn search_start(&mut self, cx: &mut Context<Self>) { self.search_query(cx); }
    /// Settings' "Skip files listed in .gitignore" changed (or was read): this Mac's own searches without a scope
    /// (⌘B's fallback) follow it too. (Not in tests: they run side by side and choose their scope themselves.)
    pub fn search_settings_changed(&mut self) {
        #[cfg(not(test))] findex::set_skip_gitignored(self.saved.settings.search_skip_gitignored);
    }
    /// What was typed changed.
    pub fn search_changed(&mut self, cx: &mut Context<Self>) {
        if self.overlay.as_ref().is_some_and(|o| o.kind == "pkgadd") { if let Some(o) = self.overlay.as_mut() { o.sr.picked = false; } self.pkg_search_changed(cx); return }
        if let Some(o) = self.overlay.as_mut() { o.sel = 0; o.sr.picked = false; o.sr.enter_wait = false; }
        self.search_query(cx);
    }
    /// Ask where the project is for this query's rows (Find Action's are ranked here: a short list).
    pub fn search_query(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.overlay.as_ref() else { return };
        if o.kind != "search" { return }
        if o.tab == "text" { if !o.fixed { self.find_later(cx); } return }
        let Some(p) = self.project() else { return };
        let root = p.root.clone();
        let q = self.query_text(cx);
        let tab = o.tab.clone(); let scope = self.search_scope(o.include);
        let rel = |f: &str| f.strip_prefix(&format!("{root}/")).map(str::to_string);
        let ask = findex::Ask { q: q.clone(), tab: tab.clone(), n: ROWS, open: p.tabs.iter().filter_map(|t| rel(&t.path)).collect(), recent: p.recent.iter().filter_map(|r| rel(r)).collect(), current: p.active.as_deref().and_then(rel) };
        let actions = self.action_rows(&q, if tab == "actions" { 1000 } else { 6 });
        let Some(o) = self.overlay.as_mut() else { return };
        o.sr.generation += 1; let generation = o.sr.generation;
        // Find Action: nothing to ask the project for
        if tab == "actions" { o.sr.rows = actions; o.sr.pending = false; o.sr.state = "ready".into(); self.redraw(OVER, cx); return }
        o.sr.pending = true; o.sr.err = None;
        self.search_engines(&root, &tab, &q, cx);
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn({ let (root, ask) = (root.clone(), ask.clone()); async move { findex::rank_any(&root, scope, &ask) } }).await;
            let again = w.update(cx, |w, cx| w.search_answer(generation, &root, &tab, r, actions, cx)).unwrap_or(false);
            // still reading the project: asked again in a moment (what is found so far shows meanwhile)
            if again {
                cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
                let _ = w.update(cx, |w, cx| { if w.overlay.as_ref().is_some_and(|o| o.sr.generation == generation) { w.search_query(cx); } });
            }
        }).detach();
    }
    /// (0.18.2) The project's running language engines are asked too, once typing pauses: they know names Tern's own reading does
    /// not (members, what is generated, other libraries). Their rows come after Tern's, each place once.
    fn search_engines(&mut self, root: &str, tab: &str, q: &str, cx: &mut Context<Self>) {
        // (the same words again, while Tern still reads the project: they are asked already)
        let some = !self.lsp.running(root).is_empty(); let Some(o) = self.overlay.as_mut() else { return }; if o.sr.engine.0 == q { return }
        o.sr.engine = Default::default(); o.sr.engine_ask = None; if !some || !matches!(tab, "all" | "classes" | "symbols") || q.chars().count() < 2 || q.contains(['/', ':', ' ']) { return }
        o.sr.engine.0 = q.to_string();
        let (hub, root, q) = (self.lsp.clone(), root.to_string(), q.to_string());
        let ask = cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await; let (r, q2) = (root.clone(), q.clone());
            let got = cx.background_executor().spawn(async move { crate::core::lsp_ask::symbols(&hub, &r, &q2).await }).await; if got.is_empty() { return }
            let _ = w.update(cx, |w, cx| { let Some(o) = w.overlay.as_mut().filter(|o| o.sr.engine.0 == q) else { return }; o.sr.engine.1 = got; let (tab, sel) = (o.tab.clone(), o.sel); let n = o.sr.join_engines(&root, &tab); if n.0 <= sel && o.sr.picked { o.sel += n.1; } w.redraw(OVER, cx); });
        });
        if let Some(o) = self.overlay.as_mut() { o.sr.engine_ask = Some(ask); }
    }
    /// An answer came: its rows (if it is still the query shown). True: ask again (the lists are still being read).
    fn search_answer(&mut self, generation: u64, root: &str, tab: &str, r: Result<serde_json::Value, String>, actions: Vec<Row>, cx: &mut Context<Self>) -> bool {
        let Some(o) = self.overlay.as_mut() else { return false };
        if o.sr.generation != generation || o.tab != tab || o.kind != "search" { return false }
        let v = match r { Ok(v) => v, Err(e) => { o.sr.pending = false; o.sr.err = Some(e); o.sr.state = "error".into(); o.sr.rows = if tab == "all" { actions } else { vec![] }; o.sr.enter_wait = false; self.redraw(OVER, cx); return false } };
        let abs = |rel: &str| format!("{root}/{rel}");
        let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_string();
        let hl = |x: &serde_json::Value| -> Vec<u32> { serde_json::from_value(x["hl"].clone()).unwrap_or_default() };
        let file_row = |x: &serde_json::Value, sub_recent: bool| { let r = x["path"].as_str().unwrap_or(""); let b = base(r); Row { kind: "file", sub: if sub_recent { "Recent".into() } else { r[..r.len() - b.len()].trim_end_matches('/').to_string() }, title: b, path: Some(abs(r)), hl: if sub_recent { vec![] } else { hl(x) }, ..Default::default() } };
        let sym_row = |x: &serde_json::Value| Row { kind: "sym", title: x["name"].as_str().unwrap_or("").into(), sub: format!("{} · {}:{}", x["kind"].as_str().unwrap_or(""), x["path"].as_str().unwrap_or(""), x["line"]), path: x["path"].as_str().map(abs), line: x["line"].as_u64().map(|l| l as u32), sk: x["kind"].as_str().unwrap_or("").into(), hl: hl(x), ..Default::default() };
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let mut rows: Vec<Row> = vec![];
        match tab {
            "files" => rows.extend(list("files").iter().map(|x| file_row(x, false))),
            "recent" => rows.extend(list("recent").iter().map(|x| file_row(x, false))),
            "classes" => rows.extend(list("classes").iter().map(sym_row)),
            "symbols" => rows.extend(list("syms").iter().map(sym_row)),
            _ => { rows.extend(list("recent").iter().map(|x| file_row(x, true))); rows.extend(list("classes").iter().map(sym_row)); rows.extend(list("files").iter().map(|x| file_row(x, false))); rows.extend(list("syms").iter().map(sym_row)); rows.extend(actions); }
        }
        let s = &mut o.sr;
        s.rows = rows; if matches!(tab, "all" | "classes" | "symbols") { s.join_engines(root, tab); } s.err = v["error"].as_str().map(str::to_string);
        s.state = v["state"].as_str().unwrap_or("ready").into(); s.syms_state = v["syms_state"].as_str().unwrap_or("none").into();
        s.count = v["count"].as_u64().unwrap_or(0) as usize; s.capped = v["capped"] == true; s.syms_capped = v["syms_capped"] == true;
        s.goto = v["line"].as_u64().map(|l| (l as u32, v["col"].as_u64().map(|c| c as u32)));
        let needs_syms = matches!(tab, "classes" | "symbols") || (tab == "all" && s.syms_state != "none");
        let working = s.state == "indexing" || (needs_syms && s.syms_state == "indexing");
        s.pending = working;
        if o.sel >= s.rows.len() { o.sel = 0; }
        // Enter before the answer: the best row now, when the answer is whole (or the files are read and the best row is
        // a file or a symbol: no waiting seconds for the symbols of a huge project; never an action of a half answer)
        let whole = !working || (s.state == "ready" && s.rows.get(o.sel).is_some_and(|r| r.kind != "action"));
        let run = (whole && s.enter_wait).then(|| { s.enter_wait = false; s.rows.get(o.sel).cloned() }).flatten();
        self.redraw(OVER, cx);
        if let Some(it) = run { crate::ui::shell::with_ws(cx, move |w, window, cx| w.search_run(it, window, cx)); }
        working
    }
    fn action_rows_only(&self, q: &str, n: usize) -> Vec<Row> {
        // (what the engine of the file in front cannot do is not offered)
        let path = self.active_editor().map(|x| x.0); let list: Vec<&crate::core::keymap::Action> = self.keymap.iter().filter(|a| path.as_ref().is_none_or(|p| self.offers(a.id, p))).collect(); let names: Vec<&str> = list.iter().map(|a| a.title).collect();
        findex::rank_names(q, &names, n).into_iter().filter_map(|i| list.get(i)).map(|a| Row { kind: "action", title: a.title.into(), sub: String::new(), action: Some(a.id), keys: a.keys.first().map(|k| crate::core::keymap::label(k)).unwrap_or_default(), ..Default::default() }).collect()
    }
    /// The actions, then (0.11.1) the settings found: each opens its section.
    #[cfg(test)] pub fn action_rows_pub(&self, q: &str) -> Vec<Row> { self.action_rows(q, 1000) }
    fn action_rows(&self, q: &str, n: usize) -> Vec<Row> {
        let mut v = self.action_rows_only(q, n);
        if q.trim().chars().count() >= 2 {
            let tabs = crate::ui::overlays::SETTINGS_TABS;
            for (label, sid, _) in crate::core::manual::settings_find(&crate::core::manual::settings_index(&tabs), q).into_iter().take(if n > 6 { 40 } else { 3 }) {
                let title = tabs.iter().find(|x| x.0 == sid).map(|x| x.1).unwrap_or("");
                v.push(Row { kind: "setting", title: format!("{label} (Settings)"), sub: title.to_string(), path: Some(sid), ..Default::default() });
            }
        }
        v
    }

    /// How many rows the popup shows (for the arrow keys).
    pub fn search_len(&self) -> usize { self.overlay.as_ref().map(|o| o.sr.rows.len()).unwrap_or(0) }
    pub fn search_moved(&mut self) { if let Some(s) = self.sr() { s.picked = true; } }
    /// Enter: the selected row; before the answer for what was typed came, the first row of that answer (never a
    /// row of an older list, unless the user picked it).
    pub fn search_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.overlay.as_mut() else { return };
        if o.sr.pending && !o.sr.picked && o.tab != "text" { o.sr.enter_wait = true; return }
        let sel = o.sel;
        let mut i = sel;
        // a file's heading: its first match
        while o.sr.rows.get(i).is_some_and(|r| r.kind == "group") { i += 1; }
        if let Some(it) = o.sr.rows.get(i).cloned() { self.search_run(it, window, cx); }
    }
    /// Open what a row is: a file (at `:line:col` when typed), a symbol at its line, a match selected, an action.
    pub fn search_run(&mut self, it: Row, window: &mut Window, cx: &mut Context<Self>) {
        let goto = self.overlay.as_ref().and_then(|o| o.sr.goto);
        self.overlay = None;
        match it.kind {
            "action" => { if let Some(a) = it.action { self.run_keymap_action(a, window, cx); } }
            // (0.11.1) a setting: Settings at its section
            "setting" => { if let Some(sid) = it.path.clone() { self.open_overlay("settings", window, cx); if let Some(o) = self.overlay.as_mut() { o.tab = sid; } } }
            "text" => { if let (Some(p), Some(l)) = (&it.path, it.line) { self.open_hit(p, l, it.col.unwrap_or(1), it.len, it.end, window, cx); } }
            "fixed" => { if let (Some(p), Some(l)) = (&it.path, it.line) { self.jump_to(p, Jump::At(l as usize, it.col.unwrap_or(1).saturating_sub(1)), window, cx); } }
            "sym" => { if let (Some(p), Some(l)) = (&it.path, it.line) { self.jump_to(p, Jump::At(l as usize, 0), window, cx); } }
            "group" => { if let Some(p) = &it.path { self.open_file(p, window, cx); } }
            _ => { if let Some(p) = &it.path { match goto { Some((l, c)) => self.jump_to(p, Jump::At(l as usize, c.unwrap_or(1).saturating_sub(1)), window, cx), None => self.open_file(p, window, cx) } } }
        }
        self.redraw(OVER, cx);
    }
    /// A match opened: the file at its line, the match selected (a file of another machine on its way: the cursor
    /// goes there when it comes). `end`: a match over several lines ends there.
    pub fn open_hit(&mut self, path: &str, line: u32, col: u32, len: u32, end: Option<[u32; 2]>, window: &mut Window, cx: &mut Context<Self>) {
        let path = &self.own_path(path);
        self.open_file(path, window, cx); self.md_show_code(path);
        let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) else { self.jump_in(path, Jump::At(line as usize, col.saturating_sub(1)), window, cx); return };
        st.update(cx, |s, cx| {
            let text = s.text().clone();
            let row = (line.saturating_sub(1) as usize).min(text.lines_len().saturating_sub(1));
            let ls = text.line_start_offset(row);
            let l = text.slice_line(row).to_string();
            let a = l.char_indices().nth(col.saturating_sub(1) as usize).map(|x| x.0).unwrap_or(l.len());
            let b = l[a..].char_indices().nth(len as usize).map(|x| a + x.0).unwrap_or(l.len());
            // over several lines: to its end on its last line
            let to = match end { Some([el, ec]) => { let er = (el.saturating_sub(1) as usize).min(text.lines_len().saturating_sub(1)); let el_text = text.slice_line(er).to_string(); text.line_start_offset(er) + el_text.char_indices().nth(ec.saturating_sub(1) as usize).map(|x| x.0).unwrap_or(el_text.len()) } None => ls + b };
            // the cursor first (the editor scrolls there), then the match selected
            s.set_cursor_position(text.offset_to_position(to), window, cx);
            s.set_selected_range(ls + a..to.max(ls + a), cx);
            s.focus(window, cx);
        });
    }

    // ------------------------------------------------------------------ Find / Replace in Files
    /// Start the search for what is typed a moment later (a newer key press starts a newer one instead).
    pub fn find_later(&mut self, cx: &mut Context<Self>) {
        let q = self.query_text(cx);
        let Some(o) = self.overlay.as_mut() else { return };
        if o.tab != "text" || o.fixed { return }
        o.sr.fgen += 1; let g = o.sr.fgen;
        // the older search stops (it can never answer over this one)
        if let Some((dir, id)) = o.sr.fid.take() { std::thread::spawn(move || textfind::cancel_any(&dir, id)); }
        o.sr.hits.clear(); o.sr.rows.clear(); o.sr.off_hits.clear(); o.sr.off_files.clear(); o.sr.secret_seen.clear(); o.sr.done = false; o.sr.ferr = None; o.sr.note = None; o.sr.ask = None; o.sr.searched = 0; o.sr.nfiles = 0; o.sr.truncated = false; o.sr.first_ms = None; o.sel = 0;
        if q.chars().count() < 2 && !q.is_empty() { o.sr.searching = false; o.sr.done = true; self.redraw(OVER, cx); return }
        if q.is_empty() { o.sr.searching = false; o.sr.done = true; self.redraw(OVER, cx); return }
        o.sr.searching = true;
        self.redraw(OVER, cx);
        let me = owner(cx);
        // the window's number for this search (the project's machine refuses an older one arriving after it)
        let seq = textfind::next_seq();
        // still the search shown: the newest one, in the Text tab of the open popup (a page of an older one, or one
        // arriving after a switch to another tab, is never shown over what is there)
        fn live(w: &Workspace, g: u64) -> bool { w.overlay.as_ref().is_some_and(|o| o.kind == "search" && o.tab == "text" && !o.fixed && o.sr.fgen == g) }
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            let Ok(Some((dir, opts, dirty))) = w.update(cx, |w, cx| w.find_args(g, cx)) else { return };
            // open files with unsaved edits: searched in their text (as shown), here; only those the search would read
            // (the mask, .gitignore: decided where the project is)
            let local = { let (o2, d2) = (opts.clone(), dir.clone()); cx.background_executor().spawn(async move {
                let Ok(f) = textfind::Finder::new(&o2) else { return vec![] };
                let keep: HashSet<String> = textfind::scope_any(&d2, &o2, dirty.iter().map(|d| d.0.clone()).collect()).into_iter().collect();
                dirty.iter().filter(|(p, _)| keep.contains(p)).flat_map(|(p, t)| f.in_text(p, t)).collect::<Vec<_>>() }).await };
            let started = { let (d, o) = (dir.clone(), opts.clone()); cx.background_executor().spawn(async move { textfind::start_any(&d, &me, seq, &o) }).await };
            let id = match started {
                Ok(id) => id,
                Err(e) => { let _ = w.update(cx, |w, cx| { if live(w, g) { if let Some(o) = w.overlay.as_mut() { o.sr.ferr = Some(e); o.sr.searching = false; o.sr.done = true; w.redraw(OVER, cx); } } }); return }
            };
            let live_now = w.update(cx, |w, cx| { if !live(w, g) { return false } if let Some(o) = w.overlay.as_mut() { o.sr.fid = Some((dir.clone(), id)); } w.find_add(local, cx); true }).unwrap_or(false);
            if !live_now { let d = dir.clone(); std::thread::spawn(move || textfind::cancel_any(&d, id)); return }
            let mut from = 0usize;
            loop {
                let r = { let d = dir.clone(); cx.background_executor().spawn(async move { textfind::poll_any(&d, id, from) }).await };
                let go = w.update(cx, |w, cx| {
                    if !live(w, g) { if let Some(o) = w.overlay.as_mut().filter(|o| o.sr.fgen == g) { o.sr.searching = false; o.sr.fid = None; } return None }
                    let Some(o) = w.overlay.as_mut() else { return None };
                    match r {
                        Ok(v) => {
                            let hits: Vec<textfind::Hit> = serde_json::from_value(v["hits"].clone()).unwrap_or_default();
                            let next = v["next"].as_u64().unwrap_or(from as u64) as usize;
                            let s = &mut o.sr;
                            s.searched = v["searched"].as_u64().unwrap_or(0) as usize; s.truncated = v["truncated"] == true;
                            s.note = v["note"].as_str().map(str::to_string); s.ferr = v["error"].as_str().map(str::to_string);
                            if s.first_ms.is_none() && v["total"].as_u64().unwrap_or(0) > 0 { s.first_ms = v["first_ms"].as_u64(); }
                            let done = v["done"] == true;
                            let dirty = s.dirty.clone();
                            let hits: Vec<textfind::Hit> = hits.into_iter().filter(|h| !dirty.contains(&h.path)).collect();
                            if done { o.sr.done = true; o.sr.searching = false; o.sr.fid = None; }
                            w.find_add(hits, cx);
                            Some((next, done))
                        }
                        Err(e) => { o.sr.ferr = Some(e); o.sr.searching = false; o.sr.done = true; o.sr.fid = None; w.redraw(OVER, cx); None }
                    }
                }).ok().flatten();
                let Some((next, done)) = go else {
                    // a newer search took over, another tab is shown, or the popup closed: this one stops where it runs
                    let d = dir.clone(); std::thread::spawn(move || textfind::cancel_any(&d, id)); return
                };
                from = next;
                if done { return }
                cx.background_executor().timer(std::time::Duration::from_millis(70)).await;
            }
        }).detach();
    }
    /// What the search needs (when `g` is still the search asked for): where, the options, open files with unsaved edits.
    fn find_args(&mut self, g: u64, cx: &mut Context<Self>) -> Option<(String, textfind::Opts, Vec<(String, String)>)> {
        let q = self.query_text(cx);
        let root = self.project().map(|p| p.root.clone())?;
        let o = self.overlay.as_ref().filter(|o| o.sr.fgen == g && o.tab == "text")?;
        let dir = o.scope.clone().unwrap_or(root);
        let (case, word, regex, _) = opts();
        let mask = textfind::clean_mask(&o.sr.mask.as_ref().map(|m| m.read(cx).value().to_string()).unwrap_or_else(|| opts().3));
        let replace = o.sr.replacing.then(|| o.sr.with.as_ref().map(|m| m.read(cx).value().to_string()).unwrap_or_default());
        // (a folder of the project searched: its libraries too, as before)
        let sc = self.search_scope(o.include || o.scope.is_some());
        let opts = textfind::Opts { q, case, word, regex, mask, include: sc.old_flag(), scope: Some(sc), preserve: PRESERVE.with(|p| p.get()), replace, multiline: false };
        let pre = format!("{dir}/");
        let dirty: Vec<(String, String)> = self.editors.docs.keys().filter(|p| p.starts_with(&pre) && self.editors.is_dirty(p, cx)).filter_map(|p| self.editors.docs.get(p).map(|d| (p.clone(), d.state.read(cx).value().to_string()))).collect();
        let names: HashSet<String> = dirty.iter().map(|d| d.0.clone()).collect();
        if let Some(o) = self.overlay.as_mut() { o.sr.dirty = names; }
        Some((dir, opts, dirty))
    }
    /// New matches: added, and the rows made again (grouped by file, in the order files were found).
    fn find_add(&mut self, hits: Vec<textfind::Hit>, cx: &mut Context<Self>) {
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let Some(o) = self.overlay.as_mut() else { return };
        let s = &mut o.sr;
        if hits.is_empty() && !s.rows.is_empty() { self.redraw(OVER, cx); return }
        // Replace in Files never changes a file that may hold secrets unless the user ticks it (searched all the same)
        for h in &hits { if textfind::secret_looking(&h.path) && s.secret_seen.insert(h.path.clone()) { s.off_files.insert(h.path.clone()); } }
        s.hits.extend(hits);
        let mut order: Vec<&str> = vec![]; let mut by: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, h) in s.hits.iter().enumerate() { by.entry(h.path.as_str()).or_insert_with(|| { order.push(h.path.as_str()); vec![] }).push(i); }
        s.nfiles = order.len();
        let mut rows = Vec::with_capacity(s.hits.len() + order.len());
        for p in order {
            let list = &by[p];
            let rel = p.strip_prefix(&format!("{root}/")).unwrap_or(p).to_string();
            rows.push(Row { kind: "group", title: rel.rsplit('/').next().unwrap_or(&rel).to_string(), sub: rel.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default(), path: Some(p.to_string()), count: list.len(), ..Default::default() });
            for &i in list { let h = &s.hits[i]; rows.push(Row { kind: "text", title: h.text.clone(), sub: format!("{}:{}", h.line, h.col), path: Some(h.path.clone()), line: Some(h.line), col: Some(h.col), len: h.len, hit: Some(i), end: h.end, ..Default::default() }); }
        }
        s.rows = rows;
        // the first match is selected (not its file's heading)
        if o.sel == 0 && o.sr.rows.len() > 1 && !o.sr.picked { o.sel = 1; }
        self.redraw(OVER, cx);
    }
    /// A Find in Files option changed (a tap on it, or its key): the search runs again.
    pub fn find_toggle(&mut self, which: &str, cx: &mut Context<Self>) {
        if which == "preserve" { PRESERVE.with(|p| p.set(!p.get())); }
        set_opts(|o| match which { "case" => o.0 = !o.0, "word" => o.1 = !o.1, "regex" => o.2 = !o.2, _ => {} });
        self.find_later(cx);
    }
    /// What Search Everywhere and Find in Files look at: Include libraries (the popup's box), and Settings' "Skip
    /// files listed in .gitignore" (the destination applies both).
    pub fn search_scope(&self, libs: bool) -> findex::Scope { findex::Scope { libs, gitignore: self.saved.settings.search_skip_gitignored } }
    /// Replace in Files on or off (⌘⇧R opens it on).
    pub fn find_replace_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(o) = self.overlay.as_mut() { o.sr.replacing = on; o.tab = "text".into(); }
        self.find_later(cx);
    }
    /// Replace All: every match left on. Open files change in their editor (one undo there; saved like any edit);
    /// the others where the project is, checked against the file as it is then.
    pub fn find_replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.overlay.as_ref() else { return };
        if !o.sr.done { self.flash("Wait for the search to finish first", cx); return }
        let root = o.scope.clone().or_else(|| self.project().map(|p| p.root.clone())).unwrap_or_default();
        let mut by: Vec<(String, Vec<textfind::Edit>)> = vec![];
        let mut long = 0usize;
        for (i, h) in o.sr.hits.iter().enumerate() {
            if o.sr.off_hits.contains(&i) || o.sr.off_files.contains(&h.path) { continue }
            // a match too long to carry (over 4 KB): listed, never replaced
            if h.long { long += 1; continue }
            let Some(e) = textfind::Edit::of(h) else { continue };
            match by.iter_mut().find(|x| x.0 == h.path) { Some(x) => x.1.push(e), None => by.push((h.path.clone(), vec![e])) }
        }
        let long_note = if long == 0 { String::new() } else { format!(" · {long} match{} too long to replace (over 4 KB), left as {}", if long == 1 { "" } else { "es" }, if long == 1 { "it is" } else { "they are" }) };
        if by.is_empty() { self.flash(&format!("Nothing to replace{long_note}"), cx); return }
        let (mut n, mut files) = (0usize, 0usize);
        let mut far = vec![];
        for (p, edits) in by {
            let Some(st) = self.editors.docs.get(&p).map(|d| d.state.clone()) else { far.push((p, edits)); continue };
            let text = st.read(cx).value().to_string();
            let (new, k, _, span) = textfind::apply_text(&text, &edits);
            if let Some(span) = span {
                // one edit over the changed part: one undo in that editor
                let mid = new[span.start..span.end + new.len() - text.len()].to_string();
                st.update(cx, |s, cx| { let c = s.cursor(); s.set_selected_range(span.clone(), cx); s.replace(mid, window, cx); let c = c.min(s.text().len()); s.set_selected_range(c..c, cx); });
                n += k; files += 1;
            }
        }
        self.overlay = None;
        if far.is_empty() { self.flash(&format!("Replaced {n} match{} in {files} open file{} (⌘Z in a file undoes it there){long_note}", if n == 1 { "" } else { "es" }, if files == 1 { "" } else { "s" }), cx); return }
        self.flash("Replacing…", cx);
        cx.spawn(async move |w, cx| {
            let r = { let d = root.clone(); cx.background_executor().spawn(async move { textfind::replace_any(&d, far) }).await };
            let _ = w.update(cx, |w, cx| {
                match r {
                    Ok(v) => {
                        let (k, f) = (v["replaced"].as_u64().unwrap_or(0) as usize + n, v["in_files"].as_u64().unwrap_or(0) as usize + files);
                        let failed: Vec<String> = v["files"].as_array().into_iter().flatten().filter(|x| x["error"].is_string() || x["skipped"].as_u64().unwrap_or(0) > 0).map(|x| format!("{}: {}", x["path"].as_str().unwrap_or("").rsplit('/').next().unwrap_or(""), x["error"].as_str().unwrap_or("changed meanwhile, left as it is"))).collect();
                        let text = format!("Replaced {k} match{} in {f} file{}{}{long_note}", if k == 1 { "" } else { "es" }, if f == 1 { "" } else { "s" }, if failed.is_empty() { String::new() } else { format!(" · not replaced: {}", failed.join(", ").chars().take(160).collect::<String>()) });
                        match v["token"].as_u64() { Some(t) => w.flash_with_undo(&text, crate::ui::shell::Undo::Replace(root.clone(), t), cx), None => w.flash(&text, cx) }
                        w.refresh_git(); w.review_nonce += 1;
                    }
                    Err(e) => w.flash(&e.chars().take(160).collect::<String>(), cx),
                }
                cx.notify();
            });
        }).detach();
    }
    /// Undo of a Replace in Files (the files it changed on disk; open files have their own ⌘Z).
    pub fn find_undo(&mut self, root: String, token: u64, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |w, cx| {
            let r = cx.background_executor().spawn(async move { textfind::undo_any(&root, token) }).await;
            let _ = w.update_in(cx, |w, window, cx| {
                match r { Ok(v) => { let ch = v["changed"].as_array().map(|a| a.len()).unwrap_or(0); w.flash(&format!("Put back {} file{}{}", v["restored"], if v["restored"] == 1 { "" } else { "s" }, if ch > 0 { format!(" ({ch} changed again since: left as they are)") } else { String::new() }), cx); } Err(e) => w.flash(&e, cx) }
                w.editors.reload_clean(window, cx); w.big_instead(window, cx); w.refresh_git(); cx.notify();
            });
        }).detach();
    }

    // ------------------------------------------------------------------ the popup
    pub fn search_tab(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        // in Find in Files' other boxes Tab moves between the boxes
        if let Some(o) = self.overlay.as_ref() {
            let boxes: Vec<Entity<InputState>> = o.input.iter().chain(o.sr.mask.iter()).chain(o.sr.with.iter().filter(|_| o.sr.replacing)).cloned().collect();
            if o.tab == "text" && boxes.len() > 1 {
                if let Some(i) = boxes.iter().position(|b| gpui_kit::Focusable::focus_handle(b.read(cx), cx).is_focused(window)) {
                    if i > 0 || !next { let j = (i + if next { 1 } else { boxes.len() - 1 }) % boxes.len(); boxes[j].update(cx, |s, cx| s.focus(window, cx)); return }
                    boxes[1].update(cx, |s, cx| s.focus(window, cx)); return
                }
            }
        }
        if let Some(o) = self.overlay.as_mut() { let i = TABS.iter().position(|t| t.0 == o.tab).unwrap_or(0); o.tab = TABS[(i + if next { 1 } else { TABS.len() - 1 }) % TABS.len()].0.to_string(); o.sel = 0; o.sr.rows.clear(); o.sr.fixed_rows = None; }
        self.search_query(cx);
    }
    fn find_input(&mut self, which: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<InputState>> {
        let o = self.overlay.as_ref()?;
        if let Some(i) = if which == "mask" { o.sr.mask.clone() } else { o.sr.with.clone() } { return Some(i) }
        let init = if which == "mask" { textfind::clean_mask(&opts().3) } else { String::new() };
        let inp = cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder(if which == "mask" { "File mask: *.php, !vendor/**" } else { "Replace with ($1 for a group with Regex)" }); s.set_value(init, window, cx); s });
        let w2 = which.to_string();
        let sub = cx.subscribe(&inp, move |w: &mut Workspace, st, ev: &InputEvent, cx| { if let InputEvent::Change = ev { if w2 == "mask" { let v = textfind::clean_mask(&st.read(cx).value()); set_opts(|o| o.3 = v); } w.find_later(cx); } });
        let o = self.overlay.as_mut()?;
        if which == "mask" { o.sr.mask = Some(inp.clone()); } else { o.sr.with = Some(inp.clone()); }
        o._subs.push(sub);
        Some(inp)
    }

    pub fn search_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // a fixed list (Find Usages, implementations) put in by the language features: made into rows once
        if let Some(o) = self.overlay.as_mut() { if o.fixed && o.tab == "text" && o.sr.fixed_rows != Some(o.hits.len()) {
            let root = self.saved.active_id.as_ref().and_then(|id| self.saved.projects.iter().find(|p| &p.id == id)).map(|p| p.root.clone()).unwrap_or_default();
            o.sr.rows = o.hits.iter().map(|h| { let p = h["path"].as_str().unwrap_or(""); Row { kind: "fixed", title: h["text"].as_str().unwrap_or("").into(), sub: format!("{}:{}", p.strip_prefix(&format!("{root}/")).unwrap_or(p), h["line"]), path: Some(p.to_string()), line: h["line"].as_u64().map(|x| x as u32), col: h["col"].as_u64().map(|x| x as u32), ..Default::default() } }).collect();
            o.sr.fixed_rows = Some(o.hits.len()); o.sr.pending = false; o.sel = 0;
        } }
        let (is_text, replacing, fixed) = self.overlay.as_ref().map(|o| (o.tab == "text", o.sr.replacing, o.fixed)).unwrap_or_default();
        let mask = if is_text && !fixed { self.find_input("mask", window, cx) } else { None };
        let with = if is_text && replacing && !fixed { self.find_input("with", window, cx) } else { None };
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let o = self.overlay.as_ref().unwrap();
        let (tab, inp, inc) = (o.tab.clone(), o.input.clone().unwrap(), o.include);
        let s = &o.sr;
        let q = inp.read(cx).value().to_string();
        let tabs = TABS.map(|(id, name)| div().id(SharedString::from(format!("stab-{id}"))).relative().child(probe(format!("srtab-{id}"))).px(px(12.)).h(px(30.)).flex().items_center().rounded(px(8.)).text_size(px(13.)).when(id == tab, |d| d.bg(t.chip).text_color(t.tx)).when(id != tab, |d| d.text_color(t.mu).hover(|s| s.text_color(t.tx))).child(name)
            .on_click(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { o.tab = id.to_string(); o.sel = 0; o.sr.rows.clear(); o.sr.fixed_rows = None; } w.search_query(cx); w.redraw(OVER, cx); })));
        let n = s.rows.len();
        // what the list says when it has no rows: working, an error, or truly nothing
        let empty: Option<String> = (n == 0).then(|| {
            if is_text && !fixed {
                if let Some(e) = &s.ferr { e.clone() } else if q.is_empty() { "Type what to find".into() } else if q.chars().count() < 2 { "Type at least 2 characters".into() } else if s.searching || !s.done { format!("Searching… {} files", s.searched) } else { "No results".into() }
            } else if let Some(e) = &s.err { e.clone() }
            else if s.state == "indexing" { if s.count > 0 { format!("Indexing the project… {} files", s.count) } else { "Indexing the project…".into() } }
            else if s.pending { "Searching…".into() }
            else if s.syms_state == "indexing" && matches!(tab.as_str(), "classes" | "symbols") { "Indexing symbols…".into() }
            else { "No results".into() }
        });
        let empty_err = n == 0 && (s.err.is_some() || (is_text && s.ferr.is_some()));
        let tt = *t;
        let list_h = (n as f32 * ROW_H + 12.).min(f32::from(ov_max(620.)) - if is_text { 230. } else { 170. }).max(ROW_H + 12.);
        let list = gpui_kit::uniform_list("sr-list", n, cx.processor(move |w: &mut Workspace, range: std::ops::Range<usize>, _window, cx| {
            let Some(o) = w.overlay.as_ref() else { return vec![] };
            let (sel, rep) = (o.sel, o.sr.replacing && o.tab == "text" && !o.fixed);
            range.filter_map(|i| o.sr.rows.get(i).cloned().map(|r| (i, r))).map(|(i, r)| {
                let off = r.hit.is_some_and(|h| o.sr.off_hits.contains(&h)) || r.path.as_ref().is_some_and(|p| o.sr.off_files.contains(p));
                let hit = r.hit.and_then(|h| o.sr.hits.get(h)).cloned();
                Self::search_row(&tt, i, r, sel, rep, off, hit, cx)
            }).collect()
        })).h(px(list_h)).px(px(8.)).py(px(6.));
        let (c_on, w_on, r_on, mask_now) = opts();
        // (the mask as its box holds it: that is what the search uses)
        let mask_now = textfind::clean_mask(&s.mask.as_ref().map(|m| m.read(cx).value().to_string()).unwrap_or(mask_now));
        // (0.10.1) filters kept from an earlier search (they stay until Tern restarts): said when nothing is found
        let filters: Vec<String> = [(c_on, "Aa".to_string()), (w_on, "W".to_string()), (r_on, ".*".to_string()), (!mask_now.trim().is_empty(), mask_now.trim().to_string())].into_iter().filter(|x| x.0).map(|x| x.1).collect();
        // Settings → Editor → "Skip files listed in .gitignore" hides results too: said with them (changed in Settings)
        let skip_gi = self.saved.settings.search_skip_gitignored;
        let chip = |id: &'static str, label: &'static str, tip: &'static str, on: bool| div().id(id).relative().child(probe(id)).cursor_pointer().h(px(24.)).px(px(8.)).flex().items_center().rounded(px(6.)).text_size(px(12.5)).font_family(MONO)
            .when(on, |d| d.bg(t.blue.opacity(0.22)).text_color(t.tx)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover))).child(label)
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip).build(window, cx));
        let find_bar = (is_text && !fixed).then(|| div().flex().flex_col().gap(px(6.)).px(px(14.)).py(px(8.)).border_b_1().border_color(t.bd)
            .child(div().flex().items_center().gap(px(6.))
                .child(chip("find-case", "Aa", "Match Case (⌥C)", c_on).on_click(cx.listener(|w, _, _, cx| w.find_toggle("case", cx))))
                .child(chip("find-word", "W", "Words (⌥W)", w_on).on_click(cx.listener(|w, _, _, cx| w.find_toggle("word", cx))))
                .child(chip("find-regex", ".*", "Regex (⌥X)", r_on).on_click(cx.listener(|w, _, _, cx| w.find_toggle("regex", cx))))
                .child(div().flex_1().min_w(px(120.)).children(mask.map(|m| Input::new(&m).small())))
                .child(chip("find-replace", "Replace", "Replace in Files (⌘⇧R)", replacing).font_family(".SystemUIFont").on_click(cx.listener(move |w, _, _, cx| w.find_replace_mode(!replacing, cx)))))
            .when_some(with, |d, wi| d.child(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().child(Input::new(&wi).small()))
                .child(chip("find-preserve", "AB", "Preserve case (⌥P): User → Account, USER → ACCOUNT", PRESERVE.with(|p| p.get())).on_click(cx.listener(|w, _, _, cx| w.find_toggle("preserve", cx))))
                .child(primary(t).id("find-replace-all").relative().child(probe("find-replace-all")).child(format!("Replace All ({})", s.hits.iter().enumerate().filter(|(i, h)| !s.off_hits.contains(i) && !s.off_files.contains(&h.path)).count())).on_click(cx.listener(|w, _, window, cx| w.find_replace_all(window, cx)))))));
        let status: String = if is_text && !fixed {
            if s.ferr.is_some() && n > 0 { s.ferr.clone().unwrap_or_default() }
            else if s.searching || (!s.done && !q.is_empty()) { format!("Searching… {} files", s.searched) }
            else if s.hits.is_empty() { String::new() }
            else { format!("{}{} match{} in {} file{}", if s.truncated { "first " } else { "" }, s.hits.len(), if s.hits.len() == 1 { "" } else { "es" }, s.nfiles, if s.nfiles == 1 { "" } else { "s" }) }
        } else if s.state == "indexing" { "Indexing…".into() }
        else if s.syms_state == "indexing" && tab != "files" && tab != "recent" && tab != "actions" { "Indexing symbols…".into() }
        else if s.capped { format!("over {} files: read from disk", crate::ui::files::fmt_n(s.count)) } else if s.syms_capped { format!("symbols: the first {} (the limit)", findex::MAX_SYMS) } else { String::new() };
        let note = s.note.clone(); let ask = s.ask.clone();
        div().w(fit_w(780.)).max_h(ov_max(640.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .when(is_text, |d| d.key_context("FindInFiles"))
            .on_action(cx.listener(|w, _: &FindCase, _, cx| w.find_toggle("case", cx))).on_action(cx.listener(|w, _: &FindWords, _, cx| w.find_toggle("word", cx))).on_action(cx.listener(|w, _: &FindRegex, _, cx| w.find_toggle("regex", cx))).on_action(cx.listener(|w, _: &FindPreserveCase, _, cx| { if w.overlay.as_ref().is_some_and(|o| o.sr.replacing) { w.find_toggle("preserve", cx); } }))
            .child(div().h(px(52.)).flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("search", 18., t.blue))
                .when_some(o.scope.clone(), |d, sc| d.child(div().id("scopechip").flex().items_center().gap(px(5.)).px(px(8.)).h(px(24.)).rounded(px(7.)).bg(t.chip).text_size(px(12.5)).text_color(t.mu).child(icon("folder", 12., t.mu)).child(sc.strip_prefix(&format!("{root}/")).unwrap_or(&sc).to_string()).child(icon("x", 11., t.mu)).on_click(cx.listener(|w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { o.scope = None; o.fixed = false; o.sr.fixed_rows = None; } w.search_query(cx); w.redraw(OVER, cx); }))))
                .child(div().flex_1().min_w_0().child(Input::new(&inp).appearance(false))))
            .child(div().flex().gap(px(4.)).px(px(10.)).py(px(6.)).border_b_1().border_color(t.bd).children(tabs))
            .children(find_bar)
            .when_some(note, |d, nt| d.child(div().px(px(16.)).py(px(6.)).flex().items_center().gap(px(10.)).text_size(px(12.5)).text_color(t.amber).child(div().flex_1().min_w_0().relative().child(probe("sr-note")).child(nt))
                .when_some(ask, |d, (label, f)| d.child(ghost(t).id("sr-ask").relative().child(probe("sr-ask")).flex_none().child(label).on_click(cx.listener(move |w, _, window, cx| { w.overlay = None; f(w, window, cx); cx.notify(); }))))))
            .child(match empty {
                Some(e) => div().id("sr-empty").relative().child(probe("sr-empty")).p(px(14.)).min_h(px(48.)).flex().items_center().gap(px(8.)).text_color(if empty_err { t.red } else { t.mu })
                    .when(e.starts_with("Searching") || e.starts_with("Indexing"), |d| d.child(spin(13., t.mu)))
                    .child(e.clone())
                    .when(is_text && !fixed && e == "No results" && skip_gi, |d| d.child(div().relative().child(probe("find-skipgi")).text_color(t.amber).child(".gitignore files skipped (Settings → Editor)")))
                    .when(is_text && !fixed && e == "No results" && !filters.is_empty(), |d| d.child(div().relative().child(probe("find-filters")).text_color(t.amber).child(format!("with {}", filters.join(" · "))))
                        .child(div().id("find-clear").relative().child(probe("find-clear")).cursor_pointer().h(px(24.)).px(px(8.)).flex().items_center().rounded(px(6.)).bg(t.chip).text_color(t.tx).text_size(px(12.5)).child("Clear")
                            .on_click(cx.listener(|w, _, window, cx| { set_opts(|o| { o.0 = false; o.1 = false; o.2 = false; o.3.clear(); }); if let Some(m) = w.overlay.as_ref().and_then(|o| o.sr.mask.clone()) { m.update(cx, |s, cx| s.set_value("", window, cx)); } w.find_later(cx); }))))
                    .into_any_element(),
                None => list.into_any_element(),
            })
            .child(div().flex().flex_wrap().items_center().gap(px(16.)).px(px(14.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(12.5)).text_color(t.mu)
                .child(div().flex().gap(px(4.)).child(kbd(t, "↑↓")).child("navigate")).child(div().flex().gap(px(4.)).child(kbd(t, "⏎")).child("open")).child(div().flex().gap(px(4.)).child(kbd(t, "⇥")).child("next tab")).child(div().flex_1())
                .when(!status.is_empty(), |d| d.child(div().id("sr-status").relative().child(probe("sr-status")).child(status)))
                .child(div().id("sr-inc").relative().child(probe("sr-inc")).flex().items_center().gap(px(6.)).cursor_pointer().child(div().size(px(14.)).rounded(px(3.)).border_1().border_color(t.bd2).when(inc, |d| d.bg(t.blue))).child("Include libraries")
                    .tooltip({ let k = self.search_keys_label(); move |window, cx| gpui_component::tooltip::Tooltip::new(format!("Also the project's dependency folders: node_modules, vendor, .venv, Pods ({k} again)")).build(window, cx) })
                    .on_click(cx.listener(|w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { o.include = !o.include; } w.search_query(cx); w.redraw(OVER, cx); }))))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn search_row(t: &Theme, i: usize, r: Row, sel: usize, rep: bool, off: bool, hit: Option<textfind::Hit>, cx: &mut Context<Self>) -> AnyElement {
        let glyph = |k: &str| match k { "class" | "record" => "C", "interface" => "I", "trait" => "T", "enum" => "E", "struct" => "S", "type" => "T", "mod" => "M", "function" | "method" => "ƒ", "constant" => "K", "property" => "P", "endpoint" => "⇄", "macro" => "#", _ => "•" };
        let id = SharedString::from(format!("sr-{i}"));
        let base = div().id(id.clone()).relative().child(probe(id.to_string())).h(px(ROW_H - 2.)).flex().items_center().gap(px(10.)).px(px(12.)).rounded(px(9.)).when(i == sel, |d| d.bg(t.sel))
            .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(o) = w.overlay.as_mut() { if o.sel != i { o.sel = i; w.redraw(OVER, cx); } } }));
        let check = |key: String, on: bool| div().id(SharedString::from(key.clone())).relative().child(probe(key)).size(px(16.)).flex_none().rounded(px(4.)).border_1().border_color(t.bd2).flex().items_center().justify_center().when(on, |d| d.bg(t.blue).child(icon("check", 11., t.on_clay)));
        let r2 = r.clone();
        let el = match r.kind {
            "group" => { let p = r.path.clone().unwrap_or_default(); let p2 = p.clone();
                base.child(file_badge(&p, 22.)).child(div().font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(r.title.clone())).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.5)).text_color(t.fa).child(r.sub.clone()))
                    .when(rep && off && textfind::secret_looking(&p), |d| d.child(div().flex_none().text_size(px(11.5)).text_color(t.amber).child("may hold secrets: tick to replace")))
                    .child(div().text_size(px(12.)).text_color(t.mu).child(format!("{}", r.count)))
                    .when(rep, |d| d.child(check(format!("sr-file-{i}"), !off).on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); if let Some(o) = w.overlay.as_mut() { if !o.sr.off_files.remove(&p2) { o.sr.off_files.insert(p2.clone()); } } w.redraw(OVER, cx); }))))
                    .on_click(cx.listener(move |w, _, window, cx| { let p = p.clone(); w.overlay = None; w.open_file(&p, window, cx); }))
                    .into_any_element() }
            "text" => { let h = hit.unwrap_or_else(|| textfind::Hit { text: r.title.clone(), ..Default::default() });
                let chars: Vec<char> = h.text.chars().collect();
                let (a, b) = ((h.hl[0] as usize).min(chars.len()), (h.hl[1] as usize).min(chars.len()));
                let (pre, mid, post): (String, String, String) = (chars[..a].iter().collect(), chars[a..b].iter().collect(), chars[b..].iter().collect());
                let hi = r.hit.unwrap_or(0);
                base.pl(px(40.)).child(div().w(px(54.)).flex_none().text_size(px(12.)).text_color(t.fa).font_family(MONO).child(format!("{}", h.line)))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().flex().font_family(MONO).text_size(px(13.))
                        .child(div().flex_none().child(pre))
                        .child(match (&h.new, rep) {
                            (Some(new), true) => div().flex_none().flex().child(div().bg(t.del_bg).line_through().child(mid)).child(div().bg(t.add_bg).text_color(t.add_text).child(new.replace('\n', "↵"))).into_any_element(),
                            _ => div().flex_none().bg(t.amber.opacity(0.28)).rounded(px(3.)).child(mid).into_any_element(),
                        })
                        .child(div().flex_none().child(post)))
                    // a match over several lines: its first line, and how many more it takes
                    .when_some(h.end.filter(|e| e[0] > h.line), |d, e| { let more = e[0] - h.line; d.child(div().id(SharedString::from(format!("sr-ml-{i}"))).relative().child(probe(format!("sr-ml-{i}"))).flex_none().px(px(6.)).h(px(18.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_size(px(11.5)).text_color(t.mu).child(format!("↵ +{more} line{}", if more == 1 { "" } else { "s" }))
                        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(format!("This match goes on for {more} more line{}", if more == 1 { "" } else { "s" })).build(window, cx))) })
                    .when(rep, |d| d.child(check(format!("sr-hit-{i}"), !off).on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); if let Some(o) = w.overlay.as_mut() { if !o.sr.off_hits.remove(&hi) { o.sr.off_hits.insert(hi); } } w.redraw(OVER, cx); }))))
                    .on_click(cx.listener(move |w, _, window, cx| w.search_run(r2.clone(), window, cx)))
                    .into_any_element() }
            _ => base.child(match r.kind { "file" | "fixed" => file_badge(r.path.as_deref().unwrap_or(""), 22.).into_any_element(), "sym" => div().w(px(22.)).h(px(16.)).rounded(px(5.)).bg(t.sel).text_color(t.blue).text_size(px(10.)).font_weight(FontWeight::BOLD).flex().items_center().justify_center().child(glyph(&r.sk)).into_any_element(), _ => icon("term", 16., t.blue).into_any_element() })
                // the typed letters bold (a file's: in its name and its folder; places counted in its path)
                .child(div().max_w(gpui_kit::relative(0.6)).overflow_hidden().whitespace_nowrap().text_ellipsis().when(r.kind == "fixed", |d| d.font_family(MONO).text_size(px(13.)))
                    .child(hl_text(&r.title, &r.hl, if r.kind == "file" && !r.sub.is_empty() { r.sub.chars().count() + 1 } else { 0 }, t)))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.5)).text_color(t.fa).child(hl_text(&r.sub, if r.kind == "file" { &r.hl } else { &[] }, 0, t)))
                .when(!r.keys.is_empty(), |d| d.child(kbd(t, r.keys.clone())))
                .on_click(cx.listener(move |w, _, window, cx| { if let Some(o) = w.overlay.as_mut() { o.sr.picked = true; } w.search_run(r2.clone(), window, cx); }))
                .into_any_element(),
        };
        el
    }
}

