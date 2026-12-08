//! Headless UI tests: the real Workspace in a test window, driven with real mouse and keyboard events
//! (gpui-kit's test harness). Run with: cargo test uitests -- --test-threads=1
use crate::ui::shell::Workspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{point, px, size, AnyWindowHandle, AppContext, ElementId, Entity, SharedString, TestAppContext};
use serde_json::json;

pub fn state(msgs: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
    let root = std::env::temp_dir().join("tern-uitest-proj"); let _ = std::fs::create_dir_all(&root);
    let _ = std::fs::write(root.join("a.py"), "def a():\n    return 1\n");
    let mut sess = json!({"id": "s", "title": "Test", "mode": "acceptEdits", "msgs": msgs, "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 1});
    if let (Some(o), Some(e)) = (sess.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } }
    json!({"projects": [{"id": "p", "name": "proj", "root": root.to_string_lossy(), "color": "#7aa2ff", "tabs": [], "sessions": [sess], "activeSession": "s", "split": "1", "panes": ["s"]}],
        "activeId": "p", "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "acceptEdits", "claudeEngine": "stream"}, "layout": {"tree": 264, "claude": 600, "term": 240, "claudeDock": "side", "claudeH": 320}, "showTree": true})
}

pub fn open(cx: &mut TestAppContext, st: serde_json::Value) -> (AnyWindowHandle, Entity<Workspace>) {
    let f = std::env::temp_dir().join(format!("tern-uitest-{}.json", std::process::id()));
    std::fs::write(&f, st.to_string()).unwrap();
    std::env::set_var("TERN_NATIVE_STATE", &f);
    std::env::set_var("TERN_NO_ENGINE", "1"); // never reach a real Claude from UI tests
    cx.update(|cx| { gpui_kit::init(cx); gpui_component::init(cx); crate::ui::shell::bind_keys(cx); crate::ui::chat::bind_keys(cx); crate::ui::overlays::bind_keys(cx);
        let _ = cx.text_system().add_fonts(crate::assets::FONTS.iter().map(|b| std::borrow::Cow::Borrowed(*b)).collect()); });
    let mut ws = None;
    let h = cx.open_window(size(px(1440.), px(900.)), |window, cx| { let w = cx.new(|cx| Workspace::new(None, window, cx)); ws = Some(w.clone()); gpui_component::Root::new(w, window, cx) });
    cx.run_until_parked();
    (h.into(), ws.unwrap())
}
fn id(s: &str) -> ElementId { ElementId::Name(SharedString::from(s.to_string())) }
fn frame(cx: &mut TestAppContext, h: AnyWindowHandle) { cx.update_window(h, |_, window, cx| window.render_frame(cx)).unwrap(); cx.run_until_parked(); cx.update_window(h, |_, window, cx| window.render_frame(cx)).unwrap(); }
fn draft(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String { cx.read(|cx| ws.read(cx).panes_ui.get("s").map(|u| u.input.read(cx).value().to_string()).unwrap_or_default()) }
fn focus_box(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>) {
    cx.update_window(h, |_, window, cx| { window.activate_window(); window.click(id("input-state"), cx); }).unwrap();
    frame(cx, h);
    let _ = ws;
}
fn input(cx: &mut TestAppContext, h: AnyWindowHandle, t: &str) { cx.update_window(h, |_, window, cx| window.input(t, cx)).unwrap(); cx.run_until_parked(); }
fn press(cx: &mut TestAppContext, h: AnyWindowHandle, k: &str) { cx.update_window(h, |_, window, cx| window.press(k, cx)).unwrap(); cx.run_until_parked(); frame(cx, h); }

#[gpui_kit::test]
fn selecting_across_messages_copies_the_text(cx: &mut TestAppContext) {
    let (h, _ws) = open(cx, state(json!([{"kind":"user","text":"first question"},{"kind":"text","text":"Alpha answer line."},{"kind":"user","text":"second question"},{"kind":"text","text":"Omega answer line."}]), json!({})));
    frame(cx, h);
    let pr = |k: &str| crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.contains(k)).map(|(_, b)| *b)).unwrap_or_else(|| panic!("{k} not drawn"));
    let (a, b) = (pr("s:1:md"), pr("s:3:md"));
    cx.update_window(h, |_, window, cx| window.drag(point(a.origin.x + px(1.), a.origin.y + px(6.)), point(b.origin.x + b.size.width - px(2.), b.origin.y + b.size.height - px(4.)), cx)).unwrap();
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
    assert_eq!(cx.read(|cx| ws.read(cx).panes_ui["s"].picker), Some("model"));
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
    cx.update_window(h, |_, window, cx| window.drag(point(a.origin.x - px(8.), a.origin.y + px(6.)), point(b.origin.x + b.size.width + px(6.), b.origin.y + px(6.)), cx)).unwrap();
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
    cx.update_window(h, |_, window, cx| window.drag(point(a.origin.x - px(120.), a.origin.y + px(6.)), point(b.origin.x + b.size.width + px(100.), b.origin.y + px(6.)), cx)).unwrap();
    cx.run_until_parked();
    let clip = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    assert!(clip.starts_with("Alpha") && clip.contains("Omega answer line") && !clip.contains("first question"), "copied: {clip:?}");
}
