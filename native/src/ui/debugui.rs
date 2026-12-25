//! (0.9.1) Debugging in the window: the Debug panel at the bottom (a toolbar with Continue / Pause, Step Over, Step Into, Step Out, Restart, Stop; Threads and Call Stack;
//! Variables with Watch; Breakpoints; the Debug Console), breakpoints in the editor's gutter (a click toggles one;
//! right-click or a long press: condition, hit count, logpoint), the line it stopped at highlighted, a variable's value
//! when the pointer rests on it while stopped, and the debug actions of the keymap.
//!
//! The window only shows: the session, its breakpoints and everything it knows live where the project is
//! (core/dap.rs, here or on the other machine through its link). A local project's changes arrive as they happen
//! (dap::on_change); a remote one's through a long poll on a thread of its own while the project is open.
#[allow(unused_imports)] use crate::ui::parts::{BARS, CENTER, DEBUG, OVER};
use crate::core::dap::{self, Line, State, Var};
use crate::core::dap_adapters::{self as ad, Config};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::lspui::Jump;
use crate::ui::shell::Workspace;
use gpui_component::input::{EditorState, GutterColumn, HoverProvider, Input, InputEvent, InputHitArea, InputState, LineDecoration, LineDecorationCollection, LineDecorationProvider, Rope, RopeExt};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, Context, Entity, EntityId, FontWeight, Hsla, Pixels, Point, SharedString, Subscription, Task, Window};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The keymap's debug actions (core/keymap.rs), handled here.
pub const ACTIONS: &[&str] = &["Debug", "Resume", "Pause", "StepOver", "StepInto", "StepOut", "Stop", "Rerun", "ToggleLineBreakpoint", "EvaluateExpression", "ActivateDebugToolWindow", "Tern.DebugAddConfig"];
pub fn is_debug_action(id: &str) -> bool { ACTIONS.contains(&id) }

/// What the editors' gutters draw: each file's breakpoints (line, kind) and the line the session stopped at.
#[derive(Default)]
struct GutterView { bps: HashMap<String, Vec<(u32, u8)>>, at: Option<(String, u32)>, stopped: HashSet<String>, colors: Option<(Hsla, Hsla, Hsla)> }
const BP: u8 = 0; const BP_COND: u8 = 1; const BP_LOG: u8 = 2; const BP_OFF: u8 = 3; const BP_UNBOUND: u8 = 4;

/// A breakpoint being edited: its condition, hit count and log message (where the card shows).
pub struct BpEdit { pub path: String, pub line: u32, pub at: Point<Pixels>, pub cond: Entity<InputState>, pub hit: Entity<InputState>, pub log: Entity<InputState> }

pub struct DebugUi {
    /// the Debug panel is shown, and its height
    pub shown: bool, pub h: f32,
    pub tab: &'static str,
    /// each project's debugging as the machine that has it said last (paths as this window names them)
    pub st: HashMap<String, State>,
    /// each project's Debug Console: where it starts, its lines
    pub console: HashMap<String, (u64, Vec<Line>)>,
    /// each project's configurations (for the file they were read for), and the one picked
    pub configs: HashMap<String, (Option<String>, Vec<Config>, Option<String>)>,
    pub chosen: HashMap<String, String>,
    pub picker: bool,
    /// variables opened (by their path of names: they stay open from one stop to the next), scopes closed
    pub open: HashSet<String>, pub closed: HashSet<String>,
    pub watch_in: Option<Entity<InputState>>, pub console_in: Option<Entity<InputState>>,
    pub edit: Option<BpEdit>,
    /// the gutter's menu: (file, line, where)
    pub menu: Option<(String, u32, Point<Pixels>)>,
    /// a press in the gutter (a long one opens the menu, as a right-click does)
    press: Option<(String, u32, std::time::Instant)>,
    subs: Vec<Subscription>,
    /// roots whose debugging changed here (dap::on_change), and remote states from their long polls
    changed: Arc<Mutex<HashSet<String>>>,
    remote_in: Arc<Mutex<Vec<(String, Result<State, String>)>>>,
    pollers: HashMap<String, Arc<AtomicBool>>,
    fetching: HashSet<String>, again: HashSet<String>,
    wake: Option<futures::channel::mpsc::UnboundedSender<()>>,
    gutter: Rc<RefCell<GutterView>>,
    pub(crate) colls: HashMap<EntityId, LineDecorationCollection>,
    hovers: HashMap<EntityId, Rc<dyn HoverProvider>>,
    /// the stop the editor was taken to already (once per stop)
    jumped: Option<(String, u64)>,
    loading: HashSet<(String, i64)>,
    pub err: Option<String>,
    /// (0.9.1) a project whose state could not be read (an older Tern on its machine, no link): when to ask again and
    /// how many times it failed (asked again later and later, never every frame)
    pub retry: HashMap<String, (std::time::Instant, u32)>,
    /// the Debug Console's list (only the rows in view are drawn), and how many rows it had when last drawn
    con_scroll: gpui_kit::UniformListScrollHandle, con_drawn: std::cell::Cell<usize>,
}
impl Default for DebugUi {
    fn default() -> Self {
        DebugUi { shown: false, h: 300., tab: "debugger", st: HashMap::new(), console: HashMap::new(), configs: HashMap::new(), chosen: HashMap::new(), picker: false, open: HashSet::new(), closed: HashSet::new(), watch_in: None, console_in: None, edit: None, menu: None, press: None, subs: vec![],
            changed: Default::default(), remote_in: Default::default(), pollers: HashMap::new(), fetching: HashSet::new(), again: HashSet::new(), wake: None, gutter: Default::default(), colls: HashMap::new(), hovers: HashMap::new(), jumped: None, loading: HashSet::new(), err: None, retry: HashMap::new(), con_scroll: Default::default(), con_drawn: Default::default() }
    }
}

/// The gutter of one editor: its file's breakpoints and the stopped line.
struct BpGutter { path: String, view: Rc<RefCell<GutterView>> }
impl LineDecorationProvider for BpGutter {
    fn line_decorations(&self, rows: std::ops::Range<usize>, _: &App) -> Vec<LineDecoration> {
        let v = self.view.borrow();
        let Some((red, gray, amber)) = v.colors else { return vec![] };
        let mut out = vec![];
        if let Some(list) = v.bps.get(&self.path) {
            for (line, kind) in list {
                let row = line.saturating_sub(1) as usize; if !rows.contains(&row) { continue }
                let (icon, c) = match *kind { BP_COND => ("tern/dbg-bpcond.svg", red), BP_LOG => ("tern/dbg-bplog.svg", red), BP_OFF => ("tern/dbg-bpoff.svg", gray), BP_UNBOUND => ("tern/dbg-bpoff.svg", red), _ => ("tern/dbg-bp.svg", red) };
                out.push(LineDecoration::new(row).with_gutter_icon(icon, c));
            }
        }
        if let Some((p, l)) = &v.at { if *p == self.path { let row = l.saturating_sub(1) as usize; if rows.contains(&row) { out.push(LineDecoration::new(row).with_background(amber.opacity(0.18)).with_gutter_icon("tern/dbg-at.svg", amber)); } } }
        out
    }
    fn has_gutter_icons(&self) -> bool { true }
}

/// While stopped: the value of what the pointer rests on (the debugger evaluates it), else the language server's hover.
struct DebugHover { inner: Option<Rc<dyn HoverProvider>>, root: String, view: Rc<RefCell<GutterView>> }
impl HoverProvider for DebugHover {
    fn hover(&self, text: &Rope, offset: usize, window: &mut Window, cx: &mut App) -> Task<anyhow::Result<Option<lsp_types::Hover>>> {
        let fallback = |s: &Self, window: &mut Window, cx: &mut App| s.inner.as_ref().map(|i| i.hover(text, offset, window, cx)).unwrap_or_else(|| Task::ready(Ok(None)));
        if !self.view.borrow().stopped.contains(&self.root) { return fallback(self, window, cx) }
        let Some(expr) = expr_at(text, offset) else { return fallback(self, window, cx) };
        let (tx, rx) = futures::channel::oneshot::channel();
        let (root, e2) = (self.root.clone(), expr.clone());
        std::thread::spawn(move || { let _ = tx.send(dap::call_any(&root, "eval", json!({"expr": e2, "context": "hover"}))); });
        let other = fallback(self, window, cx);
        cx.background_spawn(async move {
            match rx.await {
                Ok(Ok(v)) if v["value"].is_string() => Ok(Some(lsp_types::Hover { contents: lsp_types::HoverContents::Markup(lsp_types::MarkupContent { kind: lsp_types::MarkupKind::Markdown, value: format!("```\n{expr} = {}\n```{}", v["value"].as_str().unwrap_or(""), v["ty"].as_str().filter(|t| !t.is_empty()).map(|t| format!("\n{t}")).unwrap_or_default()) }), range: None })),
                _ => other.await,
            }
        })
    }
}
/// The expression under the pointer: a name with what it belongs to (`user.name`, `$this->id`, `self.items`).
pub fn expr_at(text: &Rope, offset: usize) -> Option<String> {
    let offset = offset.min(text.len());
    let line = text.offset_to_point(offset).row;
    let start = text.line_start_offset(line); let end = text.line_end_offset(line);
    let s = text.slice(start..end).to_string(); let at = offset - start;
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let i = chars.iter().position(|(b, _)| *b >= at).unwrap_or(chars.len());
    if i >= chars.len() || !word(chars[i].1) { return None }
    let mut r = i; while r + 1 < chars.len() && word(chars[r + 1].1) { r += 1; }
    let mut l = i;
    loop {
        while l > 0 && word(chars[l - 1].1) { l -= 1; }
        if l >= 1 && chars[l - 1].1 == '.' { l -= 1; continue }
        if l >= 2 && chars[l - 1].1 == '>' && chars[l - 2].1 == '-' { l -= 2; continue }
        break
    }
    let e: String = chars[l..=r].iter().map(|x| x.1).collect();
    let e = e.trim_start_matches(['.', '-', '>']).to_string();
    if e.is_empty() || e.chars().next().is_some_and(|c| c.is_ascii_digit()) || ["if", "for", "while", "return", "fn", "def", "let", "const", "function", "class", "import", "else", "true", "false", "null", "None"].contains(&e.as_str()) { return None }
    Some(e)
}

/// The gutter's clicks, for an editor anywhere in the window (core of editor.rs's editor_view): a click on the line
/// numbers or the breakpoint column toggles a breakpoint; right-click or a long press opens its menu.
pub fn gutter_events<E: InteractiveElement>(el: E, state: &Entity<EditorState>) -> E {
    let (s1, s2) = (state.clone(), state.clone());
    el.capture_any_mouse_down(move |e, window, cx| {
        let Some(row) = gutter_row(&s1, e.position, cx) else { return };
        let Some(ws) = cx.try_global::<crate::ui::shell::WsHandle>().and_then(|h| h.0.upgrade()) else { return };
        let (id, right, pos) = (s1.entity_id(), e.button == gpui_kit::MouseButton::Right, e.position);
        if e.button != gpui_kit::MouseButton::Left && !right { return }
        let took = ws.update(cx, |w, cx| w.debug_gutter_down(id, row, right, pos, window, cx));
        if took { cx.stop_propagation(); }
    }).capture_any_mouse_up(move |e, window, cx| {
        let row = gutter_row(&s2, e.position, cx);
        let Some(ws) = cx.try_global::<crate::ui::shell::WsHandle>().and_then(|h| h.0.upgrade()) else { return };
        let (id, pos) = (s2.entity_id(), e.position);
        let took = ws.update(cx, |w, cx| w.debug_gutter_up(id, row, pos, window, cx));
        if took { cx.stop_propagation(); }
    })
}
fn gutter_row(st: &Entity<EditorState>, pos: Point<Pixels>, cx: &App) -> Option<u32> {
    let hit = st.read(cx).hit_test(pos)?;
    match hit.area { InputHitArea::Gutter { column: Some(GutterColumn::Icons | GutterColumn::LineNumbers), .. } => hit.row.map(|r| r as u32 + 1), _ => None }
}

