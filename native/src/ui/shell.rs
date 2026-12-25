//! The window: title bar with project tabs, the left menu, tree / editor / Claude / terminal panels, the status bar.
//! Mirrors App.tsx + TitleBar.tsx + styles.css (.titlebar, .ptab, .searchpill, .body, .rail, .island, .status).
#[allow(unused_imports)] use crate::ui::parts::{ALL, BARS, CENTER, OVER, STATUS, TREE};
use crate::core::store::{self, Project, Saved};
use crate::theme::{Theme, SANS};
use crate::ui::kit::*;
use crate::ui::{editor::{self, Editors}, parts::Part, tree::TreeState};
use gpui_kit::prelude::*;
use gpui_kit::{div, rgb, AnyElement, App, Context, FontWeight, Hsla, MouseButton, SharedString, Window};
use crate::ui::kit::px;

pub static OPEN_RX: std::sync::Mutex<Option<futures::channel::mpsc::UnboundedReceiver<String>>> = std::sync::Mutex::new(None);

/// What is said of a file that could not be saved.
pub fn not_saved(path: &str, why: &str) -> String { format!("{} is not saved: {why}", name_of(path)) }
fn name_of(path: &str) -> &str { path.rsplit('/').next().unwrap_or(path) }
pub fn hex(s: &str) -> Hsla { rgb(u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x7aa2ff)).into() }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Center { Editor, Review, Database, Docker, Web, Agents }

/// The workspace, for the menu bar's actions (they must work whatever has the keyboard focus).
pub struct WsHandle(pub gpui_kit::WeakEntity<Workspace>);
impl gpui_kit::Global for WsHandle {}
/// Run `f` on the workspace from an app-level action (menu bar).
/// What a message's Undo puts back.
#[derive(Clone, Debug, PartialEq)]
/// (Replace: a Replace in Files where the project is: its folder and the token to put the files back)
pub enum Undo { Trash, /** (0.18.2) a helper's changes in several files (`edit_project`): what is undone where the project is, and the open editors' texts (path, before, after) */ Edit { root: String, token: Option<u64>, open: Vec<(String, String, String)> }, /** (Review's revert: the file, its text before, and what the revert left, which is all that is put back over) */ Restore(String, String, String), Draft(String, String), Replace(String, u64),
    /// (0.9.1) a download is there (this file or folder): the message offers Show in Finder and Open instead of Undo
    Downloaded(String),
    /// (0.18.2) a rename waits until the project is read: Cancel
    Renaming }
pub fn ws_of(cx: &App) -> Option<gpui_kit::Entity<Workspace>> { cx.try_global::<WsHandle>().and_then(|h| h.0.upgrade()) }
pub fn with_ws(cx: &mut App, f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static) {
    // deferred: a menu action can arrive while the window is being updated (it cannot be updated again from inside)
    cx.defer(move |cx| {
        let Some(ws) = cx.try_global::<WsHandle>().and_then(|h| h.0.upgrade()) else { return };
        // (0.12.0) the Tern window in front (a window of its own acts on what it shows), else the main window
        let wins = ws.read(cx).wins.list.iter().filter_map(|x| x.h.gpui).collect::<Vec<_>>();
        let main = ws.read(cx).wins.main.gpui.or_else(|| cx.windows().first().copied());
        let win = cx.active_window().filter(|a| wins.contains(a) || Some(*a) == main).or(main);
        let Some(win) = win else { return };
        let _ = win.update(cx, |_, window, cx| ws.update(cx, |w, cx| { w.act_in(window, cx); f(w, window, cx); cx.notify(); }));
    });
}

