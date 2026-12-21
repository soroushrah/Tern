//! (0.14.2) How a tab looks while tabs are sorted by dragging: the one drawing path every bar's tabs take (the project
//! bar, file tabs, sessions, terminals, databases, web pages, the rail and the tabs of a window of their own).
//!
//! The standard (Chrome, Safari, VS Code): once a drag starts, the grabbed tab is lifted (a shadow, drawn above the
//! others) and follows the pointer along its bar, kept inside the bar; the other tabs slide aside, smoothly, to show
//! where it lands; let go, it settles into its place. Tern's drag (`ui::drag`, `InBar { p }`) says where the tab is
//! wanted; `Lift` wraps each tab and, at the moment GPUI knows where layout put it, draws it shifted: the lifted one to
//! the pointer, the others from where they were drawn last towards their new place. Their real places are what the
//! drag's hit-tests read (`Wins::geo`); where each was drawn is recorded too ("drawn:<key>", for tests).
//! Nothing slow happens here: only arithmetic on the bounds GPUI gives.
use crate::ui::wins::Geo;
use gpui_kit::{point, px, AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels, Point, Window};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long a tab takes to slide to its new place (Chrome's tab animations are about this). Tests draw no slides
/// (`slide_time`): what they check never depends on the clock of the machine running them.
pub const SLIDE: Duration = Duration::from_millis(150);
pub fn slide_time() -> Duration { if cfg!(test) { Duration::ZERO } else { SLIDE } }

/// (0.15.0) The size of a tab in a row (every bar, `Workspace::bar_tab`): its own width up to `TAB_MAX` (Chrome's
/// standard tab is 240 wide); a full bar shrinks its tabs down to `TAB_MIN` (VS Code's "shrink" tabs stop at 80), their
/// titles cut with "…"; then the bar scrolls (`Workspace::tab_bar`).
pub const TAB_MAX: f32 = 240.;
pub const TAB_MIN: f32 = 80.;
/// A press held this long without moving is a long press (a finger's hover: the tab's tooltip shows); the tooltip
/// stays this long after it ends (Android's tooltips do the same).
pub const HOLD: Duration = Duration::from_millis(500);
pub const HOLD_AFTER: Duration = Duration::from_millis(1500);
/// A tab pressed and held: where (window, tab key), its full title, the pointer then, when; its tooltip once shown.
#[derive(Clone)]
pub struct Held { pub win: u64, pub key: String, pub tip: gpui_kit::SharedString, pub at: crate::ui::desk::DPt, pub t0: Instant, pub view: Option<gpui_kit::AnyView> }
/// A tab's tooltip: its full title (gpui-component's tooltip, as every tooltip in Tern). The probe ("tabtip:<title>")
/// lets tests see which one shows.
pub fn tip_tooltip(tip: &gpui_kit::SharedString) -> gpui_component::tooltip::Tooltip {
    let tip = tip.clone();
    gpui_component::tooltip::Tooltip::element(move |_, _| { use gpui_kit::{ParentElement, Styled}; gpui_kit::div().relative().max_w(px(480.)).child(crate::ui::kit::probe(format!("tabtip:{tip}"))).child(tip.clone()) })
}
pub fn tip_view(tip: &gpui_kit::SharedString, window: &mut Window, cx: &mut App) -> gpui_kit::AnyView { tip_tooltip(tip).build(window, cx) }

/// The direction a bar's tabs are laid out (rules as data: the rail is a column, every other bar a row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis { Row, Column }
pub fn axis_of(bar: &str) -> Axis { if bar == "view" { Axis::Column } else { Axis::Row } }

/// The tab lifted now, in the window drawing it: which, where its top left is wanted (window-local, the pointer's),
/// and its bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Lifted { pub win: u64, pub bar: String, pub kind: String, pub id: String, pub at: Point<Pixels> }

/// A tab sliding to a new place: the offset it started from, when.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide { pub from: Point<Pixels>, pub t0: Instant }
/// What each tab was last frame, relative to its bar (a bar that moves as a whole, scrolled or laid out again, slides
/// nothing): its place, where it was drawn, its slide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Was { pub place: Point<Pixels>, pub drawn: Point<Pixels>, pub slide: Option<Slide> }
pub type Slides = Rc<RefCell<HashMap<(u64, String), Was>>>;
pub fn slides() -> Slides { Rc::default() }

/// How this tab is drawn this frame.
#[derive(Clone, Debug)]
pub enum Look {
    /// in its place (`slide`: its bar is the one a tab is sorted in, or was a moment ago: a new place in the bar slides)
    Rest { slide: bool },
    /// lifted: its top left wanted at `at`, kept inside its bar along `axis`
    Up { at: Point<Pixels>, axis: Axis },
}

/// A tab of a bar, as it is drawn: layout is the tab's own (this element takes no room of its own).
/// (`bar`: its bar's key in `geo`, read as the tab is placed: the bar records its place just before its tabs, in the
/// same frame)
pub struct Lift { child: Option<AnyElement>, win: u64, key: String, bar: String, look: Look, geo: Geo, slides: Slides }
pub fn lift(child: AnyElement, win: u64, key: String, bar: String, look: Look, geo: Geo, slides: Slides) -> Lift { Lift { child: Some(child), win, key, bar, look, geo, slides } }

/// Where a lifted tab goes: `at` along the axis, clamped so the tab stays inside the bar; across it, its own place.
pub fn lifted_origin(tab: Bounds<Pixels>, at: Point<Pixels>, bar: Option<Bounds<Pixels>>, axis: Axis) -> Point<Pixels> {
    let clamp = |v: Pixels, lo: Pixels, hi: Pixels| if hi < lo { lo } else { v.max(lo).min(hi) };
    match axis {
        Axis::Row => point(bar.map(|b| clamp(at.x, b.origin.x, b.origin.x + b.size.width - tab.size.width)).unwrap_or(at.x), tab.origin.y),
        Axis::Column => point(tab.origin.x, bar.map(|b| clamp(at.y, b.origin.y, b.origin.y + b.size.height - tab.size.height)).unwrap_or(at.y)),
    }
}
/// How far along its slide a tab is (0 → 1), eased out as macOS animations are.
fn eased(t0: Instant, now: Instant, dur: Duration) -> f32 { if dur.is_zero() { return 1. } let t = (now.saturating_duration_since(t0).as_secs_f32() / dur.as_secs_f32()).min(1.); 1. - (1. - t) * (1. - t) }
/// (Pure: tested.) A tab at rest this frame, at `place` in its bar: how far from its place it is drawn, and its slide.
/// It slides only when its place in the bar changed, or it was drawn elsewhere and is not sliding (let go after being
/// lifted), from where it was drawn last; a slide goes on to its end.
pub fn rest_offset(was: Option<Was>, place: Point<Pixels>, now: Instant, dur: Duration) -> (Point<Pixels>, Option<Slide>) {
    let slide = match was {
        Some(w) if w.place != place || (w.slide.is_none() && w.drawn != place) => Some(Slide { from: w.drawn - place, t0: now }),
        Some(w) => w.slide,
        None => None,
    };
    match slide {
        Some(s) if now.saturating_duration_since(s.t0) < dur => { let f = 1. - eased(s.t0, now, dur); (point(s.from.x * f, s.from.y * f), Some(s)) }
        _ => (point(px(0.), px(0.)), None),
    }
}

impl Element for Lift {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.as_mut().expect("a tab").request_layout(window, cx), ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let k = (self.win, self.key.clone());
        // its real place: what the drag's hit-tests read
        self.geo.borrow_mut().insert(k.clone(), bounds);
        let now = Instant::now();
        let was = self.slides.borrow().get(&k).copied();
        // (places relative to the bar: only a new place in it slides)
        let bar = self.geo.borrow().get(&(self.win, self.bar.clone())).copied();
        let base = bar.map(|b| b.origin).unwrap_or_default();
        let place = bounds.origin - base;
        let (off, slide) = match &self.look {
            Look::Up { at, axis } => (lifted_origin(bounds, *at, bar, *axis) - bounds.origin, None),
            Look::Rest { slide: false } => (point(px(0.), px(0.)), None),
            Look::Rest { slide: true } => rest_offset(was, place, now, slide_time()),
        };
        if slide.is_some() { window.request_animation_frame(); }
        let drawn = bounds.origin + off;
        self.geo.borrow_mut().insert((self.win, format!("drawn:{}", self.key)), Bounds { origin: drawn, size: bounds.size });
        match self.look { Look::Rest { slide: false } => { self.slides.borrow_mut().remove(&k); } _ => { self.slides.borrow_mut().insert(k, Was { place, drawn: drawn - base, slide }); } }
        let mut child = self.child.take().expect("a tab");
        if matches!(self.look, Look::Up { .. }) {
            // lifted: drawn after the rest of the window, so it passes over its neighbours (still inside the bar's clip)
            let at = window.element_offset() + off;
            let mask = window.content_mask();
            window.defer_draw(child, at, 1, Some(mask));
        } else {
            window.with_element_offset(off, |window| { child.prepaint(window, cx); });
            self.child = Some(child);
        }
    }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        if let Some(c) = self.child.as_mut() { c.paint(window, cx); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;
    fn b(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> { Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) } }
    /// The lifted tab is under the pointer along its bar, never outside it; across the bar it stays in its row.
    #[test]
    fn a_lifted_tab_stays_in_its_bar() {
        let bar = Some(b(100., 10., 400., 30.));
        let tab = b(150., 12., 80., 26.);
        assert_eq!(lifted_origin(tab, point(px(260.), px(90.)), bar, Axis::Row), point(px(260.), px(12.)), "follows along, not down");
        assert_eq!(lifted_origin(tab, point(px(40.), px(12.)), bar, Axis::Row), point(px(100.), px(12.)), "kept at the bar's start");
        assert_eq!(lifted_origin(tab, point(px(480.), px(12.)), bar, Axis::Row), point(px(420.), px(12.)), "and its end");
        let rail = Some(b(0., 40., 44., 300.));
        assert_eq!(lifted_origin(b(6., 100., 32., 32.), point(px(90.), px(200.)), rail, Axis::Column), point(px(6.), px(200.)), "the rail: up and down");
        assert_eq!(axis_of("view"), Axis::Column); assert_eq!(axis_of("file"), Axis::Row);
    }
    /// (the regression review) A scrolled bar is where it is seen: its canvas, drawn shifted by the scroll, is put back
    /// at the clip's start, so the lifted tab is kept inside the visible bar and the drag finds the bar under the
    /// pointer; a bar inside its clip is left as it is.
    #[test]
    fn a_scrolled_bar_is_where_it_is_seen() {
        let clip = b(100., 10., 400., 30.);
        assert_eq!(crate::ui::wins::bar_seen(b(-140., 10., 400., 30.), clip), b(100., 10., 400., 30.), "scrolled by 240");
        assert_eq!(crate::ui::wins::bar_seen(b(120., 12., 300., 26.), b(0., 0., 1440., 900.)), b(120., 12., 300., 26.), "not scrolled");
    }
    /// The others slide aside: a tab whose place in its bar changed is drawn from where it was, eased out to its new
    /// place; one let go after being lifted slides from under the pointer; nothing else moves.
    #[test]
    fn the_other_tabs_slide_aside() {
        let p = |x: f32| point(px(x), px(0.));
        let t0 = Instant::now();
        let d = Duration::from_millis(150);
        assert_eq!(rest_offset(None, p(100.), t0, d), (p(0.), None), "first seen: in its place");
        let still = Was { place: p(100.), drawn: p(100.), slide: None };
        assert_eq!(rest_offset(Some(still), p(100.), t0, d), (p(0.), None), "same place: no slide");
        // its neighbour took its place: it is now 80 to the right; drawn where it was, then eased to its place
        let (off, s) = rest_offset(Some(still), p(180.), t0, d);
        assert_eq!(off, p(-80.)); let s = s.expect("sliding");
        let mid = Was { place: p(180.), drawn: p(180.) + off, slide: Some(s) };
        let (off2, s2) = rest_offset(Some(mid), p(180.), t0 + Duration::from_millis(75), d);
        assert!(off2.x > px(-80.) && off2.x < px(-15.), "half way, eased: {off2:?}"); assert_eq!(s2, Some(s));
        assert_eq!(rest_offset(Some(mid), p(180.), t0 + d, d), (p(0.), None), "done: in its place");
        // let go after being lifted (drawn at 260, its place 180): it slides from under the pointer
        let lifted = Was { place: p(180.), drawn: p(260.), slide: None };
        assert_eq!(rest_offset(Some(lifted), p(180.), t0, d).0, p(80.));
        // no time to slide (tests): straight to its place
        assert_eq!(rest_offset(Some(lifted), p(180.), t0, Duration::ZERO), (p(0.), None));
    }
}
