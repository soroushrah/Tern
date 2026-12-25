//! (0.18.1) What is drawn again, and what is not: each part of the window (ui/parts.rs) keeps its drawing until its own
//! data changes. Counted in builds, never in time: a spinner step, a terminal's line or a letter that builds the editor,
//! the tree or the chat again fails here. The other half (nothing is left behind) is checked by every UI test:
//! `uitests::frame` compares what was kept with the window drawn from scratch.
use crate::core::claude::Msg;
use crate::core::engine::EngineEv;
use crate::core::session::Status;
use crate::ui::parts::{Part, BUILT};
use crate::ui::shell::Workspace;
use crate::ui::terminal::{RunState, TermEv, TermTab};
use crate::core::store::Piece;
use crate::ui::wins::MAIN;
use crate::uihands::Hands;
use crate::uitests::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, Entity, TestAppContext, Window};
use serde_json::json;
use std::collections::BTreeMap;

fn built() -> BTreeMap<String, u64> { let mut m = BTreeMap::new(); BUILT.with(|b| for ((w, p, _), n) in b.borrow().iter() { *m.entry(if *w == MAIN { format!("{p:?}") } else { format!("own {p:?}") }).or_default() += n; }); m }
/// How often the conversation of `sid` was built, in every window.
fn talks(sid: &str) -> u64 { BUILT.with(|b| b.borrow().iter().filter(|((_, p, s), _)| *p == Part::Talk && s == sid).map(|(_, n)| n).sum()) }
/// The parts built while `f` runs and the frames after it are drawn, as the app draws them.
fn builds(cx: &mut TestAppContext, h: AnyWindowHandle, f: impl FnOnce(&mut TestAppContext)) -> BTreeMap<String, u64> {
    // (what `checked_frame` drew from scratch is kept again)
    for _ in 0..2 { cx.run_until_parked(); cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap(); }
    let before = built();
    f(cx);
    for _ in 0..3 { cx.run_until_parked(); cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap(); }
    built().into_iter().filter_map(|(k, n)| { let d = n - before.get(&k).copied().unwrap_or(0); (d > 0).then_some((k, d)) }).collect()
}
/// A scroll bar fades by real time, which a test's clock does not move: it would ask to be drawn again each time this
/// clock goes on. Here they stay.
fn still_bars(cx: &mut TestAppContext) {
    cx.update(|cx| { let g = gpui_base::Theme::global_mut(cx); g.scrollbar = g.scrollbar.clone().with_mode(gpui_base::ScrollbarMode::Always).with_motion(gpui_base::ScrollbarMotion::default().with_idle(std::time::Duration::ZERO)); });
}
/// Nothing changes for a moment, and what was started has been drawn.
fn rest(cx: &mut TestAppContext, h: AnyWindowHandle) {
    cx.executor().advance_clock(std::time::Duration::from_secs(2));
    for _ in 0..3 { cx.run_until_parked(); cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap(); }
}
fn names(m: &BTreeMap<String, u64>) -> Vec<&str> { m.keys().map(|k| k.as_str()).collect() }
fn change<R>(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R) -> R {
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| f(w, window, cx))).unwrap()
}
fn tab(cx: &mut gpui_kit::App, id: &str, run: RunState) -> TermTab {
    let surf = crate::ui::termsurface::TermSurface::new(cx); surf.screen().process(b"started\r\n");
    TermTab { id: id.into(), proj: "p".into(), title: format!("Task {id}"), cmd: Some("true".into()), cwd: std::env::temp_dir().to_string_lossy().to_string(), surf, pty: None, run: Some(run), heavy: false, after: None, env: vec![], url: None }
}
/// Everything on screen at once: the tree, an open file, a conversation at the side, a running task's tab at the bottom.
fn whole(cx: &mut TestAppContext, tag: &str) -> (AnyWindowHandle, Entity<Workspace>, String) { whole_of(cx, tag, 30) }
fn whole_of(cx: &mut TestAppContext, tag: &str, turns: usize) -> (AnyWindowHandle, Entity<Workspace>, String) {
    let mut msgs = vec![];
    for i in 0..turns { msgs.push(json!({"kind": "user", "text": format!("question {i}")})); msgs.push(json!({"kind": "text", "text": format!("answer {i}\n\nline two")})); }
    let mut st = state(json!(msgs), json!({}));
    let root = own_folder(&mut st, tag);
    let file = format!("{root}/a.py");
    st["projects"][0]["tabs"] = json!([{"path": file}]); st["projects"][0]["active"] = json!(file);
    let (h, ws) = open(cx, st);
    still_bars(cx);
    change(cx, h, &ws, |w, _, cx| { w.show_claude = true; let (a, b) = (tab(cx, "t1", RunState::Running), tab(cx, "t2", RunState::Running)); w.terms.push(a); w.terms.push(b); w.active_term = Some("t1".into()); w.show_term = true; cx.notify(); });
    for _ in 0..3 { frame(cx, h); }
    // (what a new window looks at once, in its first seconds, is done)
    for _ in 0..5 { cx.executor().advance_clock(std::time::Duration::from_secs(1)); frame(cx, h); }
    for p in ["Title", "Rail", "Tree", "Center", "Claude", "Talk", "Box", "Term", "Status"] { assert!(built().contains_key(p), "{p} is on screen: {:?}", built()); }
    (h, ws, file)
}
fn line(v: serde_json::Value) -> EngineEv { EngineEv::Line(v.to_string()) }
fn delta(text: &str) -> EngineEv { line(json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}})) }

/// The report behind 0.18.1: a running task's tab turned a spinner, and each step built the whole window. A spinner is
/// moved by the compositor's list alone: with a task running for as long as it likes, no part is built again.
#[gpui_kit::test]
fn a_spinner_builds_nothing(cx: &mut TestAppContext) {
    // (a short chat: a scrollbar fades by real time, which a test's clock does not move)
    let (h, _ws, _) = whole_of(cx, "parts-spin", 1);
    // (nothing has the keyboard: a cursor's blink builds the part it is in, twice a second)
    cx.update_window(h, |_, window, cx| window.blur(cx)).unwrap(); frame(cx, h); rest(cx, h);
    assert!(crate::ui::kit::MOVING.with(|m| m.get()) > 0, "the tab's spinner is there");
    let b = builds(cx, h, |cx| for _ in 0..60 {
        cx.executor().advance_clock(std::time::Duration::from_millis(50)); cx.run_until_parked();
        cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap();
    });
    assert!(b.is_empty(), "three seconds of a turning spinner built {b:?}");
}

