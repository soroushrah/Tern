//! Small building blocks drawn exactly like Tern's CSS classes (.iconbtn, .chip, .primary, kbd, .badge, the Claude mark).
use crate::theme::{Theme, SANS};
use gpui_kit::{div, svg, AnyElement, Hsla, IntoElement, ParentElement, SharedString, Styled};

#[cfg(not(test))] static ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f800000); // 1.0
// (tests: each its own, as they run side by side: one that zooms moved the others' windows)
#[cfg(test)] thread_local! { static ZOOM_HERE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) }; }
/// The interface size (Settings → Interface size), like today's web view zoom: every size goes through it.
pub fn set_zoom(z: f32) {
    let z = z.clamp(0.7, 2.0);
    #[cfg(not(test))] ZOOM.store(z.to_bits(), std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)] ZOOM_HERE.with(|h| h.set(z));
}
pub fn zoom() -> f32 {
    #[cfg(not(test))] { f32::from_bits(ZOOM.load(std::sync::atomic::Ordering::Relaxed)) }
    #[cfg(test)] { ZOOM_HERE.with(|h| h.get()) }
}
pub fn px(v: f32) -> gpui_kit::Pixels { gpui_kit::px(v * zoom()) }
thread_local! { static VIEW_W: std::cell::Cell<gpui_kit::Pixels> = const { std::cell::Cell::new(gpui_kit::px(100000.)) }; }
/// The window's width, set at the start of every frame (popups size themselves to it).
pub fn set_view_width(w: gpui_kit::Pixels) { VIEW_W.with(|c| c.set(w)); }
/// A popup's width: its own (zoomed), but never wider than the window, keeping a 16-point margin on each side.
/// (0.12.0) Where a menu `w` wide (Tern's sizes, zoomed like everything) opens at `at` so that it stays inside a window
/// `vw` wide: moved left when it would run past the right edge (windows of their own can be narrow). One rule for
/// every menu opened at the pointer.
pub fn menu_x(at: gpui_kit::Pixels, w: f32, vw: gpui_kit::Pixels) -> gpui_kit::Pixels { at.min(vw - px(w) - gpui_kit::px(8.)).max(gpui_kit::px(4.)) }
pub fn fit_w(w: f32) -> gpui_kit::Pixels { px(w).min(VIEW_W.with(|c| c.get()) - gpui_kit::px(32.)).max(gpui_kit::px(200.)) }

/// <Icon n=… s=… c=…>: Tern's 24×24 line icons, stroke 1.6
pub fn icon(name: &str, size: f32, color: Hsla) -> gpui_kit::Svg {
    svg().path(SharedString::from(format!("tern/{name}.svg"))).size(px(size)).flex_none().text_color(color)
}

/// The Claude mascot drawn as pixel blocks (body, eyes, arms, four legs), like ClaudeMark in ui.tsx.
pub fn claude_mark(s: f32, dim: Option<Hsla>) -> AnyElement {
    let k = s / 20.0; let c: Hsla = dim.unwrap_or_else(|| gpui_kit::rgb(0xd97757).into());
    let eye: Hsla = gpui_kit::rgb(0x1a1410).into();
    let r = |x: f32, y: f32, w: f32, h: f32, col: Hsla| div().absolute().left(px(x * k)).top(px(y * k)).w(px(w * k)).h(px(h * k)).bg(col);
    div().relative().w(px(s)).h(px(s * 0.8)).flex_none()
        .child(r(3., 1., 14., 9., c)).child(r(1., 4., 2., 3., c)).child(r(17., 4., 2., 3., c))
        .child(r(4., 10., 2., 4., c)).child(r(8., 10., 2., 4., c)).child(r(10., 10., 2., 4., c)).child(r(14., 10., 2., 4., c))
        .child(r(6., 4., 2., 2., eye)).child(r(12., 4., 2., 2., eye))
        .into_any_element()
}

