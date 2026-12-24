//! (0.18.0) UI tests of opening things: the shared opener (chat, files, Markdown preview, terminal), links, pages.
use crate::ui::shell::Workspace;
use crate::uitests::{click, frame, open, own_folder, press, state, wait_for};
use gpui_kit::{point, px, AnyWindowHandle, AppContext, Bounds, Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, TestAppContext};
use serde_json::json;

fn probe_of(k: &str) -> Bounds<Pixels> { crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.as_str() == k).map(|(_, b)| *b)).unwrap_or_else(|| panic!("{k} not drawn")) }
fn active(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String { cx.read(|cx| ws.read(cx).project().and_then(|p| p.active.clone()).unwrap_or_default()) }
fn toast(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String { cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()).unwrap_or_default()) }
/// A project with a repository inside it, and the chat's last reply being `md`.
fn chat(cx: &mut TestAppContext, tag: &str, md: &str) -> (AnyWindowHandle, Entity<Workspace>, String) { chat_with(cx, tag, md, &[]) }
fn chat_with(cx: &mut TestAppContext, tag: &str, md: &str, more: &[&str]) -> (AnyWindowHandle, Entity<Workspace>, String) {
    let mut st = state(json!([{"kind": "text", "text": md}]), json!({}));
    let root = own_folder(&mut st, tag);
    std::fs::create_dir_all(format!("{root}/repo/src/my docs")).unwrap();
    for f in ["repo/src/deep.rs", "repo/src/my docs/a note.md", "Dockerfile"] { std::fs::write(format!("{root}/{f}"), "one\ntwo\nthree\n").unwrap(); }
    for f in more { let p = std::path::PathBuf::from(format!("{root}/{f}")); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "one\ntwo\nthree\n").unwrap(); }
    let (h, ws) = open(cx, st); frame(cx, h);
    (h, ws, root)
}
/// A real press and release at a point of the window.
pub(crate) fn click_abs(cx: &mut TestAppContext, h: AnyWindowHandle, at: Point<Pixels>, button: MouseButton, modifiers: Modifiers) {
    cx.update_window(h, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
        window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position: at, modifiers, click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position: at, modifiers, click_count: 1 }), cx);
    }).unwrap();
    cx.run_until_parked(); frame(cx, h);
}
/// Click the first words of the reply, and wait for the answer (it comes from a background thread).
fn click_reply(cx: &mut TestAppContext, h: AnyWindowHandle) {
    let b = probe_of("s:0:md");
    click_abs(cx, h, point(b.origin.x + px(6.), b.origin.y + px(9.)), MouseButton::Left, Default::default());
}

