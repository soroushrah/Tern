//! (0.14.1) The desktop: the one coordinate space for Tern's windows, and the only code that asks the OS where windows,
//! displays and the pointer are, or moves a window (plans/design-0.14.1-windows.md §2).
//!
//! Every place in it is a point of the desktop (`DPt`, `DRect`): the main display's top left is 0,0, y goes down
//! (macOS' global display space, flipped). GPUI's own bounds are relative to a window's display and its displays all
//! start at 0,0; they are turned into desktop points here and nowhere else (a test greps for it). Mixing the two put a
//! tab torn off on a second display onto the main one (0.12.0).
//!
//! `Desk` has two sides: `MacDesk` asks AppKit; `FakeDesk` is a desktop for tests (displays in any arrangement, window
//! frames and their order, the pointer and its button, full screen) that moves a window the way macOS does when a
//! window move is handed to it.
use crate::core::store::WinPlace;
use gpui_kit::{App, Bounds, DisplayId, Pixels, Window};
#[cfg(any(test, not(target_os = "macos")))]
use std::cell::RefCell;
#[cfg(any(test, not(target_os = "macos")))]
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A point of the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DPt { pub x: f32, pub y: f32 }
pub fn dpt(x: f32, y: f32) -> DPt { DPt { x, y } }
impl std::ops::Add for DPt { type Output = DPt; fn add(self, o: DPt) -> DPt { dpt(self.x + o.x, self.y + o.y) } }
impl std::ops::Sub for DPt { type Output = DPt; fn sub(self, o: DPt) -> DPt { dpt(self.x - o.x, self.y - o.y) } }
impl DPt {
    /// The window-local point of this desktop point, for a window whose top left is `origin` (0.14.2: also where a
    /// lifted tab is drawn, `Workspace::drag_input`).
    pub fn local_in(self, origin: DPt) -> gpui_kit::Point<Pixels> { gpui_kit::point(gpui_kit::px(self.x - origin.x), gpui_kit::px(self.y - origin.y)) }
    pub fn dist(self, o: DPt) -> f32 { ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt() }
}
/// A rectangle of the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DRect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
pub fn drect(x: f32, y: f32, w: f32, h: f32) -> DRect { DRect { x, y, w, h } }
impl DRect {
    pub fn origin(&self) -> DPt { dpt(self.x, self.y) }
    pub fn contains(&self, p: DPt) -> bool { p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h }
    /// Bigger by `dx` on the left and right and `dy` above and below.
    pub fn grow(&self, dx: f32, dy: f32) -> DRect { drect(self.x - dx, self.y - dy, self.w + 2. * dx, self.h + 2. * dy) }
    pub fn center(&self) -> DPt { dpt(self.x + self.w / 2., self.y + self.h / 2.) }
    /// Window-local bounds (GPUI's) of a window whose top left is `origin`, on the desktop.
    pub fn of_local(origin: DPt, b: Bounds<Pixels>) -> DRect { drect(origin.x + f32::from(b.origin.x), origin.y + f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)) }
    #[cfg(any(test, not(target_os = "macos")))]
    pub fn moved_to(&self, p: DPt) -> DRect { drect(p.x, p.y, self.w, self.h) }
}

/// A display: its id (macOS' display number, GPUI's `DisplayId`), its frame and what it shows (without the menu bar
/// and the Dock).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen { pub id: u64, pub frame: DRect, pub visible: DRect }

/// A Tern window as the desktop knows it: Tern's id and its macOS window (0 in tests).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Native { pub id: u64, pub ns: usize }