pub struct Workspace {
    pub saved: Saved,
    pub show_claude: bool,
    pub show_term: bool,
    pub center: Center,
    pub toast: Option<SharedString>,
    /// (0.8.0) why this Mac's engine could not start (said in Agents)
    pub engine_err: Option<String>,
    /// (0.8.1) variables, sign-ins and approvals waiting for the person
    pub vars: crate::ui::varsui::VarsUi,
    /// the message has an Undo button: what it puts back (a trashed file, a reverted file, the message box's text)
    pub toast_undo: Option<Undo>,
    /// which message is shown (its own timer hides it, never a later one with the same words)
    pub toast_gen: u64,
    /// states taken to be saved so far
    pub snaps: u64,
    /// what had the keyboard when Find Action opened (its Edit commands go there)
    pub focus_before: Option<gpui_kit::FocusHandle>,
    /// what had the keyboard when a box over the window opened: it has it again when the box goes
    pub kb_before: Option<gpui_kit::WeakFocusHandle>,
    /// the terminal's row of keys (Esc, Tab, ^C, arrows, Paste…) is shown
    pub term_keys: bool,
    pub tree: TreeState,
    pub editors: Editors,
    pub engines: std::sync::Arc<crate::core::engine::Engines>,
    pub tx: crate::core::engine::Tx,
    pub chat: crate::ui::chat::logic::Live,
    /// (0.17.0) each machine's Claude Code: its version, the latest one, its update
    pub claude_up: crate::ui::claudeup::ClaudeUp,
    pub panes_ui: std::collections::HashMap<String, crate::ui::chat::PaneUi>,
    pub window_active: bool,
    pub slash_cache: std::collections::HashMap<String, Vec<crate::core::files::Slash>>,
    pub review: Option<crate::ui::review::ReviewReq>,
    pub review_ui: Option<crate::ui::review::ReviewUi>,
    pub review_nonce: u64,
    pub confirm_bypass: bool,
    pub confirm_bypass_for: Option<String>,
    pub focus_later: Option<gpui_kit::Entity<gpui_component::input::TextareaState>>,
    pub terms: Vec<crate::ui::terminal::TermTab>,
    pub active_term: Option<String>,
    /// The terminal last picked in each project.
    pub term_last: std::collections::HashMap<String, String>,
    /// The terminal fills the middle of the window instead of sitting at the bottom.
    pub term_max: bool,
    /// The terminal fills the middle by itself this frame (nothing else to show there): no "back to the bottom" button.
    pub term_auto_full: bool,
    pub term_rename: Option<(String, gpui_kit::Entity<gpui_component::input::InputState>)>,
    pub term_rename_sub: Option<gpui_kit::Subscription>,
    /// (0.9.2) a project tab's right-click menu (project id, where) and its rename in place: only the tab's label
    /// changes; everything the project keeps (databases, web pages, settings, sessions) is tied to its folder and id
    pub proj_menu: Option<(String, gpui_kit::Point<gpui_kit::Pixels>)>,
    pub proj_rename: Option<(String, gpui_kit::Entity<gpui_component::input::InputState>)>,
    pub proj_rename_sub: Option<gpui_kit::Subscription>,
    pub term_tx: futures::channel::mpsc::UnboundedSender<crate::ui::terminal::TermEv>,
    pub reload_pending: bool,
    /// remote projects: connections, a Mac asking to come in, Connect to a Mac
    pub remote: crate::ui::remote::RemoteState,
    /// the Database view: connections, tabs, results
    pub db: crate::ui::db::DbState,
    /// the red X was clicked: "Quit Tern?" is asked
    pub quit_ask: bool,
    /// the file tree's selection, copy / paste, names being typed, questions
    pub files: crate::ui::files::FilesState,
    /// Agents: the team, the Inbox, automations (and their runner)
    pub agents: crate::ui::agents::AgentsState,
    pub auto: crate::ui::automations::AutoState,
    /// the Docker view and the web panel
    pub docker: crate::ui::docker::DockerState,
    pub web: crate::ui::webpanel::WebState,
    pub overlay: Option<crate::ui::overlays::Overlay>,
    /// signing in with GitHub: the code to type and GitHub's page
    pub gh_signin: Option<(String, String)>,
    /// Claude asked to make a codespace (its tool call, its arguments): waiting for Allow / Deny
    pub cs_claude_ask: Option<(u64, serde_json::Value, std::time::Instant)>,
    /// (0.7.4) GitHub stops a connected codespace soon: (codespace, its name in Tern, when)
    pub cs_stop_note: Option<(String, String, u64)>,
    /// (0.17.0) the popups drawn last cover what is under them (a web page hides)
    pub layers_cover: bool,
    /// (0.11.0) Stop a codespace from the globe's menu: asked once (codespace, its name)
    pub cs_stop_ask: Option<(String, String)>,
    /// (0.18.1) terminals to close while something runs in them: asked first (ui/termclose.rs)
    pub term_ask: Option<crate::ui::termclose::TermAsk>,
    /// (0.11.0) a Tern Server's Team page
    pub team_dlg: Option<crate::ui::teamui::TeamDlg>,
    /// (0.11.3) the open dropdown
    pub dd: Option<crate::ui::dropdown::Open>,
    /// (0.11.0) "<person> is working here": own copy or the same folder (project id, who)
    pub copy_ask: Option<(String, String)>,
    /// (0.11.0) the commit dialog's files (None: being read) and Amend
    /// (0.18.1) Run's Add Task… form, and what is wrong with a project's own tasks file (project, words)
    pub task_form: Option<crate::ui::taskform::TaskForm>, pub task_trouble: Option<(String, String)>, pub task_gone: Option<crate::ui::taskform::Gone>,
    pub commit_files: Option<Vec<crate::core::files::CommitFile>>, pub commit_amend: bool,
    /// (0.11.1) Settings' search box (and its subscription)
    pub set_search: Option<(gpui_kit::Entity<gpui_component::input::InputState>, gpui_kit::Subscription)>,
    pub retheme: bool,
    /// (0.11.1) the device's appearance is light (the theme "System" follows it)
    pub sys_light: bool,
    /// (0.11.1) queued messages being taken back (their text, kept until Claude Code answers)
    pub taking_back: std::collections::HashMap<String, crate::core::session::Queued>,
    /// a panel edge being dragged: (which, mouse start, size start)
    pub resizing: Option<(&'static str, f32, f32)>,
    pub lsp: std::sync::Arc<crate::core::lsp::Hub>,
    pub lsp_tx: futures::channel::mpsc::UnboundedSender<crate::core::lsp::Event>,
    pub lsp_status: std::collections::HashMap<String, (String, crate::core::lsp::Status)>,
    /// (0.8.4) languages: File Structure, breadcrumbs, Problems, the helpers' menu and Settings' list (ui/langui.rs)
    pub lang: crate::ui::langui::LangUi,
    pub keymap: Vec<crate::core::keymap::Action>,
    pub keymap_source: String,
    /// Settings → Shortcuts: the action whose new keys are being recorded (the next key press is taken)
    pub key_rec: Option<String>,
    /// the keymap preset, "Where do you come from?", chords and the other key handling (ui/keys.rs)
    pub keys: crate::ui::keys::KeysUi,
    pub sel_stack: std::collections::HashMap<String, Vec<std::ops::Range<usize>>>,
    pub rename_at: Option<(String, u32, u32)>,
    pub nav: Vec<(String, usize)>, pub nav_idx: usize,
    pub tree_focus: gpui_kit::FocusHandle,
    pub mem_used_pct: u32, pub mem_polling: bool,
    /// the small Ask Claude button next to a selection: (where, what goes into the box)
    pub ask_pop: Option<(gpui_kit::Point<gpui_kit::Pixels>, String)>,
    /// The text "Ask Claude" was last offered for: a click elsewhere does not offer the same selection again.
    pub ask_seen: Option<String>,
    /// The IDE terminal whose selection drag just ended (set on that release, used once by the popup).
    pub term_just_selected: Option<String>,
    pub upd: crate::ui::update::Upd,
    pub choice: Option<crate::ui::choice::Choice>,
    /// a diagram or picture shown larger, with zoom (title, image, zoom)
    pub popup: Option<(String, std::sync::Arc<gpui_kit::Image>, f32)>, /** the picture of it that was drawn last */ pub popup_shown: Option<std::sync::Arc<gpui_kit::Image>>,
    pub run_info: std::collections::HashMap<String, (crate::core::files::run::ProjectInfo, crate::core::files::run::Toolchain)>,
    /// (0.8.5) package managers, the "Install dependencies" bar, Add package, Runtimes (ui/pkgui.rs)
    pub pkg: crate::ui::pkgui::PkgUi,
    /// (0.9.1) debugging: the Debug panel, breakpoints, the session as the project's machine has it (ui/debugui.rs)
    pub dbg: crate::ui::debugui::DebugUi,
    /// (0.9.1) closed tabs, the tab switcher, Peek Definition, the split editor, zen, bookmarks (ui/editx.rs)
    pub editx: crate::ui::editx::EditX,
    /// (0.18.2) edits that are one act (ui/edits.rs), and the suggestion list (ui/suggestui.rs)
    pub acts: crate::ui::edits::Acts, pub sug: crate::ui::suggestui::SugUi, pub par: crate::ui::paramsui::ParUi, pub sem: crate::ui::semui::SemUi, pub go: crate::ui::gotoui::GoUi, pub says: crate::ui::saysui::SaysUi,
    pub inst: crate::ui::installui::InstUi,
    /// (0.9.1) git in the editor (change bars, blame), Local History, snippets (ui/gitgutter.rs, ui/snippetsui.rs)
    pub gx: crate::ui::gitgutter::GitxUi,
    /// (0.9.1) the ▶ of tests and programs in the gutter, their results, organize imports on save (ui/runui.rs)
    pub runx: crate::ui::runui::RunUi,
    /// (0.12.0) the windows: the main one and windows of their own holding tabs and panels (ui/wins.rs)
    pub parts: crate::ui::parts::PartsUi,
    /// the terminal each window shows (its output redraws it, another tab's does not)
    pub term_drawn: std::collections::HashMap<u64, String>,
    pub wins: crate::ui::wins::Wins,
    /// (0.18.0) opening links and paths (ui/opener.rs)
    pub opener: crate::ui::opener::OpenerState,
    /// (0.18.1) writes the state: only what changed (core/chatstore.rs)
    pub saver: std::sync::Arc<std::sync::Mutex<crate::core::chatstore::Saver>>,
    /// (0.18.0) Markdown previews (ui/mdview.rs)
    pub mdv: crate::ui::mdview::MdView,
}

impl Workspace {
    pub fn new(open: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        use futures::StreamExt;
        let (mut saved, saver) = store::open(); let drafts = saver.drafts();
        crate::ui::kit::set_zoom(saved.settings.ui_zoom);
        if saved.settings.term_font > 0 { crate::ui::termsurface::set_font_size(saved.settings.term_font); }
        crate::core::termtext::set_scrollback(saved.settings.term_scrollback as usize);
        crate::core::gitstat::set_limit(saved.settings.git_status_limit as usize);
        // (0.15.0) the plan windows this computer's sessions last reported (kept across restarts), read once here
        let plan_book = crate::core::store::beside_state("plan-limits.json"); crate::core::usage::load(&plan_book);
        let sys_light = matches!(window.appearance(), gpui_kit::WindowAppearance::Light | gpui_kit::WindowAppearance::VibrantLight);
        crate::ui::ctheme::apply(&if saved.settings.theme == "light" || (saved.settings.theme == "system" && sys_light) { Theme::light() } else { Theme::dark() }, cx);
        // (0.11.1) "System": follows the device's light and dark as it changes
        cx.observe_window_appearance(window, |w: &mut Workspace, window, cx| { let l = matches!(window.appearance(), gpui_kit::WindowAppearance::Light | gpui_kit::WindowAppearance::VibrantLight); if l != w.sys_light { w.sys_light = l; if w.saved.settings.theme == "system" { w.retheme = true; } cx.notify(); } }).detach();
        if let Some(root) = open { add_project(&mut saved, &root); }
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let (term_tx, mut term_rx) = futures::channel::mpsc::unbounded();
        // (0.15.0) a terminal's own thread holds a sender too: it must never be the last one dropped (that would wake the
        // window's task from that thread, after the window is gone); this one is kept for the life of the process
        std::mem::forget(term_tx.clone());
        if let Some(mut orx) = OPEN_RX.lock().unwrap().take() {
            cx.spawn_in(window, async move |w, cx| { while let Some(u) = orx.next().await { let path = u.strip_prefix("file://").map(|p| p.replace("%20", " ")).unwrap_or(u); let path = path.trim_end_matches('/').to_string();
                if w.update_in(cx, |w, window, cx| w.open_path(&path, window, cx)).is_err() { break } } }).detach();
        }
        let (lsp_tx, mut lsp_rx) = futures::channel::mpsc::unbounded();
        let (rich_tx, mut rich_rx) = futures::channel::mpsc::unbounded::<()>();
        crate::ui::chat::rows::RICH_READY.with(|r| *r.borrow_mut() = Some(rich_tx));
        cx.spawn(async move |w, cx| { while rich_rx.next().await.is_some() { while let Ok(Some(_)) = rich_rx.try_next() {} if w.update(cx, |w, cx| { for u in w.panes_ui.values_mut() { u.ui_ver += 1; } cx.notify(); }).is_err() { break } } }).detach();
        cx.spawn(async move |w, cx| { while let Some(ev) = lsp_rx.next().await { if w.update(cx, |w, cx| w.on_lsp(ev, cx)).is_err() { break } } }).detach();
        // Claude events (every session, every project) into the sessions; batches what arrived together into one frame
        cx.spawn_in(window, async move |w, cx| {
            while let Some((id, ev)) = rx.next().await {
                let mut batch = vec![(id, ev)];
                while let Ok(Some(x)) = rx.try_next() { batch.push(x); if batch.len() > 256 { break } }
                if w.update_in(cx, |w, window, cx| { for (id, ev) in batch { w.on_engine(id, ev, window, cx); } }).is_err() { break }
                // one batch a frame at most: what arrives meanwhile is drawn together
                cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
            }
        }).detach();
        cx.spawn(async move |w, cx| {
            while let Some(ev) = term_rx.next().await {
                let mut batch = vec![ev];
                while let Ok(Some(x)) = term_rx.try_next() { batch.push(x); if batch.len() > 256 { break } }
                // (0.15.0) one wake per terminal change not drawn yet (TermSurface::dirty); GPUI draws once a frame
                if w.update(cx, |w, cx| { for ev in batch { w.on_term(ev, cx); } }).is_err() { break }
            }
        }).detach();
        // (0.18.1) a time that runs on screen ("12s"): the view it is in is drawn again when it changes (kit::clock);
        // spinners move by themselves (kit::spin)
        cx.spawn(async move |w, cx| {
            let mut wait = 250;
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(wait)).await;
                let (due, next) = crate::ui::kit::clocks_due(crate::core::claude::now_ms()); wait = next;
                if w.update(cx, |_, cx| for v in due { App::notify(cx, v); }).is_err() { break }
            }
        }).detach();
        // save the state when it changed (once a second at most); end idle Claude processes
        let file = std::sync::Arc::new(std::sync::Mutex::new(saver)); let saver = file.clone();
        cx.spawn(async move |w, cx| {
            let mut n = 0u64;
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await; n += 1;
                let Ok(snapshot) = w.update(cx, |w, cx| { w.engines_tick(); w.offers_tick(cx); if n % 20 == 0 { w.auto_tick(cx); } if n % 5 == 0 { w.remote_sessions_tick(cx); } if (w.upd.card || w.overlay.as_ref().is_some_and(|o| o.kind == "settings")) && crate::core::remote::look() { cx.notify(); } if n % 4 == 0 { w.agents_runs_tick(cx); } if n % 30 == 7 { w.agents2_bg_tick(cx); } if n % 60 == 1 { w.engine_tick(cx); } if n % 3 == 1 { w.vars_tick(cx); } if n % 5 == 2 { w.engine_sessions_tick(cx); } if n % 30 == 0 { w.cs_stop_tick(cx); } if n % 15 == 4 && w.terms_snapshot() { w.persist(); } if n % 30 == 0 { w.reap_idle(); } if n % 2 == 0 && w.db_refresh_store() { cx.notify(); } if n % 3 == 0 { w.db_sync_saved(cx); } if n % 15 == 0 && matches!(w.center, Center::Database | Center::Web) { w.db_ask_remote_store(false); } if w.center == Center::Docker { w.dk_refresh(false); } let typed = w.drafts_due(n); if w.chat.dirty { w.chat.dirty = false; let (n, s) = w.snapshot(); Some((n, Some(s), typed)) } else if !typed.is_empty() { w.snaps += 1; Some((w.snaps, None, typed)) } else { None } }) else { break };
                if let Some((n, s, typed)) = snapshot {
                    let f = file.clone(); let well = cx.background_executor().spawn(async move { f.lock().unwrap_or_else(|e| e.into_inner()).save_at(n, s, typed) }).await;
                    // (everything has to be saved: now, not at the next look, or a crash in between brings an older text back)
                    if !well && let Ok((n, s)) = w.update(cx, |w, _| { w.chat.dirty = false; w.snapshot() }) { let f = file.clone(); cx.background_executor().spawn(async move { f.lock().unwrap_or_else(|e| e.into_inner()).save_at(n, Some(s), vec![]) }).await; }
                    if let Some(t) = store::told() { let _ = w.update(cx, |w, cx| w.flash_for(&t, 20, cx)); }
                }
            }
        }).detach();
        // remote projects: answers from other Macs, and Macs asking to come in; serve again if access was on
        let (remote_tx, mut remote_rx) = futures::channel::mpsc::unbounded::<()>();
        crate::core::remote::set_ui(remote_tx);
        cx.spawn_in(window, async move |w, cx| { while remote_rx.next().await.is_some() { while let Ok(Some(_)) = remote_rx.try_next() {} if w.update_in(cx, |w, window, cx| w.pump_remote(window, cx)).is_err() { break } } }).detach();
        if std::env::var("TERN_NO_ENGINE").is_err() || std::env::var("TERN_REMOTE_LOCAL").is_ok() {
            if crate::core::instance::is_main() { crate::core::remote::resume_access(); }
            // Tern Servers are reached at their known address
            for m in &saved.settings.remote_macs { if !m.addr.is_empty() { crate::core::remote::set_addr(&m.id, &m.addr); } }
            crate::core::awake::apply(&saved.settings.keep_awake);
            // (0.13.0) and the machines left connected (no project of them needed), until Disconnect
            // (a machine disconnected by the person stays so, also with a project of it open)
            let off: std::collections::HashSet<String> = saved.settings.remote_macs.iter().filter(|m| m.disconnected).map(|m| m.id.clone()).collect();
            for id in &off { crate::core::remote::disconnect(id); }
            for id in saved.projects.iter().filter_map(|p| crate::core::remote::split(&p.root).map(|x| x.0.to_string())).chain(saved.settings.remote_macs.iter().filter(|m| m.linked).map(|m| m.id.clone())).filter(|id| !off.contains(id)).collect::<std::collections::BTreeSet<_>>() { let _ = crate::core::remote::link(&id); }
        }
        // Claude's database tools ask this Tern (a local socket)
        if std::env::var("TERN_NO_ENGINE").is_err() { crate::core::db::mcp::listen(); }
        // (0.11.0) every conversation shown whole again, from Claude Code's own transcripts
        { let w2 = cx.entity().downgrade(); cx.spawn(async move |_, cx| { let _ = w2.update(cx, |w, cx| w.restore_from_transcripts(cx)); }).detach(); }
        // developer aid: TERN_OPEN_SCREEN=usage opens that chat screen in the active session (screenshots, checks)
        if let Ok(sc) = std::env::var("TERN_OPEN_SCREEN") {
            cx.spawn_in(window, async move |w, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                // a popup (settings, search, run…) or a chat screen
                if sc == "remote" { let _ = w.update_in(cx, |w, window, cx| w.open_remote(window, cx)); return }
                // TERN_OPEN_SCREEN=db:<table> (or db:sql) opens the Database view on the first connection
                // TERN_OPEN_SCREEN=docker[:container] / web:<address>
                if let Some(rest) = sc.strip_prefix("docker") { let c = rest.trim_start_matches(':').to_string(); let _ = w.update(cx, |w, cx| { w.center = Center::Docker; if !c.is_empty() { w.docker.sel = Some(c); } w.dk_refresh(true); cx.notify(); }); return }
                if let Some(u) = sc.strip_prefix("web:") { let u = u.to_string(); let _ = w.update(cx, |w, cx| { w.web_open(&u, cx); }); return }
                if sc == "db:addsave" { let _ = w.update_in(cx, |w, window, cx| { w.open_db(cx); w.db_open_dialog(None, window, cx); w.db_dlg_fill_test(window, cx); }); return }
                if let Some(what) = sc.strip_prefix("db") { let what = what.trim_start_matches(':').to_string();
                    let _ = w.update_in(cx, |w, window, cx| { w.open_db(cx); if let Some(c) = w.db_conns().first().cloned() { w.db_toggle_conn_pub(&c.id, cx); let db = c.default_db();
                        if what == "add" { w.db_open_dialog(None, window, cx); }
                        else if what == "empty" { }
                        else if what == "console" { w.show_claude = false; let t = w.db_open_console(&c.id, "shop_analytics_reporting_warehouse_2026", Some("SELECT * FROM daily_revenue_by_country_and_channel;".into()), window, cx); w.db_run(&t, cx); }
                        else if what == "danger" { let t = w.db_open_console(&c.id, &db, Some("UPDATE customers SET banned = 1;".into()), window, cx); w.db_run(&t, cx); }
                        else if what.starts_with("sql") { let t = w.db_open_console(&c.id, &db, Some("SELECT status, COUNT(*) AS orders, SUM(total) AS revenue\nFROM orders\nGROUP BY status\nORDER BY revenue DESC;".into()), window, cx); if what == "sqlrun" { w.db_run(&t, cx); } }
                        else if !what.is_empty() { w.db_open_table(&c.id, &db, &what, None, window, cx); } } }); return }
                // settings:<section> opens Settings on that section
                if let Some(sec) = sc.strip_prefix("settings:") { let sec = sec.to_string(); let _ = w.update_in(cx, move |w, window, cx| { w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = sec; } }); return }
                if ["settings", "search", "run", "switcher", "commit"].contains(&sc.as_str()) { let _ = w.update_in(cx, move |w, window, cx| w.open_overlay(&sc, window, cx)); return }
                let _ = w.update(cx, |w, cx| { if let Some(sid) = w.project().and_then(|p| p.active_session.clone()) { w.show_claude = true; w.open_screen(&sid, &sc, cx); cx.notify(); } });
            }).detach();
        }
        // test hook: TERN_AUTOSEND="first message;;second message" sends each into the active session after the previous turn ended
        if let Ok(script) = std::env::var("TERN_AUTOSEND") {
            cx.spawn(async move |w, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
                for msg in script.split(";;") {
                    if msg == "@waitcard" { for _ in 0..360 { cx.background_executor().timer(std::time::Duration::from_millis(500)).await; let has = w.read_with(cx, |w, _| w.project().and_then(|p| p.active_session.clone()).and_then(|s| w.sess(&s).map(|x| x.convo.msgs.iter().any(|m| matches!(m, crate::core::claude::Msg::Perm { state: crate::core::claude::PermState::Pending, .. } | crate::core::claude::Msg::Plan { state: crate::core::claude::PlanState::Pending, .. } | crate::core::claude::Msg::Ask { state: crate::core::claude::AskState::Pending, .. })))).unwrap_or(false)).unwrap_or(false); if has { break } } continue }
                    if let Some(rest) = msg.strip_prefix('@') { // test steps: @wait:N  @answer
                        let _ = w.update(cx, |w, cx| { let Some(sid) = w.project().and_then(|p| p.active_session.clone()) else { return };
                            let pending = w.sess(&sid).and_then(|s| s.convo.msgs.iter().rev().find_map(|m| match m { crate::core::claude::Msg::Perm { id, state: crate::core::claude::PermState::Pending, .. } => Some(("perm", id.clone(), None)), crate::core::claude::Msg::Plan { id, state: crate::core::claude::PlanState::Pending, .. } => Some(("plan", id.clone(), None)), crate::core::claude::Msg::Ask { id, state: crate::core::claude::AskState::Pending, questions, .. } => Some(("ask", id.clone(), Some(questions.iter().map(|q| (q.question.clone(), q.options.first().map(|o| o.label.clone()).unwrap_or_default())).collect::<std::collections::HashMap<_, _>>()))), _ => None }));
                            if rest == "answer" { if let Some((k, id, a)) = pending { if k == "ask" { w.answer_card(&sid, &id, None, None, a, cx); } else { w.answer_card(&sid, &id, Some(if k == "plan" { "allowAlways" } else { "allow" }), None, None, cx); } } }
                            });
                        let secs = rest.strip_prefix("wait:").and_then(|n| n.parse().ok()).unwrap_or(3);
                        cx.background_executor().timer(std::time::Duration::from_secs(secs)).await; continue;
                    }
                    let _ = w.update(cx, |w, cx| { let sid = w.project().and_then(|p| p.active_session.clone()); w.send(msg.to_string(), sid, vec![], cx); });
                    cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                    for _ in 0..600 { cx.background_executor().timer(std::time::Duration::from_millis(500)).await; let busy = w.read_with(cx, |w, _| w.project().and_then(|p| p.active_session.clone()).and_then(|s| w.sess(&s).map(|x| x.convo.status == crate::core::session::Status::Working)).unwrap_or(false)).unwrap_or(false); if !busy { break } }
                    cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                }
            }).detach();
        }
        // (0.12.0) Tern is in front while any of its windows is (a window of its own counts: ui/wins.rs)
        cx.observe_window_activation(window, |w: &mut Workspace, window, cx| w.win_activation(crate::ui::wins::MAIN, window.is_window_active(), cx)).detach();
        // (0.12.0) the main window's place is kept (opened there again at the next start)
        cx.observe_window_bounds(window, |w: &mut Workspace, window, cx| w.main_moved(window, cx)).detach();
        let show_claude = saved.layout.claude_open;
        // (0.8.5) a project's JDK / Android SDK path of before moves into its runtimes (core/runtimes.rs)
        let mut saved = saved; let migrated = crate::core::runtimes::migrate_local(&mut saved);
        // (0.13.0) the projects open now are known to Recent (an older Tern kept no list)
        for (r, n, m) in saved.projects.iter().map(|p| (p.root.clone(), p.name.clone(), crate::core::remote::split(&p.root).and_then(|(id, _)| saved.settings.remote_macs.iter().find(|m| m.id == id).map(|m| m.name.clone())).unwrap_or_default())).collect::<Vec<_>>() { crate::core::recent::known(&mut saved.recent, &r, &n, &m, 0); }
        let mut w = Workspace { snaps: 0, parts: Default::default(), term_drawn: Default::default(), wins: Default::default(), opener: Default::default(), mdv: Default::default(), saver, pkg: Default::default(), dbg: Default::default(), editx: Default::default(), acts: Default::default(), sug: Default::default(), par: Default::default(), sem: Default::default(), go: Default::default(), says: Default::default(), inst: Default::default(), gx: Default::default(), runx: Default::default(), saved, show_claude, show_term: false, center: Center::Editor, toast: None, engine_err: None, vars: Default::default(), toast_undo: None, toast_gen: 0, focus_before: None, term_keys: false, tree: TreeState::default(), editors: Editors::default(),
            engines: std::sync::Arc::new(crate::core::engine::Engines::default()), tx, chat: crate::ui::chat::logic::Live { plan_book, drafts, ..Default::default() }, claude_up: Default::default(), panes_ui: Default::default(), window_active: true,
            slash_cache: Default::default(), review: None, review_ui: None, review_nonce: 0, confirm_bypass: false, confirm_bypass_for: None, focus_later: None,
            term_ask: None, terms: vec![], active_term: None, term_last: Default::default(), term_max: false, term_auto_full: false, term_rename: None, term_rename_sub: None, layers_cover: false, kb_before: None, proj_menu: None, proj_rename: None, proj_rename_sub: None, term_tx, reload_pending: false, remote: Default::default(), db: Default::default(), quit_ask: false, files: Default::default(), agents: Default::default(), auto: Default::default(), docker: Default::default(), web: Default::default(), overlay: None, gh_signin: None, cs_claude_ask: None, cs_stop_note: None, cs_stop_ask: None, team_dlg: None, dd: None, copy_ask: None, commit_files: None, commit_amend: false, task_form: None, task_trouble: None, task_gone: None, set_search: None, retheme: false, taking_back: Default::default(), sys_light, resizing: None, lsp: Default::default(), lsp_tx, lsp_status: Default::default(), lang: Default::default(), keymap: vec![], keymap_source: String::new(), key_rec: None, keys: Default::default(), sel_stack: Default::default(), rename_at: None, nav: vec![], nav_idx: 0, tree_focus: cx.focus_handle(), mem_used_pct: 0, mem_polling: false, ask_pop: None, ask_seen: None, term_just_selected: None, upd: Default::default(), choice: None, popup: None, popup_shown: None, run_info: Default::default() };
        w.search_settings_changed();
        // database connections: this Mac's store
        w.db_refresh_store();
        w.auto.boot = crate::core::team::now();
        // what a quit left behind is settled as soon as the window is up (not at the first 20 s tick)
        cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(1500)).await; let _ = w.update(cx, |w, cx| { if !w.auto.reconciled { w.auto.reconciled = true; w.team_reconcile(cx); } }); }).detach();
        let (km, src) = crate::core::keymap::load(); w.keymap = km; w.keymap_source = src;
        // recording a shortcut: the key press is taken before any shortcut can run
        let weak = cx.weak_entity();
        cx.intercept_keystrokes(move |ev, _window, cx| {
            let Some(ws) = weak.upgrade() else { return };
            if ws.read(cx).key_rec.is_none() { return }
            // (ui/keys.rs: ⌘K then a key records a chord; Settings' "Find by pressing keys" too)
            if ws.update(cx, |w, cx| w.keys_record(&ev.keystroke, cx)) { cx.stop_propagation(); }
        }).detach();
        w.keys_install(window, cx);
        w.gx_install(cx);
        w.lsp.off.store(std::env::var("TERN_NO_ENGINE").is_ok(), std::sync::atomic::Ordering::Relaxed);
        w.editors.lsp = Some(w.lsp.clone());
        if migrated { w.persist(); }
        w.lang_setup();
        w.fs_start(cx);
        w.refresh_project();
        // updates are left to the first window (one app to replace)
        if crate::core::instance::is_main() { w.start_update_checks(cx); }
        w.check_claude_health(cx);
        if let Some(t) = store::told() { w.flash_for(&t, 20, cx); }
        cx.set_global(WsHandle(cx.weak_entity()));
        // ⌘Q / Quit Tern: write the sessions and layout before the process ends
        cx.on_app_quit(|w: &mut Workspace, cx| { crate::core::chatstore::quitting(); crate::core::update::cancel(); crate::ui::viewer::close_quick_look(); // never leave a download or a Quick Look window behind
 if w.saved.settings.auto_save { w.flush_saves(cx); } w.db_sync_saved(cx); w.terms_snapshot(); w.save_now(); async {} }).detach();
        // (0.11.1) the shell tabs kept last time
        w.restore_terms(cx);
        // (0.13.0) File → Open Recent, kept in step with the list (a closed project comes first)
        w.recent_menu_sync(cx);
        cx.spawn(async move |w, cx| loop { cx.background_executor().timer(std::time::Duration::from_secs(2)).await; if w.update(cx, |w, cx| w.recent_menu_sync(cx)).is_err() { break } }).detach();
        // (0.12.0) the windows of their own of last time open once this window is up
        w.wins.main.gpui = Some(window.window_handle());
        w.wins.root_focus = Some(cx.focus_handle());
        if !w.saved.windows.is_empty() { w.wins.restore = Some(w.saved.windows.clone()); }
        #[cfg(feature = "measure")] w.measure_start(window, cx);
        w
    }
    /// (0.12.0) Tern came to the front (from the back: not from one of its own windows to another).
    pub fn became_active(&mut self, cx: &mut Context<Self>) {
        // back in front: what changed meanwhile (the watcher covers the rest)
        self.fs_resync(cx);
        // back from installing or signing in elsewhere: look again
        if self.chat.health.as_ref().is_some_and(|h| !h.ok()) { self.check_claude_health(cx); }
        if let Some(m) = self.project().map(|p| crate::ui::claudeup::machine_of(&p.root)) { self.claude_look(&m, false, cx); }
    }
    /// (0.12.0) Tern went to the back (no window of it in front).
    pub fn became_inactive(&mut self, cx: &mut Context<Self>) { if self.saved.settings.auto_save { self.flush_saves(cx); } }
    /// After a mouse-up: if text is selected in the editor or a terminal, offer Ask Claude next to it.
    /// "Ask Claude" over a selection just made in a file or in the IDE terminal: once per selection, never for a
    /// selection made earlier (it used to come back at every click anywhere while a terminal still had one), and not in
    /// the chat, where a selection is copied by itself.
    fn selection_popup(&mut self, pos: gpui_kit::Point<gpui_kit::Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let mut text: Option<String> = None;
        if self.center == Center::Editor { if let Some(p) = self.project().and_then(|p| p.active.clone()) { if let Some(d) = self.editors.docs.get(&p) { let st = d.state.read(cx); if !st.selected_range().is_empty() && gpui_kit::Focusable::focus_handle(st, cx).is_focused(window) { text = self.selection_ref(cx); } } } }
        if let Some(id) = self.term_just_selected.take() {
            if let Some(t) = self.terms.iter_mut().find(|t| t.id == id) { if let Some(sel) = t.surf.sel { if sel.0 != sel.1 { let s = crate::ui::termsurface::selected_text(&mut t.surf.screen(), sel); if !s.trim().is_empty() { text = Some(format!("Regarding this terminal output:\n```\n{}\n```\n", s.trim())); } } } }
        }
        let new = match text { None => { self.ask_seen = None; None } Some(t) if self.ask_seen.as_ref() == Some(&t) => None, Some(t) => { self.ask_seen = Some(t.clone()); Some((pos, t)) } };
        if new.is_some() != self.ask_pop.is_some() || new.is_some() { self.ask_pop = new; self.redraw(OVER, cx); }
    }
    /// A folder opens as a project; a file opens in the project that holds it (or its folder as a new project).
    pub fn open_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let roots: Vec<&str> = self.saved.projects.iter().map(|x| x.root.as_str()).collect();
        let path = &crate::core::opener::in_roots(path, &roots);
        let p = std::path::Path::new(path);
        if p.is_dir() { self.open_project_from(path, cx); return }
        if p.is_file() {
            let owner = self.saved.projects.iter().filter(|x| path.starts_with(&format!("{}/", x.root))).max_by_key(|x| x.root.len()).map(|x| x.id.clone());
            match owner { Some(id) => { self.saved.active_id = Some(id); self.refresh_project(); } None => { let d = p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default(); self.open_project_from(&d, cx); } }
            self.open_file(path, window, cx);
        }
    }
    /// Save unsaved editor files (Claude must see what is on screen).
    pub fn flush_saves(&mut self, cx: &mut Context<Self>) { self.save_open(cx); self.refresh_git(); self.web_on_save(cx); }
    /// Every open file saved; one that could not be, or is asked about, is shown.
    pub fn save_open(&mut self, cx: &mut Context<Self>) { let asked = self.editors.changed.len(); self.editors.save_all(cx); if !self.editors.unsaved.is_empty() || self.editors.changed.len() != asked { self.redraw(CENTER, cx); } }
    /// Reload open files that changed on disk and have no unsaved edits (done at the next frame, where the window is at hand).
    pub fn reload_clean(&mut self, cx: &mut Context<Self>) { self.reload_pending = true; self.redraw(OVER.and(CENTER), cx); }
    /// Load the open folders of the active project and its git status.
    pub fn refresh_project(&mut self) {
        // (0.9.10) a project on another machine has that machine's network: a choice saved by 0.9.8 there goes
        for p in self.saved.projects.iter_mut().filter(|p| crate::core::remote::is_remote(&p.root) && p.net.is_some()) { p.net = None; }
        self.net_sync(); // (0.9.6) the projects' networks, for the engines, databases, pages and terminals
        let Some(p) = self.project().cloned() else { return };
        self.fs_watch(&p.root);
        self.tree_prune(&p.root);
        self.tree.load(&p.root);
        for (d, open) in &p.expanded { if *open { self.tree.load(d); } }
        // a project on another Mac: its git status comes when it answers
        if crate::core::remote::is_remote(&p.root) { crate::core::remote::git_async(&p.root); return }
        // (0.15.0) read in the background (it ran here, on the window's thread, at each switch)
        self.tree.git_due.insert(p.root.clone());
        // (0.15.0) Search Everywhere's file list is read now, at low priority (it was read at the first search)
        crate::core::findex::warm(&p.root);
    }
    /// (0.15.0) git's status of the projects asked for, read in the background (one read at a time per project; asked
    /// again meanwhile, read once more after). Called by the frame: `refresh_git` has no context to start it.
    pub fn git_start(&mut self, cx: &mut Context<Self>) {
        for root in std::mem::take(&mut self.tree.git_due) {
            if let Some(again) = self.tree.git_busy.get_mut(&root) { *again = true; continue }
            self.tree.git_busy.insert(root.clone(), false);
            self.tree.git_reads += 1;
            let lim = crate::core::gitstat::limit();
            cx.spawn(async move |w, cx| {
                let r2 = root.clone();
                let (list, branch) = cx.background_executor().spawn(async move { (crate::core::gitstat::status_list(&r2, lim), crate::core::fsx::git_branch(&r2)) }).await;
                let map = crate::core::gitstat::map_of(list, lim);
                let _ = w.update(cx, |w, cx| {
                    if w.tree.git_busy.remove(&root) == Some(true) { w.tree.git_due.insert(root.clone()); }
                    let map = std::sync::Arc::new(map);
                    let mut changed = false;
                    for p in w.saved.projects.iter_mut().filter(|p| p.root == root) {
                        if p.git.sig != map.sig || p.git.total != map.total { p.git = map.clone(); changed = true; }
                        if p.branch != branch { p.branch = branch.clone(); changed = true; }
                    }
                    // (0.18.1) read again while a build writes files, with the same answer: nothing to draw. What is due again
                    // starts with a frame of its own (`full_root`)
                    if changed { cx.notify(); } else if !w.tree.git_due.is_empty() { w.redraw(OVER, cx); }
                });
            }).detach();
        }
    }
    /// (0.15.0) A copy of the shown project for drawing, without its sessions, team and inbox (copied whole at every
    /// frame before: every message of every session). For a part that needs the project while the window changes.
    pub fn project_frame_copy(&mut self) -> Option<Project> {
        let p = self.project_mut()?;
        let held = (std::mem::take(&mut p.sessions), std::mem::take(&mut p.team), std::mem::take(&mut p.inbox));
        let copy = p.clone();
        (p.sessions, p.team, p.inbox) = held;
        Some(copy)
    }
    /// (0.15.0) The same with its sessions (names, states, settings) but none of their messages: for the chat's tabs
    /// and panes, which read a session's messages from the window itself.
    pub fn project_chat_copy(&mut self) -> Option<Project> {
        let p = self.project_mut()?;
        let msgs: Vec<crate::core::msgs::Msgs> = p.sessions.iter_mut().map(|s| std::mem::take(&mut s.convo.msgs)).collect();
        let held = (std::mem::take(&mut p.team), std::mem::take(&mut p.inbox));
        let copy = p.clone();
        (p.team, p.inbox) = held;
        for (s, m) in p.sessions.iter_mut().zip(msgs) { s.convo.msgs = m; }
        Some(copy)
    }
    pub fn project_mut(&mut self) -> Option<&mut Project> { let id = self.saved.active_id.clone()?; self.saved.projects.iter_mut().find(|p| p.id == id) }
    pub fn flash(&mut self, text: &str, cx: &mut Context<Self>) { self.flash_ms(text, 2400, cx) }
    /// What must be read (a file kept aside): it stays `secs` seconds.
    pub fn flash_for(&mut self, text: &str, secs: u64, cx: &mut Context<Self>) { self.flash_ms(text, secs * 1000, cx) }
    fn flash_ms(&mut self, text: &str, ms: u64, cx: &mut Context<Self>) {
        self.toast_undo = None;
        self.toast = Some(text.to_string().into()); self.toast_gen += 1; cx.notify();
        let shown_gen = self.toast_gen;
        cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(ms)).await; let _ = w.update(cx, |w, cx| { if w.toast_gen == shown_gen { w.toast = None; w.toast_undo = None; w.redraw(STATUS.and(OVER), cx); } }); }).detach();
    }
    pub fn toggle_dir(&mut self, path: &str) {
        let Some(p) = self.project_mut() else { return };
        let open = !*p.expanded.get(path).unwrap_or(&false);
        p.expanded.insert(path.to_string(), open);
        if open { self.tree.load(path); }
        self.persist();
    }
    pub fn open_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) { let p = self.own_path(path); self.open_file_nav(&p, window, cx, true) }
    /// Back / Forward (⌘⌥← →): where you were in which file.
    pub fn nav_back(&mut self, d: i32, window: &mut Window, cx: &mut Context<Self>) {
        self.nav_record(cx);
        let n = self.nav_idx as i32 + d; if n < 0 || n as usize >= self.nav.len() { return }
        self.nav_idx = n as usize; let (p, off) = self.nav[self.nav_idx].clone();
        self.open_file_nav(&p, window, cx, false);
        if let Some(d) = self.editors.docs.get(&p) { let st = d.state.clone(); st.update(cx, |s, cx| { let o = off.min(s.text().len()); s.set_selected_range(o..o, cx); s.focus(window, cx); }); }
        else if self.big(&p).is_some() { self.big_jump(&p, crate::ui::lspui::Jump::Offset(off), cx); }
        // a file of another machine still on its way: the place is taken when it comes
        else if self.remote.opening.contains(&p) { self.remote.goto.insert(p, crate::ui::lspui::Jump::Offset(off)); }
    }
    /// Where you are now becomes a place of Back / Forward (before a jump): the same line of the same file only moves
    /// the place you came back to; any other line, even in the same file, is a place of its own (a go to definition, a usage, a search hit or Go to Line lower in the same file comes back with ⌘⌥←).
    pub(crate) fn nav_record(&mut self, cx: &mut Context<Self>) {
        use gpui_component::input::RopeExt;
        let Some(cur) = self.project().and_then(|p| p.active.clone()) else { return };
        let (off, row) = self.editors.docs.get(&cur).map(|d| { let s = d.state.read(cx); (s.cursor(), Some(s.text().clone())) }).unwrap_or((0, None));
        let large = self.big(&cur); let off = large.as_ref().map_or(off, |b| b.borrow().cursor() as usize);
        let line = |o: usize| if let Some(b) = &large { return if b.borrow().same_line(o as u64, off as u64) { off } else { o } } else { row.as_ref().map(|t| t.offset_to_point(o.min(t.len())).row).unwrap_or(0) };
        if self.nav.get(self.nav_idx).is_some_and(|x| x.0 == cur && line(x.1) == line(off)) { self.nav[self.nav_idx].1 = off; return }
        self.nav.truncate(self.nav_idx + 1); self.nav.push((cur, off));
        if self.nav.len() > 200 { self.nav.remove(0); }
        self.nav_idx = self.nav.len() - 1;
    }
    fn open_file_nav(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>, record: bool) {
        self.note_recent(path);
        // (0.12.0) a file in a window of its own: that window comes to the front with it (one editor per file)
        if self.wins.holder("file", path).is_some_and(|h| h != self.wins.cur_id()) { if record { self.nav_record(cx); } self.reveal_piece("file", path, cx); return }
        // a file on another Mac that is surely not text by its name: its card (Download to this Mac), not a failed read
        if crate::core::remote::is_remote(path) && !self.editors.docs.contains_key(path) && crate::core::filetypes::of(path).is_some_and(|(_, k)| crate::core::filetypes::surely_binary(k)) {
            if record { self.nav_record(cx); }
            let _ = self.tab_content(path, window, cx);
            self.center = Center::Editor;
            if self.saved.layout.claude_max && self.saved.layout.claude_dock == "side" { self.saved.layout.claude_max = false; self.chat.dirty = true; }
            if let Some(p) = self.project_mut() { if !p.tabs.iter().any(|t| t.path == path) { p.tabs.push(store::Tab { path: path.to_string(), dirty: false }); } p.active = Some(path.to_string()); }
            self.persist(); cx.notify(); return
        }
        // a file on another Mac: fetched first, opened when it arrives (RemoteUi::File)
        if crate::core::remote::is_remote(path) && !self.editors.docs.contains_key(path) && !self.editors.big.contains_key(path) { if record { self.nav_record(cx); } if self.remote.opening.insert(path.to_string()) { crate::core::remote::read_async(path); } return }
        if record { self.nav_record(cx); }
        // a file opened from Databases (search, Claude's links): the editor comes back
        if matches!(self.center, Center::Database | Center::Docker | Center::Web | Center::Agents) { self.center = Center::Editor; }
        // a file opened while the files are hidden behind Claude brings them back
        if self.saved.layout.claude_max && self.saved.layout.claude_dock == "side" { self.saved.layout.claude_max = false; self.chat.dirty = true; }
        let fresh = !self.editors.docs.contains_key(path);
        // not text (a picture, a song, an archive…): its own tab, never the text editor
        if fresh && (self.editors.views.contains_key(path) || self.open_view(path)) {
            if let Some(p) = self.project_mut() { if !p.tabs.iter().any(|t| t.path == path) { p.tabs.push(store::Tab { path: path.to_string(), dirty: false }); } p.active = Some(path.to_string()); }
            self.center = Center::Editor; self.big_focus(path, window, cx); self.persist(); cx.notify(); return
        }
        self.editors.failed.remove(path);
        if let Err(e) = self.tab_content(path, window, cx) { self.flash(&e, cx); return }
        if self.editors.views.contains_key(path) {
            if let Some(p) = self.project_mut() { if !p.tabs.iter().any(|t| t.path == path) { p.tabs.push(store::Tab { path: path.to_string(), dirty: false }); } p.active = Some(path.to_string()); }
            self.center = Center::Editor; self.big_focus(path, window, cx); self.persist(); cx.notify(); return
        }
        if fresh { if let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) { self.attach_lsp(path, &st, cx); } }
        if let Some(p) = self.project_mut() {
            if !p.tabs.iter().any(|t| t.path == path) { p.tabs.push(store::Tab { path: path.to_string(), dirty: false }); }
            p.active = Some(path.to_string());
        }
        self.center = Center::Editor;
        if let Some(d) = self.editors.docs.get(path) { let st = d.state.clone(); let fh = gpui_kit::Focusable::focus_handle(st.read(cx), cx); window.focus(&fh, cx); }
        self.persist(); cx.notify();
    }
    /// What a tab shows, made once: a picture or card for a file that is not text (by its name, or by its content
    /// when the editor cannot take it: not UTF-8), the read-only view of a very large one, else the editor. Used by a click and by the frame
    /// (after a restart, a switch of project, a rename). Err: why it cannot be shown at all.
    pub fn tab_content(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if self.editors.docs.contains_key(path) || self.editors.views.contains_key(path) { return Ok(()) }
        if crate::core::remote::is_remote(path) {
            // a file of another machine: a name that is surely not text gets its card; the rest is asked for as text
            if let Some((_, kind)) = crate::core::filetypes::of(path).filter(|(_, k)| crate::core::filetypes::surely_binary(*k)) { self.editors.views.insert(path.to_string(), crate::ui::editor::View { kind, ..Default::default() }); return Ok(()) }
            if self.remote.opening.insert(path.to_string()) { crate::core::remote::read_async(path); }
            return Ok(())
        }
        if self.open_view(path) { return Ok(()) }
        // (an unsaved text from before a rename, and its file changed since: asked)
        let stale = self.editors.carry.contains_key(path) && std::path::Path::new(path).is_file() && self.editors.looked.get(path).is_some_and(|l| crate::ui::viewer::stamp(path).is_some_and(|n| n != *l));
        match self.editors.open(path, window, cx, |w: &mut Workspace, p: &str, cx| { if w.saved.settings.auto_save { w.schedule_save(p.to_string(), cx); } w.lsp_changed(p, cx); w.redraw(CENTER, cx); }) {
            Ok(()) => {
                if let Some(text) = self.editors.carry.remove(path) { self.editors.set_unsaved(path, text, window, cx); if stale { self.editors.changed.insert(path.to_string()); } }
                if let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) { self.attach_lsp(path, &st, cx); }
                Ok(())
            }
            // (0.18.2) larger than the editor takes: read only, the part in view (its unsaved text from before a rename stays to be kept)
            Err(e) if e == crate::core::bigfile::HUGE || (self.editors.carry.contains_key(path) && std::path::Path::new(path).is_file()) => {
                match self.editors.carry.remove(path) {
                    Some(mine) => { self.editors.open_text(path, String::new(), window, cx, |w: &mut Workspace, p: &str, cx| { if w.saved.settings.auto_save { w.schedule_save(p.to_string(), cx); } w.redraw(CENTER, cx); }); self.editors.set_unsaved(path, mine, window, cx); self.editors.changed.insert(path.to_string()); }
                    None => self.big_open(path, None, cx),
                }
                Ok(())
            }
            // a name that says text, content that is not: the card, never a dead end
            Err(e) if e.contains("non-UTF-8") => {
                let kind = crate::core::filetypes::of(path).map(|x| x.1).filter(|k| !k.is_text()).unwrap_or(crate::core::filetypes::Kind::Binary);
                self.editors.views.insert(path.to_string(), crate::ui::editor::View { kind, size: std::fs::metadata(path).ok().map(|m| m.len()), text_ok: false, why: Some("Not UTF-8 text".into()), stamp: crate::ui::viewer::stamp(path), big: false });
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
    /// This window's files of another machine that are not written there yet: open ones with edits not confirmed or a
    /// question open, texts that wait for their tab to be shown, and every save that waits, also of a closed project
    /// (Tern quitting says so).
    pub fn remote_unsaved(&self, cx: &gpui_kit::App) -> usize {
        let mut paths: std::collections::HashSet<String> = self.editors.docs.keys().filter(|p| crate::core::remote::is_remote(p) && (self.editors.is_dirty(p, cx) || self.editors.changed.contains(*p))).cloned().collect();
        paths.extend(crate::core::remote::pending_paths()); paths.extend(self.remote.homeless.keys().cloned());
        paths.extend(self.remote.refused.keys().chain(self.editors.carry.keys()).filter(|p| crate::core::remote::is_remote(p)).cloned());
        paths.len()
    }
    /// The open project a file is in: the one shown when it holds it, else the nearest folder.
    fn home_of(&self, path: &str) -> Option<String> {
        let holds = |p: &&Project| path.strip_prefix(p.root.trim_end_matches('/')).is_some_and(|r| r.starts_with('/'));
        self.project().filter(holds).or_else(|| self.saved.projects.iter().filter(holds).max_by_key(|p| p.root.len())).map(|p| p.id.clone())
    }
    /// A file that opens by itself (it came from its machine): in its own project, never as a tab of another one that
    /// happens to be shown. In a project not shown its tab waits there.
    pub fn open_at_home(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.home_of(path).filter(|pid| self.saved.active_id.as_ref() != Some(pid)) { Some(pid) => { self.tab_at_home(&pid, path); self.persist(); cx.notify(); } None => self.open_file(path, window, cx) }
    }
    fn tab_at_home(&mut self, pid: &str, path: &str) {
        let Some(p) = self.saved.projects.iter_mut().find(|p| p.id == pid) else { return };
        if !p.tabs.iter().any(|t| t.path == path) { p.tabs.push(store::Tab { path: path.to_string(), dirty: false }); }
        p.active = Some(path.to_string());
    }
    /// (0.18.1) A machine did not write a file that is not open any more (`why`; None: it changed there). The text stays the
    /// person's: with its project, now or when that opens again, and it is said at once.
    pub fn not_written(&mut self, path: &str, why: Option<String>, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let (id, inside) = crate::core::remote::split(path).unwrap_or(("", path)); let machine = self.machine_label(id);
        let said = format!("{} is not saved on {machine}: {}", name_of(path), why.as_deref().unwrap_or("it changed there since you last saw it"));
        // (a file of no project, open or closed: opened from somewhere else, it opens where the person is)
        let closed = self.home_of(path).is_none() && self.saved.recent.iter().any(|r| path.strip_prefix(r.root.trim_end_matches('/')).is_some_and(|r| r.starts_with('/')));
        match self.home_of(path).or_else(|| (!closed).then(|| self.saved.active_id.clone()).flatten()) {
            Some(pid) => {
                self.keep_text(path, why, text); self.open_at_home(path, window, cx);
                let name = self.saved.projects.iter().find(|p| p.id == pid && self.saved.active_id.as_ref() != Some(&p.id)).map(|p| p.name.clone());
                self.flash(&match name { Some(n) => format!("{said}. Your text is in the project {n}."), None => said }, cx);
            }
            None => {
                let folder = inside.rsplit_once('/').map_or("", |x| x.0).to_string();
                self.remote.homeless.insert(path.to_string(), (why, text));
                self.flash(&format!("{said}. Its project is closed: open it again and your text is there ({folder})."), cx);
            }
        }
    }
    /// The editor of this file shows this text, not saved, as soon as it is there.
    fn keep_text(&mut self, path: &str, why: Option<String>, text: String) {
        match why { Some(e) => { self.editors.carry.insert(path.to_string(), text); self.editors.unsaved.insert(path.to_string(), e); } None => { self.remote.refused.insert(path.to_string(), text); self.editors.changed.insert(path.to_string()); } }
    }
    /// A project opens (again): the texts its machine did not write while it was closed are its tabs.
    pub fn homeless_back(&mut self, pid: &str) {
        let mut mine: Vec<String> = self.remote.homeless.keys().filter(|p| self.home_of(p).as_deref() == Some(pid)).cloned().collect(); mine.sort();
        for path in mine { let Some((why, text)) = self.remote.homeless.remove(&path) else { continue }; self.keep_text(&path, why, text); self.tab_at_home(pid, &path); }
    }
    pub fn schedule_save_pub(&mut self, path: String, cx: &mut Context<Self>) { self.schedule_save(path, cx) }
    /// Auto-save: the file is written 900 ms after an edit, with every edit made until then (0.18.1: each key had a save of its
    /// own, seven a second while typing, each with git's status, the change bars and the watcher after it).
    /// (0.18.2) A large file: once nothing was typed for 5 seconds (30 on another machine, where all of it goes over the link), at the
    /// latest after a minute; closing it, Claude, a run and leaving Tern save it at once, as every file.
    pub fn schedule_save(&mut self, path: String, cx: &mut Context<Self>) {
        if self.editors.is_large(&path) {
            if !self.editors.due.insert(path.clone()) { return } let quiet = if crate::core::remote::is_remote(&path) { 30 } else { 5 };
            cx.spawn(async move |w, cx| {
                let text = |w: &gpui_kit::WeakEntity<Workspace>, cx: &mut gpui_kit::AsyncApp| w.read_with(cx, |w, cx| w.editors.docs.get(&path).map(|d| d.state.read(cx).text().clone())).ok().flatten();
                for _ in 0..60 / quiet.min(60) { let was = text(&w, cx); cx.background_executor().timer(std::time::Duration::from_secs(quiet)).await; let now = text(&w, cx); if now.is_none() || was.zip(now).is_some_and(|(a, b)| ropey::extra::esoterica::ropes_are_instances(&a, &b)) { break } }
                let _ = w.update(cx, |w, cx| w.save_due(&path, cx));
            }).detach();
            return
        }
        if !self.editors.due.insert(path.clone()) { return }
        cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_millis(900)).await; let _ = w.update(cx, |w, cx| w.save_due(&path, cx)); }).detach();
    }
    fn save_due(&mut self, path: &str, cx: &mut Context<Self>) {
        self.editors.due.remove(path); if !self.editors.is_dirty(path, cx) { return }
        if self.editors.save(path, cx).is_ok() { self.saved_file(path, false, cx); self.refresh_git(); } self.redraw(CENTER, cx);
    }
    pub fn save_active(&mut self, cx: &mut Context<Self>) {
        // (the file edited beside Review's diff, else the tab's)
        let Some(path) = self.review_file().or_else(|| self.project().and_then(|p| p.active.clone())) else { return };
        if self.editors.views.contains_key(&path) { return } // a picture or card: nothing to save
        let remote = crate::core::remote::is_remote(&path);
        if remote && self.editors.changed.contains(&path) { self.flash("Choose which version to keep first: Load Their Version, Keep Mine or Discard Mine", cx); return }
        // (the question is open: saving is "Keep Mine", as before; it is new: it is asked first)
        let open = !remote && self.editors.changed.contains(&path);
        // (no edits: nothing is written, and another text of the disk is shown, or the question stays)
        if self.editors.nothing_to_save(&path, cx) && (open || self.editors.looked.get(&path) != crate::ui::viewer::stamp(&path).as_ref()) { self.editors.looked.remove(&path); self.reload_clean(cx); return }
        if !open && !remote && self.editors.asks(&path) { self.flash("The file changed on disk: choose which version to keep", cx); self.redraw(CENTER, cx); return }
        match if open { self.editors.write_over(&path, cx) } else { self.editors.save(&path, cx) } { Ok(()) => { self.saved_file(&path, true, cx); self.refresh_git(); self.flash(if remote { "Saving on the other machine…" } else { "Saved" }, cx); } Err(e) => { self.flash(&if self.editors.unsaved.contains_key(&path) { not_saved(&path, &e) } else { e }, cx); self.redraw(CENTER, cx); } }
    }
    /// (0.18.1) What every way of closing a file does first (its tab, its project, a window): its edits are saved. Why it
    /// must stay open: a question is open about it, or it could not be saved.
    pub fn file_saved(&mut self, path: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let remote = crate::core::remote::is_remote(path);
        // a question is open about this file (it changed on the other machine): closing would lose the user's text
        if (self.editors.changed.contains(path) || self.remote.refused.contains_key(path)) && remote { return Err("Choose which version to keep first: Load Their Version, Keep Mine or Discard Mine".into()) }
        // its text waits for its tab to be shown (a save that was refused, a file renamed): that is what is not saved
        if !self.editors.docs.contains_key(path) && self.editors.carry.contains_key(path) {
            if remote { return Err(not_saved(path, self.editors.unsaved.get(path).map_or("look at it first", |x| x))) }
            return self.editors.save_carried(path).map_err(|e| not_saved(path, &e))
        }
        if !self.editors.is_dirty(path, cx) { return Ok(()) }
        // (the other machine could not write it: the bar's Try Again or Discard Changes first)
        if let Some(why) = self.editors.unsaved.get(path).filter(|_| remote) { return Err(not_saved(path, why)) }
        self.editors.save(path, cx).map_err(|e| { self.redraw(CENTER, cx); if e == editor::ASKED { e } else { not_saved(path, &e) } })
    }
    /// The bar's "Try Again" over a file that could not be saved.
    pub fn save_again(&mut self, path: &str, cx: &mut Context<Self>) {
        if crate::core::remote::is_remote(path) { self.editors.unsaved.remove(path); }
        match self.editors.save(path, cx) { Ok(()) => { self.saved_file(path, false, cx); self.refresh_git(); } Err(e) => self.flash(&not_saved(path, &e), cx) }
        self.redraw(CENTER, cx);
    }
    /// A file has its new text on its machine (one of another machine: when that machine said so): the engines that read it there are told.
    pub fn file_written(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(root) = self.saved.projects.iter().map(|p| &p.root).filter(|r| path.starts_with(&format!("{}/", r.trim_end_matches('/')))).max_by_key(|r| r.len()).cloned().or_else(|| self.project().map(|p| p.root.clone())) else { return };
        // (the engine of the file's own folder, and the ones beside it)
        if crate::core::lsp::lang_info(path).is_none() { return } for s in self.lsp.having(&root, path) { s.saved(path); }
        self.go_lint(&root, path, cx);
    }
    /// After a file is written: tell its language server, and reformat it when "Reformat on save" is on (an explicit ⌘S).
    pub fn saved_file(&mut self, path: &str, explicit: bool, cx: &mut Context<Self>) {
        // (Review reads the changes again; a file of another machine: when it is written there)
        if !crate::core::remote::is_remote(path) { self.review_nonce += 1; self.file_written(path, cx); }
        // (0.9.1) imports organized first when Settings → Editor says so (then reformatted: ui/runui.rs)
        // and a file Tern has no formatter for (Go, C, Java…) is formatted by its language helper and saved again
        if self.editors.is_large(path) { self.web_on_save(cx); return } // (its text is only text: no formatter reads it at every save)
        if explicit && crate::ui::runui::after_save_here(path, self.saved.settings.organize_imports_on_save, self.saved.settings.format_on_save) { self.runx.organize.push(path.to_string()); }
        else if explicit && self.saved.settings.format_on_save { self.reformat_saved(path.to_string(), cx); }
        self.web_on_save(cx);
    }
    pub fn refresh_git(&mut self) {
        // (0.9.1) the editor's change bars are compared with HEAD again
        self.gx_git_changed();
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        if crate::core::remote::is_remote(&root) { crate::core::remote::git_async(&root); return }
        self.tree.git_due.insert(root);
    }
    /// ⌥-click on a tab's ×: close all the other tabs.
    pub fn close_other_tabs(&mut self, keep: &str, cx: &mut Context<Self>) {
        let others: Vec<String> = self.project().map(|p| p.tabs.iter().map(|t| t.path.clone()).filter(|t| t != keep).collect()).unwrap_or_default();
        for o in others { self.close_tab(&o, cx); }
        if let Some(p) = self.project_mut() { p.active = Some(keep.to_string()); }
        cx.notify();
    }
    /// What every tab close does first (the ✕ of a tab in any group of a split, ⌘W, Close Others): false when the tab
    /// must stay open; otherwise its unsaved text is saved.
    pub fn tab_close_ok(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        if let Err(why) = self.file_saved(path, cx) {
            // (shown: the bar over it has the choice)
            if let Some(p) = self.project_mut() { if p.tabs.iter().any(|t| t.path == path) { p.active = Some(path.to_string()); } }
            self.flash(&why, cx); cx.notify(); return false
        }
        if self.editors.views.contains_key(path) && !self.editx_held(path) { crate::ui::viewer::forget_picture(path, cx); }
        if !self.editx_held(path) { self.md_forget(path, cx); }
        true
    }
    pub fn close_tab(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.tab_close_ok(path, cx) { return }
        // (0.9.1) kept for Reopen Closed Tab; a file another group of the split shows keeps its editor
        self.editx_closed(path, cx);
        if !self.editx_held(path) { self.editors.close(path); }
        if let Some(p) = self.project_mut() {
            let i = p.tabs.iter().position(|t| t.path == path);
            p.tabs.retain(|t| t.path != path);
            if p.active.as_deref() == Some(path) { p.active = i.and_then(|i| p.tabs.get(i.min(p.tabs.len().saturating_sub(1)))).map(|t| t.path.clone()); }
        }
        self.persist(); cx.notify();
    }
    pub fn theme(&self) -> Theme { if self.light() { Theme::light() } else { Theme::dark() } }
    /// (0.11.1) Light now: chosen, or "System" while the device's appearance is light.
    pub fn light(&self) -> bool { self.saved.settings.theme == "light" || (self.saved.settings.theme == "system" && self.sys_light) }
    pub fn project(&self) -> Option<&Project> { let id = self.saved.active_id.as_ref()?; self.saved.projects.iter().find(|p| &p.id == id) }
    pub fn persist(&mut self) { self.chat.dirty = true; }
    /// Everything to disk now (Tern quits, or is replaced by a new version).
    pub fn save_now(&mut self) {
        self.chat.dirty = false; self.chat.typed.clear(); let (n, s) = self.snapshot();
        // (every message box: what a save still waiting in the background has would go with it)
        let mut all: Vec<(String, String)> = self.chat.drafts.iter().filter(|x| !self.panes_ui.contains_key(x.0)).map(|(k, v)| (k.clone(), v.clone())).collect(); all.extend(self.panes_ui.keys().map(|k| (k.clone(), self.box_text(k))));
        self.saver.lock().unwrap_or_else(|e| e.into_inner()).save_at(n, Some(s), all);
    }
    /// The state to save, numbered: one still waiting in the background is never written over a newer one (at quit).
    pub fn snapshot(&mut self) -> (u64, store::Saved) { self.snaps += 1; (self.snaps, crate::ui::chat::logic::slim_saved(&self.saved)) }
    /// The red X: quit Tern, after asking (what is still going on is said: Claude working, database changes not committed).
    /// (0.12.0) asked in the main window (in front), whichever Tern window had the keyboard
    pub fn ask_quit(&mut self, cx: &mut Context<Self>) { self.save_before_quit(cx); self.quit_ask = true; self.ctx_leave(false); self.wins.layer = crate::ui::wins::MAIN; self.win_front(crate::ui::wins::MAIN, cx); self.wins.layer = crate::ui::wins::MAIN; cx.notify(); }
    /// Quitting saves the files first (with Auto-save). True: some are not saved.
    pub fn save_before_quit(&mut self, cx: &mut Context<Self>) -> bool { if self.saved.settings.auto_save { self.save_open(cx); } !self.editors.dirty_here(cx).is_empty() }
    fn quit_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.quit_ask { return None }
        // sessions on another machine go on there when Tern quits
        let working: usize = self.saved.projects.iter().map(|p| p.sessions.iter().filter(|s| s.convo.status == crate::core::session::Status::Working && !crate::core::remote::is_remote(&crate::ui::chat::logic::cwd_of(p, Some(s)))).count()).sum();
        let pending = self.db_pending();
        let mut lines = vec![];
        if working > 0 { lines.push(format!("Claude is working in {working} session{}: it stops, and you can continue later.", if working == 1 { "" } else { "s" })); }
        if pending > 0 { lines.push(format!("{pending} database change{} not committed: rolled back.", if pending == 1 { " is" } else { "s are" })); }
        let remote = self.remote_unsaved(cx);
        if remote > 0 { lines.push(format!("{remote} file{} not saved on the other machine yet: {} lost if you quit now.", if remote == 1 { " is" } else { "s are" }, if remote == 1 { "it is" } else { "they are" })); }
        // (0.11.0) codespaces keep running after Tern quits, until GitHub's idle stop
        let cs = self.running_codespaces();
        if !cs.is_empty() { lines.push(format!("{} keep{} running on GitHub (billed by the hour) until {} idle stop.", cs.join(", "), if cs.len() == 1 { "s" } else { "" }, if cs.len() == 1 { "its" } else { "their" })); }
        let here = self.editors.dirty_here(cx);
        if let [one] = here.as_slice() { lines.push(format!("{}: its changes are lost if you quit now.", match self.editors.unsaved.get(one) { Some(why) => not_saved(one, why), None => format!("{} is not saved", name_of(one)) })); }
        else if !here.is_empty() { lines.push(format!("{} files are not saved: their changes are lost if you quit now.", here.len())); }
        if lines.is_empty() { lines.push("Your sessions, files and layout are kept for next time.".into()); }
        let danger = working > 0 || pending > 0 || remote > 0 || !here.is_empty();
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().key_context("Overlay")
            .child(div().w(px(420.)).max_w(gpui_kit::relative(0.9)).p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(if danger { t.red } else { t.bd2 }).shadow_lg().flex().flex_col().gap(px(10.))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child("Quit Tern?"))
                .children(lines.into_iter().map(|l| div().text_size(px(13.)).text_color(t.mu).child(l)))
                .child(div().flex().justify_end().gap(px(8.)).pt(px(4.))
                    .child(div().id("quit-cancel").relative().child(probe("quit-cancel")).child(ghost(t).child("Cancel")).on_click(cx.listener(|w, _, _, cx| { w.quit_ask = false; w.redraw(OVER, cx); })))
                    .child(div().id("quit-yes").relative().child(probe("quit-yes")).child(div().h(px(28.)).px(px(14.)).flex().items_center().rounded(px(8.)).cursor_pointer().bg(if danger { t.red } else { t.clay }).text_color(gpui_kit::white()).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Quit"))
                        .on_click(cx.listener(|w, _, _, cx| { w.quit_ask = false; w.db.quit_ok = true; cx.quit(); })))))
            .into_any_element())
    }

    pub(crate) fn title_bar(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let active = self.saved.active_id.clone();
        // (0.13.0) this window's projects: a project in a project window shows there only
        let gw = self.wins.cur_id();
        let mine = self.win_projects();
        // (0.14.1) the only project tab of a window is a window drag area: dragging it moves the window (never leaves
        // an empty window behind); with more, a tab drag (reorder, out to a project window, onto another window)
        let only = mine.len() == 1;
        let hint = self.wins.hint_at(gw, "project"); let n = mine.len();
        let tabs = mine.iter().filter_map(|id| self.saved.projects.iter().find(|p| &p.id == id)).enumerate().map(|(i, p)| {
            let on = Some(&p.id) == active.as_ref(); let id = p.id.clone(); let close = p.id.clone();
            let piece = crate::core::store::Piece { kind: "project".into(), id: p.id.clone(), pid: p.id.clone() };
            let ren = self.proj_rename.as_ref().filter(|(r, _)| *r == p.id).map(|(_, i)| i.clone()); let menu = p.id.clone();
            let tab = div().id(SharedString::from(format!("ptab-{}", p.id))).relative().child(probe(format!("ptab-{}", p.id))).h(px(32.))
                .when(hint == Some(i), |d| d.border_l_2().border_color(t.clay)).when(hint == Some(n) && i + 1 == n, |d| d.border_r_2().border_color(t.clay)).px(px(12.)).rounded(px(10.)).flex().items_center().gap(px(8.))
                .text_size(px(14.)).font_weight(FontWeight::MEDIUM).border_1()
                .when(on, |d| d.bg(t.island2).border_color(t.bd2).text_color(t.tx)).when(!on, |d| d.border_color(gpui_kit::transparent_black()).text_color(t.mu).hover(|s| s.bg(t.hover)))
                .child(div().size(px(8.)).rounded(px(4.)).bg(hex(&p.color)))
                // a project on another Mac: a globe, colored by its connection
                .when_some(self.remote_badge(&p.root, t), |d, (c, _)| d.child(icon("globe", 13., c)))
                .when(ren.is_none(), |d| d.child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(p.name.clone())))
                // (0.9.6, 0.9.9) its network goes through a machine: said on the tab (red when that machine is offline); a tap opens Network…
                .when_some(self.net_label(p).filter(|_| ren.is_none()), |d, (label, off)| { let pn = p.id.clone();
                    d.child(div().id(SharedString::from(format!("pnet-{}", p.id))).relative().child(probe(format!("pnet-{}", p.id))).on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).cursor_pointer().flex().items_center().gap(px(3.)).text_size(px(11.5)).text_color(if off { t.red } else { t.fa }).child(icon("globe", 11., if off { t.red } else { t.fa })).child(label)
                        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if off { "This project's network goes through this machine, which is offline: tap to choose" } else { "This project's network goes through this machine: tap to change" }).build(window, cx))
                        .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.open_net_dlg(&pn, cx); }))) })
                .when_some(ren.clone(), |d, inp| d.child(div().w(px(160.)).child(gpui_component::Sizable::xsmall(gpui_component::input::Input::new(&inp)).appearance(false))))
                .when(on && ren.is_none(), |d| { let m2 = p.id.clone(); d.child(div().id(SharedString::from(format!("pmenu-{}", p.id))).relative().child(probe(format!("pmenu-{}", p.id))).on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).opacity(0.6).rounded(px(5.)).px(px(2.)).hover(|s| s.opacity(1.).bg(t.bd2)).text_color(t.mu).child("⋯")
                    .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); w.chat.sess_menu = None; w.proj_menu = Some((m2.clone(), e.position())); w.redraw(OVER, cx); }))) })
                .when(on, |d| d.child(div().id(SharedString::from(format!("pclose-{close}"))).relative().child(probe(format!("pclose-{close}"))).opacity(0.5).rounded(px(5.)).hover(|s| s.opacity(1.).bg(t.bd2))
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(icon("x", 12., t.mu)).on_click(cx.listener(move |w, _, _, cx| { w.project_close(&close, cx); cx.notify(); }))))
                // a double-click renames the tab in place; a right-click: Rename…, Use the folder's name, Close
                .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| { if w.proj_rename.as_ref().is_some_and(|(r, _)| *r == id) { return } let _ = (e, window); w.switch_project(&id); cx.notify(); }))
                .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.chat.sess_menu = None; w.proj_menu = Some((menu.clone(), e.position)); w.redraw(OVER, cx); }));
            // (0.13.0) out of the bar it becomes a project window of its own; onto another window's project tabs it joins them
            // (renaming it: a drag selects its text, never moves the window)
            let key = crate::ui::wins::main_key("project", &p.id);
            let tab = if only && ren.is_none() { self.tab_area(tab, gw, piece, cx) } else { tab.on_drag(crate::ui::chat::TabDrag::tab(piece, "project", p.name.clone()), |d, grab, window, cx| crate::ui::wins::ghost(d, grab, window, cx)) };
            // its full name and (0.10.0) where it is, in short: "~/Projects/shop", or "Office server: /home/me/api"
            let tip = ren.is_none().then(|| SharedString::from(format!("{}\n{}", p.name, self.root_words(&p.root))));
            self.bar_tab(tab, gw, "project", key, ("project", &p.id), tip, cx)
        }).collect::<Vec<_>>();
        let shown = mine.iter().position(|x| Some(x) == active.as_ref());
        // (0.14.1) the bar's empty parts move the window (Tern owns its title bar: `drag_area`)
        div().h(px(48.)).flex_none().flex().items_center().gap(px(14.)).pr(px(14.))
            .child(self.drag_area(div().id("tbar-lead").w(px(72.)).h_full().flex_none(), gw, cx))
            // Tern open a second time: say which window this is (each has its own projects)
            .when(!crate::core::instance::is_main(), |d| d.child(div().px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).bg(t.chip).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.mu).child(format!("Window {}", crate::core::instance::n()))))
            // (0.15.0) the one tab bar: the "+" and the globe stay at its end however many projects are open
            .child(self.tab_bar(gw, "project", "ptabs", shown, tabs, vec![
                iconbtn(t).id("open-folder").relative().child(probe("open-folder")).hover(|s| s.bg(t.hover)).child(icon("plus", 16., t.mu)).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Open Folder…").build(window, cx)).on_click(cx.listener(|w, _, window, cx| w.open_folder(window, cx))).into_any_element(),
                // the globe: your Macs (menu), or Connect to a Mac
                div().relative().child(iconbtn(t).id("connect-mac").relative().child(probe("connect-mac")).hover(|s| s.bg(t.hover)).child(icon("globe", 15., t.mu)).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Machines").build(window, cx)).on_click(cx.listener(|w, e: &gpui_kit::ClickEvent, window, cx| { if w.saved.settings.remote_macs.is_empty() { w.open_remote(window, cx); } else { w.remote.menu = !w.remote.menu; if w.remote.menu { w.remote_read_loads(cx); } w.remote.menu_at = Some(e.position()); w.redraw(OVER, cx); } }))).into_any_element()], false))
            .child(self.drag_area(div().id("tbar-rest").flex_1().min_w(px(24.)).h_full(), gw, cx))
            .child(iconbtn(t).id("run").hover(|s| s.bg(t.hover)).child(icon("play", 15., t.green)).on_click(cx.listener(|w, _, window, cx| w.open_overlay("run", window, cx))))
            .child(div().id("search-pill").flex_none().h(px(32.)).w(px(280.)).rounded(px(10.)).bg(t.island).border_1().border_color(t.bd).text_color(t.mu)
                .flex().items_center().gap(px(8.)).pl(px(12.)).pr(px(8.)).text_size(px(14.))
                .child(icon("search", 15., t.mu)).child(div().flex_1().min_w_0().child("Search everywhere")).child(kbd(t, &self.search_keys_label())).on_click(cx.listener(|w, _, window, cx| w.open_overlay("search", window, cx))))
            .into_any_element()
    }

    /// (0.17.1) The rail's views (Project files, Review, Agents, Docker, Web, Databases) are one group: at most one is on. The tree is on only while the middle is the editor: whatever way another view
    /// came (a click, a key, Claude, a tab brought back), each frame switches the tree off for good (`wins_full_frame`),
    /// so its button is never lit behind another view and it comes back only when asked for.
    pub fn rail_one_view(&mut self) { if self.center != Center::Editor && self.saved.show_tree && self.project().is_some() { self.saved.show_tree = false; self.persist(); } }
    /// A view's button or key: shows it in place of the one that is on; again: hides it.
    pub fn toggle_view(&mut self, c: Center, cx: &mut Context<Self>) {
        if self.center == c { self.center = Center::Editor; } else { self.center = c; if c == Center::Docker { self.dk_refresh(true); } if c == Center::Review { self.review_ahead(cx); } }
        cx.notify();
    }
    /// Project files' button, ⌘1: the same (from a window of tabs: in the whole window it belongs to).
    pub fn toggle_tree(&mut self, cx: &mut Context<Self>) {
        let win = self.full_of(self.wins.cur_id());
        self.in_ctx(win, |w| { let on = w.saved.show_tree && w.center == Center::Editor; if on { w.saved.show_tree = false; } else { w.show_tree(); } w.persist(); });
        cx.notify();
    }
    /// The file tree is shown, in place of the view that is on.
    pub fn tree_shown(&self) -> bool { self.saved.show_tree && self.center == Center::Editor }
    pub fn show_tree(&mut self) { self.center = Center::Editor; self.saved.show_tree = true; }

    /// Hide the open files and give Claude the middle, or bring them back.
    pub fn toggle_files(&mut self, cx: &mut Context<Self>) {
        let shown = !(self.show_claude && self.saved.layout.claude_max) && self.center == Center::Editor;
        if shown { self.saved.layout.claude_max = true; self.show_claude = true; } else { self.saved.layout.claude_max = false; self.center = Center::Editor; }
        self.chat.dirty = true; self.persist(); cx.notify();
    }
    pub(crate) fn rail(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let gw = self.wins.cur_id();
        let btn = |id: &'static str, on: bool| div().id(id).cursor_pointer().size(px(36.)).rounded(px(10.)).flex().items_center().justify_center().when(on, |d| d.bg(t.island2).relative().child(probe(format!("lit-{id}"))));
        let tree_on = self.saved.show_tree; let rev_on = self.center == Center::Review;
        let n_changed = self.project().map(|p| p.git.len()).unwrap_or(0);
        let term_on = self.show_term && self.proj_terms().next().is_some();
        let files_btn = self.saved.layout.claude_dock == "side" && self.project().is_some_and(|p| !p.tabs.is_empty());
        let files_on = !(self.show_claude && self.saved.layout.claude_max) && self.center == Center::Editor;
        div().w(px(44.)).mr(px(8.)).flex_none().flex().flex_col().gap(px(4.)).items_center().pt(px(6.)).relative().child(self.wins.geo(gw, "bar:view".into()))
            .child(btn("rail-project", tree_on).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Project files (⌘1)").build(window, cx)).relative().child(probe("rail-project")).child(icon("folder", 18., if tree_on { t.blue } else { t.mu })).on_click(cx.listener(|w, _, _, cx| w.toggle_tree(cx))))
            // the open files: hide them all to give Claude the middle, and bring them back (opening a file does too)
            .when(files_btn, |d| d.child(btn("rail-files", files_on).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Files").build(window, cx)).child(probe("rail-files")).relative().child(icon("files", 18., if files_on { t.blue } else { t.mu })).on_click(cx.listener(|w, _, _, cx| w.toggle_files(cx)))))
            // Review, with how many files of this project are changed (a quiet badge instead of a card in the chat)
            .child(self.rail_tab(self.rail_piece(btn("rail-review", rev_on), "review", cx).relative().child(probe("rail-review")).child(icon("diff", 18., if rev_on { t.blue } else { t.mu }))
                .when(n_changed > 0, |d| d.child(div().absolute().top(px(2.)).right(px(1.)).min_w(px(16.)).h(px(16.)).px(px(4.)).rounded(px(8.)).bg(t.clay).text_color(t.on_clay).text_size(px(10.)).font_weight(FontWeight::BOLD).flex().items_center().justify_center()
                    .child(probe("rail-review-n")).child(if n_changed > 99 { "99+".to_string() } else { n_changed.to_string() })))
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if n_changed > 0 { format!("Review · {n_changed} changed file{}", if n_changed == 1 { "" } else { "s" }) } else { "Review".to_string() }).build(window, cx)).on_click(cx.listener(|w, _, _, cx| w.toggle_view(Center::Review, cx))), "review", cx))
            // Database: connections, tables, SQL consoles
            // the database tabs: hide them to give Claude (or the terminal) the middle, and bring them back
            .when(self.center == Center::Database && !self.db_visible().is_empty(), |d| { let on = !self.db.hide_tabs; d.child(btn("rail-dbtabs", on).relative().child(probe("rail-dbtabs")).child(icon("files", 18., if on { t.blue } else { t.mu }))
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if on { "Hide the database tabs" } else { "Show the database tabs" }).build(window, cx))
                .on_click(cx.listener(|w, _, _, cx| { w.db.hide_tabs = !w.db.hide_tabs; cx.notify(); }))) })
            // Agents: its number is what needs you, here and on the machines (their last lists)
            .child({ let needs = self.needs_count(); let on = self.center == Center::Agents;
                self.rail_tab(self.rail_piece(btn("rail-agents", on), "agents", cx).relative().child(probe("rail-agents")).child(icon("spark", 18., if on { t.blue } else { t.mu }))
                    .when(needs > 0, |d| d.child(div().absolute().top(px(2.)).right(px(1.)).min_w(px(16.)).h(px(16.)).px(px(4.)).rounded(px(8.)).bg(t.amber).text_color(t.on_clay).text_size(px(10.)).font_weight(FontWeight::BOLD).flex().items_center().justify_center().child(needs.to_string())))
                    .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if needs > 0 { format!("Agents · {needs} need{} you", if needs == 1 { "s" } else { "" }) } else { "Agents".to_string() }).build(window, cx))
                    // a second click hides it again, as every other view's button does
                    .on_click(cx.listener(|w, _, _, cx| w.toggle_view(Center::Agents, cx))), "agents", cx) })
            // Docker: this Mac, the other Mac, servers
            .child(self.rail_tab(self.rail_piece(btn("rail-docker", self.center == Center::Docker), "docker", cx).relative().child(probe("rail-docker")).child(icon("box", 18., if self.center == Center::Docker { t.blue } else { t.mu })).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Docker").build(window, cx)).on_click(cx.listener(|w, _, _, cx| w.toggle_view(Center::Docker, cx))), "docker", cx))
            // Web: bookmarks and pages
            .child(self.rail_tab(self.rail_piece(btn("rail-web", self.center == Center::Web), "web", cx).relative().child(probe("rail-web")).child(icon("web", 18., if self.center == Center::Web { t.blue } else { t.mu })).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Web").build(window, cx)).on_click(cx.listener(|w, _, _, cx| w.toggle_view(Center::Web, cx))), "web", cx))
            .when(self.center == Center::Web && !self.web_visible().is_empty(), |d| { let on = !self.web.hide_tabs; d.child(btn("rail-webtabs", on).relative().child(probe("rail-webtabs")).child(icon("files", 18., if on { t.blue } else { t.mu }))
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if on { "Hide the pages" } else { "Show the pages" }).build(window, cx))
                .on_click(cx.listener(|w, _, _, cx| { w.web.hide_tabs = !w.web.hide_tabs; cx.notify(); }))) })
            .child(self.rail_tab(self.rail_piece(btn("rail-db", self.center == Center::Database), "database", cx).relative().child(probe("rail-db")).child(icon("database", 18., if self.center == Center::Database { t.blue } else { t.mu })).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Databases").build(window, cx)).on_click(cx.listener(|w, _, _, cx| w.toggle_view(Center::Database, cx))), "database", cx))
            .child(btn("rail-claude", self.show_claude).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Claude (⌘2)").build(window, cx)).child(claude_mark(20., (!self.show_claude).then_some(t.mu))).on_click(cx.listener(|w, _, _, cx| { w.show_claude = !w.show_claude; cx.notify(); })))
            .child(self.rail_tab(self.rail_piece(self.debug_rail_btn(t, cx), "debug", cx), "debug", cx))
            .child(btn("rail-term", term_on).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Terminal").build(window, cx)).child(icon("term", 18., if term_on { t.blue } else { t.mu })).on_click(cx.listener(move |w, _, _, cx| { if term_on { w.show_term = false; } else if w.proj_terms().next().is_none() { w.open_term(cx); } else { w.show_term = true; } cx.notify(); })))
            .child(div().flex_1())
            .child(btn("rail-settings", false).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Settings (⌘,)").build(window, cx)).child(icon("gear", 18., t.mu)).on_click(cx.listener(|w, _, window, cx| w.open_overlay("settings", window, cx))))
            .into_any_element()
    }

    pub(crate) fn status(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = self.project();
        let working = p.map(|p| p.sessions.iter().filter(|s| s.convo.status == crate::core::session::Status::Working).count()).unwrap_or(0);
        let here = |x: &&crate::ui::terminal::TermTab| !crate::ui::projclose::is_put_away(&x.proj); let running = self.terms.iter().filter(here).filter(|x| x.run == Some(crate::ui::terminal::RunState::Running)).count();
        let queued = self.terms.iter().filter(here).filter(|x| x.run == Some(crate::ui::terminal::RunState::Queued)).count();
        let active = p.and_then(|p| p.active.clone());
        let li = active.as_deref().and_then(crate::core::lsp::lang_info);
        let ls = p.zip(li.as_ref()).and_then(|(p, li)| self.lsp_status.get(&self.lsp.key_of(&p.root, li.group, p.active.as_deref().unwrap_or(""))).cloned());
        let lkey = p.zip(li.as_ref()).map(|(p, li)| self.lsp.key_of(&p.root, li.group, p.active.as_deref().unwrap_or("")));
        let (line, col) = active.as_ref().and_then(|a| self.editors.docs.get(a)).map(|d| { let st = d.state.read(cx); let pos = st.cursor_position(); (pos.line + 1, pos.character + 1) }).unwrap_or((1, 1));
        let big = active.as_deref().and_then(|a| self.big(a)); let large = if big.is_some() { Some("Read only") } else { active.as_deref().filter(|a| self.editors.is_large(a)).map(|_| "Large file") };
        // a picture or card has no line, column or encoding to show
        let lang = active.as_deref().filter(|a| !self.editors.views.contains_key(*a)).map(|a| crate::core::fsx::language_of(a).1);
        let awake = self.awake_on();
        div().h(px(30.)).flex_none().flex().items_center().gap(px(18.)).px(px(16.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(t.mu)
            // kept awake: a click lets it sleep again (unless remote access keeps it awake)
            .children(self.remote_guests_chip(t, cx))
            // ☕: keep this Mac awake, on or off with one click
            .child(div().id("awake").relative().child(probe("awake")).cursor_pointer().flex().items_center().gap(px(5.)).px(px(6.)).h(px(22.)).rounded(px(6.)).when(awake, |d| d.bg(t.amber_soft).text_color(t.amber)).when(!awake, |d| d.text_color(t.fa)).hover(|s| s.text_color(t.tx))
                .child("☕").when(awake, |d| d.child(if self.remote.awake_auto { "Awake · connected" } else { "Awake" }))
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if awake { "Kept awake while Tern is open. Click to let it sleep." } else { "Keep awake while Tern is open" }).build(window, cx))
                .on_click(cx.listener(|w, _, _, cx| w.toggle_awake(cx))))
            .when_some(p.and_then(|p| p.branch.clone()), |d, b| d.child(div().flex().items_center().gap(px(6.)).child(icon("branch", 13., t.mu)).child(b)))
            .when_some(p, |d, p| d.child(if p.git.is_empty() { "clean".to_string() } else { format!("{} changed", p.git.len()) }))
            .when(working > 0, |d| d.child(div().flex().items_center().gap(px(6.)).text_color(t.clay).child(pulse(t.clay)).child(format!("{working} Claude working"))))
            .when(self.mem_used_pct > 0, |d| d.child(div().text_color(if self.mem_used_pct > 92 { t.red } else if self.mem_used_pct > 80 { t.amber } else { t.mu }).child(format!("RAM {}%", self.mem_used_pct))))
            .when(running > 0 || queued > 0, |d| d.child(div().id("st-runs").flex().items_center().gap(px(6.)).text_color(t.clay).child(spin(12., t.clay)).child(match (running, queued) { (r, 0) => format!("{r} running"), (0, q) => format!("{q} queued"), (r, q) => format!("{r} running · {q} queued") }).on_click(cx.listener(|w, _, _, cx| { w.show_term = true; cx.notify(); }))))
            // the file's language helper (its state; a tap: the helpers' menu with memory and Stop) and the problems
            .children(self.inst_chip(t, cx))
            .children(self.lsp_chip(t, li.as_ref(), ls.as_ref().map(|x| x.1.clone()), lkey.clone(), cx))
            .children(self.problems_chip(t, cx))
            // (0.9.1) the current line's blame while Annotate is on (a tap: its commit)
            .children(self.gx_status_chip(t, cx))
            // (0.9.1) the project's runtimes ("JDK 21 · Node 20"); a tap: Settings → Runtimes
            .children(self.runtimes_chip(t, cx))
            .children(self.debug_chip(t, cx))
            .children(self.update_chip(t, cx))
            .child(div().flex_1())
            // (0.18.2) a file over 5 MB says what it is
            .when_some(large, |d, l| d.child(div().relative().child(probe("st-large")).child(l)))
            .when_some(big.and_then(|b| b.borrow().place), |d, (l, c)| d.child(format!("Ln {l}, Col {c}")))
            .when_some(lang, |d, l| d.child(format!("Ln {line}, Col {col}")).child("UTF-8").child(l))
            .when_some(self.toast.clone().filter(|_| self.wins.layer == crate::ui::wins::MAIN || self.wins.get(self.wins.layer).is_none()), |d, x| d.child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.green).child(x)))
            .when(self.toast.is_some(), |d| d.children(match &self.toast_undo { Some(Undo::Downloaded(p)) => self.download_toast_buttons(t, p, cx), _ => vec![] }))
            .when(self.toast.is_some() && self.toast_undo.as_ref().is_some_and(|u| !matches!(u, Undo::Downloaded(_))), |d| d.child(div().id("toast-undo").relative().child(probe("toast-undo")).cursor_pointer().px(px(8.)).h(px(20.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_size(px(12.)).child(if self.toast_undo == Some(Undo::Renaming) { "Cancel" } else { "Undo" })
                .on_click(cx.listener(|w, _, window, cx| { w.toast = None; match w.toast_undo.take() {
                    Some(Undo::Trash) => w.files_undo(cx),
                    Some(Undo::Restore(path, text, left)) => { match if std::fs::read_to_string(&path).is_ok_and(|t| t == left) { crate::core::fsx::write_file(&path, &text) } else { Err("The file changed since: not put back".into()) } { Ok(()) => { w.refresh_git(); w.reload_clean(cx); w.review_nonce += 1; w.flash("Put back", cx); } Err(e) => w.flash(&e, cx) } }
                    Some(Undo::Draft(sid, text)) => { w.set_text(&sid, &text, window, cx); }
                    Some(Undo::Replace(root, token)) => w.find_undo(root, token, window, cx),
                    Some(Undo::Edit { root, token, open }) => w.edit_undo(root, token, open, window, cx),
                    Some(Undo::Renaming) => { w.rename_drop(cx); }
                    Some(Undo::Downloaded(_)) | None => {}
                } }))))
            .into_any_element()
    }

    /// No project open: the welcome (Open a folder, the recent projects), or a machine's Docker chosen from the globe;
    /// a terminal on a machine opened from the globe sits below (0.13.0: a machine is used with no project of it open).
    fn welcome(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let docker = self.center == Center::Docker;
        let show_term = self.show_term && self.proj_terms().next().is_some();
        let mid: AnyElement = if docker {
            let back = div().id("welcome-back").relative().child(probe("welcome-back")).cursor_pointer().flex_none().h(px(30.)).px(px(10.)).flex().items_center().gap(px(6.)).rounded(px(8.)).text_size(px(13.)).text_color(t.mu).hover(|s| s.bg(t.hover)).child("← Welcome")
                .on_click(cx.listener(|w, _, _, cx| { w.center = Center::Editor; cx.notify(); }));
            let win = self.wins.cur_id(); let panel = self.part(win, Part::Side, cx); let view = self.part(win, Part::Center, cx);
            div().flex_1().min_h_0().flex().flex_col().px(px(8.)).child(div().flex_none().pb(px(6.)).flex().child(back))
                .child(div().flex_1().min_h_0().flex().child(div().w(px(self.saved.layout.db)).flex_none().flex().child(panel)).child(self.resizer(t, "db", true, cx)).child(view)).into_any_element()
        } else {
            let recent = self.welcome_recent(t, cx);
            div().id("welcome").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().items_center().child(div().flex_none().w_full().pt(px(60.)).pb(px(40.)).flex().flex_col().items_center().text_color(t.mu)
                .child(claude_mark(84., None))
                .child(div().text_size(px(44.)).font_weight(FontWeight::BOLD).text_color(t.tx).child("Tern"))
                .child(div().my(px(14.)).child("A light IDE built around Claude Code: you and your agents, in one place."))
                .child(primary(t).id("open-folder-big").relative().child(probe("open-folder-big")).h(px(40.)).px(px(22.)).text_size(px(14.)).rounded(px(12.)).child("Open a folder").on_click(cx.listener(|w, _, window, cx| w.open_folder(window, cx))))
                .children(recent)).into_any_element()
        };
        let mut col = div().flex_1().min_h_0().flex().flex_col().child(mid);
        if show_term { let win = self.wins.cur_id(); let tm = self.part(win, Part::Term, cx); col = col.child(self.resizer(t, "term", false, cx)).child(div().h(px(self.saved.layout.term)).flex_none().flex().px(px(8.)).child(tm)); }
        col.into_any_element()
    }

    pub(crate) fn tree_panel(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.project() else { return div().into_any_element() };
        let rows = self.files_rows();
        let header = div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(14.)).border_b_1().border_color(t.bd).font_weight(FontWeight::SEMIBOLD)
            .child(div().size(px(8.)).rounded(px(4.)).bg(hex(&p.color))).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(p.name.clone())).child(div().flex_1())
            // the branch gives way too in a narrow tree (its end cut, the whole name in the tooltip)
            .when_some(p.branch.clone(), |d, b| d.child(div().min_w_0().flex_shrink(1.).flex().items_center().gap(px(5.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(t.mu).child(icon("branch", 12., t.mu)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(b))))
            // touch: Select (each tap adds or removes a file, as ⌘-click), and the project's own menu (New File…, Add Files…)
            // (Select Several is in the ⋯ menu; while it is on, Done ends it)
            .when(self.files.multi, |d| d.child(div().id("tree-multi").relative().child(probe("tree-multi")).flex_none().px(px(6.)).h(px(22.)).flex().items_center().rounded(px(6.)).cursor_pointer().text_size(px(12.)).font_weight(FontWeight::NORMAL).bg(t.sel_soft).text_color(t.tx).child("Done")
                .on_click(cx.listener(|w, _, _, cx| { w.files.multi = false; w.redraw(TREE, cx); }))))
            .child(div().id("tree-more").relative().child(probe("tree-more")).flex_none().px(px(6.)).h(px(22.)).flex().items_center().rounded(px(6.)).cursor_pointer().text_color(t.mu).hover(|s| s.bg(t.hover)).child("⋯")
                .on_click(cx.listener(|w, e: &gpui_kit::ClickEvent, _, cx| { w.files.menu = Some((vec![], e.position())); w.redraw(OVER, cx); })))
            // (0.9.3) the target: the open file in the tree (also when Always select opened file is off)
            .when(p.active.is_some(), |d| d.child(div().id("tree-locate").relative().child(probe("tree-locate")).flex_none().p(px(4.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(t.hover)).child(icon("locate", 12., t.fa))
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Select Opened File").build(window, cx))
                .on_click(cx.listener(|w, _, _, cx| { w.tree_reveal(true); w.redraw(TREE, cx); }))))
            .child(div().id("tree-reload").relative().child(probe("tree-reload")).flex_none().p(px(4.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(t.hover)).child(icon("reload", 12., t.fa))
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Reload All from Disk (⌥⌘Y) — Tern also sees changes by itself").build(window, cx))
                .on_click(cx.listener(|w, _, _, cx| { w.fs_resync(cx); w.flash("Reloaded from disk", cx); })));
        let tt = *t;
        // (0.15.0) the rows shown take what they need from the project when drawn (git's map and Claude's touched files
        // were copied whole at every frame)
        let body = gpui_kit::uniform_list("tree", rows.len(), cx.processor(move |w: &mut Workspace, range: std::ops::Range<usize>, _window, cx| {
            let rows = w.files_rows();
            let Some((active, git)) = w.project().map(|p| (p.active.clone(), p.git.clone())) else { return vec![] };
            let marks: Vec<bool> = range.clone().map(|i| rows.get(i).is_some_and(|r| w.project().is_some_and(|p| p.touched.contains(&r.path)))).collect();
            range.zip(marks).filter_map(|(i, touched)| rows.get(i).map(|r| w.files_row(&tt, r, active.as_deref() == Some(r.path.as_str()), &git, touched, cx))).collect::<Vec<_>>()
        })).track_scroll(&self.tree.scroll).flex_1().py(px(8.));
        let root = p.root.clone(); let root2 = p.root.clone();
        let body = div().id("treebody").key_context("FileTree").relative().child(probe("treebody")).track_focus(&self.tree_focus).flex_1().min_h_0().flex().flex_col().child(body)
            .on_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, window, cx| { if w.files_key(e, window, cx) { cx.stop_propagation(); } }))
            // right click on empty space: new file / folder / paste in the project
            .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(|w, e: &gpui_kit::MouseDownEvent, _, cx| { w.files.menu = Some((vec![], e.position)); w.redraw(OVER, cx); }))
            // dropped on empty space: into the project's root
            .on_drop(cx.listener(move |w, p: &gpui_kit::ExternalPaths, _, cx| { cx.stop_propagation(); let v: Vec<String> = p.paths().iter().map(|x| x.to_string_lossy().to_string()).collect(); w.files_drop(v, &root, cx); }))
            .on_drop(cx.listener(move |w, d: &crate::ui::chat::TabDrag, _, cx| { if d.kind == "tree" { cx.stop_propagation(); w.files_drag_move(d.id.split('\n').map(str::to_string).collect(), &root2, cx); } }));
        // (0.8.5) the project's packages are missing or out of date: one tap installs them (ui/pkgui.rs)
        island(t).w(px(self.saved.layout.tree)).flex_none().child(header).children(self.deps_bar(t, cx)).child(body).children(self.structure_panel(t, cx)).children(self.git_note(t, cx)).children(self.files_footer(t, cx)).into_any_element()
    }

    /// (0.15.0) The tab bar of editor group `group` (the only one when the editor is not split): every group's bar is
    /// drawn and dragged the same way (`bar_tab`, the drag of every bar): sorted in place, torn off into a window of its
    /// own, moved to another group or another window's bar. A tap shows the file there and gives that group the
    /// keyboard; ✕ closes it there (⌥ in the group with the keyboard: Close Others).
    pub(crate) fn file_tabs(&self, t: &Theme, p: &Project, group: usize, cx: &mut Context<Self>) -> AnyElement {
        let gw = self.wins.cur_id();
        let bar = crate::ui::wins::file_bar(group);
        let g = crate::core::editx::group(p, group);
        // (0.12.0) a file in a window of its own is not a tab here
        let tabs: Vec<String> = g.tabs.iter().filter(|x| !self.wins.elsewhere("file", x)).cloned().collect();
        let dirty_set: Vec<String> = tabs.iter().filter(|x| self.editors.is_dirty(x, cx)).cloned().collect();
        let order = tabs.clone(); let tt = *t;
        let hint = self.wins.hint_at(gw, &bar);
        let pid = p.id.clone();
        let on = |d: gpui_kit::Stateful<gpui_kit::Div>, path: String| -> AnyElement {
            let (p1, p2) = (path.clone(), path.clone());
            let title = path.rsplit('/').next().unwrap_or(&path).to_string();
            let i = order.iter().position(|x| *x == path).unwrap_or(0); let n = order.len();
            let (pm, pid, pid2) = (path.clone(), pid.clone(), pid.clone());
            let key = crate::ui::wins::main_key(&bar, &path);
            let d = d.on_click(cx.listener(move |w, _, window, cx| { w.editx_focus_group(group, window, cx); w.open_file(&p1, window, cx); }))
                .when(hint == Some(i), |d| d.border_l_2().border_color(tt.clay)).when(hint == Some(n) && i + 1 == n, |d| d.border_r_2().border_color(tt.clay))
                // (0.12.0) a right-click: Move Tab to New Window, Close Tab
                .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((crate::core::store::Piece { kind: "file".into(), id: pm.clone(), pid: pid.clone() }, e.position)); w.redraw(OVER, cx); }))
                // drag a file tab onto another to put it there; (0.12.0) out of the bar, into a window of its own;
                // (0.15.0) onto another group's bar, into that group
                .on_drag(crate::ui::chat::TabDrag::tab(crate::core::store::Piece { kind: "file".into(), id: p2, pid: pid2 }, &bar, title), |d, grab, window, cx| crate::ui::wins::ghost(d, grab, window, cx));
            // its full title: the path in the project
            let tip = SharedString::from(path.strip_prefix(&format!("{}/", p.root)).map(str::to_string).unwrap_or_else(|| crate::ui::opener::shown(&path)));
            self.bar_tab(d, gw, &bar, key, ("file", &path), Some(tip), cx)
        };
        let close = |d: gpui_kit::Stateful<gpui_kit::Div>, path: String| d.on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); w.group_tab_close(group, &path, e.modifiers().alt, cx); }));
        let items = editor::file_tab_items(t, &crate::ui::wins::tab_probe(group), &tabs, &self.editors.gone, g.active.as_deref(), &|x| dirty_set.iter().any(|d| d == x), &p.touched, &on, &close);
        let shown = g.active.as_ref().and_then(|a| tabs.iter().position(|x| x == a));
        div().h(px(44.)).flex_none().flex().items_center().px(px(8.)).border_b_1().border_color(t.bd)
            .child(self.tab_bar(gw, &bar, &format!("ftabs{}", group), shown, items, vec![], true)).into_any_element()
    }

    pub(crate) fn editor_area(&self, t: &Theme, p: &Project, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let group = p.editor_split.as_ref().map(|s| s.focus).unwrap_or(0);
        let mut a = island(t).flex_1()
            .when(!self.wins.own_bar_hidden(), |d| d.child(self.file_tabs(t, p, group, cx)))
            // (0.8.5) the project's packages are missing or out of date: one tap installs them (ui/pkgui.rs)
            .children(if self.saved.show_tree { None } else { self.deps_bar(t, cx) })
            // (0.18.2) a language's helper is missing: asked once (ui/installui.rs)
            .children(self.inst_bar(t, cx));
        if let Some((path, v)) = p.active.as_ref().and_then(|x| self.editors.views.get(x).map(|v| (x.clone(), v.clone()))) {
            return a.child(editor::crumbs(t, &p.root, &path)).child(self.file_view(t, &path, &v, cx)).into_any_element()
        }
        match p.active.as_ref().and_then(|x| self.editors.docs.get(x).map(|d| (x.clone(), d.state.clone()))) {
            Some((path, st)) => { let crumbs = self.crumbs_view(t, &p.root, &path, &st, cx);
                a = a.child(self.file_bar(t, &path, crumbs, cx)).children(self.disk_bar(t, &path, cx)).children(self.restart_card(t, cx)).children(self.scripts_row(t, &path, cx)).child(div().relative().flex_1().min_h_0().flex().flex_col().child(self.file_body(t, &path, &st, |w, window, cx| w.gx_wrap(t, &path, &st, editor::editor_view(&st, w.saved.settings.font_size, &path), window, cx), window, cx))); }
            None => { a = a.child(div().flex_1().flex().items_center().justify_center().text_color(t.fa)
                .child(div().flex().flex_col().items_center().child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).mb(px(8.)).child("No file open")).child("Press ⇧ ⇧ to search, or pick a file in the tree")
                    .child(ghost(t).id("open-file").relative().child(probe("open-file")).mt(px(12.)).child("Open File…").on_click(cx.listener(|w, _, window, cx| w.pick_files(window, cx)))))); }
        }
        a.into_any_element()
    }

    /// .resizer: an 8px edge between panels; drag it to resize (sizes are saved like today's layout).
    pub(crate) fn resizer(&self, t: &Theme, which: &'static str, x: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = self.resizing.is_some_and(|r| r.0 == which); let col = t.bd2;
        div().id(SharedString::from(format!("rz-{which}"))).relative().child(probe(format!("rz-{which}"))).flex_none().when(x, |d| d.w(px(8.)).h_full().cursor_col_resize()).when(!x, |d| d.h(px(8.)).w_full().cursor_row_resize())
            .flex().items_center().justify_center().group(SharedString::from(format!("rz-{which}")))
            // always a faint bar (it can be found without a mouse over it), and a grab area wider than the gap (a finger)
            .child(div().rounded(px(2.)).when(x, |d| d.w(px(2.)).h(px(40.))).when(!x, |d| d.h(px(2.)).w(px(40.))).bg(t.bd).when(on, |d| d.bg(col)).group_hover(SharedString::from(format!("rz-{which}")), move |s| s.bg(col)))
            .child(div().id(SharedString::from(format!("rz-wide-{which}"))).absolute().when(x, |d| d.top_0().bottom_0().left(px(-4.)).right(px(-4.)).cursor_col_resize()).when(!x, |d| d.left_0().right_0().top(px(-4.)).bottom(px(-4.)).cursor_row_resize())
                // (the wide area takes the press itself: a child that sticks out does not widen its parent's)
                .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| {
                    let l = &w.saved.layout; let size = match which { "tree" => l.tree, "db" => l.db, "claude" => l.claude, "structure" => l.structure_h, "term" => l.term, _ => l.claude_h };
                    w.resizing = Some((which, if x { f32::from(e.position.x) } else { f32::from(e.position.y) }, size)); cx.stop_propagation(); w.redraw(OVER, cx); })))
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| {
                let l = &w.saved.layout; let size = match which { "tree" => l.tree, "db" => l.db, "claude" => l.claude, "structure" => l.structure_h, "term" => l.term, _ => l.claude_h };
                w.resizing = Some((which, if x { f32::from(e.position.x) } else { f32::from(e.position.y) }, size)); cx.stop_propagation(); w.redraw(OVER, cx); }))
            .into_any_element()
    }
    fn drag_resize(&mut self, pos: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut Context<Self>) {
        let Some((which, start, size)) = self.resizing else { return };
        if which == "debug" { self.dbg.h = (size - (f32::from(pos.y) - start) / crate::ui::kit::zoom()).clamp(120., 640.); self.redraw(OVER, cx); return }
        let z = crate::ui::kit::zoom();
        let x = matches!(which, "tree" | "db" | "claude"); let p = if x { f32::from(pos.x) } else { f32::from(pos.y) };
        let d = (p - start) / z;
        let l = &mut self.saved.layout;
        match which { "tree" => l.tree = (size + d).clamp(160., 520.), "db" => l.db = (size + d).clamp(200., 640.), "claude" => l.claude = (size - d).clamp(300., 720.), "structure" => l.structure_h = (size - d).clamp(80., 700.), "term" => l.term = (size - d).clamp(100., 600.), _ => l.claude_h = (size - d).clamp(160., 700.) }
        self.redraw(OVER, cx);
    }
    pub(crate) fn pick_folder(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
        cx.spawn(async move |w, cx| {
            if let Ok(Ok(Some(paths))) = rx.await { if let Some(p) = paths.first() { let root = p.to_string_lossy().to_string(); let _ = w.update(cx, |w, cx| w.open_project_asking(&root, cx)); } }
        }).detach();
    }
    pub fn close_project_pub(&mut self, id: &str) { self.close_project(id) }
    fn close_project(&mut self, id: &str) {
        // (0.13.0) the machine of its last project stays connected (until Disconnect, in the globe's menu); the project
        // is first in Recent
        if let Some(p) = self.saved.projects.iter().find(|p| p.id == id) { let (root, name) = (p.root.clone(), p.name.clone()); let m = crate::core::remote::split(&root).map(|x| self.machine_label(x.0)).unwrap_or_default(); crate::core::recent::note(&mut self.saved.recent, &root, &name, &m, crate::core::claude::now_ms()); }
        // its database connections and consoles are kept with the folder (the store); its tabs close
        self.db.tabs.retain(|t| t.project != id);
        // Search Everywhere's lists of the folder are freed (a remote machine frees its own when no one searches)
        if let Some(r) = self.saved.projects.iter().find(|p| p.id == id).map(|p| p.root.clone()) { if !self.saved.projects.iter().any(|p| p.id != id && p.root == r) {
            if !crate::core::remote::is_remote(&r) { crate::core::findex::forget(&r); }
            // (0.15.0) its language servers stop now (a closed project kept them until Tern quit)
            self.lsp.stop_root(Some(&r));
        } }
        // its chats with text that was not sent are its tabs again when it is opened again
        if let Some(p) = self.saved.projects.iter().find(|p| p.id == id) { let (root, left) = (p.root.clone(), p.sessions.iter().filter(|s| !self.draft(&s.id).trim().is_empty()).cloned().collect::<Vec<_>>()); for s in &left { self.saved.put_away(&root, true, s); } }
        self.saved.projects.retain(|p| p.id != id);
        // (0.13.0) the window's next project (a project window's own; the main window's), when it was the one shown
        if self.saved.active_id.as_deref() == Some(id) || self.saved.active_id.as_ref().is_some_and(|a| !self.saved.projects.iter().any(|p| &p.id == a)) { self.saved.active_id = self.win_projects().last().cloned(); }
        self.refresh_project(); self.persist();
    }
    /// Settings → Shortcuts: give an action these keys (Some), none (Some(None) via clear), or its default (reset).
    /// A key taken from another action is said, and that action gives it up.
    pub fn set_shortcut(&mut self, id: &str, combo: Option<String>, cx: &mut Context<Self>) {
        self.key_rec = None;
        let o = &mut self.saved.settings.shortcuts;
        let mut taken_from = None;
        if let Some(c) = &combo {
            for a in &self.keymap { if a.id != id && a.keys.contains(c) { taken_from = Some(a.title); let rest: Vec<String> = a.keys.iter().filter(|k| *k != c).cloned().collect(); o.insert(a.id.to_string(), rest); } }
        }
        o.insert(id.to_string(), combo.clone().into_iter().collect());
        self.apply_shortcuts(cx);
        match (combo, taken_from) { (Some(c), Some(t)) => self.flash(&format!("{} · taken from “{t}”", crate::core::keymap::label(&c)), cx), (Some(c), None) => self.flash(&format!("Shortcut set: {}", crate::core::keymap::label(&c)), cx), _ => self.flash("Shortcut removed", cx) }
    }
    pub fn reset_shortcut(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        match id { Some(i) => { self.saved.settings.shortcuts.remove(i); } None => self.saved.settings.shortcuts.clear() }
        self.apply_shortcuts(cx);
        let p = crate::core::keymap::preset_name(self.saved.settings.preset());
        self.flash(&if id.is_some() { format!("Back to the {p} shortcut") } else { format!("All shortcuts are the {p} ones again") }, cx);
    }
    pub(crate) fn apply_shortcuts(&mut self, cx: &mut Context<Self>) {
        let preset = self.saved.settings.preset();
        let new = crate::core::keymap::build_for(preset, &self.saved.settings.shortcuts);
        crate::ui::actions::rebind(cx, &new);
        self.keymap = new;
        self.keymap_source = crate::core::keymap::source(preset, self.saved.settings.shortcuts.len());
        // the menu bar shows the new keys
        cx.set_menus(crate::app::menus());
        self.persist(); cx.notify();
    }
    /// Make a project the active one, with its files and git status read now (a project not looked at since Tern
    /// started had an empty file tree before).
    pub fn switch_project(&mut self, id: &str) {
        // the card about Claude Code was about the other project's machine: checked again for this one
        let was = self.project().map(|p| crate::core::remote::split(&p.root).map(|x| x.0.to_string()));
        self.saved.active_id = Some(id.to_string()); self.refresh_project(); self.persist();
        if self.project().map(|p| crate::core::remote::split(&p.root).map(|x| x.0.to_string())) != was { self.chat.health_recheck = true; }
    }
    /// (0.9.2) Rename a project tab in place (Rename… in its right-click menu; 0.9.3: no longer by double-click, which
    /// renamed tabs people only meant to switch to): Enter or a click
    /// elsewhere keeps it, Escape does not. Only the label: the project stays the same folder with the same id.
    pub fn start_proj_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::input::{InputEvent, InputState};
        self.proj_menu = None;
        let Some(name) = self.saved.projects.iter().find(|p| p.id == id).map(|p| p.name.clone()) else { return };
        let inp = cx.new(|cx| { let mut st = InputState::new(window, cx); st.set_value(name, window, cx); st });
        inp.update(cx, |st, cx| { st.focus(window, cx); st.select_all(window, cx); });
        let id2 = id.to_string();
        self.proj_rename_sub = Some(cx.subscribe(&inp, move |w: &mut Workspace, st, ev: &InputEvent, cx| match ev {
            InputEvent::PressEnter { .. } | InputEvent::Blur => { let v = st.read(cx).value().to_string(); w.finish_proj_rename(&id2, Some(v), cx); }
            _ => {}
        }));
        self.proj_rename = Some((id.to_string(), inp)); self.redraw(BARS, cx);
    }
    /// The new label kept (None: Escape, nothing changes). Emptied: the folder's name again.
    pub fn finish_proj_rename(&mut self, id: &str, name: Option<String>, cx: &mut Context<Self>) {
        if self.proj_rename.as_ref().is_none_or(|(s, _)| s != id) { return }
        self.proj_rename = None; self.proj_rename_sub = None;
        if let Some(n) = name { self.set_proj_name(id, &n); }
        cx.notify();
    }
    /// A project's label: at most 40 characters, one line; empty gives back the folder's name. Saved with the window.
    pub fn set_proj_name(&mut self, id: &str, name: &str) {
        let n: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
        let Some(p) = self.saved.projects.iter_mut().find(|p| p.id == id) else { return };
        let n = if n.is_empty() { folder_name(&p.root) } else { n };
        if p.name != n { p.name = n; self.persist(); }
    }
}

