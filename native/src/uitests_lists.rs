//! (0.18.1) Lists that grow with what a person has build only the rows in view, reach their last row, show the row the
//! arrow keys choose, and keep their place. Rows are counted, never timed.
use crate::core::claude::Msg;
use crate::ui::kit::{LONG_ROWS, PROBES};
use crate::ui::shell::{Center, Workspace};
use crate::uitests::*;
use gpui_kit::{point, px, AnyWindowHandle, AppContext, Bounds, Context, Entity, Pixels, PlatformInput, Point, TestAppContext, TouchPhase, Window};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn change<R>(cx: &mut TestAppContext, h: AnyWindowHandle, ws: &Entity<Workspace>, f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R) -> R {
    let r = cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { let r = f(w, window, cx); cx.notify(); r })).unwrap(); clear_probes(); frame(cx, h); r
}
fn at(name: &str) -> Bounds<Pixels> { PROBES.with(|p| p.borrow().get(name).copied()).unwrap_or_else(|| panic!("no {name}: {:?}", PROBES.with(|p| p.borrow().keys().filter(|k| k.starts_with("list:")).cloned().collect::<Vec<_>>()))) }
/// The rows built whose names start so, by the number in the name. What lies in a row can have the same number (its ✕ is
/// `pick-x-3`, the row `pick-3`): the shortest name is the row.
fn rows(start: &str) -> BTreeMap<usize, Bounds<Pixels>> {
    let mut all: Vec<(String, Bounds<Pixels>)> = PROBES.with(|p| p.borrow().iter().filter_map(|(k, b)| Some((k.strip_prefix(start)?.to_string(), *b))).collect());
    all.sort_by(|a, b| (b.0.len(), &b.0).cmp(&(a.0.len(), &a.0)));
    all.into_iter().filter_map(|(k, b)| Some((k.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().ok()?, b))).collect()
}
/// The rows a person sees whole in the list.
fn seen(list: &str, start: &str) -> Vec<usize> { let l = at(&format!("list:{list}")); rows(start).into_iter().filter(|(_, b)| b.top() >= l.top() - px(0.5) && b.bottom() <= l.bottom() + px(0.5)).map(|x| x.0).collect() }
fn wheel(cx: &mut TestAppContext, h: AnyWindowHandle, at: Point<Pixels>, dy: f32) {
    cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::Scroll(gpui_kit::ScrollEvent { position: at, delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(dy))), ..Default::default() }), cx); }).unwrap();
    clear_probes(); frame(cx, h);
}
/// `n` rows named `start` + a number: only those in view are built, the wheel reaches the last one and comes back.
pub(crate) fn long(cx: &mut TestAppContext, h: AnyWindowHandle, list: &str, start: &str, n: usize) {
    LONG_ROWS.with(|c| c.set(0)); clear_probes(); frame(cx, h);
    let built = LONG_ROWS.with(|c| c.get()); assert!((3..900).contains(&built), "{list}: {built} rows built for one frame (drawn, and drawn again from scratch)");
    let r = rows(start); assert!(r.len() >= 2 && r.len() < 90.min(n), "{list}: {} of {n} rows", r.len()); assert!(r.contains_key(&0), "{list} opens at its first row: {:?}", r.keys());
    let l = at(&format!("list:{list}")); let win = cx.update_window(h, |_, window, _| window.viewport_size()).unwrap(); let mid = point(l.center().x.min(l.left() + px(150.)), l.center().y);
    assert!(l.top() >= px(0.) && l.bottom() <= win.height && l.size.height > px(20.), "{list} is in the window: {l:?} in {win:?}");
    for _ in 0..4 { wheel(cx, h, mid, -300_000.); }
    let s = seen(list, start); assert!(s.contains(&(n - 1)) && !s.contains(&0), "{list}: the wheel reaches the last of {n}: {s:?}");
    for _ in 0..4 { wheel(cx, h, mid, 300_000.); }
    assert!(seen(list, start).contains(&0), "{list}: and back to the first");
}
/// The arrow keys keep the row they choose in view, down and up; the pointer choosing a row never scrolls the list.
pub(crate) fn keys(cx: &mut TestAppContext, h: AnyWindowHandle, list: &str, start: &str, sel: &dyn Fn(&mut TestAppContext) -> usize) {
    let all = |cx: &mut TestAppContext| { clear_probes(); frame(cx, h); seen(list, start) };
    let first = all(cx); let turns = first.len() + 9; let mut hidden = false;
    for _ in 0..turns { press(cx, h, "down"); let i = sel(cx); let s = all(cx); assert!(s.contains(&i), "{list}: row {i} is chosen, {s:?} show"); hidden |= !s.contains(&0); }
    assert!(hidden, "{list}: it went on beyond the first rows");
    for _ in 0..turns { press(cx, h, "up"); let i = sel(cx); let s = all(cx); assert!(s.contains(&i), "{list}: row {i} is chosen, {s:?} show"); }
    // the pointer over the row half hidden at the bottom chooses it: nothing moves under the pointer
    let l = at(&format!("list:{list}")); let before = rows(start);
    let Some((_, b)) = before.iter().rev().find(|(_, b)| b.top() < l.bottom() - px(2.)) else { panic!("{list}: no row") };
    let p = point(b.center().x, (b.top() + px(1.)).max(l.top() + px(1.)));
    cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::MouseMove(gpui_kit::MouseMoveEvent { position: p, ..Default::default() }), cx); }).unwrap();
    clear_probes(); frame(cx, h); let after = rows(start);
    assert!(before.iter().all(|(i, b)| after.get(i).is_none_or(|a| (a.top() - b.top()).abs() < px(0.5))), "{list}: it moved under the pointer");
}
#[test]
fn a_row_is_never_mistaken_for_a_button_in_it() {
    let b = |y: f32| Bounds::new(point(px(0.), px(y)), gpui_kit::size(px(9.), px(9.)));
    PROBES.with(|p| *p.borrow_mut() = [("pick-x-3", b(9.)), ("pick-3", b(1.)), ("pick-x-4", b(29.)), ("pick-4", b(20.))].map(|(k, b)| (k.to_string(), b)).into());
    assert_eq!(rows("pick-"), BTreeMap::from([(3, b(1.)), (4, b(20.))]));
}
fn ov_sel(ws: &Entity<Workspace>) -> impl Fn(&mut TestAppContext) -> usize + '_ { move |cx| cx.read(|cx| ws.read(cx).overlay.as_ref().unwrap().sel) }
fn touch(cx: &mut TestAppContext, h: AnyWindowHandle, phase: TouchPhase, position: Point<Pixels>) {
    cx.update_window(h, |_, window, cx| { window.dispatch_event(PlatformInput::Touch(gpui_kit::TouchEvent { id: gpui_kit::TouchId(7), phase, position, ..Default::default() }), cx); }).unwrap();
}

