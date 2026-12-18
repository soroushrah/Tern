//! Small building blocks drawn exactly like Tern's CSS classes (.iconbtn, .chip, .primary, kbd, .badge, the Claude mark).
use crate::theme::{Theme, SANS};
use gpui_kit::{div, svg, AnyElement, Hsla, IntoElement, ParentElement, SharedString, Styled};

static ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f800000); // 1.0
/// The interface size (Settings → Interface size), like today's web view zoom: every size goes through it.
pub fn set_zoom(z: f32) { ZOOM.store(z.clamp(0.7, 2.0).to_bits(), std::sync::atomic::Ordering::Relaxed); }
pub fn zoom() -> f32 { f32::from_bits(ZOOM.load(std::sync::atomic::Ordering::Relaxed)) }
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

// Spinners and pulsing dots move from one clock, redrawn by the ticker (shell.rs, Workspace::tick_animations) while one
// is on screen. The ticker redraws the window and only the conversations of working sessions; every other conversation
// keeps its cached drawing. (Before, each animation frame rebuilt every visible chat, tables and all: with a long chat
// on screen that took half the main thread while Claude worked, and scrolling lagged.)
thread_local! { static ANIMATING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// How often the ticker redraws while something animates: 60 a second. Cheap, because each conversation is a cached view
/// (chat/mod.rs ChatList) and only the window around them and a working session's own conversation redraw.
pub const ANIM_TICK_MS: u64 = 16;
/// Was a spinner or a pulse drawn since the last call? (the ticker asks, and redraws only then)
pub fn take_animating() -> bool { ANIMATING.with(|a| a.replace(false)) }
/// Where an animation of `period_ms` is now, 0..1.
fn phase(period_ms: u128) -> f32 {
    ANIMATING.with(|a| a.set(true));
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    (ms % period_ms) as f32 / period_ms as f32
}
/// .spin: the clay ring that turns while Claude works
pub fn spin(size: f32, color: Hsla) -> impl IntoElement {
    use gpui_kit::{Transformation, percentage};
    icon("spin", size, color).with_transformation(Transformation::rotate(percentage(phase(1000))))
}
/// .pulse: a dot that breathes (working / waiting)
pub fn pulse(color: Hsla) -> impl IntoElement {
    let d = phase(1600);
    div().size(px(7.)).rounded(px(4.)).bg(color).flex_none().opacity(0.35 + 0.65 * (1.0 - (d * 2.0 - 1.0).abs()))
}
/// .sdot
pub fn sdot(color: Hsla) -> gpui_kit::Div { div().size(px(7.)).rounded(px(4.)).bg(color).flex_none() }

#[cfg(test)]
thread_local! { pub static PROBES: std::cell::RefCell<std::collections::HashMap<String, gpui_kit::Bounds<gpui_kit::Pixels>>> = Default::default(); }
/// In UI tests, records where an element was drawn (its parent's bounds) under a name; nothing in the app.
#[allow(unused_variables)]
pub fn probe(name: impl Into<String>) -> gpui_kit::AnyElement {
    #[cfg(test)] { let n = name.into(); return gpui_kit::canvas(move |b, _, _| { PROBES.with(|p| p.borrow_mut().insert(n.clone(), b)); }, |_, _, _, _| {}).absolute().inset_0().into_any_element() }
    // out of the flow like the test version: an in-flow empty div took a gap in rows and pushed their content aside
    #[cfg(not(test))] { let _ = name; div().absolute().into_any_element() }
}

/// The chat's font (Settings → Chat font), like today's --chat-font: system sans, New York serif, or the code font.
pub fn chat_font(setting: &str) -> &'static str { match setting { "mono" => crate::theme::MONO, "serif" => "New York", _ => ".SystemUIFont" } }

#[cfg(test)]
mod anim_tests {
    /// A spinner on screen asks the slow ticker for redraws; with none on screen nothing redraws by itself.
    #[test]
    fn spinners_redraw_through_the_slow_ticker_only_while_drawn() {
        let _ = super::take_animating();
        assert!(!super::take_animating(), "nothing drawn, nothing to redraw");
        let _ = super::spin(12., gpui_kit::black());
        assert!(super::take_animating(), "a spinner was drawn: the ticker redraws");
        assert!(!super::take_animating(), "once, until it is drawn again");
        let _ = super::pulse(gpui_kit::black());
        assert!(super::take_animating());
        assert!(super::ANIM_TICK_MS <= 17, "spinners move at 60 frames a second (the heavy chats stay cached)");
    }
}

/// (0.10.1) A menu or card opened at a point (a right-click, a ⋯): drawn above everything and kept inside the window.
/// Near the bottom or the right edge it moves up or left instead of running off the screen (the file tree's menu lost
/// its last items there). The body should scroll when it is taller than the window: `popup_max_h()`.
pub fn popup_at(at: gpui_kit::Point<gpui_kit::Pixels>, body: impl gpui_kit::IntoElement) -> gpui_kit::AnyElement {
    use gpui_kit::{IntoElement, ParentElement};
    gpui_kit::deferred(gpui_kit::anchored().position(at).snap_to_window_with_margin(gpui_kit::Edges::all(px(8.))).child(body)).with_priority(2).into_any_element()
}
/// The most height a popup opened at a point may take: the window's, less a margin.
pub fn popup_max_h() -> gpui_kit::Pixels { crate::ui::overlays::ov_max(4000.) }
