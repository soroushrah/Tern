//! (0.18.1) The pictures of the chats, kept small. A screenshot of 3456 × 2234 takes 31 MB once it is decoded, and the toolkit
//! keeps every one it decoded until the app quits. Here a picture is read and decoded on a thread of its own, when the place
//! it is drawn in is in view or nearly, made as small as it is drawn, and let go when it is out of view and the kept ones
//! take more than `MOST`. Its size is known from its first bytes, so its place never changes.
//!
//! In view is what the last drawing of a view on screen had in it: a part of the window that keeps its drawing
//! (`ui/parts.rs`) keeps its pictures too, however long ago that was.
use crate::ui::picture::{self, Pic};
use gpui_kit::{App, EntityId, Image, ImageFormat, Pixels, RenderImage, Size, px, size};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most kept for pictures out of view (as decoded, in bytes).
const MOST: usize = 48 << 20;
/// The largest file of a picture that is shown.
const FILE_MOST: usize = 8_000_000;
/// The largest height of a picture in an answer, as a drawing's.
pub const TALL: f32 = 420.;

/// A picture: in a message (a data: URL, by what is in it; `true`: in an answer, where it is drawn larger), a file, on the web.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key { Data(u64, bool), File(PathBuf), Web(Arc<str>) }
enum State { /** not decoded: not asked for yet, or let go */ No, Here(Arc<RenderImage>), /** the toolkit decodes it (a drawing) */ Drawing(Arc<Image>, Arc<RenderImage>), /** no picture Tern draws */ Never }
struct Kept { state: State, size: Option<Size<Pixels>>, /** the file when its size was read, and when the picture was */ stamp: String, drawn: String, looked: Option<Instant>, /** its size is looked at; it is read to be drawn */ looking: bool, reading: bool, bytes: usize, seen: HashMap<EntityId, u64>, last: u64 }
impl Kept { fn new() -> Self { Kept { state: State::No, size: None, stamp: String::new(), drawn: String::new(), looked: None, looking: false, reading: false, bytes: 0, seen: HashMap::new(), last: 0 } } }
#[cfg(not(test))] fn arrived() -> Vec<Got> { GOT.with(|g| std::mem::take(&mut *g.lock().unwrap_or_else(|e| e.into_inner()))) }
struct Got { key: Key, stamp: String, /** only its size was asked for */ look: bool, /** None: as it was */ new: Option<(Option<Size<Pixels>>, Option<Arc<RenderImage>>, bool)> }
/// What was read and is not taken in yet (the window's thread has it; a test's threads each have their own).
type Inbox = Arc<Mutex<Vec<Got>>>;
thread_local! { static GOT: Inbox = Default::default(); }
#[derive(Default)]
struct Shelf { kept: HashMap<Key, Kept>, drawings: HashMap<u64, Kept>, /** how often each view was drawn, and where it is */ draws: HashMap<EntityId, (u64, u64, u64)>, windows: HashMap<u64, u64>, tick: u64, full: bool, /** not kept any more: the window's own copies of them go too */ gone: Vec<Gone>, #[cfg(test)] read: usize }
enum Gone { Small(Arc<RenderImage>), Drawing(Arc<Image>, Arc<RenderImage>) }
thread_local! { static SHELF: RefCell<Shelf> = Default::default(); static NOW: Cell<Option<EntityId>> = const { Cell::new(None) }; }

// ------------------------------------------------------------------------------------------- what is on screen
/// A window is drawn: the parts it places now are the ones on screen.
pub fn window_begins(win: u64, cx: &mut App) { SHELF.with(|s| { let mut s = s.borrow_mut(); s.take(); *s.windows.entry(win).or_default() += 1; }); settle(cx); }
pub fn window_closed(win: u64) { SHELF.with(|s| { s.borrow_mut().windows.remove(&win); }); }
/// This view is in that window now.
pub fn placed(win: u64, view: EntityId) { SHELF.with(|s| { let mut s = s.borrow_mut(); let n = s.windows.get(&win).copied().unwrap_or(0); let d = s.draws.entry(view).or_default(); (d.1, d.2) = (win, n); }); }
/// This view is drawn: what it does not ask for now is not in it any more.
pub fn view_draws(view: EntityId) { NOW.with(|n| n.set(Some(view))); SHELF.with(|s| s.borrow_mut().draws.entry(view).or_default().0 += 1); }
/// (laying out and painting) The view this is in.
pub fn in_view_of(window: &gpui_kit::Window) { let v = window.current_view(); if SHELF.with(|s| s.borrow().draws.contains_key(&v)) { NOW.with(|n| n.set(Some(v))); } }
pub fn view_gone(view: EntityId) { let _ = SHELF.try_with(|s| if let Ok(mut s) = s.try_borrow_mut() { s.draws.remove(&view); }); }
impl Shelf {
    fn mark(&mut self, k: &Key) { self.tick += 1; let Some(v) = NOW.with(|n| n.get()) else { return }; let d = self.draws.get(&v).map_or(0, |d| d.0); if let Some(x) = self.kept.get_mut(k) { x.seen.insert(v, d); x.last = self.tick; } }
    fn in_view(&self, k: &Kept) -> bool { k.seen.iter().any(|(v, n)| self.draws.get(v).is_some_and(|(d, win, w)| n + 1 >= *d && self.windows.get(win).is_some_and(|now| w + 1 >= *now))) }
    /// What was read is taken in.
    fn take(&mut self) { #[cfg(not(test))] self.take_in(arrived()); }
    fn take_in(&mut self, got: Vec<Got>) {
        for g in got {
            let Some(k) = self.kept.get_mut(&g.key) else { continue };
            if g.look { k.looking = false; } else { k.reading = false; } (k.looked, k.stamp) = (Some(Instant::now()), g.stamp);
            let Some((size, im, never)) = g.new else { continue };
            if size.is_some() || never { k.size = size; }
            // (only its size: the picture that is here stays until the new one is read, where it is drawn)
            if im.is_none() && !never { if matches!(k.state, State::Never) { k.state = State::No; } continue }
            k.drawn = k.stamp.clone(); #[cfg(test)] { self.read += 1; } k.bytes = im.as_ref().map_or(0, |i| weight(i)); self.full |= k.bytes > 0;
            // (a file that was written again: its older picture)
            if let State::Here(old) = std::mem::replace(&mut k.state, match im { Some(i) => State::Here(i), None => State::Never }) { self.gone.push(Gone::Small(old)); }
        }
    }
    /// Over the limit: the ones out of view the longest go. Never one in view (it would come again).
    fn let_go(&mut self, most: usize) {
        self.full = false;
        let mut used: usize = self.kept.values().chain(self.drawings.values()).map(|k| k.bytes).sum();
        if used > most {
            let mut off: Vec<(u64, Result<Key, u64>)> = self.kept.iter().filter(|(_, k)| k.bytes > 0 && !self.in_view(k)).map(|(n, k)| (k.last, Ok(n.clone()))).chain(self.drawings.iter().filter(|(_, k)| k.bytes > 0 && !self.in_view(k)).map(|(n, k)| (k.last, Err(*n)))).collect();
            off.sort_by_key(|x| x.0);
            for (_, n) in off {
                if used <= most { break }
                match n { Ok(n) => if let Some(k) = self.kept.get_mut(&n) { used -= std::mem::take(&mut k.bytes); if let State::Here(i) = std::mem::replace(&mut k.state, State::No) { self.gone.push(Gone::Small(i)); } }, Err(n) => if let Some(k) = self.drawings.remove(&n) { used -= k.bytes; if let State::Drawing(i, r) = k.state { self.gone.push(Gone::Drawing(i, r)); } } }
            }
        }
        // (what is known of a picture is small, but not for ever)
        if self.kept.len() > 4000 { let old: Vec<Key> = self.kept.iter().filter(|(_, k)| k.bytes == 0 && !k.reading && !k.looking && !self.in_view(k)).map(|x| x.0.clone()).collect(); for k in old { self.kept.remove(&k); } }
        let draws = &self.draws; for k in self.kept.values_mut() { if k.seen.len() > 8 { k.seen.retain(|v, _| draws.contains_key(v)); } }
    }
}
fn weight(i: &RenderImage) -> usize { let s = i.size(0); (s.width.0.max(1) as usize * s.height.0.max(1) as usize * 4 * i.frame_count()).max(1) }
/// (from a drawing) Some may have to go.
fn settle(cx: &mut App) {
    for g in SHELF.with(|s| { let mut s = s.borrow_mut(); if s.full { s.let_go(MOST); } std::mem::take(&mut s.gone) }) { match g { Gone::Small(i) => cx.drop_image(i, None), Gone::Drawing(i, r) => { cx.drop_image(r, None); i.remove_asset(cx); } } }
}
/// A picture the toolkit decoded goes, from the graphics memory too.
pub fn forget(i: Arc<Image>, window: &mut gpui_kit::Window, cx: &mut App) { if let Some(r) = i.clone().get_render_image(window, cx) { cx.drop_image(r, Some(window)); } i.remove_asset(cx); }

// ------------------------------------------------------------------------------------------- reading
type Job = Box<dyn FnOnce() + Send>;
/// One after the other, on a thread of their own; what came is taken in at the next drawing, which it asks for.
fn later(f: impl FnOnce() -> Got + Send + 'static) {
    static TO: std::sync::OnceLock<std::sync::mpsc::Sender<Job>> = std::sync::OnceLock::new();
    let to = TO.get_or_init(|| { let (tx, rx) = std::sync::mpsc::channel::<Job>(); std::thread::spawn(move || for f in rx { f(); }); tx });
    // (a test says itself when: `test_pump`; the last sender let go by this thread would wake a test that is over)
    let told = if cfg!(test) { None } else { super::chat::rows::RICH_READY.with(|r| r.borrow().clone()) };
    let to_here = GOT.with(|g| g.clone()); #[cfg(test)] BUSY.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _ = to.send(Box::new(move || { came(f(), &to_here, told); #[cfg(test)] BUSY.fetch_sub(1, std::sync::atomic::Ordering::SeqCst); }));
}
fn came(g: Got, to: &Inbox, told: Option<futures::channel::mpsc::UnboundedSender<()>>) {
    let new = g.new.is_some(); to.lock().unwrap_or_else(|e| e.into_inner()).push(g);
    if new && let Some(t) = told { let _ = t.unbounded_send(()); }
}
/// As large as it is drawn at most (twice, for sharp screens): in a message; elsewhere, by its height and in all.
fn drawn_at(own: Size<Pixels>, thumb: bool) -> Size<Pixels> {
    if thumb { return picture::fit(own, px(720.), px(960.), false) }
    let s = picture::fit(own, px(picture::ANY), px(TALL * 2.), false); let all = f32::from(s.width) * f32::from(s.height); let k = (2_000_000. / all.max(1.)).sqrt().min(1.);
    size(s.width * k, s.height * k)
}
/// Whether an answer has to say how wide a picture is drawn (`limit_pictures`): it is higher than a drawing may be, or was
/// made smaller.
pub fn limited(own: Size<Pixels>) -> Option<Size<Pixels>> {
    if own.height > px(TALL) { return Some(picture::fit(own, px(picture::ANY), px(TALL), false)) }
    (drawn_at(own, false).width < own.width).then_some(own)
}
/// A large still picture (a screenshot, a photo): made small from its own pixels. Decoded whole as the window needs it, one of
/// 3456 × 2234 took 90 MB for a moment.
fn made_small(f: ImageFormat, b: &[u8], own: Option<Size<Pixels>>, thumb: bool) -> Option<Arc<RenderImage>> {
    use image::{DynamicImage, ImageDecoder as _};
    let (own, f) = (own?, match f { ImageFormat::Png => image::ImageFormat::Png, ImageFormat::Jpeg => image::ImageFormat::Jpeg, _ => return None }); let to = drawn_at(own, thumb);
    if to.width * 2. > own.width || to.height * 2. > own.height { return None }
    let mut d = image::ImageReader::with_format(std::io::Cursor::new(b), f).into_decoder().ok()?; let turn = d.orientation().ok()?; let side = d.dimensions();
    let (w, h) = (f32::from(to.width).round().max(1.) as u32, f32::from(to.height).round().max(1.) as u32); let (w, h) = if (side.0 as f32) == f32::from(own.width) { (w, h) } else { (h, w) };
    let mut small = DynamicImage::from_decoder(d).ok()?.thumbnail_exact(w, h); small.apply_orientation(turn);
    let mut px = small.into_rgba8(); for p in px.chunks_exact_mut(4) { p.swap(0, 2); }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(px)])))
}
fn decode(f: ImageFormat, b: Vec<u8>, own: Option<Size<Pixels>>, thumb: bool, svg: gpui_kit::SvgRenderer) -> Option<Arc<RenderImage>> {
    if let Some(i) = made_small(f, &b, own, thumb) { return Some(i) }
    let i = Image::from_bytes(f, b).to_image_data(svg).ok()?; if f == ImageFormat::Svg { return Some(i) }
    let s = i.size(0); let was = size(px(s.width.0 as f32), px(s.height.0 as f32)); let to = drawn_at(own.unwrap_or(was), thumb);
    if to.width >= was.width { return Some(i) }
    let (w, h) = (f32::from(to.width).round().max(1.) as u32, f32::from(to.height).round().max(1.) as u32);
    let frames: Vec<image::Frame> = (0..i.frame_count()).filter_map(|n| {
        let s = i.size(n); let v = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(s.width.0 as u32, s.height.0 as u32, i.as_bytes(n)?)?;
        Some(image::Frame::from_parts(image::imageops::resize(&v, w, h, image::imageops::FilterType::Triangle), 0, 0, i.delay(n)))
    }).collect();
    Some(Arc::new(RenderImage::new(frames)))
}
fn format_of(b: &[u8]) -> ImageFormat {
    match image::guess_format(b) { Ok(image::ImageFormat::Jpeg) => ImageFormat::Jpeg, Ok(image::ImageFormat::Gif) => ImageFormat::Gif, Ok(image::ImageFormat::WebP) => ImageFormat::Webp, Ok(image::ImageFormat::Bmp) => ImageFormat::Bmp, Ok(image::ImageFormat::Tiff) => ImageFormat::Tiff, Ok(image::ImageFormat::Ico) => ImageFormat::Ico, Ok(_) => ImageFormat::Png, Err(_) => ImageFormat::Svg }
}
fn file_format(p: &Path) -> Option<ImageFormat> { Some(match p.extension()?.to_str()?.to_ascii_lowercase().as_str() { "png" => ImageFormat::Png, "jpg" | "jpeg" => ImageFormat::Jpeg, "gif" => ImageFormat::Gif, "webp" => ImageFormat::Webp, "svg" => ImageFormat::Svg, "bmp" => ImageFormat::Bmp, _ => return None }) }
/// A file looked at: read only when it changed, or when it is to be drawn and is not here. Without `draw`: only its size.
fn read_file(p: PathBuf, had: Option<String>, draw: Option<gpui_kit::SvgRenderer>) -> Got {
    let key = Key::File(p.clone()); let p = if p.to_string_lossy().contains('%') && !p.exists() { PathBuf::from(crate::core::opener::percent_decode(&p.to_string_lossy())) } else { p };
    let (stamp, look) = (crate::core::memo::stamp(&[&p]), draw.is_none());
    if had.as_deref() == Some(&stamp) { return Got { key, stamp, look, new: None } }
    let r = (|| { use std::io::Read;
        let f = file_format(&p)?; let mut o = std::fs::File::open(&p).ok()?; if !o.metadata().ok()?.is_file() || o.metadata().ok()?.len() as usize > FILE_MOST { return None }
        let mut b = vec![]; o.by_ref().take(picture::HEAD as u64).read_to_end(&mut b).ok()?; let mut own = picture::size_in(f, &b);
        if draw.is_some() || own.is_none() { o.read_to_end(&mut b).ok()?; own = own.or_else(|| picture::size_in(f, &b)); }
        let Some(svg) = draw else { return Some((own, None, false)) };
        let im = decode(f, b, own, false, svg)?; Some((own, Some(im), false)) })();
    Got { key, stamp, look, new: Some(r.unwrap_or((None, None, true))) }
}

