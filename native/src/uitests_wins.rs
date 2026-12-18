//! (0.12.0) Tabs and panels in windows of their own: the drag rules (Chrome's, the owner's) for every kind of tab, the
//! commands, the windows' places, and the main window leaving out what another window shows. Real mouse events, in
//! the window where the press began (AppKit sends a drag's events there, also outside the window).
use crate::core::store::Piece;
use crate::ui::shell::Workspace;
use crate::ui::wins::{FAKE_AT, MAIN};
use crate::uitests::{clear_probes, click, db_conn, db_state, drawn, files_state, frame, open, state};
#[allow(unused_imports)] use crate::ui::wins::GEO;
use gpui_kit::{point, px, AnyWindowHandle, AppContext, Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Pixels, Point, TestAppContext};
use gpui_kit::test::TestWindowExt;
use serde_json::json;

type P = Point<Pixels>;

fn ev(cx: &mut TestAppContext, h: AnyWindowHandle, e: PlatformInput) { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); cx.run_until_parked(); }
fn down(cx: &mut TestAppContext, h: AnyWindowHandle, at: P) { ev(cx, h, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false })); }
fn mv(cx: &mut TestAppContext, h: AnyWindowHandle, at: P) { ev(cx, h, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() })); }
fn up(cx: &mut TestAppContext, h: AnyWindowHandle, at: P) { ev(cx, h, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 })); }
/// The middle of a drawn element (in its window).
fn mid(name: &str) -> P { let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn; drawn: {:?}", crate::ui::kit::PROBES.with(|p| p.borrow().keys().filter(|k| k.contains("tab") || k.contains("rail")).cloned().collect::<Vec<_>>()))); point(b.origin.x + b.size.width / 2., b.origin.y + b.size.height / 2.) }
fn left_part(name: &str) -> P { let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn")); point(b.origin.x + px(6.), b.origin.y + b.size.height / 2.) }
/// The windows of their own that are seen (a window made during a drag is kept unseen, and empty, while the drag goes on).
fn wins(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<(u64, Vec<Piece>)> { cx.read(|cx| ws.read(cx).wins.list.iter().filter(|w| !w.pieces.is_empty()).map(|w| (w.id, w.pieces.clone())).collect()) }
/// After a drag ended: no window is left over (no empty unseen one either).
fn none_left_over(cx: &mut TestAppContext, ws: &Entity<Workspace>, what: &str) { let n = cx.read(|cx| ws.read(cx).wins.list.iter().filter(|w| w.pieces.is_empty()).count()); assert_eq!(n, 0, "{what}: no empty window left after the drag"); }
fn handle(cx: &mut TestAppContext, ws: &Entity<Workspace>, id: u64) -> AnyWindowHandle { cx.read(|cx| ws.read(cx).wins.handle_of(id)).expect("the window is open") }
/// A window's top left on the test's screen.
fn at_of(cx: &mut TestAppContext, ws: &Entity<Workspace>, id: u64) -> P { FAKE_AT.with(|f| f.borrow().get(&id).copied()).or_else(|| cx.read(|cx| ws.read(cx).wins.get(id).map(|w| w.at))).unwrap_or(point(px(0.), px(0.))) }
/// Draw every window (each records where its bars and tabs are).
fn frame_all(cx: &mut TestAppContext, ws: &Entity<Workspace>, h: AnyWindowHandle) {
    cx.run_until_parked();
    frame(cx, h);
    let ids: Vec<u64> = wins(cx, ws).into_iter().map(|w| w.0).collect();
    for id in ids { if let Some(wh) = cx.read(|cx| ws.read(cx).wins.handle_of(id)) { let _ = cx.update_window(wh, |_, window, cx| window.render_frame(cx)); } }
    cx.run_until_parked();
}
/// Draw one window by itself (its probes are the ones read next).
fn frame_win(cx: &mut TestAppContext, ws: &Entity<Workspace>, id: u64) { clear_probes(); let wh = handle(cx, ws, id); cx.update_window(wh, |_, window, cx| window.render_frame(cx)).unwrap(); cx.run_until_parked(); cx.update_window(wh, |_, window, cx| window.render_frame(cx)).unwrap(); }

/// The kinds of tabs: how to make three of them, the probe of each one's tab in the main window, and how the main
/// window shows them in order.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind { File, Session, Db, Web, Term, Docker, Agents, Review, Debug }
struct Setup { h: AnyWindowHandle, ws: Entity<Workspace>, a: Piece, b: Piece, c: Piece }

fn setup(cx: &mut TestAppContext, k: Kind) -> Setup {
    FAKE_AT.with(|f| { f.borrow_mut().clear(); f.borrow_mut().insert(MAIN, point(px(0.), px(0.))); });
    crate::ui::wins::FAKE_SCREENS.with(|f| f.borrow_mut().clear()); crate::ui::wins::FAKE_FULL.with(|f| f.borrow_mut().clear());
    let mut st = match k {
        Kind::File => { let (st, root) = files_state(&format!("wins-{k:?}")); std::fs::write(format!("{root}/third.md"), "3").unwrap(); st }
        Kind::Db => db_state(json!([db_conn("c1", "dev")])),
        _ => state(json!([]), json!({})),
    };
    if k == Kind::Session { let s2 = json!({"id": "s2", "title": "Two", "mode": "acceptEdits", "msgs": [], "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0});
        let mut s3 = s2.clone(); s3["id"] = json!("s3"); s3["title"] = json!("Three");
        st["projects"][0]["sessions"].as_array_mut().unwrap().push(s2); st["projects"][0]["sessions"].as_array_mut().unwrap().push(s3); }
    if k != Kind::Session { st["layout"]["claudeOpen"] = json!(false); }
    let (h, ws) = open(cx, st);
    let pid = cx.read(|cx| ws.read(cx).saved.active_id.clone().unwrap());
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    // (a panel carries no project: it shows the main window's)
    let pc = |kind: &str, id: &str| Piece { kind: kind.into(), id: id.into(), pid: if kind == "view" { String::new() } else { pid.clone() } };
    let (a, b, c) = match k {
        Kind::File => {
            let (x, y, z) = (format!("{root}/notes.txt"), format!("{root}/src/app.ts"), format!("{root}/third.md"));
            for f in [&x, &y, &z] { let f = f.clone(); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f, window, cx))).unwrap(); }
            (pc("file", &x), pc("file", &y), pc("file", &z))
        }
        Kind::Session => (pc("session", "s"), pc("session", "s2"), pc("session", "s3")),
        Kind::Db => {
            let ids: Vec<String> = (0..3).map(|_| cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_db(cx); w.db_open_console("c1", "shop", None, window, cx) })).unwrap()).collect();
            (pc("db", &ids[0]), pc("db", &ids[1]), pc("db", &ids[2]))
        }
        Kind::Web => {
            let ids: Vec<String> = ["localhost:3001", "localhost:3002", "localhost:3003"].iter().map(|u| cx.update(|cx| ws.update(cx, |w, cx| w.web_open(u, cx)))).collect();
            (pc("web", &ids[0]), pc("web", &ids[1]), pc("web", &ids[2]))
        }
        Kind::Term => {
            let ids: Vec<String> = (0..3).map(|i| cx.update(|cx| ws.update(cx, |w, cx| { let id = format!("tw{i}"); let proj = w.saved.active_id.clone().unwrap(); let root = w.project().unwrap().root.clone();
                // a finished task's tab: no shell is started in a test
                w.terms.push(crate::ui::terminal::TermTab { id: id.clone(), proj, title: format!("T{i}"), cmd: Some("true".into()), cwd: root, surf: crate::ui::chat::cliterm::TermSurface::new(cx), pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None });
                w.show_term = true; id }))).collect();
            (pc("term", &ids[0]), pc("term", &ids[1]), pc("term", &ids[2]))
        }
        Kind::Docker => (pc("view", "docker"), pc("view", "review"), pc("view", "agents")),
        Kind::Agents => (pc("view", "agents"), pc("view", "docker"), pc("view", "review")),
        Kind::Review => (pc("view", "review"), pc("view", "web"), pc("view", "docker")),
        Kind::Debug => (pc("view", "debug"), pc("view", "database"), pc("view", "docker")),
    };
    frame(cx, h);
    Setup { h, ws, a, b, c }
}
/// The probe of a piece's tab in the main window.
fn main_probe(p: &Piece) -> String {
    match p.kind.as_str() { "file" => format!("tab:{}", p.id), "session" => format!("stab-{}", p.id), "db" => format!("dbtab-{}", p.id), "web" => format!("webtab-{}", p.id), "term" => format!("tt-{}", p.id),
        _ => format!("rail-{}", match p.id.as_str() { "database" => "db", x => x }) }
}
fn win_probe(p: &Piece) -> String { format!("wtab-{}:{}", p.kind, p.id) }
/// The order the main window shows a kind's tabs in.
fn main_order(cx: &mut TestAppContext, ws: &Entity<Workspace>, p: &Piece) -> Vec<String> { cx.read(|cx| ws.read(cx).main_bar_items(crate::ui::wins::main_bar(&p.kind))) }
fn in_main(cx: &mut TestAppContext, ws: &Entity<Workspace>, p: &Piece) -> bool { cx.read(|cx| ws.read(cx).wins.holder(&p.kind, &p.id).is_none()) }