/// A subagent's conversation is long and grows while it works: only the steps in view are built, however many it took.
#[gpui_kit::test]
fn a_subagents_conversation_builds_only_what_shows(cx: &mut TestAppContext) {
    let kid = |i: usize| json!({"kind": "tool", "id": format!("k{i}"), "name": "Bash", "summary": format!("step {i}"), "state": "done", "result": "done"});
    let st = state(json!([{"kind": "user", "text": "go"}, {"kind": "tool", "id": "a1", "name": "Task", "summary": "look", "state": "run", "input": {"prompt": "Look at everything"}, "agent": {"description": "Look", "type": "Explore", "status": "running", "tokens": 1, "tools": 500, "ms": 5}, "kids": (0..500).map(kid).collect::<Vec<_>>()}]), json!({}));
    let (h, ws) = open(cx, st); frame(cx, h);
    change(cx, h, &ws, |w, _, cx| w.open_agent("s", Some("a1".into()), cx));
    long(cx, h, "av-body:a1", "av-row-", 500);
    // read in the middle while it works: a step comes, the place stays, and the frame builds no more than before
    let mid = at("list:av-body:a1").center(); wheel(cx, h, mid, -4_000.); let place = seen("av-body:a1", "av-row-"); assert!(!place.contains(&0) && !place.contains(&499));
    let was = rows("av-row-")[&place[0]];
    LONG_ROWS.with(|c| c.set(0));
    change(cx, h, &ws, |w, _, _| { let m = w.sess_mut("s").unwrap().convo.msgs.last_mut().unwrap(); if let Msg::Tool(t) = m { let k: Msg = serde_json::from_value(kid(500)).unwrap(); t.kids.push(k); } });
    let built = LONG_ROWS.with(|c| c.get()); assert!(built < 900, "{built} rows built for one more step");
    assert_eq!(rows("av-row-")[&place[0]], was, "the place stays");
    // steps that have nothing to show (a notice) are no rows
    let had = cx.read(|cx| { let w = ws.read(cx); match w.sess("s").unwrap().convo.msgs.last() { Some(Msg::Tool(t)) => t.kids.clone(), _ => unreachable!() } });
    LONG_ROWS.with(|c| c.set(0));
    change(cx, h, &ws, |w, _, _| { let m = w.sess_mut("s").unwrap().convo.msgs.last_mut().unwrap(); if let Msg::Tool(t) = m { for _ in 0..2_000 { t.kids.push(Msg::Notice { text: "x".into() }); } } });
    wheel(cx, h, mid, -300_000.); let built = LONG_ROWS.with(|c| c.get()); assert!(built < 900, "{built} rows built with 2000 steps that show nothing"); assert!(rows("av-row-").contains_key(&500));
    change(cx, h, &ws, |w, _, _| { let m = w.sess_mut("s").unwrap().convo.msgs.last_mut().unwrap(); if let Msg::Tool(t) = m { t.kids = had; } });
    wheel(cx, h, mid, 300_000.); wheel(cx, h, mid, -4_000.); let place = seen("av-body:a1", "av-row-"); let was = rows("av-row-")[&place[0]];
    // finished: its result at the end
    change(cx, h, &ws, |w, _, _| { let m = w.sess_mut("s").unwrap().convo.msgs.last_mut().unwrap(); if let Msg::Tool(t) = m { t.result = Some("All **good**".into()); t.agent.as_mut().unwrap().status = crate::core::claude::AgentStatus::Done; } });
    assert_eq!(rows("av-row-")[&place[0]], was, "the place stays");
}

