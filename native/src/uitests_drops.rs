//! (0.18.2) Files dropped into Tern (ui/drops.rs) and files for Claude (ui/chat/attach.rs). A drop here goes the way one
//! from Finder does: the system's own events, at a place in the window.
use crate::ui::chat::attach::State;
use crate::ui::shell::{Center, Workspace};
use crate::uihands::Hands;
use crate::uitests::{click, drawn, frame, input, open, own_folder, press, state, wait_for};
use gpui_kit::{point, px, AnyWindowHandle, AppContext, Bounds, Entity, ExternalPaths, FileDropEvent, Pixels, PlatformInput, TestAppContext};
use serde_json::json;

fn probe_of(k: &str) -> Bounds<Pixels> { crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.as_str() == k).map(|(_, b)| *b)).unwrap_or_else(|| panic!("{k} not drawn")) }
fn read<R>(cx: &mut TestAppContext, ws: &Entity<Workspace>, f: impl FnOnce(&Workspace) -> R) -> R { cx.read(|cx| f(ws.read(cx))) }
fn change<R>(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, f: impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>) -> R) -> R { let r = cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| f(w, window, cx))).unwrap(); cx.run_until_parked(); frame(cx, h); r }
fn ev(cx: &mut TestAppContext, h: AnyWindowHandle, e: FileDropEvent) { cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::FileDrop(e), cx); }).unwrap(); cx.run_until_parked(); }
/// Files dragged from Finder and let go on the middle of what has this probe; which places were marked meanwhile.
fn drop_on(cx: &mut TestAppContext, h: AnyWindowHandle, probe: &str, files: &[&str]) -> Vec<String> {
    let b = probe_of(probe); let at = if probe.starts_with("view-") { point(b.origin.x + px(560.), b.origin.y + px(90.)) } else { point(b.origin.x + b.size.width / 2., b.origin.y + (b.size.height / 2.).min(px(60.))) };
    let paths = ExternalPaths(files.iter().map(std::path::PathBuf::from).collect());
    crate::ui::drops::MARKED.with(|m| m.borrow_mut().clear());
    ev(cx, h, FileDropEvent::Entered { position: at, paths }); ev(cx, h, FileDropEvent::Pending { position: at }); frame(cx, h);
    cx.update_window(h, |_, window, cx| window.checked_frame(cx)).unwrap();
    let marked = crate::ui::drops::MARKED.with(|m| { let mut v = m.borrow().clone(); v.sort(); v.dedup(); v });
    ev(cx, h, FileDropEvent::Submit { position: at }); ev(cx, h, FileDropEvent::Exited); frame(cx, h); frame(cx, h);
    marked
}
fn tabs(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> { read(cx, ws, |w| w.project().map(|p| p.tabs.iter().map(|t| t.path.clone()).collect()).unwrap_or_default()) }
fn active(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String { read(cx, ws, |w| w.project().and_then(|p| p.active.clone()).unwrap_or_default()) }
fn chips(cx: &mut TestAppContext, ws: &Entity<Workspace>, sid: &str) -> Vec<(String, State)> { read(cx, ws, |w| w.panes_ui.get(sid).map(|u| u.files.iter().map(|f| (f.name.clone(), f.st.clone())).collect()).unwrap_or_default()) }
/// The messages written to Claude: each one's text and how many pictures it has.
fn sent(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<(String, usize)> {
    read(cx, ws, |w| w.chat.test_sent.iter().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|v| v["type"] == "user").map(|v| match &v["message"]["content"] {
        serde_json::Value::String(s) => (s.clone(), 0), c => { let a = c.as_array().unwrap(); (a.iter().find_map(|x| x["text"].as_str()).unwrap_or("").to_string(), a.iter().filter(|x| x["type"] == "image").count()) } }).collect())
}
const PNG: [u8; 70] = [0x89,0x50,0x4E,0x47,0x0D,0x0A,0x1A,0x0A,0,0,0,0x0D,0x49,0x48,0x44,0x52,0,0,0,1,0,0,0,1,8,6,0,0,0,0x1F,0x15,0xC4,0x89,0,0,0,0x0D,0x49,0x44,0x41,0x54,0x78,0x9C,0x63,0xF8,0xCF,0xC0,0xF0,0x1F,0,5,0,1,0xFF,0x89,0x99,0x3D,0x1D,0,0,0,0,0x49,0x45,0x4E,0x44,0xAE,0x42,0x60,0x82];
struct D { h: AnyWindowHandle, ws: Entity<Workspace>, root: String, out: String }
impl Drop for D { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.out); } }
/// A project with a.py open and Claude at the side, and a folder outside it with a file of each kind.
fn desk(cx: &mut TestAppContext, tag: &str, more: impl FnOnce(&mut serde_json::Value, &str)) -> D {
    let mut st = state(json!([]), json!({})); let root = own_folder(&mut st, tag);
    std::fs::write(format!("{root}/a.py"), "a = 1\n").unwrap();
    st["projects"][0]["tabs"] = json!([{"path": format!("{root}/a.py")}]); st["projects"][0]["active"] = json!(format!("{root}/a.py")); st["projects"][0]["split"] = json!("1");
    more(&mut st, &root);
    let out = std::env::temp_dir().canonicalize().unwrap().join(format!("tern-out-{tag}-{}", std::process::id())).to_string_lossy().to_string(); let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(format!("{out}/a folder")).unwrap();
    for (f, b) in [("my notes.md", b"# Notes\n".as_slice()), ("data.csv", b"a,b\n1,2\n"), ("it's (1) & co.txt", b"text\n"), ("doc.pdf", b"%PDF-1.4\n%\xe2\xe3\n1 0 obj\n"), ("pack.zip", b"PK\x03\x04\x00\x00\x00\x00"), ("shot.png", &PNG)] { std::fs::write(format!("{out}/{f}"), b).unwrap(); }
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    D { h, ws, root, out }
}