/// Every drag rule, for one kind of tab, in the main window and in a window of its own.
fn drag_rules(cx: &mut TestAppContext, k: Kind) {
    let Setup { h, ws, a, b, c } = setup(cx, k);
    let view = a.kind == "view";
    clear_probes(); frame(cx, h);
    // 1. inside its bar, also wobbling within the margin: only a reorder, never a window
    let (pa, pb) = (mid(&main_probe(&a)), mid(&main_probe(&b)));
    down(cx, h, pa); mv(cx, h, pa + point(px(12.), px(3.))); frame(cx, h);
    let wobble = if view { point(pa.x + px(20.), pa.y) } else { point(pa.x, pa.y + px(16.)) };
    mv(cx, h, wobble); mv(cx, h, pb); frame(cx, h); up(cx, h, pb); frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "{k:?}: a drag inside the bar makes no window");
    if !view { let o = main_order(cx, &ws, &a); assert!(o.iter().position(|x| *x == a.id) > o.iter().position(|x| *x == b.id), "{k:?}: reordered inside the bar: {o:?}"); }
    assert!(in_main(cx, &ws, &a));

    // 2. out of the bar: a window of its own at once, following the pointer; back over the same bar in the same drag:
    // in the bar again (no window left), and let go there it is reordered
    clear_probes(); frame(cx, h);
    let pa = mid(&main_probe(&a));
    down(cx, h, pa); mv(cx, h, pa + point(px(12.), px(3.))); frame(cx, h);
    let out = if view { point(pa.x + px(300.), pa.y + px(40.)) } else { point(pa.x + px(40.), pa.y + px(260.)) };
    mv(cx, h, out); frame_all(cx, &ws, h);
    let ws_now = wins(cx, &ws);
    assert_eq!(ws_now.len(), 1, "{k:?}: torn off into a window of its own");
    assert_eq!(ws_now[0].1, vec![a.clone()], "{k:?}: the window holds the tab");
    let t = ws_now[0].0;
    let at1 = at_of(cx, &ws, t);
    mv(cx, h, out + point(px(50.), px(30.)));
    let at2 = at_of(cx, &ws, t);
    let d = at2 - at1; assert!((d.x - px(50.)).abs() < px(0.01) && (d.y - px(30.)).abs() < px(0.01), "{k:?}: the window follows the pointer: {d:?}");
    assert!(!in_main(cx, &ws, &a), "{k:?}: not in the main bar while it is a window");
    clear_probes(); frame_all(cx, &ws, h); frame(cx, h);
    let back = mid(&main_probe(&b));
    mv(cx, h, back); frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "{k:?}: back over its bar: no window left");
    assert!(in_main(cx, &ws, &a), "{k:?}: back in the main bar");
    clear_probes(); frame(cx, h);
    let back = mid(&main_probe(&b));
    up(cx, h, back); frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "{k:?}: let go in the bar: still no window");
    none_left_over(cx, &ws, &format!("{k:?} back in its bar"));
    if !view { let o = main_order(cx, &ws, &a); assert!(o.iter().position(|x| *x == a.id) < o.iter().position(|x| *x == b.id), "{k:?}: reordered where it was let go: {o:?}"); }

    // 3. dropped onto another window's bar: it goes there, at the spot shown
    let w = cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(b.clone(), Some(point(px(1700.), px(160.))), cx)));
    frame_all(cx, &ws, h); frame_win(cx, &ws, w);
    let wb = left_part(&win_probe(&b)); let wat = at_of(cx, &ws, w);
    clear_probes(); frame(cx, h);
    let pa = mid(&main_probe(&a));
    down(cx, h, pa); mv(cx, h, pa + point(px(12.), px(3.))); frame(cx, h);
    // (in the main window's coordinates: past its right edge, over the other window's bar, left of its tab)
    let target = wat + wb;
    mv(cx, h, point(pa.x + px(200.), pa.y + px(240.))); frame_all(cx, &ws, h);
    mv(cx, h, target); frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).iter().find(|x| x.0 == w).map(|x| x.1.clone()), Some(vec![a.clone(), b.clone()]), "{k:?}: joined the other window's bar before its tab");
    assert_eq!(wins(cx, &ws).len(), 1, "{k:?}: the window made during the drag went away");
    up(cx, h, target); frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).len(), 1, "{k:?}: nothing new after letting go");
    none_left_over(cx, &ws, &format!("{k:?} joined another window"));

    // 4. reorder inside a window of its own works the same
    frame_win(cx, &ws, w);
    let (wa, wbb) = (mid(&win_probe(&a)), mid(&win_probe(&b)));
    let wh = handle(cx, &ws, w);
    down(cx, wh, wa); mv(cx, wh, wa + point(px(12.), px(3.))); frame_win(cx, &ws, w); mv(cx, wh, wbb); frame_win(cx, &ws, w); up(cx, wh, wbb); frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).iter().find(|x| x.0 == w).map(|x| x.1.clone()), Some(vec![b.clone(), a.clone()]), "{k:?}: reordered inside the window");

    // 5. a window's tab dragged onto the main bar: it is back in the main window; the last one leaves the window empty
    // and the window closes
    for p in [b.clone(), a.clone()] {
        frame_win(cx, &ws, w);
        let pw = mid(&win_probe(&p)); let wat = at_of(cx, &ws, w);
        clear_probes(); frame(cx, h);
        let onto = mid(&main_probe(&c));
        let wh = handle(cx, &ws, w);
        down(cx, wh, pw); mv(cx, wh, pw + point(px(12.), px(3.))); frame_all(cx, &ws, h);
        let _ = wat;
        mv(cx, wh, point(pw.x, pw.y + px(200.))); frame_all(cx, &ws, h);
        // (AppKit gives the pointer in the window's coordinates as it is now: a window alone with its tab follows the
        // pointer, so it moved)
        let local = onto - at_of(cx, &ws, w);
        mv(cx, wh, local); frame_all(cx, &ws, h);
        assert!(in_main(cx, &ws, &p), "{k:?}: {} is back in the main window", p.id);
        // at the place shown: right before the tab it was let go on the left half of
        if !view { let o = main_order(cx, &ws, &p); let (ip, ic) = (o.iter().position(|x| *x == p.id), o.iter().position(|x| *x == c.id)); assert_eq!(ip.map(|i| i + 1), ic, "{k:?}: {} put before {} as the line showed: {o:?}", p.id, c.id); }
        up(cx, wh, local); frame_all(cx, &ws, h);
    }
    assert!(wins(cx, &ws).is_empty(), "{k:?}: the emptied window closed");
    none_left_over(cx, &ws, &format!("{k:?} back from its window"));

    // 6. with Settings → General → "Drag tabs out to new windows" off, leaving the bar does nothing
    cx.update(|cx| ws.update(cx, |w, _| w.saved.settings.drag_out = false));
    clear_probes(); frame(cx, h);
    let pa = mid(&main_probe(&a));
    down(cx, h, pa); mv(cx, h, pa + point(px(12.), px(3.))); frame(cx, h);
    mv(cx, h, point(pa.x + px(300.), pa.y + px(300.))); frame_all(cx, &ws, h); up(cx, h, point(pa.x + px(300.), pa.y + px(300.))); frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "{k:?}: off: no window");
    assert!(in_main(cx, &ws, &a));
    FAKE_AT.with(|f| f.borrow_mut().clear());
}