/// Claude's own lists: Resume, Rewind, MCP servers, skills, plugins, agents, permission rules, hooks, changed files.
#[gpui_kit::test]
fn claudes_screens_build_only_the_rows_in_view(cx: &mut TestAppContext) {
    let msgs: Vec<Value> = (0..300).flat_map(|i| [json!({"kind": "user", "text": format!("question {i}")}), json!({"kind": "text", "text": "yes"})]).collect();
    let mut st = state(json!(msgs), json!({})); let root = own_folder(&mut st, "lists-screens");
    std::fs::create_dir_all(format!("{root}/.claude")).unwrap();
    let hook = |i: usize| json!({"matcher": format!("M{i}"), "hooks": [{"type": "command", "command": format!("echo {i}")}]});
    std::fs::write(format!("{root}/.claude/settings.local.json"), json!({"permissions": {"allow": (0..300).map(|i| format!("Bash(run {i:03}:*)")).collect::<Vec<_>>(), "deny": ["Read(secret)"]}}).to_string()).unwrap();
    std::fs::write(format!("{root}/.claude/settings.json"), json!({"hooks": {"PostToolUse": (0..200).map(hook).collect::<Vec<_>>()}}).to_string()).unwrap();
    let (h, ws) = open(cx, st); frame(cx, h);
    let show = |cx: &mut TestAppContext, sc: &str, data: Option<Value>| {
        change(cx, h, &ws, |w, _, cx| w.open_screen("s", sc, cx));
        // (no Claude here: its answer, once the question has failed)
        if let Some(d) = data { change(cx, h, &ws, |w, _, _| w.panes_ui.get_mut("s").unwrap().screen_data = Some(std::rc::Rc::new(Ok(d)))); }
    };
    let names = |k: &str| (0..300).map(|i| format!("{k}{i:03}")).collect::<Vec<_>>();
    change(cx, h, &ws, |w, _, _| { let i = json!({"tools": 1, "mcp": [], "slash": [], "agents": names("agent"), "skills": names("skill"), "plugins": names("plugin")}); w.sess_mut("s").unwrap().convo.info = Some(serde_json::from_value(i).unwrap()); });
    show(cx, "resume", Some(json!((0..300).map(|i| json!({"id": format!("c{i}"), "title": format!("Talk {i}"), "turns": 3, "mtime": 1})).collect::<Vec<_>>()))); long(cx, h, "scr-resume:s", "res-c", 300);
    show(cx, "rewind", None); let r = rows("rw-"); assert!(r.len() < 90 && r.contains_key(&598), "the newest first: {:?}", r.keys());
    let mid = at("list:scr-rewind:s").center(); wheel(cx, h, mid, -300_000.); assert!(rows("rw-").contains_key(&0));
    show(cx, "plugins", None); long(cx, h, "scr-plugins:s", "scr-row:plugin", 300);
    show(cx, "agents", None); let n = LONG_ROWS.with(|c| { let n = c.get(); c.set(0); n }); assert!(n > 0);
    show(cx, "mcp", Some(json!({"mcpServers": (0..200).map(|i| json!({"name": format!("srv{i}"), "status": "connected"})).collect::<Vec<_>>()}))); LONG_ROWS.with(|c| c.set(0)); clear_probes(); frame(cx, h); assert!((5..900).contains(&LONG_ROWS.with(|c| c.get())));
    show(cx, "skills", Some(json!({"skills": (0..300).map(|i| json!({"name": format!("sk{i:03}"), "description": "Does a thing. ".repeat(1 + i % 9)})).collect::<Vec<_>>()}))); long(cx, h, "scr-skills:s:", "skill:sk", 300);
    show(cx, "workspace", Some(json!({"diff": {"stats": {"filesCount": 300, "linesAdded": 1, "linesRemoved": 1}, "perFileStats": (0..300).map(|i| json!({"path": format!("f{i}.txt"), "status": "modified", "added": 1, "removed": 1})).collect::<Vec<_>>()}}))); long(cx, h, "scr-workspace:s", "wsf-f", 300);
    assert!(drawn("adm-wsreview"), "its button stays under the list");
    show(cx, "hooks", None); long(cx, h, "scr-hooks:s:project", "adm-rmh-PostToolUse-", 200 - 1 + 1 - 1 + 1);
    show(cx, "permissions", None); let n = rows("adm-rm-allow-Bash(run "); assert!(n.len() < 90 && n.contains_key(&0));
    // a rule taken away far down: the list stays there
    let mid = at("list:scr-permissions:s:local").center(); wheel(cx, h, mid, -9_000.); let s = seen("scr-permissions:s:local", "adm-rm-allow-Bash(run "); assert!(!s.contains(&0) && s.len() > 3, "{s:?}");
    let place = at(&format!("adm-rm-allow-Bash(run {:03}:*)", s[0]));
    click(cx, h, &format!("adm-rm-allow-Bash(run {:03}:*)", s[2])); clear_probes(); frame(cx, h);
    let now = rows("adm-rm-allow-Bash(run "); assert!(!now.contains_key(&s[2]), "taken away"); assert_eq!(now[&s[0]], place, "and it stays where it was");
}
/// A field in a long list keeps the keyboard when it is scrolled out of view: what is typed still goes there.
#[gpui_kit::test]
fn a_field_scrolled_away_keeps_the_keyboard(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); let root = own_folder(&mut st, "lists-field");
    std::fs::create_dir_all(format!("{root}/.claude")).unwrap();
    std::fs::write(format!("{root}/.claude/settings.local.json"), json!({"permissions": {"ask": (0..300).map(|i| format!("Bash(run {i:03}:*)")).collect::<Vec<_>>()}}).to_string()).unwrap();
    let (h, ws) = open(cx, st); frame(cx, h);
    change(cx, h, &ws, |w, _, cx| w.open_screen("s", "permissions", cx));
    let field = cx.read(|cx| ws.read(cx).panes_ui["s"].admin.inputs["local-add-allow"].clone());
    change(cx, h, &ws, |_, window, cx| field.update(cx, |f, cx| f.focus(window, cx)));
    let mid = at("list:scr-permissions:s:local").center(); wheel(cx, h, mid, -9_000.); assert!(!drawn("adm-scope-x"));
    input(cx, h, "Read"); assert_eq!(cx.read(|cx| field.read(cx).value().to_string()), "Read");
}

/// "Needs you" with much waiting: a row for each, as many as the Agents button says; a value typed or pasted into a card
/// that is scrolled away arrives.
#[gpui_kit::test]
fn needs_you_builds_only_the_cards_in_view_and_keeps_the_field_typed_in(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); own_folder(&mut st, "lists-needs");
    st["projects"][0]["inbox"] = json!((0..100).map(|i| json!({"id": format!("i{i}"), "kind": "turn", "title": format!("Work {i}"), "summary": "It broke", "files": [], "state": "failed", "created": crate::core::team::now() - i})).collect::<Vec<_>>());
    let (h, ws) = open(cx, st); frame(cx, h);
    let failed = cx.read(|cx| ws.read(cx).needs_count());
    change(cx, h, &ws, |w, _, _| { w.center = Center::Agents;
        w.vars.asks = (0..120).map(|i| ("m".to_string(), serde_json::from_value(json!({"id": format!("k{i}"), "kind": "vars", "state": if i < 110 { "open" } else { "done" }, "why": "", "fields": [{"name": "TOKEN", "secret": true}, {"name": "HOST"}]})).unwrap())).collect();
        w.vars.asks.push(("m".into(), serde_json::from_value(json!({"id": "later", "kind": "of a newer version", "state": "open"})).unwrap())); });
    let all = cx.read(|cx| ws.read(cx).needs_count()); assert_eq!(all, failed + 110, "what has a card is what is counted");
    LONG_ROWS.with(|c| c.set(0)); clear_probes(); frame(cx, h); let n = LONG_ROWS.with(|c| c.get()); assert!((3..60).contains(&n), "{n} rows for {all} cards");
    let mid = at("list:ag-now").center();
    for _ in 0..200 { if rows("va-k").contains_key(&40) { break } wheel(cx, h, mid, -400.); }
    let field = |cx: &mut TestAppContext, name: &str| cx.read(|cx| ws.read(cx).vars.inputs[name].clone());
    // the first field of a card, then its second one
    for (name, n) in [("k40:TOKEN", "one"), ("k40:HOST", "two")] {
        let f = field(cx, name); change(cx, h, &ws, |_, window, cx| f.update(cx, |f, cx| f.focus(window, cx)));
        wheel(cx, h, mid, -9_000.); assert!(!seen("ag-now", "va-k").contains(&40), "scrolled away");
        input(cx, h, n); cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("-pasted".into()))); press(cx, h, "cmd-v");
        assert_eq!(cx.read(|cx| f.read(cx).value().to_string()), format!("{n}-pasted"));
        for _ in 0..200 { if seen("ag-now", "va-k").contains(&40) { break } wheel(cx, h, mid, 200.); } assert!(seen("ag-now", "va-k").contains(&40), "and back to it");
    }
    for _ in 0..6 { wheel(cx, h, mid, -300_000.); } assert!(seen("ag-now", "va-k").contains(&109), "the last one is reached: {:?}", rows("va-k").keys());
}