/// How often a window tells the machines it shows their projects (well inside dap's IDLE and FREE_AFTER).
const HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(300);
/// When to ask a machine again after its `n`-th failure: a machine whose Tern does not know debugging yet (older) in
/// 2 minutes, else 2, 4, 8… seconds up to a minute.
pub fn retry_after(n: u32, err: &str) -> std::time::Duration {
    if err.contains("does not know") || err.contains("Unknown") { return std::time::Duration::from_secs(120) }
    std::time::Duration::from_secs((1u64 << n.min(6)).min(60))
}
/// The Debug Console's rows: a line is one row, a long one several (cut every CON_WRAP characters), so the list's
/// rows are all one height and only those in view are drawn. (line, start byte, end byte)
const CON_WRAP: usize = 240;
// Tests: how many Debug Console rows were drawn.
#[cfg(test)] thread_local! { static CON_ROWS_DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
pub fn console_rows(lines: &[Line]) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        if l.text.len() <= CON_WRAP { out.push((i, 0, l.text.len())); continue }
        let mut st = 0; let mut n = 0;
        for (b, _) in l.text.char_indices() { if n == CON_WRAP { out.push((i, st, b)); st = b; n = 0; } n += 1; }
        out.push((i, st, l.text.len()));
    }
    out
}
fn short(path: &str) -> String { path.rsplit('/').next().unwrap_or(path).to_string() }
fn bp_kind(b: &dap::Bp) -> u8 { if !b.enabled { BP_OFF } else if b.verified == Some(false) { BP_UNBOUND } else if !b.log.is_empty() { BP_LOG } else if !b.cond.is_empty() || !b.hit.is_empty() { BP_COND } else { BP } }
fn status_text(st: &State) -> String {
    let Some(s) = &st.sess else { return "Not debugging".into() };
    match s.status.as_str() {
        "stopped" => {
            let why = match s.reason.as_str() { "breakpoint" | "function breakpoint" | "data breakpoint" => " on breakpoint".to_string(), "step" => " after a step".into(), "exception" => " on an exception".into(), "entry" => " at the start".into(), "pause" | "" => String::new(), r => format!(" ({r})") };
            format!("Paused{why}{}{}", s.at.as_ref().map(|(p, l)| format!(" · {}:{l}", short(p))).unwrap_or_default(), if s.text.is_empty() { String::new() } else { format!(" · {}", s.text) })
        }
        "running" => "Running".into(),
        "ended" => format!("Ended{}{}", s.exit.map(|c| format!(" (exit code {c})")).unwrap_or_default(), if s.text.is_empty() { String::new() } else { format!(" · {}", s.text) }),
        "failed" => format!("Could not start: {}", s.text.lines().next().unwrap_or("")),
        _ => if s.text.is_empty() { s.status.clone() } else { s.text.clone() },
    }
}

/// A row of the debugger's variables: a watch (by its place), the box for a new one, or a variable with its depth, its
/// path, whether it is open and whether it is a scope.
enum VarRow { Watch(usize), NewWatch, NotPaused, Var((usize, String, Option<Var>, bool, bool)) }

/// What an older Tern on another machine answers to a debug command it does not have, as what to do about it.
fn older_there(e: &str, machine: &str) -> String { if e.starts_with("Unknown debug op") { format!("Tern on {machine} is older: update it there") } else { e.to_string() } }

impl Workspace {
    pub fn dbg_root(&self) -> Option<String> { self.project().map(|p| p.root.clone()) }
    fn dbg_state(&self) -> Option<&State> { self.dbg.st.get(&self.dbg_root()?) }

