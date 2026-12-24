//! One chat item drawn like today's chat (chat.tsx + ClaudePanel renderMsg + the chat CSS): your message bubble, Claude's
//! reply (Markdown), thinking, tool cards (with sub-agents and nested calls), permission / question / plan cards, the
//! turn footer, notices, errors and checkpoints.
use crate::core::claude::{AgentStatus, AskState, Msg, Msgs, PermState, PlanState, Question, Tool, ToolState};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::picture::{Pic, picture};
use crate::ui::pics::{self, TALL};
use crate::ui::shell::Workspace;
use gpui_component::text::TextView;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, ClickEvent, Context, ElementId, FontWeight, SharedString, WeakEntity, Window};
use crate::ui::kit::px;
use std::collections::HashMap;

pub fn fmt_k(n: u64) -> String { if n >= 1_000_000 { format!("{:.1}M", n as f64 / 1e6) } else if n >= 1000 { if n >= 100_000 { format!("{:.0}k", n as f64 / 1000.) } else { format!("{:.1}k", n as f64 / 1000.) } } else { n.to_string() } }
pub fn fmt_ms(ms: u64) -> String { if ms < 1000 { format!("{ms}ms") } else if ms < 60000 { if ms < 10000 { format!("{:.1}s", ms as f64 / 1000.) } else { format!("{:.0}s", ms as f64 / 1000.) } } else { format!("{}m {}s", ms / 60000, ((ms % 60000) as f64 / 1000.).round() as u64) } }
pub fn fmt_cost(c: f64) -> String { if c < 0.005 { "<$0.01".into() } else { format!("${c:.2}") } }

/// The answer state of a question card while you pick (AskCard's useState).
#[derive(Clone, Default)]
pub struct AskUi { pub pick: HashMap<String, Vec<String>>, pub other: HashMap<String, String>, pub step: usize, pub hi: usize }
impl AskUi {
    pub fn answer_of(&self, q: &Question) -> Vec<String> { let mut v = self.pick.get(&q.question).cloned().unwrap_or_default(); if let Some(o) = self.other.get(&q.question).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) { v.push(o); } v }
    pub fn done(&self, q: &Question) -> bool { !self.answer_of(q).is_empty() }
}

/// What a row needs besides the message.
pub struct RowCtx { /** a message's own buttons show without a mouse hovering it (touch) */ pub acts: bool, pub sid: String, pub idx: usize, pub ws: WeakEntity<Workspace>, pub live: bool, pub expand: bool, pub open: HashMap<String, bool>, pub show_thinking: bool, /** (0.10.0) tool calls as one line */ pub one_line: bool, /** (0.10.0) this thinking holds the only answer to your message before it */ pub answer_in_thinking: bool, pub chat_size: f32, pub ask: Option<AskUi>, pub plan_rev: bool, pub plan_fb: Option<gpui_kit::Entity<gpui_component::input::InputState>>, pub hide_raw_tool: bool, pub ask_inputs: Vec<gpui_kit::Entity<gpui_component::input::InputState>>, pub ask_focus: Option<gpui_kit::FocusHandle> , pub think_before: u64 }

/// A click that runs on the workspace.
pub fn act(ws: &WeakEntity<Workspace>, f: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let ws = ws.clone();
    move |_, window, cx| { cx.stop_propagation(); let _ = ws.update(cx, |w, cx| f(w, window, cx)); }
}
fn eid(sid: &str, idx: usize, what: &str) -> ElementId { ElementId::Name(SharedString::from(format!("{sid}:{idx}:{what}"))) }

