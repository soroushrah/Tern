//! (0.18.2) The suggestion list, parameter help and what an engine draws in the editor, with real keys and a stand-in
//! engine that answers what each test says (core/lsp.rs `fake`, answers.json).
use crate::ui::shell::Workspace;
use crate::uitests::*;
use crate::uitests_open::click_abs;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use serde_json::{json, Value};

pub(crate) struct Ed { pub h: AnyWindowHandle, pub ws: Entity<Workspace>, pub path: String, pub dir: std::path::PathBuf, pub root: String }
pub(crate) fn edit_at(a: u32, b: u32, t: &str) -> Value { json!({"range": {"start": {"line": 0, "character": a}, "end": {"line": 0, "character": b}}, "newText": t}) }
/// A project with one open file and the stand-in engine, which answers `answers`; `caps`: what it says it can do.
pub(crate) fn ed_with(cx: &mut TestAppContext, name: &str, file: &str, text: &str, caps: Value, answers: Value) -> Ed {
    let (mut st, root) = lsp_proj(&format!("sg-{name}"), &[(file, text)]); st["settings"]["autoSave"] = json!(false);
    let (h, ws) = open(cx, st); let bin = with_fake_lsp(cx, &ws, &format!("sg-{name}")); let dir = bin.parent().unwrap().to_path_buf();
    let mut a = answers; a["caps"] = caps; std::fs::write(dir.join("answers.json"), a.to_string()).unwrap();
    let path = format!("{root}/{file}");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&path, window, cx))).unwrap(); frame(cx, h);
    let e = Ed { h, ws, path, dir, root };
    e.wait(cx, "the engine has the file", |e, _| e.log("textDocument/didOpen") > 0); caret_to(cx, h, &e.ws, &e.path, text.len()); e
}
impl Ed {
    pub fn log(&self, m: &str) -> usize { self.asked(m).len() }
    /// What the engine was sent of one kind.
    pub fn asked(&self, m: &str) -> Vec<Value> { std::fs::read_to_string(self.dir.join("log")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| v["m"] == m).collect() }
    pub fn wait(&self, cx: &mut TestAppContext, what: &str, f: impl Fn(&Ed, &mut TestAppContext) -> bool) {
        let t = std::time::Instant::now();
        while !f(self, cx) { assert!(t.elapsed().as_secs() < 20, "{what}: not in 20 s; the text is {:?}", self.text(cx)); std::thread::sleep(std::time::Duration::from_millis(10)); cx.executor().advance_clock(std::time::Duration::from_millis(50)); cx.run_until_parked(); frame(cx, self.h); }
    }
    pub fn text(&self, cx: &mut TestAppContext) -> String { ed(cx, &self.ws, &self.path) }
    pub fn typed(&self, cx: &mut TestAppContext, t: &str) { for c in t.chars() { input(cx, self.h, &c.to_string()); frame(cx, self.h); } }
    pub fn press(&self, cx: &mut TestAppContext, k: &str) { press(cx, self.h, k); }
    /// The list is there with its engines' answers (Tern's snippets are in it before: Enter would take one of those).
    pub fn ready(&self, cx: &mut TestAppContext) -> bool { cx.read(|cx| self.ws.read(cx).sug.list.as_ref().is_some_and(|l| l.shown() && l.answered())) }
    pub fn open(&self, cx: &mut TestAppContext) -> bool { cx.read(|cx| self.ws.read(cx).sug.list.as_ref().is_some_and(|l| l.shown())) }
}
const COMP: &str = "textDocument/completion";
fn caps() -> Value { json!({"completionProvider": {"triggerCharacters": [".", "("], "resolveProvider": true}}) }

/// The failure this list was made for: asked after `os.`, `pa` typed since, and accepting ate `os.` or added a second word.
#[gpui_kit::test]
fn accepting_path_after_os_pa_gives_os_path(cx: &mut TestAppContext) {
    let e = ed_with(cx, "ospa", "a.py", "import os\n", caps(), json!({COMP: [{"label": "path", "sortText": "1", "textEdit": {"range": {"start": {"line": 1, "character": 3}, "end": {"line": 1, "character": 3}}, "newText": "path"}}, {"label": "pardir", "sortText": "2"}, {"label": "getcwd", "sortText": "3"}]}));
    e.typed(cx, "os."); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.typed(cx, "pa"); e.press(cx, "enter");
    assert_eq!(e.text(cx), "import os\nos.path");
    e.typed(cx, "\nos."); e.wait(cx, "the list again", |e, cx| e.ready(cx)); e.typed(cx, "par"); e.press(cx, "tab");
    assert_eq!(e.text(cx), "import os\nos.path\nos.pardir");
}
/// A slow engine's answer for `os.p` comes when `os.pat` stands there; and one for another word is never accepted.
#[gpui_kit::test]
fn an_old_list_never_puts_an_old_edit_in(cx: &mut TestAppContext) {
    let e = ed_with(cx, "old", "a.py", "import os\n", caps(), json!({COMP: {"wait": 0.6, "value": [{"label": "path", "textEdit": {"range": {"start": {"line": 1, "character": 3}, "end": {"line": 1, "character": 3}}, "newText": "path"}}]}}));
    e.typed(cx, "os."); e.typed(cx, "pat"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "enter");
    assert_eq!(e.text(cx), "import os\nos.path");
    // the answer for `os.` comes after the line went on: nothing opens for it, Enter is a new line
    e.typed(cx, "\nos."); let n = e.log(&format!("ask:{COMP}")); e.wait(cx, "asked", |e, _| e.log(&format!("ask:{COMP}")) > n || n > 1); e.typed(cx, "x = 1"); std::thread::sleep(std::time::Duration::from_millis(900)); for _ in 0..4 { cx.executor().advance_clock(std::time::Duration::from_millis(200)); cx.run_until_parked(); frame(cx, e.h); }
    e.press(cx, "enter"); assert_eq!(e.text(cx), "import os\nos.path\nos.x = 1\n");
}

impl Ed {
    fn list<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&crate::ui::suggestui::List) -> R) -> R { cx.read(|cx| f(self.ws.read(cx).sug.list.as_ref().expect("a list"))) }
    fn cursors(&self, cx: &mut TestAppContext) -> Vec<std::ops::Range<usize>> { cx.read(|cx| self.ws.read(cx).editors.docs[&self.path].state.read(cx).selections().into_iter().map(|x| x.0).collect()) }
    fn put_cursors(&self, cx: &mut TestAppContext, at: &[usize]) { let at: Vec<_> = at.iter().map(|o| (*o..*o, false)).collect(); let st = cx.read(|cx| self.ws.read(cx).editors.docs[&self.path].state.clone()); cx.update_window(self.h, |_, _, cx| st.update(cx, |s, cx| s.set_selections(at, cx))).unwrap(); frame(cx, self.h); }
    fn asked_n(&self) -> usize { self.log(&format!("ask:{COMP}")) }
    /// The keys rest for so long (of the app's clock), and what follows from it is drawn.
    fn rest(&self, cx: &mut TestAppContext, ms: u64) { cx.executor().advance_clock(std::time::Duration::from_millis(ms)); cx.run_until_parked(); frame(cx, self.h); }
    fn idle(&self, cx: &mut TestAppContext, ms: u64) { let t = std::time::Instant::now(); while t.elapsed().as_millis() < ms as u128 { std::thread::sleep(std::time::Duration::from_millis(10)); cx.executor().advance_clock(std::time::Duration::from_millis(20)); cx.run_until_parked(); } frame(cx, self.h); }
}
fn import() -> Value { json!([edit_at(0, 0, "from os import path\n")]) }

