//! Dragging files out of Tern's window (0.9.1), as from Finder and VS Code: a row of the file tree (or several selected
//! rows, or a file tab) dragged past the window's edge becomes a real macOS drag. While it stays inside the window it
//! is Tern's own drag, as before (rows move into folders, tabs reorder).
//! - This Mac's files: file URLs (public.file-url). Finder, the Desktop, Mail or any app copies them; with ⌘ held
//!   Finder moves them (Finder's own rule), and the tree follows.
//! - Another machine's files (a remote project): file promises (NSFilePromiseProvider, as Safari and Mail do). Finder
//!   names the place; the files then come from the other machine into it (core/downloads.rs), folders whole, with
//!   progress under the tree and a message when they are there.
//! - The picture under the pointer: each file's icon and name; macOS adds the count for several.
//! The AppKit part is thin (`mac`); what goes on the pasteboard is decided in `plan`, which the tests check.
use serde_json::json;
use std::sync::Mutex;

/// What a drag out of the window carries.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// this Mac's files and folders: file URLs
    Files(Vec<String>),
    /// another machine's: one promise each (its path there, the name Finder gets, its type)
    Promises(Vec<Promise>),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Promise { pub src: String, pub name: String, pub uti: &'static str }

/// The pasteboard of a drag of these rows ((path, is a folder)): file URLs for this Mac's, promises for another
/// machine's (a project is on one machine, so they are never mixed; another machine's win if they were).
pub fn plan(items: &[(String, bool)]) -> Option<Out> {
    let items: Vec<&(String, bool)> = items.iter().filter(|(p, _)| !p.is_empty() && p != crate::ui::files::NEW_ROW).collect();
    if items.is_empty() { return None }
    let remote: Vec<&&(String, bool)> = items.iter().filter(|(p, _)| crate::core::remote::is_remote(p)).collect();
    if remote.is_empty() { return Some(Out::Files(items.iter().map(|(p, _)| p.clone()).collect())) }
    Some(Out::Promises(remote.iter().map(|(p, d)| Promise { src: p.clone(), name: crate::core::downloads::promise_name(p), uti: if *d { "public.folder" } else { "public.data" } }).collect()))
}

/// The drag operations offered: inside Tern anything; outside a copy, a move with ⌘ held (Finder moves then); another
/// machine's files only ever copy (a promise is a copy).
pub fn mask(inside_app: bool, cmd: bool, promises: bool) -> (bool, bool) {
    // (copy, move)
    if promises { return (true, false) }
    if inside_app { return (true, true) }
    if cmd { (false, true) } else { (true, false) }
}

/// This Mac's files of the drag running now (a drop of them back on Tern's tree is a move inside the tree, as before).
static OWN: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Drags begun in tests (no window of the Mac may open there).
#[cfg(test)] pub static STARTED: Mutex<Vec<Out>> = Mutex::new(Vec::new());

/// Are these dropped paths the ones Tern itself is dragging out now?
pub fn is_own(paths: &[String]) -> bool {
    let own = OWN.lock().unwrap();
    !own.is_empty() && paths.len() == own.len() && paths.iter().all(|p| own.iter().any(|o| o == p || std::fs::canonicalize(o).ok() == std::fs::canonicalize(p).ok()))
}

/// The pointer left the window during a drag of these rows: the macOS drag starts (Tern's own drag ends). False when
/// it could not (the drag then stays Tern's own).
pub fn start(items: Vec<(String, bool)>, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) -> bool {
    let Some(out) = plan(&items) else { return false };
    #[cfg(test)] let begun = { STARTED.lock().unwrap().push(out.clone()); true };
    #[cfg(all(target_os = "macos", not(test)))] let begun = mac::begin(&out, window);
    #[cfg(all(not(target_os = "macos"), not(test)))] let begun = false;
    if !begun { return false }
    *OWN.lock().unwrap() = match &out { Out::Files(v) => v.clone(), Out::Promises(_) => vec![] };
    cx.stop_active_drag(window);
    true
}

/// The macOS drag ended: Finder moved this Mac's files (⌘): the tree lets go of them.
pub fn ended(moved: bool) {
    let paths = std::mem::take(&mut *OWN.lock().unwrap());
    if moved && !paths.is_empty() { crate::core::remote::emit_db("files\u{1}dragged".into(), Ok(json!({"paths": paths, "mv": true}))); }
}

/// Finder took the promise of `src` and named `to`: the file or folder comes there (on the caller's thread: AppKit's
/// queue for promises, never the window's), with progress and a message in Tern.
pub fn fulfil(src: &str, to: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let name = crate::core::xfer::base(src);
    let what = format!("Downloading {name}");
    let r = crate::core::downloads::fulfil_promise(src, to, &|d, t| crate::core::remote::emit_db("files\u{1}progress".into(), Ok(json!({"what": what, "f": d as f64 / t.max(1) as f64}))));
    let dir = to.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
    crate::core::remote::emit_db("files\u{1}downloaded".into(), r.as_ref().map(|p| json!({"paths": [p.to_string_lossy()], "dir": dir})).map_err(|e| format!("Could not download {name}: {e}")));
    r
}

#[cfg(all(target_os = "macos", not(test)))]
mod mac {
    use super::Out;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, AnyThread, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSApplication, NSBezierPath, NSColor, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEventModifierFlags, NSEventType, NSFilePromiseProvider, NSFilePromiseProviderDelegate, NSFont, NSFontAttributeName, NSForegroundColorAttributeName, NSImage, NSPasteboardWriting, NSStringDrawing, NSView, NSWorkspace};
    use objc2_foundation::{NSArray, NSDictionary, NSError, NSOperationQueue, NSPoint, NSRect, NSSize, NSString, NSURL};
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// The drag running now carries promises (only a copy is offered then).
    static PROMISES: AtomicBool = AtomicBool::new(false);

    define_class!(
        #[unsafe(super(objc2_foundation::NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "TernDragOutSource"]
        struct Source;
        unsafe impl NSObjectProtocol for Source {}
        unsafe impl NSDraggingSource for Source {
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn mask(&self, _session: &NSDraggingSession, context: NSDraggingContext) -> NSDragOperation {
                let cmd = NSEvent_flags().contains(NSEventModifierFlags::Command);
                let (copy, mv) = super::mask(context == NSDraggingContext::WithinApplication, cmd, PROMISES.load(Ordering::Relaxed));
                let mut op = NSDragOperation::None;
                if copy { op |= NSDragOperation::Copy; }
                // Finder moves on Generic (⌘ narrows a drag to it)
                if mv { op |= NSDragOperation::Move | NSDragOperation::Generic; }
                op
            }
            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            fn ended(&self, _session: &NSDraggingSession, _at: NSPoint, op: NSDragOperation) {
                let moved = !PROMISES.load(Ordering::Relaxed) && (op.contains(NSDragOperation::Move) || op.contains(NSDragOperation::Generic));
                PROMISES.store(false, Ordering::Relaxed);
                super::ended(moved);
            }
        }
    );

    #[allow(non_snake_case)]
    fn NSEvent_flags() -> NSEventModifierFlags { objc2_app_kit::NSEvent::modifierFlags_class() }

    define_class!(
        #[unsafe(super(objc2_foundation::NSObject))]
        #[name = "TernDragOutPromises"]
        struct Promises;
        unsafe impl NSObjectProtocol for Promises {}
        unsafe impl NSFilePromiseProviderDelegate for Promises {
            #[unsafe(method_id(filePromiseProvider:fileNameForType:))]
            fn name(&self, p: &NSFilePromiseProvider, _ty: &NSString) -> Retained<NSString> {
                NSString::from_str(&crate::core::downloads::promise_name(&src_of(p)))
            }
            #[unsafe(method(filePromiseProvider:writePromiseToURL:completionHandler:))]
            fn write(&self, p: &NSFilePromiseProvider, url: &NSURL, done: &block2::DynBlock<dyn Fn(*mut NSError)>) {
                // on the queue below (not the window's thread): the download runs here, Finder waits for `done`
                let src = src_of(p);
                let r = match url.to_file_path() { Some(to) => super::fulfil(&src, &to).map(|_| ()), None => Err("Finder named no file".into()) };
                match r {
                    Ok(()) => done.call((std::ptr::null_mut(),)),
                    Err(e) => {
                        let key = objc2_foundation::NSError::NSLocalizedDescriptionKey();
                        let msg = NSString::from_str(&e);
                        let info = NSDictionary::<objc2_foundation::NSErrorUserInfoKey, AnyObject>::from_slices(&[key], &[AsRef::<AnyObject>::as_ref(&*msg)]);
                        let err = unsafe { NSError::errorWithDomain_code_userInfo(objc2_foundation::NSCocoaErrorDomain, 512, Some(&info)) };
                        done.call((Retained::as_ptr(&err) as *mut NSError,));
                    }
                }
            }
            #[unsafe(method_id(operationQueueForFilePromiseProvider:))]
            fn queue(&self, _p: &NSFilePromiseProvider) -> Retained<NSOperationQueue> {
                let q = NSOperationQueue::new();
                q.setQualityOfService(objc2_foundation::NSQualityOfService::UserInitiated);
                q
            }
        }
    );
    fn src_of(p: &NSFilePromiseProvider) -> String {
        p.userInfo().and_then(|o| o.downcast::<NSString>().ok()).map(|s| s.to_string()).unwrap_or_default()
    }

    thread_local! {
        /// The drag's source and the promises' delegate live as long as Tern (AppKit keeps only weak references).
        static KEEP: RefCell<Option<(Retained<Source>, Retained<Promises>)>> = const { RefCell::new(None) };
    }
    fn keep(mtm: MainThreadMarker) -> (Retained<Source>, Retained<Promises>) {
        KEEP.with(|k| k.borrow_mut().get_or_insert_with(|| {
            let s: Retained<Source> = unsafe { msg_send![Source::alloc(mtm), init] };
            let p: Retained<Promises> = unsafe { msg_send![Promises::alloc(), init] };
            (s, p)
        }).clone())
    }

    /// A file's icon (this Mac's: its own; another machine's: by its kind) and its name beside it, as Finder's list shows a
    /// dragged file.
    fn picture(path: &str, dir: bool, remote: bool) -> Retained<NSImage> {
        let ws = NSWorkspace::sharedWorkspace();
        #[allow(deprecated)]
        let icon = if !remote { ws.iconForFile(&NSString::from_str(path)) } else if dir { ws.iconForFileType(&NSString::from_str("public.folder")) } else {
            let ext = crate::core::xfer::base(path).rsplit_once('.').map(|x| x.1.to_string()).unwrap_or_default();
            ws.iconForFileType(&NSString::from_str(if ext.is_empty() { "public.data" } else { &ext }))
        };
        let mut name = crate::core::xfer::base(path);
        if name.chars().count() > 48 { name = format!("{}…", name.chars().take(47).collect::<String>()); }
        let label = NSString::from_str(&name);
        let font = NSFont::systemFontOfSize(12.);
        let white = NSColor::whiteColor();
        let attrs = unsafe { NSDictionary::<objc2_foundation::NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName], &[AsRef::<AnyObject>::as_ref(&*font), AsRef::<AnyObject>::as_ref(&*white)]) };
        let tsize = unsafe { label.sizeWithAttributes(Some(&attrs)) };
        let (icon_w, h) = (24., 24.);
        let size = NSSize::new(icon_w + 4. + tsize.width + 12., h);
        let block = block2::RcBlock::new(move |_r: NSRect| -> objc2::runtime::Bool {
            icon.drawInRect(NSRect::new(NSPoint::new(0., 0.), NSSize::new(icon_w, h)));
            let pill = NSRect::new(NSPoint::new(icon_w + 4., (h - tsize.height - 4.) / 2.), NSSize::new(tsize.width + 12., tsize.height + 4.));
            NSColor::selectedContentBackgroundColor().setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(pill, 5., 5.).fill();
            unsafe { label.drawAtPoint_withAttributes(NSPoint::new(pill.origin.x + 6., pill.origin.y + 2.), Some(&attrs)); }
            objc2::runtime::Bool::YES
        });
        NSImage::imageWithSize_flipped_drawingHandler(size, false, &block)
    }

    /// Start the macOS drag from Tern's view, at the pointer, for what `plan` decided.
    pub fn begin(out: &Out, window: &gpui_kit::Window) -> bool {
        use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Some(mtm) = MainThreadMarker::new() else { return false };
        let Ok(handle) = HasWindowHandle::window_handle(window) else { return false };
        let RawWindowHandle::AppKit(h) = handle.as_raw() else { return false };
        let view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
        // the mouse event being handled (AppKit throws for anything else: then the drag stays Tern's own)
        let Some(ev) = NSApplication::sharedApplication(mtm).currentEvent() else { return false };
        if !matches!(ev.r#type(), NSEventType::LeftMouseDragged | NSEventType::LeftMouseDown) { return false }
        if ev.window(mtm).map(|w| Retained::as_ptr(&w)) != view.window().map(|w| Retained::as_ptr(&w)) { return false }
        let at = ev.locationInWindow();
        let (source, promises) = keep(mtm);
        let mut items: Vec<Retained<NSDraggingItem>> = vec![];
        let add = |i: usize, writer: &ProtocolObject<dyn NSPasteboardWriting>, pic: Retained<NSImage>, items: &mut Vec<Retained<NSDraggingItem>>| {
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            let s = pic.size();
            // under the pointer, one below the other (macOS gathers them and shows how many)
            let frame = NSRect::new(NSPoint::new(at.x - 12., at.y - 12. - i as f64 * (s.height + 2.)), s);
            unsafe { item.setDraggingFrame_contents(frame, Some(AsRef::<AnyObject>::as_ref(&*pic))); }
            items.push(item);
        };
        match out {
            Out::Files(paths) => {
                PROMISES.store(false, std::sync::atomic::Ordering::Relaxed);
                for (i, p) in paths.iter().enumerate() {
                    let is_dir = std::path::Path::new(p).is_dir();
                    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(p), is_dir);
                    // the icons of a few are looked up; many get their kind's (Launch Services can be slow)
                    let pic = picture(p, is_dir, i >= 20);
                    add(i, ProtocolObject::from_ref(&*url), pic, &mut items);
                }
            }
            Out::Promises(ps) => {
                PROMISES.store(true, std::sync::atomic::Ordering::Relaxed);
                for (i, p) in ps.iter().enumerate() {
                    let prov = NSFilePromiseProvider::initWithFileType_delegate(NSFilePromiseProvider::alloc(), &NSString::from_str(p.uti), ProtocolObject::from_ref(&*promises));
                    let src = NSString::from_str(&p.src);
                    unsafe { prov.setUserInfo(Some(AsRef::<AnyObject>::as_ref(&*src))); }
                    add(i, ProtocolObject::from_ref(&*prov), picture(&p.name, p.uti == "public.folder", true), &mut items);
                }
            }
        }
        if items.is_empty() { return false }
        let arr = NSArray::from_retained_slice(&items);
        let session = view.beginDraggingSessionWithItems_event_source(&arr, &ev, ProtocolObject::from_ref(&*source));
        session.setAnimatesToStartingPositionsOnCancelOrFail(true);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn this_macs_files_go_as_files_and_another_machines_as_promises() {
        assert_eq!(plan(&[]), None);
        assert_eq!(plan(&[("/p/a.txt".into(), false), ("/p/src".into(), true)]), Some(Out::Files(vec!["/p/a.txt".into(), "/p/src".into()])));
        let r = crate::core::remote::join("MAC1", "/srv/shop/logo.png"); let d = crate::core::remote::join("MAC1", "/srv/shop/assets");
        assert_eq!(plan(&[(r.clone(), false), (d.clone(), true)]), Some(Out::Promises(vec![
            Promise { src: r, name: "logo.png".into(), uti: "public.data" },
            Promise { src: d, name: "assets".into(), uti: "public.folder" }])));
        // a copy outside by default, a move with ⌘ (Finder's rule); promises only copy; inside Tern both
        assert_eq!(mask(false, false, false), (true, false));
        assert_eq!(mask(false, true, false), (false, true));
        assert_eq!(mask(false, true, true), (true, false));
        assert_eq!(mask(true, false, false), (true, true));
    }
}