/// Text shown exactly as typed, through the Markdown view (so it joins the conversation's selection): every
/// punctuation mark escaped, line breaks kept, leading spaces kept.
pub fn literal_md(t: &str) -> String {
    let mut o = String::with_capacity(t.len() * 2);
    for line in t.split('\n') {
        let lead = line.len() - line.trim_start_matches(' ').len();
        for _ in 0..lead { o.push('\u{00a0}'); }
        for ch in line[lead..].chars() { if ch.is_ascii_punctuation() { o.push('\\'); } o.push(ch); }
        o.push_str("  \n");
    }
    o
}
/// What a line of Markdown holds, read in one pass: a whole link (its text may be `code`), code, an address, a path.
fn file_re() -> &'static regex::Regex {
    static R: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let ext = crate::core::opener::EXT;
        // ("example.com" is no "example.c")
        regex::Regex::new(&format!(r"(?P<l>\[(?:[^\[\]`]|`[^`]*`|\[[^\]]*\])*\]\((?:<[^>]*>|(?:[^()]|\([^()]*\))*)\))|(``+.*?``+)|`(?P<c>[^`]*)`|(https?://[^\s<>\x22'`)]+)|(?P<f>(?:~/|\.{{0,2}}/)?(?:[\w@.+-]+/)*[\w@.+-]+\.(?:{ext})\b(?::\d+(?::\d+)?|#L\d+(?:-L?\d+)?)?|~/[\w@.+/-]*\w)")).unwrap()
    })
}
/// A link to a path, as Markdown: its text kept as written, its address one word (spaces and brackets encoded).
fn file_link(p: &str) -> String {
    let mut label = String::with_capacity(p.len()); for c in p.chars() { if "_*[]\\~<`".contains(c) { label.push('\\'); } label.push(c); }
    format!("[{label}](tern-file:{})", crate::core::opener::percent_encode(p))
}
/// `[x](a path with spaces.md)`: kept a link, as people (and models) write it.
fn spaced_link(l: &str) -> String {
    let Some((a, b)) = l.split_once("](") else { return l.to_string() }; let d = b.strip_suffix(')').unwrap_or(b).trim();
    if d.contains(' ') && !d.starts_with('<') && !d.contains('"') && !d.contains(" '") { format!("{a}](<{d}>)") } else { l.to_string() }
}
/// A file's Markdown: `[x](a path with spaces.md)` made a link; nothing else changes.
pub fn fix_links(md: &str) -> String { each_line(md, false) }
/// Where a block of code (``` or ~~~) starts and ends, line by line.
#[derive(Default)]
struct Fence(Option<(char, usize)>);
impl Fence {
    fn open(&self) -> bool { self.0.is_some() }
    /// This line is in a block of code, or its first or last one.
    fn line(&mut self, l: &str) -> bool {
        let l = l.trim(); let c = l.chars().next().filter(|c| matches!(c, '`' | '~')).unwrap_or(' '); let n = l.chars().take_while(|x| *x == c).count(); let rest = &l[n..];
        match self.0 { Some((o, m)) => { if c == o && n >= m && rest.is_empty() { self.0 = None; } true } None => { let starts = c != ' ' && n >= 3 && (c == '~' || !rest.contains('`')); if starts { self.0 = Some((c, n)); } starts } }
    }
}
/// (0.18.1) A picture in Markdown (a file, one on the web, one in the text itself) that is higher than a drawing may be gets
/// that height (the text view knows only a largest width, so it ran over many screens), and a click opens it whole. One not
/// read yet stays as it is until then.
pub fn limit_pictures(md: &str) -> std::borrow::Cow<'_, str> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    if !md.contains("![") { return md.into() }
    let re = RE.get_or_init(|| regex::Regex::new(r#"`[^`\n]*`|(\[)?!\[([^\]\n]*)\]\((?:<([^>\n]+)>|([^\s()<>]+))(?:\s+"[^"\n]*")?\)"#).unwrap());
    let esc = |s: &str| s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
    let mut out = String::with_capacity(md.len()); let mut fence = Fence::default();
    for line in md.split_inclusive('\n') {
        if fence.line(line) { out.push_str(line); continue }
        if line.starts_with("    ") || !line.contains("![") { out.push_str(line); continue }
        out.push_str(&re.replace_all(line, |c: &regex::Captures| {
            let whole = c[0].to_string(); let Some(p) = c.get(3).or(c.get(4)).map(|x| x.as_str()) else { return whole };
            let Some(f) = pics::size_named(p).flatten().and_then(pics::limited) else { return whole };
            let im = format!("<img src=\"{}\" alt=\"{}\" width=\"{}\" height=\"{}\">", esc(p), esc(&c[2]), f32::from(f.width).round().max(1.), f32::from(f.height).round());
            // (a picture that is a link already keeps its own)
            if c.get(1).is_some() { return format!("[{im}") }
            match picture_link(p) { Some(l) => format!("<a href=\"{}\">{im}</a>", esc(&l)), None => im }
        }));
    }
    out.into()
}
/// What a click on a picture opens: the file in Tern, the address of one on the web.
fn picture_link(uri: &str) -> Option<String> { match pics::key_of(uri) { pics::Key::File(p) => Some(format!("tern-file:{}", p.to_string_lossy().replace(' ', "%20"))), pics::Key::Web(u) => Some(u.to_string()), pics::Key::Data(..) => None } }
/// A picture that is a paragraph of its own: what it is, where it is, what it links to.
pub struct PicLine { alt: String, uri: String, link: Option<String> }
fn pic_line(l: &str) -> Option<PicLine> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new(); if !l.starts_with(['!', '[']) { return None }
    let c = RE.get_or_init(|| regex::Regex::new(r#"^(\[)?!\[([^\]\n]*)\]\((?:<([^>\n]+)>|([^\s()<>]+))(?:\s+"[^"\n]*")?\)(?:\]\(([^\s()]+)\))?\s*$"#).unwrap()).captures(l)?;
    if c.get(1).is_some() != c.get(5).is_some() { return None }
    Some(PicLine { alt: c[2].to_string(), uri: c.get(3).or(c.get(4))?.as_str().to_string(), link: c.get(5).map(|x| x.as_str().to_string()) })
}
/// Such a picture, drawn: read when its place is in view, or nearly (an answer may have hundreds).
fn answer_picture(t: &Theme, p: &PicLine, id: &str, cx: &mut App) -> AnyElement {
    let key = pics::key_of(&p.uri);
    let im = if matches!(key, pics::Key::Data(..)) { pics::of_url(&p.uri, true, cx) } else { match pics::size_of(&key) { Some(None) => None, s => Some(Pic::Late(key, s.flatten())) } };
    let Some(im) = im else { return div().text_size(px(12.5)).text_color(t.fa).child(if p.alt.is_empty() { p.uri.chars().take(200).collect() } else { p.alt.clone() }).into_any_element() };
    let (ws, uri, link) = (MD_OPEN.with(|m| m.borrow().clone()), p.uri.clone(), p.link.clone().or_else(|| picture_link(&p.uri)));
    let from = crate::ui::opener::Source::Chat(id.split(':').next().unwrap_or("").to_string());
    div().w_full().flex().child(div().id(SharedString::from(format!("apic:{id}"))).min_w_0().cursor_pointer().on_click(move |e, window, cx| { let Some(ws) = ws.as_ref() else { return };
        match &link { Some(l) => crate::ui::opener::on_text_link(ws, &from, l, e, window, cx), None => { if let Some(i) = pics::whole(&uri) { let _ = ws.update(cx, |w, cx| { w.popup = Some(("Picture".into(), i, 1.0)); cx.notify(); }); } } } })
        .child(picture(im, crate::ui::picture::ANY, TALL).moving().name(format!("apic:{id}")))).into_any_element()
}
/// File names in a reply become links that open the file in Tern (Markdown.tsx FileLink): `path` and bare paths.
pub fn link_files(md: &str) -> String { each_line(md, true) }
fn each_line(md: &str, files: bool) -> String {
    let re = file_re(); let mut out = String::with_capacity(md.len() + 64); let mut fence = Fence::default();
    for line in md.split_inclusive('\n') {
        if fence.line(line) || line.starts_with("    ") { out.push_str(line); continue }
        out.push_str(&re.replace_all(line, |c: &regex::Captures| {
            if let Some(l) = c.name("l") { return spaced_link(l.as_str()) }
            if !files { return c[0].to_string() }
            if let Some(x) = c.name("c") { return if crate::core::opener::looks_like_path(x.as_str()) { file_link(x.as_str()) } else { c[0].to_string() } }
            match c.name("f") { Some(f) if !f.as_str().starts_with('.') || f.as_str().contains('/') => file_link(f.as_str()), _ => c[0].to_string() }
        }));
    }
    out
}
thread_local! { pub static MD_OPEN: std::cell::RefCell<Option<WeakEntity<Workspace>>> = Default::default(); }
pub enum Seg { Md(String), Rich(&'static str, String), Pic(PicLine) }
/// Closed ```mermaid / ```html / ```svg blocks come out of the Markdown to be drawn as diagrams and previews (in a
/// file's preview only mermaid is, ui/mdview.rs: its ```html is code to read).
fn segments(text: &str) -> Vec<Seg> {
    let mut out = vec![]; let mut md = String::new(); let mut lines = text.split_inclusive('\n').peekable();
    // (`free`: a paragraph may start here; `fence`: inside a block of code)
    let (mut free, mut fence) = (true, Fence::default());
    while let Some(l) = lines.next() {
        if !fence.open() && free && let Some(p) = pic_line(l) && lines.peek().is_none_or(|n| n.trim().is_empty() || pic_line(n).is_some()) {
            if !md.trim().is_empty() { out.push(Seg::Md(std::mem::take(&mut md))); } md.clear(); out.push(Seg::Pic(p)); continue
        }
        free = l.trim().is_empty();
        let tag = l.trim().strip_prefix("```").map(|x| x.trim().to_lowercase());
        let kind = match tag.as_deref() { Some("mermaid") => Some("mermaid"), Some("html") => Some("html"), Some("svg") => Some("svg"), _ => None };
        if let Some(k) = kind && !fence.open() {
            let mut code = String::new(); let mut closed = false; let mut taken = vec![];
            for b in lines.by_ref() { taken.push(b); if b.trim() == "```" { closed = true; break } code.push_str(b); }
            if closed && (k != "html" || code.contains('<')) { if !md.trim().is_empty() { out.push(Seg::Md(std::mem::take(&mut md))); } md.clear(); out.push(Seg::Rich(k, code)); }
            else { md.push_str(l); for b in taken { md.push_str(b); } }
            free = true; continue
        }
        fence.line(l); md.push_str(l);
    }
    if !md.trim().is_empty() || out.is_empty() { out.push(Seg::Md(md)); }
    out
}
/// The parts a message is drawn as: how many, and all of them but the text at its end (more is said there).
fn shape(segs: &[Seg]) -> u64 {
    use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); segs.len().hash(&mut h);
    for (i, s) in segs.iter().enumerate() { match s { Seg::Md(m) => { 0.hash(&mut h); if i + 1 < segs.len() { m.hash(&mut h); } } Seg::Rich(k, c) => (1, k, c).hash(&mut h), Seg::Pic(p) => (2, &p.alt, &p.uri, &p.link).hash(&mut h) } }
    h.finish()
}
#[derive(Clone)]
enum RichState { Pending, Image(std::sync::Arc<gpui_kit::Image>, String), Err(String) }
thread_local! {
    static RICH: std::cell::RefCell<HashMap<u64, RichState>> = Default::default();
    static RICH_CODE: std::cell::RefCell<std::collections::HashSet<u64>> = Default::default();
    pub static RICH_READY: std::cell::RefCell<Option<futures::channel::mpsc::UnboundedSender<()>>> = Default::default();
    pub static DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}
fn h64(s: &str) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); s.hash(&mut h); h.finish() }
fn ready() { RICH_READY.with(|r| { if let Some(tx) = r.borrow().as_ref() { let _ = tx.unbounded_send(()); } }); }
/// Diagrams drawn off the window's thread, waiting to be taken in (their key, the SVG or what is wrong).
static DIAGRAMS: std::sync::Mutex<Vec<(u64, Result<String, String>)>> = std::sync::Mutex::new(Vec::new());
fn rich_state(kind: &'static str, code: &str) -> RichState {
    for (k, r) in std::mem::take(&mut *DIAGRAMS.lock().unwrap_or_else(|e| e.into_inner())) {
        let s = match r { Ok(svg) if !svg.is_empty() => RichState::Image(std::sync::Arc::new(gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Svg, svg.clone().into_bytes())), svg), Ok(_) => RichState::Err("empty diagram".into()), Err(e) => RichState::Err(e.lines().next().unwrap_or("").to_string()) };
        RICH.with(|m| m.borrow_mut().insert(k, s));
    }
    let dark = DARK.with(|d| d.get()); let k = h64(&format!("{kind}{dark}{code}"));
    if let Some(s) = RICH.with(|r| r.borrow().get(&k).cloned()) { return s }
    RICH.with(|r| r.borrow_mut().insert(k, RichState::Pending));
    let store = move |s: RichState| { RICH.with(|r| r.borrow_mut().insert(k, s)); ready(); };
    match kind {
        "svg" => store(RichState::Image(std::sync::Arc::new(gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Svg, code.as_bytes().to_vec())), code.to_string())),
        // (0.11.4) drawn in Rust (core of it: ui::mermaid), off the window's thread; the picture comes back through DIAGRAMS
        "mermaid" => { let tx = RICH_READY.with(|r| r.borrow().clone()); let code = code.to_string();
            std::thread::spawn(move || { let r = crate::ui::mermaid::render(&code, dark); DIAGRAMS.lock().unwrap_or_else(|e| e.into_inner()).push((k, r)); if let Some(tx) = tx { let _ = tx.unbounded_send(()); } }); }
        _ => crate::ui::web::snapshot_html(code, 900., 280., move |r| store(match r { Ok(png) => RichState::Image(std::sync::Arc::new(gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png)), String::new()), Err(e) => RichState::Err(e) })),
    }
    RichState::Pending
}
/// (tests) A drawing that is ready.
#[cfg(test)] pub fn rich_drawn(kind: &str, code: &str, im: std::sync::Arc<gpui_kit::Image>) { for dark in [true, false] { RICH.with(|r| r.borrow_mut().insert(h64(&format!("{kind}{dark}{code}")), RichState::Image(im.clone(), String::new()))); } }
/// A diagram / preview block (Rich.tsx Diagram and Preview): header with Open larger, Copy, Code; the picture.
pub fn rich_block(t: &Theme, kind: &'static str, code: &str, id: &str) -> AnyElement {
    let st = rich_state(kind, code); let k = h64(&format!("{kind}{code}"));
    let show_code = RICH_CODE.with(|c| c.borrow().contains(&k));
    let label = match kind { "mermaid" => "diagram", "html" => "html preview", _ => "svg preview" };
    let page = |body: String| format!("<!doctype html><meta charset=utf-8><body style=\"margin:0;display:grid;place-items:center;min-height:100vh;background:{}\">{body}</body>", if kind == "html" { "#fff" } else if DARK.with(|d| d.get()) { "#14171c" } else { "#fff" });
    let big_html = match (&st, kind) { (_, "html") => code.to_string(), (RichState::Image(_, svg), _) => page(svg.clone()), _ => String::new() };
    let copy_text = match (&st, kind) { (RichState::Image(_, svg), "mermaid") => svg.clone(), _ => code.to_string() };
    let btn = |id2: String, l: &str| div().id(SharedString::from(id2.clone())).relative().child(probe(format!("d:{id2}"))).cursor_pointer().px(px(6.)).text_size(px(12.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child(l.to_string());
    let title = label.to_string();
    let head = div().flex().items_center().gap(px(6.)).px(px(10.)).py(px(4.)).border_b_1().border_color(t.bd).text_size(px(12.)).text_color(t.fa).child(label).child(div().flex_1())
        .when(!big_html.is_empty(), |d| { let img = if let RichState::Image(i, _) = &st { Some(i.clone()) } else { None }; d.child(btn(format!("{id}-big"), "Open larger").on_click(move |_, _, cx| {
            match (kind, img.clone(), MD_OPEN.with(|m| m.borrow().clone())) { ("html", _, _) | (_, None, _) | (_, _, None) => crate::ui::web::open_window(&title, &big_html), (_, Some(i), Some(ws)) => { let t2 = if kind == "mermaid" { "Diagram".to_string() } else { "SVG".to_string() }; let _ = ws.update(cx, |w, cx| { w.popup = Some((t2, i, 1.0)); cx.notify(); }); } } })) })
        .child(btn(format!("{id}-copy"), if kind == "mermaid" { "Copy SVG" } else { "Copy" }).on_click(move |_, _, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copy_text.clone()))))
        .child(btn(format!("{id}-code"), if show_code { "Hide code" } else { "Code" }).on_click(move |_, _, _| { RICH_CODE.with(|c| { let mut c = c.borrow_mut(); if !c.remove(&k) { c.insert(k); } }); ready(); }));
    let body: AnyElement = match st {
        RichState::Pending => div().p(px(10.)).text_size(px(12.5)).text_color(t.mu).child(if kind == "mermaid" { "Drawing diagram…" } else { "Drawing preview…" }).into_any_element(),
        RichState::Image(img, _) => div().p(px(8.)).flex().justify_center().bg(if kind == "html" { gpui_kit::rgb(0xffffff).into() } else { gpui_kit::transparent_black() }).child(picture(img, crate::ui::picture::ANY, if kind == "html" { 280. } else { TALL }).name(format!("dpic:{id}"))).into_any_element(),
        RichState::Err(e) => div().p(px(10.)).text_size(px(12.5)).text_color(t.red).child(format!("Could not draw this {}: {e}", if kind == "mermaid" { "diagram" } else { "preview" })).into_any_element(),
    };
    div().relative().child(probe(format!("diagram:{id}"))).w_full().rounded(px(10.)).border_1().border_color(t.bd).bg(t.island2).overflow_hidden().flex().flex_col().child(head).child(body)
        .when(show_code, |d| d.child(div().relative().child(probe(format!("dtext:{id}"))).px(px(10.)).py(px(8.)).border_t_1().border_color(t.bd).font_family(MONO).text_size(px(12.5)).text_color(t.mu).child(code.to_string())))
        .into_any_element()
}
pub fn markdown(id: ElementId, text: &str, t: &Theme, size: f32, cx: &mut App) -> AnyElement {
    let segs = segments(text); if format!("{id}").ends_with(":md") { MD_SHAPES.with(|m| m.borrow_mut().insert(format!("{id}"), shape(&segs))); }
    if segs.iter().any(|s| !matches!(s, Seg::Md(_))) {
        let sid = format!("{id}");
        return div().w_full().flex().flex_col().gap(px(10.)).children(segs.into_iter().enumerate().map(|(i, s)| match s {
            Seg::Md(m) => markdown_plain(ElementId::Name(SharedString::from(format!("{sid}-{i}"))), &m, t, size, cx),
            Seg::Rich(k, code) => rich_block(t, k, &code, &format!("{sid}-{i}")),
            Seg::Pic(p) => answer_picture(t, &p, &format!("{sid}-{i}"), cx),
        })).into_any_element();
    }
    markdown_plain(id, text, t, size, cx)
}
thread_local! {
    /// Each reply's text view, kept while it is on screen (a reply streaming in is extended, not re-parsed).
    static MD_STATES: std::cell::RefCell<HashMap<String, (gpui_kit::Entity<gpui_component::text::TextViewState>, String, u64, String)>> = Default::default();
    /// What each reply was drawn as (`shape`).
    static MD_SHAPES: std::cell::RefCell<HashMap<String, u64>> = Default::default();
    static MD_FRAME: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The chat search: matches are painted in place.
    pub static FIND_Q: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}
