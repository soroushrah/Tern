//! Screen tour (0.10.0, developer only): the real Workspace drawn by Metal in an off-screen window and saved as PNG
//! pictures, for UX reviews (a newcomer looks at the real screens, not at the code). Built only with the `tour`
//! feature, never in a release:
//!   cargo run --features tour -- --ui-tour /some/dir
//! It runs with a made-up HOME, state and Keychain (TERN_NO_ENGINE keeps secrets in memory): never this Mac's own.
use crate::ui::shell::Workspace;
use gpui_kit::{px, size, AnyWindowHandle, AppContext, Entity, VisualTestAppContext};
use serde_json::json;

pub struct Tour { pub cx: VisualTestAppContext, pub h: AnyWindowHandle, pub ws: Entity<Workspace>, pub dir: std::path::PathBuf, n: usize }

impl Tour {
    /// Draw the window as it is now and save it as `NN-name.png`.
    /// `TERN_TOUR_ONLY=agents`: only the pictures whose name has it.
    pub fn shot(&mut self, name: &str) {
        if std::env::var("TERN_TOUR_ONLY").is_ok_and(|o| !name.contains(&o)) { return }
        for _ in 0..3 { let _ = self.cx.update_window(self.h, |_, window, _| window.refresh()); self.cx.run_until_parked(); }
        self.n += 1;
        match self.cx.capture_screenshot(self.h) {
            Ok(img) => { let p = self.dir.join(format!("{:02}-{name}.png", self.n)); if let Err(e) = img.save(&p) { eprintln!("tour: {name}: {e}") } else { println!("tour: {}", p.display()) } }
            Err(e) => eprintln!("tour: {name}: {e}"),
        }
    }
    /// (0.12.0) Draw a window of its own and save it.
    pub fn shot_win(&mut self, id: u64, name: &str) {
        let ws = self.ws.clone();
        let Some(h) = self.cx.read(|cx| ws.read(cx).wins.handle_of(id)) else { eprintln!("tour: {name}: no window {id}"); return };
        for _ in 0..3 { let _ = self.cx.update_window(h, |_, window, _| window.refresh()); self.cx.run_until_parked(); }
        self.n += 1;
        match self.cx.capture_screenshot(h) {
            Ok(img) => { let p = self.dir.join(format!("{:02}-{name}.png", self.n)); if let Err(e) = img.save(&p) { eprintln!("tour: {name}: {e}") } else { println!("tour: {}", p.display()) } }
            Err(e) => eprintln!("tour: {name}: {e}"),
        }
    }
    pub fn ws<R>(&mut self, f: impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>) -> R) -> R {
        let ws = self.ws.clone();
        self.cx.update_window(self.h, |_, window, cx| ws.update(cx, |w, cx| f(w, window, cx))).unwrap()
    }
}

