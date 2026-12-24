//! Certificates in the web panel. WebKit refuses a page whose certificate it does not trust (a white page in the
//! panel), and wry leaves that question to WebKit. Tern answers it the way a developer needs:
//! - (0.11.1, as browsers do) this device's own addresses (localhost, *.localhost, 127.0.0.1, ::1, and the other
//!   machine's localhost through Tern) are loaded even with a self-signed certificate;
//! - any other address with a certificate that is not trusted, the local network's too (192.168…, *.local, *.test), is
//!   asked about first;
//!   what you allow is remembered until Tern quits.
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{msg_send, sel};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::Mutex;

static ALLOWED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// Hosts refused since the panel last looked (it shows the question).
static REFUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// (0.11.1) This device itself (or the other machine's localhost through Tern): a dev server's own certificate is fine
/// there, as browsers allow on localhost only; the local network's addresses are asked about like any other.
pub fn is_local(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']').to_lowercase();
    if ["localhost", "localhost.tern", "::1", "0.0.0.0"].contains(&h.as_str()) { return true }
    if h.ends_with(".localhost") || h.ends_with(".localhost.tern") { return true }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() { return ip.is_loopback() }
    false
}
pub fn allow(host: &str) { ALLOWED.lock().unwrap().get_or_insert_with(HashSet::new).insert(host.to_lowercase()); }
pub fn allowed(host: &str) -> bool { is_local(host) || ALLOWED.lock().unwrap().as_ref().is_some_and(|s| s.contains(&host.to_lowercase())) }
pub fn take_refused() -> Vec<String> { std::mem::take(&mut *REFUSED.lock().unwrap()) }

#[link(name = "Security", kind = "framework")]
unsafe extern "C" { fn SecTrustEvaluateWithError(trust: *const c_void, error: *mut *mut c_void) -> bool; }

const USE_CREDENTIAL: isize = 0;
const DEFAULT_HANDLING: isize = 1;

/// webView:didReceiveAuthenticationChallenge:completionHandler:
unsafe extern "C-unwind" fn challenge(_this: *mut AnyObject, _cmd: Sel, _webview: *mut AnyObject, ch: *mut AnyObject, handler: *mut block2::Block<dyn Fn(isize, *mut AnyObject)>) {
    let done = |d: isize, c: *mut AnyObject| unsafe { (*handler).call((d, c)) };
    unsafe {
        let space: *mut AnyObject = msg_send![ch, protectionSpace];
        if space.is_null() { return done(DEFAULT_HANDLING, std::ptr::null_mut()) }
        let method: *mut objc2_foundation::NSString = msg_send![space, authenticationMethod];
        let is_trust = !method.is_null() && (*method).to_string() == "NSURLAuthenticationMethodServerTrust";
        if !is_trust { return done(DEFAULT_HANDLING, std::ptr::null_mut()) }
        let host: *mut objc2_foundation::NSString = msg_send![space, host];
        let host = if host.is_null() { String::new() } else { (*host).to_string() };
        let trust: *const c_void = msg_send![space, serverTrust];
        if trust.is_null() { return done(DEFAULT_HANDLING, std::ptr::null_mut()) }
        // a certificate the Mac trusts: as usual
        if SecTrustEvaluateWithError(trust, std::ptr::null_mut()) { return done(DEFAULT_HANDLING, std::ptr::null_mut()) }
        if allowed(&host) {
            let Some(cls) = AnyClass::get(c"NSURLCredential") else { return done(DEFAULT_HANDLING, std::ptr::null_mut()) };
            let cred: *mut AnyObject = msg_send![cls, credentialForTrust: trust];
            return done(USE_CREDENTIAL, cred)
        }
        // someone else's site with a bad certificate: refused, and the user is asked
        REFUSED.lock().unwrap().push(host);
        done(DEFAULT_HANDLING, std::ptr::null_mut())
    }
}

