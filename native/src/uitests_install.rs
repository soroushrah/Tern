//! (0.18.2) The question before anything is installed, its state while it comes, and Settings → Languages & Tools, with real
//! clicks and a stand-in for core/installs.rs (nothing is downloaded, installed or removed here).
use crate::core::installs;
use crate::core::lsp::{Event, Status};
use crate::ui::shell::Workspace;
use crate::uitests::*;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// What the stand-in answers, and what it was asked: (what, its arguments).
#[derive(Default)]
struct Book { question: Value, list: Value, states: std::collections::HashMap<String, Value>, asked: Vec<(String, Value)>, older: bool }
type Fake = Arc<Mutex<Book>>;
fn fake(cx: &mut TestAppContext, ws: &Entity<Workspace>, b: Book) -> Fake {
    let f: Fake = Arc::new(Mutex::new(b)); let g = f.clone();
    cx.update(|cx| ws.update(cx, |w, _| w.inst.ask = Arc::new(move |root, what, mut a| {
        let mut b = g.lock().unwrap(); a["root"] = json!(root); b.asked.push((what.to_string(), a.clone()));
        Ok(match what { "question" => b.question.clone(), "list" => b.list.clone(), "answer" if a["answer"] == "yes" && !b.older => json!([]), "state" => b.states.get(a["id"].as_str().unwrap()).cloned().unwrap_or(json!({"state": "running", "step": "Downloading… 1 of 19 MB"})), _ => json!(true) })
    })));
    f
}
fn asked(f: &Fake, what: &str) -> Vec<Value> { f.lock().unwrap().asked.iter().filter(|x| x.0 == what).map(|x| x.1.clone()).collect() }
fn part(id: &str, suggested: bool) -> Value { let p = installs::part_of(id).unwrap(); json!({"id": p.id, "lang": p.lang, "language": installs::lang_name(p.lang), "kind": p.kind, "label": p.label, "size": p.size, "from": p.from, "licence": p.licence, "version": p.version, "group": crate::core::lsp_recipes::recipe_id(id).map(|r| r.group), "here": null, "job": {"state": "none"}, "suggested": suggested}) }
fn php() -> Value { json!({"lang": "php", "name": "PHP", "parts": [part("phpantom", true), part("intelephense", false), part("php-debug", false)]}) }
/// A project with a PHP file open, whose helper is missing.
fn php_project(cx: &mut TestAppContext, name: &str, w: f32, b: Book) -> (AnyWindowHandle, Entity<Workspace>, Fake, String) {
    let (mut st, root) = lsp_proj(&format!("inst-{name}"), &[("a.php", "<?php\n"), ("b.css", "a{}\n")]); let f = format!("{root}/a.php");
    st["projects"][0]["tabs"] = json!([{"path": f}]); st["projects"][0]["active"] = json!(f);
    let (h, ws) = open_sized(cx, st, w, 900.); let fake = fake(cx, &ws, b); frame(cx, h);
    cx.update(|cx| ws.update(cx, |w, cx| w.on_lsp(Event::Status(format!("{root}::php"), "PHPantom".into(), Status::Missing("PHPantom".into())), cx)));
    (h, ws, fake, root)
}
fn seen(cx: &mut TestAppContext, h: AnyWindowHandle, name: &str) -> bool { clear_probes(); frame(cx, h); drawn(name) }
fn soon(cx: &mut TestAppContext, h: AnyWindowHandle, name: &str) { let n = name.to_string(); wait_for(cx, h, name, move |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(100)); seen(cx, h, &n) }); }
fn toast(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> String { cx.read(|cx| ws.read(cx).toast.clone().map(|t| t.to_string()).unwrap_or_default()) }

/// One question for PHP with what comes; Choose… takes the other engine instead (never both); the yes goes to the project's
/// machine, the status bar says how far it is, and the question is gone.
#[gpui_kit::test]
fn a_language_is_asked_about_before_anything_is_installed(cx: &mut TestAppContext) {
    let (h, ws, f, root) = php_project(cx, "ask", 1440., Book { question: php(), ..Default::default() });
    soon(cx, h, "inst-bar"); assert!(["inst-go", "inst-choose", "inst-later", "inst-never", "st-lsp"].iter().all(|n| drawn(n)) && !drawn("st-lsp-install"), "one offer");
    assert_eq!(cx.read(|cx| ws.read(cx).inst.qs.iter().map(|q| (q.name.clone(), q.pick.clone())).collect::<Vec<_>>()), [("PHP".to_string(), vec!["phpantom".to_string()])]);
    assert!(asked(&f, "answer").is_empty(), "nothing without a click");
    // asked once, however often the helper is missing
    cx.update(|cx| ws.update(cx, |w, cx| w.on_lsp(Event::Status(format!("{root}::php"), "PHPantom".into(), Status::Missing("PHPantom".into())), cx))); frame(cx, h); assert_eq!(asked(&f, "question").len(), 1);
    click(cx, h, "inst-choose"); clear_probes(); frame(cx, h); click(cx, h, "inst-pick-intelephense"); click(cx, h, "inst-pick-php-debug");
    assert_eq!(cx.read(|cx| ws.read(cx).inst.qs[0].pick.clone()), ["intelephense", "php-debug"], "one of the two engines");
    click(cx, h, "inst-go"); assert!(!seen(cx, h, "inst-bar") && drawn("st-inst") && drawn("st-inst-cancel") && !drawn("st-lsp"));
    assert_eq!(asked(&f, "answer"), [json!({"lang": "php", "answer": "yes", "ids": ["intelephense", "php-debug"], "root": root})]);
    wait_for(cx, h, "how far it is", |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(100)); cx.read(|cx| ws.read(cx).inst.runs.iter().any(|r| r.step.contains("1 of 19 MB"))) });
    for id in ["intelephense", "php-debug"] { f.lock().unwrap().states.insert(id.into(), json!({"state": "done"})); }
    wait_for(cx, h, "done", |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(100)); cx.read(|cx| ws.read(cx).inst.runs.is_empty()) });
    assert_eq!(toast(cx, &ws), "Intelephense, PHP Debug installed"); let _ = std::fs::remove_dir_all(&root);
}
/// (0.18.2) What another project asks for on the same machine came with this one's yes: its question goes. So does one whose helper
/// runs by now (set up from another device).
#[gpui_kit::test]
fn a_question_that_was_answered_elsewhere_goes(cx: &mut TestAppContext) {
    let (h, ws, f, root) = php_project(cx, "stale", 1440., Book { question: php(), ..Default::default() }); soon(cx, h, "inst-bar"); let asks = |cx: &mut TestAppContext| cx.read(|cx| ws.read(cx).inst.qs.iter().map(|q| q.root.clone()).collect::<Vec<_>>());
    let other = |cx: &mut TestAppContext| { cx.update(|cx| ws.update(cx, |w, cx| w.inst_ask("/another/project", "php", None, false, None, cx))); wait_for(cx, h, "both ask", |cx| asks(cx).len() == 2); };
    other(cx); clear_probes(); frame(cx, h); click(cx, h, "inst-go"); f.lock().unwrap().question = Value::Null; f.lock().unwrap().states.insert("phpantom".into(), json!({"state": "done"}));
    wait_for(cx, h, "both are answered", |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(100)); asks(cx).is_empty() });
    f.lock().unwrap().question = php(); cx.update(|cx| ws.update(cx, |w, cx| w.inst_ask(&root, "php", None, false, None, cx))); wait_for(cx, h, "asked again", |cx| asks(cx).len() == 1);
    f.lock().unwrap().question = Value::Null; cx.update(|cx| ws.update(cx, |w, cx| w.on_lsp(Event::Status(format!("{root}::php"), "PHPantom".into(), Status::Running), cx))); wait_for(cx, h, "it runs", |cx| asks(cx).is_empty());
    // "Don't ask again" is for every project of the machine
    f.lock().unwrap().question = php(); cx.update(|cx| ws.update(cx, |w, cx| w.inst_ask(&root, "php", None, false, None, cx))); other(cx); f.lock().unwrap().question = Value::Null; clear_probes(); frame(cx, h); click(cx, h, "inst-never"); wait_for(cx, h, "never", |cx| asks(cx).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}
