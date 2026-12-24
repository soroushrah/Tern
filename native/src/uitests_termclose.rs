//! (0.18.1) Closing terminals: the menu's Close, Close Others and Close All, ⌥ on a tab's ✕, the two actions, and the one
//! question when something still runs (ui/termclose.rs), here and on another machine.
use crate::core::store::Piece;
use crate::ui::shell::Workspace;
use crate::ui::terminal::{RunState, TermTab};
use crate::uihands::Hands;
use crate::uitests::*;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, TestAppContext};
use serde_json::json;
use std::io::Write;

fn tabs(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, list: &[(&str, &str, Option<RunState>)]) {
    cx.update(|cx| ws.update(cx, |w, cx| {
        for (id, title, run) in list {
            let surf = crate::ui::termsurface::TermSurface::new(cx); surf.screen().process(b"[ended]\r\n"); // (a shell that ended: none is started for it)
            w.terms.push(TermTab { id: id.to_string(), proj: "p".into(), title: title.to_string(), cmd: run.map(|_| "npm run dev".into()), cwd: std::env::temp_dir().to_string_lossy().to_string(), surf, pty: None, run: *run, heavy: false, after: None, env: vec![], url: None });
        }
        w.active_term = list.first().map(|x| x.0.into()); w.show_term = true; cx.notify();
    }));
    frame(cx, h); frame(cx, h);
}
fn ids(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> { cx.read(|cx| ws.read(cx).terms.iter().map(|t| t.id.clone()).collect()) }
/// What the question names (tab, program), when it is there.
fn asked(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<Vec<(String, String)>> { cx.read(|cx| ws.read(cx).term_ask.as_ref().map(|a| a.running.clone())) }
fn at(name: &str) -> gpui_kit::Point<gpui_kit::Pixels> { crate::ui::kit::PROBES.with(|p| p.borrow().get(name).unwrap_or_else(|| panic!("{name} not drawn")).center()) }
fn drawn(cx: &mut TestAppContext, h: AnyWindowHandle, name: &str) -> bool { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); crate::ui::kit::PROBES.with(|p| p.borrow().contains_key(name)) }
fn press(cx: &mut TestAppContext, h: AnyWindowHandle, name: &str, button: MouseButton, modifiers: Modifiers) {
    frame(cx, h); let position = at(name);
    cx.update_window(h, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }), cx); window.app_frame(cx);
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: 1 }), cx); window.app_frame(cx);
    }).unwrap();
    cx.run_until_parked(); frame(cx, h);
}
fn menu(cx: &mut TestAppContext, h: AnyWindowHandle, tab: &str) { press(cx, h, &format!("tt-{tab}"), MouseButton::Right, Modifiers::default()); assert!(drawn(cx, h, "tm-close"), "the tab's menu"); }

#[gpui_kit::test]
fn a_terminals_menu_closes_it_the_others_or_all(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h);
    tabs(cx, h, &ws, &[("a", "One", None), ("b", "Two", None), ("c", "Three", None), ("d", "Four", Some(RunState::Ok))]);
    // another project's terminal is never touched
    cx.update(|cx| ws.update(cx, |w, cx| { let surf = crate::ui::termsurface::TermSurface::new(cx); w.terms.push(TermTab { id: "z".into(), proj: "elsewhere".into(), title: "Far".into(), cmd: None, cwd: "/".into(), surf, pty: None, run: None, heavy: false, after: None, env: vec![], url: None }); }));
    menu(cx, h, "a"); assert!(drawn(cx, h, "tm-new-window"), "what was in the menu stays");
    click(cx, h, "tm-close");
    assert_eq!(ids(cx, &ws), ["b", "c", "d", "z"], "Close: that one"); assert!(asked(cx, &ws).is_none(), "nothing runs in it: no question");
    menu(cx, h, "c"); click(cx, h, "tm-close-others");
    assert_eq!(ids(cx, &ws), ["c", "z"], "Close Others: it stays"); assert_eq!(cx.read(|cx| ws.read(cx).active_term.clone()).as_deref(), Some("c"), "and is shown");
    menu(cx, h, "c"); assert!(!drawn(cx, h, "tm-close-others"), "alone, there are no others");
    click(cx, h, "tm-close-all");
    assert_eq!(ids(cx, &ws), ["z"]); assert!(!cx.read(|cx| ws.read(cx).show_term), "the panel closes with its last tab");
}

