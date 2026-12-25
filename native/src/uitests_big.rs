//! (0.18.2) UI tests of files over 5 MB: large ones in the editor as text only, very large ones read only with the part in view.
use crate::core::bigfile::{EDIT_MAX, PAGE};
use crate::core::remote;
use crate::ui::bigview::BigRef;
use crate::ui::shell::Workspace;
use crate::uitests::{clear_probes, drawn, frame, input, open, own_folder, press, state, wait_for};
use gpui_kit::{point, px, AnyWindowHandle, AppContext, Bounds, Context, Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent, TestAppContext, Window};
use serde_json::json;
use std::io::Write;

fn read<T>(cx: &mut TestAppContext, ws: &Entity<Workspace>, f: impl FnOnce(&Workspace) -> T) -> T { cx.read(|cx| f(ws.read(cx))) }
fn change<T>(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> T) -> T { let r = cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| f(w, window, cx))).unwrap(); cx.run_until_parked(); frame(cx, h); r }
fn place(k: &str) -> Bounds<Pixels> { crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn")) }
/// "line 000123 …", 100 characters each.
fn line(i: usize) -> String { format!("line {i:06} {}\n", "abcdefghi ".repeat(9).trim_end()) .chars().collect::<String>() }
fn lines(from: usize, to: usize) -> String { (from..=to).map(line).collect() }
/// How many of these lines are more than `mb` MB.
fn many(mb: usize) -> usize { (mb << 20) / line(1).len() + 1 }
/// A window with this file open.
fn with(cx: &mut TestAppContext, tag: &str, file: &str, text: &[u8]) -> (AnyWindowHandle, Entity<Workspace>, String) { let mut st = state(json!([]), json!({})); st["settings"]["auto_save"] = json!(true); with_state(cx, st, tag, file, text) }
fn with_state(cx: &mut TestAppContext, mut st: serde_json::Value, tag: &str, file: &str, text: &[u8]) -> (AnyWindowHandle, Entity<Workspace>, String) {
    let root = own_folder(&mut st, tag); let f = format!("{root}/{file}"); std::fs::write(&f, text).unwrap();
    st["projects"][0]["tabs"] = json!([]); let (h, ws) = open(cx, st); frame(cx, h);
    // (wide: a line is a row)
    change(cx, h, &ws, |w, window, cx| { w.show_claude = false; w.open_file(&f, window, cx) }); settle(cx, h, &ws); (h, ws, f)
}
/// Everything read and counted.
fn settle(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>) {
    for _ in 0..200 { cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); frame(cx, h); if read(cx, ws, |w| w.active_big().is_none_or(|(_, b)| { let b = b.borrow(); b.lines.is_some() && !b.busy() })) { frame(cx, h); return } std::thread::sleep(std::time::Duration::from_millis(5)); }
    panic!("never read");
}
fn big(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> BigRef { read(cx, ws, |w| w.active_big().expect("read only").1) }
/// The first and the last line in view.
fn view(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> (String, String) { let b = big(cx, ws); let v = b.borrow().shown(); let v: Vec<&(Option<u64>, String)> = v.iter().filter(|x| x.1.starts_with("line ")).collect(); (v.first().map(|x| x.1.clone()).unwrap_or_default(), v.last().map(|x| x.1.clone()).unwrap_or_default()) }
fn n(s: &str) -> usize { s.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or_else(|| panic!("no line: {s:?}")) }
fn label(cx: &mut TestAppContext, h: AnyWindowHandle) -> bool { clear_probes(); frame(cx, h); drawn("st-large") }
fn mouse(cx: &mut TestAppContext, h: AnyWindowHandle, e: PlatformInput) { cx.update_window(h, |_, window, cx| window.dispatch_event(e, cx)).unwrap(); cx.run_until_parked(); frame(cx, h); }
fn at(x: f32, y: f32) -> Point<Pixels> { let b = place("big-view"); point(b.origin.x + px(x), b.origin.y + px(y)) }
fn wheel(cx: &mut TestAppContext, h: AnyWindowHandle, y: f32) { mouse(cx, h, PlatformInput::Scroll(ScrollEvent { position: at(300., 200.), delta: ScrollDelta::Pixels(point(px(0.), px(y))), ..Default::default() })); }
fn clip(cx: &mut TestAppContext) -> String { cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default() }

/// The table's last row: any size, read only, and only the part in view is read.
#[gpui_kit::test]
fn a_very_large_file_is_read_only_and_only_the_part_in_view_is_read(cx: &mut TestAppContext) {
    let all = many(24); let text = lines(1, all); let (h, ws, f) = with(cx, "big-view", "all.log", text.as_bytes()); assert!(text.len() as u64 > EDIT_MAX);
    assert!(label(cx, h), "the status bar says it"); assert!(read(cx, &ws, |w| !w.editors.docs.contains_key(&f) && w.editors.views[&f].big)); let b = big(cx, &ws);
    assert_eq!(n(&view(cx, &ws).0), 1); assert_eq!(b.borrow().lines, Some(all as u64 + 1)); assert_eq!(b.borrow().shown()[1].0, Some(2), "lines have numbers");
    // the keys of the editor: the end, a page up, the start, a page down
    press(cx, h, "cmd-down"); settle(cx, h, &ws); assert_eq!(n(&view(cx, &ws).1), all); assert!(b.borrow().ended); assert_eq!(b.borrow().place, Some((all as u64 + 1, 1))); let last = n(&view(cx, &ws).0);
    press(cx, h, "pageup"); settle(cx, h, &ws); assert!(n(&view(cx, &ws).0) < last && !b.borrow().ended); press(cx, h, "cmd-up"); settle(cx, h, &ws); assert_eq!(n(&view(cx, &ws).0), 1);
    press(cx, h, "pagedown"); settle(cx, h, &ws); assert!((20..80).contains(&n(&view(cx, &ws).0)), "{:?}", view(cx, &ws));
    // the wheel, up to the start and not past it, far down, and nothing is kept but what is around the view
    wheel(cx, h, 1e6); settle(cx, h, &ws); assert_eq!(n(&view(cx, &ws).0), 1); for _ in 0..100 { wheel(cx, h, -900.); } settle(cx, h, &ws); let here = n(&view(cx, &ws).0); assert!((3000..6000).contains(&here), "{here}"); assert!(b.borrow().kept() as u64 <= 7 * PAGE, "{}", b.borrow().kept());
    // the bar on the side: the middle of the file
    use gpui_base::ScrollbarHandle; let _ = b; change(cx, h, &ws, |w, _, cx| { let s = crate::ui::bigview::side(&w.active_big().unwrap().1); s.set_offset(point(px(0.), -(s.content_size().height - s.viewport_bounds().size.height) / 2.)); cx.notify(); }); settle(cx, h, &ws); let mid = n(&view(cx, &ws).0); assert!((all * 48 / 100..all * 52 / 100).contains(&mid), "{mid} of {all}");
    // it is read, not written: keys, paste, delete, Undo and saving leave it as it is
    let was = std::fs::metadata(&f).unwrap().modified().unwrap(); input(cx, h, "x"); for k in ["backspace", "enter", "cmd-v", "cmd-z", "cmd-d", "cmd-s"] { press(cx, h, k); } assert_eq!(std::fs::read(&f).unwrap(), text.as_bytes()); assert_eq!(std::fs::metadata(&f).unwrap().modified().unwrap(), was);
}
#[gpui_kit::test]
fn a_very_large_file_goes_to_a_line_and_back(cx: &mut TestAppContext) {
    let all = many(24); let (h, ws, f) = with(cx, "big-line", "all.log", lines(1, all).as_bytes());
    // Go to Line from the menu or its key
    change(cx, h, &ws, |w, window, cx| w.run_keymap_action("GotoLine", window, cx)); input(cx, h, "123456:8"); press(cx, h, "enter"); settle(cx, h, &ws);
    let (a, z) = view(cx, &ws); assert!(n(&a) < 123_456 && n(&z) > 123_456, "{a} … {z}"); assert_eq!(big(cx, &ws).borrow().place, Some((123_456, 8)));
    // a search hit, a link of Claude's, `file:12`; then Back
    change(cx, h, &ws, |w, window, cx| { w.nav_record(cx); w.jump_to(&f, crate::ui::lspui::Jump::At(777, 0), window, cx) }); settle(cx, h, &ws); assert_eq!(big(cx, &ws).borrow().place, Some((777, 1)));
    change(cx, h, &ws, |w, window, cx| w.nav_back(-1, window, cx)); settle(cx, h, &ws); assert_eq!(big(cx, &ws).borrow().place, Some((123_456, 8)));
    // past the end: the last line; the tab keeps its place while another is shown
    change(cx, h, &ws, |w, window, cx| w.goto_line(&f, 9_999_999, window, cx)); settle(cx, h, &ws); assert!(big(cx, &ws).borrow().ended);
    let other = f.replace("all.log", "small.txt"); std::fs::write(&other, "x").unwrap(); change(cx, h, &ws, |w, window, cx| w.open_file(&other, window, cx)); assert!(!label(cx, h)); change(cx, h, &ws, |w, window, cx| w.open_file(&f, window, cx)); assert!(big(cx, &ws).borrow().ended && label(cx, h));
}
#[gpui_kit::test]
fn a_very_large_file_is_searched(cx: &mut TestAppContext) {
    let all = many(24); let mut t = lines(1, all).into_bytes(); let put = |t: &mut Vec<u8>, l: usize, s: &str| { let o = (l - 1) * line(1).len() + 20; t[o..o + s.len()].copy_from_slice(s.as_bytes()); }; for l in [5000, 90_000, 200_000] { put(&mut t, l, "Needle"); }
    let (h, ws, _) = with(cx, "big-find", "all.log", &t); let b = big(cx, &ws); let at = |b: &BigRef| b.borrow().place.unwrap().0;
    press(cx, h, "cmd-f"); input(cx, h, "needle"); settle(cx, h, &ws); assert_eq!((at(&b), b.borrow().found()), (5000, Some((3, false)))); assert_eq!(b.borrow().said(99), "Needle", "it is chosen");
    press(cx, h, "enter"); settle(cx, h, &ws); assert_eq!(at(&b), 90_000); press(cx, h, "enter"); settle(cx, h, &ws); press(cx, h, "enter"); settle(cx, h, &ws); assert_eq!(at(&b), 5000, "around the end");
    press(cx, h, "shift-enter"); settle(cx, h, &ws); assert_eq!(at(&b), 200_000); let (a, z) = view(cx, &ws); assert!(n(&a) < 200_000 && n(&z) > 200_000);
    // more than can be listed, and nothing
    input(cx, h, " "); settle(cx, h, &ws); press(cx, h, "cmd-a"); input(cx, h, "abcdefghi"); settle(cx, h, &ws); assert_eq!(b.borrow().found(), Some((9_999, true)));
    press(cx, h, "cmd-a"); input(cx, h, "nowhere at all"); settle(cx, h, &ws); assert_eq!(b.borrow().found(), Some((0, false)));
    // (the file is read once to say so)
    press(cx, h, "cmd-a"); let was = crate::core::bigfile::READ.with(|n| n.get()); input(cx, h, "Q"); settle(cx, h, &ws); assert_eq!(b.borrow().found(), Some((0, false))); let more = crate::core::bigfile::READ.with(|n| n.get()) - was; assert!(more < t.len() as u64 * 5 / 4, "{more}");
    press(cx, h, "escape"); assert_eq!(b.borrow().found(), None); press(cx, h, "cmd-up"); settle(cx, h, &ws); assert_eq!(n(&view(cx, &ws).0), 1, "the keyboard is in the text again");
}
#[gpui_kit::test]
fn a_very_large_file_is_selected_and_copied(cx: &mut TestAppContext) {
    let all = many(24); let (h, ws, _) = with(cx, "big-copy", "all.log", lines(1, all).as_bytes()); let b = big(cx, &ws);
    // keys: shift with every move
    for _ in 0..2 { press(cx, h, "shift-down"); } press(cx, h, "cmd-c"); assert_eq!(clip(cx), lines(1, 2)); press(cx, h, "right"); assert_eq!(b.borrow().selected().0, b.borrow().selected().1);
    press(cx, h, "shift-alt-right"); assert_eq!(b.borrow().said(99), "line"); press(cx, h, "end"); press(cx, h, "shift-home"); press(cx, h, "cmd-c"); assert_eq!(clip(cx), line(3).trim_end());
    // the mouse: a drag, a word, a line, shift
    clear_probes(); frame(cx, h); let down = |cx: &mut TestAppContext, p, n, shift| mouse(cx, h, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: p, modifiers: Modifiers { shift, ..Default::default() }, click_count: n, first_mouse: false })); let up = |cx: &mut TestAppContext, p| mouse(cx, h, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: p, modifiers: Default::default(), click_count: 1 }));
    let go = |cx: &mut TestAppContext, p| mouse(cx, h, PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: Some(MouseButton::Left), modifiers: Default::default() }));
    press(cx, h, "cmd-up"); let (p, q) = (at(300., 10.), at(300., 100.)); down(cx, p, 1, false); go(cx, q); up(cx, q); let (x, y) = b.borrow().selected(); let rows = ((y - x) as f64 / line(1).len() as f64).round() as usize; assert!((3..6).contains(&rows), "{rows}"); press(cx, h, "cmd-c"); assert_eq!(clip(cx), lines(1, 9)[x as usize..y as usize]);
    down(cx, p, 2, false); up(cx, p); let w = b.borrow().said(99); assert!(!w.is_empty() && !w.contains(' '), "{w:?}"); down(cx, p, 3, false); up(cx, p); assert_eq!(b.borrow().said(200), line(1)); down(cx, q, 1, true); up(cx, q); assert!(b.borrow().selected().0 == 0 && b.borrow().selected().1 > 300);
    // held below the edge: the view goes on, and the selection with it
    down(cx, p, 1, false); let edge = place("big-view"); let out = point(edge.origin.x + px(300.), edge.origin.y + edge.size.height + px(80.)); go(cx, out); for _ in 0..40 { cx.executor().advance_clock(std::time::Duration::from_millis(45)); cx.run_until_parked(); frame(cx, h); } up(cx, out); let far = b.borrow().place.unwrap().0; assert!(far > 80, "{far}"); let stays = b.borrow().selected(); for _ in 0..5 { cx.executor().advance_clock(std::time::Duration::from_millis(45)); frame(cx, h); } assert_eq!(b.borrow().selected(), stays);
    // all of it: 24 MB, whole
    press(cx, h, "cmd-a"); press(cx, h, "cmd-c"); assert_eq!(clip(cx).len(), all * line(1).len());
}
/// One line, however long: rows, no number but the first, and a place in its middle.
#[gpui_kit::test]
fn one_very_long_line_is_shown_and_searched(cx: &mut TestAppContext) {
    let t = format!("[{}{{\"id\":\"needle\"}}{}]", "{\"a\":1,\"b\":\"x y\"},".repeat(500_000), ",{\"a\":2}".repeat(100_000)); let (h, ws, _) = with(cx, "big-one", "all.json", t.as_bytes()); let b = big(cx, &ws);
    assert_eq!(b.borrow().lines, Some(1)); assert!(b.borrow().shown().len() > 10); assert!(b.borrow().shown().iter().skip(1).all(|r| r.0.is_none())); press(cx, h, "cmd-f"); input(cx, h, "needle"); settle(cx, h, &ws); assert!(b.borrow().shown().iter().any(|r| r.1.contains("needle")));
    press(cx, h, "escape"); press(cx, h, "cmd-down"); settle(cx, h, &ws); { let v = b.borrow().shown(); assert!(v.last().unwrap().1.ends_with("}]"), "{v:?}"); } press(cx, h, "up"); settle(cx, h, &ws); press(cx, h, "pageup"); settle(cx, h, &ws); assert!(!b.borrow().ended);
}
/// A log that grows: its new lines appear; at the end the view stays at the end, elsewhere it stays where it is.
#[gpui_kit::test]
fn a_very_large_log_that_grows_is_followed_at_its_end_only(cx: &mut TestAppContext) {
    let all = many(24); let (h, ws, f) = with(cx, "big-grow", "all.log", lines(1, all).as_bytes()); let more = |a, z| std::fs::OpenOptions::new().append(true).open(&f).unwrap().write_all(lines(a, z).as_bytes()).unwrap(); let look = |cx: &mut TestAppContext| { change(cx, h, &ws, |w, _, cx| w.fs_view_poll(cx)); settle(cx, h, &ws); };
    more(all + 1, all + 5); look(cx); assert_eq!(n(&view(cx, &ws).0), 1); assert_eq!(big(cx, &ws).borrow().lines, Some(all as u64 + 6));
    press(cx, h, "cmd-down"); settle(cx, h, &ws); assert_eq!(n(&view(cx, &ws).1), all + 5); for i in 0..5 { more(all + 6 + i * 200, all + 205 + i * 200); look(cx); assert_eq!(n(&view(cx, &ws).1), all + 205 + i * 200, "{i}"); }
    // the number of matches follows it, and what it is when it is begun anew (rotated)
    let found = |cx: &mut TestAppContext, k: usize| { let b = big(cx, &ws); wait_for(cx, h, "counted", |cx| { cx.run_until_parked(); b.borrow().found() == Some((k, false)) }); }; press(cx, h, "cmd-f"); input(cx, h, "line 1000000"); found(cx, 0); more(1_000_000, 1_000_002); look(cx); found(cx, 1); more(1_000_000, 1_000_000); look(cx); found(cx, 2);
    std::fs::write(&f, lines(1, 30) + &line(1_000_000)).unwrap(); look(cx); found(cx, 1); press(cx, h, "escape");
    // begun anew: what it has now
    std::fs::write(&f, lines(1, 30)).unwrap(); look(cx); assert_eq!(n(&view(cx, &ws).1), 30); std::fs::remove_file(&f).unwrap(); look(cx); assert!(read(cx, &ws, |w| w.editors.gone.contains(&f)));
}
/// The table's middle row: over 5 MB it is edited and saved, as text only.
#[gpui_kit::test]
fn a_large_file_is_edited_and_saved_as_text_only(cx: &mut TestAppContext) {
    let one = "fn main() { let x = 1; let y = \"some more text\"; println!(\"{x} {y}\"); }\n"; let t = one.repeat((6 << 20) / one.len()); let (h, ws, f) = with(cx, "large-rs", "all.rs", t.as_bytes()); assert!(label(cx, h)); assert!(read(cx, &ws, |w| w.editors.is_large(&f) && w.active_big().is_none()));
    // no colours, structure, run marks, helper or change bars
    let st = read(cx, &ws, |w| w.editors.docs[&f].state.clone()); cx.read(|cx| assert_eq!(st.read(cx).language_name().to_string(), "text")); assert!(read(cx, &ws, |w| !w.gx.docs.contains_key(&f) && w.lsp.server_of(&f).is_none() && !w.runx.colls.contains_key(&st.entity_id()))); assert_eq!(change(cx, h, &ws, |w, _, cx| w.outline_of(&f, &st, cx).map(|x| x.len())), Some(0));
    // typed: saved when nothing was typed for five seconds, not at every pause
    cx.update_window(h, |_, window, cx| st.update(cx, |s, cx| { s.focus(window, cx); s.set_cursor_position(gpui_component::input::Position { line: 0, character: 0 }, window, cx); })).unwrap(); input(cx, h, "a"); let tick = |cx: &mut TestAppContext, s: u64| { cx.executor().advance_clock(std::time::Duration::from_secs(s)); cx.run_until_parked(); frame(cx, h); }; let disk = || std::fs::read_to_string(&f).unwrap().chars().take(3).collect::<String>();
    tick(cx, 3); assert_eq!(disk(), "fn "); input(cx, h, "b"); tick(cx, 3); assert_eq!(disk(), "fn "); tick(cx, 5); tick(cx, 5); assert_eq!(disk(), "abf"); assert_eq!(std::fs::read_to_string(&f).unwrap(), format!("ab{t}"));
    // ⌘S and closing save at once
    input(cx, h, "c"); press(cx, h, "cmd-s"); assert_eq!(disk(), "abc"); input(cx, h, "d"); change(cx, h, &ws, |w, _, cx| w.close_tab(&f, cx)); assert!(std::fs::read_to_string(&f).unwrap().starts_with("abcdfn")); assert!(!label(cx, h));
    // the edge: up to 5 MB all is on
    let g = f.replace("all.rs", "small.rs"); std::fs::write(&g, one.repeat((5 << 20) / one.len())).unwrap(); change(cx, h, &ws, |w, window, cx| w.open_file(&g, window, cx)); assert!(!label(cx, h)); assert!(read(cx, &ws, |w| !w.editors.is_large(&g)));
}
/// A file that is open grows: over 5 MB it goes on as text only, past what the editor takes in the read-only view, each time where
/// the person was; with unsaved edits they are asked, and nothing they typed is lost.
#[gpui_kit::test]
fn an_open_log_grows_over_both_limits_and_stays_at_its_end(cx: &mut TestAppContext) {
    let a = many(4); let (h, ws, f) = with(cx, "grow", "all.log", lines(1, a).as_bytes()); assert!(!label(cx, h)); let grow = |cx: &mut TestAppContext, z: usize| { std::fs::write(&f, lines(1, z)).unwrap(); change(cx, h, &ws, |w, _, cx| w.reload_clean(cx)); for _ in 0..3 { frame(cx, h); } settle(cx, h, &ws); };
    press(cx, h, "cmd-down"); frame(cx, h); let st = read(cx, &ws, |w| w.editors.docs[&f].state.clone()); let rows = |cx: &mut TestAppContext| cx.read(|cx| { use gpui_component::input::RopeExt; let s = st.read(cx); (s.visible_row_range().unwrap(), s.text().lines_len()) });
    grow(cx, a + 500); let (v, all) = rows(cx); assert!(v.end >= all, "at the end: {v:?} of {all}"); assert!(!label(cx, h)); let b = many(6); grow(cx, b); assert!(label(cx, h)); assert!(read(cx, &ws, |w| w.editors.is_large(&f))); let (v, all) = rows(cx); assert!(v.end >= all, "{v:?} of {all}");
    // not at the end: it stays (the cursor too)
    press(cx, h, "cmd-up"); frame(cx, h); grow(cx, b + 500); assert_eq!(rows(cx).0.start, 0); assert_eq!(cx.read(|cx| st.read(cx).cursor()), 0); press(cx, h, "cmd-down"); frame(cx, h);
    // unsaved edits and it outgrows the editor: asked, the text stays; then theirs
    input(cx, h, "mine"); let c = many(24); grow(cx, c); assert!(cx.read(|cx| ws.read(cx).editors.is_dirty(&f, cx)), "typed"); assert!(read(cx, &ws, |w| w.active_big().is_none())); assert!(read(cx, &ws, |w| w.editors.changed.contains(&f))); assert!(cx.read(|cx| st.read(cx).text().to_string().ends_with("mine")));
    // nothing is written over it while the question is open: not by Auto-save, not before Claude, not by closing
    let size = std::fs::metadata(&f).unwrap().len(); cx.executor().advance_clock(std::time::Duration::from_secs(20)); cx.run_until_parked(); change(cx, h, &ws, |w, _, cx| { w.flush_saves(cx); w.close_tab(&f, cx) }); assert_eq!(std::fs::metadata(&f).unwrap().len(), size); assert!(read(cx, &ws, |w| w.editors.docs.contains_key(&f)));
    clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "disk-load"); settle(cx, h, &ws); assert!(label(cx, h)); assert_eq!(big(cx, &ws).borrow().size(), std::fs::metadata(&f).unwrap().len()); press(cx, h, "cmd-down"); settle(cx, h, &ws); assert_eq!(n(&view(cx, &ws).1), c);
}
/// (0.18.2, before too) Another program wrote the file a moment before Auto-save: that text was written over without a word.
#[gpui_kit::test]
fn a_change_nobody_saw_yet_is_asked_about_not_written_over(cx: &mut TestAppContext) {
    let (h, ws, f) = with(cx, "unseen", "a.txt", b"one\n"); let theirs = |t: &str| { std::thread::sleep(std::time::Duration::from_millis(5)); std::fs::write(&f, t).unwrap(); }; let disk = || std::fs::read_to_string(&f).unwrap(); let wait = |cx: &mut TestAppContext| { cx.executor().advance_clock(std::time::Duration::from_secs(2)); cx.run_until_parked(); frame(cx, h); };
    input(cx, h, "a"); theirs("Claude's\n"); wait(cx); assert_eq!(disk(), "Claude's\n"); assert!(read(cx, &ws, |w| w.editors.changed.contains(&f))); clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "disk-keep"); wait(cx); assert_eq!(disk(), "aone\n", "Keep Mine"); change(cx, h, &ws, |w, window, cx| w.focus_active(window, cx)); input(cx, h, "b"); wait(cx); assert_eq!(disk(), "abone\n");
    // ⌘S the same; a second one keeps mine
    input(cx, h, "c"); theirs("again\n"); press(cx, h, "cmd-s"); assert_eq!(disk(), "again\n"); press(cx, h, "cmd-s"); assert_eq!(disk(), "abcone\n");
    // the same text written again is no change; closing asks too
    input(cx, h, "d"); theirs("abcone\n"); wait(cx); assert_eq!(disk(), "abcdone\n"); input(cx, h, "e"); theirs("third\n"); change(cx, h, &ws, |w, _, cx| w.close_tab(&f, cx)); assert_eq!(disk(), "third\n"); assert!(read(cx, &ws, |w| w.editors.docs.contains_key(&f)));
}
/// A clean file at its end goes on at its end in the read-only view.
#[gpui_kit::test]
fn a_log_that_outgrows_the_editor_goes_on_at_its_end(cx: &mut TestAppContext) {
    let a = many(6); let (h, ws, f) = with(cx, "outgrow", "all.log", lines(1, a).as_bytes()); press(cx, h, "cmd-down"); frame(cx, h); let z = many(24); std::fs::write(&f, lines(1, z)).unwrap(); change(cx, h, &ws, |w, _, cx| w.reload_clean(cx)); frame(cx, h); settle(cx, h, &ws);
    assert_eq!(n(&view(cx, &ws).1), z); press(cx, h, "pageup"); settle(cx, h, &ws); assert!(n(&view(cx, &ws).1) < z, "the keyboard came along");
}
/// "Open as Text Anyway": any size.
#[gpui_kit::test]
fn a_file_of_another_kind_opens_as_text_at_any_size(cx: &mut TestAppContext) {
    let t = lines(1, many(24)); let (h, ws, f) = with(cx, "big-dat", "all.dat", t.as_bytes()); clear_probes(); frame(cx, h); assert!(drawn("fv-card")); crate::uitests::click(cx, h, "fv-text"); settle(cx, h, &ws); assert_eq!(n(&view(cx, &ws).0), 1); assert!(read(cx, &ws, |w| w.editors.views[&f].big));
    // not text after all: its card, also when it is large
    let g = f.replace("all.dat", "bin.log"); let mut b = vec![b'x'; 24 << 20]; b[100] = 0; std::fs::write(&g, b).unwrap(); change(cx, h, &ws, |w, window, cx| w.open_file(&g, window, cx)); clear_probes(); frame(cx, h); assert!(drawn("fv-card") && !drawn("fv-text"));
}

