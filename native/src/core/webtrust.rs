//! Certificates in the web panel. WebKit refuses a page whose certificate it does not trust (a white page in the
//! panel), and wry leaves that question to WebKit. Tern answers it the way a developer needs:
//! - your own machines (localhost, 127.0.0.1, ::1, *.local / *.test / *.localhost, private network addresses, and the
//!   other Mac's localhost through Tern) are loaded even with a self-signed certificate;
//! - any other site with a certificate that is not trusted is asked about first, like Safari's "visit this website";
//!   what you allow is remembered until Tern quits.
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{msg_send, sel};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Mutex;

static ALLOWED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// Hosts refused since the panel last looked (it shows the question).
static REFUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A host on this Mac, the other Mac, or the local network (a dev server's own certificate is fine there).
pub fn is_local(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']').to_lowercase();
    if ["localhost", "localhost.tern", "::1", "0.0.0.0"].contains(&h.as_str()) { return true }
    if [".local", ".test", ".localhost", ".internal", ".lan", ".home.arpa"].iter().any(|s| h.ends_with(s)) { return true }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip { std::net::IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local(), std::net::IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80 }
    }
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

/// Teach the class of this page's navigation delegate to answer certificate questions (once per class).
pub fn install(nav_delegate: &AnyObject) {
    static DONE: Mutex<Option<HashSet<usize>>> = Mutex::new(None);
    unsafe {
        let cls = objc2::ffi::object_getClass(nav_delegate as *const AnyObject) as *mut AnyClass;
        if cls.is_null() { return }
        let mut d = DONE.lock().unwrap();
        if !d.get_or_insert_with(HashSet::new).insert(cls as usize) { return }
        let imp: objc2::runtime::Imp = std::mem::transmute(challenge as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject, *mut block2::Block<dyn Fn(isize, *mut AnyObject)>));
        objc2::ffi::class_addMethod(cls, sel!(webView:didReceiveAuthenticationChallenge:completionHandler:), imp, c"v@:@@@?".as_ptr());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_machines_are_local_other_sites_are_not() {
        for h in ["localhost", "LOCALHOST", "127.0.0.1", "::1", "[::1]", "192.168.1.20", "10.0.0.5", "172.16.3.4", "myapp.test", "mac.local", "localhost.tern", "api.localhost"] { assert!(is_local(h), "{h}"); }
        for h in ["google.com", "8.8.8.8", "172.32.0.1", "localhost.evil.com", "example.local.com"] { assert!(!is_local(h), "{h}"); }
        assert!(!allowed("self-signed.example.org"));
        allow("Self-Signed.example.org");
        assert!(allowed("self-signed.example.org"), "allowed once, remembered");
    }
}

// ---------------------------------------------------------------- ⌘ keys while a web page has the keyboard
/// WebKit takes the editing ⌘ keys while a page has the keyboard and does nothing with them in an app without
/// Safari's handling: ⌘A / ⌘C / ⌘V / ⌘X / ⌘Z / ⇧⌘Z do Select All, Copy, Paste, Cut, Undo, Redo in the page here, as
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
            // (Tern's own ⌘ keys — New Tab, Find, Reload… — reach it through the menu bar, as in Safari)
            let chars: *mut objc2_foundation::NSString = msg_send![ev, charactersIgnoringModifiers];
            let c = if chars.is_null() { String::new() } else { (*chars).to_string().to_lowercase() };
            let shift = flags & SHIFT != 0;
            let s = match (c.as_str(), shift) { ("a", false) => sel!(selectAll:), ("c", false) => sel!(copy:), ("v", false) => sel!(paste:), ("x", false) => sel!(cut:), ("z", false) => sel!(undo:), ("z", true) => sel!(redo:), _ => return ev };
            let _: bool = msg_send![fr, tryToPerform: s, with: std::ptr::null::<AnyObject>()];
            std::ptr::null_mut()
        });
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
