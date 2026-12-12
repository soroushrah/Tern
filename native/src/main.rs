#![recursion_limit = "256"]
mod assets;
mod backend;
pub use backend::{claude_bin, extras};
#[path = "../../src-tauri/src/clieng.rs"] #[allow(dead_code)] mod clieng;
#[path = "../../src-tauri/src/tap.rs"] #[allow(dead_code)] mod tap;
mod core;
mod theme;
mod ui;
#[cfg(test)] mod uitests;

use gpui_kit::{point, px, size, App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use std::borrow::Cow;

gpui_kit::actions!(app, [Quit, Hide, HideOthers, ShowAll]);

/// The menu bar's Tern menu, like every Mac app: About, Check for Updates…, Settings…, Hide, Quit.
fn app_menu(cx: &mut App) {
    use gpui_kit::{KeyBinding, Menu, MenuItem, SystemMenuType};
    // Quit: with database changes not committed, asked first
    cx.on_action(|_: &Quit, cx| { if cx.try_global::<ui::shell::WsHandle>().and_then(|h| h.0.upgrade()).is_none() || cx.windows().is_empty() { cx.quit(); return } ui::shell::with_ws(cx, |w, _, cx| w.quit_or_ask(cx)) });
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &ui::update::CheckUpdates, cx| ui::shell::with_ws(cx, |w, _, cx| { w.overlay = None; w.check_updates(true, cx); }));
    cx.on_action(|_: &ui::update::AboutTern, cx| ui::shell::with_ws(cx, |w, _, cx| w.flash(&format!("Tern {} · a light IDE with Claude Code built in", core::update::current()), cx)));
    cx.on_action(|_: &ui::update::NewWindow, cx| ui::shell::with_ws(cx, |w, _, cx| match core::instance::open_new_window() { Ok(n) => w.flash(&format!("Tern {n} is opening: open a project there"), cx), Err(e) => w.flash(&format!("Could not open a new window: {e}"), cx) }));
    cx.on_action(|_: &ui::update::ToggleAwake, cx| ui::shell::with_ws(cx, |w, _, cx| w.toggle_awake(cx)));
    cx.on_action(|_: &ui::update::InstallCli, cx| ui::shell::with_ws(cx, |w, _, cx| {
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async { core::cli::install() }).await;
            let _ = w.update(cx, |w, cx| w.flash(&match r { Ok(p) => format!("Installed: type  tern .  in any folder ({p})"), Err(e) => e }, cx));
        }).detach();
        let _ = w;
    }));
    // Settings… (also when nothing has the focus; with focus, the window's own handler takes it first)
    cx.on_action(|a: &ui::actions::RunAction, cx| { let id = a.id.clone(); ui::shell::with_ws(cx, move |w, window, cx| w.run_keymap_action(&id, window, cx)); });
    // the browser commands and Undo / Redo while a web page has the keyboard (nothing of Tern has the focus then)
    { use ui::webpanel::{WebCmd, NewTab, OpenLocation, ReloadPage, Back, Forward, AddBookmark};
      cx.on_action(|_: &NewTab, cx| ui::shell::with_ws(cx, |w, window, cx| w.web_menu(&WebCmd::NewTab, window, cx)));
      cx.on_action(|_: &OpenLocation, cx| ui::shell::with_ws(cx, |w, window, cx| w.web_menu(&WebCmd::OpenLocation, window, cx)));
      cx.on_action(|_: &ReloadPage, cx| ui::shell::with_ws(cx, |w, window, cx| w.web_menu(&WebCmd::Reload, window, cx)));
      cx.on_action(|_: &Back, cx| ui::shell::with_ws(cx, |w, window, cx| w.web_menu(&WebCmd::Back, window, cx)));
      cx.on_action(|_: &Forward, cx| ui::shell::with_ws(cx, |w, window, cx| w.web_menu(&WebCmd::Forward, window, cx)));
      cx.on_action(|_: &AddBookmark, cx| ui::shell::with_ws(cx, |w, window, cx| w.web_menu(&WebCmd::Bookmark, window, cx)));
      cx.on_action(|_: &gpui_component::input::Undo, cx| ui::shell::with_ws(cx, |w, _, _| w.web_page_edit(false)));
      cx.on_action(|_: &gpui_component::input::Redo, cx| ui::shell::with_ws(cx, |w, _, _| w.web_page_edit(true))); };
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None), KeyBinding::new("cmd-h", Hide, None), KeyBinding::new("alt-cmd-h", HideOthers, None)]);
    cx.set_menus(vec![Menu { name: "Tern".into(), disabled: false, items: vec![
        MenuItem::action("About Tern", ui::update::AboutTern),
        MenuItem::action("Check for Updates…", ui::update::CheckUpdates),
        MenuItem::separator(),
        MenuItem::action("Settings…", ui::actions::RunAction { id: "ShowSettings".into() }),
        MenuItem::action("Install 'tern' Command…", ui::update::InstallCli),
        MenuItem::action("New Window", ui::update::NewWindow),
        MenuItem::action("Keep Mac Awake (on / off)", ui::update::ToggleAwake),
        MenuItem::separator(),
        MenuItem::os_submenu("Services", SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action("Hide Tern", Hide),
        MenuItem::action("Hide Others", HideOthers),
        MenuItem::action("Show All", ShowAll),
        MenuItem::separator(),
        MenuItem::action("Quit Tern", Quit),
    ] },
    // as in Safari: tabs, the page, its history and bookmarks (the web view)
    Menu { name: "File".into(), disabled: false, items: vec![
        MenuItem::action("New Tab", ui::webpanel::NewTab),
        MenuItem::action("Open Location…", ui::webpanel::OpenLocation),
        MenuItem::separator(),
        MenuItem::action("Close Tab", ui::actions::RunAction { id: "CloseContent".into() }),
        MenuItem::separator(),
        MenuItem::action("Reload All from Disk", ui::actions::RunAction { id: "Synchronize".into() }),
    ] },
    // the standard Edit menu: its keys work in every text box and in web pages (Select All, Copy, Paste… go to whatever has
    // the keyboard, as in any Mac app)
    Menu { name: "Edit".into(), disabled: false, items: vec![
        MenuItem::os_action("Undo", gpui_component::input::Undo, gpui_kit::OsAction::Undo),
        MenuItem::os_action("Redo", gpui_component::input::Redo, gpui_kit::OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action("Cut", gpui_component::input::Cut, gpui_kit::OsAction::Cut),
        MenuItem::os_action("Copy", gpui_component::input::Copy, gpui_kit::OsAction::Copy),
        MenuItem::os_action("Paste", gpui_component::input::Paste, gpui_kit::OsAction::Paste),
        MenuItem::os_action("Select All", gpui_component::input::SelectAll, gpui_kit::OsAction::SelectAll),
        MenuItem::separator(),
        MenuItem::action("Find…", ui::actions::RunAction { id: "Find".into() }),
    ] },
    Menu { name: "View".into(), disabled: false, items: vec![MenuItem::action("Reload Page", ui::webpanel::ReloadPage)] },
    Menu { name: "History".into(), disabled: false, items: vec![MenuItem::action("Back", ui::webpanel::Back), MenuItem::action("Forward", ui::webpanel::Forward)] },
    Menu { name: "Bookmarks".into(), disabled: false, items: vec![MenuItem::action("Add Bookmark…", ui::webpanel::AddBookmark)] }]);
}

fn main() {
    // calls from Claude Code itself (hooks, status line): answer and exit, no window
    if std::env::args().any(|a| a == clieng::HOOK_FLAG) { clieng::hook_main(); return }
    if std::env::args().any(|a| a == clieng::STATUS_FLAG) { clieng::status_main(); return }
    // a developer tool: check the installed Claude Code against native/claude-commands.toml (scripts/check-claude-cli.sh)
    // ssh asking for a database tunnel's password: Tern answers from the Keychain (never on a command line)
    if std::env::var_os(core::db::tunnel::ASKPASS_ENV).is_some() { std::process::exit(core::db::tunnel::askpass_main()) }
    // Claude's database tools, started by Claude Code for a session (MCP on stdin/stdout, answered by the running Tern)
    if std::env::args().any(|a| a == core::db::mcp::FLAG) { std::process::exit(core::db::mcp::serve_stdio()) }
    if std::env::args().any(|a| a == core::cli_check::FLAG) { std::process::exit(core::cli_check::main(std::env::args().any(|a| a == "--update"))) }
    let args: Vec<String> = std::env::args().collect();
    core::instance::init(&args);
    let open = args.iter().skip(1).find(|a| !a.starts_with('-') && !a.chars().all(|c| c.is_ascii_digit())).cloned();
    // folders and files sent by macOS (`tern .`, Finder "Open With", drag onto the Dock icon)
    let (open_tx, open_rx) = futures::channel::mpsc::unbounded::<String>();
    *ui::shell::OPEN_RX.lock().unwrap() = Some(open_rx);
    let app = gpui_kit::application().with_assets(assets::Assets);
    app.on_open_urls(move |urls| { for u in urls { let _ = open_tx.unbounded_send(u); } });
    // a click on the Dock icon: show the window again (after the red close button hid it)
    app.on_reopen(|cx| { cx.activate(true); if let Some(w) = cx.windows().first() { let _ = w.update(cx, |_, window, _| window.activate_window()); } });
    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        gpui_component::init(cx);
        ui::chat::bind_keys(cx); ui::overlays::bind_keys(cx); ui::choice::bind_keys(cx); ui::webpanel::bind_keys(cx); ui::actions::bind(cx, &core::keymap::load().0);
        let _ = cx.text_system().add_fonts(assets::FONTS.iter().map(|b| Cow::Borrowed(*b)).collect());
        app_menu(cx);
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some(if core::instance::is_main() { "Tern".into() } else { format!("Tern {}", core::instance::n()).into() }), appears_transparent: true, traffic_light_position: Some(point(px(18.), px(10.))) }),
            window_min_size: Some(size(px(800.), px(500.))),
            ..Default::default()
        };
        let task = gpui_kit::open_window(opts, cx, move |window, cx| {
            // the red close button hides Tern instead of ending its window: the Dock icon brings it back as it was,
            // with Claude still working (⌘Q quits)
            // the red X quits Tern after asking (also in full screen); the window stays until you answer
            window.on_window_should_close(cx, |_, cx| { ui::shell::with_ws(cx, |w, _, cx| w.ask_quit(cx)); false });
            let ws = cx.new(|cx| ui::shell::Workspace::new(open, window, cx));
            cx.new(|cx| gpui_component::Root::new(ws, window, cx))
        });
        task.detach();
        cx.activate(true);
    });
}