/// What Tern asks of the desktop.
pub trait Desk {
    /// The displays, the main one first.
    fn displays(&self) -> Vec<Screen>;
    /// The pointer, independent of any window.
    fn pointer(&self) -> Option<DPt>;
    /// The left button is held now.
    fn button_down(&self) -> bool;
    /// A window's frame (its content: Tern's windows draw under a transparent title bar).
    fn frame(&self, w: Native) -> Option<DRect>;
    /// Of these windows, those seen on the screen now (on the active Space, not minimized), front first.
    fn z_order(&self, all: &[Native]) -> Vec<u64>;
    /// macOS moves the window from now on, with the pointer, until the button is let go (the window got the press;
    /// called while its event is the current one).
    fn begin_move(&self, w: Native, window: &Window);
    /// Put a window's top left here (a window made during a drag follows the pointer).
    fn set_top_left(&self, w: Native, p: DPt);
    /// Half seen (a window carried over a tab bar: the line where it will go shows through it).
    fn see_through(&self, w: Native, on: bool);
    /// In full screen (its own Space).
    fn is_full(&self, w: Native) -> bool;
    /// Over a full-screen window, in its Space (`on`), or an ordinary window again.
    fn over_full(&self, w: Native, on: bool);
    /// Never a native tab of another window (macOS' "Prefer tabs").
    fn no_tabbing(&self, w: Native);
    fn order_front(&self, w: Native);
    fn miniaturize(&self, w: Native, on: bool);
    /// A window was opened (its frame) or closed: the fake keeps its desktop in step; macOS knows by itself.
    fn opened(&self, _w: Native, _frame: DRect, _display: Option<u64>) {}
    fn closed(&self, _id: u64) {}
    /// A window came to the front (activated).
    fn activated(&self, _id: u64) {}
    /// The macOS window of a GPUI window (0 when none).
    fn ns_of(&self, window: &Window) -> usize;
}

/// The desktop Tern runs on: AppKit's, or (tests, Linux) an empty fake one.
pub fn system() -> Rc<dyn Desk> {
    #[cfg(all(target_os = "macos", not(test)))] { Rc::new(mac::MacDesk) }
    #[cfg(not(all(target_os = "macos", not(test))))] { Rc::new(FakeDesk::new(vec![one_display()])) }
}

// ---------------------------------------------------------------------------------------------------- places