/// The editor, its tab bar and any place in the middle: a dropped file opens in a tab where it is, several in several tabs,
/// each kind in its own view; nothing is copied and nothing goes to Claude.
#[gpui_kit::test]
fn a_file_dropped_in_the_middle_opens(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-mid", |_, _| {}); let (h, ws, out) = (d.h, &d.ws, &d.out);
    let before = std::fs::read_dir(&d.root).unwrap().count();
    let csv = format!("{out}/data.csv");
    assert_eq!(drop_on(cx, h, "code-editor", &[&csv]), ["drop-open"], "the middle is marked while dragging");
    assert_eq!(active(cx, ws), csv); assert_eq!(tabs(cx, ws).len(), 2);
    // on the tab bar, several at once: a tab each, the last one is shown
    let many: Vec<String> = ["my notes.md", "it's (1) & co.txt", "doc.pdf", "pack.zip", "shot.png"].iter().map(|f| format!("{out}/{f}")).collect();
    assert_eq!(drop_on(cx, h, &format!("tab:{csv}"), &many.iter().map(|s| s.as_str()).collect::<Vec<_>>()), ["drop-open"]);
    assert_eq!((active(cx, ws), tabs(cx, ws).len()), (many[4].clone(), 7));
    // each kind in its own view: text in the editor, a picture drawn, the others on a card
    for f in &many { change(cx, h, ws, |w, window, cx| w.open_file(f, window, cx)); assert_eq!(active(cx, ws), *f); }
    let (docs, views) = read(cx, ws, |w| (w.editors.docs.keys().cloned().collect::<Vec<_>>(), w.editors.views.iter().map(|(k, v)| (k.clone(), format!("{:?}", v.kind))).collect::<std::collections::HashMap<_, _>>()));
    assert!(docs.contains(&many[0]) && docs.contains(&many[1]) && !docs.contains(&many[2]), "{docs:?}");
    assert!(many[2..].iter().all(|f| views.contains_key(f)), "{views:?}");
    // right after typing too (the pointer has not moved in the window since)
    press(cx, h, "shift-right"); assert_eq!(drop_on(cx, h, &format!("tab:{}", many[4]), &[&many[0]]), ["drop-open"]); assert_eq!(active(cx, ws), many[0]);
    // a file already open is only shown
    drop_on(cx, h, "rail-db", &[&csv]); assert_eq!((active(cx, ws), tabs(cx, ws).len()), (csv.clone(), 7));
    assert_eq!(std::fs::read_dir(&d.root).unwrap().count(), before, "nothing is copied into the project");
    assert!(chips(cx, ws, "s").is_empty() && read(cx, ws, |w| w.draft("s").is_empty()) && read(cx, ws, |w| w.saved.projects.len()) == 1);
}