#[gpui_kit::test] fn file_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::File) }
#[gpui_kit::test] fn session_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Session) }
#[gpui_kit::test] fn database_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Db) }
#[gpui_kit::test] fn web_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Web) }
#[gpui_kit::test] fn terminal_tabs_follow_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Term) }
#[gpui_kit::test] fn the_docker_panel_follows_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Docker) }
#[gpui_kit::test] fn the_agents_panel_follows_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Agents) }
#[gpui_kit::test] fn the_review_panel_follows_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Review) }
#[gpui_kit::test] fn the_debug_panel_follows_the_drag_rules(cx: &mut TestAppContext) { drag_rules(cx, Kind::Debug) }

/// Move Tab to New Window (the tab's menu and the command), Move to Main Window, Merge All Windows; the main window
/// leaves out what a window of its own shows, and a command in that window acts there (⌘W closes its tab, ⌘S its file).
#[gpui_kit::test]
fn tabs_move_to_windows_of_their_own_and_back(cx: &mut TestAppContext) {
    let Setup { h, ws, a, b, c } = setup(cx, Kind::File);
    // the tab's right-click menu
    clear_probes(); frame(cx, h);
    let pa = mid(&main_probe(&a));
    ev(cx, h, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: pa, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    ev(cx, h, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: pa, modifiers: Modifiers::default(), click_count: 1 }));
    frame(cx, h);
    click(cx, h, "tm-new-window");
    frame_all(cx, &ws, h);
    let w = wins(cx, &ws); assert_eq!(w.len(), 1); assert_eq!(w[0].1, vec![a.clone()]);
    let wid = w[0].0;
    clear_probes(); frame(cx, h);
    assert!(!drawn(&main_probe(&a)) && drawn(&main_probe(&b)), "the main window leaves it out");
    // the command, from the main window: the file in use there
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&b.id, window, cx); w.run_keymap_action("Tern.MoveTabToNewWindow", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).len(), 2, "a second window");
    // opening a file that lives in a window of its own brings that window to the front with it, not a second editor
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a.id, window, cx))).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).wins.in_use), wid, "its window is the one in use");
    assert_ne!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(a.id.clone()), "the main window does not show it");
    // ⌘S and typing in that window act on its own file
    let wh = handle(cx, &ws, wid);
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); let st = w.editors.docs.get(&a.id).unwrap().state.clone(); st.update(cx, |s, cx| s.set_value("changed here", window, cx)); w.run_keymap_action("SaveAll", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(std::fs::read_to_string(&a.id).unwrap(), "changed here", "⌘S in a window of its own saves its file");
    assert_eq!(std::fs::read_to_string(&c.id).unwrap(), "3", "and no other");
    // Move to Main Window from that window's menu
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.run_keymap_action("Tern.MoveToMainWindow", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).len(), 1, "back in the main window; its empty window closed");
    assert!(in_main(cx, &ws, &a));
    // Merge All Windows
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Tern.MergeAllWindows", window, cx))).unwrap();
    frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "every tab back in the main window");
    // ⌘W in a window of its own closes its tab (and the window with its last tab)
    let id = cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(c.clone(), None, cx)));
    frame_all(cx, &ws, h);
    let wh = handle(cx, &ws, id);
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.run_keymap_action("CloseContent", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "⌘W closed its tab and the window");
    assert!(!cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().any(|t| t.path == c.id)), "the file's tab is closed, as ⌘W would");
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().any(|t| t.path == b.id)), "another file is untouched");
}

/// A Claude session and the Database view side by side in a window of their own (the owner's main case): both draw
/// there, the main window keeps working on its own project, popups and messages open in the window in use, and
/// the red button closes the window and its tabs.
#[gpui_kit::test]
fn a_session_and_the_database_share_a_window(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("c1", "dev")]));
    let s2 = json!({"id": "s2", "title": "Two", "mode": "acceptEdits", "msgs": [], "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0});
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(s2);
    let (h, ws) = open(cx, st);
    let pid = cx.read(|cx| ws.read(cx).saved.active_id.clone().unwrap());
    let sess = Piece { kind: "session".into(), id: "s2".into(), pid: pid.clone() };
    let dbv = Piece { kind: "view".into(), id: "database".into(), pid: pid.clone() };
    let id = cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(sess.clone(), None, cx)));
    cx.update(|cx| ws.update(cx, |w, cx| w.move_to_window(dbv.clone(), id, None, cx)));
    frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws)[0].1, vec![sess.clone(), dbv.clone()]);
    // the Databases view draws there (its connections and tabs), and the main window does not show it
    frame_win(cx, &ws, id);
    assert!(drawn("db-tabs") || drawn("db-add") || drawn("db-tab-new"), "the Database view is drawn in its window");
    cx.update(|cx| ws.update(cx, |w, cx| { w.center = crate::ui::shell::Center::Database; cx.notify(); }));
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).center), crate::ui::shell::Center::Editor, "asked for in the main window, its window comes to the front instead");
    assert_eq!(cx.read(|cx| ws.read(cx).wins.in_use), id);
    // the session's tab in that window: the chat is drawn there; the main window's chat shows another session
    let wh = handle(cx, &ws, id);
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); if let Some(x) = w.wins.get_mut(id) { x.active = 0; } cx.notify(); })).unwrap();
    frame_win(cx, &ws, id);
    assert!(drawn("send-s2"), "the chat's message box is drawn in its window");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active_session.clone()), Some("s".to_string()), "the main window shows the other session");
    // Search Everywhere asked in that window opens there; its message too
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_overlay("search", window, cx); w.flash("hello there", cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).wins.layer), id, "popups and messages are drawn in the window in use");
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; cx.notify(); }));
    // the red button: the window and its tabs close (the session closes as its ✕ would; the view goes home)
    let closed = cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| w.win_should_close_pub(id, window, cx))).unwrap();
    frame_all(cx, &ws, h);
    assert!(closed, "the window closes");
    assert!(wins(cx, &ws).is_empty());
    assert!(!cx.read(|cx| ws.read(cx).project().unwrap().sessions.iter().any(|s| s.id == "s2")), "its session closed with it");
}

/// Windows are remembered: what each holds and where (its display, place and size); restored at the next start;
/// a display that is gone opens them on the main display, inside it; tabs that are gone are left out.
#[gpui_kit::test]
fn windows_are_remembered_and_restored(cx: &mut TestAppContext) {
    let (st, root) = files_state("wins-restore");
    let a = format!("{root}/notes.txt");
    let mut st = st;
    st["projects"][0]["tabs"] = json!([{"path": a, "dirty": false}]); st["projects"][0]["active"] = json!(a);
    let pid = st["projects"][0]["id"].as_str().unwrap().to_string();
    st["windows"] = json!([
        {"pieces": [{"kind": "file", "id": a, "pid": pid}, {"kind": "view", "id": "docker", "pid": pid}], "active": 1, "place": {"display": "gone-display", "x": 4000.0, "y": 3000.0, "w": 700.0, "h": 500.0}},
        {"pieces": [{"kind": "session", "id": "no-such-session", "pid": pid}]}
    ]);
    st["mainWindow"] = json!({"display": "d1", "x": 10.0, "y": 20.0, "w": 1300.0, "h": 800.0});
    let (h, ws) = open(cx, st);
    frame_all(cx, &ws, h);
    let w = wins(cx, &ws);
    assert_eq!(w.len(), 1, "the window whose tab is gone is not opened");
    assert_eq!(w[0].1.len(), 2);
    assert_eq!(cx.read(|cx| ws.read(cx).wins.get(w[0].0).map(|x| x.active)), Some(1), "its shown tab");
    // on the main display (the saved one is gone), inside what it shows
    let wh = handle(cx, &ws, w[0].0);
    let b = cx.update_window(wh, |_, window, _| window.bounds()).unwrap();
    let d = cx.update(|cx| cx.primary_display().unwrap().bounds());
    assert!(b.origin.x + b.size.width <= d.origin.x + d.size.width && b.origin.y + b.size.height <= d.origin.y + d.size.height, "inside the main display: {b:?} in {d:?}");
    assert!(!cx.read(|cx| ws.read(cx).saved.windows.is_empty()), "kept in the saved state");
    // the saved state round-trips through the file format
    let saved = cx.read(|cx| serde_json::to_value(&ws.read(cx).saved).unwrap());
    assert_eq!(saved["windows"][0]["pieces"][1]["id"], json!("docker"));
    assert_eq!(saved["mainWindow"]["w"], json!(1300.0));
    let _ = std::fs::remove_dir_all(&root);
}