// ------------------------------------------------------------------------------------------- asking
/// A picture in a message (a data: URL). Its size is known at once; it is decoded once, in the background. None: not one.
pub fn of_url(url: &str, answer: bool, cx: &App) -> Option<Pic> {
    let key = Key::Data(url_id(url), answer);
    let (state, size, go) = SHELF.with(|s| { let mut s = s.borrow_mut(); s.take();
        let k = s.kept.entry(key.clone()).or_insert_with(|| { let mut k = Kept::new(); match head_of(url) { Some(s) => k.size = s, None => k.state = State::Never } k });
        let go = matches!(k.state, State::No) && !k.reading; if go { k.reading = true; }
        let r = (match &k.state { State::Here(i) => Some(Some(i.clone())), State::Never => None, _ => Some(None) }, k.size, go); s.mark(&key); r });
    let state = state?;
    if go { let (u, svg) = (url.to_string(), cx.svg_renderer()); later(move || {
        use base64::Engine; let im = url_parts(&u).and_then(|(f, b)| decode(f, base64::engine::general_purpose::STANDARD.decode(b).ok()?, size, !answer, svg));
        let own = size.or_else(|| im.as_ref().map(|i| { let s = i.size(0); gpui_kit::size(px(s.width.0 as f32), px(s.height.0 as f32)) })); let never = im.is_none(); Got { key, stamp: String::new(), look: false, new: Some((own, im, never)) } }); }
    Some(match state { Some(i) => Pic::Small(i, size.unwrap_or_default()), None => Pic::Soon(size) })
}
/// The whole picture of a message.
pub fn whole(url: &str) -> Option<Arc<Image>> { use base64::Engine; let (f, b) = url_parts(url)?; Some(Arc::new(Image::from_bytes(f, base64::engine::general_purpose::STANDARD.decode(b).ok()?))) }
/// How large the picture of an answer is; read in the background. None: not known yet (one on the web: once it was read).
/// Some(None): no picture Tern draws.
pub fn size_of(key: &Key) -> Option<Option<Size<Pixels>>> {
    let (r, go) = SHELF.with(|s| { let mut s = s.borrow_mut(); s.take(); let k = s.kept.entry(key.clone()).or_insert_with(Kept::new);
        // (a file is looked at again when it is drawn again)
        let go = matches!(key, Key::File(_)) && !k.looking && !k.reading && k.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(250)); if go { k.looking = true; }
        // (one that changed is read whole again only where it is drawn)
        (if matches!(k.state, State::Never) { Some(None) } else { k.size.map(Some) }, go.then(|| k.looked.map(|_| k.stamp.clone()))) });
    if let (Some(had), Key::File(p)) = (go, key) { let p = p.clone(); later(move || read_file(p, had, None)); }
    r
}
/// The same for a picture an answer names by `uri` (a data: URL says it itself).
pub fn size_named(uri: &str) -> Option<Option<Size<Pixels>>> {
    let k = key_of(uri); if !matches!(k, Key::Data(..)) { return size_of(&k) }
    SHELF.with(|s| { let mut s = s.borrow_mut(); let k = s.kept.entry(k).or_insert_with(|| { let mut k = Kept::new(); match head_of(uri) { Some(s) => k.size = s, None => k.state = State::Never } k }); if matches!(k.state, State::Never) { Some(None) } else { k.size.map(Some) } })
}
/// What the text of an answer draws for a picture in it.
pub fn source_of(uri: &gpui_kit::SharedUri) -> gpui_kit::ImageSource {
    let uri = uri.clone();
    gpui_kit::ImageSource::Custom(Arc::new(move |window, cx| {
        in_view_of(window); let key = key_of(&uri);
        let r = if matches!(key, Key::Data(..)) { match of_url(&uri, true, cx) { Some(Pic::Small(i, _)) => Some(Some(i)), Some(_) => None, None => Some(None) } } else { want(&key, cx) };
        r.map(|i| i.ok_or_else(|| gpui_kit::ImageCacheError::Asset("no picture".into())))
    }))
}
/// The picture itself, for a place in view or nearly. None: being read. Some(None): it cannot be drawn.
pub fn want(key: &Key, cx: &mut App) -> Option<Option<Arc<RenderImage>>> {
    let (r, go) = SHELF.with(|s| { let mut s = s.borrow_mut(); s.take(); let k = s.kept.entry(key.clone()).or_insert_with(Kept::new);
        // (also while its size is looked at: that says nothing when the file is as it was, and nothing would draw it)
        let here = !matches!(k.state, State::No); // (`size_of` found that the file was written again: now)
        let old = k.stamp != k.drawn || k.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(250));
        // (its size comes first, which has it drawn again: without one, all of an answer's pictures are in one place, in view)
        let sized = k.size.is_some() || k.looked.is_some() || !matches!(key, Key::File(_));
        if !sized { s.mark(key); return (None, Err(())) }
        let go = !k.reading && (!here || old && matches!(key, Key::File(_))); if go { k.reading = true; }
        let r = match &k.state { State::Here(i) => Some(Some(i.clone())), State::Never => Some(None), _ => None };
        let had = go.then(|| here.then(|| k.drawn.clone())); s.mark(key); (r, Ok(had)) });
    let Ok(go) = go else { size_of(key); return None };
    if let Some(had) = go { let svg = cx.svg_renderer(); match key {
        Key::File(p) => { let p = p.clone(); later(move || read_file(p, had, Some(svg))); }
        Key::Web(u) => { use gpui_kit::http_client::HttpClient as _; let to_here = GOT.with(|g| g.clone()); let (u, key) = (u.clone(), key.clone()); let get = cx.http_client().get(&u, ().into(), true); let told = super::chat::rows::RICH_READY.with(|r| r.borrow().clone());
            cx.background_executor().spawn(async move { use futures::AsyncReadExt as _;
                let body = async { let mut r = get.await.ok()?; if !r.status().is_success() { return None } let mut b = vec![]; r.body_mut().read_to_end(&mut b).await.ok()?; Some(b) }.await;
                let r = body.and_then(|b| { let f = format_of(&b); let own = picture::size_in(f, &b); let im = decode(f, b, own, false, svg)?; let s = im.size(0); Some((own.or(Some(size(px(s.width.0 as f32), px(s.height.0 as f32)))), Some(im), false)) });
                came(Got { key, stamp: String::new(), look: false, new: Some(r.unwrap_or((None, None, true))) }, &to_here, told); }).detach(); }
        Key::Data(..) => {} } }
    settle(cx); r
}
/// A drawing the toolkit decodes (a diagram, a page's preview) is drawn, `bytes` large: it goes too when it is out of view.
pub fn drawing(im: &Arc<Image>, r: &Arc<RenderImage>, cx: &mut App) {
    SHELF.with(|s| { let mut s = s.borrow_mut(); s.tick += 1; let tick = s.tick; let v = NOW.with(|n| n.get()); let d = v.and_then(|v| s.draws.get(&v)).map_or(0, |d| d.0);
        let k = s.drawings.entry(im.id()).or_insert_with(Kept::new); let new = k.bytes == 0; if new { k.state = State::Drawing(im.clone(), r.clone()); k.bytes = weight(r); } k.last = tick; if let Some(v) = v { k.seen.insert(v, d); } s.full |= new; });
    settle(cx);
}
/// The picture an answer's Markdown names (`![…](uri)`): where it is.
pub fn key_of(uri: &str) -> Key {
    if uri.starts_with("http:") || uri.starts_with("https:") { return Key::Web(uri.into()) }
    if uri.starts_with("data:") { return Key::Data(url_id(uri), true) }
    Key::File(PathBuf::from(uri.strip_prefix("file://").unwrap_or(uri)))
}
fn url_parts(url: &str) -> Option<(ImageFormat, &str)> {
    let (mime, b64) = url.strip_prefix("data:")?.split_once(";base64,")?;
    Some((match mime { "image/jpeg" => ImageFormat::Jpeg, "image/gif" => ImageFormat::Gif, "image/webp" => ImageFormat::Webp, "image/svg+xml" => ImageFormat::Svg, _ => ImageFormat::Png }, b64))
}
/// Its size as its first bytes say it. None: not a picture's URL.
pub fn head_of(url: &str) -> Option<Option<Size<Pixels>>> {
    use base64::Engine; let (f, b) = url_parts(url)?;
    // (whole groups of four letters)
    let h = b.as_bytes().get(..(picture::HEAD / 3 * 4).min(b.len() / 4 * 4))?; let h = base64::engine::general_purpose::STANDARD.decode(h).ok()?; Some(picture::size_in(f, &h))
}
/// Which picture a data: URL is: its length, its start, its end (a PNG's checksums are there) and pieces in between. The whole
/// of it is megabytes, and it is asked for at every drawing.
fn url_id(url: &str) -> u64 {
    use std::hash::{Hash, Hasher}; let b = url.as_bytes(); let n = b.len(); let mut h = std::collections::hash_map::DefaultHasher::new(); n.hash(&mut h);
    if n <= 8192 { b.hash(&mut h); return h.finish() }
    b[..1024].hash(&mut h); b[n - 1024..].hash(&mut h); for i in 1..64 { let at = n / 64 * i; b[at..(at + 32).min(n)].hash(&mut h); }
    h.finish()
}
/// Tests: how many are being read or wait for it.
#[cfg(test)] pub static BUSY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// (tests, measuring) How many are decoded, and their bytes.
#[cfg(any(test, feature = "measure"))]
pub fn held() -> (usize, usize) { SHELF.with(|s| { let mut s = s.borrow_mut(); s.take(); let v: Vec<usize> = s.kept.values().chain(s.drawings.values()).map(|k| k.bytes).filter(|b| *b > 0).collect(); (v.len(), v.iter().sum()) }) }
#[cfg(test)] pub fn is_here(k: &Key) -> bool { SHELF.with(|s| { let mut s = s.borrow_mut(); s.take(); s.kept.get(k).is_some_and(|k| matches!(k.state, State::Here(_))) }) }
/// Tests: what was read meanwhile is taken in, at the start of a frame (the app is told by `came`). Whether something is new.
#[cfg(test)] pub fn test_pump() -> bool { let v = GOT.with(|g| std::mem::take(&mut *g.lock().unwrap())); let new = v.iter().any(|g| g.new.is_some()); SHELF.with(|s| s.borrow_mut().take_in(v)); new }
/// How many were read so far.
#[cfg(test)] pub fn read() -> usize { SHELF.with(|s| { let mut s = s.borrow_mut(); s.take(); s.read }) }
#[cfg(test)] pub fn let_go_over(most: usize) { SHELF.with(|s| s.borrow_mut().let_go(most)); }
#[cfg(test)]
mod tests {
    use super::*;
    /// Made small from its own pixels: its colours, its shape, and turned as the photo says; a picture nearly as small as it is
    /// drawn is left to the toolkit.
    #[test]
    fn a_large_picture_is_made_small_with_its_colours() {
        let of = |w: u32, h: u32| image::RgbImage::from_fn(w, h, |x, _| if x < w / 2 { image::Rgb([250, 10, 20]) } else { image::Rgb([10, 20, 250]) });
        let mut b = std::io::Cursor::new(vec![]); image::DynamicImage::from(of(3000, 1500)).write_to(&mut b, image::ImageFormat::Png).unwrap();
        let i = made_small(ImageFormat::Png, b.get_ref(), Some(size(px(3000.), px(1500.))), true).unwrap(); let s = i.size(0); assert_eq!((s.width.0, s.height.0), (720, 360));
        let p = i.as_bytes(0).unwrap(); assert_eq!((&p[..4], &p[719 * 4..720 * 4]), (&[20u8, 10, 250, 255][..], &[250u8, 20, 10, 255][..]), "blue, green, red, as the window has them");
        assert!(made_small(ImageFormat::Png, b.get_ref(), Some(size(px(1000.), px(500.))), true).is_none());
        // a photo taken with the camera turned (6: a quarter to the right)
        let mut j = std::io::Cursor::new(vec![]); image::DynamicImage::from(of(3000, 1500)).write_to(&mut j, image::ImageFormat::Jpeg).unwrap(); let j = j.into_inner();
        let mut tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec(); tiff.extend([6, 0, 0, 0, 0, 0, 0, 0]);
        let mut b = vec![0xff, 0xd8, 0xff, 0xe1]; b.extend(((tiff.len() + 8) as u16).to_be_bytes()); b.extend(b"Exif\0\0"); b.extend(&tiff); b.extend(&j[2..]);
        let own = picture::size_in(ImageFormat::Jpeg, &b); assert_eq!(own, Some(size(px(1500.), px(3000.)))); let i = made_small(ImageFormat::Jpeg, &b, own, true).unwrap(); let s = i.size(0); assert_eq!((s.width.0, s.height.0), (480, 960));
        let p = i.as_bytes(0).unwrap(); assert!(p[2] > 200 && p[0] < 60, "red above"); let e = p.len() - 4; assert!(p[e] > 200 && p[e + 2] < 60, "blue below");
    }
}