#[gpui_kit::test]
fn a_relative_markdown_link_in_the_chat_opens_the_file(cx: &mut TestAppContext) {
    let (h, ws, root) = chat(cx, "op-mdlink", "[the deep file](repo/src/deep.rs)");
    click_reply(cx, h);
    assert_eq!(active(cx, &ws), format!("{root}/repo/src/deep.rs"), "toast {:?}, url {:?}", toast(cx, &ws), cx.opened_url());
}
#[gpui_kit::test]
fn a_home_path_in_the_chat_opens_that_file(cx: &mut TestAppContext) {
    let home = std::env::var("HOME").unwrap(); let dir = format!(".tern-uitest-{}", std::process::id());
    std::fs::create_dir_all(format!("{home}/{dir}")).unwrap(); std::fs::write(format!("{home}/{dir}/x.md"), "hi\n").unwrap();
    let (h, ws, _) = chat(cx, "op-home", &format!("`~/{dir}/x.md` is it"));
    click_reply(cx, h);
    let (a, t) = (active(cx, &ws), toast(cx, &ws)); let _ = std::fs::remove_dir_all(format!("{home}/{dir}"));
    assert_eq!(a, format!("{home}/{dir}/x.md"), "toast {t:?}");
}
#[gpui_kit::test]
fn a_path_of_a_repo_inside_the_project_is_found(cx: &mut TestAppContext) {
    let (h, ws, root) = chat(cx, "op-sub", "`src/deep.rs:2` is it");
    click_reply(cx, h);
    assert_eq!(active(cx, &ws), format!("{root}/repo/src/deep.rs"), "toast {:?}", toast(cx, &ws));
}
#[gpui_kit::test]
fn a_path_with_spaces_or_no_known_ending_is_a_link(cx: &mut TestAppContext) {
    let (h, ws, root) = chat(cx, "op-space", "`repo/src/my docs/a note.md` is it");
    click_reply(cx, h);
    assert_eq!(active(cx, &ws), format!("{root}/repo/src/my docs/a note.md"), "toast {:?}", toast(cx, &ws));
}
const CMD: Modifiers = Modifiers { control: false, alt: false, shift: false, platform: true, function: false };
/// Whether it is drawn now (a probe's last place stays known after it is gone).
fn drawn(cx: &mut TestAppContext, h: AnyWindowHandle, k: &str) -> bool { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); crate::ui::kit::PROBES.with(|p| p.borrow().iter().any(|(n, _)| n.as_str() == k)) }
/// A window with `file` (made in its own project with this text) open in the editor.
fn editor(cx: &mut TestAppContext, tag: &str, file: &str, text: &str, more: &[(&str, &str)]) -> (AnyWindowHandle, Entity<Workspace>, String) {
    let mut st = state(json!([]), json!({})); let root = own_folder(&mut st, tag);
    for (f, t) in more.iter().chain([&(file, text)]) { let p = std::path::PathBuf::from(format!("{root}/{f}")); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
    st["projects"][0]["tabs"] = json!([{"path": format!("{root}/{file}")}]); st["projects"][0]["active"] = json!(format!("{root}/{file}"));
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    (h, ws, root)
}
/// The middle of some text of an open editor, in the window.
fn text_at(cx: &mut TestAppContext, ws: &Entity<Workspace>, path: &str, what: &str) -> Point<Pixels> {
    cx.read(|cx| { let s = ws.read(cx).editors.docs[path].state.read(cx); let o = s.value().find(what).expect("in the text"); let b = s.range_to_bounds(&(o..o + what.len())).expect("shown"); point(b.origin.x + b.size.width / 2., b.origin.y + b.size.height / 2.) })
}
/// ⌘-click: the pointer rests on it with ⌘ first (the editor looks the link up), then the click.
fn cmd_click(cx: &mut TestAppContext, h: AnyWindowHandle, at: Point<Pixels>) {
    cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: CMD }), cx); }).unwrap();
    cx.executor().advance_clock(std::time::Duration::from_millis(500)); cx.run_until_parked(); frame(cx, h);
    click_abs(cx, h, at, MouseButton::Left, CMD);
}
fn web_tabs(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> { cx.read(|cx| ws.read(cx).web.tabs.iter().map(|t| t.url.clone()).collect()) }
fn set(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, f: impl FnOnce(&mut Workspace)) { cx.update(|cx| ws.update(cx, |w, cx| { f(w); cx.notify(); })); frame(cx, h); }

#[gpui_kit::test]
fn a_path_that_fits_several_files_lists_them_and_an_unknown_one_says_so(cx: &mut TestAppContext) {
    let (h, ws, root) = chat_with(cx, "op-many", "`x/mod.rs:2` is it", &["a/x/mod.rs", "b/x/mod.rs"]);
    click_reply(cx, h);
    assert!(drawn(cx, h, "lm-menu"), "the list; toast {:?}", toast(cx, &ws));
    click(cx, h, "lm-pick-1");
    assert_eq!(active(cx, &ws), format!("{root}/b/x/mod.rs")); assert!(!drawn(cx, h, "lm-menu"));
    let line = cx.read(|cx| ws.read(cx).editors.docs[&format!("{root}/b/x/mod.rs")].state.read(cx).cursor_position().line); assert_eq!(line, 1, "at line 2");
}
// (one window a test: the texts of the chat are kept by session and message, and these windows share both)
#[gpui_kit::test]
fn a_path_that_is_nowhere_says_so(cx: &mut TestAppContext) {
    let (h, ws, _) = chat(cx, "op-none", "`x/nothing.rs:2` is it"); click_reply(cx, h);
    assert_eq!(toast(cx, &ws), "x/nothing.rs was not found");
}
#[gpui_kit::test]
fn esc_closes_a_links_menu(cx: &mut TestAppContext) {
    let (h2, ws2, _) = chat(cx, "op-esc", "[site](https://a.b/c)"); let b = probe_of("s:0:md");
    click_abs(cx, h2, point(b.origin.x + px(6.), b.origin.y + px(9.)), MouseButton::Right, Default::default()); assert!(drawn(cx, h2, "lm-menu"));
    press(cx, h2, "escape"); assert!(!drawn(cx, h2, "lm-menu") && cx.read(|cx| ws2.read(cx).opener.pop.is_none()));
}
#[gpui_kit::test]
fn a_folder_of_the_project_shows_in_the_tree(cx: &mut TestAppContext) {
    let (h, ws, root) = chat(cx, "op-dir", "`repo/src/` is it"); set(cx, h, &ws, |w| w.saved.show_tree = false);
    click_reply(cx, h); frame(cx, h);
    assert!(cx.read(|cx| { let w = ws.read(cx); w.saved.show_tree && w.files.sel == [format!("{root}/repo/src")] }), "selected in the tree"); assert_eq!(active(cx, &ws), "");
}
#[gpui_kit::test]
fn a_folder_outside_the_project_offers_a_terminal(cx: &mut TestAppContext) {
    let out = own_folder(&mut state(json!([]), json!({})), "op-dir-out");
    let (h, ws, _) = chat(cx, "op-dir2", &format!("`{out}/` is it")); click_reply(cx, h);
    assert!(drawn(cx, h, "lm-term") && drawn(cx, h, "lm-reveal") && !drawn(cx, h, "lm-tree"));
    click(cx, h, "lm-term"); assert_eq!(cx.read(|cx| ws.read(cx).terms.last().map(|t| t.cwd.clone())), Some(out));
}
#[gpui_kit::test]
fn web_links_open_where_the_setting_says_and_the_menu_has_the_other(cx: &mut TestAppContext) {
    let (h, ws, _) = chat(cx, "op-web", "[site](https://a.b/c)");
    click_reply(cx, h); assert_eq!(cx.opened_url().as_deref(), Some("https://a.b/c"), "the browser by default"); assert!(web_tabs(cx, &ws).is_empty());
    let b = probe_of("s:0:md"); let at = point(b.origin.x + px(6.), b.origin.y + px(9.));
    click_abs(cx, h, at, MouseButton::Right, Default::default()); click(cx, h, "lm-tern"); assert_eq!(web_tabs(cx, &ws), ["https://a.b/c"]);
    // Settings → General: Tern
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.center = crate::ui::shell::Center::Editor; w.web.tabs.clear(); w.open_overlay("settings", window, cx); })).unwrap();
    frame(cx, h); click(cx, h, "seg-openlinks-Tern"); press(cx, h, "escape");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.open_links.clone()), "tern");
    click_reply(cx, h); assert_eq!(web_tabs(cx, &ws), ["https://a.b/c"]);
}
#[gpui_kit::test]
fn links_in_a_file_open_with_a_cmd_click_and_from_its_menu(cx: &mut TestAppContext) {
    let (h, ws, root) = editor(cx, "op-file", "docs/notes.txt", "see https://a.b/x?y=1, then\nother/b.txt:2 and nothing.rs here\n", &[("docs/other/b.txt", "1\n2\n3\n")]);
    let f = format!("{root}/docs/notes.txt");
    let at = text_at(cx, &ws, &f, "a.b/x"); cmd_click(cx, h, at); assert_eq!(cx.opened_url().as_deref(), Some("https://a.b/x?y=1"));
    // its right-click menu: the link's own items
    let menu = |cx: &mut TestAppContext, what: &str| { let at = text_at(cx, &ws, &f, what); click_abs(cx, h, at, MouseButton::Right, Default::default()); cx.read(|cx| crate::ui::opener::editor_links(&ws.read(cx).editors.docs[&f].state, &f, cx)) };
    assert_eq!(menu(cx, "a.b/x").iter().map(|x| x.0).collect::<Vec<_>>(), ["Open in Tern", "Open in Browser"]); assert!(menu(cx, "then").is_empty());
    let m = menu(cx, "other/b"); assert_eq!(m[0].0, "Open Link");
    let a = m[0].1.clone(); cx.update_window(h, |_, window, cx| window.dispatch_action(Box::new(a), cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    assert_eq!(active(cx, &ws), format!("{root}/docs/other/b.txt"), "next to the file it is written in; {:?}", toast(cx, &ws));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f, window, cx))).unwrap(); frame(cx, h); frame(cx, h);
    let at = text_at(cx, &ws, &f, "other/b"); cmd_click(cx, h, at); assert_eq!(active(cx, &ws), format!("{root}/docs/other/b.txt"));
}
#[gpui_kit::test]
fn cmd_click_on_code_still_goes_to_the_declaration(cx: &mut TestAppContext) {
    let (h, ws, root) = editor(cx, "op-decl", "main.py", "from lib.util import helper\n\nhelper()\nopen('data/x.json')\n", &[("lib/util.py", "x = 1\ndef helper():\n    return 1\n"), ("data/x.json", "{}\n")]);
    let f = format!("{root}/main.py");
    let at = text_at(cx, &ws, &f, "helper()"); cmd_click(cx, h, at); wait_for(cx, h, "its declaration", |cx| active(cx, &ws).ends_with("lib/util.py"));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f, window, cx))).unwrap(); frame(cx, h); frame(cx, h);
    let at = text_at(cx, &ws, &f, "data/x"); cmd_click(cx, h, at); assert_eq!(active(cx, &ws), format!("{root}/data/x.json"));
}
/// A session in its own worktree, and a terminal there, open that copy; what only the main folder has still opens.
#[gpui_kit::test]
fn a_worktree_sessions_paths_open_its_own_copy(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind": "text", "text": "`src/a.rs:2` is it"}]), json!({})); let root = own_folder(&mut st, "op-wt"); let wt = format!("{}-wt", root.trim_end_matches('/'));
    for d in [&root, &wt] { std::fs::create_dir_all(format!("{d}/src/deep")).unwrap(); for f in ["src/a.rs", "src/deep/b.rs"] { std::fs::write(format!("{d}/{f}"), "1\n2\n3\n").unwrap(); } }
    std::fs::write(format!("{root}/src/main-only.rs"), "1\n").unwrap();
    st["projects"][0]["sessions"][0]["wt"] = json!({"path": wt, "branch": "w", "base": "main", "baseSha": ""});
    let (h, ws) = open(cx, st); frame(cx, h);
    click_reply(cx, h); wait_for(cx, h, "its own copy", |cx| active(cx, &ws) == format!("{wt}/src/a.rs"));
    let go = |cx: &mut TestAppContext, t: &str, s: crate::ui::opener::Source| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_target(t, s, point(px(300.), px(300.)), window, cx))).unwrap(); };
    let sess = || crate::ui::opener::Source::Chat("s".into());
    go(cx, "deep/b.rs", sess()); wait_for(cx, h, "found by its end, in its own copy", |cx| active(cx, &ws) == format!("{wt}/src/deep/b.rs"));
    go(cx, "src/main-only.rs", sess()); wait_for(cx, h, "the project's, as its copy has none", |cx| active(cx, &ws) == format!("{root}/src/main-only.rs"));
    terminal(cx, h, &ws, &format!("{wt}/src/deep"), "src/a.rs:3\r\n");
    go(cx, "src/a.rs:3", crate::ui::opener::Source::Term("t1".into())); wait_for(cx, h, "a terminal's own copy", |cx| active(cx, &ws) == format!("{wt}/src/a.rs"));
    go(cx, "src/deep/b.rs", crate::ui::opener::Source::File(format!("{wt}/src/a.rs"))); wait_for(cx, h, "a file's own copy", |cx| active(cx, &ws) == format!("{wt}/src/deep/b.rs"));
    for d in [root, wt] { let _ = std::fs::remove_dir_all(d); }
}
/// The pointer rests at a point.
fn rest(cx: &mut TestAppContext, h: AnyWindowHandle, at: Point<Pixels>, modifiers: Modifiers) {
    cx.update_window(h, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx)).unwrap();
    for _ in 0..3 { cx.executor().advance_clock(std::time::Duration::from_millis(600)); cx.run_until_parked(); frame(cx, h); }
}
#[gpui_kit::test]
fn the_pointer_over_a_link_says_the_files_full_path(cx: &mut TestAppContext) {
    // an editor, with ⌘; gone on other words and when ⌘ is let go
    let (h, ws, root) = editor(cx, "op-tip", "docs/notes.txt", "see other/b.txt:2 and more\n", &[("docs/other/b.txt", "1\n2\n")]);
    let f = format!("{root}/docs/notes.txt"); let tip = format!("tip:{root}/docs/other/b.txt");
    let (on, off) = (text_at(cx, &ws, &f, "other/b"), text_at(cx, &ws, &f, "more"));
    rest(cx, h, on, CMD); assert!(drawn(cx, h, &tip)); rest(cx, h, off, CMD); assert!(!drawn(cx, h, &tip));
    rest(cx, h, on, CMD); assert!(drawn(cx, h, &tip), "again");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.term_link_keys(false, window, cx))).unwrap(); assert!(!drawn(cx, h, &tip));
    // a terminal, with ⌘
    terminal(cx, h, &ws, &format!("{root}/docs"), "at other/b.txt:2 oops\r\n"); let at = cell(cx, h, &ws, 0, 6);
    rest(cx, h, at, CMD); assert!(drawn(cx, h, &tip)); rest(cx, h, at, Default::default()); assert!(!drawn(cx, h, &tip));
    // it covers nothing (an open web page stays), and goes with the pointer or when the window goes to the back
    rest(cx, h, at, CMD); assert!(drawn(cx, h, &tip) && !cx.read(|cx| ws.read(cx).layers_cover)); let out = point(px(700.), px(5.));
    rest(cx, h, out, CMD); assert!(!drawn(cx, h, &tip) && cx.read(|cx| ws.read(cx).opener.term.is_none()), "left the terminal");
    let on = text_at(cx, &ws, &f, "other/b"); rest(cx, h, on, CMD); assert!(drawn(cx, h, &tip)); rest(cx, h, out, CMD); assert!(!drawn(cx, h, &tip), "left the editor");
    rest(cx, h, at, CMD); assert!(drawn(cx, h, &tip)); cx.update(|cx| ws.update(cx, |w, cx| w.win_activation(crate::ui::wins::MAIN, false, cx))); assert!(!drawn(cx, h, &tip), "the window in the back");
}
#[gpui_kit::test]
fn the_pointer_over_a_tools_file_says_its_full_path(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind": "tool", "id": "t1", "name": "Read", "summary": "src/deep.rs", "state": "done", "input": {"file_path": "src/deep.rs"}}]), json!({})); let root = own_folder(&mut st, "op-tool");
    std::fs::create_dir_all(format!("{root}/src")).unwrap(); std::fs::write(format!("{root}/src/deep.rs"), "1\n").unwrap();
    let (h, _) = open(cx, st); frame(cx, h); frame(cx, h);
    let b = probe_of("tf:src/deep.rs"); rest(cx, h, b.center(), Default::default()); assert!(drawn(cx, h, &format!("tip:{root}/src/deep.rs")));
}
#[gpui_kit::test]
fn a_finger_held_on_a_terminals_link_opens_its_menu(cx: &mut TestAppContext) {
    let (h, ws, root) = chat(cx, "op-hold", "hi");
    terminal(cx, h, &ws, &format!("{root}/repo"), "  --> src/deep.rs:2:1 oops\r\n");
    let (at, far) = (cell(cx, h, &ws, 0, 9), cell(cx, h, &ws, 0, 16));
    let ev = |cx: &mut TestAppContext, e: PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); };
    let press = |cx: &mut TestAppContext, p| ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: p, modifiers: Default::default(), click_count: 1, first_mouse: false }));
    let later = |cx: &mut TestAppContext| { cx.executor().advance_clock(std::time::Duration::from_secs(2)); cx.run_until_parked(); frame(cx, h); };
    // a mouse pressed, held, then dragged: it selects, whatever is under it
    press(cx, at); later(cx); assert!(!drawn(cx, h, "lm-menu"));
    ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: far, pressed_button: Some(MouseButton::Left), modifiers: Default::default() }));
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: far, modifiers: Default::default(), click_count: 1 })); later(cx);
    assert_eq!(cx.read(|cx| ws.read(cx).terms[0].surf.sel), Some(((0, 9), (0, 16)))); assert!(!drawn(cx, h, "lm-menu"));
    // a finger: a tap has no menu, held it has, and it stays when lifted
    let touch = |cx: &mut TestAppContext, n: u64, phase| ev(cx, PlatformInput::Touch(gpui_kit::TouchEvent { id: gpui_kit::TouchId(n), phase, position: at, ..Default::default() }));
    touch(cx, 1, gpui_kit::TouchPhase::Started); touch(cx, 1, gpui_kit::TouchPhase::Ended); later(cx); assert!(!drawn(cx, h, "lm-menu"));
    touch(cx, 2, gpui_kit::TouchPhase::Started); later(cx); wait_for(cx, h, "its menu", |cx| cx.read(|cx| ws.read(cx).opener.pop.is_some())); touch(cx, 2, gpui_kit::TouchPhase::Ended); assert!(drawn(cx, h, "lm-menu"), "it stays");
    click(cx, h, "lm-open"); assert_eq!(active(cx, &ws), format!("{root}/repo/src/deep.rs"));
}
/// A project opened through a link: a real path (from a program, a language server, Finder) is its own file, one tab.
#[gpui_kit::test]
fn a_real_path_in_a_linked_project_is_its_own_file(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); let real = own_folder(&mut st, "op-link"); std::fs::write(format!("{real}/a.rs"), "1\n2\n").unwrap();
    let real = std::fs::canonicalize(&real).unwrap().to_string_lossy().to_string(); let link = format!("{real}-link"); let _ = std::fs::remove_file(&link); std::os::unix::fs::symlink(&real, &link).unwrap();
    st["projects"][0]["root"] = json!(link); let (h, ws) = open(cx, st); frame(cx, h); let (r, l) = (format!("{real}/a.rs"), format!("{link}/a.rs"));
    let run = |cx: &mut TestAppContext, f: &dyn Fn(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>)| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| f(w, window, cx))).unwrap(); frame(cx, h); };
    run(cx, &|w, window, cx| w.open_target(&r, crate::ui::opener::Source::Chat("s".into()), point(px(300.), px(300.)), window, cx)); wait_for(cx, h, "the project's file", |cx| active(cx, &ws) == l);
    run(cx, &|w, window, cx| w.jump_to(&r, crate::ui::lspui::Jump::At(2, 0), window, cx)); run(cx, &|w, window, cx| w.open_hit(&r, 2, 1, 1, None, window, cx)); run(cx, &|w, window, cx| w.open_path(&r, window, cx));
    assert_eq!(cx.read(|cx| { let w = ws.read(cx); (w.saved.projects.len(), w.project().unwrap().tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>()) }), (1, vec![l]));
    let _ = std::fs::remove_file(link); let _ = std::fs::remove_dir_all(real);
}
/// A terminal of the project showing this output.
fn terminal(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, cwd: &str, out: &str) {
    cx.update(|cx| ws.update(cx, |w, cx| {
        let surf = crate::ui::termsurface::TermSurface::new(cx); let proj = w.saved.active_id.clone().unwrap();
        w.terms.push(crate::ui::terminal::TermTab { id: "t1".into(), proj, title: "Task".into(), cmd: Some("true".into()), cwd: cwd.into(), surf, pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None });
        w.active_term = Some("t1".into()); w.show_term = true; cx.notify(); }));
    frame(cx, h); frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { w.terms[0].surf.screen().process(out.as_bytes()); cx.notify(); })); frame(cx, h);
}
fn cell(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, row: u16, col: u16) -> Point<Pixels> {
    let b = cx.read(|cx| ws.read(cx).terms[0].surf.bounds.get()).expect("drawn"); let lh = crate::ui::termsurface::LINE_H() * crate::ui::kit::zoom();
    // (the width of a cell is found by asking: the first x whose cell is `col`)
    cx.update_window(h, |_, window, cx| { let s = &ws.read(cx).terms[0].surf; let mut x = 0.; loop { let p = point(b.origin.x + gpui_kit::px(x), b.origin.y + gpui_kit::px(lh * (row as f32 + 0.5))); if crate::ui::termsurface::cell_at(s, p, window).unwrap().1 >= col { return p + point(gpui_kit::px(1.), gpui_kit::px(0.)) } x += 0.5; } }).unwrap()
}
#[gpui_kit::test]
fn links_in_a_terminal_open_with_a_cmd_click(cx: &mut TestAppContext) {
    let (h, ws, root) = chat(cx, "op-term", "hi");
    terminal(cx, h, &ws, &format!("{root}/repo"), "  --> src/deep.rs:2:1 oops\r\n");
    // ⌘ over it: underlined; without ⌘ it is only text, and a plain click selects
    let at = cell(cx, h, &ws, 0, 9);
    let hover = |cx: &mut TestAppContext, m: Modifiers| { cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: m }), cx); }).unwrap(); frame(cx, h); cx.read(|cx| ws.read(cx).opener.term.clone()) };
    assert_eq!(hover(cx, CMD).map(|l| (l.target, l.at)), Some(("src/deep.rs:2:1".into(), ((0, 6), (0, 20))))); assert_eq!(hover(cx, Default::default()), None);
    click_abs(cx, h, at, MouseButton::Left, Default::default()); assert_eq!(active(cx, &ws), "");
    click_abs(cx, h, at, MouseButton::Left, CMD);
    assert_eq!(active(cx, &ws), format!("{root}/repo/src/deep.rs"), "from the terminal's folder; {:?}", toast(cx, &ws));
    // an address that goes on in the next row is one address
    frame(cx, h); let cols = cx.read(|cx| ws.read(cx).terms[0].surf.size.1) as usize; let long = format!("https://a.b/{}", "x".repeat(cols + 10));
    cx.update(|cx| ws.update(cx, |w, cx| { w.terms[0].surf.screen().process(format!("\x1b[2J\x1b[Hsee {long} ok").as_bytes()); cx.notify(); })); frame(cx, h);
    let at = cell(cx, h, &ws, 1, 3); click_abs(cx, h, at, MouseButton::Left, CMD); assert_eq!(cx.opened_url(), Some(long));
    click_abs(cx, h, at, MouseButton::Right, Default::default()); assert!(drawn(cx, h, "lm-tern") && drawn(cx, h, "lm-browser") && drawn(cx, h, "lm-copy"));
}
#[gpui_kit::test]
fn a_markdown_file_shows_as_code_split_or_preview(cx: &mut TestAppContext) {
    let (h, ws, root) = editor(cx, "op-md", "docs/r.md", "[the other](b.md)\n\nText\n", &[("docs/b.md", "# B\n\nline 3\n")]);
    let f = format!("{root}/docs/r.md");
    assert!(drawn(cx, h, "code-editor") && !drawn(cx, h, "md-view"), "Code by default");
    click(cx, h, "md-split"); assert!(drawn(cx, h, "code-editor") && drawn(cx, h, "md-view"));
    click(cx, h, "md-preview"); assert!(!drawn(cx, h, "code-editor"), "the preview alone");
    // the keyboard still works there: Go to File
    assert!(cx.update_window(h, |_, window, cx| window.focused(cx).is_some()).unwrap());
    // its links open next to it, in the view last chosen
    let b = probe_of("md-view"); click_abs(cx, h, point(b.origin.x + px(30.), b.origin.y + px(24.)), MouseButton::Left, Default::default());
    assert_eq!(active(cx, &ws), format!("{root}/docs/b.md"), "{:?}", toast(cx, &ws)); assert!(!drawn(cx, h, "code-editor"), "remembered");
    // a line of it asked for: its text shows there, and the choice stays for the next file
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.jump_to(&format!("{root}/docs/b.md"), crate::ui::lspui::Jump::At(3, 0), window, cx))).unwrap(); frame(cx, h);
    assert!(drawn(cx, h, "code-editor")); assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.md_view.clone()), "preview");
    // a search hit too; a rename keeps the view
    click(cx, h, "md-preview"); assert!(!drawn(cx, h, "code-editor"));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_hit(&format!("{root}/docs/b.md"), 3, 1, 4, None, window, cx))).unwrap(); assert!(drawn(cx, h, "code-editor"), "the hit's text shows");
    // a key that changes text never does it unseen
    click(cx, h, "md-preview"); let text = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.docs[&format!("{root}/docs/b.md")].state.read(cx).value().to_string()); let was = text(cx);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("EditorDeleteLine", window, cx))).unwrap(); assert_eq!(text(cx), was); assert!(drawn(cx, h, "code-editor"));
    // typed text shows in the split's preview; redraws read nothing again
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f, window, cx))).unwrap(); frame(cx, h); click(cx, h, "md-split");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&f].state.clone(); s.update(cx, |s, cx| { s.set_selected_range(0..0, cx); s.replace("# New\n\n", window, cx); }); }).unwrap(); frame(cx, h); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).md_drawn_text(&f, cx)).starts_with("New"), "{:?}", cx.read(|cx| ws.read(cx).md_drawn_text(&f, cx)));
}
#[gpui_kit::test]
fn an_html_file_opens_in_tern_and_in_the_browser(cx: &mut TestAppContext) {
    let (h, ws, root) = editor(cx, "op-html", "site/a.html", "<link href=\"../css/a.css\"><p>hi", &[("css/a.css", "p{}")]);
    click(cx, h, "pg-tern"); let t = web_tabs(cx, &ws); assert!(t.len() == 1 && t[0].starts_with("http://localhost:") && t[0].ends_with("/site/a.html"), "{t:?}");
    assert!(cx.read(|cx| ws.read(cx).web.tabs[0].on_save), "reloaded when a file is saved");
    set(cx, h, &ws, |w| w.center = crate::ui::shell::Center::Editor); click(cx, h, "pg-browser"); assert_eq!(cx.opened_url(), Some(t[0].clone()));
    // from the tree and the tab too, with Open with Default App (every file)
    set(cx, h, &ws, |w| w.files.menu = Some((vec![format!("{root}/site/a.html")], point(px(200.), px(200.))))); assert!(drawn(cx, h, "fm-page-tern") && drawn(cx, h, "fm-page-browser")); click(cx, h, "fm-app");
    wait_for(cx, h, "the default app", |_| crate::ui::viewer::RAN.lock().unwrap().iter().any(|r| *r == format!("open {root}/site/a.html")));
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.contains("a.html") && n.contains("tab")).map(|(_, b)| *b)).unwrap_or_else(|| panic!("{:?}", crate::ui::kit::PROBES.with(|p| p.borrow().keys().cloned().collect::<Vec<_>>())));
    click_abs(cx, h, b.center(), MouseButton::Right, Default::default()); assert!(drawn(cx, h, "tm-page-tern") && drawn(cx, h, "tm-page-browser") && drawn(cx, h, "tm-app") && drawn(cx, h, "tm-close"));
    cx.update(|cx| ws.update(cx, |w, cx| { w.close_menus(cx); }));
    set(cx, h, &ws, |w| { w.files.menu = Some((vec![format!("{root}/css/a.css")], point(px(200.), px(200.)))); }); assert!(drawn(cx, h, "fm-app") && !drawn(cx, h, "fm-page-tern"));
}
/// A web server on this computer's own address with one page, answering a few requests.
fn one_page(text: &'static str) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let a = format!("http://localhost:{}", l.local_addr().unwrap().port());
    std::thread::spawn(move || for c in l.incoming().take(5).flatten() { use std::io::{Read, Write}; let mut c = c; let mut b = [0u8; 4096]; let _ = c.read(&mut b); let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()); });
    a
}
/// A page asked for as the web panel's proxy gets it, through machine `id`.
fn through(id: &str, url: &str) -> String {
    use std::io::{Read, Write};
    let port = crate::core::remote::socks::port_for(id, true).unwrap(); let host = url.split("://").nth(1).unwrap().split('/').next().unwrap();
    assert!(host.starts_with(crate::core::remote::socks::LOCAL_ALIAS), "{url}");
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap(); s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    write!(s, "GET {url} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap(); let mut b = String::new(); s.read_to_string(&mut b).unwrap(); b
}
/// Where this device may only watch, its menus leave out what that machine refuses: a file or a page brought here.
#[gpui_kit::test]
fn a_viewer_is_offered_no_download_and_no_page(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("op-viewer", "/usr/bin/false"); let dir = home.dir.to_string_lossy().to_string();
    std::fs::create_dir_all(home.dir.join("proj")).unwrap(); std::fs::write(home.dir.join("proj/a.html"), "<p>hi").unwrap();
    let me = crate::core::remote::my_id();
    home.host.update(|c| { c.server = true; c.trusted = vec![crate::core::remote::auth::Trusted { id: me, name: "Lead".into(), added_ms: 1, last_ms: 1, role: "viewer".into(), ..Default::default() }]; });
    let far = |p: &str| crate::core::remote::join(&home.id, &format!("{dir}/{p}"));
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(far("proj"));
    let (h, ws) = open(cx, st); frame(cx, h); wait_for(cx, h, "let in to watch", |_| crate::core::remote::only_watches(&far("proj")));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_target("a.html", crate::ui::opener::Source::Chat("s".into()), point(px(300.), px(300.)), window, cx))).unwrap();
    wait_for(cx, h, "it reads the file", |cx| active(cx, &ws) == far("proj/a.html")); assert!(!drawn(cx, h, "pg-tern") && !drawn(cx, h, "pg-browser"));
    set(cx, h, &ws, |w| w.files.menu = Some((vec![far("proj/a.html")], point(px(200.), px(200.)))));
    for k in ["fm-app", "fm-page-tern", "fm-page-browser", "fm-download"] { assert!(!drawn(cx, h, k), "{k}"); }
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
}
#[gpui_kit::test]
fn paths_and_pages_of_another_machine_open_from_there(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("op-remote", "/usr/bin/false"); let dir = home.dir.to_string_lossy().to_string();
    for (f, t) in [("proj/repo/src/deep.rs", "1\n2\n3\n"), ("proj/a.html", "<p>hi"), ("proj/css/a.css", "p{color:red}"), ("proj/a/mod.rs", "1\n"), ("proj/b/mod.rs", "1\n"), ("more/extra.md", "x\n"), ("outside.txt", "out\n")] { let p = home.dir.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
    let far = |p: &str| crate::core::remote::join(&home.id, &format!("{dir}/{p}"));
    let mut st = state(json!([{"kind": "text", "text": "`src/deep.rs:2` is it"}]), json!({})); st["projects"][0]["root"] = json!(far("proj"));
    let (h, ws) = open(cx, st); frame(cx, h);
    let go = |cx: &mut TestAppContext, t: &str| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_target(t, crate::ui::opener::Source::Chat("s".into()), point(px(300.), px(300.)), window, cx))).unwrap(); };
    click_reply(cx, h); wait_for(cx, h, "the file whose path ends so", |cx| active(cx, &ws) == far("proj/repo/src/deep.rs"));
    // an absolute path is that file there, also outside the project
    go(cx, &format!("{dir}/outside.txt")); wait_for(cx, h, "the file outside the project", |cx| active(cx, &ws) == far("outside.txt"));
    go(cx, "nope.rs"); wait_for(cx, h, "said so", |cx| toast(cx, &ws) == "nope.rs was not found");
    // its localhost is that machine's: always in Tern
    let dev = one_page("from its dev server"); go(cx, &format!("{dev}/")); assert_eq!(web_tabs(cx, &ws), [format!("{dev}/")]); assert_eq!(cx.opened_url(), None);
    // (as the panel asks for it: through that machine; the name in it means nothing anywhere else)
    let load = |url: &str| through(&home.id, &crate::ui::webpanel::load_url(url, true, true));
    assert!(load(&format!("{dev}/")).ends_with("from its dev server"));
    // "Open in Browser" of such a link: in Tern, and it says why
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.link_menu(&format!("{dev}/"), crate::ui::opener::Source::Chat("s".into()), point(px(300.), px(300.)), window, cx))).unwrap();
    click(cx, h, "lm-browser"); let t = toast(cx, &ws); assert!(t.starts_with("The page is on ") && t.ends_with(": opened in Tern"), "{t}"); assert_eq!(cx.opened_url(), None);
    set(cx, h, &ws, |w| { w.toast = None; w.web.tabs.truncate(1); });
    cx.update(|cx| ws.update(cx, |w, cx| w.open_page(&far("proj/a.html"), false, cx))); wait_for(cx, h, "the page, in Tern", |cx| web_tabs(cx, &ws).len() == 2);
    let (via, t) = cx.read(|cx| { let w = ws.read(cx); (w.web_route(&w.web.tabs[1]).as_deref() == Some(home.id.as_str()), w.toast.clone().map(|t| t.to_string()).unwrap_or_default()) }); assert!(via && t.starts_with("The page is on "), "{t}");
    // the page and its style really come through the link
    let page = web_tabs(cx, &ws)[1].clone(); let got = load(&page); assert!(got.starts_with("HTTP/1.1 200") && got.ends_with("<p>hi"), "{got}");
    assert!(load(&page.replace("a.html", "css/a.css")).ends_with("p{color:red}"));
    // the file menu of another machine: the browser's says the same, and the default app goes through a download
    set(cx, h, &ws, |w| w.files.menu = Some((vec![far("proj/a.html")], point(px(200.), px(200.))))); assert!(drawn(cx, h, "fm-page-tern") && drawn(cx, h, "fm-app"));
    set(cx, h, &ws, |w| w.toast = None); click(cx, h, "fm-page-browser"); wait_for(cx, h, "said why it is in Tern", |cx| toast(cx, &ws).ends_with(": opened in Tern")); assert_eq!(cx.opened_url(), None);
    // several files fit: a list; a folder: in the tree; outside: its menu, without Finder; the session's own folders
    set(cx, h, &ws, |w| { w.center = crate::ui::shell::Center::Editor; w.saved.projects[0].sessions[0].add_dirs = vec![format!("{dir}/more")]; });
    go(cx, "mod.rs"); wait_for(cx, h, "the list", |cx| cx.read(|cx| matches!(ws.read(cx).opener.pop, Some((crate::ui::opener::Pop::Many(_), _))))); click(cx, h, "lm-pick-1"); wait_for(cx, h, "the one picked", |cx| active(cx, &ws) == far("proj/b/mod.rs"));
    go(cx, "repo/src"); wait_for(cx, h, "the folder in the tree", |cx| cx.read(|cx| ws.read(cx).files.sel.clone()) == [far("proj/repo/src")]);
    go(cx, &format!("{dir}/more")); wait_for(cx, h, "the folder's menu", |cx| cx.read(|cx| matches!(ws.read(cx).opener.pop, Some((crate::ui::opener::Pop::Dir(_), _))))); assert!(drawn(cx, h, "lm-term") && !drawn(cx, h, "lm-reveal"));
    go(cx, "extra.md"); wait_for(cx, h, "a file of the session's added folder", |cx| active(cx, &ws) == far("more/extra.md"));
    // a Markdown file's picture comes from there too
    let png = { use base64::Engine; base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==").unwrap() };
    std::fs::write(home.dir.join("proj/p.png"), png).unwrap(); std::fs::write(home.dir.join("proj/r.md"), "![pic](p.png)\n").unwrap();
    set(cx, h, &ws, |w| { w.files.menu = None; w.center = crate::ui::shell::Center::Editor; w.saved.settings.md_view = "preview".into(); }); go(cx, "r.md");
    wait_for(cx, h, "the picture of the other machine", |_| crate::ui::mdview::has_picture(&far("proj/p.png")));
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&far("proj/r.md"), cx))); assert!(!crate::ui::mdview::has_picture(&far("proj/p.png")), "let go with its tab");
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
}
/// Front matter at the top of a file is its own list in the preview, never a heading; a table's header is readable.
#[gpui_kit::test]
fn a_previews_front_matter_and_tables_read_well(cx: &mut TestAppContext) {
    let (h, ws, root) = editor(cx, "op-front", "docs/r.md", "---\ntitle: a *b* c\nowner: Sam\n---\n\nText\n", &[]);
    click(cx, h, "md-preview"); frame(cx, h);
    // read as YAML, a value is plain text (as Markdown its stars would be gone)
    let shown = cx.read(|cx| ws.read(cx).md_drawn_text(&format!("{root}/docs/r.md"), cx));
    assert!(shown.contains("a *b* c") && shown.contains("Text"), "{shown:?}");
    cx.read(|cx| { let c = &gpui_component::Theme::global(cx).colors; let t = ws.read(cx).theme(); assert_eq!((c.table_head_foreground, c.table), (t.mu, t.island));
        // texts draw with their own copy of the colours: it has Tern's too (links stay blue, headers readable)
        let b = gpui_base::Theme::global(cx).tokens.colors; assert_eq!((b.foreground, b.muted_foreground, b.border), (t.tx, t.mu, t.bd)); });
}
/// (0.18.1) A page goes the way its project's network says now: open pages follow a change at once, another project's
/// pages are never touched, and a page put on this device by hand stays there. A machine that is off is said in the
/// page's place, never a blank page and never another network.
#[gpui_kit::test]
fn a_page_goes_its_projects_way_and_an_offline_machine_is_said(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("web-way", "/usr/bin/false"); let id = home.id.clone();
    let mut st = state(json!([]), json!({})); let root = own_folder(&mut st, "web-way");
    let mut two = st["projects"][0].clone(); two["id"] = json!("p-two"); two["name"] = json!("Two"); two["root"] = json!(format!("{root}/two")); two["sessions"] = json!([]); two["activeSession"] = json!(null);
    std::fs::create_dir_all(format!("{root}/two")).unwrap(); st["projects"].as_array_mut().unwrap().push(two);
    let (h, ws) = open(cx, st); frame(cx, h);
    let net = |m: &str| Some(crate::core::netvia::NetVia { machine: m.into(), name: "Home Mac".into(), claude: false, web: true, ..Default::default() });
    let one = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let made = |cx: &mut TestAppContext, t: &str| cx.read(|cx| ws.read(cx).web.made.get(t).cloned());
    set(cx, h, &ws, |w| { w.show_claude = false; w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: id.clone(), name: "Home Mac".into(), ..Default::default() }); });
    let a = cx.update(|cx| ws.update(cx, |w, cx| w.web_open("https://a.example/", cx))); frame(cx, h);
    assert_eq!(made(cx, &a), Some(None), "this device"); assert!(!drawn(cx, h, "web-via"), "no machine: nothing to choose");
    // the project's network changes: the open page goes through the machine, at once
    set(cx, h, &ws, |w| { w.saved.projects[0].net = net(&id); w.net_sync(); });
    wait_for(cx, h, "made again through the machine", |cx| made(cx, &a) == Some(Some(id.clone()))); assert!(drawn(cx, h, "web-via") && !drawn(cx, h, "web-nopage"));
    let label = |cx: &mut TestAppContext| cx.read(|cx| { let w = ws.read(cx); w.net_label(&w.saved.projects[0]) }); assert_eq!(label(cx), Some(("via Home Mac".into(), false)), "the project's tab names the machine");
    // another project's page stays on this device
    set(cx, h, &ws, |w| w.saved.active_id = Some("p-two".into()));
    let b = cx.update(|cx| ws.update(cx, |w, cx| w.web_open("https://a.example/", cx))); frame(cx, h);
    assert!(a != b && made(cx, &b) == Some(None), "{:?}", made(cx, &b)); assert_eq!(made(cx, &a), Some(Some(id.clone())));
    // by hand: this page on this device, also when the network changes; and back
    set(cx, h, &ws, |w| w.saved.active_id = Some(one.clone())); set(cx, h, &ws, |w| w.web.active = Some(a.clone()));
    click(cx, h, "web-via"); assert_eq!(made(cx, &a), Some(None)); set(cx, h, &ws, |w| w.net_sync()); assert_eq!(made(cx, &a), Some(None));
    click(cx, h, "web-via"); assert_eq!(made(cx, &a), Some(Some(id.clone())));
    // the machine goes: a loaded page stays, a new one says why it is not there
    cx.update(|cx| ws.update(cx, |w, cx| w.machine_disconnect(&id, cx))); wait_for(cx, h, "offline", |cx| cx.read(|cx| ws.read(cx).remote.off.contains(&id)));
    assert!(!drawn(cx, h, "web-nopage"), "what is loaded stays"); assert_eq!(label(cx), Some(("via Home Mac: offline".into(), true)));
    let c = cx.update(|cx| ws.update(cx, |w, cx| w.web_open("https://c.example/", cx)));
    assert!(drawn(cx, h, "web-nopage") && drawn(cx, h, "web-again") && drawn(cx, h, "web-here")); assert_eq!(made(cx, &c), None, "no page through anything else");
    let why = cx.read(|cx| ws.read(cx).web_no_page(&c)).unwrap(); assert_eq!(why.title, "Home Mac is offline. This page loads through it.");
    assert!(cx.read(|cx| ws.read(cx).web.shown.is_none()), "the native page is not over it");
    // this device's own address needs no machine: it loads with the machine away, and keeps the way for where it goes next
    let own = cx.update(|cx| ws.update(cx, |w, cx| w.web_open("http://localhost:3000/", cx))); assert!(!drawn(cx, h, "web-nopage")); assert_eq!(made(cx, &own), Some(Some(id.clone())));
    set(cx, h, &ws, |w| w.web_failed(&own, "https://c.example/x", "")); assert_eq!(cx.read(|cx| ws.read(cx).web_no_page(&own)).unwrap().title, "Home Mac is offline. This page loads through it.", "and where it goes next is not another network's");
    let named = cx.update(|cx| ws.update(cx, |w, cx| w.web_open("http://localhost.tern:3000/", cx))); assert!(drawn(cx, h, "web-nopage"), "the machine's own localhost needs it"); assert_eq!(made(cx, &named), None);
    // a file saved and Claude's reload bring back no machine the person disconnected; a refusal is said in its own words
    let away = |cx: &mut TestAppContext| cx.read(|cx| { let w = ws.read(cx); w.remote.off.contains(&id) && crate::core::remote::is_disconnected(&id) });
    set(cx, h, &ws, |w| { for t in &mut w.web.tabs { t.on_save = true; } }); cx.update(|cx| ws.update(cx, |w, cx| w.web_on_save(cx))); frame(cx, h); assert!(away(cx));
    let (n, mut rx) = crate::core::db::mcp::test_request(); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.web_request(n, json!({"tool": "web_reload", "args": {"tab": c}}), window, cx))).unwrap(); frame(cx, h);
    assert!(rx.try_recv().unwrap().unwrap_err().contains("Home Mac is offline")); assert!(away(cx));
    set(cx, h, &ws, |w| { w.web.active = Some(c.clone()); w.remote.states.insert(id.clone(), crate::core::remote::client::LinkState::Denied("Wrong password.".into())); }); assert_eq!(cx.read(|cx| ws.read(cx).web_no_page(&c)).unwrap().title, "Home Mac: Wrong password.");
    // Load on This Device: this page only
    click(cx, h, "web-here"); assert_eq!((made(cx, &c), made(cx, &a)), (Some(None), Some(Some(id.clone())))); assert!(!drawn(cx, h, "web-nopage"));
    // a page that failed through it comes back with it, by itself (Try Again connects)
    set(cx, h, &ws, |w| { w.web.active = Some(a.clone()); w.web_failed(&a, "", "The network connection was lost."); }); assert!(drawn(cx, h, "web-nopage"));
    click(cx, h, "web-again"); wait_for(cx, h, "back", |cx| cx.read(|cx| { let w = ws.read(cx); w.remote.states.get(&id).is_some_and(|s| s.online()) && w.web_no_page(&a).is_none() }) && made(cx, &a) == Some(Some(id.clone())));
    // a page of this device that fails says so too, and there is no other network to offer
    set(cx, h, &ws, |w| { w.web.active = Some(c.clone()); w.web_failed(&c, "", "Could not connect to the server."); }); assert!(drawn(cx, h, "web-again")); assert_eq!(cx.read(|cx| ws.read(cx).web_no_page(&c)).unwrap().note, "Could not connect to the server.");
    // back to this device: every page loads directly
    set(cx, h, &ws, |w| { w.saved.projects[0].net = None; w.net_sync(); w.web.active = Some(a.clone()); }); assert_eq!(made(cx, &a), Some(None)); assert!(!drawn(cx, h, "web-via") && !drawn(cx, h, "web-nopage"));
    // the default for projects changes: "this device for now" was about the network before it
    set(cx, h, &ws, |w| { w.remote.net_for_now.insert(one.clone()); w.saved.settings.net_default = net(&id); }); cx.update(|cx| ws.update(cx, |w, cx| w.net_default_changed(cx))); frame(cx, h);
    assert_eq!((made(cx, &a), cx.read(|cx| ws.read(cx).remote.net_for_now.is_empty())), (Some(Some(id.clone())), true));
    // it ends too when the same network is chosen again in the project's own settings; closing them untouched changes nothing
    set(cx, h, &ws, |w| { w.remote.net_for_now.insert(one.clone()); w.net_sync(); }); let now = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).remote.net_for_now.contains(&one));
    for (picked, ends) in [(false, false), (true, true)] {
        cx.update(|cx| ws.update(cx, |w, cx| { let v = w.saved.projects[0].net.clone(); w.remote.net_dlg = Some(crate::ui::netui::NetDlg { pid: one.clone(), v, picked, ..Default::default() }); w.remote.acct_dlg = Some((one.clone(), w.saved.projects[0].claude_key.clone())); w.proj_save(cx); })); assert_eq!(!now(cx), ends);
    }
    // a page opened again from another one is only shown: what was chosen for it by hand stays, and nothing loads again
    set(cx, h, &ws, |w| { w.web.tabs.iter_mut().for_each(|t| t.loading = false); if let Some(t) = w.web.tabs.iter_mut().find(|t| t.id == c) { t.here = true; } });
    cx.update(|cx| ws.update(cx, |w, cx| w.on_web(&["newtab", &a], Ok(json!("https://c.example/")), cx))); cx.read(|cx| { let w = ws.read(cx); let t = w.web.tabs.iter().find(|t| t.id == c).unwrap(); assert!(t.here && !t.loading); assert!(w.web.tabs.iter().any(|t| t.id != c && t.url.starts_with("https://c.example") && !t.here), "the other way: a page of its own"); });
    crate::core::remote::drop_link(&id); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
}
/// (0.18.1) Claude's web tools mean the pages of the project they are asked from, also while the person looks at another
/// one, and say the real reason when there is none ("No page is open" was said with two pages listed).
#[gpui_kit::test]
fn claudes_web_tools_mean_their_own_projects_pages(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); let root = own_folder(&mut st, "web-tools");
    let mut two = st["projects"][0].clone(); two["id"] = json!("p-two"); two["name"] = json!("Two"); two["root"] = json!(format!("{root}-two")); two["sessions"] = json!([]); two["activeSession"] = json!(null);
    std::fs::create_dir_all(format!("{root}-two")).unwrap(); st["projects"].as_array_mut().unwrap().push(two);
    let (h, ws) = open(cx, st); frame(cx, h);
    let ask = |cx: &mut TestAppContext, tool: &str, mut args: serde_json::Value| {
        let (n, mut rx) = crate::core::db::mcp::test_request(); args["_cwd"] = json!(root);
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.web_request(n, json!({"tool": tool, "args": args}), window, cx))).unwrap(); frame(cx, h);
        rx.try_recv().unwrap_or_else(|_| Err("(waits)".into()))
    };
    assert_eq!(ask(cx, "web_console", json!({})), Err("No page is open: use web_open first".into()));
    // the person is in another project, with a page there
    set(cx, h, &ws, |w| w.saved.active_id = Some("p-two".into())); let other = cx.update(|cx| ws.update(cx, |w, cx| w.web_open("https://two.example/", cx))); frame(cx, h);
    let e = ask(cx, "web_read", json!({})).unwrap_err(); assert!(e.starts_with("No page of the project ") && e.contains("give the tab of the page open in other projects"), "{e}");
    assert!(ask(cx, "web_console", json!({"tab": "wt-none"})).unwrap_err().contains("wt-none"));
    // web_open opens it in its own project, and leaves the person where they are
    let r = ask(cx, "web_open", json!({"url": "https://one.example/"})).unwrap(); assert!(r.contains("looking at another project"), "{r}");
    let (tab, act, shown) = cx.read(|cx| { let w = ws.read(cx); (w.web.tabs.iter().find(|t| t.url == "https://one.example").or(w.web.tabs.iter().find(|t| t.url.starts_with("https://one"))).map(|t| (t.id.clone(), t.project.clone())).unwrap(), w.saved.active_id.clone(), w.web.active.clone()) });
    assert!(tab.1 != "p-two" && act.as_deref() == Some("p-two") && shown == Some(other.clone()));
    assert!(ask(cx, "web_console", json!({})).is_ok(), "its own project's page"); assert!(ask(cx, "web_console", json!({"tab": other})).is_ok(), "any page by its id");
    let l = ask(cx, "web_pages", json!({})).unwrap(); assert!(l.contains("https://two.example/ · project Two") && l.contains(&tab.0), "{l}");
    // a page that did not load: its reason, not "no page"
    set(cx, h, &ws, |w| w.web_failed(&tab.0, "", "Could not connect to the server."));
    assert_eq!(ask(cx, "web_read", json!({})), Err("This page did not load: Could not connect to the server.".into()));
}

