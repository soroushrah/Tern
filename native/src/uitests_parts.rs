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

fn built() -> BTreeMap<String, u64> { BUILT.with(|b| b.borrow().iter().map(|((w, p), n)| (if *w == MAIN { format!("{p:?}") } else { format!("own {p:?}") }, *n)).collect()) }
/// The parts built while `f` runs and the frames after it are drawn, as the app draws them.
fn builds(cx: &mut TestAppContext, h: AnyWindowHandle, f: impl FnOnce(&mut TestAppContext)) -> BTreeMap<String, u64> {
    let before = built();
    f(cx);
    for _ in 0..3 { cx.run_until_parked(); cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap(); }
    built().into_iter().filter_map(|(k, n)| { let d = n - before.get(&k).copied().unwrap_or(0); (d > 0).then_some((k, d)) }).collect()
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
    // (a scroll bar fades by real time, which a test's clock does not move: here they stay)
    cx.update(|cx| { let g = gpui_base::Theme::global_mut(cx); g.scrollbar = g.scrollbar.clone().with_mode(gpui_base::ScrollbarMode::Always); });
    change(cx, h, &ws, |w, _, cx| { w.show_claude = true; let (a, b) = (tab(cx, "t1", RunState::Running), tab(cx, "t2", RunState::Running)); w.terms.push(a); w.terms.push(b); w.active_term = Some("t1".into()); w.show_term = true; cx.notify(); });
    for _ in 0..3 { frame(cx, h); }
    // (what a new window looks at once, in its first seconds, is done)
    for _ in 0..5 { cx.executor().advance_clock(std::time::Duration::from_secs(1)); frame(cx, h); }
    for p in ["Title", "Rail", "Tree", "Center", "Claude", "Term", "Status"] { assert!(built().contains_key(p), "{p} is on screen: {:?}", built()); }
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
    cx.update_window(h, |_, window, cx| window.blur(cx)).unwrap(); frame(cx, h);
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
        assert_eq!(names(&b), ["Claude"], "a word from Claude: {b:?}");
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
    cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap(); frame(cx, h);
    let b = builds(cx, h, |cx| cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap());
    for p in ["Tree", "Claude", "Term", "Title", "Rail"] { assert!(!b.contains_key(p), "a letter in the editor built {p}: {b:?}"); }
    assert!(b.contains_key("Center"), "{b:?}");
    let inp = cx.read(|cx| ws.read(cx).panes_ui["s"].input.clone());
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.focus(window, cx))).unwrap(); frame(cx, h); frame(cx, h);
    cx.executor().advance_clock(std::time::Duration::from_secs(3)); frame(cx, h);
    let held = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.clone());
    let b = builds(cx, h, |cx| { cx.update_window(h, |_, window, cx| window.hand_input("x", cx)).unwrap(); assert!(!cx.read(|cx| ws.read(cx).chat.dirty), "a letter to Claude does not write Tern's state"); });
    assert_eq!(names(&b), ["Claude"], "a letter to Claude: {b:?}");
    let now = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.clone());
    assert!(held.shared().iter().zip(now.shared()).all(|(a, b)| std::sync::Arc::ptr_eq(a, b)), "and copies none of its messages");
}

/// What changes the whole window builds every part of it: the theme, the interface's size, another project.
#[gpui_kit::test]
fn what_changes_everything_builds_everything(cx: &mut TestAppContext) {
    let (h, ws, _) = whole(cx, "parts-all");
    let all = ["Center", "Claude", "Rail", "Status", "Term", "Title", "Tree"];
    for act in ["Tern.ToggleTheme", "Tern.ZoomIn", "Tern.ZoomOut", "Tern.ToggleTheme"] {
        let b = builds(cx, h, |cx| change(cx, h, &ws, |w, window, cx| w.run_keymap_action(act, window, cx)));
        assert_eq!(names(&b), all, "{act}: {b:?}");
        frame(cx, h);
    }
    // the fonts of the terminal and the chat
    for f in [|w: &mut Workspace| w.saved.settings.term_font += 2, |w: &mut Workspace| w.saved.settings.chat_size += 2.] {
        let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| { f(w); w.persist(); cx.notify(); }));
        assert_eq!(names(&b), all, "{b:?}");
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
    let diag = serde_json::from_value(json!([{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 3}}, "severity": 1, "message": "no"}])).unwrap();
    let b = builds(cx, h, |cx| change(cx, h, &ws, |w, _, cx| w.on_lsp(crate::core::lsp::Event::Diagnostics(crate::core::lsp::uri_of(&file), diag), cx)));
    assert!(b.contains_key("Center"), "{b:?}");
    frame(cx, h);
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
    let both = |cx: &mut TestAppContext, f: &dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| { let own_drawn = |cx: &mut TestAppContext| for _ in 0..2 { cx.run_until_parked(); cx.update_window(own, |_, window, cx| window.app_frame(cx)).unwrap(); };
        own_drawn(cx); builds(cx, h, |cx| { change(cx, h, &ws, |w, window, cx| f(w, window, cx)); own_drawn(cx); }) };
    let b = both(cx, &|w, _, cx| { w.terms.iter().find(|t| t.id == "t2").unwrap().surf.screen().process(b"a line\r\n"); w.on_term(TermEv::Changed("t2".into(), None), cx); });
    assert!(b.contains_key("own Term"), "its terminal: {b:?}");
    for p in ["Tree", "Center", "Claude", "Status", "Title"] { assert!(!b.contains_key(p), "its output built the main window's {p}: {b:?}"); }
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
    let f = std::env::temp_dir().join(format!("tern-uitest-{}-{:?}.json", std::process::id(), std::thread::current().id()));
    std::fs::write(crate::core::chatstore::db_path(&f), [0xA5u8; 8192]).unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"kept in the state file"}]), json!({})));
    frame(cx, h);
    let t = cx.read(|cx| ws.read(cx).toast.clone()).expect("a toast").to_string();
    assert!(t.starts_with("Some chats could not be read") && t.contains("state.unreadable-"), "{t}");
    cx.update(|cx| ws.update(cx, |w, _| { w.saved.projects[0].sessions[0].convo.msgs.push(Msg::Text { text: "said later".into(), streaming: false, open: false }); w.save_now(); }));
    let mut s = crate::core::store::load_file(&f, || None); assert!(s.projects[0].sessions[0].convo.msgs.is_empty(), "the state file goes without them");
    let _ = crate::core::chatstore::Saver::open(&f, &mut s, true); assert_eq!(s.projects[0].sessions[0].convo.msgs.len(), 2);
}