fn fixture(home: &std::path::Path) -> serde_json::Value {
    let proj = home.join("Projects/shop"); let _ = std::fs::create_dir_all(proj.join("src"));
    let _ = std::fs::write(proj.join("src/app.py"), "def main():\n    print('hello')\n");
    let _ = std::fs::write(proj.join("README.md"), "# Shop\n");
    let _ = std::fs::write(proj.join("package.json"), r#"{"name":"shop","scripts":{"dev":"vite","build":"vite build","test":"vitest"},"dependencies":{"vue":"^3.4.0"}}"#);
    let sess = |id: &str| json!({"id": id, "title": "Session 1", "mode": "acceptEdits", "msgs": [], "status": "done", "usage": {"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0}, "cost": 0.0, "turns": 0});
    json!({"projects": [
        {"id": "p", "name": "shop", "root": proj.to_string_lossy(), "color": "#7aa2ff", "tabs": [], "sessions": [sess("s")], "activeSession": "s", "split": "1", "panes": ["s"],
            "inbox": [{"id": "i1", "kind": "run", "title": "Review PR #42: fix login", "summary": "Looks good; one test missing for empty passwords.", "state": "new", "created": 1797400000000u64, "automation": "a1"},
                      {"id": "i2", "kind": "task", "title": "Upgrade Vue to 3.5", "summary": "Done: 3 files changed, tests pass.", "state": "seen", "created": 1797300000000u64}]},
        {"id": "r", "name": "api", "root": "tern://m-office/home/me/api", "color": "#e0a050", "tabs": [], "sessions": [sess("s2")], "activeSession": "s2", "split": "1", "panes": ["s2"]}],
        "activeId": "p", "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "acceptEdits", "startModeAsk": true, "claudeEngine": "stream",
            "remoteMacs": [{"id": "m-office", "name": "Office server", "server": true}, {"id": "m-studio", "name": "Studio"}]},
        "layout": {"tree": 264, "claude": 600, "term": 240, "claudeDock": "side", "claudeH": 320, "claudeOpen": true}, "showTree": true})
}

/// (0.13.0) Automations live on a machine (a window keeps none of its own): the office server's two, as Agents reads
/// them from it.
fn automations(home: &std::path::Path) -> crate::ui::agents2::Machine2 {
    let root = home.join("Projects/shop").to_string_lossy().to_string();
    let a = |v: serde_json::Value| serde_json::from_value::<crate::core::remote::serverauto2::Auto2>(v).expect("a tour automation");
    crate::ui::agents2::Machine2 { automations: vec![
        a(json!({"id": "a1", "name": "Review new pull requests", "on": true, "root": root, "what": "Review new pull requests and put the review in the Inbox.", "when": {"kind": "time", "every_min": 60}})),
        a(json!({"id": "a2", "name": "Morning summary", "on": false, "root": root, "what": "Summarize yesterday's commits.", "when": {"kind": "time", "at": "09:00", "days": ["mon", "tue", "wed", "thu", "fri"]}}))],
        ..Default::default() }
}

fn agents_busy(w: &mut crate::ui::shell::Workspace) {
    use crate::core::{claude::Msg, session::Status, team};
    let now = team::now();
    let base = w.saved.projects[0].sessions[0].clone();
    let tool = |id: &str, name: &str, sum: &str, ms: u64, run: bool| -> Msg { Msg::Tool(Box::new(serde_json::from_value(json!({"id": id, "name": name, "summary": sum, "state": if run { "run" } else { "done" }, "ms": ms})).expect("a tour tool"))) };
    let mk = |id: &str, title: &str, model: &str, cost: f64, mins: u64, st: Status, msgs: Vec<Msg>| { let mut s = base.clone(); s.id = id.into(); s.title = title.into(); s.model_pref = Some(model.into()); s.convo.cost = cost; s.convo.status = st; s.convo.turn_t0 = Some(now - mins * 60_000); s.convo.msgs = msgs.into(); s };
    let mut b = vec![tool("1", "Read", "src/app.py", 9000, false), tool("2", "Grep", "checkout", 1000, false), tool("3", "Edit", "src/app.py", 20000, false), tool("4", "Bash", "npm test", 4000, false)];
    b.push(Msg::Tool(Box::new(serde_json::from_value(json!({"id": "sub", "name": "Task", "summary": "", "state": "run", "agent": {"description": "Find every checkout call", "type": "Explore", "status": "running", "tokens": 900, "tools": 4, "ms": 0, "last": "Grep checkout"}})).expect("a tour agent"))));
    b.push(tool("5", "Bash", "npm test -- checkout", 0, true));
    let mut done = mk("s-old", "Search", "sonnet", 0.4, 0, Status::Done, vec![]);
    done.wt = Some(crate::core::store::Worktree { path: "/tmp/tour-wt".into(), branch: "tern/search".into(), base: "main".into(), base_sha: String::new(), merged: false });
    w.chat.live.insert("s-b".into());
    let p = &mut w.saved.projects[0];
    p.sessions = vec![base.clone(), mk("s-m", "Release manager", "claude-sonnet-5-6", 1.10, 41, Status::Done, vec![tool("m1", "Read", "", 3000, false), tool("m2", "Bash", "", 1000, false), tool("m3", "Read", "", 6000, false)]),
        mk("s-b", "Builder", "claude-opus-5-5", 3.40, 23, Status::Working, b), mk("s-r", "Reviewer", "claude-sonnet-5-6", 0.20, 4, Status::Working, vec![tool("r1", "Read", "", 2000, false), tool("r2", "Read", "the diff", 0, true)]),
        mk("s-q", "Fix login bug", "claude-sonnet-5-6", 0.1, 1, Status::Waiting, vec![Msg::Perm { id: "p1".into(), tool: "Bash".into(), input: json!({"command": "npm test"}), suggestions: vec![], state: crate::core::claude::PermState::Pending, note: None }]), done];
    let task = |id: &str, to: &str| serde_json::from_value::<team::TeamTask>(json!({"id": id, "from": "s-m", "to": to, "title": "Checkout", "brief": "", "status": "working", "created": now - 41 * 60_000})).expect("a tour task");
    p.team = vec![task("t1", "s-b"), task("t2", "s-r")];
    p.inbox = serde_json::from_value(json!([{"id": "d1", "kind": "task", "title": "Search · Speed up search", "summary": "Done", "sid": "s-old", "state": "new", "created": now - 600_000, "files": ["a"]},
        {"id": "d2", "kind": "run", "title": "Nightly dependency check", "summary": "Nothing to update.", "state": "seen", "created": now - 7_200_000},
        {"id": "d3", "kind": "task", "title": "Upgrade Vue to 3.5", "summary": "It stopped.", "state": "seen", "created": now - 90_000_000, "failed": true}])).expect("tour items");
    let run = |id: &str, root: &str, title: &str, st: &str, note: &str| serde_json::from_value::<crate::core::remote::serverruns::RunRec>(json!({"id": id, "root": root, "title": title, "text": "", "stage": "work", "status": st, "note": note, "started": now - 120_000, "created": now - 130_000, "ended": now - 3_600_000, "cost": 0.03, "model": "claude-haiku-5-5"})).expect("a tour run");
    w.remote.runs.insert("m-office".into(), vec![run("r1", "/home/me/api", "Nightly docs check", "working", "Editing README.md"), run("r2", "/home/me/api", "Update the changelog", "done", ""), run("r3", "/home/me/docs-site", "Fix broken links", "done", ""), run("r4", "/home/me/docs-site", "Spell check", "done", "")]);
}

fn databases(home: &std::path::Path) -> serde_json::Value {
    let root = home.join("Projects/shop").to_string_lossy().to_string();
    json!({"folders": {root: {"dbs": [
        {"id": "d1", "name": "shop local", "engine": "postgres", "host": "127.0.0.1", "port": 5432, "user": "shop", "database": "shop", "env": "local"},
        {"id": "d2", "name": "shop prod", "engine": "mysql", "host": "db.internal", "port": 3306, "user": "ro", "database": "shop", "env": "prod", "ssh": {"host": "bastion.example.com", "user": "me", "port": 22, "key": ""}}],
        "bookmarks": [{"id": "b1", "name": "Dev server", "url": "http://localhost:5173"}]}}})
}

pub fn run(dir: Option<&str>) {
    let dir = dir.map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("tern-tour"));
    let _ = std::fs::create_dir_all(&dir);
    // a made-up person: own HOME, own state, secrets in memory
    let home = std::env::temp_dir().join(format!("tern-tour-home-{}", std::process::id())); let _ = std::fs::remove_dir_all(&home); let _ = std::fs::create_dir_all(home.join(".tern/native"));
    let st = home.join(".tern/native/state.json");
    let fx = fixture(&home);
    if let Err(e) = serde_json::from_value::<crate::core::store::Saved>(fx.clone()) { panic!("tour state does not parse: {e}") }
    std::fs::write(&st, fx.to_string()).unwrap();
    std::fs::write(home.join(".tern/native/databases.json"), databases(&home).to_string()).unwrap();
    // (before Tern looks for programs)
    if let Ok(bin) = std::env::var("TERN_TOUR_HELPERS") { unsafe { std::env::set_var("PATH", format!("{bin}:{}", std::env::var("PATH").unwrap_or_default())); } }
    unsafe { std::env::set_var("HOME", &home); std::env::set_var("TERN_NATIVE_STATE", &st); std::env::set_var("TERN_NO_ENGINE", "1");
        std::env::set_var("TERN_PASTEBOARD", "tern-tour"); std::env::set_var("TERN_TRASH_DIR", home.join(".Trash")); std::env::set_var("TERN_CODESPACES", "1"); std::env::set_var("TERN_DOCKER_BIN", "/usr/bin/false"); }
    let mut cx = VisualTestAppContext::with_asset_source(gpui_kit::platform::current_platform(false), std::sync::Arc::new(crate::assets::Assets));
    cx.update(|cx| { crate::app::toolkit(cx); crate::ui::shell::bind_keys(cx); crate::ui::chat::bind_keys(cx); crate::ui::overlays::bind_keys(cx); crate::ui::choice::bind_keys(cx); crate::ui::webpanel::bind_keys(cx); crate::ui::actions::bind(cx, &crate::core::keymap::load().0);
        let _ = cx.text_system().add_fonts(crate::assets::FONTS.iter().map(|b| std::borrow::Cow::Borrowed(*b)).collect()); });
    let mut ws: Option<Entity<Workspace>> = None;
    // TERN_TOUR_SIZE=800x500: the smallest window
    let (w0, h0) = std::env::var("TERN_TOUR_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).unwrap_or((1440., 900.));
    let h = cx.open_offscreen_window(size(px(w0), px(h0)), |window, cx| { let w = cx.new(|cx| Workspace::new(None, window, cx)); ws = Some(w.clone()); let root = crate::ui::wins::PanelWin::main(w, cx); cx.new(|cx| gpui_component::Root::new(root, window, cx)) }).unwrap();
    cx.run_until_parked();
    let mut t = Tour { cx, h: h.into(), ws: ws.unwrap(), dir, n: 0 };
    // TERN_TOUR_HELPERS=<a folder with a language engine>: the language helpers' screens, with that engine
    if std::env::var("TERN_TOUR_HELPERS").is_ok() { helpers(&mut t, &home) } else if std::env::var("TERN_TOUR_FILES").is_ok() { files(&mut t, &home) } else { steps(&mut t) }
    let _ = std::fs::remove_dir_all(&home);
}

use crate::ui::shell::Center;
use gpui_kit::point;

/// Back to the plain window between screens.
fn reset(t: &mut Tour) {
    t.ws(|w, _, cx| { w.overlay = None; w.choice = None; w.dbg.shown = false; w.show_term = false; w.proj_menu = None; w.remote.menu = false; w.remote.net_dlg = None; w.remote.acct_dlg = None; w.remote.dlg = None; w.center = Center::Editor; cx.notify(); });
}
fn settings(t: &mut Tour, tab: &str) {
    reset(t);
    let tab = tab.to_string();
    t.ws(move |w, window, cx| { w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = tab; } cx.notify(); });
}

fn steps(t: &mut Tour) {
    // the person has two Claude keys, one machine online
    t.ws(|w, _, cx| { let _ = crate::core::claude_keys::add(&mut w.saved.settings, "Work", "sk-ant-api03-tour"); let _ = crate::core::claude_keys::add(&mut w.saved.settings, "Personal", "sk-ant-oat01-tour");
        w.remote.states.insert("m-office".into(), crate::core::remote::client::LinkState::Online { host: "office".into(), home: "/home/me".into(), version: "0.10.0".into(), via: "direct".into(), rtt: 12 });
        w.agents.machines.insert("m-office".into(), automations(std::path::Path::new(&std::env::var("HOME").unwrap_or_default())));
        cx.notify(); });
    t.shot("main-window");
    // adding a project / a machine
    t.ws(|w, _, cx| { w.remote.menu = true; w.remote.menu_at = Some(point(px(560.), px(24.))); cx.notify(); }); t.shot("globe-menu");
    reset(t); t.ws(|w, window, cx| { w.open_remote(window, cx); cx.notify(); }); t.shot("connect-dialog");
    t.ws(|w, _, cx| { if let Some(d) = w.remote.dlg.as_mut() { d.ssh_open = true; } cx.notify(); }); t.shot("connect-install-over-ssh");
    reset(t); t.ws(|w, window, cx| { w.open_remote(window, cx); w.cs_open(window, cx); cx.notify(); }); t.shot("connect-codespaces");
    reset(t); t.ws(|w, window, cx| { w.open_overlay("switcher", window, cx); cx.notify(); }); t.shot("project-switcher");
    // a project's own settings
    reset(t); t.ws(|w, _, cx| { w.proj_menu = Some(("p".into(), point(px(120.), px(40.)))); cx.notify(); }); t.shot("project-tab-menu");
    reset(t); t.ws(|w, _, cx| { w.open_proj_dlg("p", cx); cx.notify(); }); t.shot("project-settings");
    t.ws(|w, _, cx| { if let Some(d) = w.remote.net_dlg.as_mut() { d.v = Some(crate::core::netvia::NetVia { machine: "m-office".into(), name: "Office server".into(), claude: true, web: true, ..Default::default() }); } if let Some(d) = w.remote.acct_dlg.as_mut() { d.1 = Some("Work".into()); } cx.notify(); }); t.shot("project-settings-through-machine");
    reset(t); t.ws(|w, _, cx| { w.switch_project("r"); cx.notify(); }); t.shot("remote-project");
    t.ws(|w, _, cx| { w.open_proj_dlg("r", cx); cx.notify(); }); t.shot("remote-project-settings");
    reset(t); t.ws(|w, _, cx| { w.switch_project("p"); cx.notify(); });
    // Settings, every page
    // (0.17.0) Claude Code behind on each machine (this one, one that Homebrew updates, one that is up to date)
    { use crate::core::claude_update::Info; let i = |v: &str, l: &str, needs: &str| Info { version: v.into(), latest: l.into(), cmd: if needs.is_empty() { "claude update".into() } else { String::new() }, needs: needs.into(), start_mode: "manual".into() };
      t.ws(move |w, _, cx| { for m in ["m-office", "m-studio"] { w.remote.states.insert(m.into(), crate::core::remote::client::LinkState::Online { host: m.into(), home: "/home/me".into(), version: "0.17.0".into(), via: String::new(), rtt: 9 }); }
        w.claude_up.info.insert(String::new(), i("2.1.341", "2.1.355", "")); w.claude_up.info.insert("m-office".into(), i("2.1.330", "2.1.352", "Installed with Homebrew: brew upgrade claude-code")); w.claude_up.info.insert("m-studio".into(), i("2.1.355", "2.1.355", "")); cx.notify(); }); }
    reset(t); t.shot("claude-update-chat");
    settings(t, "claude"); t.ws(|w, _, cx| { w.dd = None; cx.notify(); }); t.shot("claude-update-settings");
    for (tab, _) in crate::ui::overlays::SETTINGS_TABS { settings(t, tab); t.shot(&format!("settings-{tab}")); }
    // databases, docker, web, agents
    reset(t); t.ws(|w, _, cx| w.open_db(cx)); t.shot("databases");
    t.ws(|w, window, cx| { w.db_open_dialog(None, window, cx); cx.notify(); }); t.shot("database-new-connection");
    reset(t); t.ws(|w, window, cx| { w.open_db(cx); w.db_open_dialog(Some("d2".into()), window, cx); cx.notify(); }); t.shot("database-edit-ssh");
    reset(t); t.ws(|w, _, cx| { w.center = Center::Docker; cx.notify(); }); t.shot("docker");
    t.ws(|w, window, cx| { w.dk_open_dialog(None, window, cx); cx.notify(); }); t.shot("docker-add-server");
    reset(t); t.ws(|w, _, cx| { w.center = Center::Web; cx.notify(); }); t.shot("web");
    reset(t); t.ws(|w, _, cx| w.open_agents(cx)); t.shot("agents");
    t.ws(|w, _, cx| { w.agents.page = crate::ui::agents::Page::New; cx.notify(); }); t.shot("agents-new-automation");
    t.ws(|w, _, cx| { w.agents.page = crate::ui::agents::Page::Autos; cx.notify(); }); t.shot("agents-automations");
    // (0.16.0) Now, busy: a question, a manager with its workers and a subagent, another machine's run, completed work
    t.ws(|w, _, cx| { agents_busy(w); w.show_claude = false; w.agents.page = crate::ui::agents::Page::Overview; cx.notify(); });
    t.shot("agents-now-dark");
    t.ws(|w, _, cx| { w.agents.done_open.insert("p".into()); w.agents.clear_ask = Some("p".into()); cx.notify(); }); t.shot("agents-now-completed");
    t.ws(|w, window, cx| { w.agents.done_open.clear(); w.agents.clear_ask = None; w.saved.settings.theme = "light".into(); w.retheme = true; cx.notify(); }); t.shot("agents-now-light");
    t.ws(|w, _, cx| { w.show_claude = true; cx.notify(); }); t.shot("agents-now-with-chat");
    t.ws(|w, window, cx| { w.saved.settings.theme = "dark".into(); w.remote.runs.clear(); let p = &mut w.saved.projects[0]; p.team.clear(); p.inbox.clear(); p.sessions.truncate(1); cx.notify(); }); t.shot("agents-now-all-clear");
    reset(t); t.ws(|w, window, cx| { w.open_overlay("run", window, cx); cx.notify(); }); t.shot("run-tasks");
    reset(t); t.ws(|w, window, cx| { w.open_overlay("actions", window, cx); cx.notify(); }); t.shot("find-action");
    reset(t); t.ws(|w, window, cx| { w.open_choice("model", "s", window, cx); cx.notify(); }); t.shot("claude-model-picker");
    // (0.10.0, second pass) the rest of the app
    reset(t); t.ws(|w, _, cx| { w.set_health(crate::core::claude_health::Health::Missing, cx); cx.notify(); }); t.shot("chat-claude-code-missing");
    t.ws(|w, _, cx| { w.set_health(crate::core::claude_health::Health::Ok { version: "2.1.348".into() }, cx); cx.notify(); });
    reset(t); t.ws(|w, _, cx| { w.open_agents(cx); w.agents.page = crate::ui::agents::Page::Auto2("m-office".into(), "a1".into()); cx.notify(); }); t.shot("agents-automation");
    reset(t); t.ws(|w, _, cx| { w.center = Center::Web; cx.notify(); }); t.shot("web-with-bookmark");
    t.ws(|w, window, cx| { w.web_open_dialog(None, None, window, cx); cx.notify(); }); t.shot("web-add-page");
    // (0.18.1) the page's machine is offline; a page that did not load
    reset(t); t.ws(|w, _, cx| { w.saved.settings.remote_macs.push(crate::core::store::RemoteMac { id: "m-off".into(), name: "Office server".into(), ..Default::default() }); w.remote.off.insert("m-off".into()); w.remote.states.insert("m-off".into(), crate::core::remote::client::LinkState::Offline("no answer".into()));
        w.saved.projects[0].net = Some(crate::core::netvia::NetVia { machine: "m-off".into(), name: "Office server".into(), claude: false, web: true, ..Default::default() }); w.net_sync(); w.web_open("https://shop.example/orders", cx); }); t.shot("web-offline");
    t.ws(|w, _, cx| { let id = w.web.tabs.last().unwrap().id.clone(); w.web_set_here(&id, true, cx); w.web_failed(&id, "", "Could not connect to the server."); w.saved.settings.theme = "light".into(); cx.notify(); }); t.shot("web-failed-light");
    t.ws(|w, _, cx| { w.saved.projects[0].net = None; w.net_sync(); w.web.tabs.clear(); w.saved.settings.remote_macs.retain(|m| m.id != "m-off"); w.saved.settings.theme = "dark".into(); cx.notify(); });
    reset(t); t.ws(|w, cx_w, cx| { w.dbg.shown = true; let _ = cx_w; cx.notify(); }); t.shot("debug-panel");
    reset(t); t.ws(|w, window, cx| { w.pkg_dialog_open(false, window, cx); cx.notify(); }); t.shot("packages-add");
    reset(t); t.ws(|w, _, cx| { w.show_term = true; cx.notify(); }); t.shot("terminal");
    // (0.17.1) the rail's views, one at a time
    reset(t); t.ws(|w, _, _| w.show_tree()); t.shot("rail-1-files");
    t.ws(|w, _, cx| w.toggle_view(crate::ui::shell::Center::Database, cx)); t.shot("rail-2-databases");
    t.ws(|w, _, cx| w.toggle_view(crate::ui::shell::Center::Database, cx)); t.shot("rail-3-hidden");
    // (0.10.1) Find in Files from a clicked folder
    reset(t); t.ws(|w, window, cx| { let d = w.project().map(|p| format!("{}/src", p.root)).unwrap_or_default(); w.files_click(&d, true, false, false, window, cx); w.run_keymap_action("FindInPath", window, cx); cx.notify(); });
    t.ws(|w, window, cx| { if let Some(i) = w.overlay.as_ref().and_then(|o| o.input.clone()) { i.update(cx, |s, cx| s.set_value("main", window, cx)); } w.search_query(cx); cx.notify(); });
    for _ in 0..60 { t.cx.advance_clock(std::time::Duration::from_millis(100)); t.cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(30)); let done = { let ws = t.ws.clone(); t.cx.read(|cx| ws.read(cx).overlay.as_ref().is_some_and(|o| o.sr.done && !o.sr.hits.is_empty())) }; if done { break } }
    t.shot("find-in-clicked-folder");
    // (0.10.1) a menu opened at the bottom edge stays inside the window
    reset(t); t.ws(|w, _, cx| { let f = w.project().map(|p| format!("{}/README.md", p.root)).unwrap_or_default(); w.files.sel = vec![f.clone()]; w.files.menu = Some((vec![f], point(px(300.), px(860.)))); cx.notify(); }); t.shot("tree-menu-at-the-bottom");
    t.ws(|w, _, cx| { w.files.menu = None; cx.notify(); });
    reset(t); t.ws(|w, _, cx| { w.saved.settings.tool_one_line = false; cx.notify(); });
    // (0.12.0) a Claude session and the Databases view in a window of their own (the owner's main case); the main window
    // without them; a tab's menu; the update card with long notes in a narrow window
    reset(t);
    let id = t.ws(|w, _, cx| { let pid = w.saved.active_id.clone().unwrap_or_default();
        let s2 = w.new_session(cx);
        let id = w.move_to_new_window(crate::core::store::Piece { kind: "view".into(), id: "database".into(), pid: pid.clone() }, None, cx);
        w.move_to_window(crate::core::store::Piece { kind: "session".into(), id: s2, pid }, id, None, cx); id });
    for _ in 0..5 { t.cx.run_until_parked(); }
    t.shot("windows-main-without-them");
    t.shot_win(id, "windows-database-and-session");
    t.ws(move |w, _, cx| { if let Some(x) = w.wins.get_mut(id) { x.active = 0; } cx.notify(); });
    t.shot_win(id, "windows-database-shown");
    t.ws(|w, _, cx| { let f = w.project().map(|p| format!("{}/README.md", p.root)).unwrap_or_default(); w.wins.tab_menu = Some((crate::core::store::Piece { kind: "view".into(), id: "docker".into(), pid: "p".into() }, point(px(30.), px(330.)))); let _ = f; cx.notify(); });
    t.shot("windows-rail-menu");
    t.ws(|w, _, cx| { w.wins.tab_menu = None; w.merge_all_windows(cx); cx.notify(); });
    t.shot("windows-merged-back");
    // (0.18.1) a terminal tab's menu; the question before terminals close while something runs in them
    reset(t);
    t.ws(|w, _, cx| { use crate::ui::terminal::{RunState, TermTab};
        for (id, title, run) in [("tc1", "Terminal 1", None), ("tc2", "npm run dev", Some(RunState::Running)), ("tc3", "Tests", Some(RunState::Ok))] { let surf = crate::ui::termsurface::TermSurface::new(cx); surf.screen().process(b"  VITE ready in 312 ms\r\n\r\n[ended]\r\n"); w.terms.push(TermTab { id: id.into(), proj: "p".into(), title: title.into(), cmd: run.map(|_| "npm run dev".into()), cwd: std::env::temp_dir().to_string_lossy().to_string(), surf, pty: None, run, heavy: false, after: None, env: vec![], url: None }); }
        w.active_term = Some("tc2".into()); w.show_term = true; w.wins.tab_menu = Some((crate::core::store::Piece { kind: "term".into(), id: "tc2".into(), pid: "p".into() }, point(px(560.), px(560.)))); cx.notify(); });
    t.shot("termclose-menu");
    t.ws(|w, _, cx| { w.wins.tab_menu = None; w.term_ask = Some(crate::ui::termclose::TermAsk::picture()); cx.notify(); });
    t.shot("termclose-question");
    t.ws(|w, _, cx| { w.saved.settings.theme = "light".into(); cx.notify(); });
    t.shot("termclose-question-light");
    t.ws(|w, _, cx| { w.term_ask = None; w.saved.settings.theme = "dark".into(); w.terms.clear(); w.show_term = false; cx.notify(); });
    lists(t);

}

/// (0.18.1) The long lists: Claude's screens, a subagent, a Markdown file with diagrams, Move to….
fn lists(t: &mut Tour) {
    use gpui_kit::point;
    use std::rc::Rc;
    reset(t);
    let root = t.ws(|w, _, _| w.root());
    t.ws(|w, _, cx| { w.retheme = true; w.set_session("s", cx); });
    let _ = std::fs::create_dir_all(format!("{root}/.claude"));
    let _ = std::fs::write(format!("{root}/.claude/settings.local.json"), json!({"permissions": {"allow": (0..80).map(|i| format!("Bash(npm run part{i}:*)")).collect::<Vec<_>>(), "deny": ["Read(.env)"]}}).to_string());
    let _ = std::fs::write(format!("{root}/.claude/settings.json"), json!({"hooks": {"PostToolUse": (0..30).map(|i| json!({"matcher": format!("Edit{i}"), "hooks": [{"type": "command", "command": format!("npm run lint{i}")}]})).collect::<Vec<_>>()}}).to_string());
    let kid = |i: usize| json!({"kind": "tool", "id": format!("k{i}"), "name": "Bash", "summary": format!("step {i}"), "state": "done", "result": "done\nand more", "input": {"command": "ls"}});
    let msgs = json!([{"kind": "user", "text": "Look at everything"}, {"kind": "tool", "id": "a1", "name": "Task", "summary": "look", "state": "run", "input": {"prompt": "Look at everything"}, "agent": {"description": "Look at the shop", "type": "Explore", "status": "running", "tokens": 1200, "tools": 60, "ms": 5000},
        "kids": (0..60).map(|i| if i % 4 == 3 { json!({"kind": "text", "text": format!("Part {i} is **fine**: `total()` adds up the lines.")}) } else { kid(i) }).collect::<Vec<_>>()}]);
    t.ws(|w, _, cx| { w.overlay = None; w.center = crate::ui::shell::Center::Editor; w.show_claude = true; w.sess_mut("s").unwrap().convo.msgs = serde_json::from_value(msgs).unwrap(); cx.notify(); }); t.shot("lists-chat");
    t.ws(|w, _, cx| w.open_agent("s", Some("a1".into()), cx)); t.shot("lists-subagent");
    t.ws(|w, _, cx| w.open_agent("s", None, cx));
    for (sc, data) in [("resume", Some(json!((0..80).map(|i| json!({"id": format!("c{i}"), "title": format!("Fix the total of order {i}"), "turns": 3 + i, "mtime": 1797400000 - i * 5000})).collect::<Vec<_>>()))), ("rewind", None), ("permissions", None), ("hooks", None), ("agents", None),
        ("mcp", Some(json!({"mcpServers": [{"name": "github", "status": "connected", "tools": [1, 2]}, {"name": "jira", "status": "failed"}]}))), ("workspace", Some(json!({"diff": {"stats": {"filesCount": 60, "linesAdded": 120, "linesRemoved": 7}, "perFileStats": (0..60).map(|i| json!({"path": format!("src/f{i}.ts"), "status": "modified", "added": 2, "removed": 1})).collect::<Vec<_>>()}}))),
        ("skills", Some(json!({"skills": (0..40).map(|i| json!({"name": format!("skill-{i}"), "description": "Reviews the change and says what is wrong with it. ".repeat(1 + i % 4)})).collect::<Vec<_>>()}))), ("side", None)] {
        t.ws(|w, _, cx| w.open_screen("s", sc, cx)); t.cx.run_until_parked();
        t.ws(|w, _, cx| { if let Some(d) = data { w.panes_ui.get_mut("s").unwrap().screen_data = Some(Rc::new(Ok(d))); } if sc == "side" { w.panes_ui.get_mut("s").unwrap().admin.log = (0..12).map(|i| (format!("Question {i}?"), "The total adds up the lines, then takes the **discount** off.".into())).collect(); } cx.notify(); });
        t.shot(&format!("lists-{sc}"));
    }
    t.ws(|w, _, cx| w.close_screen("s", cx));
    let md: String = "# Orders\n\nHow an order is worked out.\n\n".to_string() + &(0..12).map(|i| format!("## Part {i}\n\nThe lines are added up, then **the discount** is taken off ([more](README.md)).\n\n```mermaid\nflowchart LR\n A[Order {i}] --> B{{Discount?}}\n B -->|yes| C[Take off]\n B -->|no| D[Total]\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n")).collect::<String>();
    let f = format!("{root}/ORDERS.md"); let _ = std::fs::write(&f, md);
    t.ws(|w, window, cx| { w.show_claude = false; w.show_term = false; w.open_file(&f, window, cx); w.set_md_mode(&f, crate::ui::mdview::Mode::Preview, cx); });
    for _ in 0..12 { let _ = t.cx.update_window(t.h, |_, window, _| window.refresh()); t.cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(80)); }
    t.shot("lists-markdown"); t.ws(|w, _, cx| w.set_md_mode(&f, crate::ui::mdview::Mode::Split, cx)); t.shot("lists-markdown-split");
    t.ws(|w, window, cx| { let input = cx.new(|cx| gpui_component::input::InputState::new(window, cx).placeholder("Move to which folder? Type to filter")); w.files.mover = Some((vec![f.clone()], input, (0..90).map(|i| format!("{root}/src/area{i}")).collect())); cx.notify(); }); t.shot("lists-move-to");
    t.ws(|w, _, cx| { w.files.mover = None; w.dd = Some(crate::ui::dropdown::Open { id: "tour".into(), at: point(px(500.), px(120.)), w: px(220.), items: (0..90).map(|i| crate::ui::dropdown::item(format!("v{i}"), format!("Choice {i}"))).collect(), sel: "v45".into(), on: Rc::new(|_, _, _| {}) }); cx.notify(); }); t.shot("lists-dropdown");
    t.ws(|w, _, cx| { w.dd = None; w.open_agents(cx); w.agents.page = crate::ui::agents::Page::Overview; w.saved.projects[0].inbox = (0..60).map(|i| serde_json::from_value(json!({"id": format!("i{i}"), "kind": "turn", "title": format!("Work {i}"), "summary": "Done: tests pass.", "sid": "s", "files": [], "state": "seen", "created": 1000 - i})).unwrap()).collect(); w.agents.done_open.insert("p".into()); cx.notify(); }); t.shot("lists-agents-now");
    // much waiting, among it values to type in; a new tab with many saved pages; the snippets with their form; Run after a delete
    t.ws(|w, _, cx| { w.vars.asks = (0..12).map(|i| ("m-office".to_string(), serde_json::from_value(json!({"id": format!("k{i}"), "kind": "vars", "state": "open", "why": "To read the cards", "fields": [{"name": format!("TOKEN_{i}"), "secret": true, "desc": "The company account"}]})).unwrap())).collect(); cx.notify(); }); t.shot("lists-needs-you");
    t.ws(|w, window, cx| { w.vars.asks.clear(); w.db.store.bookmarks = (0..60).map(|i| crate::core::db::store::Bookmark { id: format!("b{i}"), name: format!("Page {i}"), url: format!("http://localhost:{}", 3000 + i) }).collect(); w.center = crate::ui::shell::Center::Web; w.web_new_tab(window, cx); }); t.shot("lists-new-tab");
    t.ws(|w, window, cx| { w.saved.settings.user_snippets = (0..40).map(|i| serde_json::from_value(json!({"lang": "python", "name": format!("Mine {i}"), "prefix": format!("m{i}"), "body": "print($1)"})).unwrap()).collect(); w.gx.snip.lang = Some("python".into()); w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "snippets".into(); } }); t.shot("lists-snippets");
    t.ws(|w, window, cx| w.snip_form_open(Some(1), window, cx)); t.shot("lists-snippets-form"); t.ws(|w, _, _| { w.gx.snip.form = None; w.overlay = None; });
    let _ = std::fs::create_dir_all(format!("{root}/.tern")); let _ = std::fs::write(format!("{root}/.tern/tasks.json"), r#"{"tasks": [{"name": "serve", "command": "npm start"}, {"name": "clean", "command": "rm -rf ${nobody}/dist"}, {"name": "old", "command": "true"}]}"#);
    t.ws(|w, window, cx| w.open_overlay("run", window, cx)); for _ in 0..12 { t.cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(50)); } t.shot("run-own-tasks");
    t.ws(|w, window, cx| w.task_form_open(Some("old".into()), window, cx)); for _ in 0..12 { t.cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(50)); } t.shot("run-edit-task"); t.ws(|w, window, cx| w.task_form_delete(window, cx)); for _ in 0..12 { t.cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(50)); } t.shot("run-deleted-task");
}

