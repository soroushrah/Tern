//! (0.18.0) Opening things: one way for the chat, a file, the Markdown preview and a terminal. A web address opens in
//! the browser or Tern (Settings → General "Open links in"; the link's right-click menu has the other one); a path is
//! looked up where the project is (core/opener.rs) and opens in a tab, shows in the tree (a folder), or is chosen from
//! a list when several fit. An HTML file opens as a page (core/pages.rs).
use crate::core::opener::{self, Ask, Found, Kind};
use crate::core::remote;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::lspui::Jump;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, AnyView, App, Context, Pixels, Point, SharedString, WeakEntity, Window};

/// Where a link is written: its short paths are looked for from there first.
#[derive(Clone, Debug, PartialEq)]
pub enum Source { /** a session's chat */ Chat(String), /** a file (full path) */ File(String), /** a terminal tab */ Term(String) }
/// The small menu of a link: right-clicked (or held), or because a click needs a choice.
#[derive(Clone)]
pub enum Pop { Web(String), File(Found), Dir(String), Many(Found) }
#[derive(Default)]
pub struct OpenerState { pub pop: Option<(Pop, Point<Pixels>)>, /** the newest click wins */ pub seq: u64,
    /// the link under the pointer in a terminal while ⌘ is held (ui/terminal.rs), and the one pressed
    pub term: Option<TermLink>, pub term_press: Option<TermLink>,
    /// what the pointer with ⌘ over a link of a terminal or an editor says: the file's full path, its place, its window
    pub tip: Option<(AnyView, Point<Pixels>, u64)>,
    /// the pointer is still over the editor whose link is being looked up (its answer comes a moment later)
    tip_ok: bool,
    /// a folder being shown in the tree (its row may come later)
    pub tree_show: Option<String> }
#[derive(Clone, PartialEq, Debug)]
pub struct TermLink { pub tid: String, pub at: (crate::ui::termsurface::TextPos, crate::ui::termsurface::TextPos), pub target: String }

/// The editor's right-click menu: Open Link, or the other place for a web address.
#[derive(Clone, PartialEq, Debug, gpui_kit::Action)]
#[action(namespace = tern, no_json)]
pub struct OpenLink { pub target: String, /** the file it is in */ pub path: String, /** None: as a click does */ pub tern: Option<bool> }

pub fn is_page(path: &str) -> bool { let p = path.to_ascii_lowercase(); p.ends_with(".html") || p.ends_with(".htm") }
/// Whether a file can come to this device (a download, a page): not where it may only watch.
pub fn can_bring(path: &str) -> bool { !remote::only_watches(path) }
/// A path as its own machine writes it (never `tern://…`).
pub fn shown(path: &str) -> String { remote::split(path).map(|x| x.1.to_string()).unwrap_or_else(|| path.to_string()) }
fn parent(p: &str) -> String { p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default() }
/// An address some app opens that is neither a web page nor a path (`mailto:`, `slack://…`).
fn other_scheme(s: &str) -> bool { let l = s.to_ascii_lowercase(); !l.starts_with("file:") && (["mailto:", "tel:", "sms:", "facetime:"].iter().any(|p| l.starts_with(p)) || s.split_once("://").is_some_and(|x| !x.0.is_empty() && x.0.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))) }
/// A localhost page of another machine is not on this device: only Tern shows it, through that machine.
fn only_tern(w: &Workspace, url: &str) -> bool { opener::is_loopback(url) && remote::is_remote(&w.root()) }