/// A program's output builds the terminal panel, and only when its tab is the one on screen.
#[gpui_kit::test]
fn a_terminals_output_builds_the_terminal_only(cx: &mut TestAppContext) {
    let (h, ws, _) = whole(cx, "parts-term");
    let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| { w.terms[0].surf.screen().process(b"a line\r\n"); w.on_term(TermEv::Changed("t1".into(), None), cx); }));
    assert_eq!(names(&b), ["Term"], "the tab on screen: {b:?}");
    let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| { w.terms[1].surf.screen().process(b"a line\r\n"); w.on_term(TermEv::Changed("t2".into(), None), cx); }));
    assert!(b.is_empty(), "a tab that is not shown: {b:?}");
    // its end shows in the tabs, the rail…: everything
    let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| w.on_term(TermEv::Exit("t2".into(), Some(0)), cx)));
    assert!(b.contains_key("Term") && b.contains_key("Status"), "{b:?}");
}

/// Claude writing builds the conversation it writes in; the editor, the tree and the terminal keep their drawing.
#[gpui_kit::test]
fn claude_writing_builds_the_chat_only(cx: &mut TestAppContext) {
    let (h, ws, _) = whole(cx, "parts-chat");
    change(cx, h, &ws, |w, window, cx| {
        w.sess_mut("s").unwrap().convo.status = Status::Working; cx.notify();
        w.on_engine("s".into(), line(json!({"type": "stream_event", "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}})), window, cx);
        w.on_engine("s".into(), delta("One "), window, cx);
    });
    frame(cx, h); frame(cx, h);
    for word in ["two ", "three ", "four "] {
        let b = builds(cx, h, |cx| change(cx, h, &ws, |w, window, cx| w.on_engine("s".into(), delta(word), window, cx)));
        assert_eq!(names(&b), ["Talk"], "a word from Claude: {b:?}");
    }
    let last = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.iter().rev().find_map(|m| if let Msg::Text { text, .. } = m { Some(text.clone()) } else { None }));
    assert_eq!(last.as_deref(), Some("One two three four "), "and it is in the conversation");
    frame(cx, h);
}

/// Typing: a letter in the editor builds the editor (and the status line, which says the cursor's place), a letter to
/// Claude builds Claude's panel and writes nothing to disk.
#[gpui_kit::test]
fn typing_builds_where_it_is_typed(cx: &mut TestAppContext) {
    let (h, ws, file) = whole(cx, "parts-type");
    let st = cx.read(|cx| ws.read(cx).editors.docs[&file].state.clone());
    cx.update_window(h, |_, window, cx| st.update(cx, |s, cx| s.focus(window, cx))).unwrap(); frame(cx, h); frame(cx, h);
    // (the first letter marks the file as changed)
    cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap(); frame(cx, h); rest(cx, h);
    let b = builds(cx, h, |cx| cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap());
    for p in ["Tree", "Claude", "Talk", "Box", "Term", "Title", "Rail"] { assert!(!b.contains_key(p), "a letter in the editor built {p}: {b:?}"); }
    assert!(b.contains_key("Center"), "{b:?}");
    let inp = cx.read(|cx| ws.read(cx).panes_ui["s"].input.clone());
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.focus(window, cx))).unwrap(); frame(cx, h); frame(cx, h);
    cx.executor().advance_clock(std::time::Duration::from_secs(3)); frame(cx, h);
    let held = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.clone());
    let b = builds(cx, h, |cx| { cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap(); assert!(!cx.read(|cx| ws.read(cx).chat.dirty), "a letter to Claude does not write Tern's state"); });
    assert_eq!(names(&b), ["Box"], "a letter to Claude: {b:?}");
    let now = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.clone());
    assert!(held.shared().iter().zip(now.shared()).all(|(a, b)| std::sync::Arc::ptr_eq(a, b)), "and copies none of its messages");
}

/// What changes the whole window builds every part of it: the theme, the interface's size, another project.
#[gpui_kit::test]
fn what_changes_everything_builds_everything(cx: &mut TestAppContext) {
    let (h, ws, _) = whole(cx, "parts-all");
    let all = ["Box", "Center", "Claude", "Rail", "Status", "Talk", "Term", "Title", "Tree"];
    for act in ["Tern.ToggleTheme", "Tern.ZoomIn", "Tern.ZoomOut", "Tern.ToggleTheme"] {
        let b = builds(cx, h, |cx| change(cx, h, &ws, |w, window, cx| w.run_keymap_action(act, window, cx)));
        assert_eq!(names(&b), all, "{act}: {b:?}");
        frame(cx, h);
    }
    // the fonts of the terminal and the chat
    for (chat, f) in [(false, (|w: &mut Workspace| w.saved.settings.term_font += 2) as fn(&mut Workspace)), (true, |w: &mut Workspace| w.saved.settings.chat_size += 2.)] {
        let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| { f(w); w.persist(); cx.notify(); }));
        // (a conversation says itself whether it shows anything else now)
        assert_eq!(names(&b), all.into_iter().filter(|p| chat || *p != "Talk").collect::<Vec<_>>(), "{b:?}");
        frame(cx, h);
    }
    let mut st = state(json!([]), json!({})); let other = own_folder(&mut st, "parts-other");
    change(cx, h, &ws, |w, _, cx| { let mut q = w.saved.projects[0].clone(); (q.id, q.name, q.root) = ("q".into(), "Other".into(), other.clone()); q.tabs.clear(); q.active = None; w.saved.projects.push(q); w.switch_project("q"); cx.notify(); }); frame(cx, h); frame(cx, h);
    let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| { w.switch_project("p"); cx.notify(); }));
    assert_eq!(names(&b), all, "another project: {b:?}");
    frame(cx, h);
}

