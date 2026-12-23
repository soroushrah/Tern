//! Developer only (feature `measure`, never in a release): what Tern costs while something runs, in the real app window.
//!
//! `scripts/measure-redraw.sh` starts Tern on its own state in a temp folder with `TERN_MEASURE=<file>`. For each
//! scenario this types into the open file (and the chat's box) with real AppKit key events, posted to Tern's own queue
//! from another thread, and writes one JSON line: processor time, frames drawn, and the time from each key press (when
//! it was posted, so waiting behind a busy window counts) to the end of the first frame shown after Tern handled it.
use crate::ui::shell::Workspace;
use gpui_component::input::InputEvent;
use gpui_kit::profiler::{FrameEvent, FrameTimingCollector};
use gpui_kit::{Context, Window};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// When each key was posted, and when Tern's text box had it.
#[derive(Default)]
struct Keys { posted: Vec<Instant>, handled: Vec<Instant> }

fn rusage() -> (f64, u64) {
    let mut r: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    unsafe { libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, &mut r as *mut _ as *mut libc::rusage_info_t); }
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u); }
    (cpu(&u), r.ri_logical_writes)
}
fn cpu(u: &libc::rusage) -> f64 { let s = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6; s(u.ru_utime) + s(u.ru_stime) }
/// Processor time of the programs Tern started and that ended (what it asks the system again and again costs too).
fn children_cpu() -> f64 { let mut u: libc::rusage = unsafe { std::mem::zeroed() }; unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, &mut u); } cpu(&u) }
fn thread_cpu() -> f64 { let mut t: libc::timespec = unsafe { std::mem::zeroed() }; unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t); } t.tv_sec as f64 + t.tv_nsec as f64 / 1e9 }

/// Tern's window (an NSWindow), shown without taking the keyboard from whoever is using this computer.
fn show_window() -> usize {
    use objc2::{class, msg_send, runtime::AnyObject};
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let list: *mut AnyObject = msg_send![app, windows]; let n: usize = msg_send![list, count];
        for i in 0..n { let w: *mut AnyObject = msg_send![list, objectAtIndex: i]; let main: bool = msg_send![w, canBecomeMainWindow]; if main {
            // at its full size, but only a strip of it on the screen's edge (on every Space, over a full-screen app
            // too, deaf to the mouse): macOS counts it as seen and it draws in full, and it is in no one's way
            let _: bool = msg_send![app, setActivationPolicy: 1isize];
            let _: () = msg_send![w, setCollectionBehavior: (1usize | 1 << 4 | 1 << 8)];
            let _: () = msg_send![w, setLevel: 3isize];
            let _: () = msg_send![w, setIgnoresMouseEvents: true];
            let _: () = msg_send![w, orderFrontRegardless];
            crate::ui::desk::measure_place(w as usize);
            return w as usize
        } }
        0
    }
}
/// The window goes off the screen, or comes back.
fn order(win: usize, front: bool) { use objc2::{msg_send, runtime::AnyObject}; if win == 0 { return } let w = win as *mut AnyObject; unsafe { if front { let _: () = msg_send![w, orderFrontRegardless]; } else { let _: () = msg_send![w, orderOut: std::ptr::null::<AnyObject>()]; } } }
/// Some of the window can be seen (macOS asks a fully covered one for no frames).
fn visible(win: usize) -> bool { use objc2::{msg_send, runtime::AnyObject}; if win == 0 { return false } let o: usize = unsafe { msg_send![win as *mut AnyObject, occlusionState] }; o & 2 != 0 }
/// One key press (the letter "x", then backspace the next time), queued for the main thread as a real AppKit event of
/// window `win`, from another thread: it waits behind whatever the main thread is doing, as a person's key does.
fn post_key(win: usize, back: bool) {
    use objc2::{class, msg_send, runtime::AnyObject, sel};
    let (chars, code): (&str, u16) = if back { ("\u{7f}", 51) } else { ("x", 7) };
    let s = objc2_foundation::NSString::from_str(chars);
    let zero = objc2_foundation::NSPoint { x: 0., y: 0. };
    unsafe {
        let info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
        let win = win as *mut AnyObject; let num: isize = msg_send![win, windowNumber];
        for ty in [10usize, 11] { // key down, key up
            let up: f64 = msg_send![info, systemUptime];
            let ev: *mut AnyObject = msg_send![class!(NSEvent), keyEventWithType: ty, location: zero, modifierFlags: 0usize, timestamp: up, windowNumber: num, context: std::ptr::null_mut::<AnyObject>(), characters: &*s, charactersIgnoringModifiers: &*s, isARepeat: false, keyCode: code];
            let _: () = msg_send![win, performSelectorOnMainThread: sel!(sendEvent:), withObject: ev, waitUntilDone: false];
        }
    }
}
fn pct(v: &mut [f64], p: f64) -> f64 { if v.is_empty() { return -1. } v.sort_by(|a, b| a.total_cmp(b)); v[((v.len() - 1) as f64 * p).round() as usize] }

