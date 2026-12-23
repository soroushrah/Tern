//! (0.12.0) Tabs and panels in windows of their own, all in one Tern (plans/0.12.0-windows.md); (0.13.0) project
//! windows; (0.14.1) one registry, one coordinate space, one drag (plans/design-0.14.1-windows.md).
//!
//! Every window belongs to the running Tern and is in one registry (`Wins`): the main window, project windows (a whole
//! workspace with its own projects) and windows that hold tabs ("pieces": a file, a Claude session, a database tab, a
//! web page, a terminal, or a whole panel). A piece is not copied: it stays where it lives (the project's tabs,
//! sessions, the database tabs…), and a whole window leaves out what another window holds.
//!
//! How a window of its own draws: the same Workspace draws it, with that window's own context put in for the time it
//! draws or handles an event (its project, its shown tab, its page's address bar…), and the main window's put back
//! after (`enter` / `leave`). So every panel's code works there unchanged, and acts on what that window shows.
//!
//! Where windows are, and the pointer, come from the desktop (`ui::desk`), never from a window's own events. A tab
//! drag is one state machine (`ui::drag`): inside a bar it reorders, out of it the tab becomes a window, over any bar
//! that can hold it it goes there; the only tab of a window moves that window (macOS moves it).
#[allow(unused_imports)] use crate::ui::parts::{OVER};
use crate::core::store::{Piece, SavedWin, WinPlace};
use crate::theme::{Theme, SANS};
use crate::ui::desk::{self, dpt, DPt, DRect, Desk, Native};
use crate::ui::drag::{self, Drag, Effect, Facts, Grab, Input, Slot};
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, FontWeight, Pixels, SharedString, WeakEntity, Window};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The main window's id (windows of their own count from 1).
pub const MAIN: u64 = 0;
/// How far a tab may wobble outside its bar while reordering before it tears off (Sublime Text's one pixel is a known
/// complaint; Chrome keeps a margin too).
pub const MARGIN: f32 = 28.;
/// Where a window of its own has its first tab (after the traffic lights) and how tall its bar is.
pub const BAR_X: f32 = 84.;
pub const BAR_Y: f32 = 6.;
pub const BAR_H: f32 = 40.;

/// (0.14.1) What a window is. Every rule that differs between windows asks its kind, nowhere a window's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinKind {
    /// the main window: a whole workspace, always there; its projects are those no project window holds
    Main,
    /// a project window: a whole workspace with its own projects (its pieces, kind "project")
    Project,
    /// a window holding tabs and panels (its pieces)
    Tabs,
}
impl WinKind {
    /// A whole workspace (its own bars, file tree, rail…), not a window of tabs.
    pub fn whole(self) -> bool { self != WinKind::Tabs }
    /// Carried by its only tab, it may join another window's bar at the drop (the main window is never carried into
    /// another: it would be left empty).
    pub fn can_join(self) -> bool { self != WinKind::Main }
    /// Its top-level tabs are kept in its list (a tabs window's tabs, a project window's projects), else shown through
    /// its own bars (a whole window's files, sessions…; the main window's projects are the projects no window holds).
    pub fn lists(self, piece_kind: &str) -> bool { match self { WinKind::Tabs => true, WinKind::Project => piece_kind == "project", WinKind::Main => false } }
}
/// (0.14.1) Why a window opens: where it goes, and how it opens from a window in full screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening { TearOff, MoveTab, NewWindow, Restore }
/// How a window opens beside a full-screen one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement { Normal, OverFullScreen, OwnFullScreen }
impl Opening {
    /// A tab torn off or moved opens over the full-screen window, in its Space (Chrome, 0.13.0); New Window opens full
    /// screen in a Space of its own (Safari, JetBrains: a window of its own, never glued to another); a restored window
    /// at its saved place.
    pub fn placement(self, from_full: bool) -> Placement {
        match (self, from_full) { (Opening::TearOff | Opening::MoveTab, true) => Placement::OverFullScreen, (Opening::NewWindow, true) => Placement::OwnFullScreen, _ => Placement::Normal }
    }
}

/// What differs per window: put into the Workspace while that window draws or handles an event.
pub struct Ctx {
    pub active_id: Option<String>,
    pub center: Center,
    pub db_active: Option<String>,
    pub web_active: Option<String>,
    pub active_term: Option<String>,
    pub show_dbg: bool,
    pub web_urlbox: Option<Entity<gpui_component::input::InputState>>,
    pub web_urlbox_for: Option<String>,
    pub web_find: Option<Entity<gpui_component::input::InputState>>,
    pub web_find_count: Option<usize>,
    pub web_shown: Option<String>,
    pub web_url_force: bool,
    /// (0.13.0) a whole workspace (the main window, a project window): its active project is its own (None: its
    /// welcome screen), and so are Claude's panel and the terminal shown or not
    pub full: bool,
    pub show_claude: bool,
    /// (0.17.1) its file tree is shown (it was one for every window: Databases in one window would hide another's tree)
    pub show_tree: bool,
    pub show_term: bool,
    pub term_max: bool,
    /// (0.13.0) its file tree's scroll and the file it last showed (each whole window keeps its own: they flipped
    /// between windows at every frame)
    pub tree_scroll: Option<gpui_kit::UniformListScrollHandle>,
    pub tree_revealed: Option<String>,
    pub tree_reveal_for: Option<String>,
    /// (0.13.0) its Review (what it compares, and the view made of it): two windows on Review made their diffs again
    /// in turn at every frame
    pub review: Option<crate::ui::review::ReviewReq>,
    pub review_ui: Option<crate::ui::review::ReviewUi>,
}
impl Default for Ctx {
    fn default() -> Self { Ctx { active_id: None, center: Center::Editor, db_active: None, web_active: None, active_term: None, show_dbg: false, web_urlbox: None, web_urlbox_for: None, web_find: None, web_find_count: None, web_shown: None, web_url_force: false, full: false, show_claude: false, show_tree: false, show_term: false, term_max: false, tree_scroll: None, tree_revealed: None, tree_reveal_for: None, review: None, review_ui: None } }
}

/// (0.14.1) A window's native side: its GPUI handle, its macOS window, the title last given to macOS. The same record
/// for every window, the main one too.
#[derive(Clone, Default)]
pub struct Handle { pub gpui: Option<AnyWindowHandle>, pub ns: usize, pub title: String }

/// A window of its own (a project window or a window of tabs).
pub struct Win {
    pub id: u64,
    pub kind: WinKind,
    pub h: Handle,
    pub pieces: Vec<Piece>,
    pub active: usize,
    /// its own context (see `Ctx`), kept between its frames
    pub ctx: Ctx,
    /// why it opens, where (its top left on the desktop) and its size: only until it is open; then the desktop says
    pub opening: Opening,
    pub open_at: DPt,
    pub size: gpui_kit::Size<Pixels>,
    /// its saved place (display, bounds, full screen), written when it moves or resizes
    pub place: Option<WinPlace>,
    /// (0.13.0) opened over a full-screen Tern window, in its Space (an ordinary window again once none is full screen)
    pub over_full: bool,
    /// (0.13.0) the whole window it was torn out of: a panel there shows that window's project, it goes with that
    /// window (⌘M, the Dock), and to the main window when that window closes
    pub owner: u64,
    /// (0.13.0) a project window that has held a project (an empty one made by File → New Window stays until it has)
    pub ever: bool,
}

/// (0.14.1) Where each window's tab bars and tabs were drawn last (window, key) → bounds inside that window. Owned by
/// the registry and shared with the drawing closures that record them.
pub type Geo = Rc<RefCell<crate::ui::parts::GeoMap>>;

/// What the Workspace knows about its windows: the one registry.
pub struct Wins {
    /// the main window's native side (it is always there; its context is the home context)
    pub main: Handle,
    /// the windows of their own
    pub list: Vec<Win>,
    pub next: u64,
    /// the window used last (a click, a key, brought to the front): popups, Settings and messages open there
    pub in_use: u64,
    /// the window that draws the popups and messages now (stays while a popup is open)
    pub layer: u64,
    /// the window whose context is in the Workspace now (None: the main window's)
    pub cur: Option<Entered>,
    /// (0.14.1) the tab drag (one at a time; `ui::drag`)
    pub drag: Drag,
    /// a carried window's tab would go here (the line in that bar)
    pub hint: Option<Slot>,
    /// the drag's clock is running (it reads the pointer and its button while a drag is on)
    pub ticking: bool,
    /// (0.14.2) the tab lifted in a bar now and where its window draws it (from `drag.lifted()`, worked out when the
    /// drag steps, never while drawing); each tab's last place, for sliding (`ui::tablift`); tabs keep sliding into
    /// their places until this time after a drag ends
    pub lift: Option<crate::ui::tablift::Lifted>,
    pub slides: crate::ui::tablift::Slides,
    /// the bars a tab is sorted in (its own, and the one it is in now), kept a moment after the drag ends
    pub settle: Option<(std::time::Instant, Vec<(u64, String)>)>,
    /// the desktop (AppKit's; a fake one in tests)
    pub desk: Rc<dyn Desk>,
    pub geo: Geo,
    /// (0.14.1) each window's root takes the keyboard when nothing in it has it (a press there), so its Esc reaches
    /// the drag
    pub root_focus: Option<gpui_kit::FocusHandle>,
    /// the Tern windows that are active (in front with the keyboard)
    pub active: std::collections::HashSet<u64>,
    /// windows saved last time, opened once the main window is up
    pub restore: Option<Vec<SavedWin>>,
    /// a window of its own was closed by its red button: its tabs were closed (or asked about)
    pub closing: std::collections::HashSet<u64>,
    /// a tab's right-click menu for windows (the tab, where)
    pub tab_menu: Option<(Piece, gpui_kit::Point<Pixels>)>,
    /// an input's first window (where it was made) and the other windows it got focus hooks for (see `adopt_*`)
    pub home: HashMap<gpui_kit::EntityId, gpui_kit::WindowId>,
    pub adopted: std::collections::HashSet<(gpui_kit::EntityId, gpui_kit::WindowId)>,
    pub adopt_subs: Vec<gpui_kit::Subscription>,
    /// windows minimized with a whole window (whole window, window): they come back with it; one minimized by itself stays
    pub min_with: Vec<(u64, u64)>,
    /// saved windows whose tabs are not there yet (database consoles made when their view first draws, sessions coming
    /// from another machine): tried again for a while, and kept in the saved state meanwhile
    pub pending: Vec<SavedWin>,
    pub pending_until: Option<std::time::Instant>,
    /// after an event of a window of its own: the main window comes to the front (something opened there)
    pub front_main: bool,
    /// (0.13.0) after an event of a window: this project window comes to the front (a project open there was asked for)
    pub front_other: Option<u64>,
    pub pending_tick: bool,
    /// (0.13.0) "Open <project>: This Tab / New Tab?" (the folder, "remember my choice" ticked)
    pub where_ask: Option<(String, bool)>,
    /// (0.14.1) "Close <project>?" asked while work goes on there (the project, why, what comes after)
    pub close_ask: Option<(String, String, AfterClose)>,
    /// (0.15.0) each tab bar's scroll (window, bar) and the tab shown when it was last scrolled into view (its place,
    /// how many tabs); a tab pressed and held, and its tooltip once held long enough (`Workspace::tab_held`)
    pub strips: RefCell<HashMap<(u64, String), (gpui_kit::ScrollHandle, Option<(Option<usize>, usize)>)>>,
    pub held: Option<crate::ui::tablift::Held>,
}
impl Default for Wins {
    fn default() -> Self {
        Wins { main: Handle::default(), list: vec![], next: 1, in_use: MAIN, layer: MAIN, cur: None, drag: Drag::Idle, hint: None, ticking: false, lift: None, slides: crate::ui::tablift::slides(), settle: None, desk: desk::system(), geo: Rc::default(), root_focus: None,
            active: Default::default(), restore: None, closing: Default::default(), tab_menu: None, home: HashMap::new(), adopted: Default::default(), adopt_subs: vec![], min_with: vec![],
            pending: vec![], pending_until: None, front_main: false, front_other: None, pending_tick: false, where_ask: None, close_ask: None, strips: RefCell::default(), held: None }
    }
}

/// (0.14.1) What comes after a project closes once its work going on was confirmed: nothing (its ✕, Close project), or
/// opening another one in its place (This Tab).
#[derive(Clone, Debug, PartialEq)]
pub enum AfterClose { Nothing, Open { root: String, here: u64, slot: Option<usize> } }

/// The main window's values while another window's are in.
pub struct Entered {
    pub win: u64,
    main: Ctx,
    /// the piece's project and what it showed before (its file, its session)
    proj: Option<(String, Option<String>, Option<String>)>,
    /// what was put in for the piece (to tell what an event changed)
    set_file: Option<String>,
    set_sess: Option<String>,
    set_center: Center,
    set_db: Option<String>,
    set_web: Option<String>,
    set_term: Option<String>,
    piece: Piece,
}

impl Wins {
    pub fn idx(&self, id: u64) -> Option<usize> { self.list.iter().position(|w| w.id == id) }
    pub fn get(&self, id: u64) -> Option<&Win> { self.list.iter().find(|w| w.id == id) }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Win> { self.list.iter_mut().find(|w| w.id == id) }
    /// What window `id` is (None: no such window).
    pub fn kind(&self, id: u64) -> Option<WinKind> { if id == MAIN { Some(WinKind::Main) } else { self.get(id).map(|w| w.kind) } }
    /// Its native side.
    pub fn handle(&self, id: u64) -> Option<&Handle> { if id == MAIN { Some(&self.main) } else { self.get(id).map(|w| &w.h) } }
    pub fn handle_mut(&mut self, id: u64) -> Option<&mut Handle> { if id == MAIN { Some(&mut self.main) } else { self.get_mut(id).map(|w| &mut w.h) } }
    pub fn native(&self, id: u64) -> Native { Native { id, ns: self.handle(id).map(|h| h.ns).unwrap_or(0) } }
    /// Every window as the desktop knows it (the main one first).
    pub fn natives(&self) -> Vec<Native> { std::iter::once(MAIN).chain(self.list.iter().map(|w| w.id)).map(|id| self.native(id)).collect() }
    /// Where window `id` is on the desktop now.
    pub fn frame(&self, id: u64) -> Option<DRect> { self.desk.frame(self.native(id)) }
    /// The window holding this piece (a window of its own), if any.
    pub fn holder(&self, kind: &str, id: &str) -> Option<u64> { self.list.iter().find(|w| w.pieces.iter().any(|p| p.kind == kind && p.id == id)).map(|w| w.id) }
    /// The window whose context is in now (MAIN when none).
    pub fn cur_id(&self) -> u64 { self.cur.as_ref().map(|e| e.win).unwrap_or(MAIN) }
    /// Held by a window other than the one drawing now: the one drawing leaves it out.
    pub fn elsewhere(&self, kind: &str, id: &str) -> bool { self.holder(kind, id).is_some_and(|w| w != self.cur_id()) }
    /// The piece the window drawing now shows (None: a whole window).
    pub fn cur_piece(&self) -> Option<&Piece> { self.cur.as_ref().filter(|e| e.piece.kind != "window").map(|e| &e.piece) }
    /// A window of its own showing one tab of a panel (not the whole panel): the panel's own tab bar is left out
    /// (the window's bar is its tab bar).
    pub fn own_bar_hidden(&self) -> bool { self.cur.as_ref().is_some_and(|e| e.piece.kind != "view" && e.piece.kind != "window") }
    /// The id of this GPUI window (MAIN for the main window and anything unknown).
    pub fn id_of(&self, h: AnyWindowHandle) -> u64 { self.list.iter().find(|w| w.h.gpui == Some(h)).map(|w| w.id).unwrap_or(MAIN) }
    pub fn handle_of(&self, id: u64) -> Option<AnyWindowHandle> { self.handle(id).and_then(|h| h.gpui) }
    /// A panel (Databases, Web…) is in a window of its own.
    pub fn view_out(&self, v: &str) -> Option<u64> { self.holder("view", v) }
    /// (0.13.0) A whole workspace: the main window or a project window.
    pub fn is_whole(&self, id: u64) -> bool { self.kind(id).is_some_and(WinKind::whole) }
    /// (0.13.0) The window showing a project (its project tabs hold it): a project window, else the main window.
    pub fn project_win(&self, pid: &str) -> u64 { self.holder("project", pid).unwrap_or(MAIN) }
    /// (0.14.1) Window `win` keeps this piece in its list (else it shows it through its own bars).
    pub fn lists(&self, win: u64, p: &Piece) -> bool { self.kind(win).is_some_and(|k| k.lists(&p.kind)) }
    /// (0.14.1) The line of a carried window's tab in bar `bar` of window `win` (the window drawing it).
    pub fn hint_at(&self, win: u64, bar: &str) -> Option<usize> { self.hint.as_ref().filter(|h| h.win == win && h.bar == bar).map(|h| h.index) }
    /// (0.14.1) Record where a tab bar or a tab is drawn in its window (bars: "bar:<name>"; tabs: "tab:…").
    /// (0.14.2) A bar's place is the bar as seen: inside a scrolling bar its canvas is drawn shifted by the scroll, so
    /// it is put back where the bar's clip starts (the lifted tab's clamp and the drag's hit-test read it).
    pub fn geo(&self, win: u64, key: String) -> AnyElement {
        let g = self.geo.clone();
        gpui_kit::canvas(move |b, window, _| {
            let b = if key.starts_with("bar:") { bar_seen(b, window.content_mask().bounds) } else { b };
            g.borrow_mut().insert((win, key.clone()), b);
        }, |_, _, _, _| {}).absolute().inset_0().into_any_element()
    }
    /// (0.14.2) The tabs of bar `bar` of window `win` slide into new places: it is a bar a tab is sorted in now, or
    /// was a moment ago (until it settles). No other bar ever slides.
    pub fn sliding(&self, win: u64, bar: &str) -> bool {
        self.settle.as_ref().is_some_and(|(t, bars)| (self.lift.is_some() || std::time::Instant::now() < *t) && bars.iter().any(|(w, b)| *w == win && b == bar))
    }
    /// Where a recorded bar or tab is on the desktop now.
    pub fn geo_on_desk(&self, win: u64, key: &str) -> Option<DRect> { let o = self.frame(win)?.origin(); self.geo.borrow().get(&(win, key.to_string())).map(|b| DRect::of_local(o, *b)) }
}