/// What comes in the background builds the parts that show it: git's status, a language server's problems, files that
/// changed outside Tern. Each frame is then compared with the window drawn from scratch.
#[gpui_kit::test]
fn what_comes_in_the_background_is_shown(cx: &mut TestAppContext) {
    let (h, ws, file) = whole(cx, "parts-back");
    let root = file.rsplit_once('/').unwrap().0.to_string();
    // git: the file's colour in the tree, the rail's number, the tab
    let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| { let g = crate::core::gitstat::GitMap::new(vec![(file.clone(), "M".to_string())], 1, 100); w.project_mut().unwrap().git = std::sync::Arc::new(g); cx.notify(); }));
    for p in ["Tree", "Rail", "Center"] { assert!(b.contains_key(p), "git's status shows in {p}: {b:?}"); }
    frame(cx, h);
    assert!(drawn("rail-review-n"), "the number of changed files");
    // a server's problems: in the editor
    let diag: Vec<lsp_types::Diagnostic> = serde_json::from_value(json!([{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 3}}, "severity": 1, "message": "no"}])).unwrap();
    let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| { w.lsp.set_diags(&file, &format!("{root}::py"), diag); w.on_lsp(crate::core::lsp::Event::Diagnostics(crate::core::lsp::uri_of(&file), vec![]), cx) }));
    assert!(b.contains_key("Center") && b.contains_key("Status") && !b.contains_key("Tree"), "{b:?}");
    frame(cx, h);
    // (0.18.2) the same ones again, as after most keys: nothing is drawn
    let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| w.on_lsp(crate::core::lsp::Event::Diagnostics(crate::core::lsp::uri_of(&file), vec![]), cx)));
    assert!(b.is_empty(), "{b:?}");
    // a file made outside Tern, and the open one changed there
    std::fs::write(format!("{root}/made.py"), "x = 1\n").unwrap(); std::fs::write(&file, "def b():\n    return 2\n").unwrap();
    let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| w.fs_apply(&root, &[format!("{root}/made.py"), file.clone()], false, false, cx)));
    assert!(b.contains_key("Tree") && b.contains_key("Center"), "{b:?}");
    for _ in 0..3 { frame(cx, h); }
    assert!(cx.read(|cx| ws.read(cx).files_rows().iter().any(|r| r.path == format!("{root}/made.py"))), "the new file is in the tree");
    assert_eq!(cx.read(|cx| ws.read(cx).editors.docs[&file].state.read(cx).value().to_string()), "def b():\n    return 2\n");
}

/// A tab in a window of its own keeps its own drawing too: output for it builds that window's terminal, not the main
/// window; a theme builds both.
#[gpui_kit::test]
fn a_window_of_its_own_is_built_for_its_own_changes(cx: &mut TestAppContext) {
    let (h, ws, _) = whole(cx, "parts-own");
    let id = change(cx, h, &ws, |w, _, cx| w.move_to_new_window(Piece { kind: "term".into(), id: "t2".into(), pid: "p".into() }, None, cx));
    cx.run_until_parked();
    let own = cx.read(|cx| ws.read(cx).wins.handle_of(id)).expect("its window");
    for _ in 0..3 { cx.update_window(own, |_, window, cx| window.checked_frame(cx)).unwrap(); frame(cx, h); }
    rest(cx, h);
    let both = |cx: &mut TestAppContext, f: &dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| { let own_drawn = |cx: &mut TestAppContext| for _ in 0..2 { cx.run_until_parked(); cx.update_window(own, |_, window, cx| window.app_frame(cx)).unwrap(); };
        own_drawn(cx); builds(cx, h, |cx| { change(cx, h, &ws, |w, window, cx| f(w, window, cx)); own_drawn(cx); }) };
    let b = both(cx, &|w, _, cx| { w.terms.iter().find(|t| t.id == "t2").unwrap().surf.screen().process(b"a line\r\n"); w.on_term(TermEv::Changed("t2".into(), None), cx); });
    assert!(b.contains_key("own Term"), "its terminal: {b:?}");
    for p in ["Tree", "Center", "Claude", "Talk", "Box", "Status", "Title"] { assert!(!b.contains_key(p), "its output built the main window's {p}: {b:?}"); }
    let b = both(cx, &|w, window, cx| w.run_keymap_action("Tern.ToggleTheme", window, cx));
    assert!(b.contains_key("own Term") && b.contains_key("Center"), "{b:?}");
    cx.update_window(own, |_, window, cx| window.checked_frame(cx)).unwrap(); frame(cx, h);
}

/// The memory line reads the machine once every 4 seconds, however many tasks run and for however long. (Before, each
/// reading started one more reader: two programs each, more and more of them while a task ran, still working their way
/// through for ten seconds after it had ended.)
#[gpui_kit::test]
fn the_memory_is_read_by_one_reader(cx: &mut TestAppContext) {
    let (h, ws, _) = whole(cx, "parts-mem");
    cx.executor().allow_parking();
    let reads = || crate::ui::terminal::MEM_READS.with(|c| c.get());
    change(cx, h, &ws, |w, _, cx| for _ in 0..5 { w.schedule(cx); });
    cx.run_until_parked();
    let start = reads();
    for _ in 0..10 { cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked(); change(cx, h, &ws, |w, _, cx| w.schedule(cx)); cx.run_until_parked(); }
    let n = reads() - start;
    assert!((9..=11).contains(&n), "{n} readings in 40 seconds");
    // the tasks end: the reader ends
    change(cx, h, &ws, |w, _, cx| for id in ["t1", "t2"] { w.on_term(TermEv::Exit(id.into(), Some(0)), cx); });
    cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked();
    let end = reads();
    for _ in 0..5 { cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked(); }
    assert_eq!(reads(), end, "nothing runs, nothing is read");
}

