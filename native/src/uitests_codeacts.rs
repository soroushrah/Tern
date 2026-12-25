//! (0.18.2) UI tests of the commands on code (ui/codeacts.rs), with real key presses.
use crate::ui::shell::Workspace;
use crate::uitests::{caret_line, caret_to, click, ed, frame, input, lsp_proj, open, press, wait_for, with_fake_lsp};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use serde_json::json;

fn toast(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String { cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()).unwrap_or_default()) }
fn drawn(cx: &mut TestAppContext, h: AnyWindowHandle, k: &str) -> bool { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); crate::ui::kit::PROBES.with(|p| p.borrow().iter().any(|(n, _)| n.as_str() == k)) }
fn copied(cx: &mut TestAppContext) -> String { cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default()) }
/// A project with these files, the first one open with the keyboard, in the keys of `preset`; `engine`: with the stand-in language server.
struct Made { h: AnyWindowHandle, ws: Entity<Workspace>, root: String, path: String, bin: Option<std::path::PathBuf> }
fn made(cx: &mut TestAppContext, tag: &str, preset: &str, engine: bool, files: &[(&str, &str)]) -> Made {
    let (mut st, root) = lsp_proj(tag, files); let path = format!("{root}/{}", files[0].0); st["settings"]["keymapPreset"] = json!(preset); st["settings"]["autoSave"] = json!(false);
    let (h, ws) = open(cx, st); cx.executor().allow_parking(); let bin = engine.then(|| with_fake_lsp(cx, &ws, tag)); if !engine { cx.update(|cx| ws.update(cx, |w, _| w.lsp.off.store(true, std::sync::atomic::Ordering::Relaxed))); }
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&path, window, cx))).unwrap(); frame(cx, h); frame(cx, h);
    if let Some(b) = &bin { wait_for(cx, h, "the file in the engine", |_| crate::core::lsp::fake::log(b).iter().any(|m| m["m"] == "textDocument/didOpen")); }
    Made { h, ws, root, path, bin }
}
impl Made {
    /// The cursor right after these words.
    fn at(&self, cx: &mut TestAppContext, what: &str) { let t = ed(cx, &self.ws, &self.path); let o = t.find(what).unwrap_or_else(|| panic!("{what}")) + what.len(); caret_to(cx, self.h, &self.ws, &self.path, o); }
    fn text(&self, cx: &mut TestAppContext) -> String { ed(cx, &self.ws, &self.path) }
    /// (the clock goes on: an engine that still reads the project is asked again a moment later)
    fn is(&self, cx: &mut TestAppContext, what: &str, f: impl Fn(&mut TestAppContext) -> bool) { wait_for(cx, self.h, what, |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(200)); f(cx) }); }
    fn overlay(&self, cx: &mut TestAppContext) -> Option<(usize, String)> { cx.read(|cx| self.ws.read(cx).overlay.as_ref().filter(|o| o.fixed).map(|o| (o.hits.len(), o.sr.note.clone().unwrap_or_default()))) }
}
impl Drop for Made { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); if let Some(b) = &self.bin { let _ = std::fs::remove_dir_all(b.parent().unwrap()); } } }
fn turn() -> impl Drop { crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner()) }