/// Pieces that close elsewhere leave their window (a session closed from the main window, a file closed by
/// Claude…); a window left with none closes by itself.
#[gpui_kit::test]
fn a_window_whose_tabs_close_elsewhere_goes_away(cx: &mut TestAppContext) {
    let Setup { h, ws, a, .. } = setup(cx, Kind::Session);
    cx.update(|cx| ws.update(cx, |w, cx| { w.move_to_new_window(a.clone(), None, cx); }));
    frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).len(), 1);
    cx.update(|cx| ws.update(cx, |w, cx| w.close_session(&a.id, cx)));
    frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "its only session closed: the window went away");
}

/// Settings → General has "Drag tabs out to new windows" (on by default).
#[gpui_kit::test]
fn settings_has_the_drag_out_switch(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    assert!(cx.read(|cx| ws.read(cx).saved.settings.drag_out), "on by default");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h);
    click(cx, h, "seg-dragout-Off");
    assert!(!cx.read(|cx| ws.read(cx).saved.settings.drag_out), "turned off");
}

/// Bug (owner, 2026-12-18): the update card ran past the window's right edge when its text was long. Its lines wrap
/// and it stays inside the window, also in a narrow one (windows of their own are often narrow); the same for every
/// card and popup drawn there (Settings, Search Everywhere, the session menu, a tab's menu).
#[gpui_kit::test]
fn the_update_card_and_popups_stay_inside_a_narrow_window(cx: &mut TestAppContext) {
    for (w, hh) in [(1440., 900.), (420., 380.)] {
        let (h, ws) = crate::uitests::open_sized(cx, state(json!([]), json!({})), w, hh);
        let long = format!("- {}\n- {}\n- a very long line of release notes that goes on and on about the windows of their own and what they do", "x".repeat(300), "/Users/someone/Projects/a-very-long-folder-name/native/scripts/release-everything-at-once.sh");
        cx.update(|cx| ws.update(cx, |w, cx| { w.upd.st = crate::ui::update::St::Available(crate::core::update::Latest { version: "9.9.9".into(), notes: long.clone(), zip: String::new(), sha256: String::new(), pkg: None, date: None, size: None }); w.upd.card = true; cx.notify(); }));
        clear_probes(); frame(cx, h);
        let vw = cx.update_window(h, |_, window, _| window.viewport_size()).unwrap();
        let inside = |name: &str| { let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn")); assert!(b.origin.x >= px(0.) && b.origin.x + b.size.width <= vw.width + px(0.5), "{name} at {w}: {b:?} in {vw:?}"); };
        inside("upd-card"); inside("upd-later"); inside("upd-now");
        cx.update(|cx| ws.update(cx, |w, cx| { w.upd.card = false; cx.notify(); }));
        // a tab's menu opened near the right edge stays in the window
        cx.update(|cx| ws.update(cx, |w, cx| { let pid = w.saved.active_id.clone().unwrap(); w.wins.tab_menu = Some((Piece { kind: "view".into(), id: "docker".into(), pid }, point(vw.width - px(10.), px(40.)))); cx.notify(); }));
        clear_probes(); frame(cx, h);
        inside("tm-new-window");
        cx.update(|cx| ws.update(cx, |w, cx| { w.wins.tab_menu = None; cx.notify(); }));
        // the session's menu likewise
        cx.update(|cx| ws.update(cx, |w, cx| { w.chat.sess_menu = Some(("s".into(), point(vw.width - px(10.), px(40.)))); cx.notify(); }));
        clear_probes(); frame(cx, h);
        inside("sm-new-window");
        cx.update(|cx| ws.update(cx, |w, cx| { w.chat.sess_menu = None; cx.notify(); }));
    }
}

/// ⌘⇧] / ⌘⇧[ in a window of its own switch that window's tabs, round.
#[gpui_kit::test]
fn next_tab_switches_the_tabs_of_a_window_of_its_own(cx: &mut TestAppContext) {
    let Setup { h, ws, a, b, .. } = setup(cx, Kind::Term);
    let id = cx.update(|cx| ws.update(cx, |w, cx| { let id = w.move_to_new_window(a.clone(), None, cx); w.move_to_window(b.clone(), id, None, cx); id }));
    frame_all(cx, &ws, h);
    let wh = handle(cx, &ws, id);
    let active = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).wins.get(id).map(|w| w.active)).unwrap();
    assert_eq!(active(cx), 1);
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.run_keymap_action("NextTab", window, cx); })).unwrap();
    assert_eq!(active(cx), 0, "round to the first");
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.run_keymap_action("PreviousTab", window, cx); })).unwrap();
    assert_eq!(active(cx), 1);
}

/// A rail button pressed with a small shake (GPUI makes it a drag after 2 points) still opens its panel; a tab the
/// same: a click is never lost to the drag that tears tabs off.
#[gpui_kit::test]
fn a_shaky_click_on_a_rail_button_or_a_tab_still_acts(cx: &mut TestAppContext) {
    let Setup { h, ws, a, b, .. } = setup(cx, Kind::Term);
    clear_probes(); frame(cx, h);
    let r = mid("rail-docker");
    down(cx, h, r); mv(cx, h, r + point(px(3.), px(1.))); mv(cx, h, r + point(px(4.), px(2.))); up(cx, h, r + point(px(4.), px(2.))); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).center), crate::ui::shell::Center::Docker, "Docker opened");
    assert!(wins(cx, &ws).is_empty());
    clear_probes(); frame(cx, h);
    let t = mid(&main_probe(&a));
    cx.update(|cx| ws.update(cx, |w, _| w.active_term = Some(b.id.clone())));
    down(cx, h, t); mv(cx, h, t + point(px(3.), px(0.))); mv(cx, h, t + point(px(4.), px(1.))); up(cx, h, t + point(px(4.), px(1.))); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).active_term.clone()), Some(a.id.clone()), "the tab was chosen");
}

/// Review (0.12.0): a panel in a window of its own shows the project the main window shows (it was pinned to the
/// project it was torn from, and Databases asked for in another project went to the wrong one).
#[gpui_kit::test]
fn a_panel_window_follows_the_main_windows_project(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    let mut p2 = st["projects"][0].clone(); p2["id"] = json!("p2"); p2["name"] = json!("second"); p2["sessions"] = json!([]); p2["activeSession"] = json!(null); p2["panes"] = json!([]);
    st["projects"].as_array_mut().unwrap().push(p2);
    let (h, ws) = open(cx, st);
    let id = cx.update(|cx| ws.update(cx, |w, cx| { let id = w.move_to_new_window(Piece { kind: "view".into(), id: "database".into(), pid: String::new() }, None, cx); w.switch_project("p2"); id }));
    frame_all(cx, &ws, h);
    let shown = cx.update(|cx| ws.update(cx, |w, _| { w.ctx_enter(id); let p = w.saved.active_id.clone(); w.ctx_leave(false); p }));
    assert_eq!(shown.as_deref(), Some("p2"), "the Databases window shows the main window's project");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()).as_deref(), Some("p2"), "and the main window keeps it");
}

