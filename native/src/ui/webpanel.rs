//! The web panel: bookmarks on the left (kept per folder or for every project, like database connections), pages on the
//! right in macOS's own WebKit (a native WKWebView placed over the page area). Open in Chrome, in the default browser,
//! or copy the link. In a remote project pages load through the other Mac (a proxy over Tern's link), so its
//! localhost and its network are what you see. (0.18.1) WebKit keeps a proxy on the data store its pages share (cookies,
//! sign-ins), so each way has a store of its own (`store_of`): this device's never has a proxy. Claude can open pages,
//! read them, see console errors and take a screenshot (core::db::mcp, web_* tools).
#[allow(unused_imports)] use crate::ui::parts::{OVER, VIEW};
use crate::core::db::store::Bookmark;
use crate::theme::{Theme, MONO};
use crate::ui::findbar::Go;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Pages kept alive (each is its own WebKit process); older tabs load again when shown.
const LIVE: usize = 5;

#[derive(Default)]
pub struct WebState {
    pub tabs: Vec<WebTab>,
    pub active: Option<String>,
    /// the live pages, by tab (shared with the page area's paint, which places them)
    pub views: Rc<RefCell<HashMap<String, wry::WebView>>>,
    /// tab id → the way its page was made with: the machine it loads through (None: this device)
    pub made: HashMap<String, Option<String>>,
    pub search: Option<Entity<InputState>>,
    pub urlbox: Option<Entity<InputState>>,
    pub urlbox_for: Option<String>,
    pub hide_tabs: bool,
    pub dlg: Option<BmDlg>,
    /// "desktop", "tablet", "phone"
    pub width: &'static str,
    /// console errors and warnings per tab (from the page)
    pub console: HashMap<String, Vec<String>>,
    /// the list of the shown page's errors is open (a tap on the errors chip)
    pub show_errs: bool,
    /// the page shown last frame (so hiding is only done when it changes)
    pub shown: Option<String>,
    pub renaming: Option<(String, Entity<InputState>)>,
    pub order: Vec<String>,
    /// the address bar shows the page's address again (a new page, another tab), even if the box had the focus
    pub url_force: bool,
    /// a site whose certificate is not trusted: asked whether to visit it anyway
    pub cert: Option<String>,
    /// a page wants to open another app: asked first
    pub app: Option<AppAsk>,
    /// Find in the page (⌘F): the box, and how many matches
    pub find: Option<Entity<InputState>>,
    pub find_count: Option<usize>,
    /// (0.12.0) the page each window shows (the main window and windows of their own): a page is visible while one shows it
    pub shown_by: HashMap<u64, Option<String>>,
}
pub struct WebTab { pub id: String, pub project: String, pub title: String, pub url: String, /** chosen by hand for this page: this device, whatever the project's network is */ pub here: bool,
    pub loading: bool, /** reload when a file of the project is saved */ pub on_save: bool, /** why its page did not load */ pub failed: Option<String>, /** (it did not) another app's address it leads to, and that app */ pub app: Option<(String, String)> }
impl WebTab { fn new(project: String, title: String, url: String) -> WebTab { let loading = !url.is_empty(); WebTab { id: format!("wt{}", crate::core::store::uid()), project, title, url, here: false, loading, on_save: false, failed: None, app: None } } }
/// A page wants to open another app: asked first.
pub struct AppAsk { pub url: String, pub site: String, pub app: String }
/// What is in a page's place while there is no page: the words, a line below them, and what the person can do.
#[derive(Debug, PartialEq)]
pub struct NoPage { pub title: String, pub note: String, pub again: bool, pub here: bool, /** another app's address, and the app */ pub app: Option<(String, String)> }
pub struct BmDlg { pub editing: Option<String>, pub name: Entity<InputState>, pub url: Entity<InputState>, pub global: bool }

/// The browser commands of the menu bar.
#[derive(Clone, PartialEq, Debug)]
pub enum WebCmd { NewTab, OpenLocation, Reload, Back, Forward, Bookmark }
gpui_kit::actions!(web, [NewTab, OpenLocation, ReloadPage, Back, Forward, AddBookmark]);
/// The browser keys. Bound before Tern's shortcuts, so the editor's and the tree's own ⌘D / ⌘L / ⌘R
/// (Duplicate, Go to Line, Replace) still win there; elsewhere they act in the web view only.
pub fn bind_keys(cx: &mut gpui_kit::App) {
    use gpui_kit::KeyBinding;
    let k = KEYS;
    cx.bind_keys([KeyBinding::new(k[0], NewTab, None), KeyBinding::new(k[1], OpenLocation, None), KeyBinding::new(k[2], ReloadPage, None),
        KeyBinding::new(k[3], Back, None), KeyBinding::new(k[4], Forward, None), KeyBinding::new(k[5], AddBookmark, None)]);
}
/// The browser keys, in the order of WebCmd: new tab, address bar, reload, back, forward, bookmark.
pub const KEYS: [&str; 6] = ["cmd-t", "cmd-l", "cmd-r", "cmd-[", "cmd-]", "cmd-d"];

/// "localhost:3000" → "http://localhost:3000"; "example.com" → "https://example.com"; words → a web search (as
/// every browser's address bar does).
pub fn normalize(u: &str) -> String {
    let t = u.trim();
    if t.is_empty() || t.contains("://") || t.starts_with("about:") { return t.to_string() }
    let host = t.split(['/', '?', '#']).next().unwrap_or("");
    let looks_like_address = !t.contains(' ') && (host.contains('.') || host.contains(':') || host.eq_ignore_ascii_case("localhost"));
    if !looks_like_address { return format!("https://www.google.com/search?q={}", t.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect::<String>()) }
    let local = t.starts_with("localhost") || t.starts_with("127.") || t.starts_with("0.0.0.0") || t.starts_with("[::1]") || t.split(':').next().is_some_and(|h| h.split('.').count() == 4 && h.split('.').all(|x| x.parse::<u8>().is_ok()));
    if local { format!("http://{t}") } else { format!("https://{t}") }
}
/// Through the other Mac: its localhost under the stand-in name WebKit sends to a proxy.
pub fn via_url(u: &str) -> String {
    let Some((scheme, user, host, rest)) = parts(u).filter(|p| ["http", "https", "ws", "wss"].contains(&p.0.to_ascii_lowercase().as_str())) else { return u.to_string() };
    if !crate::core::opener::is_loopback(u) { return u.to_string() }
    // (x.localhost keeps its x: a dev server tells its sites apart by it)
    let sub = host.to_ascii_lowercase().strip_suffix("localhost").unwrap_or("").to_string();
    format!("{scheme}://{user}{sub}{}{rest}", crate::core::remote::socks::LOCAL_ALIAS)
}
/// An address in its parts: scheme, `user:password@`, host, and the rest from the port on.
fn parts(u: &str) -> Option<(&str, &str, &str, &str)> {
    let (scheme, after) = u.split_once("://")?; let auth = after.split(['/', '?', '#']).next().unwrap_or("");
    let user = auth.rfind('@').map_or(0, |i| i + 1); let hp = &auth[user..];
    let host = if hp.starts_with('[') { hp.find(']').map_or(hp.len(), |i| i + 1) } else { hp.find(':').unwrap_or(hp.len()) };
    Some((scheme, &after[..user], &hp[..host], &after[user + host..]))
}
/// What the address bar shows: localhost again.
pub fn shown_url(u: &str) -> String { match parts(u) { Some((s, user, h, rest)) if crate::core::remote::socks::is_alias(h) => format!("{s}://{user}{}{rest}", crate::core::remote::socks::unaliased(h)), _ => u.to_string() } }
/// (0.10.0) The address a tab loads: through a remote project's machine its localhost is that machine's (the stand-in
/// name); a local project whose pages go through a machine keeps this computer's localhost (its dev server here; WebKit
/// loads loopback directly) and only other hosts go through the machine (whose own localhost is localhost.tern).
pub fn load_url(u: &str, through: bool, remote_project: bool) -> String { if through && remote_project { via_url(u) } else { u.to_string() } }
/// (0.10.0) What the address bar shows for a page: in a local project localhost.tern stays as typed (the machine's).
pub fn bar_url(u: &str, remote_project: bool) -> String { if remote_project { shown_url(u) } else { u.to_string() } }
fn host_of(u: &str) -> String { u.split("://").nth(1).unwrap_or(u).split('/').next().unwrap_or("").to_string() }

/// What the page tells Tern: its console errors and warnings.
const HOOK: &str = r#"(function(){ if (window.__tern) return; window.__tern = 1;
  const send = (k, a) => { try { window.ipc.postMessage(JSON.stringify({k, m: Array.from(a).map(x => { try { return typeof x === 'string' ? x : JSON.stringify(x) } catch(e) { return String(x) } }).join(' ').slice(0, 2000)})) } catch(e) {} };
  const e = console.error, w = console.warn; console.error = function(){ send('error', arguments); e.apply(console, arguments) }; console.warn = function(){ send('warn', arguments); w.apply(console, arguments) };
  window.addEventListener('error', ev => send('error', [ev.message + ' (' + (ev.filename||'') + ':' + (ev.lineno||0) + ')']));
  window.addEventListener('mousedown', () => { try { window.ipc.postMessage(JSON.stringify({k: 'focus', m: ''})) } catch(e) {} }, true);
  window.addEventListener('unhandledrejection', ev => send('error', ['Unhandled promise rejection: ' + (ev.reason && (ev.reason.stack || ev.reason.message) || ev.reason)]));
  // window.open: a Tern tab (the address made absolute, query and hash kept). With no address yet, a stand-in window
  // whose location, once set, opens the tab ("const w = window.open(); w.location.href = …").
  const tab = u => { try { const a = new URL(String(u), location.href).href; if (!/^(https?|about|blob|data|file|javascript):/i.test(a)) { location.href = a; return } if (a && a !== 'about:blank') window.ipc.postMessage(JSON.stringify({k: 'open', m: a})) } catch(e) {} };
  window.open = function(u) {
    let opened = false; const go = v => { if (!opened && v && String(v) !== 'about:blank') { opened = true; tab(v) } };
    const loc = { assign: go, replace: go, reload() {}, toString() { return String(u || 'about:blank') } };
    Object.defineProperty(loc, 'href', { get() { return String(u || 'about:blank') }, set: go });
    const w = { closed: false, opener: window, close() { this.closed = true }, focus() {}, blur() {}, postMessage() {}, document: { write() {}, writeln() {}, open() {}, close() {} } };
    Object.defineProperty(w, 'location', { get() { return loc }, set: go });
    go(u);
    return w;
  };
  // single-page apps change the address without loading a page: the address bar follows them too
  const nav = () => { try { window.ipc.postMessage(JSON.stringify({k: 'nav', m: location.href})) } catch(e) {} };
  for (const f of ['pushState', 'replaceState']) { const o = history[f]; history[f] = function() { const r = o.apply(this, arguments); nav(); return r } }
  window.addEventListener('popstate', nav); window.addEventListener('hashchange', nav);
  // files dropped where the page does not take them open in Tern (a page that does, a file field and an editable text
  // get them as in any browser); while they are over such a place it is marked
  const files = e => e.dataTransfer && Array.from(e.dataTransfer.types || []).includes('Files');
  const own = e => (e.composedPath ? e.composedPath() : [e.target]).some(n => n && (n.isContentEditable || n.tagName === 'TEXTAREA' || (n.tagName === 'INPUT' && n.type === 'file')));
  let mark = null, off = 0; const clear = () => { clearTimeout(off); if (mark) { mark.remove(); mark = null } };
  window.addEventListener('dragover', e => { if (!files(e)) return; if (e.defaultPrevented || own(e)) return clear(); e.preventDefault(); e.dataTransfer.dropEffect = 'copy';
    if (!mark) { mark = document.createElement('div'); mark.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:none;box-sizing:border-box;border:2px solid #7aa2ff;background:rgba(122,162,255,.10)'; document.documentElement.appendChild(mark) }
    clearTimeout(off); off = setTimeout(clear, 400) });
  window.addEventListener('drop', e => { clear(); if (!files(e) || e.defaultPrevented || own(e)) return; e.preventDefault(); try { window.ipc.postMessage(JSON.stringify({k: 'drop', m: ''})) } catch(x) {} });
})();"#;