/// Wait for something from a background thread (at most 20 s).
fn soon(t: &mut Tour, what: &str, f: impl Fn(&Workspace) -> bool) {
    for _ in 0..400 {
        t.cx.run_until_parked(); let ws = t.ws.clone(); if t.cx.read(|cx| f(ws.read(cx))) { return }
        std::thread::sleep(std::time::Duration::from_millis(50)); t.cx.advance_clock(std::time::Duration::from_millis(50)); let _ = t.cx.update_window(t.h, |_, window, _| window.refresh());
    }
    eprintln!("tour: {what} did not come");
}
/// (0.18.2) The language helpers' screens in both themes: suggestions, parameters, the install question, Settings.
fn helpers(t: &mut Tour, home: &std::path::Path) {
    let root = home.join("Projects/shop"); let py = root.join("src/app.py").to_string_lossy().to_string(); let php = root.join("cart.php").to_string_lossy().to_string();
    let _ = std::fs::write(&py, "import os\n\n\ndef total(prices: list[float], discount: float = 0.0) -> float:\n    \"\"\"What the order costs, the discount taken off.\"\"\"\n    return sum(prices) * (1 - discount)\n\n\ndef place() -> str:\n    here = ");
    let _ = std::fs::write(&php, "<?php\n\nfunction total(array $prices): float\n{\n    return array_sum($prices);\n}\n");
    let typed = |t: &mut Tour, text: &str| for c in text.chars() { let _ = t.cx.update_window(t.h, |_, window, cx| { window.dispatch_keystroke(gpui_kit::Keystroke { key: c.to_string(), key_char: Some(c.to_string()), ..Default::default() }, cx); }); t.cx.run_until_parked(); };
    t.ws(|w, _, _| w.lsp.off.store(false, std::sync::atomic::Ordering::Relaxed));
    for theme in ["dark", "light"] {
        t.ws(|w, window, cx| { w.saved.settings.theme = theme.into(); w.retheme = true; w.overlay = None; w.inst.dlg = None; w.inst.qs.clear(); w.show_claude = false; w.open_file(&py, window, cx); cx.notify(); });
        soon(t, "the file", |w| w.editors.docs.contains_key(&py)); 
        let end = std::fs::metadata(&py).map(|m| m.len() as usize).unwrap_or(0);
        let put = |t: &mut Tour| t.ws(|w, window, cx| { if let Some(st) = w.editors.docs.get(&py).map(|d| d.state.clone()) { st.update(cx, |s, cx| { let all = s.text().len(); s.set_selected_range(end.min(all)..all, cx); s.focus(window, cx); }); } });
        put(t); typed(t, "os.path.jo"); soon(t, "suggestions", |w| w.sug.list.as_ref().is_some_and(|l| l.shown())); std::thread::sleep(std::time::Duration::from_millis(400)); t.cx.run_until_parked();
        t.shot(&format!("suggestions-{theme}"));
        t.ws(|w, _, cx| w.sug_close(cx)); put(t); typed(t, "total("); soon(t, "parameters", |w| w.par.now.is_some()); t.shot(&format!("parameters-{theme}"));
        t.ws(|w, window, cx| { w.inst.qs.clear(); w.open_file(&php, window, cx); w.inst_ask(&root.to_string_lossy(), "php", None, true, None, cx); }); soon(t, "the install question", |w| w.inst.dlg.is_some()); t.shot(&format!("install-question-{theme}"));
        t.ws(|w, _, cx| { if let Some(q) = w.inst.dlg.as_mut() { q.choose = true; } cx.notify(); }); t.shot(&format!("install-choose-{theme}"));
        t.ws(|w, _, cx| w.inst_ask(&root.to_string_lossy(), "duckdb", Some("duckdb"), true, None, cx)); soon(t, "the card", |w| w.inst.dlg.is_some()); t.shot(&format!("install-tool-{theme}"));
        t.ws(|w, window, cx| { w.inst.dlg = None; w.inst.qs.clear(); w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "lsp".into(); } cx.notify(); }); soon(t, "the tools", |w| w.inst.list.is_some()); t.shot(&format!("languages-and-tools-{theme}"));
        t.ws(|w, window, cx| if let Some((i, _)) = w.inst.search.as_ref() { i.clone().update(cx, |i, cx| i.set_value("python", window, cx)); }); t.shot(&format!("languages-and-tools-found-{theme}"));
        t.ws(|w, window, cx| if let Some((i, _)) = w.inst.search.as_ref() { i.clone().update(cx, |i, cx| i.set_value("", window, cx)); });
        t.ws(|w, _, cx| { w.overlay = None; w.show_claude = true; let s = w.sess_mut("s").unwrap(); s.convo.status = crate::core::session::Status::Working; s.convo.queued = ["Use the shop's own currency", "And add a test for an empty cart"].iter().map(|x| crate::core::session::Queued { text: x.to_string(), images: vec![], uuid: x.to_string() }).collect(); cx.notify(); }); t.shot(&format!("queued-{theme}"));
    }
}
/// (0.18.2) TERN_TOUR_FILES=1: large files, the preview's search, dropped files, chips, the Structure panel, Safe Delete, Review, in both themes.
fn files(t: &mut Tour, home: &std::path::Path) {
    let root = home.join("Projects/shop"); let at = |n: &str| root.join(n).to_string_lossy().to_string();
    let line = |i: usize| format!("2026-12-25 04:{:02}:{:02} INFO  [worker-{}] request {i:07} finished in {} ms: GET /api/orders/{}\n", i / 60 % 60, i % 60, i % 8, i % 450, i * 7);
    let (large, read, md, php) = (at("export.log"), at("server.log"), at("GUIDE.md"), at("Cart.php"));
    std::fs::write(&large, (0..80_000).map(line).collect::<String>()).unwrap(); std::fs::write(&read, (0..330_000).map(line).collect::<String>()).unwrap();
    std::fs::write(&md, "# Shop guide\n\nHow the **shop** works, for people new to it.\n\n## Orders\n\nAn order has lines; the shop adds the tax.\n\n| Step | Who |\n|---|---|\n| Pay | the shop |\n| Send | the store |\n\n```sh\nnpm run shop\n```\n").unwrap();
    std::fs::write(&php, "<?php\n\nclass Cart\n{\n    private array $lines = [];\n\n    public function add(string $name, float $price): void\n    {\n        $this->lines[] = [$name, $price];\n    }\n\n    public function total(): float\n    {\n        return array_sum(array_column($this->lines, 1));\n    }\n}\n").unwrap();
    std::fs::write(at("order.php"), "<?php\n\n$cart = new Cart();\n$cart->add('Tea', 4.5);\necho $cart->total();\n").unwrap(); std::fs::write(at("notes.pdf"), "%PDF-1.4\n").unwrap(); std::fs::write(at("data.csv"), "a,b\n1,2\n").unwrap();
    let git = |a: &[&str]| { let _ = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-C"]).arg(&root).args(a).output(); };
    let rows = |k: usize| (0..60_000).map(|i| format!("{i:07},{}\n", i * k)).collect::<String>(); std::fs::write(at("prices.csv"), rows(3)).unwrap(); git(&["init", "-q"]); git(&["add", "."]); git(&["commit", "-qm", "one"]); std::fs::write(at("prices.csv"), rows(7)).unwrap();
    let key = |t: &mut Tour, k: &'static str| { let _ = t.cx.update_window(t.h, |_, window, cx| { window.dispatch_keystroke(gpui_kit::Keystroke::parse(k).unwrap(), cx); }); t.cx.run_until_parked(); };
    let typed = |t: &mut Tour, text: &str| for c in text.chars() { let _ = t.cx.update_window(t.h, |_, window, cx| { window.dispatch_keystroke(gpui_kit::Keystroke { key: c.to_string(), key_char: Some(c.to_string()), ..Default::default() }, cx); }); t.cx.run_until_parked(); };
    let wait = |t: &mut Tour, ms: u64| for _ in 0..ms / 50 { t.cx.run_until_parked(); std::thread::sleep(std::time::Duration::from_millis(50)); t.cx.advance_clock(std::time::Duration::from_millis(50)); let _ = t.cx.update_window(t.h, |_, window, _| window.refresh()); };
    for theme in ["dark", "light"] {
        t.ws(|w, window, cx| { w.saved.settings.theme = theme.into(); w.retheme = true; w.overlay = None; w.center = Center::Editor; w.show_claude = false; w.saved.show_tree = true; w.open_file(&large, window, cx); cx.notify(); });
        soon(t, "the large file", |w| w.editors.docs.contains_key(&large)); wait(t, 300); t.shot(&format!("large-file-{theme}"));
        t.ws(|w, window, cx| { w.open_file(&read, window, cx); w.big_focus(&read, window, cx); }); wait(t, 600); key(t, "cmd-f"); key(t, "cmd-a"); typed(t, "0329"); wait(t, 900); t.shot(&format!("read-only-search-{theme}"));
        t.ws(|w, window, cx| w.open_file(&md, window, cx)); wait(t, 300); t.ws(|w, _, cx| w.set_md_mode(&md, crate::ui::mdview::Mode::Preview, cx)); wait(t, 300); key(t, "cmd-f"); key(t, "cmd-a"); typed(t, "shop"); wait(t, 500); t.shot(&format!("preview-search-{theme}")); key(t, "escape");
        t.ws(|w, window, cx| w.open_file(&php, window, cx)); wait(t, 300); t.ws(|w, window, cx| w.run_keymap_action("ActivateStructureToolWindow", window, cx)); wait(t, 800); t.shot(&format!("structure-panel-{theme}"));
        t.ws(|w, window, cx| if let Some(st) = w.editors.docs.get(&php).map(|d| d.state.clone()) { st.update(cx, |s, cx| { let o = s.text().to_string().find("function total").unwrap() + 11; s.set_selected_range(o..o, cx); s.focus(window, cx); }); }); wait(t, 300);
        t.ws(|w, window, cx| w.run_keymap_action("SafeDelete", window, cx)); soon(t, "the usages", |w| w.overlay.is_some()); wait(t, 300); t.shot(&format!("safe-delete-{theme}"));
        t.ws(|w, window, cx| { w.overlay = None; w.run_keymap_action("ActivateStructureToolWindow", window, cx); w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "keymap".into(); } cx.notify(); }); wait(t, 300); t.shot(&format!("shortcuts-{theme}"));
        t.ws(|w, _, cx| { w.overlay = None; w.show_claude = true; w.attach("s", vec![at("notes.pdf"), at("data.csv"), at("src")], cx); cx.notify(); }); wait(t, 400);
        let drag = |t: &mut Tour, e: gpui_kit::FileDropEvent| { let _ = t.cx.update_window(t.h, |_, window, cx| window.dispatch_event(gpui_kit::PlatformInput::FileDrop(e), cx)); t.cx.run_until_parked(); };
        let over = point(px(1100.), px(500.)); drag(t, gpui_kit::FileDropEvent::Entered { position: over, paths: gpui_kit::ExternalPaths(vec![at("order.php").into()].into()) }); drag(t, gpui_kit::FileDropEvent::Pending { position: over }); t.shot(&format!("chips-and-drop-{theme}")); drag(t, gpui_kit::FileDropEvent::Exited);
        t.ws(|w, _, cx| { let ids: Vec<u64> = w.panes_ui.get("s").map(|l| l.files.iter().map(|f| f.id).collect()).unwrap_or_default(); for id in ids { w.detach_file("s", id, cx); } w.show_claude = false; w.refresh_git(); w.center = Center::Review; cx.notify(); }); soon(t, "Review", |w| w.review_ui.as_ref().is_some_and(|u| !u.files.is_empty())); wait(t, 500); t.shot(&format!("review-large-change-{theme}"));
    }
}