/// webView:didFailProvisionalNavigation:withError: — (0.18.1) the page did not load: the panel says so in its place (wry
/// does not tell). Not a load stopped by another one (-999), nor one that became a download (102).
unsafe extern "C-unwind" fn failed(_this: *mut AnyObject, _cmd: Sel, webview: *mut AnyObject, _nav: *mut AnyObject, err: *mut objc2_foundation::NSError) {
    if err.is_null() { return }
    let (code, why, url) = unsafe { let e = &*err;
        let info: *mut AnyObject = msg_send![e, userInfo]; let key = objc2_foundation::NSString::from_str("NSErrorFailingURLStringKey");
        let u: *mut objc2_foundation::NSString = if info.is_null() { std::ptr::null_mut() } else { msg_send![info, objectForKey: &*key] };
        (e.code(), e.localizedDescription().to_string(), if u.is_null() { String::new() } else { (*u).to_string() }) };
    if code == -999 { return }
    if matches!(code, 102 | 204) { if goes_on(webview as usize, &url) { return } return stopped(_this, _cmd, webview, _nav, err) }
    crate::core::remote::emit_db(format!("web\u{1}fail\u{1}{webview:p}"), Ok(serde_json::json!({ "why": why, "url": url })));
}
/// webView:didFailNavigation:withError: — it stopped while part of it is shown: that part stays, nothing more loads.
extern "C-unwind" fn stopped(_this: *mut AnyObject, _cmd: Sel, webview: *mut AnyObject, _nav: *mut AnyObject, _err: *mut objc2_foundation::NSError) {
    crate::core::remote::emit_db(format!("web\u{1}stopped\u{1}{webview:p}"), Ok(serde_json::Value::Null));
}

// ---------------------------------------------------------------- where a page goes
/// How a page's own links and redirects are taken, by its view. `remote`: a remote project's page through its machine, so
/// `localhost` is that machine's; `only_here`: this device's own address in a page that cannot have a network of its own.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Way { pub remote: bool, pub only_here: bool }
static WAYS: Mutex<Option<HashMap<usize, Way>>> = Mutex::new(None);
/// Said when a page is made, before it loads; `live`: the other pages there are (the ones gone are forgotten).
pub fn set_way(view: usize, way: Way, live: &[usize]) { let mut g = WAYS.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); m.retain(|k, _| live.contains(k)); m.insert(view, way); }

