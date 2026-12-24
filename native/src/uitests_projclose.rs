//! (0.18.1) Closing a project ends what ran for it on this machine, after one question that names it; what runs on another
//! machine goes on there and is back when the project is opened again (ui/projclose.rs).
use crate::ui::shell::Workspace;
use crate::ui::terminal::{RunState, TermTab};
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
    cx.update(|cx| ws.update(cx, |w, cx| { let surf = crate::ui::termsurface::TermSurface::new(cx); w.terms.push(TermTab { id: id.into(), proj: proj.into(), title: title.into(), cmd: Some("npm run dev".into()), cwd: std::env::temp_dir().to_string_lossy().to_string(), surf, pty: None, run: Some(RunState::Running), heavy: false, after: None, env: vec![], url: None }); }));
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
    task(cx, &ws, "p", "t", "Server");
    // Claude waits for a message (its process runs), and a page is open
    let sid = cx.update(|cx| ws.update(cx, |w, cx| { let id = if s.is_empty() { w.new_session(cx) } else { s.clone() }; w.chat.live.insert(id.clone()); w.web_open("http://127.0.0.1:9/", cx); id })); frame(cx, h);
    let all = vec![row("Server", "npm run dev"), row("Terminal 2", "sleep 319")];
    click(cx, h, "pclose-p"); wait_for(cx, h, "the question", |cx| asked(cx, &ws).is_some());
    let a = asked(cx, &ws).unwrap(); assert_eq!(a.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), all.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), "one question for all: {a:?}");
    clear_probes(); frame(cx, h); assert!(drawn("close-r-0") && drawn("close-r-1") && !drawn("close-r-2"), "each is named");
    click(cx, h, "close-cancel");
    assert!(asked(cx, &ws).is_none()); assert_eq!(cx.read(|cx| ws.read(cx).terms.len()), 3, "Cancel: all of it goes on"); assert_eq!(runs(busy_pid), ["sleep 319"]);
    click(cx, h, "pclose-p"); wait_for(cx, h, "the question", |cx| asked(cx, &ws).is_some()); click(cx, h, "close-confirm");
    assert!(names(cx, &ws).is_empty(), "closed");
    cx.read(|cx| { let w = ws.read(cx); assert!(w.terms.is_empty(), "no terminal is left behind"); assert!(!w.chat.live.contains(&sid), "nor Claude"); assert!(w.web.tabs.is_empty(), "nor a page"); });
    for p in [idle_pid, busy_pid] { wait_for(cx, h, "the shell's end", |_| ended(p.unwrap()) || runs(p).is_empty() && ended(p.unwrap())); }
    // idle shells only: no question
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_in(&root, crate::ui::recentui::OpenIn::NewTab, cx); })).unwrap(); frame(cx, h);
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let (_, p) = shell(cx, h, &ws); wait_for(cx, h, "a prompt", |_| runs(p).is_empty());
    click(cx, h, &format!("pclose-{pid}")); wait_for(cx, h, "closed", |cx| names(cx, &ws).is_empty()); assert!(asked(cx, &ws).is_none());
    wait_for(cx, h, "its end", |_| ended(p.unwrap())); let _ = idle;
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

/// A project of another machine: what runs in its shell goes on there, without a question (the device is only a window), and is its
/// tab again when the project is opened again. A Run task is asked about and stopped, as always.
#[gpui_kit::test]
fn a_remote_projects_shells_go_on_and_come_back(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("projclose", "/usr/bin/false");
    let d = home.dir.join("site"); std::fs::create_dir_all(&d).unwrap();
    let mut st = state(json!([]), json!({})); let root = crate::core::remote::join(&home.id, &d.to_string_lossy()); st["projects"][0]["root"] = json!(root);
    let (h, ws) = open(cx, st); frame(cx, h);
    let there = |tid: &str| crate::core::remote::call_as::<Vec<Vec<String>>>(&root, "term_running", json!({ "tids": [tid] })).map(|v| v[0].clone());
    let (a, _) = shell(cx, h, &ws); types(cx, &ws, &a, "sleep 320"); wait_for(cx, h, "the program there", |_| there(&a).is_ok_and(|v| v == ["sleep 320"]));
    click(cx, h, "pclose-p"); wait_for(cx, h, "closed", |cx| names(cx, &ws).is_empty()); assert!(asked(cx, &ws).is_none(), "it does not stop: no question");
    assert_eq!(there(&a).unwrap(), ["sleep 320"], "it goes on there");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_project_in(&root, crate::ui::recentui::OpenIn::NewTab, cx); })).unwrap(); frame(cx, h);
    let pid = cx.read(|cx| { let w = ws.read(cx); let p = w.project().unwrap().id.clone(); assert_ne!(p, "p"); assert_eq!(w.terms_of(&p), [a.clone()], "its tab is back"); p });
    types(cx, &ws, &a, "\u{3}"); wait_for(cx, h, "it can be used", |_| there(&a).is_ok_and(|v| v.is_empty()));
    task(cx, &ws, &pid, "t", "Server");
    click(cx, h, &format!("pclose-{pid}")); assert_eq!(asked(cx, &ws), Some(vec![row("Server", "npm run dev")]));
    click(cx, h, "close-confirm"); assert!(names(cx, &ws).is_empty());
    cx.update(|cx| ws.update(cx, |w, cx| { assert_eq!(w.terms.iter().map(|t| t.id.clone()).collect::<Vec<_>>(), [a.clone()], "the task is gone, the shell goes on"); w.close_term(&a, cx); }));
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
}