/// The name a project gets from its folder (the last part of its path, on this Mac or another).
pub fn folder_name(root: &str) -> String {
    let path = crate::core::remote::split(root).map(|x| x.1).unwrap_or(root).trim_end_matches('/');
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| if path.is_empty() { "/".to_string() } else { path.to_string() })
}

pub fn add_project(s: &mut Saved, root: &str) {
    let root = root.trim_end_matches('/').to_string();
    // (0.13.0) first in Recent (a machine's project with the machine's name)
    let machine = crate::core::remote::split(&root).and_then(|(id, _)| s.settings.remote_macs.iter().find(|m| m.id == id).map(|m| m.name.clone())).unwrap_or_default();
    if let Some(p) = s.projects.iter().find(|p| p.root == root) { s.active_id = Some(p.id.clone()); let name = p.name.clone(); crate::core::recent::note(&mut s.recent, &root, &name, &machine, crate::core::claude::now_ms()); return }
    let id = store::uid();
    let name = folder_name(&root);
    crate::core::recent::note(&mut s.recent, &root, &name, &machine, crate::core::claude::now_ms());
    let color = store::COLORS[s.projects.len() % store::COLORS.len()].to_string();
    // (0.18.1) its chats closed with it that have text not sent
    let (back, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut s.unsent).into_iter().partition(|u| u.tab && u.root == root); s.unsent = rest;
    let sessions: Vec<store::Session> = back.into_iter().map(|u| u.session).collect(); let active_session = sessions.last().map(|x| x.id.clone());
    s.projects.push(Project { own_copy: None, go_tags: None, id: id.clone(), name, root, color, tabs: vec![], active: None, expanded: Default::default(), sessions, active_session, terms: vec![], active_term: None, split: "1".into(), panes: vec![], last_active: 0, recent: vec![], git: Default::default(), branch: None, touched: vec![], sel_dir: None, deps_dismissed: String::new(), editor_split: None, bookmarks: vec![], java_home: None, android_home: None, web_build: None, team: vec![], inbox: vec![], checks: vec![], checks_fix: 0, checks_limit: 0, ci_fix: 0, net: None, claude_key: None, gitignore_asked: vec![] });
    s.active_id = Some(id);
}