/// Each message's parsed text is kept while Tern runs (a long one is parsed in the background: thrown away when it
/// scrolled out of view, it came back empty, then suddenly tall, and the chat jumped to its start). Only when there are
/// very many are the ones not drawn for the longest let go.
pub fn md_new_frame() {
    MD_FRAME.with(|f| f.set(f.get() + 1)); MD_SHAPES.with(|m| { let mut m = m.borrow_mut(); if m.len() > 4000 { m.clear(); } });
    MD_STATES.with(|m| { let mut m = m.borrow_mut(); if m.len() > 4000 { let mut ages: Vec<u64> = m.values().map(|v| v.2).collect(); ages.sort_unstable(); let cut = ages[m.len() - 3000]; m.retain(|_, v| v.2 >= cut); } });
}
/// Whether a message's text is laid out: a long text is parsed in the background, and until then it has no height.
/// The chat's list does not place the view by a row that is not ready, so the view stays where it is.
pub fn row_ready(sid: &str, idx: usize, cx: &App) -> bool {
    MD_STATES.with(|m| { let m = m.borrow(); ["md", "u"].iter().all(|k| m.get(&format!("{sid}:{idx}:{k}")).is_none_or(|(st, src, _, _)| src.trim().is_empty() || !st.read(cx).rendered_text().as_str().is_empty())) })
}
/// What Claude just said in message `idx`: its text view on screen gets it now, outside a drawing. The view reads it in
/// the background and has the conversation drawn when it is there: nothing else needs to. False: it has no view yet, or the
/// message is not made of the same parts any more (a picture or a diagram came to stand between its texts): to be drawn.
pub fn md_said(sid: &str, idx: usize, text: &str, cx: &mut App) -> bool {
    let id = format!("{sid}:{idx}:md"); let segs = segments(text); if MD_SHAPES.with(|m| m.borrow().get(&id).copied()) != Some(shape(&segs)) { return false }
    // (what comes is at its end: the last text's view)
    let n = segs.len(); let Some(Seg::Md(text)) = segs.last() else { return true }; let id = if n == 1 { id } else { format!("{id}-{}", n - 1) };
    let Some((st, old)) = MD_STATES.with(|m| m.borrow().get(&id).map(|x| (x.0.clone(), x.1.clone()))) else { return false };
    let new = limit_pictures(&link_files(text)).into_owned(); if old == new { return true }
    st.update(cx, |s, cx| s.set_text(&new, cx));
    MD_STATES.with(|m| if let Some(x) = m.borrow_mut().get_mut(&id) { x.1 = new; if !x.3.is_empty() { x.3 = "\0".into(); } /* (what is searched is marked again) */ });
    true
}
/// (tests) What the texts of message `idx` that the last frame drew say, one after the other.
#[cfg(test)] pub fn drawn_text(sid: &str, idx: usize, cx: &App) -> String {
    let (f, id) = (MD_FRAME.with(|f| f.get()), format!("{sid}:{idx}:md")); MD_STATES.with(|m| { let m = m.borrow(); let mut v: Vec<(usize, String)> = m.iter().filter(|(k, x)| k.starts_with(&id) && x.2 == f).map(|(k, x)| (k[id.len()..].trim_start_matches('-').parse().unwrap_or(0), x.0.read(cx).rendered_text().as_str().trim().to_string())).collect(); v.sort(); v.into_iter().map(|x| x.1).collect::<Vec<_>>().join("\n") })
}
/// (`ui/measure.rs`) The text of message `idx` is on screen.
#[cfg(feature = "measure")]
pub fn row_is_laid_out(sid: &str, idx: usize, cx: &App) -> bool { MD_STATES.with(|m| m.borrow().get(&format!("{sid}:{idx}:md")).is_some_and(|x| !x.0.read(cx).rendered_text().as_str().is_empty())) }
fn md_state(id: &str, md: &str, q: &str, t: &Theme, cx: &mut App) -> gpui_kit::Entity<gpui_component::text::TextViewState> {
    let frame = MD_FRAME.with(|f| f.get());
    let have = MD_STATES.with(|m| m.borrow().get(id).cloned());
    let (st, changed, old_q) = match have {
        Some((st, old, _, oq)) => { let ch = old != md; if ch { let m2 = md.to_string(); st.update(cx, |s, cx| s.set_text(&m2, cx)); } (st, ch, oq) }
        None => { let m2 = md.to_string(); (cx.new(|cx| gpui_component::text::TextViewState::markdown(&m2, cx)), true, String::new()) }
    };
    if q != old_q || (changed && !q.is_empty()) {
        let hl = t.amber.opacity(0.35);
        st.update(cx, |s, cx| {
            let hits: Vec<gpui_component::text::RangeHighlight> = if q.is_empty() { vec![] } else { let text = s.rendered_text(); crate::ui::findbar::matches(text.as_str(), q).into_iter().map(|r| gpui_component::text::RangeHighlight::new(r, hl)).collect() };
            let _ = s.set_range_highlights(hits, cx);
        });
    }
    MD_STATES.with(|m| m.borrow_mut().insert(id.to_string(), (st.clone(), md.to_string(), frame, q.to_string())));
    st
}
fn markdown_plain(id: ElementId, text: &str, t: &Theme, size: f32, cx: &mut App) -> AnyElement {
    let ws = MD_OPEN.with(|m| m.borrow().clone());
    // the session it is in: the ids are "session:message:md…"
    let from = crate::ui::opener::Source::Chat(format!("{id}").split(':').next().unwrap_or("").to_string());
    let q = FIND_Q.with(|f| f.borrow().clone());
    let st = md_state(&format!("{id}"), &limit_pictures(&link_files(text)), &q, t, cx);
    div().relative().child(probe(format!("{id}"))).w_full().text_size(px(size)).line_height(px(size * 1.6)).text_color(t.ai_tx)
        .child(md_text_view(&st, ws, from))
        .into_any_element()
}
/// A Markdown text as the chat shows one: its pictures, links (ui/opener.rs) and code blocks with Copy.
pub fn md_text_view(st: &gpui_kit::Entity<gpui_component::text::TextViewState>, ws: Option<WeakEntity<Workspace>>, from: crate::ui::opener::Source) -> TextView {
    let (ws2, from2) = (ws.clone(), from.clone());
    TextView::new(st).selectable(true)
            .image_source(pics::source_of)
            // (0.18.0) every link the same way (ui/opener.rs); the pointer over it says the full path
            .link_tooltip(move |url, _, cx| crate::ui::opener::link_tip(ws2.as_ref(), &from2, url, cx))
            .on_link_click(move |url, e, window, cx| if let Some(w) = ws.as_ref() { crate::ui::opener::on_text_link(w, &from, url, e, window, cx) } else { crate::ui::opener::open_out(url, cx) })
            .code_block_actions(|cb, _, _| { let code = cb.code().to_string(); div().id("cbcopy").cursor_pointer().px(px(6.)).text_size(px(12.)).text_color(gpui_kit::rgb(0x98a1b3)).hover(|s| s.text_color(gpui_kit::rgb(0xeceef3))).child("Copy").on_click(move |_, _, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(code.clone()))) })
}
fn code_block(id: ElementId, lang: &str, code: &str, t: &Theme) -> AnyElement {
    let label = SharedString::from(lang.to_string());
    div().w_full().rounded(px(8.)).bg(t.bg).border_1().border_color(t.bd).flex().flex_col().overflow_hidden()
        .child(div().px(px(10.)).py(px(3.)).text_size(px(11.5)).text_color(t.fa).border_b_1().border_color(t.bd).child(label))
        .child(div().id(id).max_h(px(320.)).overflow_scroll().px(px(10.)).py(px(6.)).font_family(MONO).text_size(px(12.5)).line_height(px(19.)).text_color(t.mu).whitespace_nowrap()
            .child(gpui_base::SelectableText::new(SharedString::from(format!("{lang}-code")), code.to_string())))
        .into_any_element()
}
fn pretty(v: &serde_json::Value) -> String { serde_json::to_string_pretty(v).unwrap_or_default() }