/// (0.18.1, review) The cards Claude waits on above the message box: only those in view are built, all are reached, and the box below stays on
/// screen; the field typed in keeps the keyboard while it is out of view.
#[gpui_kit::test]
fn the_cards_above_the_message_box_are_built_as_they_come_into_view(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); own_folder(&mut st, "lists-cards"); st["projects"][0]["root"] = json!("tern://m/tmp/x");
    let (h, ws) = open(cx, st); frame(cx, h); let sid = cx.read(|cx| ws.read(cx).project().unwrap().sessions[0].id.clone());
    let ask = |i: usize| ("m".to_string(), serde_json::from_value(json!({"id": format!("k{i}"), "kind": "vars", "state": "open", "why": "", "fields": [{"name": "TOKEN", "secret": true}]})).unwrap());
    change(cx, h, &ws, |w, _, _| w.vars.asks = vec![ask(0)]); let list = format!("list:vars-{sid}");
    clear_probes(); frame(cx, h); let one = at(&list); assert!(drawn("va-save-k0") && one.size.height < px(260.), "one card is as high as it is: {one:?}");
    change(cx, h, &ws, |w, _, _| w.vars.asks = (0..80).map(ask).collect());
    LONG_ROWS.with(|c| c.set(0)); clear_probes(); frame(cx, h); let n = LONG_ROWS.with(|c| c.get()); assert!((2..30).contains(&n), "{n} cards built of 80");
    let win = cx.update_window(h, |_, window, _| window.viewport_size()).unwrap(); let b = at(&list); assert!(b.size.height <= win.height * 0.4 + px(1.) && b.bottom() < win.height - px(40.), "the message box stays: {b:?} in {win:?}");
    let f = cx.read(|cx| ws.read(cx).vars.inputs["k1:TOKEN"].clone()); change(cx, h, &ws, |_, window, cx| f.update(cx, |f, cx| f.focus(window, cx)));
    for _ in 0..6 { wheel(cx, h, b.center(), -100_000.); } assert!(rows("va-save-k").contains_key(&79), "the last one is reached: {:?}", rows("va-save-k").keys());
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("secret".into()))); press(cx, h, "cmd-v");
    assert_eq!(cx.read(|cx| f.read(cx).value().to_string()), "secret", "what is pasted goes where the keyboard is");
}

/// The arrow keys choose a row, then the person scrolls away: a change of the list (new problems found) leaves the place
/// alone, until a key is used again.
#[gpui_kit::test]
fn a_list_scrolled_away_from_its_choice_stays_when_it_changes(cx: &mut TestAppContext) {
    let py: String = (0..300).map(|i| format!("a{i} = 1\n")).collect(); let (h, ws, r) = ex_open(cx, "lists-stay", &[("a.py", &py)], "classic"); let file = format!("{r}/a.py");
    change(cx, h, &ws, |w, window, cx| w.open_file(&file, window, cx));
    let diags = |w: &mut Workspace, n: usize| { let d: Vec<Value> = (0..n).map(|i| json!({"range": {"start": {"line": i, "character": 0}, "end": {"line": i, "character": 1}}, "severity": 1, "message": format!("wrong {i}")})).collect(); w.lsp.set_diags(&file, &format!("{r}::py"), serde_json::from_value(json!(d)).unwrap()); };
    change(cx, h, &ws, |w, window, cx| { diags(w, 200); w.open_overlay("problems", window, cx); }); wait_for(cx, h, "the problems", |_| drawn("problem-0"));
    for _ in 0..3 { press(cx, h, "down"); }
    let mid = at("list:problems-list").center(); wheel(cx, h, mid, -3_000.); let s = seen("problems-list", "problem-"); assert!(!s.contains(&3), "{s:?}"); let place = rows("problem-")[&s[0]];
    change(cx, h, &ws, |w, _, _| diags(w, 201)); assert_eq!(rows("problem-").get(&s[0]), Some(&place), "one more problem: the place stays");
    press(cx, h, "down"); clear_probes(); frame(cx, h); assert!(seen("problems-list", "problem-").contains(&4), "a key goes on from the choice: {:?}", rows("problem-").keys());
}

/// Databases: the picker of a console, saved queries, the history, a table's structure, records as JSON.
#[gpui_kit::test]
fn the_databases_lists_build_only_the_rows_in_view(cx: &mut TestAppContext) {
    let mut st = db_state(json!([db_conn("big", "local")])); let root = own_folder(&mut st, "lists-db");
    std::fs::create_dir_all(format!("{root}/.tern/queries")).unwrap(); for i in 0..200 { std::fs::write(format!("{root}/.tern/queries/q{i:03}.sql"), "select 1").unwrap(); }
    let (h, ws) = open(cx, st); frame(cx, h);
    let tab = change(cx, h, &ws, |w, window, cx| { w.center = Center::Database; w.db_open_console("big", "shop", Some("select 1".into()), window, cx) });
    long(cx, h, "db-saved", "dbsq-", 200);
    change(cx, h, &ws, |w, _, _| { w.db.databases.insert("big".into(), Ok((0..400).map(|i| format!("base{i}")).collect())); w.db.picker = Some((tab.clone(), "db", point(px(400.), px(120.)))); });
    long(cx, h, "dbpick-list", "dbpick-d-", 400);
    change(cx, h, &ws, |w, _, _| { w.db.picker = None; w.db.history = (0..400).map(|i| ("big".to_string(), format!("select {i}"), true, 3)).collect(); w.db.show_history.insert(tab.clone()); });
    long(cx, h, &format!("db-hist-{tab}"), "dbhi-", 400);
    change(cx, h, &ws, |w, _, _| { w.db.show_history.clear(); let x = w.db.tabs.iter_mut().find(|t| t.id == tab).unwrap(); x.json = true;
        x.rows = Some(Ok(crate::core::db::driver::Rows { docs: (0..400).map(|i| format!("{{\n  \"n\": {i},\n  \"text\": \"{}\"\n}}", "word ".repeat(i % 40))).collect(), rows: (0..400).map(|i| vec![Some(i.to_string())]).collect(), ..Default::default() })); });
    long(cx, h, &format!("db-json-{tab}"), "db-doc-copy-", 400);
    change(cx, h, &ws, |w, window, cx| { w.db_open_table("big", "shop", "orders", None, window, cx); let x = w.db.tabs.last_mut().unwrap(); x.view = "structure";
        x.describe = Some(crate::core::db::driver::Describe { columns: (0..500).map(|i| crate::core::db::driver::Column { name: format!("c{i}"), ..Default::default() }).collect(), ..Default::default() }); });
    let r = rows("dbcol-"); assert!(r.len() > 5 && r.len() < 90, "{} of 500 columns", r.len());
}