/// The rows of the saved pages.
enum PageRow { Go(String), Empty, Section(&'static str), Page(usize, Bookmark, bool) }

impl Workspace {
    /// (0.10.0) Whether a tab belongs to a project on another machine.
    fn tab_remote(&self, tab_project: &str) -> bool { self.saved.projects.iter().find(|p| p.id == tab_project).is_some_and(|p| crate::core::remote::is_remote(&p.root)) }
    fn web_mac(&self) -> Option<String> { self.project().and_then(|p| crate::core::remote::split(&p.root).map(|x| x.0.to_string())) }
    /// The machine a project's pages load through: a remote project's, or (0.9.6) the one a local project's network goes
    /// through; None: this device.
    fn web_via_of(&self, pid: &str) -> Option<String> { let p = self.saved.projects.iter().find(|p| p.id == pid)?; crate::core::remote::split(&p.root).map(|x| x.0.to_string()).or_else(|| crate::core::netvia::web_machine(&p.root)) }
    fn web_via(&self) -> Option<String> { self.web_via_of(self.saved.active_id.as_deref()?) }
    /// (0.18.1) The way a page goes now: its project's, asked each time and never kept with the tab (it stayed on the
    /// old one when the project's network changed), unless this device was chosen for it by hand.
    pub fn web_route(&self, t: &WebTab) -> Option<String> { if t.here { None } else { self.web_via_of(&t.project) } }
    /// The machine a page cannot do without: none for this device's own address (`localhost`) in a project of this device,
    /// which never goes through one. The page keeps its way (its store and proxy), so what it goes to next does.
    fn web_needs(&self, t: &WebTab) -> Option<String> { self.web_route(t).filter(|_| self.tab_remote(&t.project) || !crate::core::opener::is_loopback(&t.url)) }
    fn web_needs_id(&self, id: &str) -> Option<String> { self.web.tabs.iter().find(|t| t.id == id).and_then(|t| self.web_needs(t)) }
    fn web_on(&self, m: &str) -> bool { self.remote.states.get(m).is_some_and(|s| s.online()) }
    /// Why nothing loads through a machine now: it did not let this device in (its own words), or it is offline.
    fn web_away(&self, m: &str) -> (String, &'static str) {
        let name = self.machine_label(m);
        match self.remote.states.get(m) { Some(crate::core::remote::client::LinkState::Denied(why)) => (format!("{name}: {why}"), "This page loads through it."), _ => (format!("{name} is offline. This page loads through it."), "") }
    }
    fn web_route_id(&self, id: &str) -> Option<String> { self.web.tabs.iter().find(|t| t.id == id).and_then(|t| self.web_route(t)) }
    /// A project's network changed: pages made for another way go at once, also those not shown now (the one shown is made
    /// again when it is drawn, the others when they are shown).
    pub fn web_follow(&mut self) {
        let old: Vec<String> = self.web.made.iter().filter(|(id, m)| self.web_route_id(id) != **m).map(|x| x.0.clone()).collect();
        for id in old { self.web_unmake(&id); if let Some(t) = self.web.tabs.iter_mut().find(|t| t.id == id) { t.failed = None; t.app = None; t.loading = true; } }
    }
    fn web_unmake(&mut self, id: &str) { self.web.views.borrow_mut().remove(id); self.web.made.remove(id); }
    fn web_live(&self, id: &str) -> bool { self.web.made.get(id).is_some_and(|m| *m == self.web_route_id(id)) }
    /// (0.18.1) What is in the page's place while there is none: its machine is offline, or it did not load. Never a
    /// blank page, and never another network without a word. A page that is loaded stays while its machine is away.
    pub fn web_no_page(&self, id: &str) -> Option<NoPage> {
        let t = self.web.tabs.iter().find(|t| t.id == id).filter(|t| !t.url.is_empty())?;
        let m = self.web_needs(t);
        if let Some(m) = &m {
            let name = self.machine_label(m);
            if !separate_stores() { return Some(NoPage { title: format!("Pages through {name} need macOS 14 or later."), note: String::new(), again: false, here: true, app: None }) }
            if !self.web_on(m) && (t.failed.is_some() || !self.web_live(id)) {
                let denied = matches!(self.remote.states.get(m), Some(crate::core::remote::client::LinkState::Denied(_)));
                return Some(if denied || self.remote.off.contains(m) { let (title, note) = self.web_away(m); NoPage { title, note: note.into(), again: true, here: true, app: None } }
                    else { NoPage { title: format!("Connecting to {name}…"), note: "This page loads through it.".into(), again: false, here: true, app: None } })
            }
        }
        t.failed.as_ref().map(|e| match &t.app {
            Some(x) => NoPage { title: format!("This address opens in {}", x.1), note: String::new(), again: false, here: false, app: Some(x.clone()) },
            None => NoPage { title: "This page did not load".into(), note: e.clone(), again: true, here: m.is_some(), app: None } })
    }
    /// The person's Try Again and Reload: its machine is connected too when it is away.
    pub fn web_retry(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(m) = self.web_needs_id(id).filter(|m| !self.web_on(m)) { self.machine_connect(&m, cx); }
        self.web_again(id, cx);
    }
    /// The page is loaded again (made if there is none). It connects no machine: what is not the person's (a file saved,
    /// Claude) never brings one back that they disconnected.
    fn web_again(&mut self, id: &str, cx: &mut Context<Self>) {
        let m = self.web_route_id(id);
        let failed = self.web.tabs.iter_mut().find(|t| t.id == id).is_some_and(|t| { t.loading = !t.url.is_empty(); t.app = None; t.failed.take().is_some() });
        // a page that did not load has nothing to reload: its address again (Back still knows the pages before it)
        let to = self.web.tabs.iter().find(|t| t.id == id).map(|t| load_url(&t.url, m.is_some(), self.tab_remote(&t.project))).unwrap_or_default();
        if !self.web_live(id) { self.web_unmake(id); } else if let Some(v) = self.web.views.borrow().get(id) { let _ = if failed { v.load_url(&to) } else { v.reload() }; }
        self.redraw(VIEW, cx);
    }
    /// A machine is connected again: the pages that failed through it load.
    pub fn web_back_online(&mut self, m: &str, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.web.tabs.iter().filter(|t| t.failed.is_some() && self.web_route(t).as_deref() == Some(m)).map(|t| t.id.clone()).collect();
        for id in ids { self.web_again(&id, cx); }
    }
    /// Load on This Device, and the page bar's "Through <machine>" / "This device": this page only, by hand.
    pub fn web_set_here(&mut self, id: &str, here: bool, cx: &mut Context<Self>) {
        if let Some(t) = self.web.tabs.iter_mut().find(|t| t.id == id) { t.here = here; t.failed = None; t.app = None; t.loading = !t.url.is_empty(); }
        self.web_follow(); self.redraw(VIEW, cx);
    }
    /// The bookmarks of the active project: its folder's, then every project's (for a remote project kept on the other
    /// Mac, plus this Mac's every-project ones).
    pub fn web_bookmarks(&self) -> Vec<(Bookmark, bool)> {
        let Some(p) = self.project() else { return self.db.store.bookmarks("") };
        match crate::core::remote::split(&p.root) {
            Some((mac, path)) => { let mut v = self.db.remote_store.get(mac).map(|s| s.bookmarks(path)).unwrap_or_default(); for b in &self.db.store.bookmarks { if !v.iter().any(|x| x.0.id == b.id) { v.push((b.clone(), true)); } } v }
            None => self.db.store.bookmarks(&p.root),
        }
    }
    /// The active project's pages this window shows ((0.12.0) not those in another window; a window holding one page
    /// shows that page).
    pub fn web_visible(&self) -> Vec<&WebTab> {
        let p = self.saved.active_id.clone().unwrap_or_default();
        if let Some(pc) = self.wins.cur_piece().filter(|pc| pc.kind == "web") { return self.web.tabs.iter().filter(|t| t.id == pc.id).collect() }
        self.web.tabs.iter().filter(|t| t.project == p && !self.wins.elsewhere("web", &t.id)).collect()
    }
    pub fn web_shown(&self) -> Option<String> { let v = self.web_visible(); self.web.active.clone().filter(|a| v.iter().any(|t| &t.id == a)).or_else(|| v.last().map(|t| t.id.clone())) }
    pub fn web_mid_empty(&self) -> bool { self.web.hide_tabs || self.web_visible().is_empty() }
    /// Open a page in a tab (the tab of that address if it is open already).
    pub fn web_open(&mut self, url: &str, cx: &mut Context<Self>) -> String {
        let id = self.web_tab_in(&self.saved.active_id.clone().unwrap_or_default(), url);
        self.web_show(id, cx)
    }
    fn web_show(&mut self, id: String, cx: &mut Context<Self>) -> String {
        self.center = crate::ui::shell::Center::Web; self.web.hide_tabs = false; self.web.active = Some(id.clone());
        cx.notify();
        id
    }
    /// A project's tab with this address: the one open already, or a new one.
    fn web_tab_in(&mut self, pid: &str, url: &str) -> String { self.web_tab_way(pid, url, None) }
    /// The same for a page that goes this way (`here`: this device, whatever the project's network): a tab that goes the
    /// other way is another page. An open tab is only shown: it is not loaded again (what is typed in it stays).
    fn web_tab_way(&mut self, pid: &str, url: &str, here: Option<bool>) -> String {
        let url = normalize(url);
        let one_way = self.web_via_of(pid).is_none();
        if let Some(t) = self.web.tabs.iter().find(|t| t.project == pid && t.url == url && (one_way || here.is_none_or(|h| t.here == h))) { return t.id.clone() }
        let mut t = WebTab::new(pid.to_string(), host_of(&url), url); t.here = here.unwrap_or(false); let id = t.id.clone();
        self.web.tabs.push(t); id
    }
    /// A page asked for a new tab (a link with target=_blank, window.open): opened beside it, loaded the same way (on this
    /// device when that was chosen for it by hand), the address bar showing it as it is.
    fn web_open_from(&mut self, from: &str, url: &str, cx: &mut Context<Self>) {
        let Some((here, project)) = self.web.tabs.iter().find(|t| t.id == from).map(|t| (t.here, t.project.clone())) else { return };
        let url = bar_url(url, self.tab_remote(&project));
        if url.is_empty() || url == "about:blank" { return }
        // (a page of a project not shown now: its tab waits there)
        let id = self.web_tab_way(&project, &url, Some(here));
        if self.saved.active_id.as_deref() == Some(project.as_str()) { self.web_show(id, cx); }
        self.web.url_force = true;
    }
    /// A click on Tern itself: the keyboard comes back from the page (a native page keeps it after you click in it, so
    /// the address bar and every other box of Tern would otherwise not get your typing).
    pub fn web_take_keyboard(&self) {
        use wry::WebViewExtMacOS;
        // (0.12.0) in every window that holds a page (pages can be in windows of their own)
        let views = self.web.views.borrow();
        let mut done: Vec<*const objc2_app_kit::NSWindow> = vec![];
        for v in views.values() {
            let wk = v.webview();
            let (Some(win), Some(host)) = (wk.window(), unsafe { wk.superview() }) else { continue };
            let wp = objc2::rc::Retained::as_ptr(&win); if done.contains(&wp) { continue } done.push(wp);
            let same = win.firstResponder().is_some_and(|fr| objc2::rc::Retained::as_ptr(&fr) as *const objc2::runtime::AnyObject == objc2::rc::Retained::as_ptr(&host) as *const objc2::runtime::AnyObject);
            if !same { win.makeFirstResponder(Some(&host)); }
        }
    }
    /// (0.12.0) A window of its own closes: its pages go back into the main window, hidden (a page is always in a window).
    pub fn web_rehome(&mut self, win: u64, ns: usize) {
        self.web.shown_by.remove(&win);
        if cfg!(test) || ns == 0 || self.wins.main.ns == 0 { return }
        use wry::WebViewExtMacOS;
        for v in self.web.views.borrow().values() {
            if v.webview().window().is_some_and(|w| objc2::rc::Retained::as_ptr(&w) as usize == ns) { let _ = v.set_visible(false); let _ = v.reparent(self.wins.main.ns as *mut objc2_app_kit::NSWindow); }
        }
    }
    /// A port of a Docker container: this Mac's localhost, or (the other Mac's) through it.
    pub fn web_open_for_place(&mut self, place: &str, url: &str, _window: &mut Window, cx: &mut Context<Self>) {
        let id = self.web_tab_way(&self.saved.active_id.clone().unwrap_or_default(), url, Some(place != "mac"));
        self.web_show(id, cx);
        if place != "here" && place != "mac" { self.flash("A server's port opens if the server publishes it to your network", cx); }
    }
    /// A new empty tab (⌘T, the + after the tabs): the address bar takes the keyboard; words search the web.
    pub fn web_new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.saved.active_id.clone().unwrap_or_default();
        self.center = crate::ui::shell::Center::Web; self.web.hide_tabs = false;
        let t = WebTab::new(project, "New Tab".into(), String::new()); let id = t.id.clone();
        self.web.tabs.push(t);
        self.web.active = Some(id); self.web.url_force = true;
        self.web_focus_address(window, cx);
        cx.notify();
    }
    /// Undo / Redo from the Edit menu when no text box of Tern has the keyboard: to the web page (its text fields).
    pub fn web_page_edit(&self, redo: bool) {
        use objc2::{msg_send, sel, class};
        use wry::WebViewExtMacOS;
        let Some(id) = self.web_shown() else { return };
        let views = self.web.views.borrow();
        let Some(v) = views.get(&id) else { return };
        let wk = v.webview();
        let Some(win) = wk.window() else { return };
        let Some(fr) = win.firstResponder() else { return };
        unsafe {
            // only when the keyboard is in this page (never back to Tern's own menu handling)
            let fr_obj: *const objc2::runtime::AnyObject = objc2::rc::Retained::as_ptr(&fr) as *const _;
            let is_view: bool = msg_send![fr_obj, isKindOfClass: class!(NSView)];
            if !is_view { return }
            let wk_obj: *const objc2::runtime::AnyObject = objc2::rc::Retained::as_ptr(&wk) as *const _;
            let inside: bool = msg_send![fr_obj, isDescendantOf: wk_obj];
            if !inside { return }
            let s = if redo { sel!(redo:) } else { sel!(undo:) };
            let _: bool = msg_send![fr_obj, tryToPerform: s, with: std::ptr::null::<objc2::runtime::AnyObject>()];
        }
    }
    /// The star / ⌘D: save the page in the list, or edit it when it is saved already (never twice).
    pub fn web_bookmark_tab(&mut self, tab: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(u) = self.web.tabs.iter().find(|t| t.id == tab).map(|t| t.url.clone()).filter(|u| !u.is_empty()) else { return };
        let saved = self.web_bookmarks().into_iter().find(|(b, _)| normalize(&b.url) == u).map(|(b, _)| b.id);
        self.web_open_dialog(saved, Some(u), window, cx);
    }
    /// ⌘L: the address bar, its text selected.
    pub fn web_focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.web.urlbox.is_none() { self.web.urlbox = Some(cx.new(|cx| InputState::new(window, cx).placeholder("Search or enter website name"))); }
        let ub = self.web.urlbox.clone().unwrap();
        self.web_take_keyboard();
        ub.update(cx, |s, cx| { s.focus(window, cx); let n = s.value().len(); s.set_selected_range(0..n, cx); });
    }
    /// ⌘F: find in the page (Enter: next, ⇧Enter: previous, Escape: close).
    pub fn web_open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.web.find.is_none() { self.web.find = Some(cx.new(|cx| InputState::new(window, cx).placeholder("Find in page"))); }
        let f = self.web.find.clone().unwrap();
        self.web_take_keyboard();
        f.update(cx, |s, cx| { s.focus(window, cx); let n = s.value().len(); s.set_selected_range(0..n, cx); });
        self.redraw(VIEW, cx);
    }
    fn web_close_find(&mut self, cx: &mut Context<Self>) { self.web.find = None; self.web.find_count = None; self.redraw(VIEW, cx); }
    fn web_find(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(id) = self.web_shown() else { return };
        let q = self.web.find.as_ref().map(|f| f.read(cx).value().to_string()).unwrap_or_default();
        if q.is_empty() { self.web.find_count = None; self.redraw(VIEW, cx); return }
        let qj = serde_json::to_string(&q).unwrap_or_default();
        let js = format!("(function(q){{ const n = ((document.body && document.body.innerText) || '').toLowerCase().split(q.toLowerCase()).length - 1; window.find(q, false, {back}, true); return n; }})({qj})");
        if let Some(v) = self.web.views.borrow().get(&id) { let _ = v.evaluate_script_with_callback(&js, |s| crate::core::remote::emit_db("web\u{1}found".into(), Ok(json!(s.trim().parse::<usize>().unwrap_or(0))))); }
    }
    /// Browser keys while the web view is shown (⌘T, ⌘L, ⌘F, ⌘R, ⌘D, ⌘[, ⌘], Escape for the find bar).
    pub fn web_key(&mut self, e: &gpui_kit::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // "Open in <app>?" is answered with Cancel by Enter, as its button says
        if self.web.app.is_some() && e.keystroke.key == "enter" { self.web.app = None; self.redraw(OVER, cx); return true }
        if self.center != crate::ui::shell::Center::Web || self.overlay.is_some() { return false }
        let m = &e.keystroke.modifiers; let k = e.keystroke.key.as_str();
        let _ = window;
        if k == "escape" && self.web.find.is_some() && !m.platform { self.web_close_find(cx); return true }
        false
    }
    /// The browser commands of the menu bar (File, View, History, Bookmarks) and their keys; in the web view only.
    pub fn web_menu(&mut self, what: &WebCmd, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.web_shown();
        let in_web = self.center == crate::ui::shell::Center::Web;
        match what {
            WebCmd::NewTab => self.web_new_tab(window, cx),
            _ if !in_web => return,
            WebCmd::OpenLocation => self.web_focus_address(window, cx),
            WebCmd::Reload => { let Some(id) = id else { return }; self.web_retry(&id, cx); }
            WebCmd::Back => { let Some(id) = id else { return }; self.web_back(&id); }
            WebCmd::Forward => { let Some(id) = id else { return }; self.web_run(&id, "history.forward()"); }
            WebCmd::Bookmark => { let Some(id) = id else { return }; self.web_bookmark_tab(&id, window, cx); }
        }
        self.redraw(VIEW, cx);
    }
    pub fn web_close(&mut self, id: &str, cx: &mut Context<Self>) {
        self.web_unmake(id); self.web.console.remove(id);
        self.web.tabs.retain(|t| t.id != id);
        if self.web.active.as_deref() == Some(id) { self.web.active = self.web_visible().last().map(|t| t.id.clone()); }
        cx.notify();
    }
    /// A site whose certificate WebKit refused since the last frame: asked about (the main window).
    pub fn web_refused(&mut self) { if let Some(h) = crate::core::webtrust::take_refused().into_iter().last() { if !crate::core::webtrust::allowed(&h) { self.web.cert = Some(h); } } }
    /// Hide every page that is not the one to show now (another view, a hidden tab, or something drawn over it), and
    /// unload pages beyond the few kept alive. For the window drawing now, once its popups are drawn: (0.17.0) `over`
    /// is what this frame really draws over it (`layers`), never a list of flags (one left set hid every page for good).
    pub fn web_sync(&mut self, win: u64, over: bool, cx: &mut Context<Self>) {
        let was = self.web.shown.clone();
        self.web_sync_for(win, over);
        // the page's place says whether it is hidden: drawn again
        if self.web.shown != was { cx.spawn(async move |w, cx| { let _ = w.update(cx, |w, cx| w.redraw(VIEW, cx)); }).detach(); }
    }
    fn web_sync_for(&mut self, win: u64, over: bool) {
        // (0.13.0) a project window shows its pages as the main window does
        let full = self.wins.is_whole(win);
        let mine = full || self.wins.cur_piece().is_some_and(|p| p.kind == "web" || (p.kind == "view" && p.id == "web"));
        let show = (mine && self.center == crate::ui::shell::Center::Web && (!full || !self.web.hide_tabs) && !over).then(|| self.web_shown()).flatten().filter(|id| self.web_no_page(id).is_none());
        let before: HashSet<String> = self.web.shown_by.values().flatten().cloned().collect();
        self.web.shown_by.retain(|w, _| *w == crate::ui::wins::MAIN || self.wins.get(*w).is_some());
        self.web.shown_by.insert(win, show.clone());
        let all: HashSet<String> = self.web.shown_by.values().flatten().cloned().collect();
        if show != self.web.shown {
            // a page going out of sight gives the keyboard back first (a hidden page would keep your typing)
            if self.web.shown.is_some() { self.web_take_keyboard(); }
            self.web.shown = show.clone();
        }
        if all != before { for (id, v) in self.web.views.borrow().iter() { let _ = v.set_visible(all.contains(id)); } }
        // the active one first, then by when they were shown
        if let Some(s) = &show { self.web.order.retain(|x| x != s); self.web.order.insert(0, s.clone()); }
        for s in &all { if !self.web.order.contains(s) { self.web.order.insert(0, s.clone()); } }
        if self.web.views.borrow().len() > LIVE { let keep: HashSet<String> = self.web.order.iter().take(LIVE.max(all.len())).cloned().chain(all.iter().cloned()).collect(); self.web.views.borrow_mut().retain(|id, _| keep.contains(id)); self.web.made.retain(|id, _| keep.contains(id)); }
    }
    /// The page of a tab, made when first shown, in the data store of its way (through a machine: with Tern's proxy).
    fn web_ensure(&mut self, id: &str, window: &mut Window) -> Result<(), String> {
        let Some(t) = self.web.tabs.iter().find(|t| t.id == id) else { return Ok(()) };
        // a new tab: no page until an address is typed
        if t.url.is_empty() { self.web_unmake(id); return Ok(()) }
        let through = self.web_route(t);
        // UI tests: a test window cannot hold a native page
        if cfg!(test) { self.web.made.insert(id.to_string(), through); return Ok(()) }
        if self.web.views.borrow().contains_key(id) && self.web.made.get(id) == Some(&through) { return Ok(()) }
        // (before macOS 14 a page cannot have a network of its own: only this device's own address gets here with a machine
        // chosen, and `way` keeps the page there)
        let held = through.clone().filter(|_| separate_stores());
        let port = match &held { Some(m) => Some(crate::core::remote::socks::port_for(m, self.web_needs_id(id).is_some())?), None => None };
        let way = crate::core::webtrust::Way { remote: through.is_some() && self.tab_remote(&t.project), only_here: held.is_none() && through.is_some() };
        self.web.views.borrow_mut().remove(id);
        let (tid, tid2) = (id.to_string(), id.to_string());
        let load = load_url(&t.url, through.is_some(), self.tab_remote(&t.project));
        let mut b = wry::WebViewBuilder::new().with_devtools(true).with_user_agent(&user_agent()).with_initialization_script(HOOK)
            .with_bounds(wry::Rect { position: wry::dpi::LogicalPosition::new(0.0, 0.0).into(), size: wry::dpi::LogicalSize::new(10.0, 10.0).into() })
            .with_document_title_changed_handler(move |title| crate::core::remote::emit_db(format!("web\u{1}title\u{1}{tid}"), Ok(json!(title))))
            .with_on_page_load_handler(move |ev, url| crate::core::remote::emit_db(format!("web\u{1}load\u{1}{tid2}"), Ok(json!({"url": url, "done": matches!(ev, wry::PageLoadEvent::Finished)}))))
            .with_ipc_handler({ let t3 = id.to_string(); move |req: wry::http::Request<String>| crate::core::remote::emit_db(format!("web\u{1}console\u{1}{t3}"), Ok(serde_json::from_str(req.body()).unwrap_or(Value::Null))) })
            // (the page never learns a file's path: Tern keeps it, for when the page does not take the file)
            .with_drag_drop_handler({ let t5 = id.to_string(); move |e| { if let wry::DragDropEvent::Drop { paths, .. } = e { crate::ui::drops::on_page(&t5, paths.iter().map(|p| p.to_string_lossy().to_string()).collect()); } false } })
            // a link that opens a new window opens a new tab here
            .with_new_window_req_handler({ let t4 = id.to_string(); move |url, _| { crate::core::remote::emit_db(format!("web\u{1}newtab\u{1}{t4}"), Ok(json!(url))); wry::NewWindowResponse::Deny } });
        if let (Some(m), Some(p)) = (&held, port) {
            use wry::WebViewBuilderExtDarwin;
            // WebKit loads plain http through an HTTP proxy (not through SOCKS)
            b = b.with_data_store_identifier(store_of(m)).with_proxy_config(wry::ProxyConfig::Http(wry::ProxyEndpoint { host: "127.0.0.1".into(), port: p.to_string() }));
        }
        let v = b.build_as_child(window).map_err(|e| e.to_string())?;
        // nothing is loaded before its way is sure: never quietly another network than the one said
        if proxies_of(&v) != held.is_some() as usize { return Err("Its network could not be set".into()) }
        crate::core::webtrust::watch_page_keys();
        let _ = v.set_visible(false);
        // certificates: your own machines load with a self-signed one; other sites with a bad one are asked about
        { use wry::WebViewExtMacOS; let wk = v.webview(); if let Some(d) = unsafe { wk.navigationDelegate() } {
            crate::core::webtrust::install(unsafe { &*(objc2::rc::Retained::as_ptr(&d) as *const objc2::runtime::AnyObject) });
            // WebKit looks at which delegate methods exist when the delegate is set: set it again so it sees the new one
            unsafe { wk.setNavigationDelegate(Some(&d)); }
        }
            let at = |v: &wry::WebView| objc2::rc::Retained::as_ptr(&v.webview()) as usize;
            crate::core::webtrust::set_way(at(&v), way, &self.web.views.borrow().values().map(at).collect::<Vec<_>>()); }
        v.load_url(&load).map_err(|e| e.to_string())?;
        self.web.views.borrow_mut().insert(id.to_string(), v);
        // a new page does not take the keyboard by itself (it gets it when you click in it)
        self.web_take_keyboard();
        self.web.made.insert(id.to_string(), through);
        self.web.shown = None; let w = self.wins.cur_id(); self.web.shown_by.remove(&w);
        Ok(())
    }
    pub fn on_web(&mut self, parts: &[&str], r: Result<Value, String>, cx: &mut Context<Self>) {
        let v = r.unwrap_or(Value::Null);
        match parts {
            ["title", id] => { if let Some(t) = self.web.tabs.iter_mut().find(|t| t.id == *id) { if let Some(s) = v.as_str().filter(|s| !s.trim().is_empty()) { t.title = s.chars().take(80).collect(); } } }
            ["load", id] => { let mut moved = false;
                let remote = self.web.tabs.iter().find(|t| t.id == *id).is_some_and(|t| self.tab_remote(&t.project));
                if let Some(t) = self.web.tabs.iter_mut().find(|t| t.id == *id) { if let Some(u) = v["url"].as_str() { let u = bar_url(u, remote); moved = u != t.url; t.url = u; } t.failed = None; t.app = None; t.loading = !v["done"].as_bool().unwrap_or(false); }
                if v["done"] == true { use wry::WebViewExtMacOS; if let Some(x) = self.web.views.borrow().get(*id) { crate::core::webtrust::arrived(objc2::rc::Retained::as_ptr(&x.webview()) as usize); } }
                // the page went somewhere (a link, a form, a redirect): the address bar follows
                if self.web.urlbox_for.as_deref() == Some(*id) { self.web.urlbox_for = None; if moved { self.web.url_force = true; } } }
            ["console", id] if v["k"] == "nav" => { let remote = self.web.tabs.iter().find(|t| t.id == *id).is_some_and(|t| self.tab_remote(&t.project)); if let (Some(u), Some(t)) = (v["m"].as_str(), self.web.tabs.iter_mut().find(|t| t.id == *id)) { let u = bar_url(u, remote); if u != t.url { t.url = u; if self.web.urlbox_for.as_deref() == Some(*id) { self.web.url_force = true; } } } }
            ["noapp", scheme] => { self.flash(&format!("No app opens {scheme}: links"), cx); }
            // it stopped with something shown, or became a download: no page to wait for
            ["stopped", view] => { if let Some(id) = self.web_view_of(view) { if let Some(t) = self.web.tabs.iter_mut().find(|t| t.id == id) { t.loading = false; } } }
            // it did not load (its place says why); the address is the one it failed at, as in any browser
            ["fail", view] => {
                if let Some(id) = self.web_view_of(view) { self.web_failed(&id, v["url"].as_str().unwrap_or(""), v["why"].as_str().unwrap_or("")); } }
            // a page that is there (or was not) leads to another app's address: asked, once a click, never over another question
            ["app", view] => { if let (Some(_), Some(u)) = (self.web_view_of(view), v["url"].as_str()) { self.web_app_ask(u, v["site"].as_str().unwrap_or(""), v["app"].as_str(), cx); } }
            ["away", view] => { if let Some(id) = self.web_view_of(view) { self.web_led_away(&id, v["url"].as_str().unwrap_or(""), v["app"].as_str(), v["open"] == true); } }
            ["found"] => { self.web.find_count = v.as_u64().map(|n| n as usize); }
            ["console", id] if v["k"] == "drop" => {
                // in the window that shows the page
                let win = self.web.shown_by.iter().find(|(_, t)| t.as_deref() == Some(*id)).map(|(w, _)| *w).unwrap_or(crate::ui::wins::MAIN);
                if let Some(h) = self.wins.handle_mut(win).and_then(|h| h.gpui) { let id = id.to_string(); cx.spawn(async move |w, cx| { let _ = cx.update_window(h, |_, window, cx| { let _ = w.update(cx, |w, cx| w.page_drop(&id, window, cx)); }); }).detach(); }
            }
            ["console", id] if v["k"] == "open" => { if let Some(u) = v["m"].as_str() { let u = u.to_string(); self.web_open_from(id, &u, cx); } }
            ["console", id] => { if let (Some(k), Some(m)) = (v["k"].as_str(), v["m"].as_str()) { let l = self.web.console.entry(id.to_string()).or_default(); l.push(format!("{k}: {m}")); if l.len() > 200 { l.remove(0); } } }
            ["newtab", id] => { if let Some(u) = v.as_str() { let u = u.to_string(); self.web_open_from(id, &u, cx); } }
            _ => {}
        }
        self.redraw(VIEW, cx);
    }
    /// "Open in <app>?" (nothing to ask when no app is there for it). Never over another question: a click meant for that one would answer this.
    pub fn web_app_ask(&mut self, url: &str, site: &str, app: Option<&str>, cx: &mut Context<Self>) {
        if self.modal_open() { return }
        let Some(app) = app else { self.flash(&format!("No app opens {}: links", url.split(':').next().unwrap_or("")), cx); return };
        self.web.app = Some(AppAsk { url: url.into(), site: shown_host(site), app: app.into() }); self.redraw(OVER, cx);
    }
    /// The address of a tab with no page yet only leads to another app's: said in the page's place.
    pub fn web_led_away(&mut self, id: &str, url: &str, app: Option<&str>, open: bool) {
        let scheme = url.split(':').next().unwrap_or("");
        let why = if !open { format!("It leads to a {scheme}: address, which a page cannot open") } else { format!("No app opens {scheme}: links") };
        self.web_failed(id, "", &why);
        if let (Some(a), Some(t)) = (app.filter(|_| open), self.web.tabs.iter_mut().find(|t| t.id == id)) { t.app = Some((url.into(), a.into())); }
    }
    /// The tab of a page, by the page's own address in memory (as WebKit's delegate names it).
    fn web_view_of(&self, view: &str) -> Option<String> { use wry::WebViewExtMacOS; self.web.views.borrow().iter().find(|(_, v)| format!("{:p}", objc2::rc::Retained::as_ptr(&v.webview())) == view).map(|x| x.0.clone()) }
    pub fn web_failed(&mut self, id: &str, url: &str, why: &str) {
        let remote = self.web.tabs.iter().find(|t| t.id == id).is_some_and(|t| self.tab_remote(&t.project));
        // (through a machine WebKit only knows that it got no page: Tern's proxy knows why)
        let at = if url.is_empty() { self.web.tabs.iter().find(|t| t.id == id).map(|t| load_url(&t.url, true, remote)).unwrap_or_default() } else { url.to_string() };
        let m = self.web_needs_id(id); let known = m.as_ref().and_then(|m| Some(format!("{} could not reach it: {}", self.machine_label(m), crate::core::remote::socks::why(m, &at)?)));
        let why = known.as_deref().unwrap_or(why);
        let Some(t) = self.web.tabs.iter_mut().find(|t| t.id == id) else { return };
        t.loading = false; t.app = None; t.failed = Some(if why.is_empty() { "No answer".into() } else { why.to_string() });
        let u = bar_url(url, remote); if !u.is_empty() && u != t.url { t.url = u; if self.web.urlbox_for.as_deref() == Some(id) { self.web.url_force = true; } }
    }
    /// Back: from a page that did not load to the one before it, which is still there.
    fn web_back(&mut self, id: &str) {
        let before = self.web.views.borrow().get(id).and_then(|v| v.url().ok()).filter(|u| !u.is_empty() && u != "about:blank");
        let remote = self.web.tabs.iter().find(|t| t.id == id).is_some_and(|t| self.tab_remote(&t.project));
        if let (Some(u), Some(t)) = (before, self.web.tabs.iter_mut().find(|t| t.id == id && t.failed.is_some())) { t.failed = None; t.app = None; t.url = bar_url(&u, remote); self.web.url_force = true; return }
        self.web_run(id, "history.back()");
    }
    /// A file was saved: reload this project's pages set to reload on save (dev servers without hot reload).
    pub fn web_on_save(&mut self, cx: &mut Context<Self>) {
        let p = self.saved.active_id.clone().unwrap_or_default();
        let ids: Vec<String> = self.web.tabs.iter().filter(|t| t.project == p && t.on_save && self.web_needs(t).is_none_or(|m| self.web_on(&m))).map(|t| t.id.clone()).collect();
        for id in ids { self.web_again(&id, cx); }
    }
    fn web_run(&self, id: &str, js: &str) { if let Some(v) = self.web.views.borrow().get(id) { let _ = v.evaluate_script(js); } }
    fn web_load(&mut self, id: &str, url: &str, cx: &mut Context<Self>) {
        let url = normalize(url);
        let (live, via) = (self.web_live(id), self.web_route_id(id).is_some());
        let remote = self.web.tabs.iter().find(|t| t.id == id).is_some_and(|t| self.tab_remote(&t.project));
        if let Some(t) = self.web.tabs.iter_mut().find(|t| t.id == id) { t.url = url.clone(); t.loading = true; t.failed = None; t.app = None; }
        if let Some(v) = self.web.views.borrow().get(id).filter(|_| live) { let _ = v.load_url(&load_url(&url, via, remote)); }
        // the bar shows the full address (http://… added)
        self.web.url_force = true;
        self.redraw(VIEW, cx);
    }
    /// Open in Chrome (in a remote project through the other Mac: a separate Chrome profile that uses Tern's proxy, so
    /// your own Chrome is not changed); without Chrome, the default browser.
    fn web_chrome(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(t) = self.web.tabs.iter().find(|t| t.id == id) else { return };
        let chrome = ["/Applications/Google Chrome.app", &format!("{}/Applications/Google Chrome.app", std::env::var("HOME").unwrap_or_default())].into_iter().map(std::path::PathBuf::from).find(|p| p.exists());
        let url = t.url.clone();
        let Some(app) = chrome else { let _ = std::process::Command::new("/usr/bin/open").arg(&url).status(); self.flash("Chrome is not installed: opened in your default browser", cx); return };
        let Some(mac) = self.web_route(t) else { let _ = std::process::Command::new("/usr/bin/open").arg("-a").arg(&app).arg(&url).status(); return };
        // (0.10.0) a local project's pages through a machine too (its network), never "nothing happens"
        let (name, remote) = (self.machine_label(&mac), self.tab_remote(&t.project));
        let needs = self.web_needs(t).is_some();
        if needs && !self.web_on(&mac) { let (title, _) = self.web_away(&mac); self.flash(&title, cx); return }
        let port = match crate::core::remote::socks::steady_port_for(&mac, needs) { Ok(p) => p, Err(e) => { self.flash(&e, cx); return } };
        // (0.18.1) a remote project's localhost is the machine's, a local one's this device's: a Chrome that runs keeps
        // what it was started with, so each has its own profile
        let prof = format!("{}/.tern/chrome-through-{}{}", std::env::var("HOME").unwrap_or_default(), crate::core::remote::short(&mac), if remote { "" } else { "-net" });
        if chrome_port(&prof).is_some_and(|p| p != port) { self.flash(&format!("Chrome is still open from before Tern restarted. Close its window through {name}, then try again."), cx); return }
        let mut args = vec![format!("--user-data-dir={prof}"), format!("--proxy-server=socks5://127.0.0.1:{port}")];
        if remote { args.push("--proxy-bypass-list=<-loopback>".into()); }
        args.push(url.clone());
        let _ = std::process::Command::new("/usr/bin/open").args(["-na"]).arg(&app).arg("--args").args(&args).status();
        self.flash(&format!("Opened in Chrome through {name} (its own Chrome profile)"), cx);
    }

    // ---------------------------------------------------------------- bookmarks
    fn web_bm_edit(&mut self, remote: bool, a: Value) { self.db_store_edit(remote, a); }
    fn web_save_bm(&mut self, b: Bookmark, global: bool) {
        let place = self.project().and_then(|p| crate::core::remote::split(&p.root).map(|(_, path)| path.to_string()));
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let mine = self.db.store.bookmarks.iter().any(|x| x.id == b.id);
        match place {
            Some(path) if !mine => self.web_bm_edit(true, json!({"op": "bm_put", "bookmark": b, "folder": if global { Value::Null } else { Value::from(path) }})),
            _ => self.web_bm_edit(false, json!({"op": "bm_put", "bookmark": b, "folder": if global { Value::Null } else { Value::from(root) }})),
        }
    }
    fn web_remove_bm(&mut self, id: &str) {
        self.web_bm_edit(false, json!({"op": "bm_remove", "id": id}));
        if self.web_mac().is_some() { self.web_bm_edit(true, json!({"op": "bm_remove", "id": id})); }
    }
    pub fn web_open_dialog(&mut self, editing: Option<String>, url: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let b = editing.as_ref().and_then(|id| self.web_bookmarks().into_iter().find(|x| &x.0.id == id));
        let name0 = b.as_ref().map(|x| x.0.name.clone()).or_else(|| url.as_ref().and_then(|u| self.web.tabs.iter().find(|t| &t.url == u).map(|t| t.title.clone()))).unwrap_or_default();
        let url0 = b.as_ref().map(|x| x.0.url.clone()).or(url).unwrap_or_default();
        let global = b.as_ref().is_some_and(|x| x.1);
        let mk = |v: String, ph: &str, window: &mut Window, cx: &mut Context<Self>| { let ph = ph.to_string(); cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder(ph); s.set_value(v, window, cx); s }) };
        self.web.dlg = Some(BmDlg { editing, name: mk(name0, "Name, e.g. Shop admin", window, cx), url: mk(url0, "Address, e.g. localhost:3000 or example.com", window, cx), global });
        self.open_overlay("webbm", window, cx);
    }
    fn web_dlg_save(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.web.dlg.as_ref() else { return };
        let url = normalize(&d.url.read(cx).value());
        if url.is_empty() { self.flash("An address is needed", cx); return }
        let name = d.name.read(cx).value().trim().to_string();
        let b = Bookmark { id: d.editing.clone().unwrap_or_else(|| format!("bm{}", crate::core::store::uid())), name: if name.is_empty() { host_of(&url) } else { name }, url };
        let g = d.global;
        self.web_save_bm(b, g);
        self.web.dlg = None; self.overlay = None; self.redraw(VIEW, cx);
    }
    pub fn web_dialog_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.web.dlg.as_ref() else { return div().into_any_element() };
        let (name, url, global, editing) = (d.name.clone(), d.url.clone(), d.global, d.editing.clone());
        let lab = |s: &str| div().w(px(90.)).flex_none().text_size(px(13.)).text_color(t.mu).child(s.to_string());
        let line = |l: &str, el: AnyElement| div().flex().items_center().gap(px(10.)).py(px(4.)).child(lab(l)).child(div().flex_1().min_w(px(200.)).child(el));
        div().w(fit_w(520.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(50.)).flex_none().flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("web", 16., t.blue)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(if editing.is_some() { "Edit page" } else { "Add a page" })).child(kbd(t, "esc")))
            .child(div().px(px(18.)).py(px(10.)).flex().flex_col()
                .child(line("Name", Input::new(&name).small().into_any_element()))
                .child(line("Address", div().on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" { w.web_dlg_save(cx); } })).child(Input::new(&url).small()).into_any_element()))
                .child(div().flex().items_center().gap(px(8.)).py(px(6.)).pl(px(100.))
                    .child(div().id("webbm-global").relative().child(probe("webbm-global")).cursor_pointer().w(px(34.)).h(px(20.)).rounded(px(10.)).bg(if global { t.green } else { t.bd2 }).flex().items_center().px(px(2.)).when(global, |d| d.justify_end()).child(div().size(px(16.)).rounded(px(8.)).bg(gpui_kit::white()))
                        .on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.web.dlg.as_mut() { d.global = !d.global; } w.redraw(OVER, cx); })))
                    .child(div().text_size(px(13.)).child("Show in every project"))))
            .child(div().flex_none().flex().items_center().gap(px(8.)).px(px(16.)).py(px(10.)).border_t_1().border_color(t.bd).child(div().flex_1())
                .when_some(editing, |d, id| d.child(div().id("webbm-del").relative().child(probe("webbm-del")).child(ghost(t).text_color(t.red).child("Remove")).on_click(cx.listener(move |w, _, _, cx| { w.web_remove_bm(&id); w.web.dlg = None; w.overlay = None; w.redraw(VIEW, cx); }))))
                .child(div().id("webbm-save").relative().child(probe("webbm-save")).child(primary(t).child("Save")).on_click(cx.listener(|w, _, _, cx| w.web_dlg_save(cx)))))
            .into_any_element()
    }

    // ---------------------------------------------------------------- the view
    pub fn web_panel(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.web.search.is_none() { self.web.search = Some(cx.new(|cx| InputState::new(window, cx).placeholder("Search pages, or type an address"))); }
        self.db_ask_remote_store(false);
        let q = self.web.search.as_ref().map(|s| s.read(cx).value().to_string()).unwrap_or_default();
        let ql = q.to_lowercase();
        let bms: Vec<(Bookmark, bool)> = self.web_bookmarks().into_iter().filter(|(b, _)| ql.is_empty() || b.name.to_lowercase().contains(&ql) || b.url.to_lowercase().contains(&ql)).collect();
        let shown_url = self.web_shown().and_then(|id| self.web.tabs.iter().find(|t| t.id == id).map(|t| t.url.clone()));
        // only the rows in view are built
        let mut rows: Vec<PageRow> = vec![];
        // typed an address: open it
        if !q.trim().is_empty() && (q.contains('.') || q.contains(':') || q.starts_with("localhost")) { rows.push(PageRow::Go(q.clone())); }
        if bms.is_empty() && q.is_empty() { rows.push(PageRow::Empty); }
        let mut section = None;
        for (i, (b, global)) in bms.into_iter().enumerate() {
            if section != Some(global) { section = Some(global); rows.push(PageRow::Section(if global { "EVERY PROJECT" } else { "THIS PROJECT" })); }
            rows.push(PageRow::Page(i, b, global));
        }
        // (the name typed in place keeps the keyboard when it is scrolled away)
        let field = self.web.renaming.as_ref().and_then(|(id, inp)| Some((rows.iter().position(|r| matches!(r, PageRow::Page(_, b, _) if b.id == *id))?, gpui_kit::Focusable::focus_handle(inp.read(cx), cx))));
        let tt = *t;
        let list = long_rows("web-pages", rows, 35., move |w, _, r, _, cx| { let t = &tt; match r {
            PageRow::Go(q) => { let qq = q.clone();
                div().w_full().pb(px(1.)).child(div().id("web-go").relative().child(probe("web-go")).cursor_pointer().min_h(px(30.)).px(px(8.)).flex().items_center().gap(px(6.)).rounded(px(7.)).text_size(px(13.)).bg(t.island2).hover(|s| s.bg(t.hover)).child(icon("ext", 12., t.blue)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("Open {}", normalize(&q))))
                .on_click(cx.listener(move |w, _, window, cx| { let q = qq.clone(); w.web_open(&q, cx); if let Some(s) = w.web.search.clone() { s.update(cx, |s, cx| s.set_value("", window, cx)); } }))).into_any_element() }
            PageRow::Empty => div().p(px(10.)).text_size(px(13.)).text_color(t.mu).child("No pages yet. Add one with +, or type an address above (localhost:3000, a staging site, docs…).").into_any_element(),
            PageRow::Section(s) => div().px(px(8.)).pt(px(8.)).pb(px(3.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(*s).into_any_element(),
            PageRow::Page(i, b, global) => { let i = *i;
                let (u1, id2, id3, id4, id5) = (b.url.clone(), b.id.clone(), b.id.clone(), b.id.clone(), b.id.clone());
                let on = shown_url.as_deref() == Some(b.url.as_str()) && w.center == crate::ui::shell::Center::Web;
                let renaming = w.web.renaming.clone().filter(|(id, _)| *id == b.id).map(|(_, inp)| inp);
                let bb = b.clone(); let g = *global;
                div().w_full().pb(px(1.)).child(div().id(SharedString::from(format!("webb-{i}"))).relative().child(probe(format!("webb-{i}"))).cursor_pointer().min_h(px(34.)).px(px(8.)).flex().items_center().gap(px(8.)).rounded(px(7.)).text_size(px(13.)).hover(|s| s.bg(t.hover)).when(on, |d| d.bg(t.island2))
                    .child(icon("web", 13., if on { t.blue } else { t.mu }))
                    .child(match renaming { Some(inp) => div().flex_1().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "escape" { w.web.renaming = None; w.redraw(VIEW, cx); } if e.keystroke.key == "enter" { let n = w.web.renaming.as_ref().map(|r| r.1.read(cx).value().trim().to_string()).unwrap_or_default(); w.web.renaming = None; if !n.is_empty() { let mut b2 = bb.clone(); b2.name = n; w.web_save_bm(b2, g); } w.redraw(VIEW, cx); } })).child(Input::new(&inp).xsmall()).into_any_element(),
                        None => div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(b.name.clone())).child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(11.)).text_color(t.fa).child(host_of(&b.url))).into_any_element() })
                    .child(div().id(SharedString::from(format!("webb-edit-{i}"))).relative().child(probe(format!("webb-edit-{i}"))).flex_none().cursor_pointer().px(px(4.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child("⋯").on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.web_open_dialog(Some(id2.clone()), None, window, cx); })))
                    .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| {
                        // double click: rename right there
                        if e.click_count() >= 2 { let name = w.web_bookmarks().into_iter().find(|x| x.0.id == id3).map(|x| x.0.name).unwrap_or_default(); let inp = cx.new(|cx| { let mut s = InputState::new(window, cx); s.set_value(name, window, cx); s }); inp.update(cx, |s, cx| s.focus(window, cx)); w.web.renaming = Some((id3.clone(), inp)); w.redraw(VIEW, cx); return }
                        w.web_open(&u1, cx); }))
                    // drag one onto another to put it there
                    .on_drag(crate::ui::chat::TabDrag { kind: "bookmark", id: id4.clone(), title: b.name.clone(), piece: None, bar: String::new() }, { let tt = *t; move |d, _, _, cx| cx.new(|_| crate::ui::chat::DragGhost { title: d.title.clone(), t: tt }) })
                    .drag_over::<crate::ui::chat::TabDrag>({ let tt = *t; move |st, d: &crate::ui::chat::TabDrag, _, _| if d.kind == "bookmark" { st.border_t_2().border_color(tt.clay) } else { st } })
                    .on_drop(cx.listener(move |w, d: &crate::ui::chat::TabDrag, _, cx| { if d.kind == "bookmark" && d.id != id5 { let remote = w.web_mac().is_some() && !w.db.store.bookmarks.iter().any(|b| b.id == d.id); w.web_bm_edit(remote, json!({"op": "bm_move", "id": d.id, "before": id5})); w.redraw(VIEW, cx); } }))).into_any_element() }
        } }, window, cx).typed_in(&field.into_iter().collect::<Vec<_>>(), window);
        div().w(px(self.saved.layout.db)).flex_none().min_h_0().flex().flex_col().rounded(px(14.)).bg(t.island).border_1().border_color(t.bd).overflow_hidden()
            .child(div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(12.)).border_b_1().border_color(t.bd).child(icon("web", 15., t.blue)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child("Web"))
                .child(div().id("web-add").relative().child(probe("web-add")).flex_none().cursor_pointer().h(px(26.)).px(px(9.)).flex().items_center().gap(px(4.)).rounded(px(7.)).bg(t.chip).text_size(px(12.5)).hover(|s| s.bg(t.hover)).child(icon("plus", 12., t.mu)).child("Add")
                    .on_click(cx.listener(|w, _, window, cx| { let u = w.web_shown().and_then(|id| w.web.tabs.iter().find(|t| t.id == id).map(|t| t.url.clone())); w.web_open_dialog(None, u, window, cx); }))))
            .when_some(self.web.search.clone(), |d, s| d.child(div().px(px(10.)).py(px(8.)).border_b_1().border_color(t.bd).on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, window, cx| { if e.keystroke.key == "enter" { let q = w.web.search.as_ref().map(|s| s.read(cx).value().to_string()).unwrap_or_default(); if !q.trim().is_empty() { w.web_open(&q, cx); if let Some(s) = w.web.search.clone() { s.update(cx, |s, cx| s.set_value("", window, cx)); } } } })).child(Input::new(&s).small())))
            .child(list.flex_1().min_h_0().w_full().p(px(6.)))
            .when(self.web_via().is_some(), |d| d.child(div().flex_none().border_t_1().border_color(t.bd).px(px(12.)).py(px(8.)).text_size(px(12.)).text_color(t.fa).child(if self.web_mac().is_some() { "Pages load through the other machine: its localhost and its network. Change it per page in the bar above the page." } else { "Pages load through the other machine; localhost stays this device's (localhost.tern: the machine's)." })))
            .into_any_element()
    }

    /// In the page's place: why there is no page, and what to do.
    fn web_no_page_card(&self, t: &Theme, id: &str, n: NoPage, cx: &mut Context<Self>) -> gpui_kit::Div {
        let (a, b) = (id.to_string(), id.to_string());
        div().absolute().inset_0().flex().flex_col().items_center().justify_center().gap(px(12.)).p(px(20.)).text_center().child(probe("web-nopage"))
            .child(div().max_w(px(460.)).text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(n.title))
            .when(!n.note.is_empty(), |d| d.child(div().max_w(px(460.)).text_size(px(13.)).text_color(t.mu).child(n.note)))
            .child(div().flex().flex_wrap().justify_center().gap(px(8.))
                .when(n.again, |d| d.child(primary(t).id("web-again").relative().child(probe("web-again")).child("Try Again").on_click(cx.listener(move |w, _, _, cx| w.web_retry(&a, cx)))))
                .when_some(n.app, |d, (url, app)| d.child(primary(t).id("web-app").relative().child(probe("web-app")).child(format!("Open in {app}")).on_click(move |_, _, _| crate::core::webtrust::open_in_app(url.clone()))))
                .when(n.here, |d| d.child(ghost(t).id("web-here").relative().child(probe("web-here")).child("Load on This Device").on_click(cx.listener(move |w, _, _, cx| w.web_set_here(&b, true, cx))))))
    }
    fn web_reach(&mut self, m: &str, cx: &mut Context<Self>) {
        use crate::core::remote::client::LinkState;
        if self.remote.states.contains_key(m) { return }
        let st = match crate::core::remote::link(m) { Ok(l) => l.state(), Err(e) => { self.remote.off.insert(m.to_string()); LinkState::Offline(e) } };
        self.remote.states.insert(m.to_string(), st); cx.notify();
    }

    pub fn web_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let desk = self.wins.desk.clone();
        let gw = self.wins.cur_id();
        let Some(id) = self.web_shown() else {
            return div().flex_1().flex().flex_col().items_center().justify_center().gap(px(10.)).rounded(px(14.)).bg(t.island).border_1().border_color(t.bd).text_color(t.mu).text_size(px(13.5)).child(div().max_w(px(440.)).text_center().child("Open a page from the list, or type an address in its search box. Claude can open pages here, read them and see their errors.")).into_any_element()
        };
        let machine = self.web.tabs.iter().find(|x| x.id == id).and_then(|x| self.web_via_of(&x.project));
        // a machine nothing has connected to yet (it says how that goes by itself)
        if let Some(m) = self.web_needs_id(&id).filter(|m| !self.remote.states.contains_key(m)) { cx.spawn(async move |w, cx| { let _ = w.update(cx, |w, cx| w.web_reach(&m, cx)); }).detach(); }
        let mut none = self.web_no_page(&id);
        if none.is_none() { if let Err(e) = self.web_ensure(&id, window) { self.web_unmake(&id); self.web_failed(&id, "", &e); none = self.web_no_page(&id); } }
        let tab = self.web.tabs.iter().find(|x| x.id == id).map(|x| (x.url.clone(), x.loading && none.is_none(), self.web_route(x).is_some()));
        let (url, loading, via) = tab.unwrap_or_default();
        if self.web.urlbox.is_none() { self.web.urlbox = Some(cx.new(|cx| InputState::new(window, cx).placeholder("Search or enter website name"))); }
        let ub = self.web.urlbox.clone().unwrap();
        if self.web.url_force || (self.web.urlbox_for.as_deref() != Some(id.as_str()) && !gpui_kit::Focusable::focus_handle(ub.read(cx), cx).is_focused(window)) { ub.update(cx, |s, cx| s.set_value(url.clone(), window, cx)); self.web.urlbox_for = Some(id.clone()); self.web.url_force = false; }
        let ib = |idn: &str, ic: &str| div().id(SharedString::from(idn.to_string())).relative().child(probe(idn.to_string())).flex_none().cursor_pointer().size(px(28.)).flex().items_center().justify_center().rounded(px(7.)).hover(|s| s.bg(t.hover)).child(icon(ic, 14., t.mu));
        let (i1, i2, i3, i4, i5, i6, i7) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
        let mac_name = machine.map(|m| if self.remote.off.contains(&m) { format!("{} (offline)", self.machine_label(&m)) } else { self.machine_label(&m) });
        let width = if self.web.width.is_empty() { "desktop" } else { self.web.width };
        let wseg = |v: &'static str, l: &str| { let on = width == v; div().id(SharedString::from(format!("webw-{v}"))).relative().child(probe(format!("webw-{v}"))).cursor_pointer().h(px(22.)).px(px(8.)).flex().items_center().rounded(px(6.)).text_size(px(11.5)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(l.to_string()).on_click(cx.listener(move |w, _, _, cx| { w.web.width = v; w.redraw(VIEW, cx); })) };
        let errs = self.web.console.get(&id).map(|l| l.iter().filter(|x| x.starts_with("error")).count()).unwrap_or(0);
        let order: Vec<String> = self.web_visible().iter().map(|x| x.id.clone()).collect(); let n = order.len();
        let hint = self.wins.hint_at(gw, "web");
        let tabs_bar = div().h(px(40.)).flex_none().flex().items_center().gap(px(4.)).px(px(8.)).border_b_1().border_color(t.bd)
            // (0.15.0) the one tab bar: "+" stays at its end however many pages are open
            .child(self.tab_bar(gw, "web", "web-tabs", order.iter().position(|x| *x == id), self.web_visible().into_iter().enumerate().map(|(i, x)| { let on = x.id == id; let (a, c) = (x.id.clone(), x.id.clone());
                let (drag_id, menu_id, pid) = (x.id.clone(), x.id.clone(), x.project.clone());
                self.bar_tab(div().id(SharedString::from(format!("webtab-{}", x.id))).relative().child(probe(format!("webtab-{}", x.id))).cursor_pointer().h(px(28.)).px(px(10.)).flex().items_center().gap(px(6.)).rounded(px(8.)).text_size(px(12.5))
                    .when(on, |d| d.bg(t.island2).text_color(t.tx)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover)))
                    .child(div().flex_none().child(if x.loading && self.web_no_page(&x.id).is_none_or(|n| !n.again) { spin(11., t.mu).into_any_element() } else { icon("web", 11., t.mu).into_any_element() })).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(x.title.clone()))
                    .child(div().id(SharedString::from(format!("webtabx-{}", x.id))).relative().child(probe(format!("webtabx-{}", x.id))).flex_none().rounded(px(4.)).hover(|s| s.bg(t.bd2)).child(icon("x", 10., t.fa)).on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.web_close(&c, cx); })))
                    .on_click(cx.listener(move |w, _, _, cx| { w.web.active = Some(a.clone()); w.web.url_force = true; w.redraw(VIEW, cx); }))
                    // (0.12.0) drag onto another tab to put it there; out of the bar, into a window of its own; a right-click: its menu
                    .when(hint == Some(i), |d| d.border_l_2().border_color(t.clay)).when(hint == Some(n) && i + 1 == n, |d| d.border_r_2().border_color(t.clay))
                    .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((crate::core::store::Piece { kind: "web".into(), id: menu_id.clone(), pid: pid.clone() }, e.position)); w.redraw(OVER, cx); }))
                    .on_drag(crate::ui::chat::TabDrag::tab(crate::core::store::Piece { kind: "web".into(), id: drag_id, pid: x.project.clone() }, "web", x.title.clone()), |d, grab, window, cx| crate::ui::wins::ghost(d, grab, window, cx)),
                    gw, "web", crate::ui::wins::main_key("web", &x.id), ("web", &x.id), Some(SharedString::from(if x.title == x.url || x.url.is_empty() { x.title.clone() } else { format!("{}\n{}", x.title, x.url) })), cx)
                     }).collect(),
                vec![div().id("web-newtab").relative().child(probe("web-newtab")).flex_none().cursor_pointer().size(px(28.)).flex().items_center().justify_center().rounded(px(7.)).hover(|s| s.bg(t.hover)).child(icon("plus", 14., t.mu))
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("New Tab (⌘T)").build(window, cx))
                    .on_click(cx.listener(|w, _, window, cx| w.web_new_tab(window, cx))).into_any_element()], false))
            .child(div().flex_1());
        let bar = div().flex_none().flex().flex_wrap().items_center().gap(px(6.)).px(px(8.)).py(px(6.)).border_b_1().border_color(t.bd)
            .child(ib("web-back", "back").on_click(cx.listener(move |w, _, _, cx| { w.web_back(&i1); w.redraw(VIEW, cx); })))
            .child(ib("web-fwd", "fwd").on_click(cx.listener(move |w, _, _, _| w.web_run(&i2, "history.forward()"))))
            .child(ib("web-reload", "reload").on_click(cx.listener(move |w, _, _, cx| w.web_retry(&i3, cx))))
            .child(div().flex_1().min_w(px(180.)).on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" { let u = w.web.urlbox.as_ref().map(|b| b.read(cx).value().to_string()).unwrap_or_default(); w.web_load(&i4, &u, cx); } })).child(Input::new(&ub).small()))
            .when_some(mac_name, |d, m| d.child({
                // before macOS 14 the localhost page is there and all it loads from other sites comes over this device's network: said here
                let mixed = via && !separate_stores() && self.web_no_page(&id).is_none();
                let (c, bg) = if mixed { (t.amber, t.amber.opacity(0.15)) } else if via { (t.blue, t.blue.opacity(0.15)) } else { (t.mu, t.chip) };
                div().id("web-via").relative().child(probe("web-via")).when(mixed, |d| d.child(probe("web-mixed"))).flex_none().cursor_pointer().h(px(26.)).px(px(8.)).flex().items_center().gap(px(5.)).rounded(px(7.)).bg(bg).text_color(c).text_size(px(12.)).child(icon("globe", 12., c)).child(if mixed { "This device's network".to_string() } else if via { format!("Through {m}") } else { "This device".to_string() })
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if mixed { "Other sites in this page load from this device: through a machine needs macOS 14" } else { "Load this page through the other machine (its localhost and network), or from this device" }).build(window, cx))
                .on_click(cx.listener(move |w, _, _, cx| w.web_set_here(&i5, via, cx))) }))
            .child({ let on = self.web.tabs.iter().find(|x| x.id == id).is_some_and(|x| x.on_save); let i8 = id.clone();
                div().id("web-onsave").relative().child(probe("web-onsave")).flex_none().cursor_pointer().h(px(26.)).px(px(8.)).flex().items_center().gap(px(5.)).rounded(px(7.)).bg(if on { t.green.opacity(0.15) } else { t.chip }).text_color(if on { t.green } else { t.mu }).text_size(px(12.)).child(icon("reload", 11., if on { t.green } else { t.mu })).child("on save")
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Reload this page whenever you save a file").build(window, cx))
                    .on_click(cx.listener(move |w, _, _, cx| { if let Some(t) = w.web.tabs.iter_mut().find(|t| t.id == i8) { t.on_save = !t.on_save; } w.redraw(VIEW, cx); })) })
            .child(div().flex().flex_none().p(px(2.)).rounded(px(7.)).bg(t.island2).child(wseg("desktop", "Desktop")).child(wseg("tablet", "Tablet")).child(wseg("phone", "Phone")))
            .when(errs > 0, |d| d.child(div().flex_none().h(px(24.)).px(px(8.)).flex().items_center().rounded(px(6.)).bg(t.red.opacity(0.15)).text_color(t.red).text_size(px(12.)).cursor_pointer().child(format!("{errs} error{}", if errs == 1 { "" } else { "s" }))
                .id("web-errs").relative().child(probe("web-errs")).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Errors in the page's console (Claude can read them): tap to see them").build(window, cx))
                .on_click(cx.listener(|w, _, _, cx| { w.web.show_errs = !w.web.show_errs; w.redraw(VIEW, cx); }))))
            // find in the page (⌘F as well)
            .child(div().id("web-find").relative().child(probe("web-find")).flex_none().cursor_pointer().size(px(28.)).flex().items_center().justify_center().rounded(px(7.)).hover(|s| s.bg(t.hover)).child(icon("search", 14., t.mu))
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Find in page (⌘F)").build(window, cx))
                .on_click(cx.listener(|w, _, window, cx| w.web_open_find(window, cx))))
            .child({ let saved = !url.is_empty() && self.web_bookmarks().iter().any(|(b, _)| normalize(&b.url) == url);
                div().id("web-star").relative().child(probe("web-star")).flex_none().cursor_pointer().size(px(28.)).flex().items_center().justify_center().rounded(px(7.)).hover(|s| s.bg(t.hover)).child(icon(if saved { "starfill" } else { "star" }, 15., if saved { t.amber } else { t.mu }))
                    .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if saved { "Saved in the list: edit (⌘D)" } else { "Bookmark this page (⌘D)" }).build(window, cx))
                    .on_click(cx.listener(move |w, _, window, cx| w.web_bookmark_tab(&i6, window, cx))) })
            .child(div().id("web-chrome").relative().child(probe("web-chrome")).flex_none().cursor_pointer().h(px(26.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(7.)).bg(t.chip).text_size(px(12.)).hover(|s| s.bg(t.hover)).child(icon("ext", 12., t.mu)).child("Chrome")
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Open in Chrome").build(window, cx))
                .on_click(cx.listener(move |w, _, _, cx| w.web_chrome(&i7, cx))))
            .child({ let u = url.clone(); ib("web-copy", "files").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Copy the link").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(u.clone())); w.flash("Link copied", cx); })) });
        // the page area: the native page is placed over it every frame (narrower for tablet / phone)
        let views = self.web.views.clone();
        let pid = id.clone();
        let max_w = match width { "tablet" => Some(820.), "phone" => Some(390.), _ => None };
        let page = div().flex_1().min_h_0().flex().justify_center().bg(t.island2).child(
            div().h_full().when_some(max_w, |d, w| d.w(px(w)).flex_none()).when(max_w.is_none(), |d| d.flex_1()).relative()
                .child(gpui_kit::canvas(|_, _, _| {}, move |b, _, window, _| {
                    if let Some(v) = views.borrow().get(&pid) {
                        // (0.12.0) a page shown in another window than before moves into it, live (it does not load again)
                        host_in(v, desk.ns_of(window));
                        let _ = v.set_bounds(wry::Rect { position: wry::dpi::LogicalPosition::new(f32::from(b.origin.x) as f64, f32::from(b.origin.y) as f64).into(), size: wry::dpi::LogicalSize::new(f32::from(b.size.width) as f64, f32::from(b.size.height) as f64).into() });
                    }
                }).absolute().inset_0())
                // the native page is hidden while something is drawn over it: say so instead of a blank area
                .when(none.is_none() && self.web.shown.as_deref() != Some(id.as_str()), |d| d.child(div().absolute().inset_0().flex().items_center().justify_center().text_size(px(13.)).text_color(t.mu).child("The page is hidden while a card or popup is open")))
                .when_some(none, |d, n| d.child(self.web_no_page_card(t, &id, n, cx)))
                .when(loading, |d| d.child(div().absolute().top(px(8.)).right(px(12.)).flex().items_center().gap(px(6.)).text_size(px(12.)).text_color(t.mu).child(spin(12., t.mu)).child("Loading…"))));
        let _ = MONO;
        let findbar = self.web.find.clone().map(|f| {
            let said = match self.web.find_count { Some(0) => "No results".to_string(), Some(1) => "1 match".into(), Some(n) => format!("{n} matches"), None => String::new() };
            crate::ui::findbar::bar(t, "web-find", &f, said, None, |w, g, _, cx| match g { Go::Close => w.web_close_find(cx), g => w.web_find(g == Go::Back, cx) }, cx) });
        let page = if url.is_empty() {
            // a new tab: type in the address bar, or pick a saved page
            // (however many are saved, only the cards in view are built)
            let (bms, tid, ws, tt) = (self.web_bookmarks(), id.clone(), cx.entity(), *t);
            div().id("web-start").flex_1().min_h_0().bg(t.island2).child(by_width(move |w, window, cx| ws.update(cx, |_, cx| {
                let wide = (w * 0.92).min(px(640.)); let n = (((wide + px(10.)) / px(160.)).floor() as usize).max(1);
                let cards: Vec<(usize, Bookmark)> = bms.into_iter().map(|x| x.0).enumerate().collect();
                let rows: Vec<Vec<(usize, Bookmark)>> = std::iter::once(vec![]).chain(cards.chunks(n).map(|c| c.to_vec())).collect(); let any = rows.len() > 1;
                long_rows("web-start", rows, 82., move |_, i, row, _, cx| { let t = &tt;
                    if i == 0 { return div().w_full().pt(px(60.)).pb(px(8.)).flex().flex_col().items_center().gap(px(18.))
                        .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child("New Tab"))
                        .child(div().text_size(px(13.)).text_color(t.mu).child("Type an address or words to search in the bar above (⌘L)."))
                        .when(any, |d| d.child(div().w(wide).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("SAVED PAGES"))).into_any_element() }
                    div().w_full().pb(px(10.)).flex().justify_center().child(div().w(wide).flex().gap(px(10.)).children(row.iter().map(|(i, b)| { let (u, t2) = (b.url.clone(), tid.clone());
                        div().id(SharedString::from(format!("web-fav-{i}"))).relative().child(probe(format!("web-fav-{i}"))).cursor_pointer().w(px(150.)).p(px(10.)).rounded(px(10.)).bg(t.island).border_1().border_color(t.bd).hover(|s| s.border_color(t.bd2)).flex().flex_col().gap(px(4.))
                            .child(icon("web", 16., t.blue)).child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(b.name.clone())).child(div().text_size(px(11.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(host_of(&b.url)))
                            .on_click(cx.listener(move |w, _, _, cx| w.web_load(&t2, &u, cx))) }))).into_any_element()
                }, window, cx).size_full().into_any_element()
            })).size_full()).into_any_element()
        } else { page.into_any_element() };
        div().flex_1().min_w_0().min_h_0().flex().flex_col().rounded(px(14.)).bg(t.island).border_1().border_color(t.bd).overflow_hidden()
            .when(!self.wins.own_bar_hidden(), |d| d.child(tabs_bar)).child(bar).children(findbar)
            .when(self.web.show_errs && errs > 0, |d| { let lines: Vec<String> = self.web.console.get(&id).map(|l| l.iter().filter(|x| x.starts_with("error")).rev().take(20).cloned().collect()).unwrap_or_default();
                d.child(div().id("web-errlist").relative().child(probe("web-errlist")).flex_none().max_h(px(180.)).overflow_y_scroll().px(px(10.)).py(px(6.)).border_b_1().border_color(t.bd).bg(t.red.opacity(0.06)).flex().flex_col().gap(px(3.)).font_family(crate::theme::MONO).text_size(px(12.)).text_color(t.red)
                    .child({ let all = lines.join("\n"); div().flex().justify_end().child(div().id("web-errcopy").relative().child(probe("web-errcopy")).cursor_pointer().px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).bg(t.chip).text_color(t.mu).child("Copy")
                        .on_click(cx.listener(move |w, _, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(all.clone())); w.flash("Copied", cx); }))) })
                    .children(lines.into_iter().map(|l| div().child(l)))) })
            .child(page).into_any_element()
    }
}

