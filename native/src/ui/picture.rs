//! (0.18.1) A picture as large as fits both a largest width and a largest height, never cut or stretched.
//!
//! The toolkit's `img` with a `max_w` and a `max_h` does not do that: its height is put back to "width / ratio" after the
//! largest height was applied, so a very tall picture ran out of the message it was in, over what came below. Here one
//! function says the size (`fit`), and the layout, the row it is in and the drawing all use that one. It is known
//! before the picture is read (from its first bytes), so nothing moves when it appears.
use gpui_kit::{AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, Image, ImageFormat, ImageSource, InspectorElementId, IntoElement as _, LayoutId, Length, ObjectFit, Pixels, Size, Styled, StyledImage, Window, px, size};
use std::sync::Arc;

/// `of` in a box of at most `w` × `h`, its shape kept. `grow`: a smaller one fills the box.
pub fn fit(of: Size<Pixels>, w: Pixels, h: Pixels, grow: bool) -> Size<Pixels> {
    let (ow, oh) = (f32::from(of.width), f32::from(of.height));
    if ow <= 0. || oh <= 0. { return size(px(0.), px(0.)) }
    let k = (f32::from(w) / ow).min(f32::from(h) / oh); let k = if grow { k } else { k.min(1.) }.max(0.);
    // (a line of a picture is still seen, inside the box)
    size(px((ow * k).max(1.)).min(w.max(px(1.))), px((oh * k).max(1.)).min(h.max(px(1.))))
}
/// Its own size, from its first bytes (kept by the picture: a drawing asks for it each time).
fn own_size(im: &Image) -> Option<Size<Pixels>> {
    thread_local! { static KEPT: std::cell::RefCell<std::collections::HashMap<u64, Option<Size<Pixels>>>> = Default::default(); }
    if let Some(s) = KEPT.with(|m| m.borrow().get(&im.id()).copied()) { return s }
    let s = if im.format() == ImageFormat::Svg { svg_size(&im.bytes()[..im.bytes().len().min(4096)]) }
        else { image::ImageReader::new(std::io::Cursor::new(im.bytes())).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()).map(|(w, h)| (w as f32, h as f32)) };
    let s = s.filter(|s| s.0 > 0. && s.1 > 0.).map(|(w, h)| size(px(w), px(h)));
    KEPT.with(|m| { let mut m = m.borrow_mut(); if m.len() > 512 { m.clear(); } m.insert(im.id(), s); }); s
}
/// What an SVG's own tag says: its width and height, or its viewBox.
fn svg_size(start: &[u8]) -> Option<(f32, f32)> {
    let t = String::from_utf8_lossy(start); let tag = &t[t.find("<svg")?..]; let tag = &tag[..tag.find('>')?];
    let of = |name: &str| ['"', '\''].iter().find_map(|q| { let a = tag.find(&format!(" {name}={q}"))? + name.len() + 3; Some(&tag[a..a + tag[a..].find(*q)?]) });
    let n = |v: Option<&str>| v.and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok());
    let b: Vec<f32> = of("viewBox").unwrap_or("").split([' ', ',']).filter_map(|x| x.parse().ok()).collect();
    match (n(of("width")), n(of("height")), b.as_slice()) { (Some(w), Some(h), _) => Some((w, h)), (Some(w), None, [_, _, bw, bh]) => Some((w, w * bh / bw)), (None, Some(h), [_, _, bw, bh]) => Some((h * bw / bh, h)), (_, _, [_, _, bw, bh]) => Some((*bw, *bh)), _ => None }
}