/// Review (0.12.0): a file opened from a chat window (a link in Claude's answer) opens in the main window, which
/// shows the editor and comes to the front; the chat window keeps its chat.
#[gpui_kit::test]
fn a_file_opened_from_a_chat_window_opens_in_the_main_window(cx: &mut TestAppContext) {
    let Setup { h, ws, a, .. } = setup(cx, Kind::Session);
    let f = format!("{}/a.py", cx.read(|cx| ws.read(cx).project().unwrap().root.clone()));
    let id = cx.update(|cx| ws.update(cx, |w, cx| { w.center = crate::ui::shell::Center::Database; w.move_to_new_window(a.clone(), None, cx) }));
    frame_all(cx, &ws, h);
    let wh = handle(cx, &ws, id);
    let f2 = f.clone();
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_file(&f2, window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(f.clone()), "the main window shows the file");
    assert_eq!(cx.read(|cx| ws.read(cx).center), crate::ui::shell::Center::Editor, "in its editor");
    assert_eq!(wins(cx, &ws)[0].1, vec![a.clone()], "the chat window keeps only its chat");
    assert_eq!(cx.read(|cx| ws.read(cx).wins.in_use), MAIN, "the main window comes to the front");
}

/// Review (0.12.0): a window holding a terminal and a database console opens again at the next start (their tabs
/// got new ids at each start, so the window was dropped and the saved list written over).
#[gpui_kit::test]
fn a_window_with_a_terminal_and_a_console_comes_back(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("c1", "dev")]));
    let root = st["projects"][0]["root"].as_str().unwrap().to_string();
    st["projects"][0]["dbConsoles"] = json!([{"id": "dbq1", "conn": "c1", "db": "shop", "title": "Orders", "sql": "SELECT 1"}]);
    st["terms"] = json!([{"id": "tq1", "proj": "p", "title": "Server", "cwd": root}]);
    st["windows"] = json!([{"pieces": [{"kind": "term", "id": "tq1", "pid": "p"}, {"kind": "db", "id": "dbq1", "pid": "p"}], "active": 1}]);
    let (h, ws) = open(cx, st);
    for _ in 0..6 { frame_all(cx, &ws, h); }
    let w = wins(cx, &ws);
    assert_eq!(w.len(), 1, "the window came back");
    assert_eq!(w[0].1.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), vec!["tq1".to_string(), "dbq1".to_string()], "with its terminal and its console");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.windows.len()), 1, "still saved");
}

// ---------------------------------------------------------------------------------------------- (0.13.0) displays

use crate::ui::wins::{Screen, FAKE_FULL, FAKE_SCREENS, OPENED};
#[derive(Clone, Copy, Debug)]
enum Side { Right, Left, Above }
fn b(x: f32, y: f32, w: f32, h: f32) -> gpui_kit::Bounds<Pixels> { gpui_kit::Bounds { origin: point(px(x), px(y)), size: gpui_kit::size(px(w), px(h)) } }
/// The main display (1440×900, its menu bar 25 points) and a second one (1920×1080) on one side of it, in the
/// desktop's points (the main display's top left is 0,0; y down): left of it has negative x, above it negative y.
fn displays(side: Side) -> (Screen, Screen) {
    let main = Screen { id: 1, frame: b(0., 0., 1440., 900.), visible: b(0., 25., 1440., 800.) };
    let (x, y) = match side { Side::Right => (1440., -60.), Side::Left => (-1920., -180.), Side::Above => (-240., -1080.) };
    let second = Screen { id: 2, frame: b(x, y, 1920., 1080.), visible: b(x, y + 25., 1920., 1055.) };
    FAKE_SCREENS.with(|f| *f.borrow_mut() = vec![main, second]);
    (main, second)
}
fn on(s: &Screen, p: P) -> bool { s.frame.contains(&p) }
/// Two places are the same, give or take float rounding.
fn same(a: P, b: P) -> bool { (a.x - b.x).abs() < px(0.01) && (a.y - b.y).abs() < px(0.01) }

/// (0.13.0, the owner's report on two displays) With the main window on a second display (right of, left of, or above
/// the main display): reordering stays a reorder; a tab torn off there opens there under the pointer (it jumped to the
/// main display); the window keeps the tab under the pointer exactly where it was taken, also crossing to the other
/// display; near the top it stops below the menu bar; back over the bar it joins it and no window is left; a lone
/// tab's window is dragged by its tab from where it was taken (no jump) and joins a bar too.
fn two_displays(cx: &mut TestAppContext, side: Side) {
    let Setup { h, ws, a, b: bb, c } = setup(cx, Kind::File);
    let (main, second) = displays(side);
    let mo = second.visible.origin + point(px(60.), px(40.));
    FAKE_AT.with(|f| { f.borrow_mut().insert(MAIN, mo); });
    OPENED.with(|o| o.borrow_mut().clear());
    // 1. drag to reorder on the second display: only a reorder
    clear_probes(); frame(cx, h);
    let (pa, pb) = (mid(&main_probe(&a)), mid(&main_probe(&bb)));
    down(cx, h, pa); mv(cx, h, pa + point(px(12.), px(3.))); frame(cx, h); mv(cx, h, pb); frame(cx, h); up(cx, h, pb); frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "{side:?}: a reorder makes no window");
    let o = main_order(cx, &ws, &a); assert!(o.iter().position(|x| *x == a.id) > o.iter().position(|x| *x == bb.id), "{side:?}: reordered: {o:?}");
    // 2. torn off on the second display: its window opens there, under the pointer
    clear_probes(); frame(cx, h);
    let pa = mid(&main_probe(&a));
    down(cx, h, pa); mv(cx, h, pa + point(px(12.), px(3.))); frame(cx, h);
    let out = point(pa.x + px(40.), pa.y + px(260.));
    mv(cx, h, out); frame_all(cx, &ws, h);
    let w = wins(cx, &ws); assert_eq!(w.len(), 1, "{side:?}: torn off"); let t = w[0].0;
    let at = at_of(cx, &ws, t);
    assert!(on(&second, at), "{side:?}: the window is on the second display, where the tab was: {at:?}");
    let opened = OPENED.with(|o| o.borrow().iter().rev().find(|x| x.0 == t).cloned()).expect("opened");
    assert_eq!(opened.2, Some(second.id), "{side:?}: opened on the second display");
    assert_eq!(opened.1.origin, at - second.frame.origin, "{side:?}: at its place there (GPUI takes it relative to the display)");
    let off = (mo + out) - at;
    assert!(off.x > px(0.) && off.y > px(0.) && off.y < px(60.), "{side:?}: the pointer is on the window's tab: {off:?}");
    mv(cx, h, out + point(px(50.), px(30.)));
    let now = at_of(cx, &ws, t); assert!(same(now, at + point(px(50.), px(30.))), "{side:?}: it follows the pointer: {now:?}");
    // 3. across to the main display: on it, with the tab still under the pointer where it was taken
    let g = point(px(700.), px(420.));
    mv(cx, h, g - mo);
    let now = at_of(cx, &ws, t); assert!(same(now, g - off), "{side:?}: the same place under the pointer on the main display: {now:?}");
    assert!(on(&main, at_of(cx, &ws, t) + off), "{side:?}: on the main display");
    // 4. at the top of a display: it stops below the menu bar (never jumps)
    let top = point(px(700.), px(3.));
    mv(cx, h, top - mo);
    let now = at_of(cx, &ws, t);
    assert!(same(now, point(top.x - off.x, main.visible.origin.y)), "{side:?}: kept below the menu bar, under the pointer sideways: {now:?}");
    // 5. back over the main window's bar (on the second display): it joins, no window is left; let go: reordered there
    clear_probes(); frame(cx, h);
    let back = mid(&main_probe(&c));
    mv(cx, h, back); frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty() && in_main(cx, &ws, &a), "{side:?}: back in the main bar");
    clear_probes(); frame(cx, h);
    let back = mid(&main_probe(&c));
    up(cx, h, back); frame_all(cx, &ws, h);
    none_left_over(cx, &ws, &format!("{side:?} back in the bar"));
    // 6. dropped on the main display: a window there
    clear_probes(); frame(cx, h);
    let pa = mid(&main_probe(&a));
    down(cx, h, pa); mv(cx, h, pa + point(px(12.), px(3.))); frame(cx, h);
    mv(cx, h, out); frame_all(cx, &ws, h);
    let g2 = point(px(500.), px(380.));
    mv(cx, h, g2 - mo); up(cx, h, g2 - mo); frame_all(cx, &ws, h);
    let w = wins(cx, &ws); assert_eq!(w.len(), 1, "{side:?}: a window after letting go away from the bars"); let t2 = w[0].0;
    assert!(on(&main, at_of(cx, &ws, t2)), "{side:?}: on the main display");
    none_left_over(cx, &ws, &format!("{side:?} dropped on the main display"));
    // 7. its only tab drags the window at once, from where it was taken, onto the second display and into a bar
    frame_win(cx, &ws, t2);
    let pw = mid(&win_probe(&a)); let wh = handle(cx, &ws, t2); let at0 = at_of(cx, &ws, t2);
    down(cx, wh, pw); mv(cx, wh, pw + point(px(12.), px(3.))); frame_all(cx, &ws, h);
    mv(cx, wh, pw + point(px(14.), px(4.)));
    let now = at_of(cx, &ws, t2); assert!(same(now, at0), "{side:?}: the window does not jump when its drag begins: {now:?}");
    let g3 = second.visible.origin + point(px(400.), px(500.));
    let l = g3 - at_of(cx, &ws, t2); mv(cx, wh, l);
    let now = at_of(cx, &ws, t2); assert!(same(now, g3 - pw - point(px(14.), px(4.))), "{side:?}: the window follows with its tab under the pointer: {now:?}");
    assert!(on(&second, at_of(cx, &ws, t2)), "{side:?}: on the second display now");
    clear_probes(); frame(cx, h);
    let onto = mo + mid(&main_probe(&c));
    let l = onto - at_of(cx, &ws, t2); mv(cx, wh, l); frame_all(cx, &ws, h);
    assert!(in_main(cx, &ws, &a), "{side:?}: joined the main window's bar");
    let l = onto - at_of(cx, &ws, t2); up(cx, wh, l); frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "{side:?}: its window closed");
    none_left_over(cx, &ws, &format!("{side:?} a lone tab's window joined a bar"));
    FAKE_SCREENS.with(|f| f.borrow_mut().clear()); FAKE_AT.with(|f| f.borrow_mut().clear());
}
#[gpui_kit::test] fn tabs_tear_off_and_join_on_a_display_right_of_the_main_one(cx: &mut TestAppContext) { two_displays(cx, Side::Right) }
#[gpui_kit::test] fn tabs_tear_off_and_join_on_a_display_left_of_the_main_one(cx: &mut TestAppContext) { two_displays(cx, Side::Left) }
#[gpui_kit::test] fn tabs_tear_off_and_join_on_a_display_above_the_main_one(cx: &mut TestAppContext) { two_displays(cx, Side::Above) }