/// (0.12.0) Put a page into the window drawing it, if it is in another one (wry's reparent: the same live page).
fn host_in(v: &wry::WebView, ns: usize) {
    if cfg!(test) { return }
    use wry::WebViewExtMacOS;
    if ns == 0 { return }
    let now = v.webview().window().map(|w| objc2::rc::Retained::as_ptr(&w) as usize).unwrap_or(0);
    if now != ns { let _ = v.reparent(ns as *mut objc2_app_kit::NSWindow); }
}

/// A PNG of the page as shown (WebKit's own snapshot).
fn snapshot(view: &wry::WebView, done: impl FnOnce(Result<Vec<u8>, String>) + 'static) {
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
    use wry::WebViewExtMacOS;
    let wk = view.webview();
    let done = RefCell::new(Some(done));
    let block = block2::RcBlock::new(move |img: *mut NSImage, _err: *mut objc2_foundation::NSError| {
        let Some(f) = done.borrow_mut().take() else { return };
        if img.is_null() { return f(Err("The page gave no picture".into())) }
        let img = unsafe { &*img };
        let Some(tiff) = img.TIFFRepresentation() else { return f(Err("No picture data".into())) };
        let Some(rep) = NSBitmapImageRep::imageRepWithData(&tiff) else { return f(Err("No picture data".into())) };
        let props = objc2_foundation::NSDictionary::new();
        match unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) } { Some(png) => f(Ok(png.to_vec())), None => f(Err("Could not make a PNG".into())) }
    });
    unsafe { wk.takeSnapshotWithConfiguration_completionHandler(None, &block) };
}