/// Docker's panel and its four tables, the debugger's breakpoints, calls and configurations.
#[gpui_kit::test]
fn docker_and_the_debugger_build_only_the_rows_in_view(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); let root = own_folder(&mut st, "lists-docker"); let (h, ws) = open(cx, st); frame(cx, h);
    let snap = json!({"version": "1", "containers": (0..300).map(|i| json!({"id": format!("id{i}"), "name": format!("box{i:03}"), "image": "nginx", "state": "running", "status": "Up", "health": "", "ports": [], "project": "", "service": "", "created": "", "networks": ""})).collect::<Vec<_>>(),
        "images": (0..300).map(|i| json!({"id": format!("im{i}"), "repo": format!("repo{i}"), "tag": "1", "size": "1MB", "created": "", "used": 0})).collect::<Vec<_>>(), "volumes": (0..300).map(|i| json!({"name": format!("vol{i}"), "driver": "local"})).collect::<Vec<_>>(), "networks": (0..300).map(|i| json!({"id": format!("n{i}"), "name": format!("net{i}"), "driver": "bridge"})).collect::<Vec<_>>()});
    change(cx, h, &ws, |w, _, _| { w.center = Center::Docker; w.docker.place = Some("here".into()); w.docker.snaps.insert("here".into(), serde_json::from_value(snap.clone()).map_err(|e| e.to_string())); assert!(w.docker.snaps["here"].is_ok(), "{:?}", w.docker.snaps["here"].as_ref().err()); });
    let few = |cx: &mut TestAppContext, what: &str| { LONG_ROWS.with(|c| c.set(0)); clear_probes(); frame(cx, h); let n = LONG_ROWS.with(|c| c.get()); assert!((5..900).contains(&n), "{what}: {n}"); };
    long(cx, h, "dk-list", "dkc-box", 300); long(cx, h, "dk-containers", "dkr-box", 300);
    for (tab, list, row) in [("images", "dk-images", "dk-rmi-"), ("volumes", "dk-volumes", "dk-rmv-"), ("networks", "dk-networks", "")] { change(cx, h, &ws, |w, _, _| w.docker.view = tab); if row.is_empty() { few(cx, tab); } else { long(cx, h, list, row, 300); } }
    // the debugger
    let bps: Vec<Value> = (0..300).map(|i| json!({"path": format!("{root}/a.py"), "line": i + 1})).collect(); let r2 = root.clone();
    change(cx, h, &ws, |w, _, _| { w.center = Center::Editor; w.dbg.shown = true; w.dbg.h = 260.; w.dbg.st.insert(r2.clone(), serde_json::from_value(json!({"rev": 1, "root": r2, "bps": bps})).unwrap()); });
    long(cx, h, "dbg-bps", "dbg-bp-x-", 300);
}

/// The popups with a list: only the rows in view, and the arrow keys keep the chosen row in view.
#[gpui_kit::test]
fn the_arrow_keys_show_the_row_they_choose(cx: &mut TestAppContext) {
    let py: String = (0..200).map(|i| format!("def f{i:03}():\n    return {i}\n")).collect();
    let scripts: Value = json!({"scripts": (0..120).map(|i| (format!("s{i:03}"), json!("true"))).collect::<serde_json::Map<_, _>>()});
    let (h, ws, r) = ex_open(cx, "lists-keys", &[("main.py", &py), ("package.json", &scripts.to_string())], "classic");
    let file = format!("{r}/main.py");
    // File Structure
    change(cx, h, &ws, |w, window, cx| w.open_file(&file, window, cx));
    change(cx, h, &ws, |w, window, cx| { w.run_keymap_action("FileStructurePopup", window, cx); });
    wait_for(cx, h, "the structure", |_| drawn("structure-0")); keys(cx, h, "structure-list", "structure-", &ov_sel(&ws));
    // a tap on a row after the list was scrolled goes to that row
    let mid = at("list:structure-list").center(); wheel(cx, h, mid, -2_000.); let i = seen("structure-list", "structure-")[3]; click(cx, h, &format!("structure-{i}"));
    assert_eq!(cx.read(|cx| ws.read(cx).editors.docs[&file].state.read(cx).cursor_position().line), i as u32 * 2, "the row tapped");
    // Problems (rows with their file's name over them)
    let d: Vec<Value> = (0..200).map(|i| json!({"range": {"start": {"line": i, "character": 0}, "end": {"line": i, "character": 1}}, "message": format!("bad {i}"), "severity": 1})).collect();
    change(cx, h, &ws, |w, window, cx| { w.lsp.set_diags(&file, &format!("{r}::py"), serde_json::from_value(json!(d)).unwrap()); w.open_overlay("problems", window, cx); });
    wait_for(cx, h, "the problems", |_| drawn("problem-0")); long(cx, h, "problems-list", "problem-", 200); keys(cx, h, "problems-list", "problem-", &ov_sel(&ws));
    // Run
    change(cx, h, &ws, |w, window, cx| w.open_overlay("run", window, cx));
    wait_for(cx, h, "the tasks", |_| !rows("run-row-").is_empty()); keys(cx, h, "run-list", "run-row-", &ov_sel(&ws));
    // bookmarks: the picker every such list uses
    change(cx, h, &ws, |w, window, cx| { w.overlay = None; let rows = (0..200).map(|i| crate::ui::editx::PickRow { path: format!("{r}/main.py"), line: Some(i + 1), text: "x".into() }).collect(); w.open_pick("bookmarks", "Bookmarks".into(), rows, 0, false, window, cx); });
    long(cx, h, "pick-list", "pick-", 200); keys(cx, h, "pick-list", "pick-", &|cx| cx.read(|cx| ws.read(cx).editx.pick.as_ref().unwrap().sel));
}
/// Switch Project and Resume in the chat's own picker.
#[gpui_kit::test]
fn the_switcher_and_the_picker_follow_the_arrow_keys(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); own_folder(&mut st, "lists-switch");
    for i in 0..60 { let mut p = st["projects"][0].clone(); p["id"] = json!(format!("p{i}")); p["name"] = json!(format!("Lamp{i}")); p["sessions"][0]["id"] = json!(format!("s{i}")); st["projects"].as_array_mut().unwrap().push(p); }
    let (h, ws) = open(cx, st); frame(cx, h);
    change(cx, h, &ws, |w, window, cx| w.open_overlay("switcher", window, cx)); keys(cx, h, "sw-list", "sw-", &ov_sel(&ws));
    // typed text leaves fewer rows: the first of them shows and is chosen
    input(cx, h, "lamp5"); clear_probes(); frame(cx, h); let s = seen("sw-list", "sw-"); assert_eq!(s[..2], [6, 51], "{s:?}");
}