/// A suggestion with its import and a call's fields: all in with one key, all back with one ⌘Z, all in again with ⌘⇧Z.
#[gpui_kit::test]
fn one_undo_takes_back_a_suggestion_with_its_import(cx: &mut TestAppContext) {
    let e = ed_with(cx, "undo", "a.py", "x = 1\n", caps(), json!({COMP: [{"label": "joinpath", "kind": 3, "insertTextFormat": 2, "insertText": "joinpath(${1:a}, ${2:b})$0", "additionalTextEdits": import()}]}));
    e.typed(cx, "joi"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "enter");
    let whole = "from os import path\nx = 1\njoinpath(a, b)"; let at = whole.find("a, b").unwrap();
    assert_eq!((e.text(cx).as_str(), e.cursors(cx)), (whole, vec![at..at + 1]), "the first field is chosen");
    e.press(cx, "cmd-z"); assert_eq!((e.text(cx).as_str(), e.cursors(cx)), ("x = 1\njoi", vec![9..9]), "one undo: the text and the cursor as before");
    e.press(cx, "cmd-shift-z"); assert_eq!(e.text(cx), whole, "one redo");
    e.press(cx, "cmd-z"); e.press(cx, "cmd-z"); assert_eq!(e.text(cx), "x = 1\n", "what was typed before it is its own step");
    // a field typed over: the typing is taken back first, then all of it
    for _ in 0..2 { e.press(cx, "cmd-shift-z"); } let at = whole.find("a, b").unwrap(); let st = cx.read(|cx| e.ws.read(cx).editors.docs[&e.path].state.clone()); cx.update_window(e.h, |_, _, cx| st.update(cx, |s, cx| s.set_selected_range(at..at + 1, cx))).unwrap(); e.typed(cx, "one"); assert!(e.text(cx).ends_with("joinpath(one, b)"));
    for _ in 0..2 { e.press(cx, "cmd-z"); } assert_eq!(e.text(cx), whole); e.press(cx, "cmd-z"); assert_eq!(e.text(cx), "x = 1\njoi");
}
/// Several cursors: each gets the row in place of its own word, one import, one undo.
#[gpui_kit::test]
fn every_cursor_gets_the_suggestion(cx: &mut TestAppContext) {
    let e = ed_with(cx, "cursors", "a.py", "a = \nb = \n", caps(), json!({COMP: [{"label": "path", "insertTextFormat": 2, "insertText": "path($1)$0", "additionalTextEdits": import()}]}));
    e.put_cursors(cx, &[4, 9]); e.typed(cx, "pa"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "enter");
    assert_eq!(e.text(cx), "from os import path\na = path()\nb = path()\n");
    assert_eq!(e.cursors(cx), [29..29, 40..40], "in the brackets of both"); e.typed(cx, "7");
    assert_eq!(e.text(cx), "from os import path\na = path(7)\nb = path(7)\n");
    e.press(cx, "cmd-z"); e.press(cx, "cmd-z"); assert_eq!((e.text(cx).as_str(), e.cursors(cx)), ("a = pa\nb = pa\n", vec![6..6, 13..13]));
}
/// A complete answer is filtered here; an incomplete one, and a new word, are asked for again.
#[gpui_kit::test]
fn an_engine_is_asked_again_only_when_it_left_some_out(cx: &mut TestAppContext) {
    let e = ed_with(cx, "again", "a.py", "\n", caps(), json!({COMP: {"in": [[{"label": "alpha"}, {"label": "alert"}], {"isIncomplete": true, "items": [{"label": "beta"}]}, {"isIncomplete": true, "items": [{"label": "bed"}]}, [{"label": "beer"}]]}}));
    e.typed(cx, "a"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.typed(cx, "lp"); assert_eq!((e.list(cx, |l| l.labels()), e.asked_n()), (vec!["alpha".to_string()], 1));
    e.press(cx, "backspace"); assert_eq!((e.list(cx, |l| l.labels()), e.asked_n()), (vec!["alert".to_string(), "alpha".to_string()], 1), "taken back: filtered again");
    e.press(cx, "escape"); assert!(!e.open(cx)); e.typed(cx, "p"); e.idle(cx, 150); assert!(!e.open(cx) && e.asked_n() == 1, "closed by Esc: not for this word again");
    e.typed(cx, " b"); e.wait(cx, "a new word", |e, cx| e.ready(cx) && e.list(cx, |l| l.labels()) == ["beta"]); e.typed(cx, "e"); e.wait(cx, "asked again", |e, cx| e.asked_n() == 3 && e.list(cx, |l| l.labels()) == ["bed"]);
    let last = e.asked(&format!("ask:{COMP}")); assert_eq!((&last[1]["params"]["context"]["triggerKind"], &last[2]["params"]["context"]["triggerKind"]), (&json!(1), &json!(3)));
    e.typed(cx, "e"); e.wait(cx, "and again", |e, cx| e.asked_n() == 4 && e.list(cx, |l| l.labels()) == ["beer"]);
    // the cursor goes elsewhere: closed
    e.press(cx, "home"); assert!(!e.open(cx));
}
/// What an engine tells only when asked (its text, its import): beside the row, and put in with it, also when it comes later.
#[gpui_kit::test]
fn a_late_import_goes_in_with_its_suggestion(cx: &mut TestAppContext) {
    let e = ed_with(cx, "late", "a.py", "\n", caps(), json!({COMP: [{"label": "path", "data": 5}], "completionItem/resolve": {"wait": 0.4, "value": {"label": "path", "documentation": {"kind": "markdown", "value": "Joins **names**."}, "additionalTextEdits": import()}}}));
    e.typed(cx, "pa"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "enter"); assert_eq!(e.text(cx), "\npath", "never waits for it");
    e.wait(cx, "the import", |e, cx| e.text(cx) == "from os import path\n\npath"); assert_eq!(e.cursors(cx), [25..25]);
    e.press(cx, "cmd-z"); assert_eq!(e.text(cx), "\npa", "still one act");
    e.press(cx, "cmd-a"); e.typed(cx, "p"); e.wait(cx, "its text", |_, _| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("sg-doc")));
    e.press(cx, "enter"); assert_eq!(e.text(cx), "from os import path\npath", "known by now: at once");
    assert!(e.asked("ask:completionItem/resolve").iter().all(|x| x["params"]["data"] == 5), "its own item goes back to it");
}
/// (0.18.2) The chosen row's text is asked for and drawn once the keys rest, not with each one: typing, taking a letter back and a held
/// arrow cost only the rows; and those stay where they are when it comes, also when it is drawn in the list, over the line too.
#[gpui_kit::test]
fn a_suggestions_text_waits_until_typing_rests(cx: &mut TestAppContext) {
    let doc = |m: &str| json!({"label": m, "documentation": {"kind": "markdown", "value": format!("What **{m}** does.")}});
    let e = ed_with(cx, "rests", "a.py", &"\n".repeat(80), caps(), json!({COMP: [{"label": "path", "detail": "a detail of its own that the list gives at once"}, doc("patch"), {"label": "pathlib"}], "completionItem/resolve": doc("path")}));
    let asked = |e: &Ed| e.log("ask:completionItem/resolve"); let at = |n: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(n).copied());
    let shown = |e: &Ed, cx: &mut TestAppContext| { clear_probes(); frame(cx, e.h); at("sg-doc").is_some() };
    e.typed(cx, "p"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "escape"); e.press(cx, "backspace"); e.idle(cx, 150); let had = asked(&e);
    e.typed(cx, "\np");
    for (i, k) in ["a", "t", "backspace", "t", "down", "down", "up", "up"].into_iter().enumerate() { e.rest(cx, 150); assert!(!shown(&e, cx) && asked(&e) == had, "nothing of it before {k}"); if i > 0 { assert!(e.open(cx)); } if k.len() == 1 { e.typed(cx, k); } else { e.press(cx, k); } }
    e.rest(cx, 150); assert_eq!((shown(&e, cx), asked(&e) - had, e.ready(cx), e.open(cx)), (false, 0, true, true));
    e.rest(cx, 60); assert!(shown(&e, cx), "the keys rest"); e.wait(cx, "asked for", |e, _| asked(e) == had + 1);
    e.press(cx, "down"); assert!(!shown(&e, cx), "another row: it waits again"); e.press(cx, "escape");
    // beside it, in it and over the line: the rows stay
    let mut ways = std::collections::HashSet::new();
    for (w, hgt) in [(1440., 900.), (640., 700.), (640., 420.)] {
        cx.simulate_window_resize(e.h, gpui_kit::size(gpui_kit::px(w), gpui_kit::px(hgt))); frame(cx, e.h); e.press(cx, "cmd-up");
        for _ in 0..12 {
            e.typed(cx, "\np"); e.wait(cx, "the list", |e, cx| e.ready(cx)); assert!(!shown(&e, cx)); let was: Vec<_> = (0..3).map(|i| at(&format!("sg-{i}")).unwrap()).collect(); e.rest(cx, 200); assert!(shown(&e, cx) || w < 1000., "{w}x{hgt}");
            let now: Vec<_> = (0..3).map(|i| at(&format!("sg-{i}")).unwrap()).collect(); assert_eq!(was, now, "{w}x{hgt}: the rows stay");
            if let Some(d) = at("sg-doc") { ways.insert((d.left() > now[0].right() || d.right() < now[0].left(), d.top() > now[0].top())); }
            e.press(cx, "escape"); e.press(cx, "backspace"); for _ in 0..2 { e.press(cx, "down"); }
        }
    }
    assert!(ways.len() >= 3, "beside, under the rows and over them: {ways:?}");
}
/// (0.18.2) Enter before the row's text was asked for: the name is in at once, and the call's brackets and its import a moment later, in
/// the same act; not when something else was done meanwhile.
#[gpui_kit::test]
fn enter_before_the_rows_text_still_brings_brackets_and_import(cx: &mut TestAppContext) {
    let put = json!({"label": "join_all", "insertText": "join_all(${1:a}, ${2:b})$0", "insertTextFormat": 2, "additionalTextEdits": import()});
    let e = ed_with(cx, "early", "a.py", "x = 1\n", caps(), json!({COMP: [{"label": "join_all", "kind": 3}], "completionItem/resolve": {"wait": 0.3, "value": put}}));
    let whole = "from os import path\nx = 1\njoin_all(a, b)"; let go = |e: &Ed, cx: &mut TestAppContext| { let had = e.log("ask:completionItem/resolve"); e.typed(cx, "jo"); e.wait(cx, "the list", |e, cx| e.ready(cx)); cx.update_window(e.h, |_, _, cx| e.ws.update(cx, |w, _| w.sug.list.as_mut().unwrap().forget())).unwrap(); let n = e.log("ask:completionItem/resolve"); e.press(cx, "enter"); assert_eq!((e.text(cx).lines().last().unwrap(), n), ("join_all", had), "the name at once"); };
    go(&e, cx); e.wait(cx, "all of it", |e, cx| e.text(cx) == whole); let at = whole.find("a, b").unwrap(); assert_eq!(e.cursors(cx), [at..at + 1], "its first place"); e.idle(cx, 100);
    e.press(cx, "cmd-z"); assert_eq!((e.text(cx).as_str(), e.cursors(cx)), ("x = 1\njo", vec![8..8]), "one act"); e.press(cx, "cmd-shift-z"); assert_eq!(e.text(cx), whole); e.press(cx, "cmd-z"); for _ in 0..2 { e.press(cx, "backspace"); }
    // typed on, or gone elsewhere: no brackets in what is there now
    go(&e, cx); e.typed(cx, " "); e.idle(cx, 600); assert_eq!(e.text(cx), "from os import path\nx = 1\njoin_all "); for _ in 0..9 { e.press(cx, "backspace"); }
    go(&e, cx); e.press(cx, "home"); e.idle(cx, 600); assert!(e.text(cx).ends_with("x = 1\njoin_all"), "{:?}", e.text(cx)); for _ in 0..8 { e.press(cx, "delete"); }
    // several cursors, and brackets that are there
    let n = e.text(cx).len(); e.typed(cx, "\n"); e.put_cursors(cx, &[n, n + 1]); e.typed(cx, "jo"); e.wait(cx, "the list", |e, cx| e.ready(cx)); cx.update_window(e.h, |_, _, cx| e.ws.update(cx, |w, _| w.sug.list.as_mut().unwrap().forget())).unwrap(); e.press(cx, "enter");
    e.wait(cx, "both", |e, cx| e.text(cx).ends_with("\njoin_all(a, b)\njoin_all(a, b)"));
    // TypeScript's: the row's detail says that it is a function
    let e = ed_with(cx, "early2", "a.tsx", "\n", caps(), json!({COMP: [{"label": "addAll", "kind": 6}], "completionItem/resolve": {"wait": 0.2, "value": {"label": "addAll", "kind": 6, "detail": "(alias) const addAll: (a: number, b?: number) => number\nimport addAll"}}}));
    let mut line = |cx: &mut TestAppContext, t: &str| { let had = e.text(cx).len(); e.typed(cx, t); e.wait(cx, "the list", |e, cx| e.ready(cx)); cx.update_window(e.h, |_, _, cx| e.ws.update(cx, |w, _| w.sug.list.as_mut().unwrap().forget())).unwrap(); e.press(cx, "enter"); e.idle(cx, 500); let got = e.text(cx)[had..].to_string(); e.press(cx, "cmd-down"); e.typed(cx, "\n"); got };
    assert_eq!(line(cx, "add"), "addAll(a)"); assert_eq!(line(cx, "typeof add"), "typeof addAll"); assert_eq!(line(cx, "x = <add"), "x = <addAll");
}
/// (0.18.2) Imports that come later: each accepted row gets its own, a row that was taken back gets none, and text that changed above
/// them (also in the middle of what was a character's place) leaves them out.
#[gpui_kit::test]
fn every_late_import_belongs_to_its_suggestion(cx: &mut TestAppContext) {
    let told = |m: &str| json!({"later": 0.7, "value": {"additionalTextEdits": [edit_at(0, 0, &format!("import {m}\n"))]}});
    let e = ed_with(cx, "late2", "a.py", "\n", caps(), json!({COMP: [{"label": "alpha"}, {"label": "beta"}], "completionItem/resolve": {"in": [told("a"), told("a"), told("b"), told("b")]}}));
    let resolved = |e: &Ed| e.log("ask:completionItem/resolve");
    e.typed(cx, "a"); e.wait(cx, "the list", |e, cx| e.ready(cx) && resolved(e) == 1); e.press(cx, "enter"); e.wait(cx, "its import is asked for", |e, _| resolved(e) == 2);
    e.typed(cx, "\nb"); e.wait(cx, "the next list", |e, cx| e.ready(cx) && resolved(e) == 3); e.press(cx, "enter"); assert_eq!(e.text(cx), "\nalpha\nbeta", "neither is there yet");
    e.wait(cx, "both", |e, cx| { let t = e.text(cx); t.contains("import a\n") && t.contains("import b\n") }); assert!(e.text(cx).ends_with("\n\nalpha\nbeta"), "{:?}", e.text(cx));
    let n = e.text(cx).len(); assert_eq!(e.cursors(cx), [n..n]);
    for _ in 0..2 { e.press(cx, "cmd-z"); } assert!(e.text(cx).starts_with("\nalpha\n"), "the imports are taken back: {:?}", e.text(cx));
    // taken back before its import came: none
    let e = ed_with(cx, "late3", "a.py", "abc\n", caps(), json!({COMP: [{"label": "alpha"}], "completionItem/resolve": told("a")}));
    e.typed(cx, "al"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "enter"); assert_eq!(e.text(cx), "abc\nalpha"); e.press(cx, "cmd-z"); assert_eq!(e.text(cx), "abc\nal"); e.idle(cx, 1100); assert_eq!(e.text(cx), "abc\nal");
    // the text above it changed: what was the line's start is inside a character now
    e.typed(cx, "p"); e.wait(cx, "the list again", |e, cx| e.ready(cx)); let st = cx.read(|cx| e.ws.read(cx).editors.docs[&e.path].state.clone());
    e.typed(cx, "ha "); e.typed(cx, "al"); e.wait(cx, "a new list", |e, cx| e.ready(cx)); cx.update_window(e.h, |_, _, cx| e.ws.update(cx, |w, _| w.sug.list.as_mut().unwrap().forget())).unwrap(); e.press(cx, "enter");
    cx.update_window(e.h, |_, _, cx| st.update(cx, |s, cx| s.set_selected_range(3..3, cx))).unwrap(); e.typed(cx, "é"); e.idle(cx, 1100); assert_eq!(e.text(cx), "abcé\nalpha alpha");
}
/// (0.18.2) An engine that could not answer is asked again with the next key, a few times; then it has peace for this word.
#[gpui_kit::test]
fn an_engine_that_failed_is_asked_again(cx: &mut TestAppContext) {
    let e = ed_with(cx, "fails", "a.py", "\n", caps(), json!({COMP: {"in": [{"fail": "busy"}, [{"label": "alpha"}], {"fail": "broken"}]}}));
    e.typed(cx, "a"); e.wait(cx, "asked", |e, _| e.asked_n() == 1); e.idle(cx, 150); e.typed(cx, "l"); e.wait(cx, "the list", |e, cx| e.ready(cx)); assert_eq!(e.list(cx, |l| l.labels()), ["alpha"]);
    assert_eq!(e.asked(&format!("ask:{COMP}"))[1]["params"]["context"]["triggerKind"], 1); e.press(cx, "escape");
    e.typed(cx, " bcdefghij"); e.idle(cx, 150); for c in ["k", "l", "m", "n", "o"] { e.typed(cx, c); e.idle(cx, 150); } assert!(e.asked_n() > 3 && e.asked_n() <= 5, "{} questions", e.asked_n());
}
/// (0.18.2) Several cursors, the one typed at after others, on its line too: the list goes on with every key, and Esc closes it for the word.
#[gpui_kit::test]
fn the_list_stays_while_several_cursors_type(cx: &mut TestAppContext) {
    let all = json!({COMP: [{"label": "path"}, {"label": "pardir"}]});
    for (name, text, at, done) in [("lines", "a = \nb = \nc = \n", vec![9, 4, 14], "a = path\nb = path\nc = path\n"), ("line", "f(, , )\n", vec![4, 2, 6], "f(path, path, path)\n")] {
        let e = ed_with(cx, &format!("stays-{name}"), "a.py", text, caps(), all.clone()); e.put_cursors(cx, &at);
        e.typed(cx, "p"); e.wait(cx, "the list", |e, cx| e.ready(cx)); for c in ["a", "t"] { e.typed(cx, c); assert!(e.open(cx), "{name}: closed at {c}"); }
        e.idle(cx, 150); assert_eq!((e.asked_n(), e.list(cx, |l| l.labels())), (1, vec!["path".to_string()]), "{name}"); e.press(cx, "backspace"); assert_eq!((e.asked_n(), e.list(cx, |l| l.labels().len())), (1, 2), "{name}");
        e.typed(cx, "t"); e.press(cx, "enter"); assert_eq!(e.text(cx), done);
        let e = ed_with(cx, &format!("quiet-{name}"), "a.py", text, caps(), all.clone()); e.put_cursors(cx, &at);
        e.typed(cx, "p"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "escape"); e.put_cursors(cx, &{ let mut s = at.clone(); s.sort(); at.iter().map(|o| o + 1 + s.iter().position(|x| x == o).unwrap()).collect::<Vec<_>>() }); e.typed(cx, "at"); e.idle(cx, 150); assert!(!e.open(cx) && e.asked_n() == 1, "{name}: Esc closed it for this word");
    }
}
/// (0.18.2) Esc in another place than the editor is not for the Go to that waits there.
#[gpui_kit::test]
fn esc_elsewhere_is_not_for_the_editor(cx: &mut TestAppContext) {
    let e = ed_with(cx, "esc", "a.py", "far()\n", json!({}), json!({DEF: {"wait": 1.0, "value": null}})); e.cmd_click(cx, 1); e.wait(cx, "the card", |e, cx| e.say(cx).is_some());
    cx.update_window(e.h, |_, window, cx| window.blur(cx)).unwrap(); e.press(cx, "escape"); assert!(e.say(cx).is_some(), "it goes on");
    let st = cx.read(|cx| e.ws.read(cx).editors.docs[&e.path].state.clone()); cx.update_window(e.h, |_, window, cx| { let f = gpui_kit::Focusable::focus_handle(st.read(cx), cx); window.focus(&f, cx); }).unwrap(); e.press(cx, "escape"); assert!(e.say(cx).is_none(), "in the editor it is called off");
}
/// (0.18.2) A quick fix that changed several open files says so, and one Undo takes all of it back.
#[gpui_kit::test]
fn a_fix_in_several_open_files_has_an_undo(cx: &mut TestAppContext) {
    let e = ed_with(cx, "fix2", "a.py", "old\n", json!({}), json!({})); let two = format!("{}/b.py", e.root); std::fs::write(&two, "old\n").unwrap();
    cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| w.open_file(&two, window, cx))).unwrap(); frame(cx, e.h);
    let uri = |p: &str| crate::core::lsp::uri_of(p); let edit = json!({"changes": {uri(&e.path): [edit_at(0, 3, "new")], uri(&two): [edit_at(0, 3, "new")]}});
    cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| w.apply_workspace_edit(&edit, window, cx))).unwrap(); frame(cx, e.h);
    assert_eq!((e.text(cx).as_str(), ed(cx, &e.ws, &two).as_str(), e.toast(cx).as_str()), ("new\n", "new\n", "Changed (2 places)"));
    click(cx, e.h, "toast-undo"); e.wait(cx, "both back", |e, cx| e.text(cx) == "old\n" && ed(cx, &e.ws, &two) == "old\n");
}
/// (0.18.2) TypeScript: a constant that is a function, and a function that is imported, get their brackets like any other function;
/// not in an import, as a tag, or where it is only named.
#[gpui_kit::test]
fn a_constant_that_is_a_function_gets_its_brackets(cx: &mut TestAppContext) {
    let e = ed_with(cx, "arrow", "a.tsx", "\n", caps(), json!({COMP: [{"label": "addAll", "kind": 6}], "completionItem/resolve": {"label": "addAll", "kind": 6, "detail": "(alias) const addAll: (a: number, b?: number) => number\nimport addAll"}}));
    let mut n = 0; let mut put = |cx: &mut TestAppContext, line: &str| { let had = e.text(cx).len(); e.typed(cx, line); n += 1; e.wait(cx, "asked about it", |e, cx| e.ready(cx) && e.log("ask:completionItem/resolve") >= n); e.idle(cx, 150); e.press(cx, "enter"); let t = e.text(cx); e.press(cx, "cmd-down"); e.typed(cx, "\n"); t[had..].to_string() };
    assert_eq!(put(cx, "add"), "addAll(a)"); assert_eq!(put(cx, "typeof add"), "typeof addAll"); assert_eq!(put(cx, "x = <add"), "x = <addAll");
}
/// Thousands of rows: only those in view are built, the arrows reach the last one, a tap accepts; and a narrow window has all of it inside.
#[gpui_kit::test]
fn a_long_list_builds_its_view_and_works_by_touch(cx: &mut TestAppContext) {
    let all: Vec<Value> = (0..5000).map(|i| json!({"label": format!("name{i:04}"), "detail": "some_module.with_a_name"})).collect();
    let e = ed_with(cx, "long", "a.py", &"\n".repeat(80), caps(), json!({COMP: all}));
    e.typed(cx, "n"); e.wait(cx, "the list", |e, cx| e.ready(cx)); assert_eq!(e.list(cx, |l| l.rows.len()), 5000);
    clear_probes(); crate::ui::kit::LONG_ROWS.with(|c| c.set(0)); frame(cx, e.h);
    let built = crate::ui::kit::LONG_ROWS.with(|c| c.get()); assert!(built > 0 && built < 100, "{built} rows built for some frames of 10");
    e.press(cx, "up"); assert_eq!(e.list(cx, |l| l.sel), 4999); e.press(cx, "down"); e.press(cx, "pagedown"); assert_eq!(e.list(cx, |l| l.sel), 9); e.press(cx, "down"); e.press(cx, "down");
    clear_probes(); frame(cx, e.h); let at = |n: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(n).copied());
    assert!(at("sg-11").is_some() && at("sg-0").is_none(), "scrolled to the chosen row");
    cx.simulate_window_resize(e.h, gpui_kit::size(gpui_kit::px(800.), gpui_kit::px(700.))); frame(cx, e.h); clear_probes(); frame(cx, e.h);
    let b = at("sg-10").expect("in a narrow window too"); assert!(b.left() >= gpui_kit::px(0.) && b.right() <= gpui_kit::px(800.) && b.top() >= gpui_kit::px(0.) && b.bottom() <= gpui_kit::px(700.), "{b:?}");
    click(cx, e.h, "sg-10"); assert_eq!(e.text(cx).trim_start(), "name0010");
}
/// (0.18.2) The chosen row's text is inside the window at every line and size, and never over the line being typed.
#[gpui_kit::test]
fn a_suggestions_text_stays_inside_the_window(cx: &mut TestAppContext) {
    let doc = (0..40).map(|i| format!("line {i} of what it does")).collect::<Vec<_>>().join("\n\n");
    let e = ed_with(cx, "inside", "a.py", &"\n".repeat(80), caps(), json!({COMP: [{"label": "path", "documentation": {"kind": "markdown", "value": doc}}]}));
    let at = |n: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(n).copied()); let mut seen = 0;
    for (w, hgt) in [(800., 500.), (1000., 640.), (1440., 900.)] {
        cx.simulate_window_resize(e.h, gpui_kit::size(gpui_kit::px(w), gpui_kit::px(hgt))); frame(cx, e.h);
        e.press(cx, "cmd-up");
        for _ in 0..12 {
            e.typed(cx, "p"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.rest(cx, 200); clear_probes(); frame(cx, e.h);
            let list = at("sg-list").expect("the list"); let line = cx.update_window(e.h, |_, _, cx| { let st = e.ws.read(cx).editors.docs.values().next().unwrap().state.clone(); let c = st.read(cx).cursor(); st.read(cx).range_to_bounds(&(c..c)).unwrap() }).unwrap();
            for b in [Some(list), at("sg-doc")].into_iter().flatten() {
                assert!(b.left() >= gpui_kit::px(0.) && b.right() <= gpui_kit::px(w) && b.top() >= gpui_kit::px(0.) && b.bottom() <= gpui_kit::px(hgt), "{w}x{hgt}: {b:?}");
                assert!(b.bottom() <= line.top() + gpui_kit::px(1.) || b.top() >= line.bottom() - gpui_kit::px(1.), "{w}x{hgt}: {b:?} is over the line {line:?}");
            }
            if at("sg-doc").is_some_and(|b| b.size.height >= gpui_kit::px(50.)) { seen += 1; }
            e.press(cx, "escape"); e.press(cx, "backspace"); for _ in 0..3 { e.press(cx, "down"); }
        }
    }
    assert_eq!(seen, 36, "shown every time");
}
/// Settings: nothing opens while typing; ⌃Space opens it always, and says when there is nothing.
#[gpui_kit::test]
fn suggestions_while_typing_can_be_off(cx: &mut TestAppContext) {
    let e = ed_with(cx, "off", "a.py", "\n", caps(), json!({COMP: {"in": [[{"label": "alpha"}], []]}}));
    cx.update(|cx| e.ws.update(cx, |w, _| w.saved.settings.suggest_typing = false));
    e.typed(cx, "a"); e.idle(cx, 200); assert!(!e.open(cx) && e.asked_n() == 0);
    let ask = |cx: &mut TestAppContext| { cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| w.run_keymap_action("CodeCompletion", window, cx))).unwrap(); frame(cx, e.h); };
    ask(cx); e.wait(cx, "by hand", |e, cx| e.ready(cx)); e.press(cx, "enter"); assert_eq!(e.text(cx), "\nalpha");
    e.typed(cx, " "); ask(cx); e.wait(cx, "said", |e, cx| cx.read(|cx| e.ws.read(cx).toast.clone()).is_some_and(|t| t.contains("No suggestions"))); assert!(cx.read(|cx| e.ws.read(cx).sug.list.is_none()));
}
/// A call accepted in a field of a call: Tab goes through its fields, then on in the one around it.
#[gpui_kit::test]
fn a_snippet_in_a_snippet_comes_back_to_it(cx: &mut TestAppContext) {
    let e = ed_with(cx, "nested", "a.py", "\n", caps(), json!({COMP: [{"label": "outer", "insertTextFormat": 2, "insertText": "outer(${1:a}, ${2:b})$0"}, {"label": "inner", "insertTextFormat": 2, "insertText": "inner(${1:c}, ${2:d})$0"}]}));
    e.typed(cx, "out"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "tab"); e.typed(cx, "inn"); e.wait(cx, "the list in it", |e, cx| e.ready(cx)); e.press(cx, "tab"); assert_eq!(e.text(cx), "\nouter(inner(c, d), b)");
    e.typed(cx, "1"); e.press(cx, "tab"); e.typed(cx, "2"); e.press(cx, "tab"); e.press(cx, "tab"); e.typed(cx, "3"); assert_eq!(e.text(cx), "\nouter(inner(1, 2), 3)");
    e.press(cx, "tab"); e.typed(cx, ";"); assert_eq!(e.text(cx), "\nouter(inner(1, 2), 3);"); assert!(cx.read(|cx| e.ws.read(cx).gx.snip.session.is_none()));
}

