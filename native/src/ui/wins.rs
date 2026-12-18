//! (0.12.0) Tabs and panels in windows of their own, all in one Tern (plans/0.12.0-windows.md).
//!
//! Every window belongs to the running Tern: the main window, and windows of their own that hold tabs ("pieces"): a
//! file, a Claude session, a database tab, a web page, a terminal, or a whole panel (Databases, Web, Docker, Agents,
//! Review, Debug). A piece is not copied: it stays where it lives (the project's tabs, sessions, the database tabs…),
//! and the main window leaves out what another window holds.
//!
//! How a window of its own draws: the same Workspace draws it, with that window's own context put in for the time it
//! draws or handles an event (its project, its shown tab, its page's address bar…), and the main window's put back
//! after (`enter` / `leave`). So every panel's code works there unchanged, and acts on what that window shows.
//!
//! Dragging (Chrome's rules, the owner's): inside a tab bar a drag reorders; out of it (beyond a small margin) the
//! tab becomes a window that follows the drag; over any tab bar of a Tern window that can hold it, it joins that bar
//! at the place shown; let go away from every bar, it stays a window there. GPUI's drag stays in the window it began
//! in, so where the pointer is on the screen is worked out here (`tear_move`), from each window's place.
use crate::core::store::{Piece, SavedWin, WinPlace};
use crate::theme::{Theme, SANS};
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, FontWeight, Pixels, Point, SharedString, WeakEntity, Window};
use std::cell::RefCell;
use std::collections::HashMap;

/// The main window's id in this module (windows of their own count from 1).
pub const MAIN: u64 = 0;
/// How far a tab may wobble outside its bar while reordering before it tears off (Sublime Text's one pixel is a known
/// complaint; Chrome keeps a margin too).
pub const MARGIN: f32 = 28.;
/// Where a window of its own has its first tab (after the traffic lights) and how tall its bar is.
pub const BAR_X: f32 = 84.;
pub const BAR_Y: f32 = 6.;
pub const BAR_H: f32 = 40.;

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
    fn default() -> Self { Ctx { active_id: None, center: Center::Editor, db_active: None, web_active: None, active_term: None, show_dbg: false, web_urlbox: None, web_urlbox_for: None, web_find: None, web_find_count: None, web_shown: None, web_url_force: false, full: false, show_claude: false, show_term: false, term_max: false, tree_scroll: None, tree_revealed: None, tree_reveal_for: None, review: None, review_ui: None } }
}

/// A window of its own.
pub struct Win {
    pub id: u64,
    pub handle: Option<AnyWindowHandle>,
    pub pieces: Vec<Piece>,
    pub active: usize,
    /// its own context (see `Ctx`), kept between its frames
    pub ctx: Ctx,
    /// where it is on the screen (its top left) until the window says so itself; and its size
    pub at: Point<Pixels>,
    pub size: gpui_kit::Size<Pixels>,
    /// its saved place (display, bounds, full screen), written when it moves or resizes
    pub place: Option<WinPlace>,
    /// the macOS window (to move it while a tab is dragged, and to host web pages)
    pub ns: usize,
    /// the title last given to macOS (only set again when it changes)
    pub title: String,
    /// (0.13.0) opened over a full-screen Tern window, in its Space (an ordinary window again once none is full screen)
    pub over_full: bool,
    /// (0.13.0) a project window: a whole workspace (its project tabs are its pieces, kind "project"), not a window
    /// holding tabs
    pub full: bool,
    /// (0.13.0) the window it was torn out of (the main window or a project window): a panel there shows that window's
    /// project, and it goes to the main window when that window closes
    pub owner: u64,
    /// (0.13.0) a project window that has held a project (an empty one made by File → New Window stays until it has)
    pub ever: bool,
}

/// A tab being dragged by the pointer (from any Tern window).
#[derive(Clone, Debug)]
pub struct Tear {
    pub piece: Piece,
    pub title: String,
    /// the window the drag began in (GPUI's drag stays there) and its bar
    pub src: u64,
    pub src_bar: String,
    /// where the pointer is on the tab (so the window follows the tab where it was taken)
    pub grab: Point<Pixels>,
    /// the window following the pointer
    pub torn: Option<u64>,
    /// the bar (window, bar) it was dropped into meanwhile (not its own bar)
    pub joined: Option<(u64, String)>,
    /// the pointer on the desktop
    pub at: Point<Pixels>,
    /// (0.13.0) where the pointer is on the window following it (from its top left), so the window keeps the tab under
    /// the pointer exactly where it was taken
    pub off: Option<Point<Pixels>>,
}

/// A press on a tab: the drag it may start (GPUI calls the ghost's constructor when it does).
#[derive(Clone, Debug)]
pub struct Pending { pub kind: &'static str, pub id: String, pub title: String, pub win: u64, pub grab: Point<Pixels> }

thread_local! {
    /// The drag GPUI just began (set by `ghost`, taken by the next mouse move of the window).
    pub static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    /// The tab is a window of its own now: GPUI's small picture is not drawn (the window is the picture).
    pub static GHOST_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Each window's tab bars and tabs as drawn last (window, key) → bounds inside that window.
    pub static GEO: RefCell<HashMap<(u64, String), Bounds<Pixels>>> = RefCell::new(HashMap::new());
    /// (tests) each window's top left on the desktop (a test window cannot move).
    pub static FAKE_AT: RefCell<HashMap<u64, Point<Pixels>>> = RefCell::new(HashMap::new());
    /// (tests) the displays (a second one left, right or above the main one), in the desktop's points.
    pub static FAKE_SCREENS: RefCell<Vec<Screen>> = const { RefCell::new(Vec::new()) };
    /// (tests) each window opened: its bounds (relative to its display, as GPUI takes them) and its display.
    pub static OPENED: RefCell<Vec<(u64, Bounds<Pixels>, Option<u64>)>> = const { RefCell::new(Vec::new()) };
    /// (tests) the windows in full screen.
    pub static FAKE_FULL: RefCell<std::collections::HashSet<u64>> = RefCell::new(std::collections::HashSet::new());
}

// ---------------------------------------------------------------------------------------------------- the desktop
//
// (0.13.0) Every window place is in ONE system: the desktop's points, (0,0) at the main display's top left, y down
// (macOS' global display space). GPUI's `window.bounds()` is relative to the window's own display (x minus that
// display's left, y from its top) and its displays all start at 0,0: mixing them with the desktop put a tab torn off
// on a second display onto the main one, made the dragged window miss the pointer, and made it jump near the edges.
// So windows and displays are read from AppKit here (NSWindow's frame, NSScreen), and GPUI's per-display bounds are
// used only where GPUI wants them (a window's bounds when it opens, with its display).

/// A display: its id (macOS' display number, GPUI's `DisplayId`), its frame and what it shows (without the menu bar
/// and the Dock), in the desktop's points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen { pub id: u64, pub frame: Bounds<Pixels>, pub visible: Bounds<Pixels> }
/// The displays now (the main one first): the test's when it set some.
pub fn screens() -> Vec<Screen> {
    let f = FAKE_SCREENS.with(|f| f.borrow().clone());
    if !f.is_empty() { return f }
    mac::screens()
}
/// The display a point of the desktop is on; between displays, the nearest one.
pub fn screen_of(p: Point<Pixels>) -> Option<Screen> {
    let all = screens();
    if let Some(s) = all.iter().find(|s| s.frame.contains(&p)) { return Some(*s) }
    let dist = |s: &Screen| { let b = s.frame; let dx = (f32::from(b.origin.x) - f32::from(p.x)).max(0.).max(f32::from(p.x) - f32::from(b.origin.x + b.size.width)); let dy = (f32::from(b.origin.y) - f32::from(p.y)).max(0.).max(f32::from(p.y) - f32::from(b.origin.y + b.size.height)); dx * dx + dy * dy };
    all.into_iter().min_by(|a, b| dist(a).total_cmp(&dist(b)))
}
/// Keep a window's top left where macOS would let a person put it: its top below the menu bar of the display the
/// pointer is on, and a part of it on that display (near an edge the window stops, it never jumps elsewhere).
pub fn keep_on_screen(at: Point<Pixels>, size: gpui_kit::Size<Pixels>, pointer: Point<Pixels>) -> Point<Pixels> {
    let Some(s) = screen_of(pointer) else { return at };
    let v = s.visible;
    let rp = gpui_kit::px;
    let x = at.x.max(v.origin.x - size.width + rp(80.)).min(v.origin.x + v.size.width - rp(80.));
    let y = at.y.max(v.origin.y).min(v.origin.y + v.size.height - rp(40.));
    gpui_kit::point(x, y)
}
/// Where a window opens for a point of the desktop: on the display that has it (else the nearest), inside what that
/// display shows; as GPUI wants it: bounds relative to that display, and the display. A window made during a drag
/// (`pointer`) opens on the pointer's display exactly where it was asked for (it follows the pointer from there).
pub fn open_place(at: Point<Pixels>, size: gpui_kit::Size<Pixels>, pointer: Option<Point<Pixels>>) -> Option<(Bounds<Pixels>, gpui_kit::DisplayId)> {
    if let Some(p) = pointer { let s = screen_of(p)?; return Some((Bounds { origin: gpui_kit::point(at.x - s.frame.origin.x, at.y - s.frame.origin.y), size }, gpui_kit::DisplayId::new(s.id))) }
    let s = screen_of(at)?;
    let v = s.visible;
    let w = size.width.min(v.size.width); let h = size.height.min(v.size.height);
    let x = at.x.max(v.origin.x).min(v.origin.x + v.size.width - w);
    let y = at.y.max(v.origin.y).min(v.origin.y + v.size.height - h);
    Some((Bounds { origin: gpui_kit::point(x - s.frame.origin.x, y - s.frame.origin.y), size: gpui_kit::size(w, h) }, gpui_kit::DisplayId::new(s.id)))
}

/// What the Workspace knows about its windows.
#[derive(Default)]
pub struct Wins {
    pub list: Vec<Win>,
    pub next: u64,
    pub main: Option<AnyWindowHandle>,
    pub main_ns: usize,
    /// the window used last (a click, a key, brought to the front): popups, Settings and messages open there
    pub in_use: u64,
    /// the window that draws the popups and messages now (stays while a popup is open)
    pub layer: u64,
    /// the window whose context is in the Workspace now (None: the main window's)
    pub cur: Option<Entered>,
    pub drag: Option<Tear>,
    /// a tab dragged over another window's bar: where it would go (window, bar, before this index)
    pub hint: Option<(u64, String, usize)>,
    /// the Tern windows that are active (in front with the keyboard)
    pub active: std::collections::HashSet<u64>,
    /// windows saved last time, opened once the main window is up
    pub restore: Option<Vec<SavedWin>>,
    /// a window of its own was closed by its red button: its tabs were closed (or asked about)
    pub closing: std::collections::HashSet<u64>,
    /// a tab's right-click menu for windows (the tab, where)
    pub tab_menu: Option<(Piece, Point<Pixels>)>,
    /// the window a tab drag began in: kept while the drag lasts even when emptied (it owns the drag), hidden
    pub keep: Option<u64>,
    /// an input's first window (where it was made) and the other windows it got focus hooks for (see `adopt_*`)
    pub home: HashMap<gpui_kit::EntityId, gpui_kit::WindowId>,
    pub adopted: std::collections::HashSet<(gpui_kit::EntityId, gpui_kit::WindowId)>,
    pub adopt_subs: Vec<gpui_kit::Subscription>,
    /// windows minimized with the main window (they come back with it; one minimized by itself stays)
    pub min_with_main: Vec<u64>,
    /// saved windows whose tabs are not there yet (database consoles made when their view first draws, sessions coming
    /// from another machine): tried again for a while, and kept in the saved state meanwhile
    pub pending: Vec<SavedWin>,
    pub pending_until: Option<std::time::Instant>,
    /// after an event of a window of its own: the main window comes to the front (something opened there)
    pub front_main: bool,
    /// (0.13.0) the main window's title last given to macOS
    pub main_title: String,
    /// (0.13.0) after an event of a window: this project window comes to the front (a project open there was asked for)
    pub front_other: Option<u64>,
    pub pending_tick: bool,
    /// (0.13.0) a window made during the drag that goes on: kept (unseen) when its tab joins a bar, and used again when
    /// the tab leaves the bar (no window opened and closed at every crossing: that blinked)
    pub spare: Option<u64>,
    /// (0.13.0) "Open <project>: This Window / New Window?" (the folder, "remember my choice" ticked)
    pub where_ask: Option<(String, bool)>,
}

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
    /// (0.13.0) a project window: the open projects when it went in (a project opened meanwhile is its)
    before: Vec<String>,
}

