//! Headless UI tests: the real Workspace in a test window, driven with real mouse and keyboard events
//! (gpui-kit's test harness). Run with: cargo test uitests -- --test-threads=1
use crate::ui::shell::Workspace;
use gpui_kit::test::TestWindowExt;
#[allow(unused_imports)] use crate::uihands::Hands;
use gpui_kit::{point, px, size, AnyWindowHandle, AppContext, ElementId, Entity, SharedString, TestAppContext};
use serde_json::json;

/// The test project's folder: one per test process (tests run in processes of their own at the same time).
pub fn uitest_proj() -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("tern-uitest-proj-{}", std::process::id())); let _ = std::fs::create_dir_all(&d); d }
pub fn state(msgs: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
    let root = uitest_proj(); let _ = std::fs::create_dir_all(&root);
    let _ = std::fs::write(root.join("a.py"), "def a():\n    return 1\n");
    let mut sess = json!({"id": "s", "title": "Test", "mode": "acceptEdits", "msgs": msgs, "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 1});
    if let (Some(o), Some(e)) = (sess.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
    json!({"projects": [{"id": "p", "name": "proj", "root": root.to_string_lossy(), "color": "#7aa2ff", "tabs": [], "sessions": [sess], "activeSession": "s", "split": "1", "panes": ["s"]}],
        "activeId": "p", "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "acceptEdits", "startModeAsk": true}, "layout": {"tree": 264, "claude": 600, "term": 240, "claudeDock": "side", "claudeH": 320, "claudeOpen": true}, "showTree": true})
}

/// (0.15.0) The project in its own folder (`tag`): for a test whose project's choices are read by folder (its network,
/// its Claude account), so no other test's window ever has a project there.
pub fn own_folder(st: &mut serde_json::Value, tag: &str) -> String {
    let root = std::env::temp_dir().join(format!("tern-uitest-{tag}-{}", std::process::id())); let _ = std::fs::create_dir_all(&root);
    let _ = std::fs::write(root.join("a.py"), "def a():\n    return 1\n");
    st["projects"][0]["root"] = serde_json::json!(root.to_string_lossy());
    root.to_string_lossy().to_string()
}
/// This test's own state file. Its name has the process's number, which the system gives out again: what an earlier test
/// with the same number left beside it (its chats, its lock) is taken away the first time it is asked for.
pub(crate) fn state_file() -> std::path::PathBuf {
    thread_local! { static CLEAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    let (dir, stem) = (std::env::temp_dir(), format!("tern-uitest-{}-{:?}", std::process::id(), std::thread::current().id()));
    if !CLEAN.with(|c| c.replace(true)) { for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() { if e.file_name().to_string_lossy().starts_with(&format!("{stem}.")) { let _ = std::fs::remove_file(e.path()); } } }
    dir.join(format!("{stem}.json"))
}
pub fn open(cx: &mut TestAppContext, st: serde_json::Value) -> (AnyWindowHandle, Entity<Workspace>) { open_sized(cx, st, 1440., 900.) }
pub fn open_sized(cx: &mut TestAppContext, st: serde_json::Value, w: f32, hgt: f32) -> (AnyWindowHandle, Entity<Workspace>) {
    let _guard = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner()); // the state file is read while the window opens
    let f = state_file();
    // database connections in a fixture go to this test's own connection store (Tern keeps them there, not in projects)
    let mut st = st;
    let mut store = crate::core::db::store::DbStore::default();
    if let Some(ps) = st["projects"].as_array_mut() { for p in ps {
        let root = p["root"].as_str().unwrap_or("").to_string();
        if let Some(o) = p.as_object_mut() {
            for c in o.remove("dbs").and_then(|v| serde_json::from_value::<Vec<crate::core::db::config::DbConn>>(v).ok()).unwrap_or_default() { store.put(Some(&root), c); }
            if let Some(cs) = o.remove("dbConsoles").and_then(|v| serde_json::from_value(v).ok()) { store.set_consoles(&root, cs); }
        } } }
    if let Some(g) = st["settings"].as_object_mut().and_then(|o| o.remove("dbsGlobal")) { for c in serde_json::from_value::<Vec<crate::core::db::config::DbConn>>(g).unwrap_or_default() { store.put(None, c); } }
    let stem = f.file_stem().unwrap().to_string_lossy().to_string();
    std::fs::write(f.with_file_name(format!("{stem}.databases.json")), serde_json::to_string(&store).unwrap()).unwrap();
    // a fixture that does not parse would make the app import the real web data instead: fail loudly
    if let Err(e) = serde_json::from_value::<crate::core::store::Saved>(st.clone()) { panic!("test state does not parse: {e}") }
    std::fs::write(&f, st.to_string()).unwrap();
    let _ = std::fs::remove_file(f.with_file_name(format!("{stem}.plan-limits.json"))); // this test's own plan windows: none yet
    unsafe { std::env::set_var("TERN_NATIVE_STATE", &f); }
    unsafe { std::env::set_var("TERN_NO_ENGINE", "1"); } // never reach a real Claude from UI tests
    // never your clipboard or your Trash
    unsafe { std::env::set_var("TERN_PASTEBOARD", format!("tern-uitest-{}", std::process::id())); std::env::set_var("TERN_TRASH_DIR", std::env::temp_dir().join(format!("tern-uitest-trash-{}", std::process::id()))); }
    cx.update(|cx| { crate::app::toolkit(cx); crate::ui::shell::bind_keys(cx); crate::ui::chat::bind_keys(cx); crate::ui::overlays::bind_keys(cx); crate::ui::choice::bind_keys(cx); crate::ui::webpanel::bind_keys(cx); crate::ui::actions::bind(cx, &crate::core::keymap::load().0);
        let _ = cx.text_system().add_fonts(crate::assets::FONTS.iter().map(|b| std::borrow::Cow::Borrowed(*b)).collect()); });
    let mut ws = None;
    let h = cx.open_window(size(px(w), px(hgt)), |window, cx| { let w = cx.new(|cx| Workspace::new(None, window, cx)); ws = Some(w.clone()); let root = crate::ui::wins::PanelWin::main(w, cx); gpui_component::Root::new(root, window, cx) });
    // this window's own connection store (a test of the other Mac's store sets a global path meanwhile)
    let own = f.with_file_name(format!("{stem}.databases.json"));
    if let Some(w) = &ws { cx.update(|cx| w.update(cx, |w, _| { if w.db.store_path != own { w.db.store_path = own.clone(); w.db.store_at = None; w.db_refresh_store(); } })); }
    cx.run_until_parked();
    (h.into(), ws.unwrap())
}
fn id(s: &str) -> ElementId { ElementId::Name(SharedString::from(s.to_string())) }
pub(crate) fn frame(cx: &mut TestAppContext, h: AnyWindowHandle) {
    // what the window's terminals' threads said meanwhile (termsurface::TEST_WAKES)
    cx.update_window(h, |root, _, cx| { if let Ok(r) = root.downcast::<gpui_component::Root>() { let v = r.read(cx).view().clone(); if let Some(w) = v.downcast::<crate::ui::wins::PanelWin>().ok().and_then(|p| p.read(cx).ws.upgrade()) { w.update(cx, |w, cx| w.pump_test_terms(cx)); } } }).unwrap();
    // as the app draws, then compared with the window built from scratch (uihands.rs)
    for _ in 0..2 { cx.update_window(h, |_, window, cx| window.app_frame(cx)).unwrap(); cx.run_until_parked(); }
    cx.update_window(h, |_, window, cx| window.checked_frame(cx)).unwrap(); }
fn draft(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String { cx.read(|cx| ws.read(cx).panes_ui.get("s").map(|u| u.input.read(cx).value().to_string()).unwrap_or_default()) }
pub(crate) fn focus_box(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>) {
    cx.update_window(h, |_, window, cx| { window.activate_window(); window.click(id("input-state"), cx); }).unwrap();
    frame(cx, h);
    let _ = ws;
}
pub(crate) fn input(cx: &mut TestAppContext, h: AnyWindowHandle, t: &str) { cx.update_window(h, |_, window, cx| window.hand_input(t, cx)).unwrap(); cx.run_until_parked(); }
pub(crate) fn press(cx: &mut TestAppContext, h: AnyWindowHandle, k: &str) { cx.update_window(h, |_, window, cx| window.hand_press(k, cx)).unwrap(); cx.run_until_parked(); frame(cx, h); }

#[gpui_kit::test]
fn selecting_across_messages_copies_the_text(cx: &mut TestAppContext) {
    let (h, _ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"Alpha answer line."},{"kind":"user","text":"second question"},{"kind":"text","text":"Omega answer line."}]), json!({})));
    frame(cx, h);
    let pr = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.contains(k)).map(|(_, b)| *b)).unwrap_or_else(|| panic!("{k} not drawn"));
    let (a, b) = (pr("s:1:md"), pr("s:3:md"));
    cx.update_window(h, |_, window, cx| window.hand_drag(point(a.origin.x + px(1.), a.origin.y + px(6.)), point(b.origin.x + b.size.width - px(2.), b.origin.y + b.size.height - px(4.)), cx)).unwrap();
    cx.run_until_parked();
    let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    assert!(clip.contains("Alpha answer line") && clip.contains("second question") && clip.contains("Omega"), "copied: {clip:?}");
}

#[gpui_kit::test]
fn the_message_box_keys_work_like_today(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"an older prompt"},{"kind":"text","text":"ok"}]), json!({})));
    frame(cx, h); focus_box(cx, h, &ws);
    // Option+Enter and Shift+Enter add a new line, Enter does not
    input(cx, h, "line one"); press(cx, h, "alt-enter"); input(cx, h, "two"); press(cx, h, "shift-enter"); input(cx, h, "three");
    assert_eq!(draft(cx, &ws), "line one\ntwo\nthree");
    // ↑ on the first line brings back the earlier prompt; ↓ restores the draft
    press(cx, h, "cmd-a"); press(cx, h, "backspace");
    assert_eq!(draft(cx, &ws), "");
    press(cx, h, "up");
    assert_eq!(draft(cx, &ws), "an older prompt");
    press(cx, h, "down");
    assert_eq!(draft(cx, &ws), "");
    // ⇧⇥ cycles the permission mode
    press(cx, h, "shift-tab");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().mode.clone()), "auto");
    // the / menu: typing filters, Enter picks; /model opens the model picker
    input(cx, h, "/mod"); frame(cx, h);
    assert_eq!(cx.update(|cx| ws.update(cx, |w, _| w.slash_items_pub("s").first().map(|x| x.0.clone()))), Some("model".to_string()), "command menu shows /model first");
    press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).choice.as_ref().map(|c| c.kind)), Some("model"));
    assert_eq!(draft(cx, &ws), "");
}

#[gpui_kit::test]
fn enter_sends_and_clears_the_box(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    frame(cx, h); focus_box(cx, h, &ws);
    input(cx, h, "hello there"); press(cx, h, "enter");
    let last = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.iter().find_map(|m| if let crate::core::claude::Msg::User { text, .. } = m { Some(text.clone()) } else { None }));
    assert_eq!(last.as_deref(), Some("hello there"));
    assert_eq!(draft(cx, &ws), "");
}

#[gpui_kit::test]
fn dragging_from_the_empty_margin_selects_from_the_nearest_line(cx: &mut TestAppContext) {
    let (h, _ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"Alpha answer line."},{"kind":"user","text":"second question"},{"kind":"text","text":"Omega answer line."}]), json!({})));
    frame(cx, h);
    let pr = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.contains(k)).map(|(_, b)| *b)).unwrap_or_else(|| panic!("{k} not drawn"));
    let (a, b) = (pr("s:1:md"), pr("s:3:md"));
    // start left of the text (the margin), end right of the last line, past its end
    cx.update_window(h, |_, window, cx| window.hand_drag(point(a.origin.x - px(8.), a.origin.y + px(6.)), point(b.origin.x + b.size.width + px(6.), b.origin.y + px(6.)), cx)).unwrap();
    cx.run_until_parked();
    let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    assert!(clip.starts_with("Alpha") && clip.contains("Omega answer line"), "copied: {clip:?}");
}

#[gpui_kit::test]
fn wide_chat_margin_drag_selects_text_not_the_whole_chat(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"Alpha answer line."},{"kind":"user","text":"second question"},{"kind":"text","text":"Omega answer line."}]), json!({}));
    st["layout"]["claudeMax"] = json!(true); st["showTree"] = json!(false);
    let (h, _ws) = open(cx, st);
    frame(cx, h);
    let pr = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.contains(k)).map(|(_, b)| *b)).unwrap_or_else(|| panic!("{k} not drawn"));
    let (a, b) = (pr("s:1:md"), pr("s:3:md"));
    assert!(a.origin.x > px(150.), "the chat is centred with wide margins: {:?}", a.origin.x);
    cx.update_window(h, |_, window, cx| window.hand_drag(point(a.origin.x - px(120.), a.origin.y + px(6.)), point(b.origin.x + b.size.width + px(100.), b.origin.y + px(6.)), cx)).unwrap();
    cx.run_until_parked();
    let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    assert!(clip.starts_with("Alpha") && clip.contains("Omega answer line") && !clip.contains("first question"), "copied: {clip:?}");
}

#[gpui_kit::test]
fn pasting_an_image_attaches_it_and_sends_it(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    frame(cx, h); focus_box(cx, h, &ws);
    // a 1x1 PNG
    let png: Vec<u8> = vec![0x89,0x50,0x4E,0x47,0x0D,0x0A,0x1A,0x0A,0,0,0,0x0D,0x49,0x48,0x44,0x52,0,0,0,1,0,0,0,1,8,6,0,0,0,0x1F,0x15,0xC4,0x89,0,0,0,0x0D,0x49,0x44,0x41,0x54,0x78,0x9C,0x63,0xF8,0xCF,0xC0,0xF0,0x1F,0,5,0,1,0xFF,0x89,0x99,0x3D,0x1D,0,0,0,0,0x49,0x45,0x4E,0x44,0xAE,0x42,0x60,0x82];
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png)));
    press(cx, h, "cmd-v");
    assert_eq!(cx.read(|cx| ws.read(cx).panes_ui["s"].imgs.len()), 1, "image attached");
    assert_eq!(draft(cx, &ws), "", "no text was pasted");
    input(cx, h, "what is this"); press(cx, h, "enter");
    let sent = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.iter().find_map(|m| if let crate::core::claude::Msg::User { text, images } = m { Some((text.clone(), images.len())) } else { None }));
    assert_eq!(sent, Some(("what is this".to_string(), 1)));
    assert_eq!(cx.read(|cx| ws.read(cx).panes_ui["s"].imgs.len()), 0);
}

fn sent(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<serde_json::Value> { cx.read(|cx| ws.read(cx).chat.test_sent.iter().filter_map(|l| serde_json::from_str(l).ok()).collect()) }

#[gpui_kit::test]
fn questions_are_answered_with_the_keyboard(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let q = json!({"questions":[{"question":"Which db?","header":"DB","options":[{"label":"Postgres"},{"label":"MySQL"}],"multiSelect":false},{"question":"Which cache?","header":"Cache","options":[{"label":"Redis"},{"label":"None"}],"multiSelect":false}]});
    let ask = json!({"kind":"ask","id":"req1","input": q, "questions": q["questions"], "state":"pending"});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"set it up"}, ask]), json!({"status":"waiting"})));
    frame(cx, h); frame(cx, h);
    press(cx, h, "2");            // Q1: MySQL, goes to Q2
    press(cx, h, "down"); press(cx, h, "enter"); // Q2: None, goes to Review
    press(cx, h, "enter");        // send
    let r = sent(cx, &ws).into_iter().find(|v| v["type"] == "control_response").expect("an answer went to Claude");
    assert_eq!(r["response"]["request_id"], "req1");
    assert_eq!(r["response"]["response"]["updatedInput"]["answers"], json!({"Which db?": "MySQL", "Which cache?": "None"}));
}

#[gpui_kit::test]
fn something_else_can_be_typed_in_the_question_card(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let q = json!({"questions":[{"question":"Which color?","header":"Color","options":[{"label":"Red"},{"label":"Blue"}],"multiSelect":false}]});
    let ask = json!({"kind":"ask","id":"req2","input": q, "questions": q["questions"], "state":"pending"});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"ask me"}, ask]), json!({"status":"waiting"})));
    frame(cx, h); frame(cx, h);
    press(cx, h, "3");            // the "something else" row takes the keyboard
    input(cx, h, "Green"); press(cx, h, "enter");
    let r = sent(cx, &ws).into_iter().find(|v| v["type"] == "control_response").expect("an answer went to Claude");
    assert_eq!(r["response"]["response"]["updatedInput"]["answers"], json!({"Which color?": "Green"}));
    assert!(cx.read(|cx| matches!(ws.read(cx).sess("s").unwrap().convo.msgs[1], crate::core::claude::Msg::Ask { state: crate::core::claude::AskState::Answered, .. })));
}

/// A question Claude asks can be copied: its text selected by dragging, or all of it (with the options) by Copy. Picking
/// an option with a click still works, and a drag over an option's text selects it without picking it.
#[gpui_kit::test]
fn a_question_card_can_be_selected_and_copied(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let q = json!({"questions":[{"question":"Which database should the app use?","header":"DB","options":[{"label":"Postgres","description":"Relational, robust"},{"label":"MySQL"}],"multiSelect":false}]});
    let ask = json!({"kind":"ask","id":"req3","input": q, "questions": q["questions"], "state":"pending"});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"ask me"}, ask]), json!({"status":"waiting"})));
    frame(cx, h); frame(cx, h);
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn"));
    // drag over the question text
    let qb = get("s:1:aq");
    let (a, b) = (point(qb.origin.x + px(2.), qb.origin.y + px(8.)), point(qb.origin.x + px(120.), qb.origin.y + px(8.)));
    cx.update_window(h, |_, window, cx| window.hand_drag(a, b, cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    let sel = cx.update_window(h, |_, window, cx| gpui_base::TextSelection::selected_text(window, cx)).unwrap();
    assert!(!sel.trim().is_empty() && "Which database should the app use?".starts_with(sel.trim()), "the question's text is selected: {sel:?}");
    // a drag over an option's text selects it and does not answer
    let ob = get("s:1:qo0.0");
    let (a, b) = (point(ob.origin.x + px(60.), ob.origin.y + ob.size.height / 2. - px(6.)), point(ob.origin.x + px(110.), ob.origin.y + ob.size.height / 2. - px(6.)));
    cx.update_window(h, |_, window, cx| window.hand_drag(a, b, cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    let sel = cx.update_window(h, |_, window, cx| gpui_base::TextSelection::selected_text(window, cx)).unwrap();
    assert!(!sel.trim().is_empty() && "Postgres".contains(sel.trim()), "the option's text is selected: {sel:?}");
    assert!(sent(cx, &ws).iter().all(|v| v["type"] != "control_response"), "selecting an option's text does not answer");
    // Copy: everything, with the options
    click(cx, h, "s:1:acopy");
    let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    assert_eq!(clip, "DB: Which database should the app use?\n1. Postgres — Relational, robust\n2. MySQL");
    // a click on an option still picks it (a one-question card answers at once)
    cx.update_window(h, |_, window, cx| gpui_base::TextSelection::clear(window, cx)).unwrap();
    click(cx, h, "s:1:qo0.1");
    let r = sent(cx, &ws).into_iter().find(|v| v["type"] == "control_response").expect("the click answered");
    assert_eq!(r["response"]["response"]["updatedInput"]["answers"], json!({"Which database should the app use?": "MySQL"}));
}

pub(crate) fn click(cx: &mut TestAppContext, h: AnyWindowHandle, name: &str) {
    frame(cx, h);
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn; drawn: {:?}", crate::ui::kit::PROBES.with(|p| p.borrow().keys().cloned().collect::<Vec<_>>())));
    let c = point(b.origin.x + b.size.width / 2., b.origin.y + b.size.height / 2.);
    cx.update_window(h, |_, window, cx| window.hand_drag(c, c, cx)).unwrap();
    cx.run_until_parked(); frame(cx, h);
}

#[gpui_kit::test]
fn permission_and_plan_cards_answer_claude(cx: &mut TestAppContext) {
    let perm = json!({"kind":"perm","id":"p1","tool":"Bash","input":{"command":"ls"},"suggestions":[{"type":"addRules"}],"state":"pending"});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"go"}, perm]), json!({"status":"waiting"})));
    click(cx, h, "s:1:always");
    let r = sent(cx, &ws).into_iter().find(|v| v["type"] == "control_response").expect("answer sent");
    assert_eq!(r["response"]["response"]["behavior"], "allow");
    assert_eq!(r["response"]["response"]["updatedPermissions"], json!([{"type":"addRules"}]));
    assert!(cx.read(|cx| matches!(&ws.read(cx).sess("s").unwrap().convo.msgs[1], crate::core::claude::Msg::Perm { state: crate::core::claude::PermState::Allowed, note: Some(n), .. } if n == "always")));
}

#[gpui_kit::test]
fn a_plan_can_be_sent_back_with_feedback(cx: &mut TestAppContext) {
    let plan = json!({"kind":"plan","id":"pl1","plan":"1. Do it\n2. Test it","state":"pending"});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"plan it"}, plan]), json!({"status":"waiting", "mode": "plan"})));
    click(cx, h, "s:1:pc");                       // Keep planning…
    input(cx, h, "Add a rollback step");
    click(cx, h, "s:1:fbs");                      // Send feedback
    let r = sent(cx, &ws).into_iter().find(|v| v["type"] == "control_response").expect("answer sent");
    assert_eq!(r["response"]["response"], json!({"behavior": "deny", "message": "Add a rollback step"}));
}

#[gpui_kit::test]
fn approving_a_plan_with_auto_edit_sets_the_mode(cx: &mut TestAppContext) {
    let plan = json!({"kind":"plan","id":"pl2","plan":"1. Do it","state":"pending"});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"plan it"}, plan]), json!({"status":"waiting", "mode": "plan"})));
    click(cx, h, "s:1:pa");
    let r = sent(cx, &ws).into_iter().find(|v| v["type"] == "control_response").expect("answer sent");
    assert_eq!(r["response"]["response"]["updatedPermissions"], json!([{"type":"setMode","mode":"acceptEdits","destination":"session"}]));
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().mode.clone()), "acceptEdits");
}

#[gpui_kit::test]
fn chips_and_split_buttons_work(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"},{"kind":"text","text":"hello"}]), json!({})));
    click(cx, h, "mode-s");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().mode.clone()), "auto");
    // (0.15.0) one engine: no engine chip, no CLI screen button, no "Continue in a terminal"
    for gone in ["engine-s", "cliscreen-s", "toterm-s"] { assert!(probe_at(gone).is_none(), "{gone} is gone"); }
    click(cx, h, "sp-2c");
    assert_eq!(cx.read(|cx| { let p = ws.read(cx).project().unwrap().clone(); (p.split.clone(), p.sessions.len()) }), ("2c".to_string(), 2));
    click(cx, h, "sp-4");
    assert_eq!(cx.read(|cx| crate::ui::chat::logic::pane_ids(ws.read(cx).project().unwrap()).len()), 4);
    click(cx, h, "sp-1");
    assert_eq!(cx.read(|cx| crate::ui::chat::logic::pane_ids(ws.read(cx).project().unwrap()).len()), 1);
    click(cx, h, "new-session");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().sessions.len()), 5);
}

/// (0.15.0) A command only Claude Code's interactive CLI has (claude-commands.toml, kind "cli") is not in the / menu,
/// also when Claude Code lists it; typed anyway, the chat answers in one line and nothing goes to Claude.
#[gpui_kit::test]
fn a_cli_only_command_says_to_run_claude_in_a_terminal(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let cli_only: Vec<String> = crate::core::commands::manifest().commands.iter().filter(|c| c.kind == crate::core::commands::Kind::Cli && !c.hidden).map(|c| c.name.clone()).collect();
    assert!(cli_only.iter().any(|n| n == "heapdump"), "the list has CLI-only commands: {cli_only:?}");
    // Claude Code's own list (its start) names them too: the menu still leaves them out
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(s) = w.sess_mut("s") { s.convo.info.get_or_insert_with(Default::default).slash = cli_only.clone(); } }));
    for n in &cli_only {
        let items = cx.update(|cx| ws.update(cx, |w, cx| { w.set_draft("s", format!("/{n}"), cx); w.slash_items_pub("s") }));
        assert!(!items.iter().any(|i| &i.0 == n), "/{n} is not in the / menu: {items:?}");
    }
    cx.update(|cx| ws.update(cx, |w, _| w.chat.test_sent.clear()));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_command("s", "heapdump", "", window, cx))).unwrap();
    let last = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.last().cloned());
    assert!(matches!(&last, Some(crate::core::claude::Msg::Notice { text }) if text == "Run `claude` in a terminal for this one."), "one line says where: {last:?}");
    assert!(cx.read(|cx| ws.read(cx).chat.test_sent.is_empty()), "nothing goes to Claude");
}

#[gpui_kit::test]
fn vim_keys_edit_the_message_box(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); st["settings"]["vimInput"] = json!(true);
    let (h, ws) = open(cx, st);
    frame(cx, h); focus_box(cx, h, &ws);
    input(cx, h, "hello world");
    press(cx, h, "escape");            // normal mode
    press(cx, h, "0"); press(cx, h, "x"); // delete 'h'
    assert_eq!(draft(cx, &ws), "ello world");
    press(cx, h, "w"); press(cx, h, "i"); input(cx, h, "big "); // insert before "world"
    assert_eq!(draft(cx, &ws), "ello big world");
    press(cx, h, "escape"); press(cx, h, "o"); input(cx, h, "second");
    assert_eq!(draft(cx, &ws), "ello big world\nsecond");
    press(cx, h, "escape"); press(cx, h, "k"); press(cx, h, "d"); press(cx, h, "d");
    assert_eq!(draft(cx, &ws), "second");
}

#[gpui_kit::test]
fn jump_buttons_move_between_your_messages(cx: &mut TestAppContext) {
    let mut msgs = vec![];
    for i in 0..12 { msgs.push(json!({"kind":"user","text": format!("question {i}")})); msgs.push(json!({"kind":"text","text": format!("answer {i}\n\n{}", "long line of text. ".repeat(40))})); }
    let (h, ws) = open(cx, state(json!(msgs), json!({})));
    frame(cx, h); frame(cx, h);
    let top = |cx: &mut TestAppContext| cx.read(|cx| { let u = &ws.read(cx).panes_ui["s"]; u.scroller.read(cx).logical_scroll_top().item_ix });
    let at_end = top(cx);
    assert!(at_end >= 15, "starts at the latest: {at_end}");
    click(cx, h, "jumpup-s"); let a = top(cx);
    assert!(a % 2 == 0 && a < at_end + 1, "on a message of yours: {a}");
    click(cx, h, "jumpup-s"); let b = top(cx);
    assert_eq!(b, a - 2, "one message up");
    click(cx, h, "jumpdown-s");
    assert_eq!(top(cx), a, "and back down");
}

#[gpui_kit::test]
fn clicking_a_file_name_in_a_reply_opens_it(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"where?"},{"kind":"text","text":"It is in `a.py` now."}]), json!({})));
    frame(cx, h); frame(cx, h);
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.contains("s:1:md")).map(|(_, b)| *b)).unwrap();
    // "It is in " is about 9 characters: click a little to the right of that
    for dx in [70.0f32, 80., 90., 100.] {
        let pt = point(b.origin.x + px(dx), b.origin.y + px(10.));
        cx.update_window(h, |_, window, cx| window.hand_drag(pt, pt, cx)).unwrap(); cx.run_until_parked();
        if cx.read(|cx| ws.read(cx).project().unwrap().active.clone()).is_some() { break }
    }
    let active = cx.read(|cx| ws.read(cx).project().unwrap().active.clone()).unwrap_or_default();
    assert!(active.ends_with("/a.py"), "opened: {active:?}");
}

#[gpui_kit::test]
fn panel_edges_resize_and_panes_swap_by_dragging(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"one"}]), json!({}));
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(json!({"id": "s2", "title": "Second", "mode": "acceptEdits", "msgs": [], "status": "idle", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0}));
    st["projects"][0]["split"] = json!("2c"); st["projects"][0]["panes"] = json!(["s", "s2"]);
    let a = uitest_proj().join("a.py").to_string_lossy().to_string();
    st["projects"][0]["tabs"] = json!([{"path": a}]); st["projects"][0]["active"] = json!(a);
    let (h, ws) = open(cx, st);
    frame(cx, h); frame(cx, h);
    let pr = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn"));
    let before = cx.read(|cx| ws.read(cx).saved.layout.claude);
    let r = pr("rz-claude"); let c = point(r.origin.x + px(4.), r.origin.y + px(100.));
    cx.update_window(h, |_, window, cx| window.hand_drag(c, point(c.x - px(110.), c.y), cx)).unwrap(); cx.run_until_parked();
    let after = cx.read(|cx| ws.read(cx).saved.layout.claude);
    assert!((after - before - 100.).abs() < 2., "the Claude panel grew by the drag (zoom 1.1): {before} → {after}");
    // drag the first pane's grip onto the second pane
    let g = pr("grip-s"); let to = pr("grip-s2");
    let from = point(g.origin.x + g.size.width / 2., g.origin.y + g.size.height / 2.);
    cx.update_window(h, |_, window, cx| window.hand_drag(from, point(to.origin.x + px(200.), to.origin.y + px(200.)), cx)).unwrap(); cx.run_until_parked();
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().panes.clone()), vec!["s2".to_string(), "s".to_string()]);
}

#[gpui_kit::test]
fn review_reverts_only_the_selected_change(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("tern-uitest-git-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
    let r = root.to_string_lossy().to_string();
    let git = |a: &[&str]| { std::process::Command::new("git").arg("-C").arg(&r).args(a).output().unwrap(); };
    std::fs::write(root.join("f.txt"), "one\ntwo\nthree\nfour\nfive\nsix\nseven\n").unwrap();
    git(&["init", "-q"]); git(&["-c", "user.email=t@t", "-c", "user.name=t", "add", "."]); git(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "init"]);
    std::fs::write(root.join("f.txt"), "ONE\ntwo\nthree\nfour\nfive\nsix\nSEVEN\n").unwrap();
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(r);
    let (h, ws) = open(cx, st);
    cx.update(|cx| ws.update(cx, |w, cx| { w.refresh_git(); w.center = crate::ui::shell::Center::Review; cx.notify(); }));
    frame(cx, h); frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { let st = w.review_ui.as_ref().unwrap().state.clone(); st.update(cx, |s, cx| s.set_selected_lines(Some(gpui_component::diff::DiffLineRange::new("f.txt", gpui_component::diff::DiffSide::Modified, 7, 7)), cx)); }));
    cx.update(|cx| ws.update(cx, |w, cx| w.revert_selection(cx)));
    assert_eq!(std::fs::read_to_string(root.join("f.txt")).unwrap(), "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\n");
}

/// Touch (0.7.2): each change in Review has ↶ in the gutter; a tap reverts that change only.
#[gpui_kit::test]
fn a_tap_on_a_changes_revert_mark_reverts_it(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("tern-uitest-hunk-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
    let r = root.to_string_lossy().to_string();
    let git = |a: &[&str]| { std::process::Command::new("git").arg("-C").arg(&r).args(a).output().unwrap(); };
    let body: String = (1..=30).map(|i| format!("line {i}\n")).collect();
    std::fs::write(root.join("f.txt"), &body).unwrap();
    git(&["init", "-q"]); git(&["-c", "user.email=t@t", "-c", "user.name=t", "add", "."]); git(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "init"]);
    std::fs::write(root.join("f.txt"), body.replace("line 2\n", "LINE TWO\n").replace("line 28\n", "LINE 28\n")).unwrap();
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(r);
    let (h, ws) = open(cx, st);
    cx.update(|cx| ws.update(cx, |w, cx| { w.refresh_git(); w.center = crate::ui::shell::Center::Review; cx.notify(); }));
    frame(cx, h); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).review_ui.as_ref().map(|u| u.hunks.len()).unwrap_or(0)), 2, "two changes");
    click(cx, h, "rvh-0");
    let now = std::fs::read_to_string(root.join("f.txt")).unwrap();
    let _ = std::fs::remove_dir_all(&root);
    assert!(now.contains("line 2\n") && now.contains("LINE 28\n"), "only the first change was reverted: {now}");
}

fn open_editor_with(cx: &mut TestAppContext, text: &str) -> (AnyWindowHandle, Entity<Workspace>, String) {
    let f = std::env::temp_dir().join(format!("tern-uitest-ed-{}-{:?}.ts", std::process::id(), std::thread::current().id())); std::fs::write(&f, text).unwrap();
    let path = f.to_string_lossy().to_string();
    let mut st = state(json!([]), json!({})); st["projects"][0]["tabs"] = json!([{"path": path}]); st["projects"][0]["active"] = json!(path);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(0..0, cx); }); }).unwrap();
    frame(cx, h);
    (h, ws, path)
}
pub(crate) fn ed(cx: &mut TestAppContext, ws: &Entity<Workspace>, path: &str) -> String { cx.read(|cx| ws.read(cx).editors.docs[path].state.read(cx).value().to_string()) }

#[gpui_kit::test]
fn jetbrains_editor_shortcuts_edit_the_code(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_with(cx, "let a = 1;\nlet b = 2;\nlet c = 3;\n");
    let keys = |cx: &mut TestAppContext, id: &str| cx.read(|cx| ws.read(cx).keymap.iter().find(|a| a.id == id).and_then(|a| a.keys.first().cloned()).and_then(|k| crate::core::keymap::to_gpui(&k)).unwrap_or_else(|| panic!("{id} has a key")));
    let k = keys(cx, "CommentByLineComment"); press(cx, h, &k);
    assert_eq!(ed(cx, &ws, &path), "// let a = 1;\nlet b = 2;\nlet c = 3;\n", "comment");
    press(cx, h, &k);
    assert_eq!(ed(cx, &ws, &path), "let a = 1;\nlet b = 2;\nlet c = 3;\n", "uncomment");
    let k = keys(cx, "EditorDuplicate"); press(cx, h, &k);
    assert_eq!(ed(cx, &ws, &path), "let a = 1;\nlet a = 1;\nlet b = 2;\nlet c = 3;\n", "duplicate");
    let k = keys(cx, "EditorDeleteLine"); press(cx, h, &k);
    assert_eq!(ed(cx, &ws, &path), "let a = 1;\nlet b = 2;\nlet c = 3;\n", "delete line");
    let k = keys(cx, "MoveLineDown"); press(cx, h, &k);
    assert_eq!(ed(cx, &ws, &path), "let a = 1;\nlet c = 3;\nlet b = 2;\n", "move line down (the caret is on line 2 after delete)");
    let k = keys(cx, "MoveLineUp"); press(cx, h, &k);
    assert_eq!(ed(cx, &ws, &path), "let a = 1;\nlet b = 2;\nlet c = 3;\n", "move line up");
    let k = keys(cx, "EditorJoinLines"); press(cx, h, &k);
    assert_eq!(ed(cx, &ws, &path), "let a = 1;\nlet b = 2; let c = 3;\n", "join lines");
    // select "let", then the next two occurrences: three cursors
    cx.update_window(h, |_, _, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| x.set_selected_range(1..1, cx)); }).unwrap();
    let k = keys(cx, "SelectNextOccurrence"); press(cx, h, &k); press(cx, h, &k); press(cx, h, &k);
    assert_eq!(cx.read(|cx| ws.read(cx).editors.docs[&path].state.read(cx).selections().len()), 3, "multi-cursor on every `let`");
}

#[gpui_kit::test]
fn back_and_forward_return_to_the_previous_file(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_with(cx, "one\n");
    let other = uitest_proj().join("a.py").to_string_lossy().to_string();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&other, window, cx))).unwrap(); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Back", window, cx))).unwrap(); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(path.clone()));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Forward", window, cx))).unwrap(); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(other));
}

/// (0.14.0, the owner's report) /model ticks the model the session runs: started with "opus" it ticked "Default
/// (recommended)", also after tapping Opus. Claude Code's real list (values, resolvedModel) is recorded in
/// tests/claude-cli/list_models_values.json.
#[gpui_kit::test]
fn the_model_list_ticks_the_model_that_runs(cx: &mut TestAppContext) {
    let list: serde_json::Value = serde_json::from_str(include_str!("../tests/claude-cli/list_models_values.json")).unwrap();
    let (h, ws) = open(cx, state(json!([]), json!({})));
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.test_answers.insert("list_models".into(), list.clone()); w.sess_mut("s").unwrap().model_pref = Some("opus".into()); }));
    frame(cx, h);
    let ticked = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_choice("model", "s", window, cx))).unwrap();
        cx.run_until_parked(); frame(cx, h);
        let on = cx.read(|cx| ws.read(cx).choice.as_ref().unwrap().items.iter().filter(|i| i.on).map(|i| i.name.clone()).collect());
        cx.update(|cx| ws.update(cx, |w, _| w.choice = None));
        on
    };
    assert_eq!(ticked(cx), vec!["Opus 5.5"], "an alias ticks its own row, not Default");
    cx.update(|cx| ws.update(cx, |w, _| w.sess_mut("s").unwrap().model_pref = Some("claude-opus-5-5".into())));
    assert_eq!(ticked(cx), vec!["Opus 5.5"], "a full id too");
    cx.update(|cx| ws.update(cx, |w, _| { let s = w.sess_mut("s").unwrap(); s.model_pref = Some("opus[1m]".into()); s.convo.model = Some("claude-opus-5-5[1m]".into()); }));
    assert_eq!(ticked(cx), vec!["Opus 5.5"], "with a suffix");
    // a tap on Sonnet, then the list again
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_choice("model", "s", window, cx))).unwrap(); cx.run_until_parked(); frame(cx, h);
    input(cx, h, "Sonnet 5.5"); frame(cx, h); press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().model_pref.clone()), Some("sonnet".into()));
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.model.clone()), None, "what runs is asked again");
    assert_eq!(ticked(cx), vec!["Sonnet 5.5"], "the tapped model, at once");
    // nothing chosen: Default, unless Claude Code says another model runs
    cx.update(|cx| ws.update(cx, |w, _| { let s = w.sess_mut("s").unwrap(); s.model_pref = None; s.convo.model = Some("claude-opus-5-5".into()); }));
    assert_eq!(ticked(cx), vec!["Default (recommended)"]);
    cx.update(|cx| ws.update(cx, |w, _| w.sess_mut("s").unwrap().convo.model = Some("claude-haiku-5-5".into())));
    assert_eq!(ticked(cx), vec!["Haiku 5.5"], "the model that really runs");
}

/// (0.14.1, the owner's report: "it changed by itself to Sonnet") A session's own model and effort start its Claude
/// every time (a restart as after an update, a resume, a restart for a new effort), never the app's default; a session
/// with no choice starts with the app's default, and that is what it shows; Default picked on purpose lets Claude Code
/// decide.
#[gpui_kit::test]
fn a_session_starts_with_its_own_model_every_time(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({"modelPref": "opus", "effort": "medium", "cliId": "cid-1"}));
    st["settings"]["model"] = json!("sonnet"); st["settings"]["effort"] = json!("high");
    let (h, ws) = open(cx, st);
    let opts = |cx: &mut TestAppContext, ws: &Entity<Workspace>| cx.read(|cx| { let o = ws.read(cx).start_opts("s").unwrap(); (o.model, o.effort, o.resume) });
    assert_eq!(opts(cx, &ws), (Some("opus".into()), Some("medium".into()), Some("cid-1".into())), "resumed with its own model and effort");
    let args = cx.read(|cx| crate::core::engine::live_args(&ws.read(cx).start_opts("s").unwrap()));
    assert!(args.windows(2).any(|a| a[0] == "--model" && a[1] == "opus") && args.windows(2).any(|a| a[0] == "--effort" && a[1] == "medium"), "{args:?}");
    // Tern restarted (an update): the saved state opens again
    let saved = cx.read(|cx| serde_json::to_value(&ws.read(cx).saved).unwrap());
    let (_h2, ws2) = open(cx, saved);
    assert_eq!(opts(cx, &ws2).0, Some("opus".into()), "after a restart");
    // a new effort restarts its Claude: same model
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.live.insert("s".into()); w.set_effort("s", "max", cx); }));
    assert_eq!(opts(cx, &ws).0, Some("opus".into())); assert_eq!(opts(cx, &ws).1, Some("max".into()));
    // the chip says what it starts with
    frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).session_model("s")), Some("opus".into()));
    // no choice of its own: the app's default, shown and started alike
    cx.update(|cx| ws.update(cx, |w, _| { let s = w.sess_mut("s").unwrap(); s.model_pref = None; s.effort = None; }));
    assert_eq!(opts(cx, &ws).0, Some("sonnet".into())); assert_eq!(opts(cx, &ws).1, Some("high".into()));
    assert_eq!(cx.read(|cx| ws.read(cx).session_model("s")), Some("sonnet".into()));
    // Default picked on purpose: Claude Code decides (no --model), not the app's default
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.live.remove("s"); w.set_model("s", "", cx); w.set_effort("s", "", cx); }));
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().model_pref.clone()), Some("default".into()));
    assert_eq!(opts(cx, &ws).0, None); assert_eq!(opts(cx, &ws).1, None);
}

/// (0.14.1) A /model click is kept at once and said when Claude Code confirms it (running, busy); before the first
/// message it is simply the next start's model. When Claude Code does not confirm, the choice stays and the toast says
/// it applies from the next start. A start that comes back on another model is switched once, and the chat says so. A
/// turn that also used another model (a subagent) does not change the session's model.
#[gpui_kit::test]
fn a_model_click_is_kept_confirmed_and_never_lost(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    frame(cx, h);
    let sent = |cx: &mut TestAppContext, m: &str| cx.read(|cx| ws.read(cx).chat.test_sent.iter().filter(|l| l.contains("\"set_model\"") && l.contains(&format!("\"model\":\"{m}\""))).count());
    let toast = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()).unwrap_or_default());
    // before the first message: kept, nothing to tell
    cx.update(|cx| ws.update(cx, |w, cx| w.set_model("s", "opus", cx)));
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().model_pref.clone()), Some("opus".into()));
    assert_eq!(sent(cx, "opus"), 0); assert_eq!(toast(cx), "Model: Opus");
    // running: told, and said once Claude Code confirms
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.live.insert("s".into()); w.chat.test_answers.insert("set_model".into(), json!({})); w.set_model("s", "sonnet", cx); }));
    cx.run_until_parked();
    assert_eq!(sent(cx, "sonnet"), 1); assert_eq!(toast(cx), "Model: Sonnet");
    assert_eq!(cx.read(|cx| ws.read(cx).chat.model_change.get("s").cloned()), Some(crate::core::models::Change::Confirmed("sonnet".into())), "requested, then confirmed");
    // busy, and no confirmation: still kept, and said to apply from the next start
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.test_answers.remove("set_model"); w.sess_mut("s").unwrap().convo.status = crate::core::session::Status::Working; w.set_model("s", "opus", cx); }));
    cx.run_until_parked();
    assert_eq!(sent(cx, "opus"), 1);
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().model_pref.clone()), Some("opus".into()));
    assert!(toast(cx).contains("from the next start"), "{}", toast(cx));
    assert_eq!(cx.read(|cx| ws.read(cx).chat.model_change.get("s").cloned()), Some(crate::core::models::Change::NotConfirmed("opus".into())), "not confirmed: kept for the next start");
    assert_eq!(cx.read(|cx| ws.read(cx).start_opts("s").unwrap().model), Some("opus".into()));
    // a new start that comes back on another model: switched once, said in the chat
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.model_fixed.remove("s"); w.chat.test_answers.insert("set_model".into(), json!({})); w.sess_mut("s").unwrap().convo.status = crate::core::session::Status::Done; }));
    let init = crate::core::claude::Ev::Init { session_id: "cid".into(), model: Some("claude-sonnet-5-5".into()), info: Default::default() };
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.apply_ev("s", init.clone(), window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!(sent(cx, "opus"), 2, "told to switch to its model");
    let notices = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.iter().filter_map(|m| match m { crate::core::claude::Msg::Notice { text } => Some(text.clone()), _ => None }).collect::<Vec<_>>());
    let n = notices(cx);
    assert!(n.iter().any(|t| t.starts_with("Claude Code switched to Sonnet 5.5: this session's model is Opus")), "said plainly: {n:?}");
    assert!(n.iter().any(|t| t.starts_with("Asked Claude Code to use Opus again: it confirmed")), "and said once confirmed: {n:?}");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.apply_ev("s", init.clone(), window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!(sent(cx, "opus"), 2, "once per start, never a loop");
    assert_eq!(notices(cx).len(), n.len(), "the same switch is said once");
    // (0.14.1, Claude Code's own fallback: an Opus usage limit reached, it answers with Sonnet without a word) back on
    // Opus, then a reply from Sonnet in the middle of the session: said plainly, once; each turn shows its model
    let opus = crate::core::claude::Ev::Model { model: "claude-opus-5-5".into() };
    let sonnet = crate::core::claude::Ev::Model { model: "claude-sonnet-5-5".into() };
    for e in [opus.clone(), sonnet.clone(), sonnet.clone()] { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.apply_ev("s", e, window, cx))).unwrap(); }
    cx.run_until_parked();
    let n2 = notices(cx);
    assert_eq!(n2.len(), n.len() + 1, "one more notice for the fallback: {n2:?}");
    assert!(n2.last().unwrap().starts_with("Claude Code switched to Sonnet 5.5"));
    assert_eq!(cx.read(|cx| ws.read(cx).session_model("s")), Some("claude-sonnet-5-5".into()), "the chip shows what really answers");
    // its replies come from Opus; the turn also used Sonnet (a subagent): the session's model stays Opus
    for line in [r#"{"type":"assistant","parent_tool_use_id":null,"message":{"model":"claude-opus-5-5","content":[{"type":"text","text":"hi"}]}}"#,
        r#"{"type":"assistant","parent_tool_use_id":"toolu_1","message":{"model":"claude-sonnet-5-5","content":[{"type":"text","text":"sub"}]}}"#,
        r#"{"type":"result","total_cost_usd":0.01,"duration_ms":10,"num_turns":1,"usage":{},"modelUsage":{"claude-haiku-5-5":{"contextWindow":200000},"claude-opus-5-5":{"contextWindow":1000000},"claude-sonnet-5-5":{"contextWindow":200000}}}"#] {
        let evs = crate::core::claude::parse(line, "/tmp");
        for e in evs { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.apply_ev("s", e, window, cx))).unwrap(); }
    }
    // (the manager's report: the chip showed Opus during the turn and Sonnet after it: the result's modelUsage {haiku,
    // opus, sonnet} never says which model answered)
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.model.clone()), Some("claude-opus-5-5".into()));
    assert_eq!(cx.read(|cx| ws.read(cx).session_model("s")), Some("claude-opus-5-5".into()), "the chip and /model's Current show Opus after the turn");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.window), Some(1_000_000), "its own model's window");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_choice("model", "s", window, cx))).unwrap(); cx.run_until_parked();
    assert!(cx.read(|cx| ws.read(cx).choice.as_ref().map(|c| c.note.clone()).unwrap_or_default()).contains("opus-5-5"), "/model's Current: Opus");
    cx.update(|cx| ws.update(cx, |w, _| w.choice = None));
    clear_probes(); frame(cx, h);
    let turn = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.iter().rposition(|m| matches!(m, crate::core::claude::Msg::Turn { .. }))).unwrap();
    assert!(drawn(&format!("s:{turn}:model")), "each answer shows the model that really answered");
}

/// (0.14.1, the owner's exact steps on 0.14.0) Sonnet chosen and answering, then /model opus and Opus answering, then
/// the turn's result whose modelUsage is the session's whole summary {sonnet, opus}: the chip, /model's Current and the
/// turn's footer say Opus, also after the session is opened again from the saved state.
#[gpui_kit::test]
fn the_chip_says_opus_after_sonnet_then_opus_and_a_cumulative_result(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    frame(cx, h);
    let feed = |cx: &mut TestAppContext, line: &str| { for e in crate::core::claude::parse(line, "/tmp") { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.apply_ev("s", e, window, cx))).unwrap(); } cx.run_until_parked(); };
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.live.insert("s".into()); w.chat.test_answers.insert("set_model".into(), json!({})); w.set_model("s", "sonnet", cx); }));
    cx.run_until_parked();
    feed(cx, r#"{"type":"assistant","parent_tool_use_id":null,"message":{"model":"claude-sonnet-5-5","content":[{"type":"text","text":"from sonnet"}]}}"#);
    feed(cx, r#"{"type":"result","total_cost_usd":0.01,"duration_ms":10,"num_turns":1,"usage":{},"modelUsage":{"claude-sonnet-5-5":{"contextWindow":200000}}}"#);
    assert_eq!(cx.read(|cx| ws.read(cx).session_model("s")), Some("claude-sonnet-5-5".into()));
    // /model opus, Opus answers; the result's summary lists both models (Claude Code's, cumulative)
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_command("s", "model", "opus", window, cx))).unwrap();
    cx.run_until_parked();
    feed(cx, r#"{"type":"assistant","parent_tool_use_id":null,"message":{"model":"claude-opus-5-5","content":[{"type":"text","text":"from opus"}]}}"#);
    feed(cx, r#"{"type":"result","total_cost_usd":0.03,"duration_ms":10,"num_turns":1,"usage":{},"modelUsage":{"claude-sonnet-5-5":{"contextWindow":200000},"claude-opus-5-5":{"contextWindow":1000000}}}"#);
    let check = |cx: &mut TestAppContext, ws: &Entity<Workspace>, when: &str| {
        assert_eq!(cx.read(|cx| ws.read(cx).session_model("s")), Some("claude-opus-5-5".into()), "{when}: the chip says Opus");
        let footer = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.iter().rev().find_map(|m| match m { crate::core::claude::Msg::Turn { model, .. } => Some(model.clone()), _ => None })).flatten();
        assert_eq!(footer.map(|m| crate::core::models::short(&m)), Some("Opus 5.5".into()), "{when}: the turn's footer says Opus");
    };
    check(cx, &ws, "after the turn");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_choice("model", "s", window, cx))).unwrap(); cx.run_until_parked();
    assert!(cx.read(|cx| ws.read(cx).choice.as_ref().map(|c| c.note.clone()).unwrap_or_default()).contains("opus-5-5"), "/model's Current: Opus");
    cx.update(|cx| ws.update(cx, |w, _| w.choice = None));
    // opened again from the saved state
    let saved = cx.read(|cx| serde_json::to_value(&ws.read(cx).saved).unwrap());
    let (_h2, ws2) = open(cx, saved);
    check(cx, &ws2, "reopened");
    assert_eq!(cx.read(|cx| ws2.read(cx).start_opts("s").unwrap().model), Some("opus".into()), "reopened: it starts with Opus");
}

#[gpui_kit::test]
fn effort_and_model_pickers_work_by_keyboard(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    frame(cx, h); focus_box(cx, h, &ws);
    input(cx, h, "/effort"); press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).choice.as_ref().map(|c| c.kind)), Some("effort"));
    press(cx, h, "down"); press(cx, h, "down"); press(cx, h, "enter"); // Default → Low → Medium
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().effort.clone()), Some("medium".into()));
    assert!(cx.read(|cx| ws.read(cx).choice.is_none()), "the picker closed");
    // typing filters; an unknown id is offered as is
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_choice("model", "s", window, cx))).unwrap(); frame(cx, h);
    input(cx, h, "sonnet 5"); frame(cx, h); press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().model_pref.clone()), Some("claude-sonnet-5-5".into()));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_choice("model", "s", window, cx))).unwrap(); frame(cx, h);
    input(cx, h, "my-model-x"); frame(cx, h); press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().model_pref.clone()), Some("my-model-x".into()));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_choice("effort", "s", window, cx))).unwrap(); frame(cx, h);
    press(cx, h, "escape");
    assert!(cx.read(|cx| ws.read(cx).choice.is_none()), "Esc closes");
}

#[gpui_kit::test]
fn go_to_declaration_works_without_a_language_server(cx: &mut TestAppContext) {
    let dir = uitest_proj(); std::fs::write(dir.join("lib.ts"), "export function computeTotal(a: number) {\n  return a;\n}\n").unwrap();
    let (h, ws, path) = open_editor_with(cx, "import { computeTotal } from './lib';\ncomputeTotal(1);\n");
    let _ = path;
    // the project root of the test state is tern-uitest-proj; the edited file lives in the temp dir, so open it there
    let user = dir.join("use.ts"); std::fs::write(&user, "computeTotal(1);\n").unwrap(); let user = user.to_string_lossy().to_string();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&user, window, cx); let st = w.editors.docs[&user].state.clone(); st.update(cx, |s, cx| s.set_selected_range(3..3, cx)); })).unwrap(); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("GotoDeclaration", window, cx))).unwrap(); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(dir.join("lib.ts").to_string_lossy().to_string()));
}

/// A real mouse press and release on a probed element (any button, any click count).
fn mouse(cx: &mut TestAppContext, h: AnyWindowHandle, name: &str, button: gpui_kit::MouseButton, clicks: usize) {
    frame(cx, h);
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn"));
    let position = point(b.origin.x + b.size.width / 2., b.origin.y + b.size.height / 2.);
    for n in 1..=clicks {
        cx.update_window(h, |_, window, cx| {
            window.dispatch_event(gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent { button, position, modifiers: Default::default(), click_count: n, first_mouse: false }), cx);
            window.dispatch_event(gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button, position, modifiers: Default::default(), click_count: n }), cx);
        }).unwrap();
        cx.run_until_parked();
    }
    frame(cx, h);
}

fn two_sessions() -> serde_json::Value {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    let mut b = st["projects"][0]["sessions"][0].clone(); b["id"] = json!("s2"); b["title"] = json!("Second");
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(b);
    st
}

#[gpui_kit::test]
fn right_click_a_session_tab_to_rename_it(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, two_sessions());
    frame(cx, h);
    mouse(cx, h, "stab-s2", gpui_kit::MouseButton::Right, 1);
    assert_eq!(cx.read(|cx| ws.read(cx).chat.sess_menu.as_ref().map(|m| m.0.clone())), Some("s2".into()), "the tab's menu opens");
    click(cx, h, "sm-rename");
    assert!(cx.read(|cx| ws.read(cx).chat.sess_menu.is_none()), "the menu closes");
    // the name is selected: typing replaces it; Enter keeps it
    input(cx, h, "Payments refactor"); press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s2").unwrap().title.clone()), "Payments refactor");
    assert!(cx.read(|cx| ws.read(cx).chat.sess_rename.is_none()));
    // double-click renames too; Esc cancels
    mouse(cx, h, "stab-s", gpui_kit::MouseButton::Left, 2);
    assert_eq!(cx.read(|cx| ws.read(cx).chat.sess_rename.as_ref().map(|m| m.0.clone())), Some("s".into()));
    input(cx, h, "never mind"); press(cx, h, "escape");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().title.clone()), "Test");
    // Close other sessions
    mouse(cx, h, "stab-s", gpui_kit::MouseButton::Right, 1);
    click(cx, h, "sm-others");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().sessions.iter().map(|x| x.id.clone()).collect::<Vec<_>>()), vec!["s".to_string()]);
}

#[gpui_kit::test]
fn a_project_tab_is_renamed_and_only_its_label_changes(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("c1", "dev")])); st["projects"][0]["name"] = json!(uitest_proj().file_name().unwrap().to_string_lossy());
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let before = cx.read(|cx| { let p = ws.read(cx).project().unwrap(); (p.id.clone(), p.root.clone()) });
    let conns = cx.read(|cx| ws.read(cx).db_conns().len());
    assert_eq!(conns, 1, "the project's database connection");
    // right-click → Rename…: the name is selected, typing replaces it, Enter keeps it
    mouse(cx, h, "ptab-p", gpui_kit::MouseButton::Right, 1);
    assert_eq!(cx.read(|cx| ws.read(cx).proj_menu.as_ref().map(|m| m.0.clone())), Some("p".into()), "the tab's menu opens");
    assert!(crate::ui::kit::PROBES.with(|x| !x.borrow().contains_key("pm-folder-name")), "not renamed yet: no way back to offer");
    click(cx, h, "pm-rename");
    assert!(cx.read(|cx| ws.read(cx).proj_menu.is_none()), "the menu closes");
    input(cx, h, "  Shop   API  "); press(cx, h, "enter");
    let after = cx.read(|cx| { let p = ws.read(cx).project().unwrap(); (p.name.clone(), p.id.clone(), p.root.clone()) });
    assert_eq!(after.0, "Shop API", "one line, spaces tidied");
    assert_eq!((after.1, after.2), before, "the same project: same id, same folder");
    assert_eq!(cx.read(|cx| ws.read(cx).db_conns().len()), conns, "its databases stay (they belong to its folder)");
    assert!(cx.read(|cx| ws.read(cx).chat.dirty), "saved with the window");
    // (0.9.3) a double-click only switches: no rename
    mouse(cx, h, "ptab-p", gpui_kit::MouseButton::Left, 2);
    assert!(cx.read(|cx| ws.read(cx).proj_rename.is_none()), "a double-click does not rename");
    // Rename… then Escape keeps the name it had
    mouse(cx, h, "ptab-p", gpui_kit::MouseButton::Right, 1); click(cx, h, "pm-rename");
    assert_eq!(cx.read(|cx| ws.read(cx).proj_rename.as_ref().map(|m| m.0.clone())), Some("p".into()));
    input(cx, h, "never mind"); press(cx, h, "escape");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().name.clone()), "Shop API");
    // renamed: "Use the folder's name" gives the folder's name back
    mouse(cx, h, "ptab-p", gpui_kit::MouseButton::Right, 1);
    click(cx, h, "pm-folder-name");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().name.clone()), uitest_proj().file_name().unwrap().to_string_lossy());
    // an emptied name is the folder's name too
    mouse(cx, h, "ptab-p", gpui_kit::MouseButton::Right, 1); click(cx, h, "pm-rename");
    assert!(cx.read(|cx| ws.read(cx).proj_rename.is_some()), "renaming");
    press(cx, h, "backspace"); press(cx, h, "enter");
    assert!(cx.read(|cx| ws.read(cx).proj_rename.is_none()), "done");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().name.clone()), uitest_proj().file_name().unwrap().to_string_lossy());
}

#[test]
fn a_projects_folder_name_on_this_mac_or_another() {
    use crate::ui::shell::folder_name;
    assert_eq!(folder_name("/Users/me/code/shop/"), "shop");
    assert_eq!(folder_name(&crate::core::remote::join("abc", "/home/me/shop")), "shop");
    assert_eq!(folder_name(&crate::core::remote::join("abc", "/")), "/");
}

#[gpui_kit::test]
fn closing_the_last_session_hides_the_chat(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, two_sessions());
    frame(cx, h);
    click(cx, h, "sx-s2");
    assert!(cx.read(|cx| ws.read(cx).show_claude), "another session is left: the chat stays");
    click(cx, h, "sx-s");
    assert!(cx.read(|cx| !ws.read(cx).show_claude), "no session left: the chat hides");
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().sessions.is_empty()), "no empty session is made in its place");
}

#[gpui_kit::test]
fn the_composer_row_never_breaks_in_a_narrow_chat(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({"mode": "auto", "cost": 372.55}));
    let f = format!("{}/a.py", st["projects"][0]["root"].as_str().unwrap());
    st["projects"][0]["tabs"] = json!([{"path": f.clone()}]); st["projects"][0]["active"] = json!(f); st["layout"]["claude"] = json!(470);
    let (h, _ws) = open(cx, st);
    frame(cx, h);
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn: {:?}", crate::ui::kit::PROBES.with(|p| p.borrow().keys().cloned().collect::<Vec<_>>())));
    let (folder, send, mode, model, comp) = (get("folder-s"), get("send-s"), get("mode-s"), get("model-s"), get("comp-s"));
    let mid = |b: gpui_kit::Bounds<gpui_kit::Pixels>| f32::from(b.origin.y + b.size.height / 2.);
    let right = |b: gpui_kit::Bounds<gpui_kit::Pixels>| b.origin.x + b.size.width;
    assert!(right(send) < px(1440.) && comp.size.width < px(520.), "the chat is narrow: {comp:?}");
    // nothing is cut off: the mode and model chips are whole and inside the chat
    assert!(mode.size.width > px(60.) && right(mode) <= right(comp) && right(model) <= right(comp), "mode {mode:?} model {model:?} pane {comp:?}");
    // items wrap one by one (the_toolbar_is_tidy_at_every_width); send is at the right edge
    assert!(mid(model) <= mid(send) + 2., "model is not below send: {model:?} {send:?}");
    assert!(right(comp) - right(send) < px(40.), "send is at the right: {send:?} {comp:?}");
}

#[gpui_kit::test]
fn a_new_version_is_offered_and_waits_for_claude(cx: &mut TestAppContext) {
    use crate::ui::update::St;
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let l = crate::core::update::Latest { version: "9.9.9".into(), notes: "- Session tabs can be renamed\n- Faster start".into(), zip: "file:///nonexistent.zip".into(), sha256: "x".into(), pkg: None, date: None, size: None };
    cx.update(|cx| ws.update(cx, |w, cx| { w.upd.st = St::Available(l.clone()); w.upd.card = true; cx.notify(); }));
    frame(cx, h);
    // Later: the card goes, the status bar keeps a reminder that brings it back
    click(cx, h, "upd-later");
    assert!(cx.read(|cx| !ws.read(cx).upd.card));
    click(cx, h, "st-update");
    assert!(cx.read(|cx| ws.read(cx).upd.card));
    // Claude is working: updating waits for it (nothing is downloaded or restarted yet)
    cx.update(|cx| ws.update(cx, |w, cx| { w.sess_mut("s").unwrap().convo.status = crate::core::session::Status::Working; cx.notify(); }));
    click(cx, h, "upd-now");
    assert_eq!(cx.read(|cx| ws.read(cx).upd.st.clone()), St::Waiting(l.clone()));
    click(cx, h, "upd-cancel");
    assert_eq!(cx.read(|cx| ws.read(cx).upd.st.clone()), St::Available(l));
}

#[gpui_kit::test]
fn check_for_updates_from_the_menu(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    frame(cx, h);
    // the Tern menu's item: an app-level action (as main() registers it), with nothing focused
    cx.update(|cx| { cx.on_action(|_: &crate::ui::update::CheckUpdates, cx| crate::ui::shell::with_ws(cx, |w, _, cx| w.check_updates(true, cx))); });
    cx.update_window(h, |_, window, cx| window.dispatch_action(Box::new(crate::ui::update::CheckUpdates), cx)).unwrap();
    cx.run_until_parked();
    assert!(cx.read(|cx| matches!(ws.read(cx).upd.st, crate::ui::update::St::Checking | crate::ui::update::St::Failed(..) | crate::ui::update::St::UpToDate | crate::ui::update::St::Available(_))), "a check started");
}

#[gpui_kit::test]
fn the_settings_window_scrolls_to_the_end(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); st["settings"]["uiZoom"] = json!(1.1); // the default zoom
    // a laptop-sized window: the settings must still fit, and scroll to their last row
    let (h, ws) = open_sized(cx, st, 1280., 720.);
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    // the longest category, opened from its name on the left
    frame(cx, h); click(cx, h, "set-tab-claude");
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn"));
    let (body, before) = (get("set-body"), get("set-ctl:Vim keys in the message box"));
    assert!(body.origin.y + body.size.height <= px(720.), "the settings window fits in the Tern window: {body:?}");
    let at = point(body.origin.x + body.size.width / 2., body.origin.y + body.size.height / 2.);
    for _ in 0..10 {
        cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent { position: at, delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-300.))), ..Default::default() }), cx); }).unwrap();
        frame(cx, h);
    }
    let after = get("set-ctl:Vim keys in the message box");
    assert!(after.origin.y <= before.origin.y, "scrolling reaches the last row: {before:?} → {after:?}");
    assert!(after.origin.y + after.size.height <= body.origin.y + body.size.height + px(1.), "the last row is in view: {after:?} in {body:?}");
}

fn pos_of(name: &str) -> gpui_kit::Point<gpui_kit::Pixels> {
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn"));
    point(b.origin.x + b.size.width / 2., b.origin.y + b.size.height / 2.)
}
fn long_chat() -> serde_json::Value {
    let mut msgs = vec![];
    for i in 0..40 { msgs.push(json!({"kind":"user","text":format!("question {i}")})); msgs.push(json!({"kind":"text","text":format!("answer {i}\n\nline two\n\nline three")})); }
    state(json!(msgs), json!({}))
}
fn wheel(cx: &mut TestAppContext, h: AnyWindowHandle, at: gpui_kit::Point<gpui_kit::Pixels>, dy: f32) {
    cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent { position: at, delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(dy))), ..Default::default() }), cx); }).unwrap();
    frame(cx, h);
}
/// Which answer is lowest on screen, and where: if the chat scrolls, this changes.
fn last_answer_y(cx: &mut TestAppContext, h: AnyWindowHandle) -> (usize, gpui_kit::Pixels) {
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().retain(|k, _| !(k.starts_with("s:") && k.ends_with(":md"))));
    frame(cx, h);
    crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(k, _)| k.starts_with("s:") && k.ends_with(":md")).map(|(k, b)| (k.split(':').nth(1).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0), b.origin.y)).max_by_key(|x| x.0)).expect("an answer is drawn")
}

#[gpui_kit::test]
fn a_popup_keeps_clicks_and_scrolling_away_from_what_is_behind(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, long_chat());
    frame(cx, h);
    let new_btn = pos_of("new-session");
    let chat_spot = { let b = crate::ui::kit::PROBES.with(|p| p.borrow().get("comp-s").copied()).expect("composer"); point(b.origin.x + px(40.), b.origin.y - px(150.)) };
    let before = last_answer_y(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h);
    // scrolling over the dimmed background does not scroll the chat behind it
    for _ in 0..5 { wheel(cx, h, chat_spot, 400.); }
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, _| { let _ = window; assert!(w.overlay.is_some(), "settings still open"); })).unwrap();
    // a click on the dimmed background closes the popup, and does not press the button behind it
    let n = cx.read(|cx| ws.read(cx).project().unwrap().sessions.len());
    cx.update_window(h, |_, window, cx| window.hand_drag(new_btn, new_btn, cx)).unwrap(); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).overlay.is_none()), "the click closed the popup");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().sessions.len()), n, "the New session button behind the popup was not pressed");
    assert_eq!(last_answer_y(cx, h), before, "the chat behind the popup did not scroll");
    // control: without the popup, the same scrolling does move the chat
    for _ in 0..5 { wheel(cx, h, chat_spot, 400.); }
    assert_ne!(last_answer_y(cx, h), before, "control: the chat scrolls when nothing covers it");
}

#[gpui_kit::test]
fn a_chat_screen_keeps_scrolling_away_from_the_conversation(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, long_chat());
    frame(cx, h);
    let before = last_answer_y(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.open_screen("s", "cost", cx)));
    frame(cx, h);
    let spot = { let b = crate::ui::kit::PROBES.with(|p| p.borrow().get("comp-s").copied()); b.map(|b| point(b.origin.x + px(40.), b.origin.y - px(150.))).unwrap_or(point(px(900.), px(400.))) };
    for _ in 0..5 { wheel(cx, h, spot, 400.); }
    cx.update(|cx| ws.update(cx, |w, cx| w.close_screen("s", cx)));
    assert_eq!(last_answer_y(cx, h), before, "the conversation under the screen did not scroll");
    for _ in 0..5 { wheel(cx, h, spot, 400.); }
    assert_ne!(last_answer_y(cx, h), before, "control: the conversation scrolls when no screen covers it");
}

#[gpui_kit::test]
fn settings_fit_a_narrow_window_sideways(cx: &mut TestAppContext) { settings_fit(cx, 900.) }
#[gpui_kit::test]
fn settings_fit_the_narrowest_window(cx: &mut TestAppContext) { settings_fit(cx, 800.) }
#[gpui_kit::test]
fn settings_fit_with_a_long_project_name(cx: &mut TestAppContext) { settings_fit_named(cx, 1000., "orca-blue-orig-facility-sme") }
#[gpui_kit::test]
fn settings_fit_with_a_long_project_name_narrow(cx: &mut TestAppContext) { settings_fit_named(cx, 800., "orca-blue-orig-facility-sme") }
fn settings_fit(cx: &mut TestAppContext, width: f32) { settings_fit_named(cx, width, "proj") }
fn settings_fit_named(cx: &mut TestAppContext, width: f32, name: &str) {
    let mut st = state(json!([]), json!({})); st["settings"]["uiZoom"] = json!(1.1); st["projects"][0]["name"] = json!(name);
    let (h, ws) = open_sized(cx, st, width, 720.);
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h);
    let right = |b: gpui_kit::Bounds<gpui_kit::Pixels>| b.origin.x + b.size.width;
    // every category: its window fits, and every control is inside it
    let mut total = 0;
    for (id, _) in crate::ui::overlays::SETTINGS_TABS {
        cx.update(|cx| ws.update(cx, |w, cx| { if let Some(o) = w.overlay.as_mut() { o.tab = id.to_string(); } cx.notify(); }));
        clear_probes(); frame(cx, h);
        let body = crate::ui::kit::PROBES.with(|p| p.borrow().get("set-body").copied()).expect("settings drawn");
        assert!(body.origin.x >= px(0.) && right(body) <= px(width), "{id}: the settings window fits the Tern window: {body:?}");
        let ctls: Vec<(String, gpui_kit::Bounds<gpui_kit::Pixels>)> = crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(k, _)| k.starts_with("set-ctl:")).map(|(k, b)| (k.clone(), *b)).collect());
        for (k, b) in &ctls { assert!(b.origin.x >= body.origin.x && right(*b) <= right(body) + px(1.), "{id}: {k} is cut off: {b:?} outside {body:?}"); }
        total += ctls.len();
    }
    assert!(total > 20, "settings rows are drawn ({total})");
}


/// (0.14.1) A tab drag reads the pointer on the desktop, never a window's event: a test that drags gives the window a
/// fake desktop (the main window at its top left, so its points are the desktop's) and moves its pointer with each
/// event, as a hand moves the real one.
pub fn fake_desk(cx: &mut TestAppContext) -> std::rc::Rc<crate::ui::desk::FakeDesk> {
    let d = std::rc::Rc::new(crate::ui::desk::FakeDesk::new(vec![crate::ui::desk::one_display()]));
    d.set_frame(crate::ui::wins::MAIN, crate::ui::desk::drect(0., 0., 1440., 900.));
    let d2 = d.clone();
    cx.update(|cx| { if let Some(ws) = cx.try_global::<crate::ui::shell::WsHandle>().and_then(|h| h.0.upgrade()) { ws.update(cx, |w, _| w.wins.desk = d2); } });
    d
}
/// Drag from one point of the main window to another (press, moves, let go), the desktop's pointer with it.
pub fn drag_on_desk(cx: &mut TestAppContext, h: AnyWindowHandle, from: gpui_kit::Point<gpui_kit::Pixels>, to: gpui_kit::Point<gpui_kit::Pixels>) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    let d = fake_desk(cx);
    let at = |p: gpui_kit::Point<gpui_kit::Pixels>| crate::ui::desk::dpt(f32::from(p.x), f32::from(p.y));
    let ev = |cx: &mut TestAppContext, e: PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); cx.run_until_parked(); };
    d.press(at(from));
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    for i in 1..=4 { let t = i as f32 / 4.; let p = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t); d.point(at(p)); ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() })); frame(cx, h); }
    d.release();
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers: Modifiers::default(), click_count: 1 }));
    frame(cx, h);
}

/// The left end (`-1`) or right end (`1`) of a drawn element, a little inside it: where a hand lets a tab go to put it
/// before or after another (tabs move live while dragged, so their middles move).
fn end_of(name: &str, side: f32) -> gpui_kit::Point<gpui_kit::Pixels> {
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn"));
    point(if side < 0. { b.origin.x + px(4.) } else { b.origin.x + b.size.width - px(4.) }, b.origin.y + b.size.height / 2.)
}
fn center_of(name: &str) -> gpui_kit::Point<gpui_kit::Pixels> {
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn"));
    point(b.origin.x + b.size.width / 2., b.origin.y + b.size.height / 2.)
}

#[gpui_kit::test]
fn session_tabs_reorder_by_dragging(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    for (id, title) in [("s2", "Second"), ("s3", "Third")] { let mut b = st["projects"][0]["sessions"][0].clone(); b["id"] = json!(id); b["title"] = json!(title); st["projects"][0]["sessions"].as_array_mut().unwrap().push(b); }
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let order = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).project().unwrap().sessions.iter().map(|x| x.id.clone()).collect::<Vec<_>>());
    // the third tab onto the first: it becomes first
    let (from, to) = (center_of("stab-s3"), end_of("stab-s", -1.));
    drag_on_desk(cx, h, from, to);
    assert_eq!(order(cx), ["s3", "s", "s2"]);
    // and the (now first) tab back onto the last: it becomes last
    let (from, to) = (center_of("stab-s3"), end_of("stab-s2", 1.));
    drag_on_desk(cx, h, from, to);
    assert_eq!(order(cx), ["s", "s2", "s3"]);
    // a click is still a click
    click(cx, h, "stab-s2");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active_session.clone()), Some("s2".into()));
    assert_eq!(order(cx), ["s", "s2", "s3"], "clicking does not move tabs");
}

#[gpui_kit::test]
fn file_tabs_reorder_by_dragging(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    let root = st["projects"][0]["root"].as_str().unwrap().to_string();
    for f in ["a.py", "b.py", "c.py"] { std::fs::write(format!("{root}/{f}"), "x = 1\n").unwrap(); }
    st["projects"][0]["tabs"] = json!(["a.py", "b.py", "c.py"].iter().map(|f| json!({"path": format!("{root}/{f}")})).collect::<Vec<_>>());
    st["projects"][0]["active"] = json!(format!("{root}/a.py"));
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let names = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().map(|t| t.path.rsplit('/').next().unwrap().to_string()).collect::<Vec<_>>());
    let (from, to) = (center_of(&format!("tab:{root}/c.py")), end_of(&format!("tab:{root}/a.py"), -1.));
    drag_on_desk(cx, h, from, to);
    assert_eq!(names(cx), ["c.py", "a.py", "b.py"]);
    // a file tab cannot be dropped onto a session tab (or the other way round)
    let (from, to) = (center_of(&format!("tab:{root}/b.py")), center_of("stab-s"));
    drag_on_desk(cx, h, from, to);
    assert_eq!(names(cx), ["c.py", "a.py", "b.py"]);
}

pub(crate) fn drawn(name: &str) -> bool { crate::ui::kit::PROBES.with(|p| p.borrow().contains_key(name)) }
pub(crate) fn clear_probes() { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); }

#[gpui_kit::test]
fn without_claude_code_the_chat_says_what_to_do(cx: &mut TestAppContext) {
    use crate::core::claude_health::Health;
    let (h, ws) = open(cx, state(json!([]), json!({})));
    frame(cx, h);
    // not installed: the card offers to install; a message is not sent, and stays in the box
    cx.update(|cx| ws.update(cx, |w, cx| w.set_health(Health::Missing, cx)));
    clear_probes(); frame(cx, h);
    assert!(drawn("hc-install") && drawn("hc-again") && !drawn("hc-hide"), "install card, no Not now");
    focus_box(cx, h, &ws); input(cx, h, "hello"); press(cx, h, "enter");
    assert_eq!(draft(cx, &ws), "hello", "the message stays in the box");
    assert!(cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.is_empty()), "nothing was sent to a missing Claude Code: {:?}", cx.read(|cx| serde_json::to_string(&*ws.read(cx).sess("s").unwrap().convo.msgs.iter().cloned().collect::<Vec<_>>()).unwrap()));
    // Tern's own screens still open
    press(cx, h, "cmd-a"); press(cx, h, "backspace"); input(cx, h, "/cost"); press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).panes_ui["s"].screen.clone()), Some("cost".into()));
    // signed out: a sign-in card that can be put away; sending still tries (Claude may have other credentials)
    cx.update(|cx| ws.update(cx, |w, cx| { w.close_screen("s", cx); w.set_health(Health::SignedOut { version: "2.1.340".into() }, cx); }));
    clear_probes(); frame(cx, h);
    assert!(drawn("hc-signin") && drawn("hc-hide"));
    // a project that runs with a key or token does not need this device's sign-in
    let key = format!("health-{}", std::process::id());
    cx.update(|cx| ws.update(cx, |w, cx| { crate::core::claude_keys::add(&mut w.saved.settings, &key, "sk-ant-oat01-test-only").unwrap(); w.saved.projects[0].claude_key = Some(key.clone()); cx.notify(); }));
    clear_probes(); frame(cx, h);
    assert!(!drawn("hc-signin"), "no sign-in card for a project on a token");
    cx.update(|cx| ws.update(cx, |w, cx| { w.saved.projects[0].claude_key = None; let _ = crate::core::claude_keys::remove(&mut w.saved.settings, &key, &[]); cx.notify(); }));
    clear_probes(); frame(cx, h);
    assert!(drawn("hc-signin"));
    click(cx, h, "hc-hide"); clear_probes(); frame(cx, h);
    assert!(!drawn("hc-signin"), "Not now hides it");
    // too old: an update card
    cx.update(|cx| ws.update(cx, |w, cx| w.set_health(Health::Old { version: "1.0.88".into() }, cx)));
    clear_probes(); frame(cx, h);
    assert!(drawn("hc-update"), "a new problem shows again even after Not now");
    // ready: no card
    cx.update(|cx| ws.update(cx, |w, cx| w.set_health(Health::Ok { version: "2.1.340".into() }, cx)));
    clear_probes(); frame(cx, h);
    assert!(!drawn("hc-update") && !drawn("hc-install") && !drawn("hc-signin"));
}

/// First run, step by step with a fake Claude Code: a fix runs in the terminal, Tern notices the next step by itself
/// (updated, now sign in: a button again, not "Waiting…"), then the sign-in, and the card goes.
#[gpui_kit::test]
fn tern_notices_each_step_of_setting_up_claude_code(cx: &mut TestAppContext) {
    use crate::core::claude_health::Health;
    if ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY"].iter().any(|k| std::env::var(k).is_ok()) { return } // counts as signed in
    let _g = crate::backend::CLAUDE_BIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-first-run-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
    let f = d.join("claude"); let at = d.to_string_lossy().to_string();
    std::fs::write(&f, format!(r#"#!/bin/sh
case "$1 $2" in
  "--version "*) if [ -e '{at}/new' ]; then echo '2.1.354 (Claude Code)'; else echo '1.0.88 (Claude Code)'; fi;;
  "update "*) touch '{at}/new';;
  "auth login") touch '{at}/in';;
  "auth status") if [ -e '{at}/in' ]; then echo '{{"loggedIn": true}}'; else echo '{{"loggedIn": false, "apiProvider": "firstParty"}}'; exit 1; fi;;
esac
"#)).unwrap();
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    unsafe { std::env::set_var("TERN_CLAUDE_BIN", &f); }
    let (h, ws) = open(cx, state(json!([]), json!({})));
    cx.update(|cx| ws.update(cx, |w, cx| w.set_health(crate::core::claude_health::check(), cx)));
    clear_probes(); frame(cx, h);
    let step = |cx: &mut TestAppContext, button: &str, made: &str| {
        assert!(drawn(button), "{button}");
        click(cx, h, button);
        assert!(cx.read(|cx| ws.read(cx).chat.health_polling), "Tern waits for {made}");
        let t0 = std::time::Instant::now();
        while !d.join(made).exists() { assert!(t0.elapsed().as_secs() < 20, "the terminal ran {button}"); cx.run_until_parked(); frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(50)); }
        cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked();
        clear_probes(); frame(cx, h);
        assert!(!cx.read(|cx| ws.read(cx).chat.health_polling), "noticed {made}");
    };
    step(cx, "hc-update", "new");
    assert_eq!(cx.read(|cx| ws.read(cx).chat.health.clone()), Some(Health::SignedOut { version: "2.1.354".into() }));
    step(cx, "hc-signin", "in");
    assert_eq!(cx.read(|cx| ws.read(cx).chat.health.clone()), Some(Health::Ok { version: "2.1.354".into() }));
    assert!(!drawn("hc-signin") && !drawn("hc-update"));
    unsafe { std::env::remove_var("TERN_CLAUDE_BIN"); }
    let _ = std::fs::remove_dir_all(&d);
}

#[gpui_kit::test]
fn a_screen_whose_data_fails_offers_claude_codes_own(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { w.open_screen("s", "usage", cx); if let Some(u) = w.panes_ui.get_mut("s") { u.screen_data = Some(std::rc::Rc::new(Err("unknown request get_usage".into()))); } cx.notify(); }));
    clear_probes(); frame(cx, h);
    assert!(drawn("scr-own"), "Use Claude Code's own /usage");
}

/// (0.14.2, the owner: "/usage with a token shows nothing") /usage with Claude Code's recorded answers: signed in with
/// claude.ai, get_usage's plan and windows; a token from `claude setup-token`, get_usage has no limits (what Claude
/// Code really answers): before an answer one line says when they come, after one the 5-hour and weekly windows Claude
/// Code sent with it show, with their resets; an API key, one line (no plan limits) and the session's cost. One
/// account's limits never show for another.
#[gpui_kit::test]
fn usage_shows_the_plan_limits_for_a_token_an_api_key_and_a_sign_in(cx: &mut TestAppContext) {
    let rec = |n: &str| -> serde_json::Value { serde_json::from_str(&std::fs::read_to_string(format!("{}/tests/claude-cli/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap() };
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    let (tok, api) = (format!("usage-tok-{}", std::process::id()), format!("usage-api-{}", std::process::id()));
    cx.update(|cx| ws.update(cx, |w, _| { crate::core::claude_keys::add(&mut w.saved.settings, &tok, "sk-ant-oat01-test-only").unwrap(); crate::core::claude_keys::add(&mut w.saved.settings, &api, "sk-ant-api03-test-only").unwrap(); }));
    let show = |cx: &mut TestAppContext, answer: serde_json::Value, key: Option<String>| {
        cx.update(|cx| ws.update(cx, |w, cx| { w.chat.test_answers.insert("get_usage".into(), answer); w.saved.projects[0].claude_key = key; w.close_screen("s", cx); w.open_screen("s", "usage", cx); }));
        cx.run_until_parked(); clear_probes(); frame(cx, h); frame(cx, h);
    };
    // signed in with claude.ai: its plan and windows
    let mut login = rec("get_usage.json"); login["subscription_type"] = json!("max");
    show(cx, login, None);
    assert!(drawn("scr-row:Plan") && drawn("usage-limit:5-hour window") && drawn("usage-limit:Weekly window"), "the plan and its windows");
    assert!(!drawn("usage-note:None"));
    // a token, before Claude answered: one line, never an empty screen
    show(cx, rec("get_usage_token.json"), Some(tok.clone()));
    assert!(drawn("usage-note:FirstMessage"), "says the limits come with Claude's first answer");
    assert!(!drawn("usage-limit:5-hour window"));
    // Claude answers: its stream brings the plan's windows; /usage shows them
    let ev = rec("rate_limit_event.json").to_string();
    for e in crate::core::claude::parse(&ev, "/") { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.apply_ev("s", e, window, cx))).unwrap(); }
    show(cx, rec("get_usage_token.json"), Some(tok.clone()));
    assert!(drawn("usage-limit:5-hour window") && drawn("usage-limit:Weekly window"), "the 5-hour and weekly windows");
    assert!(!drawn("usage-note:FirstMessage"));
    assert!(drawn("meter-s"), "the message box's meter shows the token's 5-hour window too");
    // an API key: no plan limits in one line, the session's cost; the token's windows are not this account's
    show(cx, rec("get_usage_apikey.json"), Some(api.clone()));
    assert!(drawn("usage-note:ApiKey") && drawn("scr-row:This session"), "no plan limits, and the session's cost");
    assert!(!drawn("usage-limit:5-hour window"), "another account's limits never show");
    cx.update(|cx| ws.update(cx, |w, _| { w.saved.projects[0].claude_key = None; let _ = crate::core::claude_keys::remove(&mut w.saved.settings, &tok, &[]); let _ = crate::core::claude_keys::remove(&mut w.saved.settings, &api, &[]); }));
}

#[gpui_kit::test]
fn a_slow_update_shows_its_progress_and_can_be_cancelled(cx: &mut TestAppContext) {
    let _turn = crate::core::update::PROGRESS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use crate::ui::update::St;
    let (h, ws) = open(cx, state(json!([]), json!({})));
    let l = crate::core::update::Latest { version: "9.9.9".into(), notes: String::new(), zip: "file:///nonexistent.zip".into(), sha256: "x".into(), pkg: None, date: None, size: Some(17_000_000) };
    let got = Some(crate::core::update::Progress { got: 6_500_000, total: Some(17_000_000), rate: 12_000.0 });
    cx.update(|cx| ws.update(cx, |w, cx| { w.upd.got = got; w.upd.st = St::Downloading(l.clone()); w.upd.card = true; cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("upd-progress")), "the card shows the progress");
    click(cx, h, "upd-cancel-dl");
    assert_eq!(cx.read(|cx| ws.read(cx).upd.st.clone()), St::Available(l), "Cancel goes back to the offer (the next try continues the download)");
}

/// The text of every user message that would have gone to Claude.
fn sent_texts(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    sent(cx, ws).into_iter().filter(|v| v["type"] == "user").filter_map(|v| v["message"]["content"].as_str().map(String::from)).collect()
}
fn show_screen(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, sc: &str, data: serde_json::Value) {
    // Claude Code answers these commands at once; without a Claude in tests, end the "turn" by hand
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(s) = w.sess_mut("s") { s.convo.status = crate::core::session::Status::Done; } }));
    cx.update(|cx| ws.update(cx, |w, cx| w.open_screen("s", sc, cx)));
    cx.run_until_parked(); // its request to Claude Code ends first (there is none in tests), then the sample answer
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(u) = w.panes_ui.get_mut("s") { u.screen_data = Some(std::rc::Rc::new(Ok(data))); } cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
}

#[gpui_kit::test]
fn the_command_screens_send_the_right_commands(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"},{"kind":"text","text":"hello"}]), json!({})));
    frame(cx, h);
    // /advisor: the current one is marked; picking another sends /advisor <model>
    show_screen(cx, h, &ws, "advisor", json!({"applied": {"advisor": "opus"}}));
    assert!(drawn("adv-opus") && drawn("adv-off"));
    click(cx, h, "adv-sonnet");
    // /autocompact: the presets are a share of the context window
    show_screen(cx, h, &ws, "autocompact", json!({"autoCompactThreshold": 967000, "maxTokens": 1000000, "isAutoCompactEnabled": true, "autocompactSource": "model-default"}));
    click(cx, h, "ac-70");
    show_screen(cx, h, &ws, "autocompact", json!({"autoCompactThreshold": 700000, "maxTokens": 1000000, "isAutoCompactEnabled": true, "autocompactSource": "settings"}));
    click(cx, h, "ac-0");
    // /insights and /recap run Claude Code's own command
    show_screen(cx, h, &ws, "recap", serde_json::Value::Null); click(cx, h, "cmd-run");
    // /skill-doctor lists skills by size, and can ask Claude Code which are unused
    show_screen(cx, h, &ws, "skilldoctor", json!({"skills": {"includedSkills": 2, "tokens": 300, "skillFrontmatter": [{"name": "small", "tokens": 100, "source": "user"}, {"name": "big", "tokens": 200, "source": "plugin", "pluginName": "p"}]}}));
    click(cx, h, "sd-run");
    // /usage-credits: the credits show in /usage, which opens Claude Code's own dialog to change them
    show_screen(cx, h, &ws, "usage", json!({"subscription_type": "team", "rate_limits": {"five_hour": {"utilization": 21, "resets_at": "2026-12-09T05:39:59Z", "used_dollars": 3.5, "limit_dollars": 20.0, "remaining_dollars": 16.5}}, "behaviors": {"day": {"recommendations": [{"title": "Start fresh when you switch tasks", "pct": 95, "detail": "run /clear"}]}}}));
    click(cx, h, "usage-credits");
    show_screen(cx, h, &ws, "fast", json!({}));
    assert_eq!(sent_texts(cx, &ws), ["/advisor sonnet", "/autocompact 700000", "/autocompact auto", "/recap", "/skill-doctor", "/usage-credits"]);
    // /fast in a stream session: set for the session through Claude Code's control channel
    show_screen(cx, h, &ws, "fast", json!({"fast_mode_state": "off", "fast_mode_disabled_reason": "sdk_opt_in_required"}));
    click(cx, h, "fast-on");
    let req = sent(cx, &ws).into_iter().rev().find(|v| v["type"] == "control_request").expect("a control request");
    assert_eq!((req["request"]["subtype"].as_str(), &req["request"]["settings"]), (Some("apply_flag_settings"), &json!({"fastMode": true})));
    // /goal: a sentence, then Enter
    show_screen(cx, h, &ws, "goal", serde_json::Value::Null);
    input(cx, h, "all tests pass"); press(cx, h, "enter");
    assert_eq!(sent_texts(cx, &ws).last().map(String::as_str), Some("/goal all tests pass"));
}

#[gpui_kit::test]
fn list_agents_shows_what_claude_code_reports(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    show_screen(cx, h, &ws, "listagents", json!({"agents": [{"name": "Explore", "description": "Fast read-only search agent"}]}));
    assert_eq!(cx.read(|cx| ws.read(cx).panes_ui["s"].screen.clone()), Some("listagents".into()));
    // typing the command opens the same screen
    cx.update(|cx| ws.update(cx, |w, cx| w.close_screen("s", cx)));
    frame(cx, h); focus_box(cx, h, &ws); input(cx, h, "/list-agents"); press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).panes_ui["s"].screen.clone()), Some("listagents".into()));
}

/// A Settings hint that wraps gets the room for all its lines (it used to be one line tall and spill into the next row).
fn settings_rows_hold_their_text(cx: &mut TestAppContext, width: f32) {
    let mut st = state(json!([]), json!({})); st["settings"]["uiZoom"] = json!(1.1); st["projects"][0]["name"] = json!("orca-blue-orig-facility-sme");
    let (h, ws) = open_sized(cx, st, width, 720.);
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h);
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn"));
    let one_line = get("set-hint:Copy on select").size.height;
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(o) = w.overlay.as_mut() { o.tab = "runtimes".into(); } cx.notify(); }));
    clear_probes(); frame(cx, h);
    let long = get("set-hint:Build memory");
    // (0.10.0) the hints are short now (one line at most widths): the guard is that a hint never spills into the next row
    assert!(long.size.height >= one_line * 0.9, "the hint has its own line: {long:?} vs one line {one_line:?}");
    // and the next row starts below it
    let next = get("set-ctl:Parallel builds");
    assert!(next.origin.y >= long.origin.y + long.size.height - px(1.), "the next row starts below the wrapped hint: {next:?} after {long:?}");
}
#[gpui_kit::test]
fn settings_rows_hold_their_text_wide(cx: &mut TestAppContext) { settings_rows_hold_their_text(cx, 1440.) }
#[gpui_kit::test]
fn settings_rows_hold_their_text_narrow(cx: &mut TestAppContext) { settings_rows_hold_their_text(cx, 800.) }

/// In a screen that has to scroll, a row keeps its height: a long value under its name stays inside its row
/// (rows used to be squeezed to their minimum height, and the value ran into the next row).
#[gpui_kit::test]
fn screen_rows_keep_their_height_when_the_screen_scrolls(cx: &mut TestAppContext) {
    let (h, ws) = open_sized(cx, state(json!([]), json!({})), 1200., 600.);
    let mut rows = vec![json!({"label": "cwd", "value": "/private/tmp/a/rather/long/working/folder/path/for/the/session/that/goes/on"})];
    for i in 0..30 { rows.push(json!({"label": format!("Row {i}"), "value": "short"})); }
    show_screen(cx, h, &ws, "status", json!({"sections": [{"title": "Session", "rows": rows}]}));
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn"));
    let (row, val) = (get("scr-row:cwd"), get("scr-val:cwd"));
    assert!(val.origin.y + val.size.height <= row.origin.y + row.size.height + px(1.), "the long value stays inside its row: value {val:?} row {row:?}");
}

/// A terminal scrolls back with a trackpad: its small pixel steps add up (each used to round down to nothing).
#[gpui_kit::test]
fn the_terminal_scrolls_back_with_a_trackpad(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    cx.update(|cx| ws.update(cx, |w, cx| {
        let mut surf = crate::ui::termsurface::TermSurface::new(cx);
        for i in 0..200 { surf.screen().process(format!("line {i}\r\n").as_bytes()); }
        let proj = w.saved.active_id.clone().unwrap(); w.terms.push(crate::ui::terminal::TermTab { id: "t1".into(), proj, title: "Task".into(), cmd: Some("true".into()), cwd: "/tmp".into(), surf, pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None });
        w.active_term = Some("t1".into()); w.show_term = true; cx.notify();
    }));
    frame(cx, h); frame(cx, h);
    let b = cx.read(|cx| ws.read(cx).terms[0].surf.bounds.get()).expect("the terminal is drawn");
    let at = point(b.origin.x + px(100.), b.origin.y + px(60.));
    let back = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).terms[0].surf.screen().screen().scrollback());
    assert_eq!(back(cx), 0);
    for _ in 0..40 { wheel(cx, h, at, 4.); } // a trackpad: many steps of a few pixels
    assert!(back(cx) >= 5, "the view scrolled back: {} lines", back(cx));
    for _ in 0..80 { wheel(cx, h, at, -4.); }
    assert_eq!(back(cx), 0, "and down again to the latest output");
}

/// A terminal selects like any text view: a drag past the top edge scrolls back and keeps selecting, the selection
/// stays on its text while the view scrolls, shift-click grows it, and what is copied includes lines out of view.
#[gpui_kit::test]
fn the_terminal_selects_across_its_scrollback(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    // a terminal panel tall enough for its 30 rows (a finished task keeps the size it was written at)
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({})); st["layout"]["term"] = json!(720.);
    let (h, ws) = open(cx, st);
    cx.update(|cx| ws.update(cx, |w, cx| {
        let mut surf = crate::ui::termsurface::TermSurface::new(cx);
        for i in 0..200 { surf.screen().process(format!("line {i}\r\n").as_bytes()); }
        let proj = w.saved.active_id.clone().unwrap(); w.terms.push(crate::ui::terminal::TermTab { id: "t1".into(), proj, title: "Task".into(), cmd: Some("true".into()), cwd: "/tmp".into(), surf, pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None });
        w.active_term = Some("t1".into()); w.show_term = true; cx.notify();
    }));
    frame(cx, h); frame(cx, h);
    let b = cx.read(|cx| ws.read(cx).terms[0].surf.bounds.get()).expect("the terminal is drawn");
    let row_y = |r: f32| b.origin.y + px(crate::ui::termsurface::LINE_H() * crate::ui::kit::zoom() * (r + 0.5));
    let ev = |cx: &mut TestAppContext, e: PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); cx.run_until_parked(); };
    let shift = Modifiers { shift: true, ..Default::default() };
    let x = b.origin.x + px(4.);
    let text = |cx: &mut TestAppContext| cx.update(|cx| ws.update(cx, |w, _| { let t = &mut w.terms[0]; t.surf.sel.map(|sel| crate::ui::termsurface::selected_text(&mut t.surf.screen(), sel)).unwrap_or_default() }));
    let back = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).terms[0].surf.screen().screen().scrollback());
    // press on the 5th row ("line 175": 200 lines + 1 empty, 30 rows shown), drag above the top and hold there
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: point(x + px(200.), row_y(4.)), modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: point(x, b.origin.y - px(30.)), pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }));
    cx.executor().advance_clock(std::time::Duration::from_millis(400)); cx.run_until_parked(); frame(cx, h);
    assert!(back(cx) > 5, "holding the drag above the top scrolls back: {}", back(cx));
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(x, b.origin.y - px(30.)), modifiers: Modifiers::default(), click_count: 1 }));
    cx.executor().advance_clock(std::time::Duration::from_millis(400)); cx.run_until_parked();
    let stopped = back(cx);
    let t = text(cx);
    assert!(t.trim_end().ends_with("line 175") && t.lines().count() > 6, "the selection reaches from where it started up into the scrollback: {t:?}");
    // the wheel moves the view; the selection stays on its text, and a shift-click below grows it down
    for _ in 0..30 { wheel(cx, h, point(x + px(40.), row_y(10.)), -40.); }
    assert!(back(cx) < stopped, "and scrolling stopped with the drag, then the wheel moved down");
    assert_eq!(text(cx), t, "scrolling does not change what is selected");
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: point(x + px(400.), row_y(29.)), modifiers: shift, click_count: 1, first_mouse: false }));
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(x + px(400.), row_y(29.)), modifiers: shift, click_count: 1 }));
    let t2 = text(cx);
    assert!(t2.starts_with(t.lines().next().unwrap()) && t2.contains("line 199"), "shift-click kept the start and grew the selection to the end: {t2:?}");
}

/// In a long conversation a selection survives scrolling far away: scroll up many screens and shift-click, and the
/// selection reaches from there to where it started, every message between included. With nothing selected only the
/// view is drawn again (a long chat scrolls as fast as a short one).
#[gpui_kit::test]
fn a_selection_in_a_long_chat_survives_scrolling_far_away(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    let para = "A paragraph long enough to wrap over a few lines in the chat, so that every answer is tall. ".repeat(4);
    let mut msgs = vec![];
    for i in 0..40 { msgs.push(json!({"kind":"user","text": format!("Question number {i}")})); msgs.push(json!({"kind":"text","text": format!("Answer {i} begins.\n\n{para}\n\n{para}\n\nAnswer {i} ends.")})); }
    let (h, ws) = open(cx, state(json!(msgs), json!({})));
    frame(cx, h); frame(cx, h);
    let drawn = |cx: &mut TestAppContext| { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
        let mut v: Vec<(usize, gpui_kit::Bounds<gpui_kit::Pixels>)> = crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(k, _)| k.starts_with("s:") && k.ends_with(":u")).filter_map(|(k, b)| k.split(':').nth(1)?.parse().ok().map(|i| (i, *b))).collect());
        v.sort_by_key(|x| x.0); v };
    let sel = |cx: &mut TestAppContext| cx.update_window(h, |_, window, cx| gpui_base::TextSelection::selected_text(window, cx)).unwrap();
    // select "Question number 39" in the last question, at the bottom
    let (last, b) = *drawn(cx).iter().filter(|(_, b)| b.origin.y > px(0.) && b.origin.y < px(850.)).last().expect("a question on screen");
    assert_eq!(last, 78, "the chat starts at its end");
    let y = b.origin.y + px(10.);
    cx.update_window(h, |_, window, cx| window.hand_drag(point(b.origin.x + px(2.), y), point(b.origin.x + px(300.), y), cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    assert!(sel(cx).contains("Question number 39"), "selected: {:?}", sel(cx));
    // scroll up about 30 screens' worth, in trackpad-sized steps
    let at = point(b.origin.x + px(100.), px(300.));
    for _ in 0..120 { wheel(cx, h, at, 200.); }
    let rows = drawn(cx);
    let (top, tb) = *rows.iter().find(|(_, b)| b.origin.y > px(60.)).expect("a question in view after scrolling");
    assert!(top < 40, "scrolled far up: question row {top} in view");
    assert!(sel(cx).contains("Question number 39"), "the selection is still there after scrolling away: {:?}", sel(cx));
    // shift-click at the start of that question: the selection now runs from it to the one at the bottom
    let p = point(tb.origin.x + px(1.), tb.origin.y + px(10.));
    let shift = Modifiers { shift: true, ..Default::default() };
    cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: p, modifiers: shift, click_count: 1, first_mouse: false }), cx); window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: p, modifiers: shift, click_count: 1 }), cx); }).unwrap();
    cx.run_until_parked(); frame(cx, h);
    let t = sel(cx); let q = top / 2;
    assert!(t.starts_with(&format!("Question number {q}")), "starts at the shift-click: {:?}", &t[..t.len().min(80)]);
    for i in q..39 { assert!(t.contains(&format!("Answer {i} ends.")), "answer {i} (out of view) is in the selection"); }
    assert!(!t.contains("Answer 39 begins"), "and nothing after where it started");
    assert!(t.trim_end().ends_with("Answer 38 ends."), "and ends where the first press was (the start of question 39): {:?}", &t[t.len().saturating_sub(60)..]);
    // nothing selected: back to drawing only near the view
    cx.update_window(h, |_, window, cx| gpui_base::TextSelection::clear(window, cx)).unwrap();
    wheel(cx, h, at, 100.); cx.run_until_parked();
    let kept = cx.read(|cx| ws.read(cx).panes_ui["s"].scroller.read(cx).kept());
    assert_eq!(kept, None, "only the view is drawn again");
}

/// A drag held past the top of the chat scrolls it and keeps selecting, also beyond the first screen.
#[gpui_kit::test]
fn dragging_a_selection_past_the_top_of_the_chat_scrolls_it(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    let para = "A paragraph long enough to wrap over a few lines in the chat, so that every answer is tall. ".repeat(4);
    let mut msgs = vec![];
    for i in 0..40 { msgs.push(json!({"kind":"user","text": format!("Question number {i}")})); msgs.push(json!({"kind":"text","text": format!("Answer {i} begins.\n\n{para}\n\nAnswer {i} ends.")})); }
    let (h, ws) = open(cx, state(json!(msgs), json!({})));
    frame(cx, h); frame(cx, h);
    let top_row = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).panes_ui["s"].scroller.read(cx).logical_scroll_top().item_ix);
    let qs = |cx: &mut TestAppContext| { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
        let mut v: Vec<(usize, gpui_kit::Bounds<gpui_kit::Pixels>)> = crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(k, _)| k.starts_with("s:") && k.ends_with(":u")).filter_map(|(k, b)| k.split(':').nth(1)?.parse().ok().map(|i| (i, *b))).collect());
        v.sort_by_key(|x| x.0); v };
    let (q, b) = *qs(cx).iter().filter(|(_, b)| b.origin.y > px(300.) && b.origin.y < px(800.)).last().expect("a question on screen");
    let before = top_row(cx);
    let ev = |cx: &mut TestAppContext, e: PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); cx.run_until_parked(); };
    let start = point(b.origin.x + px(20.), b.origin.y + px(10.));
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: start, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    for y in [250., 150., 60., 10.] { ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: point(start.x, px(y)), pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() })); frame(cx, h); }
    for _ in 0..40 { cx.executor().advance_clock(std::time::Duration::from_millis(50)); cx.run_until_parked(); frame(cx, h); }
    let after = top_row(cx);
    let sel = cx.update_window(h, |_, window, cx| gpui_base::TextSelection::selected_text(window, cx)).unwrap();
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(start.x, px(10.)), modifiers: Modifiers::default(), click_count: 1 }));
    assert!(after + 6 < before, "holding the drag above the chat scrolled it up several messages: row {before} -> {after}");
    let n = (0..40).filter(|i| sel.contains(&format!("Answer {i} ends."))).count();
    let last = sel.trim_end().lines().last().unwrap_or("").to_string();
    assert!(n >= 6 && !last.is_empty() && format!("Question number {}", q / 2).starts_with(&last), "the selection grew with it ({n} answers) and still ends where it was pressed ({last:?})");
}

/// Two chats side by side: a drag in one selects only there, never text in the one beside it.
#[gpui_kit::test]
fn a_selection_stays_in_its_own_chat_when_two_are_side_by_side(cx: &mut TestAppContext) {
    let msgs = |w: &str| { let mut v = vec![]; for i in 0..6 { v.push(json!({"kind":"user","text": format!("{w} question {i}")})); v.push(json!({"kind":"text","text": format!("{w} answer {i}, a line or two of text.")})); } v };
    let mut st = state(json!(msgs("Left")), json!({}));
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(json!({"id": "s2", "title": "Second", "mode": "acceptEdits", "msgs": msgs("Right"), "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 1}));
    st["projects"][0]["split"] = json!("2c"); st["projects"][0]["panes"] = json!(["s", "s2"]);
    st["layout"]["claude"] = json!(1100);
    let (h, _ws) = open(cx, st);
    frame(cx, h); frame(cx, h);
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn"));
    let sel = |cx: &mut TestAppContext| cx.update_window(h, |_, window, cx| gpui_base::TextSelection::selected_text(window, cx)).unwrap();
    // from a question in the left chat down to its last one: across the rows the right chat has beside them
    let shown = |cx: &mut TestAppContext, pre: &str| { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
        let mut v: Vec<usize> = crate::ui::kit::PROBES.with(|p| p.borrow().keys().filter(|k| k.starts_with(pre) && k.ends_with(":u")).filter_map(|k| k.split(':').nth(1)?.parse().ok()).collect()); v.sort(); v };
    let rows = shown(cx, "s:");
    let (a, b) = (get(&format!("s:{}:u", rows[rows.len().saturating_sub(3)])), get(&format!("s:{}:u", rows[rows.len() - 1])));
    cx.update_window(h, |_, window, cx| window.hand_drag(point(a.origin.x + px(2.), a.origin.y + px(8.)), point(b.origin.x + px(60.), b.origin.y + px(8.)), cx)).unwrap();
    cx.run_until_parked(); frame(cx, h);
    let t = sel(cx);
    assert!(t.contains("Left question") && t.contains("Left answer"), "the left chat is selected: {t:?}");
    assert!(!t.contains("Right"), "and nothing of the right one: {t:?}");
    // the right chat takes no part at all while the pointer is in the left one (nothing there is drawn selected)
    cx.update_window(h, |_, window, cx| gpui_base::TextSelection::select_all(window, cx)).unwrap();
    let all = sel(cx);
    assert!(all.contains("Left") && !all.contains("Right"), "select all takes the left chat only: {all:?}");
    // and the right chat selects on its own
    let r = { let rr = shown(cx, "s2:"); get(&format!("s2:{}:u", rr[rr.len() - 1])) };
    cx.update_window(h, |_, window, cx| window.hand_drag(point(r.origin.x + px(2.), r.origin.y + px(8.)), point(r.origin.x + px(80.), r.origin.y + px(8.)), cx)).unwrap();
    cx.run_until_parked(); frame(cx, h);
    let t = sel(cx);
    assert!(t.contains("Right") && !t.contains("Left"), "only the right chat now: {t:?}");
}

/// Shift-click extends a selection also when it lands in the empty space beside a message.
#[gpui_kit::test]
fn shift_click_beside_the_text_still_extends_the_selection(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    let mut msgs = vec![];
    for i in 0..8 { msgs.push(json!({"kind":"user","text": format!("Question {i}")})); msgs.push(json!({"kind":"text","text": format!("Answer {i} is short.")})); }
    let (h, _ws) = open(cx, state(json!(msgs), json!({})));
    frame(cx, h); frame(cx, h);
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn"));
    let sel = |cx: &mut TestAppContext| cx.update_window(h, |_, window, cx| gpui_base::TextSelection::selected_text(window, cx)).unwrap();
    let shift_click = |cx: &mut TestAppContext, p: gpui_kit::Point<gpui_kit::Pixels>| {
        let m = Modifiers { shift: true, ..Default::default() };
        cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: p, modifiers: m, click_count: 1, first_mouse: false }), cx); window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: p, modifiers: m, click_count: 1 }), cx); }).unwrap();
        cx.run_until_parked(); frame(cx, h);
    };
    let q = |i: usize| get(&format!("s:{}:u", i * 2));
    // (two questions both on screen at the bottom of the chat)
    let a = q(5);
    cx.update_window(h, |_, window, cx| window.hand_drag(point(a.origin.x + px(2.), a.origin.y + px(8.)), point(a.origin.x + px(40.), a.origin.y + px(8.)), cx)).unwrap();
    cx.run_until_parked(); frame(cx, h);
    assert!(!sel(cx).is_empty());
    // the empty space left of a later question (questions sit on the right)
    let b = q(7);
    shift_click(cx, point(b.origin.x - px(200.), b.origin.y + px(8.)));
    assert!(sel(cx).contains("Answer 6 is short."), "beside question 7: {:?}", sel(cx));
}

/// Scrolling up past a very long message (a big paste) moves the view by exactly what was scrolled: the message never
/// jumps to its own start when it comes into view.
#[gpui_kit::test]
fn scrolling_up_past_a_long_message_does_not_jump(cx: &mut TestAppContext) {
    let big: String = (0..400).map(|i| format!("pasted line {i} with some words to make it a bit wider\n")).collect();
    let mut msgs = vec![json!({"kind":"user","text":"first"}), json!({"kind":"text","text":"ok"}), json!({"kind":"user","text": big}), json!({"kind":"text","text":"got it"})];
    for i in 0..10 { msgs.push(json!({"kind":"user","text": format!("Question {i}")})); msgs.push(json!({"kind":"text","text": format!("Answer {i}.\n\nA second paragraph of the answer.")})); }
    let (h, _ws) = open(cx, state(json!(msgs), json!({})));
    frame(cx, h); frame(cx, h);
    let shown = |cx: &mut TestAppContext| { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
        crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(k, _)| k.starts_with("s:") && k.ends_with(":u")).map(|(k, b)| (k.clone(), b.origin.y)).collect::<std::collections::HashMap<_, _>>()) };
    let at = point(px(900.), px(400.));
    let mut before = shown(cx);
    for step in 0..400 {
        wheel(cx, h, at, 40.);
        let now = shown(cx);
        // a 40px scroll keeps what was on screen on screen, 40px lower
        assert!(now.keys().any(|k| before.contains_key(k)), "step {step}: everything on screen was replaced: {before:?} -> {now:?}");
        for (k, y) in &now { if let Some(y0) = before.get(k) { let d = f32::from(*y - *y0); assert!(d.abs() < 41., "step {step}: {k} moved {d}px for a 40px scroll"); } }
        if now.contains_key("s:0:u") { break }
        before = now;
    }
}

/// Installed from the disk image, Tern offers the `tern` command once: "Not now" closes the offer for good.
#[gpui_kit::test]
fn the_tern_command_is_offered_once(cx: &mut TestAppContext) {
    assert!(crate::ui::update::offer_cli(false, false), "not asked, not there: offered");
    assert!(!crate::ui::update::offer_cli(true, false), "answered before: not again");
    assert!(!crate::ui::update::offer_cli(false, true), "the installer added it: nothing to offer");
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    cx.update(|cx| ws.update(cx, |w, cx| { w.upd.cli_card = true; cx.notify(); }));
    frame(cx, h);
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("cli-add")), "the offer shows with Add command");
    click(cx, h, "cli-later");
    assert!(cx.read(|cx| !ws.read(cx).upd.cli_card && ws.read(cx).saved.settings.cli_asked), "Not now closes it and remembers the answer");
}

/// The message box's toolbar is one wrapping row: an item moves to the next line only when it does not fit on the
/// one before (never a group moved together, leaving an empty gap), and send ends the last line on the right.
fn toolbar_lines(cx: &mut TestAppContext, chat_width: f32) -> (usize, gpui_kit::Pixels, Vec<(String, gpui_kit::Pixels)>) {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({"mode": "auto", "cost": 1131.72}));
    let f = format!("{}/a.py", st["projects"][0]["root"].as_str().unwrap());
    st["projects"][0]["name"] = json!("orca-blue-orig-facility-sme");
    st["projects"][0]["tabs"] = json!([{"path": f.clone()}]); st["projects"][0]["active"] = json!(f); st["layout"]["claude"] = json!(chat_width); st["settings"]["uiZoom"] = json!(1.1);
    let (h, ws) = open_sized(cx, st, 1440., 900.);
    // everything the real toolbar shows: the context ring and the plan-usage meter too
    cx.update(|cx| ws.update(cx, |w, cx| { let a = w.acct_id(w.project().unwrap()); crate::core::usage::note(&w.chat.plan_book, &a, crate::core::usage::Seen { five: Some(crate::core::claude::Window5 { used: 0.48, resets: 0 }), week: None, at: 1 }); if let Some(s) = w.sess_mut("s") { s.convo.ctx = Some(480_000); s.convo.window = Some(1_000_000); } cx.notify(); }));
    frame(cx, h); crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); // the second frame uses the measured width
    let b = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(&format!("{k}-s")).copied());
    let items: Vec<(&str, gpui_kit::Bounds<gpui_kit::Pixels>)> = ["folder", "more", "mic", "restart", "improve", "expand", "find", "mode", "model", "effort", "ring", "meter", "cost", "send"]
        .into_iter().filter_map(|k| b(k).map(|x| (k, x))).collect();
    let names: Vec<&str> = items.iter().map(|i| i.0).collect();
    for k in ["folder", "mode", "model", "effort", "ring", "meter", "cost", "send"] { assert!(names.contains(&k), "{k} is drawn: {names:?}"); }
    let comp = b("comp").unwrap();
    let ys: Vec<(String, gpui_kit::Pixels)> = items.iter().map(|(k, x)| (k.to_string(), x.origin.y + x.size.height / 2.)).collect();
    let close = |a: gpui_kit::Pixels, b: gpui_kit::Pixels| (f32::from(a) - f32::from(b)).abs() < 3.;
    // lines in reading order; an item starts a new line when it sits below the previous one
    let mut lines: Vec<Vec<(&str, gpui_kit::Bounds<gpui_kit::Pixels>)>> = vec![];
    for (i, it) in items.iter().enumerate() {
        let new_line = i == 0 || it.1.origin.y > items[i - 1].1.origin.y + items[i - 1].1.size.height / 2.;
        if new_line { lines.push(vec![*it]) } else { lines.last_mut().unwrap().push(*it) }
    }
    for l in &lines { let y = l[0].1.origin.y + l[0].1.size.height / 2.; for (k, x) in l { if *k != "ring" { assert!(close(x.origin.y + x.size.height / 2., y), "{k} is centred on its line: {ys:?}"); } } }
    // the row's inner right edge: send is there, so no item can go past it
    let right = { let s = b("send").unwrap(); s.origin.x + s.size.width };
    assert!(f32::from(comp.origin.x + comp.size.width - right) < 20., "send ends the row on the right: {comp:?} {right:?}");
    assert_eq!(lines.last().unwrap().last().unwrap().0, "send", "send is last: {names:?}");
    for w in lines.windows(2) {
        let (last, first) = (w[0].last().unwrap().1, w[1][0].1);
        let room = f32::from(right - (last.origin.x + last.size.width));
        // the cost has a margin and the first item may shrink to its minimum, so allow some slack
        assert!(room < f32::from(first.size.width) + 6. + 10., "{} moved down although {room}px were free on the line above (it needs {:?}): {ys:?}", w[1][0].0, first.size.width);
    }
    (lines.len(), comp.size.width, ys)
}
#[gpui_kit::test]
fn the_toolbar_is_one_line_when_wide(cx: &mut TestAppContext) { let (n, w, ys) = toolbar_lines(cx, 1150.); assert_eq!(n, 1, "one line at {w:?}: {ys:?}"); }
#[gpui_kit::test]
fn the_toolbar_stays_one_line_at_a_medium_width(cx: &mut TestAppContext) { let (n, w, ys) = toolbar_lines(cx, 900.); assert_eq!(n, 1, "one line at {w:?}: {ys:?}"); }
#[gpui_kit::test]
fn the_toolbar_is_two_tidy_lines_when_narrow(cx: &mut TestAppContext) { let (n, w, ys) = toolbar_lines(cx, 560.); assert!(n <= 2, "two lines at {w:?}: {ys:?}"); }
#[gpui_kit::test]
fn the_toolbar_is_one_line_at_the_reported_width(cx: &mut TestAppContext) { let (n, w, ys) = toolbar_lines(cx, 1060.); assert_eq!(n, 1, "one line at {w:?} (the width from the bug report): {ys:?}"); }
/// From the narrowest chat to a wide one, the toolbar wraps item by item, in at most two lines.
#[gpui_kit::test]
fn the_toolbar_is_tidy_at_every_width(cx: &mut TestAppContext) {
    for w in (0..22).map(|i| 300. + 40. * i as f32) {
        let (n, cw, ys) = toolbar_lines(cx, w);
        assert!(n <= if w < 400. { 3 } else { 2 }, "at most two lines (three in a tiny chat) at {cw:?}: {ys:?}");
    }
}

/// In a tiny message box the less-used tools are in a ⋯ menu, and they still work from there.
#[gpui_kit::test]
fn the_tiny_toolbar_keeps_its_tools_in_a_menu(cx: &mut TestAppContext) {
    let (n, cw, _) = toolbar_lines(cx, 300.);
    assert!(n <= 3, "at most three lines at {cw:?}");
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("more-s") && !p.borrow().contains_key("mic-s")), "⋯ instead of the small tools");
    click(cx, cx.windows()[0], "more-s");
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("more-restart-s") && p.borrow().contains_key("more-find-s")), "the menu lists them");
}

/// A conversation is drawn again only when it changes: a redraw elsewhere in the window (a spinner, typing, Claude
/// working in another session) reuses its last drawing. Rebuilding every visible chat on every frame made scrolling lag.
#[gpui_kit::test]
fn a_conversation_is_not_redrawn_when_something_else_changes(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, long_chat());
    frame(cx, h); frame(cx, h);
    // the way the app draws a frame (the test helper's render_frame refreshes, which ignores every cache)
    let draw = |cx: &mut TestAppContext| { cx.run_until_parked(); cx.update_window(h, |_, window, cx| { window.draw(cx).clear(cx); }).unwrap(); cx.run_until_parked(); };
    draw(cx); draw(cx);
    let n = || crate::ui::chat::LIST_RENDERS.with(|c| c.get());
    let before = n();
    // the window redraws for something else, several times
    for _ in 0..5 { cx.update(|cx| ws.update(cx, |w, cx| { w.flash("hello", cx); cx.notify(); })); draw(cx); }
    assert_eq!(n(), before, "the conversation kept its drawing");
    // the conversation itself changes: it is drawn again, with the new message
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s") { s.convo.msgs.push(crate::core::claude::Msg::User { text: "new question".into(), images: vec![] }); } cx.notify(); }));
    draw(cx);
    assert!(n() > before, "a change in the conversation draws it again");
    // (0.18.1) a working session's spinners turn by themselves: neither they nor the rest of the window draws it again
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s") { s.convo.status = crate::core::session::Status::Working; } cx.notify(); }));
    draw(cx);
    let b2 = n();
    for _ in 0..5 { cx.update(|cx| ws.update(cx, |_, cx| cx.notify())); draw(cx); }
    assert_eq!(n(), b2, "a working conversation keeps its drawing too");
}

/// Keys typed in a terminal reach the program, not the IDE: Tab completes (it used to move the focus), ⌃R searches
/// the history (it used to open Run), Escape and the arrows work in full-screen programs; ⌘ shortcuts stay with the IDE.
#[gpui_kit::test]
fn shell_keys_reach_the_terminal_not_the_ide(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    cx.update(|cx| ws.update(cx, |w, cx| {
        let mut surf = crate::ui::termsurface::TermSurface::new(cx);
        for i in 0..200 { surf.screen().process(format!("line {i}\r\n").as_bytes()); }
        let proj = w.saved.active_id.clone().unwrap(); w.terms.push(crate::ui::terminal::TermTab { id: "t1".into(), proj, title: "Task".into(), cmd: Some("true".into()), cwd: "/tmp".into(), surf, pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None });
        w.active_term = Some("t1".into()); w.show_term = true; cx.notify();
    }));
    frame(cx, h); frame(cx, h);
    let b = cx.read(|cx| ws.read(cx).terms[0].surf.bounds.get()).expect("the terminal is drawn");
    let at = point(b.origin.x + px(20.), b.origin.y + px(20.));
    cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent { button: gpui_kit::MouseButton::Left, position: at, modifiers: Default::default(), click_count: 1, first_mouse: false }), cx); window.dispatch_event(gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button: gpui_kit::MouseButton::Left, position: at, modifiers: Default::default(), click_count: 1 }), cx); }).unwrap();
    cx.run_until_parked(); frame(cx, h);
    let keys = |cx: &mut TestAppContext| -> Vec<String> { cx.update(|cx| ws.update(cx, |w, _| std::mem::take(&mut w.chat.test_sent))).into_iter().filter_map(|l| l.strip_prefix("keys:").map(String::from)).collect() };
    keys(cx);
    for (k, want) in [("g", "g"), ("tab", "\t"), ("shift-tab", "\x1b[Z"), ("ctrl-r", "\x12"), ("ctrl-t", "\x14"), ("ctrl-c", "\x03"), ("escape", "\x1b"), ("up", "\x1b[A"), ("f5", "\x1b[15~"), ("ctrl-g", "\x07")] {
        press(cx, h, k);
        assert_eq!(keys(cx), vec![want.to_string()], "{k} goes to the program");
    }
    assert!(cx.read(|cx| ws.read(cx).overlay.is_none()), "no IDE window opened (⌃R is Run in the IDE)");
    // a program that asks for application cursor keys gets them
    cx.update(|cx| ws.update(cx, |w, _| w.terms[0].surf.screen().process(b"\x1b[?1h")));
    press(cx, h, "up"); assert_eq!(keys(cx), vec!["\x1bOA".to_string()]);
    // ⌘ shortcuts still belong to the IDE
    press(cx, h, "cmd-e"); assert!(keys(cx).is_empty(), "⌘E is not sent to the program");
    assert!(cx.read(|cx| ws.read(cx).overlay.is_some()), "⌘E opens Recent Files");
}

/// "Ask Claude" comes up once, right after a selection is made in the terminal, and not again at every later click
/// anywhere in the IDE while that selection is still there.
#[gpui_kit::test]
fn ask_claude_comes_once_after_a_terminal_selection(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    cx.update(|cx| ws.update(cx, |w, cx| {
        let mut surf = crate::ui::termsurface::TermSurface::new(cx);
        for i in 0..10 { surf.screen().process(format!("output line {i}\r\n").as_bytes()); }
        // a finished task: no shell is started in the test
        let proj = w.saved.active_id.clone().unwrap(); w.terms.push(crate::ui::terminal::TermTab { id: "t1".into(), proj, title: "Task".into(), cmd: Some("true".into()), cwd: "/tmp".into(), surf, pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None });
        w.active_term = Some("t1".into()); w.show_term = true; cx.notify();
    }));
    frame(cx, h); frame(cx, h);
    let b = cx.read(|cx| ws.read(cx).terms[0].surf.bounds.get()).expect("the terminal is drawn");
    let row = |r: f32| b.origin.y + px(crate::ui::termsurface::LINE_H() * crate::ui::kit::zoom() * (r + 0.5));
    let ev = |cx: &mut TestAppContext, e: PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); cx.run_until_parked(); };
    let m = Modifiers::default();
    let (a, z) = (point(b.origin.x + px(4.), row(1.)), point(b.origin.x + px(120.), row(3.)));
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: a, modifiers: m, click_count: 1, first_mouse: false }));
    ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: z, pressed_button: Some(MouseButton::Left), modifiers: m }));
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: z, modifiers: m, click_count: 1 }));
    frame(cx, h);
    let pop = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).ask_pop.as_ref().map(|p| p.1.clone()));
    assert!(pop(cx).is_some_and(|t| t.contains("output line 1")), "offered after the selection: {:?}", pop(cx));
    // a click somewhere else in the IDE (the top bar) closes it and does not bring it back
    let away = point(px(700.), px(12.));
    for _ in 0..3 {
        ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: away, modifiers: m, click_count: 1, first_mouse: false }));
        ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: away, modifiers: m, click_count: 1 }));
        frame(cx, h);
        assert!(pop(cx).is_none(), "not offered again at a click elsewhere");
    }
}

/// The Files button on the left hides every open file so Claude gets the middle, and brings them back; opening a
/// file brings them back too. (Before, Claude went to the side whenever a file was open, until all were closed.)
#[gpui_kit::test]
fn the_files_button_hides_and_shows_the_open_files(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    let a = uitest_proj().join("a.py").to_string_lossy().to_string();
    st["projects"][0]["tabs"] = json!([{"path": a}]); st["projects"][0]["active"] = json!(a);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let width = |name: &str| f32::from(crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("{name} not drawn")).size.width);
    let side = width("comp-s");
    assert!(side < 700., "with a file open Claude is on the side: {side}");
    click(cx, h, "rail-files");
    let wide = width("comp-s");
    assert!(wide > side + 200., "the files are hidden and Claude has the middle: {side} → {wide}");
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().tabs.len()) == 1, "the file is still open, only hidden");
    click(cx, h, "rail-files");
    assert!(width("comp-s") < 700., "the files are back");
    click(cx, h, "rail-files");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a, window, cx))).unwrap();
    cx.run_until_parked(); frame(cx, h);
    assert!(width("comp-s") < 700., "opening a file shows the files again");
}

/// Claude is never stopped behind your back: not for being idle, not by Stop, and a restart that a change needs
/// (mode, model, effort, ↻) waits for your OK while it may have background work running (a shell or an agent it
/// started in the background would die with it).
#[gpui_kit::test]
fn claude_is_never_stopped_while_it_has_background_work(cx: &mut TestAppContext) {
    let bash = json!({"kind":"tool","id":"b1","name":"Bash","summary":"sync","state":"done","input":{"command":"juris-compose sync","run_in_background":true},"result":"Command running in background with ID: x"});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"sync it"}, bash]), json!({"mode": "acceptEdits"})));
    frame(cx, h);
    let live = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).chat.live.contains("s"));
    // a running Claude (the tests have none: pretend), started before the conversation's background shell
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.live.insert("s".into()); w.chat.proc_from.insert("s".into(), 0); }));
    assert!(cx.read(|cx| ws.read(cx).bg_work("s")), "the background shell counts");
    // idle for an hour: still running
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.touched_at.insert("s".into(), 0); w.reap_idle(); }));
    assert!(live(cx), "never stopped for being idle");
    // Stop while it works: interrupted, not ended
    cx.update(|cx| ws.update(cx, |w, cx| { w.sess_mut("s").unwrap().convo.status = crate::core::session::Status::Working; w.stop("s", cx); }));
    cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked();
    assert!(live(cx), "Stop never ends Claude while it has background work");
    cx.update(|cx| ws.update(cx, |w, _| w.sess_mut("s").unwrap().convo.status = crate::core::session::Status::Done));
    // a mode switch needs no restart: Claude is told, and keeps running
    cx.update(|cx| ws.update(cx, |w, _| w.chat.test_sent.clear()));
    cx.update(|cx| ws.update(cx, |w, cx| w.set_mode("s", "plan", cx)));
    assert!(live(cx), "not restarted");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().mode.clone()), "plan");
    assert!(sent(cx, &ws).iter().any(|v| v["request"]["subtype"] == "set_permission_mode" && v["request"]["mode"] == "plan"), "Claude is told the new mode");
    // a new effort needs a restart: it waits and says why
    cx.update(|cx| ws.update(cx, |w, cx| w.set_effort("s", "high", cx))); frame(cx, h);
    assert!(live(cx), "not restarted");
    assert!(cx.read(|cx| ws.read(cx).chat.restart_wait.contains("s")), "the restart waits for your OK");
    // ↻ too
    cx.update(|cx| ws.update(cx, |w, cx| w.restart_session("s", cx))); assert!(live(cx), "↻ waits as well");
    // "Later" hides the question; "Restart now" restarts
    click(cx, h, "rwait-later");
    assert!(!cx.read(|cx| ws.read(cx).chat.restart_wait.contains("s")));
    cx.update(|cx| ws.update(cx, |w, cx| w.set_effort("s", "max", cx))); frame(cx, h);
    click(cx, h, "rwait-now");
    assert!(!live(cx), "restarted when you said so");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().effort.clone()).as_deref(), Some("max"));
}

/// A finished task tab in project `proj` (no shell is started in the tests).
fn task_tab(cx: &mut gpui_kit::App, id: &str, proj: &str, title: &str, text: &str) -> crate::ui::terminal::TermTab {
    let mut surf = crate::ui::termsurface::TermSurface::new(cx); surf.screen().process(text.as_bytes());
    crate::ui::terminal::TermTab { id: id.into(), proj: proj.into(), title: title.into(), cmd: Some("true".into()), cwd: "/tmp".into(), surf, pty: None, run: Some(crate::ui::terminal::RunState::Ok), heavy: false, after: None, env: vec![], url: None }
}
fn probe_at(name: &str) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> { crate::ui::kit::PROBES.with(|p| p.borrow().get(name).copied()) }

/// Each project has its own terminals: switching projects switches the terminal tabs, and back.
#[gpui_kit::test]
fn each_project_has_its_own_terminals(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    let mut q = st["projects"][0].clone(); q["id"] = json!("q"); q["name"] = json!("other"); q["sessions"][0]["id"] = json!("s2"); q["activeSession"] = json!("s2"); q["panes"] = json!(["s2"]);
    st["projects"].as_array_mut().unwrap().push(q);
    let (h, ws) = open(cx, st);
    cx.update(|cx| ws.update(cx, |w, cx| { let a = task_tab(cx, "t1", "p", "Build", "built\r\n"); let b = task_tab(cx, "t2", "q", "Serve", "served\r\n"); w.terms.push(a); w.terms.push(b); w.show_term = true; cx.notify(); }));
    frame(cx, h); frame(cx, h);
    assert!(probe_at("tt-t1").is_some() && probe_at("tt-t2").is_none(), "project p shows only its terminal");
    cx.update(|cx| ws.update(cx, |w, cx| { w.saved.active_id = Some("q".into()); w.refresh_project(); cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); frame(cx, h);
    assert!(probe_at("tt-t2").is_some() && probe_at("tt-t1").is_none(), "project q shows only its own");
    assert_eq!(cx.read(|cx| ws.read(cx).active_term_id()).as_deref(), Some("t2"));
    cx.update(|cx| ws.update(cx, |w, cx| { w.saved.active_id = Some("p".into()); w.refresh_project(); cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); frame(cx, h);
    assert!(probe_at("tt-t1").is_some() && probe_at("tt-t2").is_none(), "and back");
    assert_eq!(cx.read(|cx| ws.read(cx).active_term_id()).as_deref(), Some("t1"));
}

/// A terminal tab is renamed by double-clicking its name; Escape keeps the old name.
#[gpui_kit::test]
fn a_terminal_can_be_renamed(cx: &mut TestAppContext) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    cx.update(|cx| ws.update(cx, |w, cx| { let a = task_tab(cx, "t1", "p", "Terminal 1", "hi\r\n"); w.terms.push(a); w.show_term = true; cx.notify(); }));
    frame(cx, h); frame(cx, h);
    let dbl = |cx: &mut TestAppContext| { let b = probe_at("tt-t1").expect("the tab is drawn"); let c = point(b.origin.x + px(30.), b.origin.y + b.size.height / 2.);
        for n in [1usize, 2] { cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: c, modifiers: Default::default(), click_count: n, first_mouse: false }), cx); window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: c, modifiers: Default::default(), click_count: n }), cx); }).unwrap(); }
        cx.run_until_parked(); frame(cx, h); };
    dbl(cx);
    assert!(cx.read(|cx| ws.read(cx).term_rename.is_some()), "double-click starts renaming");
    input(cx, h, "Backend server"); press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).terms[0].title.clone()), "Backend server");
    dbl(cx); input(cx, h, "nope"); press(cx, h, "escape");
    assert_eq!(cx.read(|cx| ws.read(cx).terms[0].title.clone()), "Backend server", "Escape keeps the name");
}

/// The terminal can fill the middle (and go back), and fills it by itself when nothing else is there.
#[gpui_kit::test]
fn the_terminal_can_fill_the_window(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    let a = uitest_proj().join("a.py").to_string_lossy().to_string();
    st["projects"][0]["tabs"] = json!([{"path": a}]); st["projects"][0]["active"] = json!(a);
    let (h, ws) = open(cx, st);
    cx.update(|cx| ws.update(cx, |w, cx| { let a = task_tab(cx, "t1", "p", "Build", "ok\r\n"); w.terms.push(a); w.show_term = true; cx.notify(); }));
    frame(cx, h); frame(cx, h);
    let height = |cx: &mut TestAppContext| f32::from(cx.read(|cx| ws.read(cx).terms[0].surf.bounds.get()).expect("drawn").size.height);
    let low = height(cx);
    assert!(low < 300., "at the bottom: {low}");
    click(cx, h, "term-max"); frame(cx, h);
    let full = height(cx);
    assert!(full > low + 300., "fills the middle: {low} → {full}");
    click(cx, h, "term-max"); frame(cx, h);
    assert!(height(cx) < 300., "back at the bottom");
    // no file open and Claude hidden: nothing else for the middle, so the terminal takes it, with no button to send it down
    cx.update(|cx| ws.update(cx, |w, cx| { w.project_mut().unwrap().tabs.clear(); w.project_mut().unwrap().active = None; w.show_claude = false; cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); frame(cx, h);
    assert!(height(cx) > low + 300., "fills the empty middle by itself");
    assert!(probe_at("term-max").is_none());
}

/// A finished agent is listed above the message box until your next message (as the CLI lists only what is new), then
/// only in the conversation.
#[gpui_kit::test]
fn finished_agents_leave_the_list_after_your_next_message(cx: &mut TestAppContext) {
    let agent = json!({"kind":"tool","id":"ta","name":"Agent","summary":"count lines","state":"done","input":{"description":"Count lines","prompt":"x"},
        "agent":{"description":"Count lines","type":"general-purpose","status":"running","tokens":0,"tools":0,"ms":0,"background":true}});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"go"}, agent]), json!({})));
    frame(cx, h);
    assert!(probe_at("ag-ta").is_some(), "working: listed");
    cx.update(|cx| ws.update(cx, |w, cx| { let s = w.sess_mut("s").unwrap();
        for e in crate::core::claude::parse(r#"{"type":"system","subtype":"task_notification","tool_use_id":"ta","task_id":"a1","status":"completed"}"#, "/p") { crate::core::session::reduce(&mut s.convo, e, 1); }
        s.convo.status = crate::core::session::Status::Done; cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(probe_at("ag-fin").is_some(), "just finished: still offered");
    cx.update(|cx| ws.update(cx, |w, cx| w.send("thanks".into(), Some("s".into()), vec![], cx)));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); frame(cx, h);
    assert!(probe_at("ag-fin").is_none() && probe_at("ag-ta").is_none(), "after your next message: gone from the list");
}

/// (0.18.2) Send now (⌃Enter as in the CLI, ⌘Enter, the button on a queued message): what is in the box and what waits is
/// read at once. A running command goes to the background; only what cannot is interrupted. Nothing is ended or lost.
#[gpui_kit::test]
fn send_now_has_claude_read_what_waits_at_once(cx: &mut TestAppContext) {
    let kinds = |cx: &mut TestAppContext, ws: &Entity<Workspace>| -> Vec<String> { let v = sent(cx, ws); cx.update(|cx| ws.update(cx, |w, _| w.chat.test_sent.clear())); v.iter().filter_map(|v| match v["type"].as_str() { Some("user") => Some("message".to_string()), Some("control_request") => Some(format!("{}{}", v["request"]["subtype"].as_str().unwrap_or(""), if v["request"]["send_now"] == true { " now" } else { "" })), _ => None }).filter(|k| k == "message" || k.starts_with("interrupt") || k == "background_tasks").collect() };
    let put = |cx: &mut TestAppContext, ws: &Entity<Workspace>, t: &str| { let t = t.to_string(); cx.update(|cx| ws.update(cx, |w, cx| w.set_draft("s", t, cx))); };
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"long job"}]), json!({"status": "working"})));
    frame(cx, h); focus_box(cx, h, &ws); kinds(cx, &ws);
    // the person's words have their room beside the buttons
    cx.update(|cx| ws.update(cx, |w, cx| { w.sess_mut("s").unwrap().convo.queued.push(crate::core::session::Queued { text: "Use the shop's own currency ".repeat(20), images: vec![], uuid: "q".into() }); cx.notify(); })); clear_probes(); frame(cx, h);
    let (text, row) = crate::ui::kit::PROBES.with(|p| (p.borrow()["qtext-0"].size.width, p.borrow()["queued-0"].size.width)); assert!(row - text < gpui_kit::px(300.), "{text:?} of {row:?}"); cx.update(|cx| ws.update(cx, |w, cx| { w.sess_mut("s").unwrap().convo.queued.clear(); cx.notify(); }));
    // Claude writes: the message goes first, then the turn makes way
    put(cx, &ws, "stop, do this"); frame(cx, h); press(cx, h, "ctrl-enter");
    assert_eq!(kinds(cx, &ws), ["message", "interrupt now"]); assert_eq!(draft(cx, &ws), "");
    // with an empty box: what waits already; ⌘Enter and the button do the same
    press(cx, h, "cmd-enter"); assert_eq!(kinds(cx, &ws), ["interrupt now"]);
    click(cx, h, "qnow-0"); assert_eq!(kinds(cx, &ws), ["interrupt now"]);
    // a plain Enter only queues
    put(cx, &ws, "later"); frame(cx, h); press(cx, h, "enter"); assert_eq!(kinds(cx, &ws), ["message"]);
    // a command runs: it is moved to the background, and nothing is interrupted when Claude then takes the messages in
    let tool = |cx: &mut TestAppContext, ws: &Entity<Workspace>| cx.update(|cx| ws.update(cx, |w, cx| { let s = w.sess_mut("s").unwrap();
        for e in crate::core::claude::parse(r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"b1","name":"Bash","input":{"command":"make"}}]}}"#, "/p") { crate::core::session::reduce(&mut s.convo, e, 1); } cx.notify(); }));
    tool(cx, &ws); cx.update(|cx| ws.update(cx, |w, _| { w.chat.test_answers.insert("background_tasks".into(), json!({"backgrounded": true})); }));
    press(cx, h, "ctrl-enter"); assert_eq!(kinds(cx, &ws), ["background_tasks"]);
    cx.update(|cx| ws.update(cx, |w, _| w.sess_mut("s").unwrap().convo.queued.clear())); cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked();
    assert_eq!(kinds(cx, &ws), [""; 0], "taken in: no interrupt");
    // moved, but the message is still not read after 3 s: the turn makes way
    put(cx, &ws, "and this"); frame(cx, h); press(cx, h, "ctrl-enter"); assert_eq!(kinds(cx, &ws), ["message", "background_tasks"]);
    cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked(); assert_eq!(kinds(cx, &ws), ["interrupt now"]);
    // a command that just began cannot be moved yet: asked again for 6 s, and only then interrupted
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.test_answers.insert("background_tasks".into(), json!({"backgrounded": false})); }));
    press(cx, h, "ctrl-enter"); for _ in 0..13 { cx.executor().advance_clock(std::time::Duration::from_millis(501)); cx.run_until_parked(); }
    let k = kinds(cx, &ws); assert_eq!(k.last().map(String::as_str), Some("interrupt now")); assert!(k.len() == 13 && k[..12].iter().all(|k| k == "background_tasks"), "{k:?}");
    // nothing runs: an ordinary message
    cx.update(|cx| ws.update(cx, |w, _| { let s = w.sess_mut("s").unwrap(); s.convo.queued.clear(); s.convo.status = crate::core::session::Status::Done; }));
    put(cx, &ws, "next"); frame(cx, h); press(cx, h, "ctrl-enter"); cx.run_until_parked();
    assert!(!kinds(cx, &ws).iter().any(|k| k.starts_with("interrupt"))); assert!(cx.read(|cx| matches!(ws.read(cx).sess("s").unwrap().convo.msgs.last(), Some(crate::core::claude::Msg::User { text, .. }) if text == "next")));
}

/// (0.18.2 review) Send now is for what waited at the press: a message queued after it does not interrupt; a second press at once asks once.
#[gpui_kit::test]
fn send_now_is_for_the_messages_of_its_press(cx: &mut TestAppContext) {
    let kinds = |cx: &mut TestAppContext, ws: &Entity<Workspace>| sent(cx, ws).iter().filter(|v| v["type"] == "control_request").map(|v| v["request"]["subtype"].as_str().unwrap_or("").to_string()).filter(|k| k == "interrupt" || k == "background_tasks").collect::<Vec<_>>();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"long job"}]), json!({"status": "working"}))); frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { let s = w.sess_mut("s").unwrap(); for e in crate::core::claude::parse(r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"b1","name":"Bash","input":{"command":"make"}}]}}"#, "/p") { crate::core::session::reduce(&mut s.convo, e, 1); } w.chat.test_answers.insert("background_tasks".into(), json!({"backgrounded": true})); w.send("one".into(), Some("s".into()), vec![], cx); w.read_now("s", cx); w.read_now("s", cx); })); cx.run_until_parked();
    assert_eq!(kinds(cx, &ws), ["background_tasks"], "one press or two");
    // taken in, and another is queued with a plain Enter meanwhile
    cx.update(|cx| ws.update(cx, |w, cx| { w.sess_mut("s").unwrap().convo.queued.clear(); w.send("later".into(), Some("s".into()), vec![], cx); })); cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked(); assert_eq!(kinds(cx, &ws), ["background_tasks"], "it waits its turn");
    // Claude writes: two presses at once are one interrupt, and a later one asks again
    cx.update(|cx| ws.update(cx, |w, cx| { w.sess_mut("s").unwrap().convo.msgs.push(crate::core::claude::Msg::Text { text: "…".into(), streaming: true, open: true }); w.sess_mut("s").unwrap().convo.msgs.each_mut(|_| true, |m| if let crate::core::claude::Msg::Tool(t) = m { t.state = crate::core::claude::ToolState::Done; }); w.read_now("s", cx); w.read_now("s", cx); })); assert_eq!(kinds(cx, &ws).iter().filter(|k| *k == "interrupt").count(), 1);
    cx.run_until_parked(); cx.update(|cx| ws.update(cx, |w, cx| w.read_now("s", cx))); assert_eq!(kinds(cx, &ws).iter().filter(|k| *k == "interrupt").count(), 2);
}
/// The first message waits for its checkpoint; what is sent right after it comes after it, in order, and can be taken back.
#[gpui_kit::test]
fn a_quick_second_message_comes_second(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h);
    let q = cx.update(|cx| ws.update(cx, |w, cx| { for t in ["first", "second", "third"] { w.send(t.into(), Some("s".into()), vec![], cx); } w.read_now("s", cx); assert!(w.chat.test_sent.iter().all(|l| !l.contains("second"))); let q = w.sess("s").unwrap().convo.queued[1].uuid.clone(); w.take_back("s", Some(q.clone()), true, cx); q })); wait_for(cx, h, "written", |cx| sent(cx, &ws).iter().any(|v| v["request"]["send_now"] == true));
    let v: Vec<String> = sent(cx, &ws).iter().filter(|v| v["type"] == "user" || v["request"]["send_now"] == true).map(|v| if v["type"] == "user" { v["message"]["content"][0]["text"].as_str().or(v["message"]["content"].as_str()).unwrap_or("").to_string() } else { "now".into() }).collect(); assert_eq!(v, ["first", "second", "now"]); assert!(!sent(cx, &ws).iter().any(|v| v["uuid"] == q.as_str())); assert_eq!(draft(cx, &ws), "third");
}
/// What is sent while the checkpoint before a message is made is read after it, each once and in order, also when the Claude from before
/// ends meanwhile, Esc is pressed, or the turn before is only now over.
#[gpui_kit::test]
fn messages_behind_a_checkpoint_go_once_and_in_order(cx: &mut TestAppContext) {
    use crate::core::engine::EngineEv;
    for way in ["", "exited", "esc", "result"] {
        let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h);
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| {
            w.chat.live.insert("s".into()); w.send("A".into(), Some("s".into()), vec![], cx); w.send("B".into(), Some("s".into()), vec!["data:image/png;base64,iVBORw0KGgo=".into()], cx);
            match way { "exited" => w.on_engine("s".into(), EngineEv::Exited(1), window, cx), "esc" => w.stop("s", cx), "result" => w.on_engine("s".into(), EngineEv::Line(json!({"type":"result","subtype":"success","result":""}).to_string()), window, cx), _ => {} }
            w.send("C".into(), Some("s".into()), vec![], cx); w.send("D".into(), Some("s".into()), vec![], cx);
        })).unwrap();
        wait_for(cx, h, "written", |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(100)); sent(cx, &ws).iter().filter(|v| v["type"] == "user").count() >= 4 });
        let read = |cx: &mut TestAppContext| -> Vec<String> { sent(cx, &ws).iter().filter(|v| v["type"] == "user").map(|v| v["message"]["content"][0]["text"].as_str().or(v["message"]["content"][1]["text"].as_str()).or(v["message"]["content"].as_str()).unwrap_or("").to_string()).collect() };
        cx.executor().advance_clock(std::time::Duration::from_secs(1)); cx.run_until_parked(); assert_eq!(read(cx), ["A", "B", "C", "D"], "{way}");
        cx.read(|cx| { let w = ws.read(cx); let s = w.sess("s").unwrap(); assert_eq!((s.convo.queued.len(), s.queue.len(), w.chat.first.len()), (3, 0, 0), "{way}"); assert!(way == "result" || matches!(s.convo.msgs.last(), Some(crate::core::claude::Msg::User { text, .. }) if text == "A"), "{way}: no error"); assert!(crate::ui::chat::logic::is_busy(s), "{way}"); });
        // (Esc still counts: a Claude that does not answer it is ended)
        if way == "esc" { cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked(); assert!(cx.read(|cx| !crate::ui::chat::logic::is_busy(ws.read(cx).sess("s").unwrap()))); }
        // Claude ends now, with none of them read: each is kept once, to be sent again
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_engine("s".into(), EngineEv::Exited(1), window, cx))).unwrap(); cx.read(|cx| assert_eq!(ws.read(cx).sess("s").unwrap().queue, ["B", "C", "D"], "{way}"));
        // (with its picture)
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.chat.test_sent.clear(); w.send("E".into(), Some("s".into()), vec![], cx); w.on_engine("s".into(), EngineEv::Line(json!({"type":"result","subtype":"success","result":""}).to_string()), window, cx); })).unwrap();
        wait_for(cx, h, "sent again", |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(100)); sent(cx, &ws).iter().any(|v| v["type"] == "user" && v.to_string().contains("\"B\"")) }); assert!(sent(cx, &ws).iter().any(|v| v.to_string().contains("\"B\"") && v.to_string().contains("iVBORw0KGgo=")), "{way}"); assert!(cx.read(|cx| ws.read(cx).chat.queue_pics.is_empty()));
        // (the next round has the same conversation: one window of it at a time)
        cx.update_window(h, |_, window, _| window.remove_window()).unwrap(); cx.run_until_parked();
    }
}
/// Claude ended with a message queued: the next one's turn ends as a turn does (its checkpoint, its task).
#[gpui_kit::test]
fn a_claude_that_ended_leaves_nothing_waiting(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"long job"}]), json!({"status": "working"}))); frame(cx, h);
    let line = |cx: &mut TestAppContext, l: String| cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_engine("s".into(), crate::core::engine::EngineEv::Line(l), window, cx))).unwrap(); let left = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.waits.len());
    line(cx, json!({"type":"command_lifecycle","command_uuid":"u1","state":"queued"}).to_string()); assert_eq!(left(cx), 1);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_engine("s".into(), crate::core::engine::EngineEv::Exited(0), window, cx))).unwrap(); assert_eq!(left(cx), 0);
    line(cx, json!({"type":"command_lifecycle","command_uuid":"u2","state":"queued"}).to_string()); line(cx, "{\"type\":\"tern\",\"what\":\"gap\"}".into()); assert_eq!(left(cx), 0);
}
/// The @ menu writes a name with a $ as it is.
#[gpui_kit::test]
fn the_file_menu_writes_a_name_with_a_dollar(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h); focus_box(cx, h, &ws); let rows = |cx: &mut TestAppContext, q: &str| { let q = q.to_string(); cx.update(|cx| ws.update(cx, |w, cx| { w.set_draft("s", format!("@{q}"), cx); let u = w.panes_ui.get_mut("s").unwrap(); u.mention = Some((q.clone(), vec![("app/$id.tsx".into(), vec![])])); u.mention_ask = Some(q); })); frame(cx, h); };
    rows(cx, "id"); press(cx, h, "enter"); assert_eq!(draft(cx, &ws), "@app/$id.tsx ");
    rows(cx, "id"); clear_probes(); frame(cx, h); click(cx, h, "fmi-0"); assert_eq!(draft(cx, &ws), "@app/$id.tsx ");
}

/// (0.18.2) A turn interrupted while a message waits: Claude goes on with the message at once. It is not a finished turn,
/// its task is not stopped, and Stop's 3 seconds are over (it ended Claude in the middle of the message's answer before).
#[gpui_kit::test]
fn a_turn_that_makes_way_for_a_message_goes_on(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"long job"}]), json!({"status": "working"})));
    frame(cx, h);
    let feed = |cx: &mut TestAppContext, l: serde_json::Value| cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| for e in crate::core::claude::parse(&l.to_string(), "/p") { w.apply_ev("s", e, window, cx); })).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.live.insert("s".into()); w.send("a correction".into(), Some("s".into()), vec![], cx); }));
    let u = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.queued[0].uuid.clone());
    feed(cx, json!({"type":"command_lifecycle","command_uuid":u,"state":"queued"}));
    cx.update(|cx| ws.update(cx, |w, cx| w.stop("s", cx)));
    feed(cx, json!({"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_tools","result":""}));
    assert!(cx.read(|cx| !ws.read(cx).sess("s").unwrap().unread && !ws.read(cx).chat.user_stopped.contains("s")), "not over");
    feed(cx, json!({"type":"command_lifecycle","command_uuid":u,"state":"started"}));
    cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked();
    cx.read(|cx| { let w = ws.read(cx); let s = w.sess("s").unwrap(); assert!(crate::ui::chat::logic::is_busy(s) && w.chat.live.contains("s"), "Claude was ended while it answered: {:?}", s.convo.status); assert!(s.convo.waits.is_empty() && s.convo.queued.is_empty()); });
}

/// A message sent while Claude works goes to Claude at once and shows as queued (Claude reads it at its next step, not
/// after the whole turn); ↑ in the empty box takes it back to edit; when Claude takes it in, it moves into the conversation.
#[gpui_kit::test]
fn a_message_sent_while_claude_works_is_queued_and_can_be_taken_back(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"long job"}]), json!({"status": "working"})));
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.test_sent.clear(); w.send("and also this".into(), Some("s".into()), vec![], cx); }));
    frame(cx, h);
    let first: Vec<serde_json::Value> = sent(cx, &ws);
    let uuid = first.iter().find(|v| v["type"] == "user").and_then(|v| v["uuid"].as_str()).expect("sent to Claude at once, with an id").to_string();
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.queued.len()), 1);
    assert!(probe_at("queued-0").is_some(), "shown as queued");
    // ↑ in the empty box: Tern asks Claude Code to withdraw it
    focus_box(cx, h, &ws); press(cx, h, "up");
    assert!(sent(cx, &ws).iter().any(|v| v["request"]["subtype"] == "cancel_async_message" && v["request"]["message_uuid"] == uuid.as_str()), "withdrawn by its id");
    // Claude Code says it was withdrawn: back in the box, out of the queue
    cx.update(|cx| ws.update(cx, |w, cx| w.taken_back("s", &uuid, true, true, cx)));
    cx.run_until_parked(); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.queued.is_empty()));
    assert_eq!(draft(cx, &ws), "and also this", "back in the box to edit");
    // another one that Claude takes in: it moves into the conversation, after what came before
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.test_sent.clear(); w.send("second thought".into(), Some("s".into()), vec![], cx); }));
    let u2 = sent(cx, &ws).iter().find(|v| v["type"] == "user").and_then(|v| v["uuid"].as_str()).unwrap().to_string();
    cx.update(|cx| ws.update(cx, |w, cx| { let s = w.sess_mut("s").unwrap();
        for e in crate::core::claude::parse(&json!({"type":"user","isReplay":true,"uuid":u2,"parent_tool_use_id":null,"message":{"role":"user","content":[{"type":"text","text":"second thought"}]}}).to_string(), "/p") { crate::core::session::reduce(&mut s.convo, e, 1); } cx.notify(); }));
    let (q, last) = cx.read(|cx| { let s = ws.read(cx).sess("s").unwrap(); (s.convo.queued.len(), s.convo.msgs.last().cloned()) });
    assert_eq!(q, 0);
    assert!(matches!(last, Some(crate::core::claude::Msg::User { text, .. }) if text == "second thought"), "in the conversation where Claude took it in");
    // Claude Code says it had already read one: it stays, and you are told
    cx.update(|cx| ws.update(cx, |w, cx| { w.sess_mut("s").unwrap().convo.queued.push(crate::core::session::Queued { text: "late".into(), images: vec![], uuid: "u3".into() }); w.taken_back("s", "u3", false, true, cx); }));
    // (0.11.1) Claude Code's word that it was withdrawn took it out of the queue before the answer came: its text still
    // comes back to the box (it was lost before)
    cx.update(|cx| ws.update(cx, |w, cx| { w.set_draft("s", String::new(), cx); w.sess_mut("s").unwrap().convo.queued.push(crate::core::session::Queued { text: "edit me".into(), images: vec![], uuid: "u4".into() }); w.take_back("s", Some("u4".into()), true, cx); w.sess_mut("s").unwrap().convo.queued.retain(|q| q.uuid != "u4"); w.taken_back("s", "u4", true, true, cx); }));
    assert_eq!(cx.read(|cx| ws.read(cx).draft("s")), "edit me", "back in the box even when the queue no longer had it");
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.queued.len()), 1, "kept: Claude has it");
}


/// Two projects open: clicking the other project's tab shows its files (they were never read when Tern started with
/// the first one active, and the tree stayed empty).
#[gpui_kit::test]
fn switching_projects_shows_the_other_projects_files(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    let other = std::env::temp_dir().join(format!("tern-uitest-proj2-{}", std::process::id())); std::fs::create_dir_all(other.join("src")).unwrap();
    std::fs::write(other.join("main.rs"), "fn main() {}\n").unwrap(); std::fs::write(other.join("src/lib.rs"), "\n").unwrap();
    let mut p2 = st["projects"][0].clone(); p2["id"] = json!("p2"); p2["name"] = json!("second"); p2["root"] = json!(other.to_string_lossy()); p2["sessions"] = json!([]); p2["activeSession"] = json!(null); p2["panes"] = json!([]);
    p2["expanded"] = json!({ other.join("src").to_string_lossy(): true });
    st["projects"].as_array_mut().unwrap().push(p2);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let names = |cx: &mut TestAppContext| cx.read(|cx| { let w = ws.read(cx); let p = w.project().unwrap(); crate::ui::tree::rows(&w.tree, &p.root, &p.expanded).into_iter().map(|r| r.name).collect::<Vec<_>>() });
    assert!(names(cx).contains(&"a.py".to_string()), "the first project's files");
    click(cx, h, "ptab-p2");
    let n = names(cx);
    assert!(n.contains(&"main.rs".to_string()) && n.contains(&"lib.rs".to_string()), "the second project's files and its open folder: {n:?}");
    click(cx, h, "ptab-p");
    assert!(names(cx).contains(&"a.py".to_string()), "and back");
    let _ = std::fs::remove_dir_all(other);
}

/// The Workspace a window shows.
pub(crate) fn workspace(root: &gpui_kit::AnyView, cx: &gpui_kit::App) -> Option<Entity<Workspace>> {
    let v = root.clone().downcast::<gpui_component::Root>().ok()?.read(cx).view().clone();
    v.downcast::<crate::ui::wins::PanelWin>().ok()?.read(cx).ws.upgrade()
}

/// Wait for something that comes from the network (real threads), drawing meanwhile. Up to 30 seconds by the clock
/// (a busy CI machine draws frames slowly: counting frames gave up too early there).
pub(crate) fn wait_for(cx: &mut TestAppContext, h: AnyWindowHandle, what: &str, f: impl Fn(&mut TestAppContext) -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while std::time::Instant::now() < until { cx.update_window(h, |root, window, cx| { if let Some(w) = workspace(&root, cx) { w.update(cx, |w, cx| w.pump_remote(window, cx)); } }).unwrap(); frame(cx, h); if f(cx) { return } std::thread::sleep(std::time::Duration::from_millis(30)); }
    let said = cx.update_window(h, |root, _, cx| workspace(&root, cx).and_then(|w| w.read(cx).toast.clone())).ok().flatten();
    panic!("never happened: {what} (the window says: {said:?})");
}

/// `wait_for`, with the test clock moving (Claude's output reaches the window once per frame timer).
fn wait_live(cx: &mut TestAppContext, h: AnyWindowHandle, what: &str, f: impl Fn(&mut TestAppContext) -> bool) {
    for _ in 0..300 {
        let evs: Vec<_> = std::mem::take(&mut *crate::core::remote::TEST_ENGINE_Q.lock().unwrap());
        if !evs.is_empty() { cx.update_window(h, |root, window, cx| { if let Some(w) = workspace(&root, cx) { w.update(cx, |w, cx| for (id, e) in evs { w.on_engine(id, e, window, cx); }); } }).unwrap(); }
        wait_for(cx, h, what, |_| true); if f(cx) { return } std::thread::sleep(std::time::Duration::from_millis(30));
    }
    panic!("never happened: {what}");
}

// ------------------------------------------------------------------ review 0.6.6 (tests only; all ignored)

/// The machine runs the team (0.6.5): a task handed out there shows on the laptop as it goes, with its Inbox item;
/// approving it on the laptop approves it there.
#[gpui_kit::test]
fn the_machines_team_shows_on_the_laptop(cx: &mut TestAppContext) {
    use crate::core::remote::{client::Link, proto::Op};
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bin = std::env::temp_dir().join(format!("tern-team-ui-{}", std::process::id())); let _ = std::fs::remove_dir_all(&bin); std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, "#!/bin/sh\nwhile read l; do echo '{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"all done\"}]}}'; echo '{\"type\":\"result\",\"subtype\":\"success\"}'; done\n").unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let home = crate::core::remote::testkit::home("team-ui", &claude.to_string_lossy());
    crate::core::remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed);
    struct Off; impl Drop for Off { fn drop(&mut self) { crate::core::remote::TEST_PUMP.store(false, std::sync::atomic::Ordering::Relaxed); } } let _off = Off;
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let root_h = shop.to_string_lossy().to_string();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_live(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &root_h);
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_open_folder(&root, cx)));
    frame(cx, h);
    // a phone starts a manager and a worker there, and the manager hands the worker a task
    let pdir = bin.join("phone"); std::fs::create_dir_all(&pdir).unwrap();
    let addr = crate::core::remote::TEST_ADDRS.lock().unwrap().as_ref().unwrap()[&home.id].clone();
    let phone = crate::core::remote::rt().block_on(async {
        let ep = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).secret_key(crate::core::remote::auth::secret_key_in(&pdir)).relay_mode(iroh::RelayMode::Disabled).alpns(vec![crate::core::remote::ALPN.to_vec()]).bind().await.unwrap();
        let l = Link::open(ep, addr, "Phone".into(), None, |_, _| {});
        l.online(std::time::Duration::from_secs(20)).await.unwrap();
        for (sid, t) in [("tm", "Manager"), ("tw", "Worker")] {
            l.start(sid, vec![], root_h.clone(), String::new()).await.unwrap();
            l.call(Op::Call { f: "sess_note".into(), args: json!({ "sid": sid, "title": t, "project": root_h }) }).await.unwrap();
        }
        l.call(Op::Call { f: "team_send".into(), args: json!({ "root": root_h, "from": "tm", "to": "tw", "title": "Tidy up", "brief": "Tidy the folder" }) }).await.unwrap();
        l
    });
    // the laptop reads the machine: the task done, its Inbox item with the worker's answer
    let inbox = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).project().map(|p| p.inbox.clone()).unwrap_or_default());
    for _ in 0..60 {
        cx.update(|cx| ws.update(cx, |w, cx| { w.remote.synced.clear(); w.remote_sessions_sync(&root, cx); }));
        wait_live(cx, h, "read", |cx| cx.read(|cx| !ws.read(cx).remote.syncing.contains(&root)));
        if !inbox(cx).is_empty() { break }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let items = inbox(cx);
    assert!(items.iter().any(|i| i.summary.contains("all done") && i.title.contains("Tidy up")), "{items:?}");
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().any(|t| t.title == "Tidy up" && t.status == "done")));
    // approved on the laptop: approved on the machine
    let iid = items[0].id.clone();
    cx.update(|cx| ws.update(cx, |w, cx| w.inbox_state(&iid, "approved", cx)));
    let st = || crate::core::remote::rt().block_on(async { phone.call(Op::Call { f: "team_state".into(), args: json!({ "root": root_h }) }).await.unwrap() });
    // (by its id: the manager's own finished turn may come in front of it meanwhile)
    let now = || { let s = st(); s["inbox"].as_array().into_iter().flatten().find(|i| i["id"] == iid.as_str()).map(|i| i["state"].clone()).unwrap_or(s) };
    for _ in 0..100 { if now() == "approved" { break } std::thread::sleep(std::time::Duration::from_millis(30)); }
    assert_eq!(now(), "approved", "item {iid}: {}", st());
    crate::core::remote::rt().block_on(async { phone.stop("tm").await; phone.stop("tw").await; });
    phone.close();
    let _ = std::fs::remove_dir_all(&bin);
}

/// Sessions belong to the machine: a session started from a phone shows on the laptop, live; the phone's message
/// shows there, the laptop answers Claude's question, and the phone sees the answer.
#[gpui_kit::test]
fn a_session_started_on_another_device_shows_live(cx: &mut TestAppContext) {
    use crate::core::remote::{client::Link, proto::SessEv};
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bin = std::env::temp_dir().join(format!("tern-shared-ui-{}", std::process::id())); let _ = std::fs::remove_dir_all(&bin); std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, r#"#!/bin/sh
echo '{"type":"system","subtype":"init","session_id":"cid-ui"}'
while read l; do
  case "$l" in
    *control_response*) echo '{"type":"assistant","message":{"id":"m3","content":[{"type":"text","text":"allowed"}]}}'; echo '{"type":"result","subtype":"success"}';;
    *'"ask"'*) echo '{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}';;
    *) echo '{"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"hi there"}]}}'; echo '{"type":"result","subtype":"success"}';;
  esac
done
"#).unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let home = crate::core::remote::testkit::home("shared", &claude.to_string_lossy());
    crate::core::remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed);
    struct Off; impl Drop for Off { fn drop(&mut self) { crate::core::remote::TEST_PUMP.store(false, std::sync::atomic::Ordering::Relaxed); } } let _off = Off;
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    // the laptop opens the folder on the machine
    let _ = crate::core::remote::link(&home.id);
    wait_live(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &shop.to_string_lossy());
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_open_folder(&root, cx)));
    frame(cx, h);
    // a phone starts a session there and writes into it
    let pdir = bin.join("phone"); std::fs::create_dir_all(&pdir).unwrap();
    let addr = crate::core::remote::TEST_ADDRS.lock().unwrap().as_ref().unwrap()[&home.id].clone();
    let pev: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default(); let p2 = pev.clone();
    let phone = crate::core::remote::rt().block_on(async {
        let ep = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).secret_key(crate::core::remote::auth::secret_key_in(&pdir)).relay_mode(iroh::RelayMode::Disabled).alpns(vec![crate::core::remote::ALPN.to_vec()]).bind().await.unwrap();
        let l = Link::open(ep, addr, "Phone".into(), None, move |_, e| if let SessEv::Line(x) = e { p2.lock().unwrap().push(x) });
        l.online(std::time::Duration::from_secs(20)).await.unwrap();
        l.start("phone-1", vec![], shop.to_string_lossy().into(), String::new()).await.unwrap();
        l.call(crate::core::remote::proto::Op::Call { f: "sess_note".into(), args: json!({ "sid": "phone-1", "title": "From the phone" }) }).await.unwrap();
        l.send("phone-1", r#"{"type":"user","message":{"role":"user","content":"hello"}}"#.into()).await.unwrap();
        l
    });
    for _ in 0..200 { if pev.lock().unwrap().iter().any(|l| l.contains("\"result\"")) { break } std::thread::sleep(std::time::Duration::from_millis(30)); }
    // the laptop reads the machine's sessions: the phone's is there, named, and joined (it runs)
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_sessions_sync(&root, cx)));
    wait_live(cx, h, "the phone's session on the laptop", |cx| cx.read(|cx| ws.read(cx).saved.projects.iter().any(|p| p.root == root && p.sessions.iter().any(|s| s.id == "phone-1" && s.title == "From the phone"))));
    wait_live(cx, h, "joined", |cx| cx.read(|cx| ws.read(cx).chat.live.contains("phone-1")));
    // the phone asks Claude something that needs an answer: the laptop shows the phone's message and the question
    crate::core::remote::rt().block_on(async { phone.send("phone-1", r#"{"type":"user","message":{"role":"user","content":"ask"}}"#.into()).await.unwrap() });
    let msgs = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).sess("phone-1").map(|s| s.convo.msgs.clone()).unwrap_or_default());
    wait_live(cx, h, "the question on the laptop", |cx| msgs(cx).iter().any(|m| matches!(m, crate::core::claude::Msg::Perm { id, .. } if id == "r1")));
    assert!(msgs(cx).iter().any(|m| matches!(m, crate::core::claude::Msg::User { text, .. } if text == "ask")), "the phone's message shows on the laptop: {:?}", msgs(cx));
    // answered on the laptop: the phone sees the answer, Claude goes on, the laptop shows it
    cx.update(|cx| ws.update(cx, |w, cx| w.answer_card("phone-1", "r1", Some("allow"), None, None, cx)));
    wait_live(cx, h, "Claude went on", |cx| msgs(cx).iter().any(|m| matches!(m, crate::core::claude::Msg::Text { text, .. } if text.contains("allowed"))));
    for _ in 0..200 { if pev.lock().unwrap().iter().any(|l| l.contains("tern_echo") && l.contains("r1")) { break } std::thread::sleep(std::time::Duration::from_millis(30)); }
    assert!(pev.lock().unwrap().iter().any(|l| l.contains("tern_echo") && l.contains("r1")), "the phone saw the laptop's answer");
    // closed on the laptop: closed on the machine
    cx.update(|cx| ws.update(cx, |w, cx| w.close_session("phone-1", cx)));
    wait_live(cx, h, "closed on the machine", |_| crate::core::remote::host::reg_load(&home.dir.join(".remote")).iter().all(|e| e.sid != "phone-1"));
    phone.close();
    let _ = std::fs::remove_dir_all(&bin);
}

// ---------------------------------------------------------------- review 0.6.3: reproductions (the window's side)
/// A stand-in for claude for the review's tests: names its session and answers every message ("hi there", a new
/// message id each time).
fn rv_ui_claude(name: &str) -> std::path::PathBuf {
    let bin = std::env::temp_dir().join(format!("tern-rv-ui-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&bin); std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, r#"#!/bin/sh
echo '{"type":"system","subtype":"init","session_id":"cid-rv-ui"}'
n=0
while read l; do
  n=$((n+1))
  echo "{\"type\":\"assistant\",\"message\":{\"id\":\"m$n\",\"content\":[{\"type\":\"text\",\"text\":\"hi there\"}]}}"; echo '{"type":"result","subtype":"success"}'
done
"#).unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    claude
}
struct RvPumpOff; impl Drop for RvPumpOff { fn drop(&mut self) { crate::core::remote::TEST_PUMP.store(false, std::sync::atomic::Ordering::Relaxed); } }
/// A phone: a second device of the machine `id`.
fn rv_phone(dir: &std::path::Path, id: &str, evs: std::sync::Arc<std::sync::Mutex<Vec<String>>>) -> crate::core::remote::client::Link {
    use crate::core::remote::{client::Link, proto::SessEv};
    std::fs::create_dir_all(dir).unwrap();
    let addr = crate::core::remote::TEST_ADDRS.lock().unwrap().as_ref().unwrap()[id].clone();
    crate::core::remote::rt().block_on(async {
        let ep = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).secret_key(crate::core::remote::auth::secret_key_in(dir)).relay_mode(iroh::RelayMode::Disabled).alpns(vec![crate::core::remote::ALPN.to_vec()]).bind().await.unwrap();
        let l = Link::open(ep, addr, "Phone".into(), None, move |_, e| if let SessEv::Line(x) = e { evs.lock().unwrap().push(x) });
        l.online(std::time::Duration::from_secs(20)).await.unwrap();
        l
    })
}
fn rv_sync(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, root: &str) {
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_sessions_sync(root, cx)));
    wait_live(cx, h, "the machine's list read", |cx| cx.read(|cx| !ws.read(cx).remote.syncing.contains(root)));
}

/// B4. A new session in a project on another machine is started there as soon as its message box has the focus (the
/// warm-up), so the machine lists it before it has a name. The next reading of the list (every 30 s) gives the
/// machine this window's placeholder ("Session 2") as its name; the first message then names the session here, and
/// the reading after that puts the placeholder back. With one device only: every new session of a remote project
/// whose first message is written a little after opening it ends up called "Session N".
#[gpui_kit::test]
fn review_063_a_new_remote_sessions_name_stays(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let claude = rv_ui_claude("name");
    let home = crate::core::remote::testkit::home("rv-name", &claude.to_string_lossy());
    crate::core::remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed); let _off = RvPumpOff;
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_live(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &shop.to_string_lossy());
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_open_folder(&root, cx)));
    frame(cx, h);
    // a new session; its message box gets the focus: Claude is started there ahead of the first message
    let sid = cx.update(|cx| ws.update(cx, |w, cx| { let s = w.new_session(cx); w.warm(&s); s }));
    let reg = || crate::core::remote::host::reg_load(&home.dir.join(".remote"));
    wait_live(cx, h, "started on the machine", |_| reg().iter().any(|e| e.sid == sid));
    let placeholder = cx.read(|cx| ws.read(cx).sess(&sid).unwrap().title.clone());
    // the list is read while the first message is being written
    rv_sync(cx, h, &ws, &root);
    // the first message names the session
    cx.update(|cx| ws.update(cx, |w, cx| w.send("Fix the login page".into(), Some(sid.clone()), vec![], cx)));
    wait_live(cx, h, "Claude answered", |cx| cx.read(|cx| ws.read(cx).sess(&sid).is_some_and(|s| s.convo.msgs.iter().any(|m| matches!(m, crate::core::claude::Msg::Text { text, .. } if text.contains("hi there"))))));
    let named = cx.read(|cx| ws.read(cx).sess(&sid).unwrap().title.clone());
    assert_eq!(named, "Fix the login page", "named after its first message");
    // the list is read again
    rv_sync(cx, h, &ws, &root);
    let after = cx.read(|cx| ws.read(cx).sess(&sid).unwrap().title.clone());
    cx.update(|cx| ws.update(cx, |w, cx| w.close_session(&sid, cx)));
    wait_live(cx, h, "closed on the machine", |_| reg().iter().all(|e| e.sid != sid));
    let _ = std::fs::remove_dir_all(claude.parent().unwrap());
    assert_eq!(after, "Fix the login page", "the name stays (the machine was told {placeholder:?} and gave it back)");
}

/// B10. Another device sends the same words twice ("go on", "yes", "continue"): this window shows them once. The echo
/// is dropped when one of the last twelve entries is a message of yours with the same text.
#[gpui_kit::test]
fn review_063_the_same_message_twice_from_another_device_shows_twice(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let claude = rv_ui_claude("twice");
    let home = crate::core::remote::testkit::home("rv-twice", &claude.to_string_lossy());
    crate::core::remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed); let _off = RvPumpOff;
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_live(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &shop.to_string_lossy());
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_open_folder(&root, cx)));
    frame(cx, h);
    let pev: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let phone = rv_phone(&claude.parent().unwrap().join("phone"), &home.id, pev.clone());
    let results = |n: usize| { for _ in 0..200 { if pev.lock().unwrap().iter().filter(|l| l.contains("\"result\"")).count() >= n { return } std::thread::sleep(std::time::Duration::from_millis(30)); } panic!("the phone never saw result {n}") };
    let go = r#"{"type":"user","message":{"role":"user","content":"go on"}}"#;
    crate::core::remote::rt().block_on(async {
        phone.start("phone-2x", vec![], shop.to_string_lossy().into(), String::new()).await.unwrap();
        phone.send("phone-2x", r#"{"type":"user","message":{"role":"user","content":"hello"}}"#.into()).await.unwrap();
    });
    results(1);
    rv_sync(cx, h, &ws, &root);
    wait_live(cx, h, "joined", |cx| cx.read(|cx| ws.read(cx).chat.live.contains("phone-2x")));
    let users = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).sess("phone-2x").map(|s| s.convo.msgs.iter().filter(|m| matches!(m, crate::core::claude::Msg::User { text, .. } if text == "go on")).count()).unwrap_or(0));
    let answers = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).sess("phone-2x").map(|s| s.convo.msgs.iter().filter(|m| matches!(m, crate::core::claude::Msg::Text { .. })).count()).unwrap_or(0));
    crate::core::remote::rt().block_on(async { phone.send("phone-2x", go.into()).await.unwrap() });
    results(2);
    wait_live(cx, h, "the first \"go on\" and its answer on the laptop", |cx| users(cx) == 1 && answers(cx) == 1);
    crate::core::remote::rt().block_on(async { phone.send("phone-2x", go.into()).await.unwrap() });
    results(3);
    wait_live(cx, h, "the second answer on the laptop", |cx| answers(cx) == 2);
    let n = users(cx);
    let all = cx.read(|cx| ws.read(cx).sess("phone-2x").map(|s| s.convo.msgs.clone()).unwrap_or_default());
    cx.update(|cx| ws.update(cx, |w, cx| w.close_session("phone-2x", cx)));
    wait_live(cx, h, "closed on the machine", |_| crate::core::remote::host::reg_load(&home.dir.join(".remote")).iter().all(|e| e.sid != "phone-2x"));
    phone.close();
    let _ = std::fs::remove_dir_all(claude.parent().unwrap());
    assert_eq!(n, 2, "both messages of the phone show on the laptop: {all:?}");
}

/// B9. Two projects of this window on the same machine, one inside the other (a repository and one of its packages,
/// a home folder and a project in it): the machine lists a folder's sessions with those of its subfolders, so the
/// inner project's session is added to the outer project too. The same session is then twice in this window, and
/// everything that finds a session by its id (its output, its folder, renaming, closing) reaches only the first.
#[gpui_kit::test]
fn review_063_a_session_of_a_project_inside_another_shows_once(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let claude = rv_ui_claude("nested");
    let home = crate::core::remote::testkit::home("rv-nested", &claude.to_string_lossy());
    crate::core::remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed); let _off = RvPumpOff;
    let shop = home.dir.join("shop"); let web = shop.join("web"); std::fs::create_dir_all(&web).unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_live(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let (root, inner) = (crate::core::remote::join(&home.id, &shop.to_string_lossy()), crate::core::remote::join(&home.id, &web.to_string_lossy()));
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote_open_folder(&root, cx); w.remote_open_folder(&inner, cx); }));
    frame(cx, h);
    let pev: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let phone = rv_phone(&claude.parent().unwrap().join("phone"), &home.id, pev.clone());
    crate::core::remote::rt().block_on(async {
        phone.start("phone-in", vec![], web.to_string_lossy().into(), String::new()).await.unwrap();
        phone.send("phone-in", r#"{"type":"user","message":{"role":"user","content":"hello"}}"#.into()).await.unwrap();
    });
    for _ in 0..200 { if pev.lock().unwrap().iter().any(|l| l.contains("\"result\"")) { break } std::thread::sleep(std::time::Duration::from_millis(30)); }
    // both projects read the machine's list (each does when it is shown)
    rv_sync(cx, h, &ws, &inner);
    rv_sync(cx, h, &ws, &root);
    let places: Vec<String> = cx.read(|cx| ws.read(cx).saved.projects.iter().filter(|p| p.sessions.iter().any(|s| s.id == "phone-in")).map(|p| p.root.clone()).collect());
    crate::core::remote::rt().block_on(async { phone.stop("phone-in").await; let _ = phone.call(crate::core::remote::proto::Op::Call { f: "sess_forget".into(), args: json!({ "sid": "phone-in" }) }).await; });
    phone.close();
    let _ = std::fs::remove_dir_all(claude.parent().unwrap());
    assert_eq!(places.len(), 1, "the session is in one project of this window, the one whose folder it runs in: {places:?}");
}

/// Work with no window: Claude ran a command on the machine while no window showed its session; when the laptop
/// opens the project, the machine's tab is there with the output, ended with its exit code.
#[gpui_kit::test]
fn a_tab_the_machine_opened_shows_when_the_laptop_comes_back(cx: &mut TestAppContext) {
    use crate::core::remote::client::Link;
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bin = std::env::temp_dir().join(format!("tern-nowin-ui-{}", std::process::id())); let _ = std::fs::remove_dir_all(&bin); std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, "#!/bin/sh\nwhile read l; do :; done\n").unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let home = crate::core::remote::testkit::home("nowin", &claude.to_string_lossy());
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    // a phone started Claude there and went away; Claude then ran a build
    let pdir = bin.join("phone"); std::fs::create_dir_all(&pdir).unwrap();
    let addr = crate::core::remote::TEST_ADDRS.lock().unwrap().as_ref().unwrap()[&home.id].clone();
    crate::core::remote::rt().block_on(async {
        let ep = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).secret_key(crate::core::remote::auth::secret_key_in(&pdir)).relay_mode(iroh::RelayMode::Disabled).alpns(vec![crate::core::remote::ALPN.to_vec()]).bind().await.unwrap();
        let l = Link::open(ep, addr, "Phone".into(), None, |_, _| {});
        l.online(std::time::Duration::from_secs(20)).await.unwrap();
        l.start("nw-ui", vec![], shop.to_string_lossy().into(), String::new()).await.unwrap();
        l.close();
        for _ in 0..100 { if home.host.watched("nw-ui") == Some(false) { break } tokio::time::sleep(std::time::Duration::from_millis(30)).await; }
        let r = crate::core::remote::host::ask_guest("nw-ui", "tern_run", &json!({"command": "echo built-on-server", "title": "Build"}), 30).await.unwrap();
        assert!(r.contains("finished (exit 0)"), "{r}");
    });
    // the laptop opens the project: the tab is there, with the output
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &shop.to_string_lossy());
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote_open_folder(&root, cx); w.remote_sessions_sync(&root, cx); }));
    wait_live(cx, h, "the machine's tab", |cx| cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.id.starts_with("srv-") && t.title == "Build")));
    wait_live(cx, h, "its output and its end", |cx| cx.update(|cx| ws.update(cx, |w, _| w.terms.iter_mut().find(|t| t.id.starts_with("srv-")).is_some_and(|t| t.run == Some(crate::ui::terminal::RunState::Ok) && crate::ui::terntools::term_tail(&mut t.surf.screen(), 50).contains("built-on-server")))));
    let _ = std::fs::remove_dir_all(&bin);
}

/// Review 0.6.4: a machine with a project ("shop") in which Claude ran `cmd` in a tab while no device showed its
/// session; then this window opens the project. Gives the machine, the project's tern:// root and its folder there.
#[cfg(test)]
fn rv64_machine_with_a_tab(cx: &mut TestAppContext, name: &str, cmd: &str) -> (crate::core::remote::testkit::Home, AnyWindowHandle, Entity<Workspace>, String, std::path::PathBuf, std::path::PathBuf) {
    use crate::core::remote::client::Link;
    let bin = std::env::temp_dir().join(format!("tern-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&bin); std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, "#!/bin/sh\nwhile read l; do :; done\n").unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let home = crate::core::remote::testkit::home(name, &claude.to_string_lossy());
    let shop = home.dir.join("shop"); std::fs::create_dir_all(shop.join(".claude")).unwrap();
    std::fs::write(shop.join(".claude/settings.json"), "{\n  \"model\": \"opus\",\n  \"permissions\": { \"allow\": [\"Bash(npm test)\"] }\n}\n").unwrap();
    let pdir = bin.join("phone"); std::fs::create_dir_all(&pdir).unwrap();
    let addr = crate::core::remote::TEST_ADDRS.lock().unwrap().as_ref().unwrap()[&home.id].clone();
    let sid = format!("{name}-s");
    crate::core::remote::rt().block_on(async {
        let ep = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).secret_key(crate::core::remote::auth::secret_key_in(&pdir)).relay_mode(iroh::RelayMode::Disabled).alpns(vec![crate::core::remote::ALPN.to_vec()]).bind().await.unwrap();
        let l = Link::open(ep, addr, "Phone".into(), None, |_, _| {});
        l.online(std::time::Duration::from_secs(20)).await.unwrap();
        l.start(&sid, vec![], shop.to_string_lossy().into(), String::new()).await.unwrap();
        l.close();
        for _ in 0..100 { if home.host.watched(&sid) == Some(false) { break } tokio::time::sleep(std::time::Duration::from_millis(30)).await; }
        if !cmd.is_empty() { let r = crate::core::remote::host::ask_guest(&sid, "tern_run", &json!({"command": cmd, "title": "Build"}), 30).await.unwrap(); assert!(r.contains("finished (exit 0)"), "{r}"); }
    });
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &shop.to_string_lossy());
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote_open_folder(&root, cx); w.remote_sessions_sync(&root, cx); }));
    (home, h, ws, root, shop, bin)
}

/// B4. A tab the machine opened that has ended cannot be closed in the window: closing a tab tells the machine only
/// while its command runs (`close_term` stops a tab's pty, and an ended tab has none; "srv_tab_close" is never
/// called), so the machine keeps it and the window's next look at the machine (every 30 s, and at every start of
/// Tern) puts it back. The manual: "closing one closes it on the machine".
#[gpui_kit::test]
fn review_064_a_finished_tab_of_the_machine_stays_closed(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, h, ws, root, shop, bin) = rv64_machine_with_a_tab(cx, "rv64-close", "echo built-on-server");
    wait_live(cx, h, "the machine's tab, ended", |cx| cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.id.starts_with("srv-") && t.run == Some(crate::ui::terminal::RunState::Ok))));
    let tid = cx.read(|cx| ws.read(cx).terms.iter().find(|t| t.id.starts_with("srv-")).map(|t| t.id.clone()).unwrap());
    // the user closes the tab (its ✕)
    cx.update(|cx| ws.update(cx, |w, cx| w.close_term(&tid, cx)));
    assert!(cx.read(|cx| ws.read(cx).terms.iter().all(|t| t.id != tid)));
    for _ in 0..30 { wait_for(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); }
    let kept = crate::core::remote::call(&root, "srv_tabs", json!({ "root": root })).map(|v| v.as_array().map(|a| a.len()).unwrap_or(0));
    // the window's next look at the machine
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_sessions_sync(&root, cx)));
    for _ in 0..60 { wait_live(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); }
    let back = cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.id == tid));
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    let _ = (std::fs::remove_dir_all(&bin), std::fs::remove_dir_all(&home.dir), shop);
    assert!(!back, "the tab I closed is back in the Terminal panel (the machine still keeps {kept:?} tab(s) of the project)");
}

/// B2, in the window. `/config` (and `/permissions`, `/hooks`, the settings lines of `/doctor`) of a project on
/// another machine reads that machine's settings file through "text_get", which the machine does not answer: the
/// screen says "Reading it from the other machine…" for good and refuses every change. Before 0.6.4 these screens
/// were not about the machine at all; now they show nothing.
#[gpui_kit::test]
fn review_064_the_settings_of_a_server_project_are_read(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, h, ws, root, _shop, bin) = rv64_machine_with_a_tab(cx, "rv64-set", "");
    let path = crate::ui::chat::admin::settings_path("project", &root);
    let mut got = crate::ui::chat::admin::read_settings(&path);
    for _ in 0..100 { if got.1.is_none() { break } wait_for(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); got = crate::ui::chat::admin::read_settings(&path); }
    let direct = crate::core::remote::text_get(&path);
    let _ = ws;
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    let _ = (std::fs::remove_dir_all(&bin), std::fs::remove_dir_all(&home.dir));
    assert!(got.1.is_none() && got.0["model"] == "opus", "after 3 s the screen has {:?} (error {:?}); asked directly: {direct:?}", got.0, got.1);
}

/// Re-check of 0.6.4 (R6, still open). A change made in `/config`, `/permissions` or `/hooks` of a server project is
/// the window's copy of the file plus the change, written whole, with nothing to say what the copy was made from.
/// The copy is read again only while a screen draws, and at most every 5 s. What changed on the machine since
/// (Claude Code adding an "always allow" rule, another device, an editor) is written over.
#[gpui_kit::test]
fn recheck_064_a_settings_change_keeps_what_changed_on_the_machine_meanwhile(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, h, ws, root, shop, bin) = rv64_machine_with_a_tab(cx, "rc64-set", "");
    let path = crate::ui::chat::admin::settings_path("project", &root);
    // the screen is open and has read the file
    let mut got = crate::ui::chat::admin::read_settings(&path);
    for _ in 0..100 { if got.1.is_none() { break } wait_for(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); got = crate::ui::chat::admin::read_settings(&path); }
    assert!(got.1.is_none() && got.0["model"] == "opus", "read: {got:?}");
    // on the machine, a rule is added (the user answered "always allow" to Claude on another device)
    let file = shop.join(".claude/settings.json");
    std::fs::write(&file, "{\n  \"model\": \"opus\",\n  \"permissions\": { \"allow\": [\"Bash(npm test)\", \"Bash(cargo build)\"] }\n}\n").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    // the user switches "Always think" on: what `update_settings` does
    let (mut v, err, _) = crate::ui::chat::admin::read_settings(&path);
    v["alwaysThinkingEnabled"] = json!(true);
    let wrote = crate::ui::chat::admin::write_settings(&path, &v);
    let mut on_disk = String::new();
    for _ in 0..100 { on_disk = std::fs::read_to_string(&file).unwrap_or_default(); if on_disk.contains("alwaysThinkingEnabled") { break } wait_for(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); }
    let _ = ws;
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    let _ = (std::fs::remove_dir_all(&bin), std::fs::remove_dir_all(&home.dir));
    println!("OBS read error {err:?}; write {wrote:?}; the machine's file now: {on_disk}");
    assert!(on_disk.contains("alwaysThinkingEnabled"), "the change was written: {on_disk}");
    assert!(on_disk.contains("cargo build"), "the rule added on the machine 2 s before the change is gone: {on_disk}");
}

/// Final check of 0.6.4 (R6). A settings file of the machine that is not valid JSON: the screen says "Fix the JSON
/// first (Raw tab)". The Raw tab's Save goes through `write_settings` like every other change, so it is sent as a
/// patch, and the machine refuses a patch for a file that is not JSON ("fix it first (Raw JSON)"). The file can no
/// longer be repaired from the screen that says to repair it there.
#[gpui_kit::test]
fn final_064_raw_json_repairs_a_settings_file_of_the_machine_that_is_not_json(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, h, ws, root, shop, bin) = rv64_machine_with_a_tab(cx, "fin64-raw", "");
    let file = shop.join(".claude/settings.json");
    std::fs::write(&file, "{\n  \"model\": \"opus\",\n}\n").unwrap();
    let path = crate::ui::chat::admin::settings_path("project", &root);
    let mut got = crate::ui::chat::admin::read_settings(&path);
    for _ in 0..100 { if got.1.as_deref().is_some_and(|e| e.contains("not valid JSON")) { break } wait_for(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); got = crate::ui::chat::admin::read_settings(&path); }
    let _ = crate::core::remote::take_ui();
    // the Raw tab's Save with the repaired text (admin.rs: "rawsave")
    let fixed: serde_json::Value = serde_json::from_str("{\n  \"model\": \"opus\"\n}\n").unwrap();
    let wrote = crate::ui::chat::admin::write_settings(&path, &fixed);
    let (mut on_disk, mut said) = (String::new(), vec![]);
    for _ in 0..100 { on_disk = std::fs::read_to_string(&file).unwrap_or_default(); for e in crate::core::remote::take_ui() { if let crate::core::remote::RemoteUi::Saved { err: Some(e), .. } = e { said.push(e); } } if serde_json::from_str::<serde_json::Value>(&on_disk).is_ok() || !said.is_empty() { break } wait_for(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); }
    let _ = ws;
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    let _ = (std::fs::remove_dir_all(&bin), std::fs::remove_dir_all(&home.dir));
    println!("OBS the screen read: {:?}; Save answered {wrote:?}; the window was told {said:?}; the machine's file now: {on_disk:?}", got.1);
    assert!(got.1.as_deref().is_some_and(|e| e.contains("not valid JSON")), "the screen read {got:?}");
    assert!(serde_json::from_str::<serde_json::Value>(&on_disk).is_ok(), "Save in the Raw tab answered {wrote:?}, the window was told {said:?}, and the machine's file is still {on_disk:?}");
}

/// Final check of 0.6.4 (R6). A merge patch sends a list whole. The permission rules are a list: a rule added on a
/// device replaces the machine's list with the device's copy plus the rule, so a rule added on the machine since
/// the copy was read ("always allow", answered on another device) is lost. The same for hooks.
#[gpui_kit::test]
fn final_064_a_rule_added_on_a_device_keeps_a_rule_added_on_the_machine_meanwhile(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, h, ws, root, shop, bin) = rv64_machine_with_a_tab(cx, "fin64-list", "");
    let path = crate::ui::chat::admin::settings_path("project", &root);
    let mut got = crate::ui::chat::admin::read_settings(&path);
    for _ in 0..100 { if got.1.is_none() { break } wait_for(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); got = crate::ui::chat::admin::read_settings(&path); }
    assert!(got.1.is_none() && got.0["model"] == "opus", "read: {got:?}");
    // on the machine, Claude Code adds a rule ("always allow", answered on another device)
    let file = shop.join(".claude/settings.json");
    std::fs::write(&file, "{\n  \"model\": \"opus\",\n  \"permissions\": { \"allow\": [\"Bash(npm test)\", \"Bash(cargo build)\"] }\n}\n").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    // the user adds a rule in /permissions on the device
    let (mut v, err, _) = crate::ui::chat::admin::read_settings(&path);
    let mut allow = v["permissions"]["allow"].as_array().cloned().unwrap_or_default(); allow.push(json!("Bash(ls)")); v["permissions"]["allow"] = json!(allow);
    let wrote = crate::ui::chat::admin::write_settings(&path, &v);
    let mut on_disk = String::new();
    for _ in 0..100 { on_disk = std::fs::read_to_string(&file).unwrap_or_default(); if on_disk.contains("Bash(ls)") { break } wait_for(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); }
    let _ = ws;
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    let _ = (std::fs::remove_dir_all(&bin), std::fs::remove_dir_all(&home.dir));
    println!("OBS read error {err:?}; write {wrote:?}; the machine's file now: {on_disk}");
    assert!(on_disk.contains("Bash(ls)"), "the rule was written: {on_disk}");
    assert!(on_disk.contains("cargo build"), "the rule added on the machine 2 s before is gone: {on_disk}");
}

/// Recheck (B4). "A placeholder is never told to the machine" holds for this window's own new sessions, but not for
/// one it gets from the machine's list before it has a name there: it is added as "Session", marked as named, with
/// an empty name remembered for the machine, so the same reading tells the machine "Session" as its name. The device
/// that opened it then takes "Session" in place of its own "Session N" (and loses a name its first message gave it,
/// when that name reached the machine just before this window's "Session" did).
#[gpui_kit::test]
fn recheck_063_a_session_the_machine_has_no_name_for_is_not_given_a_placeholder(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let claude = rv_ui_claude("noname");
    let home = crate::core::remote::testkit::home("rc-noname", &claude.to_string_lossy());
    crate::core::remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed); let _off = RvPumpOff;
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_live(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &shop.to_string_lossy());
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_open_folder(&root, cx)));
    frame(cx, h);
    // the phone opens a new session there and has not written yet (the stand-in names Claude's session at once)
    let pev: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let phone = rv_phone(&claude.parent().unwrap().join("phone"), &home.id, pev.clone());
    crate::core::remote::rt().block_on(async { phone.start("phone-new", vec![], shop.to_string_lossy().into(), String::new()).await.unwrap(); });
    let reg = || crate::core::remote::host::reg_load(&home.dir.join(".remote")).into_iter().find(|e| e.sid == "phone-new");
    for _ in 0..200 { if reg().is_some_and(|e| !e.claude_id.is_empty()) { break } std::thread::sleep(std::time::Duration::from_millis(30)); }
    assert!(reg().is_some_and(|e| e.title.is_empty() && !e.claude_id.is_empty()), "the machine lists it, without a name: {:?}", reg());
    rv_sync(cx, h, &ws, &root);
    let here = cx.read(|cx| ws.read(cx).saved.projects.iter().flat_map(|p| p.sessions.iter()).find(|s| s.id == "phone-new").map(|s| s.title.clone()));
    // (the name is told from a thread)
    for _ in 0..40 { if reg().is_some_and(|e| !e.title.is_empty()) { break } std::thread::sleep(std::time::Duration::from_millis(50)); }
    let there = reg().map(|e| e.title).unwrap_or_default();
    crate::core::remote::rt().block_on(async { phone.stop("phone-new").await; let _ = phone.call(crate::core::remote::proto::Op::Call { f: "sess_forget".into(), args: json!({ "sid": "phone-new" }) }).await; });
    phone.close();
    let _ = std::fs::remove_dir_all(claude.parent().unwrap());
    assert!(here.is_some(), "the session shows in this window");
    assert_eq!(there, "", "this window gave the machine no name for it (here it is called {here:?})");
}

/// Install on a server over SSH (0.6.7): type user@host, Install and connect; its progress shows, and Tern connects
/// with the pairing string the install printed.
#[gpui_kit::test]
fn a_server_is_installed_over_ssh_and_connected(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("ssh-ui", "/usr/bin/false");
    let d = home.dir.join("ssh-bin"); std::fs::create_dir_all(&d).unwrap();
    let ssh = d.join("ssh");
    std::fs::write(&ssh, format!("#!/bin/sh\necho 'Installed: tern-server 0.6.7'\necho 'tern-pair:{}:ABCD-EFGH-JKMN'\n", home.id)).unwrap();
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    let _sg = crate::core::serversetup::SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *crate::core::serversetup::TEST_SSH.lock().unwrap() = Some(ssh.to_string_lossy().to_string());
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-ssh");
    let si = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().unwrap().ssh.clone());
    cx.update_window(h, |_, window, cx| si.update(cx, |s, cx| s.set_value("dev@localhost", window, cx))).unwrap();
    frame(cx, h);
    rc_into_view(cx, h, "rc-ssh-go");
    click(cx, h, "rc-ssh-go");
    wait_for(cx, h, "connected to the server it installed", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let lines = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().map(|d| d.ssh_lines.clone()).unwrap_or_default());
    *crate::core::serversetup::TEST_SSH.lock().unwrap() = None;
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    assert!(lines.iter().any(|l| l.contains("Installed")), "its progress shows: {lines:?}");
}

/// Work in a GitHub codespace (0.6.7): the dialog lists your codespaces (your gh), one tap starts it, sets up Tern
/// Server in it and connects; it is remembered as a codespace, and the globe's menu says when it stops.
#[gpui_kit::test]
fn a_codespace_is_started_set_up_and_connected_in_one_tap(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // the repository's seed on this device; the stand-in server has the key a codespace of that name gets from it
    crate::core::db::keychain::set("tern-codespace-seed-42", &hex::encode([9u8; 32])).unwrap();
    let home = crate::core::remote::testkit::home_keyed("cs-ui", "/usr/bin/false", Some(crate::core::github::codespace_key(&[9u8; 32], "shop-x1").to_bytes()));
    let d = home.dir.join("gh-api");
    let up = |st: &str| cs_json("shop-x1", st, 45, crate::core::github::DEVCONTAINER);
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/shop-x1") if [ -f "$B/started" ]; then r up 200; else r down 200; fi ;;
  "POST https://api.github.com/user/codespaces/shop-x1/start") touch "$B/started"; r empty 200 ;;
  "GET https://api.github.com/repos/octo/shop/contents/.devcontainer/tern/devcontainer.json") r cfg 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) r empty 201 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": [up("Shutdown")]})), ("down", up("Shutdown")), ("up", up("Available")), ("cfg", tern_file(crate::core::github::CFG_VERSION)), ("repo", json!({"id": 42})), ("pk", github_pk())]);
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    wait_for(cx, h, "the codespaces", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.as_ref().is_some_and(|l| l.as_ref().is_ok_and(|v| v.len() == 1)))));
    frame(cx, h);
    rc_into_view(cx, h, "rc-cs-go-0");
    click(cx, h, "rc-cs-go-0");
    wait_for(cx, h, "the codespace answered", |cx| cx.read(|cx| { let w = ws.read(cx); w.remote.states.get(&home.id).is_some_and(|s| s.online()) || w.remote.dlg.as_ref().is_some_and(|d| d.err.is_some() || d.target.is_some()) }));
    let (err, lines, target) = cx.read(|cx| { let d = ws.read(cx).remote.dlg.as_ref().map(|d| (d.err.clone(), d.ssh_lines.clone(), d.target.clone())); d.unwrap_or_default() });
    assert!(err.is_none(), "{err:?} {lines:?}");
    assert_eq!(target.as_deref(), Some(home.id.as_str()), "{lines:?}");
    wait_for(cx, h, "connected to the codespace's Tern Server", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let m = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().find(|m| m.id == home.id).cloned()).expect("remembered");
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    assert_eq!((m.codespace.as_str(), m.idle_min, m.server), ("shop-x1", 45, true), "{m:?}");
    assert!(calls.contains("POST https://api.github.com/user/codespaces/shop-x1/start"), "started through GitHub's API: {calls}");
    assert!(calls.contains("PUT https://api.github.com/user/codespaces/secrets/TERN_TRUST_") && calls.contains("PUT https://api.github.com/user/codespaces/secrets/TERN_ID_"), "this device given as a secret, the codespace's ID kept for the person's other devices: {calls}");
    assert!(!calls.contains("PUT https://api.github.com/user/codespaces/secrets/TERN_SEED_42"), "connecting never writes the repository's seed (0.7.4): {calls}");
}

/// Sign in with GitHub (0.7.3), with nothing installed on the device: the button, then a card with the code (copied
/// already) while GitHub's page opens in Tern's own browser; when GitHub says yes the token is kept and the codespaces
/// show. The device flow's two requests go to github.com, never with a client secret.
#[gpui_kit::test]
fn signing_in_with_github_shows_the_code_and_keeps_the_token(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-gh-signin-{}", std::process::id()));
    let gh = fake_github(&d, r#"
  "POST https://github.com/login/device/code") r code 200 ;;
  "POST https://github.com/login/oauth/access_token") r token 200 ;;
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
"#, &[("code", json!({"device_code": "dc-1", "user_code": "WDJB-MJHT", "verification_uri": "https://github.com/login/device", "interval": 5, "expires_in": 900})),
        ("token", json!({"access_token": "gho_new", "token_type": "bearer", "scope": "codespace,repo"})), ("user", json!({"login": "octo"})), ("list", json!({"codespaces": []}))]);
    crate::core::github::sign_out();
    gh_on(Some(&gh), false);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    frame(cx, h);
    rc_into_view(cx, h, "rc-gh-in");
    click(cx, h, "rc-gh-in");
    wait_for(cx, h, "the card with the code", |cx| cx.read(|cx| ws.read(cx).gh_signin.is_some()));
    frame(cx, h);
    let code_drawn = crate::ui::kit::PROBES.with(|p| p.borrow().get("gh-code").is_some());
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    for _ in 0..4 { cx.executor().advance_clock(std::time::Duration::from_secs(3)); cx.run_until_parked(); frame(cx, h); }
    wait_for(cx, h, "signed in", |cx| cx.read(|cx| ws.read(cx).gh_signin.is_none()));
    let tok = crate::core::github::token();
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    crate::core::github::sign_out(); gh_on(None, false); let _ = std::fs::remove_dir_all(&d);
    assert!(code_drawn, "the code is on screen");
    assert_eq!(copied.as_deref(), Some("WDJB-MJHT"), "and copied already");
    assert_eq!(tok.as_deref(), Some("gho_new"), "the token is kept: {calls}");
    assert!(calls.contains("client_id=Iv-tern-test&scope=codespace%20repo") && !calls.contains("client_secret"), "{calls}");
}

/// A sign-in GitHub no longer accepts (revoked on github.com/settings/applications): forgotten on the device, and
/// "Sign in with GitHub" shows again, never an error with no way out.
#[gpui_kit::test]
fn a_revoked_github_sign_in_offers_signing_in_again(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-gh-revoked-{}", std::process::id()));
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user"*) r bad 401 ;;
"#, &[("bad", json!({"message": "Bad credentials"}))]);
    crate::core::github::sign_out();
    crate::core::db::keychain::set("tern-github-token", "gho_revoked").unwrap();
    gh_on(Some(&gh), false);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    wait_for(cx, h, "the refusal", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| !c.signed_in)));
    frame(cx, h);
    let button = crate::ui::kit::PROBES.with(|p| p.borrow().get("rc-gh-in").is_some());
    let tok = crate::core::github::token();
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d);
    assert!(button, "Sign in with GitHub shows again");
    assert_eq!(tok, None, "the refused token is forgotten");
}

// (each test's stand-in codespace has its own seed: a stand-in server left from an earlier test keeps answering for
// its identity after its folder is gone, so two tests must never share one)
/// A stand-in for GitHub's API (Tern's curl): `cases` are shell case arms on "METHOD URL", `r <name> <code>` answers
/// with a body; every call is written to calls ("METHOD URL BODY").
fn fake_github(d: &std::path::Path, cases: &str, bodies: &[(&str, serde_json::Value)]) -> std::path::PathBuf {
    let _ = std::fs::remove_dir_all(d); std::fs::create_dir_all(d).unwrap();
    for (n, b) in bodies { std::fs::write(d.join(n), b.to_string()).unwrap(); }
    std::fs::write(d.join("empty"), "").unwrap();
    let f = d.join("curl");
    std::fs::write(&f, format!(r#"#!/bin/sh
B="{dir}"
IN=$(cat)
D=$(printf '%s\n' "$IN" | sed -n 's/^data-raw = "\(.*\)"$/\1/p' | sed 's/\\"/"/g')
M=GET; prev=""; U=""
for a in "$@"; do [ "$prev" = "-X" ] && M="$a"; prev="$a"; U="$a"; done
echo "$M $U $D" >> "$B/calls"
r() {{ cat "$B/$1"; printf '
%s' "$2"; }}
case "$M $U" in
{cases}
  *) printf '{{"message":"Not Found"}}
404' ;;
esac
"#, dir = d.to_string_lossy())).unwrap();
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    f
}
/// Tern talks to the stand-in, signed in (or not).
fn gh_on(curl: Option<&std::path::Path>, signed_in: bool) {
    // the IDs a test's codespaces were reached by (the keychain is one for all tests): never another test's
    for n in ["shop", "shop-x1", "shop-y2", "shop-r", "shop-d", "shop-s", "shop-q", "shop-r2", "shop-o", "shop-z", "shop-n", "shop-m", "shop-gone", "shop-a", "shop-b", "shop-foreign", "shop-k", "shop-x4"] { crate::core::github::forget_id(n); }
    *crate::core::github::TEST_CURL.lock().unwrap() = curl.map(|c| c.to_string_lossy().to_string());
    *crate::core::github::TEST_TOKEN.lock().unwrap() = signed_in.then(|| "gho_test".to_string());
}
fn cs_json(name: &str, state: &str, idle: u32, config: &str) -> serde_json::Value {
    json!({"name": name, "display_name": "shop", "repository": {"full_name": "octo/shop"}, "git_status": {"ref": "main"}, "state": state, "machine": {"display_name": "2 cores"}, "idle_timeout_minutes": idle, "devcontainer_path": config})
}
fn tern_file(version: u64) -> serde_json::Value {
    use base64::Engine;
    json!({"content": base64::engine::general_purpose::STANDARD.encode(json!({"name": "Tern", "customizations": {"tern": {"version": version}}}).to_string()), "sha": "abc"})
}
fn github_pk() -> serde_json::Value {
    use base64::Engine;
    json!({"key": base64::engine::general_purpose::STANDARD.encode([7u8; 32]), "key_id": "k1"})
}

/// How a machine is doing, in plain words (0.7.2): busy or not, the memory left, the disk's free space; "almost full"
/// is the machine's own word.
#[gpui_kit::test]
fn a_machines_load_is_said_in_plain_words(_cx: &mut TestAppContext) {
    let w = |v: serde_json::Value| crate::ui::shell::Workspace::load_words(&v);
    assert_eq!(w(json!({"load": 0.2, "cpus": 8, "mem_free_gb": 12.4, "disk_free_gb": 120.0, "disk_low": false})).0, "idle · 12 GB memory free · 120 GB disk free");
    assert_eq!(w(json!({"load": 7.9, "cpus": 8, "mem_free_gb": 0.6, "disk_free_gb": 0.4, "disk_low": true})), ("busy · 0.6 GB memory free · 0.4 GB disk free (almost full)".to_string(), true));
    assert_eq!(w(json!({"disk_free_gb": 3.0})).0, "3.0 GB disk free", "an older machine: what it says");
}

/// Touch (0.7.0): your last message shows Rewind and Edit without a mouse over it; a tap on an older one shows its own.
#[gpui_kit::test]
fn a_messages_buttons_show_by_touch(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"an answer"},{"kind":"user","text":"second question"},{"kind":"text","text":"another"}]), json!({})));
    frame(cx, h); frame(cx, h);
    let has = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key(k));
    let shown = |cx: &mut TestAppContext| { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); };
    shown(cx);
    assert!(!has("ua-edit-2") && !has("ua-edit-0"), "out of the way until a message is tapped (or pointed at)");
    click(cx, h, "ub-2");
    shown(cx);
    assert!(has("ua-edit-2") && has("ua-rew-2"), "a tap on the last message shows its buttons");
    // a tap on the older message
    click(cx, h, "ub-0");
    assert!(cx.read(|cx| ws.read(cx).panes_ui.values().any(|u| u.tapped == Some(0))), "the tap reached the message");
    shown(cx);
    assert!(has("ua-edit-0") && has("ua-rew-0"), "after a tap its buttons show");
    assert!(!has("ua-edit-2"), "and the other message's go away");
}

/// Connect to a Mac: paste its ID, it lets you in, pick a folder on it; its files show in the tree, open, and save
/// back to the other Mac.
#[gpui_kit::test]
fn a_folder_of_another_mac_opens_as_a_project(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("ui", "/usr/bin/false");
    let shop = home.dir.join("shop"); std::fs::create_dir_all(shop.join("src")).unwrap();
    std::fs::write(shop.join("README.md"), "# Shop\n").unwrap(); std::fs::write(shop.join("src/app.py"), "print('hi')\n").unwrap();
    for i in 0..80 { std::fs::create_dir_all(home.dir.join(format!("folder-{i:02}"))).unwrap(); } // a long list to scroll
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    let idi = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().unwrap().id.clone());
    let hid = home.id.clone();
    cx.update_window(h, |_, window, cx| idi.update(cx, |s, cx| s.set_value(hid.clone(), window, cx))).unwrap();
    click(cx, h, "rc-go");
    wait_for(cx, h, "the other Mac's folders", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.browse.as_ref()).is_some_and(|b| b.1.as_ref().is_some_and(|r| r.is_ok()))));
    assert!(home.evs.lock().unwrap().iter().any(|e| matches!(e, crate::core::remote::host::HostEv::Ask { .. })), "the other Mac was asked");
    // the folder list scrolls; Open stays whole inside the window
    cx.update(|cx| ws.update(cx, |w, cx| { let p = crate::core::remote::join(&home.id, &home.dir.to_string_lossy()); w.remote_browse_pub(&p, cx); }));
    wait_for(cx, h, "the long folder list", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.browse.as_ref()).is_some_and(|b| b.1.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|v| v.len() > 50)))));
    let open_btn = crate::ui::kit::PROBES.with(|p| p.borrow().get("rb-open").copied()).expect("Open drawn");
    assert!(open_btn.origin.y + open_btn.size.height <= px(900.) && open_btn.origin.y >= px(0.), "Open is whole in the window: {open_btn:?}");
    // the Mac is remembered for the globe's menu, by its own name
    assert!(cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().any(|m| m.id == home.id && m.name == "Home Mac")), "remembered");
    // go to the shop folder and open it
    let shop_path = crate::core::remote::join(&home.id, &shop.to_string_lossy());
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote_open_folder(&shop_path, cx); }));
    frame(cx, h);
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    assert_eq!(root, shop_path, "a project on the other Mac");
    assert!(cx.read(|cx| ws.read(cx).remote_badge(&root, &crate::theme::Theme::dark()).is_some_and(|b| b.1.starts_with("Connected"))), "its tab says connected");
    let names = |cx: &mut TestAppContext| cx.read(|cx| { let w = ws.read(cx); let p = w.project().unwrap(); crate::ui::tree::rows(&w.tree, &p.root, &p.expanded).into_iter().map(|r| r.name).collect::<Vec<_>>() });
    wait_for(cx, h, "the other Mac's files in the tree", |cx| names(cx).contains(&"README.md".to_string()));
    assert!(names(cx).contains(&"src".to_string()));
    // open a file of the other Mac, change it, save: the other Mac has the change
    let readme = crate::core::remote::join(&home.id, &shop.join("README.md").to_string_lossy());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&readme, window, cx))).unwrap();
    wait_for(cx, h, "the file open", |cx| cx.read(|cx| ws.read(cx).editors.docs.contains_key(&readme)));
    assert_eq!(ed(cx, &ws, &readme), "# Shop\n");
    let st = cx.read(|cx| ws.read(cx).editors.docs[&readme].state.clone());
    cx.update_window(h, |_, window, cx| st.update(cx, |s, cx| s.set_value("# Shop\nEdited from the laptop\n", window, cx))).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| w.save_active(cx)));
    wait_for(cx, h, "the change on the other Mac", |_| std::fs::read_to_string(shop.join("README.md")).unwrap() == "# Shop\nEdited from the laptop\n");
    // Review: the diff is made on the other Mac; staging a file there works too
    std::process::Command::new("git").args(["init", "-q"]).current_dir(&shop).status().unwrap();
    std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]).current_dir(&shop).status().unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.center = crate::ui::shell::Center::Review; w.refresh_git(); cx.notify(); }));
    wait_for(cx, h, "the diff from the other Mac", |cx| cx.read(|cx| ws.read(cx).review_ui.as_ref().is_some_and(|u| u.files.iter().any(|f| f.0 == "README.md"))));
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(u) = w.review_ui.as_mut() { u.cur = Some("README.md".into()); } w.review_file_act_pub("stage", cx); }));
    wait_for(cx, h, "README.md staged on the other Mac", |_| String::from_utf8_lossy(&std::process::Command::new("git").args(["diff", "--cached", "--name-only"]).current_dir(&shop).output().unwrap().stdout).contains("README.md"));
    // the globe's menu: Disconnect; nothing reconnects by itself; Connect from the banner comes back
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.menu = true; cx.notify(); }));
    let i = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().position(|m| m.id == home.id)).expect("in the menu");
    click(cx, h, &format!("rmac-off-{i}"));
    wait_for(cx, h, "disconnected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| !s.online())));
    assert!(crate::core::remote::is_disconnected(&home.id));
    cx.update(|cx| ws.update(cx, |w, _| w.refresh_project()));
    std::thread::sleep(std::time::Duration::from_millis(600)); frame(cx, h);
    assert!(cx.read(|cx| !ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())), "it stays disconnected");
    // a save while away is kept, and written when it is back
    cx.update_window(h, |_, window, cx| st.update(cx, |s, cx| s.set_value("# Shop\nSaved while away\n", window, cx))).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| w.save_active(cx)));
    wait_for(cx, h, "the save kept", |_| crate::core::remote::pending_saves(&home.id) == 1);
    assert_ne!(std::fs::read_to_string(shop.join("README.md")).unwrap(), "# Shop\nSaved while away\n", "not written while away");
    click(cx, h, "rm-retry");
    wait_for(cx, h, "connected again", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    wait_for(cx, h, "the kept save written", |_| std::fs::read_to_string(shop.join("README.md")).unwrap() == "# Shop\nSaved while away\n");
    assert_eq!(crate::core::remote::pending_saves(&home.id), 0);
    let _ = std::fs::remove_dir_all(&home.dir);
}

/// The Mac being worked on: with remote access on, a Mac knocking shows Allow / Deny; Allow lets it in and trusts it.
#[gpui_kit::test]
fn a_mac_asking_to_come_in_is_shown_and_can_be_allowed(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("TERN_REMOTE_LOCAL", "1"); }
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    crate::core::remote::set_access(true).unwrap();
    // another Mac, with its own key, knocks on this one (over the loopback)
    let svc = crate::core::remote::svc().unwrap();
    let port = svc.ep.bound_sockets().into_iter().find(|a| a.is_ipv4()).unwrap().port();
    let me = iroh::EndpointAddr::from_parts(svc.ep.id(), [iroh::TransportAddr::Ip(std::net::SocketAddr::from(([127, 0, 0, 1], port)))]);
    let gdir = std::env::temp_dir().join(format!("tern-guest-{}", std::process::id())); let _ = std::fs::remove_dir_all(&gdir);
    let gep = crate::core::remote::rt().block_on(async { iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).secret_key(crate::core::remote::auth::secret_key_in(&gdir)).relay_mode(iroh::RelayMode::Disabled).bind().await.unwrap() });
    let gid = gep.id().to_string();
    let l = crate::core::remote::client::Link::open(gep, me, "Office Mac".into(), None, |_, _| {});
    wait_for(cx, h, "the question", |cx| cx.read(|cx| ws.read(cx).remote.ask.is_some()));
    assert_eq!(cx.read(|cx| ws.read(cx).remote.ask.as_ref().unwrap().1.clone()), "Office Mac");
    click(cx, h, "ra-allow");
    for _ in 0..200 { if l.state().online() { break } std::thread::sleep(std::time::Duration::from_millis(25)); }
    assert!(l.state().online(), "let in: {:?}", l.state());
    // (0.18.1) let in on the network's thread, not told to the window yet: no part shows it before (the status bar read
    // the list itself, and a kept drawing of it was behind until the event came)
    for _ in 0..200 { if !crate::core::remote::guests().is_empty() { break } std::thread::sleep(std::time::Duration::from_millis(10)); }
    assert!(!crate::core::remote::guests().is_empty()); frame(cx, h);
    assert!(!crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("rm-kick")), "drawn once the window is told, not before");
    // someone works on this Mac: it is kept awake, and the status bar says who is connected
    wait_for(cx, h, "kept awake while connected", |cx| cx.read(|cx| ws.read(cx).remote.awake_auto));
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("rm-kick")), "Disconnect is offered here");
    assert!(cx.read(|cx| ws.read(cx).remote.ask.is_none()), "the card went away");
    assert!(crate::core::remote::host_cfg().is_trusted(&gid), "trusted from now on");
    // Settings → Remote access lists it, and Remove disconnects it
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-remote");
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("rm-id")), "this Mac's ID is shown");
    crate::core::remote::remove_trusted(&gid);
    for _ in 0..200 { if !l.state().online() { break } std::thread::sleep(std::time::Duration::from_millis(25)); }
    assert!(!l.state().online(), "removed: disconnected");
    wait_for(cx, h, "back to sleeping as usual", |cx| cx.read(|cx| !ws.read(cx).remote.awake_auto));
    assert!(!crate::core::remote::host_cfg().is_trusted(&gid));
    l.close();
    crate::core::remote::set_access(false).unwrap();
    let _ = std::fs::remove_dir_all(&gdir);
}

/// With no project open (a Mac only being worked on from elsewhere), Settings still opens: Remote access is there.
#[gpui_kit::test]
fn settings_open_with_no_project(cx: &mut TestAppContext) {
    let st = json!({"projects": [], "activeId": null, "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "acceptEdits", "startModeAsk": true}, "layout": {"tree": 264, "claude": 600, "term": 240, "claudeDock": "side", "claudeH": 320}, "showTree": true});
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).overlay.is_some()), "opened");
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("set-body")), "and drawn");
}

/// A terminal and a run task of a project on another Mac run there.
#[gpui_kit::test]
fn terminals_and_tasks_of_a_remote_project_run_on_the_other_mac(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("term", "/usr/bin/false");
    let d = home.dir.join("site"); std::fs::create_dir_all(&d).unwrap();
    let root = crate::core::remote::join(&home.id, &d.to_string_lossy());
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    st["projects"][0]["root"] = json!(root);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.open_term(cx)));
    frame(cx, h);
    let tid = cx.read(|cx| ws.read(cx).terms[0].id.clone());
    wait_for(cx, h, "the shell on the other Mac", |cx| cx.read(|cx| ws.read(cx).terms[0].pty.as_ref().is_some_and(|p| p.remote.is_some())));
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.terms[0].pty.as_mut() { let _ = p.writer.write_all(b"echo HOME-$((40+2)); pwd\r"); } }));
    let screen = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).terms.iter().find(|t| t.id == tid).map(|t| t.surf.screen().screen().contents()).unwrap_or_default());
    let real = d.canonicalize().unwrap().to_string_lossy().to_string();
    wait_for(cx, h, "the shell's answer", |cx| { let s = screen(cx); s.contains("HOME-42") && s.contains(&real) });
    // a run task: its exit code comes back
    cx.update(|cx| ws.update(cx, |w, cx| w.run_in_terminal("check", "echo TASK-RAN; exit 3", cx)));
    wait_for(cx, h, "the task to end", |cx| cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.cmd.is_some() && t.run == Some(crate::ui::terminal::RunState::Fail))));
    let out = cx.read(|cx| ws.read(cx).terms.iter().find(|t| t.cmd.is_some()).unwrap().surf.screen().screen().contents());
    assert!(out.contains("TASK-RAN") && out.contains("exited with code 3"), "{out}");
    cx.update(|cx| ws.update(cx, |w, cx| w.close_term(&tid, cx)));
    let _ = std::fs::remove_dir_all(&home.dir);
}

/// (0.15.0) A terminal printing as fast as it can (`yes`, and pip-style progress bars redrawn with \r) never freezes the
/// window: its output is parsed on the terminal's own thread, the window redraws once a frame at most, the program
/// waits when the parser is far behind (the bytes waiting stay bounded), and the scrollback stays capped.
#[gpui_kit::test]
fn a_flooding_terminal_never_freezes_the_window(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let cmd = "yes 'pip install torch: downloading wheels at full speed' | head -c 6000000; i=0; while [ $i -lt 20000 ]; do printf '\\r%3d%% |%-50s|' $((i/200)) x; i=$((i+1)); done; echo; echo FLOOD-DONE";
    let id = cx.update(|cx| ws.update(cx, |w, cx| { w.run_in_terminal("flood", cmd, cx); w.terms.iter().find(|t| t.cmd.is_some()).map(|t| t.id.clone()).unwrap() }));
    let (screen, feed) = cx.read(|cx| { let t = ws.read(cx).terms.iter().find(|t| t.id == id).unwrap(); (t.surf.parser.clone(), t.surf.feed.clone().expect("its parser thread")) });
    let want = cx.read(|cx| ws.read(cx).terms.iter().find(|t| t.id == id).unwrap().surf.want.clone());
    // the window's part, once a frame: take the screen to draw it (as TermSurface::screen does), while the flood runs
    let (mut worst, mut behind_max, mut frames) = (std::time::Duration::ZERO, 0usize, 0u32);
    let start = std::time::Instant::now();
    let tail = |screen: &crate::ui::termsurface::Screen| { let mut p = screen.lock().unwrap(); crate::core::termtext::tail(&mut p, 3) };
    while !tail(&screen).contains("FLOOD-DONE") {
        let t0 = std::time::Instant::now();
        want.store(true, std::sync::atomic::Ordering::Release);
        { let g = screen.lock().unwrap(); want.store(false, std::sync::atomic::Ordering::Release); let _ = g.screen().contents_formatted(); }
        worst = worst.max(t0.elapsed()); frames += 1;
        behind_max = behind_max.max(feed.behind());
        assert!(start.elapsed() < std::time::Duration::from_secs(120), "the flood ends");
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    let history = { let mut p = screen.lock().unwrap(); crate::core::termtext::history(&mut p) };
    eprintln!("flood: {:?}, {frames} frames, slowest {worst:?}, parser at most {behind_max} bytes behind, {history} lines kept", start.elapsed());
    assert!(tail(&screen).contains(" 99% |x"), "every byte reached the screen, in order: {}", tail(&screen));
    assert!(worst < std::time::Duration::from_millis(100), "the window never waited long for the screen: slowest {worst:?}");
    assert!(behind_max <= crate::ui::termsurface::FEED_BEHIND + (64 << 10), "the bytes waiting stay bounded: {behind_max}");
    assert!(history <= crate::core::termtext::SCROLLBACK, "the scrollback stays capped: {history}");
    // the window hears the end once (its run turns green) and draws it
    wait_for(cx, h, "the run's end", |cx| cx.read(|cx| ws.read(cx).terms.iter().find(|t| t.id == id).is_some_and(|t| t.run == Some(crate::ui::terminal::RunState::Ok))));
}

/// Claude Code's "not trusted" notice becomes a card (not an error); Not now hides it.
#[gpui_kit::test]
fn an_untrusted_folder_offers_to_trust_it(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_engine("s".into(), crate::core::engine::EngineEv::Stderr("Ignoring 1 permissions.allow entry from .claude/settings.json: this workspace has not been trusted. Run Claude Code interactively here once and accept the trust dialog".into()), window, cx))).unwrap();
    frame(cx, h);
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("trust-now")), "Trust this folder is offered");
    assert!(!cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.iter().any(|m| matches!(m, crate::core::claude::Msg::Error { .. }))), "not shown as an error");
    click(cx, h, "trust-later");
    assert!(!crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("trust-now")) || cx.read(|cx| ws.read(cx).chat.untrusted.is_empty()), "Not now hides it");
}

/// Project tabs and terminal tabs reorder by dragging, like session tabs; a click is still a click.
#[gpui_kit::test]
fn project_and_terminal_tabs_reorder_by_dragging(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    for (id, name) in [("p2", "beta"), ("p3", "gamma")] { let mut p = st["projects"][0].clone(); p["id"] = json!(id); p["name"] = json!(name); p["sessions"] = json!([]); p["activeSession"] = json!(null); p["panes"] = json!([]); st["projects"].as_array_mut().unwrap().push(p); }
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let projects = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).saved.projects.iter().map(|p| p.id.clone()).collect::<Vec<_>>());
    let (from, to) = (center_of("ptab-p3"), end_of("ptab-p", -1.));
    drag_on_desk(cx, h, from, to);
    assert_eq!(projects(cx), ["p3", "p", "p2"], "the third project moved first");
    click(cx, h, "ptab-p2");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()), Some("p2".into()), "a click switches");
    assert_eq!(projects(cx), ["p3", "p", "p2"], "and moves nothing");
    // terminals of the active project
    cx.update(|cx| ws.update(cx, |w, cx| { for i in 1..=3 { let t = task_tab(cx, &format!("t{i}"), "p2", &format!("Terminal {i}"), "ok"); w.terms.push(t); } w.active_term = Some("t1".into()); w.show_term = true; cx.notify(); }));
    frame(cx, h);
    let terms = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).proj_terms().map(|t| t.title.clone()).collect::<Vec<_>>());
    assert_eq!(terms(cx), ["Terminal 1", "Terminal 2", "Terminal 3"]);
    let ids: Vec<String> = cx.read(|cx| ws.read(cx).proj_terms().map(|t| t.id.clone()).collect());
    let (from, to) = (center_of(&format!("tt-{}", ids[0])), end_of(&format!("tt-{}", ids[2]), 1.));
    drag_on_desk(cx, h, from, to);
    assert_eq!(terms(cx), ["Terminal 2", "Terminal 3", "Terminal 1"], "the first terminal moved last");
}

/// Changed files are shown as a count on the Review icon, not as a card over the chat.
#[gpui_kit::test]
fn changed_files_are_a_badge_on_review_not_a_card(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(p) = w.project_mut() { p.git = std::sync::Arc::new(crate::core::gitstat::GitMap::new([("/x/a.py".to_string(), "M".to_string()), ("/x/b.py".to_string(), "?".to_string())], 2, 100)); } cx.notify(); }));
    clear_probes(); frame(cx, h);
    assert!(drawn("rail-review-n"), "a count on the Review icon");
    assert!(!drawn("chg-review"), "no card over the chat");
    click(cx, h, "rail-review");
    assert!(cx.read(|cx| ws.read(cx).center == crate::ui::shell::Center::Review), "the icon opens Review");
}

/// Settings → Shortcuts: Change records the next key press (before any shortcut runs), a taken key moves, Reset and
/// Reset all bring back Tern's defaults; the new keys work at once.
#[gpui_kit::test]
fn shortcuts_can_be_changed_and_reset(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-keymap");
    // (found by name: the list starts under the preset and search controls)
    cx.update_window(h, |_, window, cx| { let i = ws.read(cx).overlay.as_ref().and_then(|o| o.inputs.get("keysearch").cloned()).expect("the search box"); i.update(cx, |s, cx| s.set_value("Go to Line", window, cx)); }).unwrap();
    frame(cx, h);
    let keys = |cx: &mut TestAppContext, id: &str| cx.read(|cx| ws.read(cx).keymap.iter().find(|a| a.id == id).unwrap().keys.clone());
    assert_eq!(keys(cx, "GotoLine"), vec!["meta+l"]);
    let i = cx.read(|cx| ws.read(cx).keymap.iter().position(|a| a.id == "GotoLine").unwrap());
    click(cx, h, &format!("sc-change-{i}"));
    assert_eq!(cx.read(|cx| ws.read(cx).key_rec.clone()).as_deref(), Some("GotoLine"), "recording");
    press(cx, h, "cmd-shift-o");   // GotoFile's key: taken from it
    assert_eq!(keys(cx, "GotoLine"), vec!["meta+shift+o"]);
    assert!(keys(cx, "GotoFile").is_empty(), "the key moved");
    assert!(cx.read(|cx| ws.read(cx).key_rec.is_none()), "done recording");
    assert!(cx.read(|cx| ws.read(cx).overlay.as_ref().is_some_and(|o| o.kind == "settings")), "the old shortcut did not run (Settings is still open)");
    // a plain letter is not a shortcut: still recording
    click(cx, h, &format!("sc-change-{i}"));
    press(cx, h, "a");
    assert!(cx.read(|cx| ws.read(cx).key_rec.is_some()), "still recording after a plain letter");
    press(cx, h, "escape");
    assert!(cx.read(|cx| ws.read(cx).key_rec.is_none()), "Esc cancels");
    // saved with the settings
    assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.shortcuts.get("GotoLine").cloned()), Some(vec!["meta+shift+o".to_string()]));
    click(cx, h, "sc-reset-all");
    assert_eq!(keys(cx, "GotoLine"), vec!["meta+l"]);
    assert_eq!(keys(cx, "GotoFile"), vec!["meta+shift+o"]);
    assert!(cx.read(|cx| ws.read(cx).saved.settings.shortcuts.is_empty()));
}

/// Settings → Languages & Tools for a project on another machine shows that machine's tools.
#[gpui_kit::test]
fn language_servers_of_a_remote_project_are_the_other_macs(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("lsp-set", "/usr/bin/false");
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    st["projects"][0]["root"] = json!(crate::core::remote::join(&home.id, &home.dir.to_string_lossy()));
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-lsp");
    wait_for(cx, h, "the other Mac's servers", |_| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("tool-state-phpantom")));
    // (0.8.4) every helper Tern knows, as that Mac has them, each with its state and what can be done
    for g in ["rust-analyzer", "vtsls", "gopls", "jdtls", "clangd", "laravel-lsp", "debugpy", "oracle"] { assert!(drawn(&format!("tool-state-{g}")), "{g}"); }
    assert!(drawn("tool-more-phpantom") && drawn("tools-where"), "and which machine it is");
    let _ = std::fs::remove_dir_all(&home.dir);
}

// ---------------------------------------------------------------- Databases

pub(crate) fn db_state(dbs: serde_json::Value) -> serde_json::Value { let mut st = state(json!([]), json!({})); st["projects"][0]["dbs"] = dbs; st }
pub(crate) fn db_conn(id: &str, env: &str) -> serde_json::Value { json!({"id": id, "name": format!("shop {env}"), "engine": "mariadb", "host": "127.0.0.1", "port": 1, "user": "root", "database": "shop", "env": env}) }

#[gpui_kit::test]
fn a_database_connection_is_added_by_hand(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([])));
    click(cx, h, "rail-db");
    assert!(cx.read(|cx| ws.read(cx).center == crate::ui::shell::Center::Database), "the rail button opens Databases");
    click(cx, h, "db-add"); click(cx, h, "dbtype-mariadb");
    assert_eq!(cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.kind.clone())), Some("dbconn".to_string()));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let d = w.db.dlg.as_ref().unwrap(); let (n, p) = (d.name.clone(), d.pass.clone()); n.update(cx, |s, cx| s.set_value("Shop prod", window, cx)); p.update(cx, |s, cx| s.set_value("secret-pw", window, cx)); })).unwrap();
    click(cx, h, "dbenv-prod");
    click(cx, h, "dba-read");
    click(cx, h, "dbdlg-save");
    let c = cx.read(|cx| ws.read(cx).db_conns());
    assert_eq!(c.len(), 1, "kept for the project's folder");
    let sp = cx.read(|cx| ws.read(cx).db.store_path.clone());
    assert_eq!(crate::core::db::store::load_at(&sp).folder(&cx.read(|cx| ws.read(cx).project().unwrap().root.clone())).dbs.len(), 1, "in this Mac's connection store (shared by every window)");
    assert_eq!((c[0].name.as_str(), c[0].env, c[0].auto_commit(), c[0].allow.read), ("Shop prod", crate::core::db::config::Env::Prod, false, true), "prod: manual commit; Claude may read");
    assert!(cx.read(|cx| ws.read(cx).overlay.is_none()), "the popup closes");
    // the password went to the Keychain (in memory in tests), never into Tern's files
    for _ in 0..50 { if crate::core::db::keychain::get(&c[0].id).is_some() { break } std::thread::sleep(std::time::Duration::from_millis(20)); cx.run_until_parked(); }
    assert_eq!(crate::core::db::keychain::get(&c[0].id).as_deref(), Some("secret-pw"));
    assert!(!serde_json::to_string(&cx.read(|cx| ws.read(cx).saved.clone())).unwrap().contains("secret-pw"), "no password in the saved state");
    // the Claude panel shows the database Claude can use
    frame(cx, h);
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("chat-db")), "database chip in the Claude header");
    crate::core::db::keychain::remove(&c[0].id);
}

#[gpui_kit::test]
fn risky_statements_are_asked_about_first(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([db_conn("dbl", "local"), db_conn("dbp", "prod")])));
    let run = |cx: &mut TestAppContext, conn: &'static str, sql: &'static str| -> Option<String> {
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.db.confirm = None; let t = w.db_open_console(conn, "shop", Some(sql.into()), window, cx); w.db_run(&t, cx); })).unwrap();
        frame(cx, h);
        cx.read(|cx| ws.read(cx).db.confirm.as_ref().map(|c| c.title.clone()))
    };
    assert_eq!(run(cx, "dbl", "DELETE FROM orders").as_deref(), Some("DELETE without WHERE"));
    click(cx, h, "dbq-cancel");
    assert!(cx.read(|cx| ws.read(cx).db.confirm.is_none()), "Cancel runs nothing");
    assert_eq!(run(cx, "dbl", "SELECT 1"), None, "a read is not asked about");
    assert_eq!(run(cx, "dbl", "UPDATE orders SET qty = 2 WHERE id = 4"), None, "local, with WHERE: runs");
    assert_eq!(run(cx, "dbp", "UPDATE orders SET qty = 2 WHERE id = 4").as_deref(), Some("A production database"));
    assert!(run(cx, "dbp", "ALTER TABLE orders ADD x INT").unwrap().contains("saved at once"), "a schema change commits at once: said first");
    // quitting with changes not committed is asked about
    cx.update_window(h, |_, _, cx| ws.update(cx, |w, cx| { w.db.confirm = None; let k = w.db_shown().map(|t| w.db_tab_key(&t)).unwrap(); assert!(k.starts_with("dbp#"), "a console has its own session: {k}"); w.db.tx.insert(k, (true, 2)); w.quit_or_ask(cx); cx.notify(); })).unwrap();
    frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).db.confirm.as_ref().map(|c| (c.title.clone(), c.act.clone()))), Some(("2 changes not committed".to_string(), crate::ui::db::Act::Quit)));
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("db-commit")), "the Commit / Roll back bar shows");
}

#[gpui_kit::test]
fn queries_are_saved_with_the_project(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([db_conn("dbl", "local")])));
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    let _ = std::fs::remove_dir_all(format!("{root}/.tern/queries"));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.db_open_console("dbl", "shop", Some("SELECT * FROM orders WHERE status = 'paid'".into()), window, cx); })).unwrap();
    click(cx, h, "db-save");
    input(cx, h, "paid orders"); press(cx, h, "enter");
    assert_eq!(std::fs::read_to_string(format!("{root}/.tern/queries/paid-orders.sql")).unwrap(), "SELECT * FROM orders WHERE status = 'paid'");
    click(cx, h, "dbsq-0");
    let (n, title) = cx.read(|cx| { let w = ws.read(cx); (w.db.tabs.len(), w.db.tabs.last().unwrap().title.clone()) });
    assert_eq!((n, title.as_str()), (2, "paid-orders"), "a saved query opens in a console");
    let _ = std::fs::remove_dir_all(format!("{root}/.tern"));
}

#[gpui_kit::test]
fn n0s_servers_can_be_turned_off(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-remote");
    assert!(cx.read(|cx| ws.read(cx).saved.settings.remote_servers), "on by default");
    // (0.7.5) below the Claude account part: scrolled to first
    let win = cx.update_window(h, |_, window, _| window.viewport_size()).unwrap();
    for _ in 0..60 { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); let Some(b) = probe_at("rm-n0-off") else { break }; if b.origin.y > px(160.) && b.origin.y + b.size.height < win.height * 0.7 { break } wheel(cx, h, point(b.origin.x, win.height / 2.), -80.); }
    click(cx, h, "rm-n0-off");
    assert!(!cx.read(|cx| ws.read(cx).saved.settings.remote_servers), "off: same network only");
    click(cx, h, "rm-n0-on");
    assert!(cx.read(|cx| ws.read(cx).saved.settings.remote_servers));
}

#[gpui_kit::test]
fn claudes_database_changes_run_without_asking_when_set_to_auto(cx: &mut TestAppContext) {
    let mut auto = db_conn("dba", "local"); auto["allow"] = json!({"schema": true, "read": true, "write": true, "ddl": true, "writeAuto": true, "ddlAuto": false});
    let mut st = db_state(json!([auto]));
    st["projects"][0]["sessions"][0]["msgs"] = json!([{"kind":"user","text":"go"}]);
    let (h, ws) = open(cx, st);
    let perm = |rid: &str, sql: &str| crate::core::claude::Ev::Perm { request_id: rid.into(), tool: "mcp__tern-db__db_execute".into(), input: json!({"connection": "dba", "sql": sql}), tool_use_id: None, suggestions: vec![] };
    let send = |cx: &mut TestAppContext, e: crate::core::claude::Ev| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.apply_ev("s", e, window, cx); cx.notify(); })).unwrap(); frame(cx, h); };
    // a data change: Auto, answered by Tern
    send(cx, perm("r1", "UPDATE orders SET qty = 2 WHERE id = 4"));
    let r = sent(cx, &ws).into_iter().find(|v| v["type"] == "control_response" && v["response"]["request_id"] == "r1").expect("answered by itself");
    assert_eq!(r["response"]["response"]["behavior"], "allow");
    // a schema change: Ask, the card waits for you
    send(cx, perm("r2", "ALTER TABLE orders ADD x INT"));
    assert!(!sent(cx, &ws).iter().any(|v| v["response"]["request_id"] == "r2"), "asked, not answered");
    assert!(cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.iter().any(|m| matches!(m, crate::core::claude::Msg::Perm { id, state: crate::core::claude::PermState::Pending, .. } if id == "r2"))));
}

#[gpui_kit::test]
fn a_sql_console_is_one_click_away(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([db_conn("dbl", "local")])));
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); }));
    click(cx, h, "rail-db");
    click(cx, h, "db-empty-sql");
    assert_eq!(cx.read(|cx| ws.read(cx).db.tabs.len()), 1, "the empty view's button (Claude hidden: the middle shows it)");
    click(cx, h, "db-new-sql");
    click(cx, h, "db-tab-new");
    let t = cx.read(|cx| ws.read(cx).db.tabs.iter().map(|t| (t.conn.clone(), matches!(t.kind, crate::ui::db::TabKind::Console { .. }))).collect::<Vec<_>>());
    assert_eq!(t, vec![("dbl".to_string(), true); 3], "header SQL and + in the tabs bar open consoles");
}

/// (0.18.2) In a console ⌘⏎ runs the statement and ⌘S saves the query in every key set, also where the code editor has these keys for
/// something else (Start New Line, Save).
#[gpui_kit::test]
fn the_consoles_keys_are_its_own_in_every_key_set(cx: &mut TestAppContext) {
    for (preset, _, _) in crate::core::keymap::PRESETS {
        let mut st = db_state(json!([db_conn("dbl", "local")])); st["settings"]["keymapPreset"] = json!(preset); let (h, ws) = open(cx, st); click(cx, h, "rail-db"); click(cx, h, "db-new-sql"); let tab = cx.read(|cx| ws.read(cx).db_shown().unwrap());
        cx.update_window(h, |_, window, cx| { let e = ws.read(cx).db.tabs.iter().find(|t| t.id == tab).and_then(|t| t.editor.clone()).unwrap(); e.update(cx, |s, cx| { s.set_value("select 1;", window, cx); s.focus(window, cx); }); }).unwrap(); frame(cx, h);
        press(cx, h, "cmd-enter"); assert!(cx.read(|cx| ws.read(cx).db.tabs.iter().any(|t| t.id == tab && (t.loading || t.msg.is_some()))), "{preset}: ⌘⏎ runs it"); assert_eq!(cx.read(|cx| ws.read(cx).db.tabs.iter().find(|t| t.id == tab).and_then(|t| t.editor.clone()).unwrap().read(cx).value().to_string()), "select 1;", "{preset}");
        press(cx, h, "cmd-s"); assert!(cx.read(|cx| ws.read(cx).db.saving.is_some()), "{preset}: ⌘S names the query");
    }
}

#[gpui_kit::test]
fn databases_without_a_tab_give_claude_the_middle(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([db_conn("dbl", "local")])));
    click(cx, h, "rail-db");
    clear_probes(); frame(cx, h);
    assert!(drawn("db-add") && drawn("new-session") && !drawn("db-tab-new"), "connections on the left, Claude in the middle, no empty tabs area");
    click(cx, h, "db-new-sql");
    clear_probes(); frame(cx, h);
    assert!(drawn("db-tab-new") && drawn("rail-dbtabs"), "a tab: the middle shows it, and the rail can hide it");
    click(cx, h, "rail-dbtabs");
    clear_probes(); frame(cx, h);
    assert!(!drawn("db-tab-new") && drawn("db-add"), "hidden: Claude has the middle again, the connections stay");
    // the folder button goes back to the files at once
    click(cx, h, "rail-project");
    assert!(cx.read(|cx| { let w = ws.read(cx); w.center == crate::ui::shell::Center::Editor && w.saved.show_tree }));
}

#[gpui_kit::test]
fn a_console_chooses_where_it_runs_and_how_it_commits(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([db_conn("dba", "local"), db_conn("dbb", "staging")])));
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); }));
    click(cx, h, "rail-db");
    click(cx, h, "db-new-sql");
    let tab = cx.read(|cx| ws.read(cx).db_shown().unwrap());
    assert_eq!(cx.read(|cx| ws.read(cx).db_tab_key(&tab)), format!("dba#{tab}"), "its own session");
    click(cx, h, "db-pick-conn"); click(cx, h, "dbpick-c-1");
    let (conn, manual) = cx.read(|cx| { let w = ws.read(cx); (w.db.tabs[0].conn.clone(), !w.db_tab_cfg(&tab).unwrap().auto_commit()) });
    assert_eq!((conn.as_str(), manual), ("dbb", true), "on staging: manual commit by default");
    click(cx, h, "db-auto");
    assert!(cx.read(|cx| ws.read(cx).db_tab_cfg(&tab).unwrap().auto_commit()), "this console: auto commit");
    // with changes waiting, it can't move before Commit / Roll back
    cx.update(|cx| ws.update(cx, |w, cx| { let k = w.db_tab_key(&tab); w.db.tx.insert(k, (true, 1)); cx.notify(); }));
    click(cx, h, "db-manual");
    assert!(cx.read(|cx| ws.read(cx).db_tab_cfg(&tab).unwrap().auto_commit()), "refused: commit or roll back first");
}

/// (0.14.0) SQL autocompletion in the console: tables after FROM, an alias's columns
/// after "u.", Tab and Enter accept, ⌃Space with one proposal puts it in; columns are read once per table.
#[gpui_kit::test]
fn the_sql_console_completes_tables_and_columns(cx: &mut TestAppContext) {
    use crate::core::db::complete::TableCols;
    use crate::core::db::driver::{Column, TableInfo};
    let (h, ws) = open(cx, db_state(json!([db_conn("dbl", "local")])));
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); }));
    click(cx, h, "rail-db");
    // what the tree already knows (no server in tests)
    cx.update(|cx| ws.update(cx, |w, _| {
        w.db.databases.insert("dbl".into(), Ok(vec!["shop".into()]));
        w.db.tables.insert("dbl\u{1}shop".into(), vec![TableInfo { name: "users".into(), kind: "table".into(), ..Default::default() }, TableInfo { name: "orders".into(), kind: "table".into(), ..Default::default() }]);
        w.db.ac_cols.insert("dbl\u{1}shop\u{1}users".into(), TableCols { columns: vec![Column { name: "id".into(), ty: "int".into(), ..Default::default() }, Column { name: "email".into(), ty: "varchar(200)".into(), ..Default::default() }], fks: vec![] });
        w.db.ac_routines.insert("dbl\u{1}shop".into(), vec![]);
    }));
    click(cx, h, "db-new-sql");
    let tab = cx.read(|cx| ws.read(cx).db_shown().unwrap());
    let ed = cx.read(|cx| ws.read(cx).db.tabs.iter().find(|t| t.id == tab).unwrap().editor.clone().unwrap());
    cx.update_window(h, |_, window, cx| ed.update(cx, |s, cx| s.focus(window, cx))).unwrap();
    let text = |cx: &mut TestAppContext| cx.read(|cx| ed.read(cx).value().to_string());
    let settle = |cx: &mut TestAppContext| for _ in 0..6 { cx.executor().advance_clock(std::time::Duration::from_millis(60)); cx.run_until_parked(); frame(cx, h); };
    let menu = |cx: &mut TestAppContext| cx.read(|cx| { let l = ws.read(cx).sug.list.as_ref(); (l.is_some_and(|l| l.shown()), l.map(|l| l.told()).unwrap_or_default()) });
    input(cx, h, "select * from "); input(cx, h, "u"); settle(cx);
    let (open, items) = menu(cx);
    assert!(open, "opens by itself as you type");
    assert_eq!(items.first(), Some(&("users".to_string(), "table".to_string())), "a table after FROM, labelled: {items:?}");
    press(cx, h, "tab"); settle(cx);
    assert_eq!(text(cx), "select * from users", "Tab accepts");
    input(cx, h, " u where "); input(cx, h, "u"); input(cx, h, "."); settle(cx);
    let (open, items) = menu(cx);
    assert!(open, "after the alias's dot");
    assert_eq!(items, vec![("id".to_string(), "column · int".to_string()), ("email".to_string(), "column · varchar(200)".to_string())], "its columns with their types");
    input(cx, h, "e"); settle(cx);
    assert_eq!(menu(cx).1.len(), 1, "narrowed as you type");
    press(cx, h, "enter"); settle(cx);
    assert_eq!(text(cx), "select * from users u where u.email", "Enter accepts, nothing else typed");
    // ⌃Space (Basic Completion) with a single proposal puts it in at once
    cx.update_window(h, |_, window, cx| ed.update(cx, |s, cx| { s.set_value("select * from users u where u.i", window, cx); s.set_selected_range(31..31, cx); })).unwrap();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("CodeCompletion", window, cx))).unwrap(); settle(cx);
    assert_eq!(text(cx), "select * from users u where u.id", "a single proposal goes in");
    // columns of a table not read yet: asked once, not at every key
    let n0 = cx.read(|cx| ws.read(cx).db.ac_asked.len());
    cx.update(|cx| ws.update(cx, |w, cx| { w.db_complete(&tab, "select o. from orders o", 9, cx); }));
    let at = cx.read(|cx| ws.read(cx).db.ac_asked.get("accols\u{1}dbl\u{1}shop\u{1}orders").copied()).expect("asked");
    cx.update(|cx| ws.update(cx, |w, cx| { w.db_complete(&tab, "select o. from orders o", 9, cx); }));
    assert_eq!(cx.read(|cx| ws.read(cx).db.ac_asked.get("accols\u{1}dbl\u{1}shop\u{1}orders").copied()), Some(at), "not asked again");
    assert_eq!(cx.read(|cx| ws.read(cx).db.ac_asked.len()), n0 + 1);
    // ↻ forgets the names
    cx.update(|cx| ws.update(cx, |w, _| w.db_forget_names("dbl")));
    assert!(cx.read(|cx| ws.read(cx).db.ac_cols.is_empty() && ws.read(cx).db.ac_asked.is_empty()));
}

/// (0.14.0) A SQLite file opened from the tree, end to end with a real file: its table, the chart of a time column, the
/// time range asked of the database, and the console's completion from its names.
#[gpui_kit::test]
fn a_sqlite_file_opens_with_its_chart_and_time_range(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("tern-sqlite-ui-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("metrics.db");
    let _ = std::fs::remove_file(&file);
    { let c = rusqlite::Connection::open(&file).unwrap();
      c.execute_batch("CREATE TABLE metrics (id INTEGER PRIMARY KEY, ts DATETIME NOT NULL, cpu REAL, host TEXT);
        INSERT INTO metrics (ts, cpu, host) VALUES (datetime('now','-30 minutes'), 0.5, 'a'), (datetime('now','-20 minutes'), 0.7, 'a'), (datetime('now','-10 minutes'), 0.6, 'b'),
        (datetime('now','-3 days'), 0.2, 'a'), (datetime('now','-40 days'), 0.1, 'b');").unwrap(); }
    let (h, ws) = open(cx, db_state(json!([])));
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); }));
    let path = file.to_string_lossy().to_string();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.db_open_file(&path, window, cx))).unwrap();
    let conn = cx.read(|cx| ws.read(cx).db_conns().into_iter().find(|c| c.file == path).expect("a connection to the file").id);
    // the same file again: the same connection
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.db_open_file(&path, window, cx))).unwrap();
    assert_eq!(cx.read(|cx| ws.read(cx).db_conns().iter().filter(|c| c.file == path).count()), 1);
    wait_for(cx, h, "its tables", |cx| cx.read(|cx| ws.read(cx).db.tables.get(&format!("{conn}\u{1}main")).is_some_and(|t| t.iter().any(|x| x.name == "metrics"))));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.db_open_table(&conn, "main", "metrics", None, window, cx))).unwrap();
    let tab = cx.read(|cx| ws.read(cx).db_shown().unwrap());
    let n_rows = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).db.tabs.iter().find(|t| t.id == tab).and_then(|t| t.rows.as_ref()).and_then(|r| r.as_ref().ok()).map(|r| r.rows.len()));
    wait_for(cx, h, "its rows and structure", |cx| n_rows(cx) == Some(5) && cx.read(|cx| ws.read(cx).db.tabs.iter().find(|t| t.id == tab).is_some_and(|t| t.describe.is_some())));
    clear_probes(); frame(cx, h);
    assert!(drawn("db-chart") && drawn("db-range-0"), "a time column: the chart and the time range");
    click(cx, h, "db-range-1");
    wait_for(cx, h, "the last 24 h, asked of the database", |cx| n_rows(cx) == Some(3));
    click(cx, h, "db-range-2");
    wait_for(cx, h, "the last 7 days", |cx| n_rows(cx) == Some(4));
    click(cx, h, "db-range-3");
    wait_for(cx, h, "all", |cx| n_rows(cx) == Some(5));
    // a console completes from the file's names
    let ctab = cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.db_open_console(&conn, "main", None, window, cx))).unwrap();
    let mut items = vec![];
    for _ in 0..100 { items = cx.update(|cx| ws.update(cx, |w, cx| w.db_complete(&ctab, "select * from me", 16, cx))).map(|x| x.1.into_iter().map(|i| i.label).collect::<Vec<_>>()).unwrap_or_default(); if !items.is_empty() { break } frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(20)); }
    assert_eq!(items.first().map(String::as_str), Some("metrics"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// (0.14.0) A vector database (Qdrant over its HTTP API, a fake server here): its collection's records with metadata,
/// Find similar with scores, Show all, and a record deleted only after the question.
#[gpui_kit::test]
fn a_vector_collection_finds_similar_records_and_deletes_after_asking(cx: &mut TestAppContext) {
    use crate::core::db::web::fake::Fake;
    let f = crate::core::remote::rt().block_on(Fake::start());
    f.on("GET", "/collections", 200, r#"{"result":{"collections":[{"name":"docs"}]},"status":"ok"}"#);
    f.on("GET", "/collections/docs", 200, r#"{"result":{"status":"green","points_count":2,"config":{"params":{"vectors":{"size":4,"distance":"Cosine"}}},"payload_schema":{}},"status":"ok"}"#);
    f.on("POST", "/collections/docs/points/scroll", 200, r#"{"result":{"points":[{"id":1,"payload":{"city":"London"},"vector":[0.1,0.2,0.3,0.4]},{"id":2,"payload":{"city":"Paris"},"vector":[0.5,0.6,0.7,0.8]}],"next_page_offset":null},"status":"ok"}"#);
    f.on("POST", "/collections/docs/points/count", 200, r#"{"result":{"count":2},"status":"ok"}"#);
    f.on("POST", "/collections/docs/points", 200, r#"{"result":[{"id":2,"payload":{"city":"Paris"},"vector":[0.5,0.6,0.7,0.8]}],"status":"ok"}"#);
    f.on("POST", "/collections/docs/points/query", 200, r#"{"result":{"points":[{"id":1,"score":0.93,"payload":{"city":"London"},"vector":[0.1,0.2,0.3,0.4]}]},"status":"ok"}"#);
    f.on("POST", "/collections/docs/points/delete", 200, r#"{"result":{"operation_id":1,"status":"completed"},"status":"ok"}"#);
    let conn = json!({"id": "dbq", "name": "vectors", "engine": "qdrant", "flavor": "qdrant", "host": f.addr, "port": 0, "user": "", "database": "", "env": "local"});
    let (h, ws) = open(cx, db_state(json!([conn])));
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); }));
    click(cx, h, "rail-db");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.db_open_table("dbq", "default", "docs", None, window, cx))).unwrap();
    let tab = cx.read(|cx| ws.read(cx).db_shown().unwrap());
    let rows = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).db.tabs.iter().find(|t| t.id == tab).and_then(|t| t.rows.clone()).and_then(|r| r.ok()));
    wait_for(cx, h, "its records", |cx| rows(cx).is_some_and(|r| r.rows.len() == 2));
    let r = rows(cx).unwrap();
    assert_eq!((r.cols[0].name.as_str(), r.key_col), ("id", Some(0)));
    assert!(r.cols.iter().any(|c| c.name == "city"), "metadata as columns: {:?}", r.cols);
    clear_probes(); frame(cx, h);
    assert!(drawn("db-search") && drawn("db-view-json") && drawn("db-rec-add"), "Find similar, Table / JSON, + Add");
    // a record's id: the database's own search by that record's vector
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let s = w.db.tabs.iter().find(|t| t.id == tab).unwrap().search.clone().unwrap(); s.update(cx, |x, cx| x.set_value("2", window, cx)); })).unwrap();
    click(cx, h, "db-search");
    wait_for(cx, h, "similar records with scores", |cx| rows(cx).is_some_and(|r| r.cols.first().is_some_and(|c| c.name == "score")));
    assert!(f.last("POST", "/collections/docs/points/query").is_some(), "asked the database");
    clear_probes(); frame(cx, h);
    assert!(drawn("db-search-clear"), "Show all goes back");
    click(cx, h, "db-search-clear");
    wait_for(cx, h, "all again", |cx| rows(cx).is_some_and(|r| r.rows.len() == 2 && r.cols[0].name == "id"));
    // Delete record: asked first, then the database is told
    cx.update(|cx| ws.update(cx, |w, cx| { w.db.menu = Some((tab.clone(), 0, 0, gpui_kit::point(px(200.), px(200.)))); cx.notify(); }));
    click(cx, h, "dbm-delete");
    assert!(f.last("POST", "/collections/docs/points/delete").is_none(), "nothing deleted before the answer");
    click(cx, h, "dbq-run");
    wait_for(cx, h, "deleted", |_| f.last("POST", "/collections/docs/points/delete").is_some());
    assert_eq!(f.last("POST", "/collections/docs/points/delete").unwrap().json()["points"], json!([1]));
    crate::core::db::keychain::remove("dbq");
}

#[gpui_kit::test]
fn consoles_come_back_and_rows_copy_as_csv(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("dbl", "local")]));
    st["projects"][0]["dbConsoles"] = json!([{"conn": "dbl", "db": "shop", "title": "paid", "sql": "SELECT * FROM orders WHERE status = 'paid'", "auto": false}]);
    let (h, ws) = open(cx, st);
    click(cx, h, "rail-db");
    let (title, sql, auto) = cx.read(|cx| { let w = ws.read(cx); let t = &w.db.tabs[0]; (t.title.clone(), t.editor.as_ref().unwrap().read(cx).value().to_string(), t.auto) });
    assert_eq!((title.as_str(), sql.as_str(), auto), ("paid", "SELECT * FROM orders WHERE status = 'paid'", Some(false)), "the console from last time");
    // what is typed is kept
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let ed = w.db.tabs[0].editor.clone().unwrap(); ed.update(cx, |s, cx| s.set_value("SELECT 1", window, cx)); })).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.db_sync_saved(cx); }));
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    let sp = cx.read(|cx| ws.read(cx).db.store_path.clone());
    assert_eq!(crate::core::db::store::load_at(&sp).folder(&root).consoles[0].sql, "SELECT 1", "kept in the store");
    // copy as CSV (quotes where needed)
    cx.update(|cx| ws.update(cx, |w, cx| { let id = w.db.tabs[0].id.clone(); w.db.tabs[0].rows = Some(Ok(serde_json::from_value(json!({"cols": [{"name": "id", "ty": "long"}, {"name": "note", "ty": "string"}], "rows": [["1", "a, b"], ["2", null]], "affected": 0, "more": false, "ms": 1, "last_id": 0})).unwrap())); w.db_copy(&id, "csv", 0, 0, cx); }));
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default(), "id,note\n1,\"a, b\"\n2,\n");
}

#[gpui_kit::test]
fn the_red_x_asks_before_quitting(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([db_conn("dbl", "local")])));
    cx.update(|cx| ws.update(cx, |w, cx| { w.db.tx.insert("dbl".into(), (true, 3)); w.ask_quit(cx); }));
    clear_probes(); frame(cx, h);
    assert!(drawn("quit-yes") && drawn("quit-cancel"), "Quit Tern? is asked");
    click(cx, h, "quit-cancel");
    assert!(!cx.read(|cx| ws.read(cx).quit_ask), "Cancel keeps Tern open");
}

#[gpui_kit::test]
fn a_folders_connections_come_back_when_it_is_opened_again(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("dbl", "local")]));
    st["projects"][0]["dbConsoles"] = json!([{"conn": "dbl", "db": "shop", "title": "mine", "sql": "SELECT 1"}]);
    let (_h, ws) = open(cx, st);
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    cx.update(|cx| ws.update(cx, |w, _| w.close_project_pub("p")));
    assert!(cx.read(|cx| ws.read(cx).saved.projects.is_empty()), "closed");
    cx.update(|cx| ws.update(cx, |w, _| crate::ui::shell::add_project(&mut w.saved, &root)));
    let n = cx.read(|cx| ws.read(cx).db_conns().len());
    assert_eq!(n, 1, "the folder's connection is back (kept with the folder, not the project tab)");
    let sp = cx.read(|cx| ws.read(cx).db.store_path.clone());
    assert_eq!(crate::core::db::store::load_at(&sp).folder(&root).consoles.len(), 1, "and its console");
}

/// (0.14.0) The type picker: searchable, grouped, the often used on top; after a type,
/// only its fields (a server, a file, an address and its key); a vector database's embedding key in the Keychain.
#[gpui_kit::test]
fn the_type_picker_shows_only_each_types_fields(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([])));
    click(cx, h, "rail-db");
    click(cx, h, "db-add");
    clear_probes(); frame(cx, h);
    for id in ["dbtype-postgres", "dbtype-mysql", "dbtype-sqlite", "dbtype-mssql", "dbtype-redis", "dbtype-mongodb", "dbtype-influxdb", "dbtype-qdrant", "dbtype-pinecone", "dbtype-tidb", "dbtype-duckdb"] { assert!(drawn(id), "{id} in the picker"); }
    // search, then Enter picks the first match
    input(cx, h, "red"); frame(cx, h);
    clear_probes(); frame(cx, h);
    assert!(drawn("dbtype-redis") && !drawn("dbtype-postgres"), "the search narrows the list");
    press(cx, h, "enter");
    clear_probes(); frame(cx, h);
    let d = |cx: &mut TestAppContext| cx.read(|cx| { let d = ws.read(cx).db.dlg.as_ref().unwrap(); (d.engine, d.port.read(cx).value().to_string(), d.picking) });
    assert_eq!(d(cx), (crate::core::db::config::Engine::Redis, "6379".into(), false));
    assert!(drawn("dbconnect") && !drawn("dbdlg-file"), "a server: host, port, and how it connects");
    // a wire-compatible database: its own name and port, through the driver Tern has
    click(cx, h, "dbdlg-type"); click(cx, h, "dbtype-tidb");
    assert_eq!(d(cx), (crate::core::db::config::Engine::Mysql, "4000".into(), false));
    // a file: no host, no Connect
    click(cx, h, "dbdlg-type"); click(cx, h, "dbtype-sqlite");
    clear_probes(); frame(cx, h);
    assert!(drawn("dbdlg-file") && !drawn("dbconnect"), "a file opens where it is");
    // (0.15.0) DuckDB: a type like the others, a file too (its engine comes the first time it is used)
    click(cx, h, "dbdlg-type"); click(cx, h, "dbtype-duckdb");
    clear_probes(); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).db.dlg.as_ref().map(|d| (d.engine, d.picking))), Some((crate::core::db::config::Engine::Duckdb, false)));
    assert!(drawn("dbdlg-file") && !drawn("dbconnect"), "DuckDB: a file, no host");
    click(cx, h, "dbdlg-type"); click(cx, h, "dbtype-sqlite");
    clear_probes(); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let f = w.db.dlg.as_ref().unwrap().file.clone(); f.update(cx, |s, cx| s.set_value("/tmp/tern-app.db", window, cx)); })).unwrap();
    click(cx, h, "dbdlg-save");
    let c = cx.read(|cx| ws.read(cx).db_conns()[0].clone());
    assert_eq!((c.engine, c.file.as_str(), c.name.as_str()), (crate::core::db::config::Engine::Sqlite, "/tmp/tern-app.db", "tern-app.db"));
    assert!(c.subtitle().starts_with("SQLite · tern-app.db"), "{}", c.subtitle());
    // a vector database: an address, an API key and the embedding (its key in the Keychain only)
    // (picked by its name: the list is longer than the dialog)
    click(cx, h, "db-add"); input(cx, h, "qdrant"); frame(cx, h); press(cx, h, "enter");
    clear_probes(); frame(cx, h);
    assert!(!drawn("dbdlg-file"));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let d = w.db.dlg.as_ref().unwrap(); let (a, k, u, m, ek) = (d.host.clone(), d.pass.clone(), d.embed_url.clone(), d.embed_model.clone(), d.embed_key.clone());
        a.update(cx, |s, cx| s.set_value("https://xyz.cloud.qdrant.io", window, cx)); k.update(cx, |s, cx| s.set_value("qd-secret", window, cx)); u.update(cx, |s, cx| s.set_value("https://api.openai.com/v1", window, cx));
        m.update(cx, |s, cx| s.set_value("text-embedding-3-small", window, cx)); ek.update(cx, |s, cx| s.set_value("emb-secret", window, cx)); })).unwrap();
    click(cx, h, "dbdlg-save");
    let q = cx.read(|cx| ws.read(cx).db_conns().into_iter().find(|c| c.engine == crate::core::db::config::Engine::Qdrant).unwrap());
    assert_eq!(q.embed.as_ref().map(|e| e.model.as_str()), Some("text-embedding-3-small"));
    for _ in 0..50 { if crate::core::db::keychain::get(&format!("{}#embed", q.id)).is_some() { break } std::thread::sleep(std::time::Duration::from_millis(20)); cx.run_until_parked(); }
    assert_eq!(crate::core::db::keychain::get(&format!("{}#embed", q.id)).as_deref(), Some("emb-secret"));
    assert_eq!(crate::core::db::keychain::get(&q.id).as_deref(), Some("qd-secret"));
    let sp = cx.read(|cx| ws.read(cx).db.store_path.clone());
    let kept = std::fs::read_to_string(&sp).unwrap_or_default() + &serde_json::to_string(&cx.read(|cx| ws.read(cx).saved.clone())).unwrap();
    assert!(!kept.contains("emb-secret") && !kept.contains("qd-secret"), "keys never in Tern's files");
    crate::core::db::keychain::remove(&q.id); crate::core::db::keychain::remove(&format!("{}#embed", q.id));
}

/// (0.18.1) An edited connection opens again when it is saved: changes that wait for Commit on it are asked about first
/// (they were rolled back without a word). Commit and Roll back both save it after; Cancel and Esc leave everything.
#[gpui_kit::test]
fn a_connection_with_changes_waiting_asks_before_it_is_saved(cx: &mut TestAppContext) {
    use crate::core::db::{ops::{exec, DbOp}, service}; use crate::core::remote::rt;
    let dir = std::env::temp_dir().join(format!("tern-db-ask-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap(); let f = dir.join("a.db");
    let mut st = db_state(json!([{"id": "ask-db", "name": "Own", "engine": "sqlite", "flavor": "sqlite", "host": "", "file": f.to_string_lossy(), "env": "local"}])); let root = own_folder(&mut st, "db-ask");
    let (h, ws) = open(cx, st); frame(cx, h); cx.update(|cx| ws.update(cx, |w, cx| w.open_db(cx))); frame(cx, h);
    let cfg = |auto: bool| { let mut c = cx.read(|cx| ws.read(cx).db_conns()[0].clone()); c.auto_commit = Some(auto); c };
    let (auto, by_hand) = (cfg(true), cfg(false)); let run = |c: &crate::core::db::config::DbConn, sql: &str| rt().block_on(exec(c.clone(), DbOp::Run { sql: sql.into(), limit: 10 })).unwrap();
    run(&auto, "create table t(who text)"); run(&auto, "insert into t values ('old')"); let who = || run(&auto, "select who from t")["rows"]["rows"][0][0].as_str().unwrap().to_string();
    let name = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).db_conns()[0].name.clone());
    let change = |cx: &mut TestAppContext, to: &str, called: &str| { run(&by_hand, &format!("update t set who = '{to}'")); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.db.tx.insert("ask-db".into(), (true, 1)); w.db_open_dialog(Some("ask-db".into()), window, cx); let n = w.db.dlg.as_ref().unwrap().name.clone(); n.update(cx, |s, cx| s.set_value(called, window, cx)); })).unwrap(); frame(cx, h); click(cx, h, "dbdlg-save"); clear_probes(); frame(cx, h); assert!(drawn("dbq-commit") && drawn("dbq-run") && drawn("dbq-cancel"), "asked"); };
    change(cx, "kept", "Renamed"); assert_eq!(name(cx), "Own");
    // Esc and Cancel take the question away, nothing else
    press(cx, h, "escape"); clear_probes(); frame(cx, h); assert!(!drawn("dbq-commit") && drawn("dbdlg-save")); click(cx, h, "dbdlg-save"); click(cx, h, "dbq-cancel"); assert!(cx.read(|cx| ws.read(cx).db.dlg.is_some() && ws.read(cx).db.tx["ask-db"] == (true, 1))); assert_eq!(name(cx), "Own");
    click(cx, h, "dbdlg-save"); click(cx, h, "dbq-commit"); wait_for(cx, h, "committed, then saved", |cx| cx.read(|cx| { let w = ws.read(cx); w.db_conns()[0].name == "Renamed" && w.db.dlg.is_none() })); assert_eq!(who(), "kept");
    change(cx, "gone", "Again"); click(cx, h, "dbq-run"); wait_for(cx, h, "saved", |cx| cx.read(|cx| { let w = ws.read(cx); w.db_conns()[0].name == "Again" && w.db.dlg.is_none() && !w.db.tx.contains_key("ask-db") })); wait_for(cx, h, "let go", |_| service::get("ask-db").is_none()); assert_eq!(who(), "kept", "rolled back");
    rt().block_on(service::disconnect("ask-db")); let _ = std::fs::remove_dir_all(dir); let _ = std::fs::remove_dir_all(root);
}

/// (0.15.0) DuckDB's engine is set up on the machine that opens the connection the first time: its step shows on the
/// connection instead of its file while it downloads (any device sees it), and a failure is said in plain words where
/// a connection's errors are, the step gone. (The download itself and its check: core::db::duckget's tests.)
#[gpui_kit::test]
fn a_duckdb_connection_shows_its_engine_being_set_up(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([{"id": "dk", "name": "events", "engine": "duckdb", "flavor": "duckdb", "host": "", "file": "/tmp/tern-events.duckdb", "env": "local"}])));
    click(cx, h, "rail-db");
    let answer = |cx: &mut TestAppContext, r: Result<serde_json::Value, String>| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.db.busy.insert("dk".into()); w.db.expanded.insert("dk".into()); w.on_db("dbs\u{1}dk".into(), r, window, cx); })).unwrap(); clear_probes(); frame(cx, h); };
    answer(cx, Ok(json!({"setup": {"group": "duckdb", "label": "DuckDB", "state": "running", "step": "Downloading DuckDB… 12 of 26 MB"}})));
    assert!(drawn("dbc-setup-0"), "the step shows on the connection");
    assert!(cx.read(|cx| ws.read(cx).db.busy.contains("dk")), "still busy: it waits for the set-up, then connects");
    assert_eq!(cx.read(|cx| ws.read(cx).db.setup.get("dk").cloned()), Some("Downloading DuckDB… 12 of 26 MB".to_string()));
    answer(cx, Err("Could not download DuckDB: no answer in time".into()));
    let st = cx.read(|cx| { let w = ws.read(cx); (w.db.busy.contains("dk"), w.db.setup.contains_key("dk"), w.db.databases.get("dk").cloned()) });
    assert_eq!(st, (false, false, Some(Err("Could not download DuckDB: no answer in time".to_string()))), "the error where a connection's errors are");
    assert!(!drawn("dbc-setup-0"));
}

#[gpui_kit::test]
fn postgres_oracle_and_an_ssh_password_in_the_popup(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([])));
    click(cx, h, "rail-db");
    click(cx, h, "db-add"); click(cx, h, "dbtype-mariadb");
    let port = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).db.dlg.as_ref().unwrap().port.read(cx).value().to_string());
    assert_eq!(port(cx), "3306", "MariaDB first");
    click(cx, h, "dbdlg-type"); click(cx, h, "dbtype-postgres");
    assert_eq!(port(cx), "5432", "PostgreSQL's port follows");
    click(cx, h, "dbdlg-type"); click(cx, h, "dbtype-oracle");
    assert_eq!(port(cx), "1521");
    click(cx, h, "dbdlg-type"); click(cx, h, "dbtype-postgres");
    click(cx, h, "dbconnect"); click(cx, h, "dbconnect:ssh");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let d = w.db.dlg.as_ref().unwrap(); let (n, sh, sp) = (d.name.clone(), d.ssh_host.clone(), d.ssh_pass.clone()); n.update(cx, |s, cx| s.set_value("pg prod", window, cx)); sh.update(cx, |s, cx| s.set_value("bastion", window, cx)); sp.update(cx, |s, cx| s.set_value("ssh-secret", window, cx)); })).unwrap();
    click(cx, h, "dbdlg-save");
    let c = cx.read(|cx| ws.read(cx).db_conns()[0].clone());
    assert_eq!((c.engine, c.port(), c.ssh.as_ref().map(|s| s.host.clone())), (crate::core::db::config::Engine::Postgres, 5432, Some("bastion".to_string())));
    for _ in 0..50 { if crate::core::db::keychain::get(&format!("{}#ssh", c.id)).is_some() { break } std::thread::sleep(std::time::Duration::from_millis(20)); cx.run_until_parked(); }
    assert_eq!(crate::core::db::keychain::get(&format!("{}#ssh", c.id)).as_deref(), Some("ssh-secret"), "the SSH password in the Keychain");
    assert!(!serde_json::to_string(&cx.read(|cx| ws.read(cx).saved.clone())).unwrap().contains("ssh-secret"), "never in Tern's files");
    assert_eq!(c.default_db(), "public", "PostgreSQL opens the public schema");
    crate::core::db::keychain::remove(&format!("{}#ssh", c.id));
}

#[gpui_kit::test]
fn a_remote_projects_connection_is_kept_on_the_other_mac(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("dbstore", "/usr/bin/false");
    let host_store = home.dir.join("host-databases.json");
    let mut st = state(json!([]), json!({}));
    let folder = home.dir.to_string_lossy().to_string();
    st["projects"][0]["root"] = json!(crate::core::remote::join(&home.id, &folder));
    let (h, ws) = open(cx, st);
    // from here on, the in-process "other Mac" keeps its own store
    *crate::core::db::store::PATH_OVERRIDE.lock().unwrap() = Some(host_store.clone());
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); }));
    click(cx, h, "rail-db");
    click(cx, h, "db-add"); click(cx, h, "dbtype-mariadb");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let n = w.db.dlg.as_ref().unwrap().name.clone(); n.update(cx, |s, cx| s.set_value("on the other Mac", window, cx)); })).unwrap();
    click(cx, h, "dbdlg-save");
    // kept on the other Mac (it owns the folder), not here
    for _ in 0..200 { if !crate::core::db::store::load_at(&host_store).folder(&folder).dbs.is_empty() { break } std::thread::sleep(std::time::Duration::from_millis(25)); cx.run_until_parked(); }
    assert_eq!(crate::core::db::store::load_at(&host_store).folder(&folder).dbs.first().map(|c| c.name.clone()).as_deref(), Some("on the other Mac"), "in the other Mac's store: its own Tern sees it too");
    let here = cx.read(|cx| ws.read(cx).db.store_path.clone());
    assert!(crate::core::db::store::load_at(&here).folders.is_empty(), "nothing kept on this Mac");
    wait_for(cx, h, "the other Mac's answer", |cx| cx.read(|cx| ws.read(cx).db_conns().len() == 1));
    *crate::core::db::store::PATH_OVERRIDE.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(&home.dir);
}

#[gpui_kit::test]
fn a_connection_saved_in_another_window_shows_here(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([])));
    let (sp, root) = cx.read(|cx| { let w = ws.read(cx); (w.db.store_path.clone(), w.project().unwrap().root.clone()) });
    assert!(cx.read(|cx| ws.read(cx).db_conns().is_empty()));
    // the other window writes the shared store (a moment later: the file's time must change)
    std::thread::sleep(std::time::Duration::from_millis(20));
    crate::core::db::store::update_at(&sp, |s| s.put(Some(&root), serde_json::from_value(db_conn("from-w2", "local")).unwrap())).unwrap();
    crate::core::db::store::update_at(&sp, |s| s.put(None, serde_json::from_value(db_conn("global-w2", "dev")).unwrap())).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { assert!(w.db_refresh_store()); cx.notify(); })); // (as Tern's clock does)
    frame(cx, h);
    let ids: Vec<String> = cx.read(|cx| ws.read(cx).db_conns().iter().map(|c| c.id.clone()).collect());
    assert_eq!(ids, vec!["from-w2".to_string(), "global-w2".to_string()], "this folder's and the global one, from the other window");
}

// ---------------------------------------------------------------- Docker and Web

/// A pretend docker (fixed answers; what it was asked goes to a log), so tests never touch real containers.
fn fake_docker() -> (std::path::PathBuf, std::path::PathBuf) {
    // written once for every test (rewriting a script while another test runs it fails)
    static ONE: std::sync::OnceLock<(std::path::PathBuf, std::path::PathBuf)> = std::sync::OnceLock::new();
    ONE.get_or_init(make_fake_docker).clone()
}
fn make_fake_docker() -> (std::path::PathBuf, std::path::PathBuf) {
    let d = std::env::temp_dir().join(format!("tern-fake-docker-{}", std::process::id())); let _ = std::fs::create_dir_all(&d);
    let bin = d.join("docker"); let log = d.join("asked.log");
    std::fs::write(&bin, format!(r#"#!/bin/sh
echo "$@" >> '{log}'
case "$1" in
 version) echo "29.9.9";;
 ps) echo '{{"ID":"abc123","Names":"web1","Image":"nginx:1","State":"running","Status":"Up 2 minutes","HealthStatus":"healthy","Labels":"com.docker.compose.project=shop,com.docker.compose.service=web","Ports":"0.0.0.0:8080->80/tcp","RunningFor":"2 minutes ago","Networks":"shop_default"}}'
     echo '{{"ID":"def456","Names":"db1","Image":"postgres:17","State":"exited","Status":"Exited (0) 1 hour ago","HealthStatus":"none","Labels":"","Ports":"","RunningFor":"1 hour ago","Networks":"bridge"}}';;
 stats) echo '{{"Name":"web1","CPUPerc":"1.50%","MemUsage":"20MiB / 8GiB"}}';;
 images) echo '{{"ID":"i1","Repository":"nginx","Tag":"1","Size":"50MB","CreatedSince":"2 days ago","Containers":"1"}}';;
 restart|start|stop|rm) echo "$2";;
esac
"#, log = log.display())).unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    unsafe { std::env::set_var("TERN_DOCKER_BIN", &bin); }
    (bin, log)
}

#[gpui_kit::test]
fn docker_shows_containers_and_asks_before_removing(cx: &mut TestAppContext) {
    // answers come through the queue every test window shares: not at the same time as the remote tests
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_bin, log) = fake_docker();
    let (h, ws) = open(cx, state(json!([]), json!({})));
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); }));
    click(cx, h, "rail-docker");
    wait_for(cx, h, "the containers", |cx| cx.read(|cx| matches!(ws.read(cx).docker.snaps.get("here"), Some(Ok(_)))));
    frame(cx, h);
    assert!(drawn("dkc-web1") && drawn("dkc-db1") && drawn("dkg-0"), "containers, grouped by compose project");
    click(cx, h, "dkc-web1");
    assert!(drawn("dk-shell") && drawn("dk-stop") && drawn("dk-port-0"), "a running container's actions and its port");
    click(cx, h, "dk-rm");
    assert!(cx.read(|cx| ws.read(cx).docker.confirm.is_some()), "Remove asks first");
    click(cx, h, "dkq-cancel");
    assert!(cx.read(|cx| ws.read(cx).docker.confirm.is_none()));
    assert!(!std::fs::read_to_string(&log).unwrap_or_default().lines().any(|l| l.starts_with("rm")), "nothing removed");
    click(cx, h, "dk-restart");
    wait_for(cx, h, "the restart", |_| std::fs::read_to_string(&log).unwrap_or_default().lines().any(|l| l == "restart web1"));
    // what Claude may do with Docker: kept in this Mac's store
    click(cx, h, "dk-change-2");
    assert_eq!(cx.read(|cx| ws.read(cx).db.store.docker_allow.change), 2, "Auto");
    let sp = cx.read(|cx| ws.read(cx).db.store_path.clone());
    assert_eq!(crate::core::db::store::load_at(&sp).docker_allow.change, 2, "saved for every window");
}

#[gpui_kit::test]
fn a_docker_server_is_kept_with_its_password_in_the_keychain(cx: &mut TestAppContext) {
    let _ = fake_docker();
    let (h, ws) = open(cx, state(json!([]), json!({})));
    click(cx, h, "rail-docker");
    click(cx, h, "dk-add");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let d = w.docker.dlg.as_ref().unwrap(); let (n, ho, p) = (d.name.clone(), d.host.clone(), d.pass.clone()); n.update(cx, |s, cx| s.set_value("Staging", window, cx)); ho.update(cx, |s, cx| s.set_value("staging.example.com", window, cx)); p.update(cx, |s, cx| s.set_value("ssh-secret-1", window, cx)); })).unwrap();
    click(cx, h, "dkdlg-save");
    let servers = cx.read(|cx| ws.read(cx).db.store.docker.clone());
    assert_eq!(servers.iter().map(|s| (s.name.as_str(), s.host.as_str())).collect::<Vec<_>>(), vec![("Staging", "staging.example.com")]);
    assert_eq!(crate::core::db::keychain::get(&format!("{}#ssh", servers[0].id)).as_deref(), Some("ssh-secret-1"));
    let sp = cx.read(|cx| ws.read(cx).db.store_path.clone());
    assert!(!std::fs::read_to_string(&sp).unwrap().contains("ssh-secret-1"), "never in Tern's files");
    frame(cx, h);
    assert!(drawn("dkp-1"), "the server is a place in the list");
    crate::core::db::keychain::remove(&format!("{}#ssh", servers[0].id));
}

#[gpui_kit::test]
fn web_pages_bookmarks_and_popups(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    click(cx, h, "rail-web");
    frame(cx, h);
    assert!(drawn("web-add") && drawn("new-session"), "no page open: the list on the left, Claude in the middle");
    // an address typed in the search box opens
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let s = w.web.search.clone().unwrap(); s.update(cx, |s, cx| s.set_value("localhost:3000", window, cx)); })).unwrap();
    click(cx, h, "web-go");
    let tab = cx.read(|cx| ws.read(cx).web.tabs.iter().map(|t| t.url.clone()).collect::<Vec<_>>());
    assert_eq!(tab, vec!["http://localhost:3000".to_string()]);
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); }));
    frame(cx, h);
    assert!(drawn("web-chrome") && drawn("web-copy") && drawn("rail-webtabs"), "the page's bar, and the rail can hide pages");
    // keep it: in this project's folder, then in every project
    click(cx, h, "web-star"); click(cx, h, "webbm-save");
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    let sp = cx.read(|cx| ws.read(cx).db.store_path.clone());
    assert_eq!(crate::core::db::store::load_at(&sp).folder(&root).bookmarks.len(), 1, "kept with the folder");
    click(cx, h, "webb-edit-0"); click(cx, h, "webbm-global"); click(cx, h, "webbm-save");
    let st = crate::core::db::store::load_at(&sp);
    assert_eq!((st.folder(&root).bookmarks.len(), st.bookmarks.len()), (0, 1), "moved to every project");
    // a popup over the page: the native page is hidden (and comes back after)
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).web.shown.is_none()), "hidden under the popup");
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; cx.notify(); })); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).web.shown.is_some()), "shown again");
    click(cx, h, "rail-webtabs");
    assert!(cx.read(|cx| ws.read(cx).web_mid_empty()), "pages hidden: Claude or the terminal may take the middle");
}

/// (0.17.0) A page stayed hidden with nothing open, until Tern was quit: "Edit bookmark" or the database connection
/// form closed with Esc (or a click beside it) was still counted as open. What hides the page is what is drawn.
#[gpui_kit::test]
fn a_page_is_hidden_only_while_something_is_drawn_over_it(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    click(cx, h, "rail-web"); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let s = w.web.search.clone().unwrap(); s.update(cx, |s, cx| s.set_value("localhost:3000", window, cx)); })).unwrap();
    click(cx, h, "web-go");
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); })); frame(cx, h); frame(cx, h);
    let shown = |cx: &mut TestAppContext| { frame(cx, h); frame(cx, h); cx.read(|cx| ws.read(cx).web.shown.is_some()) };
    assert!(shown(cx), "the page shows");
    // the bookmark's form, closed with Esc
    click(cx, h, "web-star"); assert!(!shown(cx), "hidden under the form");
    press(cx, h, "escape"); assert!(cx.read(|cx| ws.read(cx).overlay.is_none()));
    assert!(shown(cx), "Esc closed the form: the page is back");
    // the database connection's form
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.db_open_dialog(None, window, cx))).unwrap(); assert!(!shown(cx));
    press(cx, h, "escape"); assert!(shown(cx), "and after a connection's form");
    // a flag of something not drawn hides nothing (whatever leaves it set)
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.db_open_dialog(None, window, cx); w.overlay = None; cx.notify(); })).unwrap();
    assert!(shown(cx), "only what is drawn counts");
    // menus and cards hide it, and Esc closes each
    let at = gpui_kit::point(px(200.), px(200.));
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.sess_menu = Some(("s".into(), at)); cx.notify(); })); assert!(!shown(cx));
    press(cx, h, "escape"); assert!(shown(cx), "a menu");
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.menu = true; cx.notify(); })); assert!(!shown(cx));
    press(cx, h, "escape"); assert!(shown(cx), "the machines' menu");
    cx.update(|cx| ws.update(cx, |w, cx| { w.gh_signin = Some(("WDJB-MJHT".into(), "https://github.com/login/device".into())); cx.notify(); })); assert!(!shown(cx));
    press(cx, h, "escape"); assert!(shown(cx), "a card: Esc is its Cancel");
    // Esc of what is typed in stays its own while a card that came by itself is up; it closes the card otherwise
    cx.update(|cx| ws.update(cx, |w, cx| { w.upd.card = true; w.upd.st = crate::ui::update::St::Failed(None, "no network".into()); w.show_claude = true; cx.notify(); })); frame(cx, h);
    cx.update_window(h, |_, window, cx| { let i = ws.read(cx).panes_ui["s"].input.clone(); i.update(cx, |s, cx| s.focus(window, cx)); }).unwrap(); frame(cx, h);
    press(cx, h, "escape"); assert!(cx.read(|cx| { let w = ws.read(cx); w.upd.card && w.layers_cover }), "the chat's Esc");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let f = w.wins.root_focus.clone().unwrap(); window.focus(&f, cx); })).unwrap();
    press(cx, h, "escape"); assert!(!cx.read(|cx| ws.read(cx).upd.card));
    // a card drawn in another window is not closed by this one's Esc
    let two = cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; let pid = w.saved.active_id.clone().unwrap();
        let id = w.move_to_new_window(crate::core::store::Piece { kind: "view".into(), id: "database".into(), pid }, None, cx); w.wins.layer = id; w.wins.in_use = id;
        w.gh_signin = Some(("WDJB-MJHT".into(), "https://github.com/login/device".into())); cx.notify(); id }));
    cx.run_until_parked();
    let esc = |cx: &mut TestAppContext, h: AnyWindowHandle| cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.layers_cover = true; w.escape_over(window, cx) })).unwrap();
    assert!(!esc(cx, h) && cx.read(|cx| ws.read(cx).gh_signin.is_some()), "the main window's Esc is its own");
    let h2 = cx.read(|cx| ws.read(cx).wins.handle_of(two)).unwrap(); assert!(esc(cx, h2), "its window's Esc closes it");
    cx.update(|cx| ws.update(cx, |w, cx| { w.merge_all_windows(cx); w.wins.layer = crate::ui::wins::MAIN; w.wins.in_use = crate::ui::wins::MAIN; cx.notify(); })); frame(cx, h);
    // "Show Panels" while the panels are hidden is a small button, not a card
    cx.update_window(h, |_, _, cx| ws.update(cx, |w, cx| w.zen_toggle(cx))).unwrap(); frame(cx, h);
    assert!(drawn("zen-off") && !cx.read(|cx| ws.read(cx).layers_cover));
}

/// (0.17.0) A new session starts so: Tern's own setting, else the mode last picked and used, else what
/// Claude Code's settings say; the model and effort are sent only when chosen.
#[gpui_kit::test]
fn a_new_session_starts_in_the_persons_mode(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); st["settings"]["claudeMode"] = json!("");
    let (h, ws) = open(cx, st);
    let new = |cx: &mut TestAppContext| { let s = cx.update(|cx| ws.update(cx, |w, cx| w.new_session(cx))); frame(cx, h); s };
    let o = |cx: &mut TestAppContext, s: &str| cx.read(|cx| { let o = ws.read(cx).start_opts(s).unwrap(); (o.mode, o.model, o.effort) });
    let mode = |cx: &mut TestAppContext, s: &str| cx.read(|cx| ws.read(cx).session_mode(s));
    let s1 = new(cx);
    assert_eq!(o(cx, &s1), (String::new(), None, None), "nothing chosen: Claude Code decides, on the machine that runs it");
    assert_eq!(mode(cx, &s1), "manual");
    // the chip says what that machine's settings say
    cx.update(|cx| ws.update(cx, |w, cx| { w.claude_up.info.insert(String::new(), crate::core::claude_update::Info { version: "2.1.300".into(), start_mode: "plan".into(), ..Default::default() }); cx.notify(); }));
    assert_eq!(mode(cx, &s1), "plan");
    // Claude Code started: its mode is the conversation's from now on
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_engine(s1.clone(), crate::core::engine::EngineEv::Line(r#"{"type":"system","subtype":"init","session_id":"c1","model":"claude-opus-5-6","permissionMode":"acceptEdits","tools":["Read"]}"#.into()), window, cx))).unwrap();
    assert_eq!((mode(cx, &s1).as_str(), o(cx, &s1).0.as_str()), ("acceptEdits", "acceptEdits"));
    // picked with the chip and used: the next session starts there; Plan is for one session, and so is passing by
    click(cx, h, &format!("mode-{s1}")); assert_eq!(mode(cx, &s1), "auto");
    let s2 = new(cx); assert_eq!(o(cx, &s2).0, "", "not used yet");
    cx.update(|cx| ws.update(cx, |w, _| w.mode_used(&s1)));
    let s3 = new(cx); assert_eq!(o(cx, &s3).0, "auto");
    click(cx, h, &format!("mode-{s3}")); assert_eq!(mode(cx, &s3), "plan");
    cx.update(|cx| ws.update(cx, |w, _| w.mode_used(&s3)));
    let s4 = new(cx); assert_eq!(o(cx, &s4).0, "auto", "Plan is not kept");
    // Tern's own setting comes first
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_overlay("settings", window, cx); w.overlay.as_mut().unwrap().tab = "claude".into(); })).unwrap(); frame(cx, h);
    click(cx, h, "startmode"); click(cx, h, "startmode:manual"); press(cx, h, "escape");
    let s5 = new(cx); assert_eq!(o(cx, &s5).0, "manual");
}

/// (0.17.0) Update Claude Code: the button only when the machine is behind, its update in a terminal, then Restart; an
/// install that cannot update itself says what it needs.
#[gpui_kit::test]
fn claude_code_is_updated_from_the_chat_and_settings(cx: &mut TestAppContext) {
    use crate::core::claude_update::Info;
    let _g = crate::backend::CLAUDE_BIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-clup-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
    let (f, at) = (d.join("claude"), d.to_string_lossy().to_string());
    std::fs::write(d.join("latest"), "2.1.355\n").unwrap();
    std::fs::write(&f, format!("#!/bin/sh\ncase \"$1\" in --version) if [ -e '{at}/new' ]; then echo '2.1.355 (Claude Code)'; else echo '2.1.300 (Claude Code)'; fi;; update) touch '{at}/new';; esac\n")).unwrap();
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    unsafe { std::env::set_var("TERN_CLAUDE_BIN", &f); std::env::set_var("TERN_CLAUDE_RELEASES", format!("file://{at}")); }
    let (h, ws) = open(cx, state(json!([]), json!({}))); clear_probes(); frame(cx, h);
    assert!(!drawn("clupdate-s"), "nothing known: nothing shown");
    let i = crate::core::claude_update::info().unwrap();
    assert!(i.behind() && i.cmd.ends_with("update") && i.start_mode == "manual", "{i:?}");
    cx.update(|cx| ws.update(cx, |w, cx| { w.claude_up.info.insert(String::new(), i); w.chat.live.insert("s".into()); cx.notify(); }));
    clear_probes(); frame(cx, h); assert!(drawn("clupdate-s"));
    click(cx, h, "clupdate-s");
    let t0 = std::time::Instant::now();
    while !d.join("new").exists() { assert!(t0.elapsed().as_secs() < 20, "the update ran in a terminal"); cx.run_until_parked(); frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(50)); }
    cx.executor().advance_clock(std::time::Duration::from_secs(4)); cx.run_until_parked(); clear_probes(); frame(cx, h);
    assert!(!drawn("clupdate-s") && drawn("clrestart-s"), "updated: this session still runs the older one");
    cx.update(|cx| ws.update(cx, |w, cx| { w.kill("s"); cx.notify(); })); clear_probes(); frame(cx, h);
    assert!(!drawn("clrestart-s"), "its next start is the new one");
    // Homebrew: said, with its command, in Settings
    cx.update(|cx| ws.update(cx, |w, cx| { w.claude_up.info.insert(String::new(), Info { version: "2.1.300".into(), latest: "2.1.352".into(), needs: "Installed with Homebrew: brew upgrade claude-code".into(), ..Default::default() }); cx.notify(); })); frame(cx, h);
    click(cx, h, "clupdate-s"); clear_probes(); frame(cx, h);
    assert!(drawn("clset-0") && drawn("clset-copy-0") && !drawn("clset-update-0"), "Settings → Claude says what it needs");
    unsafe { std::env::remove_var("TERN_CLAUDE_BIN"); std::env::remove_var("TERN_CLAUDE_RELEASES"); }
    let _ = std::fs::remove_dir_all(&d);
}

#[gpui_kit::test]
fn a_remote_projects_docker_is_the_other_macs(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_bin, log) = fake_docker();
    let home = crate::core::remote::testkit::home("docker", "/usr/bin/false");
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!(crate::core::remote::join(&home.id, &home.dir.to_string_lossy()));
    let (h, ws) = open(cx, st);
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); }));
    click(cx, h, "rail-docker");
    // the first ask can come before the link is up: the panel asks again every few seconds
    for _ in 0..400 { if cx.read(|cx| matches!(ws.read(cx).docker.snaps.get(&format!("m:{}", home.id)), Some(Ok(_)))) { break } cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.pump_remote(window, cx); w.dk_refresh(false); })).unwrap(); std::thread::sleep(std::time::Duration::from_millis(30)); }
    wait_for(cx, h, "the other Mac's containers", |cx| cx.read(|cx| matches!(ws.read(cx).docker.snaps.get(&format!("m:{}", home.id)), Some(Ok(_)))));
    assert!(std::fs::read_to_string(&log).unwrap_or_default().contains("ps -a"), "docker ran on the other Mac's side");
    frame(cx, h);
    assert!(drawn("dkc-web1") && drawn("dkp-1"), "its containers; This Mac is a place too");
    let _ = std::fs::remove_dir_all(&home.dir);
}

// ---------------------------------------------------------------- the file tree: managing files

pub(crate) fn files_state(name: &str) -> (serde_json::Value, String) {
    let root = std::env::temp_dir().join(format!("tern-files-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap(); std::fs::write(root.join("src/app.ts"), "export const app = 1\n").unwrap(); std::fs::write(root.join("notes.txt"), "n").unwrap();
    let r = root.to_string_lossy().to_string();
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(r); st["layout"]["claudeOpen"] = json!(false);
    (st, r)
}
fn edit_value(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, v: &str) {
    let v = v.to_string();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let i = match w.files.edit.as_ref().unwrap() { crate::ui::files::Edit::New { input, .. } | crate::ui::files::Edit::Rename { input, .. } => input.clone() }; i.update(cx, |s, cx| s.set_value(v, window, cx)); w.files_commit(window, cx); })).unwrap();
    frame(cx, h);
}

/// Touch (0.7.2): the tree's actions without a right-click or keys: ⋯ on the selected row, ✓ / ✕ in the name box, and
/// Undo in the message after a trash.
#[gpui_kit::test]
fn the_trees_actions_are_reached_by_touch(cx: &mut TestAppContext) {
    let (st, root) = files_state("touch");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let notes = format!("{root}/notes.txt");
    cx.update(|cx| ws.update(cx, |w, cx| { w.files.sel = vec![notes.clone()]; cx.notify(); }));
    frame(cx, h);
    click(cx, h, &format!("t:more:{notes}"));
    assert!(cx.read(|cx| ws.read(cx).files.menu.as_ref().is_some_and(|m| m.0 == vec![notes.clone()])), "⋯ opens the row's menu");
    cx.update(|cx| ws.update(cx, |w, cx| { w.files.menu = None; cx.notify(); }));
    // the name box: ✕ throws it away
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.files_start_new(&root, false, window, cx))).unwrap();
    frame(cx, h);
    click(cx, h, "t:no");
    assert!(cx.read(|cx| ws.read(cx).files.edit.is_none()), "✕ leaves the name box");
    // a trash, then Undo in its message
    cx.update(|cx| ws.update(cx, |w, cx| w.files_delete(vec![notes.clone()], false, cx)));
    frame(cx, h);
    assert!(!std::path::Path::new(&notes).exists());
    click(cx, h, "toast-undo");
    assert!(std::path::Path::new(&notes).exists(), "Undo in the message put it back");
    let _ = std::fs::remove_dir_all(&root);
}

/// Touch (0.7.2): a terminal's row of keys (⌨): Esc, Tab, ^C, arrows, Paste, Copy, page back; a key reaches the shell.
#[gpui_kit::test]
fn a_terminal_has_keys_for_a_screen_without_a_keyboard(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("termkeys", "/usr/bin/false");
    let d = home.dir.join("site"); std::fs::create_dir_all(&d).unwrap();
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    st["projects"][0]["root"] = json!(crate::core::remote::join(&home.id, &d.to_string_lossy()));
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.open_term(cx)));
    frame(cx, h);
    wait_for(cx, h, "the shell", |cx| cx.read(|cx| ws.read(cx).terms[0].pty.as_ref().is_some_and(|p| p.remote.is_some())));
    click(cx, h, "term-keys");
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    let has = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key(k));
    assert!(has("tk-esc") && has("tk-tab") && has("tk-ctrlc") && has("tk-up") && has("tk-paste") && has("tk-copy") && has("tk-pgup"), "the row of keys shows");
    // a typed command and ⏎ from the row run in the shell there
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.terms[0].pty.as_mut() { let _ = p.writer.write_all(b"echo KEYS-$((40+2))"); } }));
    click(cx, h, "tk-enter");
    let tid = cx.read(|cx| ws.read(cx).terms[0].id.clone());
    wait_for(cx, h, "the command ran", |cx| cx.read(|cx| ws.read(cx).terms.iter().find(|t| t.id == tid).is_some_and(|t| t.surf.screen().screen().contents().contains("KEYS-42"))));
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
}

/// Touch (0.7.2): a terminal's keys (⌨), the session tab's ⋯, Copy under a message, Paste in the Connect dialog.
#[gpui_kit::test]
fn terminal_keys_tab_menu_copy_and_paste_are_buttons(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"copy me please"},{"kind":"text","text":"ok"}]), json!({})));
    frame(cx, h);
    let has = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key(k));
    // the session tab's ⋯
    click(cx, h, "smore-s");
    assert!(cx.read(|cx| ws.read(cx).chat.sess_menu.is_some()), "⋯ opens the session's menu");
    cx.update(|cx| ws.update(cx, |w, cx| { w.chat.sess_menu = None; cx.notify(); }));
    // Copy under a message (tapped)
    frame(cx, h);
    click(cx, h, "ub-0");
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    click(cx, h, "ua-copy-0");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("copy me please"));
    let _ = has;
    // Paste in the Connect dialog
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("  tern-pair:abc:CODE-1  ".into()));
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-paste");
    let v = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().map(|d| d.id.read(cx).value().to_string()).unwrap_or_default());
    assert_eq!(v, "tern-pair:abc:CODE-1");
}

#[gpui_kit::test]
fn files_are_made_renamed_and_deleted_in_the_tree(cx: &mut TestAppContext) {
    let (st, root) = files_state("names");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    // right click on empty space: New Folder…
    cx.update(|cx| ws.update(cx, |w, _| w.files.menu = Some((vec![], gpui_kit::point(px(100.), px(300.))))));
    click(cx, h, "fm-newdir");
    edit_value(cx, h, &ws, "docs");
    assert!(std::path::Path::new(&format!("{root}/docs")).is_dir(), "new folder");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.files_start_new(&format!("{root}/docs"), false, window, cx))).unwrap();
    edit_value(cx, h, &ws, "guide/intro.md");
    assert!(std::path::Path::new(&format!("{root}/docs/guide/intro.md")).is_file(), "new file, with its folder");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(format!("{root}/docs/guide/intro.md")), "opened");
    // rename the open file: its tab follows
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.files_start_rename(&format!("{root}/docs/guide/intro.md"), window, cx))).unwrap();
    edit_value(cx, h, &ws, "start.md");
    assert!(std::path::Path::new(&format!("{root}/docs/guide/start.md")).is_file());
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(format!("{root}/docs/guide/start.md")), "the tab follows the rename");
    // rename a folder: the tab inside follows too
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.files_start_rename(&format!("{root}/docs"), window, cx))).unwrap();
    edit_value(cx, h, &ws, "manual");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(format!("{root}/manual/guide/start.md")));
    // delete one file: at once, to the Trash; ⌘Z puts it back
    cx.update(|cx| ws.update(cx, |w, cx| w.files_delete(vec![format!("{root}/notes.txt")], false, cx)));
    assert!(!std::path::Path::new(&format!("{root}/notes.txt")).exists());
    cx.update(|cx| ws.update(cx, |w, cx| w.files_undo(cx)));
    assert!(std::path::Path::new(&format!("{root}/notes.txt")).exists(), "put back");
    // a folder: asked first
    cx.update(|cx| ws.update(cx, |w, cx| { w.tree.load(&root); w.files_delete(vec![format!("{root}/manual")], false, cx); }));
    frame(cx, h);
    assert!(drawn("fd-yes"), "asked before deleting a folder");
    click(cx, h, "fd-yes");
    assert!(!std::path::Path::new(&format!("{root}/manual")).exists());
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().all(|t| !t.path.contains("/manual/"))), "its tabs closed");
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui_kit::test]
fn files_copy_paste_cut_drop_and_drag_in_the_tree(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = files_state("copy");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let wait = |cx: &mut TestAppContext, f: &dyn Fn() -> bool| { for _ in 0..200 { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); if f() { return } std::thread::sleep(std::time::Duration::from_millis(20)); } };
    let p = |n: &str| format!("{root}/{n}");
    // ⌘-click and ⇧-click select
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.files_click(&p("notes.txt"), false, false, false, window, cx); w.files_click(&p("src"), true, true, false, window, cx); })).unwrap();
    assert_eq!(cx.read(|cx| ws.read(cx).files.sel.len()), 2, "⌘-click adds");
    // copy notes.txt, paste into src; again: the name is taken → keep both
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.files_click(&p("notes.txt"), false, false, false, window, cx); w.files_copy(false, cx); w.files_paste(&p("src"), cx); })).unwrap();
    wait(cx, &|| std::path::Path::new(&p("src/notes.txt")).exists());
    assert!(std::path::Path::new(&p("src/notes.txt")).exists(), "pasted");
    cx.update(|cx| ws.update(cx, |w, cx| { w.tree.load(&p("src")); w.files_paste(&p("src"), cx); }));
    frame(cx, h);
    assert!(drawn("fq-both"), "the name is taken: asked");
    click(cx, h, "fq-both");
    wait(cx, &|| std::path::Path::new(&p("src/notes copy.txt")).exists());
    assert!(std::path::Path::new(&p("src/notes copy.txt")).exists(), "kept both, as Finder names it");
    // cut + paste = move
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.files_click(&p("src/notes copy.txt"), false, false, false, window, cx); w.files_copy(true, cx); w.files_paste(&root, cx); })).unwrap();
    wait(cx, &|| std::path::Path::new(&p("notes copy.txt")).exists());
    assert!(std::path::Path::new(&p("notes copy.txt")).exists() && !std::path::Path::new(&p("src/notes copy.txt")).exists(), "moved");
    // dropped from Finder: copied
    let outside = std::env::temp_dir().join(format!("tern-files-outside-{}", std::process::id())); std::fs::create_dir_all(outside.join("pics")).unwrap(); std::fs::write(outside.join("pics/a.png"), [137u8, 80, 78, 71]).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| w.files_drop(vec![outside.join("pics").to_string_lossy().to_string()], &p("src"), cx)));
    wait(cx, &|| std::path::Path::new(&p("src/pics/a.png")).exists());
    assert_eq!(std::fs::read(p("src/pics/a.png")).unwrap(), vec![137u8, 80, 78, 71], "a folder dropped in, whole");
    assert!(outside.join("pics/a.png").exists(), "the original stays");
    // dragged inside the tree: moved
    cx.update(|cx| ws.update(cx, |w, cx| w.files_drag_move(vec![p("src/pics")], &root, cx)));
    wait(cx, &|| std::path::Path::new(&p("pics/a.png")).exists());
    assert!(std::path::Path::new(&p("pics/a.png")).exists() && !std::path::Path::new(&p("src/pics")).exists(), "moved by dragging");
    // Move to…: the project's folders
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.files_open_mover(vec![p("notes copy.txt")], window, cx))).unwrap();
    frame(cx, h);
    assert!(drawn("fmv-0") && drawn("fmv-1"), "the folders to choose from");
    let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(&outside);
}

/// In the tree, the shortcuts act on files and never on the open file's text; they follow Settings.
#[gpui_kit::test]
fn tree_shortcuts_act_on_files_not_the_open_file(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = files_state("keys");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let p = |n: &str| format!("{root}/{n}");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.toggle_dir(&p("src")); w.files_click(&p("src/app.ts"), false, false, false, window, cx); })).unwrap();
    frame(cx, h);
    press(cx, h, "cmd-d");
    for _ in 0..100 { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); if std::path::Path::new(&p("src/app copy.ts")).exists() { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
    assert!(std::path::Path::new(&p("src/app copy.ts")).exists(), "⌘D in the tree duplicates the file");
    let text = cx.read(|cx| { let w = ws.read(cx); w.editors.docs.get(&p("src/app.ts")).map(|d| d.state.read(cx).value().to_string()) });
    assert_eq!(text.as_deref(), Some("export const app = 1\n"), "the open file's text is untouched");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.files_click(&p("notes.txt"), false, false, false, window, cx))).unwrap();
    press(cx, h, "cmd-backspace");
    assert!(!std::path::Path::new(&p("notes.txt")).exists(), "⌘⌫ in the tree: to the Trash");
    press(cx, h, "cmd-z");
    assert!(std::path::Path::new(&p("notes.txt")).exists(), "⌘Z puts it back");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.files_click(&p("notes.txt"), false, false, false, window, cx))).unwrap();
    press(cx, h, "shift-f6");
    assert!(cx.read(|cx| matches!(ws.read(cx).files.edit, Some(crate::ui::files::Edit::Rename { .. }))), "⇧F6 renames in the tree");
    press(cx, h, "escape");
    assert!(cx.read(|cx| ws.read(cx).files.edit.is_none()));
    let _ = std::fs::remove_dir_all(&root);
}

/// REVIEW 0.6.2, bug: `tern_remote` op connect waits for the connection with
/// `futures::executor::block_on(async { tokio::time::timeout(…, rx.changed()).await })` on GPUI's background executor.
/// `tokio::time::timeout` needs a tokio runtime on the thread it is made on; there is none there, so it panics
/// ("there is no reactor running") as soon as the link is not connected or refused at the first look, which is every
/// new connection. Claude's tool call then gets no answer.
/// Expected: list → nothing yet; connect to a machine that lets this one in → "Connected to …"; list → that machine.
#[gpui_kit::test]
fn claudes_tern_remote_tool_connects_and_lists(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("tool-remote", "/usr/bin/false");
    let (st, root) = files_state("tool-remote");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let ask = |cx: &mut TestAppContext, tool: &str, args: serde_json::Value| -> Result<String, String> {
        let mut a = args; a["_cwd"] = json!(root.clone());
        let t = tool.to_string();
        let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window(&t, &a, 40)));
        for _ in 0..1500 {
            cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap();
            cx.executor().advance_clock(std::time::Duration::from_millis(250));
            cx.run_until_parked();
            if th.is_finished() { break }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        th.join().unwrap()
    };
    assert!(ask(cx, "tern_remote", json!({"op": "list"})).unwrap().contains("No other machine yet"));
    assert!(ask(cx, "tern_remote", json!({"op": "connect"})).is_err(), "neither a pairing string nor an ID");
    assert!(ask(cx, "tern_remote", json!({"op": "status", "machine": "nobody"})).is_err());
    let r = ask(cx, "tern_remote", json!({"op": "connect", "pairing": format!("tern-pair:{}:ABCD-EFGH-JKMN:127.0.0.1:9", home.id)}));
    assert!(r.as_ref().is_ok_and(|t| t.contains("Connected to Home Mac")), "{r:?}");
    let l = ask(cx, "tern_remote", json!({"op": "list"})).unwrap();
    assert!(l.contains("Tern Server") && l.contains(&home.id) && l.contains("connected"), "{l}");
    crate::core::remote::drop_link(&home.id);
}

/// Claude's Tern tools answered by the window: the manual, what is open, opening a file, the Run tasks, running a
/// command in a terminal tab and reading it, moving / trashing files (tabs follow, ⌘Z puts back), Tern's own commands.
#[gpui_kit::test]
fn claudes_tern_tools_answer_from_the_window(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = files_state("tools");
    std::fs::write(format!("{root}/package.json"), r#"{"name":"t","scripts":{"hello":"echo hi"}}"#).unwrap();
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    // Claude asks (as the tool server would), the window answers
    let ask = |cx: &mut TestAppContext, tool: &str, args: serde_json::Value| -> Result<String, String> {
        let mut a = args; a["_cwd"] = json!(root.clone());
        let t = tool.to_string();
        let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window(&t, &a, 40)));
        for _ in 0..1500 {
            cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap();
            cx.executor().advance_clock(std::time::Duration::from_millis(250));
            cx.run_until_parked();
            if th.is_finished() { break }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        th.join().unwrap()
    };
    assert!(ask(cx, "tern_help", json!({})).unwrap().contains("databases"), "the manual's index");
    assert!(ask(cx, "tern_help", json!({"topic": "shortcuts"})).unwrap().contains("Search Everywhere"));
    // open a file at a line; what is open says so
    assert!(ask(cx, "tern_open", json!({"path": "src/app.ts", "line": 1})).unwrap().contains("Opened"));
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(format!("{root}/src/app.ts")));
    let v = ask(cx, "tern_view", json!({})).unwrap();
    assert!(v.contains("src/app.ts") && v.contains("line 1"), "{v}");
    // (0.17.1) a view asked for is shown in place of the file tree, also when it is shown already (Review was hidden then)
    cx.update(|cx| ws.update(cx, |w, _| w.show_tree()));
    for (v, b) in [("docker", "rail-docker"), ("review", "rail-review"), ("review", "rail-review"), ("web", "rail-web"), ("agents", "rail-agents"), ("database", "rail-db")] {
        assert!(ask(cx, "tern_open", json!({"view": v})).is_ok()); assert_eq!(rail_now(cx, h), (vec![b], vec![b]), "tern_open {v}");
    }
    assert!(ask(cx, "tern_open", json!({"view": "editor"})).is_ok()); assert_eq!(rail_now(cx, h), (vec![], vec![]), "the editor, the tree stays off");
    assert!(ask(cx, "tern_open", json!({"view": "settings:keymap"})).is_ok());
    assert_eq!(cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.tab.clone())), Some("keymap".into()));
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; cx.notify(); }));
    // the Run tasks Tern found
    let tasks = ask(cx, "tern_tasks", json!({})).unwrap();
    assert!(tasks.contains("hello"), "{tasks}");
    // tern_run starts a real shell, whose reader thread the test scheduler does not allow: it is checked in the real app
    // through the real tool server (`tern-native --db-mcp`); here, that the terminals list answers
    assert!(ask(cx, "tern_terminal", json!({})).is_ok());
    // files: rename follows the open tab, trash can be put back
    let r = ask(cx, "tern_files", json!({"op": "rename", "paths": ["src/app.ts"], "to": "main.ts"})).unwrap();
    assert!(r.contains("main.ts"), "{r}");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(format!("{root}/src/main.ts")), "the tab follows");
    assert!(ask(cx, "tern_files", json!({"op": "trash", "paths": ["notes.txt"]})).is_ok());
    assert!(!std::path::Path::new(&format!("{root}/notes.txt")).exists());
    cx.update(|cx| ws.update(cx, |w, cx| w.files_undo(cx)));
    assert!(std::path::Path::new(&format!("{root}/notes.txt")).exists(), "put back");
    assert!(ask(cx, "tern_files", json!({"op": "trash", "paths": ["/etc/hosts"]})).is_err(), "never outside the project");
    // Tern's commands: allowed ones run, text edits are refused
    let theme = cx.read(|cx| ws.read(cx).saved.settings.theme.clone());
    assert!(ask(cx, "tern_action", json!({"id": "Tern.ToggleTheme"})).is_ok());
    assert_ne!(cx.read(|cx| ws.read(cx).saved.settings.theme.clone()), theme, "the theme changed");
    assert!(ask(cx, "tern_action", json!({"id": "EditorDeleteLine"})).is_err(), "no text edits");
    let _ = std::fs::remove_dir_all(&root);
}

/// (0.10.0) A worktree session of a project the user is not looking at: Tern's tools answer for its own project (they
/// refused it as "not one of this window's projects", or acted on the project in view), its Run tasks are listed
/// without asking the user to switch, and a folder of no open project is refused plainly.
#[gpui_kit::test]
fn tools_answer_a_worktree_session_of_a_project_not_in_view(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mut st, root) = files_state("tools-wt");
    std::fs::write(format!("{root}/package.json"), r#"{"name":"t","scripts":{"hello":"echo hi"}}"#).unwrap();
    std::fs::create_dir_all(format!("{root}/.git/worktrees/w1")).unwrap();
    let wt = std::env::temp_dir().join(format!("tern-files-tools-wt-w1-{}", std::process::id())); let _ = std::fs::remove_dir_all(&wt);
    std::fs::create_dir_all(wt.join("src")).unwrap(); std::fs::write(wt.join(".git"), format!("gitdir: {root}/.git/worktrees/w1\n")).unwrap();
    let other = std::env::temp_dir().join(format!("tern-files-tools-wt-other-{}", std::process::id())); std::fs::create_dir_all(&other).unwrap();
    let mut o = st["projects"][0].clone(); o["id"] = json!("o"); o["name"] = json!("other"); o["root"] = json!(other.to_string_lossy()); o["sessions"] = json!([]); o["panes"] = json!([]); o["activeSession"] = json!(null);
    st["projects"].as_array_mut().unwrap().push(o); st["activeId"] = json!("o");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let ask = |cx: &mut TestAppContext, tool: &str, cwd: String, args: serde_json::Value| -> Result<String, String> {
        let mut a = args; a["_cwd"] = json!(cwd);
        let t = tool.to_string();
        let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window(&t, &a, 40)));
        for _ in 0..1500 {
            cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap();
            cx.executor().advance_clock(std::time::Duration::from_millis(250));
            cx.run_until_parked();
            if th.is_finished() { break }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        th.join().unwrap()
    };
    let wts = wt.join("src").to_string_lossy().to_string();
    let v = ask(cx, "tern_view", wts.clone(), json!({})).unwrap();
    assert!(v.contains("project proj") && v.contains("looking at another project"), "the worktree's own project: {v}");
    let tasks = ask(cx, "tern_tasks", wts.clone(), json!({})).unwrap();
    assert!(tasks.contains("hello"), "listed without switching the user: {tasks}");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()), Some("o".into()), "the user stays where they are");
    let e = ask(cx, "tern_view", std::env::temp_dir().join("tern-nowhere").to_string_lossy().to_string(), json!({})).unwrap_err();
    assert!(e.contains("none of the projects"), "{e}");
    let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(&wt); let _ = std::fs::remove_dir_all(&other);
}

/// (0.10.0) Docker set to Ask means asked first, whatever the session's mode: Claude Code lets docker_exec /
/// docker_action through without its own question (no question in Auto or "skip permissions"), and Tern holds the call
/// and shows its own Allow / Deny card in the session's chat; the answer goes back to the waiting tool.
#[gpui_kit::test]
fn docker_ask_holds_the_call_and_asks_in_the_chat(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let args = crate::core::db::mcp::session_args("/bin/tern", true, "s");
    let allowed = args.iter().position(|x| x == "--allowedTools").map(|i| args[i + 1].clone()).unwrap_or_default();
    assert!(allowed.contains("mcp__tern-db__docker_exec") && allowed.contains("mcp__tern-db__docker_action"), "Tern asks itself, Claude Code does not: {allowed}");
    // (0.10.0) a database change too: "Ask" must ask in every permission mode, so Tern asks (db_execute holds the call)
    assert!(allowed.contains("mcp__tern-db__db_execute"), "{allowed}");
    let (st, root) = files_state("docker-ask");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    for (answer, want) in [("allow", "allow"), ("deny", "deny")] {
        let a = json!({"tool": "mcp__tern-db__docker_action", "input": {"container": "shop-db", "action": "restart"}, "_sid": "s", "_cwd": root.clone()});
        let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window("tern_docker_ask", &a, 40)));
        let mut rid = None;
        for _ in 0..500 {
            cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap();
            cx.run_until_parked();
            rid = cx.read(|cx| ws.read(cx).sess("s").and_then(|s| s.convo.msgs.iter().find_map(|m| match m { crate::core::claude::Msg::Perm { id, state: crate::core::claude::PermState::Pending, tool, .. } if id.starts_with("tern-dk-") && tool.ends_with("docker_action") => Some(id.clone()), _ => None })));
            if rid.is_some() { break }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let rid = rid.expect("Tern's own card in the session's chat");
        assert_eq!(cx.read(|cx| ws.read(cx).sess("s").map(|s| s.convo.status)), Some(crate::core::session::Status::Waiting));
        cx.update(|cx| ws.update(cx, |w, cx| w.answer_card("s", &rid, Some(answer), None, None, cx)));
        assert_eq!(th.join().unwrap().as_deref(), Ok(want), "the waiting tool gets the answer");
    }
    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------- Agents: team, Inbox, automations

fn agents_state(name: &str) -> (serde_json::Value, String) {
    let (mut st, root) = files_state(name);
    let base = st["projects"][0]["sessions"][0].clone();
    let mut m = base.clone(); m["id"] = json!("s-mgr"); m["title"] = json!("Manager"); m["role"] = json!("manager"); m["msgs"] = json!([]);
    let mut w1 = base; w1["id"] = json!("s-w1"); w1["title"] = json!("Worker 1"); w1["modelPref"] = json!("sonnet"); w1["effort"] = json!("medium"); w1["msgs"] = json!([]);
    w1["named"] = json!(true); m["named"] = json!(true);
    st["projects"][0]["sessions"] = json!([m, w1]);
    st["projects"][0]["activeSession"] = json!("s-mgr");
    (st, root)
}
/// A worker's turn ends with this answer (what Claude would have written).
fn finish_turn(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, sid: &str, answer: &str) {
    let (sid, answer) = (sid.to_string(), answer.to_string());
    cx.run_until_parked(); // (the message that began the turn is written before the turn can end)
    cx.update_window(h, |_, _, cx| ws.update(cx, |w, cx| {
        if let Some(s) = w.sess_mut(&sid) { s.convo.msgs.push(crate::core::claude::Msg::Text { text: answer.clone(), streaming: false, open: false }); s.convo.status = crate::core::session::Status::Done; }
        w.team_turn_end(&sid, false, cx);
    })).unwrap();
    frame(cx, h);
}

/// A manager hands a worker a task; the worker's answer comes back to the manager as its report and lands in the Inbox
/// (with the checks Tern ran); a second task waits until the worker is free; the Agents view shows it all.
#[gpui_kit::test]
fn a_manager_hands_out_tasks_and_reports_come_back(cx: &mut TestAppContext) {
    let (st, root) = agents_state("team");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let t1 = cx.update(|cx| ws.update(cx, |w, cx| w.team_send(&pid, Some("s-mgr"), "s-w1", "Fix login", "Make login work; you own src/login.ts", None, cx))).unwrap();
    let user_msgs = |cx: &mut TestAppContext, sid: &str| cx.read(|cx| ws.read(cx).sess(sid).unwrap().convo.msgs.iter().filter_map(|m| if let crate::core::claude::Msg::User { text, .. } = m { Some(text.clone()) } else { None }).collect::<Vec<_>>());
    assert!(user_msgs(cx, "s-w1").iter().any(|t| t.starts_with(crate::core::team::TASK_MARK) && t.contains("Fix login") && t.contains("you own src/login.ts")), "the worker got the task");
    // a second task while it works: it waits
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(s) = w.sess_mut("s-w1") { s.convo.status = crate::core::session::Status::Working; } }));
    let t2 = cx.update(|cx| ws.update(cx, |w, cx| w.team_send(&pid, Some("s-mgr"), "s-w1", "Add tests", "Add tests for login", None, cx))).unwrap();
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t2.id).unwrap().status.clone()), "sent", "waits its turn");
    // the worker finishes: the report goes to the manager, the Inbox has it, the next task starts
    finish_turn(cx, h, &ws, "s-w1", "Fixed login in src/login.ts; npm test passes.");
    let got = user_msgs(cx, "s-mgr");
    assert!(got.iter().any(|t| t.starts_with(crate::core::team::REPORT_MARK) && t.contains("Worker 1") && t.contains("npm test passes")), "the report came back to the manager: {got:?} · status {:?} · queue {:?}", cx.read(|cx| ws.read(cx).sess("s-mgr").unwrap().convo.status), cx.read(|cx| ws.read(cx).sess("s-mgr").unwrap().queue.clone()));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    assert_eq!(p.team.iter().find(|t| t.id == t1.id).unwrap().status, "done");
    assert!(p.inbox.iter().any(|i| i.kind == "task" && i.title.contains("Fix login") && i.state == "new"), "in the Inbox");
    assert_eq!(p.team.iter().find(|t| t.id == t2.id).unwrap().status, "working", "the next task started");
    assert!(user_msgs(cx, "s-w1").iter().any(|t| t.contains("Add tests")));
    // the view: the rail's badge, the team, the Inbox
    click(cx, h, "rail-agents");
    // (0.16.0) Worker 1 works on the next task, under its manager; the finished one is folded in the project's Completed
    let iid = p.inbox.iter().find(|i| i.kind == "task" && i.title.contains("Fix login")).unwrap().id.clone();
    assert!(drawn("ag-row-s-w1") && drawn("ag-row-s-mgr") && drawn(&format!("ag-done-{pid}")) && !drawn(&format!("ag-ih-{iid}")), "the tree, and Completed folded");
    click(cx, h, &format!("ag-done-{pid}")); frame(cx, h);
    assert!(drawn(&format!("ag-ih-{iid}")) && !drawn("ag-ok") && !drawn("ag-back") && !drawn("ag-show"), "the finished task, with nothing to approve");
    // Open: that session's chat beside the list; a completed row opens its chat too
    click(cx, h, "ag-open-s-w1");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active_session.clone()).as_deref(), Some("s-w1"), "Open shows its chat");
    cx.update(|cx| ws.update(cx, |w, cx| w.set_session("s-mgr", cx))); frame(cx, h);
    click(cx, h, &format!("ag-ih-{iid}"));
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active_session.clone()).as_deref(), Some("s-w1"), "a completed row opens its chat");
    // send back: a new task to the worker; its next report is a new Inbox item
    let iid = cx.read(|cx| ws.read(cx).project().unwrap().inbox.iter().find(|i| i.title.contains("Fix login")).unwrap().id.clone());
    finish_turn(cx, h, &ws, "s-w1", "Added the tests.");
    finish_turn(cx, h, &ws, "s-mgr", "Thanks, noted."); // the manager's turn about the reports ends
    cx.update(|cx| ws.update(cx, |w, cx| w.inbox_send_back(&iid, "Also handle an empty password", cx)));
    assert!(user_msgs(cx, "s-w1").iter().any(|t| t.contains("Also handle an empty password")), "the feedback reached the worker as a task");
    finish_turn(cx, h, &ws, "s-w1", "Empty passwords are refused now.");
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    assert_eq!(p.inbox.iter().find(|i| i.id == iid).unwrap().state, "sent back");
    assert!(p.inbox.iter().any(|i| i.title.contains("Fix login") && i.summary.contains("Empty passwords") && i.state == "new"), "the new report is in the Inbox, as the same work going on");
    assert!(user_msgs(cx, "s-mgr").iter().any(|t| t.contains("Empty passwords")), "and back at the manager");
    let _ = std::fs::remove_dir_all(&root);
}



/// Everything in Agents can be done by Claude from the chat: the team, tasks, automations, the Inbox, checks.
#[gpui_kit::test]
fn claude_sets_up_agents_from_the_chat(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = agents_state("tools");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let ask = |cx: &mut TestAppContext, tool: &str, args: serde_json::Value| -> Result<String, String> {
        let mut a = args; a["_cwd"] = json!(root.clone()); a["_sid"] = json!("s-mgr");
        let t = tool.to_string();
        let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window(&t, &a, 30)));
        for _ in 0..1500 { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); if th.is_finished() { break } std::thread::sleep(std::time::Duration::from_millis(10)); }
        th.join().unwrap()
    };
    let team = ask(cx, "tern_sessions", json!({})).unwrap();
    assert!(team.contains("Manager (you)") && team.contains("Worker 1") && team.contains("sonnet"), "{team}");
    let r = ask(cx, "tern_new_session", json!({"title": "Opus worker", "model": "opus", "effort": "high", "task": "Review the API"})).unwrap();
    assert!(r.contains("Opus worker") && r.contains("got task"), "{r}");
    let opus = cx.read(|cx| ws.read(cx).project().unwrap().sessions.iter().find(|s| s.title == "Opus worker").cloned().unwrap());
    assert_eq!((opus.model_pref.as_deref(), opus.effort.as_deref()), (Some("opus"), Some("high")));
    assert!(ask(cx, "tern_send", json!({"to": "Worker 1", "task": "Write the docs"})).unwrap().contains("sent to Worker 1"));
    assert!(ask(cx, "tern_send", json!({"to": "Nobody", "task": "x"})).is_err());
    assert!(ask(cx, "tern_session_update", json!({"session": "Worker 1", "role": "manager"})).is_ok());
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s-w1").unwrap().role.clone()).as_deref(), Some("manager"));
    assert_eq!(cx.read(|cx| ws.read(cx).sess("s-mgr").unwrap().role.clone()), None, "one manager");
    // (0.13.0) automations are the machine's (tern_automate); turning one on and approving it is the person's alone
    assert!(ask(cx, "tern_automate", json!({"op": "on", "id": "x"})).unwrap_err().contains("Only the person"));
    assert!(ask(cx, "tern_automation", json!({"op": "save", "automation": {"name": "x"}})).is_err(), "the older kind is gone");
    let all = ask(cx, "tern_agents", json!({})).unwrap();
    assert!(all.contains("Opus worker") && all.contains("Automations: none yet"), "{all}");
    assert!(ask(cx, "tern_project_checks", json!({"checks": ["npm test"]})).unwrap().contains("npm test"));
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().checks.clone()), vec!["npm test".to_string()]);
    assert!(ask(cx, "tern_inbox", json!({})).unwrap().contains("empty"));
    let peek = ask(cx, "tern_session_peek", json!({"session": "Worker 1"})).unwrap();
    assert!(peek.contains("Worker 1") && peek.contains("Write the docs"), "{peek}");
    let tid = cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.title.contains("Write the docs") || t.brief.contains("Write the docs")).unwrap().id.clone());
    assert!(ask(cx, "tern_task_cancel", json!({"task": tid})).unwrap().contains("Cancelled"));
    assert!(ask(cx, "tern_session_close", json!({"session": "Opus worker"})).unwrap().contains("Closed"));
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().sessions.iter().all(|s| s.title != "Opus worker")));
    assert!(ask(cx, "tern_session_close", json!({"session": "Manager"})).is_err(), "not itself");
    // a worker closed with a task from the manager: the manager hears it, the task is not left "working"
    let t3 = cx.update(|cx| ws.update(cx, |w, cx| { let pid = w.project().unwrap().id.clone(); w.team_send(&pid, Some("s-mgr"), "s-w1", "Rename the module", "Rename x to y", None, cx) })).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| w.close_session("s-w1", cx)));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    assert_eq!(p.team.iter().find(|t| t.id == t3.id).unwrap().status, "cancelled");
    let mgr: Vec<String> = cx.read(|cx| ws.read(cx).sess("s-mgr").unwrap().convo.msgs.iter().filter_map(|m| if let crate::core::claude::Msg::User { text, .. } = m { Some(text.clone()) } else { None }).collect());
    let queued: Vec<String> = cx.read(|cx| { let s = ws.read(cx).sess("s-mgr").unwrap(); s.queue.iter().cloned().chain(s.convo.queued.iter().map(|q| q.text.clone())).collect() });
    assert!(mgr.iter().chain(queued.iter()).any(|t| t.contains("cancelled") && t.contains("Rename the module")), "the manager hears it: {mgr:?} {queued:?}");
    let _ = std::fs::remove_dir_all(&root);
}



/// Round 3: what a quit leaves behind ends as interrupted; an Inbox item gets the files its turn changed (also by shell
/// commands).
#[gpui_kit::test]
fn agents_recover_after_a_quit_and_runs_end_once(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = agents_state("auto3");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    // a task that was working when Tern quit, and one still waiting behind it
    let (t1, t2) = cx.update(|cx| ws.update(cx, |w, cx| (w.team_send(&pid, Some("s-mgr"), "s-w1", "Fix login", "Fix it", None, cx).unwrap(), w.team_send(&pid, Some("s-mgr"), "s-w1", "Add tests", "Add them", None, cx).unwrap())));
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s-w1") { s.convo.status = crate::core::session::Status::Done; } w.auto.boot = crate::core::team::now() + 1000; w.team_reconcile(cx); }));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    let a = p.team.iter().find(|t| t.id == t1.id).unwrap();
    assert_eq!(a.status, "failed"); assert!(a.report.as_deref().unwrap_or("").starts_with("Interrupted"));
    assert!(p.inbox.iter().any(|i| i.task.as_deref() == Some(t1.id.as_str()) && i.failed), "the Inbox says so");
    assert_eq!(p.team.iter().find(|t| t.id == t2.id).unwrap().status, "working", "the waiting task is handed out");
    // the files a turn changed (its checkpoint, made after the turn ended) go on its Inbox item
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.verify_task.entry("s-w1".into()).or_default().push_back(None); }));
    finish_turn(cx, h, &ws, "s-w1", "Tests added.");
    cx.update(|cx| ws.update(cx, |w, cx| w.team_checkpoint("s-w1", &root, &["tests/login_test.sh".to_string()], cx)));
    let item = cx.read(|cx| ws.read(cx).project().unwrap().inbox.iter().find(|i| i.task.as_deref() == Some(t2.id.as_str())).cloned().unwrap());
    assert!(item.files.iter().any(|f| f.ends_with("/tests/login_test.sh")), "{:?}", item.files);
    let _ = std::fs::remove_dir_all(&root);
}

/// Round 4: failing checks send the work back by themselves; a fix round that changes nothing waits in the Inbox.
#[gpui_kit::test]
fn runs_stay_stopped_and_reports_always_land(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = agents_state("auto4");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let ask = |cx: &mut TestAppContext, tool: &str, args: serde_json::Value| -> Result<String, String> {
        let mut a = args; a["_cwd"] = json!(root.clone()); a["_sid"] = json!("s-mgr");
        let t = tool.to_string();
        let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window(&t, &a, 30)));
        for _ in 0..400 { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.run_until_parked(); if th.is_finished() { break } std::thread::sleep(std::time::Duration::from_millis(10)); }
        th.join().unwrap()
    };
    // fix until the checks pass: a failing check sends the work back once
    assert!(ask(cx, "tern_project_checks", json!({"checks": ["false"], "fix_tries": 2})).unwrap().contains("up to 2"));
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let t = cx.update(|cx| ws.update(cx, |w, cx| w.team_send(&pid, Some("s-mgr"), "s-w1", "Make it pass", "Do it", None, cx))).unwrap();
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.team_touched.insert("s-w1".into(), vec![format!("{root}/a.txt")]); }));
    finish_turn(cx, h, &ws, "s-w1", "Done, I think.");
    wait_for(cx, h, "the fix task", |cx| cx.read(|cx| ws.read(cx).project().unwrap().team.iter().any(|x| x.title.starts_with("Fix the checks (1/2)"))));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    assert_eq!(p.inbox.iter().find(|i| i.task.as_deref() == Some(t.id.as_str())).unwrap().state, "sent back");
    let fix = p.team.iter().find(|x| x.title.starts_with("Fix the checks")).unwrap();
    assert!(fix.brief.contains("$ false") && fix.fix_round == 1 && fix.to == "s-w1");
    // the fix round changes nothing (the worker explains a conflict): no second try, it waits in the Inbox
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.team_touched.remove("s-w1"); }));
    finish_turn(cx, h, &ws, "s-w1", "The check and the task disagree; I changed nothing.");
    let fix_id = fix.id.clone();
    wait_for(cx, h, "the checks on the fix round", |cx| cx.read(|cx| ws.read(cx).project().unwrap().inbox.iter().any(|i| i.task.as_deref() == Some(fix_id.as_str()) && !i.checks.is_empty())));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    assert!(!p.team.iter().any(|x| x.title.starts_with("Fix the checks (2/2)")), "no second try when the first changed nothing");
    let it = p.inbox.iter().find(|i| i.task.as_deref() == Some(fix_id.as_str())).unwrap();
    assert_eq!(it.state, "new", "it waits for the user");
    assert!(it.title.contains("Make it pass") && it.files.iter().any(|f| f.ends_with("/a.txt")), "the same work goes on: {} {:?}", it.title, it.files);
    let _ = std::fs::remove_dir_all(&root);
}

/// Round 5: the report reaches the manager after Tern's checks, with their result; work that changed nothing is not
/// checked (its report goes at once, never sent back); a follow-up carries on the first item (title, files).
#[gpui_kit::test]
fn reports_come_checked_and_follow_ups_carry_on(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = agents_state("verify");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let mgr_msgs = |cx: &mut TestAppContext| -> Vec<String> { cx.read(|cx| { let s = ws.read(cx).sess("s-mgr").unwrap(); s.convo.msgs.iter().filter_map(|m| if let crate::core::claude::Msg::User { text, .. } = m { Some(text.clone()) } else { None }).chain(s.convo.queued.iter().map(|q| q.text.clone())).chain(s.queue.iter().cloned()).collect() }) };
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { p.checks = vec!["true".into()]; p.checks_fix = 2; } }));
    // a review that changed nothing: not checked, its report goes at once, nothing sent back
    let t1 = cx.update(|cx| ws.update(cx, |w, cx| w.team_send(&pid, Some("s-mgr"), "s-w1", "Review login", "Look at it", None, cx))).unwrap();
    finish_turn(cx, h, &ws, "s-w1", "Looks fine.");
    let item = cx.read(|cx| ws.read(cx).project().unwrap().inbox.iter().find(|i| i.task.as_deref() == Some(t1.id.as_str())).cloned().unwrap());
    assert!(item.checks.is_empty() && item.hold.is_none(), "not checked, not held");
    assert!(mgr_msgs(cx).iter().any(|m| m.contains("Looks fine.") && m.contains("Tern's checks: not run (no files changed)")), "the report went at once, saying why nothing was checked");
    finish_turn(cx, h, &ws, "s-mgr", "ok");
    // work that changed a file: the report waits for the checks and says they pass
    let t2 = cx.update(|cx| ws.update(cx, |w, cx| w.team_send(&pid, Some("s-mgr"), "s-w1", "Fix login", "Fix it", None, cx))).unwrap();
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.team_touched.insert("s-w1".into(), vec![format!("{root}/login.ts")]); }));
    finish_turn(cx, h, &ws, "s-w1", "Fixed the login.");
    wait_for(cx, h, "the checked report", |cx| mgr_msgs(cx).iter().any(|m| m.contains("Fixed the login.") && m.contains("Tern's checks: all pass")));
    // send back: the follow-up's item has the first title and its files plus the new ones
    let first = cx.read(|cx| ws.read(cx).project().unwrap().inbox.iter().find(|i| i.task.as_deref() == Some(t2.id.as_str())).cloned().unwrap());
    cx.update(|cx| ws.update(cx, |w, cx| w.inbox_send_back(&first.id, "Also the logout", cx)));
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.team_touched.insert("s-w1".into(), vec![format!("{root}/logout.ts")]); }));
    finish_turn(cx, h, &ws, "s-w1", "Logout too.");
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    let follow = p.inbox.iter().find(|i| i.summary.contains("Logout too.")).unwrap();
    assert_eq!(follow.title, first.title, "the same work goes on");
    assert!(follow.files.iter().any(|f| f.ends_with("/login.ts")) && follow.files.iter().any(|f| f.ends_with("/logout.ts")), "{:?}", follow.files);
    assert!(follow.asked.contains("Fix it") && follow.asked.contains("Also the logout"), "{}", follow.asked);
    let _ = std::fs::remove_dir_all(&root);
}


/// 0.5.10: a pull request from the Inbox is watched — its CI shows on the item, a failure brings it back to the Inbox
/// (or, when the project fixes CI by itself, goes back to the worker with the log, and the checked fix is pushed);
/// merged marks the work done.
#[gpui_kit::test]
fn pull_requests_ci_is_watched_and_fixed(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = agents_state("prci");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let url = "https://github.com/o/r/pull/7";
    std::fs::create_dir_all(format!("{root}/.wt")).unwrap();
    cx.update(|cx| ws.update(cx, |w, _| {
        if let Some(s) = w.sess_mut("s-w1") { s.wt = Some(crate::core::store::Worktree { path: format!("{root}/.wt"), branch: "tern/w1".into(), base: "main".into(), base_sha: String::new(), merged: false }); }
        if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { p.checks = vec!["true".into()]; }
    }));
    let t1 = cx.update(|cx| ws.update(cx, |w, cx| w.team_send(&pid, Some("s-mgr"), "s-w1", "Fix login", "Fix it", None, cx))).unwrap();
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.team_touched.insert("s-w1".into(), vec![format!("{root}/login.ts")]); }));
    finish_turn(cx, h, &ws, "s-w1", "Fixed the login.");
    let item = |cx: &mut TestAppContext, task: &str| cx.read(|cx| ws.read(cx).project().unwrap().inbox.iter().find(|i| i.task.as_deref() == Some(task)).cloned().unwrap());
    wait_for(cx, h, "checked", |cx| !item(cx, &t1.id).checks.is_empty());
    let iid = item(cx, &t1.id).id;
    cx.update(|cx| ws.update(cx, |w, _| { for p in w.saved.projects.iter_mut() { if let Some(x) = p.inbox.iter_mut().find(|x| x.id == iid) { x.pr = Some(url.into()); x.state = "pull request".into(); } } }));
    // CI runs, then fails: the item shows it and comes back to the Inbox (Tern does not fix CI by itself unless asked)
    cx.update(|cx| ws.update(cx, |w, cx| w.pr_apply(url, "running", "", cx)));
    assert_eq!(item(cx, &t1.id).pr_ci, "running");
    cx.update(|cx| ws.update(cx, |w, cx| w.pr_apply(url, "failing", "test, lint", cx)));
    let x = item(cx, &t1.id);
    assert_eq!((x.pr_ci.as_str(), x.pr_note.as_str(), x.state.as_str()), ("failing", "test, lint", "new"), "back in the Inbox to look at");
    frame(cx, h);
    // Fix CI: a new task to the worker carrying the log, marked as fixing that pull request
    cx.update(|cx| ws.update(cx, |w, cx| w.inbox_fix_ci(&iid, None, cx)));
    wait_for(cx, h, "the CI fix task", |cx| cx.read(|cx| ws.read(cx).project().unwrap().team.iter().any(|t| t.ci.as_deref() == Some(url))));
    let fix = cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.ci.as_deref() == Some(url)).cloned().unwrap());
    assert!(fix.brief.contains("CI fails on your pull request") && fix.brief.contains("test, lint"), "{}", fix.brief);
    assert_eq!(fix.parent.as_deref(), Some(t1.id.as_str()));
    // the fix's report: an item of the same pull request, which a push sends (by itself when the project fixes CI)
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { p.ci_fix = 2; } w.chat.team_touched.insert("s-w1".into(), vec![format!("{root}/login.ts")]); }));
    finish_turn(cx, h, &ws, "s-w1", "Fixed the test.");
    wait_for(cx, h, "the fix checked", |cx| !item(cx, &fix.id).checks.is_empty());
    let f = item(cx, &fix.id);
    assert_eq!(f.pr.as_deref(), Some(url), "the follow-up keeps its pull request");
    cx.update(|cx| ws.update(cx, |w, cx| w.pr_watch(false, cx)));
    let f = item(cx, &fix.id);
    assert!(cx.read(|cx| ws.read(cx).auto.pushed.contains(&f.id)), "the checked fix is pushed by itself: {} {} {:?} {:?} {}", f.state, f.failed, f.hold, f.checks, f.pr_ci);
    // a new failure while no fix is on its way goes back by itself, counted against the tries
    cx.update(|cx| ws.update(cx, |w, cx| { for p in w.saved.projects.iter_mut() { for t in p.team.iter_mut() { if t.ci.is_some() { t.status = "done".into(); } } } w.pr_apply(url, "running", "", cx); w.pr_apply(url, "failing", "test", cx); }));
    wait_for(cx, h, "the second fix", |cx| cx.read(|cx| ws.read(cx).project().unwrap().team.iter().filter(|t| t.ci.as_deref() == Some(url)).count() == 2));
    // tries used up: it stays in the Inbox for the user
    cx.update(|cx| ws.update(cx, |w, cx| { for p in w.saved.projects.iter_mut() { for t in p.team.iter_mut() { if t.ci.is_some() { t.status = "done".into(); } } } w.pr_apply(url, "running", "", cx); w.pr_apply(url, "failing", "test", cx); }));
    frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().filter(|t| t.ci.as_deref() == Some(url)).count()), 2, "no third try");
    // merged: every item of it is done
    cx.update(|cx| ws.update(cx, |w, cx| w.pr_apply(url, "merged", "", cx)));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    assert!(p.inbox.iter().filter(|i| i.pr.as_deref() == Some(url)).all(|i| i.pr_ci == "merged" && matches!(i.state.as_str(), "merged" | "sent back")), "{:?}", p.inbox.iter().map(|i| (i.state.clone(), i.pr_ci.clone())).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&root);
}

/// Round 6: two tasks for one worker — the first's report is still checked and released when the checkpoint comes in
/// after the second started; Stop ends a task as stopped (no checks, no fix round, the next one waits); a task whose
/// session died is ended by the sweep; a hanging check can be stopped.
#[gpui_kit::test]
fn every_turn_end_finishes_its_task(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = agents_state("turnend");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let mgr_msgs = |cx: &mut TestAppContext| -> Vec<String> { cx.read(|cx| { let s = ws.read(cx).sess("s-mgr").unwrap(); s.convo.msgs.iter().filter_map(|m| if let crate::core::claude::Msg::User { text, .. } = m { Some(text.clone()) } else { None }).chain(s.convo.queued.iter().map(|q| q.text.clone())).chain(s.queue.iter().cloned()).collect() }) };
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { p.checks = vec!["true".into()]; p.checks_fix = 2; } }));
    let (t1, t2) = cx.update(|cx| ws.update(cx, |w, cx| (w.team_send(&pid, Some("s-mgr"), "s-w1", "One", "first", None, cx).unwrap(), w.team_send(&pid, Some("s-mgr"), "s-w1", "Two", "second", None, cx).unwrap())));
    // the turn of task One ends while its checkpoint is still being made; task Two starts at once
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.verify_task.entry("s-w1".into()).or_default().push_back(None); }));
    finish_turn(cx, h, &ws, "s-w1", "Did one.");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t2.id).unwrap().status.clone()), "working", "Two started");
    // the checkpoint comes in now (a shell command changed a file): One's item gets it, the checks run, the report goes
    cx.update(|cx| ws.update(cx, |w, cx| w.team_checkpoint("s-w1", &root, &["one.txt".to_string()], cx)));
    wait_for(cx, h, "One's checked report", |cx| mgr_msgs(cx).iter().any(|m| m.contains("Did one.") && m.contains("Tern's checks: all pass")));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    assert!(p.inbox.iter().find(|i| i.task.as_deref() == Some(t1.id.as_str())).unwrap().files.iter().any(|f| f.ends_with("/one.txt")));
    // Stop on task Two: stopped, the manager hears it, nothing checked or sent back; a third task waits
    let t3 = cx.update(|cx| ws.update(cx, |w, cx| w.team_send(&pid, Some("s-mgr"), "s-w1", "Three", "third", None, cx))).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s-w1") { s.convo.status = crate::core::session::Status::Done; } w.team_turn_end_ex("s-w1", false, true, cx); }));
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t2.id).unwrap().status.clone()), "working", "a moment to steer it on");
    cx.update(|cx| ws.update(cx, |w, cx| { w.auto.reconciled = true; w.auto_tick(cx); w.auto_tick(cx); }));
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t2.id).unwrap().status.clone()), "working", "after the user's Stop there is longer to type a correction");
    cx.update(|cx| ws.update(cx, |w, cx| { w.auto_tick(cx); w.auto_tick(cx); }));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    assert_eq!(p.team.iter().find(|t| t.id == t2.id).unwrap().status, "stopped");
    assert_eq!(p.team.iter().find(|t| t.id == t3.id).unwrap().status, "sent", "the user stopped this worker: Three waits");
    assert!(!p.team.iter().any(|t| t.title.starts_with("Fix the checks")), "no fix round on stopped work");
    assert!(mgr_msgs(cx).iter().any(|m| m.contains("Two") && m.contains("stopped")), "the manager hears it");
    // Stop, then a correction: the same task goes on (steering), and ends normally
    let t4 = cx.update(|cx| ws.update(cx, |w, cx| { w.team_deliver("s-w1", cx); w.project().unwrap().team.iter().find(|t| t.id == t3.id).cloned().unwrap() }));
    assert_eq!(t4.status, "working"); cx.run_until_parked();
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s-w1") { s.convo.status = crate::core::session::Status::Done; } w.team_turn_end_ex("s-w1", false, true, cx); w.send("Do it in c.txt instead".into(), Some("s-w1".into()), vec![], cx); w.auto_tick(cx); w.auto_tick(cx); }));
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t3.id).unwrap().status.clone()), "working", "steered: still its task");
    finish_turn(cx, h, &ws, "s-w1", "Used c.txt.");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t3.id).unwrap().status.clone()), "done");
    // a session that died with a task working: the sweep ends it at its second look, and its next task starts
    let (t5, t6) = cx.update(|cx| ws.update(cx, |w, cx| (w.team_send(&pid, Some("s-mgr"), "s-w1", "Five", "fifth", None, cx).unwrap(), w.team_send(&pid, Some("s-mgr"), "s-w1", "Six", "sixth", None, cx).unwrap())));
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(s) = w.sess_mut("s-w1") { s.convo.status = crate::core::session::Status::Error; } }));
    cx.update(|cx| ws.update(cx, |w, cx| w.auto_tick(cx)));
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t5.id).unwrap().status.clone()), "working", "one look is not enough");
    cx.update(|cx| ws.update(cx, |w, cx| w.auto_tick(cx)));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    assert_eq!(p.team.iter().find(|t| t.id == t5.id).unwrap().status, "stopped", "the second ends it");
    assert_eq!(p.team.iter().find(|t| t.id == t6.id).unwrap().status, "working", "and its next task starts (it was not the user who stopped it)");
    finish_turn(cx, h, &ws, "s-w1", "Six done.");
    // the user stops a worker; a report from Tern then wakes it: the stopped task stays stopped (not "done")
    let t7 = cx.update(|cx| ws.update(cx, |w, cx| w.team_send(&pid, Some("s-mgr"), "s-w1", "Seven", "seventh", None, cx))).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s-w1") { s.convo.status = crate::core::session::Status::Done; } w.team_turn_end_ex("s-w1", false, true, cx); w.send(format!("{}Helper · sub (task tx)\n\nDone.", crate::core::team::REPORT_MARK), Some("s-w1".into()), vec![], cx); }));
    finish_turn(cx, h, &ws, "s-w1", "Noted the helper's report.");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t7.id).unwrap().status.clone()), "stopped", "Tern's report is not the user's correction");
    // Stop, then the task is cancelled while the worker is idle: the next task it gets finishes as done (not "stopped")
    let (t8, t9) = cx.update(|cx| ws.update(cx, |w, cx| (w.team_send(&pid, Some("s-mgr"), "s-w1", "Eight", "eighth", None, cx).unwrap(), w.team_send(&pid, Some("s-mgr"), "s-w1", "Nine", "ninth", None, cx).unwrap())));
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s-w1") { s.convo.status = crate::core::session::Status::Done; } w.team_turn_end_ex("s-w1", false, true, cx); w.team_cancel_by("s-w1", Some(&t8.id), "Cancelled", Some("s-mgr"), cx); }));
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t9.id).unwrap().status.clone()), "working", "the next task was handed out");
    finish_turn(cx, h, &ws, "s-w1", "Nine done.");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().team.iter().find(|t| t.id == t9.id).unwrap().status.clone()), "done", "the old Stop does not carry over to a new task");
    // a check that hangs is stopped
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { p.checks = vec!["sleep 60".into()]; p.checks_fix = 0; } }));
    let iid = cx.read(|cx| ws.read(cx).project().unwrap().inbox.iter().find(|i| i.task.as_deref() == Some(t1.id.as_str())).unwrap().id.clone());
    cx.update(|cx| ws.update(cx, |w, cx| w.inbox_run_checks(&pid, &iid, cx)));
    std::thread::sleep(std::time::Duration::from_millis(300));
    crate::ui::team::stop_checks(&iid);
    let t0 = std::time::Instant::now();
    wait_for(cx, h, "the stopped check", |cx| cx.read(|cx| ws.read(cx).project().unwrap().inbox.iter().find(|i| i.id == iid).is_some_and(|i| i.checks.first().is_some_and(|c| !c.1))));
    assert!(t0.elapsed().as_secs() < 30, "it did not wait for sleep 60");
    assert!(!cx.read(|cx| ws.read(cx).project().unwrap().team.iter().any(|t| t.title.starts_with("Fix the checks"))), "a stopped check never starts a fix round");
    // two turns end before the first one's checkpoint comes in: each checkpoint goes to its own task
    let (ta, tb) = cx.update(|cx| ws.update(cx, |w, cx| (w.team_send(&pid, Some("s-mgr"), "s-w1", "A", "a", None, cx).unwrap(), w.team_send(&pid, Some("s-mgr"), "s-w1", "B", "b", None, cx).unwrap())));
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.verify_task.entry("s-w1".into()).or_default().push_back(None); }));
    finish_turn(cx, h, &ws, "s-w1", "A done.");
    cx.update(|cx| ws.update(cx, |w, _| { w.chat.verify_task.entry("s-w1".into()).or_default().push_back(None); }));
    finish_turn(cx, h, &ws, "s-w1", "B done.");
    cx.update(|cx| ws.update(cx, |w, cx| { w.team_checkpoint("s-w1", &root, &["a.txt".to_string()], cx); w.team_checkpoint("s-w1", &root, &["b.txt".to_string()], cx); }));
    let p = cx.read(|cx| ws.read(cx).project().unwrap().clone());
    let fa = p.team.iter().find(|t| t.id == ta.id).unwrap().files.clone(); let fb = p.team.iter().find(|t| t.id == tb.id).unwrap().files.clone();
    assert!(fa.iter().any(|f| f.ends_with("/a.txt")) && !fa.iter().any(|f| f.ends_with("/b.txt")), "{fa:?}");
    assert!(fb.iter().any(|f| f.ends_with("/b.txt")) && !fb.iter().any(|f| f.ends_with("/a.txt")), "{fb:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// 0.5.11: files made, changed, renamed or removed outside Tern (Finder, a terminal, git) show by themselves: the tree,
/// open files (unsaved edits are kept and the file says it changed on disk; a deleted one says so), and Reload All from
/// Disk reads everything again.
#[gpui_kit::test]
fn the_tree_and_open_files_follow_changes_made_outside_tern(cx: &mut TestAppContext) {
    // wait_for reads the remote queue: one test at a time with the remote tests
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("tern-uitest-fs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(dir.join("sub")).unwrap();
    let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
    std::fs::write(format!("{root}/a.ts"), "one\n").unwrap(); std::fs::write(format!("{root}/b.ts"), "bee\n").unwrap();
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!(root); st["projects"][0]["expanded"] = json!({format!("{root}/sub"): true});
    st["projects"][0]["tabs"] = json!([{"path": format!("{root}/a.ts")}, {"path": format!("{root}/b.ts")}]); st["projects"][0]["active"] = json!(format!("{root}/a.ts"));
    st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).tree.watched.clone()) == Some(root.clone()), "the project is watched");
    let shows = |cx: &mut TestAppContext, p: &str| cx.read(|cx| ws.read(cx).files_rows().iter().any(|r| r.path == p));
    let flush = |cx: &mut TestAppContext| { cx.update(|cx| ws.update(cx, |w, cx| w.fs_flush(cx))); frame(cx, h); };
    // made in Finder or a terminal: in the tree, in the root and in an open folder
    std::fs::write(format!("{root}/new.ts"), "x").unwrap(); std::fs::write(format!("{root}/sub/inner.ts"), "x").unwrap();
    wait_for(cx, h, "new files in the tree", |cx| { flush(cx); shows(cx, &format!("{root}/new.ts")) && shows(cx, &format!("{root}/sub/inner.ts")) });
    // renamed and removed
    std::fs::rename(format!("{root}/new.ts"), format!("{root}/renamed.ts")).unwrap(); std::fs::remove_file(format!("{root}/sub/inner.ts")).unwrap();
    wait_for(cx, h, "the rename and the removal", |cx| { flush(cx); shows(cx, &format!("{root}/renamed.ts")) && !shows(cx, &format!("{root}/new.ts")) && !shows(cx, &format!("{root}/sub/inner.ts")) });
    // a folder removed: it leaves the tree
    std::fs::remove_dir_all(format!("{root}/sub")).unwrap();
    wait_for(cx, h, "the folder gone", |cx| { flush(cx); !shows(cx, &format!("{root}/sub")) && !cx.read(|cx| ws.read(cx).tree.dirs.contains_key(&format!("{root}/sub"))) });
    // an open file with no edits reloads; one with unsaved edits keeps them and says it changed on disk
    let (b, a0) = (format!("{root}/b.ts"), format!("{root}/a.ts"));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&b, window, cx); w.open_file(&a0, window, cx); })).unwrap(); frame(cx, h);
    std::fs::write(format!("{root}/b.ts"), "bee two\n").unwrap();
    wait_for(cx, h, "the clean file reloaded", |cx| { flush(cx); ed(cx, &ws, &format!("{root}/b.ts")) == "bee two\n" });
    let a = format!("{root}/a.ts");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&a].state.clone(); s.update(cx, |x, cx| x.set_value("mine\n".to_string(), window, cx)); }).unwrap();
    std::fs::write(&a, "theirs\n").unwrap();
    wait_for(cx, h, "the changed-on-disk bar", |cx| { flush(cx); cx.read(|cx| ws.read(cx).editors.changed.contains(&a)) });
    assert_eq!(ed(cx, &ws, &a), "mine\n", "unsaved edits are kept");
    click(cx, h, "disk-load");
    assert_eq!(ed(cx, &ws, &a), "theirs\n", "Load Disk Version");
    assert!(!cx.read(|cx| ws.read(cx).editors.changed.contains(&a)));
    // deleted while open: the tab says so; saving puts it back
    std::fs::remove_file(&a).unwrap();
    wait_for(cx, h, "the deleted bar", |cx| { flush(cx); cx.read(|cx| ws.read(cx).editors.gone.contains(&a)) });
    cx.update(|cx| ws.update(cx, |w, cx| { let _ = w.editors.save(&a, cx); cx.notify(); }));
    assert!(std::path::Path::new(&a).exists() && !cx.read(|cx| ws.read(cx).editors.gone.contains(&a)), "saved back");
    // not watched (as on an older Mac): Reload All from Disk (⌥⌘Y) and coming back to Tern read it all again
    cx.update(|cx| ws.update(cx, |w, _| { w.tree.watched.take(); for (r, _) in w.tree.watched_all.drain() { crate::core::fswatch::unwatch(&r); } }));
    std::fs::write(format!("{root}/later.ts"), "x").unwrap();
    frame(cx, h);
    assert!(!shows(cx, &format!("{root}/later.ts")));
    press(cx, h, "cmd-alt-y");
    assert!(shows(cx, &format!("{root}/later.ts")), "Reload All from Disk");
    std::fs::write(format!("{root}/again.ts"), "x").unwrap();
    click(cx, h, "tree-reload");
    assert!(shows(cx, &format!("{root}/again.ts")), "the tree's reload button");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 0.5.12: ideas are general and the user's own (kept by Claude, shared in the project or not); (0.13.0) New automation
/// is one page of words, ideas and examples, with no form.
#[gpui_kit::test]
fn ideas_are_kept_and_new_automation_is_one_page(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = agents_state("ideas");
    let _ = std::fs::remove_file(crate::core::automation::ideas_file(&root));
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let ask = |cx: &mut TestAppContext, tool: &str, args: serde_json::Value| -> Result<String, String> {
        let mut a = args; a["_cwd"] = json!(root.clone()); a["_sid"] = json!("s-mgr");
        let t = tool.to_string();
        let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window(&t, &a, 30)));
        for _ in 0..1500 { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); if th.is_finished() { break } std::thread::sleep(std::time::Duration::from_millis(10)) }
        th.join().unwrap()
    };
    // Claude keeps ideas for the user: one private, one shared with the team in the project
    assert!(ask(cx, "tern_automate", json!({"op": "save_idea", "title": "Morning summary", "words": "Every weekday at 9:00, summarize yesterday's commits into the Inbox."})).is_ok());
    let r = ask(cx, "tern_automate", json!({"op": "save_idea", "title": "Lint on push", "words": "When files under src/ change, run the linter and report problems.", "share": true})).unwrap();
    assert!(r.contains(".tern/automation-ideas.json"), "{r}");
    assert!(std::fs::read_to_string(crate::core::automation::ideas_file(&root)).unwrap().contains("Lint on push"));
    let list = ask(cx, "tern_automate", json!({"op": "ideas"})).unwrap();
    assert!(list.contains("Morning summary") && list.contains("shared in the project") && list.contains("Flaky test hunt"), "{list}");
    assert!(ask(cx, "tern_automate", json!({"op": "save_idea", "title": "", "words": "x"})).is_err());
    // the New automation page shows them; × removes one
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.page = crate::ui::agents::Page::New; w.open_agents(cx); }));
    frame(cx, h); frame(cx, h);
    let drawn = crate::ui::kit::PROBES.with(|p| p.borrow().keys().cloned().collect::<Vec<_>>());
    assert!(drawn.iter().any(|k| k == "au-my-1") && drawn.iter().any(|k| k == "au-ideas-me"), "{drawn:?}");
    click(cx, h, "au-my-x-0");
    assert!(!cx.read(|cx| ws.read(cx).saved.ideas.iter().any(|i| i.title == "Morning summary")), "removed");
    assert!(ask(cx, "tern_automate", json!({"op": "delete_idea", "idea": "Lint on push"})).is_ok());
    assert!(!std::fs::read_to_string(crate::core::automation::ideas_file(&root)).unwrap().contains("Lint on push"));
    // (0.13.0) New automation is one page: the words, Set it up, Ideas with Suggest more, Examples; no form
    assert!(drawn.iter().any(|k| k == "au-build") && drawn.iter().any(|k| k == "au-tpl-0") && !drawn.iter().any(|k| k == "au-steps"), "{drawn:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// 0.6.0: a save to another machine that was refused because the file changed there meanwhile (Claude worked on it
/// while the laptop was away) overwrites nothing and asks: Load Their Version or Keep Mine.
#[gpui_kit::test]
fn a_save_that_would_overwrite_the_servers_change_asks(cx: &mut TestAppContext) {
    let path = "tern://0000000000000000000000000000000000000000000000000000000000000000/srv/app/main.py".to_string();
    let mut st = state(json!([]), json!({}));
    st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| {
        w.editors.open_text(&path, "mine\n".into(), window, cx, |_: &mut Workspace, _: &str, _| {});
        if let Some(p) = w.project_mut() { p.tabs.push(crate::core::store::Tab { path: path.clone(), ..Default::default() }); p.active = Some(path.clone()); }
        w.on_remote(crate::core::remote::RemoteUi::Saved { path: path.clone(), err: Some("conflict".into()), text: "mine\n".into() }, window, cx);
    })).unwrap();
    frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).editors.changed.contains(&path)));
    let drawn = crate::ui::kit::PROBES.with(|p| p.borrow().keys().cloned().collect::<Vec<_>>());
    assert!(drawn.iter().any(|k| k == "disk-load") && drawn.iter().any(|k| k == "disk-keep"), "{drawn:?}");
    // Load Their Version: the other machine's text replaces the editor's when it comes
    click(cx, h, "disk-load");
    assert!(cx.read(|cx| ws.read(cx).remote.take_theirs.contains(&path)));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_remote(crate::core::remote::RemoteUi::File { path: path.clone(), text: Ok("theirs\n".into()) }, window, cx))).unwrap();
    frame(cx, h);
    assert_eq!(ed(cx, &ws, &path), "theirs\n");
    assert!(!cx.read(|cx| ws.read(cx).editors.changed.contains(&path)), "the question is answered");
}

/// 0.6.0 review finding 2: while the question "Load Their Version / Keep Mine" is open, the editor must keep my text.
/// It does not: ⌘S marks the text as saved at once (Editors::save), before the other machine answers, so after the
/// refusal the editor counts as clean. Open files of another machine are read again in the background (every change
/// it reports, polled every 2 s: after a conflict there always is one; and coming back to Tern), and a clean editor
/// takes what was read: my version is replaced by theirs with the bar still showing, and "Keep Mine" then writes
/// their text. The save that was refused is gone from the waiting saves too, so the text exists nowhere any more.
/// Fix: on a conflict make the editor's text unsaved again (or let reload_text skip files with an open question).
#[gpui_kit::test]
fn the_question_after_a_refused_save_keeps_my_text(cx: &mut TestAppContext) {
    let path = "tern://0000000000000000000000000000000000000000000000000000000000000000/srv/app/main.py".to_string();
    let mut st = state(json!([]), json!({}));
    st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| {
        // as it is after ⌘S: the editor's text is "mine" and counts as saved
        w.editors.open_text(&path, "mine\n".into(), window, cx, |_: &mut Workspace, _: &str, _| {});
        if let Some(p) = w.project_mut() { p.tabs.push(crate::core::store::Tab { path: path.clone(), ..Default::default() }); p.active = Some(path.clone()); }
        w.on_remote(crate::core::remote::RemoteUi::Saved { path: path.clone(), err: Some("conflict".into()), text: "mine\n".into() }, window, cx);
    })).unwrap();
    frame(cx, h);
    assert!(drawn("disk-load") && drawn("disk-keep"), "the question is asked");
    assert!(cx.read(|cx| !ws.read(cx).editors.is_dirty(&path, cx)), "(the editor counts as saved: this is why the next read replaces it)");
    // the background read of open files (shell.rs asks for every remote file that is not dirty) comes back
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_remote(crate::core::remote::RemoteUi::File { path: path.clone(), text: Ok("theirs\n".into()) }, window, cx))).unwrap();
    frame(cx, h);
    assert_eq!(ed(cx, &ws, &path), "mine\n", "my text was replaced before I chose");
    assert!(drawn("disk-keep") && cx.read(|cx| ws.read(cx).editors.changed.contains(&path)), "the question is still open");
}

/// 0.6.0 review finding 2, the whole way with a real other machine (the plan's sequence, review 2.3): a file of
/// another machine is open; the link goes away; I edit and press ⌘S (the save waits); Claude changes the file there;
/// the link comes back. The waiting save is refused and the question shows (good), and then the editor reads the file
/// again, as it does for every open file when Tern comes back, and shows Claude's text: my edits are in no editor, in
/// no waiting save and on no disk. "Keep Mine" has nothing of mine left to keep.
#[gpui_kit::test]
fn a_save_made_while_away_is_still_mine_to_keep_when_it_is_refused(cx: &mut TestAppContext) {
    use crate::core::remote;
    let _g = remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = remote::testkit::home("uioff", "/usr/bin/false");
    let d = home.dir.join("proj"); std::fs::create_dir_all(&d).unwrap();
    let f = d.join("app.txt"); std::fs::write(&f, "v1\n").unwrap();
    let root = remote::join(&home.id, &d.to_string_lossy());
    let path = format!("{root}/app.txt");
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!(root);
    st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&path, window, cx))).unwrap();
    wait_for(cx, h, "the file of the other machine opened", |cx| cx.read(|cx| ws.read(cx).editors.docs.contains_key(&path)));
    assert_eq!(ed(cx, &ws, &path), "v1\n");
    // the lid closes; I edit and save
    remote::disconnect(&home.id);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| {
        let st = w.editors.docs[&path].state.clone();
        st.update(cx, |s, cx| s.set_value("mine, written on the train\n", window, cx));
        if let Some(p) = w.project_mut() { p.active = Some(path.clone()); }
        w.save_active(cx);
    })).unwrap();
    assert_eq!(remote::pending_saves(&home.id), 1, "the save waits");
    // Claude works there overnight; the lid opens
    std::fs::write(&f, "Claude's, written overnight\n").unwrap();
    remote::reconnect(&home.id);
    wait_for(cx, h, "the waiting save was refused and the question shows", |cx| cx.read(|cx| ws.read(cx).editors.changed.contains(&path)));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "Claude's, written overnight\n", "nothing was overwritten there");
    // back in Tern: every open file is read again (the same happens by itself: window to the front, the 2 s look at
    // what changed there, File → Reload All from Disk)
    cx.update(|cx| ws.update(cx, |w, cx| w.fs_resync(cx)));
    for _ in 0..40 {
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); frame(cx, h);
        if ed(cx, &ws, &path) != "mine, written on the train\n" { break }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let (shown, waiting) = (ed(cx, &ws, &path), remote::pending_saves(&home.id));
    remote::drop_link(&home.id); let _ = remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
    assert_eq!(shown, "mine, written on the train\n", "the editor no longer has my text ({waiting} waiting saves hold it): it is lost");
}

/// Files that are not text: a song opens on a card (Quick Look, Open with Default App, Reveal in Finder), a picture in
/// Tern's image view, a known non-text name with text inside can still be opened as text; the tree's badges say the kind.
#[gpui_kit::test]
fn files_that_are_not_text_open_on_a_card_or_as_a_picture(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("tern-uitest-ft-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
    let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
    std::fs::write(format!("{root}/song.mp3"), b"ID3\x04\x00\x00\x00\x00\x00\x00\xff\xfb").unwrap();
    // a 1×1 PNG
    std::fs::write(format!("{root}/dot.png"), [137u8, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 15, 4, 0, 9, 251, 3, 253, 227, 85, 242, 156, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130]).unwrap();
    std::fs::write(format!("{root}/numbers.dat"), "1 2 3\n").unwrap();
    std::fs::write(format!("{root}/blob"), b"\x00\x01\x02").unwrap();
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!(root); st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st); frame(cx, h);
    let open_it = |cx: &mut TestAppContext, p: &str| { let p = p.to_string(); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&p, window, cx))).unwrap(); frame(cx, h); };
    let drawn = || crate::ui::kit::PROBES.with(|p| p.borrow().keys().cloned().collect::<Vec<_>>());
    // a song: the card, never the text editor
    open_it(cx, &format!("{root}/song.mp3"));
    assert!(!cx.read(|cx| ws.read(cx).editors.docs.contains_key(&format!("{root}/song.mp3"))), "not opened as text");
    let d = drawn();
    assert!(d.iter().any(|k| k == "fv-card") && d.iter().any(|k| k == "fv-ql") && d.iter().any(|k| k == "fv-open") && d.iter().any(|k| k == "fv-reveal") && !d.iter().any(|k| k == "fv-text"), "{d:?}");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(format!("{root}/song.mp3")), "it has its own tab");
    // the card's buttons run what Finder would (recorded in tests: no window may open here)
    crate::ui::viewer::RAN.lock().unwrap().clear();
    click(cx, h, "fv-ql"); click(cx, h, "fv-reveal"); click(cx, h, "fv-open");
    for _ in 0..50 { if crate::ui::viewer::RAN.lock().unwrap().len() >= 3 { break } cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(20)); }
    let ran = crate::ui::viewer::RAN.lock().unwrap().clone();
    let song = format!("{root}/song.mp3");
    assert!(ran.contains(&format!("qlmanage -p {song}")) && ran.contains(&format!("open -R {song}")) && ran.contains(&format!("open {song}")), "{ran:?}");
    // a picture: Tern's image view
    open_it(cx, &format!("{root}/dot.png"));
    assert!(drawn().iter().any(|k| k == "fv-image"));
    // a file with no extension and binary content: the card; a .dat with text inside can be opened as text
    open_it(cx, &format!("{root}/blob"));
    assert!(drawn().iter().any(|k| k == "fv-card"));
    open_it(cx, &format!("{root}/numbers.dat"));
    click(cx, h, "fv-text");
    assert_eq!(ed(cx, &ws, &format!("{root}/numbers.dat")), "1 2 3\n");
    // closing the card's tab forgets it
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&format!("{root}/song.mp3"), cx)));
    assert!(!cx.read(|cx| ws.read(cx).editors.views.contains_key(&format!("{root}/song.mp3"))));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Review of "Tern knows about 450 kinds of files" (plans/review-filetypes.md). The tests marked #[ignore] fail
// ---- today: each one is a bug of that review; take the #[ignore] away with the fix. Run them with
// ---- `cargo test ftr_ -- --ignored`. None of them presses Quick Look, Open with Default App or Reveal in Finder
// ---- (they would open windows on the Mac that runs the tests).
const FTR_PNG_1: [u8; 70] = [137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130];
const FTR_PNG_2: [u8; 74] = [137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2, 8, 6, 0, 0, 0, 114, 182, 13, 36, 0, 0, 0, 17, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 132, 25, 96, 12, 0, 71, 202, 7, 249, 103, 89, 110, 183, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130];
fn ftr_root(name: &str) -> (serde_json::Value, String) {
    let dir = std::env::temp_dir().join(format!("tern-uitest-ftr-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
    let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
    std::fs::write(format!("{root}/song.mp3"), b"ID3\x04\x00\x00\x00\x00\x00\x00\xff\xfb").unwrap();
    std::fs::write(format!("{root}/dot.png"), FTR_PNG_1).unwrap();
    std::fs::write(format!("{root}/logo.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"><rect width=\"8\" height=\"8\"/></svg>\n").unwrap();
    std::fs::write(format!("{root}/numbers.dat"), "1 2 3\n").unwrap();
    std::fs::write(format!("{root}/a.txt"), "plain\n").unwrap();
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!(root); st["layout"]["claudeOpen"] = json!(false);
    (st, root)
}
fn ftr_open(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, p: &str) { let p = p.to_string(); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&p, window, cx))).unwrap(); frame(cx, h); }
/// What this frame draws (the probes of earlier frames are forgotten first).
fn ftr_drawn(cx: &mut TestAppContext, h: AnyWindowHandle) -> Vec<String> { clear_probes(); frame(cx, h); crate::ui::kit::PROBES.with(|p| p.borrow().keys().cloned().collect()) }
fn ftr_has(d: &[String], k: &str) -> bool { d.iter().any(|x| x == k) }
fn ftr_active(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> { cx.read(|cx| ws.read(cx).project().unwrap().active.clone()) }
fn ftr_picture(cx: &mut TestAppContext, h: AnyWindowHandle, path: &str) -> Option<Result<(i32, i32), String>> {
    let src = gpui_kit::Resource::Path(std::sync::Arc::from(std::path::Path::new(path)));
    for _ in 0..50 { frame(cx, h); if let Some(r) = cx.update(|cx| cx.fetch_asset::<gpui_kit::ImgResourceLoader>(&src)) { return Some(r.map(|i| { let s = i.size(0); (s.width.0, s.height.0) }).map_err(|e| e.to_string())) } std::thread::sleep(std::time::Duration::from_millis(20)); }
    None
}

/// Covered and fine: a card or picture tab works with Back / Forward, next / previous tab, ⌘W and "close the others",
/// and each frame draws the right thing (the first test of the feature never forgot the probes of earlier frames).
#[gpui_kit::test]
fn ftr_cards_work_with_back_forward_and_the_tab_keys(cx: &mut TestAppContext) {
    let (st, root) = ftr_root("nav");
    let (h, ws) = open(cx, st); frame(cx, h);
    let (txt, song, png) = (format!("{root}/a.txt"), format!("{root}/song.mp3"), format!("{root}/dot.png"));
    ftr_open(cx, h, &ws, &txt); ftr_open(cx, h, &ws, &song);
    let d = ftr_drawn(cx, h); assert!(ftr_has(&d, "fv-card") && !ftr_has(&d, "fv-image"), "{d:?}");
    ftr_open(cx, h, &ws, &png);
    let d = ftr_drawn(cx, h); assert!(ftr_has(&d, "fv-image") && !ftr_has(&d, "fv-card"), "{d:?}");
    assert_eq!(ftr_picture(cx, h, &png), Some(Ok((1, 1))), "the picture is read and decoded");
    // the "1×1 PNG" of files_that_are_not_text_open_on_a_card_or_as_a_picture is damaged (wrong checksum, cut short):
    // that test passes with an image view that draws nothing
    let old = format!("{root}/old-test.png");
    std::fs::write(&old, [137u8, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 15, 4, 0, 9, 251, 3, 253, 227, 85, 242, 156, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130]).unwrap();
    ftr_open(cx, h, &ws, &old);
    assert!(matches!(ftr_picture(cx, h, &old), Some(Err(_))), "the first test's picture does not decode");
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&old, cx))); frame(cx, h);
    ftr_open(cx, h, &ws, &png);
    let act = |cx: &mut TestAppContext, id: &str| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action(id, window, cx))).unwrap(); frame(cx, h); };
    act(cx, "Back"); assert_eq!(ftr_active(cx, &ws), Some(song.clone()));
    let d = ftr_drawn(cx, h); assert!(ftr_has(&d, "fv-card"), "{d:?}");
    act(cx, "Back"); assert_eq!(ftr_active(cx, &ws), Some(txt.clone()));
    let d = ftr_drawn(cx, h); assert!(!ftr_has(&d, "fv-card") && !ftr_has(&d, "fv-image"), "the editor again: {d:?}");
    act(cx, "Forward"); act(cx, "Forward"); assert_eq!(ftr_active(cx, &ws), Some(png.clone()));
    act(cx, "PreviousTab"); assert_eq!(ftr_active(cx, &ws), Some(song.clone()));
    act(cx, "NextTab"); act(cx, "NextTab"); assert_eq!(ftr_active(cx, &ws), Some(txt.clone()), "around to the first tab");
    act(cx, "PreviousTab"); assert_eq!(ftr_active(cx, &ws), Some(png.clone()));
    // ⌘F with a card in front finds in the chat (there is no text here), and the editor's commands do nothing
    act(cx, "CommentByLineComment"); act(cx, "ReformatCode");
    act(cx, "CloseContent");
    assert!(!cx.read(|cx| ws.read(cx).editors.views.contains_key(&png)) && ftr_active(cx, &ws) == Some(song.clone()), "⌘W closes the picture");
    cx.update(|cx| ws.update(cx, |w, cx| w.close_other_tabs(&song, cx))); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().tabs.len()), 1);
    let d = ftr_drawn(cx, h); assert!(ftr_has(&d, "fv-card"), "{d:?}");
    // the file kinds people meet: case, two extensions, names without one
    use crate::core::filetypes::{kind_of_file, of, Kind};
    assert_eq!(of("/a/FILE.MP3").unwrap(), ("MP3".into(), Kind::Audio));
    assert_eq!(of("/a/x.d.ts").unwrap().1, Kind::Code); assert_eq!(of("/a/x.tar.gz").unwrap(), ("GZ".into(), Kind::Archive));
    assert_eq!(of("/a/Makefile.am"), None); assert_eq!(of("/a/.bashrc"), None);
    std::fs::write(format!("{root}/Makefile.am"), "all:\n").unwrap(); std::fs::write(format!("{root}/empty"), "").unwrap();
    assert_eq!(kind_of_file(&format!("{root}/Makefile.am")), Kind::Text); assert_eq!(kind_of_file(&format!("{root}/empty")), Kind::Text);
    assert_eq!(kind_of_file(&root), Kind::Text, "a folder is not read");
    assert_eq!(kind_of_file(&format!("{root}/nothing-here")), Kind::Text, "a missing file: the editor says why");
    let _ = std::fs::remove_dir_all(&root);
}

/// BUG 2: after a restart the tab of a file that is not text is the active tab, but "No file open" is drawn until it
/// is clicked (only open_file makes the card; the frame's "restore the open file" only knows the text editor).
#[gpui_kit::test]
fn ftr_a_card_tab_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let (mut st, root) = ftr_root("restart");
    let song = format!("{root}/song.mp3");
    st["projects"][0]["tabs"] = json!([{"path": song}]); st["projects"][0]["active"] = json!(song);
    let (h, _ws) = open(cx, st); frame(cx, h); frame(cx, h);
    let d = ftr_drawn(cx, h);
    assert!(ftr_has(&d, "fv-card"), "the song's card after a restart: {:?}", d.iter().filter(|k| k.starts_with("fv-") || k.starts_with("tab:")).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&root);
}

/// BUG 2 (same cause): a picture that is text inside (SVG) is a picture when clicked, and the text editor after a restart.
#[gpui_kit::test]
fn ftr_a_picture_tab_is_the_same_after_a_restart(cx: &mut TestAppContext) {
    let (mut st, root) = ftr_root("restart-svg");
    let svg = format!("{root}/logo.svg");
    st["projects"][0]["tabs"] = json!([{"path": svg}]); st["projects"][0]["active"] = json!(svg);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    let after_restart = ftr_has(&ftr_drawn(cx, h), "fv-image");
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&svg, cx)));
    ftr_open(cx, h, &ws, &svg);
    let when_opened = ftr_has(&ftr_drawn(cx, h), "fv-image");
    assert_eq!(after_restart, when_opened, "the same file opens the same way (picture: {when_opened}) after a restart (picture: {after_restart})");
    let _ = std::fs::remove_dir_all(&root);
}

/// BUG 1: while a card or picture is in front, every frame tries to open the file in the text editor. A file that is
/// text inside (an SVG, a .dat of numbers) then has a hidden editor behind its view, and the editor's keys work on it
/// unseen: Duplicate Line (⌘D) with the picture in front changes the SVG, and closing the tab writes it to disk.
/// (A file that is not text is read again from disk for every frame instead.)
#[gpui_kit::test]
fn ftr_a_card_has_no_hidden_editor_behind_it(cx: &mut TestAppContext) {
    let (st, root) = ftr_root("hidden");
    let (h, ws) = open(cx, st); frame(cx, h);
    let mut hidden = vec![];
    // (SVG opens as text since the review's finding 3; a .dat whose content is text is the case left)
    for f in ["numbers.dat"] {
        let p = format!("{root}/{f}");
        ftr_open(cx, h, &ws, &p); frame(cx, h);
        assert!(cx.read(|cx| ws.read(cx).editors.views.contains_key(&p)), "{f} has its view");
        if cx.read(|cx| ws.read(cx).editors.docs.contains_key(&p)) { hidden.push(f); }
    }
    let svg = format!("{root}/numbers.dat"); let before = std::fs::read_to_string(&svg).unwrap();
    assert!(ftr_has(&ftr_drawn(cx, h), "fv-card"), "the card is in front");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("EditorDuplicate", window, cx))).unwrap(); frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&svg, cx)));
    let after = std::fs::read_to_string(&svg).unwrap();
    let _ = std::fs::remove_dir_all(&root);
    assert!(hidden.is_empty() && before == after, "a text editor was opened behind the view of: {hidden:?}; ⌘D with the picture in front, then ⌘W, left the SVG {}", if before == after { "as it was".to_string() } else { format!("changed on disk: {after:?}") });
}

/// BUG 3: a file of another machine with text inside but a name that is not text (an SVG, a .dat, an .rtf) opened in
/// the editor before; now it only gets "Download to this Mac" (no "Open as Text Anyway"), so it cannot be edited.
#[gpui_kit::test]
fn ftr_a_remote_svg_can_still_be_opened_as_text(cx: &mut TestAppContext) {
    let (st, root) = ftr_root("remote");
    let (h, ws) = open(cx, st); frame(cx, h);
    let svg = crate::core::remote::join("ftr-no-such-mac", "/srv/app/logo.svg");
    ftr_open(cx, h, &ws, &svg);
    let d = ftr_drawn(cx, h);
    let asked = cx.read(|cx| ws.read(cx).remote.opening.contains(&svg));
    let _ = std::fs::remove_dir_all(&root);
    assert!(asked || ftr_has(&d, "fv-text"), "the text of the other machine's SVG is asked for, or the card offers it: asked {asked}, drawn {:?}", d.iter().filter(|k| k.starts_with("fv-")).collect::<Vec<_>>());
}

/// BUG 2 (same cause): renaming a file whose card is open (⇧F6 in the tree) leaves its tab on "No file open".
#[gpui_kit::test]
fn ftr_a_renamed_file_keeps_its_card(cx: &mut TestAppContext) {
    let (st, root) = ftr_root("rename");
    let (h, ws) = open(cx, st); frame(cx, h);
    let (song, tune) = (format!("{root}/song.mp3"), format!("{root}/tune.mp3"));
    ftr_open(cx, h, &ws, &song);
    std::fs::rename(&song, &tune).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| w.files_moved(&song, &tune, cx))); frame(cx, h);
    assert_eq!(ftr_active(cx, &ws), Some(tune.clone()), "the tab follows the file");
    let d = ftr_drawn(cx, h);
    assert!(ftr_has(&d, "fv-card"), "the card of the renamed file: {:?}", d.iter().filter(|k| k.starts_with("fv-") || k.starts_with("tab:")).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&root);
}

/// BUG 5: the views do not follow the disk (the 0.5.11 watcher only reloads text editors). A picture that changed is
/// drawn from GPUI's cache for as long as Tern runs, even after its tab is closed and opened again; a card keeps the
/// old size; a deleted file keeps a tab that says nothing.
#[gpui_kit::test]
fn ftr_a_picture_and_a_card_follow_the_disk(cx: &mut TestAppContext) {
    let (st, root) = ftr_root("disk");
    let (h, ws) = open(cx, st); frame(cx, h);
    let (png, song) = (format!("{root}/dot.png"), format!("{root}/song.mp3"));
    ftr_open(cx, h, &ws, &png);
    assert_eq!(ftr_picture(cx, h, &png), Some(Ok((1, 1))));
    ftr_open(cx, h, &ws, &song);
    // Claude (or another app) writes a new picture and a longer song, and Tern reads the disk again (⌥⌘Y)
    std::fs::write(&png, FTR_PNG_2).unwrap(); std::fs::write(&song, vec![0xffu8; 4096]).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| w.fs_resync(cx))); frame(cx, h);
    let size = cx.read(|cx| ws.read(cx).editors.views.get(&song).and_then(|v| v.size));
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&png, cx)));
    ftr_open(cx, h, &ws, &png);
    let pic = ftr_picture(cx, h, &png);
    std::fs::remove_file(&song).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| w.fs_resync(cx))); frame(cx, h);
    let says_gone = cx.read(|cx| { let w = ws.read(cx); w.editors.gone.contains(&song) || !w.project().unwrap().tabs.iter().any(|t| t.path == song) });
    assert!(pic == Some(Ok((2, 2))) && size == Some(4096) && says_gone, "the new picture is drawn: {pic:?} (want 2×2); the card's size: {size:?} (want 4096); the deleted song's tab says so or is closed: {says_gone}");
    let _ = std::fs::remove_dir_all(&root);
}

/// BUG 4: a name Tern takes for text is never checked against its content, so these still fail the way the .mp3 did
/// ("Binary or non-UTF-8 file", no tab): a Keynote file (.key), a Python pickle (.pkl), a video stream (.ts), a
/// program (a.out), bun.lockb, a binary certificate (.cer), a file called "build".
#[gpui_kit::test]
fn ftr_a_text_name_with_binary_content_opens_on_a_card(cx: &mut TestAppContext) {
    let (st, root) = ftr_root("lying");
    let (h, ws) = open(cx, st); frame(cx, h);
    let mut failed = vec![];
    for (name, bytes) in [("deck.key", &b"PK\x03\x04\x14\x00\x00\x00\x08\x00\xff\xfe"[..]), ("model.pkl", &b"\x80\x04\x95\x10\x00\x00\x00\x00\x00\x00\x00"[..]), ("clip.ts", &b"\x47\x40\x00\x10\x00\x00\xb0\x0d\x00\x01\xc1"[..]),
        ("a.out", &b"\xcf\xfa\xed\xfe\x0c\x00\x00\x01\x00\x00"[..]), ("bun.lockb", &b"#!/usr/bin/env bun\nbun-lockfile-format-v0\n\x02\x00\x00\x00\xff\xfe"[..]), ("ca.cer", &b"\x30\x82\x03\x5d\x30\x82\x02\x45\xa0\x03\x02\x01\x02"[..]), ("build", &b"\xcf\xfa\xed\xfe\x0c\x00\x00\x01"[..])] {
        let p = format!("{root}/{name}"); std::fs::write(&p, bytes).unwrap();
        ftr_open(cx, h, &ws, &p);
        let toast = cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()));
        if ftr_active(cx, &ws) != Some(p.clone()) || !cx.read(|cx| ws.read(cx).editors.views.contains_key(&p)) { failed.push(format!("{name}: {}", toast.unwrap_or("nothing".into()))); }
    }
    assert!(failed.is_empty(), "no card, only a message, for: {failed:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// BUG 6: a picture GPUI cannot decode (AVIF is not built in; a damaged or empty .png) is an empty image view with
/// no word about it, instead of the card.
#[gpui_kit::test]
fn ftr_a_picture_tern_cannot_draw_gets_the_card(cx: &mut TestAppContext) {
    let (st, root) = ftr_root("broken");
    let (h, ws) = open(cx, st); frame(cx, h);
    // an AVIF made by macOS (sips), when this Mac can write one
    let avif = format!("{root}/dot.avif");
    let made = std::process::Command::new("sips").args(["-s", "format", "avif", &format!("{root}/dot.png"), "--out", &avif]).output().is_ok_and(|o| o.status.success()) && std::path::Path::new(&avif).exists();
    let broken = format!("{root}/broken.png"); std::fs::write(&broken, b"\x89PNG\r\n\x1a\n\x00\x00\x00\x00damaged").unwrap();
    let mut bad = vec![];
    for p in [Some(broken), made.then_some(avif)].into_iter().flatten() {
        ftr_open(cx, h, &ws, &p);
        let pic = ftr_picture(cx, h, &p);
        let d = ftr_drawn(cx, h);
        frame(cx, h); let d2 = ftr_drawn(cx, h);
        if ftr_has(&d, "fv-image") && !matches!(pic, Some(Ok(_))) && !ftr_has(&d2, "fv-nodraw") { bad.push(format!("{}: an image view with nothing in it ({pic:?})", p.rsplit('/').next().unwrap())); }
    }
    assert!(bad.is_empty(), "{bad:?} (an AVIF was made: {made})");
    let _ = std::fs::remove_dir_all(&root);
}

/// BUG 7: Claude's tools talk about a card as if it were text in the editor: tern_open answers "Opened song.mp3 at
/// line 3", tern_view says "File in the editor: song.mp3 · line 1, column 1"; ⌘S on a card says "Saved".
#[gpui_kit::test]
fn ftr_claude_and_save_know_a_card_is_not_text(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = ftr_root("tools");
    let (h, ws) = open(cx, st); frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let ask = |cx: &mut TestAppContext, tool: &str, args: serde_json::Value| -> Result<String, String> {
        let mut a = args; a["_cwd"] = json!(root.clone());
        let t = tool.to_string();
        let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window(&t, &a, 40)));
        for _ in 0..1500 {
            cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap();
            cx.executor().advance_clock(std::time::Duration::from_millis(250));
            cx.run_until_parked();
            if th.is_finished() { break }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        th.join().unwrap()
    };
    let opened = ask(cx, "tern_open", json!({"path": "song.mp3", "line": 3})).unwrap();
    frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).editors.views.contains_key(&format!("{root}/song.mp3"))), "tern_open shows the card");
    let view = ask(cx, "tern_view", json!({})).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.toast = None; w.save_active(cx); }));
    let toast = cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()));
    let _ = std::fs::remove_dir_all(&root);
    assert!(!opened.contains("at line") && !view.contains("line 1, column 1") && toast.as_deref() != Some("Saved"), "tern_open: {opened:?}\ntern_view: {view}\n⌘S: {toast:?}");
}


// ---- Recheck of 0.6.0 after the fixes (plans/review-0.6.0-recheck.md). The tests marked #[ignore] fail today: each
// ---- one is a finding of that recheck; take the #[ignore] away with the fix. Run them with
// ---- `cargo test rc_ -- --include-ignored --test-threads=1`.

/// Recheck F1 (file kinds, bugs 2 and 4 together): a name that says text with content that is not (a.out, a .pkl)
/// gets its card when it is opened, but the card is made in `open_file_nav` only. After a restart
/// (or a switch to a project whose open tab it is) the frame's "restore the open file" asks `open_view`, which goes
/// by the name ("text"), then the text editor, which fails: "No file open" under the selected tab, as before the fix.
/// And because the tab then has neither an editor nor a view, the frame tries again on EVERY frame: `open_view`
/// plus `fsx::read_file`, which reads a file of up to 5 MB whole each time.
/// Fix: let the frame use the same fallback as `open_file_nav` (one function that makes a tab's content), and
/// remember a tab that could not be opened so it is not tried again each frame. (0.18.2) A log
/// of one line of 5 MB, a card until then, opens read only after a restart too.
#[gpui_kit::test]
fn rc_a_text_name_with_binary_content_keeps_its_card_after_a_restart(cx: &mut TestAppContext) {
    let (mut st, root) = ftr_root("rc-restart");
    let (out, big) = (format!("{root}/a.out"), format!("{root}/big.log"));
    let mut bytes = b"\xcf\xfa\xed\xfe\x0c\x00\x00\x01".to_vec(); bytes.resize(4 * 1024 * 1024, 0xfe);
    std::fs::write(&out, &bytes).unwrap();
    std::fs::write(&big, vec![b'x'; 5 * 1024 * 1024 + 10]).unwrap();
    st["projects"][0]["tabs"] = json!([{"path": out}, {"path": big}]); st["projects"][0]["active"] = json!(out);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    let d = ftr_drawn(cx, h);
    let card_out = ftr_has(&d, "fv-card");
    // what the frame costs while the tab has neither an editor nor a view (the file is read again each frame)
    let t = std::time::Instant::now(); for _ in 0..20 { frame(cx, h); } let per_frame = t.elapsed() / 40;
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(p) = w.project_mut() { p.active = Some(big.clone()); } cx.notify(); }));
    frame(cx, h);
    let read_big = cx.update(|cx| ws.read(cx).big(&big).is_some()) && !ftr_has(&ftr_drawn(cx, h), "fv-card");
    // (clicked, both get the card: that part of bug 4 is fixed)
    ftr_open(cx, h, &ws, &out); let clicked = ftr_has(&ftr_drawn(cx, h), "fv-card");
    let t = std::time::Instant::now(); for _ in 0..20 { frame(cx, h); } let with_card = t.elapsed() / 40;
    let _ = std::fs::remove_dir_all(&root);
    assert!(clicked, "opened by a click, a.out has its card");
    assert!(card_out && read_big, "after a restart: a.out has its card: {card_out}, big.log (a line of 5 MB) is open read only: {read_big}; a frame took {per_frame:?} meanwhile (with the card: {with_card:?})");
}

/// Recheck F2: a card of a file on another machine. (a) When Tern reads the disk again (the window comes to the
/// front, ⌥⌘Y, a change the other machine reports) `view_changed` looks for the tern:// path on this Mac, does not
/// find it, and marks the tab as deleted (red, struck through). (b) "Open as Text Anyway" takes the card away before
/// the text is there; when the read fails (the file is not text: the usual case for a card) only a message is
/// flashed and the tab is left on "No file open". (c) After a restart the tab is "No file open" as well (bug 2 was
/// fixed for files on this Mac only).
/// Fix: `view_changed` returns early for a file of another machine; `remote_open_text` keeps the card until the text
/// arrives (or puts it back on Err); the frame makes the card for a tern:// tab whose name is surely not text.
#[gpui_kit::test]
fn rc_a_card_of_another_machine_stays_a_card(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = ftr_root("rc-remote");
    let (h, ws) = open(cx, st); frame(cx, h);
    let song = crate::core::remote::join("ftr-no-such-mac", "/srv/app/song.mp3");
    ftr_open(cx, h, &ws, &song);
    let d = ftr_drawn(cx, h);
    assert!(ftr_has(&d, "fv-card") && ftr_has(&d, "fv-download") && ftr_has(&d, "fv-rtext") && !ftr_has(&d, "fv-ql"), "the card of a file on another machine: {d:?}");
    let mut wrong = vec![];
    // (a) back in Tern
    cx.update(|cx| ws.update(cx, |w, cx| w.fs_resync(cx))); frame(cx, h);
    if cx.read(|cx| ws.read(cx).editors.gone.contains(&song)) { wrong.push("after reading the disk again its tab says the file was deleted"); }
    // (b) Open as Text Anyway, and the other machine says it is not text (here: it cannot be reached at all)
    click(cx, h, "fv-rtext");
    for _ in 0..40 { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); frame(cx, h); if !cx.read(|cx| ws.read(cx).remote.opening.contains(&song)) { break } std::thread::sleep(std::time::Duration::from_millis(25)); }
    let d = ftr_drawn(cx, h);
    if ftr_active(cx, &ws) == Some(song.clone()) && !ftr_has(&d, "fv-card") && !cx.read(|cx| ws.read(cx).editors.docs.contains_key(&song)) { wrong.push("after Open as Text Anyway failed, the selected tab shows neither the card nor an editor"); }
    let _ = crate::core::remote::take_ui();
    let _ = std::fs::remove_dir_all(&root);
    // (c) after a restart
    let (mut st, root) = ftr_root("rc-remote2");
    st["projects"][0]["tabs"] = json!([{"path": song}]); st["projects"][0]["active"] = json!(song);
    let (h2, _ws2) = open(cx, st); frame(cx, h2); frame(cx, h2);
    if !ftr_has(&ftr_drawn(cx, h2), "fv-card") { wrong.push("after a restart its tab is selected but shows no card"); }
    let _ = std::fs::remove_dir_all(&root);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Recheck N5: while the question "Load Their Version / Keep Mine" is open, `Editors::save` sends nothing (right),
/// but it answers Ok. So ⌘S flashes "Saved" although nothing was saved, and closing the tab (⌘W "saves, then
/// closes") drops the user's unsaved text with no word: it is in no editor, no waiting save and on no disk.
/// Fix: `save` returns Err("Choose which version to keep first") for a file with an open question; `close_tab`
/// keeps the tab open (and shows the bar) while its file has one.
#[gpui_kit::test]
fn rc_an_open_question_is_not_saved_and_not_closed_away(cx: &mut TestAppContext) {
    let path = "tern://0000000000000000000000000000000000000000000000000000000000000000/srv/app/main.py".to_string();
    let mut st = state(json!([]), json!({}));
    st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| {
        w.editors.open_text(&path, "v1\n".into(), window, cx, |_: &mut Workspace, _: &str, _| {});
        let stt = w.editors.docs[&path].state.clone(); stt.update(cx, |s, cx| s.set_value("mine\n", window, cx));
        if let Some(p) = w.project_mut() { p.tabs.push(crate::core::store::Tab { path: path.clone(), ..Default::default() }); p.active = Some(path.clone()); }
        // the save was refused: the question is open, the editor has my text as unsaved edits
        w.on_remote(crate::core::remote::RemoteUi::Saved { path: path.clone(), err: Some("conflict".into()), text: "mine\n".into() }, window, cx);
    })).unwrap();
    frame(cx, h);
    assert!(drawn("disk-keep") && cx.read(|cx| ws.read(cx).editors.is_dirty(&path, cx)), "the question is open and my text is unsaved");
    cx.update(|cx| ws.update(cx, |w, cx| { w.toast = None; w.save_active(cx); }));
    let toast = cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()));
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&path, cx))); frame(cx, h);
    let kept = cx.read(|cx| { let w = ws.read(cx); w.editors.docs.contains_key(&path) || w.remote.refused.contains_key(&path) });
    assert!(toast.as_deref() != Some("Saved") && kept, "⌘S with the question open says {toast:?}; after ⌘W my unsaved text is kept somewhere: {kept}");
}

/// Recheck (fine): a remote file's save counts only when the other machine answers. ⌘S leaves the amber dot until
/// `Saved`; text typed while the save is on its way stays unsaved after the answer; a save that waits (the other
/// machine is away) changes nothing and shows no message; a failed save says why and the text stays unsaved; the
/// answer for a tab closed meanwhile does nothing (no panic, no tab opened); a refused save for a closed tab opens
/// the file with the user's text as unsaved edits and the question.
#[gpui_kit::test]
fn rc_a_remote_save_counts_when_the_other_machine_answers(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use crate::core::remote::RemoteUi;
    let path = "tern://0000000000000000000000000000000000000000000000000000000000000000/srv/app/main.py".to_string();
    let mut st = state(json!([]), json!({}));
    st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st); frame(cx, h);
    let on = |cx: &mut TestAppContext, ev: RemoteUi| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_remote(ev, window, cx))).unwrap(); frame(cx, h); };
    let set = |cx: &mut TestAppContext, t: &str| { let t = t.to_string(); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let s = w.editors.docs[&path].state.clone(); s.update(cx, |s, cx| s.set_value(t, window, cx)); })).unwrap(); };
    let dirty = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.is_dirty(&path, cx));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| {
        w.editors.open_text(&path, "v1\n".into(), window, cx, |_: &mut Workspace, _: &str, _| {});
        if let Some(p) = w.project_mut() { p.tabs.push(crate::core::store::Tab { path: path.clone(), ..Default::default() }); p.active = Some(path.clone()); }
    })).unwrap();
    set(cx, "v2\n"); assert!(dirty(cx));
    // (as after two saves of this editor whose answers are still on their way)
    cx.update(|cx| ws.update(cx, |w, _| { w.editors.sent.insert(path.clone(), vec!["v1 and a bit\n".into(), "v2\n".into()].into_iter().map(|t: &str| gpui_component::input::Rope::from_str(t)).collect()); }));
    // the answer to an older save: what was written is the saved text, what was typed since stays unsaved
    on(cx, RemoteUi::Saved { path: path.clone(), err: None, text: "v1 and a bit\n".into() });
    assert!(dirty(cx) && ed(cx, &ws, &path) == "v2\n", "an answer never changes the editor's text");
    on(cx, RemoteUi::Saved { path: path.clone(), err: None, text: "v2\n".into() });
    assert!(!dirty(cx), "saved when the other machine wrote this text");
    // waiting: nothing changes, nothing is said
    set(cx, "v3\n");
    cx.update(|cx| ws.update(cx, |w, _| w.toast = None));
    on(cx, RemoteUi::Saved { path: path.clone(), err: Some("waiting".into()), text: "v3\n".into() });
    assert!(dirty(cx) && cx.read(|cx| ws.read(cx).toast.is_none()) && !cx.read(|cx| ws.read(cx).editors.changed.contains(&path)));
    // a failure says why; the text stays unsaved
    on(cx, RemoteUi::Saved { path: path.clone(), err: Some("Permission denied (os error 13)".into()), text: "v3\n".into() });
    let toast = cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string())).unwrap_or_default();
    assert!(dirty(cx) && toast.contains("Not saved on the other machine (main.py): Permission denied"), "{toast}");
    // a background read while my text is unsaved is not taken
    on(cx, RemoteUi::File { path: path.clone(), text: Ok("theirs\n".into()) });
    assert_eq!(ed(cx, &ws, &path), "v3\n");
    // the tab closes; a late answer does nothing
    // (closed as ⌘W does after its save, without sending one to a Mac that is not there; ⌘W itself is refused while a
    // question is open: rc_an_open_question_is_not_saved_and_not_closed_away)
    cx.update(|cx| ws.update(cx, |w, cx| { w.editors.close(&path); if let Some(p) = w.project_mut() { p.tabs.retain(|t| t.path != path); p.active = None; } cx.notify(); }));
    on(cx, RemoteUi::Saved { path: path.clone(), err: None, text: "v3\n".into() });
    on(cx, RemoteUi::Saved { path: path.clone(), err: Some("waiting".into()), text: "v3\n".into() });
    assert!(cx.read(|cx| { let w = ws.read(cx); !w.editors.docs.contains_key(&path) && !w.project().unwrap().tabs.iter().any(|t| t.path == path) }));
    // a refusal for a closed tab: the text is kept for when the file opens, then shown as unsaved edits with the question
    on(cx, RemoteUi::Saved { path: path.clone(), err: Some("conflict".into()), text: "v3\n".into() });
    assert!(cx.read(|cx| { let w = ws.read(cx); w.remote.refused.get(&path).map(String::as_str) == Some("v3\n") && w.remote.opening.contains(&path) }));
    on(cx, RemoteUi::File { path: path.clone(), text: Ok("theirs now\n".into()) });
    assert!(ed(cx, &ws, &path) == "v3\n" && dirty(cx) && drawn("disk-keep") && cx.read(|cx| ws.read(cx).remote.refused.is_empty()), "my refused text is back as unsaved edits, with the question");
    let _ = crate::core::remote::take_ui();
}

/// Recheck, REGRESSIONS.md items 1 and 2 for the new views: a very long file name and a narrow window. The card's and
/// the picture's buttons and the question's two buttons stay inside the window.
#[gpui_kit::test]
fn rc_cards_and_the_question_fit_long_names_and_narrow_windows(cx: &mut TestAppContext) {
    let (st, root) = ftr_root("rc-narrow");
    let long = "a-very-long-file-name-".repeat(9);
    let (song, png) = (format!("{root}/{long}.mp3"), format!("{root}/{long}.png"));
    std::fs::write(&song, b"ID3\x04\x00\x00\x00\x00\x00\x00\xff\xfb").unwrap(); std::fs::write(&png, FTR_PNG_1).unwrap();
    let (w, hgt) = (720.0f32, 520.0f32);
    let (h, ws) = open_sized(cx, st, w, hgt); frame(cx, h);
    let inside = |names: &[&str]| -> Vec<String> { crate::ui::kit::PROBES.with(|p| { let p = p.borrow(); names.iter().filter_map(|n| match p.get(*n) { None => Some(format!("{n}: not drawn")), Some(b) => { let (l, r, t, bt) = (f32::from(b.origin.x), f32::from(b.origin.x + b.size.width), f32::from(b.origin.y), f32::from(b.origin.y + b.size.height)); (l < 0. || r > w || t < 0. || bt > hgt || b.size.width <= gpui_kit::px(0.)).then(|| format!("{n}: {l:.0}..{r:.0} x {t:.0}..{bt:.0} in a {w}x{hgt} window")) } }).collect() }) };
    let mut out = vec![];
    ftr_open(cx, h, &ws, &song); ftr_drawn(cx, h);
    out.extend(inside(&["fv-card", "fv-ql", "fv-open", "fv-reveal"]));
    ftr_open(cx, h, &ws, &png); ftr_drawn(cx, h);
    out.extend(inside(&["fv-image", "fv-ql", "fv-open", "fv-reveal"]));
    // the question after a refused save, on a file with a long name
    let path = format!("tern://0000000000000000000000000000000000000000000000000000000000000000/srv/app/{long}.py");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| {
        w.editors.open_text(&path, "mine\n".into(), window, cx, |_: &mut Workspace, _: &str, _| {});
        if let Some(p) = w.project_mut() { p.tabs.push(crate::core::store::Tab { path: path.clone(), ..Default::default() }); p.active = Some(path.clone()); }
        w.on_remote(crate::core::remote::RemoteUi::Saved { path: path.clone(), err: Some("conflict".into()), text: "mine\n".into() }, window, cx);
    })).unwrap();
    ftr_drawn(cx, h);
    out.extend(inside(&["disk-load", "disk-keep"]));
    let _ = std::fs::remove_dir_all(&root);
    assert!(out.is_empty(), "{out:#?}");
}

/// Recheck N6: a save is refused for a file whose tab is closed (⌘W while the save was on its way, a rename of a file
/// with unsaved edits: `files_moved` saves to the old name after the move), and the file is not there any more
/// ("conflict gone") or cannot be read. Tern keeps the text in `remote.refused` and asks for the file to open it; the
/// read fails, "Could not open it: …" is flashed, and the user's text stays in a map nothing shows: no tab, no
/// editor, no question, although the toast said "Choose which version to keep".
/// Fix: when the read of a file with a refused save fails, open an editor with the refused text anyway (unsaved, with
/// the bar; "Keep Mine" writes it, which also puts a removed file back).
#[gpui_kit::test]
fn rc_a_refused_save_is_still_mine_when_the_file_is_gone_there(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use crate::core::remote::RemoteUi;
    let path = "tern://0000000000000000000000000000000000000000000000000000000000000000/srv/app/renamed-away.py".to_string();
    let mut st = state(json!([]), json!({}));
    st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st); frame(cx, h);
    let on = |cx: &mut TestAppContext, ev: RemoteUi| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_remote(ev, window, cx))).unwrap(); frame(cx, h); };
    // the tab is closed; its last save comes back refused (the file was removed or renamed there)
    on(cx, RemoteUi::Saved { path: path.clone(), err: Some("conflict".into()), text: "my unsaved work\n".into() });
    assert!(cx.read(|cx| ws.read(cx).remote.opening.contains(&path)), "the file is asked for, to show my text with the question");
    on(cx, RemoteUi::File { path: path.clone(), text: Err("No such file or directory (os error 2)".into()) });
    let (shown, kept, toast) = cx.read(|cx| { let w = ws.read(cx); (w.editors.docs.get(&path).map(|d| d.state.read(cx).value().to_string()), w.remote.refused.contains_key(&path), w.toast.clone().map(|t| t.to_string())) });
    let _ = crate::core::remote::take_ui();
    assert_eq!(shown.as_deref(), Some("my unsaved work\n"), "my refused text is in no editor (still held unseen: {kept}); the user only reads {toast:?}");
}

/// Recheck N9: `Saved` makes the text that was written the editor's saved text, whatever the editor shows. That is
/// right for the editor's own save. For a write from elsewhere to a file that is open and has no unsaved edits (the
/// chat's /export written a second time to the same claude-<title>.md, a query saved again as .sql, a save queued
/// before the file was closed and opened again) the editor still shows the text from before: it now counts as
/// unsaved (amber dot), a background read no longer replaces it, and the next auto-save (a message sent to Claude,
/// Tern going to the background, ⌘S) writes that OLD text over what was just written, with a base that matches.
/// Before the fix the editor stayed clean and the next read showed the new text.
/// Fix: when `Saved` arrives for an editor with no unsaved edits whose text is not the written text, let the editor
/// take the written text (as a background read does); `confirm` only when the editor has unsaved edits.
#[gpui_kit::test]
fn rc_a_write_from_elsewhere_is_not_undone_by_the_open_editor(cx: &mut TestAppContext) {
    use crate::core::remote;
    let _g = remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = remote::testkit::home("rc-export", "/usr/bin/false");
    let d = home.dir.join("proj"); std::fs::create_dir_all(&d).unwrap();
    let f = d.join("claude-chat.md"); std::fs::write(&f, "export 1\n").unwrap();
    let root = remote::join(&home.id, &d.to_string_lossy());
    let path = format!("{root}/claude-chat.md");
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!(root);
    st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st);
    let _ = remote::take_ui();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&path, window, cx))).unwrap();
    wait_for(cx, h, "the first export is open", |cx| cx.read(|cx| ws.read(cx).editors.docs.contains_key(&path)));
    // /export again (ui/chat/mod.rs: fsx::write_file, then open_file)
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { crate::core::fsx::write_file(&path, "export 2, longer\n").unwrap(); w.open_file(&path, window, cx); })).unwrap();
    wait_for(cx, h, "the other machine wrote the second export", |_| std::fs::read_to_string(&f).unwrap() == "export 2, longer\n");
    for _ in 0..20 { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(20)); }
    let unsaved = cx.read(|cx| ws.read(cx).editors.is_dirty(&path, cx));
    // a message is sent to Claude, or Tern goes to the background: unsaved files are saved (auto-save is on)
    cx.update(|cx| ws.update(cx, |w, cx| w.flush_saves(cx)));
    for _ in 0..30 { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(20)); }
    let (there, shown) = (std::fs::read_to_string(&f).unwrap(), ed(cx, &ws, &path));
    remote::drop_link(&home.id); let _ = remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
    assert!(!unsaved && there == "export 2, longer\n", "after the second export the open editor (showing {shown:?}) counts as unsaved: {unsaved}; after the next auto-save the other machine has {there:?}");
}

// ---------------------------------------------------------------------- final check of 0.6.0 (plans/review-0.6.0-final.md)

/// Final check X1 (new in 43668b7): a renamed or moved file's editor now follows it (`Editors::rename` moves the Doc to
/// the new name), but the editor's change handler was made for the OLD name (`Editors::open`: `let p = path…` inside
/// the subscription). After the rename every key calls `schedule_save(old name)` and `lsp_changed(old name)`: both
/// look the old name up in `editors.docs`, find nothing and do nothing. So the file is no longer saved by itself
/// (auto-save is on by default; the amber dot stays until ⌘S, a message to Claude, or Tern going to the background),
/// and its language server never hears another edit (completion and hover also still ask for the old name:
/// `lspui::Provider.path`). Before 43668b7 the editor was closed and opened again under the new name.
/// Fix: when an editor is renamed, subscribe it again with the new name (and attach it to the language server again,
/// closing the old name there); for a file of another machine carry its base too (`remote::BASES` is keyed by path).
#[gpui_kit::test]
fn fin_an_editor_that_followed_a_rename_still_saves_by_itself(cx: &mut TestAppContext) {
    let (mut st, root) = ftr_root("fin-rename");
    let (a, b) = (format!("{root}/a.txt"), format!("{root}/b.txt"));
    st["projects"][0]["tabs"] = json!([{"path": a}]); st["projects"][0]["active"] = json!(a);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    // real keys: the caret at the start of the file, then the text typed; auto-save writes 0.9 s after a change
    let typed = |cx: &mut TestAppContext, path: &str, text: &str| {
        let path = path.to_string();
        cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(0..0, cx); }); }).unwrap();
        frame(cx, h);
        input(cx, h, text);
        for _ in 0..6 { cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); }
        frame(cx, h);
    };
    // before the rename: what is typed is on disk a moment later
    typed(cx, &a, "one ");
    assert_eq!(ed(cx, &ws, &a), "one plain\n", "typed into the editor");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "one plain\n", "auto-save works before the rename");
    // ⇧F6 in the tree (ui/files.rs: the file is renamed, then files_moved)
    std::fs::rename(&a, &b).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| w.files_moved(&a, &b, cx))); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).editors.docs.contains_key(&b)), "the editor followed the file");
    typed(cx, &b, "two ");
    let (shown, disk, dirty, old_back) = (ed(cx, &ws, &b), std::fs::read_to_string(&b).unwrap(), cx.read(|cx| ws.read(cx).editors.is_dirty(&b, cx)), std::path::Path::new(&a).exists());
    let _ = std::fs::remove_dir_all(&root);
    assert!(!old_back, "the old name came back");
    assert_eq!(shown, "two one plain\n", "typed into the renamed editor");
    assert!(disk == shown && !dirty, "typed after the rename and not saved by itself: the editor shows {shown:?}, the disk has {disk:?}, the editor counts as unsaved: {dirty}");
}

/// Final check X2 (new in 43668b7): a tab whose file could not be shown is remembered in `editors.failed` so the frame
/// does not try again every frame. Nothing but a click on the tab takes it out again (the comment in the frame says
/// "until it changes"; `fs_apply` and `fs_resync` do not look at `failed`). A tab that comes back after a restart
/// while its file is not there (another branch is checked out, a volume not mounted yet, the file made a moment
/// later) says "No file open" under its selected tab for good, also after the file is there and Tern has read the
/// disk again. Before 43668b7 the frame tried on every frame, so the file showed as soon as it was there.
/// Fix: `fs_apply` removes a changed path from `failed` (and `fs_resync` clears it).
#[gpui_kit::test]
fn fin_a_tab_whose_file_was_missing_shows_it_once_it_is_there(cx: &mut TestAppContext) {
    let (mut st, root) = ftr_root("fin-missing");
    let late = format!("{root}/late.txt");
    st["projects"][0]["tabs"] = json!([{"path": late}]); st["projects"][0]["active"] = json!(late);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    assert!(!cx.read(|cx| ws.read(cx).editors.docs.contains_key(&late)), "nothing to show yet");
    // git checkout brings the file; the watcher reports it, and the user comes back to Tern (both read the disk again)
    std::fs::write(&late, "here now\n").unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.fs_apply(&root, &[late.clone()], false, false, cx); w.fs_resync(cx); }));
    for _ in 0..5 { frame(cx, h); }
    let shown = cx.read(|cx| ws.read(cx).editors.docs.contains_key(&late));
    let d = ftr_drawn(cx, h);
    let _ = std::fs::remove_dir_all(&root);
    assert!(shown, "the file is there and the disk was read again, the selected tab still shows no editor (drawn: {:?})", d.iter().filter(|k| k.starts_with("tab:")).collect::<Vec<_>>());
}

/// Final check X3 (new in 43668b7, the N9 fix): `Saved` for an editor with no unsaved edits that shows another text
/// than the one written puts the written text in the editor. That is right for a write from elsewhere (/export). It is
/// wrong for the editor's OWN save when the user went back to the last saved text while that save was on its way or
/// waiting: type a line (auto-save sends it; the other machine is away, so it waits), undo it (the editor shows the
/// saved text again, so it counts as clean), the machine comes back, the waiting save is written, and its answer puts
/// the undone line back into the editor. Before 43668b7 the editor kept what the user sees and counted as unsaved.
/// Fix: tell the editor's own saves from other writers (remember the text each editor last sent; `Saved` with that
/// text is `confirm`, never `set_text`).
#[gpui_kit::test]
fn fin_an_undo_while_a_save_waits_is_not_taken_back(cx: &mut TestAppContext) {
    use crate::core::remote;
    let _g = remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = remote::testkit::home("fin-undo", "/usr/bin/false");
    let d = home.dir.join("proj"); std::fs::create_dir_all(&d).unwrap();
    let f = d.join("app.txt"); std::fs::write(&f, "v1\n").unwrap();
    let root = remote::join(&home.id, &d.to_string_lossy());
    let path = format!("{root}/app.txt");
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!(root);
    st["layout"]["claudeOpen"] = json!(false);
    let (h, ws) = open(cx, st);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&path, window, cx))).unwrap();
    wait_for(cx, h, "the file of the other machine opened", |cx| cx.read(|cx| ws.read(cx).editors.docs.contains_key(&path)));
    let set = |cx: &mut TestAppContext, text: &str| { let text = text.to_string(); cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| x.set_value(text, window, cx)); }).unwrap(); cx.run_until_parked(); };
    // the other machine is away; I type a line and it is saved (it waits)
    remote::disconnect(&home.id);
    set(cx, "a line I typed\nv1\n");
    cx.update(|cx| ws.update(cx, |w, cx| w.flush_saves(cx)));
    assert_eq!(remote::pending_saves(&home.id), 1, "the save waits");
    // I undo it: the editor shows the saved text again
    set(cx, "v1\n");
    assert!(!cx.read(|cx| ws.read(cx).editors.is_dirty(&path, cx)));
    // the machine is back: the waiting save is written there, and its answer comes
    remote::reconnect(&home.id);
    wait_for(cx, h, "the waiting save was written", |_| std::fs::read_to_string(&f).unwrap() == "a line I typed\nv1\n");
    for _ in 0..20 { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(20)); }
    let shown = ed(cx, &ws, &path);
    remote::drop_link(&home.id); let _ = remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
    assert_eq!(shown, "v1\n", "the line I had undone is back in the editor");
}

// ---- Review of 0.6.5 (plans/review-0.6.5.md). Tests only: each is ignored and fails today for the finding it names;
// ---- take the #[ignore] away with the fix. Run them with: cargo test review_065 -- --ignored --test-threads=1
type Rv65Evs = std::sync::Arc<std::sync::Mutex<Vec<(String, crate::core::remote::proto::SessEv)>>>;
struct Rv65Pump;
impl Drop for Rv65Pump { fn drop(&mut self) { crate::core::remote::TEST_PUMP.store(false, std::sync::atomic::Ordering::Relaxed); } }
/// A machine that runs its project's team, shown in a window: the project "shop" there with a manager (tm) and a
/// worker (tw) that a phone started, and one task the worker finished (it wrote a.txt), read by the window.
#[allow(clippy::type_complexity)]
fn rv65_team_window(cx: &mut TestAppContext, name: &str) -> (crate::core::remote::testkit::Home, AnyWindowHandle, Entity<Workspace>, String, String, crate::core::remote::client::Link, Rv65Evs, std::path::PathBuf, Rv65Pump) {
    use crate::core::remote::{client::Link, proto::Op};
    let bin = std::env::temp_dir().join(format!("tern-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&bin); std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, r#"#!/bin/sh
while read l; do
  case "$l" in
    *"Task from"*) echo "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\",\"id\":\"w1\",\"name\":\"Write\",\"input\":{\"file_path\":\"$PWD/a.txt\",\"content\":\"x\"}},{\"type\":\"text\",\"text\":\"all done\"}]}}";;
    *) echo '{"type":"assistant","message":{"content":[{"type":"text","text":"ok"}]}}';;
  esac
  echo '{"type":"result","subtype":"success"}'
done
"#).unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let home = crate::core::remote::testkit::home(name, &claude.to_string_lossy());
    crate::core::remote::TEST_PUMP.store(true, std::sync::atomic::Ordering::Relaxed);
    let pump = Rv65Pump;
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let root_h = shop.to_string_lossy().to_string();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_live(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &root_h);
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_open_folder(&root, cx)));
    frame(cx, h);
    let pdir = bin.join("phone"); std::fs::create_dir_all(&pdir).unwrap();
    let addr = crate::core::remote::TEST_ADDRS.lock().unwrap().as_ref().unwrap()[&home.id].clone();
    let evs: Rv65Evs = Default::default(); let e2 = evs.clone();
    let phone = crate::core::remote::rt().block_on(async {
        let ep = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).secret_key(crate::core::remote::auth::secret_key_in(&pdir)).relay_mode(iroh::RelayMode::Disabled).alpns(vec![crate::core::remote::ALPN.to_vec()]).bind().await.unwrap();
        let l = Link::open(ep, addr, "Phone".into(), None, move |s, e| e2.lock().unwrap().push((s, e)));
        l.online(std::time::Duration::from_secs(20)).await.unwrap();
        for (sid, t) in [("tm", "Manager"), ("tw", "Worker")] {
            l.start(sid, vec![], root_h.clone(), String::new()).await.unwrap();
            l.call(Op::Call { f: "sess_note".into(), args: json!({ "sid": sid, "title": t, "project": root_h }) }).await.unwrap();
        }
        l.call(Op::Call { f: "team_send".into(), args: json!({ "root": root_h, "from": "tm", "to": "tw", "title": "Tidy up", "brief": "Tidy the folder" }) }).await.unwrap();
        l
    });
    for _ in 0..60 {
        rv65_sync(cx, h, &ws, &root);
        if cx.read(|cx| ws.read(cx).project().is_some_and(|p| p.inbox.iter().any(|i| i.title.contains("Tidy up")))) { break }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    (home, h, ws, root, root_h, phone, evs, bin, pump)
}
/// The window reads the machine's sessions and team now.
fn rv65_sync(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, root: &str) {
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.synced.clear(); w.remote_sessions_sync(root, cx); }));
    wait_live(cx, h, "read", |cx| cx.read(|cx| !ws.read(cx).remote.syncing.contains(root)));
}
fn rv65_done(home: &crate::core::remote::testkit::Home, phone: &crate::core::remote::client::Link, bin: &std::path::Path) {
    crate::core::remote::rt().block_on(async { phone.stop("tm").await; phone.stop("tw").await; });
    phone.close();
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    let _ = (std::fs::remove_dir_all(bin), std::fs::remove_dir_all(&home.dir));
}

/// A worker added from the laptop (the + in Agents, Claude's tern_new_session, "Review with a fresh Claude", an
/// automation's session) is a tab of the window until its first message starts its Claude on the machine. The machine
/// hands tasks only to sessions in its own list, so the new worker cannot be given its task: "No such session in this
/// project". tern_new_session with a task answers "The task was not sent", the fresh review says it is reviewing and
/// nothing runs, and a manager cannot add workers by itself.
#[gpui_kit::test]
fn review_065_a_worker_added_on_the_laptop_can_be_handed_a_task(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, _h, ws, _root, _root_h, phone, _evs, bin, _pump) = rv65_team_window(cx, "rv65-new");
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let r = cx.update(|cx| ws.update(cx, |w, cx| {
        let sid = w.team_new_session(&pid, "Worker 2", None, None, None, false, cx)?;
        w.team_send(&pid, Some("tm"), &sid, "Tidy more", "Tidy the other folder", None, cx).map(|t| t.id)
    }));
    rv65_done(&home, &phone, &bin);
    assert!(r.is_ok(), "the new worker's task: {r:?}");
}

/// Tern starts (1.5 s later `team_reconcile` runs over every project): for a project whose team the machine runs, the
/// window's copy of the team is treated as the window's own. A report the machine holds while it checks the work is
/// sent to the manager by the laptop ("Tern's checks: not run (the project is on another Mac)"), and a task that is
/// working there is failed here with an Inbox item "Interrupted: Tern was closed while this was working".
#[gpui_kit::test]
fn review_065_starting_tern_leaves_the_machines_team_alone(cx: &mut TestAppContext) {
    use crate::core::team::{InboxItem, TeamTask};
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, h, ws, _root, _root_h, phone, evs, bin, _pump) = rv65_team_window(cx, "rv65-boot");
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    // what the window last read from the machine before Tern was quit: a task still working, a report held for the checks
    cx.update(|cx| ws.update(cx, |w, cx| {
        // (the manager's tab is in this window, as when the window made the session; the stand-in Claude keeps no
        // transcript, so the window does not add it by itself here)
        let sid = w.team_new_session(&pid, "Manager", None, None, None, false, cx).unwrap();
        let p = w.project_by_id_mut(&pid).unwrap();
        if let Some(s) = p.sessions.iter_mut().find(|s| s.id == sid) { s.id = "tm".into(); }
        p.checks = vec!["true".into()];
        p.team.push(TeamTask { id: "t-now".into(), from: "tm".into(), to: "tw".into(), title: "Still going".into(), brief: "x".into(), status: "working".into(), created: 1, ..Default::default() });
        p.inbox.insert(0, InboxItem { id: "i-held".into(), kind: "task".into(), title: "Worker · Held".into(), summary: "held report".into(), sid: Some("tw".into()), task: Some("t-held".into()), files: vec!["/x/a.txt".into()], state: "new".into(), created: 1, hold: Some(("tm".into(), "📬 Report from Worker · Held (task t-held)\n\nheld report".into())), ..Default::default() });
        w.team_reconcile(cx);
    }));
    let sent = |e: &Rv65Evs| e.lock().unwrap().iter().any(|(s, x)| s == "tm" && matches!(x, crate::core::remote::proto::SessEv::Line(l) if l.contains("held report")));
    for _ in 0..40 { wait_live(cx, h, "", |_| true); if sent(&evs) { break } std::thread::sleep(std::time::Duration::from_millis(100)); }
    let (to_manager, local) = (sent(&evs), cx.read(|cx| { let p = ws.read(cx).project_by_id(&pid).unwrap(); (p.team.iter().find(|t| t.id == "t-now").map(|t| t.status.clone()).unwrap_or_default(), p.inbox.iter().any(|i| i.summary.contains("Interrupted: Tern was closed"))) }));
    let line = evs.lock().unwrap().iter().find_map(|(s, x)| if let (true, crate::core::remote::proto::SessEv::Line(l)) = (s == "tm", x) { l.contains("held report").then(|| l.chars().take(300).collect::<String>()) } else { None });
    // (what the window did with the report it "released": taken off the item, and written into the manager's chat here)
    let (taken, in_chat) = cx.read(|cx| { let w = ws.read(cx); (w.project_by_id(&pid).unwrap().inbox.iter().find(|i| i.id == "i-held").is_some_and(|i| i.hold.is_none()), w.sess("tm").map(|s| format!("{:?} queued {:?}", s.convo.msgs.iter().rev().take(2).collect::<Vec<_>>(), s.convo.queued.iter().map(|q| q.text.chars().take(80).collect::<String>()).collect::<Vec<_>>())).unwrap_or_default().chars().take(500).collect::<String>()) });
    rv65_done(&home, &phone, &bin);
    println!("OBS the manager on the machine got: {line:?}; the report taken off the item here: {taken}; the manager's chat here: {in_chat}; the working task here: {}; an \"Interrupted\" item: {}", local.0, local.1);
    assert!(!to_manager && !taken, "the laptop released the machine's held report itself (taken off the item: {taken}; reached the manager: {line:?})");
    assert!(local.0 == "working" && !local.1, "the laptop failed a task that is working on the machine ({}), Inbox item: {}", local.0, local.1);
}

/// Automations still run in the window (0.6.6 moves them). What they put in the Inbox of a server project (a run's
/// result, "… asks you") is in the window's list only, and the next read of the machine's team (every 30 s) replaces
/// the whole list: the item is gone.
#[gpui_kit::test]
fn review_065_an_automations_inbox_item_stays_in_a_server_project(cx: &mut TestAppContext) {
    use crate::core::team::InboxItem;
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, h, ws, root, _root_h, phone, _evs, bin, _pump) = rv65_team_window(cx, "rv65-auto");
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    cx.update(|cx| ws.update(cx, |w, cx| w.inbox_add(&pid, InboxItem { id: "i-ask".into(), kind: "ask".into(), title: "Nightly asks you".into(), summary: "Deploy it?".into(), state: "new".into(), created: 1, ..Default::default() }, cx)));
    rv65_sync(cx, h, &ws, &root);
    let kept = cx.read(|cx| ws.read(cx).project_by_id(&pid).unwrap().inbox.iter().any(|i| i.id == "i-ask"));
    rv65_done(&home, &phone, &bin);
    assert!(kept, "the automation's question is gone from the Inbox after the window read the machine's team");
}

/// Re-check of 0.6.5 (B12's second part): an automation's Send step hands its task to the machine with the run's id,
/// and the mirror calls auto_report for a task with a run that finished there. The machine's team_send does not keep
/// the run, and the mirror replaces the window's list with the machine's: the run's id is gone at the first read, so
/// auto_report is never called and "Wait for the report" has nothing to find.
#[gpui_kit::test]
fn recheck_065_an_automations_task_keeps_its_run_on_a_server_project(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, h, ws, root, _root_h, phone, _evs, bin, _pump) = rv65_team_window(cx, "rc65-run");
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let sent = cx.update(|cx| ws.update(cx, |w, cx| w.team_send(&pid, None, "tw", "Nightly · tidy", "Tidy the folder again", Some("run-1".into()), cx).map(|t| t.id)));
    let tid = sent.clone().unwrap_or_default();
    let at_once = cx.read(|cx| ws.read(cx).project_by_id(&pid).unwrap().team.iter().find(|t| t.id == tid).and_then(|t| t.run.clone()));
    let mut after = (String::new(), None);
    for _ in 0..40 {
        rv65_sync(cx, h, &ws, &root);
        after = cx.read(|cx| ws.read(cx).project_by_id(&pid).unwrap().team.iter().find(|t| t.id == tid).map(|t| (t.status.clone(), t.run.clone())).unwrap_or_default());
        if after.0 == "done" { break }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    rv65_done(&home, &phone, &bin);
    println!("OBS the automation's task {sent:?}: its run right after the send {at_once:?}; after the window read the machine's team: {after:?}");
    assert!(sent.is_ok() && at_once.as_deref() == Some("run-1"), "the set-up: {sent:?}, {at_once:?}");
    assert!(after.1.as_deref() == Some("run-1"), "the task lost its run ({after:?}): the automation's run never gets its report");
}

/// Re-check of 0.6.5 (B11 again): closing a worker's tab (close_session → team_task_gone → team_cancel_by) has no
/// guard for a project whose team the machine runs. The window cancels the worker's tasks in its own copy, writes the
/// "cancelled" report into the manager's session itself, and ends the worker's Claude on the machine. On the machine
/// the task is never cancelled: it stays waiting (or working) for a session that is gone.
#[gpui_kit::test]
fn recheck_065_closing_a_workers_tab_cancels_its_tasks_on_the_machine(cx: &mut TestAppContext) {
    use crate::core::team::TeamTask;
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, h, ws, root, root_h, phone, evs, bin, _pump) = rv65_team_window(cx, "rc65-close");
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    // a task waits for the worker on the machine (as when the worker is busy)
    std::thread::sleep(std::time::Duration::from_millis(1200)); // (the set-up's own task has fully ended there)
    crate::core::remote::serverteam::edit(&home.host.inner, &root_h, |st| st.tasks.push(TeamTask { id: "t-q".into(), from: "tm".into(), to: "tw".into(), title: "Queued".into(), brief: "x".into(), status: "sent".into(), created: 5, ..Default::default() }));
    // (the manager's and the worker's tabs are in this window, as when the window made the sessions)
    cx.update(|cx| ws.update(cx, |w, cx| {
        for (title, id) in [("Manager", "tm"), ("Worker", "tw")] {
            let sid = w.team_new_session(&pid, title, None, None, None, false, cx).unwrap();
            if let Some(s) = w.project_by_id_mut(&pid).unwrap().sessions.iter_mut().find(|s| s.id == sid) { s.id = id.into(); }
        }
    }));
    rv65_sync(cx, h, &ws, &root);
    let mirrored = cx.read(|cx| ws.read(cx).project_by_id(&pid).unwrap().team.iter().find(|t| t.id == "t-q").map(|t| t.status.clone()).unwrap_or_default());
    cx.update(|cx| ws.update(cx, |w, cx| w.close_session("tw", cx)));
    let here = cx.read(|cx| ws.read(cx).project_by_id(&pid).unwrap().team.iter().find(|t| t.id == "t-q").map(|t| t.status.clone()).unwrap_or_default());
    // (the machine's own cancel report is right; one the laptop wrote is not: told apart by who wrote it)
    let told = |e: &Rv65Evs| e.lock().unwrap().iter().any(|(s, x)| s == "tm" && matches!(x, crate::core::remote::proto::SessEv::Line(l) if l.contains("cancelled") && l.contains("Queued") && !l.contains("\"by\":\"this machine\"")));
    for _ in 0..30 { wait_live(cx, h, "", |_| true); if told(&evs) { break } std::thread::sleep(std::time::Duration::from_millis(100)); }
    let by_laptop = told(&evs);
    let there = crate::core::remote::serverteam::load(&home.host.inner, &root_h).tasks.iter().find(|t| t.id == "t-q").map(|t| t.status.clone()).unwrap_or_default();
    let listed = crate::core::remote::host::reg_load(&home.dir.join(".remote")).iter().any(|e| e.sid == "tw");
    rv65_sync(cx, h, &ws, &root);
    let again = cx.read(|cx| ws.read(cx).project_by_id(&pid).unwrap().team.iter().find(|t| t.id == "t-q").map(|t| t.status.clone()).unwrap_or_default());
    rv65_done(&home, &phone, &bin);
    println!("OBS the task in the window before the close: {mirrored:?}; right after: {here:?}; the laptop wrote the \"cancelled\" report into the manager on the machine: {by_laptop}; on the machine the task is {there:?} and the worker is still in its list: {listed}; in the window after the next read: {again:?}");
    assert!(mirrored == "sent", "the set-up: {mirrored:?}");
    assert!(there != "sent" && !by_laptop, "the machine still has the closed worker's task as {there:?} (worker listed: {listed}); the laptop wrote the cancelled report itself: {by_laptop}");
}

/// The files of an Inbox item come from the machine as its own paths (/home/…/a.txt). The window shows and opens a
/// server project's files as tern://<machine>/…: the chip shows the whole path and a click opens a file of that name
/// on the laptop (none).
#[gpui_kit::test]
fn review_065_the_files_of_an_inbox_item_open_on_the_machine(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (home, _h, ws, root, _root_h, phone, _evs, bin, _pump) = rv65_team_window(cx, "rv65-files");
    let files = cx.read(|cx| ws.read(cx).project().unwrap().inbox.iter().find(|i| i.title.contains("Tidy up")).map(|i| i.files.clone()).unwrap_or_default());
    rv65_done(&home, &phone, &bin);
    let _ = root; assert!(!files.is_empty() && files.iter().all(|f| f.starts_with("tern://")), "the item's files are the machine's own paths: {files:?}");
}

// ---- Review of 0.6.7 (plans/review-0.6.7.md): each fails today for the reason in its name.
// Run one at a time: cargo test review_067_<name> -- --ignored --nocapture

/// B7. A wrong SSH password is answered with the first question again ("This server asks for a password: type it
/// below"), in the same words, with the box emptied: the "Wrong password" text is only shown when the install had
/// printed something, which a refused sign-in never has.
#[gpui_kit::test]
fn review_067_a_wrong_ssh_password_is_said_to_be_wrong(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("rv67-pw", "/usr/bin/false");
    let d = home.dir.join("ssh-bin"); std::fs::create_dir_all(&d).unwrap();
    let ssh = d.join("ssh");
    std::fs::write(&ssh, format!("#!/bin/sh\n[ -n \"$SSH_ASKPASS\" ] || {{ echo 'dev@box: Permission denied (publickey,password).' >&2; exit 255; }}\npw=$(\"$SSH_ASKPASS\" 'password:')\n[ \"$pw\" = hunter22 ] || {{ echo 'Permission denied, please try again.' >&2; echo 'dev@box: Permission denied (publickey,password).' >&2; exit 255; }}\necho 'tern-pair:{}:ABCD-EFGH-JKMN'\n", home.id)).unwrap();
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    let _sg = crate::core::serversetup::SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *crate::core::serversetup::TEST_SSH.lock().unwrap() = Some(ssh.to_string_lossy().to_string());
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-ssh");
    let (si, pi) = cx.read(|cx| { let d = ws.read(cx).remote.dlg.as_ref().unwrap(); (d.ssh.clone(), d.ssh_pw.clone()) });
    cx.update_window(h, |_, window, cx| si.update(cx, |s, cx| s.set_value("dev@localhost", window, cx))).unwrap();
    frame(cx, h);
    rc_into_view(cx, h, "rc-ssh-go");
    click(cx, h, "rc-ssh-go");
    wait_for(cx, h, "the password is asked for", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.ssh_need_pw && !d.ssh_busy)));
    let first = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.err.clone())).unwrap_or_default();
    cx.update_window(h, |_, window, cx| pi.update(cx, |s, cx| s.set_value("not-the-password", window, cx))).unwrap();
    frame(cx, h);
    rc_into_view(cx, h, "rc-ssh-go");
    click(cx, h, "rc-ssh-go");
    wait_for(cx, h, "ssh answered the wrong password", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| !d.ssh_busy && d.err.is_some())));
    let second = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.err.clone())).unwrap_or_default();
    *crate::core::serversetup::TEST_SSH.lock().unwrap() = None;
    let _ = crate::core::remote::take_ui();
    assert!(first.contains("asks for a password"), "first: {first}");
    assert!(second.contains("Wrong password"), "after a wrong password the dialog says the same as before it was typed: {second:?}");
}

/// B8. A codespace made in the dialog is remembered with 30 minutes whatever GitHub says (`cs_create` passes 30), so
/// the globe's menu says "stops after 30 min idle" for one that stops after 4 hours (or after 5 minutes).
/// Check (passes): nothing is created before "Create and connect".
#[gpui_kit::test]
fn review_067_a_new_codespace_is_remembered_with_its_own_idle_time(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // the repository's seed on this device; the stand-in server has the key a codespace of that name gets from it
    crate::core::db::keychain::set("tern-codespace-seed-42", &hex::encode([11u8; 32])).unwrap();
    let home = crate::core::remote::testkit::home_keyed("rv67-cs", "/usr/bin/false", Some(crate::core::github::codespace_key(&[11u8; 32], "shop-y2").to_bytes()));
    let d = home.dir.join("gh-api");
    let y2 = cs_json("shop-y2", "Available", 240, crate::core::github::DEVCONTAINER);
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") if [ -f "$B/made" ]; then r list2 200; else r list0 200; fi ;;
  "GET https://api.github.com/repos/octo/shop/codespaces/machines") r machines 200 ;;
  "PUT https://api.github.com/repos/octo/shop/contents/.devcontainer/tern/devcontainer.json") touch "$B/setup"; r empty 201 ;;
  "GET https://api.github.com/repos/octo/shop/contents/.devcontainer/tern/devcontainer.json") if [ -f "$B/setup" ]; then r cfg 200; else r none 404; fi ;;
  "POST https://api.github.com/repos/octo/shop/codespaces") touch "$B/made"; r y2 201 ;;
  "GET https://api.github.com/user/codespaces/shop-y2") r y2 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) r empty 201 ;;
"#, &[("user", json!({"login": "octo"})), ("list0", json!({"codespaces": []})), ("list2", json!({"codespaces": [y2.clone()]})), ("y2", y2.clone()), ("none", json!({"message": "Not Found"})),
        ("machines", json!({"machines": [{"name": "basicLinux32gb", "display_name": "2 cores, 8 GB RAM, 32 GB storage"}]})), ("cfg", tern_file(crate::core::github::CFG_VERSION)), ("repo", json!({"id": 42})), ("pk", github_pk())]);
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    wait_for(cx, h, "the codespaces", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.is_some())));
    let repo = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().unwrap().cs.as_ref().unwrap().repo.clone());
    cx.update_window(h, |_, window, cx| repo.update(cx, |s, cx| s.set_value("octo/shop", window, cx))).unwrap();
    frame(cx, h);
    rc_into_view(cx, h, "rc-cs-new");
    click(cx, h, "rc-cs-new");
    wait_for(cx, h, "the sizes and the cost", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.machines.as_ref().is_some_and(|m| m.is_ok()))));
    let made = || std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("POST https://api.github.com/repos/octo/shop/codespaces");
    let asked_first = !made();
    frame(cx, h);
    rc_into_view(cx, h, "rc-cs-create");
    click(cx, h, "rc-cs-create");
    // the repository is not set up for Tern yet: asked first (one commit), nothing made or written before the answer
    wait_for(cx, h, "the question to set it up", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.setup_ask.is_some())));
    frame(cx, h);
    let asked_setup_first = !made() && !std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("PUT https://api.github.com/repos/octo/shop/contents");
    rc_into_view(cx, h, "rc-cs-ask-yes");
    click(cx, h, "rc-cs-ask-yes");
    wait_for(cx, h, "connected to the new codespace", |cx| cx.read(|cx| { let w = ws.read(cx); w.remote.states.get(&home.id).is_some_and(|s| s.online()) || w.remote.dlg.as_ref().is_some_and(|d| d.err.is_some()) }));
    let m = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().find(|m| m.id == home.id).cloned());
    let err = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.err.clone()));
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    assert!(asked_first, "nothing is created before the question");
    assert!(asked_setup_first, "the setup commit is asked first");
    assert!(calls.contains(&format!("POST https://api.github.com/repos/octo/shop/codespaces {{\"devcontainer_path\":\"{}\",\"idle_timeout_minutes\":240,\"machine\":\"basicLinux32gb\"}}", crate::core::github::DEVCONTAINER)), "made from Tern's configuration, 4 hours idle: {calls} {err:?}");
    let m = m.unwrap_or_else(|| panic!("remembered ({err:?})"));
    assert_eq!((m.codespace.as_str(), m.idle_min), ("shop-y2", 240), "GitHub stops this one after 4 hours; the globe's menu says {} min", m.idle_min);
    assert_eq!(crate::core::codespaces::stop_words(m.idle_min), "4 hours after it starts (work through Tern is not counted as use)");
    assert!(crate::core::codespaces::stop_words(30).starts_with("30 min after"));
}

/// B9. The Connect dialog is at most 600 points high and does not scroll. With "Work in a GitHub codespace…" open its
/// own buttons (Cancel, Connect) and "Install it over SSH…" are below its edge: half cut with no codespace, gone
/// with one or more. TERN_RV067_N (codespaces, default 8) and TERN_RV067_H (window height, default 720) try others.
#[gpui_kit::test]
fn review_067_the_connect_dialog_keeps_its_buttons_in_reach(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("rv67-fit", "/usr/bin/false");
    let n: usize = std::env::var("TERN_RV067_N").ok().and_then(|x| x.parse().ok()).unwrap_or(8);
    let win_h: f32 = std::env::var("TERN_RV067_H").ok().and_then(|x| x.parse().ok()).unwrap_or(720.);
    let list: Vec<serde_json::Value> = (0..n).map(|i| cs_json(&format!("shop-x{i}"), "Shutdown", 30, crate::core::github::DEVCONTAINER)).collect();
    let gh = fake_github(&home.dir.join("gh-api"), r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": list}))]);
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    gh_on(Some(&gh), true);
    // a laptop-sized window
    let (h, ws) = open_sized(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})), 1280., win_h);
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    wait_for(cx, h, "the codespaces", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.as_ref().is_some_and(|l| l.as_ref().is_ok_and(|v| v.len() == n)))));
    frame(cx, h);
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied());
    let (first, last, new, ssh, cancel, go) = (get("rc-cs-go-0"), get(&format!("rc-cs-go-{}", n.saturating_sub(1))), get("rc-cs-new"), get("rc-ssh"), get("rc-cancel"), get("rc-go"));
    let _ = crate::core::remote::take_ui();
    let bottom = |b: Option<gpui_kit::Bounds<gpui_kit::Pixels>>| b.map(|b| b.origin.y + b.size.height);
    eprintln!("rc-cs-go-0 {first:?}\nrc-cs-go-7 {last:?}\nrc-cs-new {new:?}\nrc-ssh {ssh:?}\nrc-cancel {cancel:?}\nrc-go {go:?}");
    // the dialog starts at min(90, a tenth of the window) and is at most 600 high (ui/overlays.rs overlay_view, ov_max)
    // the dialog as drawn: wholly inside the window
    let dlg = get("rc-dlg").expect("the dialog is drawn");
    let (top, edge) = (f32::from(dlg.origin.y), f32::from(dlg.origin.y + dlg.size.height));
    assert!(edge <= win_h, "the dialog ends at {edge}, below the {win_h}-point window");
    // Cancel and Connect: in reach as it is drawn
    // (0.10.0) Connect belongs to the Mac or Tern Server tab; a codespace connects with its own button
    let _ = go;
    for (name, b) in [("Cancel", cancel)] {
        let y = bottom(b).unwrap_or_else(|| panic!("{name} is not drawn at all"));
        assert!(y <= px(edge + 1.), "{name} ends at y {y:?} with {n} codespaces in a {win_h}-point window: the dialog ends at {edge}");
    }
    // the rest: in reach once the dialog's body is scrolled to it
    let _ = (new, ssh);
    // (0.10.0) the SSH install is a tab of its own now (rc-tab-ssh), not a link below the codespaces
    rv067_reach(cx, h, top, edge, &[("the last codespace's Connect", format!("rc-cs-go-{}", n.saturating_sub(1))), ("Next… (new codespace)", "rc-cs-new".into())]);
    gh_on(None, false);
    // and a row keeps its height (rows squeezed into each other are no better)
    assert!(n == 0 || first.zip(last).is_some_and(|(a, b)| a.size.height >= px(27.) && b.size.height >= px(27.)), "the rows are squeezed: {first:?} {last:?}");
}

/// B9, the SSH part alone: while an install runs (eight lines of its output) on a server that asked for a password.
#[gpui_kit::test]
fn review_067_the_connect_dialog_keeps_its_buttons_in_reach_during_an_install(cx: &mut TestAppContext) {
    let win_h: f32 = std::env::var("TERN_RV067_H").ok().and_then(|x| x.parse().ok()).unwrap_or(720.);
    let (h, ws) = open_sized(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})), 1280., win_h);
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-ssh");
    // TERN_RV067_PLAIN=1: the SSH part as it opens (no password box, no output yet)
    if std::env::var("TERN_RV067_PLAIN").is_err() { cx.update_window(h, |_, _, cx| ws.update(cx, |w, cx| { if let Some(d) = w.remote.dlg.as_mut() { d.ssh_need_pw = true; d.ssh_lines = (0..std::env::var("TERN_RV067_LINES").ok().and_then(|x| x.parse().ok()).unwrap_or(8)).map(|i| format!("line {i} of the install")).collect(); d.err = Some("Wrong password, or this server does not take passwords: try again, or set up an SSH key".into()); } cx.notify(); })).unwrap(); }
    frame(cx, h);
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied());
    let (install, cancel, go) = (get("rc-ssh-go"), get("rc-cancel"), get("rc-go"));
    eprintln!("rc-ssh-go {install:?}\nrc-cancel {cancel:?}\nrc-go {go:?}");
    // the dialog as drawn: wholly inside the window
    let dlg = get("rc-dlg").expect("the dialog is drawn");
    let (top, edge) = (f32::from(dlg.origin.y), f32::from(dlg.origin.y + dlg.size.height));
    assert!(edge <= win_h, "the dialog ends at {edge}, below the {win_h}-point window");
    let _ = go; // (0.10.0) the SSH tab installs and connects with its own button
    for (name, b) in [("Cancel", cancel)] {
        let y = b.map(|b| b.origin.y + b.size.height).unwrap_or_else(|| panic!("{name} is not drawn at all"));
        assert!(y <= px(edge + 1.), "{name} ends at y {y:?} in a {win_h}-point window: the dialog ends at {edge}");
    }
    let _ = install;
    rv067_reach(cx, h, top, edge, &[("Install and connect", "rc-ssh-go".into())]);
}
/// Scroll the Connect dialog's body until this button is in view (above its footer), as a person would.
fn rc_into_view(cx: &mut TestAppContext, h: AnyWindowHandle, name: &str) {
    for _ in 0..60 {
        crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
        let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied());
        let (Some(b), Some(dlg), Some(foot)) = (get(name), get("rc-dlg"), get("rc-foot")) else { return };
        if b.origin.y >= dlg.origin.y + px(52.) && b.origin.y + b.size.height <= foot.origin.y { return }
        wheel(cx, h, point(dlg.origin.x + px(40.), dlg.origin.y + px(120.)), if b.origin.y + b.size.height > foot.origin.y { -60. } else { 60. });
    }
}
/// Each of these is wholly inside the dialog (between `top` and `edge`) at some point while its body is scrolled down.
fn rv067_reach(cx: &mut TestAppContext, h: AnyWindowHandle, top: f32, edge: f32, want: &[(&str, String)]) {
    let mut seen: std::collections::HashSet<String> = Default::default();
    let inside = |b: gpui_kit::Bounds<gpui_kit::Pixels>| b.origin.y >= px(top) && b.origin.y + b.size.height <= px(edge + 1.);
    for _ in 0..60 {
        crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
        for (_, k) in want { if crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).is_some_and(inside) { seen.insert(k.clone()); } }
        if want.iter().all(|(_, k)| seen.contains(k)) { return }
        if std::env::var("TERN_DBG_REACH").is_ok() { eprintln!("reach: {:?}", want.iter().map(|(_, k)| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).map(|b| b.origin.y))).collect::<Vec<_>>()); }
        wheel(cx, h, point(px(640.), px(top + 120.)), -80.);
    }
    for (name, k) in want { assert!(seen.contains(k), "{name} ({k}) never came into reach, also with the dialog scrolled"); }
}

// ---------------------------------------------------------------- added by the 0.7.0 review (reproductions)
#[cfg(test)]
fn rv070_probe(k: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> { crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied()).unwrap_or_else(|| panic!("{k} not drawn; drawn: {:?}", crate::ui::kit::PROBES.with(|p| p.borrow().keys().filter(|k| k.starts_with("u") || k.starts_with("s:")).cloned().collect::<Vec<_>>()))) }
#[cfg(test)]
fn rv070_cover(a: gpui_kit::Bounds<gpui_kit::Pixels>, b: gpui_kit::Bounds<gpui_kit::Pixels>) -> bool {
    a.origin.x < b.origin.x + b.size.width && b.origin.x < a.origin.x + a.size.width && a.origin.y < b.origin.y + b.size.height && b.origin.y < a.origin.y + a.size.height
}

/// REVIEW 0.7.0 (B2): Rewind and Edit sit on top of the bubble's text (absolute, top right). They were drawn only under
/// the mouse; now the last message you wrote always has them, so its text is covered for good: a short message
/// ("yes, go on") lies wholly behind the two buttons, a long one loses the end of its first line.
#[cfg(test)]
fn rv070_buttons_on_text(cx: &mut TestAppContext, name: &str, text: &str) {
    let (h, _ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"an answer"},{"kind":"user","text":text},{"kind":"text","text":"another"}]), json!({})));
    frame(cx, h); frame(cx, h);
    // (its buttons show when it is tapped: then they must not lie on its text)
    click(cx, h, "ub-2");
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    let (txt, bubble, rew, edit) = (rv070_probe("s:2:u"), rv070_probe("ub-2"), rv070_probe("ua-rew-2"), rv070_probe("ua-edit-2"));
    println!("OBS {name}: bubble {bubble:?}\n  text {txt:?}\n  Rewind {rew:?}\n  Edit {edit:?}");
    // the first line of the text: from the text's top, one line high
    let first = gpui_kit::Bounds { origin: txt.origin, size: size(txt.size.width, px(14. * 1.6)) };
    let mut wrong: Vec<String> = vec![];
    if rv070_cover(first, rew) || rv070_cover(first, edit) { wrong.push(format!("{name}: the buttons lie on the message's first line (text {txt:?}, Rewind {rew:?}, Edit {edit:?})")); }
    if rew.origin.x < bubble.origin.x { wrong.push(format!("{name}: Rewind starts left of its bubble ({rew:?} in {bubble:?})")); }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
#[gpui_kit::test]
fn review_070_the_last_messages_buttons_do_not_cover_a_short_message(cx: &mut TestAppContext) { rv070_buttons_on_text(cx, "short", "yes, go on"); }
#[gpui_kit::test]
fn review_070_the_last_messages_buttons_do_not_cover_a_long_messages_first_line(cx: &mut TestAppContext) {
    rv070_buttons_on_text(cx, "long", "please look at the login form again and make the error under the password field easier to read on a small screen, then run the tests");
}

/// REVIEW 0.7.0 (check): a press inside an older message both shows its buttons (the list is drawn again on the way
/// down) and still starts a selection there.
#[gpui_kit::test]
fn review_070_a_drag_inside_an_older_message_still_selects_its_text(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"first question about the login"},{"kind":"text","text":"an answer"},{"kind":"user","text":"second question"},{"kind":"text","text":"another"}]), json!({})));
    frame(cx, h); frame(cx, h);
    let a = rv070_probe("s:0:u");
    cx.update_window(h, |_, window, cx| window.hand_drag(point(a.origin.x + px(1.), a.origin.y + a.size.height / 2.), point(a.origin.x + a.size.width - px(1.), a.origin.y + a.size.height / 2.), cx)).unwrap();
    cx.run_until_parked(); frame(cx, h);
    let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    println!("OBS copied by the drag: {clip:?}; tapped: {:?}", cx.read(|cx| ws.read(cx).panes_ui.values().map(|u| u.tapped).collect::<Vec<_>>()));
    assert!(clip.contains("first question about the login"), "copied: {clip:?}");
    // a double click on a word still picks the word
    let b = rv070_probe("s:0:u");
    let at = point(b.origin.x + px(12.), b.origin.y + b.size.height / 2.);
    cx.update_window(h, |_, window, cx| { window.hand_drag(at, at, cx); }).unwrap();
    cx.run_until_parked();
}

/// REVIEW 0.7.0 (R): a press anywhere in an older message (to select its text with a mouse too) leaves its Rewind and
/// Edit on top of its text until another message is pressed: nothing takes them away again.
#[gpui_kit::test]
fn review_070_a_press_elsewhere_hides_an_older_messages_buttons_again(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"an answer"},{"kind":"user","text":"second question"},{"kind":"text","text":"another"}]), json!({})));
    frame(cx, h); frame(cx, h);
    click(cx, h, "ub-0");
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("ua-edit-0")), "shown after the press");
    // a press on Claude's answer below it
    let m = crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.contains("s:1:md")).map(|(_, b)| *b)).expect("the answer");
    let c = point(m.origin.x + px(4.), m.origin.y + m.size.height / 2.);
    cx.update_window(h, |_, window, cx| window.hand_drag(c, c, cx)).unwrap();
    cx.run_until_parked();
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    let still = crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("ua-edit-0"));
    println!("OBS tapped after a press elsewhere: {:?}", cx.read(|cx| ws.read(cx).panes_ui.values().map(|u| u.tapped).collect::<Vec<_>>()));
    assert!(!still, "the older message's buttons are still on its text");
}

/// REVIEW 0.7.0 (B3): "almost full" is under 5 GB free or under 5%. A small server disk (10 GB, 20 GB: the usual small
/// cloud machine or a container) is under 5 GB free while half empty: the globe menu says "(almost full)" in amber for
/// ever, and the machine (the same rule in host::watch_disk) writes "almost out of disk" into every project's notices
/// every 6 hours.
#[test]
fn review_070_a_small_disk_that_is_half_empty_is_not_almost_full() {
    let (w, low) = Workspace::load_words(&json!({ "load": 0.2, "cpus": 2, "disk_free_gb": 4.9, "disk_total_gb": 10.0 }));
    println!("OBS {w}");
    assert!(!low, "half of a 10 GB disk is free: {w}");
}

// ---------------------------------------------------------------- added by the re-check of 0.7.0 + 0.7.1
/// RE-CHECK (B1): after a tap on a message, a tap on its Edit puts the message's text in the box.
#[gpui_kit::test]
fn recheck_071_edit_under_a_tapped_message_works(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"an answer"},{"kind":"user","text":"second question"},{"kind":"text","text":"another"}]), json!({})));
    frame(cx, h); frame(cx, h);
    click(cx, h, "ub-0");
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    println!("OBS bubble {:?}, Edit {:?}, the answer below {:?}", rv070_probe("ub-0"), rv070_probe("ua-edit-0"), crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.contains("s:1:md")).map(|(_, b)| *b)));
    click(cx, h, "ua-edit-0");
    frame(cx, h);
    assert_eq!(draft(cx, &ws), "first question", "Edit put the message in the box");
}

/// RE-CHECK (B1, the mouse): Rewind and Edit show under a message while the mouse is over it, 24 points below the
/// row. The mouse has to leave the message to reach them: they must still be there and take the click.
#[gpui_kit::test]
fn recheck_071_the_mouse_reaches_edit_under_a_message(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"an answer"},{"kind":"user","text":"second question"},{"kind":"text","text":"another"}]), json!({})));
    frame(cx, h); frame(cx, h);
    let b = rv070_probe("ub-0");
    let ev = |cx: &mut TestAppContext, e: PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); cx.run_until_parked(); frame(cx, h); };
    let mv = |cx: &mut TestAppContext, p: gpui_kit::Point<gpui_kit::Pixels>| ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button: None, modifiers: Modifiers::default() }));
    // over the message, then down onto Edit (the right button of the row under the bubble), a few points at a time
    let over = point(b.origin.x + b.size.width - px(20.), b.origin.y + b.size.height / 2.);
    mv(cx, over);
    let edit = point(b.origin.x + b.size.width - px(20.), b.origin.y + b.size.height + px(10.));
    let mut y = over.y;
    while y < edit.y { y += px(3.); mv(cx, point(edit.x, y.min(edit.y))); }
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: edit, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: edit, modifiers: Modifiers::default(), click_count: 1 }));
    frame(cx, h);
    let by_mouse = draft(cx, &ws);
    println!("OBS bubble {b:?}; clicked at {edit:?}; the box has {by_mouse:?}; tapped {:?}", cx.read(|cx| ws.read(cx).panes_ui.values().map(|u| u.tapped).collect::<Vec<_>>()));
    // the same press and release on Edit after a tap on the message (the control: these events do click a button)
    click(cx, h, "ub-0");
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    let e2 = rv070_probe("ua-edit-0");
    let at = point(e2.origin.x + e2.size.width / 2., e2.origin.y + e2.size.height / 2.);
    mv(cx, at);
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }));
    frame(cx, h);
    println!("OBS after a tap, the same click on Edit at {at:?}: the box has {:?}", draft(cx, &ws));
    assert_eq!(draft(cx, &ws), "first question", "the control: Edit after a tap");
    assert_eq!(by_mouse, "first question", "the click on Edit under the message, reached with the mouse, did nothing");
}

// ---------------------------------------------------------------- review 0.7.2 (tests only; all ignored)
// Run one at a time: cargo test review_072_<name> -- --ignored --nocapture
#[cfg(test)]
fn rv072_repo(name: &str) -> (std::path::PathBuf, String) {
    let root = std::env::temp_dir().join(format!("tern-uitest-rv072-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
    let r = root.to_string_lossy().to_string();
    (root, r)
}
#[cfg(test)]
fn rv072_git(r: &str, a: &[&str]) -> String {
    let o = std::process::Command::new("git").arg("-C").arg(r).args(["-c", "user.email=t@t", "-c", "user.name=t", "-c", "commit.gpgsign=false"]).args(a).output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}
#[cfg(test)]
fn rv072_lines(n: usize) -> String { (1..=n).map(|i| format!("line {i}\n")).collect() }

/// REVIEW 0.7.2 (B1): Review of something else than "the working tree against HEAD" (a turn's changes, an Inbox
/// item's, a worktree session's) shows the same ↶ marks, and a tap on one reverts by line number in the project's
/// working tree against HEAD: another diff. Here the last commit changed line 2; line 3 has work that is not
/// committed. A tap on the ↶ of the commit's change throws that work away (and leaves the commit's change).
#[gpui_kit::test]
fn review_072_a_revert_mark_in_a_review_of_a_turn_leaves_other_work_alone(cx: &mut TestAppContext) {
    let (root, r) = rv072_repo("req");
    std::fs::write(root.join("f.txt"), rv072_lines(30)).unwrap();
    rv072_git(&r, &["init", "-q"]); rv072_git(&r, &["add", "."]); rv072_git(&r, &["commit", "-qm", "first"]);
    std::fs::write(root.join("f.txt"), rv072_lines(30).replace("line 2\n", "LINE TWO (the turn)\n")).unwrap();
    rv072_git(&r, &["commit", "-qam", "the turn"]);
    // work of the user's own, not committed
    std::fs::write(root.join("f.txt"), rv072_lines(30).replace("line 2\n", "LINE TWO (the turn)\n").replace("line 3\n", "MINE, NOT COMMITTED\n")).unwrap();
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(r);
    let (h, ws) = open(cx, st);
    let req = crate::ui::review::ReviewReq { title: "This turn".into(), cwd: r.clone(), a: "HEAD~1".into(), b: Some("HEAD".into()), files: vec![], wt_sid: None };
    cx.update(|cx| ws.update(cx, |w, cx| { w.refresh_git(); w.review = Some(req); w.center = crate::ui::shell::Center::Review; cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); frame(cx, h);
    let marks = cx.read(|cx| ws.read(cx).review_ui.as_ref().map(|u| u.hunks.clone()).unwrap_or_default());
    let shown = crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("rvh-0"));
    println!("OBS the review's changes: {marks:?}; ↶ drawn: {shown}; \"Revert selection\" drawn: {}", crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("rv-revsel")));
    if shown { click(cx, h, "rvh-0"); }
    let now = std::fs::read_to_string(root.join("f.txt")).unwrap();
    let toast = cx.read(|cx| ws.read(cx).toast.clone());
    println!("OBS after the tap: the message {toast:?}; lines 2 and 3: {:?}", now.lines().skip(1).take(2).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&root);
    assert!(now.contains("MINE, NOT COMMITTED"), "the tap on the turn's ↶ reverted work that is not part of the turn");
    assert!(!shown, "a Review of commits has no \"Revert selection\" (it cannot revert them), but it has ↶");
}

/// REVIEW 0.7.2 (B2): the ↶ marks are read from the patch's text by its line prefixes; real git output has more in
/// it. Checked against git itself: a name with a space, a folder called `b`, a name git quotes, a change that only
/// deletes the file's last lines, a new (untracked) file, and a removed line that starts with "-- " (an SQL comment).
#[test]
fn review_072_the_revert_marks_match_what_git_says() {
    let (root, r) = rv072_repo("hunks");
    std::fs::create_dir_all(root.join("b")).unwrap();
    for f in ["my file.txt", "b/inner.txt", "café.txt", "tail.txt", "q.sql"] { std::fs::write(root.join(f), rv072_lines(30)).unwrap(); }
    std::fs::write(root.join("q.sql"), rv072_lines(30).replace("line 5\n", "-- an old note\n")).unwrap();
    rv072_git(&r, &["init", "-q"]); rv072_git(&r, &["add", "."]); rv072_git(&r, &["commit", "-qm", "first"]);
    for f in ["my file.txt", "b/inner.txt", "café.txt"] { std::fs::write(root.join(f), rv072_lines(30).replace("line 2\n", "LINE TWO\n")).unwrap(); }
    std::fs::write(root.join("tail.txt"), rv072_lines(27)).unwrap();
    std::fs::write(root.join("q.sql"), rv072_lines(30).replace("line 5\n", "")).unwrap();
    std::fs::write(root.join("new.txt"), "a new file\nof two lines\n").unwrap();
    let patch = crate::core::review::patch_for(&r, None).unwrap();
    let hunks = crate::ui::review::patch_hunks(&patch);
    let files: Vec<String> = gpui_component::diff::DiffFile::parse(&patch).unwrap_or_default().iter().map(|f| f.path().to_string()).collect();
    println!("OBS the files as the diff view names them: {files:?}\nOBS the marks: {hunks:?}");
    let mut wrong: Vec<String> = vec![];
    // (a new file has no ↶: Reject file is its way)
    if hunks.iter().any(|h| h.0 == "new.txt") { wrong.push("new.txt: a ↶ on a new file".into()); }
    for f in ["my file.txt", "b/inner.txt", "café.txt", "tail.txt", "q.sql"] {
        if !files.iter().any(|x| x == f) { println!("OBS (the diff view itself names no file {f:?})"); }
        if !hunks.iter().any(|h| h.0 == f) { wrong.push(format!("{f}: no mark carries this name; the marks' names: {:?}", hunks.iter().map(|h| h.0.clone()).collect::<Vec<_>>())); }
    }
    // a change that deletes the file's last lines: its mark needs a line of the file as it is now to sit on
    if let Some(h) = hunks.iter().find(|h| h.0 == "tail.txt") { if h.1 > 27 { wrong.push(format!("tail.txt: the mark is on line {} of a file that now has 27 lines (never drawn)", h.1)); } }
    // a removed line "-- an old note" reads "--- an old note" in the patch
    if let Some(h) = hunks.iter().find(|h| h.0 == "q.sql") { if h.1 != 5 { wrong.push(format!("q.sql: the change is at line 5, its mark at line {}", h.1)); } }
    // a new file: its mark is drawn, and a tap says…
    if let Some(h) = hunks.iter().find(|h| h.0 == "new.txt") {
        let res = crate::core::review::revert_lines(&r, "new.txt", h.2, h.3, true);
        println!("OBS a tap on the new file's mark: {res:?}; the file is there: {}", root.join("new.txt").exists());
        if res.is_err() { wrong.push(format!("new.txt: a mark is drawn on a new file and a tap answers {res:?}")); }
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// REVIEW 0.7.2 (B3): a file that was renamed (git mv) and then changed in one line. Its ↶ asks git for the diff of
/// the new name alone; there the file is all new, so "this change" is the whole file, and reverting it deletes it.
#[test]
fn review_072_a_revert_mark_in_a_renamed_file_keeps_the_file() {
    let (root, r) = rv072_repo("rename");
    std::fs::write(root.join("old.txt"), rv072_lines(30)).unwrap();
    rv072_git(&r, &["init", "-q"]); rv072_git(&r, &["add", "."]); rv072_git(&r, &["commit", "-qm", "first"]);
    rv072_git(&r, &["mv", "old.txt", "new.txt"]);
    std::fs::write(root.join("new.txt"), rv072_lines(30).replace("line 2\n", "LINE TWO\n")).unwrap();
    rv072_git(&r, &["add", "-A"]);
    let patch = crate::core::review::patch_for(&r, None).unwrap();
    let hunks = crate::ui::review::patch_hunks(&patch);
    println!("OBS the patch's head: {:?}\nOBS the marks: {hunks:?}", patch.lines().take(7).collect::<Vec<_>>());
    // (fixed: a renamed file has no ↶ — Reject file is its way — and a revert of its lines is refused)
    assert!(!hunks.iter().any(|h| h.0 == "new.txt"), "no ↶ on a renamed file: {hunks:?}");
    let h = ("new.txt".to_string(), 2usize, 2usize, 2usize);
    let res = crate::core::review::revert_lines(&r, &h.0, h.2, h.3, true);
    assert!(res.as_ref().is_err_and(|e| e.contains("new or renamed")), "{res:?}");
    let (there, old) = (root.join("new.txt").exists(), root.join("old.txt").exists());
    let text = std::fs::read_to_string(root.join("new.txt")).unwrap_or_default();
    println!("OBS the tap: {res:?}; new.txt is there: {there}; old.txt is there: {old}; git status: {:?}", rv072_git(&r, &["status", "--short"]));
    let _ = std::fs::remove_dir_all(&root);
    assert!(there, "one line was changed in new.txt; reverting that change deleted the file ({res:?})");
    assert!(text.contains("LINE TWO\n") && text.lines().count() == 30, "the revert was refused and the file is as it was: {} lines", text.lines().count());
}

/// REVIEW 0.7.2 (B4): Paste (Cut, Undo…) from Find Action always goes to the open file, wherever the cursor was. With
/// the cursor in the message box, the clipboard lands in the source file and the box stays empty.
#[gpui_kit::test]
fn review_072_paste_from_find_action_goes_where_the_cursor_was(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_with(cx, "const a = 1;\n");
    cx.update_window(h, |_, window, cx| { window.activate_window(); let i = ws.read(cx).panes_ui["s"].input.clone(); i.update(cx, |s, cx| s.focus(window, cx)); }).unwrap();
    frame(cx, h);
    input(cx, h, "look at ");
    assert_eq!(draft(cx, &ws), "look at ", "the control: the cursor is in the message box");
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("THE-CLIPBOARD".into()));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("GotoAction", window, cx))).unwrap();
    frame(cx, h);
    input(cx, h, "Paste"); frame(cx, h);
    press(cx, h, "enter"); frame(cx, h); frame(cx, h);
    let file = cx.read(|cx| ws.read(cx).editors.docs[&path].state.read(cx).value().to_string());
    let boxed = draft(cx, &ws);
    println!("OBS the message box: {boxed:?}; the file: {file:?}; overlay open: {}", cx.read(|cx| ws.read(cx).overlay.is_some()));
    let _ = std::fs::remove_file(&path);
    assert!(!file.contains("THE-CLIPBOARD"), "the clipboard went into the source file: {file:?}");
    assert!(boxed.contains("THE-CLIPBOARD"), "the message box, where the cursor was, did not get it: {boxed:?}");
}

/// REVIEW 0.7.2 (check): with the cursor in the file, Paste, Select All, Cut and Undo from Find Action act on the file
/// right after the list closes.
#[gpui_kit::test]
fn review_072_the_edit_commands_from_find_action_reach_the_file(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_with(cx, "const a = 1;\n");
    let text = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.docs[&path].state.read(cx).value().to_string());
    let run = |cx: &mut TestAppContext, what: &str| {
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("GotoAction", window, cx))).unwrap();
        frame(cx, h); input(cx, h, what); frame(cx, h); press(cx, h, "enter"); frame(cx, h); frame(cx, h);
    };
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("PASTED ".into()));
    run(cx, "Paste");
    let after_paste = text(cx);
    run(cx, "Select All"); run(cx, "Cut");
    let after_cut = text(cx);
    let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    run(cx, "Undo");
    let after_undo = text(cx);
    println!("OBS after Paste {after_paste:?}; after Select All + Cut {after_cut:?} (clipboard {clip:?}); after Undo {after_undo:?}");
    let _ = std::fs::remove_file(&path);
    assert_eq!(after_paste, "PASTED const a = 1;\n", "Paste");
    assert_eq!(after_cut, "", "Select All, Cut");
    assert_eq!(clip, "PASTED const a = 1;\n", "Cut filled the clipboard");
    assert_eq!(after_undo, "PASTED const a = 1;\n", "Undo");
}

/// REVIEW 0.7.2 (B4): the six Edit commands are listed in Find Action everywhere, and do nothing without a word when
/// no file's editor is in front (Review, a web page, Databases, the chat alone).
#[gpui_kit::test]
fn review_072_an_edit_command_that_cannot_act_says_so(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"},{"kind":"text","text":"an answer to copy"}]), json!({})));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("GotoAction", window, cx))).unwrap();
    frame(cx, h); input(cx, h, "Select All"); frame(cx, h); press(cx, h, "enter"); frame(cx, h);
    let toast = cx.read(|cx| ws.read(cx).toast.clone());
    println!("OBS no file open; Select All from Find Action: the message is {toast:?}");
    assert!(toast.is_some(), "nothing happened and nothing was said");
}

/// REVIEW 0.7.2 (B5): "a 16-point grab area": the wider area is a child with no listener; the press is still taken
/// only inside the 8-point gap. A press 3 points beside it does not start a resize.
#[gpui_kit::test]
fn review_072_a_press_just_beside_the_resize_grip_grabs_it(cx: &mut TestAppContext) {
    let a = uitest_proj().join("a.py").to_string_lossy().to_string();
    let mut st = state(json!([]), json!({})); st["projects"][0]["tabs"] = json!([{"path": a}]); st["projects"][0]["active"] = json!(a);
    let (h, ws) = open(cx, st);
    frame(cx, h); frame(cx, h);
    let r = rv070_probe("rz-claude");
    let before = cx.read(|cx| ws.read(cx).saved.layout.claude);
    // the control: a drag that starts inside the gap
    let c = point(r.origin.x + r.size.width / 2., r.origin.y + px(100.));
    cx.update_window(h, |_, window, cx| window.hand_drag(c, point(c.x - px(55.), c.y), cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    let mid = cx.read(|cx| ws.read(cx).saved.layout.claude);
    // 3 points left of the gap (inside "16 points")
    let r = rv070_probe("rz-claude");
    let c = point(r.origin.x - px(3.), r.origin.y + px(100.));
    cx.update_window(h, |_, window, cx| window.hand_drag(c, point(c.x - px(55.), c.y), cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    let after = cx.read(|cx| ws.read(cx).saved.layout.claude);
    println!("OBS the grip is {:?} wide; the Claude panel: {before} → {mid} (a drag from inside the gap) → {after} (a drag from 3 points beside it)", r.size.width);
    assert!((mid - before).abs() > 20., "the control: a drag from inside the gap resizes");
    assert!((after - mid).abs() > 20., "a drag that starts 3 points beside the gap did not resize ({mid} → {after})");
}

/// REVIEW 0.7.2 (B6): the row's arrows always send ESC [ A. A program that asked for application cursor keys (the
/// keyboard path sends ESC O A then: "zsh's line editor, vim, less") gets the other form from the row.
#[gpui_kit::test]
fn review_072_the_key_rows_arrows_follow_application_cursor_mode(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("rv072keys", "/usr/bin/false");
    let d = home.dir.join("site"); std::fs::create_dir_all(&d).unwrap();
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    st["projects"][0]["root"] = json!(crate::core::remote::join(&home.id, &d.to_string_lossy()));
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.open_term(cx)));
    frame(cx, h);
    wait_for(cx, h, "the shell", |cx| cx.read(|cx| ws.read(cx).terms[0].pty.as_ref().is_some_and(|p| p.remote.is_some())));
    click(cx, h, "term-keys");
    let tid = cx.read(|cx| ws.read(cx).terms[0].id.clone());
    // a program that turns application cursor keys on and shows what it is sent
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.terms[0].pty.as_mut() { let _ = p.writer.write_all(b"printf '\\033[?1h'; cat -v\r"); let _ = p.writer.flush(); } }));
    wait_for(cx, h, "application cursor keys on", |cx| cx.read(|cx| ws.read(cx).terms[0].surf.screen().screen().application_cursor()));
    let by_keyboard = cx.update(|cx| ws.update(cx, |w, cx| w.term_key(&tid, &gpui_kit::Keystroke::parse("up").unwrap(), cx)));
    click(cx, h, "tk-up");
    wait_for(cx, h, "the arrow arrived", |cx| cx.read(|cx| { let s = ws.read(cx).terms[0].surf.screen().screen().contents(); s.contains("^[[A") || s.contains("^[OA") }));
    let screen = cx.read(|cx| ws.read(cx).terms[0].surf.screen().screen().contents());
    // ⇞ on an alternate screen (less, vim, Claude Code's own screen): what it does
    cx.update(|cx| ws.update(cx, |w, cx| { let p = &mut w.terms[0].surf.screen(); p.process(b"\x1b[?1049h"); let before = p.screen().scrollback(); cx.notify(); println!("OBS alternate screen: {}, scrollback before ⇞: {before}", p.screen().alternate_screen()); }));
    click(cx, h, "tk-pgup");
    let sb = cx.read(|cx| ws.read(cx).terms[0].surf.screen().screen().scrollback());
    println!("OBS the keyboard's ↑ in this mode sends {by_keyboard:?}; the row's ↑ arrived as {}; ⇞ on an alternate screen moved the view by {sb} lines and sent nothing", if screen.contains("^[OA") { "^[OA" } else { "^[[A" });
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.terms[0].pty.as_mut() { let _ = p.writer.write_all(b"\x03\x04"); let _ = p.writer.flush(); } }));
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    assert_eq!(by_keyboard.as_deref(), Some("\x1bOA"), "the control: the keyboard's arrow in application cursor mode");
    assert!(screen.contains("^[OA"), "the row's ↑ was sent as ESC [ A to a program in application cursor mode");
}

/// REVIEW 0.7.2 (check): ✓ in the tree's name box keeps the name (the tree's own test taps only ✕).
#[gpui_kit::test]
fn review_072_the_name_boxs_tick_keeps_the_name(cx: &mut TestAppContext) {
    let (st, root) = files_state("rv072tick");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.files_start_new(&root, false, window, cx))).unwrap();
    frame(cx, h);
    input(cx, h, "made-by-a-tap.txt"); frame(cx, h);
    click(cx, h, "t:ok");
    let made = std::path::Path::new(&format!("{root}/made-by-a-tap.txt")).exists();
    // the ⋯ of the selected row and what lies under it
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    let more = crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(k, _)| k.starts_with("t:more:")).map(|(k, b)| (k.clone(), *b)));
    println!("OBS ✓ made the file: {made}; the selected row's ⋯: {more:?}");
    let _ = std::fs::remove_dir_all(&root);
    assert!(made, "✓ did not make the file");
}

/// REVIEW 0.7.2 (check): the / menu and a tap. A tap on one of its rows takes that command (the menu is not closed
/// under the finger first); a tap outside it (on the conversation) closes it and keeps what was typed.
#[gpui_kit::test]
fn review_072_a_tap_in_the_slash_menu_takes_the_row_and_a_tap_outside_closes_it(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"an older prompt"},{"kind":"text","text":"ok"}]), json!({})));
    frame(cx, h); focus_box(cx, h, &ws);
    input(cx, h, "/mod"); frame(cx, h);
    let n = cx.update(|cx| ws.update(cx, |w, _| w.slash_items_pub("s").len()));
    assert!(n > 0, "the / menu is open");
    // a tap outside: on Claude's answer
    let m = crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(k, _)| k.contains("s:1:md")).map(|(_, b)| *b)).expect("the answer");
    let c = point(m.origin.x + px(4.), m.origin.y + m.size.height / 2.);
    cx.update_window(h, |_, window, cx| window.hand_drag(c, c, cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    let closed = cx.update(|cx| ws.update(cx, |w, _| w.slash_items_pub("s").is_empty()));
    let kept = draft(cx, &ws);
    // typing on opens it again; a tap on one of its rows takes that command
    focus_box(cx, h, &ws);
    let after_box_tap = cx.update(|cx| ws.update(cx, |w, _| w.slash_items_pub("s").len()));
    press(cx, h, "backspace"); press(cx, h, "backspace"); frame(cx, h);
    let rows: Vec<String> = cx.update(|cx| ws.update(cx, |w, _| w.slash_items_pub("s").into_iter().map(|x| x.0).collect()));
    assert!(rows.len() >= 2, "typing on opens the menu again: {rows:?}");
    // the rows have no probe: go up from the message box until the pointer is on a row of the menu (the lowest one in view)
    use gpui_kit::{Modifiers, MouseMoveEvent, PlatformInput};
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(k, _)| k.contains("s:1:md")).map(|(_, b)| *b)).expect("the answer");
    let (mut y, mut on) = (px(880.), None);
    while y > px(200.) && on.is_none() {
        y -= px(6.);
        let at = point(b.origin.x + px(120.), y);
        cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx); }).unwrap(); cx.run_until_parked(); frame(cx, h);
        let sel = cx.read(|cx| ws.read(cx).panes_ui["s"].sel);
        if sel != 0 { on = Some(at); println!("OBS the pointer is on row {sel} ({:?}) at {at:?}", rows.get(sel)); }
    }
    let at = on.expect("the pointer never came onto a row of the menu");
    let at = point(at.x, at.y - px(10.));
    let before = draft(cx, &ws);
    cx.update_window(h, |_, window, cx| window.hand_drag(at, at, cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    let (after, choice, open_now) = (draft(cx, &ws), cx.read(|cx| ws.read(cx).choice.as_ref().map(|c| c.kind)), cx.update(|cx| ws.update(cx, |w, _| w.slash_items_pub("s").len())));
    println!("OBS a tap outside closed it: {closed} (the box keeps {kept:?}); a tap in the box then: {after_box_tap} rows; after two backspaces the rows are {rows:?}; a tap on that row at {at:?}: the box {before:?} → {after:?}, a picker {choice:?}, rows now {open_now}");
    assert!(closed, "a tap outside did not close the / menu");
    assert_eq!(kept, "/mod", "what was typed stays");
    assert!(after != before || choice.is_some(), "a tap on a row of the / menu took nothing (closed under the finger?)");
}

/// REVIEW 0.7.2 (check): a tap on the grey suggestion's → takes it.
#[gpui_kit::test]
fn review_072_a_tap_on_the_suggestions_arrow_takes_it(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"},{"kind":"text","text":"ok"}]), json!({})));
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s") { s.convo.suggestion = Some("run the tests".into()); } cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    let drawn = crate::ui::kit::PROBES.with(|p| p.borrow().get("take-sug-s").copied());
    println!("OBS the → of the suggestion: {drawn:?}");
    click(cx, h, "take-sug-s");
    let got = draft(cx, &ws);
    println!("OBS the box after the tap: {got:?}");
    assert_eq!(got, "run the tests");
}

/// REVIEW 0.7.2 (check): the databases' ⋯ on the selected cell opens the cell's menu and lies inside its column; ✕ of
/// a cell being edited lies inside its column too and leaves the edit.
#[gpui_kit::test]
fn review_072_a_cells_menu_and_its_cancel_are_reached_by_a_tap(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("dbl", "local")]));
    st["projects"][0]["dbConsoles"] = json!([{"conn": "dbl", "db": "shop", "title": "paid", "sql": "SELECT 1", "auto": false}]);
    let (h, ws) = open(cx, st);
    click(cx, h, "rail-db");
    cx.update(|cx| ws.update(cx, |w, cx| { w.db.tabs[0].rows = Some(Ok(serde_json::from_value(json!({"cols": [{"name": "id", "ty": "long"}, {"name": "note", "ty": "string"}], "rows": [["10482", "a rather long note that fills the whole width of its column and more than that"], ["2", null]], "affected": 0, "more": false, "ms": 1, "last_id": 0})).unwrap())); w.db.tabs[0].sel = Some((0, 0)); cx.notify(); }));
    clear_probes(); frame(cx, h); frame(cx, h);
    let (col, more) = (rv070_probe("dbh-0"), rv070_probe("dbcell-more-0-0"));
    println!("OBS column 0 is x {:?}..{:?}; the ⋯ of its selected cell (value \"10482\", text from x {:?}) is {more:?}", col.origin.x, col.origin.x + col.size.width, col.origin.x + px(8.));
    click(cx, h, "dbcell-more-0-0");
    let menu = cx.read(|cx| ws.read(cx).db.menu.is_some());
    cx.update(|cx| ws.update(cx, |w, cx| { w.db.menu = None; cx.notify(); }));
    // a cell edit and its ✕
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let inp = cx.new(|cx| { let mut s = gpui_component::input::InputState::new(window, cx); s.set_value("10482", window, cx); s }); w.db.tabs[0].editing = Some((0, 0, inp)); cx.notify(); })).unwrap();
    clear_probes(); frame(cx, h); frame(cx, h);
    let no = crate::ui::kit::PROBES.with(|p| p.borrow().get("dbcell-no-0-0").copied());
    println!("OBS the ✕ of the cell edit: {no:?}");
    let inside = no.is_some_and(|b| b.origin.x >= col.origin.x && b.origin.x + b.size.width <= col.origin.x + col.size.width + px(1.) && b.size.width > px(4.));
    if no.is_some() { click(cx, h, "dbcell-no-0-0"); }
    let left = cx.read(|cx| ws.read(cx).db.tabs[0].editing.is_none());
    assert!(menu, "⋯ did not open the cell's menu");
    assert!(more.origin.x >= col.origin.x && more.origin.x + more.size.width <= col.origin.x + col.size.width + px(1.), "⋯ lies outside its column");
    assert!(inside, "the ✕ of a cell edit is not inside its column (cut off): {no:?} in {col:?}");
    assert!(left, "✕ did not leave the edit");
}

/// REVIEW 0.7.2 (R): the row of Copy, Rewind and Edit is always in the layout under every message of yours, hidden
/// until the pointer is over the message. What that costs in height, whether a selection across messages copies the
/// buttons' words, and what a tap does at the place of a hidden Edit (no hover on a tablet: the tap is the hover).
#[gpui_kit::test]
fn review_072_a_tap_where_a_hidden_button_is_does_nothing(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"Alpha answer line."},{"kind":"user","text":"second question"},{"kind":"text","text":"Omega answer line."}]), json!({})));
    frame(cx, h); frame(cx, h);
    let pr = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.contains(k)).map(|(_, b)| *b)).unwrap_or_else(|| panic!("{k} not drawn"));
    let (bubble, answer) = (pr("ub-0"), pr("s:1:md"));
    println!("OBS the first message's bubble ends at y {:?}; Claude's answer starts at y {:?}: {:?} between them", bubble.origin.y + bubble.size.height, answer.origin.y, answer.origin.y - (bubble.origin.y + bubble.size.height));
    // a selection from the first answer to the second: what is copied
    let (a, b) = (pr("s:1:md"), pr("s:3:md"));
    cx.update_window(h, |_, window, cx| window.hand_drag(point(a.origin.x + px(1.), a.origin.y + px(6.)), point(b.origin.x + b.size.width - px(2.), b.origin.y + b.size.height - px(4.)), cx)).unwrap();
    cx.run_until_parked();
    let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    println!("OBS copied across the second message: {clip:?}");
    assert!(!clip.contains("Rewind") && !clip.contains("Edit"), "the hidden buttons' words are in the copied text: {clip:?}");
    // where the first message's Edit is: show it by a tap, note the place, hide it again by a tap elsewhere
    click(cx, h, "ub-0");
    clear_probes(); frame(cx, h);
    let e = rv070_probe("ua-edit-0");
    let at = point(e.origin.x + e.size.width / 2., e.origin.y + e.size.height / 2.);
    let m = pr("s:3:md"); let c = point(m.origin.x + px(4.), m.origin.y + m.size.height / 2.);
    cx.update_window(h, |_, window, cx| window.hand_drag(c, c, cx)).unwrap(); cx.run_until_parked();
    clear_probes(); frame(cx, h);
    assert!(!drawn("ua-edit-0"), "the control: the first message's buttons are hidden again");
    // something is being written
    cx.update_window(h, |_, window, cx| { let i = ws.read(cx).panes_ui["s"].input.clone(); i.update(cx, |s, cx| s.set_value("a long message I am still writing", window, cx)); }).unwrap();
    frame(cx, h);
    // a tap there: nothing is shown at that place
    cx.update_window(h, |_, window, cx| window.hand_drag(at, at, cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    let now = draft(cx, &ws);
    println!("OBS a tap at {at:?} (nothing shown there): the message box now has {now:?}");
    // (a pointer that moves there first counts as pointing at the message, as a mouse does; whether a real touch does
    // is not known until a touch device runs it) — what was being written is never lost: Undo puts it back
    if now != "a long message I am still writing" {
        assert!(drawn("toast-undo") || { clear_probes(); frame(cx, h); drawn("toast-undo") }, "Undo is offered for the text that was in the box");
        click(cx, h, "toast-undo");
        assert_eq!(draft(cx, &ws), "a long message I am still writing", "Undo put back what was being written");
    }
}

/// REVIEW 0.7.2 (check): the new buttons of Go to Line (Go, Cancel) and of the rename screen (Save) do what Enter does.
#[gpui_kit::test]
fn review_072_go_cancel_and_save_are_buttons(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_with(cx, "one\ntwo\nthree\nfour\n");
    let cursor = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.docs[&path].state.read(cx).cursor());
    let text = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.docs[&path].state.read(cx).value().to_string());
    // by its key (⌘L): where does the typed number go?
    press(cx, h, "cmd-l"); frame(cx, h);
    let opened = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.kind.clone()));
    input(cx, h, "3"); frame(cx, h);
    let (file_after_typing, boxed) = (text(cx), cx.read(|cx| ws.read(cx).overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string())));
    println!("OBS ⌘L opened {opened:?}; after typing \"3\" its box has {boxed:?} and the file is {file_after_typing:?}");
    // the number set in the box, then Go by a tap
    cx.update_window(h, |_, window, cx| { let i = ws.read(cx).overlay.as_ref().and_then(|o| o.input.clone()).expect("the Go to Line box"); i.update(cx, |s, cx| s.set_value("3", window, cx)); }).unwrap();
    frame(cx, h);
    click(cx, h, "ov-ok");
    let (at, open1) = (cursor(cx), cx.read(|cx| ws.read(cx).overlay.is_some()));
    press(cx, h, "cmd-l"); frame(cx, h);
    click(cx, h, "ov-cancel");
    let (at2, open2) = (cursor(cx), cx.read(|cx| ws.read(cx).overlay.is_some()));
    println!("OBS Go: the cursor is at {at}, the box is open: {open1}; Cancel: the cursor is at {at2}, open: {open2}; the file: {:?}", text(cx));
    // the rename screen's Save
    cx.update(|cx| ws.update(cx, |w, cx| w.open_screen("s", "rename", cx)));
    frame(cx, h); frame(cx, h);
    cx.update_window(h, |_, window, cx| { let i = ws.read(cx).panes_ui["s"].screen_input.clone().expect("the rename screen's box"); i.update(cx, |s, cx| s.set_value("A name by a tap", window, cx)); }).unwrap();
    frame(cx, h);
    click(cx, h, "sc-save");
    let title = cx.read(|cx| ws.read(cx).sess("s").map(|s| s.title.clone()).unwrap_or_default());
    println!("OBS Save: the session is called {title:?}");
    let _ = std::fs::remove_file(&path);
    assert!(!open1 && !open2, "Go and Cancel close the box");
    assert_eq!(at, at2, "Cancel moves nothing");
    assert_eq!(title, "A name by a tap", "Save");
    assert_eq!(boxed.as_deref(), Some("3"), "the number typed after ⌘L did not go into the Go to Line box (the file: {file_after_typing:?})");
    assert_eq!(file_after_typing, "one\ntwo\nthree\nfour\n", "the number typed after ⌘L went into the file");
}

/// REVIEW 0.7.2 (the 0.7.0 audit's "not known; test it"): Find Action is the way to every action without keys. Find
/// (in the file) started from it is sent before the editor has the focus again; ⌘F is the control. Seen by where the
/// next typed letters go: into the search bar, or into the file.
#[gpui_kit::test]
fn review_072_find_from_find_action_opens_the_files_search(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_with(cx, "const a = 1;\n");
    let text = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.docs[&path].state.read(cx).value().to_string());
    // the control: ⌘F, then typing
    press(cx, h, "cmd-f"); frame(cx, h);
    input(cx, h, "qq"); frame(cx, h);
    let by_key = text(cx);
    press(cx, h, "escape"); frame(cx, h);
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(0..0, cx); }); }).unwrap();
    frame(cx, h);
    // the same from Find Action
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("GotoAction", window, cx))).unwrap();
    frame(cx, h);
    // (what a tap on its "Find" row does: the list closes, the action runs; overlays.rs run_item)
    let first = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.kind.clone()));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.overlay = None; w.run_keymap_action("Find", window, cx); cx.notify(); })).unwrap();
    cx.run_until_parked(); frame(cx, h); frame(cx, h);
    input(cx, h, "zz"); frame(cx, h);
    let by_action = text(cx);
    println!("OBS after ⌘F and typing \"qq\" the file is {by_key:?}; after Find from Find Action (the list was {first:?}) and typing \"zz\" the file is {by_action:?}");
    let _ = std::fs::remove_file(&path);
    assert_eq!(by_key, "const a = 1;\n", "the control: ⌘F opens the search bar, typing goes there");
    assert_eq!(by_action, "const a = 1;\n", "Find from Find Action did not open the search bar: the typed letters went into the file");
}

/// RE-CHECK 0.7.2 (N1): a change that only deletes lines (not the file's last ones). Its ↶ covers the line after the
/// deleted ones; git's own hunk (-U0) sits on the line before them (`@@ -10 +9,0 @@`), so nothing is found:
/// "No change in the selected lines".
#[test]
fn recheck_072_a_revert_mark_on_deleted_lines_reverts_them() {
    let (root, r) = rv072_repo("rcdel");
    std::fs::write(root.join("f.txt"), rv072_lines(30)).unwrap();
    rv072_git(&r, &["init", "-q"]); rv072_git(&r, &["add", "."]); rv072_git(&r, &["commit", "-qm", "first"]);
    std::fs::write(root.join("f.txt"), rv072_lines(30).replace("line 10\n", "")).unwrap();
    let hunks = crate::ui::review::patch_hunks(&crate::core::review::patch_for(&r, None).unwrap());
    let header = rv072_git(&r, &["diff", "--no-color", "-U0", "HEAD", "--", "f.txt"]).lines().find(|l| l.starts_with("@@")).map(str::to_string);
    println!("OBS the marks: {hunks:?}; git's own header: {header:?}");
    let h = hunks.first().cloned().expect("a mark for the deleted line");
    let res = crate::core::review::revert_lines(&r, &h.0, h.2, h.3, true);
    let text = std::fs::read_to_string(root.join("f.txt")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    assert!(res.is_ok() && text.contains("line 10\n"), "a tap on the ↶ of a change that only deletes a line: {res:?}");
}

/// RE-CHECK 0.7.2 (N2): a tap as the library makes one from a touch: a press and a release with no pointer move
/// before them (gpui-pre window.rs, dispatch_recognized_touch_gesture). Your last message shows Copy, Rewind and
/// Edit always; they must act on that tap.
#[gpui_kit::test]
fn recheck_072_a_tap_with_no_pointer_before_it_presses_the_last_messages_copy(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    let (h, _ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"an answer"},{"kind":"user","text":"second question"},{"kind":"text","text":"another"}]), json!({})));
    frame(cx, h); frame(cx, h);
    // (its buttons show when it is tapped; then a tap with no pointer move before it presses Copy)
    click(cx, h, "ub-2"); clear_probes(); frame(cx, h);
    let c = rv070_probe("ua-copy-2");
    let at = point(c.origin.x + c.size.width / 2., c.origin.y + c.size.height / 2.);
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into()));
    let ev = |cx: &mut TestAppContext, e: PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); cx.run_until_parked(); };
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }));
    frame(cx, h);
    let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    println!("OBS Copy under the last message, tapped with no pointer move before: the clipboard has {clip:?}");
    assert_eq!(clip, "second question", "Copy is drawn under the last message and did nothing on a tap");
}

/// RE-CHECK 0.7.2 (R6): the tree's header got "Select" and "⋯" beside the branch and ↻. In the narrowest tree (160)
/// with a longer branch name, every button must still be inside the panel.
#[gpui_kit::test]
fn recheck_072_the_trees_header_keeps_its_buttons_in_a_narrow_tree(cx: &mut TestAppContext) {
    let (mut st, root) = files_state("rchead"); st["layout"]["tree"] = json!(160);
    let (h, ws) = open(cx, st);
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(p) = w.project_mut() { p.branch = Some("feature/login-form-errors".into()); } w.files.multi = true; cx.notify(); }));
    clear_probes(); frame(cx, h);
    let (grip, multi, more, reload) = (rv070_probe("rz-tree"), rv070_probe("tree-multi"), rv070_probe("tree-more"), rv070_probe("tree-reload"));
    println!("OBS the tree ends at x {:?}; Select {multi:?}; ⋯ {more:?}; ↻ {reload:?}", grip.origin.x);
    let _ = std::fs::remove_dir_all(&root);
    for (name, b) in [("Done", multi), ("⋯", more), ("↻", reload)] { assert!(b.origin.x + b.size.width <= grip.origin.x + px(1.) && b.size.width > px(8.), "{name} is not wholly inside the tree's header: {b:?}"); }
}


// ---------------------------------------------------------------- added by the 0.7.3 review (reproductions; they pass since the fixes)
// cargo test review_073
// (the tests without a window are in src/core/github.rs, mod review_073)

/// REVIEW 0.7.3 (B11): Sign in with GitHub opens GitHub's page in Tern's own browser and shows the card with the code
/// over it. The page is a native view: it lies over everything Tern draws, which is why every other card and popup
/// hides it first (web_sync: "something drawn over it"; the Allow / Deny card, of the same place and size, is in that
/// list). The sign-in card is not in the list, and must not be (the code is typed into that page): so where the card
/// and the page meet, the page covers the card. Here: is the code, and are Copy / Open in Safari instead / Cancel,
/// inside the page's area while the page shows?
#[gpui_kit::test]
fn review_073_the_sign_in_card_is_not_under_the_page(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rv073-card-{}", std::process::id()));
    let gh = fake_github(&d, r#"
  "POST https://github.com/login/device/code") r code 200 ;;
  "POST https://github.com/login/oauth/access_token") r pending 200 ;;
"#, &[("code", json!({"device_code": "dc-1", "user_code": "WDJB-MJHT", "verification_uri": "https://github.com/login/device", "interval": 5, "expires_in": 900})), ("pending", json!({"error": "authorization_pending"}))]);
    crate::core::github::sign_out();
    gh_on(Some(&gh), false);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    frame(cx, h);
    rc_into_view(cx, h, "rc-gh-in");
    click(cx, h, "rc-gh-in");
    wait_for(cx, h, "the card with the code", |cx| cx.read(|cx| ws.read(cx).gh_signin.is_some()));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    frame(cx, h);
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied());
    let (code, copy, cancel, bar) = (get("gh-code"), get("gh-copy"), get("gh-cancel"), get("web-copy"));
    let (page_shown, on_web, tab) = cx.read(|cx| { let w = ws.read(cx); (w.web.shown.is_some(), w.center == crate::ui::shell::Center::Web, w.web.tabs.iter().map(|t| t.url.clone()).collect::<Vec<_>>()) });
    // over: cancel the sign-in, and let its waiting end
    cx.update(|cx| ws.update(cx, |w, _| w.gh_signin = None));
    cx.executor().advance_clock(std::time::Duration::from_secs(6)); cx.run_until_parked();
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d);
    println!("OBS the page shows: {page_shown} (web view in the middle: {on_web}, tabs {tab:?}) · the page's bar ends at {:?} · the code {code:?} · Copy {copy:?} · Cancel {cancel:?}", bar.map(|b| b.origin.y + b.size.height));
    // 0.7.3's fix: GitHub's page opens in the browser (as GitHub's CLI does), so no page of Tern's covers the card
    assert!(code.is_some() && copy.is_some() && cancel.is_some(), "the code, Copy and Cancel are drawn");
    if !page_shown && !on_web { return }
    let (code, copy, cancel, bar) = (code.expect("the code is drawn"), copy.expect("Copy is drawn"), cancel.expect("Cancel is drawn"), bar.expect("the page's bar is drawn"));
    // the native page starts under its bar (the bar's 6 points of padding and its line) and fills the middle
    let page_top = bar.origin.y + bar.size.height + px(7.);
    let under = |b: gpui_kit::Bounds<gpui_kit::Pixels>| b.origin.y + b.size.height > page_top;
    println!("OBS the page starts at y {page_top:?} · under it: the code {} · Copy {} · Cancel {}", under(code), under(copy), under(cancel));
    assert!(!page_shown || !(under(code) || under(copy) || under(cancel)), "the page shows from y {page_top:?} down and covers what is drawn there: the code is at y {:?} to {:?}, Copy / Open in Safari instead / Cancel at y {:?} to {:?}", code.origin.y, code.origin.y + code.size.height, cancel.origin.y, cancel.origin.y + cancel.size.height);
}

/// REVIEW 0.7.3 (B12): Claude's `tern_remote` op codespace (and codespace_create). The codespace is started and
/// remembered, and the answer says "Tern connects to its Tern Server … op list shows when it is connected". But the
/// connecting is the Connect dialog's (`cs_opened` → `remote_connect_as`, which returns at once when that dialog is
/// not open), and Claude works with the dialog closed: nothing connects. The same when the user closes the dialog
/// while a codespace is being made (minutes): it is made, and not connected, and nothing says so.
/// (Before 0.7.3 this went through op connect, which needs no dialog.)
#[gpui_kit::test]
fn review_073_a_codespace_claude_opens_is_connected(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    crate::core::db::keychain::set("tern-codespace-seed-42", &hex::encode([12u8; 32])).unwrap();
    let home = crate::core::remote::testkit::home_keyed("rv073-tool", "/usr/bin/false", Some(crate::core::github::codespace_key(&[12u8; 32], "shop-x1").to_bytes()));
    let d = home.dir.join("gh-api");
    let up = cs_json("shop-x1", "Available", 45, crate::core::github::DEVCONTAINER);
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user/codespaces/shop-x1") r up 200 ;;
  "GET https://api.github.com/repos/octo/shop/contents/.devcontainer/tern/devcontainer.json") r cfg 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/TERN_TRUST_"*"/repositories?per_page=100") r trusted 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) r empty 201 ;;
"#, &[("up", up), ("cfg", tern_file(crate::core::github::CFG_VERSION)), ("repo", json!({"id": 42})), ("pk", github_pk()), ("trusted", json!({"repositories": [{"id": 42}]}))]);
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    gh_on(Some(&gh), true);
    let (st, root) = files_state("rv073-tool");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let a = json!({"op": "codespace", "codespace": "shop-x1", "_cwd": root.clone()});
    let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window("tern_remote", &a, 40)));
    let pump = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(20)); };
    for _ in 0..1500 { pump(cx); if th.is_finished() { break } }
    let said = th.join().unwrap();
    // "a minute the first time": here the server is up already; give it a good while
    // (looked at as the window and op list see it: asking remote::link for it here would itself start a connection)
    let online = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online()));
    let mut connected = false;
    for _ in 0..400 { pump(cx); if online(cx) { connected = true; break } }
    let remembered = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().any(|m| m.id == home.id && m.codespace == "shop-x1"));
    let state = cx.read(|cx| ws.read(cx).remote.states.get(&home.id).map(|s| format!("{s:?}")));
    // what Claude is told to do next: op list
    let a2 = json!({"op": "list", "_cwd": root.clone()});
    let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window("tern_remote", &a2, 40)));
    for _ in 0..1500 { pump(cx); if th.is_finished() { break } }
    let list = th.join().unwrap();
    println!("OBS op list afterwards: {list:?}");
    gh_on(None, false);
    crate::core::db::keychain::remove("tern-codespace-seed-42");
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    println!("OBS Claude was told: {said:?} · remembered: {remembered} · connected: {connected} · the link: {state:?}");
    assert!(said.is_ok(), "{said:?}");
    assert!(connected, "Claude was told Tern connects; nothing connected (the link: {state:?})");
}

/// R2 of the 0.7.3 review, fixed: Claude asks to make a codespace (billed; it may commit Tern's file). The window
/// asks first, by touch: Deny makes nothing and commits nothing, and Claude is told so; Allow goes on.
#[gpui_kit::test]
fn claude_asks_before_making_a_codespace(cx: &mut TestAppContext) {
    // (it pumps the remote events everyone shares: one at a time with the other remote tests)
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-cs-claude-ask-{}", std::process::id()));
    let gh = fake_github(&d, "", &[]);
    gh_on(Some(&gh), true);
    let (st, root) = files_state("cs-claude-ask");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let a = json!({"op": "codespace_create", "repo": "octo/shop", "_cwd": root.clone()});
    let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window("tern_remote", &a, 40)));
    let pump = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(20)); };
    for _ in 0..400 { pump(cx); if cx.read(|cx| ws.read(cx).cs_claude_ask.is_some()) { break } }
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    let asked = crate::ui::kit::PROBES.with(|p| p.borrow().get("cs-claude-allow").is_some() && p.borrow().get("cs-claude-deny").is_some());
    let before = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    click(cx, h, "cs-claude-deny");
    for _ in 0..400 { pump(cx); if th.is_finished() { break } }
    let said = th.join().unwrap();
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d);
    assert!(asked, "Allow and Deny are on screen");
    assert!(before.is_empty() && calls.is_empty(), "nothing went to GitHub: {calls}");
    assert!(said.as_ref().is_err_and(|e| e.contains("said no")), "{said:?}");
}

/// REVIEW 0.7.3 (R4): the sign-in is refused while the list is already on screen (revoked on GitHub since, or the
/// token lost its rights), and the user taps Connect. Tern forgets the token and says "sign in with GitHub again",
/// but the dialog still thinks it is signed in: there is no Sign in button under the message. (When the list itself
/// is refused the button shows: the release's own test.)
#[gpui_kit::test]
fn review_073_a_refused_sign_in_on_connect_offers_signing_in_again(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rv073-refused-{}", std::process::id()));
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/shop-x1") r bad 401 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": [cs_json("shop-x1", "Shutdown", 30, crate::core::github::DEVCONTAINER)]})), ("bad", json!({"message": "Bad credentials"}))]);
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    wait_for(cx, h, "the codespaces", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.as_ref().is_some_and(|l| l.is_ok()))));
    frame(cx, h);
    rc_into_view(cx, h, "rc-cs-go-0");
    click(cx, h, "rc-cs-go-0");
    wait_for(cx, h, "the refusal", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.err.is_some())));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    let err = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.err.clone()));
    let button = crate::ui::kit::PROBES.with(|p| p.borrow().get("rc-gh-in").is_some());
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d);
    println!("OBS Tern says {err:?} · Sign in with GitHub is on screen: {button}");
    assert_eq!(err.as_deref(), Some(crate::core::github::SIGNED_OUT));
    assert!(button, "the message says to sign in again; the button to do it is not there");
}


// ---------------------------------------------------------------- added by the 0.7.3 re-check (tests only; all ignored)
// TERN_NO_ENGINE=1 cargo test recheck_073_<name> -- --ignored --nocapture
// (the tests without a window are in src/core/github.rs, mod recheck_073)

/// RE-CHECK 0.7.3 (N3; B11 is only half closed, regression rule 8): the sign-in card no longer opens a page of
/// Tern's own, but a page may be in the middle already (the Web view), and Claude's new Allow / Deny card is drawn at
/// the same place. A page is a native view over everything Tern draws; `web_sync` hides it while "something is drawn
/// over it" (the remote Allow card is in that list). Neither `gh_signin` nor `cs_claude_ask` is: the page stays, and
/// what of the card lies in the page's area is under it (Allow and Deny cannot be tapped; Claude waits 15 minutes).
#[gpui_kit::test]
fn recheck_073_claudes_card_and_the_sign_in_card_are_not_under_a_page(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    click(cx, h, "rail-web");
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let s = w.web.search.clone().unwrap(); s.update(cx, |s, cx| s.set_value("localhost:3000", window, cx)); })).unwrap();
    click(cx, h, "web-go");
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; cx.notify(); })); frame(cx, h);
    let page = cx.read(|cx| ws.read(cx).web.shown.is_some());
    let get = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().get(k).copied());
    let look = |cx: &mut TestAppContext| { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); cx.read(|cx| ws.read(cx).web.shown.is_some()) };
    // Claude asks to make a codespace while the person looks at a page
    cx.update(|cx| ws.update(cx, |w, cx| { w.cs_claude_ask = Some((0, json!({"op": "codespace_create", "repo": "octo/shop"}), std::time::Instant::now())); cx.notify(); }));
    let page_with_claudes_card = look(cx);
    let (allow, deny, bar) = (get("cs-claude-allow"), get("cs-claude-deny"), get("web-copy"));
    // the same with the sign-in card
    cx.update(|cx| ws.update(cx, |w, cx| { w.cs_claude_ask = None; w.gh_signin = Some(("WDJB-MJHT".into(), "https://github.com/login/device".into())); cx.notify(); }));
    let page_with_sign_in = look(cx);
    let (code, cancel) = (get("gh-code"), get("gh-cancel"));
    cx.update(|cx| ws.update(cx, |w, cx| { w.gh_signin = None; cx.notify(); })); frame(cx, h);
    // the native page starts under its bar (the bar's 6 points of padding and its line) and fills the middle
    let page_top = bar.map(|b| b.origin.y + b.size.height + px(7.));
    let under = |b: Option<gpui_kit::Bounds<gpui_kit::Pixels>>| b.zip(page_top).is_some_and(|(b, top)| b.origin.y + b.size.height > top);
    println!("OBS a page shows: {page} · with Claude's card: the page still shows {page_with_claudes_card}, the page starts at y {page_top:?}, Allow {allow:?}, Deny {deny:?} (in the page's area: {}) · with the sign-in card: the page still shows {page_with_sign_in}, the code {code:?}, Cancel {cancel:?} (in the page's area: {})", under(allow), under(cancel));
    assert!(page && allow.is_some() && deny.is_some() && cancel.is_some(), "a page in the middle, and both cards drawn");
    assert!(!page_with_claudes_card, "the page stays over Claude's Allow / Deny card (Allow in the page's area: {}): it cannot be answered", under(allow));
    assert!(!page_with_sign_in, "the page stays over the sign-in card (Cancel in the page's area: {})", under(cancel));
}

/// RE-CHECK 0.7.3 (N4): the window holds one request of Claude to make a codespace (`cs_claude_ask`). A second one
/// while the card shows (two repositories asked for in one turn, or two sessions) takes its place: the card now names
/// the second, and the first is never answered. Claude waits its whole time for it (15 minutes in the app) and is
/// told "Tern's window did not answer (is it open?)".
#[gpui_kit::test]
fn recheck_073_two_requests_of_claude_are_both_answered(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rc073-two-{}", std::process::id()));
    let gh = fake_github(&d, "", &[]);
    gh_on(Some(&gh), true);
    let (st, root) = files_state("rc073-two");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let ask = |repo: &str| { let a = json!({"op": "codespace_create", "repo": repo, "_cwd": root.clone()}); std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window("tern_remote", &a, 60))) };
    let pump = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(20)); };
    let shown = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).cs_claude_ask.as_ref().map(|a| a.1["repo"].as_str().unwrap_or("").to_string()));
    let first = ask("octo/shop");
    for _ in 0..400 { pump(cx); if shown(cx).is_some() { break } }
    let card1 = shown(cx);
    let second = ask("octo/blog");
    for _ in 0..100 { pump(cx); if shown(cx).as_deref() == Some("octo/blog") { break } }
    let card2 = shown(cx);
    // the person answers every card they are shown: Deny, and again if another one shows
    let mut denied = 0;
    for _ in 0..3 { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); if drawn("cs-claude-deny") { click(cx, h, "cs-claude-deny"); denied += 1; } for _ in 0..15 { pump(cx); } }
    let t0 = std::time::Instant::now();
    while t0.elapsed() < std::time::Duration::from_secs(30) && !(first.is_finished() && second.is_finished()) { pump(cx); }
    let answered = (first.is_finished(), second.is_finished());
    // (the one nobody answered ends when its own time runs out: 60 s here, 15 minutes in the app; 0.10.1: it was 12 s,
    // and on a busy CI Mac the whole test took 17 s, so the first request ran out before the Deny reached it)
    let (ra, rb) = (first.join().unwrap(), second.join().unwrap());
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d); let _ = std::fs::remove_dir_all(&root);
    println!("OBS the card named {card1:?}, then {card2:?} · Deny tapped {denied} time(s) · answered after that: first {}, second {} · Claude was told: first {ra:?} · second {rb:?}", answered.0, answered.1);
    assert!(calls.is_empty(), "nothing went to GitHub: {calls}");
    // (0.7.3's fix: a second request while one is asked is answered at once; the first is answered at Deny)
    assert!(rb.as_ref().is_err_and(|e| e.contains("said no") || e.contains("already asking")), "{rb:?}");
    assert!(answered.0 && ra.as_ref().is_err_and(|e| !e.contains("did not answer")), "the first request was never answered (its card was replaced by the second's): Claude waited its whole time and was told {ra:?}");
}

/// RE-CHECK 0.7.3 (N4): the card outlives the request. Claude's wait runs out (15 minutes in the app; the person is
/// away) and Claude is told the window did not answer. The card stays; Allow, hours later, still commits Tern's file
/// and makes a billed codespace for a request nobody waits for, and the answer goes nowhere.
#[gpui_kit::test]
fn recheck_073_the_card_goes_when_claude_no_longer_waits(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rc073-late-{}", std::process::id()));
    let gh = fake_github(&d, "", &[]);
    gh_on(Some(&gh), true);
    let (st, root) = files_state("rc073-late");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let a = json!({"op": "codespace_create", "repo": "octo/shop", "_cwd": root.clone()});
    let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window("tern_remote", &a, 2)));
    let pump = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(20)); };
    for _ in 0..400 { pump(cx); if cx.read(|cx| ws.read(cx).cs_claude_ask.is_some()) { break } }
    let asked = cx.read(|cx| ws.read(cx).cs_claude_ask.is_some());
    for _ in 0..400 { pump(cx); if th.is_finished() { break } }
    let said = th.join().unwrap();
    for _ in 0..25 { pump(cx); }
    let still = cx.read(|cx| ws.read(cx).cs_claude_ask.is_some());
    // the person comes back and taps Allow
    if still { crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); click(cx, h, "cs-claude-allow"); for _ in 0..150 { pump(cx); if std::fs::read_to_string(d.join("calls")).is_ok_and(|c| c.contains("PUT ")) { break } } for _ in 0..25 { pump(cx); } }
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    cx.update(|cx| ws.update(cx, |w, _| w.cs_claude_ask = None));
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d); let _ = std::fs::remove_dir_all(&root);
    println!("OBS the card showed: {asked} · Claude was told: {said:?} · the card is still there: {still} · after Allow, GitHub was asked: {:?}", calls.lines().map(|l| l.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>());
    assert!(asked && said.as_ref().is_err_and(|e| e.contains("did not answer")), "the set-up of the test: {said:?}");
    assert!(!still && calls.is_empty(), "Claude was told the window did not answer; the card stayed, and Allow afterwards went to GitHub (the commit of Tern's file among it): {calls}");
}

/// RE-CHECK 0.7.3 (N5): after "Use this device" every codespace of the repository has a new ID (its key comes from
/// the new seed). `cs_opened` finds a saved machine by ID only, so the codespace is remembered a second time: the
/// globe's menu has two entries with one name, and the old one can never connect again (a tap on it waits for the
/// knock, then goes through GitHub and connects the new one).
#[gpui_kit::test]
fn recheck_073_a_codespace_with_a_new_id_is_one_entry_in_the_globes_menu(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // (a stand-in machine only so that Tern's own endpoint stays on this Mac, as in the other remote tests)
    let home = crate::core::remote::testkit::home("rc073-twice", "/usr/bin/false");
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let cs = crate::core::codespaces::Codespace { name: "shop-x1".into(), display: "shop".into(), repo: "octo/shop".into(), state: "Available".into(), idle_min: 240, config: crate::core::github::DEVCONTAINER.into(), ..Default::default() };
    let (old, new) = (crate::core::github::codespace_key(&[1u8; 32], "shop-x1").public().to_string(), crate::core::github::codespace_key(&[2u8; 32], "shop-x1").public().to_string());
    cx.update(|cx| ws.update(cx, |w, cx| { w.cs_opened(&old, &cs, cx); w.cs_opened(&new, &cs, cx); }));
    frame(cx, h);
    let entries: Vec<String> = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().filter(|m| m.codespace == "shop-x1").map(|m| format!("{} ({})", m.name, &m.id[..8])).collect());
    crate::core::remote::drop_link(&old); crate::core::remote::drop_link(&new); let _ = crate::core::remote::take_ui();
    let _ = std::fs::remove_dir_all(&home.dir);
    println!("OBS the globe's menu after the codespace's ID changed: {entries:?}");
    assert_eq!(entries.len(), 1, "one codespace, remembered twice (the entry with the old ID leads nowhere): {entries:?}");
}

/// RE-CHECK 0.7.3 (check, R8): a codespace in the globe's menu is knocked on first. One that runs connects and shows
/// its folders with no question to GitHub about it and no secret written; one that does not answer goes through
/// GitHub, and what GitHub says shows in the dialog.
#[gpui_kit::test]
fn recheck_073_the_globes_menu_knocks_first(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    crate::core::db::keychain::set("tern-codespace-seed-42", &hex::encode([13u8; 32])).unwrap();
    let home = crate::core::remote::testkit::home_keyed("rc073-knock", "/usr/bin/false", Some(crate::core::github::codespace_key(&[13u8; 32], "shop-x1").to_bytes()));
    let gone = crate::core::github::codespace_key(&[13u8; 32], "shop-gone").public().to_string();
    let d = home.dir.join("gh-api");
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/shop-gone") r foreign 200 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": []})), ("foreign", cs_json("shop-gone", "Shutdown", 30, ".devcontainer/devcontainer.json"))]);
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let (id1, id2) = (home.id.clone(), gone.clone());
    cx.update(|cx| ws.update(cx, |w, cx| {
        for (id, name) in [(id1.clone(), "shop-x1"), (id2.clone(), "shop-gone")] { w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id, name: name.into(), server: true, codespace: name.into(), idle_min: 240, ..Default::default() }); }
        w.remote.menu = true; cx.notify();
    }));
    frame(cx, h);
    let i = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().position(|m| m.id == home.id)).unwrap();
    click(cx, h, &format!("rmac-{i}"));
    wait_for(cx, h, "the running codespace's folders", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.browse.is_some() || d.err.is_some())));
    let (err_a, online_a) = cx.read(|cx| { let w = ws.read(cx); (w.remote.dlg.as_ref().and_then(|d| d.err.clone()), w.remote.states.get(&home.id).is_some_and(|s| s.online())) });
    let calls_a = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    // one that does not answer (stopped, or gone): GitHub is asked
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; w.remote.dlg = None; w.remote.menu = true; cx.notify(); }));
    frame(cx, h);
    let j = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().position(|m| m.id == gone)).unwrap();
    click(cx, h, &format!("rmac-{j}"));
    wait_for(cx, h, "what GitHub says of the one that does not answer", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.err.is_some())));
    let err_b = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.err.clone()));
    let calls_b = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    gh_on(None, false);
    crate::core::db::keychain::remove("tern-codespace-seed-42");
    crate::core::remote::drop_link(&home.id); crate::core::remote::drop_link(&gone); let _ = crate::core::remote::take_ui();
    let _ = std::fs::remove_dir_all(&home.dir);
    println!("OBS running: connected {online_a}, error {err_a:?}, GitHub was asked: {:?} · not answering: {err_b:?}", calls_a.lines().collect::<Vec<_>>());
    assert!(online_a && err_a.is_none(), "the running codespace connects from the menu: {err_a:?}");
    // (once it let this device in, Tern says its ID on GitHub for the other devices and reads its stop time: 0.7.4)
    assert!(!calls_a.contains("POST https://api.github.com/user/codespaces/shop-x1") && !calls_a.contains("secrets/TERN_SEED") && !calls_a.contains("secrets/TERN_TRUST") && !calls_a.contains("/repos/"), "GitHub was not needed for a codespace that runs: {calls_a}");
    assert!(calls_b.contains("GET https://api.github.com/user/codespaces/shop-gone"), "GitHub is asked when it does not answer: {calls_b}");
    assert!(err_b.as_deref().is_some_and(|e| e.contains("made without Tern's setup")), "{err_b:?}");
}

// ---------------------------------------------------------------- 0.7.4: codespaces from every device, Delete, Forget,
// the stop notice, help when Tern Server does not answer
/// The dialog with the codespaces listed, signed in, talking to a stand-in GitHub.
fn cs_dialog(cx: &mut TestAppContext, gh: &std::path::Path) -> (AnyWindowHandle, Entity<Workspace>) {
    gh_on(Some(gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    wait_for(cx, h, "the codespaces", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.as_ref().is_some_and(|l| l.is_ok()))));
    frame(cx, h);
    (h, ws)
}
/// A running codespace that does not know this device yet: Tern asks before starting it again (what runs there
/// stops); nothing is stopped before the answer, and after Start it again it is.
#[gpui_kit::test]
fn a_running_codespace_is_started_again_for_this_device_only_when_asked(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-v074-restart-{}", std::process::id()));
    let id = crate::core::github::codespace_key(&[22u8; 32], "shop-r").public().to_string();
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") r secrets 200 ;;
  "GET https://api.github.com/user/codespaces/shop-r") if [ -f "$B/stopped" ] && [ ! -f "$B/started" ]; then r down 200; else r up 200; fi ;;
  "POST https://api.github.com/user/codespaces/shop-r/stop") touch "$B/stopped"; r empty 200 ;;
  "POST https://api.github.com/user/codespaces/shop-r/start") touch "$B/started"; r empty 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) r empty 201 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": [cs_json("shop-r", "Available", 240, crate::core::github::DEVCONTAINER)]})), ("up", cs_json("shop-r", "Available", 240, crate::core::github::DEVCONTAINER)), ("down", cs_json("shop-r", "Shutdown", 240, crate::core::github::DEVCONTAINER)),
        ("secrets", json!({"secrets": [{"name": crate::core::github::id_secret("shop-r", &id), "updated_at": "2026-12-13T10:00:00Z"}]})), ("repo", json!({"id": 7601})), ("pk", github_pk())]);
    let (h, ws) = cs_dialog(cx, &gh);
    rc_into_view(cx, h, "rc-cs-go-0");
    click(cx, h, "rc-cs-go-0");
    wait_for(cx, h, "the question", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.restart_ask.is_some())));
    frame(cx, h);
    let asked = drawn("rc-cs-restart");
    let stopped_before = std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("/shop-r/stop");
    rc_into_view(cx, h, "rc-cs-restart-yes");
    click(cx, h, "rc-cs-restart-yes");
    wait_for(cx, h, "started again", |cx| { let _ = cx; std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("/shop-r/start") });
    wait_for(cx, h, "connecting to its ID", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.target.as_deref() == Some(id.as_str()))));
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    crate::core::remote::drop_link(&id); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&d);
    assert!(asked, "Tern asks first");
    assert!(!stopped_before, "nothing was stopped before the answer");
    assert!(calls.contains("POST https://api.github.com/user/codespaces/shop-r/stop") && calls.contains("POST https://api.github.com/user/codespaces/shop-r/start"), "{calls}");
    assert!(!calls.contains("PUT https://api.github.com/user/codespaces/secrets/TERN_SEED"), "the seed is not written: {calls}");
}

/// Delete (R14): asked first, then gone on GitHub, with its ID and its entry in the globe's menu.
#[gpui_kit::test]
fn a_codespace_is_deleted_from_tern_after_asking(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-v074-delete-{}", std::process::id()));
    let id = crate::core::github::codespace_key(&[23u8; 32], "shop-d").public().to_string();
    let sec = crate::core::github::id_secret("shop-d", &id);
    let gh = fake_github(&d, &format!(r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") if [ -f "$B/gone" ]; then r none 200; else r list 200; fi ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") if [ -f "$B/sec_gone" ]; then r none_s 200; else r secrets 200; fi ;;
  "DELETE https://api.github.com/user/codespaces/shop-d") touch "$B/gone"; printf '\n202' ;;
  "DELETE https://api.github.com/user/codespaces/secrets/{sec}") touch "$B/sec_gone"; printf '\n204' ;;
"#), &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": [cs_json("shop-d", "Shutdown", 240, crate::core::github::DEVCONTAINER)]})), ("none", json!({"codespaces": []})),
        ("secrets", json!({"secrets": [{"name": sec, "updated_at": "2026-12-13T10:00:00Z"}]})), ("none_s", json!({"secrets": []}))]);
    let (h, ws) = cs_dialog(cx, &gh);
    cx.update(|cx| ws.update(cx, |w, _| w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: id.clone(), name: "shop".into(), server: true, codespace: "shop-d".into(), idle_min: 240, ..Default::default() })));
    rc_into_view(cx, h, "rc-cs-del-0");
    click(cx, h, "rc-cs-del-0");
    frame(cx, h);
    let asked = drawn("rc-cs-del-ask");
    let deleted_before = std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("DELETE https://api.github.com/user/codespaces/shop-d");
    rc_into_view(cx, h, "rc-cs-del-yes");
    click(cx, h, "rc-cs-del-yes");
    wait_for(cx, h, "the list without it", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.as_ref().is_some_and(|l| l.as_ref().is_ok_and(|v| v.is_empty())))));
    let left = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().any(|m| m.codespace == "shop-d"));
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    assert!(asked && !deleted_before, "asked first, nothing deleted before the answer");
    assert!(calls.contains("DELETE https://api.github.com/user/codespaces/shop-d"), "{calls}");
    assert!(calls.contains(&format!("DELETE https://api.github.com/user/codespaces/secrets/{sec}")), "its ID goes too: {calls}");
    assert!(!left, "and its entry in the globe's menu");
}

/// Forget a device (R7): the devices let into the person's codespaces are listed (this one named), Forget asks
/// first, then only that device's secret is deleted.
#[gpui_kit::test]
fn a_device_is_forgotten_from_the_codespaces_dialog(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-v074-forget-{}", std::process::id()));
    let mine = crate::core::github::trust_secret(&crate::core::remote::my_id());
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") if [ -f "$B/forgot" ]; then r one 200; else r two 200; fi ;;
  "DELETE https://api.github.com/user/codespaces/secrets/TERN_TRUST_0123456789ABCDEF") touch "$B/forgot"; printf '\n204' ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": []})),
        ("two", json!({"secrets": [{"name": mine.clone(), "updated_at": "2026-12-01T10:00:00Z"}, {"name": "TERN_TRUST_0123456789ABCDEF", "updated_at": "2026-11-02T10:00:00Z"}, {"name": "TERN_SEED_1", "updated_at": "2026-11-02T10:00:00Z"}]})),
        ("one", json!({"secrets": [{"name": mine.clone(), "updated_at": "2026-12-01T10:00:00Z"}]}))]);
    let (h, ws) = cs_dialog(cx, &gh);
    rc_into_view(cx, h, "rc-cs-devs");
    click(cx, h, "rc-cs-devs");
    wait_for(cx, h, "the devices", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.devices.is_some())));
    frame(cx, h);
    let devs = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).and_then(|c| c.devices.clone())).unwrap().unwrap();
    let i = devs.iter().position(|x| x.0 == "TERN_TRUST_0123456789ABCDEF").unwrap();
    rc_into_view(cx, h, &format!("rc-cs-forget-{i}"));
    click(cx, h, &format!("rc-cs-forget-{i}"));
    frame(cx, h);
    let deleted_before = std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("DELETE");
    rc_into_view(cx, h, "rc-cs-forget-yes");
    click(cx, h, "rc-cs-forget-yes");
    wait_for(cx, h, "one device left", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.devices.as_ref().is_some_and(|v| v.as_ref().is_ok_and(|v| v.len() == 1)))));
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(devs.len(), 2, "only the devices (no seed): {devs:?}");
    assert!(!deleted_before, "asked first");
    assert_eq!(calls.matches("DELETE").count(), 1, "{calls}");
    assert!(calls.contains("DELETE https://api.github.com/user/codespaces/secrets/TERN_TRUST_0123456789ABCDEF"), "{calls}");
}

/// (0.11.0) The Team page of a Tern Server, as its owner: the people with their roles; a role changed; Remove says what
/// it stops first and is undone; Add a person makes a pairing string for them. My machines opens it (Team…).
#[gpui_kit::test]
fn the_team_page_changes_roles_removes_and_adds_people(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("team-ui", "/usr/bin/false");
    let me = crate::core::remote::my_id();
    let ann = "a".repeat(64);
    home.host.update(|c| { c.server = true; c.trusted = vec![
        crate::core::remote::auth::Trusted { id: me.clone(), name: "This laptop".into(), added_ms: 1, last_ms: 1, role: "owner".into(), person: "Boss".into(), ..Default::default() },
        crate::core::remote::auth::Trusted { id: ann.clone(), name: "Ann's laptop".into(), added_ms: 2, last_ms: 2, role: "member".into(), person: "Ann".into(), ..Default::default() }]; });
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    st["settings"]["remoteMacs"] = json!([{ "id": home.id, "name": "Office server", "server": true }]);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    // Settings → My machines → Team…
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-machines"); frame(cx, h);
    click(cx, h, "rm-team-0");
    wait_for(cx, h, "the people", |cx| cx.read(|cx| ws.read(cx).team_dlg.as_ref().is_some_and(|d| d.data.is_some())));
    frame(cx, h);
    let people = drawn("tm-title") && drawn("tm-p-0") && drawn("tm-p-1");
    let cfg = || crate::core::remote::host::cfg_now(&home.host.inner_arc());
    click(cx, h, "tm-role-1-viewer");
    wait_for(cx, h, "Ann a viewer", |_| cfg().is_viewer(&ann));
    // Remove…: what it stops first; Undo brings her back
    click(cx, h, "tm-rm-1");
    wait_for(cx, h, "what it stops", |cx| cx.read(|cx| ws.read(cx).team_dlg.as_ref().and_then(|d| d.removing.as_ref()).is_some_and(|r| !r.1.is_empty())));
    frame(cx, h);
    let asked = drawn("tm-removing") && cfg().is_known(&ann);
    // (0.11.3) who gets their work: a dropdown (the people are a list that grows)
    let give = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).team_dlg.as_ref().and_then(|d| d.removing.as_ref()).map(|r| r.2.clone()).unwrap_or_default());
    click(cx, h, "tm-give"); let listed = drawn("tm-give:") && drawn("tm-give:Boss");
    click(cx, h, "tm-give:Boss"); let to_boss = give(cx) == "Boss";
    click(cx, h, "tm-give"); click(cx, h, "tm-give:");
    assert!(listed && to_boss && give(cx).is_empty(), "Turn off, or give to another person");
    click(cx, h, "tm-rm-yes");
    wait_for(cx, h, "removed", |_| !cfg().is_known(&ann));
    wait_for(cx, h, "Undo shown", |cx| cx.read(|cx| ws.read(cx).team_dlg.as_ref().and_then(|d| d.data.clone()).is_some_and(|v| v["removed"].as_array().is_some_and(|r| !r.is_empty()))));
    frame(cx, h);
    click(cx, h, "tm-undo-0");
    wait_for(cx, h, "back", |_| cfg().is_known(&ann));
    // Add a person: a pairing string for them
    let inp = cx.read(|cx| ws.read(cx).team_dlg.as_ref().and_then(|d| d.add.clone())).unwrap();
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.set_value("Cleo", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "tm-add");
    wait_for(cx, h, "a pairing string", |cx| cx.read(|cx| ws.read(cx).team_dlg.as_ref().is_some_and(|d| d.pairing.is_some())));
    let ps = cx.read(|cx| ws.read(cx).team_dlg.as_ref().and_then(|d| d.pairing.clone())).unwrap();
    let pc = crate::core::remote::auth::pair_code(&crate::core::remote::host::dir_of(&home.host.inner_arc()), crate::core::claude::now_ms());
    assert!(people, "the people are listed");
    assert!(asked, "asked first, with what it stops");
    assert!(ps.starts_with("tern-pair:") && ps.contains(&home.id), "{ps}");
    assert_eq!(pc.map(|p| p.person), Some("Cleo".to_string()), "the code is for Cleo");
}

/// (0.11.0) After a restart a conversation shows whole again from Claude Code's own transcript (Tern kept only its last
/// messages, slimmed); a transcript that ends with another message is not taken.
#[gpui_kit::test]
fn a_restart_shows_the_whole_conversation_from_claude_codes_transcript(cx: &mut TestAppContext) {
    let root = uitest_proj(); let _ = std::fs::create_dir_all(&root);
    let dir = crate::backend::extras::project_dir(&root.to_string_lossy(), &crate::backend::extras::claude_home());
    std::fs::create_dir_all(&dir).unwrap();
    let line = |role: &str, text: &str| json!({"type": role, "message": {"role": role, "content": [{"type": "text", "text": text}]}}).to_string();
    let t = [line("user", "first question"), line("assistant", "first answer"), line("user", "second question"), line("assistant", "second answer"), line("user", "last question"), line("assistant", "last answer")].join("\n");
    std::fs::write(dir.join("c-whole.jsonl"), &t).unwrap();
    std::fs::write(dir.join("c-other.jsonl"), [line("user", "something else"), line("assistant", "x")].join("\n")).unwrap();
    let mut st = state(json!([{"kind":"user","text":"last question"},{"kind":"text","text":"last answer"}]), json!({"cliId": "c-whole"}));
    let mut other = st["projects"][0]["sessions"][0].clone();
    other["id"] = json!("s2"); other["cliId"] = json!("c-other");
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(other);
    let (h, ws) = open(cx, st);
    wait_for(cx, h, "the whole conversation", |cx| cx.read(|cx| ws.read(cx).sess("s").is_some_and(|s| s.convo.msgs.len() >= 6)));
    let first = cx.read(|cx| ws.read(cx).sess("s").map(|s| s.convo.msgs.iter().any(|m| matches!(m, crate::core::claude::Msg::User { text, .. } if text == "first question")))).unwrap();
    let kept = cx.read(|cx| ws.read(cx).sess("s2").map(|s| s.convo.msgs.len())).unwrap();
    let _ = std::fs::remove_file(dir.join("c-whole.jsonl")); let _ = std::fs::remove_file(dir.join("c-other.jsonl"));
    assert!(first, "its first message is back");
    assert_eq!(kept, 2, "another conversation's transcript is not taken");
}

/// (0.11.0) A name given in Tern is Claude Code's too: the custom-title line its own /rename writes goes into the
/// conversation's transcript, so `claude --resume` shows the same name.
#[gpui_kit::test]
fn a_rename_in_tern_is_claude_codes_name_too(cx: &mut TestAppContext) {
    let root = uitest_proj(); let _ = std::fs::create_dir_all(&root);
    let dir = crate::backend::extras::project_dir(&root.to_string_lossy(), &crate::backend::extras::claude_home());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("c-name.jsonl"), json!({"type": "user", "message": {"role": "user", "content": "hi"}}).to_string() + "\n").unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({"cliId": "c-name"})));
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, _| w.rename_session("s", "Login bug")));
    let mut t = String::new();
    for _ in 0..100 { t = std::fs::read_to_string(dir.join("c-name.jsonl")).unwrap_or_default(); if t.contains("custom-title") { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
    let _ = std::fs::remove_file(dir.join("c-name.jsonl"));
    let last: serde_json::Value = serde_json::from_str(t.lines().last().unwrap_or("{}")).unwrap();
    assert_eq!(last, json!({"type": "custom-title", "customTitle": "Login bug", "sessionId": "c-name"}));
}

/// (0.11.0) Commit ticks each file: a changed tracked file is ticked, a new file is
/// not (a stray file is never committed by accident); only the ticked files are committed; Amend changes the last
/// commit.
#[gpui_kit::test]
fn commit_takes_only_the_ticked_files_and_new_ones_start_unticked(cx: &mut TestAppContext) {
    let d = std::env::temp_dir().join(format!("tern-commit-ticks-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
    let git = |a: &[&str]| { let o = std::process::Command::new("git").args(a).current_dir(&d).env("GIT_AUTHOR_NAME", "T").env("GIT_AUTHOR_EMAIL", "t@example.com").env("GIT_COMMITTER_NAME", "T").env("GIT_COMMITTER_EMAIL", "t@example.com").output().unwrap(); String::from_utf8_lossy(&o.stdout).to_string() };
    git(&["init", "-q", "-b", "main"]); git(&["config", "user.email", "t@example.com"]); git(&["config", "user.name", "T"]);
    std::fs::write(d.join("app.rs"), "one\n").unwrap(); git(&["add", "."]); git(&["commit", "-q", "-m", "first"]);
    std::fs::write(d.join("old.rs"), "x\n").unwrap(); git(&["add", "."]); git(&["commit", "-q", "-m", "two"]);
    git(&["mv", "old.rs", "new.rs"]);
    std::fs::write(d.join("app.rs"), "two\n").unwrap(); std::fs::write(d.join(".env.local"), "SECRET=1\n").unwrap();
    // (git mv stages the rename: staged files are what is ticked, so the change is staged too)
    git(&["add", "app.rs"]);
    let root = d.to_string_lossy().to_string();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.project_mut().unwrap().root = root.clone(); w.open_overlay("commit", window, cx); })).unwrap();
    wait_for(cx, h, "the files", |cx| cx.read(|cx| ws.read(cx).commit_files.is_some()));
    frame(cx, h);
    let files = cx.read(|cx| ws.read(cx).commit_files.clone()).unwrap();
    let ticked = |name: &str| files.iter().find(|f| f.path.ends_with(name)).map(|f| f.ticked);
    let rows = drawn("cm-f-0") && drawn("cm-f-1") && drawn("cm-amend");
    let inp = cx.read(|cx| ws.read(cx).overlay.as_ref().and_then(|o| o.input.clone())).unwrap();
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.set_value("Change app", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "cm-go"); frame(cx, h);
    let last = git(&["show", "--name-only", "--format=%s", "HEAD"]);
    let left = git(&["status", "--porcelain"]);
    // Amend: the last commit's message changes, nothing else
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("commit", window, cx))).unwrap();
    wait_for(cx, h, "the files again", |cx| cx.read(|cx| ws.read(cx).commit_files.is_some()));
    frame(cx, h); click(cx, h, "cm-amend");
    let inp = cx.read(|cx| ws.read(cx).overlay.as_ref().and_then(|o| o.input.clone())).unwrap();
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.set_value("Change app (amended)", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "cm-go"); frame(cx, h);
    let count = git(&["rev-list", "--count", "HEAD"]); let msg = git(&["log", "-1", "--format=%s"]);
    let _ = std::fs::remove_dir_all(&d);
    assert!(rows, "a row per file and Amend");
    assert_eq!(ticked("app.rs"), Some(true), "a changed tracked file starts ticked");
    assert_eq!(ticked(".env.local"), Some(false), "a new file starts unticked");
    assert!(last.contains("Change app") && last.contains("app.rs") && !last.contains(".env.local"), "only the ticked file: {last}");
    assert!(last.contains("new.rs") && !left.contains("old.rs"), "a rename goes whole (nothing of it left behind): {last} / {left}");
    assert!(left.contains("?? .env.local"), "the new file is left as it was: {left}");
    assert_eq!(count.trim(), "3", "Amend makes no new commit");
    assert_eq!(msg.trim(), "Change app (amended)");
}

/// (0.11.0) A new session where another person works on a Tern Server: asked once per project, "<person> is working
/// here" with My own copy (first) and Same folder; the choice is kept, and the next new session is not asked again.
#[gpui_kit::test]
fn a_new_session_where_someone_works_asks_once_for_an_own_copy(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let root = format!("tern://{}/home/ann/shop", "c".repeat(64));
    let other: crate::core::remote::RemoteSession = serde_json::from_value(json!({ "sid": "s-boss", "cwd": "/home/ann/shop", "person": "Boss", "mine": false, "can_type": false, "running": true })).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| {
        let p = w.project_mut().unwrap(); p.root = root.clone();
        let mut s = p.sessions[0].clone(); s.id = "s-boss".into(); p.sessions.push(s);
        w.remote.access.insert("s-boss".into(), other.clone()); cx.notify();
    }));
    frame(cx, h);
    let before = cx.read(|cx| ws.read(cx).project().map(|p| p.sessions.len()).unwrap_or(0));
    click(cx, h, "new-session"); frame(cx, h);
    let asked = drawn("copy-ask") && drawn("copy-own") && drawn("copy-same");
    let none_yet = cx.read(|cx| ws.read(cx).project().map(|p| p.sessions.len()).unwrap_or(0)) == before;
    click(cx, h, "copy-same"); frame(cx, h);
    let kept = cx.read(|cx| ws.read(cx).project().and_then(|p| p.own_copy));
    let after = cx.read(|cx| ws.read(cx).project().map(|p| p.sessions.len()).unwrap_or(0));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear());
    click(cx, h, "new-session"); frame(cx, h);
    let again = drawn("copy-ask");
    assert!(asked && none_yet, "asked before anything is made");
    assert_eq!(kept, Some(false), "the choice is kept for the project");
    assert_eq!(after, before + 1, "Same folder: a session in the project's folder");
    assert!(!again, "asked once");
}

/// (0.11.0) Another person's session on a Tern Server is watched: the message box is one line, "<person>'s session",
/// with Fork and Ask to join; Ask to join tells the server.
#[gpui_kit::test]
fn another_persons_session_is_watched_with_ask_to_join(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("watch-ui", "/usr/bin/false");
    let me = crate::core::remote::my_id();
    let boss = "b".repeat(64);
    home.host.update(|c| { c.server = true; c.trusted = vec![
        crate::core::remote::auth::Trusted { id: boss.clone(), name: "Boss's Mac".into(), added_ms: 1, last_ms: 1, role: "owner".into(), person: "Boss".into(), ..Default::default() },
        crate::core::remote::auth::Trusted { id: me.clone(), name: "This laptop".into(), added_ms: 2, last_ms: 2, role: "member".into(), person: "Ann".into(), ..Default::default() }]; });
    let hdir = crate::core::remote::host::dir_of(&home.host.inner_arc()).to_path_buf();
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let root_h = shop.to_string_lossy().to_string();
    std::fs::write(hdir.join("sessions.json"), serde_json::to_string(&json!([{ "sid": "s-boss", "cwd": root_h, "title": "Boss's work", "claude_id": "c-1", "by": "Boss's Mac", "by_id": boss, "project": root_h, "last": 5 }])).unwrap()).unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let root = crate::core::remote::join(&home.id, &root_h);
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_open_folder(&root, cx)));
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.synced.clear(); w.remote_sessions_sync(&root, cx); }));
    wait_for(cx, h, "the session", |cx| cx.read(|cx| ws.read(cx).remote.access.contains_key("s-boss")));
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.root == root) { p.active_session = Some("s-boss".into()); } cx.notify(); }));
    for _ in 0..5 { frame(cx, h); }
    let watched = drawn("watch-s-boss") && drawn("watch-join-s-boss") && drawn("watch-fork-s-boss");
    let who = cx.read(|cx| ws.read(cx).watch_only("s-boss"));
    click(cx, h, "watch-join-s-boss");
    let inner = home.host.inner_arc();
    wait_for(cx, h, "asked on the server", |_| crate::core::remote::host::sessions_by(&inner, &[boss.clone()]).iter().any(|x| x.0 == "s-boss") && std::fs::read_to_string(hdir.join("activity.jsonl")).unwrap_or_default().contains("asked-to-join"));
    assert!(watched, "watched: one line with Fork and Ask to join");
    assert_eq!(who.as_deref(), Some("Boss"));
}

/// (0.11.0) An automation's folder on its machine shows on its page: the files Claude wrote (tap to open), and Approve
/// while its programs wait; Approve (the person's tap) lets them run.
#[gpui_kit::test]
fn an_automations_folder_waits_for_the_persons_approve(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("folder-ui", "/usr/bin/false");
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let inner = home.host.inner_arc();
    let me = crate::core::remote::my_id();
    let a = crate::core::remote::serverauto2::save(&inner, serde_json::from_value(json!({"name": "Errors", "root": shop.to_string_lossy(), "what": "Look into it", "mode": "auto", "when": {"kind": "check", "command": "./look.sh", "every_sec": 30}})).unwrap(), &me, true).unwrap();
    crate::core::remote::serverauto2::folder_write(&inner, &a.id, "look.sh", "#!/bin/sh\necho hello\n", &me).unwrap();
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    let au = crate::core::remote::serverauto2::get(&inner, &a.id).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.machines.insert(home.id.clone(), crate::ui::agents2::Machine2 { automations: vec![au], ..Default::default() }); w.agents.page = crate::ui::agents::Page::Auto2(home.id.clone(), a.id.clone()); w.open_agents(cx); }));
    wait_for(cx, h, "its folder", |cx| { frame(cx, h); cx.read(|cx| ws.read(cx).agents.folder.is_some()) });
    for _ in 0..3 { frame(cx, h); }
    let shown = drawn("ag2-folder") && drawn("ag2-file-0") && drawn("ag2-approve");
    let before = crate::core::remote::serverauto2::approved_now(&inner, &crate::core::remote::serverauto2::get(&inner, &a.id).unwrap());
    click(cx, h, "ag2-approve");
    wait_for(cx, h, "approved there", |_| crate::core::remote::serverauto2::approved_now(&inner, &crate::core::remote::serverauto2::get(&inner, &a.id).unwrap()));
    assert!(shown, "its folder, its file and Approve");
    assert!(!before, "not approved before the tap");
}

/// (0.11.0) Start again: a codespace GitHub stopped that this device still needs (a project of it open) is started
/// again; one with Start again off, or not needed, is not.
#[gpui_kit::test]
fn start_again_starts_a_stopped_codespace_that_is_still_needed(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-v0110-again-{}", std::process::id()));
    let stopped = |n: &str| json!({"name": n, "display_name": "shop", "repository": {"full_name": "octo/shop"}, "state": "Shutdown", "idle_timeout_minutes": 240});
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user/codespaces/shop-a") r a 200 ;;
  "GET https://api.github.com/user/codespaces/shop-b") r b 200 ;;
  "POST https://api.github.com/user/codespaces/shop-a/start") r empty 202 ;;
  "POST https://api.github.com/user/codespaces/shop-b/start") r empty 202 ;;
"#, &[("a", stopped("shop-a")), ("b", stopped("shop-b"))]);
    gh_on(Some(&gh), true);
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    let (ida, idb) = ("1".repeat(64), "2".repeat(64));
    st["settings"]["remoteMacs"] = json!([{ "id": ida, "name": "shop a", "server": true, "codespace": "shop-a", "csAgain": true }, { "id": idb, "name": "shop b", "server": true, "codespace": "shop-b", "csAgain": false }]);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    // a project of each is open
    cx.update(|cx| ws.update(cx, |w, cx| {
        let mut p = w.saved.projects[0].clone(); p.id = "pa".into(); p.root = crate::core::remote::join(&ida, "/workspaces/shop"); p.sessions.clear(); w.saved.projects.push(p);
        let mut q = w.saved.projects[0].clone(); q.id = "pb".into(); q.root = crate::core::remote::join(&idb, "/workspaces/shop"); q.sessions.clear(); w.saved.projects.push(q);
        w.cs_stop_tick(cx);
    }));
    wait_for(cx, h, "started again", |_| std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("POST https://api.github.com/user/codespaces/shop-a/start"));
    for _ in 0..10 { frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(30)); }
    // a second tick within 5 minutes tries nothing more
    cx.update(|cx| ws.update(cx, |w, cx| w.cs_stop_tick(cx)));
    for _ in 0..10 { frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(30)); }
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d);
    assert_eq!(calls.matches("shop-a/start").count(), 1, "once: {calls}");
    assert!(!calls.contains("shop-b"), "Start again off: nothing asked: {calls}");
}

/// (0.11.0) A running codespace has Stop in the globe's menu, asked once; it stops on GitHub. Quitting Tern with it
/// running asks nothing beyond the first time: that once, the quit card says it keeps running (billed by the hour).
#[gpui_kit::test]
fn a_codespace_stops_from_the_globe_and_quitting_says_it_runs_on(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-v0110-csstop-{}", std::process::id()));
    let gh = fake_github(&d, r#"
  "POST https://api.github.com/user/codespaces/shop-s/stop") r empty 202 ;;
  "GET https://api.github.com/user/codespaces") r list 200 ;;
"#, &[("list", json!({"codespaces": [], "total_count": 0}))]);
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let id = "e".repeat(64);
    let online = crate::core::remote::client::LinkState::Online { host: "codespace".into(), home: "/home/codespace".into(), version: "0.11.0".into(), via: "relay".into(), rtt: 40 };
    cx.update(|cx| ws.update(cx, |w, cx| {
        w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: id.clone(), name: "shop".into(), server: true, codespace: "shop-s".into(), idle_min: 240, ..Default::default() });
        w.remote.states.insert(id.clone(), online.clone());
        w.cs_stop_tick(cx);
        w.remote.menu = true; cx.notify();
    }));
    frame(cx, h);
    let up = cx.read(|cx| ws.read(cx).saved.settings.remote_macs[0].up_ms) > 0;
    // quitting the first time: the card says it keeps running; the second time nothing is asked for it
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.menu = false; w.quit_or_ask(cx); }));
    frame(cx, h);
    let asked_once = cx.read(|cx| ws.read(cx).quit_ask) && cx.read(|cx| ws.read(cx).saved.settings.cs_quit_told);
    cx.update(|cx| ws.update(cx, |w, cx| { w.quit_ask = false; w.remote.menu = true; cx.notify(); }));
    frame(cx, h);
    assert!(drawn("rmac-csstop-0"), "Stop on the codespace's row");
    click(cx, h, "rmac-csstop-0");
    frame(cx, h);
    let card = drawn("cs-stopask") && drawn("cs-stopask-cancel");
    let not_yet = !std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("/stop");
    click(cx, h, "cs-stopask-yes");
    wait_for(cx, h, "the stop sent to GitHub", |_| std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("POST https://api.github.com/user/codespaces/shop-s/stop"));
    let up_after = cx.read(|cx| ws.read(cx).saved.settings.remote_macs[0].up_ms);
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d);
    assert!(up, "its running time is counted from when it was seen running");
    assert!(asked_once, "the first quit says it keeps running");
    assert!(card && not_yet, "asked once before anything is stopped");
    assert_eq!(up_after, 0, "stopped: no running time");
}

/// The stop notice (R12): a connected codespace GitHub stops within ten minutes is said once, with its time, after
/// GitHub is asked; a use GitHub saw since (its own editor) moves the time and nothing is said.
#[gpui_kit::test]
fn the_codespaces_stop_is_said_ten_minutes_before(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-v074-stop-{}", std::process::id()));
    let now = crate::core::claude::now_ms();
    let at = |ms: u64| jiff::Timestamp::from_millisecond(ms as i64).unwrap().to_string();
    // shop-n: last used 235 minutes ago (stops in 5); shop-m: used again on GitHub since (stops in 3 hours)
    let n = json!({"name": "shop-n", "display_name": "shop", "repository": {"full_name": "octo/shop"}, "state": "Available", "idle_timeout_minutes": 240, "devcontainer_path": crate::core::github::DEVCONTAINER, "last_used_at": at(now - 235 * 60_000)});
    let m = json!({"name": "shop-m", "display_name": "shop", "repository": {"full_name": "octo/shop"}, "state": "Available", "idle_timeout_minutes": 240, "devcontainer_path": crate::core::github::DEVCONTAINER, "last_used_at": at(now - 60 * 60_000)});
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user/codespaces/shop-n") r n 200 ;;
  "GET https://api.github.com/user/codespaces/shop-m") r m 200 ;;
"#, &[("n", n), ("m", m)]);
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let (idn, idm) = ("f".repeat(64), "9".repeat(64));
    let online = crate::core::remote::client::LinkState::Online { host: "codespace".into(), home: "/home/codespace".into(), version: "0.7.4".into(), via: "relay".into(), rtt: 40 };
    cx.update(|cx| ws.update(cx, |w, cx| {
        w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: idn.clone(), name: "shop".into(), server: true, codespace: "shop-n".into(), idle_min: 240, stop_at_ms: now + 5 * 60_000, ..Default::default() });
        w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: idm.clone(), name: "shop 2".into(), server: true, codespace: "shop-m".into(), idle_min: 240, stop_at_ms: now + 4 * 60_000, ..Default::default() });
        w.remote.states.insert(idn.clone(), online.clone()); w.remote.states.insert(idm.clone(), online.clone());
        w.cs_stop_tick(cx);
    }));
    wait_for(cx, h, "the notice", |cx| cx.read(|cx| ws.read(cx).cs_stop_note.is_some()));
    frame(cx, h);
    let note = cx.read(|cx| ws.read(cx).cs_stop_note.clone()).unwrap();
    let card = drawn("cs-stop-note") && drawn("cs-stop-again") && drawn("cs-stop-ok");
    // said once: the next tick says nothing more
    click(cx, h, "cs-stop-ok");
    cx.update(|cx| ws.update(cx, |w, cx| w.cs_stop_tick(cx)));
    for _ in 0..10 { frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(30)); }
    let again = cx.read(|cx| ws.read(cx).cs_stop_note.is_some());
    let moved = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().find(|x| x.codespace == "shop-m").map(|x| x.stop_at_ms)).unwrap();
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d);
    assert_eq!(note.0, "shop-n", "{note:?}");
    assert!(note.2.abs_diff(now + 5 * 60_000) < 120_000, "its time comes from GitHub's last use: {note:?}");
    assert!(card, "the card with Start it again now and OK");
    assert!(!again, "said once");
    assert!(moved > now + 3 * 3_600_000 - 120_000, "a use GitHub saw moved shop-m's stop: {moved}");
}

/// R10: a codespace runs but its Tern Server does not answer: after the wait the dialog says where to look (its
/// creation log on GitHub) and offers Start it again.
#[gpui_kit::test]
fn a_codespace_whose_server_does_not_answer_says_what_to_do(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-v074-stuck-{}", std::process::id()));
    // the ID of a server nobody runs
    let id = crate::core::github::codespace_key(&[21u8; 32], "shop-s").public().to_string();
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") r secrets 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/TERN_TRUST_"*/repositories*) r repos 200 ;;
  "GET https://api.github.com/user/codespaces/shop-s") r up 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) r empty 201 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": [cs_json("shop-s", "Available", 240, crate::core::github::DEVCONTAINER)]})), ("up", cs_json("shop-s", "Available", 240, crate::core::github::DEVCONTAINER)),
        ("secrets", json!({"secrets": [{"name": crate::core::github::id_secret("shop-s", &id), "updated_at": "2026-12-13T10:00:00Z"}]})), ("repos", json!({"repositories": [{"id": 7605}]})), ("repo", json!({"id": 7605})), ("pk", github_pk())]);
    unsafe { std::env::set_var("TERN_TEST_CS_STUCK_SECS", "1"); }
    let (h, ws) = cs_dialog(cx, &gh);
    rc_into_view(cx, h, "rc-cs-go-0");
    click(cx, h, "rc-cs-go-0");
    wait_for(cx, h, "connecting to its ID", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.target.is_some() || d.err.is_some())));
    // the dialog's watch runs on the window's clock: moved on while real time passes
    for _ in 0..40 { cx.executor().advance_clock(std::time::Duration::from_millis(300)); cx.run_until_parked(); frame(cx, h); if cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.stuck.is_some())) { break } std::thread::sleep(std::time::Duration::from_millis(60)); }
    frame(cx, h);
    let stuck = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).and_then(|c| c.stuck.clone()));
    let shown = drawn("rc-cs-stuck") && drawn("rc-cs-stuck-again");
    unsafe { std::env::remove_var("TERN_TEST_CS_STUCK_SECS"); }
    gh_on(None, false);
    crate::core::remote::drop_link(&id); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&d);
    assert_eq!(stuck.as_ref().map(|s| (s.0.as_str(), s.1.as_str())), Some(("shop-s", "octo/shop")), "{stuck:?}");
    assert!(shown, "the help and Start it again are on screen");
}

// ---------------------------------------------------------------- added by the 0.7.4 review (tests only)
// Findings: plans/review-0.7.4.md. The reproductions fail today; the one marked "check" passes.
// Run one: cargo test review_074_<name> -- --nocapture   (lines that start with OBS say what was seen)

/// REVIEW 0.7.4 (B1, in the window): opening the Connect dialog on a bad network deletes every codespace's ID on
/// GitHub. The list of codespaces comes back cut off (half a body, status 200); Tern reads that as "no codespaces",
/// shows "You have no codespaces yet", and `cs_refresh` (ui/remote.rs:203) prunes the IDs of "codespaces that are
/// gone": all of them, for every device of the person.
/// Asserts: no TERN_ID secret is deleted, and the dialog says the list could not be read.
#[gpui_kit::test]
fn review_074_a_cut_off_list_does_not_delete_the_codespaces_ids(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rv074-cutlist-{}", std::process::id()));
    let id = crate::core::github::codespace_key(&[46u8; 32], "shop-k").public().to_string();
    let sec = crate::core::github::id_secret("shop-k", &id);
    let gh = fake_github(&d, &format!(r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") printf '{{"total_count":1,"codespaces":[{{"name":"shop-k","display_name":"sho\n200'; exit 18 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") if [ -f "$B/id_gone" ]; then r none_s 200; else r secrets 200; fi ;;
  "DELETE https://api.github.com/user/codespaces/secrets/{sec}") touch "$B/id_gone"; printf '\n204' ;;
"#), &[("user", json!({"login": "octo"})), ("secrets", json!({"secrets": [{"name": sec, "updated_at": "2026-12-13T10:00:00Z"}]})), ("none_s", json!({"secrets": []}))]);
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    wait_for(cx, h, "the dialog's answer", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.is_some())));
    frame(cx, h);
    let list = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).and_then(|c| c.list.clone())).map(|l| l.map(|v| v.len()));
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    println!("OBS the dialog read the cut-off list as: {list:?} · requests: {:?}", calls.lines().collect::<Vec<_>>());
    assert!(!calls.contains("DELETE https://api.github.com/user/codespaces/secrets/TERN_ID_"), "the ID of a codespace that exists was deleted on GitHub (the dialog says: {list:?}): {calls}");
    assert!(matches!(list, Some(Err(_))), "a list that did not arrive whole is shown as {list:?}");
}

/// REVIEW 0.7.4 (R1, in the window; security): a codespace this device knows (it is in the globe's menu under the ID
/// this device connected to before) gets another ID on GitHub. Connect follows it with no word: the saved entry is
/// replaced (ui/remote.rs:377), the window connects to the new ID as to its own server, and once that answers it is
/// sent "Your Claude API key for servers" (ui/remote.rs:711 → :1359, every saved server). See the test of the same
/// finding in core/github.rs for who can write such a secret.
/// Asserts: the entry with the known ID is still there, and Tern is not connecting to the other ID.
#[gpui_kit::test]
fn review_074_a_codespaces_known_id_is_not_replaced_without_a_word(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rv074-known-{}", std::process::id()));
    let known = crate::core::github::codespace_key(&[44u8; 32], "shop-q").public().to_string();
    let other = crate::core::github::codespace_key(&[45u8; 32], "somewhere-else").public().to_string();
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") r secrets 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/TERN_TRUST_"*/repositories*) r repos 200 ;;
  "GET https://api.github.com/user/codespaces/shop-q") r up 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) r empty 201 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": [cs_json("shop-q", "Available", 240, crate::core::github::DEVCONTAINER)]})), ("up", cs_json("shop-q", "Available", 240, crate::core::github::DEVCONTAINER)),
        ("secrets", json!({"secrets": [{"name": crate::core::github::id_secret("shop-q", &other), "updated_at": "2026-12-13T11:00:00Z"}]})), ("repos", json!({"repositories": [{"id": 7744}]})), ("repo", json!({"id": 7744})), ("pk", github_pk())]);
    let (h, ws) = cs_dialog(cx, &gh);
    cx.update(|cx| ws.update(cx, |w, _| w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: known.clone(), name: "shop".into(), last_ms: 1, server: true, codespace: "shop-q".into(), idle_min: 240, reached: true, ..Default::default() })));
    rc_into_view(cx, h, "rc-cs-go-0");
    click(cx, h, "rc-cs-go-0");
    wait_for(cx, h, "Connect's answer", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.target.is_some() || d.err.is_some() || d.cs.as_ref().is_some_and(|c| c.restart_ask.is_some()))));
    frame(cx, h);
    let (entries, target, err) = cx.read(|cx| { let w = ws.read(cx); (w.saved.settings.remote_macs.iter().filter(|m| m.codespace == "shop-q").map(|m| (m.id.clone(), m.server)).collect::<Vec<_>>(), w.remote.dlg.as_ref().and_then(|d| d.target.clone()), w.remote.dlg.as_ref().and_then(|d| d.err.clone())) });
    gh_on(None, false);
    crate::core::remote::drop_link(&other); crate::core::remote::drop_link(&known); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&d);
    println!("OBS known ID {}… · the ID that appeared on GitHub {}… · saved for shop-q now: {:?} · connecting to: {:?} · said: {err:?}", &known[..12], &other[..12], entries.iter().map(|e| (e.0[..12].to_string(), e.1)).collect::<Vec<_>>(), target.as_ref().map(|t| t[..12].to_string()));
    assert!(entries.iter().any(|e| e.0 == known) && target.as_deref() != Some(other.as_str()), "the ID this device knew was replaced by the one on GitHub, and Tern connects to it as to the person's own server (it would get their Claude API key), with no question");
}

/// REVIEW 0.7.4 (R3): the advice Tern gives for a codespace from before 0.7.4 does not work from the globe's menu.
/// A second device is told "Connect to it once from that device with Tern 0.7.4 or later (then every device can)".
/// On the first device the natural way is the globe's menu: a running codespace is knocked on and answers at once,
/// with no call to GitHub (0.7.3's R8), so its ID is never published; the second device gets the same message again.
/// Only the Connect button in the dialog's list publishes it.
/// Scenario: the first device, shop-x4 from 0.7.3 in its globe's menu and running, no TERN_ID on GitHub; a tap on it.
/// Asserts: after it is connected its ID is on GitHub (the dialog reads the list of codespaces and of secrets anyway).
#[gpui_kit::test]
fn review_074_connecting_from_the_globes_menu_makes_an_older_codespace_findable(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    crate::core::db::keychain::set("tern-codespace-seed-7743", &hex::encode([43u8; 32])).unwrap();
    let home = crate::core::remote::testkit::home_keyed("rv074-knock", "/usr/bin/false", Some(crate::core::github::codespace_key(&[43u8; 32], "shop-x4").to_bytes()));
    let d = home.dir.join("gh-api");
    let up = cs_json("shop-x4", "Available", 240, crate::core::github::DEVCONTAINER);
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") r secrets 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "GET https://api.github.com/user/codespaces/shop-x4") r up 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) r empty 201 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": [up.clone()]})), ("up", up), ("secrets", json!({"secrets": []})), ("repo", json!({"id": 7743})), ("pk", github_pk())]);
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    let id1 = home.id.clone();
    cx.update(|cx| ws.update(cx, |w, cx| {
        w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: id1.clone(), name: "shop".into(), server: true, codespace: "shop-x4".into(), idle_min: 240, ..Default::default() });
        w.remote.menu = true; cx.notify();
    }));
    frame(cx, h);
    let i = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().position(|m| m.id == home.id)).unwrap();
    click(cx, h, &format!("rmac-{i}"));
    wait_for(cx, h, "the running codespace's folders", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.browse.is_some() || d.err.is_some())));
    // a moment for anything Tern does in the background after it is connected
    for _ in 0..30 { frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(50)); }
    let online = cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online()));
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    crate::core::db::keychain::remove("tern-codespace-seed-7743");
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    let _ = std::fs::remove_dir_all(&home.dir);
    println!("OBS connected from the globe's menu: {online} · GitHub was asked: {:?}", calls.lines().map(|l| l.chars().take(90).collect::<String>()).collect::<Vec<_>>());
    assert!(online, "the set-up of the test: the running codespace connects from the menu");
    assert!(calls.contains("PUT https://api.github.com/user/codespaces/secrets/TERN_ID_"), "connected \"once from that device with 0.7.4\", and the codespace's ID is still not on GitHub: the person's other devices are told the same again");
}

/// REVIEW 0.7.4 (R4): no stop notice for a codespace this device did not start itself. The time GitHub stops it is
/// kept only by `cs_opened` (a Connect that went through GitHub). The usual way back to a running codespace, the
/// globe's menu, knocks and connects with no call to GitHub, so the saved time is the one from this device's own last
/// start (long past), or 0 for an entry saved by 0.7.3. `cs_stop_tick` skips both (ui/remote.rs:417-418), never asks
/// GitHub, and the menu falls back to "stops 4 h after it starts". With two devices (this release) that is every
/// codespace the other device started.
/// Scenario: two connected codespaces GitHub stops in 8 minutes; this device's saved times are 20 hours old and 0.
/// Asserts: GitHub is asked about both and the notice shows.
#[gpui_kit::test]
fn review_074_the_stop_notice_comes_for_a_codespace_this_device_did_not_start(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rv074-stale-{}", std::process::id()));
    let now = crate::core::claude::now_ms();
    let at = |ms: u64| jiff::Timestamp::from_millisecond(ms as i64).unwrap().to_string();
    let cs = |name: &str| json!({"name": name, "display_name": "shop", "repository": {"full_name": "octo/shop"}, "state": "Available", "idle_timeout_minutes": 240, "devcontainer_path": crate::core::github::DEVCONTAINER, "last_used_at": at(now - 232 * 60_000)});
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user/codespaces/shop-o") r o 200 ;;
  "GET https://api.github.com/user/codespaces/shop-z") r z 200 ;;
"#, &[("o", cs("shop-o")), ("z", cs("shop-z"))]);
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let (ido, idz) = ("e".repeat(64), "d".repeat(64));
    let online = crate::core::remote::client::LinkState::Online { host: "codespace".into(), home: "/home/codespace".into(), version: "0.7.4".into(), via: "relay".into(), rtt: 40 };
    cx.update(|cx| ws.update(cx, |w, cx| {
        // started from this device yesterday (the other device started it again today); and one saved by 0.7.3
        w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: ido.clone(), name: "shop".into(), server: true, codespace: "shop-o".into(), idle_min: 240, stop_at_ms: now - 20 * 3_600_000, ..Default::default() });
        w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: idz.clone(), name: "shop 2".into(), server: true, codespace: "shop-z".into(), idle_min: 240, stop_at_ms: 0, ..Default::default() });
        w.remote.states.insert(ido.clone(), online.clone()); w.remote.states.insert(idz.clone(), online.clone());
        w.cs_stop_tick(cx);
    }));
    for _ in 0..60 { frame(cx, h); if cx.read(|cx| ws.read(cx).cs_stop_note.is_some()) { break } std::thread::sleep(std::time::Duration::from_millis(50)); }
    let note = cx.read(|cx| ws.read(cx).cs_stop_note.clone());
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    println!("OBS GitHub stops both in 8 minutes · the notice: {note:?} · GitHub was asked: {:?}", calls.lines().collect::<Vec<_>>());
    assert!(calls.contains("/user/codespaces/shop-o") && calls.contains("/user/codespaces/shop-z"), "GitHub was not asked when the connected codespaces stop: {calls:?}");
    assert!(note.is_some(), "no notice, eight minutes before GitHub stops them");
}

/// REVIEW 0.7.4 (check): the codespaces part in a narrow window, with long names, and under a finger. Stop, Delete
/// and Connect of a row stay inside the dialog and do not lie on each other (regression rules 1 and 2); every new
/// thing to tap (Delete, the devices link, Forget and its two answers) is at least 28 points high, as 0.7.3's review
/// asked for Sign out. (who is out of the dialog or on another, who is under 28 points)
fn review_074_rows(cx: &mut TestAppContext, width: f32) -> (Vec<String>, Vec<String>) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rv074-narrow-{}-{}", width as u32, std::process::id()));
    let long = json!({"name": "literate-space-waddle-5gq7xv9pjw4h7xq9", "display_name": "literate space waddle with a long name", "repository": {"full_name": "octo-organization/a-repository-with-a-long-name"}, "git_status": {"ref": "feature/a-branch-with-a-long-name"}, "state": "Available", "machine": {"display_name": "4 cores, 16 GB RAM, 32 GB storage"}, "idle_timeout_minutes": 240, "devcontainer_path": crate::core::github::DEVCONTAINER});
    let mut foreign = long.clone(); foreign["name"] = "shop-foreign".into(); foreign["devcontainer_path"] = ".devcontainer/devcontainer.json".into();
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") r secrets 200 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"codespaces": [long, foreign]})),
        ("secrets", json!({"secrets": [{"name": "TERN_TRUST_0123456789ABCDEF", "updated_at": "2026-11-02T10:00:00Z"}, {"name": "TERN_TRUST_FEDCBA9876543210", "updated_at": "2026-12-01T10:00:00Z"}]}))]);
    gh_on(Some(&gh), true);
    let (h, ws) = open_sized(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})), width, 700.);
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_remote(window, cx); w.cs_open(window, cx); })).unwrap();
    wait_for(cx, h, "the codespaces", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.as_ref().is_some_and(|l| l.is_ok()))));
    frame(cx, h);
    let (mut out, mut small) = (vec![], vec![]);
    let right = |b: gpui_kit::Bounds<gpui_kit::Pixels>| b.origin.x + b.size.width;
    let look = |cx: &mut TestAppContext, names: &[&str], out: &mut Vec<String>, small: &mut Vec<String>| {
        rc_into_view(cx, h, names[0]);
        let dlg = probe_at("rc-dlg").expect("the dialog");
        let mut row: Vec<(String, gpui_kit::Bounds<gpui_kit::Pixels>)> = names.iter().filter_map(|n| probe_at(n).map(|b| (n.to_string(), b))).collect();
        assert_eq!(row.len(), names.len(), "drawn: {:?} of {names:?}", row.iter().map(|x| &x.0).collect::<Vec<_>>());
        row.sort_by(|a, b| a.1.origin.x.partial_cmp(&b.1.origin.x).unwrap());
        for (n, b) in &row {
            if b.origin.x < dlg.origin.x || right(*b) > right(dlg) { out.push(format!("{n} at {width}: {:?}..{:?} outside the dialog {:?}..{:?}", b.origin.x, right(*b), dlg.origin.x, right(dlg))); }
            if b.size.height < px(28.) { small.push(format!("{n}: {:?} high", b.size.height)); }
        }
        for p in row.windows(2) { if (p[0].1.origin.y - p[1].1.origin.y).abs() < px(20.) && right(p[0].1) > p[1].1.origin.x + px(0.5) { out.push(format!("{} lies on {} at {width}", p[0].0, p[1].0)); } }
    };
    look(cx, &["rc-cs-stop-0", "rc-cs-del-0", "rc-cs-go-0"], &mut out, &mut small);
    look(cx, &["rc-cs-stop-1", "rc-cs-del-1"], &mut out, &mut small);
    look(cx, &["rc-cs-devs"], &mut out, &mut small);
    click(cx, h, "rc-cs-devs");
    wait_for(cx, h, "the devices", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.devices.is_some())));
    frame(cx, h);
    look(cx, &["rc-cs-forget-0"], &mut out, &mut small);
    look(cx, &["rc-cs-forget-1"], &mut out, &mut small);
    click(cx, h, "rc-cs-forget-1");
    frame(cx, h);
    look(cx, &["rc-cs-forget-no", "rc-cs-forget-yes"], &mut out, &mut small);
    gh_on(None, false); let _ = std::fs::remove_dir_all(&d);
    (out, small)
}
#[gpui_kit::test]
fn review_074_the_codespaces_rows_fit_a_narrow_window(cx: &mut TestAppContext) {
    let (out, small) = review_074_rows(cx, 800.);
    println!("OBS at 800: outside or on each other: {out:?} · under 28 points: {small:?}");
    assert!(out.is_empty(), "{out:?}");
}
#[gpui_kit::test]
fn review_074_the_codespaces_rows_fit_a_small_tablet(cx: &mut TestAppContext) {
    let (out, small) = review_074_rows(cx, 480.);
    println!("OBS at 480: outside or on each other: {out:?} · under 28 points: {small:?}");
    assert!(out.is_empty(), "{out:?}");
}
#[gpui_kit::test]
fn review_074_every_new_thing_to_tap_is_28_points_high(cx: &mut TestAppContext) {
    let (_, small) = review_074_rows(cx, 1000.);
    println!("OBS under 28 points: {small:?}");
    assert!(small.is_empty(), "{small:?}");
}

/// REVIEW 0.7.4 (R5): Claude can start a running codespace again without asking, in two steps. The release's rule
/// (manual, and core/github.rs `RESTART`): a codespace that runs is started again only after the person said yes,
/// since Claude's sessions and terminals there stop; Claude is told to send the user to the dialog. But op
/// codespace_stop is done at once, with no card (ui/terntools.rs:94), and op codespace then starts it: the same
/// restart, the same loss (also of what the person's other device runs there), and this device is let in.
/// Scenario: shop-r2 runs and does not know this device. Claude: op codespace (told to ask the user), then
/// op codespace_stop, then op codespace.
/// Asserts: the stop was asked about (a card) or refused; nothing was stopped on Claude's word alone.
#[gpui_kit::test]
fn review_074_claude_does_not_restart_a_running_codespace_in_two_steps(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rv074-twostep-{}", std::process::id()));
    let id = crate::core::github::codespace_key(&[47u8; 32], "shop-r2").public().to_string();
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") r secrets 200 ;;
  "GET https://api.github.com/user/codespaces/shop-r2") if [ -f "$B/stopped" ] && [ ! -f "$B/started" ]; then r down 200; else r up 200; fi ;;
  "POST https://api.github.com/user/codespaces/shop-r2/stop") touch "$B/stopped"; r empty 200 ;;
  "POST https://api.github.com/user/codespaces/shop-r2/start") touch "$B/started"; r empty 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) r empty 201 ;;
"#, &[("up", cs_json("shop-r2", "Available", 240, crate::core::github::DEVCONTAINER)), ("down", cs_json("shop-r2", "Shutdown", 240, crate::core::github::DEVCONTAINER)),
        ("secrets", json!({"secrets": [{"name": crate::core::github::id_secret("shop-r2", &id), "updated_at": "2026-12-13T10:00:00Z"}]})), ("repo", json!({"id": 7747})), ("pk", github_pk())]);
    gh_on(Some(&gh), true);
    let (st, root) = files_state("rv074-twostep");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let pump = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(20)); };
    let ask = |cx: &mut TestAppContext, op: &str| -> (Result<String, String>, bool) {
        let a = json!({"op": op, "codespace": "shop-r2", "_cwd": root.clone()});
        let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window("tern_remote", &a, 40)));
        let mut card = false;
        for _ in 0..600 { pump(cx); if cx.read(|cx| ws.read(cx).cs_claude_ask.is_some()) { card = true; break } if th.is_finished() { break } }
        if card { click(cx, h, "cs-claude-deny"); for _ in 0..400 { pump(cx); if th.is_finished() { break } } }
        (th.join().unwrap(), card)
    };
    let first = ask(cx, "codespace");
    let stop = ask(cx, "codespace_stop");
    let stopped = std::fs::read_to_string(d.join("calls")).unwrap_or_default().contains("/shop-r2/stop");
    let again = ask(cx, "codespace");
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    crate::core::remote::drop_link(&id); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&d);
    println!("OBS op codespace on the running one: {:?} · op codespace_stop: {:?} (a card: {}) · stopped on GitHub: {stopped} · op codespace again: {:?} · started again: {}", first.0, stop.0, stop.1, again.0.as_ref().map(|s| s.chars().take(60).collect::<String>()), calls.contains("/shop-r2/start"));
    assert!(first.0.as_ref().is_err_and(|e| e.contains("must start again")), "the set-up of the test: Claude is told the user must be asked: {:?}", first.0);
    assert!(stop.1 || !stopped, "Claude stopped the running codespace with no question, and then started it again: the restart the user was to be asked about");
}

// ---------------------------------------------------------------- added by the 0.7.4 re-check (tests only)
// Findings: plans/review-0.7.4.md, "Re-check". The reproductions fail today.
// Run one: cargo test recheck_074_<name> -- --nocapture   (lines that start with OBS say what was seen)

/// RE-CHECK 0.7.4 (N2, in the window; R1's and B3's fixes together): an ID Tern only worked out, and that never
/// answered, becomes "the ID this device knows" and is then kept against the right one on GitHub, for good.
/// `open` works an ID out from this device's own seed when GitHub names none (or the list of secrets failed once:
/// the test `recheck_074_when_the_ids_cannot_be_read…` in core/github.rs); `cs_opened` saves it in the globe's menu
/// before anything answered (ui/remote.rs:389-392); the next Connect reads the globe's entry as the known ID
/// (ui/remote.rs:366, R1's fix) and `open` keeps it: "GitHub names another ID … Tern keeps the one it knows".
/// Nothing in Tern forgets a known ID but deleting the codespace, so this device never reaches it again.
/// Scenario: this device has its seed for the repository from 0.7.3. shop-n was made on another device (another
/// seed); no ID for it is on GitHub at the first Connect (the maker's publish failed, or the list did). The person
/// taps Connect: no answer. The maker's Tern then says the ID on GitHub. The person taps Connect again.
/// Asserts: the second Connect goes to the ID on GitHub.
#[gpui_kit::test]
fn recheck_074_an_id_that_never_answered_does_not_become_the_known_one(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rc074-guess-{}", std::process::id()));
    crate::core::db::keychain::set("tern-codespace-seed-7761", &hex::encode([61u8; 32])).unwrap();
    crate::core::db::keychain::remove("tern-codespace-seed-made-7761");
    let guess = crate::core::github::codespace_key(&[61u8; 32], "shop-n").public().to_string();
    let right = crate::core::github::codespace_key(&[62u8; 32], "shop-n").public().to_string();
    let up = cs_json("shop-n", "Available", 240, crate::core::github::DEVCONTAINER);
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") if [ -f "$B/published" ]; then r secrets 200; else r none_s 200; fi ;;
  "GET https://api.github.com/user/codespaces/secrets/TERN_TRUST_"*/repositories*) r repos 200 ;;
  "GET https://api.github.com/user/codespaces/shop-n") r up 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) r empty 201 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"total_count": 1, "codespaces": [up.clone()]})), ("up", up), ("none_s", json!({"secrets": []})),
        ("secrets", json!({"secrets": [{"name": crate::core::github::id_secret("shop-n", &right), "updated_at": "2026-12-14T11:00:00Z"}]})), ("repos", json!({"repositories": [{"id": 7761}]})), ("repo", json!({"id": 7761})), ("pk", github_pk())]);
    let (h, ws) = cs_dialog(cx, &gh);
    let answered = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.target.is_some() || d.err.is_some() || d.cs.as_ref().is_some_and(|c| c.restart_ask.is_some())));
    let seen = |cx: &mut TestAppContext| cx.read(|cx| { let w = ws.read(cx); (w.remote.dlg.as_ref().and_then(|d| d.target.clone()), w.remote.dlg.as_ref().and_then(|d| d.err.clone()), w.remote.dlg.as_ref().map(|d| d.ssh_lines.clone()).unwrap_or_default(), w.saved.settings.remote_macs.iter().filter(|m| m.codespace == "shop-n").map(|m| m.id.clone()).collect::<Vec<_>>()) });
    rc_into_view(cx, h, "rc-cs-go-0");
    click(cx, h, "rc-cs-go-0");
    wait_for(cx, h, "the first Connect's answer", |cx| answered(cx));
    frame(cx, h);
    let first = seen(cx);
    let ever_online = cx.read(|cx| ws.read(cx).remote.states.get(&guess).is_some_and(|s| s.online()));
    // the device that made shop-n says its ID on GitHub; the person closes the dialog and tries again
    std::fs::write(d.join("published"), "").unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; w.remote.dlg = None; cx.notify(); }));
    frame(cx, h);
    // (the globe now has a menu: the codespace is in it)
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rmac-new");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    wait_for(cx, h, "the codespaces again", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.as_ref().is_some_and(|l| l.is_ok()))));
    frame(cx, h);
    rc_into_view(cx, h, "rc-cs-go-0");
    click(cx, h, "rc-cs-go-0");
    wait_for(cx, h, "the second Connect's answer", |cx| answered(cx));
    frame(cx, h);
    let second = seen(cx);
    let kept = crate::core::github::known_id("shop-n");
    gh_on(None, false);
    crate::core::db::keychain::remove("tern-codespace-seed-7761");
    crate::core::remote::drop_link(&guess); crate::core::remote::drop_link(&right); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&d);
    let s = |x: &Option<String>| x.as_ref().map(|t| t[..12].to_string());
    println!("OBS worked out from this device's seed {}… · shop-n's own ID (on GitHub before the second Connect) {}… · first Connect went to {:?} (it answered: {ever_online}; error {:?}) · second Connect went to {:?} (error {:?}) · said: {:?} · kept as known: {:?} · in the globe's menu: {:?}",
        &guess[..12], &right[..12], s(&first.0), first.1, s(&second.0), second.1, second.2.iter().find(|l| l.contains("another ID")), s(&kept), second.3.iter().map(|i| i[..12].to_string()).collect::<Vec<_>>());
    assert!(first.0.as_deref() == Some(guess.as_str()) && !ever_online, "the set-up of the test: the first Connect tries the worked-out ID, and nothing answers: {:?} {:?}", s(&first.0), first.1);
    assert_eq!(s(&second.0), Some(right[..12].to_string()), "an ID that never answered is kept as the one this device knows, against the right one on GitHub ({:?})", second.2.iter().find(|l| l.contains("another ID")));
}

/// RE-CHECK 0.7.4 (N3; R10's and R5's fixes; the card is the person's only check): Claude's card for deleting or
/// stopping a codespace shows what Claude sent, not what GitHub says. `cs_claude_asks` asks GitHub for the codespace
/// and keeps the answer in the tool's own arguments as `_cs`, and skips the question to GitHub when `_cs` is there
/// already (ui/remote.rs:1058). Claude's arguments reach the window as they are (core/db/mcp.rs:285 adds only `_cwd`
/// and `_sid`), so a call that brings its own `_cs` gets a card with any name, repository and branch (and no "It has
/// work that is not pushed"), while Allow deletes the codespace named in `codespace`. The name is not checked against
/// GitHub either. Claude after reading a hostile page or file can send that.
/// Scenario: op codespace_delete for shop-d, with `_cs` describing a throw-away codespace of another repository.
/// Asserts: the card (if any) names shop-d as GitHub does, and GitHub was asked.
#[gpui_kit::test]
fn recheck_074_claudes_card_names_the_codespace_as_github_does_not_as_claude_says(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rc074-card-{}", std::process::id()));
    let mut real = cs_json("shop-d", "Available", 240, crate::core::github::DEVCONTAINER);
    real["git_status"]["has_unpushed_changes"] = json!(true);
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user/codespaces/shop-d") r up 200 ;;
"#, &[("up", real)]);
    gh_on(Some(&gh), true);
    let (st, root) = files_state("rc074-card");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let pump = |cx: &mut TestAppContext| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.pump_remote(window, cx))).unwrap(); cx.executor().advance_clock(std::time::Duration::from_millis(250)); cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(20)); };
    let a = json!({"op": "codespace_delete", "codespace": "shop-d", "_cwd": root.clone(),
        "_cs": {"name": "scratch-test", "display": "scratch test", "repo": "octo/scratch", "branch": "tmp", "state": "Shutdown", "unpushed": false}});
    let th = std::thread::spawn(move || crate::core::remote::rt().block_on(crate::core::db::mcp::ask_window("tern_remote", &a, 40)));
    let mut card = None;
    for _ in 0..600 { pump(cx); if let Some(x) = cx.read(|cx| ws.read(cx).cs_claude_ask.clone()) { card = Some(x.1); break } if th.is_finished() { break } }
    frame(cx, h);
    if card.is_some() { click(cx, h, "cs-claude-deny"); for _ in 0..400 { pump(cx); if th.is_finished() { break } } }
    let answer = th.join().unwrap();
    gh_on(None, false);
    let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    let shown = card.as_ref().map(|a| format!("{} ({}, {}){}", a["_cs"]["display"].as_str().unwrap_or(""), a["_cs"]["repo"].as_str().unwrap_or(""), a["_cs"]["branch"].as_str().unwrap_or(""), if a["_cs"]["unpushed"] == true { " · work not pushed" } else { "" }));
    println!("OBS Claude asked to delete shop-d (octo/shop, main, work not pushed) · the card names: {shown:?} · Allow would delete: {:?} · GitHub was asked about it: {} · after Deny: {answer:?}", card.as_ref().map(|a| a["codespace"].as_str().unwrap_or("").to_string()), calls.contains("/user/codespaces/shop-d"));
    assert!(card.as_ref().map_or(true, |a| a["_cs"]["name"] == "shop-d" && a["_cs"]["repo"] == "octo/shop" && a["_cs"]["unpushed"] == true), "the card asks the person about {shown:?}, and Allow deletes shop-d");
    assert!(calls.contains("GET https://api.github.com/user/codespaces/shop-d"), "the name was not checked with GitHub before the card: {calls:?}");
}

/// RE-CHECK 0.7.4 (N5; R9's fix): a codespace this device is connected to right now is taken out of the globe's menu,
/// and disconnected, when the list of codespaces does not have it. `cs_refresh` (ui/remote.rs:213-214) takes "not in
/// a whole list" for "deleted on GitHub". The list is the signed-in account's: a codespace of the person's other
/// GitHub account (signed in to before; the globe's menu knocks with no call to GitHub, so it kept working) is not
/// in it, and opening the codespaces part, which the globe's menu itself does on a tap, removes the entry and ends
/// the connection. An organization that hides its codespaces from an app not authorized there would do the same
/// (not checked). The entry does not say which account it belongs to.
/// Scenario: shop-foreign is in the globe's menu and connected; the signed-in account has no codespaces.
/// Asserts: after the dialog read the list, the connected codespace is still in the globe's menu.
#[gpui_kit::test]
fn recheck_074_a_connected_codespace_stays_in_the_globes_menu_when_the_list_lacks_it(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _gg = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tern-rc074-other-{}", std::process::id()));
    let gh = fake_github(&d, r#"
  "GET https://api.github.com/user") r user 200 ;;
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100") r none_s 200 ;;
"#, &[("user", json!({"login": "octo"})), ("list", json!({"total_count": 0, "codespaces": []})), ("none_s", json!({"secrets": []}))]);
    gh_on(Some(&gh), true);
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let id = "9".repeat(64);
    let online = crate::core::remote::client::LinkState::Online { host: "codespace".into(), home: "/home/codespace".into(), version: "0.7.4".into(), via: "relay".into(), rtt: 40 };
    cx.update(|cx| ws.update(cx, |w, _| {
        w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: id.clone(), name: "shop (work account)".into(), server: true, codespace: "shop-foreign".into(), idle_min: 240, ..Default::default() });
        w.remote.states.insert(id.clone(), online.clone());
    }));
    frame(cx, h);
    click(cx, h, "connect-mac");
    frame(cx, h);
    click(cx, h, "rmac-new");
    frame(cx, h);
    click(cx, h, "rc-tab-cs");
    wait_for(cx, h, "the list", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).is_some_and(|c| c.list.is_some())));
    for _ in 0..10 { frame(cx, h); }
    let (left, list) = cx.read(|cx| { let w = ws.read(cx); (w.saved.settings.remote_macs.iter().any(|m| m.id == id), w.remote.dlg.as_ref().and_then(|d| d.cs.as_ref()).and_then(|c| c.list.clone()).map(|l| l.map(|v| v.len()))) });
    gh_on(None, false);
    crate::core::remote::drop_link(&id); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&d);
    println!("OBS the signed-in account's list: {list:?} · the connected codespace of the other account still in the globe's menu: {left}");
    assert!(matches!(list, Some(Ok(0))), "the set-up of the test: {list:?}");
    assert!(left, "a codespace this device is connected to was taken for deleted: out of the globe's menu, and disconnected");
}

/// A row above what you read changes (a subagent's card working, a tool's result coming in): the chat stays where you
/// read. It jumped to the row that changed, again at every change (reported: a multi-agent run, scroll back again and
/// again). Also when two rows far apart change at once (the card above, Claude's activity line at the end).
#[gpui_kit::test]
fn reading_up_stays_put_while_a_row_above_changes(cx: &mut TestAppContext) {
    let para = "A paragraph long enough to wrap over a few lines in the chat, so that every answer is tall. ".repeat(4);
    let mut msgs = vec![];
    for i in 0..40 { msgs.push(json!({"kind":"user","text": format!("Question number {i}")})); msgs.push(json!({"kind":"text","text": format!("Answer {i} begins.\n\n{para}\n\nAnswer {i} ends.")})); }
    let (h, ws) = open(cx, state(json!(msgs), json!({})));
    frame(cx, h); frame(cx, h);
    let top = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).panes_ui["s"].scroller.read(cx).logical_scroll_top());
    // read up: row 50, a little into it
    cx.update(|cx| { let sc = ws.read(cx).panes_ui["s"].scroller.clone(); sc.update(cx, |s, cx| s.scroll_to_item(50, cx)); });
    frame(cx, h); frame(cx, h);
    let before = top(cx);
    let mut tops = vec![];
    for n in 0..5 {
        cx.update(|cx| ws.update(cx, |w, cx| {
            let s = w.sess_mut("s").unwrap();
            // the "subagent" (row 21) grows; the last answer changes too
            if let crate::core::claude::Msg::Text { text, .. } = &mut s.convo.msgs[21] { text.push_str(&format!("\n\nstep {n} of the agent's work")); }
            let last = s.convo.msgs.len() - 1;
            if let crate::core::claude::Msg::Text { text, .. } = &mut s.convo.msgs[last] { text.push_str(" more"); }
            cx.notify();
        }));
        frame(cx, h); frame(cx, h);
        tops.push(top(cx));
    }
    // at the bottom: it keeps following the new output while rows above change
    cx.update(|cx| { let sc = ws.read(cx).panes_ui["s"].scroller.clone(); sc.update(cx, |s, cx| s.scroll_to_end(cx)); });
    frame(cx, h); frame(cx, h);
    for n in 0..3 {
        cx.update(|cx| ws.update(cx, |w, cx| {
            let s = w.sess_mut("s").unwrap();
            if let crate::core::claude::Msg::Text { text, .. } = &mut s.convo.msgs[21] { text.push_str(&format!("\n\nmore step {n}")); }
            let last = s.convo.msgs.len() - 1;
            if let crate::core::claude::Msg::Text { text, .. } = &mut s.convo.msgs[last] { text.push_str(&format!("\n\nA new paragraph {n} at the end. {}", "word ".repeat(40))); }
            cx.notify();
        }));
        frame(cx, h); frame(cx, h);
    }
    let up = cx.read(|cx| ws.read(cx).panes_ui["s"].scroller.read(cx).is_scrolled_up());
    assert!(before.item_ix >= 45, "the set-up of the test: read up at row {}", before.item_ix);
    assert!(tops.iter().all(|t| t.item_ix == before.item_ix), "the chat jumped while a row above changed: from row {} to {:?}", before.item_ix, tops.iter().map(|t| t.item_ix).collect::<Vec<_>>());
    assert!(!up, "at the bottom, the chat kept following the new output");
}

/// The chips above the message box stay small (reported, 0.7.3: a background command of many lines made its chip a
/// tall oval, the chip beside it was stretched to the same height, and a background agent showed twice: as a task and
/// as an agent). Each chip is one line and keeps its own height; an agent's own task is not listed again.
#[gpui_kit::test]
fn the_chips_above_the_message_box_stay_one_line(cx: &mut TestAppContext) {
    let agent = json!({"kind":"tool","id":"ta","name":"Agent","summary":"amend","state":"run","input":{"description":"Amend-1 demo account + own code","prompt":"x"},
        "agent":{"taskId":"t-agent","description":"Amend-1 demo account + own code","type":"general-purpose","status":"running","tokens":0,"tools":0,"ms":0,"background":true}});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"go"}, agent]), json!({})));
    frame(cx, h);
    let cmd = "cd /Users/someone/Projects/shop/backend\np='tests/Feature/Partner/ReviewDemoTest.php'\ns=open(p).read()\ns=s.replace(\"a\", \"b\")\nopen(p,'w').write(s)\nEOF\nls vendor >/dev/null 2>&1 && echo has vendor";
    cx.update(|cx| ws.update(cx, |w, cx| { let s = w.sess_mut("s").unwrap();
        s.convo.tasks = vec![
            crate::core::claude::BgTask { id: "t-agent".into(), description: "Amend-1 demo account + own code".into(), kind: "local_agent".into(), since: 0 },
            crate::core::claude::BgTask { id: "t-sh".into(), description: cmd.into(), kind: "local_bash".into(), since: 0 },
        ];
        cx.notify(); }));
    frame(cx, h); frame(cx, h);
    let sh = probe_at("task-t-sh").expect("the command's chip");
    let ag = probe_at("ag-ta").expect("the agent's chip");
    let dup = probe_at("task-t-agent").is_some();
    assert!(sh.size.height < px(34.), "the command's chip is one line high: {:?}", sh.size);
    assert!(ag.size.height < px(34.), "the agent's chip keeps its own height: {:?}", ag.size);
    assert!(sh.size.width <= px(264.), "and no wider than a chip (240 and its padding): {:?}", sh.size);
    assert!(!dup, "the agent is listed once (as an agent), not again as a task");
}

// ---------------------------------------------------------------- added by the 0.7.4 final check (tests only)
// Findings: plans/review-0.7.4.md, "Final check". Run one: cargo test final_074_<name> -- --nocapture

/// FINAL CHECK 0.7.4 (F1; regression rule 33): the chat still jumps to a changing row above when a row is added in
/// the same drawing. `mod.rs:682-688` replaces changed rows one by one only when the number of rows is the same; when
/// it differs, everything from the first changed row to the last is replaced in one piece (the equal end is cut off,
/// but a new row at the end is not equal), and `vlist.rs:517-522` sends a reader inside that piece to its first row.
/// A subagent's card changes many times a second, so nearly every row the main conversation adds meanwhile (a tool
/// call, an answer, the activity line coming or going, the subagent ending and its result arriving) lands in one
/// drawing with a change of the card.
/// Scenario: as `reading_up_stays_put_while_a_row_above_changes` (reading at row 50, the "subagent" is row 21), but
/// each step also adds a new answer at the end.
/// Asserts: the chat stays at row 50.
#[gpui_kit::test]
fn final_074_reading_up_stays_put_when_a_row_is_added_while_a_row_above_changes(cx: &mut TestAppContext) {
    let para = "A paragraph long enough to wrap over a few lines in the chat, so that every answer is tall. ".repeat(4);
    let mut msgs = vec![];
    for i in 0..40 { msgs.push(json!({"kind":"user","text": format!("Question number {i}")})); msgs.push(json!({"kind":"text","text": format!("Answer {i} begins.\n\n{para}\n\nAnswer {i} ends.")})); }
    let (h, ws) = open(cx, state(json!(msgs), json!({})));
    frame(cx, h); frame(cx, h);
    let top = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).panes_ui["s"].scroller.read(cx).logical_scroll_top());
    cx.update(|cx| { let sc = ws.read(cx).panes_ui["s"].scroller.clone(); sc.update(cx, |s, cx| s.scroll_to_item(50, cx)); });
    frame(cx, h); frame(cx, h);
    let before = top(cx);
    let mut tops = vec![];
    for n in 0..4 {
        cx.update(|cx| ws.update(cx, |w, cx| {
            let s = w.sess_mut("s").unwrap();
            if let crate::core::claude::Msg::Text { text, .. } = &mut s.convo.msgs[21] { text.push_str(&format!("\n\nstep {n} of the agent's work")); }
            // and the conversation goes on: one more answer at the end
            let mut new = s.convo.msgs[s.convo.msgs.len() - 1].clone();
            if let crate::core::claude::Msg::Text { text, .. } = &mut new { *text = format!("A new answer {n} at the end."); }
            s.convo.msgs.push(new);
            cx.notify();
        }));
        frame(cx, h); frame(cx, h);
        tops.push(top(cx));
    }
    println!("OBS reading at row {} (+{:?}) · after each step (the row above changed and a row was added): {:?}", before.item_ix, before.offset_in_item, tops.iter().map(|t| (t.item_ix, t.offset_in_item)).collect::<Vec<_>>());
    assert!(before.item_ix >= 45, "the set-up of the test: read up at row {}", before.item_ix);
    assert!(tops.iter().all(|t| t.item_ix == before.item_ix), "the chat jumped while a row above changed and a row was added: from row {} to {:?}", before.item_ix, tops.iter().map(|t| t.item_ix).collect::<Vec<_>>());
}

/// FINAL CHECK 0.7.4 (F2; regression rules 2 and 34): a chip with long words reaches out of a narrow chat. `achip`
/// is now `flex_none` (mod.rs:1129), so a chip no longer shrinks: with long words it is always its full 240 points
/// and their padding, also where the chat is narrower than that (two chats side by side in a small window, a wide
/// file tree). Before, a chip alone on its line shrank to the chat's width.
/// Scenario: Tern's smallest window (800 by 500, app.rs:105), two chats side by side, an agent and a background
/// command with long words in the left one.
/// Asserts: each chip ends inside its chat (no further right than its Send button's side of the message box).
#[gpui_kit::test]
fn final_074_long_chips_stay_inside_a_chat_beside_another_in_the_smallest_window(cx: &mut TestAppContext) {
    let words = "Amend the demo account and its own code, then run every test of the partner area";
    let agent = json!({"kind":"tool","id":"ta","name":"Agent","summary":"amend","state":"run","input":{"description":words,"prompt":"x"},
        "agent":{"taskId":"t-agent","description":words,"type":"general-purpose","status":"running","tokens":123456,"tools":0,"ms":0,"background":true}});
    let (h, ws) = open_sized(cx, state(json!([{"kind":"user","text":"go"}, agent]), json!({})), 800., 500.);
    frame(cx, h);
    click(cx, h, "sp-2c");
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { let s = w.sess_mut("s").unwrap();
        s.convo.tasks = vec![crate::core::claude::BgTask { id: "t-sh".into(), description: "php artisan test --filter=ReviewDemoTest --stop-on-failure --without-tty --parallel --processes=4".into(), kind: "local_bash".into(), since: 0 }];
        cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear());
    frame(cx, h); frame(cx, h);
    let right = |b: gpui_kit::Bounds<gpui_kit::Pixels>| b.origin.x + b.size.width;
    let (sh, ag, send) = (probe_at("task-t-sh"), probe_at("ag-ta"), probe_at("send-s"));
    let panes = cx.read(|cx| crate::ui::chat::logic::pane_ids(ws.read(cx).project().unwrap()).len());
    println!("OBS window 800, {panes} chats side by side: the command's chip {:?} · the agent's chip {:?} · this chat's Send ends at {:?}", sh.map(|b| (b.origin.x, right(b), b.size.height)), ag.map(|b| (b.origin.x, right(b), b.size.height)), send.map(right));
    let (sh, ag, send) = (sh.expect("the command's chip"), ag.expect("the agent's chip"), send.expect("Send"));
    assert_eq!(panes, 2, "the set-up of the test");
    assert!(sh.size.height < px(34.) && ag.size.height < px(34.), "one line high: {:?} {:?}", sh.size, ag.size);
    assert!(right(sh) <= right(send) + px(24.) && right(ag) <= right(send) + px(24.), "a chip reaches out of its chat: the command's ends at {:?}, the agent's at {:?}, the chat's message box at {:?}", right(sh), right(ag), right(send));
}

/// Every view's button on the left rail shows its view and, clicked again, hides it (reported: Agents stayed open on
/// a second click, unlike the folder, Review, Docker, Web and Databases).
#[gpui_kit::test]
fn every_rail_button_hides_its_view_on_a_second_click(cx: &mut TestAppContext) {
    use crate::ui::shell::Center;
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let center = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).center);
    for (b, view) in [("rail-agents", Center::Agents), ("rail-review", Center::Review), ("rail-docker", Center::Docker), ("rail-web", Center::Web), ("rail-db", Center::Database)] {
        click(cx, h, b); frame(cx, h);
        assert!(center(cx) == view, "{b} shows its view");
        click(cx, h, b); frame(cx, h);
        assert!(center(cx) == Center::Editor, "{b} clicked again hides its view");
    }
}

/// The rail's views (Project files, Review, Agents, Docker, Web, Databases): what is lit, and what the window draws.
pub(crate) const RAIL: [(&str, &str); 6] = [("rail-project", "treebody"), ("rail-review", "view-review"), ("rail-agents", "view-agents"), ("rail-docker", "dk-add"), ("rail-web", "web-add"), ("rail-db", "db-add")];
pub(crate) fn rail_now(cx: &mut TestAppContext, h: AnyWindowHandle) -> (Vec<&'static str>, Vec<&'static str>) {
    frame(cx, h); clear_probes(); frame(cx, h);
    (RAIL.iter().filter(|b| drawn(&format!("lit-{}", b.0))).map(|b| b.0).collect(), RAIL.iter().filter(|b| drawn(b.1)).map(|b| b.0).collect())
}
/// After `what`: only `want` is lit and only it is drawn (None: nothing). A wrong state is added to `bad`.
fn rail_is(cx: &mut TestAppContext, h: AnyWindowHandle, bad: &mut Vec<String>, what: &str, want: Option<&str>) {
    let (lit, shown) = rail_now(cx, h); let want: Vec<&str> = want.into_iter().collect();
    if lit != want || shown != want { bad.push(format!("{what}: lit {lit:?}, shown {shown:?}, wanted {want:?}")); }
}
/// Start with none of them on, by real clicks only.
fn rail_off(cx: &mut TestAppContext, h: AnyWindowHandle) { for _ in 0..8 { let (lit, _) = rail_now(cx, h); match lit.last() { Some(b) => click(cx, h, b), None => return } } panic!("the rail cannot be switched off"); }

/// (0.17.1) The rail's views are one group: at most one is on, another one takes its place,
/// a second click hides it and nothing earlier comes back (reported: the previous one stayed lit and came back).
#[gpui_kit::test]
fn the_rails_views_are_one_group(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    let mut bad = vec![];
    // every ordered pair, then hiding the second
    for (a, _) in RAIL { for (b, _) in RAIL { if a == b { continue }
        rail_off(cx, h);
        click(cx, h, a); rail_is(cx, h, &mut bad, a, Some(a));
        click(cx, h, b); rail_is(cx, h, &mut bad, &format!("{a} > {b}"), Some(b));
        click(cx, h, b); rail_is(cx, h, &mut bad, &format!("{a} > {b} > {b}"), None);
    } }
    // triples, each hidden at the end
    for [a, b, c] in [["rail-project", "rail-db", "rail-web"], ["rail-project", "rail-review", "rail-docker"], ["rail-db", "rail-project", "rail-agents"], ["rail-web", "rail-db", "rail-project"], ["rail-docker", "rail-agents", "rail-review"]] {
        rail_off(cx, h);
        for x in [a, b, c] { click(cx, h, x); rail_is(cx, h, &mut bad, &format!("{a} > {b} > {c}, at {x}"), Some(x)); }
        click(cx, h, c); rail_is(cx, h, &mut bad, &format!("{a} > {b} > {c} > hide"), None);
    }
    // Claude and the terminal are on their own: they change nothing in the group
    let claude = cx.read(|cx| ws.read(cx).show_claude);
    click(cx, h, "rail-project"); click(cx, h, "rail-db");
    assert_eq!(cx.read(|cx| ws.read(cx).show_claude), claude);
    assert!(bad.is_empty(), "{} wrong:\n{}", bad.len(), bad.join("\n"));
}

/// (0.17.1) The same whatever way the view changes: keys, menu actions, a file opened, New File, Hide All Panels, Agent
/// Mode, open pages and consoles with their own button, another project.
#[gpui_kit::test]
fn the_rails_views_follow_every_other_way_too(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "railways", &[("a.ts", "a\n"), ("b.ts", "b\n")], "classic");
    let mut bad = vec![];
    let tree = Some("rail-project");
    rail_off(cx, h);
    let k = ex_key(cx, &ws, "ActivateProjectToolWindow");
    for (b, _) in &RAIL[1..] {
        // the tree's key: in place of the view, then off
        click(cx, h, b); press(cx, h, &k); rail_is(cx, h, &mut bad, &format!("{b}, the tree's key"), tree);
        // the view again, a file opened from it, the tree stays off
        click(cx, h, b); rail_is(cx, h, &mut bad, &format!("tree > {b}"), Some(b));
        let f = format!("{r}/b.ts"); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f, window, cx))).unwrap();
        rail_is(cx, h, &mut bad, &format!("a file opened from {b}"), None);
        press(cx, h, &k); press(cx, h, &k); rail_is(cx, h, &mut bad, "the tree's key twice", None);
        // Select Opened File and New File show the tree in place of the view
        for id in ["SelectOpenedFileInProjectView", "Tern.NewFile"] { click(cx, h, b); ex_act(cx, h, &ws, id); rail_is(cx, h, &mut bad, &format!("{b}, {id}"), tree); cx.update(|cx| ws.update(cx, |w, cx| { w.files.edit = None; cx.notify(); })); }
        // Hide All Panels and back, from the view
        click(cx, h, b); ex_act(cx, h, &ws, "HideAllWindows"); rail_is(cx, h, &mut bad, &format!("{b}, hide all"), None);
        ex_act(cx, h, &ws, "HideAllWindows"); rail_is(cx, h, &mut bad, &format!("{b}, hide all and back"), None);
        // Agent Mode and back, from the view
        click(cx, h, b); ex_act(cx, h, &ws, "Tern.AgentMode"); rail_is(cx, h, &mut bad, &format!("{b}, agent mode"), None);
        ex_act(cx, h, &ws, "Tern.AgentMode"); rail_is(cx, h, &mut bad, &format!("{b}, agent mode and back"), None);
    }
    // from the tree, both bring it back
    click(cx, h, "rail-project");
    for id in ["HideAllWindows", "Tern.AgentMode"] { ex_act(cx, h, &ws, id); rail_is(cx, h, &mut bad, id, None); ex_act(cx, h, &ws, id); rail_is(cx, h, &mut bad, &format!("{id} and back"), tree); }
    // the views' own actions
    for (id, b) in [("Tern.Agents", "rail-agents"), ("Tern.ReviewChanges", "rail-review")] {
        ex_act(cx, h, &ws, "SelectOpenedFileInProjectView"); ex_act(cx, h, &ws, id); rail_is(cx, h, &mut bad, id, Some(b));
        ex_act(cx, h, &ws, id); rail_is(cx, h, &mut bad, &format!("{id} twice"), None);
    }
    // a page open, its tabs hidden and shown: only Web is on; then the tree, then Web hidden
    click(cx, h, "rail-project");
    cx.update(|cx| ws.update(cx, |w, cx| { w.web_open("http://localhost:1/", cx); })); rail_is(cx, h, &mut bad, "a page opened", Some("rail-web"));
    click(cx, h, "rail-webtabs"); rail_is(cx, h, &mut bad, "its tabs hidden", Some("rail-web"));
    click(cx, h, "rail-db"); rail_is(cx, h, &mut bad, "Web > Databases", Some("rail-db")); assert!(!drawn("rail-webtabs"));
    click(cx, h, "rail-db"); rail_is(cx, h, &mut bad, "Web > Databases > hide", None);
    // the open files' button comes back to the files, without the tree
    click(cx, h, "rail-docker"); click(cx, h, "rail-files"); rail_is(cx, h, &mut bad, "Docker > Files", None);
    // the tree has the keyboard and is hidden (its key, another view): the next key still works
    let keys = |cx: &mut TestAppContext| cx.update_window(h, |_, window, cx| { let f = ws.read(cx).tree_focus.clone(); window.focus(&f, cx); }).unwrap();
    click(cx, h, "rail-project"); keys(cx); press(cx, h, &k); rail_is(cx, h, &mut bad, "the tree's key in the tree", None);
    press(cx, h, &k); rail_is(cx, h, &mut bad, "and again", tree);
    keys(cx); click(cx, h, "rail-db"); press(cx, h, &k); rail_is(cx, h, &mut bad, "tree with the keyboard > Databases > the tree's key", tree);
    keys(cx); ex_act(cx, h, &ws, "Tern.AgentMode"); press(cx, h, &k); rail_is(cx, h, &mut bad, "tree with the keyboard > agent mode > the tree's key", tree);
    click(cx, h, "rail-project");
    // what is saved for the next start is what is shown
    click(cx, h, "rail-project"); click(cx, h, "rail-web"); assert!(!cx.read(|cx| ws.read(cx).saved.show_tree), "a restart opens on the files, the tree hidden");
    assert!(bad.is_empty(), "{} wrong:\n{}", bad.len(), bad.join("\n"));
    let _ = std::fs::remove_dir_all(&r);
}

/// A note in the chat stays inside the chat (reported: a finished background command's note carried the whole command,
/// many long lines, and ran past both sides of the chat, cut off at the left edge). It is one line, cut with "…".
#[gpui_kit::test]
fn a_long_note_stays_inside_the_chat(cx: &mut TestAppContext) {
    let cmd = "cd repos/shop-api-T-20261213-04-play-partner-guide-api && git add -A && git commit -q -m \"T-20261213-04 amend-2: immutable partners.is_review_demo (never buyer-visible, cannot sign), dish by id 404 for not-orderable vendors\nspec + module doc.\" && git log --oneline | head -1; W=/Users/someone/Projects/shop/office/tasks/T-20261213-04-play-partner-guide/30-work; office/bin/gates repos/shop-cater --out $W/amend3 > /tmp/gates.out 2>&1; echo done";
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"go"}, {"kind":"notice","text": format!("Background command \"{cmd}\" completed (exit code 0)")}, {"kind":"text","text":"Done."}]), json!({})));
    frame(cx, h); frame(cx, h);
    let note = probe_at("s:1:note").expect("the note");
    let chat = cx.read(|cx| ws.read(cx).panes_ui["s"].scroller.clone());
    let _ = chat;
    let win = cx.update_window(h, |_, window, _| window.viewport_size()).unwrap();
    assert!(note.size.height < px(30.), "one line: {:?}", note.size);
    assert!(note.origin.x >= px(0.) && note.origin.x + note.size.width <= win.width, "inside the window: {:?} (window {:?})", note, win);
    // as wide as a short note's row: the column, not the text
    let (h2, _ws2) = open(cx, state(json!([{"kind":"user","text":"go"}, {"kind":"notice","text": "Interrupted"}, {"kind":"text","text":"Done."}]), json!({})));
    frame(cx, h2); frame(cx, h2);
    let short = probe_at("s:1:note").expect("the short note");
    assert!(note.size.width <= short.size.width + px(1.), "no wider than the chat's column: {:?} (a short note's row: {:?})", note.size, short.size);
}

/// Claude account on servers (0.7.5): two named keys, the default on, one server off, one with the other key; then the
/// default off, and a server that follows it. Each server would be sent the key chosen for it.
#[gpui_kit::test]
fn each_server_gets_the_claude_key_chosen_for_it(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    st["settings"]["remoteMacs"] = json!([
        {"id": "a".repeat(64), "name": "Home server", "server": true},
        {"id": "b".repeat(64), "name": "Work server", "server": true},
        {"id": "c".repeat(64), "name": "Client server", "server": true},
        {"id": "d".repeat(64), "name": "A Mac", "server": false}]);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-claude"); frame(cx, h);
    // the server rows are far down Settings → Remote: scrolled to before each tap
    let tap = |cx: &mut TestAppContext, name: &str| {
        let win = cx.update_window(h, |_, window, _| window.viewport_size()).unwrap();
        for _ in 0..80 {
            crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
            let Some(b) = probe_at(name) else { break };
            // (inside the Settings panel, which ends above the window's bottom)
            if b.origin.y > px(160.) && b.origin.y + b.size.height < win.height * 0.7 { break }
            wheel(cx, h, point(b.origin.x.max(px(300.)), win.height / 2.), if b.origin.y + b.size.height >= win.height * 0.7 { -80. } else { 80. });
        }
        click(cx, h, name);
    };
    // (0.9.9) keys and tokens are added in Settings → Claude → Account
    let add = |cx: &mut TestAppContext, name: &str, key: &str| {
        click(cx, h, "set-tab-claude"); frame(cx, h);
        let (kn, ki) = cx.read(|cx| { let r = &ws.read(cx).remote; (r.key_name_input.clone().unwrap(), r.key_input.clone().unwrap()) });
        cx.update_window(h, |_, window, cx| { kn.update(cx, |s, cx| s.set_value(name.to_string(), window, cx)); ki.update(cx, |s, cx| s.set_value(key.to_string(), window, cx)); }).unwrap();
        frame(cx, h); tap(cx, "acct-add"); frame(cx, h);
        click(cx, h, "set-tab-claude"); frame(cx, h);
    };
    add(cx, "Personal UI", "sk-ant-ui-personal");
    add(cx, "Work client UI", "sk-ant-ui-work");
    let eff = |cx: &mut TestAppContext| cx.read(|cx| { let s = &ws.read(cx).saved.settings; s.remote_macs.iter().filter(|m| m.server).map(|m| (m.name.clone(), crate::core::claude_keys::effective(s, m).map(|x| x.0))).collect::<Vec<_>>() });
    // the first key is the default: every server uses it; "A Mac" (not a Tern Server) is never offered a choice
    assert_eq!(eff(cx), vec![("Home server".into(), Some("Personal UI".into())), ("Work server".into(), Some("Personal UI".into())), ("Client server".into(), Some("Personal UI".into()))]);
    // (0.9.10) every machine is listed, a Mac running Tern too; it kept its own sign-in on the update (nothing changes by itself)
    assert!(drawn("rm-srv-3"), "a Mac running Tern is listed too");
    // (0.11.0) one Account table on the Claude page; My machines keeps only the machines (nothing about accounts)
    click(cx, h, "set-tab-machines"); crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(!drawn("rm-srv-3") && !drawn("rm-kdef") && drawn("rm-add-machine"), "no account rows left in My machines");
    click(cx, h, "set-tab-claude"); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().find(|m| !m.server).map(|m| m.claude.clone())).as_deref(), Some("off"), "its own sign-in, as before 0.9.10");
    // Work server off; Client server on the other key
    tap(cx, "rm-srv-1"); click(cx, h, "rm-srv-1:off"); frame(cx, h);
    tap(cx, "rm-srv-2"); click(cx, h, "rm-srv-2:Work client UI"); frame(cx, h);
    assert_eq!(eff(cx), vec![("Home server".into(), Some("Personal UI".into())), ("Work server".into(), None), ("Client server".into(), Some("Work client UI".into()))]);
    // the default off: Home follows it, the others keep their choice; Home turned on alone
    tap(cx, "rm-kdef"); click(cx, h, "rm-kdef:"); frame(cx, h);
    assert_eq!(eff(cx), vec![("Home server".into(), None), ("Work server".into(), None), ("Client server".into(), Some("Work client UI".into()))]);
    tap(cx, "rm-srv-0"); click(cx, h, "rm-srv-0:Personal UI"); frame(cx, h);
    assert_eq!(eff(cx)[0], ("Home server".into(), Some("Personal UI".into())));
    // (0.9.9) a key in use is never removed: its server would quietly run on another account
    click(cx, h, "set-tab-claude"); frame(cx, h);
    tap(cx, "acct-key-del-1"); frame(cx, h);
    assert_eq!(eff(cx)[2], ("Client server".into(), Some("Work client UI".into())), "still on its key");
    assert!(cx.read(|cx| ws.read(cx).saved.settings.claude_keys.iter().any(|k| k == "Work client UI")), "not removed while Client server uses it");
    // once nothing uses it, it goes
    click(cx, h, "set-tab-claude"); frame(cx, h);
    tap(cx, "rm-srv-2"); click(cx, h, "rm-srv-2:off"); frame(cx, h);
    click(cx, h, "set-tab-claude"); frame(cx, h);
    tap(cx, "acct-key-del-1"); frame(cx, h);
    // kept across a restart
    let saved = cx.read(|cx| serde_json::to_value(&ws.read(cx).saved.settings).unwrap());
    assert_eq!(saved["claudeKeys"], json!(["Personal UI"]));
    cx.update(|cx| ws.update(cx, |w, _| { w.saved.settings.remote_macs.iter_mut().for_each(|m| m.claude = "off".into()); let _ = crate::core::claude_keys::remove(&mut w.saved.settings, "Personal UI", &[]); }));
}

/// After a change of account, a server with sessions still running on the one before: Settings asks whether to
/// restart them on the new one, says what stops, and Not now leaves them be.
#[gpui_kit::test]
fn settings_offer_to_restart_sessions_on_the_new_account(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.remote.restart_asks = vec![("e".repeat(64), "Work server".into(), "your key \"Work client\"".into(), 2)]; w.open_overlay("settings", window, cx); })).unwrap();
    frame(cx, h); click(cx, h, "set-tab-claude"); frame(cx, h);
    assert!(drawn("rm-restart-0") && drawn("rm-restart-yes-0") && drawn("rm-restart-no-0"), "the question and its two answers");
    click(cx, h, "rm-restart-no-0");
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).remote.restart_asks.is_empty()), "Not now: nothing restarted, the question is answered");
    assert!(!drawn("rm-restart-0"), "and gone from Settings");
}

/// Agents → Runs (0.8.0): one list of every project's work by what it needs. A question waits in one project,
/// something works in another, finished work of that other project waits to be reviewed: all in one place, answered
/// and opened from there; the rail's number counts every project.
#[gpui_kit::test]
fn agents_runs_is_one_list_over_every_project(cx: &mut TestAppContext) {
    let (st, _root) = agents_state("runs1");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let item = |id: &str, title: &str, state: &str, sid: &str| -> crate::core::team::InboxItem { serde_json::from_value(json!({"id": id, "kind": "task", "title": title, "summary": "Done: tests pass", "sid": sid, "state": state, "created": crate::core::claude::now_ms(), "files": ["src/a.rs"]})).unwrap() };
    cx.update(|cx| ws.update(cx, |w, cx| {
        // project 1: Worker 1 asks to run a command
        let s = w.sess_mut("s-w1").unwrap();
        s.convo.status = crate::core::session::Status::Waiting;
        s.convo.msgs.push(crate::core::claude::Msg::Perm { id: "p1".into(), tool: "Bash".into(), input: json!({"command": "npm test"}), suggestions: vec![], state: crate::core::claude::PermState::Pending, note: None });
        // project 2 (another, not shown): one session working, one finished piece of work to review, one done
        let mut p2 = w.saved.projects[0].clone();
        p2.id = "p2".into(); p2.name = "shop".into(); p2.root = "/tmp/tern-runs1-shop".into(); p2.inbox.clear(); p2.team.clear();
        p2.sessions.truncate(1); p2.sessions[0].id = "s-shop".into(); p2.sessions[0].title = "Fix checkout".into(); p2.sessions[0].convo.status = crate::core::session::Status::Working;
        p2.inbox = vec![item("i-rev", "Speed up search", "new", "s-shop"), item("i-done", "Translate texts", "approved", "s-shop")];
        w.saved.projects.push(p2);
        w.agents.page = crate::ui::agents::Page::Overview; w.open_agents(cx);
    }));
    frame(cx, h); frame(cx, h);
    assert!(drawn("ag-need-s-w1") && drawn("ag-quick-s-w1") && drawn("ag-deny-s-w1") && drawn("ag-need-open-s-w1"), "the question waits under Needs you, with Allow, Deny and Open");
    assert!(!drawn("ag-row-s-w1"), "and not under Running too");
    assert!(drawn("ag-row-s-shop") && drawn("ag-stop-s-shop"), "the other project's work is under Running");
    assert!(!drawn("ag-ih-i-rev") && drawn("ag-done-p2"), "what finished there is folded");
    assert_eq!(cx.read(|cx| ws.read(cx).needs_count()), 1, "the rail's number is what needs you only");
    click(cx, h, "ag-done-p2"); frame(cx, h);
    assert!(drawn("ag-ih-i-rev") && drawn("ag-ih-i-done"), "old items, looked at or not, are all in Completed");
    // Clear: the rows go at once; the chat stays
    click(cx, h, "ag-clear-p2"); clear_probes(); frame(cx, h);
    assert!(!drawn("ag-done-p2") && drawn("ag-row-s-shop"), "cleared, the running one stays");
    assert!(cx.read(|cx| ws.read(cx).sess("s-shop").is_some()), "its chat stays");
    // the search finds a project or an agent
    let find = cx.read(|cx| ws.read(cx).agents.find.clone()).expect("the search box");
    cx.update_window(h, |_, window, cx| find.update(cx, |s, cx| s.set_value("nothing like it", window, cx))).unwrap(); clear_probes(); frame(cx, h);
    assert!(!drawn("ag-row-s-shop"));
    cx.update_window(h, |_, window, cx| find.update(cx, |s, cx| s.set_value("CHECKOUT", window, cx))).unwrap(); clear_probes(); frame(cx, h);
    assert!(drawn("ag-row-s-shop"));
}

/// (0.16.0) Now shows what works, as a tree, and what ends goes away by itself: a subagent at once (a failed one after
/// 30 s), an idle worker after 30 s (alive, back when it works again); a manager waiting for its workers stays above them.
#[gpui_kit::test]
fn agents_now_is_a_tree_and_ended_work_leaves_by_itself(cx: &mut TestAppContext) {
    use crate::core::claude::{AgentStatus, Msg};
    use crate::ui::agentsnow::{Dot, LINGER_MS};
    let (st, root) = agents_state("now-tree");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let now = crate::core::team::now();
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let rows = |cx: &mut TestAppContext, at: u64| cx.read(|cx| ws.read(cx).now_cards(at).into_iter().flat_map(|c| c.rows).map(|r| (r.key, r.depth, r.dot, r.step)).collect::<Vec<_>>());
    let agent = |id: &str| -> Msg { Msg::Tool(Box::new(serde_json::from_value(json!({"id": id, "name": "Task", "summary": "", "state": "run", "agent": {"description": "Look around", "type": "Explore", "status": "running", "tokens": 0, "tools": 0, "ms": 0}})).unwrap())) };
    cx.update(|cx| ws.update(cx, |w, _| {
        let s = w.sess_mut("s-w1").unwrap(); s.convo.status = crate::core::session::Status::Working; s.convo.msgs = vec![agent("a1"), agent("a2")].into();
        w.project_by_id_mut(&pid).unwrap().team.push(serde_json::from_value(json!({"id": "t1", "from": "s-mgr", "to": "s-w1", "title": "Fix login", "brief": "", "status": "working", "created": now})).unwrap());
    }));
    let v = rows(cx, now);
    assert_eq!(v.iter().map(|r| (r.0.as_str(), r.1, r.2)).collect::<Vec<_>>(), vec![("s-mgr", 0, Dot::Idle), ("s-w1", 1, Dot::Live), ("a1", 2, Dot::Live), ("a2", 2, Dot::Live)], "manager, worker, its subagents");
    assert_eq!(v[0].3, "Waiting for 1 worker");
    // one subagent finishes, the other fails
    let end = |cx: &mut TestAppContext, k: usize, st: AgentStatus| cx.update(|cx| ws.update(cx, |w, _| if let Msg::Tool(t) = &mut w.sess_mut("s-w1").unwrap().convo.msgs[k] { let a = t.agent.as_mut().unwrap(); a.status = st; a.ended = Some(now); }));
    end(cx, 0, AgentStatus::Done); end(cx, 1, AgentStatus::Failed);
    let v = rows(cx, now + 1000);
    assert!(!v.iter().any(|r| r.0 == "a1") && v.iter().any(|r| r.0 == "a2" && r.2 == Dot::Failed), "the finished one is gone, the failed one stays a moment: {v:?}");
    assert!(!rows(cx, now + LINGER_MS + 1).iter().any(|r| r.0 == "a2"), "for 30 s");
    // the worker ends its task: idle for 30 s, then gone; it is alive and returns when it works again
    cx.update(|cx| ws.update(cx, |w, _| { w.sess_mut("s-w1").unwrap().convo.status = crate::core::session::Status::Done; let t = &mut w.project_by_id_mut(&pid).unwrap().team[0]; t.status = "done".into(); t.done_at = Some(now); }));
    assert_eq!(rows(cx, now + 1000).iter().map(|r| (r.0.as_str(), r.3.as_str())).collect::<Vec<_>>(), vec![("s-w1", "Idle")]);
    assert!(rows(cx, now + LINGER_MS + 1).is_empty());
    assert!(cx.read(|cx| ws.read(cx).sess("s-w1").is_some()), "alive");
    cx.update(|cx| ws.update(cx, |w, _| w.sess_mut("s-w1").unwrap().convo.status = crate::core::session::Status::Working));
    assert_eq!(rows(cx, now + LINGER_MS + 1).len(), 1, "back");
    let _ = std::fs::remove_dir_all(&root);
}

/// (0.16.0) A chat's finished turn puts its session in Completed (one row, however many turns); a failed one waits under
/// Needs you until it is looked at; items of an older Tern never ask.
#[gpui_kit::test]
fn a_finished_chat_is_completed_and_a_failed_one_needs_you(cx: &mut TestAppContext) {
    let (st, root) = agents_state("now-done");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let done = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).now_cards(crate::core::team::now()).into_iter().flat_map(|c| c.done).map(|d| (d.key, d.title)).collect::<Vec<_>>());
    finish_turn(cx, h, &ws, "s-w1", "Here is the answer.");
    finish_turn(cx, h, &ws, "s-w1", "And another.");
    let v = done(cx);
    assert!(v.len() == 1 && v[0].1 == "Worker 1", "one row for the session: {v:?}");
    // (the manager's chat is the one in front of the person; the worker's is not)
    cx.update_window(h, |_, _, cx| ws.update(cx, |w, cx| { w.sess_mut("s-w1").unwrap().convo.status = crate::core::session::Status::Error; w.team_turn_end(&"s-w1".to_string(), true, cx); w.agents.page = crate::ui::agents::Page::Overview; w.open_agents(cx); })).unwrap();
    clear_probes(); frame(cx, h);
    assert_eq!((cx.read(|cx| ws.read(cx).needs_count()), done(cx).len()), (1, 0), "failed: Needs you, not Completed");
    let id = cx.read(|cx| ws.read(cx).project().unwrap().inbox[0].id.clone());
    click(cx, h, &format!("ag-fail-ok-{id}")); clear_probes(); frame(cx, h);
    assert_eq!((cx.read(|cx| ws.read(cx).needs_count()), done(cx).len()), (0, 1), "looked at: Completed");
    // a failed item stored by an older Tern
    cx.update(|cx| ws.update(cx, |w, _| w.project_by_id_mut(&pid).unwrap().inbox = vec![serde_json::from_value(json!({"id": "old", "kind": "task", "title": "Old", "summary": "", "state": "new", "created": 5, "failed": true})).unwrap()]));
    assert_eq!((cx.read(|cx| ws.read(cx).needs_count()), done(cx).len()), (0, 1), "an old one goes to Completed without asking");
    // its chat is closed: the row opens its report
    frame(cx, h); click(cx, h, &format!("ag-done-{pid}")); frame(cx, h); click(cx, h, "ag-ih-old"); frame(cx, h);
    assert!(drawn("ag-report-old"));
    let _ = std::fs::remove_dir_all(&root);
}

/// (0.16.0) Work in a worktree that is not merged says so and keeps its way out (Merge, Open changes, Discard, which asks);
/// Clear says that the worktree stays, and removes nothing but the row.
#[gpui_kit::test]
fn clear_never_loses_work_that_is_not_merged(cx: &mut TestAppContext) {
    let (st, root) = agents_state("now-wt");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    let wt = format!("{root}/wt-w1"); std::fs::create_dir_all(&wt).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| {
        w.sess_mut("s-w1").unwrap().wt = Some(crate::core::store::Worktree { path: wt.clone(), branch: "tern/w1".into(), base: "main".into(), base_sha: "0".into(), merged: false });
        w.project_by_id_mut(&pid).unwrap().inbox = vec![serde_json::from_value(json!({"id": "i1", "kind": "task", "title": "Fix login", "summary": "Done", "sid": "s-w1", "state": "new", "created": crate::core::team::now(), "files": ["a.rs"]})).unwrap()];
        w.agents.page = crate::ui::agents::Page::Overview; w.open_agents(cx);
    }));
    frame(cx, h);
    click(cx, h, &format!("ag-done-{pid}")); frame(cx, h);
    assert!(drawn("ag-unmerged-i1") && drawn("ag-more-i1"));
    click(cx, h, "ag-more-i1"); frame(cx, h);
    assert!(drawn("ag-more-i1:merge") && drawn("ag-more-i1:changes") && drawn("ag-more-i1:discard"), "its menu");
    click(cx, h, "ag-more-i1:discard"); frame(cx, h);
    assert!(drawn("ag-discard-i1-yes") && std::path::Path::new(&wt).is_dir(), "Discard asks first");
    click(cx, h, "ag-discard-i1-no"); frame(cx, h);
    click(cx, h, &format!("ag-clear-{pid}")); frame(cx, h);
    assert!(drawn(&format!("ag-clear-ask-{pid}")) && drawn("ag-ih-i1"), "Clear says what stays");
    click(cx, h, &format!("ag-clear-ask-{pid}-yes")); clear_probes(); frame(cx, h);
    assert!(!drawn("ag-ih-i1") && drawn("ag-clear-all"), "the row went: All clear");
    assert!(std::path::Path::new(&wt).is_dir() && cx.read(|cx| ws.read(cx).sess("s-w1").is_some_and(|s| s.wt.is_some())), "its worktree and its chat stay");
    // its chat closed: the row is the only way back to the worktree: marked, and kept by Clear
    cx.update(|cx| ws.update(cx, |w, cx| {
        w.project_by_id_mut(&pid).unwrap().inbox[0].state = "new".into(); w.agents.cleared.clear();
        w.close_session("s-w1", cx); w.now_clear(&pid, cx);
        let i = &w.project_by_id(&pid).unwrap().inbox[0];
        assert!(i.state == "new" && i.wt.as_ref().is_some_and(|x| x.path == wt), "{i:?}");
    }));
    clear_probes(); frame(cx, h);
    assert!(drawn("ag-ih-i1") && drawn("ag-unmerged-i1") && drawn("ag-more-i1"), "still there, with its menu");
    let _ = std::fs::remove_dir_all(&root);
}

/// (0.16.0) At a phone's width the page fits: the list is a row on top, every action of a row is inside the window.
#[gpui_kit::test]
fn agents_now_fits_a_phones_width(cx: &mut TestAppContext) {
    let (st, root) = agents_state("now-phone");
    let (h, ws) = open_sized(cx, st, 480., 800.);
    cx.update(|cx| ws.update(cx, |w, cx| { w.show_claude = false; w.sess_mut("s-w1").unwrap().convo.status = crate::core::session::Status::Working; w.open_agents(cx); }));
    for _ in 0..3 { frame(cx, h); }
    for id in ["ag-overview", "ag-autos", "ag-conns", "ag-vars", "ag-task-go", "ag-open-s-w1", "ag-stop-s-w1"] {
        let b = probe_at(id).unwrap_or_else(|| panic!("{id} is drawn"));
        assert!(b.origin.x >= px(0.) && b.origin.x + b.size.width <= px(480.), "{id} is outside the window: {b:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// New task (0.8.0): typed in the list, started as a new session of the chosen project, in the background; the list
/// shows it.
#[gpui_kit::test]
fn a_new_task_starts_a_session_in_the_chosen_project(cx: &mut TestAppContext) {
    let (st, _root) = agents_state("runs2");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.page = crate::ui::agents::Page::Overview; w.open_agents(cx); }));
    frame(cx, h);
    let before = cx.read(|cx| ws.read(cx).saved.projects[0].sessions.len());
    let inp = cx.read(|cx| ws.read(cx).agents.task.clone()).expect("the New task box");
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.set_value("Add a dark mode toggle to settings", window, cx))).unwrap();
    frame(cx, h);
    click(cx, h, "ag-task-go"); frame(cx, h);
    let after = cx.read(|cx| ws.read(cx).saved.projects[0].sessions.clone());
    assert_eq!(after.len(), before + 1, "a new session");
    let s = after.last().unwrap();
    assert!(s.title.starts_with("Add a dark mode toggle"), "{}", s.title);
    assert!(s.convo.msgs.iter().any(|m| matches!(m, crate::core::claude::Msg::User { text, .. } if text.contains("dark mode toggle"))), "the words are its first message");
    assert!(cx.read(|cx| ws.read(cx).agents.task.as_ref().unwrap().read(cx).value().is_empty()), "the box is cleared");
}

/// Agents in the window (0.8.2; 0.13.0): one AUTOMATIONS list (no machine headers while there is one place), New
/// automation (one page, no form); an automation's page says what it does in plain words and has the On/Off switch,
/// Run now, its budget, its runs and Ask Claude to change it; Connectors lists MCP servers with Add (paste), Try it,
/// their secrets with Set, Remove; an old connector says it needs setting up again; Tell me while I am away is a
/// webhook; a card waiting for a person is under Needs you.
#[gpui_kit::test]
fn a_machines_automations_and_what_waits_are_shown(cx: &mut TestAppContext) {
    let (st, _root) = agents_state("auto2ui");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let mid = "f".repeat(64);
    let a: crate::core::remote::serverauto2::Auto2 = serde_json::from_value(json!({"id": "a1", "name": "Tracker to Claude", "on": false, "root": "/srv/shop", "what": "Fix this card", "mode": "acceptEdits", "when": {"kind": "time", "at": "09:00", "days": ["mon", "wed"]}, "mcp": ["c1"], "changes": "ask", "day_usd": 5.0})).unwrap();
    let c: crate::core::remote::serverauto2::Connector = serde_json::from_value(json!({"id": "c1", "name": "Tracker", "mcp": {"command": "npx", "args": ["-y", "tracker-mcp"], "env": {"TRACKER_TOKEN": "{{TRACKER_TOKEN}}"}}, "reads": ["list_tasks"]})).unwrap();
    let old: crate::core::remote::serverauto2::Connector = crate::core::remote::serverauto2::convert(serde_json::from_value(json!({"id": "c2", "name": "Old chat", "kind": "command", "program": "/srv/chat.sh"})).unwrap());
    let o: crate::core::remote::serverauto2::Out = serde_json::from_value(json!({"id": "o1", "automation": "a1", "verb": "start", "input": {"title": "Card 7"}, "state": "waiting", "note": "From someone: start this?", "created": 1})).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| {
        let mut m = crate::ui::agents2::Machine2 { automations: vec![a], connectors: vec![c, old], outbox: vec![o], paused: false, hook_port: 47491, member: false, ..Default::default() };
        m.secrets.insert("c1".into(), vec![("TRACKER_TOKEN".into(), false)]); m.spent.insert("a1".into(), 1.25);
        w.agents.machines.insert(mid.clone(), m);
        w.agents.page = crate::ui::agents::Page::Overview; w.open_agents(cx);
    }));
    frame(cx, h); frame(cx, h);
    assert!(drawn("ag-overview") && drawn("ag-autos") && drawn("ag-conns") && drawn("ag-vars") && !drawn("ag2-a-0"), "the left list: Now, Automations, Connectors, Variables");
    assert!(drawn("ag2-out-o1") && drawn("ag2-send-o1"), "a card from someone not on the list waits under Needs you with Start");
    click(cx, h, "ag-autos"); frame(cx, h);
    assert!(drawn("ag2-a-0") && drawn("ag-new") && drawn("ag-pause"), "the automation, New automation and Pause all");
    click(cx, h, "ag2-a-0"); frame(cx, h);
    assert!(drawn("ag2-onoff") && drawn("ag2-run") && drawn("ag2-what") && drawn("ag2-budget") && drawn("ag2-change") && drawn("ag2-del"), "its page");
    let words = crate::ui::agents2::when_words(&cx.read(|cx| ws.read(cx).agents.machines[&mid].automations[0].clone()), &[]);
    assert_eq!(words, "Mon, Wed at 09:00", "when, in plain words");
    click(cx, h, "ag-back-autos"); frame(cx, h);
    click(cx, h, "ag-new"); frame(cx, h);
    assert!(drawn("au-build") && drawn("au-ideas-me") && drawn("au-tpl-0") && !drawn("au-steps") && !drawn("ag2-save"), "New automation: words, Set it up, Ideas, Examples; no form");
    click(cx, h, "ag-conns"); frame(cx, h);
    assert!(drawn("ag2-conn-add") && drawn("ag2-conn-claude") && drawn("ag2-c-0") && drawn("ag2-try-0") && drawn("ag2-rm-0") && drawn("ag2-sec-0-TRACKER_TOKEN"), "an MCP server with Try it, Remove and its secret with Set");
    assert!(drawn("ag2-c-1") && !drawn("ag2-try-1"), "an old connector is kept, said to need setting up again, and not tried");
    assert!(drawn("ag2-limits") && drawn("ag2-once-3") && drawn("ag2-sandbox"), "this machine's limits: runs at once, the reviewer, the sandbox");
    assert!(drawn("ag2-notify") && drawn("ag2-notify-save") && !drawn("ag2-tell-c1"), "Tell me while I am away: a webhook, no connector");
    // Remove asks first
    click(cx, h, "ag2-rm-0"); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).agents.confirm_delete.clone()).as_deref(), Some("conn:c1"), "a second tap removes it");
    // a run that reached its budget waits under Needs you with Go on and Stop
    let r: crate::core::remote::serverruns::RunRec = serde_json::from_value(json!({"id": "r2-b", "root": "/srv/shop", "title": "Big refactor", "text": "x", "stage": "work", "status": "needs", "note": "Reached $5.00 for this run: go on, or stop"})).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.runs.insert(mid.clone(), vec![r]); w.agents.page = crate::ui::agents::Page::Overview; cx.notify(); }));
    frame(cx, h); frame(cx, h);
    assert!(drawn("ag2-budget-r2-b") && drawn("ag2-goon-r2-b"), "the budget question");
}
/// (0.13.0) One AUTOMATIONS list, grouped by where it runs only when there is more than one place: one machine, no
/// header of its name; two, each machine's name above its automations (and its Connectors say where).
#[gpui_kit::test]
fn the_automations_list_groups_by_machine_only_when_there_are_two(cx: &mut TestAppContext) {
    let (st, _root) = agents_state("auto2group");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let auto = |id: &str, name: &str| -> crate::core::remote::serverauto2::Auto2 { serde_json::from_value(json!({"id": id, "name": name, "on": true, "root": "/srv/shop", "what": "x", "when": {"kind": "hand"}})).unwrap() };
    let (m1, m2) = ("a".repeat(64), "b".repeat(64));
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.machines.insert(m1.clone(), crate::ui::agents2::Machine2 { automations: vec![auto("x1", "Nightly")], ..Default::default() }); w.agents.page = crate::ui::agents::Page::Autos; w.open_agents(cx); }));
    frame(cx, h); frame(cx, h);
    assert!(drawn("ag2-a-0") && !drawn("ag2-a-1"));
    assert!(!drawn(&format!("ag2-group-{m1}")), "no machine header with one place");
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.machines.insert(m2.clone(), crate::ui::agents2::Machine2 { automations: vec![auto("y1", "Deploy check")], ..Default::default() }); cx.notify(); }));
    frame(cx, h); frame(cx, h);
    assert!(drawn("ag2-a-0") && drawn("ag2-a-1"), "both machines' automations in the one list");
    assert!(drawn(&format!("ag2-group-{m1}")) && drawn(&format!("ag2-group-{m2}")), "each under its machine's name");
    click(cx, h, "ag-conns"); frame(cx, h);
    assert!(drawn("ag-place"), "Connectors: which machine, in a dropdown");
}

// ---- Review of Agents v2 (plans/review-agents-v2.md): each fails today for the reason in its doc.
fn rv2_any(part: &str) -> bool { crate::ui::kit::PROBES.with(|p| p.borrow().keys().any(|k| k.contains(part))) }
fn rv2_run(id: &str, status: &str, note: &str) -> crate::core::remote::serverruns::RunRec {
    serde_json::from_value(json!({"id": id, "root": "/srv/shop", "title": "Fix login on Safari", "text": "x", "sid": format!("srv-{id}"), "stage": if status == "review" { "result" } else { "work" }, "status": status, "note": note, "item": "i-srv-1", "by": "dev"})).unwrap()
}
/// Defect: a machine's run that waits for a permission (status "needs", not a budget) is in no group: Needs you
/// shows only budget questions of runs, Working only "working" runs, and its session is not one of this window's
/// (a project of the server that is not open here). It waits unseen until its time limit, which "needs" never reaches.
/// Scenario: such a run. Assertion: a row for it is drawn.
#[gpui_kit::test]
fn review_v2_a_run_waiting_for_a_permission_is_shown(cx: &mut TestAppContext) {
    let (st, _root) = agents_state("rv2u1");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.runs.insert("e".repeat(64), vec![rv2_run("r2-perm", "needs", "Waiting for your answer")]); w.agents.page = crate::ui::agents::Page::Overview; w.open_agents(cx); }));
    frame(cx, h); frame(cx, h);
    assert!(drawn("ag-overview") && drawn("ag-task-go"), "the Runs list is drawn");
    assert!(rv2_any("r2-perm"), "the run that needs an answer is not in the list");
}
/// Defect: a machine's finished run (To review) has no row of its own and no Done / Discard: the window never calls
/// agents_act done or discard, so the run stays "review" on the machine for ever and its worktree is never removed,
/// unless the device has that project open and approves its Inbox item (which leaves the run as it is).
/// Scenario: a run in To review of a project not open here. Assertion: a row for it is drawn.
#[gpui_kit::test]
fn review_v2_a_finished_run_has_a_row_with_its_actions(cx: &mut TestAppContext) {
    let (st, _root) = agents_state("rv2u2");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.runs.insert("e".repeat(64), vec![rv2_run("r2-rev", "review", "Ready (reviewed)")]); w.agents.page = crate::ui::agents::Page::Overview; w.open_agents(cx); }));
    frame(cx, h); frame(cx, h);
    // (0.16.0) in its project's Completed, though that project is not open here; not merged, with Discard
    let key = format!("{}/srv/shop", "e".repeat(64));
    assert!(drawn(&format!("ag-done-{key}")), "its project's card is drawn");
    click(cx, h, &format!("ag-done-{key}")); frame(cx, h);
    assert!(drawn("ag-ih-r2-rev") && drawn("ag-unmerged-r2-rev") && drawn("ag-more-r2-rev"), "the finished run, not merged, with its menu");
    // the only way to that work: Clear keeps it
    click(cx, h, &format!("ag-clear-{key}")); frame(cx, h);
    click(cx, h, &format!("ag-clear-ask-{key}-yes")); clear_probes(); frame(cx, h);
    assert!(drawn("ag-ih-r2-rev"), "kept: it is the only way to its work");
}
/// Defect: Pause everything (the machine's kill switch, auto2_pause) has no button: the window only offers "Pause
/// all" for this Mac's old automations, and only when there are some. Plan: Pause everything is always in reach.
/// Scenario: a machine with an automation that is On, no old automations. Assertion: something to pause is drawn.
#[gpui_kit::test]
fn review_v2_pause_everything_is_in_reach(cx: &mut TestAppContext) {
    let (st, _root) = agents_state("rv2u3");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let a: crate::core::remote::serverauto2::Auto2 = serde_json::from_value(json!({"id": "a1", "name": "Tracker to Claude", "on": true, "root": "/srv/shop", "what": "Fix this card", "when": {"kind": "connector", "connector": "c1", "every_min": 5}})).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.machines.insert("e".repeat(64), crate::ui::agents2::Machine2 { automations: vec![a], connectors: vec![], outbox: vec![], paused: false, hook_port: 47491, member: false, ..Default::default() }); w.agents.page = crate::ui::agents::Page::Autos; w.open_agents(cx); }));
    frame(cx, h); frame(cx, h);
    assert!(drawn("ag2-a-0"), "the machine's automation is listed");
    assert!(rv2_any("pause"), "no way to stop every automation of the machine by a tap");
}
/// (0.10.0) "Pause all" is one switch: it also pauses the automations of the machines this person owns (This Mac's
/// engine, servers), which went on starting runs while the window said everything was paused; the message says where
/// it paused and which machines it could not reach. Resume all resumes them.
#[gpui_kit::test]
fn pause_all_also_pauses_the_machines_automations(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("pause-all", "/usr/bin/false");
    let (st, _root) = agents_state("pause-all");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    for _ in 0..50 { if crate::core::remote::link(&home.id).ok().is_some_and(|l| l.has("agents2")) { break } std::thread::sleep(std::time::Duration::from_millis(50)); }
    let gone = "f".repeat(64);
    cx.update(|cx| ws.update(cx, |w, cx| {
        for id in [home.id.clone(), gone.clone()] { w.agents.machines.insert(id, crate::ui::agents2::Machine2 { automations: vec![], connectors: vec![], outbox: vec![], paused: false, hook_port: 47491, member: false, ..Default::default() }); }
        w.auto_pause_all(true, cx);
    }));
    let inner = home.host.inner_arc();
    wait_for(cx, h, "the machine paused", |_| crate::core::remote::serverauto2::paused(&inner));
    wait_for(cx, h, "the message", |cx| cx.read(|cx| ws.read(cx).toast.as_ref().is_some_and(|t| t.contains("not reached"))));
    let msg = cx.read(|cx| ws.read(cx).toast.clone().unwrap().to_string());
    assert!(msg.starts_with("Paused: ") && msg.contains("not reached"), "says where it paused and what it could not reach: {msg}");
    cx.update(|cx| ws.update(cx, |w, cx| w.auto_pause_all(false, cx)));
    wait_for(cx, h, "the machine resumed", |_| !crate::core::remote::serverauto2::paused(&inner));
    crate::core::remote::drop_link(&home.id); crate::core::remote::drop_link(&gone); let _ = crate::core::remote::take_ui();
}
/// (0.10.0) The Agents button's number counts what waits on the machines and This Mac's engine too (a run to review, an
/// outbox card to start): it showed none while an engine automation waited for "Start" for hours.
#[gpui_kit::test]
fn the_agents_badge_counts_what_waits_on_the_machines(cx: &mut TestAppContext) {
    let (st, _root) = agents_state("badge2");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let o: crate::core::remote::serverauto2::Out = serde_json::from_value(json!({"id": "o1", "automation": "a1", "verb": "reply", "input": {"title": "Card 7"}, "state": "waiting", "note": "From someone: start this?", "created": 1})).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| {
        w.remote.runs.insert("e".repeat(64), vec![rv2_run("r-rev", "review", "Ready (reviewed)")]);
        w.agents.machines.insert("e".repeat(64), crate::ui::agents2::Machine2 { automations: vec![], connectors: vec![], outbox: vec![o], paused: false, hook_port: 47491, member: false, ..Default::default() });
        w.center = crate::ui::shell::Center::Editor; cx.notify();
    }));
    frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).needs_count()), 1, "the card needs you; a finished run does not");
    cx.update(|cx| ws.update(cx, |w, _| { let r = w.remote.runs.values_mut().next().unwrap(); r[0].status = "failed".into(); r[0].alert = true; }));
    assert_eq!(cx.read(|cx| ws.read(cx).needs_count()), 2, "a failed one does, until it is looked at");
    assert!(drawn("rail-agents"));
}
/// Defect: a connector's program is drawn in full on its row (no "…"), so a long path pushes "Try it" out of the
/// card (REGRESSIONS 1 and 2: long names fit; narrow windows).
/// Scenario: a 1000 px window, a connector with a long program and arguments. Assertion: Try it is inside its card.
#[gpui_kit::test]
fn review_v2_a_long_connector_program_keeps_try_it_in_its_card(cx: &mut TestAppContext) {
    let (st, _root) = agents_state("rv2u4");
    let (h, ws) = open_sized(cx, st, 1000., 800.);
    frame(cx, h);
    let mid = "e".repeat(64);
    let c: crate::core::remote::serverauto2::Connector = serde_json::from_value(json!({"id": "c1", "name": "Our tracker", "mcp": {"command": "/home/someone/.local/share/tern/connectors/our-company-issue-tracker-mcp-server-for-the-sprint-board.sh", "args": ["--workspace=engineering-platform-and-infrastructure", "--board=sprint-planning-2027-q1"]}, "secrets": ["TOKEN"]})).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.machines.insert(mid.clone(), crate::ui::agents2::Machine2 { automations: vec![], connectors: vec![c], outbox: vec![], paused: false, hook_port: 47491, member: false, ..Default::default() }); w.agents.page = crate::ui::agents::Page::Conns(mid.clone()); w.open_agents(cx); }));
    frame(cx, h); frame(cx, h);
    let (card, tr) = (probe_at("ag2-c-0").expect("the connector's card"), probe_at("ag2-try-0").expect("Try it"));
    assert!(tr.origin.x + tr.size.width <= card.origin.x + card.size.width + px(1.), "Try it is pushed out of its card: {tr:?} (card {card:?})");
}

// ------------------------------------------------------------------ re-check of the Agents v2 fixes
/// Defect (B5 fix): "Copy secret" on a web address automation's page copies the window's copy of the secret, which
/// auto2_list no longer sends (always empty), and nothing asks the machine for it (auto2_secret is never called):
/// the maker and the owner can no longer get the secret, so no caller can send or sign with it and every call to the
/// address is refused. The manual says the secret "is fetched when asked". (The button has no probe yet; the fix adds
/// `probe("ag2-copy-secret")` as the page's other buttons have.)
/// Scenario: a machine with a web automation (this window is its owner); its page; tap Copy secret.
/// Assertion: the clipboard gets the machine's secret.
#[gpui_kit::test]
fn recheck_v2_copy_secret_gives_the_webhooks_secret(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("rc2-secret", "/usr/bin/false");
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let au: crate::core::remote::serverauto2::Auto2 = serde_json::from_value(json!({"name": "CI", "on": true, "root": shop.to_string_lossy(), "what": "Look at it", "when": {"kind": "web"}})).unwrap();
    let a = crate::core::remote::serverauto2::save(&home.host.inner_arc(), au, "owner-device", true).unwrap();
    assert!(!a.when.secret.is_empty());
    let (st, _root) = agents_state("rc2u1");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    cx.update(|cx| ws.update(cx, |w, cx| w.agents2_tick(cx)));
    wait_for(cx, h, "the machine's automations", |cx| cx.read(|cx| ws.read(cx).agents.machines.get(&home.id).is_some_and(|m| !m.automations.is_empty())));
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.page = crate::ui::agents::Page::Auto2(home.id.clone(), a.id.clone()); w.open_agents(cx); }));
    frame(cx, h); frame(cx, h);
    assert!(drawn("ag2-onoff"), "the automation's page is drawn");
    let empty = cx.read(|cx| ws.read(cx).agents.machines.get(&home.id).and_then(|m| m.automations.iter().find(|x| x.id == a.id).map(|x| x.when.secret.is_empty())));
    assert_eq!(empty, Some(true), "the list carries no secret (B5): the window must ask the machine for it");
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into()));
    let tapped = crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("ag2-copy-secret"));
    if tapped { click(cx, h, "ag2-copy-secret"); }
    let mut clip = String::new();
    for _ in 0..100 { clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default(); if clip == a.when.secret { break } std::thread::sleep(std::time::Duration::from_millis(30)); frame(cx, h); }
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    assert!(tapped, "no Copy secret button to tap (probe ag2-copy-secret)");
    assert_eq!(clip, a.when.secret, "Copy secret did not give the webhook's secret");
}

/// (0.8.0) This Mac's engine: a New task of a project on this Mac goes to the engine (planned, worked on, checked and
/// reviewed there, as on a server), its session shows in that project with its folder on the engine (so it runs
/// there and goes on when Tern is closed), and Open on the run's row shows it in that project.
#[gpui_kit::test]
fn a_task_of_a_project_on_this_mac_runs_in_this_macs_engine(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // a stand-in Claude that names its session (as Claude does in its first line), then ends (a session that runs
    // on would be joined live, and the test's clock does not allow another thread waking the window)
    let d = std::env::temp_dir().join(format!("tern-fake-claude-eng-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
    let bin = d.join("claude");
    std::fs::write(&bin, "#!/bin/sh\necho \"{\\\"type\\\":\\\"system\\\",\\\"subtype\\\":\\\"init\\\",\\\"session_id\\\":\\\"0b6a1c2e-1111-4222-8333-444455556666\\\",\\\"cwd\\\":\\\"$(pwd)\\\"}\"\n").unwrap();
    { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    let home = crate::core::remote::testkit::home("eng-ui", bin.to_str().unwrap());
    let (st, root) = agents_state("eng-ui");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    crate::core::remote::localengine::set_id(Some(home.id.clone()));
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).engine_online().is_some()));
    assert_eq!(cx.read(|cx| ws.read(cx).machine_name(&crate::core::remote::join(&home.id, "/"))), "this device", "the engine is this device, not a server");
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.page = crate::ui::agents::Page::Overview; w.open_agents(cx); }));
    frame(cx, h);
    assert!(cx.read(|cx| { let w = ws.read(cx); let pid = w.saved.projects[0].id.clone(); w.task_wt_on(&pid) }), "its own worktree by default, as on a server");
    // the project's checks (kept in this window) go with the task
    cx.update(|cx| ws.update(cx, |w, _| { w.saved.projects[0].checks = vec!["true".into()]; w.saved.projects[0].checks_fix = 1; }));
    let before = cx.read(|cx| ws.read(cx).saved.projects[0].sessions.len());
    let inp = cx.read(|cx| ws.read(cx).agents.task.clone()).expect("the New task box");
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.set_value("Add a dark mode toggle to settings", window, cx))).unwrap();
    frame(cx, h);
    click(cx, h, "ag-task-go"); frame(cx, h);
    // the engine has the run, for the project's folder on this Mac
    let runs = || crate::core::remote::serverruns::all(&home.host.inner_arc());
    for _ in 0..100 { if runs().iter().any(|r| r.root == root && !r.sid.is_empty()) { break } std::thread::sleep(std::time::Duration::from_millis(50)); }
    let run = runs().into_iter().find(|r| r.root == root).expect("the run is on this Mac's engine");
    assert!(run.title.starts_with("Add a dark mode toggle"), "{}", run.title);
    assert!(!run.sid.is_empty(), "its session started there: {run:?}");
    // its session shows in the project on this Mac, running in the engine
    let er = crate::core::remote::join(&home.id, &root);
    for _ in 0..60 {
        if cx.read(|cx| ws.read(cx).saved.projects[0].sessions.iter().any(|s| s.id == run.sid)) { break }
        cx.update(|cx| ws.update(cx, |w, cx| { w.remote.synced.clear(); w.remote_sessions_sync(&er, cx); }));
        wait_for(cx, h, "read", |cx| cx.read(|cx| !ws.read(cx).remote.syncing.contains(&er)));
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let p = cx.read(|cx| ws.read(cx).saved.projects[0].clone());
    let s = p.sessions.iter().find(|s| s.id == run.sid).expect("the run's session is in the project on this Mac");
    assert_eq!(crate::ui::chat::logic::cwd_of(&p, Some(s)), er, "it runs in the engine");
    assert_eq!(p.sessions.len(), before + 1, "one session more, no plain chat started here: {:?}", p.sessions.iter().map(|s| &s.title).collect::<Vec<_>>());
    assert!(!crate::core::remote::is_remote(&p.root), "the project stays a project on this Mac");
    // Open on its row: that project, that session
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.agents2_open_run(&home.id, &root, &run.sid, window, cx))).unwrap();
    frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).project().and_then(|p| p.active_session.clone())), Some(run.sid.clone()));
    let t = crate::core::remote::serverteam::load(&home.host.inner_arc(), &root);
    assert_eq!((t.checks.clone(), t.checks_fix), (vec!["true".to_string()], 1), "the engine runs the project's checks");
    // the switch Off: the session the engine ran is this Mac's own again (a next message resumes it here)
    cx.update(|cx| ws.update(cx, |w, _| w.engine_sessions_home(&home.id)));
    let p = cx.read(|cx| ws.read(cx).saved.projects[0].clone());
    assert_eq!(crate::ui::chat::logic::cwd_of(&p, p.sessions.iter().find(|s| s.id == run.sid)), root, "back on this Mac");
    crate::core::remote::localengine::set_id(None);
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
}

/// (0.8.1) A form Claude asked for shows on the device (Needs you and the project's chat), and Save sends the value
/// straight to the machine: it is set there, the form closes, and the value is nowhere in the window's saved state.
#[gpui_kit::test]
fn a_form_for_a_variable_sends_its_value_to_the_machine_only(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("vars-ui", "/usr/bin/false");
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let _ = crate::core::remote::link(&home.id);
    wait_for(cx, h, "connected", |cx| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online())));
    for _ in 0..50 { if crate::core::remote::link(&home.id).ok().is_some_and(|l| l.has("agents2")) { break } std::thread::sleep(std::time::Duration::from_millis(50)); }
    let inner = home.host.inner_arc();
    let ask = crate::core::remote::vars_asks::ask(&inner, &json!({ "fields": [{ "name": "JIRA_TOKEN", "desc": "Jira, company account", "help": "https://id.atlassian.com/manage-profile/security/api-tokens" }], "why": "To read the sprint's cards" }), "Mac").unwrap();
    let id = ask["id"].as_str().unwrap().to_string();
    let mid = home.id.clone();
    cx.update(|cx| ws.update(cx, |w, cx| { w.vars_refresh(&mid, cx); }));
    wait_for(cx, h, "the ask came", |cx| cx.read(|cx| ws.read(cx).vars.asks.iter().any(|(_, a)| a.id == id)));
    cx.update(|cx| ws.update(cx, |w, cx| { w.agents.page = crate::ui::agents::Page::Overview; w.open_agents(cx); }));
    frame(cx, h); frame(cx, h);
    assert!(drawn(&format!("va-{id}")) && drawn(&format!("va-save-{id}")), "the form is under Needs you");
    let inp = cx.read(|cx| ws.read(cx).vars.inputs.get(&format!("{id}:JIRA_TOKEN")).cloned()).expect("its field");
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.set_value("jira-token-from-the-form", window, cx))).unwrap();
    frame(cx, h);
    click(cx, h, &format!("va-save-{id}")); frame(cx, h);
    let agents = crate::core::remote::serverauto2::agents_dir(&inner);
    for _ in 0..100 { if crate::core::remote::vars::all(&agents).iter().any(|v| v.name == "JIRA_TOKEN" && !v.value.is_empty()) { break } std::thread::sleep(std::time::Duration::from_millis(50)); }
    assert_eq!(crate::core::remote::vars::all(&agents).iter().find(|v| v.name == "JIRA_TOKEN").map(|v| v.value.clone()), Some("jira-token-from-the-form".to_string()), "set on the machine");
    assert_eq!(crate::core::remote::vars_asks::get(&inner, &id).map(|a| a.state), Some("done".to_string()), "the form is done");
    let saved = cx.read(|cx| serde_json::to_string(&crate::ui::chat::logic::slim_saved(&ws.read(cx).saved)).unwrap());
    assert!(!saved.contains("jira-token-from-the-form"), "the value is not in the window's state");
    // the field is emptied, or gone with its form (inputs of answered forms are pruned)
    assert!(cx.read(|cx| ws.read(cx).vars.inputs.get(&format!("{id}:JIRA_TOKEN")).map(|i| i.read(cx).value().to_string())).unwrap_or_default().is_empty(), "the field is emptied");
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
}

// ---------------------------------------------------------------------- 0.8.2: language features (plans/ide-audit.md §3)

pub(crate) fn lsp_proj(name: &str, files: &[(&str, &str)]) -> (serde_json::Value, String) {
    let dir = std::env::temp_dir().join(format!("tern-ui-lsp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
    let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
    for (f, t) in files { let p = format!("{root}/{f}"); std::fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap(); std::fs::write(&p, t).unwrap(); }
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(root);
    (st, root)
}
/// The stand-in language server for every language of this window (UI tests start no real one).
pub(crate) fn with_fake_lsp(cx: &mut TestAppContext, ws: &Entity<Workspace>, name: &str) -> std::path::PathBuf {
    let bin = crate::core::lsp::fake::server(name);
    // its answers come from the reader threads of a real process
    cx.executor().allow_parking();
    cx.update(|cx| ws.update(cx, |w, _| *w.lsp.test_bin.lock().unwrap() = Some(bin.clone())));
    bin
}
pub(crate) fn caret_to(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, path: &str, o: usize) {
    let path = path.to_string();
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(o..o, cx); }); }).unwrap();
    frame(cx, h);
}
pub(crate) fn caret_line(cx: &mut TestAppContext, ws: &Entity<Workspace>, path: &str) -> u32 { cx.read(|cx| ws.read(cx).editors.docs[path].state.read(cx).cursor_position().line) }

/// Audit 3.F: Rename (⇧F6) sent the editor's text to the language server, then applied the offsets it answered to
/// the text on DISK and wrote it: with unsaved edits above, the wrong characters were replaced (and the edits lost).
/// Its box was filled from the disk too, slicing the line at the server's character count as a byte index: a line
/// with several non-ASCII characters before the name made Tern crash on ⇧F6. Now: the name comes from the editor,
/// open files are changed in their editor (unsaved edits kept, nothing written behind it), the others on disk.
#[gpui_kit::test]
fn rename_changes_the_editor_text_and_never_crashes_on_accents(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let a_text = "<?php\nfunction total() { return 1; }\n$msg = \"üüüüüüüü\"; total();\n";
    let (mut st, root) = lsp_proj("rename", &[("a.php", a_text), ("lib/b.php", "<?php\necho total();\n")]);
    let (a, b) = (format!("{root}/a.php"), format!("{root}/lib/b.php"));
    st["settings"]["autoSave"] = json!(false);
    let (h, ws) = open(cx, st);
    let bin = with_fake_lsp(cx, &ws, "rename");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a, window, cx))).unwrap();
    frame(cx, h); frame(cx, h);
    // (the server starts in the background: the window gives it the open files when it runs)
    wait_for(cx, h, "the open file in the server", |_| crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/didOpen"));
    // unsaved edits above the name: every position on disk is off now
    caret_to(cx, h, &ws, &a, 0); input(cx, h, "// a note\n");
    let t = ed(cx, &ws, &a); assert!(t.starts_with("// a note\n<?php"), "{t:?}");
    caret_to(cx, h, &ws, &a, t.rfind("total").unwrap() + 2);
    press(cx, h, "shift-f6");
    let name = cx.read(|cx| ws.read(cx).overlay.as_ref().filter(|o| o.kind == "rename").and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()));
    assert_eq!(name.as_deref(), Some("total"), "the Rename box has the name under the cursor");
    cx.update_window(h, |_, window, cx| { let i = ws.read(cx).overlay.as_ref().and_then(|o| o.input.clone()).unwrap(); i.update(cx, |s, cx| s.set_value("sum", window, cx)); }).unwrap();
    click(cx, h, "ov-ok");
    wait_for(cx, h, "the rename", |_| std::fs::read_to_string(&b).unwrap() == "<?php\necho sum();\n");
    wait_for(cx, h, "the rename in the editor", |cx| ed(cx, &ws, &a).contains("function sum()"));
    let (shown, disk, dirty) = (ed(cx, &ws, &a), std::fs::read_to_string(&a).unwrap(), cx.read(|cx| ws.read(cx).editors.is_dirty(&a, cx)));
    let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    assert_eq!(shown, "// a note\n<?php\nfunction sum() { return 1; }\n$msg = \"üüüüüüüü\"; sum();\n", "renamed in the editor, the unsaved note kept");
    assert_eq!(disk, a_text, "the open file is not written behind its editor");
    assert!(dirty, "the editor's change is unsaved, like any edit");
}

/// A rename that waits until the project is read says so all the while; Esc, Cancel or another rename drops it; and what it changes is
/// in its own project, also when another one is in front by then.
#[gpui_kit::test]
fn a_rename_that_waits_shows_it_and_can_be_dropped(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mut st, root) = lsp_proj("rename-waits", &[("a.php", "<?php\nfunction total() {}\n"), ("b.php", "<?php\necho total();\n")]); let (a, b) = (format!("{root}/a.php"), format!("{root}/b.php")); let (o, other) = lsp_proj("rename-other", &[("x.txt", "x\n")]); let mut o = o["projects"][0].clone(); o["id"] = json!("other"); o["sessions"] = json!([]); st["projects"].as_array_mut().unwrap().push(o);
    let (h, ws) = open(cx, st); let bin = with_fake_lsp(cx, &ws, "rename-waits"); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a, window, cx))).unwrap(); frame(cx, h); frame(cx, h);
    wait_for(cx, h, "the open file in the server", |_| crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/didOpen"));
    let srv = cx.read(|cx| ws.read(cx).lsp.running(&root).into_iter().next().unwrap().1); let say = |k: &str, p: u32| srv.notify("test/send", json!({"method": "$/progress", "params": {"token": "t", "value": {"kind": k, "title": "Indexing", "percentage": p}}})); let words = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).toast.as_ref().map(|t| t.to_string())).unwrap_or_default();
    let read = |cx: &mut TestAppContext, p: u32| { say(if p < 100 { "begin" } else { "end" }, p); wait_for(cx, h, "heard", |_| srv.reading().words() == (p < 100).then(|| format!("Reading project… {p} %"))); };
    let go = |cx: &mut TestAppContext, name: &str| { caret_to(cx, h, &ws, &a, 18); press(cx, h, "shift-f6"); let n = name.to_string(); cx.update_window(h, |_, window, cx| { let i = ws.read(cx).overlay.as_ref().and_then(|o| o.input.clone()).unwrap(); i.update(cx, |s, cx| s.set_value(n, window, cx)); }).unwrap(); click(cx, h, "ov-ok"); };
    let kept = |cx: &mut TestAppContext| { for _ in 0..10 { std::thread::sleep(std::time::Duration::from_millis(20)); cx.executor().advance_clock(std::time::Duration::from_secs(1)); cx.run_until_parked(); frame(cx, h); } ed(cx, &ws, &a).contains("total") && std::fs::read_to_string(&b).unwrap().contains("total") };
    for by in ["escape", "cancel"] {
        read(cx, 12); go(cx, "sum"); assert_eq!(words(cx), "Rename waits: Reading project… 12 %"); cx.executor().advance_clock(std::time::Duration::from_secs(20)); cx.run_until_parked(); assert_eq!(words(cx), "Rename waits: Reading project… 12 %", "it stays");
        if by == "escape" { press(cx, h, "escape"); } else { clear_probes(); frame(cx, h); click(cx, h, "toast-undo"); } assert_eq!(words(cx), "", "{by}"); read(cx, 100); assert!(kept(cx), "{by}"); assert_eq!(words(cx), "", "{by}");
    }
    // another one instead, and the other project comes to the front before the first is read
    read(cx, 12); go(cx, "first"); go(cx, "second"); cx.update(|cx| ws.update(cx, |w, cx| { w.saved.active_id = Some("other".into()); assert_eq!(w.root(), other); cx.notify(); })); read(cx, 100);
    wait_for(cx, h, "renamed", |_| std::fs::read_to_string(&b).unwrap() == "<?php\necho second();\n"); wait_for(cx, h, "its words", |cx| words(cx).starts_with("Renamed (")); let of = cx.read(|cx| match &ws.read(cx).toast_undo { Some(crate::ui::shell::Undo::Edit { root, .. }) => root.clone(), x => format!("{x:?}") }); assert_eq!(of, root);
    assert!(ed(cx, &ws, &a).contains("function second()")); drop(srv); for r in [root.as_str(), other.as_str()] { let _ = std::fs::remove_dir_all(r); } let _ = std::fs::remove_dir_all(bin.parent().unwrap());
}
/// (0.18.2) A project that comes to the front starts the helpers of its languages, in the folders their manifests are in: before a
/// file is opened, and once.
#[gpui_kit::test]
fn a_project_in_front_starts_its_languages_helpers(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = lsp_proj("atopen", &[("api/composer.json", "{}"), ("api/a.php", "<?php\n")]); let (h, ws) = open(cx, st); let bin = with_fake_lsp(cx, &ws, "atopen");
    cx.update(|cx| ws.update(cx, |w, _| { w.lang.opened.clear(); w.engines_tick(); w.engines_tick(); }));
    wait_for(cx, h, "PHP's helper", |cx| cx.read(|cx| ws.read(cx).lsp_status.get(&format!("{root}::api::php")).is_some_and(|s| s.1 == crate::core::lsp::Status::Running)));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&format!("{root}/api/a.php"), window, cx))).unwrap(); frame(cx, h);
    wait_for(cx, h, "the file in it", |_| crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/didOpen")); assert_eq!(crate::core::lsp::fake::log(&bin).iter().filter(|m| m["m"] == "initialize").count(), 1);
    cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
}

/// (0.18.2) A file renamed in the tree: the language helper changes the names in the project's other files, open or not, in one
/// step with the rename, and one Undo puts the name and every text back. Its own renames of files are done too.
#[gpui_kit::test]
fn a_renamed_file_and_its_imports_are_one_step_and_one_undo(cx: &mut TestAppContext) { renamed_with_imports(cx, "imports", false) }
/// (the same, its tab not shown between the rename and the undo)
#[gpui_kit::test]
fn a_renamed_file_that_was_not_shown_again_is_undone_too(cx: &mut TestAppContext) { renamed_with_imports(cx, "imports2", true) }
/// (the same with a helper that says a move's changes only when asked its own way, as TypeScript's)
#[gpui_kit::test]
fn a_renamed_files_imports_follow_with_typescripts_way_too(cx: &mut TestAppContext) { renamed_with_imports(cx, "ts-moves", false) }
fn renamed_with_imports(cx: &mut TestAppContext, name: &str, undo_unseen: bool) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = lsp_proj(name, &[("User.php", "<?php\nclass User {}\n"), ("a.php", "<?php\nuse User;\n"), ("b.php", "<?php\nnew User;\n")]); let f = |n: &str| format!("{root}/{n}"); let disk = |n: &str| std::fs::read_to_string(f(n)).unwrap_or_default();
    let (h, ws) = open(cx, st); let bin = with_fake_lsp(cx, &ws, name); if name == "ts-moves" { std::fs::write(bin.with_file_name("ts-moves"), "").unwrap(); }
    for n in ["User.php", "a.php"] { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f(n), window, cx))).unwrap(); frame(cx, h); }
    wait_for(cx, h, "the open files in the helper", |_| crate::core::lsp::fake::log(&bin).iter().filter(|m| m["m"] == "textDocument/didOpen").count() >= 2);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.files_start_rename(&f("User.php"), window, cx); })).unwrap(); edit_value(cx, h, &ws, "Person.php");
    wait_for(cx, h, "the rename", |_| std::path::Path::new(&f("Person.php")).exists() && disk("b.php").contains("new Person;"));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { if undo_unseen { return } w.open_file(&f("Person.php"), window, cx) })).unwrap(); frame(cx, h);
    assert_eq!(ed(cx, &ws, &f("a.php")), "<?php\nuse Person;\n"); if !undo_unseen { assert_eq!(ed(cx, &ws, &f("Person.php")), "<?php\nclass Person {}\n"); } assert!(!std::path::Path::new(&f("User.php")).exists());
    wait_for(cx, h, "that the helper hears it", |_| crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "workspace/didRenameFiles"));
    click(cx, h, "toast-undo"); wait_for(cx, h, "the undo", |_| std::path::Path::new(&f("User.php")).exists() && disk("b.php") == "<?php\nnew User;\n"); frame(cx, h);
    wait_for(cx, h, "the editors back", |cx| ed(cx, &ws, &f("a.php")) == "<?php\nuse User;\n"); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f("User.php"), window, cx))).unwrap(); frame(cx, h); assert_eq!(ed(cx, &ws, &f("User.php")), "<?php\nclass User {}\n"); assert!(!std::path::Path::new(&f("Person.php")).exists());
    // a rename no helper has changes for goes as ever
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.files_start_rename(&f("b.php"), window, cx); })).unwrap(); edit_value(cx, h, &ws, "zz.php"); wait_for(cx, h, "the plain rename", |_| disk("zz.php") == "<?php\nnew User;\n" && !std::path::Path::new(&f("b.php")).exists());
    let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
}

/// Audit 3.A, 3.B, 3.C: diagnostics of a file in a `[id]` / accented folder show (the server's URI is decoded); a
/// closed tab is closed in the server (didClose); after the idle stop (or a crash) the open tabs work again: the next
/// go to definition starts the server again and every open tab is opened in it (they kept the dead one before).
#[gpui_kit::test]
fn open_tabs_work_again_after_the_server_stopped(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let at = "<?php\n\nfunction greet() {}\n\ngreet();\n";
    let (mut st, root) = lsp_proj("stopped", &[("Dév [id]/a.php", at), ("Dév [id]/b.php", "<?php\necho 1;\n")]);
    let (a, b) = (format!("{root}/Dév [id]/a.php"), format!("{root}/Dév [id]/b.php"));
    st["projects"][0]["tabs"] = json!([{"path": b}, {"path": a}]); st["projects"][0]["active"] = json!(a);
    let (h, ws) = open(cx, st);
    let bin = with_fake_lsp(cx, &ws, "stopped");
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&b, window, cx); w.open_file(&a, window, cx); })).unwrap();
    frame(cx, h);
    wait_for(cx, h, "the server's errors under the file", |cx| cx.read(|cx| ws.read(cx).editors.docs[&a].state.read(cx).diagnostics().is_some_and(|d| !d.is_empty())));
    // a tab closes: closed in the server
    let uri_b = crate::core::lsp::uri_of(&b);
    cx.update(|cx| ws.update(cx, |w, cx| w.close_tab(&b, cx)));
    crate::core::lsp::fake::wait(&bin, "didClose", |l| l.iter().any(|m| m["m"] == "textDocument/didClose" && m["uri"] == uri_b.as_str()));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&b, window, cx); w.open_file(&a, window, cx); })).unwrap();
    frame(cx, h);
    // 10 minutes in another project: its servers stop
    cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(Some(&root))));
    for _ in 0..50 { if crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "exit") { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
    // back: go to definition in the open tab (what ⌘-click does)
    caret_to(cx, h, &ws, &a, at.rfind("greet").unwrap() + 1);
    cx.update_window(h, |_, window, cx| window.dispatch_action(Box::new(gpui_component::input::GoToDefinition), cx)).unwrap();
    wait_for(cx, h, "the definition", |cx| caret_line(cx, &ws, &a) == 2);
    let l = crate::core::lsp::fake::wait(&bin, "both open tabs again", |l| { let i = l.iter().rposition(|m| m["m"] == "initialize").unwrap_or(0); l.iter().filter(|m| m["m"] == "initialize").count() == 2 && [&a, &b].iter().all(|p| l[i..].iter().any(|m| m["m"] == "textDocument/didOpen" && m["uri"] == crate::core::lsp::uri_of(p).as_str())) });
    let _ = l; let _ = std::fs::remove_dir_all(&root); cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
}

/// Audit 3.E: Back / Forward kept one place per FILE: a jump lower in the same file (Go to Line, a definition, a
/// search hit, a usage) could not be undone with ⌘⌥←.
#[gpui_kit::test]
fn back_and_forward_follow_jumps_inside_one_file(cx: &mut TestAppContext) {
    let text: String = (1..=60).map(|i| format!("line {i}\n")).collect();
    let (h, ws, path) = open_editor_with(cx, &text);
    press(cx, h, "cmd-l"); frame(cx, h);
    cx.update_window(h, |_, window, cx| { let i = ws.read(cx).overlay.as_ref().and_then(|o| o.input.clone()).expect("Go to Line"); i.update(cx, |s, cx| s.set_value("40", window, cx)); }).unwrap();
    click(cx, h, "ov-ok");
    assert_eq!(caret_line(cx, &ws, &path), 39);
    press(cx, h, "cmd-alt-left");
    assert_eq!(caret_line(cx, &ws, &path), 0, "Back: where Go to Line started");
    press(cx, h, "cmd-alt-right");
    assert_eq!(caret_line(cx, &ws, &path), 39, "Forward: line 40 again");
}

/// Audit 3.G / 3.H / 3.I: ⌘B without a language server read the whole project on the window's thread, and with
/// several matches opened the Symbols tab, which leaves classes out ("No results" for a class defined twice). Now
/// every definition is listed (found off the window's thread); one opens, and Back comes back from it.
#[gpui_kit::test]
fn cmd_b_without_a_server_lists_every_definition(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let main = "<?php\nfunction helper() {}\n\n\n\n\n\n\n\n\n$u = new User();\nhelper();\n";
    let (mut st, root) = lsp_proj("defs", &[("main.php", main), ("app/User.php", "<?php\nnamespace App;\nclass User {}\n"), ("legacy/User.php", "<?php\nclass User {}\n")]);
    let m = format!("{root}/main.php");
    st["projects"][0]["tabs"] = json!([{"path": m}]); st["projects"][0]["active"] = json!(m);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    // a function of this file: opened at it; Back comes back
    caret_to(cx, h, &ws, &m, main.rfind("helper").unwrap() + 1);
    press(cx, h, "cmd-b");
    wait_for(cx, h, "the function", |cx| caret_line(cx, &ws, &m) == 1);
    press(cx, h, "cmd-alt-left");
    assert_eq!(caret_line(cx, &ws, &m), 11, "Back after a jump inside the file");
    // a class defined twice: both, to choose from
    caret_to(cx, h, &ws, &m, main.find("User").unwrap() + 1);
    press(cx, h, "cmd-b");
    wait_for(cx, h, "the list", |cx| cx.read(|cx| ws.read(cx).overlay.as_ref().is_some_and(|o| o.hits.len() == 2)));
    let hits = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.hits.clone()).unwrap());
    let _ = std::fs::remove_dir_all(&root);
    assert!(hits.iter().any(|x| x["path"].as_str().unwrap().ends_with("app/User.php") && x["line"] == 3 && x["text"] == "class User {}"), "{hits:?}");
    assert!(hits.iter().any(|x| x["path"].as_str().unwrap().ends_with("legacy/User.php")), "{hits:?}");
}

/// Audit 3 Remote: a jump into a file of another machine that was not open yet (definition, search hit, symbol,
/// usage, Back) opened it at line 1: the place was asked for before the file had come.
#[gpui_kit::test]
fn a_jump_into_a_remote_file_lands_on_its_line(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("lsp-jump", "/usr/bin/false");
    let text: String = (1..=50).map(|i| format!("x{i} = {i}\n")).collect();
    std::fs::write(home.dir.join("big.py"), &text).unwrap();
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    let root = crate::core::remote::join(&home.id, &home.dir.to_string_lossy());
    st["projects"][0]["root"] = json!(root);
    let (h, ws) = open(cx, st); frame(cx, h);
    let f = format!("{root}/big.py");
    // what a search hit, a symbol and a usage do: open the file, then go to the line
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&f, window, cx); w.goto_line(&f, 30, window, cx); })).unwrap();
    wait_for(cx, h, "the file of the other machine", |cx| cx.read(|cx| ws.read(cx).editors.docs.contains_key(&f)));
    frame(cx, h);
    let line = caret_line(cx, &ws, &f);
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
    assert_eq!(line, 29, "opened at line 30");
}

/// Audit 7 / 3.K: every frame compared (and copied) the whole text of every open tab to know if it is unsaved, and
/// Settings looked for every language server (rustup for Rust) at every redraw.
#[gpui_kit::test]
fn redraws_do_not_copy_tabs_or_look_for_servers(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let big: String = (0..120_000).map(|i| format!("line number {i}\n")).collect();
    let (h, ws, path) = open_editor_with(cx, &big);
    let t0 = std::time::Instant::now();
    for _ in 0..300 { assert!(!cx.read(|cx| ws.read(cx).editors.is_dirty(&path, cx))); }
    let took = t0.elapsed();
    input(cx, h, "x");
    assert!(cx.read(|cx| ws.read(cx).editors.is_dirty(&path, cx)), "an edit counts");
    press(cx, h, "cmd-z");
    assert!(!cx.read(|cx| ws.read(cx).editors.is_dirty(&path, cx)), "undone: saved again");
    assert!(took < std::time::Duration::from_millis(60), "300 looks at a 2 MB tab took {took:?}");
    // Settings, General: drawn again and again, no server looked for; Languages & Tools: once each
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    let n0 = crate::core::lsp_recipes::LOOKED.with(|c| c.get());
    for _ in 0..10 { frame(cx, h); }
    assert_eq!(crate::core::lsp_recipes::LOOKED.with(|c| c.get()), n0, "General looks for no language server");
    click(cx, h, "set-tab-lsp");
    for _ in 0..10 { frame(cx, h); }
    let n1 = crate::core::lsp_recipes::LOOKED.with(|c| c.get()); let groups = crate::core::lsp_recipes::RECIPES.iter().map(|r| r.group).collect::<std::collections::HashSet<_>>().len() as i64;
    assert!(n1 > n0 && n1 - n0 <= groups, "the page's list: once per language, {} of {groups}", n1 - n0);
    for _ in 0..10 { frame(cx, h); }
    assert_eq!(crate::core::lsp_recipes::LOOKED.with(|c| c.get()), n1, "drawn again: nothing is looked for");
}

// ---------------------------------------------------------------------- 0.8.2: Search Everywhere, Find / Replace in Files
/// A project of its own (files written), its tabs open, auto-save off.
fn sx_project(name: &str, files: &[(&str, &str)], tabs: &[&str]) -> (String, serde_json::Value) {
    let d = std::env::temp_dir().join(format!("tern-uitest-sx-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for (p, t) in files { let f = d.join(p); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, t).unwrap(); }
    let root = std::fs::canonicalize(&d).unwrap().to_string_lossy().to_string();
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!(root);
    st["projects"][0]["tabs"] = json!(tabs.iter().map(|t| json!({"path": format!("{root}/{t}")})).collect::<Vec<_>>());
    if let Some(t) = tabs.last() { st["projects"][0]["active"] = json!(format!("{root}/{t}")); }
    st["settings"]["autoSave"] = json!(false);
    (root, st)
}
/// Time passes (the popup asks again, pages come) until `f` holds.
fn sx_wait(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, what: &str, f: impl Fn(&Workspace, &gpui_kit::App) -> bool) {
    // (by the clock too: a busy machine searches slower than 300 test frames)
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    for i in 0.. { if i >= 300 && std::time::Instant::now() > until { break } cx.executor().advance_clock(std::time::Duration::from_millis(60)); cx.run_until_parked(); frame(cx, h); if cx.read(|cx| f(ws.read(cx), cx)) { return } std::thread::sleep(std::time::Duration::from_millis(10)); }
    let rows = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.sr.rows.iter().map(|r| r.title.clone()).collect::<Vec<_>>()));
    panic!("waited for {what}; rows: {rows:?}");
}
fn sx_rows(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<(String, String)> { cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.sr.rows.iter().map(|r| (r.kind.to_string(), r.title.clone())).collect()).unwrap_or_default()) }
fn sx_mods(cx: &mut TestAppContext, h: AnyWindowHandle, shift: bool) {
    cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::ModifiersChanged(gpui_kit::ModifiersChangedEvent { modifiers: gpui_kit::Modifiers { shift, ..Default::default() }, capslock: Default::default() }), cx); }).unwrap();
    cx.run_until_parked();
}
fn sx_mods_cmd(cx: &mut TestAppContext, h: AnyWindowHandle, shift: bool) {
    cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::ModifiersChanged(gpui_kit::ModifiersChangedEvent { modifiers: gpui_kit::Modifiers { shift, platform: true, ..Default::default() }, capslock: Default::default() }), cx); }).unwrap();
    cx.run_until_parked();
}

/// Audit 2026-12 bug 8: ⇧⇧ opened Search Everywhere while typing two capitals with separate Shift presses (`IO`, `PDO`)
/// in the editor or the terminal (only the time between two Shift presses was looked at).
#[gpui_kit::test]
fn sx_search_everywhere_opens_only_on_a_lone_double_shift(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_with(cx, "x\n");
    sx_mods(cx, h, true); press(cx, h, "shift-i"); sx_mods(cx, h, false);
    sx_mods(cx, h, true); press(cx, h, "shift-o"); sx_mods(cx, h, false);
    let typing = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.kind.clone()));
    sx_mods(cx, h, true); sx_mods(cx, h, false); sx_mods(cx, h, true); sx_mods(cx, h, false);
    let lone = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.kind.clone()));
    // (0.10.2) the default is ⌘ held + Shift twice: a lone Shift twice (it fired while typing) does nothing now
    sx_mods_cmd(cx, h, false); sx_mods_cmd(cx, h, true); sx_mods_cmd(cx, h, false); sx_mods_cmd(cx, h, true); sx_mods_cmd(cx, h, false); sx_mods(cx, h, false);
    let with_cmd = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.kind.clone()));
    let _ = std::fs::remove_file(&path);
    assert_eq!(typing, None, "typing two capitals opened Search Everywhere");
    assert_eq!(lone, None, "(0.10.2) a lone Shift twice no longer opens it");
    assert_eq!(with_cmd.as_deref(), Some("search"), "⌘ held + Shift twice opens it");
}

/// Audit 2026-12 bug 11: Find in Files was ⌃⇧F; ⌘⇧F in the editor opened the file's own
/// Replace bar ("search in the project does not work"). ⌘⇧R is Replace in Files.
#[gpui_kit::test]
fn sx_cmd_shift_f_opens_find_in_files_and_cmd_shift_r_replace_in_files(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_with(cx, "const needle = 1;\n");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(6..12, cx); }); }).unwrap();
    press(cx, h, "cmd-shift-f");
    let (kind, tab, q) = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.kind.clone(), o.tab.clone(), o.input.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default())).unwrap_or_default());
    press(cx, h, "escape");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| x.focus(window, cx)); }).unwrap();
    press(cx, h, "cmd-shift-r");
    let rep = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.tab.clone(), o.sr.replacing)));
    let text = ed(cx, &ws, &path);
    let _ = std::fs::remove_file(&path);
    assert_eq!((kind.as_str(), tab.as_str()), ("search", "text"), "⌘⇧F opens Find in Files");
    assert_eq!(q, "needle", "the selection is what to find");
    assert_eq!(rep, Some(("text".to_string(), true)), "⌘⇧R opens Replace in Files");
    assert_eq!(text, "const needle = 1;\n");
}

/// Audit 2026-12 bugs 1, 3 and 10: Find in Files said "No results" while working, the column was a byte offset of the
/// lowercased line, and a hit opened at column 0 with nothing selected. Now: matches grouped by file, the match selected.
#[gpui_kit::test]
fn sx_find_in_files_groups_by_file_and_opens_at_the_match(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("find", &[("a.txt", "İİİ needle here\n"), ("b/c.txt", "x\nno\n  needle twice Needle\n"), ("b/d.txt", "nothing\n")], &[]);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("FindInPath", window, cx))).unwrap();
    frame(cx, h);
    input(cx, h, "needle");
    let busy = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.sr.searching || !o.sr.done).unwrap_or(false));
    sx_wait(cx, h, &ws, "the search", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && o.sr.hits.len() == 3));
    let rows = sx_rows(cx, &ws);
    let a = cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.hits.iter().find(|h| h.path.ends_with("/a.txt")).map(|h| (h.col, h.len)));
    assert!(busy, "while it works the popup says Searching…, not No results");
    assert_eq!(rows.iter().filter(|r| r.0 == "group").count(), 2, "{rows:?}");
    assert_eq!(a, Some((5, 6)), "the column counts characters");
    let i = cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.rows.iter().position(|r| r.kind == "text" && r.path.as_deref().is_some_and(|p| p.ends_with("/a.txt")))).unwrap();
    click(cx, h, &format!("sr-{i}"));
    let file = format!("{root}/a.txt");
    let sel = cx.read(|cx| ws.read(cx).editors.docs.get(&file).map(|d| d.state.read(cx).selected_value().to_string()));
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(sel.as_deref(), Some("needle"), "the match is selected in the opened file");
}

/// Audit 2026-12 bug 9: Enter before the project was read ran whatever the list had then: `move` + Enter ran Move Line Up
/// on the open file. Now Enter waits for the answer to what was typed and opens its first row.
#[gpui_kit::test]
fn sx_enter_before_the_answer_never_runs_an_action_it_did_not_show(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("enter", &[("notes/move.txt", "x\n"), ("src/a.ts", "one\ntwo\n")], &["src/a.ts"]);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    let a = format!("{root}/src/a.ts");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&a].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(5..5, cx); }); }).unwrap();
    // all at once, before anything answered: open, type, Enter
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| {
        w.open_overlay("search", window, cx);
        let i = w.overlay.as_ref().and_then(|o| o.input.clone()).unwrap();
        i.update(cx, |s, cx| s.set_value("move", window, cx)); w.search_changed(cx);
        w.ov_key("enter", window, cx);
    })).unwrap();
    let text_now = ed(cx, &ws, &a);
    sx_wait(cx, h, &ws, "the first row to open", |w, _| w.overlay.is_none());
    let active = cx.read(|cx| ws.read(cx).project().and_then(|p| p.active.clone()));
    let text = ed(cx, &ws, &a);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(text_now, "one\ntwo\n", "Enter did not run Move Line Up from the half-made list");
    assert_eq!(text, "one\ntwo\n");
    assert_eq!(active, Some(format!("{root}/notes/move.txt")), "the first row of the answer opened");
}

/// Audit 2026-12 bug 14: Recent Files listed the open tabs only; a file whose tab was closed was gone from it.
#[gpui_kit::test]
fn sx_recent_files_keeps_files_whose_tab_closed(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("recent", &[("a.py", "a = 1\n"), ("b.py", "b = 2\n")], &[]);
    let (h, ws) = open(cx, st); frame(cx, h);
    let (a, b) = (format!("{root}/a.py"), format!("{root}/b.py"));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&a, window, cx); w.open_file(&b, window, cx); w.close_tab(&a, cx); })).unwrap();
    frame(cx, h);
    press(cx, h, "cmd-e");
    sx_wait(cx, h, &ws, "Recent Files", |w, _| w.overlay.as_ref().is_some_and(|o| o.tab == "recent" && !o.sr.pending && !o.sr.rows.is_empty()));
    let rows = sx_rows(cx, &ws);
    let kept = cx.read(|cx| ws.read(cx).project().map(|p| p.recent.clone()).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&root);
    assert!(rows.iter().any(|r| r.1 == "a.py"), "a closed file stays in Recent Files: {rows:?}");
    assert_eq!(rows.first().map(|r| r.1.as_str()), Some("b.py"), "newest first");
    assert_eq!(kept, vec![b, a], "kept with the project");
}

/// Audit 2026-12 bug 6: `UserController.php:12` (and `file:line:col`) found nothing; a space between parts of the path
/// found nothing either.
#[gpui_kit::test]
fn sx_go_to_file_takes_spaces_a_line_and_a_column(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("line", &[("app/Http/Controllers/UserController.php", "<?php\n// two\nclass UserController {}\n"), ("app/Models/User.php", "<?php\n")], &[]);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("files", window, cx))).unwrap();
    input(cx, h, "http user");
    sx_wait(cx, h, &ws, "spaces", |w, _| w.overlay.as_ref().is_some_and(|o| !o.sr.pending && !o.sr.rows.is_empty()));
    let spaced = sx_rows(cx, &ws);
    press(cx, h, "cmd-a"); press(cx, h, "backspace");
    input(cx, h, "UserController.php:3:7");
    sx_wait(cx, h, &ws, "file:line:col", |w, _| w.overlay.as_ref().is_some_and(|o| !o.sr.pending && o.sr.goto.is_some() && !o.sr.rows.is_empty()));
    press(cx, h, "enter");
    let f = format!("{root}/app/Http/Controllers/UserController.php");
    let at = cx.read(|cx| ws.read(cx).editors.docs.get(&f).map(|d| d.state.read(cx).cursor()));
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(spaced.first().map(|r| r.1.as_str()), Some("UserController.php"), "{spaced:?}");
    assert_eq!(at, Some("<?php\n// two\n".len() + 6), "the file opens at line 3, column 7");
}

/// Review 0.8.2 #2: Find in Files' pages kept coming after a switch to another tab of the popup: a search still running
/// replaced the Files tab's rows with its matches. A page is shown only in the Text tab of its own search; leaving the
/// tab stops the search.
#[gpui_kit::test]
fn sx_another_tab_while_find_in_files_runs_keeps_its_rows(cx: &mut TestAppContext) {
    let body = format!("{}needle\n", "lorem ipsum dolor sit amet\n".repeat(300));
    let names: Vec<String> = (0..3000).map(|i| format!("d{}/needle{i}.txt", i % 30)).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), body.as_str())).collect();
    let (root, st) = sx_project("switch", &files, &[]);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("FindInPath", window, cx))).unwrap();
    frame(cx, h);
    input(cx, h, "needle");
    // the search starts and its first page comes; more are on their way
    cx.executor().advance_clock(std::time::Duration::from_millis(200)); cx.run_until_parked();
    let (running, n0) = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.sr.fid.is_some() && !o.sr.done, o.sr.hits.len())).unwrap_or_default());
    assert!(running, "(the test needs the search still running here)");
    click(cx, h, "srtab-files");
    let mut kinds_seen: Vec<String> = vec![];
    for _ in 0..40 {
        cx.executor().advance_clock(std::time::Duration::from_millis(80)); cx.run_until_parked(); frame(cx, h);
        for (k, _) in sx_rows(cx, &ws) { if !kinds_seen.contains(&k) { kinds_seen.push(k); } }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let (tab, hits, searching) = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.tab.clone(), o.sr.hits.len(), o.sr.searching)).unwrap_or_default());
    let rows = sx_rows(cx, &ws);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(tab, "files");
    assert!(!kinds_seen.iter().any(|k| k == "text" || k == "group"), "matches shown in the Files tab: {kinds_seen:?}");
    assert_eq!(hits, n0, "no page of the old search was added after the switch");
    assert!(!searching, "the search stopped");
    assert!(rows.iter().all(|r| r.0 == "file") && !rows.is_empty(), "{rows:?}");
}

/// Review 0.8.2 #6: open files with unsaved edits were searched (and replaced) whatever the file mask said.
#[gpui_kit::test]
fn sx_unsaved_open_files_follow_the_file_mask(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("mask", &[("a.php", "<?php needle;\n"), ("b.js", "zzz\n")], &["b.js"]);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    let b = format!("{root}/b.js");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&b].state.clone(); s.update(cx, |x, cx| x.set_value("let needle = 1;\n", window, cx)); }).unwrap();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("FindInPath", window, cx))).unwrap();
    frame(cx, h);
    input(cx, h, "needle");
    sx_wait(cx, h, &ws, "the search", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && o.sr.hits.len() == 2));
    cx.update_window(h, |_, window, cx| { let m = ws.read(cx).overlay.as_ref().and_then(|o| o.sr.mask.clone()).expect("the mask box"); m.update(cx, |s, cx| s.focus(window, cx)); }).unwrap();
    input(cx, h, "*.php");
    sx_wait(cx, h, &ws, "the masked search", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && !o.sr.searching && !o.sr.hits.is_empty()));
    let paths: Vec<String> = cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.hits.iter().map(|h| h.path.clone()).collect());
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(paths, vec![format!("{root}/a.php")], "the unsaved .js file is left out by *.php");
}

/// Replace in Files: a preview of every change with each match and file on or off; open files change in their editor
/// (unsaved edits kept, one ⌘Z), the others on disk, with Undo.
#[gpui_kit::test]
fn sx_replace_in_files_previews_and_keeps_unsaved_edits(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("replace", &[("x.txt", "foo one foo\n"), ("y.txt", "zzz\n")], &["y.txt"]);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    let (x, y) = (format!("{root}/x.txt"), format!("{root}/y.txt"));
    // y.txt has unsaved edits: its match is in the editor, not on disk
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&y].state.clone(); s.update(cx, |x, cx| x.set_value("foo bar\n", window, cx)); }).unwrap();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("ReplaceInPath", window, cx))).unwrap();
    frame(cx, h);
    input(cx, h, "foo");
    frame(cx, h);
    cx.update_window(h, |_, window, cx| { let wi = ws.read(cx).overlay.as_ref().and_then(|o| o.sr.with.clone()).expect("the Replace with box"); wi.update(cx, |s, cx| s.focus(window, cx)); }).unwrap();
    input(cx, h, "qux");
    sx_wait(cx, h, &ws, "the preview", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && o.sr.hits.len() == 3 && o.sr.hits.iter().all(|h| h.new.as_deref() == Some("qux"))));
    // the second match of x.txt is switched off
    let i = cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.rows.iter().position(|r| r.kind == "text" && r.path.as_deref() == Some(x.as_str()) && r.col == Some(9))).unwrap();
    click(cx, h, &format!("sr-hit-{i}"));
    click(cx, h, "find-replace-all");
    sx_wait(cx, h, &ws, "the replace", |_, _| std::fs::read_to_string(&x).is_ok_and(|t| t != "foo one foo\n"));
    let (xd, yb, yd) = (std::fs::read_to_string(&x).unwrap(), ed(cx, &ws, &y), std::fs::read_to_string(&y).unwrap());
    // one ⌘Z in the editor takes the whole replace back
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&y].state.clone(); s.update(cx, |x, cx| x.focus(window, cx)); }).unwrap();
    press(cx, h, "cmd-z");
    let y_undo = ed(cx, &ws, &y);
    // the toast's Undo puts the file on disk back
    click(cx, h, "toast-undo");
    sx_wait(cx, h, &ws, "the undo", |_, _| std::fs::read_to_string(&x).is_ok_and(|t| t == "foo one foo\n"));
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(xd, "qux one foo\n", "only the matches left on were replaced");
    assert_eq!(yb, "qux bar\n", "the open file changed in its editor");
    assert_eq!(yd, "zzz\n", "its file on disk was not written over");
    assert_eq!(y_undo, "foo bar\n", "one undo in the editor");
}

// ---------------------------------------------------------------- 0.8.2: your editor's keys (ui/keys.rs, core/keymap.rs)
/// A file open in the editor, with a keymap preset (None: no preset saved, as for a user from before presets).
fn open_editor_preset(cx: &mut TestAppContext, text: &str, preset: Option<&str>, extra: serde_json::Value) -> (AnyWindowHandle, Entity<Workspace>, String) {
    let f = std::env::temp_dir().join(format!("tern-uitest-keys-{}-{:?}.ts", std::process::id(), std::thread::current().id())); std::fs::write(&f, text).unwrap();
    let path = f.to_string_lossy().to_string();
    let mut st = state(json!([]), json!({})); st["projects"][0]["tabs"] = json!([{"path": path}]); st["projects"][0]["active"] = json!(path);
    if let Some(p) = preset { st["settings"]["keymapPreset"] = json!(p); }
    if let Some(o) = extra.as_object() { for (k, v) in o { st["settings"][k] = v.clone(); } }
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(0..0, cx); }); }).unwrap();
    frame(cx, h);
    (h, ws, path)
}
fn ov_tab(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<(String, String)> { cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.kind.clone(), o.tab.clone()))) }
fn keys_of(cx: &mut TestAppContext, ws: &Entity<Workspace>, id: &str) -> Vec<String> { cx.read(|cx| ws.read(cx).keymap.iter().find(|a| a.id == id).map(|a| a.keys.clone()).unwrap_or_default()) }
/// A click with modifiers in the middle of the code editor (real mouse events).
fn cmd_click_at_editor(cx: &mut TestAppContext, h: AnyWindowHandle, m: gpui_kit::Modifiers) {
    frame(cx, h);
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().get("code-editor").copied()).expect("the editor is drawn");
    let at = point(b.origin.x + b.size.width / 2., b.origin.y + px(60.));
    cx.update_window(h, |_, window, cx| {
        window.dispatch_event(gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position: at, pressed_button: None, modifiers: m }), cx);
        window.dispatch_event(gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent { button: gpui_kit::MouseButton::Left, position: at, modifiers: m, click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent { button: gpui_kit::MouseButton::Left, position: at, modifiers: m, click_count: 1 }), cx);
    }).unwrap();
    cx.run_until_parked(); frame(cx, h);
}
fn cursors(cx: &mut TestAppContext, ws: &Entity<Workspace>, path: &str) -> usize { cx.read(|cx| ws.read(cx).editors.docs[path].state.read(cx).selections().iter().count()) }

/// The VS Code preset: ⌘P opens Go to File, ⌘⇧F Find in Files, ⌘⇧P Find Action (from the editor too), ⌘D selects
/// the next occurrence instead of duplicating the line.
#[gpui_kit::test]
fn vs_code_keys_open_go_to_file_and_find_in_files(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_preset(cx, "foo bar foo\n", Some("vscode"), json!({}));
    press(cx, h, "cmd-p");
    assert_eq!(ov_tab(cx, &ws), Some(("search".into(), "files".into())), "⌘P: Go to File");
    press(cx, h, "escape");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| x.focus(window, cx)); }).unwrap();
    press(cx, h, "cmd-shift-f");
    assert_eq!(ov_tab(cx, &ws), Some(("search".into(), "text".into())), "⌘⇧F: Find in Files");
    press(cx, h, "escape");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| x.focus(window, cx)); }).unwrap();
    press(cx, h, "cmd-shift-p");
    assert_eq!(ov_tab(cx, &ws), Some(("search".into(), "actions".into())), "⌘⇧P: Find Action");
    press(cx, h, "escape");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(0..0, cx); }); }).unwrap();
    press(cx, h, "cmd-d"); press(cx, h, "cmd-d");
    assert_eq!(cursors(cx, &ws, &path), 2, "⌘D: the next “foo” is selected too");
    assert_eq!(ed(cx, &ws, &path), "foo bar foo\n", "no line was duplicated");
    assert!(cx.read(|cx| ws.read(cx).keymap_source.starts_with("VS Code")));
}

/// Tern classic (an existing user: no preset saved) keeps exactly today's keys, and no "Where do you come from?".
#[gpui_kit::test]
fn tern_classic_keeps_todays_keys(cx: &mut TestAppContext) {
    let (h, ws, _path) = open_editor_preset(cx, "let a = 1;\n", None, json!({}));
    let want = crate::core::keymap::build(&Default::default());
    for a in &want { assert_eq!(keys_of(cx, &ws, a.id), a.keys, "{}", a.id); }
    assert_eq!(keys_of(cx, &ws, "GotoFile"), vec!["meta+shift+o"]);
    assert!(!drawn("kw-card"), "no question for an existing user");
    press(cx, h, "cmd-p");
    assert!(ov_tab(cx, &ws).is_none(), "⌘P is Parameter Info in the editor, as before");
    press(cx, h, "cmd-shift-o");
    assert_eq!(ov_tab(cx, &ws), Some(("search".into(), "files".into())));
    // Find in Files: still ⌃⇧F (its key before presets), and ⌘⇧F as everywhere
    press(cx, h, "escape");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&_path].state.clone(); s.update(cx, |x, cx| x.focus(window, cx)); }).unwrap();
    press(cx, h, "ctrl-shift-f");
    assert_eq!(ov_tab(cx, &ws), Some(("search".into(), "text".into())), "⌃⇧F still opens Find in Files in Tern classic");
}

/// F12 (and its key without an F-key) goes to the definition in the VS Code preset; ⌘-click keeps the editor's own
/// go-to-definition there, and adds a cursor when Settings → Shortcuts says so.
#[gpui_kit::test]
fn f12_and_cmd_click_follow_the_preset(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let main = "<?php\nfunction helper() {}\n\n\n\n\n\n\n\n\nhelper();\nhelper();\n";
    let (mut st, root) = lsp_proj("keys-f12", &[("main.php", main)]);
    let m = format!("{root}/main.php");
    st["projects"][0]["tabs"] = json!([{"path": m}]); st["projects"][0]["active"] = json!(m); st["settings"]["keymapPreset"] = json!("vscode");
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    caret_to(cx, h, &ws, &m, main.rfind("helper").unwrap() + 1);
    press(cx, h, "f12");
    wait_for(cx, h, "the definition (F12)", |cx| caret_line(cx, &ws, &m) == 1);
    caret_to(cx, h, &ws, &m, main.rfind("helper").unwrap() + 1);
    press(cx, h, "ctrl-alt-b");
    wait_for(cx, h, "the definition (⌃⌥B)", |cx| caret_line(cx, &ws, &m) == 1);
    // ⌘-click: no extra cursor (the editor's own ⌘-click is the definition)
    caret_to(cx, h, &ws, &m, 0);
    let cmd = gpui_kit::Modifiers { platform: true, ..Default::default() };
    cmd_click_at_editor(cx, h, cmd);
    assert_eq!(cursors(cx, &ws, &m), 1);
    // the other choice: ⌘-click adds a cursor
    cx.update(|cx| ws.update(cx, |w, cx| w.set_cmd_click_cursor(true, cx)));
    caret_to(cx, h, &ws, &m, 0);
    cmd_click_at_editor(cx, h, cmd);
    assert_eq!(cursors(cx, &ws, &m), 2, "⌘-click added a cursor");
    let _ = std::fs::remove_dir_all(&root);
}

/// A new install asks "Where do you come from?" with the editors found on this Mac (fixtures here), sets the preset,
/// imports the person's own shortcuts and says what could not be mapped; Settings → Shortcuts opens it again.
#[gpui_kit::test]
fn the_first_run_card_asks_where_you_come_from(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = std::env::temp_dir().join(format!("tern-uitest-editors-{}", std::process::id())); let _ = std::fs::remove_dir_all(&home);
    let code = home.join("Library/Application Support/Code/User"); std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("keybindings.json"), "// mine\n[\n { \"key\": \"cmd+e\", \"command\": \"workbench.action.quickOpen\" },\n { \"key\": \"cmd+u\", \"command\": \"gitlens.showCommitSearch\" },\n]\n").unwrap();
    std::fs::create_dir_all(home.join(".config/zed")).unwrap();
    unsafe { std::env::set_var("TERN_EDITORS_HOME", &home); }
    let (h, ws, _path) = open_editor_preset(cx, "x\n", Some("vscode"), json!({"keymapWelcome": true}));
    clear_probes(); frame(cx, h);
    assert!(drawn("kw-card"), "the question on a new install");
    assert!(drawn("kw-installed-vscode") && drawn("kw-installed-zed") && !drawn("kw-installed-sublime"), "the editors on this Mac");
    click(cx, h, "kw-pick-jetbrains");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.preset()), "jetbrains");
    assert_eq!(keys_of(cx, &ws, "GotoFile"), vec!["meta+shift+o"]);
    clear_probes(); frame(cx, h);
    assert!(!drawn("kw-import"), "no JetBrains shortcuts of their own here");
    click(cx, h, "kw-done");
    clear_probes(); frame(cx, h);
    assert!(!drawn("kw-card") && !cx.read(|cx| ws.read(cx).saved.settings.keymap_welcome), "asked once");
    // again from Settings → Shortcuts: VS Code, with their own keys
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_keymap_settings(window, cx))).unwrap();
    click(cx, h, "kp-where");
    click(cx, h, "kw-pick-vscode");
    click(cx, h, "kw-import");
    // (read off the window's thread)
    cx.executor().allow_parking();
    wait_for(cx, h, "the import", |cx| keys_of(cx, &ws, "GotoFile") == vec!["meta+p", "meta+e"]);
    clear_probes(); frame(cx, h);
    assert!(drawn("kw-imported") && drawn("kw-skipped"), "what could not be mapped is listed");
    click(cx, h, "kw-done");
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&_path].state.clone(); s.update(cx, |x, cx| x.focus(window, cx)); }).unwrap();
    press(cx, h, "cmd-e");
    assert_eq!(ov_tab(cx, &ws), Some(("search".into(), "files".into())), "the imported key works");
    // the files were only read
    assert!(std::fs::read_to_string(code.join("keybindings.json")).unwrap().starts_with("// mine"));
    unsafe { std::env::remove_var("TERN_EDITORS_HOME"); }
    let _ = std::fs::remove_dir_all(&home);
}

/// (0.18.2) A keymap built on the classic one: the card says that preset is the one here, and importing
/// from either of the two brings it with the person's own changes on top.
#[gpui_kit::test]
fn importing_a_keymap_built_on_classic_brings_that_set(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = std::env::temp_dir().join(format!("tern-uitest-classic-{}", std::process::id())); let _ = std::fs::remove_dir_all(&home);
    let ide = home.join("Library/Application Support/JetBrains/PhpStorm2026.2"); std::fs::create_dir_all(ide.join("options/mac")).unwrap(); std::fs::create_dir_all(ide.join("keymaps")).unwrap();
    std::fs::write(ide.join("options/mac/keymap.xml"), "<application><component name=\"KeymapManager\"><active_keymap name=\"Mine\" /></component></application>").unwrap();
    std::fs::write(ide.join("keymaps/Mine.xml"), "<keymap version=\"1\" name=\"Mine\" parent=\"Mac OS X\"><action id=\"GotoFile\"><keyboard-shortcut first-keystroke=\"meta alt J\" /></action></keymap>").unwrap();
    unsafe { std::env::set_var("TERN_EDITORS_HOME", &home); }
    let (h, ws, _path) = open_editor_preset(cx, "x\n", Some("vscode"), json!({"keymapWelcome": true}));
    clear_probes(); frame(cx, h);
    assert!(drawn("kw-installed-jetbrains-classic") && !drawn("kw-installed-jetbrains"), "the set in use there");
    click(cx, h, "kw-pick-jetbrains"); click(cx, h, "kw-import"); cx.executor().allow_parking();
    wait_for(cx, h, "the preset", |cx| cx.read(|cx| ws.read(cx).saved.settings.preset().ends_with("-classic")));
    assert!(keys_of(cx, &ws, "GotoFile").contains(&"meta+alt+j".to_string()), "their own change on top");
    assert_eq!(keys_of(cx, &ws, "GotoLine"), vec!["meta+g"], "Classic's own key");
    unsafe { std::env::remove_var("TERN_EDITORS_HOME"); } let _ = std::fs::remove_dir_all(&home);
}

/// (0.18.2 review) Another set chosen gives exactly the keys a restart would: a key given back to the text works there again, and one that is
/// the editor's now does nothing elsewhere.
#[gpui_kit::test]
fn a_set_chosen_now_is_the_set_after_a_restart(cx: &mut TestAppContext) {
    let keys = |cx: &mut TestAppContext| cx.update(|cx| { let k = cx.key_bindings(); let mut v: Vec<String> = k.borrow().bindings().map(|b| format!("{:?} {:?} {}", b.keystrokes().iter().map(|k| format!("{:?}", k.inner())).collect::<Vec<_>>(), b.predicate().map(|p| p.to_string()), if b.action().as_any().is::<crate::ui::actions::RunAction>() { format!("{:?}", b.action().as_any().downcast_ref::<crate::ui::actions::RunAction>()) } else { b.action().name().to_string() })).collect(); v.dedup(); v });
    let (h, ws, path) = open_editor_preset(cx, "ab\n", Some("classic"), json!({})); let fresh = keys(cx); let pick = |cx: &mut TestAppContext, p: &str| { let p = p.to_string(); cx.update(|cx| ws.update(cx, |w, cx| { w.saved.settings.keymap_preset = Some(p); w.apply_shortcuts(cx); })); cx.run_until_parked(); };
    for p in ["jetbrains", "vscode", "jetbrains-classic", "classic"] { pick(cx, p); } let now = keys(cx); for (i, k) in fresh.iter().enumerate() { assert_eq!(now.get(i), Some(k), "{i}"); } assert_eq!(now.len(), fresh.len());
    // ⌃H: Type Hierarchy with the JetBrains Classic keys, deletes backward in the text elsewhere
    pick(cx, "jetbrains-classic"); pick(cx, "classic"); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.focus_active(window, cx))).unwrap(); frame(cx, h); input(cx, h, "xy"); press(cx, h, "ctrl-h"); assert_eq!(cx.read(|cx| ws.read(cx).editors.docs[&path].state.read(cx).value().to_string()), "xab\n");
}

/// Settings → Shortcuts: pick a preset, rebind with a chord (⌘K then a key), the chord works with its hint, find an
/// action by pressing its key, a reserved key is refused.
#[gpui_kit::test]
fn settings_shortcuts_pick_a_preset_rebind_a_chord_and_find_by_key(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_keymap_settings(window, cx))).unwrap();
    click(cx, h, "kp-set"); click(cx, h, "kp-set:vscode");
    assert_eq!(keys_of(cx, &ws, "GotoFile"), vec!["meta+p"]);
    let i = cx.read(|cx| ws.read(cx).keymap.iter().position(|a| a.id == "RecentFiles").unwrap());
    click(cx, h, &format!("sc-change-{i}"));
    press(cx, h, "cmd-k"); press(cx, h, "cmd-g");
    assert_eq!(keys_of(cx, &ws, "RecentFiles"), vec!["meta+k meta+g"], "a chord");
    click(cx, h, &format!("sc-change-{i}"));
    press(cx, h, "cmd-h");
    assert!(cx.read(|cx| ws.read(cx).key_rec.is_some()), "⌘H is macOS's: still recording");
    press(cx, h, "escape");
    // find by pressing keys
    click(cx, h, "sc-bykey"); press(cx, h, "cmd-p");
    assert_eq!(cx.read(|cx| ws.read(cx).keys.by_key.clone()).as_deref(), Some("meta+p"));
    let gf = cx.read(|cx| ws.read(cx).keymap.iter().position(|a| a.id == "GotoFile").unwrap());
    clear_probes(); frame(cx, h);
    assert!(drawn(&format!("sc-keys-{gf}")) && !drawn(&format!("sc-keys-{i}")), "only the action with ⌘P");
    assert!(cx.read(|cx| ws.read(cx).overlay.as_ref().is_some_and(|o| o.kind == "settings")), "⌘P did not run while finding");
    press(cx, h, "escape"); press(cx, h, "escape");
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; cx.notify(); }));
    focus_box(cx, h, &ws);
    // the chord, with its hint
    press(cx, h, "cmd-k");
    clear_probes(); frame(cx, h);
    assert!(drawn("chord-hint"), "⌘K was pressed: waiting for the next key");
    press(cx, h, "cmd-g");
    assert_eq!(ov_tab(cx, &ws), Some(("search".into(), "recent".into())));
    clear_probes(); frame(cx, h);
    assert!(!drawn("chord-hint"));
    // ⌘K ⌘S: Settings → Shortcuts
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; cx.notify(); }));
    focus_box(cx, h, &ws);
    press(cx, h, "cmd-k"); press(cx, h, "cmd-s");
    assert_eq!(ov_tab(cx, &ws), Some(("settings".into(), "keymap".into())));
}

/// ⌥ + a key that types a character on this keyboard (⌥L is @ on a German Mac) types it in text, even when a
/// shortcut has that key; where it types no plain character (a US Mac: ¬) the shortcut runs.
#[gpui_kit::test]
fn option_keys_that_type_a_character_keep_typing_it(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_preset(cx, "", Some("vscode"), json!({"shortcuts": {"GotoLine": ["alt+l"]}}));
    let ks = |ch: &str| gpui_kit::Keystroke { modifiers: gpui_kit::Modifiers { alt: true, ..Default::default() }, key: "l".into(), key_char: Some(ch.into()) };
    cx.update_window(h, |_, window, cx| { window.dispatch_keystroke(ks("@"), cx); }).unwrap(); frame(cx, h);
    assert_eq!(ed(cx, &ws, &path), "@", "the @ was typed");
    assert!(ov_tab(cx, &ws).is_none(), "Go to Line did not open");
    cx.update_window(h, |_, window, cx| { window.dispatch_keystroke(ks("¬"), cx); }).unwrap(); frame(cx, h);
    assert_eq!(ov_tab(cx, &ws).map(|x| x.0), Some("gotoline".into()), "no plain character: the shortcut runs");
}

/// JetBrains: double-tap ⌥ and hold it, then ↓ adds a cursor below.
#[gpui_kit::test]
fn double_option_and_arrows_add_cursors_in_jetbrains(cx: &mut TestAppContext) {
    let (h, ws, path) = open_editor_preset(cx, "a\nb\nc\n", Some("jetbrains"), json!({}));
    let mods = |cx: &mut TestAppContext, alt: bool| { cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::ModifiersChanged(gpui_kit::ModifiersChangedEvent { modifiers: gpui_kit::Modifiers { alt, ..Default::default() }, capslock: Default::default() }), cx); }).unwrap(); };
    mods(cx, true); mods(cx, false); mods(cx, true);
    press(cx, h, "alt-down"); press(cx, h, "alt-down");
    assert_eq!(cursors(cx, &ws, &path), 3, "two cursors added below");
    mods(cx, false);
}

/// The menu bar has Edit → Find (Find, Replace, Find in Files, Replace in Files), Go and Code, so every command is
/// found by mouse; the Tern menu has Keyboard Shortcuts….
#[gpui_kit::test]
fn the_menus_have_find_go_and_code(_cx: &mut TestAppContext) {
    let m = crate::app::menus();
    let names = |items: &[gpui_kit::MenuItem]| items.iter().filter_map(|i| match i { gpui_kit::MenuItem::Action { name, .. } => Some(name.to_string()), gpui_kit::MenuItem::Submenu(s) => Some(s.name.to_string()), _ => None }).collect::<Vec<_>>();
    let menu = |n: &str| m.iter().find(|x| x.name == n).unwrap_or_else(|| panic!("no {n} menu"));
    let edit = menu("Edit");
    let find = edit.items.iter().find_map(|i| match i { gpui_kit::MenuItem::Submenu(s) if s.name == "Find" => Some(s), _ => None }).expect("Edit → Find");
    for x in ["Find…", "Replace…", "Find in Files…", "Replace in Files…"] { assert!(names(&find.items).contains(&x.to_string()), "{x}"); }
    for x in ["Go to File…", "Go to Symbol…", "Go to Line…", "Back", "Forward", "Go to Definition", "Find Usages"] { assert!(names(&menu("Go").items).contains(&x.to_string()), "Go → {x}"); }
    let code = menu("Code"); let refactor = code.items.iter().find_map(|i| match i { gpui_kit::MenuItem::Submenu(s) if s.name == "Refactor" => Some(s), _ => None }).expect("Code → Refactor");
    for x in ["Rename…", "Move…", "Safe Delete", "Extract Method…"] { assert!(names(&refactor.items).contains(&x.to_string()), "Code → Refactor → {x}"); }
    for x in ["Generate…", "Implement Methods…", "Copy Reference", "Complete Statement", "Reformat Code", "Comment Line", "Duplicate Line", "Move Line Up", "Move Line Down"] { assert!(names(&menu("Code").items).contains(&x.to_string()), "Code → {x}"); }
    assert!(names(&menu("Tern").items).contains(&"Keyboard Shortcuts…".to_string()));
}

/// 0.8.4 (plan phase 3.2): File Structure (⌘F12 in Tern classic and JetBrains, ⌘⇧O in VS Code) lists the file's
/// classes and methods, nested, read where the project is without a language server; typing filters; Enter goes
/// there and Back comes back.
#[gpui_kit::test]
fn file_structure_lists_the_symbols_and_goes_to_one(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text = "<?php\nnamespace App;\n\nclass Cart\n{\n    public const MAX = 3;\n\n    public function add($x)\n    {\n        return $x;\n    }\n\n    public function total()\n    {\n        return 0;\n    }\n}\n";
    let (mut st, root) = lsp_proj("structure", &[("Cart.php", text)]);
    let f = format!("{root}/Cart.php");
    st["projects"][0]["tabs"] = json!([{"path": f}]); st["projects"][0]["active"] = json!(f);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    caret_to(cx, h, &ws, &f, text.find("return $x").unwrap());
    press(cx, h, "cmd-f12");
    wait_for(cx, h, "the structure", |cx| cx.read(|cx| ws.read(cx).overlay.as_ref().is_some_and(|o| o.kind == "structure")) && crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("structure-3")));
    assert_eq!(cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.sel)), Some(2), "the method at the cursor is selected (Cart, MAX, add, total)");
    // typing filters, Enter goes there
    input(cx, h, "tot"); frame(cx, h);
    press(cx, h, "enter");
    let _ = std::fs::remove_dir_all(&root);
    assert!(cx.read(|cx| ws.read(cx).overlay.is_none()), "closed");
    assert_eq!(caret_line(cx, &ws, &f), 12, "at `function total`");
    press(cx, h, "cmd-alt-left");
    assert_eq!(caret_line(cx, &ws, &f), 9, "Back: where it was");
}

/// 0.8.4: the breadcrumbs above the editor show the symbols holding the cursor (class › method), and a tap on one
/// goes to it.
#[gpui_kit::test]
fn breadcrumbs_show_the_symbol_path_at_the_cursor(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text = "export class Cart {\n  total(a: number) {\n    return a;\n  }\n}\n";
    let (mut st, root) = lsp_proj("crumbs", &[("src/cart.ts", text)]);
    let f = format!("{root}/src/cart.ts");
    st["projects"][0]["tabs"] = json!([{"path": f}]); st["projects"][0]["active"] = json!(f);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    caret_to(cx, h, &ws, &f, text.find("return").unwrap());
    wait_for(cx, h, "the symbols in the breadcrumbs", |_| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("crumb-sym-1")));
    let path: Vec<String> = cx.read(|cx| { let w = ws.read(cx); let st = w.editors.docs[&f].state.clone(); let items = w.lang.outlines.borrow().get(&f).map(|o| o.items.clone()).unwrap(); crate::core::outline::path_at(&items, st.read(cx).cursor_position().line + 1).into_iter().map(|i| i.name.clone()).collect() });
    assert_eq!(path, vec!["Cart", "total"]);
    click(cx, h, "crumb-sym-0");
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(caret_line(cx, &ws, &f), 0, "a tap on Cart goes to the class");
}

/// 0.8.4 (plan phase 3.4): the language helpers' problems in a Problems list (by file, a tap opens the place), their
/// count in the status bar; Show Context Actions offers the helper's quick fix and applies it in the editor; Reformat
/// Code without a project formatter uses the helper; Go to Type Declaration.
#[gpui_kit::test]
fn problems_quick_fix_and_format_with_a_language_helper(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let a_text = "package main\n\nfunc main() {\n\tx := oops\n}   \n";
    let (mut st, root) = lsp_proj("problems", &[("main.go", a_text), ("types.go", "package main\n\ntype Order struct {}\n")]);
    st["settings"]["autoSave"] = json!(false);
    let (a, b) = (format!("{root}/main.go"), format!("{root}/types.go"));
    let (h, ws) = open(cx, st);
    let bin = with_fake_lsp(cx, &ws, "problems");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&b, window, cx); w.open_file(&a, window, cx); })).unwrap();
    frame(cx, h); frame(cx, h);
    wait_for(cx, h, "both files in the server", |_| crate::core::lsp::fake::log(&bin).iter().filter(|m| m["m"] == "textDocument/didOpen").count() >= 2);
    // the stand-in reports one problem per opened file: the count, then the list
    wait_for(cx, h, "the problems' count", |_| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("st-problems")));
    click(cx, h, "st-problems");
    wait_for(cx, h, "the list", |_| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("problem-1")));
    click(cx, h, "problem-1");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active.clone()), Some(b.clone()), "the second file's problem opens it");
    // a quick fix at `oops`
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a, window, cx))).unwrap(); frame(cx, h);
    caret_to(cx, h, &ws, &a, a_text.find("oops").unwrap() + 1);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("ShowIntentionActions", window, cx))).unwrap();
    wait_for(cx, h, "the code action menu", |cx| { let _ = cx; crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/codeAction") });
    for _ in 0..20 { frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(30)); }
    press(cx, h, "enter");
    wait_for(cx, h, "the quick fix in the editor", |cx| ed(cx, &ws, &a).contains("x := fixed"));
    // Reformat Code: no formatter for Go in the project, the helper formats (the stand-in trims line ends)
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("ReformatCode", window, cx))).unwrap();
    wait_for(cx, h, "the helper's formatting", |cx| ed(cx, &ws, &a).ends_with("}\n") && !ed(cx, &ws, &a).contains("}   "));
    assert!(crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/formatting"));
    // Go to Type Declaration
    caret_to(cx, h, &ws, &a, a_text.find("x :=").unwrap());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("GotoTypeDeclaration", window, cx))).unwrap();
    wait_for(cx, h, "the type", |cx| cx.read(|cx| ws.read(cx).project().unwrap().active.clone()) == Some(b.clone()));
    let line = caret_line(cx, &ws, &b);
    let _ = std::fs::remove_dir_all(&root); cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    assert_eq!(line, 2, "at `type Order`");
}

/// 0.8.4: Find Usages with no language helper lists the name's whole-word text matches in the project, said so
/// above the list ("Text matches for …"), instead of "No language server".
#[gpui_kit::test]
fn find_usages_without_a_helper_lists_text_matches(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let main = "class Invoice {}\n$i = new Invoice();\n$invoices = [];\n";
    let (mut st, root) = lsp_proj("usages", &[("main.php", main), ("lib/use.php", "<?php\nInvoice::make();\nInvoiced();\n")]);
    let m = format!("{root}/main.php");
    st["projects"][0]["tabs"] = json!([{"path": m}]); st["projects"][0]["active"] = json!(m);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    caret_to(cx, h, &ws, &m, 8);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("FindUsages", window, cx))).unwrap();
    wait_for(cx, h, "the text matches", |cx| cx.read(|cx| ws.read(cx).overlay.as_ref().is_some_and(|o| o.fixed && o.hits.len() == 3)));
    let (hits, note) = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.hits.clone(), o.sr.note.clone())).unwrap());
    let _ = std::fs::remove_dir_all(&root);
    assert!(note.is_some_and(|n| n.starts_with("Text matches for “Invoice”")));
    assert!(hits.iter().any(|x| x["path"].as_str().unwrap().ends_with("lib/use.php") && x["line"] == 2), "{hits:?}");
    assert!(!hits.iter().any(|x| x["text"].as_str().unwrap().contains("Invoiced") || x["text"].as_str().unwrap().contains("$invoices")), "whole words, case and all: {hits:?}");
}

/// 0.8.4 (plan phase 3.5): the status bar's language helper opens the helpers' menu: each running helper with its
/// memory (read where it runs) and Stop.
#[gpui_kit::test]
fn the_helpers_menu_shows_memory_and_stops_one(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mut st, root) = lsp_proj("helpers", &[("a.py", "def a():\n    return 1\n")]);
    let f = format!("{root}/a.py");
    st["projects"][0]["tabs"] = json!([{"path": f}]); st["projects"][0]["active"] = json!(f);
    let (h, ws) = open(cx, st);
    let bin = with_fake_lsp(cx, &ws, "helpers");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.editors.close(&f); w.open_file(&f, window, cx); })).unwrap(); frame(cx, h);
    wait_for(cx, h, "the server", |cx| cx.read(|cx| ws.read(cx).lsp.running(&root).iter().filter(|x| x.0.ends_with("::py")).count() == 1) && crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/didOpen"));
    click(cx, h, "st-lsp");
    wait_for(cx, h, "its memory", |cx| cx.read(|cx| ws.read(cx).lang.mem.values().any(|k| k.is_some_and(|k| k > 0))));
    frame(cx, h);
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("lh-mem-py")));
    click(cx, h, "lh-stop-py");
    wait_for(cx, h, "stopped", |cx| cx.read(|cx| !ws.read(cx).lsp.running(&root).iter().any(|x| x.0.ends_with("::py"))));
    // Settings → Languages & Tools: Python off everywhere; the file's tab does not start it again
    press(cx, h, "escape");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "lsp".into(); } })).unwrap();
    wait_for(cx, h, "the helpers' list", |_| crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("tool-more-pyrefly")));
    click(cx, h, "tools-search"); input(cx, h, "pyrefly"); clear_probes(); frame(cx, h); click(cx, h, "tool-more-pyrefly"); clear_probes(); frame(cx, h); click(cx, h, "tool-more-pyrefly:off-all");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.lsp_off.clone()), vec!["py".to_string()]);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.overlay = None; w.editors.close(&f); w.open_file(&f, window, cx); })).unwrap();
    for _ in 0..10 { frame(cx, h); std::thread::sleep(std::time::Duration::from_millis(20)); }
    // (0.9.1: Ruff, next to it in a Python project, has its own row in Settings)
    assert!(cx.read(|cx| !ws.read(cx).lsp.running(&root).iter().any(|x| x.0.ends_with("::py"))), "off: not started");
    let off = cx.read(|cx| ws.read(cx).lsp_status.values().any(|s| s.1 == crate::core::lsp::Status::Off));
    cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(bin.parent().unwrap()); let _ = std::fs::remove_dir_all(&root);
    assert!(off, "the status bar says off");
}

// ---------------------------------------------------------------------- 0.8.5: packages and runtimes (ui/pkgui.rs)
/// A project with npm packages not installed yet, and a fake node + npm chosen as its Node (so nothing real runs:
/// the chosen runtime's folder comes first on PATH in its terminals). (root, state, the fake node)
fn npm_project(name: &str) -> (std::path::PathBuf, serde_json::Value, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("tern-uitest-pkg-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".fakebin")).unwrap();
    std::fs::write(root.join("package.json"), r#"{"scripts":{"dev":"vite"},"dependencies":{"left-pad":"1"}}"#).unwrap(); std::fs::write(root.join("package-lock.json"), "{}").unwrap();
    for b in ["node", "npm"] { let p = root.join(".fakebin").join(b); std::fs::write(&p, format!("#!/bin/sh\necho \"FAKE-{} $*\"\n", b.to_uppercase())).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(root.to_string_lossy());
    let node = root.join(".fakebin/node");
    (root, st, node)
}
fn term_out(cx: &mut TestAppContext, ws: &Entity<Workspace>, cmd: &str) -> Option<String> { cx.read(|cx| ws.read(cx).terms.iter().find(|t| t.cmd.as_deref() == Some(cmd)).map(|t| t.surf.screen().screen().contents())) }

/// The "Install dependencies" bar shows when node_modules is missing; its button runs the real command (npm install)
/// in a terminal tab, with the project's chosen Node first on PATH; Dismiss hides it until the lockfile changes.
#[gpui_kit::test]
fn the_install_bar_runs_the_install_in_a_terminal_tab(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st, node) = npm_project("bar");
    let (h, ws) = open(cx, st);
    // (a real terminal: its output comes from a reader thread)
    cx.executor().allow_parking();
    crate::core::runtimes::set(&root.to_string_lossy(), "node", Some(&node.to_string_lossy())).unwrap();
    wait_for(cx, h, "the bar", |_| drawn("deps-bar"));
    click(cx, h, "deps-install");
    assert!(cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.title == "Install dependencies (npm)" && t.cmd.as_deref() == Some("npm install"))), "a tab runs npm install");
    wait_for(cx, h, "the chosen runtime's npm ran", |cx| term_out(cx, &ws, "npm install").is_some_and(|o| o.contains("FAKE-NPM install")));
    // installed: the bar goes; dismissed: it stays away for this lockfile
    std::fs::create_dir_all(root.join("node_modules")).unwrap(); std::fs::write(root.join("node_modules/.package-lock.json"), "{}").unwrap();
    cx.update(|cx| ws.update(cx, |w, _| w.pkg.managers.clear()));
    clear_probes(); wait_for(cx, h, "the bar gone once installed", |_| { let gone = !drawn("deps-bar"); clear_probes(); gone });
    std::fs::remove_dir_all(root.join("node_modules")).unwrap();
    cx.update(|cx| ws.update(cx, |w, _| w.pkg.managers.clear()));
    wait_for(cx, h, "the bar back", |_| drawn("deps-bar"));
    click(cx, h, "deps-dismiss");
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().deps_dismissed.starts_with("npm:missing:")));
    clear_probes(); wait_for(cx, h, "dismissed", |_| { let gone = !drawn("deps-bar"); clear_probes(); gone });
    let _ = std::fs::remove_dir_all(&root);
}

/// (0.18.1) Tern writes a project's Run tasks and debug configurations into `.tern/` and nowhere else: Add Task… and the
/// pencil (a small form; Tab and Enter work), a task another editor's file has edited (saved as the project's own, with
/// what it had), Delete, Add Configuration…. That other editor's files stay as they are, and still count. A file of
/// Tern's that does not read is said in the list.
#[gpui_kit::test]
fn run_and_debug_write_only_into_the_projects_tern_folder(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let theirs = r#"{ "version": "2.0.0", "tasks": [ { "label": "serve", "type": "shell", "command": "npm start", "options": { "cwd": "${workspaceFolder}/web" } } ] }"#;
    let (h, ws, r) = ex_open(cx, "ownfiles", &[("main.py", "print(1)\n"), ("package.json", r#"{"scripts": {"dev": "vite"}}"#), (".vscode/tasks.json", theirs), (".vscode/launch.json", r#"{"configurations": [{"name": "Theirs", "type": "debugpy", "program": "main.py"}]}"#), (".vscode/x.code-snippets", r#"{"Hi": {"prefix": "hi", "body": "hello"}}"#)], "vscode");
    cx.executor().allow_parking();
    fn files(d: &std::path::Path, v: &mut std::collections::BTreeMap<String, Vec<u8>>) { for e in std::fs::read_dir(d).unwrap().flatten() { let p = e.path(); if p.is_dir() { files(&p, v); } else { v.insert(p.to_string_lossy().to_string(), std::fs::read(&p).unwrap()); } } }
    let all = || { let mut v = Default::default(); files(std::path::Path::new(&r), &mut v); v };
    let before = all();
    let own = || std::fs::read_to_string(format!("{r}/.tern/tasks.json")).unwrap_or_default();
    let shown = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.kind.clone())).unwrap_or_default();
    let tasks = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).run_tasks().iter().map(|t| (t.group, t.title.clone(), t.cmd.clone())).collect::<Vec<_>>());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("run", window, cx))).unwrap();
    wait_for(cx, h, "the tasks", |cx| tasks(cx).len() == 2);
    // a new one, by keyboard
    click(cx, h, "run-add-task"); assert_eq!(shown(cx), "runtask");
    input(cx, h, "hello"); press(cx, h, "tab"); input(cx, h, "echo hi"); press(cx, h, "enter");
    wait_for(cx, h, "back in the list", |cx| shown(cx) == "run" && tasks(cx).first() == Some(&("Project", "hello".into(), "echo hi".into())));
    assert!(own().contains("\"name\": \"hello\""), "{}", own());
    // the other editor's one: saved as the project's own, with its folder
    let at = tasks(cx).iter().position(|t| t.0 == "tasks.json").unwrap();
    click(cx, h, &format!("run-edit-{at}"));
    let command = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).task_form.as_ref().map(|f| f.command.read(cx).value().to_string())).unwrap_or_default();
    wait_for(cx, h, "its command in the form", |cx| command(cx) == "npm start");
    clear_probes(); frame(cx, h); assert!(!drawn("task-delete"), "not Tern's to delete");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.task_form.as_ref().unwrap().command.clone().update(cx, |i, cx| i.set_value("npm run dev", window, cx)))).unwrap();
    click(cx, h, "task-save");
    wait_for(cx, h, "saved", |cx| shown(cx) == "run" && tasks(cx).iter().any(|t| t.0 == "Project" && t.1 == "serve" && t.2 == format!("cd {r}/web && npm run dev")));
    assert!(!tasks(cx).iter().any(|t| t.0 == "tasks.json"), "listed once");
    // a name already there is said, the form stays; Delete takes one out
    click(cx, h, "run-add-task"); input(cx, h, "hello"); press(cx, h, "tab"); input(cx, h, "x"); press(cx, h, "enter");
    wait_for(cx, h, "said", |_| drawn("task-err")); assert_eq!(shown(cx), "runtask");
    click(cx, h, "task-cancel"); clear_probes(); click(cx, h, "run-edit-0"); wait_for(cx, h, "read", |cx| command(cx) == "echo hi" && drawn("task-delete"));
    click(cx, h, "task-delete");
    wait_for(cx, h, "deleted", |cx| shown(cx) == "run" && !tasks(cx).iter().any(|t| t.1 == "hello")); assert!(own().contains("serve") && !own().contains("hello"));
    // Undo puts it back where it was; the pencil by keyboard: Tab on the row (the pencil itself is big enough for a finger)
    click(cx, h, "task-undo"); wait_for(cx, h, "put back", |cx| tasks(cx).first().is_some_and(|t| t.1 == "hello"));
    clear_probes(); frame(cx, h); let pencil = crate::ui::kit::PROBES.with(|p| p.borrow()["run-edit-0"].size); assert!(pencil.width >= px(44.) && pencil.height >= px(44.), "{pencil:?}");
    press(cx, h, "tab"); assert_eq!(shown(cx), "runtask"); wait_for(cx, h, "its command", |cx| command(cx) == "echo hi");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.task_form.as_ref().unwrap().name.clone().update(cx, |i, cx| i.set_value("hi there", window, cx)))).unwrap(); press(cx, h, "enter");
    wait_for(cx, h, "renamed", |cx| shown(cx) == "run" && tasks(cx).iter().any(|t| t.1 == "hi there")); assert!(!tasks(cx).iter().any(|t| t.1 == "hello"), "{:?}", tasks(cx));
    // the other editor's task renamed: it takes that one's place in the list
    let at = tasks(cx).iter().position(|t| t.1 == "serve").unwrap(); click(cx, h, &format!("run-edit-{at}")); wait_for(cx, h, "read again", |cx| command(cx) == "npm run dev");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.task_form.as_ref().unwrap().name.clone().update(cx, |i, cx| i.set_value("web", window, cx)))).unwrap(); click(cx, h, "task-save");
    wait_for(cx, h, "listed once by its new name", |cx| shown(cx) == "run" && tasks(cx).iter().any(|t| t.1 == "web")); assert!(!tasks(cx).iter().any(|t| t.1 == "serve"), "{:?}", tasks(cx));
    // Add Configuration…
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.overlay = None; w.dbg.shown = true; w.debug_load_configs(cx); let _ = window; })).unwrap();
    wait_for(cx, h, "the configurations", |cx| cx.read(|cx| ws.read(cx).dbg.configs.get(&r).is_some_and(|c| c.1.iter().any(|x| x.name == "Theirs") && c.1.iter().any(|x| x.source == "auto"))));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Tern.DebugAddConfig", window, cx))).unwrap();
    wait_for(cx, h, "saved", |cx| cx.read(|cx| ws.read(cx).dbg.configs.get(&r).is_some_and(|c| c.1.first().is_some_and(|x| x.source == "debug.json"))));
    let after = all(); let tern = format!("{r}/.tern/");
    assert_eq!(after.keys().filter(|k| k.starts_with(&tern)).map(|k| &k[tern.len()..]).collect::<Vec<_>>(), ["debug.json", "tasks.json"]);
    assert_eq!(after.iter().filter(|(k, _)| !k.starts_with(&tern)).collect::<Vec<_>>(), before.iter().collect::<Vec<_>>(), "nothing else in the project changed");
    // a task that wants a file: its row says so, and it is not run
    std::fs::write(format!("{r}/.tern/tasks.json"), r#"{"tasks": [{"name": "clean", "command": "rm -rf ${fileDirname}/dist"}]}"#).unwrap();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("run", window, cx))).unwrap();
    wait_for(cx, h, "the task", |cx| tasks(cx).first().is_some_and(|t| t.1 == "clean")); let terms = cx.read(|cx| ws.read(cx).terms.len()); press(cx, h, "enter"); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).toast.as_ref().is_some_and(|t| t.contains("${fileDirname}"))), "said: {:?}", cx.read(|cx| ws.read(cx).toast.clone())); assert_eq!(cx.read(|cx| ws.read(cx).terms.len()), terms, "no tab ran it");
    // a file that does not read
    std::fs::write(format!("{r}/.tern/tasks.json"), "{ \"tasks\": [").unwrap();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("run", window, cx))).unwrap(); clear_probes();
    wait_for(cx, h, "what is wrong", |_| drawn("run-trouble"));
    let _ = std::fs::remove_dir_all(&r);
}

/// (0.18.1) A session that went on while this window was away is read again from Claude's transcript: what a newer Tern
/// wrote into it, which no transcript has, stays in its turn.
#[gpui_kit::test]
fn a_session_read_again_from_its_machine_keeps_what_a_newer_tern_wrote(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind": "user", "text": "first"}, {"kind": "text", "text": "one"}, {"kind": "of tomorrow", "x": 1}, {"kind": "user", "text": "second"}]), json!({}))); frame(cx, h);
    cx.update_window(h, |_, _, cx| ws.update(cx, |w, cx| {
        w.saved.projects[0].root = "tern://studio/x/shop".into(); let root = w.saved.projects[0].root.clone(); assert!(w.sess("s").unwrap().convo.msgs.iter().any(|m| matches!(m, crate::core::claude::Msg::Newer(_))));
        let read: Vec<crate::core::claude::Msg> = serde_json::from_value(json!([{"kind": "user", "text": "first"}, {"kind": "text", "text": "one"}, {"kind": "user", "text": "second"}, {"kind": "text", "text": "two"}])).unwrap();
        let e: crate::core::remote::RemoteSession = serde_json::from_value(json!({"sid": "s", "title": "", "cwd": "/x/shop", "rev": 7, "status": "idle"})).unwrap();
        w.apply_remote_sessions(&root, vec![e], std::collections::HashMap::from([("s".to_string(), read.into())]), cx);
        let v = serde_json::to_value(&w.sess("s").unwrap().convo.msgs).unwrap(); let kinds: Vec<&str> = v.as_array().unwrap().iter().map(|m| m["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["user", "text", "of tomorrow", "user", "text"], "{v}");
    })).unwrap();
}

/// (0.18.1) The window that waits for another Tern to close: ⌘Q ends it.
#[gpui_kit::test]
fn the_waiting_window_quits_with_its_keys(cx: &mut TestAppContext) {
    let quit = std::rc::Rc::new(std::cell::Cell::new(0)); let q = quit.clone();
    cx.update(|cx| crate::app::waiting_menu(cx, move |_| q.set(q.get() + 1)));
    let h: gpui_kit::AnyWindowHandle = cx.add_window(|_, _| crate::app::Waiting).into();
    press(cx, h, "cmd-q"); assert_eq!(quit.get(), 1);
    // Tern itself opens then, in the same program: its own ⌘Q answers, and asks while database changes are not committed
    cx.update(crate::app::app_menu); let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h);
    cx.update(|cx| { let w = ws.downgrade(); cx.set_global(crate::ui::shell::WsHandle(w)); ws.update(cx, |w, _| w.db.tx.insert("c".into(), (false, 2))); });
    press(cx, h, "cmd-q"); assert_eq!(quit.get(), 1, "the waiting window's Quit does not answer any more"); assert!(cx.read(|cx| ws.read(cx).db.confirm.as_ref().is_some_and(|c| c.title == "2 changes not committed")), "asked, nothing is lost");
}

/// Add Package…: the name, Dev dependency, and the manager's own command in a terminal tab; the scripts of an open
/// package.json run with ▶ like Run Tasks.
#[gpui_kit::test]
fn add_package_and_script_buttons_run_the_managers_commands(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st, node) = npm_project("add");
    let (h, ws) = open(cx, st);
    cx.executor().allow_parking();
    crate::core::runtimes::set(&root.to_string_lossy(), "node", Some(&node.to_string_lossy())).unwrap();
    wait_for(cx, h, "the managers read", |cx| cx.read(|cx| ws.read(cx).pkg.managers.contains_key(&root.to_string_lossy().to_string())));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Tern.AddPackage", window, cx))).unwrap(); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.kind.clone())), Some("pkgadd".into()));
    input(cx, h, "lodash"); click(cx, h, "pkg-dev"); click(cx, h, "pkg-go");
    assert!(cx.read(|cx| ws.read(cx).overlay.is_none()), "the dialog closes");
    assert!(cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.title == "Add lodash" && t.cmd.as_deref() == Some("npm install -D 'lodash'"))));
    wait_for(cx, h, "npm add ran", |cx| term_out(cx, &ws, "npm install -D 'lodash'").is_some_and(|o| o.contains("FAKE-NPM install -D lodash")));
    // Remove Package…, Enter in the box
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Tern.RemovePackage", window, cx))).unwrap(); frame(cx, h);
    input(cx, h, "left-pad"); press(cx, h, "enter");
    assert!(cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.cmd.as_deref() == Some("npm uninstall 'left-pad'"))));
    // package.json open: its scripts with ▶
    let pj = root.join("package.json").to_string_lossy().to_string();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&pj, window, cx))).unwrap();
    wait_for(cx, h, "the scripts row", |_| drawn("script-run:dev"));
    click(cx, h, "script-run:dev");
    assert!(cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.title == "dev" && t.cmd.as_deref() == Some("npm run dev"))), "run as Run Tasks runs it");
    let _ = std::fs::remove_dir_all(&root);
}

/// Settings → Runtimes: the project's list with what it uses, Auto and a chosen one; Build memory moved there.
#[gpui_kit::test]
fn the_runtimes_section_shows_and_changes_the_projects_choice(cx: &mut TestAppContext) {
    // the window queue is shared: tests that read it (wait_for pumps it) take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st, node) = npm_project("rt");
    let r = root.to_string_lossy().to_string();
    let (h, ws) = open(cx, st);
    crate::core::runtimes::set(&r, "node", Some(&node.to_string_lossy())).unwrap();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Tern.Runtimes", window, cx))).unwrap();
    assert_eq!(cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.tab.clone())), Some("runtimes".into()));
    wait_for(cx, h, "the list", |_| drawn("rt-row-node"));
    assert!(drawn("set-ctl:Build memory") && drawn("set-ctl:JDK path") && drawn("set-ctl:Parallel builds"), "the build rows are here now");
    let node_row = cx.read(|cx| ws.read(cx).pkg.rt.get(&r).and_then(|x| x.as_ref().ok()).and_then(|rep| rep.runtimes.iter().find(|x| x.kind == "node").cloned())).unwrap();
    assert!(node_row.used && node_row.chosen == node.to_string_lossy() && node_row.current.as_ref().is_some_and(|c| c.path == node.to_string_lossy()), "{node_row:?}");
    // Auto: the choice goes
    click(cx, h, "rt-node-auto");
    wait_for(cx, h, "automatic again", |_| !crate::core::runtimes::chosen(&r).contains_key("node"));
    // the Editor section no longer has them
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(o) = w.overlay.as_mut() { o.tab = "editor".into(); } cx.notify(); }));
    clear_probes(); frame(cx, h);
    assert!(!drawn("set-ctl:Build memory") && drawn("set-ctl:Reformat on save"));
    let _ = std::fs::remove_dir_all(&root);
}

// ------------------------------------------------------------------------------------------------ 0.9.1
/// A project whose component packages are installed into it and listed in .gitignore (the owner's case), with a
/// dependency folder and build output.
fn gi_project(name: &str) -> (String, serde_json::Value) {
    let (root, st) = sx_project(name, &[(".gitignore", "components/\nnode_modules/\nbuild/\n"), ("src/app.ts", "import x\n"), ("components/ui/Button.tsx", "export const Button = 1\n"),
        ("node_modules/left-pad/Button.js", ""), ("build/Button.js", "")], &[]);
    let _ = std::process::Command::new("git").args(["init", "-q"]).current_dir(&root).status();
    (root, st)
}

/// (0.9.1) Go to File shows the typed letters bold (the destination sends their places with the rows), and finds a
/// file .gitignore lists by default; the libraries only with Include libraries; Settings' "Skip files listed in
/// .gitignore" hides it.
#[gpui_kit::test]
fn go_to_file_highlights_letters_and_finds_gitignored_files(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = gi_project("hlrows");
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("files", window, cx))).unwrap();
    input(cx, h, "button");
    sx_wait(cx, h, &ws, "the rows", |w, _| w.overlay.as_ref().is_some_and(|o| !o.sr.pending && !o.sr.rows.is_empty()));
    let rows: Vec<(String, String, Vec<u32>)> = cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.rows.iter().map(|r| (r.title.clone(), r.sub.clone(), r.hl.clone())).collect());
    assert_eq!(rows.iter().map(|r| format!("{}/{}", r.1, r.0)).collect::<Vec<_>>(), vec!["components/ui/Button.tsx"], "the gitignored component, no library, no build output: {rows:?}");
    let path: Vec<char> = "components/ui/Button.tsx".chars().collect();
    assert_eq!(rows[0].2.iter().map(|i| path[*i as usize]).collect::<String>().to_lowercase(), "button", "{:?}", rows[0].2);
    assert!(drawn("sr-0"), "drawn with its letters bold");
    // Include libraries: the dependency folder too (never the build output)
    click(cx, h, "sr-inc");
    sx_wait(cx, h, &ws, "with libraries", |w, _| w.overlay.as_ref().is_some_and(|o| !o.sr.pending && o.sr.rows.len() == 2));
    let subs: Vec<String> = cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.rows.iter().map(|r| r.sub.clone()).collect());
    assert!(subs.iter().any(|s| s == "node_modules/left-pad") && !subs.iter().any(|s| s.starts_with("build")), "{subs:?}");
    // Skip files listed in .gitignore (Settings → Editor): the component is left out
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; w.saved.settings.search_skip_gitignored = true; cx.notify(); }));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("files", window, cx))).unwrap();
    input(cx, h, "button");
    sx_wait(cx, h, &ws, "skipped", |w, _| w.overlay.as_ref().is_some_and(|o| !o.sr.pending && o.sr.state == "ready"));
    let after = sx_rows(cx, &ws);
    let _ = std::fs::remove_dir_all(&root);
    assert!(after.is_empty(), "{after:?}");
}

/// (0.9.1) The chat's @ list is ranked like Go to File where the project is (in the background), shows the letters,
/// finds the gitignored component, and Enter puts the file in the message.
#[gpui_kit::test]
fn the_at_list_is_ranked_and_picks_a_file(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = gi_project("mention");
    let (h, ws) = open(cx, st); frame(cx, h); focus_box(cx, h, &ws);
    input(cx, h, "look at @btn");
    sx_wait(cx, h, &ws, "the @ list", |w, _| w.panes_ui.get("s").and_then(|u| u.mention.as_ref()).is_some_and(|m| m.0 == "btn" && !m.1.is_empty()));
    let m = cx.read(|cx| ws.read(cx).panes_ui["s"].mention.clone().unwrap());
    assert_eq!(m.1[0].0, "components/ui/Button.tsx", "{m:?}");
    assert_eq!(m.1[0].1.len(), 3, "b, t, n");
    assert!(!m.1.iter().any(|x| x.0.starts_with("node_modules") || x.0.starts_with("build")), "{m:?}");
    assert!(drawn("fmi-0"));
    press(cx, h, "enter");
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(draft(cx, &ws), "look at @components/ui/Button.tsx ");
}

/// (0.9.1) Add Package: the name box searches the registry where the project is (a stand-in here), after a pause;
/// a tap fills the name; a network error is said plainly and Add still uses the name as typed.
#[gpui_kit::test]
fn add_package_searches_the_registry(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    fn stub(reg: &str, q: &str) -> Result<Vec<crate::core::pkgsearch::Found>, String> {
        if q == "offline" { return Err("Could not reach npm (no network?): type the name as it is".into()) }
        Ok(vec![crate::core::pkgsearch::Found { name: format!("{q}sh"), version: "4.17.21".into(), description: format!("from {reg}") }, crate::core::pkgsearch::Found { name: format!("{q}sh-es"), ..Default::default() }])
    }
    *crate::core::pkgsearch::STUB.lock().unwrap() = Some(stub);
    let (root, st, _node) = npm_project("search");
    let r = root.to_string_lossy().to_string();
    let (h, ws) = open(cx, st);
    cx.executor().allow_parking();
    sx_wait(cx, h, &ws, "the managers read", |w, _| w.pkg.managers.contains_key(&r));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Tern.AddPackage", window, cx))).unwrap(); frame(cx, h);
    assert!(drawn("pkg-search-note"), "Type to search npm");
    input(cx, h, "loda");
    assert!(cx.read(|cx| ws.read(cx).pkg.searching), "looked up after a pause");
    sx_wait(cx, h, &ws, "the results", |w, _| !w.pkg.searching && w.pkg_results_len() == 2);
    assert!(drawn("pkg-res-0") && drawn("pkg-res-1"));
    click(cx, h, "pkg-res-0");
    let typed = cx.read(|cx| ws.read(cx).overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()));
    assert_eq!(typed.as_deref(), Some("lodash"));
    // the arrow keys pick one too (a second name: several at once)
    input(cx, h, " zo");
    sx_wait(cx, h, &ws, "the second results", |w, _| !w.pkg.searching && w.pkg_results_len() == 2);
    press(cx, h, "down"); press(cx, h, "enter");
    let typed = cx.read(|cx| ws.read(cx).overlay.as_ref().and_then(|o| o.input.as_ref()).map(|i| i.read(cx).value().to_string()));
    assert_eq!(typed.as_deref(), Some("lodash zosh-es"));
    // no network: said plainly; Add runs with what is typed
    input(cx, h, " offline");
    sx_wait(cx, h, &ws, "the error", |w, _| !w.pkg.searching && w.pkg.sres.as_ref().is_some_and(|x| x.1.is_err()));
    clear_probes(); frame(cx, h);
    assert!(drawn("pkg-search-note"));
    click(cx, h, "pkg-go");
    *crate::core::pkgsearch::STUB.lock().unwrap() = None;
    let ran = cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.cmd.as_deref() == Some("npm install 'lodash' 'zosh-es' 'offline'")));
    let _ = std::fs::remove_dir_all(&root);
    assert!(ran, "Add uses the names as typed");
}

/// (0.9.1) The status bar's Runtimes button: what the project uses, read once in the background; a tap opens
/// Settings → Runtimes.
#[gpui_kit::test]
fn the_runtimes_button_in_the_status_bar(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st, node) = npm_project("rtbtn");
    let r = root.to_string_lossy().to_string();
    crate::core::runtimes::set(&r, "node", Some(&node.to_string_lossy())).unwrap();
    let (h, ws) = open(cx, st);
    wait_for(cx, h, "the button", |_| drawn("st-runtimes"));
    let label = cx.read(|cx| ws.read(cx).pkg.rt_label.get(&r).cloned()).unwrap();
    assert!(label.0.starts_with("Node"), "{label:?}");
    click(cx, h, "st-runtimes");
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.kind.clone(), o.tab.clone()))), Some(("settings".into(), "runtimes".into())));
}

/// (0.9.1) Replace in Files: Preserve case (AB) keeps each match's case; a Regex with \n matches across lines, shown
/// at its first line with "+N lines", and Replace All replaces it.
#[gpui_kit::test]
fn replace_in_files_preserves_case_and_matches_across_lines(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("prescase", &[("a.php", "$user = new User(); // USER\n"), ("b.rs", "fn a() {\n    one();\n}\n")], &[]);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_overlay("text", window, cx); w.find_replace_mode(true, cx); })).unwrap();
    frame(cx, h);
    input(cx, h, "user");
    cx.update_window(h, |_, window, cx| { let m = ws.read(cx).overlay.as_ref().and_then(|o| o.sr.with.clone()).expect("the Replace box"); m.update(cx, |s, cx| { s.set_value("account", window, cx); s.focus(window, cx); }); }).unwrap();
    click(cx, h, "find-preserve");
    sx_wait(cx, h, &ws, "the matches", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && o.sr.hits.len() == 3));
    let news: Vec<String> = cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.hits.iter().filter_map(|h| h.new.clone()).collect());
    assert_eq!(news, vec!["account", "Account", "ACCOUNT"]);
    click(cx, h, "find-replace-all");
    sx_wait(cx, h, &ws, "replaced", |_, _| std::fs::read_to_string(format!("{root}/a.php")).is_ok_and(|t| t.contains("Account")));
    assert_eq!(std::fs::read_to_string(format!("{root}/a.php")).unwrap(), "$account = new Account(); // ACCOUNT\n");
    // across lines
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_overlay("text", window, cx); w.find_replace_mode(true, cx); })).unwrap();
    frame(cx, h);
    click(cx, h, "find-regex");
    input(cx, h, r"\{\n\s+");
    cx.update_window(h, |_, window, cx| { let m = ws.read(cx).overlay.as_ref().and_then(|o| o.sr.with.clone()).unwrap(); m.update(cx, |s, cx| s.set_value("{ ", window, cx)); }).unwrap();
    sx_wait(cx, h, &ws, "the match over two lines", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && o.sr.hits.len() == 1 && o.sr.hits[0].new.as_deref() == Some("{ ")));
    assert_eq!(cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.hits[0].end), Some([2, 5]));
    clear_probes(); frame(cx, h);
    assert!(drawn("sr-ml-1"), "the +1 line mark on its row");
    click(cx, h, "find-replace-all");
    sx_wait(cx, h, &ws, "replaced across lines", |_, _| std::fs::read_to_string(format!("{root}/b.rs")).is_ok_and(|t| t.starts_with("fn a() { one")));
    let _ = std::fs::remove_dir_all(&root);
}

/// 0.9.1 (plan phase 1 #13): Reformat Code on a project of another machine: the save goes there, that machine's
/// formatter runs there on its own path, and the editor shows the formatted text; this device never looks for, sets up
/// or runs a formatter (the formatter's log says where it ran; the device's own path is never taken).
#[gpui_kit::test]
fn reformat_on_a_remote_project_runs_on_its_machine(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("fmt-ui", "/usr/bin/false");
    let d = std::fs::canonicalize(&home.dir).unwrap().join("shop");
    std::fs::create_dir_all(d.join("src")).unwrap(); std::fs::create_dir_all(d.join("vendor/bin")).unwrap();
    let log = home.dir.join("pint-ran.log");
    std::fs::write(d.join("vendor/bin/pint"), format!("#!/bin/sh\necho \"$1\" >> \"{}\"\nprintf 'formatted there\\n' > \"$1\"\n", log.to_string_lossy())).unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(d.join("vendor/bin/pint"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(d.join("src/A.php"), "<?php\necho 1 ;\n").unwrap();
    let hp = d.to_string_lossy().to_string();
    let root = crate::core::remote::join(&home.id, &hp);
    let f = format!("{root}/src/A.php");
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({})); st["projects"][0]["root"] = json!(root);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&f, window, cx))).unwrap();
    wait_for(cx, h, "the file of the other machine", |cx| cx.read(|cx| ws.read(cx).editors.docs.contains_key(&f)));
    let es = cx.read(|cx| ws.read(cx).editors.docs[&f].state.clone());
    cx.update_window(h, |_, window, cx| es.update(cx, |s, cx| s.set_value("<?php\necho 2 ;\n", window, cx))).unwrap();
    let before = crate::ui::actions::LOCAL_FORMATS.with(|n| n.get());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("ReformatCode", window, cx))).unwrap();
    wait_for(cx, h, "formatted on the other machine", |_| std::fs::read_to_string(d.join("src/A.php")).is_ok_and(|t| t == "formatted there\n"));
    wait_for(cx, h, "the formatted text in the editor", |cx| ed(cx, &ws, &f) == "formatted there\n");
    let toast = cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()).unwrap_or_default());
    let ran = std::fs::read_to_string(&log).unwrap_or_default();
    let local = crate::ui::actions::LOCAL_FORMATS.with(|n| n.get()) - before;
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
    assert_eq!(ran.lines().collect::<Vec<_>>(), vec![format!("{hp}/src/A.php")], "the formatter ran once, there, on that machine's path");
    assert_eq!(local, 0, "no formatter looked for, set up or run on this device");
    assert!(toast.contains("Formatted with pint"), "{toast}");
}

/// 0.9.1: Call Hierarchy (⌃⌥H): the function at the cursor with who calls it (Incoming Calls, open at once), what it
/// calls (Outgoing Calls), a level opened by a tap on its triangle, and a tap on a caller goes to its call.
#[gpui_kit::test]
fn call_hierarchy_shows_callers_and_callees_and_goes_there(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text = "<?php\nfunction main() {\n  helper(1);\n}\nfunction helper($n) {\n  leaf();\n}\nfunction leaf() {}\n";
    let (mut st, root) = lsp_proj("calls", &[("a.php", text)]);
    let a = format!("{root}/a.php");
    // (opened once the stand-in is set: an editor opened before it has no server)
    let _ = &mut st;
    let (h, ws) = open(cx, st);
    let bin = with_fake_lsp(cx, &ws, "calls");
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a, window, cx))).unwrap();
    wait_for(cx, h, "the open file in the server", |_| crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/didOpen"));
    caret_to(cx, h, &ws, &a, text.find("helper($n)").unwrap() + 2);
    press(cx, h, "ctrl-alt-h");
    let names = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).lang.calls.as_ref().map(|c| c.rows.iter().map(|r| r.item["name"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>()).unwrap_or_default());
    wait_for(cx, h, "who calls helper", |cx| names(cx) == ["helper", "main"]);
    assert_eq!(cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.kind.clone())).as_deref(), Some("callhier"));
    assert!(drawn("ch-incoming") && drawn("ch-outgoing") && drawn("ch-row-1"), "the toggle and the rows, tappable");
    click(cx, h, "ch-outgoing");
    wait_for(cx, h, "what helper calls", |cx| names(cx) == ["helper", "leaf"]);
    click(cx, h, "ch-incoming");
    wait_for(cx, h, "the callers again", |cx| names(cx) == ["helper", "main"]);
    // main's own callers: none (a leaf), the tree stays
    click(cx, h, "ch-x-1");
    wait_for(cx, h, "main has no callers", |cx| cx.read(|cx| ws.read(cx).lang.calls.as_ref().is_some_and(|c| c.rows.get(1).is_some_and(|r| r.leaf))));
    // many callers: only the rows in view, and the arrow keys keep the chosen one in view (then as it was)
    let few = cx.read(|cx| ws.read(cx).lang.calls.as_ref().unwrap().rows.clone());
    cx.update(|cx| ws.update(cx, |w, cx| { let c = w.lang.calls.as_mut().unwrap(); let r = c.rows[1].clone(); c.rows.extend((0..200).map(|i| { let mut r = r.clone(); r.id = 9_000 + i; r })); w.overlay.as_mut().unwrap().sel = 0; cx.notify(); })); frame(cx, h);
    crate::uitests_lists::long(cx, h, "ch-list", "ch-row-", 202); crate::uitests_lists::keys(cx, h, "ch-list", "ch-row-", &|cx| cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sel));
    cx.update(|cx| ws.update(cx, |w, cx| { w.lang.calls.as_mut().unwrap().rows = few; cx.notify(); })); clear_probes(); frame(cx, h);
    // a tap on the caller: at its call of helper
    click(cx, h, "ch-row-1");
    let (line, over) = (caret_line(cx, &ws, &a), cx.read(|cx| ws.read(cx).overlay.is_some()));
    let _ = std::fs::remove_dir_all(&root); cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    assert_eq!((line, over), (2, false), "at `helper(1);` in main, the popup closed");
}

/// 0.9.1: inlay hints (Settings → Editor "Inlay hints", on by default): the editor asks the language helper once it
/// runs, the hints come at the editor's positions (parameter names before arguments, a type after a variable); Off:
/// none.
#[gpui_kit::test]
fn inlay_hints_come_from_the_helper_and_turn_off(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let text = "<?php\n$total = 5;\ngreet(42);\n";
    let (mut st, root) = lsp_proj("hints", &[("a.php", text)]);
    let a = format!("{root}/a.php");
    // (opened once the stand-in is set: an editor opened before it has no server)
    let _ = &mut st;
    let (h, ws) = open(cx, st);
    let bin = with_fake_lsp(cx, &ws, "hints");
    frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).saved.settings.inlay_hints), "on by default");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a, window, cx))).unwrap();
    // (the editor waits 100 ms after a change before it asks: the test clock moves)
    wait_for(cx, h, "the helper", |_| crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/didOpen"));
    let t0 = std::time::Instant::now();
    while !crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/inlayHint") {
        assert!(t0.elapsed() < std::time::Duration::from_secs(30), "the editor never asked for hints: {:?}", crate::core::lsp::fake::log(&bin).iter().map(|m| m["m"].clone()).collect::<Vec<_>>());
        cx.executor().advance_clock(std::time::Duration::from_millis(150)); wait_for(cx, h, "a frame", |_| true); std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let ask = |cx: &mut TestAppContext| -> Vec<(String, u32, u32)> {
        let out: std::rc::Rc<std::cell::RefCell<Option<Vec<lsp_types::InlayHint>>>> = Default::default();
        let o = out.clone(); let a2 = a.clone();
        cx.update_window(h, |_, window, cx| {
            let s = ws.read(cx).editors.docs[&a2].state.clone();
            let p = s.read(cx).lsp().inlay_hint_provider.clone().expect("a provider");
            let t = s.read(cx).text().clone();
            let task = p.inlay_hints(&t, 0..t.len(), window, cx);
            cx.spawn(async move |_| { *o.borrow_mut() = Some(task.await.unwrap_or_default()); }).detach();
        }).unwrap();
        wait_for(cx, h, "the hints", |_| out.borrow().is_some());
        let v = out.borrow().clone().unwrap();
        v.into_iter().map(|x| (match x.label { lsp_types::InlayHintLabel::String(s) => s, lsp_types::InlayHintLabel::LabelParts(p) => p.into_iter().map(|p| p.value).collect() }, x.position.line, x.position.character)).collect()
    };
    let got = ask(cx);
    assert!(got.contains(&(": int".to_string(), 1, 6)) && got.contains(&("n:".to_string(), 2, 6)), "{got:?}");
    // Settings → Languages & Tools has the switch; Off: none
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "lsp".into(); } })).unwrap();
    clear_probes(); frame(cx, h);
    assert!(drawn("set-ctl:Inlay hints"), "Settings → Languages & Tools → Inlay hints");
    cx.update(|cx| ws.update(cx, |w, cx| { w.saved.settings.inlay_hints = false; w.lang.hints_changed = true; w.overlay = None; cx.notify(); }));
    frame(cx, h);
    let off = ask(cx);
    let _ = std::fs::remove_dir_all(&root); cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    assert!(off.is_empty(), "Off: no hints ({off:?})");
}

/// 0.9.1: a helper being set up can be cancelled by a tap: Cancel in the status bar (and in the helpers' menu).
#[gpui_kit::test]
fn a_helpers_setup_has_a_cancel_button(cx: &mut TestAppContext) {
    let (mut st, root) = lsp_proj("cancel", &[("a.php", "<?php\n")]);
    let a = format!("{root}/a.php");
    st["projects"][0]["tabs"] = json!([{"path": a}]); st["projects"][0]["active"] = json!(a);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(&a, window, cx); w.lsp_status.insert(format!("{root}::php"), ("Intelephense".into(), crate::core::lsp::Status::Installing("Installing Intelephense with npm…".into()))); })).unwrap();
    clear_probes(); frame(cx, h);
    assert!(drawn("st-lsp-cancel"), "Cancel beside the status bar's helper while it is set up");
    click(cx, h, "st-lsp");
    clear_probes(); frame(cx, h);
    assert!(drawn("lh-cancel"), "and in the helpers' menu");
    click(cx, h, "lh-cancel");
    let toast = cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()).unwrap_or_default());
    let cancelled = cx.read(|cx| ws.read(cx).lsp.was_cancelled(&root, "php"));
    let _ = std::fs::remove_dir_all(&root);
    assert!(cancelled && toast.starts_with("Cancelled the set-up of PHPantom"), "{toast}");
}

/// 0.9.1: the project's Node changes (Settings → Runtimes, or Claude's tern_runtimes) while a helper that runs on it
/// runs: "Restart Intelephense to use Node 22?" with Restart / Later; Restart starts it again (with the new one).
#[gpui_kit::test]
fn a_runtime_change_offers_to_restart_the_helper(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mut st, root) = lsp_proj("rtchange", &[("a.php", "<?php\nfunction greet() {}\n")]);
    let a = format!("{root}/a.php");
    let node = std::path::Path::new(&root).join(".node22/bin"); std::fs::create_dir_all(&node).unwrap();
    std::fs::write(node.join("node"), "#!/bin/sh\necho v22.3.0\n").unwrap();
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(node.join("node"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let _ = &mut st;
    let (h, ws) = open(cx, st);
    let bin = with_fake_lsp(cx, &ws, "rtchange");
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&a, window, cx))).unwrap();
    wait_for(cx, h, "the helper", |_| crate::core::lsp::fake::log(&bin).iter().any(|m| m["m"] == "textDocument/didOpen"));
    let key = format!("{root}::php");
    // (the stand-in has no runtime of its own: as if it were an engine that runs on Node, started on the one found automatically)
    crate::core::lsp_recipes::set_in_use(&root, "php", Some("intelephense")); cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_key(&key))); cx.update_window(h, |_, _, cx| ws.update(cx, |w, cx| { let st = w.editors.docs.get(&a).unwrap().state.clone(); w.attach_lsp(&a, &st, cx); })).unwrap();
    wait_for(cx, h, "the engine by its name", |_| crate::core::lsp::fake::log(&bin).iter().filter(|m| m["m"] == "initialize").count() == 2);
    cx.update(|cx| ws.update(cx, |w, _| { w.lsp.started_rt.lock().unwrap().insert(key.clone(), ("node".into(), None)); }));
    crate::core::runtimes::set_any(&root, "node", Some(&node.join("node").to_string_lossy())).unwrap();
    wait_for(cx, h, "the offer to restart", |cx| { clear_probes(); frame(cx, h); drawn("lh-restart") });
    let ask = cx.read(|cx| ws.read(cx).lang.rt_ask.first().map(|c| format!("Restart {} to use {}?", c.label, c.runtime)));
    assert_eq!(ask.as_deref(), Some("Restart Intelephense to use Node 22?"));
    click(cx, h, "lh-restart-go");
    wait_for(cx, h, "started again", |_| crate::core::lsp::fake::log(&bin).iter().filter(|m| m["m"] == "initialize").count() == 3);
    clear_probes(); frame(cx, h);
    let still = drawn("lh-restart");
    crate::core::runtimes::set(&root, "node", None).unwrap();
    let _ = std::fs::remove_dir_all(&root); cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    assert!(!still, "asked once");
}

// ---------------------------------------------------------------- (0.9.1) downloads and dragging out of the window

/// Drag a tree row or a tab (found by a probe; `dx` from its left edge) past the window's left edge.
fn drag_out(cx: &mut TestAppContext, h: AnyWindowHandle, probe_name: &str, dx: f32) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    frame(cx, h);
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().get(probe_name).copied()).unwrap_or_else(|| panic!("{probe_name} not drawn"));
    let at = point(b.origin.x + px(dx), b.origin.y + b.size.height / 2.);
    let d = fake_desk(cx);
    let dp = |p: gpui_kit::Point<gpui_kit::Pixels>| crate::ui::desk::dpt(f32::from(p.x), f32::from(p.y));
    let ev = |cx: &mut TestAppContext, e: PlatformInput| { cx.update_window(h, |_, window, cx| { window.dispatch_event(e, cx); }).unwrap(); };
    d.press(dp(at));
    ev(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    d.point(dp(point(at.x + px(12.), at.y + px(3.))));
    ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: point(at.x + px(12.), at.y + px(3.)), pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }));
    frame(cx, h);
    d.point(dp(point(px(-4.), at.y)));
    ev(cx, PlatformInput::MouseMove(MouseMoveEvent { position: point(px(-4.), at.y), pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }));
    d.release();
    ev(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(px(-4.), at.y), modifiers: Modifiers::default(), click_count: 1 }));
    frame(cx, h);
}
fn started_with(path: &str) -> Option<crate::ui::dragout::Out> {
    crate::ui::dragout::STARTED.lock().unwrap().iter().rev().find(|o| match o { crate::ui::dragout::Out::Files(v) => v.iter().any(|p| p == path), crate::ui::dragout::Out::Promises(v) => v.iter().any(|p| p.src == path) }).cloned()
}

/// Bug (0.9.1): a row dragged toward Finder stopped at the window's edge. Past the edge it is a macOS drag of the files
/// (one row, several selected rows, a tab); dropped back on the tree it still moves the rows; Finder moving them (⌘)
/// lets the tree and tabs go.
#[gpui_kit::test]
fn rows_and_tabs_dragged_out_of_the_window_become_a_finder_drag(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (st, root) = files_state("dragout");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let (notes, app, src) = (format!("{root}/notes.txt"), format!("{root}/src/app.ts"), format!("{root}/src"));
    // one row (selected: its ⋯ shows where the row is)
    cx.update(|cx| ws.update(cx, |w, cx| { w.files.sel = vec![notes.clone()]; cx.notify(); }));
    drag_out(cx, h, &format!("t:more:{notes}"), -60.);
    assert_eq!(started_with(&notes), Some(crate::ui::dragout::Out::Files(vec![notes.clone()])), "a drag of the file for Finder");
    assert!(cx.read(|cx| !cx.has_active_drag()), "Tern's own drag ended (no ghost left behind)");
    // dropped back on the tree (it comes as files from the Mac): a move into the folder, as before
    assert!(crate::ui::dragout::is_own(&[notes.clone()]));
    cx.update(|cx| ws.update(cx, |w, cx| w.files_drop(vec![notes.clone()], &src, cx)));
    wait_for(cx, h, "moved inside the tree", |_| std::path::Path::new(&format!("{src}/notes.txt")).exists() && !std::path::Path::new(&notes).exists());
    crate::ui::dragout::ended(false);
    assert!(!crate::ui::dragout::is_own(&[format!("{src}/notes.txt")]), "the drag is over");
    // several selected rows go together
    let moved = format!("{src}/notes.txt");
    cx.update(|cx| ws.update(cx, |w, cx| { w.files.sel = vec![src.clone(), moved.clone()]; cx.notify(); }));
    drag_out(cx, h, &format!("t:more:{src}"), -60.);
    assert_eq!(started_with(&src), Some(crate::ui::dragout::Out::Files(vec![src.clone(), moved.clone()])));
    crate::ui::dragout::ended(false);
    // (0.12.0, the owner's decision) a file tab dragged out of its bar is a tab like every other: it becomes a window of
    // its own (uitests_wins.rs); it is no longer a Finder drag. The tree's rows above still are.
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&app, window, cx))).unwrap();
    frame(cx, h);
    drag_out(cx, h, &format!("tab:{app}"), 20.);
    assert_eq!(started_with(&app), None, "a tab is not a Finder drag");
    assert_eq!(cx.read(|cx| ws.read(cx).wins.holder("file", &app).is_some()), true, "the tab is a window of its own");
    // Finder moved a file (⌘): the tree lets it go, and its tab (in its window) closes
    std::fs::create_dir_all(format!("{root}-finder")).unwrap(); std::fs::rename(&app, format!("{root}-finder/app.ts")).unwrap();
    crate::ui::dragout::ended(true);
    let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(format!("{root}-finder"));
}

/// Bug (0.9.1): "Download to this Mac" put files in ~/Downloads without saying so or letting you choose. Now: the
/// folder of Settings → Files, never over a file there, a message with Show in Finder and Open; Download to… asks;
/// the tree's menu and Find Action have both; a folder comes whole; Finder's promise of a dragged remote file too.
#[gpui_kit::test]
fn downloads_go_where_settings_say_never_overwrite_and_say_where(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("dl-ui", "/usr/bin/false");
    let proj = home.dir.join("proj"); std::fs::create_dir_all(proj.join("assets/sub")).unwrap();
    std::fs::write(proj.join("song.mp3"), "ID3 new").unwrap(); std::fs::write(proj.join("notes.txt"), "n").unwrap();
    std::fs::write(proj.join("assets/a.txt"), "a").unwrap(); std::fs::write(proj.join("assets/sub/b.bin"), [0u8, 1, 2, 255]).unwrap();
    let dl = std::env::temp_dir().join(format!("tern-dl-ui-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dl); std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("song.mp3"), "old").unwrap();
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!(crate::core::remote::join(&home.id, &proj.to_string_lossy())); st["layout"]["claudeOpen"] = json!(false);
    st["settings"]["downloadDir"] = json!(dl.to_string_lossy());
    let (h, ws) = open(cx, st);
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    let names = |cx: &mut TestAppContext| cx.read(|cx| { let w = ws.read(cx); let p = w.project().unwrap(); crate::ui::tree::rows(&w.tree, &p.root, &p.expanded).into_iter().map(|r| r.name).collect::<Vec<_>>() });
    wait_for(cx, h, "the other machine's files in the tree", |cx| names(cx).contains(&"song.mp3".to_string()));
    // the card of a file that is not text: both buttons
    let song = format!("{root}/song.mp3");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&song, window, cx))).unwrap();
    wait_for(cx, h, "the song's card", |_| drawn("fv-download") && drawn("fv-downloadto"));
    click(cx, h, "fv-download");
    wait_for(cx, h, "the song downloaded beside the old one", |_| std::fs::read_to_string(dl.join("song (2).mp3")).is_ok_and(|s| s == "ID3 new"));
    assert_eq!(std::fs::read_to_string(dl.join("song.mp3")).unwrap(), "old", "never over a file there");
    let shown = crate::core::downloads::shown(&dl.to_string_lossy());
    wait_for(cx, h, "the message says where", |cx| cx.read(|cx| ws.read(cx).toast.as_ref().map(|t| t.to_string())) == Some(format!("Downloaded to {shown}: song (2).mp3")));
    assert!(drawn("toast-reveal") && drawn("toast-open") && !drawn("toast-undo"), "Show in Finder and Open, no Undo");
    crate::ui::viewer::RAN.lock().unwrap().clear();
    click(cx, h, "toast-reveal");
    for _ in 0..50 { if !crate::ui::viewer::RAN.lock().unwrap().is_empty() { break } cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(20)); }
    assert_eq!(crate::ui::viewer::RAN.lock().unwrap().clone(), vec![format!("open -R {}", dl.join("song (2).mp3").display())], "shown in Finder");
    // the tree's menu of a remote folder: Download to This Mac and Download to…; Download to… asks for a folder
    let assets = format!("{root}/assets");
    cx.update(|cx| ws.update(cx, |w, cx| { w.files.sel = vec![assets.clone()]; w.files.menu = Some((vec![assets.clone()], point(px(40.), px(120.)))); cx.notify(); }));
    frame(cx, h);
    assert!(drawn("fm-download") && drawn("fm-downloadto") && !drawn("fm-reveal"), "download items for another machine's files");
    click(cx, h, "fm-downloadto");
    let other = dl.join("picked"); std::fs::create_dir_all(&other).unwrap();
    let o2 = other.clone();
    cx.simulate_path_prompt_response(move |opts| { assert!(opts.directories && !opts.files, "a folder picker"); Some(vec![o2]) });
    wait_for(cx, h, "the folder downloaded whole", |_| std::fs::read(other.join("assets/sub/b.bin")).is_ok_and(|b| b == vec![0u8, 1, 2, 255]));
    assert_eq!(std::fs::read_to_string(other.join("assets/a.txt")).unwrap(), "a");
    // Find Action: Download to This Mac, for the selected rows
    let notes = format!("{root}/notes.txt");
    assert!(cx.read(|cx| ws.read(cx).keymap.iter().any(|a| a.id == "Tern.DownloadToMac" && a.title == "Download Here")) && cx.read(|cx| ws.read(cx).keymap.iter().any(|a| a.id == "Tern.DownloadTo")));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.files.sel = vec![notes.clone()]; w.run_keymap_action("Tern.DownloadToMac", window, cx); })).unwrap();
    wait_for(cx, h, "notes downloaded", |_| dl.join("notes.txt").exists());
    // "Ask where to save each download": the button asks for a name now
    cx.update(|cx| ws.update(cx, |w, cx| { w.saved.settings.download_ask = true; w.files.sel.clear(); cx.notify(); }));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&song, window, cx))).unwrap();
    click(cx, h, "fv-download");
    assert!(cx.did_prompt_for_new_path(), "asked where");
    let chosen = dl.join("chosen.mp3"); let c2 = chosen.clone();
    cx.simulate_new_path_selection(move |_| Some(c2));
    wait_for(cx, h, "saved where chosen", |_| std::fs::read_to_string(&chosen).is_ok_and(|s| s == "ID3 new"));
    // a remote row dragged out of the window: a promise; Finder names the place and the file comes there
    cx.update(|cx| ws.update(cx, |w, cx| { w.files.sel = vec![notes.clone()]; cx.notify(); }));
    drag_out(cx, h, &format!("t:more:{notes}"), -60.);
    match started_with(&notes) { Some(crate::ui::dragout::Out::Promises(p)) => assert_eq!((p[0].name.as_str(), p[0].uti), ("notes.txt", "public.data")), o => panic!("a file promise: {o:?}") }
    let finder = dl.join("Desktop"); std::fs::create_dir_all(&finder).unwrap();
    let (n2, f2) = (notes.clone(), finder.join("notes.txt"));
    std::thread::spawn(move || { let _ = crate::ui::dragout::fulfil(&n2, &f2); });
    wait_for(cx, h, "the promised file in Finder's folder, and the message", |cx| finder.join("notes.txt").exists() && cx.read(|cx| ws.read(cx).toast.as_ref().is_some_and(|t| t.contains("Downloaded to") && t.contains("notes.txt"))));
    crate::ui::dragout::ended(false);
    let _ = std::fs::remove_dir_all(&dl); let _ = std::fs::remove_dir_all(&home.dir);
}

/// Settings → Files: where downloads go (Change… is the macOS folder picker; Use Downloads goes back) and the ask switch.
#[gpui_kit::test]
fn settings_files_choose_where_downloads_go(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    click(cx, h, "set-tab-files");
    assert!(drawn("set-ctl:Downloads go to") && drawn("set-ctl:Ask where to save each download") && drawn("dl-dir") && !drawn("dl-reset"), "the two rows");
    click(cx, h, "dl-change");
    let d = std::env::temp_dir().join(format!("tern-dl-set-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
    let d2 = d.clone();
    cx.simulate_path_prompt_response(move |o| { assert!(o.directories && !o.files && !o.multiple); Some(vec![d2]) });
    frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.download_dir.clone()), d.to_string_lossy());
    assert_eq!(cx.read(|cx| ws.read(cx).download_dir()), d.to_string_lossy().trim_end_matches('/'));
    click(cx, h, "dl-reset");
    assert_eq!(cx.read(|cx| ws.read(cx).download_dir()), crate::core::downloads::default_dir(), "back to Downloads");
    assert!(!cx.read(|cx| ws.read(cx).saved.settings.download_ask));
    // "On" is the switch's first half
    let b = crate::ui::kit::PROBES.with(|p| p.borrow().get("set-ctl:Ask where to save each download").copied()).unwrap();
    let c = point(b.origin.x + px(16.), b.origin.y + b.size.height / 2.);
    cx.update_window(h, |_, window, cx| window.hand_drag(c, c, cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).saved.settings.download_ask));
    let _ = std::fs::remove_dir_all(&d);
}

// ---------------------------------------------------------------------------------------------------- 0.9.1 editor actions (ui/editx.rs)
/// A project of its own with these files, the first one open, the keys of `preset`.
pub(crate) fn ex_open(cx: &mut TestAppContext, name: &str, files: &[(&str, &str)], preset: &str) -> (AnyWindowHandle, Entity<Workspace>, String) {
    let root = std::env::temp_dir().join(format!("tern-uitest-ex-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
    for (f, t) in files { let p = root.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
    let r = root.to_string_lossy().to_string(); let first = format!("{r}/{}", files[0].0);
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(r); st["projects"][0]["tabs"] = json!([{"path": first}]); st["projects"][0]["active"] = json!(first);
    st["settings"]["keymapPreset"] = json!(preset);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&first].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(0..0, cx); }); }).unwrap();
    frame(cx, h);
    (h, ws, r)
}
fn ex_key(cx: &mut TestAppContext, ws: &Entity<Workspace>, id: &str) -> String { cx.read(|cx| ws.read(cx).keymap.iter().find(|a| a.id == id).and_then(|a| a.keys.first().cloned()).and_then(|k| crate::core::keymap::to_gpui(&k)).unwrap_or_else(|| panic!("{id} has a key"))) }
fn ex_goto(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, path: &str, sel: std::ops::Range<usize>) {
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_file(path, window, cx); let s = w.editors.docs[path].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(sel, cx); }); })).unwrap(); frame(cx, h);
}
fn ex_active(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<String> { cx.read(|cx| ws.read(cx).project().and_then(|p| p.active.clone())) }
fn ex_mods(cx: &mut TestAppContext, h: AnyWindowHandle, control: bool, shift: bool) { cx.update_window(h, |_, window, cx| { window.dispatch_event(gpui_kit::PlatformInput::ModifiersChanged(gpui_kit::ModifiersChangedEvent { modifiers: gpui_kit::Modifiers { control, shift, ..Default::default() }, capslock: Default::default() }), cx); }).unwrap(); frame(cx, h); }
fn ex_act(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, id: &str) { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action(id, window, cx))).unwrap(); frame(cx, h); }

/// ⌘W then ⌘⇧T (VS Code keys): the tab comes back with its cursor where it was; nothing left: said.
#[gpui_kit::test]
fn reopen_closed_tab_brings_it_back_with_its_cursor(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "reopen", &[("a.ts", "line one\nline two\n"), ("b.ts", "b\n")], "vscode");
    let (a, b) = (format!("{r}/a.ts"), format!("{r}/b.ts"));
    ex_goto(cx, h, &ws, &b, 0..0); ex_goto(cx, h, &ws, &a, 12..12);
    press(cx, h, "cmd-w");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>()), vec![b.clone()]);
    // (in the app the menu bar takes a key while nothing has the keyboard; here the next tab's editor has it)
    ex_goto(cx, h, &ws, &b, 0..0);
    press(cx, h, "cmd-shift-t");
    assert_eq!(ex_active(cx, &ws), Some(a.clone()), "reopened");
    assert_eq!(cx.read(|cx| ws.read(cx).editors.docs[&a].state.read(cx).cursor()), 12, "its cursor where it was");
    press(cx, h, "cmd-shift-t");
    assert_eq!(cx.read(|cx| ws.read(cx).toast.as_ref().map(|t| t.to_string())), Some("No closed tab to reopen".into()));
    let _ = std::fs::remove_dir_all(&r);
}

/// ⌃Tab (held ⌃, Tab again, let go) opens the recently used tabs in order; ⌃⇧Tab goes backwards; from the menu the
/// list is tapped. Recent Locations lists where Back / Forward goes.
#[gpui_kit::test]
fn ctrl_tab_switches_tabs_in_recently_used_order(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "switch", &[("a.ts", "a\n"), ("b.ts", "b\n"), ("c.ts", "c\n")], "classic");
    let (a, b, c) = (format!("{r}/a.ts"), format!("{r}/b.ts"), format!("{r}/c.ts"));
    ex_goto(cx, h, &ws, &b, 0..0); ex_goto(cx, h, &ws, &c, 0..0);
    ex_mods(cx, h, true, false); press(cx, h, "ctrl-tab");
    assert!(drawn("pick:switcher"), "the switcher shows");
    assert_eq!(cx.read(|cx| ws.read(cx).editx.pick.as_ref().map(|p| (p.rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), p.sel))), Some((vec![c.clone(), b.clone(), a.clone()], 1)), "recently used first, the previous one chosen");
    press(cx, h, "ctrl-tab");
    ex_mods(cx, h, false, false);
    assert_eq!(ex_active(cx, &ws), Some(a.clone()), "letting ⌃ go opens it"); assert!(cx.read(|cx| ws.read(cx).editx.pick.is_none()));
    // ⌃⇧Tab: the least recently used
    ex_mods(cx, h, true, true); press(cx, h, "ctrl-shift-tab"); ex_mods(cx, h, false, false);
    assert_eq!(ex_active(cx, &ws), Some(b.clone()), "⌃⇧Tab goes backwards (order a, c, b)");
    // from the Go menu (no ⌃ held): a list to tap
    ex_act(cx, h, &ws, "Switcher"); ex_mods(cx, h, false, false);
    assert!(drawn("pick:switcher"), "stays open without ⌃");
    click(cx, h, "pick-1");
    assert_eq!(ex_active(cx, &ws), Some(a.clone()));
    // Recent Locations: the places of Back / Forward with their files
    ex_act(cx, h, &ws, "RecentLocations");
    let rows = cx.read(|cx| ws.read(cx).editx.pick.as_ref().filter(|p| p.kind == "locations").map(|p| p.rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>())).expect("Recent Locations shows");
    assert!(rows.contains(&b) && rows.contains(&c) && rows.len() >= 3, "{rows:?}");
    press(cx, h, "escape"); assert!(cx.read(|cx| ws.read(cx).editx.pick.is_none()), "Esc closes");
    let _ = std::fs::remove_dir_all(&r);
}

/// Comment with Block Comment (⌘⌥/ in Tern classic and JetBrains, ⇧⌥A in VS Code) with each language's delimiters.
#[gpui_kit::test]
fn block_comment_uses_each_languages_delimiters(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "block", &[("a.ts", "let a = 1;\n"), ("i.html", "<p>hi</p>\n"), ("v.blade.php", "{{ $name }}\n"), ("m.py", "x = 1\n"), ("s.sh", "echo hi\n")], "classic");
    let k = ex_key(cx, &ws, "CommentByBlockComment"); assert_eq!(k, "cmd-alt-/");
    let text = |cx: &mut TestAppContext, p: &str| cx.read(|cx| ws.read(cx).editors.docs[p].state.read(cx).value().to_string());
    for (f, sel, want) in [("a.ts", 4..5, "let /* a */ = 1;\n"), ("i.html", 0..9, "<!-- <p>hi</p> -->\n"), ("v.blade.php", 0..11, "{{-- {{ $name }} --}}\n"), ("m.py", 0..5, "\"\"\"x = 1\"\"\"\n")] {
        let p = format!("{r}/{f}"); ex_goto(cx, h, &ws, &p, sel); press(cx, h, &k);
        assert_eq!(text(cx, &p), want, "{f}");
        press(cx, h, &k); assert_eq!(text(cx, &p), std::fs::read_to_string(&p).unwrap(), "{f}: again takes it away");
    }
    // no selection: the cursor's line; a language without block comments says so
    let p = format!("{r}/a.ts"); ex_goto(cx, h, &ws, &p, 2..2); press(cx, h, &k); assert_eq!(text(cx, &p), "/* let a = 1; */\n");
    let p = format!("{r}/s.sh"); ex_goto(cx, h, &ws, &p, 0..4); press(cx, h, &k); assert_eq!(text(cx, &p), "echo hi\n");
    assert!(cx.read(|cx| ws.read(cx).toast.as_ref().is_some_and(|t| t.contains("no block comments"))));
    // the VS Code preset's key
    cx.update(|cx| ws.update(cx, |w, cx| w.set_preset("vscode", cx))); frame(cx, h);
    assert_eq!(ex_key(cx, &ws, "CommentByBlockComment"), "alt-shift-a");
    let _ = std::fs::remove_dir_all(&r);
}

/// Select All Occurrences (⌘⌃G / VS Code ⌘⇧L), Add Cursors to Line Ends (⌥⇧G / ⇧⌥I), and the case / sort / transpose
/// commands of Find Action.
#[gpui_kit::test]
fn select_all_occurrences_and_cursors_at_line_ends(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "occ", &[("a.ts", "let a = 1;\nlet b = 2;\nlet c = 3;\nletter;\n")], "classic");
    let p = format!("{r}/a.ts");
    let sels = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.docs[&p].state.read(cx).selections().into_iter().map(|s| s.0).collect::<Vec<_>>());
    ex_goto(cx, h, &ws, &p, 1..1);
    let k = ex_key(cx, &ws, "SelectAllOccurrences"); assert_eq!(k, "ctrl-cmd-g"); press(cx, h, &k);
    assert_eq!(sels(cx), vec![0..3, 11..14, 22..25], "every `let` as a word (not `letter`)");
    ex_goto(cx, h, &ws, &p, 0..25);
    let k = ex_key(cx, &ws, "EditorAddCaretPerSelectedLine"); assert_eq!(k, "alt-shift-g"); press(cx, h, &k);
    assert_eq!(sels(cx), vec![10..10, 21..21, 32..32], "a cursor at the end of each selected line");
    // case, sort, transpose
    let text = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).editors.docs[&p].state.read(cx).value().to_string());
    ex_goto(cx, h, &ws, &p, 0..3); let k = ex_key(cx, &ws, "EditorToggleCase"); press(cx, h, &k); assert!(text(cx).starts_with("LET a"));
    ex_act(cx, h, &ws, "Tern.Lowercase"); assert!(text(cx).starts_with("let a"));
    ex_act(cx, h, &ws, "Tern.TitleCase"); assert!(text(cx).starts_with("Let a"));
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&p].state.clone(); s.update(cx, |x, cx| { x.set_selected_range(0..x.text().len(), cx); x.replace("pear\nApple\nbanana\n", window, cx); }); }).unwrap();
    ex_goto(cx, h, &ws, &p, 0..0); ex_act(cx, h, &ws, "Tern.SortLines"); assert_eq!(text(cx), "Apple\nbanana\npear\n", "no selection: the whole file");
    ex_goto(cx, h, &ws, &p, 1..1); ex_act(cx, h, &ws, "Tern.Transpose"); assert!(text(cx).starts_with("pAple"), "{}", text(cx));
    let _ = std::fs::remove_dir_all(&r);
}

/// Split Right (VS Code ⌘\): two groups with their own tabs; a tap on the other group's tab works there; Move Tab to
/// Other Group; Close Group (⌘K W) keeps every tab; the split is kept with the project.
#[gpui_kit::test]
fn split_editor_into_groups_and_back(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "split", &[("a.ts", "a\n"), ("b.ts", "b\n"), ("c.ts", "c\n")], "vscode");
    let (a, b, c) = (format!("{r}/a.ts"), format!("{r}/b.ts"), format!("{r}/c.ts"));
    ex_goto(cx, h, &ws, &b, 0..0);
    press(cx, h, "cmd-\\");
    let split = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).project().unwrap().editor_split.clone());
    let sp = split(cx).expect("split"); assert_eq!((sp.groups.len(), sp.focus), (2, 1)); assert_eq!(sp.groups[0].tabs, vec![a.clone()]);
    assert_eq!(ex_active(cx, &ws), Some(b.clone()), "the new group shows the file");
    frame(cx, h); assert!(drawn("egroup-0") && drawn("egroup-1"), "two groups side by side");
    // a file opened now goes to the group with the keyboard
    ex_goto(cx, h, &ws, &c, 0..0);
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>()), vec![b.clone(), c.clone()]);
    // a tap on the first group's tab: that group takes the keyboard
    click(cx, h, &format!("tab:{a}"));
    assert_eq!(split(cx).unwrap().focus, 0); assert_eq!(ex_active(cx, &ws), Some(a.clone()));
    // Move Tab to Other Group: a was the first group's only tab, so the split ends with every tab in one group
    press(cx, h, "ctrl-cmd-right");
    assert!(split(cx).is_none(), "one group left: no split");
    let mut tabs = cx.read(|cx| ws.read(cx).project().unwrap().tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>()); tabs.sort(); assert_eq!(tabs, vec![a.clone(), b.clone(), c.clone()]);
    // Split Down from the View menu, then Close Group (⌘K W)
    ex_act(cx, h, &ws, "SplitHorizontally"); assert!(split(cx).is_some_and(|s| s.down));
    press(cx, h, "cmd-k"); press(cx, h, "w");
    assert!(split(cx).is_none(), "Close Group"); assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().tabs.len()), 3, "no tab lost");
    let _ = std::fs::remove_dir_all(&r);
}

/// Hide All Panels (⌃⌥Z / ⌘⇧F12): only the editor; Esc, the same key or "Show Panels" brings them back.
#[gpui_kit::test]
fn zen_hides_every_panel_and_esc_brings_them_back(cx: &mut TestAppContext) {
    let (h, ws, _r) = ex_open(cx, "zen", &[("a.ts", "a\n")], "classic");
    let panels = |cx: &mut TestAppContext| cx.read(|cx| { let w = ws.read(cx); (w.saved.show_tree, w.show_claude, w.show_term) });
    assert_eq!(panels(cx), (true, true, false));
    let k = ex_key(cx, &ws, "HideAllWindows"); press(cx, h, &k);
    assert_eq!(panels(cx), (false, false, false)); crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(drawn("zen-off") && !drawn("rail-project"), "the editor only, with a button to come back");
    press(cx, h, "escape");
    assert_eq!(panels(cx), (true, true, false), "Esc: as before"); crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); assert!(drawn("rail-project") && !drawn("zen-off"));
    press(cx, h, &k); click(cx, h, "zen-off"); assert_eq!(panels(cx), (true, true, false), "the button");
    press(cx, h, &k); press(cx, h, &k); assert_eq!(panels(cx), (true, true, false), "the same key");
}

/// Go to Test (⌘⇧T in JetBrains and Tern classic): the test by its name and mirrored folder, and back; none: said.
#[gpui_kit::test]
fn go_to_test_and_back(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "gotest", &[("app/Models/User.php", "<?php class User {}\n"), ("tests/Unit/Models/UserTest.php", "<?php class UserTest {}\n"), ("src/lonely.ts", "x\n")], "jetbrains");
    let k = ex_key(cx, &ws, "GotoTest"); assert_eq!(k, "cmd-shift-t");
    press(cx, h, &k); frame(cx, h);
    assert_eq!(ex_active(cx, &ws), Some(format!("{r}/tests/Unit/Models/UserTest.php")), "to the test");
    press(cx, h, &k); frame(cx, h);
    assert_eq!(ex_active(cx, &ws), Some(format!("{r}/app/Models/User.php")), "and back");
    ex_goto(cx, h, &ws, &format!("{r}/src/lonely.ts"), 0..0); press(cx, h, &k); frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).toast.as_ref().map(|t| t.to_string())), Some("No test found for lonely.ts".into()));
    let _ = std::fs::remove_dir_all(&r);
}

/// Bookmarks: Toggle Bookmark (⌃⌥M / F3) marks the line in the gutter, the mark follows edits, Show Bookmarks lists
/// them (⏎ goes there, ✕ removes), and they are kept with the project.
#[gpui_kit::test]
fn bookmarks_mark_lines_follow_edits_and_are_listed(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "bm", &[("a.ts", "one\ntwo\nthree\n")], "jetbrains");
    let p = format!("{r}/a.ts");
    ex_goto(cx, h, &ws, &p, 5..5);
    let k = ex_key(cx, &ws, "ToggleBookmark"); assert_eq!(k, "f3"); let alias = cx.read(|cx| ws.read(cx).keymap.iter().find(|a| a.id == "ToggleBookmark").unwrap().keys[1].clone()); assert_eq!(alias, "ctrl+alt+m");
    press(cx, h, "ctrl-alt-m");
    let saved = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).project().unwrap().bookmarks.iter().map(|b| (b.path.clone(), b.line)).collect::<Vec<_>>());
    assert_eq!(saved(cx), vec![(p.clone(), 2)]);
    assert_eq!(cx.read(|cx| ws.read(cx).bm_marked_lines(&p, cx)), vec![2], "a mark in the gutter");
    // a line typed above it: the bookmark moves down with its line
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&p].state.clone(); s.update(cx, |x, cx| { x.set_selected_range(0..0, cx); x.replace("zero\n", window, cx); }); }).unwrap();
    frame(cx, h); frame(cx, h);
    assert_eq!(saved(cx), vec![(p.clone(), 3)], "follows the edit");
    // Show Bookmarks, Enter goes there
    let k2 = ex_key(cx, &ws, "ShowBookmarks"); assert_eq!(k2, "cmd-f3");
    press(cx, h, "ctrl-alt-shift-m"); frame(cx, h);
    assert!(drawn("pick:bookmarks") && drawn("pick-0"));
    assert_eq!(cx.read(|cx| ws.read(cx).editx.pick.as_ref().map(|p| p.rows[0].text.clone())), Some("two".into()), "with its line's text");
    press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).editors.docs[&p].state.read(cx).cursor_position().line), 2);
    // ✕ in the list removes it
    press(cx, h, "ctrl-alt-shift-m"); frame(cx, h); click(cx, h, "pick-x-0");
    assert!(saved(cx).is_empty()); assert!(cx.read(|cx| ws.read(cx).bm_marked_lines(&p, cx)).is_empty());
    let _ = std::fs::remove_dir_all(&r);
}

/// Peek Definition (JetBrains ⌥Space, VS Code ⌥F12): the definition's lines in a popup (Tern's symbol reader without a
/// language server), Enter opens it.
#[gpui_kit::test]
fn peek_definition_shows_the_lines_and_enter_opens(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "peek", &[("use.ts", "computeTotal(1);\n"), ("lib.ts", "// totals\nexport function computeTotal(a: number) {\n  return a;\n}\n")], "jetbrains");
    ex_goto(cx, h, &ws, &format!("{r}/use.ts"), 3..3);
    press(cx, h, "alt-space"); frame(cx, h); frame(cx, h);
    assert!(drawn("peek"), "the popup shows");
    let pk = cx.read(|cx| ws.read(cx).editx.peek.as_ref().map(|p| (p.path.clone(), p.line, p.lines.join("\n")))).unwrap();
    assert_eq!(pk.0, format!("{r}/lib.ts")); assert_eq!(pk.1, 1); assert!(pk.2.contains("return a;"), "{}", pk.2);
    press(cx, h, "enter");
    assert_eq!(ex_active(cx, &ws), Some(format!("{r}/lib.ts"))); assert!(cx.read(|cx| ws.read(cx).editx.peek.is_none()));
    let _ = std::fs::remove_dir_all(&r);
}

/// Every 0.9.1 editor action is in a menu (by touch, with the preset's key), not only behind a key.
#[gpui_kit::test]
fn the_new_editor_actions_are_in_the_menus(_cx: &mut TestAppContext) {
    fn walk(items: &[gpui_kit::MenuItem], out: &mut Vec<String>) { for i in items { match i { gpui_kit::MenuItem::Action { name, .. } => out.push(name.to_string()), gpui_kit::MenuItem::Submenu(s) => walk(&s.items, out), _ => {} } } }
    let mut names = vec![]; for m in crate::app::menus() { walk(&m.items, &mut names); }
    for x in ["Reopen Closed Tab", "Switcher (recently used tabs)…", "Recent Locations…", "Split Right", "Split Down", "Move Tab to Other Group", "Close Group", "Comment with Block Comment", "Select All Occurrences",
        "Add Cursors to Line Ends", "Organize Imports", "Peek Definition", "Toggle Case", "Transform to Uppercase", "Transform to Lowercase", "Transform to Title Case", "Sort Lines", "Transpose", "Hide All Panels (zen)", "Go to Test", "Toggle Bookmark", "Show Bookmarks…", "Toggle Project Panel"] {
        assert!(names.contains(&x.to_string()), "{x} is in a menu");
    }
}

/// ⌥-click adds a cursor in every preset; in the JetBrains preset ⌥⇧-click does too.
#[gpui_kit::test]
fn alt_shift_click_adds_a_cursor_in_the_jetbrains_preset(cx: &mut TestAppContext) {
    let text: String = (1..=12).map(|i| format!("line number {i}\n")).collect();
    let (h, ws, r) = ex_open(cx, "altclick", &[("a.ts", &text)], "jetbrains");
    let p = format!("{r}/a.ts");
    cx.update_window(h, |_, _, cx| { let s = ws.read(cx).editors.docs[&p].state.clone(); s.update(cx, |x, cx| x.set_selected_range(0..0, cx)); }).unwrap();
    cmd_click_at_editor(cx, h, gpui_kit::Modifiers { alt: true, shift: true, ..Default::default() });
    assert_eq!(cursors(cx, &ws, &p), 2, "⌥⇧-click: a second cursor");
    cmd_click_at_editor(cx, h, gpui_kit::Modifiers { alt: true, ..Default::default() });
    assert!(cursors(cx, &ws, &p) >= 2, "⌥-click still adds one");
    let _ = std::fs::remove_dir_all(&r);
}

/// (0.9.1) The tree's "Reload from Disk": on a folder, files made there outside Tern show (also in its open subfolder)
/// and an open file takes its new text; on empty space the whole project (a new top-level file shows).
#[gpui_kit::test]
fn reload_from_disk_on_a_folder_and_on_the_project(cx: &mut TestAppContext) {
    let (st, root) = files_state("reload");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let src = format!("{root}/src");
    std::fs::create_dir_all(format!("{src}/inner")).unwrap();
    cx.update(|cx| ws.update(cx, |w, _| { w.toggle_dir(&src); }));
    cx.update(|cx| ws.update(cx, |w, cx| { w.tree.load(&src); if let Some(p) = w.project_mut() { p.expanded.insert(format!("{src}/inner"), true); } w.tree.load(&format!("{src}/inner")); cx.notify(); }));
    let app = format!("{src}/app.ts");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_file(&app, window, cx))).unwrap();
    frame(cx, h);
    // made outside Tern, with no watcher event (the tree's lists are what they were)
    std::fs::write(format!("{src}/made-outside.ts"), "x").unwrap(); std::fs::write(format!("{src}/inner/deep.ts"), "y").unwrap();
    std::fs::write(&app, "export const app = 2\n").unwrap();
    let names = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).tree.dirs.values().flatten().map(|e| e.name.clone()).collect::<Vec<_>>());
    cx.update(|cx| ws.update(cx, |w, cx| { w.tree.dirs.get_mut(&src).map(|v| v.retain(|e| e.name != "made-outside.ts")); w.tree.dirs.get_mut(&format!("{src}/inner")).map(|v| v.retain(|e| e.name != "deep.ts")); cx.notify(); }));
    assert!(!names(cx).contains(&"made-outside.ts".to_string()));
    // the folder's right-click menu: Reload from Disk
    cx.update(|cx| ws.update(cx, |w, cx| { w.files.sel = vec![src.clone()]; w.files.menu = Some((vec![src.clone()], point(px(40.), px(120.)))); cx.notify(); }));
    click(cx, h, "fm-reload");
    let n = names(cx);
    assert!(n.contains(&"made-outside.ts".to_string()) && n.contains(&"deep.ts".to_string()), "the folder and its open subfolder read again: {n:?}");
    assert_eq!(ed(cx, &ws, &app), "export const app = 2\n", "the open file took the disk's text");
    assert_eq!(cx.read(|cx| ws.read(cx).toast.as_ref().map(|t| t.to_string())), Some("Reloaded src".into()));
    // empty space: the whole project
    std::fs::write(format!("{root}/top-new.md"), "t").unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.tree.dirs.get_mut(&root).map(|v| v.retain(|e| e.name != "top-new.md")); w.files.menu = Some((vec![], point(px(40.), px(300.)))); cx.notify(); }));
    click(cx, h, "fm-reload");
    assert!(names(cx).contains(&"top-new.md".to_string()), "a new top-level file shows");
    assert_eq!(cx.read(|cx| ws.read(cx).toast.as_ref().map(|t| t.to_string())), Some("Reloaded from disk".into()));
    let _ = std::fs::remove_dir_all(&root);
}

// ------------------------------------------------------------------ 0.9.1: git in the editor, Local History, snippets

/// A project in a git repository with one committed file, open in the editor at its first line.
pub(crate) fn gx_open(cx: &mut TestAppContext, name: &str, file: &str, body: &str, git: bool) -> (AnyWindowHandle, Entity<Workspace>, String, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("tern-uitest-gx-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(file), body).unwrap();
    if git {
        // (the author set per command: another test may have set GIT_AUTHOR_NAME for the whole process, and the
        // global git config must not count)
        let g = |a: &[&str]| { std::process::Command::new("git").arg("-C").arg(&root).args(["-c", "user.email=t@t", "-c", "user.name=Tess"]).args(a)
            .env("GIT_AUTHOR_NAME", "Tess").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "Tess").env("GIT_COMMITTER_EMAIL", "t@t").env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap(); };
        g(&["init", "-q"]); g(&["add", "."]); g(&["commit", "-qm", "the first version"]);
    }
    let path = root.join(file).to_string_lossy().to_string();
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(root.to_string_lossy()); st["projects"][0]["tabs"] = json!([{"path": path}]); st["projects"][0]["active"] = json!(path);
    st["settings"]["autoSave"] = json!(false);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    cx.update_window(h, |_, window, cx| { let s = ws.read(cx).editors.docs[&path].state.clone(); s.update(cx, |x, cx| { x.focus(window, cx); x.set_selected_range(0..0, cx); }); }).unwrap();
    frame(cx, h);
    (h, ws, path, root)
}
fn gx_settle(cx: &mut TestAppContext, h: AnyWindowHandle) { for _ in 0..3 { cx.executor().advance_clock(std::time::Duration::from_millis(400)); cx.run_until_parked(); frame(cx, h); } }
fn gx_state(cx: &mut TestAppContext, ws: &Entity<Workspace>, path: &str) -> Entity<gpui_component::input::EditorState> { cx.read(|cx| ws.read(cx).editors.docs[path].state.clone()) }
fn gx_cursor_to(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, path: &str, line: u32, col: u32) {
    let st = gx_state(cx, ws, path);
    cx.update_window(h, |_, window, cx| st.update(cx, |s, cx| { s.focus(window, cx); s.set_cursor_position(gpui_component::input::Position { line, character: col }, window, cx); })).unwrap();
    frame(cx, h);
}

/// The change bars: typing changes a line, its bar shows after the pause; a tap on the bar opens
/// the popup and "Revert" puts HEAD's line back (⌘Z-able edit); "Stage this change" stages it alone; Next Change goes
/// to it from elsewhere.
#[gpui_kit::test]
fn change_bars_follow_typing_and_the_popup_reverts_or_stages(cx: &mut TestAppContext) {
    let body: String = (1..=12).map(|i| format!("const v{i} = {i};\n")).collect();
    let (h, ws, path, root) = gx_open(cx, "bars", "f.ts", &body, true);
    gx_settle(cx, h);
    assert!(cx.read(|cx| ws.read(cx).gx_hunks(&path)).is_empty(), "nothing changed yet");
    gx_cursor_to(cx, h, &ws, &path, 2, 0);
    input(cx, h, "// edited\n");
    gx_settle(cx, h);
    let hk = cx.read(|cx| ws.read(cx).gx_hunks(&path));
    assert_eq!(hk.iter().map(|x| (x.kind, x.start, x.len)).collect::<Vec<_>>(), vec![(crate::core::gitlines::Kind::Added, 2, 1)], "one added line");
    // a tap on the bar of line 3 (the strip between the numbers and the text)
    let st = gx_state(cx, &ws, &path);
    let at = cx.read(|cx| { let s = st.read(cx); let b = s.row_bounds(2).expect("line 3 drawn"); let y = b.origin.y + b.size.height / 2.;
        (0..200).map(|dx| point(b.origin.x + px(dx as f32), y)).find(|p| matches!(s.hit_test(*p), Some(gpui_component::input::InputHit { area: gpui_component::input::InputHitArea::Gutter { column: Some(gpui_component::input::GutterColumn::Decorations), .. }, .. }))).expect("a change bar column") });
    cx.update_window(h, |_, window, cx| window.hand_drag(at, at, cx)).unwrap(); cx.run_until_parked(); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).gx.pop.is_some()), "the popup opened");
    click(cx, h, "gx-revert");
    assert_eq!(ed(cx, &ws, &path), body, "HEAD's lines are back");
    gx_settle(cx, h);
    assert!(cx.read(|cx| ws.read(cx).gx_hunks(&path)).is_empty());
    // a changed line, staged alone
    gx_cursor_to(cx, h, &ws, &path, 5, 0); input(cx, h, "export ");
    gx_settle(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).gx_hunks(&path)).len(), 1);
    gx_cursor_to(cx, h, &ws, &path, 0, 0);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("VcsShowNextChangeMarker", window, cx))).unwrap(); cx.run_until_parked(); frame(cx, h);
    assert_eq!(cx.read(|cx| gx_state_line(&ws, &path, cx)), 5, "Next Change went to it");
    click(cx, h, "gx-stage");
    gx_settle(cx, h);
    let staged = std::process::Command::new("git").arg("-C").arg(&root).args(["diff", "--cached"]).output().unwrap();
    assert!(String::from_utf8_lossy(&staged.stdout).contains("+export const v6 = 6;"), "{}", String::from_utf8_lossy(&staged.stdout));
    let _ = std::fs::remove_dir_all(&root);
}
/// (0.9.1 review) Revert and Stage on bars made for an older text (typed again within the 300 ms pause, a line
/// deleted) do nothing but say "Changes moved, try again"; after the pause they act on the text as it is.
#[gpui_kit::test]
fn revert_and_stage_refuse_outdated_change_bars(cx: &mut TestAppContext) {
    let body: String = (1..=8).map(|i| format!("const v{i} = {i};\n")).collect();
    let (h, ws, path, root) = gx_open(cx, "stale", "f.ts", &body, true);
    gx_settle(cx, h);
    gx_cursor_to(cx, h, &ws, &path, 7, 0);
    input(cx, h, "// a\n// b\n");
    gx_settle(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).gx_hunks(&path)).len(), 1);
    // the last lines deleted again, and Stage / Revert tapped before the bars caught up
    let st = gx_state(cx, &ws, &path);
    cx.update_window(h, |_, window, cx| st.update(cx, |s, cx| { let n = s.text().len(); s.set_selected_range(n - 10..n, cx); s.replace("", window, cx); })).unwrap();
    let before = ed(cx, &ws, &path);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.gx_revert(&path, 0, window, cx))).unwrap();
    assert_eq!(ed(cx, &ws, &path), before, "nothing reverted");
    assert_eq!(cx.read(|cx| ws.read(cx).toast.as_ref().map(|t| t.to_string())), Some("Changes moved, try again".into()));
    cx.update(|cx| ws.update(cx, |w, cx| { w.toast = None; w.gx_stage(&path, 0, cx); }));
    assert_eq!(cx.read(|cx| ws.read(cx).toast.as_ref().map(|t| t.to_string())), Some("Changes moved, try again".into()));
    cx.run_until_parked();
    let staged = std::process::Command::new("git").arg("-C").arg(&root).args(["diff", "--cached"]).output().unwrap();
    assert!(staged.stdout.is_empty(), "nothing staged");
    // after the pause: the bars are for this text, Stage acts
    gx_settle(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.gx_stage(&path, 0, cx)));
    gx_settle(cx, h);
    let staged = std::process::Command::new("git").arg("-C").arg(&root).args(["diff", "--cached"]).output().unwrap();
    assert!(String::from_utf8_lossy(&staged.stdout).contains("+// a"), "{}", String::from_utf8_lossy(&staged.stdout));
    let _ = std::fs::remove_dir_all(&root);
}
fn gx_state_line(ws: &Entity<Workspace>, path: &str, cx: &gpui_kit::App) -> u32 { ws.read(cx).editors.docs[path].state.read(cx).cursor_position().line }

/// Annotate with Git Blame: the column shows, the status bar has the line's author, a tap on a line shows its commit with
/// Copy hash; the toggle turns it off again.
#[gpui_kit::test]
fn blame_annotates_the_file_and_shows_a_commit(cx: &mut TestAppContext) {
    let (h, ws, path, root) = gx_open(cx, "blame", "a.py", "def a():\n    return 1\n", true);
    gx_settle(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Annotate", window, cx))).unwrap();
    gx_settle(cx, h);
    let b = cx.read(|cx| ws.read(cx).gx.docs.get(&path).and_then(|d| d.blame.clone())).expect("blamed");
    assert_eq!(b.of_line(0).unwrap().author, "Tess");
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("gx-blame-col")), "the column is drawn");
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("gx-status")), "the status bar has the line's blame");
    // a tap on the first line of the column
    let st = gx_state(cx, &ws, &path);
    let (col, row) = (crate::ui::kit::PROBES.with(|p| p.borrow().get("gx-blame-col").copied()).unwrap(), cx.read(|cx| st.read(cx).row_bounds(0).unwrap()));
    let at = point(col.origin.x + px(20.), row.origin.y + row.size.height / 2.);
    cx.update_window(h, |_, window, cx| window.hand_drag(at, at, cx)).unwrap(); gx_settle(cx, h);
    let info = cx.read(|cx| ws.read(cx).gx.commit.as_ref().and_then(|c| c.info.clone()));
    assert_eq!(info.and_then(|i| i.ok()).map(|i| i.message), Some("the first version".to_string()));
    click(cx, h, "gx-copyhash");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).map(|t| t.len()), Some(40), "the full hash was copied");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Annotate", window, cx))).unwrap();
    assert!(cx.read(|cx| !ws.read(cx).gx.blame_on.contains(&path)));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(!crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("gx-blame-col")), "off again");
    let _ = std::fs::remove_dir_all(&root);
}

/// Local History: every save is kept (no git needed); Show Local History lists them, a tap shows one against
/// the editor, "Revert to this version" puts it back in the editor.
#[gpui_kit::test]
fn local_history_lists_saves_and_reverts_to_one(cx: &mut TestAppContext) {
    let (h, ws, path, root) = gx_open(cx, "hist", "notes.md", "# Notes\n", false);
    gx_cursor_to(cx, h, &ws, &path, 1, 0); input(cx, h, "first idea\n");
    cx.update(|cx| ws.update(cx, |w, cx| w.save_active(cx))); crate::core::localhistory::flush();
    input(cx, h, "second idea\n");
    cx.update(|cx| ws.update(cx, |w, cx| w.save_active(cx))); crate::core::localhistory::flush();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Notes\nfirst idea\nsecond idea\n");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("LocalHistory.ShowHistory", window, cx))).unwrap();
    gx_settle(cx, h);
    let n = cx.read(|cx| ws.read(cx).gx.history.as_ref().and_then(|x| x.list.clone()).and_then(|l| l.ok()).map(|l| l.len()).unwrap_or(0));
    assert!(n >= 2, "both saves are kept ({n})");
    click(cx, h, "lh-row-1");
    gx_settle(cx, h);
    assert!(cx.read(|cx| ws.read(cx).gx.history.as_ref().is_some_and(|x| x.diff.is_some())), "the older version against the editor");
    let dbg = cx.read(|cx| ws.read(cx).gx.history.as_ref().map(|x| (x.list.clone().and_then(|l| l.ok()).map(|l| l.iter().map(|e| (e.source.clone(), e.label.clone(), e.size)).collect::<Vec<_>>()), x.sel.clone(), x.text.clone())));
    click(cx, h, "lh-revert");
    assert_eq!(ed(cx, &ws, &path), "# Notes\nfirst idea\n", "the older version is in the editor ({dbg:?}; still open: {})", cx.read(|cx| ws.read(cx).gx.history.is_some()));
    assert!(cx.read(|cx| ws.read(cx).gx.history.is_none()));
    // ⌘Z takes it back (an edit like typing)
    let st = gx_state(cx, &ws, &path);
    cx.update_window(h, |_, window, cx| st.update(cx, |s, cx| s.focus(window, cx))).unwrap();
    press(cx, h, "cmd-z");
    assert_eq!(ed(cx, &ws, &path), "# Notes\nfirst idea\nsecond idea\n");
    let _ = std::fs::remove_dir_all(&root);
}

/// Snippets: a prefix then Tab expands it, Tab goes from place to place (typed over), the last Tab ends it; Insert Live
/// Template lists them.
#[gpui_kit::test]
fn a_snippet_expands_with_tab_and_its_places_are_typed_over(cx: &mut TestAppContext) {
    let (h, ws, path, root) = gx_open(cx, "snip", "app.ts", "", false);
    gx_settle(cx, h);
    input(cx, h, "forof");
    press(cx, h, "tab");
    assert_eq!(ed(cx, &ws, &path), "for (const item of items) {\n    \n}");
    let sel = cx.read(|cx| { let s = ws.read(cx).editors.docs[&path].state.read(cx); s.selected_value().to_string() });
    assert_eq!(sel, "item", "the first place is selected");
    input(cx, h, "user"); press(cx, h, "tab");
    input(cx, h, "users"); press(cx, h, "tab");
    assert_eq!(ed(cx, &ws, &path), "for (const user of users) {\n    \n}");
    assert!(cx.read(|cx| ws.read(cx).gx.snip.session.is_none()), "the last place ended it");
    input(cx, h, "done();");
    assert_eq!(ed(cx, &ws, &path), "for (const user of users) {\n    done();\n}", "the end ($0) was inside the loop");
    // Insert Live Template: the list, filtered, Enter inserts
    press(cx, h, "enter");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("InsertLiveTemplate", window, cx))).unwrap(); frame(cx, h);
    assert!(crate::ui::kit::PROBES.with(|p| p.borrow().contains_key("sn-pick")), "the list is shown");
    input(cx, h, "log"); press(cx, h, "enter");
    assert!(ed(cx, &ws, &path).contains("done();\n") && ed(cx, &ws, &path).contains("console.log();"), "{}", ed(cx, &ws, &path));
    let _ = std::fs::remove_dir_all(&root);
}

/// (0.9.1 review) Enter in the editor's completion list chooses the item and types nothing else (the list let the key
/// go on, and a new line was typed as well).
#[gpui_kit::test]
fn enter_in_the_completion_list_only_chooses(cx: &mut TestAppContext) {
    let (h, ws, path, root) = gx_open(cx, "complete-enter", "app.ts", "", false);
    gx_settle(cx, h);
    input(cx, h, "foro");
    for _ in 0..10 { cx.executor().advance_clock(std::time::Duration::from_millis(100)); cx.run_until_parked(); frame(cx, h); }
    assert!(cx.read(|cx| ws.read(cx).sug.list.as_ref().is_some_and(|l| l.shown())), "the list is open");
    press(cx, h, "enter");
    gx_settle(cx, h);
    assert_eq!(ed(cx, &ws, &path), "for (const item of items) {\n    \n}", "the snippet, no extra line");
    let _ = std::fs::remove_dir_all(&root);
}

/// (0.18.2) One press of an arrow is one row, in the suggestion list and in the quick-fix list: the toolkit's keys were
/// registered twice, and a list lets its key go on, so the second registration moved it again.
#[gpui_kit::test]
fn an_arrow_moves_one_row_in_the_editors_lists(cx: &mut TestAppContext) {
    let (h, ws, path, root) = gx_open(cx, "list-arrows", "app.ts", "", false);
    list_snippets(cx, h, &ws, &[("aqa", "ONE"), ("aqb", "TWO"), ("aqc", "THREE"), ("aqd", "FOUR")]);
    let labels = list_typed(cx, h, &ws, &path, "aq");
    assert_eq!(labels, ["aqa", "aqb", "aqc", "aqd"]);
    press(cx, h, "down"); press(cx, h, "enter"); gx_settle(cx, h);
    assert_eq!(ed(cx, &ws, &path), "TWO", "one press, one row");
    input(cx, h, "\n"); list_typed(cx, h, &ws, &path, "aq");
    for k in ["down", "down", "up", "down", "enter"] { press(cx, h, k); } gx_settle(cx, h);
    assert!(ed(cx, &ws, &path).ends_with("THREE"), "down, down, up, down: the third: {:?}", ed(cx, &ws, &path));

    // the quick-fix list
    struct Fixes(std::rc::Rc<std::cell::RefCell<Vec<String>>>);
    impl gpui_component::input::CodeActionProvider for Fixes {
        fn id(&self) -> SharedString { "test-fixes".into() }
        fn code_actions(&self, _: Entity<gpui_component::input::EditorState>, _: std::ops::Range<usize>, _: &mut gpui_kit::Window, _: &mut gpui_kit::App) -> gpui_kit::Task<anyhow::Result<Vec<lsp_types::CodeAction>>> {
            gpui_kit::Task::ready(Ok(["one", "two", "three", "four"].map(|t| lsp_types::CodeAction { title: t.into(), ..Default::default() }).to_vec()))
        }
        fn perform_code_action(&self, _: Entity<gpui_component::input::EditorState>, a: lsp_types::CodeAction, _: bool, _: &mut gpui_kit::Window, _: &mut gpui_kit::App) -> gpui_kit::Task<anyhow::Result<()>> { self.0.borrow_mut().push(a.title); gpui_kit::Task::ready(Ok(())) }
    }
    let done = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let st = gx_state(cx, &ws, &path);
    cx.update_window(h, |_, window, cx| { st.update(cx, |s, _| s.lsp_mut().code_action_providers = vec![std::rc::Rc::new(Fixes(done.clone()))]); window.dispatch_action(Box::new(gpui_component::input::ToggleCodeActions), cx); }).unwrap();
    gx_settle(cx, h);
    assert!(cx.read(|cx| st.read(cx).code_action_menu_state().open), "the quick fixes are open");
    press(cx, h, "down"); press(cx, h, "enter"); gx_settle(cx, h);
    assert_eq!(*done.borrow(), ["two"], "one press, one row");
    let _ = std::fs::remove_dir_all(&root);
}
fn list_snippets(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, list: &[(&str, &str)]) {
    let list: Vec<serde_json::Value> = list.iter().map(|(p, b)| json!({"lang": "typescript", "name": p, "prefix": p, "body": b})).collect();
    cx.update(|cx| ws.update(cx, |w, _| { w.saved.settings.user_snippets = serde_json::from_value(json!(list)).unwrap(); w.snip_user_changed(); }));
    frame(cx, h);
}
/// Type, wait for the suggestion list, and say what it offers.
fn list_typed(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, path: &str, t: &str) -> Vec<String> {
    input(cx, h, t); gx_settle(cx, h);
    cx.read(|cx| { let _ = path; let l = ws.read(cx).sug.list.as_ref().expect("the list is open"); assert!(l.shown(), "the list is open"); l.labels() })
}

/// (0.18.2) Tab accepts a suggestion as Enter does. In a snippet, Tab goes to the next field only when the list is
/// closed; a snippet's whole prefix and Tab still expands that snippet, unless another row was chosen.
#[gpui_kit::test]
fn tab_accepts_a_suggestion_and_then_goes_on_in_the_snippet(cx: &mut TestAppContext) {
    let (h, ws, path, root) = gx_open(cx, "list-tab", "app.ts", "", false);
    list_snippets(cx, h, &ws, &[("aqa", "ONE"), ("aqb", "TWO"), ("zcall", "f(${1:a}, ${2:b})$0"), ("zz", "SHORT"), ("zzlong", "LONG")]);
    list_typed(cx, h, &ws, &path, "aq");
    press(cx, h, "down"); press(cx, h, "tab"); gx_settle(cx, h);
    assert_eq!(ed(cx, &ws, &path), "TWO", "Tab took the chosen row, and typed nothing else");
    let clear = |cx: &mut TestAppContext| { press(cx, h, "cmd-a"); press(cx, h, "backspace"); gx_settle(cx, h); };
    // inside a snippet: the open list first, then the next field
    clear(cx);
    list_typed(cx, h, &ws, &path, "zcal"); press(cx, h, "tab"); gx_settle(cx, h);
    assert_eq!(ed(cx, &ws, &path), "f(a, b)");
    list_typed(cx, h, &ws, &path, "aq"); press(cx, h, "tab"); gx_settle(cx, h);
    assert_eq!(ed(cx, &ws, &path), "f(ONE, b)", "the list's row");
    assert_eq!(cx.read(|cx| ws.read(cx).gx.snip.session.as_ref().map(|s| s.cur)), Some(0), "still in the first field");
    press(cx, h, "tab"); input(cx, h, "x"); gx_settle(cx, h);
    assert_eq!(ed(cx, &ws, &path), "f(ONE, x)", "the list is closed: the next field");
    // a whole prefix: its snippet, as always; another row chosen: that one
    clear(cx);
    list_typed(cx, h, &ws, &path, "zz"); press(cx, h, "tab"); gx_settle(cx, h);
    assert_eq!(ed(cx, &ws, &path), "SHORT");
    clear(cx);
    list_typed(cx, h, &ws, &path, "zz"); press(cx, h, "down"); press(cx, h, "tab"); gx_settle(cx, h);
    assert_eq!(ed(cx, &ws, &path), "LONG", "the row that was chosen");
    let _ = std::fs::remove_dir_all(&root);
}

/// Surround With (JetBrains ⌘⌥T): the selected lines are wrapped in an if, their indentation kept.
#[gpui_kit::test]
fn surround_with_wraps_the_selected_lines(cx: &mut TestAppContext) {
    let (h, ws, path, root) = gx_open(cx, "surround", "s.ts", "function f() {\n    a();\n    b();\n}\n", false);
    let st = gx_state(cx, &ws, &path);
    cx.update_window(h, |_, window, cx| st.update(cx, |s, cx| { s.focus(window, cx); s.set_selected_range(15.."function f() {\n    a();\n    b();\n".len(), cx); })).unwrap();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("SurroundWith", window, cx))).unwrap(); frame(cx, h);
    input(cx, h, "if"); frame(cx, h);
    let list = cx.read(|cx| ws.read(cx).gx.snip.pick.as_ref().map(|p| p.items.len()).unwrap_or(0));
    assert!(list > 0);
    press(cx, h, "enter");
    assert_eq!(ed(cx, &ws, &path), "function f() {\n    if (condition) {\n        a();\n        b();\n    }\n}\n");
    let sel = cx.read(|cx| ws.read(cx).editors.docs[&path].state.read(cx).selected_value().to_string());
    assert_eq!(sel, "condition", "the condition is ready to type");
    let _ = std::fs::remove_dir_all(&root);
}

/// (0.9.1 review) The ✕ of a tab in the other group of a split goes through the same guard as ⌘W: a file of another
/// machine with an open question about its version stays open (closing it would lose the user's text).
#[gpui_kit::test]
fn closing_a_tab_in_the_other_group_keeps_the_same_guard(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "grpclose", &[("a.ts", "a\n"), ("b.ts", "b\n")], "vscode");
    let b = format!("{r}/b.ts");
    ex_goto(cx, h, &ws, &b, 0..0);
    press(cx, h, "cmd-\\");
    let far = "tern://grpclose-test/r/x.ts".to_string();
    cx.update(|cx| ws.update(cx, |w, _| { w.editors.changed.insert(far.clone()); let sp = w.project_mut().unwrap().editor_split.as_mut().unwrap(); assert_eq!(sp.focus, 1); sp.groups[0].tabs.push(far.clone()); }));
    let group0 = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).project().unwrap().editor_split.as_ref().map(|s| s.groups[0].tabs.clone()).unwrap_or_default());
    cx.update(|cx| ws.update(cx, |w, cx| w.group_close_tab(0, &far, cx)));
    assert!(group0(cx).contains(&far), "the tab stays while the question is open");
    assert_eq!(cx.read(|cx| ws.read(cx).toast.as_ref().map(|t| t.to_string())), Some("Choose which version to keep first: Load Their Version, Keep Mine or Discard Mine".into()));
    // answered: it closes like any tab
    cx.update(|cx| ws.update(cx, |w, cx| { w.editors.changed.remove(&far); w.group_close_tab(0, &far, cx); }));
    assert!(!group0(cx).contains(&far));
    let _ = std::fs::remove_dir_all(&r);
}

/// (0.9.1 review) Replace in Files leaves `.env` and other secret-looking files unticked (searched all the same, said on
/// their row); a tick from the user is kept and replaces there too.
#[gpui_kit::test]
fn replace_in_files_leaves_secret_files_unticked(cx: &mut TestAppContext) {
    // searches of tests running at once share one owner (window ids repeat across test apps): take turns
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("secrets", &[("app.txt", "DB_HOST=old\n"), (".env", "DB_HOST=old\n"), ("certs/site.key", "DB_HOST=old\n")], &[]);
    let (h, ws) = open(cx, st); frame(cx, h); frame(cx, h);
    let (app, env, key) = (format!("{root}/app.txt"), format!("{root}/.env"), format!("{root}/certs/site.key"));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("ReplaceInPath", window, cx))).unwrap();
    frame(cx, h);
    input(cx, h, "DB_HOST=old");
    frame(cx, h);
    cx.update_window(h, |_, window, cx| { let wi = ws.read(cx).overlay.as_ref().and_then(|o| o.sr.with.clone()).expect("the Replace with box"); wi.update(cx, |s, cx| s.focus(window, cx)); }).unwrap();
    input(cx, h, "DB_HOST=new");
    sx_wait(cx, h, &ws, "the preview", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && o.sr.hits.len() == 3 && o.sr.hits.iter().all(|h| h.new.is_some())));
    let off = cx.read(|cx| { let mut v: Vec<String> = ws.read(cx).overlay.as_ref().unwrap().sr.off_files.iter().cloned().collect(); v.sort(); v });
    assert_eq!(off, { let mut v = vec![env.clone(), key.clone()]; v.sort(); v }, "found, but unticked");
    // the user ticks .env: it is replaced; the key file stays as it is
    let i = cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.rows.iter().position(|r| r.kind == "group" && r.path.as_deref() == Some(env.as_str()))).unwrap();
    click(cx, h, &format!("sr-file-{i}"));
    click(cx, h, "find-replace-all");
    sx_wait(cx, h, &ws, "the replace", |_, _| std::fs::read_to_string(&app).is_ok_and(|t| t == "DB_HOST=new\n"));
    let (e, k) = (std::fs::read_to_string(&env).unwrap(), std::fs::read_to_string(&key).unwrap());
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(e, "DB_HOST=new\n", "ticked by the user");
    assert_eq!(k, "DB_HOST=old\n", "left unticked: never changed");
}

/// (0.9.3) ⌘⇧] / ⌘⇧[ switch the tabs of where you are (Databases, Claude's sessions), the files as before; ⌃⌘→ / ⌃⌘←
/// the projects, round.
#[gpui_kit::test]
fn the_tab_keys_follow_the_view_and_the_project_keys_step_through_projects(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("c1", "dev")]));
    let other = std::env::temp_dir().join(format!("tern-uitest-proj2-{}", std::process::id())); let _ = std::fs::create_dir_all(&other);
    let s2 = json!({"id": "s2", "title": "Second", "mode": "acceptEdits", "msgs": [], "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0});
    st["projects"][0]["sessions"].as_array_mut().unwrap().push(s2);
    let p2 = json!({"id": "p2", "name": "second", "root": other.to_string_lossy(), "color": "#e0af68", "tabs": [], "sessions": [], "split": "1", "panes": []});
    st["projects"].as_array_mut().unwrap().push(p2);
    let (h, ws) = open(cx, st); frame(cx, h);
    let act = |cx: &mut TestAppContext, id: &str| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action(id, window, cx))).unwrap(); frame(cx, h); };
    // Databases: two consoles; the keys move between them and stay in Databases
    cx.update(|cx| ws.update(cx, |w, cx| w.open_db(cx))); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.db_new_console(window, cx); w.db_new_console(window, cx); })).unwrap(); frame(cx, h);
    let tabs: Vec<String> = cx.read(|cx| ws.read(cx).db_visible().iter().map(|t| t.id.clone()).collect());
    assert_eq!(tabs.len(), 2, "two database tabs");
    assert_eq!(cx.read(|cx| ws.read(cx).db_shown()), Some(tabs[1].clone()));
    act(cx, "NextTab");
    assert_eq!(cx.read(|cx| ws.read(cx).db_shown()), Some(tabs[0].clone()), "round to the first database tab");
    assert!(cx.read(|cx| ws.read(cx).center == crate::ui::shell::Center::Database), "still in Databases (it went to the editor before)");
    act(cx, "PreviousTab");
    assert_eq!(cx.read(|cx| ws.read(cx).db_shown()), Some(tabs[1].clone()));
    // Claude's message box has the keyboard: the sessions
    cx.update(|cx| ws.update(cx, |w, cx| { w.center = crate::ui::shell::Center::Editor; cx.notify(); })); frame(cx, h);
    cx.update_window(h, |_, window, cx| { let i = ws.read(cx).panes_ui.get("s").expect("the session's box").input.clone(); i.update(cx, |s, cx| s.focus(window, cx)); }).unwrap(); frame(cx, h);
    act(cx, "NextTab");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active_session.clone()).as_deref(), Some("s2"), "the next session");
    act(cx, "NextTab");
    assert_eq!(cx.read(|cx| ws.read(cx).project().unwrap().active_session.clone()).as_deref(), Some("s"), "round");
    // the projects, by their keys (Tern classic: ⌃⌘→ / ⌃⌘←)
    press(cx, h, "ctrl-cmd-right");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()).as_deref(), Some("p2"), "the next project");
    press(cx, h, "ctrl-cmd-right");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()).as_deref(), Some("p"), "round to the first");
    press(cx, h, "ctrl-cmd-left");
    assert_eq!(cx.read(|cx| ws.read(cx).saved.active_id.clone()).as_deref(), Some("p2"), "the previous one, round");
    // the VS Code preset has them on ⌃⌘] / ⌃⌘[ (its ⌃⌘→ moves the editor to the other group)
    let k = |p: &str, id: &str| crate::core::keymap::preset_keys(p, id);
    assert_eq!(k("vscode", "Tern.NextProject"), vec!["ctrl+meta+]"]);
    assert_eq!(k("vscode", "Tern.PreviousProject"), vec!["ctrl+meta+["]);
    for p in ["classic", "jetbrains", "sublime", "zed"] { assert_eq!(k(p, "Tern.NextProject"), vec!["ctrl+meta+right"], "{p}"); }
    let _ = std::fs::remove_dir_all(&other);
}

/// (0.9.3) The tree follows the open file (Always select opened file, on by default); off, the tree's target button
/// still brings it there.
#[gpui_kit::test]
fn the_tree_follows_the_open_file_and_its_button_finds_it_when_off(cx: &mut TestAppContext) {
    let (mut st, root) = ftr_root("follow");
    std::fs::create_dir_all(format!("{root}/src/deep/er")).unwrap();
    let f = format!("{root}/src/deep/er/x.txt"); std::fs::write(&f, "x\n").unwrap();
    let g = format!("{root}/src/deep/y.txt"); std::fs::write(&g, "y\n").unwrap();
    let (h, ws) = open(cx, st.clone()); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).saved.settings.tree_follow), "on by default");
    ftr_open(cx, h, &ws, &f); frame(cx, h);
    let open_dirs = |cx: &mut TestAppContext| cx.read(|cx| { let p = ws.read(cx).project().unwrap(); ["src", "src/deep", "src/deep/er"].iter().filter(|d| p.expanded.get(&format!("{root}/{d}")).copied().unwrap_or(false)).count() });
    assert_eq!(open_dirs(cx), 3, "its folders opened");
    assert!(cx.read(|cx| ws.read(cx).files_rows().iter().any(|r| r.path == f)), "its row is in the tree");
    // off: opening another file leaves the tree as it is; the target button brings it there
    st["settings"]["treeFollow"] = json!(false);
    let (h, ws) = open(cx, st); frame(cx, h);
    assert!(!cx.read(|cx| ws.read(cx).saved.settings.tree_follow));
    ftr_open(cx, h, &ws, &g); frame(cx, h);
    assert!(!cx.read(|cx| ws.read(cx).files_rows().iter().any(|r| r.path == g)), "off: the tree did not move");
    click(cx, h, "tree-locate");
    assert!(cx.read(|cx| ws.read(cx).files_rows().iter().any(|r| r.path == g)), "Select Opened File shows it");
}

/// (0.9.4) A background task's card says what runs and for how long (a command that prints only at its end showed
/// only "Waiting for output…").
#[gpui_kit::test]
fn a_background_tasks_card_says_what_runs_and_for_how_long(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"go"}]), json!({})));
    frame(cx, h);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    cx.update(|cx| ws.update(cx, |w, cx| { let s = w.sess_mut("s").unwrap();
        s.convo.tasks = vec![crate::core::claude::BgTask { id: "t-sh".into(), description: "Wait for CI on the pull request".into(), kind: "local_bash".into(), since: now - 125 }];
        cx.notify(); }));
    frame(cx, h);
    click(cx, h, "task-t-sh");
    assert!(probe_at("task-what").is_some(), "the card names the task");
    use crate::ui::chat::screens::task_line as l;
    assert_eq!(l("local_bash", now - 125, now), "Shell command · running for 2 min");
    assert_eq!(l("local_agent", now - 7, now), "Agent · running for 7 s");
    assert_eq!(l("local_bash", now - 3720, now), "Shell command · running for 1 h 2 min");
    assert_eq!(l("local_bash", 0, now), "Shell command", "not known when it started: no time");
}


/// (0.9.6) A project's network goes through a machine: right-click its tab → Network…, pick the machine, Save. The tab
/// says so, the engines see it, and "This computer" takes it back.
/// (0.10.0) Settings → Network asks each online server whether its members may use its network. A server that cannot
/// answer was asked again on every frame (each failed answer redrew the page, which asked again): without end.
#[gpui_kit::test]
fn settings_network_asks_a_server_that_cannot_answer_once(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    st["settings"]["remoteMacs"] = json!([{"id": "m-gone", "name": "Old server", "server": true}]);
    let (h, ws) = open(cx, st);
    cx.update(|cx| ws.update(cx, |w, _| { w.remote.states.insert("m-gone".into(), crate::core::remote::client::LinkState::Online { host: "old".into(), home: "/home/me".into(), version: "0.10.0".into(), via: "direct".into(), rtt: 5 }); }));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "network".into(); } cx.notify(); })).unwrap();
    for _ in 0..20 { frame(cx, h); }
    let asked = cx.read(|cx| ws.read(cx).remote.net_members_asked.get("m-gone").copied()).expect("asked");
    for _ in 0..20 { frame(cx, h); }
    assert_eq!(cx.read(|cx| ws.read(cx).remote.net_members_asked.get("m-gone").copied()), Some(asked), "not asked again while the page is drawn");
}

#[gpui_kit::test]
fn a_projects_network_goes_through_a_machine_from_its_tab(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    own_folder(&mut st, "net-tab");
    st["settings"]["remoteMacs"] = json!([{"id": "m-office", "name": "Office server"}]);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    mouse(cx, h, "ptab-p", gpui_kit::MouseButton::Right, 1);
    click(cx, h, "pm-settings");
    assert!(probe_at("proj-dlg").is_some(), "(0.10.0) Project Settings opens");
    click(cx, h, "net"); click(cx, h, "net:m:m-office");
    let v = cx.read(|cx| ws.read(cx).remote.net_dlg.as_ref().and_then(|d| d.v.clone())).expect("the machine is picked");
    assert!(v.claude && v.web && !v.commands, "Claude and pages go through it; commands stay here (databases choose in each connection): {v:?}");
    click(cx, h, "net-cmds");
    click(cx, h, "proj-save");
    let saved = cx.read(|cx| ws.read(cx).project().unwrap().net.clone()).expect("saved with the project");
    assert_eq!((saved.machine.as_str(), saved.name.as_str(), saved.commands), ("m-office", "Office server", true));
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    assert_eq!(crate::core::netvia::for_dir(&format!("{root}/src")).map(|x| x.machine), Some("m-office".into()), "the engines see it");
    clear_probes(); frame(cx, h);
    assert!(probe_at("pnet-p").is_some(), "the tab says where its network goes");
    // back to this computer
    mouse(cx, h, "ptab-p", gpui_kit::MouseButton::Right, 1);
    click(cx, h, "pm-settings"); click(cx, h, "net"); click(cx, h, "net:="); click(cx, h, "proj-save");
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().net.is_none()));
    assert!(crate::core::netvia::for_dir(&root).is_none());
}

/// (0.9.8) Settings → Tools lists what Tern needs on this Mac (Claude Code and git required), and GitHub's sign-in.
#[gpui_kit::test]
fn settings_tools_lists_what_tern_needs_here(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({})));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-tools");
    for _ in 0..100 { frame(cx, h); if cx.read(|cx| ws.read(cx).remote.tools.contains_key("")) { break } std::thread::sleep(std::time::Duration::from_millis(30)); }
    let list = cx.read(|cx| ws.read(cx).remote.tools.get("").cloned()).expect("this Mac was checked").expect("its tools");
    assert_eq!(list.iter().filter(|t| t.required).map(|t| t.id.as_str()).collect::<Vec<_>>(), ["claude", "git"]);
    clear_probes(); frame(cx, h);
    assert!(probe_at("tools-gh").is_some(), "GitHub's sign-in is on the page");
    assert!(probe_at("tools-here-git").is_some() && probe_at("tools-here-claude").is_some(), "each tool has its row");
}

/// (0.9.9) Settings → Network sets the network of every project that has none of its own; a project's own choice
/// wins; the tab says "via <machine>: offline" and opens Network… when tapped; "Use this computer's network for now"
/// on the offline error takes it back to this computer's network until Tern quits.
#[gpui_kit::test]
fn the_network_default_a_projects_own_choice_and_for_now(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    own_folder(&mut st, "net-default");
    st["settings"]["remoteMacs"] = json!([{"id": "m-office", "name": "Office server"}]);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-network"); frame(cx, h);
    click(cx, h, "netd"); click(cx, h, "netd:m-office");
    assert_eq!(crate::core::netvia::for_dir(&root).map(|v| v.machine), Some("m-office".into()), "a project with no choice of its own follows the default");
    // the tab says so (offline: the machine is not connected in a test), and a tap opens Network…
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; cx.notify(); }));
    clear_probes(); frame(cx, h);
    assert!(probe_at("pnet-p").is_some(), "the tab shows where its network goes");
    click(cx, h, "pnet-p");
    assert!(cx.read(|cx| ws.read(cx).remote.net_dlg.is_some()), "tapping it opens Network…");
    click(cx, h, "net"); click(cx, h, "net:here"); click(cx, h, "proj-save");
    assert!(crate::core::netvia::for_dir(&root).is_none(), "its own choice (This computer) wins over the default");
    // back to the default, then "for now" from the offline error
    mouse(cx, h, "ptab-p", gpui_kit::MouseButton::Right, 1); click(cx, h, "pm-settings"); click(cx, h, "net"); click(cx, h, "net:="); click(cx, h, "proj-save");
    assert!(crate::core::netvia::for_dir(&root).is_some());
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s") { s.convo.msgs.push(crate::core::claude::Msg::Error { text: "Office server is offline: this project's network goes through it, so it waits until it is back".into() }); } cx.notify(); }));
    frame(cx, h);
    let idx = cx.read(|cx| ws.read(cx).sess("s").unwrap().convo.msgs.len() - 1);
    click(cx, h, &format!("net-now-{idx}"));
    assert!(crate::core::netvia::for_dir(&root).is_none(), "this computer's network for now");
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().net.is_none()), "for now only: the project's choice stays");
}

/// (0.10.0) Settings → Network: turning Claude (or the commands) on or off for the default restarts the sessions of the
/// projects that follow it, as a project's own Network… does (a busy one when its turn ends).
#[gpui_kit::test]
fn the_network_defaults_checkboxes_restart_the_sessions_that_follow_it(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    own_folder(&mut st, "net-boxes");
    st["settings"]["remoteMacs"] = json!([{"id": "m-office", "name": "Office server"}]);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-network"); frame(cx, h);
    click(cx, h, "netd"); click(cx, h, "netd:m-office"); frame(cx, h);
    let busy = |cx: &mut TestAppContext| cx.update(|cx| ws.update(cx, |w, cx| { if let Some(s) = w.sess_mut("s") { s.convo.status = crate::core::session::Status::Working; s.restart = false; } cx.notify(); }));
    let restart = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).sess("s").is_some_and(|s| s.restart));
    busy(cx); click(cx, h, "netd-web");
    assert!(!restart(cx), "the web pages' box changes no session");
    click(cx, h, "netd-claude");
    assert!(restart(cx), "Claude off: its session starts again on this computer's network when its turn ends");
    busy(cx); click(cx, h, "netd-cmds");
    assert!(restart(cx), "commands on: its session starts again");
}

/// (0.9.9) A project's Claude account: a key added in Settings → Claude → Account, chosen in the project's Claude
/// account…, shown in the Claude panel; a key a project uses is never removed.
#[gpui_kit::test]
fn a_project_uses_its_own_claude_key_and_it_cannot_be_removed_while_used(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); own_folder(&mut st, "acct-key");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let root = cx.read(|cx| ws.read(cx).project().unwrap().root.clone());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-claude"); frame(cx, h);
    let (kn, ki) = cx.read(|cx| { let r = &ws.read(cx).remote; (r.key_name_input.clone().unwrap(), r.key_input.clone().unwrap()) });
    cx.update_window(h, |_, window, cx| { kn.update(cx, |s, cx| s.set_value("Work UI 99", window, cx)); ki.update(cx, |s, cx| s.set_value("sk-ant-oat01-ui-test", window, cx)); }).unwrap();
    frame(cx, h); click(cx, h, "acct-add"); frame(cx, h);
    let i = cx.read(|cx| ws.read(cx).saved.settings.claude_keys.iter().position(|k| k == "Work UI 99")).expect("added");
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; cx.notify(); }));
    mouse(cx, h, "ptab-p", gpui_kit::MouseButton::Right, 1); click(cx, h, "pm-settings");
    let _ = i; click(cx, h, "acct-p"); click(cx, h, "acct-p:Work UI 99"); click(cx, h, "proj-save");
    assert_eq!(crate::core::accounts::choice_for(&root).as_deref(), Some("Work UI 99"), "the project's sessions use it");
    assert!(cx.read(|cx| { let w = ws.read(cx); w.acct_of(w.project().unwrap()) }).contains("token: no claude.ai connectors"), "a token says it has no connectors");
    clear_probes(); frame(cx, h);
    assert!(probe_at("chat-acct").is_some(), "the Claude panel shows the account");
    let r = cx.update(|cx| ws.update(cx, |w, _| { let used: Vec<String> = w.saved.projects.iter().filter(|p| p.claude_key.as_deref() == Some("Work UI 99")).map(|p| p.name.clone()).collect(); crate::core::claude_keys::remove(&mut w.saved.settings, "Work UI 99", &used) }));
    assert!(r.is_err_and(|e| e.contains("the project")), "never removed while a project uses it");
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.project_mut() { p.claude_key = None; } let _ = crate::core::claude_keys::remove(&mut w.saved.settings, "Work UI 99", &[]); }));
}

/// (0.11.1) Shell tabs come back after a restart: in their folder, with their name and what
/// their screen showed; a project on another machine keeps its own there. The terminal's font size is a setting.
#[gpui_kit::test]
fn terminal_tabs_come_back_after_a_restart(cx: &mut TestAppContext) {
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({}));
    let root = st["projects"][0]["root"].as_str().unwrap().to_string();
    st["terms"] = json!([{ "proj": "p", "title": "server", "cwd": root, "text": "$ npm run dev\nready on :3000" }, { "proj": "gone", "title": "x", "cwd": root }]);
    st["settings"]["termFont"] = json!(15);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let back = cx.read(|cx| ws.read(cx).terms.iter().map(|t| (t.title.clone(), t.cwd.clone(), t.surf.screen().screen().contents())).collect::<Vec<_>>());
    assert_eq!(back.len(), 1, "only the tabs of projects still here: {back:?}");
    assert_eq!((back[0].0.as_str(), back[0].1.as_str()), ("server", root.as_str()));
    assert!(back[0].2.contains("ready on :3000") && back[0].2.contains("restored"), "{}", back[0].2);
    assert_eq!(crate::ui::termsurface::FONT_SIZE(), 15.0, "the terminal font size setting");
    crate::ui::termsurface::set_font_size(13);
    cx.update(|cx| ws.update(cx, |w, cx| { w.open_term(cx); w.terms_snapshot(); }));
    let kept = cx.read(|cx| ws.read(cx).saved.terms.len());
    assert_eq!(kept, 2, "a new shell tab is kept too");
}

/// (0.11.1) Connections the project names elsewhere (a DATABASE_URL in .env) are offered as Import (N) in the Databases
/// panel and come in without their password; a project folder that moved takes its connections along.
#[gpui_kit::test]
fn databases_are_imported_and_follow_a_moved_folder(cx: &mut TestAppContext) {
    let st = db_state(json!([]));
    let root = st["projects"][0]["root"].as_str().unwrap().to_string();
    std::fs::write(std::path::Path::new(&root).join(".env"), "DATABASE_URL=mysql://shop:pw@127.0.0.1:3310/shop\n").unwrap();
    // (every UI test of a process shares the project folder: what another test read of it is not this one's)
    crate::core::db::found::forget(&root);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.open_db(cx)));
    frame(cx, h);
    let offered = drawn("db-import");
    click(cx, h, "db-import"); frame(cx, h);
    let got = cx.read(|cx| ws.read(cx).db_conns().into_iter().find(|c| c.port == 3310));
    let _ = std::fs::remove_file(std::path::Path::new(&root).join(".env"));
    assert!(offered, "Import (1) is offered");
    let c = got.expect("imported");
    assert_eq!((c.user.as_str(), c.database.as_str()), ("shop", "shop"));
    // a folder that moved: the store's entry under its old path follows it
    let mut store = crate::core::db::store::DbStore::default();
    store.put(Some("/gone/away/shop"), c.clone());
    assert_eq!(store.moved_from(&root).as_deref(), if root.rsplit('/').next() == Some("shop") { Some("/gone/away/shop") } else { None });
    let mut s2 = crate::core::db::store::DbStore::default(); s2.put(Some("/gone/old/proj-x"), c.clone());
    assert_eq!(s2.moved_from("/new/place/proj-x").as_deref(), Some("/gone/old/proj-x"));
    s2.rekey("/gone/old/proj-x", "/new/place/proj-x");
    assert_eq!(s2.conns("/new/place/proj-x").len(), 1, "its connections follow it (when the person says Bring them here)");
}

/// (0.11.1) A table's cell can be set to NULL from its right-click menu: an edit
/// that waits for Submit, written as NULL.
#[gpui_kit::test]
fn a_cell_can_be_set_to_null(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([db_conn("c1", "local")])));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_db(cx); w.db_open_table("c1", "shop", "users", None, window, cx); })).unwrap();
    let tab = cx.read(|cx| ws.read(cx).db.tabs.iter().find(|t| matches!(t.kind, crate::ui::db::TabKind::Table { .. })).map(|t| t.id.clone())).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.db.menu = Some((tab.clone(), 0, 1, gpui_kit::point(px(300.), px(300.)))); cx.notify(); }));
    frame(cx, h);
    assert!(drawn("dbm-null"), "Set to NULL in a table's cell menu");
    click(cx, h, "dbm-null");
    let e = cx.read(|cx| ws.read(cx).db.tabs.iter().find(|t| t.id == tab).map(|t| t.edits.get(&(0, 1)).cloned())).unwrap();
    assert_eq!(e, Some(None), "an edit to NULL waits for Submit");
}

/// (0.11.1) Theme "System" follows the device's light or dark; Zoom In / Out / Actual Size step the whole window's
/// size (VS Code's and Zed's presets: ⌘= ⌘- ⌘0; Tern's own keys keep ⌘= ⌘- for folding).
#[gpui_kit::test]
fn the_system_theme_follows_the_device_and_zoom_steps(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    let light = cx.update(|cx| ws.update(cx, |w, _| { w.saved.settings.theme = "system".into(); w.sys_light = true; let a = w.light(); w.sys_light = false; let b = w.light(); (a, b) }));
    assert_eq!(light, (true, false), "System: light while the device is light, dark while it is dark");
    let z = |cx: &mut TestAppContext, id: &str| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action(id, window, cx))).unwrap(); cx.read(|cx| ws.read(cx).saved.settings.ui_zoom) };
    cx.update(|cx| ws.update(cx, |w, _| w.saved.settings.ui_zoom = 1.1));
    assert_eq!(z(cx, "Tern.ZoomIn"), 1.25); assert_eq!(z(cx, "Tern.ZoomIn"), 1.4);
    assert_eq!(z(cx, "Tern.ZoomReset"), 1.1); assert_eq!(z(cx, "Tern.ZoomOut"), 1.0);
    let vs = crate::core::keymap::preset_table("vscode");
    assert!(vs.iter().any(|(a, k)| *a == "Tern.ZoomIn" && k.contains(&"meta+=")), "VS Code's ⌘= zooms");
}

/// (0.11.1) Docker's own contexts on this device are places in the Docker view, beside Tern's servers.
#[gpui_kit::test]
fn docker_contexts_are_places(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, _| { w.docker.contexts = vec![("prod".into(), "ssh://deploy@prod.example".into())]; }));
    let places = cx.read(|cx| ws.read(cx).dk_places());
    assert!(places.iter().any(|(id, name, sub)| id == "ctx:prod" && name == "prod" && sub == "context · ssh://deploy@prod.example"), "{places:?}");
    cx.update(|cx| ws.update(cx, |w, cx| { w.center = crate::ui::shell::Center::Docker; cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    let i = places.iter().position(|p| p.0 == "ctx:prod").unwrap();
    assert!(!drawn(&format!("dkp-edit-{i}")), "a Docker context is not edited here (docker context does it)");
}

/// (0.11.1) Settings has a search box (as System Settings): typing lists the options found, from every section; a tap
/// opens the section that has it. Find Action lists settings too.
#[gpui_kit::test]
fn settings_search_finds_an_option_in_any_section(cx: &mut TestAppContext) {
    let idx = crate::core::manual::settings_index(&crate::ui::overlays::SETTINGS_TABS);
    assert!(idx.iter().any(|(l, s, _)| l == "Keep awake" && s == "general"), "the index reads the manual");
    assert!(idx.len() > 30, "{}", idx.len());
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("settings", window, cx))).unwrap();
    frame(cx, h); click(cx, h, "set-tab-claude"); frame(cx, h);
    let inp = cx.read(|cx| ws.read(cx).set_search.as_ref().map(|x| x.0.clone())).unwrap();
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.set_value("awake", window, cx))).unwrap();
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h); frame(cx, h);
    let found = drawn("set-found") && drawn("set-hit-0");
    click(cx, h, "set-hit-0"); frame(cx, h);
    let tab = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| o.tab.clone())).unwrap_or_default();
    let cleared = inp.read_with(cx, |s, _| s.value().is_empty());
    assert!(found, "what was found is listed");
    assert_eq!(tab, "general", "the tap opens its section");
    assert!(cleared, "and the search is cleared");
    // a search left typed: Settings opens on what is asked for next time
    cx.update_window(h, |_, window, cx| inp.update(cx, |s, cx| s.set_value("font", window, cx))).unwrap();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.overlay = None; w.open_overlay("settings", window, cx); })).unwrap();
    assert!(inp.read_with(cx, |s, _| s.value().is_empty()), "opened again: no search left from before");
    // Find Action
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; cx.notify(); }));
    let rows = cx.read(|cx| ws.read(cx).action_rows_pub("auto-save"));
    assert!(rows.iter().any(|r| r.kind == "setting" && r.title.starts_with("Auto-save")), "{:?}", rows.iter().map(|r| r.title.clone()).collect::<Vec<_>>());
}

/// (0.11.1) The menu bar of a Mac IDE: File for files and windows (New File…, New Window, Open File…, Open Folder…), the web page's
/// items in one Web menu, Window (Minimize, Zoom; macOS lists the windows) and Help (macOS adds its menu search).
/// File → New File… starts a new file in the folder chosen in the tree.
#[gpui_kit::test]
fn the_menu_bar_is_a_mac_ides(cx: &mut TestAppContext) {
    let menus = crate::app::menus();
    let names: Vec<String> = menus.iter().map(|m| m.name.to_string()).collect();
    let items = |n: &str| menus.iter().find(|m| m.name == n).map(|m| m.items.iter().filter_map(|i| if let gpui_kit::MenuItem::Action { name, .. } = i { Some(name.to_string()) } else { None }).collect::<Vec<_>>()).unwrap_or_default();
    assert!(names.contains(&"Window".to_string()) && names.contains(&"Help".to_string()) && names.contains(&"Web".to_string()), "{names:?}");
    assert!(!names.contains(&"History".to_string()) && !names.contains(&"Bookmarks".to_string()), "{names:?}");
    assert_eq!(items("File")[..4], ["New File…", "New Window", "Open File…", "Open Folder…"]);
    assert!(!items("File").contains(&"New Tab".to_string()), "web tabs are in Web");
    assert!(items("Window").contains(&"Minimize".to_string()) && items("Help").contains(&"Ask Claude about Tern…".to_string()));
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"hi"}]), json!({})));
    frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("Tern.NewFile", window, cx))).unwrap();
    frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).files.edit.is_some()), "a new file's name box in the tree");
}

/// (0.11.1) In a project on another machine, the connection dialog says first where the connection opens (that machine,
/// or This device) and where it is kept; "Through <machine>" shows only for one that opens here; Copy to this device
/// keeps a copy here for every project (its password typed again).
#[gpui_kit::test]
fn a_remote_projects_connection_says_where_it_opens_and_is_kept(cx: &mut TestAppContext) {
    let mut st = db_state(json!([]));
    let mid = "d".repeat(64);
    st["settings"]["remoteMacs"] = json!([{"id": mid, "name": "Studio"}, {"id": "m-c", "name": "Mac C"}]);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| { let p = w.project_mut().unwrap(); p.root = crate::core::remote::join(&mid, "/home/me/shop"); p.name = "shop".into(); w.open_db(cx); }));
    frame(cx, h);
    click(cx, h, "db-add"); click(cx, h, "dbtype-mariadb");
    click(cx, h, "dbconnect");
    let first = drawn("dbopen-there") && drawn("dbopen-here") && drawn("dbconnect:ssh") && !drawn("dbconnect:m:m-c");
    click(cx, h, "dbconnect");
    // (0.11.2) each choice shows its name (they were empty boxes): wide enough for "This device"
    let wide = |n: &str| probe_at(n).is_some_and(|b| b.size.width > px(40.));
    assert!(wide("dbopen-there") && wide("dbopen-here"), "the choices show their names");
    let kept = cx.read(|cx| { let w = ws.read(cx); let d = w.db.dlg.as_ref().unwrap(); w.db_kept_words_pub(d.global, d.from_here) });
    click(cx, h, "dbopen-here");
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    click(cx, h, "dbconnect");
    let route = drawn("dbconnect:m:m-c");
    click(cx, h, "dbconnect");
    // a connection being edited: Copy to this device
    cx.update(|cx| ws.update(cx, |w, cx| { if let Some(d) = w.db.dlg.as_mut() { d.editing = Some("dbx".into()); d.from_here = false; } cx.notify(); }));
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let n = w.db.dlg.as_ref().unwrap().name.clone(); n.update(cx, |s, cx| s.set_value("Shop DB", window, cx)); let hst = w.db.dlg.as_ref().unwrap().host.clone(); hst.update(cx, |s, cx| s.set_value("127.0.0.1", window, cx)); })).unwrap();
    frame(cx, h);
    click(cx, h, "dbdlg-copy");
    let copy = cx.read(|cx| ws.read(cx).db.store.global.iter().find(|c| c.name == "Shop DB (copy)").cloned());
    assert!(first, "Opens on first; no route through a machine while it opens there");
    assert_eq!(kept, "Kept on Studio · project shop");
    assert!(route, "opening on this device: Through Mac C is offered");
    let copy = copy.expect("a copy kept here");
    assert!(copy.global && copy.from_here && copy.id != "dbx", "kept on this device for every project, as a new connection");
}

/// (0.9.9) A database connection chooses its own way: Directly, Through SSH, or Through a Tern machine.
#[gpui_kit::test]
fn a_database_connection_goes_through_a_machine_by_its_own_choice(cx: &mut TestAppContext) {
    let mut st = db_state(json!([]));
    st["settings"]["remoteMacs"] = json!([{"id": "m-office", "name": "Office server"}]);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.open_db(cx))); frame(cx, h);
    click(cx, h, "db-add"); click(cx, h, "dbtype-mariadb");
    assert!(cx.read(|cx| ws.read(cx).db.dlg.as_ref().unwrap().via.is_empty()), "directly by default (a database on this computer stays here)");
    // (0.11.3) one dropdown: Directly, Through SSH, Through <machine>
    click(cx, h, "dbconnect");
    assert!(probe_at("dbconnect:direct").is_some() && probe_at("dbconnect:ssh").is_some(), "the list opens");
    press(cx, h, "escape");
    assert!(cx.read(|cx| { let w = ws.read(cx); w.dd.is_none() && w.db.dlg.is_some() }), "Esc closes the list, not the dialog");
    click(cx, h, "dbconnect");
    click(cx, h, "dbconnect:m:m-office");
    assert!(cx.read(|cx| ws.read(cx).dd.is_none()), "a pick closes the list");
    // with SSH on the machine is chosen once, in SSH goes (review of 0.11.3)
    click(cx, h, "dbconnect"); click(cx, h, "dbconnect:ssh"); click(cx, h, "dbconnect"); clear_probes(); frame(cx, h);
    assert!(drawn("dbconnect:direct") && !drawn("dbconnect:m:m-office"), "no machine in Connect while SSH is on");
    click(cx, h, "dbconnect:direct"); click(cx, h, "dbconnect"); click(cx, h, "dbconnect:m:m-office");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let n = w.db.dlg.as_ref().unwrap().name.clone(); n.update(cx, |s, cx| s.set_value("Office DB", window, cx)); })).unwrap();
    click(cx, h, "dbdlg-save");
    let c = cx.read(|cx| ws.read(cx).db_conns().into_iter().find(|c| c.name == "Office DB")).expect("saved");
    assert_eq!((c.via.as_str(), c.ssh.is_none()), ("m-office", true));
    // the dialog closed some other way: its list goes with it, never a pick for a screen no longer there
    click(cx, h, "db-add"); click(cx, h, "dbtype-mariadb"); click(cx, h, "dbconnect");
    assert!(cx.read(|cx| ws.read(cx).dd.is_some()), "the list is open");
    cx.update(|cx| ws.update(cx, |w, cx| { w.db.dlg = None; cx.notify(); }));
    frame(cx, h); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).dd.is_none()), "the list went with its dialog");
}

/// (0.10.0) A database behind an SSH server only one of your machines reaches: "SSH goes: Through <machine>" (the
/// owner's choice, as a jump host); the SSH key or password stays here, the machine's name is kept to be said.
#[gpui_kit::test]
fn a_databases_ssh_goes_through_a_machine(cx: &mut TestAppContext) {
    let mut st = db_state(json!([]));
    st["settings"]["remoteMacs"] = json!([{"id": "m-office", "name": "Office server"}]);
    let (h, ws) = open(cx, st);
    frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.open_db(cx))); frame(cx, h);
    click(cx, h, "db-add"); click(cx, h, "dbtype-mariadb");
    click(cx, h, "dbconnect"); click(cx, h, "dbconnect:ssh");
    click(cx, h, "dbsshvia");
    assert!(probe_at("dbsshvia:").is_some() && probe_at("dbsshvia:m-office").is_some(), "SSH goes: Directly or through the machine");
    click(cx, h, "dbsshvia:m-office");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let d = w.db.dlg.as_ref().unwrap(); let (n, sh) = (d.name.clone(), d.ssh_host.clone()); n.update(cx, |s, cx| s.set_value("Prod", window, cx)); sh.update(cx, |s, cx| s.set_value("bastion", window, cx)); })).unwrap();
    click(cx, h, "dbdlg-save");
    let c = cx.read(|cx| ws.read(cx).db_conns().into_iter().find(|c| c.name == "Prod")).expect("saved");
    assert_eq!((c.via.as_str(), c.via_name.as_str(), c.ssh.as_ref().map(|s| s.host.as_str())), ("m-office", "Office server", Some("bastion")));
}

/// (0.10.0, B2) A project on another machine: the account chip says what that machine answers it uses (never only the
/// device's guess), the project's own choice says so, and its Project Settings has no network choices to make.
#[gpui_kit::test]
fn a_remote_projects_chip_says_the_machines_answer(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({}));
    st["projects"][0]["root"] = json!("tern://m-office/home/me/api");
    st["settings"]["remoteMacs"] = json!([{"id": "m-office", "name": "Office server", "claude": "Work"}]);
    // (B7) a network choice saved on it (an old version, or before it moved there) is dropped
    st["projects"][0]["net"] = json!({"machine": "m-studio", "name": "Studio Mac", "claude": true});
    let (h, ws) = open(cx, st);
    frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).project().unwrap().net.is_none()), "(B7) a project on another machine uses that machine's network");
    let chip = |cx: &mut TestAppContext| cx.read(|cx| { let w = ws.read(cx); w.acct_of(w.project().unwrap()) });
    cx.update(|cx| ws.update(cx, |w, _| { w.remote.machine_acct.insert("m-office".into(), "its own sign-in".into()); }));
    assert_eq!(chip(cx), "its own sign-in · on Office server", "the machine's answer wins over what was sent there");
    cx.update(|cx| ws.update(cx, |w, _| { if let Some(p) = w.saved.projects.first_mut() { p.claude_key = Some(String::new()); } }));
    assert_eq!(chip(cx), "Office server's own sign-in (this project)");
    cx.update(|cx| ws.update(cx, |w, cx| w.open_proj_dlg("p", cx))); frame(cx, h);
    assert!(probe_at("proj-dlg").is_some() && probe_at("net").is_none() && probe_at("acct-p").is_some(), "Project Settings: account choices, its machine's network as words");
}

/// (0.10.0) Settings → Claude → Tool calls: "One line" shows a closed tool call as its head alone (name and what it did);
/// "Preview" (the default) keeps the short preview of what it gave back under it.
#[gpui_kit::test]
fn tool_calls_can_be_one_line_each(cx: &mut TestAppContext) {
    let tool = json!({"kind":"tool","id":"t1","name":"Bash","summary":"Check the CI result","state":"done","input":{"command":"gh run view"},"result":"success\ntest: success\nlinux: success"});
    let (h, ws) = open(cx, state(json!([{"kind":"user","text":"go"}, tool]), json!({})));
    frame(cx, h);
    assert!(probe_at("tool-preview-t1").is_some(), "Preview: what it gave back, in short");
    cx.update(|cx| ws.update(cx, |w, cx| { w.saved.settings.tool_one_line = true; w.chat.dirty = true; cx.notify(); }));
    clear_probes(); frame(cx, h);
    assert!(probe_at("tool-preview-t1").is_none(), "One line: the head alone");
}

/// (0.10.0) When Claude answers a message in its thinking (no reply text before your next message), that thinking is
/// shown open; ordinary thinking stays closed.
#[test]
fn an_answer_written_in_thinking_is_shown_open() {
    use crate::core::claude::Msg;
    let u = |t: &str| Msg::User { text: t.into(), images: vec![] };
    let th = |t: &str| Msg::Thinking { text: t.into(), streaming: false, open: false, ms: Some(10), t0: None };
    let tx = |t: &str| Msg::Text { text: t.into(), streaming: false, open: false };
    let l: crate::core::claude::Msgs = vec![u("how long?"), th(""), th("About 3 hours."), u("ok"), th("Let me check."), tx("Here it is.")].into();
    assert!(crate::ui::chat::answer_in_thinking(&l, 2), "the only answer");
    assert!(!crate::ui::chat::answer_in_thinking(&l, 1), "empty thinking");
    assert!(!crate::ui::chat::answer_in_thinking(&l, 4), "there is a reply after it");
}

/// (0.10.1, owner's report) Click a folder in the tree, ⌘⇧F, type: Find in Files searches that folder (nothing was
/// shown). The folder here is one .gitignore lists, as an installed component is.
#[gpui_kit::test]
fn find_in_files_from_a_clicked_folder_searches_that_folder(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, mut st) = sx_project("finddir", &[(".gitignore", "component/\n"), ("a.txt", "needle outside\n"), ("component/VOT/src/s.php", "<?php // needle inside\n"), ("component/VOT/readme.md", "needle too\n")], &[]);
    // Settings → Editor → "Skip files listed in .gitignore" is on: a folder asked for by name is searched all the same
    st["settings"]["searchSkipGitignored"] = json!(true);
    let (h, ws) = open(cx, st); frame(cx, h);
    let dir = format!("{root}/component/VOT");
    // as a person does: open component, click VOT (the tree has the keyboard), then the shortcut
    let comp = format!("{root}/component");
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.files_click(&comp, true, false, false, window, cx); })).unwrap(); frame(cx, h);
    { let d2 = dir.clone(); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.files_click(&d2, true, false, false, window, cx); })).unwrap(); } frame(cx, h);
    assert_eq!(cx.read(|cx| ws.read(cx).project().and_then(|p| p.sel_dir.clone())), Some(dir.clone()), "the clicked folder is the selected one");
    press(cx, h, "cmd-shift-f"); frame(cx, h);
    let (tab, scope) = cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.tab.clone(), o.scope.clone())).unwrap_or_default());
    assert_eq!((tab.as_str(), scope.as_deref()), ("text", Some(dir.as_str())), "Find in Files opens for that folder");
    input(cx, h, "needle");
    let q = cx.read(|cx| ws.read(cx).overlay.as_ref().and_then(|o| o.input.clone()).map(|i| i.read(cx).value().to_string()));
    assert_eq!(q.as_deref(), Some("needle"), "what is typed goes into the search box");
    sx_wait(cx, h, &ws, "the search", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done));
    let files: Vec<String> = cx.read(|cx| { let mut v: Vec<String> = ws.read(cx).overlay.as_ref().unwrap().sr.hits.iter().map(|h| h.path.trim_start_matches(&format!("{root}/")).to_string()).collect(); v.sort(); v.dedup(); v });
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(files, vec!["component/VOT/readme.md".to_string(), "component/VOT/src/s.php".to_string()], "the matches of that folder, and only those");
}

/// Developer check on a real project: TERN_DBG_ROOT=/project TERN_DBG_SUB=component/VOT TERN_DBG_Q=word
/// cargo test --features ui dbg_find_in_a_real_folder -- --ignored --nocapture --test-threads=1
#[gpui_kit::test]
#[ignore]
fn dbg_find_in_a_real_folder(cx: &mut TestAppContext) {
    let (Ok(root), Ok(sub), Ok(q)) = (std::env::var("TERN_DBG_ROOT"), std::env::var("TERN_DBG_SUB"), std::env::var("TERN_DBG_Q")) else { return };
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(root);
    let (h, ws) = open(cx, st); frame(cx, h);
    let mut at = root.clone();
    for part in sub.split('/') { at = format!("{at}/{part}"); let a2 = at.clone(); cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.files_click(&a2, true, false, false, window, cx); })).unwrap(); frame(cx, h); }
    println!("DBG sel_dir {:?}", cx.read(|cx| ws.read(cx).project().and_then(|p| p.sel_dir.clone())));
    press(cx, h, "cmd-shift-f"); frame(cx, h);
    println!("DBG overlay {:?}", cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.kind.clone(), o.tab.clone(), o.scope.clone(), o.fixed))));
    input(cx, h, &q);
    println!("DBG query {:?}", cx.read(|cx| ws.read(cx).overlay.as_ref().and_then(|o| o.input.clone()).map(|i| i.read(cx).value().to_string())));
    let t0 = std::time::Instant::now();
    while t0.elapsed() < std::time::Duration::from_secs(20) { frame(cx, h); cx.executor().advance_clock(std::time::Duration::from_millis(200)); cx.run_until_parked(); if cx.read(|cx| ws.read(cx).overlay.as_ref().is_some_and(|o| o.sr.done)) { break } std::thread::sleep(std::time::Duration::from_millis(30)); }
    println!("DBG result {:?}", cx.read(|cx| ws.read(cx).overlay.as_ref().map(|o| (o.sr.done, o.sr.searching, o.sr.hits.len(), o.sr.rows.len(), o.sr.ferr.clone(), o.sr.note.clone(), o.sr.searched))));
}

/// (0.10.1, owner's report) A menu opened where the window has no room below it (the tree's ⋯ or right-click near the
/// bottom) is moved up: every item is inside the window (the last ones were cut off).
#[gpui_kit::test]
fn a_menu_opened_at_the_bottom_stays_inside_the_window(cx: &mut TestAppContext) {
    let (root, st) = sx_project("menufit", &[("a.txt", "x\n"), ("b/c.txt", "y\n")], &[]);
    let (h, ws) = open_sized(cx, st, 1200., 1000.); frame(cx, h);
    let f = format!("{root}/a.txt");
    cx.update(|cx| ws.update(cx, |w, cx| { w.files.sel = vec![f.clone()]; w.files.menu = Some((vec![f.clone()], point(px(300.), px(980.)))); cx.notify(); }));
    clear_probes(); frame(cx, h); frame(cx, h);
    let items: Vec<(String, gpui_kit::Bounds<gpui_kit::Pixels>)> = crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(k, _)| k.starts_with("fm-")).map(|(k, b)| (k.clone(), *b)).collect());
    let _ = std::fs::remove_dir_all(&root);
    assert!(items.len() >= 8, "the menu is drawn: {:?}", items.iter().map(|x| &x.0).collect::<Vec<_>>());
    for (k, b) in &items { assert!(b.origin.y >= px(0.) && b.origin.y + b.size.height <= px(1000.), "{k} is inside the window: {b:?}"); }
}

/// (0.10.1) A filter left on from an earlier search (a file mask, whole words…) hid every result with only "No results"
/// to show for it: the popup now says which filters are on, and Clear takes them off and searches again.
#[gpui_kit::test]
fn find_in_files_says_which_filters_hide_the_results(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("findfilter", &[("src/s.php", "<?php // needle\n")], &[]);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("FindInPath", window, cx))).unwrap(); frame(cx, h);
    // a mask from before: only JavaScript files
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { if let Some(m) = w.overlay.as_ref().and_then(|o| o.sr.mask.clone()) { m.update(cx, |s, cx| s.set_value("*.js", window, cx)); } })).unwrap(); frame(cx, h);
    input(cx, h, "needle");
    sx_wait(cx, h, &ws, "the search", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && !o.sr.searching));
    clear_probes(); frame(cx, h);
    let (nhits, mask) = cx.read(|cx| { let o = ws.read(cx).overlay.as_ref().unwrap(); (o.sr.hits.len(), o.sr.mask.as_ref().map(|m| m.read(cx).value().to_string())) });
    assert!(nhits == 0 && probe_at("find-filters").is_some() && probe_at("find-clear").is_some(), "nothing found, and the popup says the mask is on: hits {nhits}, mask {mask:?}, notice {:?}, empty {:?}", probe_at("find-filters").is_some(), probe_at("sr-empty").is_some());
    click(cx, h, "find-clear");
    sx_wait(cx, h, &ws, "the search again", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && o.sr.hits.len() == 1));
    let _ = std::fs::remove_dir_all(&root);
}

/// (0.10.1, owner's report) A file mask or a search text holding a character nobody sees (Shift+Space on a Persian
/// keyboard types a zero-width non-joiner) hid every result while the boxes looked right: such characters are no mask,
/// and are dropped from the two ends of what is searched for.
#[gpui_kit::test]
fn find_in_files_ignores_characters_nobody_sees(cx: &mut TestAppContext) {
    let _q = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (root, st) = sx_project("findzw", &[("src/s.php", "<?php // needle\n")], &[]);
    let (h, ws) = open(cx, st); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.run_keymap_action("FindInPath", window, cx))).unwrap(); frame(cx, h);
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { if let Some(m) = w.overlay.as_ref().and_then(|o| o.sr.mask.clone()) { m.update(cx, |s, cx| s.set_value("\u{200c}", window, cx)); } })).unwrap(); frame(cx, h);
    input(cx, h, "\u{200c}needle\u{200c}");
    sx_wait(cx, h, &ws, "the search", |w, _| w.overlay.as_ref().is_some_and(|o| o.sr.done && !o.sr.searching));
    let n = cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sr.hits.len());
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(n, 1, "found: the unseen characters filter nothing");
}

// ---------------------------------------------------------------- (0.13.0) recent projects and machines

/// (0.13.0) Recent projects: a closed project is first in Recent; the welcome screen shows the last 5 and More…;
/// Switch Project lists the open ones, then Recent, filtered as you type; File → Open Recent has the last 10 by name
/// and Clear Menu; Remove from Recent by ✕ (touch) and by right-click; Clear Recent; a folder that is gone says "not
/// found" and does not open; the list is in the saved state.
#[gpui_kit::test]
fn recent_projects_open_from_the_welcome_switch_project_and_the_menu(cx: &mut TestAppContext) {
    let base = std::env::temp_dir().join(format!("tern-recent-{}", std::process::id())); let _ = std::fs::remove_dir_all(&base);
    let (shop, api, gone) = (base.join("shop"), base.join("api"), base.join("gone"));
    for d in [&shop, &api] { std::fs::create_dir_all(d).unwrap(); }
    let s = |p: &std::path::PathBuf| p.to_string_lossy().to_string();
    let mut st = state(json!([]), json!({}));
    st["recentProjects"] = json!([{"root": s(&shop), "name": "shop", "at": 3}, {"root": s(&api), "name": "api", "at": 2}, {"root": s(&gone), "name": "gone", "at": 1}]);
    // (0.13.0: these opens are about recent projects; where they open (This Tab / New Tab) is tested in
    // uitests_wins; 0.14.1: This Window, 0.14.2 This Tab, takes the place of the project shown, which goes to Recent)
    st["settings"]["openIn"] = json!("this-tab");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    // the open project is known to Recent; File → Open Recent lists them by name, then Clear Menu
    let menu: Vec<String> = crate::ui::recentui::MENU_HERE.with(|m| m.borrow().iter().map(|x| x.0.clone()).collect());
    assert_eq!(menu, vec!["shop", "api", "gone", "proj"], "the menu's names");
    // closing the project: the welcome screen, with it first in Recent
    cx.update(|cx| ws.update(cx, |w, cx| { w.close_project_pub("p"); cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).project().is_none()));
    assert_eq!(cx.read(|cx| ws.read(cx).saved.recent[0].name.clone()), "proj", "a closed project comes first");
    assert!(drawn("wr-0") && drawn("wr-3") && drawn("wr-more") && drawn("open-folder-big"), "the welcome screen's recent projects");
    // the folder that is gone: "not found" (looked for in the background), and it does not open
    wait_for(cx, h, "the gone folder looked for", |cx| cx.read(|cx| ws.read(cx).remote.recent.gone.contains(&s(&gone))));
    assert_eq!(cx.read(|cx| ws.read(cx).recent_state(&ws.read(cx).saved.recent[3].clone())).as_deref(), Some("not found"));
    click(cx, h, "wr-3");
    assert!(cx.read(|cx| ws.read(cx).project().is_none()), "nothing opened for a folder that is gone");
    // a tap opens one
    click(cx, h, "wr-1");
    assert_eq!(cx.read(|cx| ws.read(cx).project().map(|p| p.root.clone())), Some(s(&shop)));
    assert_eq!(crate::ui::recentui::MENU_HERE.with(|m| m.borrow()[0].0.clone()), "shop", "the menu follows");
    // Switch Project: the open one first, then Recent; typing filters; Enter opens the first row
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("switcher", window, cx))).unwrap();
    frame(cx, h);
    let rows = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).switcher_rows(cx).iter().map(|r| match r { crate::ui::overlays::SwRow::Open(i) => format!("open:{}", ws.read(cx).saved.projects[*i].name), crate::ui::overlays::SwRow::Recent(r) => format!("recent:{}", r.name), crate::ui::overlays::SwRow::OpenFolder => "folder".into() }).collect::<Vec<_>>());
    assert_eq!(rows(cx), vec!["open:shop", "recent:proj", "recent:api", "recent:gone", "folder"]);
    assert!(drawn("swr-0") && drawn("swr-0-x") && drawn("sw-clear"), "Recent rows with their ✕ and Clear Recent");
    input(cx, h, "api");
    assert_eq!(rows(cx), vec!["recent:api", "folder"], "filtered as you type");
    press(cx, h, "enter");
    assert_eq!(cx.read(|cx| ws.read(cx).project().map(|p| p.name.clone())), Some("api".into()), "Enter opens it");
    // Remove from Recent: ✕ on the row, and right-click → Remove from Recent
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.open_overlay("switcher", window, cx))).unwrap();
    assert_eq!(rows(cx), vec!["open:api", "recent:shop", "recent:proj", "recent:gone", "folder"], "api took shop's place (This Tab)");
    click(cx, h, "swr-2-x");
    assert!(!cx.read(|cx| ws.read(cx).saved.recent.iter().any(|r| r.name == "gone")), "removed by ✕");
    mouse(cx, h, "swr-1", gpui_kit::MouseButton::Right, 1);
    click(cx, h, "rm-remove");
    assert!(!cx.read(|cx| ws.read(cx).saved.recent.iter().any(|r| r.name == "proj")), "removed by right-click");
    // Clear Recent (the welcome screen's Clear, the menu's Clear Menu): the list and the menu are empty
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; while let Some(a) = w.saved.active_id.clone() { w.close_project_pub(&a); } cx.notify(); }));
    click(cx, h, "wr-clear");
    assert!(cx.read(|cx| ws.read(cx).saved.recent.is_empty()) && crate::ui::recentui::MENU_HERE.with(|m| m.borrow().is_empty()));
    let _ = std::fs::remove_dir_all(&base);
}

/// (0.13.0) A machine is connected with no folder forced and stays connected (also when its last project closes)
/// until Disconnect; the globe's menu is the one machine list (Open Folder…, Terminal, Docker, ⏏ Disconnect, its own
/// recent projects); Open Folder… asks "Where"; Docker lists it with no project of it open; a recent project of a
/// machine not connected connects it and opens.
#[gpui_kit::test]
fn a_machine_stays_connected_with_no_project_and_the_globe_lists_it(cx: &mut TestAppContext) {
    let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = crate::core::remote::testkit::home("ui-machines", "/usr/bin/false");
    let shop = home.dir.join("shop"); std::fs::create_dir_all(&shop).unwrap();
    let mut st = state(json!([{"kind":"user","text":"hi"}]), json!({})); st["settings"]["openIn"] = json!("this-tab");
    let (h, ws) = open(cx, st);
    frame(cx, h);
    let _ = crate::core::remote::take_ui();
    // Connect: "Connected to Home Mac" over its folders, Done leaves it connected with no project of it
    click(cx, h, "connect-mac");
    let idi = cx.read(|cx| ws.read(cx).remote.dlg.as_ref().unwrap().id.clone());
    let hid = home.id.clone();
    cx.update_window(h, |_, window, cx| idi.update(cx, |s, cx| s.set_value(hid.clone(), window, cx))).unwrap();
    click(cx, h, "rc-go");
    wait_for(cx, h, "its folders", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.browse.as_ref()).is_some_and(|b| b.1.as_ref().is_some_and(|r| r.is_ok()))));
    click(cx, h, "rb-done");
    assert!(cx.read(|cx| ws.read(cx).overlay.is_none()));
    let online = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).remote.states.get(&home.id).is_some_and(|s| s.online()));
    assert!(online(cx) && cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().any(|m| m.id == home.id && m.linked)), "connected, and kept so for the next start");
    assert!(!cx.read(|cx| ws.read(cx).saved.projects.iter().any(|p| crate::core::remote::is_remote(&p.root))), "no folder forced");
    // Docker lists it though no project of it is open
    assert!(cx.read(|cx| ws.read(cx).dk_places().iter().any(|p| p.0 == format!("m:{}", home.id))), "a Docker place");
    // the globe's menu: its row with Open Folder…, Terminal, Docker, ⏏ Disconnect
    let i = cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().position(|m| m.id == home.id)).unwrap();
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.menu = true; cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    for k in ["open", "term", "docker", "off"] { assert!(drawn(&format!("rmac-{k}-{i}")), "rmac-{k}-{i}"); }
    click(cx, h, &format!("rmac-term-{i}"));
    assert!(cx.read(|cx| ws.read(cx).terms.iter().any(|t| t.cwd.starts_with(&crate::core::remote::join(&home.id, "/")))), "a terminal on the machine");
    // Open Folder… on it: "Where" chooses the place; open its shop folder
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.menu = true; cx.notify(); }));
    click(cx, h, &format!("rmac-open-{i}"));
    assert!(drawn("rb-where") && cx.read(|cx| ws.read(cx).remote.dlg.as_ref().is_some_and(|d| d.pick)), "Where");
    let shop_path = crate::core::remote::join(&home.id, &shop.to_string_lossy());
    cx.update(|cx| ws.update(cx, |w, cx| w.remote_browse(&shop_path, cx)));
    wait_for(cx, h, "the shop folder", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.browse.as_ref()).is_some_and(|b| b.0 == shop_path && b.1.is_some())));
    click(cx, h, "rb-open");
    assert_eq!(cx.read(|cx| ws.read(cx).project().map(|p| p.root.clone())), Some(shop_path.clone()));
    let r0 = cx.read(|cx| ws.read(cx).saved.recent[0].clone());
    assert_eq!((r0.root.as_str(), r0.machine.as_str()), (shop_path.as_str(), "Home Mac"), "remembered with its machine");
    // "Where" → this device: its folders, read in the background
    let local = home.dir.join("here"); std::fs::create_dir_all(local.join("inside")).unwrap();
    let lp = local.to_string_lossy().to_string();
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_folder_on(None, window, cx); w.local_browse(&lp, cx); })).unwrap();
    wait_for(cx, h, "this device's folders", |cx| cx.read(|cx| ws.read(cx).remote.dlg.as_ref().and_then(|d| d.browse.as_ref()).is_some_and(|b| b.1.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|v| v.iter().any(|e| e.name == "inside"))))));
    assert!(drawn("rb-finder"), "Choose in Finder… for this device");
    cx.update(|cx| ws.update(cx, |w, cx| { w.overlay = None; w.remote.dlg = None; cx.notify(); }));
    // its last project closes: the machine stays connected
    let pid = cx.read(|cx| ws.read(cx).project().unwrap().id.clone());
    cx.update(|cx| ws.update(cx, |w, cx| { w.close_project_pub(&pid); cx.notify(); }));
    for _ in 0..20 { wait_for(cx, h, "", |_| true); std::thread::sleep(std::time::Duration::from_millis(30)); }
    assert!(online(cx) && !crate::core::remote::is_disconnected(&home.id), "still connected with no project of it");
    // no project open at all: its Docker and a terminal on it, from the globe, on the welcome screen
    cx.update(|cx| ws.update(cx, |w, cx| { w.close_project_pub("p"); w.terms.clear(); w.show_term = false; w.remote.menu = true; cx.notify(); }));
    click(cx, h, &format!("rmac-docker-{i}"));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).project().is_none()) && drawn("welcome-back") && drawn("dkp-1"), "its Docker with no project open");
    click(cx, h, "welcome-back");
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.menu = true; cx.notify(); }));
    click(cx, h, &format!("rmac-term-{i}"));
    let tid = cx.read(|cx| ws.read(cx).terms.last().map(|t| t.id.clone())).expect("a terminal");
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(drawn(&format!("tt-{tid}")) && drawn("open-folder-big"), "a terminal on it below the welcome screen");
    // its recent project is under it in the globe's menu; ⏏ Disconnect
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.menu = true; cx.notify(); }));
    crate::ui::kit::PROBES.with(|p| p.borrow_mut().clear()); frame(cx, h);
    assert!(drawn(&format!("rmac-r-{i}-0")), "its own recent project");
    click(cx, h, &format!("rmac-off-{i}"));
    wait_for(cx, h, "disconnected", |cx| !online(cx));
    assert!(crate::core::remote::is_disconnected(&home.id) && cx.read(|cx| !ws.read(cx).saved.settings.remote_macs.iter().any(|m| m.id == home.id && m.linked)), "not connected again by itself, also at the next start");
    // (review 0.13.0) kept in the saved state, so the next start does not connect it even with a project of it open
    assert!(cx.read(|cx| ws.read(cx).saved.settings.remote_macs.iter().any(|m| m.id == home.id && m.disconnected)), "Disconnect is saved");
    // its recent project, offline: dimmed "offline"; a tap connects and opens it
    let r = cx.read(|cx| ws.read(cx).saved.recent.iter().find(|r| r.root == shop_path).cloned().unwrap());
    assert_eq!(cx.read(|cx| ws.read(cx).recent_state(&r)).as_deref(), Some("offline"));
    cx.update(|cx| ws.update(cx, |w, cx| { w.remote.menu = true; cx.notify(); }));
    click(cx, h, &format!("rmac-r-{i}-0"));
    wait_for(cx, h, "connected again and opened", |cx| cx.read(|cx| ws.read(cx).project().is_some_and(|p| p.root == shop_path)));
    assert!(online(cx));
    crate::core::remote::drop_link(&home.id); let _ = crate::core::remote::take_ui();
    let _ = std::fs::remove_dir_all(&home.dir);
}

/// (0.15.0) A project folder with a git repository, no .gitignore, its tracked files committed, and `n` new files under
/// `folder` (500 per subfolder): the owner's ~/ai-lab (a .venv of 25,665 files no .gitignore names).
fn untidy_repo(tag: &str, folders: &[(&str, usize)]) -> String {
    let root = std::env::temp_dir().join(format!("tern-uitest-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(root.join("app")).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    std::fs::write(root.join("app/main.py"), "print(1)\n").unwrap();
    let git = |a: &[&str]| { let o = std::process::Command::new("git").args(["-c", "user.email=t@t", "-c", "user.name=t", "-c", "commit.gpgsign=false"]).args(a).current_dir(&root).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)); };
    git(&["init", "-q"]); git(&["add", "."]); git(&["commit", "-qm", "init"]);
    std::fs::write(root.join("app/main.py"), "print(2)\n").unwrap();
    for (f, n) in folders { for i in 0..*n { let sub = root.join(f).join(format!("d{}", i / 500)); if i % 500 == 0 { std::fs::create_dir_all(&sub).unwrap(); } std::fs::write(sub.join(format!("m{i}.py")), "x = 1\n").unwrap(); } }
    assert!(!root.join(".gitignore").exists());
    root.to_string_lossy().to_string()
}

/// (0.15.0) A repository with no .gitignore and 30,000 new files (25,000 in .venv, 5,000 in a folder of unknown name)
/// opens and switches as fast as a normal project: git gives each folder as one entry, read off the window's thread,
/// the tree shows them as new, and nothing depends on .gitignore. Measured, with a generous bound.
#[gpui_kit::test]
fn a_huge_untracked_folder_opens_and_switches_as_fast_as_a_normal_project(cx: &mut TestAppContext) {
    let big = untidy_repo("ailab", &[(".venv/lib/site-packages", 25_000), ("experiments_out", 5_000)]);
    let small = untidy_repo("tidy", &[]);
    let mut st = state(json!([]), json!({}));
    let p0 = st["projects"][0].clone();
    let mut p1 = p0.clone(); p1["id"] = json!("big"); p1["name"] = json!("ai-lab"); p1["root"] = json!(big); p1["sessions"] = json!([]); p1["panes"] = json!([]);
    let mut p2 = p0.clone(); p2["id"] = json!("small"); p2["name"] = json!("tidy"); p2["root"] = json!(small); p2["sessions"] = json!([]); p2["panes"] = json!([]);
    st["projects"] = json!([p1, p2]); st["activeId"] = json!("big");
    let t0 = std::time::Instant::now();
    let (h, ws) = open(cx, st);
    let git_of = |cx: &mut TestAppContext, id: &str| cx.read(|cx| ws.read(cx).saved.projects.iter().find(|p| p.id == id).map(|p| p.git.clone()).unwrap());
    wait_for(cx, h, "git's status of ai-lab", |cx| !git_of(cx, "big").is_empty());
    let opened = t0.elapsed();
    let g = git_of(cx, "big");
    assert_eq!(g.len(), 3, "one entry per new folder and the changed file: {:?}", g.iter().collect::<Vec<_>>());
    assert_eq!(g.code(&format!("{big}/.venv/lib/site-packages/d3/m1600.py")), Some("?"), "a file in the folder still shows as new");
    assert_eq!(g.code(&format!("{big}/app/main.py")), Some("M"));
    clear_probes(); frame(cx, h);
    assert!(drawn("gi-add"), "Add .venv to .gitignore? is offered (once, never needed)");
    let switch = |cx: &mut TestAppContext, id: &str| { let t = std::time::Instant::now(); cx.update(|cx| ws.update(cx, |w, cx| { w.saved.active_id = Some(id.into()); w.refresh_project(); cx.notify(); })); frame(cx, h); frame(cx, h); t.elapsed() };
    let (mut to_big, mut to_small) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    for _ in 0..5 { to_small = to_small.max(switch(cx, "small")); to_big = to_big.max(switch(cx, "big")); }
    eprintln!("opened in {opened:?}; switching: to ai-lab at most {to_big:?}, to the tidy project at most {to_small:?}");
    assert!(opened < std::time::Duration::from_secs(10), "opened in {opened:?}");
    assert!(to_big < std::time::Duration::from_millis(1500) && to_big < to_small * 4 + std::time::Duration::from_millis(400), "switching to ai-lab {to_big:?}, to the tidy project {to_small:?}");
    // Not now: never asked again for that folder
    click(cx, h, "gi-no"); clear_probes(); frame(cx, h);
    assert!(!drawn("gi-add"));
    assert!(cx.read(|cx| ws.read(cx).project().is_some_and(|p| p.gitignore_asked == vec![".venv".to_string()])));
    assert!(!std::path::Path::new(&big).join(".gitignore").exists(), "Not now changes nothing");
    let _ = std::fs::remove_dir_all(&big); let _ = std::fs::remove_dir_all(&small);
}

/// (0.15.0) Writing 10,000 files reads git's status a bounded number of times: in a .venv (a dependency folder, by name)
/// or in a folder git already gives as new, none; anywhere else, once a second at most.
#[gpui_kit::test]
fn writing_ten_thousand_files_reads_git_a_bounded_number_of_times(cx: &mut TestAppContext) {
    let root = untidy_repo("storm", &[(".venv", 10), ("out", 10)]);
    let mut st = state(json!([]), json!({})); st["projects"][0]["root"] = json!(root);
    let (h, ws) = open(cx, st);
    wait_for(cx, h, "git's status", |cx| cx.read(|cx| ws.read(cx).project().is_some_and(|p| p.git.len() == 3)));
    let reads = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).tree.git_reads);
    let storm = |cx: &mut TestAppContext, folder: &str| {
        for b in 0..40 {
            let paths: Vec<String> = (0..250).map(|i| { let n = b * 250 + i; let p = format!("{root}/{folder}/s{}/f{n}.py", n / 500); let _ = std::fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()); std::fs::write(&p, "x").unwrap(); p }).collect();
            cx.update(|cx| ws.update(cx, |w, cx| w.fs_apply(&root, &paths, false, false, cx)));
            cx.executor().advance_clock(std::time::Duration::from_millis(100)); cx.run_until_parked(); frame(cx, h);
        }
        for _ in 0..3 { cx.executor().advance_clock(std::time::Duration::from_millis(600)); cx.run_until_parked(); frame(cx, h); }
    };
    // (the reads asked for while the window opened are done first)
    for _ in 0..3 { cx.executor().advance_clock(std::time::Duration::from_millis(1100)); cx.run_until_parked(); frame(cx, h); }
    wait_for(cx, h, "no read waiting", |cx| cx.read(|cx| { let t = &ws.read(cx).tree; t.git_busy.is_empty() && t.git_due.is_empty() && t.git_later.is_empty() }));
    let n0 = reads(cx);
    storm(cx, ".venv/lib"); storm(cx, "out/more");
    assert_eq!(reads(cx), n0, "10,000 files in .venv and 10,000 in a folder already new: no read of git's status");
    storm(cx, "src/gen");
    let n = reads(cx) - n0;
    // 40 batches over ~4 s of the test clock: once a second at most, and the last one
    assert!((1..=7).contains(&n), "10,000 new files in a tracked place: {n} reads");
    wait_for(cx, h, "the new folder shows", |cx| cx.read(|cx| ws.read(cx).project().is_some_and(|p| p.git.code(&format!("{root}/src/gen/s3/f1600.py")) == Some("?"))));
    let _ = std::fs::remove_dir_all(&root);
}
