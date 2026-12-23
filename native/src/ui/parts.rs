//! (0.18.1) The window in parts, as Zed's panels: the project tabs, the rail, the file tree, a view's list, the middle
//! (the editor, Review, a view), Claude, the terminal, the debugger and the status line are views of their own. GPUI
//! keeps each one's last drawing (`cached`) and builds it again only when it is told that part changed.
//!
//! - `cx.notify()` on the Workspace still means "anything may have changed": every part is drawn again. It is right for
//!   what changes the whole window (a theme, another project, a panel shown or hidden) and never wrong.
//! - `redraw(PARTS, cx)` says which parts changed: for what happens all the time (a terminal's output, Claude writing,
//!   typing, the memory shown in the status line) and for what is done inside one part.
//! - A text box, a hover, a scroll tell the view they are in by themselves: the part they are drawn in.
//!
//! The conversations keep drawings of their own inside Claude's part (`chat::ChatList`). GPUI builds everything inside a
//! cached view again together with it, caches in there included, so that part has two ways: while it changes (a letter to
//! Claude, a word in the chat beside) it is drawn without a cache of its own and each conversation keeps its drawing;
//! a second after the last change it is kept whole again, and the rest of the window costs it nothing (`chat_open`).
//!
//! What a part draws may also change from outside it: a card over the pointer (`layers`), the pointer leaving a row that
//! came under it by itself (`pointer_leaves`). Those are told here and in `ui/shell.rs`, once for all parts.
//!
//! The window around the parts (the popups, the resizers) is drawn with every change of any part, so it is never behind.
//! The UI tests draw each frame twice, once from what is kept and once afresh, and compare (`uitests::frame`): a part
//! left behind fails the test.
use crate::ui::kit::px;
use crate::ui::shell::{Center, Workspace};
use crate::ui::wins::MAIN;
use gpui_kit::{canvas, div, AnyElement, AnyView, App, AppContext, Bounds, Context, Entity, EntityId, IntoElement, ParentElement, Pixels, Render, Styled, StyleRefinement, Subscription, WeakEntity, Window};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// A part of a window.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum Part {
    /// the project tabs at the top
    Title = 1, Rail, Tree,
    /// the list on the left of Databases, Docker, Web, Agents
    Side,
    /// the editor, Review, or the view that is on
    Center, Claude, Term, Debug, Status,
}
/// Some parts together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Parts(u16);
impl Parts {
    pub const fn of(p: Part) -> Parts { Parts(1 << p as u8) }
    pub const fn and(self, o: Parts) -> Parts { Parts(self.0 | o.0) }
    pub const fn has(self, p: Part) -> bool { self.0 & (1 << p as u8) != 0 }
}
/// Only what is drawn around the parts: the popups, cards and menus, the resizers.
pub const OVER: Parts = Parts(1);
pub const STATUS: Parts = Parts::of(Part::Status);
pub const TREE: Parts = Parts::of(Part::Tree);
pub const TERM: Parts = Parts::of(Part::Term);
pub const CLAUDE: Parts = Parts::of(Part::Claude);
pub const CENTER: Parts = Parts::of(Part::Center);
pub const DEBUG: Parts = Parts::of(Part::Debug);
/// What sums up the rest: the project tabs, the rail's badges, the status line.
pub const BARS: Parts = Parts::of(Part::Title).and(Parts::of(Part::Rail)).and(STATUS);
pub const ALL: Parts = Parts(u16::MAX);
/// Databases, Docker, Web, Agents, Review: the list and the view.
pub const VIEW: Parts = Parts::of(Part::Side).and(CENTER).and(BARS);

/// One part of one window.
pub struct PartView { ws: WeakEntity<Workspace>, win: u64, part: Part, /// the next drawing is only for the pointer (`pointer_leaves`)
    settle: Rc<Cell<bool>>,
    /// (Claude's part) when it was last told of a change; whether it is drawn without a cache now, or is just kept again
    told: Cell<Option<std::time::Instant>>, open: Cell<bool>, closing: Cell<bool>, _all: Subscription }