/// An engine that says a call's brackets only when asked about the row (TypeScript's): they are in, and `)` typed at the call's end goes over the one there.
#[gpui_kit::test]
fn a_calls_brackets_are_never_doubled(cx: &mut TestAppContext) {
    let e = ed_with(cx, "over", "a.py", "\n", caps(), json!({COMP: [{"label": "join_all", "kind": 3}], "completionItem/resolve": {"label": "join_all", "insertText": "join_all(${1:a})$0", "insertTextFormat": 2}}));
    e.typed(cx, "jo"); e.wait(cx, "asked about it", |e, cx| e.ready(cx) && e.log("ask:completionItem/resolve") > 0); e.idle(cx, 150); e.press(cx, "enter"); assert_eq!(e.text(cx), "\njoin_all(a)");
    e.press(cx, "1"); e.press(cx, "shift-)"); e.typed(cx, ";"); assert_eq!(e.text(cx), "\njoin_all(1);");
    // the brackets are there already: only the name
    e.press(cx, "home"); e.typed(cx, "x(2)"); for _ in 0..3 { e.press(cx, "left"); } e.press(cx, "backspace"); e.typed(cx, "jo"); e.wait(cx, "again", |e, cx| e.ready(cx)); e.idle(cx, 150); e.press(cx, "enter"); assert_eq!(e.text(cx), "\njoin_all(2)join_all(1);");
}