/// One message.
pub fn msg_row(t: &Theme, m: &Msg, c: &RowCtx, cx: &mut App) -> Option<AnyElement> {
    let size = c.chat_size;
    Some(match m {
        Msg::User { text, images } => {
            // (its files are shown as files, not as the paths Claude reads)
            let (files, words) = crate::core::mention::split(text);
            let (sid, idx, t2) = (c.sid.clone(), c.idx, text.clone()); let group = SharedString::from(format!("u{}{}", c.sid, c.idx));
            let acts = c.acts;
            // what was in the box comes back with the message's Undo
            let edit = act(&c.ws, move |w, _, cx| { if !acts && !w.msg_acts(&sid, idx) { return } let old = w.panes_ui.get(&sid).map(|u| u.input.read(cx).value().to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| w.draft(&sid)); w.set_draft(&sid, t2.clone(), cx); if !old.trim().is_empty() && old != t2 { w.flash_with_undo("Your message is in the box; what you were writing is kept: Undo", crate::ui::shell::Undo::Draft(sid.clone(), old), cx); } });
            let sid2 = c.sid.clone();
            let rew = act(&c.ws, move |w, _, cx| { if !acts && !w.msg_acts(&sid2, idx) { return } w.open_screen(&sid2, "rewind", cx); });
            // a tap on the message shows its buttons (no hover on a tablet)
            let sid3 = c.sid.clone();
            let ws3 = c.ws.clone();
            // a tap (it came up where it went down: the pane said so just before this) marks this message; seen on the
            // way up, before the message's text takes it for selecting
            let tap = move |_: &gpui_kit::MouseUpEvent, _: &mut Window, cx: &mut App| { let _ = ws3.update(cx, |w, cx| { if let Some(u) = w.ui(&sid3) { if u.press.take().is_some() && u.tapped != Some(idx) { u.tapped = Some(idx); u.ui_ver += 1; w.redraw(w.chat_parts(), cx); } } }); };
            let small = |id: &str, label: &'static str| div().id(eid(&c.sid, idx, id)).relative().when(acts, |d| d.child(probe(format!("ua-{id}-{idx}")))).px(px(6.)).py(px(1.)).rounded(px(6.)).bg(t.bg).border_1().border_color(t.bd).text_color(t.mu).text_size(px(12.)).child(label);
            // its buttons under the bubble, never on its text: in the flow for the last message and the one tapped,
            // below it on hover for the others (as Claude's own apps do)
            let t3 = text.clone();
            let sid4 = c.sid.clone();
            let copy = act(&c.ws, move |w, _, cx| { if !acts && !w.msg_acts(&sid4, idx) { return } cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(t3.clone())); w.flash("Copied", cx); });
            let row = div().flex().gap(px(4.)).child(small("copy", "Copy").on_click(copy)).child(small("rew", "Rewind").on_click(rew)).child(small("edit", "Edit").on_click(edit));
            let (ws5, sid5) = (c.ws.clone(), c.sid.clone());
            div().id(eid(&c.sid, idx, "urow")).w_full().flex().flex_col().items_end().relative().group(group.clone())
                .on_hover(move |h, _, cx| { let _ = ws5.update(cx, |w, _| { if let Some(u) = w.ui(&sid5) { if *h { u.hover_msg = Some(idx); } else if u.hover_msg == Some(idx) { u.hover_msg = None; } } }); })
                .pb(px(2.))
                .child(
                div().id(eid(&c.sid, idx, "bubble")).capture_any_mouse_up(tap).relative().child(probe(format!("ub-{idx}"))).max_w(gpui_kit::relative(0.88)).px(px(14.)).py(px(10.)).bg(t.bubble).rounded_tl(px(14.)).rounded_tr(px(14.)).rounded_bl(px(14.)).rounded_br(px(4.))
                    .text_size(px(size)).line_height(px(size * 1.6)).text_color(t.tx)
                    // (small; a click shows one whole)
                    .when(!images.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).mb(px(6.)).children(images.iter().enumerate().filter_map(|(i, u)| Some((i, pics::of_url(u, false, cx)?))).map(|(i, im)| { let (ws, sid) = (c.ws.clone(), c.sid.clone());
                        div().id(eid(&c.sid, idx, &format!("pic{i}"))).flex_none().cursor_pointer().on_click(act(&ws, move |w, _, cx| { let i = w.sess(&sid).and_then(|s| match s.convo.msgs.get(idx) { Some(Msg::User { images, .. }) => images.get(i).and_then(|u| pics::whole(u)), _ => None }); if let Some(i) = i { w.popup = Some(("Picture".into(), i, 1.0)); cx.notify(); } })).child(picture(im, 180., 240.).round(8.).name(format!("pic-{idx}-{i}"))) }))))
                    .when(!files.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).when(!words.trim().is_empty(), |d| d.mb(px(6.))).children(files.iter().enumerate().map(|(i, f)| { let (ws, p, sid) = (c.ws.clone(), f.clone(), c.sid.clone()); let name = f.rsplit('/').next().unwrap_or(f).to_string();
                        div().id(eid(&c.sid, idx, &format!("file{i}"))).relative().child(probe(format!("ufile-{idx}-{i}"))).h(px(28.)).max_w(px(260.)).px(px(8.)).flex().items_center().gap(px(6.)).rounded(px(8.)).bg(t.bg.opacity(0.35)).text_size(px(13.)).cursor_pointer().hover(|s| s.bg(t.hover)).child(crate::ui::tree::file_badge(&name, 18.)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name))
                            .on_click(act(&ws, move |w, window, cx| w.open_sent(&sid, &p, window, cx))) }))))
                    .when(files.is_empty() || !words.trim().is_empty(), |d| d.child(div().relative().child(probe(format!("{}:{}:u", c.sid, idx))).child(TextView::new(&md_state(&format!("{}:{}:u", c.sid, idx), &literal_md(words), &FIND_Q.with(|f| f.borrow().clone()), t, cx)).selectable(true))))
                    )
                // always in the layout (the mouse reaches it without leaving the message), seen on hover or after a tap
                .child(row.mt(px(4.)).when(!acts, |d| d.invisible().group_hover(group.clone(), |s| s.visible())))
                .into_any_element()
        }
        Msg::Text { text, .. } => markdown(eid(&c.sid, c.idx, "md"), text, t, size, cx),
        Msg::Thinking { text, streaming, ms, .. } => {
            if !c.show_thinking && *streaming { return None }
            let key = format!("think{}", c.idx);
            let empty = text.trim().is_empty();
            // (0.10.0) the only answer to your message (the model wrote it in its thinking, not in its reply): shown open
            let open = !empty && c.open.get(&key).copied().unwrap_or((*streaming && c.live && c.show_thinking) || c.expand || (c.answer_in_thinking && !*streaming && !c.live));
            let (sid, k2) = (c.sid.clone(), key.clone());
            let total = ms.map(|m| m + c.think_before).or((c.think_before > 0).then_some(c.think_before));
            // with nothing to show (the model's thinking is hidden), a plain line: no arrow that opens nothing
            let head = div().id(eid(&c.sid, c.idx, "th")).flex().items_center().gap(px(6.)).text_size(px(13.)).text_color(if *streaming { t.clay } else if empty { t.fa } else { t.mu }).py(px(1.))
                .child(if *streaming { spin(13., t.clay).into_any_element() } else if empty { div().w(px(12.)).flex().justify_center().text_color(t.fa).child("✻").into_any_element() } else { div().child(icon("chev", 12., t.mu)).when(open, |d| d.with_transformation_rot()).into_any_element() })
                .child(if *streaming { "Thinking…".to_string() } else { format!("Thought{}", total.map(|m| format!(" for {}", fmt_ms(m))).unwrap_or_default()) })
                .when(!empty, |d| d.cursor_pointer().on_click(act(&c.ws, move |w, _, cx| { w.toggle_open(&sid, &k2, open, cx); })));
            div().w_full().flex().flex_col().child(head)
                .when(open && !text.is_empty(), |d| d.child(div().id(eid(&c.sid, c.idx, "tb")).max_h(px(260.)).overflow_y_scroll().border_l_2().border_color(t.bd).pl(px(10.)).py(px(2.)).mb(px(4.)).text_size(px(13.)).line_height(px(19.5)).text_color(t.mu).italic()
                    .child(gpui_base::SelectableText::new(eid(&c.sid, c.idx, "tt"), text.clone()))))
                .into_any_element()
        }
        Msg::Tool(tool) => { if c.hide_raw_tool { return None } return tool_card(t, tool, c, &format!("{}", c.idx), cx) }
        Msg::Perm { id, tool, input, suggestions, state, note } => {
            // a database change on a connection set to Auto: Tern said yes by itself; one quiet line, nothing to click
            if note.as_deref() == Some("auto (database setting)") {
                return Some(div().flex().items_center().gap(px(6.)).px(px(4.)).py(px(2.)).text_size(px(12.5)).text_color(t.fa).child(icon("database", 12., t.fa)).child("Allowed without asking: this connection is set to Auto for changes").into_any_element())
            }
            let pending = *state == PermState::Pending;
            let pv = if tool == "Bash" { input["command"].as_str().unwrap_or("").to_string() } else { input.get("file_path").or(input.get("path")).or(input.get("url")).or(input.get("pattern")).and_then(|v| v.as_str()).map(String::from).unwrap_or_else(|| pretty(input).chars().take(400).collect()) };
            let ans = |d: &'static str| { let (sid, id) = (c.sid.clone(), id.clone()); act(&c.ws, move |w, _, cx| w.answer_card(&sid, &id, Some(d), None, None, cx)) };
            card(t, pending, *state == PermState::Denied)
                .child(div().flex().items_center().gap(px(7.)).child(icon("lock", 13., t.mu)).child(div().font_weight(FontWeight::SEMIBOLD).child(if pending { "Claude wants to use" } else if *state == PermState::Allowed { "Allowed" } else { "Denied" })).child(code_chip(t, tool)))
                .child(div().id(eid(&c.sid, c.idx, "pv")).max_h(px(120.)).overflow_y_scroll().font_family(MONO).text_size(px(13.)).bg(t.chip).px(px(6.)).py(px(1.)).rounded(px(5.)).child(pv))
                .when(tool == "Write" && input["content"].is_string(), |d| d.child(code_block(eid(&c.sid, c.idx, "nf"), "new file", &input["content"].as_str().unwrap_or("").chars().take(1500).collect::<String>(), t)))
                .when(pending, |d| d.child(div().flex().gap(px(8.)).flex_wrap()
                    .child(primary(t).id(eid(&c.sid, c.idx, "allow")).relative().child(probe(format!("{}:{}:allow", c.sid, c.idx))).child("Allow").on_click(ans("allow")))
                    .when(!suggestions.is_empty(), |d| d.child(chip(t).id(eid(&c.sid, c.idx, "always")).relative().child(probe(format!("{}:{}:always", c.sid, c.idx))).hover(|s| s.text_color(t.tx)).child("Allow for this session").on_click(ans("allowAlways"))))
                    .child(chip(t).id(eid(&c.sid, c.idx, "deny")).relative().child(probe(format!("{}:{}:deny", c.sid, c.idx))).text_color(t.red).child("Deny").on_click(ans("deny")))))
                .when(!pending && note.as_deref() == Some("always"), |d| d.child(div().text_size(px(12.)).text_color(t.fa).child("Allowed for the rest of this session")))
                .into_any_element()
        }
        Msg::Ask { id, questions, state, answers, .. } => ask_card(t, id, questions, *state, answers.as_ref(), c),
        Msg::Plan { id, plan, state, feedback, .. } => {
            let pending = *state == PlanState::Pending;
            let ans = |d: &'static str| { let (sid, id) = (c.sid.clone(), id.clone()); act(&c.ws, move |w, _, cx| w.answer_card(&sid, &id, Some(d), None, None, cx)) };
            let (sid, id2) = (c.sid.clone(), id.clone());
            card(t, pending, *state == PlanState::Rejected)
                .child(div().flex().items_center().gap(px(7.)).child(icon("list", 13., t.mu)).child(div().font_weight(FontWeight::SEMIBOLD).child(if pending { "Claude's plan" } else if *state == PlanState::Approved { "Plan approved" } else { "Plan not approved" })))
                .child(markdown(eid(&c.sid, c.idx, "plan"), plan, t, size, cx))
                .when(pending && !c.plan_rev, |d| d.child(div().flex().gap(px(8.)).flex_wrap()
                    .child(primary(t).id(eid(&c.sid, c.idx, "pa")).relative().child(probe(format!("{}:{}:pa", c.sid, c.idx))).child("Approve · auto-edit").on_click(ans("allowAlways")))
                    .child(chip(t).id(eid(&c.sid, c.idx, "pb")).relative().child(probe(format!("{}:{}:pb", c.sid, c.idx))).hover(|s| s.text_color(t.tx)).child("Approve · ask each time").on_click(ans("allow")))
                    // the plan as the team's work: this session manages, workers do the parts in parallel
                    .child({ let (sid5, id5) = (c.sid.clone(), id.clone()); chip(t).id(eid(&c.sid, c.idx, "pt")).relative().child(probe(format!("{}:{}:pt", c.sid, c.idx))).hover(|s| s.text_color(t.tx)).flex().items_center().gap(px(5.)).child(icon("spark", 11., t.clay)).child("Approve · hand to the team")
                        .on_click(act(&c.ws, move |w, _, cx| w.plan_to_team(&sid5, &id5, cx))) })
                    .child(chip(t).id(eid(&c.sid, c.idx, "pc")).relative().child(probe(format!("{}:{}:pc", c.sid, c.idx))).text_color(t.red).child("Keep planning…").on_click(act(&c.ws, move |w, window, cx| w.plan_feedback(&sid, &id2, true, window, cx))))))
                .when_some(c.plan_fb.clone().filter(|_| pending && c.plan_rev), |d, fb| {
                    let (sid, id3, fb2) = (c.sid.clone(), id.clone(), fb.clone()); let (sid4, id4) = (c.sid.clone(), id.clone());
                    d.child(div().flex().flex_col().gap(px(8.))
                        .child(gpui_component::input::Input::new(&fb).h(px(56.)))
                        .child(div().flex().gap(px(8.))
                            .child(primary(t).id(eid(&c.sid, c.idx, "fbs")).relative().child(probe(format!("{}:{}:fbs", c.sid, c.idx))).child("Send feedback").on_click(act(&c.ws, move |w, _, cx| { let note = fb2.read(cx).value().to_string(); w.answer_card(&sid, &id3, Some("deny"), Some(note), None, cx); })))
                            .child(chip(t).id(eid(&c.sid, c.idx, "fbb")).relative().child(probe(format!("{}:{}:fbb", c.sid, c.idx))).child("Back").on_click(act(&c.ws, move |w, window, cx| w.plan_feedback(&sid4, &id4, false, window, cx))))))
                })
                .when_some(feedback.clone(), |d, f| d.child(div().text_size(px(12.)).text_color(t.fa).child(format!("“{f}”"))))
                .into_any_element()
        }
        Msg::Turn { ms, cost, usage: u, model, .. } => {
            let (sid, idx) = (c.sid.clone(), c.idx);
            let tact = |id: &str, l: &'static str| div().id(eid(&c.sid, idx, id)).cursor_pointer().relative().child(probe(format!("{}:{}:{}", c.sid, idx, id))).text_size(px(12.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child(l);
            let (s1, s2, s3) = (sid.clone(), sid.clone(), sid.clone());
            div().w_full().flex().flex_wrap().items_center().gap(px(10.)).text_size(px(12.)).text_color(t.fa).pt(px(2.)).pb(px(6.))
                // (0.14.1) the model that really answered (Claude Code's own report: it may differ from the one chosen)
                .when_some(model.clone(), |d, m| d.child(div().relative().child(probe(format!("{}:{}:model", c.sid, idx))).child(crate::core::models::short(&m))))
                .child(fmt_ms(*ms)).child(fmt_cost(*cost)).child(format!("{} in", fmt_k(u.input + u.cache_read + u.cache_write))).child(format!("{} out", fmt_k(u.output)))
                .when(u.thinking > 0, |d| d.child(format!("{} thinking", fmt_k(u.thinking)))).when(u.cache_read > 0, |d| d.child(format!("{} cached", fmt_k(u.cache_read))))
                .child(div().flex_1())
                .child(tact("copy", "Copy").on_click(act(&c.ws, move |w, _, cx| w.copy_last_before(&s1, idx, cx))))
                .child(tact("retry", "Retry").on_click(act(&c.ws, move |w, _, cx| w.retry_before(&s2, idx, cx))))
                .child(tact("fork", "Fork").on_click(act(&c.ws, move |w, _, cx| w.fork_session(&s3, cx))))
                .into_any_element()
        }
        // one line inside the chat, cut with "…" (a finished background command's note carries the whole command:
        // many long lines, which ran past both sides of the chat); the full command stays in its tool card
        Msg::Notice { .. } | Msg::Newer(_) => { let text = match m { Msg::Notice { text } => text.as_str(), _ => "A newer Tern shows this message" }; let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(400).collect();
            div().relative().child(crate::ui::kit::probe(format!("{}:{}:note", c.sid, c.idx))).w_full().min_w_0().flex().justify_center().text_size(px(12.5)).text_color(t.fa).py(px(2.))
                .child(div().min_w_0().max_w_full().overflow_hidden().whitespace_nowrap().text_ellipsis().child(one)).into_any_element() }
        Msg::Error { text } => { let offline = text.contains("this project's network goes through it"); let sid = c.sid.clone();
            div().w_full().px(px(10.)).py(px(8.)).rounded(px(10.)).bg(t.del_bg).border_1().border_color(t.red).text_color(t.red).text_size(px(13.)).flex().flex_col().gap(px(6.)).child(gpui_base::SelectableText::new(eid(&c.sid, c.idx, "err"), text.clone()))
                // (0.9.9) the machine this project's network goes through is offline: this computer's network, for now (until Tern quits)
                .when(offline, |d| d.child(div().id(SharedString::from(format!("net-now-{}", c.idx))).relative().child(probe(format!("net-now-{}", c.idx))).cursor_pointer().self_start().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_color(t.tx).text_size(px(12.5)).hover(|s| s.bg(t.hover)).child("Use this device's network for now")
                    .on_click(act(&c.ws, move |w, _, cx| { if let Some(pid) = w.proj_of(&sid).map(|p| p.id.clone()) { w.net_use_here_for_now(&pid, cx); } }))))
                .into_any_element() }
        Msg::Checkpoint { files, restored, .. } => {
            let (sid, idx) = (c.sid.clone(), c.idx); let s2 = sid.clone();
            div().w_full().flex().items_center().gap(px(10.)).px(px(10.)).py(px(6.)).rounded(px(10.)).border_1().border_color(t.bd).text_size(px(12.5)).text_color(t.mu)
                .child(div().size(px(7.)).rounded(px(4.)).bg(if *restored { t.amber } else { t.green }))
                .child(div().id(eid(&c.sid, idx, "cpl")).hover(|s| s.text_color(t.tx)).child(format!("{} · {} file{} changed", if *restored { "Restored" } else { "Checkpoint" }, files.len(), if files.len() == 1 { "" } else { "s" })).on_click(act(&c.ws, move |w, _, cx| w.show_checkpoint(&sid, idx, cx))))
                .child(div().flex_1())
                .child(chip(t).id(eid(&c.sid, idx, "cpr")).relative().child(probe(format!("{}:{}:cpr", c.sid, idx))).h(px(24.)).hover(|s| s.text_color(t.tx)).child(if *restored { "Undo restore" } else { "Restore" }).on_click(act(&c.ws, move |w, _, cx| w.restore_checkpoint(&s2, idx, cx))))
                .into_any_element()
        }
    })
}