impl Workspace {
    /// The page one of Claude's tools means: the tab it named, else the one shown last in its own project (the project the
    /// person looks at may be another one, and the page may be in a window of its own). Err: why there is none.
    pub fn web_pick(&self, tab: Option<&str>, p: Option<&crate::core::store::Project>) -> Result<String, String> {
        if let Some(t) = tab.filter(|t| !t.is_empty()) { return if self.web.tabs.iter().any(|x| x.id == t) { Ok(t.to_string()) } else { Err(format!("No open page has the tab id {t} (web_pages lists them)")) } }
        let Some(p) = p else { return self.web_shown().ok_or("No page is open: use web_open first".into()) };
        let mine: Vec<&WebTab> = self.web.tabs.iter().filter(|t| t.project == p.id).collect();
        if let Some(t) = mine.iter().find(|t| self.web.active.as_deref() == Some(&t.id) || self.web.shown_by.values().any(|s| s.as_deref() == Some(&t.id))).or(mine.last()) { return Ok(t.id.clone()) }
        Err(match self.web.tabs.len() { 0 => "No page is open: use web_open first".into(), n => format!("No page of the project {} is open: use web_open first, or give the tab of {} open in other projects (web_pages lists them)", p.name, if n == 1 { "the page".to_string() } else { format!("one of the {n} pages") }) })
    }
    /// Why a page cannot be read, in the words its place shows.
    fn web_why_none(&self, id: &str) -> Option<String> { self.web_no_page(id).map(|n| if n.note.is_empty() { n.title } else { format!("{}: {}", n.title, n.note) }) }
    /// Claude's web tools ask here (the pages are in this window): list, open, read, console, screenshot, reload.
    pub fn web_request(&mut self, n: u64, req: Value, window: &mut Window, cx: &mut Context<Self>) {
        let reply = move |r: Result<String, String>| crate::core::db::mcp::web_reply(n, r);
        let tool = req["tool"].as_str().unwrap_or("");
        let a = &req["args"];
        let p = self.tool_project(a["_sid"].as_str().unwrap_or(""), a["_cwd"].as_str().unwrap_or(""));
        let shown = p.as_ref().is_none_or(|p| self.saved.active_id.as_deref() == Some(&p.id));
        let page = |w: &Workspace| w.web_pick(a["tab"].as_str(), p.as_ref());
        match tool {
            "web_pages" => {
                let line = |t: &WebTab| format!("tab {} · {} · {}{}{}", t.id, t.title, t.url, match p.as_ref().filter(|p| p.id != t.project).and_then(|_| self.saved.projects.iter().find(|x| x.id == t.project)) { Some(x) => format!(" · project {}", x.name), None => String::new() }, match self.web.console.get(&t.id).map(|l| l.iter().filter(|x| x.starts_with("error")).count()).unwrap_or(0) { 0 => String::new(), n => format!(" · {n} console errors") });
                let tabs: Vec<String> = self.web.tabs.iter().map(line).collect();
                let bms: Vec<String> = self.web_bookmarks().into_iter().map(|(b, g)| format!("{} · {}{}", b.name, b.url, if g { " (every project)" } else { "" })).collect();
                reply(Ok(format!("Open pages:\n{}\n\nSaved pages:\n{}", if tabs.is_empty() { "(none)".into() } else { tabs.join("\n") }, if bms.is_empty() { "(none)".into() } else { bms.join("\n") })));
            }
            "web_open" => {
                let u = a["url"].as_str().unwrap_or("").to_string(); if u.is_empty() { return reply(Err("Give a url".into())) }
                // (0.18.1) in the project that asks (its network, its tabs), also while the person looks at another one
                let id = match &p { Some(p) if !shown => { let id = self.web_tab_in(&p.id, &u); self.redraw(VIEW, cx); id } _ => self.web_open(&u, cx) };
                let made = self.web_make(&id, window, cx);
                let at = match &p { Some(p) if !shown => format!(" of the project {} (the user is looking at another project now)", p.name), _ => String::new() };
                reply(match made { Ok(()) => Ok(format!("Opened in Tern's web panel{at} as tab {id}. It loads in a moment: use web_read or web_screenshot with this tab.")), Err(e) => Err(format!("Opened as tab {id}{at}, but there is no page yet. {e}")) });
            }
            "web_reload" => { let id = match page(self) { Ok(id) => id, Err(e) => return reply(Err(e)) }; self.web_again(&id, cx); reply(self.web_make(&id, window, cx).map(|_| format!("Reloading tab {id}"))); }
            "web_console" => { let id = match page(self) { Ok(id) => id, Err(e) => return reply(Err(e)) }; let l = self.web.console.get(&id).cloned().unwrap_or_default(); reply(match self.web_why_none(&id) { Some(e) if l.is_empty() => Err(e), _ if l.is_empty() => Ok("No errors or warnings in its console".into()), _ => Ok(l.join("\n")) }); }
            "web_read" | "web_screenshot" => {
                let id = match page(self) { Ok(id) => id, Err(e) => return reply(Err(e)) };
                // the page must be made: shown when it is of the project the person looks at, else made where it is
                if self.web_visible().iter().any(|t| t.id == id) { self.center = crate::ui::shell::Center::Web; self.web.active = Some(id.clone()); self.web.hide_tabs = false; cx.notify(); }
                let fresh = !self.web.views.borrow().contains_key(&id);
                if let Err(e) = self.web_make(&id, window, cx) { return reply(Err(e)) }
                let views = self.web.views.clone();
                let shot = tool == "web_screenshot";
                // screenshots go in the project (Claude may read them without asking), never in its git
                // a remote project's Claude runs on the other Mac: the picture is made here, then sent there
                let at = p.clone().or_else(|| self.project().cloned());
                let remote_root = at.as_ref().map(|p| p.root.clone()).filter(|r| crate::core::remote::is_remote(r));
                let root = at.as_ref().map(|p| p.root.clone()).filter(|r| !crate::core::remote::is_remote(r)).unwrap_or_else(|| std::env::temp_dir().to_string_lossy().to_string());
                let shot_path = std::path::Path::new(&root).join(".tern/screenshots");
                // (first of all: a picture is never there without it)
                if shot { if let Err(e) = crate::core::fsx::own_private(&root, "screenshots") { return reply(Err(format!("No screenshot: {e}"))) } }
                // a moment for it to be made and drawn, then read it
                cx.spawn(async move |w, cx| {
                    for _ in 0..40 { if views.borrow().contains_key(&id) { break } cx.background_executor().timer(std::time::Duration::from_millis(100)).await; }
                    // (once it has loaded: a page made for this may take its time)
                    { for _ in 0..if fresh { 100 } else { 30 } { if !w.read_with(cx, |w, _| w.web.tabs.iter().any(|t| t.id == id && t.loading)).unwrap_or(false) { break } cx.background_executor().timer(std::time::Duration::from_millis(100)).await; } }
                    if let Ok(Some(e)) = w.read_with(cx, |w, _| w.web_why_none(&id)) { return reply(Err(e)) }
                    let _ = cx.update(|_| {
                        let Some(v) = views.borrow().get(&id).map(|v| v as *const wry::WebView) else { return reply(Err("The page is not shown (is Tern's window open?)".into())) };
                        let v = unsafe { &*v };
                        if shot {
                            let path = shot_path.join(format!("{id}.png"));
                            let rr = remote_root.clone();
                            snapshot(v, move |r| {
                                let r = r.and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string()));
                                match (r, rr) {
                                    (Err(e), _) => reply(Err(e)),
                                    (Ok(()), None) => reply(Ok(format!("Screenshot saved: {} (read the image file to see it)", path.display()))),
                                    (Ok(()), Some(root)) => { std::thread::spawn(move || {
                                        let dir = match crate::core::fsx::own_private(&root, "screenshots") { Ok(d) => d, Err(e) => { let _ = std::fs::remove_file(&path); return reply(Err(format!("No screenshot: {e}"))) } };
                                        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                                        let r = crate::core::xfer::put(&[(path.to_string_lossy().to_string(), Some(name.clone()))], &dir, true, &|_, _| {});
                                        reply(r.map(|_| format!("Screenshot saved: {}/{name} (read the image file to see it)", crate::core::remote::split(&dir).map(|x| x.1.to_string()).unwrap_or(dir.clone()))));
                                    }); }
                                }
                            });
                        } else {
                            let js = "JSON.stringify({title: document.title, url: location.href, text: (document.body ? document.body.innerText : '').slice(0, 60000)})";
                            if v.evaluate_script_with_callback(js, move |s| { let v: Value = serde_json::from_str(&s).ok().and_then(|x: Value| x.as_str().and_then(|t| serde_json::from_str(t).ok())).unwrap_or(Value::Null); reply(Ok(format!("{}\n{}\n\n{}", v["title"].as_str().unwrap_or(""), shown_url(v["url"].as_str().unwrap_or("")), v["text"].as_str().unwrap_or("")))); }).is_err() { crate::core::db::mcp::web_reply(n, Err("Could not read the page".into())); }
                        }
                    });
                }).detach();
            }
            _ => reply(Err(format!("Unknown tool {tool}"))),
        }
    }
    /// The tab's page, made now if there is none (hidden, as large as a window, until it is shown). Err: why not.
    fn web_make(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if let Some(m) = self.web_needs_id(id) { self.web_reach(&m, cx); }
        if let Some(e) = self.web_why_none(id) { return Err(e) }
        let had = self.web.views.borrow().contains_key(id);
        if let Err(e) = self.web_ensure(id, window) { self.web_unmake(id); self.web_failed(id, "", &e); self.redraw(VIEW, cx); return Err(e) }
        if !had { if let Some(v) = self.web.views.borrow().get(id) { let _ = v.set_bounds(wry::Rect { position: wry::dpi::LogicalPosition::new(0.0, 0.0).into(), size: wry::dpi::LogicalSize::new(1280.0, 800.0).into() }); } self.web.order.retain(|x| x != id); self.web.order.insert(0, id.to_string()); }
        Ok(())
    }
}