/// (0.13.0) In full screen a torn-off tab opens over the full-screen window, in its Space (macOS gave it a full-screen
/// Space of its own), and so does Move Tab to New Window; reordering there stays a reorder; once no Tern window is
/// in full screen, they are ordinary windows again.
#[gpui_kit::test]
fn a_tab_torn_off_in_full_screen_stays_over_it(cx: &mut TestAppContext) {
    let Setup { h, ws, a, b, c } = setup(cx, Kind::File);
    FAKE_FULL.with(|f| { f.borrow_mut().insert(MAIN); });
    clear_probes(); frame(cx, h);
    let (pa, pb) = (mid(&main_probe(&a)), mid(&main_probe(&b)));
    down(cx, h, pa); mv(cx, h, pa + point(px(12.), px(3.))); frame(cx, h); mv(cx, h, pb); frame(cx, h); up(cx, h, pb); frame_all(cx, &ws, h);
    assert!(wins(cx, &ws).is_empty(), "a reorder in full screen makes no window");
    clear_probes(); frame(cx, h);
    let pa = mid(&main_probe(&a));
    down(cx, h, pa); mv(cx, h, pa + point(px(12.), px(3.))); frame(cx, h);
    let out = point(pa.x + px(40.), pa.y + px(260.));
    mv(cx, h, out); frame_all(cx, &ws, h); up(cx, h, out); frame_all(cx, &ws, h);
    let w = wins(cx, &ws); assert_eq!(w.len(), 1);
    assert!(cx.read(|cx| ws.read(cx).wins.get(w[0].0).unwrap().over_full), "the torn-off window stays over the full-screen one");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_file(&c.id, window, cx); w.run_keymap_action("Tern.MoveTabToNewWindow", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(wins(cx, &ws).len(), 2);
    assert!(cx.read(|cx| ws.read(cx).wins.list.iter().all(|w| w.over_full)), "Move Tab to New Window in full screen: over it too");
    FAKE_FULL.with(|f| f.borrow_mut().clear());
    cx.update(|cx| ws.update(cx, |w, _| w.wins_full_check()));
    assert!(cx.read(|cx| ws.read(cx).wins.list.iter().all(|w| !w.over_full)), "out of full screen: ordinary windows");
}

/// (0.13.0) The desktop's displays: a point finds its display (left of the main one: negative x; above: negative y),
/// a point between displays the nearest one; a window opens inside what its display shows, relative to it.
#[gpui_kit::test]
fn windows_open_on_the_display_of_their_point(_cx: &mut TestAppContext) {
    for side in [Side::Right, Side::Left, Side::Above] {
        let (main, second) = displays(side);
        let p = second.frame.origin + point(px(300.), px(200.));
        assert_eq!(crate::ui::wins::screen_of(p).map(|s| s.id), Some(2), "{side:?}");
        assert_eq!(crate::ui::wins::screen_of(point(px(10.), px(10.))).map(|s| s.id), Some(1), "{side:?}");
        let (bounds, d) = crate::ui::wins::open_place(p, gpui_kit::size(px(800.), px(600.)), None).unwrap();
        assert_eq!(u64::from(d), 2); assert_eq!(bounds.origin, point(px(300.), px(200.)), "{side:?}: relative to its display");
        // too near the bottom right: kept inside what the display shows
        let far = second.visible.origin + second.visible.size.into() - point(px(10.), px(10.));
        let (bounds, _) = crate::ui::wins::open_place(far, gpui_kit::size(px(800.), px(600.)), None).unwrap();
        assert!(second.visible.contains(&(second.frame.origin + bounds.origin + point(px(800.), px(600.)) - point(px(1.), px(1.)))), "{side:?}: inside");
        let _ = main;
    }
    FAKE_SCREENS.with(|f| f.borrow_mut().clear());
}

// ---------------------------------------------------------------------------------------------- (0.13.0) project windows

/// Three projects in three temp folders (each with a file), the first one shown.
fn three_projects(tag: &str) -> (serde_json::Value, Vec<String>) {
    let mut st = state(json!([]), json!({}));
    let mut roots = vec![];
    let mut ps = vec![];
    for (i, id) in ["p1", "p2", "p3"].iter().enumerate() {
        let root = std::env::temp_dir().join(format!("tern-pw-{tag}-{}-{id}", std::process::id()));
        let _ = std::fs::create_dir_all(&root); std::fs::write(root.join(format!("f{i}.txt")), format!("{i}")).unwrap();
        let r = root.to_string_lossy().to_string();
        ps.push(json!({"id": id, "name": format!("proj{}", i + 1), "root": r, "color": "#7aa2ff", "tabs": [], "sessions": [], "split": "1", "panes": []}));
        roots.push(r);
    }
    st["projects"] = json!(ps); st["activeId"] = json!("p1"); st["layout"]["claudeOpen"] = json!(false);
    (st, roots)
}
fn proj(id: &str) -> Piece { Piece { kind: "project".into(), id: id.into(), pid: id.into() } }
fn main_projects(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> { cx.read(|cx| ws.read(cx).main_bar_items("project")) }
fn full_wins(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<(u64, Vec<String>)> { cx.read(|cx| ws.read(cx).wins.list.iter().filter(|w| w.full).map(|w| (w.id, w.pieces.iter().map(|p| p.id.clone()).collect())).collect()) }

/// (0.13.0) A project tab follows Chrome's tab rules (the owner's key test, paired with reordering): inside its bar it
/// reorders; out of it the project becomes a project window of its own (a whole Tern window: its own project tabs,
/// files, Claude) that follows the pointer; back over the bar it joins it; onto another window's project tabs it joins
/// them. A project window's own tabs tear off and come back to it; the main window never shows its projects; its red
/// button closes its projects.
#[gpui_kit::test]
fn a_project_tab_tears_off_into_a_project_window_and_back(cx: &mut TestAppContext) {
    FAKE_AT.with(|f| { f.borrow_mut().clear(); f.borrow_mut().insert(MAIN, point(px(0.), px(0.))); });
    FAKE_SCREENS.with(|f| f.borrow_mut().clear());
    let (st, roots) = three_projects("tear");
    let (h, ws) = open(cx, st);
    // 1. reorder inside the project bar: no window
    clear_probes(); frame(cx, h);
    let (p1, p2) = (mid("ptab-p1"), mid("ptab-p2"));
    down(cx, h, p1); mv(cx, h, p1 + point(px(12.), px(3.))); frame(cx, h); mv(cx, h, p2); frame(cx, h); up(cx, h, p2); frame_all(cx, &ws, h);
    assert!(full_wins(cx, &ws).is_empty(), "a reorder makes no window: {:?} {:?}", crate::ui::wins::GEO.with(|g| g.borrow().iter().filter(|(k, _)| k.1.contains("project")).map(|(k, v)| (k.clone(), *v)).collect::<Vec<_>>()), (p1, p2));
    // (GPUI's own drop reorders the project tabs)
    let o = main_projects(cx, &ws); assert_eq!(o.len(), 3, "{o:?}");
    // 2. out of the bar: a project window that follows the pointer; back over the bar: joined again
    clear_probes(); frame(cx, h);
    let p2 = mid("ptab-p2");
    down(cx, h, p2); mv(cx, h, p2 + point(px(12.), px(3.))); frame(cx, h);
    let out = point(p2.x + px(60.), p2.y + px(300.));
    mv(cx, h, out); frame_all(cx, &ws, h);
    let fw = full_wins(cx, &ws); assert_eq!(fw.len(), 1, "a project window"); assert_eq!(fw[0].1, vec!["p2".to_string()]);
    assert!(!main_projects(cx, &ws).contains(&"p2".to_string()), "the main window no longer shows it");
    let w = fw[0].0; let at1 = at_of(cx, &ws, w);
    mv(cx, h, out + point(px(40.), px(20.)));
    assert!(same(at_of(cx, &ws, w), at1 + point(px(40.), px(20.))), "it follows the pointer");
    clear_probes(); frame(cx, h);
    let back = mid("ptab-p3");
    mv(cx, h, back); frame_all(cx, &ws, h);
    assert!(full_wins(cx, &ws).iter().all(|x| x.1.is_empty()), "back over the bar: no project window left");
    assert!(main_projects(cx, &ws).contains(&"p2".to_string()));
    up(cx, h, back); frame_all(cx, &ws, h);
    none_left_over(cx, &ws, "a project back in its bar");
    // 3. torn off and let go: a project window; the main window shows another project
    clear_probes(); frame(cx, h);
    let p2 = mid("ptab-p2");
    down(cx, h, p2); mv(cx, h, p2 + point(px(12.), px(3.))); frame(cx, h);
    mv(cx, h, out); frame_all(cx, &ws, h); up(cx, h, out); frame_all(cx, &ws, h);
    let fw = full_wins(cx, &ws); assert_eq!(fw.len(), 1); let w = fw[0].0;
    let wh = handle(cx, &ws, w);
    clear_probes(); frame(cx, wh);
    assert!(drawn("ptab-p2") && !drawn("ptab-p1"), "the project window shows its own project tabs only");
    clear_probes(); frame(cx, h);
    assert!(!drawn("ptab-p2") && drawn("ptab-p1"), "the main window leaves it out");
    assert_ne!(cx.read(|cx| ws.read(cx).saved.active_id.clone()), Some("p2".into()), "the main window shows one of its own");
    // 4. in the project window: a file opens there, ⌘W closes it there; the main window is untouched
    let f = format!("{}/f1.txt", roots[1]);
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); w.open_file(&f, window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert!(cx.read(|cx| ws.read(cx).saved.projects.iter().find(|p| p.id == "p2").unwrap().tabs.iter().any(|t| t.path == f)), "opened in its project");
    clear_probes(); frame(cx, wh);
    assert!(drawn(&format!("tab:{f}")), "its tab is drawn in the project window: {:?} {:?}", crate::ui::kit::PROBES.with(|p| p.borrow().keys().filter(|k| k.contains("tab")).cloned().collect::<Vec<_>>()), cx.read(|cx| { let w = ws.read(cx); (w.wins.get(w.wins.list[0].id).map(|x| (x.ctx.active_id.clone(), x.ctx.center)), w.saved.active_id.clone()) }));
    // its own file tab tears off into a window of its own and comes back onto ITS bar (not the main window's)
    let pf = mid(&format!("tab:{f}"));
    down(cx, wh, pf); mv(cx, wh, pf + point(px(12.), px(3.))); frame(cx, wh);
    mv(cx, wh, point(pf.x + px(30.), pf.y + px(280.))); frame_all(cx, &ws, h);
    let fp = Piece { kind: "file".into(), id: f.clone(), pid: "p2".into() };
    let tw = cx.read(|cx| ws.read(cx).wins.holder("file", &f)).expect("torn off");
    assert_eq!(cx.read(|cx| ws.read(cx).wins.get(tw).map(|x| x.owner)), Some(w), "it belongs to the project window");
    clear_probes(); frame(cx, wh);
    // (the project window's file bar is empty now: back over its tab bar area, its first tab's place)
    let wat = at_of(cx, &ws, w);
    let bar = crate::ui::wins::GEO.with(|g| g.borrow().get(&(w, "bar:file".to_string())).copied());
    let b = bar.expect("the project window's file bar is drawn");
    let target = wat + b.origin + point(px(20.), b.size.height / 2.); let l = target - wat; mv(cx, wh, l); frame_all(cx, &ws, h);
    assert!(cx.read(|cx| ws.read(cx).wins.holder("file", &f)).is_none(), "back in the project window's bar");
    up(cx, wh, l); let _ = fp;
    frame_all(cx, &ws, h);
    assert!(cx.read(|cx| ws.read(cx).wins.holder("file", &f)).is_none() && wins(cx, &ws).iter().all(|x| x.0 == w), "only the project window is left");
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w2, cx| { w2.act_in(window, cx); w2.open_file(&f, window, cx); w2.run_keymap_action("CloseContent", window, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert!(!cx.read(|cx| ws.read(cx).saved.projects.iter().find(|p| p.id == "p2").unwrap().tabs.iter().any(|t| t.path == f)), "⌘W in the project window closed its file");
    // 5. a main window's project dragged onto the project window's project tabs: it joins them
    clear_probes(); frame(cx, h); frame_win(cx, &ws, w);
    let target = at_of(cx, &ws, w) + mid("ptab-p2");
    clear_probes(); frame(cx, h);
    let p3 = mid("ptab-p3");
    down(cx, h, p3); mv(cx, h, p3 + point(px(12.), px(3.))); frame(cx, h);
    mv(cx, h, point(p3.x + px(40.), p3.y + px(260.))); frame_all(cx, &ws, h);
    mv(cx, h, target); frame_all(cx, &ws, h); up(cx, h, target); frame_all(cx, &ws, h);
    let fw = full_wins(cx, &ws); assert_eq!(fw.len(), 1, "{fw:?}"); assert_eq!(fw[0].1.len(), 2, "joined the project window: {fw:?}");
    assert_eq!(main_projects(cx, &ws), vec!["p1".to_string()]);
    none_left_over(cx, &ws, "a project joined another window");
    // its title is its project's name (the Window menu lists windows by it)
    frame_win(cx, &ws, w);
    let title = cx.read(|cx| ws.read(cx).wins.get(w).map(|x| x.title.clone())).unwrap();
    assert!(title.starts_with("proj"), "titled by its project: {title}");
    // 6. its red button closes its projects and the window
    let closed = cx.update_window(wh, |_, window, cx| ws.update(cx, |w2, cx| w2.win_should_close_pub(w, window, cx))).unwrap();
    frame_all(cx, &ws, h);
    assert!(closed && full_wins(cx, &ws).is_empty(), "closed");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.projects.iter().map(|p| p.id.clone()).collect::<Vec<_>>()), vec!["p1".to_string()], "its projects closed with it");
    for r in roots { let _ = std::fs::remove_dir_all(r); }
}

/// (0.13.0) File → New Window opens an empty project window in this Tern; a folder opened there opens in it. A window
/// that shows a project asks This Window / New Window (PhpStorm), "Remember my choice" keeps the answer; a project open
/// in another window brings that window to the front instead of opening twice.
#[gpui_kit::test]
fn new_window_and_where_a_project_opens(cx: &mut TestAppContext) {
    FAKE_AT.with(|f| { f.borrow_mut().clear(); f.borrow_mut().insert(MAIN, point(px(0.), px(0.))); });
    let (mut st, roots) = three_projects("where");
    st["projects"] = json!([st["projects"][0].clone()]);
    let (h, ws) = open(cx, st);
    let extra: Vec<String> = (4..8).map(|i| { let r = std::env::temp_dir().join(format!("tern-pw-where-{}-x{i}", std::process::id())); let _ = std::fs::create_dir_all(&r); r.to_string_lossy().to_string() }).collect();
    let pid_of = |cx: &mut TestAppContext, r: &str| cx.read(|cx| ws.read(cx).saved.projects.iter().find(|p| p.root == r).map(|p| p.id.clone()));
    // New Window: empty, its welcome screen; Open Folder there opens in it without asking
    let w = cx.update(|cx| ws.update(cx, |w, cx| w.new_project_window(cx)));
    frame_all(cx, &ws, h);
    assert_eq!(full_wins(cx, &ws), vec![(w, vec![])], "an empty project window");
    let wh = handle(cx, &ws, w);
    let r4 = extra[0].clone();
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w2, cx| { w2.act_in(window, cx); w2.open_project_from(&r4, cx); })).unwrap();
    frame_all(cx, &ws, h);
    let p4 = pid_of(cx, &r4).expect("opened");
    assert_eq!(full_wins(cx, &ws), vec![(w, vec![p4.clone()])], "opened in the new window");
    assert!(cx.read(|cx| ws.read(cx).wins.where_ask.is_none()), "an empty window does not ask");
    // a window showing a project asks; New Window makes a project window of its own
    let r5 = extra[1].clone();
    cx.update_window(wh, |_, window, cx| ws.update(cx, |w2, cx| { w2.act_in(window, cx); w2.open_project_asking(&r5, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert!(cx.read(|cx| ws.read(cx).wins.where_ask.is_some()), "This Window / New Window is asked");
    click(cx, wh, "where-new"); frame_all(cx, &ws, h);
    let p5 = pid_of(cx, &r5).expect("opened");
    assert_eq!(full_wins(cx, &ws).len(), 2, "a second project window");
    assert!(full_wins(cx, &ws).iter().any(|x| x.1 == vec![p5.clone()]));
    // This Window with Remember: a project tab here, and the next one does not ask
    let r6 = extra[2].clone();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w2, cx| { w2.act_in(window, cx); w2.open_project_asking(&r6, cx); })).unwrap();
    frame_all(cx, &ws, h);
    click(cx, h, "where-remember"); click(cx, h, "where-this"); frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.open_in.clone()), "this");
    let p6 = pid_of(cx, &r6).expect("opened");
    assert!(main_projects(cx, &ws).contains(&p6), "a project tab of the main window");
    let r7 = extra[3].clone();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w2, cx| { w2.act_in(window, cx); w2.open_project_asking(&r7, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert!(cx.read(|cx| ws.read(cx).wins.where_ask.is_none()) && main_projects(cx, &ws).contains(&pid_of(cx, &r7).unwrap()), "remembered: no question");
    // a project open in another window: that window shows it, nothing opens twice
    let n = cx.read(|cx| ws.read(cx).saved.projects.len());
    let r4b = r4.clone();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w2, cx| { w2.act_in(window, cx); w2.open_project_from(&r4b, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).saved.projects.len()), n, "not opened twice");
    assert_eq!(cx.read(|cx| ws.read(cx).wins.in_use), w, "its window is in front");
    for r in roots.into_iter().chain(extra) { let _ = std::fs::remove_dir_all(r); }
}

/// (0.13.0) Project windows come back after a restart (their projects, the one shown, their place), and a window of
/// its own torn out of one belongs to it again; the main window leaves their projects out.
#[gpui_kit::test]
fn project_windows_are_remembered_and_restored(cx: &mut TestAppContext) {
    FAKE_AT.with(|f| f.borrow_mut().clear());
    let (mut st, roots) = three_projects("restore");
    st["windows"] = json!([
        {"pieces": [{"kind": "project", "id": "p2", "pid": "p2"}, {"kind": "project", "id": "p3", "pid": "p3"}], "active": 1, "full": true, "place": {"display": "", "x": 100.0, "y": 80.0, "w": 1200.0, "h": 800.0}},
        {"pieces": [{"kind": "view", "id": "docker", "pid": ""}], "owner": "p3"}
    ]);
    let (h, ws) = open(cx, st);
    frame_all(cx, &ws, h);
    let fw = full_wins(cx, &ws); assert_eq!(fw.len(), 1); assert_eq!(fw[0].1, vec!["p2".to_string(), "p3".to_string()]);
    assert_eq!(main_projects(cx, &ws), vec!["p1".to_string()], "the main window leaves them out");
    let pw = fw[0].0;
    assert_eq!(cx.read(|cx| ws.read(cx).win_active_project(pw)), Some("p3".into()), "the project it showed");
    let panel = cx.read(|cx| ws.read(cx).wins.view_out("docker")).expect("the panel window");
    assert_eq!(cx.read(|cx| ws.read(cx).wins.get(panel).map(|w| w.owner)), Some(pw), "it belongs to the project window again");
    // the panel shows that window's project
    cx.update(|cx| ws.update(cx, |w, _| { w.ctx_enter(panel); }));
    assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()), Some("p3".into()));
    cx.update(|cx| ws.update(cx, |w, _| w.ctx_leave(false)));
    let saved = cx.read(|cx| serde_json::to_value(&ws.read(cx).saved).unwrap());
    assert_eq!(saved["windows"][0]["full"], json!(true));
    assert_eq!(saved["windows"][1]["owner"], json!("p2"), "saved with a project of the window it belongs to");
    for r in roots { let _ = std::fs::remove_dir_all(r); }
}