/// The display a point is on; between displays, the nearest one.
pub fn screen_of(all: &[Screen], p: DPt) -> Option<Screen> {
    if let Some(s) = all.iter().find(|s| s.frame.contains(p)) { return Some(*s) }
    let dist = |s: &Screen| { let b = s.frame; let dx = (b.x - p.x).max(0.).max(p.x - (b.x + b.w)); let dy = (b.y - p.y).max(0.).max(p.y - (b.y + b.h)); dx * dx + dy * dy };
    all.iter().copied().min_by(|a, b| dist(a).total_cmp(&dist(b)))
}
/// Where a window opens for a top left on the desktop, as GPUI wants it: bounds relative to that display, and the
/// display. `exact`: a window made during a drag opens exactly there, on the pointer's display (it follows the pointer
/// from there); otherwise it is kept inside what the display shows.
pub fn open_bounds(all: &[Screen], at: DPt, w: f32, h: f32, exact: Option<DPt>) -> Option<(Bounds<Pixels>, DisplayId, DRect)> {
    let rp = gpui_kit::px;
    if let Some(p) = exact {
        let s = screen_of(all, p)?;
        let r = drect(at.x, at.y, w, h);
        return Some((Bounds { origin: gpui_kit::point(rp(at.x - s.frame.x), rp(at.y - s.frame.y)), size: gpui_kit::size(rp(w), rp(h)) }, DisplayId::new(s.id), r))
    }
    let s = screen_of(all, at)?;
    let v = s.visible;
    let (w, h) = (w.min(v.w), h.min(v.h));
    let x = at.x.max(v.x).min(v.x + v.w - w);
    let y = at.y.max(v.y).min(v.y + v.h - h);
    Some((Bounds { origin: gpui_kit::point(rp(x - s.frame.x), rp(y - s.frame.y)), size: gpui_kit::size(rp(w), rp(h)) }, DisplayId::new(s.id), drect(x, y, w, h)))
}
/// A window's saved place on its display (by the display's lasting id); a display that is gone: the main one, kept
/// inside it. As GPUI wants it, and whether it was in full screen.
pub fn saved_bounds(cx: &App, pl: &WinPlace) -> Option<(Bounds<Pixels>, DisplayId, bool)> {
    let displays = cx.displays();
    let d = displays.iter().find(|d| d.uuid().ok().map(|u| u.to_string()) == Some(pl.display.clone())).cloned().or_else(|| cx.primary_display())?;
    let vb = d.visible_bounds(); let db = d.bounds();
    let rp = gpui_kit::px;
    let s = gpui_kit::size(rp(pl.w).min(vb.size.width), rp(pl.h).min(vb.size.height));
    let mut o = gpui_kit::point(db.origin.x + rp(pl.x), db.origin.y + rp(pl.y));
    o.x = o.x.max(vb.origin.x).min(vb.origin.x + vb.size.width - s.width);
    o.y = o.y.max(vb.origin.y).min(vb.origin.y + vb.size.height - s.height);
    Some((Bounds { origin: gpui_kit::point(o.x - db.origin.x, o.y - db.origin.y), size: s }, d.id(), pl.full))
}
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
pub fn main_bounds(cx: &App) -> (gpui_kit::WindowBounds, Option<DisplayId>) {
    let rp = gpui_kit::px;
    let def = || (gpui_kit::WindowBounds::Windowed(Bounds::centered(None, gpui_kit::size(rp(1440.), rp(900.)), cx)), None);
    let Some(pl) = crate::core::store::main_window_place() else { return def() };
    let pl = WinPlace { w: pl.w.max(800.), h: pl.h.max(500.), ..pl };
    let Some((r, d, _)) = saved_bounds(cx, &pl) else { return def() };
    (if pl.full { gpui_kit::WindowBounds::Fullscreen(r) } else if pl.max { gpui_kit::WindowBounds::Maximized(r) } else { gpui_kit::WindowBounds::Windowed(r) }, Some(d))
}
/// The middle of the display a window is on, `w`×`h` (at most what it shows), as GPUI wants a window's new size and
/// the desktop wants its top left.
pub fn centered_on(all: &[Screen], frame: DRect, w: f32, h: f32) -> Option<(f32, f32, DPt)> {
    let v = screen_of(all, frame.center())?.visible;
    let (w, h) = (w.min(v.w), h.min(v.h));
    Some((w, h, dpt(v.x + (v.w - w) / 2., v.y + (v.h - h) / 2.)))
}

// ---------------------------------------------------------------------------------------------------- the fake

/// One 1440×900 display with a 25 pt menu bar (the tests' default).
#[cfg(any(test, not(target_os = "macos")))]
pub fn one_display() -> Screen { Screen { id: 1, frame: drect(0., 0., 1440., 900.), visible: drect(0., 25., 1440., 875.) } }