const SIG: &str = "textDocument/signatureHelp";
impl Ed {
    /// What parameter help shows: the call and its marked argument.
    fn par(&self, cx: &mut TestAppContext) -> Option<(String, Option<String>)> { cx.read(|cx| self.ws.read(cx).par.now.as_ref().and_then(|p| p.said())) }
    fn par_is(&self, cx: &mut TestAppContext, arg: Option<&str>) { self.wait(cx, &format!("the argument {arg:?}"), |e, cx| e.par(cx).is_some_and(|p| p.1.as_deref() == arg)); }
}
fn at(n: &str) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> { crate::ui::kit::PROBES.with(|p| p.borrow().get(n).copied()) }
fn sig(arg: usize) -> Value { json!({"signatures": [{"label": "join(a: str, *more: str) -> str", "documentation": "Joins names.", "parameters": [{"label": "a: str", "documentation": "The first."}, {"label": "*more: str"}]}], "activeSignature": 0, "activeParameter": arg}) }
/// `new Collection()`: an engine that does not say in its list whether a call takes something is asked, and only then the cursor goes
/// between the brackets; `)` steps over the one that is there, and a person who typed on is left alone.
#[gpui_kit::test]
fn the_cursor_goes_into_a_call_that_takes_something(cx: &mut TestAppContext) {
    let item = |n: &str| json!({"label": n, "kind": 7, "insertText": format!("{n}()$0"), "insertTextFormat": 2}); let caps = json!({"completionProvider": {"triggerCharacters": ["."]}, "signatureHelpProvider": {"triggerCharacters": ["("]}});
    let none = json!({"signatures": [{"label": "Plain()", "parameters": []}], "activeSignature": 0}); let e = ed_with(cx, "stepin", "a.py", "", caps, json!({COMP: [item("Basket"), item("Plain")], SIG: {"in": [sig(0), sig(0), none.clone(), none.clone(), none]}}));
    e.typed(cx, "Bas"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "enter"); e.wait(cx, "its arguments", |e, cx| e.par(cx).is_some()); e.typed(cx, "x)"); e.typed(cx, ";\n"); assert_eq!(e.text(cx), "Basket(x);\n");
    e.typed(cx, "Pla"); e.wait(cx, "the list", |e, cx| e.ready(cx)); let n = e.log(&format!("ask:{SIG}")); e.press(cx, "enter"); e.wait(cx, "asked", |e, _| e.log(&format!("ask:{SIG}")) > n); e.idle(cx, 100); e.typed(cx, ";"); assert_eq!(e.text(cx), "Basket(x);\nPlain();");
}
/// Opens after `(`, marks the argument you are at, is over the line, and goes when the call ends. Letters ask nothing.
#[gpui_kit::test]
fn parameter_help_opens_by_itself_and_follows_the_argument(cx: &mut TestAppContext) {
    let e = ed_with(cx, "par", "a.py", &"\n".repeat(12), json!({"signatureHelpProvider": {"triggerCharacters": ["(", ","]}}), json!({SIG: {"in": [sig(0), sig(1), sig(0)]}}));
    e.typed(cx, "join("); e.par_is(cx, Some("a: str")); let n = || e.log(&format!("ask:{SIG}"));
    let ask = &e.asked(&format!("ask:{SIG}"))[0]; assert_eq!((&ask["params"]["context"]["triggerKind"], &ask["params"]["context"]["triggerCharacter"]), (&json!(2), &json!("(")));
    clear_probes(); frame(cx, e.h); let (b, line) = (at("par").expect("on screen"), cx.read(|cx| { let s = e.ws.read(cx).editors.docs[&e.path].state.read(cx); s.range_to_bounds(&(s.cursor()..s.cursor())).unwrap() })); assert!(b.bottom() <= line.top() && b.bottom() > line.top() - gpui_kit::px(8.), "over the line: {b:?} {line:?}");
    e.typed(cx, "ab"); e.idle(cx, 150); assert_eq!(n(), 1, "letters ask nothing"); e.typed(cx, ","); e.par_is(cx, Some("*more: str")); assert_eq!(n(), 2);
    // back to the first argument with the arrows: asked once they rest
    for _ in 0..2 { e.press(cx, "left"); } e.wait(cx, "asked again", |_, _| n() >= 3); e.par_is(cx, Some("a: str"));
    e.press(cx, "end"); e.typed(cx, ")"); assert!(e.par(cx).is_none(), "the call is written: {}", e.text(cx));
    // Esc closes it, and it stays closed for that call's letters; by hand it opens again
    e.typed(cx, "\njoin("); e.wait(cx, "again", |e, cx| e.par(cx).is_some()); e.press(cx, "escape"); assert!(e.par(cx).is_none()); e.typed(cx, "a"); e.idle(cx, 150); assert!(e.par(cx).is_none());
    cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| w.run_keymap_action("ParameterInfo", window, cx))).unwrap(); e.wait(cx, "by hand", |e, cx| e.par(cx).is_some());
}
/// Off in Settings: only by hand. A sign that is no call asks nothing.
#[gpui_kit::test]
fn parameter_help_can_be_off(cx: &mut TestAppContext) {
    let e = ed_with(cx, "paroff", "a.py", "\n", json!({"signatureHelpProvider": {"triggerCharacters": ["("]}, "hoverProvider": true}), json!({SIG: {"in": [sig(0), null]}, "textDocument/hover": {"contents": {"kind": "markdown", "value": "**join** joins"}}}));
    cx.update(|cx| e.ws.update(cx, |w, _| w.saved.settings.param_help = false)); e.typed(cx, "join(a"); e.idle(cx, 150); assert!(e.par(cx).is_none() && e.log(&format!("ask:{SIG}")) == 0);
    let run = |cx: &mut TestAppContext, id: &str| { cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| w.run_keymap_action(id, window, cx))).unwrap(); frame(cx, e.h); };
    run(cx, "ParameterInfo"); e.wait(cx, "by hand", |e, cx| e.par(cx).is_some()); e.press(cx, "escape");
    run(cx, "ParameterInfo"); e.wait(cx, "said", |e, cx| cx.read(|cx| e.ws.read(cx).toast.clone()).is_some_and(|t| t.contains("No call here")));
    // a name's documentation, in the same box: gone with the next key
    run(cx, "QuickJavaDoc"); e.wait(cx, "its text", |e, cx| e.par(cx).is_some_and(|p| p.0 == "**join** joins")); e.typed(cx, "x"); assert!(e.par(cx).is_none());
}
/// A call from the list says what it takes at once; several forms are gone through by touch, and the chosen one stays.
#[gpui_kit::test]
fn an_accepted_call_shows_its_forms(cx: &mut TestAppContext) {
    let two = |a: usize| json!({"signatures": [{"label": "f(a)", "parameters": [{"label": "a"}]}, {"label": "f(b, c)", "parameters": [{"label": "b"}, {"label": "c"}]}], "activeSignature": 0, "activeParameter": a});
    let e = ed_with(cx, "forms", "a.py", &"\n".repeat(12), json!({"signatureHelpProvider": {"triggerCharacters": ["(", ","]}, "completionProvider": {"triggerCharacters": ["."]}}), json!({SIG: {"in": [two(0), two(1)]}, COMP: [{"label": "f", "kind": 3, "insertTextFormat": 2, "insertText": "f($1)$0"}]}));
    e.typed(cx, "f"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "enter"); e.wait(cx, "the call", |e, cx| e.par(cx).is_some_and(|p| p.0 == "f(a)"));
    frame(cx, e.h); click(cx, e.h, "par-next"); assert_eq!(e.par(cx).unwrap(), ("f(b, c)".to_string(), Some("b".to_string()))); assert_eq!(e.text(cx).trim(), "f()");
    e.typed(cx, "1,"); e.par_is(cx, Some("c")); assert_eq!(e.par(cx).unwrap().0, "f(b, c)", "the chosen form stays");
    e.typed(cx, ")"); assert!(e.par(cx).is_none() && e.text(cx).trim() == "f(1,)", "over the bracket that came with it");
}
/// An accepted call whose arguments are fields to fill in is asked about at the field's start: at its end an engine may see no call.
#[gpui_kit::test]
fn a_call_with_fields_says_what_it_takes(cx: &mut TestAppContext) {
    let e = ed_with(cx, "fields", "a.py", "", json!({"signatureHelpProvider": {"triggerCharacters": ["(", ","]}, "completionProvider": {"triggerCharacters": ["."]}}), json!({SIG: {"in": [sig(0), sig(0)]}, COMP: [{"label": "join", "kind": 3, "insertTextFormat": 2, "insertText": "join(${1:a str}, ${2:more})$0"}]}));
    e.typed(cx, "j"); e.wait(cx, "the list", |e, cx| e.ready(cx)); e.press(cx, "enter"); e.wait(cx, "the call", |e, cx| e.par(cx).is_some()); assert_eq!(e.text(cx).trim(), "join(a str, more)");
    assert_eq!(e.asked(&format!("ask:{SIG}")).last().unwrap()["params"]["position"]["character"], 5);
}