/// A list that scrolls under a still pointer lights the row that comes under it; the pointer leaves the panel at once:
/// the row goes dark (`frame` compares with a fresh drawing).
#[gpui_kit::test]
fn a_row_goes_dark_when_the_pointer_leaves(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    let root = own_folder(&mut st, "parts-hover");
    for i in 0..80 { std::fs::write(format!("{root}/f{i:02}.txt"), "x").unwrap(); }
    let (h, _ws) = open(cx, st);
    for _ in 0..4 { frame(cx, h); }
    let tree = crate::ui::kit::PROBES.with(|p| p.borrow()["treebody"]);
    let at = tree.center();
    let mv = |cx: &mut TestAppContext, position| { cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position, pressed_button: None, modifiers: Default::default() }), cx); }).unwrap(); frame(cx, h); };
    mv(cx, at);
    for _ in 0..3 {
        cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent { position: at, delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-95.))), ..Default::default() }), cx); }).unwrap();
        frame(cx, h);
    }
    mv(cx, gpui_kit::point(tree.right() + gpui_kit::px(200.), at.y));
}

/// (0.18.1, review) A damaged database of conversations is told to the person, and what the window saves next is there.
#[gpui_kit::test]
fn a_damaged_chat_file_is_told(cx: &mut TestAppContext) {
    let f = state_file();
    std::fs::write(crate::core::chatstore::db_path(&f), [0xA5u8; 8192]).unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"kept in the state file"}]), json!({})));
    frame(cx, h);
    let t = cx.read(|cx| ws.read(cx).toast.clone()).expect("a toast").to_string();
    assert!(t.starts_with("Some chats could not be read") && t.contains("state.unreadable-"), "{t}");
    cx.update(|cx| ws.update(cx, |w, _| { w.saved.projects[0].sessions[0].convo.msgs.push(Msg::Text { text: "said later".into(), streaming: false, open: false }); w.save_now(); }));
    let mut s = crate::core::store::load_file(&f, || None); assert!(s.projects[0].sessions[0].convo.msgs.is_empty(), "the state file goes without them");
    let _ = crate::core::chatstore::Saver::open(&f, &mut s, true); assert_eq!(s.projects[0].sessions[0].convo.msgs.len(), 2);
}

