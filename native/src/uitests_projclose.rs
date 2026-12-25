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

/// The text of an open file is replaced, as typing does.
fn edit(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, path: &str, text: &str) {
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[path].state.clone(); s.update(cx, |s, cx| { s.set_selected_range(0..s.text().len(), cx); s.replace(text.to_string(), window, cx); }); }).unwrap(); clear_probes(); frame(cx, h);
}
fn tabs(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> { cx.read(|cx| ws.read(cx).saved.projects.iter().flat_map(|p| p.tabs.iter().map(|t| t.path.rsplit('/').next().unwrap().to_string())).collect()) }
fn said(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String { cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()).unwrap_or_default()) }

/// A file that cannot be saved (a full disk; here a folder is in its place) keeps its tab and its project open, says why,
/// and quitting asks. Its bar saves it again, or gives its changes up.
#[gpui_kit::test]
fn a_file_that_cannot_be_saved_never_closes(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "nosave", &[("a.txt", "one\n"), ("b.txt", "two\n")], "classic"); let (a, b) = (format!("{r}/a.txt"), format!("{r}/b.txt"));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&b, window, cx); cx.notify(); })).unwrap(); frame(cx, h);
    let block = || { std::fs::remove_file(&a).unwrap(); std::fs::create_dir(&a).unwrap(); };
    block(); edit(cx, h, &ws, &a, "mine\n");
    let kept = |cx: &mut TestAppContext, how: &str| { frame(cx, h); assert_eq!(tabs(cx, &ws), ["a.txt", "b.txt"], "{how}"); assert!(said(cx, &ws).contains("a.txt is not saved: "), "{how}: {}", said(cx, &ws)); cx.read(|cx| { let w = ws.read(cx); assert_eq!(w.editors.docs[&a].state.read(cx).value().to_string(), "mine\n"); assert_eq!(w.project().unwrap().active.as_deref(), Some(a.as_str()), "{how}: it is shown"); }); };
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&a, cx))); kept(cx, "its tab");
    let id = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    cx.update(|cx| ws.update(cx, |w, cx| { w.toast = None; w.project_mut().unwrap().active = Some(b.clone()); assert!(!w.project_close(&id, cx)); })); kept(cx, "its project"); assert!(said(cx, &ws).contains("stays open"));
    // Close Others
    cx.update(|cx| ws.update(cx, |w, cx| { w.toast = None; w.close_other_tabs(&b, cx); })); assert_eq!(tabs(cx, &ws), ["a.txt", "b.txt"]); assert!(said(cx, &ws).contains("a.txt is not saved: "));
    // Quit asks, and says which
    cx.update(|cx| ws.update(cx, |w, cx| { w.quit_or_ask(cx); assert!(w.quit_ask, "quitting asks"); w.quit_ask = false; w.project_mut().unwrap().active = Some(a.clone()); cx.notify(); }));
    // the bar: Try Again fails again, then saves
    clear_probes(); frame(cx, h); click(cx, h, "save-again"); clear_probes(); frame(cx, h); assert!(drawn("save-again"));
    std::fs::remove_dir(&a).unwrap(); click(cx, h, "save-again"); clear_probes(); frame(cx, h); assert!(!drawn("save-again")); assert_eq!(std::fs::read_to_string(&a).unwrap(), "mine\n");
    // Discard Changes: the saved text again, and the tab closes
    block(); edit(cx, h, &ws, &a, "more\n"); cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&a, cx))); clear_probes(); frame(cx, h); click(cx, h, "save-discard"); frame(cx, h);
    cx.read(|cx| assert_eq!(ws.read(cx).editors.docs[&a].state.read(cx).value().to_string(), "mine\n")); cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&a, cx))); assert_eq!(tabs(cx, &ws), ["b.txt"]);
    // with Auto-save off quitting asks about what was not saved, and closing the project saves it
    cx.update(|cx| ws.update(cx, |w, _| w.saved.settings.auto_save = false)); edit(cx, h, &ws, &b, "late\n");
    cx.update(|cx| ws.update(cx, |w, cx| { w.quit_or_ask(cx); assert!(w.quit_ask); w.quit_ask = false; assert!(w.project_close(&id, cx)); })); assert_eq!(std::fs::read_to_string(&b).unwrap(), "late\n");
    let _ = std::fs::remove_dir_all(r);
}

