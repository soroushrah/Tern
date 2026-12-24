//! (0.18.1) Closing a project ends what this window runs for it, after one question that names it; what runs elsewhere (another
//! machine, the background engine) goes on, is never named, and is back when the project is opened again
//! (ui/projclose.rs).
use crate::ui::shell::Workspace;
use crate::ui::terminal::{RunState, TermTab};
use crate::core::store::Piece;
use crate::uitests::*;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use serde_json::json;
use std::io::Write;

type Running = Vec<(String, String)>;
fn asked(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<Running> { cx.read(|cx| ws.read(cx).wins.close_ask.as_ref().map(|a| a.running.clone())) }
fn names(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> { cx.read(|cx| ws.read(cx).saved.projects.iter().map(|p| p.name.clone()).collect()) }
fn row(a: &str, b: &str) -> (String, String) { (a.into(), b.into()) }
/// A shell of the project shown; its tab and its process (none: on another machine).
fn shell(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>) -> (String, Option<u32>) {
    let n = cx.read(|cx| ws.read(cx).terms.len());
    cx.update(|cx| ws.update(cx, |w, cx| w.open_term(cx))); frame(cx, h);
    wait_for(cx, h, "the shell", |cx| cx.read(|cx| ws.read(cx).terms.get(n).is_some_and(|t| t.pty.as_ref().is_some_and(|p| p.pid.is_some() || p.remote.is_some()))));
    cx.read(|cx| { let t = &ws.read(cx).terms[n]; (t.id.clone(), t.pty.as_ref().unwrap().pid) })
}
fn types(cx: &mut TestAppContext, ws: &Entity<Workspace>, tab: &str, line: &str) {
    cx.update(|cx| ws.update(cx, |w, _| { let p = w.terms.iter_mut().find(|t| t.id == tab).unwrap().pty.as_mut().unwrap(); let _ = p.writer.write_all(format!("{line}\r").as_bytes()); let _ = p.writer.flush(); }));
}
fn runs(pid: Option<u32>) -> Vec<String> { crate::core::termbusy::running(&[pid]).remove(0) }
fn ended(pid: u32) -> bool { unsafe { libc::kill(pid as i32, 0) != 0 } }
fn task(cx: &mut TestAppContext, ws: &Entity<Workspace>, proj: &str, id: &str, title: &str) {
    cx.update(|cx| ws.update(cx, |w, cx| { let surf = crate::ui::termsurface::TermSurface::new(cx); w.terms.push(TermTab { id: id.into(), proj: proj.into(), title: title.into(), cmd: Some("npm run dev".into()), cwd: std::env::temp_dir().to_string_lossy().to_string(), surf, pty: None, run: Some(if id.starts_with('q') { RunState::Queued } else { RunState::Running }), heavy: false, after: None, env: vec![], url: None }); }));
}

/// Real shells: an idle one ends with its project without a question; a program in one is asked about with everything
/// else at work. Cancel leaves it all, Close Project ends it all.
#[gpui_kit::test]
fn closing_a_project_ends_its_terminals_and_claude(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); let root = own_folder(&mut st, "projclose");
    let s = st["projects"][0]["sessions"][0]["id"].as_str().unwrap_or("").to_string();
    let (h, ws) = open(cx, st); frame(cx, h);
    let (idle, idle_pid) = shell(cx, h, &ws); wait_for(cx, h, "a prompt", |_| runs(idle_pid).is_empty());
    let (busy, busy_pid) = shell(cx, h, &ws); wait_for(cx, h, "a prompt", |_| runs(busy_pid).is_empty());
    types(cx, &ws, &busy, "sleep 319"); wait_for(cx, h, "the program", |_| runs(busy_pid) == ["sleep 319"]);
    task(cx, &ws, "p", "t", "Server"); task(cx, &ws, "p", "q", "Build");
    // Claude waits for a message (its process runs), and a page is open
    let sid = cx.update(|cx| ws.update(cx, |w, cx| { let id = if s.is_empty() { w.new_session(cx) } else { s.clone() }; w.chat.live.insert(id.clone()); w.web_open("http://127.0.0.1:9/", cx); id })); frame(cx, h);
    let all = [row("Server", "npm run dev"), row("Build", "Waiting its turn"), row("Terminal 2", "sleep 319")];
    click(cx, h, "pclose-p"); wait_for(cx, h, "the question", |cx| asked(cx, &ws).is_some());
    let a = asked(cx, &ws).unwrap(); assert_eq!(a.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), all.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), "one question for all: {a:?}");
    clear_probes(); frame(cx, h); assert!(drawn("close-r-0") && drawn("close-r-2") && !drawn("close-r-3"), "each is named");
    click(cx, h, "close-cancel");
    assert!(asked(cx, &ws).is_none()); assert_eq!(cx.read(|cx| ws.read(cx).terms.len()), 4, "Cancel: all of it goes on"); assert_eq!(runs(busy_pid), ["sleep 319"]);
    click(cx, h, "pclose-p"); wait_for(cx, h, "the question", |cx| asked(cx, &ws).is_some());
    // something began while the question stood: asked again with it, nothing stopped yet
    types(cx, &ws, &idle, "sleep 318"); wait_for(cx, h, "the program", |_| runs(idle_pid) == ["sleep 318"]); clear_probes(); frame(cx, h); click(cx, h, "close-confirm");
    wait_for(cx, h, "asked again", |cx| asked(cx, &ws).is_some_and(|a| a.len() == 4 && a.contains(&row("Terminal 1", "sleep 318")))); assert_eq!(runs(busy_pid), ["sleep 319"]);
    clear_probes(); frame(cx, h); click(cx, h, "close-confirm"); wait_for(cx, h, "closed", |cx| names(cx, &ws).is_empty());
    cx.read(|cx| { let w = ws.read(cx); assert!(w.terms.is_empty(), "no terminal is left behind"); assert!(!w.chat.live.contains(&sid), "nor Claude"); assert!(w.web.tabs.is_empty(), "nor a page"); });
    for p in [idle_pid, busy_pid] { wait_for(cx, h, "the shell's end", |_| ended(p.unwrap()) || runs(p).is_empty() && ended(p.unwrap())); }
    // idle shells only: no question
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_in(&root, crate::ui::recentui::OpenIn::NewTab, cx); })).unwrap(); frame(cx, h);
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let (_, p) = shell(cx, h, &ws); wait_for(cx, h, "a prompt", |_| runs(p).is_empty());
    click(cx, h, &format!("pclose-{pid}")); wait_for(cx, h, "closed", |cx| names(cx, &ws).is_empty()); assert!(asked(cx, &ws).is_none());
    wait_for(cx, h, "its end", |_| ended(p.unwrap()));
}

