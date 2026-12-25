//! (0.18.1) A picture anywhere in a chat is whole and stays in its own box: a very tall one ran out of its message, over
//! what came below.
use crate::ui::shell::Workspace;
use crate::uitests::*;
use crate::ui::{picture::Pic, pics::{self, Key}};
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, Entity, Pixels, TestAppContext, px};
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
    assert!(matches!(cx.update(|cx| pics::of_url(&url, false, cx)), Some(Pic::Soon(Some(_)))), "not decoded while drawing");
    let (h, _ws) = open(cx, state(json!([{"kind": "user", "text": "big", "images": [url.clone()]}, {"kind": "text", "text": "one"}]), json!({}))); again(cx, h);
    let was = (at("pic-0-0"), at("ub-0")); assert_eq!(shape(was.0), (60., 240.));
    wait_for(cx, h, "the picture", |cx| cx.update(|cx| matches!(pics::of_url(&url, false, cx), Some(Pic::Small(..))))); again(cx, h); assert_eq!((at("pic-0-0"), at("ub-0")), was, "nothing moves");
}

fn folder(n: &str) -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("tern-pics-{n}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
fn save(p: &std::path::Path, w: u32, h: u32) -> String { image::DynamicImage::new_rgb8(w, h).save(p).unwrap(); p.to_string_lossy().to_string() }
fn here(p: &str) -> bool { pics::is_here(&Key::File(p.into())) }
fn apics() -> Vec<(String, Bounds<Pixels>)> { let mut v: Vec<(String, Bounds<Pixels>)> = crate::ui::kit::PROBES.with(|p| p.borrow().iter().filter(|(n, _)| n.starts_with("apic:")).map(|(n, b)| (n.to_string(), *b)).collect()); v.sort_by(|a, b| a.1.top().partial_cmp(&b.1.top()).unwrap()); v }
/// Drawn so many times, and on until nothing is read any more (on a thread of its own: how long that takes is the computer's affair).
fn rounds(cx: &mut TestAppContext, h: AnyWindowHandle, n: usize) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60); let mut still = 0;
    while still < n { let busy = pics::BUSY.load(std::sync::atomic::Ordering::SeqCst) > 0; assert!(!busy || std::time::Instant::now() < until, "the pictures are never read"); still = if busy { still.min(n.saturating_sub(3)) } else { still + 1 }; cx.run_until_parked(); again(cx, h); std::thread::sleep(std::time::Duration::from_millis(20)); }
}

/// A very tall picture in an answer has a largest height, as a drawing has: a file, one written into the answer, one in a
/// line of text or in a list; code that names a picture stays code.
#[gpui_kit::test]
fn a_tall_picture_in_an_answer_has_a_largest_height(cx: &mut TestAppContext) {
    let d = folder("tall"); let (tall, small) = (save(&d.join("tall one.png"), 200, 6000), save(&d.join("small.png"), 90, 60)); let data = pic(300, 6000);
    let md = format!("Here:\n\n![a \"tall\" one](<{tall}>)\n\n![d]({data})\n\nin a line ![a \"b\"](<{tall}>)\n\n- ![e]({data})\n\n![s]({small}) and `![x]({tall})`\n\n~~~\n\n![code]({small})\n\n~~~\n");
    let (h, _ws) = open(cx, state(json!([{"kind": "user", "text": "look"}, {"kind": "text", "text": md}, {"kind": "text", "text": "after"}]), json!({})));
    wait_for(cx, h, "the pictures", |cx| cx.update(|_| here(&tall) && here(&small)));
    let out = cx.update(|_| crate::ui::chat::rows::limit_pictures(&md).into_owned());
    assert!(out.contains("in a line <a href=\"tern-file:") && out.contains("alt=\"a &quot;b&quot;\" width=\"14\" height=\"420\""), "a file: {}", out.replace(&data, "DATA"));
    assert!(out.contains(&format!("- <img src=\"{data}\" alt=\"e\" width=\"21\" height=\"420\"")), "one in the text: {}", out.replace(&data, "DATA"));
    assert!(out.contains(&format!("![s]({small}) and `![x]({tall})`")), "a small one and code stay");
    rounds(cx, h, 10); let a = apics(); assert_eq!(a.iter().map(|x| shape(x.1)).collect::<Vec<_>>(), [(14., 420.), (21., 420.)], "paragraphs of their own; the one in a block of code is code");
    assert!(a[0].1.bottom() <= a[1].1.top());
    let _ = std::fs::remove_dir_all(&d);
}