/// Text just typed in a console is kept when its project closes (it is stored every few seconds otherwise).
/// Changes made in a table's tab end with the project as a console's do, but not while another open project has the connection.
#[gpui_kit::test]
fn a_closed_projects_console_text_is_kept_and_its_tables_changes_end(cx: &mut TestAppContext) {
    let st = db_state(json!([db_conn("dba", "local")])); let root = st["projects"][0]["root"].as_str().unwrap().to_string(); let id = st["projects"][0]["id"].as_str().unwrap().to_string();
    let (h, ws) = open(cx, st); frame(cx, h); click(cx, h, "rail-db"); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let t = w.db_open_console("dba", "", None, window, cx); w.db_sync_saved(cx); let ed = w.db.tabs.iter().find(|x| x.id == t).unwrap().editor.clone().unwrap(); ed.update(cx, |s, cx| s.set_value("select 'typed just now'", window, cx));
        w.db_open_table("dba", "shop", "orders", None, window, cx); w.db.tx.insert("dba".into(), (true, 1)); })).unwrap(); frame(cx, h);
    // the same connection in another open project: its changes can still be committed there
    let mut twin = cx.read(|cx| ws.read(cx).saved.projects[0].clone()); twin.id = "twin".into(); twin.sessions.clear();
    cx.update(|cx| ws.update(cx, |w, cx| { w.saved.projects.push(twin); assert!(w.db_of_project(&id).is_empty()); w.saved.projects.retain(|p| p.id != "twin"); assert!(!w.project_close(&id, cx)); }));
    assert_eq!(asked(cx, &ws).unwrap(), [row("orders", "Changes not committed")]);
    crate::core::db::ops::LET_GO.with(|v| v.borrow_mut().clear()); clear_probes(); frame(cx, h); click(cx, h, "close-confirm"); wait_for(cx, h, "closed", |cx| names(cx, &ws).is_empty());
    assert!(crate::core::db::ops::LET_GO.with(|v| v.borrow().contains(&(root.clone(), "dba".into()))), "let go, so its locks end"); cx.read(|cx| { let w = ws.read(cx); assert_eq!(w.db_pending(), 0); assert_eq!(w.db.store.folder(&root).consoles[0].sql, "select 'typed just now'"); });
}