/// This Tab over a project with only an idle shell: it is looked at first, then the new project takes its place.
/// The red button of a project window with two projects at work: one question for both.
#[gpui_kit::test]
fn this_tab_goes_on_and_a_windows_projects_are_asked_about_once(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); own_folder(&mut st, "projclose-tab");
    let (h, ws) = open(cx, st); frame(cx, h);
    let new = |n: &str| { let d = std::env::temp_dir().join(format!("tern-pclose-{}-{n}", std::process::id())); std::fs::create_dir_all(&d).unwrap(); d.to_string_lossy().to_string() };
    let (a, b) = (new("a"), new("b"));
    let (_, p) = shell(cx, h, &ws); wait_for(cx, h, "a prompt", |_| runs(p).is_empty());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_in(&a, crate::ui::recentui::OpenIn::ThisTab, cx); })).unwrap();
    wait_for(cx, h, "the new one in its place", |cx| cx.read(|cx| { let w = ws.read(cx); w.saved.projects.len() == 1 && w.project().is_some_and(|p| p.root == a) })); wait_for(cx, h, "the shell's end", |_| ended(p.unwrap()));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_in(&b, crate::ui::recentui::OpenIn::NewTab, cx); })).unwrap(); frame(cx, h);
    let ids: Vec<String> = cx.read(|cx| ws.read(cx).saved.projects.iter().map(|p| p.id.clone()).collect());
    task(cx, &ws, &ids[0], "t1", "One"); task(cx, &ws, &ids[1], "t2", "Two");
    let done = cx.update(|cx| ws.update(cx, |w, cx| w.projects_close(ids.clone(), crate::ui::wins::AfterClose::Nothing, cx))); assert!(!done); frame(cx, h);
    assert_eq!(asked(cx, &ws), Some(vec![row("One", "npm run dev"), row("Two", "npm run dev")]));
    click(cx, h, "close-confirm"); assert!(names(cx, &ws).is_empty() && cx.read(|cx| ws.read(cx).terms.is_empty()));
    for d in [a, b] { let _ = std::fs::remove_dir_all(d); }
}