/// (0.14.2) Where a bar is seen: a scrolled bar's canvas starts left of (or above) its clip by the scroll; it is put
/// back at the clip's start (a bar inside its clip is left as it is).
pub fn bar_seen(b: Bounds<Pixels>, clip: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds { origin: gpui_kit::point(b.origin.x.max(clip.origin.x), b.origin.y.max(clip.origin.y)), size: b.size }
}
/// The rail's panels, top to bottom.
pub const RAIL: [&str; 6] = ["review", "agents", "docker", "web", "database", "debug"];
/// The view name of a center view.
pub fn view_of(c: Center) -> &'static str { match c { Center::Database => "database", Center::Web => "web", Center::Docker => "docker", Center::Agents => "agents", Center::Review => "review", Center::Editor => "" } }
pub fn center_of(v: &str) -> Option<Center> { match v { "database" => Some(Center::Database), "web" => Some(Center::Web), "docker" => Some(Center::Docker), "agents" => Some(Center::Agents), "review" => Some(Center::Review), _ => None } }
pub fn view_title(v: &str) -> &'static str { match v { "database" => "Databases", "web" => "Web", "docker" => "Docker", "agents" => "Agents", "review" => "Review", "debug" => "Debug", _ => "Panel" } }
fn view_icon(v: &str) -> &'static str { match v { "database" => "database", "web" => "web", "docker" => "box", "agents" => "spark", "review" => "diff", "debug" => "dbg-bug", _ => "files" } }
/// The tab bar of a whole window that holds this kind of tab.
pub fn main_bar(kind: &str) -> &'static str { match kind { "file" => "file", "session" => "session", "db" => "db", "web" => "web", "term" => "term", "project" => "project", _ => "view" } }
/// (0.15.0) An editor group's tab bar: "file" for the first (the only one when the editor is not split), "file@1",
/// "file@2" for the next ones (by place: left to right, or top to bottom). Every group is one more bar of file tabs.
pub fn file_bar(group: usize) -> String { format!("file{}", group_mark(group)) }
/// The name a group's tabs are found by in tests ("tab:<path>" in the first group, "tab@1:<path>" in the next).
pub fn tab_probe(group: usize) -> String { format!("tab{}", group_mark(group)) }
fn group_mark(group: usize) -> String { if group == 0 { String::new() } else { format!("@{group}") } }
/// (0.15.0) What a bar holds ("file" for every editor group) and which of its kind it is (an editor group's place).
pub fn bar_kind(bar: &str) -> &str { bar.split('@').next().unwrap_or(bar) }
pub fn bar_group(bar: &str) -> usize { bar.split_once('@').and_then(|(_, g)| g.parse().ok()).unwrap_or(0) }
/// (0.14.1) The bar of window `win` (of this kind) that holds a piece: a whole window's own bar for its kind, a tabs
/// window's one bar.
pub fn bar_for(kind: WinKind, p: &Piece) -> &'static str { if kind.whole() { main_bar(&p.kind) } else { "any" } }

/// What GPUI shows under the pointer while a tab is dragged: nothing (the tab itself moves in its bar; out of it, it
/// is a window).
pub struct NoGhost;
impl gpui_kit::Render for NoGhost { fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement { div() } }

/// GPUI began a drag on a tab (past its 2 pt threshold): Tern's drag takes it (`Input::Begin`). Every tab that can move
/// to a window of its own starts its drag with this.
pub fn ghost(d: &crate::ui::chat::TabDrag, grab: gpui_kit::Point<Pixels>, window: &mut Window, cx: &mut App) -> Entity<NoGhost> {
    if let Some(ws) = cx.try_global::<crate::ui::shell::WsHandle>().and_then(|h| h.0.upgrade()) {
        let (d, wh) = (d.clone(), window.window_handle());
        ws.update(cx, |w, cx| w.tab_drag_began(&d, grab, wh, cx));
    }
    cx.new(|_| NoGhost)
}

/// (0.18.1) The root view of every Tern window: the Workspace draws it (`win_view`), and what changes only around the
/// parts (a hover in a popup) tells this view, not the Workspace (which means every part, `ui/parts.rs`).
pub struct PanelWin { pub ws: WeakEntity<Workspace>, pub id: u64, /// the main window keeps the Workspace alive
    _own: Option<Entity<Workspace>> }
impl PanelWin {
    /// The main window's root.
    pub fn main(ws: Entity<Workspace>, cx: &mut App) -> Entity<PanelWin> { cx.new(|_| PanelWin { ws: ws.downgrade(), id: MAIN, _own: Some(ws) }) }
}
impl gpui_kit::Render for PanelWin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id; let root = cx.entity_id();
        crate::ui::kit::drawing(root);
        match self.ws.upgrade() { Some(ws) => ws.update(cx, |w, cx| { w.parts_begin(id, root); w.win_view(id, window, cx) }), None => div().into_any_element() }
    }
}

impl Workspace {
    // ------------------------------------------------------------------------------------------------ context

    /// Put window `id`'s context in (its project, its shown tab, its address bar…). False when it has nothing to show.
    pub fn ctx_enter(&mut self, id: u64) -> bool {
        if self.wins.cur.as_ref().is_some_and(|e| e.win == id) { return true }
        self.ctx_leave(false);
        let Some(i) = self.wins.idx(id) else { return false };
        // (0.13.0) a project window: a whole workspace with its own projects
        if self.wins.list[i].kind == WinKind::Project {
            let mut own = std::mem::take(&mut self.wins.list[i].ctx);
            own.full = true;
            let mine: Vec<String> = self.wins.list[i].pieces.iter().map(|p| p.id.clone()).collect();
            if !own.active_id.as_ref().is_some_and(|a| mine.contains(a)) { own.active_id = mine.get(self.wins.list[i].active).or(mine.first()).cloned(); }
            let main = self.ctx_swap(own, true);
            let piece = Piece { kind: "window".into(), id: id.to_string(), pid: String::new() };
            self.wins.cur = Some(Entered { win: id, main, proj: None, set_file: None, set_sess: None, set_center: self.center, set_db: None, set_web: None, set_term: None, piece });
            return true
        }
        let n = self.wins.list[i].pieces.len(); if n == 0 { return false }
        if self.wins.list[i].active >= n { self.wins.list[i].active = n - 1; }
        let piece = self.wins.list[i].pieces[self.wins.list[i].active].clone();
        let owner = self.wins.list[i].owner;
        let own = std::mem::take(&mut self.wins.list[i].ctx);
        let main = self.ctx_swap(own, false);
        // (a panel shows the project its window shows (0.13.0: the project window it came from); a tab its own project)
        if piece.kind != "view" && !piece.pid.is_empty() && self.saved.projects.iter().any(|p| p.id == piece.pid) { self.saved.active_id = Some(piece.pid.clone()); }
        else if piece.kind == "view" && owner != MAIN { if let Some(a) = self.wins.get(owner).and_then(|w| w.ctx.active_id.clone()).filter(|a| self.saved.projects.iter().any(|p| &p.id == a)) { self.saved.active_id = Some(a); } }
        let pid = self.saved.active_id.clone();
        let proj = pid.as_ref().and_then(|pid| self.saved.projects.iter().find(|p| &p.id == pid)).map(|p| (p.id.clone(), p.active.clone(), p.active_session.clone()));
        let (mut set_file, mut set_sess) = (proj.as_ref().and_then(|p| p.1.clone()), proj.as_ref().and_then(|p| p.2.clone()));
        match piece.kind.as_str() {
            "file" => { self.center = Center::Editor; if let Some(p) = self.project_mut() { p.active = Some(piece.id.clone()); } set_file = Some(piece.id.clone()); }
            "session" => { if let Some(p) = self.project_mut() { p.active_session = Some(piece.id.clone()); } set_sess = Some(piece.id.clone()); }
            "db" => { self.center = Center::Database; self.db.active = Some(piece.id.clone()); }
            "web" => { self.center = Center::Web; self.web.active = Some(piece.id.clone()); }
            "term" => { self.active_term = Some(piece.id.clone()); }
            "view" => { if let Some(c) = center_of(&piece.id) { self.center = c; } if piece.id == "debug" { self.dbg.shown = true; } }
            _ => {}
        }
        self.wins.cur = Some(Entered { win: id, main, proj, set_file, set_sess, set_center: self.center, set_db: self.db.active.clone(), set_web: self.web.active.clone(), set_term: self.active_term.clone(), piece });
        true
    }
    /// (0.13.0) A project window's context goes back: what it showed is kept as its own; a project open in another
    /// window is shown there (that window comes to the front) instead of twice. (0.14.1: a project opened in it is put
    /// there by `open_project_in`, at its place; nothing is adopted here behind its back.)
    fn ctx_leave_full(&mut self, e: Entered) -> bool {
        let win = e.win;
        let now = self.saved.active_id.clone();
        let mut own = self.ctx_swap(e.main, true);
        own.full = true;
        let was = self.wins.get(win).and_then(|w| w.pieces.get(w.active).map(|p| p.id.clone()));
        let mut changed = false;
        match now.clone() {
            Some(a) if self.wins.get(win).is_some_and(|w| w.pieces.iter().any(|p| p.id == a)) => { if let Some(w) = self.wins.get_mut(win) { if let Some(i) = w.pieces.iter().position(|p| p.id == a) { w.active = i; } } own.active_id = Some(a); }
            Some(a) if self.saved.projects.iter().any(|p| p.id == a) => {
                // open in another window: that window shows it and comes to the front; this one keeps what it showed
                let other = self.wins.project_win(&a);
                own.active_id = was.clone();
                if other == MAIN { self.saved.active_id = Some(a.clone()); self.refresh_project(); self.wins.front_main = true; }
                else if let Some(w) = self.wins.get_mut(other) { if let Some(i) = w.pieces.iter().position(|p| p.id == a) { w.active = i; } w.ctx.active_id = Some(a.clone()); self.wins.front_other = Some(other); }
                changed = true;
            }
            _ => { own.active_id = self.wins.get(win).and_then(|w| w.pieces.get(w.active.min(w.pieces.len().saturating_sub(1)))).map(|p| p.id.clone()); }
        }
        if own.active_id != was { changed = true; }
        if let Some(w) = self.wins.get_mut(win) { w.ctx = own; }
        changed
    }
    /// Put the main window's context back. After an event (`from_event`), what the event opened goes where it belongs:
    /// a tab of the same kind as the window's (a file opened from a file window…) joins that window; anything else
    /// (a file opened from a chat window, Review…) opens in the main window, as it would have there.
    pub fn ctx_leave(&mut self, from_event: bool) { let _ = self.ctx_leave_changed(from_event); }
    /// The same; true when the event changed what a window shows (a tab joined, something opened in the main window).
    pub fn ctx_leave_changed(&mut self, from_event: bool) -> bool {
        let Some(e) = self.wins.cur.take() else { return false };
        if self.wins.kind(e.win) == Some(WinKind::Project) { return self.ctx_leave_full(e) }
        let (c0, a0, db0, web0, t0) = (e.main.center, e.main.active_id.clone(), e.main.db_active.clone(), e.main.web_active.clone(), e.main.active_term.clone());
        let win = e.win;
        // the window's tab closed in this event: what became active is not "opened" there
        let from_event = from_event && self.piece_alive(&e.piece);
        let pid = e.proj.as_ref().map(|p| p.0.clone());
        let now_file = pid.as_ref().and_then(|pid| self.saved.projects.iter().find(|p| &p.id == pid)).and_then(|p| p.active.clone());
        let now_sess = pid.as_ref().and_then(|pid| self.saved.projects.iter().find(|p| &p.id == pid)).and_then(|p| p.active_session.clone());
        let (now_center, now_db, now_web, now_term) = (self.center, self.db.active.clone(), self.web.active.clone(), self.active_term.clone());
        let now_active_id = self.saved.active_id.clone();
        // what the window keeps for itself
        let mut own = self.ctx_swap(e.main, false);
        own.active_id = None;
        if let Some(w) = self.wins.get_mut(win) { w.ctx = own; }
        let mut join: Vec<Piece> = vec![];
        let p = pid.clone().unwrap_or_default();
        let kind = e.piece.kind.as_str();
        // the piece's project as it was for the main window (unless the event meant the main window)
        if let Some((pid, f0, s0)) = e.proj.clone() {
            let file_changed = from_event && now_file != e.set_file;
            let sess_changed = from_event && now_sess != e.set_sess;
            if file_changed && kind == "file" { if let Some(f) = now_file.clone() { join.push(Piece { kind: "file".into(), id: f, pid: p.clone() }); } }
            if sess_changed && kind == "session" { if let Some(s) = now_sess.clone() { join.push(Piece { kind: "session".into(), id: s, pid: p.clone() }); } }
            if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == pid) {
                if !file_changed || kind == "file" { q.active = f0; }
                if !sess_changed || kind == "session" { q.active_session = s0; }
            }
            // opened from this window for the main window (a file from a chat window, a session from Agents): the main
            // window shows it, in its project, and comes to the front
            let fwd_file = file_changed && kind != "file" && now_file.is_some();
            let fwd_sess = sess_changed && kind != "session" && now_sess.is_some();
            if fwd_file || fwd_sess {
                if self.saved.active_id.as_deref() != Some(pid.as_str()) { self.switch_project(&pid); }
                if fwd_file { self.center = Center::Editor; }
                if fwd_sess { self.show_claude = true; }
                self.wins.front_main = true;
            }
        }
        if from_event {
            if now_db != e.set_db && kind == "db" { if let Some(d) = now_db.clone() { join.push(Piece { kind: "db".into(), id: d, pid: p.clone() }); } }
            else if now_db != e.set_db && kind != "view" { self.db.active = now_db; }
            if now_web != e.set_web && kind == "web" { if let Some(d) = now_web.clone() { join.push(Piece { kind: "web".into(), id: d, pid: p.clone() }); } }
            else if now_web != e.set_web && kind != "view" { self.web.active = now_web; }
            if now_term != e.set_term && kind == "term" { if let Some(d) = now_term.clone() { join.push(Piece { kind: "term".into(), id: d, pid: p.clone() }); } }
            else if now_term != e.set_term { self.active_term = now_term; }
            // another view asked for (Review from a file window, a page from Docker…): the main window shows it
            if now_center != e.set_center && !(kind == "view" && center_of(&e.piece.id) == Some(now_center)) { self.center = now_center; }
            // a project chosen there (one that is still open): the main window follows
            if now_active_id != pid && now_active_id.as_ref().is_some_and(|a| self.saved.projects.iter().any(|p| &p.id == a)) { self.saved.active_id = now_active_id; }
        }
        let changed = !join.is_empty() || self.wins.front_main || self.center != c0 || self.saved.active_id != a0 || self.db.active != db0 || self.web.active != web0 || self.active_term != t0;
        for j in join { if !self.wins.list.iter().any(|w| w.pieces.contains(&j)) { if let Some(w) = self.wins.get_mut(win) { let at = (w.active + 1).min(w.pieces.len()); w.pieces.insert(at, j); w.active = at; } } else if let Some(h) = self.wins.holder(&j.kind, &j.id).filter(|h| *h == win) { if let Some(w) = self.wins.get_mut(h) { if let Some(i) = w.pieces.iter().position(|x| *x == j) { w.active = i; } } } }
        changed
    }
    /// Swap the per-window values with `c`; returns what was in.
    /// (`full`: to or from a project window, whose project, Claude panel and terminal are its own too)
    fn ctx_swap(&mut self, c: Ctx, full: bool) -> Ctx {
        let old = Ctx {
            active_id: self.saved.active_id.clone(), center: self.center, db_active: self.db.active.take(), web_active: self.web.active.take(), active_term: self.active_term.take(), show_dbg: self.dbg.shown,
            web_urlbox: self.web.urlbox.take(), web_urlbox_for: self.web.urlbox_for.take(), web_find: self.web.find.take(), web_find_count: self.web.find_count.take(), web_shown: self.web.shown.take(), web_url_force: self.web.url_force,
            full, show_claude: self.show_claude, show_tree: self.saved.show_tree, show_term: self.show_term, term_max: self.term_max,
            tree_scroll: if full { Some(std::mem::take(&mut self.tree.scroll)) } else { None }, tree_revealed: if full { self.tree.revealed.take() } else { None }, tree_reveal_for: if full { self.tree.reveal_for.take() } else { None },
            review: if full { self.review.take() } else { None }, review_ui: if full { self.review_ui.take() } else { None },
        };
        if full { self.saved.active_id = c.active_id.filter(|a| self.saved.projects.iter().any(|p| &p.id == a)); self.show_claude = c.show_claude; self.saved.show_tree = c.show_tree; self.show_term = c.show_term; self.term_max = c.term_max;
            self.tree.scroll = c.tree_scroll.unwrap_or_else(gpui_kit::UniformListScrollHandle::new); self.tree.revealed = c.tree_revealed; self.tree.reveal_for = c.tree_reveal_for; self.review = c.review; self.review_ui = c.review_ui; }
        else if c.active_id.as_ref().is_some_and(|a| self.saved.projects.iter().any(|p| &p.id == a)) { self.saved.active_id = c.active_id; }
        self.center = c.center; self.db.active = c.db_active; self.web.active = c.web_active; self.active_term = c.active_term; self.dbg.shown = c.show_dbg;
        self.web.urlbox = c.web_urlbox; self.web.urlbox_for = c.web_urlbox_for; self.web.find = c.web_find; self.web.find_count = c.web_find_count; self.web.shown = c.web_shown; self.web.url_force = c.web_url_force;
        old
    }
    /// An event (or a menu action) arrives in this window: it becomes the window in use, and its context is in until
    /// the event is handled (put back right after, also after what the event deferred).
    pub fn act_in(&mut self, window: &Window, cx: &mut Context<Self>) {
        let id = self.wins.id_of(window.window_handle());
        self.set_in_use(id);
        if id == MAIN { self.ctx_leave(false); return }
        if self.wins.cur_id() == id { return }
        if !self.ctx_enter(id) { return }
        let weak = cx.weak_entity();
        cx.defer(move |cx| cx.defer(move |cx| { let _ = weak.update(cx, |w, cx| { if w.wins.cur_id() == id { w.ctx_leave(true); w.after_event(cx); cx.notify(); } }); }));
    }
    /// After an event of a window of its own: what it changed is saved; the main window comes to the front when
    /// something opened there.
    fn after_event(&mut self, cx: &mut Context<Self>) {
        self.wins_changed(cx);
        if std::mem::take(&mut self.wins.front_main) { self.win_front(MAIN, cx); }
        if let Some(o) = self.wins.front_other.take() { self.win_front(o, cx); }
    }
    /// An event that does not make the window the one in use (the pointer moving over it, a scroll): its context only.
    pub fn ctx_for(&mut self, window: &Window, cx: &mut Context<Self>) {
        let id = self.wins.id_of(window.window_handle());
        if id == MAIN { self.ctx_leave(false); return }
        if self.wins.cur_id() == id || !self.ctx_enter(id) { return }
        let weak = cx.weak_entity();
        // (the pointer moving or a scroll redraws nothing by itself: only when it changed what a window shows)
        cx.defer(move |cx| cx.defer(move |cx| { let _ = weak.update(cx, |w, cx| { if w.wins.cur_id() == id && w.ctx_leave_changed(true) { w.after_event(cx); cx.notify(); } }); }));
    }
    /// The window in use changes: popups follow it unless one is open (it stays where it was asked for).
    pub fn set_in_use(&mut self, id: u64) {
        if self.wins.in_use == id { return }
        self.wins.in_use = id;
        if !self.modal_open() { self.wins.layer = id; }
    }
    /// A card, popup or menu is drawn over the window now.
    pub fn modal_open(&self) -> bool {
        self.web.cert.is_some() || self.gh_signin.is_some() || self.cs_claude_ask.is_some() || self.cs_stop_ask.is_some() || self.team_dlg.is_some() || self.dd.is_some() || self.copy_ask.is_some() || self.overlay.is_some() || self.choice.is_some() || self.popup.is_some() || self.db.confirm.is_some() || self.docker.confirm.is_some() || self.quit_ask
            || self.wins.where_ask.is_some() || self.wins.close_ask.is_some() || self.term_ask.is_some() || self.remote.ask.is_some() || self.files.ask.is_some() || self.files.mover.is_some() || self.files.ai_new.is_some() || self.db.rec.is_some() || self.db.confirm.is_some()
    }

    // ------------------------------------------------------------------------------------------------ inputs

    /// A text box hears focus and blur only in the window it was made in (gpui-component hooks them there): drawn in
    /// another window, its caret would not show when focused there, and its Focus / Blur events (the chat's warm-up,
    /// renames kept on blur) would not come. Here it gets that window's hooks too (once per box and window), so a box
    /// moved with its tab keeps working, its text, cursor and undo history kept.
    fn adopt_any(&mut self, id: gpui_kit::EntityId, fh: gpui_kit::FocusHandle, window: &mut Window, cx: &mut Context<Self>, on_focus: impl Fn(&mut Window, &mut App) + 'static, on_blur: impl Fn(&mut App) + 'static) {
        let wid = window.window_handle().window_id();
        let home = *self.wins.home.entry(id).or_insert(wid);
        if home == wid || !self.wins.adopted.insert((id, wid)) { return }
        let s1 = cx.on_focus(&fh, window, move |_, window, cx| on_focus(window, cx));
        let s2 = cx.on_blur(&fh, window, move |_, _, cx| on_blur(cx));
        self.wins.adopt_subs.push(s1); self.wins.adopt_subs.push(s2);
    }
}
macro_rules! adopt_fn { ($name:ident, $t:ty) => {
    impl Workspace {
        pub fn $name(&mut self, e: &Entity<$t>, window: &mut Window, cx: &mut Context<Self>) {
            let fh = gpui_kit::Focusable::focus_handle(e.read(cx), cx);
            let (w1, w2) = (e.downgrade(), e.downgrade());
            self.adopt_any(e.entity_id(), fh, window, cx,
                move |window, cx| { let _ = w1.update(cx, |s, cx| { s.focus(window, cx); cx.emit(gpui_component::input::InputEvent::Focus); }); },
                move |cx| { let _ = w2.update(cx, |_, cx| cx.emit(gpui_component::input::InputEvent::Blur)); });
        }
    }
}; }
adopt_fn!(adopt_input, gpui_component::input::InputState);
adopt_fn!(adopt_textarea, gpui_component::input::TextareaState);
adopt_fn!(adopt_editor, gpui_component::input::EditorState);