/// A save that waits for a machine that is away is only in memory: closing its project names it, quitting asks also
/// after that, and it is written when the machine is back. One the machine refuses comes back into an editor.
#[gpui_kit::test]
fn a_save_that_waits_for_its_machine_is_named(cx: &mut TestAppContext) {
    use crate::core::remote; let _g = remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = remote::testkit::home("pwaits", "/usr/bin/true"); let d = home.dir.join("site"); std::fs::create_dir_all(&d).unwrap(); let there = d.join("a.txt"); std::fs::write(&there, "one\n").unwrap();
    let mut st = state(json!([]), json!({})); let root = remote::join(&home.id, &d.to_string_lossy()); st["projects"][0]["root"] = json!(root); let f = format!("{root}/a.txt");
    let (h, ws) = open(cx, st); frame(cx, h);
    let pump = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); };
    let show = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f, window, cx))).unwrap(); wait_for(cx, h, "the file", |cx| { pump(cx); cx.read(|cx| ws.read(cx).editors.docs.contains_key(&f)) }); };
    show(cx); wait_for(cx, h, "online", |cx| { pump(cx); cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())) });
    // the machine refuses to write it after its tab was closed: the text is there again, with why
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&f, cx)));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_remote(remote::RemoteUi::Saved { path: f.clone(), err: Some("No space left on device".into()), text: "full\n".into() }, window, cx))).unwrap();
    wait_for(cx, h, "its text", |cx| { pump(cx); cx.read(|cx| ws.read(cx).editors.docs.get(&f).is_some_and(|d| d.state.read(cx).value() == "full\n")) });
    clear_probes(); frame(cx, h); assert!(drawn("save-again")); cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&f, cx))); assert_eq!(tabs(cx, &ws), ["a.txt"]); assert!(said(cx, &ws).contains("No space left"), "{}", said(cx, &ws));
    click(cx, h, "save-again"); wait_for(cx, h, "written there", |cx| { pump(cx); std::fs::read_to_string(&there).unwrap() == "full\n" && cx.read(|cx| ws.read(cx).remote_unsaved(cx) == 0) });
    // an update right after typing waits for the machine's answer; with the machine away it counts the file
    let answered = |cx: &mut TestAppContext| { let n = std::rc::Rc::new(std::cell::Cell::new(None)); let n2 = n.clone(); let t = cx.update(|cx| ws.update(cx, |w, cx| w.saves_answered(cx))); cx.update(|cx| cx.spawn(async move |_| n2.set(Some(t.await))).detach());
        wait_for(cx, h, "the answer", |cx| { pump(cx); cx.executor().advance_clock(std::time::Duration::from_millis(100)); cx.run_until_parked(); n.get().is_some() }); n.get().unwrap() };
    edit(cx, h, &ws, &f, "typed before the update\n"); assert_eq!(cx.read(|cx| ws.read(cx).remote_unsaved(cx)), 1); assert_eq!(answered(cx), 0); assert_eq!(std::fs::read_to_string(&there).unwrap(), "typed before the update\n");
    // away
    remote::disconnect(&home.id); pump(cx); edit(cx, h, &ws, &f, "typed on the train\n"); assert_eq!(answered(cx), 1);
    let id = cx.read(|cx| ws.read(cx).project().unwrap().id.clone()); assert!(!cx.update(|cx| ws.update(cx, |w, cx| w.project_close(&id, cx))));
    assert_eq!(asked(cx, &ws).unwrap(), [row("a.txt", "Not saved there yet")]);
    clear_probes(); frame(cx, h); click(cx, h, "close-confirm"); wait_for(cx, h, "closed", |cx| names(cx, &ws).is_empty());
    cx.update(|cx| ws.update(cx, |w, cx| { assert_eq!(w.remote_unsaved(cx), 1, "its project is closed, the save still waits"); w.quit_or_ask(cx); assert!(w.quit_ask, "quitting asks"); w.quit_ask = false; }));
    remote::reconnect(&home.id); wait_for(cx, h, "written when it is back", |cx| { pump(cx); std::fs::read_to_string(&there).unwrap() == "typed on the train\n" });
    remote::drop_link(&home.id); let _ = remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
}