/// Every language and every kind of tool: one question on the screen, never two. A card hides the bar; the card of the
/// language itself takes its place, a tool's gives it back; what is being installed is not asked about again.
#[gpui_kit::test]
fn one_install_question_at_a_time(cx: &mut TestAppContext) {
    let (h, ws, f, root) = php_project(cx, "one", 1440., Book::default());
    let ask = |cx: &mut TestAppContext, lang: &str, id: Option<&str>, again: bool| { let n = asked(&f, "question").len();
        let mut parts: Vec<Value> = installs::PARTS.iter().filter(|p| p.lang == lang).map(|p| part(p.id, false)).collect(); let i = parts.iter().position(|p| id.is_none_or(|i| p["id"] == i)).unwrap(); parts[i]["suggested"] = json!(true);
        f.lock().unwrap().question = json!({"lang": lang, "name": installs::lang_name(lang), "parts": parts});
        cx.update(|cx| ws.update(cx, |w, cx| w.inst_ask(&root, lang, id, again, None, cx))); wait_for(cx, h, "asked", |_| asked(&f, "question").len() > n); cx.run_until_parked(); clear_probes(); frame(cx, h) };
    // (the open file is PHP: the status bar has no Install of its own while PHP is asked about)
    let shown = |cx: &mut TestAppContext| { clear_probes(); frame(cx, h); assert!(!(drawn("st-lsp-install") && cx.read(|cx| ws.read(cx).inst_asks("php"))), "the status bar offers it a second time"); (drawn("inst-bar"), drawn("inst-card")) };
    let clear = |cx: &mut TestAppContext| cx.update(|cx| ws.update(cx, |w, _| { w.inst.qs.clear(); w.inst.dlg = None; w.inst.runs.clear(); }));
    wait_for(cx, h, "PHP is asked about", |_| !asked(&f, "question").is_empty());
    let mut langs: Vec<&str> = installs::PARTS.iter().map(|p| p.lang).collect(); langs.dedup();
    for lang in langs {
        // the language's own card, before and after its bar; Esc answers it for now
        clear(cx); ask(cx, lang, None, false); assert_eq!(shown(cx), (true, false), "{lang}"); ask(cx, lang, None, true); assert_eq!(shown(cx), (false, true), "{lang}"); ask(cx, lang, None, false); assert_eq!(shown(cx), (false, true), "{lang}");
        press(cx, h, "escape"); assert_eq!(shown(cx), (false, false), "{lang}: closed");
        // the bar's yes: not asked about again while it comes
        ask(cx, lang, None, false); click(cx, h, "inst-go"); ask(cx, lang, None, false); assert_eq!(shown(cx), (false, false), "{lang}: it comes already");
    }
    for p in installs::PARTS.iter() {
        clear(cx); ask(cx, "php", None, false); ask(cx, p.lang, Some(p.id), true); assert_eq!(shown(cx), (false, true), "{}", p.id);
        press(cx, h, "escape"); assert_eq!(shown(cx), (true, false), "{}: the language's question is back", p.id);
        ask(cx, p.lang, Some(p.id), true); click(cx, h, "inst-go"); let first = installs::PARTS.iter().find(|x| x.lang == "php").unwrap().id; let group = |id: &str| crate::core::lsp_recipes::recipe_id(id).map(|r| r.group); // (of two engines for a language one is enough)
        assert_eq!(shown(cx), (group(p.id) != group(first), false), "{}: installed for the tool, so not asked for the language", p.id);
        clear(cx);
    }
    // a file that is formatted when it is saved does not take the place of a card
    ask(cx, "duckdb", Some("duckdb"), true); ask(cx, "prettier", Some("prettier"), false); assert_eq!(cx.read(|cx| ws.read(cx).inst.dlg.as_ref().map(|q| q.lang.clone())), Some("duckdb".into()));
    let _ = std::fs::remove_dir_all(&root);
}
/// "Not now" goes to the machine and leaves "PHP: not installed" in the status bar, whose Install takes what is suggested; a
/// failure comes back with its reason and Try again; Cancel ends it. In the smallest window too.
#[gpui_kit::test]
fn not_now_leaves_a_way_to_install_in_the_status_bar(cx: &mut TestAppContext) {
    let (h, ws, f, root) = php_project(cx, "later", 1440., Book { question: php(), ..Default::default() });
    soon(cx, h, "inst-bar"); click(cx, h, "inst-later"); assert!(!seen(cx, h, "inst-bar") && drawn("st-lsp") && drawn("st-lsp-install"));
    assert_eq!(asked(&f, "answer"), [json!({"lang": "php", "answer": "not_now", "root": root})]);
    click(cx, h, "st-lsp"); soon(cx, h, "inst-card"); assert!(!drawn("inst-bar")); click(cx, h, "inst-never"); assert_eq!(asked(&f, "answer")[1]["answer"], "never");
    f.lock().unwrap().states.insert("phpantom".into(), json!({"state": "failed", "error": "The download failed: no network"}));
    clear_probes(); frame(cx, h); click(cx, h, "st-lsp-install"); soon(cx, h, "inst-error"); assert!(drawn("inst-card")); assert_eq!(asked(&f, "answer")[2]["ids"], json!(["phpantom"]));
    f.lock().unwrap().states.remove("phpantom"); click(cx, h, "inst-go"); assert!(!seen(cx, h, "inst-card")); click(cx, h, "st-inst-cancel"); assert_eq!((asked(&f, "cancel")[0]["id"].as_str(), asked(&f, "cancel")[0]["now"].as_bool()), (Some("phpantom"), Some(true)));
    f.lock().unwrap().states.insert("phpantom".into(), json!({"state": "failed", "error": "Cancelled"}));
    wait_for(cx, h, "cancelled", |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(100)); cx.read(|cx| ws.read(cx).inst.runs.is_empty()) }); assert!(!seen(cx, h, "inst-card"), "cancelled: no error"); let _ = std::fs::remove_dir_all(&root);
    // the smallest window has no room for the bar between its panels: the status bar says it, and its tap opens the card
    let (h, ws, f, root) = php_project(cx, "small", 800., Book { question: php(), ..Default::default() });
    wait_for(cx, h, "the question", |cx| cx.read(|cx| ws.read(cx).inst.qs.len() == 1)); assert!(!seen(cx, h, "inst-bar")); click(cx, h, "st-lsp"); soon(cx, h, "inst-card"); click(cx, h, "inst-choose"); clear_probes(); frame(cx, h); click(cx, h, "inst-pick-php-debug"); click(cx, h, "inst-go");
    assert_eq!(asked(&f, "answer")[0]["ids"], json!(["phpantom", "php-debug"])); let _ = std::fs::remove_dir_all(&root);
}
/// A tool needed right now (Reformat Code, the Java debugger) is a card, in words that say what; Esc closes it and answers
/// nothing; after Install what was asked for goes on. For an older Tern elsewhere it says to update that one.
#[gpui_kit::test]
fn a_tool_that_is_needed_now_is_offered_and_then_used(cx: &mut TestAppContext) {
    let q = json!({"lang": "prettier", "name": "Prettier", "parts": [part("prettier", true)]});
    let (h, ws, f, root) = php_project(cx, "tool", 1440., Book::default()); wait_for(cx, h, "PHP is asked about", |_| !asked(&f, "question").is_empty()); f.lock().unwrap().question = q;
    let need = |cx: &mut TestAppContext| { let (e, r) = (installs::not_here(installs::part_of("prettier").unwrap()), root.clone()); assert!(cx.update(|cx| ws.update(cx, |w, cx| !w.tool_missing(&r, "syntax error", false, |_, _, _| {}, cx) && w.tool_missing(&r, &e, false, |w, _, cx| w.flash("Formatted", cx), cx)))); };
    need(cx); soon(cx, h, "inst-card"); assert!(!drawn("inst-choose") && !drawn("inst-never") && drawn("inst-later")); press(cx, h, "escape"); assert!(!seen(cx, h, "inst-card") && asked(&f, "answer").is_empty());
    need(cx); soon(cx, h, "inst-card"); click(cx, h, "inst-go"); f.lock().unwrap().states.insert("prettier".into(), json!({"state": "done"}));
    wait_for(cx, h, "what was asked for", |cx| { cx.executor().advance_clock(std::time::Duration::from_millis(100)); toast(cx, &ws) == "Formatted" });
    // an older Tern on the other machine: its answer is no list of installations, and the request that needs it goes on at once
    { let mut b = f.lock().unwrap(); b.older = true; b.question["older"] = json!(true); } cx.update(|cx| ws.update(cx, |w, cx| w.flash("", cx)));
    need(cx); soon(cx, h, "inst-older"); click(cx, h, "inst-go"); wait_for(cx, h, "the request again", |cx| toast(cx, &ws) == "Formatted"); let _ = std::fs::remove_dir_all(&root);
}
/// A database type whose client is missing: Install in the dialog, next to why the test failed.
#[gpui_kit::test]
fn a_database_offers_what_it_needs(cx: &mut TestAppContext) {
    let (h, ws, f, root) = php_project(cx, "db", 1440., Book::default());
    cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.db_open_dialog(None, window, cx); let e = installs::not_here(installs::part_of("duckdb").unwrap()); if let Some(d) = w.db.dlg.as_mut() { d.picking = false; d.test = Some(Err(e)); } })).unwrap();
    assert!(seen(cx, h, "dbdlg-install")); click(cx, h, "dbdlg-install"); assert_eq!(asked(&f, "answer")[0]["ids"], json!(["duckdb"])); assert!(!seen(cx, h, "dbdlg-install") && drawn("st-inst")); let _ = std::fs::remove_dir_all(&root);
}
/// Settings → Languages & Tools: every tool by category with its state; Install, Update, Remove, off here and everywhere, which
/// engine; a search; the choices that go with the languages.
#[gpui_kit::test]
fn settings_has_every_tool_and_what_can_be_done_with_it(cx: &mut TestAppContext) {
    let row = |id: &str, more: Value| { let mut v = part(id, false); for (k, x) in more.as_object().unwrap() { v[k] = x.clone(); } v };
    let list = json!([row("phpantom", json!({"here": "1.1.0", "used": true, "chosen": true})), row("intelephense", json!({"yours": "/opt/homebrew/bin/intelephense"})), row("laravel-lsp", json!({"no_need": true})), row("gopls", json!({"here": "0.20.0", "update": true, "used": true})),
        row("codelldb", json!({})), row("prettier", json!({"job": {"state": "failed", "error": "No Node"}})), row("duckdb", json!({"here": "1.0.0"})), row("go-sdk", json!({"here": "1.27.1"})), row("django-stubs", json!({"here": "5.2.0"})), row("golangci-lint", json!({"here": "2.16.0"}))]);
    for width in [1440., 800.] {
        let (h, ws, f, root) = php_project(cx, &format!("set{width}"), width, Book { list: list.clone(), ..Default::default() });
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| { w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "lsp".into(); } })).unwrap();
        soon(cx, h, "tool-phpantom");
        for id in ["gopls", "codelldb", "prettier", "duckdb", "laravel-lsp"] { assert!(drawn(&format!("tool-state-{id}")), "{id}"); }
        for l in ["Suggestions while typing", "Parameter help", "Inlay hints", "PHP engine", "Python: type problems", "Go: inlay hints", "Go: build tags", "Rust: check with Clippy"] { assert!(drawn(&format!("set-ctl:{l}")), "{l}"); }
        assert!(drawn("tool-go-gopls") && drawn("tool-go-codelldb") && !drawn("tool-go-phpantom") && !drawn("tool-go-intelephense") && !drawn("tool-more-codelldb"), "Update, Install; what is here has none");
        if width < 1000. { let _ = std::fs::remove_dir_all(&root); continue }
        click(cx, h, "seg-sugg-Off"); click(cx, h, "seg-pyall-All"); assert!(cx.read(|cx| { let s = &ws.read(cx).saved.settings; !s.suggest_typing && s.py_all }));
        click(cx, h, "seg-engine-php-Intelephense"); assert_eq!(asked(&f, "engine")[0]["id"], "intelephense"); assert!(asked(&f, "answer").is_empty());
        // (the rest is further down: the search brings it up)
        click(cx, h, "tools-search"); input(cx, h, "phpantom"); frame(cx, h);
        soon(cx, h, "tool-more-phpantom"); click(cx, h, "tool-more-phpantom"); clear_probes(); frame(cx, h); assert!(!drawn("tool-more-phpantom:use") && drawn("tool-more-phpantom:remove")); click(cx, h, "tool-more-phpantom:off"); assert_eq!(asked(&f, "off")[0], json!({"id": "phpantom", "off": true, "root": root}));
        soon(cx, h, "tool-more-phpantom"); click(cx, h, "tool-more-phpantom"); clear_probes(); frame(cx, h); click(cx, h, "tool-more-phpantom:off-all"); assert_eq!(cx.read(|cx| ws.read(cx).saved.settings.lsp_off.clone()), ["php"]);
        soon(cx, h, "tool-go-phpantom"); click(cx, h, "tool-go-phpantom"); assert!(cx.read(|cx| ws.read(cx).saved.settings.lsp_off.is_empty()), "Turn on");
        soon(cx, h, "tool-more-phpantom"); click(cx, h, "tool-more-phpantom"); clear_probes(); frame(cx, h); click(cx, h, "tool-more-phpantom:remove"); assert_eq!(asked(&f, "remove")[0]["id"], "phpantom");
        // (only what Tern turns off can be turned off)
        for (id, off) in [("go-sdk", false), ("django-stubs", false), ("golangci-lint", true)] { press(cx, h, "cmd-a"); input(cx, h, id); let m = format!("tool-more-{id}"); soon(cx, h, &m); click(cx, h, &m); clear_probes(); frame(cx, h); assert_eq!((drawn(&format!("{m}:off")), drawn(&format!("{m}:remove"))), (off, true), "{id}"); click(cx, h, &m); clear_probes(); frame(cx, h); click(cx, h, "tools-search"); }
        press(cx, h, "cmd-a"); input(cx, h, "gopls"); soon(cx, h, "tool-go-gopls"); wait_for(cx, h, "only it", |cx| !seen(cx, h, "tool-phpantom")); click(cx, h, "tool-go-gopls"); assert_eq!(asked(&f, "answer")[0]["ids"], json!(["gopls"]));
        press(cx, h, "cmd-a"); input(cx, h, "vadimcn"); soon(cx, h, "tool-codelldb"); assert!(!drawn("tool-phpantom") && !drawn("set-ctl:Inlay hints")); input(cx, h, "zzz"); assert!(!seen(cx, h, "tool-codelldb")); soon(cx, h, "tools-none"); let _ = std::fs::remove_dir_all(&root);
    }
}