/// ⌥ on ✕, and the two actions (Find Action, a shortcut).
#[gpui_kit::test]
fn option_and_the_actions_close_the_others_and_all(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h);
    tabs(cx, h, &ws, &[("a", "One", None), ("b", "Two", None), ("c", "Three", None)]);
    press(cx, h, "ttx-b", MouseButton::Left, Modifiers { alt: true, ..Default::default() });
    assert_eq!(ids(cx, &ws), ["b"], "⌥ on ✕: the others");
    let run = |cx: &mut TestAppContext, id: &str| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action(id, window, cx))).unwrap(); cx.run_until_parked(); frame(cx, h); };
    run(cx, "Tern.CloseOtherTerminals"); assert_eq!(ids(cx, &ws), ["b"], "alone: nothing to close");
    tabs(cx, h, &ws, &[("d", "Four", None), ("e", "Five", None)]);
    run(cx, "Tern.CloseOtherTerminals"); assert_eq!(ids(cx, &ws), ["d"], "the one shown stays");
    tabs(cx, h, &ws, &[("f", "Six", None)]);
    run(cx, "Tern.CloseAllTerminals"); assert!(ids(cx, &ws).is_empty());
    for (id, label) in [("Tern.CloseAllTerminals", "Close All Terminals"), ("Tern.CloseOtherTerminals", "Close Other Terminals")] { assert!(crate::core::keymap::DEFAULTS.iter().any(|a| a.0 == id && a.1 == label && a.2.is_empty()), "{label} is listed, with no key"); }
}

/// Tasks that run: one question for all of them that names them; Cancel and Esc close none, Close closes all.
#[gpui_kit::test]
fn running_tasks_are_asked_about_once(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h);
    tabs(cx, h, &ws, &[("a", "Shell", None), ("b", "Server", Some(RunState::Running)), ("c", "Watch", Some(RunState::Running)), ("d", "Built", Some(RunState::Ok))]);
    let both = vec![("Server".to_string(), "npm run dev".to_string()), ("Watch".into(), "npm run dev".into())];
    menu(cx, h, "a"); click(cx, h, "tm-close-all");
    assert_eq!(asked(cx, &ws), Some(both.clone())); assert!(drawn(cx, h, "tclose-r-1") && !drawn(cx, h, "tclose-r-2"));
    click(cx, h, "tclose-cancel"); assert!(asked(cx, &ws).is_none()); assert_eq!(ids(cx, &ws).len(), 4, "Cancel: none closes, the idle ones too");
    press(cx, h, "ttx-b", MouseButton::Left, Modifiers::default()); assert_eq!(asked(cx, &ws).map(|a| a.len()), Some(1), "✕ asks as well");
    cx.update_window(h, |_, window, cx| window.hand_press("escape", cx)).unwrap(); frame(cx, h); assert!(asked(cx, &ws).is_none(), "Esc: Cancel"); assert_eq!(ids(cx, &ws).len(), 4);
    menu(cx, h, "b"); click(cx, h, "tm-close-others"); assert_eq!(asked(cx, &ws), Some(both[1..].to_vec()), "only what closes is named");
    click(cx, h, "tclose-confirm"); assert_eq!(ids(cx, &ws), ["b"]);
    menu(cx, h, "b"); click(cx, h, "tm-close"); click(cx, h, "tclose-confirm"); assert!(ids(cx, &ws).is_empty());
}