/// The red button of a project window with a program in a shell: asked, and until the answer nothing of the window
/// changes. Cancel leaves it as it was (the tab shown too), Close Projects closes them and the window. The same for a window of
/// a panel and a terminal.
#[gpui_kit::test]
fn a_windows_red_button_asks_and_cancel_changes_nothing(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); own_folder(&mut st, "projclose-red"); let mut dirs = vec![];
    for id in ["p2", "p3"] { let d = std::env::temp_dir().join(format!("tern-pclose-red-{}-{id}", std::process::id())); std::fs::create_dir_all(&d).unwrap(); st["projects"].as_array_mut().unwrap().push(json!({"id": id, "name": id, "root": d.to_string_lossy(), "color": "#7aa2ff", "tabs": [], "sessions": [], "split": "1", "panes": []})); dirs.push(d); }
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { w.switch_project("p3"); cx.notify(); })); frame(cx, h);
    let (sh, pid) = shell(cx, h, &ws); wait_for(cx, h, "a prompt", |_| runs(pid).is_empty()); types(cx, &ws, &sh, "sleep 321"); wait_for(cx, h, "the program", |_| runs(pid) == ["sleep 321"]);
    let piece = |kind: &str, id: &str, pid: &str| Piece { kind: kind.into(), id: id.into(), pid: pid.into() };
    let held = |cx: &mut TestAppContext, own: u64| cx.read(|cx| ws.read(cx).wins.get(own).map(|w| (w.pieces.clone(), w.active)));
    let red = |cx: &mut TestAppContext, own: u64| { let wh = cx.read(|cx| ws.read(cx).wins.handle_of(own)).unwrap(); let gone = cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| w.win_should_close_pub(own, window, cx))).unwrap(); assert!(!gone); };
    // two projects, the second one shown
    let own = cx.update(|cx| ws.update(cx, |w, cx| { let own = w.move_to_new_window(piece("project", "p2", "p2"), None, cx); w.move_to_window(piece("project", "p3", "p3"), own, None, cx); own })); cx.run_until_parked(); frame(cx, h);
    let before = held(cx, own); assert_eq!(before.as_ref().map(|b| (b.0.len(), b.1)), Some((2, 1)));
    red(cx, own); wait_for(cx, h, "asked", |cx| asked(cx, &ws) == Some(vec![row("Terminal 1", "sleep 321")])); assert_eq!(held(cx, own), before, "nothing changes before the answer");
    cx.update(|cx| ws.update(cx, |w, cx| { w.wins.close_ask = None; cx.notify(); })); frame(cx, h); assert_eq!(held(cx, own), before, "Cancel: as it was"); assert_eq!(runs(pid), ["sleep 321"]);
    red(cx, own); wait_for(cx, h, "asked", |cx| asked(cx, &ws).is_some()); cx.update(|cx| ws.update(cx, |w, cx| w.projects_close_confirmed(cx)));
    wait_for(cx, h, "the window closed with them", |cx| held(cx, own).is_none()); assert_eq!(names(cx, &ws).len(), 1); wait_for(cx, h, "the shell's end", |_| ended(pid.unwrap()));
    // a panel and a terminal
    task(cx, &ws, "p", "t", "Server");
    let own = cx.update(|cx| ws.update(cx, |w, cx| { let own = w.move_to_new_window(piece("view", "docker", ""), None, cx); w.move_to_window(piece("term", "t", "p"), own, None, cx); own })); cx.run_until_parked(); frame(cx, h);
    let before = held(cx, own); assert_eq!(before.as_ref().map(|b| (b.0.len(), b.1)), Some((2, 1)));
    red(cx, own); assert!(cx.read(|cx| ws.read(cx).term_ask.is_some())); assert_eq!(held(cx, own), before);
    cx.update(|cx| ws.update(cx, |w, cx| { w.term_ask = None; cx.notify(); })); frame(cx, h); assert_eq!(held(cx, own), before, "Cancel: as it was");
    red(cx, own); cx.update(|cx| ws.update(cx, |w, cx| w.close_terms_confirmed(cx))); wait_for(cx, h, "closed", |cx| held(cx, own).is_none() && cx.read(|cx| ws.read(cx).terms.is_empty()));
    for d in dirs { let _ = std::fs::remove_dir_all(d); }
}