#[cfg(any(test, not(target_os = "macos")))]
#[derive(Default)]
pub struct FakeState {
    pub displays: Vec<Screen>,
    pub frames: HashMap<u64, DRect>,
    /// front first
    pub z: Vec<u64>,
    pub pointer: DPt,
    pub down: bool,
    pub full: HashSet<u64>,
    pub hidden: HashSet<u64>,
    pub see_through: HashSet<u64>,
    pub over_full: HashSet<u64>,
    /// the window macOS moves now, and where the pointer is on it
    pub moving: Option<(u64, DPt)>,
    /// each window opened: its frame and display
    pub opened: Vec<(u64, DRect, Option<u64>)>,
}
/// A desktop for tests.
#[cfg(any(test, not(target_os = "macos")))]
pub struct FakeDesk(pub RefCell<FakeState>);
#[cfg(any(test, not(target_os = "macos")))]
impl FakeDesk {
    pub fn new(displays: Vec<Screen>) -> FakeDesk { FakeDesk(RefCell::new(FakeState { displays, ..Default::default() })) }
    /// The pointer moves (with its button held or not): a window macOS moves goes with it.
    pub fn point(&self, p: DPt) {
        let mut s = self.0.borrow_mut();
        s.pointer = p;
        if let Some((id, off)) = s.moving { if let Some(f) = s.frames.get(&id).copied() { s.frames.insert(id, f.moved_to(p - off)); } }
    }
    pub fn press(&self, p: DPt) { self.point(p); self.0.borrow_mut().down = true; }
    pub fn release(&self) { let mut s = self.0.borrow_mut(); s.down = false; s.moving = None; }
    pub fn set_frame(&self, id: u64, r: DRect) { let mut s = self.0.borrow_mut(); s.frames.insert(id, r); if !s.z.contains(&id) { s.z.push(id); } }
    pub fn frame_of(&self, id: u64) -> Option<DRect> { self.0.borrow().frames.get(&id).copied() }
    pub fn to_front(&self, id: u64) { let mut s = self.0.borrow_mut(); s.z.retain(|x| *x != id); s.z.insert(0, id); }
    /// The window macOS moves now (a native move).
    pub fn moving(&self) -> Option<u64> { self.0.borrow().moving.map(|m| m.0) }
    /// The front-most window under a point (skipping one).
    pub fn window_at(&self, p: DPt, skip: Option<u64>) -> Option<u64> { let s = self.0.borrow(); s.z.iter().copied().find(|id| Some(*id) != skip && !s.hidden.contains(id) && s.frames.get(id).is_some_and(|f| f.contains(p))) }
}
#[cfg(any(test, not(target_os = "macos")))]
impl Desk for FakeDesk {
    fn displays(&self) -> Vec<Screen> { self.0.borrow().displays.clone() }
    fn pointer(&self) -> Option<DPt> { Some(self.0.borrow().pointer) }
    fn button_down(&self) -> bool { self.0.borrow().down }
    fn frame(&self, w: Native) -> Option<DRect> { self.0.borrow().frames.get(&w.id).copied() }
    fn z_order(&self, all: &[Native]) -> Vec<u64> { let s = self.0.borrow(); s.z.iter().copied().filter(|id| all.iter().any(|n| n.id == *id) && !s.hidden.contains(id)).collect() }
    fn begin_move(&self, w: Native, _: &Window) {
        let mut s = self.0.borrow_mut();
        if s.full.contains(&w.id) || !s.down { return }
        let Some(f) = s.frames.get(&w.id).copied() else { return };
        let off = s.pointer - f.origin();
        s.moving = Some((w.id, off));
        s.z.retain(|x| *x != w.id); s.z.insert(0, w.id);
    }
    fn set_top_left(&self, w: Native, p: DPt) { let mut s = self.0.borrow_mut(); if let Some(f) = s.frames.get(&w.id).copied() { s.frames.insert(w.id, f.moved_to(p)); } }
    fn see_through(&self, w: Native, on: bool) { let mut s = self.0.borrow_mut(); if on { s.see_through.insert(w.id); } else { s.see_through.remove(&w.id); } }
    fn is_full(&self, w: Native) -> bool { self.0.borrow().full.contains(&w.id) }
    fn over_full(&self, w: Native, on: bool) { let mut s = self.0.borrow_mut(); if on { s.over_full.insert(w.id); } else { s.over_full.remove(&w.id); } }
    fn no_tabbing(&self, _: Native) {}
    fn order_front(&self, w: Native) { self.to_front(w.id) }
    fn miniaturize(&self, w: Native, on: bool) { let mut s = self.0.borrow_mut(); if on { s.hidden.insert(w.id); } else { s.hidden.remove(&w.id); } }
    fn opened(&self, w: Native, frame: DRect, display: Option<u64>) { let mut s = self.0.borrow_mut(); s.opened.push((w.id, frame, display)); if !s.frames.contains_key(&w.id) { s.frames.insert(w.id, frame); } s.z.retain(|x| *x != w.id); s.z.insert(0, w.id); }
    fn closed(&self, id: u64) { let mut s = self.0.borrow_mut(); s.frames.remove(&id); s.z.retain(|x| *x != id); }
    fn activated(&self, id: u64) { self.to_front(id) }
    fn ns_of(&self, _: &Window) -> usize { 0 }
}