/// (0.18.1) A page that wants to open another app is asked about, with Cancel as what Enter and Esc do, one question at a
/// time; an address that only leads to an app says so in the page's place.
#[gpui_kit::test]
fn a_page_asks_before_it_opens_another_app(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); let root = own_folder(&mut st, "web-app"); let (h, ws) = open(cx, st); frame(cx, h);
    let id = cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; w.web_open("https://a.example/", cx) })); frame(cx, h);
    let ask = |cx: &mut TestAppContext, url: &str, app: Option<&str>| cx.update(|cx| ws.update(cx, |w, cx| w.web_app_ask(url, "a.example", app, cx)));
    let asked = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).web.app.as_ref().map(|a| (a.url.clone(), a.site.clone(), a.app.clone())));
    for how in ["click", "enter", "escape"] {
        ask(cx, "slack://open", Some("Slack")); assert_eq!(asked(cx), Some(("slack://open".into(), "a.example".into(), "Slack".into())));
        assert!(drawn(cx, h, "web-app-ask") && drawn(cx, h, "web-app-open"));
        // another one meanwhile changes nothing under the person's finger
        ask(cx, "zoommtg://join", Some("Zoom")); assert_eq!(asked(cx).unwrap().2, "Slack");
        if how == "click" { click(cx, h, "web-app-cancel"); } else { press(cx, h, how); }
        assert_eq!(asked(cx), None, "{how}"); assert!(!drawn(cx, h, "web-app-ask"));
    }
    // never over another question
    set(cx, h, &ws, |w| w.web.cert = Some("b.example".into())); ask(cx, "slack://open", Some("Slack")); assert_eq!(asked(cx), None); set(cx, h, &ws, |w| w.web.cert = None);
    ask(cx, "nothing-has-this:x", None); assert_eq!((asked(cx), toast(cx, &ws)), (None, "No app opens nothing-has-this: links".into()));
    // the address of a new tab leads to an app
    set(cx, h, &ws, |w| w.web_led_away(&id, "zoommtg://join", Some("Zoom"), true)); assert!(drawn(cx, h, "web-nopage") && drawn(cx, h, "web-app") && !drawn(cx, h, "web-again"));
    assert_eq!(cx.read(|cx| ws.read(cx).web_no_page(&id)).unwrap().title, "This address opens in Zoom");
    set(cx, h, &ws, |w| w.web_led_away(&id, "smb://server/x", Some("Finder"), false)); assert!(drawn(cx, h, "web-nopage") && !drawn(cx, h, "web-app")); assert!(cx.read(|cx| ws.read(cx).web_no_page(&id)).unwrap().note.contains("smb:"));
    let _ = std::fs::remove_dir_all(root);
}