/// The same over every other view of the middle, with no project open, in a window of its own, and in the group of a
/// split editor it is dropped on.
#[gpui_kit::test]
fn a_file_dropped_on_any_view_opens(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-views", |st, root| { std::fs::write(format!("{root}/b.py"), "b\n").unwrap(); st["projects"][0]["editorSplit"] = json!({"down": false, "focus": 0, "groups": [{"tabs": []}, {"tabs": [format!("{root}/b.py")], "active": format!("{root}/b.py")}]}); });
    let (h, ws, out) = (d.h, &d.ws, &d.out); let f = format!("{out}/data.csv");
    // the second group: it takes the file and the keyboard
    assert_eq!(drop_on(cx, h, "egroup-1", &[&f]), ["drop-open-1"]);
    assert_eq!(read(cx, ws, |w| w.project().unwrap().editor_split.as_ref().map(|s| s.focus)), Some(1)); assert_eq!(active(cx, ws), f); assert!(tabs(cx, ws).contains(&f));
    for c in [Center::Review, Center::Database, Center::Docker, Center::Agents, Center::Web] {
        change(cx, h, ws, |w, _, cx| { w.center = c; w.show_claude = false; cx.notify(); });
        assert_eq!(drop_on(cx, h, &format!("view-{}", crate::ui::wins::view_of(c)), &[&f]), ["drop-open"], "{c:?}");
        assert!(read(cx, ws, |w| w.center == Center::Editor) && active(cx, ws) == f, "{c:?}: the file is shown");
    }
    // over a question nothing is taken
    change(cx, h, ws, |w, window, cx| w.open_overlay("settings", window, cx));
    let n = tabs(cx, ws).len(); let b = probe_of("code-editor"); let at = point(b.origin.x + px(60.), b.origin.y + px(60.));
    let other = format!("{out}/my notes.md");
    for e in [FileDropEvent::Entered { position: at, paths: ExternalPaths([std::path::PathBuf::from(&other)].into_iter().collect()) }, FileDropEvent::Submit { position: at }, FileDropEvent::Exited] { ev(cx, h, e); }
    assert_eq!(tabs(cx, ws).len(), n, "a dialog is open");
    change(cx, h, ws, |w, _, cx| { w.overlay = None; cx.notify(); });
    // a file in a window of its own: one dropped there opens too, and nothing goes to Claude
    change(cx, h, ws, |w, window, cx| { w.open_file(&f, window, cx); w.run_keymap_action("Tern.MoveTabToNewWindow", window, cx); });
    let wid = read(cx, ws, |w| w.wins.list[0].id); let wh = read(cx, ws, |w| w.wins.handle_of(wid)).unwrap();
    cx.update_window(wh, |_, window, cx| window.checked_frame(cx)).unwrap(); cx.run_until_parked();
    let at = point(px(200.), px(200.)); for e in [FileDropEvent::Entered { position: at, paths: ExternalPaths([std::path::PathBuf::from(&other)].into_iter().collect()) }, FileDropEvent::Submit { position: at }, FileDropEvent::Exited] { ev(cx, wh, e); }
    frame(cx, h);
    let held = read(cx, ws, |w| w.wins.list.iter().flat_map(|x| x.pieces.iter().map(|p| p.id.clone())).chain(w.saved.projects[0].tabs.iter().map(|t| t.path.clone())).collect::<Vec<_>>());
    assert!(held.contains(&other), "{held:?}"); assert!(chips(cx, ws, "s").is_empty());
}

/// A folder dropped in the middle opens as a project; with nothing open a file opens with its folder.
#[gpui_kit::test]
fn a_folder_dropped_opens_as_a_project(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-dir", |_, _| {}); let (h, ws, out) = (d.h, &d.ws, &d.out);
    let dir = format!("{out}/a folder");
    drop_on(cx, h, "code-editor", &[&dir]);
    assert_eq!(read(cx, ws, |w| w.project().unwrap().root.clone()), dir);
    let ids = read(cx, ws, |w| w.saved.projects.iter().map(|p| p.id.clone()).collect::<Vec<_>>());
    change(cx, h, ws, |w, _, cx| { for i in &ids { w.close_project_pub(i); } cx.notify(); });
    assert!(read(cx, ws, |w| w.project().is_none()));
    let f = format!("{out}/data.csv"); drop_on(cx, h, "welcome", &[&f]);
    assert_eq!((read(cx, ws, |w| w.project().map(|p| p.root.clone())), active(cx, ws)), (Some(out.clone()), f));
}

/// The file tree still takes a copy, into the folder it is dropped on.
#[gpui_kit::test]
fn a_file_dropped_on_the_tree_is_copied_there(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-tree", |_, root| { std::fs::create_dir_all(format!("{root}/sub")).unwrap(); }); let (h, ws) = (d.h, &d.ws);
    let (f, to) = (format!("{}/data.csv", d.out), format!("{}/sub/data.csv", d.root));
    assert!(drop_on(cx, h, &format!("trow:{}/sub", d.root), &[&f]).is_empty(), "the row is marked, not the middle");
    wait_for(cx, h, "the copy", |_| std::path::Path::new(&to).exists());
    assert_eq!((active(cx, ws), chips(cx, ws, "s").len()), (format!("{}/a.py", d.root), 0));
    assert!(std::path::Path::new(&f).exists());
}

/// A terminal: the paths are typed at its prompt, quoted, and not run (no line end), pasted when the program asked for it.
#[gpui_kit::test]
fn a_file_dropped_on_a_terminal_types_its_path(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-term", |_, _| {}); let (h, ws, out) = (d.h, &d.ws, &d.out);
    change(cx, h, ws, |w, _, cx| { let surf = crate::ui::termsurface::TermSurface::new(cx); w.terms.push(crate::ui::terminal::TermTab { id: "t1".into(), proj: "p".into(), title: "Task".into(), cmd: Some("true".into()), cwd: "/tmp".into(), surf, pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None }); w.active_term = Some("t1".into()); w.show_term = true; cx.notify(); });
    let keys = |cx: &mut TestAppContext| -> Vec<String> { cx.update(|cx| ws.update(cx, |w, _| std::mem::take(&mut w.chat.test_sent))).into_iter().filter_map(|l| l.strip_prefix("keys:").map(String::from)).collect() };
    let _ = keys(cx);
    let odd = format!("{out}/two\nlines.txt");
    assert_eq!(drop_on(cx, h, "termhost", &[&format!("{out}/data.csv"), &format!("{out}/it's (1) & co.txt"), &odd]), ["drop-term"]);
    assert_eq!(keys(cx), [format!("{out}/data.csv '{out}/it'\\''s (1) & co.txt' $'{out}/two\\nlines.txt' ")], "typed, not run");
    change(cx, h, ws, |w, _, _| w.terms[0].surf.screen().process(b"\x1b[?2004h"));
    drop_on(cx, h, "termhost", &[&format!("{out}/data.csv")]);
    assert_eq!(keys(cx), [format!("\x1b[200~{out}/data.csv \x1b[201~")]);
    assert_eq!(active(cx, ws), format!("{}/a.py", d.root), "nothing opened");
}