// ------------------------------------------------------------------------------------------------ on another machine
struct Far { h: AnyWindowHandle, ws: Entity<Workspace>, home: remote::testkit::Home, _g: remote::testkit::TurnGuard }
impl Drop for Far { fn drop(&mut self) { remote::TEST_PUMP.store(false, std::sync::atomic::Ordering::Relaxed); remote::drop_link(&self.home.id); let _ = std::fs::remove_dir_all(&self.home.dir); } }
/// A project on another machine, with this file open.
fn far(cx: &mut TestAppContext, tag: &str, file: &str, text: &str) -> (Far, String, std::path::PathBuf) {
    let _g = remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner()); remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed);
    let home = remote::testkit::home(tag, "/usr/bin/false"); let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap(); let there = shop.join(file); std::fs::write(&there, text).unwrap();
    let mut st = state(json!([]), json!({})); own_folder(&mut st, tag); let (h, ws) = open(cx, st); let _ = remote::link(&home.id); wait_for(cx, h, "connected", |cx| read(cx, &ws, |w| w.remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = remote::join(&home.id, &shop.to_string_lossy()); change(cx, h, &ws, |w, _, cx| { w.remote_open_folder(&root, cx); w.show_claude = false; }); let p = remote::join(&home.id, &there.to_string_lossy()); change(cx, h, &ws, |w, window, cx| w.open_file(&p, window, cx)); (Far { h, ws, home, _g }, p, there)
}
fn far_settle(cx: &mut TestAppContext, f: &Far) { wait_for(cx, f.h, "read", |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(1100)); cx.run_until_parked(); read(cx, &f.ws, |w| w.active_big().is_some_and(|(_, b)| { let b = b.borrow(); b.lines.is_some() && !b.busy() })) }); frame(cx, f.h); }
#[gpui_kit::test]
fn a_very_large_file_of_another_machine_is_read_searched_and_followed_there(cx: &mut TestAppContext) {
    let all = many(24); let (f, _, there) = far(cx, "bigfar", "all.log", &lines(1, all)); let (h, ws) = (f.h, &f.ws); far_settle(cx, &f); assert!(label(cx, h)); let b = big(cx, ws); assert_eq!(n(&view(cx, ws).0), 1); assert!(b.borrow().kept() as u64 <= 7 * PAGE);
    press(cx, h, "cmd-down"); far_settle(cx, &f); assert_eq!(n(&view(cx, ws).1), all); change(cx, h, ws, |w, window, cx| w.run_keymap_action("GotoLine", window, cx)); input(cx, h, "100000"); press(cx, h, "enter"); far_settle(cx, &f); assert_eq!(b.borrow().place, Some((100_000, 1)));
    press(cx, h, "shift-end"); press(cx, h, "cmd-c"); wait_for(cx, h, "copied", |cx| clip(cx) == line(100_000).trim_end());
    press(cx, h, "cmd-f"); press(cx, h, "cmd-a"); input(cx, h, "line 150000"); far_settle(cx, &f); wait_for(cx, h, "found", |cx| { cx.run_until_parked(); b.borrow().place.is_some_and(|p| p.0 == 150_000) }); press(cx, h, "escape");
    // it grows there
    press(cx, h, "cmd-down"); far_settle(cx, &f); std::fs::OpenOptions::new().append(true).open(&there).unwrap().write_all(lines(all + 1, all + 300).as_bytes()).unwrap(); change(cx, h, ws, |w, _, cx| w.fs_view_poll(cx)); far_settle(cx, &f); wait_for(cx, h, "followed", |cx| { cx.run_until_parked(); n(&view(cx, ws).1) == all + 300 });
}
#[gpui_kit::test]
fn a_large_file_of_another_machine_is_edited_and_saved_there(cx: &mut TestAppContext) {
    let t = lines(1, many(12)); let (f, p, there) = far(cx, "largefar", "all.log", &t); let (h, ws) = (f.h, &f.ws); wait_for(cx, h, "open", |cx| read(cx, ws, |w| w.editors.docs.contains_key(&p))); assert!(label(cx, h)); let st = read(cx, ws, |w| w.editors.docs[&p].state.clone()); assert_eq!(cx.read(|cx| st.read(cx).text().to_string()), t);
    input(cx, h, "ä"); press(cx, h, "cmd-s"); wait_for(cx, h, "saved", |cx| cx.read(|cx| !ws.read(cx).editors.is_dirty(&p, cx))); assert_eq!(std::fs::read_to_string(&there).unwrap(), format!("ä{t}"));
    // it changed there meanwhile: nothing is overwritten, the person is asked
    std::fs::write(&there, format!("theirs\n{t}")).unwrap(); input(cx, h, "b"); press(cx, h, "cmd-s"); wait_for(cx, h, "asked", |cx| read(cx, ws, |w| w.editors.changed.contains(&p))); assert!(std::fs::read_to_string(&there).unwrap().starts_with("theirs\n")); assert!(cx.read(|cx| st.read(cx).text().to_string().starts_with("äb")));
    clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "disk-load"); wait_for(cx, h, "theirs", |cx| cx.read(|cx| st.read(cx).text().to_string().starts_with("theirs\n"))); assert!(!read(cx, ws, |w| w.editors.changed.contains(&p)));
}
/// A Tern there that does not know them says so.
#[gpui_kit::test]
fn an_older_tern_there_says_why_a_large_file_does_not_open(cx: &mut TestAppContext) {
    let (f, p, _) = far(cx, "oldfar", "small.log", "x\n"); let (h, ws) = (f.h, &f.ws); wait_for(cx, h, "open", |cx| read(cx, ws, |w| w.editors.docs.contains_key(&p))); let g = f.home.dir.join("shop/all.log"); std::fs::write(&g, lines(1, many(6))).unwrap();
    remote::testkit::without_cap(&f.home.id, "big_files"); let g = remote::join(&f.home.id, &g.to_string_lossy()); change(cx, h, ws, |w, window, cx| w.open_file(&g, window, cx)); wait_for(cx, h, "said", |cx| read(cx, ws, |w| w.toast.as_ref().is_some_and(|t| t.contains("larger than 5 MB, and the Tern there is older: update it"))));
    // an open file that grows past 5 MB is saved there as before
    change(cx, h, ws, |w, window, cx| w.open_file(&p, window, cx)); frame(cx, h); let t = lines(1, many(6)); change(cx, h, ws, |w, window, cx| { let st = w.editors.docs[&p].state.clone(); st.update(cx, |s, cx| s.set_value(t.clone(), window, cx)); let _ = w.editors.save(&p, cx); });
    wait_for(cx, h, "saved", |_| std::fs::read_to_string(f.home.dir.join("shop/small.log")).is_ok_and(|x| x == t));
}
fn git(root: &str, args: &[&str]) { let o = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-C", root]).args(args).output().unwrap(); assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr)); }
fn review(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, what: &str, ok: impl Fn(&Vec<(String, usize, usize)>) -> bool) { wait_for(cx, h, what, |cx| { cx.run_until_parked(); read(cx, ws, |w| w.review_ui.as_ref().is_some_and(|u| ok(&u.files))) }); }
/// Review: a file all of whose lines changed is cut, with its real numbers; "Edit file" opens the read-only view when the editor does not take it.
#[gpui_kit::test]
fn review_shows_a_part_of_a_very_large_change_and_its_real_numbers(cx: &mut TestAppContext) {
    let all = many(21); let (h, ws, f) = with(cx, "big-review", "all.log", lines(1, all).as_bytes()); let root = f.rsplit_once('/').unwrap().0.to_string(); std::fs::write(format!("{root}/b.txt"), "one\n").unwrap();
    git(&root, &["init", "-q"]); git(&root, &["add", "."]); git(&root, &["commit", "-qm", "one"]); std::fs::write(&f, lines(1, all).replace("line ", "LINE ")).unwrap(); std::fs::write(format!("{root}/b.txt"), "two\n").unwrap();
    change(cx, h, &ws, |w, _, cx| { w.refresh_git(); w.center = crate::ui::shell::Center::Review; cx.notify(); }); review(cx, h, &ws, "the changes", |f| f.len() == 2);
    read(cx, &ws, |w| { let u = w.review_ui.as_ref().unwrap(); assert_eq!(u.files[..], [("all.log".to_string(), all, all), ("b.txt".to_string(), 1, 1)]); let (_, _, a, b) = u.hunks[0]; assert!(a == 1 && (5_000..60_000).contains(&b), "{b}"); assert_eq!(u.hunks.len(), 2); });
    clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "rv-edit"); settle(cx, h, &ws); assert!(read(cx, &ws, |w| w.center == crate::ui::shell::Center::Editor && w.active_big().is_some_and(|b| b.0 == f)), "its tab, read only");
}
/// "Edit file": the diff follows each save, not each key, also when the file has a tab already; what it showed stays meanwhile. A file that cannot
/// be opened is said once.
#[gpui_kit::test]
fn reviews_edit_file_follows_the_saves(cx: &mut TestAppContext) {
    let (h, ws, f) = with(cx, "review-edit", "a.txt", b"one\ntwo\n"); let root = f.rsplit_once('/').unwrap().0.to_string(); git(&root, &["init", "-q"]); std::fs::write(format!("{root}/gone.txt"), "x\n").unwrap(); git(&root, &["add", "."]); git(&root, &["commit", "-qm", "one"]);
    std::fs::write(&f, "ONE\ntwo\n").unwrap(); std::fs::remove_file(format!("{root}/gone.txt")).unwrap(); change(cx, h, &ws, |w, window, cx| { w.editors.reload_clean(window, cx); w.refresh_git(); w.center = crate::ui::shell::Center::Review; cx.notify(); }); review(cx, h, &ws, "the changes", |f| f.len() == 2);
    clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "rv-edit"); let st = read(cx, &ws, |w| w.editors.docs[&f].state.clone());
    let asked = read(cx, &ws, |w| w.remote.patches.len()); change(cx, h, &ws, |_, window, cx| st.update(cx, |s, cx| { s.focus(window, cx); s.set_cursor_position(gpui_component::input::Position::new(2, 0), window, cx); })); input(cx, h, "three"); frame(cx, h); assert_eq!(read(cx, &ws, |w| w.remote.patches.len()), asked, "not read at a key");
    press(cx, h, "cmd-s"); assert!(read(cx, &ws, |w| w.review_ui.as_ref().is_some_and(|u| !u.files.is_empty() && u.edit)), "nothing goes away meanwhile"); review(cx, h, &ws, "the saved line", |f| f.iter().any(|x| x.0 == "a.txt" && x.1 == 2));
    clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "rvf-gone.txt"); frame(cx, h); assert!(read(cx, &ws, |w| w.review_ui.as_ref().is_some_and(|u| !u.edit) && w.toast.is_some() && w.center == crate::ui::shell::Center::Review));
}
/// A review read again and again (every save) keeps one copy of its changes; why they could not be read is said, here and on another machine.
#[gpui_kit::test]
fn review_keeps_one_copy_and_says_what_went_wrong(cx: &mut TestAppContext) {
    let (f, p, there) = far(cx, "review-err", "a.txt", "one\n"); let (h, ws) = (f.h, &f.ws); let shop = there.parent().unwrap().to_string_lossy().to_string(); git(&shop, &["init", "-q"]); git(&shop, &["add", "."]); git(&shop, &["commit", "-qm", "one"]); std::fs::write(&there, "ONE\n").unwrap();
    wait_for(cx, h, "open", |cx| read(cx, ws, |w| w.editors.docs.contains_key(&p))); change(cx, h, ws, |w, _, cx| { w.refresh_git(); w.center = crate::ui::shell::Center::Review; cx.notify(); }); review(cx, h, ws, "the changes", |f| f.len() == 1);
    for i in 2..5 { std::fs::write(&there, "x\n".repeat(i)).unwrap(); change(cx, h, ws, |w, _, cx| { w.review_nonce += 1; cx.notify(); }); review(cx, h, ws, "the changes again", |f| f.first().is_some_and(|x| x.1 == i)); assert_eq!(read(cx, ws, |w| w.remote.patches.len()), 1); }
    std::fs::rename(format!("{shop}/.git"), format!("{shop}/git-away")).unwrap(); change(cx, h, ws, |w, _, cx| { w.review_nonce += 1; cx.notify(); });
    wait_for(cx, h, "why", |cx| { cx.run_until_parked(); read(cx, ws, |w| w.review_ui.as_ref().is_some_and(|u| u.err.as_deref() == Some("This folder is not a git repository"))) });
    std::fs::rename(format!("{shop}/git-away"), format!("{shop}/.git")).unwrap(); clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "rv-again"); review(cx, h, ws, "read again", |f| f.len() == 1); assert!(read(cx, ws, |w| w.review_ui.as_ref().unwrap().err.is_none()));
}
/// The same on another machine: the file comes, and stays beside the diff.
#[gpui_kit::test]
fn reviews_edit_file_works_on_another_machine(cx: &mut TestAppContext) {
    let (f, p, there) = far(cx, "review-far", "a.txt", "one\n"); let (h, ws) = (f.h, &f.ws); let shop = there.parent().unwrap().to_string_lossy().to_string(); std::fs::write(format!("{shop}/b.txt"), "b\n").unwrap(); git(&shop, &["init", "-q"]); git(&shop, &["add", "."]); git(&shop, &["commit", "-qm", "one"]); std::fs::write(format!("{shop}/b.txt"), "B\n").unwrap();
    wait_for(cx, h, "open", |cx| read(cx, ws, |w| w.editors.docs.contains_key(&p))); change(cx, h, ws, |w, _, cx| { w.refresh_git(); w.center = crate::ui::shell::Center::Review; cx.notify(); }); review(cx, h, ws, "the changes", |f| f.len() == 1);
    clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "rv-edit"); let b = p.replace("a.txt", "b.txt"); wait_for(cx, h, "beside the diff", |cx| { cx.run_until_parked(); read(cx, ws, |w| w.editors.docs.contains_key(&b)) }); assert!(read(cx, ws, |w| w.center == crate::ui::shell::Center::Review && !w.project().unwrap().tabs.iter().any(|t| t.path == b)));
    let st = read(cx, ws, |w| w.editors.docs[&b].state.clone()); change(cx, h, ws, |_, window, cx| st.update(cx, |s, cx| s.focus(window, cx))); input(cx, h, "new\n"); press(cx, h, "cmd-s"); review(cx, h, ws, "the saved line", |f| f.first().is_some_and(|x| x.1 == 2)); assert!(std::fs::read_to_string(format!("{shop}/b.txt")).unwrap().starts_with("new"));
}
/// (0.18.2 review) Every way of saving asks when the disk has a text this editor never showed, whatever it is: another text, not UTF-8 any
/// more, not readable. Only "Keep Mine" and a second ⌘S write over it.
#[gpui_kit::test]
fn no_way_of_saving_writes_over_a_text_nobody_saw(cx: &mut TestAppContext) {
    let (h, ws, f) = with(cx, "all-saves", "a.py", b"one\n"); let disk = || std::fs::read(&f).unwrap(); let theirs = |t: &[u8]| { std::thread::sleep(std::time::Duration::from_millis(5)); std::fs::write(&f, t).unwrap(); }; let asked = |cx: &mut TestAppContext| read(cx, &ws, |w| w.editors.changed.contains(&f));
    let ways: [(&str, fn(&mut Workspace, &str, &mut Context<Workspace>)); 5] = [("Reformat", |w, f, cx| w.reformat_path(f.into(), cx)), ("Try Again", |w, f, cx| w.save_again(f, cx)), ("before Claude", |w, _, cx| w.flush_saves(cx)),
        ("Trash", |w, f, cx| { let r = w.root(); w.tool_files(&r, &json!({"op": "trash", "paths": [f]}), cx, |r| assert!(r.is_err())) }), ("save", |w, f, cx| { let _ = w.editors.save(f, cx); cx.notify(); })];
    for (i, (name, way)) in ways.into_iter().enumerate() {
        input(cx, h, "x"); let t = if i % 2 == 0 { format!("theirs {i}\n").into_bytes() } else { b"caf\xe9 non-UTF-8\n".to_vec() }; theirs(&t);
        change(cx, h, &ws, |w, _, cx| way(w, &f, cx)); assert_eq!(disk(), t, "{name}"); assert!(asked(cx), "{name}: asked"); clear_probes(); frame(cx, h); assert!(drawn("disk-keep") && drawn("disk-load"), "{name}");
        if i % 2 == 1 { crate::uitests::click(cx, h, "disk-load"); assert!(asked(cx) && read(cx, &ws, |w| w.toast.as_ref().is_some_and(|t| t.contains("cannot be shown"))), "{name}: the question stays"); assert_eq!(disk(), t); clear_probes(); frame(cx, h); }
        crate::uitests::click(cx, h, "disk-keep"); assert!(!asked(cx)); change(cx, h, &ws, |w, window, cx| { w.editors.save(&f, cx).unwrap(); w.focus_active(window, cx) }); assert_eq!(disk(), "x".repeat(i + 1).into_bytes().into_iter().chain(*b"one\n").collect::<Vec<u8>>(), "{name}: Keep Mine");
    }
    // nothing typed, and the file is no text any more: said, nothing lost; text again: shown
    theirs(b"\xff\xfe\x00"); change(cx, h, &ws, |w, _, cx| w.reload_clean(cx)); assert!(asked(cx)); theirs(b"text\n"); change(cx, h, &ws, |w, _, cx| w.reload_clean(cx)); assert!(!asked(cx)); assert_eq!(cx.read(|cx| ws.read(cx).editors.docs[&f].state.read(cx).text().to_string()), "text\n");
    // moved away and back: not "deleted"
    std::fs::rename(&f, format!("{f}.x")).unwrap(); change(cx, h, &ws, |w, _, cx| w.reload_clean(cx)); assert!(read(cx, &ws, |w| w.editors.gone.contains(&f))); std::fs::rename(format!("{f}.x"), &f).unwrap(); change(cx, h, &ws, |w, _, cx| w.reload_clean(cx)); assert!(!read(cx, &ws, |w| w.editors.gone.contains(&f)));
}
/// A tab renamed while its question is open: the question goes along, also while its tab waits to be shown, and a change since then is seen.
#[gpui_kit::test]
fn a_question_about_the_disk_follows_its_file(cx: &mut TestAppContext) {
    let (h, ws, f) = with(cx, "asked-moved", "a.txt", b"one\n"); let g = f.replace("a.txt", "b.txt"); let k = f.replace("a.txt", "c.txt"); let disk = |p: &str| std::fs::read_to_string(p).unwrap(); let wait = |cx: &mut TestAppContext| { cx.executor().advance_clock(std::time::Duration::from_secs(3)); cx.run_until_parked(); frame(cx, h); };
    input(cx, h, "mine "); std::fs::write(&f, "theirs\n").unwrap(); wait(cx); assert!(read(cx, &ws, |w| w.editors.changed.contains(&f)));
    std::fs::rename(&f, &g).unwrap(); change(cx, h, &ws, |w, _, cx| w.files_moved(&f, &g, cx)); wait(cx); assert!(read(cx, &ws, |w| w.editors.changed.contains(&g) && !w.editors.changed.contains(&f) && w.editors.docs.contains_key(&g))); assert_eq!(disk(&g), "theirs\n"); clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "disk-keep"); wait(cx); assert_eq!(disk(&g), "mine one\n");
    // its tab is not in front: the text waits, and what is on disk since is not written over
    change(cx, h, &ws, |w, window, cx| w.focus_active(window, cx)); input(cx, h, "more "); std::fs::rename(&g, &k).unwrap(); cx.update(|cx| ws.update(cx, |w, cx| { w.files_moved(&g, &k, cx); std::thread::sleep(std::time::Duration::from_millis(5)); std::fs::write(&k, "again\n").unwrap(); w.editors.save_all(cx); })); assert_eq!(disk(&k), "again\n");
    wait(cx); assert_eq!(disk(&k), "again\n"); assert!(read(cx, &ws, |w| w.editors.changed.contains(&k)));
}
/// The same on another machine: what was written there since the text was read is asked about, also when it was renamed twice.
#[gpui_kit::test]
fn a_renamed_tab_asks_about_a_change_on_the_other_machine(cx: &mut TestAppContext) {
    let (f, p, there) = far(cx, "movedfar", "a.txt", "one\n"); let (h, ws) = (f.h, &f.ws); change(cx, h, ws, |w, _, _| w.saved.settings.auto_save = false); let id = f.home.id.clone(); let far_of = |p: &std::path::Path| remote::join(&id, &p.to_string_lossy());
    let shown = |cx: &mut TestAppContext, p: &str| { wait_for(cx, h, "open", |cx| read(cx, ws, |w| w.editors.docs.contains_key(p))); frame(cx, h); (read(cx, ws, |w| w.editors.changed.contains(p)), cx.read(|cx| ws.read(cx).editors.docs[p].state.read(cx).text().to_string())) };
    let to = |cx: &mut TestAppContext, from: &std::path::Path, name: &str| { let n = from.with_file_name(name); std::fs::rename(from, &n).unwrap(); let (a, b) = (far_of(from), far_of(&n)); change(cx, h, ws, |w, _, cx| w.files_moved(&a, &b, cx)); n };
    shown(cx, &p); input(cx, h, "mine "); let b = to(cx, &there, "b.txt"); assert_eq!(shown(cx, &far_of(&b)), (false, "mine one\n".into()), "nothing changed there");
    press(cx, h, "cmd-s"); wait_for(cx, h, "saved", |_| std::fs::read_to_string(&b).unwrap() == "mine one\n"); wait_for(cx, h, "said", |cx| cx.read(|cx| !ws.read(cx).editors.is_dirty(&far_of(&b), cx)));
    input(cx, h, "2 "); let c = b.with_file_name("c.txt"); let d = b.with_file_name("d.txt"); std::fs::rename(&b, &d).unwrap(); std::fs::write(&d, "theirs\n").unwrap(); let (x, y, z) = (far_of(&b), far_of(&c), far_of(&d)); change(cx, h, ws, |w, _, cx| { w.files_moved(&x, &y, cx); w.files_moved(&y, &z, cx); });
    let (asked, text) = shown(cx, &z); assert!(asked && text.contains("2 "), "{text}"); press(cx, h, "cmd-s"); cx.run_until_parked(); assert_eq!(std::fs::read_to_string(&d).unwrap(), "theirs\n");
    clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "disk-keep"); wait_for(cx, h, "kept", |_| std::fs::read_to_string(&d).unwrap() == text);
}
/// ⌘S in a file without edits writes nothing: it shows what is on disk, or leaves the question open.
#[gpui_kit::test]
fn saving_without_edits_never_writes(cx: &mut TestAppContext) {
    let (h, ws, f) = with(cx, "no-edits", "a.txt", b"one\n"); let theirs = |t: &[u8]| { std::thread::sleep(std::time::Duration::from_millis(5)); std::fs::write(&f, t).unwrap(); }; let disk = || std::fs::read(&f).unwrap();
    let save = |cx: &mut TestAppContext| { press(cx, h, "cmd-s"); frame(cx, h); (read(cx, &ws, |w| w.editors.changed.contains(&f)), cx.read(|cx| ws.read(cx).editors.docs[&f].state.read(cx).text().to_string())) };
    theirs(b"two\n"); assert_eq!(save(cx), (false, "two\n".into())); assert_eq!(disk(), b"two\n");
    theirs(b"\xff\xfe\x00"); change(cx, h, &ws, |w, _, cx| w.reload_clean(cx)); for _ in 0..2 { assert_eq!(save(cx), (true, "two\n".into())); assert_eq!(disk(), b"\xff\xfe\x00"); }
    theirs(b"three\n"); assert_eq!(save(cx), (false, "three\n".into())); assert_eq!(disk(), b"three\n");
    // edits taken back while the question is open: the same
    input(cx, h, "x"); theirs(b"four\n"); change(cx, h, &ws, |w, _, cx| w.reload_clean(cx)); assert!(read(cx, &ws, |w| w.editors.changed.contains(&f))); press(cx, h, "cmd-z"); assert_eq!(save(cx), (false, "four\n".into())); assert_eq!(disk(), b"four\n");
    // deleted: saving puts it back
    std::fs::remove_file(&f).unwrap(); press(cx, h, "cmd-s"); assert_eq!(disk(), b"four\n");
}
/// Typed while a formatter runs, and another program wrote the file before it: asked, not taken as the formatter's.
#[gpui_kit::test]
fn a_formatter_does_not_hide_what_another_program_wrote(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let (h, ws, f) = with(cx, "fmt-other", "a.json", b"one\n"); let bin = std::path::Path::new(&f).with_file_name("node_modules").join(".bin"); std::fs::create_dir_all(&bin).unwrap(); let bin = bin.join("prettier"); std::fs::write(&bin, "#!/bin/sh\n/usr/bin/tr a-z A-Z < \"$2\" > \"$2.x\"; cat \"$2.x\" > \"$2\"; rm \"$2.x\"\n").unwrap(); std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    change(cx, h, &ws, |w, _, _| w.saved.settings.auto_save = false);
    let run = |cx: &mut TestAppContext, other: Option<&str>| { cx.update_window(h, |_, window, cx| { ws.update(cx, |w, cx| { w.reformat_path(f.clone(), cx); if let Some(t) = other { std::fs::write(&f, t).unwrap(); } }); let st = ws.read(cx).editors.docs[&f].state.clone(); st.update(cx, |s, cx| { s.set_selected_range(0..0, cx); s.insert("x", window, cx); }); }).unwrap(); cx.run_until_parked(); frame(cx, h); read(cx, &ws, |w| w.editors.changed.contains(&f)) };
    assert!(!run(cx, None)); assert_eq!(std::fs::read_to_string(&f).unwrap(), "ONE\n"); press(cx, h, "cmd-s"); assert_eq!(std::fs::read_to_string(&f).unwrap(), "xone\n"); assert!(run(cx, Some("theirs\n"))); assert_eq!(std::fs::read_to_string(&f).unwrap(), "THEIRS\n");
}
/// Undo after a revert in Review puts the change back only while the file is as the revert left it.
#[gpui_kit::test]
fn undo_of_a_revert_keeps_what_was_written_since(cx: &mut TestAppContext) {
    let (h, ws, f) = with(cx, "rev-undo", "a.txt", b"one\ntwo\nthree\n"); let root = f.rsplit_once('/').unwrap().0.to_string(); git(&root, &["init", "-q"]); git(&root, &["add", "."]); git(&root, &["commit", "-qm", "one"]); let disk = || std::fs::read_to_string(&f).unwrap();
    for other in [false, true] {
        std::fs::write(&f, "ONE\ntwo\nthree\n").unwrap(); change(cx, h, &ws, |w, _, cx| { w.reload_clean(cx); w.revert_hunk("a.txt", 1, 1, cx) }); assert_eq!(disk(), "one\ntwo\nthree\n"); if other { std::fs::write(&f, "one\ntwo\nthree\nmore\n").unwrap(); }
        clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "toast-undo"); assert_eq!(disk(), if other { "one\ntwo\nthree\nmore\n" } else { "ONE\ntwo\nthree\n" }); assert!(read(cx, &ws, |w| w.toast.as_ref().is_some_and(|t| t.contains("since") == other)));
    }
}
/// The bar is above every editor: Review's "Edit file" and the group of a split without the keyboard too.
#[gpui_kit::test]
fn the_question_about_the_disk_shows_above_every_editor(cx: &mut TestAppContext) {
    let (h, ws, f) = with(cx, "bars", "a.txt", b"one\ntwo\n"); let root = f.rsplit_once('/').unwrap().0.to_string(); git(&root, &["init", "-q"]); git(&root, &["add", "."]); git(&root, &["commit", "-qm", "one"]);
    let shows = |cx: &mut TestAppContext, what: &str| { change(cx, h, &ws, |w, _, cx| { w.editors.changed.insert(f.clone()); cx.notify(); }); clear_probes(); frame(cx, h); assert!(drawn("disk-keep") && drawn("disk-load"), "{what}"); change(cx, h, &ws, |w, _, cx| { w.editors.changed.remove(&f); cx.notify(); }); };
    shows(cx, "its tab"); change(cx, h, &ws, |w, window, cx| w.run_keymap_action("SplitVertically", window, cx)); let b = f.replace("a.txt", "b.txt"); std::fs::write(&b, "b\n").unwrap(); change(cx, h, &ws, |w, window, cx| w.open_file(&b, window, cx));
    read(cx, &ws, |w| { let s = w.project().unwrap().editor_split.as_ref().unwrap(); assert!(s.groups.iter().any(|g| g.active.as_deref() == Some(f.as_str()))); assert_eq!(w.project().unwrap().active.as_deref(), Some(b.as_str())); }); shows(cx, "the other group");
    std::fs::write(&f, "ONE\ntwo\n").unwrap(); change(cx, h, &ws, |w, window, cx| { w.editors.reload_clean(window, cx); w.refresh_git(); w.center = crate::ui::shell::Center::Review; cx.notify(); }); review(cx, h, &ws, "the changes", |f| !f.is_empty()); clear_probes(); frame(cx, h); crate::uitests::click(cx, h, "rv-edit"); shows(cx, "Review");
}
/// A report written anew again and again does not fill the undo history; small changes stay in it.
#[gpui_kit::test]
fn reloads_from_disk_do_not_pile_up_in_the_undo_history(cx: &mut TestAppContext) {
    let (h, ws, f) = with(cx, "reloads", "a.txt", b"one\n"); let load = |cx: &mut TestAppContext, t: String| { std::thread::sleep(std::time::Duration::from_millis(2)); std::fs::write(&f, t).unwrap(); change(cx, h, &ws, |w, _, cx| w.reload_clean(cx)); }; let text = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.docs[&f].state.read(cx).text().to_string());
    load(cx, "two\n".into()); press(cx, h, "cmd-z"); assert_eq!(text(cx), "one\n", "a small one can be undone"); press(cx, h, "shift-cmd-z"); frame(cx, h);
    let part = |i: usize| format!("{i}\n").repeat(400_000 / format!("{i}\n").len()); let mut most = 0; for i in 1000..1020 { load(cx, part(i)); most = most.max(read(cx, &ws, |w| w.editors.docs[&f].held)); assert_eq!(text(cx), part(i)); } assert!((1 << 20..=4 << 20).contains(&most), "{most}");
    let mut back = 0; while back < 20 { let was = text(cx); press(cx, h, "cmd-z"); if text(cx) == was { break } back += 1; } assert!((1..6).contains(&back), "{back} steps are kept");
}
/// A file in view outside the project that is gone, or no text any more, is not read again every 2 seconds.
#[gpui_kit::test]
fn a_file_in_view_that_cannot_be_read_is_looked_at_once(cx: &mut TestAppContext) {
    let (h, ws, f) = with(cx, "poll", "a.txt", b"one\n"); let g = format!("{}-out.log", f.rsplit_once('/').unwrap().0); std::fs::write(&g, "log\n").unwrap(); change(cx, h, &ws, |w, window, cx| w.open_file(&g, window, cx)); assert!(read(cx, &ws, |w| w.files_in_view().contains(&g) && w.editors.docs.contains_key(&g)));
    let again = |cx: &mut TestAppContext| change(cx, h, &ws, |w, _, cx| { w.fs_view_poll(cx); w.reload_pending });
    std::thread::sleep(std::time::Duration::from_millis(5)); std::fs::write(&g, b"\xff\xfe").unwrap(); assert_eq!((again(cx), again(cx)), (true, false)); assert!(read(cx, &ws, |w| w.editors.changed.contains(&g)));
    std::fs::remove_file(&g).unwrap(); assert_eq!((again(cx), again(cx)), (true, false)); std::fs::write(&g, "back\n").unwrap(); assert_eq!((again(cx), again(cx)), (true, false)); assert!(!read(cx, &ws, |w| w.editors.gone.contains(&g) || w.editors.changed.contains(&g))); let _ = std::fs::remove_file(&g);
}