/// (0.18.1) Before macOS 14 this device's localhost page is shown with a machine chosen, and what it loads from other sites
/// comes over this device's network: its chip says so.
#[gpui_kit::test]
fn a_page_with_two_networks_says_so(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); let root = own_folder(&mut st, "web-mixed"); let (h, ws) = open(cx, st);
    set(cx, h, &ws, |w| { w.show_claude = false; w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: "m1".into(), name: "Home Mac".into(), ..Default::default() });
        w.saved.projects[0].net = Some(crate::core::netvia::NetVia { machine: "m1".into(), name: "Home Mac".into(), claude: false, web: true, ..Default::default() }); w.net_sync(); });
    let _ = cx.update(|cx| ws.update(cx, |w, cx| w.web_open("http://localhost:3000/", cx))); assert!(drawn(cx, h, "web-via") && !drawn(cx, h, "web-mixed"));
    crate::ui::webpanel::OLD_SYSTEM.with(|o| o.set(true)); cx.update(|cx| ws.update(cx, |_, cx| cx.notify())); assert!(drawn(cx, h, "web-mixed") && !drawn(cx, h, "web-nopage"));
    let _ = cx.update(|cx| ws.update(cx, |w, cx| w.web_open("https://c.example/", cx))); assert!(drawn(cx, h, "web-nopage") && !drawn(cx, h, "web-mixed"), "not loaded: its place says why");
    crate::ui::webpanel::OLD_SYSTEM.with(|o| o.set(false)); let _ = std::fs::remove_dir_all(root);
}