/// File → Open File… (also a button when no file is open): the standard picker, and the files open.
#[gpui_kit::test]
fn open_file_opens_what_was_chosen(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-pick", |st, _| { st["projects"][0]["tabs"] = json!([]); st["projects"][0]["active"] = json!(null); st["layout"]["claudeOpen"] = json!(true); }); let (h, ws, out) = (d.h, &d.ws, &d.out);
    let v: Vec<std::path::PathBuf> = ["data.csv", "my notes.md"].iter().map(|f| format!("{out}/{f}").into()).collect();
    change(cx, h, ws, |w, window, cx| w.run_keymap_action("Tern.OpenFile", window, cx));
    cx.simulate_path_prompt_response(move |o| { assert!(o.files && o.multiple && !o.directories); Some(v) });
    cx.run_until_parked(); frame(cx, h);
    assert_eq!((active(cx, ws), tabs(cx, ws).len()), (format!("{out}/my notes.md"), 2));
    change(cx, h, ws, |w, _, cx| { w.show_claude = false; let p = w.project_mut().unwrap(); p.tabs.clear(); p.active = None; cx.notify(); });
    if drawn("open-file") { click(cx, h, "open-file"); assert!(cx.did_prompt_for_paths(), "the button opens the picker"); } else { panic!("no button on the empty editor") }
}

/// Dropped on a chat, pasted, or chosen with the button: each file is a chip over the box with its name and ✕, a picture a
/// small picture; the words stay as typed; Claude gets the picture as a picture and any other file by its path.
#[gpui_kit::test]
fn a_chat_takes_any_file_the_same_way_however_it_comes(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-chat", |_, _| {}); let (h, ws, out) = (d.h, &d.ws, &d.out);
    let p = |f: &str| format!("{out}/{f}");
    let all = ["my notes.md", "data.csv", "it's (1) & co.txt", "doc.pdf", "pack.zip", "a folder"];
    let box_in = |cx: &mut TestAppContext| { let i = read(cx, ws, |w| w.panes_ui["s"].input.clone()); cx.update_window(h, |_, window, cx| i.update(cx, |s, cx| s.focus(window, cx))).unwrap(); frame(cx, h); };
    box_in(cx); input(cx, h, "read these");
    let ready = |cx: &mut TestAppContext, n: usize| { wait_for(cx, h, "the files", |cx| chips(cx, ws, "s").len() == n && chips(cx, ws, "s").iter().all(|c| matches!(c.1, State::Ready(_)))); };
    for way in ["drop", "paste", "button"] {
        let mut files: Vec<String> = all.iter().map(|f| p(f)).collect(); files.push(p("shot.png"));
        let v: Vec<&str> = files.iter().map(|s| s.as_str()).collect();
        match way {
            "drop" => assert_eq!(drop_on(cx, h, "comp-s", &v), ["drop-chat-s"], "the chat is marked"),
            "paste" => { let paths = ExternalPaths(files.iter().map(std::path::PathBuf::from).collect()); cx.write_to_clipboard(gpui_kit::ClipboardItem { entries: vec![gpui_kit::ClipboardEntry::ExternalPaths(paths)] }); box_in(cx); press(cx, h, "cmd-v"); }
            _ => { click(cx, h, "attach-s"); let v: Vec<std::path::PathBuf> = files.iter().map(Into::into).collect(); cx.simulate_path_prompt_response(move |o| { assert!(o.files && o.multiple); Some(v) }); cx.run_until_parked(); }
        }
        ready(cx, all.len()); wait_for(cx, h, "the picture", |cx| read(cx, ws, |w| w.panes_ui["s"].imgs.len()) == 1); frame(cx, h);
        for f in all { assert!(drawn(&format!("file-s-{f}")) && drawn(&format!("rmfile-s-{f}")), "{way}: {f}"); }
        assert!(drawn("boxpic-0"), "{way}: a small picture");
        assert_eq!(read(cx, ws, |w| w.draft("s")), "read these", "{way}: the words stay as typed");
        assert_eq!(active(cx, ws), format!("{}/a.py", d.root), "{way}: never in the editor");
        // the same file twice is one chip
        drop_on(cx, h, "comp-s", &[&p("data.csv")]); assert_eq!(chips(cx, ws, "s").len(), all.len());
        if way == "button" { break }
        for f in all { click(cx, h, &format!("rmfile-s-{f}")); }
        click(cx, h, "rmimg-0"); assert!(chips(cx, ws, "s").is_empty() && read(cx, ws, |w| w.panes_ui["s"].imgs.is_empty()), "{way}: ✕ takes it away");
    }
    click(cx, h, "rmfile-s-pack.zip"); box_in(cx); press(cx, h, "enter"); frame(cx, h); wait_for(cx, h, "sent", |cx| !sent(cx, ws).is_empty());
    let want = format!("{} read these", ["my notes.md", "data.csv", "it's (1) & co.txt", "doc.pdf", "a folder"].map(|f| format!("@\"{out}/{f}\"")).join(" "));
    assert_eq!(sent(cx, ws), [(want, 1)]);
    assert!(chips(cx, ws, "s").is_empty() && read(cx, ws, |w| w.draft("s").is_empty() && w.panes_ui["s"].imgs.is_empty()));
    // in the conversation they are files, and the session is named by the words; a tap opens one
    frame(cx, h); assert!(drawn("ufile-0-0") && drawn("ufile-0-4")); assert_eq!(read(cx, ws, |w| w.sess("s").unwrap().title.clone()), "read these");
    click(cx, h, "ufile-0-1"); assert_eq!(active(cx, ws), p("data.csv"));
}