/// A picture in its box (`picture`).
pub struct Picture { im: Arc<Image>, w: Pixels, h: Pixels, grow: bool, part: Option<f32>, round: Pixels, #[cfg(test)] name: String }
/// As large as there is room (a side of `picture`).
pub const ANY: f32 = 1e6;
/// At most `w` × `h`, and never wider than the room it is in.
pub fn picture(im: Arc<Image>, w: f32, h: f32) -> Picture { let px = crate::ui::kit::px; Picture { im, w: px(w), h: px(h), grow: false, part: None, round: px(0.), #[cfg(test)] name: String::new() } }
impl Picture {
    /// A smaller picture fills the box.
    pub fn grow(mut self) -> Self { self.grow = true; self }
    /// As wide as this part of the room (1: all of it), as high as that makes it.
    pub fn part(mut self, part: f32) -> Self { self.part = Some(part); self }
    pub fn round(mut self, r: f32) -> Self { self.round = crate::ui::kit::px(r); self }
    /// (tests) The name of the place it is drawn at (`probe`).
    pub fn name(self, _n: impl Into<String>) -> Self { #[cfg(test)] { let mut s = self; s.name = _n.into(); s } #[cfg(not(test))] self }
}
impl Element for Picture {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;
    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        // (one whose bytes do not say its size: once it is read, which draws the part it is in again)
        let of = own_size(&self.im).or_else(|| { let r = self.im.clone().use_render_image(window, cx)?; let s = r.size(0); let k = if self.im.format() == ImageFormat::Svg { 2. } else { 1. }; Some(size(px(s.width.0 as f32 / k), px(s.height.0 as f32 / k))) }).unwrap_or_default();
        let (w, h, grow, part) = (self.w, self.h, self.grow, self.part);
        let mut style = gpui_kit::Style::default(); style.flex_shrink = 0.;
        if let Some(p) = part { style.size.width = Length::Definite(gpui_kit::relative(p)); }
        let id = window.request_measured_layout(style, move |known, room, _, _| {
            if part.is_some() { let w = known.width.unwrap_or(match room.width { AvailableSpace::Definite(w) => w, _ => of.width }); return fit(of, w, px(ANY), true) }
            let w = match room.width { AvailableSpace::Definite(r) => w.min(r), _ => w };
            fit(of, w, h, grow)
        });
        (id, ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, at: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        #[cfg(test)] if !self.name.is_empty() { crate::ui::kit::probe_at(&self.name, at); }
        if at.size.width <= px(0.) || at.size.height <= px(0.) { return None }
        let mut e = gpui_kit::img(ImageSource::Image(self.im.clone())).w(at.size.width).h(at.size.height).object_fit(ObjectFit::Contain).rounded(self.round).into_any_element();
        e.prepaint_as_root(at.origin, at.size.into(), window, cx); Some(e)
    }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), e: &mut Option<AnyElement>, window: &mut Window, cx: &mut App) { if let Some(e) = e { e.paint(window, cx); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_picture_fits_both_ways_and_keeps_its_shape() {
        let f = |w: f32, h: f32, g: bool| { let s = fit(size(px(w), px(h)), px(180.), px(240.), g); (f32::from(s.width), f32::from(s.height)) };
        assert_eq!(f(1500., 9000., false), (40., 240.)); assert_eq!(f(9000., 1500., false), (180., 30.)); assert_eq!(f(1800., 1000., false), (180., 100.));
        assert_eq!(f(40., 20., false), (40., 20.), "never larger than it is"); assert_eq!(f(40., 20., true), (180., 90.)); assert_eq!(f(0., 5., false), (0., 0.));
        assert_eq!(f(100_000., 10., false), (180., 1.));
    }
    #[test]
    fn its_size_is_known_before_it_is_read() {
        let mut png = std::io::Cursor::new(vec![]); image::DynamicImage::new_rgb8(30, 900).write_to(&mut png, image::ImageFormat::Png).unwrap();
        // (its first bytes are enough)
        let own = |f, b: &[u8]| own_size(&Image::from_bytes(f, b.to_vec())).map(|s| (f32::from(s.width), f32::from(s.height)));
        assert_eq!(own(ImageFormat::Png, &png.get_ref()[..64]), Some((30., 900.))); assert_eq!(own(ImageFormat::Png, b"no picture"), None);
        for (t, want) in [("<?xml version='1.0'?><svg xmlns='x' width='120' height=\"40px\">", Some((120., 40.))), ("<svg width=\"100%\" viewBox=\"0 0 300 600\">", Some((300., 600.))), ("<svg width=\"30\" viewBox=\"0 0 300 600\">", Some((30., 60.))), ("<svg>", None)] { assert_eq!(own(ImageFormat::Svg, t.as_bytes()), want, "{t}"); }
    }
}