impl Ed {
    /// The coloured names, and the marked ones (true: written there).
    fn sem(&self, cx: &mut TestAppContext) -> (Vec<(String, crate::core::semantic::Kind)>, Vec<(std::ops::Range<usize>, bool)>) { let t = self.text(cx); let (c, s) = cx.read(|cx| self.ws.read(cx).sem_now(&self.path, cx)); (c.into_iter().map(|(r, k)| (t[r].to_string(), k)).collect(), s) }
}
/// Names get their colours by meaning; while you type they move with the text, and are asked for once, when you pause.
#[gpui_kit::test]
fn names_are_coloured_by_what_they_are(cx: &mut TestAppContext) {
    use crate::core::semantic::Kind; const M: &str = "textDocument/semanticTokens/full";
    let legend = json!({"tokenTypes": ["class", "method", "variable"], "tokenModifiers": []});
    let e = ed_with(cx, "sem", "a.py", "x = 1\nA.go(x)\n", json!({"semanticTokensProvider": {"legend": legend, "full": true}}), json!({M: {"in": [{"data": [0, 0, 1, 2, 0, 1, 0, 1, 0, 0, 0, 2, 2, 1, 0]}, {"data": [1, 0, 1, 2, 0, 1, 0, 1, 0, 0, 0, 2, 2, 1, 0]}]}}));
    let want = |k: &[(&str, Kind)]| k.iter().map(|x| (x.0.to_string(), x.1)).collect::<Vec<_>>(); let all = want(&[("x", Kind::Plain), ("A", Kind::Type), ("go", Kind::Function)]);
    e.wait(cx, "the colours", |e, cx| e.sem(cx).0 == all); let n = || e.log(&format!("ask:{M}")); let before = n();
    caret_to(cx, e.h, &e.ws, &e.path, 0); e.typed(cx, "abc"); e.press(cx, "enter"); assert_eq!((e.sem(cx).0, n()), (all.clone(), before), "they moved with the text, nothing asked while typing");
    e.wait(cx, "asked once more", |_, _| n() == before + 1); e.idle(cx, 300); assert_eq!((e.sem(cx).0, n()), (all, before + 1));
}
/// The name the cursor rests on is marked everywhere in the file, writes apart; gone when the cursor leaves or the text changes.
#[gpui_kit::test]
fn the_same_name_is_marked_where_the_cursor_rests(cx: &mut TestAppContext) {
    const M: &str = "textDocument/documentHighlight"; let r = |l: u32, a: u32, k: u32| json!({"range": {"start": {"line": l, "character": a}, "end": {"line": l, "character": a + 2}}, "kind": k});
    let e = ed_with(cx, "same", "a.py", "ab = 1\nf(ab)\n\n", json!({"documentHighlightProvider": true}), json!({M: [r(1, 2, 2), r(0, 0, 3)]}));
    caret_to(cx, e.h, &e.ws, &e.path, 1); let marks = vec![(0..2, true), (9..11, false)]; e.wait(cx, "the marks", |e, cx| e.sem(cx).1 == marks); let n = || e.log(&format!("ask:{M}")); assert_eq!(n(), 1);
    e.press(cx, "right"); e.idle(cx, 300); assert_eq!((e.sem(cx).1, n()), (marks.clone(), 1), "still on it"); e.press(cx, "right"); assert!(e.sem(cx).1.is_empty(), "left it");
    caret_to(cx, e.h, &e.ws, &e.path, 10); e.wait(cx, "marked again", |e, cx| e.sem(cx).1 == marks); e.typed(cx, "c"); assert!(e.sem(cx).1.is_empty(), "another name now");
}
/// What a type is made of and what is made of it, in the tree Call Hierarchy has; an engine without it says so.
#[gpui_kit::test]
fn a_types_hierarchy_opens_both_ways(cx: &mut TestAppContext) {
    let e = ed_with(cx, "types", "a.py", "class Dog: pass\n", json!({"typeHierarchyProvider": true}), json!({}));
    let ty = |n: &str, l: u32| json!({"name": n, "kind": 5, "uri": crate::core::lsp::uri_of(&e.path), "range": edit_at(0, 1, "")["range"], "selectionRange": {"start": {"line": l, "character": 0}, "end": {"line": l, "character": 1}}});
    std::fs::write(e.dir.join("answers.json"), json!({"textDocument/prepareTypeHierarchy": [ty("Dog", 0)], "typeHierarchy/subtypes": {"in": [[ty("Puppy", 1)], []]}, "typeHierarchy/supertypes": [ty("Animal", 0)]}).to_string()).unwrap();
    caret_to(cx, e.h, &e.ws, &e.path, 7); cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| w.run_keymap_action("TypeHierarchy", window, cx))).unwrap();
    let names = |cx: &mut TestAppContext| cx.read(|cx| e.ws.read(cx).lang.calls.as_ref().map(|c| c.rows.iter().map(|r| r.item["name"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>()).unwrap_or_default());
    e.wait(cx, "what is made of it", |_, cx| names(cx) == ["Dog", "Puppy"]); click(cx, e.h, "ch-outgoing"); e.wait(cx, "what it is made of", |_, cx| names(cx) == ["Dog", "Animal"]);
    click(cx, e.h, "ch-row-1"); assert!(cx.read(|cx| e.ws.read(cx).overlay.is_none()));
}
/// Search Everywhere has the engine's names after Tern's own, each place once, and a chosen row stays the chosen one.
#[gpui_kit::test]
fn the_engines_symbols_are_in_search(cx: &mut TestAppContext) {
    const M: &str = "workspace/symbol"; let e = ed_with(cx, "wsym", "a.py", "class Widget:\n    pass\n", json!({"workspaceSymbolProvider": true}), json!({}));
    let sym = |n: &str, k: u32, p: &str, l: u32| json!({"name": n, "kind": k, "containerName": "Widget", "location": {"uri": crate::core::lsp::uri_of(p), "range": {"start": {"line": l, "character": 0}, "end": {"line": l, "character": 1}}}});
    std::fs::write(e.dir.join("answers.json"), json!({M: [sym("Widget", 5, &e.path, 0), sym("widget_size", 8, &e.path, 1), sym("WidgetLib", 5, "/lib/w.py", 4)]}).to_string()).unwrap();
    cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| w.run_keymap_action("SearchEverywhere", window, cx))).unwrap(); frame(cx, e.h); e.typed(cx, "Widget");
    let rows = |cx: &mut TestAppContext| cx.read(|cx| e.ws.read(cx).overlay.as_ref().unwrap().sr.rows.iter().map(|r| (r.title.clone(), r.sub.clone())).collect::<Vec<_>>());
    let row = |a: &str, b: &str| (a.to_string(), b.to_string()); let want = [row("Widget", "class · a.py:1"), row("widget_size", "property in Widget · a.py:2"), row("WidgetLib", "class in Widget · /lib/w.py:5")];
    e.wait(cx, "all of them", |_, cx| rows(cx) == want); assert_eq!(e.log(&format!("ask:{M}")), 1, "asked once, when typing paused");
    cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| { w.overlay.as_mut().unwrap().tab = "classes".into(); w.search_start(cx); let _ = window; })).unwrap(); e.wait(cx, "only types", |_, cx| rows(cx).iter().map(|r| r.0.as_str()).eq(["Widget", "WidgetLib"]));
    cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| { w.overlay.as_mut().unwrap().tab = "symbols".into(); w.search_start(cx); let _ = window; })).unwrap(); e.wait(cx, "only the others", |_, cx| rows(cx).iter().map(|r| r.0.as_str()).eq(["widget_size"]));
}