/// Chats side by side: the file goes to the one it is dropped on, which becomes the one in use; on their tab bar, to that one.
#[gpui_kit::test]
fn a_file_goes_to_the_chat_it_is_dropped_on(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-two", |st, _| { let mut s2 = st["projects"][0]["sessions"][0].clone(); s2["id"] = json!("s2"); st["projects"][0]["sessions"].as_array_mut().unwrap().push(s2); st["projects"][0]["split"] = json!("2c"); st["projects"][0]["panes"] = json!(["s", "s2"]); });
    let (h, ws) = (d.h, &d.ws); let f = format!("{}/data.csv", d.out);
    assert_eq!(drop_on(cx, h, "comp-s2", &[&f]), ["drop-chat-s2"]);
    wait_for(cx, h, "there", |cx| !chips(cx, ws, "s2").is_empty()); assert!(chips(cx, ws, "s").is_empty());
    drop_on(cx, h, "comp-s", &[&format!("{}/my notes.md", d.out)]);
    wait_for(cx, h, "there", |cx| !chips(cx, ws, "s").is_empty()); assert_eq!((chips(cx, ws, "s").len(), chips(cx, ws, "s2").len()), (1, 1));
}

/// A file that cannot be read says so and holds the message back; a command takes its files as its last words; a message
/// taken back has its files as chips again.
#[gpui_kit::test]
fn files_of_a_message_are_never_lost(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-keep", |_, _| {}); let (h, ws, out) = (d.h, &d.ws, &d.out);
    drop_on(cx, h, "comp-s", &[&format!("{out}/not there.txt")]);
    wait_for(cx, h, "the answer", |cx| matches!(chips(cx, ws, "s").first(), Some((_, State::Failed(_)))));
    input(cx, h, "look"); press(cx, h, "enter"); frame(cx, h);
    assert!(sent(cx, ws).is_empty()); assert_eq!(read(cx, ws, |w| w.draft("s")), "look");
    // there now: a tap tries again
    std::fs::write(format!("{out}/not there.txt"), "x").unwrap(); click(cx, h, "file-s-not there.txt");
    wait_for(cx, h, "ready", |cx| matches!(chips(cx, ws, "s").first(), Some((_, State::Ready(_)))));
    press(cx, h, "enter"); wait_for(cx, h, "sent", |cx| sent(cx, ws).len() == 1);
    // Claude works: the next one waits in the queue, and comes back whole
    drop_on(cx, h, "comp-s", &[&format!("{out}/my notes.md")]); wait_for(cx, h, "ready", |cx| matches!(chips(cx, ws, "s").first(), Some((_, State::Ready(_)))));
    input(cx, h, "and this"); press(cx, h, "enter"); frame(cx, h);
    let q = read(cx, ws, |w| w.sess("s").unwrap().convo.queued[0].clone()); assert_eq!(q.text, format!("@\"{out}/my notes.md\" and this"));
    change(cx, h, ws, |w, _, cx| { w.taken_back("s", &q.uuid, true, true, cx); });
    assert_eq!((read(cx, ws, |w| w.draft("s")), chips(cx, ws, "s")), ("and this".into(), vec![("my notes.md".into(), State::Ready(format!("{out}/my notes.md")))]));
    // a command of the project's own
    change(cx, h, ws, |w, window, cx| { w.set_text("s", "/review now", window, cx); w.submit("s", window, cx); });
    assert_eq!(read(cx, ws, |w| w.sess("s").unwrap().convo.queued.last().map(|q| q.text.clone())), Some(format!("/review now @\"{out}/my notes.md\"")));
}