/// (0.18.1) A save its machine did not write belongs to its own project: never a tab of another one that is shown, said
/// at once, and there again when a closed project is opened.
#[gpui_kit::test]
fn a_refused_save_goes_to_its_own_project(cx: &mut TestAppContext) {
    use crate::core::remote::{self, RemoteUi::Saved}; let _g = remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = remote::testkit::home("phome", "/usr/bin/true"); let d = home.dir.join("site"); std::fs::create_dir_all(&d).unwrap(); for f in ["a.txt", "b.txt"] { std::fs::write(d.join(f), "one\n").unwrap(); }
    let mut st = state(json!([]), json!({})); let other = own_folder(&mut st, "phome-other"); let mut far = st["projects"][0].clone(); let root = remote::join(&home.id, &d.to_string_lossy());
    far["id"] = json!("p-far"); far["name"] = json!("Site"); far["root"] = json!(root); far["sessions"] = json!([]); far["activeSession"] = json!(null); st["projects"].as_array_mut().unwrap().push(far);
    let (h, ws) = open(cx, st); frame(cx, h); let (a, b) = (format!("{root}/a.txt"), format!("{root}/b.txt"));
    let pump = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); };
    let refuse = |cx: &mut TestAppContext, path: &str, err: &str, text: &str| cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_remote(Saved { path: path.into(), err: Some(err.into()), text: text.into() }, window, cx))).unwrap();
    let open_tabs = |cx: &mut TestAppContext, root: &str| cx.read(|cx| ws.read(cx).saved.projects.iter().find(|p| p.root == root).map(|p| p.tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>()).unwrap_or_default());
    let shows = |cx: &mut TestAppContext, f: &str, text: &str| wait_for(cx, h, &format!("{text:?} in {f}"), |cx| { pump(cx); frame(cx, h); cx.read(|cx| ws.read(cx).editors.docs.get(f).is_some_and(|d| d.state.read(cx).value() == text)) });
    let show = |cx: &mut TestAppContext, pid: &str| { cx.update(|cx| ws.update(cx, |w, cx| w.project_show(pid, cx))); frame(cx, h); };
    let mine = cx.read(|cx| ws.read(cx).project().unwrap().id.clone()); assert_ne!(mine, "p-far");
    // its project is open, another one is shown
    refuse(cx, &a, "No space left on device", "full\n"); frame(cx, h);
    assert!(open_tabs(cx, &other).is_empty()); assert_eq!(open_tabs(cx, &root), [a.clone()]); let s = said(cx, &ws);
    // (its text waits for its tab to be shown: quitting asks about it, and neither its tab nor its project closes)
    let waits = |cx: &mut TestAppContext, n: usize, tabs: &[String]| { cx.update(|cx| ws.update(cx, |w, cx| { assert_eq!(w.remote_unsaved(cx), n); w.quit_or_ask(cx); assert!(w.quit_ask, "quitting asks"); w.quit_ask = false; let id = w.saved.projects.iter().find(|p| p.root == root).unwrap().id.clone(); assert!(!w.project_close(&id, cx)); w.wins.close_ask = None; })); assert_eq!(open_tabs(cx, &root), tabs); };
    waits(cx, 1, &[a.clone()]); cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&a, cx))); waits(cx, 1, &[a.clone()]);
    assert!(s.starts_with("a.txt is not saved on ") && s.contains("No space left") && s.contains("in the project Site"), "{s}");
    show(cx, "p-far"); shows(cx, &a, "full\n"); assert!(cx.read(|cx| ws.read(cx).editors.unsaved.contains_key(&a)) && open_tabs(cx, &other).is_empty());
    // a file asked for there that comes when the other project is shown stays there too
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&b, window, cx); w.project_show(&mine, cx); })).unwrap(); shows(cx, &b, "one\n"); assert!(open_tabs(cx, &other).is_empty()); assert_eq!(open_tabs(cx, &root).len(), 2);
    // its project is closed: said at once, counted when Tern quits, and back with it
    cx.update(|cx| ws.update(cx, |w, cx| { for f in [&a, &b] { w.editors.docs.remove(f); w.editors.unsaved.remove(f); w.editors.changed.remove(f); } w.close_project_pub("p-far"); cx.notify(); })); frame(cx, h);
    refuse(cx, &a, "No permission", "mine a\n"); let s = said(cx, &ws); assert!(s.contains("No permission") && s.contains("Its project is closed") && s.contains(&*d.to_string_lossy()), "{s}");
    refuse(cx, &b, "conflict", "mine b\n"); assert!(said(cx, &ws).contains("changed there")); frame(cx, h);
    assert!(open_tabs(cx, &other).is_empty()); assert_eq!(cx.read(|cx| ws.read(cx).remote_unsaved(cx)), 2);
    cx.update(|cx| ws.update(cx, |w, cx| w.open_project_in(&root, crate::ui::recentui::OpenIn::ThisTab, cx))); frame(cx, h); assert_eq!(open_tabs(cx, &root), [a.clone(), b.clone()]);
    // (two texts refused, and at most one tab shown)
    waits(cx, 2, &[a.clone(), b.clone()]);
    shows(cx, &b, "mine b\n"); assert!(cx.read(|cx| ws.read(cx).editors.changed.contains(&b)), "which version to keep is asked");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a, window, cx))).unwrap(); shows(cx, &a, "mine a\n"); assert_eq!(cx.read(|cx| { let w = ws.read(cx); (w.remote.homeless.len(), w.editors.unsaved.get(&a).cloned()) }), (0, Some("No permission".into())));
    assert!((std::fs::read_to_string(d.join("a.txt")).unwrap(), std::fs::read_to_string(d.join("b.txt")).unwrap()) == ("one\n".into(), "one\n".into()), "nothing there was overwritten");
    remote::drop_link(&home.id); let _ = remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir); let _ = std::fs::remove_dir_all(other);
}