/// A finger held on a tab opens its menu, and it stays when the finger lifts.
#[gpui_kit::test]
fn a_finger_held_on_a_terminals_tab_opens_its_menu(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h);
    tabs(cx, h, &ws, &[("a", "One", None), ("b", "Two", None)]);
    let position = at("tt-b");
    let touch = |cx: &mut TestAppContext, n: u64, phase| { cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::Touch(gpui_kit::TouchEvent { id: gpui_kit::TouchId(n), phase, position, ..Default::default() }), cx); }).unwrap(); };
    touch(cx, 1, gpui_kit::TouchPhase::Started); touch(cx, 1, gpui_kit::TouchPhase::Ended); frame(cx, h);
    assert!(!drawn(cx, h, "tm-close"), "a tap has no menu");
    touch(cx, 2, gpui_kit::TouchPhase::Started); cx.executor().advance_clock(std::time::Duration::from_secs(2)); cx.run_until_parked();
    wait_for(cx, h, "its menu", |cx| cx.read(|cx| ws.read(cx).wins.tab_menu.is_some()));
    touch(cx, 2, gpui_kit::TouchPhase::Ended); assert!(drawn(cx, h, "tm-close-others"), "it stays");
    click(cx, h, "tm-close-others"); assert_eq!(ids(cx, &ws), ["b"]);
}

/// A real shell: idle it closes at once; with a program in it, it is asked about, and Close ends the program.
#[gpui_kit::test]
fn a_shell_with_a_program_in_it_is_asked_about(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); own_folder(&mut st, "termclose");
    let (h, ws) = open(cx, st); frame(cx, h);
    let shell = |cx: &mut TestAppContext| { cx.update(|cx| ws.update(cx, |w, cx| w.open_term(cx))); frame(cx, h); wait_for(cx, h, "the shell", |cx| cx.read(|cx| ws.read(cx).terms.last().is_some_and(|t| t.pty.as_ref().is_some_and(|p| p.pid.is_some())))); cx.read(|cx| { let t = ws.read(cx).terms.last().unwrap(); (t.id.clone(), t.pty.as_ref().unwrap().pid) }) };
    let runs = |pid: Option<u32>| crate::core::termbusy::running(&[pid]).remove(0);
    let (idle, pid) = shell(cx);
    // (its start files may run something for a moment)
    wait_for(cx, h, "a prompt", |_| runs(pid).is_empty());
    click(cx, h, &format!("ttx-{idle}"));
    wait_for(cx, h, "closed", |cx| ids(cx, &ws).is_empty()); assert!(asked(cx, &ws).is_none(), "an idle shell closes without a question");
    let (id, pid) = shell(cx);
    cx.update(|cx| ws.update(cx, |w, _| { let p = w.terms[0].pty.as_mut().unwrap(); let _ = p.writer.write_all(b"sleep 317\r"); let _ = p.writer.flush(); }));
    wait_for(cx, h, "the program", |_| runs(pid) == ["sleep 317"]);
    click(cx, h, &format!("ttx-{id}"));
    wait_for(cx, h, "the question", |cx| asked(cx, &ws).is_some());
    assert_eq!(asked(cx, &ws), Some(vec![("Terminal 1".into(), "sleep 317".into())]));
    click(cx, h, "tclose-cancel"); assert_eq!(ids(cx, &ws), [id.clone()]); assert_eq!(runs(pid), ["sleep 317"], "Cancel: it goes on");
    menu(cx, h, &id); click(cx, h, "tm-close-all"); wait_for(cx, h, "the question", |cx| asked(cx, &ws).is_some());
    click(cx, h, "tclose-confirm"); assert!(ids(cx, &ws).is_empty());
    wait_for(cx, h, "the program's end", |_| runs(pid).is_empty());
}