pub fn kbd(t: &Theme, text: impl Into<SharedString>) -> gpui_kit::Div {
    div().px(px(6.)).py(px(2.)).rounded(px(6.)).bg(t.chip).border_1().border_color(t.bd2).text_color(t.mu).text_size(px(12.)).font_weight(gpui_kit::FontWeight::MEDIUM).font_family(SANS).child(text.into())
}

/// .chip: 28px high, radius 8, chip background, muted text, 13px medium
pub fn chip(t: &Theme) -> gpui_kit::Div {
    div().cursor_pointer().h(px(28.)).px(px(10.)).rounded(px(8.)).bg(t.chip).text_color(t.mu).text_size(px(13.)).font_weight(gpui_kit::FontWeight::MEDIUM).flex().items_center().gap(px(6.)).flex_none()
}
/// .iconbtn: 32×32, radius 10, muted
pub fn iconbtn(t: &Theme) -> gpui_kit::Div { div().cursor_pointer().size(px(32.)).rounded(px(10.)).text_color(t.mu).flex().items_center().justify_center().flex_none() }
/// .primary: clay button
pub fn primary(t: &Theme) -> gpui_kit::Div { div().cursor_pointer().h(px(28.)).px(px(12.)).rounded(px(8.)).bg(t.clay).text_color(t.on_clay).text_size(px(13.)).font_weight(gpui_kit::FontWeight::SEMIBOLD).flex().items_center().justify_center().flex_none() }
/// .ghost: outlined button
pub fn ghost(t: &Theme) -> gpui_kit::Div { div().cursor_pointer().h(px(28.)).px(px(12.)).rounded(px(8.)).border_1().border_color(t.bd2).text_color(t.tx).text_size(px(13.)).font_weight(gpui_kit::FontWeight::MEDIUM).flex().items_center().justify_center().flex_none() }
/// .island: a panel
pub fn island(t: &Theme) -> gpui_kit::Div { div().bg(t.island).border_1().border_color(t.bd).rounded(px(14.)).flex().flex_col().min_w_0().min_h_0().overflow_hidden() }

// (0.18.1) Spinners and pulsing dots are moved by the window itself (GPUI's timed transformations): the picture on
// screen turns, and nothing of Tern is built again for it. (Before, a clock of Tern's redrew the whole window 60 times a
// second while one was on screen: a running tab alone took more than one core.) They do not move with Reduce Motion, and
// a hidden or minimized window draws no frames at all.
/// Steps a second of a spinner while nothing else changes.
const SPIN_FPS: f32 = 20.;
fn moving(x: gpui_kit::TimedTransformation) -> gpui_kit::TimedTransformation {
    // (measuring: with no limit, so the numbers never depend on this)
    #[cfg(feature = "measure")] { if std::env::var("TERN_SPIN_FULL").is_ok() { return x } }
    x.with_max_fps(SPIN_FPS)
}
/// .spin: the clay ring that turns while Claude works
pub fn spin(size: f32, color: Hsla) -> impl IntoElement {
    #[cfg(test)] MOVING.with(|m| m.set(m.get() + 1));
    icon("spin", size, color).with_timed_transformation(moving(gpui_kit::TimedTransformation::rotation(std::time::Duration::from_millis(1000), gpui_kit::Transformation::default())))
}
/// .pulse: a dot that breathes (working / waiting)
pub fn pulse(color: Hsla) -> impl IntoElement {
    #[cfg(test)] MOVING.with(|m| m.set(m.get() + 1));
    let full = gpui_kit::Transformation::default();
    icon("dot", 7., color).with_timed_transformation(moving(gpui_kit::TimedTransformation::new(std::time::Duration::from_millis(1600)).from(full).to(full.with_alpha(0.35)).alternate()))
}
#[cfg(test)]
thread_local! { /// Spinners and pulses built so far.
    pub static MOVING: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }

// (0.18.1) A time that runs ("3.4s", "12s", "1m 4s") changes at known moments: the view it is in is drawn again when it does, and
// only that view. Whoever draws one says so (`clock`); shell.rs asks which are due (`clocks_due`).
thread_local! {
    static DRAWING: std::cell::Cell<Option<gpui_kit::EntityId>> = const { std::cell::Cell::new(None) };
    static CLOCKS: std::cell::RefCell<std::collections::HashMap<gpui_kit::EntityId, u64>> = Default::default();
}
/// The view being drawn now (each view of Tern says so first): its clocks start afresh.
pub fn drawing(view: gpui_kit::EntityId) { DRAWING.with(|d| d.set(Some(view))); CLOCKS.with(|c| { c.borrow_mut().remove(&view); }); }
/// The view being drawn shows the time since `t0` (ms), in steps of `step` ms: it changes at the next one.
pub fn clock(t0: u64, step: u64) {
    let now = crate::core::claude::now_ms();
    let next = t0 + (now.saturating_sub(t0) / step + 1) * step;
    if let Some(v) = DRAWING.with(|d| d.get()) { CLOCKS.with(|c| { let mut c = c.borrow_mut(); let e = c.entry(v).or_insert(next); *e = (*e).min(next); }); }
}
/// A time that runs is on screen (tests).
#[cfg(test)] pub fn clock_shown() -> bool { CLOCKS.with(|c| !c.borrow().is_empty()) }
/// The views whose shown time changes now, and in how many ms to ask again.
pub fn clocks_due(now: u64) -> (Vec<gpui_kit::EntityId>, u64) {
    CLOCKS.with(|c| { let mut c = c.borrow_mut();
        let due: Vec<_> = c.iter().filter(|(_, at)| **at <= now).map(|(v, _)| *v).collect();
        for v in &due { c.remove(v); }
        (due, c.values().min().map(|at| at - now).unwrap_or(250).clamp(20, 250)) })
}
/// .sdot
pub fn sdot(color: Hsla) -> gpui_kit::Div { div().size(px(7.)).rounded(px(4.)).bg(color).flex_none() }

#[cfg(test)]
thread_local! { /// (in order of their names: a test that looks for one by a part of its name finds the same one every time)
    pub static PROBES: std::cell::RefCell<std::collections::BTreeMap<String, gpui_kit::Bounds<gpui_kit::Pixels>>> = Default::default(); }
/// In UI tests, records where an element was drawn (its parent's bounds) under a name; nothing in the app.
#[allow(unused_variables)]
pub fn probe(name: impl Into<String>) -> gpui_kit::AnyElement {
    #[cfg(test)] { let n = name.into(); return gpui_kit::canvas(move |b, _, _| { PROBES.with(|p| p.borrow_mut().insert(n.clone(), b)); }, |_, _, _, _| {}).absolute().inset_0().into_any_element() }
    // out of the flow like the test version: an in-flow empty div took a gap in rows and pushed their content aside
    #[cfg(not(test))] { let _ = name; div().absolute().into_any_element() }
}

/// (tests) `probe` for an element that knows its own place.
#[cfg(test)] pub fn probe_at(name: &str, at: gpui_kit::Bounds<gpui_kit::Pixels>) { PROBES.with(|p| p.borrow_mut().insert(name.to_string(), at)); }

/// The chat's font (Settings → Chat font), like today's --chat-font: system sans, New York serif, or the code font.
pub fn chat_font(setting: &str) -> &'static str { match setting { "mono" => crate::theme::MONO, "serif" => "New York", _ => ".SystemUIFont" } }

#[cfg(test)]
mod clock_tests {
    use super::*;
    /// A time on screen asks for its own view once a second, and nothing asks when none is shown.
    #[test]
    fn a_running_time_redraws_its_view_once_a_second() {
        CLOCKS.with(|c| c.borrow_mut().clear());
        let v = gpui_kit::EntityId::from(7u64);
        let now = crate::core::claude::now_ms();
        assert!(clocks_due(now).0.is_empty(), "no time shown, nothing to redraw");
        drawing(v); clock(now - 3_400, 1000); clock(now - 9_100, 1000);
        assert!(clocks_due(now + 10).0.is_empty(), "not before the next full second");
        assert_eq!(clocks_due(now + 650).0, vec![v], "the first of its times that changes");
        assert!(clocks_due(now + 5_000).0.is_empty(), "once, until it is drawn again");
        drawing(v); clock(now, 1000); drawing(v);
        assert!(clocks_due(now + 5_000).0.is_empty(), "drawn again without a time: no more redraws");
    }
}

