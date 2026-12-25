//! (0.18.2) What goes to Claude beside the words: files dropped on a chat, pasted, or chosen with the button, all through
//! `attach`. A picture Claude can see goes as a picture; any other file or folder by its path, which Claude reads itself.
//! Each is a chip over the box. In a project on another machine the file is sent there first, into the project's
//! `.tern/attached/` (git leaves it out), and Claude gets the path there; a message waits until its files are there.
use super::{rows, Workspace};
use crate::core::{mention, remote, xfer};
use crate::theme::Theme;
use crate::ui::kit::*;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, SharedString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// being looked at, or sent to the other machine (how much of it)
    Busy(f32),
    /// Claude gets this path
    Ready(String),
    Failed(String),
}
#[derive(Clone, Debug)]
pub struct Attached { pub id: u64, pub src: String, pub name: String, pub dir: bool, pub st: State, stop: Arc<AtomicBool>, from: From }
/// Where a chip came from: the person's own, back with a message (which still names the copy on the other machine: ✕ leaves it there),
/// or with the last step in the history (the next step takes it away again).
#[derive(Clone, Copy, Debug, PartialEq)]
enum From { Person, Message, History }

/// Files sent to another machine for Claude are kept there this long.
const KEPT_DAYS: u64 = 30;
enum Found { Picture(String), File(String), Moved(f32), Failed(String) }

/// Send a file or folder to the project's machine; its path there. (`day`: today, in days, first in its folder's name.)
pub fn send_there(root: &str, src: &str, day: u64, progress: &dyn Fn(f32), stop: &AtomicBool) -> Result<String, String> {
    let base = crate::core::fsx::own_private(root, "attached")?;
    // the ones of a while ago go
    if let Ok(v) = xfer::op(&base, serde_json::json!({"op": "dirs", "root": base})) {
        for d in serde_json::from_value::<Vec<String>>(v).unwrap_or_default() {
            let Some(name) = d.strip_prefix(&format!("{base}/")).filter(|n| !n.contains('/')) else { continue };
            if name.split_once('-').and_then(|(d, _)| d.parse::<u64>().ok()).is_some_and(|d| d + KEPT_DAYS < day) { let _ = xfer::op(&d, serde_json::json!({"op": "remove", "path": d})); }
        }
    }
    let dir = format!("{base}/{day}-{}", crate::core::store::uid()); let name = xfer::base(src);
    xfer::op(&dir, serde_json::json!({"op": "mkdir", "path": dir}))?;
    let r = xfer::upload_until(&[(src.to_string(), Some(name.clone()))], &dir, &|d, t| progress(d as f32 / t.max(1) as f32), &|| stop.load(Ordering::Relaxed));
    if let Err(e) = r { let _ = xfer::op(&dir, serde_json::json!({"op": "remove", "path": dir})); return Err(e) }
    Ok(remote::split(&dir).map(|x| x.1.to_string()).unwrap_or(dir) + "/" + &name)
}

