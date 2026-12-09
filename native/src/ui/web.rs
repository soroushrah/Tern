//! WebKit only where Tern needs a browser engine, created on demand: Mermaid diagrams (rendered to SVG, then drawn
//! natively), HTML previews (a snapshot inline; "Open larger" opens a live window). Nothing is loaded until used.
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{NSBackingStoreType, NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSDictionary, NSError, NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::{WKContentWorld, WKSnapshotConfiguration, WKWebView, WKWebViewConfiguration};
use std::cell::RefCell;

thread_local! {
    static WINDOWS: RefCell<Vec<Retained<NSWindow>>> = const { RefCell::new(Vec::new()) };
    static MERMAID: RefCell<Option<Retained<WKWebView>>> = const { RefCell::new(None) };
    static SNAP: RefCell<Vec<Retained<WKWebView>>> = const { RefCell::new(Vec::new()) };
    static MERMAID_USED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }
/// The diagram engine goes away after a minute without diagrams (its web process gives back its memory).
fn release_mermaid_later() {
    later(65., || { if now() - MERMAID_USED.with(|u| u.get()) >= 60 { MERMAID.with(|m| m.borrow_mut().take()); } });
}
const MERMAID_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mermaid.js.gz"));

fn mtm() -> Option<MainThreadMarker> { MainThreadMarker::new() }
fn rect(w: f64, h: f64) -> NSRect { NSRect::new(NSPoint::new(0., 0.), NSSize::new(w, h)) }
fn webview(mtm: MainThreadMarker, w: f64, h: f64) -> Retained<WKWebView> {
    unsafe { let cfg = WKWebViewConfiguration::new(mtm); cfg.setWebsiteDataStore(&objc2_web_kit::WKWebsiteDataStore::nonPersistentDataStore(mtm)); WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), rect(w, h), &cfg) }
}

/// A live page in its own window (HTML / SVG / a diagram larger). Closing the window frees it.
pub fn open_window(title: &str, html: &str) {
    let Some(mtm) = mtm() else { return };
    unsafe {
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable | NSWindowStyleMask::Miniaturizable;
        let win = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect(1000., 720.), style, NSBackingStoreType::Buffered, false);
        win.setReleasedWhenClosed(false);
        win.setTitle(&NSString::from_str(title));
        let wv = webview(mtm, 1000., 720.);
        wv.loadHTMLString_baseURL(&NSString::from_str(html), None);
        win.setContentView(Some(&wv));
        win.center();
        win.makeKeyAndOrderFront(None);
        WINDOWS.with(|w| { let mut w = w.borrow_mut(); w.retain(|x| x.isVisible()); w.push(win); });
    }
}

/// Run after `secs` on the main thread.
fn later(secs: f64, f: impl FnOnce() + 'static) {
    let f = RefCell::new(Some(f));
    let b = RcBlock::new(move |_t: std::ptr::NonNull<objc2_foundation::NSTimer>| { if let Some(f) = f.borrow_mut().take() { f() } });
    unsafe { let _ = objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(secs, false, &b); }
}
/// callAsyncJavaScript, retried while the page is still loading (a load in progress drops the call).
fn call_async(wv: &WKWebView, body: &str, args: &[(&str, &str)], done: impl FnOnce(Result<String, String>) + 'static) {
    call_async_n(wv.retain(), body.to_string(), args.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), Box::new(done), 0);
}
fn call_async_n(wv: Retained<WKWebView>, body: String, args: Vec<(String, String)>, done: Box<dyn FnOnce(Result<String, String>)>, tries: u32) {
    if unsafe { wv.isLoading() } && tries < 100 { later(0.05, move || call_async_n(wv, body, args, done, tries + 1)); return }
    let (wv2, body2, args2) = (wv.clone(), body.clone(), args.clone());
    let wrapped = move |r: Result<String, String>| match r {
        Err(e) if e.contains("no longer reachable") && tries < 100 => later(0.1, move || call_async_n(wv2, body2, args2, done, tries + 1)),
        r => done(r),
    };
    let args_ref: Vec<(&str, &str)> = args.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    call_once(&wv, &body, &args_ref, wrapped);
}
fn call_once(wv: &WKWebView, body: &str, args: &[(&str, &str)], done: impl FnOnce(Result<String, String>) + 'static) {
    let Some(mtm) = mtm() else { return };
    let done = RefCell::new(Some(done));
    let block = RcBlock::new(move |res: *mut AnyObject, err: *mut NSError| {
        let Some(f) = done.borrow_mut().take() else { return };
        if !err.is_null() { let e = unsafe { &*err }; let info = e.userInfo(); let msg = info.objectForKey(&NSString::from_str("WKJavaScriptExceptionMessage")).and_then(|o| o.downcast::<NSString>().ok()).map(|s| s.to_string()).unwrap_or_else(|| e.localizedDescription().to_string()); if std::env::var("TERN_DEBUG").is_ok() { eprintln!("JS error: {msg}"); } f(Err(msg)); return }
        if res.is_null() { f(Ok(String::new())); return }
        let obj = unsafe { &*res };
        let s = if let Some(ns) = obj.downcast_ref::<NSString>() { ns.to_string() } else { String::new() };
        f(Ok(s));
    });
    let keys: Vec<Retained<NSString>> = args.iter().map(|(k, _)| NSString::from_str(k)).collect();
    let vals: Vec<Retained<NSString>> = args.iter().map(|(_, v)| NSString::from_str(v)).collect();
    let kr: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let vr: Vec<&AnyObject> = vals.iter().map(|v| -> &AnyObject { v }).collect();
    let dict = NSDictionary::from_slices(&kr, &vr);
    unsafe { wv.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(&NSString::from_str(body), Some(&dict), None, &WKContentWorld::pageWorld(mtm), Some(&block)); }
}

