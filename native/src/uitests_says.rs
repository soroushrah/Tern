//! (0.18.2) What an engine says and asks reaches the person, and their answer the engine; a move whose imports were not changed
//! says so; golangci-lint after a save. With a stand-in engine (core/lsp.rs `fake`).
use crate::uitests::*;
use crate::uitests_suggest::{ed_with, Ed};
use gpui_kit::{AppContext, TestAppContext};
use serde_json::{json, Value};

fn shown(n: &str) -> bool { crate::ui::kit::PROBES.with(|p| p.borrow().contains_key(n)) }
impl Ed {
    /// The engine sends this to Tern.
    fn says(&self, cx: &mut TestAppContext, v: Value) { let s = cx.read(|cx| self.ws.read(cx).lsp.server_of(&self.path)).unwrap(); s.notify("test/send", v); }
    fn answer(&self, id: u64) -> Option<Value> { std::fs::read_to_string(self.dir.join("log")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| Some(v["reply"].clone()).filter(|r| r["id"] == id)).next_back() }
    fn end(self, cx: &mut TestAppContext) { cx.update(|cx| self.ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(&self.dir); let _ = std::fs::remove_dir_all(&self.root); }
}
fn message(level: u8, text: &str) -> Value { json!({"jsonrpc": "2.0", "method": "window/showMessage", "params": {"type": level, "message": text}}) }

/// A question shows its choices and the engine gets the one that was tapped; an error shows once however often it is said, and both
/// stay in the helpers' menu; a question that is closed is answered as closed.
#[gpui_kit::test]
fn an_engines_question_gets_the_persons_answer(cx: &mut TestAppContext) {
    let e = ed_with(cx, "asks", "a.py", "x = 1\n", json!({}), json!({})); let h = e.h;
    let ask = |id: u64, t: &str| json!({"jsonrpc": "2.0", "id": id, "method": "window/showMessageRequest", "params": {"type": 3, "message": t, "actions": [{"title": "Import"}, {"title": "Not this time"}]}});
    e.says(cx, ask(900, "Import the project?")); e.wait(cx, "the card", |_, cx| { clear_probes(); frame(cx, h); shown("say-choice-1") }); assert!(e.answer(900).is_none(), "nobody answered for the person");
    click(cx, h, "say-choice-1"); e.wait(cx, "the answer", |e, _| e.answer(900).is_some()); assert_eq!(e.answer(900).unwrap()["result"], json!({"title": "Not this time"}));
    clear_probes(); frame(cx, h); assert!(!shown("say-card"));
    e.says(cx, ask(901, "Again?")); e.wait(cx, "the card", |_, cx| { clear_probes(); frame(cx, h); shown("say-close") }); click(cx, h, "say-close"); e.wait(cx, "closed", |e, _| e.answer(901).is_some()); assert!(e.answer(901).unwrap()["result"].is_null());
    for _ in 0..3 { e.says(cx, message(1, "No interpreter found")); } e.wait(cx, "the error", |_, cx| { clear_probes(); frame(cx, h); shown("say-card") }); assert!(!shown("say-more") && !shown("say-choice-0"), "said once");
    click(cx, h, "say-close"); clear_probes(); frame(cx, h); assert!(!shown("say-card"));
    // a plain word is the short message
    e.says(cx, message(3, "Ready")); e.wait(cx, "the word", |e, cx| cx.read(|cx| e.ws.read(cx).toast.as_ref().is_some_and(|t| t.ends_with(": Ready")))); clear_probes(); frame(cx, h); assert!(!shown("say-card"));
    click(cx, h, "st-lsp"); clear_probes(); frame(cx, h); assert!(shown("lh-said-0") && shown("lh-said-3"), "all of it in the menu");
    e.end(cx);
}
/// The engine that changes the imports does not answer in time: the file is moved, that is said, and Undo puts it back.
#[gpui_kit::test]
fn a_move_without_its_import_changes_says_so(cx: &mut TestAppContext) {
    let e = ed_with(cx, "late", "a.py", "x = 1\n", json!({"workspace": {"fileOperations": {"willRename": {"filters": [{"pattern": {"glob": "**/*.py"}}]}}}}), json!({"workspace/willRenameFiles": {"wait": 2.5, "value": null}}));
    let to = format!("{}/b.py", e.root); let (from, t2) = (e.path.clone(), to.clone());
    cx.update(|cx| e.ws.update(cx, |w, cx| { w.lsp.move_ms.store(300, std::sync::atomic::Ordering::Relaxed); w.move_with_helpers(vec![(from, t2)], "Renamed", cx, |_, _| panic!("moved in silence"), |r, _, _| assert!(r.is_ok())); }));
    e.wait(cx, "moved", |_, _| std::path::Path::new(&to).is_file()); let toast = |e: &Ed, cx: &mut TestAppContext| cx.read(|cx| e.ws.read(cx).toast.clone().unwrap_or_default().to_string());
    e.wait(cx, "said", |e, cx| toast(e, cx).contains("did not answer: check the imports")); assert!(toast(&e, cx).starts_with("Renamed, but ") && toast(&e, cx).ends_with("(1 file)"), "{}", toast(&e, cx));
    clear_probes(); frame(cx, e.h); click(cx, e.h, "toast-undo"); e.wait(cx, "back", |e, _| std::path::Path::new(&e.path).is_file() && !std::path::Path::new(&to).exists());
    e.end(cx);
}
/// A Go file is saved in a project with golangci-lint's config: its problems are in the file and the list, a clean run takes them away,
/// and Settings' "Turn off" too.
#[gpui_kit::test]
fn a_saved_go_file_gets_golangcis_problems(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let e = ed_with(cx, "lint", "a.go", "package a\n", json!({}), json!({})); let bin = std::path::Path::new(&e.root).join(".fakebin");
    std::fs::create_dir_all(&bin).unwrap(); std::fs::write(format!("{}/.golangci.yml", e.root), "version: \"2\"\n").unwrap(); std::fs::write(format!("{}/go.mod", e.root), "module a\n").unwrap();
    let put = |n: &str, t: &str| { std::fs::write(bin.join(n), format!("#!/bin/sh\n{t}")).unwrap(); std::fs::set_permissions(bin.join(n), std::fs::Permissions::from_mode(0o755)).unwrap(); };
    put("go", ""); let out = std::path::Path::new(&e.dir).join("lint.json"); put("golangci-lint", &format!("[ \"$1\" = version ] && echo 2.16.0 || cat '{}'\n", out.display()));
    // (found as the project's own Go's neighbour: nothing of this computer's is run)
    crate::core::runtimes::set(&e.root, "go", Some(&bin.join("go").to_string_lossy())).unwrap();
    let count = |e: &Ed, cx: &mut TestAppContext| cx.read(|cx| e.ws.read(cx).lsp.file_diags(&e.path).iter().filter(|d| d.source.as_deref() == Some("revive")).count());
    let issue = json!({"Issues": [{"FromLinter": "revive", "Text": "should have a package comment", "Pos": {"Filename": "a.go", "Line": 1, "Column": 1}}]}).to_string(); let save = |e: &Ed, cx: &mut TestAppContext| { e.typed(cx, "\n"); e.press(cx, "cmd-s"); };
    std::fs::write(&out, &issue).unwrap(); save(&e, cx); e.wait(cx, "its problem", |e, cx| count(e, cx) == 1); assert!(cx.read(|cx| e.ws.read(cx).editors.docs[&e.path].state.read(cx).diagnostics().is_some_and(|d| d.len() >= 1)));
    std::fs::write(&out, "{\"Issues\":[]}").unwrap(); save(&e, cx); e.wait(cx, "clean again", |e, cx| count(e, cx) == 0);
    std::fs::write(&out, &issue).unwrap(); save(&e, cx); e.wait(cx, "its problem again", |e, cx| count(e, cx) == 1);
    cx.update(|cx| e.ws.update(cx, |w, cx| w.set_helper_off(crate::core::golint::GROUP, true, cx))); assert_eq!(count(&e, cx), 0); let _ = crate::core::runtimes::set(&e.root, "go", None);
    e.end(cx);
}
/// golangci-lint looks at the saved file: what is typed while it runs moves its problems, and one in the typed text waits for the
/// next save.
#[gpui_kit::test]
fn problems_of_a_slow_run_are_at_the_text_of_now(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let e = ed_with(cx, "lintslow", "a.go", "package a\n\nfunc one() {}\nfunc two() {}\n", json!({}), json!({})); let bin = std::path::Path::new(&e.root).join(".fakebin"); std::fs::create_dir_all(&bin).unwrap(); std::fs::write(format!("{}/.golangci.yml", e.root), "version: \"2\"\n").unwrap(); std::fs::write(format!("{}/go.mod", e.root), "module a\n").unwrap();
    let put = |n: &str, t: &str| { std::fs::write(bin.join(n), format!("#!/bin/sh\n{t}")).unwrap(); std::fs::set_permissions(bin.join(n), std::fs::Permissions::from_mode(0o755)).unwrap(); };
    let issue = |t: &str, l: u32| json!({"FromLinter": "revive", "Text": t, "Pos": {"Filename": "a.go", "Line": l, "Column": 6}}); let said = std::path::Path::new(&e.dir).join("lint.json"); std::fs::write(&said, json!({"Issues": [issue("one", 3), issue("two", 4)]}).to_string()).unwrap();
    put("go", ""); put("golangci-lint", &format!("[ \"$1\" = version ] && echo 2.16.0 || cat '{}'\n", said.display())); crate::core::runtimes::set(&e.root, "go", Some(&bin.join("go").to_string_lossy())).unwrap();
    // (typed before its answer is taken in)
    let run = |cx: &mut TestAppContext, was: &str, new: &str| { let (from, new) = (e.text(cx).find(was).unwrap(), new.to_string()); let to = from + was.len(); cx.update_window(e.h, |_, window, cx| { e.ws.update(cx, |w, cx| w.go_lint(&e.root, &e.path, cx)); let st = e.ws.read(cx).editors.docs[&e.path].state.clone(); st.update(cx, |s, cx| { s.set_selected_range(from..to, cx); s.replace(new, window, cx); }); }).unwrap(); };
    let marked = |e: &Ed, cx: &mut TestAppContext| cx.read(|cx| { let w = e.ws.read(cx); let t = w.editors.docs[&e.path].state.read(cx).text().clone(); w.lsp.file_diags(&e.path).iter().filter(|d| d.source.as_deref() == Some("revive")).map(|d| (d.message.clone(), t.to_string().lines().nth(d.range.start.line as usize).unwrap()[d.range.start.character as usize..d.range.end.character as usize].to_string())).collect::<Vec<_>>() });
    let pair = |s: &str| (s.to_string(), s.to_string()); run(cx, "package a\n", "package a\n\n// more\n"); e.wait(cx, "moved", |e, cx| !marked(e, cx).is_empty()); assert_eq!(marked(&e, cx), [pair("one"), pair("two")]);
    std::fs::write(&said, json!({"Issues": [issue("one", 5), issue("two", 6)]}).to_string()).unwrap(); e.press(cx, "cmd-s"); run(cx, "one", "once"); e.wait(cx, "only the other", |e, cx| marked(e, cx) == [pair("two")]); let _ = crate::core::runtimes::set(&e.root, "go", None);
    e.end(cx);
}
/// The marks under a problem stay at their words while the file is typed in, also when the engine is slow; the same answer again
/// draws nothing, and a new one draws the editor and the status bar, not the window.
#[gpui_kit::test]
fn problems_stay_at_their_words_while_typing(cx: &mut TestAppContext) {
    let e = ed_with(cx, "marks", "a.py", "a = 1\nwrong\n", json!({}), json!({}));
    let d = |from: u32| json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": crate::core::lsp::uri_of(&e.path), "diagnostics": [{"range": {"start": {"line": 1, "character": from}, "end": {"line": 1, "character": from + 5}}, "message": "bad"}]}});
    let marked = |e: &Ed, cx: &mut TestAppContext| cx.read(|cx| { let s = e.ws.read(cx).editors.docs[&e.path].state.read(cx); let t = s.text().to_string(); s.diagnostics().unwrap().range(0..t.len()).map(|x| t[x.range.clone()].to_string()).collect::<Vec<_>>() });
    e.says(cx, d(0)); e.wait(cx, "the mark", |e, cx| marked(e, cx) == ["wrong"]);
    caret_to(cx, e.h, &e.ws, &e.path, 0); e.typed(cx, "x"); assert_eq!(marked(&e, cx), ["wrong"], "a letter in the line above"); e.press(cx, "enter"); assert_eq!(marked(&e, cx), ["wrong"], "a new line above");
    e.press(cx, "cmd-z"); assert_eq!(marked(&e, cx).len(), 1); assert_eq!(cx.read(|cx| e.ws.read(cx).lsp.problem_counts(&e.root)), (1, 0));
    e.end(cx);
}
/// Lines removed on disk above a problem: it moves with its words when the file is shown again.
#[gpui_kit::test]
fn problems_stay_at_their_words_after_a_reload(cx: &mut TestAppContext) {
    let e = ed_with(cx, "marks-disk", "a.py", "a = 1\nb = 2\nc = 3\nwrong\nthe_rest = 1234567890\n", json!({}), json!({}));
    let marked = |e: &Ed, cx: &mut TestAppContext| cx.read(|cx| { let w = e.ws.read(cx); let t = w.editors.docs[&e.path].state.read(cx).text().to_string(); w.lsp.file_diags(&e.path).iter().map(|d| t.lines().nth(d.range.start.line as usize).unwrap_or("").to_string()).collect::<Vec<_>>() });
    e.says(cx, json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": crate::core::lsp::uri_of(&e.path), "diagnostics": [{"range": {"start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 5}}, "message": "bad"}]}})); e.wait(cx, "the mark", |e, cx| marked(e, cx) == ["wrong"]);
    for t in ["a = 1\nwrong\nthe_rest = 1234567890\n", "x = 1\ny = 2\na = 1\nwrong\nthe_rest = 1234567890\n"] { std::thread::sleep(std::time::Duration::from_millis(5)); std::fs::write(&e.path, t).unwrap(); cx.update(|cx| e.ws.update(cx, |w, cx| w.reload_clean(cx))); frame(cx, e.h); assert_eq!(e.text(cx), t); assert_eq!(marked(&e, cx), ["wrong"]); }
    e.end(cx);
}
/// What an engine changes in a file, a few places or a whole reformat, is one ⌘Z, and the cursor stays on its text.
#[gpui_kit::test]
fn one_undo_takes_back_an_engines_edits(cx: &mut TestAppContext) {
    let text = (0..100).map(|i| format!("a{i} = 1\n")).collect::<String>(); let e = ed_with(cx, "edits", "a.py", &text, json!({}), json!({})); let at = text.find("a50").unwrap(); caret_to(cx, e.h, &e.ws, &e.path, at);
    let edit = |line: usize| lsp_types::TextEdit { range: lsp_types::Range { start: lsp_types::Position { line: line as u32, character: 0 }, end: lsp_types::Position { line: line as u32, character: 1 } }, new_text: format!("name_{line}_") };
    for lines in [vec![3, 40, 41, 70], (0..100).collect::<Vec<_>>()] {
        let list: Vec<_> = lines.iter().map(|l| edit(*l)).collect(); let want = text.lines().enumerate().map(|(i, l)| if lines.contains(&i) { format!("name_{i}_{}\n", &l[1..]) } else { format!("{l}\n") }).collect::<String>();
        let p = e.path.clone(); let n = cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| w.edit_buffer(&p, &list, window, cx))).unwrap(); frame(cx, e.h); assert_eq!((n, e.text(cx)), (lines.len(), want.clone()));
        if lines.len() == 4 { let c = cx.read(|cx| e.ws.read(cx).editors.docs[&e.path].state.read(cx).cursor()); assert!(want[c..].starts_with("a50 ")); }
        e.press(cx, "cmd-z"); assert_eq!(e.text(cx), text, "one undo"); e.press(cx, "cmd-shift-z"); assert_eq!(e.text(cx), want, "one redo"); e.press(cx, "cmd-z"); assert_eq!(e.text(cx), text);
        caret_to(cx, e.h, &e.ws, &e.path, at);
    }
    e.end(cx);
}