#[derive(PartialEq, Debug)]
pub enum Go { /** as WebKit does it */ On, /** nothing happens, the page stays */ Stop, /** another app's: the system opens it */ App(String), /** another app's: the person is asked first */ Ask(String), /** the machine's localhost, under the name that goes through it */ Via(String), /** not without its machine */ Away }
/// Schemes a page never opens, clicked or not: files and folders of this device or a server's, scripts, and Tern's own.
const NEVER: [&str; 14] = ["file", "ftp", "ftps", "smb", "cifs", "afp", "nfs", "webdav", "webdavs", "dav", "davs", "applescript", "x-man-page", "tern"];
/// What opens in its app at a click, as in browsers (a mail or a call is written first, never sent by itself). Any other
/// app is asked about: a script or a frame can act just after a click that was meant for something else.
const PLAIN: [&str; 2] = ["mailto", "tel"];
/// `loads`: WebKit loads this kind of address itself; `asked`: Tern asked for it (an address typed), not the page;
/// `person`: the person clicked or pressed a key in the page for it.
pub fn go(url: &str, way: Way, main: bool, loads: bool, asked: bool, person: bool) -> Go {
    let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
    if !loads { return if asked { Go::On } else if !person || NEVER.contains(&scheme.as_str()) { Go::Stop } else if PLAIN.contains(&scheme.as_str()) { Go::App(url.to_string()) } else { Go::Ask(url.to_string()) } }
    if scheme != "http" && scheme != "https" { return Go::On }
    let own = crate::core::opener::is_loopback(url);
    if way.remote && own { return Go::Via(crate::ui::webpanel::via_url(url)) }
    if way.only_here && main && !own { return Go::Away }
    Go::On
}
/// The person's clicks and keys in the web panel's pages, counted (`watch_page_keys`), and the last one that opened an app
/// or a question about one: each does so once, whatever the page's scripts try after it.
static CLICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static USED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn clicked() -> bool { use std::sync::atomic::Ordering::Relaxed; CLICKS.load(Relaxed) != USED.load(Relaxed) }
fn use_click() { use std::sync::atomic::Ordering::Relaxed; USED.store(CLICKS.load(Relaxed), Relaxed); }
/// A page that is sent to its machine's localhost again and again without one that loads (its server names itself
/// 127.0.0.1, which is that localhost again): how often, and the addresses last taken over.
#[derive(Default)]
struct Turned { rounds: u32, from: [String; 2] }
static TURNED: Mutex<Option<HashMap<usize, Turned>>> = Mutex::new(None);
const ROUNDS: u32 = 10;
/// Once more to its machine's localhost: false when that is enough.
fn turn(view: usize, from: [String; 2]) -> bool {
    let mut g = TURNED.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
    let t = m.entry(view).or_default(); t.rounds += 1; t.from = from;
    if t.rounds > ROUNDS { m.remove(&view); return false } true
}
/// A page is there (or is not wanted any more): what comes next starts anew.
pub fn arrived(view: usize) { if let Some(m) = TURNED.lock().unwrap().as_mut() { m.remove(&view); } }
/// The load that ended with "stopped" is the one that goes on under the machine's name for it.
fn goes_on(view: usize, url: &str) -> bool { TURNED.lock().unwrap().as_ref().and_then(|m| m.get(&view)).is_some_and(|t| url.is_empty() || t.from.iter().any(|f| f == url)) }
type Decide = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject, *mut block2::Block<dyn Fn(isize)>);
static WAS: Mutex<Option<Decide>> = Mutex::new(None);
unsafe fn text(s: *mut objc2_foundation::NSString) -> String { if s.is_null() { String::new() } else { unsafe { (*s).to_string() } } }
/// webView:decidePolicyForNavigationAction:decisionHandler: — (0.18.1) before wry's own. A link of another app (mailto:,
/// slack://) replaced the page with "unsupported URL"; a remote project's page that went to `localhost` by a link, a form
/// or a redirect loaded this device's.
unsafe extern "C-unwind" fn decide(this: *mut AnyObject, cmd: Sel, view: *mut AnyObject, action: *mut AnyObject, handler: *mut block2::Block<dyn Fn(isize)>) {
    use objc2::class; use objc2_foundation::NSString;
    let was = *WAS.lock().unwrap(); let Some(was) = was else { return unsafe { (*handler).call((1,)) } };
    unsafe {
        let req: *mut AnyObject = msg_send![action, request]; let u: *mut AnyObject = msg_send![req, URL];
        if u.is_null() { return was(this, cmd, view, action, handler) }
        let url = text(msg_send![u, absoluteString]); let scheme: *mut NSString = msg_send![u, scheme];
        let frame: *mut AnyObject = msg_send![action, targetFrame];
        let main: bool = if frame.is_null() { true } else { msg_send![frame, isMainFrame] };
        let loads: bool = !scheme.is_null() && (matches!(text(scheme).to_ascii_lowercase().as_str(), "http" | "https" | "about" | "blob" | "data" | "javascript") || msg_send![class!(WKWebView), handlesURLScheme: scheme]);
        // (WebKit names the address Tern asked for as the page's at once; one the page asks for only when it is there)
        let at: *mut AnyObject = msg_send![view, URL]; let now = if at.is_null() { String::new() } else { text(msg_send![at, absoluteString]) };
        let person: bool = clicked() && { let k: bool = msg_send![action, respondsToSelector: sel!(_isUserInitiated)]; if k { msg_send![action, _isUserInitiated] } else { let t: isize = msg_send![action, navigationType]; t == 0 } };
        let way = WAYS.lock().unwrap().as_ref().and_then(|m| m.get(&(view as usize)).copied()).unwrap_or_default();
        match go(&url, way, main, loads, now.is_empty() || now == url, person) {
            // (a new window: the panel opens its tab, and that goes the right way)
            Go::On => was(this, cmd, view, action, handler),
            Go::Via(_) if frame.is_null() => was(this, cmd, view, action, handler),
            Go::Stop => {
                (*handler).call((0,)); stopped(this, cmd, view, std::ptr::null_mut(), std::ptr::null_mut());
                // no page was there yet (an address that only leads to another app): its place says so
                let list: *mut AnyObject = msg_send![view, backForwardList]; let item: *mut AnyObject = if list.is_null() { std::ptr::null_mut() } else { msg_send![list, currentItem] };
                if main && !frame.is_null() && item.is_null() { let open = !NEVER.contains(&text(scheme).to_ascii_lowercase().as_str()); crate::core::remote::emit_db(format!("web\u{1}away\u{1}{view:p}"), Ok(serde_json::json!({ "url": url, "app": if open { app_for(u) } else { None }, "open": open }))); }
            }
            Go::App(a) => { use_click(); (*handler).call((0,)); stopped(this, cmd, view, std::ptr::null_mut(), std::ptr::null_mut()); open_in_app(a); }
            Go::Ask(a) => {
                use_click(); (*handler).call((0,)); stopped(this, cmd, view, std::ptr::null_mut(), std::ptr::null_mut());
                // (the frame that wants it, not the page around it)
                let from: *mut AnyObject = msg_send![action, sourceFrame]; let origin: *mut AnyObject = if from.is_null() { std::ptr::null_mut() } else { msg_send![from, securityOrigin] };
                let site = if origin.is_null() { String::new() } else { text(msg_send![origin, host]) };
                crate::core::remote::emit_db(format!("web\u{1}app\u{1}{view:p}"), Ok(serde_json::json!({ "url": a, "site": site, "app": app_for(u) })));
            }
            Go::Away => { (*handler).call((0,)); crate::core::remote::emit_db(format!("web\u{1}fail\u{1}{view:p}"), Ok(serde_json::json!({ "why": "", "url": url }))); }
            Go::Via(to) => {
                if main && !turn(view as usize, [url.clone(), now]) {
                    (*handler).call((0,));
                    crate::core::remote::emit_db(format!("web\u{1}fail\u{1}{view:p}"), Ok(serde_json::json!({ "why": "Its server sends the page in a circle (too many redirects)", "url": url }))); return
                }
                (*handler).call((0,));
                if main {
                    // the same request (method, form, headers) to the machine's name for it
                    let again: *mut AnyObject = msg_send![req, mutableCopy]; let s = NSString::from_str(&to);
                    let to: *mut AnyObject = msg_send![class!(NSURL), URLWithString: &*s];
                    if !to.is_null() { let _: () = msg_send![again, setURL: to]; let _: *mut AnyObject = msg_send![view, loadRequest: again]; }
                    let _: () = msg_send![again, release];
                } else {
                    let js = NSString::from_str(&format!("location.replace({})", serde_json::to_string(&to).unwrap_or_default()));
                    let world: *mut AnyObject = msg_send![class!(WKContentWorld), defaultClientWorld];
                    let _: () = msg_send![view, evaluateJavaScript: &*js, inFrame: frame, inContentWorld: world, completionHandler: std::ptr::null::<block2::Block<dyn Fn(*mut AnyObject, *mut AnyObject)>>()];
                }
            }
        }
    }
}
/// The name of the app this device has for an address (an NSURL).
unsafe fn app_for(u: *mut AnyObject) -> Option<String> {
    let at: *mut AnyObject = unsafe { let ws: *mut AnyObject = msg_send![objc2::class!(NSWorkspace), sharedWorkspace]; msg_send![ws, URLForApplicationToOpenURL: u] };
    if at.is_null() { return None }
    let p = unsafe { text(msg_send![at, path]) }; Some(p.rsplit('/').next().unwrap_or("").trim_end_matches(".app").to_string()).filter(|n| !n.is_empty())
}
/// The app this device has for the address opens it (Mail, Slack…); none: it is said.
pub fn open_in_app(url: String) {
    std::thread::spawn(move || {
        if std::process::Command::new("/usr/bin/open").arg(&url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) { return }
        crate::core::remote::emit_db(format!("web\u{1}noapp\u{1}{}", url.split(':').next().unwrap_or("")), Ok(serde_json::Value::Null));
    });
}