    /// Every frame: the active project's debugging is known (a remote one's long poll runs), its files' gutters draw
    /// breakpoints, and a stopped session's hover is on.
    pub fn debug_tick(&mut self, cx: &mut Context<Self>) {
        if self.dbg.wake.is_none() {
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
            self.dbg.wake = Some(tx.clone());
            let (changed, wake) = (self.dbg.changed.clone(), tx);
            dap::on_change(move |root| { changed.lock().unwrap().insert(root.to_string()); if !cfg!(test) { let _ = wake.unbounded_send(()); } });
            if !cfg!(test) { cx.spawn(async move |w, cx| { use futures::StreamExt; while rx.next().await.is_some() { while rx.try_recv().is_ok() {} if w.update(cx, |w, cx| w.debug_pump(cx)).is_err() { break } } }).detach(); }
            // (0.9.1) every few minutes: the machine hears that this window shows its projects (a session shown is never
            // stopped as left alone; its console is kept)
            if !cfg!(test) { cx.spawn(async move |w, cx| loop { cx.background_executor().timer(HEARTBEAT).await; if w.update(cx, |w, _| w.debug_heartbeat()).is_err() { break } }).detach(); }
        }
        {
            let t = self.theme();
            self.dbg.gutter.borrow_mut().colors = Some((t.red, t.fa, t.amber));
        }
        // the poll of a project no longer open ends
        let open: HashSet<String> = self.saved.projects.iter().map(|p| p.root.clone()).collect();
        self.dbg.pollers.retain(|r, stop| { let keep = open.contains(r); if !keep { stop.store(true, Ordering::Relaxed); } keep });
        // (0.9.1) a project closed: what the window kept of it (its Debug Console's lines) is let go
        if self.dbg.st.len() + self.dbg.console.len() + self.dbg.retry.len() > 0 {
            self.dbg.st.retain(|r, _| open.contains(r)); self.dbg.console.retain(|r, _| open.contains(r)); self.dbg.configs.retain(|r, _| open.contains(r)); self.dbg.retry.retain(|r, _| open.contains(r));
        }
        // (0.15.0) its root and open tabs only (the whole project was copied at every frame)
        let Some((root, tabs)) = self.project().map(|p| (p.root.clone(), p.tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>())) else { return };
        // first look at a project: its breakpoints (and a session started by Claude or another device)
        // (a machine that could not answer: asked again later, never every frame)
        let due = self.dbg.retry.get(&root).is_none_or(|r| std::time::Instant::now() >= r.0);
        if !self.dbg.st.contains_key(&root) && !self.dbg.fetching.contains(&root) && due { self.debug_fetch(&root, cx); }
        if crate::core::remote::is_remote(&root) && !self.dbg.pollers.contains_key(&root) { self.debug_poll(&root); }
        // the gutters of this project's open files
        let stopped = self.dbg.gutter.borrow().stopped.contains(&root);
        let docs: Vec<(String, Entity<EditorState>)> = tabs.iter().filter_map(|t| self.editors.docs.get(t).map(|d| (t.clone(), d.state.clone()))).filter(|(path, _)| ad::lang_of_file(path).is_some()).collect();
        for (path, st) in docs {
            let id = st.entity_id();
            if !self.dbg.colls.contains_key(&id) {
                let prov = Rc::new(BpGutter { path: path.clone(), view: self.dbg.gutter.clone() });
                let c = st.update(cx, |s, cx| s.create_line_decorations_collection(prov, cx));
                self.dbg.colls.insert(id, c);
            }
            if stopped {
                let mine = self.dbg.hovers.get(&id).cloned();
                let cur = st.read(cx).lsp().hover_provider.clone();
                let ours = match (&mine, &cur) { (Some(m), Some(c)) => std::ptr::eq(Rc::as_ptr(m) as *const (), Rc::as_ptr(c) as *const ()), _ => false };
                if !ours {
                    let h: Rc<dyn HoverProvider> = Rc::new(DebugHover { inner: cur, root: root.clone(), view: self.dbg.gutter.clone() });
                    st.update(cx, |s, _| s.lsp_mut().hover_provider = Some(h.clone()));
                    self.dbg.hovers.insert(id, h);
                }
            }
        }
    }
    /// What changed arrives: each changed project's state is read (in the background) and shown.
    pub fn debug_pump(&mut self, cx: &mut Context<Self>) {
        let roots: Vec<String> = self.dbg.changed.lock().unwrap().drain().collect();
        for r in roots { if self.saved.projects.iter().any(|p| p.root == r) { self.debug_fetch(&r, cx); } }
        let got: Vec<(String, Result<State, String>)> = std::mem::take(&mut *self.dbg.remote_in.lock().unwrap());
        for (root, st) in got { if let Ok(st) = st { self.debug_apply(&root, st, cx); } }
    }
    fn debug_fetch(&mut self, root: &str, cx: &mut Context<Self>) {
        if !self.dbg.fetching.insert(root.to_string()) { self.dbg.again.insert(root.to_string()); return }
        let con = self.dbg.console.get(root).map(|c| c.0 + c.1.len() as u64).unwrap_or(0).saturating_sub(1);
        let r = root.to_string();
        let task = cx.background_executor().spawn({ let r = r.clone(); async move { dap::state_any(&r, 0, 0, con) } });
        cx.spawn(async move |w, cx| {
            let got = task.await;
            let _ = w.update(cx, |w, cx| {
                w.dbg.fetching.remove(&r);
                match got {
                    Ok(st) => { w.dbg.retry.remove(&r); w.debug_apply(&r, st, cx); }
                    Err(e) => { let n = w.dbg.retry.get(&r).map(|x| x.1).unwrap_or(0) + 1; w.dbg.retry.insert(r.clone(), (std::time::Instant::now() + retry_after(n, &e), n)); }
                }
                if w.dbg.again.remove(&r) { w.debug_fetch(&r, cx); }
            });
        }).detach();
    }
    /// (0.9.1) This window shows these projects: each one's machine (this Mac's here; another machine's hears it from
    /// the long poll) keeps its session and console.
    pub fn debug_heartbeat(&mut self) {
        let open: HashSet<String> = self.saved.projects.iter().map(|p| p.root.clone()).collect();
        for r in self.dbg.st.keys().filter(|r| open.contains(*r) && !crate::core::remote::is_remote(r)) { dap::touch_known(r); }
    }
    /// A remote project's long poll: the machine answers when something changed (or after 20 s).
    fn debug_poll(&mut self, root: &str) {
        let stop = Arc::new(AtomicBool::new(false));
        self.dbg.pollers.insert(root.to_string(), stop.clone());
        let (r, inbox, wake) = (root.to_string(), self.dbg.remote_in.clone(), self.dbg.wake.clone());
        std::thread::Builder::new().name("tern-dap-poll".into()).spawn(move || {
            let (mut rev, mut con, mut sid, mut fails) = (0u64, 0u64, String::new(), 0u32);
            while !stop.load(Ordering::Relaxed) {
                match dap::state_any(&r, rev, 20_000, con.saturating_sub(1)) {
                    Ok(st) => {
                        fails = 0;
                        let id = st.sess.as_ref().map(|s| s.id.clone()).unwrap_or_default();
                        // a new session (its console starts again): read from its start
                        if id != sid && st.con_from > 0 { sid = id; con = 0; rev = 0; continue }
                        sid = id; rev = st.rev; con = st.con_total;
                        inbox.lock().unwrap().push((r.clone(), Ok(st)));
                        if !cfg!(test) { if let Some(w) = &wake { let _ = w.unbounded_send(()); } }
                    }
                    Err(e) => { fails += 1; let wait = if e.contains("does not know") { 120 } else { (1u64 << fails.min(5)).min(30) }; for _ in 0..wait * 4 { if stop.load(Ordering::Relaxed) { return } std::thread::sleep(std::time::Duration::from_millis(250)); } }
                }
            }
        }).ok();
    }
    /// A project's state from the machine that has it: shown; the gutters, the stopped line, the editor taken there.
    pub fn debug_apply(&mut self, root: &str, st: State, cx: &mut Context<Self>) {
        // the console: lines from `con_from` on replace what was there from that line
        let c = self.dbg.console.entry(root.to_string()).or_insert((0, vec![]));
        let have = c.0 + c.1.len() as u64;
        if st.con_total < have || st.con_from < c.0 { *c = (st.con_from, st.console.clone()); }
        else if st.con_from <= have { c.1.truncate((st.con_from - c.0) as usize); c.1.extend(st.console.iter().cloned()); }
        else { *c = (st.con_from, st.console.clone()); }
        if c.1.len() > 5000 { let cut = c.1.len() - 5000; c.1.drain(..cut); c.0 += cut as u64; }
        let was_active = self.dbg.st.get(root).is_some_and(|s| s.active());
        {
            let mut g = self.dbg.gutter.borrow_mut();
            g.bps.retain(|p, _| !p.starts_with(&format!("{}/", root)));
            for b in &st.bps { g.bps.entry(b.path.clone()).or_default().push((b.line, bp_kind(b))); }
            let stopped = st.stopped();
            if stopped { g.stopped.insert(root.to_string()); } else { g.stopped.remove(root); }
            let at = st.sess.as_ref().filter(|s| s.status == "stopped").and_then(|s| s.at.clone());
            if g.at.as_ref().is_some_and(|a| a.0.starts_with(&format!("{root}/"))) || at.is_some() { g.at = at; }
        }
        // a session begins: the panel opens
        if st.active() && !was_active && self.project().is_some_and(|p| p.root == root) { self.dbg.shown = true; }
        let stop = st.sess.as_ref().filter(|s| s.status == "stopped" && s.read).map(|s| (format!("{}:{}", s.id, s.frames.first().map(|f| f.id).unwrap_or(0)), s.at.clone()));
        self.dbg.st.insert(root.to_string(), st);
        // taken to the line it stopped at, once per stop
        if let Some((key, at)) = stop {
            let rev_key = (key.clone(), self.dbg.st.get(root).map(|s| s.rev).unwrap_or(0));
            let fresh = self.dbg.jumped.as_ref().is_none_or(|j| j.0 != key);
            if fresh { self.dbg.jumped = Some(rev_key); if let Some((path, line)) = at { if self.project().is_some_and(|p| p.root == root) { self.debug_jump(&path, line, cx); } } }
        }
        self.debug_load_open(root, cx);
        self.redraw(DEBUG.and(CENTER).and(BARS), cx);
    }
    fn debug_jump(&mut self, path: &str, line: u32, cx: &mut Context<Self>) {
        let (p, l) = (path.to_string(), line as usize);
        crate::ui::shell::with_ws(cx, move |w, window, cx| w.jump_to(&p, Jump::At(l, 0), window, cx));
    }
    /// The children of opened variables that are not read yet (they are read where the session is).
    fn debug_load_open(&mut self, root: &str, cx: &mut Context<Self>) {
        let Some(s) = self.dbg.st.get(root).and_then(|s| s.sess.clone()).filter(|s| s.status == "stopped") else { return };
        let mut want = vec![];
        for sc in &s.scopes {
            let k = format!("{}", sc.name);
            let open = !self.dbg.closed.contains(&k) && (!sc.expensive || self.dbg.open.contains(&k));
            if open && sc.var_ref > 0 && !s.vars.contains_key(&sc.var_ref.to_string()) { want.push(sc.var_ref); }
            if let Some(v) = s.vars.get(&sc.var_ref.to_string()) { self.dbg_open_children(&s, v, &k, &mut want); }
        }
        // (0.15.0) a failed answer is asked again 3 s later, never at every frame (#230)
        for r in want { if self.dbg.loading.insert((root.to_string(), r)) { let rt = root.to_string(); self.debug_cmd_then("vars", json!({"ref": r}), cx, move |w, got, cx| {
            if got.is_ok() { w.dbg.loading.remove(&(rt.clone(), r)); return }
            cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_secs(3)).await; let _ = w.update(cx, |w, cx| { w.dbg.loading.remove(&(rt, r)); w.redraw(DEBUG, cx); }); }).detach();
        }); } }
    }
    fn dbg_open_children(&self, s: &dap::Sess, list: &[Var], prefix: &str, want: &mut Vec<i64>) {
        for v in list {
            let k = format!("{prefix}/{}", v.name);
            if v.var_ref > 0 && self.dbg.open.contains(&k) { match s.vars.get(&v.var_ref.to_string()) { Some(c) => self.dbg_open_children(s, c, &k, want), None => want.push(v.var_ref) } }
        }
    }
    /// A command to the project's debugging, in the background; the state it gives back is shown, an error said.
    pub fn debug_cmd(&mut self, op: &str, args: Value, cx: &mut Context<Self>) { self.debug_cmd_then(op, args, cx, |_, _, _| {}); }
    fn debug_cmd_then(&mut self, op: &str, args: Value, cx: &mut Context<Self>, then: impl FnOnce(&mut Workspace, &Result<Value, String>, &mut Context<Workspace>) + 'static) {
        let Some(root) = self.dbg_root() else { return };
        let (r, o) = (root.clone(), op.to_string());
        let again = (op == "start").then(|| args.clone());
        let task = cx.background_executor().spawn(async move { dap::call_any(&r, &o, args) });
        let there = self.machine_name(&root);
        cx.spawn(async move |w, cx| {
            // (a Tern there that does not know this yet)
            let got = task.await.map_err(|e| older_there(&e, &there));
            let _ = w.update(cx, |w, cx| {
                then(w, &got, cx);
                match &got {
                    Ok(v) if v["rev"].is_u64() => { if let Ok(st) = serde_json::from_value::<State>(v.clone()) { w.dbg.err = None; w.debug_apply(&root, st, cx); } }
                    Ok(_) => { w.dbg.err = None; w.debug_fetch(&root, cx); }
                    Err(e) => { w.dbg.err = Some(e.clone()); if again.is_none_or(|a| !w.tool_missing(&root, e, false, move |w, _, cx| w.debug_cmd("start", a, cx), cx)) { w.flash(&e.chars().take(160).collect::<String>(), cx); } }
                }
                w.redraw(DEBUG.and(CENTER).and(BARS), cx);
            });
        }).detach();
    }
    /// The project's configurations for the open file (read where the project is).
    pub(crate) fn debug_load_configs(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        let (root, file) = (p.root.clone(), p.active.clone().filter(|a| ad::lang_of_file(a).is_some()));
        let task = cx.background_executor().spawn({ let (r, f) = (root.clone(), file.clone()); async move { dap::call_any(&r, "configs", json!({"file": f})) } });
        cx.spawn(async move |w, cx| { let got = task.await; let _ = w.update(cx, |w, cx| {
            if let Ok(v) = got { let list: Vec<Config> = serde_json::from_value(v["configs"].clone()).unwrap_or_default(); w.dbg.configs.insert(root, (file, list, v["error"].as_str().map(str::to_string))); }
            w.redraw(DEBUG, cx); }); }).detach();
    }
    fn debug_config_name(&self) -> Option<String> {
        let root = self.dbg_root()?;
        self.dbg.chosen.get(&root).cloned().or_else(|| self.dbg.st.get(&root).and_then(|s| s.last.clone()))
            .or_else(|| self.dbg.configs.get(&root).and_then(|c| c.1.first().map(|x| x.name.clone())))
    }
    /// Start Debugging: the configuration picked (else the last one, else the first for the open file).
    pub fn debug_start(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let Some(p) = self.project().cloned() else { return };
        let file = p.active.clone();
        let (line, sel) = file.as_ref().and_then(|f| self.editors.docs.get(f)).map(|d| { let s = d.state.read(cx); (Some(s.cursor_position().line + 1), Some(s.selected_value().to_string()).filter(|x| !x.is_empty())) }).unwrap_or((None, None));
        let name = name.or_else(|| self.debug_config_name());
        self.dbg.shown = true; self.dbg.picker = false; self.dbg.tab = "debugger";
        self.save_open(cx);
        // (0.9.1) a Java configuration: the Java helper starts its debugger first (debug_start_java)
        let cfg = self.dbg.configs.get(&p.root).and_then(|c| c.1.iter().find(|x| Some(&x.name) == name.as_ref()).or(if name.is_none() { c.1.first() } else { None }).map(|x| x.json.clone()));
        if let Some(cfg) = cfg.filter(|c| c["type"] == "java") { self.debug_start_java(cfg, file, cx); return }
        self.debug_cmd("start", json!({"name": name, "file": file, "line": line, "selection": sel}), cx);
    }
    /// (0.9.1) Java: Microsoft's java-debug is set up on the project's machine
    /// (the Java helper, Eclipse JDT LS, loads it), the helper starts its debugger and says its port
    /// (`vscode.java.startDebugSession`), and for a launch names the main class, its class path and its Java; the
    /// session then runs where the project is like any other (core/dap.rs, `debugServer`). A helper started before
    /// java-debug was there is restarted once with it.
    pub fn debug_start_java(&mut self, cfg: Value, file: Option<String>, cx: &mut Context<Self>) {
        let Some(root) = self.dbg_root() else { return };
        let r = root.clone();
        let setup = cx.background_executor().spawn(async move { dap::call_any(&r, "java_setup", json!({})) });
        let Some((key, srv)) = self.lsp.running(&root).into_iter().find(|(_, s)| s.group == "java") else {
            // (set up now, so the helper starts with it; asked first)
            cx.spawn(async move |w, cx| { if let Err(e) = setup.await { let _ = w.update(cx, |w, cx| w.tool_missing(&root, &e, false, |_, _, _| {}, cx)); } }).detach();
            self.flash("Java debugging uses the Java helper (Eclipse JDT LS): open a Java file of the project, wait until it is ready, then start again", cx);
            return
        };
        self.flash("Starting the Java debugger…", cx);
        let host_file = file.as_deref().map(|f| crate::core::remote::split(f).map(|x| x.1.to_string()).unwrap_or_else(|| f.to_string()));
        let (c2, f2) = (cfg.clone(), host_file.clone());
        let task = cx.background_executor().spawn(async move {
            setup.await?;
            let ex = |cmd: &str, args: Value| srv.request("workspace/executeCommand", json!({"command": cmd, "arguments": args}));
            let port = match ex("vscode.java.startDebugSession", json!([])).await { Ok(Ok(v)) => v.as_u64().ok_or("The Java helper gave no debugger port")? as u16, Ok(Err(e)) => return Err(format!("restart:{e}")), Err(_) => return Err("The Java helper stopped".to_string()) };
            if c2["request"] == "attach" { return Ok(ad::java_debug_args(&c2, port, None, &Value::Null, None)) }
            let mains = ex("vscode.java.resolveMainClass", json!([])).await.map_err(|_| "The Java helper stopped".to_string())??;
            let (main, project) = ad::java_pick_main(&c2, &mains, f2.as_deref())?;
            let cp = ex("vscode.java.resolveClasspath", json!([main, project])).await.map_err(|_| "The Java helper stopped".to_string())??;
            let java = ex("vscode.java.resolveJavaExecutable", json!([main, project])).await.ok().and_then(|r| r.ok()).and_then(|v| v.as_str().map(str::to_string));
            Ok(ad::java_debug_args(&c2, port, Some((main, project)), &cp, java.as_deref()))
        });
        cx.spawn(async move |w, cx| {
            let got = task.await;
            let _ = w.update(cx, |w, cx| match got {
                Ok(full) => w.debug_cmd("start", json!({"config": full, "file": file}), cx),
                Err(e) if e.starts_with("restart:") => {
                    w.flash("The Java helper restarts with the debugger (java-debug): start debugging again when it is ready", cx);
                    crate::ui::shell::with_ws(cx, move |w, window, cx| w.restart_helper(&key, window, cx));
                }
                Err(e) => { w.dbg.err = Some(e.clone()); let (c, f) = (cfg.clone(), file.clone()); if !w.tool_missing(&root, &e, false, move |w, _, cx| w.debug_start_java(c, f, cx), cx) { w.flash(&e.chars().take(200).collect::<String>(), cx); } }
            });
        }).detach();
    }
    /// The keymap's debug actions (and the menu's, Find Action's).
    pub fn debug_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let st = self.dbg_state().cloned();
        let stopped = st.as_ref().is_some_and(|s| s.stopped());
        let active = st.as_ref().is_some_and(|s| s.active());
        match id {
            // F5: continue when paused, else start; ⌃D: debug
            "Debug" => if stopped { self.debug_cmd("continue", json!({}), cx) } else if active { self.flash("The program is running: Pause, or Stop it first", cx) } else { self.debug_start(None, cx) },
            "Resume" => if stopped { self.debug_cmd("continue", json!({})  , cx) } else { self.flash("The program is not paused", cx) },
            "Pause" => if active && !stopped { self.debug_cmd("pause", json!({}), cx) } else { self.flash(if stopped { "Already paused" } else { "Not debugging" }, cx) },
            "StepOver" | "StepInto" | "StepOut" => if stopped { self.debug_cmd(match id { "StepOver" => "next", "StepInto" => "stepIn", _ => "stepOut" }, json!({}), cx) } else { self.flash("Steps work while the program is paused", cx) },
            "Stop" => if active { self.debug_cmd("stop", json!({}), cx) } else { self.flash("Not debugging", cx) },
            "Rerun" => { self.dbg.shown = true; self.save_open(cx); let file = self.project().and_then(|p| p.active.clone()); self.debug_cmd("restart", json!({"file": file}), cx) }
            "ToggleLineBreakpoint" => {
                let Some(p) = self.project() else { return };
                let Some(path) = p.active.clone() else { return };
                let Some(d) = self.editors.docs.get(&path) else { return };
                let line = d.state.read(cx).cursor_position().line + 1;
                self.debug_cmd("bp_toggle", json!({"path": path, "line": line}), cx);
            }
            "EvaluateExpression" => {
                let Some(path) = self.project().and_then(|p| p.active.clone()) else { return };
                let Some(d) = self.editors.docs.get(&path) else { return };
                let s = d.state.read(cx); let sel = s.selected_value().to_string();
                let e = if sel.trim().is_empty() { expr_at(s.text(), s.cursor()) } else { Some(sel) };
                self.dbg.shown = true; self.dbg.tab = "console";
                match e { Some(e) if stopped || active => self.debug_cmd("eval", json!({"expr": e, "context": "repl"}), cx), _ => { self.flash("Evaluate needs a paused program and a name or selection", cx) } }
            }
            "ActivateDebugToolWindow" => { self.dbg.shown = !self.dbg.shown; if self.dbg.shown { self.debug_load_configs(cx); } }
            "Tern.DebugAddConfig" => self.debug_add_config(window, cx),
            _ => {}
        }
        cx.notify();
    }
    /// Add Configuration…: the picked configuration (one Tern made) saved into .tern/debug.json, then opened.
    fn debug_add_config(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.dbg_root() else { return };
        let list = self.dbg.configs.get(&root).map(|c| c.1.clone()).unwrap_or_default();
        let name = self.debug_config_name();
        let cfg = list.iter().find(|c| Some(&c.name) == name.as_ref() && c.source == "auto").or_else(|| list.iter().find(|c| c.source == "auto")).map(|c| c.json.clone())
            .unwrap_or_else(|| json!({"type": "pwa-node", "request": "launch", "name": "Launch Program", "program": "${file}"}));
        self.debug_cmd_then("save_config", json!({"config": cfg}), cx, move |w, r, cx| {
            if let Ok(v) = r { if let Some(f) = v.as_str().map(str::to_string) { w.flash("Added to .tern/debug.json", cx); crate::ui::shell::with_ws(cx, move |w, window, cx| w.open_file(&f, window, cx)); } }
            w.debug_load_configs(cx);
        });
    }

    // ------------------------------------------------------------------------------------------------ the gutter
    fn dbg_path_of(&self, id: EntityId) -> Option<String> { self.editors.docs.iter().find(|(_, d)| d.state.entity_id() == id).map(|(p, _)| p.clone()) }
    /// A press in an editor's gutter (true: the gutter takes it, the editor does not select the line).
    pub fn debug_gutter_down(&mut self, id: EntityId, row: u32, right: bool, pos: Point<Pixels>, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.dbg_path_of(id) else { return false };
        if ad::lang_of_file(&path).is_none() { return false }
        if right { self.dbg.menu = Some((path, row, pos)); self.dbg.press = None; self.redraw(OVER, cx); return true }
        self.dbg.press = Some((path, row, std::time::Instant::now()));
        true
    }
    /// The press ends: a click toggles the line's breakpoint; a long press (a finger) opens its menu.
    pub fn debug_gutter_up(&mut self, id: EntityId, row: Option<u32>, pos: Point<Pixels>, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((path, line, t0)) = self.dbg.press.take() else { return false };
        if self.dbg_path_of(id).as_deref() != Some(path.as_str()) || row != Some(line) { return true }
        if t0.elapsed() >= std::time::Duration::from_millis(500) { self.dbg.menu = Some((path, line, pos)); self.redraw(OVER, cx); return true }
        self.debug_cmd("bp_toggle", json!({"path": path, "line": line}), cx);
        true
    }
    fn debug_edit_bp(&mut self, path: &str, line: u32, at: Point<Pixels>, focus: &str, window: &mut Window, cx: &mut Context<Self>) {
        let b = self.dbg_state().and_then(|s| s.bps.iter().find(|b| b.path == path && b.line == line).cloned()).unwrap_or_default();
        let mk = |ph: &str, v: &str, window: &mut Window, cx: &mut Context<Self>| { let v = v.to_string(); let ph = ph.to_string(); cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder(ph); s.set_value(v, window, cx); s }) };
        let cond = mk("Condition, e.g. i > 10 (stops only when true)", &b.cond, window, cx);
        let hit = mk("Hit count, e.g. 3 or >= 5", &b.hit, window, cx);
        let log = mk("Log message, e.g. x is {x} (logs instead of stopping)", &b.log, window, cx);
        let f = match focus { "log" => log.clone(), "hit" => hit.clone(), _ => cond.clone() };
        self.kb_keep(window, cx); f.update(cx, |s, cx| s.focus(window, cx));
        for i in [&cond, &hit, &log] { self.dbg.subs.push(cx.subscribe(i, |w: &mut Workspace, _, ev: &InputEvent, cx| if let InputEvent::PressEnter { .. } = ev { w.debug_edit_save(cx); })); }
        self.dbg.edit = Some(BpEdit { path: path.to_string(), line, at, cond, hit, log });
        self.dbg.menu = None; self.redraw(DEBUG.and(CENTER).and(BARS), cx);
    }
    fn debug_edit_save(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.dbg.edit.take() else { return };
        self.redraw(OVER, cx);
        let v = |i: &Entity<InputState>| i.read(cx).value().to_string();
        self.debug_cmd("bp_set", json!({"path": e.path, "line": e.line, "cond": v(&e.cond), "hit": v(&e.hit), "log": v(&e.log), "enabled": true}), cx);
        self.dbg.subs.clear(); self.debug_inputs_subs(cx);
    }
    /// The gutter's menu, the breakpoint card (window-level popups).
    pub fn debug_popups(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![];
        if let Some((path, line, at)) = self.dbg.menu.clone() {
            let b = self.dbg_state().and_then(|s| s.bps.iter().find(|b| b.path == path && b.line == line).cloned());
            let item = |id: &str, label: String| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).flex().items_center().px(px(10.)).h(px(30.)).rounded(px(6.)).text_size(px(13.)).text_color(t.tx).cursor_pointer().hover(|s| s.bg(t.clay).text_color(t.on_clay)).child(label);
            let (p1, p2, p3, p4, p5) = (path.clone(), path.clone(), path.clone(), path.clone(), path.clone());
            let mut m = div().occlude().w(px(230.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().px(px(10.)).py(px(4.)).text_size(px(12.)).text_color(t.fa).child(format!("{}:{line}", short(&path))))
                .child(item("dbgm-toggle", if b.is_some() { "Remove Breakpoint".into() } else { "Add Breakpoint".into() }).on_click(cx.listener(move |w, _, _, cx| { w.dbg.menu = None; w.redraw(OVER, cx); w.debug_cmd("bp_toggle", json!({"path": p1, "line": line}), cx); })))
                .child(item("dbgm-cond", if b.as_ref().is_some_and(|b| !b.cond.is_empty() || !b.hit.is_empty()) { "Edit Condition…".into() } else { "Add Conditional Breakpoint…".into() }).on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| { let _ = e; w.debug_edit_bp(&p2, line, at, "cond", window, cx); })))
                .child(item("dbgm-log", if b.as_ref().is_some_and(|b| !b.log.is_empty()) { "Edit Logpoint…".into() } else { "Add Logpoint…".into() }).on_click(cx.listener(move |w, _, window, cx| w.debug_edit_bp(&p3, line, at, "log", window, cx))));
            if let Some(b) = &b {
                let on = b.enabled;
                m = m.child(item("dbgm-enable", if on { "Disable Breakpoint".into() } else { "Enable Breakpoint".into() }).on_click(cx.listener(move |w, _, _, cx| { w.dbg.menu = None; w.redraw(OVER, cx); w.debug_cmd("bp_set", json!({"path": p4, "line": line, "enabled": !on}), cx); })));
            }
            let _ = p5;
            out.push(popup_at(at, m));
        }
        if let Some(e) = &self.dbg.edit {
            let field = |label: &str, i: &Entity<InputState>| div().flex().flex_col().gap(px(4.)).child(div().text_size(px(12.)).text_color(t.mu).child(label.to_string())).child(Input::new(i).small());
            out.push(popup_at(e.at, div().id("dbg-bpedit").occlude().w(px(380.)).max_w(gpui_kit::relative(0.94)).p(px(12.)).flex().flex_col().gap(px(10.)).rounded(px(12.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().relative().child(probe("dbg-bpedit")).font_weight(FontWeight::SEMIBOLD).child(format!("Breakpoint · {}:{}", short(&e.path), e.line)))
                .child(field("Condition", &e.cond)).child(field("Hit count", &e.hit)).child(field("Log message (a logpoint: logs, never stops)", &e.log))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(ghost(t).id("dbg-bpedit-cancel").child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.dbg.edit = None; w.redraw(OVER, cx); })))
                    .child(primary(t).id("dbg-bpedit-save").relative().child(probe("dbg-bpedit-save")).child("Save").on_click(cx.listener(|w, _, _, cx| w.debug_edit_save(cx)))))
                ));
        }
        out
    }
    /// A click elsewhere closes the gutter's menu and the list of configurations (drawn in the debugger's own part).
    pub fn debug_close_popups(&mut self, cx: &mut Context<Self>) -> bool {
        let list = std::mem::take(&mut self.dbg.picker);
        if list { self.redraw(DEBUG, cx); }
        self.dbg.menu.take().is_some() | list
    }

    // ------------------------------------------------------------------------------------------------ the rail, status bar
    pub fn debug_rail_btn(&self, t: &Theme, cx: &mut Context<Self>) -> gpui_kit::Stateful<gpui_kit::Div> {
        let st = self.dbg_state();
        let on = self.dbg.shown;
        let dot = st.and_then(|s| s.sess.as_ref().filter(|_| s.active()).map(|x| if x.status == "stopped" { t.amber } else { t.green }));
        div().id("rail-debug").relative().child(probe("rail-debug")).cursor_pointer().size(px(36.)).rounded(px(10.)).flex().items_center().justify_center().when(on, |d| d.bg(t.island2))
            .child(icon("dbg-bug", 18., if on { t.blue } else { t.mu }))
            .when_some(dot, |d, c| d.child(div().absolute().top(px(5.)).right(px(5.)).size(px(8.)).rounded(px(4.)).bg(c)))
            .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Debug").build(window, cx))
            .on_click(cx.listener(|w, _, _, cx| { w.dbg.shown = !w.dbg.shown; if w.dbg.shown { w.debug_load_configs(cx); } cx.notify(); }))
    }
    pub fn debug_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let st = self.dbg_state()?; let s = st.sess.as_ref().filter(|_| st.active())?;
        let c = if s.status == "stopped" { t.amber } else { t.green };
        Some(div().id("st-debug").relative().child(probe("st-debug")).cursor_pointer().flex().items_center().gap(px(6.)).text_color(c).child(icon("dbg-bug", 13., c)).child(status_text(st).chars().take(60).collect::<String>())
            .on_click(cx.listener(|w, _, _, cx| { w.dbg.shown = true; cx.notify(); })).into_any_element())
    }
    /// The panel's edge, dragged like the terminal's.
    pub fn debug_resizer(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div().id("rz-debug").relative().child(probe("rz-debug")).flex_none().h(px(8.)).w_full().cursor_row_resize().flex().items_center().justify_center()
            .child(div().rounded(px(2.)).h(px(2.)).w(px(40.)).bg(t.bd))
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, e: &gpui_kit::MouseDownEvent, _, cx| { w.resizing = Some(("debug", f32::from(e.position.y), w.dbg.h)); cx.stop_propagation(); w.redraw(OVER, cx); }))
            .into_any_element()
    }

    // ------------------------------------------------------------------------------------------------ the panel
    fn debug_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dbg.watch_in.is_none() { self.dbg.watch_in = Some(cx.new(|cx| InputState::new(window, cx).placeholder("Add a watch expression, then Enter"))); }
        if self.dbg.console_in.is_none() { self.dbg.console_in = Some(cx.new(|cx| InputState::new(window, cx).placeholder("Evaluate an expression, then Enter"))); }
        if self.dbg.subs.is_empty() { self.debug_inputs_subs(cx); }
    }
    fn debug_inputs_subs(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.dbg.watch_in.clone() { self.dbg.subs.push(cx.subscribe(&i, |w: &mut Workspace, st, ev: &InputEvent, cx| if let InputEvent::PressEnter { .. } = ev { let e = st.read(cx).value().to_string(); if !e.trim().is_empty() { w.debug_cmd("watch_add", json!({"expr": e}), cx); w.dbg_clear_later(true, cx); } })); }
        if let Some(i) = self.dbg.console_in.clone() { self.dbg.subs.push(cx.subscribe(&i, |w: &mut Workspace, st, ev: &InputEvent, cx| if let InputEvent::PressEnter { .. } = ev { let e = st.read(cx).value().to_string(); if !e.trim().is_empty() { w.debug_console_enter(&e, cx); w.dbg_clear_later(false, cx); } })); }
    }
    fn dbg_clear_later(&mut self, watch: bool, cx: &mut Context<Self>) { let i = if watch { self.dbg.watch_in.clone() } else { self.dbg.console_in.clone() }; if let Some(i) = i { crate::ui::shell::with_ws(cx, move |_, window, cx| i.update(cx, |s, cx| s.set_value("", window, cx))); } }
    /// Enter in the Debug Console: the program reads it when it runs in a terminal here and is not paused; else it is
    /// evaluated in the paused frame.
    pub fn debug_console_enter(&mut self, e: &str, cx: &mut Context<Self>) {
        let st = self.dbg_state().cloned();
        let tty = st.as_ref().and_then(|s| s.sess.as_ref()).is_some_and(|s| s.tty && s.status == "running");
        if tty { self.debug_cmd("input", json!({"text": e}), cx); } else { self.debug_cmd("eval", json!({"expr": e, "context": "repl"}), cx); }
    }
    pub fn debug_panel(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.dbg.shown { return None }
        let root = self.dbg_root()?;
        self.debug_inputs(window, cx);
        if !self.dbg.configs.contains_key(&root) { self.dbg.configs.insert(root.clone(), (None, vec![], None)); self.debug_load_configs(cx); }
        let st = self.dbg.st.get(&root).cloned().unwrap_or_default();
        let s = st.sess.clone();
        let stopped = st.stopped(); let active = st.active();
        let running = active && !stopped && s.as_ref().is_some_and(|s| s.status == "running");
        let tb = |id: &'static str, ic: &'static str, tip: &'static str, on: bool, color: Hsla| div().id(id).relative().child(probe(id)).size(px(28.)).rounded(px(7.)).flex().items_center().justify_center().flex_none()
            .when(on, |d| d.cursor_pointer().hover(|s| s.bg(t.hover))).child(icon(ic, 16., if on { color } else { t.fa.opacity(0.5) }))
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip).build(window, cx));
        let name = self.debug_config_name().unwrap_or_else(|| "No configuration".into());
        let toolbar = div().h(px(40.)).flex_none().flex().items_center().gap(px(4.)).px(px(10.)).border_b_1().border_color(t.bd)
            .child(div().id("dbg-config").relative().child(probe("dbg-config")).cursor_pointer().h(px(28.)).px(px(10.)).rounded(px(8.)).bg(t.chip).flex().items_center().gap(px(6.)).max_w(px(280.)).overflow_hidden().text_size(px(13.)).text_color(t.tx)
                .child(div().truncate().child(name)).child(icon("chevd", 12., t.mu))
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|w, _, _, cx| { w.dbg.picker = !w.dbg.picker; if w.dbg.picker { w.debug_load_configs(cx); } w.redraw(DEBUG, cx); })))
            .child(if stopped { tb("dbg-continue", "play", "Continue (F5)", true, t.green).on_click(cx.listener(|w, _, _, cx| w.debug_cmd("continue", json!({}), cx))) }
                else if running { tb("dbg-pause", "dbg-pause", "Pause", true, t.amber).on_click(cx.listener(|w, _, _, cx| w.debug_cmd("pause", json!({}), cx))) }
                else { tb("dbg-start", "play", "Start Debugging (F5)", !active, t.green).on_click(cx.listener(|w, _, _, cx| w.debug_start(None, cx))) })
            .child(tb("dbg-over", "dbg-over", "Step Over", stopped, t.blue).on_click(cx.listener(|w, _, _, cx| w.debug_cmd("next", json!({}), cx))))
            .child(tb("dbg-into", "dbg-into", "Step Into", stopped, t.blue).on_click(cx.listener(|w, _, _, cx| w.debug_cmd("stepIn", json!({}), cx))))
            .child(tb("dbg-out", "dbg-out", "Step Out", stopped, t.blue).on_click(cx.listener(|w, _, _, cx| w.debug_cmd("stepOut", json!({}), cx))))
            .child(tb("dbg-restart", "reload", "Restart", true, t.green).on_click(cx.listener(|w, _, window, cx| w.debug_action("Rerun", window, cx))))
            .child(tb("dbg-stop", "stop", "Stop", active, t.red).on_click(cx.listener(|w, _, _, cx| w.debug_cmd("stop", json!({}), cx))))
            .child(div().w(px(10.)))
            .child(div().id("dbg-status").relative().child(probe("dbg-status")).flex_1().min_w_0().truncate().text_size(px(13.)).text_color(if stopped { t.amber } else if s.as_ref().is_some_and(|s| s.status == "failed") { t.red } else { t.mu }).child(status_text(&st)))
            .child(self.debug_tabs(t, cx))
            .child(iconbtn(t).id("dbg-close").size(px(28.)).hover(|s| s.bg(t.hover)).child(icon("x", 14., t.mu)).on_click(cx.listener(|w, _, _, cx| { w.dbg.shown = false; cx.notify(); })));
        let body: AnyElement = if self.dbg.tab == "console" { self.debug_console_view(t, &root, &st, cx) } else { self.debug_main_view(t, &root, &st, window, cx) };
        let mut panel = island(t).flex_1().relative().child(toolbar);
        if let Some(a) = &st.ask {
            let ad = a.adapter.clone();
            panel = panel.child(div().id("dbg-ask").relative().child(probe("dbg-ask")).flex_none().flex().flex_wrap().items_center().gap(px(10.)).px(px(14.)).py(px(8.)).border_b_1().border_color(t.bd).bg(t.clay.opacity(0.08)).text_size(px(13.))
                .child(div().flex_1().min_w(px(160.)).child(format!("{}{}", a.text, if crate::core::remote::is_remote(&root) { " (on the other machine)" } else { "" })))
                .child(primary(t).id("dbg-ask-ok").relative().child(probe("dbg-ask-ok")).child("Install").on_click(cx.listener(move |w, _, _, cx| { let f = w.project().and_then(|p| p.active.clone()); w.debug_cmd("install_ok", json!({"adapter": ad, "file": f}), cx); })))
                .child(ghost(t).id("dbg-ask-no").child("Not now").on_click(cx.listener(|w, _, _, cx| w.debug_cmd("install_no", json!({}), cx)))));
        }
        panel = panel.child(body);
        if self.dbg.picker { panel = panel.child(self.debug_picker(t, &root, window, cx)); }
        Some(panel.into_any_element())
    }
    fn debug_tabs(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let tab = |id: &'static str, label: &'static str, on: bool| div().id(id).relative().child(probe(id)).cursor_pointer().h(px(26.)).px(px(10.)).rounded(px(7.)).flex().items_center().text_size(px(12.5)).when(on, |d| d.bg(t.island2).text_color(t.tx)).when(!on, |d| d.text_color(t.mu)).child(label);
        div().flex().items_center().gap(px(2.)).flex_none()
            .child(tab("dbg-tab-debugger", "Debugger", self.dbg.tab == "debugger").on_click(cx.listener(|w, _, _, cx| { w.dbg.tab = "debugger"; w.redraw(DEBUG, cx); })))
            .child(tab("dbg-tab-console", "Console", self.dbg.tab == "console").on_click(cx.listener(|w, _, _, cx| { w.dbg.tab = "console"; w.redraw(DEBUG, cx); })))
            .into_any_element()
    }
    fn debug_picker(&self, t: &Theme, root: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (list, err) = self.dbg.configs.get(root).map(|c| (c.1.clone(), c.2.clone())).unwrap_or_default();
        let cur = self.debug_config_name();
        let (tt, n, cur_at) = (*t, list.len(), list.iter().position(|c| cur.as_deref() == Some(c.name.as_str())).unwrap_or(0));
        let rows = long_rows("dbg-configs", list, 30., move |_, i, c, _, cx| { let t = &tt; let on = i == cur_at && cur.as_deref() == Some(c.name.as_str()); let n = c.name.clone(); let pid = format!("dbg-cfg-{i}");
            div().w_full().id(SharedString::from(pid.clone())).relative().child(probe(pid)).cursor_pointer().flex().items_center().gap(px(8.)).px(px(10.)).h(px(30.)).rounded(px(6.)).text_size(px(13.)).when(on, |d| d.bg(t.sel)).hover(|s| s.bg(t.hover))
                .child(div().flex_1().truncate().text_color(t.tx).child(c.name.clone())).child(div().text_size(px(11.5)).text_color(t.fa).child(if c.source == "auto" { "Tern".to_string() } else { c.source.clone() }))
                .on_click(cx.listener(move |w, _, _, cx| { if let Some(r) = w.dbg_root() { w.dbg.chosen.insert(r, n.clone()); } w.dbg.picker = false; w.redraw(DEBUG, cx); })).into_any_element() }, window, cx).selected(cur_at, window).w_full();
        div().id("dbg-picker").absolute().occlude().top(px(40.)).left(px(10.)).w(px(380.)).max_w(gpui_kit::relative(0.94)).max_h(px(260.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(n == 0, |d| d.child(div().px(px(10.)).py(px(8.)).text_size(px(13.)).text_color(t.mu).child("No configurations: open the file to debug, or Add Configuration…")))
            .when(n > 0, |d| d.child(rows))
            .when_some(err, |d, e| d.child(div().flex_none().px(px(10.)).py(px(6.)).text_size(px(12.)).text_color(t.red).child(e)))
            .child(div().flex_none().h(px(1.)).my(px(4.)).bg(t.bd))
            .child(div().flex_none().id("dbg-addcfg").relative().child(probe("dbg-addcfg")).cursor_pointer().flex().items_center().px(px(10.)).h(px(30.)).rounded(px(6.)).text_size(px(13.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child("Add Configuration…")
                .on_click(cx.listener(|w, _, window, cx| { w.dbg.picker = false; w.debug_add_config(window, cx); })))
            .into_any_element()
    }
    fn col_head(t: &Theme, label: &str) -> gpui_kit::Div { div().h(px(28.)).flex_none().flex().items_center().gap(px(6.)).px(px(10.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.mu).child(label.to_string()) }
    fn debug_main_view(&self, t: &Theme, root: &str, st: &State, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let s = st.sess.clone();
        // threads and call stack
        let stack: AnyElement = match &s {
            Some(s) if !s.threads.is_empty() => {
                // the threads, and under the current one its calls
                #[derive(Clone)] enum Row { Thread(dap::Thread, bool), Call(usize, dap::Frame, bool) }
                let mut rows = vec![];
                for th in &s.threads { let cur = Some(th.id) == s.thread; rows.push(Row::Thread(th.clone(), cur)); if cur { rows.extend(s.frames.iter().enumerate().map(|(i, f)| Row::Call(i, f.clone(), Some(f.id) == s.frame))); } }
                let (tt, paused) = (*t, if s.status == "stopped" { format!(" · paused ({})", s.reason) } else { String::new() });
                long_rows("dbg-stack", rows, 24., move |_, _, r, _, cx| { let t = &tt; match r {
                    Row::Thread(th, cur) => { let (cur, tid) = (*cur, th.id); let pid = format!("dbg-thread-{}", th.id);
                        div().id(SharedString::from(pid.clone())).relative().w_full().child(probe(pid)).cursor_pointer().flex().items_center().gap(px(6.)).px(px(10.)).h(px(24.)).text_size(px(12.5)).text_color(if cur { t.tx } else { t.mu }).hover(|s| s.bg(t.hover))
                            .child(icon(if cur { "chevd" } else { "chev" }, 11., t.fa)).child(format!("{}{}", th.name, if cur { paused.as_str() } else { "" }))
                            .on_click(cx.listener(move |w, _, _, cx| w.debug_cmd("select", json!({"thread": tid}), cx))).into_any_element() }
                    Row::Call(i, f, on) => { let (fid, path, line) = (f.id, f.path.clone(), f.line); let pid = format!("dbg-frame-{i}");
                        div().id(SharedString::from(pid.clone())).relative().w_full().child(probe(pid)).cursor_pointer().flex().items_center().gap(px(8.)).pl(px(28.)).pr(px(10.)).h(px(24.)).text_size(px(12.5)).when(*on, |d| d.bg(t.sel)).hover(|s| s.bg(t.hover))
                            .child(div().truncate().text_color(if f.hint == "subtle" || f.hint == "deemphasize" { t.fa } else { t.tx }).child(f.name.clone()))
                            .when(!f.path.is_empty(), |d| d.child(div().text_color(t.fa).flex_none().child(format!("{}:{}", short(&f.path), f.line))))
                            .on_click(cx.listener(move |w, _, _, cx| { w.debug_cmd("select", json!({"frame": fid}), cx); if !path.is_empty() { w.debug_jump(&path, line, cx); } })).into_any_element() }
                } }, window, cx).size_full().pb(px(6.)).into_any_element()
            }
            _ => div().px(px(10.)).py(px(6.)).text_size(px(12.5)).text_color(t.fa).child(if st.active() { "Running…" } else { "Start debugging (▶) to see threads and the call stack" }).into_any_element(),
        };
        let stack = div().flex_1().min_h_0().child(stack);
        // variables, with the watches first
        // (a list of ten thousand items open: only the rows in view are built)
        let mut rows: Vec<VarRow> = (0..st.watches.len()).map(VarRow::Watch).collect();
        if self.dbg.watch_in.is_some() { rows.push(VarRow::NewWatch); }
        if let Some(s) = s.as_ref().filter(|s| s.status == "stopped") {
            let mut vars: Vec<(usize, String, Option<Var>, bool, bool)> = vec![];
            for sc in &s.scopes {
                let k = sc.name.clone();
                let open = !self.dbg.closed.contains(&k) && (!sc.expensive || self.dbg.open.contains(&k));
                vars.push((0, k.clone(), None, open, true));
                if open { if let Some(v) = s.vars.get(&sc.var_ref.to_string()) { self.dbg_var_rows(s, v, &k, 1, &mut vars); } }
            }
            rows.extend(vars.into_iter().map(VarRow::Var));
        } else if !st.watches.is_empty() || s.is_none() { rows.push(VarRow::NotPaused); }
        let (tt, watches) = (*t, st.watches.clone());
        let vars = long_column("dbg-vars", rows.len(), 24., cx.processor(move |w: &mut Workspace, n: usize, _window, cx| {
            let t = &tt;
            match rows.get(n) {
                None => div().into_any_element(),
                Some(VarRow::Watch(i)) => { let i = *i; let w = &watches[i];
                let pid = format!("dbg-watch-{i}");
                div().id(SharedString::from(pid.clone())).relative().w_full().child(probe(pid)).flex().items_center().gap(px(6.)).px(px(10.)).h(px(24.)).text_size(px(12.5)).font_family(MONO).group("dbgw")
                    .child(div().text_color(t.syn_fn).child(w.expr.clone())).child(div().text_color(t.fa).child("=")).child(div().flex_1().truncate().text_color(if w.error { t.red } else { t.tx }).child(if w.value.is_empty() { "—".to_string() } else { w.value.clone() }))
                    .child(div().id(SharedString::from(format!("dbg-watch-x-{i}"))).relative().child(probe(format!("dbg-watch-x-{i}"))).cursor_pointer().flex_none().size(px(20.)).rounded(px(5.)).flex().items_center().justify_center().hover(|s| s.bg(t.hover)).child(icon("x", 11., t.mu))
                        .on_click(cx.listener(move |w, _, _, cx| w.debug_cmd("watch_remove", json!({"i": i}), cx)))).into_any_element() }
                Some(VarRow::NewWatch) => div().w_full().px(px(8.)).py(px(4.)).children(w.dbg.watch_in.as_ref().map(|i| Input::new(i).xsmall())).into_any_element(),
                Some(VarRow::NotPaused) => div().px(px(10.)).py(px(6.)).text_size(px(12.5)).text_color(t.fa).child("Variables show while the program is paused").into_any_element(),
                Some(VarRow::Var((depth, key, v, open, scope))) => {
                    let pid = format!("dbg-var-{n}"); let (k2, scope, open) = (key.clone(), *scope, *open);
                    let row = div().id(SharedString::from(pid.clone())).relative().w_full().child(probe(format!("dbg-var:{key}"))).cursor_pointer().flex().items_center().gap(px(6.)).pl(px(10. + *depth as f32 * 14.)).pr(px(10.)).h(px(24.)).text_size(px(12.5)).hover(|s| s.bg(t.hover));
                    let row = match v {
                        None => row.child(icon(if open { "chevd" } else { "chev" }, 11., t.fa)).child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.mu).child(key.rsplit('/').next().unwrap_or("").to_string())),
                        Some(v) => row.font_family(MONO).child(div().w(px(11.)).flex_none().when(v.var_ref > 0, |d| d.child(icon(if open { "chevd" } else { "chev" }, 11., t.fa))))
                            .child(div().text_color(t.syn_prop).flex_none().child(v.name.clone())).child(div().text_color(t.fa).flex_none().child("="))
                            .child(div().flex_1().truncate().text_color(t.tx).child(v.value.clone())).when(!v.ty.is_empty(), |d| d.child(div().flex_none().text_color(t.fa).child(v.ty.clone()))),
                    };
                    let has_kids = scope || v.as_ref().is_some_and(|v| v.var_ref > 0);
                    row.when(has_kids, |d| d.on_click(cx.listener(move |w, _, _, cx| w.debug_toggle_var(&k2, scope, open, cx)))).into_any_element()
                }
            }
        }), window, cx).size_full().pb(px(6.));
        let vars = div().flex_1().min_h_0().child(vars);
        // breakpoints
        let bps: AnyElement = if st.bps.is_empty() { div().px(px(10.)).py(px(6.)).text_size(px(12.5)).text_color(t.fa).child("Click a line number to add one").into_any_element() } else { long_rows("dbg-bps", st.bps.clone(), 26., move |_, i, b, _, cx| { let t = &tt;
            let (p1, p2, p3, p4, line, on) = (b.path.clone(), b.path.clone(), b.path.clone(), b.path.clone(), b.line, b.enabled);
            let pid = format!("dbg-bp-{i}");
            let note = [(!b.cond.is_empty()).then(|| format!("if {}", b.cond)), (!b.hit.is_empty()).then(|| format!("hit {}", b.hit)), (!b.log.is_empty()).then(|| format!("log \"{}\"", b.log)), (b.verified == Some(false)).then(|| format!("not bound{}", if b.msg.is_empty() { String::new() } else { format!(": {}", b.msg) }))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            div().id(SharedString::from(pid.clone())).relative().w_full().child(probe(pid)).flex().items_center().gap(px(6.)).px(px(8.)).min_h(px(26.)).text_size(px(12.5)).hover(|s| s.bg(t.hover))
                .child(div().id(SharedString::from(format!("dbg-bp-on-{i}"))).relative().child(probe(format!("dbg-bp-on-{i}"))).cursor_pointer().flex_none().size(px(18.)).rounded(px(4.)).border_1().border_color(t.bd2).flex().items_center().justify_center().when(on, |d| d.bg(t.red.opacity(0.85)))
                    .when(on, |d| d.child(icon("check", 11., t.on_clay))).on_click(cx.listener(move |w, _, _, cx| w.debug_cmd("bp_set", json!({"path": p1, "line": line, "enabled": !on}), cx))))
                .child(div().id(SharedString::from(format!("dbg-bp-go-{i}"))).cursor_pointer().flex_1().min_w_0().flex().flex_col().child(div().truncate().text_color(if on { t.tx } else { t.fa }).child(format!("{}:{}", short(&b.path), b.line)))
                    .when(!note.is_empty(), |d| d.child(div().truncate().text_size(px(11.5)).text_color(if b.verified == Some(false) { t.amber } else { t.fa }).child(note)))
                    .on_click(cx.listener(move |w, _, _, cx| w.debug_jump(&p2, line, cx))))
                .child(div().id(SharedString::from(format!("dbg-bp-edit-{i}"))).relative().child(probe(format!("dbg-bp-edit-{i}"))).cursor_pointer().flex_none().size(px(22.)).rounded(px(5.)).flex().items_center().justify_center().hover(|s| s.bg(t.hover)).child(icon("pencil", 12., t.mu))
                    .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| { let at = e.position(); w.debug_edit_bp(&p3, line, gpui_kit::point(at.x - px(380.), at.y - px(200.)), "cond", window, cx); })))
                .child(div().id(SharedString::from(format!("dbg-bp-x-{i}"))).relative().child(probe(format!("dbg-bp-x-{i}"))).cursor_pointer().flex_none().size(px(22.)).rounded(px(5.)).flex().items_center().justify_center().hover(|s| s.bg(t.hover)).child(icon("x", 12., t.mu))
                    .on_click(cx.listener(move |w, _, _, cx| w.debug_cmd("bp_remove", json!({"path": p4, "line": line}), cx)))).into_any_element()
        }, window, cx).size_full().pb(px(6.)).into_any_element() };
        let bps = div().flex_1().min_h_0().child(bps);
        let _ = root;
        div().flex_1().min_h_0().flex()
            .child(div().flex_1().min_w_0().flex().flex_col().border_r_1().border_color(t.bd).child(Self::col_head(t, "Threads & Call Stack")).child(stack))
            .child(div().flex_1().min_w_0().flex().flex_col().border_r_1().border_color(t.bd).child(Self::col_head(t, "Variables & Watch")).child(vars))
            .child(div().flex_1().min_w_0().flex().flex_col().child(Self::col_head(t, "Breakpoints").child(div().flex_1())
                .when(!st.bps.is_empty(), |d| d.child(div().id("dbg-bps-clear").relative().child(probe("dbg-bps-clear")).cursor_pointer().px(px(6.)).rounded(px(5.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child("Remove All").on_click(cx.listener(|w, _, _, cx| w.debug_cmd("bp_clear", json!({}), cx)))))).child(bps))
            .into_any_element()
    }
    fn dbg_var_rows(&self, s: &dap::Sess, list: &[Var], prefix: &str, depth: usize, rows: &mut Vec<(usize, String, Option<Var>, bool, bool)>) {
        for v in list {
            let k = format!("{prefix}/{}", v.name);
            let open = v.var_ref > 0 && self.dbg.open.contains(&k);
            rows.push((depth, k.clone(), Some(v.clone()), open, false));
            if open { match s.vars.get(&v.var_ref.to_string()) { Some(c) if depth < 12 => self.dbg_var_rows(s, c, &k, depth + 1, rows), Some(_) => {}, None => rows.push((depth + 1, format!("{k}/…"), Some(Var { name: "…".into(), value: "reading…".into(), ..Default::default() }), false, false)) } }
        }
    }
    /// Open or close a scope or a variable (its children are read where the session is, once).
    pub fn debug_toggle_var(&mut self, key: &str, scope: bool, open: bool, cx: &mut Context<Self>) {
        if scope { if open { self.dbg.closed.insert(key.into()); self.dbg.open.remove(key); } else { self.dbg.closed.remove(key); self.dbg.open.insert(key.into()); } }
        else if open { self.dbg.open.remove(key); } else { self.dbg.open.insert(key.into()); }
        if let Some(r) = self.dbg_root() { self.debug_load_open(&r, cx); }
        self.redraw(DEBUG, cx);
    }
    fn debug_console_view(&self, t: &Theme, root: &str, st: &State, cx: &mut Context<Self>) -> AnyElement {
        // (0.9.1) a list that draws only the rows in view (it drew up to 1,500 lines every frame)
        let rows = self.dbg.console.get(root).map(|c| console_rows(&c.1)).unwrap_or_default();
        let n = rows.len();
        let tty = st.sess.as_ref().is_some_and(|s| s.tty && s.status == "running");
        // new output: the list follows it, unless the user scrolled up to read
        let drawn = self.dbg.con_drawn.replace(n);
        if n != drawn && (drawn == 0 || self.dbg.con_scroll.is_scrolled_to_end().unwrap_or(true)) { self.dbg.con_scroll.scroll_to_bottom(); }
        let tt = *t; let r = root.to_string();
        let list: AnyElement = if n == 0 {
            div().id("dbg-console").flex_1().min_h_0().px(px(12.)).py(px(6.)).text_size(px(12.5)).text_color(t.fa).child("The program's output and what you evaluate show here").into_any_element()
        } else {
            gpui_kit::uniform_list("dbg-console", n, cx.processor(move |w: &mut Workspace, range: std::ops::Range<usize>, _window, _cx| {
                let Some(c) = w.dbg.console.get(&r) else { return vec![] };
                let rows = console_rows(&c.1);
                #[cfg(test)] CON_ROWS_DRAWN.with(|n| n.set(n.get() + range.len()));
                range.filter_map(|i| rows.get(i).copied()).filter_map(|(li, a, b)| c.1.get(li).map(|l| (l.kind.clone(), l.text.get(a..b).unwrap_or("").to_string())))
                    .map(|(kind, text)| div().h(px(18.)).flex_none().whitespace_nowrap().overflow_hidden().text_color(match kind.as_str() { "err" => tt.red, "in" => tt.blue, "result" => tt.green, "info" => tt.mu, _ => tt.tx }).child(if text.is_empty() { " ".to_string() } else { text }).into_any_element()).collect::<Vec<_>>()
            })).track_scroll(&self.dbg.con_scroll).flex_1().min_h_0().px(px(12.)).py(px(6.)).font_family(MONO).text_size(px(12.5)).into_any_element()
        };
        div().flex_1().min_h_0().flex().flex_col().child(div().relative().flex_1().min_h_0().flex().flex_col().child(probe("dbg-console")).child(list))
            .child(div().flex_none().flex().items_center().gap(px(8.)).px(px(10.)).py(px(6.)).border_t_1().border_color(t.bd)
                .child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(if tty { "To the program ›" } else { "›" }))
                .child(div().relative().flex_1().child(probe("dbg-console-in")).children(self.dbg.console_in.as_ref().map(|i| Input::new(i).small()))))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    #[allow(unused_imports)] use crate::uihands::Hands;
    use gpui_kit::{point, px, AnyWindowHandle, TestAppContext};
    fn frame(cx: &mut TestAppContext, h: AnyWindowHandle) { cx.update_window(h, |_, window, cx| window.checked_frame(cx)).unwrap(); cx.run_until_parked(); cx.update_window(h, |_, window, cx| window.checked_frame(cx)).unwrap(); }
    /// A project with the fake debugger (core/dap.rs fake) and its program open in the editor.
    fn open_project(cx: &mut TestAppContext, name: &str) -> (AnyWindowHandle, Entity<Workspace>, String, String) {
        let d = std::env::temp_dir().join(format!("tern-dbgui-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("prog.py"), dap::fake::PROGRAM).unwrap();
        let bin = dap::fake::adapter(&format!("ui-{name}")); dap::fake::launch_json(&d, &bin, json!({}));
        let root = d.to_string_lossy().to_string(); let prog = format!("{root}/prog.py");
        let mut st = crate::uitests::state(json!([]), json!({}));
        st["projects"][0]["root"] = json!(root); st["projects"][0]["tabs"] = json!([{"path": prog}]); st["projects"][0]["active"] = json!(prog);
        let (h, ws) = crate::uitests::open(cx, st); frame(cx, h); frame(cx, h);
        (h, ws, root, prog)
    }
    /// Draw and take what the debugger said until `f` holds (real threads: the clock moves).
    fn wait(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, what: &str, f: impl Fn(&Workspace) -> bool) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(25);
        while std::time::Instant::now() < until {
            cx.update(|cx| ws.update(cx, |w, cx| w.debug_pump(cx))); frame(cx, h);
            if cx.read(|cx| f(ws.read(cx))) { return }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        panic!("never happened: {what}; state {:#?}", cx.read(|cx| ws.read(cx).dbg_state().cloned()));
    }
    /// A point of the editor's gutter beside a line (found with the editor's own hit test).
    fn gutter_at(cx: &mut TestAppContext, ws: &Entity<Workspace>, path: &str, line: u32) -> Point<Pixels> {
        let b = crate::ui::kit::PROBES.with(|p| p.borrow().get("code-editor").copied()).expect("the editor is drawn");
        cx.read(|cx| {
            let st = ws.read(cx).editors.docs[path].state.clone();
            for y in (0..600).step_by(2) { for x in (0..80).step_by(2) {
                let at = point(b.origin.x + px(x as f32), b.origin.y + px(y as f32));
                if gutter_row(&st, at, cx) == Some(line) { return point(px(x as f32), px(y as f32)) }
            } }
            panic!("no gutter beside line {line}")
        })
    }
    /// A click (down and up) at a window position, with real mouse events.
    fn click_abs(cx: &mut TestAppContext, h: AnyWindowHandle, at: Point<Pixels>, button: gpui_kit::MouseButton) {
        cx.update_window(h, |_, window, cx| {
            window.dispatch_event(gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() }), cx);
            window.dispatch_event(gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent { button, position: at, modifiers: Default::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button, position: at, modifiers: Default::default(), click_count: 1 }), cx);
        }).unwrap();
        cx.run_until_parked();
    }
    /// A tap on an element drawn with this probe name.
    fn tap(cx: &mut TestAppContext, h: AnyWindowHandle, name: &str) { frame(cx, h); let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} is not drawn")); click_abs(cx, h, b.center(), gpui_kit::MouseButton::Left); frame(cx, h); }
    fn editor_origin() -> Point<Pixels> { crate::ui::kit::PROBES.with(|p| p.borrow()["code-editor"].origin) }
    fn stopped_at(w: &Workspace, line: u32) -> bool { w.dbg_state().is_some_and(|s| s.stopped() && s.sess.as_ref().is_some_and(|x| x.read && x.at.as_ref().is_some_and(|a| a.1 == line))) }

    /// The gutter: a click on a line number toggles a breakpoint (kept where the project is, drawn as a red dot);
    /// right-click opens its menu; a condition is added there. The toolbar starts the session; it stops at the
    /// breakpoint (the line highlighted, the editor there); the variables open; Step Over steps; Stop ends it.
    #[gpui_kit::test]
    fn breakpoints_in_the_gutter_and_the_toolbar_debug_a_program(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (h, ws, root, prog) = open_project(cx, "gutter");
        let at = gutter_at(cx, &ws, &prog, 4);
        click_abs(cx, h, editor_origin() + at, gpui_kit::MouseButton::Left);
        wait(cx, h, &ws, "the breakpoint", |w| w.dbg_state().is_some_and(|s| s.bps.iter().any(|b| b.path == prog && b.line == 4)));
        assert!(dap::proj(&root).snapshot(None).bps.iter().any(|b| b.line == 4), "kept where the project is");
        assert_eq!(cx.read(|cx| ws.read(cx).dbg.gutter.borrow().bps.get(&prog).cloned()), Some(vec![(4, BP)]), "the gutter draws it");
        let cursor = cx.read(|cx| ws.read(cx).editors.docs[&prog].state.read(cx).cursor_position());
        assert_eq!(cursor.line, 0, "the click in the gutter did not move the cursor there");
        // a second breakpoint, then off again
        let at6 = gutter_at(cx, &ws, &prog, 6);
        click_abs(cx, h, editor_origin() + at6, gpui_kit::MouseButton::Left);
        wait(cx, h, &ws, "line 6", |w| w.dbg_state().is_some_and(|s| s.bps.len() == 2));
        click_abs(cx, h, editor_origin() + at6, gpui_kit::MouseButton::Left);
        wait(cx, h, &ws, "line 6 gone", |w| w.dbg_state().is_some_and(|s| s.bps.len() == 1));
        // right-click: the menu, a conditional breakpoint
        click_abs(cx, h, editor_origin() + at6, gpui_kit::MouseButton::Right);
        frame(cx, h);
        assert!(cx.read(|cx| ws.read(cx).dbg.menu.is_some()), "right-click opens the breakpoint menu");
        tap(cx, h, "dbgm-cond"); frame(cx, h);
        assert!(cx.read(|cx| ws.read(cx).dbg.edit.is_some()), "the condition card");
        cx.update_window(h, |_, window, cx| window.hand_input("x > 100", cx)).unwrap(); frame(cx, h);
        tap(cx, h, "dbg-bpedit-save");
        wait(cx, h, &ws, "the condition", |w| w.dbg_state().is_some_and(|s| s.bps.iter().any(|b| b.line == 6 && b.cond == "x > 100")));
        assert!(cx.read(|cx| ws.read(cx).dbg.gutter.borrow().bps[&prog].contains(&(6, BP_COND))), "a conditional breakpoint's mark");
        // the panel, Start
        tap(cx, h, "rail-debug"); frame(cx, h);
        tap(cx, h, "dbg-start");
        wait(cx, h, &ws, "stopped at the breakpoint", |w| stopped_at(w, 4));
        assert_eq!(cx.read(|cx| ws.read(cx).dbg.gutter.borrow().at.clone()), Some((prog.clone(), 4)), "the stopped line is highlighted");
        assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("dbg-frame-0")), "the call stack is drawn");
        // the variables: y opens to its items
        frame(cx, h);
        let y = crate::ui::kit::PROBES.with(|p| p.borrow().get("dbg-var:Locals/y").copied()).expect("y is listed");
        click_abs(cx, h, y.center(), gpui_kit::MouseButton::Left);
        assert!(cx.read(|cx| ws.read(cx).dbg.open.contains("Locals/y")), "the tap opens y (at {y:?}; loading {:?})", cx.read(|cx| ws.read(cx).dbg.loading.clone()));
        wait(cx, h, &ws, "y's items", |_| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("dbg-var:Locals/y/2")));
        // Step Over: the next line; y stays open
        tap(cx, h, "dbg-over");
        wait(cx, h, &ws, "stopped at line 5", |w| stopped_at(w, 5));
        wait(cx, h, &ws, "y still open", |_| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("dbg-var:Locals/y/1")));
        // the Debug Console evaluates
        tap(cx, h, "dbg-tab-console"); frame(cx, h);
        cx.update(|cx| ws.update(cx, |w, cx| w.debug_console_enter("x * 7", cx))); frame(cx, h);
        wait(cx, h, &ws, "the answer", |w| w.dbg.console.get(&root).is_some_and(|c| c.1.iter().any(|l| l.kind == "result" && l.text == "14")));
        // Stop
        tap(cx, h, "dbg-stop");
        wait(cx, h, &ws, "ended", |w| w.dbg_state().is_some_and(|s| s.sess.as_ref().is_some_and(|x| x.status == "ended")));
        assert!(cx.read(|cx| ws.read(cx).dbg.gutter.borrow().at.is_none()), "no stopped line any more");
    }

    /// (0.18.1) Closing the project asks about its debug session, and ends it (it went on for hours, out of reach).
    #[gpui_kit::test]
    fn closing_the_project_asks_about_its_debug_session_and_ends_it(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (h, ws, root, prog) = open_project(cx, "closes");
        dap::toggle(&root, &prog, 4);
        tap(cx, h, "rail-debug"); frame(cx, h); tap(cx, h, "dbg-start");
        wait(cx, h, &ws, "stopped at the breakpoint", |w| stopped_at(w, 4));
        let asked = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).wins.close_ask.as_ref().map(|a| a.running.clone()));
        tap(cx, h, "pclose-p"); frame(cx, h);
        let a = asked(cx).expect("asked"); assert_eq!((a.len(), a[0].1.as_str()), (1, "Debugging")); assert!(!a[0].0.is_empty(), "the configuration's name");
        tap(cx, h, "close-cancel"); assert!(dap::active(&root).is_some() && cx.read(|cx| ws.read(cx).project().is_some()), "Cancel: it goes on");
        tap(cx, h, "pclose-p"); frame(cx, h); tap(cx, h, "close-confirm");
        assert!(cx.read(|cx| ws.read(cx).saved.projects.is_empty()));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while dap::active(&root).is_some() { assert!(std::time::Instant::now() < until, "the session ends"); std::thread::sleep(std::time::Duration::from_millis(30)); }
    }

    /// The keys: F9 toggles the cursor's line, F5 starts and continues, F10 steps (VS Code keys); Claude's tool
    /// stopping the session shows in the window too.
    #[gpui_kit::test]
    fn debug_keys_and_a_session_started_by_claude(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (h, ws, root, prog) = open_project(cx, "keys");
        cx.update(|cx| ws.update(cx, |w, cx| { w.keymap = crate::core::keymap::build_for("vscode", &Default::default()); crate::ui::actions::bind(cx, &w.keymap.clone()); }));
        cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&prog].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_cursor_position(gpui_component::input::Position { line: 3, character: 0 }, window, cx); }); }).unwrap();
        frame(cx, h);
        cx.update_window(h, |_, window, cx| window.hand_press("f9", cx)).unwrap();
        wait(cx, h, &ws, "F9", |w| w.dbg_state().is_some_and(|s| s.bps.iter().any(|b| b.line == 4)));
        cx.update_window(h, |_, window, cx| window.hand_press("f5", cx)).unwrap();
        wait(cx, h, &ws, "F5 started it", |w| stopped_at(w, 4));
        assert!(cx.read(|cx| ws.read(cx).dbg.shown), "the panel opens with a session");
        cx.update_window(h, |_, window, cx| window.hand_press("f10", cx)).unwrap();
        wait(cx, h, &ws, "F10", |w| stopped_at(w, 5));
        // Claude continues it with its tool: the window sees the end
        let out = dap::tool(&root, &json!({"op": "continue", "wait_seconds": 20})).unwrap();
        assert!(out.contains("ended"), "{out}");
        wait(cx, h, &ws, "ended in the window", |w| w.dbg_state().is_some_and(|s| s.sess.as_ref().is_some_and(|x| x.status == "ended")));
        assert!(cx.read(|cx| ws.read(cx).dbg.console.get(&root).is_some_and(|c| c.1.iter().any(|l| l.text.contains("done")))), "the program's output stays visible");
    }

    /// The Run menu has every debug action (a tap: no keys needed), and each is a keymap action handled here.
    /// (0.18.1) A machine whose Tern does not know a command yet: what to do is said, not the command's name.
    #[test]
    fn an_older_machine_is_said_as_what_to_do() {
        let e = crate::core::dap::host_call(&json!({"root": "/tmp/x", "op": "of_tomorrow"})).unwrap_err(); assert_eq!(super::older_there(&e, "Studio"), "Tern on Studio is older: update it there");
        assert_eq!(super::older_there("No such program", "Studio"), "No such program");
    }
    #[test]
    fn the_run_menu_has_the_debug_actions() {
        let m = crate::app::menus();
        let run = m.iter().find(|x| x.name == "Run").expect("a Run menu");
        let ids: Vec<String> = run.items.iter().filter_map(|i| match i { gpui_kit::MenuItem::Action { action, .. } => action.as_any().downcast_ref::<crate::ui::actions::RunAction>().map(|a| a.id.clone()), _ => None }).collect();
        for a in ACTIONS { assert!(ids.iter().any(|i| i == a), "Run → {a}"); assert!(crate::core::keymap::DEFAULTS.iter().any(|d| d.0 == *a), "{a} is a keymap action"); }
    }

    /// (0.9.1 review) The Debug Console draws only the rows in view (it drew up to 1,500 lines every frame) and
    /// follows new output; a long line is several rows, nothing of it lost.
    #[gpui_kit::test]
    fn the_debug_console_draws_only_what_is_in_view(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (h, ws, root, _prog) = open_project(cx, "conview");
        let lines: Vec<Line> = (0..5000).map(|i| Line { kind: "out".into(), text: format!("line {i}"), open: false }).collect();
        cx.update(|cx| ws.update(cx, |w, cx| { w.dbg.console.insert(root.clone(), (0, lines)); w.dbg.shown = true; w.dbg.tab = "console"; cx.notify(); }));
        frame(cx, h);
        CON_ROWS_DRAWN.with(|n| n.set(0));
        frame(cx, h);
        let drawn = CON_ROWS_DRAWN.with(|n| n.get());
        assert!(drawn > 0 && drawn < 200, "only the rows in view are drawn: {drawn}");
        assert_eq!(cx.read(|cx| ws.read(cx).dbg.con_drawn.get()), 5000);
        assert!(cx.read(|cx| ws.read(cx).dbg.con_scroll.is_scrolled_to_end()).unwrap_or(true), "it shows the newest output");
        let long = vec![Line { kind: "out".into(), text: "x".repeat(CON_WRAP * 2 + 5), open: false }, Line { kind: "err".into(), text: String::new(), open: false }];
        assert_eq!(console_rows(&long), vec![(0, 0, CON_WRAP), (0, CON_WRAP, CON_WRAP * 2), (0, CON_WRAP * 2, CON_WRAP * 2 + 5), (1, 0, 0)]);
    }

    /// (0.9.1 review) A machine that cannot say how its debugging is (an older Tern there, a lost link) is asked again
    /// later and later, never every frame; a closed project's console is let go; the window's heartbeat tells this
    /// Mac it shows the project (its session is never stopped as left alone).
    #[gpui_kit::test]
    fn a_machine_that_cannot_answer_is_not_asked_every_frame(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (h, ws, root, _prog) = open_project(cx, "retry");
        wait(cx, h, &ws, "the first look", |w| w.dbg.st.contains_key(&root));
        cx.update(|cx| ws.update(cx, |w, _| { w.dbg.st.remove(&root); w.dbg.retry.insert(root.clone(), (std::time::Instant::now() + std::time::Duration::from_secs(60), 3)); }));
        for _ in 0..5 { frame(cx, h); cx.update(|cx| ws.update(cx, |w, cx| w.debug_tick(cx))); }
        assert!(cx.read(|cx| !ws.read(cx).dbg.st.contains_key(&root) && ws.read(cx).dbg.fetching.is_empty()), "not asked again before its time");
        cx.update(|cx| ws.update(cx, |w, _| { w.dbg.retry.insert(root.clone(), (std::time::Instant::now(), 3)); }));
        wait(cx, h, &ws, "asked again when due", |w| w.dbg.st.contains_key(&root) && !w.dbg.retry.contains_key(&root));
        assert_eq!(retry_after(1, "Tern on that machine does not know \"dap\""), std::time::Duration::from_secs(120));
        assert_eq!((retry_after(1, "no link"), retry_after(3, "no link"), retry_after(20, "no link")), (std::time::Duration::from_secs(2), std::time::Duration::from_secs(8), std::time::Duration::from_secs(60)));
        // the heartbeat: this Mac hears the window shows the project
        dap::tests::set_seen(&root, 0);
        cx.update(|cx| ws.update(cx, |w, _| w.debug_heartbeat()));
        assert!(dap::tests::seen_of(&root) > 0, "the heartbeat is a look");
        // closed: what the window kept of it is let go
        cx.update(|cx| ws.update(cx, |w, cx| { w.dbg.console.insert(root.clone(), (0, vec![Line { kind: "out".into(), text: "x".into(), open: false }])); w.saved.projects.retain(|p| p.root != root); w.debug_tick(cx); }));
        assert!(cx.read(|cx| !ws.read(cx).dbg.console.contains_key(&root) && !ws.read(cx).dbg.st.contains_key(&root)));
    }

    /// A stand-in for the Java helper (jdtls with java-debug): answers the java-debug commands; startDebugSession opens
    /// a port where each connection is the fake debugger (core/dap.rs fake) over TCP. Every command is logged.
    fn fake_jdtls(dir: &std::path::Path, dap: &std::path::Path, main_file: &str) -> std::path::PathBuf {
        let script = format!(r#"#!/usr/bin/env python3
import sys, json, os, socket, subprocess, threading
inp = sys.stdin.buffer; out = sys.stdout.buffer
LOG = {log:?}
def send(m):
    b = json.dumps(m).encode(); out.write(b"Content-Length: %d\r\n\r\n" % len(b) + b); out.flush()
def read():
    n = None
    while True:
        l = inp.readline()
        if not l: return None
        l = l.strip()
        if not l:
            if n is not None: break
            continue
        if l.lower().startswith(b"content-length:"): n = int(l.split(b":")[1])
    return json.loads(inp.read(n))
def serve(s):
    while True:
        c, _ = s.accept()
        subprocess.Popen([{dap:?}], stdin=c.fileno(), stdout=c.fileno())
while True:
    m = read()
    if m is None: break
    meth = m.get("method"); p = m.get("params") or {{}}
    if "id" not in m or meth is None: continue
    r = None
    if meth == "initialize": r = {{"capabilities": {{"executeCommandProvider": {{"commands": ["vscode.java.startDebugSession"]}}}}}}
    elif meth == "workspace/executeCommand":
        with open(LOG, "a") as f: f.write(json.dumps(p) + "\n")
        c = p.get("command")
        if c == "vscode.java.startDebugSession":
            s = socket.socket(); s.bind(("127.0.0.1", 0)); s.listen(4); threading.Thread(target=serve, args=(s,), daemon=True).start(); r = s.getsockname()[1]
        elif c == "vscode.java.resolveMainClass": r = [{{"mainClass": "app.Main", "projectName": "app", "filePath": {main:?}}}]
        elif c == "vscode.java.resolveClasspath": r = [[], ["/p/target/classes"]]
        elif c == "vscode.java.resolveJavaExecutable": r = "/jdk/bin/java"
    elif meth == "shutdown": r = None
    send({{"jsonrpc": "2.0", "id": m["id"], "result": r}})
"#, log = dir.join("jdtls.log").to_string_lossy(), dap = dap.to_string_lossy(), main = main_file);
        let p = dir.join("fake-jdtls"); std::fs::write(&p, script).unwrap();
        use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }
    /// (0.9.1 review) Java debugging: Start asks the project's Java helper (jdtls with Microsoft's java-debug) for its
    /// debugger's port, the open file's main class, its class path and Java, and the session runs where the project is
    /// on that port: it stops at a breakpoint like any other.
    #[gpui_kit::test]
    fn java_debugging_asks_the_java_helper_for_its_debugger(cx: &mut TestAppContext) {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("tern-dbgui-java-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join("src/app")).unwrap();
        let root = std::fs::canonicalize(&d).unwrap().to_string_lossy().to_string();
        std::fs::write(format!("{root}/prog.py"), dap::fake::PROGRAM).unwrap();
        let main = format!("{root}/src/app/Main.java"); std::fs::write(&main, "package app;\nclass Main { public static void main(String[] a) {} }\n").unwrap();
        std::fs::create_dir_all(format!("{root}/.vscode")).unwrap();
        std::fs::write(format!("{root}/.vscode/launch.json"), format!("{{\"configurations\": [{{\"type\": \"java\", \"request\": \"launch\", \"name\": \"Java\", \"mainClass\": \"\", \"program\": \"{root}/prog.py\"}}]}}")).unwrap();
        let dapbin = dap::fake::adapter("java");
        let jd = fake_jdtls(&d, &dapbin, &main);
        // java-debug is here already (nothing is downloaded by a test)
        let jdir = ad::dir().join("java-debug"); std::fs::create_dir_all(&jdir).unwrap();
        let crate::core::lsp_recipes::Install::Download(a) = ad::adapter("java").unwrap().recipe.install else { panic!() };
        std::fs::write(jdir.join(a[0].bin), "jar").unwrap(); std::fs::write(jdir.join(crate::core::lsp_recipes::COMPLETE), "").unwrap();
        let mut st = crate::uitests::state(json!([]), json!({}));
        st["projects"][0]["root"] = json!(root);
        let (h, ws) = crate::uitests::open(cx, st);
        cx.executor().allow_parking();
        cx.update(|cx| ws.update(cx, |w, _| *w.lsp.test_bin.lock().unwrap() = Some(jd.clone())));
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&main, window, cx))).unwrap(); frame(cx, h);
        wait(cx, h, &ws, "the Java helper runs", |w| w.lsp.running(&root).iter().any(|(_, s)| s.group == "java"));
        dap::toggle(&root, &format!("{root}/prog.py"), 4);
        cx.update(|cx| ws.update(cx, |w, cx| { w.dbg.shown = true; w.debug_load_configs(cx); cx.notify(); }));
        wait(cx, h, &ws, "the configurations", |w| w.dbg.configs.get(&root).is_some_and(|c| c.1.iter().any(|x| x.name == "Java")));
        cx.update(|cx| ws.update(cx, |w, cx| w.debug_start(Some("Java".into()), cx)));
        wait(cx, h, &ws, "stopped at the breakpoint", |w| stopped_at(w, 4));
        let asked: Vec<String> = std::fs::read_to_string(d.join("jdtls.log")).unwrap().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| v["command"].as_str().map(str::to_string)).collect();
        assert_eq!(asked[0], "vscode.java.startDebugSession", "{asked:?}");
        assert!(asked.iter().any(|c| c == "vscode.java.resolveMainClass") && asked.iter().any(|c| c == "vscode.java.resolveClasspath"), "{asked:?}");
        let launch = dap::fake::log(&dapbin).into_iter().find(|m| m["command"] == "launch").expect("launched over the helper's port");
        assert_eq!((launch["arguments"]["mainClass"].clone(), launch["arguments"]["projectName"].clone(), launch["arguments"]["classPaths"].clone(), launch["arguments"]["javaExec"].clone()), (json!("app.Main"), json!("app"), json!(["/p/target/classes"]), json!("/jdk/bin/java")));
        assert!(launch["arguments"].get("debugServer").is_none());
        dap::stop(&root, "stopped");
        cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None)));
        let _ = std::fs::remove_dir_all(&jdir); let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_name_under_the_pointer() {
        let r = Rope::from("  total = user.items[0] + $this->count\nif x:\n");
        let at = |s: &str| r.to_string().find(s).unwrap() + 1;
        assert_eq!(expr_at(&r, at("total")).as_deref(), Some("total"));
        assert_eq!(expr_at(&r, at("items")).as_deref(), Some("user.items"));
        assert_eq!(expr_at(&r, at("count")).as_deref(), Some("$this->count"));
        assert_eq!(expr_at(&r, at("if")), None, "a keyword");
        assert_eq!(expr_at(&r, at("= user") - 1), None, "white space");
    }
}