// ------------------------------------------------------------------ (0.18.2) a click whose hand moves a little
/// A press at `at`, the hand moving through `by` with the button held, and the release there; a frame after each step, as
/// on a screen.
fn press_and_move(cx: &mut TestAppContext, h: AnyWindowHandle, at: Point<Pixels>, by: &[(f32, f32)], click_count: usize, modifiers: Modifiers) {
    use crate::uihands::Hands as _;
    let ev = |cx: &mut TestAppContext, e: PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); window.app_frame(cx); }).unwrap(); cx.run_until_parked(); };
    ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }));
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count, first_mouse: false }));
    let mut p = at;
    for (x, y) in by { p = point(at.x + px(*x), at.y + px(*y)); ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: Some(MouseButton::Left), modifiers })); }
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: p, modifiers, click_count })); frame(cx, h);
}
fn asked(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> u64 { cx.read(|cx| ws.read(cx).opener.seq as u64) }
fn selected(cx: &mut TestAppContext, h: AnyWindowHandle) -> String { cx.update_window(h, |_, window, cx| gpui_base::TextSelection::selected_text(window, cx)).unwrap() }
const LITTLE: &[&[(f32, f32)]] = &[&[], &[(1., 0.)], &[(1., 0.), (2., 0.)], &[(0., 2.)], &[(-1., 1.), (2., -1.)]];

#[gpui_kit::test]
fn a_link_opens_when_the_hand_moves_a_little(cx: &mut TestAppContext) {
    let (h, ws, _) = chat(cx, "op-slop", "[the whole address of a site](https://a.b/c) and more words after it");
    let b = probe_of("s:0:md"); let at = point(b.origin.x + px(40.), b.origin.y + px(9.));
    let mut lost = vec![];
    for by in LITTLE { let n = asked(cx, &ws); press_and_move(cx, h, at, by, 1, Default::default()); if asked(cx, &ws) != n + 1 { lost.push(format!("{by:?}")); } }
    assert!(lost.is_empty(), "the click did nothing after a move of {lost:?}"); assert_eq!(cx.opened_url().as_deref(), Some("https://a.b/c"));
    // a real drag across the link selects it and opens nothing
    let n = asked(cx, &ws); press_and_move(cx, h, at, &[(3., 0.), (20., 0.), (90., 0.)], 1, Default::default());
    assert_eq!(asked(cx, &ws), n); assert!(selected(cx, h).len() > 5, "{:?}", selected(cx, h));
    // the next click opens again, with that text still selected
    press_and_move(cx, h, at, &[(1., 0.)], 1, Default::default()); assert_eq!(asked(cx, &ws), n + 1, "a click while text is selected");
    // a double click takes the word, a triple click the line, also with a little move
    for (c, long) in [(2, "address"), (3, "more words")] {
        press_and_move(cx, h, point(b.origin.x + px(320.), at.y), &[(1., 0.)], c, Default::default()); let s = selected(cx, h);
        assert!(!s.trim().is_empty() && (c == 2 || s.contains(long)), "{c}: {s:?}");
    }
}
#[gpui_kit::test]
fn a_link_in_the_chat_beside_opens_at_the_first_click(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"text","text":"some words of the first chat"}]), json!({})); own_folder(&mut st, "op-two");
    let mut two = st["projects"][0]["sessions"][0].clone(); two["id"] = json!("s2"); two["msgs"] = json!([{"kind":"text","text":"[the whole address of a site](https://a.b/c)"}]);
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(two); st["projects"][0]["split"] = json!("2c"); st["projects"][0]["panes"] = json!(["s", "s2"]);
    let (h, ws) = open(cx, st); frame(cx, h);
    let (a, b) = (probe_of("s:0:md"), probe_of("s2:0:md"));
    for (i, by) in LITTLE.iter().enumerate() {
        // text selected in the first chat, which is the active one
        press_and_move(cx, h, point(a.origin.x + px(4.), a.origin.y + px(9.)), &[(10., 0.), (60., 0.)], 1, Default::default()); assert!(!selected(cx, h).is_empty());
        press_and_move(cx, h, point(b.origin.x + px(40.), b.origin.y + px(9.)), by, 1, Default::default());
        assert_eq!(asked(cx, &ws), i as u64 + 1, "after a move of {by:?}");
    }
}
#[gpui_kit::test]
fn a_link_of_the_preview_opens_when_the_hand_moves_a_little(cx: &mut TestAppContext) {
    let (h, ws, _) = editor(cx, "op-mdslop", "docs/r.md", "[the whole address of a site](https://a.b/c)\n\nText\n", &[]);
    click(cx, h, "md-preview"); let b = probe_of("md-view");
    for by in LITTLE { let n = asked(cx, &ws); press_and_move(cx, h, point(b.origin.x + px(60.), b.origin.y + px(24.)), by, 1, Default::default()); assert_eq!(asked(cx, &ws), n + 1, "after a move of {by:?}"); }
}