/// Teach the class of this page's navigation delegate to answer certificate questions and to say what did not load (once
/// per class).
pub fn install(nav_delegate: &AnyObject) {
    static DONE: Mutex<Option<HashSet<usize>>> = Mutex::new(None);
    unsafe {
        let cls = objc2::ffi::object_getClass(nav_delegate as *const AnyObject) as *mut AnyClass;
        if cls.is_null() { return }
        let mut d = DONE.lock().unwrap();
        if !d.get_or_insert_with(HashSet::new).insert(cls as usize) { return }
        let imp: objc2::runtime::Imp = std::mem::transmute(challenge as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject, *mut block2::Block<dyn Fn(isize, *mut AnyObject)>));
        objc2::ffi::class_addMethod(cls, sel!(webView:didReceiveAuthenticationChallenge:completionHandler:), imp, c"v@:@@@?".as_ptr());
        // (wry's own answer is kept and asked for everything else)
        let method = objc2::ffi::class_getInstanceMethod(cls, sel!(webView:decidePolicyForNavigationAction:decisionHandler:));
        if !method.is_null() {
            let imp: objc2::runtime::Imp = std::mem::transmute(decide as Decide);
            if let Some(old) = objc2::ffi::method_setImplementation(method as *mut _, imp) { *WAS.lock().unwrap() = Some(std::mem::transmute::<objc2::runtime::Imp, Decide>(old)); }
        }
        let imp: objc2::runtime::Imp = std::mem::transmute(failed as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject, *mut objc2_foundation::NSError));
        objc2::ffi::class_addMethod(cls, sel!(webView:didFailProvisionalNavigation:withError:), imp, c"v@:@@@".as_ptr());
        let imp: objc2::runtime::Imp = std::mem::transmute(stopped as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject, *mut objc2_foundation::NSError));
        objc2::ffi::class_addMethod(cls, sel!(webView:didFailNavigation:withError:), imp, c"v@:@@@".as_ptr());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_machines_are_local_other_sites_are_not() {
        for h in ["localhost", "LOCALHOST", "127.0.0.1", "127.0.0.2", "::1", "[::1]", "localhost.tern", "api.localhost"] { assert!(is_local(h), "{h}"); }
        // (0.11.1) the local network is asked about, as browsers do
        for h in ["google.com", "8.8.8.8", "172.32.0.1", "localhost.evil.com", "example.local.com", "192.168.1.20", "10.0.0.5", "172.16.3.4", "myapp.test", "mac.local", "box.lan"] { assert!(!is_local(h), "{h}"); }
        assert!(!allowed("self-signed.example.org"));
        allow("Self-Signed.example.org");
        assert!(allowed("self-signed.example.org"), "allowed once, remembered");
    }
    /// (0.18.1) One click opens one app or one question, whatever the page's scripts do after it.
    #[test]
    fn a_click_is_used_once() {
        use std::sync::atomic::Ordering::Relaxed;
        assert!(!clicked()); CLICKS.fetch_add(1, Relaxed); assert!(clicked()); use_click(); assert!(!clicked()); CLICKS.fetch_add(2, Relaxed); assert!(clicked()); use_click(); assert!(!clicked());
    }
    /// (0.18.1) A server that sends its localhost to 127.0.0.1 is followed ten times, then it is said; a page that loads
    /// starts the count anew. Only the load that goes on is not taken for one that stopped.
    #[test]
    fn a_page_sent_in_a_circle_stops() {
        let at = |v| turn(v, ["http://127.0.0.1:3000/".into(), "http://localhost.tern:3000/".into()]);
        for _ in 0..10 { assert!(at(1)); } assert!(goes_on(1, "http://127.0.0.1:3000/") && goes_on(1, "") && !goes_on(1, "http://localhost.tern:3000/file.zip") && !goes_on(2, "http://127.0.0.1:3000/"));
        assert!(!at(1)); assert!(!goes_on(1, "http://127.0.0.1:3000/")); for _ in 0..10 { assert!(at(1)); } arrived(1); assert!(!goes_on(1, "")); for _ in 0..10 { assert!(at(1)); } arrived(1);
    }
    /// (0.18.1) A link of another app leaves the page there; it is opened only for a click (asked first, but for a mail or a call), and never a file, a mounted
    /// folder, a script or Tern itself. A remote project's localhost is its machine's also by a link or a redirect.
    #[test]
    fn a_page_goes_only_where_it_may() {
        let (own, far) = (Way::default(), Way { remote: true, only_here: false });
        let ask = |u: &str| Go::Ask(u.to_string());
        for (u, person, want) in [("mailto:a@b.example", true, Go::App("mailto:a@b.example".into())), ("TEL:123", true, Go::App("TEL:123".into())), ("mailto:a@b.example", false, Go::Stop), ("slack://open", true, ask("slack://open")), ("ssh://host", true, ask("ssh://host")), ("shortcuts://run-shortcut?name=x", true, ask("shortcuts://run-shortcut?name=x")), ("x-apple.systempreferences:com.apple.preference", true, ask("x-apple.systempreferences:com.apple.preference")), ("slack://open", false, Go::Stop), ("smb://server/share", true, Go::Stop), ("SMB://server/share", true, Go::Stop), ("file:///etc/hosts", true, Go::Stop), ("tern://x", true, Go::Stop)] {
            for way in [own, far] { assert_eq!(go(u, way, true, false, false, person), want, "{u} {person}"); }
        }
        assert_eq!(go("slack://typed", own, true, false, true, false), Go::On, "an address typed: the page's place says what is wrong");
        for u in ["http://localhost:3000/a?b=1", "http://127.0.0.1:3000/a?b=1", "HTTP://LOCALHOST:3000/a?b=1", "http://[::1]:3000/a?b=1"] {
            assert_eq!(go(u, own, true, true, false, true), Go::On, "{u}");
            for main in [true, false] { let Go::Via(to) = go(u, far, main, true, false, false) else { panic!("{u}") }; assert!(to.ends_with("://localhost.tern:3000/a?b=1"), "{to}"); assert_eq!(go(&to, far, main, true, false, false), Go::On, "no loop"); }
        }
        assert_eq!(go("http://api.localhost:3000/", far, true, true, false, false), Go::Via("http://api.localhost.tern:3000/".into()));
        for u in ["https://example.com/", "about:blank", "blob:http://localhost:3000/x", "data:text/html,x"] { assert_eq!(go(u, far, true, true, false, true), Go::On, "{u}"); }
        let bare = Way { remote: false, only_here: true };
        assert_eq!((go("http://localhost:3000/", bare, true, true, false, true), go("https://example.com/", bare, true, true, false, true), go("https://example.com/", bare, false, true, false, true)), (Go::On, Go::Away, Go::On));
    }
}