/// (0.18.1) The data store (cookies, sign-ins, cache) of the pages that go through a machine: one per machine, kept
/// between starts, named from the machine's id (as a UUID of version 8). The default store is this device's and never
/// has a proxy: WebKit keeps a proxy on the store for every page that shares it, until Tern quits.
pub fn store_of(machine: &str) -> [u8; 16] {
    use sha2::Digest;
    let mut b: [u8; 16] = sha2::Sha256::digest(format!("tern web pages through {machine}").as_bytes())[..16].try_into().unwrap();
    b[6] = (b[6] & 0x0f) | 0x80; b[8] = (b[8] & 0x3f) | 0x80; b
}
#[cfg(test)] thread_local! { /** a system without them */ pub static OLD_SYSTEM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// WebKit can keep pages in stores of their own, each with its proxy (macOS 14).
fn separate_stores() -> bool { #[cfg(test)] if OLD_SYSTEM.with(|o| o.get()) { return false } objc2::runtime::AnyClass::get(c"WKWebsiteDataStore").is_none_or(|c| c.class_method(objc2::sel!(dataStoreForIdentifier:)).is_some()) }
/// How many proxies the page's data store has.
fn proxies_of(v: &wry::WebView) -> usize {
    use objc2::{msg_send, runtime::AnyObject}; use wry::WebViewExtMacOS;
    if !separate_stores() { return 0 }
    let wk = v.webview(); let key = objc2_foundation::NSString::from_str("proxyConfigurations");
    unsafe { let cfg: *mut AnyObject = msg_send![&*wk, configuration]; let store: *mut AnyObject = msg_send![cfg, websiteDataStore]; let list: *mut AnyObject = msg_send![store, valueForKey: &*key]; if list.is_null() { 0 } else { msg_send![list, count] } }
}
/// The proxy port the Chrome that has this profile open was started with (None: none runs with it).
fn chrome_port(prof: &str) -> Option<u16> {
    let lock = std::fs::read_link(format!("{prof}/SingletonLock")).ok()?; let pid = lock.to_string_lossy().rsplit('-').next()?.to_string();
    let o = std::process::Command::new("/bin/ps").args(["-ww", "-o", "command=", "-p", &pid]).output().ok()?;
    port_in(&String::from_utf8_lossy(&o.stdout), prof)
}
fn port_in(cmd: &str, prof: &str) -> Option<u16> {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    if !words.contains(&format!("--user-data-dir={prof}").as_str()) { return None }
    words.iter().find_map(|w| w.strip_prefix("--proxy-server=socks5://127.0.0.1:")).and_then(|p| p.parse().ok())
}

/// The page's browser name: that of the Mac's own browser, for the Safari on this Mac (the same WebKit). WebKit's own name has no
/// "Version/… Safari/…", and many sites give such an unknown browser an old layout or no page at all.
pub fn user_agent() -> String {
    static UA: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    UA.get_or_init(|| {
        let v = std::process::Command::new("/usr/bin/defaults").args(["read", "/Applications/Safari.app/Contents/Info.plist", "CFBundleShortVersionString"]).output().ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.')).unwrap_or("26.0".into());
        format!("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{v} Safari/605.1.15")
    }).clone()
}

impl Workspace {
    /// "Open in <app>?": the site that wants it, what it opens; Cancel is what Enter and Esc do.
    fn web_app_card(&self, t: &Theme, a: &AppAsk, cx: &mut Context<Self>) -> AnyElement {
        let url = a.url.clone(); let shown: String = if a.url.chars().count() > 120 { a.url.chars().take(120).chain("…".chars()).collect() } else { a.url.clone() };
        div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().child(div().relative().child(probe("web-app-ask")).w(px(420.)).max_w(gpui_kit::relative(0.9)).p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd).shadow_lg().flex().flex_col().gap(px(10.))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(format!("Open in {}?", a.app)))
            .child(div().text_size(px(13.)).text_color(t.mu).child(format!("{} wants to open this link:", if a.site.is_empty() { "This page" } else { &a.site })))
            .child(div().text_size(px(12.)).font_family(MONO).text_color(t.mu).child(shown))
            .child(div().flex().justify_end().gap(px(8.))
                .child(ghost(t).id("web-app-open").relative().child(probe("web-app-open")).child("Open").on_click(cx.listener(move |w, _, _, cx| { w.web.app = None; crate::core::webtrust::open_in_app(url.clone()); w.redraw(OVER, cx); })))
                .child(primary(t).id("web-app-cancel").relative().child(probe("web-app-cancel")).child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.web.app = None; w.redraw(OVER, cx); })))))
            .into_any_element()
    }
    /// The question about a site whose certificate is not trusted.
    pub fn web_overlays(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(a) = &self.web.app { return vec![self.web_app_card(t, a, cx)] }
        let Some(host) = self.web.cert.clone() else { return vec![] };
        let h2 = host.clone();
        vec![div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().child(div().w(px(480.)).max_w(gpui_kit::relative(0.9)).p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.amber).shadow_lg().flex().flex_col().gap(px(10.))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child("This connection is not private"))
            .child(div().text_size(px(13.)).text_color(t.mu).child(format!("{host}'s certificate is not trusted (self-signed, expired, or for another name). Someone could be pretending to be this site. Visit it only if you know it, for example a server of your own.")))
            .child(div().text_size(px(12.)).text_color(t.fa).child("Your own machines (localhost, .local, .test, private network addresses) always load. What you allow here is remembered until Tern quits."))
            .child(div().flex().justify_end().gap(px(8.))
                .child(div().id("cert-cancel").relative().child(probe("cert-cancel")).cursor_pointer().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).bg(t.chip).hover(|s| s.bg(t.hover)).text_size(px(13.)).child("Go back")
                    .on_click(cx.listener(|w, _, _, cx| { w.web.cert = None; w.redraw(OVER, cx); })))
                .child(div().id("cert-visit").relative().child(probe("cert-visit")).cursor_pointer().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).bg(t.amber).text_color(gpui_kit::black()).font_weight(FontWeight::SEMIBOLD).text_size(px(13.)).child("Visit this website")
                    .on_click(cx.listener(move |w, _, _, cx| {
                        crate::core::webtrust::allow(&h2); w.web.cert = None;
                        // the pages of that site load again
                        let ids: Vec<String> = w.web.tabs.iter().filter(|t| url_host(&t.url).eq_ignore_ascii_case(&h2) || url_host(&via_url(&t.url)).eq_ignore_ascii_case(&h2)).map(|t| t.id.clone()).collect();
                        for id in ids { w.web_retry(&id, cx); }
                    })))))
            .into_any_element()]
    }
}
/// A site's name as it is shown (the machine's localhost is `localhost`).
fn shown_host(h: &str) -> String { if crate::core::remote::socks::is_alias(h) { crate::core::remote::socks::unaliased(h).to_string() } else { h.to_string() } }
fn url_host(u: &str) -> String { u.split("://").nth(1).unwrap_or(u).split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("").rsplit_once(':').map(|x| x.0.to_string()).unwrap_or_else(|| u.split("://").nth(1).unwrap_or(u).split(['/', '?', '#']).next().unwrap_or("").to_string()) }