/// How long after its last change Claude's part is kept whole again.
const CHAT_REST: std::time::Duration = std::time::Duration::from_secs(1);
impl Render for PartView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::ui::kit::drawing(cx.entity_id());
        let (win, part) = (self.win, self.part);
        // (built although it was kept: something inside told GPUI, a text box say; more will follow)
        #[cfg(test)] let anew = crate::ui::chat::ANEW.with(|a| a.get()); #[cfg(not(test))] let anew = false; // (a test's second drawing is no change)
        if !self.open.get() && !self.closing.replace(false) && !anew { self.told.set(Some(cx.background_executor().now())); }
        let hover = pointer_leaves(cx.entity_id(), self.settle.clone());
        match self.ws.upgrade() { Some(ws) => ws.update(cx, |w, cx| w.part_draw(win, part, hover, window, cx)), None => div().into_any_element() }
    }
}
/// What lights up under the pointer goes dark when it leaves, also when it came under a pointer that did not move (a
/// list scrolled, another project's tree): GPUI draws such a row lit but only remembers the ones the pointer moved
/// onto, so nothing told the part that the pointer left. The first move after a drawing with the pointer in it draws the
/// part once more.
pub(crate) fn pointer_leaves(view: EntityId, settle: Rc<Cell<bool>>) -> AnyElement {
    let settled = settle.replace(false);
    canvas(|_, _, _| {}, move |b, _, window, _| {
        if settled || !b.contains(&window.mouse_position()) { return }
        let moved = Cell::new(false);
        window.on_mouse_event(move |_: &gpui_kit::MouseMoveEvent, phase, _, cx| { if phase == gpui_kit::DispatchPhase::Capture && !moved.replace(true) { settle.set(true); cx.notify(view); } });
    }).absolute().inset_0().into_any_element()
}

#[derive(Default)]
pub struct PartsUi {
    views: HashMap<(u64, Part), Entity<PartView>>,
    /// each window's own view (what is around the parts)
    roots: HashMap<u64, EntityId>,
    /// what the status line says of the open file at its last drawing (the cursor's place): it moves without telling
    status: HashMap<u64, (usize, usize)>,
    /// goes up when a window's conversations start to keep their own drawings (what GPUI kept of them before is not used)
    pub chat_epoch: u64,
    /// parts of this frame that are drawn afresh whatever they were told (a change found while the window draws)
    fresh: u16,
    /// the parts in the window drawing now
    shown: u16,
}
#[cfg(test)]
thread_local! { /// How often each part was built.
    pub static BUILT: std::cell::RefCell<HashMap<(u64, Part), u64>> = Default::default(); }

impl Workspace {
    /// These parts changed (in every window that shows them); the rest keeps its drawing.
    pub fn redraw(&mut self, parts: Parts, cx: &mut Context<Self>) {
        self.parts_told(parts, cx);
        let mut ids: Vec<EntityId> = self.parts.views.iter().filter(|((_, p), _)| parts.has(*p)).map(|(_, v)| v.entity_id()).collect();
        if parts.0 & OVER.0 != 0 { ids.extend(self.parts.roots.values()); }
        for id in ids { App::notify(cx, id); }
    }
    /// These parts are changing (see `chat_open`): what tells GPUI by itself says it here too.
    pub fn parts_told(&self, parts: Parts, cx: &App) {
        if parts.has(Part::Claude) { let now = cx.background_executor().now(); for (_, v) in self.parts.views.iter().filter(|((_, p), _)| *p == Part::Claude) { v.read(cx).told.set(Some(now)); } }
    }
    /// Claude's part `v` is drawn without a cache of its own in this frame, so that its conversations keep theirs.
    fn chat_open(&mut self, v: &Entity<PartView>, cx: &App) -> bool {
        let now = cx.background_executor().now(); let v = v.read(cx);
        if self.parts.fresh & CLAUDE.0 != 0 { v.told.set(Some(now)); }
        let open = v.told.get().is_some_and(|t| now.saturating_duration_since(t) < CHAT_REST);
        if v.open.replace(open) != open { if open { self.parts.chat_epoch += 1; } else { v.closing.set(true); } }
        open
    }
    /// Where a session's conversation is on screen: its chat, and the Agents view when some window shows it.
    pub fn chat_parts(&self) -> Parts {
        let agents = self.center == Center::Agents || self.wins.list.iter().any(|w| w.ctx.center == Center::Agents || w.pieces.iter().any(|p| p.kind == "view" && p.id == "agents"));
        if agents { CLAUDE.and(VIEW) } else { CLAUDE }
    }
    /// A window's own view is drawn (its root): what is around the parts is told through it.
    pub fn parts_begin(&mut self, win: u64, root: EntityId) { self.parts.roots.insert(win, root); self.parts.fresh = 0; self.parts.shown = 0; crate::ui::dropdown::drawing_in(win, 0); }
    /// A change found while the window draws (before its parts do): these parts are built in this frame.
    pub fn parts_fresh(&mut self, parts: Parts) { self.parts.fresh |= parts.0; }
    /// What the checks at the start of a frame can change (`full_root`): what is shown, which file, session or tab is on.
    pub fn parts_look(&self) -> impl PartialEq + use<> {
        let p = self.project();
        ((self.center, self.saved.show_tree, self.show_claude, self.show_term, self.dbg.shown, self.editx.zen.is_some(), self.saved.active_id.clone()),
         p.map(|p| (p.active.clone(), p.active_session.clone(), p.tabs.len(), p.editor_split.is_some(), p.bookmarks.len())),
         (self.db.active.clone(), self.web.active.clone(), self.active_term.clone(), self.db.tabs.len()),
         (self.editors.docs.len(), self.editors.views.len(), self.editors.failed.len(), self.wins.list.len(), self.gx.docs.len(), self.runx.results.len(), self.runx.colls.len(), self.dbg.colls.len()))
    }
    /// Window `win` is gone.
    pub fn parts_closed(&mut self, win: u64) { self.parts.views.retain(|(w, _), _| *w != win); self.parts.roots.remove(&win); self.parts.status.remove(&win); self.term_drawn.remove(&win); }