impl Workspace {
    pub fn measure_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(out) = std::env::var_os("TERN_MEASURE") else { return };
        let secs: u64 = std::env::var("TERN_MEASURE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
        let only = std::env::var("TERN_MEASURE_ONLY").unwrap_or_default();
        let version = std::env::var("TERN_MEASURE_NAME").unwrap_or_default();
        gpui_kit::profiler::set_trace_enabled(true);
        let keys: Arc<Mutex<Keys>> = Default::default();
        cx.spawn_in(window, async move |w, cx| {
            // (a clock of its own: Tern's timers may wait behind its background work, which is one of the things measured)
            let wait = |_: &mut gpui_kit::AsyncWindowContext, ms: u64| { let (tx, rx) = futures::channel::oneshot::channel::<()>(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(ms)); let _ = tx.send(()); }); async move { let _ = rx.await; } };
            wait(cx, 6000).await; // the project's file index, git, highlighting
            let win = cx.update(|_, _| show_window()).unwrap_or(0); wait(cx, 1000).await;
            // what a key went into says when Tern had it
            let k2 = keys.clone();
            let _ = w.update_in(cx, |w, _, cx| {
                if let Some(d) = w.project().and_then(|p| p.active.clone()).and_then(|p| w.editors.docs.get(&p)) { let k = k2.clone(); cx.subscribe(&d.state.clone(), move |_, _, ev: &InputEvent, _| if matches!(ev, InputEvent::Change) { k.lock().unwrap().handled.push(Instant::now()); }).detach(); }
                if let Some(u) = w.panes_ui.values().next() { let k = k2.clone(); cx.subscribe(&u.input.clone(), move |_, _, ev: &InputEvent, _| if matches!(ev, InputEvent::Change) { k.lock().unwrap().handled.push(Instant::now()); }).detach(); }
            });
            let sid = w.read_with(cx, |w, _| w.project().and_then(|p| p.active_session.clone())).ok().flatten().unwrap_or_default();
            // (scenario, where the keys go, what runs in a terminal tab, Claude works)
            let server = "i=0; while :; do i=$((i+1)); echo \"[$(date +%T)] GET /api/items/$i 200 in 12ms\"; sleep 0.05; done";
            // (name, where the keys go, what starts in a terminal tab, Claude works, seconds before measuring, seconds measured, the tab stays for the next one)
            let list: Vec<(&str, &str, Option<&str>, bool, u64, u64, bool)> = vec![
                ("idle", "editor", None, false, 1, secs, false),
                // (a chat of 66 long turns is at the side in all of them; here the letters go to it)
                ("idle, typing in the chat", "chat", None, false, 1, secs, false),
                // (hands off: what Tern costs by itself; in the others someone types about seven keys a second)
                ("idle, no typing", "none", None, false, 3, secs, false),
                ("silent running tab, no typing", "none", Some("sleep 600"), false, 3, secs, false),
                ("silent running tab", "editor", Some("sleep 600"), false, 2, secs, true),
                ("silent running tab, typing in the chat", "chat", None, false, 0, secs, true),
                ("silent running tab, after 40 s", "editor", None, false, 38u64.saturating_sub(secs * 2), secs, false),
                ("after it is closed", "editor", None, false, 0, 15, false), // (at once: how long the slowness stays)
                ("dev server printing", "editor", Some(server), false, 2, secs, false),
                ("Claude working", "editor", None, true, 2, secs, false),
                ("Claude working, typing in the chat", "chat", None, true, 2, secs, false),
                ("all three", "editor", Some(server), true, 2, secs, false),
                // (as a minimized or fully covered one: macOS asks it for no frames)
                ("all three, window hidden", "nothing", Some(server), true, 2, secs, false),
            ];
            let mut tab: Option<String> = None;
            for (name, target, cmd, claude, before, secs, keep) in list {
                if !only.is_empty() && !only.split(';').any(|o| o == name) { continue }
                let new = w.update_in(cx, |w, window, cx| {
                    let tab = cmd.map(|c| w.run_in_terminal_at("Measure", c, &w.project().map(|p| p.root.clone()).unwrap_or_default(), cx));
                    let f = if target == "chat" { w.panes_ui.get(&sid).map(|u| gpui_kit::Focusable::focus_handle(u.input.read(cx), cx)) } else { w.project().and_then(|p| p.active.clone()).and_then(|p| w.editors.docs.get(&p)).map(|d| gpui_kit::Focusable::focus_handle(d.state.read(cx), cx)) };
                    if let Some(f) = f { window.focus(&f, cx); }
                    if claude { if let Some(s) = w.sess_mut(&sid) { s.convo.status = crate::core::session::Status::Working; s.convo.turn_t0 = Some(crate::core::claude::now_ms()); } let _ = w.tx.unbounded_send((sid.clone(), crate::core::engine::EngineEv::Line(r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"text"}}}"#.into()))); }
                    cx.notify(); tab
                }).ok().flatten();
                if new.is_some() { tab = new; }
                // Claude's answer, 30 pieces a second
                let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
                if claude { if let Ok(tx) = w.read_with(cx, |w, _| w.tx.clone()) { let (s2, sid) = (stop.clone(), sid.clone()); std::thread::spawn(move || { let mut n = 0; while !s2.load(std::sync::atomic::Ordering::Relaxed) { n += 1; let t = if n % 40 == 0 { "\\n\\n".to_string() } else { format!("word{n} of the answer ") }; let _ = tx.unbounded_send((sid.clone(), crate::core::engine::EngineEv::Line(format!(r#"{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"{t}"}}}}}}"#)))); std::thread::sleep(Duration::from_millis(33)); } }); } }
                let hide = target == "nothing"; let types = !hide && target != "none"; if hide { let _ = cx.update(|_, _| order(win, false)); }
                if before > 0 { wait(cx, before * 1000).await; }
                *keys.lock().unwrap() = Keys::default();
                let mut frames = FrameTimingCollector::new();
                let (c0, d0) = rusage(); let ch0 = children_cpu(); let m0 = cx.update(|_, _| thread_cpu()).unwrap_or(0.); let _ = built_take(); let t0 = Instant::now();
                let (s2, k) = (stop.clone(), keys.clone());
                let typist = std::thread::spawn(move || { let mut i = 0u64; while types && t0.elapsed() < Duration::from_secs(secs) { k.lock().unwrap().posted.push(Instant::now()); post_key(win, i % 2 == 1); i += 1; std::thread::sleep(Duration::from_millis(110 + (i * 37) % 45)); } let _ = s2; });
                wait(cx, secs * 1000).await;
                let (c1, d1) = rusage(); let ch1 = children_cpu(); let m1 = cx.update(|_, _| thread_cpu()).unwrap_or(0.); let wall = t0.elapsed().as_secs_f64();
                let _ = typist.join(); wait(cx, 300).await;
                // frames of this window
                let evs = frames.collect_unseen();
                let mut draws: Vec<(Instant, Instant)> = vec![]; let mut shown: Vec<(Instant, Instant)> = vec![];
                for e in &evs { match e { FrameEvent::Draw(d) => draws.push((d.draw_start, d.draw_end)), FrameEvent::Present(p) => shown.push((p.present_start, p.present_end)) } }
                let k = std::mem::take(&mut *keys.lock().unwrap());
                let mut lat: Vec<f64> = vec![]; let mut late: Vec<(f64, f64)> = vec![];
                for (p, h) in k.posted.iter().zip(&k.handled) {
                    let Some(d) = draws.iter().find(|d| d.0 >= *h) else { continue };
                    let Some(s) = shown.iter().find(|s| s.0 >= d.1) else { continue };
                    let ms = s.1.duration_since(*p).as_secs_f64() * 1000.; lat.push(ms); late.push((p.duration_since(t0).as_secs_f64(), ms));
                }
                // second by second: the median key of each second (the slowness after a task is closed)
                let by_s: Vec<f64> = (0..secs).map(|s| { let mut v: Vec<f64> = late.iter().filter(|x| x.0 >= s as f64 && x.0 < s as f64 + 1.).map(|x| x.1).collect(); (pct(&mut v, 0.5) * 10.).round() / 10. }).collect();
                let mut dms: Vec<f64> = draws.iter().filter(|d| d.0 < t0 + Duration::from_secs(secs)).map(|d| d.1.duration_since(d.0).as_secs_f64() * 1000.).collect();
                let seen = cx.update(|_, _| visible(win)).unwrap_or(false);
                let r1 = |x: f64| (x * 10.).round() / 10.;
                let line = serde_json::json!({ "tern": version, "scenario": name, "visible": seen, "secs": secs, "cpu_pct": r1((c1 - c0) / wall * 100.), "children_cpu_pct": r1((ch1 - ch0) / wall * 100.), "main_thread_pct": r1((m1 - m0) / wall * 100.), "draws_per_s": r1(dms.len() as f64 / wall), "presents_per_s": r1(shown.len() as f64 / wall), "draw_ms_p50": r1(pct(&mut dms, 0.5)), "draw_ms_p95": r1(pct(&mut dms, 0.95)),
                    "keys": k.posted.len(), "keys_shown": lat.len(), "key_ms_p50": r1(pct(&mut lat, 0.5)), "key_ms_p95": r1(pct(&mut lat, 0.95)), "key_ms_max": r1(pct(&mut lat, 1.0)), "key_ms_each_second": by_s, "written_kb_per_s": ((d1 - d0) as f64 / 1024. / wall).round(), "built": built_take() });
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&out) { let _ = writeln!(f, "{line}"); }
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
                if hide { let _ = cx.update(|_, _| order(win, true)); }
                let _ = w.update_in(cx, |w, _, cx| {
                    if !keep { if let Some(t) = tab.take() { w.close_term(&t, cx); } }
                    if claude { if let Some(s) = w.sess_mut(&sid) { s.convo.status = crate::core::session::Status::Done; } }
                    cx.notify();
                });
            }
            let _ = cx.update(|_, cx| cx.quit());
        }).detach();
    }
}

thread_local! { /// Each part's builds and their time (µs), since the last scenario.
    static BUILT: std::cell::RefCell<std::collections::BTreeMap<String, (u64, u64)>> = Default::default(); }
pub fn built(part: crate::ui::parts::Part, d: std::time::Duration) { BUILT.with(|b| { let mut b = b.borrow_mut(); let e = b.entry(format!("{part:?}")).or_default(); e.0 += 1; e.1 += d.as_micros() as u64; }); }
/// "Term 512× 0.4 ms" of each part built, and start again.
pub fn built_take() -> Vec<String> { BUILT.with(|b| std::mem::take(&mut *b.borrow_mut()).into_iter().map(|(k, (n, us))| format!("{k} {n}x {:.2}ms", us as f64 / n as f64 / 1000.)).collect()) }