impl Wins {
    pub fn idx(&self, id: u64) -> Option<usize> { self.list.iter().position(|w| w.id == id) }
    pub fn get(&self, id: u64) -> Option<&Win> { self.list.iter().find(|w| w.id == id) }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Win> { self.list.iter_mut().find(|w| w.id == id) }
    /// The window holding this piece (a window of its own), if any.
    pub fn holder(&self, kind: &str, id: &str) -> Option<u64> { self.list.iter().find(|w| w.pieces.iter().any(|p| p.kind == kind && p.id == id)).map(|w| w.id) }
    /// The window whose context is in now (MAIN when none).
    pub fn cur_id(&self) -> u64 { self.cur.as_ref().map(|e| e.win).unwrap_or(MAIN) }
    /// Held by a window other than the one drawing now: the one drawing leaves it out.
    pub fn elsewhere(&self, kind: &str, id: &str) -> bool { self.holder(kind, id).is_some_and(|w| w != self.cur_id()) }
    /// The piece the window drawing now shows (None: the main window).
    /// (0.13.0: none for a project window, which draws as the main window does)
    pub fn cur_piece(&self) -> Option<&Piece> { self.cur.as_ref().filter(|e| e.piece.kind != "window").map(|e| &e.piece) }
    /// A window of its own showing one tab of a panel (not the whole panel): the panel's own tab bar is left out
    /// (the window's bar is its tab bar).
    pub fn own_bar_hidden(&self) -> bool { self.cur.as_ref().is_some_and(|e| e.piece.kind != "view" && e.piece.kind != "window") }
    /// The id of this GPUI window (MAIN for the main window and anything unknown).
    pub fn id_of(&self, h: AnyWindowHandle) -> u64 { self.list.iter().find(|w| w.handle == Some(h)).map(|w| w.id).unwrap_or(MAIN) }
    pub fn handle_of(&self, id: u64) -> Option<AnyWindowHandle> { if id == MAIN { self.main } else { self.get(id).and_then(|w| w.handle) } }
    /// A panel (Databases, Web…) is in a window of its own.
    pub fn view_out(&self, v: &str) -> Option<u64> { self.holder("view", v) }
    /// (0.13.0) A whole workspace: the main window or a project window.
    pub fn is_full(&self, id: u64) -> bool { id == MAIN || self.get(id).is_some_and(|w| w.full) }
    /// (0.13.0) The window showing a project (its project tabs hold it): a project window, else the main window.
    pub fn project_win(&self, pid: &str) -> u64 { self.holder("project", pid).unwrap_or(MAIN) }
}

/// The view name of a center view.
pub fn view_of(c: Center) -> &'static str { match c { Center::Database => "database", Center::Web => "web", Center::Docker => "docker", Center::Agents => "agents", Center::Review => "review", Center::Editor => "" } }
pub fn center_of(v: &str) -> Option<Center> { match v { "database" => Some(Center::Database), "web" => Some(Center::Web), "docker" => Some(Center::Docker), "agents" => Some(Center::Agents), "review" => Some(Center::Review), _ => None } }
pub fn view_title(v: &str) -> &'static str { match v { "database" => "Databases", "web" => "Web", "docker" => "Docker", "agents" => "Agents", "review" => "Review", "debug" => "Debug", _ => "Panel" } }
fn view_icon(v: &str) -> &'static str { match v { "database" => "database", "web" => "web", "docker" => "box", "agents" => "spark", "review" => "diff", "debug" => "dbg-bug", _ => "files" } }
/// The tab bar of the main window that holds this kind of tab.
pub fn main_bar(kind: &str) -> &'static str { match kind { "file" => "file", "session" => "session", "db" => "db", "web" => "web", "term" => "term", "project" => "project", _ => "view" } }

/// Record where a tab bar or a tab is drawn in its window (for drags that cross windows).
pub fn geo(win: u64, key: String) -> AnyElement {
    gpui_kit::canvas(move |b, _, _| { GEO.with(|g| g.borrow_mut().insert((win, key.clone()), b)); }, |_, _, _, _| {}).absolute().inset_0().into_any_element()
}

/// The picture under the pointer while a tab is dragged inside its window; it also tells this module a tab drag began
/// (and where the tab was taken). Every tab that can move to a window of its own starts its drag with it.
pub fn ghost(d: &crate::ui::chat::TabDrag, grab: Point<Pixels>, window: &mut Window, cx: &mut App) -> Entity<crate::ui::chat::DragGhost> {
    let win = cx.try_global::<crate::ui::shell::WsHandle>().and_then(|h| h.0.upgrade()).map(|ws| ws.read(cx).wins.id_of(window.window_handle())).unwrap_or(MAIN);
    PENDING.with(|p| *p.borrow_mut() = Some(Pending { kind: d.kind, id: d.id.clone(), title: d.title.clone(), win, grab }));
    GHOST_OFF.with(|g| g.set(false));
    let t = cx.try_global::<crate::ui::shell::WsHandle>().and_then(|h| h.0.upgrade()).map(|ws| ws.read(cx).theme()).unwrap_or_else(Theme::dark);
    cx.new(|_| crate::ui::chat::DragGhost { title: d.title.clone(), t })
}


/// The root view of a window of its own: the Workspace draws it.
pub struct PanelWin { pub ws: WeakEntity<Workspace>, pub id: u64 }
impl gpui_kit::Render for PanelWin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id;
        match self.ws.upgrade() { Some(ws) => ws.update(cx, |w, cx| w.win_view(id, window, cx)), None => div().into_any_element() }
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod mac {
    use super::Screen;
    use gpui_kit::{point, px, size, Bounds};
    use objc2_app_kit::{NSEvent, NSScreen, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask, NSWindowTabbingMode};
    use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSString};
    /// The macOS window of a GPUI window.
    pub fn ns_window(window: &gpui_kit::Window) -> usize {
        use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(h) = HasWindowHandle::window_handle(window) else { return 0 };
        let RawWindowHandle::AppKit(h) = h.as_raw() else { return 0 };
        let view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
        view.window().map(|w| objc2::rc::Retained::as_ptr(&w) as usize).unwrap_or(0)
    }
    /// The main display's height: AppKit counts y up from its bottom, the desktop's points count down from its top.
    fn main_h(mtm: MainThreadMarker) -> Option<f64> { NSScreen::screens(mtm).iter().next().map(|m| m.frame().size.height) }
    fn flip(r: NSRect, h: f64) -> Bounds<gpui_kit::Pixels> { Bounds { origin: point(px(r.origin.x as f32), px((h - r.origin.y - r.size.height) as f32)), size: size(px(r.size.width as f32), px(r.size.height as f32)) } }
    /// Every display, in the desktop's points (the main display's top left is 0,0; y down), the main one first.
    pub fn screens() -> Vec<Screen> {
        let Some(mtm) = MainThreadMarker::new() else { return vec![] };
        let Some(h) = main_h(mtm) else { return vec![] };
        NSScreen::screens(mtm).iter().map(|s| {
            let key = NSString::from_str("NSScreenNumber");
            let id = s.deviceDescription().objectForKey(&key).map(|n| unsafe { let v: u32 = objc2::msg_send![&*n, unsignedIntValue]; v as u64 }).unwrap_or(0);
            Screen { id, frame: flip(s.frame(), h), visible: flip(s.visibleFrame(), h) }
        }).collect()
    }
    /// A window's frame in the desktop's points.
    pub fn win_frame(ns: usize) -> Option<Bounds<gpui_kit::Pixels>> {
        if ns == 0 { return None }
        let mtm = MainThreadMarker::new()?;
        let h = main_h(mtm)?;
        let w: &NSWindow = unsafe { &*(ns as *const NSWindow) };
        Some(flip(w.frame(), h))
    }
    /// The pointer in the desktop's points (never moves with a window that follows it).
    pub fn mouse() -> Option<gpui_kit::Point<gpui_kit::Pixels>> {
        let mtm = MainThreadMarker::new()?;
        let h = main_h(mtm)?;
        let p = NSEvent::mouseLocation();
        Some(point(px(p.x as f32), px((h - p.y) as f32)))
    }
    /// Put a window's top left at this point of the desktop (its points: from the main display's top left, y down).
    pub fn move_to(ns: usize, x: f64, y: f64) {
        if ns == 0 { return }
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(h) = main_h(mtm) else { return };
        let w: &NSWindow = unsafe { &*(ns as *const NSWindow) };
        w.setFrameTopLeftPoint(NSPoint::new(x, h - y));
    }
    /// A window of its own is never made a native tab of another (macOS' "Prefer tabs" in full screen).
    pub fn no_tabbing(ns: usize) {
        if ns == 0 { return }
        let w: &NSWindow = unsafe { &*(ns as *const NSWindow) };
        w.setTabbingMode(NSWindowTabbingMode::Disallowed);
    }
    /// In full screen (its own Space).
    pub fn is_full(ns: usize) -> bool { if ns == 0 { return false } let w: &NSWindow = unsafe { &*(ns as *const NSWindow) }; w.styleMask().contains(NSWindowStyleMask::FullScreen) }
    /// (0.13.0) A window opened from a full-screen window stays over it, in that Space, as Chrome's torn-off tab does
    /// (macOS would put a new window in a full-screen Space of its own): auxiliary to full screen; above the others
    /// while it follows a drag.
    pub fn over_full(ns: usize, dragging: bool) {
        if ns == 0 { return }
        let w: &NSWindow = unsafe { &*(ns as *const NSWindow) };
        let mut b = w.collectionBehavior();
        b.remove(NSWindowCollectionBehavior::FullScreenPrimary);
        b.insert(NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::MoveToActiveSpace);
        w.setCollectionBehavior(b);
        w.setLevel(if dragging { 3 } else { 0 });
    }
    /// Back to an ordinary window (it can go full screen itself again).
    pub fn normal(ns: usize) {
        if ns == 0 { return }
        let w: &NSWindow = unsafe { &*(ns as *const NSWindow) };
        let mut b = w.collectionBehavior();
        b.remove(NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::MoveToActiveSpace);
        b.insert(NSWindowCollectionBehavior::FullScreenPrimary);
        w.setCollectionBehavior(b);
        w.setLevel(0);
    }
    /// The level only (a window over a full-screen one, no longer following a drag).
    pub fn level(ns: usize, floating: bool) { if ns == 0 { return } let w: &NSWindow = unsafe { &*(ns as *const NSWindow) }; w.setLevel(if floating { 3 } else { 0 }); }
    /// Unseen but still on the screen (ordered out, it might stop getting the drag's events).
    pub fn hide(ns: usize) { if ns == 0 { return } let w: &NSWindow = unsafe { &*(ns as *const NSWindow) }; w.setAlphaValue(0.0); w.setIgnoresMouseEvents(true); }
    /// Seen again (a window kept unseen during a drag and used again).
    pub fn show(ns: usize) { if ns == 0 { return } let w: &NSWindow = unsafe { &*(ns as *const NSWindow) }; w.setAlphaValue(1.0); w.setIgnoresMouseEvents(false); }
    pub fn order_front(ns: usize) { if ns == 0 { return } let w: &NSWindow = unsafe { &*(ns as *const NSWindow) }; w.orderFront(None); }
    pub fn miniaturize(ns: usize, on: bool) {
        if ns == 0 { return }
        let w: &NSWindow = unsafe { &*(ns as *const NSWindow) };
        if on { w.miniaturize(None); } else if w.isMiniaturized() { w.deminiaturize(None); }
    }
}
#[cfg(not(all(target_os = "macos", not(test))))]
mod mac {
    use super::Screen;
    pub fn ns_window(_: &gpui_kit::Window) -> usize { 0 }
    pub fn screens() -> Vec<Screen> { vec![] }
    pub fn win_frame(_: usize) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> { None }
    pub fn mouse() -> Option<gpui_kit::Point<gpui_kit::Pixels>> { None }
    pub fn move_to(_: usize, _: f64, _: f64) {}
    pub fn no_tabbing(_: usize) {}
    pub fn is_full(_: usize) -> bool { false }
    pub fn over_full(_: usize, _: bool) {}
    pub fn normal(_: usize) {}
    pub fn level(_: usize, _: bool) {}
    pub fn order_front(_: usize) {}
    pub fn hide(_: usize) {}
    pub fn show(_: usize) {}
    pub fn miniaturize(_: usize, _: bool) {}
}
pub fn ns_window(window: &Window) -> usize { mac::ns_window(window) }