/// (0.18.1, review) Two conversations side by side: a letter to Claude, its cursor's blink, the session's timers and a
/// word in the other chat draw only what changed; a word is drawn in the frame it came.
#[gpui_kit::test]
fn only_the_conversation_that_changed_is_drawn(cx: &mut TestAppContext) {
    let long = |k: &str| (0..40).flat_map(|i| [json!({"kind": "user", "text": format!("question {i} {k}")}), json!({"kind": "text", "text": format!("answer {i} {k}\n\n- one\n- two")})]).collect::<Vec<_>>();
    let mut st = state(json!(long("a")), json!({}));
    let root = own_folder(&mut st, "parts-two"); let file = format!("{root}/a.py");
    st["projects"][0]["tabs"] = json!([{"path": file}]); st["projects"][0]["active"] = json!(file);
    let mut two = st["projects"][0]["sessions"][0].clone(); two["id"] = json!("s2"); two["title"] = json!("Two"); two["msgs"] = json!(long("b"));
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(two); st["projects"][0]["split"] = json!("2c"); st["projects"][0]["panes"] = json!(["s", "s2"]);
    let (h, ws) = open(cx, st);
    still_bars(cx);
    // (only a window in use hears that a text box lost the keyboard: its cursor stops blinking)
    cx.update_window(h, |_, window, _| window.activate_window()).unwrap();
    change(cx, h, &ws, |w, _, cx| { w.show_claude = true; cx.notify(); });
    let app = |cx: &mut TestAppContext| for _ in 0..2 { cx.run_until_parked(); cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap(); };
    for _ in 0..4 { frame(cx, h); }
    // (what a new window looks at once, in its first seconds, is done)
    for _ in 0..5 { cx.executor().advance_clock(std::time::Duration::from_secs(1)); frame(cx, h); }
    assert_eq!(cx.read(|cx| ws.read(cx).panes_ui.len()), 2, "both are on screen");
    let lists = |cx: &mut TestAppContext, f: &dyn Fn(&mut TestAppContext)| { let n = || crate::ui::chat::LIST_RENDERS.with(|c| c.get()); let b = n(); f(cx); app(cx); n() - b };
    let inp = cx.read(|cx| ws.read(cx).panes_ui["s"].input.clone());
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.focus(window, cx))).unwrap(); app(cx); app(cx);
    // (GPUI itself draws the window again when the keyboard takes over from the pointer: the first letter)
    cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap(); app(cx);
    assert_eq!(lists(cx, &|cx| for _ in 0..5 { cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap(); }), 0, "five letters to Claude");
    assert_eq!(lists(cx, &|cx| for _ in 0..20 { cx.executor().advance_clock(std::time::Duration::from_millis(250)); app(cx); }), 0, "five seconds of a blinking cursor");
    // Claude works in the second one: each word draws it once, in the same frame, and never the first one
    change(cx, h, &ws, |w, window, cx| { w.sess_mut("s2").unwrap().convo.status = Status::Working; cx.notify();
        w.on_engine("s2".into(), line(json!({"type": "stream_event", "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}})), window, cx); w.on_engine("s2".into(), delta("One "), window, cx); });
    app(cx); app(cx); app(cx);
    for word in ["two ", "three ", "four "] {
        let first = talks("s");
        let n = lists(cx, &|cx| { change(cx, h, &ws, |w, window, cx| w.on_engine("s2".into(), delta(word), window, cx)); let n = crate::ui::chat::LIST_RENDERS.with(|c| c.get()); cx.run_until_parked(); cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap(); assert!(crate::ui::chat::LIST_RENDERS.with(|c| c.get()) > n, "in the first frame"); });
        assert_eq!(n, 1, "a word in the other chat draws it once"); assert_eq!(talks("s"), first, "and never the first one");
    }
    frame(cx, h);
    change(cx, h, &ws, |w, window, cx| { w.sess_mut("s2").unwrap().convo.status = Status::Done; let d = w.editors.docs[&file].state.clone(); d.update(cx, |s, cx| s.focus(window, cx)); cx.notify(); });
    cx.executor().advance_clock(std::time::Duration::from_secs(2)); app(cx); app(cx);
    // (the first letter marks the file as changed)
    cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap(); rest(cx, h);
    let b = builds(cx, h, |cx| for _ in 0..5 { cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap(); });
    assert!(!b.keys().any(|k| ["Claude", "Talk", "Box"].contains(&k.as_str())) && b.contains_key("Center"), "letters in the editor: {b:?}");
    frame(cx, h);
    for _ in 0..3 { change(cx, h, &ws, |w, _, cx| w.redraw(crate::ui::parts::CLAUDE, cx)); cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap(); cx.update_window(h, |_, window, cx| window.checked_frame(cx)).unwrap(); cx.executor().advance_clock(std::time::Duration::from_secs(2)); app(cx); change(cx, h, &ws, |w, _, cx| w.redraw(crate::ui::parts::TREE, cx)); app(cx); }
}

/// Part `p` of window `win` is told that it changed by `f` itself: not by what happens to come after it (git's status read
/// again, GPUI's own drawing at each press), which would hide a part that is forgotten.
fn told(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, win: u64, p: Part, f: impl FnOnce(&mut TestAppContext)) -> bool {
    rest(cx, h);
    let v = cx.read(|cx| ws.read(cx).part_view(win, p)).expect("the part is on screen");
    let n = std::rc::Rc::new(std::cell::Cell::new(0)); let n2 = n.clone(); let sub = cx.update(|cx| cx.observe(&v, move |_, _| n2.set(n2.get() + 1)));
    f(cx); let told = n.get() > 0; drop(sub); told
}
fn press_at(cx: &mut TestAppContext, h: AnyWindowHandle, position: gpui_kit::Point<gpui_kit::Pixels>) {
    cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent { button: gpui_kit::MouseButton::Left, position, modifiers: Default::default(), click_count: 1, first_mouse: false }), cx); }).unwrap();
}

/// (0.18.1, review) A picture of a Markdown preview that changes on disk is read and drawn again by itself.
#[gpui_kit::test]
fn a_previewed_picture_that_changes_is_drawn_again(cx: &mut TestAppContext) {
    let svg = |c: &str| format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"20\"><rect width=\"20\" height=\"20\" fill=\"{c}\"/></svg>");
    let mut st = state(json!([]), json!({}));
    let root = own_folder(&mut st, "parts-pic"); let (md, pic) = (format!("{root}/r.md"), format!("{root}/p.svg"));
    std::fs::write(&md, "# Title\n\n![pic](p.svg)\n").unwrap(); std::fs::write(&pic, svg("red")).unwrap();
    st["projects"][0]["tabs"] = json!([{"path": md}]); st["projects"][0]["active"] = json!(md); 
    let (h, ws) = open(cx, st);
    change(cx, h, &ws, |w, _, cx| w.set_md_mode(&md, crate::ui::mdview::Mode::Preview, cx));
    wait_for(cx, h, "the picture", |_| crate::ui::mdview::has_picture(&pic));
    rest(cx, h);
    std::fs::write(&pic, svg("blue")).unwrap();
    assert!(told(cx, h, &ws, MAIN, Part::Center, |cx| change(cx, h, &ws, |w, _, cx| { w.fs_apply(&root, &[pic.clone()], false, false, cx); assert!(!crate::ui::mdview::has_picture(&pic), "the old one is let go"); })), "the preview is drawn again");
    // (as the app draws: nothing else asks for it)
    for _ in 0..100 { if crate::ui::mdview::has_picture(&pic) { break } std::thread::sleep(std::time::Duration::from_millis(20)); cx.run_until_parked(); cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap(); }
    assert!(crate::ui::mdview::has_picture(&pic), "the new one is read");
}

/// (0.18.1, review) "Restart … to use …?" over the editor goes with Later, and the debugger's list of configurations
/// with a click elsewhere (the next test): each is drawn in a part of its own, not over the window.
#[gpui_kit::test]
fn later_takes_the_restart_bar_away(cx: &mut TestAppContext) {
    let (h, ws, file) = whole(cx, "parts-close");
    let root = file.rsplit_once('/').unwrap().0.to_string();
    change(cx, h, &ws, |w, _, cx| { w.lang.rt_ask = vec![crate::core::lsp::RtChange { key: format!("{root}::py"), label: "Pyright".into(), runtime: "Python 3.13".into(), value: Some("x".into()) }]; cx.notify(); });
    clear_probes(); frame(cx, h); assert!(drawn("lh-restart"));
    let at = crate::ui::kit::PROBES.with(|p| p.borrow()["lh-restart-later"]).center();
    press_at(cx, h, at); cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap();
    assert!(told(cx, h, &ws, MAIN, Part::Center, |cx| { cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button: gpui_kit::MouseButton::Left, position: at, modifiers: Default::default(), click_count: 1 }), cx); }).unwrap(); }), "Later tells the editor's part");
    assert!(cx.read(|cx| ws.read(cx).lang.rt_ask.is_empty()));
    clear_probes(); frame(cx, h); assert!(!drawn("lh-restart"), "Later: the bar is gone");
    frame(cx, h);
}
#[gpui_kit::test]
fn a_click_elsewhere_closes_the_debuggers_list(cx: &mut TestAppContext) {
    let (h, ws, _) = whole(cx, "parts-dbg");
    change(cx, h, &ws, |w, _, cx| { w.dbg.shown = true; w.dbg.picker = true; cx.notify(); });
    frame(cx, h); assert!(drawn("dbg-config"));
    let tree = crate::ui::kit::PROBES.with(|p| p.borrow()["treebody"]);
    assert!(told(cx, h, &ws, MAIN, Part::Debug, |cx| press_at(cx, h, gpui_kit::point(tree.center().x, tree.bottom() - gpui_kit::px(6.)))), "a press in the tree closes the list");
    assert!(!cx.read(|cx| ws.read(cx).dbg.picker));
    frame(cx, h);
}

