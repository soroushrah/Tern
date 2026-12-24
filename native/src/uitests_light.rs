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

/// Files that go away otherwise never take unsaved text along: Claude may not put them in the Trash (it is told why), and
/// one dragged out of the window keeps its tab with the text; saved, the file is there again.
#[gpui_kit::test]
fn unsaved_text_stays_when_its_file_goes(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "stays", &[("d/a.txt", "one\n"), ("d/b.txt", "two\n"), ("c.txt", "three\n")], "classic"); let p = |n: &str| format!("{r}/{n}");
    cx.update(|cx| ws.update(cx, |w, _| w.saved.settings.auto_save = false));
    let trash = |cx: &mut TestAppContext, n: &str| cx.update(|cx| ws.update(cx, |w, cx| { let got = std::rc::Rc::new(std::cell::RefCell::new(None)); let g = got.clone(); w.tool_files(&r, &serde_json::json!({"op": "trash", "paths": [n]}), cx, move |r| *g.borrow_mut() = Some(r)); let r = got.borrow_mut().take(); r.expect("answered at once") }));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&p("d/a.txt"), window, cx))).unwrap(); frame(cx, h); typed(cx, h, &ws, &p("d/a.txt"), 0, "mine ");
    // the file, and the folder it is in
    for n in ["d/a.txt", "d"] { let e = trash(cx, n).unwrap_err(); assert!(e.contains("unsaved text in") && e.contains("d/a.txt"), "{e}"); assert!(std::path::Path::new(&p("d/a.txt")).exists()); }
    cx.update(|cx| ws.update(cx, |w, _| { w.editors.carry.insert(p("c.txt"), "typed\n".into()); })); assert!(trash(cx, "c.txt").unwrap_err().contains("c.txt")); cx.update(|cx| ws.update(cx, |w, _| w.editors.carry.clear()));
    // Finder took the folder
    std::fs::rename(p("d"), p("out")).unwrap(); let tabs = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>());
    cx.update(|cx| ws.update(cx, |w, cx| { w.files_dragged_out(&[p("d")], cx); assert!(w.toast.as_ref().is_some_and(|t| t.contains("a.txt")), "{:?}", w.toast); assert!(w.editors.gone.contains(&p("d/a.txt"))); })); frame(cx, h);
    assert_eq!(tabs(cx).iter().filter(|t| t.starts_with(&p("d"))).count(), 1); assert_eq!(cx.read(|cx| ws.read(cx).editors.docs[&p("d/a.txt")].state.read(cx).text().to_string()), "mine one\n");
    cx.update(|cx| ws.update(cx, |w, cx| w.editors.save(&p("d/a.txt"), cx))).unwrap(); assert_eq!(std::fs::read_to_string(p("d/a.txt")).unwrap(), "mine one\n");
    // with Auto-save the last keys are written first, and Claude may
    cx.update(|cx| ws.update(cx, |w, _| w.saved.settings.auto_save = true)); typed(cx, h, &ws, &p("d/a.txt"), 0, "x"); trash(cx, "d/a.txt").unwrap(); assert!(tabs(cx).iter().all(|t| *t != p("d/a.txt")));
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
        // dragged out of the window: kept, and said
        w.files_dragged_out(&[p("e")], cx); assert_eq!((w.editors.carry.len(), w.remote.refused.len()), (1, 1)); assert!(w.toast.as_ref().is_some_and(|t| t.contains("2 files")), "{:?}", w.toast);
        w.files_deleted(&[p("e")], cx);
        assert!(w.editors.carry.is_empty() && w.remote.refused.is_empty() && w.editors.unsaved.is_empty() && w.editors.changed.is_empty(), "deleted with their files");
        assert!(w.editors.dirty_here(cx).is_empty());
    })); frame(cx, h);
    let _ = std::fs::remove_dir_all(r);
}

/// Typing in a line that says nothing to the ▶ marks reads nothing again: they are those of the new text as they are. A line
/// that does (a test's name, a new one) is read, and so is one that began to say something.
#[gpui_kit::test]
fn a_key_in_a_plain_line_reads_no_marks_again(cx: &mut TestAppContext) {
    let body = "fn helper() {\n    let a = 1;\n}\n\n#[test]\nfn one() {}\n";
    let (h, ws, r) = ex_open(cx, "marks", &[("a.rs", body), ("Cargo.toml", "[package]\nname=\"x\"\nversion=\"0.1.0\"\n")], "classic"); let p = format!("{r}/a.rs");
    cx.update(|cx| ws.update(cx, |w, cx| { w.saved.settings.auto_save = false; cx.notify(); })); for _ in 0..4 { later(cx, h, 500); }
    // (no drawing in between: it would start the reading)
    let key = |cx: &mut TestAppContext, at: usize, t: &str| { cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&p].state.clone(); s.update(cx, |s, cx| { s.set_selected_range(at..at, cx); s.replace(t.to_string(), window, cx); }); }).unwrap(); cx.read(|cx| ws.read(cx).run_known(&p, cx)) };
    assert_eq!(cx.read(|cx| ws.read(cx).run_known(&p, cx)), (true, false), "read at first");
    let at = body.find("1;").unwrap(); for i in 0..5 { assert_eq!(key(cx, at + i, "2"), (true, false), "key {i}"); }
    let at = body.find("one").unwrap() + 5; assert!(!key(cx, at, "x").0, "a test's name"); for _ in 0..3 { later(cx, h, 500); } assert_eq!(cx.read(|cx| ws.read(cx).run_known(&p, cx)), (true, false), "read again");
    assert!(!key(cx, body.find("    let").unwrap(), "\n").0, "a new line");
}

/// A commit while a file is compared: it is compared once more by itself, without anything drawn.
#[gpui_kit::test]
fn a_commit_during_a_comparison_is_seen(cx: &mut TestAppContext) {
    let (h, ws, path, root) = gx_open(cx, "during", "f.ts", "one\ntwo\n", true); for _ in 0..3 { later(cx, h, 400); }
    typed(cx, h, &ws, &path, 0, "new "); for _ in 0..3 { later(cx, h, 400); } assert_eq!(cx.read(|cx| ws.read(cx).gx_hunks(&path)).len(), 1);
    cx.update(|cx| ws.update(cx, |w, cx| { w.gx_refresh(&path, cx); w.gx_git_changed(); })); assert!(!cx.read(|cx| ws.read(cx).gx_settled(&path)));
    cx.run_until_parked(); assert!(cx.read(|cx| ws.read(cx).gx_settled(&path))); assert_eq!(cx.read(|cx| ws.read(cx).gx_hunks(&path)).len(), 1); let _ = std::fs::remove_dir_all(root);
}

/// A save of only what was typed that finds an older text in the state file saves everything in the same step.
#[gpui_kit::test]
fn an_older_text_leaves_the_state_file_at_once(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(serde_json::json!([]), serde_json::json!({}))); for _ in 0..4 { later(cx, h, 1000); }
    let saver = cx.read(|cx| ws.read(cx).saver.clone()); saver.lock().unwrap().older_texts();
    cx.update(|cx| ws.update(cx, |w, _| { assert!(!w.chat.dirty); w.chat.drafts.insert("s".into(), "newer".into()); w.chat.typed.insert("s".into()); }));
    cx.executor().advance_clock(Duration::from_millis(1000)); cx.run_until_parked();
    let s = saver.lock().unwrap(); assert!(!s.has_older_texts()); assert_eq!(s.drafts().get("s").map(String::as_str), Some("newer"));
}