/// Its database consoles leave their databases, also idle ones, in their own project (it says which machine); one with
/// changes not committed is asked about, also when another project is shown.
#[gpui_kit::test]
fn a_closed_projects_consoles_leave_their_databases(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("dba", "local")])); let root = st["projects"][0]["root"].as_str().unwrap().to_string(); let id = st["projects"][0]["id"].as_str().unwrap().to_string();
    let mut other = st["projects"][0].clone(); other["id"] = json!("p2"); other["root"] = json!("/tmp"); other["sessions"] = json!([]); other["dbs"] = json!([]); st["projects"].as_array_mut().unwrap().push(other);
    let (h, ws) = open(cx, st); frame(cx, h);
    click(cx, h, "rail-db");
    let key = cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let t = w.db_open_console("dba", "", None, window, cx); let k = w.db_tab_key(&t); assert!(k.contains(&t), "{k:?}");  w.db.tx.insert(k.clone(), (true, 2)); w.switch_project("p2"); cx.notify(); k })).unwrap(); frame(cx, h);
    let close = |cx: &mut TestAppContext| cx.update(|cx| ws.update(cx, |w, cx| w.project_close(&id, cx)));
    assert!(!close(cx)); assert_eq!(asked(cx, &ws).unwrap().iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["Changes not committed"]);
    cx.update(|cx| ws.update(cx, |w, cx| { w.wins.close_ask = None; w.db.tx.clear(); cx.notify(); })); crate::core::db::ops::LET_GO.with(|v| v.borrow_mut().clear());
    assert!(close(cx), "an idle console is no question"); frame(cx, h);
    assert_eq!(crate::core::db::ops::LET_GO.with(|v| v.borrow().clone()), [(root, key)]); assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()), Some("p2".into()));
}