/// (0.18.1, review) A file that could not be opened and is made later appears by itself, in the second group of a split
/// editor and in a window of its own too.
#[gpui_kit::test]
fn a_file_made_later_appears_in_every_group_and_window(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    let root = own_folder(&mut st, "parts-later"); let (a, b, c) = (format!("{root}/a.py"), format!("{root}/later.py"), format!("{root}/own.py"));
    st["projects"][0]["tabs"] = json!([{"path": a}, {"path": c}]); st["projects"][0]["active"] = json!(a);
    st["projects"][0]["editorSplit"] = json!({"down": false, "focus": 0, "groups": [{"tabs": []}, {"tabs": [b], "active": b}]});
    let (h, ws) = open(cx, st);
    for _ in 0..3 { frame(cx, h); }
    let id = change(cx, h, &ws, |w, _, cx| w.move_to_new_window(Piece { kind: "file".into(), id: c.clone(), pid: "p".into() }, None, cx));
    cx.run_until_parked();
    let own = cx.read(|cx| ws.read(cx).wins.handle_of(id)).expect("its window");
    let both = |cx: &mut TestAppContext| for _ in 0..3 { for w in [own, h] { cx.run_until_parked(); cx.update_window(w, |_, window, cx| window.app_frame(cx)).unwrap(); } };
    both(cx);
    for f in [&b, &c] { assert!(cx.read(|cx| ws.read(cx).editors.failed.contains(f)), "{f} is not there yet"); }
    for (f, win) in [(&b, MAIN), (&c, id)] {
        both(cx); std::fs::write(f, "x = 1\n").unwrap();
        assert!(told(cx, h, &ws, win, Part::Center, |cx| change(cx, h, &ws, |w, _, cx| w.fs_apply(&root, &[f.clone()], false, false, cx))), "{f}: where it shows is drawn again");
        both(cx);
        assert!(cx.read(|cx| ws.read(cx).editors.docs.contains_key(f)), "{f} is opened by itself");
    }
}

/// (0.18.1, review) Keys, the wheel, a press and a selection in a terminal draw the terminal, never the whole window.
#[gpui_kit::test]
fn a_hand_in_the_terminal_draws_the_terminal_only(cx: &mut TestAppContext) {
    let (h, ws, _) = whole(cx, "parts-hand");
    change(cx, h, &ws, |w, _, _| { w.saved.settings.copy_on_select = false; let lines: String = (0..200).map(|i| format!("line {i}\r\n")).collect(); w.terms[0].surf.screen().process(lines.as_bytes()); }); frame(cx, h);
    let at = cx.read(|cx| ws.read(cx).terms[0].surf.bounds.get()).expect("the terminal is on screen").center();
    let ev = |cx: &mut TestAppContext, e: gpui_kit::PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); };
    let mv = |x: f32, b| gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position: at + gpui_kit::point(gpui_kit::px(x), gpui_kit::px(0.)), pressed_button: b, modifiers: Default::default() });
    // (the pointer and the keyboard are there before)
    ev(cx, mv(0., None)); press_at(cx, h, at); ev(cx, gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button: gpui_kit::MouseButton::Left, position: at, modifiers: Default::default(), click_count: 1 })); frame(cx, h);
    rest(cx, h);
    let all = std::rc::Rc::new(std::cell::Cell::new(0)); { let all = all.clone(); cx.update(|cx| cx.observe(&ws, move |_, _| all.set(all.get() + 1)).detach()); }
    let only = |cx: &mut TestAppContext, what: &str, strict: bool, f: &dyn Fn(&mut TestAppContext)| { all.set(0); let b = builds(cx, h, |cx| f(cx)); assert_eq!(all.get(), 0, "{what}: everything was told to be drawn"); assert!(b.contains_key("Term"), "{what}: {b:?}");
        // (GPUI draws the window once by itself at each press and release, for its own text selection)
        if strict { assert_eq!(names(&b), ["Term"], "{what}: {b:?}"); } rest(cx, h); };
    only(cx, "the wheel", true, &|cx| ev(cx, gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent { position: at, delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., 3.)), ..Default::default() })));
    only(cx, "a press", false, &|cx| press_at(cx, h, at));
    only(cx, "a drag", true, &|cx| ev(cx, mv(60., Some(gpui_kit::MouseButton::Left))));
    assert!(cx.read(|cx| ws.read(cx).terms[0].surf.sel.is_some()), "text is selected");
    only(cx, "its end", false, &|cx| ev(cx, gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button: gpui_kit::MouseButton::Left, position: at, modifiers: Default::default(), click_count: 1 })));
    only(cx, "a key", false, &|cx| cx.update_window(h, |_, window, cx| window.hand_press("ctrl-a", cx)).unwrap());
    frame(cx, h);
}