/// (review 0.13.0) Opening a project that is already open in the project window in use switches to it there (its
/// context was in, and the switch was written to a copy and lost).
#[gpui_kit::test]
fn opening_a_project_of_the_window_in_use_shows_it(cx: &mut TestAppContext) {
    FAKE_AT.with(|f| f.borrow_mut().clear());
    let (st, roots) = three_projects("show");
    let (h, ws) = open(cx, st);
    let w = cx.update(|cx| ws.update(cx, |w, cx| w.move_to_new_window(proj("p2"), None, cx)));
    cx.update(|cx| ws.update(cx, |x, cx| x.move_to_window(proj("p3"), w, None, cx)));
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).win_active_project(w)), Some("p3".into()));
    let wh = handle(cx, &ws, w);
    let r2 = roots[1].clone();
    cx.update_window(wh, |_, window, cx| ws.update(cx, |x, cx| { x.act_in(window, cx); x.open_project_asking(&r2, cx); })).unwrap();
    frame_all(cx, &ws, h);
    assert_eq!(cx.read(|cx| ws.read(cx).win_active_project(w)), Some("p2".into()), "the window shows it");
    assert!(cx.read(|cx| ws.read(cx).wins.where_ask.is_none()), "nothing asked: it is open");
    assert_eq!(main_projects(cx, &ws), vec!["p1".to_string()]);
    for r in roots { let _ = std::fs::remove_dir_all(r); }
}