const DEF: &str = "textDocument/definition";
impl Ed {
    fn say(&self, cx: &mut TestAppContext) -> Option<String> { cx.read(|cx| self.ws.read(cx).go_said()) }
    fn toast(&self, cx: &mut TestAppContext) -> String { cx.read(|cx| self.ws.read(cx).toast.clone()).map(|t| t.to_string()).unwrap_or_default() }
    fn cmd_click(&self, cx: &mut TestAppContext, at: usize) {
        let p = cx.read(|cx| { let s = self.ws.read(cx).editors.docs[&self.path].state.read(cx); let b = s.range_to_bounds(&(at..at + 1)).expect("shown"); gpui_kit::point(b.origin.x + b.size.width / 2., b.origin.y + b.size.height / 2.) });
        click_abs(cx, self.h, p, gpui_kit::MouseButton::Left, gpui_kit::Modifiers { platform: true, ..Default::default() });
    }
    fn row(&self, cx: &mut TestAppContext) -> usize { caret_line(cx, &self.ws, &self.path) as usize }
    fn engine(&self, cx: &mut TestAppContext) -> std::sync::Arc<crate::core::lsp::Server> { cx.read(|cx| self.ws.read(cx).lsp.server_of(&self.path)).unwrap() }
}
/// ⌘-click with no rest on the name first, and an engine that takes its time: the card says so, and the place opens with the answer.
#[gpui_kit::test]
fn a_cmd_click_waits_for_its_answer(cx: &mut TestAppContext) {
    let text = "def far(): pass\n\n\nfar()\nx = 1\n"; let place = |e: &Ed| json!([{"uri": crate::core::lsp::uri_of(&e.path), "range": edit_at(4, 7, "")["range"]}]);
    let e = ed_with(cx, "wait", "a.py", text, json!({}), json!({})); let answers = |v: Value| std::fs::write(e.dir.join("answers.json"), v.to_string()).unwrap(); let at = text.find("far()\nx").unwrap() + 1;
    answers(json!({DEF: {"wait": 0.8, "value": place(&e)}})); e.cmd_click(cx, at); assert_eq!(e.row(cx), 3); e.wait(cx, "the card", |e, cx| e.say(cx).is_some_and(|s| s.starts_with("Looking for"))); frame(cx, e.h); assert!(at_probe("go-card") && at_probe("go-stop"));
    e.wait(cx, "there", |e, cx| e.row(cx) == 0); assert!(e.say(cx).is_none());
    cx.update_window(e.h, |_, window, cx| e.ws.update(cx, |w, cx| w.run_keymap_action("Back", window, cx))).unwrap(); frame(cx, e.h); assert_eq!(e.row(cx), 3, "Back: where it was clicked");
    // called off: Esc, Cancel, typing on. The answer that comes then moves nothing
    // (what the pointer already found with ⌘ goes at once: not here)
    let off = |cx: &mut TestAppContext, how: &dyn Fn(&mut TestAppContext)| { cx.read(|cx| *e.ws.read(cx).go.seen.lock().unwrap() = None); e.cmd_click(cx, at); e.wait(cx, "the card again", |e, cx| e.say(cx).is_some()); frame(cx, e.h); how(cx); assert!(e.say(cx).is_none()); e.idle(cx, 900); assert_ne!(e.row(cx), 0); };
    off(cx, &|cx| e.press(cx, "escape")); off(cx, &|cx| click(cx, e.h, "go-stop")); off(cx, &|cx| e.typed(cx, "z"));
}
fn at_probe(n: &str) -> bool { at(n).is_some() }
/// While the engine reads the project the card says how far it is and the click goes on waiting; names that are only equal are never its answer.
#[gpui_kit::test]
fn a_click_waits_while_the_project_is_read(cx: &mut TestAppContext) {
    let text = "far()\n\n\ndef far(): pass\n"; let e = ed_with(cx, "reads", "a.py", text, json!({}), json!({DEF: null}));
    let say = |cx: &mut TestAppContext, v: Value| e.engine(cx).notify("test/send", json!({"method": "$/progress", "params": {"token": "t", "value": v}}));
    say(cx, json!({"kind": "begin", "title": "Indexing", "percentage": 38})); e.wait(cx, "it reads", |e, cx| cx.read(|cx| { let w = e.ws.read(cx); w.lsp.reading(&e.root, &e.path).is_some() }));
    e.cmd_click(cx, 1); e.wait(cx, "how far it is", |e, cx| e.say(cx).is_some_and(|s| s.contains("Reading project") && s.contains("38"))); assert_eq!(e.row(cx), 0);
    std::fs::write(e.dir.join("answers.json"), json!({DEF: [{"uri": crate::core::lsp::uri_of(&e.path), "range": {"start": {"line": 3, "character": 4}, "end": {"line": 3, "character": 7}}}]}).to_string()).unwrap(); say(cx, json!({"kind": "end"}));
    e.wait(cx, "there, by itself", |e, cx| e.row(cx) == 3); assert_eq!(e.toast(cx), "");
    // read, and the engine knows nothing: the same name, said to be only that
    std::fs::write(e.dir.join("answers.json"), json!({DEF: null}).to_string()).unwrap(); e.cmd_click(cx, 1); e.wait(cx, "by name", |e, cx| e.row(cx) == 3); assert_eq!(e.toast(cx), "Found by its name only");
}
/// (0.18.2) What the menu bar offers is looked at when something changed, not every second; and a helper that stops, or can do more later, is seen.
#[gpui_kit::test]
fn the_menus_are_looked_at_only_after_a_change(cx: &mut TestAppContext) {
    let e = ed_with(cx, "looks", "a.py", "x = 1\n", json!({"implementationProvider": false}), json!({}));
    let off = || crate::ui::gotoui::OFF.lock().unwrap().contains(&"GotoImplementation"); let looks = |cx: &mut TestAppContext| cx.read(|cx| e.ws.read(cx).go.looks);
    let secs = |cx: &mut TestAppContext, n: usize| for _ in 0..n { std::thread::sleep(std::time::Duration::from_millis(20)); cx.executor().advance_clock(std::time::Duration::from_secs(1)); cx.run_until_parked(); };
    e.wait(cx, "not offered", |_, _| off()); e.wait(cx, "it is read", |e, cx| cx.read(|cx| e.ws.read(cx).lsp.reading(&e.root, &e.path).is_none())); secs(cx, 5); let n = looks(cx); assert!(n > 0); secs(cx, 30); assert_eq!(looks(cx), n, "nothing changed: not looked at");
    // it can do it from now on
    e.engine(cx).notify("test/send", json!({"id": 77, "method": "client/registerCapability", "params": {"registrations": [{"id": "1", "method": "textDocument/implementation", "registerOptions": {}}]}})); e.wait(cx, "offered", |_, _| !off());
    secs(cx, 5); let n = looks(cx); secs(cx, 10); assert_eq!(looks(cx), n);
    // it is stopped from the window
    cx.update_window(e.h, |_, _, cx| e.ws.update(cx, |w, _| w.lsp.stop_root(None))).unwrap(); secs(cx, 1); assert!(looks(cx) > n, "a helper went");
}
/// What the file's engine cannot do is not in the menus and not in Find Action; an engine that is not up yet hides nothing.
#[gpui_kit::test]
fn what_an_engine_cannot_do_is_not_offered(cx: &mut TestAppContext) {
    let e = ed_with(cx, "offers", "a.py", "x = 1\n", json!({"typeHierarchyProvider": false, "typeDefinitionProvider": false, "implementationProvider": true}), json!({}));
    e.wait(cx, "it says what it can", |e, cx| cx.read(|cx| !e.ws.read(cx).offers("GotoTypeDeclaration", &e.path)));
    let rows = |cx: &mut TestAppContext, q: &str| cx.read(|cx| e.ws.read(cx).action_rows_pub(q).into_iter().filter(|r| r.kind == "action").map(|r| r.title).collect::<Vec<_>>());
    assert!(!rows(cx, "Hierarchy").contains(&"Type Hierarchy".to_string()) && rows(cx, "Hierarchy").contains(&"Call Hierarchy".to_string()) && rows(cx, "Implementation").contains(&"Go to Implementation".to_string()));
    cx.read(|cx| { let w = e.ws.read(cx); assert!(w.offers("GotoDeclaration", &e.path) && !w.offers("GotoTypeDeclaration", "/x/plain.txt") && w.offers("GotoTypeDeclaration", &format!("{}/other.go", e.root))); });
}