impl Workspace {
    // ------------------------------------------------------------------------------------------------ moving tabs

    /// The project a piece belongs to.
    pub fn piece_pid(&self, kind: &str, id: &str) -> String {
        match kind {
            // (0.15.0) a file of any editor group
            "file" => self.saved.projects.iter().filter(|p| crate::core::editx::open_files(p).iter().any(|t| t == id)).map(|p| p.id.clone()).find(|pid| Some(pid) == self.saved.active_id.as_ref()).or_else(|| self.saved.projects.iter().find(|p| crate::core::editx::open_files(p).iter().any(|t| t == id)).map(|p| p.id.clone())),
            "session" => self.saved.projects.iter().find(|p| p.sessions.iter().any(|s| s.id == id)).map(|p| p.id.clone()),
            "db" => self.db.tabs.iter().find(|t| t.id == id).map(|t| t.project.clone()),
            "web" => self.web.tabs.iter().find(|t| t.id == id).map(|t| t.project.clone()),
            "term" => self.terms.iter().find(|t| t.id == id).map(|t| t.proj.clone()),
            "project" => Some(id.to_string()),
            _ => None,
        }.or_else(|| self.saved.active_id.clone()).unwrap_or_default()
    }
    /// The piece still exists (its tab is open, its session there…).
    pub fn piece_alive(&self, p: &Piece) -> bool {
        let proj = self.saved.projects.iter().find(|x| x.id == p.pid);
        match p.kind.as_str() {
            "file" => proj.is_some_and(|x| crate::core::editx::open_files(x).iter().any(|t| *t == p.id)),
            "session" => proj.is_some_and(|x| x.sessions.iter().any(|s| s.id == p.id)),
            "db" => self.db.tabs.iter().any(|t| t.id == p.id),
            "web" => self.web.tabs.iter().any(|t| t.id == p.id),
            "term" => self.terms.iter().any(|t| t.id == p.id),
            "view" => ["database", "web", "docker", "agents", "review", "debug"].contains(&p.id.as_str()),
            "project" => self.saved.projects.iter().any(|x| x.id == p.id),
            _ => false,
        }
    }
    /// A piece's name on its tab.
    pub fn piece_title(&self, p: &Piece) -> String {
        match p.kind.as_str() {
            "file" => p.id.rsplit('/').next().unwrap_or(&p.id).to_string(),
            "session" => self.saved.projects.iter().flat_map(|x| x.sessions.iter()).find(|s| s.id == p.id).map(|s| s.title.clone()).unwrap_or_else(|| "Claude".into()),
            "db" => self.db.tabs.iter().find(|t| t.id == p.id).map(|t| t.title.clone()).unwrap_or_else(|| "Database".into()),
            "web" => self.web.tabs.iter().find(|t| t.id == p.id).map(|t| t.title.clone()).unwrap_or_else(|| "Page".into()),
            "term" => self.terms.iter().find(|t| t.id == p.id).map(|t| t.title.clone()).unwrap_or_else(|| "Terminal".into()),
            "project" => self.saved.projects.iter().find(|x| x.id == p.id).map(|x| x.name.clone()).unwrap_or_else(|| "Project".into()),
            _ => view_title(&p.id).to_string(),
        }
    }
    /// The piece of the tab in use, for "Move Tab to New Window" (⌘ key, menu): in a window of its own its shown tab;
    /// in the main window the tab of what has the keyboard (the terminal, Claude's box), else of the view in the middle.
    pub fn piece_in_use(&self, window: &Window, cx: &App) -> Option<Piece> {
        let id = self.wins.id_of(window.window_handle());
        if !self.wins.is_whole(id) { return self.wins.get(id).and_then(|w| w.pieces.get(w.active).cloned()) }
        let p = self.project()?;
        let pid = p.id.clone();
        if self.show_term && self.proj_terms().any(|t| t.surf.focus.is_focused(window)) { return self.active_term_id().map(|t| Piece { kind: "term".into(), id: t, pid }) }
        if p.sessions.iter().any(|x| self.panes_ui.get(&x.id).is_some_and(|u| gpui_kit::Focusable::focus_handle(u.input.read(cx), cx).is_focused(window))) { return p.active_session.clone().map(|s| Piece { kind: "session".into(), id: s, pid }) }
        match self.center {
            Center::Database => self.db_shown().map(|d| Piece { kind: "db".into(), id: d, pid }),
            Center::Web => self.web_shown().map(|d| Piece { kind: "web".into(), id: d, pid }),
            Center::Docker | Center::Agents | Center::Review => Some(Piece { kind: "view".into(), id: view_of(self.center).into(), pid: String::new() }),
            Center::Editor => p.active.clone().map(|f| Piece { kind: "file".into(), id: f, pid }).or_else(|| p.active_session.clone().filter(|_| self.show_claude).map(|s| Piece { kind: "session".into(), id: s, pid: p.id.clone() })),
        }
    }
    /// Take a piece out of the window holding it (a window left empty closes, unless `keep` is that window).
    /// Terminal `id` closed: its window of its own no longer shows it.
    pub fn term_left(&mut self, id: &str, cx: &mut Context<Self>) { let p = Piece { kind: "term".into(), id: id.to_string(), pid: String::new() }; if !self.terms.iter().any(|t| t.id == id) { self.piece_take(&p, None, cx); } }
    fn piece_take(&mut self, piece: &Piece, keep: Option<u64>, cx: &mut Context<Self>) {
        let Some(h) = self.wins.holder(&piece.kind, &piece.id) else { return };
        let Some(w) = self.wins.get_mut(h) else { return };
        if let Some(i) = w.pieces.iter().position(|p| p.kind == piece.kind && p.id == piece.id) { w.pieces.remove(i); if w.active > i || w.active >= w.pieces.len() { w.active = w.active.saturating_sub(1); } }
        if w.pieces.is_empty() && keep != Some(h) { self.win_remove(h, cx); }
    }
    /// The main window shows a piece again (its panel, its tab chosen).
    fn piece_show_in_main(&mut self, p: &Piece, cx: &mut Context<Self>) { self.piece_show_in(p, main_bar(&p.kind), cx) }
    /// ... in bar `bar` of its kind (0.15.0: a file in that editor group, when the group has it; the group takes the
    /// keyboard).
    fn piece_show_in(&mut self, p: &Piece, bar: &str, cx: &mut Context<Self>) {
        match p.kind.as_str() {
            "file" => { if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == p.pid) { crate::core::editx::show_tab(q, &p.id, bar_group(bar)); } if self.saved.active_id.as_ref() == Some(&p.pid) { self.center = Center::Editor; } }
            "session" => { if self.saved.active_id.as_ref() == Some(&p.pid) { self.set_session(&p.id, cx); } else if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == p.pid) { q.active_session = Some(p.id.clone()); } self.show_claude = true; }
            "db" => { self.db.active = Some(p.id.clone()); self.center = Center::Database; self.db.hide_tabs = false; }
            "web" => { self.web.active = Some(p.id.clone()); self.center = Center::Web; self.web.hide_tabs = false; self.web.url_force = true; }
            "term" => { self.active_term = Some(p.id.clone()); self.show_term = true; }
            "view" => { if let Some(c) = center_of(&p.id) { self.center = c; } if p.id == "debug" { self.dbg.shown = true; } }
            "project" => { if self.saved.projects.iter().any(|q| q.id == p.id) { self.saved.active_id = Some(p.id.clone()); self.refresh_project(); } }
            _ => {}
        }
    }
    /// The main window stops showing a piece that leaves it: its next tab of that kind (none for a panel).
    fn main_forget(&mut self, p: &Piece) {
        let held = |w: &Wins, k: &str, id: &str| w.holder(k, id).is_some() || (k == p.kind && id == p.id);
        match p.kind.as_str() {
            // (0.15.0) each editor group that shows it shows another of its tabs
            "file" => if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == p.pid) { let wins = &self.wins; crate::core::editx::forget_shown(q, &p.id, |x| held(wins, "file", x)); },
            "session" => if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == p.pid) { if q.active_session.as_deref() == Some(&p.id) { q.active_session = q.sessions.iter().map(|s| s.id.clone()).find(|x| !held(&self.wins, "session", x)); } },
            "db" => if self.db.active.as_deref() == Some(&p.id) { self.db.active = None; },
            "web" => if self.web.active.as_deref() == Some(&p.id) { self.web.active = None; },
            "term" => if self.active_term.as_deref() == Some(&p.id) { self.active_term = None; },
            // (0.13.0) a project leaving its window: the window shows its next project (none: its welcome screen)
            "project" => if self.saved.active_id.as_deref() == Some(&p.id) { let next = self.win_projects().into_iter().filter(|x| *x != p.id).last(); self.saved.active_id = next; self.refresh_project(); },
            _ => {}
        }
    }
    /// Move a tab or panel into a new window of its own, with its top left at `at` on the desktop (None: beside the
    /// window in use). The main window shows the next tab of that kind. Returns the new window's id.
    /// (a project's own window is a window of its own, as File → New Window: from full screen, full screen in its own Space)
    pub fn move_to_new_window(&mut self, piece: Piece, at: Option<DPt>, cx: &mut Context<Self>) -> u64 { let o = if piece.kind == "project" { Opening::NewWindow } else { Opening::MoveTab }; self.move_to_new_window_as(piece, at, o, cx) }
    pub fn move_to_new_window_as(&mut self, piece: Piece, at: Option<DPt>, opening: Opening, cx: &mut Context<Self>) -> u64 {
        self.ctx_leave(false);
        let from = self.wins.holder(&piece.kind, &piece.id);
        // (0.13.0) the whole window it leaves (the main window or a project window) shows its next one instead
        let home = match from { Some(h) => self.full_of(h), None => self.piece_home(&piece) };
        if from.is_none() { let p = piece.clone(); self.in_ctx(home, |w| { w.main_forget(&p); if p.kind == "view" && center_of(&p.id) == Some(w.center) { w.center = Center::Editor; } }); }
        self.piece_take(&piece, None, cx);
        self.wins.next = self.wins.next.max(1); let id = self.wins.next; self.wins.next += 1;
        // the views' own size: a chat or a terminal narrow, a database or page wide, a project as a main window
        // (window sizes and places are the screen's points, not Tern's zoomed sizes)
        let rp = gpui_kit::px;
        // (0.14.1: a project window has the size of the window it comes from: a window of its own, as File → New Window)
        let whole = self.wins.frame(self.wins.in_use).filter(|_| !self.win_full(self.wins.in_use)).map(|f| gpui_kit::size(rp(f.w), rp(f.h))).unwrap_or(gpui_kit::size(rp(1280.), rp(820.)));
        let size = match (piece.kind.as_str(), piece.id.as_str()) { ("session", _) | ("term", _) => gpui_kit::size(rp(560.), rp(760.)), ("view", "database") | ("view", "web") | ("view", "agents") | ("view", "docker") => gpui_kit::size(rp(1180.), rp(780.)), ("project", _) => whole, _ => gpui_kit::size(rp(980.), rp(720.)) };
        // (from a menu: beside the window in use, on its display; never at a place of the main display)
        let at = at.unwrap_or_else(|| self.beside_in_use());
        let title = self.piece_title(&piece);
        let kind = if piece.kind == "project" { WinKind::Project } else { WinKind::Tabs };
        let ctx = if kind.whole() { Ctx { full: true, active_id: Some(piece.id.clone()), show_claude: self.show_claude, show_tree: self.saved.show_tree, show_term: false, ..Ctx::default() } } else { Ctx::default() };
        self.wins.list.push(Win { id, kind, h: Handle { title, ..Handle::default() }, pieces: vec![piece], active: 0, ctx, opening, open_at: at, size, place: None, over_full: false, owner: home, ever: kind.whole() });
        self.win_open(id, cx);
        self.wins_changed(cx);
        id
    }
    /// A new window's place from a menu: cascaded from the window in use, on its display (as macOS cascades a new
    /// document window).
    fn beside_in_use(&self) -> DPt {
        let o = self.wins.frame(self.wins.in_use).map(|f| f.origin()).unwrap_or_default();
        o + dpt(30., 30.)
    }
    /// (0.13.0) File → New Window: an empty project window in this Tern (its welcome screen; Open Folder… there opens
    /// the project in it). The second Tern (its own projects and sessions) is File → New Tern Instance.
    pub fn new_project_window(&mut self, cx: &mut Context<Self>) -> u64 {
        self.ctx_leave(false);
        self.wins.next = self.wins.next.max(1); let id = self.wins.next; self.wins.next += 1;
        let rp = gpui_kit::px;
        let at = self.beside_in_use();
        // (0.14.1) its size is the window in use's (a window of its own, cascaded, never a smaller window over it)
        let size = self.wins.frame(self.wins.in_use).map(|f| gpui_kit::size(rp(f.w), rp(f.h))).unwrap_or(gpui_kit::size(rp(1280.), rp(820.)));
        let ctx = Ctx { full: true, show_claude: self.show_claude, show_tree: self.saved.show_tree, ..Ctx::default() };
        self.wins.list.push(Win { id, kind: WinKind::Project, h: Handle { title: "Tern".into(), ..Handle::default() }, pieces: vec![], active: 0, ctx, opening: Opening::NewWindow, open_at: at, size, place: None, over_full: false, owner: MAIN, ever: false });
        self.win_open(id, cx);
        self.set_in_use(id);
        cx.notify();
        id
    }
    /// The whole window a window belongs to: itself (the main window, a project window), else the one it was torn
    /// out of (the main window when that one is gone).
    pub fn full_of(&self, id: u64) -> u64 { if self.wins.is_whole(id) { return id } self.wins.get(id).map(|w| w.owner).filter(|o| self.wins.is_whole(*o)).unwrap_or(MAIN) }
    /// The whole window a piece in no window of its own is shown in: its project's window (a panel: the window in use).
    pub fn piece_home(&self, p: &Piece) -> u64 {
        match p.kind.as_str() { "project" => self.wins.project_win(&p.id), "view" => self.full_of(self.wins.in_use), _ => self.wins.project_win(&p.pid) }
    }
    /// Do something in window `win`'s context (a whole window: its project, its views), the main window's put back after.
    pub fn in_ctx<R>(&mut self, win: u64, f: impl FnOnce(&mut Self) -> R) -> R {
        if win == MAIN || !self.wins.is_whole(win) { self.ctx_leave(false); return f(self) }
        let was = self.wins.cur_id();
        self.ctx_enter(win); let r = f(self); self.ctx_leave(false);
        if was != MAIN { self.ctx_enter(was); }
        r
    }
    /// The projects of the whole window whose context is in (the main window: those in no project window).
    pub fn win_projects(&self) -> Vec<String> {
        let id = self.wins.cur_id();
        if id != MAIN && self.wins.is_whole(id) { return self.wins.get(id).map(|w| w.pieces.iter().map(|p| p.id.clone()).collect()).unwrap_or_default() }
        self.saved.projects.iter().map(|p| p.id.clone()).filter(|x| self.wins.holder("project", x).is_none()).collect()
    }
    /// Move a piece into window `to` (MAIN: back to the main window), before `index` of that window's bar (None: at
    /// the end); the window it left closes when empty.
    pub fn move_to_window(&mut self, piece: Piece, to: u64, index: Option<usize>, cx: &mut Context<Self>) {
        let at = index.map(|i| (main_bar(&piece.kind).to_string(), i));
        self.move_into(piece, to, at, None, cx)
    }
    /// (0.15.0) Move a piece into bar `at.0` of window `to`, before `at.1` (None: at the end of its kind's bar); `out_of`:
    /// the bar of `to` it is dragged from (an editor group it leaves; None: it comes from another window).
    fn move_into(&mut self, piece: Piece, to: u64, at: Option<(String, usize)>, out_of: Option<String>, cx: &mut Context<Self>) {
        let index = at.as_ref().map(|a| a.1);
        self.ctx_leave(false);
        let from = self.wins.holder(&piece.kind, &piece.id);
        if !self.wins.lists(to, &piece) {
            // (0.13.0) into a whole window (the main window, a project window's bars): it shows it there
            if piece.kind == "project" && from.is_some() { let p = piece.clone(); let h = from.unwrap(); self.in_ctx(h, |w| w.main_forget(&p)); }
            else if from.is_none() && piece.kind != "project" { let home = self.piece_home(&piece); if home != to { let p = piece.clone(); self.in_ctx(home, |w| w.main_forget(&p)); } }
            self.piece_take(&piece, None, cx);
            let p = piece.clone();
            let bar = at.as_ref().map(|a| a.0.clone()).unwrap_or_else(|| main_bar(&p.kind).to_string());
            self.in_ctx(to, |w| { if let Some((b, i)) = &at { w.main_reorder(&p, b, *i, out_of.as_deref()); } w.piece_show_in(&p, &bar, cx); });
        } else {
            if from == Some(to) {
                // (0.14.1) `index` is among its other tabs (as the line shows it)
                if let (Some(w), Some(i)) = (self.wins.get_mut(to), index) { if let Some(j) = w.pieces.iter().position(|p| *p == piece) { let x = w.pieces.remove(j); let i = i.min(w.pieces.len()); w.pieces.insert(i, x); w.active = i; } }
            } else {
                if from.is_none() { let home = self.piece_home(&piece); let p = piece.clone(); self.in_ctx(home, |w| { w.main_forget(&p); if p.kind == "view" && center_of(&p.id) == Some(w.center) { w.center = Center::Editor; } }); }
                else if piece.kind == "project" { let p = piece.clone(); let h = from.unwrap(); self.in_ctx(h, |w| w.main_forget(&p)); }
                self.piece_take(&piece, Some(to), cx);
                let full = self.wins.is_whole(to);
                if let Some(w) = self.wins.get_mut(to) { let i = index.unwrap_or(w.pieces.len()).min(w.pieces.len()); w.pieces.insert(i, piece.clone()); w.active = i; if full { w.ctx.active_id = Some(piece.id.clone()); w.ever = true; } }
                // (a piece moved into a window of its own belongs to the whole window it came from)
                if !full { let o = self.piece_home(&piece); if let Some(w) = self.wins.get_mut(to) { if w.pieces.len() == 1 { w.owner = o; } } }
            }
        }
        self.wins_changed(cx);
        cx.notify();
    }
    /// Put `piece` before the `i`-th tab the main window shows in bar `bar` (the order of the project's tabs, sessions…);
    /// (0.15.0) a file into that editor group, out of group `from` (None: whichever lists it: it comes from a window of
    /// its own).
    fn main_reorder(&mut self, piece: &Piece, bar: &str, i: usize, from: Option<&str>) {
        let shown: Vec<String> = self.main_bar_items(bar).into_iter().filter(|x| *x != piece.id).collect();
        let before = shown.get(i).cloned();
        let id = piece.id.clone();
        fn put<T>(v: &mut Vec<T>, key: impl Fn(&T) -> &str, id: &str, before: Option<&String>) { let Some(j) = v.iter().position(|x| key(x) == id) else { return }; let x = v.remove(j); let at = before.and_then(|b| v.iter().position(|x| key(x) == b.as_str())).unwrap_or(v.len()); v.insert(at, x); }
        match piece.kind.as_str() {
            "file" => if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == piece.pid) { crate::core::editx::put_tab(q, &id, from.map(bar_group), bar_group(bar), before.as_deref()); },
            "session" => if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == piece.pid) { put(&mut q.sessions, |s| s.id.as_str(), &id, before.as_ref()); },
            "db" => put(&mut self.db.tabs, |t| t.id.as_str(), &id, before.as_ref()),
            "web" => put(&mut self.web.tabs, |t| t.id.as_str(), &id, before.as_ref()),
            "term" => put(&mut self.terms, |t| t.id.as_str(), &id, before.as_ref()),
            // (0.13.0) a project tab: the main window's order is the projects' order
            "project" => { let w = self.wins.cur_id(); if w != MAIN { if let Some(x) = self.wins.get_mut(w) { put(&mut x.pieces, |p| p.id.as_str(), &id, before.as_ref()); } } else { put(&mut self.saved.projects, |p| p.id.as_str(), &id, before.as_ref()); } }
            _ => {}
        }
        self.persist();
    }
    /// The ids the main window shows in a bar, in order.
    pub fn main_bar_items(&self, bar: &str) -> Vec<String> {
        if bar == "project" { return self.win_projects() }
        // (the main window or a project window drawing: what windows of their own hold is left out)
        let saved = self.wins.cur.is_none() || self.wins.is_whole(self.wins.cur_id());
        self.bar_items_for(self.saved.active_id.as_deref(), bar, saved)
    }
    /// The ids a bar of a whole window shows for its project `pid` (`out`: leaving out what windows of their own hold).
    fn bar_items_for(&self, pid: Option<&str>, bar: &str, out_held: bool) -> Vec<String> {
        let out = |k: &str, id: &str| !out_held || self.wins.holder(k, id).is_none();
        let Some(p) = pid.and_then(|pid| self.saved.projects.iter().find(|p| p.id == pid)) else { return vec![] };
        match bar_kind(bar) {
            "file" => crate::core::editx::group(p, bar_group(bar)).tabs.into_iter().filter(|x| out("file", x)).collect(),
            "session" => p.sessions.iter().map(|s| s.id.clone()).filter(|x| out("session", x)).collect(),
            "db" => self.db.tabs.iter().filter(|t| t.project == p.id).map(|t| t.id.clone()).filter(|x| out("db", x)).collect(),
            "web" => self.web.tabs.iter().filter(|t| t.project == p.id).map(|t| t.id.clone()).filter(|x| out("web", x)).collect(),
            "term" => self.terms.iter().filter(|t| t.proj == p.id).map(|t| t.id.clone()).filter(|x| out("term", x)).collect(),
            // (0.14.1) the rail's panels, in its order (a panel dropped there shows its line before its place)
            "view" => RAIL.iter().map(|v| v.to_string()).filter(|x| out("view", x)).collect(),
            _ => vec![],
        }
    }
    /// The ids whole window `win` shows in a bar, whatever context is in.
    fn main_bar_items_of(&self, win: u64, bar: &str) -> Vec<String> {
        if bar == "project" { return if win == MAIN { self.saved.projects.iter().map(|p| p.id.clone()).filter(|x| self.wins.holder("project", x).is_none()).collect() } else { self.wins.get(win).map(|w| w.pieces.iter().map(|p| p.id.clone()).collect()).unwrap_or_default() } }
        let pid = self.win_active_project(win);
        self.bar_items_for(pid.as_deref(), bar, true)
    }
    /// Every tab of every window of its own back into the main window (macOS' Window → Merge All Windows).
    pub fn merge_all_windows(&mut self, cx: &mut Context<Self>) {
        self.ctx_leave(false);
        let ids: Vec<u64> = self.wins.list.iter().map(|w| w.id).collect();
        let mut last = None;
        for id in ids { let pieces = self.wins.get(id).map(|w| w.pieces.clone()).unwrap_or_default(); for p in pieces { last = Some(p.clone()); self.piece_take(&p, None, cx); } self.win_remove(id, cx); }
        if let Some(p) = last { self.piece_show_in_main(&p, cx); }
        self.wins_changed(cx);
        cx.notify();
    }
    /// Reset Layout: everything back in the main window, which goes back to its first size in the middle of its display,
    /// and the panels to their first sizes.
    pub fn reset_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.merge_all_windows(cx);
        let d = crate::core::store::Layout::default();
        let l = &mut self.saved.layout; l.tree = d.tree; l.claude = d.claude; l.term = d.term; l.claude_h = d.claude_h; l.db = d.db; l.claude_dock = d.claude_dock; l.claude_max = false;
        self.dbg.h = crate::ui::debugui::DebugUi::default().h;
        // (the middle of the display the main window is on, on the desktop)
        if self.wins.handle_of(MAIN) == Some(window.window_handle()) {
            if let Some((w, h, at)) = self.wins.frame(MAIN).and_then(|f| desk::centered_on(&self.wins.desk.displays(), f, 1440., 900.)) { window.resize(gpui_kit::size(gpui_kit::px(w), gpui_kit::px(h))); self.wins.desk.set_top_left(self.wins.native(MAIN), at); }
        }
        self.saved.main_window = None;
        self.persist(); self.flash("Layout reset", cx); cx.notify();
    }
    /// Bring the window holding a piece to the front with that tab shown.
    pub fn reveal_piece(&mut self, kind: &str, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(h) = self.wins.holder(kind, id) else { return false };
        if let Some(w) = self.wins.get_mut(h) { if let Some(i) = w.pieces.iter().position(|p| p.kind == kind && p.id == id) { w.active = i; } }
        self.win_front(h, cx);
        cx.notify();
        true
    }
    pub fn win_front(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(h) = self.wins.handle_of(id) else { return };
        self.wins.desk.miniaturize(self.wins.native(id), false);
        cx.defer(move |cx| { let _ = h.update(cx, |_, window, _| window.activate_window()); });
        self.set_in_use(id);
    }

    // ------------------------------------------------------------------------------------------------ the windows

    /// Open window `id` (its entry is in the list): at its place, beside the others, never a native tab; beside a
    /// full-screen window as its `Opening` says.
    fn win_open(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(w) = self.wins.get(id) else { return };
        let (at, size, place, opening) = (w.open_at, w.size, w.place.clone(), w.opening);
        // a panel with its side list (Databases, Web, Docker, Agents) keeps room for both
        let wide = w.kind.whole() || w.pieces.iter().any(|p| p.kind == "view" && ["database", "web", "docker", "agents"].contains(&p.id.as_str()));
        let min = if wide { gpui_kit::size(gpui_kit::px(720.), gpui_kit::px(420.)) } else { gpui_kit::size(gpui_kit::px(380.), gpui_kit::px(260.)) };
        // on its saved display when that display is there (else the main display, inside what it shows); made during a
        // drag: on the pointer's display, exactly where the pointer has it
        let pointer = (opening == Opening::TearOff).then(|| self.wins.desk.pointer()).flatten();
        let displays = self.wins.desk.displays();
        let (bounds, display, rect, saved_full) = match place.as_ref().filter(|_| opening == Opening::Restore).and_then(|pl| desk::saved_bounds(cx, pl)) {
            Some((b, d, full)) => (b, Some(d), DRect { x: f32::from(b.origin.x), y: f32::from(b.origin.y), w: f32::from(b.size.width), h: f32::from(b.size.height) }, full),
            None => match desk::open_bounds(&displays, at, f32::from(size.width), f32::from(size.height), pointer) {
                Some((b, d, r)) => (b, Some(d), r, false),
                None => (Bounds { origin: gpui_kit::point(gpui_kit::px(at.x), gpui_kit::px(at.y)), size }, None, DRect { x: at.x, y: at.y, w: f32::from(size.width), h: f32::from(size.height) }, false),
            },
        };
        // (0.13.0, 0.14.1) beside a window in full screen: a torn-off or moved tab over it in its Space, New Window full
        // screen in a Space of its own (`Opening::placement`)
        let from = self.wins.drag.grab().map(|g| g.src).unwrap_or(self.wins.in_use);
        let placement = opening.placement(self.win_full(from));
        let over = placement == Placement::OverFullScreen;
        let full = saved_full || placement == Placement::OwnFullScreen;
        if over { if let Some(w) = self.wins.get_mut(id) { w.over_full = true; } }
        let opts = gpui_kit::WindowOptions {
            window_bounds: Some(gpui_kit::WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui_kit::TitlebarOptions { title: None, appears_transparent: true, traffic_light_position: Some(gpui_kit::point(gpui_kit::px(14.), gpui_kit::px(14.))) }),
            // (0.14.1) Tern moves its windows itself from its bars (`drag_area`): macOS no longer also drags the strip
            // where the tabs are (two movers: the jumps, and two windows moving together)
            app_owns_titlebar_drag: true,
            window_min_size: Some(min),
            display_id: display,
            focus: false,
            // (shown only once it is told to stay over the full-screen window: shown first, macOS would give it a Space)
            show: !over,
            ..Default::default()
        };
        let weak = cx.weak_entity();
        let task = gpui_kit::open_window(opts, cx, move |window, cx| {
            // the red button closes the window and its tabs, as closing them would (an unsaved file asks first)
            { let weak = weak.clone(); window.on_window_should_close(cx, move |window, cx| { weak.update(cx, |w, cx| w.win_should_close(id, window, cx)).unwrap_or(true) }); }
            if let Some(ws) = weak.upgrade() { ws.update(cx, |w, cx| {
                let ns = w.wins.desk.ns_of(window);
                if let Some(x) = w.wins.get_mut(id) { x.h.gpui = Some(window.window_handle()); x.h.ns = ns; }
                let n = w.wins.native(id);
                w.wins.desk.no_tabbing(n);
                if over { w.wins.desk.over_full(n, true); w.wins.desk.order_front(n); }
                w.wins.desk.opened(n, rect, display.map(u64::from));
                cx.observe_window_activation(window, move |w: &mut Workspace, window, cx| w.win_activation(id, window.is_window_active(), cx)).detach();
                cx.observe_window_bounds(window, move |w: &mut Workspace, window, cx| w.win_moved(id, window, cx)).detach();
            }); }
            cx.new(|_| PanelWin { ws: weak.clone(), id, _own: None })
        });
        let weak2 = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            match task.await {
                Ok((h, _)) => { let _ = weak2.update(cx, |w, cx| { if w.wins.get(id).is_none() { let _ = h.update(cx, |_, window, _| window.remove_window()); return } if let Some(x) = w.wins.get_mut(id) { x.h.gpui = Some(h); }
                    if full { let _ = h.update(cx, |_, window, _| window.toggle_fullscreen()); }
                    // opened by a command (not by a drag still going on, not at start): in front, as a new window is
                    if w.wins.drag.is_idle() && w.wins.restore.is_none() && opening != Opening::Restore { w.set_in_use(id); let _ = h.update(cx, |_, window, _| window.activate_window()); }
                    cx.notify(); }); }
                Err(e) => { let _ = weak2.update(cx, |w, cx| { w.wins.list.retain(|x| x.id != id); w.flash(&format!("Could not open a window: {e}"), cx); }); }
            }
        }).detach();
    }
    /// Close a window of its own (its tabs stay where they live, unless they were closed first).
    pub fn win_remove(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.wins.cur_id() == id { self.ctx_leave(false); }
        let Some(i) = self.wins.idx(id) else { return };
        let w = self.wins.list.remove(i);
        // (0.13.0) the windows torn out of it belong to the main window now
        for x in self.wins.list.iter_mut() { if x.owner == id { x.owner = MAIN; } }
        // its web pages go back into the main window first (a page must always be in a window)
        self.web_rehome(id, w.h.ns);
        self.wins.active.remove(&id);
        if self.wins.in_use == id { self.wins.in_use = MAIN; }
        if self.wins.layer == id { self.wins.layer = MAIN; }
        self.wins.desk.closed(id);
        self.wins.geo.borrow_mut().forget(id); self.parts_closed(id);
        self.wins.min_with.retain(|(a, b)| *a != id && *b != id);
        if let Some(h) = w.h.gpui { if !self.wins.closing.remove(&id) { cx.defer(move |cx| { let _ = h.update(cx, |_, window, _| window.remove_window()); }); } }
        self.wins_changed(cx);
        cx.notify(); // (its tabs show where they live again)
    }
    /// The red button of a window of its own: its tabs close as closing them would (an unsaved file is saved, a file
    /// with an open question or a console with changes not committed stays and says why). True: the window closes.
    pub fn win_should_close_pub(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> bool { self.win_should_close(id, window, cx) }
    fn win_should_close(&mut self, id: u64, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.ctx_leave(false);
        let pieces = self.wins.get(id).map(|w| w.pieces.clone()).unwrap_or_default();
        // (0.18.1) its terminals together: one question for what still runs in them
        let terms: Vec<String> = pieces.iter().filter(|p| p.kind == "term").map(|p| p.id.clone()).collect();
        for p in pieces.iter().filter(|p| p.kind != "term") { self.piece_close(p, cx); }
        if !terms.is_empty() { self.wins.closing.insert(id); self.close_terms(terms, None, cx); if self.wins.get(id).is_none() { return true } self.wins.closing.remove(&id); }
        let left: Vec<Piece> = pieces.into_iter().filter(|p| p.kind != "view" && self.piece_alive(p)).collect();
        // (0.13.0) a project window: its views (panels torn out of it) belong to the main window then
        if left.is_empty() {
            self.wins.closing.insert(id);
            self.win_remove(id, cx);
            cx.notify();
            return true
        }
        if let Some(w) = self.wins.get_mut(id) { w.pieces = left; w.active = 0; }
        cx.notify();
        false
    }
    /// Close a piece as its tab's ✕ would.
    pub fn piece_close(&mut self, p: &Piece, cx: &mut Context<Self>) {
        match p.kind.as_str() {
            "file" => {
                let was = self.saved.active_id.clone();
                if self.saved.projects.iter().any(|q| q.id == p.pid) { self.saved.active_id = Some(p.pid.clone()); }
                self.close_tab(&p.id, cx);
                self.saved.active_id = was;
            }
            "session" => { let was = self.saved.active_id.clone(); if self.saved.projects.iter().any(|q| q.id == p.pid) { self.saved.active_id = Some(p.pid.clone()); } self.close_session(&p.id, cx); self.saved.active_id = was; }
            "db" => self.db_close_tab(&p.id, true, cx),
            "web" => self.web_close(&p.id, cx),
            // (asked about first when something runs in it: it leaves its window when it closes)
            "term" => { self.close_terms(vec![p.id.clone()], None, cx); return }
            // (0.13.0) a project tab of a project window: its files close as their tabs would (saved; one with an open
            // question stays and says why), then the project
            // (0.13.0) a project tab of a project window: closed as closing a project is (`project_close`)
            "project" => { self.project_close(&p.id, cx); }
            _ => { if let Some(h) = self.wins.holder(&p.kind, &p.id) { if let Some(w) = self.wins.get_mut(h) { w.pieces.retain(|x| x != p); } } }
        }
        // a closed tab leaves its window (the window closes when it was the last)
        if p.kind != "view" && !self.piece_alive(p) { self.piece_take(p, None, cx); }
        else if p.kind == "view" { if let Some(h) = self.wins.list.iter().find(|w| w.pieces.is_empty()).map(|w| w.id) { self.win_remove(h, cx); } }
        self.wins_changed(cx);
    }
    /// What keeps a project from closing now (said, never lost): Claude working in one of its sessions, a console of
    /// it with changes not committed, a task of it still running.
    pub fn project_busy(&self, id: &str) -> Option<String> {
        let p = self.saved.projects.iter().find(|q| q.id == id)?;
        if let Some(s) = p.sessions.iter().find(|s| crate::ui::chat::logic::is_busy(s)) { return Some(format!("Claude is working in “{}”", s.title)) }
        if self.db.tabs.iter().any(|t| t.project == id && self.db.tx.get(&self.db_tab_key(&t.id)).is_some_and(|x| x.1 > 0)) { return Some("a console has changes not committed".into()) }
        if let Some(t) = self.terms.iter().find(|t| t.proj == id && t.run == Some(crate::ui::terminal::RunState::Running)) { return Some(format!("“{}” is still running", t.title)) }
        None
    }
    /// (0.14.1) The one way to close a project (its tab's ✕, Close project, a project window's red button, This
    /// Window): its files close as their tabs would (saved; one with an open question stays and says why, and so does
    /// the project), then the project. Work still going on (Claude working, a console with changes not committed, a
    /// running task) is asked about first: "Close Project" stops it and goes on, Cancel leaves everything as it was.
    /// True: it is closed now.
    pub fn project_close(&mut self, id: &str, cx: &mut Context<Self>) -> bool { self.project_close_then(id, AfterClose::Nothing, cx) }
    pub fn project_close_then(&mut self, id: &str, then: AfterClose, cx: &mut Context<Self>) -> bool {
        if let Some(why) = self.project_busy(id) { self.wins.close_ask = Some((id.to_string(), why, then)); cx.notify(); return false }
        self.project_close_now(id, cx)
    }
    /// "Close Project" in the question: the work going on stops (Claude's processes, a console's changes rolled back,
    /// a running task ended), then the project closes, then what was asked goes on.
    pub fn project_close_confirmed(&mut self, cx: &mut Context<Self>) {
        let Some((id, _, then)) = self.wins.close_ask.take() else { return };
        let sids: Vec<String> = self.saved.projects.iter().find(|q| q.id == id).map(|q| q.sessions.iter().map(|s| s.id.clone()).collect()).unwrap_or_default();
        for s in sids { self.kill(&s); }
        let consoles: Vec<String> = self.db.tabs.iter().filter(|t| t.project == id).map(|t| t.id.clone()).collect();
        for t in consoles { self.db_close_tab(&t, false, cx); }
        let tasks: Vec<String> = self.terms.iter().filter(|t| t.proj == id && t.run == Some(crate::ui::terminal::RunState::Running)).map(|t| t.id.clone()).collect();
        for t in tasks { self.close_term(&t, cx); }
        if let Some(s) = self.saved.projects.iter_mut().find(|q| q.id == id) { for x in s.sessions.iter_mut() { x.convo.status = crate::core::session::Status::Idle; } }
        if !self.project_close_now(&id, cx) { return }
        if let AfterClose::Open { root, here, slot } = then { self.open_project_put(&root, here, slot, cx); }
        cx.notify();
    }
    fn project_close_now(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let tabs: Vec<String> = self.saved.projects.iter().find(|q| q.id == id).map(|q| q.tabs.iter().map(|t| t.path.clone()).collect()).unwrap_or_default();
        let was = self.saved.active_id.clone();
        self.saved.active_id = Some(id.to_string());
        for t in tabs { self.close_tab(&t, cx); }
        let left = self.saved.projects.iter().find(|q| q.id == id).map(|q| q.tabs.len()).unwrap_or(0);
        self.saved.active_id = was;
        if left > 0 { let n = self.saved.projects.iter().find(|q| q.id == id).map(|q| q.name.clone()).unwrap_or_default(); self.flash(&format!("{n} stays open: a file there needs you"), cx); return false }
        self.close_project_pub(id);
        true
    }
    /// A Tern window came to the front or went to the back: Tern is "in front" while any of its windows is.
    pub fn win_activation(&mut self, id: u64, on: bool, cx: &mut Context<Self>) {
        if !on { self.link_left(cx); }
        // (0.18.1) macOS says at the start only whether to reduce motion: asked again when Tern comes to the front (it is
        // changed in System Settings), and the spinners stand still or turn from then on
        if on { let was = cx.reduce_motion(); gpui_base::apply_system_reduce_motion(cx); if cx.reduce_motion() != was { cx.notify(); } }
        let before = !self.wins.active.is_empty();
        if on { self.wins.active.insert(id); self.set_in_use(id); } else { self.wins.active.remove(&id); }
        self.wins_full_check();
        // the windows minimized with the main window come back with it (one minimized by itself stays)
        if on { self.wins.desk.activated(id); }
        // (0.14.1) the windows minimized with a whole window come back with it (one minimized by itself stays)
        if on { let back: Vec<u64> = self.wins.min_with.iter().filter(|(o, _)| *o == id).map(|x| x.1).collect(); self.wins.min_with.retain(|(o, _)| *o != id); for wid in back { self.wins.desk.miniaturize(self.wins.native(wid), false); } }
        // Tern comes to the front from the back (not from one of its windows to another: that is still "in front")
        if on && !self.window_active { self.window_active = true; self.became_active(cx); }
        if !on && !before { return }
        if !on {
            // another Tern window takes the keyboard right after: wait a moment before saying Tern is in the back
            cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(150)).await; let _ = w.update(cx, |w, cx| { if w.wins.active.is_empty() && w.window_active { w.window_active = false; w.became_inactive(cx); } }); }).detach();
        }
        cx.notify();
    }
    /// A window of its own moved or changed size: its place is kept.
    fn win_moved(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let place = desk::win_place(window, cx);
        if let Some(w) = self.wins.get_mut(id) { w.size = gpui_kit::size(gpui_kit::px(place.w), gpui_kit::px(place.h)); w.place = Some(place); }
        self.wins_full_check();
        self.wins_changed(cx);
    }
    /// The macOS window of a Tern window.
    pub fn ns_of(&self, id: u64) -> usize { self.wins.native(id).ns }
    /// A Tern window is in full screen (its own Space).
    pub fn win_full(&self, id: u64) -> bool { self.wins.desk.is_full(self.wins.native(id)) }
    /// Windows opened over a full-screen window become ordinary windows again once no Tern window is in full screen
    /// (they can go full screen themselves then).
    pub fn wins_full_check(&mut self) {
        if !self.wins.list.iter().any(|w| w.over_full) || !self.wins.drag.is_idle() { return }
        let any_full = std::iter::once(MAIN).chain(self.wins.list.iter().filter(|w| !w.over_full).map(|w| w.id)).any(|id| self.win_full(id));
        if any_full { return }
        let desk = self.wins.desk.clone();
        for w in self.wins.list.iter_mut().filter(|w| w.over_full) { w.over_full = false; desk.over_full(Native { id: w.id, ns: w.h.ns }, false); }
    }
    /// The main window moved or changed size: its place is kept (it was not before 0.12.0).
    pub fn main_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = desk::win_place(window, cx);
        if self.saved.main_window.as_ref() != Some(&place) { self.saved.main_window = Some(place); self.persist(); }
    }
    /// The windows changed: what they hold and where is saved.
    pub fn wins_changed(&mut self, _cx: &mut Context<Self>) {
        let owner_of = |o: u64| if o == MAIN { String::new() } else { self.wins.get(o).and_then(|x| x.pieces.first()).map(|p| p.id.clone()).unwrap_or_default() };
        // (project windows first: a window of its own finds the project window it belongs to when they come back)
        let mut list: Vec<&Win> = self.wins.list.iter().filter(|w| !w.pieces.is_empty()).collect(); list.sort_by_key(|w| !w.kind.whole());
        let now: Vec<SavedWin> = list.into_iter().map(|w| SavedWin { pieces: w.pieces.clone(), active: w.active, place: w.place.clone(), full: w.kind.whole(), owner: if w.kind.whole() { String::new() } else { owner_of(w.owner) } }).collect();
        // (windows still waiting for their tabs stay saved)
        let now: Vec<SavedWin> = now.into_iter().chain(self.wins.pending.iter().cloned()).collect();
        if self.wins.restore.is_none() && self.saved.windows != now { self.saved.windows = now; self.persist(); }
    }
    /// Open the windows saved last time (once, after the main window is up). A window whose tabs are not there yet
    /// (database consoles come when their project's view is first made, sessions of another machine when it answers)
    /// waits a while (kept in the saved state meanwhile); tabs that never come are left out.
    pub fn wins_restore(&mut self, cx: &mut Context<Self>) {
        let Some(list) = self.wins.restore.take() else { return };
        self.wins.pending = list;
        self.wins.pending_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(20));
        self.wins_pending(cx);
    }
    /// Open the saved windows whose tabs are there now; the rest wait until their time is up.
    fn wins_pending(&mut self, cx: &mut Context<Self>) {
        if self.wins.pending.is_empty() { self.wins.pending_until = None; return }
        let late = self.wins.pending_until.is_none_or(|t| std::time::Instant::now() > t);
        let list = std::mem::take(&mut self.wins.pending);
        for sw in list {
            let ready = sw.pieces.iter().all(|p| self.piece_alive(p));
            if !ready && !late { self.wins.pending.push(sw); continue }
            let pieces: Vec<Piece> = sw.pieces.into_iter().filter(|p| self.piece_alive(p) && self.wins.holder(&p.kind, &p.id).is_none()).collect();
            if pieces.is_empty() { continue }
            self.wins.next = self.wins.next.max(1); let id = self.wins.next; self.wins.next += 1;
            let title = self.piece_title(&pieces[0]);
            let rp = gpui_kit::px;
            let size = sw.place.as_ref().map(|p| gpui_kit::size(rp(p.w), rp(p.h))).unwrap_or(gpui_kit::size(rp(980.), rp(720.)));
            if pieces.iter().any(|p| p.kind == "view" && center_of(&p.id) == Some(self.center)) { self.center = Center::Editor; }
            let active = sw.active.min(pieces.len() - 1);
            // (0.13.0) a project window: the main window no longer shows its projects
            let full = sw.full && pieces.iter().all(|p| p.kind == "project");
            let ctx = if full { Ctx { full: true, active_id: Some(pieces[active].id.clone()), show_claude: self.show_claude, show_tree: self.saved.show_tree, ..Ctx::default() } } else { Ctx::default() };
            if full && self.saved.active_id.as_ref().is_some_and(|a| pieces.iter().any(|p| &p.id == a)) { self.saved.active_id = self.saved.projects.iter().map(|p| p.id.clone()).find(|x| !pieces.iter().any(|p| &p.id == x) && self.wins.holder("project", x).is_none()); self.refresh_project(); }
            let owner = if sw.owner.is_empty() { MAIN } else { self.wins.project_win(&sw.owner) };
            let kind = if full { WinKind::Project } else { WinKind::Tabs };
            self.wins.list.push(Win { id, kind, h: Handle { title, ..Handle::default() }, active, pieces, ctx, opening: Opening::Restore, open_at: dpt(160., 120.), size, place: sw.place, over_full: false, owner, ever: full });
            self.win_open(id, cx);
        }
        if self.wins.pending.is_empty() { self.wins.pending_until = None; }
        self.wins_changed(cx);
    }
    /// Drop pieces that are gone (a closed session, a closed tab…); a window left with none closes.
    fn wins_prune(&mut self, cx: &mut Context<Self>) {
        if self.wins.cur.is_some() { return }
        let mut gone = vec![];
        for w in &self.wins.list { for p in &w.pieces { if !self.piece_alive(p) { gone.push((w.id, p.clone())); } } }
        if gone.is_empty() && !self.wins.list.iter().any(|w| w.kind.whole() && w.ever && w.pieces.is_empty()) { return }
        for (wid, p) in gone { if let Some(w) = self.wins.get_mut(wid) { w.pieces.retain(|x| *x != p); if w.active >= w.pieces.len() { w.active = w.pieces.len().saturating_sub(1); } } }
        let empty: Vec<u64> = self.wins.list.iter().filter(|w| w.pieces.is_empty() && (!w.kind.whole() || w.ever)).map(|w| w.id).collect();
        for id in empty { self.win_remove(id, cx); }
        self.wins_changed(cx);
    }
    /// Before the main window draws: its context is in, gone pieces are dropped, and a panel or tab that lives in a
    /// window of its own is never shown here: asked for here (a click on its rail button, Claude showing a table…),
    /// that window comes to the front with it.
    pub fn wins_main_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ctx_leave(false);
        if self.wins.main.gpui.is_none() || self.wins.main.ns == 0 { self.wins.main.gpui = Some(window.window_handle()); self.wins.main.ns = self.wins.desk.ns_of(window); }
        if self.wins.restore.is_some() { let weak = cx.weak_entity(); cx.defer(move |cx| { let _ = weak.update(cx, |w, cx| w.wins_restore(cx)); }); }
        // saved windows waiting for their tabs: the database consoles of a waiting window's project are made now (they
        // are otherwise made when Databases is first shown)
        if !self.wins.pending.is_empty() {
            let pid = self.saved.active_id.clone();
            if self.wins.pending.iter().any(|w| w.pieces.iter().any(|p| p.kind == "db" && Some(&p.pid) == pid.as_ref())) { self.db_restore(window, cx); }
            let weak = cx.weak_entity(); cx.defer(move |cx| { let _ = weak.update(cx, |w, cx| w.wins_pending(cx)); });
            // (one look again every half second while they wait, never more)
            if !self.wins.pending_tick && self.wins.pending_until.is_some_and(|t| std::time::Instant::now() < t) { self.wins.pending_tick = true; let weak = cx.weak_entity(); cx.spawn(async move |_, cx| { cx.background_executor().timer(std::time::Duration::from_millis(500)).await; let _ = weak.update(cx, |w, cx| { w.wins.pending_tick = false; w.redraw(OVER, cx); }); }).detach(); }
        }
        self.wins_prune(cx);
        // (0.13.0) a project of a project window asked for in the main window (Switch Project, opening its folder
        // again): that window shows it and comes to the front; the main window keeps one of its own
        if let Some(a) = self.saved.active_id.clone() { if let Some(h) = self.wins.holder("project", &a) {
            self.saved.active_id = self.win_projects().last().cloned(); self.refresh_project();
            if let Some(w) = self.wins.get_mut(h) { if let Some(i) = w.pieces.iter().position(|p| p.id == a) { w.active = i; } w.ctx.active_id = Some(a); }
            self.win_front(h, cx);
        } }
        self.wins_full_frame(MAIN, cx);
    }
    /// (0.13.0) Before a whole window draws (the main window, a project window; its context in): a panel or tab that
    /// lives in a window of its own is never shown here: asked for here, that window comes to the front with it.
    pub fn wins_full_frame(&mut self, _win: u64, cx: &mut Context<Self>) {
        let v = view_of(self.center);
        if !v.is_empty() { if let Some(h) = self.wins.view_out(v) {
            // what the main window was about to show there goes to that window
            let (db, web) = (self.db.active.clone(), self.web.active.clone());
            if let Some(w) = self.wins.get_mut(h) { if let Some(i) = w.pieces.iter().position(|p| p.kind == "view" && p.id == v) { w.active = i; } if v == "database" && db.is_some() { w.ctx.db_active = db; } if v == "web" && web.is_some() { w.ctx.web_active = web; w.ctx.web_url_force = true; } }
            self.center = Center::Editor;
            self.win_front(h, cx);
        } }
        self.rail_one_view();
        if self.dbg.shown { if let Some(h) = self.wins.view_out("debug") { self.dbg.shown = false; self.win_front(h, cx); } }
        for (k, cur) in [("db", self.db.active.clone()), ("web", self.web.active.clone()), ("term", self.active_term.clone())] {
            let Some(id) = cur else { continue };
            if self.wins.holder(k, &id).is_some() { match k { "db" => self.db.active = None, "web" => self.web.active = None, _ => self.active_term = None } self.reveal_piece(k, &id, cx); }
        }
        // the file, session or terminal the main window shows is not one in another window
        let pid = self.saved.active_id.clone().unwrap_or_default();
        let hold = |w: &Wins, k: &str, id: &str| w.holder(k, id).is_some();
        if let Some(p) = self.saved.projects.iter_mut().find(|p| p.id == pid) {
            if p.active.as_ref().is_some_and(|a| hold(&self.wins, "file", a)) { p.active = p.tabs.iter().map(|t| t.path.clone()).find(|x| !hold(&self.wins, "file", x)); }
            if p.active_session.as_ref().is_some_and(|a| hold(&self.wins, "session", a)) { p.active_session = p.sessions.iter().map(|s| s.id.clone()).find(|x| !hold(&self.wins, "session", x)); }
        }
    }

    // ------------------------------------------------------------------------------------------------ drawing

    /// (0.13.0) A whole window's title (the Window menu lists windows by it, ⌘` and Mission Control show it): its
    /// project's name; "Tern" without one. Given to macOS only when it changes.
    pub fn win_title(&mut self, win: u64, window: &mut Window) {
        let name = self.project().map(|p| p.name.clone()).unwrap_or_else(|| "Tern".into());
        let Some(old) = self.wins.handle_mut(win).map(|h| &mut h.title) else { return };
        if *old != name { *old = name.clone(); window.set_window_title(&name); }
    }
    /// A window of its own: its tab bar at the top (beside the traffic lights), the tab's view, a slim status line.
    pub fn win_view(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if id == MAIN { return self.full_root(MAIN, window, cx).into_any_element() }
        let t = self.theme();
        if self.wins.get(id).is_none() { return div().size_full().bg(t.bg).into_any_element() }
        // (0.13.0) a project window: the whole workspace, with its own projects
        if self.wins.kind(id) == Some(WinKind::Project) {
            self.ctx_enter(id);
            let el = self.full_root(id, window, cx).into_any_element();
            self.ctx_leave(false);
            return el
        }
        // (never draw inside another window's event: its context would be in)
        let entered = self.ctx_enter(id);
        crate::ui::kit::set_view_width(window.viewport_size().width);
        // (empty while a drag that began in it goes on: it still hears the drag's last events)
        let el = if entered { self.win_body(id, &t, window, cx) } else { div().size_full().bg(t.bg).child(self.win_events(id, cx)).into_any_element() };
        if entered { self.ctx_leave(false); }
        el
    }
    fn win_body(&mut self, id: u64, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (pieces, active) = self.wins.get(id).map(|w| (w.pieces.clone(), w.active)).unwrap_or_default();
        let Some(piece) = pieces.get(active).cloned() else { return div().into_any_element() };
        // the macOS title (Window menu, Mission Control): "project · tab"
        let pname = self.project().map(|p| p.name.clone()).filter(|_| piece.kind == "view").or_else(|| self.saved.projects.iter().find(|p| p.id == piece.pid).map(|p| p.name.clone()));
        let title = match pname { Some(n) => format!("{n} · {}", self.piece_title(&piece)), None => self.piece_title(&piece) };
        if self.wins.get(id).is_some_and(|w| w.h.title != title) { window.set_window_title(&title); if let Some(w) = self.wins.get_mut(id) { w.h.title = title; } }
        let body = self.piece_view(id, &piece, t, window, cx);
        let layer = self.wins.layer == id;
        let layers = if layer { self.layers(t, window, cx) } else { vec![] };
        // its page is shown (or none): every window says so each frame
        self.web_sync(id, layer && self.layers_cover, cx);
        let toast = if layer { self.toast.clone() } else { None };
        let bar = self.win_bar(id, &pieces, active, t, cx);
        let root = div().size_full().relative().flex().flex_col().bg(t.bg).text_color(t.tx).font_family(SANS).text_size(px(14.))
            .child(self.win_events(id, cx))
            .child(bar)
            .child(div().flex_1().min_h_0().flex().px(px(8.)).pb(px(4.)).child(body))
            .child(div().h(px(26.)).flex_none().flex().items_center().gap(px(10.)).px(px(14.)).text_size(px(12.5)).text_color(t.mu)
                .when_some(toast, |d, x| d.child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.green).child(x))))
            .children(layers);
        self.root_behavior(root, cx).into_any_element()
    }
    /// What a piece shows in its window: parts of its own (`ui/parts.rs`).
    fn piece_view(&mut self, id: u64, piece: &Piece, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use crate::ui::parts::Part;
        let none = || div().flex_1().flex().items_center().justify_center().text_color(t.fa).child("Nothing to show").into_any_element();
        // the list and the view of a panel, with the bar between them
        let both = |w: &mut Self, cx: &mut Context<Self>| { let lw = w.saved.layout.db;
            div().size_full().flex().child(div().w(px(lw)).flex_none().flex().child(w.part(id, Part::Side, cx))).child(w.resizer(t, "db", true, cx)).child(w.part(id, Part::Center, cx)).into_any_element() };
        match piece.kind.as_str() {
            "file" if self.project().is_some() => {
                if !self.editors.docs.contains_key(&piece.id) && !self.editors.views.contains_key(&piece.id) && !self.editors.failed.contains(&piece.id) && !crate::core::remote::is_remote(&piece.id) { if self.tab_content(&piece.id, window, cx).is_err() { self.editors.failed.insert(piece.id.clone()); } }
                // a file of another machine not here yet (a window restored at start): asked for, shown when it comes
                if crate::core::remote::is_remote(&piece.id) && !self.editors.docs.contains_key(&piece.id) && !self.editors.views.contains_key(&piece.id) { let _ = self.tab_content(&piece.id, window, cx); }
                if let Some(st) = self.editors.docs.get(&piece.id).map(|d| d.state.clone()) { self.adopt_editor(&st, window, cx); }
                self.gx_frame(window, cx); self.run_frame(window, cx);
                self.part(id, Part::Center, cx)
            }
            "session" if self.project().is_some() => self.claude_frame(id, window, cx),
            "db" | "web" => self.part(id, Part::Center, cx),
            "term" => self.part(id, Part::Term, cx),
            "view" if self.project().is_some() || piece.id != "review" => match piece.id.as_str() {
                "docker" => { if self.center == Center::Docker { self.dk_refresh(false); } both(self, cx) }
                "agents" if self.agents_compact(window) => div().size_full().flex().child(self.resizer(t, "db", true, cx)).child(self.part(id, Part::Center, cx)).into_any_element(),
                "database" | "web" | "agents" => both(self, cx),
                "review" => self.part(id, Part::Center, cx),
                "debug" => self.part(id, Part::Debug, cx),
                _ => div().into_any_element(),
            },
            _ => none(),
        }
    }
    /// The tab bar of a window of its own: its tabs (drag them to reorder, out to another window or onto any Tern tab
    /// bar; the only tab moves the window), their ✕, a right-click menu; the bar's empty part moves the window.
    fn win_bar(&mut self, id: u64, pieces: &[Piece], active: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let hint = self.wins.hint_at(id, "any");
        let only = pieces.len() == 1;
        let tabs = pieces.iter().enumerate().map(|(i, p)| {
            let on = i == active; let title = self.piece_title(p);
            let key = format!("{}:{}", p.kind, p.id);
            let (p1, p2, p3) = (p.clone(), p.clone(), p.clone());
            let ic: AnyElement = match p.kind.as_str() { "session" => claude_mark(13., None).into_any_element(), "file" => crate::ui::tree::file_badge(&p.id, 16.).into_any_element(), "db" => icon("table", 12., t.mu).into_any_element(), "web" => icon("web", 12., t.mu).into_any_element(), "term" => icon("term", 12., t.mu).into_any_element(), _ => icon(view_icon(&p.id), 13., t.mu).into_any_element() };
            let dirty = p.kind == "file" && self.editors.is_dirty(&p.id, cx);
            let tab = div().id(SharedString::from(format!("wtab-{key}"))).relative().child(probe(format!("wtab-{key}")))
                .h(px(30.)).px(px(10.)).flex().items_center().gap(px(7.)).rounded(px(9.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM)
                .when(on, |d| d.bg(t.island2).text_color(t.tx)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover)))
                .when(hint == Some(i), |d| d.border_l_2().border_color(t.clay))
                .when(hint == Some(pieces.len()) && i + 1 == pieces.len(), |d| d.border_r_2().border_color(t.clay))
                .child(div().flex_none().child(ic))
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title.clone()))
                .when(dirty, |d| d.child(div().size(px(6.)).flex_none().rounded(px(3.)).bg(t.amber)))
                .when(on, |d| { let p5 = p.clone(); d.child(div().id(SharedString::from(format!("wtabm-{key}"))).relative().child(probe(format!("wtabm-{key}"))).flex_none().rounded(px(4.)).px(px(2.)).text_color(t.fa).hover(|s| s.bg(t.bd2)).child("⋯")
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((p5.clone(), e.position())); w.redraw(OVER, cx); }))) })
                .child(div().id(SharedString::from(format!("wtabx-{key}"))).relative().child(probe(format!("wtabx-{key}"))).flex_none().rounded(px(4.)).hover(|s| s.bg(t.bd2)).child(icon("x", 11., t.fa))
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); if p1.kind == "term" && e.modifiers().alt { w.close_other_terms(&p1.id, cx); } else { w.piece_close(&p1, cx); } cx.notify(); })))
                .when(p.kind == "term", |d| d.child(crate::ui::termclose::tab_hold(cx.weak_entity(), p.clone())))
                .on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.wins.get_mut(id) { if let Some(i) = x.pieces.iter().position(|q| *q == p2) { x.active = i; } } w.wins_changed(cx); cx.notify(); }))
                .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((p3.clone(), e.position)); w.redraw(OVER, cx); }));
            // the only tab: a window drag area (it moves the window, and may join a bar at the drop); else a tab drag
            let tip: SharedString = title.clone().into();
            let tab = if only { self.tab_area(tab, id, p.clone(), cx) } else { tab.on_drag(crate::ui::chat::TabDrag::tab(p.clone(), "any", title), |d, grab, window, cx| ghost(d, grab, window, cx)) };
            self.bar_tab(tab, id, "any", format!("tab:{key}"), (&p.kind, &p.id), Some(tip), cx)
        }).collect::<Vec<_>>();
        // (0.15.0) its tabs in the one tab bar (`tab_bar`); the bar's empty part after them moves the window
        div().h(px(BAR_H)).flex_none().flex().items_center().pr(px(10.)).pt(px(4.))
            .child(self.drag_area(div().id("wbar-lead").w(px(BAR_X)).h_full().flex_none(), id, cx))
            .child(div().relative().child(probe(format!("wbar-{id}"))).flex_1().min_w_0().h_full().flex().items_center()
                .child(self.tab_bar(id, "any", "wbar", Some(active), tabs, vec![], false))
                .child(self.drag_area(div().id("wbar-rest").flex_1().min_w(px(24.)).h_full(), id, cx)))
            .into_any_element()
    }
    /// (0.14.1) A window drag area (the empty part of a top bar, as macOS' title bar): a press and a move there move the
    /// window (macOS moves it); a double-click zooms it as the title bar's does.
    pub fn drag_area<E: gpui_kit::InteractiveElement>(&self, el: E, win: u64, cx: &mut Context<Self>) -> E {
        el.on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, window, cx| {
            if e.click_count == 2 { window.titlebar_double_click(); return }
            w.drag_press(win, None, cx);
        }))
    }
    /// (0.14.2) **Every tab of every bar is drawn through here** (project tabs, file tabs, sessions, terminals,
    /// databases, web pages, the rail's panels, a window of its own's tabs): it records the tab's place for the drag
    /// (`key`, as `geo` did), and while a tab is sorted the grabbed one is drawn lifted under the pointer along its bar
    /// and the others slide to their places (`ui::tablift`). One path, so every bar looks and moves the same.
    ///
    /// (0.15.0) It also sizes every tab of a row the same way (`tablift::TAB_MIN` … `TAB_MAX`: a tab shrinks when its
    /// bar is full, its title cut with "…", and the bar scrolls once every tab is at its smallest: `tab_bar`), and
    /// gives it its full title (`tip`) as a tooltip on hover and on a long press (a finger has no hover).
    #[allow(clippy::too_many_arguments)]
    pub fn bar_tab(&self, tab: gpui_kit::Stateful<gpui_kit::Div>, win: u64, bar: &str, key: String, piece: (&str, &str), tip: Option<SharedString>, cx: &Context<Self>) -> AnyElement {
        use crate::ui::tablift::{axis_of, lift, Axis, Look, TAB_MAX, TAB_MIN};
        let up = self.wins.lift.as_ref().filter(|l| l.win == win && l.bar == bar && l.kind == piece.0 && l.id == piece.1);
        let axis = axis_of(bar);
        let look = match up {
            Some(l) => Look::Up { at: l.at, axis },
            None => Look::Rest { slide: self.wins.sliding(win, bar) },
        };
        // lifted: raised off the bar (a shadow, the menu's surface), the closed hand
        let t = self.theme();
        let tab = if up.is_some() { tab.bg(t.modal).border_color(t.bd2).shadow_lg().cursor(gpui_kit::CursorStyle::ClosedHand) } else { tab };
        // (0.15.0) one size rule for every row of tabs (the rail's buttons keep theirs)
        let tab = if axis == Axis::Row { tab.flex_shrink(1.).flex_grow(0.).min_w(px(TAB_MIN)).max_w(px(TAB_MAX)).overflow_hidden() } else { tab };
        let tab = match tip {
            Some(tip) => {
                let held = self.wins.held.as_ref().filter(|h| h.win == win && h.key == key).and_then(|h| h.view.clone());
                let (k2, tip2) = (key.clone(), tip.clone());
                tab.tooltip(move |window, cx| crate::ui::tablift::tip_view(&tip, window, cx))
                    .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, _: &gpui_kit::MouseDownEvent, _, cx| w.tab_held(win, &k2, &tip2, cx)))
                    // a long press shows the same tooltip under the tab (above everything, never cut by the bar)
                    .when_some(held, |d, v| d.child(div().absolute().top_full().left_0().child(gpui_kit::deferred(gpui_kit::anchored().snap_to_window_with_margin(px(6.)).child(v)).with_priority(3))))
            }
            None => tab,
        };
        lift(tab.into_any_element(), win, key, format!("bar:{bar}"), look, self.wins.geo.clone(), self.wins.slides.clone()).into_any_element()
    }
    /// (0.15.0) **Every tab bar's container** (project tabs, file tabs of each editor group, sessions, terminals,
    /// databases, web pages, a window of its own): its tabs in a strip that takes the room the bar has, and its end
    /// buttons (`end`: the "+" and the like) after the strip, pinned: many tabs never push them out. The standard of
    /// Chrome's scrolling tab strip and VS Code's "shrink" tabs: each tab shrinks to `TAB_MIN` (its title cut, its full
    /// title in a tooltip), then the strip scrolls sideways (wheel, trackpad, finger); the tab shown is scrolled into
    /// view when it changes (never while a tab of this bar is sorted: the bar stays still under the pointer). `id`: the
    /// strip's element id; `active`: the place of the tab shown; `grow`: the strip takes the whole row (a bar with
    /// nothing else in it, the editor's file tabs: a tab dropped on its empty part goes at its end).
    #[allow(clippy::too_many_arguments)]
    pub fn tab_bar(&self, win: u64, bar: &str, id: &str, active: Option<usize>, tabs: Vec<AnyElement>, end: Vec<AnyElement>, grow: bool) -> gpui_kit::Div {
        let n = tabs.len();
        let handle = {
            let mut s = self.wins.strips.borrow_mut();
            let e = s.entry((win, bar.to_string())).or_insert_with(|| (gpui_kit::ScrollHandle::new(), None));
            // the tab shown changed (or the bar's tabs did): it is scrolled into view (the bar's place is child 0)
            let sorting = self.wins.lift.as_ref().is_some_and(|l| l.win == win && l.bar == bar);
            if e.1 != Some((active, n)) && !sorting { if let Some(i) = active.filter(|i| *i < n) { e.0.scroll_to_item(i + 1); } e.1 = Some((active, n)); }
            e.0.clone()
        };
        div().flex().items_center().gap(px(4.)).min_w_0().flex_shrink(1.).when(grow, |d| d.flex_1().h_full())
            .child(div().id(SharedString::from(id.to_string())).relative().child(self.wins.geo(win, format!("bar:{bar}")))
                .flex().items_center().gap(px(4.)).min_w_0().flex_shrink(1.).when(grow, |d| d.flex_1().h_full()).overflow_x_scroll().track_scroll(&handle).children(tabs))
            .children(end.into_iter().map(|e| div().flex_none().flex().items_center().child(e)))
    }
    /// (0.15.0) A press on a tab: held still for `tablift::HOLD` (a finger's long press), its tooltip shows under it, and
    /// stays a moment after the press ends (`tab_held_end`). A move (a drag) or another press drops it.
    pub fn tab_held(&mut self, win: u64, key: &str, tip: &SharedString, cx: &mut Context<Self>) {
        let at = self.wins.desk.pointer().unwrap_or_default();
        let t0 = std::time::Instant::now();
        self.wins.held = Some(crate::ui::tablift::Held { win, key: key.to_string(), tip: tip.clone(), at, t0, view: None });
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(crate::ui::tablift::HOLD).await;
            let _ = w.update(cx, |w, cx| {
                let still = w.wins.desk.button_down() && matches!(w.wins.drag, Drag::Idle | Drag::Pressed { .. }) && w.wins.desk.pointer().is_some_and(|p| p.dist(at) < drag::SLOP);
                let Some(h) = w.wins.held.as_mut().filter(|h| h.t0 == t0 && h.view.is_none()) else { return };
                if !still { w.wins.held = None; return }
                let tip = h.tip.clone();
                h.view = Some(cx.new(|_| crate::ui::tablift::tip_tooltip(&tip)).into());
                cx.notify();
            });
        }).detach();
    }
    /// The press ends: a long press's tooltip stays `tablift::HOLD_AFTER`, a short one's never shows.
    fn tab_held_end(&mut self, cx: &mut Context<Self>) {
        let Some(h) = self.wins.held.as_ref() else { return };
        if h.view.is_none() { self.wins.held = None; return }
        let t0 = h.t0;
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(crate::ui::tablift::HOLD_AFTER).await;
            let _ = w.update(cx, |w, cx| { if w.wins.held.as_ref().is_some_and(|h| h.t0 == t0) { w.wins.held = None; cx.notify(); } });
        }).detach();
    }
    /// (0.14.1) The only tab of window `win`: a window drag area that carries its tab (let go over a bar, it joins it).
    pub fn tab_area<E: gpui_kit::InteractiveElement>(&self, el: E, win: u64, piece: Piece, cx: &mut Context<Self>) -> E {
        el.on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, _: &gpui_kit::MouseDownEvent, _, cx| w.drag_press(win, Some(piece.clone()), cx)))
    }
    /// Every Tern window listens to all its mouse and key events first: its context goes in (a window of its own),
    /// it becomes the window in use, and a drag gets the pointer (on the desktop: never this window's event position).
    pub fn win_events(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let geo = self.wins.geo.clone(); let shown = self.parts_shown();
        // (prepaint: before the bars and tabs of this frame record where they are, in their own prepaint)
        let slides = self.wins.slides.clone();
        gpui_kit::canvas(move |_, _, _| {
            // (0.14.2) a tab not drawn last frame (it left the bar) slides from nowhere when it comes back
            { let g = geo.borrow(); slides.borrow_mut().retain(|k, _| k.0 != id || g.has(k)); }
            geo.borrow_mut().begin_window(id, shown);
        }, move |_, _, window, _| {
            use gpui_kit::{DispatchPhase, KeyDownEvent, ModifiersChangedEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollEvent};
            macro_rules! listen { ($ev:ty, $use:expr, $f:expr) => {{ let weak = weak.clone(); window.on_mouse_event(move |e: &$ev, phase, window, cx| { if phase != DispatchPhase::Capture { return } let _ = weak.update(cx, |w, cx| { if $use { w.act_in(window, cx); } else { w.ctx_for(window, cx); } ($f)(w, e, window, cx) }); }); }}; }
            // a press while a drag is on (its button-up never came): that drag ends first
            listen!(MouseDownEvent, true, |w: &mut Workspace, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Workspace>| {
                if window.focused(cx).is_none() { if let Some(f) = w.wins.root_focus.clone() { window.focus(&f, cx); } }
                // (0.15.0) a tab's long-press tooltip goes at the next press (a tab pressed now starts its own)
                if w.wins.held.take().is_some_and(|h| h.view.is_some()) { cx.notify(); }
                if !w.wins.drag.is_idle() { let p = w.wins.desk.pointer().unwrap_or_default(); w.drag_input(Input::Release(p), Some(window), cx); }
            });
            listen!(MouseUpEvent, true, |w: &mut Workspace, e: &MouseUpEvent, window: &mut Window, cx: &mut Context<Workspace>| { if e.button == gpui_kit::MouseButton::Left { w.tab_held_end(cx); } if e.button == gpui_kit::MouseButton::Left && !w.wins.drag.is_idle() { let p = w.wins.desk.pointer().unwrap_or_default(); w.drag_input(Input::Release(p), Some(window), cx); } });
            listen!(MouseMoveEvent, false, |w: &mut Workspace, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Workspace>| {
                if e.pressed_button != Some(gpui_kit::MouseButton::Left) || w.wins.drag.is_idle() { return }
                // Tern owns a tab drag from its first move: GPUI's own is stopped (its drop must never fire elsewhere)
                if w.wins.drag.owns_tab() && cx.has_active_drag() { cx.stop_active_drag(window); }
                let p = w.wins.desk.pointer().unwrap_or_default();
                w.drag_input(Input::Move(p), Some(window), cx);
            });
            listen!(ScrollEvent, false, |_: &mut Workspace, _: &ScrollEvent, _: &mut Window, _: &mut Context<Workspace>| {});
            // (Esc during a drag is taken by each window's root, `root_behavior`'s capture_key_down: key events follow
            // the keyboard's focus, and this listener is not on that path)
            { let weak = weak.clone(); window.on_key_event(move |_: &KeyDownEvent, phase, window, cx| { if phase != DispatchPhase::Capture { return } let _ = weak.update(cx, |w, cx| w.act_in(window, cx)); }); }
            { let weak = weak.clone(); window.on_key_event(move |_: &ModifiersChangedEvent, phase, window, cx| { if phase != DispatchPhase::Capture { return } let _ = weak.update(cx, |w, cx| w.act_in(window, cx)); }); }
        }).absolute().size_0().into_any_element()
    }

    // ------------------------------------------------------------------------------------------------ dragging
    //
    // (0.14.1) The Workspace's side of `ui::drag`: it says what is under the pointer (`drag_facts`), runs the state
    // machine, and does what it says (`drag_effect`). Inputs come from the window that got the press (AppKit sends a
    // drag's events there) and from a small clock that reads the pointer and its button on the desktop while a drag is
    // on (macOS keeps the events of a window it moves to itself, and may never send its button-up).

    /// GPUI began a drag on a tab (`ghost`): Tern's drag takes it.
    pub fn tab_drag_began(&mut self, d: &crate::ui::chat::TabDrag, grab: gpui_kit::Point<Pixels>, wh: AnyWindowHandle, cx: &mut Context<Self>) {
        let Some(piece) = d.piece.clone() else { return };
        let src = self.wins.id_of(wh);
        if self.wins.kind(src).is_none() { return }
        // (0.15.0) the bar it is taken from (an editor group's own)
        let bar = d.bar.clone();
        let p = self.wins.desk.pointer().unwrap_or_default();
        let home = self.bar_items(src, &bar).iter().position(|x| *x == piece.id).unwrap_or(0);
        let g = Grab { piece, src, bar, home, tab: p - dpt(f32::from(grab.x), f32::from(grab.y)), p0: p };
        self.drag_input(Input::Begin(g), None, cx);
    }
    /// A press on a window drag area of window `win` (`piece`: its only tab).
    pub fn drag_press(&mut self, win: u64, piece: Option<Piece>, cx: &mut Context<Self>) {
        let p = self.wins.desk.pointer().unwrap_or_default();
        let g = piece.and_then(|piece| { let kind = self.wins.kind(win)?; let bar = bar_for(kind, &piece).to_string(); let key = self.tab_key(win, &bar, &piece.id, &piece.kind); let tab = self.wins.geo_on_desk(win, &key).map(|r| r.origin()).unwrap_or(p); Some(Grab { piece, src: win, bar, home: 0, tab, p0: p }) });
        self.drag_input(Input::Press { win, g, at: p }, None, cx);
    }
    /// One input of the drag: what is under the pointer is looked at, the machine steps, its effects are done.
    pub fn drag_input(&mut self, i: Input, window: Option<&mut Window>, cx: &mut Context<Self>) {
        // (what a drag does is never an event of the window it is in: its context is not in)
        self.ctx_leave(false);
        let f = self.drag_facts(&i);
        if std::env::var("TERN_DEBUG_DRAG").is_ok() { eprintln!("drag {:?} + {:?} facts target={:?} alive={}", self.wins.drag, i, f.target, f.alive); }
        let (d, effects) = drag::step(std::mem::take(&mut self.wins.drag), i, &f);
        if std::env::var("TERN_DEBUG_DRAG").is_ok() { eprintln!("  → {:?} {:?}", d, effects); }
        self.wins.drag = d;
        let mut window = window;
        for e in effects { self.drag_effect(e, window.as_deref_mut(), cx); }
        // (0.14.2) the grabbed tab follows the pointer: every move that changes where it is drawn redraws
        let lift = self.wins.drag.lifted().and_then(|(s, p, at)| { let o = self.wins.frame(s.win)?.origin(); Some(crate::ui::tablift::Lifted { win: s.win, bar: s.bar.clone(), kind: p.kind.clone(), id: p.id.clone(), at: at.local_in(o) }) });
        let moved_only = matches!((&lift, &self.wins.lift), (Some(a), Some(b)) if a.win == b.win && a.bar == b.bar && a.kind == b.kind && a.id == b.id && a.at != b.at);
        if moved_only {
            // only where it is drawn moved: that window redraws, not every Tern window (chats, terminals)
            let win = lift.as_ref().map(|l| l.win).unwrap_or(MAIN);
            self.wins.lift = lift;
            if let Some(h) = self.wins.handle_of(win) { cx.defer(move |cx| { let _ = h.update(cx, |_, window, _| window.refresh()); }); } else { cx.notify(); }
        } else if lift != self.wins.lift {
            let until = std::time::Instant::now() + crate::ui::tablift::slide_time() * 2;
            let mut bars = self.wins.settle.take().filter(|_| self.wins.lift.is_some()).map(|s| s.1).unwrap_or_default();
            if let Some(g) = self.wins.drag.grab() { if !bars.contains(&(g.src, g.bar.clone())) { bars.push((g.src, g.bar.clone())); } }
            if let Some(l) = &lift { if !bars.contains(&(l.win, l.bar.clone())) { bars.push((l.win, l.bar.clone())); } }
            self.wins.settle = Some((until, bars));
            self.wins.lift = lift; cx.notify();
        }
        if !self.wins.drag.is_idle() { self.drag_tick(cx); }
    }
    /// What the drag needs to know for an input.
    fn drag_facts(&self, i: &Input) -> Facts {
        let g = match i { Input::Begin(g) => Some(g), Input::Press { g, .. } => g.as_ref(), _ => self.wins.drag.grab() };
        let p = match i { Input::Move(p) | Input::Release(p) => *p, Input::Begin(g) => g.p0, Input::Press { at, .. } => *at, Input::Cancel => self.wins.desk.pointer().unwrap_or_default() };
        let carried = self.wins.drag.carried();
        let mut f = Facts { drag_out: self.saved.settings.drag_out, next_id: self.wins.next.max(1), alive: true, can_join: true, ..Default::default() };
        let Some(g) = g else { return f };
        f.alive = self.piece_alive(&g.piece) && self.wins.kind(g.src).is_some() && carried.is_none_or(|c| self.wins.kind(c).is_some());
        f.can_join = carried.and_then(|c| self.wins.kind(c)).is_none_or(WinKind::can_join);
        f.target = self.bar_at(p, g, carried);
        f.on_own_tab = self.wins.geo_on_desk(g.src, &self.tab_key(g.src, &g.bar, &g.piece.id, &g.piece.kind)).is_some_and(|r| r.contains(p));
        f.tear_at = p - (dpt(BAR_X, BAR_Y + 1.) + (g.p0 - g.tab));
        f
    }
    /// The key a tab records its place under: a whole window's tabs by bar, a tabs window's by kind.
    fn tab_key(&self, win: u64, bar: &str, id: &str, kind: &str) -> String { if self.wins.is_whole(win) { main_key(bar, id) } else { format!("tab:{kind}:{id}") } }
    /// The ids a bar of window `win` shows, in order.
    pub fn bar_items(&self, win: u64, bar: &str) -> Vec<String> {
        if self.wins.is_whole(win) { self.main_bar_items_of(win, bar) } else { self.wins.get(win).map(|w| w.pieces.iter().map(|p| p.id.clone()).collect()).unwrap_or_default() }
    }
    /// (0.14.1) Window `win`'s bar `bar` takes this piece: a tabs window any tab or panel; a whole window its own kind of
    /// tab for the project it shows, panels on its rail, and any project on its project tabs.
    fn takes(&self, win: u64, bar: &str, p: &Piece) -> bool {
        match self.wins.kind(win) {
            Some(WinKind::Tabs) => bar == "any" && p.kind != "project",
            Some(_) => bar_kind(bar) == main_bar(&p.kind) && (p.kind == "view" || p.kind == "project" || Some(&p.pid) == self.win_active_project(win).as_ref()),
            None => false,
        }
    }
    /// (0.14.1) The one hit-test: the front-most window under the point (the OS' order, the carried window skipped)
    /// decides; in it, the bar under the point that takes the piece. Its own bar keeps it within a margin when nothing
    /// else is under the pointer there (a wobble while reordering never tears it off).
    fn bar_at(&self, p: DPt, g: &Grab, skip: Option<u64>) -> Option<Slot> {
        let order = self.wins.desk.z_order(&self.wins.natives());
        let front = order.into_iter().filter(|id| Some(*id) != skip).find(|id| self.wins.frame(*id).is_some_and(|f| f.contains(p)));
        if let Some(w) = front {
            let bars: Vec<String> = self.wins.geo.borrow().keys().filter(|(x, k)| *x == w && k.starts_with("bar:")).map(|(_, k)| k[4..].to_string()).collect();
            for bar in bars {
                if !self.takes(w, &bar, &g.piece) { continue }
                if self.wins.geo_on_desk(w, &format!("bar:{bar}")).is_some_and(|r| r.contains(p)) { return Some(Slot { index: self.index_in_bar(w, &bar, p, &g.piece), win: w, bar }) }
            }
        }
        if Some(g.src) != skip && front.is_none_or(|w| w == g.src) && self.wins.geo_on_desk(g.src, &format!("bar:{}", g.bar)).is_some_and(|r| r.grow(MARGIN, MARGIN).contains(p)) {
            return Some(Slot { index: self.index_in_bar(g.src, &g.bar, p, &g.piece), win: g.src, bar: g.bar.clone() })
        }
        None
    }
    /// Where in a bar the piece would go: before the first of its other tabs whose middle is right of the pointer.
    fn index_in_bar(&self, win: u64, bar: &str, p: DPt, piece: &Piece) -> usize {
        let kinds: Vec<(String, String)> = if self.wins.is_whole(win) { self.main_bar_items_of(win, bar).into_iter().filter(|x| *x != piece.id).map(|x| (main_key(bar, &x), x)).collect() }
            else { self.wins.get(win).map(|w| w.pieces.iter().filter(|x| *x != piece).map(|x| (format!("tab:{}:{}", x.kind, x.id), x.id.clone())).collect()).unwrap_or_default() };
        // the rail's order is fixed: a panel goes to its own place there (moving along it reorders nothing)
        if bar == "view" { let me = RAIL.iter().position(|v| *v == piece.id).unwrap_or(RAIL.len()); return kinds.iter().filter(|(_, id)| RAIL.iter().position(|v| v == id).is_some_and(|i| i < me)).count() }
        kinds.iter().take_while(|(k, _)| self.wins.geo_on_desk(win, k).is_some_and(|r| { r.center().x < p.x })).count()
    }
    /// Do what the drag says.
    fn drag_effect(&mut self, e: Effect, window: Option<&mut Window>, cx: &mut Context<Self>) {
        match e {
            Effect::Put { piece, from, to } => { let from = from.filter(|f| f.win == to.win).map(|f| f.bar); self.move_into(piece, to.win, Some((to.bar, to.index)), from, cx) }
            Effect::TearOff { id, piece, at } => { let made = self.move_to_new_window_as(piece, Some(at), Opening::TearOff, cx); debug_assert_eq!(made, id); }
            Effect::NativeMove(win) => if let Some(window) = window { cx.stop_active_drag(window); self.wins.desk.begin_move(self.wins.native(win), window); },
            Effect::Place(win, at) => self.wins.desk.set_top_left(self.wins.native(win), at),
            Effect::SeeThrough(win, on) => self.wins.desk.see_through(self.wins.native(win), on),
            Effect::Hint(h) => if self.wins.hint != h { self.wins.hint = h; cx.notify(); },
            Effect::Click(piece, at) => self.tab_click(&piece, &at, cx),
            Effect::Front(win) => self.win_front(win, cx),
            Effect::Done => { self.wins_changed(cx); cx.notify(); }
        }
    }
    /// The drag's clock: while a drag is on, the pointer and its button are read on the desktop every 16 ms (never while
    /// drawing; nothing is redrawn unless the drag changes something). The drag ends when the button is up.
    fn drag_tick(&mut self, cx: &mut Context<Self>) {
        if self.wins.ticking { return }
        self.wins.ticking = true;
        cx.spawn(async move |w, cx| {
            let mut last: Option<DPt> = None;
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
                let go = w.update(cx, |w, cx| {
                    if w.wins.drag.is_idle() { w.wins.ticking = false; return false }
                    let Some(p) = w.wins.desk.pointer() else { return true };
                    if !w.wins.desk.button_down() { w.drag_input(Input::Release(p), None, cx); }
                    else if last != Some(p) && (w.wins.drag.owns_tab()) { w.drag_input(Input::Move(p), None, cx); }
                    last = Some(p);
                    true
                }).unwrap_or(false);
                if !go { break }
            }
        }).detach();
    }
    /// A click on a tab or a rail button (also one that moved a little and became a drag), in its bar.
    fn tab_click(&mut self, p: &Piece, at: &Slot, cx: &mut Context<Self>) {
        let (win, bar) = (at.win, at.bar.clone());
        if self.wins.lists(win, p) { if let Some(w) = self.wins.get_mut(win) { if let Some(i) = w.pieces.iter().position(|x| x == p) { w.active = i; } if w.kind.whole() { w.ctx.active_id = Some(p.id.clone()); } } self.wins_changed(cx); cx.notify(); return }
        if win != MAIN { let p = p.clone(); self.in_ctx(win, |w| w.tab_click_here(&p, &bar, cx)); return }
        self.tab_click_here(p, &bar, cx);
    }
    /// A click on a tab of bar `bar` of the whole window whose context is in.
    fn tab_click_here(&mut self, p: &Piece, bar: &str, cx: &mut Context<Self>) {
        if p.kind != "view" { self.piece_show_in(p, bar, cx); cx.notify(); return }
        // the rail buttons' own clicks: each opens its panel, a second click hides it
        match p.id.as_str() {
            "debug" => { self.dbg.shown = !self.dbg.shown; if self.dbg.shown { self.debug_load_configs(cx); } }
            v => if let Some(c) = center_of(v) { self.toggle_view(c, cx); },
        }
        cx.notify();
    }
    /// (0.13.0) The project a whole window shows (its context may be out).
    pub fn win_active_project(&self, id: u64) -> Option<String> {
        if self.wins.cur_id() == id { return self.saved.active_id.clone() }
        if id == MAIN { return self.wins.cur.as_ref().map(|e| e.main.active_id.clone()).unwrap_or_else(|| self.saved.active_id.clone()) }
        self.wins.get(id).and_then(|w| w.ctx.active_id.clone().or_else(|| w.pieces.get(w.active).map(|p| p.id.clone())))
    }

    /// A rail button of a panel (Review, Agents, Docker, Web, Databases, Debug) is that panel's tab: dragged out of the
    /// rail it becomes a window of its own; a right-click offers the same.
    /// (Drawn through `rail_tab` once the button is made.)
    pub fn rail_piece(&self, el: gpui_kit::Stateful<gpui_kit::Div>, view: &'static str, cx: &mut Context<Self>) -> gpui_kit::Stateful<gpui_kit::Div> {
        // (a panel follows the project the window shows: it carries none)
        let piece = Piece { kind: "view".into(), id: view.into(), pid: String::new() };
        let out = self.wins.view_out(view).is_some();
        let gw = self.wins.cur_id();
        let hint = self.wins.hint.as_ref().is_some_and(|h| h.win == gw && h.bar == "view" && self.main_bar_items_of(gw, "view").get(h.index).is_some_and(|x| x == view));
        let p2 = piece.clone();
        el
            // in a window of its own: a small mark (a tap brings that window to the front)
            .when(out, |d| d.child(div().absolute().bottom(px(3.)).left(px(15.)).w(px(6.)).h(px(2.)).rounded(px(1.)).bg(self.theme().blue)))
            .when(hint, |d| d.border_t_2().border_color(self.theme().clay))
            .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((p2.clone(), e.position)); w.redraw(OVER, cx); }))
            .on_drag(crate::ui::chat::TabDrag::tab(piece, "view", view_title(view).into()), |d, grab, window, cx| ghost(d, grab, window, cx))
    }

    /// (0.14.2) A rail button, finished: drawn as every tab is (`bar_tab`; the rail is a column).
    pub fn rail_tab(&self, el: gpui_kit::Stateful<gpui_kit::Div>, view: &'static str, cx: &Context<Self>) -> AnyElement { self.bar_tab(el, self.wins.cur_id(), "view", main_key("view", view), ("view", view), None, cx) }

    // ------------------------------------------------------------------------------------------------ menus

    /// (0.13.0, 0.14.2) Where a project opens when the window already shows one: This Tab (it takes the place of the
    /// project shown there, which closes), New Tab (a project tab added to this window), Cancel; "Remember my choice"
    /// (Settings → General → "Open projects in" changes it back). The buttons come from `OPEN_IN`.
    pub fn where_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::ui::recentui::OpenIn;
        let (root, remember) = self.wins.where_ask.clone()?;
        let name = crate::ui::shell::folder_name(&root);
        let btn = |id: &'static str, label: &'static str, main: bool| div().id(id).relative().child(probe(id)).cursor_pointer().h(px(32.)).px(px(14.)).flex().items_center().rounded(px(8.)).text_size(px(13.5)).font_weight(FontWeight::MEDIUM)
            .when(main, |d| d.bg(t.clay).text_color(t.on_clay)).when(!main, |d| d.bg(t.island2).text_color(t.tx).border_1().border_color(t.bd2)).child(label);
        let pick = move |how: OpenIn| move |w: &mut Workspace, _: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut Context<Workspace>| { let Some((root, rem)) = w.wins.where_ask.take() else { return }; if rem { w.saved.settings.open_in = how.setting().into(); } w.open_project_in(&root, how, cx); };
        Some(div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(gpui_kit::rgba(0x00000066))
            .child(div().w(px(420.)).max_w_full().p(px(18.)).flex().flex_col().gap(px(12.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Open “{name}”")))
                .child(div().text_size(px(13.)).text_color(t.mu).child("Where should it open?"))
                .child(div().id("where-remember").relative().child(probe("where-remember")).cursor_pointer().flex().items_center().gap(px(8.)).text_size(px(13.)).text_color(t.mu)
                    .child(div().size(px(16.)).rounded(px(4.)).border_1().border_color(t.bd2).flex().items_center().justify_center().when(remember, |d| d.bg(t.clay).child(icon("check", 11., t.on_clay))))
                    .child("Remember my choice")
                    .on_click(cx.listener(|w, _, _, cx| { if let Some(x) = w.wins.where_ask.as_mut() { x.1 = !x.1; } w.redraw(OVER, cx); })))
                .child(div().flex().flex_wrap().justify_end().gap(px(8.))
                    .child(btn("where-cancel", "Cancel", false).on_click(cx.listener(|w, _, _, cx| { w.wins.where_ask = None; w.redraw(OVER, cx); })))
                    .child(btn("where-new", OpenIn::NewTab.button(), false).on_click(cx.listener(pick(OpenIn::NewTab))))
                    .child(btn("where-this", OpenIn::ThisTab.button(), true).on_click(cx.listener(pick(OpenIn::ThisTab))))))
            .into_any_element())
    }

    /// (0.14.1) "Close “name”?" while work goes on in the project: what goes on, Cancel, Close Project.
    pub fn close_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, why, _) = self.wins.close_ask.clone()?;
        let name = self.saved.projects.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
        let btn = |id: &'static str, label: &'static str, main: bool| div().id(id).relative().child(probe(id)).cursor_pointer().h(px(32.)).px(px(14.)).flex().items_center().rounded(px(8.)).text_size(px(13.5)).font_weight(FontWeight::MEDIUM)
            .when(main, |d| d.bg(t.red).text_color(t.on_clay)).when(!main, |d| d.bg(t.island2).text_color(t.tx).border_1().border_color(t.bd2)).child(label);
        Some(div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(gpui_kit::rgba(0x00000066))
            .child(div().w(px(420.)).max_w_full().p(px(18.)).flex().flex_col().gap(px(12.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Close “{name}”?")))
                .child(div().text_size(px(13.)).text_color(t.mu).child(format!("{} It stops if you close.", capital(&why))))
                .child(div().flex().flex_wrap().justify_end().gap(px(8.))
                    .child(btn("close-cancel", "Cancel", false).on_click(cx.listener(|w, _, _, cx| { w.wins.close_ask = None; w.redraw(OVER, cx); })))
                    .child(btn("close-confirm", "Close Project", true).on_click(cx.listener(|w, _, _, cx| w.project_close_confirmed(cx))))))
            .into_any_element())
    }

    /// A tab's right-click menu items for windows: Move Tab to New Window; Move to Main Window (in a window of its own).
    pub fn tab_menu_view(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (piece, at) = self.wins.tab_menu.clone()?;
        let holder = self.wins.holder(&piece.kind, &piece.id);
        let alone = holder.and_then(|h| self.wins.get(h)).is_some_and(|w| w.pieces.len() == 1);
        let item = |id: &str, label: &str| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).flex().items_center().px(px(10.)).h(px(28.)).rounded(px(6.)).text_size(px(13.)).text_color(t.tx).cursor_pointer().hover(|s| s.bg(t.clay).text_color(t.on_clay)).child(label.to_string());
        let (p1, p2, p3) = (piece.clone(), piece.clone(), piece.clone());
        let vw = window.viewport_size();
        Some(div().absolute().occlude().left(menu_x(at.x, 224., vw.width)).top(at.y.min(vw.height - px(match piece.kind.as_str() { "file" => 215., "term" => 165., _ => 110. })).max(px(4.))).w(px(224.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(!alone, |d| d.child(item("tm-new-window", if piece.kind == "view" { "Move to New Window" } else { "Move Tab to New Window" }).on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.move_to_new_window(p1.clone(), None, cx); cx.notify(); }))))
            .when(holder.is_some(), |d| d.child(item("tm-main-window", "Move to Main Window").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.move_to_window(p2.clone(), MAIN, None, cx); w.win_front(MAIN, cx); }))))
            // (0.18.0) a file's: its page, and the app this device opens it with
            .when(piece.kind == "file" && crate::ui::opener::can_bring(&piece.id), |d| { let (f, f1, f2, f3) = (piece.id.clone(), piece.id.clone(), piece.id.clone(), piece.id.clone()); let page = crate::ui::opener::is_page(&f);
                d.child(div().h(px(1.)).my(px(4.)).bg(t.bd))
                    .when(page, |d| d.child(item("tm-page-tern", "Open in Tern").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.open_page(&f1, true, cx); cx.notify(); }))))
                    .when(page, |d| d.child(item("tm-page-browser", "Open in Browser").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.open_page(&f2, false, cx); cx.notify(); }))))
                    .child(item("tm-app", "Open with Default App").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.open_with_app(&f3, cx); cx.notify(); }))) })
            // (0.18.1) a terminal's: Close, Close Others, Close All (the project's, those in windows of their own too)
            .when(piece.kind == "term", |d| { let (id1, id2, pid) = (piece.id.clone(), piece.id.clone(), piece.pid.clone()); let more = self.terms_of(&piece.pid).len() > 1;
                d.child(div().h(px(1.)).my(px(4.)).bg(t.bd))
                    .child(item("tm-close", "Close").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.close_terms(vec![id1.clone()], None, cx); cx.notify(); })))
                    .when(more, |d| d.child(item("tm-close-others", "Close Others").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.close_other_terms(&id2, cx); cx.notify(); }))))
                    .child(item("tm-close-all", "Close All").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.close_all_terms(&pid, cx); cx.notify(); }))) })
            .when(piece.kind != "view" && piece.kind != "term", |d| d.child(div().h(px(1.)).my(px(4.)).bg(t.bd)).child(item("tm-close", "Close Tab").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.piece_close(&p3, cx); cx.notify(); }))))
            .into_any_element())
    }
    /// The commands (Window menu, Find Action, their keys).
    pub fn wins_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match id {
            "Tern.MoveTabToNewWindow" => {
                let Some(p) = self.piece_in_use(window, cx) else { self.flash("No tab to move", cx); return true };
                if self.wins.holder(&p.kind, &p.id).and_then(|h| self.wins.get(h)).is_some_and(|w| w.pieces.len() == 1) { self.flash("This tab has its own window already", cx); return true }
                self.ctx_leave(false);
                self.move_to_new_window(p, None, cx);
            }
            "Tern.MoveToMainWindow" => {
                let wid = self.wins.id_of(window.window_handle());
                // (0.13.0) from a project window: its project goes back to the main window
                if self.wins.kind(wid) == Some(WinKind::Project) { let Some(p) = self.saved.active_id.clone() else { self.flash("No project to move", cx); return true }; self.ctx_leave(false); self.move_to_window(Piece { kind: "project".into(), id: p.clone(), pid: p }, MAIN, None, cx); self.win_front(MAIN, cx); cx.notify(); return true }
                let Some(p) = (if wid == MAIN { None } else { self.piece_in_use(window, cx) }) else { self.flash("Already in the main window", cx); return true };
                self.ctx_leave(false);
                self.move_to_window(p, MAIN, None, cx);
                self.win_front(MAIN, cx);
            }
            "Tern.MergeAllWindows" => { if self.wins.list.is_empty() { self.flash("There is only the main window", cx); } else { self.merge_all_windows(cx); self.win_front(MAIN, cx); } }
            "Tern.ResetLayout" => {
                if self.wins.id_of(window.window_handle()) == MAIN { self.reset_layout(window, cx); }
                else if let Some(m) = self.wins.handle_of(MAIN) { let weak = cx.weak_entity(); cx.defer(move |cx| { let _ = m.update(cx, |_, window, cx| { let _ = weak.update(cx, |w, cx| w.reset_layout(window, cx)); window.activate_window(); }); }); }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
    /// (0.14.1) The whole window a window goes with (⌘M, the Dock): a tabs window with the whole window it came from;
    /// a whole window (the main one, a project window) with itself only.
    pub fn goes_with(&self, id: u64) -> u64 { if self.wins.is_whole(id) { id } else { self.full_of(id) } }
    /// Minimize (⌘M): the window in use, and the tabs windows that go with it.
    pub fn wins_minimize(&mut self, window: &mut Window) {
        let id = self.wins.id_of(window.window_handle());
        if self.wins.is_whole(id) {
            let with: Vec<u64> = self.wins.list.iter().map(|w| w.id).filter(|w| *w != id && self.goes_with(*w) == id).collect();
            for w in with { self.wins.min_with.push((id, w)); self.wins.desk.miniaturize(self.wins.native(w), true); }
        }
        window.minimize_window();
    }
    /// Tern comes to the front from the Dock: the main window, with the windows that go with it.
    pub fn wins_reopen(&self) {
        let ids: Vec<u64> = std::iter::once(MAIN).chain(self.wins.list.iter().map(|w| w.id).filter(|w| self.goes_with(*w) == MAIN)).collect();
        for id in ids { self.wins.desk.order_front(self.wins.native(id)); }
    }
}

fn capital(s: &str) -> String { let mut c = s.chars(); match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str() + ".", None => String::new() } }
/// The key a whole window's tab records its place under.
pub fn main_key(bar: &str, id: &str) -> String { format!("tab:{bar}:{id}") }
/// The main window's bounds at start (see `desk::main_bounds`).
pub fn main_bounds(cx: &App) -> (gpui_kit::WindowBounds, Option<gpui_kit::DisplayId>) { desk::main_bounds(cx) }
