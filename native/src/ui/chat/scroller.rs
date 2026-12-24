//! The conversation's scrolling list: a virtual list (only rows near the view are drawn, so a long chat scrolls as fast
//! as a short one), with one addition a chat needs. A text selection lives on the rows that are drawn: in GPUI's list a
//! row that scrolls out of view is no longer drawn and takes the selection with it. Here, while text is selected, the
//! rows from the selection's ends to the view stay drawn (out of sight), so a selection survives scrolling: scroll far
//! and shift-click, or drag past an edge and keep going, and the copy has every message between. With nothing selected
//! only the view is drawn again.
use std::{cell::Cell, ops::Range, rc::Rc};

use gpui_component::{button::{Button, ButtonVariants as _}, scroll::ScrollableElement as _, IconName};
use gpui_kit::{div, prelude::*, px, AnyElement, App, Context, ElementId, MouseButton, SharedString, Window};

use super::vlist::{list, FollowMode, ListAlignment, ListOffset, ListState};

/// What the list measures beyond the view in each direction.
const NEAR: gpui_kit::Pixels = px(400.);

pub struct ChatScrollerState {
    list: ListState,
    /// the rows a selection's ends are in: where it was pressed (without shift), and where it was last released or
    /// shift-clicked
    ends: Rc<Cell<Option<(usize, usize)>>>,
    keep: Option<Range<usize>>,
    /// a selection is being dragged (the button is down since a press on a row)
    dragging: Rc<Cell<bool>>,
    /// where the pointer really is (the scroll events a drag sends move GPUI's idea of it to inside the list), and
    /// whether the move being handled is our own echo of it
    pointer: Rc<Cell<Option<gpui_kit::Point<gpui_kit::Pixels>>>>,
    echo: Rc<Cell<bool>>,
}

/// It scrolled by itself (to a message, to the end, by the wheel's bounce), or keeps other rows drawn: the conversation's
/// view (`ChatList`) is drawn again. (A splice is made while it is being drawn.)
pub struct Moved;
impl gpui_kit::EventEmitter<Moved> for ChatScrollerState {}
impl ChatScrollerState {
    pub fn new(count: usize, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(count, ListAlignment::Top, NEAR);
        list.set_follow_mode(FollowMode::Tail);
        let me = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| { let me = me.clone(); cx.defer(move |cx| { let _ = me.update(cx, |_, cx| cx.notify()); }); });
        Self { list, ends: Rc::new(Cell::new(None)), keep: None, dragging: Rc::new(Cell::new(false)), pointer: Rc::new(Cell::new(None)), echo: Rc::new(Cell::new(false)) }
    }
    /// After each drawing and each scroll step: keep the selection's rows drawn while there is a selection.
    fn check(&mut self, selecting: bool, cx: &mut Context<Self>) {
        let n = self.list.item_count();
        let keep = match (selecting, self.ends.get()) {
            (true, Some((a, b))) if n > 0 => Some(a.min(b).min(n - 1)..a.max(b).min(n - 1) + 1),
            _ => None,
        };
        if keep != self.keep {
            self.keep = keep.clone(); self.list.set_keep(keep);
            cx.emit(Moved);
        }
    }
    /// Which rows are ready to be measured (see `rows::row_ready`).
    pub fn set_ready(&self, ready: impl Fn(usize, &App) -> bool + 'static) { self.list.set_item_measurement_readiness(ready); }
    #[cfg(test)] pub fn kept(&self) -> Option<Range<usize>> { self.keep.clone() }
    pub fn item_count(&self) -> usize { self.list.item_count() }
    pub fn logical_scroll_top(&self) -> ListOffset { self.list.logical_scroll_top() }
    pub fn is_scrolled_up(&self) -> bool {
        self.list.max_offset_for_scrollbar().y > px(0.) && !self.list.is_following_tail() && !self.list.is_scrolled_to_end().unwrap_or(false)
    }
    /// The rows changed: a selection's row numbers no longer mean the same rows.
    fn forget(&mut self) { self.ends.set(None); self.keep = None; self.list.set_keep(None); }
    pub fn reset(&mut self, count: usize, cx: &mut Context<Self>) { self.list.reset(count); self.forget(); cx.notify(); }
    /// Rows `old` were replaced by `count` new ones.
    pub fn splice(&mut self, old: Range<usize>, count: usize, cx: &mut Context<Self>) {
        if old.start > old.end || old.end > self.list.item_count() { return }
        self.list.splice(old.clone(), count);
        // a row a selection is in was replaced (rows after it only move when rows are put in before them: not here)
        if self.ends.get().is_some_and(|(a, b)| a.max(b) >= old.start) && count != old.len() { self.forget(); }
        // the last row has room below it, the others do not: a row that stopped or started being last changed height
        let n = self.list.item_count();
        if let Some(last) = n.checked_sub(1) { self.list.remeasure_items(last..last + 1); if let Some(b) = old.start.checked_sub(1).filter(|b| *b != last) { self.list.remeasure_items(b..b + 1); } }
        cx.notify();
    }
    pub fn remeasure(&mut self, cx: &mut Context<Self>) { self.list.remeasure(); cx.notify(); }
    pub fn scroll_to_item(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.list.item_count() { self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.) }); cx.emit(Moved); cx.notify(); }
    }
    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) { self.list.set_follow_mode(FollowMode::Tail); self.list.scroll_to_end(); cx.emit(Moved); cx.notify(); }
}