fn code_chip(t: &Theme, s: &str) -> impl IntoElement { div().font_family(MONO).text_size(px(13.)).bg(t.chip).px(px(6.)).py(px(1.)).rounded(px(5.)).child(s.to_string()) }
fn card(t: &Theme, pending: bool, dim: bool) -> gpui_kit::Div {
    div().w_full().flex().flex_col().gap(px(8.)).px(px(12.)).py(px(10.)).rounded(px(12.)).bg(t.island2).border_1().border_color(if pending { t.amber } else { t.bd }).text_size(px(13.5)).when(dim, |d| d.opacity(0.75))
}

const FILE_TOOLS: [&str; 5] = ["Read", "Write", "Edit", "MultiEdit", "NotebookEdit"];

pub fn tool_card(t: &Theme, m: &Tool, c: &RowCtx, key: &str, cx: &mut App) -> Option<AnyElement> {
    let a = m.agent.as_ref().filter(|_| m.is_agent()); let running = m.state == ToolState::Run;
    // a shell or watcher that goes on in the background: its own state next to its name
    let bg = m.bg_task(); let bg_running = bg.is_some_and(|b| b.status == AgentStatus::Running);
    let okey = format!("tool{}", if m.id.is_empty() { key.to_string() } else { m.id.clone() });
    let open = c.open.get(&okey).copied().unwrap_or((c.expand || running) && a.is_none());
    let is_file = FILE_TOOLS.contains(&m.name.as_str()) && !m.summary.is_empty();
    let dur = m.ms.map(fmt_ms).unwrap_or_default();
    let dots: AnyElement = if bg_running { spin(13., t.clay).into_any_element() } else { match m.state { ToolState::Run => spin(13., t.clay).into_any_element(), ToolState::Err => icon("x", 13., t.red).into_any_element(), ToolState::Stopped => div().text_color(t.fa).text_size(px(11.)).child("■").into_any_element(), ToolState::Done => icon("check", 13., t.green).into_any_element() } };
    let (sid, ok2, tid) = (c.sid.clone(), okey.clone(), m.id.clone());
    let click = act(&c.ws, move |w, _, cx| { if w.sess(&sid).is_some_and(|s| crate::ui::chat::find_tool(&s.convo.msgs, &tid).is_some_and(|x| x.is_agent())) { w.open_agent(&sid, Some(tid.clone()), cx); } else { w.toggle_open(&sid, &ok2, open, cx); } });
    let sum = m.summary.clone();
    let head = div().id(eid(&c.sid, c.idx, &format!("tr{key}"))).flex().items_center().gap(px(7.)).w_full().min_w_0().text_color(t.tx).text_size(px(c.chat_size * 0.92))
        .child(dots)
        .child(div().font_weight(FontWeight::SEMIBOLD).flex_none().child(if a.is_some() { "Agent".to_string() } else { m.name.clone() }))
        .child(if let Some(a) = a { div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.mu).child(if a.description.is_empty() { m.summary.clone() } else { a.description.clone() }).into_any_element() }
            else if is_file { let s2 = sum.clone(); div().id(eid(&c.sid, c.idx, &format!("tf{key}"))).relative().child(probe(format!("tf:{sum}"))).cursor_pointer().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.blue).hover(|s| s.underline()).child(sum.clone())
                .tooltip({ let (ws, sid, f) = (c.ws.clone(), c.sid.to_string(), sum.to_string()); move |_, cx| crate::ui::opener::link_tip(Some(&ws), &crate::ui::opener::Source::Chat(sid.clone()), &f, cx) })
                .on_click({ let sid = c.sid.to_string(); act(&c.ws, move |w, window, cx| { let at = window.mouse_position(); w.open_target(&s2, crate::ui::opener::Source::Chat(sid.clone()), at, window, cx) }) }).into_any_element() }
            else { div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.mu).child(m.summary.clone()).into_any_element() })
        .when(is_file && a.is_none(), |d| d.child(div().flex_1()))
        .when_some(a, |d, a| d.child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(a.kind.clone())).child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(format!("{} tokens · {} tool{}{}", fmt_k(a.tokens), a.tools, if a.tools == 1 { "" } else { "s" }, if a.ms > 0 { format!(" · {}", fmt_ms(a.ms)) } else { String::new() }))))
        .when(a.is_none() && is_file && m.state == ToolState::Done && { static PREV: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new(); PREV.get_or_init(|| regex::Regex::new(r"(?i)\.(html?|svg|png|jpe?g|gif|webp|md|markdown)$").unwrap()).is_match(&m.summary) }, |d| { let f = m.summary.clone(); let (ws, sid) = (c.ws.clone(), c.sid.to_string());
            d.child(div().id(eid(&c.sid, c.idx, &format!("pv{key}"))).cursor_pointer().text_size(px(12.)).text_color(t.blue).hover(|s| s.underline()).child("Preview").on_click(move |_, _, cx| { cx.stop_propagation(); let root = ws.upgrade().map(|w| w.read(cx).cwd_for(&sid)).unwrap_or_default(); let full = if f.starts_with('/') { f.clone() } else { format!("{root}/{f}") }; crate::ui::web::preview_file(&full); })) })
        .when(a.is_none() && running, |d| d.child(elapsed(t, m.t0)))
        .when_some(bg, |d, b| d.child(div().flex_none().text_size(px(12.)).text_color(match b.status { AgentStatus::Running => t.clay, AgentStatus::Done => t.green, AgentStatus::Failed => t.red, AgentStatus::Stopped => t.fa })
            .child(match b.status { AgentStatus::Running => "in the background", AgentStatus::Done => "finished in the background", AgentStatus::Failed => "failed in the background", AgentStatus::Stopped => "stopped" })))
        .when(a.is_none() && running && m.name == "Bash" && !m.id.is_empty() && !m.id.starts_with("sh-"), |d| { let (sid, id) = (c.sid.clone(), m.id.clone()); d.child(div().id(eid(&c.sid, c.idx, &format!("bg{key}"))).text_size(px(12.)).text_color(t.blue).hover(|s| s.underline()).child("Background").on_click(act(&c.ws, move |w, _, cx| w.background_tool(&sid, &id, cx)))) })
        .when(a.is_none() && !running && !dur.is_empty(), |d| d.child(div().flex_none().text_size(px(12.)).text_color(t.fa).child(dur.clone())))
        .child(if a.is_some() { div().flex_none().text_size(px(12.)).text_color(t.blue).child("Open ↗").into_any_element() } else { div().flex_none().child(icon(if open { "chevd" } else { "chev" }, 12., t.fa)).into_any_element() })
        .cursor_pointer().on_click(click);
    let mut el = div().w_full().flex().flex_col().gap(px(6.)).px(px(10.)).py(px(8.)).rounded(px(10.)).bg(t.island2).border_1().border_color(if m.state == ToolState::Err { t.red } else { t.bd }).child(head);
    // a working agent: its last steps, as the CLI lists them under the agent (it used to show only the last one)
    if let Some(a) = a.filter(|_| !c.one_line) { if a.status == AgentStatus::Running {
        let steps = agent_steps(&m.kids, 3);
        if steps.is_empty() { if let Some(l) = &a.last { el = el.child(div().flex().items_center().gap(px(6.)).text_size(px(12.5)).text_color(t.mu).child(spin(11., t.clay)).child(l.clone())); } }
        else {
            let n = steps.len(); let total = count_tools(&m.kids);
            el = el.child(div().flex().flex_col().gap(px(2.)).pl(px(20.)).text_size(px(12.5)).text_color(t.mu)
                .when(total > n, |d| d.child(div().text_color(t.fa).child(format!("+{} more tool use{}", total - n, if total - n == 1 { "" } else { "s" }))))
                .children(steps.into_iter().enumerate().map(|(i, (name, sum, run))| div().flex().items_center().gap(px(6.)).min_w_0().whitespace_nowrap().overflow_hidden()
                    .child(if run && i == n - 1 { spin(11., t.clay).into_any_element() } else { div().w(px(11.)).flex_none().text_color(t.fa).child("⎿").into_any_element() })
                    .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(t.tx).child(name)).child(div().min_w_0().overflow_hidden().text_ellipsis().child(sum)))));
        }
    } }
    // (0.10.0) "One line" (Settings → Claude → Tool calls): a closed card is its head alone, nothing under it
    let line_only = c.one_line && !open;
    if line_only { el = el.py(px(5.)); }
    if let (Some(d), false, false) = (&m.diff, open, line_only) { el = el.child(mini_diff(t, &d.del, &d.add, false)); }
    // what the tool gave back, in short, without opening the card (the CLI's ⎿ line)
    if !open && !line_only && a.is_none() { if let Some((lines, more, err)) = result_preview(m) {
        el = el.child(div().relative().child(probe(format!("tool-preview-{}", m.id))).flex().flex_col().pl(px(20.)).font_family(MONO).text_size(px(12.)).line_height(px(18.)).text_color(if err { t.red } else { t.mu })
            .children(lines.into_iter().map(|l| div().whitespace_nowrap().overflow_hidden().text_ellipsis().child(l)))
            .when(more > 0, |d| d.child(div().text_color(t.fa).child(format!("… +{more} line{}", if more == 1 { "" } else { "s" })))));
    } }
    if open {
        let cmd = if m.name == "Bash" { m.input.as_ref().and_then(|i| i["command"].as_str()).unwrap_or("").to_string() } else { String::new() };
        if !cmd.is_empty() { el = el.child(code_block(eid(&c.sid, c.idx, &format!("cmd{key}")), "bash", &format!("$ {cmd}"), t)); }
        else if let (Some(i), None) = (&m.input, &m.diff) { if i.as_object().is_some_and(|o| !o.is_empty()) { el = el.child(code_block(eid(&c.sid, c.idx, &format!("in{key}")), "input", &pretty(i), t)); } }
        if let Some(d) = &m.diff { el = el.child(mini_diff(t, &d.del, &d.add, true)); }
        // Copy the command and the output (no drag-selecting needed: touch)
        { let (c1, r1) = (cmd.clone(), m.result.clone().unwrap_or_default());
          let chipc = |id: String, label: &'static str| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).bg(t.chip).text_size(px(12.)).text_color(t.mu).child(label);
          if !c1.is_empty() || !r1.is_empty() { el = el.child(div().flex().gap(px(6.))
            .when(!c1.is_empty(), |d| d.child(chipc(format!("tc-cmd-{}-{key}", c.idx), "Copy command").on_click(act(&c.ws, move |w, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(c1.clone())); w.flash("Copied", cx); }))))
            .when(!r1.is_empty(), |d| d.child(chipc(format!("tc-out-{}-{key}", c.idx), "Copy output").on_click(act(&c.ws, move |w, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(r1.clone())); w.flash("Copied", cx); }))))); } }
        if let Some(r) = &m.result { let s: String = if r.chars().count() > 4000 { format!("{}\n… {} more characters", r.chars().take(4000).collect::<String>(), r.chars().count() - 4000) } else { r.clone() }; el = el.child(code_block(eid(&c.sid, c.idx, &format!("res{key}")), if m.state == ToolState::Err { "error" } else { "result" }, &s, t)); }
    }
    if !m.kids.is_empty() && a.is_none() {
        let kids: Vec<AnyElement> = m.kids.iter().enumerate().filter_map(|(i, k)| kid_row(t, k, c, &format!("{key}.{i}"), cx)).collect();
        el = el.child(div().ml(px(6.)).pl(px(10.)).border_l_1().border_color(t.bd).flex().flex_col().gap(px(6.)).children(kids));
    }
    Some(el.into_any_element())
}
/// The last `n` tool calls of an agent (name, what, still running), oldest first.
pub fn agent_steps(kids: &Msgs, n: usize) -> Vec<(String, String, bool)> {
    let mut v: Vec<(String, String, bool)> = kids.iter().rev().filter_map(|k| if let Msg::Tool(x) = k { Some((x.name.clone(), x.summary.clone(), x.state == ToolState::Run)) } else { None }).take(n).collect();
    v.reverse(); v
}
/// Lines added and removed between two versions of a passage (the lines both share at the start and the end are not
/// counted: an edit of one line in a five-line passage is +1 −1, as the CLI says).
pub fn changed_lines(old: &str, new: &str) -> (usize, usize) {
    let (o, n): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let pre = o.iter().zip(&n).take_while(|(a, b)| a == b).count();
    let suf = o[pre..].iter().rev().zip(n[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    (n.len() - pre - suf, o.len() - pre - suf)
}
fn count_tools(kids: &Msgs) -> usize { kids.iter().filter(|k| matches!(k, Msg::Tool(_))).count() }
/// A finished tool's result in short: a few lines (and how many more), or a count; and whether it failed.
pub fn result_preview(m: &Tool) -> Option<(Vec<String>, usize, bool)> {
    const SKIP: [&str; 5] = ["TodoWrite", "AskUserQuestion", "ExitPlanMode", "EnterPlanMode", "Skill"];
    if m.state == ToolState::Run || m.is_agent() || SKIP.contains(&m.name.as_str()) { return None }
    let err = m.state == ToolState::Err;
    if let (Some(d), false) = (&m.diff, err) {
        let (a, r) = changed_lines(&d.del, &d.add);
        let mut parts = vec![]; if a > 0 { parts.push(format!("+{a} line{}", if a == 1 { "" } else { "s" })); } if r > 0 { parts.push(format!("−{r} line{}", if r == 1 { "" } else { "s" })); }
        return (!parts.is_empty()).then(|| (vec![parts.join("  ")], 0, false))
    }
    let r = m.result.as_deref()?;
    static ANSI: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let ansi = ANSI.get_or_init(|| regex::Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap());
    let r = ansi.replace_all(r, "");
    if m.name == "Read" && !err { let n = r.lines().count(); return Some((vec![format!("Read {n} line{}", if n == 1 { "" } else { "s" })], 0, false)) }
    let lines: Vec<&str> = r.lines().map(|l| l.rsplit('\r').next().unwrap_or(l)).filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() { return (m.name == "Bash").then(|| (vec!["(no output)".to_string()], 0, false)) }
    let keep = if err { 2 } else { 3 };
    let shown = lines.iter().take(keep).map(|l| l.chars().take(300).collect::<String>()).collect();
    Some((shown, lines.len().saturating_sub(keep), err))
}
/// Whether a subagent's step has a row in its own view (`kid_row`).
pub fn kid_shows(m: &Msg) -> bool { matches!(m, Msg::Text { .. } | Msg::Thinking { .. } | Msg::Tool(_)) }
/// A message inside a tool (sub-agent thread).
pub fn kid_row(t: &Theme, m: &Msg, c: &RowCtx, key: &str, cx: &mut App) -> Option<AnyElement> {
    match m {
        Msg::Text { text, .. } => Some(markdown(eid(&c.sid, c.idx, &format!("k{key}")), text, t, c.chat_size, cx)),
        Msg::Thinking { text, streaming, .. } => { if !c.show_thinking && *streaming { return None } Some(div().text_size(px(13.)).text_color(t.mu).italic().child(if *streaming { "Thinking…".to_string() } else { text.chars().take(200).collect() }).into_any_element()) }
        Msg::Tool(x) => tool_card(t, x, c, key, cx),
        _ => None,
    }
}
fn mini_diff(t: &Theme, del: &str, add: &str, big: bool) -> AnyElement {
    let line = |s: &str, bg, sign: &str| div().px(px(10.)).bg(bg).whitespace_nowrap().overflow_hidden().text_ellipsis().child(format!("{sign} {s}"));
    div().w_full().rounded(px(8.)).overflow_hidden().font_family(MONO).text_size(px(13.)).line_height(px(20.)).text_color(t.tx).when(big, |d| d.max_h(px(240.)))
        .children(del.lines().take(if big { 200 } else { 1 }).map(|l| line(l, t.del_bg, "−")))
        .children(add.lines().take(if big { 200 } else { 1 }).map(|l| line(l, t.add_bg, "+")))
        .into_any_element()
}
/// The time since `t0`, as it runs: "3.4s", then "12s", "1m 4s"; the view it is in is drawn again when it changes.
fn running_time(t0: u64) -> String {
    let ms = crate::core::claude::now_ms().saturating_sub(t0);
    crate::ui::kit::clock(t0, if ms < 10_000 { 100 } else { 1000 });
    match ms { 0..10_000 => format!("{}.{}s", ms / 1000, ms % 1000 / 100), 10_000..60_000 => format!("{}s", ms / 1000), _ => format!("{}m {}s", ms / 60_000, ms % 60_000 / 1000) }
}
/// Seconds since a tool started, ticking.
pub fn elapsed(t: &Theme, t0: Option<u64>) -> AnyElement {
    match t0 { Some(t0) => div().flex_none().text_size(px(12.)).text_color(t.clay).child(running_time(t0)).into_any_element(), None => div().into_any_element() }
}

/// The questions as plain text, to paste elsewhere (another AI, a message): each question with its numbered options.
pub fn questions_text(qs: &[Question]) -> String {
    qs.iter().map(|q| {
        let mut o = if q.header.is_empty() { q.question.clone() } else { format!("{}: {}", q.header, q.question) };
        if q.multi_select { o.push_str(" (choose all that apply)"); }
        for (i, x) in q.options.iter().enumerate() {
            o.push_str(&format!("\n{}. {}", i + 1, x.label));
            if let Some(d) = x.description.as_deref().filter(|d| !d.trim().is_empty()) { o.push_str(&format!(" — {d}")); }
        }
        o
    }).collect::<Vec<_>>().join("\n\n")
}
/// An option's click picks it, unless the press was a drag that selected its text (to copy it).
fn unless_selecting(f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |e, window, cx| { if gpui_base::TextSelection::has_selection(window, cx) && !gpui_base::TextSelection::selected_text(window, cx).trim().is_empty() { return } f(e, window, cx) }
}
fn ask_card(t: &Theme, id: &str, qs: &[Question], state: AskState, answers: Option<&HashMap<String, String>>, c: &RowCtx) -> AnyElement {
    let pending = state == AskState::Pending;
    if !pending || qs.is_empty() {
        return card(t, false, false)
            .child(div().flex().items_center().gap(px(7.)).child(icon("help", 13., t.mu)).child(div().font_weight(FontWeight::SEMIBOLD).child(if qs.len() > 1 { format!("{} questions", qs.len()) } else { "Question".into() })).child(div().text_size(px(12.)).text_color(t.fa).child("Answered")))
            .children(qs.iter().map(|q| div().flex().gap(px(10.)).child(div().text_color(t.mu).child(if q.header.is_empty() { q.question.clone() } else { q.header.clone() })).child(div().text_color(t.tx).font_weight(FontWeight::MEDIUM).child(answers.and_then(|a| a.get(&q.question)).cloned().unwrap_or("—".into())))))
            .into_any_element();
    }
    let ui = c.ask.clone().unwrap_or_default();
    let multi = qs.len() > 1; let review = multi && ui.step == qs.len(); let q = &qs[ui.step.min(qs.len() - 1)];
    let ready = qs.iter().all(|q| ui.done(q));
    let set = |f: Box<dyn Fn(&mut AskUi, &[Question]) -> Option<HashMap<String, String>>>| { let (sid, id, qs2) = (c.sid.clone(), id.to_string(), qs.to_vec()); act(&c.ws, move |w, _, cx| w.ask_update(&sid, &id, &qs2, &*f, cx)) };
    let mut el = card(t, true, false).border_color(t.amber);
    let key_el = { let (ws, sid, id2, qs2) = (c.ws.clone(), c.sid.clone(), id.to_string(), qs.to_vec()); move |e: &gpui_kit::KeyDownEvent, window: &mut Window, cx: &mut App| { let k = e.keystroke.clone(); let _ = ws.update(cx, |w, cx| { if w.ask_key(&sid, &id2, &qs2, &k, window, cx) { cx.stop_propagation(); } }); } };
    if multi {
        el = el.child(div().flex().gap(px(4.)).flex_wrap()
            .children(qs.iter().enumerate().map(|(i, qq)| { let on = ui.step == i; div().id(eid(&c.sid, c.idx, &format!("at{i}"))).px(px(10.)).h(px(26.)).flex().items_center().rounded(px(8.)).text_size(px(12.5)).when(on, |d| d.bg(t.chip).text_color(t.tx)).when(!on, |d| d.text_color(t.mu)).child(format!("{}{}", if ui.done(qq) { "✓ " } else { "" }, if qq.header.is_empty() { format!("Question {}", i + 1) } else { qq.header.clone() })).on_click(set(Box::new(move |u, _| { u.step = i; u.hi = 0; None }))) }))
            .child(div().id(eid(&c.sid, c.idx, "atr")).px(px(10.)).h(px(26.)).flex().items_center().rounded(px(8.)).text_size(px(12.5)).when(review, |d| d.bg(t.chip).text_color(t.tx)).when(!review, |d| d.text_color(t.mu)).child("Review").on_click(set(Box::new(|u, qs| { u.step = qs.len(); None })))));
    }
    if review {
        el = el.children(qs.iter().enumerate().map(|(i, qq)| div().id(eid(&c.sid, c.idx, &format!("ar{i}"))).flex().gap(px(10.)).py(px(4.)).child(div().flex_1().text_color(t.mu).child(qq.question.clone())).child(div().text_color(if ui.done(qq) { t.tx } else { t.red }).child(if ui.done(qq) { ui.answer_of(qq).join(", ") } else { "not answered yet".into() })).on_click(set(Box::new(move |u, _| { u.step = i; None })))));
    } else {
        let step = ui.step;
        el = el.child(div().flex().gap(px(8.)).items_baseline().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD)
                .when(multi, |d| d.child(div().text_color(t.fa).text_size(px(12.)).child(format!("{}/{}", step + 1, qs.len()))))
                .when(!q.header.is_empty() && !multi, |d| d.child(div().px(px(6.)).rounded(px(5.)).bg(t.chip).text_size(px(12.)).text_color(t.mu).child(q.header.clone())))
                .child(div().flex_1().min_w_0().relative().child(probe(format!("{}:{}:aq", c.sid, c.idx))).child(TextView::markdown(eid(&c.sid, c.idx, &format!("aq{step}")), literal_md(&q.question)).selectable(true))))
            .child(div().text_size(px(12.)).text_color(t.fa).child(format!("{} · number keys work too", if q.multi_select { "Choose all that apply (Space), then Enter" } else { "Choose one" })));
        let picked = ui.pick.get(&q.question).cloned().unwrap_or_default();
        let preview = q.options.get(ui.hi).and_then(|o| o.preview.clone());
        let list = div().flex().flex_col().gap(px(6.)).flex_1().min_w_0()
            .children(q.options.iter().enumerate().map(|(i, o)| {
                let on = picked.contains(&o.label); let hi = ui.hi == i; let label = o.label.clone(); let qm = q.multi_select; let qq = q.question.clone(); let n = qs.len();
                div().id(eid(&c.sid, c.idx, &format!("qo{step}.{i}"))).relative().child(probe(format!("{}:{}:qo{step}.{i}", c.sid, c.idx))).flex().items_center().gap(px(10.)).px(px(10.)).py(px(7.)).rounded(px(9.)).border_1()
                    .bg(if on { t.sel_soft } else { t.chip }).border_color(if on { t.clay } else if hi { t.bd2 } else { t.bd })
                    .child(div().w(px(18.)).text_size(px(12.)).text_color(t.fa).child(format!("{}", i + 1)))
                    .child(div().size(px(16.)).flex().items_center().justify_center().rounded(px(if qm { 4. } else { 8. })).border_1().border_color(t.bd2).text_size(px(11.)).text_color(t.clay).child(if on { "✓" } else { "" }))
                    .child(div().flex().flex_col().flex_1().min_w_0().child(div().text_color(t.tx).child(TextView::markdown(eid(&c.sid, c.idx, &format!("ql{step}.{i}")), literal_md(&o.label)).selectable(true)))
                        .when_some(o.description.clone(), |d, x| d.child(div().text_size(px(12.)).text_color(t.mu).child(TextView::markdown(eid(&c.sid, c.idx, &format!("qd{step}.{i}")), literal_md(&x)).selectable(true)))))
                    .on_click(unless_selecting(set(Box::new(move |u, _| { u.hi = i; let cur = u.pick.entry(qq.clone()).or_default(); if qm { if let Some(p) = cur.iter().position(|x| x == &label) { cur.remove(p); } else { cur.push(label.clone()); } } else { *cur = vec![label.clone()]; u.other.remove(&qq); if n == 1 { return Some(HashMap::from([(qq.clone(), label.clone())])) } u.step += 1; u.hi = 0; } None }))))
            }))
            .child({ let on = ui.other.get(&q.question).is_some_and(|s| !s.trim().is_empty()); let hi = ui.hi == q.options.len(); let qm = q.multi_select;
                div().flex().items_center().gap(px(10.)).px(px(10.)).py(px(4.)).rounded(px(9.)).border_1().bg(if on { t.sel_soft } else { t.chip }).border_color(if on { t.clay } else if hi { t.bd2 } else { t.bd }).text_color(t.fa)
                .child(div().w(px(18.)).text_size(px(12.)).child(format!("{}", q.options.len() + 1)))
                .child(div().size(px(16.)).flex().items_center().justify_center().rounded(px(if qm { 4. } else { 8. })).border_1().border_color(t.bd2).text_size(px(11.)).text_color(t.clay).child(if on { "✓" } else { "" }))
                .child(div().flex_1().min_w_0().children(c.ask_inputs.get(step).map(|inp| gpui_component::input::Input::new(inp).appearance(false)))) });
        el = el.child(div().flex().gap(px(10.)).child(list).when_some(preview, |d, p| d.child(div().w(gpui_kit::relative(0.45)).font_family(MONO).text_size(px(12.5)).bg(t.bg).rounded(px(8.)).p(px(10.)).child(TextView::markdown(eid(&c.sid, c.idx, &format!("qp{step}")), literal_md(&p)).selectable(true)))));
    }
    let (sid, id2, qs2) = (c.sid.clone(), id.to_string(), qs.to_vec());
    let send = act(&c.ws, move |w, _, cx| { let ui = w.ask_ui(&sid, &id2); if qs2.iter().all(|q| ui.done(q)) { let a = qs2.iter().map(|q| (q.question.clone(), ui.answer_of(q).join(", "))).collect(); w.answer_card(&sid, &id2, None, None, Some(a), cx); } });
    let done_q = ui.done(q);
    el = el.child(div().flex().items_center().gap(px(8.)).pt(px(4.))
        .when(multi && !review, |d| d.child(chip(t).id(eid(&c.sid, c.idx, "aback")).child("← Back").when(ui.step == 0, |d| d.opacity(0.5)).on_click(set(Box::new(|u, _| { u.step = u.step.saturating_sub(1); None })))))
        .child(if multi && !review { primary(t).id(eid(&c.sid, c.idx, "anext")).relative().child(probe(format!("{}:{}:anext", c.sid, c.idx))).child(if done_q { "Next →" } else { "Skip for now →" }).on_click(set(Box::new(|u, _| { u.step += 1; u.hi = 0; None }))).into_any_element() }
            else { primary(t).id(eid(&c.sid, c.idx, "asend")).relative().child(probe(format!("{}:{}:asend", c.sid, c.idx))).when(!ready, |d| d.opacity(0.5)).child(if multi { "Send answers" } else { "Send answer" }).on_click(send).into_any_element() })
        .child(div().flex_1())
        .child({ let txt = questions_text(qs); chip(t).id(eid(&c.sid, c.idx, "acopy")).relative().child(probe(format!("{}:{}:acopy", c.sid, c.idx))).child("Copy")
            .on_click(act(&c.ws, move |w, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(txt.clone())); w.flash("Copied", cx); })) })
        .child(div().flex().gap(px(4.)).items_center().text_size(px(12.)).text_color(t.fa).child(kbd(t, "↑↓")).child("move").child(kbd(t, "Space")).child("pick").child(kbd(t, "⏎")).child(if review || !multi { "send" } else { "next" }).when(multi, |d| d.child(kbd(t, "←→")).child("questions"))));
    match c.ask_focus.clone() { Some(f) => el.id(eid(&c.sid, c.idx, "askcard")).track_focus(&f).on_key_down(key_el).into_any_element(), None => el.into_any_element() }
}