/// An answer with very many pictures reads those near what is on screen, each once, and lets go of the others; one written
/// again is read again, and its older version goes.
#[gpui_kit::test]
fn an_answer_with_many_pictures_reads_only_those_near(cx: &mut TestAppContext) {
    let d = folder("many"); let all: Vec<String> = (0..120).map(|i| save(&d.join(format!("p{i}.png")), 300, 200 + i)).collect();
    let md = all.iter().map(|p| format!("![p]({p})")).collect::<Vec<_>>().join("\n\n");
    let (h, _ws) = open(cx, state(json!([{"kind": "user", "text": "look"}, {"kind": "text", "text": md}]), json!({})));
    wait_for(cx, h, "the last ones", |cx| cx.update(|_| here(&all[119]))); rounds(cx, h, 15);
    let n = cx.update(|_| all.iter().filter(|p| here(p)).count()); assert!((2..30).contains(&n), "{n} of 120 read"); assert!(!here(&all[40]) && !here(&all[80]));
    // nothing is read again without end
    let was = pics::read(); for _ in 0..3 { std::thread::sleep(std::time::Duration::from_millis(300)); rounds(cx, h, 5); } assert_eq!(pics::read(), was); assert!(was < 40, "{was} read");
    // over the limit: the ones on screen stay, whatever the limit is
    let seen: Vec<String> = all.iter().filter(|p| here(p)).cloned().collect(); cx.update(|_| pics::let_go_over(0)); assert_eq!(all.iter().filter(|p| here(p)).cloned().collect::<Vec<_>>(), seen);
    // written again
    std::thread::sleep(std::time::Duration::from_millis(20)); save(&d.join("p119.png"), 300, 100);
    wait_for(cx, h, "the new one", |cx| cx.update(|_| pics::size_of(&Key::File(all[119].clone().into())).flatten().is_some_and(|s| s.height == px(100.)))); rounds(cx, h, 25);
    let s = apics().last().map(|x| shape(x.1)).unwrap(); assert!((s.0 / s.1 - 3.).abs() < 0.05, "its new shape: {s:?}");
    // (each once: of the one written again only the new version)
    let sum: usize = all.iter().enumerate().filter(|(_, p)| here(p)).map(|(i, _)| 300 * 4 * if i == 119 { 100 } else { 200 + i }).sum(); assert_eq!(pics::held().1, sum);
    let _ = std::fs::remove_dir_all(&d);
}

/// Pictures scrolled out of view go when there are too many; back in view they are there again, in the same places.
#[gpui_kit::test]
fn pictures_out_of_view_are_let_go(cx: &mut TestAppContext) {
    let urls: Vec<String> = (0..12).map(|i| pic(1200, 700 + i)).collect(); let mut m: Vec<serde_json::Value> = urls.iter().map(|u| json!({"kind": "user", "text": "one", "images": [u]})).collect();
    for i in 0..60 { m.push(json!({"kind": "text", "text": format!("line {i}\n\nand more\n\nand more")})); }
    let (h, ws) = open(cx, state(json!(m), json!({}))); let to = |cx: &mut TestAppContext, top: bool| { cx.update(|cx| ws.update(cx, |w, cx| { let s = &w.panes_ui["s"].scroller; s.update(cx, |s, cx| if top { s.scroll_to_item(0, cx) } else { s.scroll_to_end(cx) }); cx.notify(); })); };
    to(cx, true); rounds(cx, h, 15); let (n, b) = pics::held(); assert!(n >= 1 && b > 100_000, "{n} pictures, {b} bytes"); let was = at("pic-0-0");
    // (some that passed the view on the way there may go)
    cx.update(|_| pics::let_go_over(0)); let now = (pics::held(), pics::read()); assert!(now.0.0 >= 1); rounds(cx, h, 6); assert_eq!((pics::held(), pics::read()), now, "in view: they stay, none is read again");
    to(cx, false); rounds(cx, h, 6); cx.update(|_| pics::let_go_over(0)); assert_eq!(pics::held(), (0, 0), "out of view: they go");
    to(cx, true); rounds(cx, h, 15); assert!(pics::held().0 >= 1); assert_eq!(at("pic-0-0"), was);
}