impl Workspace {
    // ------------------------------------------------------------------------------------------------ context

    /// Put window `id`'s context in (its project, its shown tab, its address bar…). False when it has nothing to show.
    pub fn ctx_enter(&mut self, id: u64) -> bool {
        if self.wins.cur.as_ref().is_some_and(|e| e.win == id) { return true }
        self.ctx_leave(false);
        let Some(i) = self.wins.idx(id) else { return false };
        // (0.13.0) a project window: a whole workspace with its own projects
        if self.wins.list[i].full {
            let mut own = std::mem::take(&mut self.wins.list[i].ctx);
            own.full = true;
            let mine: Vec<String> = self.wins.list[i].pieces.iter().map(|p| p.id.clone()).collect();
            if !own.active_id.as_ref().is_some_and(|a| mine.contains(a)) { own.active_id = mine.get(self.wins.list[i].active).or(mine.first()).cloned(); }
            let before: Vec<String> = self.saved.projects.iter().map(|p| p.id.clone()).collect();
            let main = self.ctx_swap(own, true);
            let piece = Piece { kind: "window".into(), id: id.to_string(), pid: String::new() };
            self.wins.cur = Some(Entered { win: id, main, proj: None, set_file: None, set_sess: None, set_center: self.center, set_db: None, set_web: None, set_term: None, piece, before });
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
        self.wins.cur = Some(Entered { win: id, main, proj, set_file, set_sess, set_center: self.center, set_db: self.db.active.clone(), set_web: self.web.active.clone(), set_term: self.active_term.clone(), piece, before: vec![] });
        true
    }
    /// (0.13.0) A project window's context goes back: what it showed is kept as its own; a project opened in it joins
    /// its project tabs; one open in another window is shown there (that window comes to the front) instead of twice.
    fn ctx_leave_full(&mut self, e: Entered) -> bool {
        let win = e.win;
        let now = self.saved.active_id.clone();
        let mut own = self.ctx_swap(e.main, true);
        own.full = true;
        let was = self.wins.get(win).and_then(|w| w.pieces.get(w.active).map(|p| p.id.clone()));
        let mut changed = false;
        // projects opened during the event (Open Folder… in this window): they are this window's
        let new: Vec<String> = self.saved.projects.iter().map(|p| p.id.clone()).filter(|id| !e.before.contains(id) && self.wins.holder("project", id).is_none()).collect();
        if let Some(w) = self.wins.get_mut(win) { for id in &new { w.pieces.push(Piece { kind: "project".into(), id: id.clone(), pid: id.clone() }); w.ever = true; changed = true; } }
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
        if self.wins.get(e.win).is_some_and(|w| w.full) { return self.ctx_leave_full(e) }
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
            full, show_claude: self.show_claude, show_term: self.show_term, term_max: self.term_max,
            tree_scroll: if full { Some(std::mem::take(&mut self.tree.scroll)) } else { None }, tree_revealed: if full { self.tree.revealed.take() } else { None }, tree_reveal_for: if full { self.tree.reveal_for.take() } else { None },
            review: if full { self.review.take() } else { None }, review_ui: if full { self.review_ui.take() } else { None },
        };
        if full { self.saved.active_id = c.active_id.filter(|a| self.saved.projects.iter().any(|p| &p.id == a)); self.show_claude = c.show_claude; self.show_term = c.show_term; self.term_max = c.term_max;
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
            || self.wins.where_ask.is_some() || self.remote.ask.is_some() || self.files.ask.is_some() || self.files.mover.is_some() || self.files.ai_new.is_some() || self.db.dlg.is_some() || self.web.dlg.is_some() || self.db.rec.is_some() || self.db.confirm.is_some()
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
            "file" => self.saved.projects.iter().filter(|p| p.tabs.iter().any(|t| t.path == id)).map(|p| p.id.clone()).find(|pid| Some(pid) == self.saved.active_id.as_ref()).or_else(|| self.saved.projects.iter().find(|p| p.tabs.iter().any(|t| t.path == id)).map(|p| p.id.clone())),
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
            "file" => proj.is_some_and(|x| x.tabs.iter().any(|t| t.path == p.id)),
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
        if !self.wins.is_full(id) { return self.wins.get(id).and_then(|w| w.pieces.get(w.active).cloned()) }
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
    fn piece_take(&mut self, piece: &Piece, keep: Option<u64>, cx: &mut Context<Self>) {
        let Some(h) = self.wins.holder(&piece.kind, &piece.id) else { return };
        let held = self.wins.keep == Some(h) || self.wins.spare == Some(h);
        let Some(w) = self.wins.get_mut(h) else { return };
        if let Some(i) = w.pieces.iter().position(|p| p.kind == piece.kind && p.id == piece.id) { w.pieces.remove(i); if w.active > i || w.active >= w.pieces.len() { w.active = w.active.saturating_sub(1); } }
        if w.pieces.is_empty() && keep != Some(h) && !held { self.win_remove(h, cx); }
        else if w.pieces.is_empty() { mac::hide(w.ns); }
    }
    /// The main window shows a piece again (its panel, its tab chosen).
    fn piece_show_in_main(&mut self, p: &Piece, cx: &mut Context<Self>) {
        match p.kind.as_str() {
            "file" => { if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == p.pid) { q.active = Some(p.id.clone()); } if self.saved.active_id.as_ref() == Some(&p.pid) { self.center = Center::Editor; } }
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
            "file" => if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == p.pid) { if q.active.as_deref() == Some(&p.id) { q.active = q.tabs.iter().map(|t| t.path.clone()).find(|x| !held(&self.wins, "file", x)); } },
            "session" => if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == p.pid) { if q.active_session.as_deref() == Some(&p.id) { q.active_session = q.sessions.iter().map(|s| s.id.clone()).find(|x| !held(&self.wins, "session", x)); } },
            "db" => if self.db.active.as_deref() == Some(&p.id) { self.db.active = None; },
            "web" => if self.web.active.as_deref() == Some(&p.id) { self.web.active = None; },
            "term" => if self.active_term.as_deref() == Some(&p.id) { self.active_term = None; },
            // (0.13.0) a project leaving its window: the window shows its next project (none: its welcome screen)
            "project" => if self.saved.active_id.as_deref() == Some(&p.id) { let next = self.win_projects().into_iter().filter(|x| *x != p.id).last(); self.saved.active_id = next; self.refresh_project(); },
            _ => {}
        }
    }
    /// Move a tab or panel into a new window of its own, with its top left at `at` on the screen (None: beside the
    /// main window). The main window shows the next tab of that kind. Returns the new window's id.
    pub fn move_to_new_window(&mut self, piece: Piece, at: Option<Point<Pixels>>, cx: &mut Context<Self>) -> u64 {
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
        let size = match (piece.kind.as_str(), piece.id.as_str()) { ("session", _) | ("term", _) => gpui_kit::size(rp(560.), rp(760.)), ("view", "database") | ("view", "web") | ("view", "agents") | ("view", "docker") => gpui_kit::size(rp(1180.), rp(780.)), ("project", _) => gpui_kit::size(rp(1280.), rp(820.)), _ => gpui_kit::size(rp(980.), rp(720.)) };
        // (from a menu: beside the window in use, on its display; never at a place of the main display)
        let at = at.unwrap_or_else(|| self.beside_in_use());
        let title = self.piece_title(&piece);
        let full = piece.kind == "project";
        let ctx = if full { Ctx { full: true, active_id: Some(piece.id.clone()), show_claude: self.show_claude, show_term: false, ..Ctx::default() } } else { Ctx::default() };
        self.wins.list.push(Win { id, handle: None, pieces: vec![piece], active: 0, ctx, at, size, place: None, ns: 0, title, over_full: false, full, owner: home, ever: full });
        self.win_open(id, cx);
        self.wins_changed(cx);
        id
    }
    /// A new window's place from a menu: beside the window in use, on its display.
    fn beside_in_use(&self) -> Point<Pixels> {
        let rp = gpui_kit::px;
        let n = self.wins.list.len() as f32;
        let o = FAKE_AT.with(|f| f.borrow().get(&self.wins.in_use).copied()).or_else(|| mac::win_frame(self.ns_of(self.wins.in_use)).map(|f| f.origin)).unwrap_or_default();
        o + gpui_kit::point(rp(60. + 36. * n), rp(60. + 36. * n))
    }
    /// (0.13.0) File → New Window: an empty project window in this Tern (its welcome screen; Open Folder… there opens
    /// the project in it). The second Tern (its own projects and sessions) is File → New Tern Instance.
    pub fn new_project_window(&mut self, cx: &mut Context<Self>) -> u64 {
        self.ctx_leave(false);
        self.wins.next = self.wins.next.max(1); let id = self.wins.next; self.wins.next += 1;
        let rp = gpui_kit::px;
        let at = self.beside_in_use();
        let ctx = Ctx { full: true, show_claude: self.show_claude, ..Ctx::default() };
        self.wins.list.push(Win { id, handle: None, pieces: vec![], active: 0, ctx, at, size: gpui_kit::size(rp(1280.), rp(820.)), place: None, ns: 0, title: "Tern".into(), over_full: false, full: true, owner: MAIN, ever: false });
        self.win_open(id, cx);
        self.set_in_use(id);
        cx.notify();
        id
    }
    /// The whole window a window belongs to: itself (the main window, a project window), else the one it was torn
    /// out of (the main window when that one is gone).
    pub fn full_of(&self, id: u64) -> u64 { if self.wins.is_full(id) { return id } self.wins.get(id).map(|w| w.owner).filter(|o| self.wins.is_full(*o)).unwrap_or(MAIN) }
    /// The whole window a piece in no window of its own is shown in: its project's window (a panel: the window in use).
    pub fn piece_home(&self, p: &Piece) -> u64 {
        match p.kind.as_str() { "project" => self.wins.project_win(&p.id), "view" => self.full_of(self.wins.in_use), _ => self.wins.project_win(&p.pid) }
    }
    /// Do something in window `win`'s context (a whole window: its project, its views), the main window's put back after.
    pub fn in_ctx<R>(&mut self, win: u64, f: impl FnOnce(&mut Self) -> R) -> R {
        if win == MAIN || !self.wins.is_full(win) { self.ctx_leave(false); return f(self) }
        let was = self.wins.cur_id();
        self.ctx_enter(win); let r = f(self); self.ctx_leave(false);
        if was != MAIN { self.ctx_enter(was); }
        r
    }
    /// The projects of the whole window whose context is in (the main window: those in no project window).
    pub fn win_projects(&self) -> Vec<String> {
        let id = self.wins.cur_id();
        if id != MAIN && self.wins.is_full(id) { return self.wins.get(id).map(|w| w.pieces.iter().map(|p| p.id.clone()).collect()).unwrap_or_default() }
        self.saved.projects.iter().map(|p| p.id.clone()).filter(|x| self.wins.holder("project", x).is_none()).collect()
    }
    /// Move a piece into window `to` (MAIN: back to the main window), before `index` of that window's bar (None: at
    /// the end); the window it left closes when empty.
    pub fn move_to_window(&mut self, piece: Piece, to: u64, index: Option<usize>, cx: &mut Context<Self>) {
        self.ctx_leave(false);
        let from = self.wins.holder(&piece.kind, &piece.id);
        if self.wins.is_full(to) && !(piece.kind == "project" && to != MAIN) {
            // (0.13.0) into a whole window (the main window, a project window's bars): it shows it there
            if piece.kind == "project" && from.is_some() { let p = piece.clone(); let h = from.unwrap(); self.in_ctx(h, |w| w.main_forget(&p)); }
            else if from.is_none() && piece.kind != "project" { let home = self.piece_home(&piece); if home != to { let p = piece.clone(); self.in_ctx(home, |w| w.main_forget(&p)); } }
            self.piece_take(&piece, None, cx);
            let p = piece.clone();
            self.in_ctx(to, |w| { if let Some(i) = index { w.main_reorder(&p, i); } w.piece_show_in_main(&p, cx); });
        } else {
            if from == Some(to) {
                if let (Some(w), Some(i)) = (self.wins.get_mut(to), index) { if let Some(j) = w.pieces.iter().position(|p| *p == piece) { let x = w.pieces.remove(j); let i = if i > j { i - 1 } else { i }.min(w.pieces.len()); w.pieces.insert(i, x); w.active = i; } }
            } else {
                if from.is_none() { let home = self.piece_home(&piece); let p = piece.clone(); self.in_ctx(home, |w| { w.main_forget(&p); if p.kind == "view" && center_of(&p.id) == Some(w.center) { w.center = Center::Editor; } }); }
                else if piece.kind == "project" { let p = piece.clone(); let h = from.unwrap(); self.in_ctx(h, |w| w.main_forget(&p)); }
                self.piece_take(&piece, Some(to), cx);
                let full = self.wins.get(to).is_some_and(|w| w.full);
                if let Some(w) = self.wins.get_mut(to) { let i = index.unwrap_or(w.pieces.len()).min(w.pieces.len()); w.pieces.insert(i, piece.clone()); w.active = i; if full { w.ctx.active_id = Some(piece.id.clone()); w.ever = true; } }
                // (a piece moved into a window of its own belongs to the whole window it came from)
                if !full { let o = self.piece_home(&piece); if let Some(w) = self.wins.get_mut(to) { if w.pieces.len() == 1 { w.owner = o; } } }
            }
        }
        self.wins_changed(cx);
        cx.notify();
    }
    /// Put `piece` before the `i`-th tab the main window shows in its bar (the order of the project's tabs, sessions…).
    fn main_reorder(&mut self, piece: &Piece, i: usize) {
        let shown: Vec<String> = self.main_bar_items(main_bar(&piece.kind)).into_iter().filter(|x| *x != piece.id).collect();
        let before = shown.get(i).cloned();
        let id = piece.id.clone();
        fn put<T>(v: &mut Vec<T>, key: impl Fn(&T) -> &str, id: &str, before: Option<&String>) { let Some(j) = v.iter().position(|x| key(x) == id) else { return }; let x = v.remove(j); let at = before.and_then(|b| v.iter().position(|x| key(x) == b.as_str())).unwrap_or(v.len()); v.insert(at, x); }
        match piece.kind.as_str() {
            "file" => if let Some(q) = self.saved.projects.iter_mut().find(|q| q.id == piece.pid) { put(&mut q.tabs, |t| t.path.as_str(), &id, before.as_ref()); },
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
    /// (0.13.0) Put a piece at place `idx` of a bar of window `win` (a whole window: its own bars; else its tabs).
    fn bar_reorder(&mut self, win: u64, piece: &Piece, idx: usize, cx: &mut Context<Self>) {
        if self.wins.is_full(win) && !(piece.kind == "project" && win != MAIN) { let p = piece.clone(); self.in_ctx(win, |w| w.main_reorder(&p, idx)); cx.notify(); }
        else { self.move_to_window(piece.clone(), win, Some(idx), cx); }
    }
    /// The ids the main window shows in a bar, in order.
    pub fn main_bar_items(&self, bar: &str) -> Vec<String> {
        if bar == "project" { return self.win_projects() }
        // (the main window or a project window drawing: what windows of their own hold is left out)
        let saved = self.wins.cur.is_none() || self.wins.is_full(self.wins.cur_id());
        self.bar_items_for(self.saved.active_id.as_deref(), bar, saved)
    }
    /// The ids a bar of a whole window shows for its project `pid` (`out`: leaving out what windows of their own hold).
    fn bar_items_for(&self, pid: Option<&str>, bar: &str, out_held: bool) -> Vec<String> {
        let out = |k: &str, id: &str| !out_held || self.wins.holder(k, id).is_none();
        let Some(p) = pid.and_then(|pid| self.saved.projects.iter().find(|p| p.id == pid)) else { return vec![] };
        match bar {
            "file" => p.tabs.iter().map(|t| t.path.clone()).filter(|x| out("file", x)).collect(),
            "session" => p.sessions.iter().map(|s| s.id.clone()).filter(|x| out("session", x)).collect(),
            "db" => self.db.tabs.iter().filter(|t| t.project == p.id).map(|t| t.id.clone()).filter(|x| out("db", x)).collect(),
            "web" => self.web.tabs.iter().filter(|t| t.project == p.id).map(|t| t.id.clone()).filter(|x| out("web", x)).collect(),
            "term" => self.terms.iter().filter(|t| t.proj == p.id).map(|t| t.id.clone()).filter(|x| out("term", x)).collect(),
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
        if let Some(main) = self.wins.handle_of(MAIN) {
            // (the middle of the display the main window is on, in the desktop's points: GPUI's display bounds are the
            // display's own, which put it on the main display)
            let here = mac::win_frame(self.wins.main_ns).and_then(|f| screen_of(f.center())).map(|s| s.visible);
            let disp = here.or_else(|| if main == window.window_handle() { window.display(cx) } else { None }.or_else(|| cx.primary_display()).map(|d| d.visible_bounds()));
            if let Some(b) = disp { let s = gpui_kit::size(gpui_kit::px(1440.).min(b.size.width), gpui_kit::px(900.).min(b.size.height));
                let at = gpui_kit::point(b.origin.x + (b.size.width - s.width) / 2., b.origin.y + (b.size.height - s.height) / 2.);
                if main == window.window_handle() { window.resize(s); mac::move_to(self.wins.main_ns, f32::from(at.x) as f64, f32::from(at.y) as f64); } }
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
        let ns = if id == MAIN { self.wins.main_ns } else { self.wins.get(id).map(|w| w.ns).unwrap_or(0) };
        mac::miniaturize(ns, false);
        cx.defer(move |cx| { let _ = h.update(cx, |_, window, _| window.activate_window()); });
        self.set_in_use(id);
    }

    // ------------------------------------------------------------------------------------------------ the windows

    /// Open window `id` (its entry is in the list): at its place, beside the others, never a native tab.
    fn win_open(&mut self, id: u64, cx: &mut Context<Self>) { self.win_open_as(id, false, cx) }
    fn win_open_as(&mut self, id: u64, restoring: bool, cx: &mut Context<Self>) {
        let Some(w) = self.wins.get(id) else { return };
        let (at, size, place) = (w.at, w.size, w.place.clone());
        // a panel with its side list (Databases, Web, Docker, Agents) keeps room for both
        let wide = w.full || w.pieces.iter().any(|p| p.kind == "view" && ["database", "web", "docker", "agents"].contains(&p.id.as_str()));
        let min = if wide { gpui_kit::size(gpui_kit::px(720.), gpui_kit::px(420.)) } else { gpui_kit::size(gpui_kit::px(380.), gpui_kit::px(260.)) };
        // on its saved display when that display is there (else the main display, inside what it shows); made during a
        // drag: on the pointer's display, exactly where the pointer has it
        let pointer = self.wins.drag.as_ref().map(|d| d.at).filter(|_| !restoring);
        let (bounds, display, full) = self.place_bounds(place.as_ref(), at, size, pointer, cx);
        // (0.13.0) asked for from a window in full screen (a tab torn off, Move Tab to New Window): it opens over that
        // window in its Space, as Chrome's torn-off tab does, never in a full-screen Space of its own
        if cfg!(test) { OPENED.with(|o| o.borrow_mut().push((id, bounds, display.map(u64::from)))); }
        let from = self.wins.drag.as_ref().map(|d| d.src).unwrap_or(self.wins.in_use);
        let over = !restoring && self.win_full(from);
        let dragging = pointer.is_some();
        if over { if let Some(w) = self.wins.get_mut(id) { w.over_full = true; } }
        let opts = gpui_kit::WindowOptions {
            window_bounds: Some(gpui_kit::WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui_kit::TitlebarOptions { title: None, appears_transparent: true, traffic_light_position: Some(gpui_kit::point(gpui_kit::px(14.), gpui_kit::px(14.))) }),
            window_min_size: Some(min),
            display_id: display,
            focus: false,
            // (shown only once it is told to stay over the full-screen window: shown first, macOS would give it a Space)
            show: !over,
            ..Default::default()
        };
        let weak = cx.weak_entity();
        let task = gpui_kit::open_window(opts, cx, move |window, cx| {
            let ns = mac::ns_window(window); mac::no_tabbing(ns);
            if over { mac::over_full(ns, dragging); mac::order_front(ns); }
            // the red button closes the window and its tabs, as closing them would (an unsaved file asks first)
            { let weak = weak.clone(); window.on_window_should_close(cx, move |window, cx| { weak.update(cx, |w, cx| w.win_should_close(id, window, cx)).unwrap_or(true) }); }
            if let Some(ws) = weak.upgrade() { ws.update(cx, |w, cx| {
                if let Some(x) = w.wins.get_mut(id) { x.handle = Some(window.window_handle()); x.ns = ns; }
                cx.observe_window_activation(window, move |w: &mut Workspace, window, cx| w.win_activation(id, window.is_window_active(), cx)).detach();
                cx.observe_window_bounds(window, move |w: &mut Workspace, window, cx| w.win_moved(id, window, cx)).detach();
            }); }
            cx.new(|_| PanelWin { ws: weak.clone(), id })
        });
        let weak2 = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            match task.await {
                Ok((h, _)) => { let _ = weak2.update(cx, |w, cx| { if w.wins.get(id).is_none() { let _ = h.update(cx, |_, window, _| window.remove_window()); return } if let Some(x) = w.wins.get_mut(id) { x.handle = Some(h); }
                    if full { let _ = h.update(cx, |_, window, _| window.toggle_fullscreen()); }
                    // opened by a command or at start (not by a drag still going on): in front, as a new window is
                    if w.wins.drag.is_none() && w.wins.restore.is_none() && !restoring { w.set_in_use(id); let _ = h.update(cx, |_, window, _| window.activate_window()); }
                    cx.notify(); }); }
                Err(e) => { let _ = weak2.update(cx, |w, cx| { w.wins.list.retain(|x| x.id != id); w.flash(&format!("Could not open a window: {e}"), cx); }); }
            }
        }).detach();
    }
    /// Where a window opens: its saved place on its display, or `at` (a point of the screen) on the display there.
    fn place_bounds(&self, place: Option<&WinPlace>, at: Point<Pixels>, size: gpui_kit::Size<Pixels>, pointer: Option<Point<Pixels>>, cx: &App) -> (Bounds<Pixels>, Option<gpui_kit::DisplayId>, bool) {
        let displays = cx.displays();
        if let Some(pl) = place {
            let d = displays.iter().find(|d| d.uuid().ok().map(|u| u.to_string()) == Some(pl.display.clone())).cloned().or_else(|| cx.primary_display());
            if let Some(d) = d {
                let vb = d.visible_bounds(); let db = d.bounds();
                let rp = gpui_kit::px;
                let s = gpui_kit::size(rp(pl.w).min(vb.size.width), rp(pl.h).min(vb.size.height));
                // inside what the display shows (a display that is gone: on the main one, kept inside it)
                let mut o = gpui_kit::point(db.origin.x + rp(pl.x), db.origin.y + rp(pl.y));
                o.x = o.x.max(vb.origin.x).min(vb.origin.x + vb.size.width - s.width);
                o.y = o.y.max(vb.origin.y).min(vb.origin.y + vb.size.height - s.height);
                return (Bounds { origin: gpui_kit::point(o.x - db.origin.x, o.y - db.origin.y), size: s }, Some(d.id()), pl.full)
            }
        }
        // a point of the desktop: on the display that has it (the desktop's displays, never GPUI's, which all start at 0,0)
        if let Some((b, d)) = open_place(at, size, pointer) { return (b, Some(d), false) }
        if let Some(d) = displays.iter().find(|d| d.bounds().contains(&at)).cloned().or_else(|| cx.primary_display()) {
            let db = d.bounds();
            return (Bounds { origin: gpui_kit::point(at.x - db.origin.x, at.y - db.origin.y), size }, Some(d.id()), false)
        }
        (Bounds { origin: at, size }, None, false)
    }
    /// Close a window of its own (its tabs stay where they live, unless they were closed first).
    pub fn win_remove(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.wins.cur_id() == id { self.ctx_leave(false); }
        let Some(i) = self.wins.idx(id) else { return };
        let w = self.wins.list.remove(i);
        // (0.13.0) the windows torn out of it belong to the main window now
        for x in self.wins.list.iter_mut() { if x.owner == id { x.owner = MAIN; } }
        // its web pages go back into the main window first (a page must always be in a window)
        self.web_rehome(id, w.ns);
        self.wins.active.remove(&id);
        if self.wins.in_use == id { self.wins.in_use = MAIN; }
        if self.wins.layer == id { self.wins.layer = MAIN; }
        FAKE_AT.with(|f| { f.borrow_mut().remove(&id); });
        GEO.with(|g| g.borrow_mut().retain(|(wi, _), _| *wi != id));
        if let Some(h) = w.handle { if !self.wins.closing.remove(&id) { cx.defer(move |cx| { let _ = h.update(cx, |_, window, _| window.remove_window()); }); } }
        self.wins_changed(cx);
    }
    /// The red button of a window of its own: its tabs close as closing them would (an unsaved file is saved, a file
    /// with an open question or a console with changes not committed stays and says why). True: the window closes.
    pub fn win_should_close_pub(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> bool { self.win_should_close(id, window, cx) }
    fn win_should_close(&mut self, id: u64, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.ctx_leave(false);
        let pieces = self.wins.get(id).map(|w| w.pieces.clone()).unwrap_or_default();
        for p in &pieces { self.piece_close(p, cx); }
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
            "term" => self.close_term(&p.id, cx),
            // (0.13.0) a project tab of a project window: its files close as their tabs would (saved; one with an open
            // question stays and says why), then the project
            "project" => {
                let tabs: Vec<String> = self.saved.projects.iter().find(|q| q.id == p.id).map(|q| q.tabs.iter().map(|t| t.path.clone()).collect()).unwrap_or_default();
                let was = self.saved.active_id.clone();
                self.saved.active_id = Some(p.id.clone());
                for t in tabs { self.close_tab(&t, cx); }
                let left = self.saved.projects.iter().find(|q| q.id == p.id).map(|q| q.tabs.len()).unwrap_or(0);
                self.saved.active_id = was;
                if left == 0 { self.close_project_pub(&p.id); } else { let n = self.piece_title(p); self.flash(&format!("{n} stays open: a file there needs you"), cx); }
            }
            _ => { if let Some(h) = self.wins.holder(&p.kind, &p.id) { if let Some(w) = self.wins.get_mut(h) { w.pieces.retain(|x| x != p); } } }
        }
        // a closed tab leaves its window (the window closes when it was the last)
        if p.kind != "view" && !self.piece_alive(p) { self.piece_take(p, None, cx); }
        else if p.kind == "view" { if let Some(h) = self.wins.list.iter().find(|w| w.pieces.is_empty()).map(|w| w.id) { self.win_remove(h, cx); } }
        self.wins_changed(cx);
    }
    /// A Tern window came to the front or went to the back: Tern is "in front" while any of its windows is.
    pub fn win_activation(&mut self, id: u64, on: bool, cx: &mut Context<Self>) {
        let before = !self.wins.active.is_empty();
        if on { self.wins.active.insert(id); self.set_in_use(id); } else { self.wins.active.remove(&id); }
        self.wins_full_check();
        // the windows minimized with the main window come back with it (one minimized by itself stays)
        if on && id == MAIN { for wid in std::mem::take(&mut self.wins.min_with_main) { if let Some(w) = self.wins.get(wid) { mac::miniaturize(w.ns, false); } } }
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
        let place = win_place(window, cx);
        // (its top left on the desktop: GPUI's bounds are relative to the window's own display)
        let ns = self.ns_of(id);
        if let Some(w) = self.wins.get_mut(id) { w.place = Some(place); if let Some(f) = mac::win_frame(ns) { w.at = f.origin; } w.size = window.bounds().size; }
        self.wins_full_check();
        self.wins_changed(cx);
    }
    /// The macOS window of a Tern window.
    pub fn ns_of(&self, id: u64) -> usize { if id == MAIN { self.wins.main_ns } else { self.wins.get(id).map(|w| w.ns).unwrap_or(0) } }
    /// A Tern window is in full screen (its own Space).
    pub fn win_full(&self, id: u64) -> bool { FAKE_FULL.with(|f| f.borrow().contains(&id)) || mac::is_full(self.ns_of(id)) }
    /// Windows opened over a full-screen window become ordinary windows again once no Tern window is in full screen
    /// (they can go full screen themselves then).
    pub fn wins_full_check(&mut self) {
        if !self.wins.list.iter().any(|w| w.over_full) || self.wins.drag.is_some() { return }
        let any_full = std::iter::once(MAIN).chain(self.wins.list.iter().filter(|w| !w.over_full).map(|w| w.id)).any(|id| self.win_full(id));
        if any_full { return }
        for w in self.wins.list.iter_mut().filter(|w| w.over_full) { w.over_full = false; mac::normal(w.ns); }
    }
    /// The main window moved or changed size: its place is kept (it was not before 0.12.0).
    pub fn main_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = win_place(window, cx);
        if self.saved.main_window.as_ref() != Some(&place) { self.saved.main_window = Some(place); self.persist(); }
    }
    /// The windows changed: what they hold and where is saved.
    pub fn wins_changed(&mut self, _cx: &mut Context<Self>) {
        let owner_of = |o: u64| if o == MAIN { String::new() } else { self.wins.get(o).and_then(|x| x.pieces.first()).map(|p| p.id.clone()).unwrap_or_default() };
        // (project windows first: a window of its own finds the project window it belongs to when they come back)
        let mut list: Vec<&Win> = self.wins.list.iter().filter(|w| !w.pieces.is_empty()).collect(); list.sort_by_key(|w| !w.full);
        let now: Vec<SavedWin> = list.into_iter().map(|w| SavedWin { pieces: w.pieces.clone(), active: w.active, place: w.place.clone(), full: w.full, owner: if w.full { String::new() } else { owner_of(w.owner) } }).collect();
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
            let ctx = if full { Ctx { full: true, active_id: Some(pieces[active].id.clone()), show_claude: self.show_claude, ..Ctx::default() } } else { Ctx::default() };
            if full && self.saved.active_id.as_ref().is_some_and(|a| pieces.iter().any(|p| &p.id == a)) { self.saved.active_id = self.saved.projects.iter().map(|p| p.id.clone()).find(|x| !pieces.iter().any(|p| &p.id == x) && self.wins.holder("project", x).is_none()); self.refresh_project(); }
            let owner = if sw.owner.is_empty() { MAIN } else { self.wins.project_win(&sw.owner) };
            self.wins.list.push(Win { id, handle: None, active, pieces, ctx, at: gpui_kit::point(rp(160.), rp(120.)), size, place: sw.place, ns: 0, title, over_full: false, full, owner, ever: full });
            self.win_open_as(id, true, cx);
        }
        if self.wins.pending.is_empty() { self.wins.pending_until = None; }
        self.wins_changed(cx);
    }
    /// Drop pieces that are gone (a closed session, a closed tab…); a window left with none closes.
    fn wins_prune(&mut self, cx: &mut Context<Self>) {
        if self.wins.cur.is_some() { return }
        let mut gone = vec![];
        for w in &self.wins.list { for p in &w.pieces { if !self.piece_alive(p) { gone.push((w.id, p.clone())); } } }
        if gone.is_empty() && !self.wins.list.iter().any(|w| w.full && w.ever && w.pieces.is_empty() && self.wins.keep != Some(w.id) && self.wins.spare != Some(w.id)) { return }
        for (wid, p) in gone { if let Some(w) = self.wins.get_mut(wid) { w.pieces.retain(|x| *x != p); if w.active >= w.pieces.len() { w.active = w.pieces.len().saturating_sub(1); } } }
        let empty: Vec<u64> = self.wins.list.iter().filter(|w| w.pieces.is_empty() && self.wins.keep != Some(w.id) && self.wins.spare != Some(w.id) && (!w.full || w.ever)).map(|w| w.id).collect();
        for id in empty { self.win_remove(id, cx); }
        self.wins_changed(cx);
    }
    /// Before the main window draws: its context is in, gone pieces are dropped, and a panel or tab that lives in a
    /// window of its own is never shown here: asked for here (a click on its rail button, Claude showing a table…),
    /// that window comes to the front with it.
    pub fn wins_main_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ctx_leave(false);
        if self.wins.main.is_none() { self.wins.main = Some(window.window_handle()); self.wins.main_ns = mac::ns_window(window); }
        if self.wins.restore.is_some() { let weak = cx.weak_entity(); cx.defer(move |cx| { let _ = weak.update(cx, |w, cx| w.wins_restore(cx)); }); }
        // saved windows waiting for their tabs: the database consoles of a waiting window's project are made now (they
        // are otherwise made when Databases is first shown)
        if !self.wins.pending.is_empty() {
            let pid = self.saved.active_id.clone();
            if self.wins.pending.iter().any(|w| w.pieces.iter().any(|p| p.kind == "db" && Some(&p.pid) == pid.as_ref())) { self.db_restore(window, cx); }
            let weak = cx.weak_entity(); cx.defer(move |cx| { let _ = weak.update(cx, |w, cx| w.wins_pending(cx)); });
            // (one look again every half second while they wait, never more)
            if !self.wins.pending_tick && self.wins.pending_until.is_some_and(|t| std::time::Instant::now() < t) { self.wins.pending_tick = true; let weak = cx.weak_entity(); cx.spawn(async move |_, cx| { cx.background_executor().timer(std::time::Duration::from_millis(500)).await; let _ = weak.update(cx, |w, cx| { w.wins.pending_tick = false; cx.notify(); }); }).detach(); }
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
        let old = if win == MAIN { &mut self.wins.main_title } else { match self.wins.get_mut(win) { Some(w) => &mut w.title, None => return } };
        if *old != name { *old = name.clone(); window.set_window_title(&name); }
    }
    /// A window of its own: its tab bar at the top (beside the traffic lights), the tab's view, a slim status line.
    pub fn win_view(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        if self.wins.get(id).is_none() { return div().size_full().bg(t.bg).into_any_element() }
        // (0.13.0) a project window: the whole workspace, with its own projects
        if self.wins.get(id).is_some_and(|w| w.full) {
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
        if self.wins.get(id).is_some_and(|w| w.title != title) { window.set_window_title(&title); if let Some(w) = self.wins.get_mut(id) { w.title = title; } }
        let body = self.piece_view(&piece, t, window, cx);
        let layer = self.wins.layer == id;
        let layers = if layer { self.layers(t, window, cx) } else { vec![] };
        let toast = if layer { self.toast.clone() } else { None };
        let root = div().size_full().relative().flex().flex_col().bg(t.bg).text_color(t.tx).font_family(SANS).text_size(px(14.))
            .child(self.win_events(id, cx))
            .child(self.win_bar(id, &pieces, active, t, cx))
            .child(div().flex_1().min_h_0().flex().px(px(8.)).pb(px(4.)).child(body))
            .child(div().h(px(26.)).flex_none().flex().items_center().gap(px(10.)).px(px(14.)).text_size(px(12.5)).text_color(t.mu)
                .when_some(toast, |d, x| d.child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.green).child(x))))
            .children(layers);
        self.root_behavior(root, cx).into_any_element()
    }
    /// What a piece shows in its window.
    fn piece_view(&mut self, piece: &Piece, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // its page is shown (or none): every window says so each frame
        self.web_sync_win();
        let p = self.project().cloned();
        match (piece.kind.as_str(), p) {
            ("file", Some(p)) => {
                if !self.editors.docs.contains_key(&piece.id) && !self.editors.views.contains_key(&piece.id) && !self.editors.failed.contains(&piece.id) && !crate::core::remote::is_remote(&piece.id) { if self.tab_content(&piece.id, window, cx).is_err() { self.editors.failed.insert(piece.id.clone()); } }
                // a file of another machine not here yet (a window restored at start): asked for, shown when it comes
                if crate::core::remote::is_remote(&piece.id) && !self.editors.docs.contains_key(&piece.id) && !self.editors.views.contains_key(&piece.id) { let _ = self.tab_content(&piece.id, window, cx); }
                if let Some(st) = self.editors.docs.get(&piece.id).map(|d| d.state.clone()) { self.adopt_editor(&st, window, cx); }
                self.gx_frame(window, cx); self.run_frame(window, cx);
                self.editor_area(t, &p, cx)
            }
            ("session", Some(p)) => island(t).size_full().flex().flex_col().child(self.pane_pub(t, &p, Some(piece.id.clone()), 0, false, window, cx)).into_any_element(),
            ("db", _) => self.db_view(t, window, cx),
            ("web", _) => self.web_view(t, window, cx),
            ("term", _) => self.terminal_panel(t, window, cx),
            ("view", _) => {
                match piece.id.as_str() {
                    "database" => div().size_full().flex().gap(px(0.)).child(self.db_panel(t, window, cx)).child(self.resizer(t, "db", true, cx)).child(self.db_view(t, window, cx)).into_any_element(),
                    "web" => div().size_full().flex().child(self.web_panel(t, window, cx)).child(self.resizer(t, "db", true, cx)).child(self.web_view(t, window, cx)).into_any_element(),
                    "docker" => { if self.center == Center::Docker { self.dk_refresh(false); } div().size_full().flex().child(self.docker_panel(t, window, cx)).child(self.resizer(t, "db", true, cx)).child(self.docker_view(t, window, cx)).into_any_element() }
                    "agents" => div().size_full().flex().child(self.agents_panel(t, window, cx)).child(self.resizer(t, "db", true, cx)).child(self.agents_view(t, window, cx)).into_any_element(),
                    "review" => self.review_view(t, window, cx),
                    "debug" => self.debug_panel(t, window, cx).unwrap_or_else(|| div().flex_1().flex().items_center().justify_center().text_color(t.fa).child("Open a project to debug").into_any_element()),
                    _ => div().into_any_element(),
                }
            }
            _ => div().flex_1().flex().items_center().justify_center().text_color(t.fa).child("Nothing to show").into_any_element(),
        }
    }
    /// The tab bar of a window of its own: its tabs (drag them to reorder, out to another window or onto any Tern tab
    /// bar), their ✕, a right-click menu.
    fn win_bar(&mut self, id: u64, pieces: &[Piece], active: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let tt = *t;
        let hint = self.wins.hint.clone().filter(|(w, _, _)| *w == id).map(|x| x.2);
        let order: Vec<Piece> = pieces.to_vec();
        let tabs = pieces.iter().enumerate().map(|(i, p)| {
            let on = i == active; let title = self.piece_title(p);
            let key = format!("{}:{}", p.kind, p.id);
            let (p1, p2, p3, p4) = (p.clone(), p.clone(), p.clone(), p.clone());
            let order = order.clone(); let over = p.clone();
            let ic: AnyElement = match p.kind.as_str() { "session" => claude_mark(13., None).into_any_element(), "file" => crate::ui::tree::file_badge(&p.id, 16.).into_any_element(), "db" => icon("table", 12., t.mu).into_any_element(), "web" => icon("web", 12., t.mu).into_any_element(), "term" => icon("term", 12., t.mu).into_any_element(), _ => icon(view_icon(&p.id), 13., t.mu).into_any_element() };
            let dirty = p.kind == "file" && self.editors.is_dirty(&p.id, cx);
            div().id(SharedString::from(format!("wtab-{key}"))).relative().child(probe(format!("wtab-{key}"))).child(geo(id, format!("tab:{key}")))
                .flex_shrink(1.).min_w(px(80.)).max_w(px(220.)).h(px(30.)).px(px(10.)).flex().items_center().gap(px(7.)).rounded(px(9.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM)
                .when(on, |d| d.bg(t.island2).text_color(t.tx)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover)))
                .when(hint == Some(i), |d| d.border_l_2().border_color(t.clay))
                .when(hint == Some(pieces.len()) && i + 1 == pieces.len(), |d| d.border_r_2().border_color(t.clay))
                .child(ic)
                .child(div().min_w_0().flex_1().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title.clone()))
                .when(dirty, |d| d.child(div().size(px(6.)).flex_none().rounded(px(3.)).bg(t.amber)))
                .when(on, |d| { let p5 = p.clone(); d.child(div().id(SharedString::from(format!("wtabm-{key}"))).relative().child(probe(format!("wtabm-{key}"))).flex_none().rounded(px(4.)).px(px(2.)).text_color(t.fa).hover(|s| s.bg(t.bd2)).child("⋯")
                    .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((p5.clone(), e.position())); cx.notify(); }))) })
                .child(div().id(SharedString::from(format!("wtabx-{key}"))).relative().child(probe(format!("wtabx-{key}"))).flex_none().rounded(px(4.)).hover(|s| s.bg(t.bd2)).child(icon("x", 11., t.fa))
                    .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.piece_close(&p1, cx); cx.notify(); })))
                .on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.wins.get_mut(id) { if let Some(i) = x.pieces.iter().position(|q| *q == p2) { x.active = i; } } w.wins_changed(cx); cx.notify(); }))
                .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((p3.clone(), e.position)); cx.notify(); }))
                .on_drag(crate::ui::chat::TabDrag { kind: "wtab", id: key.clone(), title }, |d, grab, window, cx| ghost(d, grab, window, cx))
                .drag_over::<crate::ui::chat::TabDrag>(move |st, d: &crate::ui::chat::TabDrag, _, _| {
                    let from = order.iter().position(|x| format!("{}:{}", x.kind, x.id) == d.id); let to = order.iter().position(|x| *x == over);
                    match (d.kind, from, to) { ("wtab", Some(f), Some(t2)) if f != t2 => if f < t2 { st.border_r_2().border_color(tt.clay) } else { st.border_l_2().border_color(tt.clay) }, _ => st } })
                .on_drop(cx.listener(move |w, d: &crate::ui::chat::TabDrag, _, cx| { if d.kind != "wtab" { return } let Some((k, x)) = d.id.split_once(':') else { return }; let Some(pos) = w.wins.get(id).and_then(|win| win.pieces.iter().position(|q| *q == p4)) else { return };
                    let from = w.wins.get(id).and_then(|win| win.pieces.iter().position(|q| q.kind == k && q.id == x)); if let Some(f) = from { let piece = w.wins.get(id).unwrap().pieces[f].clone(); w.move_to_window(piece, id, Some(if f < pos { pos + 1 } else { pos }), cx); } }))
        }).collect::<Vec<_>>();
        div().h(px(BAR_H)).flex_none().flex().items_center().pl(px(BAR_X)).pr(px(10.)).pt(px(4.))
            .child(div().id("wbar").relative().child(probe(format!("wbar-{id}"))).child(geo(id, "bar:any".into())).flex_1().min_w_0().h_full().flex().items_center().gap(px(4.)).overflow_x_scroll().children(tabs)
                .child(div().flex_1().h_full()))
            .into_any_element()
    }
    /// Every Tern window listens to all its mouse and key events first: its context goes in (a window of its own),
    /// it becomes the window in use, and a tab drag is followed across windows.
    pub fn win_events(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        // (prepaint: before the bars and tabs of this frame record where they are, in their own prepaint)
        gpui_kit::canvas(move |_, _, _| { GEO.with(|g| g.borrow_mut().retain(|(w, _), _| *w != id)); }, move |_, _, window, _| {
            use gpui_kit::{DispatchPhase, KeyDownEvent, ModifiersChangedEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollEvent};
            macro_rules! listen { ($ev:ty, $use:expr, $f:expr) => {{ let weak = weak.clone(); window.on_mouse_event(move |e: &$ev, phase, window, cx| { if phase != DispatchPhase::Capture { return } let _ = weak.update(cx, |w, cx| { if $use { w.act_in(window, cx); } else { w.ctx_for(window, cx); } ($f)(w, e, window, cx) }); }); }}; }
            listen!(MouseDownEvent, true, |w: &mut Workspace, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Workspace>| { if w.wins.drag.is_some() && !cx.has_active_drag() { w.tear_forget(cx); } });
            listen!(MouseUpEvent, true, |w: &mut Workspace, e: &MouseUpEvent, window: &mut Window, cx: &mut Context<Workspace>| { if e.button == gpui_kit::MouseButton::Left { w.tear_up(e.position, window, cx); } });
            listen!(MouseMoveEvent, false, |w: &mut Workspace, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Workspace>| { if e.pressed_button == Some(gpui_kit::MouseButton::Left) { w.tear_move(e.position, window, cx); } });
            listen!(ScrollEvent, false, |_: &mut Workspace, _: &ScrollEvent, _: &mut Window, _: &mut Context<Workspace>| {});
            { let weak = weak.clone(); window.on_key_event(move |_: &KeyDownEvent, phase, window, cx| { if phase != DispatchPhase::Capture { return } let _ = weak.update(cx, |w, cx| w.act_in(window, cx)); }); }
            { let weak = weak.clone(); window.on_key_event(move |_: &ModifiersChangedEvent, phase, window, cx| { if phase != DispatchPhase::Capture { return } let _ = weak.update(cx, |w, cx| w.act_in(window, cx)); }); }
        }).absolute().size_0().into_any_element()
    }

    // ------------------------------------------------------------------------------------------------ dragging

    /// The pointer on the desktop, for an event at `pos` of this window: macOS' own pointer location (it does not move
    /// with a window that follows the pointer); in tests the window's top left plus `pos`.
    fn screen_at(&self, window: &Window, pos: Point<Pixels>, cx: &mut App) -> Point<Pixels> {
        if let Some(p) = mac::mouse() { return p }
        let id = self.wins.id_of(window.window_handle());
        self.win_origin(id, window, cx).unwrap_or_default() + pos
    }
    /// The top left of window `id` on the desktop (from its macOS window; never GPUI's bounds, which are relative to
    /// the window's own display).
    fn win_origin(&self, id: u64, window: &Window, cx: &mut App) -> Option<Point<Pixels>> {
        if let Some(p) = FAKE_AT.with(|f| f.borrow().get(&id).copied()) { return Some(p) }
        if let Some(f) = mac::win_frame(self.ns_of(id)) { return Some(f.origin) }
        let h = self.wins.handle_of(id)?;
        if id != MAIN && cfg!(test) { return self.wins.get(id).map(|w| w.at) }
        if h == window.window_handle() { return Some(window.bounds().origin) }
        cx.update_window(h, |_, w, _| w.bounds().origin).ok()
    }
    /// The tab bar under a point of the screen that can hold this piece: (window, bar, its bounds on the screen), the
    /// front window first; `skip`: the window following the pointer.
    fn bar_under(&self, s: Point<Pixels>, piece: &Piece, skip: Option<u64>, window: &Window, cx: &mut App) -> Option<(u64, String, Bounds<Pixels>)> {
        let mut order: Vec<u64> = cx.window_stack().map(|st| st.into_iter().map(|h| self.wins.id_of(h)).collect()).unwrap_or_default();
        for id in std::iter::once(MAIN).chain(self.wins.list.iter().map(|w| w.id)) { if !order.contains(&id) { order.push(id); } }
        let bars: Vec<(u64, String, Bounds<Pixels>)> = GEO.with(|g| g.borrow().iter().filter(|((_, k), _)| k.starts_with("bar:")).map(|((w, k), b)| (*w, k[4..].to_string(), *b)).collect());
        for id in order {
            if Some(id) == skip || self.wins.handle_of(id).is_none() { continue }
            let Some(o) = self.win_origin(id, window, cx) else { continue };
            for (w, bar, b) in &bars {
                if *w != id { continue }
                // (a whole window's bar takes its own kind of tab of the project it shows; its project bar any project)
                let ok = if self.wins.is_full(id) { let act = self.win_active_project(id).unwrap_or_default(); *bar == main_bar(&piece.kind) && (piece.kind == "view" || piece.kind == "project" || piece.pid == act) } else { bar == "any" };
                if !ok { continue }
                let sb = Bounds { origin: o + b.origin, size: b.size };
                if sb.contains(&s) { return Some((id, bar.clone(), sb)) }
            }
        }
        None
    }
    /// (0.13.0) The project a whole window shows (its context may be out).
    pub fn win_active_project(&self, id: u64) -> Option<String> {
        if self.wins.cur_id() == id { return self.saved.active_id.clone() }
        if id == MAIN { return self.wins.cur.as_ref().map(|e| e.main.active_id.clone()).unwrap_or_else(|| self.saved.active_id.clone()) }
        self.wins.get(id).and_then(|w| w.ctx.active_id.clone().or_else(|| w.pieces.get(w.active).map(|p| p.id.clone())))
    }
    /// Where in a bar the piece would go: before the first tab whose middle is right of the pointer.
    fn index_in_bar(&self, win: u64, bar: &str, s: Point<Pixels>, piece: &Piece, window: &Window, cx: &mut App) -> usize {
        let Some(o) = self.win_origin(win, window, cx) else { return 0 };
        let items: Vec<(String, String)> = if self.wins.is_full(win) && !(bar == "project" && win != MAIN) { self.main_bar_items_of(win, bar).into_iter().filter(|x| *x != piece.id).map(|x| (main_key(bar, &x), x)).collect() }
            else { self.wins.get(win).map(|w| w.pieces.iter().filter(|p| *p != piece).map(|p| (format!("tab:{}:{}", p.kind, p.id), p.id.clone())).collect()).unwrap_or_default() };
        GEO.with(|g| { let g = g.borrow(); items.iter().take_while(|(k, _)| g.get(&(win, k.clone())).is_some_and(|b| f32::from(o.x + b.origin.x + b.size.width / 2.) < f32::from(s.x))).count() })
    }
    /// A tab is dragged (the left button held), in any Tern window: tear it off, carry its window, or put it in a bar.
    pub fn tear_move(&mut self, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let s = self.screen_at(window, pos, cx);
        if self.wins.drag.is_none() {
            let Some(pd) = PENDING.with(|p| p.borrow_mut().take()) else { return };
            if !cx.has_active_drag() { return }
            let Some(piece) = self.pending_piece(&pd) else { return };
            let src_bar = if self.wins.is_full(pd.win) { main_bar(&piece.kind).to_string() } else { "any".into() };
            self.wins.keep = Some(pd.win);
            let mut d = Tear { piece, title: pd.title, src: pd.win, src_bar, grab: pd.grab, torn: None, joined: None, at: s, off: None };
            // (0.13.0) the only tab of a window: dragging it drags its window at once, from where it was taken (Chrome;
            // it waited for the margin, then jumped to put the tab under the pointer)
            if pd.win != MAIN && self.wins.get(pd.win).is_some_and(|w| w.pieces.len() == 1 && w.pieces[0] == d.piece) && self.saved.settings.drag_out {
                if let Some(o) = self.win_origin(pd.win, window, cx) { d.torn = Some(pd.win); d.off = Some(s - o); GHOST_OFF.with(|g| g.set(true)); }
            }
            self.wins.drag = Some(d);
        }
        let Some(mut d) = self.wins.drag.clone() else { return };
        // (a drag whose button-up never came: forgotten, never carried on by the next press)
        if !cx.has_active_drag() { self.tear_forget(cx); return }
        self.ctx_leave(false);
        d.at = s;
        if !self.saved.settings.drag_out { self.wins.drag = Some(d); return }
        let over = self.bar_under(s, &d.piece, d.torn, window, cx);
        // the window following the pointer
        if let Some(tid) = d.torn {
            self.win_follow(tid, &d, s);
            if let Some((win, bar, _)) = over {
                // over a tab bar: the tab joins it at the place shown; the window made for it is kept unseen meanwhile
                let idx = self.index_in_bar(win, &bar, s, &d.piece, window, cx);
                let home = win == d.src && bar == d.src_bar;
                self.move_to_window(d.piece.clone(), win, if home && win == MAIN { None } else { Some(idx) }, cx);
                d.torn = None; d.joined = if home { None } else { Some((win, bar.clone())) };
                self.wins.hint = if home { None } else { Some((win, main_or_any(win, &d.piece), idx)) };
                GHOST_OFF.with(|g| g.set(!home));
            }
            self.wins.drag = Some(d); cx.notify(); return
        }
        // in another window's bar already: moving along it, or out of it
        if let Some((jw, jb)) = d.joined.clone() {
            match over {
                Some((win, bar, _)) if win == jw && bar == jb => { let idx = self.index_in_bar(win, &bar, s, &d.piece, window, cx); if self.wins.hint.as_ref().map(|h| h.2) != Some(idx) { self.bar_reorder(win, &d.piece, idx, cx); self.wins.hint = Some((win, bar, idx)); cx.notify(); } self.wins.drag = Some(d); return }
                Some((win, bar, _)) => {
                    let home = win == d.src && bar == d.src_bar;
                    let idx = self.index_in_bar(win, &bar, s, &d.piece, window, cx);
                    self.move_to_window(d.piece.clone(), win, if home { None } else { Some(idx) }, cx);
                    d.joined = if home { None } else { Some((win, bar.clone())) };
                    self.wins.hint = if home { None } else { Some((win, bar, idx)) };
                    GHOST_OFF.with(|g| g.set(!home));
                    self.wins.drag = Some(d); cx.notify(); return
                }
                None => {}
            }
            // out of every bar: a window of its own again
            if !self.near_bar(jw, &jb, s, window, cx) { self.tear_off(&mut d, s, cx); }
            self.wins.drag = Some(d); cx.notify(); return
        }
        // in its own bar (GPUI's drag reorders there): out of it beyond the margin, it tears off
        if self.near_bar(d.src, &d.src_bar, s, window, cx) { self.wins.drag = Some(d); return }
        if let Some((win, bar, _)) = over {
            let idx = self.index_in_bar(win, &bar, s, &d.piece, window, cx);
            self.move_to_window(d.piece.clone(), win, Some(idx), cx);
            d.joined = Some((win, bar.clone())); self.wins.hint = Some((win, bar, idx)); GHOST_OFF.with(|g| g.set(true));
        } else { self.tear_off(&mut d, s, cx); }
        self.wins.drag = Some(d); cx.notify();
    }
    /// The window following the pointer goes where the pointer has it (its tab under the pointer where it was taken),
    /// kept where macOS lets a person put a window (below the menu bar; near an edge it stops, never jumps).
    fn win_follow(&mut self, tid: u64, d: &Tear, s: Point<Pixels>) {
        let off = d.off.unwrap_or_else(|| self.tab_off(tid, &d.piece) + d.grab);
        let size = self.wins.get(tid).map(|w| w.size).unwrap_or_default();
        self.win_place_at(tid, keep_on_screen(s - off, size, s));
    }
    /// Where a piece's tab is in window `id` (from the window's top left): as drawn last, else where its bar puts it.
    fn tab_off(&self, id: u64, p: &Piece) -> Point<Pixels> {
        GEO.with(|g| g.borrow().get(&(id, format!("tab:{}:{}", p.kind, p.id))).map(|b| b.origin)).unwrap_or_else(|| gpui_kit::point(px(BAR_X), px(BAR_Y + 1.)))
    }
    /// Forget a drag that ended without its button-up (its emptied window goes).
    fn tear_forget(&mut self, cx: &mut Context<Self>) {
        self.wins.drag = None; self.wins.hint = None; GHOST_OFF.with(|g| g.set(false)); PENDING.with(|p| p.borrow_mut().take());
        self.drag_windows_done(cx);
    }
    /// The drag is over: the windows kept for it go if they are empty; a window over a full-screen one is no longer above
    /// every other.
    fn drag_windows_done(&mut self, cx: &mut Context<Self>) {
        for k in [self.wins.keep.take(), self.wins.spare.take()].into_iter().flatten() { if self.wins.get(k).is_some_and(|w| w.pieces.is_empty()) { self.win_remove(k, cx); } }
        for w in self.wins.list.iter().filter(|w| w.over_full) { mac::level(w.ns, false); }
    }
    /// Within a window's bar, give or take the margin.
    fn near_bar(&self, win: u64, bar: &str, s: Point<Pixels>, window: &Window, cx: &mut App) -> bool {
        let Some(b) = GEO.with(|g| g.borrow().get(&(win, format!("bar:{bar}"))).copied()) else { return false };
        let Some(o) = self.win_origin(win, window, cx) else { return false };
        let m = px(MARGIN);
        let r = Bounds { origin: gpui_kit::point(o.x + b.origin.x - m, o.y + b.origin.y - m), size: gpui_kit::size(b.size.width + m * 2., b.size.height + m * 2.) };
        r.contains(&s)
    }
    /// The tab leaves every bar: it becomes a window that follows the pointer (a window that holds only this tab
    /// follows the pointer itself; a window made earlier in this drag is used again, never a new one each time).
    fn tear_off(&mut self, d: &mut Tear, s: Point<Pixels>, cx: &mut Context<Self>) {
        // (the window made now opens on the display the pointer is on now)
        d.at = s; if let Some(x) = self.wins.drag.as_mut() { x.at = s; }
        let holder = self.wins.holder(&d.piece.kind, &d.piece.id);
        let alone = holder.is_some_and(|h| self.wins.get(h).is_some_and(|w| w.pieces.len() == 1));
        // (the window the drag began in, or one made during it, unseen and empty now)
        let reuse = [self.wins.spare, self.wins.keep].into_iter().flatten().find(|k| *k != MAIN && self.wins.get(*k).is_some_and(|w| w.pieces.is_empty()));
        let tid = if let (true, Some(h)) = (alone, holder) { h }
            else if let Some(k) = reuse { self.move_to_window(d.piece.clone(), k, None, cx); k }
            else {
                let at = s - (gpui_kit::point(px(BAR_X), px(BAR_Y + 1.)) + d.grab);
                let id = self.move_to_new_window(d.piece.clone(), Some(at), cx);
                self.wins.spare = Some(id);
                id
            };
        d.torn = Some(tid); d.joined = None; self.wins.hint = None;
        // (its tab under the pointer, where the tab was taken: fixed for the rest of the drag, so it never shifts)
        d.off = Some(self.tab_off(tid, &d.piece) + d.grab);
        self.win_follow(tid, d, s);
        if let Some(ns) = self.wins.get(tid).map(|w| w.ns) { mac::show(ns); }
        GHOST_OFF.with(|g| g.set(true));
    }
    /// Move a window of its own (its top left at `at` on the desktop) while it follows the pointer.
    fn win_place_at(&mut self, id: u64, at: Point<Pixels>) {
        let Some(w) = self.wins.get_mut(id) else { return };
        w.at = at;
        if cfg!(test) { FAKE_AT.with(|f| { f.borrow_mut().insert(id, at); }); }
        mac::move_to(w.ns, f32::from(at.x) as f64, f32::from(at.y) as f64);
    }
    /// The left button is let go: a tab torn off stays a window there (in front); one put in a bar stays there.
    pub fn tear_up(&mut self, pos: Point<Pixels>, _window: &mut Window, cx: &mut Context<Self>) {
        // a drag GPUI began but that never moved again: still a press on its tab (a click, below)
        if let Some(pd) = PENDING.with(|p| p.borrow_mut().take()) { if self.wins.drag.is_none() && cx.has_active_drag() { if let Some(piece) = self.pending_piece(&pd) { let src_bar = if self.wins.is_full(pd.win) { main_bar(&piece.kind).to_string() } else { "any".into() }; self.wins.drag = Some(Tear { piece, title: pd.title, src: pd.win, src_bar, grab: pd.grab, torn: None, joined: None, at: pos, off: None }); } } }
        // (what a drag does is never an event of the window it is in: its context is not in)
        if self.wins.drag.is_some() || self.wins.keep.is_some() || self.wins.spare.is_some() { self.ctx_leave(false); }
        // the windows the drag began in or made go now if the drag emptied them
        self.drag_windows_done(cx);
        let Some(d) = self.wins.drag.take() else { return };
        self.wins.hint = None; GHOST_OFF.with(|g| g.set(false));
        // a drag that never left its bar and ends on its own tab is a click on it (GPUI starts a drag after 2 points of
        // movement, so a slightly shaky click must still act: a rail button always opens its panel)
        if d.torn.is_none() && d.joined.is_none() {
            let key = if d.src == MAIN { main_key(main_bar(&d.piece.kind), &d.piece.id) } else { format!("tab:{}:{}", d.piece.kind, d.piece.id) };
            if GEO.with(|g| g.borrow().get(&(d.src, key)).is_some_and(|b| b.contains(&pos))) { self.tab_click(&d.piece, d.src, cx); }
        }
        if let Some(t) = d.torn { self.win_front(t, cx); }
        else if let Some((w, _)) = d.joined { if !self.wins.is_full(w) || (d.piece.kind == "project" && w != MAIN) { if let Some(x) = self.wins.get_mut(w) { if let Some(i) = x.pieces.iter().position(|p| *p == d.piece) { x.active = i; } if x.full { x.ctx.active_id = Some(d.piece.id.clone()); } } } else { let p = d.piece.clone(); self.in_ctx(w, |ws| ws.piece_show_in_main(&p, cx)); } self.win_front(w, cx); }
        self.wins_changed(cx);
        cx.notify();
    }
    /// A click on a tab or a rail button (also one that moved a little and became a drag).
    fn tab_click(&mut self, p: &Piece, win: u64, cx: &mut Context<Self>) {
        if !self.wins.is_full(win) || (p.kind == "project" && win != MAIN) { if let Some(w) = self.wins.get_mut(win) { if let Some(i) = w.pieces.iter().position(|x| x == p) { w.active = i; } if w.full { w.ctx.active_id = Some(p.id.clone()); } } self.wins_changed(cx); cx.notify(); return }
        if win != MAIN { let p = p.clone(); self.in_ctx(win, |w| w.tab_click(&p, MAIN, cx)); return }
        if p.kind != "view" { self.piece_show_in_main(p, cx); cx.notify(); return }
        // the rail buttons' own clicks: each opens its panel, a second click hides it
        match p.id.as_str() {
            "debug" => { self.dbg.shown = !self.dbg.shown; if self.dbg.shown { self.debug_load_configs(cx); } }
            "agents" => { if self.center == Center::Agents { self.center = Center::Editor; } else { self.open_agents(cx); } }
            v => if let Some(c) = center_of(v) { self.center = if self.center == c { Center::Editor } else { c }; if self.center == Center::Docker { self.dk_refresh(true); } },
        }
        cx.notify();
    }
    /// The piece a GPUI drag carries.
    fn pending_piece(&self, pd: &Pending) -> Option<Piece> {
        let (kind, id) = match pd.kind { "file" | "session" | "db" | "web" | "term" | "project" => (pd.kind.to_string(), pd.id.clone()), "view" => ("view".into(), pd.id.clone()), "wtab" => { let (k, x) = pd.id.split_once(':')?; (k.to_string(), x.to_string()) } _ => return None };
        if !self.wins.is_full(pd.win) || pd.kind == "wtab" { return self.wins.get(pd.win).and_then(|w| w.pieces.iter().find(|p| p.kind == kind && p.id == id).cloned()) }
        if kind == "project" { return Some(Piece { kind, id: id.clone(), pid: id }) }
        let pid = if kind == "view" { String::new() } else { self.piece_pid(&kind, &id) };
        Some(Piece { kind, id, pid })
    }

    /// A rail button of a panel (Review, Agents, Docker, Web, Databases, Debug) is that panel's tab: dragged out of the
    /// rail it becomes a window of its own; a right-click offers the same.
    pub fn rail_piece(&self, el: gpui_kit::Stateful<gpui_kit::Div>, view: &'static str, cx: &mut Context<Self>) -> gpui_kit::Stateful<gpui_kit::Div> {
        // (a panel follows the project the main window shows: it carries none)
        let pid = String::new();
        let out = self.wins.view_out(view).is_some();
        el.child(geo(MAIN, main_key("view", view)))
            // in a window of its own: a small mark (a tap brings that window to the front)
            .when(out, |d| d.child(div().absolute().bottom(px(3.)).left(px(15.)).w(px(6.)).h(px(2.)).rounded(px(1.)).bg(self.theme().blue)))
            .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((Piece { kind: "view".into(), id: view.into(), pid: pid.clone() }, e.position)); cx.notify(); }))
            .on_drag(crate::ui::chat::TabDrag { kind: "view", id: view.into(), title: view_title(view).into() }, |d, grab, window, cx| ghost(d, grab, window, cx))
    }

    // ------------------------------------------------------------------------------------------------ menus

    /// (0.13.0) Where a project opens, asked as PhpStorm does when the window already shows one: This Window (a project
    /// tab here), New Window (a project window of its own), Cancel; "Remember my choice" (Settings → General → "Open
    /// projects in" changes it back).
    pub fn where_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (root, remember) = self.wins.where_ask.clone()?;
        let name = crate::ui::shell::folder_name(&root);
        let btn = |id: &'static str, label: &'static str, main: bool| div().id(id).relative().child(probe(id)).cursor_pointer().h(px(32.)).px(px(14.)).flex().items_center().rounded(px(8.)).text_size(px(13.5)).font_weight(FontWeight::MEDIUM)
            .when(main, |d| d.bg(t.clay).text_color(t.on_clay)).when(!main, |d| d.bg(t.island2).text_color(t.tx).border_1().border_color(t.bd2)).child(label);
        let pick = move |new: bool| move |w: &mut Workspace, _: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut Context<Workspace>| { let Some((root, rem)) = w.wins.where_ask.take() else { return }; if rem { w.saved.settings.open_in = if new { "new".into() } else { "this".into() }; } w.open_project_in(&root, new, cx); };
        Some(div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(gpui_kit::rgba(0x00000066))
            .child(div().w(px(420.)).max_w_full().p(px(18.)).flex().flex_col().gap(px(12.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Open “{name}”")))
                .child(div().text_size(px(13.)).text_color(t.mu).child("Where should it open?"))
                .child(div().id("where-remember").relative().child(probe("where-remember")).cursor_pointer().flex().items_center().gap(px(8.)).text_size(px(13.)).text_color(t.mu)
                    .child(div().size(px(16.)).rounded(px(4.)).border_1().border_color(t.bd2).flex().items_center().justify_center().when(remember, |d| d.bg(t.clay).child(icon("check", 11., t.on_clay))))
                    .child("Remember my choice")
                    .on_click(cx.listener(|w, _, _, cx| { if let Some(x) = w.wins.where_ask.as_mut() { x.1 = !x.1; } cx.notify(); })))
                .child(div().flex().flex_wrap().justify_end().gap(px(8.))
                    .child(btn("where-cancel", "Cancel", false).on_click(cx.listener(|w, _, _, cx| { w.wins.where_ask = None; cx.notify(); })))
                    .child(btn("where-new", "New Window", false).on_click(cx.listener(pick(true))))
                    .child(btn("where-this", "This Window", true).on_click(cx.listener(pick(false))))))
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
        Some(div().absolute().occlude().left(menu_x(at.x, 224., vw.width)).top(at.y.min(vw.height - px(110.)).max(px(4.))).w(px(224.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(!alone, |d| d.child(item("tm-new-window", if piece.kind == "view" { "Move to New Window" } else { "Move Tab to New Window" }).on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.move_to_new_window(p1.clone(), None, cx); cx.notify(); }))))
            .when(holder.is_some(), |d| d.child(item("tm-main-window", "Move to Main Window").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.move_to_window(p2.clone(), MAIN, None, cx); if let Some(m) = w.wins.main { cx.defer(move |cx| { let _ = m.update(cx, |_, window, _| window.activate_window()); }); } }))))
            .when(piece.kind != "view", |d| d.child(div().h(px(1.)).my(px(4.)).bg(t.bd)).child(item("tm-close", "Close Tab").on_click(cx.listener(move |w, _, _, cx| { w.wins.tab_menu = None; w.piece_close(&p3, cx); cx.notify(); }))))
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
                if wid != MAIN && self.wins.is_full(wid) { let Some(p) = self.saved.active_id.clone() else { self.flash("No project to move", cx); return true }; self.ctx_leave(false); self.move_to_window(Piece { kind: "project".into(), id: p.clone(), pid: p }, MAIN, None, cx); self.win_front(MAIN, cx); cx.notify(); return true }
                let Some(p) = (if wid == MAIN { None } else { self.piece_in_use(window, cx) }) else { self.flash("Already in the main window", cx); return true };
                self.ctx_leave(false);
                self.move_to_window(p, MAIN, None, cx);
                if let Some(m) = self.wins.main { cx.defer(move |cx| { let _ = m.update(cx, |_, window, _| window.activate_window()); }); }
            }
            "Tern.MergeAllWindows" => { if self.wins.list.is_empty() { self.flash("There is only the main window", cx); } else { self.merge_all_windows(cx); if let Some(m) = self.wins.main { cx.defer(move |cx| { let _ = m.update(cx, |_, window, _| window.activate_window()); }); } } }
            "Tern.ResetLayout" => {
                if self.wins.id_of(window.window_handle()) == MAIN { self.reset_layout(window, cx); }
                else if let Some(m) = self.wins.main { let weak = cx.weak_entity(); cx.defer(move |cx| { let _ = m.update(cx, |_, window, cx| { let _ = weak.update(cx, |w, cx| w.reset_layout(window, cx)); window.activate_window(); }); }); }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
    /// Minimize (⌘M): the window in use; from the main window, the windows of their own go with it (they belong to it).
    pub fn wins_minimize(&mut self, window: &mut Window) {
        if self.wins.id_of(window.window_handle()) == MAIN { self.wins.min_with_main = self.wins.list.iter().map(|w| w.id).collect(); for w in &self.wins.list { mac::miniaturize(w.ns, true); } }
        window.minimize_window();
    }
    /// Tern comes to the front from the Dock: the main window, with its windows.
    pub fn wins_reopen(&self) { mac::order_front(self.wins.main_ns); for w in &self.wins.list { mac::order_front(w.ns); } }
}