/// A list that gets shorter above the place read stays at the nearest row; one that grows keeps its place.
#[gpui_kit::test]
fn a_list_that_shrinks_stays_at_the_nearest_row(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, db_state(json!([db_conn("big", "local")]))); frame(cx, h);
    let tables = |w: &mut Workspace, n: usize| { w.db.tables.insert("big\u{1}shop".into(), (0..n).map(|i| crate::core::db::driver::TableInfo { name: format!("t{i:04}"), kind: "table".into(), ..Default::default() }).collect()); };
    change(cx, h, &ws, |w, _, _| { w.center = Center::Database; w.db.databases.insert("big".into(), Ok(vec!["shop".into()])); tables(w, 3000); w.db.expanded.insert("big".into()); w.db.expanded.insert("big\u{1}shop".into()); });
    let mid = at("list:db-list").center(); wheel(cx, h, mid, -60_000.);
    let s = seen("db-list", "dbt-0-0-"); assert!(s[0] > 1500, "far down: {s:?}"); let place = rows("dbt-0-0-")[&s[0]];
    change(cx, h, &ws, |w, _, _| tables(w, 5000)); assert_eq!(rows("dbt-0-0-")[&s[0]], place, "more tables: the place stays");
    change(cx, h, &ws, |w, _, _| tables(w, 1000)); let s = seen("db-list", "dbt-0-0-"); assert!(s.contains(&999), "fewer than the place read: the last ones, not the first: {s:?}");
    change(cx, h, &ws, |w, _, _| tables(w, 3)); assert!(seen("db-list", "dbt-0-0-").contains(&0), "all of a few");
}

/// A finger: a pan scrolls the list and taps nothing, a tap after it opens the row under the finger.
#[gpui_kit::test]
fn a_finger_scrolls_a_long_list_and_taps_its_rows(cx: &mut TestAppContext) {
    let py: String = (0..200).map(|i| format!("def f{i:03}():\n    return {i}\n")).collect();
    let (h, ws, r) = ex_open(cx, "lists-touch", &[("main.py", &py)], "classic"); let file = format!("{r}/main.py");
    change(cx, h, &ws, |w, window, cx| w.open_file(&file, window, cx));
    change(cx, h, &ws, |w, window, cx| { w.run_keymap_action("FileStructurePopup", window, cx); });
    wait_for(cx, h, "the structure", |_| drawn("structure-0"));
    let l = at("list:structure-list"); let mut p = point(l.center().x, l.bottom() - px(20.));
    touch(cx, h, TouchPhase::Started, p); for _ in 0..12 { p.y -= px(30.); touch(cx, h, TouchPhase::Moved, p); frame(cx, h); }
    // (it rests before it lifts: no fling)
    for _ in 0..4 { std::thread::sleep(std::time::Duration::from_millis(60)); touch(cx, h, TouchPhase::Moved, p); } touch(cx, h, TouchPhase::Ended, p);
    for _ in 0..3 { cx.executor().advance_clock(std::time::Duration::from_millis(500)); cx.run_until_parked(); clear_probes(); frame(cx, h); }
    let s = seen("structure-list", "structure-"); assert!(!s.contains(&0), "the pan scrolled it: {s:?}"); assert!(cx.read(|cx| ws.read(cx).overlay.is_some()), "and tapped nothing");
    let i = s[4]; let c = at(&format!("structure-{i}")).center(); touch(cx, h, TouchPhase::Started, c); touch(cx, h, TouchPhase::Ended, c); cx.run_until_parked(); frame(cx, h);
    assert!(cx.read(|cx| ws.read(cx).overlay.is_none()), "a tap opens the row"); assert_eq!(cx.read(|cx| ws.read(cx).editors.docs[&file].state.read(cx).cursor_position().line), i as u32 * 2, "the one under the finger");
}

