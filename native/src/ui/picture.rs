//! (0.18.1) A picture as large as fits both a largest width and a largest height, never cut or stretched.
//!
//! The toolkit's `img` with a `max_w` and a `max_h` does not do that: its height is put back to "width / ratio" after the
//! largest height was applied, so a very tall picture ran out of the message it was in, over what came below. Here one
//! function says the size (`fit`), and the layout, the row it is in and the drawing all use that one. It is known
//! before the picture is read (from its first bytes), so nothing moves when it appears.
use gpui_kit::{AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, Image, ImageFormat, ImageSource, InspectorElementId, IntoElement as _, LayoutId, Length, ObjectFit, Pixels, Size, Styled, StyledImage, RenderImage, Window, px, size};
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
pub fn own_size(im: &Image) -> Option<Size<Pixels>> {
    thread_local! { static KEPT: std::cell::RefCell<std::collections::HashMap<u64, Option<Size<Pixels>>>> = Default::default(); }
    if let Some(s) = KEPT.with(|m| m.borrow().get(&im.id()).copied()) { return s }
    let b = im.bytes(); let s = size_in(im.format(), &b[..b.len().min(HEAD)]).or_else(|| (b.len() > HEAD).then(|| size_in(im.format(), b)).flatten());
    KEPT.with(|m| { let mut m = m.borrow_mut(); if m.len() > 512 { m.clear(); } m.insert(im.id(), s); }); s
}
/// So much of a picture's start says its size (a camera's own notes come first).
pub const HEAD: usize = 96 * 1024;
/// A picture's size as it is shown, from its bytes or the start of them: a photo that says it was taken with the camera
/// turned is shown upright, so its sides change places.
pub fn size_in(f: ImageFormat, b: &[u8]) -> Option<Size<Pixels>> {
    use image::{ImageDecoder, metadata::Orientation::*};
    let s = if f == ImageFormat::Svg { svg_size(&b[..b.len().min(4096)]) } else {
        let mut d = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?.into_decoder().ok()?; let (w, h) = d.dimensions();
        let turned = matches!(d.orientation(), Ok(Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH)); Some(if turned { (h as f32, w as f32) } else { (w as f32, h as f32) })
    };
    s.filter(|s| s.0 > 0. && s.1 > 0.).map(|(w, h)| size(px(w), px(h)))
}
/// A picture to draw (`ui/pics.rs`): read, or being read in the background (its size, when its start says it).
#[derive(Clone)]
pub enum Pic { Ready(Arc<Image>), /** made as small as it is drawn, and its own size */ Small(Arc<RenderImage>, Size<Pixels>), Soon(Option<Size<Pixels>>), /** read when its place is in view, or nearly */ Late(crate::ui::pics::Key, Option<Size<Pixels>>) }
impl From<Arc<Image>> for Pic { fn from(i: Arc<Image>) -> Self { Pic::Ready(i) } }
/// What an SVG's own tag says: its width and height, or its viewBox.
fn svg_size(start: &[u8]) -> Option<(f32, f32)> {
    let t = String::from_utf8_lossy(start); let tag = &t[t.find("<svg")?..]; let tag = &tag[..tag.find('>')?];
    let of = |name: &str| ['"', '\''].iter().find_map(|q| { let a = tag.find(&format!(" {name}={q}"))? + name.len() + 3; Some(&tag[a..a + tag[a..].find(*q)?]) });
    let n = |v: Option<&str>| v.and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok());
    let b: Vec<f32> = of("viewBox").unwrap_or("").split([' ', ',']).filter_map(|x| x.parse().ok()).collect();
    match (n(of("width")), n(of("height")), b.as_slice()) { (Some(w), Some(h), _) => Some((w, h)), (Some(w), None, [_, _, bw, bh]) => Some((w, w * bh / bw)), (None, Some(h), [_, _, bw, bh]) => Some((h * bw / bh, h)), (_, _, [_, _, bw, bh]) => Some((*bw, *bh)), _ => None }
}

