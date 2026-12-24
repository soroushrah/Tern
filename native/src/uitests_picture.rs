//! (0.18.1) A picture anywhere in a chat is whole and stays in its own box: a very tall one ran out of its message, over
//! what came below.
use crate::ui::shell::Workspace;
use crate::uitests::*;
use gpui_kit::{AnyWindowHandle, Bounds, Entity, Pixels, TestAppContext, px};
use serde_json::json;

/// A picture of this size, as a message has it.
fn pic(w: u32, h: u32) -> String {
    use base64::Engine; let mut b = std::io::Cursor::new(vec![]); image::DynamicImage::new_rgb8(w, h).write_to(&mut b, image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(b.get_ref()))
}
fn at(k: &str) -> Bounds<Pixels> { crate::ui::kit::PROBES.with(|p| p.borrow().iter().find(|(n, _)| n.as_str() == k).map(|(_, b)| *b)).unwrap_or_else(|| panic!("{k} not drawn")) }
fn inside(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool { let e = px(0.6); a.left() >= b.left() - e && a.right() <= b.right() + e && a.top() >= b.top() - e && a.bottom() <= b.bottom() + e }
/// Its size at the interface size of 100%.
fn shape(b: Bounds<Pixels>) -> (f32, f32) { let z = crate::ui::kit::zoom(); ((f32::from(b.size.width) / z).round(), (f32::from(b.size.height) / z).round()) }
fn again(cx: &mut TestAppContext, h: AnyWindowHandle) { clear_probes(); frame(cx, h); }

#[gpui_kit::test]
fn a_tall_or_wide_picture_stays_in_its_message(cx: &mut TestAppContext) {
    let u = |t: &str, images: Vec<String>| json!({"kind": "user", "text": t, "images": images}); let a = |t: &str| json!({"kind": "text", "text": t});
    let (h, ws) = open(cx, state(json!([u("tall", vec![pic(300, 6000)]), a("one"), u("", vec![pic(6000, 300)]), a("two"), u("several", vec![pic(300, 6000), pic(6000, 300), pic(90, 60), pic(400, 400), pic(20, 9000)]), a("three")]), json!({})));
    // before it is read and after: the same places
    again(cx, h); let first = [at("pic-0-0"), at("pic-2-0"), at("ub-0"), at("ub-4")];
    for _ in 0..5 { std::thread::sleep(std::time::Duration::from_millis(20)); cx.run_until_parked(); again(cx, h); }
    assert_eq!(first.map(|b| b.size), [at("pic-0-0"), at("pic-2-0"), at("ub-0"), at("ub-4")].map(|b| b.size), "nothing moves when it is read");
    assert_eq!([shape(at("pic-0-0")), shape(at("pic-2-0"))], [(12., 240.), (180., 9.)]);
    assert_eq!([0, 1, 3, 4].map(|i| shape(at(&format!("pic-4-{i}")))), [(12., 240.), (180., 9.), (180., 180.), (1., 240.)]);
    assert_eq!(at("pic-4-2").size, gpui_kit::size(px(90.), px(60.)), "a small one is as large as it is");
    for (m, n) in [(0, 1), (2, 1), (4, 5)] { for i in 0..n { let (p, b) = (at(&format!("pic-{m}-{i}")), at(&format!("ub-{m}"))); assert!(inside(p, b), "{p:?} in {b:?}"); } }
    for i in 1..5 { for j in 0..i { assert!(!at(&format!("pic-4-{i}")).intersects(&at(&format!("pic-4-{j}"))), "{i} over {j}"); } }
    assert!(at("ub-0").bottom() <= at("ub-2").top() && at("ub-2").bottom() <= at("ub-4").top());
    // a narrow panel: never wider than the message
    cx.update(|cx| gpui_kit::AppContext::update_entity(cx, &ws, |w: &mut Workspace, cx| { w.saved.layout.claude = 300.; cx.notify(); })); again(cx, h);
    for i in 0..5 { assert!(inside(at(&format!("pic-4-{i}")), at("ub-4")), "narrow, {i}"); }
    // a click shows it large, with its shape
    click(cx, h, "pic-4-3"); again(cx, h); assert_eq!(cx.read(|cx| ws.read(cx).popup.as_ref().map(|p| p.0.clone())).as_deref(), Some("Picture"));
    let b = at("popup-pic"); assert!((f32::from(b.size.width) - f32::from(b.size.height)).abs() < 1. && b.size.width > px(300.), "{b:?}");
}

/// The same in the message box, and for a drawing in an answer.
#[gpui_kit::test]
fn a_tall_or_wide_picture_fits_the_box_and_an_answer(cx: &mut TestAppContext) {
    let svg = |w: u32, h: u32| format!("```svg\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><rect width=\"{w}\" height=\"{h}\" fill=\"red\"/></svg>\n```");
    let (h, ws) = open(cx, state(json!([{"kind": "user", "text": "draw"}, {"kind": "text", "text": svg(100, 4000)}, {"kind": "user", "text": "again"}, {"kind": "text", "text": svg(9000, 100)}]), json!({})));
    let box_pics = |cx: &mut TestAppContext, ws: &Entity<Workspace>| cx.update(|cx| gpui_kit::AppContext::update_entity(cx, ws, |w: &mut Workspace, cx| { w.panes_ui.get_mut("s").unwrap().imgs = vec![pic(600, 4800), pic(6000, 300), pic(48, 48)]; cx.notify(); }));
    again(cx, h); box_pics(cx, &ws); again(cx, h);
    assert_eq!([0, 1, 2].map(|i| shape(at(&format!("boxpic-{i}")))), [(6., 48.), (160., 8.), (48., 48.)]);
    let mut d: Vec<Bounds<Pixels>> = crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(n, _)| n.starts_with("dpic:")).map(|x| *x.1).collect()); d.sort_by(|a, b| a.top().partial_cmp(&b.top()).unwrap()); assert_eq!(d.len(), 2);
    assert_eq!(shape(d[0]), (11., 420.)); let (w, hh) = shape(d[1]); assert!((hh - w / 90.).abs() <= 1. && w > 200., "{w} x {hh}");
}