fn main_or_any(win: u64, p: &Piece) -> String { if win == MAIN { main_bar(&p.kind).to_string() } else { "any".into() } }
/// The key a main-window tab records its place under.
pub fn main_key(bar: &str, id: &str) -> String { format!("tab:{bar}:{id}") }

/// A window's place now: its display (by its lasting id), its bounds on it, full screen or not.
pub fn win_place(window: &Window, cx: &App) -> WinPlace {
    let b = window.bounds();
    let d = window.display(cx);
    let (uuid, o) = d.map(|d| (d.uuid().ok().map(|u| u.to_string()).unwrap_or_default(), d.bounds().origin)).unwrap_or_default();
    let (full, max) = match window.window_bounds() { gpui_kit::WindowBounds::Fullscreen(_) => (true, false), gpui_kit::WindowBounds::Maximized(_) => (false, true), _ => (false, false) };
    let r = match window.window_bounds() { gpui_kit::WindowBounds::Windowed(r) | gpui_kit::WindowBounds::Maximized(r) | gpui_kit::WindowBounds::Fullscreen(r) => r };
    let r = if full || max { r } else { b };
    WinPlace { display: uuid, x: f32::from(r.origin.x - o.x), y: f32::from(r.origin.y - o.y), w: f32::from(r.size.width), h: f32::from(r.size.height), full, max }
}