trait RotExt { fn with_transformation_rot(self) -> Self; }
impl RotExt for gpui_kit::Div { fn with_transformation_rot(self) -> Self { self } }

/// A pasted image as a data: URL (what Claude receives), and back as a drawable image (thumbnails, bubbles).
pub fn data_url(fmt: gpui_kit::ImageFormat, bytes: &[u8]) -> String {
    use base64::Engine;
    let mime = match fmt { gpui_kit::ImageFormat::Jpeg => "image/jpeg", gpui_kit::ImageFormat::Gif => "image/gif", gpui_kit::ImageFormat::Webp => "image/webp", gpui_kit::ImageFormat::Svg => "image/svg+xml", _ => "image/png" };
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}
fn image_bytes(path: &std::path::Path) -> Option<(gpui_kit::ImageFormat, Vec<u8>)> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    let fmt = match ext.as_str() { "png" => gpui_kit::ImageFormat::Png, "jpg" | "jpeg" => gpui_kit::ImageFormat::Jpeg, "gif" => gpui_kit::ImageFormat::Gif, "webp" => gpui_kit::ImageFormat::Webp, _ => return None };
    let b = std::fs::read(path).ok()?; if b.len() > 8_000_000 { return None }
    Some((fmt, b))
}
pub fn image_file(path: &std::path::Path) -> Option<String> {
    let (fmt, b) = image_bytes(path)?; Some(data_url(fmt, &b))
}

