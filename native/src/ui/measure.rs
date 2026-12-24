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

/// Processor time, KB written, and the instructions the processor did for Tern (the same work is the same number, however
/// fast the processor runs just then: the time of one key differs three times between a slow and a fast core).
fn rusage() -> (f64, u64, u64) {
    let mut r: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    unsafe { libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, &mut r as *mut _ as *mut libc::rusage_info_t); }
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u); }
    (cpu(&u), r.ri_logical_writes, r.ri_instructions)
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
        // (the language server of the open file runs too: `TERN_NO_ENGINE` keeps it off otherwise)
        if std::env::var_os("TERN_MEASURE_LSP").is_some() { self.lsp.off.store(false, std::sync::atomic::Ordering::Relaxed); }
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
                // (who asks for drawings: the open file's editor itself, and "anything may have changed")
                if let Some(d) = w.project().and_then(|p| p.active.clone()).and_then(|p| w.editors.docs.get(&p)) { cx.observe(&d.state.clone(), |_, _, _| told_by("the editor itself".into())).detach(); }
                cx.observe_self(|_, _| told_by("the whole window".into())).detach();
                if let Some(u) = w.panes_ui.values().next() { let k = k2.clone(); cx.subscribe(&u.input.clone(), move |_, _, ev: &InputEvent, _| if matches!(ev, InputEvent::Change) { k.lock().unwrap().handled.push(Instant::now()); }).detach(); }
            });
            let sid = w.read_with(cx, |w, _| w.project().and_then(|p| p.active_session.clone())).ok().flatten().unwrap_or_default();
            // (`TERN_MEASURE_SCROLL=<ms>`: through the whole chat, a message every so many ms, then its end stays on screen; memory is
            // measured from outside)
            if let Some(ms) = std::env::var("TERN_MEASURE_SCROLL").ok().and_then(|v| v.parse::<u64>().ok()) {
                let go = |cx: &mut gpui_kit::AsyncWindowContext, i: Option<usize>| w.update_in(cx, |w, _, cx| { let Some(u) = w.panes_ui.get(&sid) else { return 0 }; let s = u.scroller.clone(); s.update(cx, |s, cx| { match i { Some(i) => s.scroll_to_item(i, cx), None => s.scroll_to_end(cx) } s.item_count() }) }).unwrap_or(0);
                // (a key now and then has it drawn, also behind a locked screen)
                let _ = w.update_in(cx, |w, window, cx| if let Some(u) = w.panes_ui.get(&sid) { let f = gpui_kit::Focusable::focus_handle(u.input.read(cx), cx); window.focus(&f, cx); }); let mut k = 0u32;
                let n = go(cx, None); for i in 0..n { go(cx, Some(i)); for _ in 0..4 { post_key(win, k % 2 == 1); k += 1; wait(cx, ms / 4).await; } }
                let _ = std::fs::write(&out, "seen\n"); go(cx, None); wait(cx, 12_000).await; let _ = cx.update(|_, cx| cx.quit()); return
            }
            if let Ok(loads) = std::env::var("TERN_MEASURE_MOVES") {
                for l in loads.split(';') { let busy = l == "busy"; let (stop, tab) = if busy { Self::measure_busy(&w, cx, "s0") } else { Default::default() };
                    if busy { wait(cx, 2000).await; }
                    Self::measure_moves(w.clone(), cx, busy, out.clone(), version.clone()).await;
                    stop.store(true, std::sync::atomic::Ordering::Relaxed);
                    let _ = w.update_in(cx, |w, _, cx| for t in &tab { w.close_term(t, cx); }); }
                let _ = cx.update(|_, cx| cx.quit()); return
            }
            // (scenario, where the keys go, what runs in a terminal tab, Claude works)
            let server = "i=0; while :; do i=$((i+1)); echo \"[$(date +%T)] GET /api/items/$i 200 in 12ms\"; sleep 0.05; done";
            // (name, where the keys go, what starts in a terminal tab, Claude works, seconds before measuring, seconds measured, the tab stays for the next one)
            let list: Vec<(&str, &str, Option<&str>, bool, u64, u64, bool)> = vec![
                ("idle", "editor", None, false, 3, secs, false),
                // (a chat of 66 long turns is at the side in all of them; here the letters go to it)
                ("idle, typing in the chat", "chat", None, false, 3, secs, false),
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
                let (c0, d0, i0) = rusage(); let ch0 = children_cpu(); let m0 = cx.update(|_, _| thread_cpu()).unwrap_or(0.); let _ = (built_take(), told_take()); let t0 = Instant::now();
                let (s2, k) = (stop.clone(), keys.clone());
                let typist = std::thread::spawn(move || { let mut i = 0u64; while types && t0.elapsed() < Duration::from_secs(secs) { k.lock().unwrap().posted.push(Instant::now()); post_key(win, i % 2 == 1); i += 1; std::thread::sleep(Duration::from_millis(110 + (i * 37) % 45)); } let _ = s2; });
                wait(cx, secs * 1000).await;
                let (c1, d1, i1) = rusage(); let ch1 = children_cpu(); let m1 = cx.update(|_, _| thread_cpu()).unwrap_or(0.); let wall = t0.elapsed().as_secs_f64();
                let _ = typist.join(); wait(cx, 300).await;
                // frames of this window
                let evs = frames.collect_unseen();
                let mut draws: Vec<(Instant, Instant)> = vec![]; let mut shown: Vec<(Instant, Instant)> = vec![];
                for e in &evs { match e { FrameEvent::Draw(d) => draws.push((d.draw_start, d.draw_end)), FrameEvent::Present(p) => shown.push((p.present_start, p.present_end)) } }
                let k = std::mem::take(&mut *keys.lock().unwrap());
                let mut lat: Vec<f64> = vec![]; let mut late: Vec<(f64, f64)> = vec![]; let mut worst = [0f64; 5];
                for (p, h) in k.posted.iter().zip(&k.handled) {
                    let Some(d) = draws.iter().find(|d| d.0 >= *h) else { continue };
                    let Some(s) = shown.iter().find(|s| s.0 >= d.1) else { continue };
                    let ms = s.1.duration_since(*p).as_secs_f64() * 1000.; lat.push(ms); late.push((p.duration_since(t0).as_secs_f64(), ms));
                    // (the slowest key: when, and how long it waited for the window's thread, for a frame, was drawn, and until it was on screen)
                    if ms > worst[1..].iter().sum() { let d2 = |a: Instant, b: Instant| (b.duration_since(a).as_secs_f64() * 10_000.).round() / 10.; worst = [(p.duration_since(t0).as_secs_f64() * 10.).round() / 10., d2(*p, *h), d2(*h, d.0), d2(d.0, d.1), d2(d.1, s.1)]; }
                }
                // second by second: the median key of each second (the slowness after a task is closed)
                let by_s: Vec<f64> = (0..secs).map(|s| { let mut v: Vec<f64> = late.iter().filter(|x| x.0 >= s as f64 && x.0 < s as f64 + 1.).map(|x| x.1).collect(); (pct(&mut v, 0.5) * 10.).round() / 10. }).collect();
                let mut dms: Vec<f64> = draws.iter().filter(|d| d.0 < t0 + Duration::from_secs(secs)).map(|d| d.1.duration_since(d.0).as_secs_f64() * 1000.).collect();
                let seen = cx.update(|_, _| visible(win)).unwrap_or(false);
                let r1 = |x: f64| (x * 10.).round() / 10.;
                let line = serde_json::json!({ "tern": version, "scenario": name, "visible": seen, "secs": secs, "cpu_pct": r1((c1 - c0) / wall * 100.), "minstr_per_s": r1((i1 - i0) as f64 / wall / 1e6), "children_cpu_pct": r1((ch1 - ch0) / wall * 100.), "main_thread_pct": r1((m1 - m0) / wall * 100.), "draws_per_s": r1(dms.len() as f64 / wall), "presents_per_s": r1(shown.len() as f64 / wall), "draw_ms_p50": r1(pct(&mut dms, 0.5)), "draw_ms_p95": r1(pct(&mut dms, 0.95)),
                    "keys": k.posted.len(), "keys_shown": lat.len(), "key_ms_p50": r1(pct(&mut lat, 0.5)), "key_ms_p95": r1(pct(&mut lat, 0.95)), "key_ms_max": r1(pct(&mut lat, 1.0)), "key_ms_each_second": by_s, "slowest_key": worst, "written_kb_per_s": ((d1 - d0) as f64 / 1024. / wall).round(), "built": built_take(), "told": told_take() });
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

thread_local! { static TOLD: std::cell::RefCell<std::collections::BTreeMap<String, u64>> = Default::default(); }
thread_local! { /// Each part's builds and their time (µs), since the last scenario.
    static BUILT: std::cell::RefCell<std::collections::BTreeMap<String, (u64, u64)>> = Default::default(); }
pub fn built(part: crate::ui::parts::Part, d: std::time::Duration) { BUILT.with(|b| { let mut b = b.borrow_mut(); let e = b.entry(format!("{part:?}")).or_default(); e.0 += 1; e.1 += d.as_micros() as u64; }); }
/// "Term 512× 0.4 ms" of each part built, and start again.
/// Who asked for a drawing, and how often: a `redraw` by its place in the code.
pub fn told(at: &std::panic::Location<'static>) { told_by(format!("{}:{}", at.file().rsplit('/').next().unwrap_or(""), at.line())); }
fn told_by(k: String) { TOLD.with(|b| *b.borrow_mut().entry(k).or_default() += 1); }
fn told_take() -> std::collections::BTreeMap<String, u64> { TOLD.with(|b| std::mem::take(&mut *b.borrow_mut())) }
pub fn built_take() -> Vec<String> { BUILT.with(|b| std::mem::take(&mut *b.borrow_mut()).into_iter().map(|(k, (n, us))| format!("{k} {n}x {:.2}ms", us as f64 / n as f64 / 1000.)).collect()) }

// ---- Part C: a click to the new content on screen, and frames while something scrolls (`TERN_MEASURE_MOVES`)

type Act = Box<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;
type Is = Box<dyn Fn(&Workspace, &gpui_kit::App) -> bool>;
/// One thing a person does, as its click does it, and how to tell that what it shows is there.
struct Move { name: String, act: Act, ready: Is }
fn mv(name: &str, act: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static, ready: impl Fn(&Workspace, &gpui_kit::App) -> bool + 'static) -> Move { Move { name: name.into(), act: Box::new(act), ready: Box::new(ready) } }
/// The last message of `sid` is laid out.
fn chat_shown(w: &Workspace, sid: &str, cx: &gpui_kit::App) -> bool {
    let n = w.sess(sid).map(|s| s.convo.msgs.len()).unwrap_or(0);
    w.project().and_then(|p| p.active_session.as_deref()) == Some(sid) && n > 0 && crate::ui::chat::rows::row_is_laid_out(sid, n - 1, cx)
}
fn project(name: &str, id: &'static str) -> Move { mv(name, move |w, _, cx| { w.switch_project(id); cx.notify(); }, move |w, cx| w.saved.active_id.as_deref() == Some(id) && w.project().and_then(|p| p.active.as_ref()).is_none_or(|a| w.editors.docs.contains_key(a)) && w.project().and_then(|p| p.active_session.clone()).is_none_or(|s| chat_shown(w, &s, cx))) }
fn file(name: &str, path: String) -> Move { let p = path.clone(); mv(name, move |w, window, cx| w.open_file(&path, window, cx), move |w, _| w.project().and_then(|x| x.active.as_ref()) == Some(&p) && w.editors.docs.contains_key(&p)) }
fn chat(name: &str, sid: &'static str) -> Move { mv(name, move |w, _, cx| w.set_session(sid, cx), move |w, cx| chat_shown(w, sid, cx)) }
fn view(name: &str, c: crate::ui::shell::Center) -> Move { use crate::ui::shell::Center; mv(name, move |w, _, cx| if c == Center::Editor { w.toggle_view(w.center, cx) } else { w.toggle_view(c, cx) }, move |w, _| w.center == c && (c != Center::Review || w.review_ui.is_some())) }

/// What frames took from `t0` to `end`: each one's drawing, and the ones the screen did not get in time.
#[allow(clippy::too_many_arguments)]
fn smooth(version: &str, load: &str, name: &str, hit: bool, evs: &[FrameEvent], t0: Instant, end: Instant, cpu: f64) -> serde_json::Value {
    let (mut draws, mut shown) = (vec![], vec![]); let r1 = |x: f64| (x * 10.).round() / 10.;
    for e in evs { match e { FrameEvent::Draw(d) if d.draw_start < end => draws.push(d.draw_end.duration_since(d.draw_start).as_secs_f64() * 1000.), FrameEvent::Present(p) if p.present_start < end => shown.push(p.present_end), _ => {} } }
    let mut gaps: Vec<f64> = shown.windows(2).map(|g| g[1].duration_since(g[0]).as_secs_f64() * 1000.).collect();
    let dropped: f64 = gaps.iter().map(|g| (g / 16.667 - 1.).round().max(0.)).sum();
    serde_json::json!({ "tern": version, "load": load, "move": name, "hit": hit, "n": draws.len(), "p50": r1(pct(&mut draws, 0.5)), "p95": r1(pct(&mut draws, 0.95)), "max": r1(pct(&mut draws, 1.0)), "over": draws.iter().filter(|d| **d > 16.7).count(), "dropped": dropped, "gap_max": r1(pct(&mut gaps, 1.0)), "fps": r1(shown.len() as f64 / end.duration_since(t0).as_secs_f64()), "cpu_pct": r1(cpu), "built": built_take() })
}

impl Workspace {
    /// What the person has running: a silent tab, a server that prints 20 lines a second, Claude writing in `sid`.
    fn measure_busy(w: &gpui_kit::WeakEntity<Workspace>, cx: &mut gpui_kit::AsyncWindowContext, sid: &'static str) -> (Arc<std::sync::atomic::AtomicBool>, Vec<String>) {
        let stop: Arc<std::sync::atomic::AtomicBool> = Default::default();
        let r = w.update_in(cx, |w, _, cx| {
            let root = w.project().map(|p| p.root.clone()).unwrap_or_default();
            let a = w.run_in_terminal_at("Silent", "sleep 600", &root, cx);
            let b = w.run_in_terminal_at("Server", "i=0; while :; do i=$((i+1)); echo \"[$(date +%T)] GET /api/items/$i 200 in 12ms\"; sleep 0.05; done", &root, cx);
            if let Some(s) = w.sess_mut(sid) { s.convo.status = crate::core::session::Status::Working; s.convo.turn_t0 = Some(crate::core::claude::now_ms()); }
            let _ = w.tx.unbounded_send((sid.to_string(), crate::core::engine::EngineEv::Line(r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"text"}}}"#.into())));
            cx.notify(); (w.tx.clone(), vec![a, b])
        });
        let Ok((tx, tabs)) = r else { return Default::default() };
        let s2 = stop.clone();
        std::thread::spawn(move || { let mut n = 0; while !s2.load(std::sync::atomic::Ordering::Relaxed) { n += 1; let t = if n % 40 == 0 { "\\n\\n".to_string() } else { format!("word{n} of the answer ") }; let _ = tx.unbounded_send((sid.to_string(), crate::core::engine::EngineEv::Line(format!(r#"{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"{t}"}}}}}}"#)))); std::thread::sleep(Duration::from_millis(33)); } });
        (stop, tabs)
    }
    /// Each pair (there and back) again and again; one line of JSON for each side. Then what scrolls.
    pub async fn measure_moves(w: gpui_kit::WeakEntity<Workspace>, cx: &mut gpui_kit::AsyncWindowContext, busy: bool, out: std::ffi::OsString, version: String) {
        use crate::ui::shell::Center;
        let load = if busy { "busy" } else { "idle" };
        let wait = |ms: u64| { let (tx, rx) = futures::channel::oneshot::channel::<()>(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(ms)); let _ = tx.send(()); }); async move { let _ = rx.await; } };
        let only = std::env::var("TERN_MEASURE_ONLY").unwrap_or_default();
        let on = |n: &str| only.is_empty() || only.split(';').any(|o| n.contains(o));
        let root = w.read_with(cx, |w, _| w.project().map(|p| p.root.clone())).ok().flatten().unwrap_or_default();
        let say = |v: serde_json::Value| if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&out) { let _ = writeln!(f, "{v}"); };
        let r1 = |x: f64| (x * 10.).round() / 10.;
        // terminals: one with a full scrollback, one short (both ended: nothing runs in them, no spinner turns)
        let ids = w.update_in(cx, |w, _, cx| { let a = w.run_in_terminal_at("Full", "i=0; while [ $i -lt 12000 ]; do i=$((i+1)); echo \"line $i of a long build with some words in it\"; done", &root, cx); let b = w.run_in_terminal_at("Short", "echo ready", &root, cx); (a, b) }).unwrap_or_default();
        wait(2500).await;
        let many = format!("{root}/many"); let (big, small) = (format!("{root}/src/big.rs"), format!("{root}/src/area0/part0.rs"));
        let (t1, t2, t3, t4) = (ids.0.clone(), ids.0.clone(), ids.1.clone(), ids.1.clone());
        let (m1, m2, m3, m4) = (many.clone(), many.clone(), many.clone(), many.clone());
        let mut pairs: Vec<(usize, Vec<Move>)> = vec![
            (10, vec![project("project: to the small one", "p1"), project("project: to the large one", "p0")]),
            (10, vec![file("file: a small one", small.clone()), file("file: 1 MB", big.clone())]),
            (10, vec![chat("chat: a short one", "s1"), chat("chat: a very long one", "s2")]),
            (10, vec![mv("terminal: full scrollback", move |w, _, cx| w.pick_term(&t1, cx), move |w, _| w.active_term_id().as_ref() == Some(&t2)), mv("terminal: a short one", move |w, _, cx| w.pick_term(&t3, cx), move |w, _| w.active_term_id().as_ref() == Some(&t4))]),
        ];
        for (n, c) in [("Review", Center::Review), ("Databases", Center::Database), ("Agents", Center::Agents), ("Docker", Center::Docker), ("Web", Center::Web)] { pairs.push((6, vec![view(&format!("view: {n}"), c), view(&format!("view: files, from {n}"), Center::Editor)])); }
        pairs.push((8, vec![mv("open: Search Everywhere", |w, window, cx| w.open_overlay("search", window, cx), |w, _| w.overlay.is_some()), mv("close: Search Everywhere", |w, _, cx| { w.overlay = None; cx.notify(); }, |w, _| w.overlay.is_none())]));
        pairs.push((8, vec![mv("open: a session's menu", |w, _, cx| { w.chat.sess_menu = Some(("s0".into(), gpui_kit::point(gpui_kit::px(1000.), gpui_kit::px(80.)))); w.redraw(w.chat_parts(), cx); }, |w, _| w.chat.sess_menu.is_some()), mv("close: a session's menu", |w, _, cx| { w.close_menus(cx); cx.notify(); }, |w, _| w.chat.sess_menu.is_none())]));
        pairs.push((8, vec![mv("folder: open 3,000 files", move |w, _, cx| { w.toggle_dir(&m1); cx.notify(); }, move |w, _| w.files_rows().iter().filter(|r| r.path.starts_with(&m2)).count() > 3000), mv("folder: close it", move |w, _, cx| { w.toggle_dir(&m3); cx.notify(); }, move |w, _| w.files_rows().iter().filter(|r| r.path.starts_with(&m4)).count() == 1)]));
        for (n, moves) in pairs {
            if !moves.iter().any(|m| on(&m.name)) { continue }
            let mut lat: Vec<Vec<f64>> = moves.iter().map(|_| vec![]).collect(); let mut lost = 0;
            for _ in 0..n { for (k, m) in moves.iter().enumerate() {
                let mut frames = FrameTimingCollector::new();
                // (posted from another thread: it waits behind what the main thread is doing, as a click does)
                let (tx, rx) = futures::channel::oneshot::channel::<Instant>(); std::thread::spawn(move || { let _ = tx.send(Instant::now()); });
                let Ok(posted) = rx.await else { return };
                let _ = w.update_in(cx, |w, window, cx| (m.act)(w, window, cx));
                let mut before = posted; let mut there = None;
                while posted.elapsed() < Duration::from_secs(4) {
                    if w.read_with(cx, |w, cx| (m.ready)(w, cx)).unwrap_or(true) { there = Some(before); break }
                    before = Instant::now(); wait(1).await;
                }
                // (settle: what else it starts is not in the next one)
                wait(if busy { 180 } else { 220 }).await;
                let evs = frames.collect_unseen(); let Some(there) = there else { lost += 1; continue };
                let draw = evs.iter().find_map(|e| match e { FrameEvent::Draw(d) if d.draw_end >= there && d.draw_start >= posted => Some(d.draw_end), _ => None });
                let shown = draw.and_then(|d| evs.iter().find_map(|e| match e { FrameEvent::Present(p) if p.present_start >= d => Some(p.present_end), _ => None }));
                match shown { Some(s) => lat[k].push(s.duration_since(posted).as_secs_f64() * 1000.), None => lost += 1 }
            } }
            for (m, mut l) in moves.iter().zip(lat) { let first = l.first().copied().unwrap_or(-1.); say(serde_json::json!({ "tern": version, "load": load, "move": m.name, "n": l.len(), "lost": lost, "first": r1(first), "p50": r1(pct(&mut l, 0.5)), "p95": r1(pct(&mut l, 0.95)), "max": r1(pct(&mut l, 1.0)) })); }
        }
        // ---- scrolling: the wheel turns 120 times a second for 3 seconds, there and back
        let _ = w.update_in(cx, |w, window, cx| { w.open_file(&big, window, cx); w.set_session("s2", cx); w.pick_term(&ids.0, cx); if w.files_rows().iter().filter(|r| r.path.starts_with(&many)).count() < 3000 { w.toggle_dir(&many); } cx.notify(); });
        wait(1500).await;
        let size = cx.update(|window, _| window.viewport_size()).unwrap_or_default(); let (vw, vh) = (f32::from(size.width), f32::from(size.height));
        for (name, x, y, step) in [("scroll: the editor", 60. + 264. + 200., 300., -40.), ("scroll: a very long chat", vw - 260., vh * 0.4, 60.), ("scroll: a full terminal", 60. + 264. + 200., vh - 130., 40.), ("scroll: a tree of 3,000 files", 60. + 130., vh * 0.5, -60.)] {
            if !on(name) { continue }
            let at = gpui_kit::point(gpui_kit::px(x), gpui_kit::px(y));
            let _ = cx.update(|window, cx| window.dispatch_event(gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() }), cx)); wait(200).await;
            let _ = built_take(); let mut frames = FrameTimingCollector::new(); let (tx, mut rx) = futures::channel::mpsc::unbounded::<i32>();
            let (c0, ..) = rusage(); let t0 = Instant::now();
            std::thread::spawn(move || { let t = Instant::now(); let mut i = 0; while t.elapsed() < Duration::from_secs(3) { if tx.unbounded_send(i).is_err() { break } i += 1; let next = Duration::from_micros(8333 * i as u64); std::thread::sleep(next.saturating_sub(t.elapsed())); } });
            while let Some(mut i) = futures::StreamExt::next(&mut rx).await { let mut n = 1; while let Ok(j) = rx.try_recv() { i = j; n += 1; } // (AppKit joins wheel events that wait)
                let d = if i < 180 { step } else { -step } * n as f32;
                let _ = cx.update(|window, cx| window.dispatch_event(gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent { position: at, delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(d))), ..Default::default() }), cx)); }
            let end = Instant::now(); let (c1, ..) = rusage(); wait(100).await;
            say(smooth(&version, load, name, true, &frames.collect_unseen(), t0, end, (c1 - c0) / end.duration_since(t0).as_secs_f64() * 100.));
        }
        // ---- dragging: a panel's edge and a file's tab, 120 moves a second for 3 seconds
        // (where its handle is: tried every 4 points from (x, y), left or up)
        for (name, x, y, dx, dy) in [("drag: the edge of Claude's panel", vw - 300., vh * 0.4, 180., 0.), ("drag: the edge of the terminal", 560., vh - 266., 0., 180.), ("drag: a file's tab", 0., 0., -120., 0.)] {
            if !on(name) { continue }
            let left = gpui_kit::MouseButton::Left; let tab = name.ends_with("tab");
            // (a tab goes with the desktop's pointer: here a made-up one; where the tab is, is known)
            let at_tab = w.read_with(cx, |w, _| { let g = w.wins.geo.borrow(); let k = g.keys().find(|(win, k)| *win == crate::ui::wins::MAIN && k.starts_with("tab:") && k.contains("main.rs")).cloned()?; let b = *g.get(&k)?; drop(g); Some((b, w.wins.geo_on_desk(k.0, &k.1)?)) }).ok().flatten().filter(|_| tab);
            let (x, y) = at_tab.as_ref().map_or((x, y), |(b, _)| (f32::from(b.center().x) - 16., f32::from(b.center().y)));
            let o = at_tab.map_or((0., 0.), |(b, d)| (d.origin().x - f32::from(b.origin.x), d.origin().y - f32::from(b.origin.y)));
            let send = |cx: &mut gpui_kit::AsyncWindowContext, e: gpui_kit::PlatformInput| { let _ = cx.update(|window, cx| {
                if tab { let p = match &e { gpui_kit::PlatformInput::MouseMove(e) => Some(e.position), gpui_kit::PlatformInput::MouseDown(e) => Some(e.position), _ => None };
                    crate::ui::desk::HAND.with(|h| h.set(p.map(|p| crate::ui::desk::dpt(o.0 + f32::from(p.x), o.1 + f32::from(p.y))))); }
                window.dispatch_event(e, cx) }); };
            let point = |x: f32, y: f32| gpui_kit::point(gpui_kit::px(x), gpui_kit::px(y));
            let moved = |p, b| gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position: p, pressed_button: b, modifiers: Default::default() });
            let up = |p| gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button: left, position: p, modifiers: Default::default(), click_count: 1 });
            let (mut x, mut y, mut hit) = (x, y, false);
            for _ in 0..if tab { 1 } else if dy > 0. { 12 } else { 150 } {
                send(cx, moved(point(x, y), None)); wait(20).await;
                send(cx, gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent { button: left, position: point(x, y), modifiers: Default::default(), click_count: 1, first_mouse: false }));
                if tab { send(cx, moved(point(x + 12., y), Some(left))); wait(30).await; }
                hit = w.read_with(cx, |w, _| if tab { !w.wins.drag.is_idle() } else { w.resizing.is_some() }).unwrap_or(false);
                if hit { break }
                send(cx, up(point(x, y))); if tab || dy > 0. { y -= 4.; } else { x -= 4.; }
            }
            let at = |k: f32| point(x - dx * k, y - dy * k); let mv = |k: f32, b| moved(at(k), b);
            let _ = built_take(); let mut frames = FrameTimingCollector::new(); let (tx, mut rx) = futures::channel::mpsc::unbounded::<i32>();
            let (c0, ..) = rusage(); let t0 = Instant::now();
            std::thread::spawn(move || { let t = Instant::now(); let mut i = 0; while t.elapsed() < Duration::from_secs(3) { if tx.unbounded_send(i).is_err() { break } i += 1; let next = Duration::from_micros(8333 * i as u64); std::thread::sleep(next.saturating_sub(t.elapsed())); } });
            while let Some(mut i) = futures::StreamExt::next(&mut rx).await { while let Ok(j) = rx.try_recv() { i = j; } send(cx, mv(0.5 - 0.45 * (i as f32 / 30.).cos(), Some(left))); }
            let end = Instant::now(); let (c1, ..) = rusage(); wait(100).await;
            send(cx, mv(0., Some(left))); send(cx, up(at(0.))); wait(400).await;
            say(smooth(&version, load, name, hit, &frames.collect_unseen(), t0, end, (c1 - c0) / end.duration_since(t0).as_secs_f64() * 100.));
        }
        let _ = w.update_in(cx, |w, _, cx| { w.close_term(&ids.0, cx); w.close_term(&ids.1, cx); if w.files_rows().iter().filter(|r| r.path.starts_with(&many)).count() > 1 { w.toggle_dir(&many); } cx.notify(); });
        wait(500).await;
    }
}