    /// Part `part` of window `win`, as a view that keeps its drawing. It fills the box it is put in.
    pub fn part(&mut self, win: u64, part: Part, cx: &mut Context<Self>) -> AnyElement {
        self.parts.shown |= Parts::of(part).0;
        let v = match self.parts.views.get(&(win, part)) { Some(v) => v.clone(), None => {
            let ws = cx.entity();
            let v = cx.new(|cx| PartView { ws: ws.downgrade(), win, part, settle: Default::default(), told: Cell::new(Some(cx.background_executor().now())), open: Cell::new(false), closing: Cell::new(false),
                _all: cx.observe(&ws, |v: &mut PartView, _, cx| { v.told.set(Some(cx.background_executor().now())); cx.notify() }) });
            self.parts.views.insert((win, part), v.clone()); v
        } };
        if part == Part::Status {
            let now = self.cursor_place(cx);
            if self.parts.status.insert(win, now) != Some(now) { self.parts.fresh |= STATUS.0; }
        }
        let open = part == Part::Claude && self.chat_open(&v, cx);
        let el = AnyView::from(v);
        let fill = StyleRefinement::default().flex_1().min_w_0().min_h_0();
        if open || self.parts.fresh & Parts::of(part).0 != 0 { return div().flex_1().min_w_0().min_h_0().flex().child(el).into_any_element() }
        el.cached(fill).into_any_element()
    }
    #[cfg(test)] pub fn part_view(&self, win: u64, part: Part) -> Option<Entity<PartView>> { self.parts.views.get(&(win, part)).cloned() }
    /// The parts not in this frame (a panel just hidden): where their tabs were is forgotten.
    pub fn parts_shown(&self) -> u16 { self.parts.shown }