/// Mermaid → SVG (labels as SVG text, so the native renderer draws them).
pub fn render_mermaid(code: &str, dark: bool, done: impl FnOnce(Result<String, String>) + 'static) {
    let Some(mtm) = mtm() else { done(Err("not on the main thread".into())); return };
    let wv = MERMAID.with(|m| m.borrow_mut().get_or_insert_with(|| {
        let wv = webview(mtm, 1200., 900.);
        let mut js = String::new(); let _ = std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(MERMAID_GZ), &mut js);
        let html = format!("<!doctype html><html><head><meta charset=utf-8></head><body><script>{js}</script></body></html>");
        unsafe { wv.loadHTMLString_baseURL(&NSString::from_str(&html), None); }
        wv
    }).clone());
    let body = format!("await new Promise(r=>{{const t=()=>window.mermaid?r():setTimeout(t,20);t()}});
        mermaid.initialize({{startOnLoad:false,theme:'{}',securityLevel:'strict',fontFamily:'Inter, system-ui, sans-serif',htmlLabels:false,flowchart:{{htmlLabels:false}},class:{{htmlLabels:false}}}});
        window.__n=(window.__n||0)+1; const r=await mermaid.render('m'+window.__n, code); return r.svg;", if dark { "dark" } else { "default" });
    MERMAID_USED.with(|u| u.set(now())); release_mermaid_later();
    call_async(&wv, &body, &[("code", code)], done);
}

/// Preview a file Claude wrote or read (Rich.tsx FilePreview): pages and SVG run, images show, text is shown as is.
pub fn preview_file(path: &str) {
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let html = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" => match crate::ui::chat::rows::image_file(std::path::Path::new(path)) { Some(u) => format!("<body style='margin:0;display:grid;place-items:center;min-height:100vh;background:#14171c'><img src='{u}' style='max-width:100%'>"), None => return },
        "svg" => format!("<body style='margin:0;display:grid;place-items:center;min-height:100vh;background:#fff'>{}", std::fs::read_to_string(path).unwrap_or_default()),
        "html" | "htm" => std::fs::read_to_string(path).unwrap_or_default(),
        _ => format!("<pre style='font:13px ui-monospace,Menlo;white-space:pre-wrap;padding:16px'>{}</pre>", esc(&std::fs::read_to_string(path).unwrap_or("(could not read the file)".into()))),
    };
    open_window(&name, &html);
}

/// A picture of an HTML page (for the inline preview): PNG bytes.
pub fn snapshot_html(html: &str, w: f64, h: f64, done: impl FnOnce(Result<Vec<u8>, String>) + 'static) {
    let Some(mtm) = mtm() else { done(Err("not on the main thread".into())); return };
    let wv = webview(mtm, w, h);
    unsafe { wv.loadHTMLString_baseURL(&NSString::from_str(html), None); }
    SNAP.with(|s| s.borrow_mut().push(wv.clone()));
    let wv2 = wv.clone();
    call_async(&wv, "await new Promise(r=>document.readyState==='complete'?r():addEventListener('load',()=>r()));await new Promise(r=>setTimeout(r,150));return 'ok'", &[], move |r| {
        if let Err(e) = r { done(Err(e)); return }
        let done = RefCell::new(Some(done)); let wv3 = wv2.clone();
        let block = RcBlock::new(move |img: *mut NSImage, err: *mut NSError| {
            let Some(f) = done.borrow_mut().take() else { return };
            SNAP.with(|s| s.borrow_mut().retain(|x| !std::ptr::eq(&**x, &*wv3)));
            if img.is_null() || !err.is_null() { f(Err("could not draw the page".into())); return }
            let img = unsafe { &*img };
            let png = unsafe { img.TIFFRepresentation() }.and_then(|tiff| unsafe { NSBitmapImageRep::imageRepWithData(&tiff) }).and_then(|rep| unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) });
            match png { Some(d) => f(Ok(d.to_vec())), None => f(Err("could not encode the picture".into())) }
        });
        unsafe { let cfg = WKSnapshotConfiguration::new(mtm); wv2.takeSnapshotWithConfiguration_completionHandler(Some(&cfg), &block); }
    });
}