impl Workspace {
    /// The worktree of one of the project's sessions that a path is in ("": none): that session's copy of the project.
    pub fn worktree_at(&self, path: &str) -> String {
        self.project().into_iter().flat_map(|p| &p.sessions).filter_map(|s| s.wt.as_ref()).map(|w| w.path.trim_end_matches('/')).find(|w| path.strip_prefix(w).is_some_and(|r| !w.is_empty() && (r.is_empty() || r.starts_with('/')))).unwrap_or("").to_string()
    }
    /// What to ask for a path written at `from`.
    fn open_ask(&self, target: &str, from: &Source, exact: bool) -> Ask {
        let root = self.root();
        let mut a = Ask { target: target.to_string(), root: root.clone(), exact, ..Default::default() };
        match from {
            Source::Chat(sid) => { let s = self.sess(sid); let cwd = self.cwd_for(sid); a.own = self.worktree_at(&cwd); if !cwd.is_empty() && cwd != root { a.near.push(cwd); } if let Some(s) = s { a.dirs.extend(s.add_dirs.iter().cloned()); } }
            Source::File(p) => { a.own = self.worktree_at(p); a.near.push(parent(p)); }
            Source::Term(id) => if let Some(x) = self.terms.iter().find(|x| &x.id == id) {
                a.tid = id.clone(); a.own = self.worktree_at(&x.cwd);
                // the folder of what runs in it now (the shell after `cd`); on another machine that one finds it by `tid`
                if let Some(d) = x.pty.as_ref().and_then(|p| p.master.as_ref()).and_then(|m| m.process_group_leader()).and_then(|p| opener::cwd_in(p as u32, &[&a.own, &root])) { a.near.push(d); }
                a.near.push(x.cwd.clone());
            }
        }
        a
    }
    /// Open what a link says: an address, or a path of this project's machine.
    pub fn open_target(&mut self, target: &str, from: Source, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) { self.open_or_menu(target, from, at, false, window, cx) }
    /// The menu of a link (a right-click, a long press).
    pub fn link_menu(&mut self, target: &str, from: Source, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) { self.open_or_menu(target, from, at, true, window, cx) }
    fn open_or_menu(&mut self, target: &str, from: Source, at: Point<Pixels>, menu: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.opener.seq += 1; let seq = self.opener.seq; self.opener.tip = None;
        let target = match target.strip_prefix("tern-file:") { Some(f) => opener::percent_decode(f), None => target.trim().to_string() };
        if target.is_empty() { return }
        let web = if opener::is_web(&target) { Some(target.clone()) } else if target.starts_with("www.") { Some(format!("https://{target}")) } else { None };
        if let Some(u) = web { if menu { self.link_pop(Pop::Web(u), at, window, cx); } else { self.open_web(&u, None, cx); } return }
        if other_scheme(&target) { crate::ui::opener::open_out(&target, cx); return }
        let ask = self.open_ask(&target, &from, false); let root = ask.root.clone();
        if root.is_empty() { return }
        cx.spawn_in(window, async move |w, cx| {
            let r = cx.background_executor().spawn(async move { opener::resolve(&ask) }).await;
            let _ = w.update_in(cx, |w, window, cx| {
                // a newer click, or another project shown meanwhile: this one is no longer asked for
                if w.opener.seq != seq || w.root() != root { return }
                match r {
                    Err(e) => w.flash(&e, cx),
                    Ok(f) => match f.kind {
                        Kind::None => w.flash(&format!("{} was not found", shown(&opener::plain(&target))), cx),
                        Kind::Many => w.link_pop(Pop::Many(f), at, window, cx),
                        Kind::Dir if menu || !w.in_project(&f.paths[0]) => { let d = f.paths[0].clone(); w.link_pop(Pop::Dir(d), at, window, cx); }
                        Kind::Dir => { let d = f.paths[0].clone(); w.tree_show(&d, cx); }
                        Kind::File if menu => w.link_pop(Pop::File(f), at, window, cx),
                        Kind::File => w.open_found(&f, 0, window, cx),
                    },
                }
            });
        }).detach();
    }
    fn in_project(&self, p: &str) -> bool { let r = self.root(); let r = r.trim_end_matches('/'); p == r || p.starts_with(&format!("{r}/")) }
    fn open_found(&mut self, f: &Found, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = f.paths.get(i).cloned() else { return };
        match f.line { Some(l) => self.jump_to(&p, Jump::At(l.max(1) as usize, f.col.unwrap_or(1).saturating_sub(1)), window, cx), None => self.open_file(&p, window, cx) }
    }
    fn link_pop(&mut self, p: Pop, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menus(cx); self.wins.layer = self.wins.id_of(window.window_handle()); self.opener.pop = Some((p, at)); cx.notify();
    }
    /// A web address: in Tern or the browser (`tern`: chosen now; None: the setting). A localhost page of a project on
    /// another machine is that machine's: always in Tern, through it.
    pub fn open_web(&mut self, url: &str, tern: Option<bool>, cx: &mut Context<Self>) {
        let only = only_tern(self, url);
        if only || tern.unwrap_or(self.saved.settings.open_links == "tern") { self.web_open(url, cx); } else { crate::ui::opener::open_out(url, cx); }
        // the browser was asked for: say why it is here
        if only && tern == Some(false) { let root = self.root(); self.say_in_tern(&root, cx); }
    }
    fn say_in_tern(&mut self, path: &str, cx: &mut Context<Self>) { let m = remote::split(path).map(|x| self.machine_label(x.0)).unwrap_or_default(); self.flash(&format!("The page is on {m}: opened in Tern"), cx); }
    /// An HTML file as a page: in Tern's web panel (reloaded when a file is saved) or this device's browser.
    pub fn open_page(&mut self, path: &str, tern: bool, cx: &mut Context<Self>) {
        let (path, root, far) = (path.to_string(), self.root(), remote::is_remote(path));
        let pid = self.saved.active_id.clone();
        cx.spawn(async move |w, cx| {
            let p2 = path.clone();
            let r = cx.background_executor().spawn(async move { crate::core::pages::address(&p2, &root) }).await;
            let _ = w.update(cx, |w, cx| {
                if w.saved.active_id != pid { return }
                match r {
                    Ok(u) if tern || far => {
                        let id = w.web_open(&u, cx);
                        if let Some(t) = w.web.tabs.iter_mut().find(|t| t.id == id) { t.on_save = true; }
                        if !tern { w.say_in_tern(&path, cx); }
                    }
                    Ok(u) => crate::ui::opener::open_out(&u, cx),
                    Err(e) if e.contains("does not know") => w.flash("Update Tern on the other machine to open its pages", cx),
                    Err(e) => w.flash(&e, cx),
                }
            });
        }).detach();
    }
    /// "Open with Default App": a file here; one of another machine is downloaded first, as Download Here does.
    pub fn open_with_app(&mut self, path: &str, cx: &mut Context<Self>) { if remote::is_remote(path) { self.download_and_open(path, cx); } else { self.open_default_app(path, cx); } }
    /// A folder of the project: opened, selected and scrolled to in the tree.
    pub fn tree_show(&mut self, dir: &str, cx: &mut Context<Self>) {
        self.show_tree();
        if self.saved.layout.claude_max && self.saved.layout.claude_dock == "side" { self.saved.layout.claude_max = false; self.chat.dirty = true; }
        let root = self.root().trim_end_matches('/').to_string(); let dir = dir.trim_end_matches('/').to_string();
        let mut dirs = vec![]; let mut d = dir.clone();
        while d.len() > root.len() { dirs.push(d.clone()); d = parent(&d); }
        for d in dirs.iter().rev() { if let Some(p) = self.project_mut() { p.expanded.insert(d.clone(), true); } if !self.tree.dirs.contains_key(d) { self.tree.load(d); } }
        if dir != root { self.files.sel = vec![dir.clone()]; self.opener.tree_show = Some(dir); }
        self.persist(); cx.notify();
    }
    /// (every frame) The folder asked for is scrolled to once its row is there.
    pub fn tree_show_step(&mut self) {
        let Some(d) = self.opener.tree_show.clone() else { return };
        if self.files.sel != [d.clone()] { self.opener.tree_show = None; return }
        if let Some(i) = self.files_rows().iter().position(|r| r.path == d) { self.tree.scroll.scroll_to_item(i, gpui_kit::ScrollStrategy::Center); self.opener.tree_show = None; }
    }
    /// The link of a terminal under the pointer while ⌘ is held (None: none any more), and its file's full path by it.
    pub fn term_link_set(&mut self, l: Option<TermLink>, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.opener.term == l { return }
        self.opener.tip = None;
        if let Some(l) = l.as_ref().filter(|l| !opener::is_web(&l.target)) {
            let ask = self.open_ask(&l.target, &Source::Term(l.tid.clone()), false); let theme = self.theme();
            let v = tip_view(l.target.clone(), Some(ask), theme, cx); self.tip_show(v, at, window);
        }
        self.opener.term = l; cx.notify();
    }
    fn tip_show(&mut self, v: AnyView, at: Point<Pixels>, window: &Window) { self.opener.tip = Some((v, at, self.wins.id_of(window.window_handle()))); }
    /// The same for a file's link in an editor, already looked up (`path`; None: the pointer is on something else).
    pub fn editor_tip(&mut self, path: Option<&str>, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        // ⌘ let go meanwhile: nothing to say any more
        if path.is_none() { self.opener.tip_ok = true; }
        let v = path.filter(|_| self.opener.tip_ok && window.modifiers().platform).map(|p| { let t = self.theme(); tip_view(shown(p), None, t, cx) });
        if v.is_none() && self.opener.tip.is_none() { return }
        self.opener.tip = None; if let Some(v) = v { self.tip_show(v, at, window); } cx.notify();
    }
    /// Drawn over everything, under the pointer.
    pub fn link_tip_view(&self) -> Option<AnyElement> {
        let (v, at, win) = self.opener.tip.clone()?;
        (win == self.wins.layer || self.wins.get(self.wins.layer).is_none()).then(|| popup_at(at + gpui_kit::point(px(6.), px(18.)), div().child(v)))
    }
    /// The pointer left the terminal, or the window went to the back: no link is under it any more.
    pub fn link_left(&mut self, cx: &mut Context<Self>) {
        self.opener.tip_ok = false;
        if self.opener.tip.take().is_some() | self.opener.term.take().is_some() { cx.notify(); }
    }
    /// The pointer left an editor (said a moment later: what a terminal shows by then is its own).
    pub fn editor_left(&mut self, cx: &mut Context<Self>) { if self.opener.term.is_none() { self.link_left(cx); } }
    /// A finger held on a terminal's link: its menu (a mouse has its right button). False: no link there.
    pub fn term_touch_hold(&mut self, id: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.layers_cover { return false }
        let Some(l) = self.term_link_at(id, at, window) else { return false };
        self.link_menu(&l.target, Source::Term(l.tid.clone()), at, window, cx); true
    }
    /// A path of this computer as the project (or a session's worktree) names it (core/opener.rs `in_roots`).
    pub fn own_path(&self, path: &str) -> String {
        if remote::is_remote(path) { return path.to_string() }
        let root = self.root(); let wts = self.project().into_iter().flat_map(|p| &p.sessions).filter_map(|s| s.wt.as_ref()).map(|w| w.path.as_str());
        opener::in_roots(path, &wts.chain([root.as_str()]).collect::<Vec<_>>())
    }
    /// A link's menu.
    pub fn link_pop_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (pop, at) = self.opener.pop.clone()?;
        let it = |id: String, label: String| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().px(px(10.)).min_h(px(28.)).flex().items_center().rounded(px(6.)).text_size(px(13.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label));
        macro_rules! act { ($id:expr, $label:expr, $f:expr) => { it($id.to_string(), $label.to_string()).on_click({ let f = $f; cx.listener(move |w: &mut Workspace, _, window, cx| { w.opener.pop = None; f(w, window, cx); cx.notify(); }) }).into_any_element() } }
        type W = Workspace; type C<'a> = Context<'a, Workspace>;
        let copy = |id: &str, label: &str, s: String| act!(id, label, move |w: &mut W, _: &mut Window, cx: &mut C| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(s.clone())); w.flash("Copied", cx); });
        let head = |s: String| div().px(px(10.)).py(px(4.)).text_size(px(12.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(s).into_any_element();
        // a path: as in the project, and a long one keeps its end (the name)
        let root = self.root(); let short = move |p: &str| p.strip_prefix(&format!("{}/", root.trim_end_matches('/'))).map(str::to_string).unwrap_or_else(|| shown(p));
        let head_path = |p: &str| div().px(px(10.)).py(px(4.)).text_size(px(12.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis_start().child(short(p)).into_any_element();
        let rows: Vec<AnyElement> = match pop {
            Pop::Web(u) => {
                let (u1, u2) = (u.clone(), u.clone());
                let mut v = vec![head(u.clone()), act!("lm-tern", "Open in Tern", move |w: &mut W, _: &mut Window, cx: &mut C| w.open_web(&u1, Some(true), cx)),
                    act!("lm-browser", "Open in Browser", move |w: &mut W, _: &mut Window, cx: &mut C| w.open_web(&u2, Some(false), cx))];
                v.push(copy("lm-copy", "Copy Link", u)); v
            }
            Pop::File(f) => {
                let p = f.paths[0].clone(); let (p1, p2, p3) = (p.clone(), p.clone(), p.clone());
                let mut v = vec![head_path(&p), act!("lm-open", "Open File", move |w: &mut W, window: &mut Window, cx: &mut C| w.open_found(&f, 0, window, cx))];
                let can = can_bring(&p);
                if can && is_page(&p) {
                    v.push(act!("lm-tern", "Open in Tern", move |w: &mut W, _: &mut Window, cx: &mut C| w.open_page(&p1, true, cx)));
                    v.push(act!("lm-browser", "Open in Browser", move |w: &mut W, _: &mut Window, cx: &mut C| w.open_page(&p2, false, cx)));
                }
                if can { v.push(act!("lm-app", "Open with Default App", move |w: &mut W, _: &mut Window, cx: &mut C| w.open_with_app(&p3, cx))); }
                v.push(copy("lm-copy", "Copy Path", shown(&p))); v
            }
            Pop::Dir(d) => {
                let (d1, d2, d3) = (d.clone(), d.clone(), d.clone());
                let mut v = vec![head_path(&d)];
                if self.in_project(&d) { v.push(act!("lm-tree", "Show in Tree", move |w: &mut W, _: &mut Window, cx: &mut C| w.tree_show(&d3, cx))); }
                v.push(act!("lm-term", "Open Terminal Here", move |w: &mut W, _: &mut Window, cx: &mut C| w.open_term_at(&d1, cx)));
                if !remote::is_remote(&d) { v.push(act!("lm-reveal", "Reveal in Finder", move |w: &mut W, _: &mut Window, _: &mut C| w.reveal_in_finder(&d2))); }
                v.push(copy("lm-copy", "Copy Path", shown(&d))); v
            }
            Pop::Many(f) => {
                let n = f.paths.len();
                std::iter::once(head(if n >= opener::MANY { format!("The first {n} files that fit") } else { format!("{n} files fit") }))
                    .chain(f.paths.iter().enumerate().map(|(i, p)| { let f = f.clone(); let l = short(p); act!(format!("lm-pick-{i}"), l, move |w: &mut W, window: &mut Window, cx: &mut C| w.open_found(&f, i, window, cx)) })).collect()
            }
        };
        Some(popup_at(at, div().id("lm-menu").relative().child(probe("lm-menu")).occlude().min_w(px(220.)).max_w(px(460.)).max_h(popup_max_h()).overflow_y_scroll().p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(rows)))
    }
}

/// (0.18.2) An address for the system's browser (or the app of its kind): every place of Tern opens one here. macOS gets it
/// without the window waiting for the browser (the toolkit's `open_url` waits on the window's thread), and what goes wrong
/// is said.
pub fn open_out(url: &str, cx: &mut App) {
    #[cfg(any(test, not(target_os = "macos")))]
    cx.open_url(url);
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let (tx, rx) = futures::channel::oneshot::channel::<Result<(), String>>();
        hand_over(url, tx);
        cx.spawn(async move |cx| if let Ok(Err(e)) = rx.await { cx.update(|cx| crate::ui::shell::with_ws(cx, move |w, _, cx| w.flash(&format!("The link did not open: {e}"), cx))); }).detach();
    }
}
#[cfg(all(target_os = "macos", not(test)))]
fn hand_over(url: &str, tx: futures::channel::oneshot::Sender<Result<(), String>>) {
    use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
    use objc2_foundation::{NSError, NSString, NSURL};
    let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) else { let _ = tx.send(Err("not a valid address".into())); return };
    let tx = std::sync::Mutex::new(Some(tx));
    // (called on a thread of the system's once the app has it)
    let done = block2::RcBlock::new(move |_: *mut NSRunningApplication, e: *mut NSError| {
        let r = unsafe { e.as_ref() }.map_or(Ok(()), |e| Err(e.localizedDescription().to_string()));
        if let Some(tx) = tx.lock().unwrap_or_else(|e| e.into_inner()).take() { let _ = tx.send(r); }
    });
    NSWorkspace::sharedWorkspace().openURL_configuration_completionHandler(&u, &NSWorkspaceOpenConfiguration::configuration(), Some(&done));
}
/// A hand is never quite still: a press on text that can be selected becomes a selection only once it moved this far (as in
/// browsers and editors), so a click on a link stays a click. The toolkit counts the first pixel. A double or triple click,
/// a Shift-click and everything that is not text (splitters, tabs) are as they were.
const SLOP: f32 = 4.;
pub type Press = std::rc::Rc<std::cell::Cell<Option<Point<Pixels>>>>;
/// Drawn first in every window: it sees the mouse before what is under it does.
pub fn press_slop(at: Press) -> impl IntoElement {
    gpui_kit::canvas(|_, _, _| {}, move |_, _, window, _| {
        use gpui_kit::{DispatchPhase, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
        let (down, moved, up) = (at.clone(), at.clone(), at);
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| if phase == DispatchPhase::Capture {
            let click = e.button == MouseButton::Left && e.click_count == 1 && !e.modifiers.shift && gpui_base::TextSelection::is_selectable_at(e.position, window, cx);
            down.set(click.then_some(e.position));
        });
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| if phase == DispatchPhase::Capture && let Some(p) = moved.get() {
            let (x, y) = (f32::from(e.position.x - p.x), f32::from(e.position.y - p.y));
            if e.pressed_button == Some(MouseButton::Left) && x * x + y * y < SLOP * SLOP { cx.stop_propagation(); } else { moved.set(None); }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| if phase == DispatchPhase::Capture { up.set(None); });
    }).absolute().size_0()
}
/// A click on a link of a Markdown text (the chat, the preview): opened, or its menu (right-click, long press).
pub fn on_text_link(ws: &WeakEntity<Workspace>, from: &Source, url: &str, e: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App) {
    let at = e.position(); let menu = e.is_right_click() || matches!(e, gpui_kit::ClickEvent::Touch(t) if t.long_press);
    let _ = ws.update(cx, |w, cx| if menu { w.link_menu(url, from.clone(), at, window, cx) } else { w.open_target(url, from.clone(), at, window, cx) });
}
/// The answer for the pointer over a link, kept a few seconds: moving over the same links does not search again.
fn looked_up(ask: &Ask) -> Found {
    static KEPT: std::sync::Mutex<Vec<(std::time::Instant, String, Found)>> = std::sync::Mutex::new(Vec::new());
    let key = format!("{ask:?}");
    { let mut g = KEPT.lock().unwrap_or_else(|e| e.into_inner()); g.retain(|x| x.0.elapsed() < std::time::Duration::from_secs(10)); if let Some(x) = g.iter().find(|x| x.1 == key) { return x.2.clone() } }
    let f = opener::resolve(ask).unwrap_or_default();
    let mut g = KEPT.lock().unwrap_or_else(|e| e.into_inner()); if g.len() >= 32 { g.remove(0); } g.push((std::time::Instant::now(), key, f.clone()));
    f
}
/// What the pointer over a link says: the address, or the file's full path once it is looked up.
struct LinkTip { text: SharedString, dark: Theme }
impl Render for LinkTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.dark;
        div().when(!self.text.is_empty(), |d| d.child(div().relative().child(probe(format!("tip:{}", self.text))).max_w(px(560.)).px(px(9.)).py(px(5.)).rounded(px(7.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().text_size(px(12.5)).text_color(t.tx).child(self.text.clone())))
    }
}
pub fn link_tip(ws: Option<&WeakEntity<Workspace>>, from: &Source, url: &str, cx: &mut App) -> AnyView {
    let target = match url.strip_prefix("tern-file:") { Some(f) => opener::percent_decode(f), None => url.to_string() };
    let path = !opener::is_web(&target) && !other_scheme(&target);
    let (ask, theme) = ws.and_then(|w| w.upgrade()).map(|w| { let w = w.read(cx); (path.then(|| w.open_ask(&target, from, false)), w.theme()) }).unwrap_or((None, Theme::dark()));
    tip_view(target, ask, theme, cx)
}
/// The words themselves: an address at once, a path when it is looked up (in the background, never while drawing).
fn tip_view(target: String, ask: Option<Ask>, theme: Theme, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        if let Some(ask) = ask {
            cx.spawn(async move |me: WeakEntity<LinkTip>, cx| {
                let f = cx.background_executor().spawn(async move { looked_up(&ask) }).await;
                let say = match f.kind { Kind::None => format!("{} was not found", shown(&opener::plain(&target))), Kind::Many => format!("{} files fit", f.paths.len()), _ => f.paths.first().map(|p| shown(p)).unwrap_or_default() };
                let _ = me.update(cx, |m, cx| { m.text = say.into(); cx.notify(); });
            }).detach();
            LinkTip { text: "".into(), dark: theme }
        } else { LinkTip { text: target.into(), dark: theme } }
    }).into()
}
/// Files where any word may name a file (in code a bare `name.rs` counts only in quotes: `a.b` is code there).
pub fn is_code(path: &str) -> bool { crate::core::lsp::lang_info(path).is_some() && !["md", "mdx", "markdown", "txt", "log", "csv", "json", "jsonc", "yml", "yaml", "toml", "ini", "conf"].contains(&path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str()) }
/// What the editor's right-click menu offers for the link it was opened on.
pub fn editor_links(state: &gpui_kit::Entity<gpui_component::input::EditorState>, path: &str, cx: &App) -> Vec<(&'static str, OpenLink)> {
    let s = state.read(cx); let Some(o) = s.context_menu_offset() else { return vec![] };
    let (line, at) = line_at(s.text(), o);
    let Some((_, target)) = opener::links_at(&line, at, is_code(path)).into_iter().next() else { return vec![] };
    let act = |tern| OpenLink { target: target.clone(), path: path.to_string(), tern };
    if !opener::is_web(&target) { return vec![("Open Link", act(None))] }
    vec![("Open in Tern", act(Some(true))), ("Open in Browser", act(Some(false)))]
}
/// The editor's right-click menu: a link's items first, then the usual ones.
pub fn editor_menu(mut menu: gpui_component::native_menu::NativeMenu, state: &gpui_kit::Entity<gpui_component::input::EditorState>, path: &str, cx: &mut App) -> gpui_component::native_menu::NativeMenu {
    let links = editor_links(state, path, cx); let any = !links.is_empty();
    for (label, a) in links { menu = menu.menu(label, Box::new(a)); }
    if any { menu = menu.separator(); }
    let s = state.read(cx); let spell = s.context_menu_misspelling(cx); let caps = s.context_menu_capabilities();
    menu = gpui_component::input::spelling_context_menu(menu, spell.as_ref());
    // where the name goes and what can be done with it, as the menu bar has it; what the file's engine cannot do is not there
    let read = caps.is_readonly(); let ids: Vec<(&'static str, &'static str)> = [("Go to Definition", "GotoDeclaration"), ("Peek Definition", "QuickImplementations"), ("Go to Type", "GotoTypeDeclaration"), ("Go to Implementation", "GotoImplementation"), ("Go to Super", "GotoSuperMethod"), ("Find Usages", "FindUsages"), ("Rename…", "RenameElement"), ("Quick Fix…", "ShowIntentionActions"), ("Generate…", "Generate"), ("Extract Method…", "ExtractMethod"), ("Extract Variable…", "IntroduceVariable"), ("Safe Delete", "SafeDelete"), ("Copy Reference", "CopyReference")].into_iter()
        .filter(|(_, id)| !(read && matches!(*id, "RenameElement" | "ShowIntentionActions" | "Generate" | "SafeDelete" | "ExtractMethod" | "IntroduceVariable")) && offered(id, path, cx)).collect();
    for (label, id) in ids { menu = menu.menu(label, Box::new(crate::ui::actions::RunAction { id: id.into() })); }
    gpui_component::input::default_context_menu(menu.separator(), caps.code_editor(false))
}
fn offered(id: &str, path: &str, cx: &App) -> bool { crate::ui::shell::ws_of(cx).is_none_or(|w| w.read(cx).offers(id, path)) }
/// The line holding `offset`, and where in it (bytes).
pub fn line_at(text: &gpui_component::input::Rope, offset: usize) -> (String, usize) {
    use gpui_component::input::RopeExt;
    let o = offset.min(text.len()); let row = text.offset_to_point(o).row; let a = text.line_start_offset(row);
    let line = text.slice_line(row).to_string(); let line = line.trim_end_matches(['\n', '\r']).to_string();
    let mut at = (o - a).min(line.len()); while !line.is_char_boundary(at) { at -= 1; }
    (line, at)
}