/// (0.10.1) A menu or card opened at a point (a right-click, a ⋯): drawn above everything and kept inside the window.
/// Near the bottom or the right edge it moves up or left instead of running off the screen (the file tree's menu lost
/// its last items there). The body should scroll when it is taller than the window: `popup_max_h()`.
pub fn popup_at(at: gpui_kit::Point<gpui_kit::Pixels>, body: impl gpui_kit::IntoElement) -> gpui_kit::AnyElement {
    use gpui_kit::{IntoElement, ParentElement};
    gpui_kit::deferred(gpui_kit::anchored().position(at).snap_to_window_with_margin(gpui_kit::Edges::all(px(8.))).child(body)).with_priority(2).into_any_element()
}
/// A column that scrolls and can be long (changed files, problems, tables, variables): only the rows in view are built,
/// however many there are. `n` rows of about `row_h`. It is as high as its rows, up to the box it is in (`max_h` on
/// a flex column around it; on the list itself that column would be laid out as high as all the rows). The row you were at stays when rows come or go; when it is gone itself, the nearest one shows.
/// `.selected(row)`: a list with a selection scrolls to it when the keys move it, when typing
/// changes the list, and when the list opens.
pub fn long_column(id: impl Into<gpui_kit::ElementId>, n: usize, row_h: f32, row: impl FnMut(usize, &mut gpui_kit::Window, &mut gpui_kit::App) -> AnyElement + 'static, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) -> LongColumn {
    let id = id.into(); #[cfg(test)] let name = format!("list:{id}");
    let st = window.use_keyed_state(id, cx, |_, _| Long { list: gpui_kit::ListState::new(0, gpui_kit::ListAlignment::Top, px(200.)), sel: Default::default(), typed: Default::default(), follows: Default::default() });
    let Long { list: st, sel, typed, follows } = st.read(cx).clone();
    let had = st.item_count();
    if had != n {
        if n > had {
            // (rows that come at the end leave the place where it is; the toolkit moves an empty list's to its end)
            let at = st.logical_scroll_top(); st.splice(had..had, n - had);
            if at.item_ix >= had && !st.is_following_tail() { st.scroll_to(gpui_kit::ListOffset { item_ix: had, offset_in_item: px(0.) }); }
        } else { st.splice(n..had, 0); }
        // (rows seen before keep their height, new ones are about `row_h` until seen)
        let _ = st.clone().with_uniform_item_height(px(row_h));
    }
    #[cfg(test)] let row = { let mut row = row; move |i: usize, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| { LONG_ROWS.with(|c| c.set(c.get() + 1)); row(i, window, cx) } };
    LongColumn { list: gpui_kit::list(st.clone(), row).with_sizing_behavior(gpui_kit::ListSizingBehavior::Infer), st, row_h: px(row_h), sel, typed, follows, changed: had != n, show: None, #[cfg(test)] name }
}
/// A long column told as its items: `row` draws one of them when it comes into view.
pub fn long_rows<T: 'static>(id: impl Into<gpui_kit::ElementId>, items: Vec<T>, row_h: f32, row: impl Fn(&mut crate::ui::shell::Workspace, usize, &T, &mut gpui_kit::Window, &mut gpui_kit::Context<crate::ui::shell::Workspace>) -> AnyElement + 'static, window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<crate::ui::shell::Workspace>) -> LongColumn {
    let n = items.len();
    long_column(id, n, row_h, cx.processor(move |w: &mut crate::ui::shell::Workspace, i: usize, window, cx| match items.get(i) { Some(x) => row(w, i, x, window, cx), None => div().into_any_element() }), window, cx)
}
/// Rows wider than a narrow window (a table's columns, containers): the box scrolls them sideways, the list up and down.
pub fn wide_box(id: &'static str, width: f32, rows: impl gpui_kit::IntoElement) -> AnyElement {
    use gpui_kit::prelude::*;
    div().id(id).flex_1().min_h_0().w_full().overflow_x_scroll().restrict_scroll_to_axis().child(div().h_full().min_w_full().w(px(width)).child(rows)).into_any_element()
}
/// Something built for the width it gets (how many cards fit beside each other): `build` is asked once the place is known.
pub fn by_width(build: impl FnOnce(gpui_kit::Pixels, &mut gpui_kit::Window, &mut gpui_kit::App) -> AnyElement + 'static) -> gpui_kit::Canvas<AnyElement> {
    gpui_kit::canvas(move |at, window, cx| { let mut e = build(at.size.width, window, cx); e.prepaint_as_root(at.origin, at.size.into(), window, cx); e }, |_, mut e, window, cx| e.paint(window, cx))
}
/// What a long column keeps between drawings: the toolkit's list, the selected row it last showed, and the rows with a
/// text field.
#[derive(Clone)]
struct Long { list: gpui_kit::ListState, sel: std::rc::Rc<std::cell::Cell<Option<usize>>>, typed: std::rc::Rc<std::cell::RefCell<Vec<(usize, gpui_kit::FocusHandle)>>>, follows: std::rc::Rc<std::cell::Cell<bool>> }
thread_local! { /// The wheel or the trackpad was used after the last key. (The toolkit counts them as no input.)
    static SCROLLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// A key was pressed: the lists follow the keyboard again.
pub fn key_pressed() { SCROLLED.with(|s| s.set(false)); }
#[cfg(test)] thread_local! { /// How many rows of long columns were built.
    pub static LONG_ROWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
/// The toolkit's list, which forgets the height of the rows not in view when its width changes (also the first time it
/// is laid out), and then ends where its last drawn row does. They are told again at once.
pub struct LongColumn { list: gpui_kit::List, st: gpui_kit::ListState, row_h: gpui_kit::Pixels, sel: std::rc::Rc<std::cell::Cell<Option<usize>>>, typed: std::rc::Rc<std::cell::RefCell<Vec<(usize, gpui_kit::FocusHandle)>>>, follows: std::rc::Rc<std::cell::Cell<bool>>, changed: bool, show: Option<usize>, #[cfg(test)] name: String }
impl LongColumn {
    /// The selected row. The pointer over a row selects it too, and that never scrolls the list under the pointer.
    pub fn selected(mut self, i: usize, window: &gpui_kit::Window) -> Self {
        let was = self.sel.replace(Some(i));
        let (moved, keys) = (was != Some(i), window.last_input_was_keyboard() && !SCROLLED.with(|s| s.get()));
        // (typing in its field changes the list and starts at the first row again, from a keyboard on the screen too)
        if i < self.st.item_count() && (was.is_none() || moved && self.changed || (moved || self.changed) && keys) { self.show = Some(i); }
        self
    }
    /// The rows with text fields (a row with several is named once for each): one with the keyboard keeps it while it
    /// is scrolled out of view.
    pub fn typed_in(self, rows: &[(usize, gpui_kit::FocusHandle)], window: &gpui_kit::Window) -> Self {
        // (the toolkit's list knows one field of a row: the one with the keyboard)
        let mut one: Vec<(usize, gpui_kit::FocusHandle)> = vec![];
        for (i, f) in rows { match one.iter_mut().find(|r| r.0 == *i) { Some(r) => if f.is_focused(window) { r.1 = f.clone(); }, None => one.push((*i, f.clone())) } }
        if self.changed || *self.typed.borrow() != one {
            let was = self.typed.replace(one.clone());
            let (n, at) = (self.st.item_count(), self.st.logical_scroll_top());
            // only the rows it changes for: the others keep the height they were seen with
            let of = |v: &[(usize, gpui_kit::FocusHandle)], i: usize| v.iter().find(|r| r.0 == i).map(|r| r.1.clone());
            let mut at_rows: Vec<usize> = was.iter().chain(&one).map(|r| r.0).filter(|i| *i < n).collect(); at_rows.sort_unstable(); at_rows.dedup();
            for i in at_rows { let now = of(&one, i); if of(&was, i) != now || self.changed { self.st.splice_focusable(i..i + 1, [now]); } }
            let _ = self.st.clone().with_uniform_item_height(self.row_h);
            self.st.scroll_to(at);
        }
        self
    }
    /// Stays at its end as rows come, until the person scrolls up.
    pub fn at_end(self) -> Self { if !self.follows.replace(true) { self.st.set_follow_mode(gpui_kit::FollowMode::Tail); } self }
}
impl LongColumn {
    fn lay(&mut self, id: Option<&gpui_kit::GlobalElementId>, ins: Option<&gpui_kit::InspectorElementId>, at: gpui_kit::Bounds<gpui_kit::Pixels>, rl: &mut <gpui_kit::List as gpui_kit::Element>::RequestLayoutState, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) -> <gpui_kit::List as gpui_kit::Element>::PrepaintState {
        use gpui_kit::Element as _;
        let was = self.st.viewport_bounds().size.width;
        let r = self.list.prepaint(id, ins, at, rl, window, cx);
        if was != at.size.width { let _ = self.st.clone().with_uniform_item_height(self.row_h); }
        r
    }
}
impl gpui_kit::Styled for LongColumn { fn style(&mut self) -> &mut gpui_kit::StyleRefinement { self.list.style() } }
impl gpui_kit::Element for LongColumn {
    type RequestLayoutState = <gpui_kit::List as gpui_kit::Element>::RequestLayoutState;
    type PrepaintState = <gpui_kit::List as gpui_kit::Element>::PrepaintState;
    fn id(&self) -> Option<gpui_kit::ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, id: Option<&gpui_kit::GlobalElementId>, ins: Option<&gpui_kit::InspectorElementId>, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) -> (gpui_kit::LayoutId, Self::RequestLayoutState) { self.list.request_layout(id, ins, window, cx) }
    fn prepaint(&mut self, id: Option<&gpui_kit::GlobalElementId>, ins: Option<&gpui_kit::InspectorElementId>, at: gpui_kit::Bounds<gpui_kit::Pixels>, rl: &mut Self::RequestLayoutState, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) -> Self::PrepaintState {
        #[cfg(test)] PROBES.with(|p| p.borrow_mut().insert(self.name.clone(), at));
        // the row to show may be far from the rows built, whose heights are known: closer with each try, there at once
        // when all are alike (a try leaves nothing behind in the window)
        if let Some(i) = self.show.take() { for _ in 0..4 {
            #[cfg(test)] let was = PROBES.with(|p| p.borrow().clone());
            let _ = window.transact(|window| { self.lay(id, ins, at, rl, window, cx); Err::<(), ()>(()) });
            #[cfg(test)] PROBES.with(|p| *p.borrow_mut() = was);
            // (16: the room a list has at its ends, which the list leaves out of a row's place)
            if self.st.bounds_for_item(i).is_some_and(|b| b.top() >= at.top() && b.bottom() + px(16.) <= at.bottom()) { break }
            let from = self.st.logical_scroll_top();
            self.st.scroll_to_reveal_item(i);
            let to = self.st.logical_scroll_top();
            if (from.item_ix, from.offset_in_item) == (to.item_ix, to.offset_in_item) { break }
        } }
        self.lay(id, ins, at, rl, window, cx)
    }
    fn paint(&mut self, id: Option<&gpui_kit::GlobalElementId>, ins: Option<&gpui_kit::InspectorElementId>, at: gpui_kit::Bounds<gpui_kit::Pixels>, rl: &mut Self::RequestLayoutState, pp: &mut Self::PrepaintState, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
        window.on_mouse_event(|_: &gpui_kit::ScrollWheelEvent, _, _, _| SCROLLED.with(|s| s.set(true)));
        self.list.paint(id, ins, at, rl, pp, window, cx)
    }
}
/// The most height a popup opened at a point may take: the window's, less a margin.
pub fn popup_max_h() -> gpui_kit::Pixels { crate::ui::overlays::ov_max(4000.) }