gpui_kit::actions!(tern, [Save]);
pub fn bind_keys(cx: &mut App) { cx.bind_keys([gpui_kit::KeyBinding::new("cmd-s", Save, None)]); }

impl Workspace {
    /// A whole Tern window: the main window, or (0.13.0) a project window (its context is in while it draws): its
    /// project tabs, rail, panels, Claude and status line. (0.18.1) Those are parts that keep their drawing
    /// (`ui/parts.rs`): here is what is around them, and where each one is.
    pub fn full_root(&mut self, win: u64, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Div {
        let main = win == crate::ui::wins::MAIN;
        let before = self.parts_look();
        // edits a language server asked for (a quick fix's command)
        self.lang_apply_pending(window, cx);
        // (0.9.1) recently used tabs, the split's groups, the bookmarks' marks (ui/editx.rs)
        self.editx_frame(cx);
        // (0.8.5) the project's package managers read again now and then; a runtime's path typed in Settings
        self.pkg_tick(cx);
        self.debug_tick(cx);
        // (0.12.0) the main window's own context; what lives in a window of its own is not shown here (ui/wins.rs)
        if main { self.wins_main_frame(window, cx); } else { self.wins_full_frame(win, cx); }
        // (0.17.1) the tree had the keyboard and is hidden now (whatever hid it): the window has it, so the next key works
        if !self.saved.show_tree && self.tree_focus.is_focused(window) && let Some(f) = self.wins.root_focus.clone() { window.defer(cx, move |window, cx| window.focus(&f, cx)); }
        if main { self.web_refused(); }
        crate::ui::kit::set_view_width(window.viewport_size().width);
        // restore the open file of the active project (tabs are opened lazily, like today's Tern)
        if let Some(path) = self.project().and_then(|p| p.active.clone()) {
            // what the tab shows comes back (a picture or card for a file that is not text, after a restart, a rename,
            // a switch of project); one that cannot be shown is not tried again every frame (until it changes or is clicked)
            if !self.editors.docs.contains_key(&path) && !self.editors.views.contains_key(&path) && !self.editors.failed.contains(&path) && !crate::core::remote::is_remote(&path) {
                if self.tab_content(&path, window, cx).is_err() { self.editors.failed.insert(path.clone()); }
            }
            if crate::core::remote::is_remote(&path) && !self.editors.docs.contains_key(&path) && !self.editors.views.contains_key(&path) && (crate::core::filetypes::of(&path).is_some_and(|(_, k)| crate::core::filetypes::surely_binary(k)) || self.remote.refused.contains_key(&path) || self.editors.carry.contains_key(&path)) { let _ = self.tab_content(&path, window, cx); }
            // (0.12.0) the editor works in this window also when it was made in a window of its own
            if let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) { self.adopt_editor(&st, window, cx); }
        }
        // (0.9.1) the shown file's change bars, blame and snippets (ui/gitgutter.rs)
        self.gx_frame(window, cx);
        // (0.9.1) the ▶ of tests and programs in the gutter (ui/runui.rs)
        self.run_frame(window, cx);
        if self.chat.health_recheck { self.chat.health_recheck = false; self.chat.health = None; self.check_claude_health(cx); }
        // (0.15.0) git's status, asked for since the last frame, is read in the background
        if !self.tree.git_due.is_empty() { self.git_start(cx); }
        if !self.editors.outgrew.is_empty() { self.reload_pending = true; }
        if self.reload_pending { self.reload_pending = false; self.editors.reload_clean(window, cx); self.big_instead(window, cx);
            // files of another Mac: asked for again (shown when they come, unless edited here)
            for p in self.editors.docs.keys().filter(|p| crate::core::remote::is_remote(p)).cloned().collect::<Vec<_>>() { if !self.editors.is_dirty(&p, cx) { crate::core::remote::reread_async(&p); } } }
        crate::ui::chat::rows::DARK.with(|d| d.set(!self.light()));
        if main && self.saved.layout.claude_open != self.show_claude { self.saved.layout.claude_open = self.show_claude; self.persist(); }
        if self.retheme { self.retheme = false; crate::ui::kit::set_zoom(self.saved.settings.ui_zoom); crate::ui::ctheme::apply(&self.theme(), cx); for u in self.panes_ui.values_mut() { u.ui_ver += 1; } }
        // (0.13.0) only in the window in use (a project window draws here too)
        if self.full_of(self.wins.in_use) == win { if let Some(f) = self.focus_later.take() { f.update(cx, |s, cx| s.focus(window, cx)); } }
        // something the checks above changed is in this frame already (every part they may show it in)
        if self.parts_look() != before { self.parts_fresh(ALL); }
        let t = self.theme();
        // (0.15.0) the project is no longer copied at every frame (its sessions with all their messages came with it)
        let body: AnyElement = match self.project().map(|p| p.tabs.is_empty()) {
            None => { let el = self.welcome(&t, window, cx); self.drops_at(div().relative().child(probe("welcome")).flex_1().min_h_0().flex().flex_col().child(el), crate::ui::drops::Place::Open(None), cx).into_any_element() }
            Some(tabs_empty) => {
                let split = self.center == Center::Editor && self.project().is_some_and(|p| p.editor_split.as_ref().is_some_and(|s| s.groups.len() > 1));
                let side = self.saved.layout.claude_dock == "side";
                // the terminal fills the middle when asked to, or when nothing else would be there (no file open, Claude not
                // in the middle); otherwise it sits at the bottom
                // a project without terminals shows none (switching to it does not start a shell by itself)
                let show_term = self.show_term && self.proj_terms().next().is_some();
                // Databases: the connections sit on the left like the files; with no tab open (or the tabs hidden) Claude or the
                // terminal takes the middle, as with no file open
                let db_mode = matches!(self.center, Center::Database | Center::Docker | Center::Web | Center::Agents);
                let db_empty = match self.center { Center::Database => self.db_mid_empty(), Center::Web => self.web_mid_empty(), _ => false };
                let empty_mid = if db_mode { db_empty && !(self.show_claude && side) } else { tabs_empty && !(self.show_claude && side) };
                let term_full = show_term && (self.center == Center::Editor || db_empty) && (self.term_max || empty_mid);
                self.term_auto_full = term_full && !self.term_max;
                let max = !term_full && self.show_claude && side && ((self.center == Center::Editor && (tabs_empty || self.saved.layout.claude_max)) || db_empty);
                let claude = if self.show_claude { Some(self.claude_frame(win, window, cx)) } else { None };
                let mut term = if show_term { Some(self.part(win, Part::Term, cx)) } else { None };
                let center_el = if term_full { term.take().unwrap() } else if max { div().into_any_element() } else { self.part(win, Part::Center, cx) };
                let claude_w = self.saved.layout.claude; let claude_h = self.saved.layout.claude_h; let term_h = self.saved.layout.term;
                let mut col = div().flex_1().flex().flex_col().min_w_0().min_h_0();
                let (claude_side, claude_bottom) = match claude { Some(c) if side => (Some(c), None), Some(c) => (None, Some(c)), None => (None, None) };
                let (claude_side, claude_center) = if max { (None, claude_side) } else { (claude_side, None) };
                let mid = div().relative().flex_1().min_h_0().flex();
                // (Claude, a terminal and the editor's groups in the middle take files themselves)
                let mid = match (&claude_center, term_full, split) { (None, false, false) => self.drops_at(mid.child(center_el), crate::ui::drops::Place::Open(None), cx), (None, ..) => mid.child(center_el), _ => mid.child(claude_center.unwrap()) };
                col = col.child(mid);
                if let Some(c) = claude_bottom { col = col.when(!max, |d| d.child(self.resizer(&t, "claudeH", false, cx))).child(div().h(px(claude_h)).flex_none().flex().child(c)); }
                if let Some(tm) = term { col = col.child(self.resizer(&t, "term", false, cx)).child(div().h(px(term_h)).flex_none().flex().child(tm)); }
                if self.dbg.shown && self.dbg_root().is_some() { let dp = self.part(win, Part::Debug, cx); col = col.child(self.debug_resizer(&t, cx)).child(div().h(px(self.dbg.h)).flex_none().flex().child(dp)); }
                let tree_on = self.saved.show_tree;
                if tree_on { let was = (self.tree.revealed.clone(), self.opener.tree_show.is_some(), self.project().map(|p| p.expanded.len())); self.tree_reveal(false); if (self.tree.revealed.clone(), self.opener.tree_show.is_some(), self.project().map(|p| p.expanded.len())) != was { self.parts_fresh(TREE); } }
                let tree = tree_on.then(|| { let el = self.part(win, Part::Tree, cx); div().w(px(self.saved.layout.tree)).flex_none().flex().child(el) });
                // (the list of Agents gives way in a narrow window: its pages have a menu then)
                let side_w = if self.center == Center::Agents && self.agents_compact(window) { 0. } else { self.saved.layout.db };
                let side_list = db_mode.then(|| { let el = if side_w > 0. { self.part(win, Part::Side, cx) } else { div().into_any_element() }; div().w(px(side_w)).flex_none().flex().child(el) });
                let rail = self.editx.zen.is_none().then(|| { let el = self.part(win, Part::Rail, cx); div().w(px(52.)).flex_none().flex().child(el) });
                div().flex_1().flex().px(px(8.)).min_h_0()
                    // (Hide All Panels: the editor only)
                    .children(rail)
                    .when_some(tree, |d, el| d.child(el).child(self.resizer(&t, "tree", true, cx)))
                    .when_some(side_list, |d, el| d.child(el).child(self.resizer(&t, "db", true, cx)))
                    .child(col).child(probe(format!("view-{}", crate::ui::wins::view_of(self.center))))
                    .when_some(claude_side, |d, c| d.child(self.resizer(&t, "claude", true, cx)).child(div().w(px(claude_w)).flex_none().flex().child(c)))
                    .into_any_element()
            }
        };
        // (0.12.0) the popups, cards and menus are drawn in the window in use (this one, or a window of its own)
        let layers = if self.draws_layers(win) { self.layers(&t, window, cx) } else { vec![] };
        // native web pages: only the one to show now is visible (never over a popup or another view)
        self.web_sync(win, !layers.is_empty() && self.layers_cover, cx);
        // (0.13.0) the window's title (Window menu, ⌘`, Mission Control): its project's name
        self.win_title(win, window);
        let (title, status) = (self.part(win, Part::Title, cx), self.part(win, Part::Status, cx));
        let root = div().size_full().relative().flex().flex_col().bg(t.bg).text_color(t.tx).font_family(SANS).text_size(px(14.))
            // (0.12.0) every event of the window: the window in use, and tab drags across windows (ui/wins.rs)
            .child(self.win_events(win, cx))
            .child(div().h(px(48.)).flex_none().w_full().flex().child(title))
            .children(self.remote_banner(&t, cx))
            .child(body)
            .child(div().h(px(30.)).flex_none().w_full().flex().child(status))
            .children(layers);
        self.root_behavior(root, cx)
    }
    /// This window draws the popups, cards and menus now (the one in use; the main window when that one is gone).
    fn draws_layers(&self, win: u64) -> bool { self.wins.layer == win || (win == crate::ui::wins::MAIN && self.wins.get(self.wins.layer).is_none()) }
    /// The menus and small popups a click elsewhere (or Esc) closes; true when one was open.
    pub fn close_menus(&mut self, cx: &mut Context<Self>) -> bool {
        self.ask_pop.take().is_some() | self.opener.pop.take().is_some() | self.wins.tab_menu.take().is_some() | self.chat.sess_menu.take().is_some() | self.proj_menu.take().is_some() | self.remote.recent.menu.take().is_some() | std::mem::take(&mut self.remote.menu) | self.db.picker.take().is_some() | self.db.menu.take().is_some() | self.files.menu.take().is_some() | self.debug_close_popups(cx) | self.run_close_popups()
    }
    /// (0.17.0) Esc closes what is drawn over the window, wherever the keyboard is: the open menus, else the card (its
    /// Cancel / Later / OK). A question someone waits on (Allow / Deny) is answered with its buttons only; the popups
    /// with a keyboard of their own (Settings, search, lists) close themselves.
    /// Only in the window that draws them (Esc in another one is that window's); a card that came by itself takes Esc only
    /// when nothing else has the keyboard (vim, a terminal, a working Claude keep theirs).
    pub fn escape_over(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if !self.draws_layers(self.wins.id_of(window.window_handle())) || self.editx.peek.is_some() || self.editx.pick.is_some() { return false }
        let idle = window.focused(cx).is_none() || self.wins.root_focus.as_ref().is_some_and(|f| f.is_focused(window));
        if !self.layers_cover || self.dd.is_some() || self.overlay.is_some() || self.choice.is_some() || self.popup.is_some() { return false }
        let done = if self.close_menus(cx) { true }
            else if self.quit_ask { self.quit_ask = false; true }
            else if self.db.confirm.is_some() { self.db_confirm_cancel(); true }
            else if self.remote.net_dlg.is_some() && self.remote.acct_dlg.is_some() { self.proj_close(); true }
            else if self.keys.welcome { self.close_welcome(cx); true }
            else { self.wins.where_ask.take().is_some() || self.wins.close_ask.take().is_some() || self.term_ask.take().is_some() || self.docker.confirm.take().is_some() || self.files.ask.take().is_some() || self.files.mover.take().is_some() || self.files.ai_new.take().is_some()
                || self.web.app.take().is_some() || self.web.cert.take().is_some() || self.copy_ask.take().is_some() || self.inst.dlg.take().is_some() || self.cs_stop_ask.take().is_some() || self.team_dlg.take().is_some() || self.gh_signin.take().is_some() 
                || (idle && (self.cs_stop_note.take().is_some() || (self.upd.card && { self.update_later(); true }) || (self.upd.cli_card && { self.cli_later(); true }))) };
        if done { cx.notify(); }
        done
    }
    /// (0.12.0) What every Tern window does with keys, actions and the mouse (the main window and windows of their own
    /// alike): each action acts in the window it came from (ui/wins.rs `act_in`).
    pub fn root_behavior(&self, d: gpui_kit::Div, cx: &mut Context<Self>) -> gpui_kit::Div {
        d.when_some(self.wins.root_focus.clone(), |d, f| d.track_focus(&f))
            .on_mouse_move(cx.listener(|w, e: &gpui_kit::MouseMoveEvent, _, cx| { if w.resizing.is_some() { if e.pressed_button == Some(gpui_kit::MouseButton::Left) { w.drag_resize(e.position, cx); } else { w.resizing = None; w.persist(); w.redraw(OVER, cx); } } }))
            .on_mouse_up(gpui_kit::MouseButton::Left, cx.listener(|w, e: &gpui_kit::MouseUpEvent, window, cx| { if w.resizing.take().is_some() { w.persist(); w.redraw(OVER, cx); return } let pos = e.position; cx.defer_in(window, move |w, window, cx| w.selection_popup(pos, window, cx)); }))
            // a click anywhere on Tern takes the keyboard back from a web page
            .capture_key_down(cx.listener(|w, e: &gpui_kit::KeyDownEvent, window, cx| {
                // (0.14.1) Esc during a tab drag cancels it, before whatever has the keyboard sees the key
                if e.keystroke.key == "escape" && !w.wins.drag.is_idle() { w.drag_input(crate::ui::drag::Input::Cancel, Some(window), cx); cx.stop_propagation(); return }
                if e.keystroke.key == "escape" && !e.keystroke.modifiers.modified() && w.escape_over(window, cx) { cx.stop_propagation(); return }
                if w.web_key(e, window, cx) { cx.stop_propagation(); } }))
            .capture_any_mouse_down(cx.listener(|w, _, _, _| w.web_take_keyboard()))
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, cx| { if w.close_menus(cx) { w.redraw(OVER, cx); } }))
            .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(|w, _, _, cx| { if w.chat.sess_menu.take().is_some() | w.proj_menu.take().is_some() | w.wins.tab_menu.take().is_some() | w.opener.pop.take().is_some() { w.redraw(OVER, cx); } }))
            .on_scroll_wheel(cx.listener(|w, _, _, cx| { if w.ask_pop.take().is_some() { w.redraw(OVER, cx); } }))
            .on_action(cx.listener(|w, _: &Save, window, cx| { w.act_in(window, cx); if w.center == Center::Database { cx.propagate(); return } w.save_active(cx); }))
            // (0.18.2) files dropped where no other place takes them (ui/drops.rs)
            .on_drop(cx.listener(|w, p: &gpui_kit::ExternalPaths, window, cx| { let v: Vec<String> = p.paths().iter().map(|x| x.to_string_lossy().to_string()).collect(); let own = crate::ui::dragout::is_own(&v); w.dropped(&crate::ui::drops::Place::Open(None), v, own, window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::ToggleClaude, window, cx| { w.act_in(window, cx); { w.show_claude = !w.show_claude; cx.notify(); }; }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::ToggleTerm, window, cx| { w.act_in(window, cx); { w.show_term = !w.show_term; cx.notify(); }; }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::SearchEverywhere, window, cx| { w.act_in(window, cx); w.open_overlay("search", window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::Switcher, window, cx| { w.act_in(window, cx); w.open_overlay("switcher", window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::Settings, window, cx| { w.act_in(window, cx); w.open_overlay("settings", window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::Commit, window, cx| { w.act_in(window, cx); w.open_overlay("commit", window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::NewSession, window, cx| { w.act_in(window, cx); { w.new_session_ui(cx); }; }))
            .on_action(cx.listener(|w, a: &crate::ui::opener::OpenLink, window, cx| { w.act_in(window, cx); let at = window.mouse_position(); match a.tern { Some(_) => w.open_web(&a.target, a.tern, cx), None => w.open_target(&a.target, crate::ui::opener::Source::File(a.path.clone()), at, window, cx) } }))
            .on_action(cx.listener(|w, a: &crate::ui::actions::RunAction, window, cx| { w.act_in(window, cx); w.run_keymap_action(&a.id.clone(), window, cx); }))
            // the browser commands (menu bar and keys)
            .on_action(cx.listener(|w, _: &crate::ui::webpanel::NewTab, window, cx| { w.act_in(window, cx); w.web_menu(&crate::ui::webpanel::WebCmd::NewTab, window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::webpanel::OpenLocation, window, cx| { w.act_in(window, cx); w.web_menu(&crate::ui::webpanel::WebCmd::OpenLocation, window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::webpanel::ReloadPage, window, cx| { w.act_in(window, cx); w.web_menu(&crate::ui::webpanel::WebCmd::Reload, window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::webpanel::Back, window, cx| { w.act_in(window, cx); w.web_menu(&crate::ui::webpanel::WebCmd::Back, window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::webpanel::Forward, window, cx| { w.act_in(window, cx); w.web_menu(&crate::ui::webpanel::WebCmd::Forward, window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::webpanel::AddBookmark, window, cx| { w.act_in(window, cx); w.web_menu(&crate::ui::webpanel::WebCmd::Bookmark, window, cx); }))
            // (0.18.2) what was one act is taken back as one (ui/edits.rs)
            .capture_action(cx.listener(|w, _: &gpui_component::input::Undo, window, cx| w.act_follow(true, window, cx)))
            .capture_action(cx.listener(|w, _: &gpui_component::input::Redo, window, cx| w.act_follow(false, window, cx)))
            // Undo / Redo that no text box took: the web page's (when it has the keyboard)
            .on_action(cx.listener(|w, _: &gpui_component::input::Undo, window, cx| { w.act_in(window, cx); { if w.center == Center::Web { w.web_page_edit(false); } }; }))
            .on_action(cx.listener(|w, _: &gpui_component::input::Redo, window, cx| { w.act_in(window, cx); { if w.center == Center::Web { w.web_page_edit(true); } }; }))
            .key_context("Workspace")
            .on_action(cx.listener(|w, _: &crate::ui::overlays::ToggleTree, window, cx| { w.act_in(window, cx); w.toggle_tree(cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::GotoClass, window, cx| { w.act_in(window, cx); w.open_overlay("classes", window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::GotoFile, window, cx| { w.act_in(window, cx); w.open_overlay("files", window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::GotoSymbol, window, cx| { w.act_in(window, cx); w.open_overlay("symbols", window, cx); }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::FindInFiles, window, cx| { w.act_in(window, cx); w.open_overlay("text", window, cx); }))
            // ⇧⇧ = Search Everywhere: a lone Shift twice, no key between (ui/search.rs)
            .on_modifiers_changed(cx.listener(|w, e: &gpui_kit::ModifiersChangedEvent, window, cx| { w.keys_modifiers(&e.modifiers); w.term_link_keys(e.modifiers.platform, window, cx); w.shift_tap(&e.modifiers, window, cx) }))
            .capture_key_down(cx.listener(|w, _: &gpui_kit::KeyDownEvent, _, _| w.shift_typed()))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::ChatFind, window, cx| { w.act_in(window, cx); { if let Some(s) = w.project().and_then(|p| p.active_session.clone()) { w.open_find(&s, window, cx); } }; }))
            .on_action(cx.listener(|w, _: &crate::ui::overlays::CloseOverlay, window, cx| { w.act_in(window, cx); { if w.dd.take().is_some() { cx.notify(); } else if w.overlay.is_some() && w.db.confirm.is_some() { w.db_confirm_cancel(); cx.notify(); } else if w.chat.sess_menu.take().is_some() | w.proj_menu.take().is_some() | w.wins.tab_menu.take().is_some() | w.opener.pop.take().is_some() { cx.notify(); } else if let Some(s) = w.proj_rename.as_ref().map(|x| x.0.clone()) { w.finish_proj_rename(&s, None, cx); } else if let Some(s) = w.term_rename.as_ref().map(|x| x.0.clone()) { w.finish_term_rename(&s, None, cx); } else if let Some(s) = w.chat.sess_rename.as_ref().map(|x| x.0.clone()) { w.finish_rename(&s, None, cx); } else if w.popup.is_some() { w.popup = None; cx.notify(); } else if w.overlay.is_some() { w.overlay = None; cx.notify(); } else if w.ask_pop.take().is_some() { cx.notify(); } else if !w.rename_drop(cx) && !w.editx_escape(cx) { cx.propagate(); } }; }))
    }
    /// (0.12.0) The popups, cards and menus over a window (drawn by the window in use).
    pub fn layers(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = *t;
        // (0.17.0) a form lives as long as the popup it is in, however that was closed (Esc, a click beside it, another
        // popup): what is typed in one no longer shown is not kept
        let kind = self.overlay.as_ref().map(|o| o.kind.as_str());
        if kind != Some("dbconn") { self.db.dlg = None; }
        if kind != Some("webbm") { self.web.dlg = None; }
        if kind != Some("dkserver") { self.docker.dlg = None; }
        let ov = self.overlay_view(&t, window, cx);
        let choice = self.choice_view(&t, window, cx);
        // (one that was shown whole goes with its popup: it may take 30 MB and more; a drawing is the chat's)
        if self.popup_shown.as_ref().map(|i| i.id()) != self.popup.as_ref().filter(|p| p.0 == "Picture").map(|p| p.1.id()) { if let Some(i) = std::mem::replace(&mut self.popup_shown, self.popup.as_ref().filter(|p| p.0 == "Picture").map(|p| p.1.clone())) { crate::ui::pics::forget(i, window, cx); } }
        let popup = self.popup.clone().map(|(title, img, z)| div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().key_context("Overlay")
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, cx| { w.popup = None; w.redraw(OVER, cx); }))
            .child(div().on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).w(gpui_kit::relative(0.86)).h(gpui_kit::relative(0.86)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
                .child(div().h(px(48.)).flex().items_center().gap(px(8.)).px(px(16.)).border_b_1().border_color(t.bd).child(div().font_weight(FontWeight::SEMIBOLD).child(title)).child(div().flex_1())
                    .child(chip(&t).id("pz-out").child("−").on_click(cx.listener(|w, _, _, cx| { if let Some(p) = w.popup.as_mut() { p.2 = (p.2 - 0.25).max(0.3); } w.redraw(OVER, cx); })))
                    .child(div().w(px(48.)).flex().justify_center().text_size(px(13.)).text_color(t.mu).child(format!("{}%", (z * 100.).round())))
                    .child(chip(&t).id("pz-in").child("+").on_click(cx.listener(|w, _, _, cx| { if let Some(p) = w.popup.as_mut() { p.2 += 0.25; } w.redraw(OVER, cx); })))
                    .child(chip(&t).id("pz-fit").child("Fit").on_click(cx.listener(|w, _, _, cx| { if let Some(p) = w.popup.as_mut() { p.2 = 1.0; } w.redraw(OVER, cx); })))
                    .child(iconbtn(&t).id("pz-x").hover(|s| s.bg(t.hover)).child(icon("x", 14., t.mu)).on_click(cx.listener(|w, _, _, cx| { w.popup = None; w.redraw(OVER, cx); }))))
                .child(div().id("pz-body").flex_1().min_h_0().overflow_scroll().p(px(16.)).flex().items_start().justify_center().child(crate::ui::picture::picture(img, crate::ui::picture::ANY, crate::ui::picture::ANY).part(z).whole().name("popup-pic")))));
        let askpop = self.ask_pop.clone().map(|(p, text)| div().absolute().occlude().left(menu_x(p.x, 140., window.viewport_size().width)).top((p.y - gpui_kit::px(44.)).max(gpui_kit::px(8.))).p(px(3.)).rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().id("askpop").flex().items_center().gap(px(6.)).px(px(10.)).py(px(5.)).rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).hover(|s| s.bg(t.clay).text_color(t.on_clay)).child(icon("spark", 13., t.clay)).child("Ask Claude")
                .on_click(cx.listener(move |w, _, window, cx| { w.ask_pop = None; w.ask_claude(text.clone(), window, cx); cx.notify(); }))));
        // a session tab's right-click menu
        let smenu = self.chat.sess_menu.clone().map(|(sid, p)| {
            let n = self.project().map(|p| p.sessions.len()).unwrap_or(0);
            let item = |id: &str, label: &str, danger: bool| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).flex().items_center().px(px(10.)).h(px(28.)).rounded(px(6.)).text_size(px(13.)).text_color(if danger { t.red } else { t.tx }).hover(|s| s.bg(t.clay).text_color(t.on_clay)).child(label.to_string());
            let (s1, s2, s3, s4) = (sid.clone(), sid.clone(), sid.clone(), sid.clone());
            div().absolute().occlude().left(menu_x(p.x, 190., window.viewport_size().width)).top(p.y).w(px(190.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(item("sm-rename", "Rename…", false).on_click(cx.listener(move |w, _, window, cx| w.start_rename(&s1, window, cx))))
                .child(item("sm-fork", "Fork conversation", false).on_click(cx.listener(move |w, _, _, cx| { w.chat.sess_menu = None; w.fork_session(&s2, cx); cx.notify(); })))
                // (0.12.0) into a window of its own (and back)
                .child({ let s6 = sid.clone(); let pid = self.piece_pid("session", &sid); item("sm-new-window", "Move Tab to New Window", false).on_click(cx.listener(move |w, _, _, cx| { w.chat.sess_menu = None; w.move_to_new_window(crate::core::store::Piece { kind: "session".into(), id: s6.clone(), pid: pid.clone() }, None, cx); cx.notify(); })) })
                // (0.11.0) this device's own session on a Tern Server: others may type in it, or not
                .when_some(self.own_server_session(&sid), |d, shared| { let s5 = sid.clone(); d.child(item("sm-share", if shared { "Stop letting others type" } else { "Let others type" }, false).on_click(cx.listener(move |w, _, _, cx| { w.chat.sess_menu = None; w.set_shared(&s5, !shared, cx); }))) })
                .child(div().h(px(1.)).my(px(4.)).bg(t.bd))
                .child(item("sm-close", "Close", false).on_click(cx.listener(move |w, _, _, cx| { w.chat.sess_menu = None; w.close_session(&s3, cx); })))
                .when(n > 1, |d| d.child(item("sm-others", "Close other sessions", false).on_click(cx.listener(move |w, _, _, cx| { w.chat.sess_menu = None; w.close_other_sessions(&s4, cx); }))))
        });
        // (0.9.2) a project tab's right-click menu
        let pmenu = self.proj_menu.clone().map(|(pid, p)| {
            let item = |id: &str, label: &str| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).flex().items_center().px(px(10.)).h(px(28.)).rounded(px(6.)).text_size(px(13.)).text_color(t.tx).hover(|s| s.bg(t.clay).text_color(t.on_clay)).child(label.to_string());
            let renamed = self.saved.projects.iter().find(|x| x.id == pid).is_some_and(|x| x.name != folder_name(&x.root));
            let (p1, p2, p3) = (pid.clone(), pid.clone(), pid.clone());
            div().absolute().occlude().left(menu_x(p.x, 210., window.viewport_size().width)).top(p.y).w(px(210.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(item("pm-rename", "Rename…").on_click(cx.listener(move |w, _, window, cx| w.start_proj_rename(&p1, window, cx))))
                .when(renamed, |d| d.child(item("pm-folder-name", "Use the folder's name").on_click(cx.listener(move |w, _, _, cx| { w.proj_menu = None; w.set_proj_name(&p2, ""); w.redraw(BARS, cx); }))))
                .child({ let p4 = pid.clone(); item("pm-settings", "Project Settings…").on_click(cx.listener(move |w, _, _, cx| w.open_proj_dlg(&p4, cx))) })
                // (0.13.0) a project in a window of its own: a whole window with its own project tabs, in this Tern
                .child(div().h(px(1.)).my(px(4.)).bg(t.bd))
                .when(self.win_projects().len() > 1, |d| { let p5 = pid.clone(); d.child(item("pm-new-window", "Move to New Window").on_click(cx.listener(move |w, _, _, cx| { w.proj_menu = None; let pc = crate::core::store::Piece { kind: "project".into(), id: p5.clone(), pid: p5.clone() }; w.move_to_new_window(pc, None, cx); cx.notify(); }))) })
                .when(self.wins.holder("project", &pid).is_some(), |d| { let p6 = pid.clone(); d.child(item("pm-main-window", "Move to Main Window").on_click(cx.listener(move |w, _, _, cx| { w.proj_menu = None; let pc = crate::core::store::Piece { kind: "project".into(), id: p6.clone(), pid: p6.clone() }; w.move_to_window(pc, crate::ui::wins::MAIN, None, cx); w.win_front(crate::ui::wins::MAIN, cx); cx.notify(); }))) })
                .child(div().h(px(1.)).my(px(4.)).bg(t.bd))
                .child(item("pm-close", "Close project").on_click(cx.listener(move |w, _, _, cx| { w.proj_menu = None; w.project_close(&p3, cx); cx.notify(); })))
        });
        let mut v: Vec<AnyElement> = vec![];
        v.extend(ov.into_iter().map(|e| e.into_any_element()));
        v.extend(choice.into_iter().map(|e| e.into_any_element()));
        v.extend(popup.into_iter().map(|e| e.into_any_element()));
        v.extend(askpop.into_iter().map(|e| e.into_any_element()));
        // (0.13.0) This Tab / New Tab for a project being opened
        v.extend(self.where_card(&t, cx));
        v.extend(self.close_card(&t, cx));
        v.extend(self.term_ask_card(&t, cx));
        v.extend(smenu.into_iter().map(|e| e.into_any_element()));
        v.extend(pmenu.into_iter().map(|e| e.into_any_element()));
        v.extend(self.proj_dlg_view(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.update_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.cli_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.says_card(&t, cx));
        v.extend(self.inst_card(&t, cx));
        v.extend(self.remote_ask_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.gh_signin_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        // the stop notice under Claude's question (a question Claude waits on stays on top)
        v.extend(self.cs_stop_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.cs_stop_ask_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.team_view(&t, window, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.copy_ask_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.dropdown_view(&t, window, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.cs_claude_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.remote_menu(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.db_overlays(&t, window, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.docker_overlays(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.files_overlays(&t, window, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.web_overlays(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.keys_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.editx_popups(&t, window, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.debug_popups(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.run_popups(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.recent_menu_view(&t, window, cx));
        v.extend(self.quit_card(&t, cx).into_iter().map(|e| e.into_any_element()));
        v.extend(self.tab_menu_view(&t, window, cx));
        v.extend(self.link_pop_view(&t, cx));
        // what covers a page (it hides meanwhile); the small signs below do not
        let was = std::mem::replace(&mut self.layers_cover, !v.is_empty());
        // (0.18.1) a card over the window: what was lit under the pointer is not any more, and is again when it goes
        if self.layers_cover != was { let me = cx.weak_entity(); window.on_next_frame(move |_, cx| { let _ = me.update(cx, |_, cx| cx.notify()); }); }
        // Esc must reach it: when what had the keyboard is gone (a closed form, a page), the window has it (looked at
        // once this frame is drawn: a popup with a box of its own has the keyboard by then)
        if self.layers_cover && !was {
            if self.kb_before.is_none() { self.kb_before = window.focused(cx).map(|f| f.downgrade()); }
            cx.spawn_in(window, async move |w, cx| { let _ = w.update_in(cx, |w, window, cx| if w.layers_cover && let Some(f) = w.wins.root_focus.clone() && !f.contains_focused(window, cx) { window.focus(&f, cx); }); }).detach();
        }
        // it went and took the keyboard with it: back to what had it before, else no file has it (a key meant for something else would change it)
        if was && !self.layers_cover {
            cx.spawn_in(window, async move |w, cx| { let _ = w.update_in(cx, |w, window, cx| {
                let before = w.kb_before.take().and_then(|f| f.upgrade()); if w.layers_cover || w.overlay.is_some() || w.wins.root_focus.as_ref().is_some_and(|f| f.contains_focused(window, cx)) { return }
                if let Some(f) = before.or_else(|| w.wins.root_focus.clone()) { window.focus(&f, cx) }
            }); }).detach();
        }
        v.extend(self.sug_view(&t, window, cx));
        v.extend(self.par_view(&t, window, cx));
        v.extend(self.go_view(&t, window, cx));
        v.extend(self.link_tip_view());
        v.extend(self.chord_hint(&t).into_iter().map(|e| e.into_any_element()));
        v.extend(self.zen_button(&t, cx));
        v
    }
}

#[allow(dead_code)] fn _unused(_: MouseButton, _: &App) {}