/// An update that installs is not switched back to "available" by an older check's late answer.
#[gpui_kit::test]
fn a_late_answer_of_a_check_leaves_a_running_update_alone(cx: &mut TestAppContext) {
    use crate::{core::update::Latest, ui::update::St}; let (_, ws) = open(cx, state(json!([]), json!({})));
    let l: Latest = serde_json::from_value(json!({ "version": "99.0.0", "zip": "", "sha256": "" })).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| {
        for st in [St::Installing(l.clone()), St::Downloading(l.clone()), St::Waiting(l.clone())] { for r in [Ok(Some(l.clone())), Ok(None), Err("no".to_string())] { for by_user in [false, true] {
            w.upd.st = st.clone(); w.update_checked(r.clone(), St::Idle, by_user, cx); assert_eq!(w.upd.st, st); } } }
        w.upd.st = St::Checking; w.update_checked(Ok(None), St::Idle, false, cx); assert!(matches!(w.upd.st, St::Checking)); w.update_checked(Ok(Some(l.clone())), St::Idle, true, cx); assert!(matches!(w.upd.st, St::Available(_)));
    }));
}

/// What was typed and not sent comes back with its chat: after a quit, with its project, and with its conversation after its
/// chat was closed. Two chats do not mix, and what was sent does not come back.
#[gpui_kit::test]
fn what_was_not_sent_comes_back(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({ "cliId": "c-1" })); let root = own_folder(&mut st, "unsent"); let mut two = st["projects"][0]["sessions"][0].clone(); two["id"] = json!("t"); two["title"] = json!("Two"); two["cliId"] = json!("c-2"); let mut three = two.clone(); three["id"] = json!("u"); three["title"] = json!("Never begun"); three.as_object_mut().unwrap().remove("cliId");
    st["projects"][0]["sessions"].as_array_mut().unwrap().extend([two, three]);
    let (h, ws) = open(cx, st); frame(cx, h);
    let box_of = |cx: &mut TestAppContext, sid: &str| { cx.update(|cx| ws.update(cx, |w, cx| w.set_session(sid, cx))); frame(cx, h); frame(cx, h); cx.read(|cx| ws.read(cx).panes_ui[sid].input.read(cx).value().to_string()) };
    let kept = || { let mut v: Vec<(String, String)> = crate::core::store::open().1.drafts().into_iter().collect(); v.sort(); v };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    focus_box(cx, h, &ws); input(cx, h, "first words"); box_of(cx, "u"); cx.update(|cx| ws.update(cx, |w, cx| { w.set_draft("t", "second".into(), cx); w.set_draft("u", "third".into(), cx); })); assert_eq!(box_of(cx, "t"), "second"); assert_eq!(box_of(cx, "s"), "first words");
    // on the disk within the second, with no whole state written for it; and what a quit leaves
    cx.executor().advance_clock(std::time::Duration::from_millis(1100)); cx.run_until_parked(); { let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner()); assert_eq!(kept(), [pair("s", "first words"), pair("t", "second"), pair("u", "third")]); }
    // sent (a command here): gone, and stays gone
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.set_text("t", "/rename Two again", window, cx); w.submit("t", window, cx); })).unwrap(); assert_eq!(box_of(cx, "t"), ""); cx.update(|cx| ws.update(cx, |w, cx| { w.set_draft("t", "second".into(), cx); w.save_now(); }));
    // its project closed and opened again: its chats that had text are its tabs again, each with its own
    let id = cx.read(|cx| ws.read(cx).project().unwrap().id.clone()); let ids = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).project().map(|p| p.sessions.iter().map(|s| s.id.clone()).collect::<Vec<_>>()).unwrap_or_default());
    cx.update(|cx| ws.update(cx, |w, cx| { w.set_draft("t", String::new(), cx); assert!(w.project_close(&id, cx)); w.save_now(); })); frame(cx, h); assert!(ids(cx).is_empty());
    { let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner()); assert_eq!(kept(), [pair("s", "first words"), pair("u", "third")]); }
    cx.update(|cx| ws.update(cx, |w, cx| w.open_project_in(&root, crate::ui::recentui::OpenIn::ThisTab, cx))); frame(cx, h); assert_eq!(ids(cx), ["s", "u"]); assert_eq!((box_of(cx, "s"), box_of(cx, "u")), ("first words".into(), "third".into())); cx.read(|cx| assert!(ws.read(cx).saved.unsent.is_empty()));
    // the chat itself closed: with its conversation again, never in another chat; one that never began goes
    cx.update(|cx| ws.update(cx, |w, cx| { w.close_session("s", cx); w.close_session("u", cx); w.save_now(); })); frame(cx, h);
    { let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner()); assert_eq!(kept(), [pair("s", "first words")]); }
    let new = cx.update(|cx| ws.update(cx, |w, cx| { w.resume_session("c-9", "Another", Default::default(), &root, cx); w.project().unwrap().active_session.clone().unwrap() })); assert_eq!(box_of(cx, &new), "");
    let back = cx.update(|cx| ws.update(cx, |w, cx| { w.resume_session("c-1", "Test", Default::default(), &root, cx); w.project().unwrap().active_session.clone().unwrap() })); assert_eq!(box_of(cx, &back), "first words");
    cx.update(|cx| ws.update(cx, |w, _| { assert!(w.saved.unsent.is_empty()); w.save_now(); })); let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner()); assert_eq!(kept(), [pair(&back, "first words")]);
    let _ = std::fs::remove_dir_all(root);
}

