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
    drawings_inside();
}
/// Every drawing lies in its own block.
fn drawings_inside() {
    let all: Vec<(String, Bounds<Pixels>)> = crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter_map(|(n, b)| n.strip_prefix("dpic:").map(|n| (n.to_string(), *b))).collect()); assert!(!all.is_empty());
    for (n, b) in all { let d = at(&format!("diagram:{n}")); assert!(inside(b, d) && b.size.width > px(8.), "{b:?} in {d:?}"); }
}

/// A drawing or a page's preview wider than the chat is made smaller, not cut off, also in a narrow panel.
#[gpui_kit::test]
fn a_wide_drawing_is_never_cut_off(cx: &mut TestAppContext) {
    let html = "<p>wide</p>\n"; let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2400\" height=\"600\"><rect width=\"2400\" height=\"600\"/></svg>";
    let png = { let mut b = std::io::Cursor::new(vec![]); image::DynamicImage::new_rgb8(1800, 560).write_to(&mut b, image::ImageFormat::Png).unwrap(); b.into_inner() };
    cx.update(|_| crate::ui::chat::rows::rich_drawn("html", html, std::sync::Arc::new(gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png))));
    let (h, ws) = open(cx, state(json!([{"kind": "user", "text": "draw"}, {"kind": "text", "text": format!("```html\n{html}```\n\nand\n\n```svg\n{svg}\n```")}]), json!({})));
    for wide in [300., 420., 900.] {
        cx.update(|cx| gpui_kit::AppContext::update_entity(cx, &ws, |w: &mut Workspace, cx| { w.saved.layout.claude = wide; cx.notify(); })); again(cx, h); again(cx, h); drawings_inside();
        let mut s: Vec<f32> = crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(n, _)| n.starts_with("dpic:")).map(|(_, b)| f32::from(b.size.width) / f32::from(b.size.height)).collect()); s.sort_by(f32::total_cmp);
        assert!(s.len() == 2 && (s[0] - 1800. / 560.).abs() < 0.1 && (s[1] - 4.).abs() < 0.1, "their own shapes: {s:?}");
    }
}

/// A large picture is decoded in the background: its place has its size from the start, and a drawing never reads all of it.
#[gpui_kit::test]
fn a_large_picture_has_its_place_before_it_is_read(cx: &mut TestAppContext) {
    use base64::Engine; let mut n = 7u32; let im = image::RgbImage::from_fn(300, 1200, |_, _| { let mut b = || { n ^= n << 13; n ^= n >> 17; n ^= n << 5; n as u8 }; image::Rgb([b(), b(), b()]) });
    let mut b = std::io::Cursor::new(vec![]); im.write_to(&mut b, image::ImageFormat::Png).unwrap(); let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(b.get_ref())); assert!(url.len() > 1_000_000);
    let first = cx.update(|_| crate::ui::chat::rows::image_of(&url).unwrap()); assert!(first.ready().is_none(), "not decoded while drawing");
    let (h, _ws) = open(cx, state(json!([{"kind": "user", "text": "big", "images": [url.clone()]}, {"kind": "text", "text": "one"}]), json!({}))); again(cx, h);
    let was = (at("pic-0-0"), at("ub-0")); assert_eq!(shape(was.0), (60., 240.));
    wait_for(cx, h, "the picture", |cx| cx.update(|_| crate::ui::chat::rows::image_of(&url).unwrap().ready().is_some())); again(cx, h); assert_eq!((at("pic-0-0"), at("ub-0")), was, "nothing moves");
}

/// A very tall picture file in an answer has a largest height, as a drawing has, and a click opens it whole.
#[gpui_kit::test]
fn a_tall_picture_in_an_answer_has_a_largest_height(cx: &mut TestAppContext) {
    let d = std::env::temp_dir().join(format!("tern-tall-pic-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
    let save = |n: &str, w, h| { let p = d.join(n); image::DynamicImage::new_rgb8(w, h).save(&p).unwrap(); p.to_string_lossy().to_string() };
    let (tall, small) = (save("tall one.png", 200, 6000), save("small.png", 90, 60)); let md = format!("Here:\n\n![a \"tall\" one](<{tall}>)\n\n![s]({small}) and `![x]({tall})`\n");
    let (h, _ws) = open(cx, state(json!([{"kind": "user", "text": "look"}, {"kind": "text", "text": md}, {"kind": "text", "text": "after"}]), json!({})));
    let read = |cx: &mut TestAppContext| cx.update(|_| [&tall, &small].iter().all(|p| crate::ui::chat::rows::image_at(std::path::Path::new(p.as_str())).flatten().is_some()));
    wait_for(cx, h, "the pictures", read);
    let out = cx.update(|_| crate::ui::chat::rows::limit_pictures(&md).into_owned());
    assert!(out.contains("width=\"14\" height=\"420\"") && out.contains("alt=\"a &quot;tall&quot; one\"") && out.contains(&format!("tern-file:{}", tall.replace(' ', "%20"))), "{out}");
    assert!(out.contains(&format!("![s]({small}) and `![x]({tall})`")), "a small one and code stay: {out}");
    for _ in 0..10 { cx.run_until_parked(); again(cx, h); std::thread::sleep(std::time::Duration::from_millis(20)); }
    let b = at("s:1:md"); assert!(b.size.height > px(420.) && b.size.height < px(700.), "{b:?}");
    let _ = std::fs::remove_dir_all(&d);
}
