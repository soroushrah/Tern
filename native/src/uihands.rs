//! The hands of the UI tests: clicks, drags and keys with the frames the app itself would draw between them, and the
//! check that no part of the window is left behind (0.18.1, `ui/parts.rs`).
//!
//! gpui-kit's own helpers refresh the window at every step, which builds everything again: a part that was not told of
//! a change would never be noticed. These draw as the app does (each part keeps its drawing until it is told), and
//! `checked_frame` then draws once more from scratch and compares.
use gpui_kit::{px, App, Bounds, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, Window};
use std::hash::{Hash, Hasher};

/// What is on screen: each shape's place and a number for what it is.
type Shown = Vec<([i32; 4], u64)>;
fn shown(window: &Window) -> Shown {
    let k = window.scale_factor();
    let s = window.rendered_scene();
    let r = |b: &Bounds<gpui_kit::ScaledPixels>| { let f = |x: gpui_kit::ScaledPixels| (x.as_f32() / k * 4.).round() as i32; [f(b.origin.x), f(b.origin.y), f(b.size.width), f(b.size.height)] };
    let h = |kind: u8, parts: &[String]| { let mut h = std::collections::hash_map::DefaultHasher::new(); kind.hash(&mut h); parts.hash(&mut h); h.finish() };
    // (what cuts it off, said from the shape itself: the same when both are one device pixel over)
    let cut = |b: &Bounds<gpui_kit::ScaledPixels>, m: &Bounds<gpui_kit::ScaledPixels>| { let (b, m) = (r(b), r(m)); [m[0] - b[0], m[1] - b[1], m[2], m[3]] };
    let mut v: Shown = vec![];
    for q in &s.quads { v.push((r(&q.bounds), h(0, &[format!("{:?}{:?}{:?}{:?}", q.background, q.border_color, q.border_widths, cut(&q.bounds, &q.content_mask.bounds))]))); }
    for q in &s.shadows { v.push((r(&q.bounds), h(1, &[format!("{:?}", q.color)]))); }
    for q in &s.underlines { v.push((r(&q.bounds), h(2, &[format!("{:?}", q.color)]))); }
    // (a spinner's place is the same whatever its step; its turn is not compared)
    for q in &s.monochrome_sprites { v.push((r(&q.bounds), h(3, &[format!("{:?}{:?}{:?}", q.tile.tile_id, q.color, cut(&q.bounds, &q.content_mask.bounds))]))); }
    for q in &s.subpixel_sprites { v.push((r(&q.bounds), h(4, &[format!("{:?}{:?}{:?}", q.tile.tile_id, q.color, cut(&q.bounds, &q.content_mask.bounds))]))); }
    // (nor is the frame of a picture that moves)
    let moves = crate::ui::picture::MOVES.with(|m| m.get());
    for q in &s.polychrome_sprites { v.push((r(&q.bounds), h(5, &[format!("{:?}{:?}", (!moves).then_some(q.tile.tile_id), q.opacity)]))); }
    v.sort_unstable();
    v
}