const SHOP: &str = "<?php\nclass Shop {\n    public function used() {}\n\n    /** Not called. */\n    public function alone($x) {\n        return $this->alone($x);\n    }\n\n    public function last() {}\n}\n";
/// Safe Delete: used elsewhere, it stays and the places are shown (an engine's, or the same words in a file no engine reads);
/// not used, it goes with its comment, and one Undo brings it back.
#[gpui_kit::test]
fn safe_delete_refuses_what_is_used_and_shows_where(cx: &mut TestAppContext) {
    let _q = turn(); let m = made(cx, "safedel", "classic", true, &[("a.php", SHOP), ("page.html", "<a onclick=\"used()\">x</a>\n")]);
    m.at(cx, "function us"); press(cx, m.h, "ctrl-cmd-backspace"); m.is(cx, "the place", |cx| m.overlay(cx).is_some());
    assert_eq!(m.overlay(cx), Some((1, "The text “used” is in 1 other place".into()))); assert_eq!(m.text(cx), SHOP, "nothing is deleted"); assert!(drawn(cx, m.h, "sr-ask") && drawn(cx, m.h, "sr-note"));
    press(cx, m.h, "escape"); if cx.read(|cx| m.ws.read(cx).overlay.is_some()) { press(cx, m.h, "escape"); }
    // (its own call inside itself is no usage)
    m.at(cx, "function alo"); press(cx, m.h, "ctrl-cmd-backspace"); m.is(cx, "the deletion", |cx| !m.text(cx).contains("alone"));
    assert_eq!(m.text(cx), "<?php\nclass Shop {\n    public function used() {}\n\n    public function last() {}\n}\n"); assert!(toast(cx, &m.ws).contains("“alone” deleted"));
    press(cx, m.h, "cmd-z"); assert_eq!(m.text(cx), SHOP, "one Undo");
    // used: only when the person says so
    m.at(cx, "function us"); press(cx, m.h, "ctrl-cmd-backspace"); m.is(cx, "the place", |cx| m.overlay(cx).is_some()); click(cx, m.h, "sr-ask"); m.is(cx, "the deletion", |cx| !m.text(cx).contains("function used"));
    m.at(cx, "return"); press(cx, m.h, "ctrl-cmd-backspace"); m.is(cx, "a word", |cx| toast(cx, &m.ws) == "Put the cursor on a name where it is declared");
}
#[gpui_kit::test]
fn safe_delete_shows_the_engines_usages(cx: &mut TestAppContext) {
    let _q = turn(); let m = made(cx, "safedel2", "vscode", true, &[("a.php", "<?php\nfunction total() {}\n"), ("b.php", "<?php\ntotal();\ntotal();\n")]); let b = format!("{}/b.php", m.root);
    cx.update_window(m.h, |_, window, cx| m.ws.update(cx, |w, cx| { w.open_file(&b, window, cx); w.open_file(&m.path, window, cx); })).unwrap(); frame(cx, m.h);
    m.is(cx, "both files in the engine", |_| crate::core::lsp::fake::log(m.bin.as_ref().unwrap()).iter().filter(|x| x["m"] == "textDocument/didOpen").count() >= 2);
    m.at(cx, "function to"); press(cx, m.h, "ctrl-cmd-backspace"); m.is(cx, "the places", |cx| m.overlay(cx).is_some()); assert_eq!(m.overlay(cx), Some((2, "“total” is used in 2 places".into()))); assert!(m.text(cx).contains("total"));
}
/// Generate…, Implement…, Extract…: only the engine's actions that do this are in the list, whatever comes first in its answer.
#[gpui_kit::test]
fn each_command_shows_only_its_own_actions(cx: &mut TestAppContext) {
    let _q = turn(); let m = made(cx, "families", "jetbrains-classic", true, &[("a.php", "<?php\n$a = 1 + 2;\n")]); let uri = crate::core::lsp::uri_of(&m.path);
    let act = |title: &str, kind: &str| json!({"title": title, "kind": kind, "edit": {"changes": {uri.clone(): [{"range": {"start": {"line": 0, "character": 5}, "end": {"line": 0, "character": 5}}, "newText": format!(" // {title}")}]}}});
    std::fs::write(m.bin.as_ref().unwrap().with_file_name("answers.json"), json!({"textDocument/codeAction": [act("Import class", "quickfix"), act("Extract method", "refactor.extract"), act("Extract variable", "refactor.extract"), act("Generate constructor", "refactor.rewrite"), act("Implement methods", "quickfix"), act("Inline variable", "refactor.inline")]}).to_string()).unwrap();
    for (key, want) in [("ctrl-n", "Generate constructor"), ("cmd-i", "Implement methods"), ("cmd-o", "Implement methods"), ("cmd-alt-m", "Extract method"), ("cmd-alt-v", "Extract variable"), ("cmd-alt-n", "Inline variable"), ("alt-enter", "Import class")] {
        m.at(cx, "$a = 1"); press(cx, m.h, key);
        // (the list comes from the engine: Enter takes its first row)
        let was = m.text(cx); for _ in 0..200 { std::thread::sleep(std::time::Duration::from_millis(10)); cx.run_until_parked(); frame(cx, m.h); if crate::ui::codeacts::asked().is_some_and(|a| a.found()) { break } } cx.run_until_parked(); frame(cx, m.h);
        press(cx, m.h, "enter"); m.is(cx, want, |cx| m.text(cx) != was); assert!(m.text(cx).starts_with(&format!("<?php // {want}\n")), "{key}: {}", m.text(cx)); press(cx, m.h, "cmd-z"); assert_eq!(m.text(cx), was);
    }
    // it has none of these: said, once
    std::fs::write(m.bin.as_ref().unwrap().with_file_name("answers.json"), json!({"textDocument/codeAction": [act("Import class", "quickfix")]}).to_string()).unwrap();
    m.at(cx, "$a = 1"); press(cx, m.h, "ctrl-n"); m.is(cx, "the word", |cx| toast(cx, &m.ws) == "Nothing to generate here"); press(cx, m.h, "cmd-alt-m"); m.is(cx, "the word", |cx| toast(cx, &m.ws) == "Select the code to extract first");
    // one with a command whose edit is only told when it is chosen (TypeScript's); one that comes to nothing says so
    let late = |title: &str| json!({"title": title, "kind": "refactor.extract", "data": 7, "command": {"title": "", "command": "x.done", "arguments": []}}); let u = crate::core::lsp::uri_of(&m.path);
    let whole = json!({"title": "Extract variable", "kind": "refactor.extract", "command": {"title": "", "command": "editor.action.rename", "arguments": [[u, {"line": 0, "character": 9}]]}, "edit": {"documentChanges": [{"kind": "create", "uri": u, "options": {"ignoreIfExists": true}}, {"textDocument": {"uri": u, "version": null}, "edits": [{"range": {"start": {"line": 0, "character": 5}, "end": {"line": 0, "character": 5}}, "newText": " // Extract variable"}]}]}});
    let set = |a: serde_json::Value, r: serde_json::Value| std::fs::write(m.bin.as_ref().unwrap().with_file_name("answers.json"), json!({"textDocument/codeAction": [a], "codeAction/resolve": r}).to_string()).unwrap();
    let take = |cx: &mut TestAppContext| { m.at(cx, "$a = 1"); press(cx, m.h, "cmd-alt-v"); for _ in 0..200 { std::thread::sleep(std::time::Duration::from_millis(10)); cx.run_until_parked(); frame(cx, m.h); if crate::ui::codeacts::asked().is_some_and(|a| a.found()) { break } } cx.run_until_parked(); frame(cx, m.h); press(cx, m.h, "enter"); };
    set(late("Extract variable"), whole); take(cx); m.is(cx, "the late edit", |cx| m.text(cx).starts_with("<?php // Extract variable\n")); m.is(cx, "its new name", |cx| cx.read(|cx| m.ws.read(cx).overlay.as_ref().is_some_and(|o| o.kind == "rename" && o.input.as_ref().unwrap().read(cx).value() == "Extract"))); press(cx, m.h, "escape"); assert!(m.overlay(cx).is_none() && cx.read(|cx| m.ws.read(cx).overlay.is_none())); press(cx, m.h, "cmd-z"); m.is(cx, "one Undo", |cx| !m.text(cx).contains("Extract variable"));
    // (a box closed with Esc gives the keyboard back to the file)
    m.at(cx, "$a = 1"); press(cx, m.h, "shift-f6"); assert_eq!(cx.read(|cx| m.ws.read(cx).overlay.as_ref().map(|o| o.kind.clone())).as_deref(), Some("rename")); press(cx, m.h, "escape"); input(cx, m.h, "7"); assert!(m.text(cx).contains("$a = 17"), "{}", m.text(cx)); press(cx, m.h, "cmd-z");
    let mut none = late("Extract variable"); none.as_object_mut().unwrap().remove("command"); set(none.clone(), none); take(cx); m.is(cx, "the word", |cx| toast(cx, &m.ws).contains("changed nothing for “Extract variable”"));
    // Move: what the engine cannot move is the file
    press(cx, m.h, "f6"); m.is(cx, "Move to…", |cx| cx.read(|cx| m.ws.read(cx).files.mover.as_ref().is_some_and(|x| x.0 == [m.path.clone()])));
}
/// Go to Super: up through a type that does not have the method, to the one that does; from the type itself, to what it extends.
#[gpui_kit::test]
fn go_to_super_finds_the_method_up_the_types(cx: &mut TestAppContext) {
    let _q = turn(); let m = made(cx, "gosuper", "jetbrains", true, &[("Car.php", "<?php\nclass Car extends Vehicle {\n    public function start() {\n        go();\n    }\n    public function own() {}\n}\n"), ("Vehicle.php", "<?php\nabstract class Vehicle extends Machine {}\n"), ("Machine.php", "<?php\nclass Machine {\n    public function stop() {}\n    public function start() {}\n}\n")]);
    let front = |cx: &mut TestAppContext| cx.read(|cx| m.ws.read(cx).project().and_then(|p| p.active.clone()).unwrap_or_default());
    m.at(cx, "go("); press(cx, m.h, "cmd-u"); let machine = format!("{}/Machine.php", m.root); m.is(cx, "the method above", |cx| front(cx) == machine); assert_eq!(caret_line(cx, &m.ws, &machine), 3);
    cx.update_window(m.h, |_, window, cx| m.ws.update(cx, |w, cx| w.open_file(&m.path, window, cx))).unwrap(); frame(cx, m.h);
    m.at(cx, "function own"); press(cx, m.h, "cmd-u"); m.is(cx, "a word", |cx| toast(cx, &m.ws) == "Nothing above this");
    m.at(cx, "class Ca"); press(cx, m.h, "cmd-u"); let v = format!("{}/Vehicle.php", m.root); m.is(cx, "the type above", |cx| front(cx) == v);
}
/// Complete Statement, Start New Line, Next / Previous Method and Copy Reference need no engine; one Undo each.
#[gpui_kit::test]
fn the_line_commands_and_copy_reference_need_no_engine(cx: &mut TestAppContext) {
    let _q = turn(); let m = made(cx, "lines", "jetbrains-classic", false, &[("src/Shop.php", "<?php\nnamespace App\\Models;\nclass Shop {\n    public function one() {\n        $a = f(1\n    }\n\n    public function two() {}\n}\n")]);
    m.at(cx, "f(1"); press(cx, m.h, "cmd-shift-enter"); assert!(m.text(cx).contains("        $a = f(1);\n    }"), "{}", m.text(cx)); press(cx, m.h, "cmd-shift-enter"); input(cx, m.h, "g();"); assert!(m.text(cx).contains("$a = f(1);\n        g();\n    }"), "{}", m.text(cx));
    m.at(cx, "$a"); press(cx, m.h, "shift-enter"); input(cx, m.h, "b();"); assert!(m.text(cx).contains("$a = f(1);\n        b();\n        g();"), "{}", m.text(cx)); m.at(cx, "$a"); press(cx, m.h, "cmd-alt-enter"); input(cx, m.h, "c();"); assert!(m.text(cx).contains("one() {\n        c();\n        $a"), "{}", m.text(cx));
    m.at(cx, "c("); press(cx, m.h, "ctrl-shift-down"); m.is(cx, "the next method", |cx| caret_line(cx, &m.ws, &m.path) == 10); press(cx, m.h, "ctrl-shift-up"); m.is(cx, "the one before", |cx| caret_line(cx, &m.ws, &m.path) == 3);
    m.at(cx, "function on"); press(cx, m.h, "cmd-alt-shift-c"); m.is(cx, "the full name", |cx| copied(cx) == "\\App\\Models\\Shop::one"); m.at(cx, "        $a = "); caret_to(cx, m.h, &m.ws, &m.path, 5); press(cx, m.h, "cmd-alt-shift-c"); m.is(cx, "the place", |cx| copied(cx) == "src/Shop.php:1");
}
/// The Structure panel (⌘7): under the file tree, the entry at the cursor marked, a tap goes there, its edge makes it higher.
#[gpui_kit::test]
fn the_structure_panel_follows_the_cursor(cx: &mut TestAppContext) {
    let _q = turn(); let m = made(cx, "struct", "vscode", false, &[("a.php", SHOP), ("b.txt", "words\n")]); let on = |cx: &mut TestAppContext| cx.read(|cx| m.ws.read(cx).lang.structure_at.clone().and_then(|x| x.1));
    cx.update(|cx| m.ws.update(cx, |w, cx| { w.saved.show_tree = false; cx.notify(); })); assert!(!drawn(cx, m.h, "structure-panel")); press(cx, m.h, "cmd-7"); assert!(drawn(cx, m.h, "structure-panel") && cx.read(|cx| m.ws.read(cx).saved.show_tree), "with the tree");
    m.is(cx, "its rows", |cx| drawn(cx, m.h, "st-row-3")); m.at(cx, "return"); frame(cx, m.h); assert_eq!(on(cx), Some(2)); m.at(cx, "function las"); frame(cx, m.h); assert_eq!(on(cx), Some(3));
    click(cx, m.h, "st-row-1"); assert_eq!(caret_line(cx, &m.ws, &m.path), 2); input(cx, m.h, "// "); assert!(m.text(cx).contains("\n//     public function used"), "the editor has the keyboard");
    let b = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.as_str() == k).map(|(_, b)| *b)).unwrap(); frame(cx, m.h); let (was, e) = (b("structure-panel").size.height, b("rz-structure").center());
    let to = e - gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(60.));
    cx.update_window(m.h, |_, window, cx| { use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput::*}; window.dispatch_event(MouseDown(MouseDownEvent { button: MouseButton::Left, position: e, modifiers: Default::default(), click_count: 1, first_mouse: false }), cx); for p in [e, to] { window.dispatch_event(MouseMove(MouseMoveEvent { position: p, pressed_button: Some(MouseButton::Left), modifiers: Default::default() }), cx); } window.dispatch_event(MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers: Default::default(), click_count: 1 }), cx); }).unwrap(); cx.run_until_parked(); frame(cx, m.h); assert!(b("structure-panel").size.height > was + gpui_kit::px(40.), "higher"); assert!(cx.read(|cx| m.ws.read(cx).saved.layout.structure_h) > 280.);
    // a file without a structure; hidden again
    let t = format!("{}/b.txt", m.root); cx.update_window(m.h, |_, window, cx| m.ws.update(cx, |w, cx| w.open_file(&t, window, cx))).unwrap(); frame(cx, m.h); assert!(!drawn(cx, m.h, "st-row-0") && drawn(cx, m.h, "structure-panel")); click(cx, m.h, "st-close"); assert!(!drawn(cx, m.h, "structure-panel"));
}
/// A box opened from the tree gives the keyboard back to the tree, never to the open code file (⌘⌫ would delete a line there); with
/// nothing to go back to, no file has it.
#[gpui_kit::test]
fn a_box_gives_the_keyboard_back_to_what_had_it(cx: &mut TestAppContext) {
    let _q = turn(); let m = made(cx, "treeback", "jetbrains", false, &[("a.txt", "x\n"), ("b.txt", "y\n")]); let b = format!("{}/b.txt", m.root); let text = m.text(cx);
    let tree = |cx: &mut TestAppContext| { cx.update_window(m.h, |_, window, cx| { let f = m.ws.read(cx).tree_focus.clone(); window.focus(&f, cx); m.ws.update(cx, |w, _| w.files.sel = vec![b.clone()]); }).unwrap(); frame(cx, m.h); };
    let has = |cx: &mut TestAppContext| cx.update_window(m.h, |_, window, cx| m.ws.read(cx).tree_focus.is_focused(window)).unwrap(); let shut = |cx: &mut TestAppContext| { frame(cx, m.h); press(cx, m.h, "escape"); frame(cx, m.h); cx.run_until_parked(); frame(cx, m.h); };
    let boxes: [(&str, fn(&mut crate::ui::shell::Workspace, &str, &mut gpui_kit::Window, &mut gpui_kit::Context<crate::ui::shell::Workspace>)); 5] = [("Move to…", |w, b, window, cx| w.files_open_mover(vec![b.into()], window, cx)), ("New file with Claude", |w, _, window, cx| { let r = w.root(); w.files_ai_new(&r, window, cx) }), ("Find Action", |w, _, window, cx| w.open_overlay("actions", window, cx)), ("Connect", |w, _, window, cx| w.open_remote(window, cx)), ("Model", |w, _, window, cx| w.open_choice("model", "s", window, cx))];
    for (name, open) in boxes.iter().take(4) { tree(cx); cx.update_window(m.h, |_, window, cx| m.ws.update(cx, |w, cx| open(w, &b, window, cx))).unwrap(); assert!(!has(cx), "{name}"); shut(cx); assert!(has(cx), "{name}: the tree has it again"); }
    // from a menu of the tree
    tree(cx); cx.update(|cx| m.ws.update(cx, |w, cx| { w.files.menu = Some((vec![b.clone()], gpui_kit::point(gpui_kit::px(60.), gpui_kit::px(60.)))); cx.notify(); })); frame(cx, m.h); cx.run_until_parked(); cx.update_window(m.h, |_, window, cx| m.ws.update(cx, |w, cx| w.files_open_mover(vec![b.clone()], window, cx))).unwrap(); shut(cx); assert!(has(cx), "from its menu");
    // what had it is gone meanwhile
    cx.update_window(m.h, |_, window, cx| { let f = cx.focus_handle(); window.focus(&f, cx); m.ws.update(cx, |w, cx| w.files_open_mover(vec![b.clone()], window, cx)); }).unwrap(); shut(cx); input(cx, m.h, "z"); press(cx, m.h, "cmd-backspace"); assert_eq!(m.text(cx), text);
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "y\n");
}
/// The file tree: the same keys act on files (⌘N a new one, F6 move, ⌘⌫ the Trash) in every set.
#[gpui_kit::test]
fn the_keys_on_code_act_on_files_in_the_tree(cx: &mut TestAppContext) {
    let _q = turn(); let m = made(cx, "treekeys", "jetbrains-classic", false, &[("a.txt", "x\n"), ("b.txt", "y\n")]); let b = format!("{}/b.txt", m.root);
    let tree = |cx: &mut TestAppContext| { cx.update_window(m.h, |_, window, cx| { let f = m.ws.read(cx).tree_focus.clone(); window.focus(&f, cx); m.ws.update(cx, |w, _| w.files.sel = vec![b.clone()]); }).unwrap(); frame(cx, m.h); };
    tree(cx); press(cx, m.h, "ctrl-n"); assert!(cx.read(|cx| m.ws.read(cx).files.edit.is_some()), "a new file"); cx.update(|cx| m.ws.update(cx, |w, _| w.files.edit = None));
    tree(cx); press(cx, m.h, "cmd-alt-shift-c"); assert_eq!(copied(cx), "b.txt"); tree(cx); press(cx, m.h, "f6"); assert!(cx.read(|cx| m.ws.read(cx).files.mover.as_ref().is_some_and(|x| x.0 == [b.clone()]))); cx.update(|cx| m.ws.update(cx, |w, _| w.files.mover = None));
    let bound = cx.update(|cx| { let ks = gpui_kit::Keystroke::parse("cmd-backspace").unwrap(); cx.key_bindings().borrow().bindings().any(|x| x.keystrokes().len() == 1 && x.keystrokes()[0].inner() == &ks && x.predicate().is_some_and(|p| p.to_string().contains("FileTree"))) }); assert!(bound, "⌘⌫ stays the Trash there");
}
