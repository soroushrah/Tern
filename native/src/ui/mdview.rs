//! (0.18.0) A Markdown file as Code, Split or Preview: the preview is drawn by the chat's own Markdown
//! view, from the editor's text as it is typed. Its pictures are the ones next to the file (another machine's are
//! fetched in the background and kept, a bounded amount), its links open as everywhere (ui/opener.rs).
#[allow(unused_imports)] use crate::ui::parts::{CENTER};
use crate::core::opener;
use crate::core::remote;
use crate::theme::Theme;
use crate::ui::chat::rows;
use crate::ui::kit::*;
use crate::ui::opener::Source;
use crate::ui::shell::Workspace;
use gpui_component::input::{EditorState, Rope};
use gpui_component::text::{markdown_ast, FrontmatterPlugin, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextViewState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, Context, Entity, ImageSource, SharedString, Window};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode { Code, Split, Preview }
impl Mode {
    fn of(s: &str) -> Mode { match s { "split" => Mode::Split, "preview" => Mode::Preview, _ => Mode::Code } }
    fn id(self) -> &'static str { match self { Mode::Code => "", Mode::Split => "split", Mode::Preview => "preview" } }
}
struct Drawn { of: Rope, view: Entity<TextViewState> }
/// A ```mermaid block, drawn as its diagram in the text's own place (the text lays out only what shows of it).
struct Diagrams { t: Theme, path: String }
impl MarkdownPlugin for Diagrams {
    fn is_block(&self) -> bool { true }
    fn name(&self) -> &str { "diagram" }
    fn parse(&self, node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let markdown_ast::Node::Code(c) = node else { return None };
        // (one still being typed has no end yet: its text)
        let source = cx.node_source(node)?;
        if !c.lang.as_deref().is_some_and(|l| l.eq_ignore_ascii_case("mermaid")) || source.lines().count() < 2 || !source.trim_end().ends_with("```") { return None }
        Some(MarkdownNode::new("diagram", c.value.clone()).text(c.value.clone()).markdown(source.to_string()))
    }
    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        let code = node.data::<String>().map(|c| c.as_str()).unwrap_or(""); let at = node.source_range().map(|r| r.start).unwrap_or(0);
        rows::rich_block(&self.t, "mermaid", code, &format!("mdp:{}-{at}", self.path))
    }
}
#[derive(Default)]
pub struct MdView { modes: RefCell<HashMap<String, Mode>>, drawn: RefCell<HashMap<String, Drawn>> }

pub fn is_md(path: &str) -> bool { let p = path.to_ascii_lowercase(); [".md", ".mdx", ".markdown"].iter().any(|e| p.ends_with(e)) }