impl Workspace {
    /// Files (or folders) for the next message of a chat.
    pub fn attach(&mut self, sid: &str, paths: Vec<String>, cx: &mut Context<Self>) {
        let Some(root) = self.proj_of(sid).map(|p| p.root.clone()) else { return };
        for src in paths {
            let src = if src.len() > 1 { src.trim_end_matches('/').to_string() } else { src };
            let Some(u) = self.panes_ui.get_mut(sid) else { self.chat.to_attach.entry(sid.to_string()).or_default().push(src); continue };
            if let Some(i) = u.files.iter().position(|f| f.src == src) { if matches!(u.files[i].st, State::Failed(_)) { u.files.remove(i); } else { continue } }
            // a file of the project's own machine (a row of its tree) is there already
            if let Some((m, p)) = remote::split(&src) {
                let there = remote::split(&root).is_some_and(|r| r.0 == m);
                let st = if there { State::Ready(p.to_string()) } else { State::Failed("It is on another machine".into()) };
                u.files.push(Attached { id: next(), name: xfer::base(&src), dir: false, st, src, stop: Default::default(), from: From::Person }); continue
            }
            let (id, stop) = (next(), Arc::new(AtomicBool::new(false)));
            u.files.push(Attached { id, name: xfer::base(&src), dir: false, st: State::Busy(0.), src: src.clone(), stop: stop.clone(), from: From::Person });
            let (away, day, sid) = (remote::is_remote(&root).then(|| root.clone()), crate::core::claude::now_ms() as u64 / 86_400_000, sid.to_string());
            cx.spawn(async move |w, cx| {
                let s2 = src.clone();
                let (dir, f) = cx.background_executor().spawn(async move {
                    match std::fs::metadata(&s2) {
                        Err(e) => (false, Found::Failed(e.to_string())), Ok(m) if m.is_dir() => (true, Found::File(s2)),
                        Ok(_) => (false, rows::image_file(std::path::Path::new(&s2)).map(Found::Picture).unwrap_or(Found::File(s2))),
                    }
                }).await;
                // (sent to another machine: it takes its time, on a thread of its own; how it goes comes as other transfers' does)
                if let (Some(root), Found::File(_)) = (&away, &f) {
                    let (root, tag) = (root.clone(), format!("attach\u{1}{sid}\u{1}{id}"));
                    std::thread::spawn(move || {
                        let last = std::cell::Cell::new(0f32);
                        let r = send_there(&root, &src, day, &|f| if f - last.get() >= 0.02 { last.set(f); remote::emit_db(tag.clone(), Ok(serde_json::json!({"dir": dir, "f": f}))); }, &stop);
                        let left = if dir && r.is_ok() { xfer::links_in(&[src.clone()]) } else { 0 };
                        remote::emit_db(tag.clone(), r.map(|p| serde_json::json!({"dir": dir, "path": p, "links": left})));
                    });
                    return
                }
                let _ = w.update(cx, |w, cx| w.attached(&sid, id, dir, f, cx));
            }).detach();
        }
        self.redraw(self.chat_parts(), cx);
    }
    pub fn on_attach(&mut self, parts: &[&str], r: Result<serde_json::Value, String>, cx: &mut Context<Self>) {
        let (Some(sid), Some(id)) = (parts.first(), parts.get(1).and_then(|x| x.parse().ok())) else { return };
        let dir = r.as_ref().is_ok_and(|v| v["dir"] == true);
        if let Ok(n @ 1..) = r.as_ref().map(|v| v["links"].as_u64().unwrap_or(0) as usize) { let name = r.as_ref().ok().and_then(|v| v["path"].as_str()).map(xfer::base).unwrap_or_default(); self.flash(&format!("{name}: {}", xfer::links_said(n)), cx); }
        let f = match r { Ok(v) => match v["path"].as_str() { Some(p) => Found::File(p.to_string()), None => Found::Moved(v["f"].as_f64().unwrap_or(0.) as f32) }, Err(e) => Found::Failed(e) };
        self.attached(sid, id, dir, f, cx);
    }
    fn attached(&mut self, sid: &str, id: u64, dir: bool, f: Found, cx: &mut Context<Self>) {
        let there = self.proj_of(sid).map(|p| p.root.clone()).filter(|r| remote::is_remote(r));
        let Some(u) = self.panes_ui.get_mut(sid) else { return };
        let Some(i) = u.files.iter().position(|x| x.id == id) else {
            // taken away meanwhile: what came there goes as well
            if let (Found::File(p), Some(root)) = (f, there) { drop_there(&root, &p); }
            return
        };
        u.files[i].dir = dir; self.chat.typed.insert(sid.to_string());
        match f {
            Found::Moved(x) => u.files[i].st = State::Busy(x),
            Found::File(p) => u.files[i].st = State::Ready(p),
            Found::Failed(e) => { u.files[i].st = State::Failed(e); u.hold = false; }
            Found::Picture(p) => { u.files.remove(i); u.imgs.push(p); }
        }
        // the message that waited for them
        if u.hold && !u.files.iter().any(|x| matches!(x.st, State::Busy(_))) {
            u.hold = false; let now = std::mem::take(&mut u.hold_now); let text = self.draft(sid);
            if self.send_box(sid, text, cx) { self.set_draft(sid, String::new(), cx); if now { self.read_now(sid, cx); } }
        }
        self.redraw(self.chat_parts(), cx);
    }
    /// Send a message with what is attached. False: not now (its files are on their way, and it goes by itself when they
    /// are there, or one of them could not be read); the words stay in the box.
    pub fn send_box(&mut self, sid: &str, text: String, cx: &mut Context<Self>) -> bool {
        let Some(u) = self.panes_ui.get_mut(sid) else { return false };
        if let Some((n, e)) = u.files.iter().find_map(|f| match &f.st { State::Failed(e) => Some((f.name.clone(), e.clone())), _ => None }) { self.flash(&format!("{n} is not attached: {e}"), cx); return false }
        if u.files.iter().any(|f| matches!(f.st, State::Busy(_))) { u.hold = true; /* (Send now says so after this) */ u.hold_now = false; self.redraw(self.chat_parts(), cx); return false }
        let files: Vec<String> = u.files.drain(..).filter_map(|f| match f.st { State::Ready(p) => Some(p), _ => None }).collect();
        let imgs = std::mem::take(&mut u.imgs); u.hold = false; if !files.is_empty() { self.chat.typed.insert(sid.to_string()); }
        self.mode_used(sid);
        self.send(mention::with(&text, &files), Some(sid.to_string()), imgs, cx);
        true
    }
    /// ✕ on a chip.
    pub fn detach_file(&mut self, sid: &str, id: u64, cx: &mut Context<Self>) {
        let there = self.proj_of(sid).map(|p| p.root.clone()).filter(|r| remote::is_remote(r));
        if let Some(u) = self.panes_ui.get_mut(sid) { if let Some(i) = u.files.iter().position(|f| f.id == id) {
            let f = u.files.remove(i); f.stop.store(true, Ordering::Relaxed);
            if let (State::Ready(p), Some(root), From::Person) = (&f.st, there, f.from) { drop_there(&root, p); }
            if u.files.is_empty() { u.hold = false; } self.chat.typed.insert(sid.to_string());
        } }
        self.redraw(self.chat_parts(), cx);
    }
    /// A message comes back into the box (edited, taken back, rewound, from the history): its files are chips again.
    pub(super) fn files_back<'a>(&mut self, sid: &str, text: &'a str) -> &'a str { self.chips_of(sid, text, From::Message) }
    /// A step in the history: the chips of the last step go, this message's come; the person's own stay.
    pub(super) fn files_step<'a>(&mut self, sid: &str, text: &'a str) -> &'a str {
        if let Some(u) = self.panes_ui.get_mut(sid) { u.files.retain(|f| f.from != From::History); }
        self.chips_of(sid, text, From::History)
    }
    fn chips_of<'a>(&mut self, sid: &str, text: &'a str, from: From) -> &'a str {
        let (files, rest) = mention::split(text);
        let Some(u) = self.panes_ui.get_mut(sid).filter(|_| !files.is_empty()) else { return text };
        for p in files { if !u.files.iter().any(|f| f.src == p || f.st == State::Ready(p.clone())) { u.files.push(Attached { id: next(), name: xfer::base(&p), dir: false, st: State::Ready(p.clone()), src: p, stop: Default::default(), from }); } }
        self.chat.typed.insert(sid.to_string()); rest
    }
    /// What stands in a chat's box, its files too, as it is kept when Tern ends or the chat is closed.
    pub fn box_text(&self, sid: &str) -> String {
        let files: Vec<String> = self.panes_ui.get(sid).into_iter().flat_map(|u| &u.files).filter_map(|f| match &f.st { State::Ready(p) => Some(p.clone()), _ => None }).collect();
        mention::with(&self.draft(sid), &files)
    }
    /// A tap on a file of a sent message opens it (on the project's machine when it went there).
    pub fn open_sent(&mut self, sid: &str, path: &str, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        // (one named in the words may be from the chat's folder)
        let cwd = self.cwd_for(sid); let there = remote::split(&cwd); let folder = there.map_or(cwd.as_str(), |x| x.1).trim_end_matches('/'); let path = if path.starts_with(['/', '~']) { path.to_string() } else { format!("{folder}/{path}") };
        let p = match there { Some((m, _)) => remote::join(m, &path), None => path };
        self.open_dropped(vec![p], window, cx);
    }
    /// The chips over the box.
    pub(super) fn chips(&self, t: &Theme, sid: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let u = self.panes_ui.get(sid).filter(|u| !u.files.is_empty())?;
        let list = u.files.iter().map(|f| {
            let (s1, s2, id, src) = (sid.to_string(), sid.to_string(), f.id, f.src.clone());
            let (bad, tip) = match &f.st { State::Failed(e) => (true, e.clone()), State::Ready(p) => (false, p.clone()), State::Busy(_) => (false, src.clone()) };
            div().id(SharedString::from(format!("file-{sid}-{id}"))).relative().child(probe(format!("file-{sid}-{}", f.name))).h(px(30.)).max_w(px(260.)).pl(px(8.)).pr(px(2.)).flex().items_center().gap(px(6.)).rounded(px(8.)).bg(t.chip).text_size(px(13.)).text_color(if bad { t.red } else { t.tx }).overflow_hidden()
                // (a press here leaves the keyboard in the box)
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| window.prevent_default())
                .when(bad, |d| d.border_1().border_color(t.red))
                // how much of it is there
                .when_some(match f.st { State::Busy(x) if x > 0. => Some(x), _ => None }, |d, x| d.child(div().absolute().left_0().bottom_0().h(px(2.)).w(gpui_kit::relative(x.min(1.))).bg(t.clay)))
                .child(if matches!(f.st, State::Busy(_)) { spin(12., t.clay).into_any_element() } else if f.dir { icon("folder", 14., t.mu).into_any_element() } else { crate::ui::tree::file_badge(&f.name, 18.) })
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(f.name.clone()))
                .child(div().id(SharedString::from(format!("rmfile-{sid}-{id}"))).relative().child(probe(format!("rmfile-{sid}-{}", f.name))).flex_none().size(px(24.)).rounded(px(6.)).flex().items_center().justify_center().text_size(px(11.)).text_color(t.mu).cursor_pointer().hover(|s| s.bg(t.hover)).child("✕")
                    .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.detach_file(&s1, id, cx); })))
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                // one that failed is tried again by a tap
                .when(bad, |d| d.cursor_pointer().on_click(cx.listener(move |w, _, _, cx| w.attach(&s2, vec![src.clone()], cx))))
        }).collect::<Vec<_>>();
        Some(div().flex().flex_wrap().gap(px(6.)).px(px(8.)).pt(px(6.)).children(list).into_any_element())
    }
}
fn next() -> u64 { static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1); N.fetch_add(1, Ordering::Relaxed) }
/// Take a sent copy away on the other machine (its own folder), in the background.
fn drop_there(root: &str, path: &str) {
    let Some((m, _)) = remote::split(root) else { return };
    let Some(dir) = path.rsplit_once('/').map(|x| x.0).filter(|d| d.contains("/.tern/attached/")) else { return };
    let d = remote::join(m, dir); std::thread::spawn(move || { let _ = xfer::op(&d, serde_json::json!({"op": "remove", "path": d})); });
}