/// The main window's bounds at start: its saved place on its display (a display that is gone: the main display, kept
/// inside it), else 1440×900 in the middle.
pub fn main_bounds(cx: &App) -> (gpui_kit::WindowBounds, Option<gpui_kit::DisplayId>) {
    let rp = gpui_kit::px;
    let def = || (gpui_kit::WindowBounds::Windowed(Bounds::centered(None, gpui_kit::size(rp(1440.), rp(900.)), cx)), None);
    let Some(pl) = crate::core::store::main_window_place() else { return def() };
    let displays = cx.displays();
    let Some(d) = displays.iter().find(|d| d.uuid().ok().map(|u| u.to_string()) == Some(pl.display.clone())).cloned().or_else(|| cx.primary_display()) else { return def() };
    let vb = d.visible_bounds(); let db = d.bounds();
    let s = gpui_kit::size(rp(pl.w.max(800.)).min(vb.size.width), rp(pl.h.max(500.)).min(vb.size.height));
    let mut o = gpui_kit::point(db.origin.x + rp(pl.x), db.origin.y + rp(pl.y));
    o.x = o.x.max(vb.origin.x).min(vb.origin.x + vb.size.width - s.width);
    o.y = o.y.max(vb.origin.y).min(vb.origin.y + vb.size.height - s.height);
    let r = Bounds { origin: gpui_kit::point(o.x - db.origin.x, o.y - db.origin.y), size: s };
    (if pl.full { gpui_kit::WindowBounds::Fullscreen(r) } else if pl.max { gpui_kit::WindowBounds::Maximized(r) } else { gpui_kit::WindowBounds::Windowed(r) }, Some(d.id()))
}