/// (tests) A picture that moves was drawn: which of its frames is drawn depends on the time.
#[cfg(test)] thread_local! { pub static MOVES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// A picture in its box (`picture`).
pub struct Picture { im: Pic, w: Pixels, h: Pixels, grow: bool, part: Option<f32>, round: Pixels, whole: bool, moves: bool, #[cfg(test)] name: String }
/// As large as there is room (a side of `picture`).
pub const ANY: f32 = 1e6;
/// At most `w` × `h`, and never wider than the room it is in.
pub fn picture(im: impl Into<Pic>, w: f32, h: f32) -> Picture { let px = crate::ui::kit::px; Picture { im: im.into(), w: px(w), h: px(h), grow: false, part: None, round: px(0.), whole: false, moves: false, #[cfg(test)] name: String::new() } }
impl Picture {
    /// A smaller picture fills the box.
    pub fn grow(mut self) -> Self { self.grow = true; self }
    /// As wide as this part of the room (1: all of it), as high as that makes it.
    pub fn part(mut self, part: f32) -> Self { self.part = Some(part); self }
    pub fn round(mut self, r: f32) -> Self { self.round = crate::ui::kit::px(r); self }
    /// One that moves (a GIF) moves, as in a text: each of its steps is a drawing. Elsewhere it stands still.
    pub fn moving(mut self) -> Self { self.moves = true; self }
    /// Drawn whole over the window: whoever shows it lets it go.
    pub fn whole(mut self) -> Self { self.whole = true; self }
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
        let of = match &self.im { Pic::Soon(s) | Pic::Late(_, s) => *s, Pic::Small(_, s) => Some(*s), Pic::Ready(im) => own_size(im).or_else(|| { let r = im.clone().use_render_image(window, cx)?; let s = r.size(0); let k = if im.format() == ImageFormat::Svg { 2. } else { 1. }; Some(size(px(s.width.0 as f32 / k), px(s.height.0 as f32 / k))) }) }.unwrap_or_default();
        let (w, h, grow, part) = (self.w, self.h, self.grow, self.part);
        let mut style = gpui_kit::Style::default(); style.flex_shrink = 0.; style.max_size.width = Length::Definite(gpui_kit::relative(1.));
        if let Some(p) = part { style.size.width = Length::Definite(gpui_kit::relative(p)); }
        let id = window.request_measured_layout(style, move |known, room, _, _| {
            if part.is_some() { let w = known.width.unwrap_or(match room.width { AvailableSpace::Definite(w) => w, _ => of.width }); return fit(of, w, px(ANY), true) }
            // (narrower than it asked for: as high as that width makes it)
            let w = w.min(known.width.unwrap_or(match room.width { AvailableSpace::Definite(r) => r, _ => w }));
            fit(of, w, h, grow)
        });
        (id, ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, at: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        #[cfg(test)] if !self.name.is_empty() { crate::ui::kit::probe_at(&self.name, at); }
        crate::ui::pics::in_view_of(window);
        // (one screen away: here before it is scrolled to)
        let see = window.content_mask().bounds; let near = at.top() <= see.bottom() + window.viewport_size().height && at.bottom() >= see.top() - window.viewport_size().height;
        let of = match &self.im {
            Pic::Small(i, _) => ImageSource::Render(i.clone()), Pic::Soon(_) => return None,
            Pic::Late(k, _) => { if !near { return None } ImageSource::Render(crate::ui::pics::want(k, cx)??) }
            Pic::Ready(i) => { if !self.whole && let Some(r) = i.clone().use_render_image(window, cx) { crate::ui::pics::drawing(i, &r, cx); } ImageSource::Image(i.clone()) }
        };
        if at.size.width <= px(0.) || at.size.height <= px(0.) { return None }
        // (one that moves: the toolkit keeps where it is by an id; out of view it stands still)
        let moves = match &of { ImageSource::Render(r) if self.moves => Some(r), _ => None }.filter(|r| r.frame_count() > 1 && see.intersects(&at)).map(|r| r.id.0);
        #[cfg(test)] if moves.is_some() { MOVES.with(|m| m.set(true)); }
        let e = gpui_kit::img(of).w(at.size.width).h(at.size.height).object_fit(ObjectFit::Contain).rounded(self.round);
        let mut e = match moves { Some(n) => gpui_kit::InteractiveElement::id(e, ("moves", n)).into_any_element(), None => e.into_any_element() };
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
    /// A photo taken with the camera turned: its sides as it is shown.
    #[test]
    fn a_turned_photo_has_its_sides_as_shown() {
        let mut j = std::io::Cursor::new(vec![]); image::DynamicImage::new_rgb8(40, 30).write_to(&mut j, image::ImageFormat::Jpeg).unwrap(); let j = j.into_inner();
        for (o, want) in [(1u8, (40., 30.)), (3, (40., 30.)), (5, (30., 40.)), (6, (30., 40.)), (7, (30., 40.)), (8, (30., 40.))] {
            let mut tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec(); tiff.extend([o, 0, 0, 0, 0, 0, 0, 0]);
            let mut b = vec![0xff, 0xd8, 0xff, 0xe1]; b.extend(((tiff.len() + 8) as u16).to_be_bytes()); b.extend(b"Exif\0\0"); b.extend(&tiff); b.extend(&j[2..]);
            assert_eq!(size_in(ImageFormat::Jpeg, &b).map(|s| (f32::from(s.width), f32::from(s.height))), Some(want), "orientation {o}");
        }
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