// ---------------------------------------------------------------- pictures
enum State { Coming, Here(Arc<gpui_kit::Image>), /** not now (the link is down, not there): asked again later */ Failed(Instant), /** too large, or no picture */ Never }
struct Pic { state: State, /** its size drawn (bytes), once known */ size: usize, /** the preview draw it was last in */ seen: u64 }
/// The pictures of previews, by their full path (tern:// ones too).
static PICS: Mutex<Option<HashMap<String, Pic>>> = Mutex::new(None);
/// Counts preview draws: a picture not in the last few is off screen.
static DRAWS: AtomicU64 = AtomicU64::new(0);
/// The most kept for pictures off screen (as drawn, in bytes), and the largest file shown.
const PICS_MAX: usize = 64 << 20;
const PIC_MAX: usize = 8 << 20;
const AGAIN: Duration = Duration::from_secs(5);
fn pic_format(p: &str) -> Option<gpui_kit::ImageFormat> { use gpui_kit::ImageFormat::*; Some(match p.rsplit('.').next()?.to_ascii_lowercase().as_str() { "png" => Png, "jpg" | "jpeg" => Jpeg, "gif" => Gif, "webp" => Webp, "svg" => Svg, "bmp" => Bmp, _ => return None }) }
/// Read a picture where it is (in the background).
fn fetch(path: &str) -> State {
    use base64::Engine;
    let Some(f) = pic_format(path) else { return State::Never }; let mut b: Vec<u8> = vec![]; let later = || State::Failed(Instant::now());
    if !remote::is_remote(path) {
        match std::fs::metadata(path) { Ok(m) if m.len() as usize > PIC_MAX => return State::Never, Err(_) => return later(), _ => {} }
        match std::fs::read(path) { Ok(x) => b = x, Err(_) => return later() }
    } else { loop {
        let Ok(v) = remote::call(path, "fs", serde_json::json!({"op": "get", "path": path, "offset": b.len()})) else { return later() };
        if v["size"].as_u64().unwrap_or(0) as usize > PIC_MAX || b.len() > PIC_MAX { return State::Never }
        let Ok(part) = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap_or("")) else { return later() };
        let end = v["eof"].as_bool().unwrap_or(true) || part.is_empty(); b.extend(part); if end { break }
    } }
    State::Here(Arc::new(gpui_kit::Image::from_bytes(f, b)))
}
/// The pictures to let go: over the limit, the ones off screen the longest. Never one on screen (it would come again).
fn over(m: &HashMap<String, Pic>, now: u64, max: usize) -> Vec<String> {
    let mut used: usize = m.values().map(|p| p.size).sum(); let mut off: Vec<(&String, &Pic)> = m.iter().filter(|(_, p)| p.size > 0 && p.seen + 8 < now).collect(); off.sort_by_key(|x| x.1.seen);
    off.into_iter().take_while(|(_, p)| { let go = used > max; used -= p.size; go }).map(|x| x.0.clone()).collect()
}
fn let_go(p: Option<Pic>, cx: &mut App) { if let Some(Pic { state: State::Here(i), .. }) = p { i.remove_asset(cx); } }
/// A picture, read once in the background and drawn when it came.
fn kept_picture(path: String) -> ImageSource {
    ImageSource::Custom(Arc::new(move |window, cx| {
        let now = DRAWS.load(Relaxed);
        let have = { let mut g = PICS.lock().unwrap_or_else(|e| e.into_inner()); let m = g.get_or_insert_default();
            match m.get_mut(&path) {
                Some(p) => { p.seen = now; match &p.state { State::Here(i) => Some(i.clone()), State::Failed(t) if t.elapsed() > AGAIN => { p.state = State::Coming; None } _ => return None } }
                None => { m.insert(path.clone(), Pic { state: State::Coming, size: 0, seen: now }); None }
            } };
        if let Some(i) = have {
            let r = i.use_render_image(window, cx)?;
            let old: Vec<Pic> = { let mut g = PICS.lock().unwrap_or_else(|e| e.into_inner()); let m = g.get_or_insert_default();
                let new = m.get_mut(&path).is_some_and(|p| { let first = p.size == 0; if first { let s = r.size(0); p.size = (s.width.0.max(1) as usize * s.height.0.max(1) as usize * 4 * r.frame_count()).max(1); } first });
                if new { over(m, now, PICS_MAX).iter().filter_map(|k| m.remove(k)).collect() } else { vec![] } };
            for p in old { let_go(Some(p), cx); }
            return Some(Ok(r))
        }
        let p = path.clone();
        cx.spawn(async move |cx| {
            let q = p.clone(); let got = cx.background_executor().spawn(async move { fetch(&q) }).await;
            cx.update(|cx| {
                // (its preview closed meanwhile: not kept)
                if let Some(x) = PICS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.get_mut(&p)) { x.state = got; }
                cx.refresh_windows();
            });
        }).detach();
        None
    }))
}
/// Whether a preview's picture is here (tests).
#[cfg(test)] pub fn has_picture(path: &str) -> bool { PICS.lock().unwrap().as_ref().and_then(|m| m.get(path)).is_some_and(|p| matches!(p.state, State::Here(_))) }
/// Where a picture of the file `at` is: relative to it; from the top (`/docs/a.png`): the project's folder.
fn picture_path(uri: &str, at: &str, root: &str) -> String {
    let u = uri.strip_prefix("file://").unwrap_or(uri); let u = opener::percent_decode(u.split(['?', '#']).next().unwrap_or(u));
    let (id, host_at) = remote::split(at).map(|x| (Some(x.0), x.1.to_string())).unwrap_or((None, at.to_string())); let host_root = remote::split(root).map(|x| x.1.to_string()).unwrap_or_else(|| root.to_string());
    let p = if u.starts_with(&format!("{}/", host_root.trim_end_matches('/'))) || uri.starts_with("file://") { u } else if u.starts_with('/') { format!("{host_root}{u}") } else { format!("{}/{u}", host_at.rsplit_once('/').map(|x| x.0).unwrap_or("")) };
    let mut v: Vec<&str> = vec![]; for s in p.split('/') { match s { "" | "." => {} ".." => { v.pop(); } s => v.push(s) } }
    let p = format!("/{}", v.join("/"));
    match id { Some(id) => remote::join(id, &p), None => p }
}
fn picture(uri: &str, at: &str, root: &str) -> ImageSource {
    let l = uri.to_ascii_lowercase();
    if l.starts_with("http:") || l.starts_with("https:") || l.starts_with("data:") { return ImageSource::from(uri.to_string()) }
    kept_picture(picture_path(uri, at, root))
}