#[cfg(test)]
mod tests {
    #[test]
    fn addresses_are_completed_and_the_other_macs_localhost_is_renamed() {
        assert_eq!(super::normalize("localhost:3000"), "http://localhost:3000");
        assert_eq!(super::normalize("example.com/docs"), "https://example.com/docs");
        assert_eq!(super::normalize("10.0.0.5:8080"), "http://10.0.0.5:8080");
        assert_eq!(super::via_url("http://localhost:3000/a"), "http://localhost.tern:3000/a");
        assert_eq!(super::via_url("http://127.0.0.1/"), "http://localhost.tern/");
        // every name of the machine itself, with what is around it kept
        for (u, v) in [("http://api.localhost:3000/a?u=http://localhost:1", "http://api.localhost.tern:3000/a?u=http://localhost:1"), ("https://me:pw@127.0.0.2:8443?x#y", "https://me:pw@localhost.tern:8443?x#y"), ("http://[::1]:80/", "http://localhost.tern:80/")] { assert_eq!(super::via_url(u), v); }
        for u in ["http://localhost.evil.com/", "https://example.com/?u=http://localhost:3000/", "about:blank", "mailto:a@localhost"] { assert_eq!(super::via_url(u), u); assert_eq!(super::shown_url(u), u); }
        assert_eq!(super::shown_url("http://api.localhost.tern:3000/x?u=localhost.tern"), "http://api.localhost:3000/x?u=localhost.tern"); assert_eq!(super::shown_url("http://mylocalhost.tern/"), "http://mylocalhost.tern/");
        assert_eq!(super::via_url("http://localhostish.com/"), "http://localhostish.com/", "only localhost itself");
        assert_eq!(super::shown_url("http://localhost.tern:3000/x"), "http://localhost:3000/x");
    }
    /// (0.10.0) A local project whose pages go through a machine: this computer's dev server (localhost) still loads
    /// here (it was renamed to the machine's localhost and showed the machine's port 3000); the machine's own
    /// localhost is reached as localhost.tern and stays so in the bar. A remote project's localhost is its machine's.
    #[test]
    fn a_local_projects_localhost_stays_on_this_computer() {
        assert_eq!(super::load_url("http://localhost:3000/", true, false), "http://localhost:3000/", "local project through a machine");
        assert_eq!(super::load_url("https://example.com/", true, false), "https://example.com/", "other hosts go through the proxy as they are");
        assert_eq!(super::load_url("http://localhost:3000/", true, true), "http://localhost.tern:3000/", "a remote project: its machine's");
        assert_eq!(super::load_url("http://localhost:3000/", false, true), "http://localhost:3000/", "a remote project's page from this Mac");
        assert_eq!(super::bar_url("http://localhost.tern:3000/", false), "http://localhost.tern:3000/", "the machine's localhost stays named so");
        assert_eq!(super::bar_url("http://localhost.tern:3000/", true), "http://localhost:3000/");
    }
}