/// (0.18.2 review) ↑ / ↓ in the history: each step brings its message's files and takes the last step's away; the person's own stay.
#[gpui_kit::test]
fn a_step_in_the_history_brings_only_its_own_files(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-hist", |st, _| { st["projects"][0]["sessions"][0]["msgs"] = json!([{"kind":"user","text":"@\"/o/one.txt\" first"}, {"kind":"user","text":"@\"/o/two.txt\" second"}]); }); let (h, ws, out) = (d.h, &d.ws, &d.out);
    let names = |cx: &mut TestAppContext| chips(cx, ws, "s").into_iter().map(|c| c.0).collect::<Vec<_>>();
    assert_eq!(read(cx, ws, |w| w.sess("s").unwrap().convo.msgs.len()), 2, "the chat has its messages");
    drop_on(cx, h, "comp-s", &[&format!("{out}/data.csv")]); wait_for(cx, h, "ready", |cx| matches!(chips(cx, ws, "s").first(), Some((_, State::Ready(_)))));
    press(cx, h, "up"); assert_eq!((names(cx), read(cx, ws, |w| w.draft("s"))), (vec!["data.csv".into(), "two.txt".into()], "second".into()));
    press(cx, h, "up"); assert_eq!((names(cx), read(cx, ws, |w| w.draft("s"))), (vec!["data.csv".into(), "one.txt".into()], "first".into()));
    press(cx, h, "down"); press(cx, h, "down"); assert_eq!((names(cx), read(cx, ws, |w| w.draft("s"))), (vec!["data.csv".into()], String::new()));
}
/// What is attached and not sent is kept as the words are: when Tern ends, and with a closed chat.
#[gpui_kit::test]
fn attached_files_are_kept_with_the_box(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-kept", |_, _| {}); let (h, ws, out) = (d.h, &d.ws, &d.out); let f = format!("{out}/my notes.md");
    drop_on(cx, h, "comp-s", &[&f]); wait_for(cx, h, "ready", |cx| matches!(chips(cx, ws, "s").first(), Some((_, State::Ready(_)))));
    let due = change(cx, h, ws, |w, _, _| w.drafts_due(0)); assert_eq!(due, [("s".to_string(), format!("@\"{f}\""))]);
    // the next start: chips again
    change(cx, h, ws, |w, _, _| { w.put_draft("s", format!("@\"{f}\" look")); w.panes_ui.remove("s"); }); frame(cx, h); frame(cx, h); assert_eq!((chips(cx, ws, "s"), read(cx, ws, |w| w.draft("s"))), (vec![("my notes.md".into(), State::Ready(f.clone()))], "look".into()));
    // a chat closed with files only: its box waits for it
    change(cx, h, ws, |w, _, cx| { w.sess_mut("s").unwrap().convo.cli_id = Some("c-1".into()); w.set_draft("s", String::new(), cx); w.close_session("s", cx); }); read(cx, ws, |w| { assert_eq!(w.saved.unsent.len(), 1); assert_eq!(w.chat.drafts["s"], format!("@\"{f}\"")); });
}
/// Send now while a file is still on its way: read at once when it goes.
#[gpui_kit::test]
fn send_now_waits_for_its_files_and_is_still_now(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-now", |st, _| st["projects"][0]["sessions"][0]["status"] = json!("working")); let (h, ws, out) = (d.h, &d.ws, &d.out);
    assert!(read(cx, ws, |w| crate::ui::chat::logic::is_busy(w.sess("s").unwrap())));
    change(cx, h, ws, |w, window, cx| { w.attach("s", vec![format!("{out}/data.csv")], cx); w.set_text("s", "look", window, cx); w.send_now("s", window, cx); assert!(w.panes_ui["s"].hold); });
    wait_for(cx, h, "interrupted for it", |cx| read(cx, ws, |w| w.chat.test_sent.iter().any(|l| l.contains("\"send_now\":true")))); let v = sent(cx, ws); assert_eq!(v.len(), 1); assert!(v[0].0.ends_with("look"));
}