/// (0.18.1, review) Chats side by side: the pointer goes from one to the other, so text is selected in the other one now.
/// Both conversations are drawn for it, once, and nothing else; moving on inside it draws nothing.
#[gpui_kit::test]
fn the_pointer_in_another_chat_draws_the_two_conversations(cx: &mut TestAppContext) {
    let (h, ws) = two_chats(cx, "parts-point");
    let at = |sid: &str| crate::ui::kit::PROBES.with(|p| p.borrow()[&format!("{sid}:1:md")]).center();
    let (one, two) = (at("s"), at("s2"));
    let mv = |cx: &mut TestAppContext, position| { cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position, pressed_button: None, modifiers: Default::default() }), cx); }).unwrap(); };
    mv(cx, one); frame(cx, h); rest(cx, h);
    let right = gpui_kit::point(gpui_kit::px(4.), gpui_kit::px(0.));
    mv(cx, one + right); rest(cx, h);
    let b = builds(cx, h, |cx| mv(cx, two));
    assert_eq!(cx.read(|cx| ws.read(cx).chat.sel_pane.clone()).as_deref(), Some("s2"));
    assert_eq!(names(&b), ["Talk"], "{b:?}");
    frame(cx, h); mv(cx, two + right); rest(cx, h);
    let b = builds(cx, h, |cx| mv(cx, two + right + right));
    assert!(b.is_empty(), "inside the same chat: {b:?}");
    frame(cx, h);
}
/// Two conversations of 40 questions side by side.
fn two_chats(cx: &mut TestAppContext, tag: &str) -> (AnyWindowHandle, Entity<Workspace>) {
    let long = |k: &str| (0..40).flat_map(|i| [json!({"kind": "user", "text": format!("question {i} {k}")}), json!({"kind": "text", "text": format!("answer {i} {k}\n\n- one\n- two")})]).collect::<Vec<_>>();
    let mut st = state(json!(long("a")), json!({})); own_folder(&mut st, tag);
    let mut two = st["projects"][0]["sessions"][0].clone(); two["id"] = json!("s2"); two["title"] = json!("Two"); two["msgs"] = json!(long("b"));
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(two); st["projects"][0]["split"] = json!("2c"); st["projects"][0]["panes"] = json!(["s", "s2"]);
    let (h, ws) = open(cx, st);
    still_bars(cx);
    cx.update_window(h, |_, window, _| window.activate_window()).unwrap();
    change(cx, h, &ws, |w, _, cx| { w.show_claude = true; for u in ["s", "s2"] { if let Some(u) = w.panes_ui.get(u) { u.scroller.clone().update(cx, |s, cx| s.scroll_to_item(0, cx)); } } cx.notify(); });
    for _ in 0..3 { frame(cx, h); }
    change(cx, h, &ws, |w, _, cx| for u in ["s", "s2"] { w.panes_ui[u].scroller.clone().update(cx, |s, cx| s.scroll_to_item(0, cx)); });
    for _ in 0..5 { cx.executor().advance_clock(std::time::Duration::from_secs(1)); frame(cx, h); }
    (h, ws)
}

/// (0.18.1, review) A conversation that goes to a window of its own, is written in there and comes back is right in both
/// windows: each keeps a drawing of its own and compares it with what the conversation is now.
#[gpui_kit::test]
fn a_conversation_is_never_behind_in_any_window(cx: &mut TestAppContext) {
    let (h, ws) = two_chats(cx, "parts-wins");
    let id = change(cx, h, &ws, |w, _, cx| w.move_to_new_window(Piece { kind: "session".into(), id: "s2".into(), pid: "p".into() }, None, cx));
    cx.run_until_parked();
    let own = cx.read(|cx| ws.read(cx).wins.handle_of(id)).expect("its window");
    let both = |cx: &mut TestAppContext| for _ in 0..2 { cx.run_until_parked(); cx.update_window(own, |_, window, cx| window.checked_frame(cx)).unwrap(); frame(cx, h); };
    both(cx);
    change(cx, h, &ws, |w, window, cx| { w.sess_mut("s2").unwrap().convo.status = Status::Working; cx.notify();
        w.on_engine("s2".into(), line(json!({"type": "stream_event", "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}})), window, cx); w.on_engine("s2".into(), delta("One "), window, cx); });
    both(cx); both(cx);
    for word in ["two ", "three "] {
        let (before, b4) = (built(), talks("s"));
        change(cx, h, &ws, |w, window, cx| w.on_engine("s2".into(), delta(word), window, cx));
        for _ in 0..3 { cx.run_until_parked(); for w in [own, h] { cx.update_window(w, |_, window, cx| window.app_frame(cx)).unwrap(); } }
        let b = built(); assert_eq!(b["own Talk"] - before["own Talk"], 1, "once, in its own window"); assert_eq!(talks("s"), b4, "not the other one"); assert_eq!(b["Talk"], before["Talk"], "nor in the main window");
    }
    both(cx);
    change(cx, h, &ws, |w, window, cx| { let _ = window; w.win_remove(id, cx); }); cx.run_until_parked();
    for _ in 0..3 { frame(cx, h); }
    assert!(cx.read(|cx| ws.read(cx).parts_talks(MAIN).contains(&"s2".to_string())), "it is back beside the other one");
}

/// (0.18.1) Searching a conversation reads each message once: while Claude writes, only what it writes.
#[gpui_kit::test]
fn a_search_reads_each_message_once(cx: &mut TestAppContext) {
    let (h, ws) = two_chats(cx, "parts-find");
    let reads = || crate::ui::chat::FIND_READS.with(|c| c.get());
    change(cx, h, &ws, |w, window, cx| w.open_find("s", window, cx)); frame(cx, h);
    let n = reads(); cx.update_window(h, |_, window, cx| window.hand_input("a", cx)).unwrap(); frame(cx, h);
    assert_eq!(reads() - n, 80, "80 messages");
    let n = reads(); for _ in 0..3 { change(cx, h, &ws, |_, _, cx| cx.notify()); frame(cx, h); } assert_eq!(reads(), n, "drawn again, not read again");
    change(cx, h, &ws, |w, _, cx| { w.sess_mut("s").unwrap().convo.msgs.push(Msg::Text { text: "a banana".into(), streaming: false, open: false }); cx.notify(); }); frame(cx, h);
    assert_eq!(reads(), n + 1, "the new one");
}

/// (0.18.1, Part C) A long column builds only the rows in view, however many there are: a database with 3,000 tables, 700
/// changed files in Review and in Commit. (Each row of 3,000 was built at every frame: 80 ms, and 190 ms to open Review.)
#[gpui_kit::test]
fn a_long_list_builds_only_the_rows_in_view(cx: &mut TestAppContext) {
    let built = |cx: &mut TestAppContext, h, what: &str| { crate::ui::kit::LONG_ROWS.with(|c| c.set(0)); clear_probes(); frame(cx, h); let n = crate::ui::kit::LONG_ROWS.with(|c| c.get()); assert!((10..600).contains(&n), "{what}: {n} rows built"); };
    let rows = |start: &str| crate::ui::kit::PROBES.with(|p| p.borrow().keys().filter(|k| k.starts_with(start)).count());
    let mut st = db_state(json!([db_conn("big", "local")]));
    let root = own_folder(&mut st, "parts-long");
    let git = |a: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&root).args(["-c", "user.email=t@t", "-c", "user.name=t", "-c", "commit.gpgsign=false"]).args(a).output().unwrap().status.success());
    let _ = std::fs::remove_dir_all(format!("{root}/.git")); git(&["init", "-q"]); git(&["add", "a.py"]); git(&["commit", "-qm", "one"]);
    for i in 0..700 { std::fs::write(format!("{root}/new{i:03}.txt"), "x\n").unwrap(); }
    let (h, ws) = open(cx, st); frame(cx, h);
    // the tables
    change(cx, h, &ws, |w, _, cx| {
        w.center = crate::ui::shell::Center::Database; w.db.databases.insert("big".into(), Ok(vec!["shop".into()]));
        w.db.tables.insert("big\u{1}shop".into(), (0..3000).map(|i| crate::core::db::driver::TableInfo { name: format!("t{i:04}"), kind: "table".into(), ..Default::default() }).collect());
        w.db.expanded.insert("big".into()); w.db.expanded.insert("big\u{1}shop".into()); cx.notify();
    });
    built(cx, h, "3,000 tables");
    let n = rows("dbt-"); assert!((10..80).contains(&n), "{n} rows of 3,000 tables");
    let at = crate::ui::kit::PROBES.with(|p| p.borrow()["dbt-0-0-3"]).center();
    let wheel = |cx: &mut TestAppContext, at, dy: f32| { cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent { position: at, delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(dy))), ..Default::default() }), cx); }).unwrap(); clear_probes(); frame(cx, h); };
    wheel(cx, at, -200_000.); assert!(drawn("dbt-0-0-2999") && !drawn("dbt-0-0-3"), "the wheel goes to the last one");
    // the place stays when something else is drawn, and a new table comes
    change(cx, h, &ws, |w, _, cx| { w.db.tables.get_mut("big\u{1}shop").unwrap().push(Default::default()); cx.notify(); }); clear_probes(); frame(cx, h);
    assert!(drawn("dbt-0-0-2990") && !drawn("dbt-0-0-3"), "it stays where it was");
    // Review
    change(cx, h, &ws, |w, _, cx| { w.refresh_git(); w.toggle_view(crate::ui::shell::Center::Review, cx); });
    wait_for(cx, h, "the changed files", |cx| cx.read(|cx| ws.read(cx).review_ui.as_ref().is_some_and(|u| u.files.len() >= 700)));
    built(cx, h, "Review"); let n = rows("rvf-"); assert!((10..80).contains(&n), "{n} rows of 700 changed files");
    let first = crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(k, _)| k.starts_with("rvf-")).map(|(_, b)| b.center()).min_by(|a, b| a.y.partial_cmp(&b.y).unwrap())).unwrap();
    wheel(cx, first, -200_000.); assert!(drawn("rvf-new699.txt"), "the wheel goes to the last one");
    // (its changes are read from the click on, not from the next frame)
    cx.update_window(h, |_, _, cx| ws.update(cx, |w, cx| {
        let review = crate::ui::shell::Center::Review; w.toggle_view(review, cx); w.review_nonce += 1; assert!(w.remote.patches.values().all(|p| p.is_some()));
        w.toggle_view(review, cx); assert!(w.remote.patches.values().any(|p| p.is_none()), "read at once");
    })).unwrap();
    // Commit
    change(cx, h, &ws, |w, window, cx| w.open_overlay("commit", window, cx));
    wait_for(cx, h, "the files to commit", |_| drawn("cm-f-0"));
    built(cx, h, "Commit"); let n = rows("cm-f-"); assert!((5..60).contains(&n), "{n} rows of the files to commit");
}