/// (0.18.1, review) The unsaved text of a file that was renamed, whose tab was not shown since, is not saved either: it is
/// named when Tern quits, and written when its project closes.
#[gpui_kit::test]
fn a_text_that_waits_for_its_tab_is_saved_too(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "carried", &[("a.txt", "one\n"), ("b.txt", "two\n")], "classic"); let b = format!("{r}/b.txt");
    cx.update(|cx| ws.update(cx, |w, cx| { w.saved.settings.auto_save = false; let p = w.project_mut().unwrap(); if !p.tabs.iter().any(|t| t.path == b) { let mut t = p.tabs[0].clone(); t.path = b.clone(); p.tabs.push(t); } w.editors.carry.insert(b.clone(), "typed\n".into()); assert_eq!(w.editors.dirty_here(cx), [b.clone()]); w.quit_or_ask(cx); assert!(w.quit_ask, "quitting asks"); w.quit_ask = false; }));
    let id = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    // (a disk that takes nothing: here a folder in its place)
    std::fs::remove_file(&b).unwrap(); std::fs::create_dir(&b).unwrap(); assert!(!cx.update(|cx| ws.update(cx, |w, cx| w.project_close(&id, cx)))); assert!(said(cx, &ws).contains("b.txt is not saved: "), "{}", said(cx, &ws)); std::fs::remove_dir(&b).unwrap();
    frame(cx, h); assert!(cx.update(|cx| ws.update(cx, |w, cx| w.project_close(&id, cx)))); assert_eq!(std::fs::read_to_string(&b).unwrap(), "typed\n");
    let _ = std::fs::remove_dir_all(r);
}

/// (0.18.1, review) An edited connection opens again in the consoles that are open too: each session is let go.
#[gpui_kit::test]
fn an_edited_connection_lets_go_of_its_consoles(cx: &mut TestAppContext) {
    let st = db_state(json!([db_conn("dbe", "local")])); let root = st["projects"][0]["root"].as_str().unwrap().to_string(); let (h, ws) = open(cx, st); frame(cx, h); click(cx, h, "rail-db"); frame(cx, h);
    let key = cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let t = w.db_open_console("dbe", "", None, window, cx); w.db_open_dialog(Some("dbe".into()), window, cx); w.db_tab_key(&t) })).unwrap(); assert!(key.starts_with("dbe#"));
    crate::core::db::ops::LET_GO.with(|v| v.borrow_mut().clear()); clear_probes(); frame(cx, h); click(cx, h, "dbdlg-save"); frame(cx, h);
    crate::core::db::ops::LET_GO.with(|v| { let v = v.borrow(); for k in ["dbe", key.as_str()] { assert!(v.contains(&(root.clone(), k.to_string())), "{k} in {v:?}"); } });
}