// ------------------------------------------------------------------------------- 0.18.2: ⌘F searches what one is in
/// The preview's search: its matches (each as the text has it), the one looked at from 1, and the bar's words.
fn found(cx: &mut TestAppContext, ws: &Entity<Workspace>, f: &str) -> (Vec<String>, usize, String) { cx.read(|cx| ws.read(cx).md_found(f, cx)).map(|x| (x.0, x.1 + 1, x.2)).unwrap_or_default() }
#[gpui_kit::test]
fn command_f_in_a_preview_searches_the_preview(cx: &mut TestAppContext) {
    // (a diagram is drawn on a thread of its own)
    cx.executor().allow_parking();
    let far = "A line of text.\n\n".repeat(120);
    let md = format!("---\ntitle: Shop\n---\n\n# Alpha *guide*\n\nThe **al**pha way.\n\n| Name | alpha |\n|---|---|\n| b | ALPHA two |\n\n```js\nconst alpha = 1;\n```\n\n<details>\n<summary>More</summary>\n\nfolded alpha\n\n</details>\n\n{far}```mermaid\ngraph TD\n  A[zebra] --> B\n```\n");
    let (h, ws, root) = editor(cx, "op-mdfind", "docs/r.md", &md, &[]); let f = format!("{root}/docs/r.md");
    click(cx, h, "md-preview"); press(cx, h, "cmd-f"); frame(cx, h);
    assert!(drawn(cx, h, "md-find-bar") && !drawn(cx, h, "code-editor"), "the preview stays");
    crate::uitests::input(cx, h, "alpha"); frame(cx, h);
    let (l, at, _) = found(cx, &ws, &f);
    assert_eq!(l, ["Alpha", "alpha", "alpha", "ALPHA", "alpha", "alpha"], "a heading, words partly bold, a table, a code block, a folded part"); assert_eq!(at, 1);
    press(cx, h, "enter"); press(cx, h, "enter"); assert_eq!(found(cx, &ws, &f).1, 3); press(cx, h, "shift-enter"); assert_eq!(found(cx, &ws, &f).1, 2);
    click(cx, h, "md-find-next"); assert_eq!(found(cx, &ws, &f).1, 3); for _ in 0..3 { click(cx, h, "md-find-prev"); } assert_eq!(found(cx, &ws, &f).1, 6, "from the first to the last");
    // the signs are not searched
    press(cx, h, "cmd-a"); crate::uitests::input(cx, h, "**"); frame(cx, h); assert!(found(cx, &ws, &f).0.is_empty(), "{:?}", found(cx, &ws, &f));
    // far below, in a diagram: scrolled to, and the block it is in is marked
    assert!(!drawn(cx, h, "md-ring")); press(cx, h, "cmd-a"); crate::uitests::input(cx, h, "zebra"); frame(cx, h); frame(cx, h);
    assert_eq!(found(cx, &ws, &f).0, ["zebra"]); wait_for(cx, h, "the diagram, scrolled to and marked", |_| crate::ui::kit::PROBES.with(|p| { let p = p.borrow(); p.contains_key("md-ring") && p.keys().any(|k| k.starts_with("diagram:")) }));
    press(cx, h, "cmd-a"); crate::uitests::input(cx, h, "shop"); frame(cx, h); frame(cx, h); assert_eq!(found(cx, &ws, &f).0, ["Shop"], "the front matter's list");
    // Escape closes it; the keyboard is the preview's, and ⌘F opens it again
    press(cx, h, "escape"); frame(cx, h); assert!(!drawn(cx, h, "md-find-bar") && !drawn(cx, h, "code-editor") && drawn(cx, h, "md-view"));
    press(cx, h, "cmd-f"); frame(cx, h); assert!(drawn(cx, h, "md-find-bar")); click(cx, h, "md-find-close"); assert!(!drawn(cx, h, "md-find-bar"));
    // Replace needs the text: both show
    let key = cx.read(|_| crate::core::keymap::load().0.iter().find(|a| a.id == "Replace").and_then(|a| a.keys.first().cloned())).and_then(|k| crate::core::keymap::to_gpui(&k)).expect("Replace has a key");
    press(cx, h, &key); frame(cx, h); frame(cx, h); assert!(drawn(cx, h, "code-editor") && drawn(cx, h, "md-view"), "Split, not Code: {key}, {:?}, {:?}", cx.read(|cx| ws.read(cx).md_mode(&f)), toast(cx, &ws));
    let _ = std::fs::remove_dir_all(&root);
}
#[gpui_kit::test]
fn command_f_beside_a_preview_searches_the_side_one_is_in(cx: &mut TestAppContext) {
    let (h, ws, root) = editor(cx, "op-mdsplit", "r.md", "# Alpha\n\nalpha here\n", &[]); let f = format!("{root}/r.md"); click(cx, h, "md-split");
    let b = probe_of("md-view"); click_abs(cx, h, point(b.origin.x + px(60.), b.origin.y + px(80.)), MouseButton::Left, Default::default());
    press(cx, h, "cmd-f"); frame(cx, h); assert!(drawn(cx, h, "md-find-bar"), "the preview's side"); crate::uitests::input(cx, h, "alpha"); frame(cx, h); assert_eq!(found(cx, &ws, &f).0.len(), 2);
    // what is typed beside it is found too; the match looked at stays the same one
    press(cx, h, "enter"); assert_eq!(found(cx, &ws, &f).1, 2);
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&f].state.clone(); s.update(cx, |s, cx| { let n = s.text().len(); s.set_selected_range(n..n, cx); s.replace("\nALPHA again\n", window, cx); }); }).unwrap();
    frame(cx, h); frame(cx, h); let (l, at, _) = found(cx, &ws, &f); assert_eq!((l.len(), at), (3, 2), "{l:?}");
    press(cx, h, "escape"); frame(cx, h); assert!(!drawn(cx, h, "md-find-bar"));
    // a key that changes text does nothing from the preview's side
    let text = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.docs[&f].state.read(cx).value().to_string()); let was = text(cx);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("EditorDeleteLine", window, cx))).unwrap(); assert_eq!(text(cx), was);
    // the text's side: the editor's own search
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let s = w.editors.docs[&f].state.clone(); s.update(cx, |s, cx| s.focus(window, cx)); })).unwrap();
    press(cx, h, "cmd-f"); frame(cx, h); assert!(!drawn(cx, h, "md-find-bar")); crate::uitests::input(cx, h, "zz"); frame(cx, h); assert_eq!(text(cx), was, "typed into the editor's search");
    let _ = std::fs::remove_dir_all(&root);
}
/// In every other view ⌘F searches there or does nothing; no other view opens and no chat's search.
#[gpui_kit::test]
fn command_f_never_moves_to_another_view(cx: &mut TestAppContext) {
    use crate::ui::shell::Center;
    let (h, ws, root) = chat_with(cx, "op-find", "hello", &["a.txt"]);
    std::fs::write(format!("{root}/p.png"), [0x89, b'P', b'N', b'G', 0, 1, 2]).unwrap(); std::fs::write(format!("{root}/d.pdf"), b"%PDF-1.4\n\0\x01\x02\0").unwrap();
    let find = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Find", window, cx))).unwrap(); frame(cx, h); };
    let chat = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).panes_ui.values().any(|u| u.find.is_some()));
    for c in [Center::Review, Center::Database, Center::Docker, Center::Agents, Center::Web] {
        set(cx, h, &ws, |w| w.center = c); frame(cx, h); find(cx); assert!(cx.read(|cx| ws.read(cx).center == c) && !chat(cx), "{c:?}");
    }
    set(cx, h, &ws, |w| w.center = Center::Editor);
    for f in ["p.png", "d.pdf"] {
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&format!("{root}/{f}"), window, cx))).unwrap(); frame(cx, h); find(cx);
        assert!(active(cx, &ws).ends_with(f) && !chat(cx), "{f}");
    }
    // a file's text: the editor's search; the chat: its own, from its key
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&format!("{root}/a.txt"), window, cx))).unwrap(); frame(cx, h); find(cx); assert!(!chat(cx));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let s = w.project().and_then(|p| p.active_session.clone()).unwrap(); let i = w.panes_ui[&s].input.clone(); i.update(cx, |s, cx| s.focus(window, cx)); })).unwrap();
    press(cx, h, "cmd-f"); frame(cx, h); assert!(chat(cx) && drawn(cx, h, "chat-find-bar")); press(cx, h, "escape"); frame(cx, h); assert!(!chat(cx), "Escape closes it");
    // no file open: the conversation is what there is
    let open: Vec<String> = cx.read(|cx| ws.read(cx).project().map(|p| p.tabs.iter().map(|t| t.path.clone()).collect()).unwrap_or_default());
    cx.update_window(h, |_, _, cx| ws.update(cx, |w, cx| for p in open { w.close_tab(&p, cx); })).unwrap(); frame(cx, h); find(cx); assert!(chat(cx));
    let _ = std::fs::remove_dir_all(&root);
}