#[cfg(test)]
mod way_tests {
    /// Each machine's pages have a store of their own, the same after a restart: a UUID made from the machine's id.
    #[test]
    fn a_machine_has_one_store_and_it_stays() {
        let (a, b) = (super::store_of("machine-a"), super::store_of("machine-b"));
        assert_ne!(a, b); assert_eq!(a, super::store_of("machine-a")); assert_ne!(a, [0; 16]);
        assert_eq!((a[6] >> 4, a[8] >> 6), (8, 2), "a UUID (version 8)");
        // never changed by a release: the sign-ins kept in it would be gone
        assert_eq!(hex::encode(a), "498b26c4347e8a1b844b7965dcf324bb");
    }
    /// A Chrome still open from before is known by its profile and the port it was started with.
    #[test]
    fn the_port_of_an_open_chrome() {
        let cmd = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome --user-data-dir=/h/.tern/chrome-through-ab --proxy-server=socks5://127.0.0.1:21234 http://x/";
        assert_eq!(super::port_in(cmd, "/h/.tern/chrome-through-ab"), Some(21234));
        assert_eq!(super::port_in(cmd, "/h/.tern/chrome-through-ab-net"), None, "another profile");
        assert_eq!(super::port_in("/bin/zsh -l", "/h/.tern/chrome-through-ab"), None, "its number given to another program");
        let p = crate::core::remote::socks::steady("machine-a");
        assert!((20_000..32_000).contains(&p) && p == crate::core::remote::socks::steady("machine-a") && p != crate::core::remote::socks::steady("machine-b"));
    }
}
#[cfg(test)]
mod address_tests {
    use super::*;
    /// The address bar like every browser's: addresses go there, words search the web.
    #[test]
    fn addresses_go_words_search() {
        assert_eq!(normalize("localhost:3000"), "http://localhost:3000");
        assert_eq!(normalize("example.com/a?b=1"), "https://example.com/a?b=1");
        assert_eq!(normalize("https://x.y/z"), "https://x.y/z");
        assert_eq!(normalize("localhost"), "http://localhost");
        assert_eq!(normalize("rust gpui tabs"), "https://www.google.com/search?q=rust+gpui+tabs");
        assert_eq!(normalize("c++"), "https://www.google.com/search?q=c%2B%2B");
        assert!(user_agent().contains("Safari/605.1.15") && user_agent().contains("Version/"), "a Safari browser name: {}", user_agent());
    }
}