// ---------------------------------------------------------------------------------------------------- macOS

#[cfg(all(target_os = "macos", not(test)))]
mod mac {
    use super::{dpt, drect, DPt, DRect, Desk, Native, Screen};
    use objc2_app_kit::{NSApplication, NSEvent, NSScreen, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask, NSWindowTabbingMode};
    use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSString};
    pub struct MacDesk;
    /// The main display's height: AppKit counts y up from its bottom, the desktop's points count down from its top.
    fn main_h(mtm: MainThreadMarker) -> Option<f64> { NSScreen::screens(mtm).iter().next().map(|m| m.frame().size.height) }
    fn flip(r: NSRect, h: f64) -> DRect { drect(r.origin.x as f32, (h - r.origin.y - r.size.height) as f32, r.size.width as f32, r.size.height as f32) }
    fn win(ns: usize) -> Option<&'static NSWindow> { (ns != 0).then(|| unsafe { &*(ns as *const NSWindow) }) }
    impl Desk for MacDesk {
        fn displays(&self) -> Vec<Screen> {
            let Some(mtm) = MainThreadMarker::new() else { return vec![] };
            let Some(h) = main_h(mtm) else { return vec![] };
            NSScreen::screens(mtm).iter().map(|s| {
                let key = NSString::from_str("NSScreenNumber");
                let id = s.deviceDescription().objectForKey(&key).map(|n| unsafe { let v: u32 = objc2::msg_send![&*n, unsignedIntValue]; v as u64 }).unwrap_or(0);
                Screen { id, frame: flip(s.frame(), h), visible: flip(s.visibleFrame(), h) }
            }).collect()
        }
        fn pointer(&self) -> Option<DPt> {
            #[cfg(feature = "measure")] if let Some(p) = super::HAND.with(|h| h.get()) { return Some(p) }
            let mtm = MainThreadMarker::new()?;
            let h = main_h(mtm)?;
            let p = NSEvent::mouseLocation();
            Some(dpt(p.x as f32, (h - p.y) as f32))
        }
        fn button_down(&self) -> bool {
            #[cfg(feature = "measure")] if super::HAND.with(|h| h.get()).is_some() { return true }
            NSEvent::pressedMouseButtons() & 1 == 1
        }
        fn frame(&self, w: Native) -> Option<DRect> { let mtm = MainThreadMarker::new()?; let h = main_h(mtm)?; Some(flip(win(w.ns)?.frame(), h)) }
        fn z_order(&self, all: &[Native]) -> Vec<u64> {
            let Some(mtm) = MainThreadMarker::new() else { return vec![] };
            let app = NSApplication::sharedApplication(mtm);
            app.orderedWindows().iter().filter(|w| w.isVisible() && w.isOnActiveSpace() && !w.isMiniaturized())
                .filter_map(|w| { let p = objc2::rc::Retained::as_ptr(&w) as usize; all.iter().find(|n| n.ns == p).map(|n| n.id) }).collect()
        }
        fn begin_move(&self, _: Native, window: &gpui_kit::Window) { window.start_window_move() }
        fn set_top_left(&self, w: Native, p: DPt) {
            let Some(mtm) = MainThreadMarker::new() else { return };
            let (Some(h), Some(x)) = (main_h(mtm), win(w.ns)) else { return };
            x.setFrameTopLeftPoint(NSPoint::new(p.x as f64, h - p.y as f64));
        }
        fn see_through(&self, w: Native, on: bool) { if let Some(x) = win(w.ns) { x.setAlphaValue(if on { 0.45 } else { 1.0 }); } }
        fn is_full(&self, w: Native) -> bool { win(w.ns).is_some_and(|x| x.styleMask().contains(NSWindowStyleMask::FullScreen)) }
        /// (0.13.0) A window opened from a full-screen window stays over it, in that Space, as Chrome's torn-off tab
        /// does (macOS would give a new window a full-screen Space of its own); off: an ordinary window again.
        fn over_full(&self, w: Native, on: bool) {
            let Some(x) = win(w.ns) else { return };
            let mut b = x.collectionBehavior();
            if on { b.remove(NSWindowCollectionBehavior::FullScreenPrimary); b.insert(NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::MoveToActiveSpace); }
            else { b.remove(NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::MoveToActiveSpace); b.insert(NSWindowCollectionBehavior::FullScreenPrimary); }
            x.setCollectionBehavior(b);
        }
        fn no_tabbing(&self, w: Native) { if let Some(x) = win(w.ns) { x.setTabbingMode(NSWindowTabbingMode::Disallowed); } }
        fn order_front(&self, w: Native) { if let Some(x) = win(w.ns) { x.orderFront(None); } }
        fn miniaturize(&self, w: Native, on: bool) { if let Some(x) = win(w.ns) { if on { x.miniaturize(None); } else if x.isMiniaturized() { x.deminiaturize(None); } } }
        fn ns_of(&self, window: &gpui_kit::Window) -> usize {
            use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let Ok(h) = HasWindowHandle::window_handle(window) else { return 0 };
            let RawWindowHandle::AppKit(h) = h.as_raw() else { return 0 };
            let view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
            view.window().map(|w| objc2::rc::Retained::as_ptr(&w) as usize).unwrap_or(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A window handed to macOS follows the pointer from where it was taken, and stops when the button is let go.
    #[test]
    fn the_fake_desktop_moves_a_window_as_macos_does() {
        let d = FakeDesk::new(vec![one_display()]);
        d.set_frame(1, drect(100., 100., 400., 300.));
        d.press(dpt(150., 110.));
        assert_eq!(d.0.borrow().pointer, dpt(150., 110.));
        // (begin_move needs a Window only on macOS; the fake's is the same as a direct start)
        { let mut s = d.0.borrow_mut(); s.moving = Some((1, dpt(50., 10.))); }
        d.point(dpt(650., 410.));
        assert_eq!(d.frame_of(1), Some(drect(600., 400., 400., 300.)));
        d.release(); d.point(dpt(0., 0.));
        assert_eq!(d.frame_of(1), Some(drect(600., 400., 400., 300.)), "let go: it stays");
    }
    #[test]
    fn windows_open_on_the_display_of_their_point() {
        let main = one_display();
        let right = Screen { id: 2, frame: drect(1440., -100., 1920., 1080.), visible: drect(1440., -75., 1920., 1055.) };
        let (b, d, r) = open_bounds(&[main, right], dpt(1600., 0.), 900., 600., None).unwrap();
        assert_eq!(u64::from(d), 2);
        assert_eq!((f32::from(b.origin.x), f32::from(b.origin.y)), (160., 100.), "relative to its display, inside what it shows");
        assert_eq!(r.origin(), dpt(1600., 0.));
        // during a drag: exactly at the pointer's display, even partly off it
        let (b, d, _) = open_bounds(&[main, right], dpt(1300., 500.), 900., 600., Some(dpt(1500., 520.))).unwrap();
        assert_eq!(u64::from(d), 2); assert_eq!(f32::from(b.origin.x), -140.);
    }
}
/// The measured window (scripts/measure-redraw.sh): on screen by a strip of 4 points at the main display's right edge.
#[cfg(all(target_os = "macos", feature = "measure"))]
pub fn measure_place(win: usize) {
    use objc2::{class, msg_send, runtime::AnyObject};
    unsafe {
        let screen: *mut AnyObject = msg_send![class!(NSScreen), mainScreen]; let f: objc2_foundation::NSRect = msg_send![screen, frame];
        let _: () = msg_send![win as *mut AnyObject, setFrameOrigin: objc2_foundation::NSPoint { x: f.origin.x + f.size.width - 4., y: f.origin.y + 40. }];
    }
}
/// The pointer of a measured drag, with its button down (never the person's own).
#[cfg(all(target_os = "macos", feature = "measure"))]
thread_local! { pub static HAND: std::cell::Cell<Option<DPt>> = const { std::cell::Cell::new(None) }; }
