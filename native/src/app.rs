//! The window: GPUI's app, its menus and the workspace (built with the feature "ui", the default).
use crate::{assets, core, ui};
use gpui_kit::{point, px, size, App, AppContext, TitlebarOptions, WindowOptions};
use std::borrow::Cow;

gpui_kit::actions!(app, [Quit, Hide, HideOthers, ShowAll]);

/// The menu bar's Tern menu, like every Mac app: About, Check for Updates…, Settings…, Hide, Quit.
pub fn app_menu(cx: &mut App) {
    use gpui_kit::KeyBinding;
    // Quit: with database changes not committed, asked first
    cx.on_action(|_: &Quit, cx| { if cx.try_global::<ui::shell::WsHandle>().and_then(|h| h.0.upgrade()).is_none() || cx.windows().is_empty() { cx.quit(); return } ui::shell::with_ws(cx, |w, _, cx| w.quit_or_ask(cx)) });
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &ui::update::CheckUpdates, cx| ui::shell::with_ws(cx, |w, _, cx| { w.overlay = None; w.check_updates(true, cx); }));
    cx.on_action(|_: &ui::update::AboutTern, cx| ui::shell::with_ws(cx, |w, _, cx| w.flash(&format!("Tern {} · a light IDE with Claude Code built in", core::update::current()), cx)));
    // (0.13.0) New Window: an empty project window in this Tern; New Tern Instance: Tern opened a second time (its own
    // projects and sessions, as File → New Window did before)
    cx.on_action(|_: &ui::update::NewWindow, cx| ui::shell::with_ws(cx, |w, _, cx| { w.new_project_window(cx); }));
    cx.on_action(|_: &ui::update::NewInstance, cx| ui::shell::with_ws(cx, |w, _, cx| match core::instance::open_new_window() { Ok(n) => w.flash(&format!("Tern {n} is opening: open a project there"), cx), Err(e) => w.flash(&format!("Could not open a new Tern instance: {e}"), cx) }));
    // (0.11.1) the Window and Help menus
    // (0.12.0) the window in use; from the main window, the windows of their own go with it
    cx.on_action(|_: &ui::update::MinimizeWindow, cx| ui::shell::with_ws(cx, |w, window, _| w.wins_minimize(window)));
    // ⌘M is macOS's own (as ⌘H): the Window menu's Minimize, never one of Tern's shortcuts
    cx.bind_keys([gpui_kit::KeyBinding::new("cmd-m", ui::update::MinimizeWindow, None)]);
    cx.on_action(|_: &ui::update::ZoomWindow, cx| ui::shell::with_ws(cx, |_, window, _| window.zoom_window()));
    cx.on_action(|_: &ui::update::HelpAsk, cx| ui::shell::with_ws(cx, |w, window, cx| w.help_ask(window, cx)));
    cx.on_action(|_: &ui::update::HelpNews, cx| { crate::ui::opener::open_out("https://github.com/tern-ide/Tern/releases", cx); });
    // (0.13.0) File → Open Recent
    cx.on_action(|a: &ui::recentui::OpenRecent, cx| { let root = a.root.clone(); ui::shell::with_ws(cx, move |w, _, cx| w.open_project_asking(&root, cx)); });
    cx.on_action(|_: &ui::recentui::ClearRecent, cx| ui::shell::with_ws(cx, |w, _, cx| w.recent_clear(cx)));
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
    cx.set_menus(menus());
}