/// A picture whose size is known and that is not decoded: scrolled to, it is there after the one drawing it asks for, also when
/// its size is looked at again in that same drawing (the file is as it was: that says nothing).
#[gpui_kit::test]
fn a_picture_scrolled_to_comes_by_itself(cx: &mut TestAppContext) {
    let d = folder("jump"); let p = save(&d.join("one.png"), 300, 200); let key = Key::File(p.clone().into());
    let mut m = vec![json!({"kind": "user", "text": "look"}), json!({"kind": "text", "text": format!("![p]({p})")})]; for i in 0..60 { m.push(json!({"kind": "text", "text": format!("line {i}\n\nand more\n\nand more")})); }
    let (h, ws) = open(cx, state(json!(m), json!({}))); let to = |cx: &mut TestAppContext, top: bool| cx.update(|cx| ws.update(cx, |w, cx| { let s = &w.panes_ui["s"].scroller; s.update(cx, |s, cx| if top { s.scroll_to_item(0, cx) } else { s.scroll_to_end(cx) }); cx.notify(); }));
    // seen once, then let go
    to(cx, true); wait_for(cx, h, "the picture", |cx| cx.update(|_| here(&p))); to(cx, false); rounds(cx, h, 6); cx.update(|_| pics::let_go_over(0)); assert!(!here(&p) && cx.update(|_| pics::size_of(&key)).is_some());
    std::thread::sleep(std::time::Duration::from_millis(400)); cx.update(|_| { pics::test_pump(); }); std::thread::sleep(std::time::Duration::from_millis(300));
    // one drawing: what it asked for comes, and says that there is something to draw
    to(cx, true); clear_probes(); cx.update_window(h, |_, window, cx| crate::uihands::Hands::app_frame(window, cx)).unwrap();
    let mut told = false; for _ in 0..200 { std::thread::sleep(std::time::Duration::from_millis(5)); told |= cx.update(|_| pics::test_pump()); if told { break } }
    assert!(told && here(&p)); let _ = std::fs::remove_dir_all(&d);
}