/// (0.18.1, review) The message box is as high as its message when the panel's edge is dragged or the window made
/// narrower with a long draft in it: the field wraps its text only while it is laid out, after its height was taken.
#[gpui_kit::test]
fn a_long_message_fits_its_box_when_the_panel_gets_narrower(cx: &mut TestAppContext) {
    let (h, ws) = two_chats(cx, "parts-draft");
    let text = "The total is worked out from the order's lines, then the discount is taken off. ".repeat(5);
    change(cx, h, &ws, |w, window, cx| { w.project_mut().unwrap().split = String::new(); w.saved.show_tree = true; w.saved.layout.tree = 300.; let i = w.panes_ui["s"].input.clone(); i.update(cx, |i, cx| i.set_value(&text, window, cx)); cx.notify(); });
    for _ in 0..3 { frame(cx, h); }
    let high = |cx: &mut TestAppContext| cx.read(|cx| { let f = ws.read(cx).panes_ui["s"].input.read(cx); (f.input_bounds().size.height, f.line_height().unwrap() * f.display_map().wrap_row_count() as f32) });
    let (was, _) = high(cx); let foot = || crate::ui::kit::PROBES.with(|p| p.borrow()["comp-s"]).bottom(); let foot0 = foot();
    for (tree, taller) in [(560., true), (300., false)] {
        change(cx, h, &ws, |w, _, cx| { w.saved.layout.tree = tree; cx.notify(); });
        // (only the frames the app asks for: it is not drawn again "just in case")
        cx.run_until_parked(); while cx.update_window(h, |_, window, cx| window.simulate_next_frame(cx)).unwrap() > 0 { cx.run_until_parked(); }
        let (box_h, lines) = high(cx);
        let most = cx.read(|cx| ws.read(cx).panes_ui["s"].input.read(cx).line_height().unwrap()) * 12.; // (it scrolls from there)
        assert!(box_h >= lines.min(most) - gpui_kit::px(0.5), "{lines:?} of text in a box of {box_h:?}");
        assert_eq!(foot(), foot0, "it stands at the panel's bottom (tree {tree})");
        assert!(if taller { box_h > was } else { box_h == was }, "{box_h:?}, it was {was:?}");
        cx.update_window(h, |_, window, cx| window.checked_frame(cx)).unwrap();
    }
}