/// GitHub's anchor of a heading: "What's new?" → "whats-new".
fn anchor(h: &str) -> String { h.trim().to_lowercase().chars().filter_map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { Some(c) } else if c == ' ' { Some('-') } else { None }).collect() }

impl Workspace {
    pub fn md_mode(&self, path: &str) -> Mode {
        if !is_md(path) { return Mode::Code }
        *self.mdv.modes.borrow_mut().entry(path.to_string()).or_insert_with(|| Mode::of(&self.saved.settings.md_view))
    }
    /// Code / Split / Preview of a file: also how the next Markdown file opens.
    pub fn set_md_mode(&mut self, path: &str, m: Mode, cx: &mut Context<Self>) {
        self.mdv.modes.borrow_mut().insert(path.to_string(), m); self.saved.settings.md_view = m.id().into(); self.persist(); self.redraw(CENTER, cx);
    }
    /// A place in the text was asked for (a search hit, `a.md:12`): the text shows.
    pub fn md_show_code(&mut self, path: &str) { if self.mdv.modes.borrow().get(path) == Some(&Mode::Preview) || (is_md(path) && self.md_mode(path) == Mode::Preview) { self.mdv.modes.borrow_mut().insert(path.to_string(), Mode::Code); } }
    /// Its tab closed: what was drawn is let go (the pictures too when no preview is left; else by their limit).
    pub fn md_forget(&mut self, path: &str, cx: &mut Context<Self>) {
        self.mdv.modes.borrow_mut().remove(path);
        if self.mdv.drawn.borrow_mut().remove(path).is_none() || !self.mdv.drawn.borrow().is_empty() { return }
        let all = PICS.lock().unwrap_or_else(|e| e.into_inner()).take(); for p in all.into_iter().flat_map(|m| m.into_values()) { let_go(Some(p), cx); }
    }
    /// Renamed or moved: it keeps its view.
    pub fn md_moved(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        let mode = self.mdv.modes.borrow().get(from).copied(); self.md_forget(from, cx);
        if let Some(m) = mode { self.mdv.modes.borrow_mut().insert(to.to_string(), m); }
    }
    /// Files changed on disk: their pictures are read again.
    pub fn md_files_changed(&mut self, paths: &[String], cx: &mut Context<Self>) {
        if self.mdv.drawn.borrow().is_empty() { return }
        let mut gone = false;
        for p in paths.iter().filter(|p| pic_format(p).is_some()) { let old = PICS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(p)); gone |= old.is_some(); let_go(old, cx); }
        // (the preview reads it again when it is drawn)
        if gone { self.redraw(crate::ui::parts::CENTER, cx); }
    }
    /// The row over the editor: the breadcrumbs, and a file's own views at its end.
    pub fn file_bar(&self, t: &Theme, path: &str, crumbs: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let md = is_md(path); let page = crate::ui::opener::is_page(path) && crate::ui::opener::can_bring(path);
        if !md && !page { return crumbs }
        let row = div().flex_none().w_full().flex().items_center().child(div().flex_1().min_w_0().overflow_hidden().child(crumbs));
        let btn = |id: &'static str, label: &'static str, on: bool| div().id(id).relative().child(probe(id)).flex_none().cursor_pointer().h(px(22.)).px(px(9.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).text_color(if on { t.tx } else { t.mu }).when(on, |d| d.bg(t.hover)).hover(|s| s.bg(t.hover)).child(label);
        if md {
            let now = self.md_mode(path);
            return row.child(div().flex_none().flex().mr(px(10.)).p(px(2.)).gap(px(2.)).rounded(px(8.)).bg(t.island2).children([("md-code", "Code", Mode::Code), ("md-split", "Split", Mode::Split), ("md-preview", "Preview", Mode::Preview)].map(|(id, l, m)| { let p = path.to_string(); btn(id, l, m == now).on_click(cx.listener(move |w, _, window, cx| { w.set_md_mode(&p, m, cx); if let Some(st) = w.editors.docs.get(&p).map(|d| d.state.clone()) { let f = gpui_kit::Focusable::focus_handle(st.read(cx), cx); window.focus(&f, cx); } })) }))).into_any_element()
        }
        let (p1, p2) = (path.to_string(), path.to_string());
        row.child(div().flex_none().flex().mr(px(10.)).gap(px(4.))
            .child(btn("pg-tern", "Open in Tern", false).on_click(cx.listener(move |w, _, _, cx| w.open_page(&p1, true, cx))))
            .child(btn("pg-browser", "Open in Browser", false).on_click(cx.listener(move |w, _, _, cx| w.open_page(&p2, false, cx))))).into_any_element()
    }
    /// What shows for an open file: its editor (`editor`), and for Markdown the preview beside it or alone.
    pub fn file_body(&self, t: &Theme, path: &str, st: &Entity<EditorState>, editor: impl FnOnce(&Self, &mut Window, &mut Context<Self>) -> AnyElement, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.md_mode(path) {
            Mode::Code => editor(self, window, cx),
            Mode::Split => { let e = editor(self, window, cx); div().flex_1().min_h_0().min_w_0().flex().child(div().flex_1().flex_basis(gpui_kit::relative(0.)).min_w_0().flex().flex_col().child(e)).child(div().w(px(1.)).flex_none().bg(t.bd)).child(div().flex_1().flex_basis(gpui_kit::relative(0.)).min_w_0().flex().flex_col().child(self.md_preview(t, path, st, cx))).into_any_element() }
            // the editor is not drawn: its keyboard stays with this, so every shortcut works; Find shows the text
            Mode::Preview => { let (p3, st3) = (path.to_string(), st.clone()); let f = gpui_kit::Focusable::focus_handle(st.read(cx), cx); let (p, st2) = (path.to_string(), st.clone());
                div().id("md-alone").flex_1().min_h_0().min_w_0().flex().flex_col().track_focus(&f).key_context("Input mode=editor")
                    .on_action(cx.listener(move |w, _: &gpui_component::input::Search, window, cx| w.md_then(&p, &st2, Box::new(gpui_component::input::Search), window, cx)))
                    .on_action(cx.listener(move |w, _: &gpui_component::input::Replace, window, cx| w.md_then(&p3, &st3, Box::new(gpui_component::input::Replace), window, cx)))
                    .child(self.md_preview(t, path, st, cx)).into_any_element() }
        }
    }
    /// What a preview shows now, as plain text (tests).
    #[cfg(test)] pub fn md_drawn_text(&self, path: &str, cx: &App) -> String { self.mdv.drawn.borrow().get(path).map(|d| d.view.read(cx).rendered_text().as_str().to_string()).unwrap_or_default() }
    /// An editor's shortcut while only the preview shows: Find and Replace run in the text, which comes back; one that
    /// changes text only brings it back (never a change nobody sees). False: not in Preview, or it needs no text shown.
    pub fn md_cmd_in_preview(&mut self, id: &str, path: &str, st: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.md_mode(path) != Mode::Preview || id == "GotoLine" { return false }
        match id { "Find" => self.md_then(path, st, Box::new(gpui_component::input::Search), window, cx), "Replace" => self.md_then(path, st, Box::new(gpui_component::input::Replace), window, cx), _ => { self.md_show_code(path); self.redraw(CENTER, cx); } }
        true
    }
    /// An editor command asked for while only the preview shows: the text comes back, then it runs there.
    fn md_then(&mut self, path: &str, st: &Entity<EditorState>, a: Box<dyn gpui_kit::Action>, window: &mut Window, cx: &mut Context<Self>) {
        self.md_show_code(path); self.redraw(CENTER, cx); let st = st.clone();
        window.on_next_frame(move |window, cx| { st.update(cx, |s, cx| s.focus(window, cx)); window.on_next_frame(move |window, cx| window.dispatch_action(a, cx)); });
    }
    fn md_preview(&self, t: &Theme, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) -> AnyElement {
        DRAWS.fetch_add(1, Relaxed);
        let text = st.read(cx).text().clone(); let size = self.saved.settings.chat_size;
        let mut all = self.mdv.drawn.borrow_mut();
        // the same text as last frame (an edit makes a new rope): nothing is read again
        if !all.get(path).is_some_and(|d| ropey::extra::esoterica::ropes_are_instances(&d.of, &text)) {
            let md = rows::fix_links(&text.to_string());
            let view = match all.remove(path) { Some(d) => { d.view.update(cx, |s, cx| s.set_text(&md, cx)); d.view } None => cx.new(|cx| TextViewState::markdown(&md, cx)) };
            all.insert(path.to_string(), Drawn { of: text, view });
        }
        let Some(s) = all.get(path).map(|d| d.view.clone()) else { return div().into_any_element() };
        let ws = cx.weak_entity(); let root = self.root(); let (at, w2, s2, p2) = (path.to_string(), ws.clone(), s.downgrade(), path.to_string());
        // one text with its own scrolling: only what shows is laid out, however long the file
        let view = rows::md_text_view(&s, Some(ws), Source::File(path.to_string())).markdown_extensions(gpui_component::text::MarkdownExtensions::default().frontmatter()).plugin(FrontmatterPlugin::new()).plugin(Diagrams { t: *t, path: path.to_string() }).image_source(move |u| picture(u, &at, &root))
            // `#heading`: scrolled to
            .on_link_click(move |url, e, window, cx| match url.strip_prefix('#') { Some(h) => md_heading(&s2, h, cx), None => crate::ui::opener::on_text_link(&w2, &Source::File(p2.clone()), url, e, window, cx) });
        div().id(SharedString::from(format!("md-preview:{path}"))).relative().child(probe("md-view")).flex_1().min_h_0().min_w_0().text_size(px(size)).line_height(px(size * 1.6)).text_color(t.ai_tx)
            .px(px(24.)).py(px(14.)).child(view.scrollable(true).size_full()).into_any_element()
    }
}
fn md_heading(s: &gpui_kit::WeakEntity<TextViewState>, h: &str, cx: &mut App) {
    let want = opener::percent_decode(h).to_lowercase();
    let _ = s.update(cx, |s, cx| {
        let text = s.rendered_text(); let mut at = 0;
        for l in text.as_str().split_inclusive('\n') { let line = l.trim(); if !line.is_empty() && anchor(line) == want { let a = at + (l.len() - l.trim_start().len()); let _ = s.reveal_range(a..a, cx); return } at += l.len(); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pictures_on_screen_are_never_let_go() {
        let m: HashMap<String, Pic> = [("shown", 50, 100), ("old", 50, 1), ("older", 50, 0)].into_iter().map(|(k, size, seen)| (k.to_string(), Pic { state: State::Never, size, seen })).collect();
        assert_eq!(over(&m, 100, 100), ["older"]); assert_eq!(over(&m, 100, 10), ["older", "old"]); assert!(over(&m, 100, 150).is_empty());
    }
    #[test]
    fn a_pictures_place_and_a_headings_anchor() {
        for (u, want) in [("img/a%20b.png", "/p/docs/img/a b.png"), ("../a.png?raw=true", "/p/a.png"), ("/assets/a.png", "/p/assets/a.png"), ("/p/x.png", "/p/x.png"), ("file:///q/x.png", "/q/x.png")] { assert_eq!(picture_path(u, "/p/docs/r.md", "/p"), want, "{u}"); }
        assert_eq!(picture_path("a.png", &remote::join("m", "/p/docs/r.md"), &remote::join("m", "/p")), remote::join("m", "/p/docs/a.png"));
        assert_eq!(anchor("What's new? (0.18)"), "whats-new-018");
    }
}
