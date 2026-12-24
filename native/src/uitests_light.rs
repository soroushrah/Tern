//! (0.18.1) Typing in the editor does only what the key needs: Auto-save writes once for the keys of 900 ms, the change bars
//! and the file's structure draw nothing when they say the same, and nothing on screen comes later than before.
use crate::ui::shell::Workspace;
use crate::uitests::*;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use std::time::Duration;

fn typed(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, path: &str, at: usize, text: &str) {
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[path].state.clone(); s.update(cx, |s, cx| { s.set_selected_range(at..at, cx); s.replace(text.to_string(), window, cx); }); }).unwrap(); frame(cx, h);
}
fn later(cx: &mut TestAppContext, h: AnyWindowHandle, ms: u64) { cx.executor().advance_clock(Duration::from_millis(ms)); cx.run_until_parked(); frame(cx, h); }

/// Keys 100 ms apart: every one of them is in the file 900 ms after it was typed, and the file is written about once a
/// second, not once per key. A tab, a project or Tern that closes right after a key does not wait for it.
#[gpui_kit::test]
fn auto_save_writes_once_for_many_keys_and_never_late(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "autosave", &[("a.txt", ""), ("b.txt", "")], "classic"); let (a, b) = (format!("{r}/a.txt"), format!("{r}/b.txt"));
    cx.update(|cx| ws.update(cx, |w, _| w.saved.settings.auto_save = true));
    let disk = |p: &str| std::fs::read_to_string(p).unwrap().len();
    let (mut writes, mut last) = (0, 0);
    for n in 0..40 {
        typed(cx, h, &ws, &a, n, "x"); later(cx, h, 100);
        let now = disk(&a); if now != last { writes += 1; last = now; }
        // (typed at 0, 100, 200…: now is 100 ms after the last one)
        assert!(now + 9 > n, "key {} is not in the file 900 ms after it was typed ({now} are)", n - 8);
    }
    assert!((3..=5).contains(&writes), "{writes} writes in 4 s of typing");
    later(cx, h, 900); assert_eq!(disk(&a), 40, "the last key");
    // closed right after a key: its tab, its project
    typed(cx, h, &ws, &a, 0, "yy"); cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&a, cx))); assert_eq!(disk(&a), 42, "the tab closed");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&b, window, cx))).unwrap(); frame(cx, h);
    typed(cx, h, &ws, &b, 0, "zz"); cx.update(|cx| ws.update(cx, |w, cx| w.save_before_quit(cx))); assert_eq!(disk(&b), 2, "Tern quits");
    typed(cx, h, &ws, &b, 0, "zz"); let id = cx.read(|cx| ws.read(cx).project().unwrap().id.clone()); cx.update(|cx| ws.update(cx, |w, cx| w.project_close(&id, cx))); assert_eq!(disk(&b), 4, "the project closed");
    let _ = std::fs::remove_dir_all(r);
}

/// The change bars and the structure follow the text, also when it is typed in while they are read.
#[gpui_kit::test]
fn bars_and_structure_end_with_the_last_text(cx: &mut TestAppContext) {
    let src = "fn one() {}\n\nfn two() {}\n"; let (h, ws, a, r) = gx_open(cx, "bars-last", "a.rs", src, true);
    // a line is typed key by key, the readers running in between
    for (i, c) in "fn new() {}\n".chars().enumerate() { typed(cx, h, &ws, &a, i, &c.to_string()); later(cx, h, 90); }
    let names = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).lang.outlines.borrow().get(&a).map(|o| o.items.iter().map(|i| (i.name.clone(), i.line)).collect::<Vec<_>>()).unwrap_or_default());
    let want = vec![("new".to_string(), 1), ("one".to_string(), 2), ("two".to_string(), 4)];
    for _ in 0..100 { later(cx, h, 100); if names(cx) == want { break } std::thread::sleep(Duration::from_millis(20)); }
    assert_eq!(names(cx), want);
    let hunks = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).gx_hunks(&a).iter().map(|h| (h.start, h.len)).collect::<Vec<_>>());
    for _ in 0..100 { if hunks(cx) == [(0, 1)] { break } later(cx, h, 100); std::thread::sleep(Duration::from_millis(20)); }
    assert_eq!(hunks(cx), [(0, 1)], "the bar of the new line");
    let _ = std::fs::remove_dir_all(r);
}

/// A text that waits for its tab goes along with its file when that is renamed, again and again, and goes with it when the
/// person deletes the file.
#[gpui_kit::test]
fn a_waiting_text_follows_its_file(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "follows", &[("a.txt", "one\n"), ("d/b.txt", "two\n")], "classic"); let p = |n: &str| format!("{r}/{n}");
    cx.update(|cx| ws.update(cx, |w, cx| {
        w.saved.settings.auto_save = false;
        w.editors.carry.insert(p("d/b.txt"), "typed\n".into()); w.editors.unsaved.insert(p("d/b.txt"), "disk full".into());
        // (refused by another machine: the question stays with it)
        w.remote.refused.insert(p("d/c.txt"), "mine\n".into()); w.editors.changed.insert(p("d/c.txt"));
        w.files_moved(&p("d"), &p("e"), cx); w.files_moved(&p("e/b.txt"), &p("e/z.txt"), cx);
        assert_eq!(w.editors.carry.iter().map(|x| (x.0.clone(), x.1.clone())).collect::<Vec<_>>(), [(p("e/z.txt"), "typed\n".to_string())]);
        assert_eq!(w.editors.unsaved.keys().cloned().collect::<Vec<_>>(), [p("e/z.txt")]);
        assert_eq!((w.remote.refused.keys().cloned().collect::<Vec<_>>(), w.editors.changed.contains(&p("e/c.txt")), w.editors.changed.contains(&p("d/c.txt"))), (vec![p("e/c.txt")], true, false));
        w.files_gone(&[p("e")], cx);
        assert!(w.editors.carry.is_empty() && w.remote.refused.is_empty() && w.editors.unsaved.is_empty() && w.editors.changed.is_empty(), "deleted with their files");
        assert!(w.editors.dirty_here(cx).is_empty());
    })); frame(cx, h);
    let _ = std::fs::remove_dir_all(r);
}
