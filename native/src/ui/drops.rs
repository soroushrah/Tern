//! (0.18.2) Files dropped into Tern, by where they land: the middle opens them, Claude's chat attaches them, a terminal
//! gets their paths typed, the file tree takes a copy (ui/files.rs). One function (`drops_at`) marks and hears every one of
//! these places, in every window; the rows of Tern's own file tree dropped there count as files from Finder do.
use crate::ui::chat::TabDrag;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, Context, ExternalPaths, SharedString, Window};

/// Where files land.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// the middle: they open (in this group, when the editor is split)
    Open(Option<usize>),
    /// a chat (None: the one in use)
    Chat(Option<String>),
    /// this terminal
    Term(String),
}
impl Place {
    fn key(&self) -> String { match self { Place::Open(None) => "open".into(), Place::Open(Some(i)) => format!("open-{i}"), Place::Chat(None) => "chat".into(), Place::Chat(Some(s)) => format!("chat-{s}"), Place::Term(_) => "term".into() } }
}

/// What a page says when it does not take the files itself is only believed for a drop that just happened on it.
const SAID_IN: std::time::Duration = std::time::Duration::from_secs(5);
/// The files dropped last on each web page (by its tab), and when.
static ON_PAGE: std::sync::Mutex<Vec<(String, Vec<String>, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
pub fn on_page(tab: &str, paths: Vec<String>) { let mut l = ON_PAGE.lock().unwrap_or_else(|e| e.into_inner()); l.retain(|x| x.0 != tab && x.2.elapsed() < SAID_IN); l.push((tab.to_string(), paths, std::time::Instant::now())); }
fn from_page(tab: &str) -> Vec<String> { let mut l = ON_PAGE.lock().unwrap_or_else(|e| e.into_inner()); match l.iter().position(|x| x.0 == tab) { Some(i) => { let x = l.remove(i); if x.2.elapsed() < SAID_IN { x.1 } else { vec![] } } None => vec![] } }

/// GPUI shows nothing under the pointer after a key until the mouse moves, and files coming from Finder are no move of the
/// mouse to it: dropped right after typing they went nowhere, on every place. Each window's root says it moved.
pub fn pointer_is_back(window: &mut Window, cx: &mut gpui_kit::App) {
    if !cx.has_active_drag() || !window.last_input_was_keyboard() { return }
    window.defer(cx, |window, cx| { let position = window.mouse_position(); window.dispatch_event(gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position, pressed_button: Some(gpui_kit::MouseButton::Left), modifiers: Default::default() }), cx); });
}