pub trait Hands {
    /// A frame as the app draws one: what was asked for the next frame runs, then each part keeps its drawing or builds.
    fn app_frame(&mut self, cx: &mut App);
    /// The same, then the whole window built from scratch: both must show the same (ends with everything built, so every
    /// `probe` is where it is now).
    fn checked_frame(&mut self, cx: &mut App);
    fn hand_drag(&mut self, from: Point<Pixels>, to: Point<Pixels>, cx: &mut App);
    fn hand_press(&mut self, key: &str, cx: &mut App);
    fn hand_input(&mut self, text: &str, cx: &mut App);
}
impl Hands for Window {
    fn app_frame(&mut self, cx: &mut App) { self.simulate_next_frame(cx); self.draw(cx).clear(cx); }
    fn checked_frame(&mut self, cx: &mut App) {
        self.app_frame(cx);
        let kept = shown(self);
        crate::ui::parts::MEASURE_ALL.with(|m| m.set(true)); self.refresh(); self.draw(cx).clear(cx); crate::ui::parts::MEASURE_ALL.with(|m| m.set(false));
        let fresh = shown(self);
        // (a time that runs on screen, a terminal's own thread may have gone on between the two)
        if kept == fresh || crate::ui::kit::clock_shown() || !crate::ui::termsurface::caught_up() { return }
        // (a scrollbar shows, widens and fades by itself while time passes)
        let bar = |x: &[i32; 4]| { let thin = |v: i32| (5 * 4..=9 * 4).contains(&v); (thin(x[2]) && x[3] > 80) || (thin(x[3]) && x[2] > 80) };
        let diff = |a: &Shown, b: &Shown| -> Vec<[i32; 4]> { let mut n = std::collections::HashMap::new(); for x in b { *n.entry(x).or_insert(0) += 1; } a.iter().filter(|x| { let c = n.entry(*x).or_insert(0); *c -= 1; *c < 0 }).map(|x| x.0).collect() };
        let (gone, new): (Vec<_>, Vec<_>) = (diff(&kept, &fresh).into_iter().filter(|x| !bar(x)).collect(), diff(&fresh, &kept).into_iter().filter(|x| !bar(x)).collect());
        // A popup over the message box: GPUI rounds half a device pixel towards zero, and in a kept drawing what is above
        // it has places below zero. The same shape may be one device pixel (half a point) over.
        let near = |a: &[i32; 4], b: &[i32; 4]| (a[0] - b[0]).abs() <= 2 && (a[1] - b[1]).abs() <= 2 && a[2..] == b[2..];
        if gone.len() == new.len() && gone.iter().all(|a| new.iter().any(|b| near(a, b))) && new.iter().all(|a| gone.iter().any(|b| near(a, b))) && {
            let what = |v: &Shown, at: &Vec<[i32; 4]>| { let mut w: Vec<u64> = v.iter().filter(|x| at.contains(&x.0)).map(|x| x.1).collect(); w.sort_unstable(); w };
            what(&kept, &gone) == what(&fresh, &new) } { return }
        if gone.is_empty() && new.is_empty() { return }
        let name = |r: &[i32; 4]| { let (x, y) = (px(r[0] as f32 / 4. + 0.5), px(r[1] as f32 / 4. + 0.5));
            crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(_, b)| b.contains(&gpui_kit::point(x, y))).min_by(|a, b| (a.1.size.width * f32::from(a.1.size.height)).partial_cmp(&(b.1.size.width * f32::from(b.1.size.height))).unwrap()).map(|(n, _)| n.clone())).unwrap_or_default() };
        let say = |v: &[[i32; 4]]| v.iter().take(6).map(|r| format!("{:?} in {}", r.map(|x| x / 4), name(r))).collect::<Vec<_>>().join("; ");
        let msg = format!("a part of the window is behind (ui/parts.rs): kept but gone: {} [{}]; missing: {} [{}]", gone.len(), say(&gone), new.len(), say(&new));
        if std::env::var("TERN_PARTS_WARN").is_ok() { eprintln!("BEHIND {msg} mouse {:?}", self.mouse_position()); return }
        panic!("{msg}");
    }
    fn hand_drag(&mut self, from: Point<Pixels>, to: Point<Pixels>, cx: &mut App) {
        let modifiers = self.modifiers();
        let mv = |w: &mut Window, position, pressed_button, cx: &mut App| { w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button, modifiers }), cx); w.app_frame(cx); };
        self.app_frame(cx);
        mv(self, from, None, cx);
        self.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, modifiers, click_count: 1, first_mouse: false }), cx); self.app_frame(cx);
        for i in 1..=8 { let f = i as f32 / 8.; mv(self, gpui_kit::point(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f), Some(MouseButton::Left), cx); }
        self.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers, click_count: 1 }), cx); self.app_frame(cx);
    }
    fn hand_press(&mut self, key: &str, cx: &mut App) {
        let key = Keystroke::parse_with_os(key, cx.platform_info().os).unwrap_or_else(|e| panic!("a key: {e}"));
        self.app_frame(cx);
        // (Enter and Tab run what they are bound to, without a letter of their own: as gpui-kit's helper)
        let key = if matches!(key.key.as_str(), "enter" | "tab") { self.dispatch_event(PlatformInput::KeyDown(gpui_kit::KeyDownEvent { keystroke: key.clone(), is_held: false, prefer_character_input: false }), cx); key }
            else { let key = key.with_simulated_ime(); self.dispatch_keystroke(key.clone(), cx); key };
        self.dispatch_event(PlatformInput::KeyUp(gpui_kit::KeyUpEvent { keystroke: key }), cx);
        self.app_frame(cx);
    }
    fn hand_input(&mut self, text: &str, cx: &mut App) {
        self.app_frame(cx);
        for c in text.chars() {
            let t = c.to_string();
            let mut key = Keystroke::parse_with_os(&t, cx.platform_info().os).expect("a character is a key");
            key.key_char = Some(t);
            self.dispatch_keystroke(key, cx); self.app_frame(cx);
        }
    }
}
#[allow(dead_code)] fn _m(_: Modifiers) {}