/// Send now, then the words are changed or the file is taken away: a plain Enter after it only queues.
#[gpui_kit::test]
fn send_now_is_over_when_the_message_did_not_go(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-later", |st, _| st["projects"][0]["sessions"][0]["status"] = json!("working")); let (h, ws, out) = (d.h, &d.ws, &d.out); let g = format!("{out}/data.csv");
    for typed in [true, false] {
        change(cx, h, ws, |w, window, cx| { w.chat.test_sent.clear(); w.attach("s", vec![g.clone()], cx); w.set_text("s", "look", window, cx); w.send_now("s", window, cx); assert!(w.panes_ui["s"].hold);
            if typed { let i = w.panes_ui["s"].input.clone(); i.update(cx, |i, cx| i.set_value("look here", window, cx)); w.panes_ui.get_mut("s").unwrap().hold = false; } else { let id = w.panes_ui["s"].files[0].id; w.detach_file("s", id, cx); w.attach("s", vec![g.clone()], cx); }
            w.submit("s", window, cx); assert!(w.panes_ui["s"].hold); });
        wait_for(cx, h, "sent", |cx| !sent(cx, ws).is_empty()); cx.run_until_parked(); assert!(!read(cx, ws, |w| w.chat.test_sent.iter().any(|l| l.contains("send_now")))); assert!(read(cx, ws, |w| w.chat.now.is_empty()));
        change(cx, h, ws, |w, _, _| w.sess_mut("s").unwrap().convo.queued.clear());
    }
}
/// A web page: what it does not take itself opens in Tern, and only right after it was dropped there.
#[gpui_kit::test]
fn a_file_a_web_page_does_not_take_opens(cx: &mut TestAppContext) {
    let d = desk(cx, "drop-web", |_, _| {}); let (h, ws) = (d.h, &d.ws); let f = format!("{}/data.csv", d.out);
    let says = |cx: &mut TestAppContext| { change(cx, h, ws, |w, _, cx| w.on_web(&["console", "drop-web-page"], Ok(json!({"k": "drop", "m": ""})), cx)); frame(cx, h); };
    says(cx); assert_eq!(tabs(cx, ws).len(), 1, "a page saying so by itself opens nothing");
    crate::ui::drops::on_page("drop-web-page", vec![f.clone()]);
    says(cx); assert_eq!(active(cx, ws), f);
    change(cx, h, ws, |w, window, cx| { w.close_tab(&f, cx); let _ = window; }); says(cx); assert!(!tabs(cx, ws).contains(&f), "once");
}