/// Saved web pages, the Agents page's completed work, a file's versions.
#[gpui_kit::test]
fn pages_and_completed_work_build_only_the_rows_in_view(cx: &mut TestAppContext) {
    let mut st = state(json!([]), json!({})); own_folder(&mut st, "lists-pages");
    st["projects"][0]["inbox"] = json!((0..200).map(|i| json!({"id": format!("i{i}"), "kind": "turn", "title": format!("Work {i}"), "summary": "Done", "sid": "s", "files": [], "state": "seen", "created": 1000 - i})).collect::<Vec<_>>());
    let (h, ws) = open(cx, st); frame(cx, h);
    change(cx, h, &ws, |w, _, _| { w.center = Center::Web; w.db.store.bookmarks = (0..300).map(|i| crate::core::db::store::Bookmark { id: format!("b{i}"), name: format!("Page {i}"), url: format!("http://localhost:{}", 3000 + i) }).collect(); });
    long(cx, h, "web-pages", "webb-edit-", 300);
    // a new tab shows them as cards, as many beside each other as fit
    change(cx, h, &ws, |w, window, cx| w.web_new_tab(window, cx));
    long(cx, h, "web-start", "web-fav-", 300);
    let r = rows("web-fav-"); let beside = r.values().filter(|b| b.top() == r[&0].top()).count(); let fit = (((at("list:web-start").size.width * 0.92).min(px(640.)) + px(10.)) / px(160.)).floor() as usize; assert!(beside == fit && fit > 1, "{beside} beside each other, {fit} fit"); assert!((px(10.)..px(14.)).contains(&(r[&fit].top() - r[&0].bottom())));
    // Settings → Snippets: yours, then the ones Tern brings; its form is where it was asked for
    change(cx, h, &ws, |w, window, cx| { w.saved.settings.user_snippets = (0..200).map(|i| serde_json::from_value(json!({"lang": "python", "name": format!("Mine {i}"), "prefix": format!("m{i}"), "body": "x"})).unwrap()).collect(); w.gx.snip.lang = Some("python".into()); w.open_overlay("settings", window, cx); w.overlay.as_mut().unwrap().tab = "snippets".into(); });
    let n = rows("sn-edit-").len(); assert!((3..40).contains(&n), "{n} rows of 200");
    let mid = at("list:set-snips").center(); for _ in 0..100 { if rows("sn-edit-").contains_key(&60) { break } wheel(cx, h, mid, -300.); }
    click(cx, h, "sn-edit-60"); clear_probes(); frame(cx, h); let (row, form) = (rows("sn-edit-")[&60], at("sn-form")); assert!(form.top() > row.top() && form.top() < row.bottom() + px(40.), "{row:?} {form:?}");
    for _ in 0..4 { wheel(cx, h, mid, 300_000.); } input(cx, h, "!"); assert_eq!(cx.read(|cx| ws.read(cx).gx.snip.form.as_ref().unwrap().name.read(cx).value().to_string()).matches('!').count(), 1, "typed into the form out of view");
    click(cx, h, "sn-add"); clear_probes(); frame(cx, h); assert!(at("sn-form").top() > at("sn-add").top() && at("sn-form").top() < at("sn-add").bottom() + px(40.), "a new one at the top");
    change(cx, h, &ws, |w, _, _| { w.overlay = None; w.gx.snip.form = None; });
    let key = change(cx, h, &ws, |w, _, _| { w.center = Center::Agents; w.now_cards(2_000).first().map(|c| (c.key.clone(), c.done.len())) }).expect("a card"); assert_eq!(key.1, 200);
    change(cx, h, &ws, |w, _, _| { w.agents.done_open.insert(key.0.clone()); });
    long(cx, h, "ag-now", "ag-ih-i", 200);
}
/// A Markdown file with many diagrams: its preview lays out what shows, and a diagram is drawn when it comes into view.
#[gpui_kit::test]
fn a_long_markdown_file_with_diagrams_draws_what_shows(cx: &mut TestAppContext) {
    let md: String = (0..150).map(|i| format!("## Part {i}\n\nText of part {i}.\n\n```mermaid\nflowchart LR\n A{i} --> B{i}\n```\n\n")).collect();
    cx.executor().allow_parking();
    let (h, ws, r) = ex_open(cx, "lists-md", &[("a.md", &md)], "classic"); let file = format!("{r}/a.md");
    change(cx, h, &ws, |w, window, cx| { w.open_file(&file, window, cx); w.set_md_mode(&file, crate::ui::mdview::Mode::Preview, cx); });
    wait_for(cx, h, "its diagrams", |_| !PROBES.with(|p| p.borrow().keys().filter(|k| k.starts_with("diagram:")).cloned().collect::<Vec<_>>()).is_empty());
    clear_probes(); frame(cx, h); let n = PROBES.with(|p| p.borrow().keys().filter(|k| k.starts_with("diagram:")).cloned().collect::<Vec<_>>()).len(); assert!((1..20).contains(&n), "{n} of 150 diagrams");
    let text = cx.read(|cx| ws.read(cx).md_drawn_text(&file, cx)); assert!(text.contains("A149 --> B149") && text.contains("Text of part 149"), "the whole file is there to find and copy");
    // its own buttons work inside the text
    let b = PROBES.with(|p| p.borrow().iter().find(|(k, _)| k.starts_with("d:") && k.ends_with("-code")).map(|(_, b)| *b)).expect("Code"); let c = b.center();
    crate::uitests_open::click_abs(cx, h, c, gpui_kit::MouseButton::Left, Default::default()); clear_probes(); frame(cx, h); assert!(PROBES.with(|p| p.borrow().keys().any(|k| k.starts_with("dtext:"))), "Code shows the diagram's text");
}