// ---------------------------------------------------------------- ⌘ keys while a web page has the keyboard
/// WebKit takes the editing ⌘ keys while a page has the keyboard and does nothing with them in an app that does not handle them: ⌘A / ⌘C / ⌘V / ⌘X / ⌘Z / ⇧⌘Z do Select All, Copy, Paste, Cut, Undo, Redo in the page here, as
/// in any Mac app. Other ⌘ keys the page does not use reach the menu bar (New Tab, Find, Reload…).
pub fn watch_page_keys() {
    use objc2::class;
    static ON: std::sync::Once = std::sync::Once::new();
    ON.call_once(|| unsafe {
        let block = block2::RcBlock::new(|ev: std::ptr::NonNull<AnyObject>| -> *mut AnyObject {
            let ev = ev.as_ptr();
            let flags: usize = msg_send![ev, modifierFlags];
            const CMD: usize = 1 << 20; const SHIFT: usize = 1 << 17; const CTRL: usize = 1 << 18; const ALT: usize = 1 << 19;
            if flags & CMD == 0 || flags & (CTRL | ALT) != 0 { return ev }
            let win: *mut AnyObject = msg_send![ev, window];
            if win.is_null() { return ev }
            let fr: *mut AnyObject = msg_send![win, firstResponder];
            if fr.is_null() || !in_web_page(fr) { return ev }
            // (Tern's own ⌘ keys — New Tab, Find, Reload… — reach it through the menu bar)
            let chars: *mut objc2_foundation::NSString = msg_send![ev, charactersIgnoringModifiers];
            let c = if chars.is_null() { String::new() } else { (*chars).to_string().to_lowercase() };
            let shift = flags & SHIFT != 0;
            let s = match (c.as_str(), shift) { ("a", false) => sel!(selectAll:), ("c", false) => sel!(copy:), ("v", false) => sel!(paste:), ("x", false) => sel!(cut:), ("z", false) => sel!(undo:), ("z", true) => sel!(redo:), _ => return ev };
            let _: bool = msg_send![fr, tryToPerform: s, with: std::ptr::null::<AnyObject>()];
            std::ptr::null_mut()
        });
        // (a click or a key in a page: what a page may open an app for, `CLICKS`)
        let count = block2::RcBlock::new(|ev: std::ptr::NonNull<AnyObject>| -> *mut AnyObject {
            let ev = ev.as_ptr(); let win: *mut AnyObject = msg_send![ev, window]; if win.is_null() { return ev }
            let kind: usize = msg_send![ev, type];
            let to: *mut AnyObject = if kind == 10 { msg_send![win, firstResponder] } else { let p: objc2_foundation::NSPoint = msg_send![ev, locationInWindow]; let v: *mut AnyObject = msg_send![win, contentView]; if v.is_null() { v } else { let up: *mut AnyObject = msg_send![v, superview]; let p: objc2_foundation::NSPoint = msg_send![up, convertPoint: p, fromView: std::ptr::null::<AnyObject>()]; msg_send![v, hitTest: p] } };
            if !to.is_null() && in_web_page(to) { CLICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
            ev
        });
        let mon: *mut AnyObject = msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: (1u64 << 1 | 1 << 2 | 1 << 10), handler: &*count];
        let _ = mon; std::mem::forget(count);
        let mon: *mut AnyObject = msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: (1u64 << 10), handler: &*block];
        let _ = mon;
        std::mem::forget(block);
    });
}
/// A view inside one of the web panel's pages.
fn in_web_page(v: *mut AnyObject) -> bool {
    use objc2::class;
    unsafe {
        let is_view: bool = msg_send![v, isKindOfClass: class!(NSView)];
        if !is_view { return false }
        let mut cur = v;
        for _ in 0..30 {
            if cur.is_null() { return false }
            let wk: bool = msg_send![cur, isKindOfClass: class!(WKWebView)];
            if wk { return true }
            cur = msg_send![cur, superview];
        }
        false
    }
}
