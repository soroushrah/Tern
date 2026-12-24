//! (0.18.1) The window in parts: the project tabs, the rail, the file tree, a view's list, the middle
//! (the editor, Review, a view), Claude, the terminal, the debugger and the status line are views of their own. GPUI
//! keeps each one's last drawing (`cached`) and builds it again only when it is told that part changed.
//!
//! - `cx.notify()` on the Workspace still means "anything may have changed": every part is drawn again. It is right for
//!   what changes the whole window (a theme, another project, a panel shown or hidden) and never wrong.
//! - `redraw(PARTS, cx)` says which parts changed: for what happens all the time (a terminal's output, Claude writing,
//!   typing, the memory shown in the status line) and for what is done inside one part.
//! - A text box, a hover, a scroll tell the view they are in by themselves: the part they are drawn in.
//!
//! **No kept view is inside another one.** GPUI builds everything inside a cached view again together with it, caches in
//! there included, and what tells an inner view tells the ones around it. So the window's root only places its parts, and
//! Claude's panel is no part itself (`Workspace::claude_frame`, built with the root: boxes and borders). Its pieces lie
//! side by side and are parts like the others: the session tabs (`Claude`) and, for each session on screen, its
//! conversation (`Talk`), the search in it (`Find`), its message box (`Box`) and a screen over them (`Cover`).
//!
//! A kept view is given its size. The message box and the search are as high as what is in them: such a part is laid out
//! by its content in the frame it changed in, and kept at that height from then on (`part_high`).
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
    Center,
    /// the tabs of the sessions, over the chats
    Claude, Term, Debug, Status,
    /// of each session on screen: its conversation, the search in it, its message box, a screen or a menu over them
    Talk, Find, Box, Cover,
}
/// Some parts together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Parts(u16);
impl Parts {
    pub const fn of(p: Part) -> Parts { Parts(1 << p as u8) }
    pub const fn and(self, o: Parts) -> Parts { Parts(self.0 | o.0) }
    pub const fn but(self, o: Parts) -> Parts { Parts(self.0 & !o.0) }
    pub const fn has(self, p: Part) -> bool { self.0 & (1 << p as u8) != 0 }
}
/// Only what is drawn around the parts: the popups, cards and menus, the resizers.
pub const OVER: Parts = Parts(1);
pub const STATUS: Parts = Parts::of(Part::Status);
pub const TREE: Parts = Parts::of(Part::Tree);
pub const TERM: Parts = Parts::of(Part::Term);
/// Claude's panel, all of it.
pub const CLAUDE: Parts = Parts::of(Part::Claude).and(TALK).and(FIND).and(BOX).and(COVER);
pub const TALK: Parts = Parts::of(Part::Talk);
pub const FIND: Parts = Parts::of(Part::Find);
pub const BOX: Parts = Parts::of(Part::Box);
pub const COVER: Parts = Parts::of(Part::Cover);
pub const CENTER: Parts = Parts::of(Part::Center);
pub const DEBUG: Parts = Parts::of(Part::Debug);
/// What sums up the rest: the project tabs, the rail's badges, the status line.
pub const BARS: Parts = Parts::of(Part::Title).and(Parts::of(Part::Rail)).and(STATUS);
pub const ALL: Parts = Parts(u16::MAX);
/// Databases, Docker, Web, Agents, Review: the list and the view.
pub const VIEW: Parts = Parts::of(Part::Side).and(CENTER).and(BARS);

/// One part of one window (`sid`: of which session, for those a session has).
pub struct PartView { id: EntityId, ws: WeakEntity<Workspace>, win: u64, part: Part, sid: String, /// the next drawing is only for the pointer (`pointer_leaves`)
    settle: Rc<Cell<bool>>,
    /// (a conversation) the version it shows (`Workspace::talk_ver`): one that did not change is not built again
    ver: Cell<u64>,
    /// (`part_high`) how high its content was, and in how much room; told of a change since: it is measured again
    high: Rc<Cell<Option<Pixels>>>, room: Cell<u64>, changed: Rc<Cell<bool>>, /// its width is new: measured once more
    again: Cell<bool>, _subs: Vec<Subscription> }