/// A picture that moves (a GIF) moves in an answer. In a sent message and in the message box it stands still and asks for no
/// drawing: each one would draw the chat again, at every frame of the screen, also while someone types.
#[gpui_kit::test]
fn a_moving_picture_moves_in_an_answer_only(cx: &mut TestAppContext) {
    use base64::Engine; let d = folder("gif"); let gif = |w: u32| { let mut b = vec![];
        { let mut e = image::codecs::gif::GifEncoder::new(&mut b); e.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap(); for c in [[255u8, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] { e.encode_frame(image::Frame::from_parts(image::RgbaImage::from_pixel(w, 80, image::Rgba(c)), 0, 0, image::Delay::from_numer_denom_ms(30, 1))).unwrap(); } } b };
    let url = |b: &[u8]| format!("data:image/gif;base64,{}", base64::engine::general_purpose::STANDARD.encode(b));
    let p = d.join("a.gif"); std::fs::write(&p, gif(120)).unwrap(); let p = p.to_string_lossy().to_string();
    // which of its pictures is drawn there, over 30 frames that nothing but the pictures themselves asks for; and how often a part was built
    let watch = |cx: &mut TestAppContext, h: AnyWindowHandle, at: &[Bounds<Pixels>]| { let mut seen = vec![std::collections::HashSet::new(); at.len()]; let built = || crate::ui::parts::BUILT.with(|b| b.borrow().values().sum::<u64>());
        for _ in 0..5 { cx.update_window(h, |_, window, cx| crate::uihands::Hands::app_frame(window, cx)).unwrap(); cx.run_until_parked(); } let was = built();
        for _ in 0..30 { std::thread::sleep(std::time::Duration::from_millis(35)); cx.update_window(h, |_, window, cx| crate::uihands::Hands::app_frame(window, cx)).unwrap(); cx.run_until_parked();
            cx.update_window(h, |_, window, _| { let k = window.scale_factor(); for (a, s) in at.iter().zip(&mut seen) { for q in &window.rendered_scene().polychrome_sprites { let b = q.bounds; if a.contains(&gpui_kit::point(px((b.origin.x.as_f32() + b.size.width.as_f32() / 2.) / k), px((b.origin.y.as_f32() + b.size.height.as_f32() / 2.) / k))) { s.insert(format!("{:?}", q.tile.tile_id)); } } } }).unwrap(); }
        (seen.iter().map(|s| s.len()).collect::<Vec<_>>(), built() - was) };
    let start = |cx: &mut TestAppContext, text: &str| { let (h, ws) = open(cx, state(json!([{"kind": "user", "text": "look", "images": [url(&gif(100))]}, {"kind": "text", "text": text}]), json!({})));
        cx.update_window(h, |_, window, _| window.activate_window()).unwrap(); cx.update(|cx| ws.update(cx, |w, cx| { w.panes_ui.get_mut("s").unwrap().imgs = vec![url(&gif(60))]; cx.notify(); })); h };
    // sent, and in the box
    let h = start(cx, "A"); wait_for(cx, h, "both", |cx| cx.update(|_| pics::held().0 == 2)); rounds(cx, h, 2); let places = [at("pic-0-0"), at("boxpic-0")];
    assert_eq!(watch(cx, h, &places), (vec![1, 1], 0), "still, and nothing is drawn for them");
    // in an answer: a file, and one written into it
    let h = start(cx, &format!("A\n\n![p]({p})\n\n![q]({})\n\nB", url(&gif(90)))); wait_for(cx, h, "all", |cx| cx.update(|_| here(&p) && pics::held().0 == 4)); rounds(cx, h, 2);
    let a = apics(); let places = [a[0].1, a[1].1, at("pic-0-0"), at("boxpic-0")]; let (seen, built) = watch(cx, h, &places); assert_eq!(seen, [3, 3, 1, 1]); assert!(built > 0); let _ = std::fs::remove_dir_all(&d);
}

/// While Claude writes: what comes after a picture or a diagram is on screen as it comes, each word with one drawing, and so is a text that joins the line
/// above it.
#[gpui_kit::test]
fn text_after_a_picture_comes_as_it_is_written(cx: &mut TestAppContext) {
    use crate::core::engine::EngineEv; let d = folder("stream"); let p = save(&d.join("one.png"), 90, 60);
    let (h, ws) = open(cx, state(json!([{"kind": "user", "text": "look"}]), json!({})));
    let line = |v: serde_json::Value| EngineEv::Line(v.to_string()); let say = |cx: &mut TestAppContext, e: EngineEv| { cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.on_engine("s".into(), e, window, cx))).unwrap(); };
    let delta = |t: &str| line(json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": t}}}));
    cx.update(|cx| ws.update(cx, |w, cx| { w.sess_mut("s").unwrap().convo.status = crate::core::session::Status::Working; cx.notify(); }));
    say(cx, line(json!({"type": "stream_event", "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}})));
    let mut all = String::new();
    // (as the app draws, without building the window from scratch: that would hide what came late)
    frame(cx, h);
    for t in ["First ", "words.", "\n\n", &format!("![p]({p})"), "\n", "\nAfter ", "the ", "picture.", "\n\n```svg\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"50\" height=\"40\"/>\n", "```\n", "\nAfter ", "the ", "drawing.\n\n", &format!("![q]({p})\n"), "joined ", "to it"] {
        let built = || crate::ui::parts::BUILT.with(|b| b.borrow().iter().filter(|x| x.0.1 == crate::ui::parts::Part::Talk).map(|x| *x.1).sum::<u64>()); let was = built();
        all.push_str(t); say(cx, delta(t)); for _ in 0..3 { cx.run_until_parked(); cx.update_window(h, |_, window, cx| crate::uihands::Hands::app_frame(window, cx)).unwrap(); }
        let last = all.rsplit("\n\n").next().unwrap().trim(); if last.starts_with(['!', '`']) || last.is_empty() { continue }
        let said = cx.update(|cx| crate::ui::chat::rows::drawn_text("s", 1, cx)); assert!(said.ends_with(last), "after {t:?}: {said:?}");
        // (a word more is one drawing, also after a picture)
        if !t.contains('\n') && !last.starts_with(t.trim()) { assert_eq!(built() - was, 1, "after {t:?}"); }
    }
    let _ = std::fs::remove_dir_all(&d);
}