    /// Build part `part` of window `win`, with that window's context in.
    fn part_draw(&mut self, win: u64, part: Part, hover: AnyElement, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(test)] BUILT.with(|b| *b.borrow_mut().entry((win, part)).or_default() += 1);
        #[cfg(feature = "measure")] let t0 = std::time::Instant::now();
        let entered = if win == MAIN { self.ctx_leave(false); true } else { self.ctx_enter(win) };
        crate::ui::kit::set_view_width(window.viewport_size().width);
        crate::ui::chat::rows::DARK.with(|d| d.set(!self.light()));
        crate::ui::dropdown::drawing_in(win, part as u8);
        let el = if entered { self.part_content(part, window, cx) } else { div().into_any_element() };
        if win != MAIN { self.ctx_leave(false); }
        // where its bars and tabs are is said again from the start (`GeoMap`)
        let (g1, g2, slides) = (self.wins.geo.clone(), self.wins.geo.clone(), self.wins.slides.clone());
        let begin = canvas(move |_, _, _| { let mut g = g1.borrow_mut(); slides.borrow_mut().retain(|k, _| k.0 != win || g.has(k)); g.begin(win, part as u8); }, |_, _, _, _| {}).absolute().size_0();
        let end = canvas(move |_, _, _| g2.borrow_mut().end(), |_, _, _, _| {}).absolute().size_0();
        #[cfg(feature = "measure")] crate::ui::measure::built(part, t0.elapsed());
        let d = div().size_full().relative().flex();
        // (the lines at the top and the bottom fill the width, the panels the height)
        let d = if matches!(part, Part::Title | Part::Status) { d.flex_col() } else { d };
        d.child(begin).child(hover).child(el).child(end).into_any_element()
    }
    fn part_content(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        match part {
            Part::Title => self.title_bar(&t, cx),
            Part::Rail => self.rail(&t, cx),
            Part::Status => self.status(&t, cx),
            Part::Tree => self.tree_panel(&t, cx),
            Part::Side => match self.center {
                Center::Database => self.db_panel(&t, window, cx), Center::Docker => self.docker_panel(&t, window, cx),
                Center::Web => self.web_panel(&t, window, cx), Center::Agents => self.agents_panel(&t, window, cx),
                _ => div().into_any_element(),
            },
            Part::Center => {
                // a window of its own with one file
                if self.wins.cur_piece().is_some_and(|p| p.kind == "file") { return match self.project_frame_copy() { Some(p) => self.editor_area(&t, &p, cx), None => div().into_any_element() } }
                match self.center {
                    Center::Review => self.review_view(&t, window, cx), Center::Database => self.db_view(&t, window, cx),
                    Center::Docker => self.docker_view(&t, window, cx), Center::Agents => self.agents_view(&t, window, cx),
                    Center::Web => self.web_view(&t, window, cx),
                    Center::Editor => match self.project_frame_copy() { Some(p) => self.editx_groups(&t, &p, window, cx), None => div().into_any_element() },
                }
            }
            Part::Claude => {
                crate::ui::chat::rows::md_new_frame();
                // a window of its own with one session
                let one = self.wins.cur_piece().filter(|p| p.kind == "session").map(|p| p.id.clone());
                match one {
                    Some(sid) => match self.project_chat_copy() { Some(p) => crate::ui::kit::island(&t).size_full().child(self.pane_pub(&t, &p, Some(sid), 0, false, window, cx)).into_any_element(), None => div().into_any_element() },
                    None => self.claude_panel(&t, window, cx),
                }
            }
            Part::Term => self.terminal_panel(&t, window, cx),
            Part::Debug => self.debug_panel(&t, window, cx).unwrap_or_else(|| div().flex_1().flex().items_center().justify_center().text_color(t.fa).child("Open a project to debug").into_any_element()),
        }
    }
    /// The open file's cursor (line, column), as the status line says it.
    pub fn cursor_place(&self, cx: &App) -> (usize, usize) {
        self.project().and_then(|p| p.active.as_ref()).and_then(|a| self.editors.docs.get(a)).map(|d| { let p = d.state.read(cx).cursor_position(); (p.line as usize + 1, p.character as usize + 1) }).unwrap_or((1, 1))
    }
}

/// (0.14.1) Where each bar and tab is drawn, by window: what a tab's drag reads. (0.18.1) Each part says its own again
/// when it is built; the places of a part that keeps its drawing stay.
#[derive(Default)]
pub struct GeoMap { map: HashMap<(u64, String), (u8, Bounds<Pixels>)>, now: u8 }
impl GeoMap {
    /// The window's own (outside every part), and those of the parts not in this frame (`shown`: a bit for each), are
    /// said again from the start.
    pub fn begin_window(&mut self, win: u64, shown: u16) { self.now = 0; self.map.retain(|(w, _), (p, _)| *w != win || (*p != 0 && shown & (1 << *p) != 0)); }
    pub fn begin(&mut self, win: u64, part: u8) { self.now = part; self.map.retain(|(w, _), (p, _)| *w != win || *p != part); }
    pub fn end(&mut self) { self.now = 0; }
    pub fn insert(&mut self, k: (u64, String), b: Bounds<Pixels>) { self.map.insert(k, (self.now, b)); }
    pub fn get(&self, k: &(u64, String)) -> Option<&Bounds<Pixels>> { self.map.get(k).map(|x| &x.1) }
    pub fn has(&self, k: &(u64, String)) -> bool { self.map.contains_key(k) }
    pub fn keys(&self) -> impl Iterator<Item = &(u64, String)> { self.map.keys() }
    pub fn forget(&mut self, win: u64) { self.map.retain(|(w, _), _| *w != win); }
}
#[allow(dead_code)] fn _px() -> Pixels { px(0.) }