impl Render for PartView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::ui::kit::drawing(cx.entity_id()); crate::ui::pics::view_draws(cx.entity_id());
        let (win, part, sid, id) = (self.win, self.part, self.sid.clone(), cx.entity_id());
        let hover = pointer_leaves(cx.entity_id(), self.settle.clone());
        let hover = if matches!(part, Part::Find | Part::Box) { div().absolute().inset_0().child(hover).child(self.measure(id)).into_any_element() } else { hover };
        match self.ws.upgrade() { Some(ws) => ws.update(cx, |w, cx| { let el = w.part_draw(win, part, &sid, id, hover, window, cx); if part == Part::Talk { self.ver.set(w.talk_ver(&sid)); } el }), None => div().into_any_element() }
    }
}
impl Drop for PartView { fn drop(&mut self) { crate::ui::pics::view_gone(self.id); } }
impl PartView {
    /// What it shows is not what `w` has now (only a conversation can say so; the others are always built when told).
    fn behind(&self, w: &Workspace) -> bool { self.part != Part::Talk || w.talk_ver(&self.sid) != self.ver.get() }
    /// (`part_high`) How high its content came out: kept in a box of another height, it is drawn again.
    fn measure(&self, id: EntityId) -> AnyElement {
        let (high, changed, again) = (self.high.clone(), self.changed.clone(), self.again.replace(false));
        canvas(move |b, window, _| {
            let was = high.replace(Some(b.size.height));
            if again || was.is_some_and(|h| (h - b.size.height).abs() > px(1.)) { window.on_next_frame(move |_, cx| { changed.set(true); App::notify(cx, id); }); }
        }, |_, _, _, _| {}).absolute().inset_0().into_any_element()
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
        let moved = Rc::new(Cell::new(false)); let (m2, s2) = (moved.clone(), settle.clone());
        window.on_mouse_event(move |_: &gpui_kit::MouseMoveEvent, phase, _, cx| { if phase == gpui_kit::DispatchPhase::Capture && !moved.replace(true) { settle.set(true); cx.notify(view); } });
        // (the wheel says where the pointer is too: it may be elsewhere without a move, after a click into the window)
        window.on_mouse_event(move |e: &gpui_kit::ScrollEvent, phase, _, cx| { if phase == gpui_kit::DispatchPhase::Capture && !b.contains(&e.position) && !m2.replace(true) { s2.set(true); cx.notify(view); } });
    }).absolute().inset_0().into_any_element()
}

#[derive(Default)]
pub struct PartsUi {
    views: HashMap<(u64, Part, String), Entity<PartView>>,
    /// each window's own view (what is around the parts)
    roots: HashMap<u64, EntityId>,
    /// what the status line says of the open file at its last drawing (the cursor's place): it moves without telling
    status: HashMap<u64, (usize, usize)>,
    /// parts of this frame that are drawn afresh whatever they were told (a change found while the window draws)
    fresh: u16,
    /// the parts in the window drawing now
    shown: u16,
}
#[cfg(test)]
thread_local! { /// How often each part was built (of which session, for those a session has).
    pub static BUILT: std::cell::RefCell<HashMap<(u64, Part, String), u64>> = Default::default();
    /// No kept height is used (`checked_frame`'s drawing from scratch).
    pub static MEASURE_ALL: Cell<bool> = const { Cell::new(false) }; }