/// Paths as a shell reads them, not run.
fn typed(paths: &[String]) -> String { paths.iter().map(|p| format!("{} ", crate::core::taskvars::quote_path(crate::core::remote::split(p).map(|x| x.1).unwrap_or(p)))).collect() }
impl Workspace {
    /// `el` takes dropped files: while some are dragged over it, it is marked. The place must be `relative`.
    pub fn drops_at<E: InteractiveElement + ParentElement + 'static>(&self, el: E, to: Place, cx: &mut Context<Self>) -> E {
        let (a, b) = (to.clone(), to.clone());
        let el = el.on_drop(cx.listener(move |w, p: &ExternalPaths, window, cx| { let v: Vec<String> = p.paths().iter().map(|x| x.to_string_lossy().to_string()).collect(); let own = crate::ui::dragout::is_own(&v); w.dropped(&a, v, own, window, cx); }))
            .on_drop(cx.listener(move |w, d: &TabDrag, window, cx| { if d.kind == "tree" { w.dropped(&b, d.id.split('\n').map(str::to_string).collect(), true, window, cx); } }));
        // (only while something is dragged: nothing more is drawn at rest)
        if !cx.has_active_drag() { return el }
        let t = self.theme(); let id = format!("drop-{}", to.key());
        let mark = move |s: gpui_kit::StyleRefinement| s.border_color(t.blue).bg(t.blue.opacity(0.10));
        el.child(div().id(SharedString::from(id.clone())).absolute().inset_0().rounded(px(14.)).border_2().border_color(gpui_kit::transparent_black())
            .drag_over::<ExternalPaths>({ let id = id.clone(); move |s, _, _, _| { seen(&id); mark(s) } })
            .drag_over::<TabDrag>(move |s, d, _, _| if d.kind == "tree" { seen(&id); mark(s) } else { s }))
    }
    /// Files or folders let go at a place. `own`: rows of Tern's own file tree (a folder of them never opens as a project).
    pub fn dropped(&mut self, to: &Place, paths: Vec<String>, own: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.act_in(window, cx);
        match to {
            Place::Open(g) => {
                if let Some(i) = g { self.editx_focus_group(*i, window, cx); }
                self.open_dropped(paths.into_iter().filter(|p| !own || !self.is_dir(p)).collect(), window, cx);
            }
            Place::Chat(sid) => {
                let sid = match sid.clone().or_else(|| self.project().and_then(|p| p.active_session.clone())) { Some(s) => s, None => { if self.project().is_none() { return self.open_dropped(paths, window, cx) } self.new_session(cx) } };
                self.show_claude = true;
                self.attach(&sid, paths, cx);
                // the message goes on where the files went
                if let Some(i) = self.panes_ui.get(&sid).map(|u| u.input.clone()) { i.update(cx, |s, cx| s.focus(window, cx)); }
                cx.notify();
            }
            Place::Term(id) => {
                self.term_paths(id, paths, cx);
                if let Some(f) = self.terms.iter().find(|x| x.id == *id).map(|x| x.surf.focus.clone()) { window.focus(&f, cx); }
                self.redraw(crate::ui::parts::TERM, cx);
            }
        }
    }
    /// Paths for a terminal, as they are on its machine: a file of this device is sent to another one first, as Claude's chat does.
    fn term_paths(&mut self, id: &str, paths: Vec<String>, cx: &mut Context<Self>) {
        use crate::core::{remote, xfer};
        let Some((cwd, proj)) = self.terms.iter().find(|t| t.id == id).map(|t| (t.cwd.clone(), t.proj.clone())) else { return };
        let on = |p: &str| remote::split(p).map(|x| x.0.to_string()).filter(|m| !remote::localengine::is_engine(m)); let there = on(&cwd);
        if let Some(p) = paths.iter().find(|p| { let m = on(p); m.is_some() && m != there }) { let said = format!("{} is on {}", xfer::base(p), self.machine_name(p)); self.flash(&said, cx); return }
        if there.is_none() || paths.iter().all(|p| remote::is_remote(p)) { self.term_type(id, &typed(&paths)); return }
        let root = self.saved.projects.iter().find(|p| p.id == proj).map(|p| p.root.clone()).filter(|r| on(r) == there).unwrap_or(cwd);
        let first = paths.iter().find(|p| !remote::is_remote(p)).map(|p| xfer::base(p)).unwrap_or_default(); let said = format!("Sending {first} to {}…", self.machine_name(&root)); self.flash(&said, cx);
        let tag = format!("termdrop\u{1}{id}");
        std::thread::spawn(move || {
            let day = crate::core::claude::now_ms() as u64 / 86_400_000; let mut v = vec![]; let mut links = 0;
            for p in paths { if remote::is_remote(&p) { v.push(p); continue } links += xfer::links_in(&[p.clone()]);
                match crate::ui::chat::attach::send_there(&root, &p, day, &|_| {}, &Default::default()) { Ok(t) => v.push(t), Err(e) => { remote::emit_db(tag, Err(format!("{} was not sent: {e}", xfer::base(&p)))); return } } }
            remote::emit_db(tag, Ok(serde_json::json!({"paths": v, "links": links})));
        });
    }
    pub fn on_term_drop(&mut self, id: &str, r: Result<serde_json::Value, String>, cx: &mut Context<Self>) {
        let v = match r { Ok(v) => v, Err(e) => { self.flash(&e, cx); return } };
        let n = v["links"].as_u64().unwrap_or(0) as usize; if n > 0 { self.flash(&crate::core::xfer::links_said(n), cx); }
        self.term_type(id, &typed(&serde_json::from_value::<Vec<String>>(v["paths"].clone()).unwrap_or_default())); self.redraw(crate::ui::parts::TERM, cx);
    }
    /// Files open in tabs, where they are (the last one is shown); a folder opens as a project.
    pub fn open_dropped(&mut self, paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let (dirs, files): (Vec<String>, Vec<String>) = paths.into_iter().partition(|p| !crate::core::remote::is_remote(p) && std::path::Path::new(p).is_dir());
        for d in dirs { self.open_project_from(&d, cx); }
        let Some((last, more)) = files.split_last() else { return };
        // nothing open: the last file's folder is the project (as from the Dock)
        if self.project().is_none() { self.open_path(last, window, cx); }
        // (the others are read when their tab is first shown)
        for f in more {
            let f = self.own_path(f);
            if self.wins.holder("file", &f).is_some() { continue }
            self.note_recent(&f);
            if let Some(p) = self.project_mut() { if !p.tabs.iter().any(|t| t.path == f) { p.tabs.push(crate::core::store::Tab { path: f, dirty: false }); } }
        }
        self.open_file(last, window, cx);
    }
    /// A page did not take the files dropped on it: they open, as anywhere else in the middle.
    pub fn page_drop(&mut self, tab: &str, window: &mut Window, cx: &mut Context<Self>) {
        let v = from_page(tab);
        if !v.is_empty() { self.dropped(&Place::Open(None), v, false, window, cx); }
    }
    /// File → Open File…: the standard picker; the files open in tabs.
    pub fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Open".into()) });
        cx.spawn_in(window, async move |w, cx| {
            if let Ok(Ok(Some(paths))) = rx.await { let _ = w.update_in(cx, |w, window, cx| { w.act_in(window, cx); w.open_dropped(paths.iter().map(|p| p.to_string_lossy().to_string()).collect(), window, cx) }); }
        }).detach();
    }
}
/// (tests: which place was marked in the last frame)
#[cfg(test)] thread_local! { pub static MARKED: std::cell::RefCell<Vec<String>> = Default::default(); }
fn seen(_id: &str) { #[cfg(test)] MARKED.with(|m| m.borrow_mut().push(_id.to_string())); }