/// The popups with a list a person opens over their work: Resume, templates, Move to…, folders, versions of a file, a
/// dropdown, a server's activity, the debugger's configurations and calls.
#[gpui_kit::test]
fn the_popups_build_only_the_rows_in_view(cx: &mut TestAppContext) {
    let (h, ws, r) = ex_open(cx, "lists-pop", &[("a.py", "x = 1\n")], "classic"); let file = format!("{r}/a.py");
    // Resume, with a day's name over its conversations
    change(cx, h, &ws, |w, window, cx| w.open_choice("resume", "s", window, cx)); frame(cx, h);
    change(cx, h, &ws, |w, _, _| { let c = w.choice.as_mut().unwrap(); c.sel = 0; c.items = (0..200).map(|i| crate::ui::choice::Item { id: format!("x{i}"), name: format!("Talk {i}"), group: if i < 9 { "Today".into() } else { "Older".into() }, ..Default::default() }).collect(); });
    long(cx, h, "choice-list", "ch-", 200); keys(cx, h, "choice-list", "ch-", &|cx| cx.read(|cx| ws.read(cx).choice.as_ref().unwrap().sel));
    // Insert Live Template
    change(cx, h, &ws, |w, window, cx| { w.choice = None; w.snip_pick_open("insert", window, cx); });
    change(cx, h, &ws, |w, _, _| w.gx.snip.pick.as_mut().unwrap().items = (0..200).map(|i| serde_json::from_value(json!({"name": format!("Part {i}"), "prefix": [format!("p{i}")], "body": "x"})).unwrap()).collect());
    long(cx, h, "sn-list", "sn-item-", 200); keys(cx, h, "sn-list", "sn-item-", &|cx| cx.read(|cx| ws.read(cx).gx.snip.pick.as_ref().unwrap().sel));
    // Move to…
    change(cx, h, &ws, |w, window, cx| { w.gx.snip.pick = None; let input = cx.new(|cx| gpui_component::input::InputState::new(window, cx)); w.files.mover = Some((vec![file.clone()], input, (0..300).map(|i| format!("{r}/dir{i:03}")).collect())); });
    long(cx, h, "fmv-list", "fmv-", 300);
    // what people did on a server
    change(cx, h, &ws, |w, _, _| { w.files.mover = None; w.team_dlg = Some(crate::ui::teamui::TeamDlg { machine: "m".into(), name: "Server".into(), data: Some(json!({"people": []})), activity: Some((String::new(), (0..300).map(|i| json!(format!("did {i}"))).collect())), ..Default::default() }); });
    long(cx, h, "tm-activity-list", "tm-line-", 300);
    // a file's versions
    change(cx, h, &ws, |w, _, _| { w.team_dlg = None; w.gx.history = Some(crate::ui::gitgutter::HistoryUi { path: file.clone(), list: Some(Ok((0..300).map(|i| serde_json::from_value(json!({"p": file, "t": 1_700_000_000_000u64 + i * 60_000, "h": format!("{i}"), "s": "Saved"})).unwrap()).collect())), sel: None, text: None, diff: None, empty_diff: false }); });
    let list = format!("lh-list:{file}"); LONG_ROWS.with(|c| c.set(0)); clear_probes(); frame(cx, h); assert!((5..900).contains(&LONG_ROWS.with(|c| c.get()))); let l = at(&format!("list:{list}")); assert!(l.size.height > px(100.) && l.top() >= px(0.) && l.bottom() < px(1200.), "{l:?}");
    // folders of this device
    change(cx, h, &ws, |w, window, cx| { w.gx.history = None; w.open_remote(window, cx); w.remote.dlg.as_mut().unwrap().browse = Some(("/here".into(), Some(Ok((0..300).map(|i| crate::core::fsx::Entry { name: format!("dir{i}"), path: format!("/here/dir{i}"), is_dir: true }).collect())))); });
    long(cx, h, "rb-list:/here", "rb-", 300);
    // the debugger's configurations (it opens at the one chosen), and its calls
    let st: crate::core::dap::State = serde_json::from_value(json!({"rev": 1, "root": r, "sess": {"id": "d", "name": "run", "status": "stopped", "reason": "breakpoint", "read": true, "threads": [{"id": 1, "name": "main"}], "thread": 1, "frame": 0, "frames": (0..300).map(|i| json!({"id": i, "name": format!("call{i}"), "path": file, "line": 1})).collect::<Vec<_>>()}})).unwrap();
    change(cx, h, &ws, |w, _, _| { w.overlay = None; w.remote.dlg = None; w.dbg.shown = true; w.dbg.h = 260.; w.dbg.st.insert(r.clone(), st); });
    long(cx, h, "dbg-stack", "dbg-frame-", 300);
    // a dropdown opens at its choice
    change(cx, h, &ws, |w, _, _| { w.dbg.shown = false; w.dd = Some(crate::ui::dropdown::Open { id: "dd-x".into(), at: point(px(300.), px(100.)), w: px(200.), items: (0..300).map(|i| crate::ui::dropdown::item(format!("v{i}"), format!("Choice {i}"))).collect(), sel: "v150".into(), on: std::rc::Rc::new(|_, _, _| {}) }); });
    let s = seen("dd-list:dd-x", "dd-x:v"); assert!(s.contains(&150) && !s.contains(&0), "{s:?}");
}
/// Side questions stay at the newest answer, until the person scrolls up to read an older one.
#[gpui_kit::test]
fn side_questions_stay_at_the_end_until_scrolled(cx: &mut TestAppContext) {
    let (h, ws) = open(cx, state(json!([]), json!({}))); frame(cx, h);
    let say = |w: &mut Workspace, n: usize| w.panes_ui.get_mut("s").unwrap().admin.log = (0..n).map(|i| (format!("question {i}"), "An answer. ".repeat(1 + i % 5))).collect();
    change(cx, h, &ws, |w, _, cx| { w.open_screen("s", "side", cx); say(w, 60); });
    let list = "scr-side:s"; let bottom = |i: usize| rows("side-q-").get(&i).map(|b| b.bottom()); let end = at(&format!("list:{list}")).bottom();
    assert!(bottom(59).is_some_and(|b| b <= end), "opens at the newest: {:?}", rows("side-q-").keys());
    change(cx, h, &ws, |w, _, _| say(w, 61)); assert!(bottom(60).is_some_and(|b| b <= end), "the new one shows");
    let mid = at(&format!("list:{list}")).center(); wheel(cx, h, mid, 1_500.); let s = seen(list, "side-q-"); assert!(!s.contains(&60), "{s:?}"); let place = rows("side-q-")[&s[0]];
    change(cx, h, &ws, |w, _, _| say(w, 62)); assert_eq!(rows("side-q-")[&s[0]], place, "reading an older one: it stays");
}
/// The "/" and "@" menus over the message box.
#[gpui_kit::test]
fn the_message_boxes_menus_follow_the_arrow_keys(cx: &mut TestAppContext) {
    let files: Vec<(String, &str)> = (0..150).map(|i| (format!("part{i:03}.txt"), "x")).collect(); let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    let (h, ws, _) = ex_open(cx, "lists-box", &files, "classic");
    let field = cx.read(|cx| ws.read(cx).panes_ui["s"].input.clone()); let sel = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).panes_ui["s"].sel);
    change(cx, h, &ws, |_, window, cx| field.update(cx, |f, cx| f.focus(window, cx)));
    input(cx, h, "/"); wait_for(cx, h, "the commands", |_| drawn("smi-0")); let n = cx.read(|cx| ws.read(cx).slash_items_pub("s").len()); assert!(n >= 12, "{n}");
    long(cx, h, "smlist-s", "smi-", n); keys(cx, h, "smlist-s", "smi-", &sel);
    change(cx, h, &ws, |_, window, cx| field.update(cx, |f, cx| f.set_value("", window, cx)));
    input(cx, h, "@part"); wait_for(cx, h, "the files", |_| drawn("fmi-0"));
    keys(cx, h, "fmlist-s", "fmi-", &sel);
}