impl Workspace {
    /// These parts changed (in every window that shows them); the rest keeps its drawing.
    #[cfg_attr(feature = "measure", track_caller)]
    pub fn redraw(&mut self, parts: Parts, cx: &mut Context<Self>) {
        #[cfg(feature = "measure")] crate::ui::measure::told(std::panic::Location::caller());
        self.redraw_of(None, parts, cx);
    }
    /// These parts changed for the session `sid` (what is not one session's is told too).
    #[cfg_attr(feature = "measure", track_caller)]
    pub fn redraw_in(&mut self, sid: &str, parts: Parts, cx: &mut Context<Self>) { #[cfg(feature = "measure")] crate::ui::measure::told(std::panic::Location::caller()); self.redraw_of(Some(sid), parts, cx); }
    fn redraw_of(&mut self, sid: Option<&str>, parts: Parts, cx: &mut Context<Self>) {
        let mut ids: Vec<EntityId> = self.parts.views.iter().filter(|((_, p, s), v)| parts.has(*p) && (s.is_empty() || sid.is_none_or(|x| x == s)) && v.read(cx).behind(self)).map(|(_, v)| v.entity_id()).collect();
        if parts.0 & OVER.0 != 0 { ids.extend(self.parts.roots.values()); }
        for id in ids { App::notify(cx, id); }
    }
    /// Where a session's conversation is on screen: its chat, and the Agents view when some window shows it.
    pub fn chat_parts(&self) -> Parts {
        let agents = self.center == Center::Agents || self.wins.list.iter().any(|w| w.ctx.center == Center::Agents || w.pieces.iter().any(|p| p.kind == "view" && p.id == "agents"));
        if agents { CLAUDE.and(VIEW) } else { CLAUDE }
    }
    /// A window's own view is drawn (its root): what is around the parts is told through it.
    pub fn parts_begin(&mut self, win: u64, root: EntityId, cx: &mut App) { self.parts.roots.insert(win, root); self.parts.fresh = 0; self.parts.shown = 0; crate::ui::pics::window_begins(win, cx); crate::ui::dropdown::drawing_in(win, 0, None); }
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
    pub fn parts_closed(&mut self, win: u64) { self.parts.views.retain(|(w, ..), _| *w != win); self.parts.roots.remove(&win); self.parts.status.remove(&win); crate::ui::pics::window_closed(win); self.term_drawn.remove(&win); }

    /// The session `sid` is closed: its parts go.
    pub fn parts_forget(&mut self, sid: &str) { self.parts.views.retain(|(.., s), _| s != sid); }
    /// The view of part `part` in window `win` (of the session `sid`).
    fn part_of(&mut self, win: u64, part: Part, sid: &str, cx: &mut Context<Self>) -> Entity<PartView> {
        let v = self.part_made(win, part, sid, cx); crate::ui::pics::placed(win, v.entity_id()); v
    }
    fn part_made(&mut self, win: u64, part: Part, sid: &str, cx: &mut Context<Self>) -> Entity<PartView> {
        self.parts.shown |= Parts::of(part).0;
        let key = (win, part, sid.to_string());
        if let Some(v) = self.parts.views.get(&key) { return v.clone() }
        let ws = cx.entity(); let scroller = (part == Part::Talk).then(|| self.panes_ui.get(sid).map(|u| u.scroller.clone())).flatten();
        let v = cx.new(|cx| {
            let mut subs = vec![cx.observe(&ws, |v: &mut PartView, ws, cx| if v.behind(ws.read(cx)) { cx.notify() }), cx.observe_self(|v: &mut PartView, _| v.changed.set(true))];
            if let Some(s) = scroller { subs.push(cx.subscribe(&s, |_, _, _: &crate::ui::chat::scroller::Moved, cx| cx.notify())); }
            PartView { id: cx.entity_id(), ws: ws.downgrade(), win, part, sid: sid.to_string(), settle: Default::default(), ver: Cell::new(0), high: Default::default(), room: Cell::new(0), changed: Rc::new(Cell::new(true)), again: Cell::new(false), _subs: subs }
        });
        self.parts.views.insert(key, v.clone()); v
    }
    /// The conversation of `sid`, filling the box it is put in. `look`: how it is shown changed with this frame.
    pub fn part_talk(&mut self, win: u64, sid: &str, look: u64, cx: &mut Context<Self>) -> AnyElement {
        let v = self.part_of(win, Part::Talk, sid, cx); let v2 = v.read(cx);
        // (told before the frame: GPUI builds it anyway; only what this frame itself found is drawn afresh by hand)
        let told = v2.changed.replace(false);
        let fresh = self.parts.fresh & TALK.0 != 0 || v2.room.replace(look) != look || (!told && v2.behind(self));
        let el = AnyView::from(v);
        if fresh { return div().flex_1().w_full().min_h_0().flex().flex_col().child(el).into_any_element() }
        el.cached(StyleRefinement::default().flex_1().w_full().min_h_0()).into_any_element()
    }
    /// The end of `sid`'s conversation is on screen (where Claude writes).
    pub fn talk_at_its_end(&self, sid: &str, cx: &App) -> bool { self.panes_ui.get(sid).is_some_and(|u| !u.scroller.read(cx).is_scrolled_up()) }
    /// A part of `sid` that is as high as what is in it. `room`: what its width comes from (another one: measured again).
    /// GPUI keeps a drawing only in a box whose size is known before its content is built, so after a change it is built
    /// once to measure it and once more, in the next frame, to be kept.
    /// A field wraps its text while it is laid out, after its height was taken from the lines it had: with a new width it
    /// is measured in the next frame again. Whatever else settles late: `measure` looks at the kept drawing too, and one
    /// that is not as high as its box is drawn again.
    pub fn part_high(&mut self, win: u64, part: Part, sid: &str, room: u64, cx: &mut Context<Self>) -> AnyElement {
        let v = self.part_of(win, part, sid, cx); let v2 = v.read(cx);
        if v2.room.replace(room) != room { v2.again.set(true); v2.changed.set(true); }
        let fresh = v2.changed.replace(false) | (self.parts.fresh & Parts::of(part).0 != 0);
        #[cfg(test)] let fresh = fresh | MEASURE_ALL.with(|m| m.get());
        let kept = v2.high.get().filter(|_| !fresh); let el = AnyView::from(v);
        match kept {
            Some(h) => el.cached(StyleRefinement::default().flex_none().w_full().h(h)).into_any_element(),
            None => div().flex_none().w_full().child(el).into_any_element(),
        }
    }
    /// The next change of `sid`'s conversation is told by the text view that shows it, not by `redraw`.
    pub fn talk_is_told(&self, sid: &str, cx: &App) { for ((_, p, s), v) in &self.parts.views { if *p == Part::Talk && s == sid { v.read(cx).changed.set(true); } } }
    /// What covers the chat of `sid` (a screen, a list to choose from).
    pub fn part_cover(&mut self, win: u64, sid: &str, cx: &mut Context<Self>) -> AnyElement {
        let el = AnyView::from(self.part_of(win, Part::Cover, sid, cx));
        if self.parts.fresh & COVER.0 != 0 { return div().absolute().inset_0().child(el).into_any_element() }
        el.cached(StyleRefinement::default().absolute().inset_0()).into_any_element()
    }
    /// Part `part` of window `win`, as a view that keeps its drawing. It fills the box it is put in.
    pub fn part(&mut self, win: u64, part: Part, cx: &mut Context<Self>) -> AnyElement {
        let v = self.part_of(win, part, "", cx);
        if part == Part::Status {
            let now = self.cursor_place(cx);
            if self.parts.status.insert(win, now) != Some(now) { self.parts.fresh |= STATUS.0; }
        }
        let el = AnyView::from(v);
        let fill = StyleRefinement::default().flex_1().min_w_0().min_h_0();
        if self.parts.fresh & Parts::of(part).0 != 0 { return div().flex_1().min_w_0().min_h_0().flex().child(el).into_any_element() }
        el.cached(fill).into_any_element()
    }
    #[cfg(test)] pub fn part_view(&self, win: u64, part: Part) -> Option<Entity<PartView>> { self.parts.views.get(&(win, part, String::new())).cloned() }
    #[cfg(test)] pub fn part_view_in(&self, win: u64, part: Part, sid: &str) -> Option<Entity<PartView>> { self.parts.views.get(&(win, part, sid.to_string())).cloned() }
    #[cfg(test)] pub fn parts_talks(&self, win: u64) -> Vec<String> { self.parts.views.keys().filter(|(w, p, _)| *w == win && *p == Part::Talk).map(|k| k.2.clone()).collect() }
    /// The parts not in this frame (a panel just hidden): where their tabs were is forgotten.
    pub fn parts_shown(&self) -> u16 { self.parts.shown }

    /// Build part `part` of window `win`, with that window's context in.
    #[allow(clippy::too_many_arguments)]
    fn part_draw(&mut self, win: u64, part: Part, sid: &str, view: EntityId, hover: AnyElement, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(test)] BUILT.with(|b| *b.borrow_mut().entry((win, part, sid.to_string())).or_default() += 1);
        #[cfg(feature = "measure")] let t0 = std::time::Instant::now();
        let entered = if win == MAIN { self.ctx_leave(false); true } else { self.ctx_enter(win) };
        crate::ui::kit::set_view_width(window.viewport_size().width);
        crate::ui::chat::rows::DARK.with(|d| d.set(!self.light()));
        crate::ui::dropdown::drawing_in(win, part as u8, Some(view));
        let el = if entered { self.part_content(part, sid, window, cx) } else { div().into_any_element() };
        if win != MAIN { self.ctx_leave(false); }
        // where its bars and tabs are is said again from the start (`GeoMap`)
        let (g1, g2, slides) = (self.wins.geo.clone(), self.wins.geo.clone(), self.wins.slides.clone());
        let begin = canvas(move |_, _, _| { let mut g = g1.borrow_mut(); slides.borrow_mut().retain(|k, _| k.0 != win || g.has(k)); g.begin(win, part as u8); }, |_, _, _, _| {}).absolute().size_0();
        let end = canvas(move |_, _, _| g2.borrow_mut().end(), |_, _, _, _| {}).absolute().size_0();
        #[cfg(feature = "measure")] crate::ui::measure::built(part, t0.elapsed());
        // (as high as its content, `part_high`)
        let d = if matches!(part, Part::Find | Part::Box) { div().w_full().relative().flex().flex_col() } else { div().size_full().relative().flex() };
        // (the lines at the top and the bottom fill the width, the panels the height)
        let d = if matches!(part, Part::Title | Part::Status) { d.flex_col() } else { d };
        d.child(begin).child(hover).child(el).child(end).into_any_element()
    }
    fn part_content(&mut self, part: Part, sid: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
                if self.wins.cur_piece().is_some_and(|p| p.kind == "file") { return match self.project_frame_copy() { Some(p) => self.editor_area(&t, &p, window, cx), None => div().into_any_element() } }
                match self.center {
                    Center::Review => self.review_view(&t, window, cx), Center::Database => self.db_view(&t, window, cx),
                    Center::Docker => self.docker_view(&t, window, cx), Center::Agents => self.agents_view(&t, window, cx),
                    Center::Web => self.web_view(&t, window, cx),
                    Center::Editor => match self.project_frame_copy() { Some(p) => self.editx_groups(&t, &p, window, cx), None => div().into_any_element() },
                }
            }
            Part::Claude => self.claude_head(&t, cx),
            Part::Talk => self.talk(&t, sid, window, cx),
            Part::Find => self.find_bar(&t, sid, cx).unwrap_or_else(|| div().into_any_element()),
            Part::Box => self.message_box(&t, sid, window, cx),
            Part::Cover => self.covers(&t, sid, window, cx),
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