/// A project of another machine: its shell, a Run task and a Claude that works go on there, without a question (the
/// device is only a window), and are there again when the project is opened again. So does a session of the background
/// engine in a project of this device. Only a console's changes not committed are asked about.
#[gpui_kit::test]
fn what_runs_elsewhere_goes_on_and_comes_back(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    crate::core::remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed);
    struct Off; impl Drop for Off { fn drop(&mut self) { crate::core::remote::TEST_PUMP.store(false, std::sync::atomic::Ordering::Relaxed); } } let _off = Off;
    // (a Claude that writes down who it is, and what it gets)
    let bin = std::env::temp_dir().join(format!("tern-pclose-claude-{}", std::process::id())); let _ = std::fs::remove_dir_all(&bin); std::fs::create_dir_all(&bin).unwrap(); let (claude, said) = (bin.join("claude"), bin.join("said"));
    std::fs::write(&claude, format!("#!/bin/sh\necho '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"cc-'$$'\"}}'\nwhile read l; do echo \"$$ $l\" >> '{}'; done\n", said.display())).unwrap();
    std::fs::set_permissions(&claude, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let home = crate::core::remote::testkit::home("projclose", &claude.to_string_lossy());
    let d = home.dir.join("site"); std::fs::create_dir_all(&d).unwrap();
    let mut st = state(json!([]), json!({})); let root = crate::core::remote::join(&home.id, &d.to_string_lossy()); st["projects"][0]["root"] = json!(root);
    // a project of this device, with a session its engine runs (this machine stands for the engine)
    let here = std::env::temp_dir().join(format!("tern-pclose-here-{}", std::process::id())); std::fs::create_dir_all(&here).unwrap();
    let mut local = st["projects"][0].clone(); local["id"] = json!("p2"); local["root"] = json!(here.to_string_lossy()); local["sessions"][0]["id"] = json!("auto"); local["sessions"][0]["cwd"] = json!(root); st["projects"].as_array_mut().unwrap().push(local);
    let sid = "pclose-s"; st["projects"][0]["sessions"][0]["id"] = json!(sid);
    let (h, ws) = open(cx, st); frame(cx, h);
    let there = |tid: &str| crate::core::remote::call_as::<Vec<Vec<String>>>(&root, "term_running", json!({ "tids": [tid] })).map(|v| v[0].clone());
    let start = |cx: &mut TestAppContext, sid: &str, n: u32| cx.update(|cx| ws.update(cx, |w, _| {
        let o = crate::core::engine::StartOpts { cwd: root.clone(), mode: "acceptEdits".into(), ..Default::default() }; w.engines.start(sid, o, w.tx.clone()).unwrap(); w.chat.live.insert(sid.into());
        w.sess_mut(sid).unwrap().convo.status = crate::core::session::Status::Working; w.engines.write(sid, &format!(r#"{{"type":"user","n":{n}}}"#)).unwrap(); }));
    // (the lines it got, and which process got them)
    let got = |n: u32| std::fs::read_to_string(&said).unwrap_or_default().lines().find(|l| l.contains(&format!("\"n\":{n}}}"))).map(|l| l.split(' ').next().unwrap().to_string());
    start(cx, sid, 1); start(cx, "auto", 2); wait_for(cx, h, "both work", |_| got(1).is_some() && got(2).is_some());
    let (a, _) = shell(cx, h, &ws); types(cx, &ws, &a, "sleep 320"); wait_for(cx, h, "the program there", |_| there(&a).is_ok_and(|v| v == ["sleep 320"]));
    let run = cx.update(|cx| ws.update(cx, |w, cx| { let surf = crate::ui::termsurface::TermSurface::new(cx); w.terms.push(TermTab { id: "run".into(), proj: "p".into(), title: "Server".into(), cmd: Some("sleep 322; true".into()), cwd: root.clone(), surf, pty: None, run: Some(RunState::Queued), heavy: false, after: None, env: vec![], url: None }); w.schedule(cx); "run".to_string() }));
    wait_for(cx, h, "the task there", |_| there(&run).is_ok_and(|v| v.iter().any(|x| x.contains("sleep 322"))));
    // the project of this device: the engine's session is never named and goes on
    cx.update(|cx| ws.update(cx, |w, cx| assert!(w.project_close("p2", cx)))); assert!(asked(cx, &ws).is_none());
    click(cx, h, "pclose-p"); wait_for(cx, h, "closed", |cx| names(cx, &ws).is_empty()); assert!(asked(cx, &ws).is_none(), "nothing of it stops: no question");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(there(&a).unwrap(), ["sleep 320"], "its shell goes on"); assert!(!there(&run).unwrap().is_empty(), "and its task");
    for s in [sid, "auto"] { assert!(home.host.watched(s).is_some(), "{s}: Claude goes on"); assert!(!cx.read(|cx| ws.read(cx).chat.live.contains(s))); }
    clear_probes(); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_in(&root, crate::ui::recentui::OpenIn::NewTab, cx); w.remote_sessions_sync(&root, cx); })).unwrap(); frame(cx, h);
    cx.read(|cx| { let w = ws.read(cx); let p = w.project().unwrap().id.clone(); assert_ne!(p, "p"); assert_eq!(w.terms_of(&p), [a.clone(), run.clone()], "its tabs are back"); });
    wait_for(cx, h, "its session is back and joined", |cx| cx.read(|cx| { let w = ws.read(cx); w.sess(sid).is_some() && w.chat.live.contains(sid) }));
    cx.update(|cx| ws.update(cx, |w, _| w.engines.write(sid, r#"{"type":"user","n":3}"#).unwrap())); wait_for(cx, h, "the same Claude hears it", |_| got(3).is_some()); assert_eq!(got(3), got(1));
    types(cx, &ws, &a, "\u{3}"); wait_for(cx, h, "the shell can be used", |_| there(&a).is_ok_and(|v| v.is_empty()));
    cx.update(|cx| ws.update(cx, |w, cx| { for t in [&a, &run] { w.close_term(t, cx); } for s in [sid, "auto"] { w.engines.stop(s); } })); for s in [sid] { crate::core::remote::call(&root, "sess_forget", json!({ "sid": s })).ok(); }
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui(); for d in [bin, here] { let _ = std::fs::remove_dir_all(d); }
}