/// A project on another machine: that machine says what runs in its shell; one that does not answer is asked about.
#[gpui_kit::test]
fn a_remote_projects_terminals_are_asked_about_too(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("termclose", "/usr/bin/false");
    let d = home.dir.join("site"); std::fs::create_dir_all(&d).unwrap();
    let mut st = state(json!([]), json!({}));
    let root = crate::core::remote::join(&home.id, &d.to_string_lossy());
    st["projects"][0]["root"] = json!(root);
    let (h, ws) = open(cx, st); frame(cx, h);
    let shell = |cx: &mut TestAppContext| { cx.update(|cx| ws.update(cx, |w, cx| w.open_term(cx))); frame(cx, h); wait_for(cx, h, "the shell there", |cx| cx.read(|cx| ws.read(cx).terms.last().is_some_and(|t| t.pty.as_ref().is_some_and(|p| p.remote.is_some())))); cx.read(|cx| ws.read(cx).terms.last().unwrap().id.clone()) };
    let there = |tid: &str| crate::core::remote::call_as::<Vec<Vec<String>>>(&root, "term_running", json!({ "tids": [tid] })).map(|v| v[0].clone());
    let a = shell(cx);
    cx.update(|cx| ws.update(cx, |w, _| { let p = w.terms[0].pty.as_mut().unwrap(); let _ = p.writer.write_all(b"sleep 318\r"); let _ = p.writer.flush(); }));
    wait_for(cx, h, "the program there", |_| there(&a).is_ok_and(|v| v == ["sleep 318"]));
    let b = shell(cx);
    wait_for(cx, h, "a prompt there", |_| there(&b).is_ok_and(|v| v.is_empty()));
    menu(cx, h, &b); click(cx, h, "tm-close"); wait_for(cx, h, "closed", |cx| ids(cx, &ws) == [a.clone()]); assert!(asked(cx, &ws).is_none(), "idle there: no question");
    press(cx, h, &format!("ttx-{a}"), MouseButton::Left, Modifiers::default());
    wait_for(cx, h, "the question", |cx| asked(cx, &ws).is_some());
    assert_eq!(asked(cx, &ws), Some(vec![("Terminal 1".into(), "sleep 318".into())]));
    click(cx, h, "tclose-cancel"); assert_eq!(ids(cx, &ws), [a.clone()]);
    press(cx, h, &format!("ttx-{a}"), MouseButton::Left, Modifiers::default());
    wait_for(cx, h, "the question", |cx| asked(cx, &ws).is_some());
    click(cx, h, "tclose-confirm"); assert!(ids(cx, &ws).is_empty());
    wait_for(cx, h, "its end there", |_| there(&a).is_ok_and(|v| v.is_empty()));
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
}

/// A terminal in a window of its own counts: Close All takes it (and its window), Close Others keeps it.
#[gpui_kit::test]
fn terminals_in_windows_of_their_own_close_too(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h);
    tabs(cx, h, &ws, &[("a", "One", None), ("b", "Two", None), ("c", "Three", Some(RunState::Running))]);
    let tear = |cx: &mut TestAppContext, id: &str| { let p = Piece { kind: "term".into(), id: id.into(), pid: "p".into() }; cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(p, None, cx))); cx.run_until_parked(); frame(cx, h); };
    tear(cx, "b"); assert_eq!(cx.read(|cx| ws.read(cx).wins.list.len()), 1);
    menu(cx, h, "a"); click(cx, h, "tm-close-others");
    assert_eq!(asked(cx, &ws).map(|a| a.len()), Some(1)); click(cx, h, "tclose-confirm");
    assert_eq!(ids(cx, &ws), ["a"]); assert!(cx.read(|cx| ws.read(cx).wins.list.is_empty()), "its window closed with it");
    tear(cx, "a"); let own = cx.read(|cx| ws.read(cx).wins.list[0].id);
    let wh = cx.read(|cx| ws.read(cx).wins.handle_of(own)).expect("its window");
    let gone = cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| w.win_should_close_pub(own, window, cx))).unwrap(); cx.run_until_parked();
    assert!(gone, "its red button: nothing runs in it"); assert!(ids(cx, &ws).is_empty() && cx.read(|cx| ws.read(cx).wins.list.is_empty()));
}