/// The browser on a server is no extra: turned on by a tap or by Claude, Tern asks nothing and goes on with it.
#[gpui_kit::test]
fn a_servers_browser_is_turned_on_with_no_question(cx: &mut TestAppContext) {
    let (h, ws, _, root) = php_project(cx, "claude-browser", 1200., Book::default()); let id = "ab".repeat(32);
    cx.update(|cx| ws.update(cx, |w, _| { w.inst.qs.clear(); w.inst.ask = Arc::new(|_, f, _| panic!("asked {f}")); }));
    for on in [true, false] {
        let (n, rx) = crate::core::db::mcp::test_request(); let rx = std::cell::RefCell::new(rx); let got = std::cell::RefCell::new(None); let req = json!({"tool": "tern_remote", "args": {"op": "browser", "machine": id, "on": on}});
        cx.update_window(h, |_, window, cx| ws.update(cx, |w, cx| w.tern_request(n, req, window, cx))).unwrap();
        wait_for(cx, h, "Claude's answer", |_| { let r = rx.borrow_mut().try_recv().ok(); let any = r.is_some(); *got.borrow_mut() = r; any });
        // (it went to the machine, which is not there in a test)
        assert!(got.into_inner().unwrap().is_err()); cx.update(|cx| ws.update(cx, |w, cx| w.remote_browser(&id, on, cx))); assert!(!seen(cx, h, "inst-card") && !drawn("inst-bar"));
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// Remove, and the person has a copy of the same helper: that one runs at once, not the removed one until the project closes.
#[gpui_kit::test]
fn a_removed_helper_makes_way_for_the_persons_own(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let (st, root) = lsp_proj("inst-own", &[("x.yaml", "a: 1\n")]); let d = std::env::temp_dir().join(format!("tern-inst-own-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let (servers, own) = (d.join("servers"), d.join("own")); let set_up = servers.join("node_modules/.bin");
    for p in [&set_up, &own] { std::fs::create_dir_all(p).unwrap(); let f = p.join("yaml-language-server"); std::fs::write(&f, crate::core::lsp::fake::SCRIPT).unwrap(); std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    let starts = |p: &std::path::Path| std::fs::read_to_string(p.join("log")).unwrap_or_default().lines().filter(|l| l.contains("\"m\": \"initialize\"")).count();
    let (h, ws) = open(cx, st); cx.executor().allow_parking(); let f = format!("{root}/x.yaml"); let gone = set_up.join("yaml-language-server");
    cx.update(|cx| ws.update(cx, |w, _| { w.lsp.off.store(false, std::sync::atomic::Ordering::Relaxed); *w.lsp.test_install.lock().unwrap() = Some((servers.clone(), format!("{}:/usr/bin:/bin", own.display()))); w.inst.ask = Arc::new(move |_, what, a| { assert_eq!((what, a["id"].as_str()), ("remove", Some("yaml-ls"))); std::fs::remove_file(&gone).unwrap(); Ok(json!(true)) }); }));
    wait_for(cx, h, "the one set up", |cx| { cx.update(|cx| ws.update(cx, |w, _| { let _ = w.lsp.server(&root, &f, &w.lsp_tx); })); starts(&set_up) == 1 }); wait_for(cx, h, "it runs", |cx| cx.read(|cx| ws.read(cx).lsp.running(&root).len() == 1)); assert_eq!(starts(&own), 0);
    cx.update(|cx| ws.update(cx, |w, cx| w.inst_do(&root, "remove", json!({"id": "yaml-ls"}), cx))); wait_for(cx, h, "the person's own", |_| starts(&own) == 1);
    cx.update(|cx| ws.update(cx, |w, _| w.lsp.stop_root(None))); for p in [d.to_string_lossy().to_string(), root] { let _ = std::fs::remove_dir_all(p); }
}