#[cfg(test)]
mod tests {
    #[test]
    fn file_names_become_links_and_code_stays_code() {
        let md = "Saved in `.dev/review/FIX.md` and src/app/main.ts:12.\nSee https://x.com/a.md and `npm run build`.\n```\nkeep src/a.ts\n```\n";
        let out = super::link_files(md);
        assert!(out.contains("[.dev/review/FIX.md](tern-file:.dev/review/FIX.md)") && !out.contains("`.dev"), "{out}");
        assert!(out.contains("[src/app/main.ts:12](tern-file:src/app/main.ts:12)"), "{out}");
        assert!(out.contains("https://x.com/a.md") && !out.contains("(tern-file:https"), "{out}");
        // a link stays one link, also with `code` as its text or brackets in its address
        for l in ["[`src/a.rs`](src/a.rs)", "[`foo()`](src/a.rs#L3)", "[wiki](https://a.b/c_(d))", "[x](src/a.ts)"] { assert_eq!(super::link_files(l), l); }
        // (~~~ and longer fences are code too; a picture alone in its paragraph is drawn by itself, not one in code or in a line)
        assert_eq!(super::link_files("~~~\n`a/b.md`\n~~~\n````\n```\n`a/b.md`\n````\n"), "~~~\n`a/b.md`\n~~~\n````\n```\n`a/b.md`\n````\n");
        let kinds = |t: &str| super::segments(t).iter().map(|s| match s { super::Seg::Md(_) => 'm', super::Seg::Rich(..) => 'r', super::Seg::Pic(_) => 'p' }).collect::<String>();
        for (t, want) in [("a\n\n![x](/a.png)\n\nb", "mpm"), ("![x](/a.png)\n![y](/b.png)\n", "pp"), ("a ![x](/a.png)\n", "m"), ("a\n![x](/a.png)\nb\n", "m"), ("- ![x](/a.png)\n", "m"), ("```\n\n![x](/a.png)\n\n```\n", "m"), ("~~~\n\n![x](/a.png)\n\n~~~\n", "m"),
            ("````md\n```svg\n<svg/>\n```\n````\n", "m"), ("```svg\n<svg/>\n```\n", "r"), ("[![x](/a.png)](https://a.b)\n", "p"), ("```html\nno tag\n```\n\n![x](/a.png)\n", "mp")] { assert_eq!(kinds(t), want, "{t:?}"); }
        assert_eq!(super::link_files("[a `b`](my docs/a.md), `x/y z.md`"), "[a `b`](<my docs/a.md>), [x/y z.md](tern-file:x/y%20z.md)");
        assert_eq!(super::fix_links("`[a](b c.md)` [a](b c.md) src/a.rs"), "`[a](b c.md)` [a](<b c.md>) src/a.rs");
        assert!(out.contains("`npm run build`") && out.contains("keep src/a.ts\n"), "{out}");
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::core::claude::{Diff, Tool, ToolState};
    fn tool(name: &str, state: ToolState, result: Option<&str>, diff: Option<(&str, &str)>) -> Tool {
        Tool { raw: None, id: "t".into(), name: name.into(), summary: String::new(), input: None, diff: diff.map(|(d, a)| Diff { del: d.into(), add: a.into() }), state, result: result.map(String::from), t0: None, ms: None, open: false, agent: None, kids: Default::default() }
    }
    #[test]
    fn a_finished_tool_shows_its_result_in_short() {
        let out = (1..=10).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        assert_eq!(result_preview(&tool("Bash", ToolState::Done, Some(&out), None)), Some((vec!["line 1".into(), "line 2".into(), "line 3".into()], 7, false)));
        assert_eq!(result_preview(&tool("Bash", ToolState::Done, Some("\x1b[32mok\x1b[0m\n\n"), None)), Some((vec!["ok".into()], 0, false)), "colors and empty lines are left out");
        assert_eq!(result_preview(&tool("Bash", ToolState::Done, Some(""), None)), Some((vec!["(no output)".into()], 0, false)));
        assert_eq!(result_preview(&tool("Read", ToolState::Done, Some("a\nb\nc"), None)), Some((vec!["Read 3 lines".into()], 0, false)));
        assert_eq!(result_preview(&tool("Bash", ToolState::Err, Some("boom\nat x\nat y"), None)), Some((vec!["boom".into(), "at x".into()], 1, true)));
        assert_eq!(result_preview(&tool("Bash", ToolState::Run, Some("x"), None)), None, "not while it runs");
        assert_eq!(result_preview(&tool("TodoWrite", ToolState::Done, Some("x"), None)), None);
        // an edit of one line in a passage of three
        assert_eq!(result_preview(&tool("Edit", ToolState::Done, Some("ok"), Some(("a\nb\nc", "a\nB\nc")))), Some((vec!["+1 line  −1 line".into()], 0, false)));
        assert_eq!(changed_lines("a\nb", "a\nb\nc\nd"), (2, 0));
        assert_eq!(changed_lines("", "x\ny"), (2, 0));
    }
}