/// The menu bar: Tern, File, Edit (with Find), Go and Code (every command findable by mouse, with the keys
/// of the preset in use: set again when the keys change), View, History, Bookmarks.
pub fn menus() -> Vec<gpui_kit::Menu> {
    use gpui_kit::{Menu, MenuItem, SystemMenuType};
    // (what the file's language engine cannot do is not available: ui/gotoui.rs)
    let off = ui::gotoui::OFF.lock().map(|o| o.clone()).unwrap_or_default();
    let run = |name: &str, id: &str| MenuItem::action(name.to_string(), ui::actions::RunAction { id: id.into() }).disabled(off.contains(&id));
    vec![Menu { name: "Tern".into(), disabled: false, items: vec![
        MenuItem::action("About Tern", ui::update::AboutTern),
        MenuItem::action("Check for Updates…", ui::update::CheckUpdates),
        MenuItem::separator(),
        MenuItem::action("Settings…", ui::actions::RunAction { id: "ShowSettings".into() }),
        run("Keyboard Shortcuts…", "Tern.Keymap"),
        MenuItem::action("Install 'tern' Command…", ui::update::InstallCli),
        MenuItem::action("Keep Awake (on / off)", ui::update::ToggleAwake),
        MenuItem::separator(),
        MenuItem::os_submenu("Services", SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action("Hide Tern", Hide),
        MenuItem::action("Hide Others", HideOthers),
        MenuItem::action("Show All", ShowAll),
        MenuItem::separator(),
        MenuItem::action("Quit Tern", Quit),
    ] },
    // (0.11.1) the File menu: files and windows; the web page's own items are in Web
    Menu { name: "File".into(), disabled: false, items: vec![
        run("New File…", "Tern.NewFile"),
        MenuItem::action("New Window", ui::update::NewWindow),
        run("Open File…", "Tern.OpenFile"),
        run("Open Folder…", "Tern.OpenFolder"),
        // (0.13.0) the macOS standard: the last 10 projects (here and on machines), then Clear Menu
        MenuItem::submenu(Menu { name: "Open Recent".into(), disabled: false, items: {
            let mut v: Vec<MenuItem> = ui::recentui::MENU.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(label, root)| MenuItem::action(label.clone(), ui::recentui::OpenRecent { root: root.clone() })).collect();
            if !v.is_empty() { v.push(MenuItem::separator()); }
            v.push(MenuItem::action("Clear Menu", ui::recentui::ClearRecent));
            v } }),
        MenuItem::action("New Tern Instance", ui::update::NewInstance),
        MenuItem::separator(),
        run("Save", "SaveAll"),
        MenuItem::action("Close Tab", ui::actions::RunAction { id: "CloseContent".into() }),
        run("Reopen Closed Tab", "ReopenClosedTab"),
        MenuItem::separator(),
        MenuItem::action("Reload All from Disk", ui::actions::RunAction { id: "Synchronize".into() }),
    ] },
    // the standard Edit menu: its keys work in every text box and in web pages (Select All, Copy, Paste… go to whatever has
    // the keyboard, as in any Mac app); Find as in every Mac app, with Find / Replace in Files
    Menu { name: "Edit".into(), disabled: false, items: vec![
        MenuItem::os_action("Undo", gpui_component::input::Undo, gpui_kit::OsAction::Undo),
        MenuItem::os_action("Redo", gpui_component::input::Redo, gpui_kit::OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action("Cut", gpui_component::input::Cut, gpui_kit::OsAction::Cut),
        MenuItem::os_action("Copy", gpui_component::input::Copy, gpui_kit::OsAction::Copy),
        MenuItem::os_action("Paste", gpui_component::input::Paste, gpui_kit::OsAction::Paste),
        MenuItem::os_action("Select All", gpui_component::input::SelectAll, gpui_kit::OsAction::SelectAll),
        MenuItem::separator(),
        MenuItem::submenu(Menu { name: "Find".into(), disabled: false, items: vec![
            MenuItem::action("Find…", ui::actions::RunAction { id: "Find".into() }),
            run("Replace…", "Replace"),
            MenuItem::separator(),
            run("Find in Files…", "FindInPath"),
            run("Replace in Files…", "ReplaceInPath"),
            MenuItem::separator(),
            run("Select Next Occurrence", "SelectNextOccurrence"),
            run("Select All Occurrences", "SelectAllOccurrences"),
        ] }),
    ] },
    // Go: every way to move around the project
    Menu { name: "Go".into(), disabled: false, items: vec![
        run("Find Action…", "GotoAction"),
        run("Search Everywhere…", "SearchEverywhere"),
        MenuItem::separator(),
        run("Go to File…", "GotoFile"),
        run("Go to Class…", "GotoClass"),
        run("Go to Symbol…", "GotoSymbol"),
        run("File Structure…", "FileStructurePopup"),
        run("Go to Line…", "GotoLine"),
        run("Recent Files…", "RecentFiles"),
        run("Recent Locations…", "RecentLocations"),
        run("Switcher (recently used tabs)…", "Switcher"),
        MenuItem::separator(),
        run("Back", "Back"),
        run("Forward", "Forward"),
        MenuItem::separator(),
        run("Go to Definition", "GotoDeclaration"),
        run("Peek Definition", "QuickImplementations"),
        run("Go to Implementation", "GotoImplementation"),
        run("Go to Type Declaration", "GotoTypeDeclaration"),
        run("Find Usages", "FindUsages"),
        run("Call Hierarchy", "CallHierarchy"),
        run("Type Hierarchy", "TypeHierarchy"),
        run("Go to Super", "GotoSuperMethod"),
        run("Go to Test", "GotoTest"),
        MenuItem::separator(),
        run("Toggle Bookmark", "ToggleBookmark"),
        run("Show Bookmarks…", "ShowBookmarks"),
        MenuItem::separator(),
        run("Next Method", "MethodDown"),
        run("Previous Method", "MethodUp"),
        run("Next Problem", "GotoNextError"),
        run("Previous Problem", "GotoPreviousError"),
        MenuItem::separator(),
        run("Previous Tab", "PreviousTab"),
        run("Next Tab", "NextTab"),
        run("Switch Project…", "Tern.SwitchProject"),
        run("Previous Project", "Tern.PreviousProject"),
        run("Next Project", "Tern.NextProject"),
    ] },
    // Code: what changes the code
    Menu { name: "Code".into(), disabled: false, items: vec![
        run("Quick Fix…", "ShowIntentionActions"),
        run("Generate…", "Generate"),
        run("Implement Methods…", "ImplementMethods"),
        run("Override Methods…", "OverrideMethods"),
        MenuItem::submenu(Menu { name: "Refactor".into(), disabled: false, items: vec![
            run("Rename…", "RenameElement"),
            run("Move…", "Move"),
            run("Safe Delete", "SafeDelete"),
            MenuItem::separator(),
            run("Extract Method…", "ExtractMethod"),
            run("Extract Variable…", "IntroduceVariable"),
            run("Inline…", "Inline"),
        ] }),
        run("Copy Reference", "CopyReference"),
        MenuItem::separator(),
        run("Reformat Code", "ReformatCode"),
        run("Organize Imports", "OptimizeImports"),
        MenuItem::separator(),
        run("Comment Line", "CommentByLineComment"),
        run("Comment with Block Comment", "CommentByBlockComment"),
        run("Duplicate Line", "EditorDuplicate"),
        run("Delete Line", "EditorDeleteLine"),
        run("Move Line Up", "MoveLineUp"),
        run("Move Line Down", "MoveLineDown"),
        run("Join Lines", "EditorJoinLines"),
        run("Complete Statement", "EditorCompleteStatement"),
        run("Start New Line", "EditorStartNewLine"),
        run("Start New Line Above", "EditorStartNewLineBefore"),
        MenuItem::separator(),
        run("Add Cursor Above", "AddCursorAbove"),
        run("Add Cursor Below", "AddCursorBelow"),
        run("Extend Selection", "EditorSelectWord"),
        run("Shrink Selection", "EditorUnSelectWord"),
        run("Select All Occurrences", "SelectAllOccurrences"),
        run("Add Cursors to Line Ends", "EditorAddCaretPerSelectedLine"),
        MenuItem::separator(),
        MenuItem::submenu(Menu { name: "Change Case and Lines".into(), disabled: false, items: vec![
            run("Toggle Case", "EditorToggleCase"),
            run("Transform to Uppercase", "Tern.Uppercase"),
            run("Transform to Lowercase", "Tern.Lowercase"),
            run("Transform to Title Case", "Tern.TitleCase"),
            MenuItem::separator(),
            run("Sort Lines", "Tern.SortLines"),
            run("Transpose", "Tern.Transpose"),
        ] }),
        MenuItem::separator(),
        run("Basic Completion", "CodeCompletion"),
        run("Insert Live Template…", "InsertLiveTemplate"),
        run("Surround With…", "SurroundWith"),
        run("Parameter Info", "ParameterInfo"),
        run("Quick Documentation", "QuickJavaDoc"),
        MenuItem::separator(),
        run("Fold", "CollapseRegion"),
        run("Unfold", "ExpandRegion"),
    ] },
    // (0.9.1) Git: the changes of the file, who wrote each line, its own history
    Menu { name: "Git".into(), disabled: false, items: vec![
        run("Review Changes", "Tern.ReviewChanges"),
        MenuItem::separator(),
        run("Next Change", "VcsShowNextChangeMarker"),
        run("Previous Change", "VcsShowPrevChangeMarker"),
        run("Annotate with Git Blame", "Annotate"),
        MenuItem::separator(),
        run("Show Local History", "LocalHistory.ShowHistory"),
    ] },
    // (0.8.5) Project: running it, its packages and its runtimes
    Menu { name: "Project".into(), disabled: false, items: vec![
        run("Project Settings…", "Tern.ProjectSettings"),
        MenuItem::separator(),
        run("Run Tasks…", "Tern.Run"),
        MenuItem::separator(),
        run("Install Dependencies", "Tern.InstallDependencies"),
        run("Add Package…", "Tern.AddPackage"),
        run("Remove Package…", "Tern.RemovePackage"),
        run("Check for Outdated Packages", "Tern.OutdatedPackages"),
        MenuItem::separator(),
        run("Runtimes…", "Tern.Runtimes"),
    ] },
    // (0.9.1) Run: debugging (ui/debugui.rs)
    Menu { name: "Run".into(), disabled: false, items: vec![
        run("Start Debugging / Continue", "Debug"),
        run("Stop Debugging", "Stop"),
        run("Restart Debugging", "Rerun"),
        run("Pause", "Pause"),
        run("Continue", "Resume"),
        MenuItem::separator(),
        run("Step Over", "StepOver"),
        run("Step Into", "StepInto"),
        run("Step Out", "StepOut"),
        MenuItem::separator(),
        run("Toggle Breakpoint", "ToggleLineBreakpoint"),
        run("Evaluate Expression", "EvaluateExpression"),
        MenuItem::separator(),
        run("Debug Panel", "ActivateDebugToolWindow"),
        run("Add Configuration…", "Tern.DebugAddConfig"),
    ] },
    // View: the editor's layout, the panels, the page
    Menu { name: "View".into(), disabled: false, items: vec![
        run("Zoom In", "Tern.ZoomIn"), run("Zoom Out", "Tern.ZoomOut"), run("Actual Size", "Tern.ZoomReset"),
        MenuItem::separator(),
        run("Split Right", "SplitVertically"),
        run("Split Down", "SplitHorizontally"),
        run("Move Tab to Other Group", "MoveEditorToOppositeTabGroup"),
        run("Close Group", "Unsplit"),
        MenuItem::separator(),
        run("Hide All Panels (zen)", "HideAllWindows"),
        run("Toggle Project Panel", "ActivateProjectToolWindow"),
        run("Structure Panel", "ActivateStructureToolWindow"),
    ] },
    // (0.11.1) the web panel's page: one menu
    Menu { name: "Web".into(), disabled: false, items: vec![
        MenuItem::action("New Tab", ui::webpanel::NewTab),
        MenuItem::action("Open Location…", ui::webpanel::OpenLocation),
        MenuItem::action("Reload Page", ui::webpanel::ReloadPage),
        MenuItem::separator(),
        MenuItem::action("Back", ui::webpanel::Back),
        MenuItem::action("Forward", ui::webpanel::Forward),
        MenuItem::separator(),
        MenuItem::action("Add Bookmark…", ui::webpanel::AddBookmark),
    ] },
    // (0.11.1) macOS's own: the windows (macOS lists them here) and Help (macOS adds its search of the menus)
    Menu { name: "Window".into(), disabled: false, items: vec![
        MenuItem::action("Minimize", ui::update::MinimizeWindow),
        MenuItem::action("Zoom", ui::update::ZoomWindow),
        MenuItem::separator(),
        // (0.12.0) tabs and panels in windows of their own (macOS' names; ui/wins.rs)
        run("Move Tab to New Window", "Tern.MoveTabToNewWindow"),
        run("Move to Main Window", "Tern.MoveToMainWindow"),
        run("Merge All Windows", "Tern.MergeAllWindows"),
        MenuItem::separator(),
        run("Reset Layout", "Tern.ResetLayout"),
        MenuItem::separator(),
    ] },
    Menu { name: "Help".into(), disabled: false, items: vec![
        MenuItem::action("Ask Claude about Tern…", ui::update::HelpAsk),
        run("Keyboard Shortcuts…", "Tern.Keymap"),
        MenuItem::action("What's New in Tern", ui::update::HelpNews),
    ] }]
}

/// The toolkit, once: `gpui_kit::init` starts gpui-component too. (0.18.2: it was started again after it, so every key of
/// its lists was registered twice and one arrow moved two rows.) The app, the UI tests and the tour all start it here.
pub(crate) fn toolkit(cx: &mut App) { gpui_kit::init(cx); }

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let waits = core::instance::init(&args);
    let open = args.iter().skip(1).find(|a| !a.starts_with('-') && !a.chars().all(|c| c.is_ascii_digit())).cloned();
    // folders and files sent by macOS (`tern .`, Finder "Open With", drag onto the Dock icon)
    let (open_tx, open_rx) = futures::channel::mpsc::unbounded::<String>();
    *ui::shell::OPEN_RX.lock().unwrap() = Some(open_rx);
    let app = gpui_kit::application().with_assets(assets::Assets);
    app.on_open_urls(move |urls| { for u in urls { let _ = open_tx.unbounded_send(u); } });
    // a click on the Dock icon: show the window again (after the red close button hid it)
    // (0.12.0) the main window (with the windows of their own), not whichever window GPUI lists first
    app.on_reopen(|cx| { cx.activate(true);
        let ws = cx.try_global::<ui::shell::WsHandle>().and_then(|h| h.0.upgrade());
        let main = ws.as_ref().and_then(|ws| ws.read(cx).wins.main.gpui).or_else(|| cx.windows().first().copied());
        if let Some(ws) = ws { ws.read(cx).wins_reopen(); }
        if let Some(w) = main { let _ = w.update(cx, |_, window, _| window.activate_window()); } });
    app.run(move |cx: &mut App| {
        toolkit(cx);
        let Some(number) = waits else { return start(open, cx) };
        // (0.18.1) the Tern before this one is still saving: said in a small window until it is gone
        let shown = waiting_window(cx);
        let gone = cx.background_executor().spawn(async move { core::instance::settle(number) });
        cx.spawn(async move |cx| {
            gone.await; let shown = shown.await;
            cx.update(|cx| { start(open, cx); if let Ok(w) = shown { let _ = w.update(cx, |_, window, _| window.remove_window()); } });
        }).detach();
    });
}
/// "Waiting for Tern to close…": its close button gives up (this Tern ends; nothing was opened).
fn waiting_window(cx: &mut App) -> gpui_kit::Task<anyhow::Result<gpui_kit::AnyWindowHandle>> {
    let opts = WindowOptions {
        window_bounds: Some(gpui_kit::WindowBounds::centered(None, size(px(340.), px(120.)), cx)), is_resizable: false, is_minimizable: false,
        titlebar: Some(TitlebarOptions { title: Some("Tern".into()), ..Default::default() }), ..Default::default()
    };
    let w = gpui_kit::open_window(opts, cx, |window, cx| { window.on_window_should_close(cx, |_, cx| { cx.quit(); true }); cx.new(|_| Waiting) });
    waiting_menu(cx, |cx| cx.quit());
    cx.activate(true);
    cx.spawn(async move |_| Ok(w.await?.0.into()))
}
/// ⌘Q and the menu's Quit Tern in that window (the app's own menu comes with its own window, and then answers first).
pub(crate) fn waiting_menu(cx: &mut App, quit: impl Fn(&mut App) + 'static) {
    cx.on_action(move |_: &Quit, cx| quit(cx));
    cx.bind_keys([gpui_kit::KeyBinding::new("cmd-q", Quit, None)]);
    cx.set_menus(vec![gpui_kit::Menu::new("Tern").items([gpui_kit::MenuItem::action("Quit Tern", Quit)])]);
}
pub(crate) struct Waiting;
impl gpui_kit::Render for Waiting {
    fn render(&mut self, window: &mut gpui_kit::Window, _: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
        use gpui_kit::prelude::*;
        let dark = matches!(window.appearance(), gpui_kit::WindowAppearance::Dark | gpui_kit::WindowAppearance::VibrantDark);
        let t = if dark { crate::theme::Theme::dark() } else { crate::theme::Theme::light() };
        gpui_kit::div().size_full().bg(t.modal).text_color(t.tx).text_size(px(14.)).flex().items_center().justify_center().gap(px(10.)).child(ui::kit::spin(16., t.mu)).child("Waiting for Tern to close…")
    }
}
/// The app itself, once this Tern has its number.
fn start(open: Option<String>, cx: &mut App) {
    ui::chat::bind_keys(cx); ui::overlays::bind_keys(cx); ui::choice::bind_keys(cx); ui::webpanel::bind_keys(cx); ui::actions::bind(cx, &core::keymap::load().0);
    let _ = cx.text_system().add_fonts(assets::FONTS.iter().map(|b| Cow::Borrowed(*b)).collect());
    app_menu(cx);
    // (0.12.0) where it was last time, on its display (else 1440×900 in the middle)
    let (bounds, display) = ui::wins::main_bounds(cx);
    let opts = WindowOptions {
        window_bounds: Some(bounds), display_id: display,
        titlebar: Some(TitlebarOptions { title: Some(if core::instance::is_main() { "Tern".into() } else { format!("Tern {}", core::instance::n()).into() }), appears_transparent: true, traffic_light_position: Some(point(px(18.), px(10.))) }),
        window_min_size: Some(size(px(800.), px(500.))),
        // (0.14.1) Tern moves its windows from its own bars (`Workspace::drag_area`): macOS no longer drags the strip
        // where the project tabs are too
        app_owns_titlebar_drag: true,
        // (measuring only: src/ui/measure.rs types without taking the keyboard, so the window is not the active one)
        #[cfg(feature = "measure")] inactive_frame_interval: None,
        ..Default::default()
    };
    let task = gpui_kit::open_window(opts, cx, move |window, cx| {
        // the red close button hides Tern instead of ending its window: the Dock icon brings it back as it was,
        // with Claude still working (⌘Q quits)
        // the red X quits Tern after asking (also in full screen); the window stays until you answer
        window.on_window_should_close(cx, |_, cx| { ui::shell::with_ws(cx, |w, _, cx| w.ask_quit(cx)); false });
        let ws = cx.new(|cx| ui::shell::Workspace::new(open, window, cx));
        let root = ui::wins::PanelWin::main(ws, cx);
        cx.new(|cx| gpui_component::Root::new(root, window, cx))
    });
    task.detach();
    if cfg!(not(feature = "measure")) { cx.activate(true); }
}