/// The list with its scrollbar and a button back to the latest message when scrolled up.
pub fn chat_scroller(id: SharedString, state: &gpui_kit::Entity<ChatScrollerState>, jump_label: &'static str, mut row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
    let s = state.read(cx);
    let (l, up, ends, dragging, pointer, echo) = (s.list.clone(), s.is_scrolled_up(), s.ends.clone(), s.dragging.clone(), s.pointer.clone(), s.echo.clone());
    let d1 = dragging.clone();
    let n = l.item_count();
    let rows = list(l.clone(), move |ix, window, cx| {
        let (e1, e2, d) = (ends.clone(), ends.clone(), d1.clone());
        div().w_full().when(ix == 0, |d| d.pt_2()).when(ix + 1 == n, |d| d.pb_2())
            // a press without shift starts a selection here; shift-click or a release moves its other end here
            .on_mouse_down(MouseButton::Left, move |e, _, _| { d.set(true); e1.set(Some(match e1.get() { Some((a, _)) if e.modifiers.shift => (a, ix), _ => (ix, ix) })); })
            .on_mouse_up(MouseButton::Left, move |_, _, _| { if let Some((a, _)) = e2.get() { e2.set(Some((a, ix))); } })
            .child(row(ix, window, cx)).into_any_element()
    }).size_full().min_h_0();
    let st = state.downgrade();
    let viewport = div().id(ElementId::Name(format!("{id}-viewport").into())).size_full().min_h_0().min_w_0()
        .child(gpui_base::ScrollBounce::new(ElementId::Name(format!("{id}-bounce").into()), &l, rows).on_scroll(move |_, cx| { let _ = st.update(cx, |_, cx| { cx.emit(Moved); cx.notify() }); }))
        .vertical_scrollbar(&l);
    // after this drawing, and after every scroll step (the wheel, the trackpad's bounce and a drag past an edge each
    // scroll their own way): keep the selection's rows drawn
    let st = state.downgrade();
    window.defer(cx, move |window, cx| { let sel = gpui_base::TextSelection::has_selection(window, cx); let _ = st.update(cx, |s, cx| s.check(sel, cx)); });
    let st2 = state.downgrade();
    let follow = gpui_kit::canvas(|_, _, _| {}, move |_, _, window, _| {
        let (p1, e1, pointer, echo) = (pointer.clone(), echo.clone(), pointer.clone(), echo.clone());
        window.on_mouse_event(move |e: &gpui_kit::MouseMoveEvent, phase, _, _| { if phase == gpui_kit::DispatchPhase::Capture && !e1.get() { p1.set(Some(e.position)); } });
        let (st, drag) = (st2.clone(), dragging.clone());
        window.on_mouse_event(move |_: &gpui_kit::ScrollEvent, phase, window, cx| {
            // capture: the list's bounce takes scroll events for itself; this runs first and acts after the scroll
            if phase != gpui_kit::DispatchPhase::Capture { return }
            let (st, drag, pointer, echo) = (st.clone(), drag.clone(), pointer.clone(), echo.clone());
            window.defer(cx, move |window, cx| {
                let sel = gpui_base::TextSelection::has_selection(window, cx); let _ = st.update(cx, |s, cx| s.check(sel, cx));
                // a drag held past an edge scrolls the text under a pointer that does not move: tell the selection where
                // the pointer is, so its end follows the text that scrolled under it
                if let (true, Some(at)) = (drag.get(), pointer.get()) {
                    // past an edge, the text at that edge (a point outside every row selects nothing new)
                    let Some(v) = st.upgrade().map(|s| s.read(cx).list.viewport_bounds()) else { return };
                    let at = gpui_kit::point(at.x.clamp(v.left() + px(1.), (v.right() - px(1.)).max(v.left() + px(1.))), at.y.clamp(v.top() + px(1.), (v.bottom() - px(1.)).max(v.top() + px(1.))));
                    // then the real place again: how far out the pointer is sets how fast it scrolls
                    let real = pointer.get().unwrap_or(at);
                    echo.set(true);
                    for p in [at, real] { window.dispatch_event(gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position: p, pressed_button: Some(MouseButton::Left), modifiers: window.modifiers() }), cx); }
                    echo.set(false);
                }
            });
        });
        let drag = dragging.clone();
        window.on_mouse_event(move |e: &gpui_kit::MouseUpEvent, phase, _, _| { if phase == gpui_kit::DispatchPhase::Capture && e.button == MouseButton::Left { drag.set(false); } });
    }).absolute().size_0();
    let st = state.clone();
    div().id(ElementId::Name(id)).relative().size_full().min_h_0().overflow_hidden().child(follow).child(viewport)
        .when(up, |d| d.child(div().absolute().left_0().right_0().bottom(px(12.)).flex().justify_center()
            .child(Button::new("jump-to-latest").secondary().icon(IconName::ArrowDown).tooltip(jump_label).rounded_full()
                .on_click(move |_, _, cx| st.update(cx, |s, cx| s.scroll_to_end(cx))))))
        .into_any_element()
}