/// A project on another machine: a file of this device opens from here; for Claude it is sent there first, and the message
/// waits for it; ✕ takes the copy away there; a file of its own tree is there already.
#[gpui_kit::test]
fn a_remote_project_gets_dropped_files(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bin = std::env::temp_dir().join(format!("tern-dropfar-{}", std::process::id())); let _ = std::fs::remove_dir_all(&bin); std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude"); std::fs::write(&claude, "#!/bin/sh\nwhile read l; do :; done\n").unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    crate::core::remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed);
    struct Off; impl Drop for Off { fn drop(&mut self) { crate::core::remote::TEST_PUMP.store(false, std::sync::atomic::Ordering::Relaxed); } } let _off = Off;
    let home = crate::core::remote::testkit::home("dropfar", &claude.to_string_lossy());
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap(); std::fs::write(shop.join("there.txt"), "x").unwrap();
    std::fs::create_dir_all(shop.join(".tern/attached/100-old")).unwrap();
    let d = desk(cx, "drop-far", |_, _| {}); let (h, ws, out) = (d.h, &d.ws, &d.out);
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| read(cx, ws, |w| w.remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &shop.to_string_lossy());
    change(cx, h, ws, |w, _, cx| { w.remote_open_folder(&root, cx); w.show_claude = true; });
    let sid = change(cx, h, ws, |w, _, cx| { let s = w.new_session(cx); w.center = Center::Editor; s });
    let f = format!("{out}/data.csv");
    // opened: from here
    change(cx, h, ws, |w, window, cx| w.dropped(&crate::ui::drops::Place::Open(None), vec![f.clone()], false, window, cx));
    assert_eq!(active(cx, ws), f); assert!(read(cx, ws, |w| w.editors.docs.contains_key(&f)));
    // to Claude: sent there, folders whole; Enter before it is there waits
    let there = format!("{root}/there.txt");
    drop_on(cx, h, &format!("comp-{sid}"), &[&format!("{out}/it's (1) & co.txt"), out]);
    change(cx, h, ws, |w, window, cx| { w.attach(&sid, vec![there.clone()], cx); w.set_text(&sid, "what is it", window, cx); w.submit(&sid, window, cx); });
    wait_for(cx, h, "sent by itself", |cx| read(cx, ws, |w| !w.sess(&sid).unwrap().convo.msgs.is_empty()));
    let text = read(cx, ws, |w| w.sess(&sid).unwrap().convo.msgs.iter().find_map(|m| if let crate::core::claude::Msg::User { text, .. } = m { Some(text.clone()) } else { None })).unwrap();
    let (files, words) = crate::core::mention::split(&text); assert_eq!((files.len(), words), (3, "what is it"), "{text}");
    let base = shop.join(".tern/attached").to_string_lossy().to_string();
    assert!(files.iter().filter(|f| f.starts_with(&base)).count() == 2 && files.contains(&shop.join("there.txt").to_string_lossy().to_string()), "{files:?}");
    let txt = files.iter().find(|f| f.ends_with("co.txt")).unwrap(); assert_eq!(std::fs::read(txt).unwrap(), b"text\n");
    let dir = files.iter().find(|f| f.contains("tern-out-")).unwrap(); assert_eq!(std::fs::read(format!("{dir}/shot.png")).unwrap(), PNG); assert!(std::path::Path::new(&format!("{dir}/a folder")).is_dir());
    assert_eq!(std::fs::read_to_string(format!("{base}/.gitignore")).unwrap().lines().last(), Some("*"), "git leaves them out");
    assert!(!shop.join(".tern/attached/100-old").exists(), "the ones of long ago are gone");
    assert!(read(cx, ws, |w| w.draft(&sid).is_empty()) && chips(cx, ws, &sid).is_empty());
    // ✕: the copy there goes
    change(cx, h, ws, |w, _, cx| w.attach(&sid, vec![f.clone()], cx));
    wait_for(cx, h, "there", |cx| matches!(chips(cx, ws, &sid).first(), Some((_, State::Ready(_)))));
    let State::Ready(p) = chips(cx, ws, &sid)[0].1.clone() else { unreachable!() }; assert!(std::path::Path::new(&p).exists());
    let id = read(cx, ws, |w| w.panes_ui[&sid].files[0].id); change(cx, h, ws, |w, _, cx| w.detach_file(&sid, id, cx));
    wait_for(cx, h, "taken away", |_| !std::path::Path::new(&p).exists());
    // … not of one that came back with a message: the message names it
    change(cx, h, ws, |w, window, cx| w.set_text(&sid, &format!("@\"{txt}\" again"), window, cx)); let id = read(cx, ws, |w| w.panes_ui[&sid].files[0].id); change(cx, h, ws, |w, _, cx| w.detach_file(&sid, id, cx)); std::thread::sleep(std::time::Duration::from_millis(300)); assert!(std::path::Path::new(txt).exists());
    // a link goes as what it points to, under its own name; links inside a folder are said
    let (l1, l2, gone) = (format!("{out}/link.csv"), format!("{out}/a folder/inner"), format!("{out}/lost")); std::os::unix::fs::symlink(&f, &l1).unwrap(); std::os::unix::fs::symlink(&f, &l2).unwrap(); std::os::unix::fs::symlink("/not/there", &gone).unwrap();
    change(cx, h, ws, |w, _, cx| w.attach(&sid, vec![l1.clone()], cx)); wait_for(cx, h, "there", |cx| matches!(chips(cx, ws, &sid).first(), Some((_, State::Ready(_))))); let State::Ready(p) = chips(cx, ws, &sid)[0].1.clone() else { unreachable!() }; assert!(p.ends_with("/link.csv")); assert_eq!(std::fs::read(&p).unwrap(), b"a,b\n1,2\n");
    change(cx, h, ws, |w, _, cx| w.attach(&sid, vec![format!("{out}/a folder"), gone.clone()], cx)); wait_for(cx, h, "both", |cx| matches!(chips(cx, ws, &sid).as_slice(), [_, (_, State::Ready(_)), (_, State::Failed(_))])); assert!(read(cx, ws, |w| w.toast.as_ref().is_some_and(|t| t.contains("1 link inside was left out"))));
    std::fs::remove_file(&gone).unwrap(); let far = |s: &str| vec![(s.to_string(), Some("moved".to_string()))]; assert!(crate::core::xfer::put(&far(&format!("{out}/a folder")), &root, true, &|_, _| {}).unwrap_err().contains("Not moved")); assert!(std::fs::symlink_metadata(&l2).is_ok());
    // on a terminal there: sent, then the path it has there is typed; a file of that machine has its path at once
    change(cx, h, ws, |w, _, cx| { let surf = crate::ui::termsurface::TermSurface::new(cx); let proj = w.project().unwrap().id.clone(); w.terms.push(crate::ui::terminal::TermTab { id: "far".into(), proj, title: "sh".into(), cmd: None, cwd: root.clone(), surf, pty: None, run: None, heavy: false, after: None, env: vec![], url: None }); w.chat.test_sent.clear(); });
    let keys = |cx: &mut TestAppContext| -> Vec<String> { cx.update(|cx| ws.update(cx, |w, _| w.chat.test_sent.iter().filter_map(|l| l.strip_prefix("keys:").map(String::from)).collect())) };
    change(cx, h, ws, |w, window, cx| w.dropped(&crate::ui::drops::Place::Term("far".into()), vec![there.clone(), f.clone()], false, window, cx)); assert!(keys(cx).is_empty()); wait_for(cx, h, "typed", |cx| !keys(cx).is_empty());
    let k = keys(cx)[0].clone(); let v: Vec<&str> = k.split_whitespace().collect(); assert_eq!(v[0], shop.join("there.txt").to_string_lossy()); assert!(v[1].starts_with(&base) && std::fs::read(v[1]).unwrap() == b"a,b\n1,2\n", "{k}");
    change(cx, h, ws, |w, window, cx| { w.terms.last_mut().unwrap().cwd = "/tmp".into(); w.dropped(&crate::ui::drops::Place::Term("far".into()), vec![there.clone()], false, window, cx); assert!(w.toast.as_ref().is_some_and(|t| t.contains("there.txt is on "))); }); assert_eq!(keys(cx).len(), 1);
    // dropped on the tree: sent into that folder, as before
    change(cx, h, ws, |w, _, cx| w.files_drop(vec![f.clone()], &root, cx));
    wait_for(cx, h, "in the folder", |_| shop.join("data.csv").exists());
    let _ = std::fs::remove_dir_all(&bin);
}
